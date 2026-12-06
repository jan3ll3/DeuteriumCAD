//! Headless tests of the visibility model: what a hidden sketch looks like
//! in the viewport, the light bulbs of the browser, the `V` key, the context
//! menus, the origin's items and the planes offered while a plane is picked.
//! They run the real [`CadApp`] UI without a window or GPU (see
//! [`crate::headless`]) and never open a native dialog.

use super::*;
use crate::app::PlanePick;
use crate::camera::StandardView;
use crate::headless::{Headless, Image, new_app, pointer_button, pointer_move};
use crate::ui::marked;
use cad_doc::PlaneRef;
use cad_math::{DVec3, Vec2};
use egui::{Event, Key, Modifiers, Pos2, Rect};
use serde_json::Value;

fn run(app: &mut CadApp, name: &str, args: Value) -> Value {
    app.run(name, args)
        .unwrap_or_else(|e| panic!("{name} failed: {e}"))
}

/// A finished 40 x 24 mm rectangle sketch on XY, centred on the origin.
fn finished_sketch(app: &mut CadApp) -> FeatureId {
    let r = run(app, "sketch.create", json!({"plane": "XY"}));
    let id = FeatureId(r["sketch"].as_u64().unwrap() as u32);
    run(
        app,
        "sketch.rectangle",
        json!({"corner1": [-20, -12], "corner2": [20, 12]}),
    );
    run(app, "sketch.finish", json!({}));
    id
}

fn box_body(app: &mut CadApp) -> BodyId {
    let r = run(
        app,
        "model.box",
        json!({"corner": [100, 0, 0], "size": [10, 10, 10]}),
    );
    cad_api::parse_body_id(&r["feature"]["created"][0]).unwrap()
}

/// A construction plane `distance` mm above XY.
fn plane_feature(app: &mut CadApp, distance: &str) -> FeatureId {
    let r = run(
        app,
        "model.plane_offset",
        json!({"base": "XY", "distance": distance}),
    );
    FeatureId(r["feature"]["id"].as_u64().unwrap() as u32)
}

fn feature_hidden(app: &CadApp, id: FeatureId) -> bool {
    app.session.document.is_feature_hidden(id)
}

/// A press and release at `p`.
fn press_at(h: &mut Headless, app: &mut CadApp, p: Pos2) {
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
    h.settle(app, 2);
}

/// A click far apart in time from the one before (never a double click).
fn click_at(h: &mut Headless, app: &mut CadApp, p: Pos2) {
    h.settle(app, 25);
    press_at(h, app, p);
}

fn secondary(p: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// A right-click, then enough frames for the menu to open.
fn right_click_at(h: &mut Headless, app: &mut CadApp, p: Pos2) {
    h.settle(app, 25);
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![secondary(p, true)]);
    h.app_frame_with(app, vec![secondary(p, false)]);
    h.settle(app, 3);
}

/// Where the widget marked `(group, key)` is.
fn spot(h: &Headless, group: &str, key: &str) -> Pos2 {
    marked(&h.ctx, (group, key))
        .unwrap_or_else(|| panic!("no {group} {key} on screen"))
        .center()
}

/// Clicks the widget marked `(group, key)`, where it is once the layout has
/// settled (an opening folder moves what is below it).
fn click_mark(h: &mut Headless, app: &mut CadApp, group: &str, key: &str) {
    h.settle(app, 25);
    let p = spot(h, group, key);
    press_at(h, app, p);
}

fn click_bulb(h: &mut Headless, app: &mut CadApp, key: &str) {
    click_mark(h, app, "bulb", key);
}

fn bulb_at(h: &Headless, key: &str) -> Pos2 {
    spot(h, "bulb", key)
}

/// Clicks the first string on screen that reads exactly `text`.
fn click_text(h: &mut Headless, app: &mut CadApp, text: &str) {
    let p = text_rect(h, app, text).center();
    click_at(h, app, p);
}

fn text_rect(h: &mut Headless, app: &mut CadApp, text: &str) -> Rect {
    let texts = h.app_texts_with(app, vec![]);
    texts
        .iter()
        .find(|t| t.text == text)
        .unwrap_or_else(|| {
            panic!(
                "no {text:?} on screen; there is {:?}",
                texts.iter().map(|t| t.text.as_str()).collect::<Vec<_>>()
            )
        })
        .rect
}

fn is_on_screen(h: &mut Headless, app: &mut CadApp, text: &str) -> bool {
    h.app_texts_with(app, vec![]).iter().any(|t| t.text == text)
}

/// A key press with `modifiers` held (they are reported to egui apart from
/// the key event, as a window system does).
fn key_press(h: &mut Headless, app: &mut CadApp, key: Key, modifiers: Modifiers) {
    h.settle(app, 2);
    let event = |pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    h.app_frame_with(
        app,
        vec![
            Event::ModifiersChanged(modifiers),
            event(true),
            event(false),
        ],
    );
    h.app_frame_with(app, vec![Event::ModifiersChanged(Modifiers::NONE)]);
    h.settle(app, 2);
}

fn v_key(h: &mut Headless, app: &mut CadApp) {
    key_press(h, app, Key::V, Modifiers::NONE);
}

/// How many pixels of `area` differ between two pictures, leaving out the
/// view buttons in the corner (and their shadow), which fade in over the
/// first frames.
fn differing(a: &Image, b: &Image, area: Rect, app: &CadApp) -> usize {
    let skip = app.view_gizmo_rect.expand(30.0);
    let (x0, x1) = (area.left() as usize, area.right() as usize);
    let (y0, y1) = (area.top() as usize, area.bottom() as usize);
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| !skip.contains(Pos2::new(x as f32 + 0.5, y as f32 + 0.5)))
        .filter(|&(x, y)| a.pixel(x, y) != b.pixel(x, y))
        .count()
}

