//! Window, freeform and paint selection in model mode, priority and
//! filters, driven through the headless application.

use super::*;
use crate::headless::{Headless, new_app, pointer_button, pointer_move};
use serde_json::json;

fn scene() -> (Headless, CadApp) {
    let (mut h, mut app) = new_app(1.0);
    app.run(
        "model.box",
        json!({"corner": [-30.0, -5.0, 0.0], "size": [10, 10, 10]}),
    )
    .unwrap();
    app.run(
        "model.box",
        json!({"corner": [20.0, -5.0, 0.0], "size": [10, 10, 10]}),
    )
    .unwrap();
    app.session.selection.clear();
    app.fit_view();
    h.settle(&mut app, 4);
    (h, app)
}

/// The screen position (points) of a model point.
fn screen(h: &Headless, app: &CadApp, p: DVec3) -> egui::Pos2 {
    let _ = h;
    let (px, _) = app.camera.project(p).unwrap();
    let r = app.viewport_rect;
    egui::pos2(r.min.x + px.x as f32, r.min.y + px.y as f32)
}

fn drag(h: &mut Headless, app: &mut CadApp, path: &[egui::Pos2]) {
    let a = path[0];
    h.app_frame_with(app, vec![pointer_move(a.x, a.y)]);
    h.app_frame_with(app, vec![pointer_button(a.x, a.y, true)]);
    for p in &path[1..] {
        h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    }
    let z = *path.last().unwrap();
    h.app_frame_with(app, vec![pointer_button(z.x, z.y, false)]);
    h.settle(app, 2);
}

/// [`drag`] with `keys` held from before the press to after the release.
fn drag_with(h: &mut Headless, app: &mut CadApp, path: &[egui::Pos2], keys: egui::Modifiers) {
    let button = |p: egui::Pos2, pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: keys,
    };
    h.settle(app, 25);
    h.app_frame_with(app, vec![egui::Event::ModifiersChanged(keys)]);
    h.app_frame_with(app, vec![pointer_move(path[0].x, path[0].y)]);
    h.app_frame_with(app, vec![button(path[0], true)]);
    for p in &path[1..] {
        h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    }
    h.app_frame_with(app, vec![button(*path.last().unwrap(), false)]);
    h.app_frame_with(
        app,
        vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)],
    );
    h.settle(app, 2);
}

/// Points from `a` to `b` in steps.
fn line(a: egui::Pos2, b: egui::Pos2, n: usize) -> Vec<egui::Pos2> {
    (0..=n).map(|i| a.lerp(b, i as f32 / n as f32)).collect()
}

#[test]
fn a_window_left_to_right_takes_what_it_encloses() {
    let (mut h, mut app) = scene();
    // Around the left box only.
    let a = screen(&h, &app, DVec3::new(-34.0, -9.0, 14.0));
    let b = screen(&h, &app, DVec3::new(-16.0, 9.0, -4.0));
    let (lo, hi) = (a.min(b), a.max(b));
    let pad = egui::vec2(30.0, 30.0);
    drag(&mut h, &mut app, &line(lo - pad, hi + pad, 6));
    assert_eq!(app.session.selection.bodies.len(), 1, "{}", app.status);
    assert!(
        app.status
            .contains("Window selection: 1 body; selected: 1 body"),
        "{}",
        app.status
    );
}

#[test]
fn a_window_right_to_left_takes_what_it_touches() {
    let (mut h, mut app) = scene();
    // A thin box over the middle of both boxes, dragged right to left.
    let l = screen(&h, &app, DVec3::new(-25.0, 0.0, 5.0));
    let r = screen(&h, &app, DVec3::new(25.0, 0.0, 5.0));
    let path = line(r + egui::vec2(0.0, 3.0), l - egui::vec2(0.0, 3.0), 6);
    drag(&mut h, &mut app, &path);
    assert_eq!(app.session.selection.bodies.len(), 2, "{}", app.status);
    // The same left to right encloses neither.
    let path = line(l - egui::vec2(0.0, 3.0), r + egui::vec2(0.0, 3.0), 6);
    drag(&mut h, &mut app, &path);
    assert!(app.session.selection.bodies.is_empty(), "{}", app.status);
}

