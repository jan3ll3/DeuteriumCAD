//! The right-click menu: what it offers in each state, that it opens on a
//! right-click (not on a right-drag) with the Select tool and with a tool
//! active, and that its entries do what they say.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_mode::menu::{MenuAction, MenuEntry, entries, needs_scroll};
use crate::sketch_tools::{
    ArcMode, CircleMode, LineMode, PolygonMode, RectangleMode, SlotMode, SplineMode,
};
use cad_sketch::{ConstraintKind, ConstraintTool, EntityId};
use egui::{Event, Key, Modifiers, PointerButton};
use serde_json::json;

fn labels(h: &Harness) -> Vec<String> {
    entries(&h.app)
        .iter()
        .flat_map(|e| e.flatten())
        .map(|e| e.label.clone())
        .collect()
}

fn entry(h: &Harness, label: &str) -> MenuEntry {
    entries(&h.app)
        .iter()
        .flat_map(|e| e.flatten())
        .find(|e| e.label == label)
        .unwrap_or_else(|| panic!("no {label:?} in {:?}", labels(h)))
        .clone()
}

fn line(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> EntityId {
    let r = h
        .app
        .run(
            "sketch.line",
            json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
        )
        .unwrap();
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

fn menu_open(h: &Harness) -> bool {
    h.app.marking.is_some()
}

#[test]
fn the_menu_lists_the_tools_the_sketch_actions_and_what_applies() {
    let h = Harness::new();
    let l = labels(&h);
    for want in [
        "Repeat last command",
        "Line",
        "Rectangle",
        "Circle",
        "Arc",
        "Polygon",
        "Slot",
        "Spline",
        "Point",
        "Sketch Dimension",
        "Fillet",
        "Trim",
        "Extend",
        "Offset",
        "Move/Copy",
        "Normal/Construction",
        "Delete",
        "Look At",
        "Finish Sketch",
    ] {
        assert!(l.iter().any(|x| x == want), "{want} missing from {l:?}");
    }
    // The tools come in the order of the task, then the sketch actions.
    let pos = |s: &str| l.iter().position(|x| x == s).unwrap();
    assert!(pos("Line") < pos("Rectangle") && pos("Point") < pos("Sketch Dimension"));
    assert!(pos("Sketch Dimension") < pos("Fillet") && pos("Move/Copy") < pos("Finish Sketch"));
    // The less common tools sit in a submenu.
    for want in [
        "Ellipse",
        "Chamfer",
        "Break",
        "Mirror",
        "Scale",
        "Rectangular Pattern",
        "Circular Pattern",
    ] {
        assert!(l.iter().any(|x| x == want), "{want} missing");
    }
    assert!(entry(&h, "More tools").children.len() >= 7);
    // Nothing to repeat yet, no tool to finish, nothing selected.
    assert!(!entry(&h, "Repeat last command").enabled);
    assert!(!l.iter().any(|x| x == "OK" || x == "Cancel"));
    assert!(!entry(&h, "Delete").enabled);
    assert!(
        !l.iter()
            .any(|x| x == "Horizontal/Vertical" || x == "Parallel")
    );
    // Shortcuts are shown for the tools that have them.
    assert_eq!(entry(&h, "Trim").shortcut, "T");
    assert_eq!(entry(&h, "Offset").shortcut, "O");
    assert_eq!(entry(&h, "Move/Copy").shortcut, "M");
    assert_eq!(entry(&h, "Line").shortcut, "L");
}

#[test]
fn an_active_tool_adds_repeat_ok_and_cancel() {
    let mut h = Harness::new();
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    assert_eq!(
        entry(&h, "Repeat Line").action,
        Some(MenuAction::Repeat(SketchTool::Line(LineMode::TwoPoint)))
    );
    assert!(entry(&h, "OK").enabled && entry(&h, "Cancel").enabled);
    // Back to Select: the last tool is still offered, OK and Cancel go.
    h.tool(SketchTool::Select);
    assert!(labels(&h).iter().any(|x| x == "Repeat Line"));
    assert!(!labels(&h).iter().any(|x| x == "OK"));
    // The mode used is what is repeated.
    h.tool(SketchTool::Rectangle(RectangleMode::Center));
    h.tool(SketchTool::Select);
    assert_eq!(
        entry(&h, "Repeat Rectangle").action,
        Some(MenuAction::Repeat(SketchTool::Rectangle(
            RectangleMode::Center
        )))
    );
}

#[test]
fn only_the_constraints_that_fit_the_selection_are_offered() {
    let mut h = Harness::new();
    let a = line(&mut h, (20.0, 20.0), (60.0, 30.0));
    let b = line(&mut h, (20.0, 60.0), (60.0, 80.0));
    h.app.run("select.set", json!({"entities": [a.0]})).unwrap();
    let l = labels(&h);
    assert!(l.contains(&"Horizontal/Vertical".to_string()) && l.contains(&"Fix/UnFix".to_string()));
    assert!(!l.contains(&"Parallel".to_string()));
    assert!(entry(&h, "Delete").enabled);
    assert!(l.contains(&"1 selected".to_string()));
    h.app
        .run("select.set", json!({"entities": [a.0, b.0]}))
        .unwrap();
    let l = labels(&h);
    // Only what two lines can take (CST-10), in the order of the panel.
    let offered: Vec<&str> = ConstraintTool::PANEL
        .iter()
        .map(|t| t.name())
        .filter(|n| l.iter().any(|x| x == n))
        .collect();
    assert_eq!(
        offered,
        [
            "Horizontal/Vertical",
            "Equal",
            "Parallel",
            "Perpendicular",
            "Fix/UnFix",
            "Collinear"
        ]
    );
    // The entries run the constraint on the selection.
    crate::sketch_mode::menu::apply(&mut h.app, MenuAction::Constrain(ConstraintTool::Parallel));
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Parallel(..)))
    );
}

