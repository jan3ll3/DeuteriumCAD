# Behaviour specification: FORM (subdivision freeform modelling)

How the FORM environment builds and edits freeform bodies, and how DeuteriumCAD
maps it onto Catmull-Clark subdivision cages (`cad-subd`). Tab
layout and menu order: `design-workspace.md` §6. Audit of every entry:
`docs/audits/audit-form.md`.

Statements marked (to verify) are provisional: settle them before a test
pins them down.

## 1. The environment

- CREATE > Create Form starts a Form feature in the timeline and shows the
  FORM tab alone until FINISH FORM. Everything made in it is one
  timeline feature; edits inside it have no history of their own.
- Editing the Form feature in the timeline (Edit Form Feature) opens the
  FORM environment on that form again.
- A form body is a subdivision body: a control cage of faces, edges and
  vertices whose smooth limit surface is the body; Finish Form leaves B-rep
  bodies (solids where the surface is closed).
- Display Mode: Box (cage only), Control Frame (cage and surface), Smooth
  (surface only); Ctrl+1, Ctrl+2, Ctrl+3.
- Enable Better Performance makes editing large forms lighter by showing
  less of the surface while it is edited (exact behaviour to verify).

## 2. CREATE

- **Box, Plane, Cylinder, Sphere, Torus, Quadball**: a primitive with its
  sizes and the number of faces along each direction. The Box
  dialog: Rectangle Type (Center, 2-Point), Length, Width, Height, Length
  Faces, Width Faces, Height Faces, Direction (One Side, Symmetric),
  Symmetry (None, Mirror with Length, Width and Height Symmetry).
  Quadball takes Span Faces. Sizes are positive (upper range to verify).
- The plane is an open sheet. Cylinder ends are open
  (to verify). Sphere has poles (star points); Quadball is a cube
  projected onto the sphere, all regular quads.
- **Pipe**: a round cage along a sketch path, with section size and
  segments; its rings are square to the path (to verify).
- **Face**: faces drawn by picking their corners. A face whose
  corners meet the body joins it; one drawn apart from it is a body of its
  own (to verify).
- **Extrude, Revolve, Sweep, Loft**: from sketch curves, open form
  surfaces with a number of faces along each direction. A sweep's
  profile follows the path's turns (to verify).

## 3. MODIFY

- **Edit Form**: select vertices, edges or faces (double-click a face or an
  edge selects its loop) and move, rotate or scale them with the
  manipulator; Alt-drag adds geometry (extrudes edges or faces).
- **Insert Edge**: an edge loop beside the picked edges at a position;
  Insertion Mode Exact keeps the shape (adding faces), Simple does not.
  **Insert Point**: points on edges joined by new edges, with the same
  Insertion Mode.
- **Subdivide**: faces divided into more faces; Specify sets how many are
  added. An Exact mode that keeps the shape (to verify).
- **Merge Edge** (two edge sets joined), **Bridge** (faces between two
  edge sets of equal or multiple counts, a number of faces, Follow Curve),
  **Fill Hole** (Fill Star, Reduced Star, Collapse), **Erase And Fill**
  (Fill Star, Reduced Star), **Weld Vertices** (Weld Mode: the first vertex
  to the second, or both to the midpoint; a window of vertices within a
  tolerance), **UnWeld Edges**.
- **Crease / UnCrease**: edges made sharp or smooth, no options.
  **Bevel Edge** (position, segments), **Slide Edge**.
- **Pull** (vertices onto a target body; Pull Type Surface Points or
  Control Points), **Flatten** (best-fit or a chosen plane), **Match**
  (form edges onto solid, surface or sketch geometry; Associative),
  **Interpolate** (move the control points to the surface, or the surface
  to the control points), **Thicken** (thickness and end treatments; no
  self-intersection check).
- **Freeze / UnFreeze**: faces locked against edits. **Delete**:
  vertices, edges or faces removed.

## 4. SYMMETRY and UTILITIES

- **Mirror - Internal**, **Circular - Internal**: edits mirrored or
  repeated across symmetric parts of one body; **Mirror -
  Duplicate**, **Circular - Duplicate**: copies joined to the original;
  **Clear Symmetry**, **Isolate Symmetry** (symmetry removed from the
  picked faces only).
- **Repair Body**, **Make Uniform** (uniform spacing), **Convert** (between
  forms, meshes and B-rep), **Enable Better Performance**. Repair
  Body turns back faces that face the wrong way, so a body that no longer
  converts works again (to verify).

## 5. DeuteriumCAD mapping

