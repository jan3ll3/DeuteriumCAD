//! Spline edits: open or close a spline, insert a fit or control point,
//! turn the tangent handle of a fit point on or off, change the degree of a
//! control point spline and convert between fit point and control point
//! splines.

use super::free::{self, FitPoint, Free, Origin};
use super::{Edit, ModifyError, ModifyReport, ModifyResult};
use crate::constraint::ConstraintKind;
use crate::entity::{Entity, EntityId, Sketch};
use cad_geom::{Curve2, Nurbs};
use cad_math::{Point2, Vec2};

fn spline_parts(sk: &Sketch, id: EntityId) -> ModifyResult<(Vec<EntityId>, bool, bool)> {
    match sk.entities.get(&id) {
        Some(Entity::Spline {
            points,
            closed,
            fit,
            ..
        }) => Ok((points.clone(), *closed, *fit)),
        Some(other) => Err(ModifyError::Unsupported(format!(
            "entity {} is a {}, not a spline",
            id.0,
            other.kind_name().to_lowercase()
        ))),
        None => Err(ModifyError::UnknownEntity(id)),
    }
}

fn nurbs(sk: &Sketch, id: EntityId) -> ModifyResult<Nurbs> {
    match sk.curve(id).map(|g| g.curve) {
        Some(Curve2::BSpline(n)) => Ok(n),
        _ => Err(ModifyError::Invalid(format!(
            "spline {} has no curve (too few points?)",
            id.0
        ))),
    }
}

fn p3(p: Point2) -> cad_math::Point3 {
    cad_math::Point3::new(p.x, p.y, 0.0)
}

/// Opens or closes a spline. A closed fit point spline runs smoothly
/// through its first point; a closed control point spline returns to it.
pub fn set_spline_closed(
    sk: &mut Sketch,
    id: EntityId,
    closed: bool,
) -> ModifyResult<ModifyReport> {
    let (points, was, _) = spline_parts(sk, id)?;
    let mut report = ModifyReport::default();
    if was == closed {
        return Ok(report);
    }
    if closed && points.len() < 3 {
        return Err(ModifyError::Invalid(
            "a closed spline needs at least three points".into(),
        ));
    }
    if let Some(Entity::Spline {
        closed: c, knots, ..
    }) = sk.entities.get_mut(&id)
    {
        *c = closed;
        // Stored knots belong to the open (or closed) control polygon.
        *knots = None;
    }
    report.modified.push(id);
    Ok(report)
}

/// The fit (or control) point index of `point` in spline `id`.
pub fn spline_point_index(sk: &Sketch, id: EntityId, point: EntityId) -> Option<usize> {
    match sk.entities.get(&id)? {
        Entity::Spline { points, .. } => points.iter().position(|&p| p == point),
        _ => None,
    }
}

