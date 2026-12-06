//! Insert SVG / Insert DXF, driven through the real application headless.

use super::view::Projector;
use super::*;
use crate::app::{CadApp, PlanePick};
use crate::headless::{Headless, enter_sketch, new_app, pointer_button, pointer_move};
use crate::sketch_mode::gizmo::Handle;
use cad_io::drawing::heal::IssueKind;
use egui::{Event, Key, Modifiers, Pos2, Rect};
use std::sync::atomic::AtomicUsize;

// ----- fixtures -----------------------------------------------------------

/// A 100 × 50 mm page whose view box is 200 × 100 user units, with a
/// rectangle covering it (ISV-04).
const SVG_DECLARED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="100mm" height="50mm" viewBox="0 0 200 100">
  <rect id="page" x="0" y="0" width="200" height="100" fill="none" stroke="#000"/>
</svg>"##;

/// A 96 × 96 square without units (ISV-05).
const SVG_PIXELS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96">
  <rect x="0" y="0" width="96" height="96" fill="#000"/>
</svg>"##;

/// An 80 × 40 mm outline in four LINEs whose last one stops 0.004 short
/// (CUT), a circle (ENGRAVE) and a line on a layer that is off (HIDDEN).
const DXF: &str = "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLAYER\n0\nLAYER\n2\nHIDDEN\n70\n0\n62\n-7\n0\nENDTAB\n0\nENDSEC\n\
0\nSECTION\n2\nENTITIES\n\
0\nLINE\n8\nCUT\n10\n0\n20\n0\n11\n80\n21\n0\n\
0\nLINE\n8\nCUT\n10\n80\n20\n0\n11\n80\n21\n40\n\
0\nLINE\n8\nCUT\n10\n80\n20\n40\n11\n0\n21\n40\n\
0\nLINE\n8\nCUT\n10\n0\n20\n40\n11\n0\n21\n0.004\n\
0\nCIRCLE\n8\nENGRAVE\n10\n40\n20\n20\n40\n5\n\
0\nLINE\n8\nHIDDEN\n10\n0\n20\n50\n11\n80\n21\n50\n\
0\nENDSEC\n0\nEOF\n";

/// A file in a directory of its own for this test.
fn file(name: &str, content: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "deuteriumcad_insert_{}_{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, content).unwrap();
    p
}

// ----- driving the application ---------------------------------------------

fn step(h: &mut Headless, app: &mut CadApp, events: Vec<Event>) {
    let mut frame = eframe::Frame::_new_kittest();
    h.run_with(events, |ui| eframe::App::ui(app, ui, &mut frame));
}