#[test]
fn a_right_click_opens_the_menu_with_the_select_tool_and_with_a_tool() {
    let mut h = Harness::new();
    h.right_click(v(40.0, 40.0));
    assert!(menu_open(&h));
    for t in [
        "Repeat last command",
        "Line",
        "Trim",
        "Finish Sketch",
        "Look At",
    ] {
        assert!(h.shows(t), "{t} on screen: {:?}", h.texts);
    }
    // A left click elsewhere closes it without drawing anything.
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.app.marking = None;
    h.right_click(v(-60.0, 50.0));
    assert!(menu_open(&h), "the menu opens with a tool active");
    assert!(h.shows("OK") && h.shows("Cancel") && h.shows("Repeat Line"));
    h.click(v(60.0, 60.0));
    assert!(!menu_open(&h), "a click outside closes the menu");
    assert!(
        h.app.sketch.points.is_empty(),
        "and does not start a line: {:?}",
        h.app.sketch.points
    );
    // The next click draws as usual.
    h.click(v(60.0, 60.0));
    assert_eq!(h.app.sketch.points.len(), 1);
}

#[test]
fn a_right_drag_does_not_open_the_menu() {
    let mut h = Harness::new();
    let a = h.pos(v(0.0, 0.0));
    let b = h.pos(v(40.0, 30.0));
    let secondary = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    h.frame(vec![Event::PointerMoved(a)]);
    h.frame(vec![secondary(a, true)]);
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        h.frame(vec![Event::PointerMoved(a + (b - a) * t)]);
    }
    h.frame(vec![secondary(b, false)]);
    h.frame(vec![]);
    assert!(!menu_open(&h));
}

