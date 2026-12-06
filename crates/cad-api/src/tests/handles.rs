//! `feature.handles`: the manipulator anchors of the feature dialogs sit
//! where the feature puts the value (an extrude's far face, the middle of
//! a round, a chamfer's contact lines, an offset plane, a hole's bottom),
//! and a handle moved by `scale · Δ` is the value changed by `Δ`.

use super::run;
use crate::{FeatureHandle, HandleKind, Session, feature_handles};
use cad_doc::FeatureId;
use cad_geom::Surface;
use cad_math::DVec3;
use serde_json::{Value, json};

fn handles(s: &Session, id: u64) -> Vec<FeatureHandle> {
    feature_handles(s, FeatureId(id as u32))
}

fn feature(r: &Value) -> u64 {
    r["feature"]["id"].as_u64().unwrap()
}

fn close(a: DVec3, b: DVec3) -> bool {
    a.distance(b) < 1e-6
}

/// A sketch on XY with a 20 × 10 rectangle at the origin.
fn rectangle_sketch(s: &mut Session) -> u64 {
    let sk = run(s, "sketch.create", json!({"plane": "XY"}))["sketch"]
        .as_u64()
        .unwrap();
    run(
        s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [20, 10]}),
    );
    run(s, "sketch.finish", json!({}));
    sk
}

/// A 30 × 20 × 10 box at the origin and its body id.
fn block(s: &mut Session) -> String {
    let r = run(
        s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": [30, 20, 10]}),
    );
    r["feature"]["created"][0].as_str().unwrap().to_string()
}

/// The `body/name` of the edge of `body` through `p`.
fn edge_at(s: &Session, body: &str, p: DVec3) -> String {
    let id = crate::parse_body_id(&json!(body)).unwrap();
    let b = s.document.body(id).unwrap();
    let (_, e) = b
        .edges
        .iter()
        .min_by(|(_, a), (_, c)| {
            let d = |e: &cad_brep::Edge| e.curve.eval(e.interval.mid()).distance(p);
            d(a).total_cmp(&d(c))
        })
        .unwrap();
    format!("{body}/{}", crate::name_to_string(e.name))
}

/// The `body/name` of the face of `body` whose surface passes through `p`.
fn face_at(s: &Session, body: &str, p: DVec3) -> String {
    let id = crate::parse_body_id(&json!(body)).unwrap();
    let b = s.document.body(id).unwrap();
    let (_, f) = b
        .faces
        .iter()
        .find(|(_, f)| f.surface.distance(p) < 1e-9)
        .unwrap();
    format!("{body}/{}", crate::name_to_string(f.name))
}

#[test]
fn man_api_1_an_extrude_arrow_sits_on_its_far_face_both_ways_when_symmetric() {
    let mut s = Session::new();
    let sk = rectangle_sketch(&mut s);
    let id = feature(&run(
        &mut s,
        "model.extrude",
        json!({"sketch": sk, "distance": 10}),
    ));
    let h = handles(&s, id);
    assert_eq!(h.len(), 1, "{h:?}");
    let a = &h[0];
    assert_eq!(
        (a.key, a.kind, a.component),
        ("distance", HandleKind::Arrow, None)
    );
    assert!(
        close(a.origin, DVec3::new(10.0, 5.0, 0.0)),
        "{:?}",
        a.origin
    );
    assert!(close(a.axis, DVec3::Z));
    assert!((a.value - 10.0).abs() < 1e-9);
    assert!(close(a.grip(0.0), DVec3::new(10.0, 5.0, 10.0)));
    // Reverse points it down; symmetric gives one each way at half the
    // distance.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"direction": "reverse"}}),
    );
    let h = handles(&s, id);
    assert!(close(h[0].grip(0.0), DVec3::new(10.0, 5.0, -10.0)));
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"direction": "symmetric"}}),
    );
    let h = handles(&s, id);
    assert_eq!(h.len(), 2);
    let grips: Vec<DVec3> = h.iter().map(|h| h.grip(0.0)).collect();
    assert!(close(grips[0], DVec3::new(10.0, 5.0, 5.0)), "{grips:?}");
    assert!(close(grips[1], DVec3::new(10.0, 5.0, -5.0)), "{grips:?}");
    // The command says the same, in mm.
    let v = run(&mut s, "feature.handles", json!({"id": id}));
    assert_eq!(v["handles"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["handles"][0]["kind"], "arrow");
    assert_eq!(v["handles"][0]["grip"], json!([10.0, 5.0, 5.0]));
    assert_eq!(v["handles"][0]["scale"], json!(0.5));
}

