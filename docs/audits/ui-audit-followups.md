# UI audit 2026-10-13: follow-up list

On 2026-10-13, four headless UI audits looked at every ribbon tool from the user's seat:
- [ui-audit-solid-create.md](ui-audit-solid-create.md)
- [ui-audit-solid-modify.md](ui-audit-solid-modify.md)
- [ui-audit-surface-form-mesh.md](ui-audit-surface-form-mesh.md)
- [ui-audit-sketch-utilities-sim.md](ui-audit-sketch-utilities-sim.md)

Their findings were grouped into five groups, A to E.

**Group A is done** (PR #37):
- A1: in Fillet/Chamfer, a click reaches edges hidden behind a face. This is intended behaviour, not a defect (Janelle, 2026-10-13).
- A2: windows open at the top right of the viewport, and Esc closes them.
- A3: no dead end after a failed first run.
- A4: readable labels and no broken glyphs.

This page keeps **groups B to E**, the work still open, for planning. Each item names the report sections with the evidence, plus a rough size: S is hours, M is a day or so, L is several days.

## B. Medium fixes with broad effect

**B1. Edit Feature keeps the selection rows of its create dialog (M, UI only).**
- `crate::selector::selectors_for` (`selector.rs`) gives native rows only to Fillet/Chamfer, face edits, surface edits and Offset Plane.
- The edit dialog of every other tool shows only its numbers, so what the feature acts on can't be re-picked:
  - Sweep, Loft, Pipe, Hole, Thread
  - the patterns, Mirror, Thicken, Boundary Fill, Canvas, Decal
  - the joints and the construction tools
  - Move, Scale, Align, Split Body, Deform
  - 12 of the 15 surface features
- Evidence: solid-create finding 4, solid-modify finding 4, surface-form-mesh finding 3.

**B2. Every option is there before the first pick, and the create and edit dialogs match (M, UI only).**
- These options appear only after a first run:
  - Chamfer Type
  - Shell Direction
  - Draft Pull Direction
  - Scale Point
  - the Move values
  - Fillet's Chord / Radius Points / Transition rows, which also show all at once whatever the type
- Variable radius is typed as `0: 1, 1: 3`.
- Chamfer always shows Distance 2 and Angle.
- Evidence: solid-modify findings 5 and 8.

## C. Long operations freeze the app

Run them as background jobs with progress and Cancel, as Render (#32) and Generative Design (#36) now do.

**C1. Simulation studies (M).**
- Static Stress, Modal, Thermal and Shape Optimization run synchronously in `sim_ui.rs`.
- Modal took 10 s on a 100×10×10 bar and 518 s on an 80×60×6 plate at the default resolution.
- The stress result depends on the mesh (13.7 / 50.2 / 89.3 MPa at 16 / 32 / 64 elements) with no warning.
- Evidence: sketch-utilities-sim findings 1 and 5.

**C2. Mesh and other heavy operations (M).**
- Convert Mesh Auto Surface took about 200 s on small spheres. Remesh runs on the UI thread too.
- Text Emboss takes 31 s per letter; that kernel side is item E4.
- 100 holes from one sketch take 4.3 s per live-preview update.
- Evidence: surface-form-mesh finding 7, solid-create findings 6 and 10.

## D. Specific tools

**D1. Box, Cylinder, Sphere, Torus, Coil, gears and fasteners can't be placed or sized (M).**
- They drop at the world origin with fixed sizes, and a selected face is ignored.
- There is no plane, click placement, dimension or Operation field.
- `feature.edit` of a Cylinder's `base` fails, because `commands.rs` reads `base` as a plane for every kind.
- Evidence: solid-create finding 2.

**D2. Extrude (M).**
- Objects To Cut (`targets`) is missing.
- Operation stays New Body on a sketch drawn on a body face.
- OK stays enabled on an invalid value.
- With nothing selected it re-extrudes the previous, already-used sketch (`app.rs`).
- A stale "Suppress Feature" shows in the status bar.
- Revolve has no axis pick, ignores the sign of its angle, and has no Two Sides.
- Evidence: solid-create findings 3 and 8.

**D3. Lattice deform is unusable (M–L, UI only).**
- It makes a no-op lattice with a drawn cage.
- No control point can be picked or dragged, and the divisions can't be set, although `model.lattice` and `model.lattice_move` support both.
- Evidence: solid-modify finding 1.

**D4. FORM (L).**
- The option tools are raw command windows: no preview, no click-to-place, and picks are copied in once. Face's corners are typed as text.
- Edit Form has no manipulator, and there are no selection modes (window, loop, Alt-drag extrude).
- The SYMMETRY and UTILITIES panels are empty.
- Evidence: surface-form-mesh findings 4 and 5.

**D5. MESH (M).**
- Repair and Erase And Fill are not wired, although `cad-mesh` has hole filling. An open mesh can't be fixed for an organic Convert.
- 13 of the 19 mesh entries are greyed "(not available yet)".
- Insert Mesh has no units or scale step.
- Evidence: surface-form-mesh finding 6.

**D6. Simulation setup and results (M).**
- Thermal with only Heat and Convection fails.
- Shape Optimization's result is hidden inside the opaque source body.
- Results show only von Mises with a min/max legend, with no displacement, deformation or probes.
- Results survive edits, undo and New Document.
- Studies are not stored in the document.
- `optimize.parameters` has no UI.
- Evidence: sketch-utilities-sim findings 3 and 6 to 8.

**D7. Smaller tool gaps (S–M each).**
- **Patterns:** directions typed as vectors; no second direction, extent or Symmetric. Only 7 of 69 CREATE entries have handles.
- **Joints:** Drive Joints and Motion Link are the generic command form, with the joint typed as an id.
- **Sketch ribbon:** 1466 px wide, so Extrude and Finish Sketch fall off screens under 1470 px. The ribbon has no overflow.
- **Combine:** Target/Tool rows duplicate after the first edit. An Intersect with no overlap silently removes the body.
- **Delete:** MODIFY > Delete turns a clicked face into its whole body; the Del key refuses the same face.
- **Press Pull:** ignores a click in a sketch profile, and fails on a fillet round (it should resize the fillet).
- **Analysis:** Section Analysis offers only XY/XZ/YZ. Draft Analysis and Accessibility offer +Z/−Z/+X/+Y with no pick.
- **Surface tools:** Patch takes planar sketch loops only, with no edge boundaries or continuity. Loft has no rails, end conditions or reordering.
- **Windows:** Scripts has no Save. Preferences has three sparse pages. Agent, Compare and Validate are one status line each.
- **Spacebar search:** Window/Freeform/Paint Selection, Priority, Filters, Create Form and Insert Mesh are missing.

## E. Kernel

**E1. Thicken of faces meeting at sharp edges (L).**
- Refused with "unsupported" for a revolved vase, a folded sheet and an extruded tube.
- Code: `cad-model/src/surface.rs`.
- Evidence: surface-form-mesh finding 1.

**E2. Loft quality (M–L).**
- Rectangle to circle is smoothed into one B-spline face that strays 0.104 mm from the rectangle.
- Patching both ends and stitching fails at every tolerance.
- Evidence: surface-form-mesh finding 9.

**E3. Fillets, the "allow and resolve any fillet" program (L).**
- Auto Limit silently rewrote a typed 500 mm to 49.892 mm and left a 0.058 mm³ sliver with no message (solid-modify, "further findings").
- A single edge whose neighbours continue tangentially (Tangent Chain off) is auto-limited and slow; it needs proper fillet ends.
- Resolve Overlaps is slow on many edges.
- Left over from the PR #23 review: seed path dependence and the strip check's tessellation cost.
- A stress corpus of shapes × edges × options, to measure coverage.

**E4. Text Emboss speed (M).**
- The letter "A" takes 31 s in `model.emboss`; plain profiles take 0.2 s.
- Evidence: solid-create finding 6.