/// Screen position (points) of the sketch point `uv` of `sketch`.
fn screen_of(app: &CadApp, sketch: FeatureId, uv: Vec2) -> Pos2 {
    let frame = app.session.document.plane_of(sketch).unwrap();
    let (px, _) = app.camera.project(frame.uv_to_world(uv)).unwrap();
    app.viewport_rect.min + egui::vec2(px.x as f32, px.y as f32)
}

/// Is anything drawn within a few pixels of `p`? (1 pixel per point.)
fn ink_near(img: &Image, empty: &Image, p: Pos2) -> bool {
    let near = img.crop(p.x as usize - 5, p.y as usize - 5, 11, 11);
    (0..near.height)
        .flat_map(|y| (0..near.width).map(move |x| (x, y)))
        .any(|(x, y)| near.pixel(x, y) != empty.pixel(p.x as usize - 5 + x, p.y as usize - 5 + y))
}

// ----- light bulbs and the origin ----------------------------------------

#[test]
fn a_folder_bulb_summarises_its_items() {
    assert_eq!(Bulb::of_items([true, true]), Bulb::On);
    assert_eq!(Bulb::of_items([false, false]), Bulb::Off);
    assert_eq!(Bulb::of_items([true, false]), Bulb::Mixed);
    assert_eq!(Bulb::of_items([]), Bulb::Off, "an empty folder is dark");
    assert_eq!(Bulb::shown(true), Bulb::On);
    assert_eq!(Bulb::shown(false), Bulb::Off);
    // A click shows everything unless everything is shown already.
    assert!(Bulb::Off.click_shows() && Bulb::Mixed.click_shows());
    assert!(!Bulb::On.click_shows());

    let mut origin = OriginVisibility::default();
    assert_eq!(origin.bulb(), Bulb::On, "everything is shown at first");
    origin.planes[1] = false;
    assert_eq!(origin.bulb(), Bulb::Mixed);
    origin.toggle_all();
    assert_eq!(origin, OriginVisibility::default(), "mixed: show all");
    origin.toggle_all();
    assert_eq!(
        (origin.bulb(), origin.planes, origin.axes),
        (Bulb::Off, [false; 3], [false; 3])
    );
    origin.toggle_all();
    assert_eq!(origin.bulb(), Bulb::On);
}

#[test]
fn the_origin_items_are_drawn_one_by_one() {
    let (mut h, mut app) = new_app(1.0);
    h.settle(&mut app, 3);
    let count = |app: &CadApp| {
        let mut lines = Vec::new();
        app.origin_lines(&mut lines);
        lines.len()
    };
    // Three axes (two vertices each) and three plane outlines (eight).
    assert_eq!(count(&app), 3 * 2 + 3 * 8);
    app.origin.axes[0] = false;
    assert_eq!(count(&app), 2 * 2 + 3 * 8);
    app.origin.planes[0] = false;
    assert_eq!(count(&app), 2 * 2 + 2 * 8);
    app.origin.set_all(false);
    assert_eq!(count(&app), 0);
    app.origin.set_all(true);
    assert_eq!(count(&app), 3 * 2 + 3 * 8);
    // The origin is user interface state: the document knows nothing of it.
    assert!(app.session.document.hidden_features().is_empty());
}

// ----- the viewport ------------------------------------------------------

#[test]
fn a_hidden_sketch_is_not_drawn_but_the_sketch_being_edited_always_is() {
    let (mut h, mut app) = new_app(1.0);
    let sketch = finished_sketch(&mut app);
    app.camera.set_standard_view(StandardView::Top);
    h.settle(&mut app, 4);
    let area = app.viewport_rect;
    let shown = h.app_frame(&mut app);

    // The same view without the sketch is what a hidden sketch looks like.
    let (mut h2, mut app2) = new_app(1.0);
    app2.camera.set_standard_view(StandardView::Top);
    h2.settle(&mut app2, 4);
    assert_eq!(app2.viewport_rect, area);
    let nothing = h2.app_frame(&mut app2);
    let drawn = differing(&shown, &nothing, area, &app);
    assert!(drawn > 100, "the sketch is drawn: {drawn} pixels");

    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": sketch.0, "visible": false}),
    );
    h.settle(&mut app, 3);
    let hidden = h.app_frame(&mut app);
    assert_eq!(
        differing(&hidden, &nothing, area, &app),
        0,
        "a hidden sketch is not drawn"
    );
    let top_edge = screen_of(&app, sketch, Vec2::new(0.0, 12.0));
    assert!(!ink_near(&hidden, &nothing, top_edge));
    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": sketch.0, "visible": true}),
    );
    h.settle(&mut app, 3);
    assert_eq!(differing(&h.app_frame(&mut app), &shown, area, &app), 0);

    // Hidden but being edited: shown. Finished: gone again.
    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": sketch.0, "visible": false}),
    );
    run(&mut app, "sketch.activate", json!({"id": sketch.0}));
    app.enter_sketch_view();
    h.settle(&mut app, 4);
    assert!(
        feature_hidden(&app, sketch),
        "the light bulb is not touched"
    );
    let editing = h.app_frame(&mut app);
    let top_edge = screen_of(&app, sketch, Vec2::new(0.0, 12.0));
    assert!(
        ink_near(&editing, &nothing, top_edge),
        "the sketch being edited is drawn"
    );
    run(&mut app, "sketch.finish", json!({}));
    h.settle(&mut app, 4);
    let finished = h.app_frame(&mut app);
    let top_edge = screen_of(&app, sketch, Vec2::new(0.0, 12.0));
    assert!(
        !ink_near(&finished, &nothing, top_edge),
        "finished and hidden: gone"
    );
}

