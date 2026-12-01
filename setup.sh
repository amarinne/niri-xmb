#!/bin/sh
set -eu

REPOSITORY="${NIRI_XMB_REPOSITORY:-amarinne/niri-xmb}"
VERSION="${NIRI_XMB_VERSION:-latest}"
INSTALL_DIR="${NIRI_XMB_INSTALL_DIR:-${HOME}/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}"
CONFIG_DIR="${XDG_CONFIG_HOME:-${HOME}/.config}/niri-xmb"
SYSTEMD_DIR="${XDG_CONFIG_HOME:-${HOME}/.config}/systemd/user"
NIRI_CONFIG_PATH="${NIRI_CONFIG:-${XDG_CONFIG_HOME:-${HOME}/.config}/niri/config.kdl}"
NIRI_BLOCK_START='// >>> niri-xmb setup >>>'
NIRI_BLOCK_END='// <<< niri-xmb setup <<<'

usage() {
    cat <<'EOF'
Install, update, or remove niri-xmb.

Usage:
  setup.sh [OPTIONS]
  setup.sh install [OPTIONS]
  setup.sh update [OPTIONS]
  setup.sh uninstall [--install-dir DIR] [--purge]

Install options:
  --version TAG       Install a release tag instead of the latest release.
  --install-dir DIR   Install the binary in DIR.
  --init-config       Create config.toml from the full example.
  --no-niri-config    Do not add the managed Niri spawn-at-startup block.
  --no-service        Do not install the optional systemd user service.

Uninstall options:
  --install-dir DIR   Remove the binary from DIR.
  --purge             Also remove ~/.config/niri-xmb.

Environment:
  NIRI_XMB_REPOSITORY   GitHub repository (default: amarinne/niri-xmb)
  NIRI_XMB_VERSION      Release tag or "latest"
  NIRI_XMB_INSTALL_DIR  Binary directory (default: ~/.local/bin)
EOF
}

action=install
case "${1:-}" in
    install|uninstall)
        action=$1
        shift
        ;;
    update)
        action=install
        shift
        ;;
esac

install_service=true
manage_niri_config=true
init_config=false
purge=false
while [ "$#" -gt 0 ]; do
    case "$1" in
        --version)
            [ "$#" -ge 2 ] || { echo "error: --version needs a tag" >&2; exit 2; }
            VERSION=$2
            shift 2
            ;;
        --install-dir)
            [ "$#" -ge 2 ] || { echo "error: --install-dir needs a directory" >&2; exit 2; }
            INSTALL_DIR=$2
            shift 2
            ;;
        --no-service)
            install_service=false
            shift
            ;;
        --init-config)
            init_config=true
            shift
            ;;
        --no-niri-config)
            manage_niri_config=false
            shift
            ;;
        --purge)
            purge=true
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown option: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

nl='
'
cr=$(printf '\r')
case "$INSTALL_DIR" in
    "")
        echo "error: --install-dir must not be empty" >&2
        exit 2
        ;;
    *"$nl"*|*"$cr"*)
        echo "error: --install-dir must not contain newline or carriage return characters" >&2
        exit 2
        ;;
esac

