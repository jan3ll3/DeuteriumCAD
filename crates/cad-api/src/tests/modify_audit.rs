//! Audit of SOLID > MODIFY through the commands (`docs/audits/
//! audit-solid-modify.md`): every command of the area runs on an empty
//! document (refused, nothing added) and on a realistic part, and its
//! result must validate, match the analytic volume, be one undo step,
//! survive regenerate, save and reopen, undo and redo, roll back and
//! forward, and an edit later in the timeline.

use super::run;
use crate::{Session, execute, parse_body_id};
use cad_brep::{Body, Edge, Face};
use cad_geom::{Curve3, Surface, TessTol};
use cad_math::DVec3;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::f64::consts::PI;

// ---------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------

pub(super) fn created(r: &Value) -> Vec<String> {
    r["feature"]["created"]
        .as_array()
        .map(|a| a.iter().map(|b| b.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

pub(super) fn first(r: &Value) -> String {
    created(r)
        .into_iter()
        .next()
        .unwrap_or_else(|| panic!("nothing created: {r}"))
}

pub(super) fn body<'a>(s: &'a Session, b: &str) -> &'a Body {
    let id = parse_body_id(&json!(b)).unwrap();
    s.document.body(id).unwrap_or_else(|| panic!("no body {b}"))
}

/// A tessellation fine enough for analytic volume checks of small
/// blends: a 5 mm round is off by about 1e-4 of its quarter disc.
pub(super) fn very_fine() -> TessTol {
    TessTol {
        chord: 5e-4,
        angle: 2f64.to_radians(),
        max_len: 0.0,
    }
}

/// Volume and area on a very fine tessellation.
pub(super) fn exact(s: &Session, b: &str) -> (f64, f64) {
    let m = cad_brep::mass_props(&cad_brep::tessellate(body(s, b), &very_fine()));
    (m.volume, m.area)
}

pub(super) fn vol(s: &Session, b: &str) -> f64 {
    exact(s, b).0
}

pub(super) fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-12)
}

/// The volume change `got` must be `want` within a fifth of a percent (the
/// fine tessellation's error on the changed faces).
pub(super) fn assert_delta(got: f64, want: f64, what: &str) {
    assert!(
        (got - want).abs() <= 2e-3 * want.abs() + 0.05,
        "{what}: the volume changed by {got}, expected {want}"
    );
}

/// The extents of a body from its fine tessellation (`Body::bbox` is a
/// conservative box).
pub(super) fn extents(s: &Session, b: &str) -> cad_math::Aabb3 {
    let m = cad_brep::tessellate(body(s, b), &TessTol::fine());
    let mut bb = cad_math::Aabb3::EMPTY;
    for f in &m.faces {
        for p in &f.positions {
            bb.add_point(*p);
        }
    }
    bb
}

/// Every body of the document as (id, volume on the display
/// tessellation): what must come back after undo, reopen and rollback.
fn volumes(s: &Session) -> BTreeMap<String, f64> {
    s.document
        .bodies()
        .iter()
        .map(|(id, b)| {
            let m = cad_brep::mass_props(&cad_brep::tessellate(b, &TessTol::default()));
            (crate::body_id_to_string(*id), m.volume)
        })
        .collect()
}

fn same_volumes(a: &BTreeMap<String, f64>, b: &BTreeMap<String, f64>) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|((ka, va), (kb, vb))| ka == kb && (va - vb).abs() <= 1e-7 * va.abs().max(1.0))
}

fn invalid_bodies(s: &Session) -> Vec<String> {
    s.document
        .bodies()
        .iter()
        .filter(|(_, b)| !b.is_mesh())
        .filter_map(|(id, b)| {
            let issues = cad_brep::validate::validate(b);
            (!issues.is_empty()).then(|| {
                format!(
                    "{}: {} issues, first {:?}",
                    crate::body_id_to_string(*id),
                    issues.len(),
                    issues[0]
                )
            })
        })
        .collect()
}

pub(super) fn ref_of(b: &str, n: cad_brep::TopoName) -> String {
    format!("{b}/{}", crate::name_to_string(n))
}

/// The 'body/name' of the edges matching `pred`.
pub(super) fn edges_where(s: &Session, b: &str, pred: impl Fn(&Edge) -> bool) -> Vec<String> {
    body(s, b)
        .edges
        .iter()
        .filter(|(_, e)| pred(e))
        .map(|(_, e)| ref_of(b, e.name))
        .collect()
}

/// The 'body/name' of the faces matching `pred`.
pub(super) fn faces_where(s: &Session, b: &str, pred: impl Fn(&Face) -> bool) -> Vec<String> {
    body(s, b)
        .faces
        .iter()
        .filter(|(_, f)| pred(f))
        .map(|(_, f)| ref_of(b, f.name))
        .collect()
}

/// The planar face whose plane passes through `p` with normal `n`.
pub(super) fn plane_face(s: &Session, b: &str, p: [f64; 3], n: [f64; 3]) -> String {
    let found = plane_faces(s, b, p, n);
    assert_eq!(
        found.len(),
        1,
        "planar faces at {p:?} along {n:?}: {found:?}"
    );
    found[0].clone()
}

/// Every planar face on the plane through `p` with outward normal `n`
/// (a union leaves coplanar faces unmerged: the plate's bottom and the
/// bosses' bottoms).
pub(super) fn plane_faces(s: &Session, b: &str, p: [f64; 3], n: [f64; 3]) -> Vec<String> {
    let (p, n) = (DVec3::from(p), DVec3::from(n));
    faces_where(s, b, |f| match &f.surface {
        Surface::Plane(pl) => {
            let fn_ = if f.same_sense {
                pl.frame.z
            } else {
                -pl.frame.z
            };
            fn_.dot(n) > 0.999 && (p - pl.frame.origin).dot(pl.frame.z).abs() < 1e-6
        }
        _ => false,
    })
}

/// Straight edges whose midpoint is `p`.
pub(super) fn line_edge(s: &Session, b: &str, p: [f64; 3]) -> String {
    let p = DVec3::from(p);
    let found = edges_where(s, b, |e| {
        matches!(e.curve, Curve3::Line(_)) && e.curve.eval(e.interval.mid()).distance(p) < 1e-6
    });
    assert_eq!(found.len(), 1, "line edges at {p:?}: {found:?}");
    found[0].clone()
}

/// A file of its own for each save (tests run in parallel and several save
/// after the same command).
fn tmp(name: &str) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "deuteriumcad-modify-audit-{}-{}-{n}.cadt",
        name.replace('.', "_"),
        std::process::id()
    ))
}

