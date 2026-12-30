//! Runtime UX lint: headless layout checks over every studio page, at the
//! four canonical logical window sizes, against the owner rules in
//! `UX_RULES.md`.
//!
//! - UX-R-003 `ux_tab_strip_and_chrome_stay_put`: the rail, the tab strip,
//!   the chrome bars, and the page viewport keep their rects on every tab.
//! - UX-R-007 `ux_nothing_wider_than_the_page`: no page node reaches past
//!   the page viewport or past its parent card.
//! - UX-R-002 `ux_pointer_click_never_scrolls`: a pointer click on any page
//!   stop leaves the page scroll offset unchanged.
//! - UX-R-001 `ux_warning_keeps_layout`: an invalid field value changes no
//!   rect. `layout.rs` covers daemon warnings and page banners.
//! - UX-R-004 lives in `tree.rs`: every registered field has a
//!   non-pointer activation.
//!
//! A break listed in `KNOWN_VIOLATIONS` is reported but does not fail; a
//! listed break that no longer happens fails, so the list only shrinks.

use super::*;
use crate::focus::{NavNode, NodeKind};
use std::collections::HashMap;

/// Node rects by id, with the node's label.
type Rects = HashMap<egui::Id, (String, egui::Rect)>;

/// Canonical window sizes in logical pixels. The fit zoom turns each into
/// its authored point width; see `layout_scale`.
const SIZES: [[f32; 2]; 4] = crate::layout_scale::CANONICAL_SIZES;

/// One owner-visible exception: `check` on `page` for the node labelled
/// `node` (`"*"`: any node of the page), at window `width`, tracked by
/// `issue`.
struct Known {
    check: &'static str,
    /// Window width the break shows at; `None`: every size.
    width: Option<f32>,
    page: &'static str,
    node: &'static str,
    issue: &'static str,
}

/// Breaks found on main 570b45e (2026-11-05). Remove an entry when its fix
/// lands; the lint fails on an entry that no longer matches.
///
/// ADAPT1 closed the Controller/Bindings overflow and the toolbar overlap at
/// the small sizes; no entries remain.
const KNOWN_VIOLATIONS: &[Known] = &[];

/// Every page: Panel (4 tabs), Bars, Keyboard, Controller (4 tabs), FlyDigi
/// (fixture), and Tartarus (2 tabs, fixture).
fn pages() -> Vec<(Section, Option<usize>)> {
    let mut pages: Vec<(Section, Option<usize>)> = (0..PopupTab::ALL.len())
        .map(|page| (Section::Popup, Some(page)))
        .collect();
    pages.push((Section::Bars, None));
    pages.push((Section::Keyboard, None));
    pages.extend((0..ControllerTab::ALL.len()).map(|page| (Section::Controller, Some(page))));
    pages.push((Section::FlyDigi, None));
    pages.extend(
        (0..crate::peripherals::TartarusTab::ALL.len()).map(|page| (Section::Tartarus, Some(page))),
    );
    pages
}

fn page_name(section: Section, page: Option<usize>) -> String {
    match (section, page) {
        (Section::Controller, Some(page)) => format!("Controller/{:?}", ControllerTab::ALL[page]),
        (Section::Popup, Some(page)) => format!("Popup/{:?}", PopupTab::ALL[page]),
        (Section::Tartarus, Some(page)) => {
            format!("Tartarus/{:?}", crate::peripherals::TartarusTab::ALL[page])
        }
        _ => format!("{section:?}"),
    }
}

fn open_page(harness: &mut Harness<StudioApp>, section: Section, page: Option<usize>) {
    {
        let app = harness.state_mut();
        app.section = section;
        if section == Section::Controller {
            app.model["gamepad"]["enabled"] = serde_json::json!(true);
        }
        match (section, page) {
            (Section::Controller, Some(page)) => app.controller_tab = ControllerTab::ALL[page],
            (Section::Popup, Some(page)) => app.popup_tab = PopupTab::ALL[page],
            (Section::Tartarus, Some(page)) => {
                app.peripherals.tab = crate::peripherals::TartarusTab::ALL[page];
            }
            _ => {}
        }
    }
    harness.step();
    harness.step();
    if harness.state().content_scroll_id.is_some() {
        set_scroll_offset(harness, 0.0);
    }
}