fn key(h: &mut Headless, app: &mut CadApp, k: Key) {
    let ev = |pressed| Event::Key {
        key: k,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    step(h, app, vec![ev(true)]);
    step(h, app, vec![ev(false)]);
    h.settle(app, 1);
}

fn click(h: &mut Headless, app: &mut CadApp, at: Pos2) {
    // Far enough from the last click not to make a double click.
    h.settle(app, 30);
    step(h, app, vec![pointer_move(at.x, at.y)]);
    step(h, app, vec![pointer_button(at.x, at.y, true)]);
    step(h, app, vec![pointer_button(at.x, at.y, false)]);
    h.settle(app, 2);
}

fn drag(h: &mut Headless, app: &mut CadApp, from: Pos2, to: Pos2) {
    h.settle(app, 30);
    step(h, app, vec![pointer_move(from.x, from.y)]);
    step(h, app, vec![pointer_button(from.x, from.y, true)]);
    for i in 1..=8 {
        let p = from + (to - from) * (i as f32 / 8.0);
        step(h, app, vec![pointer_move(p.x, p.y)]);
    }
    step(h, app, vec![pointer_button(to.x, to.y, false)]);
    h.settle(app, 2);
}

/// Where the dialog painted `text` (the first string that starts with it).
fn text_at(h: &mut Headless, app: &mut CadApp, text: &str) -> Rect {
    h.app_texts_with(app, Vec::new())
        .into_iter()
        .find(|t| t.text.starts_with(text))
        .unwrap_or_else(|| panic!("no text {text:?} painted"))
        .rect
}

/// Frames until the read is done.
fn wait_ready(h: &mut Headless, app: &mut CadApp) {
    for _ in 0..2000 {
        h.settle(app, 1);
        match &app.insert {
            Some(st) if st.ready().is_some() => {
                h.settle(app, 2);
                return;
            }
            Some(_) => std::thread::sleep(std::time::Duration::from_millis(2)),
            None => panic!("the dialog closed: {}", app.status),
        }
    }
    panic!("the file was not read");
}

fn open(h: &mut Headless, app: &mut CadApp, name: &str, content: &str) -> PathBuf {
    let p = file(name, content);
    open_path(app, &p);
    wait_ready(h, app);
    p
}

fn ready(app: &CadApp) -> &Ready {
    app.insert.as_ref().and_then(InsertDrawing::ready).unwrap()
}

fn ready_mut(app: &mut CadApp) -> &mut Ready {
    app.insert
        .as_mut()
        .and_then(InsertDrawing::ready_mut)
        .unwrap()
}

fn close_to(a: f64, b: f64, rel: f64) -> bool {
    (a - b).abs() <= rel * b.abs().max(1.0)
}

/// Screen position of a sketch point of the dialog's plane.
fn screen(app: &CadApp, uv: Vec2) -> Pos2 {
    let st = app.insert.as_ref().unwrap();
    let frame = target_frame(app, &st.target).unwrap();
    let ppp = 1.0;
    Projector::new(app, &frame, &Affine2::IDENTITY, app.viewport_rect, ppp)
        .at(uv)
        .unwrap()
}

/// The size of the active sketch's geometry.
fn sketch_size(app: &CadApp) -> Vec2 {
    let id = app.session.active_sketch.unwrap();
    let bb = app.session.document.sketch(id).unwrap().sketch.bbox();
    bb.max - bb.min
}

// ----- entry points ----------------------------------------------------------

#[test]
fn ribbon_menu_and_search_offer_insert_svg_and_dxf_in_both_modes() {
    let (mut h, mut app) = new_app(1.0);
    for sketch in [false, true] {
        if sketch {
            enter_sketch(&mut h, &mut app);
        }
        h.settle(&mut app, 2);
        for name in ["Insert SVG", "Insert DXF"] {
            let r = crate::ui::marked(&h.ctx, ("ribbon", name))
                .unwrap_or_else(|| panic!("no {name} button (sketch {sketch})"));
            assert!(
                app.viewport_rect.top() >= r.bottom() - 1.0,
                "{name} in the ribbon"
            );
            // Headless: no native dialog, the status bar says so (IMP-24).
            let logged = app.session.log.len();
            click(&mut h, &mut app, r.center());
            assert!(app.insert.is_none());
            let said = app.session.log[logged..].join("\n");
            assert!(
                said.contains(name) && said.contains("file dialogs are off"),
                "{said}"
            );
        }
        // The spacebar search lists both (IMP-23).
        app.palette.open_at(&app.session);
        app.palette.query = "insert".into();
        let titles = crate::dialogs::palette_titles(&app);
        assert!(titles.iter().any(|t| t == "Insert SVG"), "{titles:?}");
        assert!(titles.iter().any(|t| t == "Insert DXF"), "{titles:?}");
        app.palette.open = false;
    }
}

#[test]
fn a_dropped_or_chosen_file_of_another_kind_is_refused() {
    let (_h, mut app) = new_app(1.0);
    open_path(&mut app, Path::new("C:/somewhere/model.step"));
    assert!(app.insert.is_none());
    assert!(app.status.contains("not an SVG or DXF"), "{}", app.status);
    assert_eq!(format_of(Path::new("a.SVGZ")), Some(Format::Svg));
    assert_eq!(format_of(Path::new("a.dxf")), Some(Format::Dxf));
}

// ----- the dialog --------------------------------------------------------------

#[test]
fn svg_opens_centred_with_declared_units_and_a_preview() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    open(&mut h, &mut app, "page.svg", SVG_DECLARED);
    let r = ready(&app);
    assert!(matches!(r.drawing.units.source, UnitSource::Declared(_)));
    // ISV-04: 100 × 50 mm; ISV-02: centred on the sketch origin.
    let size = r.size();
    assert!(
        close_to(size.x, 100.0, 1e-9) && close_to(size.y, 50.0, 1e-9),
        "{size}"
    );
    let (lo, hi) = r.cache.bounds.unwrap();
    assert!(((lo + hi) * 0.5).length() < 1e-9);
    // The preview is drawn: flattened curves, in the dialog's window.
    assert_eq!(r.cache.flat.len(), r.cache.healed.curves.len());
    assert!(r.cache.flat.iter().all(|p| p.len() >= 2));
    assert!(
        h.ctx
            .memory(|m| m.area_rect(egui::Id::new(dialog::WINDOW)))
            .is_some()
    );
    let texts: Vec<String> = h
        .app_texts_with(&mut app, Vec::new())
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert!(
        texts.iter().any(|t| t.starts_with("Declared units")),
        "{texts:?}"
    );
    assert!(texts.iter().any(|t| t == "Insert SVG"), "the title");
    // The camera framed the preview once: its centre is on screen.
    let c = screen(&app, Vec2::ZERO);
    assert!(
        app.viewport_rect.contains(c),
        "{c:?} {:?}",
        app.viewport_rect
    );
}

