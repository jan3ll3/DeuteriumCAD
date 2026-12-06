//! Non-uniform rational B-spline curves and surfaces (Piegl & Tiller).
//!
//! Control points are stored in homogeneous form `(w·x, w·y, w·z, w)`; 2D
//! curves use the same type with `z = 0`.

use crate::linalg::{BandMatrix, solve_dense_multi};
use crate::{GeomError, GeomResult};
use cad_math::{Aabb3, DVec4, Interval, Point3, Transform, Vec3};
use serde::{Deserialize, Serialize};

/// The most points [`Nurbs::interpolate_with_params`] interpolates: a
/// sampling that asks for more ran away (a jump, noise) and no count fits it.
pub const MAX_INTERPOLATION_POINTS: usize = 4096;

/// A NURBS curve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Nurbs {
    /// Polynomial degree `p`.
    pub degree: usize,
    /// Knot vector of length `ctrl.len() + degree + 1`, non-decreasing.
    pub knots: Vec<f64>,
    /// Homogeneous control points.
    pub ctrl: Vec<DVec4>,
}

/// Binomial coefficient table for rational derivative formulas (up to 3).
const BIN: [[f64; 4]; 4] = [
    [1.0, 0.0, 0.0, 0.0],
    [1.0, 1.0, 0.0, 0.0],
    [1.0, 2.0, 1.0, 0.0],
    [1.0, 3.0, 3.0, 1.0],
];

/// Index of the knot span containing `u` (Piegl & Tiller A2.1).
pub fn find_span(n: usize, p: usize, u: f64, knots: &[f64]) -> usize {
    // n = number of control points - 1
    if u >= knots[n + 1] {
        return n;
    }
    if u <= knots[p] {
        return p;
    }
    let (mut lo, mut hi) = (p, n + 1);
    let mut mid = (lo + hi) / 2;
    while u < knots[mid] || u >= knots[mid + 1] {
        if u < knots[mid] {
            hi = mid;
        } else {
            lo = mid;
        }
        mid = (lo + hi) / 2;
    }
    mid
}

