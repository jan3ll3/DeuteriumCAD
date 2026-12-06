//! Shape-level edits of NURBS curves: changing the degree (exact degree
//! elevation, least-squares degree reduction), extending an end along the
//! curve's own polynomial, joining two curves end to start, and rational
//! quadratic (conic) segments by blossoming.
//!
//! The exact operations work by collocation: a curve that lies in a spline
//! space (degree and knot vector) is reproduced exactly, up to round-off, by
//! interpolating it at the Greville abscissae of that space (the
//! Schoenberg–Whitney conditions hold there, so the system is regular).
//! Degree elevation and polynomial extension produce curves of exactly that
//! kind, which keeps the code short and the results exact to about 1e-12.

use crate::linalg::solve_dense_multi;
use crate::nurbs::{Nurbs, basis_funs, find_span};
use crate::{GeomError, GeomResult};
use cad_math::{DVec4, Point3};

/// Greville abscissae of a spline space: `(k[i+1] + … + k[i+p]) / p` for
/// each of its `knots.len() - degree - 1` basis functions.
pub fn greville(degree: usize, knots: &[f64]) -> Vec<f64> {
    let n = knots.len() - degree - 1;
    if degree == 0 {
        return (0..n).map(|i| 0.5 * (knots[i] + knots[i + 1])).collect();
    }
    (0..n)
        .map(|i| knots[i + 1..=i + degree].iter().sum::<f64>() / degree as f64)
        .collect()
}

/// The distinct knots of a knot vector with their multiplicities.
pub fn knot_multiplicities(knots: &[f64]) -> Vec<(f64, usize)> {
    let mut out: Vec<(f64, usize)> = Vec::new();
    for &k in knots {
        match out.last_mut() {
            Some((v, m)) if *v == k => *m += 1,
            _ => out.push((k, 1)),
        }
    }
    out
}

/// Clamped knot vector from distinct interior knots and their
/// multiplicities, with `degree + 1` copies of each end.
fn clamped(degree: usize, t0: f64, t1: f64, interior: &[(f64, usize)]) -> Vec<f64> {
    let mut k = vec![t0; degree + 1];
    for &(v, m) in interior {
        k.extend(std::iter::repeat_n(v, m));
    }
    k.extend(std::iter::repeat_n(t1, degree + 1));
    k
}

impl Nurbs {
    /// Homogeneous point at `u`, continuing the polynomial of the first or
    /// last span past the ends of the domain (inside the domain this is
    /// [`Nurbs::eval_h`]).
    pub fn eval_h_extrapolated(&self, u: f64) -> DVec4 {
        let p = self.degree;
        let n = self.ctrl.len() - 1;
        let dom = self.domain();
        // The span whose polynomial is continued: the last non-empty span
        // past the end, the first one before the start.
        let span = if u >= dom.t1 {
            let mut s = n;
            while s > p && self.knots[s] >= self.knots[s + 1] {
                s -= 1;
            }
            s
        } else if u <= dom.t0 {
            let mut s = p;
            while s < n && self.knots[s] >= self.knots[s + 1] {
                s += 1;
            }
            s
        } else {
            find_span(n, p, u, &self.knots)
        };
        let mut nb = [0.0; 16];
        basis_funs(span, u, p, &self.knots, &mut nb);
        let mut c = DVec4::ZERO;
        for i in 0..=p {
            c += self.ctrl[span - p + i] * nb[i];
        }
        c
    }

    /// Point at `u` with the end spans continued past the domain (see
    /// [`Nurbs::eval_h_extrapolated`]).
    pub fn eval_extrapolated(&self, u: f64) -> Point3 {
        let c = self.eval_h_extrapolated(u);
        Point3::new(c.x, c.y, c.z) / c.w
    }

