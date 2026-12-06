//! Small dense linear algebra helpers.

use crate::{GeomError, GeomResult};

/// Solves `A x = b` for a dense row-major `n × n` matrix with partial
/// pivoting. `a` and `b` are overwritten; the solution is left in `b`.
pub fn solve_dense(a: &mut [f64], n: usize, b: &mut [f64]) -> GeomResult<()> {
    debug_assert_eq!(a.len(), n * n);
    debug_assert_eq!(b.len(), n);
    for col in 0..n {
        // Pivot
        let mut piv = col;
        let mut best = a[col * n + col].abs();
        for r in col + 1..n {
            let v = a[r * n + col].abs();
            if v > best {
                best = v;
                piv = r;
            }
        }
        if best < 1e-300 {
            return Err(GeomError::Singular);
        }
        if piv != col {
            for c in 0..n {
                a.swap(col * n + c, piv * n + c);
            }
            b.swap(col, piv);
        }
        let d = a[col * n + col];
        for r in col + 1..n {
            let f = a[r * n + col] / d;
            if f != 0.0 {
                for c in col..n {
                    a[r * n + c] -= f * a[col * n + c];
                }
                b[r] -= f * b[col];
            }
        }
    }
    for r in (0..n).rev() {
        let mut s = b[r];
        for c in r + 1..n {
            s -= a[r * n + c] * b[c];
        }
        b[r] = s / a[r * n + r];
    }
    Ok(())
}

/// Solves `A X = B` for several right hand sides stored column-wise in
/// `rhs` (each of length `n`).
pub fn solve_dense_multi(a: &[f64], n: usize, rhs: &mut [Vec<f64>]) -> GeomResult<()> {
    // Factor once (LU with partial pivoting), apply to each rhs.
    let mut lu = a.to_vec();
    let mut perm: Vec<usize> = (0..n).collect();
    for col in 0..n {
        let mut piv = col;
        let mut best = lu[col * n + col].abs();
        for r in col + 1..n {
            let v = lu[r * n + col].abs();
            if v > best {
                best = v;
                piv = r;
            }
        }
        if best < 1e-300 {
            return Err(GeomError::Singular);
        }
        if piv != col {
            for c in 0..n {
                lu.swap(col * n + c, piv * n + c);
            }
            perm.swap(col, piv);
        }
        let d = lu[col * n + col];
        for r in col + 1..n {
            let f = lu[r * n + col] / d;
            lu[r * n + col] = f;
            if f != 0.0 {
                for c in col + 1..n {
                    lu[r * n + c] -= f * lu[col * n + c];
                }
            }
        }
    }
    for b in rhs.iter_mut() {
        let orig = b.clone();
        for (i, &p) in perm.iter().enumerate() {
            b[i] = orig[p];
        }
        for r in 0..n {
            let mut s = b[r];
            for c in 0..r {
                s -= lu[r * n + c] * b[c];
            }
            b[r] = s;
        }
        for r in (0..n).rev() {
            let mut s = b[r];
            for c in r + 1..n {
                s -= lu[r * n + c] * b[c];
            }
            b[r] = s / lu[r * n + r];
        }
    }
    Ok(())
}

/// A square matrix of order `n` with nonzeros only within `kl` diagonals
/// below and `ku` above the main one, stored by row windows so that an LU
/// factorisation with partial pivoting fits in place (row `r` keeps
/// columns `r - kl ..= r + kl + ku`): memory and time grow linearly with
/// `n` instead of with its square and cube.
#[derive(Clone, Debug)]
pub struct BandMatrix {
    n: usize,
    kl: usize,
    ku: usize,
    w: usize,
    a: Vec<f64>,
}

impl BandMatrix {
    /// A zero matrix of order `n` with the given bandwidths.
    pub fn new(n: usize, kl: usize, ku: usize) -> Self {
        let w = 2 * kl + ku + 1;
        Self {
            n,
            kl,
            ku,
            w,
            a: vec![0.0; n * w],
        }
    }

    #[inline]
    fn idx(&self, r: usize, c: usize) -> usize {
        debug_assert!(c + self.kl >= r && c <= r + self.kl + self.ku);
        r * self.w + (c + self.kl - r)
    }

    /// Sets entry `(r, c)`, which must lie within the bands.
    pub fn set(&mut self, r: usize, c: usize, v: f64) {
        assert!(
            c + self.kl >= r && c <= r + self.ku,
            "({r}, {c}) is outside the bands"
        );
        let i = self.idx(r, c);
        self.a[i] = v;
    }

