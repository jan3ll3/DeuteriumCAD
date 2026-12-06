//! Generative design (the Generative Design workspace, one outcome):
//! material is grown between the regions to preserve (connectors, bosses,
//! pads) to carry the loads to the supports with the least compliance for
//! the material allowed, kept out of obstacles, inside a design space (a
//! body, or a box around the preserves). The result is checked with a
//! static solve and returned as a smoothed closed mesh.

use crate::grid::{Grid, Tri, bounds};
use crate::progress::{Progress, Stage};
use crate::studies::{Elastic, Load, solve_static};
use crate::topo::{TopoParams, iso_mesh, optimize_watched};
use crate::{SimError, SimResult};
use cad_math::{Point3, Vec3};

/// A load on the faces of a preserve: the force spread over the nodes
/// near its triangles.
#[derive(Clone, Debug, PartialEq)]
pub struct FaceLoad {
    /// Triangles of the loaded faces.
    pub tris: Vec<Tri>,
    /// Total force, N.
    pub force: Vec3,
}

/// What to design.
#[derive(Clone, Debug, PartialEq)]
pub struct GenerativeSetup {
    /// Closed meshes of the regions to keep.
    pub preserves: Vec<Vec<Tri>>,
    /// Closed meshes of the regions to keep material out of.
    pub obstacles: Vec<Vec<Tri>>,
    /// The closed mesh of a body to design inside; `None` designs in the
    /// box around the preserves and their faces grown by `margin`.
    pub space: Option<Vec<Tri>>,
    /// Box padding around the preserves, mm.
    pub margin: f64,
    /// Triangles of the fixed faces.
    pub fixed: Vec<Tri>,
    /// Loads.
    pub loads: Vec<FaceLoad>,
    /// Material.
    pub material: Elastic,
    /// Share of the free design space to fill (0.05 to 1).
    pub volume_fraction: f64,
    /// Elements along the longest side of the design space.
    pub resolution: usize,
    /// Optimisation iterations.
    pub iterations: usize,
}

/// The designed shape.
#[derive(Clone, Debug)]
pub struct Outcome {
    /// The design grid (`solid`: the design space without obstacles).
    pub grid: Grid,
    /// Density per element (0 outside the result).
    pub density: Vec<f64>,
    /// Von Mises stress per element of the result, MPa.
    pub stress: Vec<f64>,
    /// Surface vertices of the result.
    pub vertices: Vec<Point3>,
    /// Surface triangles (three indices each).
    pub triangles: Vec<u32>,
    /// Volume of the result, mm³.
    pub volume: f64,
    /// Mass, g.
    pub mass: f64,
    /// Largest von Mises stress, MPa.
    pub max_von_mises: f64,
    /// Largest displacement, mm.
    pub max_displacement: f64,
    /// Yield strength over the largest stress.
    pub safety_factor: f64,
    /// Compliance per iteration, N·mm.
    pub compliance: Vec<f64>,
}

/// The sum of area times outward normal over triangles (wound
/// counter-clockwise seen from outside): its direction is the faces' mean
/// normal, zero for a closed or a fully round set.
pub fn area_normal(tris: &[Tri]) -> Vec3 {
    tris.iter()
        .map(|t| (t[1] - t[0]).cross(t[2] - t[0]) * 0.5)
        .sum()
}

/// Grows the design.
pub fn generate(s: &GenerativeSetup) -> SimResult<Outcome> {
    generate_with(s, &Progress::default())
}

/// [`generate`] reporting its stages and iterations to `progress`, and
/// stopping with [`SimError::Cancelled`] when it is cancelled. The outcome
/// does not depend on either.
pub fn generate_with(s: &GenerativeSetup, progress: &Progress) -> SimResult<Outcome> {
    progress.set_stage(Stage::Setup);
    let r = grow(s, progress);
    progress.set_stage(Stage::Done);
    r
}