    /// The curve of the spline space `(degree, knots)` that interpolates the
    /// homogeneous function `f` at the space's Greville abscissae. When `f`
    /// lies in that space the result is `f` exactly (up to round-off).
    pub fn collocate(
        degree: usize,
        knots: Vec<f64>,
        f: impl Fn(f64) -> DVec4,
    ) -> GeomResult<Nurbs> {
        let n = knots.len() - degree - 1;
        if n < degree + 1 {
            return Err(GeomError::InvalidNurbs("too few control points".into()));
        }
        let params = greville(degree, &knots);
        let mut a = vec![0.0; n * n];
        let mut rhs = vec![vec![0.0; n]; 4];
        for (i, &u) in params.iter().enumerate() {
            let span = find_span(n - 1, degree, u, &knots);
            let mut nb = [0.0; 16];
            basis_funs(span, u, degree, &knots, &mut nb);
            for j in 0..=degree {
                a[i * n + span - degree + j] = nb[j];
            }
            let v = f(u);
            rhs[0][i] = v.x;
            rhs[1][i] = v.y;
            rhs[2][i] = v.z;
            rhs[3][i] = v.w;
        }
        solve_dense_multi(&a, n, &mut rhs)?;
        let ctrl = (0..n)
            .map(|i| DVec4::new(rhs[0][i], rhs[1][i], rhs[2][i], rhs[3][i]))
            .collect();
        Nurbs::new(degree, knots, ctrl)
    }

    /// The same curve with its degree raised to `degree` (exact): every
    /// distinct knot gains `degree - self.degree` copies, so the control
    /// polygon gains points and the shape does not change.
    pub fn elevated(&self, degree: usize) -> GeomResult<Nurbs> {
        let p = self.degree;
        if degree < p {
            return Err(GeomError::InvalidNurbs(
                "elevation cannot lower the degree".into(),
            ));
        }
        if degree == p {
            return Ok(self.clone());
        }
        let t = degree - p;
        let dom = self.domain();
        let mults = knot_multiplicities(&self.knots[p + 1..self.ctrl.len()]);
        let interior: Vec<(f64, usize)> = mults.iter().map(|&(v, m)| (v, m + t)).collect();
        let knots = clamped(degree, dom.t0, dom.t1, &interior);
        Nurbs::collocate(degree, knots, |u| self.eval_h(u))
    }

    /// A curve of the lower degree `degree` close to this one: each distinct
    /// interior knot loses `self.degree - degree` copies (keeping at least
    /// one), so the control polygon loses points, and the control points
    /// are the least-squares fit of the curve with the end points kept. The
    /// shape changes unless the curve was of the lower degree to begin with
    /// (an elevated curve comes back exactly).
    pub fn reduced(&self, degree: usize) -> GeomResult<Nurbs> {
        let p = self.degree;
        if degree == 0 || degree > p {
            return Err(GeomError::InvalidNurbs(
                "reduction needs a lower degree of at least 1".into(),
            ));
        }
        if degree == p {
            return Ok(self.clone());
        }
        let t = p - degree;
        let dom = self.domain();
        let mults = knot_multiplicities(&self.knots[p + 1..self.ctrl.len()]);
        let interior: Vec<(f64, usize)> = mults
            .iter()
            .map(|&(v, m)| (v, m.saturating_sub(t).max(1)))
            .collect();
        let knots = clamped(degree, dom.t0, dom.t1, &interior);
        let n = knots.len() - degree - 1;
        let first = self.eval_h(dom.t0);
        let last = self.eval_h(dom.t1);
        if n <= 2 {
            return Nurbs::new(degree, knots, vec![first, last]);
        }
        // Least squares for the interior control points; the ends are the
        // curve's ends (both curves are clamped).
        let m = n - 2;
        let samples = (40 * n).max(200);
        let mut ata = vec![0.0; m * m];
        let mut atb = vec![vec![0.0; m]; 4];
        for k in 0..=samples {
            let u = dom.lerp(k as f64 / samples as f64);
            let span = find_span(n - 1, degree, u, &knots);
            let mut nb = [0.0; 16];
            basis_funs(span, u, degree, &knots, &mut nb);
            let mut row = vec![0.0; n];
            for j in 0..=degree {
                row[span - degree + j] = nb[j];
            }
            let target = self.eval_h(u) - first * row[0] - last * row[n - 1];
            for i in 0..m {
                let ri = row[i + 1];
                if ri == 0.0 {
                    continue;
                }
                for j in 0..m {
                    ata[i * m + j] += ri * row[j + 1];
                }
                atb[0][i] += ri * target.x;
                atb[1][i] += ri * target.y;
                atb[2][i] += ri * target.z;
                atb[3][i] += ri * target.w;
            }
        }
        solve_dense_multi(&ata, m, &mut atb)?;
        let mut ctrl = Vec::with_capacity(n);
        ctrl.push(first);
        for i in 0..m {
            ctrl.push(DVec4::new(atb[0][i], atb[1][i], atb[2][i], atb[3][i]));
        }
        ctrl.push(last);
        Nurbs::new(degree, knots, ctrl)
    }