    /// Solves `A X = B` for several right hand sides stored column-wise in
    /// `rhs` (each of length `n`), by Gaussian elimination with partial
    /// pivoting restricted to the bands. Consumes the matrix.
    pub fn solve_multi(mut self, rhs: &mut [Vec<f64>]) -> GeomResult<()> {
        let (n, kl, ku) = (self.n, self.kl, self.ku);
        let mut piv = vec![0usize; n];
        let mut lmul = vec![0.0; n * kl.max(1)];
        for col in 0..n {
            let last = (col + kl).min(n - 1);
            let mut p = col;
            let mut best = self.a[self.idx(col, col)].abs();
            for r in col + 1..=last {
                let v = self.a[self.idx(r, col)].abs();
                if v > best {
                    best = v;
                    p = r;
                }
            }
            if best < 1e-300 {
                return Err(GeomError::Singular);
            }
            piv[col] = p;
            let right = (col + kl + ku).min(n - 1);
            if p != col {
                for c in col..=right {
                    let (i, j) = (self.idx(col, c), self.idx(p, c));
                    self.a.swap(i, j);
                }
            }
            let d = self.a[self.idx(col, col)];
            for r in col + 1..=last {
                let f = self.a[self.idx(r, col)] / d;
                lmul[col * kl.max(1) + (r - col - 1)] = f;
                if f != 0.0 {
                    for c in col + 1..=right {
                        let u = self.a[self.idx(col, c)];
                        let i = self.idx(r, c);
                        self.a[i] -= f * u;
                    }
                }
            }
        }
        for b in rhs.iter_mut() {
            for col in 0..n {
                if piv[col] != col {
                    b.swap(col, piv[col]);
                }
                let last = (col + kl).min(n - 1);
                for r in col + 1..=last {
                    b[r] -= lmul[col * kl.max(1) + (r - col - 1)] * b[col];
                }
            }
            for r in (0..n).rev() {
                let mut s = b[r];
                for c in r + 1..=(r + kl + ku).min(n - 1) {
                    s -= self.a[self.idx(r, c)] * b[c];
                }
                b[r] = s / self.a[self.idx(r, r)];
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn band_solve_matches_the_dense_solve() {
        // A diagonally weak banded matrix that needs row interchanges.
        let (n, kl, ku) = (40, 2, 3);
        let mut band = BandMatrix::new(n, kl, ku);
        let mut dense = vec![0.0; n * n];
        let mut seed = 7u64;
        let mut rnd = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((seed >> 11) as f64 / (1u64 << 53) as f64) - 0.5
        };
        for r in 0..n {
            for c in r.saturating_sub(kl)..=(r + ku).min(n - 1) {
                let v = if r == c { 0.05 * rnd() } else { rnd() };
                band.set(r, c, v);
                dense[r * n + c] = v;
            }
        }
        let b0: Vec<f64> = (0..n).map(|i| (i as f64 * 0.37).sin()).collect();
        let mut rb = vec![b0.clone(), b0.iter().map(|x| x * 2.0 + 1.0).collect()];
        let mut rd = rb.clone();
        band.solve_multi(&mut rb).unwrap();
        solve_dense_multi(&dense, n, &mut rd).unwrap();
        for (xb, xd) in rb.iter().zip(&rd) {
            for (u, v) in xb.iter().zip(xd) {
                assert!((u - v).abs() <= 1e-9 * (1.0 + v.abs()), "{u} vs {v}");
            }
        }
        let mut singular = BandMatrix::new(2, 1, 1);
        singular.set(0, 0, 1.0);
        singular.set(0, 1, 2.0);
        singular.set(1, 0, 2.0);
        singular.set(1, 1, 4.0);
        assert_eq!(
            singular.solve_multi(&mut [vec![1.0, 2.0]]),
            Err(GeomError::Singular)
        );
    }

    #[test]
    fn solves() {
        let mut a = vec![2.0, 1.0, -1.0, -3.0, -1.0, 2.0, -2.0, 1.0, 2.0];
        let mut b = vec![8.0, -11.0, -3.0];
        solve_dense(&mut a, 3, &mut b).unwrap();
        assert!(
            (b[0] - 2.0).abs() < 1e-12 && (b[1] - 3.0).abs() < 1e-12 && (b[2] + 1.0).abs() < 1e-12
        );
        let a = vec![2.0, 1.0, -1.0, -3.0, -1.0, 2.0, -2.0, 1.0, 2.0];
        let mut rhs = vec![vec![8.0, -11.0, -3.0], vec![2.0, -3.0, -2.0]];
        solve_dense_multi(&a, 3, &mut rhs).unwrap();
        assert!((rhs[0][0] - 2.0).abs() < 1e-12);
        assert!(
            (rhs[1][0] - 1.0).abs() < 1e-12 && rhs[1][1].abs() < 1e-12 && rhs[1][2].abs() < 1e-12
        );
        let mut s = vec![1.0, 2.0, 2.0, 4.0];
        assert_eq!(
            solve_dense(&mut s, 2, &mut [1.0, 2.0]),
            Err(GeomError::Singular)
        );
    }
}
