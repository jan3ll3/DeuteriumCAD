//! Export: bodies to STEP, or to a mesh file (STL, OBJ, 3MF) in the unit,
//! flavour and refinement a slicer or other software wants. The Export Mesh
//! dialog (UTILITIES > MAKE) is a form over `io.export`; its live triangle
//! count is the command's `dry_run`.

use super::*;
use cad_geom::TessTol;
use cad_io::{MeshFormat, MeshUnit};

/// How finely curved faces are cut into triangles: the refinement
/// presets of the 3D Print and Save As Mesh dialogs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refinement {
    /// Coarse: a quick look at the shape.
    Low,
    /// Fine enough for most prints.
    Medium,
    /// Smooth curves, many triangles.
    High,
    /// The chord deviation and normal angle are given.
    Custom,
}

impl Refinement {
    /// Every preset, in the order a chooser lists them.
    pub const ALL: [Refinement; 4] = [
        Refinement::Low,
        Refinement::Medium,
        Refinement::High,
        Refinement::Custom,
    ];

    /// The preset called `name` (`low`, `medium`, `high`, `custom`).
    pub fn parse(name: &str) -> Option<Refinement> {
        Refinement::ALL
            .into_iter()
            .find(|r| r.name().eq_ignore_ascii_case(name.trim()))
    }

    /// The name [`Refinement::parse`] reads back.
    pub fn name(self) -> &'static str {
        match self {
            Refinement::Low => "low",
            Refinement::Medium => "medium",
            Refinement::High => "high",
            Refinement::Custom => "custom",
        }
    }

    /// How a dialog calls it.
    pub fn label(self) -> &'static str {
        match self {
            Refinement::Low => "Low",
            Refinement::Medium => "Medium",
            Refinement::High => "High",
            Refinement::Custom => "Custom",
        }
    }

    /// The chord deviation (mm) and normal angle (degrees) of the preset;
    /// a custom refinement starts from the medium ones.
    pub fn tolerance(self) -> (f64, f64) {
        match self {
            Refinement::Low => (0.1, 25.0),
            Refinement::Medium | Refinement::Custom => (0.02, 15.0),
            Refinement::High => (0.005, 8.0),
        }
    }
}

/// What the export writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Step,
    Mesh(MeshFormat),
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Step => "step",
            Kind::Mesh(f) => f.name(),
        }
    }

    /// The extension of its files, which is also what tells one kind of
    /// file from another (binary and ASCII STL are both `stl`).
    fn extension(self) -> &'static str {
        match self {
            Kind::Step => "step",
            Kind::Mesh(f) => f.extension(),
        }
    }
}

const FORMATS: &str = "step, stl, stl_ascii, obj, 3mf";
const UNITS: &str = "mm, cm, m, in";

/// The format: the `format` given, else the path's extension (STL as ASCII
/// with `ascii`), else binary STL.
fn kind_of(args: &Value, path: Option<&Path>) -> ApiResult<Kind> {
    let ascii = bool_opt(args, "ascii", false)?;
    let by_extension = match path.and_then(cad_io::FileFormat::from_path) {
        Some(cad_io::FileFormat::Step) => Some(Kind::Step),
        Some(cad_io::FileFormat::Stl) => Some(Kind::Mesh(MeshFormat::StlBinary)),
        Some(cad_io::FileFormat::Obj) => Some(Kind::Mesh(MeshFormat::Obj)),
        Some(cad_io::FileFormat::ThreeMf) => Some(Kind::Mesh(MeshFormat::ThreeMf)),
        Some(cad_io::FileFormat::Native) => {
            return Err(ApiError::InvalidParam(
                "a .cadt file is a design: use document.save".into(),
            ));
        }
        None => None,
    };
    let kind = match str_opt(args, "format")? {
        Some(f) if f.trim().eq_ignore_ascii_case("step") => Kind::Step,
        Some(f) => {
            Kind::Mesh(MeshFormat::parse(f).ok_or_else(|| {
                ApiError::InvalidParam(format!("unknown format '{f}' ({FORMATS})"))
            })?)
        }
        None => match by_extension {
            Some(k) => k,
            None if path.is_some_and(|p| p.extension().is_some()) => {
                return Err(ApiError::InvalidParam(format!(
                    "unknown file type: {} (use .step, .stl, .obj or .3mf, or name the 'format': \
                     {FORMATS})",
                    path.map(|p| p.display().to_string()).unwrap_or_default()
                )));
            }
            None => Kind::Mesh(MeshFormat::StlBinary),
        },
    };
    let kind = match kind {
        Kind::Mesh(MeshFormat::StlBinary) if ascii => Kind::Mesh(MeshFormat::StlAscii),
        k => k,
    };
    if ascii && !matches!(kind, Kind::Mesh(MeshFormat::StlAscii)) {
        return Err(ApiError::InvalidParam(
            "'ascii' is for STL files (STEP and OBJ are text, 3MF is not)".into(),
        ));
    }
    // A format whose file the extension contradicts would write one kind
    // of file under another's name.
    if let (Some(ext), Some(path)) = (path.and_then(|p| p.extension()), path)
        && by_extension.is_some_and(|b| b.extension() != kind.extension())
    {
        return Err(ApiError::InvalidParam(format!(
            "the format {} does not fit the extension {} of {}",
            kind.name(),
            ext.to_string_lossy(),
            path.display()
        )));
    }
    Ok(kind)
}

