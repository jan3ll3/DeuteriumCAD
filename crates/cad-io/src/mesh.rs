//! Triangle meshes for export, import and display.

use cad_brep::{Body, BodyMesh, BrepResult};
use cad_geom::TessTol;
use cad_math::{Aabb3, Point3, SpatialHash3, Tolerance, Vec3};

/// A named range of triangles.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshGroup {
    /// Group name (body or face).
    pub name: String,
    /// First triangle index.
    pub start: usize,
    /// Number of triangles.
    pub count: usize,
}

/// The length unit of a mesh file. The mesh formats differ in what they say
/// about it: 3MF names its unit, STL and OBJ carry bare numbers (the writer
/// scales the coordinates and the reader assumes millimetres).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MeshUnit {
    /// Millimetres (the kernel's unit).
    #[default]
    Millimeter,
    /// Centimetres.
    Centimeter,
    /// Metres.
    Meter,
    /// Inches.
    Inch,
}

impl MeshUnit {
    /// Every unit, in the order a chooser lists them.
    pub const ALL: [MeshUnit; 4] = [
        MeshUnit::Millimeter,
        MeshUnit::Centimeter,
        MeshUnit::Meter,
        MeshUnit::Inch,
    ];

    /// The unit called `name` (`mm`, `cm`, `m`, `in`, or the long name,
    /// singular or plural, in any case).
    pub fn parse(name: &str) -> Option<MeshUnit> {
        Some(match name.trim().to_ascii_lowercase().as_str() {
            "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => {
                MeshUnit::Millimeter
            }
            "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => {
                MeshUnit::Centimeter
            }
            "m" | "meter" | "meters" | "metre" | "metres" => MeshUnit::Meter,
            "in" | "inch" | "inches" => MeshUnit::Inch,
            _ => return None,
        })
    }

    /// The short name (`mm`, `cm`, `m`, `in`).
    pub fn short(self) -> &'static str {
        match self {
            MeshUnit::Millimeter => "mm",
            MeshUnit::Centimeter => "cm",
            MeshUnit::Meter => "m",
            MeshUnit::Inch => "in",
        }
    }

    /// Millimetres in one unit.
    pub fn mm_per_unit(self) -> f64 {
        match self {
            MeshUnit::Millimeter => 1.0,
            MeshUnit::Centimeter => 10.0,
            MeshUnit::Meter => 1000.0,
            MeshUnit::Inch => 25.4,
        }
    }

    /// The name 3MF's `unit` attribute gives it.
    pub fn threemf_name(self) -> &'static str {
        match self {
            MeshUnit::Millimeter => "millimeter",
            MeshUnit::Centimeter => "centimeter",
            MeshUnit::Meter => "meter",
            MeshUnit::Inch => "inch",
        }
    }
}

/// The mesh file formats DeuteriumCAD writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MeshFormat {
    /// Binary STL.
    #[default]
    StlBinary,
    /// ASCII STL.
    StlAscii,
    /// Wavefront OBJ.
    Obj,
    /// 3D Manufacturing Format.
    ThreeMf,
}

impl MeshFormat {
    /// Every format, in the order a chooser lists them.
    pub const ALL: [MeshFormat; 4] = [
        MeshFormat::StlBinary,
        MeshFormat::StlAscii,
        MeshFormat::Obj,
        MeshFormat::ThreeMf,
    ];

    /// The format called `name` (`stl`, `stl_ascii`, `obj`, `3mf`; `-` and
    /// spaces stand for `_`, and `stl_binary` is `stl`).
    pub fn parse(name: &str) -> Option<MeshFormat> {
        let n = name.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        Some(match n.as_str() {
            "stl" | "stl_binary" | "binary_stl" => MeshFormat::StlBinary,
            "stl_ascii" | "ascii_stl" => MeshFormat::StlAscii,
            "obj" => MeshFormat::Obj,
            "3mf" => MeshFormat::ThreeMf,
            _ => return None,
        })
    }

    /// The name [`MeshFormat::parse`] reads back.
    pub fn name(self) -> &'static str {
        match self {
            MeshFormat::StlBinary => "stl",
            MeshFormat::StlAscii => "stl_ascii",
            MeshFormat::Obj => "obj",
            MeshFormat::ThreeMf => "3mf",
        }
    }

    /// The file extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            MeshFormat::StlBinary | MeshFormat::StlAscii => "stl",
            MeshFormat::Obj => "obj",
            MeshFormat::ThreeMf => "3mf",
        }
    }

    /// How a dialog calls it.
    pub fn label(self) -> &'static str {
        match self {
            MeshFormat::StlBinary => "STL (binary)",
            MeshFormat::StlAscii => "STL (ASCII)",
            MeshFormat::Obj => "OBJ",
            MeshFormat::ThreeMf => "3MF",
        }
    }
}

/// An indexed triangle mesh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TriMesh {
    /// Vertex positions.
    pub positions: Vec<Point3>,
    /// Per-vertex normals (empty when unknown).
    pub normals: Vec<Vec3>,
    /// Triangle vertex indices.
    pub indices: Vec<u32>,
    /// Named triangle ranges.
    pub groups: Vec<MeshGroup>,
}

impl TriMesh {
    /// Mesh from a tessellated body (vertices are kept per face so normals
    /// stay sharp across edges).
    pub fn from_body_mesh(m: &BodyMesh) -> TriMesh {
        let mut out = TriMesh::default();
        for (i, f) in m.faces.iter().enumerate() {
            let base = out.positions.len() as u32;
            out.positions.extend_from_slice(&f.positions);
            if f.normals.len() == f.positions.len() {
                out.normals.extend_from_slice(&f.normals);
            } else {
                out.normals
                    .extend(std::iter::repeat_n(Vec3::ZERO, f.positions.len()));
            }
            let start = out.indices.len() / 3;
            out.indices.extend(f.indices.iter().map(|&k| k + base));
            out.groups.push(MeshGroup {
                name: format!("face{i}"),
                start,
                count: f.indices.len() / 3,
            });
        }
        out
    }

