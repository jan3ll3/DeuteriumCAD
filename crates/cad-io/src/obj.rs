//! Wavefront OBJ reading and writing.
//!
//! OBJ files carry no unit; the reader assumes millimetres, like the rest of
//! DeuteriumCAD.

use crate::mesh::{MeshGroup, TriMesh};
use crate::{ImportResult, ImportedMesh, IoError, IoResult};
use cad_math::Point3;
use std::io::Write;
use std::path::Path;

/// Reads an OBJ file from disk; faces outside any `o` object go to a mesh
/// named after the file stem.
pub fn read_obj_file(path: &Path) -> IoResult<ImportResult> {
    let bytes = std::fs::read(path)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("OBJ")
        .to_string();
    read_obj(&bytes, &stem)
}

/// Reads Wavefront OBJ text into one [`ImportedMesh`] per `o` object.
///
/// * `v` positions (a fourth `w` component and vertex colours are ignored).
/// * `f` faces in the `v`, `v/vt`, `v//vn` and `v/vt/vn` forms with positive
///   or negative (relative) indices. Polygons are fan-triangulated; concave
///   n-gons may need ear clipping later.
/// * `o name` starts a new mesh holding only the vertices its faces use;
///   `g name` inside an object becomes a [`MeshGroup`]. Faces before any `o`
///   go to the object called `default_name` (`"OBJ"` when empty).
/// * Texture coordinates, normals, materials and smoothing groups are
///   ignored silently; lines, points, curves and surfaces are ignored with
///   one warning per kind.
/// * Faces with unparsable or out-of-range indices are skipped and counted
///   in a single warning; it never panics. A file without a usable face is
///   an error.
///
/// Lengths are taken as millimetres.
pub fn read_obj(bytes: &[u8], default_name: &str) -> IoResult<ImportResult> {
    let default_name = if default_name.is_empty() {
        "OBJ"
    } else {
        default_name
    };
    let mut p = ObjParser {
        positions: Vec::new(),
        remap: Vec::new(),
        name: default_name.to_string(),
        tris: Vec::new(),
        groups: Vec::new(),
        open_group: None,
        meshes: Vec::new(),
        scratch: Vec::new(),
        bad_faces: 0,
        bad_vertices: 0,
        warned: Vec::new(),
        warnings: Vec::new(),
        default_name,
    };
    let mut joined: Vec<u8> = Vec::new();
    let mut pos = 0;
    while pos < bytes.len() {
        let mut line = next_line(bytes, &mut pos);
        if line.ends_with(b"\\") {
            // Line continuation: glue the physical lines together.
            joined.clear();
            while let Some(head) = line.strip_suffix(b"\\") {
                joined.extend_from_slice(head);
                joined.push(b' ');
                if pos >= bytes.len() {
                    line = &[];
                    break;
                }
                line = next_line(bytes, &mut pos);
            }
            joined.extend_from_slice(line);
            p.line(&joined);
        } else {
            p.line(line);
        }
    }
    p.finish_object();
    if p.bad_faces > 0 {
        p.warnings.push(format!(
            "{} OBJ faces skipped (unparsable or out-of-range vertex indices)",
            p.bad_faces
        ));
    }
    if p.bad_vertices > 0 {
        p.warnings.push(format!(
            "{} OBJ vertex lines could not be parsed",
            p.bad_vertices
        ));
    }
    if p.meshes.is_empty() {
        return Err(IoError::Parse("OBJ file contains no faces".into()));
    }
    Ok(ImportResult {
        meshes: p.meshes,
        warnings: p.warnings,
        ..Default::default()
    })
}

/// The physical line starting at `*pos` (without `\n` / `\r\n`); advances
/// `pos` past it.
fn next_line<'a>(bytes: &'a [u8], pos: &mut usize) -> &'a [u8] {
    let rest = &bytes[*pos..];
    let n = rest.iter().position(|&b| b == b'\n');
    *pos += n.map_or(rest.len(), |n| n + 1);
    let line = &rest[..n.unwrap_or(rest.len())];
    line.strip_suffix(b"\r").unwrap_or(line)
}

fn is_blank(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\r'
}

fn tokens(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    line.split(|&b| is_blank(b)).filter(|t| !t.is_empty())
}

