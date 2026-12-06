use crate::*;
use cad_brep::{mass_props, tessellate};
use cad_geom::{Surface, TessTol};
use cad_math::{Point3, Vec2, Vec3};
use cad_sketch::{ConstraintKind, Sketch};

mod construct;
mod generative;
mod modeling;
mod visibility;

fn volume(body: &cad_brep::Body) -> f64 {
    mass_props(&tessellate(body, &TessTol::default())).volume
}

fn rect_sketch(w: f64, h: f64) -> Sketch {
    let mut s = Sketch::new();
    s.add_rectangle(Vec2::ZERO, Vec2::new(w, h));
    s
}

fn total_volume(doc: &Document) -> f64 {
    doc.bodies().values().map(|b| volume(b)).sum()
}

#[test]
fn extrude_box_and_parameter_change() {
    let mut doc = Document::new("test");
    doc.set_parameter("height", "5 mm").unwrap();
    let sk = doc.add_sketch_with(PlaneRef::XY, rect_sketch(20.0, 10.0));
    let ex = doc.add_extrude(sk, vec![], "height", Direction::Normal, Operation::NewBody);
    let report = doc.regenerate();
    assert_eq!(report.evaluated.len(), 2, "{report:?}");
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(doc.bodies().len(), 1);
    let body = doc.body(BodyId::new(ex, 0)).unwrap();
    assert!((volume(body) - 1000.0).abs() < 1e-6);
    assert_eq!(doc.status(sk), FeatureStatus::Ok);
    assert_eq!(doc.status(ex), FeatureStatus::Ok);

    // Nothing changed: everything is reused.
    let report = doc.regenerate();
    assert_eq!(report.evaluated.len(), 0);
    assert_eq!(report.reused.len(), 2);

    // Changing the parameter only recomputes the extrude.
    doc.set_parameter("height", "2 * 5 mm").unwrap();
    let report = doc.regenerate();
    assert_eq!(report.evaluated, vec![ex]);
    assert_eq!(report.reused, vec![sk]);
    assert!((total_volume(&doc) - 2000.0).abs() < 1e-6);

    // Undo restores the old value.
    assert!(doc.undo());
    doc.regenerate();
    assert!((total_volume(&doc) - 1000.0).abs() < 1e-6);
    assert!(doc.redo());
    doc.regenerate();
    assert!((total_volume(&doc) - 2000.0).abs() < 1e-6);
}

/// COM-02: a Join merges the faces of its bodies that lie on one surface
/// (`cad_model::merge_faces`); a feature saved with a reference to a
/// face that was merged into another (by the name it had before the
/// Join) regenerates through the dissolved-name mapping.
#[test]
fn a_feature_referring_to_a_dissolved_face_regenerates() {
    let mut doc = Document::new("test");
    let a = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["10".into(), "10".into(), "10".into()],
    });
    let b = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::new(10.0, 0.0, 0.0),
        size: ["20".into(), "10".into(), "10".into()],
    });
    doc.regenerate();
    let top_of = |body: &cad_brep::Body| {
        body.faces
            .iter()
            .find(|(_, f)| match &f.surface {
                Surface::Plane(p) => {
                    let n = if f.same_sense { p.frame.z } else { -p.frame.z };
                    n.z > 0.999 && (p.frame.origin.z - 10.0).abs() < 1e-9
                }
                _ => false,
            })
            .map(|(_, f)| f.name)
            .unwrap()
    };
    let small_top = top_of(doc.body(BodyId::new(a, 0)).unwrap());
    let large_top = top_of(doc.body(BodyId::new(b, 0)).unwrap());
    let j = doc.add_boolean(
        BodyRef(BodyId::new(a, 0)),
        vec![BodyRef(BodyId::new(b, 0))],
        Operation::Join,
        false,
    );
    let r = doc.regenerate();
    assert!(r.failed.is_empty(), "{r:?}");
    let joined = doc.body(BodyId::new(a, 0)).unwrap();
    assert_eq!(joined.faces.len(), 6, "one box");
    assert_eq!(top_of(joined), large_top, "the larger contributor's name");
    assert!(joined.face_by_name(small_top).is_none());
    assert_eq!(
        joined.face_by_name_or_dissolved(small_top),
        joined.face_by_name(large_top)
    );
    // An Offset Face of the dissolved name moves the merged top.
    let fe = doc.add_face_edit(crate::feature::FaceEditFeature {
        body: BodyRef(BodyId::new(a, 0)),
        faces: vec![small_top],
        kind: crate::feature::FaceEditKind::Offset {
            distance: "5 mm".into(),
        },
    });
    let r = doc.regenerate();
    assert!(r.failed.is_empty(), "{r:?}");
    assert_eq!(doc.status(fe), FeatureStatus::Ok);
    let v = volume(doc.body(BodyId::new(a, 0)).unwrap());
    assert!((v - (3000.0 + 300.0 * 5.0)).abs() < 1e-3, "{v}");
    let _ = j;
}

#[test]
fn appending_a_feature_reuses_everything_before_it() {
    let mut doc = Document::new("test");
    let sk = doc.add_sketch_with(PlaneRef::XY, rect_sketch(20.0, 10.0));
    let ex = doc.add_extrude(sk, vec![], "5 mm", Direction::Normal, Operation::NewBody);
    doc.regenerate();
    // A new feature at the end: only it is evaluated.
    let ex2 = doc.add_extrude(sk, vec![], "3 mm", Direction::Reverse, Operation::NewBody);
    let report = doc.regenerate();
    assert_eq!(report.evaluated, vec![ex2], "{report:?}");
    assert_eq!(report.reused.len(), 2);
    // Inserting before them (rolled back) re-evaluates what follows when
    // the insert is rolled forward.
    doc.set_rollback(Some(1)).unwrap();
    doc.regenerate();
    let early = doc.add_sketch_with(PlaneRef::XY, rect_sketch(4.0, 4.0));
    doc.set_rollback(None).unwrap();
    let report = doc.regenerate();
    assert!(report.evaluated.contains(&early), "{report:?}");
    assert!(report.evaluated.contains(&ex), "{report:?}");
    assert!(report.evaluated.contains(&ex2), "{report:?}");
}

#[test]
fn a_sketch_preview_leaves_the_model_until_the_next_regeneration() {
    let mut doc = Document::new("test");
    let sk = doc.add_sketch_with(PlaneRef::XY, rect_sketch(20.0, 10.0));
    let ex = doc.add_extrude(sk, vec![], "5 mm", Direction::Normal, Operation::NewBody);
    doc.regenerate();
    let profiles = doc.solved_sketch(sk).unwrap().profiles.clone();
    // Drag a corner: the preview solves the sketch and keeps its profiles,
    // the extrude keeps its body.
    let corner = doc.sketch(sk).unwrap().sketch.points().nth(2).unwrap().0;
    let s = doc.sketch_mut_no_snapshot(sk).unwrap();
    cad_sketch::solve_with_drag(s, corner, Vec2::new(30.0, 10.0));
    assert!(doc.preview_sketch(sk));
    let solved = doc.solved_sketch(sk).unwrap();
    assert!(std::sync::Arc::ptr_eq(&solved.profiles, &profiles));
    // The preview shows the dragged geometry.
    let shown = solved.sketch.point(corner).unwrap();
    let defined = doc.sketch(sk).unwrap().sketch.point(corner).unwrap();
    assert!(
        shown.distance(defined) < 1e-7 && shown.x > 20.5,
        "{shown:?} {defined:?}"
    );
    assert!((total_volume(&doc) - 1000.0).abs() < 1e-6);
    assert!(doc.is_dirty());
    // The regeneration brings profiles and the body up to date.
    let report = doc.regenerate();
    assert!(report.evaluated.contains(&ex));
    assert!(!std::sync::Arc::ptr_eq(
        &doc.solved_sketch(sk).unwrap().profiles,
        &profiles
    ));
    assert!((total_volume(&doc) - 1000.0).abs() > 1.0);
}