#[test]
fn hidden_sketches_are_not_snap_targets() {
    let mut app = CadApp::headless();
    box_body(&mut app);
    let other = finished_sketch(&mut app);
    let active = FeatureId(
        run(&mut app, "sketch.create", json!({"plane": "XY"}))["sketch"]
            .as_u64()
            .unwrap() as u32,
    );
    app.sync_scene();
    let frame = app.session.document.plane_of(active).unwrap();
    let points = |app: &CadApp| {
        crate::sketch_refsnap::collect(&app.session.document, &app.scene, active, &frame)
    };
    // Its corners are snap targets, and so are the box's.
    let corner = Vec2::new(20.0, 12.0);
    let has_corner = |g: &crate::sketch_refsnap::RefGeometry| {
        g.points.iter().any(|p| p.pos.distance(corner) < 1e-6)
    };
    assert!(has_corner(&points(&app)));
    let both = points(&app).points.len();

    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": other.0, "visible": false}),
    );
    let without = points(&app);
    assert!(!has_corner(&without), "a hidden sketch is not snapped to");
    assert!(
        without.points.len() < both && !without.points.is_empty(),
        "the box is still there: {both} -> {}",
        without.points.len()
    );
    // The cache follows the light bulb.
    app.sketch.options.snaps.other_geometry = true;
    app.sketch.options.snaps.object_snap = true;
    crate::sketch_refsnap::refresh(&mut app);
    assert!(!has_corner(&app.ref_snap.geometry));
    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": other.0, "visible": true}),
    );
    crate::sketch_refsnap::refresh(&mut app);
    assert!(has_corner(&app.ref_snap.geometry));
    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": other.0, "visible": false}),
    );
    crate::sketch_refsnap::refresh(&mut app);
    assert!(!has_corner(&app.ref_snap.geometry));
}

// ----- the browser -------------------------------------------------------

/// A body, two sketches and a construction plane, with the browser shown.
struct Fixture {
    body: BodyId,
    sketches: [FeatureId; 2],
    plane: FeatureId,
}

fn browser_app() -> (Headless, CadApp, Fixture) {
    let (mut h, mut app) = new_app(1.0);
    let body = box_body(&mut app);
    let sketches = [finished_sketch(&mut app), finished_sketch(&mut app)];
    let plane = plane_feature(&mut app, "30");
    app.session.selection.clear();
    h.settle(&mut app, 5);
    (
        h,
        app,
        Fixture {
            body,
            sketches,
            plane,
        },
    )
}

fn body_key(id: BodyId) -> String {
    format!("body:{}", body_id_to_string(id))
}

#[test]
fn clicking_a_bulb_shows_or_hides_a_body_a_sketch_or_a_plane() {
    let (mut h, mut app, sc) = browser_app();
    let body = body_key(sc.body);
    let sketch = format!("sketch:{}", sc.sketches[0].0);
    // Bodies.
    click_bulb(&mut h, &mut app, &body);
    assert!(app.session.document.is_body_hidden(sc.body));
    click_bulb(&mut h, &mut app, &body);
    assert!(!app.session.document.is_body_hidden(sc.body));
    // Sketches.
    click_bulb(&mut h, &mut app, &sketch);
    assert!(feature_hidden(&app, sc.sketches[0]));
    assert!(!feature_hidden(&app, sc.sketches[1]));
    assert!(!feature_hidden(&app, sc.plane));
    click_bulb(&mut h, &mut app, &sketch);
    assert!(!feature_hidden(&app, sc.sketches[0]));
    // Construction planes: the folder is closed until it is opened.
    click_mark(&mut h, &mut app, "folder", "Construction");
    h.settle(&mut app, 25);
    let plane = format!("plane:{}", sc.plane.0);
    click_bulb(&mut h, &mut app, &plane);
    assert!(feature_hidden(&app, sc.plane));
    click_bulb(&mut h, &mut app, &plane);
    assert!(!feature_hidden(&app, sc.plane));
    assert!(app.session.document.hidden_features().is_empty());
    // Clicking toggled the document state without recording an undo step.
    assert!(app.session.document.can_undo());
    let depth = app.session.document.undo_depth();
    click_bulb(&mut h, &mut app, &sketch);
    assert_eq!(app.session.document.undo_depth(), depth);
}

