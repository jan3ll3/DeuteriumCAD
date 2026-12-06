//! Geometry of the hybrid conversion: points on several surfaces at once,
//! canonical frames, and the edge curve where two faces meet.

use cad_geom::fit::interpolate_fn;
use cad_geom::{Circle3, Curve3, Line3, Surface};
use cad_math::{DMat3, Frame, Interval, Point3, Vec3, wrap_pi, wrap_tau};
use std::cell::Cell;
use std::f64::consts::TAU;

/// Tolerances of one conversion.
#[derive(Clone, Copy, Debug)]
pub(super) struct GeoCtx {
    /// Modelling resolution.
    pub linear: f64,
    /// Surface fitting tolerance.
    pub fit_tol: f64,
    /// How far mesh points may sit from the exact geometry they stand for.
    pub near: f64,
    /// A line or circle counts as lying on a surface within this.
    pub exact: f64,
    /// Accuracy of fitted edge curves.
    pub curve_tol: f64,
}

/// Signed distance to an analytic surface and its gradient (the unit normal
/// at the closest point).
pub(super) fn dist_grad(s: &Surface, p: Point3) -> Option<(f64, Vec3)> {
    let g = s.implicit(p)?;
    let n = match s {
        Surface::Plane(ps) => ps.frame.z,
        Surface::Sphere(sp) => (p - sp.frame.origin).try_normalize()?,
        _ => {
            let (u, v) = s.closest_point(p);
            s.normal(u, v)
        }
    };
    (g.is_finite() && n.is_finite()).then_some((g, n))
}

/// Largest distance of `p` from the surfaces.
pub(super) fn residual(p: Point3, surfaces: &[&Surface]) -> f64 {
    surfaces
        .iter()
        .map(|s| s.implicit(p).map_or(0.0, f64::abs))
        .fold(0.0, f64::max)
}

/// The point on every surface nearest to `p0`: Gauss-Newton with the
/// minimum-norm step (at most three constraints), least squares for more.
/// `None` when it does not converge or runs away.
pub(super) fn project(p0: Point3, surfaces: &[&Surface], limit: f64) -> Option<Point3> {
    if surfaces.is_empty() {
        return Some(p0);
    }
    let scale = 1.0 + p0.length();
    let mut x = p0;
    for _ in 0..40 {
        let mut rows: Vec<(f64, Vec3)> = Vec::with_capacity(surfaces.len());
        for s in surfaces {
            rows.push(dist_grad(s, x)?);
        }
        let worst = rows.iter().map(|r| r.0.abs()).fold(0.0, f64::max);
        if worst <= 1e-13 * scale {
            break;
        }
        let step = if rows.len() <= 3 {
            // J Jᵀ y = -g, step Jᵀ y (padded to 3 x 3).
            let mut m = DMat3::IDENTITY;
            let mut rhs = Vec3::ZERO;
            for (i, ri) in rows.iter().enumerate() {
                for (j, rj) in rows.iter().enumerate() {
                    m.col_mut(j)[i] = ri.1.dot(rj.1) + if i == j { 1e-12 } else { 0.0 };
                }
                rhs[i] = -ri.0;
            }
            if m.determinant().abs() < 1e-14 {
                return None;
            }
            let y = m.inverse() * rhs;
            rows.iter()
                .enumerate()
                .fold(Vec3::ZERO, |acc, (i, r)| acc + r.1 * y[i])
        } else {
            let mut a = DMat3::from_diagonal(Vec3::splat(1e-12));
            let mut b = Vec3::ZERO;
            for (g, n) in &rows {
                a += outer(*n, *n);
                b -= *n * *g;
            }
            if a.determinant().abs() < 1e-14 {
                return None;
            }
            a.inverse() * b
        };
        if !step.is_finite() {
            return None;
        }
        x += step;
        if x.distance(p0) > limit {
            return None;
        }
        if step.length() <= 1e-14 * scale {
            break;
        }
    }
    (residual(x, surfaces) <= 1e-9 * scale).then_some(x)
}

