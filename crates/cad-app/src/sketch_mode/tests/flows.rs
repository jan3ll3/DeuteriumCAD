//! Whole interaction flows driven through synthetic egui input on a
//! headless application: no window, no GPU.

use super::harness::*;
use crate::sketch_boxes::text_id;
use crate::sketch_mode::{self, SketchTool};
use crate::sketch_snap::SnapKind;
use crate::sketch_tools::{
    ArcMode, CircleMode, FieldId, LineMode, PolygonMode, RectangleMode, SlotMode, SplineMode,
};
use cad_math::Vec2;
use cad_sketch::{ConstraintKind, Entity, EntityId, SolveStatus};
use egui::{Event, Key, Modifiers, vec2};
use serde_json::json;

#[test]
fn shortcuts_pick_tools_and_e_starts_the_extrude() {
    let mut h = Harness::new();
    h.key(Key::L);
    assert_eq!(h.app.sketch.tool, SketchTool::Line(LineMode::TwoPoint));
    h.key(Key::R);
    assert!(matches!(h.app.sketch.tool, SketchTool::Rectangle(_)));
    h.key(Key::C);
    assert!(matches!(h.app.sketch.tool, SketchTool::Circle(_)));
    // A is Appearance, not the arc (KEY-02): the tool stays.
    h.key(Key::A);
    assert!(matches!(h.app.sketch.tool, SketchTool::Circle(_)));
    // P is Project (the Point tool has no key).
    h.key(Key::P);
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Project(sketch_mode::ProjectMode::Project)
    );
    assert_eq!(SketchTool::Point.shortcut(), "");
    assert_eq!(crate::dialogs::shortcut_for("sketch.point"), "");
    assert_eq!(crate::dialogs::shortcut_for("sketch.arc"), "");
    assert_eq!(crate::dialogs::shortcut_for("sketch.spline"), "");
    h.key(Key::D);
    assert_eq!(h.app.sketch.tool, SketchTool::Dimension);
    h.key(Key::T);
    assert_eq!(h.app.sketch.tool, SketchTool::Trim);
    h.key(Key::O);
    assert_eq!(h.app.sketch.tool, SketchTool::Offset);
    h.key(Key::M);
    assert_eq!(h.app.sketch.tool, SketchTool::Move);
    // The last mode used in a family comes back.
    h.tool(SketchTool::Circle(CircleMode::ThreePoint));
    h.key(Key::L);
    h.key(Key::C);
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Circle(CircleMode::ThreePoint)
    );
    // E extrudes the sketch from sketch mode.
    h.app
        .run(
            "sketch.rectangle",
            json!({"corner1": [0.0, 0.0], "corner2": [20.0, 10.0]}),
        )
        .unwrap();
    assert!(h.app.session.active_sketch.is_some());
    h.key(Key::E);
    assert!(h.app.session.active_sketch.is_none(), "left sketch mode");
    assert!(
        h.app.dialog.is_some(),
        "the extrude dialog opened: {:?}",
        h.app.status
    );
    assert_eq!(h.app.session.document.features().len(), 2);
}

#[test]
fn the_shortcut_letters_of_the_tools_match_the_keys_and_the_palette() {
    let mut h = Harness::new();
    let keys = [
        (Key::L, "L"),
        (Key::R, "R"),
        (Key::C, "C"),
        (Key::P, "P"),
        (Key::D, "D"),
        (Key::T, "T"),
        (Key::O, "O"),
        (Key::M, "M"),
    ];
    for (key, letter) in keys {
        h.tool(SketchTool::Select);
        h.key(key);
        let tool = h.app.sketch.tool;
        assert_ne!(tool, SketchTool::Select, "{letter} starts a tool");
        // The tool, the palette and the menu show the letter that was pressed.
        assert_eq!(tool.shortcut(), letter, "{tool:?}");
        let (cmd, _) = tool.command().unwrap_or(("sketch.set_dimension", None));
        assert_eq!(crate::dialogs::shortcut_for(cmd), letter, "{cmd}");
    }
    // Other tools have none, and the other commands keep theirs.
    assert_eq!(SketchTool::Fillet.shortcut(), "");
    assert_eq!(crate::dialogs::shortcut_for("sketch.fillet"), "");
    assert_eq!(crate::dialogs::shortcut_for("sketch.trim"), "T");
    assert_eq!(crate::dialogs::shortcut_for("sketch.construction"), "X");
    assert_eq!(crate::dialogs::shortcut_for("document.undo"), "Ctrl+Z");
    assert_eq!(crate::dialogs::shortcut_for("model.box"), "");
}

#[test]
fn clicking_draws_a_chain_whose_ends_are_coincident() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    assert_eq!(h.app.sketch.points.len(), 1);
    h.click(v(60.0, 10.0));
    h.click(v(60.0, 40.0));
    let lines = h.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(close(lines[0].1, v(20.0, 10.0)) && close(lines[0].2, v(60.0, 10.0)));
    assert!(close(lines[1].1, v(60.0, 10.0)) && close(lines[1].2, v(60.0, 40.0)));
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Horizontal(lines[0].0)));
    assert!(kinds.contains(&ConstraintKind::Vertical(lines[1].0)));
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Coincident(..)))
    );
    // The chain continues from the last end.
    assert!(h.app.sketch.chain_point.is_some());
    assert_eq!(h.app.sketch.points.len(), 1);
    // Enter ends the tool, keeping the segments.
    h.key(Key::Enter);
    assert!(h.app.sketch.points.is_empty() && h.app.sketch.chain_point.is_none());
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert_eq!(h.lines().len(), 2);
    // One undo step per line (the whole commit).
    h.key(Key::L);
    let depth = h.undo_depth();
    h.click(v(80.0, 10.0));
    h.click(v(80.0, 30.0));
    assert_eq!(h.undo_depth(), depth + 1);
    assert!(h.app.session.document.undo());
    h.app.session.regenerate();
    assert_eq!(h.lines().len(), 2);
}

#[test]
fn double_click_ends_a_chain() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.click(v(60.0, 10.0));
    assert!(h.app.sketch.chain_point.is_some());
    // The click that closes a double-click ends the chain without a new line.
    let p = h.pos(v(60.0, 30.0));
    h.frame(vec![Event::PointerMoved(p)]);
    h.button(p, true);
    h.button(p, false);
    h.button(p, true);
    h.button(p, false);
    assert!(h.app.sketch.points.is_empty() && h.app.sketch.chain_point.is_none());
    assert_eq!(h.lines().len(), 2);
}

#[test]
fn a_new_line_starting_on_an_end_point_is_coincident_with_it() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.click(v(60.0, 10.0));
    // Enter ends the tool; L starts it again.
    h.key(Key::Enter);
    h.key(Key::L);
    h.click(v(60.0, 10.0));
    assert_eq!(
        h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
        Some(SnapKind::EndPoint)
    );
    h.click(v(60.0, 40.0));
    let lines = h.lines();
    assert_eq!(lines.len(), 2);
    let end1 = h.sk().endpoints(lines[0].0).unwrap().1;
    let start2 = h.sk().endpoints(lines[1].0).unwrap().0;
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Coincident(start2, end1)),
        "{:?}",
        h.kinds()
    );
}

