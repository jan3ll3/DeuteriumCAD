//! Fold-back: where a round's radius exceeds the edge's radius of
//! curvature on a span that curves towards the material, the rolling
//! ball's spine folds back and the canal surface crosses itself (a
//! swallowtail). The edge is split at the fold, the two pieces are
//! blended as a chain through it, and the blend is trimmed at the
//! crease where the two sides cross, as a surfacer does; see
//! `docs/kernel.md`, "Blends", and FIL-14.

use super::chain::Chain;
use super::station::{Section, Solver, sides};
use super::surface::BlendSurface;
use super::topology::{Applied, ChainBlend, Fail, detach, replace_run};
use cad_brep::validate::pcurve_tolerance;
use cad_brep::{Body, EdgeId, TopoName, VertexId};
use cad_geom::{Curve2, Curve3, Nurbs};
use cad_math::{Interval, Point3, Vec2, Vec3};
use std::collections::HashSet;

/// A junction of a chain made by splitting an edge at a fold: the fold's
/// parameter range on the edge (the stations where the spine runs
/// backwards) and its centre, where the edge was split.
#[derive(Clone, Debug)]
pub(crate) struct FoldJunction {
    pub chain: usize,
    /// The index of the junction in the chain (between pieces `junction`
    /// and `junction + 1`).
    pub junction: usize,
    pub t_lo: f64,
    pub t_hi: f64,
    pub t: f64,
    /// The name of the edge that was split, and which of its folds this
    /// is: the crease and its vertices are named after them.
    pub name: TopoName,
    pub index: usize,
}

/// The parameter runs of edge `e` over which the spine of `section`'s
/// ball runs backwards, from refined stations (coarse ones when `quick`:
/// a diagnosis, not a build).
fn fold_runs(
    body: &Body,
    e: EdgeId,
    section: &Section,
    quick: bool,
) -> Result<Vec<(f64, f64)>, Fail> {
    if !section.is_ball() {
        return Ok(Vec::new());
    }
    let sd = sides(body, e).map_err(|e| Fail::Topology(e.to_string()))?;
    let solver = Solver::new(body, sd, section.clone());
    let fit_tol = pcurve_tolerance(&body.tol) * 0.25;
    let st = solver
        .stations(fit_tol, 0.0, quick, true)
        .map_err(|(t, tr)| Fail::Station(t, tr))?;
    let mut runs: Vec<(f64, f64)> = Vec::new();
    let mut cur: Option<(f64, f64)> = None;
    for w in st.list.windows(2) {
        let adv = if w[0].conic.is_some() {
            ((w[1].cl - w[0].cl).dot(w[0].d)).min((w[1].cr - w[0].cr).dot(w[0].d))
        } else {
            (w[1].center - w[0].center).dot(w[0].d)
        };
        if adv <= 0.0 && w[1].t > w[0].t {
            cur = Some(match cur {
                Some((a, _)) => (a, w[1].t),
                None => (w[0].t, w[1].t),
            });
        } else if let Some(r) = cur.take() {
            runs.push(r);
        }
    }
    if let Some(r) = cur {
        runs.push(r);
    }
    Ok(runs)
}

/// Splits the edges of `chains` at their folds on a copy of `body`: the
/// chains come back with the pieces in place of the edges, with the
/// junctions the folds made. An edge whose fold reaches one of its ends
/// is left to fail as before.
pub(crate) fn split(
    body: &Body,
    chains: &[Chain],
    sections: &[Vec<Section>],
    feature: u32,
    quick: bool,
) -> Result<(Body, Vec<Chain>, Vec<FoldJunction>), Fail> {
    let mut work = body.clone();
    let mut out_chains = Vec::with_capacity(chains.len());
    let mut junctions = Vec::new();
    for (ci, chain) in chains.iter().enumerate() {
        let mut edges: Vec<(EdgeId, bool)> = Vec::new();
        for (k, &(e, fwd)) in chain.edges.iter().enumerate() {
            let runs = fold_runs(body, e, &sections[ci][k], quick)?;
            if runs.is_empty() {
                edges.push((e, fwd));
                continue;
            }
            let iv = body.edges[e].interval;
            let margin = 1e-3 * iv.length();
            if runs
                .iter()
                .any(|&(lo, hi)| lo <= iv.t0 + margin || hi >= iv.t1 - margin)
            {
                return Err(Fail::SelfIntersecting);
            }
            let name = body.edges[e].name;
            let mut pieces: Vec<EdgeId> = Vec::with_capacity(runs.len() + 1);
            let mut cur = e;
            for (i, &(lo, hi)) in runs.iter().enumerate() {
                let t = 0.5 * (lo + hi);
                let (_, next) = work.split_edge(
                    cur,
                    t,
                    TopoName::derived(feature, "fold", &[name, TopoName::new(0, i as u64)]),
                    name.split(feature, i as u32 + 1),
                );
                pieces.push(cur);
                cur = next;
            }
            pieces.push(cur);
            let base = edges.len();
            let m = runs.len();
            if fwd {
                edges.extend(pieces.iter().map(|&p| (p, true)));
            } else {
                edges.extend(pieces.iter().rev().map(|&p| (p, false)));
            }
            for (i, &(lo, hi)) in runs.iter().enumerate() {
                junctions.push(FoldJunction {
                    chain: ci,
                    junction: if fwd { base + i } else { base + m - 1 - i },
                    t_lo: lo,
                    t_hi: hi,
                    t: 0.5 * (lo + hi),
                    name,
                    index: i,
                });
            }
        }
        out_chains.push(Chain {
            edges,
            closed: chain.closed,
        });
    }
    Ok((work, out_chains, junctions))
}