#[test]
fn priority_and_filters_change_what_is_taken() {
    let (mut h, mut app) = scene();
    app.model_select.priority = Priority::Faces;
    let a = screen(&h, &app, DVec3::new(-34.0, -9.0, 14.0));
    let b = screen(&h, &app, DVec3::new(-16.0, 9.0, -4.0));
    let (lo, hi) = (a.min(b), a.max(b));
    let pad = egui::vec2(30.0, 30.0);
    drag(&mut h, &mut app, &line(lo - pad, hi + pad, 6));
    assert_eq!(app.session.selection.faces.len(), 6, "{}", app.status);
    assert!(app.session.selection.bodies.is_empty());
    // Faces filtered out: the next kind allowed (bodies... by order) is used.
    app.model_select.filter.faces = false;
    app.model_select.filter.bodies = false;
    drag(&mut h, &mut app, &line(lo - pad, hi + pad, 6));
    assert!(!app.session.selection.edges.is_empty(), "{}", app.status);
    // A click with edge priority on a face selects nothing.
    app.model_select.filter = Filter::default();
    app.model_select.priority = Priority::Bodies;
    let c = screen(&h, &app, DVec3::new(-25.0, 0.0, 10.0));
    app.session.selection.clear();
    h.app_frame_with(&mut app, vec![pointer_move(c.x, c.y)]);
    h.app_frame_with(&mut app, vec![pointer_button(c.x, c.y, true)]);
    h.app_frame_with(&mut app, vec![pointer_button(c.x, c.y, false)]);
    h.settle(&mut app, 2);
    assert_eq!(app.session.selection.bodies.len(), 1);
    assert!(
        app.session.selection.faces.is_empty(),
        "body priority takes no face"
    );
}

#[test]
fn paint_takes_what_the_pointer_passes() {
    let (mut h, mut app) = scene();
    app.model_select.mode = SelectMode::Paint;
    // Something selected keeps the Properties panel (and the view) put.
    let first = *app.session.document.bodies().keys().next().unwrap();
    app.session.selection.bodies.push(first);
    h.settle(&mut app, 3);
    let l = screen(&h, &app, DVec3::new(-25.0, 0.0, 10.0));
    let r = screen(&h, &app, DVec3::new(25.0, 0.0, 10.0));
    drag(&mut h, &mut app, &line(l, r, 30));
    assert_eq!(app.session.selection.bodies.len(), 2, "{}", app.status);
    // Ctrl paints the left box out again, Shift paints it back in.
    let ids = box_ids(&app);
    let over_left = line(l - egui::vec2(8.0, 0.0), l + egui::vec2(8.0, 0.0), 8);
    drag_with(&mut h, &mut app, &over_left, egui::Modifiers::COMMAND);
    assert_eq!(app.session.selection.bodies, vec![ids[1]], "{}", app.status);
    drag_with(&mut h, &mut app, &over_left, egui::Modifiers::SHIFT);
    assert_eq!(app.session.selection.bodies.len(), 2, "{}", app.status);
}

#[test]
fn the_ribbon_entries_set_the_mode_and_open_the_windows() {
    let (mut h, mut app) = scene();
    crate::ui_design::run_app(
        &mut app,
        crate::ui_design::AppAction::SelectMode(SelectMode::Freeform),
    );
    assert_eq!(app.model_select.mode, SelectMode::Freeform);
    crate::ui_design::run_app(&mut app, crate::ui_design::AppAction::SelectionFilters);
    crate::ui_design::run_app(&mut app, crate::ui_design::AppAction::SelectionPriority);
    h.settle(&mut app, 3);
    assert!(crate::ui::marked(&h.ctx, ("selection_filters", "Faces")).is_some());
    assert!(crate::ui::marked(&h.ctx, ("selection_priority", "Select Edge Priority")).is_some());
}

// ----- audit -----

/// The edge of body `b` whose middle is nearest `p`.
fn edge_near(app: &CadApp, b: BodyId, p: DVec3) -> EdgeRef {
    let body = app.session.document.body(b).unwrap();
    let (_, e) = body
        .edges
        .iter()
        .min_by(|(_, x), (_, y)| {
            let d = |e: &cad_brep::Edge| e.curve.eval(e.interval.mid()).distance(p);
            d(x).total_cmp(&d(y))
        })
        .unwrap();
    EdgeRef {
        body: b,
        name: e.name,
    }
}

fn box_ids(app: &CadApp) -> Vec<BodyId> {
    app.session.document.bodies().keys().copied().collect()
}

