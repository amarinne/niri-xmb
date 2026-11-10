//! Phase 3 journey infrastructure: keys-only operation proofs, one per D7
//! operation. Journeys never skip: a missing daemon binary fails them, so a
//! green suite always means the journeys really ran.

use crate::controller::ControllerTab;
use crate::{Section, StudioApp};
use eframe::egui;
use egui_kittest::Harness;
use std::path::PathBuf;

fn daemon_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/debug/niri-xmb")
}

/// Example config copy under `target/` so journeys that reach Save never
/// rewrite the checked-in example. The Theme journey lists every `*.toml`
/// here as a theme candidate, so names must sort before `themes/`.
fn journey_config(name: &str) -> PathBuf {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/niri-xmb.toml.example");
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/journey");
    std::fs::create_dir_all(&dir).expect("journey config dir");
    let dest = dir.join(format!("{name}.toml"));
    std::fs::copy(&source, &dest).expect("copy example config");
    dest
}

/// Build a harness, failing — never skipping — when the daemon binary is
/// missing. Every D7 journey uses this so `cargo test` without a prior
/// `cargo build -p niri-xmb` goes red instead of silently passing.
///
/// `logical_size` is the window in logical pixels. The studio's fit zoom
/// turns it into the authored point width, exactly as a real window does.
fn require_harness(logical_size: [f32; 2], config: PathBuf) -> Harness<'static, StudioApp> {
    require_harness_with_zoom(logical_size, 1.0, config)
}

/// A harness whose manual zoom multiplier is not 1.0, for journeys that need
/// a point width outside the default fit range.
fn require_harness_with_zoom(
    logical_size: [f32; 2],
    user_zoom: f32,
    config: PathBuf,
) -> Harness<'static, StudioApp> {
    let niri = daemon_binary();
    assert!(
        niri.is_file(),
        "journey needs target/debug/niri-xmb: run cargo build -p niri-xmb first"
    );
    let mut harness = Harness::builder()
        .with_size(logical_size)
        .build_eframe(|cc| StudioApp::new(cc, config, niri));
    harness.state_mut().user_zoom = user_zoom;
    harness
        .ctx
        .set_zoom_factor(crate::layout_scale::fit_zoom(logical_size[0]) * user_zoom);
    harness.step();
    harness
}

/// Deliver one pad verb the way the daemon will: a `verb` frame on the live
/// stream, applied on the next frame. A second step lets a verb that acts
/// on a native widget reach it.
pub(crate) fn press_verb(harness: &mut Harness<StudioApp>, verb: crate::verbs::Verb) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    harness
        .state()
        .live
        .lock()
        .expect("live")
        .push_verb_frame(&serde_json::json!({
            "type": "verb",
            "verb": verb.name(),
            "seq": seq,
            "window": 1,
        }));
    harness.step();
    harness.step();
}

/// The native stop the ring sits on, as an index into `content_focus`.
pub(crate) fn focused_stop(harness: &Harness<StudioApp>) -> Option<usize> {
    harness.state().focused_stop()
}

/// The id of native stop `stop` this frame.
pub(crate) fn stop_id(harness: &Harness<StudioApp>, stop: usize) -> egui::Id {
    harness
        .state()
        .content_focus
        .get(stop)
        .map(|(id, _)| *id)
        .unwrap_or_else(|| panic!("content stop {stop} exists"))
}

/// The first registered node with this label, matching `pick`.
pub(crate) fn node_labelled(
    harness: &Harness<StudioApp>,
    label: &str,
    pick: impl Fn(&crate::focus::NavNode) -> bool,
) -> egui::Id {
    harness
        .state()
        .focus
        .nodes()
        .iter()
        .find(|node| node.label == label && pick(node))
        .map(|node| node.id)
        .unwrap_or_else(|| panic!("a node labelled {label:?} is registered"))
}

/// The shortest verb sequence from the current path to `target` in this
/// frame's tree, found by running the real engine on copies. Confirm only
/// enters containers, so the plan changes no value.
fn plan(
    focus: &crate::focus::FocusEngine,
    target: egui::Id,
    allow_close: bool,
) -> Option<Vec<crate::verbs::Verb>> {
    use crate::focus::{Dir, NodeKind};
    use crate::verbs::Verb;
    use std::collections::{HashSet, VecDeque};
    let chain = focus.chain(target);
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([(focus.clone(), Vec::new())]);
    seen.insert(focus.path().to_vec());
    while let Some((state, verbs)) = queue.pop_front() {
        if state.path().last() == Some(&target) {
            return Some(verbs);
        }
        if verbs.len() > 60 {
            continue;
        }
        let current = state.current().cloned();
        let container = current
            .as_ref()
            .is_some_and(|node| !matches!(node.kind, NodeKind::Field(_) | NodeKind::Item(..)));
        // Moving across sections or page tabs shows another page in the
        // app; only do it to leave a branch the target is not on.
        let on_branch = current.as_ref().is_some_and(|node| {
            matches!(node.kind, NodeKind::Section(_) | NodeKind::Page(_))
                && chain.contains(&node.id)
        });
        for verb in [Verb::Up, Verb::Down, Verb::Left, Verb::Right, Verb::Confirm]
            .into_iter()
            .chain(allow_close.then_some(Verb::Close))
        {
            let mut next = state.clone();
            let moved = match verb {
                Verb::Up | Verb::Down | Verb::Left | Verb::Right if on_branch => false,
                Verb::Up => next.move_dir(Dir::Up),
                Verb::Down => next.move_dir(Dir::Down),
                Verb::Left => next.move_dir(Dir::Left),
                Verb::Right => next.move_dir(Dir::Right),
                // Confirm on a section lands on its shown page.
                Verb::Confirm
                    if matches!(
                        current.as_ref().map(|node| &node.kind),
                        Some(NodeKind::Section(_))
                    ) && state.content_root().is_some_and(|root| {
                        state.node(root).is_some_and(|page| {
                            matches!(page.kind, NodeKind::Page(_))
                                && page.parent == current.as_ref().map(|node| node.id)
                        })
                    }) =>
                {
                    next.focus_node(state.content_root().expect("root"))
                }
                Verb::Confirm if container => next.enter(),
                Verb::Close => next.leave(),
                _ => false,
            };
            if moved && seen.insert(next.path().to_vec()) {
                let mut verbs = verbs.clone();
                verbs.push(verb);
                queue.push_back((next, verbs));
            }
        }
    }
    None
}

/// Drive verbs, and only verbs, until the ring sits on `target`. Each step
/// plans on a copy of the real engine (`plan`) and sends the first verb
/// through `press_verb`, so the tree may change between steps.
pub(crate) fn goto(harness: &mut Harness<StudioApp>, target: egui::Id) {
    goto_with(harness, |_| target);
}