/// A harness at `size` with the FlyDigi and Tartarus fixtures loaded, so every
/// page has content. `name` must sort before `themes` (see `journey_config`).
fn lint_harness(name: &str, size: [f32; 2]) -> Harness<'static, StudioApp> {
    let mut harness = require_harness(size, journey_config(name));
    harness.state_mut().model["gamepad"]["enabled"] = serde_json::json!(true);
    harness.state_mut().flydigi =
        crate::flydigi::Page::fixture(crate::flydigi::fixture::FixtureOptions {
            state: crate::flydigi::fixture::FixtureState::Idle,
            slot: 0,
            focus: Some("all".to_string()),
        });
    harness.state_mut().peripherals.seed_fixture(
        niri_xmb::peripherals::model::factory_defaults_map(),
        std::collections::BTreeMap::new(),
        niri_xmb::peripherals::model::PedalConfig::default(),
        crate::peripherals::MonitorSnapshot {
            tartarus_connected: true,
            pedal_connected: true,
            ..crate::peripherals::MonitorSnapshot::default()
        },
        false,
    );
    harness.step();
    harness
}

fn viewport(harness: &Harness<StudioApp>) -> egui::Rect {
    let id = harness
        .state()
        .content_scroll_id
        .expect("content scroll area");
    harness
        .ctx
        .data(|data| data.get_temp::<egui::Rect>(id.with("viewport")))
        .expect("viewport rect recorded")
}

fn scroll_offset(harness: &Harness<StudioApp>) -> egui::Vec2 {
    let id = harness
        .state()
        .content_scroll_id
        .expect("content scroll area");
    egui::scroll_area::State::load(&harness.ctx, id).map_or(egui::Vec2::ZERO, |state| state.offset)
}

fn set_scroll_offset(harness: &mut Harness<StudioApp>, offset_y: f32) {
    let id = harness
        .state()
        .content_scroll_id
        .expect("content scroll area");
    let mut state = egui::scroll_area::State::load(&harness.ctx, id).unwrap_or_default();
    state.offset.y = offset_y.max(0.0);
    state.store(&harness.ctx, id);
    harness.step();
    harness.step();
}

/// Whether a node is page content: the rail, the tab strip, and the chrome
/// bars are not. Page groups hang from the open tab (or section) node; chrome
/// groups hang from the tree root.
fn is_page_node(nodes: &HashMap<egui::Id, &NavNode>, node: &NavNode) -> bool {
    if matches!(
        node.kind,
        NodeKind::Section(_) | NodeKind::Page(_) | NodeKind::Chrome(_)
    ) {
        return false;
    }
    let mut current = node.parent.and_then(|parent| nodes.get(&parent).copied());
    while let Some(ancestor) = current {
        match ancestor.kind {
            NodeKind::Chrome(_) => return false,
            NodeKind::Page(_) | NodeKind::Section(_) => return true,
            _ => {}
        }
        current = ancestor
            .parent
            .and_then(|parent| nodes.get(&parent).copied());
    }
    false
}

fn node_label(node: &NavNode) -> String {
    if node.label.is_empty() {
        format!("{:?}", node.kind)
    } else {
        node.label.clone()
    }
}

/// Collects breaks, splits them into known and new, and fails on new breaks
/// and on known entries of `check` that never matched.
struct Report {
    check: &'static str,
    widths: Vec<f32>,
    breaks: Vec<(f32, String, String, String)>,
}

impl Report {
    /// A report for `check` over windows of these sizes.
    fn new(check: &'static str, sizes: &[[f32; 2]]) -> Self {
        Self {
            check,
            widths: sizes.iter().map(|size| size[0]).collect(),
            breaks: Vec::new(),
        }
    }

    fn add(&mut self, size: [f32; 2], page: &str, node: &str, detail: String) {
        self.breaks
            .push((size[0], page.to_string(), node.to_string(), detail));
    }