#[test]
fn units_change_the_size_without_reading_again() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    open(&mut h, &mut app, "pixels.svg", SVG_PIXELS);
    let r = ready(&app);
    assert!(matches!(r.drawing.units.source, UnitSource::Assumed(_)));
    assert!(close_to(r.size().x, 25.4, 1e-9), "{}", r.size());
    let texts: Vec<String> = h
        .app_texts_with(&mut app, Vec::new())
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert!(
        texts.iter().any(|t| t.starts_with("No units in the file")),
        "{texts:?}"
    );
    // ISV-05: 72 px/in makes it 33.867 mm; the drawing is not read again.
    let shapes = ready(&app).drawing.shapes.clone();
    ready_mut(&mut app).opts.units = Some(PX72);
    h.settle(&mut app, 2);
    let r = ready(&app);
    assert_eq!(r.drawing.shapes, shapes);
    assert!(
        close_to(r.size().x, 96.0 * 25.4 / 72.0, 1e-9),
        "{}",
        r.size()
    );
    // OK inserts it at that size.
    key(&mut h, &mut app, Key::Enter);
    assert!(app.insert.is_none(), "{}", app.status);
    let s = sketch_size(&app);
    assert!(close_to(s.x, 33.866_666_666, 1e-6), "{s}");
}