/// [`project`], or when that fails (nearly tangent surfaces) the
/// regularised least-squares compromise near `p0`; with its residual.
pub(super) fn solve_vertex(p0: Point3, surfaces: &[&Surface], limit: f64) -> (Point3, f64) {
    if let Some(p) = project(p0, surfaces, limit) {
        return (p, residual(p, surfaces));
    }
    let mut x = p0;
    let lambda = 1e-2;
    for _ in 0..60 {
        let mut a = DMat3::from_diagonal(Vec3::splat(lambda));
        let mut b = -(x - p0) * lambda;
        for s in surfaces {
            if let Some((g, n)) = dist_grad(s, x) {
                a += outer(n, n);
                b -= n * g;
            }
        }
        let step = a.inverse() * b;
        if !step.is_finite() {
            return (p0, residual(p0, surfaces));
        }
        x += step;
        if step.length() < 1e-14 * (1.0 + x.length()) {
            break;
        }
    }
    if x.distance(p0) > limit {
        x = p0;
    }
    (x, residual(x, surfaces))
}

fn outer(a: Vec3, b: Vec3) -> DMat3 {
    DMat3::from_cols(a * b.x, a * b.y, a * b.z)
}

/// A fixed generic direction: the sign of an axis is chosen so that it
/// points into this direction's half space, so parallel axes found from
/// different faces get the same direction.
const CANON: Vec3 = Vec3::new(
    0.267_261_241_912_424_4,
    0.534_522_483_824_848_8,
    0.801_783_725_737_273_2,
);

/// `d` or `-d`, whichever points along [`CANON`].
pub(super) fn canonical_dir(d: Vec3) -> Vec3 {
    if d.dot(CANON) < 0.0 { -d } else { d }
}

/// The frame with `z` along the canonical sign of `dir` and `x` the world
/// axis least parallel to it, made perpendicular. Equal axes give equal
/// frames, so circles, planes and surfaces of revolution about one axis
/// share their `x` (exact pcurves, seams in line).
pub(super) fn canonical_frame(origin: Point3, dir: Vec3) -> Frame {
    let z = canonical_dir(dir.normalize());
    let mut e = Vec3::X;
    for c in [Vec3::Y, Vec3::Z] {
        if c.dot(z).abs() < e.dot(z).abs() {
            e = c;
        }
    }
    let x = (e - z * e.dot(z)).normalize();
    Frame {
        origin,
        x,
        y: z.cross(x),
        z,
    }
}

/// Axis (a point and a unit direction) of a surface of revolution other
/// than the sphere.
pub(super) fn axis_of(s: &Surface) -> Option<(Point3, Vec3)> {
    match s {
        Surface::Cylinder(c) => Some((c.frame.origin, c.frame.z)),
        Surface::Cone(c) => Some((c.frame.origin, c.frame.z)),
        Surface::Torus(t) => Some((t.frame.origin, t.frame.z)),
        _ => None,
    }
}

/// The surface with its frame made canonical (same point set). Spheres get
/// `sphere_axis` as their axis.
pub(super) fn canonical_surface(s: &Surface, sphere_axis: Option<Vec3>) -> Surface {
    match s {
        Surface::Plane(p) => Surface::plane(canonical_frame(p.frame.origin, p.frame.z)),
        Surface::Cylinder(c) => {
            Surface::cylinder(canonical_frame(c.frame.origin, c.frame.z), c.radius)
        }
        Surface::Cone(c) => {
            let f = canonical_frame(c.frame.origin, c.frame.z);
            let a = if f.z.dot(c.frame.z) < 0.0 {
                -c.half_angle
            } else {
                c.half_angle
            };
            Surface::cone(f, c.radius, a)
        }
        Surface::Sphere(sp) => Surface::sphere(
            canonical_frame(sp.frame.origin, sphere_axis.unwrap_or(sp.frame.z)),
            sp.radius,
        ),
        Surface::Torus(t) => {
            Surface::torus(canonical_frame(t.frame.origin, t.frame.z), t.major, t.minor)
        }
        Surface::BSpline(_) => s.clone(),
    }
}

/// A polyline parameterised by chord length.
pub(super) struct Poly<'a> {
    pts: &'a [Point3],
    acc: Vec<f64>,
}

