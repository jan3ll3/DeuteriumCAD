//! Organic mesh conversion: a smooth freeform body fitted to a mesh.
//!
//! The mesh is decimated to a coarse triangle mesh, whose triangles pair
//! into quads and split into an all-quad control cage. The cage is fitted
//! to every mesh vertex so that its subdivision surface follows the mesh
//! (`cad_subd::fit`). With 4 control points per patch side the result is
//! that surface (a bicubic face per cage quad, curvature continuous where
//! the layout is regular); with more, each cage quad becomes a denser
//! B-spline patch fitted over the same layout (`cad_subd::patches`), which
//! follows detail the cage cannot.

use crate::{ModelError, ModelResult};
use cad_brep::Body;
use cad_math::{Point3, Tolerance};
use cad_mesh::Mesh;

/// Settings.
#[derive(Clone, Copy, Debug)]
pub struct OrganicOptions {
    /// About how many patches (cage quads) to use.
    pub patches: usize,
    /// Control points per patch side: 4 is the subdivision surface itself,
    /// more refines each patch.
    pub controls: usize,
    /// Distance reported as within tolerance (mm); `None` takes 0.1 % of
    /// the mesh size.
    pub tolerance: Option<f64>,
    /// Auto Surface: the patch layout from a feature-aligned quad remesh
    /// (sharp feature lines become crease patch boundaries) instead of
    /// decimation.
    pub aligned: bool,
}

impl Default for OrganicOptions {
    fn default() -> Self {
        Self {
            patches: 400,
            controls: 4,
            tolerance: None,
            aligned: false,
        }
    }
}

/// What an organic conversion produced.
#[derive(Clone, Debug, Default)]
pub struct OrganicReport {
    /// Patches (faces).
    pub patches: usize,
    /// Control points per patch side.
    pub controls: usize,
    /// How far the mesh vertices are from the result.
    pub deviation: cad_subd::fit::Deviation,
    /// Each mesh vertex's distance from the result (the deviation map).
    pub distances: Vec<f64>,
    /// Milliseconds spent per stage (`layout`, `fit`, `patches`, `body`);
    /// zero where the platform has no clock.
    pub timings: Vec<(&'static str, f64)>,
}

/// Wall-clock laps (none on `wasm32`, which has no clock).
struct Laps {
    #[cfg(not(target_arch = "wasm32"))]
    last: std::time::Instant,
    laps: Vec<(&'static str, f64)>,
}

impl Laps {
    fn start() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            last: std::time::Instant::now(),
            laps: Vec::new(),
        }
    }

    /// Records the time since the previous lap as `stage`.
    fn lap(&mut self, stage: &'static str) {
        #[cfg(not(target_arch = "wasm32"))]
        let ms = {
            let now = std::time::Instant::now();
            let ms = (now - self.last).as_secs_f64() * 1e3;
            self.last = now;
            ms
        };
        #[cfg(target_arch = "wasm32")]
        let ms = 0.0;
        self.laps.push((stage, ms));
    }
}

/// A smooth body fitted to a closed mesh. See the module documentation.
pub fn organic_body(
    mesh: &Mesh,
    feature: u32,
    tol: Tolerance,
    opts: &OrganicOptions,
) -> ModelResult<(Body, OrganicReport)> {
    let mut laps = Laps::start();
    let mut m = mesh.clone();
    m.orient();
    let topo = m.topology();
    if !topo.is_closed_manifold() {
        return Err(ModelError::Unsupported(
            "organic conversion needs a closed mesh (fill its holes first)".into(),
        ));
    }
    let diag = {
        let bb = m.bbox();
        (bb.max - bb.min).length()
    };
    let tolerance = opts.tolerance.unwrap_or(diag * 1e-3);
    let cage = if opts.aligned {
        aligned_cage(&m, opts.patches)?
    } else {
        decimated_cage(&m, &topo, opts.patches)?
    };
    let points: Vec<Point3> = (0..m.vertex_count() as u32).map(|i| m.point(i)).collect();
    let normals = cad_mesh::curvature::vertex_normals(&m, &topo);
    laps.lap("layout");
    fit_and_build(cage, &points, &normals, feature, tol, opts, tolerance, laps)
}