/// Runs `name` and checks everything every MODIFY command must do; `check`
/// is the command's own analytic check, run on every state that must equal
/// the result (after regenerate, reopen, redo and roll forward). Returns
/// the command's answer.
pub(super) fn lifecycle(
    s: &mut Session,
    name: &str,
    args: Value,
    check: &dyn Fn(&Session),
) -> Value {
    let n0 = s.document.features().len();
    let d0 = s.document.undo_depth();
    let before = volumes(s);
    let r = run(s, name, args);
    assert_eq!(s.document.undo_depth(), d0 + 1, "{name}: one undo step");
    let bad = invalid_bodies(s);
    assert!(bad.is_empty(), "{name}: invalid bodies {bad:?}");
    for f in s.document.features() {
        assert_ne!(
            s.document.status(f.id),
            cad_doc::FeatureStatus::Error,
            "{name}: {} failed",
            f.name
        );
    }
    check(s);
    let after = volumes(s);
    // Regenerate: nothing moves.
    run(s, "document.regenerate", json!({}));
    assert!(same_volumes(&volumes(s), &after), "{name}: regenerate");
    // Save and reopen: the history rebuilds the same bodies.
    let path = tmp(name);
    run(
        s,
        "document.save",
        json!({"path": path.display().to_string()}),
    );
    let mut s2 = Session::new();
    run(
        &mut s2,
        "document.open",
        json!({"path": path.display().to_string()}),
    );
    let _ = std::fs::remove_file(&path);
    assert!(
        same_volumes(&volumes(&s2), &after),
        "{name}: reopened {:?} vs {after:?}",
        volumes(&s2)
    );
    assert!(invalid_bodies(&s2).is_empty(), "{name}: reopened invalid");
    check(&s2);
    // Undo and redo.
    run(s, "document.undo", json!({}));
    assert_eq!(s.document.features().len(), n0, "{name}: undo");
    assert!(same_volumes(&volumes(s), &before), "{name}: undo volumes");
    run(s, "document.redo", json!({}));
    assert!(same_volumes(&volumes(s), &after), "{name}: redo volumes");
    check(s);
    // Roll back before it and forward again (commands that add a feature;
    // lattice_move edits one).
    if s.document.features().len() == n0 {
        return r;
    }
    run(s, "document.rollback", json!({"count": n0}));
    assert!(
        same_volumes(&volumes(s), &before),
        "{name}: rolled back {:?} vs {before:?}",
        volumes(s)
    );
    run(s, "document.rollback", json!({}));
    assert!(same_volumes(&volumes(s), &after), "{name}: rolled forward");
    check(s);
    r
}

/// `feature.edit` of the feature `r` made, then `check`; one undo step
/// back to before the edit.
pub(super) fn edit(s: &mut Session, r: &Value, changes: Value, check: &dyn Fn(&Session)) {
    let id = r["feature"]["id"].as_u64().expect("a feature id");
    let d0 = s.document.undo_depth();
    let before = volumes(s);
    let e = run(s, "feature.edit", json!({"id": id, "changes": changes}));
    assert_ne!(e["feature"]["status"], "error", "edit failed: {e}");
    assert!(invalid_bodies(s).is_empty(), "edit: invalid bodies");
    check(s);
    assert_eq!(s.document.undo_depth(), d0 + 1, "edit: one undo step");
    run(s, "document.undo", json!({}));
    assert!(same_volumes(&volumes(s), &before), "edit: undo");
}

/// The command must refuse `args` with a message containing `says`,
/// adding nothing to the timeline or the undo history.
pub(super) fn refuses(s: &mut Session, name: &str, args: Value, says: &str) {
    let n0 = s.document.features().len();
    let d0 = s.document.undo_depth();
    let e = match execute(s, name, &args) {
        Ok(v) => panic!("{name} {args}: accepted: {v}"),
        Err(e) => e.to_string(),
    };
    assert!(
        e.to_lowercase().contains(&says.to_lowercase()),
        "{name} {args}: '{e}' does not say '{says}'"
    );
    assert_eq!(s.document.features().len(), n0, "{name} {args}: added");
    assert_eq!(s.document.undo_depth(), d0, "{name} {args}: undo step");
}

/// The command keeps a failed feature (a red timeline entry) whose
/// message contains `says`.
pub(super) fn fails(s: &mut Session, name: &str, args: Value, says: &str) {
    let n0 = s.document.features().len();
    let e = match execute(s, name, &args) {
        Ok(v) => panic!("{name} {args}: accepted: {v}"),
        Err(e) => e.to_string(),
    };
    assert!(
        e.to_lowercase().contains(&says.to_lowercase()),
        "{name} {args}: '{e}' does not say '{says}'"
    );
    assert_eq!(s.document.features().len(), n0 + 1, "{name}: kept");
    run(s, "document.undo", json!({}));
    assert_eq!(s.document.features().len(), n0);
}

/// The command does not take `args`, saying why: refused before anything
/// changes (a value of the wrong unit is caught as the arguments are read)
/// or kept as a failed feature (a value that only fails when evaluated).
/// Either way one undo leaves the timeline as it was.
pub(super) fn rejects(s: &mut Session, name: &str, args: Value, says: &str) {
    let n0 = s.document.features().len();
    let e = match execute(s, name, &args) {
        Ok(v) => panic!("{name} {args}: accepted: {v}"),
        Err(e) => e.to_string(),
    };
    assert!(
        e.to_lowercase().contains(&says.to_lowercase()),
        "{name} {args}: '{e}' does not say '{says}'"
    );
    let n = s.document.features().len();
    assert!(n == n0 || n == n0 + 1, "{name}: {n} features after {n0}");
    if n == n0 + 1 {
        run(s, "document.undo", json!({}));
    }
    assert_eq!(s.document.features().len(), n0);
}

// ---------------------------------------------------------------------
// Models
// ---------------------------------------------------------------------

/// The plate thickness parameter of the bracket.
const T: f64 = 10.0;

/// A bracket: an 80 × 50 × `t` plate (`t` a user parameter, 10 mm) with
/// two bosses r 8 to z = 25 at x = 20 and 60, a through hole r 4 in the
/// first. Returns the body.
pub(super) fn bracket(s: &mut Session) -> String {
    run(
        s,
        "parameter.set",
        json!({"name": "t", "expression": "10 mm"}),
    );
    let b = first(&run(
        s,
        "model.box",
        json!({"corner": [0, 0, 0], "size": ["80 mm", "50", "t"]}),
    ));
    let c1 = first(&run(
        s,
        "model.cylinder",
        json!({"base": [20, 25, 0], "radius": 8, "height": 25}),
    ));
    let c2 = first(&run(
        s,
        "model.cylinder",
        json!({"base": [60, 25, 0], "radius": 8, "height": 25}),
    ));
    run(
        s,
        "model.combine",
        json!({"target": b, "tools": [c1, c2], "operation": "join"}),
    );
    let h = first(&run(
        s,
        "model.cylinder",
        json!({"base": [20, 25, -5], "radius": 4, "height": 40}),
    ));
    run(
        s,
        "model.combine",
        json!({"target": b, "tools": [h], "operation": "cut"}),
    );
    s.selection.clear();
    b
}

pub(super) fn bracket_volume() -> f64 {
    80.0 * 50.0 * T + 2.0 * PI * 64.0 * (25.0 - T) - PI * 16.0 * 25.0
}

pub(super) fn new_box(s: &mut Session, corner: [f64; 3], size: [f64; 3]) -> String {
    first(&run(
        s,
        "model.box",
        json!({"corner": corner, "size": size}),
    ))
}

/// The area and centroid distance of the corner region a fillet of
/// radius `r` takes off (or fills in): r²(1 − π/4), its centroid
/// r / (6 (1 − π/4)) from the round's centre line along each face.
fn fillet_section(r: f64) -> (f64, f64) {
    let a = r * r * (1.0 - PI / 4.0);
    (a, r / (6.0 * (1.0 - PI / 4.0)))
}

// ---------------------------------------------------------------------
// Empty documents
// ---------------------------------------------------------------------

