//! Healing: from a placed [`Drawing`] to a clean network of curves.
//!
//! Every segment end is snapped to a *node*: ends closer than the join
//! tolerance share one node, so contours that a file leaves a hair apart
//! (rounded coordinates, separate DXF `LINE`s, an SVG `Z` a few
//! micrometres off) become one chain without any constraint. Pieces that
//! shrink to nothing are dropped, and a curve drawn twice (a fill and its
//! outline, a trace that overlaps itself) is kept once.
//!
//! Nothing is hidden: every node used by a single curve end is an open end,
//! with the distance to the nearest other open end when one is near (the
//! tolerance that would close it); nodes where three or more curves meet
//! and points where curves cross are reported too. These [`Issue`]s carry
//! their position so a dialog can show and zoom to them.

use super::{Drawing, Seg};
use cad_math::Point2;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How a drawing is healed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HealOptions {
    /// Ends closer than this share a node (drawing units after placement,
    /// normally millimetres).
    pub join_tolerance: f64,
    /// Segments smaller than this in every direction are dropped.
    pub min_size: f64,
    /// Keep a curve that repeats another one only once.
    pub remove_duplicates: bool,
    /// Look for points where curves cross (the slowest check).
    pub find_crossings: bool,
    /// Open ends this far apart or closer are reported as a gap (with its
    /// size), as a multiple of the join tolerance (at least a tenth of the
    /// drawing's diagonal is searched).
    pub gap_search: f64,
    /// Only shapes on these layers (`None`: every visible layer).
    pub layers: Option<Vec<usize>>,
    /// At most this many issues of each kind are listed (all are counted).
    pub max_issues: usize,
}

impl Default for HealOptions {
    fn default() -> Self {
        HealOptions {
            join_tolerance: 0.01,
            min_size: 1e-6,
            remove_duplicates: true,
            find_crossings: true,
            gap_search: 100.0,
            layers: None,
            max_issues: 500,
        }
    }
}

/// A curve of the healed network.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    /// The geometry (its ends lie within the join tolerance of its nodes).
    pub seg: Seg,
    /// Node at the start.
    pub start: usize,
    /// Node at the end (the start node for a closed curve).
    pub end: usize,
    /// Index of the shape of the drawing it came from.
    pub shape: usize,
}

/// What healing found.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum IssueKind {
    /// A curve end no other curve meets: the contour is open here.
    OpenEnd,
    /// Two open ends this far apart: a join tolerance a little above
    /// `size` closes it.
    Gap {
        /// Distance between the ends.
        size: f64,
    },
    /// Three or more curve ends meet (allowed; profiles are still found,
    /// but a trace usually does not mean it).
    Branch {
        /// How many curve ends meet.
        ends: usize,
    },
    /// Two curves cross away from their ends.
    Crossing,
}

/// A problem with its place.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    /// What it is.
    pub kind: IssueKind,
    /// Where (drawing units).
    pub at: Point2,
    /// The shape it concerns.
    pub shape: Option<usize>,
}

/// Counts of what healing did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HealStats {
    /// Segments read.
    pub segments: usize,
    /// Curves kept.
    pub curves: usize,
    /// Nodes (curve ends after joining).
    pub nodes: usize,
    /// Ends that were moved onto a node to join (not already exactly on
    /// it).
    pub gaps_closed: usize,
    /// The largest of those moves.
    pub largest_gap_closed: f64,
    /// Curves dropped as duplicates.
    pub duplicates_removed: usize,
    /// Segments dropped as too small.
    pub degenerate_removed: usize,
    /// Open ends.
    pub open_ends: usize,
    /// Nodes where three or more ends meet.
    pub branches: usize,
    /// Crossings found.
    pub crossings: usize,
    /// Closed loops (chains whose every node joins two ends, closed curves
    /// included).
    pub closed_loops: usize,
}

/// A healed drawing, ready to become sketch geometry.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Healed {
    /// Node positions.
    pub nodes: Vec<Point2>,
    /// Curves between nodes.
    pub curves: Vec<Curve>,
    /// Loose points (DXF `POINT`).
    pub points: Vec<Point2>,
    /// Problems, by kind and position (see [`HealOptions::max_issues`]).
    pub issues: Vec<Issue>,
    /// Counts.
    pub stats: HealStats,
}