#[test]
fn man_api_2_a_face_extrude_arrow_starts_at_the_face() {
    let mut s = Session::new();
    let b = block(&mut s);
    let top = face_at(&s, &b, DVec3::new(15.0, 10.0, 10.0));
    let id = feature(&run(
        &mut s,
        "model.extrude",
        json!({"faces": [top], "distance": 5}),
    ));
    let h = handles(&s, id);
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(close(h[0].origin, DVec3::new(15.0, 10.0, 10.0)), "{h:?}");
    assert!(close(h[0].grip(0.0), DVec3::new(15.0, 10.0, 15.0)));
}

#[test]
fn man_api_3_a_fillet_knob_rides_on_the_round_and_pulls_into_the_material() {
    let mut s = Session::new();
    let b = block(&mut s);
    let e = edge_at(&s, &b, DVec3::new(15.0, 0.0, 10.0));
    let r = run(
        &mut s,
        "model.fillet",
        json!({"edges": [e], "radius": 3, "tangent_chain": false}),
    );
    let id = feature(&r);
    let h = handles(&s, id);
    assert_eq!(h.len(), 1, "{h:?}");
    let k = &h[0];
    assert_eq!((k.key, k.kind), ("radius", HandleKind::Knob));
    assert!(
        close(k.origin, DVec3::new(15.0, 0.0, 10.0)),
        "{:?}",
        k.origin
    );
    // Into the box, between the top and the front.
    let inward = DVec3::new(0.0, 1.0, -1.0).normalize();
    assert!(close(k.axis, inward), "{:?}", k.axis);
    // On the round itself.
    let body = s
        .document
        .body(crate::parse_body_id(&json!(b)).unwrap())
        .unwrap();
    let round = body
        .faces
        .iter()
        .find(|(_, f)| matches!(f.surface, Surface::Cylinder(_)))
        .map(|(_, f)| f)
        .expect("the round");
    let grip = k.grip(0.0);
    assert!(round.surface.distance(grip) < 1e-6, "{grip:?}");
    // A bigger radius moves the knob deeper by `scale` per mm.
    run(
        &mut s,
        "feature.edit",
        json!({"id": id, "changes": {"radius": 4}}),
    );
    let k2 = &handles(&s, id)[0];
    assert!((k2.grip(0.0).distance(grip) - k.scale).abs() < 1e-6);
}

#[test]
fn man_api_4_chamfer_arrows_sit_on_the_cut_on_their_faces_flipped_too() {
    for flip in [false, true] {
        let mut s = Session::new();
        let b = block(&mut s);
        let e = edge_at(&s, &b, DVec3::new(15.0, 0.0, 10.0));
        let r = run(
            &mut s,
            "model.chamfer",
            json!({"edges": [e], "type": "two_distances", "distance": 2, "distance2": 4,
                   "flip": flip, "tangent_chain": false}),
        );
        let id = feature(&r);
        let h = handles(&s, id);
        let keys: Vec<&str> = h.iter().map(|h| h.key).collect();
        assert_eq!(keys, ["distance", "distance2"], "{h:?}");
        let body = s
            .document
            .body(crate::parse_body_id(&json!(b)).unwrap())
            .unwrap();
        // The cut: the one plane that is neither the top nor the front.
        let cut = body
            .faces
            .iter()
            .find(|(_, f)| match &f.surface {
                Surface::Plane(p) => p.frame.z.y.abs() > 0.1 && p.frame.z.z.abs() > 0.1,
                _ => false,
            })
            .map(|(_, f)| f)
            .expect("the chamfer face");
        for k in &h {
            let g = k.grip(0.0);
            assert!(
                cut.surface.distance(g) < 1e-6,
                "flip {flip}: {} at {g:?}",
                k.key
            );
        }
        // Equal distances: one arrow, at the middle of the cut.
        run(
            &mut s,
            "feature.edit",
            json!({"id": id, "changes": {"type": "equal_distance", "distance": 3}}),
        );
        let h = handles(&s, id);
        assert_eq!(h.len(), 1, "{h:?}");
        assert!(
            close(h[0].grip(0.0), DVec3::new(15.0, 1.5, 8.5)),
            "{:?}",
            h[0].grip(0.0)
        );
    }
}