/// A thin, tall window (2 x 12 pixels: a shorter drag is a click) dragged
/// right to left (crossing) around `p`.
fn poke(h: &mut Headless, app: &mut CadApp, p: DVec3) {
    let c = screen(h, app, p);
    drag(
        h,
        app,
        &line(c + egui::vec2(1.0, 6.0), c - egui::vec2(1.0, 6.0), 6),
    );
}

#[test]
fn a_crossing_window_takes_an_edge_it_crosses_between_its_sample_points() {
    let (mut h, mut app) = scene();
    app.model_select.priority = Priority::Edges;
    let left = box_ids(&app)[0];
    // The front-top edge of the left box runs from x = -30 to -20; a window
    // a twelfth of the way along touches it between two of its samples.
    poke(&mut h, &mut app, DVec3::new(-29.17, -5.0, 10.0));
    let want = edge_near(&app, left, DVec3::new(-25.0, -5.0, 10.0));
    assert!(
        app.session.selection.edges.contains(&want),
        "{} edges taken, not the one crossed: {}",
        app.session.selection.edges.len(),
        app.status
    );
    // Dragged the other way (enclosing) the same sliver takes nothing.
    let c = screen(&h, &app, DVec3::new(-29.17, -5.0, 10.0));
    drag(
        &mut h,
        &mut app,
        &line(c - egui::vec2(1.0, 6.0), c + egui::vec2(1.0, 6.0), 6),
    );
    assert!(app.session.selection.edges.is_empty(), "{}", app.status);
}

#[test]
fn a_crossing_window_inside_a_face_takes_that_face() {
    let (mut h, mut app) = scene();
    app.model_select.priority = Priority::Faces;
    let left = box_ids(&app)[0];
    poke(&mut h, &mut app, DVec3::new(-25.0, 0.0, 10.0));
    let body = app.session.document.body(left).unwrap();
    let top = body
        .faces
        .iter()
        .find(|(_, f)| f.surface.distance(DVec3::new(-25.0, 0.0, 10.0)) < 1e-9)
        .map(|(_, f)| f.name)
        .unwrap();
    assert!(
        app.session.selection.faces.contains(&FaceRef {
            body: left,
            name: top
        }),
        "{} faces: {}",
        app.session.selection.faces.len(),
        app.status
    );
    // A body priority crossing speck takes the body it touches.
    app.model_select.priority = Priority::Bodies;
    poke(&mut h, &mut app, DVec3::new(-25.0, 0.0, 10.0));
    assert_eq!(app.session.selection.bodies, vec![left], "{}", app.status);
}

#[test]
fn a_lasso_clockwise_encloses_and_counter_clockwise_crosses() {
    let (mut h, mut app) = scene();
    app.model_select.mode = SelectMode::Freeform;
    // A loop around the left box that reaches into the right one.
    let a = screen(&h, &app, DVec3::new(-34.0, -9.0, 14.0));
    let b = screen(&h, &app, DVec3::new(22.0, 9.0, -4.0));
    let (lo, hi) = (a.min(b), a.max(b));
    let rect = |corners: [egui::Pos2; 4]| -> Vec<egui::Pos2> {
        let mut path = Vec::new();
        for i in 0..4 {
            path.extend(line(corners[i], corners[(i + 1) % 4], 6));
        }
        path.push(corners[0]);
        path
    };
    let (tl, tr, br, bl) = (lo, egui::pos2(hi.x, lo.y), hi, egui::pos2(lo.x, hi.y));
    // Screen y grows downwards: top-left, top-right, bottom-right,
    // bottom-left is clockwise as seen.
    drag(&mut h, &mut app, &rect([tl, tr, br, bl]));
    let enclosed = app.session.selection.bodies.len();
    drag(&mut h, &mut app, &rect([tl, bl, br, tr]));
    let crossed = app.session.selection.bodies.len();
    assert_eq!((enclosed, crossed), (1, 2), "{}", app.status);
}