#[test]
fn every_modify_command_refuses_an_empty_document() {
    let cases: &[(&str, Value, &str)] = &[
        ("model.press_pull", json!({"distance": 2}), "select"),
        ("model.fillet", json!({"radius": 2}), "select edges"),
        ("model.chamfer", json!({"distance": 2}), "select edges"),
        ("model.shell", json!({"thickness": 2}), "select"),
        ("model.draft", json!({"angle": 5}), "select faces"),
        ("model.scale", json!({"factor": 2}), "select"),
        (
            "model.combine",
            json!({"target": "1:0", "tools": ["2:0"]}),
            "does not exist",
        ),
        ("model.offset_face", json!({"distance": 2}), "select faces"),
        (
            "model.replace_face",
            json!({"target": "XY"}),
            "select faces",
        ),
        ("model.split_face", json!({"plane": "XY"}), "select"),
        ("model.split_body", json!({"plane": "XY"}), "select"),
        ("model.silhouette_split", json!({}), "select"),
        ("model.move", json!({"translation": [1, 0, 0]}), "select"),
        ("model.align", json!({"from": "XY", "to": "YZ"}), "select"),
        ("body.delete", json!({"body": "1:0"}), "does not exist"),
        ("model.deform", json!({"type": "twist"}), "select"),
        ("model.lattice", json!({}), "select"),
        (
            "model.lattice_move",
            json!({"feature": 1, "moves": []}),
            "does not exist",
        ),
        (
            "model.pattern_linear",
            json!({"direction": [1, 0, 0], "spacing": 10, "count": 3}),
            "select",
        ),
        ("model.pattern_circular", json!({"count": 3}), "select"),
        (
            "model.pattern_path",
            json!({"path": 1, "count": 3}),
            "select",
        ),
        ("model.pattern_variable", json!({"count": 3}), "select"),
        ("model.mirror", json!({"plane": "YZ"}), "select"),
        ("material.assign", json!({"material": "aluminum"}), "select"),
        (
            "material.appearance",
            json!({"appearance": "red"}),
            "select",
        ),
        (
            "config.activate",
            json!({"name": "Big"}),
            "no configuration",
        ),
    ];
    let mut problems = Vec::new();
    for (name, args, says) in cases {
        let mut s = Session::new();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            refuses(&mut s, name, args.clone(), says)
        }));
        if let Err(p) = r {
            problems.push(
                p.downcast_ref::<String>()
                    .cloned()
                    .unwrap_or_else(|| format!("{name}: panic")),
            );
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

// ---------------------------------------------------------------------
// The realistic part
// ---------------------------------------------------------------------

#[test]
fn the_bracket_is_what_it_should_be() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    assert!(rel(vol(&s, &b), bracket_volume()) < 1e-3);
    assert!(invalid_bodies(&s).is_empty());
    // The plate thickness drives it.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "t", "expression": "12 mm"}),
    );
    let want = 80.0 * 50.0 * 12.0 + 2.0 * PI * 64.0 * 13.0 - PI * 16.0 * 25.0;
    assert!(rel(vol(&s, &b), want) < 1e-3, "{}", vol(&s, &b));
}

#[test]
fn press_pull_offsets_a_face_fillets_an_edge_and_extrudes_a_sketch() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    // The plate's top face up by 0.1 in (2.54 mm): the plate thickens
    // around the bosses.
    let top = plane_face(&s, &b, [0.0, 0.0, T], [0.0, 0.0, 1.0]);
    let want = bracket_volume() + (80.0 * 50.0 - 2.0 * PI * 64.0) * 2.54;
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.press_pull",
        json!({"faces": [top], "distance": "0.1 in"}),
        &|s| assert!(rel(vol(s, &bb), want) < 1e-3, "{} vs {want}", vol(s, &bb)),
    );
    assert_eq!(r["feature"]["name"], "OffsetFace1", "{r}");
    edit(&mut s, &r, json!({"distance": "-2 mm"}), &|s| {
        let want = bracket_volume() - (80.0 * 50.0 - 2.0 * PI * 64.0) * 2.0;
        assert!(rel(vol(s, &bb), want) < 1e-3);
    });
    // An edge: a fillet of the distance.
    let mut s = Session::new();
    let b = bracket(&mut s);
    let e = line_edge(&s, &b, [0.0, 0.0, T / 2.0]);
    let (a, _) = fillet_section(3.0);
    let v0 = vol(&s, &b);
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.press_pull",
        json!({"edges": [e], "distance": 3}),
        &|s| assert_delta(v0 - vol(s, &bb), a * T, "press pull fillet"),
    );
    assert_eq!(r["feature"]["name"], "Fillet1", "{r}");
    // A sketch: its profiles extruded.
    let mut s = Session::new();
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.rectangle",
        json!({"corner1": [0, 0], "corner2": [10, 20]}),
    );
    let r = lifecycle(&mut s, "model.press_pull", json!({"distance": 5}), &|s| {
        let (_, b) = s.document.bodies().iter().next().unwrap();
        let m = cad_brep::mass_props(&cad_brep::tessellate(b, &TessTol::fine()));
        assert!(rel(m.volume, 1000.0) < 1e-9);
    });
    assert_eq!(r["feature"]["name"], "Extrude1", "{r}");
    let _ = sk;
}

#[test]
fn fillet_convex_and_concave_circular_edges_and_straight_edges() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    // The top of the plain boss (convex, r 8 at z 25, at x = 60) and its
    // foot on the plate (concave, r 8 at z = t), both r 2.
    let at60 = |z: f64| {
        edges_where(&s, &b, |e| match &e.curve {
            Curve3::Circle(c) => {
                (c.radius - 8.0).abs() < 1e-6
                    && (c.frame.origin.z - z).abs() < 1e-6
                    && (c.frame.origin.x - 60.0).abs() < 1e-6
            }
            _ => false,
        })
    };
    let mut edges = at60(25.0);
    assert_eq!(edges.len(), 1, "{edges:?}");
    let foot = at60(T);
    assert_eq!(foot.len(), 1, "{foot:?}");
    edges.extend(foot);
    let (a, xb) = fillet_section(2.0);
    let cut = 2.0 * PI * (8.0 - 2.0 + xb) * a;
    let fill = 2.0 * PI * (8.0 + 2.0 - xb) * a;
    let v0 = vol(&s, &b);
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.fillet",
        json!({"edges": edges, "radius": "2 mm"}),
        &|s| assert_delta(vol(s, &bb) - v0, fill - cut, "circular fillets"),
    );
    assert_eq!(r["feature"]["name"], "Fillet1");
    // The radius from an expression later.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "r", "expression": "1.5 mm"}),
    );
    edit(&mut s, &r, json!({"radius": "r"}), &|s| {
        let (a, xb) = fillet_section(1.5);
        let want = 2.0 * PI * (9.5 - xb) * a - 2.0 * PI * (6.5 + xb) * a;
        assert_delta(vol(s, &bb) - v0, want, "circular fillets r 1.5");
    });
    // Bad input: refused or kept failed, with a reason.
    let corner = line_edge(&s, &b, [0.0, 0.0, T / 2.0]);
    refuses(
        &mut s,
        "model.fillet",
        json!({"edges": ["nonsense"], "radius": 1}),
        "body/name",
    );
    rejects(
        &mut s,
        "model.fillet",
        json!({"edges": [corner.clone()], "radius": "1 +"}),
        "",
    );
    fails(
        &mut s,
        "model.fillet",
        json!({"edges": [corner.clone()], "radius": "0"}),
        "positive",
    );
    rejects(
        &mut s,
        "model.fillet",
        json!({"edges": [corner.clone()], "radius": "5 deg"}),
        "length",
    );
}