impl<'a> Poly<'a> {
    pub fn new(pts: &'a [Point3]) -> Self {
        let mut acc = Vec::with_capacity(pts.len());
        let mut s = 0.0;
        acc.push(0.0);
        for w in pts.windows(2) {
            s += w[0].distance(w[1]);
            acc.push(s);
        }
        Self { pts, acc }
    }

    pub fn length(&self) -> f64 {
        *self.acc.last().unwrap_or(&0.0)
    }

    pub fn at(&self, t: f64) -> Point3 {
        let n = self.pts.len();
        if n == 1 {
            return self.pts[0];
        }
        let t = t.clamp(0.0, self.length());
        let i = self.acc.partition_point(|&a| a <= t).clamp(1, n - 1);
        let (a, b) = (self.acc[i - 1], self.acc[i]);
        let f = if b > a { (t - a) / (b - a) } else { 0.0 };
        self.pts[i - 1].lerp(self.pts[i], f)
    }
}

/// An edge's curve, running with the chain (`reversed == false`) or
/// against it, and its largest distance from the faces' surfaces.
#[derive(Clone, Debug)]
pub(super) struct EdgeGeom {
    pub curve: Curve3,
    pub interval: Interval,
    pub reversed: bool,
    pub deviation: f64,
}

/// The curve where `surfaces` (one or two) meet along the polyline `pts`
/// (from the start vertex to the end vertex, which already lie on the
/// surfaces; closed when `closed`). A line or a circle when one lies on
/// both surfaces through the ends, otherwise a cubic B-spline through
/// points of the polyline projected onto the intersection. `axes` are
/// preferred circle normals (the faces' axes), so circle frames match the
/// faces' frames. `None` when the projection fails (tangent surfaces).
pub(super) fn edge_geometry(
    pts: &[Point3],
    closed: bool,
    surfaces: &[&Surface],
    axes: &[Vec3],
    ctx: &GeoCtx,
) -> Option<EdgeGeom> {
    let poly = Poly::new(pts);
    let len = poly.length();
    if len <= ctx.linear {
        return None;
    }
    let (ps, pe) = (pts[0], *pts.last()?);
    // Points of the polyline are mesh vertices on both surfaces and chords
    // between them: the intersection is within a chord's sagitta.
    let longest = pts
        .windows(2)
        .map(|w| w[0].distance(w[1]))
        .fold(0.0, f64::max);
    let limit = ctx.near.max(longest * 0.3);
    let proj = |p: Point3| project(p, surfaces, limit);
    let on = |q: Point3| residual(q, surfaces) <= ctx.exact;
    // A line through the ends.
    if !closed && let Some(line) = Line3::through(ps, pe) {
        let l = ps.distance(pe);
        let straight = [0.25, 0.5, 0.75]
            .iter()
            .all(|&f| on(ps.lerp(pe, f)) && line.distance(poly.at(len * f)) <= ctx.near);
        if straight {
            return Some(EdgeGeom {
                curve: Curve3::Line(line),
                interval: Interval::raw(0.0, l),
                reversed: false,
                deviation: 0.0,
            });
        }
    }
    // A circle through three points of the intersection.
    let (q0, q1, q2) = if closed {
        (
            ps,
            proj(poly.at(len / 3.0))?,
            proj(poly.at(len * 2.0 / 3.0))?,
        )
    } else {
        (ps, proj(poly.at(len * 0.5))?, pe)
    };
    if let Some(g) =
        circle_through(q0, q1, q2, axes).and_then(|c| circle_edge(c, &poly, closed, surfaces, ctx))
    {
        return Some(g);
    }
    // B-spline through projected points.
    let failed = Cell::new(false);
    let f = |t: f64| -> Point3 {
        if t <= 0.0 {
            return ps;
        }
        if t >= len {
            return pe;
        }
        let p = poly.at(t);
        proj(p).unwrap_or_else(|| {
            failed.set(true);
            p
        })
    };
    let segs = (pts.len() - 1).clamp(4, 64);
    let (curve, params) = interpolate_fn(&f, Interval::raw(0.0, len), ctx.curve_tol, segs);
    if failed.get() {
        return None;
    }
    let curve = Curve3::BSpline(curve);
    let interval = Interval::raw(0.0, len);
    let mut deviation: f64 = 0.0;
    for w in params.windows(2) {
        for f in [0.25, 0.5, 0.75] {
            let q = curve.eval(w[0] + (w[1] - w[0]) * f);
            deviation = deviation.max(residual(q, surfaces));
        }
    }
    Some(EdgeGeom {
        curve,
        interval,
        reversed: false,
        deviation,
    })
}

