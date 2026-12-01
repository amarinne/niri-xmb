#!/bin/sh
set -eu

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

install -Dm644 -- "$root/udev/60-niri-xmb-gamepad.rules" \
    "$rules_dir/60-niri-xmb-gamepad.rules"
install -Dm644 -- "$root/udev/61-niri-xmb-flydigi-usb.rules" \
    "$rules_dir/61-niri-xmb-flydigi-usb.rules"

if [ "$live_rules" = true ]; then
    if command -v udevadm >/dev/null 2>&1; then
        udevadm control --reload-rules
        udevadm trigger --subsystem-match=input --property-match=ID_INPUT_JOYSTICK=1
        udevadm trigger --subsystem-match=usb \
            --attr-match=idVendor=045e \
            --attr-match=idProduct=028e \
            --attr-match=manufacturer=Flydigi
    fi
    echo "Installed niri-xmb gamepad and Flydigi USB uaccess rules in $rules_dir"
else
    echo "Staged niri-xmb gamepad and Flydigi USB uaccess rules in $rules_dir (live udev reload skipped)"
fi