#[test]
fn a_folder_bulb_switches_all_its_items_and_dims_while_they_differ() {
    let (mut h, mut app, sc) = browser_app();
    let [a, b] = sc.sketches;
    let folder = bulb_at(&h, "folder:Sketches");
    let all_hidden = |app: &CadApp| feature_hidden(app, a) && feature_hidden(app, b);
    let none_hidden = |app: &CadApp| !feature_hidden(app, a) && !feature_hidden(app, b);
    // All shown: a click hides all.
    click_at(&mut h, &mut app, folder);
    assert!(all_hidden(&app));
    // All hidden: a click shows all.
    click_at(&mut h, &mut app, folder);
    assert!(none_hidden(&app));
    // They differ: the bulb is dimmed, and a click shows all.
    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": a.0, "visible": false}),
    );
    let sketches: Vec<bool> = app
        .sketch_ids()
        .into_iter()
        .map(|id| app.sketch_is_shown(id))
        .collect();
    assert_eq!(Bulb::of_items(sketches), Bulb::Mixed);
    h.settle(&mut app, 3);
    click_at(&mut h, &mut app, folder);
    assert!(none_hidden(&app));
    // The planes and the body are not sketches.
    assert!(!feature_hidden(&app, sc.plane) && !app.session.document.is_body_hidden(sc.body));

    // The Bodies folder does the same for the bodies.
    let bodies = bulb_at(&h, "folder:Bodies");
    click_at(&mut h, &mut app, bodies);
    assert!(app.session.document.is_body_hidden(sc.body));
    assert!(none_hidden(&app));
    click_at(&mut h, &mut app, bodies);
    assert!(!app.session.document.is_body_hidden(sc.body));

    // And the Construction folder for the construction planes.
    click_mark(&mut h, &mut app, "folder", "Construction");
    h.settle(&mut app, 25);
    click_bulb(&mut h, &mut app, "folder:Construction");
    assert!(feature_hidden(&app, sc.plane));
    assert!(none_hidden(&app));
    click_bulb(&mut h, &mut app, "folder:Construction");
    assert!(!feature_hidden(&app, sc.plane));
}

#[test]
fn the_origin_folder_has_a_bulb_for_every_plane_and_axis() {
    let (mut h, mut app, _) = browser_app();
    click_mark(&mut h, &mut app, "folder", "Origin");
    h.settle(&mut app, 25);
    let before = app.session.document.def().clone();
    click_bulb(&mut h, &mut app, "origin:XY");
    assert_eq!(app.origin.planes, [false, true, true]);
    click_bulb(&mut h, &mut app, "origin:Z axis");
    assert_eq!(app.origin.axes, [true, true, false]);
    assert_eq!(app.origin.bulb(), Bulb::Mixed);
    // The folder's bulb: mixed shows everything, then hides everything.
    click_bulb(&mut h, &mut app, "folder:Origin");
    assert_eq!(app.origin, OriginVisibility::default());
    click_bulb(&mut h, &mut app, "folder:Origin");
    assert_eq!(app.origin.bulb(), Bulb::Off);
    click_bulb(&mut h, &mut app, "origin:YZ");
    assert_eq!(app.origin.planes, [false, true, false]);
    assert_eq!(app.origin.bulb(), Bulb::Mixed);
    // Not a part of the model.
    assert_eq!(app.session.document.def(), &before);
}

#[test]
fn hidden_items_have_dimmed_names() {
    let (mut h, mut app, sc) = browser_app();
    let colour = |h: &mut Headless, app: &mut CadApp, name: &str| {
        let texts = h.app_texts_with(app, vec![]);
        texts
            .iter()
            .find(|t| t.text == name)
            .unwrap_or_else(|| panic!("no {name:?}"))
            .color
    };
    let [a, b] = sc.sketches;
    let name = |app: &CadApp, id: FeatureId| app.session.document.feature(id).unwrap().name.clone();
    let (a_name, b_name) = (name(&app, a), name(&app, b));
    let body_name = app.session.body_name(sc.body);
    let shown = colour(&mut h, &mut app, &a_name);
    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": a.0, "visible": false}),
    );
    run(
        &mut app,
        "body.visibility",
        json!({"body": body_id_to_string(sc.body), "visible": false}),
    );
    h.settle(&mut app, 2);
    let dimmed = colour(&mut h, &mut app, &a_name);
    assert_ne!(shown, dimmed);
    assert_eq!(
        colour(&mut h, &mut app, &b_name),
        shown,
        "the other sketch is shown"
    );
    assert_eq!(colour(&mut h, &mut app, &body_name), dimmed);
    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": a.0, "visible": true}),
    );
    h.settle(&mut app, 2);
    assert_eq!(colour(&mut h, &mut app, &a_name), shown);
}

#[test]
fn the_sketch_being_edited_shows_a_lit_bulb_that_cannot_be_clicked() {
    let (mut h, mut app, sc) = browser_app();
    let sketch = sc.sketches[0];
    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": sketch.0, "visible": false}),
    );
    run(&mut app, "sketch.activate", json!({"id": sketch.0}));
    app.enter_sketch_view();
    h.settle(&mut app, 5);
    assert!(app.sketch_is_shown(sketch));
    assert!(feature_hidden(&app, sketch), "what is saved is untouched");
    // Clicking it does nothing: finish the sketch first.
    click_bulb(&mut h, &mut app, &format!("sketch:{}", sketch.0));
    assert!(feature_hidden(&app, sketch));
    // The other sketch's bulb still works while this one is edited.
    let other = sc.sketches[1];
    click_bulb(&mut h, &mut app, &format!("sketch:{}", other.0));
    assert!(feature_hidden(&app, other));
    // Once finished, the sketch is hidden as its bulb says.
    run(&mut app, "sketch.finish", json!({}));
    h.settle(&mut app, 3);
    assert!(!app.sketch_is_shown(sketch));
}

// ----- the V key, the context menus and the palette ----------------------

