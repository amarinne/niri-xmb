#!/usr/bin/env bash
# Render the UI review shot matrix into target/ui-climb/.
#
# Usage:
#   scripts/ui-shots.sh
#
# Output:
#   studio/*.png     config studio, through render_studio_png
#   popup/*.png      popup panel per style and state, through tests/ui_shots.rs
#   contact-*.png    one contact sheet per group (needs ImageMagick `montage`)
#   manifest.json    every shot with its group, variables, size, and sha256
#   logs/*.log       one log per render job
#
# Variables:
#   UI_SHOTS_OUT          output directory (default: target/ui-climb)
#   UI_SHOTS_JOBS         parallel render jobs (default: 4)
#   UI_SHOTS_LIVE_CONFIG  config rendered read-only as the "live" popup style
#                         (default: ~/.config/niri-xmb/config.toml when present;
#                         set it empty to skip)
#
# Every job runs with an empty XDG_RUNTIME_DIR and without NIRI_SOCKET, so a
# running daemon or compositor never leaks into a shot. Only the directories
# listed above are replaced; other files under the output directory, such as
# per-track scores.jsonl, stay.

set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

case "${1:-}" in
    "") ;;
    -h | --help)
        sed -n '2,25p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
        exit 0
        ;;
    *)
        printf 'Unknown argument: %s\n' "$1" >&2
        exit 2
        ;;
esac

OUT="${UI_SHOTS_OUT:-$ROOT_DIR/target/ui-climb}"
mkdir -p "$OUT"
OUT="$(cd -- "$OUT" && pwd)"
JOBS="${UI_SHOTS_JOBS:-4}"
LIVE_CONFIG="${UI_SHOTS_LIVE_CONFIG-$HOME/.config/niri-xmb/config.toml}"
CONFIG="$ROOT_DIR/config/niri-xmb.toml.example"
TARGET_DIR="$(cargo metadata --no-deps --format-version 1 | jq -r .target_directory)"
NIRI_XMB="$TARGET_DIR/debug/niri-xmb"

step() {
    printf '\n==> %s\n' "$1"
}

tree_state() {
    git status --porcelain --untracked-files=all -- . ':!target'
}

before_tree="$(tree_state)"

# Studio shots: name|VAR=value|VAR=value. Unset variables use the harness
# defaults: 1440x920, Panel section, Theme popup tab, Xbox template.
# SHOT_HOVER seeds a fixed niri snapshot for the popup preview; the value
# `workspace` also hovers a workspace row. Never add SHOT_HOT: hot save
# writes the config file.
STUDIO_SHOTS=(
    "panel-landing|SHOT_SECTION=panel|SHOT_HOVER=seed"
    "controller-bindings|SHOT_SECTION=controller|SHOT_HOVER=seed"
    "controller-bindings-ds4|SHOT_SECTION=controller|SHOT_TEMPLATE=ds4"
    "controller-bindings-switch|SHOT_SECTION=controller|SHOT_TEMPLATE=switch"
    "controller-modset-single|SHOT_SECTION=controller|SHOT_SITUATION=0"
    "controller-modset-composed|SHOT_SECTION=controller|SHOT_SITUATION=3"
    "controller-modsets-lines|SHOT_SECTION=controller|SHOT_LINES=1"
    "controller-dock-south|SHOT_SECTION=controller|SHOT_DOCK=BTN_SOUTH"
    "controller-dock-combo|SHOT_SECTION=controller|SHOT_COMBO=open"
    "controller-xhb-settings|SHOT_SECTION=controller|SHOT_XHB_SETTINGS=1"
    "controller-analog-lstick|SHOT_SECTION=controller|SHOT_TAB=analog|SHOT_SEL=L STICK"
    "controller-analog-rt|SHOT_SECTION=controller|SHOT_TAB=analog|SHOT_SEL=RT"
    "controller-diagnostics|SHOT_SECTION=controller|SHOT_TAB=diagnostics"
    "controller-device|SHOT_SECTION=controller|SHOT_TAB=device"
    "controller-changes|SHOT_SECTION=controller|SHOT_CHANGES=1"
    "popup-theme|SHOT_SECTION=popup|SHOT_POPUP_TAB=theme|SHOT_HOVER=seed"
    "popup-theme-hover|SHOT_SECTION=popup|SHOT_POPUP_TAB=theme|SHOT_HOVER=workspace"
    "popup-panel|SHOT_SECTION=popup|SHOT_POPUP_TAB=panel|SHOT_HOVER=seed"
    "popup-behavior|SHOT_SECTION=popup|SHOT_POPUP_TAB=behavior|SHOT_HOVER=seed"
    "popup-inputs|SHOT_SECTION=popup|SHOT_POPUP_TAB=inputs|SHOT_HOVER=seed"
    "bars|SHOT_SECTION=bars"
    "keyboard|SHOT_SECTION=keyboard"
    "flydigi-idle|SHOT_SECTION=flydigi|SHOT_FLYDIGI_STATE=idle"
    "flydigi-all|SHOT_SECTION=flydigi|SHOT_FLYDIGI_SECTION=all"
    "w1100-controller-bindings|SHOT_SECTION=controller|SHOT_W=1100|SHOT_H=800"
    "w1100-popup-theme|SHOT_SECTION=popup|SHOT_POPUP_TAB=theme|SHOT_HOVER=seed|SHOT_W=1100|SHOT_H=800"
    "w900-controller-bindings|SHOT_SECTION=controller|SHOT_W=900|SHOT_H=700"
    "w900-popup-panel|SHOT_SECTION=popup|SHOT_POPUP_TAB=panel|SHOT_HOVER=seed|SHOT_W=900|SHOT_H=700"
)