fn grow(s: &GenerativeSetup, progress: &Progress) -> SimResult<Outcome> {
    if s.preserves.iter().all(|p| p.is_empty()) {
        return Err(SimError::Setup(
            "add preserve geometry: the regions the design must connect".into(),
        ));
    }
    if s.fixed.is_empty() {
        return Err(SimError::Setup(
            "add a fixed constraint on a preserve".into(),
        ));
    }
    if s.loads.iter().all(|l| l.tris.is_empty()) {
        return Err(SimError::Setup("add a load on a preserve".into()));
    }
    // The design space's box.
    let (lo, hi) = match &s.space {
        Some(space) => {
            let mut all: Vec<Tri> = space.clone();
            all.extend(s.preserves.iter().flatten().copied());
            bounds(&all)
        }
        None => {
            let all: Vec<Tri> = s.preserves.iter().flatten().copied().collect();
            let (lo, hi) = bounds(&all);
            let pad = Vec3::splat(s.margin.max(0.0));
            (lo - pad, hi + pad)
        }
    };
    let mut grid = Grid::over(lo, hi, s.resolution)?;
    let h = grid.h();
    // Elements of each region: centre inside, or touching its surface.
    let region = |tris: &[Tri], grid: &Grid| -> Vec<bool> {
        let inside = grid.inside(tris);
        let near = grid.near(tris, 0.5 * h);
        inside.iter().zip(&near).map(|(a, b)| *a || *b).collect()
    };
    let mut pinned = vec![false; grid.element_count()];
    for p in &s.preserves {
        for (m, r) in pinned.iter_mut().zip(region(p, &grid)) {
            *m |= r;
        }
    }
    let mut blocked = vec![false; grid.element_count()];
    for o in &s.obstacles {
        for (m, r) in blocked.iter_mut().zip(region(o, &grid)) {
            *m |= r;
        }
    }
    let space = match &s.space {
        Some(t) => grid.inside(t),
        None => vec![true; grid.element_count()],
    };
    grid.solid = (0..grid.element_count())
        .map(|e| pinned[e] || (space[e] && !blocked[e]))
        .collect();
    // Supports and loads on the nodes near their faces (buried ones too:
    // a bolt hole the design fills still carries its bolt).
    let fixed = grid.active_nodes_near(&s.fixed, 0.75 * h);
    if fixed.is_empty() {
        return Err(SimError::Setup(
            "the fixed faces touch no element; raise the resolution".into(),
        ));
    }
    let mut loads = Vec::with_capacity(s.loads.len());
    for l in &s.loads {
        let nodes = grid.active_nodes_near(&l.tris, 0.75 * h);
        if nodes.is_empty() {
            return Err(SimError::Setup(
                "a loaded face touches no element; raise the resolution".into(),
            ));
        }
        loads.push(Load {
            nodes,
            force: l.force,
        });
    }
    let params = TopoParams {
        volume_fraction: s.volume_fraction,
        iterations: s.iterations,
        ..Default::default()
    };
    progress.check()?;
    let r = optimize_watched(
        &grid,
        &s.material,
        &fixed,
        &loads,
        &params,
        &pinned,
        progress,
    )?;
    progress.check()?;
    progress.set_stage(Stage::Checking);
    // The result: elements over half dense, without islands that do not
    // reach a support.
    let mut keep = connected(&grid, &r.density, &fixed, 0.5);
    let reaches = |keep: &[bool]| {
        let g = Grid {
            solid: keep.to_vec(),
            ..grid.clone()
        };
        loads
            .iter()
            .all(|l| l.nodes.iter().any(|&n| g.node_active(n)))
    };
    let density: Vec<f64> = if reaches(&keep) {
        r.density
            .iter()
            .zip(&keep)
            .map(|(d, k)| if *k { *d } else { 0.0 })
            .collect()
    } else {
        // A thin design still grey where it carries the loads (a small
        // volume fraction on coarse elements): the densest elements, as
        // many as the volume fraction asks for, make the result.
        let cut = volume_cut(&grid, &r.density, &pinned, s.volume_fraction);
        keep = connected(&grid, &r.density, &fixed, cut);
        keep.iter().map(|k| if *k { 1.0 } else { 0.0 }).collect()
    };
    let result = Grid {
        solid: keep.clone(),
        ..grid.clone()
    };
    let active = |nodes: &[usize]| -> Vec<usize> {
        nodes
            .iter()
            .copied()
            .filter(|&n| result.node_active(n))
            .collect()
    };
    let fixed2 = active(&fixed);
    let mut loads2 = Vec::with_capacity(loads.len());
    for l in &loads {
        let nodes = active(&l.nodes);
        if nodes.is_empty() {
            return Err(SimError::Solver(
                "the design does not reach a load; raise the volume fraction".into(),
            ));
        }
        loads2.push(Load {
            nodes,
            force: l.force,
        });
    }
    let check = solve_static(&result, &s.material, &fixed2, &loads2, None)?;
    progress.check()?;
    progress.set_stage(Stage::Surfacing);
    // The surface, smoothed.
    let (verts, tris) = outcome_surface(&grid, &density);
    if tris.is_empty() {
        return Err(SimError::Solver("the design is empty".into()));
    }
    let mesh = cad_mesh::Mesh::from_f64(&verts, &tris);
    let topo = cad_mesh::MeshTopology::new(&mesh);
    let smooth = cad_mesh::smooth_taubin(
        &mesh,
        &topo,
        &cad_mesh::SmoothOptions {
            iterations: 8,
            feature_angle: None,
            pin_boundary: false,
            ..Default::default()
        },
    );
    let vertices: Vec<Point3> = smooth
        .positions
        .iter()
        .map(|p| Point3::new(p[0] as f64, p[1] as f64, p[2] as f64))
        .collect();
    let triangles: Vec<u32> = smooth.triangles.iter().flatten().copied().collect();
    let volume = triangles
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            let (a, b, c) = (
                vertices[t[0] as usize],
                vertices[t[1] as usize],
                vertices[t[2] as usize],
            );
            a.dot(b.cross(c)) / 6.0
        })
        .sum::<f64>()
        .abs();
    Ok(Outcome {
        grid,
        density,
        stress: check.von_mises,
        vertices,
        triangles,
        volume,
        mass: volume * s.material.density / 1000.0,
        max_von_mises: check.max_von_mises,
        max_displacement: check.max_displacement,
        safety_factor: check.safety_factor,
        compliance: r.compliance,
    })
}

