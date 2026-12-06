//! Sparse linear algebra for the large blocks of the solver.
//!
//! A block of a few hundred variables is solved with dense matrices (see
//! `run_block`). Larger blocks that do not peel away (a floor plan of walls
//! held perpendicular and equal, a truss of dimensioned bars, an imported
//! drawing after AutoConstrain) would need dense systems of thousands of
//! rows: a minute per solve. Their Jacobians are very sparse (an equation
//! reads two to eight variables), so they are solved here instead:
//!
//! * the damped minimum-norm Newton step solves `(J W⁻¹ Jᵀ + λD) y = −r`
//!   with a sparse Cholesky factorization of the normal matrix ([`Cholesky`],
//!   up-looking as in Davis' CSparse), its rows in minimum degree order
//!   ([`min_degree`]);
//! * the numerical rank (the degrees of freedom) and the free variables
//!   come from a row-by-row Givens QR factorization of `J` ([`SparseQr`],
//!   George and Heath, with Heath's treatment of dependent columns), its
//!   columns in minimum degree order of `JᵀJ`. Its diagonal is compared
//!   with the same relative threshold as the singular values of the dense
//!   path; a dependent column has no row in `R`, and the null space is
//!   found by back substitution. Without column pivoting this QR is not
//!   rank revealing in general: it finds exact dependencies (what reaches
//!   the diagonal there is rounding noise), but a set of columns that is
//!   only nearly dependent can keep a diagonal well above the threshold
//!   (Kahan's matrix). The solver therefore estimates the smallest singular
//!   value of `R` ([`SparseQr::min_singular_estimate`]) and lets the dense
//!   SVD decide when it is close to the threshold (`block_rank_of`).
//!
//! Everything visits rows and columns in a fixed order, so the results
//! depend only on the block. The one thing done in parallel is solving with
//! one factor for several right-hand sides (the columns of Woodbury's
//! update, [`Cholesky::solve_many`]), each with exactly the operations of a
//! solve on its own, so the results do not depend on the threads either.

/// The rows of a sparse matrix: each row's `(column, value)` entries in
/// increasing column order, without duplicates.
#[derive(Clone, Debug, Default)]
pub(super) struct Rows {
    pub ncols: usize,
    pub start: Vec<usize>,
    pub cols: Vec<usize>,
    pub vals: Vec<f64>,
}

impl Rows {
    pub fn new(ncols: usize) -> Self {
        Self {
            ncols,
            start: vec![0],
            cols: Vec::new(),
            vals: Vec::new(),
        }
    }

    pub fn nrows(&self) -> usize {
        self.start.len() - 1
    }

    /// No rows (the columns stay).
    pub fn clear(&mut self) {
        self.start.truncate(1);
        self.cols.clear();
        self.vals.clear();
    }

    /// Appends a row from unsorted entries that may repeat a column
    /// (repeats are added).
    pub fn push(&mut self, entries: &mut [(usize, f64)]) {
        entries.sort_by_key(|(c, _)| *c);
        let mut last = usize::MAX;
        for &(c, v) in entries.iter() {
            if c == last {
                *self.vals.last_mut().expect("a previous entry") += v;
            } else {
                self.cols.push(c);
                self.vals.push(v);
                last = c;
            }
        }
        self.start.push(self.cols.len());
    }

    pub fn row(&self, i: usize) -> (&[usize], &[f64]) {
        let (a, b) = (self.start[i], self.start[i + 1]);
        (&self.cols[a..b], &self.vals[a..b])
    }

    /// `J x`.
    pub fn mul(&self, x: &[f64]) -> Vec<f64> {
        (0..self.nrows())
            .map(|i| {
                let (c, v) = self.row(i);
                c.iter().zip(v).map(|(c, v)| v * x[*c]).sum()
            })
            .collect()
    }

