//! Tests of the navigation gizmo: its geometry, picking and turns, then the
//! real application driven through the headless harness.

use super::*;
use crate::camera::{Camera, TRANSITION_SECONDS};
use crate::headless::{self, Headless, new_app, pointer_button, pointer_move};
use egui::Event;
use serde_json::json;

/// The 24 axis-aligned camera orientations: every world axis to look
/// along, with every world axis across it up.
fn axis_aligned_orientations() -> Vec<DQuat> {
    let axes = [
        DVec3::X,
        DVec3::NEG_X,
        DVec3::Y,
        DVec3::NEG_Y,
        DVec3::Z,
        DVec3::NEG_Z,
    ];
    let mut out = Vec::new();
    for f in axes {
        for u in axes {
            if f.dot(u) == 0.0 {
                out.push(view_rotation(f, u));
            }
        }
    }
    assert_eq!(out.len(), 24);
    out
}

/// Orientations the geometry tests turn the gizmo to: the axis-aligned
/// ones, the isometric view and a few arbitrary orbits.
fn orientations() -> Vec<DQuat> {
    let mut out = axis_aligned_orientations();
    out.push(StandardView::Iso.rotation());
    let mut c = Camera::default();
    for i in 0..12 {
        c.orbit(DVec2::new(37.0 * i as f64, 23.0 * (i % 5) as f64 - 40.0));
        out.push(c.rotation);
    }
    out
}

fn same_rotation(a: DQuat, b: DQuat) -> bool {
    (a.dot(b).abs() - 1.0).abs() < 1e-9
}

/// The camera's forward and up directions.
fn axes(q: DQuat) -> (DVec3, DVec3) {
    (q * DVec3::NEG_Z, q * DVec3::Y)
}

fn close(a: DVec3, b: DVec3) -> bool {
    (a - b).length() < 1e-9
}

/// NAV-06 (the table of views).
#[test]
fn each_end_looks_from_its_side_with_the_standard_up() {
    for e in AxisEnd::ALL {
        let q = e.view().rotation();
        let pose = Pose {
            target: DVec3::ZERO,
            distance: 1.0,
            rotation: q,
        };
        assert!(looks_at(&pose, e), "{e:?}");
        assert!(!looks_at(&pose, e.opposite()), "{e:?}");
        assert_eq!(e.opposite().opposite(), e);
        assert_eq!(e.opposite().axis(), e.axis());
        assert_ne!(e.opposite().is_positive(), e.is_positive());
        let (f, u) = axes(q);
        assert!(close(f, -e.direction()), "{e:?} looks towards the centre");
        let up = match e {
            AxisEnd::PosZ => DVec3::Y,
            AxisEnd::NegZ => DVec3::NEG_Y,
            _ => DVec3::Z,
        };
        assert!(close(u, up), "{e:?}: up {u:?}");
    }
    let views = AxisEnd::ALL.map(|e| (e.label(), e.view()));
    assert_eq!(
        views,
        [
            ("X", StandardView::Right),
            ("\u{2212}X", StandardView::Left),
            ("Y", StandardView::Back),
            ("\u{2212}Y", StandardView::Front),
            ("Z", StandardView::Top),
            ("\u{2212}Z", StandardView::Bottom),
        ]
    );
}

/// NAV-14 (the corner views).
#[test]
fn each_corner_looks_from_its_corner_with_z_up() {
    let center = pos2(300.0, 200.0);
    let mut names = std::collections::HashSet::new();
    for c in Corner::ALL {
        let q = c.rotation();
        let (f, u) = axes(q);
        assert!(close(f, -c.direction()), "{c:?} looks towards the centre");
        // +Z points up the screen: the camera's right stays level.
        assert!((q * DVec3::X).z.abs() < 1e-12, "{c:?}");
        assert!(u.z > 0.0, "{c:?}");
        let pose = Pose {
            target: DVec3::ZERO,
            distance: 1.0,
            rotation: q,
        };
        assert!(looks_from_corner(&pose, c), "{c:?}");
        for other in Corner::ALL.into_iter().filter(|o| *o != c) {
            assert!(!looks_from_corner(&pose, other), "{c:?} {other:?}");
        }
        assert!(AxisEnd::ALL.into_iter().all(|e| !looks_at(&pose, e)));
        assert_eq!(c.opposite().opposite(), c);
        assert!(close(c.opposite().direction(), -c.direction()));
        assert!(names.insert(c.name()), "{}", c.name());
        // An isometric view: the three axes on the corner's side are
        // foreshortened alike, and the patch of the corner looked from is
        // in the middle, in front of everything.
        let view = GizmoView::new(q, center);
        let reach = (2.0f32 / 3.0).sqrt() * AXIS;
        for (i, &s) in c.0.iter().enumerate() {
            let e = AxisEnd::ALL[2 * i + usize::from(s < 0)];
            let d = view.end(e).at.distance(center);
            assert!((d - reach).abs() < 1e-3, "{c:?} {e:?} {d}");
        }
        assert!(view.corner(c).at.distance(center) < 1e-3);
        assert_eq!(view.pick(center), Some(Pick::Corner(c)));
    }
    assert_eq!(Corner([1, -1, 1]).name(), "Top Front Right");
    assert_eq!(Corner([-1, 1, -1]).name(), "Bottom Back Left");
    assert_eq!(Corner([1, -1, 1]).label(), "+X\u{2212}Y+Z");
}

