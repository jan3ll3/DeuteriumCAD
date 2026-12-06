//! Adaptive fitting of sampled functions to interpolating B-splines.

use crate::nurbs::{MAX_INTERPOLATION_POINTS, Nurbs};
use crate::tess::{TessTol, adaptive_params};
use cad_math::{Interval, Point3};

/// `params` with at most [`MAX_INTERPOLATION_POINTS`] entries, both ends
/// kept: a sampling that far past a smooth curve's needs is a function no
/// count would fit (a jump, noise), and the interpolation refuses more.
fn thinned(params: Vec<f64>) -> Vec<f64> {
    let n = params.len();
    if n <= MAX_INTERPOLATION_POINTS {
        return params;
    }
    let last = n - 1;
    (0..MAX_INTERPOLATION_POINTS)
        .map(|i| params[i * last / (MAX_INTERPOLATION_POINTS - 1)])
        .collect()
}

/// Samples `f` over `interval` adaptively and interpolates a cubic B-spline
/// whose maximum deviation from `f` (checked at sample midpoints) is at most
/// `tol`. Returns the curve and the parameters used. The curve keeps the
/// original parameterisation of `f`.
pub fn interpolate_fn(
    f: &dyn Fn(f64) -> Point3,
    interval: Interval,
    tol: f64,
    min_segments: usize,
) -> (Nurbs, Vec<f64>) {
    let tt = TessTol {
        chord: tol * 0.5,
        angle: 20f64.to_radians(),
        max_len: 0.0,
    };
    let mut params = thinned(adaptive_params(f, interval, &tt, min_segments.max(2)));
    for _round in 0..6 {
        let pts: Vec<Point3> = params.iter().map(|&t| f(t)).collect();
        let curve = match Nurbs::interpolate_with_params(&pts, &params, 3) {
            Ok(c) => c,
            Err(_) => return (linear_fallback(f, interval), vec![interval.t0, interval.t1]),
        };
        let mut refined = Vec::with_capacity(params.len() * 2);
        let mut bad = false;
        for w in params.windows(2) {
            refined.push(w[0]);
            let tm = 0.5 * (w[0] + w[1]);
            let dev = curve.eval(tm).distance(f(tm));
            if dev > tol && (w[1] - w[0]) > 1e-9 * interval.length().max(1.0) {
                refined.push(tm);
                bad = true;
            }
        }
        refined.push(*params.last().unwrap());
        if !bad {
            return (curve, params);
        }
        params = thinned(refined);
    }
    let pts: Vec<Point3> = params.iter().map(|&t| f(t)).collect();
    let curve = Nurbs::interpolate_with_params(&pts, &params, 3)
        .unwrap_or_else(|_| linear_fallback(f, interval));
    (curve, params)
}

fn linear_fallback(f: &dyn Fn(f64) -> Point3, interval: Interval) -> Nurbs {
    let mut c = Nurbs::clamped_uniform(1, &[f(interval.t0), f(interval.t1)]).unwrap();
    c.reparam(interval.t0, interval.t1);
    c
}

/// Interpolates a cubic B-spline through points with given parameters;
/// degenerates to lower degree for few points.
pub fn interpolate_points(points: &[Point3], params: &[f64]) -> Option<Nurbs> {
    Nurbs::interpolate_with_params(points, params, 3).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Vec3;

    #[test]
    fn a_constant_function_fits_at_once() {
        let at = Vec3::new(1.0, 2.0, 3.0);
        let (c, params) = interpolate_fn(&|_t: f64| at, Interval::new(0.0, 6.0), 1e-6, 8);
        assert_eq!(params.len(), 9);
        assert!(c.eval(2.5).distance(at) < 1e-9);
    }

    #[test]
    fn a_sampling_that_ran_away_is_thinned() {
        let n = MAX_INTERPOLATION_POINTS * 3 + 7;
        let params: Vec<f64> = (0..n).map(|i| i as f64).collect();
        let thin = thinned(params.clone());
        assert_eq!(thin.len(), MAX_INTERPOLATION_POINTS);
        assert_eq!((thin[0], *thin.last().unwrap()), (0.0, (n - 1) as f64));
        assert!(thin.windows(2).all(|w| w[1] > w[0]));
        assert_eq!(thinned(params[..100].to_vec()).len(), 100);
    }

    #[test]
    fn fits_helix_within_tolerance() {
        let f = |t: f64| Vec3::new(t.cos() * 5.0, t.sin() * 5.0, t);
        let iv = Interval::new(0.0, 6.0);
        let (c, params) = interpolate_fn(&f, iv, 1e-4, 4);
        assert!(params.len() >= 5);
        for i in 0..=200 {
            let t = iv.lerp(i as f64 / 200.0);
            assert!(c.eval(t).distance(f(t)) < 2e-4, "deviation at {t}");
        }
        assert!((c.domain().t0 - 0.0).abs() < 1e-12 && (c.domain().t1 - 6.0).abs() < 1e-12);
    }
}
