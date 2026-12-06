//! The binary form of a mesh in design files.
//!
//! ```text
//! "CMSH"            magic
//! u32               format version (1)
//! u32               flags (0; reserved)
//! u64 u64 u32       vertex, triangle and group counts
//! f32 x 3 x V       positions, little endian
//! varint x 3 x T    triangle indices as zigzag deltas from the previous
//!                   index (neighbouring triangles share vertices, so most
//!                   deltas fit in one or two bytes)
//! per group:        u32 name length, UTF-8 name, u32 start, u32 count
//! ```
//!
//! The container compresses the result (positions little, indices a lot).

use crate::{Mesh, MeshGroup};

const MAGIC: &[u8; 4] = b"CMSH";
const VERSION: u32 = 1;

/// Why bytes are not a mesh.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecodeError {
    /// Not a mesh blob.
    #[error("not a DeuteriumCAD mesh")]
    Magic,
    /// Written by a newer DeuteriumCAD.
    #[error("mesh format version {0} is newer than this DeuteriumCAD understands")]
    Version(u32),
    /// Ends early or has bad counts.
    #[error("mesh data is truncated or corrupt")]
    Truncated,
    /// Indices or groups do not fit the vertices.
    #[error("mesh data is inconsistent: {0}")]
    Invalid(String),
}

impl Mesh {
    /// The binary form (see the module documentation).
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(32 + self.positions.len() * 12 + self.triangles.len() * 5);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(self.positions.len() as u64).to_le_bytes());
        out.extend_from_slice(&(self.triangles.len() as u64).to_le_bytes());
        out.extend_from_slice(&(self.groups.len() as u32).to_le_bytes());
        for p in &self.positions {
            for x in p {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
        let mut prev = 0i64;
        for t in &self.triangles {
            for &i in t {
                let d = i as i64 - prev;
                prev = i as i64;
                put_varint(&mut out, ((d << 1) ^ (d >> 63)) as u64);
            }
        }
        for g in &self.groups {
            out.extend_from_slice(&(g.name.len() as u32).to_le_bytes());
            out.extend_from_slice(g.name.as_bytes());
            out.extend_from_slice(&g.start.to_le_bytes());
            out.extend_from_slice(&g.count.to_le_bytes());
        }
        out
    }

    /// Reads the binary form.
    pub fn decode(bytes: &[u8]) -> Result<Mesh, DecodeError> {
        let mut r = Reader { b: bytes, at: 0 };
        if r.take(4)? != MAGIC {
            return Err(DecodeError::Magic);
        }
        let version = r.u32()?;
        if version > VERSION {
            return Err(DecodeError::Version(version));
        }
        let _flags = r.u32()?;
        let nv = r.u64()? as usize;
        let nt = r.u64()? as usize;
        let ng = r.u32()? as usize;
        // Counts that cannot fit the data are corruption, not a reason to
        // allocate gigabytes.
        if nv.checked_mul(12).is_none_or(|n| n > bytes.len()) || nt > bytes.len() {
            return Err(DecodeError::Truncated);
        }
        let raw = r.take(nv * 12)?;
        let positions: Vec<[f32; 3]> = raw
            .as_chunks::<12>()
            .0
            .iter()
            .map(|c| [0, 4, 8].map(|o| f32::from_le_bytes([c[o], c[o + 1], c[o + 2], c[o + 3]])))
            .collect();
        let mut triangles = Vec::with_capacity(nt);
        let mut prev = 0i64;
        for _ in 0..nt {
            let mut t = [0u32; 3];
            for k in 0..3 {
                let z = r.varint()?;
                let d = ((z >> 1) as i64) ^ -((z & 1) as i64);
                prev += d;
                if prev < 0 || prev as usize >= nv {
                    return Err(DecodeError::Invalid(format!(
                        "a triangle refers to vertex {prev} of {nv}"
                    )));
                }
                t[k] = prev as u32;
            }
            triangles.push(t);
        }
        let mut groups = Vec::with_capacity(ng.min(1 << 16));
        for _ in 0..ng {
            let len = r.u32()? as usize;
            let name = String::from_utf8_lossy(r.take(len)?).into_owned();
            let start = r.u32()?;
            let count = r.u32()?;
            groups.push(MeshGroup { name, start, count });
        }
        let mesh = Mesh {
            positions,
            triangles,
            groups,
        };
        mesh.check().map_err(DecodeError::Invalid)?;
        Ok(mesh)
    }
}

fn put_varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecodeError> {
        let end = self.at.checked_add(n).ok_or(DecodeError::Truncated)?;
        let s = self.b.get(self.at..end).ok_or(DecodeError::Truncated)?;
        self.at = end;
        Ok(s)
    }

    fn u32(&mut self) -> Result<u32, DecodeError> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }

    fn u64(&mut self) -> Result<u64, DecodeError> {
        let s = self.take(8)?;
        let mut a = [0u8; 8];
        a.copy_from_slice(s);
        Ok(u64::from_le_bytes(a))
    }

    fn varint(&mut self) -> Result<u64, DecodeError> {
        let mut v = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *self.b.get(self.at).ok_or(DecodeError::Truncated)?;
            self.at += 1;
            v |= ((byte & 0x7f) as u64) << shift;
            if byte & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(DecodeError::Truncated)
    }
}
