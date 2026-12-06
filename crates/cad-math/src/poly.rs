//! Real roots of low degree polynomials with Newton polishing.
//!
//! Used by analytic intersections (line/circle, line/sphere, ray/torus,
//! circle/torus) where closed forms exist. Roots are returned sorted and
//! deduplicated within a tolerance.

/// Small root container (at most four real roots).
pub type Roots = smallvec_like::Roots;

mod smallvec_like {
    /// Fixed-capacity root list.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Roots {
        buf: [f64; 4],
        len: u8,
    }

    impl Roots {
        /// Empty list.
        pub const fn new() -> Self {
            Self {
                buf: [0.0; 4],
                len: 0,
            }
        }
        /// Appends a root (ignored beyond four).
        pub fn push(&mut self, r: f64) {
            if (self.len as usize) < 4 {
                self.buf[self.len as usize] = r;
                self.len += 1;
            }
        }
        /// Number of roots.
        pub fn len(&self) -> usize {
            self.len as usize
        }
        /// Is the list empty?
        pub fn is_empty(&self) -> bool {
            self.len == 0
        }
        /// Slice of roots.
        pub fn as_slice(&self) -> &[f64] {
            &self.buf[..self.len as usize]
        }
        /// Mutable slice of roots.
        pub fn as_mut_slice(&mut self) -> &mut [f64] {
            &mut self.buf[..self.len as usize]
        }
        /// Iterator over roots.
        pub fn iter(&self) -> impl Iterator<Item = f64> + '_ {
            self.as_slice().iter().copied()
        }
        /// Sorts ascending and merges roots closer than `eps`.
        pub fn sort_dedup(&mut self, eps: f64) {
            let n = self.len as usize;
            let s = &mut self.buf[..n];
            s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mut out = Roots::new();
            for &r in s.iter() {
                if out.is_empty() || (r - out.buf[out.len() - 1]).abs() > eps {
                    out.push(r);
                }
            }
            *self = out;
        }
    }

    impl std::ops::Index<usize> for Roots {
        type Output = f64;
        fn index(&self, i: usize) -> &f64 {
            &self.as_slice()[i]
        }
    }
}

/// Real roots of `a·x² + b·x + c = 0`. Degenerates gracefully to a linear
/// equation when `a` is zero.
pub fn solve_quadratic(a: f64, b: f64, c: f64) -> Roots {
    let mut r = Roots::new();
    if a == 0.0 {
        if b != 0.0 {
            r.push(-c / b);
        }
        return r;
    }
    let disc = b * b - 4.0 * a * c;
    if disc < 0.0 {
        // Treat near-tangent cases as a double root.
        let scale = (b * b).max((4.0 * a * c).abs()).max(1.0);
        if disc > -1e-14 * scale {
            r.push(-b / (2.0 * a));
        }
        return r;
    }
    let sq = disc.sqrt();
    // Numerically stable form (avoids cancellation).
    let q = -0.5 * (b + b.signum_nonzero() * sq);
    if q == 0.0 {
        r.push(0.0);
        return r;
    }
    r.push(q / a);
    r.push(c / q);
    r.sort_dedup(0.0);
    r
}

trait SignumNonZero {
    fn signum_nonzero(self) -> f64;
}
impl SignumNonZero for f64 {
    fn signum_nonzero(self) -> f64 {
        if self < 0.0 { -1.0 } else { 1.0 }
    }
}

/// Real roots of `a·x³ + b·x² + c·x + d = 0`.
pub fn solve_cubic(a: f64, b: f64, c: f64, d: f64) -> Roots {
    if a == 0.0 {
        return solve_quadratic(b, c, d);
    }
    let (b, c, d) = (b / a, c / a, d / a);
    // Depressed cubic t³ + p t + q = 0 with x = t - b/3.
    let b3 = b / 3.0;
    let p = c - b * b3;
    let q = 2.0 * b3 * b3 * b3 - b3 * c + d;
    let mut r = Roots::new();
    let disc = q * q / 4.0 + p * p * p / 27.0;
    if disc > 0.0 {
        let sq = disc.sqrt();
        let u = (-q / 2.0 + sq).cbrt();
        let v = (-q / 2.0 - sq).cbrt();
        r.push(u + v - b3);
    } else if disc == 0.0 {
        if q == 0.0 {
            r.push(-b3);
        } else {
            let u = (-q / 2.0).cbrt();
            r.push(2.0 * u - b3);
            r.push(-u - b3);
        }
    } else {
        // Three real roots (trigonometric method).
        let m = 2.0 * (-p / 3.0).sqrt();
        let theta = ((3.0 * q) / (p * m)).clamp(-1.0, 1.0).acos() / 3.0;
        let tau = std::f64::consts::TAU / 3.0;
        r.push(m * theta.cos() - b3);
        r.push(m * (theta - tau).cos() - b3);
        r.push(m * (theta + tau).cos() - b3);
    }
    polish(&mut r, &[1.0, b, c, d]);
    r.sort_dedup(1e-12 * (1.0 + b.abs() + c.abs() + d.abs()));
    r
}

