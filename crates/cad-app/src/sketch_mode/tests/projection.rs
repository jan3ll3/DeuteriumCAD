//! Project / Include through the dialog, Auto project edges on reference,
//! the colours of the entity states and the Shift / Ctrl pick modifiers,
//! driven through the headless harness.

use super::harness::*;
use crate::sketch_mode::colors::{self, SketchStates, State};
use crate::sketch_mode::project::{Filter, Pick};
use crate::sketch_mode::{self, ProjectMode, SketchTool};
use crate::sketch_snap::SnapKind;
use cad_doc::ProjectionSource;
use cad_math::{DVec3, Vec2};
use cad_sketch::{ConstraintKind, EntityId};
use egui::epaint::ColorMode;
use egui::{Color32, Event, Key, Modifiers, Pos2, Rect, Shape};
use serde_json::json;

/// Gathers the reference geometry (the full application does it every
/// frame; the harness does not).
fn refresh(h: &mut Harness) {
    h.app.sync_scene();
    crate::sketch_refsnap::refresh(&mut h.app);
}

/// The harness with a box `corner` + `size` placed before its sketch in the
/// timeline, so the sketch can project it.
fn with_box(corner: [f64; 3], size: [f64; 3]) -> Harness {
    let mut h = Harness::new();
    let r = h
        .app
        .run("model.box", json!({"corner": corner, "size": size}))
        .unwrap();
    let id = r["feature"]["id"].as_u64().unwrap();
    h.app
        .run("feature.move", json!({"id": id, "index": 0}))
        .unwrap();
    assert_eq!(h.app.session.active_sketch, Some(h.sketch));
    refresh(&mut h);
    h.frame(vec![]);
    h
}

/// A box 0..20 × 0..10 × 0..5 before the sketch.
fn box_harness() -> Harness {
    with_box([0.0, 0.0, 0.0], [20.0, 10.0, 5.0])
}

/// Screen position of a world point.
fn screen(h: &Harness, w: DVec3) -> Pos2 {
    let (px, _) = h.app.camera.project(w).expect("in front of the camera");
    Pos2::new(
        h.rect.min.x + px.x as f32 / h.ppp,
        h.rect.min.y + px.y as f32 / h.ppp,
    )
}

/// A click at a screen position, far in time from the last one.
fn click_at(h: &mut Harness, p: Pos2) {
    h.time += 0.6;
    h.frame(vec![Event::PointerMoved(p)]);
    h.button(p, true);
    h.button(p, false);
    h.frame(vec![]);
}

/// The projections the sketch records.
fn projections(h: &Harness) -> Vec<cad_doc::Projection> {
    h.app
        .session
        .document
        .sketch(h.sketch)
        .unwrap()
        .projections
        .clone()
}

/// The points that are not reference geometry, with their positions.
fn user_points(h: &Harness) -> Vec<(EntityId, Vec2)> {
    h.sk()
        .points()
        .filter(|(id, _)| !h.sk().is_reference(*id))
        .collect()
}

/// The reference lines of the sketch with their end positions.
fn reference_lines(h: &Harness) -> Vec<(EntityId, Vec2, Vec2)> {
    h.lines()
        .into_iter()
        .filter(|(id, ..)| h.sk().is_reference(*id))
        .collect()
}

fn joins(a: Vec2, b: Vec2, p: Vec2, q: Vec2) -> bool {
    (close(a, p) && close(b, q)) || (close(a, q) && close(b, p))
}