fn parse_f64(tok: &[u8]) -> Option<f64> {
    let v: f64 = std::str::from_utf8(tok).ok()?.parse().ok()?;
    v.is_finite().then_some(v)
}

/// Parses the vertex part of a face token (`7`, `7/2`, `7//3`, `-1/-1/-1`)
/// into a zero-based position index, or `None` when it is invalid.
fn parse_vertex_ref(tok: &[u8], count: usize) -> Option<u32> {
    let end = tok.iter().position(|&b| b == b'/').unwrap_or(tok.len());
    let digits = &tok[..end];
    let (neg, digits) = match digits.first()? {
        b'-' => (true, &digits[1..]),
        b'+' => (false, &digits[1..]),
        _ => (false, digits),
    };
    if digits.is_empty() || digits.len() > 10 {
        return None;
    }
    let mut n: u64 = 0;
    for &d in digits {
        if !d.is_ascii_digit() {
            return None;
        }
        n = n * 10 + u64::from(d - b'0');
    }
    let count = count as u64;
    if n == 0 || n > count {
        return None;
    }
    u32::try_from(if neg { count - n } else { n - 1 }).ok()
}

struct ObjParser<'a> {
    /// Every `v` line so far (unparsable ones are NaN so numbering holds).
    positions: Vec<Point3>,
    /// Global vertex to local vertex of the current object (`u32::MAX` =
    /// unused); reset after each object.
    remap: Vec<u32>,
    name: String,
    /// Triangles of the current object, as global vertex indices.
    tris: Vec<u32>,
    groups: Vec<MeshGroup>,
    open_group: Option<(String, usize)>,
    meshes: Vec<ImportedMesh>,
    scratch: Vec<u32>,
    bad_faces: usize,
    bad_vertices: usize,
    warned: Vec<Vec<u8>>,
    warnings: Vec<String>,
    default_name: &'a str,
}

