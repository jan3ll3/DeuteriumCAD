//! Native design files (`.cadt`, `docs/native-format.md`).
//!
//! **Version 2** (written by default) is a ZIP container:
//!
//! | Entry | Compression | Content |
//! |-------|-------------|---------|
//! | `deuteriumcad.ron` | stored | [`Manifest`]; first, so the format shows in the first bytes |
//! | `document.ron` | deflate | the [`DocumentDef`] as compact RON, without its blobs |
//! | `thumbnail.png` | stored | optional view at save time |
//! | `blobs/<id>.<kind>` | deflate | each referenced blob, [`Blob::encode`]d |
//!
//! Readers ignore entries and manifest fields they do not know.
//!
//! **Version 1** is the whole document as pretty RON text with blobs inline.
//! It is still read (any file not starting with `PK`) and still written by
//! [`document_to_string`] / [`save_document_text`] for diffing and
//! debugging.

use crate::zip::{Compression, Method, PreparedEntry, ZipArchive, ZipEntry, ZipWriter};
use crate::{IoError, IoResult};
use cad_doc::{Blob, BlobId, BlobKind, Document, DocumentDef, FeatureKind};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// File extension of native documents.
pub const NATIVE_EXTENSION: &str = "cadt";

/// Current format version (the ZIP container).
pub const FORMAT_VERSION: u32 = 2;

/// Version of the plain RON text form.
pub const TEXT_FORMAT_VERSION: u32 = 1;

/// Name of the manifest entry.
pub const MANIFEST_ENTRY: &str = "deuteriumcad.ron";
/// The manifest entry of files written before the rename to DeuteriumCAD.
pub const LEGACY_MANIFEST_ENTRY: &str = "cadtool.ron";
/// The `format` tag of every native file.
pub const FORMAT: &str = "deuteriumcad";
/// The `format` tag of files written before the rename to DeuteriumCAD.
pub const LEGACY_FORMAT: &str = "cadtool";

fn known_format(format: &str) -> bool {
    format == FORMAT || format == LEGACY_FORMAT
}
/// Name of the document entry.
pub const DOCUMENT_ENTRY: &str = "document.ron";
/// Name of the thumbnail entry.
pub const THUMBNAIL_ENTRY: &str = "thumbnail.png";
/// Folder of the blob entries.
pub const BLOB_FOLDER: &str = "blobs/";

/// Deflate level of `document.ron` (RON text compresses about 6x; level 6
/// is within a percent of 9 at half the time).
const DOCUMENT_LEVEL: u8 = 6;
/// Deflate level of mesh blobs (`f32` positions barely compress, the
/// delta-coded indices a lot; level 1 gets nearly all of it, fast).
const MESH_LEVEL: u8 = 1;
/// Deflate level of B-rep blobs (RON text).
const BREP_LEVEL: u8 = 6;

/// On-disk envelope of the version 1 text form.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NativeFile {
    /// Always `"deuteriumcad"`.
    pub format: String,
    /// Format version.
    pub version: u32,
    /// The document definition.
    pub document: DocumentDef,
}

/// The manifest of a version 2 file (`deuteriumcad.ron`): enough to list,
/// size and pack a design without parsing its document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Manifest {
    /// Always `"deuteriumcad"`.
    pub format: String,
    /// Format version ([`FORMAT_VERSION`] when written by this build).
    pub version: u32,
    /// Version of the DeuteriumCAD that wrote it.
    pub app: String,
    /// Design UUID, stable for the design's life (not assigned yet).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub design: Option<String>,
    /// Length unit of the document (always `"mm"`).
    pub units: String,
    /// When the design was created (Unix seconds; not tracked yet).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
    /// When this file was saved (Unix seconds; absent in browser builds).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved: Option<u64>,
    /// The blobs stored in the file.
    pub blobs: Vec<BlobEntry>,
    /// External components this design uses (§6; none yet).
    pub references: Vec<Reference>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            format: "deuteriumcad".into(),
            version: FORMAT_VERSION,
            app: env!("CARGO_PKG_VERSION").into(),
            design: None,
            units: "mm".into(),
            created: None,
            saved: None,
            blobs: Vec::new(),
            references: Vec::new(),
        }
    }
}