fn dialog_picks(h: &Harness) -> Vec<Pick> {
    h.app
        .sketch
        .project
        .dialog
        .as_ref()
        .map(|d| d.picks.clone())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------
// The dialog
// ---------------------------------------------------------------------

#[test]
fn p_opens_the_project_dialog_and_ok_projects_a_picked_edge() {
    let mut h = box_harness();
    h.key(Key::P);
    assert_eq!(h.app.sketch.tool, SketchTool::Project(ProjectMode::Project));
    for t in [
        "Project",
        "Geometry",
        "Selection Filter",
        "Specified Entities",
        "Projection Link",
        "OK",
        "Cancel",
    ] {
        assert!(h.shows(t), "{t} missing from {:?}", h.texts);
    }
    // The front top edge, away from its corners: highlighted under the
    // cursor, picked by a click.
    let at = screen(&h, DVec3::new(10.0, 0.0, 5.0));
    h.frame(vec![Event::PointerMoved(at)]);
    let hover = h
        .app
        .sketch
        .project
        .hover
        .expect("an edge under the cursor");
    assert!(matches!(hover, Pick::Edge { .. }), "{hover:?}");
    click_at(&mut h, at);
    assert_eq!(dialog_picks(&h), vec![hover]);
    assert!(h.shows("1 selected"), "{:?}", h.texts);
    // A second click on it removes it again, a third picks it.
    click_at(&mut h, at);
    assert!(dialog_picks(&h).is_empty());
    click_at(&mut h, at);
    let depth = h.undo_depth();
    h.click_text("OK");
    // The dialog closes with the tool; one linked (reference) line along
    // the edge, recorded as a projection, in one undo step.
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert!(h.app.sketch.project.dialog.is_none());
    let lines = reference_lines(&h);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(joins(lines[0].1, lines[0].2, v(0.0, 0.0), v(20.0, 0.0)));
    let p = projections(&h);
    assert_eq!(p.len(), 1);
    assert!(matches!(p[0].source, ProjectionSource::Edge { .. }));
    assert_eq!(h.undo_depth(), depth + 1);
    // Enter applies the dialog too: a vertex this time.
    h.key(Key::P);
    let corner = screen(&h, DVec3::new(20.0, 10.0, 5.0)) + egui::vec2(2.0, 1.0);
    h.frame(vec![Event::PointerMoved(corner)]);
    assert!(matches!(
        h.app.sketch.project.hover,
        Some(Pick::Vertex { .. })
    ));
    click_at(&mut h, corner);
    h.key(Key::Enter);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    let p = projections(&h);
    assert_eq!(p.len(), 2);
    assert!(matches!(p[1].source, ProjectionSource::Vertex { .. }));
    assert!(close(h.sk().point(p[1].entity).unwrap(), v(20.0, 10.0)));
}

#[test]
fn without_projection_link_the_result_is_ordinary_geometry() {
    let mut h = box_harness();
    h.tool(SketchTool::Project(ProjectMode::Project));
    let at = screen(&h, DVec3::new(20.0, 5.0, 5.0));
    click_at(&mut h, at);
    assert_eq!(dialog_picks(&h).len(), 1);
    h.click_text("Projection Link");
    assert!(!h.app.sketch.project.dialog.as_ref().unwrap().link);
    let depth = h.undo_depth();
    h.click_text("OK");
    assert_eq!(
        h.undo_depth(),
        depth + 1,
        "projection and unlinking together"
    );
    assert!(projections(&h).is_empty());
    let lines = h.lines();
    assert_eq!(lines.len(), 1);
    assert!(!h.sk().is_reference(lines[0].0), "not linked");
    assert!(joins(lines[0].1, lines[0].2, v(20.0, 0.0), v(20.0, 10.0)));
    // Cancel (and Esc) close the dialog without projecting.
    h.tool(SketchTool::Project(ProjectMode::Project));
    click_at(&mut h, at);
    h.click_text("Cancel");
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    h.tool(SketchTool::Project(ProjectMode::Include));
    assert!(h.shows("Include 3D Geometry"));
    assert!(!h.shows("Selection Filter"), "Include has no filter");
    h.key(Key::Escape);
    assert_eq!(h.app.sketch.tool, SketchTool::Select);
    assert!(projections(&h).is_empty() && h.lines().len() == 1);
}

#[test]
fn intersect_with_the_bodies_filter_sections_a_body() {
    // A box from z = -5 to 5: the sketch plane cuts it.
    let mut h = with_box([0.0, 0.0, -5.0], [20.0, 10.0, 10.0]);
    h.tool(SketchTool::Project(ProjectMode::Intersect));
    // (A new window shows from its second frame.)
    h.frame(vec![]);
    assert!(h.shows("Intersect"));
    // Faces only with Specified Entities: over the top face, the face.
    let inside = screen(&h, DVec3::new(10.0, 5.0, 5.0));
    h.frame(vec![Event::PointerMoved(inside)]);
    assert!(
        matches!(h.app.sketch.project.hover, Some(Pick::Face { .. })),
        "{:?}",
        h.app.sketch.project.hover
    );
    // Bodies from the Selection Filter.
    h.click_text("Specified Entities");
    h.click_text("Bodies");
    assert_eq!(
        h.app.sketch.project.dialog.as_ref().unwrap().filter,
        Filter::Bodies
    );
    click_at(&mut h, inside);
    assert!(matches!(dialog_picks(&h)[..], [Pick::Body(_)]));
    h.click_text("OK");
    let lines = reference_lines(&h);
    assert_eq!(lines.len(), 4, "{lines:?}");
    let solved = h.app.session.document.solved_sketch(h.sketch).unwrap();
    assert_eq!(solved.profiles.len(), 1);
    assert!((solved.profiles[0].area - 200.0).abs() < 1e-6);
    assert!(
        projections(&h)
            .iter()
            .all(|p| matches!(p.source, ProjectionSource::Intersect { .. }))
    );
}

#[test]
fn project_with_the_bodies_filter_takes_the_outline() {
    let mut h = box_harness();
    h.tool(SketchTool::Project(ProjectMode::Project));
    h.frame(vec![]);
    h.click_text("Specified Entities");
    h.click_text("Bodies");
    let inside = screen(&h, DVec3::new(10.0, 5.0, 5.0));
    click_at(&mut h, inside);
    h.click_text("OK");
    // Top and bottom edges fall on each other: the four sides once.
    assert_eq!(reference_lines(&h).len(), 4);
    let solved = h.app.session.document.solved_sketch(h.sketch).unwrap();
    assert_eq!(solved.profiles.len(), 1);
}

// ---------------------------------------------------------------------
// Auto project edges on reference
// ---------------------------------------------------------------------

#[test]
fn a_pick_on_a_model_corner_projects_it_and_ties_the_point_to_it() {
    let mut h = box_harness();
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Point);
    let near = screen(&h, DVec3::new(20.0, 10.0, 0.0)) + egui::vec2(3.0, 2.0);
    h.frame(vec![Event::PointerMoved(near)]);
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!((c.kind, c.pos), (Some(SnapKind::RefPoint), v(20.0, 10.0)));
    let depth = h.undo_depth();
    click_at(&mut h, near);
    // The corner is projected (a linked point) and the new point is
    // coincident with it; one undo step for both.
    let p = projections(&h);
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(matches!(p[0].source, ProjectionSource::Vertex { .. }));
    let projected = p[0].entity;
    let pts = user_points(&h);
    assert_eq!(pts.len(), 1);
    assert!(close(pts[0].1, v(20.0, 10.0)));
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Coincident(pts[0].0, projected)),
        "{:?}",
        h.kinds()
    );
    assert_eq!(h.undo_depth(), depth + 1);
    assert!(h.app.session.document.undo());
    h.app.session.regenerate();
    assert!(projections(&h).is_empty() && user_points(&h).is_empty());
    assert!(h.app.session.document.redo());
    h.app.session.regenerate();
    // A line ending on an edge: the edge is projected and the end lies on
    // it.
    h.tool(SketchTool::Line(Default::default()));
    h.click(v(45.0, 30.0));
    let on_edge = screen(&h, DVec3::new(6.0, 0.0, 0.0)) + egui::vec2(0.0, 2.0);
    h.frame(vec![Event::PointerMoved(on_edge)]);
    assert_eq!(
        h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
        Some(SnapKind::RefCurve)
    );
    click_at(&mut h, on_edge);
    let p = projections(&h);
    assert_eq!(p.len(), 2);
    assert!(matches!(p[1].source, ProjectionSource::Edge { .. }));
    let edge_line = p[1].entity;
    let (line, _, end) = h
        .lines()
        .into_iter()
        .find(|(id, ..)| !h.sk().is_reference(*id))
        .unwrap();
    assert!((end.y).abs() < 1e-6, "the end is on the edge: {end:?}");
    let (_, end_point) = h.sk().endpoints(line).unwrap();
    assert!(
        h.kinds()
            .contains(&ConstraintKind::PointOnCurve(end_point, edge_line)),
        "{:?}",
        h.kinds()
    );
    h.key(Key::Escape);
    // The same corner again: its projection is in the sketch now, nothing
    // new is projected.
    h.tool(SketchTool::Point);
    click_at(&mut h, near);
    assert_eq!(projections(&h).len(), 2);
    assert_eq!(user_points(&h).len(), 4, "two points, two line ends");
    // With Auto project edges on reference off, a pick on another corner
    // places a plain point.
    h.app.sketch.options.snaps.auto_project = false;
    let other = screen(&h, DVec3::new(0.0, 10.0, 0.0)) + egui::vec2(-3.0, 2.0);
    h.frame(vec![Event::PointerMoved(other)]);
    assert_eq!(
        h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
        Some(SnapKind::RefPoint)
    );
    let before = h.kinds().len();
    click_at(&mut h, other);
    assert_eq!(projections(&h).len(), 2);
    assert_eq!(h.kinds().len(), before, "no constraint");
    assert!(user_points(&h).iter().any(|(_, p)| close(*p, v(0.0, 10.0))));
}