#[test]
fn typing_a_length_and_angle_locks_them_into_dimensions() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.move_to(v(80.0, 40.0));
    // The value boxes follow the cursor.
    let ids: Vec<FieldId> = h.app.sketch.boxes.fields.iter().map(|f| f.id).collect();
    assert_eq!(ids, vec![FieldId::Length, FieldId::Angle]);
    assert!(h.app.sketch.boxes.visible);
    let live = h.app.sketch.boxes.fields[0].live;
    assert!((live - (60.0f64.powi(2) + 30.0f64.powi(2)).sqrt()).abs() < 0.5);
    // Typing a number with no box focused starts the length box.
    h.type_digits("25");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(25.0));
    assert_eq!(h.app.sketch.boxes.fields[0].text, "25");
    assert_eq!(h.focused(), Some(text_id(FieldId::Length)));
    // The preview follows the locked length along the cursor direction.
    let d = &h.app.sketch.draft;
    let Some(crate::sketch_tools::Spec::Line { a, b }) = &d.spec else {
        panic!("no line draft: {:?}", d.spec)
    };
    assert!(((b.distance(*a)) - 25.0).abs() < 1e-6, "{a:?} {b:?}");
    // Tab goes to the angle box; type 30 degrees.
    h.key(Key::Tab);
    assert_eq!(h.focused(), Some(text_id(FieldId::Angle)));
    h.type_digits("30");
    assert_eq!(h.app.sketch.boxes.fields[1].lock, Some(30.0));
    // A click commits the line with both values as dimensions.
    h.click(v(80.0, 40.0));
    let lines = h.lines();
    assert_eq!(lines.len(), 2, "line and the angle reference: {lines:?}");
    let (id, s, e) = lines
        .iter()
        .copied()
        .find(|(id, ..)| !h.sk().is_construction(*id))
        .unwrap();
    assert!(close(s, v(20.0, 10.0)));
    assert!(((e - s).length() - 25.0).abs() < 1e-6);
    assert!(((e - s).to_angle().to_degrees() - 30.0).abs() < 1e-5);
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Length(id, 25.0)));
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Angle(_, l, a) if *l == id && (*a - 30f64.to_radians()).abs() < 1e-9))
    );
    // The boxes were reset for the next segment.
    assert!(h.app.sketch.boxes.locks().is_empty());
    assert_eq!(h.app.sketch.points.len(), 1);
}

#[test]
fn enter_in_a_box_commits_and_a_parameter_name_works_as_a_value() {
    let mut h = Harness::new();
    h.app
        .run(
            "parameter.set",
            json!({"name": "width", "expression": "20 mm"}),
        )
        .unwrap();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.move_to(v(80.0, 10.0));
    // Tab focuses the length box; names start with a letter, so they are
    // typed once the box has the focus.
    h.key(Key::Tab);
    assert_eq!(h.focused(), Some(text_id(FieldId::Length)));
    h.text("width/2");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(10.0));
    h.key(Key::Enter);
    // Enter committed the segment and started the next one.
    let lines = h.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(((lines[0].2 - lines[0].1).length() - 10.0).abs() < 1e-6);
    let sf = h.app.session.document.sketch(h.sketch).unwrap();
    assert_eq!(sf.dimension_expressions.len(), 1);
    assert_eq!(sf.dimension_expressions[0].1, "width/2");
    assert_eq!(h.app.sketch.points.len(), 1, "chain continues");
    // The dimension follows the parameter.
    h.app
        .run(
            "parameter.set",
            json!({"name": "width", "expression": "50 mm"}),
        )
        .unwrap();
    let l = h.lines()[0];
    assert!(((l.2 - l.1).length() - 25.0).abs() < 1e-6);
}

#[test]
fn tab_cycles_the_boxes_and_shift_tab_goes_back() {
    let mut h = Harness::new();
    h.tool(SketchTool::Rectangle(RectangleMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.move_to(v(60.0, 40.0));
    assert!(h.app.sketch.boxes.visible);
    h.key(Key::Tab);
    assert_eq!(h.focused(), Some(text_id(FieldId::Width)));
    h.key(Key::Tab);
    assert_eq!(h.focused(), Some(text_id(FieldId::Height)));
    h.key(Key::Tab);
    assert_eq!(h.focused(), Some(text_id(FieldId::Width)), "wraps around");
    let shift_tab = |pressed| Event::Key {
        key: Key::Tab,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::SHIFT,
    };
    h.frame(vec![shift_tab(true), shift_tab(false)]);
    assert_eq!(h.focused(), Some(text_id(FieldId::Height)));
    // Tab never reaches egui's own focus traversal: only the boxes have focus.
    assert!(h.app.sketch.boxes.owns(h.focused().unwrap()));
}

#[test]
fn escape_drops_the_shape_in_progress_and_ends_the_tool() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    assert_eq!(h.app.sketch.points.len(), 1);
    h.key(Key::Escape);
    assert!(h.app.sketch.points.is_empty());
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Select,
        "one Esc ends a drawing tool"
    );
    // With nothing in progress it ends the tool as well.
    h.tool(SketchTool::Rectangle(RectangleMode::TwoPoint));
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    // Esc also works while a value box has the focus.
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.move_to(v(60.0, 10.0));
    h.key(Key::Tab);
    assert!(h.focused().is_some());
    h.key(Key::Escape);
    assert!(h.app.sketch.points.is_empty());
    assert!(h.app.sketch.boxes.fields.is_empty());
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert!(h.no_user_entities());
}

#[test]
fn center_rectangle_with_typed_width_and_height() {
    let mut h = Harness::new();
    h.tool(SketchTool::Rectangle(RectangleMode::Center));
    h.click(v(60.0, 40.0));
    h.move_to(v(80.0, 60.0));
    h.type_digits("20");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(20.0));
    h.key(Key::Tab);
    assert_eq!(h.focused(), Some(text_id(FieldId::Height)));
    h.type_digits("10");
    assert_eq!(h.app.sketch.boxes.fields[1].lock, Some(10.0));
    h.key(Key::Enter);
    let lines = h.lines();
    assert_eq!(lines.len(), 6, "four edges and two diagonals: {lines:?}");
    let xs: Vec<f64> = lines.iter().flat_map(|l| [l.1.x, l.2.x]).collect();
    let ys: Vec<f64> = lines.iter().flat_map(|l| [l.1.y, l.2.y]).collect();
    let min = |v: &[f64]| v.iter().cloned().fold(f64::MAX, f64::min);
    let max = |v: &[f64]| v.iter().cloned().fold(f64::MIN, f64::max);
    assert!((min(&xs) - 50.0).abs() < 1e-6 && (max(&xs) - 70.0).abs() < 1e-6);
    assert!((min(&ys) - 35.0).abs() < 1e-6 && (max(&ys) - 45.0).abs() < 1e-6);
    let kinds = h.kinds();
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Length(_, d) if (*d - 20.0).abs() < 1e-9))
    );
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Length(_, d) if (*d - 10.0).abs() < 1e-9))
    );
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Midpoint(..)))
    );
    // Back to a fresh rectangle.
    assert!(h.app.sketch.points.is_empty());
    assert_eq!(
        h.app
            .session
            .document
            .solved_sketch(h.sketch)
            .unwrap()
            .profiles
            .len(),
        1
    );
}