/// A blob listed in a manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobEntry {
    /// Its name (content hash).
    pub id: BlobId,
    /// What it holds.
    pub kind: BlobKind,
    /// Encoded size in bytes (before compression).
    pub size: u64,
    /// What it came from (mesh body name or import source), for display.
    #[serde(default)]
    pub name: String,
}

/// A reference to an external component (`docs/native-format.md` §6).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    /// Design UUID of the referenced design.
    pub design: String,
    /// The version it is pinned to (`None`: follows the latest).
    #[serde(default)]
    pub version: Option<u32>,
    /// Its last known name.
    #[serde(default)]
    pub name: String,
    /// Where it was last seen (only for messages and repairs).
    #[serde(default)]
    pub hint: String,
}

/// Options of [`document_to_bytes_with`].
#[derive(Clone, Debug, Default)]
pub struct SaveOptions<'a> {
    /// PNG bytes of a view of the design, stored as `thumbnail.png`.
    pub thumbnail: Option<&'a [u8]>,
    /// Design UUID for the manifest.
    pub design: Option<String>,
    /// The previous version of the file: blobs found in it are copied
    /// without encoding or compressing them again.
    pub previous: Option<&'a [u8]>,
}

fn parse_err(e: impl std::fmt::Display) -> IoError {
    IoError::Parse(e.to_string())
}

// ---------------------------------------------------------------------
// Version 1: RON text
// ---------------------------------------------------------------------

/// Serializes a document as version 1 RON text (blobs inline).
pub fn document_to_string(doc: &Document) -> IoResult<String> {
    let file = NativeFile {
        format: "deuteriumcad".into(),
        version: TEXT_FORMAT_VERSION,
        document: doc.def().clone(),
    };
    ron::ser::to_string_pretty(&file, ron::ser::PrettyConfig::new().depth_limit(12))
        .map_err(parse_err)
}

/// Parses version 1 RON text.
pub fn document_from_str(text: &str) -> IoResult<Document> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let file: NativeFile = ron::from_str(text).map_err(parse_err)?;
    if !known_format(&file.format) {
        return Err(IoError::Parse(format!(
            "not a DeuteriumCAD document (format '{}')",
            file.format
        )));
    }
    if file.version > TEXT_FORMAT_VERSION {
        return Err(newer(file.version));
    }
    Ok(Document::from_def(file.document))
}

fn newer(version: u32) -> IoError {
    IoError::Unsupported(format!(
        "this design was made by a newer DeuteriumCAD (file format version {version}; \
         this build reads up to {FORMAT_VERSION}); update DeuteriumCAD to open it"
    ))
}

// ---------------------------------------------------------------------
// Version 2: ZIP container
// ---------------------------------------------------------------------

/// Is this a version 2 container (rather than version 1 text)?
pub fn is_container(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK")
}

fn blob_entry_name(id: BlobId, kind: BlobKind) -> String {
    format!("{BLOB_FOLDER}{}.{}", id.hex(), kind.extension())
}

/// What each blob is called in the document (mesh body name or import
/// source).
fn blob_names(def: &DocumentDef) -> BTreeMap<BlobId, String> {
    let mut names = BTreeMap::new();
    for f in &def.features {
        if let FeatureKind::Import(im) = &f.kind {
            if let Some(b) = im.brep {
                names.entry(b).or_insert_with(|| im.source.clone());
            }
            for m in &im.meshes {
                names.entry(m.blob).or_insert_with(|| m.name.clone());
            }
        }
        if let FeatureKind::Image(im) = &f.kind {
            names.entry(im.image).or_insert_with(|| im.source.clone());
        }
    }
    names
}

fn now_secs() -> Option<u64> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}

/// A blob ready to be written.
enum BlobOut<'z> {
    /// Copied from the previous file.
    Copy(&'z ZipEntry),
    /// Encoded and compressed now.
    New(PreparedEntry),
}

/// Serializes a document as a version 2 design file.
pub fn document_to_bytes(doc: &Document) -> IoResult<Vec<u8>> {
    document_to_bytes_with(doc, &SaveOptions::default())
}