#[test]
fn choosing_a_tool_in_the_menu_starts_it() {
    let mut h = Harness::new();
    h.right_click(v(40.0, 40.0));
    h.click_text("Trim");
    assert_eq!(h.app.sketch.tool, SketchTool::Trim);
    assert!(!menu_open(&h));
    // A tool in the submenu.
    h.right_click(v(40.0, 40.0));
    h.click_text("More tools");
    h.click_text("Ellipse");
    assert_eq!(h.app.sketch.tool, SketchTool::Ellipse);
    // Repeat starts the last tool again.
    h.tool(SketchTool::Select);
    h.right_click(v(40.0, 40.0));
    h.click_text("Repeat Ellipse");
    assert_eq!(h.app.sketch.tool, SketchTool::Ellipse);
    // Every tool of the menu is reachable by its entry.
    for (label, tool) in [
        ("Line", SketchTool::Line(LineMode::TwoPoint)),
        ("Rectangle", SketchTool::Rectangle(RectangleMode::default())),
        ("Circle", SketchTool::Circle(CircleMode::default())),
        ("Arc", SketchTool::Arc(ArcMode::default())),
        ("Polygon", SketchTool::Polygon(PolygonMode::default())),
        ("Slot", SketchTool::Slot(SlotMode::default())),
        ("Spline", SketchTool::Spline(SplineMode::FitPoint)),
        ("Point", SketchTool::Point),
        ("Sketch Dimension", SketchTool::Dimension),
        ("Fillet", SketchTool::Fillet),
        ("Trim", SketchTool::Trim),
        ("Extend", SketchTool::Extend),
        ("Offset", SketchTool::Offset),
        ("Move/Copy", SketchTool::Move),
    ] {
        let e = entry(&h, label);
        assert_eq!(e.action, Some(MenuAction::Tool(tool)), "{label}");
        h.tool(SketchTool::Select);
        crate::sketch_mode::menu::apply(&mut h.app, MenuAction::Tool(tool));
        assert_eq!(h.app.sketch.tool, tool, "{label}");
    }
}

#[test]
fn right_clicking_a_curve_selects_it_for_the_menu() {
    let mut h = Harness::new();
    let a = line(&mut h, (20.0, 20.0), (80.0, 20.0));
    let b = line(&mut h, (20.0, 60.0), (80.0, 60.0));
    h.right_click(v(50.0, 20.0));
    assert_eq!(h.app.session.selection.sketch_entities, vec![a]);
    h.app.marking = None;
    h.frame(vec![]);
    // A curve that is selected already keeps the selection.
    h.app
        .run("select.set", json!({"entities": [a.0, b.0]}))
        .unwrap();
    h.right_click(v(50.0, 60.0));
    assert_eq!(h.app.session.selection.sketch_entities, vec![a, b]);
    // Right-clicking empty space leaves it alone.
    h.app.marking = None;
    h.frame(vec![]);
    h.right_click(v(0.0, -60.0));
    assert_eq!(h.app.session.selection.sketch_entities, vec![a, b]);
}

#[test]
fn the_menu_entries_for_the_selection_and_the_sketch_work() {
    let mut h = Harness::new();
    let a = line(&mut h, (20.0, 20.0), (80.0, 30.0));
    // Normal/Construction and Delete on the selection.
    h.right_click(v(50.0, 25.0));
    h.click_text("Normal/Construction");
    assert!(h.sk().is_construction(a));
    h.right_click(v(50.0, 25.0));
    h.click_text("Horizontal/Vertical");
    assert!(h.kinds().contains(&ConstraintKind::Horizontal(a)));
    h.right_click(v(50.0, 25.0));
    h.click_text("Delete");
    assert!(h.lines().is_empty());
    // Finish Sketch leaves sketch mode.
    h.right_click(v(0.0, 0.0));
    h.click_text("Finish Sketch");
    assert!(h.app.session.active_sketch.is_none());
}