#[test]
fn independent_branches_are_incremental_and_parallel() {
    let mut doc = Document::new("test");
    let a = doc.add_sketch_with(PlaneRef::XY, rect_sketch(10.0, 10.0));
    let ea = doc.add_extrude(a, vec![], "4", Direction::Normal, Operation::NewBody);
    let mut sb = Sketch::new();
    sb.add_rectangle(Vec2::new(50.0, 0.0), Vec2::new(60.0, 10.0));
    let b = doc.add_sketch_with(PlaneRef::XY, sb);
    let eb = doc.add_extrude(b, vec![], "4", Direction::Normal, Operation::NewBody);
    let report = doc.regenerate();
    assert_eq!(
        report.levels, 2,
        "independent branches share levels: {report:?}"
    );
    assert_eq!(doc.bodies().len(), 2);

    // Edit sketch B: only B's branch recomputes.
    doc.edit_sketch(b, |s| {
        let p = s.points().next().unwrap().0;
        s.add_constraint(ConstraintKind::Fix(p));
    })
    .unwrap();
    let report = doc.regenerate();
    let mut ev = report.evaluated.clone();
    ev.sort();
    assert_eq!(ev, vec![b, eb]);
    let mut re = report.reused.clone();
    re.sort();
    assert_eq!(re, vec![a, ea]);
}

#[test]
fn cut_with_implicit_target() {
    let mut doc = Document::new("test");
    let sk = doc.add_sketch_with(PlaneRef::XY, rect_sketch(20.0, 10.0));
    let ex = doc.add_extrude(sk, vec![], "5", Direction::Normal, Operation::NewBody);
    let mut hole = Sketch::new();
    hole.add_circle(Vec2::new(10.0, 5.0), 2.0);
    let hs = doc.add_sketch_with(PlaneRef::XY, hole);
    let cut = doc.add_extrude(hs, vec![], "5", Direction::Normal, Operation::Cut);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(doc.bodies().len(), 1);
    let expected = 1000.0 - std::f64::consts::PI * 4.0 * 5.0;
    let v = total_volume(&doc);
    assert!(
        (v - expected).abs() < expected * 0.01,
        "volume {v} vs {expected}"
    );
    // The cut modified the body created by the first extrude.
    let r = doc.result(cut).unwrap();
    assert_eq!(r.modified.len(), 1);
    assert_eq!(r.modified[0].0, BodyId::new(ex, 0));
    // The cut depends on the extrude: changing the extrude recomputes the cut.
    doc.edit_feature(ex, |f| {
        if let FeatureKind::Extrude(e) = &mut f.kind {
            e.distance = "6".into();
        }
    })
    .unwrap();
    let report = doc.regenerate();
    assert!(report.evaluated.contains(&cut));
    assert!(report.reused.contains(&hs));
}

#[test]
fn rollback_and_suppression() {
    let mut doc = Document::new("test");
    let sk = doc.add_sketch_with(PlaneRef::XY, rect_sketch(20.0, 10.0));
    let ex = doc.add_extrude(sk, vec![], "5", Direction::Normal, Operation::NewBody);
    let bx = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::new(100.0, 0.0, 0.0),
        size: ["10".into(), "10".into(), "10".into()],
    });
    doc.regenerate();
    assert_eq!(doc.bodies().len(), 2);

    doc.set_rollback(Some(2)).unwrap();
    doc.regenerate();
    assert_eq!(doc.bodies().len(), 1);
    assert_eq!(doc.status(bx), FeatureStatus::RolledBack);
    // A feature added while rolled back goes at the marker.
    let plane = doc.add_plane(PlaneFeature::Offset {
        to: None,
        base: PlaneRef::XY,
        distance: "7".into(),
    });
    assert_eq!(doc.def().index_of(plane), Some(2));
    assert_eq!(doc.rollback(), Some(3));
    doc.set_rollback(None).unwrap();
    doc.regenerate();
    assert_eq!(doc.bodies().len(), 2);
    let f = doc.plane_of(plane).unwrap();
    assert!((f.origin.z - 7.0).abs() < 1e-12);

    doc.set_suppressed(ex, true).unwrap();
    doc.regenerate();
    assert_eq!(doc.bodies().len(), 1);
    assert_eq!(doc.status(ex), FeatureStatus::Suppressed);
    // Suppressing the sketch makes the extrude fail.
    doc.set_suppressed(ex, false).unwrap();
    doc.set_suppressed(sk, true).unwrap();
    let report = doc.regenerate();
    assert_eq!(doc.status(ex), FeatureStatus::Error);
    assert_eq!(report.failed.len(), 1);
    doc.delete_feature(sk).unwrap();
    doc.regenerate();
    assert_eq!(doc.status(ex), FeatureStatus::Error);
}

#[test]
fn dimension_expressions_drive_sketch() {
    let mut doc = Document::new("test");
    doc.set_parameter("w", "30 mm").unwrap();
    doc.set_parameter("h", "w / 3").unwrap();
    let mut s = Sketch::new();
    let lines = s.add_rectangle(Vec2::ZERO, Vec2::new(1.0, 1.0));
    let p0 = s.endpoints(lines[0]).unwrap().0;
    s.add_constraint(ConstraintKind::Fix(p0));
    let cw = s.add_constraint(ConstraintKind::Length(lines[0], 1.0));
    let ch = s.add_constraint(ConstraintKind::Length(lines[1], 1.0));
    let sk = doc.add_sketch_with(PlaneRef::XY, s);
    doc.set_dimension_expression(sk, cw, "w").unwrap();
    doc.set_dimension_expression(sk, ch, "h").unwrap();
    doc.add_extrude(sk, vec![], "2", Direction::Normal, Operation::NewBody);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    let solved = doc.solved_sketch(sk).unwrap();
    assert_eq!(solved.solve.dof, 0);
    assert!((total_volume(&doc) - 30.0 * 10.0 * 2.0).abs() < 1e-6);

    // Renaming rewrites the feature expressions.
    doc.rename_parameter("w", "width").unwrap();
    assert_eq!(doc.sketch(sk).unwrap().dimension_expressions[0].1, "width");
    doc.set_parameter("width", "60 mm").unwrap();
    doc.regenerate();
    assert!((total_volume(&doc) - 60.0 * 20.0 * 2.0).abs() < 1e-6);

    // A bad expression is rejected without changing the document.
    assert!(doc.set_parameter("width", "1 +").is_err());
    assert!(doc.set_parameter("1bad", "1").is_err());
}