    fn finish(self) {
        let known: Vec<_> = KNOWN_VIOLATIONS
            .iter()
            .filter(|entry| {
                entry.check == self.check
                    && entry.width.is_none_or(|width| self.widths.contains(&width))
            })
            .collect();
        let mut used = vec![false; known.len()];
        let mut fresh = Vec::new();
        for (width, page, node, detail) in &self.breaks {
            match known.iter().position(|entry| {
                entry.page == page
                    && (entry.node == "*" || entry.node == node)
                    && entry.width.is_none_or(|known| known == *width)
            }) {
                Some(index) => {
                    used[index] = true;
                    eprintln!(
                        "known {} break ({}): {page} {node:?} at width {width}: {detail}",
                        self.check, known[index].issue
                    );
                }
                None => fresh.push(format!("{page} {node:?} at width {width}: {detail}")),
            }
        }
        let stale: Vec<_> = known
            .iter()
            .zip(used)
            .filter(|(_, used)| !used)
            .map(|(entry, _)| format!("{} {:?} ({})", entry.page, entry.node, entry.issue))
            .collect();
        assert!(
            fresh.is_empty() && stale.is_empty(),
            "{} found {} new break(s):\n  {}\nstale KNOWN_VIOLATIONS entries (remove them):\n  {}",
            self.check,
            fresh.len(),
            fresh.join("\n  "),
            stale.join("\n  ")
        );
    }
}

/// UX-R-003: "have to move these though since the layout shift. that cause
/// unexpected and inconsistent ui" (owner, 2026-11-02). The rail, the tab
/// strip, the chrome bars, and the page viewport do not move between the
/// tabs of a section.
#[test]
fn ux_tab_strip_and_chrome_stay_put() {
    let mut report = Report::new("tab-strip", &SIZES);
    for size in SIZES {
        let mut harness = lint_harness("lint_ux_tabs", size);
        for (section, tabs) in [
            (Section::Controller, ControllerTab::ALL.len()),
            (Section::Popup, PopupTab::ALL.len()),
            (
                Section::Tartarus,
                crate::peripherals::TartarusTab::ALL.len(),
            ),
        ] {
            let mut first: Option<(String, Rects)> = None;
            for tab in 0..tabs {
                open_page(&mut harness, section, Some(tab));
                let name = page_name(section, Some(tab));
                let nodes: HashMap<_, _> = harness
                    .state()
                    .focus
                    .nodes()
                    .iter()
                    .map(|node| (node.id, node))
                    .collect();
                let mut fixed: Rects = nodes
                    .values()
                    .filter(|node| !is_page_node(&nodes, node))
                    .map(|node| (node.id, (node_label(node), node.rect)))
                    .collect();
                fixed.insert(
                    egui::Id::new("ux-lint-viewport-top"),
                    (
                        "page viewport top".to_string(),
                        egui::Rect::from_min_size(viewport(&harness).min, egui::Vec2::ZERO),
                    ),
                );
                match &first {
                    None => first = Some((name, fixed)),
                    Some((first_name, reference)) => {
                        for (id, (label, rect)) in &fixed {
                            if let Some((_, expected)) = reference.get(id)
                                && (rect.min - expected.min).length() > 0.5
                            {
                                report.add(
                                    size,
                                    &name,
                                    label,
                                    format!("moved from {expected:?} on {first_name} to {rect:?}"),
                                );
                            }
                        }
                    }
                }
            }
        }
    }
    report.finish();
}

/// Frame strokes and ring margins may sit this far outside the rect that
/// holds them.
const SLACK: f32 = 6.0;