    /// `Jᵀ y`.
    pub fn mul_t(&self, y: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; self.ncols];
        for (i, yi) in y.iter().enumerate() {
            let (c, v) = self.row(i);
            for (c, v) in c.iter().zip(v) {
                out[*c] += v * yi;
            }
        }
        out
    }

    /// The same matrix, dense.
    pub fn to_dense(&self) -> nalgebra::DMatrix<f64> {
        let mut d = nalgebra::DMatrix::zeros(self.nrows(), self.ncols);
        for i in 0..self.nrows() {
            let (c, v) = self.row(i);
            for (c, v) in c.iter().zip(v) {
                d[(i, *c)] = *v;
            }
        }
        d
    }

    /// An estimate of the largest singular value (power iteration on
    /// `JᵀJ` from a fixed start, so the same for the same matrix).
    pub fn norm2(&self) -> f64 {
        let n = self.ncols;
        if n == 0 || self.nrows() == 0 {
            return 0.0;
        }
        let mut v: Vec<f64> = (0..n)
            .map(|i| 1.0 + 0.5 * ((i as f64) * 0.7).sin())
            .collect();
        let mut sigma = 0.0;
        for _ in 0..40 {
            let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
            if norm <= f64::MIN_POSITIVE {
                return 0.0;
            }
            v.iter_mut().for_each(|x| *x /= norm);
            let w = self.mul_t(&self.mul(&v));
            let s2 = w.iter().map(|x| x * x).sum::<f64>().sqrt();
            let next = s2.sqrt();
            let done = (next - sigma).abs() <= 1e-6 * next;
            sigma = next;
            v = w;
            if done {
                break;
            }
        }
        sigma
    }
}

/// The inverse of an ordering: `position[old] = new`.
pub(super) fn inverse(order: &[usize]) -> Vec<usize> {
    let mut pos = vec![0; order.len()];
    for (new, &old) in order.iter().enumerate() {
        pos[old] = new;
    }
    pos
}

/// A minimum degree ordering of the graph `adj` (symmetric adjacency lists
/// without self loops): `order[new] = old`. Each step eliminates a node of
/// least degree in the elimination graph (the smallest index on a tie) and
/// joins its neighbours into a clique, the fill its elimination makes. The
/// exact elimination graph is kept (no quotient graph): plenty for the
/// blocks of a sketch, a few thousand nodes of small degree. As in AMD,
/// dense nodes (a degree above `3√n`, at least 32: the coordinates of a
/// line many Parallel or Equal constraints refer to) are taken out first
/// and ordered last, so their cliques cost nothing.
pub(super) fn min_degree(adj: &[Vec<usize>]) -> Vec<usize> {
    let n = adj.len();
    let limit = (3.0 * (n as f64).sqrt()).max(32.0) as usize;
    let dense: Vec<bool> = adj.iter().map(|a| a.len() > limit).collect();
    let mut nb: Vec<Vec<usize>> = adj
        .iter()
        .enumerate()
        .map(|(i, a)| {
            if dense[i] {
                return Vec::new();
            }
            let mut a: Vec<usize> = a.iter().copied().filter(|j| !dense[*j]).collect();
            a.sort_unstable();
            a.dedup();
            a
        })
        .collect();
    let mut queue: std::collections::BTreeSet<(usize, usize)> = (0..n)
        .filter(|i| !dense[*i])
        .map(|i| (nb[i].len(), i))
        .collect();
    let mut order = Vec::with_capacity(n);
    let mut merged = Vec::new();
    while let Some((_, v)) = queue.pop_first() {
        order.push(v);
        let hood = std::mem::take(&mut nb[v]);
        for &u in &hood {
            queue.remove(&(nb[u].len(), u));
            // nb[u] ∪ hood, without u and v (v is gone).
            merged.clear();
            let (a, b) = (&nb[u], &hood);
            let (mut i, mut j) = (0, 0);
            while i < a.len() || j < b.len() {
                let x = match (a.get(i), b.get(j)) {
                    (Some(&x), Some(&y)) if x == y => {
                        i += 1;
                        j += 1;
                        x
                    }
                    (Some(&x), Some(&y)) if x < y => {
                        i += 1;
                        x
                    }
                    (Some(_), Some(&y)) => {
                        j += 1;
                        y
                    }
                    (Some(&x), None) => {
                        i += 1;
                        x
                    }
                    (None, Some(&y)) => {
                        j += 1;
                        y
                    }
                    (None, None) => unreachable!(),
                };
                if x != u && x != v {
                    merged.push(x);
                }
            }
            std::mem::swap(&mut nb[u], &mut merged);
            queue.insert((nb[u].len(), u));
        }
    }
    let mut last: Vec<usize> = (0..n).filter(|i| dense[*i]).collect();
    last.sort_by_key(|&i| (adj[i].len(), i));
    order.extend(last);
    order
}

/// The values of a symmetric matrix on a fixed pattern: the diagonal and,
/// for each row `k`, the entries left of it (`cols[start[k]..start[k + 1]]`,
/// increasing columns, with their values in `vals`).
#[derive(Clone, Debug)]
pub(super) struct Symmetric {
    pub start: Vec<usize>,
    pub cols: Vec<usize>,
    pub vals: Vec<f64>,
    pub diag: Vec<f64>,
}