#[test]
fn circle_arc_polygon_and_slot_modes_create_geometry() {
    let mut h = Harness::new();
    h.tool(SketchTool::Circle(CircleMode::ThreePoint));
    h.click(v(40.0, 40.0));
    h.click(v(80.0, 40.0));
    h.click(v(60.0, 60.0));
    let circles: Vec<_> = h
        .sk()
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Circle { .. }))
        .collect();
    assert_eq!(circles.len(), 1);
    assert!(matches!(circles[0].1, Entity::Circle { radius, .. } if (*radius - 20.0).abs() < 1e-6));
    h.tool(SketchTool::Arc(ArcMode::CenterPoint));
    h.click(v(120.0, 40.0));
    h.click(v(140.0, 40.0));
    h.click(v(120.0, 60.0));
    let arc = h
        .sk()
        .entities
        .iter()
        .find(|(_, e)| matches!(e, Entity::Arc { .. }))
        .map(|(id, _)| *id)
        .expect("arc");
    let g = h.sk().curve(arc).unwrap();
    assert!((g.interval.length() - std::f64::consts::FRAC_PI_2).abs() < 1e-6);
    h.tool(SketchTool::Polygon(PolygonMode::Edge));
    h.click(v(20.0, 80.0));
    h.click(v(40.0, 80.0));
    // The third click picks the side of the edge.
    h.click(v(30.0, 90.0));
    let before = h.lines().len();
    assert_eq!(before, 6, "a hexagon was added: {before}");
    h.tool(SketchTool::Slot(SlotMode::Overall));
    h.click(v(20.0, 100.0));
    h.click(v(80.0, 100.0));
    h.click(v(50.0, 110.0));
    let arcs = h
        .sk()
        .entities
        .values()
        .filter(|e| matches!(e, Entity::Arc { .. }))
        .count();
    assert_eq!(arcs, 3, "the arc and the two slot caps");
    assert!(
        h.app
            .session
            .document
            .solved_sketch(h.sketch)
            .unwrap()
            .profiles
            .len()
            >= 3
    );
}

#[test]
fn constraint_glyphs_select_and_delete() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.click(v(60.0, 10.0));
    h.key(Key::Enter);
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    assert_eq!(h.app.sketch.glyphs.len(), 1, "the horizontal glyph");
    let cid = h.app.sketch.glyphs[0].constraint;
    let center = h.app.sketch.glyphs[0].rect.center();
    // Hovering shows it; clicking selects the constraint, not an entity.
    h.frame(vec![Event::PointerMoved(center)]);
    h.frame(vec![Event::PointerMoved(center)]);
    assert_eq!(h.app.sketch.hover_glyph, Some(cid));
    h.button(center, true);
    h.button(center, false);
    assert_eq!(h.app.session.selection.sketch_constraints, vec![cid]);
    assert!(h.app.session.selection.sketch_entities.is_empty());
    h.key(Key::Delete);
    assert!(
        !h.sk().constraints.contains_key(&cid),
        "the constraint is gone"
    );
    assert!(h.app.session.selection.sketch_constraints.is_empty());
    // The line is still there.
    assert_eq!(h.lines().len(), 1);
}

#[test]
fn the_dimension_box_selects_its_text_when_it_opens() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.app
        .run(
            "sketch.line",
            json!({"start": [20.0, 20.0], "end": [79.98484, 20.0]}),
        )
        .unwrap();
    h.tool(SketchTool::Dimension);
    // Pick the line, then place the dimension above it: the box opens.
    h.click(v(50.0, 20.0));
    assert!(h.app.sketch.dim_edit.is_none(), "placed first");
    h.click(v(50.0, 35.0));
    let de = h.app.sketch.dim_edit.clone().expect("dimension box open");
    // Opening an editor must preserve the geometry, independently of label precision.
    assert!((de.text.parse::<f64>().unwrap() - 59.98484).abs() < 1e-10);
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.focused(), Some(egui::Id::new("dim_edit_text")));
    // Typing "40" replaces the selected old value.
    h.frame(vec![Event::Text("4".into())]);
    h.frame(vec![Event::Text("0".into())]);
    assert_eq!(
        h.app.sketch.dim_edit.as_ref().map(|d| d.text.as_str()),
        Some("40")
    );
    h.frame(vec![Harness::key_event(Key::Enter, true)]);
    h.frame(vec![]);
    assert!(h.app.sketch.dim_edit.is_none());
    let l = h.lines()[0];
    assert!(
        ((l.2 - l.1).length() - 40.0).abs() < 1e-6,
        "length is 40, not 59.98484: {}",
        (l.2 - l.1).length()
    );
    // Esc closes the box without applying. (Dimensioning the line again
    // opens its dimension.)
    h.click(v(40.0, 20.0));
    h.click(v(40.0, 32.0));
    assert!(h.app.sketch.dim_edit.is_some());
    h.frame(vec![]);
    h.key(Key::Escape);
    assert!(h.app.sketch.dim_edit.is_none());
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Dimension,
        "Esc only closed the box"
    );
}

#[test]
fn palette_options_control_the_display() {
    let mut h = Harness::new();
    h.tool(SketchTool::Rectangle(RectangleMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.click(v(80.0, 50.0));
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "length", "entities": [0], "value": 60}),
        )
        .ok();
    h.tool(SketchTool::Select);
    h.frame(vec![]);
    assert!(
        !h.app.sketch.glyphs.is_empty(),
        "H/V glyphs of the rectangle"
    );
    assert!(!h.app.sketch.dim_labels.is_empty(), "the length dimension");
    assert!(
        h.app
            .sketch
            .profile_cache
            .as_ref()
            .is_some_and(|c| !c.tris.is_empty())
    );
    h.app.sketch.options.show_constraints = false;
    h.app.sketch.options.show_dimensions = false;
    h.frame(vec![]);
    assert!(h.app.sketch.glyphs.is_empty());
    assert!(h.app.sketch.dim_labels.is_empty());
    h.app.sketch.options.show_constraints = true;
    h.app.sketch.options.show_dimensions = true;
    h.frame(vec![]);
    assert!(!h.app.sketch.glyphs.is_empty() && !h.app.sketch.dim_labels.is_empty());
    // The Dimension tool shows dimensions even when they are hidden.
    h.app.sketch.options.show_dimensions = false;
    h.tool(SketchTool::Dimension);
    assert!(!h.app.sketch.dim_labels.is_empty());
}

#[test]
fn the_cursor_snaps_to_the_grid_and_to_horizontal() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    // Grid.
    h.move_to(v(23.0, 17.0));
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!(c.kind, Some(SnapKind::Grid));
    assert!(close(c.pos, v(20.0, 20.0)), "{:?}", c.pos);
    h.app.sketch.options.snap_to_grid = false;
    h.move_to(v(23.0, 17.0));
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!(c.kind, None);
    assert!(close(c.pos, v(23.0, 17.0)));
    // Horizontal inference from the start of the line.
    h.click(v(20.0, 10.0));
    h.move_to(v(80.0, 10.9));
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!(c.hv, Some(crate::sketch_snap::Axis::Horizontal));
    let start_y = h.app.sketch.points[0].y;
    assert!((c.pos.y - start_y).abs() < 1e-12);
    assert!((h.app.sketch.draft.end.y - start_y).abs() < 1e-12);
    // The status line names what is under the cursor (Esc ended the tool,
    // L starts a fresh line).
    h.key(Key::Escape);
    h.key(Key::L);
    h.app
        .run(
            "sketch.line",
            json!({"start": [-40.0, 30.0], "end": [-80.0, 30.0]}),
        )
        .unwrap();
    h.move_to(v(-80.0, 30.0));
    h.frame(vec![]);
    assert!(h.app.status.contains("End point"), "{}", h.app.status);
    h.move_to(v(-60.0, 30.0));
    h.frame(vec![]);
    assert!(h.app.status.contains("Midpoint"), "{}", h.app.status);
}

