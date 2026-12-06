//! Commits run against a headless `cad-api` session: geometry, implied
//! constraints, dimensions, undo grouping and solver health.

use super::*;
use crate::sketch_snap::{AlignRef, Axis};
use crate::sketch_tools::{
    ArcMode, CircleMode, LineMode, PolygonMode, RectangleMode, ResolveCtx, SketchTool, SlotMode,
    resolve,
};
use cad_api::{Session, execute};
use cad_doc::FeatureId;
use cad_sketch::SolveStatus;

struct TestHost {
    s: Session,
    id: FeatureId,
}

impl TestHost {
    fn new() -> Self {
        let mut s = Session::new();
        let r = execute(&mut s, "sketch.create", &json!({"plane": "XY"})).unwrap();
        let id = FeatureId(r["sketch"].as_u64().unwrap() as u32);
        Self { s, id }
    }

    fn solved(&self) -> &cad_doc::SolvedSketch {
        self.s
            .document
            .solved_sketch(self.id)
            .expect("solved sketch")
    }

    /// No geometry beyond the sketch's own reference origin point.
    fn no_user_entities(&self) -> bool {
        self.sk()
            .entities
            .keys()
            .all(|id| self.sk().is_reference(*id))
    }

    fn sk(&self) -> &Sketch {
        &self.solved().sketch
    }

    fn kinds(&self) -> Vec<ConstraintKind> {
        self.sk()
            .constraints
            .values()
            .map(|c| c.kind.clone())
            .collect()
    }

    fn dof(&self) -> usize {
        self.solved().solve.dof
    }

    fn assert_healthy(&self) {
        let r = &self.solved().solve;
        assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
        assert!(r.violated.is_empty(), "{r:?}");
    }

    fn param(&mut self, name: &str, expr: &str) {
        execute(
            &mut self.s,
            "parameter.set",
            &json!({"name": name, "expression": expr}),
        )
        .unwrap();
    }

    fn add_point(&mut self, x: f64, y: f64) -> EntityId {
        let r = execute(&mut self.s, "sketch.point", &json!({"at": [x, y]})).unwrap();
        EntityId(r["entities"][0].as_u64().unwrap() as u32)
    }

    fn add_line(&mut self, a: (f64, f64), b: (f64, f64)) -> EntityId {
        let r = execute(
            &mut self.s,
            "sketch.line",
            &json!({"start": [a.0, a.1], "end": [b.0, b.1]}),
        )
        .unwrap();
        EntityId(r["entities"][0].as_u64().unwrap() as u32)
    }

    fn profile_area(&self) -> f64 {
        self.solved().profiles.iter().map(|p| p.area).sum()
    }
}

impl SketchHost for TestHost {
    fn run(&mut self, name: &str, args: Value) -> Result<Value, ApiError> {
        execute(&mut self.s, name, &args)
    }
    fn sketch(&self) -> Option<&Sketch> {
        self.s.document.solved_sketch(self.id).map(|x| &x.sketch)
    }
    fn undo_depth(&self) -> usize {
        self.s.document.undo_depth()
    }
    fn collapse_undo(&mut self, depth: usize) {
        self.s.document.collapse_undo(depth)
    }
}

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn lock(field: FieldId, value: f64, text: &str) -> Lock {
    Lock {
        field,
        value,
        text: text.to_string(),
    }
}

fn free(p: Vec2) -> Snap {
    Snap::free(p)
}

fn point_snap(kind: SnapKind, p: EntityId, pos: Vec2) -> Snap {
    let mut s = Snap::free(pos);
    s.kind = Some(kind);
    s.point = Some(p);
    s
}

fn go(h: &mut TestHost, spec: &Spec, snaps: &[Snap], locks: &[Lock]) -> CommitResult {
    let r = commit(h, spec, snaps, locks, &CommitOpts::default());
    assert!(r.error.is_none(), "{:?}", r.error);
    r
}

fn count_lines(h: &TestHost) -> usize {
    h.sk()
        .entities
        .values()
        .filter(|e| matches!(e, Entity::Line { .. }))
        .count()
}

fn pos(h: &TestHost, p: EntityId) -> Vec2 {
    h.sk().point(p).unwrap()
}

#[test]
fn horizontal_and_vertical_lines_get_constraints_automatically() {
    let mut h = TestHost::new();
    let r = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 0.0),
            b: v(10.0, 0.0),
        },
        &[free(v(0.0, 0.0)), free(v(10.0, 0.0))],
        &[],
    );
    assert_eq!(r.entities.len(), 1);
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Horizontal(r.entities[0]))
    );
    let r2 = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 5.0),
            b: v(0.0, 15.0),
        },
        &[],
        &[],
    );
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Vertical(r2.entities[0]))
    );
    let r3 = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 5.0),
            b: v(4.0, 9.0),
        },
        &[],
        &[],
    );
    assert!(!h.kinds().iter().any(|k| matches!(
        k,
        ConstraintKind::Horizontal(l) | ConstraintKind::Vertical(l) if *l == r3.entities[0]
    )));
    h.assert_healthy();
}

#[test]
fn chained_lines_are_coincident() {
    let mut h = TestHost::new();
    let r1 = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 0.0),
            b: v(10.0, 3.0),
        },
        &[],
        &[],
    );
    let end1 = r1.end_point.expect("end point");
    let opts = CommitOpts {
        chain: Some(end1),
        ..Default::default()
    };
    let r2 = commit(
        &mut h,
        &Spec::Line {
            a: v(10.0, 3.0),
            b: v(15.0, 12.0),
        },
        &[],
        &[],
        &opts,
    );
    let start2 = h.sk().endpoints(r2.entities[0]).unwrap().0;
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Coincident(start2, end1))
    );
    // Moving the first end drags the second line's start along.
    execute(
        &mut h.s,
        "sketch.move_point",
        &json!({"point": end1.0, "to": [12.0, 4.0]}),
    )
    .unwrap();
    assert!(pos(&h, start2).distance(pos(&h, end1)) < 1e-6);
}

#[test]
fn snaps_become_constraints() {
    let mut h = TestHost::new();
    let target = h.add_point(10.0, 0.0);
    let base = h.add_line((20.0, 20.0), (40.0, 20.0));
    let snaps = [
        free(v(0.0, 0.0)),
        point_snap(SnapKind::EndPoint, target, v(10.0, 0.0)),
    ];
    let r = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 0.0),
            b: v(10.0, 0.0),
        },
        &snaps,
        &[],
    );
    let end = h.sk().endpoints(r.entities[0]).unwrap().1;
    assert!(h.kinds().contains(&ConstraintKind::Coincident(end, target)));
    // Midpoint of the existing line.
    let mid_snap = {
        let mut s = Snap::free(v(30.0, 20.0));
        s.kind = Some(SnapKind::Midpoint);
        s.curves[0] = Some(base);
        s
    };
    let r = go(
        &mut h,
        &Spec::Line {
            a: v(30.0, 20.0),
            b: v(30.0, 50.0),
        },
        &[mid_snap, free(v(30.0, 50.0))],
        &[],
    );
    let start = h.sk().endpoints(r.entities[0]).unwrap().0;
    assert!(h.kinds().contains(&ConstraintKind::Midpoint(start, base)));
    // On a curve.
    let on_snap = {
        let mut s = Snap::free(v(25.0, 20.0));
        s.kind = Some(SnapKind::OnCurve);
        s.curves[0] = Some(base);
        s
    };
    let r = go(
        &mut h,
        &Spec::Line {
            a: v(25.0, 20.0),
            b: v(25.0, 60.0),
        },
        &[on_snap, free(v(25.0, 60.0))],
        &[],
    );
    let start = h.sk().endpoints(r.entities[0]).unwrap().0;
    assert!(
        h.kinds()
            .contains(&ConstraintKind::PointOnCurve(start, base))
    );
    // Intersection: both curves.
    let other = h.add_line((35.0, 10.0), (35.0, 30.0));
    let cross = {
        let mut s = Snap::free(v(35.0, 20.0));
        s.kind = Some(SnapKind::Intersection);
        s.curves = [Some(base), Some(other)];
        s
    };
    let r = go(
        &mut h,
        &Spec::Line {
            a: v(35.0, 20.0),
            b: v(60.0, 40.0),
        },
        &[cross, free(v(60.0, 40.0))],
        &[],
    );
    let start = h.sk().endpoints(r.entities[0]).unwrap().0;
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::PointOnCurve(start, base)));
    assert!(kinds.contains(&ConstraintKind::PointOnCurve(start, other)));
    h.assert_healthy();
}