/// NAV-02.
#[test]
fn the_ends_turn_with_the_camera() {
    let c = Pos2::ZERO;
    // Front: X right, Z up, Y straight into the screen.
    let view = GizmoView::new(StandardView::Front.rotation(), c);
    let at = |e| view.end(e).at.to_vec2();
    assert!((at(AxisEnd::PosX) - vec2(AXIS, 0.0)).length() < 1e-3);
    assert!((at(AxisEnd::PosZ) - vec2(0.0, -AXIS)).length() < 1e-3);
    assert!((at(AxisEnd::NegX) - vec2(-AXIS, 0.0)).length() < 1e-3);
    assert!(at(AxisEnd::PosY).length() < 1e-3);
    assert!(view.end(AxisEnd::PosY).depth > 0.99);
    assert!(view.end(AxisEnd::NegY).depth < -0.99);
    // Top: X right, Y up.
    let view = GizmoView::new(StandardView::Top.rotation(), c);
    assert!((view.end(AxisEnd::PosY).at.to_vec2() - vec2(0.0, -AXIS)).length() < 1e-3);
    // Any orientation: each axis points the way an orthographic camera
    // draws the world axis through its target, foreshortened alike.
    let mut cam = Camera::default();
    cam.ortho = true;
    for d in [
        DVec2::new(70.0, 30.0),
        DVec2::new(-150.0, 90.0),
        DVec2::new(40.0, -60.0),
    ] {
        cam.orbit(d);
        let view = GizmoView::new(cam.rotation, c);
        let (p0, _) = cam.project(cam.target).unwrap();
        let unit = cam.pixel_size() * 40.0;
        for e in AxisEnd::ALL {
            let (p1, _) = cam.project(cam.target + e.direction() * unit).unwrap();
            let screen = vec2((p1.x - p0.x) as f32, (p1.y - p0.y) as f32) / 40.0;
            let tip = view.end(e).at.to_vec2() / AXIS;
            assert!((tip - screen).length() < 1e-3, "{e:?}: {tip:?} {screen:?}");
        }
    }
}

/// NAV-03.
#[test]
fn the_ends_are_painted_back_to_front_and_picked_front_first() {
    let center = pos2(300.0, 200.0);
    for q in orientations() {
        let view = GizmoView::new(q, center);
        let ends = view.ends();
        assert!(ends.windows(2).all(|w| w[0].depth >= w[1].depth));
        // The three ends nearest the viewer can always be clicked, and a
        // click anywhere on an end takes it unless a nearer one covers it.
        for e in &ends[3..] {
            let at = view
                .point_of(e.end)
                .unwrap_or_else(|| panic!("{:?}", e.end));
            assert_eq!(view.pick(at), Some(Pick::End(e.end)));
        }
        for e in &ends {
            if let Some(at) = view.point_of(e.end) {
                assert_eq!(view.pick(at), Some(Pick::End(e.end)));
            }
        }
        // The corner patches are painted among the ends by depth, and the
        // ones on the viewer's side can always be clicked (NAV-14).
        let items = view.items();
        assert_eq!(items.len(), 14);
        assert!(items.windows(2).all(|w| w[0].depth() >= w[1].depth()));
        for c in Corner::ALL {
            if view.corner(c).depth < 0.0 {
                let at = view
                    .point_of_corner(c)
                    .unwrap_or_else(|| panic!("{c:?} {q:?}"));
                assert_eq!(view.pick(at), Some(Pick::Corner(c)));
            }
        }
    }
    // Looking from the front, the front end (−Y) lies over the back end.
    let view = GizmoView::new(StandardView::Front.rotation(), center);
    assert_eq!(view.ends()[5].end, AxisEnd::NegY);
    assert_eq!(view.ends()[0].end, AxisEnd::PosY);
    assert_eq!(view.pick(center), Some(Pick::End(AxisEnd::NegY)));
    assert_eq!(view.point_of(AxisEnd::PosY), None, "hidden behind −Y");
}

/// NAV-01 (the layout of the square).
#[test]
fn the_arrows_sit_around_the_axes_inside_the_box() {
    let center = pos2(300.0, 200.0);
    let rect = Rect::from_center_size(center, Vec2::splat(BOX));
    let buttons = [
        Rect::from_min_size(rect.min, Vec2::splat(BUTTON)),
        Rect::from_min_size(rect.max - Vec2::splat(BUTTON), Vec2::splat(BUTTON)),
    ];
    // Turned any way, the ends stay inside the backdrop, clear of the
    // arrows, which stay clear of the buttons and inside the box.
    let reach = AXIS + END_RADIUS;
    // The corner patches' centres, at most this far from the centre.
    let corners = AXIS * CORNER_AT * 3f32.sqrt();
    const {
        assert!(AXIS + END_RADIUS < BACKDROP);
        // A patch, with the slack a click takes, inside the backdrop.
        assert!(AXIS * CORNER_AT * 1.7321 + (CORNER_HALF + 1.5) * 1.4143 < BACKDROP);
        assert!(BACKDROP < ARROW_AT - ARROW_LEN / 2.0);
        assert!(ARROW_AT + ARROW_LEN / 2.0 < BOX / 2.0);
    }
    for q in orientations() {
        let view = GizmoView::new(q, center);
        for e in view.ends() {
            assert!(e.at.distance(center) + e.radius <= reach + 1e-3);
        }
        for c in Corner::ALL {
            assert!(view.corner(c).at.distance(center) <= corners + 1e-3);
        }
        for a in Arrow::ALL {
            let p = view.arrow_point(a);
            assert_eq!(view.pick(p), Some(Pick::Arrow(a)), "{a:?}");
            let r = Rect::from_center_size(p, Vec2::splat(2.0 * ARROW_PICK));
            assert!(rect.contains_rect(r), "{a:?} {r:?}");
            assert!(buttons.iter().all(|b| !b.intersects(r)), "{a:?} {r:?}");
        }
    }
    // The curved arrows are at the top right, and turn opposite ways.
    let view = GizmoView::new(StandardView::Iso.rotation(), center);
    for a in [Arrow::RollClockwise, Arrow::RollCounterClockwise] {
        let d = view.arrow_point(a) - center;
        assert!(d.x > 10.0 && d.y < -10.0, "{a:?} {d:?}");
    }
    let (cw, ccw) = (ROLL_CLOCKWISE, ROLL_COUNTER);
    assert!(cw.1 > cw.0, "screen angles grow clockwise");
    assert!(ccw.1 < ccw.0);
    // Nothing is picked in the empty corners or between the arrows.
    for p in [
        rect.right_top() + vec2(-4.0, 4.0),
        rect.left_bottom() + vec2(4.0, -4.0),
        center + vec2(-34.0, -34.0),
    ] {
        assert_eq!(view.pick(p), None, "{p:?}");
    }
}