impl Symmetric {
    /// Zeros on the pattern of the entries `(i, j)` (either order; the
    /// diagonal is always there).
    pub fn new(n: usize, entries: impl Iterator<Item = (usize, usize)>) -> Self {
        let mut lower = vec![Vec::new(); n];
        for (i, j) in entries {
            if i != j {
                lower[i.max(j)].push(i.min(j));
            }
        }
        let mut start = Vec::with_capacity(n + 1);
        let mut cols = Vec::new();
        start.push(0);
        for l in &mut lower {
            l.sort_unstable();
            l.dedup();
            cols.extend_from_slice(l);
            start.push(cols.len());
        }
        Self {
            start,
            vals: vec![0.0; cols.len()],
            cols,
            diag: vec![0.0; n],
        }
    }

    pub fn size(&self) -> usize {
        self.diag.len()
    }

    /// The columns of row `k` left of the diagonal.
    #[inline]
    pub fn lower(&self, k: usize) -> &[usize] {
        &self.cols[self.start[k]..self.start[k + 1]]
    }

    /// The values of row `k` left of the diagonal.
    #[inline]
    pub fn low(&self, k: usize) -> &[f64] {
        &self.vals[self.start[k]..self.start[k + 1]]
    }

    /// Every value back to zero (the pattern stays).
    pub fn clear(&mut self) {
        self.vals.fill(0.0);
        self.diag.fill(0.0);
    }

    /// The values of `other`, a matrix on the same pattern.
    pub fn copy_values(&mut self, other: &Symmetric) {
        self.vals.copy_from_slice(&other.vals);
        self.diag.copy_from_slice(&other.diag);
    }

    /// Adds `v` at `(i, j)`; false when the entry is not in the pattern.
    /// (The solver assembles through a plan of where each product goes;
    /// tests.)
    #[cfg(test)]
    pub fn add(&mut self, i: usize, j: usize, v: f64) -> bool {
        if i == j {
            self.diag[i] += v;
            return true;
        }
        let (r, c) = (i.max(j), i.min(j));
        let (a, b) = (self.start[r], self.start[r + 1]);
        match self.cols[a..b].binary_search(&c) {
            Ok(at) => {
                self.vals[a + at] += v;
                true
            }
            Err(_) => false,
        }
    }
}

/// A sparse Cholesky factorization `A = L Lᵀ` of a symmetric positive
/// definite matrix on a fixed pattern (up-looking, as in Davis' CSparse):
/// the elimination tree and the pattern of every row of `L` are worked out
/// once, the values for every matrix on the pattern.
pub(super) struct Cholesky {
    /// Pattern of row `k` of `L` left of the diagonal, in the topological
    /// order of the elimination tree.
    reach: Vec<Vec<usize>>,
    /// Start of column `j` in `li` / `lx`; the diagonal comes first.
    colptr: Vec<usize>,
    li: Vec<usize>,
    lx: Vec<f64>,
    /// Scratch of [`Cholesky::factor`]: the next free slot of each column
    /// and the row being worked out.
    fill: Vec<usize>,
    x: Vec<f64>,
}

impl Cholesky {
    /// The symbolic factorization of the pattern of `a`.
    pub fn symbolic(a: &Symmetric) -> Self {
        const NONE: usize = usize::MAX;
        let n = a.size();
        let mut parent = vec![NONE; n];
        let mut ancestor = vec![NONE; n];
        for k in 0..n {
            for &i0 in a.lower(k) {
                let mut i = i0;
                while i != NONE && i < k {
                    let next = ancestor[i];
                    ancestor[i] = k;
                    if next == NONE {
                        parent[i] = k;
                    }
                    i = next;
                }
            }
        }
        let mut mark = vec![NONE; n];
        let mut reach = Vec::with_capacity(n);
        let mut count = vec![1usize; n];
        let mut path = Vec::new();
        for k in 0..n {
            mark[k] = k;
            // The paths from the entries of row k up the tree to k, each
            // from its leaf; read last path first, they are in topological
            // order (every node before its ancestors), as CSparse's ereach
            // leaves them on its stack.
            path.clear();
            let mut bounds: Vec<(usize, usize)> = Vec::new();
            for &i0 in a.lower(k) {
                let start = path.len();
                let mut i = i0;
                while i != NONE && mark[i] != k {
                    path.push(i);
                    mark[i] = k;
                    i = parent[i];
                }
                if path.len() > start {
                    bounds.push((start, path.len()));
                }
            }
            let mut topo = Vec::with_capacity(path.len());
            for &(s, e) in bounds.iter().rev() {
                topo.extend_from_slice(&path[s..e]);
            }
            for &j in &topo {
                count[j] += 1;
            }
            reach.push(topo);
        }
        let mut colptr = Vec::with_capacity(n + 1);
        let mut at = 0;
        for c in &count {
            colptr.push(at);
            at += c;
        }
        colptr.push(at);
        Self {
            reach,
            colptr,
            li: vec![0; at],
            lx: vec![0.0; at],
            fill: vec![0; n],
            x: vec![0.0; n],
        }
    }