#[test]
fn alignment_snaps_become_point_alignment_constraints() {
    let mut h = TestHost::new();
    let p = h.add_point(10.0, 20.0);
    let q = h.add_point(-30.0, 5.0);
    let mut snap = Snap::free(v(-30.0, 20.0));
    snap.kind = Some(SnapKind::Alignment);
    snap.align_h = Some(AlignRef::Point(p));
    snap.align_v = Some(AlignRef::Point(q));
    let r = go(&mut h, &Spec::Point { at: v(-30.0, 20.0) }, &[snap], &[]);
    let pt = r.entities[0];
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::HorizontalPoints(pt, p)));
    assert!(kinds.contains(&ConstraintKind::VerticalPoints(pt, q)));
    h.assert_healthy();
    // The aligned point keeps its alignment when a reference moves.
    execute(
        &mut h.s,
        "sketch.move_point",
        &json!({"point": p.0, "to": [10.0, 25.0]}),
    )
    .unwrap();
    assert!((pos(&h, pt).y - pos(&h, p).y).abs() < 1e-6);
    assert!((pos(&h, pt).x - pos(&h, q).x).abs() < 1e-6);
}

#[test]
fn origin_snaps_share_one_fixed_origin_point() {
    let mut h = TestHost::new();
    let mut origin = Snap::free(Vec2::ZERO);
    origin.kind = Some(SnapKind::Origin);
    let r1 = go(
        &mut h,
        &Spec::Line {
            a: Vec2::ZERO,
            b: v(10.0, 10.0),
        },
        &[origin.clone(), free(v(10.0, 10.0))],
        &[],
    );
    let o = find_origin_point(h.sk()).expect("origin point");
    let s1 = h.sk().endpoints(r1.entities[0]).unwrap().0;
    assert!(h.kinds().contains(&ConstraintKind::Coincident(s1, o)));
    // The projected origin point is reference geometry the solver pins.
    assert_eq!(o, Sketch::ORIGIN);
    assert!(h.sk().is_reference(o));
    // A second snap reuses it (once a point exists the snap engine finds it
    // as a regular point; an Origin snap must still not create a duplicate).
    go(
        &mut h,
        &Spec::Line {
            a: Vec2::ZERO,
            b: v(-10.0, 10.0),
        },
        &[origin.clone(), free(v(-10.0, 10.0))],
        &[],
    );
    let at_origin = h.sk().points().filter(|(_, p)| p.length() < 1e-9).count();
    // Two line starts plus the fixed origin point.
    assert_eq!(at_origin, 3);
    // No Fix constraint is needed: the origin is reference geometry.
    assert_eq!(
        h.sk()
            .constraints
            .values()
            .filter(|c| matches!(c.kind, ConstraintKind::Fix(_)))
            .count(),
        0
    );
    h.assert_healthy();
    // Alignment with the origin.
    let mut snap = Snap::free(v(30.0, 0.0));
    snap.kind = Some(SnapKind::Alignment);
    snap.align_h = Some(AlignRef::Origin);
    let r = go(&mut h, &Spec::Point { at: v(30.0, 0.0) }, &[snap], &[]);
    assert!(
        h.kinds()
            .contains(&ConstraintKind::HorizontalPoints(r.entities[0], o))
    );
}

#[test]
fn length_and_angle_locks_become_dimensions() {
    let mut h = TestHost::new();
    let a = v(5.0, 5.0);
    let dir = v(30f64.to_radians().cos(), 30f64.to_radians().sin());
    let b = a + dir * 25.0;
    let locks = [
        lock(FieldId::Length, 25.0, "25"),
        lock(FieldId::Angle, 30.0, "30"),
    ];
    let r = go(&mut h, &Spec::Line { a, b }, &[], &locks);
    let line = r.entities[0];
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Length(line, 25.0)));
    let axis = find_x_axis(h.sk()).expect("x axis reference");
    assert!(h.sk().is_construction(axis));
    let angle = kinds.iter().find_map(|k| match k {
        ConstraintKind::Angle(x, l, v) if *x == axis && *l == line => Some(*v),
        _ => None,
    });
    assert!((angle.expect("angle dimension") - 30f64.to_radians()).abs() < 1e-12);
    // No automatic H/V next to an angle dimension.
    assert!(!kinds.iter().any(|k| matches!(
        k,
        ConstraintKind::Horizontal(_) | ConstraintKind::Vertical(_)
    )));
    // The solved line has the dimensioned length and angle.
    let (s, e) = h.sk().endpoints(line).unwrap();
    let d = pos(&h, e) - pos(&h, s);
    assert!((d.length() - 25.0).abs() < 1e-6, "{}", d.length());
    assert!((d.to_angle().to_degrees() - 30.0).abs() < 1e-5);
    h.assert_healthy();
    // A second angle dimension reuses the same reference line.
    let b2 = v(0.0, 40.0);
    go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 0.0),
            b: b2,
        },
        &[],
        &[lock(FieldId::Angle, 90.0, "90")],
    );
    let axes = h
        .sk()
        .entities
        .iter()
        .filter(|(id, e)| matches!(e, Entity::Line { .. }) && h.sk().is_construction(**id))
        .count();
    assert_eq!(axes, 1);
    // The reference does not take degrees of freedom: line (4) - length
    // and angle (2) + the 2 position DOF of the second line, 3 for it.
    h.assert_healthy();
    // Dimensions are real constraints: DOF of the first line is 2.
    assert!(h.dof() >= 2);
}

#[test]
fn dimension_expressions_follow_parameters() {
    let mut h = TestHost::new();
    h.param("width", "20 mm");
    let a = v(0.0, 0.0);
    let b = v(10.0, 0.0);
    let locks = [lock(FieldId::Length, 10.0, "width/2")];
    let r = go(&mut h, &Spec::Line { a, b }, &[], &locks);
    let line = r.entities[0];
    let sf = h.s.document.sketch(h.id).unwrap();
    assert_eq!(sf.dimension_expressions.len(), 1);
    assert_eq!(sf.dimension_expressions[0].1, "width/2");
    // Changing the parameter regenerates the sketch with the new length.
    h.param("width", "50 mm");
    let (s, e) = h.sk().endpoints(line).unwrap();
    assert!((pos(&h, e).distance(pos(&h, s)) - 25.0).abs() < 1e-6);
    // Angle expression with units.
    let r = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 50.0),
            b: v(0.0, 60.0),
        },
        &[],
        &[lock(FieldId::Angle, 45.0, "45 deg")],
    );
    let (s, e) = h.sk().endpoints(r.entities[0]).unwrap();
    let d = pos(&h, e) - pos(&h, s);
    assert!((d.to_angle().to_degrees() - 45.0).abs() < 1e-5, "{d:?}");
}

#[test]
fn two_point_rectangle_locks() {
    let mut h = TestHost::new();
    let corner = h.add_point(0.0, 0.0);
    let snaps = [
        point_snap(SnapKind::Point, corner, v(0.0, 0.0)),
        free(v(30.0, 20.0)),
    ];
    let locks = [
        lock(FieldId::Width, 30.0, "30"),
        lock(FieldId::Height, 20.0, "20"),
    ];
    let r = go(
        &mut h,
        &Spec::Rect {
            a: v(0.0, 0.0),
            b: v(30.0, 20.0),
        },
        &snaps,
        &locks,
    );
    assert_eq!(r.entities.len(), 4);
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Length(r.entities[0], 30.0)));
    assert!(kinds.contains(&ConstraintKind::Length(r.entities[1], 20.0)));
    let p0 = h.sk().endpoints(r.entities[0]).unwrap().0;
    assert!(kinds.contains(&ConstraintKind::Coincident(p0, corner)));
    assert!((h.profile_area() - 600.0).abs() < 1e-6);
    // Free: 4 (rectangle H/V) - 2 (dimensions) + 2 (free point) - 2 (coincident) -> position only.
    assert_eq!(h.dof(), 2);
    h.assert_healthy();
}

#[test]
fn center_rectangle_stays_centered() {
    let mut h = TestHost::new();
    let locks = [
        lock(FieldId::Width, 10.0, "10"),
        lock(FieldId::Height, 16.0, "16"),
    ];
    let depth_before = h.s.document.undo_depth();
    let r = go(
        &mut h,
        &Spec::CenterRect {
            center: v(10.0, 10.0),
            corner: v(15.0, 18.0),
        },
        &[],
        &locks,
    );
    // One undo step for the whole commit.
    assert_eq!(h.s.document.undo_depth(), depth_before + 1);
    assert_eq!(count_lines(&h), 6, "four edges and the two diagonals");
    assert!((h.profile_area() - 160.0).abs() < 1e-6);
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Length(r.entities[0], 10.0)));
    assert!(kinds.contains(&ConstraintKind::Length(r.entities[1], 16.0)));
    let centre = h
        .sk()
        .points()
        .find(|(_, p)| p.distance(v(10.0, 10.0)) < 1e-9)
        .map(|(id, _)| id)
        .expect("centre point");
    let diag = kinds
        .iter()
        .find_map(|k| match k {
            ConstraintKind::Midpoint(p, l) if *p == centre => Some(*l),
            _ => None,
        })
        .expect("midpoint constraint");
    assert!(h.sk().is_construction(diag));
    // Dragging a corner keeps the centre in the middle of the diagonal.
    let p2 = h.sk().endpoints(r.entities[1]).unwrap().1;
    execute(
        &mut h.s,
        "sketch.move_point",
        &json!({"point": p2.0, "to": [22.0, 30.0]}),
    )
    .unwrap();
    let p0 = h.sk().endpoints(r.entities[0]).unwrap().0;
    let mid = (pos(&h, p0) + pos(&h, p2)) * 0.5;
    assert!(mid.distance(pos(&h, centre)) < 1e-6);
    h.assert_healthy();
    h.assert_healthy();
}