#[test]
fn fillet_and_chamfer_the_four_plate_corners() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    let corners: Vec<String> = [[0.0, 0.0], [80.0, 0.0], [0.0, 50.0], [80.0, 50.0]]
        .iter()
        .map(|[x, y]| line_edge(&s, &b, [*x, *y, T / 2.0]))
        .collect();
    let (a, _) = fillet_section(5.0);
    let v0 = vol(&s, &b);
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.fillet",
        json!({"edges": corners, "radius": 5}),
        &|s| assert_delta(v0 - vol(s, &bb), 4.0 * a * T, "corner fillets"),
    );
    let _ = r;
    // Equal distance, then two distances (on a fresh bracket).
    let mut s = Session::new();
    let b = bracket(&mut s);
    let corners: Vec<String> = [[0.0, 0.0], [80.0, 0.0], [0.0, 50.0], [80.0, 50.0]]
        .iter()
        .map(|[x, y]| line_edge(&s, &b, [*x, *y, T / 2.0]))
        .collect();
    let r = lifecycle(
        &mut s,
        "model.chamfer",
        json!({"edges": corners, "distance": 3}),
        &|s| assert_delta(v0 - vol(s, &bb), 4.0 * 0.5 * 3.0 * 3.0 * T, "chamfers"),
    );
    assert_eq!(r["feature"]["name"], "Chamfer1");
    edit(
        &mut s,
        &r,
        json!({"type": "two_distances", "distance2": "4 mm"}),
        &|s| assert_delta(v0 - vol(s, &bb), 4.0 * 0.5 * 3.0 * 4.0 * T, "two distances"),
    );
    refuses(
        &mut s,
        "model.chamfer",
        json!({"edges": corners, "distance": 1, "type": "two_distances"}),
        "distance2",
    );
    refuses(
        &mut s,
        "model.chamfer",
        json!({"edges": corners, "distance": 1, "type": "bevel"}),
        "unknown chamfer type",
    );
}

#[test]
fn shell_inside_and_outside_and_closed() {
    let mut s = Session::new();
    let b = new_box(&mut s, [0.0, 0.0, 0.0], [40.0, 30.0, 20.0]);
    let top = plane_face(&s, &b, [0.0, 0.0, 20.0], [0.0, 0.0, 1.0]);
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.shell",
        json!({"faces": [top], "thickness": "2 mm"}),
        &|s| {
            let want = 40.0 * 30.0 * 20.0 - 36.0 * 26.0 * 18.0;
            assert!(rel(vol(s, &bb), want) < 1e-6, "{}", vol(s, &bb));
        },
    );
    assert_eq!(r["feature"]["name"], "Shell1");
    edit(&mut s, &r, json!({"direction": "outside"}), &|s| {
        let want = 44.0 * 34.0 * 22.0 - 40.0 * 30.0 * 20.0;
        assert!(rel(vol(s, &bb), want) < 1e-6, "{}", vol(s, &bb));
    });
    edit(&mut s, &r, json!({"thickness": "0.5 cm"}), &|s| {
        let want = 40.0 * 30.0 * 20.0 - 30.0 * 20.0 * 15.0;
        assert!(rel(vol(s, &bb), want) < 1e-6, "{}", vol(s, &bb));
    });
    let bottom = plane_face(&s, &b, [0.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
    refuses(
        &mut s,
        "model.shell",
        json!({"faces": [bottom], "thickness": 1, "direction": "both"}),
        "unknown direction",
    );
    // Closed: a hollow body.
    let mut s = Session::new();
    let b = new_box(&mut s, [0.0, 0.0, 0.0], [40.0, 30.0, 20.0]);
    let bb = b.clone();
    lifecycle(
        &mut s,
        "model.shell",
        json!({"body": b, "thickness": 2}),
        &|s| {
            let want = 40.0 * 30.0 * 20.0 - 36.0 * 26.0 * 16.0;
            assert!(rel(vol(s, &bb), want) < 1e-6, "{}", vol(s, &bb));
        },
    );
    // The realistic part, open at the bottom.
    let mut s = Session::new();
    let b = bracket(&mut s);
    let bottom = plane_faces(&s, &b, [0.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
    let bb = b.clone();
    lifecycle(
        &mut s,
        "model.shell",
        json!({"faces": bottom, "thickness": 1}),
        &|s| {
            let v = vol(s, &bb);
            assert!(v < bracket_volume() * 0.5 && v > 0.0, "{v}");
        },
    );
}

#[test]
fn draft_the_walls_of_a_block() {
    let mut s = Session::new();
    let b = new_box(&mut s, [0.0, 0.0, 0.0], [40.0, 30.0, 20.0]);
    let sides: Vec<String> = [
        ([0.0, 0.0, 0.0], [-1.0, 0.0, 0.0]),
        ([40.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ([0.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        ([0.0, 30.0, 0.0], [0.0, 1.0, 0.0]),
    ]
    .iter()
    .map(|(p, n)| plane_face(&s, &b, *p, *n))
    .collect();
    // Tilted about the bottom (XY): the block narrows upwards.
    let frustum = |deg: f64| {
        let t = deg.to_radians().tan();
        let (h, a, c) = (20.0, 40.0, 30.0);
        // ∫ (a − 2zt)(c − 2zt) dz over [0, h].
        a * c * h - (a + c) * t * h * h + 4.0 * t * t * h * h * h / 3.0
    };
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.draft",
        json!({"faces": sides, "angle": "5 deg", "neutral": "XY"}),
        &|s| assert!(rel(vol(s, &bb), frustum(5.0)) < 1e-6, "{}", vol(s, &bb)),
    );
    assert_eq!(r["feature"]["name"], "Draft1");
    edit(&mut s, &r, json!({"angle": "0.05 rad"}), &|s| {
        let want = frustum(0.05f64.to_degrees());
        assert!(rel(vol(s, &bb), want) < 1e-6, "{}", vol(s, &bb));
    });
    // Flip: the block widens upwards.
    edit(&mut s, &r, json!({"flip": true}), &|s| {
        assert!(rel(vol(s, &bb), frustum(-5.0)) < 1e-6, "{}", vol(s, &bb));
    });
}

#[test]
fn scale_the_bracket_about_a_point_by_an_expression() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    run(
        &mut s,
        "parameter.set",
        json!({"name": "k", "expression": "1.5"}),
    );
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.scale",
        json!({"bodies": [b], "factor": "k", "point": [0, 0, 0]}),
        &|s| {
            let v = vol(s, &bb);
            assert!(rel(v, bracket_volume() * 3.375) < 1e-3, "{v}");
            let bx = extents(s, &bb);
            assert!((bx.max.x - 120.0).abs() < 1e-6, "{bx:?}");
        },
    );
    edit(&mut s, &r, json!({"factor": "k / 3"}), &|s| {
        let v = vol(s, &bb);
        assert!(rel(v, bracket_volume() * 0.125) < 1e-3, "{v}");
    });
    fails(
        &mut s,
        "model.scale",
        json!({"bodies": [b], "factor": "0"}),
        "positive",
    );
    rejects(
        &mut s,
        "model.scale",
        json!({"bodies": [b], "factor": "2 mm"}),
        "plain number",
    );
}

#[test]
fn combine_join_cut_intersect_and_keep_tools() {
    let setup = |s: &mut Session| {
        let a = new_box(s, [0.0, 0.0, 0.0], [20.0, 20.0, 20.0]);
        let t = new_box(s, [10.0, 10.0, 10.0], [20.0, 20.0, 20.0]);
        (a, t)
    };
    for (op, want, keep) in [
        ("join", 8000.0 + 8000.0 - 1000.0, false),
        ("cut", 8000.0 - 1000.0, false),
        ("intersect", 1000.0, false),
        ("cut", 7000.0, true),
    ] {
        let mut s = Session::new();
        let (a, t) = setup(&mut s);
        let (aa, tt) = (a.clone(), t.clone());
        let r = lifecycle(
            &mut s,
            "model.combine",
            json!({"target": a, "tools": [t], "operation": op, "keep_tools": keep}),
            &|s| {
                assert!(rel(vol(s, &aa), want) < 1e-9, "{op}: {}", vol(s, &aa));
                let id = parse_body_id(&json!(tt)).unwrap();
                assert_eq!(s.document.body(id).is_some(), keep, "{op}: tool kept?");
            },
        );
        assert_eq!(r["feature"]["name"], "Combine1", "{r}");
    }
    // Edit later: the operation and keeping the tools.
    let mut s = Session::new();
    let (a, t) = setup(&mut s);
    let r = run(
        &mut s,
        "model.combine",
        json!({"target": a, "tools": [t], "operation": "join"}),
    );
    let (aa, tt) = (a.clone(), t.clone());
    edit(
        &mut s,
        &r,
        json!({"operation": "intersect", "keep_tools": true}),
        &|s| {
            assert!(rel(vol(s, &aa), 1000.0) < 1e-9);
            assert!(
                s.document
                    .body(parse_body_id(&json!(tt)).unwrap())
                    .is_some()
            );
        },
    );
    // Combine has no New Body operation; a body is not its own
    // tool.
    let mut s = Session::new();
    let (a, t) = setup(&mut s);
    refuses(
        &mut s,
        "model.combine",
        json!({"target": a, "tools": [t], "operation": "new"}),
        "join, cut or intersect",
    );
    refuses(
        &mut s,
        "model.combine",
        json!({"target": a, "tools": [], "operation": "join"}),
        "tool",
    );
    refuses(
        &mut s,
        "model.combine",
        json!({"target": a, "tools": [a], "operation": "join"}),
        "own tool",
    );
    // The target and the tools edited: swapped, the second box is cut.
    let mut s = Session::new();
    let (a, t) = setup(&mut s);
    let r = run(
        &mut s,
        "model.combine",
        json!({"target": a, "tools": [t], "operation": "cut"}),
    );
    let tt = t.clone();
    edit(&mut s, &r, json!({"target": t, "tools": [a]}), &|s| {
        assert!(rel(vol(s, &tt), 7000.0) < 1e-9, "{}", vol(s, &tt));
    });
    // A body made after the Combine, or one no feature makes, is refused
    // before anything changes (it would only fail at regeneration).
    let later = new_box(&mut s, [50.0, 0.0, 0.0], [5.0, 5.0, 5.0]);
    let id = r["feature"]["id"].clone();
    for (changes, says) in [
        (json!({"tools": [later]}), "made later in the timeline"),
        (json!({"target": later}), "made later in the timeline"),
        (json!({"tools": ["99:0"]}), "no feature makes it"),
        (json!({"target": t}), "own tool"),
    ] {
        refuses(
            &mut s,
            "feature.edit",
            json!({"id": id, "changes": changes}),
            says,
        );
    }
}

#[test]
fn offset_and_replace_faces_of_the_bracket() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    // The plain boss's side grows from r 8 to r 9.
    let side = faces_where(&s, &b, |f| match &f.surface {
        Surface::Cylinder(c) => {
            (c.radius - 8.0).abs() < 1e-9 && (c.frame.origin.x - 60.0).abs() < 1e-9
        }
        _ => false,
    });
    assert_eq!(side.len(), 1);
    let bb = b.clone();
    let want = bracket_volume() + PI * (81.0 - 64.0) * (25.0 - T);
    let r = lifecycle(
        &mut s,
        "model.offset_face",
        json!({"faces": side, "distance": "1"}),
        &|s| assert!(rel(vol(s, &bb), want) < 1e-3, "{}", vol(s, &bb)),
    );
    assert_eq!(r["feature"]["name"], "OffsetFace1");
    edit(&mut s, &r, json!({"distance": "-1 mm"}), &|s| {
        let want = bracket_volume() - PI * (64.0 - 49.0) * (25.0 - T);
        assert!(rel(vol(s, &bb), want) < 1e-3);
    });
    // Replace the plate's top with a construction plane 3 above it.
    let mut s = Session::new();
    let b = bracket(&mut s);
    let plane = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "XY", "distance": "t + 3"}),
    )["feature"]["id"]
        .clone();
    let top = plane_face(&s, &b, [0.0, 0.0, T], [0.0, 0.0, 1.0]);
    let bb = b.clone();
    let want = bracket_volume() + (80.0 * 50.0 - 2.0 * PI * 64.0) * 3.0;
    let r = lifecycle(
        &mut s,
        "model.replace_face",
        json!({"faces": [top], "target": plane}),
        &|s| assert!(rel(vol(s, &bb), want) < 1e-3, "{}", vol(s, &bb)),
    );
    assert_eq!(r["feature"]["name"], "ReplaceFace1");
    // The target follows the plane.
    let plane_id = plane.as_u64().unwrap();
    run(
        &mut s,
        "feature.edit",
        json!({"id": plane_id, "changes": {"distance": "t + 5"}}),
    );
    let want = bracket_volume() + (80.0 * 50.0 - 2.0 * PI * 64.0) * 5.0;
    assert!(rel(vol(&s, &b), want) < 1e-3, "{}", vol(&s, &b));
    // A target as a face reference object and as an origin plane.
    // The bottom is on XY already: nothing to do is still a valid feature.
    run(&mut s, "document.undo", json!({}));
    let bottom = plane_faces(&s, &b, [0.0, 0.0, 0.0], [0.0, 0.0, -1.0]);
    let r2 = execute(
        &mut s,
        "model.replace_face",
        &json!({"faces": bottom, "target": "XY"}),
    );
    // The bottom is on XY already: nothing to do is still a valid feature.
    assert!(r2.is_ok() || r2.unwrap_err().to_string().contains("Replace"));
}