#[test]
fn on_a_face_a_pick_on_its_own_edge_projects_that_edge() {
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "model.box",
            json!({"corner": [0.0, 0.0, 0.0], "size": [20.0, 10.0, 5.0]}),
        )
        .unwrap();
    let body = r["feature"]["created"][0].as_str().unwrap().to_string();
    let faces = h.app.run("body.faces", json!({"body": body})).unwrap();
    let top = faces["faces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["normal"][2].as_f64().unwrap() > 0.9)
        .map(|f| f["name"].as_str().unwrap().to_string())
        .unwrap();
    let sketch = h
        .app
        .run("sketch.create", json!({"plane": format!("{body}/{top}")}))
        .unwrap()["sketch"]
        .as_u64()
        .unwrap();
    h.sketch = cad_doc::FeatureId(sketch as u32);
    h.app.enter_sketch_view();
    refresh(&mut h);
    h.frame(vec![]);
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Point);
    // The front edge of the face the sketch lies on (the bottom edge below
    // it projects onto the same line; the one in the plane is taken).
    let on = screen(&h, DVec3::new(6.0, 0.0, 5.0)) + egui::vec2(0.0, 2.0);
    h.frame(vec![Event::PointerMoved(on)]);
    assert_eq!(
        h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
        Some(SnapKind::RefCurve)
    );
    click_at(&mut h, on);
    let p = projections(&h);
    assert_eq!(p.len(), 1, "{p:?}");
    let ProjectionSource::Edge { name, .. } = p[0].source else {
        panic!("{:?}", p[0].source)
    };
    let b = h
        .app
        .session
        .document
        .body(cad_api::parse_body_id(&json!(body)).unwrap())
        .unwrap()
        .clone();
    let edge = b.edge_by_name(name).unwrap();
    assert!(
        (b.edge_midpoint(edge).z - 5.0).abs() < 1e-9,
        "an edge of the face"
    );
    let pt = user_points(&h)[0].0;
    assert!(
        h.kinds()
            .contains(&ConstraintKind::PointOnCurve(pt, p[0].entity))
    );
}