#[test]
fn one_commit_is_one_undo_step() {
    let mut h = TestHost::new();
    let depth = h.s.document.undo_depth();
    go(
        &mut h,
        &Spec::CenterRect {
            center: v(10.0, 10.0),
            corner: v(15.0, 18.0),
        },
        &[],
        &[lock(FieldId::Width, 10.0, "10")],
    );
    assert_eq!(h.s.document.undo_depth(), depth + 1);
    // Undo removes the rectangle, the diagonal, the centre point and the
    // constraints in one go.
    assert!(h.s.document.undo());
    h.s.regenerate();
    assert!(
        h.s.document
            .sketch(h.id)
            .unwrap()
            .sketch
            .entities
            .keys()
            .all(|id| *id == Sketch::ORIGIN)
    );
    assert!(
        h.s.document
            .sketch(h.id)
            .unwrap()
            .sketch
            .constraints
            .is_empty()
    );
    assert_eq!(h.s.document.undo_depth(), depth);
}

#[test]
fn center_rectangle_on_a_snapped_point_is_centred_on_it() {
    let mut h = TestHost::new();
    let c = h.add_point(40.0, 40.0);
    let before = h.sk().points().count();
    let r = go(
        &mut h,
        &Spec::CenterRect {
            center: v(40.0, 40.0),
            corner: v(45.0, 43.0),
        },
        &[point_snap(SnapKind::Point, c, v(40.0, 40.0))],
        &[],
    );
    // Four corners (the diagonals join them) and the centre of the
    // diagonals, which is tied to the snapped point.
    assert_eq!(h.sk().points().count(), before + 5);
    let centre = h
        .kinds()
        .iter()
        .find_map(|k| match k {
            ConstraintKind::Midpoint(p, _) => Some(*p),
            _ => None,
        })
        .expect("the diagonals' midpoint");
    assert!(
        h.kinds().contains(&ConstraintKind::Coincident(centre, c)),
        "{:?}",
        h.kinds()
    );
    // Dragging the snapped point takes the rectangle with it: it stays
    // centred on the point.
    execute(
        &mut h.s,
        "sketch.move_point",
        &json!({"point": c.0, "to": [50.0, 30.0]}),
    )
    .unwrap();
    assert!(pos(&h, c).distance(v(40.0, 40.0)) > 1.0, "the point moved");
    let (p0, _) = h.sk().endpoints(r.entities[0]).unwrap();
    let (_, p2) = h.sk().endpoints(r.entities[1]).unwrap();
    let mid = (pos(&h, p0) + pos(&h, p2)) * 0.5;
    assert!(mid.distance(pos(&h, c)) < 1e-6, "{mid:?}");
    h.assert_healthy();
}

#[test]
fn three_point_rectangle_is_a_proper_parametric_rectangle() {
    let mut h = TestHost::new();
    let p = [v(0.0, 0.0), v(10.0, 0.0), v(10.0, 7.0), v(0.0, 7.0)];
    let r = go(&mut h, &Spec::Quad { p }, &[], &[]);
    assert_eq!(r.entities.len(), 4);
    assert_eq!(h.dof(), 5, "x, y, angle, width, height");
    assert!((h.profile_area() - 70.0).abs() < 1e-6);
    let locks = [
        lock(FieldId::Width, 10.0, "10"),
        lock(FieldId::Height, 7.0, "7"),
        lock(FieldId::Angle, 0.0, "0"),
    ];
    let mut h2 = TestHost::new();
    go(&mut h2, &Spec::Quad { p }, &[], &locks);
    assert_eq!(h2.dof(), 2, "only the position is left");
    h2.assert_healthy();
    // A rotated rectangle stays rectangular when a corner is dragged.
    let mut h3 = TestHost::new();
    let a = v(0.0, 0.0);
    let u = v(0.6, 0.8);
    let n = v(-0.8, 0.6);
    let q = [a, a + u * 10.0, a + u * 10.0 + n * 4.0, a + n * 4.0];
    let r = go(&mut h3, &Spec::Quad { p: q }, &[], &[]);
    let p2 = h3.sk().endpoints(r.entities[1]).unwrap().1;
    execute(
        &mut h3.s,
        "sketch.move_point",
        &json!({"point": p2.0, "to": [3.0, 20.0]}),
    )
    .unwrap();
    let pts: Vec<Vec2> = r
        .entities
        .iter()
        .map(|l| pos(&h3, h3.sk().endpoints(*l).unwrap().0))
        .collect();
    for i in 0..4 {
        let e1 = pts[(i + 1) % 4] - pts[i];
        let e2 = pts[(i + 2) % 4] - pts[(i + 1) % 4];
        assert!(e1.dot(e2).abs() < 1e-5, "{pts:?}");
    }
}

#[test]
fn circles_dimension_and_bind() {
    let mut h = TestHost::new();
    let centre = h.add_point(5.0, 5.0);
    let rim = h.add_point(10.0, 5.0);
    let snaps = [
        point_snap(SnapKind::Point, centre, v(5.0, 5.0)),
        point_snap(SnapKind::Point, rim, v(10.0, 5.0)),
    ];
    let r = go(
        &mut h,
        &Spec::Circle {
            center: v(5.0, 5.0),
            radius: 5.0,
        },
        &snaps,
        &[lock(FieldId::Diameter, 10.0, "10")],
    );
    let circle = r.entities[0];
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Diameter(circle, 10.0)));
    assert!(kinds.contains(&ConstraintKind::PointOnCurve(rim, circle)));
    let cp = h.sk().center_of(circle).unwrap();
    assert!(kinds.contains(&ConstraintKind::Coincident(cp, centre)));
    h.assert_healthy();
    // Two-point and three-point circles bind every through point.
    let mut h = TestHost::new();
    let a = h.add_point(0.0, 0.0);
    let b = h.add_point(6.0, 8.0);
    let r = go(
        &mut h,
        &Spec::CircleThrough {
            through: vec![v(0.0, 0.0), v(6.0, 8.0)],
            center: v(3.0, 4.0),
            radius: 5.0,
        },
        &[
            point_snap(SnapKind::Point, a, v(0.0, 0.0)),
            point_snap(SnapKind::Point, b, v(6.0, 8.0)),
        ],
        &[],
    );
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::PointOnCurve(a, r.entities[0])));
    assert!(kinds.contains(&ConstraintKind::PointOnCurve(b, r.entities[0])));
    assert_eq!(
        h.dof(),
        3 + 2 + 2 - 2,
        "circle + two points - two incidences"
    );
    h.assert_healthy();
}

#[test]
fn arcs_bind_the_right_ends_even_when_the_command_reverses_them() {
    let mut h = TestHost::new();
    let p0 = h.add_point(0.0, 0.0);
    let p1 = h.add_point(2.0, 0.0);
    let snaps = [
        point_snap(SnapKind::EndPoint, p0, v(0.0, 0.0)),
        point_snap(SnapKind::EndPoint, p1, v(2.0, 0.0)),
        free(v(1.0, 1.0)),
    ];
    // Clockwise over the top: `sketch.arc` stores it counter-clockwise from
    // the end to the start.
    let r = go(
        &mut h,
        &Spec::Arc3 {
            start: v(0.0, 0.0),
            mid: v(1.0, 1.0),
            end: v(2.0, 0.0),
        },
        &snaps,
        &[lock(FieldId::Radius, 1.0, "1")],
    );
    let arc = r.entities[0];
    h.assert_healthy();
    let (s, e) = h.sk().endpoints(arc).unwrap();
    let kinds = h.kinds();
    let near = |p: EntityId, q: Vec2| pos(&h, p).distance(q) < 1e-6;
    for (arc_end, existing) in [(s, p0), (e, p0), (s, p1), (e, p1)] {
        let bound = kinds.contains(&ConstraintKind::Coincident(arc_end, existing));
        let at_same_place = pos(&h, arc_end).distance(pos(&h, existing)) < 1e-6;
        assert_eq!(bound, at_same_place, "{arc_end:?} {existing:?}");
    }
    assert!(near(s, v(2.0, 0.0)) || near(s, v(0.0, 0.0)));
    assert!(kinds.contains(&ConstraintKind::Radius(arc, 1.0)));
    // The mid point is on the arc curve: the arc passes through (1, 1).
    let g = h.sk().curve(arc).unwrap();
    let mid = g.curve.eval((g.interval.t0 + g.interval.t1) * 0.5);
    assert!(mid.distance(v(1.0, 1.0)) < 1e-6, "{mid:?}");
}

