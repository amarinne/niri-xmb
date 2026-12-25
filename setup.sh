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
  setup.sh uninstall [--install-dir DIR] [--purge] [--no-niri]

Install options:
  --version TAG              Install a release tag instead of the latest release.
  --install-dir DIR          Install binaries in DIR (default: ~/.local/bin).
  --init-config              Create config.toml from the full example.
  --no-studio                Skip Config Studio binary, desktop entry, and icon.
  --noctalia                 Install the Noctalia v5 bar plugin and configure bars_enabled = false.
  --gamepad                  Stage the generic gamepad udev rule and helper.
  --flydigi                  Stage the FlyDigi USB udev rule and helper.
  --autostart=MODE           Autostart mode: auto (default), systemd, niri, or none.
  --no-niri                  Alias for --autostart=none (install) or skip Niri edit (uninstall).
  --uninstall                Remove niri-xmb (same as the uninstall subcommand).

Uninstall options:
  --install-dir DIR          Remove binaries from DIR.
  --purge                    Also remove ~/.config/niri-xmb.
  --no-niri                  Do not edit Niri config.kdl.

Environment:
  NIRI_XMB_REPOSITORY        GitHub repository (default: amarinne/niri-xmb)
  NIRI_XMB_VERSION           Release tag or "latest"
  NIRI_XMB_INSTALL_DIR       Binary directory (default: ~/.local/bin)
EOF
}

action=install
subcommand_is_update=false
case "${1:-}" in
    install|uninstall)
        action=$1
        shift
        ;;
    update)
        action=install
        subcommand_is_update=true
        shift
        ;;
esac

install_studio=true
install_noctalia=false
install_gamepad=false
install_flydigi=false
autostart_mode=auto
autostart_explicit=false
autostart_flag_used=false
no_niri_config=false
no_service=false
init_config=false
purge=false
explicit_flags=false

validate_autostart_mode() {
    case "$1" in
        auto|systemd|niri|none) return 0 ;;
        *)
            echo "error: invalid --autostart mode: $1 (expected auto, systemd, niri, or none)" >&2
            exit 2
            ;;
    esac
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --version)
            [ "$#" -ge 2 ] || { echo "error: --version needs a tag" >&2; exit 2; }
            VERSION=$2
            shift 2
            ;;
        --version=*)
            VERSION=${1#--version=}
            [ -n "$VERSION" ] || { echo "error: --version needs a tag" >&2; exit 2; }
            shift
            ;;
        --install-dir)
            [ "$#" -ge 2 ] || { echo "error: --install-dir needs a directory" >&2; exit 2; }
            INSTALL_DIR=$2
            shift 2
            ;;
        --install-dir=*)
            INSTALL_DIR=${1#--install-dir=}
            shift
            ;;
        --uninstall)
            action=uninstall
            shift
            ;;
        --init-config)
            init_config=true
            explicit_flags=true
            shift
            ;;
        --no-studio)
            install_studio=false
            explicit_flags=true
            shift
            ;;
        --noctalia)
            install_noctalia=true
            explicit_flags=true
            shift
            ;;
        --gamepad)
            install_gamepad=true
            explicit_flags=true
            shift
            ;;
        --flydigi)
            install_flydigi=true
            explicit_flags=true
            shift
            ;;
        --autostart=*)
            mode=${1#--autostart=}
            validate_autostart_mode "$mode"
            autostart_mode=$mode
            autostart_explicit=true
            autostart_flag_used=true
            explicit_flags=true
            shift
            ;;
        --autostart)
            [ "$#" -ge 2 ] || { echo "error: --autostart needs a mode (auto, systemd, niri, none)" >&2; exit 2; }
            validate_autostart_mode "$2"
            autostart_mode=$2
            autostart_explicit=true
            autostart_flag_used=true
            explicit_flags=true
            shift 2
            ;;
        --no-niri)
            autostart_mode=none
            autostart_explicit=true
            no_niri_config=true
            explicit_flags=true
            shift
            ;;
        --no-niri-config)
            no_niri_config=true
            explicit_flags=true
            shift
            ;;
        --no-service)
            no_service=true
            explicit_flags=true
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

