//! Closed parameter intervals.

use serde::{Deserialize, Serialize};

/// A closed interval `[t0, t1]` of curve/surface parameters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Interval {
    /// Lower bound.
    pub t0: f64,
    /// Upper bound.
    pub t1: f64,
}

impl Interval {
    /// The unit interval `[0, 1]`.
    pub const UNIT: Interval = Interval { t0: 0.0, t1: 1.0 };

    /// Creates an interval; the bounds are ordered.
    #[inline]
    pub fn new(a: f64, b: f64) -> Self {
        if a <= b {
            Self { t0: a, t1: b }
        } else {
            Self { t0: b, t1: a }
        }
    }

    /// Creates an interval without ordering the bounds.
    #[inline]
    pub const fn raw(t0: f64, t1: f64) -> Self {
        Self { t0, t1 }
    }

    /// Length of the interval.
    #[inline]
    pub fn length(&self) -> f64 {
        self.t1 - self.t0
    }

    /// Midpoint of the interval.
    #[inline]
    pub fn mid(&self) -> f64 {
        0.5 * (self.t0 + self.t1)
    }

    /// Maps `s ∈ [0,1]` to the interval.
    #[inline]
    pub fn lerp(&self, s: f64) -> f64 {
        self.t0 + (self.t1 - self.t0) * s
    }

    /// Maps a parameter in the interval to `[0,1]`.
    #[inline]
    pub fn unlerp(&self, t: f64) -> f64 {
        let l = self.length();
        if l == 0.0 { 0.0 } else { (t - self.t0) / l }
    }

    /// Does the interval contain `t` (with tolerance)?
    #[inline]
    pub fn contains(&self, t: f64, tol: f64) -> bool {
        t >= self.t0 - tol && t <= self.t1 + tol
    }

    /// Clamps `t` to the interval.
    #[inline]
    pub fn clamp(&self, t: f64) -> f64 {
        t.clamp(self.t0, self.t1)
    }

    /// Intersection of two intervals, if non-empty.
    pub fn intersect(&self, other: &Interval) -> Option<Interval> {
        let t0 = self.t0.max(other.t0);
        let t1 = self.t1.min(other.t1);
        if t0 <= t1 {
            Some(Interval { t0, t1 })
        } else {
            None
        }
    }

    /// Smallest interval containing both.
    pub fn union(&self, other: &Interval) -> Interval {
        Interval {
            t0: self.t0.min(other.t0),
            t1: self.t1.max(other.t1),
        }
    }

    /// Is the interval degenerate (zero or negative length within `tol`)?
    #[inline]
    pub fn is_degenerate(&self, tol: f64) -> bool {
        self.length() <= tol
    }

    /// Expands both ends by `d`.
    #[inline]
    pub fn expanded(&self, d: f64) -> Interval {
        Interval {
            t0: self.t0 - d,
            t1: self.t1 + d,
        }
    }

    /// `n + 1` evenly spaced samples including both ends.
    pub fn samples(&self, n: usize) -> impl Iterator<Item = f64> + '_ {
        let n = n.max(1);
        (0..=n).map(move |i| self.lerp(i as f64 / n as f64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        let i = Interval::new(3.0, 1.0);
        assert_eq!(i.t0, 1.0);
        assert_eq!(i.length(), 2.0);
        assert_eq!(i.lerp(0.5), 2.0);
        assert_eq!(i.unlerp(2.0), 0.5);
        assert!(i.contains(1.0, 0.0));
        assert!(!i.contains(3.1, 0.05));
        assert_eq!(
            i.intersect(&Interval::new(2.0, 5.0)),
            Some(Interval::new(2.0, 3.0))
        );
        assert_eq!(i.intersect(&Interval::new(4.0, 5.0)), None);
        assert_eq!(i.samples(2).collect::<Vec<_>>(), vec![1.0, 2.0, 3.0]);
    }
}
