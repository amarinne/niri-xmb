use super::*;
use eframe::egui::{Pos2, Vec2};

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h))
}

fn group(key: &str, area: Rect, collapsed: bool) -> GroupMark {
    GroupMark {
        id: Id::new(("studio-nav-group", key)),
        parent: None,
        rect: area,
        title: key.to_string(),
        key: key.to_string(),
        collapsed,
    }
}

/// Two sections on the rail; section 0 has two pages. Page 0 holds two
/// cards side by side (A left, B right) and a card C under A. A holds two
/// fields stacked, B one, C none (collapsed).
fn frame(engine: &mut FocusEngine, page: usize) {
    engine.begin();
    engine.register_section(0, rect(0.0, 100.0, 180.0, 30.0), "Controller");
    engine.register_section(1, rect(0.0, 140.0, 180.0, 30.0), "Popup");
    engine.register_page(0, 0, rect(600.0, 20.0, 80.0, 24.0), "Buttons");
    engine.register_page(0, 1, rect(700.0, 20.0, 80.0, 24.0), "Analog");
    engine.set_content_root(page_id(0, page));
    engine.register_chrome(Chrome::Toolbar, rect(200.0, 0.0, 800.0, 16.0));
    engine.register_chrome(Chrome::Actions, rect(0.0, 700.0, 180.0, 80.0));
    let prefix = if page == 0 { "p0" } else { "p1" };
    let a = group(
        &format!("{prefix}-a"),
        rect(200.0, 60.0, 300.0, 200.0),
        false,
    );
    let b = group(
        &format!("{prefix}-b"),
        rect(520.0, 60.0, 300.0, 200.0),
        false,
    );
    let c = group(
        &format!("{prefix}-c"),
        rect(200.0, 280.0, 300.0, 30.0),
        true,
    );
    for mark in [&a, &b, &c] {
        engine.register_group(mark);
    }
    let marks = FrameMarks::default();
    engine.register_fields(
        &[
            (Id::new((prefix, "a1")), rect(300.0, 80.0, 100.0, 20.0)),
            (Id::new((prefix, "a2")), rect(300.0, 120.0, 100.0, 20.0)),
            (Id::new((prefix, "b1")), rect(600.0, 80.0, 100.0, 20.0)),
        ],
        false,
        &marks,
    );
    engine.register_fields(
        &[(Id::new("save"), rect(10.0, 720.0, 160.0, 20.0))],
        true,
        &marks,
    );
    engine.end();
}

fn current_label(engine: &FocusEngine) -> Option<String> {
    engine.current().map(|node| node.label.clone())
}

#[test]
fn fields_join_the_card_that_holds_them() {
    let mut engine = FocusEngine::default();
    frame(&mut engine, 0);
    let a1 = engine.node(Id::new(("p0", "a1"))).expect("a1");
    assert_eq!(a1.parent, Some(Id::new(("studio-nav-group", "p0-a"))));
    let save = engine.node(Id::new("save")).expect("save");
    assert_eq!(save.parent, Some(Chrome::Actions.id()));
}

#[test]
fn confirm_enters_and_close_leaves_one_level() {
    let mut engine = FocusEngine::default();
    frame(&mut engine, 0);
    engine.ensure(section_id(0));
    assert_eq!(current_label(&engine).as_deref(), Some("Controller"));
    assert!(engine.enter());
    assert_eq!(current_label(&engine).as_deref(), Some("Buttons"));
    assert!(engine.enter());
    assert_eq!(current_label(&engine).as_deref(), Some("p0-a"));
    assert!(engine.enter());
    assert_eq!(engine.current_id(), Some(Id::new(("p0", "a1"))));
    assert!(engine.leave());
    assert_eq!(current_label(&engine).as_deref(), Some("p0-a"));
    assert!(engine.leave());
    assert!(engine.leave());
    assert!(!engine.leave(), "close at the rail stays for the main menu");
}

#[test]
fn directions_pick_the_nearest_sibling_without_wrap() {
    let mut engine = FocusEngine::default();
    frame(&mut engine, 0);
    engine.ensure(section_id(0));
    engine.enter();
    engine.enter();
    assert!(engine.move_dir(Dir::Right));
    assert_eq!(current_label(&engine).as_deref(), Some("p0-b"));
    assert!(!engine.move_dir(Dir::Right), "no wrap at the right edge");
    assert!(engine.move_dir(Dir::Left));
    assert!(engine.move_dir(Dir::Down));
    assert_eq!(current_label(&engine).as_deref(), Some("p0-c"));
    // Past the bottom group: the actions bar; back up returns.
    assert!(engine.move_dir(Dir::Down));
    assert_eq!(engine.current_id(), Some(Chrome::Actions.id()));
    assert!(engine.move_dir(Dir::Up));
    assert_eq!(current_label(&engine).as_deref(), Some("p0-c"));
    // Past the top group: the toolbar.
    engine.move_dir(Dir::Up);
    assert!(engine.move_dir(Dir::Up));
    assert_eq!(engine.current_id(), Some(Chrome::Toolbar.id()));
}