prompt_yn() {
    printf '%s [y/N] ' "$1"
    if IFS= read -r reply; then
        case "$reply" in
            [Yy]|[Yy][Ee][Ss]) return 0 ;;
        esac
    fi
    return 1
}

find_niri_socket() {
    if [ -n "${NIRI_SOCKET:-}" ] && [ -S "$NIRI_SOCKET" ]; then
        printf '%s\n' "$NIRI_SOCKET"
        return 0
    fi
    if [ -n "${XDG_RUNTIME_DIR:-}" ] && [ -d "$XDG_RUNTIME_DIR" ]; then
        for sock in "$XDG_RUNTIME_DIR"/niri.wayland-*.sock; do
            if [ -S "$sock" ]; then
                printf '%s\n' "$sock"
                return 0
            fi
        done
    fi
    return 1
}

systemd_user_available() {
    command -v systemctl >/dev/null 2>&1 || return 1
    systemctl --user show-environment >/dev/null 2>&1
}

niri_service_active() {
    command -v systemctl >/dev/null 2>&1 || return 1
    systemctl --user is-active --quiet niri.service 2>/dev/null
}

niri_service_loaded() {
    command -v systemctl >/dev/null 2>&1 || return 1
    load_state=$(systemctl --user show -p LoadState --value niri.service 2>/dev/null || true)
    [ "$load_state" = "loaded" ]
}