/// `goto` a target re-read every step: an edit can shift egui's auto-ids,
/// so stop indices are resolved against the current frame.
pub(crate) fn goto_with(
    harness: &mut Harness<StudioApp>,
    target: impl Fn(&Harness<StudioApp>) -> egui::Id,
) {
    use crate::verbs::Verb;
    for _ in 0..120 {
        let target = target(harness);
        let focus = &harness.state().focus;
        if focus.path().last() == Some(&target) {
            return;
        }
        assert!(
            !focus.chain(target).is_empty(),
            "goto target {target:?} is not in the tree"
        );
        let verb = if focus.path().is_empty() {
            Verb::Down
        } else {
            match plan(focus, target, harness.state().buttons.dock.is_none()) {
                Some(verbs) => verbs[0],
                None => break,
            }
        };
        press_verb(harness, verb);
    }
    let target = target(harness);
    let focus = &harness.state().focus;
    let describe = |ids: &[egui::Id]| {
        ids.iter()
            .map(|id| {
                focus.node(*id).map_or_else(
                    || format!("{id:?}?"),
                    |node| format!("{:?} {:?} {:?}", node.kind, node.label, node.rect),
                )
            })
            .collect::<Vec<_>>()
            .join("\n  ")
    };
    let chain = focus.chain(target);
    let siblings = focus
        .current()
        .and_then(|node| node.parent)
        .map(|parent| {
            focus
                .children(parent)
                .iter()
                .map(|node| node.id)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    panic!(
        "verbs never reached the target.\npath:\n  {}\nchain:\n  {}\nsiblings:\n  {}",
        describe(focus.path()),
        describe(&chain),
        describe(&siblings)
    );
}

/// `goto` the native stop `stop`.
pub(crate) fn goto_stop(harness: &mut Harness<StudioApp>, stop: usize) {
    goto_with(harness, |harness| stop_id(harness, stop));
}

/// Step the Choice field under the ring by `delta` options through its
/// list popover: confirm opens it, down/up move, confirm picks.
pub(crate) fn step(harness: &mut Harness<StudioApp>, delta: i32) {
    key(harness, egui::Key::Enter);
    assert!(
        harness.state().field_edit.is_some(),
        "confirm opens the list; ring on {:?}",
        harness.state().focus.current().map(|node| (
            node.label.clone(),
            node.kind.clone(),
            node.rect
        ))
    );
    let arrow = if delta > 0 {
        egui::Key::ArrowDown
    } else {
        egui::Key::ArrowUp
    };
    for _ in 0..delta.unsigned_abs() {
        key(harness, arrow);
    }
    key(harness, egui::Key::Enter);
    assert!(harness.state().field_edit.is_none(), "confirm picks");
}

/// Press one keyboard key and let the frame after it settle.
pub(crate) fn key(harness: &mut Harness<StudioApp>, key: egui::Key) {
    harness.key_press(key);
    harness.step();
    harness.step();
}

fn open_controller_tab(harness: &mut Harness<StudioApp>, tab: ControllerTab) {
    let app = harness.state_mut();
    app.section = Section::Controller;
    app.controller_tab = tab;
    harness.step();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::focus::ItemGroup;
    use crate::model::get_path;
    use crate::verbs::Verb;

    fn journey_value(harness: &Harness<StudioApp>, path: &str) -> serde_json::Value {
        get_path(&harness.state().model, path)
            .cloned()
            .unwrap_or(serde_json::Value::Null)
    }

    fn type_text(harness: &mut Harness<StudioApp>, text: &str) {
        harness
            .input_mut()
            .events
            .push(egui::Event::Text(text.to_string()));
        harness.step();
    }

    fn native_focused(harness: &Harness<StudioApp>) -> bool {
        harness.ctx.memory(|memory| memory.focused().is_some())
    }

    /// The native chain follows build order: stop `k` holds native focus.
    fn assert_native_stop(harness: &Harness<StudioApp>, stop: usize) {
        let expected = harness.state().content_focus.get(stop).map(|(id, _)| *id);
        let focused = harness.ctx.memory(|memory| memory.focused());
        assert_eq!(
            focused, expected,
            "native focus should sit on content stop {stop}"
        );
    }

    /// D7 Device Settings, verbs only: the ring walks the fields, confirm
    /// flips a checkbox in place, a combo steps in its list, confirm starts
    /// typing in a text box, and close leaves the field, then the group.
    #[test]
    fn device_settings_keys_only() {
        let config = journey_config("device");
        let mut harness = require_harness([1440.0, 920.0], config);
        open_controller_tab(&mut harness, ControllerTab::Device);
        // Set before any focus so the banner it may raise cannot churn ids.
        harness.state().live.lock().expect("live").status = serde_json::json!({
            "gamepad": {"connected": [{"path": "/dev/input/event7", "name": "Test Pad"}]}
        });
        harness.step();
        harness.step();
        for (label, path) in [
            ("Enabled", "gamepad.enabled"),
            ("Rescue combo", "gamepad.rescue_combo"),
            ("Grab in Navi", "gamepad.mode.grab_in_navi"),
            ("Reset on Disconnect", "gamepad.mode.reset_on_disconnect"),
        ] {
            let before = journey_value(&harness, path);
            let id = analog::field(&harness, label);
            goto(&mut harness, id);
            key(&mut harness, egui::Key::Enter);
            assert_ne!(journey_value(&harness, path), before);
        }
        let preset = analog::field(&harness, "Preset");
        goto(&mut harness, preset);
        step(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "gamepad.preset"),
            serde_json::json!("xbox")
        );
        let toggle = analog::field(&harness, "Test Pad · /dev/input/event7");
        goto(&mut harness, toggle);
        key(&mut harness, egui::Key::Enter);
        assert_eq!(
            journey_value(&harness, "gamepad.devices"),
            serde_json::json!(["/dev/input/event7"])
        );
        let path = analog::field(&harness, "Path");
        goto(&mut harness, path);
        key(&mut harness, egui::Key::Enter);
        assert!(native_focused(&harness));
        for _ in 0..20 {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        leave_editing(&mut harness);
        goto_with(&mut harness, |harness| analog::field(harness, "Path"));
        key(&mut harness, egui::Key::Enter);
        type_text(&mut harness, "/dev/input/event9");
        key(&mut harness, egui::Key::Escape);
        assert_eq!(
            journey_value(&harness, "gamepad.devices"),
            serde_json::json!(["/dev/input/event9"])
        );
        // Close goes out to the field's group.
        key(&mut harness, egui::Key::Escape);
        assert_eq!(
            harness
                .state()
                .focus
                .current()
                .map(crate::focus::NavNode::level),
            Some(crate::focus::Level::Group)
        );
    }

    // ---- Buttons journeys (slice 3b) ----
    //
    // Resolve Buttons controls by their semantic rects, since collapsed
    // groups change the Content order. The Layers chips and the callouts
    // are item groups; everything else is a native stop.

    use crate::bindings::{DockTarget, Situation};

    #[derive(Clone, Copy, Debug)]
    enum Region {
        Situations,
        Callouts,
    }

    /// Drive verbs to an item of a Buttons item group.
    fn engine_goto(harness: &mut Harness<StudioApp>, region: Region, index: usize, _bound: usize) {
        let group = match region {
            Region::Situations => ItemGroup::Situations,
            Region::Callouts => ItemGroup::Callouts,
        };
        goto(harness, group.item_id(index));
    }

    /// Verbs to native stop `stop`, then confirm: a button runs and a
    /// checkbox flips, like a click.
    fn activate(harness: &mut Harness<StudioApp>, stop: usize) {
        goto_stop(harness, stop);
        key(harness, egui::Key::Enter);
    }

    /// The "Add Modset" chip's index in the Modsets group.
    fn plus_modset(harness: &Harness<StudioApp>) -> usize {
        let id = node_labelled(harness, "Add Modset", |node| {
            matches!(
                node.kind,
                crate::focus::NodeKind::Item(ItemGroup::Situations, _)
            )
        });
        match harness.state().focus.node(id).map(|node| node.kind.clone()) {
            Some(crate::focus::NodeKind::Item(_, index)) => index,
            _ => unreachable!(),
        }
    }

    fn callout_index(harness: &Harness<StudioApp>, code: &str) -> usize {
        harness
            .state()
            .buttons
            .callout_rects
            .iter()
            .position(|(drawn, _)| drawn == code)
            .unwrap_or_else(|| panic!("callout for {code} is drawn"))
    }

    fn open_bindings() -> Harness<'static, StudioApp> {
        let config = journey_config("buttons");
        let mut harness = require_harness([1440.0, 920.0], config);
        open_controller_tab(&mut harness, ControllerTab::Bindings);
        harness
    }

    fn buttons_stop(harness: &Harness<StudioApp>, key: &str) -> usize {
        let rect = crate::bindings::page_rects(&harness.ctx)
            .picks
            .into_iter()
            .find(|(name, _)| name == key)
            .unwrap_or_else(|| panic!("{key} is drawn"))
            .1;
        harness
            .state()
            .content_focus
            .iter()
            .position(|(_, drawn)| *drawn == rect)
            .unwrap_or_else(|| panic!("{key} is a Content stop"))
    }

    /// Verbs to the Buttons control `key`; returns its stop.
    fn buttons_goto(harness: &mut Harness<StudioApp>, key: &str) -> usize {
        // Re-resolve the drawn rect every frame: opening a panel or the dock
        // can shift the Content order between verbs.
        goto_with(harness, |harness| {
            let rect = crate::bindings::page_rects(&harness.ctx)
                .picks
                .into_iter()
                .find(|(name, _)| name == key)
                .unwrap_or_else(|| panic!("{key} is drawn"))
                .1;
            harness
                .state()
                .content_focus
                .iter()
                .find(|(_, drawn)| *drawn == rect)
                .map(|(id, _)| *id)
                .unwrap_or_else(|| panic!("{key} is a Content stop"))
        });
        buttons_stop(harness, key)
    }

    /// Verbs to the Buttons control `key`, then confirm.
    fn buttons_activate(harness: &mut Harness<StudioApp>, key: &str) {
        let stop = buttons_stop(harness, key);
        activate(harness, stop);
    }

    /// D7 Buttons layers, verbs only: the ring reaches a chip, confirm
    /// selects it, confirm on "Add Modset" creates a valid modset.
    #[test]
    fn buttons_situation_tabs_keys_only() {
        let mut harness = open_bindings();
        buttons_stop(&harness, "modset:settings");
        buttons_stop(&harness, "display");
        engine_goto(&mut harness, Region::Situations, 1, 12);
        key(&mut harness, egui::Key::Enter);
        assert_eq!(harness.state().buttons.situation, Situation::Set(0));
        engine_goto(&mut harness, Region::Situations, 0, 12);
        key(&mut harness, egui::Key::Enter);
        assert_eq!(harness.state().buttons.situation, Situation::Desktop);
        let before = journey_value(&harness, "gamepad.navi.modset")
            .as_array()
            .unwrap()
            .len();
        let plus = plus_modset(&harness);
        engine_goto(&mut harness, Region::Situations, plus, 12);
        key(&mut harness, egui::Key::Enter);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.modset")
                .as_array()
                .unwrap()
                .len(),
            before + 1
        );
        assert_eq!(harness.state().buttons.situation, Situation::Set(before));
    }

    /// Next and previous cycle the layers while the Layers group has the
    /// ring, wrapping, and keep the ring on the selected chip.
    #[test]
    fn buttons_layers_cycle_with_next_and_previous() {
        let mut harness = open_bindings();
        engine_goto(&mut harness, Region::Situations, 0, 12);
        press_verb(&mut harness, Verb::Next);
        assert_eq!(harness.state().buttons.situation, Situation::Set(0));
        assert_eq!(
            harness.state().focus.current_item(),
            Some((ItemGroup::Situations, 1))
        );
        press_verb(&mut harness, Verb::Previous);
        press_verb(&mut harness, Verb::Previous);
        assert_ne!(
            harness.state().buttons.situation,
            Situation::Desktop,
            "previous from Base wraps to the last layer"
        );
        assert_eq!(
            harness.state().controller_tab,
            ControllerTab::Bindings,
            "the page stays"
        );
    }

    /// D7 Buttons combos, verbs only: the Open chip opens the combo dock,
    /// the First list steps the draft, Apply writes it, Clear empties.
    #[test]
    fn buttons_combo_edit_clear_keys_only() {
        let mut harness = open_bindings();
        buttons_activate(&mut harness, "modset:press-together");
        buttons_activate(&mut harness, "combo:open");
        assert!(matches!(
            &harness.state().buttons.dock,
            Some(DockTarget::Combo(_))
        ));
        // SELECT -> START is a rejected duplicate draft, so two steps land
        // on THUMBL; the draft applies on Apply only.
        buttons_goto(&mut harness, "combo:first");
        step(&mut harness, 2);
        assert_eq!(
            journey_value(&harness, "gamepad.open_combo"),
            serde_json::json!(["BTN_SELECT", "BTN_START"]),
            "draft stays unapplied"
        );
        buttons_activate(&mut harness, "combo:apply");
        assert_eq!(
            journey_value(&harness, "gamepad.open_combo"),
            serde_json::json!(["BTN_THUMBL", "BTN_START"])
        );
        assert!(harness.state().buttons.dock.is_none());
        buttons_activate(&mut harness, "combo:open");
        buttons_activate(&mut harness, "combo:clear");
        assert_eq!(
            journey_value(&harness, "gamepad.open_combo"),
            serde_json::json!([])
        );
        assert!(harness.state().buttons.dock.is_none());
    }

    /// D7 Buttons dock, verbs only: search filters, Nothing removes the
    /// binding, Default restores it, Reset keeps defaults, Close shuts.
    #[test]
    fn buttons_dock_assign_keys_only() {
        let mut harness = open_bindings();
        let south = callout_index(&harness, "BTN_SOUTH");
        engine_goto(&mut harness, Region::Callouts, south, 60);
        key(&mut harness, egui::Key::Enter);
        assert!(harness.state().buttons.dock.is_some());
        let search = buttons_goto(&mut harness, "dock:search");
        key(&mut harness, egui::Key::Enter);
        assert_native_stop(&harness, search);
        type_text(&mut harness, "workspace");
        assert_eq!(harness.state().buttons.search, "workspace");
        for _ in 0.."workspace".len() {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        assert_eq!(harness.state().buttons.search, "");
        key(&mut harness, egui::Key::Escape);
        assert!(
            harness.state().buttons.dock.is_some(),
            "Esc leaves the box only"
        );
        for (control, expected) in [
            ("dock:nothing", serde_json::Value::Null),
            ("dock:default", serde_json::json!("pointer.left")),
            ("dock:reset", serde_json::json!("pointer.left")),
        ] {
            buttons_activate(&mut harness, control);
            assert_eq!(
                journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH"),
                expected,
                "{control}"
            );
        }
        buttons_activate(&mut harness, "dock:close");
        assert!(harness.state().buttons.dock.is_none());
    }

    /// A changed callout offers Reset as a Callouts field; confirming it
    /// restores the default for the shown situation.
    #[test]
    fn buttons_changed_callout_reset_keys_only() {
        let mut harness = open_bindings();
        let expected =
            crate::model::template_model()["gamepad"]["navi"]["bindings"]["BTN_TL"].clone();
        harness.state_mut().model["gamepad"]["navi"]["bindings"]["BTN_TL"] =
            serde_json::json!("pointer.right");
        harness.state_mut().mark_edited();
        harness.step();
        harness.step();
        let reset = harness
            .state()
            .focus
            .nodes()
            .iter()
            .find(|node| {
                node.label.starts_with("Reset ")
                    && matches!(
                        node.kind,
                        crate::focus::NodeKind::Item(ItemGroup::Callouts, _)
                    )
            })
            .map(|node| node.id)
            .expect("a changed callout offers Reset");
        goto(&mut harness, reset);
        key(&mut harness, egui::Key::Enter);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.bindings.BTN_TL"),
            expected,
            "Reset restores the daemon default"
        );
        assert!(
            harness
                .state()
                .buttons
                .callout_resets
                .iter()
                .all(|(code, _)| code != "BTN_TL"),
            "the Reset field disappears once the control matches the default"
        );
    }

    /// D7 Buttons display, verbs only: the Layout list cycles the hint
    /// options, and the pad number editor steps the trigger threshold.
    #[test]
    fn buttons_layout_and_threshold_keys_only() {
        let mut harness = open_bindings();
        buttons_activate(&mut harness, "display");
        buttons_goto(&mut harness, "display:layout");
        step(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "gamepad.button_glyphs"),
            serde_json::json!("xbox")
        );
        step(&mut harness, -1);
        assert_eq!(
            journey_value(&harness, "gamepad.button_glyphs"),
            serde_json::json!("auto")
        );
        buttons_activate(&mut harness, "modset:press-together");
        buttons_goto(&mut harness, "combo:threshold");
        let before = journey_value(&harness, "gamepad.navi.pointer.trigger_threshold");
        press_verb(&mut harness, Verb::Confirm);
        assert_eq!(harness.state().hint_state().0, "Edit");
        press_verb(&mut harness, Verb::Right);
        press_verb(&mut harness, Verb::Confirm);
        assert_ne!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_threshold"),
            before
        );
    }

    /// D7 Buttons defaults, verbs only: after removing a binding, the
    /// Display diff's Revert restores it.
    #[test]
    fn buttons_defaults_revert_keys_only() {
        let mut harness = open_bindings();
        let south = callout_index(&harness, "BTN_SOUTH");
        engine_goto(&mut harness, Region::Callouts, south, 60);
        key(&mut harness, egui::Key::Enter);
        buttons_activate(&mut harness, "dock:nothing");
        assert_eq!(
            journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH"),
            serde_json::Value::Null
        );
        for _ in 0..3 {
            if harness.state().buttons.dock.is_none() {
                break;
            }
            key(&mut harness, egui::Key::Escape);
        }
        buttons_activate(&mut harness, "display");
        assert_eq!(
            harness.state().buttons.panel,
            Some(crate::bindings::ButtonsPanel::Display)
        );
        let bound = harness.state().content_focus.len();
        for _ in 0..bound {
            if journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH")
                == serde_json::json!("pointer.left")
            {
                break;
            }
            buttons_activate(&mut harness, "display:revert:0");
        }
        assert_eq!(
            journey_value(&harness, "gamepad.navi.bindings.BTN_SOUTH"),
            serde_json::json!("pointer.left")
        );
    }

    // ---- Analog journeys (slice 3c) ----
    //
    // Fixture shape with the example config (synced: scroll matches the
    // pointer): 30 Content stops. Shared deadzone/curve (0, 1), Sync (2),
    // pointer card (Enabled 3, Reset 4, source 5, Speed 6, Max step 7,
    // inverts 8-9), scroll card (10-15 mirrored), accel Enabled (16),
    // decel input (17), Full decel (18), accel input (19), Full accel
    // (20), Smoothing (21), SOCD (22), preset (23), +Point (24), Edit as
    // points (25), Clear (26), Trigger Deadzone (27), Full Pull (28),
    // Trigger Curve (29; hidden once points exist).

    fn open_analog() -> Harness<'static, StudioApp> {
        let config = journey_config("analog");
        let mut harness = require_harness([1440.0, 920.0], config);
        open_controller_tab(&mut harness, ControllerTab::Analog);
        harness
    }

    /// Retype the numeric box at Content stop `stop`, already editing it:
    /// clear past any display length, then type. Clearing empties the
    /// box, and the first valid-to-invalid transition churns auto-ids and
    /// drops native focus (known wart); only then re-enter the stop for
    /// the box's new id.
    fn retype_numeric_stop(harness: &mut Harness<StudioApp>, stop: usize, text: &str) {
        for _ in 0..12 {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        let expected = harness.state().content_focus.get(stop).map(|(id, _)| *id);
        let focused = harness.ctx.memory(|memory| memory.focused());
        if focused.is_none() || focused != expected {
            leave_editing(harness);
            goto_stop(harness, stop);
            key(harness, egui::Key::Enter);
            assert_native_stop(harness, stop);
        }
        type_text(harness, text);
    }

    /// Verbs to the box at `stop`, then keyboard confirm to type. A worker
    /// event can relayout the page and drop the new focus, so confirm is
    /// retried a few times before the assertion.
    fn edit_stop(harness: &mut Harness<StudioApp>, stop: usize) {
        for _ in 0..3 {
            goto_stop(harness, stop);
            key(harness, egui::Key::Enter);
            let expected = harness.state().content_focus.get(stop).map(|(id, _)| *id);
            if expected.is_some() && harness.ctx.memory(|memory| memory.focused()) == expected {
                return;
            }
        }
        assert_native_stop(harness, stop);
    }

    /// Chrome stop `index` trails the page: path, load, undo, redo,
    /// changes, manual, hot, save, restart. `trailing` is 9 in Manual
    /// mode, 8 in Hot save where the save button hides.
    fn chrome_stop(harness: &Harness<StudioApp>, trailing: usize, index: usize) -> usize {
        harness.state().content_focus.len() - trailing + index
    }

    /// Leave native editing; the ring stays on the field.
    fn leave_editing(harness: &mut Harness<StudioApp>) {
        if native_focused(harness) {
            key(harness, egui::Key::Escape);
        }
    }

    /// Run a chrome button by verbs from any state.
    fn press_chrome(harness: &mut Harness<StudioApp>, trailing: usize, index: usize) {
        leave_editing(harness);
        let stop = chrome_stop(harness, trailing, index);
        activate(harness, stop);
    }

    /// Retype a long text stop (the command-bar path): clear past any
    /// path length, re-enter when emptying drops native focus, then type.
    fn retype_long_stop(harness: &mut Harness<StudioApp>, stop: usize, text: &str) {
        for _ in 0..512 {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        let expected = harness.state().content_focus.get(stop).map(|(id, _)| *id);
        let focused = harness.ctx.memory(|memory| memory.focused());
        if focused.is_none() || focused != expected {
            leave_editing(harness);
            edit_stop(harness, stop);
        }
        type_text(harness, text);
    }

    /// Step until `done` or `max` frames pass; save and restart finish
    /// on worker threads, so the journey polls instead of sleeping.
    fn poll_frames(
        harness: &mut Harness<StudioApp>,
        max: usize,
        done: impl Fn(&Harness<StudioApp>) -> bool,
    ) {
        for _ in 0..max {
            if done(harness) {
                return;
            }
            harness.step();
        }
        assert!(done(harness), "background work settled within {max} frames");
    }

    /// Daemon status through the worktree binary, best effort: journeys
    /// compare before/after text to prove a failed restart touched
    /// nothing, without requiring a live daemon. `last_scan_ms` ticks
    /// every rescan, so it is stripped before comparing.
    fn daemon_status_text() -> String {
        let raw = std::process::Command::new(daemon_binary())
            .arg("status")
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_default();
        if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(discovery) = value.pointer_mut("/gamepad/discovery") {
                discovery
                    .as_object_mut()
                    .map(|map| map.remove("last_scan_ms"));
            }
            // Parallel studio tests subscribe to the live daemon, so the
            // subscriber count moves without any restart.
            if let Some(map) = value.as_object_mut() {
                map.remove("subscribers");
            }
            return serde_json::to_string(&value).unwrap_or(raw);
        }
        raw
    }

    /// Dismiss the global error banner by verbs. The banner trails the
    /// Content region, so it always holds the last stop while showing.
    fn dismiss_error_banner(harness: &mut Harness<StudioApp>) {
        leave_editing(harness);
        assert!(
            !harness.state().error.is_empty(),
            "a banner is showing to dismiss"
        );
        let before = harness.state().content_focus.len();
        activate(harness, before - 1);
        assert!(
            harness.state().error.is_empty(),
            "confirm on Dismiss clears the banner"
        );
        assert_eq!(harness.state().content_focus.len(), before - 1);
    }

    /// Step the source combo the ring sits on and confirm the conflict
    /// prompt when one rises. Banner actions join Content right after
    /// Sync; the first action always applies the source.
    fn cycle_source(harness: &mut Harness<StudioApp>, down: bool) {
        let before = harness.state().content_focus.len();
        step(harness, if down { 1 } else { -1 });
        if harness.state().source_prompt.is_none() {
            return;
        }
        let grown = harness.state().content_focus.len() - before;
        assert!(
            grown == 2 || grown == 3,
            "the prompt banner adds 2-3 action stops, added {grown}"
        );
        activate(harness, 3);
        assert!(
            harness.state().source_prompt.is_none(),
            "the banner action commits the source"
        );
        assert_eq!(harness.state().content_focus.len(), before);
    }

    /// D7 Analog consumers, verbs only: Enabled toggles the card's rows,
    /// the source list cycles, Speed retypes, Reset restores defaults.
    #[test]
    fn analog_consumers_keys_only() {
        let mut harness = open_analog();
        assert_eq!(harness.state().content_focus.len(), 39);

        activate(&mut harness, 3);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(false)
        );
        // Source, Speed, Max step, inverts and Reset leave with the card.
        assert_eq!(harness.state().content_focus.len(), 33);
        key(&mut harness, egui::Key::Enter);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(true)
        );
        assert_eq!(harness.state().content_focus.len(), 39);

        goto_stop(&mut harness, 5);
        cycle_source(&mut harness, true);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.stick"),
            serde_json::json!("right"),
            "a step cycles the source left -> right"
        );
        goto_stop(&mut harness, 5);
        cycle_source(&mut harness, true);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.source"),
            serde_json::json!("dpad"),
            "a step cycles the source right -> D-pad"
        );

        edit_stop(&mut harness, 6);
        retype_numeric_stop(&mut harness, 6, "4000");
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.speed"),
            serde_json::json!(4000.0)
        );
        leave_editing(&mut harness);
        activate(&mut harness, 4);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.speed"),
            serde_json::json!(3200.0),
            "Reset restores the daemon default speed"
        );
    }

    /// D7 Analog sync, verbs only: Sync off splits the response rows per
    /// consumer, Sync back on copies the pointer's values to scroll.
    #[test]
    fn analog_sync_keys_only() {
        let mut harness = open_analog();
        activate(&mut harness, 2);
        // Unsynced: 4 response rows left, a 3-stop shared frame plus two
        // 11-stop consumer frames right; Sync moves to stop 4.
        assert_eq!(harness.state().content_focus.len(), 52);

        edit_stop(&mut harness, 2);
        retype_numeric_stop(&mut harness, 2, "25");
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.scroll_deadzone"),
            serde_json::json!(0.25)
        );
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.deadzone"),
            serde_json::json!(0.1),
            "the pointer keeps its own deadzone while unsynced"
        );
        // Clearing the box raised a banner; dismiss it by verbs so the Sync
        // toggle below sees the valid-state stop count.
        dismiss_error_banner(&mut harness);
        activate(&mut harness, 4);
        assert_eq!(harness.state().content_focus.len(), 39);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.scroll_deadzone"),
            serde_json::json!(0.1),
            "Sync on copies the pointer deadzone to scroll"
        );
    }

    /// D7 Analog acceleration, verbs only: pedal inputs cycle skipping the
    /// other pedal, multipliers retype, SOCD and presets cycle, the pull
    /// sliders step.
    #[test]
    fn analog_accel_keys_only() {
        let mut harness = open_analog();

        // ABS_Z(0) -> ABS_RZ(1) is the other pedal's input, so a step skips
        // to the first button.
        goto_stop(&mut harness, 17);
        step(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.decel_axis"),
            serde_json::json!("BTN_DPAD_UP")
        );
        step(&mut harness, -1);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.decel_axis"),
            serde_json::json!("ABS_Z")
        );

        edit_stop(&mut harness, 18);
        retype_numeric_stop(&mut harness, 18, "0.2");
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.accel.decel_floor"),
            serde_json::json!(0.2)
        );
        leave_editing(&mut harness);

        goto_stop(&mut harness, 22);
        step(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.speed_socd"),
            serde_json::json!("first"),
            "a step cycles the SOCD last -> first"
        );

        edit_stop(&mut harness, 29);
        retype_numeric_stop(&mut harness, 29, "5");
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_curve"),
            serde_json::json!(5.0)
        );
        // Clearing the box raised a banner; dismiss it by verbs so the curve
        // cycle below sees the valid-state stop count.
        dismiss_error_banner(&mut harness);

        // Custom -> Linear resets the curve; Linear -> Soft start writes
        // two shape points and hides the curve row.
        goto_stop(&mut harness, 23);
        step(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_curve"),
            serde_json::json!(1.0)
        );
        step(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_points")
                .as_array()
                .map(Vec::len),
            Some(2)
        );
        goto_with(&mut harness, |harness| {
            analog::field(harness, "Trigger Deadzone")
        });
        press_verb(&mut harness, Verb::Confirm);
        press_verb(&mut harness, Verb::Right);
        press_verb(&mut harness, Verb::Confirm);
        assert_ne!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_deadzone"),
            serde_json::json!(0.1),
            "Right steps the pull deadzone slider"
        );
    }

    /// D7 Analog shape points, verbs only: + Point adds and selects a
    /// point, its Pull slider steps, Delete Point and Clear remove points.
    #[test]
    fn analog_shape_points_keys_only() {
        let mut harness = open_analog();
        let add = analog::field(&harness, "+ Point");
        goto(&mut harness, add);
        press_verb(&mut harness, Verb::Confirm);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_points")
                .as_array()
                .map(Vec::len),
            Some(1)
        );
        let before = journey_value(&harness, "gamepad.navi.pointer.trigger_points");
        let pull = analog::field(&harness, "Pull");
        goto(&mut harness, pull);
        press_verb(&mut harness, Verb::Confirm);
        press_verb(&mut harness, Verb::Right);
        press_verb(&mut harness, Verb::Confirm);
        assert_ne!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_points"),
            before
        );
        let delete = analog::field(&harness, "Delete Point");
        goto(&mut harness, delete);
        press_verb(&mut harness, Verb::Confirm);
        press_verb(&mut harness, Verb::Right);
        press_verb(&mut harness, Verb::Confirm);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.trigger_points"),
            serde_json::json!([])
        );
    }

    /// D7 Diagnostics, verbs only: PageUp/PageDown scroll the long content.
    #[test]
    fn diagnostics_scroll_keys_only() {
        let config = journey_config("diagnostics");
        let mut harness = require_harness([1440.0, 500.0], config);
        open_controller_tab(&mut harness, ControllerTab::Diagnostics);
        {
            let app = harness.state_mut();
            let mut live = app.live.lock().unwrap();
            live.status["gamepad"]["enabled"] = serde_json::json!(true);
            live.status["gamepad"]["connected"] =
                serde_json::json!([{"path": "shot-pad", "preset": "xbox"}]);
            live.status["gamepad"]["readers"] = serde_json::json!(["shot-pad"]);
        }
        harness.step();
        harness.step();
        let scroll_id = harness
            .state()
            .content_scroll_id
            .expect("content scroll area registers its id");
        assert!(
            harness.state().content_scroll_max > 0.0,
            "the forced long body must overflow the 500px viewport"
        );
        let offset = egui::containers::scroll_area::State::load(&harness.ctx, scroll_id)
            .map(|state| state.offset.y);
        assert_eq!(offset, Some(0.0));
        harness.key_press(egui::Key::PageDown);
        harness.step();
        harness.step();
        let down = egui::containers::scroll_area::State::load(&harness.ctx, scroll_id)
            .map(|state| state.offset.y);
        assert!(
            down.is_some_and(|y| y > 0.0),
            "PageDown scrolls down, got {down:?}"
        );
        harness.key_press(egui::Key::PageDown);
        harness.step();
        harness.step();
        let further = egui::containers::scroll_area::State::load(&harness.ctx, scroll_id)
            .map(|state| state.offset.y);
        assert!(
            further.unwrap_or(0.0) >= down.unwrap_or(0.0),
            "repeated PageDown keeps going down"
        );
        harness.key_press(egui::Key::PageUp);
        harness.step();
        harness.step();
        let up = egui::containers::scroll_area::State::load(&harness.ctx, scroll_id)
            .map(|state| state.offset.y);
        assert!(
            up.unwrap_or(f32::MAX) < further.unwrap_or(0.0),
            "PageUp scrolls back up"
        );
    }

    // ---- FlyDigi journeys (slice 3d) ----

    use crate::flydigi::fixture::{FixtureOptions, FixtureState};

    fn open_flydigi(state: FixtureState) -> Harness<'static, StudioApp> {
        let config = journey_config("flydigi");
        let mut harness = require_harness([1440.0, 920.0], config);
        let app = harness.state_mut();
        app.section = Section::FlyDigi;
        app.flydigi = crate::flydigi::Page::fixture(FixtureOptions {
            state,
            slot: 0,
            focus: Some("all".to_string()),
        });
        harness.step();
        harness.step();
        harness
    }

    // Fixture shape, slot 0 Idle with every card expanded and every
    // Advanced block collapsed: 264 page stops, then the chrome. Status 0-2
    // (Refresh, Read, Save), slot tabs 3-6, profile name 7, mapping toggle
    // 8, "+ Add" and unchanged buttons 9-18, mapped rows 19-44 (paddle M1
    // at 19: target, turbo, Delete, rate, turbo type), the last group's
    // buttons 45-46, curve sample and output 47-54, motion 55-59,
    // vibration 60-91, + Add macro 92, lighting levels 93-96, all-units
    // colour 97, the selected unit (picker, red, green, blue, copy to all)
    // 98-102, per-unit swatches 103-262, Show folder 263. A dirty page adds
    // Discard at 3; changed keys also add Revert all in the mapping header.
    // A pending write adds Confirm and Cancel after the slot tabs. An open
    // Delete adds Cancel and Delete right after it.

    // ---- Popup journeys (slice 3e) ----
    //
    // Every Popup tab starts with the urgent button (0); the tab strip is
    // the section's pages, not stops. Field stops start at 1. With the
    // example config: Panel has 58 stops, Behavior 37, Theme 63, Bars 12
    // (30 with one bar), and Inputs 36 including the command bar.
    // Inputs records keys, buttons, and Default for each of the eight verbs.

    use crate::PopupTab;

    // D8 journeys (on-screen keyboard, pickers) live in tests/osk.rs.
    mod analog;
    mod devices;
    mod flydigi;
    mod keyboard;
    mod layout;
    mod modsets;
    mod osk;
    mod popup_lists;
    mod popup_verbs;
    mod tree;
    mod ux_lint;
    mod verbs;

    // ---- Keyboard journeys (slice 3f) ----
    //
    // Stop map: filter text 0, clear 1 (only while the filter is
    // non-empty), selected-key chip next while a key is selected, Reload
    // after those, Owner 2, Context 3 and Conflicts Only 4, then the 104
    // ANSI caps in draw order (escape first at 5).

    fn open_keyboard() -> Harness<'static, StudioApp> {
        let config = journey_config("keyboard");
        let mut harness = require_harness([1440.0, 920.0], config);
        harness.state_mut().section = Section::Keyboard;
        harness.state_mut().keymap = crate::keymap::NiriKeymap::default();
        harness.state_mut().shortcuts =
            crate::shortcuts::Inventory::niri_only(&harness.state().keymap);
        harness.state_mut().keymap_at = std::time::Instant::now();
        harness.step();
        harness.step();
        harness
    }

    /// D7 Keyboard toolbar, verbs only: filter text lands and shows
    /// Clear, Clear empties it, Reload re-reads without moving stops.
    #[test]
    fn keyboard_toolbar_keys_only() {
        let mut harness = open_keyboard();
        assert_eq!(harness.state().content_focus.len(), 118);

        edit_stop(&mut harness, 0);
        type_text(&mut harness, "zzz-no-such-bind-zzz");
        assert_eq!(
            harness.state().keymap_search,
            "zzz-no-such-bind-zzz".to_string()
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 119);
        leave_editing(&mut harness);

        activate(&mut harness, 1);
        assert_eq!(harness.state().keymap_search, String::new());
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 118);
        leave_editing(&mut harness);

        activate(&mut harness, 1);
        harness.step();
        assert!(harness.state().content_focus.len() >= 118);
    }

    /// D7 Keyboard board, verbs only: Space on the escape cap selects it
    /// and shows the chip, Space on the chip clears it, Space on the cap
    /// again toggles it off.
    #[test]
    fn keyboard_board_keys_only() {
        let mut harness = open_keyboard();
        assert_eq!(harness.state().content_focus.len(), 118);

        activate(&mut harness, 5);
        assert_eq!(harness.state().keymap_selected, Some("escape".to_string()));
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 119);
        leave_editing(&mut harness);

        // The chip sits at 1 while no filter text is typed.
        activate(&mut harness, 1);
        assert_eq!(harness.state().keymap_selected, None);
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 118);
        leave_editing(&mut harness);

        // Selecting from the cap and pressing it again toggles off.
        activate(&mut harness, 5);
        assert_eq!(harness.state().keymap_selected, Some("escape".to_string()));
        leave_editing(&mut harness);
        // The chip pushed the escape cap from 5 to 6.
        activate(&mut harness, 6);
        assert_eq!(harness.state().keymap_selected, None);
    }

    fn open_popup(tab: PopupTab) -> Harness<'static, StudioApp> {
        let config = journey_config("popup");
        let mut harness = require_harness([1440.0, 920.0], config);
        let app = harness.state_mut();
        app.section = Section::Popup;
        app.popup_tab = tab;
        harness.step();
        harness.step();
        harness
    }

    /// D7 Popup panel, verbs only: urgent toggle, tab switching, segmented
    /// pick, length retype + unit switch, placement text/segmented/add.
    #[test]
    fn popup_panel_keys_only() {
        let mut harness = open_popup(PopupTab::PanelPlacements);
        assert_eq!(harness.state().content_focus.len(), 58);

        // Urgent simulation toggles twice from the preview card button.
        activate(&mut harness, 0);
        assert!(harness.state().preview.urgent);
        key(&mut harness, egui::Key::Enter);
        assert!(!harness.state().preview.urgent);
        leave_editing(&mut harness);

        // The tabs are the section's pages: next switches without a
        // pointer and keeps the ring's depth.
        press_verb(&mut harness, Verb::Next);
        assert_eq!(harness.state().popup_tab, PopupTab::BehaviorPeekAnimation);
        assert_eq!(harness.state().content_focus.len(), 37);
        press_verb(&mut harness, Verb::Previous);
        assert_eq!(harness.state().popup_tab, PopupTab::PanelPlacements);
        assert_eq!(harness.state().content_focus.len(), 58);
        leave_editing(&mut harness);

        // Outputs: combined -> focused via its own segment stop.
        activate(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "popup.outputs"),
            serde_json::json!("focused")
        );
        leave_editing(&mut harness);

        // Width retypes to 40%, then the unit switch flips it to pixels.
        edit_stop(&mut harness, 11);
        retype_numeric_stop(&mut harness, 11, "40");
        assert_eq!(
            journey_value(&harness, "popup.width"),
            serde_json::json!("40%")
        );
        leave_editing(&mut harness);
        activate(&mut harness, 12);
        assert_ne!(
            journey_value(&harness, "popup.width"),
            serde_json::json!("40%"),
            "the unit switch converts the length to pixels"
        );
        leave_editing(&mut harness);

        // Labels toggle, placement output retype, placement X pick.
        activate(&mut harness, 24);
        assert_eq!(
            journey_value(&harness, "popup.show_labels"),
            serde_json::json!(true)
        );
        leave_editing(&mut harness);
        edit_stop(&mut harness, 27);
        for _ in 0.."HDMI-A-1".len() {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        type_text(&mut harness, "HDMI-A-9");
        assert_eq!(
            journey_value(&harness, "popup.placements.0.output"),
            serde_json::json!("HDMI-A-9")
        );
        leave_editing(&mut harness);
        activate(&mut harness, 29);
        assert_eq!(
            journey_value(&harness, "popup.placements.0.x"),
            serde_json::json!("left")
        );
        leave_editing(&mut harness);

        // Add placement grows the card by one 11-stop row; Delete opens
        // its confirmation (Cancel 49, Delete 50), which removes exactly
        // that row.
        activate(&mut harness, 48);
        harness.step();
        assert_eq!(
            harness.state().model["popup"]["placements"]
                .as_array()
                .map_or(0, Vec::len),
            3
        );
        assert_eq!(harness.state().content_focus.len(), 69);
        leave_editing(&mut harness);
        activate(&mut harness, 48);
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 71);
        leave_editing(&mut harness);
        activate(&mut harness, 50);
        harness.step();
        assert_eq!(
            harness.state().model["popup"]["placements"]
                .as_array()
                .map_or(0, Vec::len),
            2
        );
        assert_eq!(harness.state().content_focus.len(), 58);
    }

    /// D7 Popup behavior, verbs only: navigation pick, grab/deadline
    /// retypes, close toggle, peek and animation numbers.
    #[test]
    fn popup_behavior_keys_only() {
        let mut harness = open_popup(PopupTab::BehaviorPeekAnimation);
        assert_eq!(harness.state().content_focus.len(), 37);

        activate(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "behavior.navigation"),
            serde_json::json!("deferred")
        );
        leave_editing(&mut harness);

        edit_stop(&mut harness, 4);
        retype_numeric_stop(&mut harness, 4, "120");
        assert_eq!(
            journey_value(&harness, "behavior.popup_grab_region"),
            serde_json::json!(120.0)
        );
        leave_editing(&mut harness);

        activate(&mut harness, 6);
        // The example leaves the default on; Space turns it off.
        assert_eq!(
            journey_value(&harness, "behavior.close_on_outside_click"),
            serde_json::json!(false)
        );
        leave_editing(&mut harness);

        edit_stop(&mut harness, 18);
        retype_numeric_stop(&mut harness, 18, "2500");
        assert_eq!(
            journey_value(&harness, "peek.duration_ms"),
            serde_json::json!(2500)
        );
        leave_editing(&mut harness);

        edit_stop(&mut harness, 27);
        retype_numeric_stop(&mut harness, 27, "0.75");
        assert_eq!(
            journey_value(&harness, "animation.open_scale"),
            serde_json::json!(0.75)
        );
    }

    /// D7 Popup theme, verbs only: fill-mode cycle hides/shows rows, hex
    /// retype, indicator pick, new-theme create + cycle back to none.
    #[test]
    fn popup_theme_keys_only() {
        // Theme files persist beside the journey config; clear them so
        // the candidate list is deterministic on every run.
        let journey_dir =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/journey/themes");
        std::fs::remove_dir_all(&journey_dir).ok();
        let mut harness = open_popup(PopupTab::Theme);
        assert_eq!(harness.state().content_focus.len(), 63);

        // Fill mode radial -> flat hides the end color; -> linear shows
        // the end color and the angle row.
        goto_stop(&mut harness, 3);
        step(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "style.background_mode"),
            serde_json::json!("flat")
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 61);
        step(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "style.background_mode"),
            serde_json::json!("linear")
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 64);
        leave_editing(&mut harness);

        // Background hex retypes; the swatch stop next door stays put.
        edit_stop(&mut harness, 4);
        for _ in 0.."#f21b2530".len() {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        type_text(&mut harness, "#11223344");
        assert_eq!(
            journey_value(&harness, "style.background"),
            serde_json::json!("#11223344")
        );
        leave_editing(&mut harness);

        // Urgent indicator badge -> none drops the badge radius row.
        // Linear mode showed the angle row at 24, so the indicator sits
        // one stop later than the radial map.
        activate(&mut harness, 50);
        assert_eq!(
            journey_value(&harness, "style.urgent_indicator"),
            serde_json::json!("none")
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 63);
        leave_editing(&mut harness);

        // + New theme writes a valid file beside the journey config and
        // selects it; one Down cycles back to (none).
        activate(&mut harness, 2);
        harness.step();
        let theme = journey_value(&harness, "theme");
        assert!(
            theme
                .as_str()
                .is_some_and(|path| path.ends_with("custom-1.toml")),
            "creating a theme selects it, got {theme}"
        );
        assert!(
            journey_dir.join("custom-1.toml").is_file(),
            "theme file written beside the journey config"
        );
        leave_editing(&mut harness);
        goto_stop(&mut harness, 1);
        step(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "theme"),
            serde_json::Value::Null,
            "Down wraps the single candidate back to (none)"
        );
    }

    /// D7 Popup bars, verbs only: enable, add, edge cycle, output retype,
    /// delete. An empty example starts at 7 stops.
    #[test]
    fn popup_bars_keys_only() {
        let mut harness = open_popup(PopupTab::Bars);
        assert_eq!(harness.state().content_focus.len(), 12);

        let enabled_before = journey_value(&harness, "bars_enabled");
        activate(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "bars_enabled"),
            serde_json::json!(!enabled_before.as_bool().unwrap_or(false))
        );
        leave_editing(&mut harness);

        activate(&mut harness, 2);
        harness.step();
        assert_eq!(
            harness.state().model["bars"].as_array().map_or(0, Vec::len),
            1
        );
        assert_eq!(harness.state().content_focus.len(), 30);
        leave_editing(&mut harness);

        // Edge top -> bottom; the width/height limits swap with it.
        goto_stop(&mut harness, 5);
        step(&mut harness, 1);
        assert_eq!(
            journey_value(&harness, "bars.0.edge"),
            serde_json::json!("bottom")
        );
        leave_editing(&mut harness);

        edit_stop(&mut harness, 3);
        for _ in 0..30 {
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        type_text(&mut harness, "HDMI-A-9");
        assert_eq!(
            journey_value(&harness, "bars.0.output"),
            serde_json::json!("HDMI-A-9")
        );
        leave_editing(&mut harness);

        // Delete opens its confirmation: Cancel 3, Delete 4.
        activate(&mut harness, 2);
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 32);
        leave_editing(&mut harness);
        activate(&mut harness, 4);
        harness.step();
        assert_eq!(
            harness.state().model["bars"].as_array().map_or(0, Vec::len),
            0
        );
        assert_eq!(harness.state().content_focus.len(), 12);
    }

    /// D7 FlyDigi status, verbs only: the ring reaches the status buttons,
    /// the slot tabs and the last card's button.
    #[test]
    fn flydigi_status_keys_only() {
        let mut harness = open_flydigi(FixtureState::Idle);
        assert_eq!(harness.state().content_focus.len(), 273);
        for stop in [0, 3, 263] {
            goto_stop(&mut harness, stop);
            assert_eq!(focused_stop(&harness), Some(stop));
            assert!(!native_focused(&harness));
        }
    }

    /// D7 FlyDigi mapping, verbs only: arrows cycle a key target, Space
    /// toggles turbo (its rate rows leave with it), typing renames.
    #[test]
    fn flydigi_mapping_keys_only() {
        use niri_xmb::flydigi::config::KeyTarget;
        let mut harness = open_flydigi(FixtureState::Idle);

        // Key 18 target combo: Button(5) cycles one step down.
        goto_stop(&mut harness, 19);
        step(&mut harness, 1);
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().keys[18].target,
            KeyTarget::Button(6)
        );
        // The key edit adds Discard, the header Revert all, the row Revert;
        // the cycle's popup close repaints, so the same step already shows
        // all three and the combo sits at 21 with native focus still on it.
        assert_eq!(harness.state().content_focus.len(), 276);
        assert_eq!(focused_stop(&harness), Some(21));
        leave_editing(&mut harness);

        // Key 18 turbo toggle moved to 22 behind the added stops; Space
        // turns turbo off and the rate rows leave with it.
        activate(&mut harness, 22);
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().keys[18].turbo,
            0
        );
        assert_eq!(harness.state().content_focus.len(), 274);
        leave_editing(&mut harness);

        // Profile name moved to 8 behind Discard: typing renames it.
        edit_stop(&mut harness, 8);
        type_text(&mut harness, "X");
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().name,
            "ff14X"
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 274);
    }

    /// D7 FlyDigi macros, verbs only: Add macro seeds one editable step,
    /// the trigger cycles, the delay retypes, Remove unwinds everything.
    #[test]
    fn flydigi_macros_keys_only() {
        let mut harness = open_flydigi(FixtureState::Idle);

        activate(&mut harness, 92);
        {
            let macros = &harness.state().flydigi.config.as_ref().unwrap().macros;
            assert_eq!(macros.len(), 1);
            assert_eq!(macros[0].steps.len(), 1);
        }
        // Header row (button, trigger, remove) plus one step row (remove,
        // delay, key, press, release) plus Add step, plus Discard on the
        // dirty page: 10 new stops, one frame after the push.
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 283);
        leave_editing(&mut harness);

        // Trigger mode cycles 1 -> 2 without opening the popup.
        goto_stop(&mut harness, 94);
        step(&mut harness, 1);
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().macros[0].trigger_type,
            2
        );
        leave_editing(&mut harness);

        // Delay is a horizontal slider stop: Right walks it from the
        // 50 ms seed to 120 ms in 10 ms steps.
        // A worker event can relayout the page and drop native focus, so
        // each press re-enters the slider when it lost focus.
        edit_stop(&mut harness, 97);
        for _ in 0..20 {
            if harness.state().flydigi.config.as_ref().unwrap().macros[0].steps[0].time_ms >= 120 {
                break;
            }
            if !native_focused(&harness) {
                edit_stop(&mut harness, 97);
            }
            harness.key_press(egui::Key::ArrowRight);
            harness.step();
        }
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().macros[0].steps[0].time_ms,
            120
        );
        leave_editing(&mut harness);

        // Delete step, then Delete macro, each through its confirmation
        // (Cancel, then Delete right after the Delete field): the card
        // unwinds to one stop.
        activate(&mut harness, 96);
        harness.step();
        leave_editing(&mut harness);
        activate(&mut harness, 98);
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().macros[0]
                .steps
                .len(),
            0
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 278);
        leave_editing(&mut harness);
        activate(&mut harness, 95);
        harness.step();
        leave_editing(&mut harness);
        activate(&mut harness, 97);
        assert_eq!(
            harness
                .state()
                .flydigi
                .config
                .as_ref()
                .unwrap()
                .macros
                .len(),
            0
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 273);
    }

    /// D7 FlyDigi validation, verbs only: an over-long name blocks Save
    /// with the daemon's error; clearing it re-arms the write confirm.
    #[test]
    fn flydigi_validation_keys_only() {
        let mut harness = open_flydigi(FixtureState::Idle);

        edit_stop(&mut harness, 7);
        type_text(&mut harness, "XXXXXXX");
        assert_eq!(
            harness.state().flydigi.config.as_ref().unwrap().name,
            "ff14XXXXXXX"
        );
        assert!(
            harness.state().flydigi.validation_error().is_some(),
            "11 UTF-16 units exceed the 10-unit controller limit"
        );
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 274);
        leave_editing(&mut harness);

        // Save stays shut while the name is invalid: no confirm row.
        activate(&mut harness, 2);
        harness.step();
        assert_eq!(
            harness.state().content_focus.len(),
            274,
            "invalid edits never open the write confirm"
        );
        leave_editing(&mut harness);

        // Clearing the name re-validates; Save opens the confirm row and
        // Cancel closes it without sending a job. The dirty Discard sits
        // at 3, so the name box is stop 8 now.
        // The valid-to-invalid transition can churn ids and drop native
        // focus; re-enter the box until it is empty.
        edit_stop(&mut harness, 8);
        for _ in 0..30 {
            if harness
                .state()
                .flydigi
                .config
                .as_ref()
                .unwrap()
                .name
                .is_empty()
            {
                break;
            }
            if !native_focused(&harness) {
                edit_stop(&mut harness, 8);
            }
            harness.key_press(egui::Key::Backspace);
            harness.step();
        }
        assert_eq!(harness.state().flydigi.config.as_ref().unwrap().name, "");
        assert_eq!(harness.state().flydigi.validation_error(), None);
        leave_editing(&mut harness);
        activate(&mut harness, 2);
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 276);
        leave_editing(&mut harness);
        // Dirty Discard sits at 3, slots at 4-7, Confirm 8, Cancel 9.
        activate(&mut harness, 9);
        harness.step();
        assert_eq!(harness.state().content_focus.len(), 274);
    }

    /// D7 FlyDigi disconnected, verbs only: Retry, Refresh, Read slot, a
    /// disabled Save and the four slot tabs stay reachable. The editor —
    /// backups included — needs a loaded slot, so it builds nothing.
    #[test]
    fn flydigi_disconnected_keys_only() {
        let mut harness = open_flydigi(FixtureState::Disconnected);
        assert_eq!(harness.state().content_focus.len(), 17);

        for stop in [0, 7] {
            goto_stop(&mut harness, stop);
            assert_eq!(focused_stop(&harness), Some(stop));
        }
    }

    /// D7 command bar, verbs only: Load swaps the config, a missing path
    /// shows the banner with a Null model, and Load recovers back.
    #[test]
    fn chrome_command_bar_keys_only() {
        let config = journey_config("chrome_bar");
        let mut harness = require_harness([1440.0, 920.0], config);
        open_controller_tab(&mut harness, ControllerTab::Analog);
        assert_eq!(harness.state().content_focus.len(), 39);
        let good_path = harness.state().config_path.clone();

        let path = chrome_stop(&harness, 9, 0);
        edit_stop(&mut harness, path);
        retype_long_stop(&mut harness, path, "/nonexistent-dir-xyz/chrome.toml");
        press_chrome(&mut harness, 9, 1);
        assert_eq!(harness.state().model, serde_json::Value::Null);
        assert!(
            harness.state().error.contains("No such"),
            "missing file explains itself: {}",
            harness.state().error
        );
        dismiss_error_banner(&mut harness);

        let path = chrome_stop(&harness, 9, 0);
        edit_stop(&mut harness, path);
        retype_long_stop(&mut harness, path, &good_path);
        press_chrome(&mut harness, 9, 1);
        assert!(
            harness.state().model != serde_json::Value::Null,
            "load did not recover: {}",
            harness.state().error
        );
        assert!(harness.state().error.is_empty());
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(true)
        );
    }

    /// D7 history, verbs only: an edit pushes undo; undo restores the
    /// value and redo re-applies it.
    #[test]
    fn chrome_history_keys_only() {
        let mut harness = open_analog();
        assert_eq!(harness.state().content_focus.len(), 39);

        activate(&mut harness, 3);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(false)
        );
        assert_eq!(harness.state().content_focus.len(), 33);
        let depth = harness.state().history_undo.len();

        press_chrome(&mut harness, 9, 2);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(true)
        );
        assert_eq!(harness.state().content_focus.len(), 39);
        assert_eq!(harness.state().history_undo.len(), depth - 1);
        assert_eq!(harness.state().history_redo.len(), 1);

        press_chrome(&mut harness, 9, 3);
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(false)
        );
        assert_eq!(harness.state().content_focus.len(), 33);
    }

    /// Pending modset changes can be shown and hidden keys-only.
    #[test]
    fn chrome_changes_popover_keys_only() {
        let mut harness = open_bindings();
        harness.state_mut().model["gamepad"]["navi"]["modset"][0]["name"] =
            serde_json::json!("Navigation");
        harness.state_mut().mark_edited();
        harness.step();
        let close_stop = harness.state().content_focus.len();
        press_chrome(&mut harness, 9, 4);
        harness.step();
        assert!(harness.state().show_changes);
        assert!(harness.state().content_focus.len() > close_stop);
        leave_editing(&mut harness);
        // Wide layout builds popup controls after Path/Load and before the footer.
        activate(&mut harness, close_stop - 9 + 2);
        assert!(!harness.state().show_changes);
    }

    #[test]
    fn chrome_mode_switch_keys_only() {
        let mut harness = open_analog();
        let base = harness.state().content_focus.len();
        assert_eq!(harness.state().model, harness.state().loaded);
        assert!(!harness.state().save_in_flight);

        press_chrome(&mut harness, 9, 6);
        assert!(harness.state().hot_save);
        assert!(
            !harness.state().save_in_flight,
            "an empty patch never starts the save worker"
        );
        assert!(harness.state().error.is_empty());
        assert_eq!(harness.state().content_focus.len(), base - 1);

        press_chrome(&mut harness, 8, 5);
        assert!(!harness.state().hot_save);
        assert_eq!(harness.state().content_focus.len(), base);
    }

    /// D7 Save blocked, verbs only: an invalid edit disables Save. The
    /// disabled stop refuses native focus, and Space starts no worker
    /// and writes nothing.
    #[test]
    fn chrome_save_blocked_keys_only() {
        let config = journey_config("chrome_blocked");
        let mut harness = require_harness([1440.0, 920.0], config.clone());
        open_controller_tab(&mut harness, ControllerTab::Analog);
        let text_before = std::fs::read_to_string(&config).expect("journey config");

        edit_stop(&mut harness, 6);
        retype_numeric_stop(&mut harness, 6, "abc");
        assert!(harness.state().dirty());
        assert!(!harness.state().field_errors.is_empty());
        if !harness.state().error.is_empty() {
            dismiss_error_banner(&mut harness);
        }

        leave_editing(&mut harness);
        let save = chrome_stop(&harness, 9, 7);
        activate(&mut harness, save);
        assert!(
            harness.ctx.memory(|memory| memory.focused()).is_none(),
            "a disabled Save holds no native focus"
        );
        assert!(!harness.state().save_in_flight);
        for _ in 0..10 {
            harness.step();
        }
        assert!(!harness.state().save_in_flight);
        assert_eq!(
            std::fs::read_to_string(&config).expect("journey config"),
            text_before
        );
    }

    /// D7 save conflict, verbs only: an external edit fails the save
    /// with the conflict message, keeps the file, and never restarts.
    #[test]
    fn chrome_save_conflict_keys_only() {
        let config = journey_config("chrome_conflict");
        let mut harness = require_harness([1440.0, 920.0], config.clone());
        open_controller_tab(&mut harness, ControllerTab::Analog);
        let text_before = std::fs::read_to_string(&config).expect("journey config");

        activate(&mut harness, 3);
        std::fs::write(&config, format!("{text_before}\n# journey external edit\n"))
            .expect("external edit");

        press_chrome(&mut harness, 9, 7);
        poll_frames(&mut harness, 400, |harness| !harness.state().save_in_flight);
        assert!(
            harness.state().error.contains("changed on disk"),
            "conflict explains itself: {}",
            harness.state().error
        );
        assert!(
            std::fs::read_to_string(&config)
                .expect("journey config")
                .ends_with("# journey external edit\n")
        );
        assert!(harness.state().is_dirty);
        assert!(!harness.state().restart_in_flight);
    }

    /// D7 Restart guarded, verbs only: an invalid file fails validation
    /// before the daemon is touched, and the live status is unchanged.
    #[test]
    fn chrome_restart_invalid_keys_only() {
        let config = journey_config("chrome_restart");
        let mut harness = require_harness([1440.0, 920.0], config.clone());
        open_controller_tab(&mut harness, ControllerTab::Analog);
        let status_before = daemon_status_text();
        std::fs::write(&config, "[[[ broken toml \n").expect("break the config");

        press_chrome(&mut harness, 9, 8);
        poll_frames(&mut harness, 400, |harness| {
            !harness.state().restart_in_flight
        });
        assert!(
            harness.state().error.contains("validation"),
            "restart fails before stopping anything: {}",
            harness.state().error
        );
        assert_eq!(daemon_status_text(), status_before);
    }

    /// D7 narrow action bar, verbs only: under 700 px the same 9 chrome
    /// stops trail the page and the Changes toggle still works. Narrow
    /// builds the footer before the popover, so Close trails it.
    #[test]
    fn chrome_narrow_action_bar_keys_only() {
        let config = journey_config("chrome_narrow");
        // The 700-point narrow layout sits below the 900-logical-px minimum
        // window at the default fit; a 2.0 manual multiplier reaches it.
        let mut harness = require_harness_with_zoom([900.0, 920.0], 2.0, config);
        open_controller_tab(&mut harness, ControllerTab::Analog);
        assert_eq!(harness.state().content_focus.len(), 39);
        let page = 39 - 9;

        press_chrome(&mut harness, 9, 4);
        assert!(harness.state().show_changes);
        leave_editing(&mut harness);
        activate(&mut harness, page + 9);
        assert!(!harness.state().show_changes);
    }

    /// D7 first run, verbs only: a missing config opens with the banner
    /// and a Null model instead of crashing, and Load recovers fully.
    #[test]
    fn chrome_first_run_keys_only() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/journey");
        std::fs::create_dir_all(&dir).expect("journey config dir");
        let missing = dir.join("chrome_missing.toml");
        let _ = std::fs::remove_file(&missing);
        let mut harness = require_harness([1440.0, 920.0], missing);
        assert_eq!(harness.state().model, serde_json::Value::Null);
        assert!(!harness.state().error.is_empty());
        dismiss_error_banner(&mut harness);

        let good = journey_config("chrome_first_run").display().to_string();
        let path = chrome_stop(&harness, 9, 0);
        edit_stop(&mut harness, path);
        retype_long_stop(&mut harness, path, &good);
        press_chrome(&mut harness, 9, 1);
        assert!(
            harness.state().model != serde_json::Value::Null,
            "load did not recover: {}",
            harness.state().error
        );
        assert!(harness.state().error.is_empty());
        assert_eq!(
            journey_value(&harness, "gamepad.navi.pointer.enabled"),
            serde_json::json!(true)
        );
    }
}