#[test]
fn man_api_5_offset_plane_hole_shell_offset_face_and_draft() {
    let mut s = Session::new();
    let b = block(&mut s);
    // Offset Plane: from XY by 7, the arrow at the plane.
    let id = feature(&run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": 7}),
    ));
    let h = handles(&s, id);
    assert_eq!(h.len(), 1);
    assert!(close(h[0].origin, DVec3::ZERO) && close(h[0].axis, DVec3::Z));
    assert!(close(h[0].grip(0.0), DVec3::new(0.0, 0.0, 7.0)));
    // A hole on the top face at (10, 10): the depth down from there, the
    // diameter knob on its rim.
    let top = face_at(&s, &b, DVec3::new(15.0, 10.0, 10.0));
    let id = feature(&run(
        &mut s,
        "model.hole",
        json!({"face": top, "points": [[10, 10, 10]], "diameter": 6, "depth": 4}),
    ));
    let h = handles(&s, id);
    let keys: Vec<&str> = h.iter().map(|h| h.key).collect();
    assert_eq!(keys, ["diameter", "depth"], "{h:?}");
    assert!(close(h[1].grip(0.0), DVec3::new(10.0, 10.0, 6.0)), "{h:?}");
    assert!((h[0].grip(0.0).distance(DVec3::new(10.0, 10.0, 10.0)) - 3.0).abs() < 1e-6);
    // The rest on a plain block (shelling the drilled block is a kernel
    // problem of its own).
    let mut s = Session::new();
    let b = block(&mut s);
    let top = face_at(&s, &b, DVec3::new(15.0, 10.0, 10.0));
    // Offset Face on the front: out along its normal.
    let front = face_at(&s, &b, DVec3::new(15.0, 0.0, 5.0));
    let id = feature(&run(
        &mut s,
        "model.offset_face",
        json!({"faces": [front], "distance": 2}),
    ));
    let h = handles(&s, id);
    assert!(close(h[0].origin, DVec3::new(15.0, 0.0, 5.0)), "{h:?}");
    assert!(close(h[0].grip(0.0), DVec3::new(15.0, -2.0, 5.0)), "{h:?}");
    run(&mut s, "document.undo", json!({}));
    // Shell open at the top: the thickness into the body.
    let id = feature(&run(
        &mut s,
        "model.shell",
        json!({"faces": [top], "thickness": 1.5}),
    ));
    let h = handles(&s, id);
    assert!(close(h[0].grip(0.0), DVec3::new(15.0, 10.0, 8.5)), "{h:?}");
    run(&mut s, "document.undo", json!({}));
    // Draft of the front about XY: an arc at the face from the pull
    // direction, leaning in (away from the face's normal) for a positive
    // angle.
    let id = feature(&run(
        &mut s,
        "model.draft",
        json!({"faces": [front], "angle": 5, "neutral": "XY"}),
    ));
    let h = handles(&s, id);
    assert_eq!(h.len(), 1, "{h:?}");
    let a = &h[0];
    assert_eq!(a.kind, HandleKind::Arc);
    assert!(close(a.reference, DVec3::Z), "{a:?}");
    assert!((a.value - 5f64.to_radians()).abs() < 1e-12);
    let lean = a.arc_point(a.value, 10.0) - a.origin;
    assert!(lean.y > 0.0 && lean.z > 9.0, "{lean:?}");
}