#[test]
fn illustrator_files_are_assumed_at_72_dpi() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    let svg = SVG_PIXELS.replace(
        "<svg ",
        "<!-- Generator: Adobe Illustrator 27.0.0 -->\n<svg ",
    );
    open(&mut h, &mut app, "ai.svg", &svg);
    let r = ready(&app);
    assert!(
        close_to(r.size().x, 96.0 * 25.4 / 72.0, 1e-9),
        "{}",
        r.size()
    );
    match &r.drawing.units.source {
        UnitSource::Assumed(s) => assert!(s.contains("72") && s.contains("Illustrator")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn width_and_height_with_and_without_the_lock() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    open(&mut h, &mut app, "part.dxf", DXF);
    let r = ready_mut(&mut app);
    assert_eq!(r.opts.anchor, Anchor::Origin, "DXF keeps its origin");
    let s = r.size();
    assert!(
        close_to(s.x, 80.0, 1e-9) && close_to(s.y, 40.0, 1e-9),
        "{s}"
    );
    // IMP-10: Width 120 locked → 120 × 60; unlocked, Height 50 → 120 × 50.
    r.set_size(0, 120.0);
    r.refresh(false);
    let s = r.size();
    assert!(
        close_to(s.x, 120.0, 1e-12) && close_to(s.y, 60.0, 1e-12),
        "{s}"
    );
    r.opts.lock_aspect = false;
    r.set_size(1, 50.0);
    r.refresh(false);
    let s = r.size();
    assert!(
        close_to(s.x, 120.0, 1e-12) && close_to(s.y, 50.0, 1e-12),
        "{s}"
    );
    h.settle(&mut app, 1);
    key(&mut h, &mut app, Key::Enter);
    assert!(app.insert.is_none(), "{}", app.status);
    let s = sketch_size(&app);
    assert!(
        close_to(s.x, 120.0, 1e-9) && close_to(s.y, 50.0, 1e-9),
        "{s}"
    );
}

#[test]
fn skew_rotation_and_mirror_place_the_preview_where_the_command_puts_it() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    let path = open(&mut h, &mut app, "part.dxf", DXF);
    let r = ready_mut(&mut app);
    r.opts.layers = vec![false; r.opts.layers.len()];
    let cut = r
        .drawing
        .layers
        .iter()
        .position(|l| l.name == "CUT")
        .unwrap();
    r.opts.layers[cut] = true;
    r.opts.skew = [15.0, 0.0];
    r.opts.rotate = 30.0;
    r.opts.mirror = [true, false];
    r.opts.at = Vec2::new(5.0, -3.0);
    r.refresh(false);
    let args = r.args(&path);
    let (lo, hi) = r.cache.bounds.unwrap();
    let healed_nodes: Vec<Point2> = r
        .cache
        .healed
        .nodes
        .iter()
        .map(|q| r.cache.e.apply(*q))
        .collect();
    // The preview's nodes are where the command's are.
    let v = app.run("sketch.inspect_drawing", args).unwrap();
    let size = &v["bounds"]["size"];
    assert!(
        close_to(size[0].as_f64().unwrap(), hi.x - lo.x, 1e-9),
        "{size}"
    );
    assert!(
        close_to(size[1].as_f64().unwrap(), hi.y - lo.y, 1e-9),
        "{size}"
    );
    let min = &v["bounds"]["min"];
    let nlo = healed_nodes
        .iter()
        .fold(Point2::splat(f64::INFINITY), |a, b| a.min(*b));
    // (The command rounds positions to 1e-6.)
    assert!(
        (min[0].as_f64().unwrap() - nlo.x).abs() < 1e-6,
        "{min} {nlo}"
    );
    assert!(
        (min[1].as_f64().unwrap() - nlo.y).abs() < 1e-6,
        "{min} {nlo}"
    );
    // The skew shows in the size: the outline is no longer 80 × 40.
    assert!((hi.y - lo.y - 40.0).abs() > 1.0, "turned and skewed");
}

#[test]
fn layers_list_counts_and_hidden_layers_start_unchecked() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    open(&mut h, &mut app, "part.dxf", DXF);
    let r = ready(&app);
    let idx = |n: &str| r.drawing.layers.iter().position(|l| l.name == n).unwrap();
    let (cut, engrave, hidden) = (idx("CUT"), idx("ENGRAVE"), idx("HIDDEN"));
    assert!(r.opts.layers[cut] && r.opts.layers[engrave]);
    assert!(
        !r.opts.layers[hidden],
        "an off layer starts unchecked (IDX-04)"
    );
    let all = r.cache.healed.curves.len();
    assert_eq!(all, 5, "four lines and the circle");
    let texts: Vec<String> = h
        .app_texts_with(&mut app, Vec::new())
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert!(texts.iter().any(|t| t == "CUT (4)"), "{texts:?}");
    assert!(
        texts.iter().any(|t| t == "HIDDEN (1) · hidden in the file"),
        "{texts:?}"
    );
    // Unchecking ENGRAVE drops the circle from the preview and the insert.
    let rect = text_at(&mut h, &mut app, "ENGRAVE (1)");
    click(&mut h, &mut app, rect.left_center() - egui::vec2(10.0, 0.0));
    let r = ready(&app);
    assert!(!r.opts.layers[engrave]);
    assert_eq!(r.cache.healed.curves.len(), 4);
    key(&mut h, &mut app, Key::Enter);
    let id = app.session.active_sketch.unwrap();
    let sk = &app.session.document.sketch(id).unwrap().sketch;
    assert_eq!(sk.curves().count(), 4, "only CUT");
}