/// Non-zero basis functions `N_{span-p..=span, p}(u)` (A2.2).
pub fn basis_funs(span: usize, u: f64, p: usize, knots: &[f64], out: &mut [f64]) {
    let mut left = [0.0; 16];
    let mut right = [0.0; 16];
    out[0] = 1.0;
    for j in 1..=p {
        left[j] = u - knots[span + 1 - j];
        right[j] = knots[span + j] - u;
        let mut saved = 0.0;
        for r in 0..j {
            let denom = right[r + 1] + left[j - r];
            let temp = if denom == 0.0 { 0.0 } else { out[r] / denom };
            out[r] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        out[j] = saved;
    }
}

/// Basis functions and their derivatives up to order `n` (A2.3).
/// Returns `ders[k][j]` for `k ≤ n`, `j ≤ p`.
pub fn ders_basis_funs(span: usize, u: f64, p: usize, n: usize, knots: &[f64]) -> Vec<Vec<f64>> {
    let n = n.min(p);
    let mut ndu = vec![vec![0.0; p + 1]; p + 1];
    let mut left = vec![0.0; p + 1];
    let mut right = vec![0.0; p + 1];
    ndu[0][0] = 1.0;
    for j in 1..=p {
        left[j] = u - knots[span + 1 - j];
        right[j] = knots[span + j] - u;
        let mut saved = 0.0;
        for r in 0..j {
            ndu[j][r] = right[r + 1] + left[j - r];
            let temp = if ndu[j][r] == 0.0 {
                0.0
            } else {
                ndu[r][j - 1] / ndu[j][r]
            };
            ndu[r][j] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        ndu[j][j] = saved;
    }
    let mut ders = vec![vec![0.0; p + 1]; n + 1];
    for j in 0..=p {
        ders[0][j] = ndu[j][p];
    }
    let mut a = vec![vec![0.0; p + 1]; 2];
    for r in 0..=p {
        let (mut s1, mut s2) = (0usize, 1usize);
        a[0][0] = 1.0;
        for k in 1..=n {
            let mut d = 0.0;
            let rk = r as isize - k as isize;
            let pk = p as isize - k as isize;
            if r >= k {
                a[s2][0] = a[s1][0] / ndu[(pk + 1) as usize][rk as usize];
                d = a[s2][0] * ndu[rk as usize][pk as usize];
            }
            let j1 = if rk >= -1 { 1 } else { (-rk) as usize };
            let j2 = if (r as isize - 1) <= pk { k - 1 } else { p - r };
            for j in j1..=j2 {
                a[s2][j] =
                    (a[s1][j] - a[s1][j - 1]) / ndu[(pk + 1) as usize][(rk + j as isize) as usize];
                d += a[s2][j] * ndu[(rk + j as isize) as usize][pk as usize];
            }
            if r as isize <= pk {
                a[s2][k] = -a[s1][k - 1] / ndu[(pk + 1) as usize][r];
                d += a[s2][k] * ndu[r][pk as usize];
            }
            ders[k][r] = d;
            std::mem::swap(&mut s1, &mut s2);
        }
    }
    let mut r = p as f64;
    for k in 1..=n {
        for j in 0..=p {
            ders[k][j] *= r;
        }
        r *= (p - k) as f64;
    }
    ders
}

/// The highest degree the allocation-free surface evaluators take; higher
/// degrees go through [`ders_basis_funs`].
const SMALL_DEGREE: usize = 15;

/// [`ders_basis_funs`] for `p ≤ 15` and `n ≤ 2` in fixed arrays: the same
/// algorithm step for step, so the values are bit for bit the same, without
/// the heap (surface evaluation is the inner loop of tessellation, offsets
/// and closest points).
fn ders_basis_small(span: usize, u: f64, p: usize, n: usize, knots: &[f64]) -> [[f64; 16]; 3] {
    let n = n.min(p).min(2);
    let mut ndu = [[0.0f64; 16]; 16];
    let mut left = [0.0f64; 16];
    let mut right = [0.0f64; 16];
    ndu[0][0] = 1.0;
    for j in 1..=p {
        left[j] = u - knots[span + 1 - j];
        right[j] = knots[span + j] - u;
        let mut saved = 0.0;
        for r in 0..j {
            ndu[j][r] = right[r + 1] + left[j - r];
            let temp = if ndu[j][r] == 0.0 {
                0.0
            } else {
                ndu[r][j - 1] / ndu[j][r]
            };
            ndu[r][j] = saved + right[r + 1] * temp;
            saved = left[j - r] * temp;
        }
        ndu[j][j] = saved;
    }
    let mut ders = [[0.0f64; 16]; 3];
    for j in 0..=p {
        ders[0][j] = ndu[j][p];
    }
    let mut a = [[0.0f64; 16]; 2];
    for r in 0..=p {
        let (mut s1, mut s2) = (0usize, 1usize);
        a[0][0] = 1.0;
        for k in 1..=n {
            let mut d = 0.0;
            let rk = r as isize - k as isize;
            let pk = p as isize - k as isize;
            if r >= k {
                a[s2][0] = a[s1][0] / ndu[(pk + 1) as usize][rk as usize];
                d = a[s2][0] * ndu[rk as usize][pk as usize];
            }
            let j1 = if rk >= -1 { 1 } else { (-rk) as usize };
            let j2 = if (r as isize - 1) <= pk { k - 1 } else { p - r };
            for j in j1..=j2 {
                a[s2][j] =
                    (a[s1][j] - a[s1][j - 1]) / ndu[(pk + 1) as usize][(rk + j as isize) as usize];
                d += a[s2][j] * ndu[(rk + j as isize) as usize][pk as usize];
            }
            if r as isize <= pk {
                a[s2][k] = -a[s1][k - 1] / ndu[(pk + 1) as usize][r];
                d += a[s2][k] * ndu[r][pk as usize];
            }
            ders[k][r] = d;
            std::mem::swap(&mut s1, &mut s2);
        }
    }
    let mut r = p as f64;
    for k in 1..=n {
        for j in 0..=p {
            ders[k][j] *= r;
        }
        r *= (p - k) as f64;
    }
    ders
}

impl Nurbs {
    /// Creates a curve from weighted control points, validating sizes.
    pub fn new(degree: usize, knots: Vec<f64>, ctrl: Vec<DVec4>) -> GeomResult<Self> {
        if degree == 0 || degree > 15 {
            return Err(GeomError::InvalidNurbs(format!(
                "unsupported degree {degree}"
            )));
        }
        if ctrl.len() < degree + 1 {
            return Err(GeomError::InvalidNurbs("too few control points".into()));
        }
        if knots.len() != ctrl.len() + degree + 1 {
            return Err(GeomError::InvalidNurbs(format!(
                "knot count {} != ctrl {} + degree {} + 1",
                knots.len(),
                ctrl.len(),
                degree
            )));
        }
        if knots.windows(2).any(|w| w[1] < w[0]) {
            return Err(GeomError::InvalidNurbs("knots not non-decreasing".into()));
        }
        if ctrl.iter().any(|c| c.w <= 0.0) {
            return Err(GeomError::InvalidNurbs("non-positive weight".into()));
        }
        Ok(Self {
            degree,
            knots,
            ctrl,
        })
    }

    /// Creates a non-rational curve from 3D control points.
    pub fn from_points(degree: usize, knots: Vec<f64>, points: &[Point3]) -> GeomResult<Self> {
        let ctrl = points
            .iter()
            .map(|p| DVec4::new(p.x, p.y, p.z, 1.0))
            .collect();
        Self::new(degree, knots, ctrl)
    }

    /// Creates a clamped uniform non-rational curve through the given control
    /// points (knots are generated).
    pub fn clamped_uniform(degree: usize, points: &[Point3]) -> GeomResult<Self> {
        let n = points.len();
        if n < degree + 1 {
            return Err(GeomError::InvalidNurbs("too few control points".into()));
        }
        let knots = clamped_uniform_knots(degree, n);
        Self::from_points(degree, knots, points)
    }

    /// Creates a Bézier segment.
    pub fn bezier(points: &[Point3]) -> GeomResult<Self> {
        let p = points.len().saturating_sub(1);
        Self::clamped_uniform(p, points)
    }

    /// Number of control points.
    #[inline]
    pub fn len(&self) -> usize {
        self.ctrl.len()
    }

    /// Always false for valid curves.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.ctrl.is_empty()
    }

    /// Parameter domain `[U_p, U_{n+1}]`.
    #[inline]
    pub fn domain(&self) -> Interval {
        Interval::raw(self.knots[self.degree], self.knots[self.ctrl.len()])
    }

    /// Dehomogenised control point `i`.
    #[inline]
    pub fn point(&self, i: usize) -> Point3 {
        let c = self.ctrl[i];
        Vec3::new(c.x, c.y, c.z) / c.w
    }

    /// Is the curve rational (any weight ≠ 1)?
    pub fn is_rational(&self) -> bool {
        self.ctrl.iter().any(|c| (c.w - 1.0).abs() > 1e-12)
    }

    /// Homogeneous point at `u`.
    pub fn eval_h(&self, u: f64) -> DVec4 {
        let p = self.degree;
        let n = self.ctrl.len() - 1;
        let u = self.domain().clamp(u);
        let span = find_span(n, p, u, &self.knots);
        let mut nb = [0.0; 16];
        basis_funs(span, u, p, &self.knots, &mut nb);
        let mut c = DVec4::ZERO;
        for i in 0..=p {
            c += self.ctrl[span - p + i] * nb[i];
        }
        c
    }

    /// Point at `u`.
    #[inline]
    pub fn eval(&self, u: f64) -> Point3 {
        let c = self.eval_h(u);
        Vec3::new(c.x, c.y, c.z) / c.w
    }

    /// Derivatives `C(u), C'(u), …, C^(d)(u)` with `d ≤ 3` (A4.2).
    pub fn derivs(&self, u: f64, d: usize) -> Vec<Vec3> {
        let d = d.min(3);
        let p = self.degree;
        let n = self.ctrl.len() - 1;
        let u = self.domain().clamp(u);
        let span = find_span(n, p, u, &self.knots);
        let du = d.min(p);
        let nd = ders_basis_funs(span, u, p, du, &self.knots);
        let mut aders = vec![DVec4::ZERO; d + 1];
        for (k, row) in nd.iter().enumerate().take(du + 1) {
            let mut v = DVec4::ZERO;
            for j in 0..=p {
                v += self.ctrl[span - p + j] * row[j];
            }
            aders[k] = v;
        }
        let mut ck = vec![Vec3::ZERO; d + 1];
        for k in 0..=d {
            let mut v = Vec3::new(aders[k].x, aders[k].y, aders[k].z);
            for i in 1..=k {
                v -= ck[k - i] * (BIN[k][i] * aders[i].w);
            }
            ck[k] = v / aders[0].w;
        }
        ck
    }

    /// First derivative.
    #[inline]
    pub fn deriv(&self, u: f64) -> Vec3 {
        self.derivs(u, 1)[1]
    }

    /// Is the curve closed (first and last points coincide)?
    pub fn is_closed(&self, tol: f64) -> bool {
        let d = self.domain();
        self.eval(d.t0).distance(self.eval(d.t1)) <= tol
    }

    /// Conservative bounding box (hull of the control points).
    pub fn bbox(&self) -> Aabb3 {
        Aabb3::from_points((0..self.ctrl.len()).map(|i| self.point(i)))
    }

    /// Conservative bounding box of the curve over `[a, b]`: the hull of
    /// the control net of that stretch alone (a stretch of a long curve
    /// has the box of its stretch). Only the control points whose basis
    /// functions reach the stretch are trimmed.
    pub fn bbox_over(&self, a: f64, b: f64) -> Aabb3 {
        let d = self.domain();
        let (a, b) = (a.min(b).max(d.t0), a.max(b).min(d.t1));
        if a >= b || (a <= d.t0 && b >= d.t1) {
            return self.bbox();
        }
        let p = self.degree;
        let k = &self.knots;
        let n = self.ctrl.len();
        // Basis function i is non-zero on (k[i], k[i + p + 1]).
        let first = (0..n).find(|&i| k[i + p + 1] > a).unwrap_or(0);
        let last = (0..n).rev().find(|&i| k[i] < b).unwrap_or(n - 1);
        if last < first + p {
            return self.bbox();
        }
        let local = Nurbs {
            degree: p,
            knots: k[first..=last + p + 1].to_vec(),
            ctrl: self.ctrl[first..=last].to_vec(),
        };
        local.trimmed(a, b).bbox()
    }

    /// Inserts knot `u` `r` times (A5.1). Returns the number actually
    /// inserted (limited so multiplicity does not exceed the degree).
    pub fn insert_knot(&mut self, u: f64, r: usize) -> usize {
        let p = self.degree;
        let n = self.ctrl.len() - 1;
        let dom = self.domain();
        if u <= dom.t0 || u >= dom.t1 {
            return 0;
        }
        let k = find_span(n, p, u, &self.knots);
        let s = self.knots.iter().filter(|&&x| x == u).count();
        let r = r.min(p.saturating_sub(s));
        if r == 0 {
            return 0;
        }
        let mp = n + p + 1;
        let mut uq = vec![0.0; mp + r + 1];
        let mut qw = vec![DVec4::ZERO; n + r + 1];
        uq[..=k].copy_from_slice(&self.knots[..=k]);
        for i in 1..=r {
            uq[k + i] = u;
        }
        uq[(k + 1 + r)..=(mp + r)].copy_from_slice(&self.knots[(k + 1)..=mp]);
        qw[..=(k - p)].copy_from_slice(&self.ctrl[..=(k - p)]);
        for i in (k - s)..=n {
            qw[i + r] = self.ctrl[i];
        }
        let mut rw: Vec<DVec4> = (0..=(p - s)).map(|i| self.ctrl[k - p + i]).collect();
        let mut l = 0;
        for j in 1..=r {
            l = k - p + j;
            for i in 0..=(p - j - s) {
                let alpha = (u - self.knots[l + i]) / (self.knots[i + k + 1] - self.knots[l + i]);
                rw[i] = rw[i + 1] * alpha + rw[i] * (1.0 - alpha);
            }
            qw[l] = rw[0];
            qw[k + r - j - s] = rw[p - j - s];
        }
        for i in (l + 1)..(k - s) {
            qw[i] = rw[i - l];
        }
        self.knots = uq;
        self.ctrl = qw;
        r
    }

    /// Splits the curve at `u` into `[t0, u]` and `[u, t1]`.
    pub fn split(&self, u: f64) -> (Nurbs, Nurbs) {
        let p = self.degree;
        let mut c = self.clone();
        let dom = c.domain();
        let u = dom.clamp(u);
        let existing = c.knots.iter().filter(|&&x| x == u).count();
        c.insert_knot(u, p.saturating_sub(existing));
        // Find the first index of u in the knot vector.
        let first = c.knots.iter().position(|&x| x == u).unwrap_or(p);
        // Left curve: knots[..first+p] + [u], ctrl[..first]
        let mut lk: Vec<f64> = c.knots[..first + p].to_vec();
        lk.push(u);
        let lc = c.ctrl[..first].to_vec();
        let mut rk: Vec<f64> = vec![u];
        rk.extend_from_slice(&c.knots[first..]);
        let rc = c.ctrl[first - 1..].to_vec();
        // Guard: the right curve must have knots len = ctrl + p + 1
        let left = Nurbs {
            degree: p,
            knots: lk,
            ctrl: lc,
        };
        let right = Nurbs {
            degree: p,
            knots: rk,
            ctrl: rc,
        };
        (left, right)
    }

    /// The curve restricted to `[a, b]`.
    pub fn trimmed(&self, a: f64, b: f64) -> Nurbs {
        let dom = self.domain();
        let (a, b) = (dom.clamp(a), dom.clamp(b));
        let right = if a > dom.t0 {
            self.split(a).1
        } else {
            self.clone()
        };
        if b < dom.t1 { right.split(b).0 } else { right }
    }

    /// The same curve traversed in the opposite direction.
    pub fn reversed(&self) -> Nurbs {
        let dom = self.domain();
        let knots = self
            .knots
            .iter()
            .rev()
            .map(|&k| dom.t0 + dom.t1 - k)
            .collect();
        let ctrl = self.ctrl.iter().rev().copied().collect();
        Nurbs {
            degree: self.degree,
            knots,
            ctrl,
        }
    }

    /// Applies an affine transform.
    pub fn transformed(&self, t: &Transform) -> Nurbs {
        let ctrl = self
            .ctrl
            .iter()
            .map(|c| {
                let p = t.point(Vec3::new(c.x, c.y, c.z) / c.w);
                DVec4::new(p.x * c.w, p.y * c.w, p.z * c.w, c.w)
            })
            .collect();
        Nurbs {
            degree: self.degree,
            knots: self.knots.clone(),
            ctrl,
        }
    }

    /// Reparameterises linearly so the domain becomes `[a, b]`.
    pub fn reparam(&mut self, a: f64, b: f64) {
        let dom = self.domain();
        let l = dom.length();
        if l <= 0.0 {
            return;
        }
        for k in &mut self.knots {
            *k = a + (*k - dom.t0) / l * (b - a);
        }
    }

    /// Closest point on the curve to `p`: returns `(u, point)`. Uses sampled
    /// seeds followed by Newton iteration.
    pub fn closest_point(&self, p: Point3) -> (f64, Point3) {
        let dom = self.domain();
        let samples = (self.ctrl.len() * 4).max(16);
        let mut best_u = dom.t0;
        let mut best_d = f64::INFINITY;
        for i in 0..=samples {
            let u = dom.lerp(i as f64 / samples as f64);
            let d = self.eval(u).distance_squared(p);
            if d < best_d {
                best_d = d;
                best_u = u;
            }
        }
        let mut u = best_u;
        for _ in 0..30 {
            let d = self.derivs(u, 2);
            let diff = d[0] - p;
            let f = d[1].dot(diff);
            let fp = d[2].dot(diff) + d[1].length_squared();
            if fp.abs() < 1e-300 {
                break;
            }
            let step = f / fp;
            let nu = dom.clamp(u - step);
            if (nu - u).abs() <= 1e-14 * dom.length().max(1.0) {
                u = nu;
                break;
            }
            u = nu;
            if f.abs() <= 1e-16 {
                break;
            }
        }
        let cand = self.eval(u);
        if cand.distance_squared(p) <= best_d {
            (u, cand)
        } else {
            (best_u, self.eval(best_u))
        }
    }

    /// Global interpolation of a cubic (or lower, when few points) B-spline
    /// through the points with chord-length parameterisation (A9.1).
    pub fn interpolate(points: &[Point3], degree: usize) -> GeomResult<Nurbs> {
        let n = points.len();
        if n < 2 {
            return Err(GeomError::InvalidNurbs("need at least two points".into()));
        }
        let p = degree.clamp(1, n - 1);
        // Chord length parameters.
        let mut params = vec![0.0; n];
        let mut total = 0.0;
        for i in 1..n {
            total += points[i].distance(points[i - 1]);
            params[i] = total;
        }
        if total <= 0.0 {
            return Err(GeomError::Degenerate(
                "coincident interpolation points".into(),
            ));
        }
        for t in &mut params {
            *t /= total;
        }
        let knots = averaged_knots(p, &params);
        let mut a = vec![0.0; n * n];
        for (i, &u) in params.iter().enumerate() {
            let span = find_span(n - 1, p, u, &knots);
            let mut nb = [0.0; 16];
            basis_funs(span, u, p, &knots, &mut nb);
            for j in 0..=p {
                a[i * n + span - p + j] = nb[j];
            }
        }
        let mut rhs = vec![
            points.iter().map(|q| q.x).collect::<Vec<_>>(),
            points.iter().map(|q| q.y).collect::<Vec<_>>(),
            points.iter().map(|q| q.z).collect::<Vec<_>>(),
        ];
        solve_dense_multi(&a, n, &mut rhs)?;
        let ctrl = (0..n)
            .map(|i| DVec4::new(rhs[0][i], rhs[1][i], rhs[2][i], 1.0))
            .collect();
        Ok(Nurbs {
            degree: p,
            knots,
            ctrl,
        })
    }

    /// Global interpolation through `points` (chord-length parameters) with
    /// a first derivative prescribed at some of them: `derivs[i]` is the
    /// derivative at point `i` with respect to the normalised parameter
    /// (`u` in `[0, 1]`, so a unit tangent times the total chord length is
    /// the natural speed). Every prescribed derivative adds a control point
    /// and an equation; the knots average the parameter list with those
    /// parameters doubled. Without derivatives this is [`Nurbs::interpolate`].
    pub fn interpolate_with_derivs(
        points: &[Point3],
        derivs: &[Option<Vec3>],
        degree: usize,
    ) -> GeomResult<Nurbs> {
        let none = vec![None; points.len()];
        Self::interpolate_hermite(points, derivs, &none, degree)
    }

    /// Global interpolation through `points` (chord-length parameters) with
    /// first derivatives `d1` and second derivatives `d2` prescribed at some
    /// of them (with respect to the normalised parameter, see
    /// [`Nurbs::interpolate_with_derivs`]). Every prescribed derivative adds
    /// a control point and an equation; the knots average the parameter list
    /// with those parameters repeated once per derivative.
    pub fn interpolate_hermite(
        points: &[Point3],
        d1: &[Option<Vec3>],
        d2: &[Option<Vec3>],
        degree: usize,
    ) -> GeomResult<Nurbs> {
        let n = points.len();
        if n < 2 || d1.len() != n || d2.len() != n {
            return Err(GeomError::InvalidNurbs("bad interpolation input".into()));
        }
        let k = d1.iter().chain(d2).filter(|d| d.is_some()).count();
        if k == 0 {
            return Self::interpolate(points, degree);
        }
        let total_n = n + k;
        let p = degree.clamp(1, total_n - 1);
        let mut params = vec![0.0; n];
        let mut total = 0.0;
        for i in 1..n {
            total += points[i].distance(points[i - 1]);
            params[i] = total;
        }
        if total <= 0.0 {
            return Err(GeomError::Degenerate(
                "coincident interpolation points".into(),
            ));
        }
        for t in &mut params {
            *t /= total;
        }
        // The parameters with the derivative points repeated.
        let mut ext = Vec::with_capacity(total_n);
        for (i, &u) in params.iter().enumerate() {
            ext.push(u);
            if d1[i].is_some() {
                ext.push(u);
            }
            if d2[i].is_some() {
                ext.push(u);
            }
        }
        let knots = averaged_knots(p, &ext);
        let mut a = vec![0.0; total_n * total_n];
        let mut rhs = vec![vec![0.0; total_n]; 3];
        let mut row = 0;
        for (i, &u) in params.iter().enumerate() {
            let span = find_span(total_n - 1, p, u, &knots);
            let ders = ders_basis_funs(span, u, p, 2, &knots);
            let mut put = |order: usize, v: Vec3, row: &mut usize| {
                for j in 0..=p {
                    a[*row * total_n + span - p + j] = ders.get(order).map_or(0.0, |d| d[j]);
                }
                rhs[0][*row] = v.x;
                rhs[1][*row] = v.y;
                rhs[2][*row] = v.z;
                *row += 1;
            };
            put(0, points[i], &mut row);
            if let Some(d) = d1[i] {
                put(1, d, &mut row);
            }
            if let Some(d) = d2[i] {
                put(2, d, &mut row);
            }
        }
        solve_dense_multi(&a, total_n, &mut rhs)?;
        let ctrl = (0..total_n)
            .map(|i| DVec4::new(rhs[0][i], rhs[1][i], rhs[2][i], 1.0))
            .collect();
        Ok(Nurbs {
            degree: p,
            knots,
            ctrl,
        })
    }

    /// A closed curve through `points` (the first is not repeated), smooth
    /// where it closes: the interpolation of the loop with the same
    /// derivative at both ends of the seam (the chord direction from the
    /// last point to the second, as a periodic spline would have it).
    /// `derivs` may prescribe further derivatives (index 0 sets the seam's).
    pub fn interpolate_closed(
        points: &[Point3],
        derivs: &[Option<Vec3>],
        degree: usize,
    ) -> GeomResult<Nurbs> {
        let none = vec![None; points.len()];
        Self::interpolate_closed_hermite(points, derivs, &none, degree)
    }

    /// [`Nurbs::interpolate_closed`] with second derivatives prescribed at
    /// some points too (index 0: the seam, on both sides).
    pub fn interpolate_closed_hermite(
        points: &[Point3],
        derivs: &[Option<Vec3>],
        d2: &[Option<Vec3>],
        degree: usize,
    ) -> GeomResult<Nurbs> {
        let n = points.len();
        if n < 3 || derivs.len() != n || d2.len() != n {
            return Err(GeomError::InvalidNurbs(
                "a closed interpolation needs three points".into(),
            ));
        }
        let mut loop_pts = points.to_vec();
        loop_pts.push(points[0]);
        let total: f64 = loop_pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        if total <= 0.0 {
            return Err(GeomError::Degenerate(
                "coincident interpolation points".into(),
            ));
        }
        let seam = derivs[0].unwrap_or_else(|| {
            let (prev, next) = (points[n - 1], points[1]);
            let gap = prev.distance(points[0]) + points[0].distance(next);
            if gap > 0.0 {
                (next - prev) * (total / gap)
            } else {
                Vec3::ZERO
            }
        });
        let mut d = derivs.to_vec();
        d[0] = Some(seam);
        d.push(Some(seam));
        let mut dd = d2.to_vec();
        dd.push(d2[0]);
        Self::interpolate_hermite(&loop_pts, &d, &dd, degree)
    }

    /// Signed curvature of a planar (x, y) curve at `u`: positive where it
    /// turns counter-clockwise.
    pub fn curvature_2d(&self, u: f64) -> f64 {
        let d = self.derivs(u, 2);
        let (d1, d2) = (d[1], d[2]);
        let speed = (d1.x * d1.x + d1.y * d1.y).sqrt();
        if speed <= f64::MIN_POSITIVE {
            return 0.0;
        }
        (d1.x * d2.y - d1.y * d2.x) / speed.powi(3)
    }

    /// Interpolation with prescribed parameter values for each point.
    /// Refuses more than [`MAX_INTERPOLATION_POINTS`] points.
    pub fn interpolate_with_params(
        points: &[Point3],
        params: &[f64],
        degree: usize,
    ) -> GeomResult<Nurbs> {
        let n = points.len();
        if n < 2 || params.len() != n {
            return Err(GeomError::InvalidNurbs("bad interpolation input".into()));
        }
        // A count past this is a sampling that ran away.
        if n > MAX_INTERPOLATION_POINTS {
            return Err(GeomError::InvalidNurbs(format!(
                "too many points to interpolate ({n}, at most {MAX_INTERPOLATION_POINTS})"
            )));
        }
        let p = degree.clamp(1, n - 1);
        let t0 = params[0];
        let t1 = params[n - 1];
        if t1 <= t0 {
            return Err(GeomError::InvalidNurbs("params not increasing".into()));
        }
        let norm: Vec<f64> = params.iter().map(|t| (t - t0) / (t1 - t0)).collect();
        let mut knots = averaged_knots(p, &norm);
        // Row i holds the p + 1 basis functions of its span, so the
        // collocation matrix is banded: a dense one took n² memory (128 MB
        // per call at the cap, per thread when faces are fitted in
        // parallel) for the same pivots and products.
        let rows: Vec<(usize, [f64; 16])> = norm
            .iter()
            .map(|&u| {
                let span = find_span(n - 1, p, u, &knots);
                let mut nb = [0.0; 16];
                basis_funs(span, u, p, &knots, &mut nb);
                (span - p, nb)
            })
            .collect();
        let kl = (0..n)
            .map(|i| i.saturating_sub(rows[i].0))
            .max()
            .unwrap_or(0);
        let ku = (0..n)
            .map(|i| (rows[i].0 + p).saturating_sub(i))
            .max()
            .unwrap_or(0);
        let mut a = BandMatrix::new(n, kl, ku);
        for (i, (first, nb)) in rows.iter().enumerate() {
            for (j, &v) in nb.iter().take(p + 1).enumerate() {
                a.set(i, first + j, v);
            }
        }
        let mut rhs = vec![
            points.iter().map(|q| q.x).collect::<Vec<_>>(),
            points.iter().map(|q| q.y).collect::<Vec<_>>(),
            points.iter().map(|q| q.z).collect::<Vec<_>>(),
        ];
        a.solve_multi(&mut rhs)?;
        let ctrl = (0..n)
            .map(|i| DVec4::new(rhs[0][i], rhs[1][i], rhs[2][i], 1.0))
            .collect();
        for k in &mut knots {
            *k = t0 + *k * (t1 - t0);
        }
        Ok(Nurbs {
            degree: p,
            knots,
            ctrl,
        })
    }
}

/// Clamped uniform knot vector for `n` control points of degree `p`.
pub fn clamped_uniform_knots(p: usize, n: usize) -> Vec<f64> {
    let m = n + p + 1;
    let inner = n - p - 1;
    let mut knots = Vec::with_capacity(m);
    knots.extend(std::iter::repeat_n(0.0, p + 1));
    for i in 1..=inner {
        knots.push(i as f64 / (inner + 1) as f64);
    }
    knots.extend(std::iter::repeat_n(1.0, p + 1));
    knots
}

/// Knot vector by averaging parameters (Piegl & Tiller eq. 9.8).
pub fn averaged_knots(p: usize, params: &[f64]) -> Vec<f64> {
    let n = params.len();
    let m = n + p + 1;
    let mut knots = vec![0.0; m];
    for k in knots.iter_mut().skip(n).take(p + 1) {
        *k = 1.0;
    }
    for j in 1..(n - p) {
        let s: f64 = params[j..j + p].iter().sum();
        knots[j + p] = s / p as f64;
    }
    knots
}

/// A NURBS surface with control net `ctrl[i * nv + j]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NurbsSurface {
    /// Degree in `u`.
    pub degree_u: usize,
    /// Degree in `v`.
    pub degree_v: usize,
    /// Knots in `u` (length `nu + degree_u + 1`).
    pub knots_u: Vec<f64>,
    /// Knots in `v` (length `nv + degree_v + 1`).
    pub knots_v: Vec<f64>,
    /// Number of control points in `u`.
    pub nu: usize,
    /// Number of control points in `v`.
    pub nv: usize,
    /// Homogeneous control net, row-major by `u`.
    pub ctrl: Vec<DVec4>,
}

