//! Tessellation tolerances and adaptive curve sampling.

use cad_math::{Interval, Point3};
use serde::{Deserialize, Serialize};

/// Controls how finely curves and surfaces are approximated.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TessTol {
    /// Maximum distance between the true geometry and its approximation.
    pub chord: f64,
    /// Maximum angle (radians) between adjacent approximation segments.
    pub angle: f64,
    /// Maximum segment length (`0` disables).
    pub max_len: f64,
}

impl Default for TessTol {
    fn default() -> Self {
        Self {
            chord: 0.02,
            angle: 15f64.to_radians(),
            max_len: 0.0,
        }
    }
}

impl TessTol {
    /// Coarse tolerance for interactive previews.
    pub fn coarse() -> Self {
        Self {
            chord: 0.1,
            angle: 25f64.to_radians(),
            max_len: 0.0,
        }
    }

    /// Fine tolerance for export.
    pub fn fine() -> Self {
        Self {
            chord: 0.005,
            angle: 8f64.to_radians(),
            max_len: 0.0,
        }
    }

    /// Number of segments needed to approximate a circular arc of the given
    /// radius and sweep angle.
    pub fn arc_segments(&self, radius: f64, sweep: f64) -> usize {
        let sweep = sweep.abs();
        if sweep <= 0.0 {
            return 1;
        }
        let r = radius.abs();
        let by_chord = if r <= self.chord {
            1.0
        } else {
            let d = 2.0 * (1.0 - self.chord / r).clamp(-1.0, 1.0).acos();
            if d <= 0.0 { 1.0 } else { (sweep / d).ceil() }
        };
        let by_angle = if self.angle > 0.0 {
            (sweep / self.angle).ceil()
        } else {
            1.0
        };
        let mut n = by_chord.max(by_angle).max(1.0);
        if self.max_len > 0.0 {
            n = n.max((r * sweep / self.max_len).ceil());
        }
        (n as usize).clamp(1, 100_000)
    }
}

/// About the most parameters [`adaptive_params`] returns: refinement stops
/// there, so a function whose tolerance can never be met (noise, a jump)
/// ends in a long polyline rather than in exhausting memory.
pub const MAX_PARAMS: usize = 1 << 18;

/// Adaptively samples a parametric curve on `interval` so that the chordal
/// deviation stays under the tolerance. `eval` evaluates the curve;
/// the returned parameters include both ends.
pub fn adaptive_params(
    eval: &dyn Fn(f64) -> Point3,
    interval: Interval,
    tol: &TessTol,
    min_segments: usize,
) -> Vec<f64> {
    let n0 = min_segments.max(1);
    let mut params = Vec::with_capacity(n0 * 4);
    let mut stack: Vec<(f64, f64, Point3, Point3, u32)> = Vec::new();
    let pts: Vec<(f64, Point3)> = (0..=n0)
        .map(|i| {
            let t = interval.lerp(i as f64 / n0 as f64);
            (t, eval(t))
        })
        .collect();
    params.push(interval.t0);
    for w in pts.windows(2) {
        // Depth-first refinement of each initial segment.
        stack.push((w[0].0, w[1].0, w[0].1, w[1].1, 0));
        while let Some((t0, t1, p0, p1, depth)) = stack.pop() {
            let tm = 0.5 * (t0 + t1);
            let pm = eval(tm);
            let chord = p1 - p0;
            let len2 = chord.length_squared();
            let dev = if len2 > 0.0 {
                let s = ((pm - p0).dot(chord) / len2).clamp(0.0, 1.0);
                (pm - (p0 + chord * s)).length()
            } else {
                (pm - p0).length()
            };
            // The turn between the halves, where both are long enough to
            // show it: a kink inside the chord tolerance is invisible, and
            // the zero vectors of a curve that stays put (the collapsed
            // curve of a degenerate edge) must not read as a right angle,
            // which split every segment down to the depth limit.
            let (a, b) = (pm - p0, p1 - pm);
            let (la, lb) = (a.length(), b.length());
            let ang = if la <= tol.chord || lb <= tol.chord {
                0.0
            } else {
                (a.dot(b) / (la * lb)).clamp(-1.0, 1.0).acos()
            };
            let too_long = tol.max_len > 0.0 && len2.sqrt() > tol.max_len;
            if depth < 16
                && params.len() < MAX_PARAMS
                && (dev > tol.chord || ang > tol.angle || too_long)
            {
                stack.push((tm, t1, pm, p1, depth + 1));
                stack.push((t0, tm, p0, pm, depth + 1));
            } else {
                params.push(t1);
            }
        }
    }
    params
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_math::Vec3;

    #[test]
    fn arc_counts() {
        let t = TessTol {
            chord: 0.01,
            angle: 1.0,
            max_len: 0.0,
        };
        let n = t.arc_segments(10.0, std::f64::consts::TAU);
        // sagitta per segment must be below chord tol
        let d = std::f64::consts::TAU / n as f64;
        assert!(10.0 * (1.0 - (d / 2.0).cos()) <= 0.01 + 1e-12);
        assert_eq!(TessTol::default().arc_segments(1.0, 0.0), 1);
    }

    #[test]
    fn a_curve_that_stays_put_is_not_refined() {
        // The collapsed curve of a degenerate edge: its zero-length chords
        // once read as right angles and split to the depth limit.
        let f = |_t: f64| Vec3::new(1.0, 2.0, 3.0);
        let params = adaptive_params(&f, Interval::new(0.0, 6.0), &TessTol::default(), 8);
        assert_eq!(params.len(), 9);
    }

    #[test]
    fn adaptive_parabola() {
        let f = |t: f64| Vec3::new(t, t * t, 0.0);
        let tol = TessTol {
            chord: 0.001,
            angle: 1.0,
            max_len: 0.0,
        };
        let params = adaptive_params(&f, Interval::new(-1.0, 1.0), &tol, 2);
        assert!(params.len() > 10);
        assert!(params.windows(2).all(|w| w[1] > w[0]));
        for w in params.windows(2) {
            let p0 = f(w[0]);
            let p1 = f(w[1]);
            let pm = f(0.5 * (w[0] + w[1]));
            let chord = p1 - p0;
            let s = (pm - p0).dot(chord) / chord.length_squared();
            assert!((pm - (p0 + chord * s)).length() <= 0.001 + 1e-12);
        }
    }
}