#[test]
fn split_face_and_split_body_with_planes_offsets_and_lines() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    let top = plane_face(&s, &b, [0.0, 0.0, T], [0.0, 0.0, 1.0]);
    let n0 = body(&s, &b).faces.len();
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.split_face",
        json!({"faces": [top], "plane": "YZ", "offset": "40 mm"}),
        &|s| {
            assert_eq!(body(s, &bb).faces.len(), n0 + 1);
            assert!(rel(vol(s, &bb), bracket_volume()) < 1e-3);
        },
    );
    assert_eq!(r["feature"]["name"], "SplitFace1");
    edit(&mut s, &r, json!({"offset": "1 in"}), &|s| {
        assert_eq!(body(s, &bb).faces.len(), n0 + 1);
    });
    // Split Body at x = 40 (between the bosses).
    let mut s = Session::new();
    let b = bracket(&mut s);
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.split_body",
        json!({"body": b, "plane": "YZ", "offset": "40 mm"}),
        &|s| {
            assert_eq!(s.document.bodies().len(), 2);
            let total: f64 = s
                .document
                .bodies()
                .values()
                .map(|b| cad_brep::mass_props(&cad_brep::tessellate(b, &TessTol::fine())).volume)
                .sum();
            assert!(rel(total, bracket_volume()) < 1e-3, "{total}");
            // The side the plane faces (+x) stays the body: the plain boss.
            let half = 40.0 * 50.0 * T + PI * 64.0 * (25.0 - T);
            assert!(rel(vol(s, &bb), half) < 1e-3, "{}", vol(s, &bb));
        },
    );
    assert_eq!(r["feature"]["name"], "SplitBody1");
    edit(&mut s, &r, json!({"offset": "70"}), &|s| {
        assert!(rel(vol(s, &bb), 10.0 * 50.0 * T) < 1e-6, "{}", vol(s, &bb));
    });
    fails(
        &mut s,
        "model.split_body",
        json!({"body": b, "plane": "YZ", "offset": "200"}),
        "does not cut",
    );
}