#[test]
fn a_pick_on_another_sketchs_curve_projects_that_curve() {
    let mut h = Harness::new();
    // A circle in an earlier sketch on the same plane.
    let other = h.app.run("sketch.create", json!({"plane": "XY"})).unwrap()["sketch"]
        .as_u64()
        .unwrap();
    let circle = h
        .app
        .run(
            "sketch.circle",
            json!({"center": [30.0, 20.0], "radius": 8.0}),
        )
        .unwrap()["entities"][0]
        .as_u64()
        .unwrap();
    h.app
        .run("feature.move", json!({"id": other, "index": 0}))
        .unwrap();
    h.app
        .run("sketch.activate", json!({"id": h.sketch.0}))
        .unwrap();
    refresh(&mut h);
    h.app.sketch.options.snap_to_grid = false;
    h.tool(SketchTool::Point);
    // On the circle, away from its centre and quadrants.
    let on = v(30.0 + 8.0 * 0.6, 20.0 + 8.0 * 0.8);
    h.move_to(on + v(0.3, 0.2));
    assert_eq!(
        h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
        Some(SnapKind::RefCurve)
    );
    h.click(on + v(0.3, 0.2));
    let p = projections(&h);
    assert_eq!(p.len(), 1);
    assert_eq!(
        p[0].source,
        ProjectionSource::SketchEntity {
            sketch: cad_doc::FeatureId(other as u32),
            entity: EntityId(circle as u32)
        }
    );
    let pt = user_points(&h)[0].0;
    assert!(
        h.kinds()
            .contains(&ConstraintKind::PointOnCurve(pt, p[0].entity))
    );
    let at = h.sk().point(pt).unwrap();
    assert!((at.distance(v(30.0, 20.0)) - 8.0).abs() < 1e-6, "{at:?}");
}

