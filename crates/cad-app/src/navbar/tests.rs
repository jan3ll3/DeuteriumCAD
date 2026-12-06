//! Tests of the navigation bar, driving the real application through the
//! headless harness.

use super::*;
use crate::camera::{StandardView, TRANSITION_SECONDS};
use crate::headless::{self, Headless, new_app, pointer_button, pointer_move};
use egui::Event;
use serde_json::json;

fn step(h: &mut Headless, app: &mut CadApp, events: Vec<Event>) {
    let mut frame = eframe::Frame::_new_kittest();
    h.run_with(events, |ui| eframe::App::ui(app, ui, &mut frame));
}

fn click(h: &mut Headless, app: &mut CadApp, at: Pos2) {
    step(h, app, vec![pointer_move(at.x, at.y)]);
    step(h, app, vec![pointer_button(at.x, at.y, true)]);
    step(h, app, vec![pointer_button(at.x, at.y, false)]);
    h.settle(app, 1);
}

/// `click!(h, app, at)`: clicks at `at`, computed before `h` and `app` are
/// borrowed mutably.
macro_rules! click {
    ($h:ident, $app:ident, $at:expr $(,)?) => {{
        let at = $at;
        click(&mut $h, &mut $app, at)
    }};
}

/// A left-drag from `from` by `by` points in eight steps.
fn drag(h: &mut Headless, app: &mut CadApp, from: Pos2, by: Vec2) {
    step(h, app, vec![pointer_move(from.x, from.y)]);
    step(h, app, vec![pointer_button(from.x, from.y, true)]);
    for i in 1..=8 {
        let p = from + by * (i as f32 / 8.0);
        step(h, app, vec![pointer_move(p.x, p.y)]);
    }
    let end = from + by;
    step(h, app, vec![pointer_button(end.x, end.y, false)]);
    h.settle(app, 1);
}

fn press_escape(h: &mut Headless, app: &mut CadApp) {
    let key = |pressed| Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    step(h, app, vec![key(true)]);
    step(h, app, vec![key(false)]);
}

fn button(h: &Headless, name: &str) -> Pos2 {
    ui::marked(&h.ctx, ("nav", name))
        .unwrap_or_else(|| panic!("{name} is not on the bar"))
        .center()
}

fn finish_view(h: &mut Headless, app: &mut CadApp) {
    h.settle(app, (TRANSITION_SECONDS * 60.0).ceil() as usize + 3);
    assert!(!app.camera.is_animating());
}

fn same_rotation(a: cad_math::DQuat, b: cad_math::DQuat) -> bool {
    (a.dot(b).abs() - 1.0).abs() < 1e-9
}

/// An app with a 40 × 30 × 20 box at the origin, nothing selected.
fn app_with_box() -> (Headless, CadApp) {
    let (mut h, mut app) = new_app(1.0);
    app.run(
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": ["40", "30", "20"]}),
    )
    .unwrap();
    app.session.selection.clear();
    app.session.revision += 1;
    crate::view_gizmo::go_home(&mut app, false);
    h.settle(&mut app, 2);
    (h, app)
}

/// Screen position (points) of a world point.
fn on_screen(app: &CadApp, p: DVec3) -> Pos2 {
    let (px, _) = app.camera.project(p).expect("in front of the camera");
    let r = app.viewport_rect;
    pos2(r.min.x + px.x as f32, r.min.y + px.y as f32)
}

#[test]
fn the_bar_sits_at_the_bottom_centre_of_the_viewport() {
    for ppp in [1.0, 1.5] {
        let (mut h, mut app) = new_app(ppp);
        for sketch in [false, true] {
            if sketch {
                headless::enter_sketch(&mut h, &mut app);
            }
            let (vp, bar) = (app.viewport_rect, app.nav_bar_rect);
            assert!(
                bar.is_positive() && vp.contains_rect(bar),
                "{bar:?} in {vp:?}"
            );
            assert!(
                (bar.center().x - vp.center().x).abs() < 1.0,
                "{bar:?} {vp:?}"
            );
            assert!((bar.bottom() - (vp.bottom() - VIEWPORT_MARGIN)).abs() < 0.6);
            // Clear of the navigation gizmo, and of the bottom-left corner,
            // where the sketch's solve status stands.
            assert!(!bar.intersects(app.view_gizmo_rect));
            let corner =
                Rect::from_min_size(pos2(vp.left(), vp.bottom() - 92.0), Vec2::splat(92.0));
            assert!(!bar.intersects(corner), "{bar:?} {corner:?}");
        }
    }
}

