//! The geometry of a blend across one edge, station by station.
//!
//! A station is the blend's section at one parameter of the edge: for a
//! fillet the rolling ball (its centre, where it touches each face) and
//! for a chamfer the two set-back points. Stations are solved directly on
//! the faces' surfaces (any `Surface`), sampled adaptively along the edge
//! and extended a little past its ends so an oblique end face can trim the
//! blend; see `docs/kernel.md`, "Blends".

use crate::{ModelError, ModelResult};
use cad_brep::{Body, EdgeId, FaceId};
use cad_geom::tess::adaptive_params;
use cad_geom::{Curve2, Curve3, Nurbs, Surface, TessTol};
use cad_math::{Interval, Point3, Tolerance, Vec2, Vec3};

/// The section of a blend across an edge.
#[derive(Clone, Debug, PartialEq)]
pub enum Section {
    /// A rolling ball of this radius.
    Ball(f64),
    /// A rolling ball whose radius varies along the edge: `stops` are
    /// `(fraction of the edge's parameter range, radius)` in order,
    /// interpolated linearly or smoothly between them and held beyond
    /// the first and last.
    VarBall {
        stops: Vec<(f64, f64)>,
        smooth: bool,
    },
    /// A rolling ball whose radius keeps this chord (the distance between
    /// the two contact curves) along the edge.
    Chord(f64),
    /// Tangent conic set back independently on each face.
    TwoLengths { left: f64, right: f64 },
    /// A flat cut set back `left` on the left face and `right` on the
    /// right one (the faces as [`Sides`] orders them).
    Cut { left: f64, right: f64 },
    /// A flat cut set back `distance` on one face (the right one when
    /// `on_right`), meeting the other face at `angle` (radians) from the
    /// first.
    CutAngle {
        distance: f64,
        angle: f64,
        on_right: bool,
    },
}

impl Section {
    /// The size of the section (the radius or the larger distance), for
    /// scaling steps and extensions.
    pub fn size(&self) -> f64 {
        match self {
            Section::Ball(r) => *r,
            Section::VarBall { stops, .. } => stops.iter().map(|s| s.1).fold(0.0, f64::max),
            Section::Chord(c) => *c,
            Section::Cut { left, right } | Section::TwoLengths { left, right } => left.max(*right),
            Section::CutAngle { distance, .. } => *distance,
        }
    }

    pub(crate) fn is_ball(&self) -> bool {
        matches!(
            self,
            Section::Ball(_)
                | Section::VarBall { .. }
                | Section::Chord(_)
                | Section::TwoLengths { .. }
        )
    }
}

/// The value of piecewise `stops` `(position, value)` at `p`: linear
/// between stops (smoothstep when `smooth`), held beyond the ends.
pub(crate) fn interpolate_stops(stops: &[(f64, f64)], p: f64, smooth: bool) -> f64 {
    match stops {
        [] => 0.0,
        [one] => one.1,
        _ => {
            // Beyond the ends the last span continues (so the stations
            // past the edge's ends do not put a kink into the radius).
            let extend = |a: (f64, f64), b: (f64, f64), p: f64| -> f64 {
                let span = b.0 - a.0;
                if span > 0.0 {
                    a.1 + (b.1 - a.1) * (p - a.0) / span
                } else {
                    a.1
                }
            };
            if p <= stops[0].0 {
                return extend(stops[0], stops[1], p);
            }
            let n = stops.len();
            if p >= stops[n - 1].0 {
                return extend(stops[n - 2], stops[n - 1], p);
            }
            for w in stops.windows(2) {
                if p >= w[0].0 && p <= w[1].0 {
                    let span = w[1].0 - w[0].0;
                    let mut f = if span > 0.0 { (p - w[0].0) / span } else { 1.0 };
                    if smooth {
                        f = f * f * (3.0 - 2.0 * f);
                    }
                    return w[0].1 + (w[1].1 - w[0].1) * f;
                }
            }
            stops[stops.len() - 1].1
        }
    }
}

/// The two faces of an edge: the left one's coedge runs along the edge's
/// parameter, the right one's against it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sides {
    pub edge: EdgeId,
    pub left: FaceId,
    pub right: FaceId,
    /// Material on the inside of the corner (the blend removes material).
    pub convex: bool,
}