#[test]
fn dragging_a_point_onto_another_makes_them_coincident_in_one_step() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.app
        .run(
            "sketch.line",
            json!({"start": [20.0, 20.0], "end": [60.0, 20.0]}),
        )
        .unwrap();
    h.app
        .run(
            "sketch.line",
            json!({"start": [100.0, 60.0], "end": [140.0, 90.0]}),
        )
        .unwrap();
    h.tool(SketchTool::Select);
    let lines = h.lines();
    let moving = h.sk().endpoints(lines[1].0).unwrap().0;
    let target = h.sk().endpoints(lines[0].0).unwrap().1;
    let depth = h.undo_depth();
    h.drag(v(100.0, 60.0), v(60.5, 20.4));
    let kinds = h.kinds();
    assert!(
        kinds.contains(&ConstraintKind::Coincident(moving, target)),
        "{kinds:?}"
    );
    assert!(
        h.sk()
            .point(moving)
            .unwrap()
            .distance(h.sk().point(target).unwrap())
            < 1e-6
    );
    assert_eq!(
        h.undo_depth(),
        depth + 1,
        "drag and constraint are one step"
    );
    assert!(h.app.session.document.undo());
    h.app.session.regenerate();
    assert!(h.kinds().is_empty());
    // Dragging a point that is free of constraints just moves it.
    let before = h.undo_depth();
    h.drag(v(100.0, 60.0), v(110.0, 70.0));
    assert_eq!(h.undo_depth(), before + 1);
}

#[test]
fn a_drop_that_would_over_constrain_is_refused_and_cannot_be_redone() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.app
        .run(
            "sketch.line",
            json!({"start": [20.0, 20.0], "end": [60.0, 20.0]}),
        )
        .unwrap();
    h.app
        .run(
            "sketch.line",
            json!({"start": [100.0, 60.0], "end": [140.0, 90.0]}),
        )
        .unwrap();
    let lines = h.lines();
    let (_, target) = h.sk().endpoints(lines[0].0).unwrap();
    let (moving, pinned) = h.sk().endpoints(lines[1].0).unwrap();
    // The first line is pinned, and the second keeps its length from a
    // pinned end: its other end can never reach the first line's end.
    for e in [lines[0].0, pinned] {
        h.app
            .run(
                "sketch.constrain",
                json!({"kind": "fix", "entities": [e.0]}),
            )
            .unwrap();
    }
    h.app
        .run(
            "sketch.constrain",
            json!({"kind": "length", "entities": [lines[1].0.0], "value": 50}),
        )
        .unwrap();
    h.tool(SketchTool::Select);
    let status = |h: &Harness| {
        h.app
            .session
            .document
            .solved_sketch(h.sketch)
            .unwrap()
            .solve
            .status
    };
    assert_eq!(status(&h), SolveStatus::Ok);
    let before = h.kinds();
    let depth = h.undo_depth();
    h.drag(v(100.0, 60.0), v(60.5, 20.4));
    // The move is kept, the coincidence the drop implied is not.
    let p = h.sk().point(moving).unwrap();
    assert!(!close(p, v(100.0, 60.0)), "the point did not move");
    assert!((p.distance(h.sk().point(pinned).unwrap()) - 50.0).abs() < 1e-6);
    assert!(!close(p, h.sk().point(target).unwrap()));
    assert_eq!(h.kinds(), before, "the refused coincident was kept");
    assert_eq!(status(&h), SolveStatus::Ok);
    // The drag is one undo step, and the refused constraint was forgotten
    // rather than undone: Ctrl+Y has nothing to bring back.
    assert_eq!(h.undo_depth(), depth + 1);
    assert!(!h.app.session.document.can_redo());
    assert!(h.app.run("document.redo", json!({})).is_err());
    assert_eq!(h.kinds(), before, "redo brought the constraint back");
    assert_eq!(status(&h), SolveStatus::Ok);
}

#[test]
fn x_toggles_construction_for_new_geometry_when_nothing_is_selected() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.key(Key::X);
    assert!(h.app.sketch.construction);
    h.click(v(20.0, 10.0));
    h.click(v(60.0, 10.0));
    let l = h.lines();
    assert_eq!(l.len(), 1);
    assert!(h.sk().is_construction(l[0].0));
    assert!(h.app.status.contains("construction"));
    h.key(Key::Enter);
    h.key(Key::X);
    assert!(!h.app.sketch.construction);
    // With a selection X toggles that selection instead.
    h.tool(SketchTool::Select);
    h.click(v(40.0, 10.0));
    assert_eq!(h.app.session.selection.sketch_entities.len(), 1);
    h.key(Key::X);
    assert!(!h.sk().is_construction(l[0].0));
    assert!(!h.app.sketch.construction);
}

#[test]
fn undo_while_a_chain_is_open_drops_the_stale_references() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.click(v(60.0, 30.0));
    assert!(h.app.sketch.chain_point.is_some());
    h.app.run("document.undo", json!({})).unwrap();
    h.frame(vec![]);
    assert!(h.app.sketch.chain_point.is_none(), "the end point is gone");
    // The only segment went with its first click: no ghost start is left.
    assert!(h.app.sketch.points.is_empty() && h.app.sketch.snapped.is_empty());
    assert!(h.lines().is_empty());
    // Drawing on starts a fresh chain at the next click.
    h.click(v(80.0, 10.0));
    h.click(v(100.0, 10.0));
    let lines = h.lines();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(close(lines[0].1, v(80.0, 10.0)) && close(lines[0].2, v(100.0, 10.0)));
}

#[test]
fn digits_typed_while_drawing_do_not_trigger_shortcuts() {
    let mut h = Harness::new();
    let display = h.app.display;
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.move_to(v(60.0, 10.0));
    h.type_digits("123");
    assert_eq!(h.app.display, display, "1, 2 and 3 only typed into the box");
    assert_eq!(
        h.app.sketch.select_mode,
        sketch_mode::SelectMode::Window,
        "and did not change the selection mode"
    );
    assert_eq!(h.app.sketch.boxes.fields[0].text, "123");
    // Without value boxes they switch the selection mode (the keys for
    // Window, Freeform and Paint selection), never the display mode.
    h.key(Key::Escape);
    h.key(Key::Num3);
    assert_eq!(h.app.sketch.select_mode, sketch_mode::SelectMode::Paint);
    assert_eq!(h.app.display, display);
}

#[test]
fn polygon_side_count_box_sets_the_tool_setting() {
    let mut h = Harness::new();
    h.tool(SketchTool::Polygon(PolygonMode::Inscribed));
    h.click(v(60.0, 40.0));
    h.move_to(v(80.0, 40.0));
    let ids: Vec<FieldId> = h.app.sketch.boxes.fields.iter().map(|f| f.id).collect();
    assert_eq!(ids, vec![FieldId::Radius, FieldId::Sides]);
    h.key(Key::Tab);
    h.key(Key::Tab);
    assert_eq!(h.focused(), Some(text_id(FieldId::Sides)));
    h.type_digits("8");
    assert_eq!(h.app.sketch.polygon_sides, 8);
    // Sides do not become a lock.
    assert!(h.app.sketch.boxes.locks().is_empty());
    h.click(v(80.0, 40.0));
    assert_eq!(h.lines().len(), 8);
}

#[test]
fn profiles_are_filled_only_when_requested() {
    let mut h = Harness::new();
    h.app
        .run(
            "sketch.rectangle",
            json!({"corner1": [20.0, 10.0], "corner2": [80.0, 50.0]}),
        )
        .unwrap();
    h.app.sketch.options.show_profile = true;
    h.frame(vec![]);
    let tris = h.app.sketch.profile_cache.as_ref().map(|c| c.tris.len());
    assert_eq!(tris, Some(2));
}