#[test]
fn center_point_arcs_in_both_directions() {
    for (ccw, end, expect_mid) in [
        (
            true,
            v(0.0, 5.0),
            v(5.0 * 0.5f64.sqrt(), 5.0 * 0.5f64.sqrt()),
        ),
        (
            false,
            v(0.0, -5.0),
            v(5.0 * 0.5f64.sqrt(), -5.0 * 0.5f64.sqrt()),
        ),
    ] {
        let mut h = TestHost::new();
        let r = go(
            &mut h,
            &Spec::ArcCenter {
                center: v(0.0, 0.0),
                start: v(5.0, 0.0),
                end,
                ccw,
            },
            &[],
            &[lock(FieldId::Radius, 5.0, "5")],
        );
        let arc = r.entities[0];
        let g = h.sk().curve(arc).unwrap();
        assert!((g.interval.length() - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        let mid = g.curve.eval((g.interval.t0 + g.interval.t1) * 0.5);
        assert!(mid.distance(expect_mid) < 1e-9, "ccw={ccw} {mid:?}");
        assert!(h.kinds().contains(&ConstraintKind::Radius(arc, 5.0)));
        h.assert_healthy();
    }
}

#[test]
fn polygons_are_created_from_every_mode() {
    // Inscribed through the tool resolution.
    let ctx = ResolveCtx {
        sides: 6,
        ..Default::default()
    };
    let d = resolve(
        SketchTool::Polygon(PolygonMode::Inscribed),
        &[v(0.0, 0.0)],
        v(10.0, 0.0),
        &ctx,
    );
    let mut h = TestHost::new();
    let r = go(&mut h, &d.spec.unwrap(), &[], &[]);
    assert_eq!(r.entities.len(), 6);
    let expect = 6.0 * 0.5 * 100.0 * (std::f64::consts::TAU / 6.0).sin();
    assert!((h.profile_area() - expect).abs() < 1e-6);
    // It stays regular: equal sides on a construction circle, nothing typed
    // so no dimension; centre, size and rotation are free.
    let kinds = h.kinds();
    assert_eq!(
        kinds
            .iter()
            .filter(|k| matches!(k, ConstraintKind::Equal(..)))
            .count(),
        5
    );
    assert!(!kinds.iter().any(|k| k.is_dimension()), "{kinds:?}");
    assert_eq!(h.dof(), 4);
    h.assert_healthy();
    // A typed radius sizes the circle it belongs to: the circumcircle of an
    // inscribed polygon, the incircle of a circumscribed one.
    for (mode, expect_r) in [
        (PolygonMode::Inscribed, 12.0),
        (PolygonMode::Circumscribed, 12.0),
    ] {
        let locks = [lock(FieldId::Radius, 12.0, "12")];
        let typed = ResolveCtx {
            sides: 6,
            locks: &locks,
            ..Default::default()
        };
        let d = resolve(
            SketchTool::Polygon(mode),
            &[v(0.0, 0.0)],
            v(5.0, 5.0),
            &typed,
        );
        let mut h = TestHost::new();
        let r = go(&mut h, &d.spec.unwrap(), &[], &locks);
        let kinds = h.kinds();
        let dims: Vec<_> = kinds.iter().filter(|k| k.is_dimension()).collect();
        assert!(
            matches!(dims.as_slice(), [ConstraintKind::Radius(_, r)] if (*r - expect_r).abs() < 1e-12),
            "{mode:?}: {kinds:?}"
        );
        // The first vertex (inscribed) or the middle of the first side
        // (circumscribed) is 12 from the centre.
        let (a, b) = h.sk().endpoints(r.entities[0]).unwrap();
        let (pa, pb) = (pos(&h, a), pos(&h, b));
        let probe = match mode {
            PolygonMode::Inscribed => pa,
            _ => (pa + pb) * 0.5,
        };
        assert!((probe.length() - 12.0).abs() < 1e-6, "{mode:?}: {probe:?}");
        assert_eq!(h.dof(), 3, "{mode:?}: centre and rotation are left");
        h.assert_healthy();
    }
    // Edge polygon with a locked length: the first edge is dimensioned.
    let locks = [lock(FieldId::Length, 4.0, "4")];
    let locked = ResolveCtx {
        sides: 5,
        locks: &locks,
        ..Default::default()
    };
    let d = resolve(
        SketchTool::Polygon(PolygonMode::Edge),
        &[v(0.0, 0.0), v(4.0, 0.0)],
        v(2.0, 3.0),
        &locked,
    );
    let mut h = TestHost::new();
    let q = h.add_point(0.0, 0.0);
    let r = go(
        &mut h,
        &d.spec.unwrap(),
        &[point_snap(SnapKind::Point, q, v(0.0, 0.0))],
        &locks,
    );
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Length(r.entities[0], 4.0))
    );
    let v0 = h.sk().endpoints(r.entities[0]).unwrap().0;
    assert!(h.kinds().contains(&ConstraintKind::Coincident(v0, q)));
    h.assert_healthy();
    let side = 4.0;
    let expect = 5.0 * side * side / (4.0 * (std::f64::consts::PI / 5.0).tan());
    assert!(
        (h.profile_area() - expect).abs() < 1e-6,
        "{}",
        h.profile_area()
    );
}

#[test]
fn straight_slots_have_outward_caps_and_the_right_degrees_of_freedom() {
    for kind in [
        SlotKind::CenterToCenter,
        SlotKind::Overall,
        SlotKind::CenterPoint,
    ] {
        let mut h = TestHost::new();
        let spec = Spec::Slot {
            a: v(0.0, 0.0),
            b: v(10.0, 0.0),
            width: 4.0,
            kind,
        };
        let r = go(&mut h, &spec, &[], &[]);
        assert_eq!(r.entities.len(), 4);
        // Rectangle plus two half discs (the caps bulge outwards).
        let expect = 10.0 * 4.0 + std::f64::consts::PI * 4.0;
        assert!(
            (h.profile_area() - expect).abs() < 0.1,
            "{kind:?}: {}",
            h.profile_area()
        );
        assert_eq!(h.solved().profiles.len(), 1);
        // x, y, angle, length and width are the real degrees of freedom (the
        // solver states tangency at shared end points through the joint, so
        // nothing spurious is reported).
        assert_eq!(h.dof(), 5, "{kind:?}");
        h.assert_healthy();
    }
}

#[test]
fn slot_locks_become_dimensions() {
    let mut h = TestHost::new();
    let locks = [
        lock(FieldId::Length, 10.0, "10"),
        lock(FieldId::Width, 4.0, "4"),
        lock(FieldId::Angle, 0.0, "0"),
    ];
    let r = go(
        &mut h,
        &Spec::Slot {
            a: v(0.0, 0.0),
            b: v(10.0, 0.0),
            width: 4.0,
            kind: SlotKind::CenterToCenter,
        },
        &[],
        &locks,
    );
    let kinds = h.kinds();
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Diameter(_, d) if (*d - 4.0).abs() < 1e-12))
    );
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Distance(_, _, d) if (*d - 10.0).abs() < 1e-12))
    );
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Angle(_, l, _) if *l == r.entities[0]))
    );
    assert_eq!(
        h.dof(),
        2,
        "three dimensions less than the undimensioned slot"
    );
    h.assert_healthy();
    // Overall: the typed length includes the caps.
    let mut h = TestHost::new();
    let locks = [lock(FieldId::Length, 14.0, "14")];
    go(
        &mut h,
        &Spec::Slot {
            a: v(2.0, 0.0),
            b: v(12.0, 0.0),
            width: 4.0,
            kind: SlotKind::Overall,
        },
        &[],
        &locks,
    );
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Distance(_, _, d) if (*d - 10.0).abs() < 1e-12))
    );
    // With expressions the subtraction is symbolic.
    let mut h = TestHost::new();
    h.param("total", "14 mm");
    let locks = [lock(FieldId::Length, 14.0, "total")];
    go(
        &mut h,
        &Spec::Slot {
            a: v(2.0, 0.0),
            b: v(12.0, 0.0),
            width: 4.0,
            kind: SlotKind::Overall,
        },
        &[],
        &locks,
    );
    let sf = h.s.document.sketch(h.id).unwrap();
    assert_eq!(sf.dimension_expressions.len(), 1);
    assert_eq!(sf.dimension_expressions[0].1, "(total) - 4");
    h.param("total", "20 mm");
    let g = h
        .sk()
        .entities
        .iter()
        .filter(|(_, e)| matches!(e, Entity::Arc { .. }))
        .filter_map(|(id, _)| h.sk().center_of(*id))
        .map(|p| pos(&h, p))
        .collect::<Vec<_>>();
    let span = g.iter().map(|p| p.x).fold(f64::MIN, f64::max)
        - g.iter().map(|p| p.x).fold(f64::MAX, f64::min);
    assert!((span - 16.0).abs() < 1e-5, "{span}");
    // Centre-to-centre slot centres bind to snapped points.
    let mut h = TestHost::new();
    let c1 = h.add_point(0.0, 0.0);
    go(
        &mut h,
        &Spec::Slot {
            a: v(0.0, 0.0),
            b: v(10.0, 0.0),
            width: 4.0,
            kind: SlotKind::CenterToCenter,
        },
        &[point_snap(SnapKind::Point, c1, v(0.0, 0.0))],
        &[],
    );
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Coincident(_, p) if *p == c1))
    );
    h.assert_healthy();
}