impl NurbsSurface {
    /// Creates a surface, validating sizes.
    pub fn new(
        degree_u: usize,
        degree_v: usize,
        knots_u: Vec<f64>,
        knots_v: Vec<f64>,
        nu: usize,
        nv: usize,
        ctrl: Vec<DVec4>,
    ) -> GeomResult<Self> {
        if ctrl.len() != nu * nv {
            return Err(GeomError::InvalidNurbs("control net size".into()));
        }
        if knots_u.len() != nu + degree_u + 1 || knots_v.len() != nv + degree_v + 1 {
            return Err(GeomError::InvalidNurbs("knot vector sizes".into()));
        }
        if nu < degree_u + 1 || nv < degree_v + 1 || degree_u == 0 || degree_v == 0 {
            return Err(GeomError::InvalidNurbs("degree/control count".into()));
        }
        Ok(Self {
            degree_u,
            degree_v,
            knots_u,
            knots_v,
            nu,
            nv,
            ctrl,
        })
    }

    /// Bilinear (degree 1×1) patch through four corner points.
    pub fn bilinear(p00: Point3, p10: Point3, p01: Point3, p11: Point3) -> Self {
        let h = |p: Point3| DVec4::new(p.x, p.y, p.z, 1.0);
        Self {
            degree_u: 1,
            degree_v: 1,
            knots_u: vec![0.0, 0.0, 1.0, 1.0],
            knots_v: vec![0.0, 0.0, 1.0, 1.0],
            nu: 2,
            nv: 2,
            ctrl: vec![h(p00), h(p01), h(p10), h(p11)],
        }
    }

