//! STL (binary and ASCII) reading and writing.

use crate::mesh::TriMesh;
use crate::{IoError, IoResult};
use cad_math::{Point3, Vec3};
use std::io::Write;
use std::path::Path;

/// STL flavours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StlFormat {
    /// Binary (compact, the common choice).
    Binary,
    /// ASCII text.
    Ascii,
}

/// Writes a mesh as STL.
pub fn write_stl(
    w: &mut impl Write,
    mesh: &TriMesh,
    name: &str,
    format: StlFormat,
) -> std::io::Result<()> {
    match format {
        StlFormat::Binary => {
            let mut header = [0u8; 80];
            let text = format!("DeuteriumCAD binary STL: {name}");
            let bytes = text.as_bytes();
            let n = bytes.len().min(80);
            header[..n].copy_from_slice(&bytes[..n]);
            // Never let a binary file start with "solid".
            if header.starts_with(b"solid") {
                header[0] = b'C';
            }
            w.write_all(&header)?;
            w.write_all(&(mesh.triangle_count() as u32).to_le_bytes())?;
            let mut buf = Vec::with_capacity(50 * mesh.triangle_count());
            for t in 0..mesh.triangle_count() {
                let n = mesh.face_normal(t);
                let tri = mesh.triangle(t);
                for v in [n, tri[0], tri[1], tri[2]] {
                    buf.extend_from_slice(&(v.x as f32).to_le_bytes());
                    buf.extend_from_slice(&(v.y as f32).to_le_bytes());
                    buf.extend_from_slice(&(v.z as f32).to_le_bytes());
                }
                buf.extend_from_slice(&0u16.to_le_bytes());
            }
            w.write_all(&buf)
        }
        StlFormat::Ascii => {
            let safe: String = name.chars().filter(|c| !c.is_whitespace()).collect();
            writeln!(w, "solid {safe}")?;
            for t in 0..mesh.triangle_count() {
                let n = mesh.face_normal(t);
                writeln!(w, "  facet normal {:e} {:e} {:e}", n.x, n.y, n.z)?;
                writeln!(w, "    outer loop")?;
                for p in mesh.triangle(t) {
                    writeln!(w, "      vertex {:e} {:e} {:e}", p.x, p.y, p.z)?;
                }
                writeln!(w, "    endloop")?;
                writeln!(w, "  endfacet")?;
            }
            writeln!(w, "endsolid {safe}")
        }
    }
}

/// Writes a mesh to an STL file.
pub fn write_stl_file(path: &Path, mesh: &TriMesh, format: StlFormat) -> IoResult<()> {
    let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("mesh");
    let mut out = Vec::new();
    write_stl(&mut out, mesh, name, format)?;
    std::fs::write(path, out)?;
    Ok(())
}

/// Reads an STL file (binary or ASCII), welding coincident vertices.
pub fn read_stl(bytes: &[u8]) -> IoResult<TriMesh> {
    let raw = if looks_ascii(bytes) {
        read_ascii(bytes)?
    } else {
        read_binary(bytes)?
    };
    let diag = raw.bbox().diagonal();
    let weld = if diag.is_finite() && diag > 0.0 {
        (diag * 1e-9).max(1e-7)
    } else {
        1e-7
    };
    Ok(raw.welded(weld))
}

/// Reads an STL file from disk.
pub fn read_stl_file(path: &Path) -> IoResult<TriMesh> {
    read_stl(&std::fs::read(path)?)
}

fn looks_ascii(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"solid") {
        return false;
    }
    // A binary file can start with "solid" in its header; require a facet
    // keyword and a plausible size mismatch.
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    if !head.contains("facet") {
        return false;
    }
    if bytes.len() >= 84 {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if 84 + 50 * n == bytes.len() {
            return false;
        }
    }
    true
}

fn read_binary(bytes: &[u8]) -> IoResult<TriMesh> {
    if bytes.len() < 84 {
        return Err(IoError::Parse("STL file too short".into()));
    }
    let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    if bytes.len() < 84 + 50 * n {
        return Err(IoError::Parse(format!(
            "binary STL truncated: {n} triangles announced"
        )));
    }
    let f =
        |o: usize| f32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]) as f64;
    let mut mesh = TriMesh {
        positions: Vec::with_capacity(3 * n),
        indices: Vec::with_capacity(3 * n),
        ..Default::default()
    };
    for t in 0..n {
        let o = 84 + 50 * t + 12;
        for k in 0..3 {
            let b = o + 12 * k;
            mesh.positions.push(Point3::new(f(b), f(b + 4), f(b + 8)));
            mesh.indices.push((3 * t + k) as u32);
        }
    }
    Ok(mesh)
}

fn read_ascii(bytes: &[u8]) -> IoResult<TriMesh> {
    let text = String::from_utf8_lossy(bytes);
    let mut mesh = TriMesh::default();
    let mut current: Vec<Point3> = Vec::new();
    for (ln, line) in text.lines().enumerate() {
        let mut it = line.split_whitespace();
        match it.next() {
            Some("vertex") => {
                let mut c = [0.0; 3];
                for v in &mut c {
                    *v = it
                        .next()
                        .and_then(|s| s.parse::<f64>().ok())
                        .ok_or_else(|| IoError::Parse(format!("bad vertex on line {}", ln + 1)))?;
                }
                current.push(Point3::new(c[0], c[1], c[2]));
            }
            Some("endfacet") => {
                if current.len() >= 3 {
                    let base = mesh.positions.len() as u32;
                    mesh.positions.extend_from_slice(&current[..3]);
                    mesh.indices.extend_from_slice(&[base, base + 1, base + 2]);
                }
                current.clear();
            }
            _ => {}
        }
    }
    if mesh.indices.is_empty() {
        return Err(IoError::Parse("ASCII STL contains no facets".into()));
    }
    Ok(mesh)
}

#[allow(dead_code)]
fn _unused(_: Vec3) {}
