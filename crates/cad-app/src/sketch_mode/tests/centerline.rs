//! The Centerline linetype (spec 1.7): lines that bound profiles, drawn
//! dash-dot, set from the palette or the right-click menu, pre-picked as the
//! Revolve axis and the Mirror line (PAL-03, PAL-04, MIR-03); DIM-09 is in
//! `parity_constrain.rs`.

use super::harness::*;
use crate::sketch_mode::SketchTool;
use crate::sketch_mode::menu::{MenuAction, apply};
use cad_doc::FeatureKind;
use cad_sketch::{ConstraintKind, Entity, EntityId};
use egui::Key;
use serde_json::{Value, json};

fn first(r: &Value) -> EntityId {
    EntityId(r["entities"][0].as_u64().unwrap() as u32)
}

fn line(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> EntityId {
    first(
        &h.app
            .run(
                "sketch.line",
                json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
            )
            .unwrap(),
    )
}

fn rectangle(h: &mut Harness, a: (f64, f64), b: (f64, f64)) -> Vec<EntityId> {
    let r = h
        .app
        .run(
            "sketch.rectangle",
            json!({"corner1": [a.0, a.1], "corner2": [b.0, b.1]}),
        )
        .unwrap();
    r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| EntityId(e.as_u64().unwrap() as u32))
        .collect()
}

fn profiles(h: &Harness) -> usize {
    h.app
        .session
        .document
        .solved_sketch(h.sketch)
        .unwrap()
        .profiles
        .len()
}

#[test]
fn pal_03_a_centerline_loop_bounds_a_profile_a_construction_loop_none() {
    let mut h = Harness::new();
    let sides = rectangle(&mut h, (0.0, 0.0), (20.0, 10.0));
    let lines: Vec<u32> = sides
        .iter()
        .filter(|e| matches!(h.sk().entities.get(*e), Some(Entity::Line { .. })))
        .map(|e| e.0)
        .collect();
    assert_eq!(lines.len(), 4);
    h.app
        .run("sketch.centerline", json!({"entities": lines}))
        .unwrap();
    assert!(lines.iter().all(|l| h.sk().is_centerline(EntityId(*l))));
    assert_eq!(profiles(&h), 1);
    // Construction replaces the centerline type, and bounds no profile.
    h.app
        .run("sketch.construction", json!({"entities": lines}))
        .unwrap();
    assert!(lines.iter().all(|l| !h.sk().is_centerline(EntityId(*l))));
    assert_eq!(profiles(&h), 0);
    // And back: centerline clears construction.
    h.app
        .run("sketch.centerline", json!({"entities": lines}))
        .unwrap();
    assert!(lines.iter().all(|l| !h.sk().is_construction(EntityId(*l))));
    assert_eq!(profiles(&h), 1);
}

#[test]
fn only_lines_can_be_centerlines() {
    let mut h = Harness::new();
    let r = h
        .app
        .run(
            "sketch.circle",
            json!({"center": [0.0, 0.0], "radius": 5.0}),
        )
        .unwrap();
    let c = first(&r);
    let err = h
        .app
        .run("sketch.centerline", json!({"entities": [c.0]}))
        .unwrap_err();
    assert!(err.to_string().contains("only lines"), "{err}");
    assert!(!h.sk().is_centerline(c));
}

#[test]
fn the_palette_and_the_menu_set_the_centerline_linetype() {
    let mut h = Harness::new();
    let l = line(&mut h, (0.0, 0.0), (30.0, 0.0));
    // With a line selected the menu entry converts it, and back.
    h.app.run("select.set", json!({"entities": [l.0]})).unwrap();
    apply(&mut h.app, MenuAction::ToggleCenterline);
    assert!(h.sk().is_centerline(l));
    apply(&mut h.app, MenuAction::ToggleCenterline);
    assert!(!h.sk().is_centerline(l));
    // With nothing selected, new lines are centerlines (and not
    // construction) until it is switched off.
    h.app.run("select.set", json!({"entities": []})).unwrap();
    h.app.sketch.construction = true;
    apply(&mut h.app, MenuAction::ToggleCenterline);
    assert!(h.app.sketch.centerline && !h.app.sketch.construction);
    h.tool(SketchTool::Line(Default::default()));
    h.click(v(0.0, 20.0));
    h.click(v(30.0, 20.0));
    h.key(Key::Escape);
    let drawn = h
        .lines()
        .into_iter()
        .find(|(_, a, b)| (a.y - 20.0).abs() < 1e-6 && (b.y - 20.0).abs() < 1e-6)
        .expect("the new line")
        .0;
    assert!(h.sk().is_centerline(drawn));
    // A rectangle drawn now has centerline sides.
    let undo = h.undo_depth();
    h.tool(SketchTool::Rectangle(Default::default()));
    h.click(v(50.0, 0.0));
    h.click(v(70.0, 10.0));
    assert_eq!(h.undo_depth(), undo + 1, "one undo step");
    assert_eq!(h.sk().centerlines().len(), 5);
    // X makes new geometry construction instead.
    h.key(Key::Escape);
    h.app.sketch_toggle_construction();
    assert!(h.app.sketch.construction && !h.app.sketch.centerline);
}

#[test]
fn pal_04_revolve_takes_the_centerline_as_its_axis() {
    let mut h = Harness::new();
    rectangle(&mut h, (10.0, 0.0), (20.0, 30.0));
    let axis = line(&mut h, (5.0, -10.0), (5.0, 40.0));
    h.app
        .run("sketch.centerline", json!({"entities": [axis.0]}))
        .unwrap();
    crate::dialogs::run_named(&mut h.app, "model.revolve");
    let f = h.app.session.document.features().last().unwrap().clone();
    let FeatureKind::Revolve(r) = &f.kind else {
        panic!("a revolve: {:?}", f.kind);
    };
    assert!(
        (r.axis_origin - v(5.0, -10.0)).length() < 1e-9,
        "{:?}",
        r.axis_origin
    );
    assert!(
        r.axis_dir.x.abs() < 1e-9 && r.axis_dir.y > 0.0,
        "{:?}",
        r.axis_dir
    );
    // A ring around the axis: the profile 10..20 from it, 30 high.
    let body = h
        .app
        .session
        .document
        .bodies()
        .values()
        .next()
        .cloned()
        .expect("a body");
    let props = cad_brep::mass_props(&cad_brep::tessellate(&body, &cad_geom::TessTol::fine()));
    let want = std::f64::consts::PI * (15.0f64.powi(2) - 5.0f64.powi(2)) * 30.0;
    assert!(
        (props.volume - want).abs() / want < 1e-3,
        "{} vs {want}",
        props.volume
    );
}

#[test]
fn mir_03_a_lone_centerline_is_the_mirror_line() {
    let mut h = Harness::new();
    let axis = line(&mut h, (0.0, -40.0), (0.0, 40.0));
    h.app
        .run("sketch.centerline", json!({"entities": [axis.0]}))
        .unwrap();
    let l = line(&mut h, (10.0, 0.0), (30.0, 10.0));
    h.app.run("select.set", json!({"entities": [l.0]})).unwrap();
    h.tool(SketchTool::Mirror);
    h.frame(vec![]);
    assert!(
        !h.app.sketch.modify.ghosts.is_empty(),
        "previewed about the centerline"
    );
    h.key(Key::Enter);
    let mirrored = h
        .lines()
        .into_iter()
        .any(|(_, a, b)| close(a, v(-10.0, 0.0)) && close(b, v(-30.0, 10.0)));
    assert!(mirrored, "{:?}", h.lines());
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Symmetric(..)))
    );
}