    /// Tessellates a body into a mesh.
    pub fn from_body(body: &Body, tol: &TessTol) -> TriMesh {
        Self::from_body_mesh(&cad_brep::tessellate(body, tol))
    }

    /// Number of triangles.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Is the mesh empty?
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// Bounding box.
    pub fn bbox(&self) -> Aabb3 {
        Aabb3::from_points(self.positions.iter().copied())
    }

    /// Corner positions of a triangle.
    pub fn triangle(&self, t: usize) -> [Point3; 3] {
        let i = &self.indices[3 * t..3 * t + 3];
        [
            self.positions[i[0] as usize],
            self.positions[i[1] as usize],
            self.positions[i[2] as usize],
        ]
    }

    /// Geometric normal of a triangle (unit, zero for degenerate ones).
    pub fn face_normal(&self, t: usize) -> Vec3 {
        let [a, b, c] = self.triangle(t);
        (b - a).cross(c - a).normalize_or_zero()
    }

    /// A copy with every position multiplied by `factor` (normals are
    /// directions and stay as they are).
    pub fn scaled(&self, factor: f64) -> TriMesh {
        TriMesh {
            positions: self.positions.iter().map(|p| *p * factor).collect(),
            ..self.clone()
        }
    }

    /// Appends another mesh as a named group.
    pub fn append(&mut self, other: &TriMesh, name: &str) {
        let base = self.positions.len() as u32;
        let start = self.triangle_count();
        self.positions.extend_from_slice(&other.positions);
        if self.normals.len() == base as usize && other.normals.len() == other.positions.len() {
            self.normals.extend_from_slice(&other.normals);
        } else {
            self.normals.clear();
        }
        self.indices.extend(other.indices.iter().map(|&k| k + base));
        self.groups.push(MeshGroup {
            name: name.to_string(),
            start,
            count: other.triangle_count(),
        });
    }

    /// Merges coincident vertices (within `tol`), dropping degenerate
    /// triangles. Normals are recomputed as area-weighted averages.
    pub fn welded(&self, tol: f64) -> TriMesh {
        let cell = (tol * 4.0).max(1e-9);
        let mut hash: SpatialHash3<u32> = SpatialHash3::new(cell);
        let mut positions: Vec<Point3> = Vec::new();
        let mut remap = Vec::with_capacity(self.positions.len());
        for &p in &self.positions {
            let id = hash.find_or_insert(p, tol, || {
                positions.push(p);
                (positions.len() - 1) as u32
            });
            remap.push(id);
        }
        let mut indices = Vec::with_capacity(self.indices.len());
        let mut groups = Vec::new();
        let mut tri_map = Vec::with_capacity(self.triangle_count());
        for t in 0..self.triangle_count() {
            let a = remap[self.indices[3 * t] as usize];
            let b = remap[self.indices[3 * t + 1] as usize];
            let c = remap[self.indices[3 * t + 2] as usize];
            if a == b || b == c || a == c {
                tri_map.push(None);
                continue;
            }
            tri_map.push(Some(indices.len() / 3));
            indices.extend_from_slice(&[a, b, c]);
        }
        for g in &self.groups {
            let kept: Vec<usize> = (g.start..g.start + g.count)
                .filter_map(|t| tri_map.get(t).copied().flatten())
                .collect();
            if let (Some(&first), Some(&last)) = (kept.first(), kept.last()) {
                groups.push(MeshGroup {
                    name: g.name.clone(),
                    start: first,
                    count: last - first + 1,
                });
            }
        }
        let mut out = TriMesh {
            positions,
            normals: Vec::new(),
            indices,
            groups,
        };
        out.compute_normals();
        out
    }

    /// Recomputes per-vertex normals as area-weighted triangle normals.
    pub fn compute_normals(&mut self) {
        let mut normals = vec![Vec3::ZERO; self.positions.len()];
        for t in 0..self.triangle_count() {
            let [a, b, c] = self.triangle(t);
            let n = (b - a).cross(c - a);
            for k in 0..3 {
                normals[self.indices[3 * t + k] as usize] += n;
            }
        }
        for n in &mut normals {
            *n = n.normalize_or_zero();
        }
        self.normals = normals;
    }

    /// Signed volume enclosed by the mesh (positive for outward-facing
    /// triangles).
    pub fn volume(&self) -> f64 {
        (0..self.triangle_count())
            .map(|t| {
                let [a, b, c] = self.triangle(t);
                a.dot(b.cross(c)) / 6.0
            })
            .sum()
    }

    /// Converts the mesh into a polyhedral solid (one planar face per
    /// triangle). Vertices are welded first. Intended for small meshes;
    /// large ones become slow to operate on.
    pub fn to_body(&self, feature: u32, tol: Tolerance) -> BrepResult<Body> {
        let welded = self.welded(tol.linear);
        let faces: Vec<Vec<usize>> = (0..welded.triangle_count())
            .filter(|&t| welded.face_normal(t) != Vec3::ZERO)
            .map(|t| {
                vec![
                    welded.indices[3 * t] as usize,
                    welded.indices[3 * t + 1] as usize,
                    welded.indices[3 * t + 2] as usize,
                ]
            })
            .collect();
        cad_brep::primitives::from_polyhedron(&welded.positions, &faces, feature, tol)
    }
}