/// The faces of an edge and its convexity at its midpoint.
pub(crate) fn sides(body: &Body, e: EdgeId) -> ModelResult<Sides> {
    let edge = &body.edges[e];
    if edge.degenerate {
        return Err(ModelError::InvalidProfile(
            "a degenerate edge cannot be blended".into(),
        ));
    }
    if edge.coedges.len() != 2 {
        return Err(ModelError::InvalidProfile(
            "only edges between two faces can be blended".into(),
        ));
    }
    let (c0, c1) = (edge.coedges[0], edge.coedges[1]);
    let (f0, f1) = (body.coedge_face(c0), body.coedge_face(c1));
    if f0 == f1 {
        return Err(ModelError::Unsupported(
            "a seam edge (both sides on one face) cannot be blended".into(),
        ));
    }
    let (left, right) = if body.coedges[c0].forward {
        (f0, f1)
    } else {
        (f1, f0)
    };
    // The normals along the edge from its own pcurves: exact where the
    // surfaces' closest points are ambiguous (a wall through a vertex
    // twice, at the crossing of a figure-8).
    let turn_at = |t: f64| -> f64 {
        let d = edge.curve.tangent(t);
        let nl = body.edge_normal(e, left, t).unwrap();
        let nr = body.edge_normal(e, right, t).unwrap();
        nl.cross(d).dot(nr)
    };
    let turn = turn_at(edge.interval.mid());
    if turn.abs() < body.tol.angular {
        return Err(ModelError::Degenerate(
            "the faces are tangent along the edge; nothing to blend".into(),
        ));
    }
    Ok(Sides {
        edge: e,
        left,
        right,
        convex: turn < 0.0,
    })
}

/// One section of the blend.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Station {
    /// Edge parameter.
    pub t: f64,
    /// Point of the edge (extrapolated past its ends).
    pub e: Point3,
    /// Unit tangent of the edge there.
    pub d: Vec3,
    /// Ball centre (a chamfer: the midpoint of its chord).
    pub center: Point3,
    /// Contact point on the left face and its parameters.
    pub cl: Point3,
    pub uvl: Vec2,
    /// Contact point on the right face and its parameters.
    pub cr: Point3,
    pub uvr: Vec2,
    /// Outward normals of the faces at the contacts.
    pub nl: Vec3,
    pub nr: Vec3,
    /// Tangent intersection and rational weight for an asymmetric section.
    pub conic: Option<(Point3, f64)>,
}

impl Station {
    /// Include the conic's shape in adaptive refinement, not just its contacts.
    fn fit_point(&self) -> Point3 {
        self.conic.map_or(self.center, |(q, w)| {
            (self.cl + self.cr + q * (2.0 * w)) / (2.0 + 2.0 * w)
        })
    }
    /// This station continued to `t` along the edge's tangent (the blend
    /// translated, as an extrusion's continues), the face parameters
    /// continued linearly through `other`.
    fn continued(&self, other: &Station, t: f64, speed: f64) -> Station {
        let dt = other.t - self.t;
        let f = if dt.abs() < 1e-300 {
            0.0
        } else {
            (t - self.t) / dt
        };
        let shift = self.d * ((t - self.t) * speed);
        Station {
            t,
            e: self.e + shift,
            d: self.d,
            center: self.center + shift,
            cl: self.cl + shift,
            uvl: self.uvl + (other.uvl - self.uvl) * f,
            cr: self.cr + shift,
            uvr: self.uvr + (other.uvr - self.uvr) * f,
            nl: self.nl,
            nr: self.nr,
            conic: self.conic.map(|(p, w)| (p + shift, w)),
        }
    }
}

/// Why a station could not be solved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The offsets do not meet (Newton did not converge).
    NoSolution,
    /// The faces are nearly tangent at the station.
    NearlyTangent,
    /// The cut angle does not reach the other face.
    BadAngle,
}

/// A face's surface and orientation.
#[derive(Clone, Copy)]
struct Side<'a> {
    surface: &'a Surface,
    sense: f64,
    domain: (Interval, Interval),
    bspline: bool,
    /// A B-spline surface closed smoothly in `u` (the wall extruded from
    /// a closed spline): `u` wraps around the seam instead of stopping at
    /// it, so stations past an edge's end at the seam are solved on the
    /// real surface rather than continued along the tangent (which bent
    /// the contact curve near the seam by a few tenths of a micron).
    period_u: Option<f64>,
}