/// NAV-08.
#[test]
fn the_arrows_turn_the_front_view_to_its_neighbours() {
    let front = StandardView::Front.rotation();
    for (a, v) in [
        (Arrow::Up, StandardView::Top),
        (Arrow::Down, StandardView::Bottom),
        (Arrow::Right, StandardView::Right),
        (Arrow::Left, StandardView::Left),
    ] {
        let q = a.turn(front);
        assert!(same_rotation(q, v.rotation()), "{a:?}: {:?}", axes(q));
        assert_eq!(q, v.rotation(), "{a:?} lands exactly");
    }
    // The rolls keep looking from the front; clockwise, what pointed up on
    // the screen (+Z) points right, and X points down.
    let q = Arrow::RollClockwise.turn(front);
    assert!(close(axes(q).0, DVec3::Y));
    assert!(close(q * DVec3::X, DVec3::Z));
    assert!(close(axes(q).1, DVec3::NEG_X));
    let q = Arrow::RollCounterClockwise.turn(front);
    assert!(close(q * DVec3::X, DVec3::NEG_Z));
    assert!(close(axes(q).1, DVec3::X));
}

/// NAV-09.
#[test]
fn turns_from_axis_aligned_views_stay_exact() {
    for q in axis_aligned_orientations() {
        for a in Arrow::ALL {
            let mut r = q;
            for i in 1..=4 {
                r = a.turn(r);
                assert_eq!(snap(r), r, "{a:?} lands on an axis-aligned view");
                assert_eq!(i == 4, r == q, "{a:?} × {i}");
            }
        }
        for (a, b) in [
            (Arrow::Up, Arrow::Down),
            (Arrow::Left, Arrow::Right),
            (Arrow::RollClockwise, Arrow::RollCounterClockwise),
        ] {
            assert_eq!(b.turn(a.turn(q)), q, "{a:?} then {b:?}");
        }
        // Up turns about the screen's horizontal axis: the camera's right
        // stays; Right about its vertical axis: its up stays.
        assert!(close(Arrow::Up.turn(q) * DVec3::X, q * DVec3::X));
        assert!(close(Arrow::Right.turn(q) * DVec3::Y, q * DVec3::Y));
        assert!(close(axes(Arrow::Up.turn(q)).0, -axes(q).1));
        assert!(close(axes(Arrow::Right.turn(q)).0, -(q * DVec3::X)));
    }
    // An orientation off the axes is turned by exactly 90° and not snapped.
    let iso = StandardView::Iso.rotation();
    assert_eq!(snap(iso), iso);
    let q = Arrow::Left.turn(iso);
    assert!((q.angle_between(iso) - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    // A view within a hair of an axis-aligned one snaps onto it.
    let top = StandardView::Top.rotation();
    let nudged = DQuat::from_axis_angle(DVec3::new(1.0, 2.0, 3.0).normalize(), 1e-12) * top;
    assert_ne!(nudged, top);
    assert_eq!(snap(nudged), top);
    assert_eq!(Arrow::Up.turn(Arrow::Down.turn(nudged)), top);
}

/// NAV-04.
#[test]
fn every_label_is_in_the_fonts() {
    let mut h = Headless::new(vec2(100.0, 100.0), 1.0);
    h.frame(|_| {});
    for e in AxisEnd::ALL {
        let font = FontId::proportional(10.0);
        assert!(
            h.ctx.fonts_mut(|f| f.has_glyphs(&font, e.label())),
            "{}",
            e.label()
        );
    }
}

// ---------------------------------------------------------------------
// The application
// ---------------------------------------------------------------------

/// Runs one frame of the application with `events`, without a picture.
fn step(h: &mut Headless, app: &mut CadApp, events: Vec<Event>) {
    let mut frame = eframe::Frame::_new_kittest();
    h.run_with(events, |ui| eframe::App::ui(app, ui, &mut frame));
}

fn click(h: &mut Headless, app: &mut CadApp, at: Pos2) {
    step(h, app, vec![pointer_move(at.x, at.y)]);
    step(h, app, vec![pointer_button(at.x, at.y, true)]);
    step(h, app, vec![pointer_button(at.x, at.y, false)]);
}

/// `click!(h, app, at)`: clicks at `at`, computed before `h` and `app` are
/// borrowed mutably.
macro_rules! click {
    ($h:ident, $app:ident, $at:expr $(,)?) => {{
        let at = $at;
        click(&mut $h, &mut $app, at)
    }};
}

/// `right_click!(h, app, at)`, like [`click!`].
macro_rules! right_click {
    ($h:ident, $app:ident, $at:expr $(,)?) => {{
        let at = $at;
        right_click(&mut $h, &mut $app, at)
    }};
}

fn right_click(h: &mut Headless, app: &mut CadApp, at: Pos2) {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    step(h, app, vec![pointer_move(at.x, at.y)]);
    step(h, app, vec![button(true)]);
    step(h, app, vec![button(false)]);
}

fn key(h: &mut Headless, app: &mut CadApp, key: egui::Key) {
    let event = |pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    step(h, app, vec![event(true)]);
    step(h, app, vec![event(false)]);
}

/// Lets a view transition run to its end.
fn finish_view(h: &mut Headless, app: &mut CadApp) {
    h.settle(app, (TRANSITION_SECONDS * 60.0).ceil() as usize + 3);
    assert!(!app.camera.is_animating(), "the transition ended");
}

/// The gizmo as the application shows it now.
fn gizmo(app: &CadApp) -> GizmoView {
    GizmoView::new(app.camera.rotation, app.view_gizmo_rect.center())
}

/// Where `end` can be clicked on the gizmo now.
fn on_gizmo(app: &CadApp, end: AxisEnd) -> Pos2 {
    gizmo(app)
        .point_of(end)
        .unwrap_or_else(|| panic!("{end:?} is covered"))
}

/// Where `corner`'s patch can be clicked on the gizmo now.
fn on_corner(app: &CadApp, corner: Corner) -> Pos2 {
    gizmo(app)
        .point_of_corner(corner)
        .unwrap_or_else(|| panic!("{corner:?} is covered"))
}

/// Where `arrow` is now.
fn arrow_at(app: &CadApp, arrow: Arrow) -> Pos2 {
    gizmo(app).arrow_point(arrow)
}

/// Moves the pointer to `at` and lets the arrows fade in.
fn hover(h: &mut Headless, app: &mut CadApp, at: Pos2) {
    for _ in 0..((FADE_SECONDS * 60.0).ceil() as usize + 2) {
        step(h, app, vec![pointer_move(at.x, at.y)]);
    }
}

fn marked(h: &Headless, key: impl std::hash::Hash + std::fmt::Debug + Copy) -> Rect {
    ui::marked(&h.ctx, key).unwrap_or_else(|| panic!("{key:?} was not shown"))
}

fn set_view(h: &mut Headless, app: &mut CadApp, v: StandardView) {
    app.camera.set_standard_view(v);
    h.settle(app, 2);
}

/// NAV-01.
#[test]
fn the_gizmo_takes_the_place_of_the_view_buttons() {
    for ppp in [1.0, 1.5] {
        let (_h, app) = new_app(ppp);
        let (vp, r) = (app.viewport_rect, app.view_gizmo_rect);
        assert!((r.width() - BOX).abs() < 0.01 && (r.height() - BOX).abs() < 0.01);
        assert!((r.right() - (vp.right() - VIEWPORT_MARGIN)).abs() < 0.6);
        assert!((r.top() - (vp.top() + VIEWPORT_MARGIN)).abs() < 0.6);
    }
}

/// NAV-06.
#[test]
fn clicking_an_end_turns_smoothly_to_its_view() {
    for ppp in [1.0, 1.5] {
        let (mut h, mut app) = new_app(ppp);
        let before = app.camera.pose();
        click!(h, app, on_gizmo(&app, AxisEnd::PosZ));
        assert!(app.camera.is_animating(), "the view turns smoothly");
        assert_eq!(app.status, "Top view");
        // About half way through, the camera is between the two views.
        h.settle(&mut app, 7);
        let mid = app.camera.rotation;
        assert!(!same_rotation(mid, before.rotation));
        assert!(!same_rotation(mid, StandardView::Top.rotation()));
        finish_view(&mut h, &mut app);
        assert_eq!(app.camera.rotation, StandardView::Top.rotation());
        // The camera turned about the target and kept its distance.
        assert!(app.camera.target.distance(before.target) < 1e-9);
        assert!((app.camera.distance - before.distance).abs() < 1e-9);
    }
    // Every end, from the isometric view.
    let (mut h, mut app) = new_app(1.0);
    for e in AxisEnd::ALL {
        set_view(&mut h, &mut app, StandardView::Iso);
        click!(h, app, on_gizmo(&app, e));
        assert_eq!(app.status, format!("{} view", e.name()));
        finish_view(&mut h, &mut app);
        assert_eq!(app.camera.rotation, e.view().rotation(), "{e:?}");
    }
}

/// NAV-07.
#[test]
fn clicking_the_side_looked_from_turns_to_the_opposite_side() {
    let (mut h, mut app) = new_app(1.0);
    for e in AxisEnd::ALL {
        set_view(&mut h, &mut app, e.view());
        // The end looked from is in the middle, in front of the others.
        let at = on_gizmo(&app, e);
        assert!(at.distance(app.view_gizmo_rect.center()) < 1.0, "{e:?}");
        click!(h, app, at);
        finish_view(&mut h, &mut app);
        assert_eq!(app.camera.rotation, e.opposite().view().rotation(), "{e:?}");
        assert_eq!(app.status, format!("{} view", e.opposite().name()));
    }
    // Seen at an angle a side is not current: it turns to that side.
    set_view(&mut h, &mut app, StandardView::Iso);
    click!(h, app, on_gizmo(&app, AxisEnd::PosX));
    finish_view(&mut h, &mut app);
    assert_eq!(app.camera.rotation, StandardView::Right.rotation());
}

/// NAV-14.
#[test]
fn clicking_a_corner_turns_to_its_isometric_view_then_the_opposite_one() {
    let (mut h, mut app) = new_app(1.0);
    for c in Corner::ALL {
        // From the top or the bottom view the corners on that side show.
        let from = if c.0[2] > 0 {
            StandardView::Top
        } else {
            StandardView::Bottom
        };
        set_view(&mut h, &mut app, from);
        let before = app.camera.pose();
        click!(h, app, on_corner(&app, c));
        assert!(app.camera.is_animating(), "{c:?} turns smoothly");
        assert_eq!(app.status, format!("{} isometric view", c.name()));
        finish_view(&mut h, &mut app);
        assert_eq!(app.camera.rotation, c.rotation(), "{c:?}");
        assert!(app.camera.target.distance(before.target) < 1e-9);
        assert!((app.camera.distance - before.distance).abs() < 1e-9);
        // Looked from, its patch is in the middle: a click turns to the
        // opposite corner.
        let at = on_corner(&app, c);
        assert!(at.distance(app.view_gizmo_rect.center()) < 1.0, "{c:?}");
        click!(h, app, at);
        finish_view(&mut h, &mut app);
        assert_eq!(app.camera.rotation, c.opposite().rotation(), "{c:?}");
        assert_eq!(
            app.status,
            format!("{} isometric view", c.opposite().name())
        );
    }
}

/// NAV-14.
#[test]
fn the_corner_patches_show_quietly_and_light_up_under_the_pointer() {
    let (mut h, mut app) = new_app(1.0);
    set_view(&mut h, &mut app, StandardView::Iso);
    let away = app.viewport_rect.center();
    let brightness = |img: &headless::Image, p: Pos2| {
        let [r, g, b, _] = img.pixel(p.x as usize, p.y as usize);
        r as u32 + g as u32 + b as u32
    };
    let canvas = Look::of(&app).canvas;
    let canvas = canvas.r() as u32 + canvas.g() as u32 + canvas.b() as u32;
    // The patch of the top front left corner, uncovered in this view.
    let c = Corner([-1, -1, 1]);
    let at = gizmo(&app).corner(c).at;
    assert_eq!(gizmo(&app).pick(at), Some(Pick::Corner(c)));
    // Each patch is marked where it is drawn.
    hover(&mut h, &mut app, away);
    for k in Corner::ALL {
        let r = ui::marked(&h.ctx, ("view_gizmo_corner", k.label()))
            .unwrap_or_else(|| panic!("{k:?} was not shown"));
        assert!(r.center().distance(gizmo(&app).corner(k).at) < 0.01);
    }
    // Idle it shows, quieter than an axis end; under the pointer it is
    // picked and lights up.
    let idle = h.app_frame_with(&mut app, vec![pointer_move(away.x, away.y)]);
    let quiet = brightness(&idle, at);
    assert!(quiet > canvas + 60, "{quiet} {canvas}");
    hover(&mut h, &mut app, at);
    assert_eq!(app.view_gizmo.hover, Some(Pick::Corner(c)));
    let hot = h.app_frame_with(&mut app, vec![pointer_move(at.x, at.y)]);
    assert!(
        brightness(&hot, at) > quiet + 120,
        "{}",
        brightness(&hot, at)
    );
}

/// NAV-08.
#[test]
fn each_arrow_turns_the_front_view_to_its_neighbour() {
    let (mut h, mut app) = new_app(1.0);
    for (a, rotation, status) in [
        (Arrow::Up, StandardView::Top.rotation(), "Top view"),
        (Arrow::Down, StandardView::Bottom.rotation(), "Bottom view"),
        (Arrow::Right, StandardView::Right.rotation(), "Right view"),
        (Arrow::Left, StandardView::Left.rotation(), "Left view"),
        (
            Arrow::RollClockwise,
            view_rotation(DVec3::Y, DVec3::NEG_X),
            "Front view, rolled 90°",
        ),
        (
            Arrow::RollCounterClockwise,
            view_rotation(DVec3::Y, DVec3::X),
            "Front view, rolled 90°",
        ),
    ] {
        set_view(&mut h, &mut app, StandardView::Front);
        let at = arrow_at(&app, a);
        hover(&mut h, &mut app, at);
        assert_eq!(app.view_gizmo.hover, Some(Pick::Arrow(a)));
        click!(h, app, at);
        assert!(app.camera.is_animating(), "{a:?} animates");
        assert_eq!(app.status, status);
        finish_view(&mut h, &mut app);
        assert_eq!(app.camera.rotation, rotation, "{a:?}");
    }
}

/// NAV-09.
#[test]
fn four_clicks_on_an_arrow_come_back_exactly() {
    let (mut h, mut app) = new_app(1.0);
    for a in Arrow::ALL {
        set_view(&mut h, &mut app, StandardView::Front);
        let start = app.camera.pose();
        let mut seen = Vec::new();
        for _ in 0..4 {
            click!(h, app, arrow_at(&app, a));
            finish_view(&mut h, &mut app);
            seen.push(app.camera.rotation);
        }
        assert_eq!(app.camera.rotation, start.rotation, "{a:?}");
        assert!(app.camera.target.distance(start.target) < 1e-9);
        assert!((app.camera.distance - start.distance).abs() < 1e-9);
        // Four different views on the way, each axis-aligned.
        for (i, q) in seen.iter().enumerate() {
            assert_eq!(snap(*q), *q);
            assert!(seen[..i].iter().all(|p| !same_rotation(*p, *q)), "{a:?}");
        }
    }
    // Clicks quicker than the animation add up from where it is heading.
    set_view(&mut h, &mut app, StandardView::Front);
    click!(h, app, arrow_at(&app, Arrow::RollClockwise));
    click!(h, app, arrow_at(&app, Arrow::RollClockwise));
    finish_view(&mut h, &mut app);
    assert_eq!(app.camera.rotation, view_rotation(DVec3::Y, DVec3::NEG_Z));
    assert_eq!(app.status, "Front view, rolled 180°");
}

/// NAV-10.
#[test]
fn dragging_the_gizmo_orbits_like_the_viewport() {
    let (mut h, mut app) = new_app(1.0);
    let before = app.camera.pose();
    let azimuth = |f: DVec3| f.y.atan2(f.x);
    // From an end: a drag is not a click.
    let start = on_gizmo(&app, AxisEnd::PosZ);
    step(&mut h, &mut app, vec![pointer_move(start.x, start.y)]);
    step(
        &mut h,
        &mut app,
        vec![pointer_button(start.x, start.y, true)],
    );
    for i in 1..=8 {
        let p = start + vec2(6.0 * i as f32, 0.0);
        step(&mut h, &mut app, vec![pointer_move(p.x, p.y)]);
    }
    let end = start + vec2(48.0, 0.0);
    step(&mut h, &mut app, vec![pointer_button(end.x, end.y, false)]);
    h.settle(&mut app, 2);
    assert!(!app.camera.is_animating(), "a drag is not a click");
    // A drag to the right turns the camera about world Z by −0.008 rad per
    // pixel, as a right-drag in the viewport does (the first pixels decide
    // that it is a drag).
    let turned = azimuth(app.camera.forward()) - azimuth(before.forward());
    assert!(
        (-48.0 * 0.008..-30.0 * 0.008).contains(&turned),
        "turned {turned}"
    );
    assert!(app.camera.target.distance(before.target) < 1e-9);
    assert!((app.camera.forward().z - before.forward().z).abs() < 1e-9);
    // The middle button pans.
    let before = app.camera.pose();
    let start = app.view_gizmo_rect.center();
    let middle = |p: Pos2, pressed| Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Middle,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    step(&mut h, &mut app, vec![pointer_move(start.x, start.y)]);
    step(&mut h, &mut app, vec![middle(start, true)]);
    for i in 1..=8 {
        let p = start + vec2(0.0, 5.0 * i as f32);
        step(&mut h, &mut app, vec![pointer_move(p.x, p.y)]);
    }
    step(
        &mut h,
        &mut app,
        vec![middle(start + vec2(0.0, 40.0), false)],
    );
    assert!(same_rotation(app.camera.rotation, before.rotation));
    assert!(
        app.camera.target.distance(before.target) > 1e-3,
        "it panned"
    );
}

/// NAV-10.
#[test]
fn the_wheel_over_the_gizmo_zooms() {
    let (mut h, mut app) = new_app(1.0);
    let before = app.camera.pose();
    let at = app.view_gizmo_rect.center() + vec2(0.0, 40.0);
    hover(&mut h, &mut app, at);
    step(
        &mut h,
        &mut app,
        vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            phase: egui::TouchPhase::Move,
            delta: vec2(0.0, 120.0),
            modifiers: egui::Modifiers::NONE,
        }],
    );
    hover(&mut h, &mut app, at);
    assert!(
        app.camera.distance < before.distance * 0.9,
        "{} → {}",
        before.distance,
        app.camera.distance
    );
    assert!(same_rotation(app.camera.rotation, before.rotation));
}