    /// Factors `a` (on the symbolic pattern). False when it is not
    /// positive definite.
    pub fn factor(&mut self, a: &Symmetric) -> bool {
        let n = a.size();
        let mut fill = std::mem::take(&mut self.fill);
        let mut x = std::mem::take(&mut self.x);
        fill.clear();
        fill.extend_from_slice(&self.colptr[..n]);
        x.clear();
        x.resize(n, 0.0);
        let ok = self.factor_with(a, &mut fill, &mut x);
        self.fill = fill;
        self.x = x;
        ok
    }

    fn factor_with(&mut self, a: &Symmetric, fill: &mut [usize], x: &mut [f64]) -> bool {
        let n = a.size();
        for k in 0..n {
            for (&j, &v) in a.lower(k).iter().zip(a.low(k)) {
                x[j] = v;
            }
            let mut d = a.diag[k];
            for &i in &self.reach[k] {
                let lki = x[i] / self.lx[self.colptr[i]];
                x[i] = 0.0;
                for p in self.colptr[i] + 1..fill[i] {
                    x[self.li[p]] -= self.lx[p] * lki;
                }
                d -= lki * lki;
                let p = fill[i];
                fill[i] += 1;
                self.li[p] = k;
                self.lx[p] = lki;
            }
            if d.is_nan() || d <= 0.0 || d == f64::INFINITY {
                return false;
            }
            let p = fill[k];
            fill[k] += 1;
            self.li[p] = k;
            self.lx[p] = d.sqrt();
        }
        true
    }

    /// Solves `L Lᵀ x = b` for `k` right-hand sides at once, in place:
    /// `b[i * k + t]` is entry `i` of the `t`-th. Each is solved with
    /// exactly the operations of [`Cholesky::solve`], in the same order;
    /// the factor is read once for all of them.
    pub fn solve_many(&self, b: &mut [f64], k: usize) {
        let n = b.len() / k.max(1);
        let mut xj = vec![0.0f64; k];
        for j in 0..n {
            let (s, e) = (self.colptr[j], self.colptr[j + 1]);
            let d = self.lx[s];
            for t in 0..k {
                b[j * k + t] /= d;
                xj[t] = b[j * k + t];
            }
            for p in s + 1..e {
                let (l, i) = (self.lx[p], self.li[p] * k);
                for t in 0..k {
                    b[i + t] -= l * xj[t];
                }
            }
        }
        for j in (0..n).rev() {
            let (s, e) = (self.colptr[j], self.colptr[j + 1]);
            xj.copy_from_slice(&b[j * k..j * k + k]);
            for p in s + 1..e {
                let (l, i) = (self.lx[p], self.li[p] * k);
                for t in 0..k {
                    xj[t] -= l * b[i + t];
                }
            }
            let d = self.lx[s];
            for t in 0..k {
                b[j * k + t] = xj[t] / d;
            }
        }
    }

    /// Solves `L Lᵀ x = b` in place.
    pub fn solve(&self, b: &mut [f64]) {
        let n = b.len();
        for j in 0..n {
            let (s, e) = (self.colptr[j], self.colptr[j + 1]);
            b[j] /= self.lx[s];
            let xj = b[j];
            for p in s + 1..e {
                b[self.li[p]] -= self.lx[p] * xj;
            }
        }
        for j in (0..n).rev() {
            let (s, e) = (self.colptr[j], self.colptr[j + 1]);
            let mut v = b[j];
            for p in s + 1..e {
                v -= self.lx[p] * b[self.li[p]];
            }
            b[j] = v / self.lx[s];
        }
    }
}