#[test]
fn splines_and_points_bind_their_snaps() {
    let mut h = TestHost::new();
    let q = h.add_point(5.0, 5.0);
    let r = go(
        &mut h,
        &Spec::Spline {
            points: vec![v(0.0, 0.0), v(5.0, 5.0), v(10.0, 0.0)],
            control: None,
            closed: false,
        },
        &[
            free(v(0.0, 0.0)),
            point_snap(SnapKind::Point, q, v(5.0, 5.0)),
        ],
        &[],
    );
    let Some(Entity::Spline { points, .. }) = h.sk().entities.get(&r.entities[0]) else {
        panic!("no spline")
    };
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Coincident(points[1], q))
    );
    let r = go(
        &mut h,
        &Spec::Point { at: v(5.0, 5.0) },
        &[point_snap(SnapKind::Point, q, v(5.0, 5.0))],
        &[],
    );
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Coincident(r.entities[0], q))
    );
    h.assert_healthy();
}

#[test]
fn construction_option_marks_the_geometry() {
    let mut h = TestHost::new();
    let opts = CommitOpts {
        construction: true,
        chain: None,
        ..Default::default()
    };
    let r = commit(
        &mut h,
        &Spec::Circle {
            center: v(0.0, 0.0),
            radius: 3.0,
        },
        &[],
        &[],
        &opts,
    );
    assert!(h.sk().is_construction(r.entities[0]));
    let r = commit(
        &mut h,
        &Spec::Rect {
            a: v(0.0, 0.0),
            b: v(4.0, 4.0),
        },
        &[],
        &[],
        &opts,
    );
    assert!(r.entities.iter().all(|e| h.sk().is_construction(*e)));
    // Construction geometry makes no profiles.
    assert!(h.solved().profiles.is_empty());
}

#[test]
fn a_tangent_arc_continues_the_curve_it_starts_on() {
    let mut h = TestHost::new();
    let line = h.add_line((0.0, 0.0), (10.0, 0.0));
    let (_, end_pt) = h.sk().endpoints(line).unwrap();
    let spec = Spec::TangentArc {
        start: v(10.0, 0.0),
        tangent: v(1.0, 0.0),
        end: v(20.0, 10.0),
    };
    let snaps = [
        point_snap(SnapKind::EndPoint, end_pt, v(10.0, 0.0)),
        free(v(20.0, 10.0)),
    ];
    let r = go(&mut h, &spec, &snaps, &[lock(FieldId::Radius, 10.0, "10")]);
    assert_eq!(r.entities.len(), 1);
    let arc = r.entities[0];
    assert!(matches!(h.sk().entities[&arc], Entity::Arc { .. }));
    let kinds = h.kinds();
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Tangent(a, b) if (*a, *b) == (line, arc))),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Coincident(..)))
    );
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Radius(a, d)
            if *a == arc && (*d - 10.0).abs() < 1e-9)),
        "the locked radius became a dimension: {kinds:?}"
    );
    // The arc ends where it was asked to.
    let (s, e) = h.sk().endpoints(arc).unwrap();
    let ends = [pos(&h, s), pos(&h, e)];
    assert!(ends.iter().any(|p| (*p - v(20.0, 10.0)).length() < 1e-6));
    h.assert_healthy();
    // One undo step.
    assert!(h.s.document.undo());
    h.s.regenerate();
    assert_eq!(count_lines(&h), 1);
    assert!(
        h.sk()
            .entities
            .values()
            .all(|e| !matches!(e, Entity::Arc { .. }))
    );
}

#[test]
fn a_tangent_arc_needs_a_curve_end_to_start_on() {
    let mut h = TestHost::new();
    let spec = Spec::TangentArc {
        start: v(0.0, 0.0),
        tangent: v(1.0, 0.0),
        end: v(3.0, 3.0),
    };
    // No snap on an end point at all.
    let r = commit(
        &mut h,
        &spec,
        &[free(v(0.0, 0.0))],
        &[],
        &CommitOpts::default(),
    );
    assert!(
        r.error
            .as_deref()
            .is_some_and(|e| e.contains("end of a line"))
    );
    // A point that is not the end of a line or arc.
    let p = h.add_point(0.0, 0.0);
    let snaps = [
        point_snap(SnapKind::Point, p, v(0.0, 0.0)),
        free(v(3.0, 3.0)),
    ];
    let r = commit(&mut h, &spec, &snaps, &[], &CommitOpts::default());
    assert!(r.error.is_some());
    assert!(r.unwired.is_none());
}

#[test]
fn tangent_arcs_start_on_both_ends_of_an_arc() {
    let mut h = TestHost::new();
    // A quarter arc from (10, 0) to (0, 10) about the origin.
    let r = go(
        &mut h,
        &Spec::ArcCenter {
            center: v(0.0, 0.0),
            start: v(10.0, 0.0),
            end: v(0.0, 10.0),
            ccw: true,
        },
        &[],
        &[],
    );
    let arc = r.entities[0];
    let (s, e) = h.sk().endpoints(arc).unwrap();
    let (curve, dir) = tangent_start(h.sk(), e).unwrap();
    assert_eq!(curve, arc);
    assert!((dir - v(-1.0, 0.0)).length() < 1e-12, "{dir:?}");
    let (_, dir) = tangent_start(h.sk(), s).unwrap();
    assert!((dir - v(0.0, -1.0)).length() < 1e-12, "{dir:?}");
    // The centre is not an end.
    let c = h.sk().center_of(arc).unwrap();
    assert!(tangent_start(h.sk(), c).is_none());
}

#[test]
fn arc_slots_commit_in_both_variants_and_directions() {
    // Three-point slot: start, end, then a point on the arc.
    let mut h = TestHost::new();
    let r = go(
        &mut h,
        &Spec::ArcSlot {
            points: vec![v(0.0, 0.0), v(20.0, 0.0), v(10.0, 10.0)],
            width: 4.0,
            center_point: false,
            ccw: false,
        },
        &[],
        &[lock(FieldId::Width, 4.0, "4")],
    );
    assert_eq!(r.entities.len(), 4, "outer, two caps and inner arcs");
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Diameter(_, d) if (*d - 4.0).abs() < 1e-9)),
        "{:?}",
        h.kinds()
    );
    assert_eq!(h.solved().profiles.len(), 1);
    h.assert_healthy();
    // Centre-point slot, counter-clockwise and clockwise: the same slot.
    let area = |ccw: bool| {
        let mut h = TestHost::new();
        let pts = if ccw {
            vec![v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0)]
        } else {
            vec![v(0.0, 0.0), v(0.0, 10.0), v(10.0, 0.0)]
        };
        go(
            &mut h,
            &Spec::ArcSlot {
                points: pts,
                width: 2.0,
                center_point: true,
                ccw,
            },
            &[],
            &[],
        );
        h.assert_healthy();
        h.profile_area()
    };
    let (a, b) = (area(true), area(false));
    assert!((a - b).abs() < 1e-6, "{a} {b}");
    // A quarter of the annulus 9..11 plus the two half-disc caps.
    let expect =
        std::f64::consts::FRAC_PI_4 * (11.0f64.powi(2) - 9.0f64.powi(2)) + std::f64::consts::PI;
    assert!((a - expect).abs() / expect < 3e-3, "{a} vs {expect}");
}

