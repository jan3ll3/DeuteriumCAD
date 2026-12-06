//! Tests of cut, copy and paste between sketches ([`Fragment`]).

use super::*;
use crate::constraint::ConstraintKind as K;
use crate::solver::{SolveStatus, degrees_of_freedom, solve};

fn tol() -> Tolerance {
    Tolerance::default()
}

fn v(x: f64, y: f64) -> Vec2 {
    Vec2::new(x, y)
}

fn pos(sk: &Sketch, id: EntityId) -> Vec2 {
    sk.point(id).unwrap()
}

fn ends(sk: &Sketch, id: EntityId) -> (Vec2, Vec2) {
    let (s, e) = sk.endpoints(id).unwrap();
    (pos(sk, s), pos(sk, e))
}

fn same(a: Vec2, b: Vec2) -> bool {
    tol().pt2_eq(a, b)
}

fn kinds(sk: &Sketch) -> Vec<K> {
    sk.constraints.values().map(|c| c.kind.clone()).collect()
}

fn count(sk: &Sketch, pred: impl Fn(&K) -> bool) -> usize {
    sk.constraints.values().filter(|c| pred(&c.kind)).count()
}

/// The solver is satisfied and has nothing to move: pasted geometry must be
/// placed exactly.
fn assert_stable(sk: &Sketch) {
    let mut solved = sk.clone();
    let r = solve(&mut solved);
    assert_eq!(r.status, SolveStatus::Ok, "{r:?}");
    for (id, p) in sk.points() {
        let q = solved.point(id).unwrap();
        assert!(
            p.distance(q) < 1e-6,
            "point {id:?} moved from {p:?} to {q:?}"
        );
    }
}

/// A 30 x 20 rectangle at (10, 5) with its corners fixed by length
/// dimensions and its first corner fixed; returns the sketch and the lines.
fn rectangle() -> (Sketch, [EntityId; 4]) {
    let mut sk = Sketch::new();
    let l = sk.add_rectangle(v(10.0, 5.0), v(40.0, 25.0));
    sk.add_constraint(K::Length(l[0], 30.0));
    sk.add_constraint(K::Length(l[1], 20.0));
    let (p0, _) = sk.endpoints(l[0]).unwrap();
    sk.add_constraint(K::Fix(p0));
    (sk, l)
}

fn all(sk: &Sketch) -> Vec<EntityId> {
    sk.entities.keys().copied().collect()
}

#[test]
fn a_rectangle_is_copied_with_its_constraints_and_pasted_into_another_sketch() {
    let (sk, lines) = rectangle();
    let frag = Fragment::copy_from(&sk, &lines, &tol()).unwrap();
    // Four lines sharing four corners; the horizontal/vertical constraints
    // and both lengths came along, the fix constraint stayed behind.
    let n = frag.counts();
    assert_eq!((n.lines, n.entities(), n.dimensions), (4, 4, 2), "{n:?}");
    assert_eq!(
        frag.sketch.points().count(),
        4,
        "shared corners stay shared"
    );
    assert_eq!(n.constraints, 6);
    assert!(
        !kinds(&frag.sketch).iter().any(|k| matches!(k, K::Fix(..))),
        "{:?}",
        kinds(&frag.sketch)
    );
    assert!(
        frag.notes.iter().any(|m| m.contains("fix")),
        "the fix constraint is reported: {:?}",
        frag.notes
    );
    assert_eq!(frag.size(), Some(v(30.0, 20.0)));
    assert_eq!(frag.center(), Some(v(25.0, 15.0)));
    assert_eq!(frag.bounds(), Some((v(10.0, 5.0), v(40.0, 25.0))));
    // Every entity and constraint knows where it came from.
    assert_eq!(frag.sources.len(), 8, "four lines and four points");
    assert_eq!(frag.constraint_sources.len(), 6);
    for (copy, from) in &frag.sources {
        assert!(frag.sketch.entities.contains_key(copy) && sk.entities.contains_key(from));
    }

    // Paste into a sketch of its own, moved by (100, 50).
    let mut target = Sketch::new();
    let r = frag
        .paste_into(&mut target, v(100.0, 50.0), &tol())
        .unwrap();
    assert_eq!(r.copies.len(), 4);
    assert_eq!(r.report.created, r.copies);
    assert_eq!(r.constraint_mapping.len(), 6);
    assert_eq!(r.report.added_constraints.len(), 6);
    let b = target.bbox();
    assert!(
        same(b.min, v(110.0, 55.0)) && same(b.max, v(140.0, 75.0)),
        "{b:?}"
    );
    assert_eq!(
        (
            count(&target, |k| matches!(k, K::Horizontal(_))),
            count(&target, |k| matches!(k, K::Vertical(_))),
            count(
                &target,
                |k| matches!(k, K::Length(_, d) if (*d - 30.0).abs() < 1e-9)
            ),
            count(
                &target,
                |k| matches!(k, K::Length(_, d) if (*d - 20.0).abs() < 1e-9)
            ),
            count(&target, |k| matches!(k, K::Fix(_))),
        ),
        (2, 2, 1, 1, 0)
    );
    // The copies refer to the new entities only.
    for c in target.constraints.values() {
        for r in c.kind.references() {
            assert!(target.entities.contains_key(&r), "{:?}", c.kind);
        }
    }
    // Never a fix: the pasted rectangle is free to move (two degrees of
    // freedom, the position), where the original was pinned.
    assert_eq!(degrees_of_freedom(&target), 2);
    assert_eq!(degrees_of_freedom(&sk), 0);
    assert_stable(&target);
    // The mapping relates fragment entities to the new ones.
    for (from, new) in &r.mapping {
        assert!(frag.sketch.entities.contains_key(from) && target.entities.contains_key(new));
    }
    assert_eq!(r.mapping.len(), 8);
}