/// The fonts' meshes the frame painted inside `r` in `color`.
fn letters_in(h: &mut Headless, app: &mut CadApp, at: Pos2, r: Rect, color: Color32) -> usize {
    h.app_meshes_with(app, vec![pointer_move(at.x, at.y)])
        .iter()
        .filter(|m| m.color == Some(color) && r.contains_rect(m.rect))
        .count()
}

/// NAV-04, NAV-05.
#[test]
fn the_pointer_over_the_gizmo_shows_the_backdrop_arrows_and_labels() {
    let (mut h, mut app) = new_app(1.0);
    set_view(&mut h, &mut app, StandardView::Iso);
    let away = app.viewport_rect.center();
    let up = arrow_at(&app, Arrow::Up);
    let ink = Look::of(&app).ink();
    let brightness = |img: &headless::Image, p: Pos2| {
        let [r, g, b, _] = img.pixel(p.x as usize, p.y as usize);
        r as u32 + g as u32 + b as u32
    };
    // Away from the gizmo: no arrows, no backdrop, no hover.
    hover(&mut h, &mut app, away);
    assert_eq!(app.view_gizmo.hover, None);
    let idle = h.app_frame_with(&mut app, vec![pointer_move(away.x, away.y)]);
    let canvas = Look::of(&app).canvas;
    let canvas = canvas.r() as u32 + canvas.g() as u32 + canvas.b() as u32;
    assert!(brightness(&idle, up).abs_diff(canvas) < 6);
    let backdrop = app.view_gizmo_rect.center() + vec2(-20.0, 30.0);
    assert!(gizmo(&app).pick(backdrop).is_none());
    assert!(brightness(&idle, backdrop).abs_diff(canvas) < 6);
    // Over the gizmo, between its axes: the backdrop and the arrows fade in.
    hover(&mut h, &mut app, backdrop);
    assert_eq!(app.view_gizmo.hover, None);
    let shown = h.app_frame_with(&mut app, vec![pointer_move(backdrop.x, backdrop.y)]);
    assert!(brightness(&shown, backdrop) > canvas + 15, "the backdrop");
    assert!(brightness(&shown, up) > canvas + 200, "the up arrow");
    // The arrow under the pointer is brighter still.
    hover(&mut h, &mut app, up);
    assert_eq!(app.view_gizmo.hover, Some(Pick::Arrow(Arrow::Up)));
    let hot = h.app_frame_with(&mut app, vec![pointer_move(up.x, up.y)]);
    assert!(brightness(&hot, up) > brightness(&shown, up) + 30);
    // A negative end shows its label only under the pointer.
    let neg = on_gizmo(&app, AxisEnd::NegX);
    let circle = Rect::from_center_size(neg, Vec2::splat(2.0 * END_RADIUS + 2.0));
    assert_eq!(letters_in(&mut h, &mut app, backdrop, circle, ink), 0);
    hover(&mut h, &mut app, neg);
    assert_eq!(app.view_gizmo.hover, Some(Pick::End(AxisEnd::NegX)));
    assert_eq!(letters_in(&mut h, &mut app, neg, circle, ink), 1);
    // A positive end always shows its letter.
    let pos = on_gizmo(&app, AxisEnd::PosX);
    let circle = Rect::from_center_size(pos, Vec2::splat(2.0 * END_RADIUS + 2.0));
    assert_eq!(letters_in(&mut h, &mut app, away, circle, ink), 1);
    // The hovered end lights up: its middle turns lighter than its colour.
    hover(&mut h, &mut app, pos);
    let lit = h.app_frame_with(&mut app, vec![pointer_move(pos.x, pos.y)]);
    hover(&mut h, &mut app, away);
    let unlit = h.app_frame_with(&mut app, vec![pointer_move(away.x, away.y)]);
    let off = pos + vec2(0.0, 6.0);
    assert!(brightness(&lit, off) > brightness(&unlit, off) + 40);
    // Over the home button nothing on the gizmo is hovered.
    let home = marked(&h, ("view_gizmo", "home")).center();
    hover(&mut h, &mut app, home);
    assert_eq!(app.view_gizmo.hover, None);
}

