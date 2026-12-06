# Behaviour specification: mesh to CAD

The source of truth for turning mesh bodies (STL, OBJ, 3MF, scans) into
B-rep. It records the target workflow (Mesh tab: Generate Face Groups,
Convert Mesh), patch-layout surfacing for organic shapes (the reference
method for reverse engineering), and then specifies DeuteriumCAD's design,
which keeps that workflow and adds patch-based freeform surfacing, several
layout methods, deviation checking, and speed on large meshes.

Statements marked (to verify) are provisional: settle them before a test
pins them down.

## 1. Target behaviour

### 1.1 Generate Face Groups

- Design workspace, Mesh tab, Prepare > Generate Face Groups.
- Two methods. **Fast** (speed over accuracy): *Angle Threshold* (normal
  angle between faces that makes a group boundary) and *Minimum Face Group
  Size* (percent of the mesh area). **Accurate** (accuracy over speed):
  *Boundary Tolerance*, a proportion of the body's largest distance.
- Preview updates the canvas while settings change.
- Recommended: Fast on a mesh without groups, then Accurate on selected
  groups for detailed areas; aim for groups that follow prismatic
  features.
- Groups only matter for Prismatic conversion; Faceted ignores them and
  Organic does not need them.
- Limits of the two methods: neither is designed for scan data; Accurate
  does not find boundaries between complex curved surfaces (2.2 adds By
  curvature for these).
- Groups can be combined and split afterwards (Modify > Combine / Split
  Face Groups). (to verify)

### 1.2 Convert Mesh

- Modify > Convert Mesh. Operation: Parametric (a timeline feature) or
  Base Feature.
- Methods: **Faceted** (a face per triangle; "every triangle a face"),
  **Prismatic** (each face group becomes a face; planar, cylindrical,
  conical and spherical groups get analytic surfaces), **Organic** (a
  subdivision/NURBS body fitted over the whole mesh; needs a quad-friendly
  mesh).
- Prismatic can fail on scans and leave an open surface body; Faceted is
  then the fallback.
- Large meshes (hundreds of thousands to millions of triangles) must not
  make display, face groups or conversion slow or unusable.

### 1.3 Patch-layout surfacing (organic work)

- **Auto Surface**: builds a curve network of patch boundaries on the mesh
  (nodes can be moved across the surface), then fits NURBS patches; quick
  but may smooth sharp corners and miss curvature. An option keeps the
  patch network in the tree for manual editing.
- **Patch Network workflow**: extract contour curves at curvature changes
  (brush areas in or out), build and reorganise the network (shuffle the
  patch groups), then fit the surface patches; follows features better
  than Auto Surface.
- **Region based**: auto-segment the mesh into regions (plane, cylinder,
  cone, sphere, torus, freeform), fit each, extend and trim against the
  neighbours: the hybrid route for mechanical parts.
- Deviation (accuracy) analyzer: colour map of the distance between the
  fitted body and the mesh.

### 1.4 The Mesh tab and its panels

- The Design workspace has a Mesh tab. **CREATE**: Insert Mesh (an STL,
  OBJ or 3MF file as a mesh body), Tessellate (a solid or surface body to
  a mesh body, with refinement presets and face groups), Create Mesh
  Section Sketch (a sketch of where a plane cuts a mesh body).
