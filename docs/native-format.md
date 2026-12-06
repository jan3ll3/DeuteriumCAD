# Native design format (`.cadt` version 2)

Status: **version 2 container implemented** (`cad_io::zip`,
`cad_io::native`): the ZIP container (§3), the manifest (§4, `references`
defined but always empty), `document.ron`, blob entries (§5, `mesh` and
`brep`; read in parallel, and copied unchanged from the file being replaced
on re-save), the optional thumbnail entry, version 1 fallback and the
"newer DeuteriumCAD" refusal (§9). Not done yet: the `source` blob kind ("keep
original"), assigning design UUIDs and `created` times, writing thumbnails
from the app, caches (§7), components and external references (§6), shared
blobs and byte-based versions in the library (§8; the library still stores
version 1 text). Replaces the plain RON `.cadt` (version 1), which stays
readable.

## 1. Goals

1. **Small on disk.** A design costs about what its information is worth:
   no indented text, no B-rep or mesh stored as text, nothing derivable
   stored by default.
2. **Imported data is first class.** STEP bodies and meshes (STL, OBJ, 3MF,
   later scans with millions of triangles) are stored as compact binary
   blobs, never as polyhedral solids in the document text.
3. **Whole-file versions.** A version in the library is one self-contained
   file: easy to reason about, copy, email
   and restore, and it works on Google Drive and network shares without a
   database. Every version records its size.
4. **Components and assemblies.** The format carries components from the
   start (internal, inside the design's file; external, each part in its
   own file; mixed), with
   stable identities so renames and moves never break a reference, and per
   part versions through the library.
5. **Pure Rust, wasm friendly.** No new native dependencies; the reader and
   writer work on bytes (path functions are thin wrappers).

Non-goals: per-edit delta histories, a database, multi-user merging.

## 2. Measurements (today's version 1)

`cargo test --release -p cad-api file_size -- --ignored --nocapture`:

| Design | `.cadt` v1 (pretty RON) | compact RON | compact RON, deflated | save / open |
|--------|------------------------:|------------:|----------------------:|------------:|
| Worst-case SVG sketch (10 537 segments) | 14.8 MB | 4.1 MB | **0.69 MB** | 42 ms / 110 ms |
| Same + extrude of every profile | 14.8 MB | 4.1 MB | 0.69 MB | (no B-rep stored) |
| 5 MB binary STL (100k triangles) imported | **687 MB** | 164 MB | 28.6 MB | 1.8 s / 5.3 s |

Version 2 as implemented (same command, release build, best of three; save
is `document_to_bytes`, open is `document_from_bytes`, both in memory):

| Design | v1 text | **v2 container** | v2 save / open |
|--------|--------:|-----------------:|---------------:|
| Worst-case SVG sketch | 14.8 MB | **0.69 MB** | 96 ms / 66 ms |
| Same + extrude of every profile | 14.8 MB | 0.69 MB | 98 ms / 95 ms |
| 100k-triangle sphere STL (4.9 MB), mesh body | 7.1 MB | **0.26 MB** | 4.5 ms / 3.8 ms |
| Organic STL (ocarina, 176k triangles, 8.6 MB), mesh body | 12.2 MB | **1.27 MB** (0.15x the STL) | 14 ms / 10 ms |

Deflate levels were picked from the same run: `document.ron` at level 6
(level 1 is 10 % bigger, level 9 is 0.1 % smaller at 1.7x the time), mesh
blobs at level 1 (levels 3 to 9 save 2 to 15 % at 3 to 15x the time).

Findings: indentation is 70 % of a big sketch file and compression takes
another 6x; a mesh imported as a polyhedral solid is 140x its STL, and
every undo step clones it in memory too. Expected in version 2: the sketch
design about 0.7 MB; the mesh about 1.8 MB raw (50k vertices as `f32`,
100k triangles as `u32`), less once indices are delta-coded.

## 3. Container

A version 2 file is a **ZIP archive** (like `.3mf` and `.docx`):

- standard, so a user can open it with any unzip tool and read the text
  parts when something goes wrong;
- entries are compressed independently, so a reader can list the archive,
  read the document and fetch a 200 MB scan only when it is shown, and a
  writer can copy unchanged entries from the previous file without
  recompressing them;
- written by DeuteriumCAD's own small reader/writer in `cad-io` (stored and
  deflate entries through `miniz_oxide`, already a dependency; CRC-32;
  ZIP64 for entries over 4 GB). No new dependencies.