    /// Parameter domains.
    pub fn domain(&self) -> (Interval, Interval) {
        (
            Interval::raw(self.knots_u[self.degree_u], self.knots_u[self.nu]),
            Interval::raw(self.knots_v[self.degree_v], self.knots_v[self.nv]),
        )
    }

    /// Dehomogenised control point.
    #[inline]
    pub fn point(&self, i: usize, j: usize) -> Point3 {
        let c = self.ctrl[i * self.nv + j];
        Vec3::new(c.x, c.y, c.z) / c.w
    }

    /// Surface point.
    pub fn eval(&self, u: f64, v: f64) -> Point3 {
        match self.derivs_small(u, v, 0) {
            Some(s) => s[0][0],
            None => self.derivs_general(u, v, 0)[0][0],
        }
    }

    /// Partial derivatives `S_{k,l}` for `k + l ≤ d`, `d ≤ 2` (A3.6 + A4.4).
    pub fn derivs(&self, u: f64, v: f64, d: usize) -> Vec<Vec<Vec3>> {
        let d = d.min(2);
        match self.derivs_small(u, v, d) {
            Some(s) => s[..=d].iter().map(|row| row[..=d].to_vec()).collect(),
            None => self.derivs_general(u, v, d),
        }
    }

    /// [`Self::derivs`] without the heap for degrees up to 15 (`None`
    /// above): the same arithmetic in the same order, so bit for bit the
    /// same values.
    fn derivs_small(&self, u: f64, v: f64, d: usize) -> Option<[[Vec3; 3]; 3]> {
        let (pu, pv) = (self.degree_u, self.degree_v);
        if pu > SMALL_DEGREE || pv > SMALL_DEGREE {
            return None;
        }
        let d = d.min(2);
        let (du, dv) = self.domain();
        let u = du.clamp(u);
        let v = dv.clamp(v);
        let su = find_span(self.nu - 1, pu, u, &self.knots_u);
        let sv = find_span(self.nv - 1, pv, v, &self.knots_v);
        let nu = ders_basis_small(su, u, pu, d, &self.knots_u);
        let nvb = ders_basis_small(sv, v, pv, d, &self.knots_v);
        let dku = d.min(pu);
        let dkv = d.min(pv);
        // Homogeneous derivatives
        let mut a = [[DVec4::ZERO; 3]; 3];
        for k in 0..=dku {
            let mut temp = [DVec4::ZERO; 16];
            for (s, t) in temp.iter_mut().enumerate().take(pv + 1) {
                for r in 0..=pu {
                    *t += self.ctrl[(su - pu + r) * self.nv + (sv - pv + s)] * nu[k][r];
                }
            }
            for l in 0..=(d - k).min(dkv) {
                let mut v4 = DVec4::ZERO;
                for s in 0..=pv {
                    v4 += temp[s] * nvb[l][s];
                }
                a[k][l] = v4;
            }
        }
        // Rational conversion (A4.4)
        let mut skl = [[Vec3::ZERO; 3]; 3];
        for k in 0..=d {
            for l in 0..=(d - k) {
                let mut vv = Vec3::new(a[k][l].x, a[k][l].y, a[k][l].z);
                for j in 1..=l {
                    vv -= skl[k][l - j] * (BIN[l][j] * a[0][j].w);
                }
                for i in 1..=k {
                    vv -= skl[k - i][l] * (BIN[k][i] * a[i][0].w);
                    let mut v2 = Vec3::ZERO;
                    for j in 1..=l {
                        v2 += skl[k - i][l - j] * (BIN[l][j] * a[i][j].w);
                    }
                    vv -= v2 * BIN[k][i];
                }
                skl[k][l] = vv / a[0][0].w;
            }
        }
        Some(skl)
    }

