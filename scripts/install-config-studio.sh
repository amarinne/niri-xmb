#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
prefix=${PREFIX:-$HOME/.local}
data_dir=${XDG_DATA_HOME:-$prefix/share}

nl='
'
cr=$(printf '\r')
for check_pair in "PREFIX:$prefix" "XDG_DATA_HOME:$data_dir"; do
    var_name=${check_pair%%:*}
    var_val=${check_pair#*:}
    case "$var_val" in
        "")
            echo "error: $var_name must not be empty" >&2
            exit 2
            ;;
        *"$nl"*|*"$cr"*)
            echo "error: $var_name must not contain newline or carriage return characters" >&2
            exit 2
            ;;
    esac
done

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

resolve_target_dir() {
    if command -v cargo >/dev/null 2>&1; then
        metadata=$(cargo metadata --manifest-path "$root/Cargo.toml" --no-deps --format-version 1 2>/dev/null || true)
        if [ -n "$metadata" ]; then
            if command -v jq >/dev/null 2>&1; then
                printf '%s\n' "$metadata" | jq -r .target_directory
                return
            elif command -v python3 >/dev/null 2>&1; then
                printf '%s\n' "$metadata" | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])'
                return
            fi
        fi
    fi
    printf '%s\n' "${CARGO_TARGET_DIR:-$root/target}"
}

# Desktop Entry unescapes strings before Exec quote parsing and % field codes.
desktop_escape() {
    printf '%s\n' "$1" | sed 's/\\/\\\\\\\\/g; s/"/\\\\"/g; s/\$/\\\\$/g; s/`/\\\\`/g; s/%/%%/g'
}

prefix=$(normalize_abs_path "$prefix")
data_dir=$(normalize_abs_path "$data_dir")
if [ -n "${BINARY:-}" ]; then
    binary=$BINARY
else
    target_dir=$(resolve_target_dir)
    binary="$target_dir/release/niri-xmb-config-studio"
fi

if [ ! -x "$binary" ]; then
    echo "error: build niri-xmb-config-studio first: cargo build --release -p niri-xmb-config-studio" >&2
    exit 1
fi

target_niri_xmb="$prefix/bin/niri-xmb"
if [ ! -x "$target_niri_xmb" ]; then
    echo "error: niri-xmb binary not found at $target_niri_xmb" >&2
    echo "hint: install niri-xmb first (for example: cargo build --release -p niri-xmb && install -Dm755 target/release/niri-xmb \"$target_niri_xmb\")" >&2
    exit 1
fi

tmp_dir=$(mktemp -d)
trap '[ ! -d "$tmp_dir" ] || rm -r -- "$tmp_dir"' EXIT HUP INT TERM

install -Dm755 -- "$binary" "$prefix/bin/niri-xmb-config-studio"
install -Dm644 -- "$root/assets/niri-xmb-config-studio.svg" \
    "$data_dir/icons/hicolor/scalable/apps/niri-xmb-config-studio.svg"
escaped_desktop_binary=$(desktop_escape "$target_niri_xmb")
DESKTOP_EXEC="Exec=\"${escaped_desktop_binary}\" gui" \
    awk '/^Exec=/{ print ENVIRON["DESKTOP_EXEC"]; next } { print }' \
    "$root/niri-xmb-config-studio.desktop" >"$tmp_dir/niri-xmb-config-studio.desktop"
install -Dm644 -- "$tmp_dir/niri-xmb-config-studio.desktop" \
    "$data_dir/applications/niri-xmb-config-studio.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$data_dir/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$data_dir/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "installed niri-xmb config studio helper in $prefix/bin (desktop data in $data_dir); launch it with: niri-xmb gui"