#[test]
fn sketch_on_face_with_persistent_name_and_hint() {
    let mut doc = Document::new("test");
    let sk = doc.add_sketch_with(PlaneRef::XY, rect_sketch(20.0, 20.0));
    let ex = doc.add_extrude(sk, vec![], "10", Direction::Normal, Operation::NewBody);
    doc.regenerate();
    let body_id = BodyId::new(ex, 0);
    let body = doc.body(body_id).unwrap().clone();
    let top = body
        .faces
        .iter()
        .find(|(_, f)| match &f.surface {
            Surface::Plane(p) => {
                let n = if f.same_sense { p.frame.z } else { -p.frame.z };
                n.z > 0.99
            }
            _ => false,
        })
        .map(|(_, f)| f.name)
        .unwrap();
    let mut boss = Sketch::new();
    boss.add_circle(Vec2::new(10.0, 10.0), 3.0);
    let bs = doc.add_sketch_with(
        PlaneRef::Face {
            body: BodyRef(body_id),
            name: top,
            hint: Some((Point3::new(10.0, 10.0, 10.0), Vec3::Z)),
        },
        boss,
    );
    let join = doc.add_extrude(bs, vec![], "5", Direction::Normal, Operation::Join);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(doc.status(bs), FeatureStatus::Ok);
    let frame = doc.plane_of(bs).unwrap();
    assert!((frame.origin.z - 10.0).abs() < 1e-9);
    assert!(frame.z.z > 0.99);
    assert_eq!(doc.bodies().len(), 1);
    let expected = 4000.0 + std::f64::consts::PI * 9.0 * 5.0;
    let v = total_volume(&doc);
    assert!(
        (v - expected).abs() < expected * 0.01,
        "volume {v} vs {expected}"
    );
    assert_eq!(doc.result(join).unwrap().modified[0].0, body_id);

    // Break the name: the hint re-resolves the face with a warning.
    doc.edit_feature(bs, |f| {
        if let FeatureKind::Sketch(s) = &mut f.kind
            && let PlaneRef::Face { name, .. } = &mut s.plane
        {
            *name = cad_brep::TopoName::new(999, 1);
        }
    })
    .unwrap();
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(doc.status(bs), FeatureStatus::Warning);
    let v = total_volume(&doc);
    assert!(
        (v - expected).abs() < expected * 0.01,
        "volume {v} vs {expected}"
    );
}

#[test]
fn patterns_booleans_and_transforms() {
    let mut doc = Document::new("test");
    doc.set_parameter("n", "3").unwrap();
    let bx = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["10".into(), "10".into(), "10".into()],
    });
    let b0 = BodyId::new(bx, 0);
    let pat = doc.add_transform(TransformFeature::PatternLinear {
        bodies: vec![BodyRef(b0)],
        direction: Vec3::X,
        spacing: "20".into(),
        count: "n".into(),
        join: false,
    });
    doc.regenerate();
    assert_eq!(doc.bodies().len(), 3);
    doc.set_parameter("n", "4").unwrap();
    doc.regenerate();
    assert_eq!(doc.bodies().len(), 4);
    // Move the second instance so it overlaps the first and join them.
    let inst = BodyId::new(pat, 0);
    doc.add_transform(TransformFeature::Move {
        bodies: vec![BodyRef(inst)],
        translation: Vec3::new(-15.0, 0.0, 0.0),
        axis_origin: Point3::ZERO,
        axis: Vec3::Z,
        angle: "0".into(),
        copy: false,
    });
    let bo = doc.add_boolean(BodyRef(b0), vec![BodyRef(inst)], Operation::Join, false);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(doc.bodies().len(), 3);
    let joined = doc.body(b0).unwrap();
    assert!((volume(joined) - 1500.0).abs() < 1e-6);
    assert!(doc.result(bo).unwrap().consumed.contains(&inst));
    assert!(doc.body(inst).is_none());

    // Mirror with join through the YZ plane doubles the joined body.
    let mi = doc.add_transform(TransformFeature::Mirror {
        bodies: vec![BodyRef(b0)],
        plane: PlaneRef::YZ,
        join: true,
    });
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    assert!((volume(doc.body(b0).unwrap()) - 3000.0).abs() < 1e-6);
    doc.set_suppressed(mi, true).unwrap();
    doc.regenerate();
    assert!((volume(doc.body(b0).unwrap()) - 1500.0).abs() < 1e-6);
}

#[test]
fn revolve_and_offset_plane() {
    let mut doc = Document::new("test");
    let plane = doc.add_plane(PlaneFeature::Offset {
        to: None,
        base: PlaneRef::ZX,
        distance: "5".into(),
    });
    let mut s = Sketch::new();
    s.add_rectangle(Vec2::new(10.0, 0.0), Vec2::new(14.0, 3.0));
    let sk = doc.add_sketch_with(PlaneRef::Plane(plane), s);
    let rv = doc.add_revolve(sk, vec![], Vec2::ZERO, Vec2::Y, "360", Operation::NewBody);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    let body = doc.body(BodyId::new(rv, 0)).unwrap();
    // Ring: pi (14² − 10²) · 3
    let expected = std::f64::consts::PI * (196.0 - 100.0) * 3.0;
    let v = volume(body);
    assert!(
        (v - expected).abs() < expected * 0.01,
        "volume {v} vs {expected}"
    );
    // The ZX sketch frame maps sketch y to world X (the revolve axis) and
    // the plane is offset along world Y, so the ring is centred at y = 5.
    let bb = body.bbox();
    assert!(
        (bb.min.x).abs() < 0.05 && (bb.max.x - 3.0).abs() < 0.05,
        "{bb:?}"
    );
    let c = mass_props(&tessellate(body, &TessTol::default())).centroid;
    assert!((c.y - 5.0).abs() < 1e-3 && c.z.abs() < 1e-3, "{c:?}");
}

#[test]
fn profile_selection_and_multiple_bodies() {
    let mut doc = Document::new("test");
    let mut s = Sketch::new();
    s.add_rectangle(Vec2::ZERO, Vec2::new(10.0, 10.0));
    s.add_rectangle(Vec2::new(20.0, 0.0), Vec2::new(30.0, 10.0));
    let sk = doc.add_sketch_with(PlaneRef::XY, s);
    let ex = doc.add_extrude(sk, vec![], "1", Direction::Symmetric, Operation::NewBody);
    doc.regenerate();
    assert_eq!(doc.bodies().len(), 2);
    assert!(doc.body(BodyId::new(ex, 1)).is_some());
    let bb = doc.body(BodyId::new(ex, 0)).unwrap().bbox();
    assert!((bb.min.z + 0.5).abs() < 1e-9 && (bb.max.z - 0.5).abs() < 1e-9);
    doc.edit_feature(ex, |f| {
        if let FeatureKind::Extrude(e) = &mut f.kind {
            e.profiles = vec![ProfileSelector {
                point: Vec2::new(25.0, 5.0),
            }];
        }
    })
    .unwrap();
    doc.regenerate();
    assert_eq!(doc.bodies().len(), 1);
    let bb = doc.body(BodyId::new(ex, 0)).unwrap().bbox();
    assert!((bb.min.x - 20.0).abs() < 1e-9);
    // A selector outside every profile fails.
    doc.edit_feature(ex, |f| {
        if let FeatureKind::Extrude(e) = &mut f.kind {
            e.profiles = vec![ProfileSelector {
                point: Vec2::new(15.0, 5.0),
            }];
        }
    })
    .unwrap();
    let report = doc.regenerate();
    assert_eq!(report.failed.len(), 1);
    assert!(doc.bodies().is_empty());
}

