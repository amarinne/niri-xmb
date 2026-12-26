#!/usr/bin/env bash
# Local acceptance gate. CI does not run for this repo, so this is the gate.
#
# Usage:
#   scripts/check.sh                  full check
#   scripts/check.sh --quick          fmt + diff + ratchet + long-file checks
#   scripts/check.sh --update-baseline  rewrite scripts/check-baseline.txt

set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

BASELINE_FILE="$ROOT_DIR/scripts/check-baseline.txt"
QUICK=0
UPDATE_BASELINE=0

usage() {
    sed -n '2,8p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

while [ $# -gt 0 ]; do
    case "$1" in
        --quick)
            QUICK=1
            ;;
        --update-baseline)
            UPDATE_BASELINE=1
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            printf 'Unknown argument: %s\n\n' "$1" >&2
            usage >&2
            exit 2
            ;;
    esac
    shift
done

step() {
    printf '\n==> %s\n' "$1"
}

fail() {
    printf '\nCHECK FAILED: %s\n' "$1" >&2
    exit 1
}

# Count source lines containing an exact allow attribute under crates/.
# grep exits 1 on no matches; that is a count of zero, not an error.
count_allow() {
    local pattern="$1"
    { grep -rF --include='*.rs' -- "$pattern" crates || true; } | wc -l | tr -d ' '
}

TOO_MANY_ARGS_PATTERN='#[allow(clippy::too_many_arguments)]'
DEAD_CODE_PATTERN='#[allow(dead_code)]'

if [ "$UPDATE_BASELINE" -eq 1 ]; then
    too_many_args="$(count_allow "$TOO_MANY_ARGS_PATTERN")"
    dead_code="$(count_allow "$DEAD_CODE_PATTERN")"
    {
        printf '# Ratchet baselines for scripts/check.sh. Lower these as allows are removed.\n'
        printf 'too_many_arguments=%s\n' "$too_many_args"
        printf 'dead_code=%s\n' "$dead_code"
    } >"$BASELINE_FILE"
    printf 'Updated %s: too_many_arguments=%s dead_code=%s\n' \
        "${BASELINE_FILE#"$ROOT_DIR"/}" "$too_many_args" "$dead_code"
    exit 0
fi

step '1/7 cargo fmt'
cargo fmt --all -- --check || fail 'step 1 (cargo fmt --all -- --check). Run `cargo fmt --all`.'

if [ "$QUICK" -eq 1 ]; then
    printf 'Skipping step 2 (clippy) and step 3 (tests) because --quick was passed.\n'
else
    step '2/7 cargo clippy'
    cargo clippy --locked --workspace --all-targets --all-features -- -D warnings ||
        fail 'step 2 (cargo clippy --locked --workspace --all-targets --all-features -- -D warnings).'

    # Includes the mechanical rules and the UX lint (UX_RULES.md).
    step '3/7 cargo test (mechanical rules and UX lint included)'
    # A private runtime dir keeps the studio journeys away from a live daemon
    # socket, whose "daemon running" banner changes layouts and stop counts.
    # `cargo test --locked --workspace --all-features` aligns feature
    # unification with step 2 (`clippy`) and builds the `niri-xmb` debug binary
    # before running tests, avoiding a second single-package compile of
    # `niri-xmb` and its dependencies.
    test_runtime=$(mktemp -d)
    chmod 700 "$test_runtime"
    XDG_RUNTIME_DIR="$test_runtime" cargo test --locked --workspace --all-features ||
        { rm -r -- "$test_runtime"; fail 'step 3 (cargo test --locked --workspace --all-features).'; }
    rm -r -- "$test_runtime"
fi

step '4/7 Luau tests'
if command -v luajit >/dev/null 2>&1; then
    luajit ports/noctalia-v5/plugins/niri-xmb/tests/run.lua ||
        fail 'step 4 (luajit ports/noctalia-v5/plugins/niri-xmb/tests/run.lua).'
elif [ "${CI:-}" = "true" ] || [ "${CI:-}" = "1" ]; then
    fail 'step 4 (luajit not found in CI).'
else
    printf 'WARNING: luajit not found; skipping Luau tests (step 4).\n' >&2
fi

step '5/7 git whitespace check'
git diff --check || fail 'step 5 (git diff --check).'
git diff --cached --check || fail 'step 5 (git diff --cached --check).'

step '6/7 allow-attribute ratchet'
if [ ! -f "$BASELINE_FILE" ]; then
    fail "step 6: missing ${BASELINE_FILE#"$ROOT_DIR"/}; run scripts/check.sh --update-baseline."
fi

ratchet() {
    local name="$1" pattern="$2" baseline current
    baseline="$(sed -n "s/^${name}=//p" "$BASELINE_FILE" | head -n 1)"
    if ! [[ "$baseline" =~ ^[0-9]+$ ]]; then
        fail "step 6: ${BASELINE_FILE#"$ROOT_DIR"/} has no numeric '${name}=' entry; run scripts/check.sh --update-baseline."
    fi
    current="$(count_allow "$pattern")"
    if [ "$current" -gt "$baseline" ]; then
        printf '  %s: %s (baseline %s)\n' "$name" "$current" "$baseline" >&2
        fail "step 6: ${name} allow count rose from ${baseline} to ${current}."
    fi
    if [ "$current" -lt "$baseline" ]; then
        printf '  NOTE: %s count is %s, below baseline %s. Lower it in %s.\n' \
            "$name" "$current" "$baseline" "${BASELINE_FILE#"$ROOT_DIR"/}"
    fi
    printf '  %s: %s (baseline %s)\n' "$name" "$current" "$baseline"
}

ratchet too_many_arguments "$TOO_MANY_ARGS_PATTERN"
ratchet dead_code "$DEAD_CODE_PATTERN"

step '7/7 long-file limit (2500 lines)'
while IFS= read -r -d '' path; do
    lines="$(wc -l <"$path" | tr -d ' ')"
    if [ "$lines" -gt 2500 ]; then
        fail "step 7: $path has $lines lines (limit 2500). Split it."
    fi
done < <(find crates -name '*.rs' -print0)

printf '\nCHECK PASSED\n'