#[test]
fn dimensions_keep_their_values_and_their_driven_and_suppressed_flags() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(30.0, 0.0));
    let b = sk.add_line(v(0.0, 10.0), v(25.0, 10.0));
    let c = sk.add_circle(v(60.0, 0.0), 7.5);
    let len = sk.add_constraint(K::Length(a, 30.0));
    let measured = sk.add_driven_dimension(K::Length(b, 0.0)).unwrap();
    let rad = sk.add_constraint(K::Radius(c, 7.5));
    sk.add_constraint(K::Diameter(c, 15.0));
    sk.constraints[&rad].suppressed = true;
    let frag = Fragment::copy_from(&sk, &[a, b, c], &tol()).unwrap();
    assert_eq!(frag.counts().dimensions, 4);
    let mut target = Sketch::new();
    let r = frag.paste_into(&mut target, v(0.0, -40.0), &tol()).unwrap();
    // Which pasted dimension came from which: through the tables.
    let from_source = |src: crate::constraint::ConstraintId| {
        let in_frag = frag
            .constraint_sources
            .iter()
            .find(|(_, s)| *s == src)
            .map(|(f, _)| *f)
            .unwrap();
        r.constraint_mapping
            .iter()
            .find(|(f, _)| *f == in_frag)
            .map(|(_, n)| *n)
            .unwrap()
    };
    assert_eq!(
        target.constraints[&from_source(len)].kind.value(),
        Some(30.0)
    );
    assert!(!target.constraints[&from_source(len)].driven);
    let m = &target.constraints[&from_source(measured)];
    assert!(m.driven, "a driven dimension stays a reference dimension");
    assert_eq!(m.kind.value(), Some(25.0), "and keeps its measurement");
    assert!(target.constraints[&from_source(rad)].suppressed);
    assert_eq!(
        target.constraints[&from_source(rad)].kind.value(),
        Some(7.5)
    );
}

#[test]
fn constraints_that_reach_outside_the_selection_stay_behind() {
    let mut sk = Sketch::new();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let b = sk.add_line(v(10.0, 0.0), v(10.0, 10.0));
    let c = sk.add_line(v(10.0, 10.0), v(0.0, 10.0));
    let (_, a1) = sk.endpoints(a).unwrap();
    let (b0, b1) = sk.endpoints(b).unwrap();
    let (c0, _) = sk.endpoints(c).unwrap();
    sk.add_constraint(K::Coincident(a1, b0)); // inside {a, b}
    sk.add_constraint(K::Coincident(b1, c0)); // reaches c
    sk.add_constraint(K::Horizontal(a));
    sk.add_constraint(K::Vertical(b));
    sk.add_constraint(K::Horizontal(c)); // c is not copied
    sk.add_constraint(K::Perpendicular(a, b));
    sk.add_constraint(K::Parallel(a, c));
    sk.add_constraint(K::Distance(a1, c0, 14.0)); // a dimension to c
    let frag = Fragment::copy_from(&sk, &[a, b], &tol()).unwrap();
    let got = kinds(&frag.sketch);
    assert_eq!(got.len(), 4, "{got:?}");
    assert_eq!(count(&frag.sketch, |k| matches!(k, K::Coincident(..))), 1);
    assert_eq!(count(&frag.sketch, |k| matches!(k, K::Horizontal(_))), 1);
    assert_eq!(count(&frag.sketch, |k| matches!(k, K::Vertical(_))), 1);
    assert_eq!(
        count(&frag.sketch, |k| matches!(k, K::Perpendicular(..))),
        1
    );
    assert_eq!(frag.counts().dimensions, 0);
    // Two lines copied: three points (the corner is shared by the
    // coincident constraint, not by sharing, so four points).
    assert_eq!(frag.sketch.points().count(), 4);
}