/// The tessellation tolerance: the session's, a preset, and the chord
/// deviation (mm) and normal angle (degrees) given. Returns it with the
/// preset it stands for, when one was named or implied.
fn tolerance_of(s: &Session, args: &Value) -> ApiResult<(TessTol, Option<Refinement>)> {
    let preset = match str_opt(args, "refinement")? {
        Some(r) => Some(Refinement::parse(r).ok_or_else(|| {
            ApiError::InvalidParam(format!(
                "unknown refinement '{r}' (low, medium, high, custom)"
            ))
        })?),
        None => None,
    };
    let mut tess = s.tess;
    if let Some(r) = preset {
        let (chord, angle) = r.tolerance();
        tess = TessTol {
            chord,
            angle: angle.to_radians(),
            max_len: 0.0,
        };
    }
    let chord = f64_opt(args, "chord")?;
    let angle = f64_opt(args, "angle")?;
    if let Some(c) = chord {
        if c <= 0.0 {
            return Err(ApiError::InvalidParam(
                "'chord' (the surface deviation, mm) must be positive".into(),
            ));
        }
        tess.chord = c.max(1e-4);
    }
    if let Some(a) = angle {
        if !(0.5..=90.0).contains(&a) {
            return Err(ApiError::InvalidParam(
                "'angle' (the normal deviation, degrees) must be between 0.5 and 90".into(),
            ));
        }
        tess.angle = a.to_radians();
    }
    let implied = (chord.is_some() || angle.is_some()).then_some(Refinement::Custom);
    Ok((tess, preset.or(implied)))
}

pub(super) fn run(s: &mut Session, args: &Value) -> ApiResult<Value> {
    let dry_run = bool_opt(args, "dry_run", false)?;
    let path = str_opt(args, "path")?.map(PathBuf::from);
    if path.is_none() && !dry_run {
        return Err(ApiError::InvalidParam("missing 'path'".into()));
    }
    let kind = kind_of(args, path.as_deref())?;
    let unit = match str_opt(args, "units")? {
        Some(u) => MeshUnit::parse(u)
            .ok_or_else(|| ApiError::InvalidParam(format!("unknown units '{u}' ({UNITS})")))?,
        None => MeshUnit::Millimeter,
    };
    if kind == Kind::Step && unit != MeshUnit::Millimeter {
        return Err(ApiError::InvalidParam(
            "a STEP file is written in millimetres: units apply to STL, OBJ and 3MF".into(),
        ));
    }
    let (tess, refinement) = tolerance_of(s, args)?;
    let ids = bodies_opt(args, "bodies")?;
    let ids: Vec<BodyId> = if ids.is_empty() {
        s.document
            .bodies()
            .keys()
            .copied()
            .filter(|b| !s.document.is_body_hidden(*b))
            .collect()
    } else {
        ids
    };
    if ids.is_empty() {
        return Err(ApiError::State("no bodies to export".into()));
    }
    let mut list: Vec<(String, std::sync::Arc<Body>)> = Vec::new();
    for id in ids {
        let b = s.document.body(id).cloned().ok_or_else(|| {
            ApiError::State(format!("body {} does not exist", body_id_to_string(id)))
        })?;
        list.push((s.body_name(id), b));
    }
    let refs: Vec<(String, &Body)> = list.iter().map(|(n, b)| (n.clone(), &**b)).collect();
    let mut out = json!({
        "bodies": refs.len(),
        "format": kind.name(),
        "units": unit.short(),
    });
    if let Some(r) = refinement {
        out["refinement"] = json!(r.name());
    }
    // The file the export writes: the path, with the format's extension
    // when it has none.
    let path = path.map(|p| {
        if p.extension().is_none() {
            p.with_extension(kind.extension())
        } else {
            p
        }
    });
    match kind {
        Kind::Step => {
            if dry_run {
                out["dry_run"] = json!(true);
                return Ok(out);
            }
            let path = path.expect("a path unless dry_run");
            cad_io::export_bodies(&path, &refs, &tess)?;
            out["path"] = json!(path.display().to_string());
        }
        Kind::Mesh(format) => {
            let meshes = cad_io::tessellate_bodies(&refs, &tess);
            let triangles: usize = meshes.iter().map(|(_, m)| m.triangle_count()).sum();
            out["triangles"] = json!(triangles);
            out["chord"] = json!(tess.chord);
            out["angle"] = json!(tess.angle.to_degrees());
            if dry_run {
                out["dry_run"] = json!(true);
                return Ok(out);
            }
            let path = path.expect("a path unless dry_run");
            let name = path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("export")
                .to_string();
            let bytes = cad_io::encode_meshes(&meshes, &name, format, unit)
                .map_err(|e| ApiError::Failed(e.to_string()))?;
            std::fs::write(&path, &bytes).map_err(cad_io::IoError::from)?;
            out["path"] = json!(path.display().to_string());
            out["bytes"] = json!(bytes.len());
        }
    }
    Ok(out)
}