#[test]
fn ok_and_cancel_finish_or_cancel_the_tool_in_progress() {
    let mut h = Harness::new();
    // Cancel drops the line in progress and, as Esc does, ends the drawing
    // tool.
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 20.0));
    assert_eq!(h.app.sketch.points.len(), 1);
    h.right_click(v(50.0, 50.0));
    h.click_text("Cancel");
    assert!(h.app.sketch.points.is_empty());
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    // OK ends a chain where it is, and the tool, as Enter does.
    h.tool(SketchTool::Line(LineMode::TwoPoint));
    h.click(v(20.0, 20.0));
    h.click(v(60.0, 20.0));
    assert_eq!(h.lines().len(), 1);
    assert!(h.app.sketch.chain_point.is_some());
    h.right_click(v(50.0, 50.0));
    h.click_text("OK");
    assert!(h.app.sketch.chain_point.is_none() && h.app.sketch.points.is_empty());
    assert_eq!(h.lines().len(), 1);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    // OK creates a pending offset, as Enter does.
    h.tool(SketchTool::Offset);
    h.click(v(40.0, 20.0));
    h.move_to(v(40.0, 5.0));
    h.right_click(v(40.0, 5.0));
    h.click_text("OK");
    // (The command runs in the frame after the click, like Enter.)
    h.frame(vec![]);
    assert_eq!(h.lines().len(), 2, "{:?}", h.app.sketch.notice);
    assert_eq!(h.app.sketch.tool, SketchTool::Offset, "the tool stays");
    // Esc closes the menu without leaving the tool.
    h.right_click(v(50.0, 50.0));
    assert!(menu_open(&h));
    h.key(Key::Escape);
    assert!(!menu_open(&h));
    assert_eq!(
        h.app.sketch.tool,
        SketchTool::Offset,
        "Esc only closed the menu"
    );
    // The next Esc leaves the tool as usual.
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn a_menu_taller_than_the_window_scrolls() {
    let mut h = Harness::new();
    let n = entries(&h.app);
    // About 20 rows of 22 points fit a window 640 points high, the 33 rows
    // with two lines selected do not.
    assert!(!needs_scroll(&n, 22.0, 1176.0));
    assert!(needs_scroll(&n, 22.0, 400.0));
    assert!(!needs_scroll(&n, 22.0, 640.0));
    let a = line(&mut h, (20.0, 20.0), (60.0, 30.0));
    let b = line(&mut h, (20.0, 60.0), (60.0, 80.0));
    h.app
        .run("select.set", json!({"entities": [a.0, b.0]}))
        .unwrap();
    let many = entries(&h.app);
    assert!(many.len() > n.len());
    assert!(
        !needs_scroll(&many, 22.0, 1176.0),
        "it fits the test window"
    );
    assert!(needs_scroll(&many, 22.0, 700.0));
    assert!(!needs_scroll(&[], 22.0, 500.0));
}

#[test]
fn auto_dimension_from_the_menu_defines_the_selection_or_the_sketch() {
    let mut h = Harness::new();
    let l = labels(&h);
    let pos = |s: &str| l.iter().position(|x| x == s).unwrap();
    assert_eq!(pos("Auto Dimension"), pos("Sketch Dimension") + 1);
    assert_eq!(
        entry(&h, "Auto Dimension").action,
        Some(MenuAction::AutoDimension)
    );
    let a = line(&mut h, (20.0, 20.0), (60.0, 30.0));
    let b = line(&mut h, (20.0, 60.0), (60.0, 80.0));
    let solve = |h: &Harness| {
        h.app
            .session
            .document
            .solved_sketch(h.sketch)
            .unwrap()
            .solve
            .clone()
    };
    // With a selection: only the selection.
    h.app.run("select.set", json!({"entities": [a.0]})).unwrap();
    crate::sketch_mode::menu::apply(&mut h.app, MenuAction::AutoDimension);
    let r = solve(&h);
    assert!(r.is_constrained(a) && !r.is_constrained(b), "{r:?}");
    assert_eq!(r.dof, 4);
    // Without one, from the menu on the screen: the whole sketch.
    h.app.run("select.clear", json!({})).unwrap();
    h.right_click(v(0.0, -60.0));
    h.click_text("Auto Dimension");
    assert_eq!(solve(&h).dof, 0);
    assert!(
        h.app.status.contains("fully constrained"),
        "{}",
        h.app.status
    );
}