/// The surface around the kept elements (density over a half), on a grid
/// twice as fine: a value at each element centre (its density), face
/// centre, edge midpoint and corner (the mean of the elements meeting
/// there, missing ones counting 0). Elements that share a face share a
/// face-centre value over a half, so the surface is as connected as the
/// elements are, struts one element thick included.
fn outcome_surface(grid: &Grid, density: &[f64]) -> (Vec<Point3>, Vec<u32>) {
    let [nx, ny, nz] = grid.dims;
    let fine = Grid {
        origin: grid.origin,
        step: grid.step * 0.5,
        dims: [2 * nx, 2 * ny, 2 * nz],
        solid: vec![true; 8 * nx * ny * nz],
    };
    // The elements a fine index touches along one axis, and how many
    // slots it averages over (elements outside the grid count 0): an odd
    // index is inside one element, an even one between two.
    let touch = |f: usize, n: usize| -> ([Option<usize>; 2], f64) {
        if f % 2 == 1 {
            ([Some((f - 1) / 2), None], 1.0)
        } else {
            let hi = f / 2;
            let below = hi.checked_sub(1);
            let above = (hi < n).then_some(hi);
            ([below, above], 2.0)
        }
    };
    let value = |n: usize| -> f64 {
        let [fi, fj, fk] = fine.node_ijk(n);
        let (is, ci) = touch(fi, nx);
        let (js, cj) = touch(fj, ny);
        let (ks, ck) = touch(fk, nz);
        let mut sum = 0.0;
        for k in ks.iter().flatten() {
            for j in js.iter().flatten() {
                for i in is.iter().flatten() {
                    let e = grid.element(*i, *j, *k);
                    if grid.solid[e] && density[e] > 0.5 {
                        sum += density[e];
                    }
                }
            }
        }
        sum / (ci * cj * ck)
    };
    let field: Vec<f64> = (0..fine.node_count()).map(value).collect();
    iso_mesh(&fine, &field, 0.5)
}

/// The density over which the densest design elements (not `pinned`) fill
/// `volume_fraction` of the design elements; at most a half.
fn volume_cut(grid: &Grid, density: &[f64], pinned: &[bool], volume_fraction: f64) -> f64 {
    let mut d: Vec<f64> = (0..grid.element_count())
        .filter(|&e| grid.solid[e] && !pinned[e])
        .map(|e| density[e])
        .collect();
    if d.is_empty() {
        return 0.5;
    }
    d.sort_by(|a, b| b.total_cmp(a));
    let k = ((volume_fraction * d.len() as f64).round() as usize).clamp(1, d.len());
    (d[k - 1] - 1e-12).min(0.5)
}

/// The elements denser than `cut` that connect (through shared faces) to
/// an element holding a fixed node.
fn connected(grid: &Grid, density: &[f64], fixed: &[usize], cut: f64) -> Vec<bool> {
    let ne = grid.element_count();
    let dense = |e: usize| grid.solid[e] && density[e] > cut;
    let mut keep = vec![false; ne];
    let mut stack: Vec<usize> = Vec::new();
    for &n in fixed {
        for (e, _) in grid.node_elements(n) {
            if dense(e) && !keep[e] {
                keep[e] = true;
                stack.push(e);
            }
        }
    }
    let [nx, ny, nz] = grid.dims;
    while let Some(e) = stack.pop() {
        let [i, j, k] = grid.element_ijk(e);
        let mut visit = |a: usize, b: usize, c: usize| {
            let f = grid.element(a, b, c);
            if dense(f) && !keep[f] {
                keep[f] = true;
                stack.push(f);
            }
        };
        if i > 0 {
            visit(i - 1, j, k);
        }
        if i + 1 < nx {
            visit(i + 1, j, k);
        }
        if j > 0 {
            visit(i, j - 1, k);
        }
        if j + 1 < ny {
            visit(i, j + 1, k);
        }
        if k > 0 {
            visit(i, j, k - 1);
        }
        if k + 1 < nz {
            visit(i, j, k + 1);
        }
    }
    keep
}