#[test]
fn close_gaps_button_raises_the_tolerance_just_enough() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    open(&mut h, &mut app, "part.dxf", DXF);
    // The default tolerance (0.01 mm) closes the 0.004 mm gap.
    let r = ready_mut(&mut app);
    assert!(r.opts.tolerance_auto && close_to(r.opts.tolerance, 0.01, 1e-12));
    assert_eq!(r.cache.healed.stats.open_ends, 0);
    assert_eq!(r.cache.healed.stats.gaps_closed, 1);
    // IMP-04: at 0.001 mm the gap is listed with its size …
    r.opts.tolerance = 0.001;
    r.opts.tolerance_auto = false;
    r.refresh(false);
    let gap = r
        .cache
        .healed
        .issues
        .iter()
        .find_map(|i| match i.kind {
            IssueKind::Gap { size } => Some(size),
            _ => None,
        })
        .expect("a gap");
    assert!(close_to(gap, 0.004, 1e-9), "{gap}");
    h.settle(&mut app, 2);
    // … and the button closes it.
    let rect = text_at(&mut h, &mut app, "Close gaps up to");
    click(&mut h, &mut app, rect.center());
    let r = ready(&app);
    assert!(
        r.opts.tolerance > 0.004 && r.opts.tolerance < 0.0045,
        "{}",
        r.opts.tolerance
    );
    assert_eq!(r.cache.healed.stats.open_ends, 0);
    assert!(
        !r.cache
            .healed
            .issues
            .iter()
            .any(|i| matches!(i.kind, IssueKind::Gap { .. }))
    );
}

#[test]
fn clicking_an_issue_zooms_the_view_to_it() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    open(&mut h, &mut app, "part.dxf", DXF);
    let r = ready_mut(&mut app);
    r.opts.tolerance = 0.001;
    r.opts.tolerance_auto = false;
    r.refresh(false);
    h.settle(&mut app, 2);
    let before = app.camera.goal();
    // The roomier tool dialog scrolls its diagnostics below the size fields.
    let scroll_at = text_at(&mut h, &mut app, "Size").center();
    for _ in 0..8 {
        if h.app_texts_with(&mut app, Vec::new())
            .iter()
            .any(|t| t.text.starts_with("Gap "))
        {
            break;
        }
        step(
            &mut h,
            &mut app,
            vec![
                pointer_move(scroll_at.x, scroll_at.y),
                Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    phase: egui::TouchPhase::Move,
                    delta: egui::vec2(0.0, -160.0),
                    modifiers: Modifiers::NONE,
                },
            ],
        );
        h.settle(&mut app, 6);
    }
    let rect = text_at(&mut h, &mut app, "Gap ");
    click(&mut h, &mut app, rect.center());
    let st = app.insert.as_ref().unwrap();
    let i = st.selected_issue.expect("the issue is highlighted");
    let r = ready(&app);
    let at = r.cache.e.apply(r.cache.healed.issues[i].at);
    let frame = target_frame(&app, &st.target).unwrap();
    let goal = app.camera.goal();
    assert!(
        goal.target.distance(frame.uv_to_world(at)) < 1e-6,
        "{:?}",
        goal.target
    );
    assert!(goal.distance < before.distance, "zoomed in");
}