#[test]
fn arc_slot_clicks_bind_to_the_cap_centres() {
    let mut h = TestHost::new();
    let c = h.add_point(0.0, 0.0);
    let spec = Spec::ArcSlot {
        points: vec![v(0.0, 0.0), v(10.0, 0.0), v(0.0, 10.0)],
        width: 2.0,
        center_point: true,
        ccw: true,
    };
    let snaps = [
        point_snap(SnapKind::Point, c, v(0.0, 0.0)),
        free(v(10.0, 0.0)),
        free(v(0.0, 10.0)),
        free(v(0.0, 7.0)),
    ];
    go(&mut h, &spec, &snaps, &[]);
    assert!(
        h.kinds()
            .iter()
            .any(|k| matches!(k, ConstraintKind::Coincident(a, b) if *a == c || *b == c)),
        "the slot centre is the clicked point: {:?}",
        h.kinds()
    );
    h.assert_healthy();
}

#[test]
fn ellipses_pass_through_the_point_or_take_the_locked_minor_radius() {
    let minor_of = |h: &TestHost, id: EntityId| match h.sk().entities[&id] {
        Entity::Ellipse { minor, .. } => minor,
        _ => panic!("not an ellipse"),
    };
    let mut h = TestHost::new();
    // Through (3, 2.4): x^2/25 + y^2/b^2 = 1 gives b = 2.4 / 0.8 = 3.
    let r = go(
        &mut h,
        &Spec::Ellipse {
            center: v(0.0, 0.0),
            major: v(5.0, 0.0),
            through: v(3.0, 2.4),
            minor: None,
        },
        &[],
        &[],
    );
    assert!((minor_of(&h, r.entities[0]) - 3.0).abs() < 1e-9);
    // The axis is exactly horizontal, so the ellipse stays so.
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Horizontal(r.entities[0])),
        "{:?}",
        h.kinds()
    );
    // A locked minor radius replaces the point and becomes a dimension; the
    // locked major radius is the distance between centre and major point.
    let mut h = TestHost::new();
    let r = go(
        &mut h,
        &Spec::Ellipse {
            center: v(0.0, 0.0),
            major: v(0.0, 6.0),
            through: v(1.0, 1.0),
            minor: Some(2.5),
        },
        &[],
        &[
            lock(FieldId::Minor, 2.5, "2.5"),
            lock(FieldId::Major, 6.0, "6"),
        ],
    );
    assert!((minor_of(&h, r.entities[0]) - 2.5).abs() < 1e-9);
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Vertical(r.entities[0])));
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Radius(e, d)
            if *e == r.entities[0] && (*d - 2.5).abs() < 1e-9)),
        "{kinds:?}"
    );
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Distance(_, _, d) if (*d - 6.0).abs() < 1e-9)),
        "{kinds:?}"
    );
    h.assert_healthy();
    // A tilted ellipse gets no horizontal or vertical constraint, and a
    // locked angle suppresses it for an axis-aligned one.
    let mut h = TestHost::new();
    let r = go(
        &mut h,
        &Spec::Ellipse {
            center: v(0.0, 0.0),
            major: v(4.0, 3.0),
            through: v(0.0, 2.0),
            minor: None,
        },
        &[],
        &[],
    );
    assert!(h.kinds().iter().all(|k| !matches!(
        k,
        ConstraintKind::Horizontal(e) | ConstraintKind::Vertical(e) if *e == r.entities[0]
    )));
    let mut h = TestHost::new();
    let r = go(
        &mut h,
        &Spec::Ellipse {
            center: v(0.0, 0.0),
            major: v(4.0, 0.0),
            through: v(0.0, 2.0),
            minor: None,
        },
        &[],
        &[lock(FieldId::Angle, 0.0, "0")],
    );
    let kinds = h.kinds();
    assert!(kinds.iter().all(|k| !matches!(
        k,
        ConstraintKind::Horizontal(e) | ConstraintKind::Vertical(e) if *e == r.entities[0]
    )));
    // The typed angle is a dimension on the major axis line (the axis
    // lines come with every ellipse).
    let axes: Vec<EntityId> = h
        .sk()
        .entities
        .iter()
        .filter(|(id, e)| matches!(e, Entity::Line { .. }) && h.sk().is_construction(**id))
        .map(|(id, _)| *id)
        .collect();
    assert!(
        kinds.iter().any(
            |k| matches!(k, ConstraintKind::Angle(_, l, a) if axes.contains(l) && a.abs() < 1e-12)
        ),
        "{kinds:?}"
    );
    h.assert_healthy();
}

#[test]
fn a_point_clicked_for_the_ellipse_lies_on_it() {
    let mut h = TestHost::new();
    let p = h.add_point(0.0, 3.0);
    let snaps = [
        free(v(0.0, 0.0)),
        free(v(5.0, 0.0)),
        point_snap(SnapKind::Point, p, v(0.0, 3.0)),
    ];
    let r = go(
        &mut h,
        &Spec::Ellipse {
            center: v(0.0, 0.0),
            major: v(5.0, 0.0),
            through: v(0.0, 3.0),
            minor: None,
        },
        &snaps,
        &[],
    );
    assert!(
        h.kinds()
            .contains(&ConstraintKind::PointOnCurve(p, r.entities[0])),
        "{:?}",
        h.kinds()
    );
    h.assert_healthy();
}

#[test]
fn tangent_circles_touch_their_lines_and_take_a_locked_radius() {
    let mut h = TestHost::new();
    let a = h.add_line((0.0, 0.0), (40.0, 0.0));
    let b = h.add_line((0.0, 0.0), (0.0, 40.0));
    let spec = Spec::TangentCircle {
        lines: vec![a, b],
        radius: Some(5.0),
        hints: vec![v(10.0, 10.0)],
    };
    let r = go(&mut h, &spec, &[], &[lock(FieldId::Radius, 5.0, "5")]);
    let c = r.entities[0];
    let Entity::Circle { center, radius } = h.sk().entities[&c] else {
        panic!("not a circle")
    };
    assert!((radius - 5.0).abs() < 1e-9);
    assert!((pos(&h, center) - v(5.0, 5.0)).length() < 1e-6);
    let kinds = h.kinds();
    assert!(kinds.contains(&ConstraintKind::Tangent(a, c)));
    assert!(kinds.contains(&ConstraintKind::Tangent(b, c)));
    assert!(
        kinds
            .iter()
            .any(|k| matches!(k, ConstraintKind::Radius(e, d)
            if *e == c && (*d - 5.0).abs() < 1e-9))
    );
    h.assert_healthy();
    // Three lines: the incircle of a triangle, found from the hints.
    let mut h = TestHost::new();
    let l1 = h.add_line((0.0, 0.0), (30.0, 0.0));
    let l2 = h.add_line((30.0, 0.0), (0.0, 40.0));
    let l3 = h.add_line((0.0, 40.0), (0.0, 0.0));
    let spec = Spec::TangentCircle {
        lines: vec![l1, l2, l3],
        radius: None,
        hints: vec![v(15.0, 1.0), v(15.0, 20.0), v(1.0, 20.0)],
    };
    let r = go(&mut h, &spec, &[], &[]);
    let Entity::Circle { radius, .. } = h.sk().entities[&r.entities[0]] else {
        panic!("not a circle")
    };
    // (30 + 40 - 50) / 2 for the 3-4-5 triangle.
    assert!((radius - 10.0).abs() < 1e-6, "{radius}");
    assert_eq!(
        h.kinds()
            .iter()
            .filter(|k| matches!(k, ConstraintKind::Tangent(..)))
            .count(),
        3
    );
}

#[test]
fn a_tangent_circle_between_non_lines_is_refused() {
    let mut h = TestHost::new();
    let a = h.add_line((0.0, 0.0), (40.0, 0.0));
    let arc = go(
        &mut h,
        &Spec::ArcCenter {
            center: v(0.0, 20.0),
            start: v(10.0, 20.0),
            end: v(0.0, 30.0),
            ccw: true,
        },
        &[],
        &[],
    )
    .entities[0];
    let spec = Spec::TangentCircle {
        lines: vec![a, arc],
        radius: Some(3.0),
        hints: vec![],
    };
    let r = commit(&mut h, &spec, &[], &[], &CommitOpts::default());
    assert!(r.error.is_some() && r.entities.is_empty());
}