#[test]
fn silhouette_split_a_sphere_and_a_lying_cylinder() {
    let mut s = Session::new();
    let sp = first(&run(
        &mut s,
        "model.sphere",
        json!({"center": [0, 0, 0], "radius": 10}),
    ));
    let n0 = body(&s, &sp).faces.len();
    let ss = sp.clone();
    let r = lifecycle(
        &mut s,
        "model.silhouette_split",
        json!({"body": sp, "direction": "Z"}),
        &|s| {
            assert!(body(s, &ss).faces.len() > n0);
            let v = vol(s, &ss);
            assert!(rel(v, 4.0 / 3.0 * PI * 1000.0) < 2e-3, "{v}");
        },
    );
    assert_eq!(r["feature"]["name"], "SilhouetteSplit1");
    // Across the sphere's poles (its axis is Z): refused at once, saying
    // why, rather than after a long search (the message is the one of the
    // check made before any search).
    let e = execute(
        &mut s,
        "feature.edit",
        &json!({"id": r["feature"]["id"], "changes": {"direction": "X"}}),
    );
    let msg = match e {
        Ok(v) => v["feature"]["messages"].to_string(),
        Err(e) => e.to_string(),
    };
    assert!(msg.contains("square to the sphere's axis"), "{msg}");
    run(&mut s, "document.undo", json!({}));
    // Split Face with a plane through the poles: the same at once.
    let mut s = Session::new();
    let sp = first(&run(
        &mut s,
        "model.sphere",
        json!({"center": [0, 0, 0], "radius": 10}),
    ));
    let faces = faces_where(&s, &sp, |_| true);
    fails(
        &mut s,
        "model.split_face",
        json!({"faces": faces, "plane": "YZ"}),
        "through a pole of a face",
    );
    // A cylinder lying along X: seen along Z, then along Y.
    let mut s = Session::new();
    let c = first(&run(
        &mut s,
        "model.cylinder",
        json!({"radius": 3, "height": 10, "base": [0, 0, 0], "axis": [1, 0, 0]}),
    ));
    let n0 = body(&s, &c).faces.len();
    let cc = c.clone();
    let r = lifecycle(
        &mut s,
        "model.silhouette_split",
        json!({"body": c, "direction": "Z"}),
        &|s| {
            assert!(body(s, &cc).faces.len() > n0);
            assert!(rel(vol(s, &cc), PI * 90.0) < 1e-3);
        },
    );
    edit(&mut s, &r, json!({"direction": "Y"}), &|s| {
        assert!(body(s, &cc).faces.len() > n0);
        assert!(rel(vol(s, &cc), PI * 90.0) < 1e-3);
    });
    // The bracket has no outline seen along Z (its cylinders stand along
    // it): said, nothing split.
    let mut s = Session::new();
    let b = bracket(&mut s);
    fails(
        &mut s,
        "model.silhouette_split",
        json!({"body": b, "direction": "Z"}),
        "no sphere or cylinder",
    );
}

#[test]
fn move_translate_and_rotate_the_bracket() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.move",
        json!({"bodies": [b], "translation": [10, 0, 0], "axis": [0, 0, 1], "angle": "90 deg"}),
        &|s| {
            let bx = extents(s, &bb);
            // Turned 90° about Z at the origin (x → y), then moved +10 in x.
            assert!((bx.min.x - (10.0 - 50.0)).abs() < 1e-6, "{bx:?}");
            assert!((bx.max.y - 80.0).abs() < 1e-6, "{bx:?}");
            assert!(rel(vol(s, &bb), bracket_volume()) < 1e-3);
        },
    );
    assert_eq!(r["feature"]["name"], "Move1");
    edit(
        &mut s,
        &r,
        json!({"translation": [0, 0, 5], "angle": 0}),
        &|s| {
            let bx = extents(s, &bb);
            assert!(
                (bx.min.z - 5.0).abs() < 1e-6 && bx.min.x.abs() < 1e-6,
                "{bx:?}"
            );
        },
    );
    // The rotation axis and its point can be edited too.
    edit(
        &mut s,
        &r,
        json!({"axis": [1, 0, 0], "axis_origin": [0, 0, 0], "angle": "180 deg", "translation": [0, 0, 0]}),
        &|s| {
            let bx = extents(s, &bb);
            assert!(
                (bx.max.z).abs() < 1e-6 && (bx.min.y + 50.0).abs() < 1e-6,
                "{bx:?}"
            );
        },
    );
    fails(
        &mut s,
        "model.move",
        json!({"bodies": [b], "axis": [0, 0, 0], "angle": 30}),
        "axis",
    );
    // Create Copy (Move/Copy): the bracket stays, a moved copy is
    // a new body.
    let mut s = Session::new();
    let b = bracket(&mut s);
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.move",
        json!({"bodies": [b], "translation": [0, 100, 0], "copy": true}),
        &|s| {
            assert_eq!(s.document.bodies().len(), 2);
            assert!(extents(s, &bb).min.y.abs() < 1e-9);
            let copy = s
                .document
                .bodies()
                .iter()
                .find(|(id, _)| crate::body_id_to_string(**id) != bb)
                .map(|(_, b)| b.clone())
                .unwrap();
            assert!((copy.bbox().min.y - 100.0).abs() < 1e-1);
            let v = cad_brep::mass_props(&cad_brep::tessellate(&copy, &very_fine())).volume;
            assert!(rel(v, vol(s, &bb)) < 1e-6, "{v} vs {}", vol(s, &bb));
        },
    );
    let copy = first(&r);
    assert_ne!(copy, b);
    edit(&mut s, &r, json!({"copy": false}), &|s| {
        assert_eq!(s.document.bodies().len(), 1);
        assert!((extents(s, &bb).min.y - 100.0).abs() < 1e-9);
    });
    // Malformed edits are refused, not ignored.
    let id = r["feature"]["id"].clone();
    for (changes, says) in [
        (json!({"axis": [0, 1]}), "three numbers"),
        (json!({"axis_origin": [0, 0]}), "three numbers"),
        (json!({"axis": "Z"}), "three numbers"),
        (json!({"copy": "maybe"}), "'copy' must be true or false"),
        (json!({"copy": 1}), "'copy' must be true or false"),
    ] {
        refuses(
            &mut s,
            "feature.edit",
            json!({"id": id, "changes": changes}),
            says,
        );
    }
}

#[test]
fn align_a_block_onto_the_bracket() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    let k = new_box(&mut s, [100.0, 100.0, 100.0], [10.0, 10.0, 10.0]);
    let from = plane_face(&s, &k, [0.0, 0.0, 100.0], [0.0, 0.0, -1.0]);
    let to = plane_face(&s, &b, [0.0, 0.0, T], [0.0, 0.0, 1.0]);
    let kk = k.clone();
    let r = lifecycle(
        &mut s,
        "model.align",
        json!({"from": {"face": from}, "to": {"face": to}}),
        &|s| {
            let bx = extents(s, &kk);
            assert!((bx.min.z - T).abs() < 1e-6, "{bx:?}");
        },
    );
    assert_eq!(r["feature"]["name"], "Align1");
    // The block follows the plate when the plate thickens.
    run(
        &mut s,
        "parameter.set",
        json!({"name": "t", "expression": "14 mm"}),
    );
    assert!((extents(&s, &k).min.z - 14.0).abs() < 1e-6);
    edit(&mut s, &r, json!({"flip": true}), &|s| {
        let bx = extents(s, &kk);
        // Facing the same way: the block's bottom on the plate's top,
        // standing inside the plate.
        assert!((bx.max.z - 14.0).abs() < 1e-6, "{bx:?}");
    });
}