/// Inserts a point into a spline at the curve point nearest `at`. On a fit
/// point spline the new fit point sits on the curve between its neighbours
/// (the curve re-fits through it); on a control point spline a knot is
/// inserted, so the shape stays exactly the same and the control polygon
/// gains a point. Returns the report and the new point.
pub fn insert_spline_point(
    sk: &mut Sketch,
    id: EntityId,
    at: Point2,
) -> ModifyResult<(ModifyReport, EntityId)> {
    let (points, closed, fit) = spline_parts(sk, id)?;
    let n = nurbs(sk, id)?;
    let (u, foot) = n.closest_point(p3(at));
    let foot = Vec2::new(foot.x, foot.y);
    let mut report = ModifyReport::default();
    if fit {
        // The fit points lie on the curve: their parameters order them.
        let params: Vec<f64> = points
            .iter()
            .filter_map(|&p| sk.point(p).ok())
            .map(|q| n.closest_point(p3(q)).0)
            .collect();
        let mut idx = params.iter().take_while(|&&t| t <= u).count().max(1);
        if !closed {
            // Past the last fit point a closed spline runs on to the seam;
            // an open one ends there.
            idx = idx.min(points.len() - 1);
        }
        let new = sk.add_point(foot);
        if let Some(Entity::Spline {
            points,
            handles,
            curvature,
            ..
        }) = sk.entities.get_mut(&id)
        {
            points.insert(idx, new);
            for (i, _) in handles.iter_mut().chain(curvature.iter_mut()) {
                if *i >= idx {
                    *i += 1;
                }
            }
        }
        report.modified.push(id);
        return Ok((report, new));
    }
    if closed {
        return Err(ModifyError::Unsupported(
            "open the control point spline before inserting a control point".into(),
        ));
    }
    let mut m = n.clone();
    let p = m.degree;
    let k = cad_geom::nurbs::find_span(m.ctrl.len() - 1, p, u, &m.knots);
    if m.insert_knot(u, 1) == 0 {
        return Err(ModifyError::Invalid(
            "the point is at an end or a full knot of the spline".into(),
        ));
    }
    // After inserting at span k the control points k-p+1..=k are new; the
    // point entity for index k is the new one, later ones shift by one.
    let new = sk.add_point(Vec2::new(m.ctrl[k].x, m.ctrl[k].y) / m.ctrl[k].w);
    let mut ids = points.clone();
    ids.insert(k, new);
    for (i, &pid) in ids.iter().enumerate() {
        let c = m.ctrl[i];
        sk.set_point(pid, Vec2::new(c.x, c.y) / c.w);
    }
    if let Some(Entity::Spline {
        points,
        knots,
        degree,
        ..
    }) = sk.entities.get_mut(&id)
    {
        *points = ids;
        *degree = p;
        *knots = Some(m.knots.clone());
    }
    report.modified.push(id);
    Ok((report, new))
}

/// Turns the tangent handle of fit point `index` on or off. An active
/// handle is a construction line centred on the fit point (a Midpoint
/// constraint holds it there), along the curve's tangent and `length` long
/// (a fifth of the chord length by default); the curve's tangent at the
/// point follows the line. Returns the report and, when turned on, the line.
pub fn set_spline_handle(
    sk: &mut Sketch,
    id: EntityId,
    index: usize,
    active: bool,
    length: Option<f64>,
) -> ModifyResult<(ModifyReport, Option<EntityId>)> {
    let (points, _, fit) = spline_parts(sk, id)?;
    if !fit {
        return Err(ModifyError::Unsupported(
            "tangent handles belong to fit point splines".into(),
        ));
    }
    let Some(&pid) = points.get(index) else {
        return Err(ModifyError::Invalid(format!(
            "the spline has no fit point {index}"
        )));
    };
    let existing = match sk.entities.get(&id) {
        Some(Entity::Spline { handles, .. }) => {
            handles.iter().find(|(i, _)| *i == index).map(|(_, l)| *l)
        }
        _ => None,
    };
    let mut report = ModifyReport::default();
    if !active {
        // A curvature handle needs the tangent handle: it goes first.
        if sk.curvature_handle(id, index).is_some() {
            let (r, _) = set_spline_curvature_handle(sk, id, index, false, None)?;
            report.removed.extend(r.removed);
        }
        if let Some(line) = existing {
            if let Some(Entity::Spline { handles, .. }) = sk.entities.get_mut(&id) {
                handles.retain(|(i, _)| *i != index);
            }
            sk.remove_entity(line);
            report.removed.push(line);
            report.modified.push(id);
        }
        return Ok((report, None));
    }
    if let Some(line) = existing.filter(|l| sk.entities.contains_key(l)) {
        return Ok((report, Some(line)));
    }
    let n = nurbs(sk, id)?;
    let at = sk.point(pid).map_err(|_| ModifyError::UnknownEntity(pid))?;
    let (u, _) = n.closest_point(p3(at));
    let d = n.deriv(u);
    let dir = Vec2::new(d.x, d.y)
        .try_normalize()
        .ok_or_else(|| ModifyError::Invalid("the spline has no tangent there".into()))?;
    let pts: Vec<Point2> = points.iter().filter_map(|&p| sk.point(p).ok()).collect();
    let chord: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    let len = length.unwrap_or(chord / 5.0);
    if !len.is_finite() || len <= 0.0 {
        return Err(ModifyError::Invalid("the handle needs a length".into()));
    }
    let line = sk.add_line(at - dir * (len / 2.0), at + dir * (len / 2.0));
    sk.set_construction(line, true);
    let c = sk.add_constraint(ConstraintKind::Midpoint(pid, line));
    if let Some(Entity::Spline { handles, .. }) = sk.entities.get_mut(&id) {
        handles.retain(|(i, _)| *i != index);
        handles.push((index, line));
    }
    report.created.push(line);
    report.added_constraints.push(c);
    report.modified.push(id);
    Ok((report, Some(line)))
}