/// Grid of nodes for snapping ends within a tolerance.
struct NodeGrid {
    cell: f64,
    cells: HashMap<(i64, i64), Vec<usize>>,
    nodes: Vec<Point2>,
}

impl NodeGrid {
    fn new(cell: f64) -> Self {
        NodeGrid {
            cell,
            cells: HashMap::new(),
            nodes: Vec::new(),
        }
    }

    fn key(&self, p: Point2) -> (i64, i64) {
        (
            (p.x / self.cell).floor() as i64,
            (p.y / self.cell).floor() as i64,
        )
    }

    /// The node within `tol` of `p` nearest to it, or a new node at `p`;
    /// with the distance moved.
    fn snap(&mut self, p: Point2, tol: f64) -> (usize, f64) {
        let (kx, ky) = self.key(p);
        let mut best: Option<(usize, f64)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(list) = self.cells.get(&(kx + dx, ky + dy)) {
                    for &n in list {
                        let d = self.nodes[n].distance(p);
                        if d <= tol && best.is_none_or(|(_, bd)| d < bd) {
                            best = Some((n, d));
                        }
                    }
                }
            }
        }
        if let Some(b) = best {
            return b;
        }
        let n = self.nodes.len();
        self.nodes.push(p);
        self.cells.entry((kx, ky)).or_default().push(n);
        (n, 0.0)
    }
}

/// Size of a segment: the larger side of its box.
fn size(seg: &Seg) -> f64 {
    let (lo, hi) = seg.bounds();
    (hi - lo).max_element()
}

/// Is the curve closed on itself (a full circle or ellipse, a closed
/// spline) rather than a piece between two ends?
fn closes_on_itself(seg: &Seg, tol: f64) -> bool {
    seg.is_full_ellipse() || (seg.start().distance(seg.end()) <= tol && size(seg) > 2.0 * tol)
}

/// Heals `drawing` (already placed: units, scale and position applied).
pub fn heal(drawing: &Drawing, opts: &HealOptions) -> Healed {
    let tol = opts.join_tolerance.max(1e-9);
    let mut out = Healed::default();
    let mut grid = NodeGrid::new(tol * 2.0);
    let take_layer = |l: usize| match &opts.layers {
        Some(list) => list.contains(&l),
        None => drawing.layers.get(l).is_none_or(|x| x.visible),
    };
    // Duplicates: curves between the same two nodes with the same middle.
    let mut by_ends: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    for (si, shape) in drawing.shapes.iter().enumerate() {
        if !take_layer(shape.layer) {
            continue;
        }
        for contour in &shape.contours {
            let mut segs: Vec<&Seg> = contour.segs.iter().collect();
            // A closed contour whose last segment stops short of its start:
            // the file closes it, so close it.
            let closing = match (contour.closed, segs.first(), segs.last()) {
                (true, Some(first), Some(last)) if last.end().distance(first.start()) > tol => {
                    Some(Seg::Line {
                        a: last.end(),
                        b: first.start(),
                    })
                }
                _ => None,
            };
            if let Some(c) = &closing {
                segs.push(c);
            }
            for seg in segs {
                out.stats.segments += 1;
                if size(seg) < opts.min_size.max(f64::MIN_POSITIVE) {
                    out.stats.degenerate_removed += 1;
                    continue;
                }
                let closed = closes_on_itself(seg, tol);
                let (s, ds) = grid.snap(seg.start(), tol);
                let (e, de) = if closed {
                    (s, 0.0)
                } else {
                    grid.snap(seg.end(), tol)
                };
                for d in [ds, de] {
                    if d > 1e-12 * (1.0 + seg.start().length()) {
                        out.stats.gaps_closed += 1;
                        out.stats.largest_gap_closed = out.stats.largest_gap_closed.max(d);
                    }
                }
                if s == e && !closed {
                    // Shrank to nothing between joined ends.
                    out.stats.degenerate_removed += 1;
                    continue;
                }
                if opts.remove_duplicates {
                    let key = (s.min(e), s.max(e));
                    let mid = seg.at(0.5);
                    let dup = by_ends.get(&key).is_some_and(|list| {
                        list.iter().any(|&c| {
                            let other = &out.curves[c].seg;
                            other.at(0.5).distance(mid) <= tol
                                && (size(other) - size(seg)).abs() <= tol
                        })
                    });
                    if dup {
                        out.stats.duplicates_removed += 1;
                        continue;
                    }
                    by_ends.entry(key).or_default().push(out.curves.len());
                }
                out.curves.push(Curve {
                    seg: seg.clone(),
                    start: s,
                    end: e,
                    shape: si,
                });
            }
        }
    }
    out.nodes = grid.nodes;
    out.points = drawing
        .points
        .iter()
        .filter(|(_, l)| take_layer(*l))
        .map(|(p, _)| *p)
        .collect();
    out.stats.curves = out.curves.len();
    out.stats.nodes = out.nodes.len();
    diagnose(&mut out, opts, tol);
    out
}