#[test]
fn ron_round_trip() {
    let mut doc = Document::new("roundtrip");
    doc.set_parameter("d", "12 mm").unwrap();
    let sk = doc.add_sketch_with(PlaneRef::XY, rect_sketch(20.0, 10.0));
    doc.add_extrude(sk, vec![], "d", Direction::Normal, Operation::NewBody);
    doc.regenerate();
    let text = doc.to_ron().unwrap();
    let mut back = Document::from_ron(&text).unwrap();
    assert_eq!(back.def(), doc.def());
    back.regenerate();
    assert!((total_volume(&back) - 2400.0).abs() < 1e-6);
}

#[test]
fn import_feature_creates_bodies_that_can_be_cut() {
    let mut doc = Document::new("test");
    let b =
        cad_brep::primitives::box_body(Point3::ZERO, Point3::new(10.0, 10.0, 10.0), 1, doc.tol())
            .unwrap();
    let im = doc.add_import("part.step", vec![b], vec![]);
    let mut hole = Sketch::new();
    hole.add_circle(Vec2::new(5.0, 5.0), 1.0);
    let hs = doc.add_sketch_with(PlaneRef::XY, hole);
    doc.add_extrude(hs, vec![], "10", Direction::Normal, Operation::Cut);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(doc.feature(im).unwrap().name, "part.step");
    assert_eq!(doc.bodies().len(), 1);
    let v = total_volume(&doc);
    let expected = 1000.0 - std::f64::consts::PI * 10.0;
    assert!(
        (v - expected).abs() < expected * 0.01,
        "volume {v} vs {expected}"
    );
}

#[test]
fn imports_live_in_blobs_and_old_inline_imports_move_there() {
    let mut doc = Document::new("blobs");
    let b =
        cad_brep::primitives::box_body(Point3::ZERO, Point3::new(10.0, 10.0, 10.0), 1, doc.tol())
            .unwrap();
    let mesh = cad_mesh::Mesh::new(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        vec![[0, 1, 2]],
    );
    let im = doc.add_import("part.step", vec![b.clone()], vec![("tri".into(), mesh)]);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(doc.bodies().len(), 2);
    assert!(doc.body(BodyId::new(im, 1)).unwrap().is_mesh());
    assert_eq!(doc.def().blobs.len(), 2);
    // A later feature reuses the import (its signature is the blob names).
    doc.add_sketch(PlaneRef::XY);
    let report = doc.regenerate();
    assert!(report.reused.contains(&im), "{report:?}");
    // An undone import leaves its blobs until they are dropped.
    let mut def = doc.def().clone();
    def.features.retain(|f| f.id != im);
    def.drop_unused_blobs();
    assert!(def.blobs.is_empty());
    // A document written before blobs: the bodies inline.
    let mut old = Document::new("old").def().clone();
    old.features.push(crate::Feature {
        id: FeatureId(1),
        name: "part.step".into(),
        kind: FeatureKind::Import(crate::ImportFeature {
            source: "part.step".into(),
            bodies: vec![b],
            brep: None,
            meshes: vec![],
            snapshot_ids: None,
        }),
        suppressed: false,
    });
    old.next_feature = 2;
    let mut doc = Document::from_def(old);
    let FeatureKind::Import(im) = &doc.feature(FeatureId(1)).unwrap().kind else {
        panic!("not an import");
    };
    assert!(im.bodies.is_empty() && im.brep.is_some());
    doc.regenerate();
    assert!((total_volume(&doc) - 1000.0).abs() < 1e-6);
}

#[test]
fn collapse_undo_survives_the_history_cap() {
    let mut doc = Document::new("undo");
    doc.undo_limit = 4;
    // Fill the history past the cap so the oldest snapshots are evicted.
    for _ in 0..6 {
        doc.add_sketch(PlaneRef::XY);
    }
    assert_eq!(doc.undo_depth(), 6, "depth counts evicted snapshots");
    let before = doc.features().len();
    // A compound operation of three edits collapsed into one undo step.
    let depth = doc.undo_depth();
    for _ in 0..3 {
        doc.add_sketch(PlaneRef::YZ);
    }
    doc.collapse_undo(depth);
    assert_eq!(doc.undo_depth(), depth + 1);
    assert!(doc.undo());
    assert_eq!(
        doc.features().len(),
        before,
        "one undo removes the whole group"
    );
    assert!(doc.redo());
    assert_eq!(doc.features().len(), before + 3);
    // Rolling back to a recorded depth also works across the cap.
    let depth = doc.undo_depth();
    doc.add_sketch(PlaneRef::ZX);
    doc.add_sketch(PlaneRef::ZX);
    while doc.undo_depth() > depth && doc.undo() {}
    assert_eq!(doc.features().len(), before + 3);
    // A group longer than the cap keeps the oldest surviving snapshot.
    let depth = doc.undo_depth();
    for _ in 0..6 {
        doc.add_sketch(PlaneRef::XY);
    }
    doc.collapse_undo(depth);
    assert_eq!(doc.undo_depth() - doc.undo_evicted_for_test(), 1);
}

#[test]
fn every_sketch_has_a_pinned_origin_point() {
    let mut doc = Document::new("origin");
    let a = doc.add_sketch(PlaneRef::XY);
    let b = doc.add_sketch_with(PlaneRef::YZ, rect_sketch(4.0, 2.0));
    for id in [a, b] {
        let sk = &doc.sketch(id).unwrap().sketch;
        assert!(sk.entities.contains_key(&Sketch::ORIGIN));
        assert!(sk.is_reference(Sketch::ORIGIN));
    }
    doc.regenerate();
    let solved = doc.solved_sketch(b).unwrap();
    assert!(solved.solve.is_constrained(Sketch::ORIGIN));
    assert_eq!(
        solved.profiles.len(),
        1,
        "the origin point does not disturb profiles"
    );
    // Loading an old definition adds the origin too.
    let mut def = doc.def().clone();
    for f in &mut def.features {
        if let FeatureKind::Sketch(s) = &mut f.kind {
            s.sketch.remove_entity(Sketch::ORIGIN);
            s.sketch.entities.shift_remove(&Sketch::ORIGIN);
            s.sketch.meta.shift_remove(&Sketch::ORIGIN);
        }
    }
    let loaded = Document::from_def(def);
    assert!(
        loaded
            .sketch(a)
            .unwrap()
            .sketch
            .entities
            .contains_key(&Sketch::ORIGIN)
    );
}