#[test]
fn windows_that_open_over_the_bar_come_on_top_of_it() {
    // A short window: the Move/Copy dialog reaches the bar.
    let (mut h, mut app) = headless::app(vec2(900.0, 420.0), 1.0);
    h.settle(&mut app, 3);
    headless::enter_sketch(&mut h, &mut app);
    app.sketch.activate(crate::sketch_mode::SketchTool::Move);
    h.settle(&mut app, 3);
    let palette = egui::Id::new("sketch_move_dialog");
    let rect = h.ctx.memory(|m| m.area_rect(palette)).expect("dialog");
    let overlap = rect.intersect(app.nav_bar_rect);
    assert!(overlap.is_positive(), "the test needs an overlap");
    let top = h.ctx.layer_id_at(overlap.center()).map(|l| l.id);
    assert_eq!(top, Some(palette), "the dialog is above the bar");
    // A click on the dialog keeps it in front; one on the bar's frame, where
    // the dialog does not reach, brings the bar forward.
    click!(h, app, overlap.center());
    let top = h.ctx.layer_id_at(overlap.center()).map(|l| l.id);
    assert_eq!(top, Some(palette));
    let bar = app.nav_bar_rect;
    let frame = pos2(bar.left() + 2.0, bar.center().y);
    assert!(!rect.contains(frame), "{frame:?} is on the bar only");
    let _ = &mut app;
    click!(h, app, frame);
    let top = h.ctx.layer_id_at(overlap.center()).map(|l| l.id);
    assert_eq!(top, Some(bar_id()));
    assert_eq!(app.nav_tool, None, "the frame is not a button");
}

#[test]
fn orbit_mode_turns_left_drags_into_orbits_until_ended() {
    let (mut h, mut app) = app_with_box();
    click!(h, app, button(&h, "Orbit"));
    assert_eq!(app.nav_tool, Some(NavTool::Orbit));
    assert_eq!(app.status, NavTool::Orbit.hint());
    // A left-drag over the box orbits instead of selecting it.
    let before = app.camera.pose();
    let on_box = on_screen(&app, DVec3::new(20.0, 15.0, 10.0));
    drag(&mut h, &mut app, on_box, vec2(60.0, 0.0));
    assert!(!same_rotation(app.camera.rotation, before.rotation));
    assert!(app.session.selection.is_empty(), "nothing selected");
    // A plain click selects nothing either.
    let on_box = on_screen(&app, DVec3::new(20.0, 15.0, 10.0));
    click!(h, app, on_box);
    assert!(app.session.selection.is_empty());
    // The button again ends the tool: clicks select again (the face under
    // the pointer).
    click!(h, app, button(&h, "Orbit"));
    assert_eq!(app.nav_tool, None);
    assert_eq!(app.status, crate::app::MODEL_HINT);
    click!(h, app, on_box);
    assert!(
        !app.session.selection.faces.is_empty(),
        "the box's face is selected"
    );
    // Esc ends it too, before touching the selection.
    click!(h, app, button(&h, "Orbit"));
    press_escape(&mut h, &mut app);
    assert_eq!(app.nav_tool, None);
    assert!(!app.session.selection.faces.is_empty());
}

#[test]
fn pan_and_zoom_modes_move_the_view_with_the_left_button() {
    let (mut h, mut app) = app_with_box();
    let mid = app.viewport_rect.center();
    // Pan: the view follows the pointer, so the target moves the other way.
    click!(h, app, button(&h, "Pan"));
    assert_eq!(app.nav_tool, Some(NavTool::Pan));
    let before = app.camera.pose();
    drag(&mut h, &mut app, mid, vec2(80.0, 0.0));
    let moved = app.camera.target - before.target;
    assert!(moved.dot(app.camera.right()) < -1.0, "{moved:?}");
    assert!(same_rotation(app.camera.rotation, before.rotation));
    // Zoom: up zooms in, down zooms out.
    click!(h, app, button(&h, "Zoom"));
    assert_eq!(app.nav_tool, Some(NavTool::Zoom), "one tool at a time");
    let d0 = app.camera.distance;
    drag(&mut h, &mut app, mid, vec2(0.0, -60.0));
    let d1 = app.camera.distance;
    assert!(d1 < d0 * 0.9, "{d0} -> {d1}");
    drag(&mut h, &mut app, mid, vec2(0.0, 120.0));
    assert!(app.camera.distance > d1 * 1.5);
    press_escape(&mut h, &mut app);
    assert_eq!(app.nav_tool, None);
}