/// UX-R-007: the dock keyboard was 1540 px wide in a smaller dock (owner,
/// 2026-11-05: "the keyboard is too wide"), and the Popup card was wider
/// than the viewport. No page node reaches past the page viewport, and no
/// node reaches past the card that holds it.
#[test]
fn ux_nothing_wider_than_the_page() {
    let mut report = Report::new("overflow", &SIZES);
    for size in SIZES {
        let mut harness = lint_harness("lint_ux_overflow", size);
        for (section, page) in pages() {
            open_page(&mut harness, section, page);
            let name = page_name(section, page);
            let page_rect = viewport(&harness);
            let nodes: HashMap<_, _> = harness
                .state()
                .focus
                .nodes()
                .iter()
                .map(|node| (node.id, node))
                .collect();
            for node in nodes.values() {
                if !is_page_node(&nodes, node) || !node.rect.is_positive() {
                    continue;
                }
                let rect = node.rect;
                if rect.left() < page_rect.left() - SLACK
                    || rect.right() > page_rect.right() + SLACK
                {
                    report.add(
                        size,
                        &name,
                        &node_label(node),
                        format!(
                            "spans x {:.0}..{:.0}, page x {:.0}..{:.0}",
                            rect.left(),
                            rect.right(),
                            page_rect.left(),
                            page_rect.right()
                        ),
                    );
                    continue;
                }
                let parent = node.parent.and_then(|parent| nodes.get(&parent));
                if let Some(parent) = parent
                    && is_page_node(&nodes, parent)
                    && parent.rect.is_positive()
                    && (rect.left() < parent.rect.left() - SLACK
                        || rect.right() > parent.rect.right() + SLACK)
                {
                    report.add(
                        size,
                        &name,
                        &node_label(node),
                        format!(
                            "spans x {:.0}..{:.0}, parent {:?} x {:.0}..{:.0}",
                            rect.left(),
                            rect.right(),
                            node_label(parent),
                            parent.rect.left(),
                            parent.rect.right()
                        ),
                    );
                }
            }
        }
    }
    report.finish();
}

/// UX-R-054: the Buttons toolbar keeps the layer chips and the panel toggles
/// in its row at every canonical size. The old 900/1100 px layout painted
/// the toggles over the chips; a pick outside the row or two picks on each
/// other fails here.
#[test]
fn ux_buttons_toolbar_has_no_overlapping_picks() {
    const TOOLBAR_PICKS: [&str; 3] = ["modset:settings", "modset:press-together", "display"];
    let mut report = Report::new("toolbar-overlap", &SIZES);
    let bindings = ControllerTab::ALL
        .iter()
        .position(|tab| *tab == ControllerTab::Bindings)
        .expect("Bindings tab");
    for size in SIZES {
        let mut harness = lint_harness("lint_ux_toolbar", size);
        open_page(&mut harness, Section::Controller, Some(bindings));
        let page = page_name(Section::Controller, Some(bindings));
        let rects = crate::bindings::page_rects(&harness.ctx);
        let Some(toolbar) = rects.toolbar else {
            report.add(size, &page, "toolbar", "the toolbar is not recorded".into());
            continue;
        };
        let picks: Vec<(String, egui::Rect)> = rects
            .picks
            .into_iter()
            .filter(|(key, _)| key.starts_with("layer:") || TOOLBAR_PICKS.contains(&key.as_str()))
            .collect();
        for (index, (name, rect)) in picks.iter().enumerate() {
            if rect.left() < toolbar.left() - SLACK
                || rect.right() > toolbar.right() + SLACK
                || rect.top() < toolbar.top() - SLACK
                || rect.bottom() > toolbar.bottom() + SLACK
            {
                report.add(
                    size,
                    &page,
                    name,
                    format!("{rect:?} is outside the toolbar {toolbar:?}"),
                );
            }
            for (other, other_rect) in picks.iter().skip(index + 1) {
                if rect.intersects(*other_rect) {
                    report.add(
                        size,
                        &page,
                        name,
                        format!("{rect:?} overlaps {other} at {other_rect:?}"),
                    );
                }
            }
        }
    }
    report.finish();
}

/// Press and release the primary button at `pos`, then let the frame after
/// it settle.
fn pointer_click(harness: &mut Harness<StudioApp>, pos: egui::Pos2) {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    harness
        .input_mut()
        .events
        .push(egui::Event::PointerMoved(pos));
    harness.input_mut().events.push(button(true));
    harness.step();
    harness.input_mut().events.push(button(false));
    harness.step();
    harness.step();
}