Files start with `PK`; anything else is read as version 1 RON text. The
extension stays `.cadt`. "Save as text" (or `io.save` with `text: true`)
still writes version 1 RON for diffing and debugging; blobs are then
written inline as today.

### Entries

| Entry | Compression | Content |
|-------|-------------|---------|
| `deuteriumcad.ron` | stored | Manifest (§4). First entry, so the format can be recognised from the first bytes. |
| `document.ron` | deflate | The `DocumentDef` as compact RON. Blob contents are replaced by references. |
| `blobs/<hash>.<kind>` | per kind | Imported data, content addressed (§5). |
| `thumbnail.png` | stored | 256x256 view at save time, for the Data Panel and the OS. |
| `cache/<signature>.<kind>` | deflate | Optional regeneration results (§7). |

Text stays text (RON) for the document because it compresses as well as a
binary encoding of the same data, keeps the serde attributes we use
(`skip_serializing_if`, defaults) working, and stays readable. Bulk numeric
data never goes into it.

## 4. Manifest

```ron
(
    format: "deuteriumcad",
    version: 2,
    app: "0.4.0",                      // the DeuteriumCAD that wrote it
    design: "6f1c…",                   // design UUID, stable for life
    units: "mm",
    created: 1791000000, saved: 1791003600,
    blobs: [ (id: "9a3e…", kind: Mesh, size: 1834020, name: "scan.stl") ],
    references: [                      // external components (§6)
        (design: "b0d2…", version: Some(7), name: "Bracket", hint: "Project/Parts/Bracket"),
    ],
    caches: [ … ],
)
```

The manifest is enough for the library to show sizes, thumbnails and
"where used" and to pack a design with its references, without parsing the
document.

## 5. Blobs

Blobs hold data that is large, produced by import, and not edited as text.
Each is named by a hash of its content (BLAKE3-style 128-bit, own
implementation or `cad_doc::hash_ser`'s hasher), so identical data is
stored once per file and, in the library, once per design (§8).

| Kind | Content | Encoding |
|------|---------|----------|
| `mesh` | Triangle mesh: positions, triangles, named groups (`cad_mesh::Mesh`; colours later behind the format version) | Little-endian binary `CMSH` (`cad_mesh::encode`): header, `f32` positions (the precision of STL, 3MF and scanners; half the memory of `f64` at millions of triangles), triangle indices as zigzag deltas in varints, groups; deflated by the container |
| `brep` | Imported B-rep bodies (STEP) | Compact RON of `Vec<Body>`, deflated (a binary B-rep encoding can come later behind the same kind) |
| `source` | The original imported file (optional, "keep original") | Stored as is, deflated if it is text |

In memory, a blob is an `Arc` in the document's blob table, so features
refer to it by hash, undo snapshots share it instead of cloning it, and
regeneration signatures hash the 16-byte name instead of millions of
numbers.

### Mesh bodies

Storing meshes properly needs a mesh body type. Today an STL import becomes
a polyhedral solid (one B-rep face per triangle), which is why the file is
140x the STL and why big meshes are slow everywhere. Version 2 introduces:

- `FeatureKind::Mesh(MeshFeature { source, blob, transform })`, an imported
  mesh body that stays a mesh;
- regeneration outputs mesh bodies beside B-rep bodies; the browser lists
  them under Bodies with a mesh icon; the renderer draws their buffers
  directly (no tessellation step), so a 10-million-triangle scan costs one
  upload;
- conversion to B-rep becomes an explicit command (`mesh.convert`,
  faceted first, prismatic and fitted later: the mesh-to-CAD roadmap).

## 6. Components

The default model: a design holds a tree of components; each
component owns its bodies, sketches and construction geometry; the design
has one timeline. The other model is the same thing with every part in
its own file. DeuteriumCAD supports both, and mixing them:

- **Internal component**: lives in this file (`document.ron`), edited in
  context, versioned with the design.
- **External component**: a reference to another design in the library by
  design UUID, pinned to a version (`Some(7)`) or following the latest
  (`None`). It is its own design with its own version history: per part
  versioning. The assembly records which version it was built against; the
  browser marks a newer version as "update available"; updating is an
  explicit step that becomes a new version of the assembly.
- **Hybrid**: a design can have bodies of its own and components; any
  internal component can be made external ("Save as part") and any external
  one can be pulled in ("Break link"), both by copying its document.
- **Occurrences**: an instance of a component: transform, grounded,
  visibility, appearance override. Joints come with the assembly work and
  live beside occurrences.
- **Identity**: designs, components and occurrences have UUIDs; references
  never use paths (the `hint` is only for messages and repairs). Renaming or
  moving a part in the library does not break any assembly.
- **STEP assemblies** import as internal components with occurrences;
  repeated parts become one component with several occurrences.

An external component is read from the library when the assembly opens; a
missing one shows its last known name and bounding box from a cached
`cache/` entry if present, and a "missing reference" mark, instead of
failing the whole open.

## 7. Caches (optional)

Regeneration results can be stored so a big design opens without
regenerating, and a lightweight viewer (thumbnail, Data Panel preview,
external components in a big assembly) can show it without the kernel:

- `cache/<signature>.brep` and `cache/<signature>.mesh`, keyed by the
  feature's regeneration signature (the prefix hash already used for
  incremental regeneration), so a cache entry is valid exactly when the
  signature matches and is otherwise ignored;