/// The triangular factor `R` of a row-by-row Givens QR factorization of a
/// sparse matrix whose columns are in the order to eliminate them (George
/// and Heath; rank-deficient columns as in Heath's method). Row `j` of `R`,
/// when there is one, starts on the diagonal and holds the columns the rows
/// rotated into it reached, in increasing order. A column without a row
/// (whatever reached it after the rotations was at or below `drop`)
/// depends on the columns before it.
pub(super) struct SparseQr {
    pub rows: Vec<Option<Vec<(usize, f64)>>>,
    pub rank: usize,
    /// The smallest value that started a row of `R` (infinite when none
    /// did) and the largest that was dropped at a dependent column (zero
    /// when none was): how clearly the rank was decided.
    pub min_pivot: f64,
    pub max_dropped: f64,
}

impl SparseQr {
    pub fn new(j: &Rows, drop: f64) -> Self {
        let n = j.ncols;
        let mut rows: Vec<Option<Vec<(usize, f64)>>> = vec![None; n];
        let mut rank = 0;
        let (mut min_pivot, mut max_dropped) = (f64::INFINITY, 0.0f64);
        let mut order: Vec<usize> = (0..j.nrows()).filter(|i| !j.row(*i).0.is_empty()).collect();
        order.sort_by_key(|&i| (j.row(i).0[0], i));
        // The row being rotated in: its values (dense) and its columns.
        let mut x = vec![0.0f64; n];
        let mut active: Vec<usize> = Vec::new();
        let mut next: Vec<usize> = Vec::new();
        let mut merged: Vec<(usize, f64)> = Vec::new();
        for i in order {
            let (cols, vals) = j.row(i);
            active.clear();
            for (c, v) in cols.iter().zip(vals) {
                if *v != 0.0 {
                    x[*c] = *v;
                    active.push(*c);
                }
            }
            let mut at = 0;
            while at < active.len() {
                let c = active[at];
                let v = x[c];
                if v == 0.0 {
                    at += 1;
                    continue;
                }
                match &mut rows[c] {
                    None => {
                        if v.abs() > drop {
                            let row: Vec<(usize, f64)> =
                                active[at..].iter().map(|&k| (k, x[k])).collect();
                            for &k in &active[at..] {
                                x[k] = 0.0;
                            }
                            rows[c] = Some(row);
                            rank += 1;
                            min_pivot = min_pivot.min(v.abs());
                            active.clear();
                            break;
                        }
                        max_dropped = max_dropped.max(v.abs());
                        x[c] = 0.0;
                        at += 1;
                    }
                    Some(r) => {
                        let a = r[0].1;
                        let h = a.hypot(v);
                        let (cs, sn) = (a / h, v / h);
                        x[c] = 0.0;
                        // R's row and the rest of x, merged by column.
                        merged.clear();
                        merged.push((c, h));
                        next.clear();
                        let rest = &active[at + 1..];
                        let (mut p, mut q) = (1, 0);
                        while p < r.len() || q < rest.len() {
                            let (k, rk) = match (r.get(p), rest.get(q)) {
                                (Some(&(kr, vr)), Some(&kx)) if kr == kx => {
                                    p += 1;
                                    q += 1;
                                    (kr, vr)
                                }
                                (Some(&(kr, vr)), Some(&kx)) if kr < kx => {
                                    p += 1;
                                    (kr, vr)
                                }
                                (Some(_), Some(&kx)) => {
                                    q += 1;
                                    (kx, 0.0)
                                }
                                (Some(&(kr, vr)), None) => {
                                    p += 1;
                                    (kr, vr)
                                }
                                (None, Some(&kx)) => {
                                    q += 1;
                                    (kx, 0.0)
                                }
                                (None, None) => unreachable!(),
                            };
                            let xk = x[k];
                            merged.push((k, cs * rk + sn * xk));
                            let nx = cs * xk - sn * rk;
                            x[k] = nx;
                            if nx != 0.0 {
                                next.push(k);
                            }
                        }
                        std::mem::swap(r, &mut merged);
                        std::mem::swap(&mut active, &mut next);
                        at = 0;
                    }
                }
            }
            // Whatever is left of a dependent row is rounding noise.
            for &k in &active {
                x[k] = 0.0;
            }
        }
        Self {
            rows,
            rank,
            min_pivot,
            max_dropped,
        }
    }

    /// Is column `c` one of the independent columns (it has a row of `R`)?
    fn kept(&self, c: usize) -> bool {
        self.rows[c].is_some()
    }

