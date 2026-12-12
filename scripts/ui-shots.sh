#!/usr/bin/env bash
# Render the UI review shot matrix into target/ui-climb/.
#
# Usage:
#   scripts/ui-shots.sh [--repo <path>]
#
# Options:
#   --repo <path>         repository/worktree to build and render
#                         (default: parent directory of this script)
#
# Output:
#   studio/*.png     config studio, through render_studio_png
#   popup/*.png      popup panel per style and state, through tests/ui_shots.rs
#   contact-*.png    one contact sheet per group (needs ImageMagick `montage`)
#   manifest.json    every shot with its group, variables, size, and sha256
#   logs/*.log       one log per render job
#
# Variables:
#   UI_SHOTS_OUT              output directory (default: <repo>/target/ui-climb)
#   UI_SHOTS_JOBS             parallel render jobs (default: 4)
#   UI_SHOTS_LIVE_CONFIG      config rendered read-only as the "live" popup style
#                             (default: ~/.config/niri-xmb/config.toml when present;
#                             set it empty to skip)
#   UI_SHOTS_FIXTURE_PATH     deterministic fixture config path copied from the repo
#                             (default: <out>/.fixture/config.toml, or
#                             /tmp/niri-xmb-eval-fixture/config.toml when
#                             UI_SHOTS_NEUTRAL_FIXTURE=1)
#   UI_SHOTS_NEUTRAL_FIXTURE  set to 1 to default fixture path to
#                             /tmp/niri-xmb-eval-fixture/config.toml
#
# Every job runs with an empty XDG_RUNTIME_DIR, without NIRI_SOCKET, and without
# inherited SHOT_* variables, so a running daemon, compositor, or caller env never
# leaks into a shot. Only the directories listed above are replaced; other files
# under the output directory, such as per-track scores.jsonl, stay.

set -euo pipefail

ROOT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"

while [ $# -gt 0 ]; do
    case "$1" in
        --repo)
            if [ $# -lt 2 ]; then
                printf 'Missing value for --repo\n' >&2
                exit 2
            fi
            ROOT_DIR="$(cd -- "$2" && pwd)"
            shift 2
            ;;
        --repo=*)
            ROOT_DIR="$(cd -- "${1#--repo=}" && pwd)"
            shift
            ;;
        -h | --help)
            sed -n '2,35p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *)
            printf 'Unknown argument: %s\n' "$1" >&2
            exit 2
            ;;
    esac
done

if [ ! -f "$ROOT_DIR/Cargo.toml" ]; then
    printf 'Not a repository root (--repo): %s\n' "$ROOT_DIR" >&2
    exit 2
fi
cd "$ROOT_DIR"

OUT="${UI_SHOTS_OUT:-$ROOT_DIR/target/ui-climb}"
mkdir -p "$OUT"
OUT="$(cd -- "$OUT" && pwd)"
JOBS="${UI_SHOTS_JOBS:-4}"
LIVE_CONFIG="${UI_SHOTS_LIVE_CONFIG-$HOME/.config/niri-xmb/config.toml}"
if [ -n "${UI_SHOTS_FIXTURE_PATH:-}" ]; then
    FIXTURE_CONFIG="$UI_SHOTS_FIXTURE_PATH"
elif [ "${UI_SHOTS_NEUTRAL_FIXTURE:-0}" = "1" ]; then
    FIXTURE_CONFIG="/tmp/niri-xmb-eval-fixture/config.toml"
else
    FIXTURE_CONFIG="$OUT/.fixture/config.toml"