impl Side<'_> {
    fn new(body: &Body, f: FaceId) -> Side<'_> {
        let face = &body.faces[f];
        let bspline = matches!(face.surface, Surface::BSpline(_));
        Side {
            surface: &face.surface,
            sense: if face.same_sense { 1.0 } else { -1.0 },
            domain: face.surface.domain(),
            bspline,
            period_u: bspline
                .then(|| closed_in_u(&face.surface, &body.tol))
                .flatten(),
        }
    }

    /// `uv` with `u` wrapped into the domain of a surface closed in `u`.
    fn wrap(&self, uv: Vec2) -> Vec2 {
        match self.period_u {
            Some(p) => Vec2::new(
                self.domain.0.t0 + (uv.x - self.domain.0.t0).rem_euclid(p),
                uv.y,
            ),
            None => uv,
        }
    }

    /// The surface's parameters nearest `q`, searched from `hint` and, on
    /// a surface closed in `u`, on the branch of the seam nearest the
    /// hint (the seam's point is both `u = 0` and `u = 1`; a station on
    /// the other branch would put a jump in the contact pcurve).
    fn near(&self, q: Point3, hint: Vec2) -> Vec2 {
        let mut uv = self.surface.closest_point_near(q, hint);
        if let Some(p) = self.period_u {
            uv.x += ((hint.x - uv.x) / p).round() * p;
        }
        self.clamp(uv)
    }

    fn point_normal(&self, uv: Vec2) -> (Point3, Vec3) {
        let w = self.wrap(uv);
        let d = self.surface.derivs(w.x, w.y);
        (d.p, d.normal() * self.sense)
    }

    /// Keeps a B-spline's parameters in its domain (they are clamped
    /// there anyway; keeping them inside makes the Jacobian honest).
    fn clamp(&self, uv: Vec2) -> Vec2 {
        if self.bspline {
            let x = if self.period_u.is_some() {
                uv.x
            } else {
                self.domain.0.clamp(uv.x)
            };
            Vec2::new(x, self.domain.1.clamp(uv.y))
        } else {
            uv
        }
    }

    fn at_border(&self, uv: Vec2) -> bool {
        if !self.bspline {
            return false;
        }
        let (du, dv) = self.domain;
        let eu = 1e-9 * du.length().max(1.0);
        let ev = 1e-9 * dv.length().max(1.0);
        (self.period_u.is_none() && ((uv.x - du.t0).abs() < eu || (du.t1 - uv.x).abs() < eu))
            || (uv.y - dv.t0).abs() < ev
            || (dv.t1 - uv.y).abs() < ev
    }

    /// A point `dist` along the surface from `uv` in the tangent direction
    /// `dir`, by short steps projected back onto the surface.
    fn walk(&self, uv: Vec2, dir: Vec3, dist: f64) -> (Point3, Vec2) {
        let steps = 8;
        let mut uv = uv;
        let (mut p, mut n) = self.point_normal(uv);
        let mut w = (dir - n * dir.dot(n)).normalize_or_zero();
        for _ in 0..steps {
            let q = p + w * (dist / steps as f64);
            uv = self.near(q, uv);
            let (p2, n2) = self.point_normal(uv);
            w = (w - n2 * w.dot(n2)).normalize_or_zero();
            p = p2;
            n = n2;
        }
        let _ = n;
        (p, uv)
    }
}

/// The period in `u` of a surface whose `u` ends meet smoothly (the same
/// points and tangents along the seam), else none.
fn closed_in_u(s: &Surface, tol: &Tolerance) -> Option<f64> {
    let (du, dv) = s.domain();
    for k in 0..5 {
        let v = dv.t0 + dv.length() * (k as f64 + 0.5) / 5.0;
        let a = s.derivs(du.t0, v);
        let b = s.derivs(du.t1, v);
        if a.p.distance(b.p) > tol.linear * 10.0 {
            return None;
        }
        let (ta, tb) = (a.du.normalize_or_zero(), b.du.normalize_or_zero());
        if ta.dot(tb) < (0.5f64).to_radians().cos() {
            return None;
        }
    }
    Some(du.length())
}

/// In the section plane, the set-back along the second trace `to` of a
/// cut that leaves the first trace `from` at `dist` from the edge, `angle`
/// above it, heading back towards the edge.
fn angle_other(from: Vec3, to: Vec3, dist: f64, angle: f64) -> Result<f64, Trouble> {
    let perp = (to - from * to.dot(from)).normalize_or_zero();
    let u = -from * angle.cos() + perp * angle.sin();
    // Solve mu·to = dist·from + lambda·u in the (from, perp) basis.
    let (ax, ay) = (to.dot(from), to.dot(perp));
    let (bx, by) = (u.dot(from), u.dot(perp));
    let det = ax * (-by) - ay * (-bx);
    if det.abs() < 1e-12 {
        return Err(Trouble::BadAngle);
    }
    let mu = (dist * (-by)) / det;
    let lambda = (-ay * dist) / det;
    if mu <= 0.0 || lambda <= 0.0 {
        return Err(Trouble::BadAngle);
    }
    Ok(mu)
}

