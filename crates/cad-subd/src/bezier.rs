//! Bicubic Bézier patches: evaluation and closest points.

use cad_math::{Point3, Vec3};

/// Cubic Bernstein basis values at `t`.
#[inline]
pub fn bernstein(t: f64) -> [f64; 4] {
    let s = 1.0 - t;
    [s * s * s, 3.0 * t * s * s, 3.0 * t * t * s, t * t * t]
}

/// First derivatives of the cubic Bernstein basis.
#[inline]
pub fn bernstein_d(t: f64) -> [f64; 4] {
    let s = 1.0 - t;
    [
        -3.0 * s * s,
        3.0 * s * s - 6.0 * t * s,
        6.0 * t * s - 3.0 * t * t,
        3.0 * t * t,
    ]
}

/// Second derivatives of the cubic Bernstein basis.
#[inline]
pub fn bernstein_dd(t: f64) -> [f64; 4] {
    [6.0 * (1.0 - t), -12.0 + 18.0 * t, 6.0 - 18.0 * t, 6.0 * t]
}

/// Point of a patch (`b[i * 4 + j]`, `i` along `u`).
pub fn eval(b: &[Point3; 16], u: f64, v: f64) -> Point3 {
    let (bu, bv) = (bernstein(u), bernstein(v));
    let mut p = Point3::ZERO;
    for i in 0..4 {
        for j in 0..4 {
            p += b[i * 4 + j] * (bu[i] * bv[j]);
        }
    }
    p
}

/// Point, first and second derivatives: (S, Su, Sv, Suu, Suv, Svv).
pub fn derivs(b: &[Point3; 16], u: f64, v: f64) -> [Vec3; 6] {
    let (bu, bv) = (bernstein(u), bernstein(v));
    let (du, dv) = (bernstein_d(u), bernstein_d(v));
    let (ddu, ddv) = (bernstein_dd(u), bernstein_dd(v));
    let mut out = [Vec3::ZERO; 6];
    for i in 0..4 {
        for j in 0..4 {
            let p = b[i * 4 + j];
            out[0] += p * (bu[i] * bv[j]);
            out[1] += p * (du[i] * bv[j]);
            out[2] += p * (bu[i] * dv[j]);
            out[3] += p * (ddu[i] * bv[j]);
            out[4] += p * (du[i] * dv[j]);
            out[5] += p * (bu[i] * ddv[j]);
        }
    }
    out
}

/// The parameters of the point of the patch closest to `p`, by Newton from
/// `seed`, kept inside the unit square. Returns (u, v, distance).
pub fn closest(b: &[Point3; 16], p: Point3, seed: (f64, f64)) -> (f64, f64, f64) {
    let (mut u, mut v) = seed;
    for _ in 0..20 {
        let d = derivs(b, u, v);
        let r = d[0] - p;
        let fu = d[1].dot(r);
        let fv = d[2].dot(r);
        let a11 = d[1].length_squared() + r.dot(d[3]);
        let a12 = d[1].dot(d[2]) + r.dot(d[4]);
        let a22 = d[2].length_squared() + r.dot(d[5]);
        let det = a11 * a22 - a12 * a12;
        let (du, dv) = if det.abs() > 1e-30 && a11 > 0.0 && a22 > 0.0 {
            ((a22 * fu - a12 * fv) / det, (a11 * fv - a12 * fu) / det)
        } else {
            // Gradient step.
            let s = 1.0 / (d[1].length_squared() + d[2].length_squared()).max(1e-30);
            (fu * s, fv * s)
        };
        let (nu, nv) = ((u - du).clamp(0.0, 1.0), (v - dv).clamp(0.0, 1.0));
        let moved = (nu - u).abs() + (nv - v).abs();
        u = nu;
        v = nv;
        if moved < 1e-10 {
            break;
        }
    }
    (u, v, eval(b, u, v).distance(p))
}
