//! File input and output: the native document format, STEP AP214
//! B-rep exchange, STL, OBJ and 3MF meshes.
//!
//! Everything here is pure Rust. STEP files are parsed with a small Part 21
//! reader into entity tables and translated into [`cad_brep::Body`]
//! topology; pcurves are recomputed by the kernel so the file's parameter
//! conventions do not matter. Export writes exact analytic surfaces where
//! the kernel has them and NURBS otherwise.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod drawing;
pub mod mesh;
pub mod native;
pub mod obj;
pub mod step;
pub mod stl;
pub mod threemf;
pub mod zip;

pub use mesh::{MeshFormat, MeshUnit, TriMesh};
pub use native::{NATIVE_EXTENSION, load_document, save_document};
pub use obj::{read_obj, read_obj_file, write_obj};
pub use step::{StepOptions, read_step, write_step};
pub use stl::{StlFormat, read_stl, write_stl};
pub use threemf::{read_3mf, write_3mf};

use cad_brep::Body;
use cad_geom::TessTol;
use cad_math::Tolerance;
use std::path::Path;

/// Errors from file operations.
#[derive(Debug, thiserror::Error)]
pub enum IoError {
    /// Operating system error.
    #[error("i/o: {0}")]
    Io(#[from] std::io::Error),
    /// The file could not be parsed.
    #[error("parse error: {0}")]
    Parse(String),
    /// Unsupported content or format.
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// Document error.
    #[error(transparent)]
    Doc(#[from] cad_doc::DocError),
    /// Topology error.
    #[error(transparent)]
    Brep(#[from] cad_brep::BrepError),
}

/// Result alias.
pub type IoResult<T> = Result<T, IoError>;

/// A body produced by an import.
#[derive(Clone, Debug)]
pub struct ImportedBody {
    /// Name from the file (product name, solid name or file stem).
    pub name: String,
    /// The body.
    pub body: Body,
}

/// A mesh produced by an import.
#[derive(Clone, Debug)]
pub struct ImportedMesh {
    /// Name.
    pub name: String,
    /// The mesh.
    pub mesh: TriMesh,
}

/// Result of importing a file.
#[derive(Clone, Debug, Default)]
pub struct ImportResult {
    /// Exact bodies (STEP).
    pub bodies: Vec<ImportedBody>,
    /// Meshes (STL).
    pub meshes: Vec<ImportedMesh>,
    /// Non-fatal problems.
    pub warnings: Vec<String>,
}

/// File formats by extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileFormat {
    /// Native document (`.cadt`).
    Native,
    /// STEP (`.step`, `.stp`).
    Step,
    /// STL (`.stl`).
    Stl,
    /// Wavefront OBJ (`.obj`).
    Obj,
    /// 3D Manufacturing Format (`.3mf`).
    ThreeMf,
}

impl FileFormat {
    /// Detects the format from a path's extension.
    pub fn from_path(path: &Path) -> Option<FileFormat> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "cadt" => Some(FileFormat::Native),
            "step" | "stp" => Some(FileFormat::Step),
            "stl" => Some(FileFormat::Stl),
            "obj" => Some(FileFormat::Obj),
            "3mf" => Some(FileFormat::ThreeMf),
            _ => None,
        }
    }

    /// Default extension.
    pub fn extension(&self) -> &'static str {
        match self {
            FileFormat::Native => "cadt",
            FileFormat::Step => "step",
            FileFormat::Stl => "stl",
            FileFormat::Obj => "obj",
            FileFormat::ThreeMf => "3mf",
        }
    }
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("import")
        .to_string()
}

/// Imports geometry from a STEP, STL, OBJ or 3MF file.
pub fn import_file(path: &Path, tol: Tolerance) -> IoResult<ImportResult> {
    match FileFormat::from_path(path) {
        Some(FileFormat::Step) => {
            let text = std::fs::read(path)?;
            let text = String::from_utf8_lossy(&text);
            let mut r = read_step(&text, tol)?;
            let stem = file_stem(path);
            for (i, b) in r.bodies.iter_mut().enumerate() {
                if b.name.is_empty() {
                    b.name = if i == 0 {
                        stem.clone()
                    } else {
                        format!("{stem} {}", i + 1)
                    };
                }
            }
            Ok(r)
        }
        Some(FileFormat::Stl) => {
            let bytes = std::fs::read(path)?;
            let mesh = read_stl(&bytes)?;
            Ok(ImportResult {
                meshes: vec![ImportedMesh {
                    name: file_stem(path),
                    mesh,
                }],
                ..Default::default()
            })
        }
        Some(FileFormat::Obj) => read_obj_file(path),
        Some(FileFormat::ThreeMf) => read_3mf(&std::fs::read(path)?, &file_stem(path)),
        Some(f) => Err(IoError::Unsupported(format!(
            "cannot import {f:?} files as geometry"
        ))),
        None => Err(IoError::Unsupported(format!(
            "unknown file type: {}",
            path.display()
        ))),
    }
}