// ---------------------------------------------------------------------
// Pick modifiers
// ---------------------------------------------------------------------

#[test]
fn shift_snaps_a_pick_to_the_midpoint_of_the_hovered_curve() {
    let mut h = box_harness();
    let r = h
        .app
        .run(
            "sketch.line",
            json!({"start": [-40.0, -20.0], "end": [0.0, -20.0]}),
        )
        .unwrap();
    let line = EntityId(r["entities"][0].as_u64().unwrap() as u32);
    h.tool(SketchTool::Line(Default::default()));
    h.click(v(-30.0, 20.0));
    // Near the line's end, far from its middle: with Shift, the middle.
    h.modifiers = Modifiers::SHIFT;
    h.move_to(v(-37.0, -19.7));
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!((c.kind, c.pos), (Some(SnapKind::Midpoint), v(-20.0, -20.0)));
    h.click(v(-37.0, -19.7));
    let new = h.lines().into_iter().find(|(id, ..)| *id != line).unwrap();
    assert!(close(new.2, v(-20.0, -20.0)), "{new:?}");
    let (_, end) = h.sk().endpoints(new.0).unwrap();
    assert!(h.kinds().contains(&ConstraintKind::Midpoint(end, line)));
    // Over a model edge: its midpoint, projected and held there. (Esc ended
    // the tool; it starts again for a new line.)
    h.key(Key::Escape);
    h.tool(SketchTool::Line(Default::default()));
    h.app.sketch.options.snap_to_grid = false;
    h.click(v(45.0, 30.0));
    let near_end = screen(&h, DVec3::new(2.0, 0.0, 0.0)) + egui::vec2(0.0, 2.0);
    h.frame(vec![Event::PointerMoved(near_end)]);
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!((c.kind, c.pos), (Some(SnapKind::RefPoint), v(10.0, 0.0)));
    click_at(&mut h, near_end);
    let p = projections(&h);
    assert_eq!(p.len(), 1);
    let edge_line = p[0].entity;
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Midpoint(_, l) if *l == edge_line)),
        "{:?}",
        h.kinds()
    );
    // Released, the usual snap is back.
    h.modifiers = Modifiers::NONE;
    h.key(Key::Escape);
    h.tool(SketchTool::Line(Default::default()));
    h.move_to(v(-37.0, -19.7));
    assert_eq!(
        h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
        Some(SnapKind::OnCurve)
    );
}

#[test]
fn ctrl_places_a_pick_exactly_at_the_cursor() {
    let mut h = Harness::new();
    h.app
        .run("sketch.point", json!({"at": [20.0, 20.0]}))
        .unwrap();
    h.app
        .run(
            "sketch.line",
            json!({"start": [-40.0, -20.0], "end": [0.0, -20.0]}),
        )
        .unwrap();
    h.tool(SketchTool::Point);
    let near = v(20.4, 20.3);
    h.move_to(near);
    assert_eq!(
        h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
        Some(SnapKind::Point),
        "without Ctrl the point attracts the cursor"
    );
    h.modifiers = Modifiers::COMMAND;
    h.move_to(near);
    let c = h.app.sketch.cursor.clone().unwrap();
    assert_eq!(c.kind, None, "no snap, not even to the grid");
    assert!(close(c.pos, h.uv(h.pos(near))));
    let before = h.kinds().len();
    h.click(near);
    let pts = user_points(&h);
    let placed = pts
        .iter()
        .find(|(_, p)| !close(*p, v(20.0, 20.0)) && p.y > 0.0)
        .expect("a new point");
    assert!(placed.1.distance(near) < 1e-3, "{placed:?}");
    assert_eq!(h.kinds().len(), before, "no automatic constraint");
    // A line ending near another line's midpoint: no midpoint, no
    // horizontal or vertical, no coincidence.
    h.tool(SketchTool::Line(Default::default()));
    h.click(v(-10.0, 30.0));
    h.click(v(-20.4, -19.6));
    assert_eq!(h.kinds().len(), before, "{:?}", h.kinds());
    h.modifiers = Modifiers::NONE;
    h.key(Key::Escape);
    h.tool(SketchTool::Line(Default::default()));
    h.move_to(near);
    assert_eq!(
        h.app.sketch.cursor.as_ref().and_then(|c| c.kind),
        Some(SnapKind::Point),
        "released, snapping is back"
    );
}