/// Serializes a document as a version 2 design file, with options.
pub fn document_to_bytes_with(doc: &Document, opts: &SaveOptions<'_>) -> IoResult<Vec<u8>> {
    // Cloning is cheap: blobs are shared.
    let mut def = doc.def().clone();
    def.drop_unused_blobs();
    let blobs = std::mem::take(&mut def.blobs);
    if let Some(id) = def
        .referenced_blobs()
        .into_iter()
        .find(|id| !blobs.contains_key(id))
    {
        return Err(IoError::Unsupported(format!(
            "the document refers to blob {id}, which it does not hold"
        )));
    }
    let names = blob_names(&def);
    let previous = opts.previous.and_then(|b| ZipArchive::new(b).ok());
    let (document, blob_out) = rayon::join(
        || -> IoResult<PreparedEntry> {
            let text = ron::to_string(&def).map_err(parse_err)?;
            Ok(PreparedEntry::new(
                DOCUMENT_ENTRY,
                text.as_bytes(),
                Compression::Deflate(DOCUMENT_LEVEL),
            ))
        },
        || {
            blobs
                .par_iter()
                .map(|(&id, blob)| {
                    let name = blob_entry_name(id, blob.kind());
                    if let Some(prev) = &previous
                        && let Some(e) = prev.entry(&name)
                        && !matches!(e.method, Method::Other(_))
                    {
                        return (id, blob.kind(), e.size, BlobOut::Copy(e));
                    }
                    let bytes = blob.encode();
                    // Image files are compressed already.
                    let method = match blob.kind() {
                        BlobKind::Mesh => Compression::Deflate(MESH_LEVEL),
                        BlobKind::Brep => Compression::Deflate(BREP_LEVEL),
                        BlobKind::Image => Compression::Stored,
                    };
                    let e = PreparedEntry::new(name, &bytes, method);
                    (id, blob.kind(), bytes.len() as u64, BlobOut::New(e))
                })
                .collect::<Vec<_>>()
        },
    );
    let document = document?;

    let manifest = Manifest {
        design: opts.design.clone(),
        saved: now_secs(),
        blobs: blob_out
            .iter()
            .map(|(id, kind, size, _)| BlobEntry {
                id: *id,
                kind: *kind,
                size: *size,
                name: names.get(id).cloned().unwrap_or_default(),
            })
            .collect(),
        ..Manifest::default()
    };
    let manifest_text =
        ron::ser::to_string_pretty(&manifest, ron::ser::PrettyConfig::new()).map_err(parse_err)?;

    let total = document.data.len()
        + opts.thumbnail.map_or(0, |t| t.len())
        + blob_out
            .iter()
            .map(|(.., b)| match b {
                BlobOut::Copy(e) => e.compressed_size as usize,
                BlobOut::New(p) => p.data.len(),
            })
            .sum::<usize>();
    let mut zip = ZipWriter::with_capacity(total + manifest_text.len() + 1024);
    zip.add(
        MANIFEST_ENTRY,
        manifest_text.as_bytes(),
        Compression::Stored,
    )?;
    zip.add_prepared(document)?;
    if let Some(png) = opts.thumbnail {
        zip.add(THUMBNAIL_ENTRY, png, Compression::Stored)?;
    }
    for (.., b) in blob_out {
        match b {
            BlobOut::Copy(e) => {
                let prev = previous.as_ref().expect("copied from the previous file");
                zip.copy_entry(prev, e)?;
            }
            BlobOut::New(p) => zip.add_prepared(p)?,
        }
    }
    Ok(zip.finish())
}

/// The fields every manifest version has.
#[derive(Deserialize)]
#[serde(default)]
struct ManifestHeader {
    format: String,
    version: u32,
}

impl Default for ManifestHeader {
    fn default() -> Self {
        Self {
            format: String::new(),
            version: FORMAT_VERSION,
        }
    }
}

fn manifest_text(zip: &ZipArchive<'_>) -> IoResult<String> {
    let bytes = match zip.read_name(MANIFEST_ENTRY)? {
        Some(bytes) => Some(bytes),
        None => zip.read_name(LEGACY_MANIFEST_ENTRY)?,
    };
    let bytes = bytes.ok_or_else(|| {
        IoError::Parse(format!(
            "not a DeuteriumCAD design: the archive has no {MANIFEST_ENTRY}"
        ))
    })?;
    String::from_utf8(bytes).map_err(parse_err)
}