#[test]
fn command_specs_run_their_command_or_report_it_missing() {
    let mut h = TestHost::new();
    let line = h.add_line((0.0, 0.0), (40.0, 0.0));
    let spec = Spec::Command {
        command: "sketch.break",
        args: json!({"entity": line.0, "at": [10.0, 0.0]}),
    };
    let r = go(&mut h, &spec, &[], &[]);
    assert!(r.unwired.is_none());
    assert!(r.result.is_some());
    assert_eq!(count_lines(&h), 2, "the line was split");
    // A command that is not registered is reported, not run.
    let before = h.sk().entities.len();
    let missing = Spec::Command {
        command: "sketch.no_such_command",
        args: json!({}),
    };
    let r = commit(&mut h, &missing, &[], &[], &CommitOpts::default());
    assert_eq!(r.unwired, Some(("sketch.no_such_command", "")));
    assert!(r.error.is_none() && r.result.is_none());
    assert_eq!(h.sk().entities.len(), before);
    // A command that fails reports the error and changes nothing.
    let bad = Spec::Command {
        command: "sketch.fillet",
        args: json!({"entities": [line.0], "radius": 2.0}),
    };
    let r = commit(&mut h, &bad, &[], &[], &CommitOpts::default());
    assert!(r.error.is_some());
    assert_eq!(h.sk().entities.len(), before);
}

#[test]
fn x_axis_and_origin_finders_ignore_lookalikes() {
    let mut sk = Sketch::new();
    // A construction line from the origin that is not fixed.
    let l = sk.add_line(Vec2::ZERO, v(10.0, 0.0));
    sk.set_construction(l, true);
    assert!(find_x_axis(&sk).is_none());
    let (s, e) = sk.endpoints(l).unwrap();
    sk.add_constraint(ConstraintKind::Fix(s));
    assert!(find_x_axis(&sk).is_none());
    sk.add_constraint(ConstraintKind::Fix(e));
    assert_eq!(find_x_axis(&sk), Some(l));
    // Not construction: not a reference.
    sk.set_construction(l, false);
    assert!(find_x_axis(&sk).is_none());
    // A fixed point at the origin.
    assert_eq!(find_origin_point(&sk), Some(s));
    let mut sk2 = Sketch::new();
    let p = sk2.add_point(Vec2::ZERO);
    assert!(find_origin_point(&sk2).is_none());
    sk2.add_constraint(ConstraintKind::Fix(p));
    assert_eq!(find_origin_point(&sk2), Some(p));
}

#[test]
fn tools_commit_end_to_end() {
    // Resolution feeds the commit for every wired creation mode.
    let ctx = ResolveCtx::default();
    let cases: Vec<(SketchTool, Vec<Vec2>, Vec2)> = vec![
        (
            SketchTool::Line(LineMode::TwoPoint),
            vec![v(0.0, 0.0)],
            v(10.0, 4.0),
        ),
        (
            SketchTool::Rectangle(RectangleMode::TwoPoint),
            vec![v(0.0, 0.0)],
            v(10.0, 4.0),
        ),
        (
            SketchTool::Rectangle(RectangleMode::Center),
            vec![v(0.0, 0.0)],
            v(10.0, 4.0),
        ),
        (
            SketchTool::Rectangle(RectangleMode::ThreePoint),
            vec![v(0.0, 0.0), v(10.0, 3.0)],
            v(2.0, 9.0),
        ),
        (
            SketchTool::Circle(CircleMode::CenterDiameter),
            vec![v(0.0, 0.0)],
            v(4.0, 0.0),
        ),
        (
            SketchTool::Circle(CircleMode::TwoPoint),
            vec![v(0.0, 0.0)],
            v(4.0, 3.0),
        ),
        (
            SketchTool::Circle(CircleMode::ThreePoint),
            vec![v(0.0, 0.0), v(4.0, 0.0)],
            v(2.0, 2.0),
        ),
        (
            SketchTool::Arc(ArcMode::ThreePoint),
            vec![v(0.0, 0.0), v(4.0, 0.0)],
            v(2.0, 2.0),
        ),
        (
            SketchTool::Arc(ArcMode::CenterPoint),
            vec![v(0.0, 0.0), v(4.0, 0.0)],
            v(0.0, 4.0),
        ),
        (
            SketchTool::Polygon(PolygonMode::Circumscribed),
            vec![v(0.0, 0.0)],
            v(5.0, 0.0),
        ),
        (
            SketchTool::Polygon(PolygonMode::Inscribed),
            vec![v(0.0, 0.0)],
            v(5.0, 1.0),
        ),
        (
            SketchTool::Polygon(PolygonMode::Edge),
            vec![v(0.0, 0.0), v(5.0, 1.0)],
            v(1.0, -4.0),
        ),
        (
            SketchTool::Slot(SlotMode::CenterToCenter),
            vec![v(0.0, 0.0), v(8.0, 3.0)],
            v(4.0, 1.0),
        ),
        (
            SketchTool::Slot(SlotMode::Overall),
            vec![v(0.0, 0.0), v(12.0, 0.0)],
            v(6.0, 2.0),
        ),
        (
            SketchTool::Slot(SlotMode::CenterPoint),
            vec![v(0.0, 0.0), v(6.0, 0.0)],
            v(0.0, 2.0),
        ),
        (SketchTool::Point, vec![], v(3.0, 3.0)),
    ];
    for (tool, placed, cursor) in cases {
        let d = resolve(tool, &placed, cursor, &ctx);
        let spec = d.spec.unwrap_or_else(|| panic!("no spec for {tool:?}"));
        let mut h = TestHost::new();
        let r = commit(&mut h, &spec, &[], &[], &CommitOpts::default());
        assert!(r.error.is_none(), "{tool:?}: {:?}", r.error);
        assert!(r.unwired.is_none(), "{tool:?}");
        assert!(!h.no_user_entities(), "{tool:?}");
        h.assert_healthy();
    }
}

#[test]
fn horizontal_inference_flag_does_not_change_commits() {
    // An H/V inference marker on the snap is informational: the line is
    // exactly horizontal, so the constraint comes from the geometry.
    let mut h = TestHost::new();
    let mut s = Snap::free(v(20.0, 3.0));
    s.hv = Some(Axis::Horizontal);
    let r = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 3.0),
            b: v(20.0, 3.0),
        },
        &[free(v(0.0, 3.0)), s],
        &[],
    );
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Horizontal(r.entities[0]))
    );
}

#[test]
fn a_radius_or_diameter_below_the_chord_is_refused() {
    let mut h = TestHost::new();
    let arc = Spec::Arc3 {
        start: v(0.0, 0.0),
        mid: v(5.0, 5.0),
        end: v(10.0, 0.0),
    };
    let r = commit(
        &mut h,
        &arc,
        &[],
        &[lock(FieldId::Radius, 3.0, "3")],
        &CommitOpts::default(),
    );
    let err = r.error.expect("refused");
    assert!(err.contains("smaller than half the chord"), "{err}");
    assert!(h.no_user_entities() && h.kinds().is_empty());
    let circle = Spec::CircleThrough {
        through: vec![v(0.0, 0.0), v(10.0, 0.0), v(5.0, 5.0)],
        center: v(5.0, 0.0),
        radius: 5.0,
    };
    let r = commit(
        &mut h,
        &circle,
        &[],
        &[lock(FieldId::Diameter, 8.0, "8")],
        &CommitOpts::default(),
    );
    let err = r.error.expect("refused");
    assert!(err.contains("shorter than the distance"), "{err}");
    assert!(h.no_user_entities() && h.kinds().is_empty());
    // Exactly half the chord (the chord) is a semicircle (a circle on the
    // chord) and fine.
    let r = go(&mut h, &arc, &[], &[lock(FieldId::Radius, 5.0, "5")]);
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Radius(r.entities[0], 5.0))
    );
    let r = go(&mut h, &circle, &[], &[lock(FieldId::Diameter, 10.0, "10")]);
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Diameter(r.entities[0], 10.0))
    );
    h.assert_healthy();
}