    /// [`Self::derivs`] for any degree (heap-allocated work arrays).
    fn derivs_general(&self, u: f64, v: f64, d: usize) -> Vec<Vec<Vec3>> {
        let d = d.min(2);
        let (du, dv) = self.domain();
        let u = du.clamp(u);
        let v = dv.clamp(v);
        let (pu, pv) = (self.degree_u, self.degree_v);
        let su = find_span(self.nu - 1, pu, u, &self.knots_u);
        let sv = find_span(self.nv - 1, pv, v, &self.knots_v);
        let nu = ders_basis_funs(su, u, pu, d, &self.knots_u);
        let nvb = ders_basis_funs(sv, v, pv, d, &self.knots_v);
        let dku = d.min(pu);
        let dkv = d.min(pv);
        // Homogeneous derivatives
        let mut a = vec![vec![DVec4::ZERO; d + 1]; d + 1];
        for k in 0..=dku {
            let mut temp = vec![DVec4::ZERO; pv + 1];
            for (s, t) in temp.iter_mut().enumerate() {
                for r in 0..=pu {
                    *t += self.ctrl[(su - pu + r) * self.nv + (sv - pv + s)] * nu[k][r];
                }
            }
            for l in 0..=(d - k).min(dkv) {
                let mut v4 = DVec4::ZERO;
                for s in 0..=pv {
                    v4 += temp[s] * nvb[l][s];
                }
                a[k][l] = v4;
            }
        }
        // Rational conversion (A4.4)
        let mut skl = vec![vec![Vec3::ZERO; d + 1]; d + 1];
        for k in 0..=d {
            for l in 0..=(d - k) {
                let mut vv = Vec3::new(a[k][l].x, a[k][l].y, a[k][l].z);
                for j in 1..=l {
                    vv -= skl[k][l - j] * (BIN[l][j] * a[0][j].w);
                }
                for i in 1..=k {
                    vv -= skl[k - i][l] * (BIN[k][i] * a[i][0].w);
                    let mut v2 = Vec3::ZERO;
                    for j in 1..=l {
                        v2 += skl[k - i][l - j] * (BIN[l][j] * a[i][j].w);
                    }
                    vv -= v2 * BIN[k][i];
                }
                skl[k][l] = vv / a[0][0].w;
            }
        }
        skl
    }

