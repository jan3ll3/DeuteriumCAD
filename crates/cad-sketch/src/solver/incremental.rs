//! Deciding candidate constraints that hold already without a solve, for
//! AutoConstrain and Auto Dimension ([`crate::auto`]).
//!
//! Most candidates on a large drawing hold already: an Auto Dimension
//! measures its value, and once AutoConstrain has closed the gaps of an
//! imported outline its sides are as parallel and as equal as the drawing
//! made them. Solving the sketch with such a candidate moves nothing (every
//! residual is within the solver's tolerance), so what the solver says about
//! it comes down to the rank of the Jacobian: whether each of its equations
//! raises the rank (it is added), none does (it is implied) or only some do
//! (it would be redundant). [`Incremental`] keeps the solver's system of the
//! sketch as constraints are added, and for each block of the system (the
//! groups of `System::blocks`, before peeling) the sparse QR factorization
//! of its Jacobian. A candidate's rows are rotated into that factorization
//! (Givens rotations, as `SparseQr` makes it), which tells how much they
//! raise the rank at the cost of a few rows of `R`, instead of a solve and a
//! factorization of everything the candidate touches.
//!
//! The decision is only taken where it is clear: every value that starts a
//! new row of `R` is at least [`CLEARLY_INDEPENDENT`] of the scale of the
//! Jacobian (a thousand times the solver's rank threshold of `1e-9`), every
//! value dropped as dependent at most [`CLEARLY_DEPENDENT`] of it (a
//! thousandth of the threshold), and the block's factorization was as clear
//! when it was made, with a smallest singular value well above the
//! threshold. Otherwise, and for candidates that do not hold (which move the
//! geometry), the solver decides as before, and the system follows the
//! geometry it leaves ([`Incremental::sync`]).

use super::{Eq, Grad, RES_TOL, System, eval, sparse, sparse_qr, vars_of};
use crate::constraint::{ConstraintId, ConstraintKind};
use crate::entity::{Entity, Sketch};
use std::borrow::Cow;
use std::collections::HashMap;

/// A value that starts a new row of `R` is clearly independent of the rows
/// before it from this fraction of the scale of the Jacobian up.
const CLEARLY_INDEPENDENT: f64 = 1e-6;

/// A value dropped at a column without a row of `R` is clearly rounding
/// noise up to this fraction of the scale of the Jacobian.
const CLEARLY_DEPENDENT: f64 = 1e-12;

/// The solver's rank threshold, relative to the scale of the Jacobian (as
/// `numerical_rank` and `sparse_qr` have it).
const RANK_THRESHOLD: f64 = 1e-9;

/// What adding a candidate that holds already does to the rank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Every equation it brings (this many) raises the rank: the solver
    /// accepts it.
    Independent(usize),
    /// Some of its equations raise the rank and some do not: it would make
    /// the sketch redundant.
    Redundant,
    /// None of its equations raises the rank: the constraints there imply
    /// it.
    Implied,
}

/// A block of the system: its variables (none of them pinned), its
/// equations and, once a candidate needed it, the factorization of its
/// Jacobian.
struct Members {
    vars: Vec<usize>,
    eqs: Vec<usize>,
    qr: Option<BlockQr>,
}

impl Members {
    fn single(v: usize) -> Self {
        Self {
            vars: vec![v],
            eqs: Vec::new(),
            qr: None,
        }
    }
}

/// The triangular factor `R` of a block's Jacobian, its rows by the
/// positions of the variables ([`Incremental::pos`]), each starting on the
/// diagonal; a position without a row is a column that depends on those
/// before it.
struct BlockQr {
    rows: Vec<Option<Vec<(usize, f64)>>>,
    /// A lower and an upper bound of the largest singular value of the
    /// Jacobian, at least one: the scale the thresholds are relative to.
    s_lo: f64,
    s_hi: f64,
    /// The entries of `R` now, and as factored (the factorizations joined
    /// into it included): rotations add fill where the columns of the rows
    /// they bring are early in the order (a line many constraints refer
    /// to), and past twice the factored amount the block is factored
    /// again, in a fresh minimum degree order.
    nnz: usize,
    factored_nnz: usize,
    /// Was the rank of the factorization clear (see the module
    /// documentation)? A block whose factorization was not leaves every
    /// candidate to the solver.
    trusted: bool,
}