// ---------------------------------------------------------------------
// Pictures
// ---------------------------------------------------------------------

/// Dumps pictures of the Project dialog with a picked edge and a hovered
/// face, and of a sketch whose entities are in every state, when
/// `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_projection() {
    use crate::headless;
    let Some(dir) = headless::output_dir() else {
        return;
    };
    for ppp in [1.0f32, 1.5] {
        let (mut h, mut app) = headless::new_app(ppp);
        app.run(
            "model.box",
            json!({"corner": [0.0, 0.0, 0.0], "size": [40.0, 25.0, 10.0]}),
        )
        .unwrap();
        headless::enter_sketch(&mut h, &mut app);
        let to_screen = |app: &crate::app::CadApp, w: DVec3| {
            let (px, _) = app.camera.project(w).unwrap();
            let r = app.viewport_rect;
            Pos2::new(r.min.x + px.x as f32 / ppp, r.min.y + px.y as f32 / ppp)
        };
        let frames = |h: &mut headless::Headless, app: &mut crate::app::CadApp, p: Pos2| {
            for _ in 0..3 {
                h.app_frame_with(app, vec![headless::pointer_move(p.x, p.y)]);
            }
        };
        // Entities in every state.
        for (cmd, args) in [
            (
                "sketch.line",
                json!({"start": [-40.0, 30.0], "end": [-15.0, 40.0]}),
            ),
            (
                "sketch.circle",
                json!({"center": [60.0, 10.0], "radius": 6.0}),
            ),
            (
                "sketch.rectangle",
                json!({"corner1": [-40.0, -10.0], "corner2": [-15.0, 10.0]}),
            ),
        ] {
            app.run(cmd, args).unwrap();
        }
        let circle = app
            .sketch_ref()
            .unwrap()
            .entities
            .iter()
            .find(|(_, e)| matches!(e, cad_sketch::Entity::Circle { .. }))
            .map(|(id, _)| id.0)
            .unwrap();
        app.run(
            "sketch.constrain",
            json!({"kind": "fix", "entities": [circle]}),
        )
        .unwrap();
        // Project: one edge picked, the cursor over the top face.
        app.sketch
            .set_tool(SketchTool::Project(ProjectMode::Project));
        let edge = to_screen(&app, DVec3::new(20.0, 0.0, 10.0));
        frames(&mut h, &mut app, edge);
        h.app_frame_with(
            &mut app,
            vec![headless::pointer_button(edge.x, edge.y, true)],
        );
        h.app_frame_with(
            &mut app,
            vec![headless::pointer_button(edge.x, edge.y, false)],
        );
        let face = to_screen(&app, DVec3::new(25.0, 15.0, 10.0));
        frames(&mut h, &mut app, face);
        let img = h.app_frame_with(&mut app, vec![headless::pointer_move(face.x, face.y)]);
        img.save_png(&dir.join(format!("project-dialog@{ppp}.png")), 1);
        // The dialog's OK, then the colours (the cursor out of the way).
        app.sketch.project.dialog.as_mut().unwrap().link = true;
        assert!(crate::sketch_mode::project::accept(&mut app));
        let away = to_screen(&app, DVec3::new(-80.0, -40.0, 0.0));
        frames(&mut h, &mut app, away);
        let img = h.app_frame(&mut app);
        let c = to_screen(&app, DVec3::new(10.0, 15.0, 0.0));
        let (w, hh) = (560.0, 300.0);
        let px = |v: f32| (v * ppp).max(0.0) as usize;
        img.crop(px(c.x - w / 2.0), px(c.y - hh / 2.0), px(w), px(hh))
            .save_png(&dir.join(format!("sketch-colours@{ppp}.png")), 1);
    }
}