/// NAV-11.
#[test]
fn home_returns_to_the_home_view() {
    let (mut h, mut app) = new_app(1.0);
    app.run(
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": ["40", "30", "20"]}),
    )
    .unwrap();
    h.settle(&mut app, 2);
    let home = home_pose(&mut app);
    assert!(same_rotation(home.rotation, StandardView::Iso.rotation()));
    // Away to the top view, then the house.
    click!(h, app, on_gizmo(&app, AxisEnd::PosZ));
    finish_view(&mut h, &mut app);
    app.camera.zoom(3.0, None);
    click!(h, app, marked(&h, ("view_gizmo", "home")).center());
    finish_view(&mut h, &mut app);
    assert_eq!(app.camera.pose(), home);
    // The Home key does the same.
    app.camera.orbit(DVec2::new(120.0, 40.0));
    app.camera.pan(DVec2::new(30.0, 0.0));
    key(&mut h, &mut app, egui::Key::Home);
    finish_view(&mut h, &mut app);
    assert_eq!(app.camera.pose(), home);
    // Fixed Distance: home is this exact camera placement.
    app.camera.set_standard_view(StandardView::Right);
    app.camera.zoom(2.0, None);
    let fixed = app.camera.pose();
    set_home(&mut app, false);
    app.camera.orbit(DVec2::new(-80.0, 10.0));
    key(&mut h, &mut app, egui::Key::Home);
    finish_view(&mut h, &mut app);
    assert_eq!(app.camera.pose(), fixed);
    // Fit to View: the orientation, fitted.
    app.camera.set_standard_view(StandardView::Left);
    set_home(&mut app, true);
    app.camera.set_standard_view(StandardView::Top);
    app.camera.zoom(0.3, None);
    go_home(&mut app, false);
    assert!(same_rotation(
        app.camera.rotation,
        StandardView::Left.rotation()
    ));
    assert!((app.camera.distance - home.distance).abs() < 1e-9);
    assert!(app.camera.target.distance(home.target) < 1e-9);
    // Reset Home: the isometric view again.
    reset_home(&mut app);
    go_home(&mut app, false);
    assert_eq!(app.camera.pose(), home);
    // The bridge's "home" goes there at once.
    app.camera.set_standard_view(StandardView::Back);
    app.run("view.orient", json!({"view": "home"})).unwrap();
    assert!(!app.camera.is_animating());
    assert_eq!(app.camera.pose(), home);
}