/// The candidate last decided, kept for [`Incremental::accept`].
struct Pending {
    eqs: Vec<Eq>,
    /// The blocks the candidate touches, the first one keeping its
    /// positions, with the offset of each block's positions in the joined
    /// block.
    roots: Vec<usize>,
    offsets: Vec<usize>,
    /// The rows of `R` the candidate's rotations changed or added, by
    /// position in the joined block.
    overlay: HashMap<usize, Vec<(usize, f64)>>,
    /// The largest norm and the sum of the squared norms of its rows.
    row_max: f64,
    row_sq: f64,
}

/// The solver's system of a sketch, kept up to date as constraints are
/// added to it, with what deciding a candidate needs (see the module
/// documentation).
pub(crate) struct Incremental {
    sys: System,
    /// Union-find over the variables: the blocks (pinned variables are in
    /// none).
    parent: Vec<usize>,
    /// The blocks by their root variable (a variable in no equation yet has
    /// none: it is a block of its own).
    blocks: HashMap<usize, Members>,
    /// The equations that read each variable.
    users: Vec<Vec<usize>>,
    /// The equations whose residual is above the solver's tolerance, and
    /// how many there are: while there are any, a candidate would move them
    /// and the solver decides.
    unsolved: Vec<bool>,
    unsolved_count: usize,
    /// The constraints whose equations depend on the joints or on the
    /// geometry (see [`sensitive`]), with the range of their equations.
    sensitive: Vec<(ConstraintId, usize, usize)>,
    /// The position of each variable in its block's factorization (valid
    /// while the block has one).
    pos: Vec<usize>,
    /// Scratch for the rotations: zero between them.
    x: Vec<f64>,
    pending: Option<Pending>,
}

/// Do the equations of a constraint of this kind depend on the joints of
/// the sketch or on its geometry (the side a tangent circle is on, which
/// end of a line mirrors which)? They are worked out again when either
/// changes.
fn sensitive(kind: &ConstraintKind) -> bool {
    use ConstraintKind::*;
    matches!(
        kind,
        Tangent(..)
            | Curvature(..)
            | Collinear(..)
            | Symmetric(..)
            | PointLineDistance(..)
            | LinearDiameter(..)
    )
}

/// Is the equation a pin (a single-term linear equation, which makes its
/// variable a constant for every other equation)?
fn is_pin(eq: &Eq) -> bool {
    matches!(eq, Eq::Linear { terms, .. } if matches!(terms.as_slice(), [(_, c)] if *c != 0.0))
}

impl Incremental {
    /// The system of `sk`, which must solve; `None` for a sketch with
    /// patterns or offsets, whose equations are left to the solver.
    pub(crate) fn new(sk: &Sketch) -> Option<Self> {
        if !sk.patterns.is_empty()
            || sk
                .constraints
                .values()
                .any(|c| matches!(c.kind, ConstraintKind::Offset(..)))
        {
            return None;
        }
        let sys = System::build(sk);
        let n = sys.vars.len();
        let mut me = Self {
            parent: (0..n).collect(),
            blocks: HashMap::new(),
            users: vec![Vec::new(); n],
            unsolved: Vec::new(),
            unsolved_count: 0,
            sensitive: Vec::new(),
            pos: vec![usize::MAX; n],
            x: Vec::new(),
            pending: None,
            sys,
        };
        // The equations of the constraints follow those of the reference
        // geometry and the arcs, in the order of the constraints.
        let mut at = me
            .sys
            .eqs
            .iter()
            .position(|(_, c)| c.is_some())
            .unwrap_or(me.sys.eqs.len());
        for (cid, c) in &sk.constraints {
            if !c.is_active() {
                continue;
            }
            let start = at;
            while at < me.sys.eqs.len() && me.sys.eqs[at].1 == Some(*cid) {
                at += 1;
            }
            if sensitive(&c.kind) {
                me.sensitive.push((*cid, start, at - start));
            }
        }
        for e in 0..me.sys.eqs.len() {
            me.index(e);
        }
        Some(me)
    }