#[test]
fn intersect_projections_follow_the_body_incrementally() {
    let mut doc = Document::new("test");
    doc.set_parameter("w", "20 mm").unwrap();
    doc.set_parameter("h", "10 mm").unwrap();
    doc.set_parameter("other", "4 mm").unwrap();
    let bx = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["w".into(), "10".into(), "h".into()],
    });
    let body = BodyId::new(bx, 0);
    let plane = doc.add_plane(PlaneFeature::Offset {
        to: None,
        base: PlaneRef::XY,
        distance: "5".into(),
    });
    let sk = doc.add_sketch(PlaneRef::Plane(plane));
    // An independent branch.
    let far = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::new(100.0, 0.0, 0.0),
        size: ["other".into(), "1".into(), "1".into()],
    });
    doc.regenerate();
    // What sketch.intersect records: one reference curve per section curve.
    let frame = doc.plane_of(sk).unwrap();
    let b = doc.body(body).unwrap().clone();
    let curves = cad_brep::section(&b, &frame.plane(), &doc.tol());
    assert_eq!(curves.len(), 4);
    doc.edit_sketch_feature(sk, |sf| {
        for c in &curves {
            let shape = project::project_curve(&c.curve, c.interval, c.closed, &frame, &b.tol);
            let (entity, points) = project::create_reference(&mut sf.sketch, &shape);
            sf.projections.push(Projection {
                source: ProjectionSource::Intersect {
                    body: BodyRef(body),
                    face: Some(b.faces[c.face].name),
                    hint: Some(c.mid()),
                },
                entity,
                points,
            });
        }
    })
    .unwrap();
    let ex = doc.add_extrude(sk, vec![], "2", Direction::Normal, Operation::NewBody);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(doc.status(sk), FeatureStatus::Ok);
    let slab = |doc: &Document| volume(doc.body(BodyId::new(ex, 0)).unwrap());
    assert!((slab(&doc) - 20.0 * 10.0 * 2.0).abs() < 1e-6);

    // An unrelated change leaves the sketch and the slab alone.
    doc.set_parameter("other", "5 mm").unwrap();
    let report = doc.regenerate();
    assert_eq!(report.evaluated, vec![far]);

    // Widening the box re-sections it: the slab follows.
    doc.set_parameter("w", "30 mm").unwrap();
    let report = doc.regenerate();
    let mut ev = report.evaluated.clone();
    ev.sort();
    assert_eq!(ev, vec![bx, sk, ex]);
    assert_eq!(doc.status(sk), FeatureStatus::Ok);
    assert!((slab(&doc) - 30.0 * 10.0 * 2.0).abs() < 1e-6);

    // Lowering the box below the plane loses the curves: the sketch keeps
    // its geometry and warns.
    doc.set_parameter("h", "4 mm").unwrap();
    doc.regenerate();
    assert_eq!(doc.status(sk), FeatureStatus::Warning);
    let r = doc.result(sk).unwrap();
    assert_eq!(r.messages.len(), 4, "{:?}", r.messages);
    assert!(
        r.messages.iter().all(|m| m.contains("lost")),
        "{:?}",
        r.messages
    );
    doc.set_parameter("h", "10 mm").unwrap();
    doc.regenerate();
    assert_eq!(doc.status(sk), FeatureStatus::Ok);
    assert!((slab(&doc) - 30.0 * 10.0 * 2.0).abs() < 1e-6);
}

#[test]
fn intersect_projections_on_one_face_keep_to_different_curves() {
    let mut doc = Document::new("test");
    let cyl = doc.add_primitive(PrimitiveFeature::Cylinder {
        base: Point3::ZERO,
        axis: Vec3::Z,
        radius: "3".into(),
        height: "10".into(),
    });
    let body = BodyId::new(cyl, 0);
    let shift = doc.add_transform(TransformFeature::Move {
        bodies: vec![BodyRef(body)],
        translation: Vec3::ZERO,
        axis_origin: Point3::ZERO,
        axis: Vec3::Z,
        angle: "0".into(),
        copy: false,
    });
    // A plane parallel to the axis: two lines on the side face and a chord
    // on each cap.
    let plane = doc.add_plane(PlaneFeature::Offset {
        to: None,
        base: PlaneRef::YZ,
        distance: "1".into(),
    });
    let sk = doc.add_sketch(PlaneRef::Plane(plane));
    doc.regenerate();
    let frame = doc.plane_of(sk).unwrap();
    let b = doc.body(body).unwrap().clone();
    let curves = cad_brep::section(&b, &frame.plane(), &doc.tol());
    assert_eq!(curves.len(), 4);
    let record = |doc: &mut Document| -> Vec<cad_sketch::EntityId> {
        doc.edit_sketch_feature(sk, |sf| {
            let mut out = Vec::new();
            for c in &curves {
                let shape = project::project_curve(&c.curve, c.interval, c.closed, &frame, &b.tol);
                let (entity, points) = project::create_reference(&mut sf.sketch, &shape);
                sf.projections.push(Projection {
                    source: ProjectionSource::Intersect {
                        body: BodyRef(body),
                        face: Some(b.faces[c.face].name),
                        hint: Some(c.mid()),
                    },
                    entity,
                    points,
                });
                out.push(entity);
            }
            out
        })
        .unwrap()
    };
    let first = record(&mut doc);
    doc.regenerate();
    assert_eq!(doc.status(sk), FeatureStatus::Ok, "{:?}", doc.result(sk));
    let width = 2.0 * 8f64.sqrt();
    let profile = |doc: &Document| {
        let solved = doc.solved_sketch(sk).unwrap();
        assert_eq!(solved.profiles.len(), 1);
        let p = &solved.profiles[0];
        (p.area, frame.uv_to_world(p.interior_point))
    };
    let (area, _) = profile(&doc);
    assert!((area - width * 10.0).abs() < 1e-6, "{area}");
    // Move the cylinder across by more than the lines are apart: both
    // lines' hints are now nearest the same line, yet each projection
    // keeps a line of its own.
    let move_by = |doc: &mut Document, y: f64| {
        doc.edit_feature(shift, |f| {
            if let FeatureKind::Transform(TransformFeature::Move { translation, .. }) = &mut f.kind
            {
                *translation = Vec3::new(0.0, y, 0.0);
            }
        })
        .unwrap();
        doc.regenerate();
    };
    move_by(&mut doc, 4.0);
    assert_eq!(doc.status(sk), FeatureStatus::Ok, "{:?}", doc.result(sk));
    let (area, inside) = profile(&doc);
    assert!((area - width * 10.0).abs() < 1e-6, "{area}");
    assert!((inside.y - 4.0).abs() < width / 2.0, "{inside:?}");
    // Intersecting the same body again links the copies as well: nothing
    // is lost and each copy lies on its original.
    move_by(&mut doc, 0.0);
    let second = record(&mut doc);
    move_by(&mut doc, 4.0);
    assert_eq!(doc.status(sk), FeatureStatus::Ok, "{:?}", doc.result(sk));
    let solved = doc.solved_sketch(sk).unwrap();
    for (a, b) in first.iter().zip(&second) {
        let ga = solved.sketch.curve(*a).unwrap();
        let gb = solved.sketch.curve(*b).unwrap();
        for s in [0.0, 0.5, 1.0] {
            let pa = ga.curve.eval(ga.interval.lerp(s));
            let pb = gb.curve.eval(gb.interval.lerp(s));
            assert!(pa.distance(pb) < 1e-9, "{a:?} vs {b:?}");
        }
    }
}

// ---------------------------------------------------------------------
// Model parameters: named dimensions
// ---------------------------------------------------------------------

/// A `w` × `h` rectangle with its first corner fixed at the origin and its
/// width and height dimensioned: `(sketch, width, height, lines)`.
fn dimensioned_rect(
    w: f64,
    h: f64,
) -> (
    Sketch,
    cad_sketch::ConstraintId,
    cad_sketch::ConstraintId,
    [cad_sketch::EntityId; 4],
) {
    let mut s = Sketch::new();
    let lines = s.add_rectangle(Vec2::ZERO, Vec2::new(w * 0.9, h * 0.9));
    let p0 = s.endpoints(lines[0]).unwrap().0;
    s.add_constraint(ConstraintKind::Fix(p0));
    let cw = s.add_constraint(ConstraintKind::Length(lines[0], w));
    let ch = s.add_constraint(ConstraintKind::Length(lines[1], h));
    (s, cw, ch, lines)
}

/// Sets the value of a dimension in the definition.
fn set_dim(doc: &mut Document, sketch: FeatureId, c: cad_sketch::ConstraintId, v: f64) {
    doc.edit_sketch(sketch, |s| s.constraints[&c].kind.set_value(v))
        .unwrap();
}