- off by default; a per-design setting "Store model cache" for designs that
  take long to regenerate, and always on for display meshes of external
  components used in assemblies (small, and they make big assemblies fast);
- dropped by "Save without cache" or "Pack and Go"; nothing is lost.

## 8. Versions in the library

- A version is a whole version 2 file: `vN.cadt` in the design bundle (on
  a folder hub, a network share or Google Drive alike).
- `VersionInfo` gains `size` (bytes on disk) and `blobs` (hash and size of
  each blob it uses). The Data Panel shows each version's size and the
  design's total.
- **Shared blobs (recommended, small)**: blobs over 1 MB are written once
  to the bundle's `blobs/` folder and the version file stores a reference
  instead of a copy. Ten versions of a design with a 200 MB scan then take
  200 MB, not 2 GB, while the parametric part is still a whole file per
  version. "Download version" and "Export" re-pack the referenced blobs so
  the file leaves the library self-contained. A blob is deleted when the
  last version using it is deleted.
- Milestones, promote and restore keep working on whole files.
- The library API moves from `String` to bytes for version content.

## 9. Compatibility

- Version 1 files open (RON text, blobs inline) and save as version 2.
- Older DeuteriumCAD builds refuse version 2 with "made by a newer DeuteriumCAD".
- A version 2 reader ignores unknown entries and manifest fields, so later
  additions (caches, appearances, drawings) do not break older readers.

## 10. Test corpus

Files Janelle supplied for meshes (on her machine, not in the repo; tests
that use them are `#[ignore]` and skip when they are missing):

- **Organic, worst case for mesh-to-CAD**: `Downloads\Updated 12 Hole
  Ocarina - 2755765\files\ella_oc_a015R.stl`, binary, 176 264 triangles,
  8.8 MB.
- **Hard surface set**: `Downloads\HO Scale Mobile Home One - 7420040.zip`,
  15 STLs from 23 KB to 10.8 MB (`Roof.stl`, about 215k triangles), plus
  `Decking.3mf` (the same part as 3MF, for the 3MF reader).

Mesh acceptance (storage): each STL imports as a mesh body and the saved
design is at most 1.5x the STL; the whole mobile home (all 15 parts) opens
and orbits smoothly.

## 11. Plan

1. ZIP reader/writer, manifest, `document.ron`, version 1 fallback, size
   tests; library versions as bytes with `size`.
2. Blob table in `Document`; STEP imports as `brep` blobs.
3. Mesh bodies: `FeatureKind::Mesh`, mesh blobs, browser and renderer
   support, `mesh.convert`; STL/OBJ/3MF import as mesh bodies.
4. Shared blobs in the library.
5. Thumbnails.
6. Components and occurrences (with the assembly work), external
   references, update-available, pack and go.
7. Optional caches.

## Acceptance

- The worst-case SVG design saves under 1 MB and opens in under 150 ms.
- A 100k-triangle STL import saves at most 1.5x its STL size; a
  5-million-triangle mesh imports, saves and opens without converting to
  B-rep.
- Version 1 files open unchanged; a round trip v1 to v2 to v1 text gives the
  same document.
- Every library version lists its size; ten versions of a design with a
  large mesh store the mesh once.
- Opening a design whose external component is missing shows the rest of
  the design and marks the missing component.