- **PREPARE**: Repair, Generate Face Groups, Combine Face Groups (Create
  Face Group lives in Direct Edit's own Prepare panel).
- **MODIFY**, in order: Direct Edit, Remesh, Reduce, Plane Cut, Shell,
  Combine, Smooth, Reverse Normal, Erase And Fill, Mesh Align, Texture
  Extrude, Separate, Move/Copy, Scale Mesh, Delete, Convert Mesh, Physical
  Material, Appearance, Change Parameters, Compute All.
- ASSEMBLE, CONSTRUCT, INSPECT, INSERT and SELECT as on the other tabs.
  The INSPECT entries specific to meshes are to verify.

### 1.5 Reduce, Remesh and Smooth

Each runs on a mesh body (or face groups of one), previews in the canvas
while its settings change, and adds a timeline feature that Edit Feature
reopens.

- **Reduce** (Modify > Reduce): lowers the face count. *Type*:
  **Tolerance** (merge faces while the result stays within a maximum
  deviation from the original, in design units), **Proportion** (keep a
  percentage of the faces) or **Face Count** (keep a number of faces); the
  last two take a *Remesh Type*, **Adaptive** (smaller faces in areas of
  high detail) or **Uniform** (faces of similar size in all areas).
- **Remesh** (Modify > Remesh): refines or coarsens the faces. *Type*
  Adaptive or Uniform, *Density* (how many faces), *Shape Preservation*
  (how closely the original shape is kept), *Preserve Sharp Edges* and
  *Preserve Boundaries* (check boxes). Defaults and ranges: 2.5.
- **Smooth** (Modify > Smooth): smooths rough or creased regions;
  *Smoothness* from 0 (least) to 1.00 (most).

### 1.6 Deviation

- Convert Mesh reports how far the result is from the mesh (2.5); a
  conversion that reports nothing leaves the user guessing.
- An accuracy analyzer colours the fitted body by its distance from the
  mesh. Within the tolerance it is green, beyond it warm colours on one
  side and cold ones on the other. (to verify)

## 2. DeuteriumCAD design

All conversions are timeline features (`ConvertMesh` with a method and
settings), so editing the mesh or the settings regenerates them. Face
groups are a feature too, so they survive and update.

### 2.1 Methods

| Method | Result | Status |
|--------|--------|--------|
| **Faceted** | A planar face per triangle. Kept: useful for booleans with small meshes, sketching on facets, exact reproduction. | done (`mesh.convert method=faceted`) |
| **Prismatic (planes)** | Flat regions merged into planar faces with holes; corners snapped to plane intersections; other triangles stay faceted. | done (`method=prismatic`) |
| **Hybrid** | Each face group fitted with the best analytic surface (plane, cylinder, cone, sphere, torus) or a freeform patch when none fits within tolerance; edges are the intersections of neighbouring surfaces; a closed solid. Prismatic (1.2), extended with freeform groups. | done for analytic groups (`method=hybrid`); freeform groups stay faceted (flat pieces and triangles) until patch fitting lands |
| **Patch: auto layout** | Auto Surface (1.3): a quad patch network laid out over the mesh following curvature and sharp features, a B-spline surface per patch, tangent (G1) across patch boundaries. | planned |
| **Patch: from face groups** | The face groups (generated or edited) are the patches: each group is split into four-sided patches along its boundary and fitted; the user controls the layout through the groups. | planned |
| **Subdivision fit** | A coarse quad control cage fitted to the mesh so its subdivision limit surface matches it, converted exactly to bicubic B-spline patches (G2 except at extraordinary points). The cage is the editable "form" body of the later freeform work. Organic (1.2), but editable. | planned |

### 2.2 Face groups

- Stored per mesh body as a group id per triangle, produced by a
  `FaceGroups` feature (method and settings) so later features refer to
  groups by stable index.
- **Fast**: region growing by normal angle (threshold) with a minimum group
  size (percent of area); small groups merge into their largest neighbour.
- **Accurate**: variational shape approximation: groups are fitted with
  planes, spheres, cylinders, cones (or freeform) and boundaries move to
  where the fits meet, within a boundary tolerance.
- **By curvature**: sharp feature lines and curvature changes become group
  boundaries (for organic meshes, where Fast and Accurate are not designed
  to work).
- Editing: combine groups, split a group (by a plane, by a drawn line, by
  re-running a method on it), paint triangles into a group.
- Display: each group in its own colour, boundaries drawn; selection picks
  a group.

### 2.3 Patch fitting core

- Each patch is a disc-shaped piece of the mesh with four corners on its
  boundary. It is parameterised over the unit square (harmonic map with
  fixed boundary, corners on the square's corners), then a B-spline
  surface is fitted by least squares with a smoothness term (thin-plate
  energy) whose weight trades accuracy against fairness.
- Neighbouring patches share their boundary curve exactly (common control
  points) and are made tangent across it (G1) by constraining the second
  row of control points.
- Control point density grows where deviation exceeds the tolerance.
- **Deviation**: the distance from every mesh vertex to the fitted body;
  reported (max, mean, RMS, percent within tolerance) and shown as a colour
  map on the mesh.

### 2.4 Mesh preparation (the base of all methods)

Curvature estimation, sharp feature detection, decimation (Reduce, quadric
error), isotropic remeshing (Remesh), smoothing and hole filling, all fast
at millions of triangles (parallel, linear-time where possible).

### 2.5 Reduce, Remesh, Smooth and Deviation Analysis

Reduce, Remesh and Smooth are one timeline feature (`MeshEdit`) on a mesh
body: `mesh.reduce`, `mesh.remesh` and `mesh.smooth`, with a dialog that
shows the new triangle counts while the settings change, editable from the
timeline. The body keeps its id and gets the new triangles; its face groups
are dropped, because they number the old triangles. Settings are checked
before a feature is added (the same code applies `feature.edit` changes, and
a refused change leaves the feature as it was). The defaults are:

- **Reduce**: *Face Count* half the triangles, *Proportion* 50 %,
  *Tolerance* 0.05 mm. *Adaptive* is quadric error decimation
  (`cad_mesh::reduce`), *Uniform* an isotropic remesh to the count;
  *Tolerance* is always adaptive. Edges sharper than 40 degrees are the
  sharp edges.
- **Remesh**: *Uniform* or *Adaptive*; *Density* from 0 to 1, where 0.5
  keeps the mean edge length, 1 halves it (about four times the triangles)
  and 0 doubles it; an edge length can be given instead. Sharp edges stay as
  lines, boundaries always stay. A length that would make more than five
  million triangles is refused.
- **Smooth**: *Smoothness* from 0 to 1 sets the number of Taubin steps (up
  to 30); 0 changes nothing. Taubin smoothing removes noise without
  shrinking the mesh.
- **Deviation Analysis** (`inspect.deviation`, MESH > INSPECT): the covered
  bodies are coloured by their signed distance from a reference body (by
  default the first mesh body): green within the tolerance (0.1 % of the
  reference's size unless given), yellow to red outside the reference, cyan
  to blue inside it, saturated at three tolerances. The reference itself is
  not coloured. The numbers (maximum, mean, RMS, share within the tolerance,
  for the bodies from the reference and the reference from the bodies) come
  back with the command and show in the dialog.
- Every **Convert Mesh** feature reports the distance of the mesh vertices
  from the result the same way (`deviation_max`, `deviation_mean`,
  `deviation_rms`, `deviation_within`, `deviation_tolerance` in the feature's
  metrics, and a line in its messages): zero for Faceted, measured against
  the result's fine tessellation for the others.

## 3. DeuteriumCAD mapping

| Behaviour | Status |
|-----------|--------|
| Mesh bodies, import STL/OBJ/3MF | OK (MESH > Insert Mesh, File > Import, Open and drag-and-drop take all three) |
| Mesh tab and its panels (1.4) | PARTIAL: CREATE, PREPARE, MODIFY, ASSEMBLE, CONSTRUCT, INSPECT, INSERT and SELECT in the order of 1.4 on the MESH tab; the mesh tools wait for a mesh body; Tessellate, Create Mesh Section Sketch, Repair, Combine Face Groups, Direct Edit, Plane Cut, Shell, Combine, Reverse Normal, Erase And Fill, Mesh Align, Texture Extrude and Separate are listed disabled ("not available yet") until their commands exist |
| Tools that only make a mesh from a B-rep body (DeuteriumCAD's own: Lattice Infill, Surface Texture) | OK (MESH > CREATE after the three tools of 1.4, also pinned; `generate.lattice`, `generate.texture`; they take a solid body, so unlike the mesh tools they are enabled with no mesh body in the design; not on SOLID, where a result that cannot be B-rep does not belong) |
| Export Mesh (3D Print and Save As Mesh: Bodies, Format, Units, Refinement, triangle count) | OK (UTILITIES > MAKE, not on the MESH tab, which has no export; a tool dialog over `io.export`; STL binary or ASCII, OBJ, 3MF; mm, cm, in; Low, Medium, High, Custom; maximum edge length and aspect ratio GAP) |
| Convert Mesh Faceted | OK (dialog with Mesh body and Method, editable from the timeline) |
| Convert Mesh Prismatic: planes | OK (`method=prismatic`; follows face groups) |
| Convert Mesh Hybrid (Prismatic with exact edges) | OK for planes, cylinders, cones, spheres, tori (`method=hybrid`, `cad_model::hybrid_body`); freeform groups faceted, see 3.1 |
| Convert Mesh Organic: subdivision fit, patch surfacing | PARTIAL (`method=subdivision` / `method=patches`, `cad_model::organic_body`, `cad-subd`; closed meshes only; layout from decimation, sharp edges rounded) |
| Convert Mesh Auto Surface (patch: auto layout) | OK for closed meshes (`method=auto_surface`: feature-aligned quad layout from `cad_mesh::quad_remesh`, sharp feature lines as crease patch boundaries, B-spline patches with tangent continuity inside smooth regions; ocarina: 7 708 patches, mean deviation 0.007 mm, 98.7 % within 0.1 mm, valid body, ~30 s) |
| Generate Face Groups Fast | OK (`mesh.face_groups`; dialog with Mesh body, Method, Angle Threshold, Minimum Face Group Size and a live preview; each group drawn in its own colour, group count in the browser row) |
| Generate Face Groups Accurate / By curvature | GAP |
| Combine / split / paint face groups | GAP |
| Reduce, Remesh, Smooth | OK (2.5: `mesh.reduce`, `mesh.remesh`, `mesh.smooth`, MESH > MODIFY, dialogs with a live account of the new triangle counts, editable from the timeline) |
| Deviation | PARTIAL (every Convert Mesh method reports max, mean, RMS and the share within the tolerance; Deviation Analysis, `inspect.deviation`, colours bodies by their distance from a reference body in the viewport; the colour map on the mesh itself exists only in the ignored picture tests) |
| Curvature display, fill holes, Repair | GAP (library in `cad-mesh`: topology, curvature, feature lines, fill holes; no commands or UI) |

### 3.1 Hybrid conversion

How `cad_model::hybrid_body` does §2.1's Hybrid row, and what it does not do
yet.

- **Groups and fits.** The body's face groups (or Fast groups with default
  settings); each connected piece is fitted from its vertices with
  area-weighted vertex normals (`fit_all`), taking the simplest kind within
  the tolerance unless a later kind is four times closer. The default
  tolerance is 0.1 % of the mesh diagonal, at most 0.2 % of the group's own
  size, at least 0.001 mm. A fit is refused when the vertex normals disagree
  with the surface (mean angle over 12 degrees: a long cylinder with only
  its end circles as vertices fits a sphere exactly) or when the mesh edges'
  midpoints leave the surface by more than three tolerances (two flat strips
  at a crease fit a sphere through their corners).
- **Exact edges.** Revolution axes within a degree of a neighbouring
  plane's normal (or, for cylinders, of lying in it) are snapped to it, and
  near-coaxial neighbours share one axis; radii are refitted. Frames are
  canonical (axis sign and `x` from the axis alone), so circles, planes and
  surfaces about one axis share their frames and get exact pcurves. Corners
  are solved onto all incident surfaces; edges are lines or circles when
  those lie on both surfaces, otherwise B-splines through chain points
  projected onto both. Nearly tangent neighbours get an edge on one
  surface with a recorded tolerance (`HybridReport::max_gap`).
- **Faces on periodic surfaces.** Discs as traced; bands winding round the
  axis (a hole, a cylinder side, an elbow's torus winding round the tube)
  get a seam at a canonical angle away from corners and holes; a cap round
  a sphere's pole or a cone's apex gets a seam and a degenerate edge.
- **Freeform groups** become flat pieces (as Prismatic) and triangles, with
  the vertices they share with analytic faces moved onto those surfaces, so
  the edges between them are exact plane/surface intersections.
- **Fallback.** A group whose analytic build fails drops to flat pieces,
  then to triangles, and the build runs again; the report lists them.
  Non-manifold mesh edges become separate border edges (the faces only
  touch); T-junctions closed by zero-area triangles are split first.
- **Not yet.** Freeform patches (§2.3); closed surfaces without boundary (a
  whole sphere or torus); faces whose loops wind round both torus periods;
  pinched loops (a face touching itself at a vertex) fall back; ellipses are
  B-splines; the Accurate face groups that would split tangent-continuous
  regions (Fast groups merge a fillet with its faces, which then stay
  faceted).
- **Results.** Box, cylinder, block with a hole, frustum, pointed cone,
  domed and dished cylinders, quarter elbow, a square column with a
  spherical top: face count and kinds as the original B-rep, radii and
  volume within 0.5 %, valid (`cad-model` tests). The mobile home STLs
  (low-polygon architectural parts, 92 to 38 000 triangles): every body
  valid, volume equal to the mesh's, face counts at or near Prismatic's,
  the meter and vent pipe cylinders recovered (`cad-api` ignored test
  `hybrid_conversion_of_hard_surface_stls`).

## 4. Order of work

1. Mesh core: adjacency, curvature, feature lines, Reduce, Remesh.
2. Face groups: Fast, By curvature, Accurate; feature, display, commands.
3. Analytic fitting (plane, sphere, cylinder, cone, torus) and the Hybrid
   method (surface intersections for edges).
4. Patch fitting core (parameterisation, B-spline fit, G1 stitching,
   deviation).
5. Patch from face groups.
6. Patch auto layout.
7. Subdivision fit.
8. Mesh tab UI: dialogs with preview, deviation colour map, group editing.

## 5. Acceptance

- MTC-01 Given a closed hard-surface STL (the mobile home parts), Faceted
  and Prismatic produce bodies with no validation issues. (met)
- MTC-02 Given the ocarina STL (176k triangles), Generate Face Groups By
  curvature finishes in under 2 s and gives groups that follow the finger
  holes, the windway and the body.
- MTC-03 Given a cylinder mesh (any tessellation), Hybrid gives one
  cylindrical face whose radius is within 0.5 % of the true one. (met)
- MTC-04 Given the ocarina, Patch: auto layout gives a closed body of at
  most 200 B-spline patches, G1 across patch boundaries, maximum deviation
  under 0.05 mm and mean under 0.01 mm, in under 30 s.
- MTC-05 Given the ocarina, Subdivision fit gives a closed body whose cage
  has at most 2 000 control points and maximum deviation under 0.1 mm.
- MTC-06 Every conversion reports its deviation (max, mean, RMS, percent
  within tolerance). (met: `deviation_*` metrics of every method, API test
  `convert_mesh_reports_how_far_the_result_is_from_the_mesh`)
- MTC-07 Every conversion of a 1-million-triangle mesh runs without
  blocking the UI (background work with progress and cancel).

- MTC-08 Reduce to a face count, a proportion or a tolerance, Remesh at a
  density or an edge length, and Smooth keep a closed mesh closed and its
  volume within 3 % (Smooth at 1.0 grows a 1 728-triangle sphere by 2 %);
  the body keeps its id; each is one undo step; a refused setting adds no
  feature and a refused `feature.edit` changes nothing. (met: `cad-mesh`
  `edit` tests, `cad-api` `audit_mesh`, `cad-mcp` `audit_mesh`)
- MTC-09 Deviation Analysis of a Faceted conversion against its mesh gives a
  maximum distance below 1e-6 mm and everything within the tolerance; moved
  3 mm, the corner inside the mesh is cold and the corners outside are warm
  in the viewport. (met: `cad-api` `audit_mesh`, `cad-app` `mesh_ui_tests`)