    fn qr_of(&self, root: usize) -> &BlockQr {
        self.blocks[&root].qr.as_ref().expect("factored")
    }

    fn pinned(&self, v: usize) -> bool {
        self.sys.pinned.get(v).copied().unwrap_or(false)
    }

    fn find(&mut self, mut v: usize) -> usize {
        while self.parent[v] != v {
            self.parent[v] = self.parent[self.parent[v]];
            v = self.parent[v];
        }
        v
    }

    /// Joins the blocks of `a` and `b` (their factorizations are dropped);
    /// returns the root of the joined block.
    fn union(&mut self, a: usize, b: usize) -> usize {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra == rb {
            return ra;
        }
        let ma = self
            .blocks
            .remove(&ra)
            .unwrap_or_else(|| Members::single(ra));
        let mb = self
            .blocks
            .remove(&rb)
            .unwrap_or_else(|| Members::single(rb));
        let (keep, gone, mut big, small) = if ma.vars.len() >= mb.vars.len() {
            (ra, rb, ma, mb)
        } else {
            (rb, ra, mb, ma)
        };
        big.vars.extend(small.vars);
        big.eqs.extend(small.eqs);
        big.qr = None;
        self.parent[gone] = keep;
        self.blocks.insert(keep, big);
        keep
    }

    /// Drops the factorization of the block of `v`.
    fn invalidate(&mut self, v: usize) {
        let r = self.find(v);
        if let Some(m) = self.blocks.get_mut(&r) {
            m.qr = None;
        }
    }

    /// The variables of equation `e` that are not pinned, without repeats.
    fn free_vars(&self, eq: &Eq) -> Vec<usize> {
        let mut vs = Vec::new();
        vars_of(eq, &mut vs);
        vs.retain(|v| *v < self.sys.vars.len() && !self.pinned(*v));
        vs.sort_unstable();
        vs.dedup();
        vs
    }

    /// Takes equation `e` into the indexes: the variables it reads, its
    /// block, whether it holds.
    fn index(&mut self, e: usize) {
        let mut vs = Vec::new();
        vars_of(&self.sys.eqs[e].0, &mut vs);
        vs.retain(|v| *v < self.sys.vars.len());
        vs.sort_unstable();
        vs.dedup();
        for &v in &vs {
            self.users[v].push(e);
        }
        let free = self.free_vars(&self.sys.eqs[e].0);
        if let Some((&first, rest)) = free.split_first() {
            for &v in rest {
                self.union(first, v);
            }
            let r = self.find(first);
            let m = self.blocks.entry(r).or_insert_with(|| Members::single(r));
            m.eqs.push(e);
            m.qr = None;
        }
        self.unsolved.push(false);
        self.recheck(e);
    }

    /// Updates whether equation `e` holds.
    fn recheck(&mut self, e: usize) {
        let mut g = Grad::default();
        let r = eval(&self.sys.eqs[e].0, &self.sys.vars, &mut g);
        let bad = r.is_nan() || r.abs() > RES_TOL;
        if bad != self.unsolved[e] {
            self.unsolved[e] = bad;
            if bad {
                self.unsolved_count += 1;
            } else {
                self.unsolved_count -= 1;
            }
        }
    }

    /// The row of the Jacobian of `eq` on its variables that are not pinned,
    /// as `(variable, derivative)` without repeated variables.
    fn row(&self, eq: &Eq, g: &mut Grad) -> Vec<(usize, f64)> {
        eval(eq, &self.sys.vars, g);
        let mut row: Vec<(usize, f64)> = Vec::with_capacity(g.entries.len());
        for &(v, d) in &g.entries {
            if v < self.sys.vars.len() && !self.pinned(v) {
                match row.iter_mut().find(|(w, _)| *w == v) {
                    Some((_, x)) => *x += d,
                    None => row.push((v, d)),
                }
            }
        }
        row
    }