    /// The curve with degree `degree`: [`Nurbs::elevated`] when raising
    /// (exact), [`Nurbs::reduced`] when lowering (approximate).
    pub fn with_degree(&self, degree: usize) -> GeomResult<Nurbs> {
        if degree >= self.degree {
            self.elevated(degree)
        } else {
            self.reduced(degree)
        }
    }

    /// The curve with one end moved to the parameter `to` outside the
    /// domain, continuing the polynomial of the end span (the natural
    /// extension: as smooth as the polynomial, so curvature and its
    /// derivatives run on without a jump). `to > t1` extends the end,
    /// `to < t0` the start. The control polygon keeps its size; only the
    /// control points of the end span change. A `to` inside the domain
    /// gives the curve trimmed there.
    pub fn extended(&self, to: f64) -> GeomResult<Nurbs> {
        let p = self.degree;
        let dom = self.domain();
        if to >= dom.t0 && to <= dom.t1 {
            return Ok(if to - dom.t0 > dom.t1 - to {
                self.trimmed(dom.t0, to)
            } else {
                self.trimmed(to, dom.t1)
            });
        }
        let n = self.ctrl.len();
        let mults = knot_multiplicities(&self.knots[p + 1..n]);
        let knots = if to > dom.t1 {
            clamped(p, dom.t0, to, &mults)
        } else {
            clamped(p, to, dom.t1, &mults)
        };
        Nurbs::collocate(p, knots, |u| self.eval_h_extrapolated(u))
    }

    /// This curve followed by `next`, whose start must be this curve's end
    /// (same degree; `next` is reparameterised to follow on). The joint is a
    /// knot of full multiplicity, so the join is exact whatever the
    /// tangents.
    pub fn joined(&self, next: &Nurbs) -> GeomResult<Nurbs> {
        if self.degree != next.degree {
            return Err(GeomError::InvalidNurbs(
                "joined curves need the same degree".into(),
            ));
        }
        let p = self.degree;
        let d = self.domain();
        let mut next = next.clone();
        let len = next.domain().length();
        next.reparam(d.t1, d.t1 + len);
        // Both are clamped: the end knot of `self` (p + 1 copies) and the
        // start knot of `next` merge into p copies.
        let mut knots = self.knots[..self.knots.len() - 1].to_vec();
        knots.extend_from_slice(&next.knots[p + 1..]);
        let mut ctrl = self.ctrl.clone();
        let a = ctrl[ctrl.len() - 1];
        let b = next.ctrl[0];
        // The shared point, in the scale of the first curve's weight.
        let b = b * (a.w / b.w);
        let last = ctrl.len() - 1;
        ctrl[last] = (a + b) * 0.5;
        // Rescale the second curve's homogeneous points to the shared weight.
        let s = a.w / next.ctrl[0].w;
        ctrl.extend(next.ctrl[1..].iter().map(|c| *c * s));
        Nurbs::new(p, knots, ctrl)
    }

    /// The control points (dehomogenised) and normalised middle weight of
    /// the rational quadratic Bézier segment `[a, b]` of this rational
    /// quadratic Bézier (a conic arc on `[0, 1]`): blossoming gives the
    /// homogeneous points `H(a,a)`, `H(a,b)`, `H(b,b)` of the segment, which
    /// may extend past `[0, 1]` (the same conic continued). `None` when the
    /// segment is not a proper arc (a weight that is not positive: the
    /// segment would pass through infinity or wrap past half an ellipse).
    pub fn conic_segment(&self, a: f64, b: f64) -> Option<([Point3; 3], f64)> {
        if self.degree != 2 || self.ctrl.len() != 3 {
            return None;
        }
        let [h0, h1, h2] = [self.ctrl[0], self.ctrl[1], self.ctrl[2]];
        let blossom = |s: f64, t: f64| {
            h0 * ((1.0 - s) * (1.0 - t)) + h1 * ((1.0 - s) * t + s * (1.0 - t)) + h2 * (s * t)
        };
        let (q0, q1, q2) = (blossom(a, a), blossom(a, b), blossom(b, b));
        if q0.w <= 0.0 || q2.w <= 0.0 || q1.w <= 0.0 {
            return None;
        }
        let w = q1.w / (q0.w * q2.w).sqrt();
        let pt = |q: DVec4| Point3::new(q.x, q.y, q.z) / q.w;
        Some(([pt(q0), pt(q1), pt(q2)], w))
    }