impl ObjParser<'_> {
    fn line(&mut self, line: &[u8]) {
        let line = match line.iter().position(|&b| b == b'#') {
            Some(i) => &line[..i],
            None => line,
        };
        let Some(start) = line.iter().position(|&b| !is_blank(b)) else {
            return;
        };
        let line = &line[start..];
        let kw_end = line.iter().position(|&b| is_blank(b)).unwrap_or(line.len());
        let (kw, rest) = line.split_at(kw_end);
        match kw {
            b"v" => self.vertex(rest),
            b"f" => self.face(rest),
            b"o" => {
                self.finish_object();
                let n = clean_name(rest);
                self.name = if n.is_empty() {
                    self.default_name.to_string()
                } else {
                    n
                };
            }
            b"g" => {
                self.close_group();
                let n = clean_name(rest);
                let n = if n.is_empty() { "group".to_string() } else { n };
                self.open_group = Some((n, self.tris.len() / 3));
            }
            b"vt" | b"vn" | b"mtllib" | b"usemtl" | b"usemap" | b"maplib" | b"s" | b"mg"
            | b"bevel" | b"c_interp" | b"d_interp" | b"lod" | b"shadow_obj" | b"trace_obj"
            | b"ctech" | b"stech" => {}
            b"l" => self.warn_once(kw, "OBJ lines are not imported"),
            b"p" => self.warn_once(kw, "OBJ points are not imported"),
            b"cstype" | b"deg" | b"bmat" | b"step" | b"curv" | b"curv2" | b"surf" | b"parm"
            | b"trim" | b"hole" | b"scrv" | b"sp" | b"end" | b"con" | b"vp" => {
                self.warn_once(b"curv", "OBJ curves and surfaces are not imported");
            }
            _ => {
                let text = format!(
                    "unknown OBJ statement '{}' ignored",
                    String::from_utf8_lossy(kw)
                );
                self.warn_once(kw, &text);
            }
        }
    }

    fn warn_once(&mut self, kind: &[u8], text: &str) {
        if !self.warned.iter().any(|k| k == kind) {
            self.warned.push(kind.to_vec());
            self.warnings.push(text.to_string());
        }
    }

    fn vertex(&mut self, rest: &[u8]) {
        let mut it = tokens(rest);
        let mut c = [0.0f64; 3];
        for slot in &mut c {
            match it.next().and_then(parse_f64) {
                Some(v) => *slot = v,
                None => {
                    self.bad_vertices += 1;
                    self.positions.push(Point3::NAN);
                    return;
                }
            }
        }
        self.positions.push(Point3::new(c[0], c[1], c[2]));
    }

    fn face(&mut self, rest: &[u8]) {
        let count = self.positions.len();
        self.scratch.clear();
        for tok in tokens(rest) {
            match parse_vertex_ref(tok, count) {
                Some(i) if self.positions[i as usize].is_finite() => self.scratch.push(i),
                _ => {
                    self.bad_faces += 1;
                    return;
                }
            }
        }
        if self.scratch.len() < 3 {
            self.bad_faces += 1;
            return;
        }
        let s = &self.scratch;
        for k in 1..s.len() - 1 {
            self.tris.extend_from_slice(&[s[0], s[k], s[k + 1]]);
        }
    }

    fn close_group(&mut self) {
        if let Some((name, start)) = self.open_group.take() {
            let count = self.tris.len() / 3 - start;
            if count > 0 {
                self.groups.push(MeshGroup { name, start, count });
            }
        }
    }

    /// Turns the pending triangles into a mesh holding only the used
    /// vertices (in order of first use).
    fn finish_object(&mut self) {
        self.close_group();
        if self.tris.is_empty() {
            self.groups.clear();
            return;
        }
        if self.remap.len() < self.positions.len() {
            self.remap.resize(self.positions.len(), u32::MAX);
        }
        let mut used: Vec<u32> = Vec::new();
        let mut indices = std::mem::take(&mut self.tris);
        for i in &mut indices {
            let slot = &mut self.remap[*i as usize];
            if *slot == u32::MAX {
                *slot = used.len() as u32;
                used.push(*i);
            }
            *i = *slot;
        }
        let positions: Vec<Point3> = used.iter().map(|&g| self.positions[g as usize]).collect();
        for &g in &used {
            self.remap[g as usize] = u32::MAX;
        }
        let name = std::mem::replace(&mut self.name, self.default_name.to_string());
        self.meshes.push(ImportedMesh {
            name,
            mesh: TriMesh {
                positions,
                normals: Vec::new(),
                indices,
                groups: std::mem::take(&mut self.groups),
            },
        });
    }
}

fn clean_name(rest: &[u8]) -> String {
    String::from_utf8_lossy(rest).trim().to_string()
}

/// Writes meshes as OBJ objects with normals.
pub fn write_obj(w: &mut impl Write, meshes: &[(String, TriMesh)]) -> std::io::Result<()> {
    writeln!(w, "# DeuteriumCAD OBJ export")?;
    let mut offset = 1usize;
    for (name, mesh) in meshes {
        let safe: String = name
            .chars()
            .map(|c| if c.is_whitespace() { '_' } else { c })
            .collect();
        writeln!(w, "o {safe}")?;
        for p in &mesh.positions {
            writeln!(w, "v {} {} {}", p.x, p.y, p.z)?;
        }
        let has_normals = mesh.normals.len() == mesh.positions.len();
        if has_normals {
            for n in &mesh.normals {
                writeln!(w, "vn {} {} {}", n.x, n.y, n.z)?;
            }
        }
        let mut group_iter = mesh.groups.iter().peekable();
        for t in 0..mesh.triangle_count() {
            while let Some(g) = group_iter.peek() {
                if g.start == t {
                    writeln!(w, "g {}", g.name)?;
                    group_iter.next();
                } else {
                    break;
                }
            }
            let i = &mesh.indices[3 * t..3 * t + 3];
            if has_normals {
                writeln!(
                    w,
                    "f {a}//{a} {b}//{b} {c}//{c}",
                    a = i[0] as usize + offset,
                    b = i[1] as usize + offset,
                    c = i[2] as usize + offset
                )?;
            } else {
                writeln!(
                    w,
                    "f {} {} {}",
                    i[0] as usize + offset,
                    i[1] as usize + offset,
                    i[2] as usize + offset
                )?;
            }
        }
        offset += mesh.positions.len();
    }
    Ok(())
}

#[cfg(test)]
mod tests;