fn names(doc: &Document) -> Vec<String> {
    doc.model_parameters().into_iter().map(|m| m.name).collect()
}

#[test]
fn dimensions_are_model_parameters_named_in_creation_order() {
    let mut doc = Document::new("names");
    let (s, cw, ch, _) = dimensioned_rect(20.0, 10.0);
    let sk = doc.add_sketch_with(PlaneRef::XY, s);
    assert!(doc.model_parameters().is_empty(), "named at regeneration");
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    let params = doc.model_parameters();
    assert_eq!(names(&doc), vec!["d1", "d2"]);
    assert_eq!((params[0].sketch, params[0].constraint), (sk, cw));
    assert_eq!(params[1].constraint, ch);
    assert_eq!(params[0].stored, Value::mm(20.0));
    assert_eq!(params[0].kind, "Length");
    assert!(!params[0].driven && params[0].expression.is_none());
    assert_eq!(doc.find_dimension("d2"), Some((sk, ch)));
    assert_eq!(doc.dimension_name(sk, cw), Some("d1"));
    assert_eq!(doc.parameter_value("d2"), Some(Value::mm(10.0)));
    // Naming does not disturb the cache.
    let report = doc.regenerate();
    assert!(report.evaluated.is_empty(), "{report:?}");

    // Names are never handed out twice: deleting d2 and adding two more
    // dimensions gives d3 and d4; a user parameter called d5 is skipped.
    doc.edit_sketch(sk, |s| s.remove_constraint(ch)).unwrap();
    doc.set_parameter("d5", "1").unwrap();
    doc.edit_sketch(sk, |s| {
        let lines: Vec<_> = s.curves().collect();
        s.add_constraint(ConstraintKind::Length(lines[1], 10.0));
        s.add_constraint(ConstraintKind::Length(lines[2], 20.0));
        s.add_constraint(ConstraintKind::Length(lines[3], 10.0));
    })
    .unwrap();
    doc.regenerate();
    assert_eq!(names(&doc), vec!["d1", "d3", "d4", "d6"]);
    assert_eq!(doc.def().dimension_counter, 6);
    // A sketch dimension name cannot become a user parameter.
    assert!(matches!(
        doc.set_parameter("d3", "2"),
        Err(DocError::NameInUse(_))
    ));
    assert!(matches!(
        doc.set_parameter("mm", "2"),
        Err(DocError::BadParameterName(_))
    ));
    // Names, counter and driven flags survive a save.
    let top = doc.model_parameters()[2].constraint;
    doc.edit_sketch(sk, |s| s.set_driven(top, true)).unwrap();
    doc.regenerate();
    let back = Document::from_ron(&doc.to_ron().unwrap()).unwrap();
    assert_eq!(back.def(), doc.def());
    assert!(back.sketch(sk).unwrap().sketch.constraints[&top].driven);
}

#[test]
fn dimension_labels_are_display_only_and_go_with_their_dimension() {
    let mut doc = Document::new("labels");
    let (s, cw, ch, _) = dimensioned_rect(20.0, 10.0);
    let sk = doc.add_sketch_with(PlaneRef::XY, s);
    let ex = doc.add_extrude(sk, vec![], "5", Direction::Normal, Operation::NewBody);
    doc.regenerate();
    assert_eq!(doc.sketch(sk).unwrap().dimension_label(cw), None);
    let depth = doc.undo_depth();
    doc.set_dimension_label(sk, cw, Some(Vec2::new(0.0, -8.0)))
        .unwrap();
    assert_eq!(doc.undo_depth(), depth + 1, "one undo step");
    // Moving a label does not solve the sketch or rebuild the extrude again.
    let report = doc.regenerate();
    assert!(report.evaluated.is_empty(), "{report:?}");
    assert_eq!(
        doc.sketch(sk).unwrap().dimension_label(cw),
        Some(Vec2::new(0.0, -8.0))
    );
    // Replacing and resetting.
    doc.set_dimension_label(sk, cw, Some(Vec2::new(1.0, -9.0)))
        .unwrap();
    doc.set_dimension_label(sk, ch, Some(Vec2::new(6.0, 0.0)))
        .unwrap();
    assert_eq!(doc.sketch(sk).unwrap().dimension_labels.len(), 2);
    doc.set_dimension_label(sk, ch, None).unwrap();
    assert_eq!(doc.sketch(sk).unwrap().dimension_label(ch), None);
    // Only dimensions have labels, and offsets must be sane.
    let fix = *doc
        .sketch(sk)
        .unwrap()
        .sketch
        .constraints
        .iter()
        .find(|(_, c)| matches!(c.kind, ConstraintKind::Fix(_)))
        .unwrap()
        .0;
    assert!(matches!(
        doc.set_dimension_label(sk, fix, Some(Vec2::ZERO)),
        Err(DocError::BadDimension(_))
    ));
    assert!(
        doc.set_dimension_label(sk, cw, Some(Vec2::new(f64::NAN, 0.0)))
            .is_err()
    );
    assert!(
        doc.set_dimension_label(sk, cw, Some(Vec2::new(1e12, 0.0)))
            .is_err()
    );
    assert!(
        doc.set_dimension_label(ex, cw, None).is_err(),
        "not a sketch"
    );
    // Undo brings the old place back; the label survives a save.
    doc.undo();
    doc.regenerate();
    assert_eq!(
        doc.sketch(sk).unwrap().dimension_label(ch),
        Some(Vec2::new(6.0, 0.0))
    );
    let back = Document::from_ron(&doc.to_ron().unwrap()).unwrap();
    assert_eq!(back.def(), doc.def());
    // A deleted dimension takes its label along.
    doc.edit_sketch(sk, |s| s.remove_constraint(cw)).unwrap();
    doc.regenerate();
    assert_eq!(doc.sketch(sk).unwrap().dimension_label(cw), None);
    assert_eq!(doc.sketch(sk).unwrap().dimension_labels.len(), 1);
}