#[test]
fn the_snap_radius_is_eight_points_on_any_scale() {
    for ppp in [1.0f32, 2.0] {
        let mut h = Harness::with_ppp(ppp);
        h.app.sketch.options.snap_to_grid = false;
        h.app
            .run("sketch.point", json!({"at": [40.5, 33.3]}))
            .unwrap();
        h.tool(SketchTool::Line(LineMode::TwoPoint));
        let p = h.pos(v(40.5, 33.3));
        h.frame(vec![Event::PointerMoved(p + vec2(6.0, 0.0))]);
        assert_eq!(
            h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
            Some(SnapKind::Point),
            "6 points away at {ppp} px/pt"
        );
        h.frame(vec![Event::PointerMoved(p + vec2(10.0, 0.0))]);
        assert_ne!(
            h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
            Some(SnapKind::Point),
            "10 points away at {ppp} px/pt"
        );
    }
}

#[test]
fn ctrl_z_and_ctrl_y_work_while_a_tool_is_active() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.click(v(60.0, 10.0));
    assert_eq!(h.lines().len(), 1);
    let ctrl = |key, pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    };
    h.modifiers = Modifiers::COMMAND;
    h.frame(vec![ctrl(Key::Z, true), ctrl(Key::Z, false)]);
    h.frame(vec![]);
    assert!(h.lines().is_empty(), "undone");
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Line(LineMode::TwoPoint),
        "the tool stays"
    );
    h.frame(vec![ctrl(Key::Y, true), ctrl(Key::Y, false)]);
    h.frame(vec![]);
    h.modifiers = Modifiers::NONE;
    assert_eq!(h.lines().len(), 1, "redone");
}

#[test]
fn a_three_point_rectangle_keeps_the_values_typed_in_each_step() {
    let mut h = Harness::new();
    h.tool(SketchTool::Rectangle(RectangleMode::ThreePoint));
    h.click(v(20.0, 20.0));
    h.move_to(v(60.0, 20.0));
    let ids: Vec<FieldId> = h.app.sketch.boxes.fields.iter().map(|f| f.id).collect();
    assert_eq!(ids, vec![FieldId::Width, FieldId::Angle]);
    h.type_digits("40");
    h.click(v(60.0, 20.0));
    // The second stage asks for the height.
    assert_eq!(h.app.sketch.points.len(), 2);
    h.move_to(v(40.0, 50.0));
    let ids: Vec<FieldId> = h.app.sketch.boxes.fields.iter().map(|f| f.id).collect();
    assert_eq!(ids, vec![FieldId::Height]);
    assert_eq!(h.app.sketch.boxes.banked.len(), 1, "the width stays locked");
    h.type_digits("15");
    h.key(Key::Enter);
    let kinds = h.kinds();
    let lengths: Vec<f64> = kinds
        .iter()
        .filter_map(|k| match k {
            ConstraintKind::Length(_, d) => Some(*d),
            _ => None,
        })
        .collect();
    assert!(
        lengths.contains(&40.0) && lengths.contains(&15.0),
        "{lengths:?}"
    );
    // Opposite sides parallel and one right angle (3-point
    // rectangle), no horizontal or vertical.
    let count = |f: fn(&ConstraintKind) -> bool| kinds.iter().filter(|k| f(k)).count();
    assert_eq!(count(|k| matches!(k, ConstraintKind::Parallel(..))), 2);
    assert_eq!(count(|k| matches!(k, ConstraintKind::Perpendicular(..))), 1);
    assert_eq!(
        count(|k| matches!(
            k,
            ConstraintKind::Horizontal(..) | ConstraintKind::Vertical(..)
        )),
        0
    );
    let sk = h.app.session.document.solved_sketch(h.sketch).unwrap();
    assert_eq!(sk.profiles.len(), 1);
    assert!(
        (sk.profiles[0].area - 600.0).abs() < 1e-3,
        "{}",
        sk.profiles[0].area
    );
}

#[test]
fn a_typed_diameter_dimensions_the_circle() {
    let mut h = Harness::new();
    h.tool(SketchTool::Circle(CircleMode::TwoPoint));
    h.click(v(20.0, 20.0));
    h.move_to(v(60.0, 20.0));
    h.type_digits("30");
    h.key(Key::Enter);
    let c = h
        .sk()
        .entities
        .iter()
        .find_map(|(id, e)| match e {
            Entity::Circle { radius, .. } => Some((*id, *radius)),
            _ => None,
        })
        .expect("circle");
    assert!((c.1 - 15.0).abs() < 1e-6);
    assert!(h.kinds().contains(&ConstraintKind::Diameter(c.0, 30.0)));
}

#[test]
fn splines_and_points_are_created() {
    let mut h = Harness::new();
    h.tool(SketchTool::Spline(SplineMode::FitPoint));
    h.click(v(20.0, 20.0));
    h.click(v(40.0, 50.0));
    h.click(v(60.0, 20.0));
    assert_eq!(h.app.sketch.points.len(), 3);
    h.key(Key::Enter);
    assert!(h.app.sketch.points.is_empty());
    let splines = h
        .sk()
        .entities
        .values()
        .filter(|e| matches!(e, Entity::Spline { .. }))
        .count();
    assert_eq!(splines, 1);
    h.tool(SketchTool::Point);
    h.click(v(100.0, 40.0));
    let pts = h
        .sk()
        .points()
        .filter(|(_, p)| close(*p, v(100.0, 40.0)))
        .count();
    assert_eq!(pts, 1);
}

#[test]
fn the_tangent_arc_needs_a_curve_end_to_start_from() {
    let mut h = Harness::new();
    h.app
        .run(
            "sketch.line",
            json!({"start": [20.0, 20.0], "end": [60.0, 20.0]}),
        )
        .unwrap();
    h.tool(SketchTool::Arc(ArcMode::Tangent));
    h.click(v(100.0, 60.0));
    assert!(h.app.sketch.points.is_empty(), "not on an end point");
    let (msg, _) = h.app.sketch.notice.clone().expect("a hint");
    assert!(msg.contains("end point"), "{msg}");
    h.click(v(60.0, 20.0));
    assert_eq!(h.app.sketch.points.len(), 1);
    assert_eq!(h.app.sketch.tangent, Some(v(1.0, 0.0)));
    h.move_to(v(90.0, 50.0));
    assert!(!h.app.sketch.draft.solid.is_empty(), "the arc is previewed");
    h.click(v(90.0, 50.0));
    // The arc continues the line: coincident at the joint and tangent.
    let arcs: Vec<EntityId> = h
        .sk()
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Arc { .. }))
        .map(|(id, _)| *id)
        .collect();
    assert_eq!(arcs.len(), 1, "{:?}", h.app.sketch.notice);
    let line = h.lines()[0].0;
    assert!(
        h.kinds().contains(&ConstraintKind::Tangent(line, arcs[0])),
        "{:?}",
        h.kinds()
    );
    assert!(h.app.sketch.points.is_empty() && h.app.sketch.tangent.is_none());
}