/// Solves a 4 × 4 system by Gaussian elimination with partial pivoting.
fn solve4(mut a: [[f64; 4]; 4], mut b: [f64; 4]) -> Option<[f64; 4]> {
    for col in 0..4 {
        let mut piv = col;
        for r in col + 1..4 {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for r in col + 1..4 {
            let f = a[r][col] / a[col][col];
            for c in col..4 {
                a[r][c] -= f * a[col][c];
            }
            b[r] -= f * b[col];
        }
    }
    let mut x = [0.0; 4];
    for r in (0..4).rev() {
        let mut s = b[r];
        for c in r + 1..4 {
            s -= a[r][c] * x[c];
        }
        x[r] = s / a[r][r];
    }
    Some(x)
}

/// The solver of one edge's stations.
pub(crate) struct Solver<'a> {
    pub sides: Sides,
    left: Side<'a>,
    right: Side<'a>,
    /// The edge's pcurves on the left and right faces: the seeds of an
    /// unhinted station, exact where the surfaces' closest points are
    /// ambiguous (a wall through a line twice, at a figure-8's crossing).
    pcurves: (&'a Curve2, &'a Curve2),
    pub section: Section,
    curve: &'a Curve3,
    pub interval: Interval,
    tol: Tolerance,
}

impl<'a> Solver<'a> {
    pub fn new(body: &'a Body, sides: Sides, section: Section) -> Self {
        let edge = &body.edges[sides.edge];
        let pc = |f: FaceId| -> &'a Curve2 {
            &body.coedges[body.coedge_on(sides.edge, f).unwrap()].pcurve
        };
        Solver {
            sides,
            left: Side::new(body, sides.left),
            right: Side::new(body, sides.right),
            pcurves: (pc(sides.left), pc(sides.right)),
            section,
            curve: &edge.curve,
            interval: edge.interval,
            tol: body.tol,
        }
    }

    /// The edge point and unit tangent at `t`, extrapolated linearly past
    /// the ends of the edge.
    fn edge_point(&self, t: f64) -> (Point3, Vec3) {
        let iv = self.interval;
        let tc = iv.clamp(t);
        let d = self.curve.tangent(tc);
        let p = self.curve.eval(tc);
        if (t - tc).abs() > 0.0 {
            // The parameter speed at the end, for the extrapolation.
            let speed = self.curve.deriv(tc).length();
            (p + d * ((t - tc) * speed), d)
        } else {
            (p, d)
        }
    }

    /// The sign of the ball centre's offset: into the material at a convex
    /// edge (the ball is inside), out of it at a concave one.
    fn sigma(&self) -> f64 {
        if self.sides.convex { -1.0 } else { 1.0 }
    }

    /// Solves the station at `t`.
    pub fn solve(&self, t: f64, hint: Option<(Vec2, Vec2)>) -> Result<Station, Trouble> {
        let (e, d) = self.edge_point(t);
        let (uvl0, uvr0) = match hint {
            Some((a, b)) => (self.left.near(e, a), self.right.near(e, b)),
            None => {
                let tc = self.interval.clamp(t);
                let (a, b) = (self.pcurves.0.eval(tc), self.pcurves.1.eval(tc));
                (self.left.near(e, a), self.right.near(e, b))
            }
        };
        let (_, nl0) = self.left.point_normal(uvl0);
        let (_, nr0) = self.right.point_normal(uvr0);
        let cos = nl0.dot(nr0);
        if cos > 1.0 - self.tol.angular * self.tol.angular || cos < -0.9999 {
            return Err(Trouble::NearlyTangent);
        }
        match &self.section {
            Section::Ball(r) => self.solve_ball(t, e, d, *r, uvl0, uvr0, nl0, nr0),
            Section::VarBall { stops, smooth } => {
                let s = self.interval.unlerp(t).clamp(0.0, 1.0);
                let r = interpolate_stops(stops, s, *smooth);
                self.solve_ball(t, e, d, r, uvl0, uvr0, nl0, nr0)
            }
            Section::Chord(c) => {
                // The radius that gives the chord at the local arc angle
                // (the angle between the contact normals), refined once
                // with the solved contacts' normals.
                let radius = |nl: Vec3, nr: Vec3| -> Result<f64, Trouble> {
                    let half = 0.5 * nl.dot(nr).clamp(-1.0, 1.0).acos();
                    if half.sin() < 1e-6 {
                        return Err(Trouble::NearlyTangent);
                    }
                    Ok(c / (2.0 * half.sin()))
                };
                let r0 = radius(nl0, nr0)?;
                let st = self.solve_ball(t, e, d, r0, uvl0, uvr0, nl0, nr0)?;
                let r1 = radius(st.nl, st.nr)?;
                if (r1 - r0).abs() <= 1e-9 * r0.max(1.0) {
                    return Ok(st);
                }
                self.solve_ball(t, e, d, r1, st.uvl, st.uvr, st.nl, st.nr)
            }
            Section::TwoLengths { left, right } => {
                let mut st = self.cut(t, e, d, uvl0, uvr0, nl0, nr0, *left, *right)?;
                // Tangents in the normal section intersect at the conic's
                // middle control. A positive weight gives a regular tangent
                // ellipse-like section, exact for an affine circular corner.
                let a = d.cross(st.nl).normalize_or_zero();
                let b = d.cross(st.nr).normalize_or_zero();
                let delta = st.cr - st.cl;
                let cross = a.cross(b);
                let denom = cross.length_squared();
                if denom <= self.tol.angular * self.tol.angular {
                    return Err(Trouble::NearlyTangent);
                }
                let q = st.cl + a * (delta.cross(b).dot(cross) / denom);
                if (q - st.cr).cross(b).length() > self.tol.linear * 10.0
                    || q.distance(st.cl) <= self.tol.linear
                    || q.distance(st.cr) <= self.tol.linear
                {
                    return Err(Trouble::NoSolution);
                }
                let u = (q - st.cl).normalize_or_zero();
                let v = (st.cr - q).normalize_or_zero();
                let w = ((1.0 + u.dot(v).clamp(-1.0, 1.0)) * 0.5).sqrt();
                if w <= self.tol.angular {
                    return Err(Trouble::NearlyTangent);
                }
                st.conic = Some((q, w));
                Ok(st)
            }
            Section::Cut { left, right } => self.cut(t, e, d, uvl0, uvr0, nl0, nr0, *left, *right),
            Section::CutAngle {
                distance,
                angle,
                on_right,
            } => {
                let wl = nl0.cross(d).normalize_or_zero();
                let wr = d.cross(nr0).normalize_or_zero();
                let (distance, angle) = (*distance, *angle);
                let (dl, dr) = if *on_right {
                    (angle_other(wr, wl, distance, angle)?, distance)
                } else {
                    (distance, angle_other(wl, wr, distance, angle)?)
                };
                self.cut(t, e, d, uvl0, uvr0, nl0, nr0, dl, dr)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cut(
        &self,
        t: f64,
        e: Point3,
        d: Vec3,
        uvl0: Vec2,
        uvr0: Vec2,
        nl0: Vec3,
        nr0: Vec3,
        dl: f64,
        dr: f64,
    ) -> Result<Station, Trouble> {
        let wl = nl0.cross(d);
        let wr = d.cross(nr0);
        let (cl, uvl) = self.left.walk(uvl0, wl, dl);
        let (cr, uvr) = self.right.walk(uvr0, wr, dr);
        let (_, nl) = self.left.point_normal(uvl);
        let (_, nr) = self.right.point_normal(uvr);
        Ok(Station {
            t,
            e,
            d,
            center: (cl + cr) * 0.5,
            cl,
            uvl,
            cr,
            uvr,
            nl,
            nr,
            conic: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn solve_ball(
        &self,
        t: f64,
        e: Point3,
        d: Vec3,
        r: f64,
        uvl0: Vec2,
        uvr0: Vec2,
        nl0: Vec3,
        nr0: Vec3,
    ) -> Result<Station, Trouble> {
        let sigma = self.sigma();
        // Seed from the planar corner at e: the centre at distance r from
        // both tangent planes, the contacts its feet.
        let cos = nl0.dot(nr0);
        let m = (nl0 + nr0) / (1.0 + cos);
        let c0 = e + m * (sigma * r);
        let seed_l = c0 - nl0 * (sigma * r);
        let seed_r = c0 - nr0 * (sigma * r);
        let mut x = [0.0; 4];
        let uvl = self.left.near(seed_l, uvl0);
        let uvr = self.right.near(seed_r, uvr0);
        x[0] = uvl.x;
        x[1] = uvl.y;
        x[2] = uvr.x;
        x[3] = uvr.y;
        let residual = |x: &[f64; 4]| -> ([f64; 4], Point3, Point3) {
            let (pl, nl) = self.left.point_normal(Vec2::new(x[0], x[1]));
            let (pr, nr) = self.right.point_normal(Vec2::new(x[2], x[3]));
            let cl = pl + nl * (sigma * r);
            let cr = pr + nr * (sigma * r);
            let diff = cl - cr;
            ([diff.x, diff.y, diff.z, (cl - e).dot(d)], cl, cr)
        };
        let norm = |f: &[f64; 4]| f.iter().map(|v| v * v).sum::<f64>().sqrt();
        let (mut f, _, _) = residual(&x);
        let scale = r.max(1.0);
        let want = 1e-11 * scale;
        let mut converged = norm(&f) < want;
        for _ in 0..60 {
            if converged {
                break;
            }
            // Numerical Jacobian by central differences.
            let mut j = [[0.0; 4]; 4];
            for k in 0..4 {
                let h = 1e-6 * (1.0 + x[k].abs());
                let mut xp = x;
                let mut xm = x;
                xp[k] += h;
                xm[k] -= h;
                let (fp, _, _) = residual(&xp);
                let (fm, _, _) = residual(&xm);
                for row in 0..4 {
                    j[row][k] = (fp[row] - fm[row]) / (2.0 * h);
                }
            }
            let Some(dx) = solve4(j, [-f[0], -f[1], -f[2], -f[3]]) else {
                return Err(Trouble::NoSolution);
            };
            let n0 = norm(&f);
            let mut step = 1.0;
            let mut accepted = false;
            for _ in 0..12 {
                let mut xn = x;
                for k in 0..4 {
                    xn[k] += dx[k] * step;
                }
                let c = self.left.clamp(Vec2::new(xn[0], xn[1]));
                let c2 = self.right.clamp(Vec2::new(xn[2], xn[3]));
                xn = [c.x, c.y, c2.x, c2.y];
                let (fn_, _, _) = residual(&xn);
                if norm(&fn_) < n0 || step < 1e-3 {
                    x = xn;
                    f = fn_;
                    accepted = true;
                    break;
                }
                step *= 0.5;
            }
            if !accepted {
                return Err(Trouble::NoSolution);
            }
            let n1 = norm(&f);
            if n1 < want {
                converged = true;
            } else if n1 > n0 * 0.999_999 && dx.iter().all(|v| v.abs() < 1e-14) {
                break;
            }
        }
        let (f, cl_c, cr_c) = residual(&x);
        if norm(&f) > self.tol.linear * 1e-2 {
            return Err(Trouble::NoSolution);
        }
        let uvl = Vec2::new(x[0], x[1]);
        let uvr = Vec2::new(x[2], x[3]);
        let (cl, nl) = self.left.point_normal(uvl);
        let (cr, nr) = self.right.point_normal(uvr);
        let center = (cl_c + cr_c) * 0.5;
        if (cl - cr).length() < self.tol.linear * 10.0 {
            return Err(Trouble::NearlyTangent);
        }
        Ok(Station {
            t,
            e,
            d,
            center,
            cl,
            uvl,
            cr,
            uvr,
            nl,
            nr,
            conic: None,
        })
    }

    /// A station past the edge's ends, solved on the real surfaces (when
    /// `solved`: they reach there; analytic ones always do) or continued
    /// along the edge's tangent from the station `near` at the end, with
    /// the parameters continued linearly from `near` and `nearer`. An end
    /// uses one of the two for all its stations: a mix zigzags between
    /// the tangent and the chord and reads as a fold.
    fn extended(
        &self,
        t: f64,
        near: &Station,
        nearer: &Station,
        speed: f64,
        solved: bool,
    ) -> Station {
        if solved && let Some(s) = self.solve_beyond(t, near, (near.uvl, near.uvr)) {
            return s;
        }
        near.continued(nearer, t, speed)
    }

    /// The station at `t` beyond the edge's end solved on the real
    /// surfaces, when they reach there and the spine advances.
    fn solve_beyond(&self, t: f64, near: &Station, hint: (Vec2, Vec2)) -> Option<Station> {
        let s = self.solve(t, Some(hint)).ok()?;
        (!self.left.at_border(s.uvl)
            && !self.right.at_border(s.uvr)
            && (s.center - near.center).dot(near.d) * (t - near.t).signum() > 0.0)
            .then_some(s)
    }

    /// The `steps` stations of the extension past the end `end` of the
    /// edge, `ext` long, and whether they were solved on the surfaces.
    fn extension(
        &self,
        end: bool,
        list: &[Station],
        ext: f64,
        steps: usize,
    ) -> (Vec<Station>, bool) {
        let iv = self.interval;
        let n = list.len();
        let (near, nearer, t_end, sign) = if end {
            (&list[n - 1], &list[n - 2], iv.t1, 1.0)
        } else {
            (&list[0], &list[1], iv.t0, -1.0)
        };
        let speed = self.curve.deriv(t_end).length().max(1e-12);
        let ts: Vec<f64> = (1..=steps)
            .map(|k| t_end + sign * ext * (k as f64 / steps as f64) / speed)
            .collect();
        let mut solved = Vec::with_capacity(steps);
        let mut hint = (near.uvl, near.uvr);
        for &t in &ts {
            let Some(s) = self.solve_beyond(t, near, hint) else {
                break;
            };
            hint = (s.uvl, s.uvr);
            solved.push(s);
        }
        if solved.len() == steps {
            return (solved, true);
        }
        (
            ts.iter()
                .map(|&t| near.continued(nearer, t, speed))
                .collect(),
            false,
        )
    }

    /// Solves the stations along the edge, refined until the interpolated
    /// contact curves are within `fit_tol`, and adds `ext` of extension at
    /// each end (`pre` stations before the start and after the end).
    /// `quick` stops at the first sampling (coarse, for diagnostics);
    /// `allow_fold` refines through a spine that runs backwards (an edge
    /// split at a fold is blended through it and trimmed afterwards).
    pub fn stations(
        &self,
        fit_tol: f64,
        ext: f64,
        quick: bool,
        allow_fold: bool,
    ) -> Result<Stations, (f64, Trouble)> {
        let iv = self.interval;
        let curve = self.curve;
        // The first sampling follows the edge's shape coarsely (a few per
        // cent of the size, 10° of turning); the cubic through the
        // stations is checked at the midpoints and refined where it is
        // off, which converges far faster than a chordal sampling at the
        // fit tolerance (thousands of stations on a long spline).
        let chord = TessTol {
            chord: (self.section.size() * 0.02).max(fit_tol * 40.0),
            angle: 10f64.to_radians(),
            max_len: 0.0,
        };
        let mut params = adaptive_params(&|t| curve.eval(t), iv, &chord, 6);
        let mut list: Vec<Station> = Vec::new();
        let rounds = if quick { 1 } else { 8 };
        for round in 0..rounds {
            // Solve what is missing (hinted from the neighbour before).
            let mut next: Vec<Station> = Vec::with_capacity(params.len());
            let mut hint: Option<(Vec2, Vec2)> = None;
            for &t in &params {
                let s = match list.iter().find(|s| s.t == t) {
                    Some(s) => *s,
                    None => self.solve(t, hint).map_err(|tr| (t, tr))?,
                };
                hint = Some((s.uvl, s.uvr));
                next.push(s);
            }
            list = next;
            if list.len() < 2 {
                break;
            }
            // A spine that folds back is refused whatever the sampling:
            // decide it now rather than after refining.
            if !allow_fold && !monotone(&list) {
                break;
            }
            // Check the interpolation at the midpoints.
            let ts: Vec<f64> = list.iter().map(|s| s.t).collect();
            let fit = |pts: Vec<Point3>| Nurbs::interpolate_with_params(&pts, &ts, 3).ok();
            let cl = fit(list.iter().map(|s| s.cl).collect());
            let cr = fit(list.iter().map(|s| s.cr).collect());
            let cc = fit(list.iter().map(Station::fit_point).collect());
            let (Some(cl), Some(cr), Some(cc)) = (cl, cr, cc) else {
                break;
            };
            let mut refined = Vec::with_capacity(params.len() * 2);
            let mut bad = false;
            for w in list.windows(2) {
                refined.push(w[0].t);
                let tm = 0.5 * (w[0].t + w[1].t);
                if (w[1].t - w[0].t) < 1e-7 * iv.length().max(1.0) {
                    continue;
                }
                let s = self
                    .solve(tm, Some((w[0].uvl, w[0].uvr)))
                    .map_err(|tr| (tm, tr))?;
                let dev = cl
                    .eval(tm)
                    .distance(s.cl)
                    .max(cr.eval(tm).distance(s.cr))
                    .max(cc.eval(tm).distance(s.fit_point()));
                if dev > fit_tol {
                    refined.push(tm);
                    bad = true;
                }
            }
            refined.push(*params.last().unwrap());
            if !bad || round + 1 == rounds {
                break;
            }
            params = refined;
        }
        if list.len() < 2 {
            return Err((iv.t0, Trouble::NoSolution));
        }
        let min_len = self.tol.linear * 10.0;
        if curve.length(iv) < min_len {
            return Err((iv.t0, Trouble::NoSolution));
        }
        // Extension past the ends.
        let speed0 = curve.deriv(iv.t0).length().max(1e-12);
        let speed1 = curve.deriv(iv.t1).length().max(1e-12);
        let steps = 3;
        let (mut before, mut after) = (Vec::new(), Vec::new());
        let (mut solved0, mut solved1) = (false, false);
        if ext > 0.0 {
            (before, solved0) = self.extension(false, &list, ext, steps);
            (after, solved1) = self.extension(true, &list, ext, steps);
        }
        before.reverse();
        let mut all = before;
        all.extend(list);
        all.extend(after);
        // The interpolation must also hold across the extension (a
        // radius that changes along the edge, a curved continuation):
        // refine the whole list the same way.
        if ext > 0.0 && !quick && (allow_fold || monotone(&all)) {
            for _ in 0..10 {
                let ts: Vec<f64> = all.iter().map(|s| s.t).collect();
                let fit = |pts: Vec<Point3>| Nurbs::interpolate_with_params(&pts, &ts, 3).ok();
                let (Some(cl), Some(cr), Some(cc)) = (
                    fit(all.iter().map(|s| s.cl).collect()),
                    fit(all.iter().map(|s| s.cr).collect()),
                    fit(all.iter().map(Station::fit_point).collect()),
                ) else {
                    break;
                };
                let first_in = all.iter().position(|s| s.t >= iv.t0).unwrap_or(0);
                let last_in = all
                    .iter()
                    .rposition(|s| s.t <= iv.t1)
                    .unwrap_or(all.len() - 1);
                let mut extra: Vec<Station> = Vec::new();
                for (i, w) in all.windows(2).enumerate() {
                    // The interior was refined above; only the extension
                    // and the few segments nearest the ends need checking.
                    if i >= first_in + 2 && i + 3 <= last_in {
                        continue;
                    }
                    let tm = 0.5 * (w[0].t + w[1].t);
                    if (w[1].t - w[0].t) < 1e-7 * iv.length().max(1.0) {
                        continue;
                    }
                    let s = if tm < iv.t0 {
                        self.extended(tm, &all[first_in], &all[first_in + 1], speed0, solved0)
                    } else if tm > iv.t1 {
                        self.extended(tm, &all[last_in], &all[last_in - 1], speed1, solved1)
                    } else {
                        self.solve(tm, Some((w[0].uvl, w[0].uvr)))
                            .map_err(|tr| (tm, tr))?
                    };
                    let dev = cl
                        .eval(tm)
                        .distance(s.cl)
                        .max(cr.eval(tm).distance(s.cr))
                        .max(cc.eval(tm).distance(s.fit_point()));
                    if dev > fit_tol {
                        extra.push(s);
                    }
                }
                if extra.is_empty() {
                    break;
                }
                all.extend(extra);
                all.sort_by(|a, b| a.t.total_cmp(&b.t));
            }
        }
        Ok(Stations {
            list: all,
            interval: iv,
            ball: self.section.is_ball(),
            weight_scale: 1.0,
        })
    }
}

/// The stations of one edge, in parameter order, including the extension
/// past the ends.
#[derive(Clone, Debug)]
pub(crate) struct Stations {
    pub list: Vec<Station>,
    /// The edge's own interval.
    pub interval: Interval,
    /// A fillet (true) or a chamfer.
    pub ball: bool,
    /// Rational conic weight relative to a circular section (1 = circle).
    pub weight_scale: f64,
}

impl Stations {
    /// The whole range covered, extension included.
    pub fn range(&self) -> Interval {
        Interval::raw(self.list[0].t, self.list[self.list.len() - 1].t)
    }

    /// The station nearest to `t` (for hints).
    pub fn nearest(&self, t: f64) -> &Station {
        self.list
            .iter()
            .min_by(|a, b| (a.t - t).abs().total_cmp(&(b.t - t).abs()))
            .unwrap()
    }

    /// The station at an end of the edge: `t0` or `t1`.
    pub fn at_end(&self, end: bool) -> &Station {
        let t = if end {
            self.interval.t1
        } else {
            self.interval.t0
        };
        self.nearest(t)
    }

    /// Consecutive centres advance along the edge (the spine does not fold
    /// back on itself).
    pub fn monotone(&self) -> bool {
        monotone(&self.list)
    }
}

/// Consecutive centres advance along the edge.
fn monotone(list: &[Station]) -> bool {
    list.windows(2)
        .all(|w| (w[1].center - w[0].center).dot(w[0].d) > 0.0 || w[1].t == w[0].t)
}
