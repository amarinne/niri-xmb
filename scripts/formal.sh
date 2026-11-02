#!/usr/bin/env bash
# Run the TLA+ model check. Not part of scripts/check.sh: it needs Java and a
# pinned tla2tools.jar (downloaded once into target/formal).
#
# Usage: scripts/formal.sh [--rebuild-jar]
set -euo pipefail

root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
version=1.8.0
sha256=011267fca25d0752cf18894dd585cd28b96960c112ea8a20b823ea770e7e10cd
jar="$root/target/formal/tla2tools.jar"
url="https://github.com/tlaplus/tlaplus/releases/download/v${version}/tla2tools.jar"

if [ "${1:-}" = "--rebuild-jar" ]; then
    rm -f "$jar"
fi
if [ ! -f "$jar" ]; then
    mkdir -p "$(dirname -- "$jar")"
    printf 'Downloading tla2tools.jar %s\n' "$version" >&2
    curl -fsSL --max-time 120 -o "$jar" "$url"
fi
actual="$(sha256sum "$jar" | cut -d' ' -f1)"
if [ "$actual" != "$sha256" ]; then
    printf 'tla2tools.jar checksum mismatch\n  expected %s\n  actual   %s\n' "$sha256" "$actual" >&2
    exit 1
fi

cd "$root/target/formal"
exec java -cp "$jar" tlc2.TLC \
    -config "$root/formal/DropTransaction.cfg" \
    -workers auto \
    "$root/formal/DropTransaction.tla"