    /// Unit normal (`S_u × S_v` normalised), or zero at singularities.
    pub fn normal(&self, u: f64, v: f64) -> Vec3 {
        match self.derivs_small(u, v, 1) {
            Some(d) => d[1][0].cross(d[0][1]).normalize_or_zero(),
            None => {
                let d = self.derivs_general(u, v, 1);
                d[1][0].cross(d[0][1]).normalize_or_zero()
            }
        }
    }

    /// Conservative bounding box.
    pub fn bbox(&self) -> Aabb3 {
        Aabb3::from_points(
            (0..self.nu)
                .flat_map(|i| (0..self.nv).map(move |j| (i, j)))
                .map(|(i, j)| self.point(i, j)),
        )
    }

    /// Applies an affine transform.
    pub fn transformed(&self, t: &Transform) -> Self {
        let ctrl = self
            .ctrl
            .iter()
            .map(|c| {
                let p = t.point(Vec3::new(c.x, c.y, c.z) / c.w);
                DVec4::new(p.x * c.w, p.y * c.w, p.z * c.w, c.w)
            })
            .collect();
        Self {
            ctrl,
            ..self.clone()
        }
    }

    /// Closest point by a global grid search followed by Newton iteration.
    /// Returns `(u, v)`.
    pub fn closest_point(&self, p: Point3) -> (f64, f64) {
        self.closest_point_in(p, &self.seed_grid())
    }

    /// The grid [`NurbsSurface::closest_point`] seeds its search from:
    /// `(u, v, point)` at three samples per control point in each
    /// direction. Evaluating it is nearly all of the cost of a search, so
    /// callers projecting many points onto one surface build it once and
    /// use [`NurbsSurface::closest_point_in`].
    pub fn seed_grid(&self) -> Vec<(f64, f64, Point3)> {
        let (du, dv) = self.domain();
        let (nu, nv) = ((self.nu * 3).max(8), (self.nv * 3).max(8));
        let mut grid = Vec::with_capacity((nu + 1) * (nv + 1));
        for i in 0..=nu {
            for j in 0..=nv {
                let u = du.lerp(i as f64 / nu as f64);
                let v = dv.lerp(j as f64 / nv as f64);
                grid.push((u, v, self.eval(u, v)));
            }
        }
        grid
    }

    /// [`NurbsSurface::closest_point`] seeded from a grid built by
    /// [`NurbsSurface::seed_grid`] (the same result).
    pub fn closest_point_in(&self, p: Point3, grid: &[(f64, f64, Point3)]) -> (f64, f64) {
        let (du, dv) = self.domain();
        let mut best = (du.t0, dv.t0);
        let mut best_d = f64::INFINITY;
        for &(u, v, q) in grid {
            let d = q.distance_squared(p);
            if d < best_d {
                best_d = d;
                best = (u, v);
            }
        }
        let (u, v) = self.closest_point_seeded(p, best);
        if self.eval(u, v).distance_squared(p) <= best_d {
            (u, v)
        } else {
            best
        }
    }

    /// Closest point by Newton iteration from a seed, staying on the local
    /// branch (used to track curves continuously across seams).
    pub fn closest_point_seeded(&self, p: Point3, seed: (f64, f64)) -> (f64, f64) {
        let (du, dv) = self.domain();
        let (mut u, mut v) = (du.clamp(seed.0), dv.clamp(seed.1));
        // Rounding of the coordinates: steps and distance changes below it
        // are noise.
        let noise = 1e-13 * (1.0 + p.abs().max_element());
        // The last point the iteration stepped from, and its distance.
        let mut from: Option<(f64, f64, f64)> = None;
        for _ in 0..60 {
            let d = self.derivs(u, v, 2);
            let r = d[0][0] - p;
            let dist = r.length();
            if let Some((fu, fv, fd)) = from
                && dist > fd + noise
            {
                // The step went uphill (it overshot a strongly curved
                // patch): take half of it.
                u = 0.5 * (u + fu);
                v = 0.5 * (v + fv);
                continue;
            }
            from = Some((u, v, dist));
            let su = d[1][0];
            let sv = d[0][1];
            let f = cad_math::Vec2::new(su.dot(r), sv.dot(r));
            let (g11, g12, g22) = (su.length_squared(), su.dot(sv), sv.length_squared());
            let j11 = g11 + r.dot(d[2][0]);
            let j12 = g12 + r.dot(d[1][1]);
            let j22 = g22 + r.dot(d[0][2]);
            let det = j11 * j22 - j12 * j12;
            // Newton on the squared distance where its Hessian is positive
            // definite; elsewhere (off a strongly curved patch, where Newton
            // cycled until the iteration limit) the Gauss-Newton matrix,
            // whose step always descends.
            let (a11, a12, a22, adet) = if j11 > 0.0 && det > 0.0 {
                (j11, j12, j22, det)
            } else {
                (g11, g12, g22, g11 * g22 - g12 * g12)
            };
            let (mut dlt_u, mut dlt_v) = if adet.abs() < 1e-300 {
                // Gradient step fallback.
                (f.x / g11.max(1e-300), f.y / g22.max(1e-300))
            } else {
                (
                    (a22 * f.x - a12 * f.y) / adet,
                    (-a12 * f.x + a11 * f.y) / adet,
                )
            };
            // A step out of the domain is clamped; the other parameter then
            // takes its own one-dimensional step (solved jointly it assumed
            // the clamped one moves, and crept along the boundary until the
            // iteration limit).
            let out_u = !du.contains(u - dlt_u, 0.0);
            let out_v = !dv.contains(v - dlt_v, 0.0);
            if out_u && !out_v && a22 > 0.0 {
                dlt_v = f.y / a22;
            } else if out_v && !out_u && a11 > 0.0 {
                dlt_u = f.x / a11;
            }
            let nu2 = du.clamp(u - dlt_u);
            let nv2 = dv.clamp(v - dlt_v);
            let moved = (nu2 - u).abs() + (nv2 - v).abs();
            // Converged once the step on the surface is down to the
            // rounding of the coordinates: later steps only wander in the
            // noise (with coordinates in the thousands of millimetres they
            // never met the 1e-14 bound, and nearly every search ran all
            // 60 iterations). The step must also be small in parameters,
            // so a short step across a collapsed row (a pole) goes on.
            let step = (su * (nu2 - u) + sv * (nv2 - v)).length();
            u = nu2;
            v = nv2;
            if moved <= 1e-14 || (step <= noise && moved <= 1e-9 * (1.0 + u.abs() + v.abs())) {
                return (u, v);
            }
        }
        // Out of iterations: the better of the last point and the last one
        // stepped from.
        match from {
            Some((fu, fv, fd)) if self.eval(u, v).distance(p) > fd => (fu, fv),
            _ => (u, v),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpolation_refuses_a_runaway_sampling() {
        let n = MAX_INTERPOLATION_POINTS + 1;
        let pts: Vec<Point3> = (0..n).map(|i| Point3::new(i as f64, 0.0, 0.0)).collect();
        let params: Vec<f64> = (0..n).map(|i| i as f64).collect();
        assert!(Nurbs::interpolate_with_params(&pts, &params, 3).is_err());
        assert!(Nurbs::interpolate_with_params(&pts[..9], &params[..9], 3).is_ok());
    }

    /// The box over a stretch holds the stretch, is the trimmed curve's,
    /// and is much smaller than the whole curve's.
    #[test]
    fn box_over_a_stretch() {
        let pts: Vec<Point3> = (0..40)
            .map(|i| {
                let a = i as f64 * 0.16;
                Point3::new(50.0 * a.cos(), 30.0 * a.sin(), 0.1 * i as f64)
            })
            .collect();
        let c = Nurbs::interpolate(&pts, 3).unwrap();
        let d = c.domain();
        let (a, b) = (d.lerp(0.3), d.lerp(0.42));
        let bb = c.bbox_over(a, b);
        for i in 0..=100 {
            let p = c.eval(a + (b - a) * i as f64 / 100.0);
            assert!(bb.contains(p, 1e-9), "{p:?} {bb:?}");
        }
        let t = c.trimmed(a, b).bbox();
        assert!(t.min.distance(bb.min) < 1e-9 && t.max.distance(bb.max) < 1e-9);
        assert!(bb.diagonal() < 0.3 * c.bbox().diagonal());
        // Reversed or past the ends: the same as clamped; the whole domain:
        // the whole box.
        assert_eq!(c.bbox_over(b, a), bb);
        assert_eq!(c.bbox_over(d.t0 - 1.0, d.t1 + 1.0), c.bbox());
    }

    #[test]
    fn bezier_matches_bernstein() {
        let pts = [
            Vec3::ZERO,
            Vec3::new(1.0, 2.0, 0.0),
            Vec3::new(3.0, 2.0, 0.0),
            Vec3::new(4.0, 0.0, 0.0),
        ];
        let c = Nurbs::bezier(&pts).unwrap();
        let t: f64 = 0.3;
        let b = |i: usize| BIN[3][i] * t.powi(i as i32) * (1.0 - t).powi(3 - i as i32);
        let expect = pts[0] * b(0) + pts[1] * b(1) + pts[2] * b(2) + pts[3] * b(3);
        assert!(c.eval(t).distance(expect) < 1e-12);
        // Derivative by finite differences
        let h = 1e-6;
        let fd = (c.eval(t + h) - c.eval(t - h)) / (2.0 * h);
        assert!(c.deriv(t).distance(fd) < 1e-6);
        let d2 = c.derivs(t, 2)[2];
        let fd2 = (c.eval(t + h) - c.eval(t) * 2.0 + c.eval(t - h)) / (h * h);
        assert!(d2.distance(fd2) < 1e-3);
    }

    #[test]
    fn rational_circle_quarter() {
        // Quarter circle as a rational quadratic Bézier.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let ctrl = vec![
            DVec4::new(1.0, 0.0, 0.0, 1.0),
            DVec4::new(w, w, 0.0, w),
            DVec4::new(0.0, 1.0, 0.0, 1.0),
        ];
        let c = Nurbs::new(2, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0], ctrl).unwrap();
        for i in 0..=10 {
            let p = c.eval(i as f64 / 10.0);
            assert!((p.length() - 1.0).abs() < 1e-12);
        }
        let (u, q) = c.closest_point(Vec3::new(2.0, 2.0, 0.0));
        assert!(q.distance(Vec3::new(w, w, 0.0)) < 1e-9, "{q:?} at {u}");
    }

