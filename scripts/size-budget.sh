#!/usr/bin/env sh
# First-download size budget for release artifacts.
#
# Usage: scripts/size-budget.sh ARCH [ARTIFACT]
# Fails when the tarball exceeds scripts/size-budget.txt's entry for ARCH.
# An arch without an entry is measured and reported, not failed, so a new
# target can be added without guessing its size.
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
arch=${1:?usage: size-budget.sh ARCH [ARTIFACT]}
artifact=${2:-"$root/dist/niri-xmb-linux-${arch}.tar.gz"}
budget_file="$root/scripts/size-budget.txt"

if [ ! -f "$artifact" ]; then
    printf 'size-budget: missing %s\n' "$artifact" >&2
    exit 1
fi
if [ ! -f "$budget_file" ]; then
    printf 'size-budget: missing %s\n' "$budget_file" >&2
    exit 1
fi

size=$(wc -c <"$artifact" | tr -d ' ')
budget=$(sed -n "s/^${arch}=//p" "$budget_file" | head -n 1)
if [ -z "$budget" ]; then
    printf 'size-budget: no entry for %s; measured %s bytes\n' "$arch" "$size" >&2
    exit 0
fi
case "$budget" in
    '' | *[!0-9]*)
        printf 'size-budget: %s entry is not a number: %s\n' "$arch" "$budget" >&2
        exit 1
        ;;
esac

if [ "$size" -gt "$budget" ]; then
    printf 'size-budget: %s is %s bytes, over budget %s bytes (%s%%)\n' \
        "$arch" "$size" "$budget" \
        "$(awk -v size="$size" -v budget="$budget" 'BEGIN { printf "%.1f", (size - budget) * 100 / budget }')" >&2
    exit 1
fi
printf 'size-budget: %s %s bytes (budget %s)\n' "$arch" "$size" "$budget"
