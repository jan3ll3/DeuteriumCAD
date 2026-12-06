//! Blobs: large imported data (meshes, STEP bodies) kept beside the
//! timeline instead of inside it.
//!
//! A blob is immutable and named by a hash of its encoded content
//! ([`BlobId`]), so features refer to it by a 16-byte name: undo snapshots
//! and regeneration signatures stay cheap however big the data is, the
//! same data is stored once, and a design file writes each blob as its own
//! binary entry (`docs/native-format.md` §5).

use cad_brep::Body;
use cad_mesh::Mesh;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::BTreeMap;
use std::fmt;
use std::hash::Hasher;
use std::sync::Arc;

/// Content hash of a blob (128-bit SipHash-1-3 of its encoded bytes; the
/// algorithm is fixed, so names are stable across builds and machines).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlobId(pub u128);

impl BlobId {
    /// The name of these encoded bytes.
    pub fn of(bytes: &[u8]) -> BlobId {
        use siphasher::sip128::{Hasher128, SipHasher13};
        let mut h = SipHasher13::new_with_keys(0x6361_6474_6f6f_6c00, 0x626c_6f62_2d69_6431);
        h.write(bytes);
        BlobId(h.finish128().as_u128())
    }

    /// 32 lowercase hex digits.
    pub fn hex(&self) -> String {
        format!("{:032x}", self.0)
    }

    /// Parses [`BlobId::hex`].
    pub fn from_hex(s: &str) -> Option<BlobId> {
        (s.len() == 32)
            .then(|| u128::from_str_radix(s, 16).ok())
            .flatten()
            .map(BlobId)
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex())
    }
}

impl Serialize for BlobId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for BlobId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        BlobId::from_hex(&s).ok_or_else(|| serde::de::Error::custom(format!("bad blob id '{s}'")))
    }
}

/// What a blob holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlobKind {
    /// A triangle mesh ([`Mesh::encode`]).
    Mesh,
    /// B-rep bodies (compact RON of `Vec<Body>`).
    Brep,
    /// An image file (PNG or JPEG bytes as read).
    Image,
}

impl BlobKind {
    /// File extension of the blob's entry in a design file.
    pub fn extension(&self) -> &'static str {
        match self {
            BlobKind::Mesh => "mesh",
            BlobKind::Brep => "brep",
            BlobKind::Image => "img",
        }
    }

    /// The kind with that extension.
    pub fn from_extension(ext: &str) -> Option<BlobKind> {
        match ext {
            "mesh" => Some(BlobKind::Mesh),
            "brep" => Some(BlobKind::Brep),
            "img" => Some(BlobKind::Image),
            _ => None,
        }
    }
}

/// Imported data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Blob {
    /// A triangle mesh.
    Mesh(Arc<Mesh>),
    /// B-rep bodies, in output order.
    Brep(Arc<Vec<Body>>),
    /// An image file's bytes (PNG or JPEG).
    Image(Arc<Vec<u8>>),
}

impl Blob {
    /// Its kind.
    pub fn kind(&self) -> BlobKind {
        match self {
            Blob::Mesh(_) => BlobKind::Mesh,
            Blob::Brep(_) => BlobKind::Brep,
            Blob::Image(_) => BlobKind::Image,
        }
    }

    /// The encoded bytes (what [`BlobId::of`] hashes and design files store).
    pub fn encode(&self) -> Vec<u8> {
        match self {
            Blob::Mesh(m) => m.encode(),
            Blob::Brep(b) => ron::to_string(b.as_ref())
                .expect("bodies serialise")
                .into_bytes(),
            Blob::Image(b) => b.as_ref().clone(),
        }
    }

    /// Reads encoded bytes of a kind.
    pub fn decode(kind: BlobKind, bytes: &[u8]) -> Result<Blob, String> {
        match kind {
            BlobKind::Mesh => Mesh::decode(bytes)
                .map(|m| Blob::Mesh(Arc::new(m)))
                .map_err(|e| e.to_string()),
            BlobKind::Brep => {
                let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
                ron::from_str::<Vec<Body>>(text)
                    .map(|b| Blob::Brep(Arc::new(b)))
                    .map_err(|e| e.to_string())
            }
            BlobKind::Image => {
                if image_size(bytes).is_none() {
                    return Err("not a PNG or JPEG image".into());
                }
                Ok(Blob::Image(Arc::new(bytes.to_vec())))
            }
        }
    }

    /// Size of the encoded form in bytes (encodes it).
    pub fn encoded_len(&self) -> usize {
        self.encode().len()
    }
}

/// The blobs of a document by name.
pub type Blobs = BTreeMap<BlobId, Blob>;

/// Adds a blob to a table and returns its name (an equal blob already
/// there is reused).
pub fn insert(blobs: &mut Blobs, blob: Blob) -> BlobId {
    let id = BlobId::of(&blob.encode());
    blobs.entry(id).or_insert(blob);
    id
}

/// The pixel size of a PNG or JPEG file, read from its header.
pub fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be16 = |i: usize| Some(u16::from_be_bytes([*bytes.get(i)?, *bytes.get(i + 1)?]) as u32);
    let be32 = |i: usize| Some(u32::from_be_bytes(bytes.get(i..i + 4)?.try_into().ok()?));
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR") {
        let (w, h) = (be32(16)?, be32(20)?);
        return (w > 0 && h > 0).then_some((w, h));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        // Walk the segments to a start-of-frame marker.
        let mut i = 2;
        while i + 4 <= bytes.len() {
            if bytes[i] != 0xFF {
                return None;
            }
            let marker = bytes[i + 1];
            if marker == 0xFF {
                i += 1;
                continue;
            }
            let len = be16(i + 2)? as usize;
            let sof = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
            if sof {
                let (h, w) = (be16(i + 5)?, be16(i + 7)?);
                return (w > 0 && h > 0).then_some((w, h));
            }
            i += 2 + len;
        }
    }
    None
}