fi
FIXTURE_DIR="$(dirname -- "$FIXTURE_CONFIG")"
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
# defaults: 1440x920, Panel section, Placements popup tab, Xbox template.
# SHOT_HOVER seeds a fixed niri snapshot for the popup preview; the value
# `workspace` also hovers a workspace row. Never add SHOT_HOT: hot save
# writes the config file.
STUDIO_SHOTS=(
    "panel-landing|SHOT_SECTION=panel|SHOT_POPUP_TAB=panel|SHOT_HOVER=seed"
    "panel-placements-populated|SHOT_SECTION=panel|SHOT_POPUP_TAB=panel|SHOT_PLACEMENT_SEED=1|SHOT_HOVER=seed"
    "panel-theme-switched|SHOT_SECTION=panel|SHOT_POPUP_TAB=theme|SHOT_THEME=themes/noctalia.toml|SHOT_HOVER=seed"
    "panel-theme-urgent|SHOT_SECTION=panel|SHOT_POPUP_TAB=theme|SHOT_SCROLL_BOTTOM=1|SHOT_HOVER=seed"
    "controller-disabled|SHOT_SECTION=controller|SHOT_GAMEPAD_DISABLED=1"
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
    "bars-auto|SHOT_SECTION=bars"
    "bars-configured|SHOT_SECTION=bars|SHOT_BAR_SEED=1"
    "keyboard|SHOT_SECTION=keyboard"
    "flydigi-idle|SHOT_SECTION=flydigi|SHOT_FLYDIGI_STATE=idle"
    "flydigi-all|SHOT_SECTION=flydigi|SHOT_FLYDIGI_SECTION=all"
    "s1920-popup-theme|SHOT_SECTION=popup|SHOT_POPUP_TAB=theme|SHOT_HOVER=seed|SHOT_W=1920|SHOT_H=1080"
    "s3000-popup-theme|SHOT_SECTION=popup|SHOT_POPUP_TAB=theme|SHOT_HOVER=seed|SHOT_W=3000|SHOT_H=1400"
    "s1100-popup-theme|SHOT_SECTION=popup|SHOT_POPUP_TAB=theme|SHOT_HOVER=seed|SHOT_W=1100|SHOT_H=800"
    "s900-popup-theme|SHOT_SECTION=popup|SHOT_POPUP_TAB=theme|SHOT_HOVER=seed|SHOT_W=900|SHOT_H=600"
    "s1920-popup-panel|SHOT_SECTION=popup|SHOT_POPUP_TAB=panel|SHOT_HOVER=seed|SHOT_W=1920|SHOT_H=1080"
    "s900-popup-panel|SHOT_SECTION=popup|SHOT_POPUP_TAB=panel|SHOT_HOVER=seed|SHOT_W=900|SHOT_H=600"
    "s1100-controller-bindings|SHOT_SECTION=controller|SHOT_W=1100|SHOT_H=800"
    "s900-controller-bindings|SHOT_SECTION=controller|SHOT_W=900|SHOT_H=600"
)

