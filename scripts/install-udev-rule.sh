#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
rules_dir=${UDEV_RULES_DIR:-/etc/udev/rules.d}

if [ "$(id -u)" -ne 0 ]; then
    echo "error: run as root, for example: sudo $0" >&2
    exit 1
fi

install -Dm644 "$root/udev/60-niri-xmb-gamepad.rules" \
    "$rules_dir/60-niri-xmb-gamepad.rules"
install -Dm644 "$root/udev/61-niri-xmb-flydigi-usb.rules" \
    "$rules_dir/61-niri-xmb-flydigi-usb.rules"
if command -v udevadm >/dev/null 2>&1; then
    udevadm control --reload-rules
    udevadm trigger --subsystem-match=input
    udevadm trigger --subsystem-match=usb
fi
echo "Installed niri-xmb gamepad and Flydigi USB uaccess rules in $rules_dir"