#[test]
fn a_feature_value_follows_a_named_dimension() {
    let mut doc = Document::new("follow");
    let (s, cw, ch, _) = dimensioned_rect(20.0, 10.0);
    let sk = doc.add_sketch_with(PlaneRef::XY, s);
    let ex = doc.add_extrude(sk, vec![], "d1 / 4", Direction::Normal, Operation::NewBody);
    // A second sketch sizes its circle from the first sketch's height.
    let mut c = Sketch::new();
    let circle = c.add_circle(Vec2::new(100.0, 0.0), 1.0);
    let center = c.center_of(circle).unwrap();
    c.add_constraint(ConstraintKind::Fix(center));
    let cr = c.add_constraint(ConstraintKind::Radius(circle, 1.0));
    let s2 = doc.add_sketch_with(PlaneRef::XY, c);
    doc.set_dimension_expression(s2, cr, "d2 / 2").unwrap();
    let e2 = doc.add_extrude(s2, vec![], "1", Direction::Normal, Operation::NewBody);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    // The second sketch depends on the first: three levels instead of two.
    assert_eq!(report.levels, 3, "{report:?}");
    let box_volume = |doc: &Document| volume(doc.body(BodyId::new(ex, 0)).unwrap());
    let disc_volume = |doc: &Document| volume(doc.body(BodyId::new(e2, 0)).unwrap());
    assert!((box_volume(&doc) - 20.0 * 10.0 * 5.0).abs() < 1e-6);
    let disc = std::f64::consts::PI * 25.0;
    assert!((disc_volume(&doc) - disc).abs() < disc * 0.01);
    assert_eq!(doc.dimension_name(s2, cr), Some("d3"));
    assert_eq!(doc.parameter_value("d3"), Some(Value::mm(5.0)));

    // Changing the width re-evaluates the sketch and the extrude that
    // references it; the second sketch depends on the first, so it follows.
    set_dim(&mut doc, sk, cw, 40.0);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    assert!(report.evaluated.contains(&sk) && report.evaluated.contains(&ex));
    assert!((box_volume(&doc) - 40.0 * 10.0 * 10.0).abs() < 1e-6);
    // Changing the height resizes the circle.
    set_dim(&mut doc, sk, ch, 6.0);
    let report = doc.regenerate();
    assert!(report.evaluated.contains(&s2), "{report:?}");
    let disc = std::f64::consts::PI * 9.0;
    assert!((disc_volume(&doc) - disc).abs() < disc * 0.01);
    // The evaluated expression is stored back in the definition, and
    // storing it does not invalidate the cache.
    let stored = doc.sketch(s2).unwrap().sketch.constraints[&cr].kind.value();
    assert_eq!(stored, Some(3.0));
    let report = doc.regenerate();
    assert!(report.evaluated.is_empty(), "{report:?}");
    // A unit mismatch is an error of the dimension and of its sketch.
    doc.set_dimension_expression(s2, cr, "30 deg").unwrap();
    let report = doc.regenerate();
    assert!(report.failed.iter().any(|(f, _)| *f == s2), "{report:?}");
    assert!(report.parameter_errors.iter().any(|(n, _)| n == "d3"));
}

#[test]
fn references_to_driven_dimensions_see_the_current_measurement() {
    let mut doc = Document::new("driven");
    let (mut s, cw, _, lines) = dimensioned_rect(20.0, 10.0);
    let p0 = s.endpoints(lines[0]).unwrap().0;
    let p2 = s.endpoints(lines[1]).unwrap().1;
    let diagonal = s
        .add_driven_dimension(ConstraintKind::Distance(p0, p2, 0.0))
        .unwrap();
    let sk = doc.add_sketch_with(PlaneRef::XY, s);
    doc.set_parameter("half", "d3 / 2").unwrap();
    let ex = doc.add_extrude(sk, vec![], "half", Direction::Normal, Operation::NewBody);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    let solved = doc.solved_sketch(sk).unwrap();
    assert_eq!(solved.solve.dof, 0);
    assert_eq!(
        solved.solve.redundant, 0,
        "a driven dimension is no equation"
    );
    let d = 500f64.sqrt();
    let measured = solved.sketch.constraints[&diagonal].kind.value().unwrap();
    assert!((measured - d).abs() < 1e-9);
    let height = |doc: &Document| doc.parameter_value("half").unwrap().value;
    assert!((height(&doc) - d / 2.0).abs() < 1e-9);
    let v = volume(doc.body(BodyId::new(ex, 0)).unwrap());
    assert!((v - 200.0 * d / 2.0).abs() < 1e-6);

    // One regeneration after the width changes, the measurement, the user
    // parameter built on it and the extrude are all current.
    set_dim(&mut doc, sk, cw, 30.0);
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    let d = 1000f64.sqrt();
    assert!((height(&doc) - d / 2.0).abs() < 1e-9);
    let stored = doc.model_parameters()[2].clone();
    assert!(stored.driven && (stored.stored.value - d).abs() < 1e-9);
    let v = volume(doc.body(BodyId::new(ex, 0)).unwrap());
    assert!((v - 300.0 * d / 2.0).abs() < 1e-6, "{v}");
    let report = doc.regenerate();
    assert!(report.evaluated.is_empty(), "settled: {report:?}");
    // A driven dimension takes no expression.
    assert!(matches!(
        doc.set_dimension_expression(sk, diagonal, "40"),
        Err(DocError::BadDimension(_))
    ));
}

#[test]
fn renaming_a_dimension_rewrites_every_reference() {
    let mut doc = Document::new("rename");
    let (s, cw, ch, _) = dimensioned_rect(20.0, 10.0);
    let sk = doc.add_sketch_with(PlaneRef::XY, s);
    doc.regenerate();
    doc.set_dimension_expression(sk, ch, "d1 / 2").unwrap();
    doc.set_parameter("twice", "d1 * 2").unwrap();
    let ex = doc.add_extrude(sk, vec![], "d1 / 4", Direction::Normal, Operation::NewBody);
    doc.regenerate();
    let before = total_volume(&doc);
    assert!((before - 20.0 * 10.0 * 5.0).abs() < 1e-6);

    doc.rename_dimension(sk, cw, "Width").unwrap();
    assert_eq!(names(&doc), vec!["Width", "d2"]);
    assert_eq!(
        doc.sketch(sk).unwrap().dimension_expression(ch),
        Some("Width / 2")
    );
    assert_eq!(doc.parameters().items["twice"].expression, "Width * 2");
    let FeatureKind::Extrude(e) = &doc.feature(ex).unwrap().kind else {
        unreachable!()
    };
    assert_eq!(e.distance, "Width / 4");
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    assert!((total_volume(&doc) - before).abs() < 1e-6);
    assert_eq!(doc.parameter_value("twice"), Some(Value::mm(40.0)));
    // parameter.rename works on model parameters too, and undo restores.
    doc.rename_parameter("Width", "W").unwrap();
    assert_eq!(names(&doc), vec!["W", "d2"]);
    assert!(doc.undo());
    assert_eq!(names(&doc), vec!["Width", "d2"]);
    // Names must be valid and free.
    for (bad, user) in [("twice", true), ("d2", true), ("2x", false), ("deg", false)] {
        let err = doc.rename_dimension(sk, cw, bad).unwrap_err();
        assert_eq!(matches!(err, DocError::NameInUse(_)), user, "{bad}: {err}");
    }
    assert!(matches!(
        doc.rename_parameter("twice", "d2"),
        Err(DocError::NameInUse(_))
    ));
    // Renaming a user parameter still rewrites dimension expressions.
    doc.set_parameter("w", "30 mm").unwrap();
    doc.set_dimension_expression(sk, cw, "w").unwrap();
    doc.rename_parameter("w", "breadth").unwrap();
    assert_eq!(
        doc.sketch(sk).unwrap().dimension_expression(cw),
        Some("breadth")
    );
}

#[test]
fn parameters_in_use_cannot_be_deleted() {
    let mut doc = Document::new("in use");
    doc.set_parameter("w", "30 mm").unwrap();
    doc.set_parameter("h", "5 mm").unwrap();
    let (s, cw, _, _) = dimensioned_rect(20.0, 10.0);
    let sk = doc.add_sketch_with(PlaneRef::XY, s);
    doc.set_dimension_expression(sk, cw, "w").unwrap();
    doc.add_extrude(sk, vec![], "h", Direction::Normal, Operation::NewBody);
    doc.regenerate();
    let err = doc.remove_parameter("w").unwrap_err();
    assert!(matches!(err, DocError::ParameterInUse(..)), "{err}");
    assert!(err.to_string().contains("d1 in Sketch1"), "{err}");
    let err = doc.remove_parameter("h").unwrap_err();
    assert!(err.to_string().contains("Extrude1"), "{err}");
    // A model parameter goes away with its dimension, not on its own.
    assert!(matches!(
        doc.remove_parameter("d1"),
        Err(DocError::BadDimension(_))
    ));
    // Once nothing uses it, it can go.
    doc.set_dimension_expression(sk, cw, "").unwrap();
    doc.remove_parameter("w").unwrap();
    assert!(!doc.parameters().items.contains_key("w"));
    let report = doc.regenerate();
    assert!(report.failed.is_empty(), "{report:?}");
    // Deleting a dimension drops its name and its expression.
    doc.set_dimension_expression(sk, cw, "h * 4").unwrap();
    doc.edit_sketch(sk, |s| s.remove_constraint(cw)).unwrap();
    doc.regenerate();
    assert_eq!(names(&doc), vec!["d2"]);
    assert!(doc.sketch(sk).unwrap().dimension_expressions.is_empty());
}