#[test]
fn v_hides_and_shows_the_selected_bodies_sketches_and_planes() {
    let (mut h, mut app, sc) = browser_app();
    // Nothing selected: nothing happens, and the status bar says why.
    v_key(&mut h, &mut app);
    assert!(app.status.contains("Select"), "{}", app.status);
    assert!(app.session.document.hidden_features().is_empty());

    // A body.
    run(
        &mut app,
        "select.set",
        json!({"bodies": [body_id_to_string(sc.body)]}),
    );
    v_key(&mut h, &mut app);
    assert!(app.session.document.is_body_hidden(sc.body));
    assert_eq!(
        app.status,
        format!("Hid {}", app.session.body_name(sc.body))
    );
    v_key(&mut h, &mut app);
    assert!(!app.session.document.is_body_hidden(sc.body));
    assert!(app.status.starts_with("Showed"), "{}", app.status);

    // A sketch and a construction plane, together.
    run(
        &mut app,
        "select.set",
        json!({"features": [sc.sketches[0].0, sc.plane.0]}),
    );
    v_key(&mut h, &mut app);
    assert!(feature_hidden(&app, sc.sketches[0]) && feature_hidden(&app, sc.plane));
    assert!(!feature_hidden(&app, sc.sketches[1]), "not selected");
    assert_eq!(app.status, "Hid 2 items");
    v_key(&mut h, &mut app);
    assert!(app.session.document.hidden_features().is_empty());

    // Some shown, some hidden: the first V hides them all, the next shows
    // them all.
    run(
        &mut app,
        "sketch.visibility",
        json!({"sketch": sc.sketches[0].0, "visible": false}),
    );
    app.session.selection.bodies = vec![sc.body];
    app.session.selection.features = vec![sc.sketches[0], sc.sketches[1]];
    v_key(&mut h, &mut app);
    assert!(app.session.document.is_body_hidden(sc.body));
    assert!(feature_hidden(&app, sc.sketches[0]) && feature_hidden(&app, sc.sketches[1]));
    v_key(&mut h, &mut app);
    assert!(!app.session.document.is_body_hidden(sc.body));
    assert!(!feature_hidden(&app, sc.sketches[0]) && !feature_hidden(&app, sc.sketches[1]));

    // Features without a light bulb are left alone.
    let extrude = run(
        &mut app,
        "model.extrude",
        json!({"sketch": sc.sketches[1].0, "distance": 3}),
    )["feature"]["id"]
        .as_u64()
        .unwrap() as u32;
    run(&mut app, "select.set", json!({"features": [extrude]}));
    let hidden_before = app.session.document.hidden_features().to_vec();
    v_key(&mut h, &mut app);
    assert_eq!(app.session.document.hidden_features(), hidden_before);
    assert!(app.status.contains("Select"), "{}", app.status);
}

#[test]
fn v_needs_the_plain_key_in_model_mode() {
    let (mut h, mut app, sc) = browser_app();
    run(
        &mut app,
        "select.set",
        json!({"bodies": [body_id_to_string(sc.body)]}),
    );
    // With a modifier it is something else (Ctrl+V is paste).
    key_press(&mut h, &mut app, Key::V, Modifiers::COMMAND);
    key_press(&mut h, &mut app, Key::V, Modifiers::SHIFT);
    key_press(&mut h, &mut app, Key::V, Modifiers::ALT);
    assert!(!app.session.document.is_body_hidden(sc.body));
    // In a sketch the key belongs to the sketch tools.
    run(&mut app, "sketch.activate", json!({"id": sc.sketches[0].0}));
    app.enter_sketch_view();
    h.settle(&mut app, 4);
    app.session.selection.bodies = vec![sc.body];
    v_key(&mut h, &mut app);
    assert!(!app.session.document.is_body_hidden(sc.body));
    assert!(!feature_hidden(&app, sc.sketches[0]));
    // Back in model mode the plain key works.
    run(&mut app, "sketch.finish", json!({}));
    app.session.selection.bodies = vec![sc.body];
    v_key(&mut h, &mut app);
    assert!(app.session.document.is_body_hidden(sc.body));
}