# Popup states rendered by tests/ui_shots.rs (order matches `STATES`).
POPUP_STATES=(
    manual
    peek-armed
    peek
    hover-workspace
    hover-window
    urgent
    drag
    titles-stacked
    titles-off
    scale2
    floating
    insert-line
    drag-invalid
    narrow-stacked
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
for dir in "$OUT/studio" "$OUT/popup" "$OUT/logs" "$OUT/.runtime" "$OUT/.jobs"; do
    if [ -e "$dir" ]; then
        rm -r -- "$dir"
    fi
done
for old in "$OUT"/contact-*.png "$OUT/manifest.json"; do
    if [ -e "$old" ]; then
        rm -- "$old"
    fi
done
mkdir -p "$OUT/studio" "$OUT/popup" "$OUT/logs" "$OUT/.jobs"
mkdir -m 700 "$OUT/.runtime"

# Populate neutral fixture directory so checkout paths never leak into studio
# top-bar screenshots (`ui.rs:333`).
if [ -d "$FIXTURE_DIR/themes" ]; then
    rm -r -- "$FIXTURE_DIR/themes"
fi
mkdir -p "$FIXTURE_DIR/themes"
cp -- "$ROOT_DIR/config/niri-xmb.toml.example" "$FIXTURE_CONFIG"
cp -- "$ROOT_DIR"/themes/*.toml "$FIXTURE_DIR/themes/"

# Run one test executable from its crate directory, as `cargo test` does.
# Strip NIRI_SOCKET and every inherited SHOT_* variable before applying job vars.
# $1 job name, $2 crate dir, $3 executable, $4 test filter, rest VAR=value.
run_job() {
    local name="$1" dir="$2" exe="$3" filter="$4"
    shift 4
    local unset_args=(-u NIRI_SOCKET)
    local var
    while IFS= read -r var; do
        [ -n "$var" ] && unset_args+=(-u "$var")
    done < <(compgen -e | grep '^SHOT_' || true)
    if (cd "$ROOT_DIR/$dir" && env "${unset_args[@]}" XDG_RUNTIME_DIR="$OUT/.runtime" "$@" \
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

popup_env=(
    SHOT_OUT_DIR="$OUT/popup"
    SHOT_CONFIG="$FIXTURE_CONFIG"
    SHOT_THEMES="$FIXTURE_DIR/themes"
)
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
        SHOT_CONFIG="$FIXTURE_CONFIG" SHOT_NIRI_XMB="$NIRI_XMB" SHOT_OUT="$OUT/studio/$name.png" "${vars[@]}"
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
    popup_pngs=()
    while IFS= read -r -d '' peek_file; do
        style="${peek_file%-peek.png}"
        for state in "${POPUP_STATES[@]}"; do
            popup_pngs+=("$OUT/popup/$style-$state.png")
        done
    done < <(find "$OUT/popup" -name '*-peek.png' -printf '%f\0' | sort -z)
    sheet popup "${#POPUP_STATES[@]}x" 320x "${popup_pngs[@]}"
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
      command: "scripts/ui-shots.sh",
      live_style_config: (if $live == "" then null else $live end),
      counts: (group_by(.group) | map({(.[0].group): length}) | add),
      contact_sheets: $sheets, shots: .}' \
    "$OUT/.jobs/shots.jsonl" >"$OUT/manifest.json"

# Validate manifest and output completeness.
jq -e '.shots | length > 0' "$OUT/manifest.json" >/dev/null || {
    printf 'Manifest has no shots: %s\n' "$OUT/manifest.json" >&2
    exit 1
}
missing_shots=()
while IFS=$'\t' read -r name _; do
    if [ ! -s "$OUT/studio/$name.png" ] || ! jq -e --arg name "$name" '.shots | any(.group == "studio" and .name == $name)' "$OUT/manifest.json" >/dev/null; then
        missing_shots+=("studio/$name.png")
    fi
done <"$OUT/.jobs/studio.tsv"
expected_styles=(example)
for theme_file in "$FIXTURE_DIR"/themes/*.toml; do
    expected_styles+=("$(basename "$theme_file" .toml)")
done
if [ -n "$live_used" ]; then
    expected_styles+=(live)
fi
for style in "${expected_styles[@]}"; do
    for state in "${POPUP_STATES[@]}"; do
        shot_name="$style-$state"
        if [ ! -s "$OUT/popup/$shot_name.png" ] || ! jq -e --arg name "$shot_name" '.shots | any(.group == "popup" and .name == $name)' "$OUT/manifest.json" >/dev/null; then
            missing_shots+=("popup/$shot_name.png")
        fi
    done
done
if [ "${#missing_shots[@]}" -gt 0 ]; then
    printf 'Missing or empty shots in output/manifest:\n' >&2
    printf '  %s\n' "${missing_shots[@]}" >&2
    exit 1
fi

jq -r '.counts | to_entries | map("  \(.key): \(.value)") | .[]' "$OUT/manifest.json"
rm -r -- "$OUT/.jobs" "$OUT/.runtime"
if [ "$FIXTURE_DIR" = "$OUT/.fixture" ] && [ -d "$OUT/.fixture" ]; then
    rm -r -- "$OUT/.fixture"
fi

step '5/5 tree unchanged'
if [ "$(tree_state)" != "$before_tree" ]; then
    printf 'A render changed tracked or untracked files outside target/:\n' >&2
    diff <(printf '%s\n' "$before_tree") <(printf '%s\n' "$(tree_state)") >&2 || true
    exit 1
fi
printf '\nUI SHOTS DONE: %s\n' "${OUT#"$ROOT_DIR"/}/manifest.json"