// ---------------------------------------------------------------------
// Colours
// ---------------------------------------------------------------------

/// Polylines and filled rectangles (point markers) one pass of the sketch
/// overlay paints, with their colours.
type Painted = (Vec<(Color32, Vec<Pos2>)>, Vec<(Color32, Rect)>);

fn painted(h: &mut Harness) -> Painted {
    fn walk(s: &Shape, out: &mut Painted) {
        match s {
            Shape::Vec(v) => v.iter().for_each(|x| walk(x, out)),
            Shape::Path(p) => {
                if let ColorMode::Solid(c) = p.stroke.color {
                    out.0.push((c, p.points.clone()));
                }
            }
            Shape::LineSegment { points, stroke } => out.0.push((stroke.color, points.to_vec())),
            Shape::Rect(r) => out.1.push((r.fill, r.rect)),
            _ => {}
        }
    }
    let ctx = h.ctx.clone();
    h.time += 0.03;
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(W, H))),
        time: Some(h.time),
        ..Default::default()
    };
    let app = &mut h.app;
    let out = ctx.run_ui(raw, |ui| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let (r, _) = ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
                let painter = ui.painter().with_clip_rect(r);
                sketch_mode::draw(app, &ctx, &painter, r, ctx.pixels_per_point());
            });
    });
    let mut p = (Vec::new(), Vec::new());
    for s in &out.shapes {
        walk(&s.shape, &mut p);
    }
    p
}

/// The colours of the strokes painted through screen position `at`.
fn colors_at(p: &Painted, at: Pos2) -> Vec<Color32> {
    p.0.iter()
        .filter(|(_, pts)| {
            pts.windows(2).any(|w| {
                let (d, _) = crate::pick::point_segment_distance(
                    cad_math::DVec2::new(at.x as f64, at.y as f64),
                    cad_math::DVec2::new(w[0].x as f64, w[0].y as f64),
                    cad_math::DVec2::new(w[1].x as f64, w[1].y as f64),
                );
                d < 1.0
            })
        })
        .map(|(c, _)| *c)
        .collect()
}

/// The fills of the point markers painted at screen position `at`.
fn markers_at(p: &Painted, at: Pos2) -> Vec<Color32> {
    p.1.iter()
        .filter(|(_, r)| r.contains(at) && r.width() < 12.0)
        .map(|(c, _)| *c)
        .collect()
}

fn id(v: &serde_json::Value) -> EntityId {
    EntityId(v.as_u64().unwrap() as u32)
}