#[test]
fn man_api_6_move_triad_revolve_and_pattern_arcs() {
    let mut s = Session::new();
    let b = block(&mut s);
    let id = feature(&run(
        &mut s,
        "model.move",
        json!({"bodies": [b], "translation": [5, 0, 2], "axis_origin": [15, 10, 5]}),
    ));
    let h = handles(&s, id);
    let triad: Vec<&FeatureHandle> = h.iter().filter(|h| h.kind == HandleKind::Triad).collect();
    assert_eq!(triad.len(), 3, "{h:?}");
    for (i, t) in triad.iter().enumerate() {
        assert_eq!((t.key, t.component), ("translation", Some(i)));
        assert!(close(t.grip(0.0), DVec3::new(20.0, 10.0, 7.0)), "{t:?}");
    }
    let turn = h
        .iter()
        .find(|h| h.key == "angle")
        .expect("the rotation arc");
    assert!(close(turn.origin, DVec3::new(20.0, 10.0, 7.0)) && close(turn.axis, DVec3::Z));
    // Revolve a 2 × 4 rectangle 10 to 12 from the Y axis.
    let sk = run(&mut s, "sketch.create", json!({"plane": "XZ"}))["sketch"]
        .as_u64()
        .unwrap();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [40, 0], "corner2": [42, 4]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let id = feature(&run(
        &mut s,
        "model.revolve",
        json!({"sketch": sk, "axis_origin": [30, 0], "axis_dir": [0, 1], "angle": 90}),
    ));
    let h = handles(&s, id);
    assert_eq!(h.len(), 1, "{h:?}");
    assert!((h[0].radius - 11.0).abs() < 1e-6, "{h:?}");
    assert!((h[0].value - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
    // Rectangular pattern: the arrow at the last copy.
    let id = feature(&run(
        &mut s,
        "model.pattern_linear",
        json!({"bodies": [b], "direction": [1, 0, 0], "spacing": 40, "count": 3}),
    ));
    let h = handles(&s, id);
    assert_eq!(h[0].scale, 2.0);
    assert!(
        close(h[0].grip(0.0), DVec3::new(20.0 + 80.0, 10.0, 7.0)),
        "{:?}",
        h[0].grip(0.0)
    );
}

/// The volumes of the bodies, smallest first.
fn volumes(s: &mut Session) -> Vec<f64> {
    let ids: Vec<String> = s
        .document
        .bodies()
        .keys()
        .map(|b| crate::body_id_to_string(*b))
        .collect();
    let mut v: Vec<f64> = ids
        .iter()
        .map(|b| {
            let info = run(s, "body.info", json!({"body": b}));
            assert_eq!(info["validation_issues"], json!([]), "{info}");
            info["volume"].as_f64().unwrap()
        })
        .collect();
    v.sort_by(f64::total_cmp);
    v
}

fn volumes_are(s: &mut Session, want: &[f64]) {
    let v = volumes(s);
    assert_eq!(v.len(), want.len(), "{v:?}");
    for (a, b) in v.iter().zip(want) {
        assert!((a - b).abs() < 1e-6, "{v:?} vs {want:?}");
    }
}

/// Sets a handle's value moved by `delta` as a drag does: into its dialog
/// field through `feature.edit`, in mm or degrees.
fn drag_to(s: &mut Session, id: u64, h: &FeatureHandle, delta: f64) {
    let v = h.value + delta;
    let text = match h.unit {
        cad_doc::Unit::Angle => format!("{} deg", v.to_degrees()),
        _ => format!("{v} mm"),
    };
    let mut changes = serde_json::Map::new();
    changes.insert(h.key.into(), json!(text));
    run(s, "feature.edit", json!({"id": id, "changes": changes}));
}

/// A point of `feature.handles`' answer.
fn point(v: &Value) -> DVec3 {
    let c: Vec<f64> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect();
    DVec3::new(c[0], c[1], c[2])
}

/// MAN-19: Split Body by a plane has an Offset arrow along the plane's
/// normal, its grip in the middle of the cut, starting from the plane;
/// moved by its parameter the cut follows, back through the plane too.
#[test]
fn man_api_7_a_split_body_offset_arrow_sits_on_the_cut() {
    let mut s = Session::new();
    // A 10 mm cube centred on the origin, cut by XY moved up 2 mm.
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [-5, -5, -5], "size": [10, 10, 10]}),
    )["feature"]["created"][0]
        .as_str()
        .unwrap()
        .to_string();
    let id = feature(&run(
        &mut s,
        "model.split_body",
        json!({"body": b, "plane": "XY", "offset": "2 mm"}),
    ));
    volumes_are(&mut s, &[300.0, 700.0]);
    let h = handles(&s, id);
    assert_eq!(h.len(), 1, "a plane takes no angle: {h:?}");
    let o = &h[0];
    assert_eq!((o.key, o.kind), ("offset", HandleKind::Arrow));
    assert!(close(o.axis, DVec3::Z), "{o:?}");
    assert!(close(o.origin, DVec3::ZERO), "{o:?}");
    assert!((o.value - 2.0).abs() < 1e-12);
    assert!(close(o.grip(0.0), DVec3::new(0.0, 0.0, 2.0)), "{o:?}");
    let v = run(&mut s, "feature.handles", json!({"id": id}));
    assert_eq!(v["handles"][0]["key"], "offset", "{v}");
    assert_eq!(v["handles"][0]["kind"], "arrow", "{v}");
    assert!(close(
        point(&v["handles"][0]["grip"]),
        DVec3::new(0.0, 0.0, 2.0)
    ));
    assert!(close(point(&v["handles"][0]["axis"]), DVec3::Z));
    // Dragged 1.5 mm further up: the cut is at z 3.5, the arrow with it.
    drag_to(&mut s, id, o, 1.5);
    volumes_are(&mut s, &[150.0, 850.0]);
    let o = &handles(&s, id)[0];
    assert!((o.value - 3.5).abs() < 1e-9, "{o:?}");
    assert!(close(o.grip(0.0), DVec3::new(0.0, 0.0, 3.5)), "{o:?}");
    // Back through the plane: below it.
    drag_to(&mut s, id, o, -6.5);
    volumes_are(&mut s, &[200.0, 800.0]);
    let o = &handles(&s, id)[0];
    assert!(close(o.grip(0.0), DVec3::new(0.0, 0.0, -3.0)), "{o:?}");
}