/// Checks a manifest's format and version.
fn check_manifest(text: &str) -> IoResult<()> {
    let h: ManifestHeader = ron::from_str(text).map_err(parse_err)?;
    if !known_format(&h.format) {
        return Err(IoError::Parse(format!(
            "not a DeuteriumCAD design (format '{}')",
            h.format
        )));
    }
    if h.version > FORMAT_VERSION {
        return Err(newer(h.version));
    }
    Ok(())
}

/// Reads the manifest of a version 2 file without parsing its document.
pub fn read_manifest(bytes: &[u8]) -> IoResult<Manifest> {
    if !is_container(bytes) {
        return Err(IoError::Unsupported(
            "a version 1 text design has no manifest".into(),
        ));
    }
    let zip = ZipArchive::new(bytes)?;
    let text = manifest_text(&zip)?;
    check_manifest(&text)?;
    ron::from_str(&text).map_err(parse_err)
}

/// The thumbnail of a version 2 file, if it has one.
pub fn read_thumbnail(bytes: &[u8]) -> IoResult<Option<Vec<u8>>> {
    if !is_container(bytes) {
        return Ok(None);
    }
    ZipArchive::new(bytes)?.read_name(THUMBNAIL_ENTRY)
}

/// Parses a design file of either version (not yet regenerated).
pub fn document_from_bytes(bytes: &[u8]) -> IoResult<Document> {
    if !is_container(bytes) {
        let text = std::str::from_utf8(bytes).map_err(|_| {
            IoError::Parse("not a DeuteriumCAD design (neither ZIP nor text)".into())
        })?;
        return document_from_str(text);
    }
    let zip = ZipArchive::new(bytes)?;
    check_manifest(&manifest_text(&zip)?)?;
    let doc = zip
        .read_name(DOCUMENT_ENTRY)?
        .ok_or_else(|| IoError::Parse(format!("the design file has no {DOCUMENT_ENTRY}")))?;
    let text = std::str::from_utf8(&doc).map_err(parse_err)?;
    let mut def: DocumentDef = ron::from_str(text).map_err(parse_err)?;
    let wanted: Vec<BlobId> = def
        .referenced_blobs()
        .into_iter()
        .filter(|id| !def.blobs.contains_key(id))
        .collect();
    let loaded = wanted
        .par_iter()
        .map(|&id| -> IoResult<(BlobId, Blob)> {
            let prefix = format!("{BLOB_FOLDER}{}.", id.hex());
            let e = zip.entry_with_prefix(&prefix).ok_or_else(|| {
                IoError::Parse(format!("blob {id} is missing from the design file"))
            })?;
            let ext = &e.name[prefix.len()..];
            let kind = BlobKind::from_extension(ext).ok_or_else(|| {
                IoError::Unsupported(format!("blob {id} has an unknown kind '{ext}'"))
            })?;
            let bytes = zip.read(e)?;
            let blob = Blob::decode(kind, &bytes)
                .map_err(|m| IoError::Parse(format!("blob {id}: {m}")))?;
            Ok((id, blob))
        })
        .collect::<IoResult<Vec<_>>>()?;
    def.blobs.extend(loaded);
    Ok(Document::from_def(def))
}

// ---------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------