#[test]
fn left_at_the_page_edge_selects_the_rail_and_right_returns() {
    let mut engine = FocusEngine::default();
    frame(&mut engine, 0);
    engine.ensure(section_id(0));
    engine.enter();
    engine.enter();
    engine.enter();
    let deep = engine.path().to_vec();
    assert!(engine.move_dir(Dir::Left));
    assert_eq!(engine.path(), &[section_id(0)]);
    assert!(engine.move_dir(Dir::Right));
    assert_eq!(engine.path(), deep.as_slice());
}

#[test]
fn rail_moves_between_sections_without_wrap() {
    let mut engine = FocusEngine::default();
    frame(&mut engine, 0);
    engine.ensure(section_id(0));
    assert!(!engine.move_dir(Dir::Up));
    assert!(engine.move_dir(Dir::Down));
    assert_eq!(current_label(&engine).as_deref(), Some("Popup"));
    assert!(!engine.move_dir(Dir::Down));
}

#[test]
fn children_remember_the_last_visit() {
    let mut engine = FocusEngine::default();
    frame(&mut engine, 0);
    engine.ensure(section_id(0));
    engine.enter();
    engine.enter();
    engine.enter();
    engine.move_dir(Dir::Down);
    assert_eq!(engine.current_id(), Some(Id::new(("p0", "a2"))));
    engine.leave();
    engine.move_dir(Dir::Right);
    engine.move_dir(Dir::Left);
    engine.enter();
    assert_eq!(engine.current_id(), Some(Id::new(("p0", "a2"))));
}

#[test]
fn switching_pages_keeps_the_depth_and_each_pages_path() {
    let mut engine = FocusEngine::default();
    frame(&mut engine, 0);
    engine.ensure(section_id(0));
    engine.enter();
    engine.enter();
    engine.move_dir(Dir::Right);
    assert_eq!(current_label(&engine).as_deref(), Some("p0-b"));
    engine.switch_page(0, 1);
    frame(&mut engine, 1);
    assert_eq!(engine.path().len(), 3, "depth stays at the group level");
    assert_eq!(current_label(&engine).as_deref(), Some("p1-a"));
    engine.switch_page(0, 0);
    frame(&mut engine, 0);
    assert_eq!(current_label(&engine).as_deref(), Some("p0-b"));
}

#[test]
fn vanished_nodes_fall_back_to_the_deepest_ancestor() {
    let mut engine = FocusEngine::default();
    frame(&mut engine, 0);
    engine.ensure(section_id(0));
    engine.enter();
    engine.enter();
    engine.enter();
    assert_eq!(engine.path().len(), 4);
    // The next frame draws another page: its tab is the deepest valid node.
    frame(&mut engine, 1);
    assert_eq!(engine.path(), &[section_id(0), page_id(0, 0)]);
}

#[test]
fn pointer_clicks_sync_after_the_tree_is_known() {
    let mut engine = FocusEngine::default();
    frame(&mut engine, 0);
    engine.sync(Id::new(("p0", "b1")));
    frame(&mut engine, 0);
    assert_eq!(engine.path().len(), 4);
    assert_eq!(engine.current_id(), Some(Id::new(("p0", "b1"))));
    assert!(!engine.position_unchanged() || engine.path().len() == 4);
}

#[test]
fn enter_later_waits_for_children() {
    let mut engine = FocusEngine::default();
    frame(&mut engine, 0);
    engine.ensure(section_id(0));
    engine.enter();
    engine.enter();
    engine.move_dir(Dir::Down);
    assert_eq!(current_label(&engine).as_deref(), Some("p0-c"));
    assert!(!engine.enter(), "a collapsed card has no children yet");
    engine.enter_later(Id::new(("studio-nav-group", "p0-c")));
    engine.begin();
    engine.register_section(0, rect(0.0, 100.0, 180.0, 30.0), "Controller");
    engine.register_page(0, 0, rect(600.0, 20.0, 80.0, 24.0), "Buttons");
    engine.set_content_root(page_id(0, 0));
    engine.register_group(&group("p0-c", rect(200.0, 280.0, 300.0, 100.0), false));
    engine.register_fields(
        &[(Id::new("c1"), rect(300.0, 300.0, 100.0, 20.0))],
        false,
        &FrameMarks::default(),
    );
    engine.end();
    assert_eq!(engine.current_id(), Some(Id::new("c1")));
}

#[test]
fn score_prefers_the_same_row() {
    let from = rect(0.0, 0.0, 10.0, 10.0);
    let same_row_far = rect(100.0, 0.0, 10.0, 10.0);
    let diagonal_near = rect(20.0, 40.0, 10.0, 10.0);
    assert!(
        score(from, same_row_far, Dir::Right).unwrap()
            < score(from, diagonal_near, Dir::Right).unwrap()
    );
    assert!(score(from, rect(-20.0, 0.0, 10.0, 10.0), Dir::Right).is_none());
}