#[test]
fn the_panels_render_with_the_new_toolbar_and_palette() {
    let mut h = Harness::new();
    h.panels = true;
    for t in [
        SketchTool::Select,
        SketchTool::Line(LineMode::TwoPoint),
        SketchTool::Rectangle(RectangleMode::Center),
        SketchTool::Circle(CircleMode::ThreeTangent),
        SketchTool::Arc(ArcMode::CenterPoint),
        SketchTool::Polygon(PolygonMode::Circumscribed),
        SketchTool::Slot(SlotMode::CenterPointArc),
        SketchTool::Ellipse,
        SketchTool::Trim,
        SketchTool::Dimension,
    ] {
        h.tool(t);
        h.frame(vec![]);
        h.frame(vec![]);
    }
    // Drawing with the panels around the viewport works the same.
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.click(v(60.0, 10.0));
    assert_eq!(h.lines().len(), 1);
}

// ---------------------------------------------------------------------
// Regressions found by reviewing the interaction code
// ---------------------------------------------------------------------

#[test]
fn a_snapped_third_click_of_a_center_arc_binds_nothing_to_the_end() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    // The end click lines up vertically with this point.
    h.app
        .run("sketch.point", json!({"at": [23.0, 80.0]}))
        .unwrap();
    h.tool(SketchTool::Arc(ArcMode::CenterPoint));
    h.click(v(20.0, 20.0));
    h.click(v(30.0, 20.0));
    h.move_to(v(23.2, 50.0));
    let snap = h.app.sketch.cursor.clone().expect("cursor");
    assert_eq!(snap.kind, Some(SnapKind::Alignment));
    assert!(snap.align_v.is_some(), "aligned with the point: {snap:?}");
    h.click(v(23.2, 50.0));
    let (start, end) = h
        .sk()
        .entities
        .values()
        .find_map(|e| match e {
            Entity::Arc { start, end, .. } => Some((*start, *end)),
            _ => None,
        })
        .expect("the arc was created");
    // The end lies on the circle in the direction of the (snapped) cursor,
    // not at the cursor.
    let theta = 30.0f64.atan2(3.0);
    let expect = v(20.0, 20.0) + v(theta.cos(), theta.sin()) * 10.0;
    let at = h.sk().point(end).unwrap();
    assert!(close(at, expect), "{at:?} instead of {expect:?}");
    assert!(close(h.sk().point(start).unwrap(), v(30.0, 20.0)));
    // The alignment was about the cursor, so it must not constrain the end.
    let kinds = h.kinds();
    assert!(
        !kinds.iter().any(|k| matches!(
            k,
            ConstraintKind::HorizontalPoints(..)
                | ConstraintKind::VerticalPoints(..)
                | ConstraintKind::Coincident(..)
                | ConstraintKind::PointOnCurve(..)
        )),
        "{kinds:?}"
    );
    let solved = h.app.session.document.solved_sketch(h.sketch).unwrap();
    assert_eq!(solved.solve.status, SolveStatus::Ok);
    assert!(
        close(h.sk().point(end).unwrap(), expect),
        "the solver left it"
    );
}

#[test]
fn ctrl_z_in_the_middle_of_a_chain_resumes_it_at_the_previous_end() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.click(v(60.0, 30.0));
    let b = h.app.sketch.chain_point.expect("end of the first segment");
    h.click(v(100.0, 20.0));
    assert_eq!(h.lines().len(), 2);
    h.ctrl(Key::Z);
    assert_eq!(h.lines().len(), 1, "the second segment is undone");
    assert_eq!(h.app.sketch.chain_point, Some(b));
    assert_eq!(h.app.sketch.points.len(), 1, "{:?}", h.app.sketch.points);
    assert!(
        close(h.app.sketch.points[0], v(60.0, 30.0)),
        "the rubber band restarts at B, not at the undone end"
    );
    // The next click joins B.
    h.click(v(120.0, 50.0));
    let lines = h.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(close(lines[1].1, v(60.0, 30.0)) && close(lines[1].2, v(120.0, 50.0)));
    let start = h.sk().endpoints(lines[1].0).unwrap().0;
    assert!(
        h.kinds().contains(&ConstraintKind::Coincident(start, b)),
        "{:?}",
        h.kinds()
    );
    // Undoing that segment resumes at B again; undoing the first one ends
    // the chain together with its first click.
    h.ctrl(Key::Z);
    assert_eq!(h.app.sketch.chain_point, Some(b));
    h.ctrl(Key::Z);
    assert!(h.lines().is_empty());
    assert!(h.app.sketch.chain_point.is_none() && h.app.sketch.points.is_empty());
    assert_eq!(h.app.sketch.tool, SketchTool::Line(LineMode::TwoPoint));
}

#[test]
fn dragging_a_joined_vertex_follows_the_cursor_and_adds_no_constraints() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.click(v(60.0, 40.0));
    h.click(v(100.0, 20.0));
    h.key(Key::Enter);
    h.tool(SketchTool::Select);
    let before = h.kinds();
    assert_eq!(
        before.len(),
        1,
        "one coincident joins the lines: {before:?}"
    );
    let joint = |h: &Harness| {
        let l = h.lines();
        (l[0].2, l[1].1)
    };
    // Mid drag the other end of the joint is not a snap target: it sits where
    // the dragged point started, a few pixels from the cursor.
    let a = h.pos(joint(&h).0);
    h.frame(vec![Event::PointerMoved(a)]);
    h.button(a, true);
    for step in [vec2(5.0, 2.0), vec2(9.0, 4.0), vec2(11.0, 5.0)] {
        h.frame(vec![Event::PointerMoved(a + step)]);
    }
    assert!(h.app.sketch.drag.is_some());
    let snap = h.app.sketch.cursor.clone().expect("cursor");
    assert!(!snap.on_point(), "the twin attracted the cursor: {snap:?}");
    let target = h.uv(a + vec2(11.0, 5.0));
    assert!(close(joint(&h).0, target) && close(joint(&h).1, target));
    h.button(a + vec2(11.0, 5.0), false);
    h.frame(vec![]);
    assert_eq!(h.kinds(), before, "releasing added a constraint");
    // Dragging it again (back, across its old place) changes nothing either,
    // and both ends of the joint follow the cursor all the way.
    for to in [vec2(-14.0, -6.0), vec2(30.0, -20.0)] {
        let from = h.pos(joint(&h).0);
        h.drag_px(from, from + to);
        assert_eq!(h.kinds(), before, "constraints piled up");
        let (p, q) = joint(&h);
        assert!(p.distance(q) < 1e-6, "the joint came apart");
        assert!(close(p, h.uv(from + to)), "{p:?} trails the cursor");
    }
}

#[test]
fn a_radius_below_half_the_chord_is_refused_and_flagged() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Arc(ArcMode::ThreePoint));
    h.click(v(20.0, 20.0));
    h.click(v(30.0, 20.0));
    // (The clicks are well away from the value box next to the arc.)
    h.move_to(v(25.0, 60.0));
    h.type_digits("3");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(3.0));
    assert!(h.app.sketch.boxes.has_error(), "R3 cannot span 10 mm");
    let problem = h.app.sketch.boxes.first_problem().unwrap();
    assert!(problem.contains("at least 5 mm"), "{problem}");
    // The preview still shows the semicircle, but no click creates anything.
    assert!(h.app.sketch.draft.spec.is_none());
    h.click(v(25.0, 60.0));
    assert!(h.no_user_entities() && h.kinds().is_empty());
    let (msg, _) = h.app.sketch.notice.clone().expect("a notice");
    assert!(msg.contains("at least 5 mm"), "{msg}");
    assert_eq!(h.app.sketch.points.len(), 2, "the arc is still being drawn");
    // Enter is refused the same way while the box has the keyboard.
    h.key(Key::Tab);
    h.key(Key::Enter);
    assert!(h.no_user_entities());
    // A radius that fits goes through and is dimensioned.
    h.type_digits("6");
    assert!(!h.app.sketch.boxes.has_error());
    h.click(v(25.0, 60.0));
    let arc = h
        .sk()
        .entities
        .iter()
        .find_map(|(id, e)| matches!(e, Entity::Arc { .. }).then_some(*id))
        .expect("the arc");
    assert!(h.kinds().contains(&ConstraintKind::Radius(arc, 6.0)));
    let solved = h.app.session.document.solved_sketch(h.sketch).unwrap();
    assert_eq!(solved.solve.status, SolveStatus::Ok);
    assert!((h.sk().radius(arc).unwrap() - 6.0).abs() < 1e-6);
}