/// The edges split at folds (the pieces whose stations may run
/// backwards): both pieces at every fold junction.
pub(crate) fn fold_pieces(chains: &[Chain], junctions: &[FoldJunction]) -> HashSet<EdgeId> {
    let mut set = HashSet::new();
    for j in junctions {
        let c = &chains[j.chain];
        let n = c.edges.len();
        set.insert(c.edges[j.junction].0);
        set.insert(c.edges[(j.junction + 1) % n].0);
    }
    set
}

/// The parameters of the closest approach of two curves over their
/// intervals (a coarse grid, then [`super::corner::refine_closest`]), the
/// point between them and their distance there.
fn crossing(a: &Curve3, ia: Interval, b: &Curve3, ib: Interval) -> (f64, f64, Point3, f64) {
    const N: usize = 64;
    let mut best = (ia.t0, ib.t0, f64::INFINITY);
    let pb: Vec<(f64, Point3)> = (0..=N)
        .map(|i| {
            let t = ib.lerp(i as f64 / N as f64);
            (t, b.eval(t))
        })
        .collect();
    for i in 0..=N {
        let ta = ia.lerp(i as f64 / N as f64);
        let p = a.eval(ta);
        for &(tb, q) in &pb {
            let d = p.distance(q);
            if d < best.2 {
                best = (ta, tb, d);
            }
        }
    }
    let (ta, tb) = super::corner::refine_closest(a, ia, b, ib, best.0, best.1);
    let (p, q) = (a.eval(ta), b.eval(tb));
    (ta, tb, (p + q) * 0.5, p.distance(q))
}