#[test]
fn every_entity_is_drawn_in_the_colour_of_its_own_state() {
    let mut h = box_harness();
    let run = |h: &mut Harness, cmd: &str, args: serde_json::Value| h.app.run(cmd, args).unwrap();
    // Free.
    let free = id(&run(
        &mut h,
        "sketch.line",
        json!({"start": [-40.0, 30.0], "end": [-20.0, 40.0]}),
    )["entities"][0]);
    // Fully constrained (both ends fixed), the rest of the sketch free.
    let held = id(&run(
        &mut h,
        "sketch.line",
        json!({"start": [-40.0, -30.0], "end": [-20.0, -30.0]}),
    )["entities"][0]);
    let (h0, h1) = h.sk().endpoints(held).unwrap();
    for p in [h0, h1] {
        run(
            &mut h,
            "sketch.constrain",
            json!({"kind": "fix", "entities": [p.0]}),
        );
    }
    // Fixed as a whole.
    let fixed = id(&run(
        &mut h,
        "sketch.circle",
        json!({"center": [50.0, -30.0], "radius": 5.0}),
    )["entities"][0]);
    run(
        &mut h,
        "sketch.constrain",
        json!({"kind": "fix", "entities": [fixed.0]}),
    );
    // Construction.
    let cons = id(&run(
        &mut h,
        "sketch.line",
        json!({"start": [30.0, 30.0], "end": [50.0, 40.0]}),
    )["entities"][0]);
    run(
        &mut h,
        "sketch.construction",
        json!({"entities": [cons.0], "construction": true}),
    );
    // Projected: the box's front edge.
    let body = *h.app.session.document.bodies().keys().next().unwrap();
    let edges = run(
        &mut h,
        "body.edges",
        json!({"body": cad_api::body_id_to_string(body)}),
    );
    let front = edges["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["mid"][1].as_f64().unwrap().abs() < 1e-9 && e["mid"][2].as_f64().unwrap() > 4.9)
        .map(|e| {
            format!(
                "{}/{}",
                cad_api::body_id_to_string(body),
                e["name"].as_str().unwrap()
            )
        })
        .unwrap();
    let projected = id(&run(&mut h, "sketch.project", json!({"edges": [front]}))["entities"][0]);
    // The cursor away from everything.
    h.frame(vec![Event::PointerMoved(Pos2::new(5.0, 5.0))]);
    let solved = h
        .app
        .session
        .document
        .solved_sketch(h.sketch)
        .unwrap()
        .clone();
    let sf = h.app.session.document.sketch(h.sketch).unwrap().clone();
    let st = SketchStates::new(&solved, Some(&sf), &[]);
    let sk = &solved.sketch;
    assert_eq!(st.state(sk, free), State::Free);
    assert_eq!(st.state(sk, held), State::Constrained);
    assert_eq!(st.state(sk, fixed), State::Fixed);
    assert_eq!(st.state(sk, cons), State::Construction);
    assert_eq!(st.state(sk, projected), State::Projected);
    // And that is what is painted.
    let p = painted(&mut h);
    let mid = |h: &Harness, a: Vec2, b: Vec2| h.pos((a + b) * 0.5);
    let checks = [
        (
            mid(&h, v(-40.0, 30.0), v(-20.0, 40.0)),
            colors::SKETCH,
            "free",
        ),
        (
            mid(&h, v(-40.0, -30.0), v(-20.0, -30.0)),
            colors::SKETCH_FIXED,
            "constrained",
        ),
        (h.pos(v(55.0, -30.0)), colors::FIXED, "fixed"),
        (h.pos(v(10.0, 0.0)), colors::PROJECTED, "projected"),
    ];
    for (at, want, what) in checks {
        let got = colors_at(&p, at);
        assert!(got.contains(&want), "{what}: {got:?}");
    }
    // Construction stays dashed orange: short segments on the line.
    let c = colors_at(&p, mid(&h, v(30.0, 30.0), v(50.0, 40.0)));
    assert!(c.is_empty() || c.contains(&colors::CONSTRUCTION), "{c:?}");
    assert!(
        p.0.iter()
            .any(|(col, pts)| *col == colors::CONSTRUCTION && pts.len() == 2)
    );
    // Points: the free line's ends are white dots, the held ones (fixed)
    // green, the projected line's ends purple.
    let (f0, f1) = h.sk().endpoints(free).unwrap();
    for pt in [f0, f1] {
        let at = h.pos(h.sk().point(pt).unwrap());
        assert!(markers_at(&p, at).contains(&colors::FREE_POINT));
    }
    let at = h.pos(h.sk().point(h0).unwrap());
    assert!(markers_at(&p, at).contains(&colors::FIXED));
    let at = h.pos(v(20.0, 0.0));
    assert!(markers_at(&p, at).contains(&colors::PROJECTED));
    // The source is lost when the box goes: yellow, and the sketch warns.
    let boxf = body.feature;
    run(
        &mut h,
        "feature.suppress",
        json!({"id": boxf.0, "suppressed": true}),
    );
    let messages = h
        .app
        .session
        .document
        .result(h.sketch)
        .unwrap()
        .messages
        .clone();
    assert!(messages.iter().any(|m| m.contains("lost")), "{messages:?}");
    assert_eq!(
        colors::lost_projections(&messages),
        vec![projected],
        "{messages:?}"
    );
    let p = painted(&mut h);
    assert!(colors_at(&p, h.pos(v(10.0, 0.0))).contains(&colors::LOST));
    assert!(markers_at(&p, h.pos(v(20.0, 0.0))).contains(&colors::LOST));
}