#[test]
fn a_diameter_below_the_chord_of_a_three_point_circle_is_refused() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Circle(CircleMode::ThreePoint));
    h.click(v(20.0, 20.0));
    h.click(v(40.0, 20.0));
    h.move_to(v(30.0, 70.0));
    h.type_digits("15");
    assert!(h.app.sketch.boxes.has_error(), "D15 cannot span 20 mm");
    h.click(v(30.0, 70.0));
    assert!(h.no_user_entities());
    let (msg, _) = h.app.sketch.notice.clone().expect("a notice");
    assert!(msg.contains("at least 20 mm"), "{msg}");
    h.type_digits("30");
    assert!(!h.app.sketch.boxes.has_error());
    h.click(v(30.0, 70.0));
    let circle = h
        .sk()
        .entities
        .iter()
        .find_map(|(id, e)| matches!(e, Entity::Circle { .. }).then_some(*id))
        .expect("the circle");
    assert!(h.kinds().contains(&ConstraintKind::Diameter(circle, 30.0)));
}

#[test]
fn enter_with_nothing_typed_ends_the_tool_at_once() {
    let mut h = Harness::new();
    for tool in [
        SketchTool::Rectangle(RectangleMode::Center),
        SketchTool::Circle(CircleMode::CenterDiameter),
        SketchTool::Arc(ArcMode::ThreePoint),
        SketchTool::Polygon(PolygonMode::Inscribed),
        SketchTool::Slot(SlotMode::Overall),
    ] {
        h.tool(tool);
        h.click(v(60.0, 40.0));
        h.move_to(v(80.0, 60.0));
        assert!(h.app.sketch.in_progress(), "{tool:?}");
        h.key(Key::Enter);
        assert!(h.no_user_entities(), "{tool:?}: Enter is not a click");
        assert!(
            !h.app.sketch.in_progress(),
            "{tool:?}: the shape is dropped"
        );
        assert_eq!(h.app.sketch.tool, SketchTool::Select, "{tool:?}");
    }
    // Lines: the segments stay, the rubber band goes with the tool.
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.click(v(60.0, 10.0));
    h.key(Key::Enter);
    assert!(!h.app.sketch.in_progress());
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert_eq!(h.lines().len(), 1);
    // Splines: Enter is the tool's OK, so the spline is made, then the tool
    // ends.
    h.tool(SketchTool::Spline(SplineMode::FitPoint));
    h.click(v(20.0, 40.0));
    h.click(v(40.0, 60.0));
    h.click(v(60.0, 40.0));
    h.key(Key::Enter);
    assert!(
        h.sk()
            .entities
            .values()
            .any(|e| matches!(e, Entity::Spline { .. }))
    );
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    // Nothing in progress and the point tool: Enter ends the tool.
    h.tool(SketchTool::Point);
    h.key(Key::Enter);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn a_typed_value_still_lets_enter_place_the_shape() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Circle(CircleMode::CenterDiameter));
    h.click(v(40.0, 40.0));
    h.move_to(v(60.0, 40.0));
    h.type_digits("12");
    h.key(Key::Enter);
    let radius = h.sk().entities.values().find_map(|e| match e {
        Entity::Circle { radius, .. } => Some(*radius),
        _ => None,
    });
    assert_eq!(radius, Some(6.0), "Enter accepted the typed diameter");
}

#[test]
fn a_held_key_acts_once() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    // X toggles construction: the repeat of a held key must not toggle back.
    h.key_repeat(Key::X, false);
    h.key_repeat(Key::X, true);
    h.key_repeat(Key::X, true);
    h.key_repeat(Key::X, true);
    assert!(h.app.sketch.construction, "toggled once");
    // The same for Enter: a held key with a typed length places one segment
    // (the repeats neither place more nor end the tool).
    h.app.sketch.options.snap_to_grid = false;
    h.click(v(20.0, 10.0));
    h.move_to(v(60.0, 10.0));
    h.type_digits("30");
    h.key_repeat(Key::Enter, false);
    h.frame(vec![]);
    h.key_repeat(Key::Enter, true);
    h.key_repeat(Key::Enter, true);
    h.frame(vec![]);
    assert_eq!(h.lines().len(), 1, "one segment");
    assert!(h.app.sketch.chain_point.is_some(), "the chain goes on");
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Line(LineMode::TwoPoint),
        "the repeats are ignored"
    );
    // Without a typed value a held Enter (pressed again after letting go)
    // ends the tool, once.
    h.frame(vec![Harness::key_event(Key::Enter, false)]);
    h.key_repeat(Key::Enter, false);
    h.key_repeat(Key::Enter, true);
    h.frame(vec![Harness::key_event(Key::Enter, false)]);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert_eq!(h.lines().len(), 1);
    // A tool key held down does not restart the tool (and drop its shape).
    h.key_repeat(Key::R, false);
    assert!(matches!(h.app.sketch.tool, SketchTool::Rectangle(_)));
    h.click(v(20.0, 30.0));
    assert!(h.app.sketch.in_progress());
    h.key_repeat(Key::R, true);
    h.key_repeat(Key::R, true);
    assert!(h.app.sketch.in_progress(), "a repeat is no press");
}

#[test]
fn a_click_on_an_earlier_pick_is_refused_and_the_shape_stays_usable() {
    // (tool, first click, the clicks that finish the shape)
    let cases: Vec<(SketchTool, Vec2, Vec<Vec2>)> = vec![
        (
            SketchTool::Circle(CircleMode::ThreePoint),
            v(40.0, 40.0),
            vec![v(80.0, 40.0), v(60.0, 60.0)],
        ),
        (
            SketchTool::Arc(ArcMode::ThreePoint),
            v(20.0, 20.0),
            vec![v(40.0, 20.0), v(30.0, 30.0)],
        ),
        (
            SketchTool::Arc(ArcMode::CenterPoint),
            v(20.0, 20.0),
            vec![v(30.0, 20.0), v(20.0, 30.0)],
        ),
        (
            SketchTool::Rectangle(RectangleMode::ThreePoint),
            v(20.0, 20.0),
            vec![v(60.0, 20.0), v(40.0, 40.0)],
        ),
        (
            SketchTool::Slot(SlotMode::CenterToCenter),
            v(20.0, 20.0),
            vec![v(60.0, 20.0), v(40.0, 30.0)],
        ),
        (
            SketchTool::Slot(SlotMode::Overall),
            v(20.0, 20.0),
            vec![v(80.0, 20.0), v(50.0, 30.0)],
        ),
        (
            SketchTool::Slot(SlotMode::CenterPoint),
            v(20.0, 20.0),
            vec![v(60.0, 20.0), v(20.0, 30.0)],
        ),
    ];
    for (tool, first, rest) in cases {
        let mut h = Harness::new();
        h.tool(tool);
        h.click(first);
        assert_eq!(h.app.sketch.points.len(), 1, "{tool:?}");
        // The same spot again: refused, with a reason, nothing changes.
        h.click(first);
        assert_eq!(h.app.sketch.points.len(), 1, "{tool:?}: refused");
        let (msg, _) = h.app.sketch.notice.clone().expect("a notice");
        assert!(msg.contains("coincides"), "{tool:?}: {msg}");
        assert!(h.no_user_entities(), "{tool:?}");
        // The shape is still usable: the next clicks finish it.
        for p in &rest {
            h.click(*p);
        }
        assert!(!h.no_user_entities(), "{tool:?}: nothing was created");
        assert!(!h.app.sketch.in_progress(), "{tool:?}");
    }
    // Spline fit points only need to differ from their neighbour.
    let mut h = Harness::new();
    h.tool(SketchTool::Spline(SplineMode::FitPoint));
    h.click(v(20.0, 20.0));
    h.click(v(20.0, 20.0));
    assert_eq!(h.app.sketch.points.len(), 1);
    h.click(v(40.0, 50.0));
    h.click(v(20.0, 20.0));
    assert_eq!(
        h.app.sketch.points.len(),
        3,
        "the start is a fine third point"
    );
}