/// Solves a 3 × 3 system by Gaussian elimination with partial pivoting.
fn solve3(mut a: [[f64; 3]; 3], mut b: [f64; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let mut piv = col;
        for r in col + 1..3 {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-300 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for r in col + 1..3 {
            let f = a[r][col] / a[col][col];
            for c in col..3 {
                a[r][c] -= f * a[col][c];
            }
            b[r] -= f * b[col];
        }
    }
    let mut x = [0.0; 3];
    for r in (0..3).rev() {
        let mut s = b[r];
        for c in r + 1..3 {
            s -= a[r][c] * x[c];
        }
        x[r] = s / a[r][r];
    }
    Some(x)
}

/// Newton on `(tP, tN, sN)` for `P(tP, sP) = N(tN, sN)`; the solution and
/// its residual.
fn meet(p: &BlendSurface, n: &BlendSurface, s_p: f64, seed: [f64; 3]) -> ([f64; 3], f64) {
    let residual = |q: &[f64; 3]| -> Vec3 { p.eval(q[0], s_p) - n.eval(q[1], q[2]) };
    let mut q = seed;
    let mut f = residual(&q);
    for _ in 0..60 {
        if f.length() < 1e-12 {
            break;
        }
        let mut j = [[0.0; 3]; 3];
        for col in 0..3 {
            let h = 1e-6 * (1.0 + q[col].abs());
            let (mut up, mut dn) = (q, q);
            up[col] += h;
            dn[col] -= h;
            let (fu, fd) = (residual(&up), residual(&dn));
            for row in 0..3 {
                j[row][col] = (fu[row] - fd[row]) / (2.0 * h);
            }
        }
        let Some(dq) = solve3(j, [-f.x, -f.y, -f.z]) else {
            break;
        };
        let n0 = f.length();
        let mut step = 1.0;
        let mut accepted = false;
        for _ in 0..12 {
            let trial = [
                q[0] + dq[0] * step,
                q[1] + dq[1] * step,
                q[2] + dq[2] * step,
            ];
            let ft = residual(&trial);
            if ft.length() < n0 {
                q = trial;
                f = ft;
                accepted = true;
                break;
            }
            step *= 0.5;
        }
        if !accepted {
            break;
        }
    }
    (q, f.length())
}

/// Trims the blend at fold junction `fj` of the applied chain `cb`: the
/// two pieces' surfaces cross along a crease from `X`, where their
/// contact curves on the face across the fold cross, down to `Q` on the
/// junction section, where the swallowtail closes; the contact pieces
/// and the section above `Q` go, the crease joins the two blend faces.
pub(crate) fn trim(
    body: &mut Body,
    cb: &ChainBlend,
    applied: &mut Applied,
    fj: &FoldJunction,
    feature: u32,
) -> Result<(), Fail> {
    let tol = body.tol;
    let fit_tol = pcurve_tolerance(&tol) * 0.25;
    let near = fit_tol * 8.0;
    let n = cb.pieces.len();
    let (ia, ib) = (fj.junction, (fj.junction + 1) % n);
    // P ends at the fold (lower parameters), N starts there.
    let (ip, i_n) = if cb.pieces[ia].forward {
        (ia, ib)
    } else {
        (ib, ia)
    };
    let (p, nn) = (&cb.pieces[ip], &cb.pieces[i_n]);
    let (iv_p, iv_n) = (p.surf.stations.interval, nn.surf.stations.interval);
    let sec = applied.junctions[fj.junction];
    // The side across the fold: the one whose contact curves cross.
    let mut found: Option<(bool, f64, f64, Point3)> = None;
    for right in [false, true] {
        let (ta, tb, x, d) = crossing(
            p.surf.contact(right),
            Interval::raw(iv_p.t0, fj.t_lo),
            nn.surf.contact(right),
            Interval::raw(fj.t_hi, iv_n.t1),
        );
        if d <= near && found.is_none() {
            found = Some((right, ta, tb, x));
        }
    }
    let Some((cap_right, ta, tb, x)) = found else {
        return Err(Fail::SelfIntersecting);
    };
    let (s_cap, s_wall) = if cap_right { (1.0, 0.0) } else { (0.0, 1.0) };
    // The crease, from X down towards the junction section.
    let levels = 32;
    let mut samples: Vec<(Point3, Vec2, Vec2)> =
        vec![(x, p.surf.uv(ta, s_cap), nn.surf.uv(tb, s_cap))];
    let mut q = [ta, tb, s_cap];
    let mut s_p = s_cap;
    let mut step = (s_wall - s_cap) / levels as f64;
    let min_step = step.abs() * 1e-3;
    let close = 1e-3 * (fj.t_hi - fj.t_lo);
    let mut last_level = s_cap;
    while step.abs() >= min_step {
        let s_try = s_p + step;
        if (s_try - s_wall) * (s_wall - s_cap).signum() > 0.0 {
            break;
        }
        let (sol, res) = meet(&p.surf, &nn.surf, s_try, q);
        let inside = sol[0] <= fj.t + close && sol[1] >= fj.t - close;
        if res <= near && inside {
            q = sol;
            s_p = s_try;
            last_level = s_p;
            samples.push((
                p.surf.eval(sol[0], s_p),
                p.surf.uv(sol[0], s_p),
                nn.surf.uv(sol[1], sol[2]),
            ));
            if sol[1] - sol[0] < close {
                break;
            }
        } else {
            step *= 0.5;
        }
    }
    if samples.len() < 3 {
        return Err(Fail::Other(
            "the crease of a fold could not be followed".into(),
        ));
    }
    // Q on the section at the last level.
    let q_pt = p.surf.eval(fj.t, last_level);
    samples.push((
        q_pt,
        p.surf.uv(fj.t, last_level),
        nn.surf.uv(fj.t, last_level),
    ));
    let m = samples.len();
    let params: Vec<f64> = (0..m).map(|i| i as f64 / (m - 1) as f64).collect();
    let fit3 = |pts: Vec<Point3>| -> Result<Curve3, Fail> {
        Ok(Curve3::BSpline(
            Nurbs::interpolate_with_params(&pts, &params, 3)
                .map_err(|e| Fail::Other(format!("crease: {e}")))?,
        ))
    };
    let fit2 = |pts: Vec<Vec2>| -> Result<Curve2, Fail> {
        let v: Vec<Vec3> = pts.iter().map(|p| Vec3::new(p.x, p.y, 0.0)).collect();
        Ok(Curve2::BSpline(
            Nurbs::interpolate_with_params(&v, &params, 3)
                .map_err(|e| Fail::Other(format!("crease pcurve: {e}")))?,
        ))
    };
    let crease = fit3(samples.iter().map(|s| s.0).collect())?;
    let pc_p = fit2(samples.iter().map(|s| s.1).collect())?;
    let pc_n = fit2(samples.iter().map(|s| s.2).collect())?;
    let iv = Interval::raw(0.0, 1.0);

    // Topology. The cap contacts: split at X; the pieces at the junction
    // are doomed and the two new vertices become one.
    let side = cap_right as usize;
    let (c_p, c_n) = (applied.contacts[ip][side], applied.contacts[i_n][side]);
    let (f_p, f_n) = (applied.faces[ip], applied.faces[i_n]);
    let which = TopoName::new(0, fj.index as u64);
    let x_name = TopoName::derived(feature, "fold_x", &[fj.name, which]);
    let split_contact =
        |body: &mut Body, c: EdgeId, t: f64, at_start: bool| -> (VertexId, EdgeId) {
            let original = body.edges[c].name;
            let doomed_name = TopoName::derived(feature, "doomed", &[original, x_name]);
            let (v, e2) = body.split_edge(c, t, x_name, doomed_name);
            if at_start {
                // [t0, t] touches the junction: it is doomed, the rest keeps
                // the name.
                body.edges[e2].name = original;
                body.edges[c].name = doomed_name;
                (v, c)
            } else {
                (v, e2)
            }
        };
    let (vx, doomed_p) = split_contact(body, c_p, ta, false);
    let (vx2, doomed_n) = split_contact(body, c_n, tb, true);
    // N's contact lives on under a new id (another fold of the same
    // piece looks it up).
    applied.contacts[i_n][side] = body.vertices[vx2]
        .edges
        .iter()
        .copied()
        .find(|&e| e != doomed_n)
        .unwrap_or(c_n);
    // Weld vx2 into vx.
    let edges_at: Vec<EdgeId> = body.vertices[vx2].edges.to_vec();
    for e in edges_at {
        let edge = &mut body.edges[e];
        if edge.start == vx2 {
            edge.start = vx;
        }
        if edge.end == vx2 {
            edge.end = vx;
        }
        if !body.vertices[vx].edges.contains(&e) {
            body.vertices[vx].edges.push(e);
        }
    }
    body.vertices.remove(vx2);
    body.vertices[vx].point = x;
    body.vertices[vx].tolerance = body.vertices[vx].tolerance.max(near);
    // The section: split at Q; its piece on the cap side is doomed.
    let sec_edge = &body.edges[sec];
    let (tq, _) = sec_edge.curve.closest_point_in(q_pt, sec_edge.interval);
    let cap_vertex = if cap_right == p.forward {
        // The section runs from the chain's left contact to its right.
        sec_edge.end
    } else {
        sec_edge.start
    };
    let sec_name = sec_edge.name;
    let q_name = TopoName::derived(feature, "fold_q", &[fj.name, which]);
    let (vq, sec2) = body.split_edge(
        sec,
        tq,
        q_name,
        TopoName::derived(feature, "doomed", &[sec_name, q_name]),
    );
    let doomed_j = if body.edges[sec].start == cap_vertex || body.edges[sec].end == cap_vertex {
        // `sec` keeps [t0, tq] and touches the cap vertex: doomed; the
        // other piece keeps the section's name.
        body.edges[sec2].name = sec_name;
        body.edges[sec].name = TopoName::derived(feature, "doomed", &[sec_name, q_name]);
        sec
    } else {
        sec2
    };
    body.vertices[vq].point = q_pt;
    body.vertices[vq].tolerance = body.vertices[vq].tolerance.max(near);
    let crease_edge = body.add_edge(
        crease,
        iv,
        vx,
        vq,
        TopoName::derived(feature, "crease", &[fj.name, which]),
    );
    body.edges[crease_edge].tolerance = body.edges[crease_edge].tolerance.max(fit_tol * 4.0);
    // The blend faces: the doomed contact piece and section piece give
    // way to the crease; the cap face loses both contact pieces.
    replace_run(
        body,
        f_p,
        &[doomed_p, doomed_j],
        &[(crease_edge, None, Some(pc_p))],
        fit_tol,
    )
    .map_err(|e| Fail::Other(e.to_string()))?;
    replace_run(
        body,
        f_n,
        &[doomed_j, doomed_n],
        &[(crease_edge, None, Some(pc_n))],
        fit_tol,
    )
    .map_err(|e| Fail::Other(e.to_string()))?;
    let cap_face = if cap_right {
        p.sides.right
    } else {
        p.sides.left
    };
    replace_run(body, cap_face, &[doomed_p, doomed_n], &[], fit_tol)
        .map_err(|e| Fail::Other(e.to_string()))?;
    for d in [doomed_p, doomed_n, doomed_j] {
        if let Some(edge) = body.edges.get(d) {
            let cs: Vec<_> = edge.coedges.to_vec();
            for c in cs {
                detach(body, c);
            }
            body.remove_edge(d);
        }
    }
    Ok(())
}