/// Real roots of `a·x⁴ + b·x³ + c·x² + d·x + e = 0` (Ferrari's method with
/// Newton polishing).
pub fn solve_quartic(a: f64, b: f64, c: f64, d: f64, e: f64) -> Roots {
    if a == 0.0 {
        return solve_cubic(b, c, d, e);
    }
    let (b, c, d, e) = (b / a, c / a, d / a, e / a);
    // Depress: x = y - b/4
    let b4 = b / 4.0;
    let p = c - 6.0 * b4 * b4;
    let q = d - 2.0 * c * b4 + 8.0 * b4 * b4 * b4;
    let r0 = e - d * b4 + c * b4 * b4 - 3.0 * b4 * b4 * b4 * b4;
    let mut roots = Roots::new();
    if q.abs() < 1e-14 * (1.0 + p.abs() + r0.abs()) {
        // Biquadratic y⁴ + p y² + r = 0
        for z in solve_quadratic(1.0, p, r0).iter() {
            if z >= 0.0 {
                let s = z.sqrt();
                roots.push(s - b4);
                roots.push(-s - b4);
            } else if z > -1e-12 {
                roots.push(-b4);
            }
        }
    } else {
        // Resolvent cubic: m³ + p m² + (p²/4 - r) m - q²/8 = 0, need m > 0
        let res = solve_cubic(1.0, p, p * p / 4.0 - r0, -q * q / 8.0);
        let mut m = f64::NEG_INFINITY;
        for v in res.iter() {
            if v > m {
                m = v;
            }
        }
        if m > 0.0 {
            // Factor the depressed quartic into two quadratics:
            // (y² + s y + c1)(y² - s y + c2) with s = sqrt(2m).
            let sq2m = (2.0 * m).sqrt();
            let c1 = p / 2.0 + m - q / (2.0 * sq2m);
            let c2 = p / 2.0 + m + q / (2.0 * sq2m);
            for y in solve_quadratic(1.0, sq2m, c1).iter() {
                roots.push(y - b4);
            }
            for y in solve_quadratic(1.0, -sq2m, c2).iter() {
                roots.push(y - b4);
            }
        }
    }
    polish(&mut roots, &[1.0, b, c, d, e]);
    roots.sort_dedup(1e-10 * (1.0 + b.abs() + c.abs() + d.abs() + e.abs()));
    roots
}

/// Evaluates a polynomial given by descending coefficients at `x`
/// (Horner's rule), returning `(value, derivative)`.
pub fn eval_poly(coeffs: &[f64], x: f64) -> (f64, f64) {
    let mut v = 0.0;
    let mut dv = 0.0;
    for &c in coeffs {
        dv = dv * x + v;
        v = v * x + c;
    }
    (v, dv)
}

fn polish(roots: &mut Roots, coeffs: &[f64]) {
    for r in roots.as_mut_slice() {
        let mut x = *r;
        for _ in 0..4 {
            let (v, dv) = eval_poly(coeffs, x);
            if dv == 0.0 {
                break;
            }
            let step = v / dv;
            x -= step;
            if step.abs() <= 1e-15 * x.abs().max(1.0) {
                break;
            }
        }
        if x.is_finite() {
            let (v_old, _) = eval_poly(coeffs, *r);
            let (v_new, _) = eval_poly(coeffs, x);
            if v_new.abs() <= v_old.abs() {
                *r = x;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(roots: &Roots, expect: &[f64]) {
        assert_eq!(
            roots.len(),
            expect.len(),
            "roots {:?} expected {:?}",
            roots,
            expect
        );
        for (r, e) in roots.iter().zip(expect) {
            assert!((r - e).abs() < 1e-9, "root {r} expected {e}");
        }
    }

    #[test]
    fn quadratic() {
        check(&solve_quadratic(1.0, -3.0, 2.0), &[1.0, 2.0]);
        check(&solve_quadratic(1.0, 0.0, 1.0), &[]);
        check(&solve_quadratic(0.0, 2.0, -4.0), &[2.0]);
        check(&solve_quadratic(1.0, -2.0, 1.0), &[1.0]);
    }

    #[test]
    fn cubic() {
        // (x-1)(x-2)(x-3) = x³ - 6x² + 11x - 6
        check(&solve_cubic(1.0, -6.0, 11.0, -6.0), &[1.0, 2.0, 3.0]);
        // x³ - 1 = 0
        check(&solve_cubic(1.0, 0.0, 0.0, -1.0), &[1.0]);
        // x³ = 0
        check(&solve_cubic(1.0, 0.0, 0.0, 0.0), &[0.0]);
    }

    #[test]
    fn quartic() {
        // (x-1)(x+1)(x-2)(x+2) = x⁴ - 5x² + 4
        check(
            &solve_quartic(1.0, 0.0, -5.0, 0.0, 4.0),
            &[-2.0, -1.0, 1.0, 2.0],
        );
        // (x-1)(x-2)(x-3)(x-4) = x⁴ - 10x³ + 35x² - 50x + 24
        check(
            &solve_quartic(1.0, -10.0, 35.0, -50.0, 24.0),
            &[1.0, 2.0, 3.0, 4.0],
        );
        // (x² + 1)(x - 1)(x + 3) = x⁴ + 2x³ - 2x² + 2x - 3
        check(&solve_quartic(1.0, 2.0, -2.0, 2.0, -3.0), &[-3.0, 1.0]);
        // no real roots: x⁴ + 1
        check(&solve_quartic(1.0, 0.0, 0.0, 0.0, 1.0), &[]);
    }
}