normalize_abs_path() {
    path=$1
    case "$path" in
        /*) ;;
        *) path="${PWD%/}/$path" ;;
    esac
    RAW_PATH="$path" awk 'BEGIN {
        p = ENVIRON["RAW_PATH"]
        n = split(p, parts, "/")
        depth = 0
        for (i = 1; i <= n; i++) {
            seg = parts[i]
            if (seg == "" || seg == ".") continue
            if (seg == "..") {
                if (depth > 0) depth--
                continue
            }
            stack[++depth] = seg
        }
        if (depth == 0) {
            print "/"
        } else {
            out = ""
            for (i = 1; i <= depth; i++) out = out "/" stack[i]
            print out
        }
    }'
}

INSTALL_DIR=$(normalize_abs_path "$INSTALL_DIR")

# Systemd expands % specifiers in ExecStart, not $ in the executable token.
systemd_escape() {
    printf '%s\n' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g; s/%/%%/g'
}

# Desktop Entry unescapes strings before Exec quote parsing and % field codes.
desktop_escape() {
    printf '%s\n' "$1" | sed 's/\\/\\\\\\\\/g; s/"/\\\\"/g; s/\$/\\\\$/g; s/`/\\\\`/g; s/%/%%/g'
}

resolve_niri_config_target() {
    if [ -L "$NIRI_CONFIG_PATH" ]; then
        if [ ! -e "$NIRI_CONFIG_PATH" ]; then
            echo "error: Niri config symlink is broken: $NIRI_CONFIG_PATH" >&2
            exit 1
        fi
        real_target=$(readlink -f -- "$NIRI_CONFIG_PATH")
    else
        real_target="$NIRI_CONFIG_PATH"
    fi
    if [ -e "$real_target" ]; then
        if [ ! -f "$real_target" ]; then
            echo "error: Niri config is not a regular file: $real_target" >&2
            exit 1
        fi
        if [ ! -r "$real_target" ]; then
            echo "error: Niri config is not readable: $real_target" >&2
            exit 1
        fi
    fi
    printf '%s\n' "$real_target"
}

has_niri_block_marker() {
    grep -Fxq -- "$NIRI_BLOCK_START" "$1" || grep -Fxq -- "$NIRI_BLOCK_END" "$1"
}

remove_niri_block() {
    source_file=$1
    output_file=$2
    NIRI_START="$NIRI_BLOCK_START" NIRI_END="$NIRI_BLOCK_END" awk '
        BEGIN {
            start = ENVIRON["NIRI_START"]
            end = ENVIRON["NIRI_END"]
            managed = 0
            blocks = 0
            bad = 0
        }
        $0 == start {
            if (managed || blocks > 0) { bad = 1; exit 1 }
            managed = 1
            blocks++
            next
        }
        $0 == end {
            if (!managed) { bad = 1; exit 1 }
            managed = 0
            next
        }
        !managed { print }
        END {
            if (bad || managed) exit 1
        }
    ' "$source_file" >"$output_file"
}

validate_niri_block() {
    real_target=$1
    [ -e "$real_target" ] || return 0
    has_niri_block_marker "$real_target" || return 0
    if ! remove_niri_block "$real_target" /dev/null; then
        echo "error: malformed or duplicate niri-xmb marker block in $NIRI_CONFIG_PATH; original file kept" >&2
        exit 1
    fi
}

remove_niri_config_entry() {
    real_target=$(resolve_niri_config_target)
    [ -e "$real_target" ] || return 0
    has_niri_block_marker "$real_target" || return 0
    orig_mode=$(stat -c '%a' -- "$real_target")
    target_dir=$(dirname -- "$real_target")
    candidate=$(mktemp "$target_dir/.niri-xmb-config.XXXXXX")
    if ! remove_niri_block "$real_target" "$candidate"; then
        rm -- "$candidate"
        echo "error: malformed or duplicate niri-xmb marker block in $NIRI_CONFIG_PATH; original file kept" >&2
        exit 1
    fi
    chmod "$orig_mode" -- "$candidate"
    mv -- "$candidate" "$real_target"
    echo "Removed managed Niri config block from $NIRI_CONFIG_PATH"
}

if [ "$action" = uninstall ]; then
    [ "$init_config" = false ] || { echo "error: --init-config only works with install" >&2; exit 2; }
    [ "$install_service" = true ] || { echo "error: --no-service only works with install" >&2; exit 2; }

    if [ "$manage_niri_config" = true ]; then
        niri_target=$(resolve_niri_config_target)
        validate_niri_block "$niri_target"
    fi

    if command -v systemctl >/dev/null 2>&1; then
        systemctl --user disable --now niri-xmb.service >/dev/null 2>&1 || true
    fi
    if [ -x "$INSTALL_DIR/niri-xmb" ]; then
        "$INSTALL_DIR/niri-xmb" quit >/dev/null 2>&1 || true
    fi
    for target_path in \
        "$INSTALL_DIR/niri-xmb" \
        "$INSTALL_DIR/niri-xmb-config-studio" \
        "$SYSTEMD_DIR/niri-xmb.service" \
        "$DATA_DIR/applications/niri-xmb-config-studio.desktop" \
        "$DATA_DIR/icons/hicolor/scalable/apps/niri-xmb-config-studio.svg" \
        "$DATA_DIR/niri-xmb/udev/60-niri-xmb-gamepad.rules" \
        "$DATA_DIR/niri-xmb/udev/61-niri-xmb-flydigi-usb.rules" \
        "$DATA_DIR/niri-xmb/scripts/install-udev-rule.sh"; do
        if [ -e "$target_path" ] || [ -L "$target_path" ]; then
            rm -- "$target_path"
        fi
    done
    for empty_dir in \
        "$DATA_DIR/niri-xmb/udev" \
        "$DATA_DIR/niri-xmb/scripts" \
        "$DATA_DIR/niri-xmb"; do
        if [ -d "$empty_dir" ]; then
            rmdir -- "$empty_dir" 2>/dev/null || true
        fi
    done
    if [ "$manage_niri_config" = true ]; then
        remove_niri_config_entry
    fi
    if [ "$purge" = true ]; then
        if [ -e "$CONFIG_DIR" ] || [ -L "$CONFIG_DIR" ]; then
            rm -r -- "$CONFIG_DIR"
        fi
        echo "Removed $CONFIG_DIR"
    fi
    if command -v systemctl >/dev/null 2>&1; then
        systemctl --user daemon-reload >/dev/null 2>&1 || true
    fi
    echo "Uninstalled niri-xmb"
    [ "$purge" = true ] || echo "Kept user files in $CONFIG_DIR"
    exit 0
fi

[ "$purge" = false ] || { echo "error: --purge only works with uninstall" >&2; exit 2; }

for command in curl tar sha256sum install awk grep sed readlink stat; do
    command -v "$command" >/dev/null 2>&1 || {
        echo "error: required command not found: $command" >&2
        exit 1
    }
done

if [ "$manage_niri_config" = true ]; then
    niri_target=$(resolve_niri_config_target)
    validate_niri_block "$niri_target"
fi

case "$(uname -s):$(uname -m)" in
    Linux:x86_64|Linux:amd64) arch=x86_64 ;;
    Linux:aarch64|Linux:arm64) arch=aarch64 ;;
    *)
        echo "error: unsupported platform: $(uname -s) $(uname -m)" >&2
        exit 1
        ;;
esac

archive="niri-xmb-linux-${arch}.tar.gz"
if [ "$VERSION" = latest ]; then
    release_url="https://github.com/${REPOSITORY}/releases/latest/download"
else
    release_url="https://github.com/${REPOSITORY}/releases/download/${VERSION}"
fi
release_url="${NIRI_XMB_RELEASE_URL:-$release_url}"

download() {
    output=$1
    url=$2
    if [ -n "${NIRI_XMB_RELEASE_URL:-}" ]; then
        curl --fail --location --silent --show-error --output "$output" "$url"
    else
        curl --fail --location --silent --show-error --proto '=https' --tlsv1.2 \
            --output "$output" "$url"
    fi
}

tmp_dir=$(mktemp -d)
trap '[ ! -d "$tmp_dir" ] || rm -r -- "$tmp_dir"' EXIT HUP INT TERM

echo "Downloading ${archive}..."
download "$tmp_dir/$archive" "$release_url/$archive"
download "$tmp_dir/SHA256SUMS" "$release_url/SHA256SUMS"

expected=$(awk -v file="$archive" '$2 == file || $2 == "*" file { print $1; exit }' "$tmp_dir/SHA256SUMS")
[ -n "$expected" ] || {
    echo "error: checksum missing for $archive" >&2
    exit 1
}
actual=$(sha256sum "$tmp_dir/$archive" | awk '{ print $1 }')
[ "$actual" = "$expected" ] || {
    echo "error: checksum failed for $archive" >&2
    exit 1
}

mkdir -p -- "$tmp_dir/package"
tar -xzf "$tmp_dir/$archive" -C "$tmp_dir/package"
[ -x "$tmp_dir/package/niri-xmb" ] || {
    echo "error: release archive has no niri-xmb binary" >&2
    exit 1
}

install -d -- "$INSTALL_DIR" "$CONFIG_DIR/themes"
install_result=Installed
if [ -x "$INSTALL_DIR/niri-xmb" ]; then
    install_result=Updated
fi
binary_tmp=$(mktemp "$INSTALL_DIR/.niri-xmb.XXXXXX")
install -m 0755 -- "$tmp_dir/package/niri-xmb" "$binary_tmp"
mv -- "$binary_tmp" "$INSTALL_DIR/niri-xmb"

if [ -x "$tmp_dir/package/bin/niri-xmb-config-studio" ]; then
    install -d -- "$DATA_DIR/applications" \
        "$DATA_DIR/icons/hicolor/scalable/apps"
    studio_tmp=$(mktemp "$INSTALL_DIR/.niri-xmb-config-studio.XXXXXX")
    install -m 0755 -- "$tmp_dir/package/bin/niri-xmb-config-studio" "$studio_tmp"
    mv -- "$studio_tmp" "$INSTALL_DIR/niri-xmb-config-studio"
    escaped_desktop_binary=$(desktop_escape "$INSTALL_DIR/niri-xmb")
    DESKTOP_EXEC="Exec=\"${escaped_desktop_binary}\" gui" \
        awk '/^Exec=/{ print ENVIRON["DESKTOP_EXEC"]; next } { print }' \
        "$tmp_dir/package/share/applications/niri-xmb-config-studio.desktop" \
        >"$tmp_dir/niri-xmb-config-studio.desktop"
    install -m 0644 -- "$tmp_dir/niri-xmb-config-studio.desktop" \
        "$DATA_DIR/applications/niri-xmb-config-studio.desktop"
    install -m 0644 -- "$tmp_dir/package/share/icons/hicolor/scalable/apps/niri-xmb-config-studio.svg" \
        "$DATA_DIR/icons/hicolor/scalable/apps/niri-xmb-config-studio.svg"
    echo "${install_result} config studio helper (launch with: niri-xmb gui)"
fi

udev_installed=false
if [ -d "$tmp_dir/package/udev" ]; then
    for rule in "$tmp_dir/package/udev/"*.rules; do
        [ -f "$rule" ] || continue
        install -d -- "$DATA_DIR/niri-xmb/udev"
        install -m 0644 -- "$rule" "$DATA_DIR/niri-xmb/udev/$(basename -- "$rule")"
        udev_installed=true
    done
    if [ "$udev_installed" = true ] && [ -f "$tmp_dir/package/scripts/install-udev-rule.sh" ]; then
        install -d -- "$DATA_DIR/niri-xmb/scripts"
        install -m 0755 -- "$tmp_dir/package/scripts/install-udev-rule.sh" \
            "$DATA_DIR/niri-xmb/scripts/install-udev-rule.sh"
    fi
fi

if [ ! -e "$CONFIG_DIR/config.toml.example" ]; then
    install -m 0644 -- "$tmp_dir/package/config/niri-xmb.toml.example" \
        "$CONFIG_DIR/config.toml.example"
fi
if [ "$init_config" = true ]; then
    if [ -e "$CONFIG_DIR/config.toml" ]; then
        echo "Kept existing config: $CONFIG_DIR/config.toml"
    else
        install -m 0644 -- "$tmp_dir/package/config/niri-xmb.toml.example" \
            "$CONFIG_DIR/config.toml"
        echo "Created $CONFIG_DIR/config.toml"
    fi
fi
for theme in "$tmp_dir/package/themes/"*.toml; do
    [ -f "$theme" ] || continue
    name=$(basename -- "$theme")
    if [ ! -e "$CONFIG_DIR/themes/$name" ]; then
        install -m 0644 -- "$theme" "$CONFIG_DIR/themes/$name"
    fi
done

if [ "$install_service" = true ]; then
    install -d -- "$SYSTEMD_DIR"
    escaped_systemd_binary=$(systemd_escape "$INSTALL_DIR/niri-xmb")
    EXEC_START="ExecStart=\"${escaped_systemd_binary}\" daemon" \
        awk '/^ExecStart=/{ print ENVIRON["EXEC_START"]; next } { print }' \
        "$tmp_dir/package/niri-xmb.service" >"$tmp_dir/niri-xmb.service"
    install -m 0644 -- "$tmp_dir/niri-xmb.service" "$SYSTEMD_DIR/niri-xmb.service"
    if command -v systemctl >/dev/null 2>&1; then
        systemctl --user daemon-reload >/dev/null 2>&1 || true
    fi
fi

if [ "$manage_niri_config" = true ]; then
    real_target=$(resolve_niri_config_target)
    niri_config_dir=$(dirname -- "$NIRI_CONFIG_PATH")
    real_target_dir=$(dirname -- "$real_target")
    if [ -e "$real_target" ]; then
        orig_mode=$(stat -c '%a' -- "$real_target")
        target_exists=true
    else
        orig_mode=0644
        target_exists=false
    fi

    if [ "$target_exists" = true ] && has_niri_block_marker "$real_target"; then
        base_config="$tmp_dir/niri-config-base.kdl"
        if ! remove_niri_block "$real_target" "$base_config"; then
            echo "error: malformed or duplicate niri-xmb marker block in $NIRI_CONFIG_PATH; original file kept" >&2
            exit 1
        fi
    elif [ -d "$niri_config_dir" ] && grep -ERq --include='*.kdl' \
        '^[[:space:]]*spawn-at-startup[[:space:]].*niri-xmb.*daemon' \
        "$niri_config_dir"; then
        base_config=
        echo "Kept existing niri-xmb spawn-at-startup line in $NIRI_CONFIG_PATH"
    elif [ "$target_exists" = true ]; then
        base_config="$real_target"
    else
        base_config=/dev/null
    fi

    if [ -n "$base_config" ]; then
        install -d -- "$real_target_dir"
        escaped_binary=$(printf '%s\n' "$INSTALL_DIR/niri-xmb" | sed 's/\\/\\\\/g; s/"/\\"/g')
        candidate=$(mktemp "$real_target_dir/.niri-xmb-config.XXXXXX")
        awk '1; END { if (NR && length($0)) print "" }' "$base_config" >"$candidate"
        {
            echo "$NIRI_BLOCK_START"
            echo "spawn-at-startup \"$escaped_binary\" \"daemon\""
            echo "$NIRI_BLOCK_END"
        } >>"$candidate"
        if command -v niri >/dev/null 2>&1 && ! niri validate --config "$candidate"; then
            rm -- "$candidate"
            echo "error: Niri rejected generated config; original file kept" >&2
            exit 1
        fi
        chmod "$orig_mode" -- "$candidate"
        mv -- "$candidate" "$real_target"
        echo "Updated $NIRI_CONFIG_PATH"
    fi
fi

echo "$install_result niri-xmb at $INSTALL_DIR/niri-xmb"
echo "Default settings auto-detect connected Niri outputs."
if [ "$manage_niri_config" = true ]; then
    echo "Reload Niri to start niri-xmb."
else
    echo "Add this line to your Niri config:"
    echo "  spawn-at-startup \"$INSTALL_DIR/niri-xmb\" \"daemon\""
fi
echo "Optional config template: $CONFIG_DIR/config.toml.example"
if [ "$udev_installed" = true ] && [ -x "$DATA_DIR/niri-xmb/scripts/install-udev-rule.sh" ]; then
    echo "Optional gamepad/Flydigi udev rules: sudo \"$DATA_DIR/niri-xmb/scripts/install-udev-rule.sh\""
fi