#[test]
fn snaps_never_pile_up_constraints_that_already_exist() {
    let mut h = TestHost::new();
    // A chain joint: two points, one coincident constraint.
    let r1 = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 0.0),
            b: v(10.0, 4.0),
        },
        &[],
        &[],
    );
    let end1 = r1.end_point.unwrap();
    let opts = CommitOpts {
        chain: Some(end1),
        ..Default::default()
    };
    let r2 = commit(
        &mut h,
        &Spec::Line {
            a: v(10.0, 4.0),
            b: v(20.0, 0.0),
        },
        &[],
        &[],
        &opts,
    );
    let start2 = h.sk().endpoints(r2.entities[0]).unwrap().0;
    assert_eq!(coincident_cluster(h.sk(), end1), vec![end1, start2]);
    assert_eq!(coincident_cluster(h.sk(), start2), vec![start2, end1]);
    let n = h.kinds().len();
    for (p, q) in [(start2, end1), (end1, start2)] {
        bind_point(&mut h, p, &point_snap(SnapKind::EndPoint, q, v(10.0, 4.0)));
    }
    assert_eq!(h.kinds().len(), n, "joined twice: {:?}", h.kinds());
    // Points joined through a third one count as joined as well.
    let third = h.add_point(10.0, 4.0);
    constrain(&mut h, "coincident", &[third, start2], None);
    let n = h.kinds().len();
    let snap = point_snap(SnapKind::EndPoint, end1, v(10.0, 4.0));
    bind_point(&mut h, third, &snap);
    assert_eq!(h.kinds().len(), n);
    // A suppressed constraint joins nothing.
    let lone = h.add_point(30.0, 30.0);
    let other = h.add_point(30.0, 30.0);
    constrain(&mut h, "coincident", &[lone, other], None);
    let cid = *h.sk().constraints.keys().last().unwrap();
    assert_eq!(coincident_cluster(h.sk(), lone), vec![lone, other]);
    h.s.document
        .edit_sketch(h.id, |sk| {
            sk.constraints.get_mut(&cid).unwrap().suppressed = true;
        })
        .unwrap();
    h.s.regenerate();
    assert_eq!(coincident_cluster(h.sk(), lone), vec![lone]);
    // Point on curve and midpoint go in once; an end point is on its curve.
    let base = h.add_line((30.0, 0.0), (50.0, 0.0));
    let (base_start, _) = h.sk().endpoints(base).unwrap();
    let p = h.add_point(40.0, 0.0);
    let mut on = Snap::free(v(40.0, 0.0));
    on.kind = Some(SnapKind::OnCurve);
    on.curves[0] = Some(base);
    bind_point(&mut h, p, &on);
    bind_point(&mut h, p, &on);
    let mut mid = Snap::free(v(40.0, 0.0));
    mid.kind = Some(SnapKind::Midpoint);
    mid.curves[0] = Some(base);
    bind_point(&mut h, p, &mid);
    bind_point(&mut h, p, &mid);
    let count =
        |h: &TestHost, want: &ConstraintKind| h.kinds().iter().filter(|k| *k == want).count();
    assert_eq!(count(&h, &ConstraintKind::PointOnCurve(p, base)), 1);
    assert_eq!(count(&h, &ConstraintKind::Midpoint(p, base)), 1);
    let before = h.kinds().len();
    bind_point(&mut h, base_start, &on);
    assert_eq!(h.kinds().len(), before, "an end point is on its own curve");
    // A point joined to one that is on the curve is on it too.
    let twin = h.add_point(40.0, 0.0);
    constrain(&mut h, "coincident", &[twin, p], None);
    let before = h.kinds().len();
    bind_point(&mut h, twin, &on);
    assert_eq!(h.kinds().len(), before);
}

#[test]
fn only_lines_within_the_angular_resolution_get_horizontal_or_vertical() {
    let mut h = TestHost::new();
    let r = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 0.0),
            b: v(10.0, 10.0 * 1e-10),
        },
        &[],
        &[],
    );
    assert!(
        h.kinds()
            .contains(&ConstraintKind::Horizontal(r.entities[0]))
    );
    let r = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 20.0),
            b: v(10.0, 20.0 + 10.0 * 1e-6),
        },
        &[],
        &[],
    );
    assert!(!h.kinds().iter().any(|k| matches!(
        k,
        ConstraintKind::Horizontal(l) | ConstraintKind::Vertical(l) if *l == r.entities[0]
    )));
}

#[test]
fn failed_commits_report_errors_without_panicking() {
    let mut h = TestHost::new();
    // A rectangle with a zero side is rejected by the command.
    let r = commit(
        &mut h,
        &Spec::Rect {
            a: v(0.0, 0.0),
            b: v(0.0, 5.0),
        },
        &[],
        &[],
        &CommitOpts::default(),
    );
    assert!(r.error.is_some());
    assert!(h.no_user_entities());
    let r = commit(
        &mut h,
        &Spec::Slot {
            a: v(1.0, 1.0),
            b: v(1.0, 1.0),
            width: 2.0,
            kind: SlotKind::CenterToCenter,
        },
        &[],
        &[],
        &CommitOpts::default(),
    );
    assert!(r.error.is_some());
}

#[test]
fn a_midpoint_line_binds_its_middle_and_end_and_takes_its_dimensions() {
    let mut h = TestHost::new();
    let q = h.add_point(40.0, 40.0);
    let spec = Spec::MidpointLine {
        mid: v(40.0, 40.0),
        end: v(60.0, 40.0),
    };
    let depth = h.undo_depth();
    let r = go(
        &mut h,
        &spec,
        &[
            point_snap(SnapKind::Point, q, v(40.0, 40.0)),
            free(v(60.0, 40.0)),
        ],
        &[lock(FieldId::Length, 40.0, "40")],
    );
    let line = r.entities[0];
    let (a, b) = h.sk().endpoints(line).unwrap();
    assert!(close(pos(&h, a), v(20.0, 40.0)) && close(pos(&h, b), v(60.0, 40.0)));
    let kinds = h.kinds();
    // The middle is a point of its own, tied to the line and to the point it
    // was clicked on; exactly horizontal, so Horizontal; the typed length.
    let middle = kinds
        .iter()
        .find_map(|k| match k {
            ConstraintKind::Midpoint(p, l) if *l == line => Some(*p),
            _ => None,
        })
        .expect("a Midpoint constraint");
    assert!(close(pos(&h, middle), v(40.0, 40.0)));
    assert!(
        kinds.contains(&ConstraintKind::Coincident(middle, q))
            || kinds.contains(&ConstraintKind::Coincident(q, middle)),
        "{kinds:?}"
    );
    assert!(kinds.contains(&ConstraintKind::Horizontal(line)));
    assert!(kinds.contains(&ConstraintKind::Length(line, 40.0)));
    h.assert_healthy();
    // The whole line and its middle are one undo step; the chain end the
    // result reports belongs to chains only.
    assert_eq!(h.undo_depth(), depth + 1);
    assert!(r.end_point.is_none() && r.start_point.is_none());
    // A construction midpoint line is construction geometry.
    let opts = CommitOpts {
        construction: true,
        chain: None,
        ..Default::default()
    };
    let r = commit(
        &mut h,
        &Spec::MidpointLine {
            mid: v(0.0, -30.0),
            end: v(10.0, -20.0),
        },
        &[],
        &[],
        &opts,
    );
    assert!(r.error.is_none());
    assert!(h.sk().is_construction(r.entities[0]));
}

#[test]
fn a_control_point_spline_is_made_with_the_degree_and_binds_its_points() {
    let mut h = TestHost::new();
    let q = h.add_point(40.0, 60.0);
    let pts = vec![
        v(0.0, 0.0),
        v(20.0, 40.0),
        v(40.0, 60.0),
        v(60.0, 40.0),
        v(80.0, 0.0),
    ];
    for degree in [3usize, 5] {
        let r = go(
            &mut h,
            &Spec::Spline {
                points: pts.clone(),
                control: Some(degree),
                closed: false,
            },
            &[
                free(pts[0]),
                free(pts[1]),
                point_snap(SnapKind::Point, q, pts[2]),
            ],
            &[],
        );
        let Some(Entity::Spline {
            points,
            degree: made,
            fit,
            ..
        }) = h.sk().entities.get(&r.entities[0])
        else {
            panic!("no spline")
        };
        assert!(!fit, "control point spline");
        // Five points allow degree 4 at most.
        assert_eq!(*made, degree.min(4));
        assert_eq!(points.len(), 5);
        assert!(
            h.kinds()
                .contains(&ConstraintKind::Coincident(points[2], q)),
            "{:?}",
            h.kinds()
        );
    }
}

#[test]
fn chain_commits_report_where_they_start_and_end() {
    let mut h = TestHost::new();
    let r = go(
        &mut h,
        &Spec::Line {
            a: v(0.0, 0.0),
            b: v(10.0, 5.0),
        },
        &[],
        &[],
    );
    let (s, e) = h.sk().endpoints(r.entities[0]).unwrap();
    assert_eq!((r.start_point, r.end_point), (Some(s), Some(e)));
    // A tangent arc continues the chain from its free end.
    let end = e;
    let curve = r.entities[0];
    let snaps = [
        point_snap(SnapKind::EndPoint, end, v(10.0, 5.0)),
        free(v(20.0, 25.0)),
    ];
    let spec = Spec::TangentArc {
        start: v(10.0, 5.0),
        tangent: (v(10.0, 5.0)).normalize(),
        end: v(20.0, 25.0),
    };
    let r = go(&mut h, &spec, &snaps, &[]);
    let arc = r.entities[0];
    let (_, free_end) = h.sk().endpoints(arc).unwrap();
    let reported = r.end_point.expect("the free end of the arc");
    assert!(
        close(pos(&h, reported), v(20.0, 25.0)),
        "{reported:?} {free_end:?}"
    );
    assert!(h.kinds().contains(&ConstraintKind::Tangent(curve, arc)));
}

/// Positions that went through the solver are good to a micrometre.
fn close(a: Vec2, b: Vec2) -> bool {
    (a - b).length() < 1e-6
}