/// Writes bytes to a file through a temporary file and a rename, so a
/// failed save never leaves a half-written design behind.
fn write_atomic(path: &Path, bytes: &[u8]) -> IoResult<()> {
    use std::io::Write;
    let mut name = path
        .file_name()
        .ok_or_else(|| IoError::Unsupported(format!("not a file path: {}", path.display())))?
        .to_os_string();
    name.push(".saving");
    let tmp = path.with_file_name(name);
    let written = (|| -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// Saves a document as a version 2 design file.
pub fn save_document(path: &Path, doc: &Document) -> IoResult<()> {
    save_document_with(path, doc, &SaveOptions::default())
}

/// Saves a document as a version 2 design file, with options. Blobs already
/// in the file being replaced are copied from it, not recompressed.
pub fn save_document_with(path: &Path, doc: &Document, opts: &SaveOptions<'_>) -> IoResult<()> {
    let old = (opts.previous.is_none() && !doc.def().referenced_blobs().is_empty())
        .then(|| std::fs::read(path).ok())
        .flatten()
        .filter(|b| is_container(b));
    let opts = SaveOptions {
        thumbnail: opts.thumbnail,
        design: opts.design.clone(),
        previous: opts.previous.or(old.as_deref()),
    };
    write_atomic(path, &document_to_bytes_with(doc, &opts)?)
}

/// Saves a document as version 1 RON text ("save as text").
pub fn save_document_text(path: &Path, doc: &Document) -> IoResult<()> {
    write_atomic(path, document_to_string(doc)?.as_bytes())
}

/// Loads a design file of either version (not yet regenerated).
pub fn load_document(path: &Path) -> IoResult<Document> {
    document_from_bytes(&std::fs::read(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_doc::{Direction, Operation, PlaneRef};
    use cad_math::Vec2;
    use cad_sketch::Sketch;

    fn tetra() -> cad_mesh::Mesh {
        cad_mesh::Mesh::new(
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        )
    }

    fn cube(size: f64) -> cad_brep::Body {
        cad_brep::primitives::box_body(
            cad_math::Vec3::ZERO,
            cad_math::Vec3::splat(size),
            0,
            cad_math::Tolerance::default(),
        )
        .unwrap()
    }

    fn design() -> Document {
        let mut doc = Document::new("native v2");
        doc.set_parameter("h", "4 mm").unwrap();
        let mut sk = Sketch::new();
        sk.add_rectangle(Vec2::ZERO, Vec2::new(3.0, 2.0));
        let s = doc.add_sketch_with(PlaneRef::XY, sk);
        doc.add_extrude(s, vec![], "h", Direction::Normal, Operation::NewBody);
        doc.add_import("part.step", vec![cube(2.0)], vec![]);
        doc.add_import("tetra.stl", vec![], vec![("tetra".into(), tetra())]);
        doc
    }

    #[test]
    fn round_trip_v2() {
        let doc = design();
        let bytes = document_to_bytes(&doc).unwrap();
        assert!(is_container(&bytes));
        // The manifest is the first entry and stored, so it shows in the
        // first bytes.
        assert_eq!(
            &bytes[30..30 + MANIFEST_ENTRY.len()],
            MANIFEST_ENTRY.as_bytes()
        );
        let zip = ZipArchive::new(&bytes).unwrap();
        let names: Vec<_> = zip.entries().iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names[..2], [MANIFEST_ENTRY, DOCUMENT_ENTRY]);
        assert_eq!(names.len(), 4);
        assert!(names[2..].iter().all(|n| n.starts_with(BLOB_FOLDER)));
        let text = String::from_utf8(zip.read_name(DOCUMENT_ENTRY).unwrap().unwrap()).unwrap();
        assert!(!text.contains("blobs:"), "blobs are entries, not text");

        let back = document_from_bytes(&bytes).unwrap();
        assert_eq!(back.def(), doc.def());

        let m = read_manifest(&bytes).unwrap();
        assert_eq!(m.version, FORMAT_VERSION);
        assert_eq!(m.units, "mm");
        assert_eq!(m.blobs.len(), 2);
        let mesh = m.blobs.iter().find(|b| b.kind == BlobKind::Mesh).unwrap();
        assert_eq!(mesh.name, "tetra");
        assert_eq!(mesh.size, tetra().encode().len() as u64);
        let brep = m.blobs.iter().find(|b| b.kind == BlobKind::Brep).unwrap();
        assert_eq!(brep.name, "part.step");
        assert!(read_thumbnail(&bytes).unwrap().is_none());
    }

    #[test]
    fn regenerates_after_load() {
        let mut doc = design();
        doc.regenerate();
        let mut back = document_from_bytes(&document_to_bytes(&doc).unwrap()).unwrap();
        back.regenerate();
        assert_eq!(back.bodies().len(), doc.bodies().len());
        assert_eq!(back.bodies().len(), 3);
    }

    #[test]
    fn v1_text_still_opens_and_resaves_as_v2() {
        let doc = design();
        let text = document_to_string(&doc).unwrap();
        assert!(text.contains("version: 1"));
        let v1 = document_from_bytes(text.as_bytes()).unwrap();
        assert_eq!(v1.def(), doc.def());
        let v2 = document_to_bytes(&v1).unwrap();
        let back = document_from_bytes(&v2).unwrap();
        assert_eq!(back.def(), doc.def());
        // And back to text: the same document.
        let again = document_to_string(&back).unwrap();
        assert_eq!(document_from_str(&again).unwrap().def(), doc.def());
    }

    #[test]
    fn a_canvas_image_round_trips_as_a_stored_blob() {
        // A minimal PNG header is all the document reads (the pixel size).
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend_from_slice(&40u32.to_be_bytes());
        png.extend_from_slice(&30u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        let mut doc = Document::new("canvas");
        let id = doc
            .add_image(
                png.clone(),
                cad_doc::ImageFeature {
                    kind: cad_doc::ImageKind::Canvas,
                    source: "ref.png".into(),
                    image: cad_doc::BlobId(0),
                    pixels: [1, 1],
                    target: cad_doc::GeomRef::Plane(cad_doc::PlaneRef::XY),
                    offset: ["0 mm".into(), "0 mm".into()],
                    width: "40 mm".into(),
                    angle: "0 deg".into(),
                    opacity: 0.5,
                    flip: false,
                    through: false,
                },
            )
            .unwrap();
        let bytes = document_to_bytes(&doc).unwrap();
        let mut back = document_from_bytes(&bytes).unwrap();
        assert_eq!(back.def(), doc.def());
        let FeatureKind::Image(im) = &back.feature(id).unwrap().kind else {
            panic!("not an image");
        };
        assert_eq!(im.pixels, [40, 30]);
        assert_eq!(
            back.def().blob(im.image),
            Some(&cad_doc::Blob::Image(std::sync::Arc::new(png)))
        );
        back.regenerate();
        assert_eq!(back.status(id), cad_doc::FeatureStatus::Ok);
    }

    #[test]
    fn v1_inline_import_bodies_migrate_into_a_blob() {
        // A version 1 file from before blobs: the import holds its bodies.
        let mut doc = Document::new("old");
        doc.add_import("old.step", vec![cube(1.0)], vec![]);
        let mut def = doc.def().clone();
        for f in &mut def.features {
            if let FeatureKind::Import(im) = &mut f.kind {
                im.brep = None;
                im.bodies = vec![cube(1.0)];
            }
        }
        def.blobs.clear();
        let text = ron::ser::to_string_pretty(
            &NativeFile {
                format: "deuteriumcad".into(),
                version: 1,
                document: def,
            },
            ron::ser::PrettyConfig::new(),
        )
        .unwrap();
        let mut loaded = document_from_bytes(text.as_bytes()).unwrap();
        assert_eq!(loaded.def().blobs.len(), 1);
        let v2 = document_to_bytes(&loaded).unwrap();
        let mut back = document_from_bytes(&v2).unwrap();
        assert_eq!(back.def(), loaded.def());
        loaded.regenerate();
        back.regenerate();
        assert_eq!(back.bodies().len(), 1);
    }

    #[test]
    fn unused_blobs_are_not_written() {
        let mut doc = design();
        assert!(doc.undo());
        assert_eq!(doc.def().blobs.len(), 2, "undo keeps the blob in memory");
        let bytes = document_to_bytes(&doc).unwrap();
        assert_eq!(read_manifest(&bytes).unwrap().blobs.len(), 1);
        let back = document_from_bytes(&bytes).unwrap();
        assert_eq!(back.def().blobs.len(), 1);
    }

    fn rebuild(bytes: &[u8], edit: impl Fn(&ZipEntry, Vec<u8>) -> Option<Vec<u8>>) -> Vec<u8> {
        let zip = ZipArchive::new(bytes).unwrap();
        let mut w = ZipWriter::new();
        for e in zip.entries() {
            if let Some(data) = edit(e, zip.read(e).unwrap()) {
                w.add(&e.name, &data, Compression::Deflate(1)).unwrap();
            }
        }
        w.finish()
    }

    #[test]
    fn newer_versions_refused_clearly() {
        let bytes = document_to_bytes(&design()).unwrap();
        let newer = rebuild(&bytes, |e, d| {
            Some(if e.name == MANIFEST_ENTRY {
                String::from_utf8(d)
                    .unwrap()
                    .replace("version: 2", "version: 3")
                    .into_bytes()
            } else {
                d
            })
        });
        let msg = document_from_bytes(&newer).err().unwrap().to_string();
        assert!(msg.contains("newer DeuteriumCAD"), "{msg}");
        assert!(read_manifest(&newer).is_err());
    }

    #[test]
    fn unknown_entries_and_fields_ignored() {
        let doc = design();
        let bytes = document_to_bytes(&doc).unwrap();
        let mut more = rebuild(&bytes, |e, d| {
            Some(if e.name == MANIFEST_ENTRY {
                String::from_utf8(d)
                    .unwrap()
                    .replacen("units:", "caches: [(sig: \"x\")], future: 7, units:", 1)
                    .into_bytes()
            } else {
                d
            })
        });
        // Append an unknown entry by rebuilding once more.
        let zip = ZipArchive::new(&more).unwrap();
        let mut w = ZipWriter::new();
        for e in zip.entries() {
            w.copy_entry(&zip, e).unwrap();
        }
        w.add("cache/abc.mesh", b"whatever", Compression::Stored)
            .unwrap();
        more = w.finish();
        assert_eq!(document_from_bytes(&more).unwrap().def(), doc.def());
        assert_eq!(read_manifest(&more).unwrap().blobs.len(), 2);
    }

    #[test]
    fn missing_blob_is_named() {
        let bytes = document_to_bytes(&design()).unwrap();
        let mesh_id = read_manifest(&bytes)
            .unwrap()
            .blobs
            .iter()
            .find(|b| b.kind == BlobKind::Mesh)
            .unwrap()
            .id;
        let without = rebuild(&bytes, |e, d| (!e.name.ends_with(".mesh")).then_some(d));
        let msg = document_from_bytes(&without).err().unwrap().to_string();
        assert!(msg.contains(&mesh_id.hex()), "{msg}");
    }

    #[test]
    fn not_a_design() {
        assert!(document_from_bytes(b"Garbage").is_err());
        assert!(document_from_bytes(&[0xFF, 0xFE, 0x00]).is_err());
        assert!(document_from_bytes(b"PK\x03\x04garbage").is_err());
        let mut w = ZipWriter::new();
        w.add("3D/3dmodel.model", b"<model/>", Compression::Stored)
            .unwrap();
        let msg = document_from_bytes(&w.finish()).err().unwrap().to_string();
        assert!(msg.contains(MANIFEST_ENTRY), "{msg}");
        // Every truncation fails cleanly.
        let bytes = document_to_bytes(&design()).unwrap();
        for n in (0..bytes.len()).step_by(97) {
            assert!(document_from_bytes(&bytes[..n]).is_err());
        }
    }

    #[test]
    fn thumbnail_and_previous_file() {
        let doc = design();
        let png = b"\x89PNG not really";
        let first = document_to_bytes_with(
            &doc,
            &SaveOptions {
                thumbnail: Some(png),
                ..SaveOptions::default()
            },
        )
        .unwrap();
        assert_eq!(read_thumbnail(&first).unwrap().unwrap(), png);
        let zip = ZipArchive::new(&first).unwrap();
        assert_eq!(zip.entry(THUMBNAIL_ENTRY).unwrap().method, Method::Stored);
        // Re-saving against the previous file copies its blob entries.
        let second = document_to_bytes_with(
            &doc,
            &SaveOptions {
                previous: Some(&first),
                ..SaveOptions::default()
            },
        )
        .unwrap();
        let z2 = ZipArchive::new(&second).unwrap();
        for e in zip
            .entries()
            .iter()
            .filter(|e| e.name.starts_with(BLOB_FOLDER))
        {
            let e2 = z2.entry(&e.name).unwrap();
            assert_eq!(z2.raw(e2).unwrap(), zip.raw(e).unwrap());
        }
        assert_eq!(document_from_bytes(&second).unwrap().def(), doc.def());
    }

    #[test]
    fn files_save_atomically() {
        let dir = std::env::temp_dir().join(format!("deuteriumcad-native-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("design.cadt");
        let doc = design();
        save_document(&path, &doc).unwrap();
        save_document(&path, &doc).unwrap();
        assert_eq!(load_document(&path).unwrap().def(), doc.def());
        let text = dir.join("design-text.cadt");
        save_document_text(&text, &doc).unwrap();
        assert_eq!(load_document(&text).unwrap().def(), doc.def());
        let left = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".saving"))
            .count();
        assert_eq!(left, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