/// Close whatever the click opened: an editor, a list, a dialog.
fn close_everything(harness: &mut Harness<StudioApp>, section: Section, page: Option<usize>) {
    harness.input_mut().events.push(egui::Event::PointerGone);
    key(harness, egui::Key::Escape);
    if harness.state().field_edit.is_some() || harness.state().osk.is_some() {
        key(harness, egui::Key::Escape);
    }
    if harness.state().section != section
        || (section == Section::Controller
            && (!harness.state().gamepad_enabled()
                || page.is_some_and(|page| {
                    harness.state().controller_tab != ControllerTab::ALL[page]
                })))
        || (section == Section::Popup
            && page.is_some_and(|page| harness.state().popup_tab != PopupTab::ALL[page]))
        || (section == Section::Tartarus
            && page.is_some_and(|page| {
                harness.state().peripherals.tab != crate::peripherals::TartarusTab::ALL[page]
            }))
    {
        open_page(harness, section, page);
    }
}

/// UX-R-002: "right now when i click some item it force scroll down. that
/// cause unexpected behaviour ui should not move like that user should feel
/// in control" (owner, 2026-11-05). A pointer click on any page stop leaves
/// the page scroll offset where it was. Each stop is scrolled into view
/// first, then clicked at its centre. One test per canonical size so they
/// run in parallel.
#[test]
fn ux_pointer_click_never_scrolls_baseline() {
    pointer_clicks_never_scroll(SIZES[0]);
}

#[test]
fn ux_pointer_click_never_scrolls_wide() {
    pointer_clicks_never_scroll(SIZES[1]);
}

#[test]
fn ux_pointer_click_never_scrolls_narrow() {
    pointer_clicks_never_scroll(SIZES[2]);
}

#[test]
fn ux_pointer_click_never_scrolls_minimum() {
    pointer_clicks_never_scroll(SIZES[3]);
}

fn pointer_clicks_never_scroll(size: [f32; 2]) {
    let mut report = Report::new("click-scroll", &[size]);
    let mut clicked = 0;
    {
        let mut harness = lint_harness("lint_ux_click", size);
        for (section, page) in pages() {
            open_page(&mut harness, section, page);
            let name = page_name(section, page);
            let stops = harness.state().content_focus.len();
            for index in 0..stops {
                let Some(&(id, _)) = harness.state().content_focus.get(index) else {
                    break;
                };
                let find = |harness: &Harness<StudioApp>| {
                    harness
                        .state()
                        .content_focus
                        .iter()
                        .find(|(stop, _)| *stop == id)
                        .map(|(_, rect)| *rect)
                };
                let Some(mut rect) = find(&harness) else {
                    continue;
                };
                let page_rect = viewport(&harness);
                // Chrome stops sit outside the page viewport.
                if rect.center().x < page_rect.left() || rect.center().x > page_rect.right() {
                    continue;
                }
                if !page_rect.shrink(4.0).contains(rect.center()) {
                    let offset = scroll_offset(&harness).y + rect.top() - page_rect.top() - 40.0;
                    set_scroll_offset(&mut harness, offset);
                    match find(&harness) {
                        Some(moved) if page_rect.shrink(4.0).contains(moved.center()) => {
                            rect = moved
                        }
                        _ => continue,
                    }
                }
                let label = harness
                    .state()
                    .focus
                    .node(id)
                    .map_or_else(|| format!("stop {index}"), node_label);
                let before = scroll_offset(&harness);
                let page_before = {
                    let app = harness.state();
                    (
                        app.section,
                        app.current_page(),
                        app.controller_tab,
                        app.popup_tab,
                    )
                };
                pointer_click(&mut harness, rect.center());
                let after = scroll_offset(&harness);
                clicked += 1;
                // A link that opens another page (or hides tabs by disabling
                // gamepad) starts that view at its own offset; the lint covers
                // clicks that stay on the same page.
                let page_after = {
                    let app = harness.state();
                    (
                        app.section,
                        app.current_page(),
                        app.controller_tab,
                        app.popup_tab,
                    )
                };
                if page_before == page_after && (after - before).length() > 0.5 {
                    report.add(
                        size,
                        &name,
                        &label,
                        format!("a click moved the page from {before:?} to {after:?}"),
                    );
                }
                close_everything(&mut harness, section, page);
            }
        }
    }
    assert!(clicked > 200, "the lint clicked {clicked} stops");
    report.finish();
}

