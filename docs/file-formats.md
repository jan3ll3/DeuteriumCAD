# File formats

| Format | Extension | Read | Write | Notes |
|--------|-----------|------|-------|-------|
| Native design | `.cadt` | yes | yes | Version 2: a ZIP container with a manifest, the document as compact RON (deflated) and imported meshes and STEP bodies as binary blob entries; see below and `docs/native-format.md`. Version 1 (pretty RON text, blobs inline) is still read, and written by "save as text" (`native::save_document_text`) for diffing. |
| STEP AP214 | `.step`, `.stp` | yes | yes | Exact B-rep exchange. |
| STL | `.stl` | yes | yes | Binary and ASCII. Import welds vertices and keeps a mesh body (`as_solid` converts to a polyhedral solid). Write: every body in one solid, binary by default (`io.export` `format: "stl_ascii"` or `ascii`); STL carries no unit, so `units` scales the numbers (mm by default). |
| OBJ | `.obj` | yes | yes | Write: one object per body, normals included; `units` scales the numbers (no unit is stored). Read: one mesh per `o` object (only the vertices it uses), `g` groups kept as triangle ranges, polygons fan-triangulated, negative indices, line continuation; texture coordinates, normals and materials ignored, lines/points/curves/surfaces ignored with a warning, bad faces skipped with a warning. Millimetres assumed. |
| 3MF | `.3mf` | yes | yes | Read: core model plus the production extension's separate model parts (as slicers write them). Each build item becomes a mesh body with its components expanded, transforms applied and units converted to mm. Materials, colours and slicer metadata are ignored. Write: one `object` and one build `item` per body in `3D/3dmodel.model` (with `[Content_Types].xml` and `_rels/.rels`), vertices welded (1e-6 mm) so neighbouring triangles share them, the model's `unit` naming millimeter, centimeter, meter or inch (`units`). No materials, colours or slicer metadata are written. |

## Writing meshes (`io.export`)

`io.export` writes STEP or a mesh file; the format comes from the path's
extension or from `format` (`step`, `stl`, `stl_ascii`, `obj`, `3mf`). Bodies
are tessellated (in parallel, with the same result for any thread count) at a
**refinement**: `low` (surface deviation 0.1 mm, normal angle 25°), `medium`
(0.02 mm, 15°), `high` (0.005 mm, 8°), or `custom` with `chord` (mm) and
`angle` (degrees); a `chord` or `angle` alone refines the medium preset.
Without any of them the session's display tolerance is used. B-rep bodies are
cut into triangles; mesh bodies are written as they are. `units` (`mm`, `cm`,
`m`, `in`) is for the mesh formats; a STEP file is always millimetres.
`dry_run` counts the triangles without writing a file (the Export Mesh dialog
shows that number live). The answer has the `path`, `bodies`, `format`,
`units`, `triangles`, `bytes`, and the `chord` and `angle` used.

## Native design files (version 2)

A `.cadt` file is a standard ZIP archive (open it with any unzip tool):

| Entry | Compression | Content |
|-------|-------------|---------|
| `deuteriumcad.ron` | stored | Manifest: format, version, app version, units, save time, and each blob's id, kind, encoded size and name. First entry. |
| `document.ron` | deflate | The document definition as compact RON, blobs replaced by their ids. |
| `thumbnail.png` | stored | Optional. |
| `blobs/<id>.mesh`, `blobs/<id>.brep` | deflate | Imported meshes (binary, `cad_mesh::Mesh::encode`) and STEP bodies (compact RON), named by content hash. |

Readers ignore unknown entries and manifest fields; a manifest version newer
than the reader's is refused with a "made by a newer DeuteriumCAD" message. A
re-save copies blob entries that did not change from the file it replaces
instead of recompressing them, and writes through a temporary file and a
rename. The ZIP reader and writer are DeuteriumCAD's own (`cad_io::zip`, stored
and deflate entries, ZIP64), also used for 3MF.

## STEP export

Writes `MANIFOLD_SOLID_BREP` (or `BREP_WITH_VOIDS`, `SHELL_BASED_SURFACE_MODEL`
for sheets) with exact `PLANE`, `CYLINDRICAL_SURFACE`, `CONICAL_SURFACE`,
`SPHERICAL_SURFACE`, `TOROIDAL_SURFACE` and `B_SPLINE_SURFACE_WITH_KNOTS`
(rational variants as complex entities), edge curves as `LINE`, `CIRCLE`,
`ELLIPSE`, `B_SPLINE_CURVE_WITH_KNOTS` or `POLYLINE`, inside a minimal product
structure with millimetre/radian units. Degenerate edges are omitted (readers
rebuild them). Pcurves are not written.

## STEP import

Parses ISO 10303-21 including complex entity instances, string escapes and
unit contexts (SI prefixes, conversion-based units such as inches/degrees).
Supported geometry: all surfaces above plus `SURFACE_OF_REVOLUTION` and
`SURFACE_OF_LINEAR_EXTRUSION` (analytic where the generatrix allows, NURBS
otherwise), `RECTANGULAR_TRIMMED_SURFACE` and `CURVE_BOUNDED_SURFACE` via
their basis; curves include `TRIMMED_CURVE`, `SURFACE_CURVE`, `SEAM_CURVE`,
`COMPOSITE_CURVE` (approximated), `POLY_LOOP` faceted models. Assemblies are
instantiated through `NEXT_ASSEMBLY_USAGE_OCCURRENCE` with item-defined
transformations and `MAPPED_ITEM`.

Pcurves are recomputed by the kernel; loops are repaired around poles and
apexes with degenerate edges whose parameter-space direction keeps the face
orientation consistent. Inside-out shells are detected by signed volume and
reversed. Warnings list anything skipped.