    /// The rational quadratic segment `[a, b]` of a conic Bézier (see
    /// [`Nurbs::conic_segment`]) as a curve on `[a, b]` with the same
    /// parameterisation as the original (homogeneous blossom points, not
    /// normalised), for intersecting the continuation of a conic.
    pub fn conic_piece(&self, a: f64, b: f64) -> Option<Nurbs> {
        if self.degree != 2 || self.ctrl.len() != 3 || b <= a {
            return None;
        }
        let [h0, h1, h2] = [self.ctrl[0], self.ctrl[1], self.ctrl[2]];
        let blossom = |s: f64, t: f64| {
            h0 * ((1.0 - s) * (1.0 - t)) + h1 * ((1.0 - s) * t + s * (1.0 - t)) + h2 * (s * t)
        };
        let ctrl = vec![blossom(a, a), blossom(a, b), blossom(b, b)];
        Nurbs::new(2, vec![a, a, a, b, b, b], ctrl).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Vec3;

    fn wave(degree: usize) -> Nurbs {
        let pts: Vec<Point3> = [
            (0.0, 0.0),
            (10.0, 8.0),
            (20.0, -3.0),
            (30.0, 6.0),
            (42.0, 1.0),
            (50.0, 9.0),
            (61.0, -2.0),
        ]
        .iter()
        .map(|&(x, y)| Vec3::new(x, y, 0.0))
        .collect();
        Nurbs::clamped_uniform(degree, &pts).unwrap()
    }

    fn max_gap(a: &Nurbs, b: &Nurbs) -> f64 {
        let (da, db) = (a.domain(), b.domain());
        (0..=400)
            .map(|i| {
                let s = i as f64 / 400.0;
                a.eval(da.lerp(s)).distance(b.eval(db.lerp(s)))
            })
            .fold(0.0, f64::max)
    }

    #[test]
    fn elevation_keeps_the_shape_and_adds_points() {
        let c = wave(3);
        let e = c.elevated(5).unwrap();
        assert_eq!(e.degree, 5);
        assert!(e.ctrl.len() > c.ctrl.len());
        assert!(max_gap(&c, &e) < 1e-9, "{}", max_gap(&c, &e));
        // Same parameterisation too: the curves agree pointwise.
        assert!(c.eval(0.37).distance(e.eval(0.37)) < 1e-9);
    }

    #[test]
    fn reduction_of_an_elevated_curve_comes_back_exactly() {
        let c = wave(3);
        let back = c.elevated(5).unwrap().reduced(3).unwrap();
        assert_eq!(back.degree, 3);
        assert_eq!(back.ctrl.len(), c.ctrl.len());
        assert!(max_gap(&c, &back) < 1e-9);
    }

    #[test]
    fn reduction_keeps_the_ends_and_stays_close() {
        let c = wave(5);
        let r = c.reduced(3).unwrap();
        assert_eq!(r.ctrl.len(), c.ctrl.len() - 2);
        let d = c.domain();
        assert!(r.eval(d.t0).distance(c.eval(d.t0)) < 1e-12);
        assert!(r.eval(d.t1).distance(c.eval(d.t1)) < 1e-12);
        assert!(max_gap(&c, &r) < 2.0, "{}", max_gap(&c, &r));
    }

    #[test]
    fn extension_continues_the_end_polynomial() {
        let c = wave(3);
        let e = c.extended(1.3).unwrap();
        assert_eq!(e.ctrl.len(), c.ctrl.len());
        for i in 0..=50 {
            let u = 1.3 * i as f64 / 50.0;
            let want = c.eval_extrapolated(u);
            assert!(e.eval(u).distance(want) < 1e-9, "{u}");
        }
        let s = c.extended(-0.2).unwrap();
        assert!(s.eval(-0.2).distance(c.eval_extrapolated(-0.2)) < 1e-9);
        assert!(s.eval(0.5).distance(c.eval(0.5)) < 1e-9);
        // The continuation is smooth: same derivatives at the old end.
        let (a, b) = (c.derivs(1.0, 2), e.derivs(1.0, 2));
        assert!((a[1] - b[1]).length() < 1e-6 && (a[2] - b[2]).length() < 1e-5);
    }

    #[test]
    fn hermite_interpolation_meets_first_and_second_derivatives() {
        let pts: Vec<Point3> = [(0.0, 0.0), (10.0, 5.0), (20.0, 0.0), (30.0, 4.0)]
            .iter()
            .map(|&(x, y)| Vec3::new(x, y, 0.0))
            .collect();
        let d1 = vec![None, Some(Vec3::new(40.0, 0.0, 0.0)), None, None];
        let d2 = vec![None, Some(Vec3::new(0.0, -900.0, 0.0)), None, None];
        let c = Nurbs::interpolate_hermite(&pts, &d1, &d2, 3).unwrap();
        // The parameter of the second point: its chord-length fraction.
        let chords: Vec<f64> = pts.windows(2).map(|w| w[0].distance(w[1])).collect();
        let u = chords[0] / chords.iter().sum::<f64>();
        let d = c.derivs(u, 2);
        assert!(d[0].distance(pts[1]) < 1e-9);
        assert!((d[1] - d1[1].unwrap()).length() < 1e-7, "{:?}", d[1]);
        assert!((d[2] - d2[1].unwrap()).length() < 1e-6, "{:?}", d[2]);
        for (i, p) in pts.iter().enumerate() {
            assert!(c.closest_point(*p).1.distance(*p) < 1e-9, "{i}");
        }
        // Closed, with the second derivative at the seam.
        let d1 = vec![Some(Vec3::new(0.0, -60.0, 0.0)), None, None, None];
        let d2 = vec![Some(Vec3::new(500.0, 0.0, 0.0)), None, None, None];
        let c = Nurbs::interpolate_closed_hermite(&pts, &d1, &d2, 3).unwrap();
        let (a, b) = (c.derivs(0.0, 2), c.derivs(1.0, 2));
        assert!((a[2] - b[2]).length() < 1e-6 && (a[2] - d2[0].unwrap()).length() < 1e-6);
    }

    #[test]
    fn joining_two_pieces_gives_back_the_curve() {
        let c = wave(3);
        let (l, r) = c.split(0.4);
        let j = l.joined(&r).unwrap();
        assert!(max_gap(&c, &j) < 1e-9);
        assert_eq!(j.domain().t1, 1.0);
    }

    #[test]
    fn conic_segments_stay_on_the_conic() {
        // A quarter circle: weight cos 45°.
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let h = |x: f64, y: f64, w: f64| DVec4::new(x * w, y * w, 0.0, w);
        let c = Nurbs::new(
            2,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![h(1.0, 0.0, 1.0), h(1.0, 1.0, w), h(0.0, 1.0, 1.0)],
        )
        .unwrap();
        for (a, b) in [(0.0, 0.5), (0.25, 1.0), (0.0, 1.6), (-0.4, 1.0)] {
            let ([p0, p1, p2], w2) = c.conic_segment(a, b).unwrap();
            let seg = Nurbs::new(
                2,
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                vec![
                    DVec4::new(p0.x, p0.y, 0.0, 1.0),
                    DVec4::new(p1.x * w2, p1.y * w2, 0.0, w2),
                    DVec4::new(p2.x, p2.y, 0.0, 1.0),
                ],
            )
            .unwrap();
            for i in 0..=20 {
                let q = seg.eval(i as f64 / 20.0);
                assert!((q.length() - 1.0).abs() < 1e-12, "{a} {b} {q:?}");
            }
            let piece = c.conic_piece(a, b).unwrap();
            assert!(piece.eval(b).distance(p2) < 1e-12);
            assert!(piece.eval(a).distance(p0) < 1e-12);
        }
    }
}