systemd_niri_available() {
    systemd_user_available || return 1
    if niri_service_active; then
        return 0
    fi
    if find_niri_socket >/dev/null 2>&1; then
        # Live Niri session is running without niri.service; use Niri autostart.
        return 1
    fi
    niri_service_loaded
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

# Inspect only the active Niri config and files referenced via KDL include statements.
niri_config_has_autostart() {
    root_path=$(normalize_abs_path "$1")
    queue="$root_path"
    visited=""
    depth_count=0

    while [ -n "$queue" ] && [ "$depth_count" -lt 32 ]; do
        case "$queue" in
            *"$nl"*)
                curr=${queue%%"$nl"*}
                queue=${queue#*"$nl"}
                ;;
            *)
                curr=$queue
                queue=""
                ;;
        esac
        [ -n "$curr" ] || continue
        case "${nl}${visited}${nl}" in
            *"${nl}${curr}${nl}"*) continue ;;
        esac
        visited="${visited}${nl}${curr}"
        depth_count=$((depth_count + 1))

        if [ ! -f "$curr" ] || [ ! -r "$curr" ]; then
            continue
        fi
        if grep -Eq '^[[:space:]]*spawn-at-startup[[:space:]].*niri-xmb.*daemon' "$curr"; then
            return 0
        fi

        curr_dir=$(dirname -- "$curr")
        includes=$(awk '
            /^[[:space:]]*\/\// { next }
            /^[[:space:]]*include([[:space:]]|$)/ {
                line = $0
                sub(/\/\/.*$/, "", line)
                if (match(line, /"[^"]+"/)) {
                    path = substr(line, RSTART + 1, RLENGTH - 2)
                    if (path != "") print path
                }
            }
        ' "$curr")
        if [ -n "$includes" ]; then
            old_ifs=$IFS
            IFS=$nl
            for inc in $includes; do
                IFS=$old_ifs
                case "$inc" in
                    "~/"*) inc="${HOME}/${inc#~/}" ;;
                    /*) ;;
                    *) inc="${curr_dir}/${inc}" ;;
                esac
                inc=$(normalize_abs_path "$inc")
                if [ -n "$queue" ]; then
                    queue="${queue}${nl}${inc}"
                else
                    queue="$inc"
                fi
                IFS=$nl
            done
            IFS=$old_ifs
        fi
    done
    return 1
}

tmp_dir=""
niri_validate_tmp=""
niri_replace_tmp=""
cleanup() {
    if [ -n "$niri_validate_tmp" ] && [ -e "$niri_validate_tmp" ]; then
        rm -- "$niri_validate_tmp"
    fi
    if [ -n "$niri_replace_tmp" ] && [ -e "$niri_replace_tmp" ]; then
        rm -- "$niri_replace_tmp"
    fi
    if [ -n "$tmp_dir" ] && [ -d "$tmp_dir" ]; then
        rm -r -- "$tmp_dir"
    fi
}
trap cleanup EXIT HUP INT TERM

# Replace real_target from an already-validated candidate in the logical config dir,
# preserving file permissions and any symlink at NIRI_CONFIG_PATH.
apply_niri_candidate() {
    real_target=$1
    orig_mode=$2
    logical_dir=$(dirname -- "$NIRI_CONFIG_PATH")
    real_target_dir=$(dirname -- "$real_target")

    logical_real=$(readlink -f -- "$logical_dir" 2>/dev/null || printf '%s\n' "$logical_dir")
    target_real=$(readlink -f -- "$real_target_dir" 2>/dev/null || printf '%s\n' "$real_target_dir")

    if [ "$logical_real" = "$target_real" ]; then
        chmod "$orig_mode" -- "$niri_validate_tmp"
        mv -- "$niri_validate_tmp" "$real_target"
        niri_validate_tmp=""
    else
        niri_replace_tmp=$(mktemp "$real_target_dir/.niri-xmb-config.XXXXXX")
        cp -- "$niri_validate_tmp" "$niri_replace_tmp"
        chmod "$orig_mode" -- "$niri_replace_tmp"
        mv -- "$niri_replace_tmp" "$real_target"
        niri_replace_tmp=""
        rm -- "$niri_validate_tmp"
        niri_validate_tmp=""
    fi
}

remove_niri_config_entry() {
    [ -e "$NIRI_CONFIG_PATH" ] || [ -L "$NIRI_CONFIG_PATH" ] || return 0
    real_target=$(resolve_niri_config_target)
    [ -e "$real_target" ] || return 0
    has_niri_block_marker "$real_target" || return 0
    orig_mode=$(stat -c '%a' -- "$real_target")
    logical_dir=$(dirname -- "$NIRI_CONFIG_PATH")
    niri_validate_tmp=$(mktemp "$logical_dir/.niri-xmb-validate.XXXXXX")
    if ! remove_niri_block "$real_target" "$niri_validate_tmp"; then
        rm -- "$niri_validate_tmp"
        niri_validate_tmp=""
        echo "error: malformed or duplicate niri-xmb marker block in $NIRI_CONFIG_PATH; original file kept" >&2
        exit 1
    fi
    apply_niri_candidate "$real_target" "$orig_mode"
    echo "Removed managed Niri config block from $NIRI_CONFIG_PATH"
}

if [ "$action" = uninstall ]; then
    [ "$init_config" = false ] || { echo "error: --init-config only works with install" >&2; exit 2; }
    [ "$install_studio" = true ] || { echo "error: --no-studio only works with install" >&2; exit 2; }
    [ "$install_noctalia" = false ] || { echo "error: --noctalia only works with install" >&2; exit 2; }
    [ "$install_gamepad" = false ] || { echo "error: --gamepad only works with install" >&2; exit 2; }
    [ "$install_flydigi" = false ] || { echo "error: --flydigi only works with install" >&2; exit 2; }
    [ "$no_service" = false ] || { echo "error: --no-service only works with install" >&2; exit 2; }
    [ "$autostart_flag_used" = false ] || { echo "error: --autostart only works with install" >&2; exit 2; }

    if [ "$no_niri_config" = false ] && { [ -e "$NIRI_CONFIG_PATH" ] || [ -L "$NIRI_CONFIG_PATH" ]; }; then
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
    if [ -e "$DATA_DIR/niri-xmb/noctalia-v5/plugins/niri-xmb" ] || [ -L "$DATA_DIR/niri-xmb/noctalia-v5/plugins/niri-xmb" ]; then
        rm -r -- "$DATA_DIR/niri-xmb/noctalia-v5/plugins/niri-xmb"
    fi
    for empty_dir in \
        "$DATA_DIR/niri-xmb/noctalia-v5/plugins" \
        "$DATA_DIR/niri-xmb/noctalia-v5" \
        "$DATA_DIR/niri-xmb/udev" \
        "$DATA_DIR/niri-xmb/scripts" \
        "$DATA_DIR/niri-xmb"; do
        if [ -d "$empty_dir" ]; then
            rmdir -- "$empty_dir" 2>/dev/null || true
        fi
    done
    if [ "$no_niri_config" = false ]; then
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

if [ "$subcommand_is_update" = false ] && [ "$explicit_flags" = false ] && [ -t 0 ] && [ -t 1 ]; then
    echo "Default install: niri-xmb panel and Config Studio."
    echo "Optional add-ons:"
    if prompt_yn "  Install Noctalia v5 bar plugin?"; then
        install_noctalia=true
    fi
    if prompt_yn "  Stage generic gamepad udev rule?"; then
        install_gamepad=true
    fi
    if prompt_yn "  Stage FlyDigi USB udev rule?"; then
        install_flydigi=true
    fi
fi

# Resolve a single autostart path so systemd and Niri KDL never conflict.
if [ "$autostart_explicit" = false ] && [ "$no_niri_config" = true ] && [ "$no_service" = true ]; then
    autostart_mode=none
fi

case "$autostart_mode" in
    none)
        resolved_autostart=none
        ;;
    systemd)
        resolved_autostart=systemd
        ;;
    niri)
        resolved_autostart=niri
        ;;
    auto)
        if [ "$no_service" = false ] && systemd_niri_available; then
            resolved_autostart=systemd
        elif [ "$no_niri_config" = false ]; then
            resolved_autostart=niri
        else
            resolved_autostart=none
        fi
        ;;
esac

tmp_dir=$(mktemp -d)

# Validate and prepare any Niri KDL mutation before downloading or writing files.
niri_config_missing=false
niri_autostart_kept=false
niri_config_action=none
niri_real_target=""
niri_orig_mode=0644
niri_unmanaged_conflict=false

if [ "$resolved_autostart" = niri ]; then
    if [ ! -e "$NIRI_CONFIG_PATH" ] && [ ! -L "$NIRI_CONFIG_PATH" ]; then
        niri_config_missing=true
    else
        niri_real_target=$(resolve_niri_config_target)
        validate_niri_block "$niri_real_target"
        niri_orig_mode=$(stat -c '%a' -- "$niri_real_target")

        if has_niri_block_marker "$niri_real_target"; then
            base_config="$tmp_dir/niri-config-base.kdl"
            if ! remove_niri_block "$niri_real_target" "$base_config"; then
                echo "error: malformed or duplicate niri-xmb marker block in $NIRI_CONFIG_PATH; original file kept" >&2
                exit 1
            fi
        elif niri_config_has_autostart "$NIRI_CONFIG_PATH"; then
            niri_autostart_kept=true
            base_config=""
        else
            base_config="$niri_real_target"
        fi

        if [ -n "$base_config" ]; then
            logical_dir=$(dirname -- "$NIRI_CONFIG_PATH")
            escaped_binary=$(printf '%s\n' "$INSTALL_DIR/niri-xmb" | sed 's/\\/\\\\/g; s/"/\\"/g')
            niri_validate_tmp=$(mktemp "$logical_dir/.niri-xmb-validate.XXXXXX")
            awk '1; END { if (NR && length($0)) print "" }' "$base_config" >"$niri_validate_tmp"
            {
                echo "$NIRI_BLOCK_START"
                echo "spawn-at-startup \"$escaped_binary\" \"daemon\""
                echo "$NIRI_BLOCK_END"
            } >>"$niri_validate_tmp"
            if command -v niri >/dev/null 2>&1; then
                if ! niri validate --config "$niri_validate_tmp" >"$tmp_dir/niri-validate.log" 2>&1; then
                    cat "$tmp_dir/niri-validate.log" >&2
                    rm -- "$niri_validate_tmp"
                    niri_validate_tmp=""
                    echo "error: Niri rejected generated config; original file kept" >&2
                    exit 1
                fi
            fi
            niri_config_action=update
        fi
    fi
elif [ "$resolved_autostart" = systemd ]; then
    if [ -e "$NIRI_CONFIG_PATH" ] || [ -L "$NIRI_CONFIG_PATH" ]; then
        niri_real_target=$(resolve_niri_config_target)
        validate_niri_block "$niri_real_target"
        if has_niri_block_marker "$niri_real_target"; then
            niri_orig_mode=$(stat -c '%a' -- "$niri_real_target")
            logical_dir=$(dirname -- "$NIRI_CONFIG_PATH")
            niri_validate_tmp=$(mktemp "$logical_dir/.niri-xmb-validate.XXXXXX")
            if ! remove_niri_block "$niri_real_target" "$niri_validate_tmp"; then
                rm -- "$niri_validate_tmp"
                niri_validate_tmp=""
                echo "error: malformed or duplicate niri-xmb marker block in $NIRI_CONFIG_PATH; original file kept" >&2
                exit 1
            fi
            if command -v niri >/dev/null 2>&1; then
                if ! niri validate --config "$niri_validate_tmp" >"$tmp_dir/niri-validate.log" 2>&1; then
                    cat "$tmp_dir/niri-validate.log" >&2
                    rm -- "$niri_validate_tmp"
                    niri_validate_tmp=""
                    echo "error: Niri rejected config after removing niri-xmb block; original file kept" >&2
                    exit 1
                fi
            fi
            niri_config_action=remove
        elif niri_config_has_autostart "$NIRI_CONFIG_PATH"; then
            niri_unmanaged_conflict=true
        fi
    fi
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

if [ "$install_noctalia" = true ] && [ ! -d "$tmp_dir/package/share/niri-xmb/noctalia-v5/plugins/niri-xmb" ]; then
    echo "error: release archive does not include the Noctalia v5 plugin" >&2
    exit 1
fi
if [ "$install_gamepad" = true ] && [ ! -f "$tmp_dir/package/udev/60-niri-xmb-gamepad.rules" ]; then
    echo "error: release archive does not include 60-niri-xmb-gamepad.rules" >&2
    exit 1
fi
if [ "$install_flydigi" = true ] && [ ! -f "$tmp_dir/package/udev/61-niri-xmb-flydigi-usb.rules" ]; then
    echo "error: release archive does not include 61-niri-xmb-flydigi-usb.rules" >&2
    exit 1
fi

install -d -- "$INSTALL_DIR" "$CONFIG_DIR/themes"
install_result=Installed
if [ -x "$INSTALL_DIR/niri-xmb" ]; then
    install_result=Updated
fi
binary_tmp=$(mktemp "$INSTALL_DIR/.niri-xmb.XXXXXX")
install -m 0755 -- "$tmp_dir/package/niri-xmb" "$binary_tmp"
mv -- "$binary_tmp" "$INSTALL_DIR/niri-xmb"

# `update` keeps an install without Config Studio that way.
if [ "$subcommand_is_update" = true ] && [ "$install_result" = Updated ] &&
    [ ! -e "$INSTALL_DIR/niri-xmb-config-studio" ]; then
    install_studio=false
fi

studio_installed=false
if [ "$install_studio" = true ] && [ -x "$tmp_dir/package/bin/niri-xmb-config-studio" ]; then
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
    studio_installed=true
fi

if [ ! -e "$CONFIG_DIR/config.toml.example" ] && [ -f "$tmp_dir/package/config/niri-xmb.toml.example" ]; then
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

# An installed plugin has to match the daemon, so every update refreshes it.
# A symlink is the user's own checkout; leave that alone.
refresh_noctalia=false
noctalia_plugins_dir="$DATA_DIR/niri-xmb/noctalia-v5/plugins"
noctalia_dest="$noctalia_plugins_dir/niri-xmb"
noctalia_config_created=false
noctalia_config_reminder=false
if [ "$install_noctalia" = false ] && [ -d "$noctalia_dest" ] && [ ! -L "$noctalia_dest" ] &&
    [ -d "$tmp_dir/package/share/niri-xmb/noctalia-v5/plugins/niri-xmb" ]; then
    refresh_noctalia=true
fi
if [ "$install_noctalia" = true ] || [ "$refresh_noctalia" = true ]; then
    install -d -- "$noctalia_plugins_dir"
    if [ -e "$noctalia_dest" ] || [ -L "$noctalia_dest" ]; then
        rm -r -- "$noctalia_dest"
    fi
    cp -r "$tmp_dir/package/share/niri-xmb/noctalia-v5/plugins/niri-xmb" "$noctalia_dest"
    echo "${install_result} Noctalia v5 plugin at $noctalia_dest"
fi
if [ "$install_noctalia" = true ]; then
    if [ ! -e "$CONFIG_DIR/config.toml" ]; then
        printf '%s\n' \
            '# Disable built-in bars when using the Noctalia v5 bar plugin.' \
            'bars_enabled = false' >"$CONFIG_DIR/config.toml"
        noctalia_config_created=true
        echo "Created $CONFIG_DIR/config.toml with bars_enabled = false"
    else
        noctalia_config_reminder=true
    fi
fi

udev_flags=""
if [ "$install_gamepad" = true ] || [ "$install_flydigi" = true ]; then
    install -d -- "$DATA_DIR/niri-xmb/udev"
    if [ "$install_gamepad" = true ]; then
        install -m 0644 -- "$tmp_dir/package/udev/60-niri-xmb-gamepad.rules" \
            "$DATA_DIR/niri-xmb/udev/60-niri-xmb-gamepad.rules"
        udev_flags="--gamepad"
    fi
    if [ "$install_flydigi" = true ]; then
        install -m 0644 -- "$tmp_dir/package/udev/61-niri-xmb-flydigi-usb.rules" \
            "$DATA_DIR/niri-xmb/udev/61-niri-xmb-flydigi-usb.rules"
        if [ -n "$udev_flags" ]; then
            udev_flags="$udev_flags --flydigi"
        else
            udev_flags="--flydigi"
        fi
    fi
    if [ -f "$tmp_dir/package/scripts/install-udev-rule.sh" ]; then
        install -d -- "$DATA_DIR/niri-xmb/scripts"
        install -m 0755 -- "$tmp_dir/package/scripts/install-udev-rule.sh" \
            "$DATA_DIR/niri-xmb/scripts/install-udev-rule.sh"
    fi
fi

daemon_started=false
systemd_enabled=false

if [ "$resolved_autostart" = systemd ]; then
    install -d -- "$SYSTEMD_DIR"
    escaped_systemd_binary=$(systemd_escape "$INSTALL_DIR/niri-xmb")
    EXEC_START="ExecStart=\"${escaped_systemd_binary}\" daemon" \
        awk '/^ExecStart=/{ print ENVIRON["EXEC_START"]; next } { print }' \
        "$tmp_dir/package/niri-xmb.service" >"$tmp_dir/niri-xmb.service"
    install -m 0644 -- "$tmp_dir/niri-xmb.service" "$SYSTEMD_DIR/niri-xmb.service"

    if [ "$niri_config_action" = remove ]; then
        apply_niri_candidate "$niri_real_target" "$niri_orig_mode"
        echo "Removed managed Niri config block from $NIRI_CONFIG_PATH"
    fi

    if systemd_user_available; then
        systemctl --user daemon-reload
        if systemctl --user is-active --quiet niri-xmb.service 2>/dev/null; then
            systemctl --user enable niri-xmb.service >/dev/null 2>&1 || true
            if systemctl --user restart niri-xmb.service; then
                systemd_enabled=true
                daemon_started=true
                echo "Restarted niri-xmb.service"
            fi
        elif niri_service_active; then
            if systemctl --user enable --now niri-xmb.service; then
                systemd_enabled=true
                daemon_started=true
                echo "Enabled and started niri-xmb.service"
            fi
        else
            if systemctl --user enable niri-xmb.service; then
                systemd_enabled=true
                echo "Enabled niri-xmb.service (starts with niri.service)"
            fi
        fi
    fi
elif [ "$resolved_autostart" = niri ]; then
    # Keep only one active autostart path if an older user service exists.
    if [ -e "$SYSTEMD_DIR/niri-xmb.service" ] || [ -L "$SYSTEMD_DIR/niri-xmb.service" ]; then
        if command -v systemctl >/dev/null 2>&1; then
            systemctl --user disable --now niri-xmb.service >/dev/null 2>&1 || true
        fi
        rm -- "$SYSTEMD_DIR/niri-xmb.service"
        if command -v systemctl >/dev/null 2>&1; then
            systemctl --user daemon-reload >/dev/null 2>&1 || true
        fi
    fi

    if [ "$niri_config_action" = update ]; then
        apply_niri_candidate "$niri_real_target" "$niri_orig_mode"
        echo "Updated $NIRI_CONFIG_PATH"
    elif [ "$niri_autostart_kept" = true ]; then
        echo "Kept existing niri-xmb spawn-at-startup line in $NIRI_CONFIG_PATH"
    elif [ "$niri_config_missing" = true ]; then
        echo "Skipped editing $NIRI_CONFIG_PATH (file does not exist; not creating a bare config)."
    fi

    if live_socket=$(find_niri_socket); then
        if NIRI_SOCKET="$live_socket" "$INSTALL_DIR/niri-xmb" restart >/dev/null 2>&1; then
            daemon_started=true
            echo "Started niri-xmb daemon in active Niri session"
        else
            echo "Note: could not start niri-xmb automatically; run: $INSTALL_DIR/niri-xmb restart"
        fi
    fi
fi

echo ""
echo "${install_result} niri-xmb at $INSTALL_DIR/niri-xmb"
if [ "$studio_installed" = true ]; then
    echo "${install_result} Config Studio at $INSTALL_DIR/niri-xmb-config-studio"
fi

if [ "$resolved_autostart" = systemd ]; then
    if [ "$systemd_enabled" = false ]; then
        echo "Enable the systemd user unit inside your session:"
        echo "  systemctl --user daemon-reload && systemctl --user enable --now niri-xmb.service"
    elif [ "$daemon_started" = false ]; then
        echo "Run inside Niri to start now: $INSTALL_DIR/niri-xmb restart (or log out and back in)."
    fi
    if [ "$niri_unmanaged_conflict" = true ]; then
        echo "Remove your manual niri-xmb spawn-at-startup line from $NIRI_CONFIG_PATH so only systemd starts it."
    fi
elif [ "$resolved_autostart" = niri ]; then
    if [ "$niri_config_missing" = true ]; then
        echo "Add this line to your Niri config once created:"
        echo "  spawn-at-startup \"$INSTALL_DIR/niri-xmb\" \"daemon\""
    fi
    if [ "$daemon_started" = false ]; then
        echo "Run inside Niri to start now: $INSTALL_DIR/niri-xmb restart (or log out and back in)."
    fi
else
    echo "Autostart skipped (--autostart=none). Start inside Niri with: $INSTALL_DIR/niri-xmb restart"
fi

echo ""
echo "Add this keybind to your Niri config to toggle the workspace panel:"
echo "  binds {"
echo "      Mod+Z { spawn \"niri-xmb\" \"toggle\"; }"
echo "  }"

echo ""
echo "Commands:"
echo "  niri-xmb toggle    Toggle the workspace panel"
echo "  niri-xmb status    Check daemon status"
if [ "$studio_installed" = true ]; then
    echo "  niri-xmb gui       Open Config Studio"
fi

if [ "$install_noctalia" = true ]; then
    echo ""
    echo "Noctalia v5 config snippet:"
    cat <<EOF
  [plugins]
  enabled = ["amarinne/niri-xmb"]

  [[plugins.source]]
  name = "niri-xmb"
  kind = "path"
  location = "$noctalia_plugins_dir"

  [bar.main]
  start = ["niri-xmb"]

  [widget.niri-xmb]
  type = "amarinne/niri-xmb:workspace-strip"
  capsule = false
  target_output = ""
  backend_command = "niri-xmb"
EOF
    if [ "$noctalia_config_reminder" = true ]; then
        echo "Set bars_enabled = false in $CONFIG_DIR/config.toml to disable built-in bars."
    fi
fi

if [ -n "$udev_flags" ] && [ -x "$DATA_DIR/niri-xmb/scripts/install-udev-rule.sh" ]; then
    echo ""
    echo "Install staged udev rule(s):"
    echo "  sudo \"$DATA_DIR/niri-xmb/scripts/install-udev-rule.sh\" $udev_flags"
fi