    /// Factors the Jacobian of the block rooted at `root` (and sets the
    /// positions of its variables) when it has no factorization, or when
    /// rotations have filled its factor in to more than twice what it was
    /// (see [`BlockQr::nnz`]).
    fn ensure_qr(&mut self, root: usize) {
        let m = self
            .blocks
            .entry(root)
            .or_insert_with(|| Members::single(root));
        if m.qr
            .as_ref()
            .is_some_and(|q| q.nnz <= 2 * q.factored_nnz + 4 * m.vars.len())
        {
            return;
        }
        let mut vars = m.vars.clone();
        let mut eqs = m.eqs.clone();
        vars.sort_unstable();
        eqs.sort_unstable();
        // The columns: the variables in increasing order, as the solver
        // numbers a block's columns.
        for (i, &v) in vars.iter().enumerate() {
            self.pos[v] = i;
        }
        let mut j = sparse::Rows::new(vars.len());
        let mut g = Grad::default();
        for &e in &eqs {
            let mut entries: Vec<(usize, f64)> = self
                .row(&self.sys.eqs[e].0, &mut g)
                .into_iter()
                .map(|(v, d)| (self.pos[v], d))
                .collect();
            j.push(&mut entries);
        }
        let (qr, order, smax) = sparse_qr(&j);
        let s = smax.max(1.0);
        let new_of = sparse::inverse(&order);
        for (i, &v) in vars.iter().enumerate() {
            self.pos[v] = new_of[i];
        }
        let trusted = qr.min_pivot >= CLEARLY_INDEPENDENT * s
            && qr.max_dropped <= CLEARLY_DEPENDENT * s
            && (qr.rank == 0 || qr.min_singular_estimate(8) > CLEARLY_INDEPENDENT * s);
        let m = self.blocks.get_mut(&root).expect("made above");
        let nnz = qr.rows.iter().flatten().map(Vec::len).sum();
        m.qr = Some(BlockQr {
            nnz,
            factored_nnz: nnz,
            rows: qr.rows,
            s_lo: s,
            // The power iteration of `norm2` comes up to the largest
            // singular value from below.
            s_hi: 2.0 * s,
            trusted,
        });
    }