/// Turns the curvature handle of fit point `index` on or off (the
/// Activate / Deactivate Curvature Handle). An active curvature handle is a
/// construction arc that ends on the fit point and is held tangent to the
/// point's tangent handle (which is activated with it); the curve's
/// curvature at the point is the arc's: one over its radius, bending
/// towards its centre. Dragging the arc's centre or end, or dimensioning
/// its radius, changes the curvature. The arc starts with the curve's
/// curvature there (`radius` overrides it; a straight stretch gets a radius
/// of the chord length), between a hundredth and ten times the chord
/// length. Returns the report and, when turned on, the arc.
pub fn set_spline_curvature_handle(
    sk: &mut Sketch,
    id: EntityId,
    index: usize,
    active: bool,
    radius: Option<f64>,
) -> ModifyResult<(ModifyReport, Option<EntityId>)> {
    let (points, _, fit) = spline_parts(sk, id)?;
    if !fit {
        return Err(ModifyError::Unsupported(
            "curvature handles belong to fit point splines".into(),
        ));
    }
    let Some(&pid) = points.get(index) else {
        return Err(ModifyError::Invalid(format!(
            "the spline has no fit point {index}"
        )));
    };
    let existing = sk.curvature_handle(id, index);
    let mut report = ModifyReport::default();
    if !active {
        if let Some(Entity::Spline { curvature, .. }) = sk.entities.get_mut(&id) {
            curvature.retain(|(i, _)| *i != index);
        }
        if let Some(arc) = existing {
            sk.remove_entity(arc);
            report.removed.push(arc);
            report.modified.push(id);
        }
        return Ok((report, None));
    }
    if let Some(arc) = existing {
        return Ok((report, Some(arc)));
    }
    if let Some(r) = radius
        && !(r.is_finite() && r > 0.0)
    {
        return Err(ModifyError::Invalid(
            "the curvature handle needs a positive radius".into(),
        ));
    }
    // The curve as it is: its tangent and curvature at the point.
    let n = nurbs(sk, id)?;
    let at = sk.point(pid).map_err(|_| ModifyError::UnknownEntity(pid))?;
    let (u, _) = n.closest_point(p3(at));
    let d = n.deriv(u);
    let t = Vec2::new(d.x, d.y)
        .try_normalize()
        .ok_or_else(|| ModifyError::Invalid("the spline has no tangent there".into()))?;
    let k = n.curvature_2d(u);
    let pts: Vec<Point2> = points.iter().filter_map(|&p| sk.point(p).ok()).collect();
    let chord: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
    // The tangent handle comes with it.
    let (r1, line) = set_spline_handle(sk, id, index, true, None)?;
    let line = line.ok_or_else(|| ModifyError::Invalid("no tangent handle".into()))?;
    report.created.extend(r1.created);
    report.added_constraints.extend(r1.added_constraints);
    let r = radius.unwrap_or_else(|| {
        let r = if k.abs() > 1e-12 {
            1.0 / k.abs()
        } else {
            chord
        };
        r.clamp(chord / 100.0, chord * 10.0)
    });
    let side = if k < 0.0 { -1.0 } else { 1.0 };
    let c = at + t.perp() * (side * r);
    // The arc runs on from the point along the curve, as far as a default
    // tangent handle reaches (a quarter turn at most).
    let sweep = (chord / 5.0 / r).min(std::f64::consts::FRAC_PI_2);
    let a1 = (at - c).to_angle() + side * sweep;
    let e = c + Vec2::from_angle(a1) * r;
    let (cp, ep) = (sk.add_point(c), sk.add_point(e));
    let arc = sk.insert(if side > 0.0 {
        Entity::Arc {
            center: cp,
            start: pid,
            end: ep,
        }
    } else {
        Entity::Arc {
            center: cp,
            start: ep,
            end: pid,
        }
    });
    sk.set_construction(arc, true);
    let tc = sk.add_constraint(ConstraintKind::Tangent(line, arc));
    if let Some(Entity::Spline { curvature, .. }) = sk.entities.get_mut(&id) {
        curvature.retain(|(i, _)| *i != index);
        curvature.push((index, arc));
    }
    report.created.push(arc);
    report.added_constraints.push(tc);
    report.modified.push(id);
    Ok((report, Some(arc)))
}