    #[test]
    fn knot_insert_and_split_preserve_shape() {
        let pts: Vec<Vec3> = (0..7)
            .map(|i| Vec3::new(i as f64, (i as f64).sin(), (i as f64 * 0.5).cos()))
            .collect();
        let c = Nurbs::clamped_uniform(3, &pts).unwrap();
        let mut c2 = c.clone();
        c2.insert_knot(0.37, 2);
        assert_eq!(c2.ctrl.len(), c.ctrl.len() + 2);
        for i in 0..=20 {
            let t = i as f64 / 20.0;
            assert!(c.eval(t).distance(c2.eval(t)) < 1e-10);
        }
        let (l, r) = c.split(0.37);
        assert!((l.domain().t1 - 0.37).abs() < 1e-15 && (r.domain().t0 - 0.37).abs() < 1e-15);
        for i in 0..=10 {
            let t = 0.37 * i as f64 / 10.0;
            assert!(l.eval(t).distance(c.eval(t)) < 1e-10, "left at {t}");
            let t = 0.37 + (1.0 - 0.37) * i as f64 / 10.0;
            assert!(r.eval(t).distance(c.eval(t)) < 1e-10, "right at {t}");
        }
        let tr = c.trimmed(0.2, 0.8);
        assert!(tr.eval(0.5).distance(c.eval(0.5)) < 1e-10);
        let rev = c.reversed();
        assert!(rev.eval(0.25).distance(c.eval(0.75)) < 1e-10);
    }

    #[test]
    fn interpolation_passes_through_points() {
        let pts: Vec<Vec3> = (0..9)
            .map(|i| Vec3::new(i as f64, (i as f64 * 0.7).sin() * 2.0, 0.0))
            .collect();
        let c = Nurbs::interpolate(&pts, 3).unwrap();
        for p in &pts {
            let (_, q) = c.closest_point(*p);
            assert!(q.distance(*p) < 1e-9);
        }
        let c2 = Nurbs::interpolate(&pts[..2], 3).unwrap();
        assert_eq!(c2.degree, 1);
        assert!(c2.eval(0.5).distance((pts[0] + pts[1]) * 0.5) < 1e-12);
    }

    #[test]
    fn surface_eval_and_normal() {
        let s = NurbsSurface::bilinear(
            Vec3::ZERO,
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(2.0, 3.0, 0.0),
        );
        assert!(s.eval(0.5, 0.5).distance(Vec3::new(1.0, 1.5, 0.0)) < 1e-12);
        assert!(s.normal(0.3, 0.7).distance(Vec3::Z) < 1e-12);
        let (u, v) = s.closest_point(Vec3::new(0.5, 1.5, 4.0));
        assert!((u - 0.25).abs() < 1e-9 && (v - 0.5).abs() < 1e-9);
        let d = s.derivs(0.5, 0.5, 2);
        assert!(d[1][0].distance(Vec3::new(2.0, 0.0, 0.0)) < 1e-12);
        assert!(d[0][1].distance(Vec3::new(0.0, 3.0, 0.0)) < 1e-12);
    }