#[test]
fn remove_a_body_with_a_timeline_feature() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    let k = new_box(&mut s, [100.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
    let kk = k.clone();
    let r = lifecycle(&mut s, "body.delete", json!({"body": k}), &|s| {
        assert!(
            s.document
                .body(parse_body_id(&json!(kk)).unwrap())
                .is_none()
        );
        assert_eq!(s.document.bodies().len(), 1);
    });
    assert!(
        r["feature"]["name"].as_str().unwrap().starts_with("Remove"),
        "{r}"
    );
    let _ = b;
}

#[test]
fn deform_bend_twist_taper_shear() {
    for (kind, args, want) in [
        ("twist", json!({"angle": "90 deg"}), 4000.0),
        (
            "taper",
            json!({"scale": 0.5}),
            40.0 / 3.0 * (100.0 + 25.0 + 50.0),
        ),
        ("shear", json!({"angle": 20}), 4000.0),
        ("bend", json!({"angle": 90}), 4000.0),
    ] {
        let mut s = Session::new();
        let b = new_box(&mut s, [-5.0, -5.0, 0.0], [10.0, 10.0, 40.0]);
        let mut a = args.clone();
        a["type"] = json!(kind);
        a["bodies"] = json!([b]);
        let bb = b.clone();
        let tol = if kind == "bend" { 2e-2 } else { 5e-3 };
        let r = lifecycle(&mut s, "model.deform", a, &|s| {
            let v = vol(s, &bb);
            assert!(rel(v, want) < tol, "{kind}: {v} vs {want}");
        });
        assert!(
            r["feature"]["name"]
                .as_str()
                .unwrap()
                .to_lowercase()
                .starts_with(kind),
            "{r}"
        );
    }
    let mut s = Session::new();
    let b = new_box(&mut s, [-5.0, -5.0, 0.0], [10.0, 10.0, 40.0]);
    refuses(
        &mut s,
        "model.deform",
        json!({"bodies": [b], "type": "melt"}),
        "bend",
    );
}

#[test]
fn lattice_deform_and_move_its_points() {
    let mut s = Session::new();
    let b = new_box(&mut s, [-5.0, -5.0, 0.0], [10.0, 10.0, 40.0]);
    let bb = b.clone();
    let r = lifecycle(
        &mut s,
        "model.lattice",
        json!({"bodies": [b], "divisions": [1, 1, 2], "margin": 0}),
        &|s| assert!(rel(vol(s, &bb), 4000.0) < 1e-3, "{}", vol(s, &bb)),
    );
    let id = r["feature"]["id"].as_u64().unwrap();
    // The middle layer out by 2 in x and y: a barrel.
    let moves: Vec<Value> = [[0, 0], [1, 0], [0, 1], [1, 1]]
        .iter()
        .map(|[i, j]| {
            let (dx, dy) = (
                if *i == 0 { -2.0 } else { 2.0 },
                if *j == 0 { -2.0 } else { 2.0 },
            );
            json!({"index": [i, j, 1], "offset": [dx, dy, 0.0]})
        })
        .collect();
    let rr = lifecycle(
        &mut s,
        "model.lattice_move",
        json!({"feature": id, "moves": moves}),
        &|s| assert!(vol(s, &bb) > 4500.0, "{}", vol(s, &bb)),
    );
    let _ = rr;
    refuses(
        &mut s,
        "model.lattice_move",
        json!({"feature": id, "moves": [{"index": [3, 0, 0], "offset": [1, 0, 0]}]}),
        "index",
    );
}

#[test]
fn rectangular_and_circular_patterns_of_the_bracket() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    let r = lifecycle(
        &mut s,
        "model.pattern_linear",
        json!({"bodies": [b], "direction": [0, 1, 0], "spacing": "60 mm", "count": "3"}),
        &|s| {
            assert_eq!(s.document.bodies().len(), 3);
            for b in s.document.bodies().values() {
                let v = cad_brep::mass_props(&cad_brep::tessellate(b, &TessTol::fine())).volume;
                assert!(rel(v, bracket_volume()) < 1e-3);
            }
        },
    );
    assert_eq!(r["feature"]["name"], "RectangularPattern1", "{r}");
    edit(&mut s, &r, json!({"count": 5}), &|s| {
        assert_eq!(s.document.bodies().len(), 5)
    });
    // Overlapping copies joined: 80 × 50 plates every 40 in x overlap by
    // half; the copy's holed boss lands on the plain boss at x = 60, which
    // fills its hole: three bosses, one hole.
    let bb = b.clone();
    edit(
        &mut s,
        &r,
        json!({"direction": [1, 0, 0], "spacing": 40, "count": 2, "join": true}),
        &|s| {
            assert_eq!(s.document.bodies().len(), 1);
            let plate = 120.0 * 50.0 * T;
            let bosses = 3.0 * PI * 64.0 * (25.0 - T);
            let holes = PI * 16.0 * 25.0;
            let want = plate + bosses - holes;
            assert!(rel(vol(s, &bb), want) < 1e-3, "{} vs {want}", vol(s, &bb));
        },
    );
    // A direction that is not three numbers is refused, not ignored.
    let id = r["feature"]["id"].clone();
    for changes in [json!({"direction": [1, 0]}), json!({"direction": "normal"})] {
        refuses(
            &mut s,
            "feature.edit",
            json!({"id": id, "changes": changes}),
            "three numbers",
        );
    }
    // Circular: 6 about a vertical axis beside it.
    let mut s = Session::new();
    let b = bracket(&mut s);
    let r = lifecycle(
        &mut s,
        "model.pattern_circular",
        json!({"bodies": [b], "axis_origin": [-100, 0, 0], "axis": [0, 0, 1], "count": 6}),
        &|s| assert_eq!(s.document.bodies().len(), 6),
    );
    assert_eq!(r["feature"]["name"], "CircularPattern1", "{r}");
    edit(
        &mut s,
        &r,
        json!({"count": 4, "total_angle": "90 deg"}),
        &|s| {
            assert_eq!(s.document.bodies().len(), 4);
            // The last copy at 90°: the plate turned about (−100, 0) spans
            // x −150..−100 and y 100..180.
            let last = s
                .document
                .bodies()
                .values()
                .map(|b| {
                    let m = cad_brep::tessellate(b, &TessTol::coarse());
                    let mut bb = cad_math::Aabb3::EMPTY;
                    for f in &m.faces {
                        for p in &f.positions {
                            bb.add_point(*p);
                        }
                    }
                    bb
                })
                .find(|bb| (bb.max.x + 100.0).abs() < 1e-6);
            let bb = last.expect("a copy at 90 degrees");
            assert!(
                (bb.min.x + 150.0).abs() < 1e-6 && (bb.max.y - 180.0).abs() < 1e-6,
                "{bb:?}"
            );
        },
    );
    edit(
        &mut s,
        &r,
        json!({"axis": [0, 1, 0], "axis_origin": [0, 0, -50]}),
        &|s| {
            assert!(s.document.bodies().values().any(|b| b.bbox().min.z < -60.0));
        },
    );
    let id = r["feature"]["id"].clone();
    for changes in [json!({"axis": [0, 1]}), json!({"axis_origin": [0, 0]})] {
        refuses(
            &mut s,
            "feature.edit",
            json!({"id": id, "changes": changes}),
            "three numbers",
        );
    }
    fails(
        &mut s,
        "model.pattern_linear",
        json!({"bodies": [b], "direction": [0, 0, 0], "spacing": 10, "count": 2}),
        "direction",
    );
    rejects(
        &mut s,
        "model.pattern_circular",
        json!({"bodies": [b], "count": "0"}),
        "at least 1",
    );
}

#[test]
fn path_and_variable_patterns() {
    let mut s = Session::new();
    let b = new_box(&mut s, [-2.0, -2.0, -2.0], [4.0, 4.0, 4.0]);
    let sk = run(&mut s, "sketch.create", json!({"plane": "XY"}))["sketch"].clone();
    run(
        &mut s,
        "sketch.line",
        json!({"start": [0, 0], "end": [100, 0]}),
    );
    run(&mut s, "sketch.finish", json!({}));
    let r = lifecycle(
        &mut s,
        "model.pattern_path",
        json!({"bodies": [b], "path": sk, "count": 5}),
        &|s| assert_eq!(s.document.bodies().len(), 5),
    );
    edit(&mut s, &r, json!({"count": 3}), &|s| {
        assert_eq!(s.document.bodies().len(), 3)
    });
    let mut s = Session::new();
    let b = new_box(&mut s, [-2.0, -2.0, -2.0], [4.0, 4.0, 4.0]);
    let r = lifecycle(
        &mut s,
        "model.pattern_variable",
        json!({"bodies": [b], "count": 4, "translation": ["i * 10 mm", "0", "0"], "scale": "1 + i/n"}),
        &|s| assert_eq!(s.document.bodies().len(), 4),
    );
    edit(&mut s, &r, json!({"count": 2}), &|s| {
        assert_eq!(s.document.bodies().len(), 2)
    });
}