A form is a `FeatureKind::Form` timeline feature holding its cages
(`cad_subd::Cage`: positions, quads, creases, corners; open cages allowed:
`Cage::topology_open` treats their open edges as creases, so the boundary
follows the B-spline of the boundary vertices and an open-edge vertex of
one face is a corner). Each FORM command (`form.*`) edits the cages of the
form being edited and the feature regenerates its bodies (`cad_subd::brep`,
a bicubic face per quad; closed cages are solids). The FORM tab shows the
cage of the edited form, picks its vertices, edges and faces, and runs the
commands on that selection; tools with options open their parameters
prefilled with the picks.

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| Environment (1) | Create Form / Finish Form; Edit Feature on a Form feature (timeline, browser, double-click on its body, `feature.edit` from the search) re-enters FORM on it; the cage of the edited form (`FormState::feature`, its last body) drawn with picked and hovered elements; a click picks the nearest vertex, then edge, then face (Shift adds); a drag moves the picks in the view plane (one undo step; forms over 1500 faces drag as a cage and rebuild the surface on release) | PARTIAL (no 3D manipulator, no soft selection, no loop/ring picks) |
| Display Mode (1) | `form.display_mode` (`mode` box / frame / smooth, or cycles Frame → Smooth → Box) and Ctrl+1 / Ctrl+2 / Ctrl+3 while FORM is open; `form.performance` hides the surface while editing | OK |
| Box … Quadball (2) | `form.box`, `form.plane`, `form.cylinder` (open unless `capped`), `form.sphere` (poles), `form.torus`, `form.quadball`, sized so the surface has the given diameters (cylinder, torus) or mean radius (sphere, quadball); lengths are expressions with units and must be positive; 1 to 500 faces per side; `symmetry` (length, width, height) keeps later edits mirrored | PARTIAL (centred on the plane's origin: no One Side / 2-Point; one mirror plane) |
| Pipe, Face, Extrude, Revolve, Sweep, Loft (2) | from sketch curves sampled evenly (`form.pipe` …); pipe rings and swept profiles are carried along the path by rotation-minimising frames (no twist where the path turns through vertical); Face joins four points to the edited body where a corner meets it, else it is a body of its own | PARTIAL (no edge-mode Face; loft sections are not matched for direction) |
| Edit Form (3) | `form.edit`: translate, rotate (about `rotate_axis`, default z), scale about the picks' middle; `extrude` for faces or open edges; Edit Form window | PARTIAL |
| Insert Edge, Insert Point, Subdivide (3) | `form.insert_edge` (a loop beside the edge, `other_side`), `form.insert_point` (a loop through a point on the edge), `form.subdivide`: every face in four by exact Catmull-Clark refinement (`mode` exact: the limit position of every vertex is kept; `simple`: split at the middles), `levels` 1 to 4, or the picked faces by edge loops | PARTIAL (Insert Edge and Insert Point are Simple only; no Specify count) |
| Merge, Bridge, Fill Hole, Erase And Fill, Weld, UnWeld (3) | `form.merge_edge` / `form.weld` (pairs, `mode` midpoint or to_second, or by distance), `form.bridge` (equal openings), `form.fill_hole` (Fill Star), `form.erase_fill` (a vertex inside the form or picked faces, the hole it makes filled), `form.unweld` | PARTIAL (no Reduced Star / Collapse; no Bridge with multiples or Follow Curve; Merge Edge within one body) |
| Crease, UnCrease, Bevel, Slide (3) | `form.crease`, `form.uncrease`, `form.bevel` (two loops beside the edge), `form.slide` | PARTIAL (bevel tightens rather than chamfers; no segments) |
| Pull, Flatten, Match, Interpolate, Thicken (3) | `form.pull` / `form.match` (onto a target body; `pull_type` control_points or surface_points), `form.flatten` (plane or best fit), `form.interpolate` (`mode` surface_to_points or points_to_surface), `form.thicken` (open forms, non-zero thickness) | PARTIAL (Match by position only, not associative; no thicken end treatments) |
| Freeze, Delete (3) | `form.freeze`, `form.unfreeze` (frozen vertices keep their place in edits), `form.delete` (faces, and the faces of picked edges and vertices) | PARTIAL (deleting an edge removes its faces rather than merging them) |
| Symmetry (4) | `form.mirror_internal`, `form.circular_internal` (edits move partners found by position), `form.mirror_duplicate`, `form.circular_duplicate` (copies welded where they meet, creases and corners copied), `form.clear_symmetry`, `form.isolate_symmetry` | PARTIAL (Isolate removes the whole body's symmetry) |
| Utilities (4) | `form.repair` (collapsed faces and unused vertices removed; faces turned to agree, each piece keeping the way most of its faces look, a closed piece outward), `form.make_uniform` (vertex spacing relaxed along the surface), `form.convert` (closed mesh → form; form → Base Feature), `form.performance` | PARTIAL (open meshes do not convert) |

Every command refuses picks the cage does not have (`vertices`, `edges`,
`faces` out of range), a form behind the freeze bar, results over
100 000 faces (counted before a primitive or a subdivision is built) and
edits that would leave a body with no faces, with a message and no undo
step; a form that would fail to regenerate is put back as it was and the
error says why. A shape with no `form` goes into the edited form unless
that form is behind the freeze bar: then it starts a Form feature of its
own. The kernel work (subdivision, patch control points, B-rep faces and
edges, Pull, Interpolate) is parallel and gives the same result for any
number of threads.

## 6. Acceptance statements

- **FM-01** A 10 × 6 form plane of 2 × 3 faces is a flat sheet of 60 mm².
- **FM-02** A form box of 2 × 2 × 2 faces is a valid solid of 26 cage
  vertices and 24 faces; pulling its top nine vertices up 10 mm adds more
  than 30 % to its volume, and undo takes it back.
- **FM-03** An open form cylinder of radius 5 has its surface at radius 5
  at every cage vertex.
- **FM-04** Deleting the top four faces of the box opens it; Fill Hole
  closes it again into a solid.
- **FM-05** With Mirror - Internal about YZ, moving a corner vertex 3 mm
  along x moves its mirror partner 3 mm the other way.
- **FM-06** A frozen vertex keeps its place when an edit moves it with
  others.
- **FM-07** A form plane thickened by 2 mm is a solid.
- **FM-08** Exact Subdivide quadruples the faces and keeps the limit
  position of every cage vertex to 1e-9 mm (boxes, spheres with poles,
  open sheets and tubes, crease loops, corners); the volume changes by
  less than 1 % and a regular torus keeps its area to 1e-4; Simple
  Subdivide grows a box's volume by more than 5 %.
- **FM-09** Create Form a second time starts a new Form feature: its first
  shape does not go into the previous form; a shape made while a form is
  edited goes into that form.
- **FM-10** Edit Feature on a Form feature opens the FORM environment on
  it; on any other feature its dialog.
- **FM-11** Ctrl+1 / Ctrl+3 / Ctrl+2 set Box / Smooth / Control Frame while
  FORM is open and do nothing outside it; `form.display_mode` with a
  `mode` sets that mode in the application.
- **FM-12** A pipe along a half circle in a vertical plane has every ring
  following the one before (no vertex jumps across the tube) and the area
  of half a torus to 10 %.
- **FM-13** A vertex, edge or face number the cage does not have is
  refused with a message naming the range, never a crash.
- **FM-14** Erase And Fill around a wall vertex of an open cylinder fills
  the hole it made: both ends stay open.
- **FM-15** Mirror - Duplicate and Circular - Duplicate keep the corners on
  the copies.
- **FM-16** Sizes must be positive lengths (an angle is refused); face
  counts are 1 to 500 per side.
- **FM-17** A form saved to `.cadt` reopens with the same cage and volume.
- **FM-18** A swept line turns with a quarter circle path: at the end it
  lies across the path's end.
- **FM-19** A box made with `symmetry` length mirrors later edits about the
  plane through its middle.
- **FM-20** Pull with Surface Points puts the surface, not the cage, on
  the target at the picked vertices.
- **FM-21** A drag of a form of more than 1500 faces moves the cage only
  and rebuilds the surface on release, in one undo step.
- **FM-22** Repair Body turns back a single face that faces the wrong way,
  the first face included, and a closed body faces outward after it.
- **FM-23** A Face sharing an edge with the edited body joins it; a Face
  apart from it is a body of its own.
- **FM-24** Every entry of the FORM CREATE, MODIFY, SYMMETRY and UTILITIES
  menus runs from the ribbon on a suitable selection: its parameters open
  with the picks, the selected sketches and the target body filled in (or
  it runs at once), Run makes one undo step, the status names the tool,
  undo restores the model and redo repeats the change.
- **FM-25** Exact Subdivide, the surface (control points and B-rep), Pull
  and Interpolate give identical results on 1, 4 and 7 threads.
- **FM-26** A primitive of more than 100 000 faces is refused before its
  cage is built; an edit that would leave a body without faces is refused
  and changes nothing.