/// NAV-12.
#[test]
fn the_menu_switches_the_camera_sets_home_and_turns_to_standard_views() {
    let (mut h, mut app) = new_app(1.0);
    let open = |h: &Headless| egui::Popup::is_any_open(&h.ctx);
    // The ▾ opens the menu.
    click!(h, app, marked(&h, ("view_gizmo", "menu")).center());
    h.settle(&mut app, 2);
    assert!(open(&h));
    click!(h, app, marked(&h, ("view_menu", "Orthographic")).center());
    h.settle(&mut app, 2);
    assert!(app.camera.ortho);
    assert!(!open(&h), "picking an entry closes the menu");
    // A right-click on the gizmo opens it too.
    right_click!(h, app, app.view_gizmo_rect.center());
    h.settle(&mut app, 2);
    assert!(open(&h));
    click!(h, app, marked(&h, ("view_menu", "Perspective")).center());
    assert!(!app.camera.ortho);
    // Set current view as Home ▸ Fixed Distance.
    app.camera.set_standard_view(StandardView::Back);
    let back = app.camera.pose();
    click!(h, app, marked(&h, ("view_gizmo", "menu")).center());
    h.settle(&mut app, 2);
    let row = marked(&h, ("view_menu", "Set current view as Home"));
    for _ in 0..3 {
        step(
            &mut h,
            &mut app,
            vec![pointer_move(row.center().x, row.center().y)],
        );
    }
    h.settle(&mut app, 2);
    let fixed = marked(&h, ("view_menu", "Fixed Distance"));
    // Slide into the submenu along the row, then click.
    let p = pos2(fixed.center().x, row.center().y);
    step(&mut h, &mut app, vec![pointer_move(p.x, p.y)]);
    click!(h, app, fixed.center());
    assert_eq!(app.view_gizmo.home, Some(Home::Fixed(back)));
    // Reset Home from the menu.
    h.settle(&mut app, 2);
    click!(h, app, marked(&h, ("view_gizmo", "menu")).center());
    h.settle(&mut app, 2);
    click!(h, app, marked(&h, ("view_menu", "Reset Home")).center());
    assert_eq!(app.view_gizmo.home, None);
    // A standard view from the menu.
    h.settle(&mut app, 2);
    click!(h, app, marked(&h, ("view_gizmo", "menu")).center());
    h.settle(&mut app, 2);
    click!(h, app, marked(&h, ("view_menu", "Right")).center());
    finish_view(&mut h, &mut app);
    assert!(same_rotation(
        app.camera.rotation,
        StandardView::Right.rotation()
    ));
}

