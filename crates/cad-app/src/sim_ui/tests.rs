//! The SIMULATION studies in the headless application, Generative Design
//! from the ribbon button to an outcome body
//! (`docs/behaviour/generative.md` GD-01 to GD-09).

use super::*;
use crate::headless::{Headless, new_app, pointer_button, pointer_move};
use crate::ui::marked;
use cad_math::DVec3;
use std::time::{Duration, Instant};

#[test]
fn a_static_study_colours_its_body() {
    let (mut h, mut app) = new_app(1.0);
    let r = app
        .run(
            "model.box",
            json!({"corner": [0.0, 0.0, 0.0], "size": [100, 10, 10]}),
        )
        .unwrap();
    let b = r["feature"]["created"][0].as_str().unwrap().to_string();
    let faces = app.run("body.faces", json!({"body": b})).unwrap();
    let name = |x: f64| {
        let f = faces["faces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| (f["normal"][0].as_f64().unwrap() - x).abs() < 1e-9)
            .unwrap();
        format!("{b}/{}", f["name"].as_str().unwrap())
    };
    crate::ui::run_action(&mut app, crate::ui_design::STATIC_STRESS.action);
    let d = app.sim_dialog.as_mut().expect("the study window opens");
    d.fixed.push(name(-1.0));
    d.loads
        .push(FaceSet::vector(vec![name(1.0)], [0.0, 0.0, -100.0]));
    d.resolution = 30.0;
    let a = args(d);
    assert_eq!(a["body"], json!(b), "the study's body is that of its faces");
    let v = app.run("simulate.static", a).unwrap();
    assert!(summary(&v).contains("max stress"));
    h.settle(&mut app, 2);
    let frame = app.build_frame();
    let coloured = frame
        .draws
        .iter()
        .any(|d| d.key & (1 << 63) != 0 && Some(d.key) == app.sim_uploaded);
    assert!(coloured, "the body is drawn with the result's colours");
    let _ = app.run("simulate.clear", json!({}));
    let frame = app.build_frame();
    assert!(frame.draws.iter().all(|d| Some(d.key) != app.sim_uploaded));
}

// ---------------------------------------------------------------------
// Generative Design from the user's seat
// ---------------------------------------------------------------------

/// A wall bracket: two wall pads, a boss 60 mm out that carries the load,
/// and a block in the way.
struct Bracket {
    h: Headless,
    app: CadApp,
    low: String,
    high: String,
    boss: String,
    block: String,
}

fn new_box(app: &mut CadApp, corner: [f64; 3], size: [f64; 3]) -> String {
    let r = app
        .run("model.box", json!({"corner": corner, "size": size}))
        .unwrap();
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

fn bracket() -> Bracket {
    let (mut h, mut app) = new_app(1.0);
    let low = new_box(&mut app, [0.0, -12.0, 0.0], [4.0, 24.0, 10.0]);
    let high = new_box(&mut app, [0.0, -12.0, 40.0], [4.0, 24.0, 10.0]);
    let boss = new_box(&mut app, [60.0, -6.0, 18.0], [12.0, 12.0, 12.0]);
    let block = new_box(&mut app, [24.0, -20.0, 20.0], [14.0, 40.0, 8.0]);
    app.session.selection.clear();
    app.run("view.fit", json!({})).unwrap();
    h.settle(&mut app, 4);
    Bracket {
        h,
        app,
        low,
        high,
        boss,
        block,
    }
}

fn id(s: &str) -> BodyId {
    cad_api::parse_body_id(&json!(s)).unwrap()
}

/// The screen point (points) of a model point.
fn screen_of(app: &CadApp, p: DVec3) -> Option<egui::Pos2> {
    let px = app.camera.project(p)?.0;
    let r = app.viewport_rect;
    let ppp = crate::highlight::pixels_per_point(app);
    Some(egui::pos2(
        r.min.x + px.x as f32 / ppp,
        r.min.y + px.y as f32 / ppp,
    ))
}

fn click_at(h: &mut Headless, app: &mut CadApp, p: egui::Pos2) {
    h.app_frame_with(app, vec![pointer_move(p.x, p.y)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, true)]);
    h.app_frame_with(app, vec![pointer_button(p.x, p.y, false)]);
    h.settle(app, 2);
}

fn click_mark(s: &mut Bracket, key: impl std::hash::Hash + std::fmt::Debug + Copy) {
    // Where it stands once the window has settled to its size.
    s.h.settle(&mut s.app, 2);
    let r = marked(&s.h.ctx, key).unwrap_or_else(|| panic!("{key:?} is drawn"));
    click_at(&mut s.h, &mut s.app, r.center());
}

/// How many pixels of the canvas (clear of the study window) are painted
/// in `c`: the glyphs (the 3D viewport itself is not drawn here).
fn painted(s: &mut Bracket, c: egui::Color32) -> usize {
    let img = s.h.app_frame(&mut s.app);
    let window = marked(&s.h.ctx, ("sim_dialog", "window")).unwrap_or(egui::Rect::NOTHING);
    let r = s.app.viewport_rect;
    let near = |a: u8, b: u8| (a as i32 - b as i32).abs() <= 6;
    let mut n = 0;
    for y in r.min.y as usize..(r.max.y as usize).min(img.height) {
        for x in r.min.x as usize..(r.max.x as usize).min(img.width) {
            if window.contains(egui::pos2(x as f32, y as f32)) {
                continue;
            }
            let p = img.pixel(x, y);
            if near(p[0], c.r()) && near(p[1], c.g()) && near(p[2], c.b()) {
                n += 1;
            }
        }
    }
    n
}

fn dialog(s: &Bracket) -> &SimDialog {
    s.app.sim_dialog.as_ref().expect("the study window is open")
}

/// SIMULATION > Generative Design, as a user clicks it.
fn open_from_ribbon(s: &mut Bracket) {
    let tab = marked(&s.h.ctx, ("ribbon_tab", "SIMULATION")).expect("the SIMULATION tab");
    click_at(&mut s.h, &mut s.app, tab.center());
    let b = marked(&s.h.ctx, ("ribbon", "Generative Design")).expect("its button");
    click_at(&mut s.h, &mut s.app, b.center());
}

fn view(s: &mut Bracket, orient: &str) {
    s.app.run("view.orient", json!({ "view": orient })).unwrap();
    s.app.run("view.fit", json!({})).unwrap();
    s.h.settle(&mut s.app, 2);
}

/// A point of the viewport, clear of the windows and the navigation gizmo, where
/// a click lands on `body` (on its face whose outward normal is `normal`
/// when given), as the camera stands now.
fn visible_spot(s: &Bracket, body: &str, normal: Option<DVec3>) -> Option<egui::Pos2> {
    let b = id(body);
    let c = s.app.scene.bodies.get(&b)?;
    let window = marked(&s.h.ctx, ("sim_dialog", "window")).unwrap_or(egui::Rect::NOTHING);
    let blocked = |p: egui::Pos2| {
        !s.app.viewport_rect.shrink(4.0).contains(p)
            || window.expand(4.0).contains(p)
            || s.app.view_gizmo_rect.expand(4.0).contains(p)
            || s.app.nav_bar_rect.expand(4.0).contains(p)
    };
    let hidden = |_: BodyId| false;
    let ppp = crate::highlight::pixels_per_point(&s.app) as f64;
    for (fid, range) in &c.faces {
        let n = c.body.face_normal_at(*fid, cad_math::Vec2::ZERO);
        if normal.is_some_and(|w| n.dot(w) < 0.99) {
            continue;
        }
        for t in c.indices[range.start as usize..range.end as usize]
            .as_chunks::<3>()
            .0
        {
            let p = (c.positions[t[0] as usize]
                + c.positions[t[1] as usize]
                + c.positions[t[2] as usize])
                / 3.0;
            let Some(at) = screen_of(&s.app, p) else {
                continue;
            };
            if blocked(at) {
                continue;
            }
            let r = s.app.viewport_rect;
            let px =
                cad_math::DVec2::new((at.x - r.min.x) as f64 * ppp, (at.y - r.min.y) as f64 * ppp);
            let hit = crate::pick::pick(&s.app.scene, &s.app.camera, px, &hidden, 0.0);
            if hit.is_some_and(|h| h.body == b && h.face == Some(*fid)) {
                return Some(at);
            }
        }
    }
    None
}

/// Turns the view until `body` (its face with outward normal `normal`)
/// can be clicked and clicks it.
fn click_on(s: &mut Bracket, body: &str, normal: Option<[f64; 3]>) {
    let normal = normal.map(DVec3::from_array);
    if let Some(at) = visible_spot(s, body, normal) {
        click_at(&mut s.h, &mut s.app, at);
        return;
    }
    // Turned, and smaller and to the left of the study window, as a user
    // would move the view.
    for v in ["iso", "front", "back", "left", "right", "top", "bottom"] {
        for (zoom, shift) in [(1.0, 0.0), (2.0, 0.6), (3.0, 1.2)] {
            view(s, v);
            let c = &mut s.app.camera;
            c.distance *= zoom;
            let w = c.half_height() * c.viewport.x / c.viewport.y.max(1.0);
            c.target += c.right() * (w * shift * 0.5);
            s.h.settle(&mut s.app, 1);
            if let Some(at) = visible_spot(s, body, normal) {
                click_at(&mut s.h, &mut s.app, at);
                return;
            }
        }
    }
    panic!("{body} ({normal:?}) is hidden from every view");
}

fn click_body(s: &mut Bracket, body: &str) {
    let b = body.to_string();
    click_on(s, &b, None);
}

fn click_face(s: &mut Bracket, body: &str, normal: [f64; 3]) {
    let b = body.to_string();
    click_on(s, &b, Some(normal));
}

/// The study set up through the window: the pads and the boss as
/// preserves, the block as an obstacle, the wall faces fixed, 1000 N
/// down on the boss.
fn set_up(s: &mut Bracket) {
    open_from_ribbon(s);
    for b in [s.low.clone(), s.high.clone(), s.boss.clone()] {
        click_body(s, &b);
    }
    assert_eq!(dialog(s).preserves.len(), 3, "{}", s.app.status);
    click_mark(s, ("sim_field", Slot::Obstacles.key()));
    let block = s.block.clone();
    click_body(s, &block);
    click_mark(s, ("sim_field", Slot::Fixed.key()));
    for b in [s.low.clone(), s.high.clone()] {
        click_face(s, &b, [-1.0, 0.0, 0.0]);
    }
    assert_eq!(dialog(s).fixed.len(), 2, "{}", s.app.status);
    click_mark(s, ("sim_dialog", "add_force"));
    let boss = s.boss.clone();
    click_face(s, &boss, [0.0, 0.0, 1.0]);
    assert_eq!(dialog(s).loads[0].faces.len(), 1, "{}", s.app.status);
    view(s, "iso");
    let d = s.app.sim_dialog.as_mut().unwrap();
    d.loads[0].magnitude = 1000.0;
    d.resolution = 16.0;
    // Coarse and quick: a generous mass target keeps the design connected.
    d.volume_fraction = 0.3;
    d.iterations = 8.0;
}

/// Frames until the running study ends (at most `limit`).
fn until_done(s: &mut Bracket, limit: Duration) -> usize {
    let t = Instant::now();
    let mut frames = 0;
    while dialog(s).job.is_some() {
        assert!(t.elapsed() < limit, "the study did not finish in {limit:?}");
        s.h.settle(&mut s.app, 1);
        frames += 1;
        std::thread::sleep(Duration::from_millis(5));
    }
    frames
}

#[test]
fn gd_01_the_ribbon_button_opens_the_window_with_the_selection() {
    let mut s = bracket();
    s.app.session.selection.bodies = vec![id(&s.low), id(&s.high)];
    open_from_ribbon(&mut s);
    let d = dialog(&s);
    assert_eq!(d.study, Study::Generative);
    assert_eq!(d.preserves, vec![s.low.clone(), s.high.clone()]);
    assert_eq!(
        d.active,
        Some(Slot::Fixed),
        "the next empty field takes the clicks"
    );
    assert!(s.app.status.starts_with("Fixed:"), "{}", s.app.status);
    // Nothing selected: Preserve Geometry asks first.
    let mut s = bracket();
    open_from_ribbon(&mut s);
    assert_eq!(dialog(&s).active, Some(Slot::Preserves));
    assert!(
        s.app.status.starts_with("Preserve Geometry:"),
        "{}",
        s.app.status
    );
    let texts: Vec<String> =
        s.h.app_texts_with(&mut s.app, vec![])
            .into_iter()
            .map(|t| t.text)
            .collect();
    for want in [
        "Preserve Geometry",
        "Obstacle Geometry",
        "Fixed",
        "+ Force",
        "Generate",
    ] {
        assert!(texts.iter().any(|t| t == want), "{want} in {texts:?}");
    }
    // The command search opens the same window, not a form of raw
    // arguments.
    s.app.sim_dialog = None;
    crate::dialogs::run_named(&mut s.app, "generate.design");
    assert!(s.app.dialog.is_none());
    assert_eq!(dialog(&s).study, Study::Generative);
    crate::dialogs::run_named(&mut s.app, "simulate.static");
    assert_eq!(dialog(&s).study, Study::Static);
}

#[test]
fn gd_02_clicks_on_bodies_fill_preserve_and_obstacle_geometry() {
    let mut s = bracket();
    open_from_ribbon(&mut s);
    let (low, high, boss, block) = (
        s.low.clone(),
        s.high.clone(),
        s.boss.clone(),
        s.block.clone(),
    );
    // A click anywhere on a body takes the body, a second one removes it.
    click_body(&mut s, &low);
    assert_eq!(dialog(&s).preserves, vec![low.clone()], "{}", s.app.status);
    click_body(&mut s, &boss);
    assert_eq!(dialog(&s).preserves.len(), 2);
    click_body(&mut s, &low);
    assert_eq!(dialog(&s).preserves, vec![boss.clone()]);
    assert!(
        s.app.session.selection.bodies.is_empty() && s.app.session.selection.faces.is_empty(),
        "the clicks went to the field"
    );
    // The field says what it holds; × empties it.
    let texts = s.h.app_texts_with(&mut s.app, vec![]);
    let name = s.app.session.body_name(id(&boss));
    assert!(texts.iter().any(|t| t.text == name), "{name}");
    click_mark(&mut s, ("sim_clear", Slot::Preserves.key()));
    assert!(dialog(&s).preserves.is_empty());
    // Obstacle Geometry takes a body out of the preserves.
    click_body(&mut s, &boss);
    click_mark(&mut s, ("sim_field", Slot::Obstacles.key()));
    assert_eq!(dialog(&s).active, Some(Slot::Obstacles));
    click_body(&mut s, &block);
    click_body(&mut s, &boss);
    let d = dialog(&s);
    assert_eq!(d.obstacles, vec![block.clone(), boss.clone()]);
    assert!(d.preserves.is_empty(), "a body is one or the other");
    // Green preserves, red obstacles on the canvas.
    click_mark(&mut s, ("sim_field", Slot::Preserves.key()));
    click_body(&mut s, &low);
    let frame = s.app.build_frame();
    let tinted = |key: u64, c: [f32; 3]| {
        frame.highlights.iter().any(|d| {
            d.key == key
                && d.range.is_none()
                && frame.objects[d.object as usize].color[..3] == c[..]
        })
    };
    let key = |b: &str| s.app.scene.bodies[&id(b)].key;
    assert!(tinted(key(&low), canvas::PRESERVE));
    assert!(tinted(key(&block), canvas::OBSTACLE));
    assert!(!tinted(key(&high), canvas::PRESERVE));
    // Esc ends the picking; the window stays.
    s.app.escape();
    assert!(dialog(&s).active.is_none());
    click_body(&mut s, &high);
    assert_eq!(dialog(&s).preserves.len(), 1, "no field takes clicks");
}

#[test]
fn gd_03_fixed_faces_go_on_preserves() {
    let mut s = bracket();
    s.app.session.selection.bodies = vec![id(&s.boss)];
    open_from_ribbon(&mut s);
    let (high, boss) = (s.high.clone(), s.boss.clone());
    // A face of a body that is not a preserve is refused.
    click_face(&mut s, &high, [0.0, 0.0, 1.0]);
    assert!(dialog(&s).fixed.is_empty());
    assert!(
        s.app.status.contains("not preserve geometry"),
        "{}",
        s.app.status
    );
    // The boss's top is taken, as a face of it.
    click_face(&mut s, &boss, [0.0, 0.0, 1.0]);
    let d = dialog(&s);
    assert_eq!(d.fixed.len(), 1, "{}", s.app.status);
    assert!(d.fixed[0].starts_with(&format!("{boss}/")));
    // A fixed face is no load.
    click_mark(&mut s, ("sim_dialog", "add_force"));
    assert_eq!(dialog(&s).active, Some(Slot::Load(0)));
    click_face(&mut s, &boss, [0.0, 0.0, 1.0]);
    assert!(dialog(&s).loads[0].faces.is_empty());
    assert!(s.app.status.contains("not both"), "{}", s.app.status);
    // Amber with a padlock on the canvas.
    let frame = s.app.build_frame();
    assert!(frame.highlights.iter().any(|d| {
        d.range.is_some() && frame.objects[d.object as usize].color[..3] == canvas::FIXED[..]
    }));
    assert!(painted(&mut s, Slot::Fixed.color()) > 20, "a padlock");
}

#[test]
fn gd_04_a_force_has_a_direction_and_arrows() {
    let mut s = bracket();
    s.app.session.selection.bodies = vec![id(&s.boss)];
    open_from_ribbon(&mut s);
    let boss = s.boss.clone();
    click_mark(&mut s, ("sim_dialog", "add_force"));
    click_face(&mut s, &boss, [0.0, 0.0, 1.0]);
    let force = |s: &Bracket| canvas::force_of(&s.app, &dialog(s).loads[0]).unwrap();
    let near = |a: DVec3, b: DVec3| (a - b).length() < 1e-6;
    // Normal (the default) pushes into the top: down.
    assert!(
        near(force(&s), DVec3::new(0.0, 0.0, -100.0)),
        "{:?}",
        force(&s)
    );
    click_mark(&mut s, ("sim_flip", 1));
    assert!(near(force(&s), DVec3::new(0.0, 0.0, 100.0)));
    click_mark(&mut s, ("sim_flip", 1));
    // Along a planar face: the boss's +x face.
    click_mark(&mut s, ("sim_direction", 1, "Along"));
    assert_eq!(dialog(&s).active, Some(Slot::Direction(0)));
    assert!(canvas::force_of(&s.app, &dialog(&s).loads[0]).is_none());
    click_face(&mut s, &boss, [1.0, 0.0, 0.0]);
    let f = force(&s);
    assert!(
        near(f, DVec3::new(100.0, 0.0, 0.0)),
        "{f:?}, {}",
        s.app.status
    );
    assert_eq!(dialog(&s).active, None, "one pick fills it");
    // Vectors: the components, keeping the force.
    click_mark(&mut s, ("sim_direction", 1, "Vectors"));
    assert_eq!(dialog(&s).loads[0].along, Along::Vectors);
    assert!(near(force(&s), f));
    // The arrows are blue, with the magnitude written by them.
    assert!(painted(&mut s, Slot::Load(0).color()) > 40, "arrows");
    let texts = s.h.app_texts_with(&mut s.app, vec![]);
    assert!(texts.iter().any(|t| t.text == "100 N"), "the magnitude");
    // The command takes the load as the window shows it.
    let a = args(dialog(&s));
    assert_eq!(a["loads"][0]["force"], json!(f.to_array()));
}

#[test]
fn gd_05_generate_waits_for_what_is_missing() {
    let mut s = bracket();
    open_from_ribbon(&mut s);
    let why = |s: &Bracket| precheck(&s.app, dialog(s)).err().unwrap_or_default();
    assert!(
        why(&s).starts_with("Select Preserve Geometry"),
        "{}",
        why(&s)
    );
    let texts = s.h.app_texts_with(&mut s.app, vec![]);
    assert!(
        texts
            .iter()
            .any(|t| t.text.contains("Select Preserve Geometry"))
    );
    // Generate is off: a click on it starts nothing.
    click_mark(&mut s, ("sim_dialog", "run"));
    assert!(dialog(&s).job.is_none());
    let (low, boss) = (s.low.clone(), s.boss.clone());
    click_body(&mut s, &low);
    click_body(&mut s, &boss);
    assert!(why(&s).starts_with("Add a Fixed constraint"), "{}", why(&s));
    click_mark(&mut s, ("sim_field", Slot::Fixed.key()));
    click_face(&mut s, &low, [-1.0, 0.0, 0.0]);
    assert!(why(&s).starts_with("Add a load"), "{}", why(&s));
    click_mark(&mut s, ("sim_dialog", "add_force"));
    assert!(why(&s).starts_with("Load 1 has no faces"), "{}", why(&s));
    click_face(&mut s, &boss, [0.0, 0.0, 1.0]);
    assert_eq!(why(&s), "");
    click_mark(&mut s, ("sim_direction", 1, "Along"));
    assert!(
        why(&s).starts_with("Load 1 has no direction"),
        "{}",
        why(&s)
    );
    click_mark(&mut s, ("sim_direction", 1, "Normal"));
    assert_eq!(why(&s), "");
    // A fixed face whose body stopped being a preserve is named.
    let d = s.app.sim_dialog.as_mut().unwrap();
    d.preserves.retain(|b| *b == boss);
    assert!(why(&s).contains("not on preserve geometry"), "{}", why(&s));
    assert_eq!(s.app.session.document.features().len(), 4, "nothing ran");
}

#[test]
fn gd_06_generate_runs_while_the_frames_go_on_and_cancel_adds_nothing() {
    let mut s = bracket();
    set_up(&mut s);
    assert_eq!(precheck(&s.app, dialog(&s)), Ok(String::new()));
    let features = s.app.session.document.features().len();
    // A long study, cancelled after a few frames.
    s.app.sim_dialog.as_mut().unwrap().iterations = 200.0;
    click_mark(&mut s, ("sim_dialog", "run"));
    assert!(dialog(&s).job.is_some(), "{}", dialog(&s).report);
    let t = Instant::now();
    let mut frames = 0;
    while frames < 3 || dialog(&s).job.as_ref().unwrap().progress.iterations().0 < 1 {
        s.h.settle(&mut s.app, 1);
        frames += 1;
        assert!(t.elapsed() < Duration::from_secs(120));
        assert!(
            dialog(&s).job.is_some(),
            "still designing: {}",
            dialog(&s).report
        );
    }
    let texts = s.h.app_texts_with(&mut s.app, vec![]);
    assert!(
        texts
            .iter()
            .any(|t| t.text.starts_with("Optimizing: iteration")),
        "the progress bar"
    );
    click_mark(&mut s, ("sim_dialog", "cancel"));
    until_done(&mut s, Duration::from_secs(60));
    assert!(
        dialog(&s).report.starts_with("Cancelled"),
        "{}",
        dialog(&s).report
    );
    assert_eq!(s.app.session.document.features().len(), features);
    // A short one runs to the end; frames are drawn meanwhile.
    s.app.sim_dialog.as_mut().unwrap().iterations = 8.0;
    let depth = s.app.session.document.undo_depth();
    click_mark(&mut s, ("sim_dialog", "run"));
    let frames = until_done(&mut s, Duration::from_secs(300));
    assert!(frames >= 1, "the frames went on while it designed");
    let d = dialog(&s);
    assert!(
        d.report.contains("mass") && d.report.contains("safety factor"),
        "{}",
        d.report
    );
    assert_eq!(s.app.session.document.features().len(), features + 1);
    assert_eq!(
        s.app.session.document.undo_depth(),
        depth + 1,
        "one undo step"
    );
    let outcome = d.outcome.expect("the outcome");
    assert!(s.app.session.document.body(outcome).unwrap().is_mesh());
    assert_eq!(s.app.session.selection.bodies, vec![outcome], "selected");
    s.h.settle(&mut s.app, 2);
    assert!(s.app.scene.bodies.contains_key(&outcome), "drawn");
}

#[test]
fn gd_07_the_outcome_converts_to_a_solid() {
    let mut s = bracket();
    set_up(&mut s);
    s.app.sim_dialog.as_mut().unwrap().resolution = 20.0;
    click_mark(&mut s, ("sim_dialog", "run"));
    until_done(&mut s, Duration::from_secs(300));
    assert!(dialog(&s).outcome.is_some(), "{}", dialog(&s).report);
    let at = marked(&s.h.ctx, ("sim_dialog", "convert")).expect("Convert to B-rep");
    assert!(
        at.max.y < crate::headless::SCREEN.y,
        "on the screen: {at:?}"
    );
    click_mark(&mut s, ("sim_dialog", "convert"));
    let d = dialog(&s);
    assert!(
        d.report.starts_with("Converted"),
        "{} / {} / convert at {at:?}, window {:?}",
        d.report,
        s.app.status,
        marked(&s.h.ctx, ("sim_dialog", "window"))
    );
    let solid = s
        .app
        .session
        .document
        .bodies()
        .iter()
        .find(|(_, b)| !b.is_mesh() && !b.is_sheet() && b.faces.len() > 6)
        .map(|(id, _)| *id);
    assert!(solid.is_some(), "a solid of many faces");
}

#[test]
fn gd_09_a_study_of_the_timeline_is_edited_in_its_window() {
    let mut s = bracket();
    set_up(&mut s);
    click_mark(&mut s, ("sim_dialog", "run"));
    until_done(&mut s, Duration::from_secs(300));
    let outcome = dialog(&s).outcome.unwrap();
    let mass = |s: &Bracket| {
        let r = s.app.session.document.result(outcome.feature).unwrap();
        r.metrics.iter().find(|(k, _)| k == "mass_g").unwrap().1
    };
    let before = mass(&s);
    // Closed, then opened again from the timeline.
    s.app.sim_dialog = None;
    crate::form::edit_or_dialog(&mut s.app, outcome.feature);
    s.h.settle(&mut s.app, 2);
    assert!(
        s.app.dialog.is_none(),
        "the study window, not the feature dialog"
    );
    let d = dialog(&s);
    assert_eq!(d.editing, Some(outcome.feature));
    assert_eq!(d.preserves.len(), 3);
    assert_eq!(d.obstacles, vec![s.block.clone()]);
    assert_eq!(d.fixed.len(), 2);
    assert_eq!(d.loads[0].magnitude, 1000.0);
    s.app.sim_dialog.as_mut().unwrap().volume_fraction = 0.45;
    let features = s.app.session.document.features().len();
    click_mark(&mut s, ("sim_dialog", "run"));
    assert!(dialog(&s).job.is_some());
    until_done(&mut s, Duration::from_secs(300));
    assert_eq!(s.app.session.document.features().len(), features, "edited");
    assert!(mass(&s) > before, "more material: {} vs {before}", mass(&s));
}

/// `DEUTERIUMCAD_PREVIEW_DIR=target/preview cargo test -p cad-app preview`:
/// the study step by step, the viewport drawn by the CPU stand-in.
#[test]
fn preview_generative_design() {
    let Some(dir) = crate::headless::output_dir() else {
        return;
    };
    crate::headless::draw_viewport();
    let mut s = bracket();
    let shot = |s: &mut Bracket, name: &str| {
        s.h.settle(&mut s.app, 2);
        s.h.app_frame(&mut s.app).save_png(&dir.join(name), 1);
    };
    shot(&mut s, "generative-0-model.png");
    open_from_ribbon(&mut s);
    view(&mut s, "iso");
    shot(&mut s, "generative-1-window.png");
    for b in [s.low.clone(), s.high.clone(), s.boss.clone()] {
        click_body(&mut s, &b);
    }
    click_mark(&mut s, ("sim_field", Slot::Obstacles.key()));
    let block = s.block.clone();
    click_body(&mut s, &block);
    view(&mut s, "iso");
    shot(&mut s, "generative-2-preserves-obstacle.png");
    s.app.sim_dialog = None;
    set_up(&mut s);
    // The defaults but a coarser resolution.
    let d = s.app.sim_dialog.as_mut().unwrap();
    d.resolution = 24.0;
    d.iterations = 25.0;
    d.volume_fraction = GENERATIVE_MASS_TARGET;
    shot(&mut s, "generative-3-loads.png");
    click_mark(&mut s, ("sim_dialog", "run"));
    s.h.settle(&mut s.app, 3);
    shot(&mut s, "generative-4-running.png");
    let t = Instant::now();
    until_done(&mut s, Duration::from_secs(600));
    eprintln!(
        "generative preview: {:.1} s, {}",
        t.elapsed().as_secs_f64(),
        dialog(&s).report
    );
    shot(&mut s, "generative-5-outcome.png");
    let (inputs, outcome) = (
        [
            s.low.clone(),
            s.high.clone(),
            s.boss.clone(),
            s.block.clone(),
        ],
        dialog(&s).outcome,
    );
    if outcome.is_some() {
        for b in inputs {
            s.app
                .run("body.visibility", json!({"body": b, "visible": false}))
                .unwrap();
        }
        s.app.session.selection.clear();
        shot(&mut s, "generative-6-outcome-alone.png");
    }
}
