//! UI audit of the sketch CREATE entries (`docs/audits/audit-sketch-create.md`):
//! every drawing tool of the CREATE menu is started from its menu entry
//! (the action the ribbon button, the dropdown and the panel menu run),
//! says what to click in the status bar, draws its shape from clicks, stays
//! active, makes the shape as one undo step, ends with `Esc` without
//! touching the sketch, and drops a half-drawn shape on `Esc`. The keyboard
//! shortcuts of the area and the Project family run the same way.

use super::harness::*;
use crate::sketch_mode::{ProjectMode, SketchTool};
use crate::ui::{Action, MenuEntry, ToolEntry, run_action};
use cad_math::{DVec3, Vec2};
use cad_sketch::{Entity, SolveStatus};
use egui::{Event, Key, Pos2};
use serde_json::json;

/// Every entry of a menu, families and groups flattened.
fn entries(menu: &'static [MenuEntry]) -> Vec<&'static ToolEntry> {
    let mut out = Vec::new();
    for e in menu {
        match e {
            MenuEntry::Item(t) => out.push(*t),
            MenuEntry::Inline(f) | MenuEntry::Family(f) => out.extend(f.variants.iter()),
            MenuEntry::Group(_, _, items) => out.extend(items.iter()),
            MenuEntry::Separator => {}
        }
    }
    out
}

/// Counts of the curves of the active sketch by kind: lines, circles,
/// arcs, ellipses, splines, conics, and the user points.
fn census(h: &Harness) -> [usize; 7] {
    let sk = h.sk();
    let mut n = [0; 7];
    for (id, e) in &sk.entities {
        if sk.is_reference(*id) {
            continue;
        }
        let k = match e {
            Entity::Line { .. } => 0,
            Entity::Circle { .. } => 1,
            Entity::Arc { .. } => 2,
            Entity::Ellipse { .. } => 3,
            Entity::Spline { .. } => 4,
            Entity::Conic { .. } => 5,
            Entity::Point { .. } => 6,
        };
        n[k] += 1;
    }
    n
}

/// What a script draws: the clicks (sketch coordinates), how the shape is
/// finished, and the curves it adds by kind (lines, circles, arcs,
/// ellipses, splines, conics; points are not counted).
struct Script {
    clicks: &'static [(f64, f64)],
    /// `Enter` after the clicks (a spline is made by it and the tool ends).
    enter: bool,
    adds: [usize; 6],
}

const fn script(clicks: &'static [(f64, f64)], adds: [usize; 6]) -> Script {
    Script {
        clicks,
        enter: false,
        adds,
    }
}

/// The scene the tools draw over: two lines meeting at (60, 0) and a third
/// closing a triangle, for the tangent circles and the tangent arc. Snap to
/// Grid is off (the test camera's grid is 10 mm, coarser than the shapes).
fn scene() -> Harness {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    for (a, b) in [
        ([0.0, 0.0], [60.0, 0.0]),
        ([60.0, 0.0], [30.0, 50.0]),
        ([30.0, 50.0], [0.0, 0.0]),
    ] {
        h.app
            .run("sketch.line", json!({"start": a, "end": b}))
            .unwrap();
    }
    h.frame(vec![]);
    h
}

fn script_for(tool: SketchTool) -> Option<Script> {
    use crate::sketch_tools::{
        ArcMode as A, CircleMode as C, LineMode as L, PolygonMode as P, RectangleMode as R,
        SlotMode as S, SplineMode as Sp,
    };
    Some(match tool {
        SketchTool::Line(L::TwoPoint) => script(&[(80.0, 10.0), (110.0, 15.0)], [1, 0, 0, 0, 0, 0]),
        SketchTool::Line(L::Midpoint) => script(&[(90.0, 30.0), (110.0, 33.0)], [1, 0, 0, 0, 0, 0]),
        SketchTool::Rectangle(R::TwoPoint) => {
            script(&[(80.0, 10.0), (110.0, 30.0)], [4, 0, 0, 0, 0, 0])
        }
        SketchTool::Rectangle(R::ThreePoint) => script(
            &[(80.0, 10.0), (110.0, 20.0), (105.0, 35.0)],
            [4, 0, 0, 0, 0, 0],
        ),
        // Four sides and two construction diagonals.
        SketchTool::Rectangle(R::Center) => {
            script(&[(95.0, 25.0), (110.0, 35.0)], [6, 0, 0, 0, 0, 0])
        }
        SketchTool::Circle(C::CenterDiameter) => {
            script(&[(95.0, 25.0), (105.0, 25.0)], [0, 1, 0, 0, 0, 0])
        }
        SketchTool::Circle(C::TwoPoint) => {
            script(&[(85.0, 25.0), (105.0, 25.0)], [0, 1, 0, 0, 0, 0])
        }
        SketchTool::Circle(C::ThreePoint) => script(
            &[(85.0, 25.0), (105.0, 25.0), (95.0, 35.0)],
            [0, 1, 0, 0, 0, 0],
        ),
        // Click the two lines that meet at (0, 0), then the side.
        SketchTool::Circle(C::TwoTangent) => script(
            &[(30.0, 0.0), (15.0, 25.0), (20.0, 8.0)],
            [0, 1, 0, 0, 0, 0],
        ),
        SketchTool::Circle(C::ThreeTangent) => script(
            &[(30.0, 0.0), (45.0, 25.0), (15.0, 25.0)],
            [0, 1, 0, 0, 0, 0],
        ),
        SketchTool::Arc(A::ThreePoint) => script(
            &[(80.0, 10.0), (110.0, 10.0), (95.0, 20.0)],
            [0, 0, 1, 0, 0, 0],
        ),
        SketchTool::Arc(A::CenterPoint) => script(
            &[(95.0, 25.0), (105.0, 25.0), (95.0, 35.0)],
            [0, 0, 1, 0, 0, 0],
        ),
        // From the end of the first line, (60, 0).
        SketchTool::Arc(A::Tangent) => script(&[(60.0, 0.0), (80.0, 20.0)], [0, 0, 1, 0, 0, 0]),
        // Sides and the construction circle(s).
        SketchTool::Polygon(P::Inscribed) => {
            script(&[(95.0, 25.0), (105.0, 25.0)], [6, 1, 0, 0, 0, 0])
        }
        SketchTool::Polygon(P::Circumscribed) => {
            script(&[(95.0, 25.0), (105.0, 25.0)], [6, 2, 0, 0, 0, 0])
        }
        SketchTool::Polygon(P::Edge) => script(
            &[(90.0, 20.0), (100.0, 20.0), (95.0, 30.0)],
            [6, 1, 0, 0, 0, 0],
        ),
        // The ellipse and its two construction axis lines.
        SketchTool::Ellipse => script(
            &[(95.0, 25.0), (110.0, 25.0), (100.0, 30.0)],
            [2, 0, 0, 1, 0, 0],
        ),
        SketchTool::Slot(S::CenterToCenter) => script(
            &[(80.0, 20.0), (110.0, 20.0), (95.0, 24.0)],
            [2, 0, 2, 0, 0, 0],
        ),
        SketchTool::Slot(S::Overall) => script(
            &[(80.0, 20.0), (110.0, 20.0), (95.0, 24.0)],
            [2, 0, 2, 0, 0, 0],
        ),
        // Plus its construction centre line.
        SketchTool::Slot(S::CenterPoint) => script(
            &[(95.0, 20.0), (110.0, 20.0), (95.0, 24.0)],
            [3, 0, 2, 0, 0, 0],
        ),
        // Two side arcs, two caps and two construction radii.
        SketchTool::Slot(S::ThreePointArc) => script(
            &[(80.0, 20.0), (110.0, 20.0), (95.0, 35.0), (95.0, 38.0)],
            [2, 0, 4, 0, 0, 0],
        ),
        SketchTool::Slot(S::CenterPointArc) => script(
            &[(95.0, 20.0), (115.0, 20.0), (95.0, 40.0), (112.0, 23.0)],
            [2, 0, 4, 0, 0, 0],
        ),
        SketchTool::Spline(Sp::FitPoint) => Script {
            clicks: &[(80.0, 10.0), (90.0, 25.0), (105.0, 15.0)],
            enter: true,
            adds: [0, 0, 0, 0, 1, 0],
        },
        SketchTool::Spline(Sp::ControlPoint) => Script {
            clicks: &[(80.0, 10.0), (90.0, 25.0), (105.0, 15.0), (115.0, 30.0)],
            enter: true,
            adds: [0, 0, 0, 0, 1, 0],
        },
        // The conic and its two construction guides.
        SketchTool::Conic => script(
            &[(80.0, 10.0), (110.0, 10.0), (95.0, 30.0)],
            [2, 0, 0, 0, 0, 1],
        ),
        SketchTool::Point => script(&[(95.0, 25.0)], [0, 0, 0, 0, 0, 0]),
        _ => return None,
    })
}

#[test]
fn every_create_drawing_entry_draws_its_shape_from_the_menu() {
    let mut problems: Vec<String> = Vec::new();
    let mut checked = 0;
    for entry in entries(crate::ui::CREATE_MENU) {
        let Action::Tool(tool) = entry.action else {
            continue;
        };
        let Some(sc) = script_for(tool) else {
            continue;
        };
        checked += 1;
        let what = entry.name;
        let mut h = scene();
        let before = census(&h);
        let depth = h.undo_depth();
        // The entry starts its tool and the status bar says what to click.
        run_action(&mut h.app, entry.action);
        h.frame(vec![]);
        if h.app.sketch.tool != tool {
            problems.push(format!("{what}: started {:?}", h.app.sketch.tool));
            continue;
        }
        if h.app.status.trim().is_empty() || h.app.status.contains("needs ") {
            problems.push(format!("{what}: status '{}'", h.app.status));
        }
        for (x, y) in sc.clicks {
            h.click(v(*x, *y));
        }
        if sc.enter {
            h.key(Key::Enter);
        }
        let after = census(&h);
        let added: Vec<usize> = (0..6).map(|k| after[k] - before[k]).collect();
        if added != sc.adds {
            problems.push(format!(
                "{what}: added {added:?}, expected {:?} (status '{}')",
                sc.adds, h.app.status
            ));
            continue;
        }
        if tool == SketchTool::Point && after[6] != before[6] + 1 {
            problems.push(format!("{what}: no point"));
        }
        if h.undo_depth() != depth + 1 {
            problems.push(format!(
                "{what}: {} undo steps",
                h.undo_depth() as i64 - depth as i64
            ));
        }
        let solve = &h
            .app
            .session
            .document
            .solved_sketch(h.sketch)
            .unwrap()
            .solve;
        if solve.status != SolveStatus::Ok {
            problems.push(format!("{what}: {:?}", solve.status));
        }
        // Drawing tools stay active after a shape (Enter ends a spline's).
        let stays = !sc.enter;
        if stays && h.app.sketch.tool != tool {
            problems.push(format!("{what}: the tool ended after one shape"));
        }
        // Esc ends the tool and changes nothing.
        let depth_after = h.undo_depth();
        h.key(Key::Escape);
        if h.app.sketch.tool != SketchTool::Select {
            problems.push(format!("{what}: Esc left {:?}", h.app.sketch.tool));
        }
        if census(&h) != after || h.undo_depth() != depth_after {
            problems.push(format!("{what}: Esc changed the sketch"));
        }
        // One undo takes the whole shape with its constraints.
        h.app.run("document.undo", json!({})).unwrap();
        h.frame(vec![]);
        if census(&h) != before {
            problems.push(format!("{what}: one undo left {:?}", census(&h)));
        }
        // A half-drawn shape goes with Esc, the tool with it.
        if sc.clicks.len() > 1 {
            run_action(&mut h.app, entry.action);
            h.frame(vec![]);
            let (x, y) = sc.clicks[0];
            h.click(v(x, y));
            let mid = h.undo_depth();
            h.key(Key::Escape);
            if census(&h) != before || h.undo_depth() != mid {
                problems.push(format!("{what}: Esc after one click changed the sketch"));
            }
            if h.app.sketch.tool != SketchTool::Select {
                problems.push(format!("{what}: Esc mid-shape left the tool on"));
            }
        }
    }
    assert!(checked >= 24, "only {checked} entries checked");
    assert!(
        problems.is_empty(),
        "{} CREATE entries misbehave:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn the_text_entry_opens_its_dialog_and_ok_makes_one_undo_step() {
    let mut h = Harness::new();
    run_action(&mut h.app, crate::ui::TEXT.action);
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(h.app.sketch.tool, SketchTool::Text);
    assert!(h.app.sketch.text.is_some(), "the Text dialog");
    let depth = h.undo_depth();
    h.click(v(20.0, 20.0));
    h.click(v(80.0, 40.0));
    h.app.sketch.text.as_mut().unwrap().content = "Cad".into();
    h.frame(vec![]);
    h.click_text("OK");
    assert_eq!(h.sk().texts.len(), 1);
    assert_eq!(
        h.undo_depth(),
        depth + 1,
        "text, frame and parameter at once"
    );
    h.app.run("document.undo", json!({})).unwrap();
    h.frame(vec![]);
    assert!(h.sk().texts.is_empty());
    assert!(h.no_user_entities(), "the frame went with it");
    // Cancel leaves nothing.
    run_action(&mut h.app, crate::ui::TEXT.action);
    h.frame(vec![]);
    h.frame(vec![]);
    h.click(v(20.0, 20.0));
    h.click_text("Cancel");
    assert!(h.no_user_entities());
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
}

#[test]
fn the_shortcut_keys_of_the_create_area_start_their_tools() {
    use crate::sketch_tools::{CircleMode, LineMode, RectangleMode};
    let mut h = Harness::new();
    for (key, tool) in [
        (Key::L, SketchTool::Line(LineMode::TwoPoint)),
        (Key::R, SketchTool::Rectangle(RectangleMode::TwoPoint)),
        (Key::C, SketchTool::Circle(CircleMode::CenterDiameter)),
        (Key::P, SketchTool::Project(ProjectMode::Project)),
        (Key::D, SketchTool::Dimension),
    ] {
        h.key(Key::Escape);
        h.key(key);
        assert_eq!(h.app.sketch.tool, tool, "{key:?}");
    }
    // Point has no key: P is Project.
    let point_keys: Vec<&str> = entries(crate::ui::CREATE_MENU)
        .iter()
        .filter(|e| e.name == "Point")
        .map(|e| e.key)
        .collect();
    assert_eq!(point_keys, vec![""]);
}

/// Screen position of a world point.
fn screen(h: &Harness, w: DVec3) -> Pos2 {
    let (px, _) = h.app.camera.project(w).expect("in front of the camera");
    Pos2::new(
        h.rect.min.x + px.x as f32 / h.ppp,
        h.rect.min.y + px.y as f32 / h.ppp,
    )
}

#[test]
fn the_project_family_projects_an_edge_in_one_undo_step() {
    for entry in crate::ui::PROJECT.iter().take(3) {
        let Action::Tool(tool) = entry.action else {
            panic!("{}: not a tool", entry.name);
        };
        // A box straddling the sketch plane (z from -5 to 5): its top edges
        // project and the plane cuts it. Include takes only geometry in the
        // plane (no 3D sketches yet), so it gets a box hanging below the
        // plane, whose top edges lie in it and are nearest to the camera.
        let z0 = if tool == SketchTool::Project(ProjectMode::Include) {
            -10.0
        } else {
            -5.0
        };
        let mut h = Harness::new();
        let r = h
            .app
            .run(
                "model.box",
                json!({"corner": [0, 0, z0], "size": [20, 10, 10]}),
            )
            .unwrap();
        let id = r["feature"]["id"].as_u64().unwrap();
        h.app
            .run("feature.move", json!({"id": id, "index": 0}))
            .unwrap();
        h.app.sync_scene();
        crate::sketch_refsnap::refresh(&mut h.app);
        h.frame(vec![]);
        run_action(&mut h.app, entry.action);
        h.frame(vec![]);
        h.frame(vec![]);
        assert_eq!(h.app.sketch.tool, tool, "{}", entry.name);
        assert!(
            h.shows("OK") && h.shows("Cancel"),
            "{}: {:?}",
            entry.name,
            h.texts
        );
        // Project: a top edge; Intersect: the body (Selection Filter
        // Bodies) the sketch plane cuts; Include: a bottom edge lying in
        // the sketch plane.
        let at = match tool {
            SketchTool::Project(ProjectMode::Project) => DVec3::new(10.0, 0.0, 5.0),
            SketchTool::Project(ProjectMode::Intersect) => {
                h.click_text("Specified Entities");
                h.click_text("Bodies");
                DVec3::new(10.0, 5.0, 5.0)
            }
            _ => DVec3::new(10.0, 0.0, 0.0),
        };
        let p = screen(&h, at);
        h.time += 0.6;
        h.frame(vec![Event::PointerMoved(p)]);
        h.button(p, true);
        h.button(p, false);
        h.frame(vec![]);
        let depth = h.undo_depth();
        h.click_text("OK");
        let curves = h.sk().curves().count();
        assert!(
            curves >= 1,
            "{}: nothing came in ({})",
            entry.name,
            h.app.status
        );
        assert_eq!(h.undo_depth(), depth + 1, "{}", entry.name);
        h.app.run("document.undo", json!({})).unwrap();
        h.frame(vec![]);
        assert_eq!(h.sk().curves().count(), 0, "{}: undo", entry.name);
    }
}

#[test]
fn sketch_entering_and_leaving_through_the_application() {
    // Create Sketch from the SOLID ribbon: the plane pick, then the sketch.
    let (mut hl, mut app) = crate::headless::new_app(1.0);
    crate::ui::run_action(&mut app, crate::ui_design::CREATE_SKETCH.action);
    hl.settle(&mut app, 1);
    assert!(app.plane_pick.is_some(), "{}", app.status);
    app.finish_plane_pick(app.plane_pick.unwrap(), cad_doc::PlaneRef::XY);
    hl.settle(&mut app, 2);
    let sk = app.session.active_sketch.expect("a sketch is active");
    assert_eq!(app.sketch.tool, SketchTool::Select);
    // Finish Sketch: back to the model, the camera where it is.
    let eye = app.camera.eye();
    app.run("sketch.finish", json!({})).unwrap();
    hl.settle(&mut app, 2);
    assert!(app.session.active_sketch.is_none());
    assert!((app.camera.eye() - eye).length() < 1e-9);
    // Edit Sketch again.
    app.run("sketch.activate", json!({"id": sk.0})).unwrap();
    hl.settle(&mut app, 2);
    assert_eq!(app.session.active_sketch, Some(sk));
    // A drawing key with no sketch asks for a plane first, then the tool.
    app.run("sketch.finish", json!({})).unwrap();
    hl.settle(&mut app, 1);
    let key = |pressed| Event::Key {
        key: Key::L,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    hl.app_frame_with(&mut app, vec![key(true), key(false)]);
    hl.settle(&mut app, 1);
    assert!(
        app.plane_pick.is_some(),
        "L asks for a plane: {}",
        app.status
    );
    app.finish_plane_pick(app.plane_pick.unwrap(), cad_doc::PlaneRef::YZ);
    hl.settle(&mut app, 2);
    assert_eq!(
        app.sketch.tool,
        SketchTool::Line(crate::sketch_tools::LineMode::TwoPoint)
    );
    assert_ne!(app.session.active_sketch, Some(sk), "a new sketch");
    let _ = Vec2::ZERO;
}

#[test]
fn redefine_sketch_plane_moves_the_sketch_and_refuses_a_later_face() {
    let (mut hl, mut app) = crate::headless::new_app(1.0);
    app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    let sk = app.session.active_sketch.unwrap();
    app.run("sketch.circle", json!({"center": [10, 10], "radius": 2}))
        .unwrap();
    let r = app
        .run("model.extrude", json!({"distance": 3, "sketch": sk.0}))
        .unwrap();
    let body = cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap();
    hl.settle(&mut app, 2);
    // The browser's right-click entry starts a plane pick for the sketch.
    app.begin_plane_pick(crate::app::PlanePick::RedefineSketch(sk));
    assert_eq!(
        app.plane_pick,
        Some(crate::app::PlanePick::RedefineSketch(sk))
    );
    assert!(
        app.status.contains("Redefine Sketch Plane"),
        "{}",
        app.status
    );
    let depth = app.session.document.undo_depth();
    app.finish_plane_pick(
        crate::app::PlanePick::RedefineSketch(sk),
        cad_doc::PlaneRef::YZ,
    );
    hl.settle(&mut app, 1);
    assert_eq!(
        app.session.document.undo_depth(),
        depth + 1,
        "{}",
        app.status
    );
    // The cylinder now stands on YZ: 3 long along X (the box is padded by
    // a few micrometres).
    let b = app.session.document.body(body).unwrap().clone();
    let bb = b.bbox();
    assert!((bb.max.x - bb.min.x - 3.0).abs() < 1e-2, "{bb:?}");
    // A face of the cylinder comes after the sketch: refused, undone.
    let (_, top) = b
        .faces
        .iter()
        .find(|(_, f)| matches!(f.surface, cad_geom::Surface::Plane(_)))
        .unwrap();
    let face = cad_doc::PlaneRef::Face {
        body: cad_doc::BodyRef(body),
        name: top.name,
        hint: None,
    };
    let depth = app.session.document.undo_depth();
    app.finish_plane_pick(crate::app::PlanePick::RedefineSketch(sk), face);
    hl.settle(&mut app, 1);
    // The command refused it (cad-api, so MCP refuses it too) and the
    // status bar says why.
    assert!(
        app.status.contains("Redefine Sketch Plane")
            && app.status.contains("later in the timeline"),
        "{}",
        app.status
    );
    assert_eq!(app.session.document.undo_depth(), depth);
    assert_ne!(
        app.session.document.status(sk),
        cad_doc::FeatureStatus::Error
    );
    // Redo has nothing to bring back (the GUI used to apply the edit and
    // undo it, leaving it on the redo stack for Ctrl+Y).
    assert!(!app.session.document.can_redo());
    let _ = app.run("document.redo", json!({}));
    hl.settle(&mut app, 1);
    assert_ne!(
        app.session.document.status(sk),
        cad_doc::FeatureStatus::Error
    );
    let bb = app.session.document.body(body).unwrap().bbox();
    assert!((bb.max.x - bb.min.x - 3.0).abs() < 1e-2, "{bb:?}");
}

/// Redefine Sketch Plane chosen from the browser's right-click menu while
/// the sketch is being edited: the pick happens outside the sketch, and the
/// sketch is entered again when the pick is cancelled with Esc, and when a
/// plane is picked.
#[test]
fn redefine_sketch_plane_from_inside_the_sketch_comes_back_to_it() {
    use crate::headless::{pointer_button, pointer_move};
    let (mut hl, mut app) = crate::headless::new_app(1.0);
    app.run("sketch.create", json!({"plane": "XY"})).unwrap();
    let sk = app.session.active_sketch.unwrap();
    app.run(
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [20, 10]}),
    )
    .unwrap();
    app.enter_sketch_view();
    hl.settle(&mut app, 25);
    let secondary = |p: Pos2, pressed: bool| Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let open_menu = |hl: &mut crate::headless::Headless, app: &mut crate::app::CadApp| {
        hl.settle(app, 25);
        let row = crate::ui::marked(&hl.ctx, ("row", format!("sketch:{}", sk.0)))
            .expect("the sketch's browser row")
            .center();
        hl.app_frame_with(app, vec![pointer_move(row.x, row.y)]);
        hl.app_frame_with(app, vec![secondary(row, true)]);
        hl.app_frame_with(app, vec![secondary(row, false)]);
        hl.settle(app, 3);
        let entry = hl
            .app_texts_with(app, vec![])
            .into_iter()
            .find(|t| t.text == "Redefine Sketch Plane")
            .map(|t| t.rect.center())
            .expect("Redefine Sketch Plane in the menu");
        hl.app_frame_with(app, vec![pointer_move(entry.x, entry.y)]);
        hl.app_frame_with(app, vec![pointer_button(entry.x, entry.y, true)]);
        hl.app_frame_with(app, vec![pointer_button(entry.x, entry.y, false)]);
        hl.settle(app, 2);
    };
    open_menu(&mut hl, &mut app);
    assert_eq!(
        app.plane_pick,
        Some(crate::app::PlanePick::RedefineSketch(sk)),
        "{}",
        app.status
    );
    assert_eq!(app.session.active_sketch, None, "picked outside the sketch");
    // Esc cancels the pick: back in the sketch, nothing changed.
    let depth = app.session.document.undo_depth();
    app.escape();
    hl.settle(&mut app, 2);
    assert_eq!(app.plane_pick, None);
    assert_eq!(app.session.active_sketch, Some(sk), "{}", app.status);
    assert_eq!(app.session.document.undo_depth(), depth);
    // Again, and YZ picked: the sketch is on YZ and being edited again.
    open_menu(&mut hl, &mut app);
    app.finish_plane_pick(
        crate::app::PlanePick::RedefineSketch(sk),
        cad_doc::PlaneRef::YZ,
    );
    hl.settle(&mut app, 2);
    assert_eq!(app.session.active_sketch, Some(sk), "{}", app.status);
    assert!(app.status.contains("on the new plane"), "{}", app.status);
    assert_eq!(
        app.session.document.undo_depth(),
        depth + 1,
        "one undo step"
    );
    let f = app.session.document.sketch(sk).unwrap();
    assert_eq!(f.plane, cad_doc::PlaneRef::YZ);
}

/// The status line says what the frame under the cursor shows (it used to
/// be set before the tool handled the frame, so it lagged one frame
/// behind): the ellipse's note about its third point goes in the very frame
/// the cursor leaves the major axis, and comes back in the frame it returns.
#[test]
fn the_status_line_follows_the_cursor_in_the_same_frame() {
    let mut h = Harness::new();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Ellipse);
    h.click(Vec2::new(0.0, 0.0));
    h.click(Vec2::new(40.0, 0.0));
    h.move_to(Vec2::new(20.0, 0.0));
    assert!(h.app.sketch.draft.note.is_some());
    assert!(
        h.app.status.contains("off the major axis"),
        "{}",
        h.app.status
    );
    // One frame off the axis.
    h.move_to(Vec2::new(20.0, 12.0));
    assert!(h.app.sketch.draft.note.is_none());
    assert!(
        !h.app.status.contains("off the major axis"),
        "{}",
        h.app.status
    );
    assert!(h.app.status.starts_with("Step 3/3"), "{}", h.app.status);
    // One frame back on it.
    h.move_to(Vec2::new(25.0, 0.0));
    assert!(
        h.app.status.contains("off the major axis"),
        "{}",
        h.app.status
    );
    // The step counter moves on in the frame of the click.
    h.tool(SketchTool::Rectangle(
        crate::sketch_tools::RectangleMode::TwoPoint,
    ));
    assert!(h.app.status.starts_with("Step 1/2"), "{}", h.app.status);
    h.click(Vec2::new(60.0, 10.0));
    assert!(h.app.status.starts_with("Step 2/2"), "{}", h.app.status);
}