#[test]
fn rollback_to_discards_edits_without_feeding_the_redo_stack() {
    let mut doc = Document::new("rollback");
    doc.add_sketch(PlaneRef::XY);
    let depth = doc.undo_depth();
    let before = doc.features().len();
    doc.add_sketch(PlaneRef::YZ);
    doc.add_sketch(PlaneRef::ZX);
    doc.rollback_to(depth);
    assert_eq!(doc.features().len(), before);
    assert_eq!(doc.undo_depth(), depth);
    assert!(
        !doc.can_redo(),
        "abandoned edits must not come back with redo"
    );
    assert!(doc.undo(), "earlier edits still undo");
    assert_eq!(doc.features().len(), before - 1);
}

#[test]
fn rollback_to_restores_the_definition_at_the_depth() {
    let mut doc = Document::new("rollback");
    doc.add_sketch(PlaneRef::XY);
    let depth = doc.undo_depth();
    let before = doc.def().clone();
    // A half-finished operation of two edits is rolled back.
    doc.add_sketch(PlaneRef::YZ);
    doc.set_parameter("w", "3 mm").unwrap();
    assert_ne!(doc.def(), &before);
    doc.rollback_to(depth);
    assert_eq!(doc.def(), &before, "the definition at the depth is back");
    assert_eq!(doc.undo_depth(), depth);
    assert!(doc.is_dirty());
    assert!(
        !doc.can_redo(),
        "a rollback is not an undo: the forgotten edits cannot be redone"
    );
    // The history before the depth is intact...
    assert!(doc.undo());
    assert!(doc.features().is_empty());
    assert!(doc.can_redo());
    // ...and with nothing recorded since a depth there is nothing to roll
    // back, so an undone edit stays redoable.
    let depth = doc.undo_depth();
    doc.rollback_to(depth);
    assert!(doc.features().is_empty());
    assert!(doc.redo());
    assert_eq!(doc.features().len(), 1);
}

#[test]
fn rollback_to_works_at_the_history_cap() {
    let mut doc = Document::new("rollback");
    doc.undo_limit = 4;
    for _ in 0..6 {
        doc.add_sketch(PlaneRef::XY);
    }
    assert!(doc.undo_evicted_for_test() > 0);
    let depth = doc.undo_depth();
    let before = doc.def().clone();
    let count = doc.features().len();
    // The operation evicts more snapshots, but the one at `depth` survives.
    for _ in 0..3 {
        doc.add_sketch(PlaneRef::YZ);
    }
    doc.rollback_to(depth);
    assert_eq!(doc.def(), &before);
    assert_eq!(doc.undo_depth(), depth);
    assert!(!doc.can_redo());
    // An operation longer than the cap loses the snapshot at `depth`: the
    // oldest surviving state comes back and the history is empty.
    let depth = doc.undo_depth();
    for _ in 0..6 {
        doc.add_sketch(PlaneRef::ZX);
    }
    doc.rollback_to(depth);
    assert_eq!(doc.features().len(), count + 2);
    assert!(!doc.can_undo());
    assert_eq!(doc.undo_depth(), doc.undo_evicted_for_test());
    assert!(!doc.can_redo());
}

/// Compute All (`forget_results`): the next regeneration evaluates every
/// feature again and reuses none, except those above the freeze bar,
/// which keep their results (the same stamps).
#[test]
fn compute_all_recomputes_every_feature_but_the_frozen_ones() {
    let mut doc = Document::new("compute all");
    let a = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::ZERO,
        size: ["10".into(), "10".into(), "10".into()],
    });
    let b = doc.add_primitive(PrimitiveFeature::Box {
        corner: Point3::new(5.0, 0.0, 0.0),
        size: ["10".into(), "10".into(), "10".into()],
    });
    let j = doc.add_boolean(
        BodyRef(BodyId::new(a, 0)),
        vec![BodyRef(BodyId::new(b, 0))],
        Operation::Join,
        false,
    );
    let m = doc.add_transform(TransformFeature::Move {
        bodies: vec![BodyRef(BodyId::new(a, 0))],
        translation: Vec3::new(0.0, 0.0, 5.0),
        axis_origin: Point3::ZERO,
        axis: Vec3::Z,
        angle: "0".into(),
        copy: false,
    });
    let all = [a, b, j, m];
    let sorted = |v: &[FeatureId]| {
        let mut v = v.to_vec();
        v.sort_by_key(|f| f.0);
        v
    };
    let r = doc.regenerate();
    assert!(r.failed.is_empty(), "{r:?}");
    assert_eq!(sorted(&r.evaluated), all.to_vec());
    let v = volume(doc.body(BodyId::new(a, 0)).unwrap());
    assert!((v - 1500.0).abs() < 1e-6, "{v}");
    // Nothing changed: an incremental regeneration reuses everything.
    let r = doc.regenerate();
    assert!(r.evaluated.is_empty(), "{r:?}");
    assert_eq!(sorted(&r.reused), all.to_vec());
    // Compute All: everything again, nothing reused, the same model.
    let stamps: Vec<u64> = all.iter().map(|f| doc.result(*f).unwrap().stamp).collect();
    doc.forget_results();
    let r = doc.regenerate();
    assert!(r.failed.is_empty(), "{r:?}");
    assert_eq!(
        sorted(&r.evaluated),
        all.to_vec(),
        "every feature evaluated"
    );
    assert!(r.reused.is_empty(), "nothing reused: {:?}", r.reused);
    for (f, s) in all.iter().zip(&stamps) {
        assert_ne!(doc.result(*f).unwrap().stamp, *s, "{f:?} recomputed");
    }
    let v = volume(doc.body(BodyId::new(a, 0)).unwrap());
    assert!((v - 1500.0).abs() < 1e-6, "{v}");
    // The freeze bar after the two boxes: they keep their results.
    doc.set_frozen(Some(2)).unwrap();
    doc.regenerate();
    let stamps: Vec<u64> = all.iter().map(|f| doc.result(*f).unwrap().stamp).collect();
    doc.forget_results();
    let r = doc.regenerate();
    assert_eq!(sorted(&r.reused), vec![a, b], "the frozen boxes are reused");
    assert_eq!(sorted(&r.evaluated), vec![j, m], "the rest is recomputed");
    assert_eq!(doc.result(a).unwrap().stamp, stamps[0]);
    assert_eq!(doc.result(b).unwrap().stamp, stamps[1]);
    assert_ne!(doc.result(j).unwrap().stamp, stamps[2]);
    assert_ne!(doc.result(m).unwrap().stamp, stamps[3]);
}