/// Open ends, gaps, branches, loops and crossings.
fn diagnose(out: &mut Healed, opts: &HealOptions, tol: f64) {
    let n = out.nodes.len();
    let mut degree = vec![0usize; n];
    let mut shape_at = vec![None; n];
    for c in &out.curves {
        degree[c.start] += 1;
        degree[c.end] += 1;
        shape_at[c.start].get_or_insert(c.shape);
        shape_at[c.end].get_or_insert(c.shape);
    }
    let mut listed = HashMap::<&'static str, usize>::new();
    let mut push = |out: &mut Healed, kind: IssueKind, at: Point2, shape: Option<usize>| {
        let tag = match kind {
            IssueKind::OpenEnd => "open",
            IssueKind::Gap { .. } => "gap",
            IssueKind::Branch { .. } => "branch",
            IssueKind::Crossing => "crossing",
        };
        let k = listed.entry(tag).or_default();
        if *k < opts.max_issues {
            *k += 1;
            out.issues.push(Issue { kind, at, shape });
        }
    };
    // Open ends, and the gaps between them.
    let open: Vec<usize> = (0..n).filter(|i| degree[*i] == 1).collect();
    out.stats.open_ends = open.len();
    // Far enough to pair the ends of a contour left open by a sizeable
    // gap: a multiple of the tolerance, or a tenth of the drawing.
    let diagonal = {
        let mut lo = Point2::splat(f64::INFINITY);
        let mut hi = Point2::splat(f64::NEG_INFINITY);
        for p in &out.nodes {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        if lo.x.is_finite() {
            lo.distance(hi)
        } else {
            0.0
        }
    };
    let reach = (tol * opts.gap_search.max(1.0)).max(diagonal * 0.1);
    let mut gap_grid = NodeGrid::new(reach);
    let mut index_of: HashMap<usize, usize> = HashMap::new();
    for &i in &open {
        let before = gap_grid.nodes.len();
        let (k, _) = gap_grid.snap(out.nodes[i], 0.0);
        if k == before {
            index_of.insert(k, i);
        }
    }
    let mut paired = vec![false; n];
    for &i in &open {
        push(out, IssueKind::OpenEnd, out.nodes[i], shape_at[i]);
        if paired[i] {
            continue;
        }
        // The nearest other open end within reach.
        let p = out.nodes[i];
        let (kx, ky) = gap_grid.key(p);
        let mut best: Option<(usize, f64)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(list) = gap_grid.cells.get(&(kx + dx, ky + dy)) {
                    for k in list {
                        let j = index_of[k];
                        if j == i {
                            continue;
                        }
                        let d = out.nodes[j].distance(p);
                        if d <= reach && best.is_none_or(|(_, bd)| d < bd) {
                            best = Some((j, d));
                        }
                    }
                }
            }
        }
        if let Some((j, d)) = best {
            paired[i] = true;
            paired[j] = true;
            push(
                out,
                IssueKind::Gap { size: d },
                (p + out.nodes[j]) * 0.5,
                shape_at[i],
            );
        }
    }
    for i in 0..n {
        if degree[i] >= 3 {
            out.stats.branches += 1;
            push(
                out,
                IssueKind::Branch { ends: degree[i] },
                out.nodes[i],
                shape_at[i],
            );
        }
    }
    // Closed loops: connected groups of curves whose nodes all join two
    // ends.
    let mut parent: Vec<usize> = (0..n).collect();
    fn root(p: &mut [usize], mut i: usize) -> usize {
        while p[i] != i {
            p[i] = p[p[i]];
            i = p[i];
        }
        i
    }
    for c in &out.curves {
        let (a, b) = (root(&mut parent, c.start), root(&mut parent, c.end));
        if a != b {
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut good: HashMap<usize, bool> = HashMap::new();
    for c in &out.curves {
        let r = root(&mut parent, c.start);
        let ok = degree[c.start] == 2 && degree[c.end] == 2;
        let e = good.entry(r).or_insert(true);
        *e &= ok;
    }
    out.stats.closed_loops = good.values().filter(|ok| **ok).count();
    if opts.find_crossings {
        crossings(out, opts, tol, &mut push);
    }
}

/// Points where two curves cross away from a shared node: their
/// flattenings are intersected, piece by piece, through a grid.
fn crossings(
    out: &mut Healed,
    _opts: &HealOptions,
    tol: f64,
    push: &mut dyn FnMut(&mut Healed, IssueKind, Point2, Option<usize>),
) {
    // Flatten every curve.
    let mut pieces: Vec<(usize, Point2, Point2)> = Vec::new();
    for (ci, c) in out.curves.iter().enumerate() {
        let pts = c.seg.flatten(tol.max(size(&c.seg) * 1e-3), 256);
        for w in pts.windows(2) {
            pieces.push((ci, w[0], w[1]));
        }
    }
    if pieces.is_empty() {
        return;
    }
    // Grid cell: about the typical piece length.
    let mut total = 0.0;
    for (_, a, b) in &pieces {
        total += a.distance(*b);
    }
    let cell = (total / pieces.len() as f64).max(tol * 4.0) * 2.0;
    let key = |p: Point2| ((p.x / cell).floor() as i64, (p.y / cell).floor() as i64);
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (k, (_, a, b)) in pieces.iter().enumerate() {
        let (lo, hi) = (a.min(*b), a.max(*b));
        let (k0, k1) = (key(lo), key(hi));
        // Long pieces cover many cells; cap the work per piece.
        if (k1.0 - k0.0 + 1) * (k1.1 - k0.1 + 1) > 4096 {
            grid.entry(k0).or_default().push(k);
            continue;
        }
        for x in k0.0..=k1.0 {
            for y in k0.1..=k1.1 {
                grid.entry((x, y)).or_default().push(k);
            }
        }
    }
    let near_node = |c: &Curve, p: Point2, nodes: &[Point2]| {
        nodes[c.start].distance(p) <= tol * 4.0 || nodes[c.end].distance(p) <= tol * 4.0
    };
    let mut seen: std::collections::HashSet<(usize, usize, i64, i64)> = Default::default();
    let mut found: Vec<(Point2, usize)> = Vec::new();
    let mut cells: Vec<_> = grid.into_iter().collect();
    cells.sort_by_key(|(k, _)| *k);
    for (_, list) in cells {
        for (x, &i) in list.iter().enumerate() {
            for &j in &list[x + 1..] {
                let (ci, a, b) = pieces[i];
                let (cj, c, d) = pieces[j];
                if ci == cj {
                    continue;
                }
                let Some(p) = seg_cross(a, b, c, d) else {
                    continue;
                };
                let (cu, cv) = (&out.curves[ci], &out.curves[cj]);
                if near_node(cu, p, &out.nodes) && near_node(cv, p, &out.nodes) {
                    continue;
                }
                let k = key(p);
                if seen.insert((ci.min(cj), ci.max(cj), k.0, k.1)) {
                    found.push((p, cu.shape));
                }
            }
        }
    }
    out.stats.crossings = found.len();
    for (p, s) in found {
        push(out, IssueKind::Crossing, p, Some(s));
    }
}

/// The crossing point of segments `ab` and `cd` (proper crossings only).
fn seg_cross(a: Point2, b: Point2, c: Point2, d: Point2) -> Option<Point2> {
    let r = b - a;
    let s = d - c;
    let den = r.perp_dot(s);
    if den.abs() <= f64::MIN_POSITIVE * 16.0 {
        return None;
    }
    let t = (c - a).perp_dot(s) / den;
    let u = (c - a).perp_dot(r) / den;
    (0.0..=1.0)
        .contains(&t)
        .then_some(())
        .filter(|_| (0.0..=1.0).contains(&u))
        .map(|_| a + r * t)
}

#[cfg(test)]
mod tests;