/// Changes the degree of a control point spline (Change Spline
/// Degree). Raising it is exact: the curve keeps its shape and the control
/// polygon gains points (every knot gains multiplicity). Lowering it
/// removes points and approximates the curve (least squares with the end
/// points kept), so the shape can change; a spline whose degree was raised
/// comes back exactly. Control points that keep their place (the ends) keep
/// their constraints; the others are new points.
pub fn set_spline_degree(
    sk: &mut Sketch,
    id: EntityId,
    degree: usize,
    tol: &cad_math::Tolerance,
) -> ModifyResult<ModifyReport> {
    let (_, closed, fit) = spline_parts(sk, id)?;
    if fit {
        return Err(ModifyError::Unsupported(
            "Change Spline Degree applies to control point splines".into(),
        ));
    }
    if !(1..=5).contains(&degree) {
        return Err(ModifyError::Invalid(
            "the spline degree must be between 1 and 5".into(),
        ));
    }
    let n = nurbs(sk, id)?;
    if n.degree == degree {
        if let Some(Entity::Spline { degree: d, .. }) = sk.entities.get_mut(&id) {
            *d = degree;
        }
        return Ok(ModifyReport::default());
    }
    let mut m = n
        .with_degree(degree)
        .map_err(|e| ModifyError::NoSolution(format!("the degree cannot change: {e}")))?;
    m.reparam(0.0, 1.0);
    let mut ed = Edit::new(sk, *tol);
    write_control(&mut ed, id, &m, closed)?;
    Ok(ed.finish())
}

/// Rewrites spline `id` as the control point spline `n` (closed: its last
/// control point repeats the first and is not stored).
fn write_control(ed: &mut Edit, id: EntityId, n: &Nurbs, closed: bool) -> ModifyResult<()> {
    let f = Free::of(ed.sk, id).ok_or(ModifyError::UnknownEntity(id))??;
    let mut origin = Origin::of(ed.sk, &f);
    let count = if closed {
        n.ctrl.len() - 1
    } else {
        n.ctrl.len()
    };
    let ids: Vec<EntityId> = (0..count)
        .map(|i| {
            let p = n.point(i);
            origin.pool.point_at(ed, Vec2::new(p.x, p.y))
        })
        .collect();
    ed.sk.entities.insert(
        id,
        Entity::Spline {
            points: ids,
            degree: n.degree,
            closed,
            fit: false,
            handles: Vec::new(),
            curvature: Vec::new(),
            knots: free::stored_knots(n),
        },
    );
    ed.modified.push(id);
    origin.finish(ed, &[]);
    Ok(())
}