    /// What adding `kind` to the sketch would do to the rank, when the
    /// geometry satisfies it already and the decision is clear; `None`
    /// leaves the candidate to the solver. A candidate decided
    /// [`Decision::Independent`] is added by [`Incremental::accept`].
    pub(crate) fn decide(&mut self, sk: &Sketch, kind: &ConstraintKind) -> Option<Decision> {
        self.pending = None;
        // A candidate in a sketch that does not hold would move it; an
        // offset brings a variable; a new joint changes the equations of
        // the tangencies and the like.
        if self.unsolved_count > 0
            || matches!(kind, ConstraintKind::Offset(..))
            || (matches!(kind, ConstraintKind::Coincident(..)) && !self.sensitive.is_empty())
        {
            return None;
        }
        let eqs = self.sys.equations_for(sk, kind);
        let mut g = Grad::default();
        let mut rows: Vec<Vec<(usize, f64)>> = Vec::with_capacity(eqs.len());
        let mut roots: Vec<usize> = Vec::new();
        for eq in &eqs {
            if is_pin(eq) {
                return None;
            }
            let free = self.free_vars(eq);
            if free.is_empty() {
                return None;
            }
            let r = eval(eq, &self.sys.vars, &mut g);
            if r.is_nan() || r.abs() > RES_TOL {
                return None;
            }
            for v in free {
                roots.push(self.find(v));
            }
            rows.push(self.row(eq, &mut g));
        }
        roots.sort_unstable();
        roots.dedup();
        for &r in &roots {
            self.ensure_qr(r);
        }
        if roots.iter().any(|&r| !self.qr_of(r).trusted) {
            return None;
        }
        // The blocks joined: the largest keeps its positions, the others
        // follow it.
        roots.sort_by_key(|r| (std::cmp::Reverse(self.blocks[r].vars.len()), *r));
        let mut offsets = Vec::with_capacity(roots.len());
        let mut total = 0;
        for r in &roots {
            offsets.push(total);
            total += self.blocks[r].vars.len();
        }
        let offset_of = |me: &mut Self, v: usize| {
            let r = me.find(v);
            let k = roots
                .iter()
                .position(|x| *x == r)
                .expect("a root of the candidate");
            offsets[k] + me.pos[v]
        };
        let mut placed: Vec<Vec<(usize, f64)>> = Vec::with_capacity(rows.len());
        let (mut row_max, mut row_sq) = (0.0f64, 0.0f64);
        for row in &rows {
            let mut p: Vec<(usize, f64)> =
                row.iter().map(|&(v, d)| (offset_of(self, v), d)).collect();
            p.sort_unstable_by_key(|e| e.0);
            let sq: f64 = p.iter().map(|(_, d)| d * d).sum();
            row_max = row_max.max(sq.sqrt());
            row_sq += sq;
            placed.push(p);
        }
        let s_lo = roots
            .iter()
            .map(|&r| self.qr_of(r).s_lo)
            .fold(row_max.max(1.0), f64::max);
        let s_hi = (roots
            .iter()
            .map(|&r| self.qr_of(r).s_hi.powi(2))
            .sum::<f64>()
            + row_sq)
            .sqrt()
            .max(1.0);
        let drop = RANK_THRESHOLD * s_lo;
        let mut x = std::mem::take(&mut self.x);
        // The rows of the blocks, by position in the joined block.
        let base = |gp: usize| -> Option<Cow<'_, [(usize, f64)]>> {
            let k = offsets.partition_point(|o| *o <= gp) - 1;
            let row = self.qr_of(roots[k]).rows.get(gp - offsets[k])?.as_ref()?;
            Some(if offsets[k] == 0 {
                Cow::Borrowed(row.as_slice())
            } else {
                Cow::Owned(row.iter().map(|&(c, v)| (c + offsets[k], v)).collect())
            })
        };
        if x.len() < total {
            x.resize(total, 0.0);
        }
        let mut overlay: HashMap<usize, Vec<(usize, f64)>> = HashMap::new();
        let mut raised = 0;
        let mut clear = true;
        for p in &placed {
            let (pivot, dropped) = rotate_in(&base, &mut overlay, &mut x, p, drop);
            if dropped > CLEARLY_DEPENDENT * s_lo {
                clear = false;
            }
            if let Some(v) = pivot {
                if v < CLEARLY_INDEPENDENT * s_hi {
                    clear = false;
                }
                raised += 1;
            }
        }
        self.x = x;
        if !clear {
            return None;
        }
        let decision = if raised == 0 {
            Decision::Implied
        } else if raised < eqs.len() {
            Decision::Redundant
        } else {
            Decision::Independent(raised)
        };
        if matches!(decision, Decision::Independent(_)) {
            self.pending = Some(Pending {
                eqs,
                roots,
                offsets,
                overlay,
                row_max,
                row_sq,
            });
        }
        Some(decision)
    }

    /// Adds the candidate [`Incremental::decide`] decided independent last,
    /// now constraint `id` of `sk`: its equations join the system and its
    /// rotations the factorization of the joined block.
    pub(crate) fn accept(&mut self, sk: &Sketch, id: ConstraintId) {
        let p = self.pending.take().expect("an independent candidate");
        let main = p.roots[0];
        let mut qr = self
            .blocks
            .get_mut(&main)
            .and_then(|m| m.qr.take())
            .expect("factored by decide");
        for (k, &r) in p.roots.iter().enumerate().skip(1) {
            let off = p.offsets[k];
            let m = self.blocks.remove(&r).expect("factored by decide");
            let other = m.qr.expect("factored by decide");
            for row in other.rows {
                qr.rows
                    .push(row.map(|row| row.into_iter().map(|(c, v)| (c + off, v)).collect()));
            }
            qr.s_lo = qr.s_lo.max(other.s_lo);
            qr.s_hi = (qr.s_hi.powi(2) + other.s_hi.powi(2)).sqrt();
            qr.trusted &= other.trusted;
            qr.nnz += other.nnz;
            qr.factored_nnz += other.factored_nnz;
            for &v in &m.vars {
                self.pos[v] += off;
            }
            let main_m = self.blocks.get_mut(&main).expect("the main block");
            main_m.vars.extend(m.vars);
            main_m.eqs.extend(m.eqs);
            self.parent[r] = main;
        }
        for (gp, row) in p.overlay {
            let was = qr.rows[gp].as_ref().map_or(0, Vec::len);
            qr.nnz = qr.nnz + row.len() - was;
            qr.rows[gp] = Some(row);
        }
        qr.s_lo = qr.s_lo.max(p.row_max);
        qr.s_hi = (qr.s_hi.powi(2) + p.row_sq).sqrt();
        let start = self.sys.eqs.len();
        let n = p.eqs.len();
        for eq in p.eqs {
            self.sys.eqs.push((eq, Some(id)));
        }
        for e in start..start + n {
            self.index(e);
        }
        // The equations joined no other block (their variables are in the
        // blocks joined above), so the factorization is that of the block.
        let root = self.find(main);
        if let Some(m) = self.blocks.get_mut(&root) {
            m.qr = Some(qr);
        }
        self.joined(sk, id, start, n);
    }

    /// Records a constraint just added (equations `start..start + n`): a
    /// coincidence of two points is a joint, a sensitive constraint is
    /// kept track of.
    fn joined(&mut self, sk: &Sketch, id: ConstraintId, start: usize, n: usize) -> bool {
        let kind = &sk.constraints[&id].kind;
        if sensitive(kind) {
            self.sensitive.push((id, start, n));
        }
        if let ConstraintKind::Coincident(a, b) = kind
            && self.sys.point_var.contains_key(a)
            && self.sys.point_var.contains_key(b)
        {
            let (ra, rb) = (
                super::joint_root(&self.sys.joined, *a),
                super::joint_root(&self.sys.joined, *b),
            );
            if ra != rb {
                self.sys.joined.insert(ra.max(rb), ra.min(rb));
                return true;
            }
        }
        false
    }

    /// Follows the solver: it accepted constraint `id` (now in `sk`) on the
    /// copy `trial` of some parts of the sketch, and the geometry of those
    /// parts is now that of the solution. False when the system cannot
    /// follow (a constraint whose equations changed shape, a new pin): the
    /// caller makes it again from the sketch.
    pub(crate) fn sync(&mut self, sk: &Sketch, trial: &Sketch, id: ConstraintId) -> bool {
        self.pending = None;
        let mut changed: Vec<usize> = Vec::new();
        for (eid, _) in &trial.entities {
            if sk.is_reference(*eid) {
                continue;
            }
            let mut set = |me: &mut Self, i: usize, val: f64| {
                if me.sys.vars[i].to_bits() != val.to_bits() {
                    me.sys.vars[i] = val;
                    changed.push(i);
                }
            };
            match sk.entities.get(eid) {
                Some(Entity::Point { pos }) => {
                    if let Some(&i) = self.sys.point_var.get(eid) {
                        set(self, i, pos.x);
                        set(self, i + 1, pos.y);
                    }
                }
                Some(Entity::Circle { radius: r, .. } | Entity::Ellipse { minor: r, .. }) => {
                    if let Some(&i) = self.sys.radius_var.get(eid) {
                        set(self, i, *r);
                    }
                }
                _ => {}
            }
        }
        let kind = &sk.constraints[&id].kind;
        let eqs = self.sys.equations_for(sk, kind);
        if eqs.iter().any(is_pin) {
            return false;
        }
        let start = self.sys.eqs.len();
        let n = eqs.len();
        for eq in eqs {
            self.sys.eqs.push((eq, Some(id)));
        }
        let joint = self.joined(sk, id, start, n);
        // Equations that depend on the geometry or the joints, again.
        let mut redone: Vec<usize> = Vec::new();
        if joint || !changed.is_empty() {
            for k in 0..self.sensitive.len() {
                let (cid, at, len) = self.sensitive[k];
                let fresh = self.sys.equations_for(sk, &sk.constraints[&cid].kind);
                if fresh.len() != len {
                    return false;
                }
                for (i, eq) in fresh.into_iter().enumerate() {
                    if eq != self.sys.eqs[at + i].0 {
                        if self.free_vars(&eq) != self.free_vars(&self.sys.eqs[at + i].0)
                            || is_pin(&eq)
                        {
                            return false;
                        }
                        self.sys.eqs[at + i].0 = eq;
                        redone.push(at + i);
                    }
                }
            }
        }
        for e in start..start + n {
            self.index(e);
            if let Some(&v) = self.free_vars(&self.sys.eqs[e].0).first() {
                self.invalidate(v);
            }
        }
        let mut again: Vec<usize> = redone.clone();
        for &v in &changed {
            if !self.pinned(v) {
                self.invalidate(v);
            }
            again.extend(self.users[v].iter().copied());
        }
        for &e in &redone {
            if let Some(&v) = self.free_vars(&self.sys.eqs[e].0).first() {
                self.invalidate(v);
            }
        }
        again.sort_unstable();
        again.dedup();
        for e in again {
            self.recheck(e);
        }
        true
    }

    /// Is the system the one the solver builds from `sk` (the same
    /// variables with the same values, the same equations in the same
    /// order)? Tests.
    #[cfg(test)]
    pub(crate) fn matches(&self, sk: &Sketch) -> bool {
        let fresh = System::build(sk);
        fresh.vars.len() == self.sys.vars.len()
            && fresh
                .vars
                .iter()
                .zip(&self.sys.vars)
                .all(|(a, b)| a.to_bits() == b.to_bits())
            && fresh.eqs == self.sys.eqs
            && fresh.pinned == self.sys.pinned
    }
}