#[test]
fn fit_frames_the_model() {
    let (mut h, mut app) = app_with_box();
    let fitted = app.camera.pose();
    app.camera.zoom(0.1, None);
    app.camera.pan(DVec2::new(200.0, 50.0));
    click!(h, app, button(&h, "Fit"));
    finish_view(&mut h, &mut app);
    assert!((app.camera.distance - fitted.distance).abs() < 1e-6);
    assert!(app.camera.target.distance(fitted.target) < 1e-6);
}

/// The planar face of the box with outward normal `n`.
fn face_with_normal(app: &CadApp, n: DVec3) -> cad_api::FaceRef {
    let (id, body) = app.session.document.bodies().iter().next().unwrap();
    let (fid, face) = body
        .faces
        .iter()
        .find(|(fid, _)| body.face_normal_at(*fid, cad_math::Vec2::ZERO).dot(n) > 0.999)
        .expect("a face with that normal");
    let _ = fid;
    cad_api::FaceRef {
        body: *id,
        name: face.name,
    }
}

#[test]
fn look_at_turns_to_the_selected_face_or_waits_for_a_click() {
    let (mut h, mut app) = app_with_box();
    // The selected top face: the top view.
    app.session.selection.faces = vec![face_with_normal(&app, DVec3::Z)];
    app.session.revision += 1;
    click!(h, app, button(&h, "Look At"));
    assert_eq!(app.nav_tool, None, "a selected face needs no pick");
    finish_view(&mut h, &mut app);
    assert!(same_rotation(
        app.camera.rotation,
        StandardView::Top.rotation()
    ));
    // The target moved onto the face's plane (z = 20).
    assert!((app.camera.target.z - 20.0).abs() < 1e-9);
    // Nothing selected: a click picks the face to look at.
    app.session.selection.clear();
    app.session.revision += 1;
    crate::view_gizmo::go_home(&mut app, false);
    h.settle(&mut app, 2);
    click!(h, app, button(&h, "Look At"));
    assert_eq!(app.nav_tool, Some(NavTool::LookAt));
    assert_eq!(app.status, NavTool::LookAt.hint());
    // The front face (y = 0) of the box.
    let front = on_screen(&app, DVec3::new(20.0, 0.0, 10.0));
    for _ in 0..2 {
        step(&mut h, &mut app, vec![pointer_move(front.x, front.y)]);
    }
    assert!(
        app.hover.is_some_and(|hit| hit.face.is_some()),
        "the face lights up"
    );
    click!(h, app, front);
    assert_eq!(app.nav_tool, None, "one pick ends it");
    assert!(app.session.selection.faces.is_empty(), "nothing selected");
    finish_view(&mut h, &mut app);
    assert!(same_rotation(
        app.camera.rotation,
        StandardView::Front.rotation()
    ));
    // In a sketch it looks at the sketch plane.
    headless::enter_sketch(&mut h, &mut app);
    app.camera.set_standard_view(StandardView::Iso);
    h.settle(&mut app, 1);
    click!(h, app, button(&h, "Look At"));
    finish_view(&mut h, &mut app);
    assert!((app.camera.forward() - DVec3::NEG_Z).length() < 1e-9);
    assert!((app.camera.right() - DVec3::X).length() < 1e-9);
}

#[test]
fn display_settings_switch_the_style_camera_and_visibility() {
    let (mut h, mut app) = app_with_box();
    click!(h, app, button(&h, "Display Settings"));
    h.settle(&mut app, 2);
    assert!(egui::Popup::is_any_open(&h.ctx));
    let at = |h: &Headless, key: &str| {
        ui::marked(&h.ctx, ("display", key))
            .unwrap_or_else(|| panic!("{key} is not in the menu"))
            .center()
    };
    click!(h, app, at(&h, "Wireframe"));
    assert_eq!(app.display, DisplayMode::Wireframe);
    // The menu stays open for the next choice.
    assert!(egui::Popup::is_any_open(&h.ctx));
    click!(h, app, at(&h, "Shaded"));
    assert_eq!(app.display, DisplayMode::Shaded);
    click!(h, app, at(&h, "Orthographic"));
    assert!(app.camera.ortho);
    let origin_on = |app: &CadApp| app.origin.bulb() == crate::visibility::Bulb::On;
    let (grid, origin) = (app.show_grid, origin_on(&app));
    click!(h, app, at(&h, "Layout Grid"));
    click!(h, app, at(&h, "Origin"));
    assert_eq!((app.show_grid, origin_on(&app)), (!grid, !origin));
    press_escape(&mut h, &mut app);
    h.settle(&mut app, 2);
    assert!(!egui::Popup::is_any_open(&h.ctx));
}