/// NAV-01.
#[test]
fn the_feature_dialog_docks_below_the_gizmo() {
    for ppp in [1.0, 1.5] {
        let (mut h, mut app) = new_app(ppp);
        crate::dialogs::run_named(&mut app, "model.box");
        app.session.selection.clear();
        app.session.revision += 1;
        h.settle(&mut app, 4);
        let dialog = h
            .ctx
            .memory(|m| m.area_rect(Id::new("feature_dialog")))
            .expect("the dialog is shown");
        let gizmo = app.view_gizmo_rect;
        assert!(dialog.top() >= gizmo.bottom() + VIEWPORT_MARGIN - 0.6);
        assert!(!dialog.intersects(gizmo));
        assert!(!dialog.intersects(app.nav_bar_rect));
        assert!(app.viewport_rect.contains_rect(dialog));
    }
}

/// NAV-13.
#[test]
fn no_triad_is_drawn_in_the_bottom_left_corner() {
    let (mut h, mut app) = new_app(1.0);
    set_view(&mut h, &mut app, StandardView::Front);
    let img = h.app_frame(&mut app);
    let vp = app.viewport_rect;
    let corner = Rect::from_min_size(pos2(vp.left(), vp.bottom() - 90.0), Vec2::splat(90.0));
    // Where the X axis of a triad would be red and its Z axis blue, the
    // canvas shows.
    for x in (corner.left() as usize + 4)..(corner.right() as usize - 4) {
        for y in (corner.top() as usize + 4)..(corner.bottom() as usize - 4) {
            let [r, g, b, _] = img.pixel(x, y);
            let red = r as i32 - g.max(b) as i32;
            let blue = b as i32 - r.max(g) as i32;
            assert!(red < 60 && blue < 60, "({x}, {y}): {r} {g} {b}");
        }
    }
}