/// Rotates the row `row` (`(position, value)` in increasing positions) into
/// the factor `R` whose rows are those of `overlay` or else of `base`, as
/// `SparseQr::new` does, keeping the rows it changes or adds in `overlay`.
/// `x` is a zero scratch vector as long as the positions (left zero).
/// Returns the value that started a new row of `R` (the row was
/// independent of those before it) and the largest value dropped at a
/// column without a row.
fn rotate_in<'a>(
    base: &impl Fn(usize) -> Option<Cow<'a, [(usize, f64)]>>,
    overlay: &mut HashMap<usize, Vec<(usize, f64)>>,
    x: &mut [f64],
    row: &[(usize, f64)],
    drop: f64,
) -> (Option<f64>, f64) {
    let mut active: Vec<usize> = Vec::with_capacity(row.len());
    for &(c, v) in row {
        if v != 0.0 {
            x[c] = v;
            active.push(c);
        }
    }
    let (mut pivot, mut dropped) = (None, 0.0f64);
    let mut next: Vec<usize> = Vec::new();
    let mut at = 0;
    while at < active.len() {
        let c = active[at];
        let v = x[c];
        if v == 0.0 {
            at += 1;
            continue;
        }
        let r: Option<Vec<(usize, f64)>> = match overlay.get(&c) {
            Some(r) => Some(r.clone()),
            None => base(c).map(Cow::into_owned),
        };
        let Some(r) = r else {
            if v.abs() > drop {
                let new_row: Vec<(usize, f64)> = active[at..].iter().map(|&k| (k, x[k])).collect();
                for &k in &active[at..] {
                    x[k] = 0.0;
                }
                overlay.insert(c, new_row);
                pivot = Some(v.abs());
                active.clear();
                break;
            }
            dropped = dropped.max(v.abs());
            x[c] = 0.0;
            at += 1;
            continue;
        };
        let a = r[0].1;
        let h = a.hypot(v);
        let (cs, sn) = (a / h, v / h);
        x[c] = 0.0;
        // R's row and the rest of x, merged by column.
        let mut merged: Vec<(usize, f64)> = Vec::with_capacity(r.len() + active.len());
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
        overlay.insert(c, merged);
        std::mem::swap(&mut active, &mut next);
        at = 0;
    }
    for &k in &active {
        x[k] = 0.0;
    }
    (pivot, dropped)
}