#[test]
fn ok_inserts_in_one_undo_step_and_selects_the_new_curves() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    let depth = app.session.document.undo_depth();
    open(&mut h, &mut app, "part.dxf", DXF);
    let rect = text_at(&mut h, &mut app, "OK");
    click(&mut h, &mut app, rect.center());
    assert!(app.insert.is_none(), "{}", app.status);
    assert_eq!(app.session.document.undo_depth(), depth + 1);
    let id = app.session.active_sketch.unwrap();
    let sk = &app.session.document.sketch(id).unwrap().sketch;
    assert_eq!(sk.curves().count(), 5);
    assert_eq!(app.session.selection.sketch_entities.len(), 5);
    assert!(
        app.status.starts_with("Insert DXF: 5 curves") && app.status.contains("profiles"),
        "{}",
        app.status
    );
    // IMP-01: one Ctrl+Z takes it all away.
    app.run("document.undo", json!({})).unwrap();
    let sk = &app.session.document.sketch(id).unwrap().sketch;
    assert_eq!(sk.curves().count(), 0);
}

#[test]
fn cancel_and_esc_leave_nothing_behind() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    let depth = app.session.document.undo_depth();
    let entities = |app: &CadApp| {
        let id = app.session.active_sketch.unwrap();
        app.session
            .document
            .sketch(id)
            .unwrap()
            .sketch
            .entities
            .len()
    };
    let before = entities(&app);
    open(&mut h, &mut app, "part.dxf", DXF);
    let rect = text_at(&mut h, &mut app, "Cancel");
    click(&mut h, &mut app, rect.center());
    assert!(app.insert.is_none());
    open(&mut h, &mut app, "part.dxf", DXF);
    key(&mut h, &mut app, Key::Escape);
    assert!(app.insert.is_none());
    assert_eq!(app.session.document.undo_depth(), depth);
    assert_eq!(entities(&app), before);
    assert!(app.session.active_sketch.is_some(), "still in the sketch");
}

#[test]
fn model_mode_puts_the_drawing_on_a_new_sketch_on_the_picked_plane() {
    let (mut h, mut app) = new_app(1.0);
    let features = app.session.document.features().len();
    let depth = app.session.document.undo_depth();
    open(&mut h, &mut app, "page.svg", SVG_DECLARED);
    let st = app.insert.as_ref().unwrap();
    assert_eq!(st.target, Target::Plane(PlaneRef::XY));
    assert_eq!(
        app.plane_pick,
        Some(PlanePick::InsertDrawing),
        "asks for a plane"
    );
    // A plane is clicked (as the viewport does it).
    app.finish_plane_pick(PlanePick::InsertDrawing, PlaneRef::YZ);
    assert_eq!(app.plane_pick, None);
    assert_eq!(
        app.insert.as_ref().unwrap().target,
        Target::Plane(PlaneRef::YZ)
    );
    h.settle(&mut app, 2);
    key(&mut h, &mut app, Key::Enter);
    assert!(app.insert.is_none(), "{}", app.status);
    assert_eq!(app.session.document.features().len(), features + 1);
    assert_eq!(app.session.document.undo_depth(), depth + 1);
    let id = app.session.active_sketch.expect("the new sketch is active");
    let frame = app.session.document.plane_of(id).unwrap();
    assert!(frame.z.distance(cad_math::DVec3::X) < 1e-12, "on YZ");
    assert_eq!(app.session.selection.sketch_entities.len(), 4);
}