    /// A point whose foot lies past the edge `u = 0` of a skewed flat patch
    /// `S(u, v) = (u + v/2, v, 0)`: the nearest point of the patch is the
    /// corner `(0, 0)`. Solving for both parameters and clamping `u` left
    /// `v` where the joint step put it, at `(0, 0.5)`.
    #[test]
    fn seeded_projection_past_an_edge_moves_along_it() {
        let s = NurbsSurface::bilinear(
            Vec3::ZERO,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.5, 1.0, 0.0),
            Vec3::new(1.5, 1.0, 0.0),
        );
        let (u, v) = s.closest_point_seeded(Vec3::new(-1.0, 0.5, 0.3), (0.5, 0.5));
        assert!(u.abs() < 1e-12 && v.abs() < 1e-9, "({u}, {v})");
    }

    /// A point beyond the axis of a quarter cylinder (radius 10, from the
    /// x axis to the y axis) is farthest from the middle of the arc and
    /// nearest to its ends. Newton from just past the middle went to the
    /// farthest point; the search must go downhill to the nearer end.
    #[test]
    fn seeded_projection_goes_downhill_on_a_curved_patch() {
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let mut ctrl = Vec::new();
        for (x, y, wt) in [(10.0, 0.0, 1.0), (10.0, 10.0, w), (0.0, 10.0, 1.0)] {
            for z in [0.0, 10.0] {
                ctrl.push(DVec4::new(x * wt, y * wt, z * wt, wt));
            }
        }
        let s = NurbsSurface::new(
            2,
            1,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
            3,
            2,
            ctrl,
        )
        .unwrap();
        let p = Vec3::new(-3.0, -3.0, 5.0);
        let seed = (0.6, 0.5);
        let (u, v) = s.closest_point_seeded(p, seed);
        let d = s.eval(u, v).distance(p);
        assert!(
            d < s.eval(seed.0, seed.1).distance(p),
            "went uphill to ({u}, {v})"
        );
        assert!(
            (u - 1.0).abs() < 1e-9 && (v - 0.5).abs() < 1e-9,
            "({u}, {v})"
        );
        assert!((d - 178f64.sqrt()).abs() < 1e-9, "{d}");
    }

    #[test]
    fn interpolation_takes_prescribed_derivatives() {
        let pts = [
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(10.0, 5.0, 0.0),
            Point3::new(20.0, 0.0, 0.0),
            Point3::new(30.0, 8.0, 0.0),
        ];
        let total: f64 = pts.windows(2).map(|w| w[0].distance(w[1])).sum();
        // Horizontal at the second point, straight down at the end.
        let d = [
            None,
            Some(Vec3::X * total),
            None,
            Some(Vec3::new(0.0, -1.0, 0.0) * total),
        ];
        let c = Nurbs::interpolate_with_derivs(&pts, &d, 3).unwrap();
        assert_eq!(c.len(), 6);
        // Through every point, with the tangents asked for.
        let mut u = 0.0;
        let mut params = vec![0.0];
        for w in pts.windows(2) {
            u += w[0].distance(w[1]) / total;
            params.push(u);
        }
        for (i, p) in pts.iter().enumerate() {
            assert!(c.eval(params[i]).distance(*p) < 1e-9, "point {i}");
        }
        let t1 = c.deriv(params[1]).normalize();
        assert!(t1.distance(Vec3::X) < 1e-9, "{t1:?}");
        let t3 = c.deriv(params[3]).normalize();
        assert!(t3.distance(Vec3::new(0.0, -1.0, 0.0)) < 1e-9, "{t3:?}");
        // No derivative: the plain interpolation.
        let plain = Nurbs::interpolate_with_derivs(&pts, &[None; 4], 3).unwrap();
        assert_eq!(plain, Nurbs::interpolate(&pts, 3).unwrap());
    }

    #[test]
    fn a_closed_interpolation_is_smooth_where_it_closes() {
        let pts = [
            Point3::new(20.0, 20.0, 0.0),
            Point3::new(80.0, 30.0, 0.0),
            Point3::new(60.0, 50.0, 0.0),
            Point3::new(10.0, 70.0, 0.0),
        ];
        let c = Nurbs::interpolate_closed(&pts, &[None; 4], 3).unwrap();
        let iv = c.domain();
        assert!(c.eval(iv.t0).distance(pts[0]) < 1e-9);
        assert!(c.eval(iv.t1).distance(pts[0]) < 1e-9);
        let (a, b) = (c.deriv(iv.t0), c.deriv(iv.t1));
        assert!(a.distance(b) < 1e-6, "{a:?} {b:?}");
        // The curvature of a circle-like loop is positive (counter-clockwise
        // here) and finite.
        let k = c.curvature_2d(0.5 * (iv.t0 + iv.t1));
        assert!(k.is_finite());
    }

    #[test]
    fn curvature_of_a_quarter_circle_arc() {
        // The rational quadratic quarter circle of radius 2.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let c = Nurbs::new(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![
                DVec4::new(2.0, 0.0, 0.0, 1.0),
                DVec4::new(2.0 * w, 2.0 * w, 0.0, w),
                DVec4::new(0.0, 2.0, 0.0, 1.0),
            ],
        )
        .unwrap();
        for u in [0.0, 0.3, 0.7, 1.0] {
            assert!((c.curvature_2d(u) - 0.5).abs() < 1e-9, "{u}");
        }
    }

    /// The allocation-free surface evaluators give the general path's
    /// values bit for bit: rational and polynomial nets, degrees 1 to 5,
    /// clamped and interior knots, on and off the knots.
    #[test]
    fn small_surface_derivs_match_the_general_path_exactly() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let knots = |n: usize, p: usize| -> Vec<f64> {
            let inner = n - p - 1;
            let mut k = vec![0.0; p + 1];
            for i in 1..=inner {
                k.push(i as f64 / (inner + 1) as f64);
            }
            k.extend(std::iter::repeat_n(1.0, p + 1));
            k
        };
        for (pu, pv, nu, nv, rational) in [
            (1, 1, 2, 2, false),
            (3, 3, 4, 4, false),
            (3, 1, 9, 2, false),
            (2, 3, 7, 5, true),
            (5, 4, 8, 6, true),
            (3, 3, 12, 9, true),
        ] {
            let ctrl: Vec<DVec4> = (0..nu * nv)
                .map(|_| {
                    let w = if rational { 0.5 + rnd() } else { 1.0 };
                    DVec4::new(rnd() * w, rnd() * w, rnd() * w, w)
                })
                .collect();
            let s = NurbsSurface::new(pu, pv, knots(nu, pu), knots(nv, pv), nu, nv, ctrl).unwrap();
            let mut params: Vec<(f64, f64)> = (0..40).map(|_| (rnd(), rnd())).collect();
            params.extend([(0.0, 0.0), (1.0, 1.0), (0.5, 0.25), (-0.1, 1.2)]);
            for (u, v) in params {
                for d in 0..=2 {
                    let a = s.derivs_small(u, v, d).unwrap();
                    let b = s.derivs_general(u, v, d);
                    for k in 0..=d {
                        for l in 0..=(d - k) {
                            assert_eq!(a[k][l], b[k][l], "p {pu}x{pv} d {d} at ({u}, {v})");
                        }
                    }
                }
                let n = s.derivs_general(u, v, 1);
                assert_eq!(s.normal(u, v), n[1][0].cross(n[0][1]).normalize_or_zero());
                assert_eq!(s.eval(u, v), s.derivs_general(u, v, 0)[0][0]);
            }
        }
    }

    /// A wavy 7 x 6 bicubic patch for the closest-point tests.
    fn wavy_patch() -> NurbsSurface {
        let (nu, nv) = (7, 6);
        let knots = |n: usize| clamped_uniform_knots(3, n);
        let ctrl: Vec<DVec4> = (0..nu * nv)
            .map(|k| {
                let (i, j) = ((k / nv) as f64, (k % nv) as f64);
                DVec4::new(
                    i * 2.0,
                    j * 2.0,
                    (i * 1.3).sin() * (j * 0.9).cos() * 1.5,
                    1.0,
                )
            })
            .collect();
        NurbsSurface::new(3, 3, knots(nu), knots(nv), nu, nv, ctrl).unwrap()
    }

    #[test]
    fn closest_point_from_a_kept_grid_is_the_same() {
        let s = wavy_patch();
        let grid = s.seed_grid();
        for k in 0..60 {
            let t = k as f64 * 0.37;
            let p = Point3::new(
                t.sin() * 6.0 + 6.0,
                t.cos() * 5.0 + 5.0,
                (t * 3.1).sin() * 3.0,
            );
            assert_eq!(s.closest_point(p), s.closest_point_in(p, &grid), "at {p:?}");
        }
    }

    #[test]
    fn closest_point_near_with_a_seed_grid_is_the_same() {
        use crate::surface::{SeedGrid, Surface};
        let n = wavy_patch();
        let s = Surface::BSpline(n.clone());
        let grid = SeedGrid::default();
        let mut hint = cad_math::Vec2::new(0.1, 0.1);
        for k in 0..=80 {
            // A path over the patch, on it every other step and up to
            // 0.3 off it in between (the global fallback runs there).
            let (u, v) = (k as f64 / 80.0, 0.5 + 0.4 * (k as f64 * 0.2).sin());
            let off = if k % 2 == 0 { 0.0 } else { 0.3 };
            let p = n.eval(u, v) + n.normal(u, v) * off;
            let a = s.closest_point_near(p, hint);
            let b = s.closest_point_near_in(p, hint, &grid);
            assert_eq!(a, b, "step {k}");
            if off == 0.0 {
                assert!(n.eval(a.x, a.y).distance(p) < 1e-9, "step {k}");
            }
            hint = a;
        }
    }

    #[test]
    fn interpolation_of_thousands_of_points_is_banded() {
        // 4000 points: a dense collocation matrix would take 128 MB.
        let n = 4000;
        let params: Vec<f64> = (0..n)
            .map(|i| (i as f64 / (n - 1) as f64).powf(1.3) * 9.0)
            .collect();
        let pts: Vec<Point3> = params
            .iter()
            .map(|&t| Point3::new(t, t.sin() * 2.0, (t * 0.7).cos()))
            .collect();
        let c = Nurbs::interpolate_with_params(&pts, &params, 3).unwrap();
        for (t, p) in params.iter().zip(&pts).step_by(97) {
            assert!(c.eval(*t).distance(*p) < 1e-9, "at {t}");
        }
    }
}
