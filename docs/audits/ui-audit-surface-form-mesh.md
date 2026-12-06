# UI audit: SURFACE tab, FORM ribbon and MESH tab

Date: 2026-10-13. Branch `audit/ui-surface-form-mesh` (from `origin/main` at
9d012b3). Scope: every pinned button and every panel-menu entry of the
SURFACE tab, the FORM contextual tab and the MESH tab, seen from the user's
seat: what happens when Janelle clicks the button. Specs read:
`behaviour/surface.md`, `form.md`, `mesh-to-cad.md`,
`design-workspace.md` (section 10, the dialog contract). Earlier audits
(`audit-surface.md`, `audit-form.md`, `audit-mesh.md`) worked at the command
level; this one does not repeat them. Where it says "the command supports
it", the command layer was checked (`cad-api/src/commands.rs`).

Not in scope, only noted: Surface Texture and Lattice Infill (being moved to
the MESH tab by another agent), 3D Print (becoming Export Mesh), the shared
ASSEMBLE / CONSTRUCT / INSPECT / INSERT / SELECT panels (reachability only).

## Method and limits

Everything was run headless in the real `CadApp` (`headless::new_app`, no
window, no input injected on the desktop). Throwaway probe tests (a scratch
`#[ignore]` module, deleted before the commit) did, for every entry:

- reachability: panel position, pinned or menu, enabled state and note
  (`ui::availability_in`), key (`ui::entry_key`), spacebar search
  (`cad_api::matching_commands` with the session's contexts);
- the click as a user does it: `run_action` with no selection, then with the
  selection the tool needs, then the dialog text as painted
  (`Headless::app_texts_with`, restricted to the `feature_dialog` window), the
  dialog's fields (`Dialog::FeatureEdit` / `Pending` / `CommandForm`),
  `feature_handles`, Esc through the real key path, OK through the real
  button, then Edit Feature from the timeline (`form::edit_or_dialog`);
- real viewport clicks (`selection_tests::click_3d`) for Thicken, Offset,
  Trim, Extrude and Loft, shift-clicks, a window drag, double-click, Alt-drag
  and Ctrl+A on a form cage;
- realistic small models: a vase (open profile revolved), a folded sheet
  (extruded L), loft rectangle to circle with caps and Stitch, a 3 x 3 x 2
  form box edited, mirrored and subdivided, generated meshes (sphere 1 728 to
  19 200 triangles, noisy blob, filleted cylinder, an open sphere with 7
  triangles missing, written as STL inside the worktree's `target/`).

Limits, marked `[unverified]` where they matter:

- The headless harness does not draw the 3D viewport (no GPU): the cage, the
  surface previews, hover colours and handle drawing in the viewport were not
  seen. Handles were checked through `feature_handles`; the dialogs, ribbon
  and windows were seen as PNGs (rasterised on the CPU) and described below.
- Native file choosers are off in tests: Insert Mesh's chooser was not run.
- Times: commands through `app.run` are real; any time that includes a
  harness frame is inflated (the harness rasterises every frame on the CPU,
  ~100 ms), so those were discarded. The machine was saturated by about 35
  other rustc processes and the workspace's `dev` profile is `opt-level = 1`,
  so absolute numbers are upper bounds; compare orders of magnitude.

Rating: OK / Minor gaps / Major gaps / Broken or unusable / Not wired.
Severity: P0 blocks basic use, P1 a main workflow is missing or fails, P2
real friction, P3 polish. Size: S under a day, M a few days, L a week or
more. "UI-only" marks a gap whose command already supports the option.

## What the user sees, in one paragraph per area

**SURFACE.** Every entry is enabled with an empty document; the uniform tool
dialog (top right, Select rows, values, Clear All / OK / Cancel, live
preview) opens for all 15 tools, Esc cancels each (checked 15 of 15), a
selection made first fills the first field, and clicking a sketch's curve or
a sheet in the viewport fills it. The weak spots are behind the first dialog:
Edit Feature later shows only the numbers (the Profiles / Offset faces /
Thicken bodies rows are gone for 12 of 15 features), Stitch cannot be given a
tolerance, only Thicken has a canvas handle, and Thicken (the usual follow-up
of Revolve) refuses anything with a sharp edge.

**FORM.** Create Form is only in the CREATE menus (SOLID, SURFACE). Inside,
the CREATE shapes and every MODIFY / SYMMETRY tool that has options open a
plain window titled with the command, listing the command's raw parameter
names (`form`, `plane`, `center`, `new`, `size`, `faces_x`, ...) as text
boxes, with no preview, no way to place the shape in the viewport, and a
window that opens at the top left over the ribbon. Editing is a numeric
window plus a drag in the view plane: no manipulator triad, no box / loop /
lasso selection. Engine speed is not the problem (a 2 400-face form moves,
subdivides and mirrors in 12, 46 and 59 ms).

**MESH.** Only Insert Mesh is enabled without a mesh body; with one, seven
tools work (Face Groups, Remesh, Reduce, Smooth, Convert Mesh, Mesh Info,
Deviation). 13 of the 19 mesh-specific entries of CREATE, PREPARE and MODIFY
are listed greyed "(not available yet)", among them Repair and Erase And
Fill: an open scan cannot be converted organically ("fill its holes first")
and nothing can fill the holes. Convert Mesh runs on the UI thread: Auto
Surface on a 1 728-triangle sphere took about 3.4 minutes here (the dialog
offers it as one entry of a combo box).

## Summary table

Location: tab > panel; "pin" = pinned button, "menu" = panel dropdown only.

### SURFACE

| Tool | Location | Rating | Sev | One-line issue |
|---|---|---|---|---|
| Create Sketch | CREATE pin | OK (shared) | | plane pick; not audited here |
| Extrude | CREATE pin | Minor gaps | P2 | no handle arrow, no Two Sides / Taper / extents, whole sketch only (`curves` UI-only), `E` runs the solid Extrude, Edit later loses Profiles |
| Revolve | CREATE pin | Major gaps | P1 | axis is two typed text boxes in sketch coordinates and silently the sketch's Y axis; no pick, no angle handle |
| Sweep | CREATE pin | Minor gaps | P2 | sketches only (no edge paths), no guide rail / taper, no handle; Edit later loses Profile and Path |
| Loft | CREATE pin | Major gaps | P1 | sketches only, no rails / centerline / end conditions / reorder; rectangle to circle is smoothed into one B-spline face (0.10 mm off, unstitchable); a "Solid" tick box on a surface tool |
| Patch | CREATE pin | Major gaps | P1 | planar sketch loops only, no edge picking or continuity, no choice of profiles (UI-only), dialog says "No editable parameters" |
| Offset | CREATE pin | Minor gaps | P2 | no handle (UI-only), two Faces / Body rows, Edit later loses them |
| Ruled | CREATE menu | Minor gaps | P2 | UI offers normal / tangent only (Direction needs a pick field, command has it), no handle |
| Fill | CREATE menu | Minor gaps | P2 | flat openings only; correct on the tube (solid 240); no handle needed |
| Thicken | CREATE menu | Major gaps | P1 | refuses sharp edges (vase, folded sheet, box shell); no direction / join UI (negative value flips) |
| New Component, Create Form, Create Base Feature, Derive, Boundary Fill, Pattern, Mirror | CREATE menu | OK (shared) | | not audited here; Create Form see FORM |
| Trim | MODIFY pin | Major gaps | P1 | plane / planar face / solid only, no curve or surface tools, no piece picking ("Keep Other Side" box) |
| Extend | MODIFY pin | Minor gaps | P2 | tangent / perpendicular only (no natural), no handle; curved case correct (area 1 096.8 vs 1 096.8) |
| Stitch | MODIFY pin | Major gaps | P1 | no Tolerance field in the waiting dialog (UI-only), failure text "invalid profile ... (feature kept in the timeline)" is wrong, Edit later loses Bodies |
| Unstitch | MODIFY pin | Minor gaps | P3 | whole bodies only; the field is labelled "Faces/Bodies" |
| Reverse Normal | MODIFY pin | Minor gaps | P3 | whole bodies; nothing in the dialog shows the normals [unverified in the viewport] |
| Untrim | MODIFY menu | Minor gaps | P3 | inner loops only; Edit later shows an empty "Faces: Select" row |
| Press Pull, Fillet, Chamfer, Offset Face, Delete, Scale, Move/Copy, ... | MODIFY menu | OK (shared) | | on a sheet they open their dialog and say why a face / open edge is refused (checked 7) |

### FORM

| Tool | Location | Rating | Sev | One-line issue |
|---|---|---|---|---|
| Create Form / Finish Form | CREATE menus / FINISH FORM | Minor gaps | P2 | Create Form is never pinned; Finish returns to the tab and leaves one solid (valid, 168 faces in the test) |
| Box, Plane, Cylinder, Sphere, Torus, Quadball | CREATE pin (first four) / menu | Major gaps | P1 | raw command window (9 rows), typed `center` / `plane`, no preview, no click-to-place |
| Pipe, Extrude, Revolve, Sweep, Loft | CREATE menu | Major gaps | P1 | sketch ids typed (prefilled from the selected sketches), no preview |
| Face | CREATE menu | Broken or unusable | P1 | four corners typed as `x, y, z; x, y, z; ...`; cannot click points |
| Edit Form | MODIFY pin | Major gaps | P1 | numeric window + view-plane drag; no manipulator, no soft selection, no Alt-drag extrude; window opens over the ribbon |
| Insert Edge, Insert Point | MODIFY pin / menu | Major gaps | P1 | typed `position`, no preview, no Exact mode |
| Subdivide | MODIFY pin | Minor gaps | P2 | works (exact, levels), no preview, faces typed |
| Merge Edge, Weld Vertices | MODIFY menu | Minor gaps | P2 | vertices in pairs prefilled from picks; no preview |
| Bridge | MODIFY menu | Major gaps | P1 | needs `vertices*` (one per opening); picked edges are not turned into vertices (UI-only) |
| Fill Hole, Erase And Fill, UnWeld Edges | MODIFY menu | OK | P3 | run at once with status; Fill Hole on a closed box says "pick a vertex on an open edge" |
| Crease, UnCrease | MODIFY pin / menu | OK | P3 | run at once; no weight |
| Bevel Edge, Slide Edge | MODIFY menu | Minor gaps | P2 | typed `position` / `amount`, no preview, no segments |
| Pull, Match | MODIFY menu | Major gaps | P1 | target body prefilled from the selection but otherwise typed; no preview |
| Flatten | MODIFY menu | Minor gaps | P2 | plane typed as text |
| Interpolate, Thicken, Make Uniform | MODIFY / UTILITIES menu | Minor gaps | P2 | one value or mode, no preview |
| Freeze, UnFreeze, Delete | MODIFY menu | OK | P3 | run at once |
| Mirror / Circular - Internal / Duplicate | SYMMETRY menu | Minor gaps | P2 | plane `YZ` / axis typed; the dialog opens with no form shape |
| Clear Symmetry, Isolate Symmetry | SYMMETRY menu | OK | P3 | |
| Display Mode, Enable Better Performance | UTILITIES menu | Minor gaps | P2 | the SYMMETRY and UTILITIES panels show only a "⋮" (no pinned button); Display Mode cycles, no list; Ctrl+1/2/3 work |
| Repair Body, Convert | UTILITIES menu | OK | P3 | run at once with a status note |
| FORM panels | FORM tab | Minor gaps | P2 | no SELECT or INSERT panel (spec 6) |

### MESH

| Tool | Location | Rating | Sev | One-line issue |
|---|---|---|---|---|
| Insert Mesh | CREATE pin, INSERT pin | Minor gaps | P2 | file chooser then straight import: no units / scale / placement [chooser unverified] |
| Tessellate | CREATE menu | Not wired | P2 | solid / surface to mesh missing |
| Create Mesh Section Sketch | CREATE menu | Not wired | P3 | |
| Repair | PREPARE menu | Not wired | P1 | holes cannot be filled; organic Convert of an open mesh dead-ends |
| Generate Face Groups | PREPARE pin | Minor gaps | P2 | Fast only (combo with one entry); no group editing |
| Combine Face Groups | PREPARE menu | Not wired | P3 | |
| Remesh | MODIFY pin | Minor gaps | P2 | runs on the UI thread (1.8 s at 19 200 triangles); Density and Edge Length both shown (length wins, unsaid) |
| Reduce | MODIFY pin | Minor gaps | P3 | raw option names (`face_count`); runs on the UI thread |
| Smooth | MODIFY pin | OK | P3 | |
| Convert Mesh | MODIFY pin | Major gaps | P1 | synchronous, Auto Surface 4 000 patches on a 1 728-triangle sphere took ~200 s (no cancel); default method useless on organic meshes; Hybrid needs face groups first and says "no analytic faces" |
| Direct Edit, Plane Cut, Shell, Combine, Reverse Normal, Erase And Fill, Mesh Align, Texture Extrude, Separate | MODIFY menu | Not wired | P1 (Erase And Fill), P2 (Plane Cut, Combine, Separate, Reverse Normal), P3 (rest) | nine greyed rows |
| Move/Copy, Scale, Delete, Material, Appearance, Parameters, Compute All | MODIFY menu | OK (shared) | | |
| Mesh Info | INSPECT pin | Minor gaps | P3 | status bar + Messages panel only |
| Deviation Analysis | INSPECT pin | Minor gaps | P2 | Reference shown as a raw id ("1:0") and fixed; enabled with no mesh (waits for one) |
| Display Mesh Face Groups | INSPECT menu | OK | P3 | toggle with status |

## Cross-cutting findings

### X1. Edit Feature loses the selection rows (SURFACE) | P1 | M | UI-only

`Dialog::feature_edit` builds its native selection rows from
`selector::selectors_for` (`crates/cad-app/src/selector.rs:169-194`), which
returns rows only for Blend, FaceEdit, Ruled, Extend, Untrim, Delete Face
and Offset Plane; every `FeatureKind::Surface(..)` falls to `_ => vec![]`,
and Trim / Fill return `vec![]`: 12 of the 15 features (10 `SurfaceFeature`
kinds plus Trim and Fill). The tool-run rows (`ToolRun`) exist only while
the dialog that made the feature is open. Observed (probe p04, timeline
double-click path, after OK; Thicken and Stitch are from the code only,
their probe runs failed on the test geometry):

| Feature | Dialog the first time | Edit Feature later |
|---|---|---|
| Extrude | Profiles: Sketch3, Distance, Direction | Distance, Direction |
| Revolve | Profile, Angle, Axis point, Axis direction | Angle, Axis point, Axis direction |
| Sweep | Profile, Path, Orientation, Twist, End scale | Orientation, Twist, End scale |
| Loft | Profiles: 2 sketches, Solid | Solid |
| Patch, Fill, Unstitch, Reverse Normal | one row | "No editable parameters" |
| Offset | Faces / Body, Distance | Distance |
| Trim | Surface, Trimming Tool, Keep Other Side | Keep Other Side |
| Ruled, Extend, Untrim | rows | rows kept (they have native selectors) |

So to move an Offset to other faces, swap a Loft section or change which
bodies a Thicken takes, the user deletes the feature and starts again. In
the spec Edit Feature reopens the full dialog. `feature.edit` already accepts
these ids (audit-surface fix 14), so this is a UI table, not kernel work.
Fix: give `selectors_for` arms (or keep a `ToolSpec` per feature kind) for
the Surface features, reusing `tool_dialog::table::spec`.

### X2. Handles on the canvas (SURFACE) | P2 | S each | UI-only

`feature_handles` (`crates/cad-api/src/commands/handles.rs:231-279`) has
arms for Extrude (solid), Revolve (solid), Blend, FaceEdit, Offset Plane,
Hole, Transform and `SurfaceFeature::Thicken` only. Measured: `handles: NONE`
for surface Extrude, Revolve, Sweep, Loft, Offset, Ruled, Extend, Trim (p02);
`thickness` for Thicken. The solid Extrude and Revolve have an arrow / arc
and the surface ones are the same dialog fields, so adding
`SurfaceFeature::Extrude { distance }` (arrow along the sketch normal),
`Revolve { angle }` (arc), `Offset { distance }` (arrow on the face normal)
and `SurfaceEditKind::Ruled / Extend { distance }` is a few lines each.

### X3. FORM option dialogs are raw command forms | P1 | L

Every FORM CREATE shape and every MODIFY / SYMMETRY tool with options runs
`form::open_options` (`crates/cad-app/src/form.rs:820-901`) and opens
`Dialog::CommandForm` (`crates/cad-app/src/dialogs.rs:2273-2364`), the
generic parameter form of the command palette. What that gives the user
(probes p21 to p25, PNGs `form_create_box`, `form_modify_insert_edge`):

- Rows are the API parameter names with hint text: Box shows `form`, `plane`,
  `center`, `new` (prefilled `true`), `size`, `faces_x`, `faces_y`, `faces_z`,
  `symmetry`, under a description in API speak ("A box cage 'size' [x, y, z]
  about the plane's origin (or 'center') with 'faces_x', ..."). Insert Edge
  shows `form` = 1, `body` = 0, `edges*` = `0-1`, `position`, `other_side`.
- No preview at all. The command runs on OK (`dialogs.rs:2351`). In the
  spec Box, Insert Edge, Bevel, Bridge, Pull... all preview while the value
  changes.
- No placement: shapes are centred on the origin of a typed `plane` / `center`;
  there is no click on a plane and no dragging of the sizes.
- The picks are copied in when the window opens and never again: shift-click
  a third vertex with Weld Vertices open and the selection is
  `{Vertex(1), Vertex(2)}` while the window's `vertices` still says `1` (p25).
- The window opens at egui's default position (top left), over the browser
  and the ribbon panels it came from (PNGs `form_create_box`,
  `form_edit_window`); the uniform tool dialog opens top right below the view
  cube (`tool_dialog::dialog_corner`).
- Face and Circular / Mirror take typed numbers and names: `x, y, z; x, y, z;
  ...`, `YZ`, `origin`, `axis`.

`design-workspace.md` 10.2 already lists this row as PARTIAL. The engine side
is ready: all parameters exist and the commands take 2 400-face forms in
10-60 ms (p29), so previews would be affordable. Fix: move FORM tools into
the uniform tool dialog table (`tool_dialog/table.rs`) with selection rows
for sketches / target bodies, Select rows for the cage picks, and the
dialog placed with `dialog_corner`; for primitives a plane pick plus handles.

### X4. FORM editing: no manipulator, no selection modes | P1 | L

`form::interact` (`form.rs:491-608`) handles a click (pick nearest vertex,
then edge, then face, Shift toggles) and a drag that starts on a pick (moves
the picks in the view plane through the anchor). Measured on a 2 x 2 x 2 box
(p26): a window drag over the form leaves the cage selection empty (it
selects the Form body instead), Ctrl+A selects nothing in the cage, a
double-click on an edge selects that edge only (no loop), Alt-drag from a
vertex changes nothing (the app uses Alt-drag to orbit; spec wants extrude).
The Edit Form window (`form.rs:951-1097`) gives Move X/Y/Z, Rotate with an
axis button, Scale, Extrude and Apply, with no axis or plane handles. A
vertex cannot be moved along one axis except by typing. The spec: triad with
axis arrows, plane squares and rotation rings, soft selection, loop / ring
double-clicks, window / freeform / paint selection in FORM, Alt-drag extrude.
The FORM tab also has no SELECT panel (`form_ribbon`, `ui_design.rs:2344-2379`:
CREATE, MODIFY, SYMMETRY, UTILITIES, CONSTRUCT, INSPECT, FINISH FORM), though
`design-workspace.md` section 6 lists SELECT (and INSERT).

### X5. SYMMETRY and UTILITIES are empty-looking panels | P2 | S | UI-only

`FORM_SYMMETRY_PINNED` and `FORM_UTILITIES_PINNED` are empty
(`ui_design.rs:2340-2341`, `big` = 0). PNG `form_ribbon_empty`: the two
groups are a lone "⋮" button and a title with a chevron. Display Mode (the
tool used constantly while shaping, and the one with Ctrl+1/2/3) and
Mirror - Internal (the first SYMMETRY button) are two clicks deep.
Display Mode is one entry that cycles Frame -> Smooth -> Box
(`form::set_display(.., None)`, `form.rs:695`), not three choices.

### X6. Error messages that contradict the screen | P3 | S

A failed preview inside a waiting tool dialog is rolled back (features+0
after the failure, Esc leaves the timeline unchanged), but the red text says
"(feature 8 kept in the timeline; edit or delete it)" (seen for Stitch, Trim,
Thicken, Convert Mesh). The suffix is added by `cad-api`'s `finish_feature`
(`commands.rs:8769`), where it is true (MCP keeps the failed feature); the
desktop dialog shows it unchanged. Stitch failures are prefixed "invalid
profile". Probes p02, p05, p06, p08. Fix: rewrite the message where the tool
dialog shows it, and name Stitch's reason ("no surfaces share an edge within
0.01 mm: raise Tolerance").

### X7. Long mesh work runs on the UI thread | P1 | M

Every field change in a mesh dialog re-runs the command synchronously
(`tool_dialog::rerun`, on `lost_focus`). Command times, dev build on the busy
machine (`opt-level 1`, ~35 rustc running): Reduce 0.34 s, Smooth 0.45 s,
Remesh 1.8 s, Convert Subdivision 2.3 s, Patches 8.4 s at 19 200 triangles;
Auto Surface (4 000 patches, the dialog's default) 203 s on 1 728 triangles,
193 s on 6 912, 189 s on 19 200, 143 s on the noisy blob, 33 s on the
filleted cylinder. audit-mesh measured Auto Surface of 101 568 triangles at
4 s in a release build; the ratio is explained by profile and load, but the
shape of the problem is not: there is no progress, no cancel, and Esc is not
read while the frame is blocked (spec MTC-07 is open). The Convert Mesh
dialog offers Auto Surface as the sixth entry of the Method combo, one
click from a frozen application. Fix: run mesh features on a worker with a
cancel (`rayon` scope or a thread + channel), or at minimum scale the default
patch count with the triangle count and ask before an Auto Surface run.

---

## SURFACE tab, tool by tool

Common to all 15 (probes p02, p04, p05): button enabled with an empty
document; with nothing selected the dialog opens at once in `Pending` with
Select rows and a status line saying what to select ("Extrude: select the
sketch whose curves to extrude"); with the right selection the feature is
made at once as a preview ("live preview" in the footer) and is `FeatureEdit`
with the tool's rows (`tool: Some`), OK keeps one undo step, Cancel or Esc
removes it and restores the selection (`status 'Cancelled'`, features back to
13 in every case). No shortcut keys exist for any SURFACE tool
(`keymap::DEFAULTS` has none); the palette (Space) finds each by its
name once the document has what it needs (it lists `model.extrude` first
for "Extrude": the palette is tab-agnostic). The ribbon shows Sketch,
Extrude, Revolve as large buttons and Sweep, Loft, Patch, Offset as small
icons with no caption (PNG `crop_surface_ribbon`); the others are in the
menus.

### Extrude (`surface.extrude`), CREATE pin | Minor gaps | P2

- Dialog: Profiles (a sketch), Distance, then after the first run Direction
  (normal / reverse / symmetric) (`table.rs:663`, `dialogs.rs:738`).
- Selecting by clicking a circle's curve in the viewport works (p05: "Profiles:
  Sketch2"); an open L polyline extruded 10 symmetric gives a valid 2-face sheet
  of area 350 (p06).
- Missing against the spec: Two Sides (distinct distances), Taper Angle, extents
  (To Object, All), starting plane / offset; a single curve of a sketch
  (`curves` param exists, UI-only, P2 S); no canvas arrow (X2).
- `E` on the SURFACE tab: with an open sketch selected it runs the SOLID Extrude
  and the dialog shows "Extrude2 failed: the sketch has no closed profiles"
  (p28). In the spec the one Extrude command makes a surface from open curves.
  Fix (P2, S): on the SURFACE tab bind `E` to `surface.extrude`, or let the
  solid dialog fall back to a surface for open profiles.
- Edit later: Distance and Direction only (X1).

### Revolve (`surface.revolve`), CREATE pin | Major gaps | P1

- Dialog: Profile (sketch), then Angle, "Axis point" (`0mm, 0mm`) and "Axis
  direction" (`0, 1`) as free text boxes in sketch coordinates
  (`dialogs.rs:752-773`). The axis defaults to the sketch's only centerline,
  else its Y axis, and the dialog never says which (the vase profile revolved
  about world Y with no message, p06).
- Missing: pick the axis (sketch line, edge, construction axis), a canvas arc
  for the angle (X2), Full / Angle / To types. Not UI-only: the command takes
  `axis_origin` / `axis_dir` only. P1, M.
- Result: vase (3 segments) valid, area 2 127.3 vs analytic 2 128.7.

### Sweep (`surface.sweep`), CREATE pin | Minor gaps | P2

- Dialog: Profile, Path (sketches), Orientation, Twist angle, End scale
  (`table.rs:240`). Runs in 0.5 ms; sheet area 125.6 for r 1 along 20 (right).
- Missing: guide rail, path from body edges, taper, distance, chain selection
  (`curves` UI-only); no handles; Edit later loses Profile / Path (X1).

### Loft (`surface.loft`), CREATE pin | Major gaps | P1

- Dialog: Profiles (min 2 sketches, click order), one checkbox "Solid (cap the
  ends)" (`dialogs.rs:774`). Clicking two circles in the viewport fills it and
  runs (p05); area 157.8 for r 3 to r 2 over 10 (right).
- Order cannot be changed (no drag or move buttons); only whole sketches, not
  face edges or points; no rails, centerline, closed loft, tangent / smooth end
  conditions.
- Effectiveness (p06c, p07, p08): sections with different curve counts are
  "resampled into one smooth curve" (`cad-model/src/surface.rs:385-398`).
  Rectangle 20 x 20 to circle r 6: one face whose rectangle end is a B-spline
  that passes through the corners but strays up to 0.104 mm from the sides;
  Patch of the rectangle and of the circle plus Stitch fails at tolerance 0.01,
  0.1, 1 and 5 ("no edges meet"): the user cannot close that loft into a solid
  except by ticking Solid (which works: valid solid, 3 faces). Circle to circle
  and rectangle to rectangle stitch fine (solids 6 150.5 and 7 840 mm3).
  The spec makes rectangle to circle with the rectangle's sharp edges.
- Edit later: only the Solid box (X1).

### Ruled (`surface.ruled`), CREATE menu | Minor gaps | P2

- Dialog: Edges, Distance, then Type (normal / tangent). The Direction type
  appears only when the feature already has a direction
  (`dialogs.rs:692-705`), so the UI cannot choose it though the command takes a
  `direction` (UI-only, needs a pick field, M). Strip on the plate's edge:
  area 50 (right).
- No angle, corner type, handle (X2).

### Patch (`surface.patch`), CREATE pin | Major gaps | P1

- Dialog: one row, Boundary (a sketch), nothing else; after the run the dialog
  says "No editable parameters" (`dialogs.rs:3692`).
- Patching a sketch of a rectangle with a circle inside makes two bodies: the
  plate with a hole (56.9) and the disc in it (3.1) (p02). The command has
  `profiles` to choose which; the dialog has no profile pick (UI-only, P2 S).
- The specified Patch takes boundary edges of existing faces and sketch curves, with
  G0 / G1 / G2 continuity and interior rails. Here: planar closed sketch profiles
  only. This is the commonest way to close a hole between faces. P1, L.

### Offset (`surface.offset`), CREATE pin | Minor gaps | P2

- Dialog: Faces, Body ("or select a body"), Distance. A click on a solid's face
  fills Faces and runs (p05). Two rows for one idea; Distance sign flips side,
  no Flip toggle or Tangent chain option; no handle (X2); Edit later: Distance
  only (X1).

### Fill (`surface.fill`), CREATE menu | Minor gaps | P2

- Dialog: Surface; no values ("No editable parameters"). On the open 10 x 6 x 4
  tube it makes the solid of 240 mm3 (right). Flat openings only; not what
  the spec calls Fill (blend / tangent), which the Patch gap covers.

### Thicken (`surface.thicken`), CREATE menu | Major gaps | P1

- Dialog: "Faces" (it holds a surface body, label from the spec), Thickness,
  Symmetric after the first run; the only SURFACE tool with a handle (white
  arrow on the sheet, PNG `surface_thicken_after_click`). A flat plate with a
  hole thickens 1 mm to a valid solid with live preview (p05).
- Fails where it is used most (p06, p04): the vase (revolved open profile of 3
  segments) and a folded sheet (L polyline extruded) both end with the red text
  "Thicken1 failed: unsupported: thicken of faces meeting at sharp edges"
  (`cad-model/src/surface.rs:1111-1135`); so does an extruded rectangle
  (a tube). Offset on the same fold works. The spec thickens them and mitres the
  corners. P1, L (kernel).
- No Direction (one side / symmetric / other side) beyond a negative number and
  the Symmetric box, no Operation (new body / join).

### Trim (`surface.trim`), MODIFY pin | Major gaps | P1

- Dialog: Surface, Trimming Tool, Keep Other Side. The tool takes a plane, a
  planar face or a solid; a click in the viewport takes the origin / construction
  plane under the pointer before the body (`tool_dialog.rs:1239-1243`: p05 took
  "XZ Plane" for a click on a box standing at the origin; with the box away from
  the origin planes the click would take the box).
- A cone trimmed by an offset plane at y = 5 keeps 368.2 (analytic 368.4,
  right, 36 ms).
- The spec trims with curves, surfaces and sketches and lets you click the pieces
  to remove; here a checkbox picks the side. P1, L.
- A plane that misses the sheet gives "the plane does not cross the faces" in
  red, clear.

### Extend (`surface.extend`), MODIFY pin | Minor gaps | P2

- Dialog: Edges, Distance, Extend Type (tangent / perpendicular). On the cone's
  top ring the strip adds 392.4 (expected 392.4). No natural extension, no
  handle (X2). A seam edge picked by mistake says "extend boundary edges (used
  by one face)".

### Stitch (`surface.stitch`), MODIFY pin | Major gaps | P1

- The waiting dialog has only the Stitch Surfaces row
  (`table.rs:766-778`, no `.value(..)`); Tolerance appears only after a run
  that worked (`dialogs.rs:828`). Two plates 0.05 mm apart (p08): the dialog
  stays open with the red text "Stitch1 failed: invalid profile: no edges meet
  within the stitch tolerance (feature 13 kept in the timeline; edit or delete
  it)", OK is off, and there is no field to raise the tolerance; with
  `tolerance` 0.1 the command succeeds. UI-only, P1, S: add the value with a
  default of 0.01 mm. Also X6.
- Edit later: Tolerance only (X1). The spec shows the gaps and has a Stitch body
  / merge option.

### Unstitch (`surface.unstitch`), MODIFY pin | Minor gaps | P3

- Dialog: "Faces/Bodies" (takes bodies); a box unstitches to six sheets. Whole
  bodies only; the label promises faces.

### Reverse Normal (`surface.reverse_normal`), MODIFY pin | Minor gaps | P3

- Dialog: Surface Bodies; flips whole bodies; "No editable parameters".
  The spec shows the normal arrows on the canvas to choose faces [unverified here
  because the viewport is not drawn headless].

### Untrim (`surface.untrim`), MODIFY menu | Minor gaps | P3

- Dialog: Faces and Surface rows ("or"), no values; inner loops only. Edit later
  shows "Faces: Select" empty when the feature was made from a body.

### Shared MODIFY entries on a sheet | OK

Probe p30 with a sheet's face selected: Delete (waits, "select what to
delete; OK runs it"), Press Pull and Offset Face (dialog opens, status says the
face is on a surface body and points to SURFACE > Offset or Thicken), Fillet
and Chamfer (waits for edges), Scale and Move/Copy (preview made). Each leaves
the timeline unchanged on Esc.

---

## FORM, tool by tool

Common (probes p20 to p29): Create Form (`form::enter`) swaps the ribbon for
the FORM tab with Finish Form highlighted and the status "FORM: create a shape
(Box, Plane, ...)"; the tab shows CREATE, MODIFY, SYMMETRY, UTILITIES,
CONSTRUCT, INSPECT, FINISH FORM. Before a shape exists every MODIFY entry is
enabled but answers in the status bar "<Tool>: create a form shape first" and
the spacebar search lists none of them (the `Context::Form` appears with the
first Form feature); the four SYMMETRY dialog tools open a command window
anyway although there is no form yet (running them was not tried; the status
line still shows the previous tool's message). Only shortcuts: Ctrl+1 / 2 /
3 (display). Box with 3 x 3 x 3 faces is 1.8 ms as a command.

### Create Form | Minor gaps | P2

Reached through CREATE > Create Form on the SOLID or SURFACE tab, never pinned
(`SOLID_CREATE_PINNED`, `SURFACE_CREATE_PINNED`); a user who works in FORM
every day takes two clicks to enter. Tooltip: "open the FORM environment to
shape a smooth body from a control cage". Finish Form returns to the tab it
came from; the result is one `Form1` feature and a valid solid body.

### Box, Plane, Cylinder, Sphere, Torus, Quadball | Major gaps | P1

X3. Box's window is the best case (9 rows); Cylinder has 10 (`capped` as
`true / false` text), Torus `major_diameter`, `minor_diameter`, `faces_tube`.
Defaults work: OK on the blank Box makes a 26-vertex, 24-face valid solid (20
mm) at the origin. Sizes and counts typed: "size 30, 30, 20, faces_x 3, ..." gave
a 44-vertex cage. Missing against the spec: plane pick, click-and-drag sizing,
2-Point / One Side placement, more than one symmetry plane, preview.
Spec FM-24 only requires that the entries run from the ribbon; they do.

### Pipe, Extrude, Revolve, Sweep, Loft | Major gaps | P1

X3. The selected sketches go into `sketch`, `path`, `sections` as ids (that is
the best part: prefilled), but the user cannot click a sketch in the viewport
while the window is open and sees no preview.

### Face | Broken or unusable | P1

`points*` is one text box: `x, y, z; x, y, z; ...`. The specified Face is clicking
points on the canvas (with snaps to existing vertices). Typing four
coordinates is possible and works, not a modelling workflow. P1, L.

### Edit Form | Major gaps | P1

X4. Pinned (big) button; with nothing picked it says "Edit Form: pick vertices,
edges or faces of the form first". The window (PNG `form_edit_window`) opens
top left over the ribbon's own MODIFY panel. The Apply of a 16-vertex move
works as one undo step.

### Insert Edge, Insert Point | Major gaps | P1

Window with `form`, `body`, `edges*` (prefilled `0-1`), `position`
(`Where across (default 0.5)`), `other_side`. No preview, no Exact mode (the
command has Simple only). Insert Edge is pinned.

### Subdivide | Minor gaps | P2

Window with `faces` (prefilled), `mode` (`exact | simple`), `levels`. Exact is
the default and keeps the shape; a 54-face cage in 1.8 ms at the command, a
2 400-face one in 46 ms (the 42-face box of p27 became 168 faces). No preview;
faces typed.

### Merge Edge, Weld Vertices | Minor gaps | P2

Vertices prefilled from the picks as `6, 7, 8, 13` (pairs), `mode`, `tolerance`.
No preview; no Follow Curve.

### Bridge | Major gaps | P1

The command needs `vertices*` (a vertex on each opening). With an edge picked
the field stays blank and OK stays off (the pick is an edge, `open_options`
copies vertices only, `form.rs:864-867`); the specified Bridge takes two edge sets.
UI-only, S: derive the vertices from picked edges.

### Fill Hole, Erase And Fill, UnWeld Edges | OK | P3

Direct tools (`form::DIRECT`): run at once with a status line ("Erase And Fill
done"). Fill Hole with an interior edge of a closed box: "invalid parameter:
pick a vertex on an open edge" (accurate but reads as API text); the spec has
Reduced Star and Collapse modes, absent.

### Crease, UnCrease | OK | P3

Run at once; one undo step; no weight option.

### Bevel Edge, Slide Edge | Minor gaps | P2

`position` (0.05..0.45) and `amount` typed; no preview, no segments.

### Pull, Match | Major gaps | P1

`target*` prefilled with the selected body; `pull_type` typed
(`control_points | surface_points`). Match is by position only. No preview of
what moves where.

### Flatten, Interpolate, Thicken (Form), Make Uniform | Minor gaps | P2

One typed value or mode each (`plane`, `mode`, `thickness`, `iterations`).
Thicken's description reads "An open form made closed: an offset copy
'thickness' against its normals ...".

### Freeze, UnFreeze, Delete | OK | P3

Direct; "Delete (Form) done". Deleting an edge removes its faces (open issue in
audit-form).

### Mirror / Circular - Internal and Duplicate | Minor gaps | P2

The window opens with `plane` = `YZ` for the mirrors, `origin` / `axis` / `count`
typed for the circulars. Plane or axis cannot be picked. Mirror Internal on a
54-face form took 2.3 ms (2 400 faces: 59 ms); the combined flow (Box, move
16 vertices, Crease, Mirror, Subdivide, Finish) ended in a valid solid of 168
faces and one `Form1` feature (p27).

### Clear Symmetry, Isolate Symmetry | OK | P3

Direct. Isolate removes the whole body's symmetry (open issue).

### Display Mode, Enable Better Performance | Minor gaps | P2

X5. The status bar names the mode ("Display Mode: Smooth Display"); the menu
entry only cycles (no list of the three), and with no shape it still switches
the mode.

### Repair Body, Convert | OK | P3

Direct, with a note ("Repair Body: 0 faces repaired", "Convert: the form's
bodies are in a Base Feature"). Convert with nothing to convert: "Convert:
select a mesh body (or edit a form)".

### Timeline and re-entry | OK

Double-click / Edit Feature on the Form feature re-enters FORM on it
(`form::edit_feature`); Esc closes the Edit Form window, cancels a drag, then
clears the picks.

---

## MESH tab, tool by tool

Common (probes p10 to p15): with an empty document only Insert Mesh is enabled
of the mesh entries (plus shared ones); Face Groups, Remesh, Reduce, Smooth,
Convert Mesh and Mesh Info are greyed "(needs a mesh body)" (PNG `mesh_empty`).
Deviation Analysis and Display Mesh Face Groups stay enabled: Deviation opens a
waiting dialog "select the mesh to measure from" (even with only a solid in the
document). With a mesh the six mesh commands appear in the spacebar search at
rank 1. Tools open the uniform dialog with the mesh selected into "Mesh body"
and a live preview; Esc cancels each (checked). Edit Feature later shows the
same fields with the Mesh body combo. The MODIFY menu lists 20 rows of which
nine are greyed (PNG `crop_mesh_modify_menu_open`); the tab has no keys.

### Insert Mesh | Minor gaps | P2

`AppAction::InsertMesh` -> `insert_mesh_dialog` (`app.rs:1718-1733`): an `rfd`
chooser (STL / OBJ / 3MF) then `io.import` at once and Fit. In tests the chooser
reports "Insert Mesh: file dialogs are off in this session". There is no step
that asks for the unit (STL has none) or placement; `io.import` has only
`path` and `as_solid`. An STL in inches arrives as millimetres, 25.4 times too
small. Missing: a dialog step that asks for the unit type and lets you move /
rotate the mesh before accepting. Also reachable from INSERT.

### Tessellate, Create Mesh Section Sketch | Not wired | P2, P3

Greyed, "(not available yet)". Tessellate is how a solid goes to a mesh for the
mesh tools (and for printing); Lattice / Texture results are mesh bodies the
other agent is moving here and no tool can make a mesh from a body.

### Repair, Erase And Fill | Not wired | P1

The kernel has hole filling (`cad-mesh`), no command. Effect on the user:
Convert Mesh of an open sphere (7 triangles missing) with Subdivision, Patches or
Auto Surface fails in the dialog with "organic conversion needs a closed mesh
(fill its holes first)" (`cad-model/src/organic.rs:105`) and no tool does it
(p12, p14). Faceted, Prismatic and Hybrid accept it with a warning "the mesh is
not closed: the result is a surface body".

### Generate Face Groups | Minor gaps | P2

Dialog: Mesh body, Method (a combo with one entry, `fast`), Angle Threshold 20
deg, Minimum Face Group Size 0.1 %, "1 face group" live. Accurate / By curvature
and group editing are open. Effect on Hybrid: on a filleted cylinder (64-sided,
r 10, 20 high) Hybrid with no groups says "no analytic faces", with 8 degree
groups (15 groups) it builds 206 faces from 14 spherical faces plus the rest.
Nothing in the Convert Mesh dialog says to generate groups first.

### Remesh | Minor gaps | P2

Fields: Mesh body, Type, Density 0.5 (0-1), Edge Length (blank), Preserve Sharp
Edges; the live line says "remeshed 1728 to 1838 triangles, edges about 1.3623
mm". Density and Edge Length are both shown and the length wins when given
(the dialog does not say). No Shape Preservation. UI thread: 76 ms at 1 728
triangles, 1.1 s at 6 912, 1.8 s at 19 200 (X7).

### Reduce | Minor gaps | P3

Fields: Type (`face_count` / `proportion` / `tolerance`), Face Count 864,
Remesh Type, Preserve Sharp Edges, Preserve Boundaries; "reduced 1728 to 864
triangles (50 %)" live. Option names show as raw keys. 0.34 s at 19 200.

### Smooth | OK | P3

Smoothness 0.5 (0-1), two checkboxes, "smoothed 15 steps, vertices moved up to
0.3992 mm". 23 ms at 1 728, 0.45 s at 19 200.

### Convert Mesh | Major gaps | P1

- Dialog: Mesh body, Method (prismatic default, hybrid, faceted, subdivision,
  patches, auto_surface), Patches and Control Points per Side after choosing
  an organic method; live messages (planar face counts, deviation line). No
  Operation (Parametric / Base Feature), no tolerance, no face-group choice.
- Default `prismatic` on an organic mesh: "0 planar faces, 1728 faces left as
  triangles" (a faceted copy).
- Timings (dev build, busy machine): faceted 10 ms to 0.22 s, prismatic 0.04 to
  0.75 s, hybrid 0.07 to 3.0 s, subdivision 0.2 to 2.3 s, patches 1.3 s to 28.7 s,
  auto_surface 33 s (filleted cylinder) to 203 s (X7). Fit quality is good on
  the spheres (max 0.0001 to 0.01 mm) and worse on the others with the cheap
  methods: Subdivision on the noisy blob 1.09 mm max (97.7 % within the
  tolerance), on the filleted cylinder 1.99 mm max (87.2 % within).
- Open mesh: see Repair.
- Edit later: Method combo, Patches, Control Points; a method change re-runs
  on the UI thread.

### Mesh Info | Minor gaps | P3

No dialog: the status bar and the Messages panel get "sphere12: 1728 triangles,
866 vertices, area 1251.467 mm2, volume 4153.597 mm3, closed, 0 face groups".
With no mesh the command says "Insert a mesh first (Mesh > Insert Mesh)" but the
button is already disabled, so only the palette reaches that text.

### Deviation Analysis | Minor gaps | P2

Dialog (PNG `mesh_deviation`): Bodies (the mesh, covering itself by default),
`Reference 1:0` as plain text (cannot be changed, shown as an id), Tolerance
slider (0.03464 mm) and Opacity (100 %). The analysis exists before OK (the
Analysis folder showed Deviation1 and Deviation2 after two clicks of the probe;
Cancel was not probed). With only the mesh selected, the reference and the
covered body are the same mesh (the spec says the reference itself is not
coloured), so the user has to select the converted body first. The command has
`reference`; a body picker in the dialog is UI-only.

### Display Mesh Face Groups | OK | P3

Toggle with status "Display Mesh Face Groups: off".

### Combine Face Groups, Direct Edit, Plane Cut, Shell, Combine, Reverse Normal, Mesh Align, Texture Extrude, Separate | Not wired

Greyed "(not available yet)". Ranking for Janelle: Plane Cut (P2, trim a scan
or a print), Combine (P2, boolean of meshes; booleans refuse mesh bodies today),
Separate (P2, the pieces of a scan), Reverse Normal (P2, inside-out STL), Shell
and Texture Extrude (P3; Texture Extrude is the other agent's), Direct Edit /
Mesh Align / Combine Face Groups (P3).

---

## Fix first (ranked)

1. **Thicken of sharp-edged sheets** (SURFACE Thicken): revolve a profile then
   thicken is the textbook surface workflow and fails with "faces meeting at
   sharp edges" on the vase, the folded sheet and any extruded rectangle.
   P1, L (kernel: mitre corners like Offset does).
2. **Stitch Tolerance field + honest failure text**: add the value to the
   waiting dialog and drop "(feature N kept in the timeline)". P1, S, UI-only.
3. **Edit Feature keeps the selection rows** for the 12 SURFACE features
   (X1). P1, M, UI-only.
4. **FORM option dialogs into the uniform tool dialog** (X3): selection rows
   for sketches / target bodies, cage picks following the viewport, a preview,
   placed top right; shapes placed with a plane pick. P1, L.
5. **FORM manipulator and selection modes** (X4): triad (axis / plane /
   rotation), box / loop selection, SELECT panel, Alt-drag extrude. P1, L.
6. **MESH Repair and Erase And Fill** (fill holes), so open scans convert and
   so the "fill its holes first" error has an action. P1, M (hole filling exists
   in `cad-mesh`).
7. **Mesh features off the UI thread, with cancel** and a sane default patch
   count; Auto Surface behind a warning (X7). P1, M.
8. **Revolve axis pick** (and say which axis is used). P1, M.
9. **Loft**: keep the sharp rectangle when counts differ (match corners to
   arcs), accept edges, order and rails; drop the Solid box from the surface
   tool. P1, L. Short term: make Stitch accept the one-curve loft ends (P2, M).
10. **Patch by edges** (and a profile pick for sketch patches, UI-only S). P1, L.

Then the cheap P2s: handles for surface Extrude / Revolve / Offset / Ruled /
Extend (X2, S each), FORM SYMMETRY / UTILITIES pinned buttons (X5, S), `E` on
the SURFACE tab (S), Bridge from picked edges (S), Ruled Direction type (M),
Deviation Reference choice (S), Insert Mesh unit prompt (S-M), pin Create Form,
FORM dialogs opening top right (S), raw option names in the mesh combos (S).