    /// `R x` on the independent columns.
    fn mul_kept(&self, x: &[f64]) -> Vec<f64> {
        self.rows
            .iter()
            .map(|r| {
                r.as_ref().map_or(0.0, |r| {
                    r.iter()
                        .filter(|(k, _)| self.kept(*k))
                        .map(|(k, v)| v * x[*k])
                        .sum()
                })
            })
            .collect()
    }

    /// Solves `Rᵀ y = x` on the independent columns.
    fn solve_transposed(&self, x: &[f64]) -> Vec<f64> {
        let mut y: Vec<f64> = (0..x.len())
            .map(|c| if self.kept(c) { x[c] } else { 0.0 })
            .collect();
        for (c, r) in self.rows.iter().enumerate() {
            let Some(r) = r else { continue };
            y[c] /= r[0].1;
            let yc = y[c];
            for &(k, v) in &r[1..] {
                if self.kept(k) {
                    y[k] -= v * yc;
                }
            }
        }
        y
    }

    /// Solves `R z = y` on the independent columns.
    fn solve_upper(&self, y: &[f64]) -> Vec<f64> {
        let mut z = vec![0.0; y.len()];
        for c in (0..self.rows.len()).rev() {
            let Some(r) = &self.rows[c] else { continue };
            let s: f64 = r[1..]
                .iter()
                .filter(|(k, _)| self.kept(*k))
                .map(|(k, v)| v * z[*k])
                .sum();
            z[c] = (y[c] - s) / r[0].1;
        }
        z
    }

    /// An estimate of the smallest singular value of `R` on its independent
    /// columns: inverse iteration on `RᵀR` from a fixed start, `iterations`
    /// steps. Each estimate is `‖R x‖` for a unit vector `x`, so it is never
    /// below the true value, and it comes down to it within a few steps
    /// when that value is well apart from the others, as a nearly dependent
    /// column makes it. Zero when the iteration overflows (a singular `R`).
    pub fn min_singular_estimate(&self, iterations: usize) -> f64 {
        let n = self.rows.len();
        let mut x: Vec<f64> = (0..n)
            .map(|c| {
                if self.kept(c) {
                    1.0 + 0.5 * ((c as f64) * 0.7).sin()
                } else {
                    0.0
                }
            })
            .collect();
        let norm = |v: &[f64]| v.iter().map(|a| a * a).sum::<f64>().sqrt();
        let mut best = f64::INFINITY;
        for _ in 0..=iterations {
            let s = norm(&x);
            if !s.is_finite() {
                return 0.0;
            }
            if s == 0.0 {
                break;
            }
            x.iter_mut().for_each(|a| *a /= s);
            best = best.min(norm(&self.mul_kept(&x)));
            x = self.solve_upper(&self.solve_transposed(&x));
        }
        best
    }