#[test]
fn cancel_while_reading_stops_the_reader() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    let depth = app.session.document.undo_depth();
    let stopped = Arc::new(AtomicBool::new(false));
    let flag = stopped.clone();
    // A reader that never finishes on its own.
    let slow: ReadFn = Box::new(move |p: &Progress| {
        let mut f = 0.0f32;
        loop {
            f = (f + 0.001).min(0.99);
            if p.report(f).is_err() {
                flag.store(true, Ordering::Relaxed);
                return Err("cancelled".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    });
    open_with(&mut app, PathBuf::from("big.svg"), Format::Svg, slow);
    h.settle(&mut app, 3);
    let texts: Vec<String> = h
        .app_texts_with(&mut app, Vec::new())
        .into_iter()
        .map(|t| t.text)
        .collect();
    assert!(texts.iter().any(|t| t == "Reading big.svg…"), "{texts:?}");
    // The UI keeps running while the reader works.
    let rect = text_at(&mut h, &mut app, "Cancel");
    click(&mut h, &mut app, rect.center());
    assert!(app.insert.is_none());
    for _ in 0..2000 {
        if stopped.load(Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(stopped.load(Ordering::Relaxed), "the reader saw the cancel");
    assert_eq!(app.session.document.undo_depth(), depth);
}

#[test]
fn manipulator_moves_turns_and_scales() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    open(&mut h, &mut app, "page.svg", SVG_DECLARED);
    h.settle(&mut app, 2);
    // The square in the middle moves the drawing.
    let from = screen(&app, Vec2::ZERO);
    drag(&mut h, &mut app, from, from + egui::vec2(60.0, -30.0));
    let at = ready(&app).opts.at;
    assert!(at.x > 1.0 && at.y > 1.0, "{at}");
    assert!(app.insert.as_ref().unwrap().drag.is_none());
    // A corner scales about the anchor.
    let r = ready(&app);
    let (lo, hi) = r.cache.local_bounds.unwrap();
    // (The lower left one: the dialog covers the upper right of the view.)
    let corner = screen(&app, r.cache.e.apply(lo));
    let toward = screen(&app, r.cache.e.apply(lo * 1.5));
    let scale = r.cache.scale;
    drag(&mut h, &mut app, corner, toward);
    let r = ready(&app);
    assert!(r.cache.scale > scale * 1.3, "{} → {}", scale, r.cache.scale);
    assert!(close_to(
        r.size().x / r.size().y,
        (hi.x - lo.x) / (hi.y - lo.y),
        1e-9
    ));
    // The ring turns it, in whole degrees.
    let ring = {
        let st = app.insert.as_ref().unwrap();
        let frame = target_frame(&app, &st.target).unwrap();
        let upp = app.camera.pixel_size_at(frame.uv_to_world(r.opts.at));
        // Halfway between the arrows, in the lower-left quadrant clear of
        // the tool dialog as well as the inspector.
        r.opts.at
            + Vec2::from_angle(-3.0 * std::f64::consts::FRAC_PI_4)
                * (crate::sketch_mode::gizmo::RING as f64 * upp)
    };
    let start = screen(&app, ring);
    let center = screen(&app, ready(&app).opts.at);
    let end = center + (start - center).rot90();
    drag(&mut h, &mut app, start, end);
    let rot = ready(&app).opts.rotate;
    assert!((rot.abs() - 90.0).abs() <= 3.0, "{rot}");
    assert_eq!(rot, rot.round());
    // Esc during a drag puts the values back.
    let before = ready(&app).opts.clone();
    let p = screen(&app, ready(&app).opts.at);
    h.settle(&mut app, 30);
    step(&mut h, &mut app, vec![pointer_move(p.x, p.y)]);
    step(&mut h, &mut app, vec![pointer_button(p.x, p.y, true)]);
    for i in 1..=4 {
        let q = p + egui::vec2(10.0 * i as f32, 0.0);
        step(&mut h, &mut app, vec![pointer_move(q.x, q.y)]);
    }
    assert!(matches!(
        app.insert.as_ref().unwrap().drag.as_ref().map(|d| d.grip),
        Some(Grip::Gizmo(Handle::Center))
    ));
    key(&mut h, &mut app, Key::Escape);
    assert_eq!(ready(&app).opts, before);
    assert!(app.insert.is_some(), "the first Esc only ends the drag");
}

#[test]
fn scale_by_reference_makes_two_picked_ends_the_typed_distance_apart() {
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    open(&mut h, &mut app, "part.dxf", DXF);
    h.settle(&mut app, 2);
    let rect = text_at(&mut h, &mut app, "Scale by reference");
    click(&mut h, &mut app, rect.center());
    assert!(app.insert.as_ref().unwrap().reference.armed);
    // The two ends of the left edge (40 long), clicked a few points off:
    // they snap. (The dialog covers the right of the view.)
    let r = ready(&app);
    let a = screen(&app, r.cache.m.apply(Point2::new(0.0, 0.0))) + egui::vec2(3.0, 2.0);
    let b = screen(&app, r.cache.m.apply(Point2::new(0.0, 40.0))) + egui::vec2(-2.0, 3.0);
    click(&mut h, &mut app, a);
    click(&mut h, &mut app, b);
    let st = app.insert.as_mut().unwrap();
    assert!(!st.reference.armed);
    assert_eq!(st.reference.points.len(), 2);
    let measured =
        view::reference_distance(ready(&app), &app.insert.as_ref().unwrap().reference.points)
            .unwrap();
    assert!(close_to(measured, 40.0, 1e-9), "{measured}");
    let st = app.insert.as_mut().unwrap();
    st.reference.distance = 50.0;
    h.settle(&mut app, 2);
    let rect = text_at(&mut h, &mut app, "Apply");
    click(&mut h, &mut app, rect.center());
    let r = ready(&app);
    assert!(close_to(r.size().y, 50.0, 1e-9), "{}", r.size());
    assert!(close_to(r.size().x, 100.0, 1e-9), "{}", r.size());
    key(&mut h, &mut app, Key::Enter);
    let s = sketch_size(&app);
    // IMP-11: the picked ends are 50 apart after the insert.
    assert!(close_to(s.y, 50.0, 1e-9), "{s}");
}

#[test]
fn a_drawing_of_ten_thousand_segments_previews_within_a_frame_budget() {
    // 2,500 small squares of four segments each, one path.
    let mut d = String::from(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="500mm" height="500mm" viewBox="0 0 500 500"><path d=""#,
    );
    for i in 0..50 {
        for j in 0..50 {
            let (x, y) = (i as f64 * 10.0, j as f64 * 10.0);
            d += &format!("M{x} {y}h6v6h-6z");
        }
    }
    d += r#""/></svg>"#;
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    open(&mut h, &mut app, "grid.svg", &d);
    let r = ready(&app);
    assert_eq!(r.cache.healed.curves.len(), 10_000);
    assert_eq!(r.cache.healed.stats.closed_loops, 2_500);
    // Moving the drawing does not heal again.
    let generation = r.cache.generation;
    ready_mut(&mut app).opts.at = Vec2::new(10.0, 0.0);
    let t = std::time::Instant::now();
    h.settle(&mut app, 3);
    let per_frame = t.elapsed() / 3;
    assert_eq!(ready(&app).cache.generation, generation);
    eprintln!("10 000 segments: {per_frame:?} per frame");
    assert!(per_frame.as_secs_f64() < 1.0, "{per_frame:?}");
}

/// Pictures of the dialog and its preview when `DEUTERIUMCAD_PREVIEW_DIR` is set.
#[test]
fn preview_insert_dialog() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    let (mut h, mut app) = new_app(1.0);
    enter_sketch(&mut h, &mut app);
    open(&mut h, &mut app, "part.dxf", DXF);
    let r = ready_mut(&mut app);
    r.opts.tolerance = 0.001;
    r.opts.tolerance_auto = false;
    r.opts.rotate = 10.0;
    r.refresh(false);
    h.settle(&mut app, 3);
    h.app_frame(&mut app)
        .save_png(&dir.join("insert-dialog.png"), 1);
}