#[test]
fn every_kind_of_entity_is_copied_with_its_flags() {
    let mut sk = Sketch::new();
    sk.add_line(v(0.0, 0.0), v(10.0, 5.0));
    let circle = sk.add_circle(v(30.0, 0.0), 4.0);
    sk.add_arc(v(50.0, 0.0), v(55.0, 0.0), v(50.0, 5.0));
    let ec = sk.add_point(v(70.0, 0.0));
    let em = sk.add_point(v(78.0, 6.0));
    sk.add_ellipse_on(ec, em, 3.0);
    sk.add_spline(
        &[v(0.0, 20.0), v(5.0, 30.0), v(10.0, 20.0), v(15.0, 30.0)],
        false,
    );
    let fit_points: Vec<_> = [v(30.0, 20.0), v(35.0, 30.0), v(40.0, 20.0), v(45.0, 28.0)]
        .iter()
        .map(|p| sk.add_point(*p))
        .collect();
    sk.add_spline_on(fit_points, true, true);
    let lone = sk.add_point(v(90.0, 90.0));
    sk.set_construction(circle, true);
    sk.set_construction(lone, true);
    let frag = Fragment::copy_from(&sk, &all(&sk), &tol()).unwrap();
    let n = frag.counts();
    assert_eq!(
        (n.points, n.lines, n.circles, n.arcs, n.ellipses, n.splines),
        (1, 1, 1, 1, 1, 2),
        "{n:?}"
    );
    assert_eq!(n.construction, 2, "the construction flags are copied");
    assert_eq!(frag.top_level().len(), 7);

    // Into an empty sketch, where the new ids are the very numbers the
    // fragment's entities have: nothing may be taken for "reused".
    let mut target = Sketch::new();
    let off = v(-100.0, 200.0);
    let r = frag.paste_into(&mut target, off, &tol()).unwrap();
    assert_eq!(r.copies.len(), 7);
    assert_eq!(
        r.report.created, r.copies,
        "the lone point is reported as created"
    );
    assert_eq!(r.mapping.len(), frag.sources.len());
    // Every point moved by the offset and every other property is intact.
    let moved: Vec<Vec2> = target.points().map(|(_, p)| p - off).collect();
    for (_, p) in sk.points() {
        assert!(moved.iter().any(|q| same(*q, p)), "{p:?} was not copied");
    }
    let find = |sk: &Sketch, f: &dyn Fn(&Entity) -> bool| {
        sk.entities
            .iter()
            .find(|(_, e)| f(e))
            .map(|(i, e)| (*i, e.clone()))
    };
    let (cid, c) = find(&target, &|e| matches!(e, Entity::Circle { .. })).unwrap();
    assert!(matches!(c, Entity::Circle { radius, .. } if (radius - 4.0).abs() < 1e-12));
    assert!(target.is_construction(cid));
    let (_, e) = find(&target, &|e| matches!(e, Entity::Ellipse { .. })).unwrap();
    let Entity::Ellipse {
        center,
        major,
        minor,
    } = e
    else {
        unreachable!()
    };
    assert!((minor - 3.0).abs() < 1e-12);
    assert!(same(pos(&target, center), v(70.0, 0.0) + off));
    assert!(same(pos(&target, major), v(78.0, 6.0) + off));
    let splines: Vec<_> = target
        .entities
        .values()
        .filter_map(|e| match e {
            Entity::Spline {
                closed,
                fit,
                degree,
                points,
                ..
            } => Some((*closed, *fit, *degree, points.len())),
            _ => None,
        })
        .collect();
    assert!(splines.contains(&(false, false, 3, 4)), "{splines:?}");
    assert!(splines.contains(&(true, true, 3, 4)), "{splines:?}");
    // The lone point is the one copy that is a point and no curve uses.
    let used: Vec<EntityId> = target
        .curves()
        .flat_map(|c| target.entities[&c].points())
        .collect();
    let lone_copy = r
        .copies
        .iter()
        .copied()
        .find(|c| matches!(target.entities[c], Entity::Point { .. }))
        .expect("a lone point among the copies");
    assert!(!used.contains(&lone_copy));
    assert!(same(pos(&target, lone_copy), v(90.0, 90.0) + off));
    assert!(target.is_construction(lone_copy), "construction stays so");
    assert_stable(&target);
}