/// UX-R-002: each Urgent indicator mode keeps the card height, so a click on
/// a mode choice leaves the page scroll offset where it was. The generic
/// click pass above covers every stop; this names the short-page case.
#[test]
fn urgent_indicator_click_keeps_scroll_offset() {
    for size in SIZES {
        let mut harness = lint_harness("lint_ux_urgent", size);
        let tab = PopupTab::ALL
            .iter()
            .position(|tab| *tab == PopupTab::Theme)
            .expect("Theme tab");
        open_page(&mut harness, Section::Popup, Some(tab));
        let field = analog::field(&harness, "Indicator");
        let index = harness
            .state()
            .content_focus
            .iter()
            .position(|(id, _)| *id == field)
            .expect("the urgent indicator row has a stop");
        let page_rect = viewport(&harness);
        let top = harness.state().content_focus[index].1.top();
        let offset = scroll_offset(&harness).y + top - page_rect.top() - 40.0;
        set_scroll_offset(&mut harness, offset);
        let before = scroll_offset(&harness);
        assert!(
            before.y > 0.0,
            "{}: the page scrolled to the urgent row",
            size[0]
        );
        for choice in 0..4 {
            let rect = harness
                .state()
                .content_focus
                .get(index + choice)
                .expect("the four mode choices follow the row")
                .1;
            assert!(
                page_rect.shrink(4.0).contains(rect.center()),
                "{}: choice {choice} is visible before its click",
                size[0]
            );
            pointer_click(&mut harness, rect.center());
            let after = scroll_offset(&harness);
            assert!(
                (after - before).length() <= 0.5,
                "{}: choice {choice} moved the page from {before:?} to {after:?}",
                size[0]
            );
        }
    }
}

/// UX-R-001: "any warning texts should be a hover card. it should never
/// appear inline and morph ui" (owner, 2026-11-05). An invalid value on a
/// field changes no rect on the page or the chrome.
#[test]
fn ux_warning_keeps_layout() {
    let mut report = Report::new("warning-layout", &SIZES);
    for size in SIZES {
        let mut harness = lint_harness("lint_ux_warning", size);
        let tab = PopupTab::ALL
            .iter()
            .position(|tab| *tab == PopupTab::BehaviorPeekAnimation)
            .expect("Behavior tab");
        open_page(&mut harness, Section::Popup, Some(tab));
        let rects = |harness: &Harness<StudioApp>| -> Rects {
            harness
                .state()
                .focus
                .nodes()
                .iter()
                .map(|node| (node.id, (node_label(node), node.rect)))
                .collect()
        };
        let valid = rects(&harness);
        let viewport_valid = viewport(&harness);
        {
            let app = harness.state_mut();
            crate::model::set_json_path(
                &mut app.model,
                "animation.open_scale",
                serde_json::json!(5.0),
            );
            app.model_revision += 1;
        }
        harness.step();
        harness.step();
        harness.step();
        assert!(
            harness
                .state()
                .field_errors
                .iter()
                .any(|error| error.path == "animation.open_scale"),
            "the invalid value reports a field error"
        );
        let name = page_name(Section::Popup, Some(tab));
        if viewport(&harness) != viewport_valid {
            report.add(
                size,
                &name,
                "page viewport",
                format!("moved from {viewport_valid:?} to {:?}", viewport(&harness)),
            );
        }
        for (id, (label, rect)) in rects(&harness) {
            if let Some((_, expected)) = valid.get(&id)
                && (rect.min - expected.min).length() > 0.5
            {
                report.add(
                    size,
                    &name,
                    &label,
                    format!("moved from {expected:?} to {rect:?}"),
                );
            }
        }
    }
    report.finish();
}