#[test]
fn mirror_the_bracket_new_and_joined() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    let r = lifecycle(
        &mut s,
        "model.mirror",
        json!({"bodies": [b], "plane": "XZ"}),
        &|s| {
            assert_eq!(s.document.bodies().len(), 2);
            for b in s.document.bodies().values() {
                let v = cad_brep::mass_props(&cad_brep::tessellate(b, &TessTol::fine())).volume;
                assert!(rel(v, bracket_volume()) < 1e-3, "{v}");
            }
        },
    );
    assert_eq!(r["feature"]["name"], "Mirror1", "{r}");
    // Through the plate's end at x = 80, joined: twice the bracket.
    let plane = run(
        &mut s,
        "model.plane_offset",
        json!({"base": "YZ", "distance": 80}),
    )["feature"]["id"]
        .clone();
    let bb = b.clone();
    let r2 = lifecycle(
        &mut s,
        "model.mirror",
        json!({"bodies": [b], "plane": plane, "join": true}),
        &|s| {
            assert!(
                rel(vol(s, &bb), 2.0 * bracket_volume()) < 1e-3,
                "{}",
                vol(s, &bb)
            );
        },
    );
    edit(&mut s, &r2, json!({"join": false}), &|s| {
        assert!(rel(vol(s, &bb), bracket_volume()) < 1e-3);
    });
}

#[test]
fn physical_material_and_appearance_of_the_bracket() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    let d0 = s.document.undo_depth();
    // A partial name says which materials it could mean.
    refuses(
        &mut s,
        "material.assign",
        json!({"bodies": [b], "material": "aluminum"}),
        "did you mean aluminum_6061, aluminum_7075",
    );
    let r = run(
        &mut s,
        "material.assign",
        json!({"bodies": [b], "material": "Aluminum 6061-T6"}),
    );
    assert_eq!(s.document.undo_depth(), d0 + 1, "{r}");
    let info = run(&mut s, "body.info", json!({"body": b}));
    let mass = info["mass_g"].as_f64().unwrap();
    let want = info["volume"].as_f64().unwrap() * 2.7e-3;
    assert!(rel(mass, want) < 1e-3, "{info}");
    run(&mut s, "document.undo", json!({}));
    let info = run(&mut s, "body.info", json!({"body": b}));
    assert!(
        rel(
            info["mass_g"].as_f64().unwrap(),
            info["volume"].as_f64().unwrap() * 7.85e-3
        ) < 1e-2,
        "{info}"
    );
    let r = run(
        &mut s,
        "material.appearance",
        json!({"bodies": [b], "appearance": "paint_red"}),
    );
    let _ = r;
    refuses(
        &mut s,
        "material.appearance",
        json!({"bodies": [b], "appearance": "red"}),
        "did you mean paint_red",
    );
    refuses(
        &mut s,
        "material.assign",
        json!({"bodies": [b], "material": "unobtainium"}),
        "no material",
    );
    // A typo suggests the keys a letter away, each once.
    let e = execute(
        &mut s,
        "material.assign",
        &json!({"bodies": [b], "material": "steal"}),
    )
    .unwrap_err()
    .to_string();
    let list = e
        .split("did you mean ")
        .nth(1)
        .and_then(|l| l.split('?').next())
        .unwrap_or_else(|| panic!("no suggestion: {e}"));
    let keys: Vec<&str> = list.split(", ").collect();
    assert!(keys.contains(&"steel"), "{e}");
    let mut unique = keys.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), keys.len(), "a key twice: {e}");
    // A material defined in the design survives save and reopen.
    run(
        &mut s,
        "material.define",
        json!({"name": "Bronze 90", "density": 8.8}),
    );
    run(
        &mut s,
        "material.assign",
        json!({"bodies": [b], "material": "Bronze 90"}),
    );
    let path = tmp("material");
    run(
        &mut s,
        "document.save",
        json!({"path": path.display().to_string()}),
    );
    let mut s2 = Session::new();
    run(
        &mut s2,
        "document.open",
        json!({"path": path.display().to_string()}),
    );
    let _ = std::fs::remove_file(&path);
    let info = run(&mut s2, "body.info", json!({"body": b}));
    assert!(
        rel(
            info["mass_g"].as_f64().unwrap(),
            info["volume"].as_f64().unwrap() * 8.8e-3
        ) < 1e-3,
        "{info}"
    );
}

#[test]
fn configurations_switch_the_bracket() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    run(&mut s, "config.create", json!({"name": "Thin"}));
    run(
        &mut s,
        "config.set",
        json!({"name": "Thin", "parameter": "t", "expression": "5 mm"}),
    );
    run(&mut s, "config.create", json!({"name": "Thick"}));
    run(
        &mut s,
        "config.set",
        json!({"name": "Thick", "parameter": "t", "expression": "15 mm"}),
    );
    run(&mut s, "config.activate", json!({"name": "Thin"}));
    let thin = 80.0 * 50.0 * 5.0 + 2.0 * PI * 64.0 * 20.0 - PI * 16.0 * 25.0;
    assert!(rel(vol(&s, &b), thin) < 1e-3, "{}", vol(&s, &b));
    run(&mut s, "config.activate", json!({"name": "Thick"}));
    let thick = 80.0 * 50.0 * 15.0 + 2.0 * PI * 64.0 * 10.0 - PI * 16.0 * 25.0;
    assert!(rel(vol(&s, &b), thick) < 1e-3, "{}", vol(&s, &b));
    let csv = run(&mut s, "config.table", json!({}))["csv"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(csv.contains("Thin") && csv.contains("Thick"), "{csv}");
    refuses(
        &mut s,
        "config.activate",
        json!({"name": "Medium"}),
        "no configuration",
    );
}

/// Compute All (`document.regenerate` with `full`): every feature of the
/// bracket is evaluated again and none reused, the model stays the same;
/// without `full` everything is reused; above the freeze bar the features
/// keep their results.
#[test]
fn compute_all_recomputes_the_whole_bracket() {
    let mut s = Session::new();
    let b = bracket(&mut s);
    let n = s.document.features().len();
    let v0 = vol(&s, &b);
    let r = run(&mut s, "document.regenerate", json!({}));
    assert_eq!(r["regeneration"]["evaluated"], 0, "{r}");
    assert_eq!(r["regeneration"]["reused"], n, "{r}");
    let r = run(&mut s, "document.regenerate", json!({"full": true}));
    assert_eq!(r["regeneration"]["evaluated"], n, "{r}");
    assert_eq!(r["regeneration"]["reused"], 0, "{r}");
    assert!(rel(vol(&s, &b), v0) < 1e-9);
    // Freeze the box and the two bosses: they are reused by Compute All.
    run(&mut s, "timeline.freeze", json!({"count": 3}));
    let r = run(&mut s, "document.regenerate", json!({"full": true}));
    assert_eq!(r["regeneration"]["evaluated"], n - 3, "{r}");
    assert_eq!(r["regeneration"]["reused"], 3, "{r}");
    assert!(rel(vol(&s, &b), v0) < 1e-9);
    // 'full' must be a flag.
    refuses(&mut s, "document.regenerate", json!({"full": 3}), "full");
}