#[test]
fn select_all_and_invert_leave_hidden_bodies_alone_and_ctrl_a_runs_select_all() {
    let (mut h, mut app) = scene();
    let ids = box_ids(&app);
    app.run(
        "body.visibility",
        json!({"body": cad_api::body_id_to_string(ids[1]), "visible": false}),
    )
    .unwrap();
    app.select_all();
    assert_eq!(app.session.selection.bodies, vec![ids[0]]);
    // Invert: nothing but the hidden body is left, and it is not taken.
    app.invert_body_selection();
    assert!(app.session.selection.bodies.is_empty());
    app.run(
        "body.visibility",
        json!({"body": cad_api::body_id_to_string(ids[1]), "visible": true}),
    )
    .unwrap();
    app.session.selection.bodies = vec![ids[0]];
    app.invert_body_selection();
    assert_eq!(app.session.selection.bodies, vec![ids[1]]);
    // The key.
    app.session.selection.clear();
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let key = |pressed| egui::Event::Key {
        key: egui::Key::A,
        physical_key: Some(egui::Key::A),
        pressed,
        repeat: false,
        modifiers: ctrl,
    };
    h.app_frame_with(&mut app, vec![key(true)]);
    h.app_frame_with(&mut app, vec![key(false)]);
    assert_eq!(app.session.selection.bodies.len(), 2, "{}", app.status);
    // Edges and faces are not carried over by Invert Selection.
    app.session.selection.edges = vec![edge_near(&app, ids[0], DVec3::new(-25.0, -5.0, 10.0))];
    app.session.selection.bodies = vec![ids[0]];
    app.invert_body_selection();
    assert!(app.session.selection.edges.is_empty());
}

#[test]
fn with_every_kind_filtered_out_a_drag_says_so() {
    let (mut h, mut app) = scene();
    app.model_select.filter = Filter {
        bodies: false,
        faces: false,
        edges: false,
    };
    let a = screen(&h, &app, DVec3::new(-34.0, -9.0, 14.0));
    let b = screen(&h, &app, DVec3::new(-16.0, 9.0, -4.0));
    let (lo, hi) = (a.min(b), a.max(b));
    let pad = egui::vec2(30.0, 30.0);
    drag(&mut h, &mut app, &line(lo - pad, hi + pad, 6));
    assert!(app.status.contains("every kind is off"), "{}", app.status);
    assert!(app.session.selection.is_empty());
}

/// Timings of a window over a thousand bodies (`--ignored --nocapture`).
#[test]
#[ignore = "timing"]
fn window_selection_over_a_thousand_bodies() {
    let (mut h, mut app) = new_app(1.0);
    for i in 0..1000 {
        let (x, y) = ((i % 40) as f64 * 14.0, (i / 40) as f64 * 14.0);
        let args = match i % 3 {
            0 => (
                "model.box",
                json!({"corner": [x, y, 0], "size": [10, 10, 10]}),
            ),
            1 => (
                "model.cylinder",
                json!({"base": [x + 5.0, y + 5.0, 0], "radius": 5, "height": 10}),
            ),
            _ => (
                "model.sphere",
                json!({"center": [x + 5.0, y + 5.0, 5.0], "radius": 5}),
            ),
        };
        app.run(args.0, args.1).unwrap();
    }
    app.session.selection.clear();
    app.fit_view();
    let t = std::time::Instant::now();
    for _ in 0..400 {
        h.settle(&mut app, 2);
        if app.scene.bodies.len() == 1000 && app.scene.bodies.values().all(|c| c.current) {
            break;
        }
    }
    eprintln!("scene of 1000 bodies tessellated in {:?}", t.elapsed());
    assert_eq!(app.session.document.bodies().len(), 1000);
    let vp = app.viewport_rect;
    let lo = DVec2::new(vp.width() as f64 * 0.1, vp.height() as f64 * 0.1);
    let hi = DVec2::new(vp.width() as f64 * 0.9, vp.height() as f64 * 0.9);
    for (mode, label) in [
        (false, "crossing (right to left)"),
        (true, "enclosing (left to right)"),
    ] {
        for k in [Priority::Bodies, Priority::Faces, Priority::Edges] {
            app.model_select.priority = k;
            let (a, b) = if mode { (lo, hi) } else { (hi, lo) };
            let t = std::time::Instant::now();
            finish(&mut app, &[a, b], Change::Replace);
            eprintln!(
                "window {label} {k:?}: {:?}  ({} bodies, {} faces, {} edges)",
                t.elapsed(),
                app.session.selection.bodies.len(),
                app.session.selection.faces.len(),
                app.session.selection.edges.len()
            );
        }
    }
    // A click pick over the same scene.
    let t = std::time::Instant::now();
    for _ in 0..100 {
        let _ = crate::pick::pick(&app.scene, &app.camera, (lo + hi) * 0.5, &|_| false, 6.0);
    }
    eprintln!("pick under the cursor: {:?} each", t.elapsed() / 100);
}