#[test]
fn snapping_to_a_spline_places_the_point_without_a_constraint() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    let spline = h
        .app
        .run(
            "sketch.spline",
            json!({"points": [[20.0, 20.0], [60.0, 70.0], [100.0, 20.0]]}),
        )
        .unwrap()["entities"][0]
        .as_u64()
        .map(|n| EntityId(n as u32))
        .unwrap();
    let g = h.sk().curve(spline).unwrap();
    // Splines interpolate their fit points now, so the parametric middle sits
    // on the second fit point; probe the crossing at 70 % instead, away from
    // every fit point and from the point placed below.
    let mid = g.curve.eval(g.interval.t0 + g.interval.length() * 0.7);
    let quarter = g.curve.eval(g.interval.t0 + g.interval.length() * 0.25);
    // A point on the curve (a little off the exact spot).
    h.tool(SketchTool::Point);
    h.move_to(quarter + v(0.0, 0.5));
    assert_eq!(
        h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
        Some(SnapKind::OnCurve)
    );
    h.click(quarter + v(0.0, 0.5));
    let placed: Vec<_> = h
        .sk()
        .points()
        .filter(|(id, _)| {
            h.sk().entities.get(id).is_some()
                && !h.sk().is_reference(*id)
                && !spline_points(&h, spline, *id)
        })
        .collect();
    assert_eq!(placed.len(), 1);
    let (p, at) = placed[0];
    assert!(
        at.distance(g.curve.closest_point(at).1) < 1e-4,
        "on the curve"
    );
    assert!(
        h.kinds().is_empty(),
        "the solver cannot keep it there: {:?}",
        h.kinds()
    );
    // A vertical line through the same spot: the crossing is a snap too, and
    // only the line is a constraint the solver can hold.
    let line = h
        .app
        .run(
            "sketch.line",
            json!({"start": [mid.x, 0.0], "end": [mid.x, 200.0]}),
        )
        .unwrap()["entities"][0]
        .as_u64()
        .map(|n| EntityId(n as u32))
        .unwrap();
    h.move_to(mid + v(0.0, 0.5));
    assert_eq!(
        h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
        Some(SnapKind::Intersection)
    );
    h.click(mid + v(0.0, 0.5));
    let kinds = h.kinds();
    let on_line = kinds
        .iter()
        .filter(|k| matches!(k, ConstraintKind::PointOnCurve(q, c) if *c == line && *q != p))
        .count();
    assert_eq!(on_line, 1, "{kinds:?}");
    assert!(
        !kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::PointOnCurve(_, c) if *c == spline)),
        "{kinds:?}"
    );
}

/// Is `point` one of the fit points of the spline?
fn spline_points(h: &Harness, spline: EntityId, point: EntityId) -> bool {
    matches!(h.sk().entities.get(&spline), Some(Entity::Spline { points, .. }) if points.contains(&point))
}

#[test]
fn absurd_typed_lengths_are_rejected_before_they_reach_the_screen() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.move_to(v(60.0, 10.0));
    h.key(Key::Tab);
    h.text("1e300");
    let f = &h.app.sketch.boxes.fields[0];
    assert!(f.error.is_some() && f.lock.is_none(), "{f:?}");
    h.click(v(60.0, 10.0));
    assert!(h.lines().is_empty(), "the click is refused");
    // A tiny length is zero, not a length.
    h.text("1e-8");
    assert!(h.app.sketch.boxes.fields[0].error.is_some());
    // Frames keep drawing; the pending line is still the cursor's.
    h.frame(vec![]);
    // Positions that overflow on their way to the screen are skipped.
    let (_, frame) = sketch_mode::active_frame(&h.app).unwrap();
    assert!(sketch_mode::to_screen(&h.app, &frame, v(1e300, 0.0), h.rect, 1.0).is_none());
    assert!(sketch_mode::to_screen(&h.app, &frame, v(20.0, 10.0), h.rect, 1.0).is_some());
}

#[test]
fn the_shortcuts_bring_back_the_mode_used_last() {
    let mut h = Harness::new();
    h.tool(SketchTool::Circle(CircleMode::ThreePoint));
    h.tool(SketchTool::Circle(CircleMode::TwoTangent));
    h.tool(SketchTool::Select);
    h.key(Key::C);
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Circle(CircleMode::TwoTangent),
        "C brings back the last mode, a tangent one included"
    );
    // Also in the next sketch (the Arc button: the arc has no
    // key, A is Appearance).
    h.tool(SketchTool::Arc(ArcMode::Tangent));
    h.app.sketch.reset();
    h.app.sketch.activate(SketchTool::Arc(ArcMode::default()));
    assert_eq!(h.app.sketch.tool, SketchTool::Arc(ArcMode::Tangent));
}

#[test]
fn a_value_typed_in_an_inch_document_is_a_plain_dimension_labelled_in_inches() {
    let mut h = Harness::new();
    h.app
        .run(
            "document.set_settings",
            serde_json::json!({"settings": {"length_unit": "in"}}),
        )
        .unwrap();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 10.0));
    h.move_to(v(80.0, 40.0));
    // "2" is 2 in: the box holds 50.8 mm.
    h.type_digits("2");
    assert_eq!(h.app.sketch.boxes.fields[0].lock, Some(50.8));
    h.click(v(80.0, 40.0));
    let (id, s, e) = h
        .lines()
        .iter()
        .copied()
        .find(|(id, ..)| !h.sk().is_construction(*id))
        .unwrap();
    assert!(((e - s).length() - 50.8).abs() < 1e-6);
    assert!(h.kinds().contains(&ConstraintKind::Length(id, 50.8)));
    // The dimension is a value, not an expression (no `fx:`), and its label
    // reads in the document's units.
    let sf = h.app.session.document.sketch(h.sketch).unwrap();
    let bound = sf
        .sketch
        .constraints
        .iter()
        .filter(|(_, c)| matches!(c.kind, ConstraintKind::Length(..)))
        .any(|(cid, _)| sf.dimension_expression(*cid).is_some());
    assert!(!bound, "a typed value became an expression");
    h.frame(vec![]);
    assert!(h.shows("2 in"), "{:?}", h.texts);
}