#[test]
fn a_held_v_toggles_once() {
    let (mut h, mut app, sc) = browser_app();
    run(
        &mut app,
        "select.set",
        json!({"bodies": [body_id_to_string(sc.body)]}),
    );
    h.settle(&mut app, 3);
    let down = |repeat| Event::Key {
        key: Key::V,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers: Modifiers::NONE,
    };
    h.app_frame_with(&mut app, vec![down(false)]);
    assert!(app.session.document.is_body_hidden(sc.body));
    // The auto-repeats of the held key change nothing.
    for _ in 0..4 {
        h.app_frame_with(&mut app, vec![down(true)]);
    }
    assert!(app.session.document.is_body_hidden(sc.body));
    h.app_frame_with(
        &mut app,
        vec![Event::Key {
            key: Key::V,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert!(app.session.document.is_body_hidden(sc.body));
}

#[test]
fn the_viewport_menu_offers_hide_show_and_all_sketches() {
    let (mut h, mut app, sc) = browser_app();
    run(
        &mut app,
        "select.set",
        json!({"bodies": [body_id_to_string(sc.body)]}),
    );
    h.settle(&mut app, 5);
    // (Selecting shows the properties panel, which narrows the viewport.)
    let centre = app.viewport_rect.center();
    right_click_at(&mut h, &mut app, centre);
    for entry in [
        "Hide",
        "Show all bodies",
        "Show all sketches",
        "Hide all sketches",
    ] {
        assert!(is_on_screen(&mut h, &mut app, entry), "{entry} in the menu");
    }
    assert!(!is_on_screen(&mut h, &mut app, "Show"), "the body is shown");
    click_text(&mut h, &mut app, "Hide");
    assert!(app.session.document.is_body_hidden(sc.body));
    assert!(
        !is_on_screen(&mut h, &mut app, "Hide all sketches"),
        "the menu closes"
    );

    // Selected and hidden: the entry says Show.
    right_click_at(&mut h, &mut app, centre);
    assert!(is_on_screen(&mut h, &mut app, "Show"));
    click_text(&mut h, &mut app, "Show");
    assert!(!app.session.document.is_body_hidden(sc.body));

    // All sketches at once, whatever the selection.
    right_click_at(&mut h, &mut app, centre);
    click_text(&mut h, &mut app, "Hide all sketches");
    assert!(sc.sketches.iter().all(|s| feature_hidden(&app, *s)));
    assert!(!feature_hidden(&app, sc.plane), "planes are not sketches");
    right_click_at(&mut h, &mut app, centre);
    click_text(&mut h, &mut app, "Show all sketches");
    assert!(app.session.document.hidden_features().is_empty());

    // Hide all bodies stays out, Show all bodies brings them back.
    run(
        &mut app,
        "body.visibility",
        json!({"body": body_id_to_string(sc.body), "visible": false}),
    );
    right_click_at(&mut h, &mut app, centre);
    click_text(&mut h, &mut app, "Show all bodies");
    assert!(!app.session.document.is_body_hidden(sc.body));
}

#[test]
fn the_viewport_menu_has_nothing_to_hide_without_a_selection() {
    let (mut h, mut app, _) = browser_app();
    let centre = app.viewport_rect.center();
    right_click_at(&mut h, &mut app, centre);
    let hide = text_rect(&mut h, &mut app, "Hide");
    click_at(&mut h, &mut app, hide.center());
    // The entry is disabled: nothing was hidden.
    assert!(app.session.document.hidden_features().is_empty());
    assert!(
        app.session
            .document
            .bodies()
            .keys()
            .all(|b| !app.session.document.is_body_hidden(*b))
    );
}

#[test]
fn sketch_and_plane_menus_offer_hide_and_show_and_other_features_do_not() {
    let (mut h, mut app, sc) = browser_app();
    // The sketch's row in the browser.
    let row = spot(&h, "row", &format!("sketch:{}", sc.sketches[0].0));
    right_click_at(&mut h, &mut app, row);
    assert!(is_on_screen(&mut h, &mut app, "Edit sketch"));
    click_text(&mut h, &mut app, "Hide");
    assert!(feature_hidden(&app, sc.sketches[0]));
    right_click_at(&mut h, &mut app, row);
    click_text(&mut h, &mut app, "Show");
    assert!(!feature_hidden(&app, sc.sketches[0]));

    // Its chip in the timeline.
    let chip = crate::ui::marked(&h.ctx, ("timeline_feature", sc.sketches[1].0))
        .unwrap()
        .center();
    right_click_at(&mut h, &mut app, chip);
    click_text(&mut h, &mut app, "Hide");
    assert!(feature_hidden(&app, sc.sketches[1]));
    right_click_at(&mut h, &mut app, chip);
    click_text(&mut h, &mut app, "Show");
    assert!(!feature_hidden(&app, sc.sketches[1]));

    // A construction plane's chip.
    let chip = crate::ui::marked(&h.ctx, ("timeline_feature", sc.plane.0))
        .unwrap()
        .center();
    right_click_at(&mut h, &mut app, chip);
    click_text(&mut h, &mut app, "Hide");
    assert!(feature_hidden(&app, sc.plane));

    // An extrude has no light bulb: its menu offers neither.
    run(
        &mut app,
        "model.extrude",
        json!({"sketch": sc.sketches[0].0, "distance": 3}),
    );
    h.settle(&mut app, 4);
    let extrude = app.session.document.features().last().unwrap().id;
    let chip = crate::ui::marked(&h.ctx, ("timeline_feature", extrude.0))
        .unwrap()
        .center();
    right_click_at(&mut h, &mut app, chip);
    assert!(is_on_screen(&mut h, &mut app, "Suppress"));
    assert!(!is_on_screen(&mut h, &mut app, "Hide"));
    assert!(!is_on_screen(&mut h, &mut app, "Show"));
}

#[test]
fn the_palette_and_the_menus_reach_the_same_commands() {
    let (mut h, mut app, sc) = browser_app();
    // The commands are listed where they apply, with V as their shortcut.
    let listed = |contexts: &[cad_api::Context]| -> Vec<&'static str> {
        cad_api::matching_commands("show hide", contexts)
            .into_iter()
            .map(|m| m.spec.name)
            .collect()
    };
    let with_sketch = listed(&[cad_api::Context::Model, cad_api::Context::FeatureSelected]);
    assert!(
        with_sketch.contains(&"sketch.visibility"),
        "{with_sketch:?}"
    );
    assert!(
        with_sketch.contains(&"feature.visibility"),
        "{with_sketch:?}"
    );
    for name in ["body.visibility", "sketch.visibility", "feature.visibility"] {
        assert_eq!(crate::dialogs::shortcut_for(name), "V", "{name}");
    }
    // Running them like the palette does acts on the selection.
    run(
        &mut app,
        "select.set",
        json!({"features": [sc.sketches[0].0]}),
    );
    crate::dialogs::run_named(&mut app, "sketch.visibility");
    assert!(feature_hidden(&app, sc.sketches[0]));
    crate::dialogs::run_named(&mut app, "feature.visibility");
    assert!(!feature_hidden(&app, sc.sketches[0]));
    run(
        &mut app,
        "select.set",
        json!({"bodies": [body_id_to_string(sc.body)]}),
    );
    crate::dialogs::run_named(&mut app, "body.visibility");
    assert!(app.session.document.is_body_hidden(sc.body));
    h.settle(&mut app, 2);
}

/// Types `query` into the command palette and runs its first entry.
fn run_from_palette(h: &mut Headless, app: &mut CadApp, query: &str) {
    h.settle(app, 3);
    app.palette.open_at(&app.session);
    app.palette.query = query.to_string();
    h.settle(app, 3);
    let enter = |pressed| Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    h.app_frame_with(app, vec![enter(true), enter(false)]);
    h.settle(app, 3);
    assert!(!app.palette.open, "the palette ran {query:?}");
}

#[test]
fn the_edit_menu_has_the_auto_hide_preference_and_it_is_remembered() {
    let (mut h, mut app) = new_app(1.0);
    assert!(app.session.prefs.auto_hide_sketch);
    for expected in [false, true] {
        click_text(&mut h, &mut app, "Edit");
        click_text(&mut h, &mut app, "Preferences");
        click_text(&mut h, &mut app, "Auto hide sketch on feature creation");
        assert_eq!(app.session.prefs.auto_hide_sketch, expected);
        // The window layout keeps it for the next run.
        assert_eq!(
            crate::ui_layout::UiLayout::capture(&app).auto_hide_sketch,
            expected
        );
        // Esc closes whatever menu is still open.
        key_press(&mut h, &mut app, Key::Escape, Modifiers::NONE);
        key_press(&mut h, &mut app, Key::Escape, Modifiers::NONE);
    }
}

#[test]
fn the_view_menu_switches_the_whole_origin() {
    let (mut h, mut app) = new_app(1.0);
    assert_eq!(app.origin.bulb(), Bulb::On);
    click_text(&mut h, &mut app, "View");
    click_text(&mut h, &mut app, "Origin planes and axes");
    assert_eq!(app.origin.bulb(), Bulb::Off);
    // One item back on: the menu entry is unchecked, and a click shows all.
    app.origin.axes[1] = true;
    key_press(&mut h, &mut app, Key::Escape, Modifiers::NONE);
    click_text(&mut h, &mut app, "View");
    click_text(&mut h, &mut app, "Origin planes and axes");
    assert_eq!(app.origin, OriginVisibility::default());
}

#[test]
fn the_palette_can_show_and_hide_all_sketches_the_origin_and_auto_hide() {
    let (mut h, mut app, sc) = browser_app();
    run_from_palette(&mut h, &mut app, "hide all sketches");
    assert!(sc.sketches.iter().all(|s| feature_hidden(&app, *s)));
    assert!(!feature_hidden(&app, sc.plane));
    run_from_palette(&mut h, &mut app, "show all sketches");
    assert!(app.session.document.hidden_features().is_empty());

    run_from_palette(&mut h, &mut app, "toggle origin");
    assert_eq!(app.origin.bulb(), Bulb::Off);
    run_from_palette(&mut h, &mut app, "toggle origin");
    assert_eq!(app.origin.bulb(), Bulb::On);

    run_from_palette(&mut h, &mut app, "toggle auto hide");
    assert!(!app.session.prefs.auto_hide_sketch);
    run_from_palette(&mut h, &mut app, "toggle auto hide");
    assert!(app.session.prefs.auto_hide_sketch);
    // Not while a sketch is edited: the model-mode entries are not offered.
    run(&mut app, "sketch.activate", json!({"id": sc.sketches[0].0}));
    app.enter_sketch_view();
    h.settle(&mut app, 3);
    app.palette.open_at(&app.session);
    assert!(!app.palette.contexts.contains(&cad_api::Context::Model));
    app.palette.open = false;
}

// ----- planes while one is picked ---------------------------------------

#[test]
fn hidden_planes_are_drawn_and_picked_only_while_a_plane_for_a_sketch_is_picked() {
    let (mut h, mut app) = new_app(1.0);
    let plane = plane_feature(&mut app, "-30");
    app.camera.set_standard_view(StandardView::Top);
    h.settle(&mut app, 4);
    let labels = |app: &CadApp| -> Vec<String> {
        app.visible_plane_handles()
            .into_iter()
            .map(|h| h.label)
            .collect()
    };
    let lines = |app: &CadApp| {
        let mut l = Vec::new();
        app.origin_lines(&mut l);
        l.len()
    };
    assert_eq!(labels(&app), ["XY", "YZ", "XZ", "Plane1"]);
    assert_eq!(lines(&app), 3 * 2 + 4 * 8);

    // The XY plane and the construction plane go dark.
    app.origin.planes[0] = false;
    run(
        &mut app,
        "feature.visibility",
        json!({"id": plane.0, "visible": false}),
    );
    assert_eq!(labels(&app), ["YZ", "XZ"], "hidden planes are not drawn");
    assert_eq!(lines(&app), 3 * 2 + 2 * 8);
    // A pixel on the XY plane, seen from above.
    let px = app.camera.project(DVec3::new(3.0, 3.0, 0.0)).unwrap().0;
    let picked = |app: &CadApp| app.pick_plane(px).map(|(p, _)| p);
    assert_eq!(picked(&app), None, "and cannot be picked");

    // Picking the plane of a new sketch lists them all, hidden or not.
    app.begin_plane_pick(PlanePick::NewSketch);
    assert_eq!(app.plane_pick, Some(PlanePick::NewSketch));
    assert_eq!(labels(&app), ["XY", "YZ", "XZ", "Plane1"]);
    assert_eq!(lines(&app), 3 * 2 + 4 * 8);
    assert_eq!(picked(&app), Some(PlaneRef::XY));
    app.escape();
    assert_eq!(picked(&app), None);

    // Other picks (an offset plane's, a mirror plane's field) only see what
    // is shown.
    for purpose in ["model.plane_offset", "model.mirror"] {
        crate::tool_dialog::start(&mut app, purpose);
        assert_eq!(labels(&app), ["YZ", "XZ"], "{purpose:?}");
        assert_eq!(picked(&app), None, "{purpose:?}");
        app.origin.planes[0] = true;
        assert_eq!(picked(&app), Some(PlaneRef::XY), "{purpose:?}");
        // Seen from above the XY plane is in front, but it is hidden: the
        // construction plane below it is what a click reaches.
        app.origin.planes[0] = false;
        run(
            &mut app,
            "feature.visibility",
            json!({"id": plane.0, "visible": true}),
        );
        assert_eq!(picked(&app), Some(PlaneRef::Plane(plane)), "{purpose:?}");
        run(
            &mut app,
            "feature.visibility",
            json!({"id": plane.0, "visible": false}),
        );
        app.escape();
    }
}

// ----- sketch to feature: auto hide ---------------------------------------

#[test]
fn starting_an_extrude_hides_its_sketch_and_cancelling_brings_it_back() {
    let (mut h, mut app, sc) = browser_app();
    let sketch = sc.sketches[0];
    run(&mut app, "select.set", json!({"features": [sketch.0]}));
    app.start_extrude();
    assert!(app.dialog.is_some(), "the extrude dialog opens");
    assert!(
        feature_hidden(&app, sketch),
        "the sketch is hidden by the feature"
    );
    assert!(!feature_hidden(&app, sc.sketches[1]));
    h.settle(&mut app, 3);
    // Cancel forgets the feature, and the sketch is shown again.
    app.escape();
    assert!(app.dialog.is_none());
    assert!(!feature_hidden(&app, sketch));
    assert!(app.session.document.profile_consumers(sketch).is_empty());

    // With the preference off the sketch stays.
    run(
        &mut app,
        "preferences.set",
        json!({"auto_hide_sketch": false}),
    );
    app.start_extrude();
    assert!(app.dialog.is_some());
    assert!(!feature_hidden(&app, sketch));
}

// ----- pictures ------------------------------------------------------------

/// Dumps a picture of the viewport menu with a body selected, and of the
/// menu of a sketch chip in the timeline, when `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_visibility_menus() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    let (mut h, mut app, sc) = browser_app();
    run(
        &mut app,
        "select.set",
        json!({"bodies": [body_id_to_string(sc.body)]}),
    );
    h.settle(&mut app, 5);
    let centre = app.viewport_rect.center();
    right_click_at(&mut h, &mut app, centre);
    h.settle(&mut app, 10);
    let img = h.app_frame(&mut app);
    img.crop(centre.x as usize - 10, centre.y as usize - 10, 260, 260)
        .save_png(&dir.join("viewport-menu.png"), 2);
    app.escape();
    key_press(&mut h, &mut app, Key::Escape, Modifiers::NONE);
    let chip = crate::ui::marked(&h.ctx, ("timeline_feature", sc.sketches[0].0))
        .unwrap()
        .center();
    right_click_at(&mut h, &mut app, chip);
    h.settle(&mut app, 10);
    let img = h.app_frame(&mut app);
    img.crop(chip.x as usize - 40, chip.y as usize - 200, 220, 260)
        .save_png(&dir.join("timeline-menu.png"), 2);
}

/// Dumps a picture of the browser, with every folder open and some light
/// bulbs off, when `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_browser_bulbs() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    for ppp in [1.0f32, 2.0] {
        let (mut h, mut app) = new_app(ppp);
        box_body(&mut app);
        let first = finished_sketch(&mut app);
        let second = finished_sketch(&mut app);
        plane_feature(&mut app, "30");
        let upper = plane_feature(&mut app, "60");
        run(
            &mut app,
            "preferences.set",
            json!({"auto_hide_sketch": false}),
        );
        run(
            &mut app,
            "sketch.visibility",
            json!({"sketch": second.0, "visible": false}),
        );
        run(
            &mut app,
            "feature.visibility",
            json!({"id": upper.0, "visible": false}),
        );
        app.origin.planes[1] = false;
        app.origin.axes[2] = false;
        app.session.selection.clear();
        h.settle(&mut app, 5);
        for folder in ["Origin", "Construction"] {
            click_mark(&mut h, &mut app, "folder", folder);
        }
        h.settle(&mut app, 30);
        let img = h.app_frame(&mut app);
        let px = |v: f32| (v * ppp) as usize;
        img.crop(0, px(100.0), px(235.0), px(420.0))
            .save_png(&dir.join(format!("browser-bulbs@{ppp}.png")), 1);
        // The two bulbs of the sketches, enlarged.
        let a = marked(&h.ctx, ("bulb", format!("sketch:{}", first.0))).unwrap();
        let b = marked(&h.ctx, ("bulb", format!("sketch:{}", second.0))).unwrap();
        let both = a.union(b).expand(3.0);
        img.crop(
            px(both.left()),
            px(both.top()),
            px(both.width()),
            px(both.height()),
        )
        .save_png(&dir.join(format!("bulbs-enlarged@{ppp}.png")), 10);
    }
}