/// The application for the pictures: a 40 × 30 × 20 box in the home view,
/// the viewport drawn by the CPU stand-in.
fn picture_app(ppp: f32) -> (Headless, CadApp) {
    let (h, mut app) = headless::app(headless::SCREEN, ppp);
    let mut h = h.with_background(Color32::from_rgb(58, 65, 74));
    h.settle(&mut app, 3);
    app.run(
        "model.box",
        json!({"corner": [0.0, 0.0, 0.0], "size": ["40", "30", "20"]}),
    )
    .unwrap();
    go_home(&mut app, false);
    h.settle(&mut app, 3);
    (h, app)
}

/// An empty spot of the canvas, clear of the box and its tooltip.
fn away(app: &CadApp) -> Pos2 {
    app.viewport_rect.left_top() + vec2(40.0, 40.0)
}

/// A picture of the application with the pointer at `at`, once the
/// arrows have faded in or out.
fn frame_at(h: &mut Headless, app: &mut CadApp, at: Pos2) -> headless::Image {
    hover(h, app, at);
    h.app_frame_with(app, vec![pointer_move(at.x, at.y)])
}

/// Saves the part `r` (points) of a picture taken at `ppp`, each pixel
/// drawn `zoom` × `zoom`.
fn save_crop(img: &headless::Image, ppp: f32, r: Rect, path: &std::path::Path, zoom: usize) {
    let px = |v: f32| (v * ppp).round() as usize;
    img.crop(px(r.left()), px(r.top()), px(r.width()), px(r.height()))
        .save_png(path, zoom);
}

/// Dumps pictures of the gizmo when `DEUTERIUMCAD_PREVIEW_DIR` is set.
///
/// For `docs/ui-preview/`: `view-gizmo.png` (idle) and
/// `view-gizmo-hover.png` (the pointer over −X, the backdrop and the
/// arrows shown), drawn at 2 pixels per point. To check the widget at 1×
/// and 1.5× (each pixel drawn 2 × 2): the same as `view-gizmo@1.png`, …,
/// other parts under the pointer, other orientations, the menu and whole
/// windows.
#[test]
fn preview_view_gizmo() {
    let Some(dir) = headless::output_dir() else {
        return;
    };
    headless::draw_viewport();
    let area = |app: &CadApp| app.view_gizmo_rect.expand(6.0);
    {
        let (mut h, mut app) = picture_app(2.0);
        let at = away(&app);
        let img = frame_at(&mut h, &mut app, at);
        save_crop(&img, 2.0, area(&app), &dir.join("view-gizmo.png"), 1);
        let at = on_gizmo(&app, AxisEnd::NegX);
        let img = frame_at(&mut h, &mut app, at);
        save_crop(&img, 2.0, area(&app), &dir.join("view-gizmo-hover.png"), 1);
    }
    for ppp in [1.0f32, 1.5] {
        let (mut h, mut app) = picture_app(ppp);
        let save = |img: &headless::Image, r: Rect, name: &str, zoom: usize| {
            save_crop(img, ppp, r, &dir.join(format!("{name}@{ppp}.png")), zoom);
        };
        let away = away(&app);
        // Idle, and with the pointer over it (on −X: its label shows).
        let img = frame_at(&mut h, &mut app, away);
        save(&img, area(&app), "view-gizmo", 2);
        img.save_png(&dir.join(format!("view-gizmo-window@{ppp}.png")), 1);
        let at = on_gizmo(&app, AxisEnd::NegX);
        let img = frame_at(&mut h, &mut app, at);
        save(&img, area(&app), "view-gizmo-hover", 2);
        // Other parts under the pointer.
        for (pick, name) in [
            (Pick::End(AxisEnd::PosZ), "end-z"),
            (Pick::Corner(Corner([-1, -1, 1])), "corner"),
            (Pick::Arrow(Arrow::Up), "arrow-up"),
            (Pick::Arrow(Arrow::RollClockwise), "arrow-roll"),
        ] {
            let at = match pick {
                Pick::End(e) => on_gizmo(&app, e),
                Pick::Corner(c) => on_corner(&app, c),
                Pick::Arrow(a) => arrow_at(&app, a),
            };
            let img = frame_at(&mut h, &mut app, at);
            save(&img, area(&app), &format!("view-gizmo-hover-{name}"), 2);
        }
        // Other orientations.
        for (q, name) in [
            (StandardView::Top.rotation(), "top"),
            (StandardView::Front.rotation(), "front"),
            (StandardView::Right.rotation(), "right"),
            (
                view_rotation(DVec3::new(1.0, -1.0, 1.0), DVec3::Z),
                "bottom-back-left",
            ),
        ] {
            app.camera.set_pose(Pose {
                rotation: q,
                ..app.camera.pose()
            });
            let img = frame_at(&mut h, &mut app, away);
            save(&img, area(&app), &format!("view-gizmo-{name}"), 2);
        }
        app.camera.set_pose(Pose {
            rotation: StandardView::Iso.rotation(),
            ..app.camera.pose()
        });
        app.camera.orbit(DVec2::new(140.0, -60.0));
        let img = frame_at(&mut h, &mut app, away);
        save(&img, area(&app), "view-gizmo-orbited", 2);
        // The menu.
        go_home(&mut app, false);
        click!(h, app, marked(&h, ("view_gizmo", "menu")).center());
        h.settle(&mut app, 20);
        let img = h.app_frame(&mut app);
        let menu = Rect::from_min_max(
            app.view_gizmo_rect.left_top() - vec2(150.0, 4.0),
            app.view_gizmo_rect.right_bottom() + vec2(4.0, 330.0),
        );
        save(&img, menu, "view-gizmo-menu", 1);
        key(&mut h, &mut app, egui::Key::Escape);
        // Sketch mode: the palette docks under the gizmo.
        headless::enter_sketch(&mut h, &mut app);
        frame_at(&mut h, &mut app, away)
            .save_png(&dir.join(format!("view-gizmo-sketch-window@{ppp}.png")), 1);
    }
}