/// A cage from a feature-aligned quad remesh: about `patches` quads, sharp
/// feature lines as creases.
fn aligned_cage(m: &Mesh, patches: usize) -> ModelResult<cad_subd::Cage> {
    // The split to all quads makes about four quads of each face.
    let mut opts = cad_mesh::QuadRemeshOptions::with_faces((patches / 4).max(24));
    opts.split_to_quads = true;
    let r = cad_mesh::quad_remesh(m, &opts)
        .map_err(|e| ModelError::Unsupported(format!("quad layout: {e}")))?;
    let poly = r.quads.unwrap_or(r.mesh);
    let quads = poly.quads().ok_or_else(|| {
        ModelError::Unsupported("the quad layout still has faces that are not quads".into())
    })?;
    Ok(cad_subd::Cage {
        positions: poly.positions.clone(),
        quads,
        creases: poly.creases.clone(),
        corners: vec![],
    })
}

/// A cage from decimation and triangle pairing.
fn decimated_cage(
    m: &Mesh,
    topo: &cad_mesh::MeshTopology,
    patches: usize,
) -> ModelResult<cad_subd::Cage> {
    // About two cage quads per coarse triangle.
    let target = (patches / 2).max(20);
    let coarse = if m.triangle_count() > target {
        cad_mesh::reduce::reduce(
            m,
            topo,
            // A smooth layout: no feature lines held back.
            &cad_mesh::ReduceOptions {
                target_triangles: target,
                feature_angle: None,
                ..Default::default()
            },
        )
        .mesh
    } else {
        m.clone()
    };
    let positions: Vec<Point3> = (0..coarse.vertex_count() as u32)
        .map(|i| coarse.point(i))
        .collect();
    cad_subd::quads::cage_from_triangles(&positions, &coarse.triangles)
        .map_err(|e| ModelError::Unsupported(e.to_string()))
}

/// Fits `cage` to the points and builds the body.
#[allow(clippy::too_many_arguments)]
fn fit_and_build(
    cage: cad_subd::Cage,
    points: &[Point3],
    normals: &[cad_math::Vec3],
    feature: u32,
    tol: Tolerance,
    opts: &OrganicOptions,
    tolerance: f64,
    mut laps: Laps,
) -> ModelResult<(Body, OrganicReport)> {
    let fit = cad_subd::fit::fit_cage(
        cage,
        points,
        Some(normals),
        &cad_subd::fit::FitOptions {
            tolerance,
            ..Default::default()
        },
    )
    .map_err(|e| ModelError::Unsupported(e.to_string()))?;
    laps.lap("fit");
    let controls = opts.controls.max(4);
    let (body, deviation, distances) = if controls > 4 {
        let p = cad_subd::patches::fit_patches(
            &fit.cage,
            points,
            Some(normals),
            &cad_subd::patches::PatchOptions {
                controls,
                tolerance,
                ..Default::default()
            },
        )
        .map_err(|e| ModelError::Unsupported(e.to_string()))?;
        laps.lap("patches");
        (
            cad_subd::brep::nets_to_body(&fit.cage, &p.nets, p.m, feature, tol),
            p.deviation,
            p.distances,
        )
    } else {
        (
            cad_subd::brep::to_body(&fit.cage, feature, tol),
            fit.deviation,
            fit.distances.clone(),
        )
    };
    let body = body.map_err(|e| ModelError::Unsupported(e.to_string()))?;
    laps.lap("body");
    Ok((
        body,
        OrganicReport {
            patches: fit.cage.quads.len(),
            controls,
            deviation,
            distances,
            timings: laps.laps,
        },
    ))
}