#[test]
fn grid_and_snaps_are_on_the_bar() {
    let (mut h, mut app) = new_app(1.0);
    headless::enter_sketch(&mut h, &mut app);
    click!(h, app, button(&h, "Grid and Snaps"));
    h.settle(&mut app, 2);
    let r = ui::marked(&h.ctx, ("snaps", "grid")).expect("the Grid and Snaps menu");
    // It opens above the bar.
    assert!(r.bottom() <= app.nav_bar_rect.top() + 1.0, "{r:?}");
    let before = app.sketch.options.snap_to_grid;
    click!(h, app, r.center());
    assert_eq!(app.sketch.options.snap_to_grid, !before);
}

#[test]
fn the_six_visual_styles_set_what_the_frame_draws() {
    let (_h, mut app) = app_with_box();
    for (mode, shaded, edges, hidden, depth) in [
        (DisplayMode::Shaded, true, false, false, false),
        (DisplayMode::ShadedHiddenEdges, true, true, true, false),
        (DisplayMode::ShadedEdges, true, true, false, false),
        (DisplayMode::Wireframe, false, true, false, false),
        (DisplayMode::WireframeHiddenEdges, false, true, true, true),
        (DisplayMode::WireframeVisibleEdges, false, true, false, true),
    ] {
        app.display = mode;
        let f = app.build_frame();
        assert_eq!(f.shaded, shaded, "{mode:?}");
        assert_eq!(!f.edge_draws.is_empty(), edges, "{mode:?}");
        assert_eq!(f.hidden_edges, hidden, "{mode:?}");
        assert_eq!(f.depth_faces, depth, "{mode:?}");
    }
}

#[test]
fn the_display_menu_lists_the_specified_styles_cameras_and_objects() {
    let (mut h, mut app) = app_with_box();
    click!(h, app, button(&h, "Display Settings"));
    h.settle(&mut app, 2);
    for key in [
        "Shaded with Hidden Edges",
        "Wireframe with Visible Edges Only",
        "Perspective with Ortho Faces",
        "Bodies",
        "Sketches",
        "Construction Planes",
        "All Analysis",
        "Center of Mass",
        "Layout Grid",
    ] {
        assert!(ui::marked(&h.ctx, ("display", key)).is_some(), "{key}");
    }
    // Bodies off hides the box.
    let at = ui::marked(&h.ctx, ("display", "Bodies")).unwrap().center();
    click(&mut h, &mut app, at);
    let b = *app.session.document.bodies().keys().next().unwrap();
    assert!(app.session.document.is_body_hidden(b));
    let at = ui::marked(&h.ctx, ("display", "Perspective with Ortho Faces"))
        .unwrap()
        .center();
    click(&mut h, &mut app, at);
    assert!(app.camera.ortho_faces && !app.camera.ortho);
}

#[test]
fn perspective_with_ortho_faces_is_orthographic_along_an_axis() {
    let mut cam = crate::camera::Camera::default();
    cam.ortho_faces = true;
    assert!(!cam.is_ortho(), "the home view is not along an axis");
    cam.set_standard_view(StandardView::Front);
    cam.finish_transition();
    assert!(cam.is_ortho());
}

#[test]
fn free_orbit_turns_about_the_screen_axes() {
    let (mut h, mut app) = app_with_box();
    let before = app.camera.up();
    app.free_orbit = true;
    app.orbit_view(cad_math::DVec2::new(80.0, 0.0));
    // Turning about the screen's up keeps it.
    assert!((app.camera.up() - before).length() < 1e-9);
    h.settle(&mut app, 1);
    // The menu chooses the type and starts orbiting.
    app.free_orbit = false;
    click!(h, app, button(&h, "Orbit type"));
    h.settle(&mut app, 2);
    let at = ui::marked(&h.ctx, ("nav", "Free Orbit")).unwrap().center();
    click(&mut h, &mut app, at);
    assert!(app.free_orbit);
    assert_eq!(app.nav_tool, Some(NavTool::Orbit));
}

#[test]
fn zoom_window_frames_the_dragged_rectangle() {
    let (mut h, mut app) = app_with_box();
    click!(h, app, button(&h, "Zoom Window"));
    assert_eq!(app.nav_tool, Some(NavTool::ZoomWindow));
    let d0 = app.camera.distance;
    let from = pos2(500.0, 300.0);
    drag(&mut h, &mut app, from, vec2(100.0, 80.0));
    assert!(
        app.camera.distance < d0 * 0.5,
        "zoomed in: {} vs {d0}",
        app.camera.distance
    );
}