/// The triangle meshes of bodies at a tessellation tolerance, one per body
/// in the order given (the bodies are tessellated in parallel; the result
/// does not depend on the thread count). Meshes are in millimetres.
pub fn tessellate_bodies(bodies: &[(String, &Body)], tess: &TessTol) -> Vec<(String, TriMesh)> {
    use rayon::prelude::*;
    bodies
        .par_iter()
        .map(|(name, body)| (name.clone(), TriMesh::from_body(body, tess)))
        .collect()
}

/// A mesh file's bytes: `meshes` (in millimetres) written as `format` in
/// `unit` (the coordinates are scaled for STL and OBJ, which carry no unit;
/// 3MF names it). STL joins the meshes in one solid called `name`, OBJ and
/// 3MF keep one object per mesh; 3MF also welds each mesh's vertices so a
/// slicer sees a closed solid. Fails when there is no triangle to write.
pub fn encode_meshes(
    meshes: &[(String, TriMesh)],
    name: &str,
    format: MeshFormat,
    unit: MeshUnit,
) -> IoResult<Vec<u8>> {
    let factor = 1.0 / unit.mm_per_unit();
    let scale = |m: TriMesh| if factor == 1.0 { m } else { m.scaled(factor) };
    if meshes.iter().all(|(_, m)| m.is_empty()) {
        return Err(IoError::Unsupported("there is no triangle to write".into()));
    }
    match format {
        MeshFormat::StlBinary | MeshFormat::StlAscii => {
            let mut all = TriMesh::default();
            for (n, m) in meshes {
                all.append(&scale(m.clone()), n);
            }
            let flavour = if format == MeshFormat::StlAscii {
                StlFormat::Ascii
            } else {
                StlFormat::Binary
            };
            let mut out = Vec::new();
            write_stl(&mut out, &all, name, flavour)?;
            Ok(out)
        }
        MeshFormat::Obj => {
            let scaled: Vec<(String, TriMesh)> = meshes
                .iter()
                .map(|(n, m)| (n.clone(), scale(m.clone())))
                .collect();
            let mut out = Vec::new();
            write_obj(&mut out, &scaled)?;
            Ok(out)
        }
        MeshFormat::ThreeMf => {
            let welded: Vec<(String, TriMesh)> = meshes
                .iter()
                .map(|(n, m)| (n.clone(), scale(m.welded(THREEMF_WELD))))
                .collect();
            write_3mf(&welded, unit)
        }
    }
}

/// Vertices closer than this (mm) are one in a 3MF.
const THREEMF_WELD: f64 = 1e-6;

/// Exports bodies to a STEP, STL, OBJ or 3MF file chosen by extension (the
/// meshes in millimetres; [`tessellate_bodies`] and [`encode_meshes`] give
/// the choice of flavour and unit).
pub fn export_bodies(path: &Path, bodies: &[(String, &Body)], tess: &TessTol) -> IoResult<()> {
    let mesh_format = match FileFormat::from_path(path) {
        Some(FileFormat::Step) => {
            let opts = StepOptions {
                product_name: file_stem(path),
                ..Default::default()
            };
            std::fs::write(path, write_step(bodies, &opts))?;
            return Ok(());
        }
        Some(FileFormat::Stl) => MeshFormat::StlBinary,
        Some(FileFormat::Obj) => MeshFormat::Obj,
        Some(FileFormat::ThreeMf) => MeshFormat::ThreeMf,
        Some(FileFormat::Native) => {
            return Err(IoError::Unsupported(
                "use save_document for native files".into(),
            ));
        }
        None => {
            return Err(IoError::Unsupported(format!(
                "unknown file type: {}",
                path.display()
            )));
        }
    };
    let meshes = tessellate_bodies(bodies, tess);
    let bytes = encode_meshes(&meshes, &file_stem(path), mesh_format, MeshUnit::Millimeter)?;
    std::fs::write(path, bytes)?;
    Ok(())
}

#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod tests;