/// Converts a fit point spline into a control point spline or back
/// (`to_fit`). Fit to control is exact: the control points are those of the
/// curve that interpolates the fit points (tangent handles and tangent
/// constraints go; the curve's end points keep their constraints). Control
/// to fit puts fit points on the curve (one per control point, more where
/// the fit point spline through them would stray from the curve by more
/// than a ten-thousandth of its size), so the shape is kept closely but not
/// exactly; a closed control point spline, which has a corner where it
/// closes, becomes a smooth closed fit point spline.
pub fn convert_spline(
    sk: &mut Sketch,
    id: EntityId,
    to_fit: bool,
    tol: &cad_math::Tolerance,
) -> ModifyResult<ModifyReport> {
    let (_, closed, fit) = spline_parts(sk, id)?;
    if fit == to_fit {
        return Ok(ModifyReport::default());
    }
    let mut n = nurbs(sk, id)?;
    n.reparam(0.0, 1.0);
    let mut ed = Edit::new(sk, *tol);
    if !to_fit {
        // Tangent constraints act on fit point splines only.
        ed.sk
            .constraints
            .retain(|_, c| !matches!(c.kind, ConstraintKind::Tangent(a, b) if a == id || b == id));
        write_control(&mut ed, id, &n, closed)?;
        return Ok(ed.finish());
    }
    let mut params = cad_geom::nurbs_edit::greville(n.degree, &n.knots);
    if closed {
        params.pop();
    }
    let pts: Vec<FitPoint> = params
        .iter()
        .map(|&t| {
            let p = n.eval(t);
            FitPoint::free(t, Vec2::new(p.x, p.y))
        })
        .collect();
    let target = |t: f64| {
        let t = if t > 1.0 { t - 1.0 } else { t };
        let p = n.eval(t);
        Vec2::new(p.x, p.y)
    };
    let b = n.bbox();
    let size = (b.max - b.min).length();
    let pts = free::refine_fit(
        &target,
        pts,
        closed.then_some(1.0),
        3,
        free::fit_tolerance(size, tol),
    );
    let f = Free::of(ed.sk, id).ok_or(ModifyError::UnknownEntity(id))??;
    let mut origin = Origin::of(ed.sk, &f);
    let ids: Vec<EntityId> = pts
        .iter()
        .map(|q| origin.pool.point_at(&mut ed, q.p))
        .collect();
    ed.sk.entities.insert(
        id,
        Entity::Spline {
            points: ids,
            degree: 3,
            closed,
            fit: true,
            handles: Vec::new(),
            curvature: Vec::new(),
            knots: None,
        },
    );
    ed.modified.push(id);
    origin.finish(&mut ed, &[]);
    Ok(ed.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(sk: &mut Sketch, fit: bool) -> EntityId {
        let pts = [
            Vec2::new(0.0, 0.0),
            Vec2::new(10.0, 6.0),
            Vec2::new(20.0, -2.0),
            Vec2::new(30.0, 5.0),
        ];
        let ids = pts.iter().map(|&p| sk.add_point(p)).collect();
        sk.add_spline_on(ids, false, fit)
    }

    fn sample(sk: &Sketch, id: EntityId) -> Vec<Point2> {
        let g = sk.curve(id).unwrap();
        (0..=40)
            .map(|i| {
                let t = g.interval.t0 + (g.interval.t1 - g.interval.t0) * i as f64 / 40.0;
                g.curve.eval(t)
            })
            .collect()
    }

    fn on_curve(sk: &Sketch, id: EntityId, p: Point2) -> f64 {
        let g = sk.curve(id).unwrap();
        g.curve.closest_point(p).1.distance(p)
    }

    #[test]
    fn inserting_a_control_point_keeps_the_shape() {
        let mut sk = Sketch::new();
        let s = wave(&mut sk, false);
        let before = sample(&sk, s);
        let (_, new) = insert_spline_point(&mut sk, s, Vec2::new(14.0, 1.0)).unwrap();
        let Entity::Spline { points, knots, .. } = &sk.entities[&s] else {
            unreachable!()
        };
        assert_eq!(points.len(), 5);
        assert!(points.contains(&new));
        assert!(knots.is_some());
        for p in before {
            assert!(on_curve(&sk, s, p) < 1e-9, "{p:?}");
        }
    }

    #[test]
    fn inserting_a_fit_point_puts_it_between_its_neighbours() {
        let mut sk = Sketch::new();
        let s = wave(&mut sk, true);
        let (_, new) = insert_spline_point(&mut sk, s, Vec2::new(15.0, 3.0)).unwrap();
        let Entity::Spline { points, .. } = &sk.entities[&s] else {
            unreachable!()
        };
        assert_eq!(points.len(), 5);
        assert_eq!(points[2], new);
        assert!(on_curve(&sk, s, sk.point(new).unwrap()) < 1e-9);
    }

    #[test]
    fn closing_and_opening_a_spline() {
        let mut sk = Sketch::new();
        let s = wave(&mut sk, true);
        set_spline_closed(&mut sk, s, true).unwrap();
        let g = sk.curve(s).unwrap();
        assert!(
            g.curve
                .eval(g.interval.t0)
                .distance(g.curve.eval(g.interval.t1))
                < 1e-9
        );
        set_spline_closed(&mut sk, s, false).unwrap();
        assert!(matches!(
            sk.entities[&s],
            Entity::Spline { closed: false, .. }
        ));
    }

    #[test]
    fn a_tangent_handle_steers_the_curve_and_goes_with_it() {
        let mut sk = Sketch::new();
        let s = wave(&mut sk, true);
        let (_, line) = set_spline_handle(&mut sk, s, 1, true, Some(4.0)).unwrap();
        let line = line.unwrap();
        assert!(sk.is_construction(line));
        // Turn the handle horizontal: the curve follows.
        let Entity::Line { start, end } = sk.entities[&line].clone() else {
            unreachable!()
        };
        let at = sk.point(sk.spline_points(s)[1]).unwrap();
        sk.set_point(start, at - Vec2::X * 2.0);
        sk.set_point(end, at + Vec2::X * 2.0);
        let g = sk.curve(s).unwrap();
        let Curve2::BSpline(n) = &g.curve else {
            unreachable!()
        };
        let (u, _) = n.closest_point(p3(at));
        let d = n.deriv(u);
        assert!(d.y.abs() < 1e-9 * d.x.abs().max(1.0), "{d:?}");
        // Off again: the line is gone.
        set_spline_handle(&mut sk, s, 1, false, None).unwrap();
        assert!(!sk.entities.contains_key(&line));
        // Deleting the spline takes an active handle with it.
        let (_, line) = set_spline_handle(&mut sk, s, 2, true, None).unwrap();
        sk.remove_entity(s);
        assert!(!sk.entities.contains_key(&line.unwrap()));
    }

    #[test]
    fn a_spline_ending_on_a_line_with_a_tangent_constraint_continues_it() {
        let mut sk = Sketch::new();
        let l = sk.add_line(Vec2::new(-10.0, -10.0), Vec2::new(0.0, 0.0));
        let s = wave(&mut sk, true);
        let Entity::Line { end, .. } = sk.entities[&l].clone() else {
            unreachable!()
        };
        let first = sk.spline_points(s)[0];
        sk.add_constraint(ConstraintKind::Coincident(end, first));
        sk.add_constraint(ConstraintKind::Tangent(l, s));
        let g = sk.curve(s).unwrap();
        let t = g.curve.tangent(g.interval.t0);
        let want = Vec2::new(1.0, 1.0).normalize();
        assert!(t.normalize().distance(want) < 1e-9, "{t:?}");
    }

    /// The derivatives (first, second) of spline `s` where it passes its
    /// fit point `i`.
    fn derivs_at(sk: &Sketch, s: EntityId, i: usize) -> (Vec2, Vec2, f64) {
        let n = nurbs(sk, s).unwrap();
        let at = sk.point(sk.spline_points(s)[i]).unwrap();
        let (u, _) = n.closest_point(p3(at));
        let d = n.derivs(u, 2);
        (
            Vec2::new(d[1].x, d[1].y),
            Vec2::new(d[2].x, d[2].y),
            n.curvature_2d(u),
        )
    }

    /// Moves the ends of a tangent handle line to make it `len` long,
    /// keeping its direction and middle.
    fn stretch(sk: &mut Sketch, line: EntityId, len: f64) {
        let Entity::Line { start, end } = sk.entities[&line].clone() else {
            unreachable!()
        };
        let (a, b) = (sk.point(start).unwrap(), sk.point(end).unwrap());
        let (m, u) = ((a + b) * 0.5, (b - a).normalize());
        sk.set_point(start, m - u * (len / 2.0));
        sk.set_point(end, m + u * (len / 2.0));
    }

    #[test]
    fn a_longer_tangent_handle_weights_the_tangent() {
        let mut sk = Sketch::new();
        let s = wave(&mut sk, true);
        let (_, line) = set_spline_handle(&mut sk, s, 1, true, None).unwrap();
        let line = line.unwrap();
        let (d0, ..) = derivs_at(&sk, s, 1);
        let before = sample(&sk, s);
        // The default handle gives the natural speed: the chord length.
        let pts: Vec<Point2> = sk
            .spline_points(s)
            .iter()
            .map(|p| sk.point(*p).unwrap())
            .collect();
        let chord: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        assert!((d0.length() - chord).abs() < 1e-9 * chord, "{d0:?} {chord}");
        // Twice as long: twice the speed, the same direction, a fuller curve.
        stretch(&mut sk, line, 2.0 * chord / 5.0);
        let (d1, ..) = derivs_at(&sk, s, 1);
        assert!((d1.length() - 2.0 * chord).abs() < 1e-9 * chord);
        assert!(d1.normalize().distance(d0.normalize()) < 1e-9);
        let moved = before
            .iter()
            .map(|p| on_curve(&sk, s, *p))
            .fold(0.0, f64::max);
        assert!(moved > 0.1, "the shape follows the handle length: {moved}");
    }

    #[test]
    fn a_curvature_handle_sets_the_curvature_at_its_fit_point() {
        let mut sk = Sketch::new();
        let s = wave(&mut sk, true);
        let k0 = derivs_at(&sk, s, 1).2;
        let (r, arc) = set_spline_curvature_handle(&mut sk, s, 1, true, None).unwrap();
        let arc = arc.unwrap();
        // The tangent handle came with it; the arc is construction and ends
        // on the fit point.
        assert!(sk.handle_owner_line(s, 1).is_some());
        assert!(sk.is_construction(arc));
        let fit = sk.spline_points(s)[1];
        let Entity::Arc { center, start, end } = sk.entities[&arc].clone() else {
            unreachable!()
        };
        assert!(start == fit || end == fit);
        assert!(r.created.contains(&arc));
        // The curve keeps (about) its curvature: the arc has its radius.
        let c = sk.point(center).unwrap();
        let p = sk.point(fit).unwrap();
        let (_, _, k) = derivs_at(&sk, s, 1);
        assert!(
            (k.abs() - 1.0 / c.distance(p)).abs() < 1e-9,
            "{k} {}",
            c.distance(p)
        );
        assert!((k - k0).abs() < 1e-9 * k0.abs().max(1.0), "{k} {k0}");
        // A tighter arc: the curve bends more there.
        let r2 = 0.5 * c.distance(p);
        let new_c = p + (c - p).normalize() * r2;
        sk.set_point(center, new_c);
        let other = if start == fit { end } else { start };
        let q = sk.point(other).unwrap();
        sk.set_point(other, new_c + (q - c).normalize() * r2);
        let (_, _, k2) = derivs_at(&sk, s, 1);
        assert!((k2.abs() - 1.0 / r2).abs() < 1e-9, "{k2}");
        assert_eq!(k2.signum(), k.signum());
        // The solver keeps the arc tangent to the handle.
        let mut solved = sk.clone();
        let res = crate::solver::solve(&mut solved);
        assert_eq!(res.status, crate::solver::SolveStatus::Ok, "{res:?}");
        // Off again; the tangent handle stays.
        set_spline_curvature_handle(&mut sk, s, 1, false, None).unwrap();
        assert!(!sk.entities.contains_key(&arc));
        assert!(sk.handle_owner_line(s, 1).is_some());
        // Turning the tangent handle off takes a curvature handle with it.
        let (_, arc) = set_spline_curvature_handle(&mut sk, s, 2, true, Some(8.0)).unwrap();
        set_spline_handle(&mut sk, s, 2, false, None).unwrap();
        assert!(!sk.entities.contains_key(&arc.unwrap()));
        // Deleting the spline takes its curvature handles too.
        let (_, arc) = set_spline_curvature_handle(&mut sk, s, 1, true, None).unwrap();
        sk.remove_entity(s);
        assert!(!sk.entities.contains_key(&arc.unwrap()));
    }

    #[test]
    fn curvature_handles_belong_to_fit_points() {
        let mut sk = Sketch::new();
        let c = wave(&mut sk, false);
        assert!(set_spline_curvature_handle(&mut sk, c, 1, true, None).is_err());
        let s = wave(&mut sk, true);
        assert!(set_spline_curvature_handle(&mut sk, s, 9, true, None).is_err());
        assert!(set_spline_curvature_handle(&mut sk, s, 1, true, Some(-1.0)).is_err());
        // Inserting a fit point before it keeps it on its point.
        let (_, arc) = set_spline_curvature_handle(&mut sk, s, 2, true, None).unwrap();
        insert_spline_point(&mut sk, s, Vec2::new(4.0, 3.0)).unwrap();
        assert_eq!(sk.curvature_owner(arc.unwrap()), Some((s, 3)));
    }
}