#[test]
fn pasting_twice_makes_independent_copies_and_into_the_source_sketch_works() {
    let (mut sk, lines) = rectangle();
    let before = sk.entities.len();
    let frag = Fragment::copy_from(&sk, &lines, &tol()).unwrap();
    let r1 = frag.paste_into(&mut sk, v(0.0, 0.0), &tol()).unwrap();
    let r2 = frag.paste_into(&mut sk, v(60.0, 0.0), &tol()).unwrap();
    assert_eq!(sk.entities.len(), before + 16);
    assert!(r1.copies.iter().all(|c| !r2.copies.contains(c)));
    assert!(r1.copies.iter().all(|c| !lines.contains(c)));
    // Moving a point of the first copy does not touch the others: each has
    // its own points and constraints.
    let all_points: std::collections::HashSet<_> = r1
        .mapping
        .iter()
        .chain(&r2.mapping)
        .map(|(_, n)| *n)
        .collect();
    assert_eq!(
        all_points.len(),
        16,
        "no entity is shared between the copies"
    );
    assert_eq!(
        count(&sk, |k| matches!(k, K::Fix(_))),
        1,
        "only the original is pinned"
    );
    assert_eq!(count(&sk, |k| matches!(k, K::Length(..))), 6);
    let (a, b) = ends(&sk, r2.copies[0]);
    assert!(
        same(a, v(70.0, 5.0)) && same(b, v(100.0, 5.0)),
        "{a:?} {b:?}"
    );
    // A copy that lies on its source needs no tie to it.
    assert_stable(&sk);
}

#[test]
fn a_failed_paste_leaves_the_sketch_as_it_was() {
    let (sk, lines) = rectangle();
    let mut frag = Fragment::copy_from(&sk, &lines, &tol()).unwrap();
    // A fragment with a hole in it (as a damaged file or a foreign clipboard
    // could bring): a line whose end point is missing.
    let victim = frag.sketch.points().last().map(|(id, _)| id).unwrap();
    frag.sketch.entities.shift_remove(&victim);
    let mut target = Sketch::new();
    target.add_line(v(0.0, 0.0), v(1.0, 1.0));
    let before = target.clone();
    assert!(frag.paste_into(&mut target, v(1.0, 1.0), &tol()).is_err());
    assert_eq!(target, before, "nothing was pasted");
    // A non-finite offset is refused too.
    let good = Fragment::copy_from(&sk, &lines, &tol()).unwrap();
    assert!(
        good.paste_into(&mut target, v(f64::NAN, 0.0), &tol())
            .is_err()
    );
    assert!(
        good.paste_into(&mut target, v(f64::INFINITY, 0.0), &tol())
            .is_err()
    );
    assert_eq!(target, before);
    // An empty fragment cannot be pasted.
    let empty = Fragment {
        sketch: Sketch::new(),
        sources: vec![],
        constraint_sources: vec![],
        notes: vec![],
        text_sources: vec![],
    };
    assert!(empty.is_empty());
    assert!(empty.paste_into(&mut target, v(0.0, 0.0), &tol()).is_err());
    assert_eq!(empty.center(), None);
    assert_eq!(empty.bounds(), None);
}

#[test]
fn the_origin_and_empty_or_unknown_selections_are_refused() {
    let mut sk = Sketch::with_origin();
    let a = sk.add_line(v(0.0, 0.0), v(10.0, 0.0));
    let err = Fragment::copy_from(&sk, &[Sketch::ORIGIN], &tol()).unwrap_err();
    assert!(err.to_string().contains("origin"), "{err}");
    let err = Fragment::copy_from(&sk, &[], &tol()).unwrap_err();
    assert!(err.to_string().contains("no entities"), "{err}");
    assert!(matches!(
        Fragment::copy_from(&sk, &[EntityId(9999)], &tol()),
        Err(ModifyError::UnknownEntity(_))
    ));
    // Next to other geometry the origin is simply left out.
    let frag = Fragment::copy_from(&sk, &[Sketch::ORIGIN, a], &tol()).unwrap();
    assert_eq!(frag.counts().entities(), 1);
    assert!(!frag.sketch.entities.contains_key(&Sketch::ORIGIN));
    // Everything selected (Ctrl+A) copies everything but the origin.
    let all_ids = all(&sk);
    let frag = Fragment::copy_from(&sk, &all_ids, &tol()).unwrap();
    assert_eq!(frag.counts().entities(), 1);
}