    /// A vector of the null space of `R` (and of the factored matrix): the
    /// dependent columns get `coefficient(c)`, the others follow by back
    /// substitution.
    pub fn null_vector(&self, coefficient: impl Fn(usize) -> f64) -> Vec<f64> {
        let n = self.rows.len();
        let mut x = vec![0.0; n];
        for (c, r) in self.rows.iter().enumerate() {
            if r.is_none() {
                x[c] = coefficient(c);
            }
        }
        for j in (0..n).rev() {
            if let Some(r) = &self.rows[j] {
                let s: f64 = r[1..].iter().map(|(k, v)| v * x[*k]).sum();
                x[j] = -s / r[0].1;
            }
        }
        x
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use nalgebra::DMatrix;

    /// A deterministic pseudo-random sequence in [-1, 1).
    fn noise(seed: &mut u64) -> f64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((*seed >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
    }

    /// A sparse random `m × n` matrix with about `k` entries per row, as
    /// rows and dense.
    fn random(m: usize, n: usize, k: usize, seed: &mut u64) -> (Rows, DMatrix<f64>) {
        let mut rows = Rows::new(n);
        let mut dense = DMatrix::zeros(m, n);
        for i in 0..m {
            let mut e: Vec<(usize, f64)> = (0..k)
                .map(|_| {
                    let c = ((noise(seed) + 1.0) * 0.5 * n as f64) as usize % n;
                    (c, noise(seed))
                })
                .collect();
            for (c, v) in &e {
                dense[(i, *c)] += v;
            }
            rows.push(&mut e);
        }
        (rows, dense)
    }

    fn svd_rank(d: &DMatrix<f64>) -> usize {
        let s = d.clone().svd(false, false).singular_values;
        let smax = s.iter().cloned().fold(0.0f64, f64::max);
        s.iter().filter(|&&x| x > 1e-9 * smax.max(1.0)).count()
    }

    #[test]
    fn rows_merge_repeated_columns() {
        let mut r = Rows::new(4);
        r.push(&mut [(2, 1.0), (0, 2.0), (2, 0.5)]);
        r.push(&mut []);
        assert_eq!(r.nrows(), 2);
        assert_eq!(r.row(0), (&[0usize, 2][..], &[2.0, 1.5][..]));
        assert_eq!(r.row(1).0.len(), 0);
        assert_eq!(r.mul(&[1.0, 1.0, 2.0, 1.0]), vec![5.0, 0.0]);
        assert_eq!(r.mul_t(&[1.0, 3.0]), vec![2.0, 0.0, 1.5, 0.0]);
    }

    #[test]
    fn minimum_degree_is_a_permutation_that_keeps_a_path_free_of_fill() {
        // A path 0 - 1 - ... - 99, scrambled: eliminating from its ends
        // makes no fill, and every node is there once.
        let n = 100;
        let scramble = |i: usize| (i * 37) % n;
        let mut adj = vec![Vec::new(); n];
        for i in 0..n - 1 {
            let (a, b) = (scramble(i), scramble(i + 1));
            adj[a].push(b);
            adj[b].push(a);
        }
        let order = min_degree(&adj);
        let mut seen = order.clone();
        seen.sort();
        assert_eq!(seen, (0..n).collect::<Vec<_>>());
        assert_eq!(min_degree(&adj), order, "deterministic");
        let pos = inverse(&order);
        let mut m = Symmetric::new(
            n,
            (0..n)
                .flat_map(|u| adj[u].iter().map(move |&w| (u, w)))
                .map(|(u, w)| (pos[u], pos[w])),
        );
        for i in 0..n {
            m.diag[i] = 4.0;
        }
        let chol = Cholesky::symbolic(&m);
        let fill: usize = chol.reach.iter().map(Vec::len).sum();
        assert_eq!(fill, n - 1, "no fill on a path");
    }

    #[test]
    fn sparse_cholesky_solves_like_dense() {
        let mut seed = 7;
        let (_, d) = random(60, 80, 4, &mut seed);
        // N = J Jᵀ + I, symmetric positive definite.
        let nd = &d * d.transpose() + DMatrix::identity(60, 60);
        let mut adj = vec![Vec::new(); 60];
        for i in 0..60 {
            for k in 0..60 {
                if i != k && nd[(i, k)] != 0.0 {
                    adj[i].push(k);
                }
            }
        }
        let order = min_degree(&adj);
        let pos = inverse(&order);
        let mut m = Symmetric::new(
            60,
            (0..60)
                .flat_map(|i| (0..60).map(move |k| (i, k)))
                .filter(|&(i, k)| nd[(i, k)] != 0.0)
                .map(|(i, k)| (pos[i], pos[k])),
        );
        for i in 0..60 {
            for k in 0..=i {
                if nd[(i, k)] != 0.0 {
                    assert!(m.add(pos[i], pos[k], nd[(i, k)]));
                }
            }
        }
        let mut chol = Cholesky::symbolic(&m);
        assert!(chol.factor(&m));
        let b: Vec<f64> = (0..60).map(|i| (i as f64).cos()).collect();
        let mut x: Vec<f64> = (0..60).map(|new| b[order[new]]).collect();
        chol.solve(&mut x);
        let x: Vec<f64> = (0..60).map(|old| x[pos[old]]).collect();
        let want = nd
            .clone()
            .cholesky()
            .unwrap()
            .solve(&nalgebra::DVector::from_vec(b));
        for i in 0..60 {
            assert!((x[i] - want[i]).abs() < 1e-10, "{i}: {} {}", x[i], want[i]);
        }
        // Several right-hand sides at once: each solved exactly as alone.
        let k = 3;
        let rhs: Vec<Vec<f64>> = (0..k)
            .map(|t| (0..60).map(|i| ((i * (t + 2)) as f64).sin()).collect())
            .collect();
        let mut many = vec![0.0; 60 * k];
        for (t, b) in rhs.iter().enumerate() {
            for (i, v) in b.iter().enumerate() {
                many[i * k + t] = *v;
            }
        }
        chol.solve_many(&mut many, k);
        for (t, b) in rhs.iter().enumerate() {
            let mut alone = b.clone();
            chol.solve(&mut alone);
            for (i, v) in alone.iter().enumerate() {
                assert_eq!(v.to_bits(), many[i * k + t].to_bits(), "{t} {i}");
            }
        }
        // Not positive definite: refused.
        let mut bad = Symmetric::new(2, [(1, 0)].into_iter());
        bad.diag = vec![1.0, 1.0];
        assert!(bad.add(1, 0, 2.0));
        let mut c = Cholesky::symbolic(&bad);
        assert!(!c.factor(&bad));
    }

    /// Kahan's matrix: upper triangular with a diagonal far above the
    /// threshold and a smallest singular value far below it. A QR without
    /// pivoting keeps every column (its diagonal does not reveal the near
    /// dependency); the estimate of the smallest singular value finds it.
    pub(in crate::solver) fn kahan(n: usize, c: f64) -> Rows {
        let s = (1.0 - c * c).sqrt();
        let mut rows = Rows::new(n);
        for i in 0..n {
            let d = s.powi(i as i32);
            let mut e: Vec<(usize, f64)> = (i..n)
                .map(|k| (k, if k == i { d } else { -c * d }))
                .collect();
            rows.push(&mut e);
        }
        rows
    }

    #[test]
    fn the_smallest_singular_value_estimate_finds_what_the_diagonal_hides() {
        let j = kahan(120, 0.25);
        let d = j.to_dense();
        let s = d.clone().svd(false, false).singular_values;
        let smax = s.iter().cloned().fold(0.0f64, f64::max);
        let smin = s.iter().cloned().fold(f64::INFINITY, f64::min);
        let qr = SparseQr::new(&j, 1e-9 * smax.max(1.0));
        assert_eq!(qr.rank, 120, "the diagonal is well above the threshold");
        assert!(svd_rank(&d) < 120, "the SVD sees a near dependency");
        let est = qr.min_singular_estimate(8);
        assert!(est >= smin * (1.0 - 1e-6), "an upper bound: {est} {smin}");
        assert!(est <= 1e-8 * smax, "found: {est} (smallest {smin})");
        // A well conditioned matrix is not flagged.
        let mut seed = 5;
        let (r, _) = random(80, 60, 4, &mut seed);
        let qr = SparseQr::new(&r, 1e-9 * r.norm2().max(1.0));
        assert!(qr.min_singular_estimate(8) > 1e-6 * r.norm2());
        // An empty matrix has rank zero (the solver does not ask for the
        // estimate then).
        let empty = SparseQr::new(&Rows::new(3), 1e-9);
        assert_eq!(empty.rank, 0);
    }

    #[test]
    fn givens_rank_and_null_space_agree_with_the_svd() {
        let mut seed = 11;
        for (m, n, k) in [(40, 60, 3), (80, 50, 4), (30, 30, 2), (120, 90, 5)] {
            let (j, d) = random(m, n, k, &mut seed);
            // Make some rows dependent: copies and sums of others.
            let mut j2 = Rows::new(n);
            let mut d2 = DMatrix::zeros(m + 10, n);
            for i in 0..m {
                let (c, v) = j.row(i);
                let mut e: Vec<(usize, f64)> = c.iter().copied().zip(v.iter().copied()).collect();
                j2.push(&mut e);
                for (c, v) in c.iter().zip(v) {
                    d2[(i, *c)] = *v;
                }
            }
            for t in 0..10 {
                let (a, b) = (t * 3 % m, (t * 7 + 1) % m);
                let mut e: Vec<(usize, f64)> = Vec::new();
                for r in [a, b] {
                    let (c, v) = j.row(r);
                    e.extend(c.iter().copied().zip(v.iter().map(|v| 0.5 * v)));
                }
                for (c, v) in &e {
                    d2[(m + t, *c)] += v;
                }
                j2.push(&mut e);
            }
            let _ = d;
            let smax = j2.norm2();
            let qr = SparseQr::new(&j2, 1e-9 * smax.max(1.0));
            assert_eq!(qr.rank, svd_rank(&d2), "{m}x{n}");
            let x = qr.null_vector(|c| 1.0 + 0.1 * c as f64);
            let jx = j2.mul(&x);
            let big = x.iter().fold(0.0f64, |a, b| a.max(b.abs()));
            if qr.rank < n {
                assert!(big > 0.5);
            }
            for r in jx {
                assert!(r.abs() < 1e-9 * big.max(1.0), "{r}");
            }
        }
    }
}