/// MAN-19: through a line the arrow follows the turned plane's normal, and
/// an arc about the line drags the angle, its knob in the cutting plane.
#[test]
fn man_api_8_a_split_through_a_line_has_an_angle_arc_about_it() {
    let mut s = Session::new();
    // A 20 × 10 × 10 box, and above it a small block whose vertical edge
    // stands on x = 0, y = 5.
    let b = run(
        &mut s,
        "model.box",
        json!({"corner": [-10, 0, 0], "size": [20, 10, 10]}),
    )["feature"]["created"][0]
        .as_str()
        .unwrap()
        .to_string();
    let k = run(
        &mut s,
        "model.box",
        json!({"corner": [0, 5, 20], "size": [1, 1, 1]}),
    )["feature"]["created"][0]
        .as_str()
        .unwrap()
        .to_string();
    let edge = edge_at(&s, &k, DVec3::new(0.0, 5.0, 20.5));
    let id = feature(&run(
        &mut s,
        "model.split_body",
        json!({"body": b, "line": {"edge": edge}}),
    ));
    // At 0° the cut is x = 0 or y = 5 (the block's face that is the
    // reference): halves either way.
    volumes_are(&mut s, &[1.0, 1000.0, 1000.0]);
    let h = handles(&s, id);
    assert_eq!(
        h.iter().map(|h| h.key).collect::<Vec<_>>(),
        ["offset", "angle"],
        "{h:?}"
    );
    let (o, a) = (h[0].clone(), h[1].clone());
    assert!(
        o.axis.z.abs() < 1e-9 && (o.axis.x * o.axis.y).abs() < 1e-9,
        "{o:?}"
    );
    // The middle of the cut: of the 10 × 10 square on x = 0 or the
    // 20 × 10 rectangle on y = 5.
    assert!(close(o.grip(0.0), DVec3::new(0.0, 5.0, 5.0)), "{o:?}");
    assert_eq!(a.kind, HandleKind::Arc);
    assert!(close(a.axis.abs(), DVec3::Z), "{a:?}");
    // About the line, level with the middle of the cut.
    assert!(close(a.origin, DVec3::new(0.0, 5.0, 5.0)), "{a:?}");
    assert!(a.value.abs() < 1e-12);
    // The knob lies in the cutting plane.
    let knob = a.arc_point(a.value, 1.0) - a.origin;
    assert!(knob.dot(o.axis).abs() < 1e-9, "{knob:?}");
    // Turned a quarter by its parameter: the other half-way cut, the arrow
    // along its normal and the knob in it.
    drag_to(&mut s, id, &a, std::f64::consts::FRAC_PI_2);
    volumes_are(&mut s, &[1.0, 1000.0, 1000.0]);
    let h = handles(&s, id);
    let (o2, a2) = (h[0].clone(), h[1].clone());
    assert!(
        o2.axis.dot(o.axis).abs() < 1e-9 && o2.axis.z.abs() < 1e-9,
        "{o2:?}"
    );
    assert!(close(o2.grip(0.0), DVec3::new(0.0, 5.0, 5.0)), "{o2:?}");
    assert!((a2.value - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
    let knob = a2.arc_point(a2.value, 1.0) - a2.origin;
    assert!(knob.dot(o2.axis).abs() < 1e-9, "{knob:?}");
    // The offset moves the turned cut 2 mm along its normal.
    drag_to(&mut s, id, &o2, 2.0);
    let want = if o2.axis.x.abs() > 0.5 {
        [1.0, 800.0, 1200.0]
    } else {
        [1.0, 600.0, 1400.0]
    };
    volumes_are(&mut s, &want);
    let o3 = &handles(&s, id)[0];
    assert!(
        close(o3.grip(0.0), DVec3::new(0.0, 5.0, 5.0) + o2.axis * 2.0),
        "{o3:?}"
    );
}

/// MAN-19: Split Face's arrow sits in the middle of the lines it draws; a
/// construction plane as its tool takes no angle.
#[test]
fn man_api_9_a_split_face_offset_arrow_sits_amid_its_lines() {
    let mut s = Session::new();
    let b = block(&mut s);
    let id = feature(&run(
        &mut s,
        "model.split_face",
        json!({"body": b, "plane": "XY", "offset": 4}),
    ));
    let h = handles(&s, id);
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(close(h[0].axis, DVec3::Z), "{h:?}");
    assert!(close(h[0].grip(0.0), DVec3::new(15.0, 10.0, 4.0)), "{h:?}");
    assert!(close(h[0].origin, DVec3::new(15.0, 10.0, 0.0)), "{h:?}");
    let p = feature(&run(
        &mut s,
        "model.plane_offset",
        json!({"base": "YZ", "distance": 10}),
    ));
    let id = feature(&run(
        &mut s,
        "model.split_face",
        json!({"body": b, "plane": p}),
    ));
    let h = handles(&s, id);
    assert_eq!(h.len(), 1, "{h:?}");
    assert!(close(h[0].axis, DVec3::X), "{h:?}");
    assert!(close(h[0].grip(0.0), DVec3::new(10.0, 10.0, 5.0)), "{h:?}");
}