#[test]
fn reference_geometry_is_copied_as_ordinary_geometry() {
    let mut sk = Sketch::with_origin();
    let p = sk.add_reference_point(v(5.0, 5.0));
    let frag = Fragment::copy_from(&sk, &[p], &tol()).unwrap();
    let mut target = Sketch::with_origin();
    let r = frag.paste_into(&mut target, v(1.0, 0.0), &tol()).unwrap();
    assert_eq!(r.copies.len(), 1);
    let new = r.copies[0];
    assert!(!target.is_reference(new), "a pasted copy is not pinned");
    assert!(same(pos(&target, new), v(6.0, 5.0)));
}

#[test]
fn the_fragment_describes_itself() {
    let (sk, lines) = rectangle();
    let frag = Fragment::copy_from(&sk, &lines[..2], &tol()).unwrap();
    let n = frag.counts();
    assert_eq!((n.lines, n.entities()), (2, 2));
    assert_eq!(frag.top_level().len(), 2);
    assert!(!frag.is_empty());
    // A lone point is a point, even when it is the end of an unselected line.
    let (s, _) = sk.endpoints(lines[0]).unwrap();
    let frag = Fragment::copy_from(&sk, &[s], &tol()).unwrap();
    assert_eq!(frag.counts().points, 1);
    assert_eq!(frag.counts().lines, 0);
    assert_eq!(frag.center(), Some(v(10.0, 5.0)));
    assert_eq!(frag.size(), Some(v(0.0, 0.0)));
}

#[test]
fn ellipses_are_copied_by_move_copy_mirror_and_patterns_too() {
    use crate::modify::{Motion, MoveOptions, RectangularPattern};
    use crate::modify::{mirror, move_copy, pattern_rectangular};
    let mut sk = Sketch::new();
    let c = sk.add_point(v(20.0, 10.0));
    let m = sk.add_point(v(30.0, 10.0));
    let ellipse = sk.add_ellipse_on(c, m, 4.0);
    sk.add_constraint(K::HorizontalPoints(c, m));
    let axis = sk.add_line(v(0.0, -50.0), v(0.0, 50.0));
    // Move/Copy.
    let mut moved = sk.clone();
    let opts = MoveOptions {
        motion: Motion::Translate(v(0.0, 30.0)),
        copy: true,
    };
    let r = move_copy(&mut moved, &[ellipse], &opts, &tol()).unwrap();
    let Entity::Ellipse {
        center,
        major,
        minor,
    } = moved.entities[&r.copies[0]].clone()
    else {
        panic!("the copy is an ellipse");
    };
    assert!(same(pos(&moved, center), v(20.0, 40.0)));
    assert!(same(pos(&moved, major), v(30.0, 40.0)));
    assert!((minor - 4.0).abs() < 1e-12);
    assert_stable(&moved);
    // Mirror about the line x = 0.
    let mut mirrored = sk.clone();
    let r = mirror(&mut mirrored, &[ellipse], axis, &tol()).unwrap();
    let Entity::Ellipse { center, major, .. } = mirrored.entities[&r.copies[0][0]].clone() else {
        panic!("the mirror image is an ellipse");
    };
    assert!(same(pos(&mirrored, center), v(-20.0, 10.0)));
    assert!(same(pos(&mirrored, major), v(-30.0, 10.0)));
    // A pattern.
    let mut patterned = sk.clone();
    let pattern = RectangularPattern::line(v(1.0, 0.0), 3, 15.0);
    let r = pattern_rectangular(&mut patterned, &[ellipse], &pattern, &tol()).unwrap();
    assert_eq!(r.copies.len(), 2);
    let ellipses = patterned
        .entities
        .values()
        .filter(|e| matches!(e, Entity::Ellipse { .. }))
        .count();
    assert_eq!(ellipses, 3);
}