/// The circle through three points, its normal snapped to a preferred
/// axis when parallel to one.
fn circle_through(a: Point3, b: Point3, c: Point3, axes: &[Vec3]) -> Option<Circle3> {
    let (ab, ac) = (b - a, c - a);
    let n = ab.cross(ac);
    let n2 = n.length_squared();
    if n2 <= 1e-24 * ab.length_squared() * ac.length_squared() || n2 == 0.0 {
        return None;
    }
    let center =
        a + (n.cross(ab) * ac.length_squared() + ac.cross(n) * ab.length_squared()) / (2.0 * n2);
    let mut normal = n / n2.sqrt();
    for &ax in axes {
        if ax.cross(normal).length() <= 1e-7 {
            normal = ax * ax.dot(normal).signum();
            break;
        }
    }
    let radius = (a.distance(center) + b.distance(center) + c.distance(center)) / 3.0;
    Some(Circle3 {
        frame: canonical_frame(center, normal),
        radius,
    })
}

/// The circle as the edge along `poly` when it lies on the surfaces and
/// follows the polyline.
fn circle_edge(
    c: Circle3,
    poly: &Poly,
    closed: bool,
    surfaces: &[&Surface],
    ctx: &GeoCtx,
) -> Option<EdgeGeom> {
    let len = poly.length();
    let ps = poly.at(0.0);
    let pe = poly.at(len);
    // Signed sweep along the polyline.
    let n = 32;
    let mut sweep = 0.0;
    let mut prev = c.param(ps);
    for k in 1..=n {
        let p = poly.at(len * k as f64 / n as f64);
        let d = c.frame.origin.distance(p) - c.radius;
        let off_plane = (p - c.frame.origin).dot(c.frame.z);
        if d.abs() > ctx.near || off_plane.abs() > ctx.near {
            return None;
        }
        let a = c.param(p);
        sweep += wrap_pi(a - prev);
        prev = a;
    }
    let forward = sweep > 0.0;
    let (from, to) = if forward { (ps, pe) } else { (pe, ps) };
    let a0 = c.param(from);
    let span = if closed {
        TAU
    } else {
        let s = wrap_tau(c.param(to) - a0);
        if s <= 1e-12 { TAU } else { s }
    };
    if (span - sweep.abs()).abs() > 0.5 {
        return None;
    }
    // On the surfaces everywhere, and through the ends.
    for k in 0..=16 {
        let q = c.at(a0 + span * k as f64 / 16.0);
        if residual(q, surfaces) > ctx.exact {
            return None;
        }
    }
    if c.at(a0).distance(from) > ctx.exact || c.at(a0 + span).distance(to) > ctx.exact {
        return None;
    }
    Some(EdgeGeom {
        curve: Curve3::Circle(c),
        interval: Interval::raw(a0, a0 + span),
        reversed: !forward,
        deviation: 0.0,
    })
}

/// The start of the arc of a circle of period `TAU` covering `values`
/// (angles): the value after the largest gap.
pub(super) fn span_start(values: &[f64]) -> f64 {
    let mut w: Vec<f64> = values.iter().map(|&a| wrap_tau(a)).collect();
    w.sort_by(f64::total_cmp);
    if w.is_empty() {
        return 0.0;
    }
    let mut best = (w[0] + TAU - w[w.len() - 1], w[0]);
    for p in w.windows(2) {
        let gap = p[1] - p[0];
        if gap > best.0 {
            best = (gap, p[1]);
        }
    }
    best.1
}

/// `a` moved by whole turns into `[start, start + TAU)`.
pub(super) fn into_span(a: f64, start: f64) -> f64 {
    start + wrap_tau(a - start)
}