step '1/5 build daemon and test binaries'
cargo build --locked -p niri-xmb
# One --no-run build gives the exact test executables, so parallel jobs do not
# wait on the cargo build lock.
build_json="$(cargo test --locked -p niri-xmb -p niri-xmb-config-studio --no-run --message-format=json 2>/dev/null)" ||
    {
        cargo test --locked -p niri-xmb -p niri-xmb-config-studio --no-run
        exit 1
    }
test_exe() {
    jq -r --arg name "$1" --arg kind "$2" \
        'select(.reason == "compiler-artifact" and .profile.test and .target.name == $name and .target.kind[0] == $kind) | .executable' \
        <<<"$build_json" | tail -n 1
}
STUDIO_EXE="$(test_exe niri-xmb-config-studio bin)"
POPUP_EXE="$(test_exe ui_shots test)"
for exe in "$NIRI_XMB" "$STUDIO_EXE" "$POPUP_EXE"; do
    [ -x "$exe" ] || {
        printf 'Missing test executable: %s\n' "${exe:-<none>}" >&2
        exit 1
    }
done

step "2/5 render shots into ${OUT#"$ROOT_DIR"/} ($JOBS jobs)"
rm -rf "$OUT/studio" "$OUT/popup" "$OUT/logs" "$OUT/.runtime" "$OUT/.jobs"
rm -f "$OUT"/contact-*.png "$OUT/manifest.json"
mkdir -p "$OUT/studio" "$OUT/popup" "$OUT/logs" "$OUT/.jobs"
mkdir -m 700 "$OUT/.runtime"

# Run one test executable from its crate directory, as `cargo test` does.
# $1 job name, $2 crate dir, $3 executable, $4 test filter, rest VAR=value.
run_job() {
    local name="$1" dir="$2" exe="$3" filter="$4"
    shift 4
    if (cd "$ROOT_DIR/$dir" && env -u NIRI_SOCKET XDG_RUNTIME_DIR="$OUT/.runtime" "$@" \
        "$exe" "$filter" --ignored --nocapture --test-threads=1) >"$OUT/logs/$name.log" 2>&1; then
        printf 'ok      %s\n' "$name"
    else
        printf 'FAILED  %s (log: %s)\n' "$name" "${OUT#"$ROOT_DIR"/}/logs/$name.log"
        touch "$OUT/.jobs/$name.failed"
    fi
}

running=0
spawn() {
    if [ "$running" -ge "$JOBS" ]; then
        wait -n || true
        running=$((running - 1))
    fi
    run_job "$@" &
    running=$((running + 1))
}

popup_env=(SHOT_OUT_DIR="$OUT/popup" SHOT_CONFIG="$CONFIG")
live_used=""
if [ -n "$LIVE_CONFIG" ] && [ -f "$LIVE_CONFIG" ]; then
    popup_env+=(SHOT_LIVE_CONFIG="$LIVE_CONFIG")
    live_used="$LIVE_CONFIG"
fi
spawn popup crates/niri-xmb "$POPUP_EXE" render_popup_matrix_png "${popup_env[@]}"

: >"$OUT/.jobs/studio.tsv"
for entry in "${STUDIO_SHOTS[@]}"; do
    IFS='|' read -r -a fields <<<"$entry"
    name="${fields[0]}"
    vars=("${fields[@]:1}")
    printf '%s\t%s\n' "$name" "$(printf '%s\n' "${vars[@]}" | jq -R . | jq -sc 'map(select(. != "") | split("=") | {(.[0]): (.[1:] | join("="))}) | add // {}')" \
        >>"$OUT/.jobs/studio.tsv"
    spawn "studio-$name" crates/niri-xmb-config-studio "$STUDIO_EXE" render_studio_png \
        SHOT_CONFIG="$CONFIG" SHOT_NIRI_XMB="$NIRI_XMB" SHOT_OUT="$OUT/studio/$name.png" "${vars[@]}"
