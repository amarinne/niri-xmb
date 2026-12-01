#!/bin/sh
set -eu

usage() {
    cat <<'EOF'
Install niri-xmb udev uaccess rules.

Usage:
  install-udev-rule.sh [--gamepad] [--flydigi]

Options:
  --gamepad    Install the generic gamepad uaccess rule (60-niri-xmb-gamepad.rules).
  --flydigi    Install the FlyDigi USB uaccess rule (61-niri-xmb-flydigi-usb.rules).

If neither option is given, both rules are installed.
EOF
}

install_gamepad=false
install_flydigi=false
explicit_selection=false

while [ "$#" -gt 0 ]; do
    case "$1" in
        --gamepad)
            install_gamepad=true
            explicit_selection=true
            shift
            ;;
        --flydigi)
            install_flydigi=true
            explicit_selection=true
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

if [ "$explicit_selection" = false ]; then
    install_gamepad=true
    install_flydigi=true
fi

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
rules_dir=${UDEV_RULES_DIR:-/etc/udev/rules.d}

if command -v readlink >/dev/null 2>&1; then
    canonical_rules_dir=$(readlink -m -- "$rules_dir")
else
    canonical_rules_dir=${rules_dir%/}
fi

live_rules=false
case "$canonical_rules_dir" in
    /etc/udev/rules.d|/usr/lib/udev/rules.d|/lib/udev/rules.d|/run/udev/rules.d)
        live_rules=true
        ;;
esac

if [ "$live_rules" = true ] && [ "$(id -u)" -ne 0 ]; then
    echo "error: run as root, for example: sudo $0" >&2
    exit 1
fi

if [ "$install_gamepad" = true ]; then
    install -Dm644 -- "$root/udev/60-niri-xmb-gamepad.rules" \
        "$rules_dir/60-niri-xmb-gamepad.rules"
fi
if [ "$install_flydigi" = true ]; then
    install -Dm644 -- "$root/udev/61-niri-xmb-flydigi-usb.rules" \
        "$rules_dir/61-niri-xmb-flydigi-usb.rules"
fi

if [ "$install_gamepad" = true ] && [ "$install_flydigi" = true ]; then
    label="gamepad and Flydigi USB uaccess rules"
elif [ "$install_gamepad" = true ]; then
    label="gamepad uaccess rule"
else
    label="Flydigi USB uaccess rule"
fi

if [ "$live_rules" = true ]; then
    if command -v udevadm >/dev/null 2>&1; then
        udevadm control --reload-rules
        if [ "$install_gamepad" = true ]; then
            udevadm trigger --subsystem-match=input --property-match=ID_INPUT_JOYSTICK=1
        fi
        if [ "$install_flydigi" = true ]; then
            udevadm trigger --subsystem-match=usb \
                --attr-match=idVendor=045e \
                --attr-match=idProduct=028e \
                --attr-match=manufacturer=Flydigi
        fi
    fi
    echo "Installed niri-xmb ${label} in $rules_dir"
else
    echo "Staged niri-xmb ${label} in $rules_dir (live udev reload skipped)"
fi