done
wait

if compgen -G "$OUT/.jobs/*.failed" >/dev/null; then
    printf '\nUI SHOTS FAILED:' >&2
    for failed in "$OUT"/.jobs/*.failed; do
        printf ' %s' "$(basename "$failed" .failed)" >&2
    done
    printf '\n' >&2
    exit 1
fi

step '3/5 contact sheets'
sheets=()
if command -v montage >/dev/null 2>&1; then
    sheet() {
        local group="$1" tile="$2" thumb="$3"
        shift 3
        montage -label '%t' -pointsize 14 -fill '#e0e0e0' -background '#303030' "$@" \
            -tile "$tile" -geometry "$thumb+8+8" "$OUT/contact-$group.png"
        sheets+=("contact-$group.png")
        printf '  contact-%s.png\n' "$group"
    }
    studio_pngs=()
    while IFS=$'\t' read -r name _; do
        studio_pngs+=("$OUT/studio/$name.png")
    done <"$OUT/.jobs/studio.tsv"
    sheet studio 4x 480x "${studio_pngs[@]}"
    # One row per style, states in matrix order.
    popup_states=(manual peek-armed peek hover-workspace hover-window urgent drag titles-stacked titles-off scale2)
    popup_pngs=()
    while IFS= read -r -d '' peek_file; do
        style="${peek_file%-peek.png}"
        for state in "${popup_states[@]}"; do
            popup_pngs+=("$OUT/popup/$style-$state.png")
        done
    done < <(find "$OUT/popup" -name '*-peek.png' -printf '%f\0' | sort -z)
    sheet popup "${#popup_states[@]}x" 320x "${popup_pngs[@]}"
else
    printf 'WARNING: ImageMagick montage not found; skipping contact sheets.\n' >&2
fi

step '4/5 manifest'
png_size() {
    local hex
    hex="$(od -An -tx1 -j16 -N8 "$1" | tr -d ' \n')"
    printf '%d %d\n' "$((16#${hex:0:8}))" "$((16#${hex:8:8}))"
}
shot_entry() {
    local group="$1" path="$2" vars="$3" width height
    read -r width height < <(png_size "$path")
    jq -nc --arg group "$group" --arg name "$(basename "$path" .png)" \
        --arg path "${path#"$OUT"/}" --argjson vars "$vars" \
        --argjson width "$width" --argjson height "$height" \
        --arg sha256 "$(sha256sum "$path" | cut -d' ' -f1)" \
        '{group: $group, name: $name, path: $path, width: $width, height: $height, sha256: $sha256, vars: $vars}'
}
{
    while IFS=$'\t' read -r name vars; do
        shot_entry studio "$OUT/studio/$name.png" "$vars"
    done <"$OUT/.jobs/studio.tsv"
    while IFS= read -r -d '' path; do
        shot_entry popup "$path" '{}'
    done < <(find "$OUT/popup" -name '*.png' -print0 | sort -z)
} >"$OUT/.jobs/shots.jsonl"
head_sha="$(git rev-parse HEAD)"
jq -s --arg head "$head_sha" --argjson dirty "$(if [ -n "$before_tree" ]; then echo true; else echo false; fi)" \
    --arg generated "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
    --arg live "$live_used" \
    --argjson sheets "$(printf '%s\n' "${sheets[@]}" | jq -R . | jq -sc 'map(select(. != ""))')" \
    '{generated_at: $generated, git_head: $head, tree_dirty: $dirty,
      command: "scripts/ui-shots.sh", live_style_config: ($live | select(. != "")),
      counts: (group_by(.group) | map({(.[0].group): length}) | add),
      contact_sheets: $sheets, shots: .}' \
    "$OUT/.jobs/shots.jsonl" >"$OUT/manifest.json"
jq -r '.counts | to_entries | map("  \(.key): \(.value)") | .[]' "$OUT/manifest.json"
rm -rf "$OUT/.jobs" "$OUT/.runtime"

step '5/5 tree unchanged'
if [ "$(tree_state)" != "$before_tree" ]; then
    printf 'A render changed tracked or untracked files outside target/:\n' >&2
    diff <(printf '%s\n' "$before_tree") <(printf '%s\n' "$(tree_state)") >&2 || true
    exit 1
fi
printf '\nUI SHOTS DONE: %s\n' "${OUT#"$ROOT_DIR"/}/manifest.json"
