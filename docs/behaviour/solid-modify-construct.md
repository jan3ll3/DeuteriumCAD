# Behaviour specification: SOLID > MODIFY, CONSTRUCT, INSPECT and the Parameters dialog

This is DeuteriumCAD's behaviour specification for the Design workspace
**SOLID** tab panels **MODIFY**, **CONSTRUCT** and **INSPECT**, plus the
**Parameters** dialog (Modify > Change Parameters). It covers where each
tool lives, its shortcut, the dialog fields in order with defaults and
allowed values, selection rules, canvas manipulators and value boxes,
preview, OK/Cancel/Enter/Esc, timeline and browser effects, editing later,
error conditions and how parameters and expressions interact with the tool.
After the tool chapters come a mapping to today's DeuteriumCAD commands and a
numbered set of acceptance statements.

Where the behaviour changed recently (the unified Construction Geometry
dialog, Perpendicular Plane, offsets on most plane methods, plane name
labels on the canvas), the current behaviour is the spec and the earlier
behaviour is noted for reference.

Sibling documents in this folder (written separately): `sketch.md` (sketch
mode) and `solid-create.md` (SOLID > CREATE). Read the shared conventions
in section 0 first; later sections assume them.

Statements marked (to verify) are provisional: settle them before a test
pins them down.

## Table of contents

- [0. Shared conventions](#0-shared-conventions)
  - [0.1 Toolbar layout and menu order](#01-toolbar-layout-and-menu-order)
  - [0.2 Command dialogs](#02-command-dialogs)
  - [0.3 Selection inside commands](#03-selection-inside-commands)
  - [0.4 Value boxes, expressions and inline parameters](#04-value-boxes-expressions-and-inline-parameters)
  - [0.5 Timeline, browser, edit and failure states](#05-timeline-browser-edit-and-failure-states)
  - [0.6 Parametric vs direct modelling](#06-parametric-vs-direct-modelling)
  - [0.7 Default keyboard shortcuts](#07-default-keyboard-shortcuts)
- [1. MODIFY](#1-modify)
  - [1.1 Press Pull](#11-press-pull)
  - [1.2 Fillet (Fillet, Rule Fillet, Full Round Fillet)](#12-fillet-fillet-rule-fillet-full-round-fillet)
  - [1.3 Chamfer](#13-chamfer)
  - [1.4 Shell](#14-shell)
  - [1.5 Draft](#15-draft)
  - [1.6 Scale](#16-scale)
  - [1.7 Combine](#17-combine)
  - [1.8 Offset Face](#18-offset-face)
  - [1.9 Replace Face](#19-replace-face)
  - [1.10 Split Face](#110-split-face)
  - [1.11 Split Body](#111-split-body)
  - [1.12 Silhouette Split](#112-silhouette-split)
  - [1.13 Move/Copy](#113-movecopy)
  - [1.14 Align](#114-align)
  - [1.15 Delete vs Remove](#115-delete-vs-remove)
  - [1.16 Physical Material](#116-physical-material)
  - [1.17 Appearance](#117-appearance)
  - [1.18 Manage Materials](#118-manage-materials)
  - [1.19 Change Parameters (the Parameters dialog)](#119-change-parameters-the-parameters-dialog)
  - [1.20 Compute All](#120-compute-all)
  - [1.21 Convert (summary)](#121-convert-summary)
- [2. CONSTRUCT](#2-construct)
  - [2.0 The unified Construction Geometry dialog](#20-the-unified-construction-geometry-dialog)
  - [2.1 Offset Plane](#21-offset-plane) · [2.2 Plane at Angle](#22-plane-at-angle) · [2.3 Tangent Plane](#23-tangent-plane) · [2.4 Midplane](#24-midplane) · [2.5 Perpendicular Plane (was Plane Tangent to Face at Point)](#25-perpendicular-plane-was-plane-tangent-to-face-at-point) · [2.6 Plane Through Two Edges](#26-plane-through-two-edges) · [2.7 Plane Through Three Points](#27-plane-through-three-points) · [2.8 Plane Along Path](#28-plane-along-path)
  - [2.9 Axis Through Cylinder/Cone/Torus](#29-axis-through-cylinderconetorus) · [2.10 Axis Perpendicular to Face (was Axis Perpendicular at Point and Axis Perpendicular to Face at Point)](#210-axis-perpendicular-to-face-was-axis-perpendicular-at-point-and-axis-perpendicular-to-face-at-point) · [2.11 Axis Through Two Planes](#211-axis-through-two-planes) · [2.12 Axis Through Two Points](#212-axis-through-two-points) · [2.13 Axis Through Edge](#213-axis-through-edge)
  - [2.14 Point at Vertex](#214-point-at-vertex) · [2.15 Point Through Two Edges](#215-point-through-two-edges) · [2.16 Point Through Three Planes](#216-point-through-three-planes) · [2.17 Point at Center of Circle/Sphere/Torus](#217-point-at-center-of-circlespheretorus) · [2.18 Point at Edge and Plane](#218-point-at-edge-and-plane) · [2.19 Point Along Path](#219-point-along-path)
  - [2.20 User Coordinate System (UCS)](#220-user-coordinate-system-ucs)
  - [2.21 Construction geometry in the browser, timeline and canvas](#221-construction-geometry-in-the-browser-timeline-and-canvas)
- [3. INSPECT](#3-inspect)
  - [3.0 Analysis conventions](#30-analysis-conventions)
  - [3.1 Measure](#31-measure) · [3.2 Interference](#32-interference) · [3.3 Curvature Comb Analysis](#33-curvature-comb-analysis) · [3.4 Zebra Analysis](#34-zebra-analysis) · [3.5 Draft Analysis](#35-draft-analysis) · [3.6 Curvature Map Analysis](#36-curvature-map-analysis) · [3.7 Isocurve Analysis](#37-isocurve-analysis) · [3.8 Environment Map Analysis](#38-environment-map-analysis) · [3.9 Accessibility Analysis](#39-accessibility-analysis) · [3.10 Minimum Radius Analysis](#310-minimum-radius-analysis) · [3.11 Section Analysis](#311-section-analysis) · [3.12 Center of Mass](#312-center-of-mass) · [3.13 Display Component Colors (component colour cycling)](#313-display-component-colors-component-colour-cycling) · [3.14 Display Mesh Face Groups](#314-display-mesh-face-groups) · [3.15 Validate](#315-validate)
- [4. DeuteriumCAD mapping](#4-deuteriumcad-mapping)
- [5. Acceptance statements](#5-acceptance-statements)
- [6. Open questions](#6-open-questions)
- [7. SELECT in model mode](#7-select-in-model-mode)
- [8. Canvas manipulators](#8-canvas-manipulators)

---

## 0. Shared conventions

### 0.1 Toolbar layout and menu order

- The Design workspace toolbar has tabs (SOLID, SURFACE, MESH, SHEET METAL,
  PLASTIC, UTILITIES, ...). The SOLID tab's panels run left to right: CREATE,
  MODIFY, ASSEMBLE, CONSTRUCT, INSPECT, INSERT, SELECT (to verify; more
  panels may be added later, but the three covered here are fixed).
- Each panel shows a few pinned icons and a dropdown arrow under its name
  that lists every command in the panel, with the default shortcut
  right-aligned. A command can be pinned to or unpinned from the toolbar
  from the command's three-dot menu, which also offers Change Keyboard
  Shortcut.
- **MODIFY dropdown order:** Press Pull, Fillet, Chamfer, Shell, Draft,
  Scale, Combine, Offset Face, Replace Face, Split Face, Split Body,
  Silhouette Split, Move/Copy, Align, Delete, Remove, Physical Material,
  Appearance, Manage Materials, Change Parameters, Compute All.
  - The order Press Pull ... Silhouette Split, Align is fixed, and Delete
    and Remove belong to MODIFY.
  - The positions of Move/Copy (placed here between Silhouette Split and
    Align), Delete, Remove and the material/parameter group are
    (to verify).
  - Press Pull, Fillet, Chamfer and Shell are the pinned icons.
    (to verify)
- **CONSTRUCT dropdown order:** Offset Plane, Plane at Angle, Tangent Plane,
  Midplane, Perpendicular Plane, Plane Through Two Edges, Plane Through Three
  Points, Plane Along Path, Axis Through Cylinder/Cone/Torus, Axis
  Perpendicular to Face, Axis Through Two Planes, Axis Through Two Points,
  Axis Through Edge, Point at Vertex, Point Through Two Edges, Point Through
  Three Planes, Point at Center of Circle/Sphere/Torus, Point at Edge and
  Plane, Point Along Path, plus User Coordinate System (UCS). (Whether UCS
  sits at the top or the bottom of the dropdown: to verify.)
- **INSPECT dropdown order** (to verify): Measure, Section Analysis,
  Interference, Center of Mass, Curvature Comb Analysis, Curvature Map
  Analysis, Draft Analysis, Environment Map Analysis, Isocurve Analysis,
  Zebra Analysis, Accessibility Analysis, Minimum Radius Analysis, Fastener
  Stack Analysis (assembly/hybrid designs only), Display Component Colors,
  Display Mesh Face Groups, Find Similar Components (an optional add-on). Validate
  also appears in Inspect, in direct modelling only (see 3.15).

### 0.2 Command dialogs

- **Starting a command:** toolbar icon, panel dropdown, default shortcut
  (0.7), the toolbox search (`S`, type the name, Enter), the right-click
  marking menu or the context menu of a selection (for example right-click a
  body > Move/Copy). All but the Move/Copy case are (to verify).
- **Pre-selection:** geometry selected before the command starts fills the
  first selection field that accepts it (edges then `F` starts a fillet on
  those edges; a face then `Q` starts Press Pull on that face). (to verify)
- **Layout:** the dialog floats over the canvas near its right edge, can be
  dragged, and has the command name as its title. Fields stack vertically in
  groups that can be collapsed. At the bottom are an info/help icon, **OK**
  and **Cancel**. (to verify)
- **Selection fields** show a pick-arrow icon and either **Select** (empty;
  required fields are marked) or **N selected** with a clear (×) button. The
  active selection field is highlighted. Clicking another selection field
  makes it active. When a single-pick field is satisfied, focus moves to the
  next selection field by itself. (to verify) Multi-entity fields do
  **not** auto-advance: the user activates the next field (Target Faces in
  Replace Face, Splitting Tool in Split Face).
- **Live preview:** the result is computed and drawn while the dialog is
  open and recomputed on every input change. Removed material and new
  material are drawn with distinct preview colours. (to verify)
- **OK** (or Enter while focus is not in a text field that consumes Enter)
  commits. It creates exactly one timeline feature and one undo step.
  **Cancel** (or Esc) closes the dialog and discards everything the command
  did, including inline parameters it created. (to verify)
- **Marking menu during a command:** right-click shows OK and Cancel among
  the options. (to verify)
- **Repeat:** after a command finishes, the right-click menu offers
  **Repeat <command>** (for example **Repeat Split Face**).
  `Space` also repeats the last command. The default radial ring
  is Repeat, Delete, Press Pull, Undo, Redo, Move/Copy, Hole, Sketch.
  (to verify)
- **Errors in the dialog:** an operation that cannot compute shows a
  warning/error icon and message at the bottom of the dialog and no preview.
  Committing anyway leaves a feature in the timeline marked yellow (warning)
  or red (error); right-click > **Review Warning** shows the message in the
  lower-right corner (0.5). The dialog part is (to verify).

### 0.3 Selection inside commands

- A selection field accepts only the entity types it lists; everything else
  is not highlighted on hover and cannot be picked. That is the in-command
  selection filter. (to verify)
- Clicking an entity that is already in the active field removes it. Ctrl
  (Windows) or Command (macOS) click toggles membership; Shift-click adds.
  (to verify)
- **Changing a selection after editing values:** in the Modify tools (Press
  Pull, Fillet, Chamfer, Shell, Draft, ...), once the preview is on the body,
  hold Ctrl (Windows) or Command (macOS) to change the selection set.
- **Tangent Chain:** a checkbox in Fillet, Chamfer and other edge/face tools,
  **on by default**. Picking one edge also picks every edge connected to it
  with tangent continuity. With it off, each edge is picked alone. If edges
  are later added to an earlier fillet by rolling back the timeline, a later
  Fillet or Chamfer with Tangent Chain on picks up the new tangent-connected
  edges when it recomputes. Shell and Draft also default Tangent Chain to
  on, and Plane/Point Along Path have the checkbox for path chains.
- **Snap points:** Point at Vertex, Plane Through Three Points, Axis Through
  Two Points, Axis Perpendicular to Face and Measure accept snap points:
  vertices, face centres, edge points, edge midpoints, sketch points and,
  on curved faces, tangent points computed as you hover. Ctrl/Command while
  hovering a face locks the snap to that face; Shift hides snap points in
  Measure.
- Canvas selection tools outside commands (for reference): window select
  (`1`), freeform select, paint select (`3`), Select Other by long-press,
  selection filters and priority in the SELECT panel. All but the number
  keys are (to verify).

### 0.4 Value boxes, expressions and inline parameters

- Every numeric field (dialog field or floating canvas value box) accepts a
  number, a number with a unit, an expression, or a parameter name.
  Typing in a compatible field pops up matching parameters to pick.
- A number without a unit takes the design's default unit for that field
  (length: Document Settings > Units, mm by default for metric; angle: deg).
  (to verify)
- Typing `Name = expression` (for example `Width=50`, `Length=Width*2`)
  creates a parameter with that name when the command is committed and adds
  it to Favorites.
- In a parameter text field, the parameter icon toggles between showing the
  expression and its value.
- Avoid commas: in locales with a decimal comma they clash; `;` separates
  function arguments.
- The floating value box next to a manipulator shows the same value as the
  dialog field; editing either updates both. Tab moves between value boxes.
  (to verify)
- Each value of a committed feature becomes a **model parameter** listed
  under its feature in the Parameters dialog (1.19), so it can be edited
  there, referenced by name and favourited.

### 0.5 Timeline, browser, edit and failure states

- Each committed command adds one feature icon to the timeline at the
  marker. Hovering the icon highlights what it affects. (to verify)
  The feature's default name is the command name plus a running number
  (Fillet1, Chamfer2, ...). (to verify)
- **Edit later:** double-click the timeline icon, or right-click the icon or
  its browser node > **Edit Feature**. The command's dialog reopens with the
  stored inputs, the model is shown as it was just before the feature, and
  OK recomputes the feature and everything after it. The "shown as before
  the feature" part is (to verify).
- **Failure states:** a feature that cannot compute shows a yellow
  (warning) or red (error) background in the timeline. Right-click >
  **Review Warning** shows the message in the lower-right corner. Typical
  fixes are double-clicking the feature to edit it, reselecting missing
  geometry, and checking upstream features that were changed, suppressed or
  deleted.
  - A typical lost-reference message: "The edge reference is lost, try
    editing this feature to reselect the lost edge."
  - Each feature carries a health state (Healthy, Warning, Error,
    Suppressed, Rolled back, Unknown) and an error/warning message string.
- **Other timeline actions** (right-click a feature): Rename (type, Enter),
  Suppress/Unsuppress (dependents are suppressed too and drawn dimmed), drag
  to reorder (never before a feature it depends on), Create Group, Find in
  Browser, Create Selection Set.
- Dragging the timeline marker back hides later features; features after
  the marker are not computed. Playing the timeline steps through the
  sequence; Compute All recomputes it (1.20).

### 0.6 Parametric vs direct modelling

- With **Capture Design History** on (parametric), commands add timeline
  features. With it off (direct modelling), there is no timeline and some
  behaviours differ. In particular, Interference can remove overlapping
  volume only in direct modelling (or in Simulation's Simplify), and Validate
  is available only in direct modelling.
- Free Move in Move/Copy is not captured as editable parameters (1.13).
- In direct modelling only Fillet, Chamfer and Hole remain editable (from
  the browser). Extrude, Revolve and Shell can only be dissolved or deleted.

### 0.7 Default keyboard shortcuts

| Key | Command |
|-----|---------|
| `Q` | Press Pull |
| `F` | Fillet |
| `M` | Move/Copy |
| `I` | Measure |
| `A` | Appearance |
| `Ctrl+B` / `Cmd+B` | Compute All |
| `Shift+N` | Display Component Colors (component colour cycling toggle) |
| `Shift+F` | Display Mesh Face Groups |
| `Delete` | Delete |
| `S` | Toolbox / command search |
| `V` | Toggle visibility of the selection |
| `E` | Extrude (CREATE; listed for conflicts) |
| `1` / `3` | Window selection / paint selection |
| `Ctrl+Shift+F` | Full screen |
| `Space` | Repeat the last command |
| `Shift+S` | Scripts and Add-Ins |

Chamfer, Shell, Draft, Scale, Combine, Offset Face, Replace Face, Split
Face, Split Body, Silhouette Split, Align, Physical Material, Manage
Materials, Change Parameters, every Construct command and every Inspect
command except Measure have **no default shortcut**.

---

## 1. MODIFY

General notes for the MODIFY chapter:

- Every geometry tool in this group adds one feature to the timeline when
  committed. Exceptions:
  - Delete adds none, and Remove adds one per object.
  - Compute All and Change Parameters edit or recompute existing features.
  - Physical Material, Appearance and Manage Materials add none.
    (to verify)
- The default numeric values below for radius, distance, thickness and
  angle fields are provisional where marked (to verify). The preview
  appears immediately after the first pick, so each such field starts with
  a non-zero value; several tools reuse the last value entered in the
  session. (to verify)
- Units: length fields use the design's units; a bare number in an angle
  field is degrees.

### 1.1 Press Pull

**Where:** Design > SOLID > MODIFY > Press Pull. **Shortcut:** `Q`. It is
also among the default radial items of the canvas marking menu. (to verify)

**Purpose:** a context tool that resizes faces, bodies, fillets, chamfers,
holes and other geometry. It also creates fillets, extrusions from sketch
profiles and offsets of existing faces.

**Dialog and hand-off:** the command opens a "Press Pull" dialog whose one
field accepts a **sketch profile**, an **edge** or a **face**. The first
pick decides which tool takes over.

| First pick | Dialog that takes over | Feature added to the timeline | Body effect |
|------------|------------------------|-------------------------------|-------------|
| sketch profile | Extrude (full Extrude dialog; see `solid-create.md`) | Extrude | extrudes a new solid body |
| model edge | Fillet (full dialog, 1.2) | Fillet | rounds the edge |
| model face | Offset Face (1.8) | Offset Face | adds or removes volume (positive distance along the outward normal adds material) |

- Existing fillets and chamfers can be resized with Press Pull. Picking a
  fillet or chamfer face changes that blend's size rather than offsetting
  the face. The mechanism (editing the original feature vs adding an Offset
  Face) is (to verify).
- The dialog title changes to the hand-off tool's name. Later picks are
  limited to the type of the first pick. (to verify)
- **Selection:** faces for Offset Face may span bodies and components, but
  not externally referenced components. After the preview appears, hold
  Ctrl/Command to change the selection.
- **Tangent Chain:** clearing Tangent Chain stops tangent geometry from
  being picked with a face. The Offset Face dialog has no such control, and
  tangent curved neighbours offset with the face when geometrically
  possible. Whether the face path shows a Tangent Chain checkbox is
  (to verify).
- **Manipulator:** the hand-off tool's handle (extrude distance arrow,
  fillet radius arrow, or an arrow normal to the face for offsets) plus its
  floating value box. Drag or type. Handle shapes (to verify).
- **Timeline:** there is **no "Press Pull" feature**. The timeline gets the
  hand-off tool's feature. Offset Face features are created by either the
  Offset Face or the Press Pull command.
- **Edit later:** double-click the created feature. It reopens that tool's
  dialog (Offset Face, Fillet or Extrude), not Press Pull. (Fillet and
  Extrude cases to verify.)
- **Errors:** as for the hand-off tool; Press Pull has no messages of its
  own.
- **Parameters:** the created feature's values (offset distance, radius,
  extrude distance) become model parameters and accept expressions.

### 1.2 Fillet (Fillet, Rule Fillet, Full Round Fillet)

**Where:** Design > SOLID > MODIFY > Fillet. **Shortcut:** `F`.

**Purpose:** rounds edges, removing material at convex (outside) edges and
adding it at concave (inside) edges.

**Dialog fields, in reference order:**

| # | Field | Control | Values | Default | Shown when |
|---|-------|---------|--------|---------|------------|
| 1 | Type | dropdown | **Fillet**, **Rule Fillet**, **Full Round Fillet** | Fillet (to verify) | always |
| 2 | Selection table | table, one row per selection set; **+** adds a set, **x** removes the highlighted set | each row: Selection Set (count of edges/faces/features), Radius Type, Radius value(s), Continuity | one row | Type = Fillet |
| 3 | Edges/Faces/Features | selection, bound to the highlighted row | edges, faces or features (timeline features); what is accepted depends on Radius Type | empty | Type = Fillet |
| 4 | Radius Type (per row) | dropdown | **Constant** (one radius along the fillet), **Chord Length** (distance between the two lines where the fillet meets the neighbouring faces), **Variable** (radii at points along one edge), **Asymmetric** (a different offset on each side) | Constant (to verify) | Type = Fillet |
| 5 | Radius / Chord Length (per row) | value box + canvas arrow | length; Asymmetric shows two lengths and a flip that swaps the sides (the flip control to verify) | non-zero, see the chapter note (to verify) | by Radius Type |
| 6 | Continuity (per row) | dropdown | **Tangent (G1)**, **Curvature (G2)** | Tangent (G1) | Type = Fillet; an Asymmetric row must stay G1 (G2 fails) |
| 7 | Tangent Chain | checkbox (stored per selection set) | on/off | **on** | Type = Fillet |
| 8 | Tangency Weight | number box (stored per selection set) | unitless 0.1-2.0 | **1.0** | Type = Fillet |
| 9 | Radius Points | table: Start, End, intermediate points; each with Radius; intermediate points also have Position (0-1 along the edge); **+** adds, **X** removes the highlighted point | Start/End at the edge ends | Start and End only | Radius Type = Variable |
| 10 | Corner Type | dropdown (whole feature) | **Rolling Ball** (blends the rounded edges at the corner), **Setback** (blends the corner into the adjacent faces) | Rolling Ball (to verify) | Fillet and Rule Fillet; Asymmetric sets always use Setback |
| 11 | Rule | dropdown | **All Edges** (every edge of the selected faces/features), **Between Faces/Features** (edges where the two selections meet) | All Edges (to verify) | Type = Rule Fillet |
| 12 | Faces/Features (one or two sets) | selection | faces or features; two sets for Between Faces/Features | empty | Type = Rule Fillet |
| 13 | Radius (rule) | value box + arrow | constant or Asymmetric | (to verify) | Type = Rule Fillet |
| 14 | Round/Fillets | dropdown | **Rounds and Fillets** (convex rounds on outside corners and concave fillets on inside corners), **Rounds Only**, **Fillets Only** | Rounds and Fillets (to verify) | Type = Rule Fillet |
| 15 | Selection table (full round) | one row per full round fillet; + / x | | one row | Type = Full Round Fillet |
| 16 | Center Faces | selection | the faces the round replaces (they are removed) | empty | Full Round |
| 17 | Side 1, Side 2 | selections | the side faces the round is tangent to; inferred automatically when you hover the centre face | automatic | Full Round |
| 18 | OK / Cancel | | | | |

**Selection rules:**

- **Constant and Chord Length** accept edges, faces and features. A face or
  feature contributes all its edges, as in Chamfer and Rule Fillet All
  Edges. (For Fillet: to verify.)
- **Variable** accepts edges only: a single edge, or a tangent chain added in
  connected order.
- **Tangent Chain on:** picking an edge adds all tangent-continuous edges.
  On replay, a chain picks up edges that became tangent-connected upstream
  (0.3).
- After values have been edited and the preview is on the body, hold
  Ctrl/Command to change the selection. Shift-click adds edges and
  the × beside the list clears it. Clicking a selected edge
  again removes it. (to verify)
- **Edges through faces** (Janelle's decision, 2026-10-13): in DeuteriumCAD's
  Fillet and Chamfer edges fields a click takes the edge nearest the pointer
  in a widened aperture **even when it is hidden behind the face under the
  pointer** (`pick::pick_blend_edges`, SEL-44 below). In an iso view of a
  prismatic part the hidden edges of the far corner cross the middle of the
  visible faces, so a click in a face's middle can add one of them. This is
  intended and must not be "fixed": a face is still taken (all its edges)
  when no edge is near the pointer, and a double-click on a face takes its
  edge loop. The UI audit of 2026-10-13 listed it as a defect
  (`docs/audits/ui-audit-solid-modify.md` X3); it is not one. Guarded by
  `selector::tests::blend_edges_hover_and_select_through_a_face_with_face_fallback`.
- **Full Round hover preview:** hovering a candidate centre face highlights
  the side faces that would be used, and moving across the face changes
  them; click to commit. On long, narrow centre faces the hover zone adapts,
  so you need not aim near the short edges. If no preview appears, pick Side
  1 and Side 2 faces by hand. Faces tangent to the centre face are included
  automatically. Inferred side faces are stored as automatic and hidden in
  the edit dialog; manually picked sides are shown. Full Round has no radius
  input.

**Canvas manipulators:**

- A radius (or chord length) arrow with a floating value box at the first
  selected edge of the active set; drag or type. Placement (to verify).
- Asymmetric shows two arrows, one per side. (to verify)
- Variable shows a dot handle per radius point that can be slid along the
  edge, each with its own radius arrow and value box. (to verify)

**Preview, OK/Cancel:** live preview of all selection sets. A Full Round
preview appears only when the fillet can be made. OK commits one Fillet
feature for all sets.

**Timeline/browser:**

- One feature named **Fillet1**, Fillet2, ...
- Rule Fillet and Full Round Fillet results are the same feature type,
  distinguished by a type property.
- The body is modified in place; no new body.

**Edit later:**

- Edit Feature reopens the dialog. Selection sets can be added or deleted,
  variable radius points added or removed, and values changed.
- A fillet can be converted between the three Types: the Type dropdown is
  editable during Edit Feature. (The UI part to verify.)
- Fillet stays editable in direct modelling mode (browser > Edit).

**Errors:**

- A radius larger than an adjoining face allows makes the feature fail.
- G2 on an Asymmetric set fails.
- The failed preview shows the dialog message and the committed feature
  shows the error state (0.5); the exact message text is open. (to verify)

**Parameters:** constant radius, chord length, variable start/end/middle
radii, middle positions (unitless 0-1), tangency weight, both asymmetric
offsets and the Rule Fillet radius are model parameters.

**Dialog notes:**

- Radius type, continuity and tangency weight are set per selection set;
  there is no feature-wide G2 or tangent-chain setting.
- Full Round Fillet, conversion between the types and the hover selection
  preview are part of the tool.
- The Asymmetric radius type exists for Fillet and Rule Fillet; Asymmetric
  is limited to G1 and Setback.
- Setback corners have **no extra options** (no setback distances).

**DeuteriumCAD mapping and extensions (Fillet):** `model.fillet` (key `F`) is
one `Blend` timeline feature with the edges by persistent name. The kernel
(`cad_model::blend`, design in `docs/kernel.md` "Blends") builds a
rolling-ball fillet directly on the body: the spine of the ball (the
intersection of the two faces' offsets by the radius) is followed along the
edge, the contact curves are the ball's touch points on each face, the
blend surface is exact (cylinder, torus) where the pair allows it and a
rational B-spline canal surface with circular sections otherwise, the
adjacent faces are re-trimmed along the contact curves, the edge is
removed and the new topology is named deterministically. The older tool
body + boolean construction stays as a fallback for the straight-edge and
coaxial-circle cases it already handled (and keeps their names).

| Field / behaviour | DeuteriumCAD | Note |
|-------------------|---------|------|
| Type Fillet, Radius Type Constant | `radius` | any edge on any face pair (FIL-01) |
| Edges on faces/features | edges only | faces and features `[ ]` |
| Chord Length | `chord` | the radius follows the dihedral angle so the chord stays constant (FIL-11) |
| Variable | `radii` (start, end, points along the chain) | linear or smooth transition (FIL-10) |
| Asymmetric | `type: two_lengths`, `radius` (Length 1), `length2`, `flip` `[x]` | tangent conic with independent contacts, two/three-way corners and folded spines (FIL-21/22) |
| Continuity G1 / G2 | `continuity` `tangent` `[x]`, `curvature` `[ ]` | |
| Tangent Chain | `tangent_chain` (default on) | as specified (FIL-05) |
| Tangency Weight | `[ ]` | |
| Corner Type Rolling Ball / Setback | corners of three equal radii get an exact spherical patch (FIL-08); different radii, setback `[ ]` | |
| Rule Fillet, Full Round | `[ ]` | |
| Errors | named edge, the maximum radius and the reason (FIL-07) | more than the bare failure state of 0.5 |

**Extensions:**

- FIL-21 (an extension): Two Lengths is available before the first pick
  and in feature editing. Length 1 and Length 2 have independent arrows;
  Flip swaps their faces. On a box edge the removed volume is
  `L1 * L2 * (1 - pi/4) * edge_length`, with tangent contacts and closed valid
  topology. Concave corners add the same section. Cylinder rims and rounded
  hexagonal-hole tangent chains validate against swept elliptic sections.
  Auto Limit retains a tested solid and scales both lengths proportionally.
  Save/load, edit, and undo preserve the mode and lengths. Chord/variable
  radius cannot be combined with this mode.

- FIL-22 (an extension): Two Lengths and Deform Beyond Limit construct
  shared corner joins and folded spines. Two-way joins share the intersection
  of the actual blend surfaces; three-way corners use rational patches with
  fixed boundaries and matched tangent planes. Convex and concave corners,
  oblique face pairs, all twelve edges of a box, Flip, transforms and thread
  counts produce valid closed solids with deterministic names. Corner seams
  are tangent, and volumes agree with independent surface integration.
  Folded spline edges get trimmed crease edges; asymmetric volumes agree
  with a scaled rolling-section integral, deformed conics with a profile
  integral over the outline. Native/STEP round trips and edit/undo preserve
  valid solids. Singular geometry and corners of more than three faces still
  need a different construction and retain the existing limiting behavior.

- *Diagnostics.* `model.fillet` with `check: true` (and every failure)
  reports per edge the largest radius that fits and why a larger one does
  not: the contact curve leaves a face through another edge, the faces are
  nearly tangent, the spine folds back (the radius exceeds the edge's
  curvature radius), the edge is too short, the topology at an end is not
  handled. (FIL-07) A failure is decided at once: the
  feature's error names the reason and an estimate of the limit; the
  exact limit is searched for by `check: true` only. (FIL-13)
- *Any surface pair.* Edges between NURBS faces, intersection-curve edges
  from booleans and elliptic edges are rounded with the same construction
  as planar ones. (FIL-01, FIL-02)
- *Exact where possible.* Straight edges between planes give cylinders,
  circular edges between coaxial planes, cylinders, cones, spheres and tori
  give tori; everything else a canal surface whose sections are exact
  circles at the stations and conics within the fit tolerance between
  them. (FIL-03)
- *Face elimination.* A radius wider than an adjacent face consumes that
  face and continues onto the next one instead of failing. (FIL-09)
- *Fold-back.* Where the radius exceeds the edge's radius of curvature on
  a span that curves towards the material (the inside of a bend on a
  convex edge, the outside on a concave one), the rolling ball's spine
  folds back and the canal surface crosses itself. Such an edge is rounded
  the way every surfacer does it: the self-intersecting part of the blend
  is trimmed away and the two sides meet in a crease.
  DeuteriumCAD finds the parameter interval where the spine folds (the stations
  where consecutive centres stop advancing), cuts the blend there and
  joins the two sides along their intersection; the fast diagnostic
  (FIL-13) keeps reporting the curvature bound as the largest radius that
  rounds the edge *without* a crease. Only a radius the geometry cannot
  take at all is refused (the ball would swallow the cap it rolls on: a
  radius above the height of an extruded wall; a cylinder cap with a
  radius above the cylinder's). (FIL-14)
- *Two blends at a corner.* Where two blended edges meet at a vertex
  whose third edge is left alone (a figure-8's top outline at its waist,
  the top edges of a box with sharp vertical edges) the two blends are
  trimmed against each other along their intersection, the mitre, from
  the point where their contact curves cross on the shared face to the
  point where they meet on the third edge, which is cut back there
  (`docs/kernel.md`, "Corners"). Before, such corners fell back to the
  tool construction, whose cutters reached a little past the edge's ends
  and so notched the neighbouring lobe at a reflex corner (the
  "inverted" figure-8); the tool construction no longer extends past an
  end that lies in material. (FIL-15)
- *Chains stop where the material would change side.* A tangent chain
  continues over a vertex only when the next edge is tangent, its faces
  continue the edge's faces, and the material lies on the same side of
  it (a convex edge never chains into a concave one); a ring edge is a
  closed chain only when it is smooth through its own vertex (a cap
  circle), else an open chain whose two ends meet at a corner (a mitre,
  FIL-15). The side of every piece of a chain comes from that edge's
  own coedges and the face normals along its own pcurves, never from
  the chain's first edge or from a surface's closest point, which is
  ambiguous where a wall passes through one line twice (the crossing of
  a figure-8). Janelle's figure-8 drawn as one self-crossing closed
  spline was extruded as one self-overlapping loop (the profile was
  never split at the crossing), whose single top edge was rounded from
  the side its midpoint saw: right on one lobe, inverted on the other.
  The crossing is now split in the sketch (solid-create 2.5, EXT-M2),
  the lobes are two bodies, and each lobe's top outline, two spline
  edges with a corner at the crossing, is rounded with a mitre there.
  (FIL-16)
- *Rounds that meet on a face they share.* Two blends on edges of one
  face, not meeting at a corner, consume a strip of that face each; when
  the strips meet the face between them is gone. A fillet whose strips
  cross must be refused (Janelle's hexagon prism past "a certain
  threshold" came out as flat sheets in DeuteriumCAD: the tool construction's
  overlapping cutters). DeuteriumCAD decides it before any construction, from
  the coarse stations of every blended edge: the contact samples of each
  blend on each face (those within reach of a corner shared with another
  blended edge left out, a mitre ends the contact there) are tested
  against the strip of every other blend on that face. Contacts that
  cross are refused at once with both edges, the face and the size at
  which they would just touch (first-order in the size, exact for
  straight edges between planes: a regular prism's inradius for its
  vertical edges). Contacts that coincide are the limit itself: the
  direct construction lets the second blend's contact end on the first
  blend's contact vertex, the face's loop shrinks to the two coincident
  contact edges and the face is eliminated (recorded in
  `Body::dissolved` as part of the first blend's face), the blends share
  the edge, and blends left on one surface are merged (`merge_faces`):
  the six vertical edges of a hexagon prism rounded with the inradius
  make a cylinder of three faces, the full round. The tool construction
  is never used where contacts cross or coincide, and serves as the
  fallback only for a corner the direct construction does not handle,
  never for a size that does not fit (its union of touching tools ran
  for minutes on the hexagon's top and came back wrong). On a planar strip between
  two straight edges rounded with one radius the refusal is the right
  answer whatever the rest of the outline: the contacts cross exactly
  when the ball of each round protrudes through the other corner's far
  face (both at `r = L tan(θ/2) / 2` for a side of length `L` between
  corners of angle `θ`), so there is no body to build; a strip consumed
  only in part arises with different radii or curved faces, and the
  crease between the two blends is not built yet. (FIL-17)

**Acceptance (FIL):**

- FIL-01: a constant-radius fillet is made on a straight, circular,
  elliptic, spline or intersection-curve (B-spline) edge between any pair
  of plane, cylinder, cone, sphere, torus and NURBS faces, convex or
  concave; the blend face is tangent (G1) to both faces along its contact
  curves within the angular tolerance.
- FIL-02: the result passes `validate`, every new pcurve is within the
  pcurve tolerance (`pcurve_deviation`), and the volume agrees with a
  numerical integral of the rolling-ball wedge to 1e-3 (exact surfaces) or
  5e-3 (canal surfaces).
- FIL-03: the blend surface is a `Cylinder` for a straight edge between
  planes and a `Torus` for a circular edge between coaxial revolved faces;
  otherwise a rational B-spline whose sections at the stations are circles
  of the radius.
- FIL-04: the faces a fillet trims keep their names; the blend face, its
  contact edges, section edges and vertices have names derived from the
  edge's and the faces' names, the same on every regeneration; after
  editing the radius, references to the trimmed faces and to the blend
  still resolve.
- FIL-05: with `tangent_chain` on (the default) a picked edge extends over
  edges that meet it G1 (within the angular tolerance) on both sides; the
  chain is blended as one G1 surface (its pieces share exact section
  arcs); `tangent_chain: false` blends the picked edges only.
- FIL-06: a chain that closes on itself (a cylinder's cap edge, a rounded
  rectangle's top) gives a closed blend with one seam section.
- FIL-07: `check: true` returns per edge `max_radius` and, when the radius
  does not fit, `reason` in {`leaves_face`, `nearly_tangent`,
  `self_intersecting`, `too_short`, `topology`}; a failed `model.fillet`
  names the edge and the limit in its error; the reported maximum is within
  1 % of the radius where the blend starts failing.
- FIL-08: three fillets of equal radius meeting at a vertex of three
  faces get an exact spherical corner patch (done); fillets of different
  radii an N-sided G1 patch, and a fillet that runs into a chamfer or an
  earlier fillet ends on it (not yet: refused with the reason).
- FIL-09: a radius larger than an adjacent face's width consumes the face
  and continues onto the next face: the contact curve that leaves the
  face through its far edge runs on across the neighbouring face, the
  face it crossed loses the strip under the blend (or vanishes when the
  blend covers it), and the result validates.
- FIL-10: `radii` gives the radius at the chain's ends and at points along
  it, with a linear or smooth transition. (stage 3)
- FIL-11: `chord` keeps the chord length constant along the edge. (stage
  3)
- FIL-12: the result is identical (counts, names, points) for any thread
  count; 200 edges of a perforated plate blend in well under a second in a
  release build.
- FIL-13: a fillet or chamfer that does not fit fails fast: regenerating
  a document with a failing blend in it (Janelle's figure-8 / spline
  fixture, `crates/cad-api/tests/fixtures/janelle`) takes well under a
  second, a failing blend of a spline edge under half a second; the
  error names the edge, the reason and an estimate of the largest size
  ("about"), within 1 % of the searched limit when the spine folds back
  on an extruded profile's edge; the search itself (`check: true`) is
  never run inside a regeneration.
- FIL-14: a radius above the edge's radius of curvature on a span that
  curves towards the material is rounded with the self-intersecting part
  of the blend trimmed away: Janelle's spline edge (the fixture's
  Extrude2, radius 5 against a curvature radius of 3.1) succeeds, the
  result validates, and the volume it removes agrees with the numerical
  integral of the union of the rolling balls (above every cap point at
  distance `d < r` from the outline the ball takes `r − sqrt(r² − (r −
  d)²)`) to 5e-3; the document opens with the fillet built in a few
  seconds, and `check: true` reports the radius as fitting; a cylinder
  cap rounded with the cylinder's own radius gives a dome (a half sphere
  on a cylinder shortened by r), a deeper round than half the radius a
  torus, a larger radius is refused with the reason and the bound.
  Limits: a fold that reaches an end of the edge is refused as before;
  the trimmed faces keep the folded sheet in their surface's
  parametrisation (a projection onto the surface can land on it).
- FIL-15: on a body made of two overlapping circles extruded as one (a
  figure-8), rounding the top outline (two convex arcs meeting at two
  reflex corners whose vertical waist edges are left alone) is built
  directly with a mitre at each corner: the volume goes down, the body
  validates, every blend face's normal points away from the material (a
  step out along it is outside, a step in is inside), and the tool
  construction on the same edges agrees to the corner pieces; rounding a
  concave waist edge adds material. The ring edge of a cylinder split
  and joined again (a tangent chain across the seam the combine left)
  rounds to the torus volume; the four top edges of a joined box with
  sharp vertical edges round to `(1 − π/4) r² (P − 8r) + 4 r³/3` removed
  (the Steinmetz corners).
- FIL-16: the figure-8 drawn as one closed fit point spline through
  `(±20, 0)`, `(±12, ±8)` and the origin twice (solid-create 28.3 #48a)
  extrudes to two bodies; on each, the top outline picked with Tangent
  Chain is one open chain of two spline edges ending at the crossing
  vertex, built directly with a mitre on the vertical edge there: the
  volume goes down, the body validates, every pcurve is within the
  pcurve tolerance (the wall extruded from a closed spline is treated
  as closed in `u`, so stations past the seam are solved on the real
  surface and the contact curve does not kink there), every blend face
  faces away from the material (the mesh-parity probe of FIL-15), the
  names are the same on a second build, and a fillet on one lobe leaves
  the other body untouched. Through the commands: `sketch.spline`
  (closed) reports two profiles, `model.extrude` creates two bodies,
  `model.fillet` of each lobe's top edge rounds it, editing the radius
  regenerates both. Limits: one fillet feature takes the edges of one
  body (the target rounds edges of several bodies in one Fillet; picking
  both lobes' outlines at once is refused with `blend edges of one body
  at a time`); a profile that crosses itself and reaches the extrude
  unsplit is refused, not repaired.
- FIL-17 (strict mode, `resolve_overlaps: false`, `auto_limit: false`): on regular prisms of side 20 and height 30 (hexagon, square,
  triangle), the vertical edges rounded with radii below the inradius
  `a = side / (2 tan(π/n))` validate and remove `n · r² · (cot(θ/2) −
  (π − θ)/2)` per unit height (θ the interior angle); at `r = a` the
  result is a cylinder of radius `a` (one cylindrical face, two caps,
  volume `π a² h`, the side faces recorded as dissolved); above `a` the
  fillet is refused in a few milliseconds naming both edges, the face
  and the limit `a` to 1 %. The top edges rounded below the inradius
  (and below the height) validate with a mitre at every corner and the
  volume falls with the radius; at and above the inradius they are
  refused at once, never built by the tool construction (which ran for
  minutes on the hexagon's top). A stretched pentagon's short side (20
  long between corners of 120°) takes rounds up to 17.32 on its two
  vertical edges with the analytic volume and refuses 18 naming that
  limit. Through the
  commands, `sketch.polygon` (6 sides), `model.extrude` and
  `model.fillet` of the vertical edges give the same results and the
  same message, and editing the radius back below the limit regenerates.
- FIL-19 (an extension): a radius-10, height-30 cylinder's top rim
  requested at radius 15 stays a closed valid solid near its radius limit,
  with requested/applied/limit metrics and the handle at the applied value.
  Dragging past the limit shows a capped field and preserves the preview;
  each drag is one undo step. `auto_limit: false` retains strict errors.
- FIL-20 (an extension): on one vertical edge of an 80 by 50 by 10
  box, Deform Beyond Limit with requested sizes 100 and 200 keeps contact
  sizes near 50 while changing the tangent rational conic and decreasing
  volume. Volume agrees with an independent conic-section integral to
  5e-3; bodies and pcurves validate. The option and geometry survive native
  save/regeneration, edits and undo. The real handle can continue dragging
  beyond the contact limit with the preview still valid.
  The circle with a rounded hexagonal through-hole also supports a conic
  closed rim chain requested at size 30: the solid validates and its volume
  agrees with an independent rounded-outline offset/conic integral.
- FIL-18 (an extension): a cylinder of radius 30 and height 12 with a
  hexagonal through-hole of side 15, whose six vertical corners are filleted
  with radius 2, supports rim fillets and chamfers of 1, 5 and 10 from one
  picked straight rim edge with Tangent Chain. Results are closed, validate,
  and their volumes agree with the rounded-outline offset integral to 1e-3.
  With Resolve Overlaps on, the two front vertical edges of a 20 by 50 by 10
  box take radius 12 and 30 despite consuming the face between them; the
  requested radius is preserved and volume matches the union of the two
  circular corner wedges. Open tool results are refused. The option survives
  feature edits, document serialization/regeneration, and undo.
  The two rims of a radius-30, height-12 cylinder also take radius 8 or 20
  with an exact radial construction: the cylindrical wall vanishes, the
  cap names survive, and the volume matches a radial integral, including
  with an oblique axis. Equal-distance chamfers use the same construction.

### 1.3 Chamfer

**Where:** Design > SOLID > MODIFY > Chamfer. **Shortcut:** none.
(to verify)

**Purpose:** bevels edges, removing or adding material. Press Pull can
modify existing chamfers.

**Dialog fields, in reference order:**

| # | Field | Control | Values | Default | Shown when |
|---|-------|---------|--------|---------|------------|
| 1 | Selection table | one row per selection set (settings apply to that set only); **+** / **X** | per row: Chamfer Type, Distance, Angle | one row | always |
| 2 | Edges/Faces/Features | selection, bound to the highlighted row | edges, faces (all their edges), features (all their edges; **Equal Distance only, parametric mode only**) | empty | always |
| 3 | Chamfer Type (per row) | dropdown | **Equal Distance**, **Two Distance**, **Distance And Angle** | Equal Distance (to verify) | always |
| 4 | Distance | value box + arrow | length. For Two Distance the first value entered applies to both sides; later edits change only the side being edited | non-zero (to verify) | always (two values for Two Distance) |
| 5 | Angle | value box + angle handle | angle; a bare number is degrees | 45° (to verify) | Distance And Angle |
| 6 | Flip | button | swaps which side gets which distance (Two Distance) or which side the distance is measured on (Distance And Angle) | not flipped | Two Distance, Distance And Angle |
| 7 | Tangent Chain | checkbox (stored per selection set) | on/off | **on** | always |
| 8 | Corner Type | dropdown (whole feature) | **Chamfer** (a small patch joins the bevels at a corner), **Miter** (the bevels extend and meet at a mitred point), **Blend** (a blend surface into the adjacent faces) | Chamfer | always |
| 9 | OK / Cancel | | | | |

**Selection:**

- Picking a face or feature chamfers all its edges. Hold Ctrl/Command to
  change the selection once the preview shows.
- Tangent Chain behaves as in Fillet.
- Edges are picked through faces as in Fillet (Janelle's decision,
  2026-10-13; 1.2 "Edges through faces").

**Manipulators:**

- Distance arrow(s) and an angle handle, dragged or typed.
- Two Distance shows two arrows; Distance And Angle shows an arrow plus an
  angle handle. (to verify)

**Preview, OK/Cancel:** live preview. Dragging too far produces an error.
OK creates one Chamfer feature for all sets.

**Timeline:**

- One feature, **Chamfer1**, ... (the name to verify)
- The body is modified in place.

**Edit later:**

- Edit Feature: sets can be added or deleted, and edges, flip, tangent chain
  and values changed per set.
- Chamfer stays editable in direct modelling.

**Errors:** a distance that does not fit on the adjacent faces fails. The
message text is (to verify).

**Parameters:** Distance, Distance One, Distance Two and Angle are model
parameters.

**DeuteriumCAD mapping and extensions (Chamfer):** `model.chamfer` is a
`Blend` feature of kind Chamfer. The cut face is a ruled surface between
the two offset curves on the faces: an exact plane when both faces are
planar and the edge straight, a cone or cylinder for circular edges between
coaxial faces, a ruled B-spline otherwise.

| Field / behaviour | DeuteriumCAD | Note |
|-------------------|---------|------|
| Equal Distance | `distance` | CHM-01 |
| Two Distance | `type: two_distances`, `distance`, `distance2` | `distance` on the edge's first face |
| Distance And Angle | `type: distance_angle`, `distance`, `angle` (degrees) | CHM-02 |
| Flip | `flip: true` swaps the sides | CHM-03 |
| Tangent Chain | `tangent_chain` (default on) | CHM-04 |
| Corner Type | Chamfer (a flat triangle joins three equal cuts at a corner) `[x]`; Miter, Blend `[ ]` | CHM-06 |
| Errors | named edge, the maximum distance and the reason | CHM-05 |

**Acceptance (CHM):**

- CHM-01: a chamfer of equal distances, two distances or a distance and an
  angle is made on every edge class FIL-01 lists; the distances are
  measured on the faces from the edge; `validate` is clean and the volume
  agrees with the analytic or numerical value to 1e-3 (planar cuts) or
  5e-3 (ruled B-splines).
- CHM-02: `distance_angle` sets back `distance` on the first face and cuts
  at `angle` from that face; on a 90° edge with 45° the result equals the
  equal-distance chamfer.
- CHM-03: `flip` swaps which face takes `distance` and which `distance2`
  (or the angle).
- CHM-04: tangent chains as FIL-05; closed chains as FIL-06.
- CHM-05: `check: true` reports per edge the maximum distance and the
  reason as FIL-07 does.
- CHM-06: three equal chamfers meeting at a vertex are joined by a flat
  triangular corner face (done; unequal ones are refused with the
  reason).
- CHM-07 (an extension): Resolve Overlaps trims equal/two-distance
  chamfer tools against the body, preserving the distances and accepting
  only closed valid results. FIL-18's box with distances 12 or 30 consumes
  the front face and has the analytic wedge-union volume. Tangent Chain and
  Resolve Overlaps are visible and editable before any edge is picked.
- CHM-08 (an extension): oversized distances with Auto Limit stay at
  a tested valid size rather than losing the cut; two distances scale
  together. The applied distance is reported in metrics and the dialog.
- SEL-44 (an extension): with a solid face occluding a box edge, the
  normal picker chooses that face; opening Fillet or Chamfer repicks the
  stationary pointer and prefers the hidden edge, highlights it through
  the model, and clicking adds that edge. Away from edges a face remains
  selectable. The preference is scoped to blend selection fields.

### 1.4 Shell

**Where:** Design > SOLID > MODIFY > Shell. **Shortcut:** none.
(to verify)

**Purpose:** hollows a solid into walls of a set thickness, offset inward,
outward or both. Removing faces makes an opening.

**Dialog fields, in procedure order:**

| # | Field | Control | Values | Default | Shown when |
|---|-------|---------|--------|---------|------------|
| 1 | Type | dropdown | **Sharp Offset** (sharp offset corners), **Rounded Offset** (rounded corners) | Sharp Offset; the dialog may default to Rounded Offset (to verify) | always |
| 2 | Faces/Body | selection | **faces** picked in the canvas are removed to make openings; a **body** picked in the **browser** gives a closed hollow body with no opening | empty | always |
| 3 | Tangent Chain | checkbox | on/off | **on** | always |
| 4 | Direction | dropdown | **Inside**, **Outside**, **Both** | Inside (to verify) | always |
| 5 | Inside Thickness | value box + arrow | length | (to verify) | Direction = Inside or Both (to verify) |
| 6 | Outside Thickness | value box + arrow | length | (to verify) | Direction = Outside or Both (to verify) |
| 7 | OK / Cancel | | | | |

**Selection:**

- Several faces and several bodies may be picked.
- Picking a face **and** its own body is an error.
- Hold Ctrl/Command to change the selection after the preview.

**Manipulator:** a thickness arrow on the first picked face; drag or type.
Placement (to verify).

**Preview, OK/Cancel:**

- Live preview; OK commits.
- Rounded Offset may return a full or partial result, which the user then
  repairs with surface tools.
- Extrude's Thin option gives a similar result for prismatic parts.

**Timeline:**

- One feature, **Shell1**, ... (to verify)
- The body is modified in place.
- A typical ordering pitfall: a Fillet after a Shell loses an edge;
  dragging the Fillet before the Shell fixes it.

**Edit later:**

- Edit Feature can change the faces/bodies, both thicknesses and the Type.
- In direct modelling a Shell **cannot be edited**, only dissolved or
  deleted.

**Errors:** a thickness larger than the local feature size, or self-
intersecting offsets, fails. (to verify) The message (for example "Unable
to compute shell") is (to verify).

**Parameters:** Inside Thickness and Outside Thickness are model parameters.

### 1.5 Draft

**Where:** Design > SOLID > MODIFY > Draft. **Shortcut:** none.
(to verify)

**Purpose:** rotates **planar** faces by a draft angle about a fixed plane
or a parting line, for injection-moulded or cast parts.

**Dialog fields, in reference order:**

| # | Field | Control | Values | Default | Shown when |
|---|-------|---------|--------|---------|------------|
| 1 | Type | dropdown | **Fixed Plane**, **Parting Line** | Fixed Plane | always |
| 2 | Pull Direction | selection | plane or planar face | empty | always |
| 3 | Parting Tool | selection | plane, face, edge or sketch curve; an option includes connected curves | empty | Parting Line |
| 4 | Faces | selection | planar faces to draft | empty | always |
| 5 | Tangent Chain | checkbox | on/off | **on** | always |
| 6 | Flip Pull Direction | button (or click the pull-direction arrow in the canvas) | toggles | not flipped | always |
| 7 | Draft Sides | dropdown | **One Side**, **Two Side**, **Symmetric** | One Side (to verify) | Fixed Plane; Parting Line with Fix Parting Line |
| 8 | Angle (or Angle 1 / Angle 2) | value box + angle handle | angle; may be negative (sign and Flip together set the direction). Two Side shows Angle 1 and Angle 2. Symmetric uses one angle for both sides | (to verify) | always |
| 9 | Parting Line Type | dropdown | **Fix Parting Line**, **Move Parting Line** | Fix Parting Line | Parting Line |
| 10 | Direction | dropdown | **Angle Above**, **Both**, **Angle Below** | Both | Move Parting Line |
| 11 | Fixed Edges | selection | edges that must not move or deform | empty | Move Parting Line |
| 12 | OK / Cancel | | | | |

**Notes:**

- **Symmetric:** shows **one** angle field that applies to both sides
  (stored as one angle plus a symmetric flag).
- **Selection:** the point clicked on the first face is used. Hold
  Ctrl/Command to change the selection after the preview.
- **Manipulators:** an angle handle and a pull-direction arrow; clicking the
  arrow flips the direction.
- **Preview and timeline:** live preview; OK commits one **Draft** feature
  (Draft1, ...; the name to verify); the body is modified in place.
- **Edit later:** Edit Feature can change faces, plane, flip, tangent chain
  and the draft type.
- **Errors:** non-planar faces cannot be picked. A draft whose rotated faces
  cannot be re-trimmed against their neighbours fails. (to verify)
- **Parameters:** the angle(s) are model parameters (an angle extent
  definition).

Shared facts for 1.6-1.12:

- Most UI defaults of these tools are (to verify).
- **Timeline:** every tool here adds a timeline feature in a parametric
  design (Scale, Combine, Offset Face, Replace Face, Split Face, Split
  Body, Silhouette Split). In direct modelling none of them leaves a
  feature.
- **Default shortcuts:** none of these tools has one.
- **Selection fields:** multi-entity fields do **not** auto-advance; the
  user activates the next field (Target Faces, Splitting Tool).
- **Changing inputs:** a feature's inputs can only be changed with the
  timeline marker rolled to just before it, which is what Edit Feature does.
  (The UI part to verify.)

### 1.6 Scale

**Where:** Design > SOLID > MODIFY > Scale. **Shortcut:** none.

**Related commands:** sketches have their own SKETCH > Modify > Sketch
Scale; meshes use MESH > Modify > Scale Mesh.

**Purpose:** enlarges or reduces solid bodies; it also scales components
and sketches.

**Dialog fields in order:**

| # | Field | Control | Values | Default | Shown when |
|---|-------|---------|--------|---------|------------|
| 1 | Entities | selection (multiple) | bodies, sketch curves, components. In a parametric design: sketches, solid bodies, form bodies; in direct modelling also meshes, the root component and occurrences | empty / pre-selection | always |
| 2 | Point | selection (single) | the fixed anchor: a vertex, sketch point or construction point (the origin point counts) | (to verify). For Sketch Scale the factor box appears only after a point is picked | always |
| 3 | Scale Type | dropdown | **Uniform**, **Non Uniform** | Uniform (to verify) | always. Non Uniform is unavailable (it disappears) when Entities contains sketches or components |
| 4 | Scale Factor | value box | unitless; expressions allowed (for example `300/230`) | 1 (to verify) | Uniform |
| 5 | X Distance, Y Distance, Z Distance | value boxes | unitless factors per axis (the labels may instead be **X Scale**, **Y Scale**, **Z Scale**, as in Scale Mesh; to verify) | 1 each (to verify) | Non Uniform |
| 6 | OK / Cancel | | | | |

**Rules:**

- The factor must be greater than 0; 0.5 halves the size. (to verify)
- Mixing bodies and sketches is allowed, uniform only.
- Non-uniform axes are the design (parent component) X, Y and Z, not the
  body's own axes. (to verify)
- Non-uniform scaling turns analytic surfaces into general ones (a cylinder
  becomes elliptic/NURBS). (to verify)

**Manipulators:** one drag arrow at the point (Uniform) or three axis arrows
(Non Uniform), with canvas value boxes. (to verify)

**Timeline:** one **Scale** feature (Scale1, ...); bodies are scaled in
place. (The name and the in-place scaling to verify.)

**Edit later:** entities, point and type can change, including switching
between uniform and non-uniform.

**Errors:** switching to non-uniform with sketches or components included
fails. Message text (to verify).

**Parameters:**

- Uniform creates one unitless model parameter (the scale factor).
  Non-uniform creates three (X, Y, Z).
- Direct modelling creates none.

### 1.7 Combine

**Where:** Design > SOLID > MODIFY > Combine. **Shortcut:** none.

**Purpose:** Join merges bodies into one, Cut removes the tool volume from
the target, and Intersect keeps only the overlap. For complex or
near-coincident geometry the tool may fall back automatically to a
mesh-assisted method to finish the operation. That fallback has no
settings; whether the user is told is (to verify).

**Dialog fields in order:**

| # | Field | Control | Values | Default | Shown when |
|---|-------|---------|--------|---------|------------|
| 1 | Target Body | selection (single) | the solid body that is changed | empty / pre-selection | always |
| 2 | Tool Bodies | selection (multiple) | one or more bodies that change the target | empty | always |
| 3 | Operation | icon dropdown | **Join**, **Cut**, **Intersect** | Join | always |
| 4 | Objects To Cut | option | **Auto-Select** (recompute the bodies to cut from current visibility) or **"# Bodies"** (cut the same bodies as at creation) | | Cut, and only when editing an existing feature |
| 5 | New Component | checkbox | puts the result in a new internal component; not available inside a Base Feature | off | always |
| 6 | Keep Tools | checkbox | keeps a copy of the tool bodies | off | always |
| 7 | OK / Cancel | | | | |

**Selection:**

- Pick the target, then the tools. Focus moves from Target to Tool Bodies
  (the auto-advance to verify).
- Only solid bodies take part; surface bodies are refused and meshes use
  MESH > Combine. (to verify)
- For Cut, visibility decides which bodies take part: visible bodies do,
  hidden ones do not.

**Manipulators:** none. **Preview:** live result. (to verify)

**Timeline and browser:**

- One **Combine** feature (Combine1, ...; the name to verify).
- Without Keep Tools the tool bodies are consumed and leave the browser.
  (to verify)
- With Keep Tools the tools stay **visible** and can hide the result; hide
  them in the browser to see it.
- The result keeps the target body's name. (to verify)
- New Component creates an internal component (for example "Component1")
  holding the result. (The name to verify.)

**Edit later:** Operation and Keep Tools can change; Objects To Cut appears
when editing a Cut.

**Errors:**

- Typical failure messages (wording to verify):
  - "There was a problem combining geometry together"
  - "Failed to Boolean bodies together"
  - "Inconsistent edge-face relationships"
  - "inconsistent information in vertex and coedge attributes"
  - "UNDEFINED ERROR!"
- A silent failure is possible: the Combine sits in the timeline but the
  bodies stay separate, typically with coincident faces.
- A Join of non-touching bodies gives one multi-lump body; an Intersect with
  no overlap fails. (to verify)

**Parameters:** none. (to verify)

**Faces on one surface:** after a Join (and a Cut or Intersect) the result
shows one face where the two bodies' faces lay on the same surface: two
boxes joined side by side are one box of six faces, a cylinder split and
joined again has one cylindrical face; the edges where the faces met are
gone.

**DeuteriumCAD mapping (Combine):** `model.combine` (`cad_model::boolean`).
Every boolean's result is post-processed by `cad_model::merge_faces`
(`docs/kernel.md`, "Face merging"): adjacent faces whose surfaces coincide
(coplanar planes with the same outward normal, cylinders about the same
axis with the same radius, and likewise cones, spheres and tori) are
merged into one face and the edges between them dissolved; collinear and
co-circular edges meeting at a vertex of two edges are joined too. The
merged face keeps the name of the face that contributed the larger area;
the other names are recorded on the body (`Body::dissolved`) so that a
feature referring to a dissolved face still finds the merged one
(`cad_doc::regen::legacy`). The extrude of adjacent profiles (solid-create
2.5) relies on the same merge.

**Acceptance (COM):**

- COM-01: two boxes joined side by side give one body of 6 faces, 12 edges
  and 8 vertices; a cylinder split by a plane through its axis and joined
  again has one cylindrical face (with one seam) and two caps.
- COM-02: the merged face keeps the name of the larger contributor; the
  names of faces the merge did not touch are unchanged; a later feature
  that refers to a dissolved face (by the name it had before the Combine)
  regenerates through the legacy mapping.
- COM-03: a face is merged only with a face on the same surface facing the
  same way: faces on the same plane with opposite normals (a slot's two
  walls), coaxial cylinders of different radii, and faces that meet at a
  vertex only are left alone; the result validates and keeps its volume.
- COM-04: the merge is deterministic for any thread count and costs well
  under the boolean itself.

### 1.8 Offset Face

**Where:** Design > SOLID > MODIFY > Offset Face. Press Pull on a face opens
it too; the feature is the same from either command.

**Purpose:** shifts faces by a positive or negative distance for quick
adjustments, without Extrude's extra options.

**Dialog fields in order:**

| # | Field | Control | Values | Default |
|---|-------|---------|--------|---------|
| 1 | Faces | selection (multiple) | faces; may span bodies and components, but not externally referenced components | empty |
| 2 | Distance | value box + arrow along the face normal, with a canvas value box | length expression; positive moves the faces along their normal (outward adds material), negative the other way | 0 (to verify) |
| 3 | OK / Cancel | | | |

**Notes:**

- **Tangent Chain:** the dialog has **no** checkbox; connected tangent
  curved faces also offset where the geometry allows.
- Neighbouring faces extend or trim to meet the moved faces. An offset that
  makes a neighbour vanish fails. (to verify)
- **Timeline:** an **Offset Face** feature (named "Offset Face1" or
  "OffsetFaces1"; to verify); the body changes in place. Double-click it to
  edit.
- **Parameters:** the distance is a model parameter.

### 1.9 Replace Face

**Where:** Design > SOLID > MODIFY > Replace Face.

**Purpose:** removes faces, then trims or extends the body to new locations
given by intersecting faces, surface patches or work planes.

**Dialog fields in order** (the order to verify):

| # | Field | Control | Values | Default |
|---|-------|---------|--------|---------|
| 1 | Source Faces | selection (multiple) | the faces to remove; all on the **same body**; faces of the solid, of features, or both | empty; the dialog starts here |
| 2 | Tangent Chain | checkbox | also include faces tangent to the selected source faces | on |
| 3 | Target Faces | selection (multiple) | planar or non-planar solid faces, surface patches (surface bodies), work planes (construction planes); they set where the new faces go | empty; the user must activate this field (no auto-advance) |
| 4 | OK / Cancel | | | |

**Notes:**

- The targets must fully intersect and cover the part of the body that is
  trimmed or extended, otherwise the feature fails (message text to
  verify).
- **Timeline:** one **Replace Face** feature; the body is trimmed or extended
  in place. A target surface body is not consumed and stays visible
  (to verify).
- **Edit later:** sources and targets can change.
- **Parameters:** none.

### 1.10 Split Face

**Where:** Design > SOLID > MODIFY > Split Face. Works on faces of solids
and surfaces. After use, right-click offers **Repeat Split Face**.

**Purpose:** divides faces for draft parting lines, Press Pull on part of a
face, or deleting an area.

**Dialog fields in order:**

| # | Field | Control | Values | Default | Shown when |
|---|-------|---------|--------|---------|------------|
| 1 | Faces to Split (label to verify) | selection (multiple, Ctrl/Command) | faces of solid and/or open bodies | empty | always |
| 2 | Splitting Tool | selection | sketches, faces, work planes, solid/open bodies and sketch curves. It must partly or fully intersect the faces | empty; click the field after picking faces (no auto-advance) | always |
| 3 | Split Type | dropdown | **Split with Surface** (the tool is projected onto the face; a curve tool is first extruded into a surface and a surface tool can be extended), **Along Vector** (pick an edge, face or axis as the projection direction; several divisions where the vector meets the face several times), **Closest Point** (shortest-distance projection) | Split with Surface | always |
| 4 | Direction (label to verify) | selection | linear edge, sketch line, construction line or axis, or a planar face (its normal) | empty | Along Vector |
| 5 | Extend Splitting Tool | checkbox | makes the tool fully cross the faces | off; kept when the command is repeated | Split with Surface |
| 6 | OK / Cancel | | | | |

**Notes:**

- **Result:** the body count is unchanged and the faces are subdivided. The
  tool is not consumed (to verify).
- **Preview:** the new split edges are drawn on the faces. (to verify)
- **Timeline:** one **Split Face** feature. **Edit later:** the split type
  can change (the Direction field exists only for Along Vector, and Extend
  only matters for Split with Surface).
- **Errors:** a tool that does not intersect the faces fails.
- **Parameters:** none.

### 1.11 Split Body

**Where:** Design > SOLID > MODIFY > Split Body.

**Purpose:** divides a solid body into separate solid bodies. A Midplane is
the standard tool for an exact half split.

**Dialog fields in order:**

| # | Field | Control | Values | Default |
|---|-------|---------|--------|---------|
| 1 | Body to Split | selection | a solid body, or several solid/open bodies (multi-select to verify) | empty / pre-selection |
| 2 | Splitting Tool(s) | selection | solid body, open (surface) body, construction plane, profile, face or sketch curves; whether several tools can be picked is (to verify) | empty |
| 3 | Extend Splitting Tool(s) | checkbox | extends the tool where possible so it fully cuts the body | on; clear it when the tools already intersect the body |
| 4 | OK / Cancel | | | |

**Notes:**

- **Result:** the body becomes two (or more) solid bodies, shown in the
  canvas, browser and timeline.
  - One piece keeps the original name and the others take the next free
    "Body*N*". (to verify)
  - The pieces stay in the same component and the tool is not consumed.
    (to verify)
- **Timeline:** one **Split Body** feature. **Edit later:** bodies and tool
  can change.
- **Errors:**
  - "no intersection between bodies" with a surface tool;
  - a tool that does not reach the body;
  - a cutting surface with a gap (the surface must span the whole solid).
- **Parameters:** none.

### 1.12 Silhouette Split

**Where:** Design > SOLID > MODIFY > Silhouette Split.

**Purpose:** splits a solid body at its silhouette outline as seen from a
view direction, typically for mould parting lines. Works best on shelled
bodies.

**Dialog fields in order:**

| # | Field | Control | Values | Default |
|---|-------|---------|--------|---------|
| 1 | View Direction | selection | construction axis, linear edge, planar face or construction plane | empty |
| 2 | Target Body | selection (single) | a solid body | empty |
| 3 | Operation | dropdown | **Split Faces Only** (faces split, one body remains), **Split Shelled Body** (two bodies; the body must be shelled first), **Split Solid Body** (two bodies, split at the parting line, which must be planar) | Split Faces Only (to verify) |
| 4 | OK / Cancel | | | |

**Notes:**

- **Timeline:** one **Silhouette Split** feature. Split Shelled Body and
  Split Solid Body produce two bodies (names to verify).
- **Edit later:** view direction and target can change.
- **Limits:** works only on some bodies; a sphere is the reliable case.

### 1.13 Move/Copy

**Where:** Design > SOLID > MODIFY > Move/Copy; also right-click a
selected object > Move/Copy. **Shortcut:** `M`.
Pasting a copied body or component in the browser (right-click > Copy, then
right-click a target > Paste) also opens Move/Copy for the pasted object.

**Purpose:** moves or copies components, bodies, faces or sketch objects.
Move changes location only; resizing faces is Press Pull's job.

**Dialog fields in order:**

| # | Field | Control | Values | Default | Shown when / notes |
|---|-------|---------|--------|---------|--------------------|
| 1 | Move Object | icon button group | Components, Bodies, Faces, Sketch Objects | Bodies (to verify) | Sketch Objects applies in sketch editing. With Components or Bodies, the selection is limited to one component or to bodies inside one component |
| 2 | Selection | selection field | entities of the Move Object type | empty | hover and click the object; the click also places the manipulator pivot |
| 3 | Move Type | icon dropdown | Free Move, Translate, Rotate, Point to Point, Point to Position | Free Move (to verify) | order as listed |
| 4a | X Distance, Y Distance, Z Distance | value boxes | length expressions | 0 | Free Move |
| 4b | X Angle, Y Angle, Z Angle | value boxes | angle expressions | 0 deg | Free Move |
| 4c | Direction | dropdown | Component XYZ (relative to the component origin), Design XYZ (relative to the design origin), Pick Direction (relative to a selected edge or axis) | Component XYZ (to verify) | Translate |
| 4d | X/Y/Z Distance | value boxes | length | 0 | Translate with Component XYZ or Design XYZ |
| 4e | Edge Axis + Distance | selection + value box | linear edge, axis or sketch line; length | empty; 0 | Translate with Pick Direction |
| 4f | Axis + Angle | selection + value box | edge, axis, sketch line (and cylinder axis, to verify); angle | empty; 0 deg | Rotate |
| 4g | Origin Point, Target Point | two selection fields | vertices, sketch points, construction points, snap points | empty | Point to Point; hover a face and hold Ctrl/Command to lock it for snapping |
| 4h | Point; Coordinate Space; Position X/Y/Z; Reset Position | selection; dropdown; value boxes; button | point: vertex, sketch point or snap point; space: Component or Design; X/Y/Z: lengths; Reset Position restores the point's current coordinates | Position = the picked point's current coordinates, so OK without edits moves nothing | Point to Position |
| 5 | Set Pivot | button | enters pivot editing: hover geometry to snap the pivot, click to place it, or type exact values; the triad shows the selection's X, Y, Z axes; confirm with the Done check | off | all move types |
| 6 | Capture Position | checkbox | on/off | off (to verify) | components only; with Free Move, Rotate, Point to Point and Point to Position |
| 7 | Create Copy | checkbox | on/off | off | select the object first, then check it; a copy moves and the original stays |
| 8 | OK / Cancel | buttons | | | |

**Canvas manipulator (the triad):**

- Placed at the pivot: the click point on the selected object, or wherever
  Set Pivot put it.
- Three axis arrows (red X, green Y, blue Z) translate along one axis when
  dragged; the floating value box shows the distance and accepts typed
  input. Colours (to verify).
- Rotation handles, one per axis, rotate about that axis when dragged, with
  an angle value box. Their shape (to verify).
- Planar squares move in two axes at once.
- A centre handle drags freely in the view plane. (to verify)
- Incremental snapping while dragging follows the Navigation bar > Grid and
  Snaps > Incremental Move setting and its Set Increments values. Rotation
  steps in 5° increments. (to verify)
- Typing exact values bypasses drag increments.
- Tab may cycle through the handles. (to verify)

**Preview, OK/Cancel:** the selection moves live as you drag or type. OK
commits; Cancel restores the original position (0.2). (to verify)

**Timeline and browser:**

- Translate stores its end position and creates a **Move** feature whose
  values are editable later in the Parameters table and in Edit Feature.
- Free Move is the most flexible type but is not captured parametrically:
  its values do not appear in the parameters table. In a parametric
  design with bodies it still creates a Move feature, holding a transform
  rather than editable values. (to verify)
- **Create Copy:** a new body (or component occurrence) appears in the
  browser and the original stays put. A body copied by browser Copy/Paste is
  independent of the original. Pasting a component creates a linked copy;
  Paste New makes an unlinked one. Bodies cannot be pasted from an internal
  component into an external one.
- **Components and Capture Position:** moving a component without Capture
  Position leaves an uncaptured position change. Assemble > Capture Position
  then records it in the timeline, and Revert discards it. (to verify)
- The pivot does not persist on the body or component after the command;
  it applies only to the current Move.
- While the tool is active, clicking spline points shows or hides their
  handles, and the handles can be edited directly.
- Constraints: one Move holds bodies or faces but not both; the free-move
  transform must be orthogonal (no scale or mirror).

**Edit later:** right-click the Move feature in the timeline > Edit Feature,
then change values or drag the manipulators.

**Errors and messages:** picking bodies from two components while Move
Object is Bodies is refused; message text (to verify).
Moving faces whose neighbours cannot extend or trim to the new position
fails like Offset Face (1.8). (to verify)

**Parameters:** Translate, Rotate, Point to Position (and Free Move with
Capture Position) values are expressions and model parameters. Free Move
values are not.

### 1.14 Align

**Where:** Design > SOLID > MODIFY > Align. **Shortcut:** none.

**Purpose:** reorients and aligns bodies or components from one piece of
geometry to another **without creating a relationship** (unlike a joint).

**Dialog fields in order:**

| # | Field | Control | Values | Default | Notes |
|---|-------|---------|--------|---------|-------|
| 1 | Objects (type) | toggle | Bodies, Components | Bodies (to verify) | decides what moves |
| 2 | From | selection | point, line, plane, circle or coordinate system on the object that moves | empty | |
| 3 | To | selection | same types, on the target | empty | |
| 4 | Flip | button | each click flips the result 180° | | |
| 5 | Angle | button | each click adds a 90° rotation | | |
| 6 | OK / Cancel | | | | |

**Behaviour:**

- The moving object jumps to the aligned position as soon as From and To are
  both picked (live preview). Flip and Angle update the preview. (to verify)
- OK creates an **Align** feature in the timeline; double-click it to edit.
- Pairing rules (point to point coincides, line to line collinear, plane to
  plane coplanar with opposed or same normal, circle to circle concentric
  and coplanar, coordinate system to coordinate system coincident frames)
  (to verify).

**Errors:** incompatible From/To pairs are refused at selection time.
(to verify)

**Parameters:** none (Flip and Angle are discrete states). (to verify)

### 1.15 Delete vs Remove

There are two different commands, and the difference matters for
parametric history.

| | **Delete** | **Remove** |
|---|---|---|
| Where | Design > MODIFY > Delete; right-click > Delete in the browser, timeline or canvas; `Delete` key | Design > MODIFY > Remove; right-click a body or component in the browser > Remove |
| Applies to | components, bodies, sketches, construction objects (and timeline features, faces; see below) | components and bodies only |
| Effect | permanently removes the objects **and everything related to them** from the design | hides the objects from the design from that point of the timeline on |
| Timeline | **no** feature is created; cannot be restored parametrically | **one Remove feature per removed body or component**; restorable parametrically (delete or suppress the Remove feature, or roll the marker back) |
| Dialog | "Delete": selection field (objects picked in the browser, timeline or canvas) + OK | "Remove": selection field (click bodies in the canvas, double-click components, or pick in the browser) + OK |

**Details:**

- **Deleting faces:**
  - The healing kind removes faces and adjusts the neighbouring faces to
    close the gap, so a solid stays solid. It fails if the body cannot be
    healed.
  - The non-healing kind removes faces without healing; a solid becomes a
    surface body once its first face goes.
  - In the UI, selecting solid faces on the SOLID tab and pressing Delete
    gives the healing **Delete Face** feature, while on the SURFACE tab
    Delete removes faces without healing. (to verify)
- **Deleting a timeline feature:**
  - Select it in the timeline and Delete.
  - Deletion is refused for children of a collapsed group, for snapshot
    entries, and when the feature's dependents would have to be deleted too
    (a cascade).
  - Deleting a timeline group with the Delete key asks whether to remove
    just the group or its contents too.
  - Whether the UI warns before a cascade is (to verify).
- **Delete key:** with a preselection, it deletes immediately without the
  dialog (to verify). Undo restores deleted objects. (to verify)
- **Remove:** each removed item is a single solid or surface body, or a
  component occurrence, as when picking a body in the browser and choosing
  Remove.
- **Deleting a body** that a feature produced: "everything related" is
  deleted too, so the feature that made the body disappears with it (the
  extent to verify). Use Remove whenever history must be kept.
- After Remove, the removed body is absent from the browser and canvas at
  and after the Remove feature. Rolling the marker before it shows the body
  again. (The marker behaviour to verify.)

### 1.16 Physical Material

Most statements in 1.16 to 1.18 are provisional and marked (to verify).

**Where:** Design > SOLID > MODIFY > Physical Material; also right-click a
body or component > Physical Material. **Shortcut:** none. (to verify)

**Dialog ("Physical Material" panel):**

1. **In This Design**: materials already used in the design, as swatches.
2. **Library**: library chooser (the built-in Material Library, Favorites,
   user libraries), a search box, category folders (Metal, Plastic, Wood,
   Glass, ...), material swatches with names.
3. **Close** (the panel is modeless; there is no OK/Cancel).

(to verify)

**Applying:** drag a material swatch onto a body or component in the canvas
or the browser. Dropping on a component assigns its bodies. Right-click a
swatch to add it to Favorites. (to verify)

**Effects:**

- Assigning a physical material sets density and the mechanical and thermal
  properties used by mass properties, simulation and drawings. It also sets
  the body's appearance unless an appearance override exists (1.17).
  (to verify)
- New bodies get the default physical material, **Steel** by default (set in
  Preferences > Materials). (to verify)
- No timeline feature is created; materials are attributes of bodies and
  components. (to verify)
- Display Component Colors (3.13) hides physical materials and appearances
  while it is on.

### 1.17 Appearance

**Where:** Design > SOLID > MODIFY > Appearance. **Shortcut:** `A`.

**Dialog ("Appearance" panel):**

1. **Apply To**: Bodies/Components or Faces.
2. **In This Design**: appearances used in the design. Double-click one to
   edit it (colour or image, roughness, other type-specific properties;
   Advanced opens the full material editor). Right-click offers Edit,
   Duplicate and Delete (unused only).
3. **Library**: library chooser (the built-in Appearance Library,
   Favorites, user), search, categories, swatches. Some appearances
   download on first use.
4. **Close**.

(to verify)

**Applying and overriding:**

- Drag an appearance onto a body, component or face (when Apply To is
  Faces).
- Dragging a library appearance onto an In This Design swatch replaces that
  appearance everywhere it is used.
- Precedence, strongest first: face appearance, body appearance, component
  appearance, the physical material's appearance.
- No timeline feature is created.

(to verify)

Assigning a face's appearance applies an **override appearance** to that
face, and its appearance source then reports
"override". Assigning nothing clears the override, so the face falls back
to the inherited appearance.

### 1.18 Manage Materials

**Where:** Design > SOLID > MODIFY > Manage Materials. (to verify)

**Behaviour:** opens the material browser or editor, where you can:

- create, rename and delete user libraries and import or export them;
- duplicate a library material into a user library and edit it: Identity,
  Appearance (assigned appearance asset) and Physical properties (density,
  Young's modulus, Poisson's ratio, shear modulus, yield and tensile
  strength, thermal properties);
- assign materials from it.

No timeline effect. (to verify)

### 1.19 Change Parameters (the Parameters dialog)

**Where:** Design > SOLID > MODIFY > Change Parameters, or the toolbox
search ("parameters"). **Shortcut:** none. The dialog is titled
**Parameters**.

**Parameter kinds:**

- **User parameters:** created in the dialog (or inline, 0.4), referenced by
  name in feature values, sketch dimensions and other expressions.
- **Model parameters:** created automatically for every feature value and
  sketch dimension (for example an Extrude creates one for its distance),
  grouped by component and feature. Named model parameters can be created
  in context by typing `Name=value`. Unnamed model parameters get
  generated names `d1`, `d2`, ... in creation order. (to verify)
- **Favorites:** any user or model parameter can be starred; favourites are
  listed at the top of the table. Parameters named inline during modelling
  are added to Favorites automatically.
- **Text parameters:** a user parameter whose Unit is **Text** holds
  alphanumeric text in single quotes. Text parameters can be joined with
  `+`. A text model parameter is created when you type text in a sketch.

**Dialog toolbar (top row):**

| Control | Behaviour |
|---------|-----------|
| Sort In Timeline Order | restores the list to creation (timeline) order after a column sort |
| Filter User Parameters | shows only user parameters |
| Filter Favorite Parameters | shows only favourites |
| Search | filters rows by typed text |
| + User Parameter | opens the Add User Parameter dialog |
| Import Parameters / Export Parameters | CSV import/export of user parameters |
| Automatic Compute (checkbox, **on by default**) | updates the design in the background as you edit. Uncheck it to pause updates and save compute time |
| Apply | shown when Automatic Compute is **unchecked** (to verify); updates the design after edits |

**Columns, left to right:** favourite star · **Parameter** (the parameter
and the operation it belongs to, for example "Distance" under Extrude1) ·
**Name** · **Unit** · **Expression** · **Value** (computed, read-only) ·
**Comments**. Clicking the Name, Unit, Expression, Value or Comment header
sorts by that column.

**Groups:** Favorites (top), User Parameters, then Model Parameters by
component (root first), each with expandable feature and sketch nodes
holding that feature's parameters. Exact grouping labels (to verify).

**Editing:** click a cell to change Name, Expression or Comments, then
**OK**: the parameters update and the design recomputes. A change
propagates to every reference. The Unit of a model parameter is
fixed by its feature field. (to verify) Whether a user parameter's unit
can be changed after creation is (to verify).

**Add User Parameter dialog (fields in order):**

| # | Field | Values | Default |
|---|-------|--------|---------|
| 1 | Name | unique name | empty |
| 2 | Unit | dropdown of unit types (see below), including No Units and Text | document length unit (to verify) |
| 3 | Expression | formula; Value is computed from it | empty |
| 4 | Comments | optional text | empty |
| 5 | OK / Cancel | adds the parameter to the table | |

**Naming rules:**

- Names must be unique. Besides letters and digits they may contain
  underscore, double quote, dollar, degree sign and micro sign.
- A name cannot start with a digit and cannot be a unit or function name.
  Whether names are case-sensitive is (to verify).
- **Renaming** a parameter (user or model) updates every expression that
  references it.

**Deleting:** a user parameter can be deleted only when nothing references
it (otherwise the delete control is disabled or refused). Model parameters
cannot be deleted; they go away with their feature. (to verify)

**Expression syntax:**

- Operators: `+`, `-`, `*`, `/`, `^`, `%` (floating-point modulo),
  parentheses, and `;` as the multi-argument delimiter.
- Precedence, highest first: parentheses, exponentiation, negation,
  multiplication/division, addition/subtraction.
- Constants: `PI`, `E` (unitless), `Gravity` (980.665 cm/s²),
  `SpeedOfLight` (29 979 245 800 cm/s).
- Comparison: `>`, `<`, `>=`, `<=`, `==`, `<>` (not equal).
- Logic: `if(test; value_if_true; value_if_false)` (nestable), `and`, `or`,
  `not`. Example: shelf count `2` when a height
  parameter is at most 500 mm, `3` up to 1200 mm, `4` above.
- Functions: `cos sin tan acos asin atan cosh sinh tanh acosh asinh atanh
  sqrt sign exp floor ceil round abs max min ln log pow random`. `round`
  rounds .5 away from zero.
- References: other parameter names and the constants.

**Units:**

- Length `mm cm m hm micron (µ) in (") ft yd mi nauticalMile mil`.
- Angle `rad deg (˚) grad`.
- Also: area `acre circular_mil`; mass `g kg slug lbmass ouncemass tonmass`;
  time `s min hr`; volume `l gal qt pt cup fl_oz`; force `N dyne lbforce
  ounceforce tonforce`; pressure `Pa psi psf ksi bar atm inH2O ftH2O mH2O
  mmHg inHg`; speed `mps fps mph knots mmpm mpm inpm ftpm`; angular velocity
  `rpm`; temperature `K C F R`; energy `J erg calorie Btu`; power `W hp`;
  electrical and photometric units; currency `dol ($)`; pieces `pcs`;
  **No Units**; **Text**.
- The Unit of a parameter and the units its expression produces must be
  compatible (a CSV import is refused otherwise).
- Plain numbers in a length expression take the document's default length
  unit; products of lengths give derived units (mm*mm is area). (to verify)

**Import / Export (user parameters only)**:

- **Export Parameters** opens a save dialog (local disk, or "Save to a
  project in the cloud") and writes a CSV.
- **Import Parameters** opens a file chooser (cloud project or local). A
  **Selected Parameters** dialog then lists the file's parameters with
  checkboxes; uncheck any to skip, then **Import**.
- CSV columns: Name, Unit, Expression, Value, Comments, Favorite. Names must
  be unique and each expression's unit must match its unit type.
- Tip: export an existing set first to get a correctly formatted template.
- What import does when a name already exists is (to verify).

**Errors:** an invalid expression, unknown name, unit mismatch or circular
reference is flagged on the cell (red text with a tooltip) and cannot be
committed until fixed. (to verify)

### 1.20 Compute All

**Where:** Design > SOLID > MODIFY > Compute All. **Shortcut:** `Ctrl+B`
(Windows) / `Cmd+B` (macOS).

**Behaviour**:

- Recalculates every parameter, feature and assembly relationship in a
  parametric design and updates the canvas.
- Available only with design history captured (parametric modelling).
- Edits are computed automatically; Compute All is for cases automatic
  updates miss: after editing upstream features, after deleting or heavily
  changing referenced geometry, at milestones and before saving.
- Playing the timeline steps through the sequence; Compute All is what
  solves it.

**Results:** features that fail turn yellow (warning) or red (error) in the
timeline; Review Warning shows the message (0.5). There is no dialog and no
timeline entry. The progress display is (to verify).

### 1.21 Convert (summary)

These conversions live mostly outside the SOLID tab; this is a summary
only (to verify).

- **Mesh to BRep** (MESH tab > MODIFY > Convert Mesh):
  - Operation: Parametric or Base Feature.
  - Method: **Faceted** (every triangle becomes a planar face) or
    **Prismatic** (recognises planes and cylinders). An **Organic** method
    (a subdivision fit) may also be offered.
  - Mesh face groups map to BRep faces.
  - The result is a solid when the mesh is closed, otherwise a surface body.
- **Form body to BRep:** finishing the FORM environment converts form
  (subdivision) bodies automatically. FORM > UTILITIES > Convert also
  converts explicitly (form body to BRep, quad mesh to form body, BRep
  faces to form body).
- **BRep to mesh:** MESH tab > Create > Tessellate (or Create Mesh), with a
  refinement level.
- Conversions are timeline features in parametric designs (except where
  Base Feature is chosen).

---

## 2. CONSTRUCT

### 2.0 The unified Construction Geometry dialog

Every Construct menu entry opens one dialog, **Construction Geometry**. It
has a **Type** field (Plane, Axis, Point) and a **Method** field preset to
the entry chosen. The user can switch Type and Method without leaving the
command, which covers all 19 methods. Selections already made (for example
a face or an edge) are kept when switching to a method that accepts them.

**Common fields, in dialog order:**

| # | Field | Control | Values | Default | Notes |
|---|-------|---------|--------|---------|-------|
| 1 | Type | dropdown | Plane, Axis, Point | from menu entry | |
| 2 | Method | dropdown | methods of the chosen Type (2.1-2.19) | from menu entry | |
| 3 | Method-specific selections | selection fields | see each method | empty | |
| 4 | Extent Type | dropdown | method-specific: Distance / To Object (Offset Plane, Perpendicular Plane); Proportional / Absolute / To Object (Plane Along Path); Proportional / Physical (Point Along Path). The other methods also have an Extent Type, with options to verify | method-specific (to verify) | |
| 5 | Distance / Angle | value box + canvas manipulator | expression | method-specific | |
| 6 | Offset | value box | length; shifts the plane from its computed position | 0 (to verify) | on most plane methods; saved with the feature and editable later. Midplane has none; Plane Along Path offers it only with To Object |
| 7 | Resize | dropdown/toggle | **Default** (sized to fit the defining geometry), **Extended** (fills the current view) | Default | planes and axes; display only, not geometry |
| 8 | OK / Cancel | | | | |

**Rules common to all methods:**

- One construction plane, axis or point per command run (for planes: to
  verify).
- Results are associative: if referenced geometry changes, the construction
  geometry updates. A plane "To Object" a point follows that point.
- Inputs can be changed later with Edit Feature from the timeline or the
  browser.
- **Renamed and merged methods:**
  - "Plane Tangent to Face at Point" is folded into **Tangent Plane**, which
    has an optional Reference Object (point).
  - **Perpendicular Plane** takes its place in the menu and accepts planar
    and curved faces.
  - "Axis Perpendicular at Point" and "Axis Perpendicular to Face at Point"
    are merged into **Axis Perpendicular To Face**.
  - **Point at Vertex** accepts snap points.
- **Recent additions:**
  - Construction planes, axes and points can be patterned and mirrored.
  - Construction and origin planes show their names on the canvas; the
    names can be shown or hidden.
  - A construction axis can be the path of Plane Along Path, and To Object
    anchors path planes to vertices, work points or sketch points with an
    optional offset.
- Construction planes can serve as inputs to other tools, for example as the
  Splitting Tool of Split Body. A Midplane is the classic way to split a body
  exactly in half.
- Resize = Extended is off by default.

### 2.1 Offset Plane

- **Where:** CONSTRUCT > Offset Plane; Type = Plane, Method = Offset.
- **Fields:**
  1. **Plane**: a planar face, origin plane or construction plane.
  2. **Extent**:
     - **Distance**: drag the arrow manipulator (normal to the base) or type
       a value; negative values go to the other side (to verify).
     - **To Object**: select a sketch point or vertex as the **Object**. The
       plane passes through it and follows it when it moves.
  3. **Offset** (optional extra shift).
  4. **Resize**: Default or Extended.
- **Defaults:** Extent = Distance and Distance = 0 mm (initial preview
  coincides with the base). (to verify)
- **Parameters:** Distance and Offset are model parameters (to verify); the
  Offset is saved with the feature.
- **Errors:** a non-planar face is not selectable. (to verify)

### 2.2 Plane at Angle

- **Where:** CONSTRUCT > Plane at Angle; Type = Plane, Method = At Angle.
- **Fields:**
  1. **Line**: a linear edge, axis or sketch line the plane will contain.
  2. **Extent Type**: options (to verify).
  3. **Angle**: drag the angle manipulator (a rotator around the line) or
     type a value.
  4. **Offset**.
  5. **Resize**.
- **Angle reference:** 0° is a plane containing the line and lying in the
  line's reference plane (the sketch plane for a sketch line, an adjacent
  face for a model edge). A default angle of 0 deg would coincide with that
  plane; the initial value is (to verify).
- **Edit later:** change the angle or the line with Edit Feature.

### 2.3 Tangent Plane

- **Where:** CONSTRUCT > Tangent Plane; Type = Plane, Method = Tangent.
- **Fields:**
  1. **Extent Type**.
  2. **Face**: a cylindrical or conical face (sphere and torus to verify).
  3. **Reference Object** (optional). It replaces the old Plane Tangent to
     Face at Point: picking a point fixes the tangent line through that
     point; picking a plane fixes the angle reference. The allowed types are
     (to verify).
  4. **Angle**: manipulator or value; rotates the tangent line around the
     face axis.
  5. **Offset**.
  6. **Resize**.

### 2.4 Midplane

- **Where:** CONSTRUCT > Midplane; Type = Plane, Method = Midplane.
- **Fields:**
  1. **Extent Type**.
  2. **First face/plane**.
  3. **Second face/plane**.
  4. **Resize**.

  No Offset field.
- **Geometry:** for parallel inputs, the plane halfway between them. For
  intersecting inputs, the plane bisecting the angle through their line of
  intersection (the bisector case to verify).
- **Tip:** use a Midplane as the Split Body tool to split a body exactly in
  half.

### 2.5 Perpendicular Plane (was Plane Tangent to Face at Point)

- **Where:** CONSTRUCT > Perpendicular Plane; Type = Plane, Method =
  Perpendicular Plane.
- **Fields:**
  1. **Face/Plane**: a planar face, construction plane, or curved face
     (cylindrical, conical, toroidal).
     - Planar input: **Plane Direction** = U or V picks the in-plane
       direction the new plane contains.
     - Curved input: the pick location sets the orientation (normal to the
       surface at that point).
  2. **Reference Object** (optional) positions the plane.
     - Curved input: vertex, construction point or sketch point.
     - Planar input: vertex, construction point, sketch point, planar face
       or construction plane.
     - Without one, the plane passes through the picked location.
  3. **Distance**: value or manipulator; offsets the plane along the
     perpendicular direction.
  4. **Extent Type**:
     - Distance: sets the plane's size.
     - To Object: extends the plane to a sketch profile, sketch or other
       selected object.
  5. **Resize**: Default or Extended. Resize changes display size; Extent
     Type changes geometric size.

- **Defaults:** Plane Direction, Distance and Extent Type defaults are
  (to verify).

### 2.6 Plane Through Two Edges

- **Where:** CONSTRUCT > Plane Through Two Edges; Type = Plane, Method =
  Through Two Edges.
- **Fields:**
  1. **Extent Type**.
  2. **First edge/axis**.
  3. **Second edge/axis**.
  4. **Offset**.
  5. **Resize**.
- **Selection rule:** linear edges or axes only (sketch lines too). The
  second pick is blocked if no single plane
  contains both.
- **Tip:** useful for building connecting bodies between existing bodies.

### 2.7 Plane Through Three Points

- **Where:** CONSTRUCT > Plane Through Three Points; Type = Plane, Method =
  Through Three Points.
- **Fields:**
  1. **Extent Type**.
  2. **Point 1, Point 2, Point 3**: vertices or snap points in any mix.
  3. **Offset**.
  4. **Resize** (default Default).
- **Rules:**
  - The first point sets the plane origin.
  - Collinear or coincident points fail.
  - Snap points help on periodic or complex faces where vertex-only picks
    fall short.
- **Edit later:** Edit Feature can change any of the three points.

### 2.8 Plane Along Path

- **Where:** CONSTRUCT > Plane Along Path; Type = Plane, Method = Along Path.
- **Fields:**
  1. **Path**: an edge, sketch line or curve, chain of connected edges, or
     construction axis. **Tangent Chain** checkbox (default on): uncheck it
     to stop tangent-connected geometry being added.
  2. **Extent Type** (edge, line or chain paths):
     - **Proportional**: fraction of the path length, so the plane follows
       resizing.
     - **Absolute**: fixed physical length along the path (called
       **Physical** in Point Along Path).
     - **To Object**: where the path passes through a Reference Object.

  3. **Reference Object**:
     - To Object: a vertex, construction point or sketch point.
     - Axis path: an optional object that anchors placement along the axis.

  4. **Offset**: To Object only; shifts along the path from the reference.
  5. **Distance**: manipulator handle dragged along the path, or a typed
     value.
     - It may be dragged past either end. Beyond the end of a chain the
       plane continues in the direction of the last segment until dragged
       back onto the path.
     - For an axis path it slides along the axis and may go beyond the
       axis's displayed extent.
  6. **Resize**.
- **Result:** a plane normal to the path at the chosen location.
- **Defaults:** Extent Type Proportional with Distance 0.0 (start of
  path). (to verify)
- **Tip:** the standard way to make a sketch plane for a sweep profile.

### 2.9 Axis Through Cylinder/Cone/Torus

- **Where:** CONSTRUCT > Axis Through Cylinder/Cone/Torus; Type = Axis,
  Method = Through Cylinder/Cone/Torus.
- **Fields:**
  1. **Extent Type**.
  2. **Face**: a cylindrical, conical or toroidal face.
  3. **Resize**: Default fits the selected geometry; Extended fills the
     view.
- **Result:** the face's axis.

### 2.10 Axis Perpendicular to Face (was Axis Perpendicular at Point and Axis Perpendicular to Face at Point)

- **Where:** CONSTRUCT > Axis Perpendicular To Face; Type = Axis, Method =
  Perpendicular To Face.
- **Fields:**
  1. **Extent Type**.
  2. **Face**: a model face, construction plane or origin plane; then a
     **location** on it: the clicked point, a snap point or a vertex.
  3. **Resize**.
- **Result:** an axis normal to the face through the location. A snap
  point may lie off the face; it is projected onto it.
- **Edit later:** change the face or point with Edit Feature.

### 2.11 Axis Through Two Planes

- **Where:** CONSTRUCT > Axis Through Two Planes; Type = Axis, Method =
  Through Two Planes.
- **Fields:**
  1. **Extent Type**.
  2. **First face/plane**.
  3. **Second face/plane**.
  4. **Resize**.
- **Result:** the axis along the (extended) intersection line. Parallel
  inputs are not allowed.

### 2.12 Axis Through Two Points

- **Where:** CONSTRUCT > Axis Through Two Points; Type = Axis, Method =
  Through Two Points.
- **Fields:**
  1. **Extent Type**.
  2. **Point 1, Point 2**: vertices or snap points in any mix (also work
     points and sketch points).
  3. **Resize**.
- **Errors:** coincident points fail.
- **Edit later:** change either point with Edit Feature.

### 2.13 Axis Through Edge

- **Where:** CONSTRUCT > Axis Through Edge; Type = Axis, Method = Through
  Edge.
- **Fields:**
  1. **Extent Type**.
  2. **Edge**: a linear edge, existing axis or sketch line.
  3. **Resize**.
- **Rule:** the edge must be linear; a circular edge is not accepted.

### 2.14 Point at Vertex

- **Where:** CONSTRUCT > Point at Vertex; Type = Point, Method = At Vertex.
- **Fields:**
  1. **Point**: hover and click a snap point: vertex, face centre, edge
     point, edge centre, sketch point, or a tangential snap point on a
     sphere, cylinder or torus (computed while hovering, with a preview of
     where the point will land).
- **Edit later:** change the selection with Edit Feature.

### 2.15 Point Through Two Edges

- **Where:** CONSTRUCT > Point Through Two Edges; Type = Point, Method =
  Through Two Edges.
- **Fields:**
  1. **Extent Type**.
  2. **First edge**: edge, sketch line or axis.
  3. **Second edge**: same types.
- **Result:** the intersection, or the extended intersection, of the two
  lines.
- **Errors:** parallel inputs are not allowed. Skew (non-coplanar)
  lines fail. (to verify)

### 2.16 Point Through Three Planes

- **Where:** CONSTRUCT > Point Through Three Planes; Type = Point, Method =
  Through Three Planes.
- **Fields:**
  1. **Extent Type**.
  2. **Plane 1, Plane 2, Plane 3**: plane, planar face or sketch profile.
- **Result:** the (extended) intersection point.
- **Errors:** the three may not be parallel to each other. Three
  planes sharing one line fail as well. (to verify)

### 2.17 Point at Center of Circle/Sphere/Torus

- **Where:** CONSTRUCT > Point at Center of Circle/Sphere/Torus; Type =
  Point, Method = At Center Of Circle/Sphere/Torus.
- **Fields:**
  1. **Extent Type**.
  2. **Entity**: a circular face or circular sketch profile, a spherical
     face, or a toroidal face. Circular edges and sketch arcs or circles
     may be accepted too (to verify).
- **Result:** the centre point.

### 2.18 Point at Edge and Plane

- **Where:** CONSTRUCT > Point at Edge and Plane; Type = Point, Method = At
  Edge And Plane.
- **Fields:**
  1. **Extent Type**.
  2. **Line**: linear edge, sketch line or axis.
  3. **Plane**: plane or planar face (or a sketch profile, to verify).
- **Result:** the (extended) intersection point.
- **Errors:** a line parallel to the plane fails. (to verify)

### 2.19 Point Along Path

- **Where:** CONSTRUCT > Point Along Path; Type = Point, Method = Along Path.
- **Fields:**
  1. **Path**: edge, sketch line, curve, or chain of connected edges;
     **Tangent Chain** checkbox.
  2. **Extent Type**:
     - **Proportional**: 0 to 1 along the path; follows path changes.
     - **Physical**: a length; stays at a fixed distance.

  3. **Distance**: manipulator handle along the path, or a typed value. It
     can be dragged past the end of the path; on a chain it continues past
     the last segment until dragged back.

### 2.20 User Coordinate System (UCS)

- **Where:** Design > CONSTRUCT > User Coordinate System (UCS). The dialog
  is titled **UCS**.
- **Steps and fields:**
  1. Click a **snap** point in the canvas for the origin.
  2. **Alignment**: X Angle, Y Angle, Z Angle (rotation about each axis)
     and Offset X, Offset Y, Offset Z (translation), entered here or set
     with the canvas handles.
  3. **Axis Alignment** (optional): **Z Axis** = an edge or face to align
     Z with; **X Axis** = an edge or face to align X with.
  4. Hover a face and hold Ctrl/Command to snap to points on that face.
  5. OK.

- **Result:** the UCS appears in the canvas and in the browser
  **Construction** folder. It is used by assembly constraints and
  manufacturing setups.

### 2.21 Construction geometry in the browser, timeline and canvas

- **Browser:** construction planes, axes, points and UCSs go into the
  **Construction** folder of the active component. (For planes, axes and
  points: to verify.)
- **Default names:** Plane1, Axis1, Point1, ... in creation order.
  (to verify)
- **Visibility:** each item and the folder have a light-bulb toggle.
  (to verify)
- **Plane names:** construction and origin plane names show on the canvas,
  with a show/hide setting.
- **Timeline:** every construction feature adds a timeline icon (plane, axis
  or point glyph). Double-click it to edit.
- **Display:**
  - A plane draws as a translucent, bordered rectangle. With Resize =
    Default it is sized to its defining geometry; Extended fills the view.
  - The display size of a Default plane can also be changed by dragging
    its edge outside sketch mode. (to verify)
  - Axes draw as dashed lines; points as small markers. (to verify)
- **Lost references:** when an input disappears (for example after editing
  an upstream feature), the construction feature shows the warning/error
  state (0.5) and keeps its last good placement. (to verify)

---

## 3. INSPECT

### 3.0 Analysis conventions

- The analyses (Curvature Comb, Zebra, Draft, Curvature Map, Isocurve,
  Environment Map, Accessibility, Minimum Radius, Section, Center of Mass)
  are stored as items in the browser's **Analysis** folder, not in the
  timeline. (The "not in the timeline" part to verify.)
- Each analysis item has a visibility icon. Right-click it for **Edit**
  (reopens the dialog with its selection set and settings) and **Delete**.
- Analyses are associative: they update as the model changes, or as bodies
  move (Accessibility).
- **Cancel** reverts the command; for Environment Map the body appearance
  returns to the design settings.
- The colour-map analyses share **Opacity** (0-100 %) and **High Quality**
  (better display, possibly slower).
- Measure and Interference are not stored in the browser. (to verify)

### 3.1 Measure

**Where:** Design (also Generative Design, Simulation, Manufacture) >
INSPECT > Measure. **Shortcut:** `I`. Measure can run
while another command is open, without ending it. (to verify)

**Dialog fields in order:**

| # | Field | Control | Values | Default | Notes |
|---|-------|---------|--------|---------|-------|
| 1 | Selection Filter | icon buttons | Face/Edge/Vertex, Body, Component | Face/Edge/Vertex (to verify) | limits what can be picked |
| 2 | Precision | dropdown | number of decimal places | 3 decimals (to verify) | applies to every displayed value |
| 3 | Secondary Units | dropdown | a second unit shown in parentheses | none (to verify) | |
| 4 | Clear Selection | restart icon | clears the selection set to measure again | | |
| 5 | Show Snap Points | checkbox | shows snap points while hovering. Ctrl/Command locks to snap points; Shift hides them | off (to verify) | only with Face/Edge/Vertex filter |
| 6 | Results | read-only rows | Distance (minimum distance between the two selections), Angle (between non-parallel 2D objects, lines or faces), and for two circular objects the centre distance plus minimum and maximum distances based on diameter | | |
| 7 | XYZ Delta | dropdown | None, Component 1 Coordinate System, Component 2 Coordinate System, Global Coordinate System (aligned to the parent component) | None (to verify) | between the two selections (whether for vertex selections only: to verify) |
| 8 | Selection 1, Selection 2 | read-only sections | per-entity info (table below) | | |
| 9 | Close | button | | | Measure has no OK/Cancel (to verify) |

**Per-entity information (Selection 1/2)**:

| Selected object | Values shown |
|-----------------|--------------|
| sketch point, vertex | X, Y, Z position |
| sketch line, fit-point spline, open edge | Length |
| sketch arc | Length, Radius, Diameter |
| square (polygonal) sketch profile or face | Area, Loop Length |
| closed circular sketch profile, circular face | Area, Loop Length, Center X/Y/Z |
| circular edge | Length, Radius, Diameter, Center X/Y/Z |
| non-circular face | Area, Loop Length |
| cylindrical face, fillet face | Radius, Diameter, Area, Loop Length |
| body | (none) |
| component | (none) |

**Interaction:**

- Hovering a result value highlights that measurement in the canvas;
  clicking a value copies it to the clipboard.
- The canvas shows a dimension-style line between the closest points, with
  the value. (to verify)
- After two selections, picking a third object starts a new measurement with
  it as Selection 1. (to verify)
- Units follow the document units unless Secondary Units is set (the
  primary unit rule to verify).
- A Center of Mass glyph (3.12) can be measured to and from.

**Timeline/browser:** none. **Errors:** none; unsupported picks are simply
not selectable under the current filter. (to verify)

### 3.2 Interference

**Where:** Design or Simulation > INSPECT > Interference. It needs two or
more bodies or components.

**Dialog fields in order:**

| # | Field | Control | Values | Default |
|---|-------|---------|--------|---------|
| 1 | Objects to check (label to verify) | selection | bodies or components | empty |
| 2 | Include Coincident Faces | checkbox | also report touching faces as zero-volume groups | off (to verify) |
| 3 | Compute | button | runs the check | |
| 4 | Cancel | button | closes without changes | |

**Outcomes of Compute**:

1. Nothing overlaps (and either coincident faces are off, or none exist): a
   pop-up says **"No interferences detected."**
2. Only touching faces exist: the **Interference Results** dialog lists only
   zero-volume groups. This is normal.
3. Overlaps exist: Interference Results lists groups with positive volume,
   plus zero-volume coincident groups when that option is on.

**Interference Results dialog**:

- One row per group: group number, the two bodies or components, and the
  volume (for example 13.174 mm³). Coincident-face groups show zero volume
  and greyed names.
- **Show All Interferences** (default **on**): highlights every group in a
  different colour, with coincident faces as outlines. With it off, clicking
  a row highlights that group only.
- Removal, only in **direct modelling** in the Design workspace (Solid,
  Surface, Form) and in Simulation's Simplify environment:
  - a **Remove Volume** column (checked for every group by default);
  - **Target (Cut)** and **Tool (Keep)** columns with a swap button. The
    target loses the overlapping material and the tool keeps it;
  - **OK** cuts the volumes. Zero-volume groups are unaffected.
- In a parametric design the tool only reports overlaps: no Remove Volume
  column.
- Results can be turned into new components, for example with a **Create
  Components** / **Create Bodies** checkbox (the control's name and
  placement to verify).

**Timeline/browser:** detection adds nothing. Removal (direct modelling)
changes the bodies. (to verify)

### 3.3 Curvature Comb Analysis

- **Where:** Design > INSPECT > Curvature Comb Analysis.
- **Fields in order:**
  1. **Edges**: body edges, multiple allowed.
  2. **Density**: teeth per edge, 2-100.
  3. **Scale**: relative comb height.
  4. OK / Cancel.

   Defaults (to verify).
- **Display:**
  - A comb of sample lines normal to each edge, with length proportional to
    curvature, and an envelope curve joining the tips.
  - The comb can follow one edge or the transitions across connected edges.
- **Sketch curves:** the tool does not apply to sketch curves. For those,
  right-click the curve > **Toggle Curvature Display** opens Setup Curvature
  Display (density, scale); toggle again to hide.
- **Result:** an Analysis folder item (3.0).

### 3.4 Zebra Analysis

- **Where:** Design > INSPECT > Zebra Analysis.
- **Fields in order:**

  | # | Field | Values | Default |
  |---|-------|--------|---------|
  | 1 | Body | bodies to analyse (solid, surface, form, mesh) | empty |
  | 2 | Direction | Vertical, Horizontal | Vertical |
  | 3 | Repeats | 1-100 stripes | 20 |
  | 4 | Opacity | 0-100 % | 100 |
  | 5 | Lock Stripes | checkbox: stripes stay fixed on the body as the view moves | off |
  | 6 | High Quality | checkbox | off |
- **Reading the stripes:**
  - Stripes shift as you orbit or zoom unless locked.
  - Misaligned stripe edges at a boundary mean position continuity only
    (G0); aligned but kinked means tangent (G1); smooth throughout means
    curvature continuous (G2).
  - The analysis can stay on while editing, showing changes live.

- **Result:** an Analysis folder item.

### 3.5 Draft Analysis

- **Where:** Design > INSPECT > Draft Analysis.
- **Fields in order:**

  | # | Field | Values | Default |
  |---|-------|--------|---------|
  | 1 | Body | bodies | empty |
  | 2 | Direction | click it, then pick an edge, axis or face to set the pull direction | empty |
  | 3 | Draft Angle | start and stop angle sliders for the gradient | -2.0° to 2.0° |
  | 4 | Tolerance Zone | toggle that shows a tolerance gradient | (to verify) |
  | 5 | Tolerance | start and stop angles of the tolerance | (to verify) |
  | 6 | Opacity | 0-100 % | (to verify) |
  | 7 | High Quality | checkbox | off (to verify) |
- **Colours:**
  - **Green**: draft at or above the high value.
  - **Blue**: at or below the low value.
  - **Red**: between them (insufficient draft).
  - Use the colours to find the parting line, zero-draft areas and
    undercuts.

- **Result:** an Analysis folder item.

### 3.6 Curvature Map Analysis

- **Where:** Design > INSPECT > Curvature Map Analysis.
- **Fields in order:**

  | # | Field | Shown when | Values |
  |---|-------|------------|--------|
  | 1 | Body | always | body |
  | 2 | Type | always | Gaussian (product of U and V curvature), Principal Minimum (lowest curvature), Principal Maximum (highest curvature) |
  | 3 | Display | Gaussian | Smooth (blended) or Bands (hard steps) |
  | 4 | Scale | Gaussian | gradient scale |
  | 5 | Maximum Limit | Principal Minimum | curvature threshold in design units |
  | 6 | Minimum Limit | Principal Maximum | curvature threshold in design units |
  | 7 | Opacity | always | 0-100 % |
  | 8 | High Quality | always | checkbox |

  The default Type is Gaussian; the other defaults are (to verify).
- **Colours:**
  - Gaussian: red/orange/yellow positive, green flat in one or both
    directions, blue/indigo/violet negative.
  - Principal Minimum and Principal Maximum: green meets the limit, red
    exceeds it.

- **Result:** an Analysis folder item.

### 3.7 Isocurve Analysis

- **Where:** Design > INSPECT > Isocurve Analysis.
- **Fields in order:**
  1. **Bodies/Faces**.
  2. **Type**: U and V, U, V.
  3. **Isocurves**: count per direction.
  4. **Curvature Combs**: checkbox, a comb along each isocurve.
  5. **Density**: comb teeth.
  6. **Scale**: comb scale.

   Defaults (to verify).
- **Result:** an Analysis folder item. (to verify)

### 3.8 Environment Map Analysis

- **Where:** Design > INSPECT > Environment Map.
- **Fields in order:**
  1. **Bodies**: required; the selection gets a temporary chrome look.
  2. **Environment**: list of standard HDR environments; some download on
     first selection.
  3. **Rotate**: slider or degrees; works like Render's environment
     rotation.
  4. **Mirror finish**: on by default; off keeps the chrome without the
     reflection.

- **OK/Cancel:** OK keeps the analysis active in the Analysis folder until
  hidden. Cancel reverts the appearance to the design's settings.

### 3.9 Accessibility Analysis

- **Where:** Design > INSPECT > Accessibility Analysis.
- **Fields in order:**
  1. **Bodies**.
  2. **Direction**: click it, then pick an edge, axis or face.
  3. **Change Direction**: Direction 1, Direction 2, Both Directions; the
     canvas arrows do the same.
  4. **Opacity**.

- **Colours:** green = reachable from the direction, red = not reachable
  (undercuts; checks 3-axis machinability).
- **Updates:** with several bodies, the analysis updates live as any of them
  moves.
- **Result:** an Analysis folder item.

### 3.10 Minimum Radius Analysis

- **Where:** Design > INSPECT > Minimum Radius Analysis.
- **Fields in order:**
  1. **Bodies**.
  2. **Maximum Tool Radius**.
  3. **Minimum Radius**.
  4. **Opacity**.
  5. **Sharp Curves**: checkbox that includes sharp curves.

   Defaults (to verify); the values are in design length units
   (to verify).
- **Colours:** concave faces whose curvature is tighter than the minimum
  radius show red, so tool sizes for holes and fillets can be chosen.
- **Result:** an Analysis folder item.

### 3.11 Section Analysis

- **Where:** Design > INSPECT > Section Analysis.
- **Fields in order:**

  | # | Field | Values | Default |
  |---|-------|--------|---------|
  | 1 | Faces / Cut Plane | a planar object: origin plane, construction plane or planar face | empty |
  | 2 | Distance | offset along the plane normal (arrow manipulator or value) | 0 (to verify) |
  | 3 | Angle(s) | tilt of the cut plane (rotation manipulators or values) | 0 (to verify) |
  | 4 | Flip | reverses which side is shown | off |
  | 5 | Section Color | **From Component** (each section coloured by its component) or **Custom** (swatch or RGB) | From Component |
  | 6 | Show Hatch | diagonal hatch on cut faces | on |
  | 7 | OK / Cancel | | |
- **Behaviour:**
  - While visible, a section cuts every component it passes through
    (display only; geometry is untouched; the display-only part to
    verify).
  - Several analyses can exist; switching visibility switches views.
    Whether more than one section can be visible at once is (to verify).
- **Browser:** an Analysis folder item with visibility, Edit and Delete.
  Delete removes it and its effect.

### 3.12 Center of Mass

- **Where:** Design > INSPECT > Center of Mass.
- **Fields:**
  1. **Selection**: components or solid bodies.
  2. OK.

- **Result:**
  - A glyph at the centre of mass of the selection. Clicking it shows its
    global coordinates.
  - The glyph is associative: it moves as the geometry changes.
  - It is an Analysis folder item: right-click > Delete, Hide/Show. Hidden
    items are excluded from other model calculations.
  - Measure (3.1) can measure to and from it.
  - Its calculation can slow other tools; hide the browser node to avoid
    that.

- The density comes from the physical material (1.16). (to verify)

### 3.13 Display Component Colors (component colour cycling)

- **Where:** INSPECT > Display Component Colors; shortcut `Shift+N`.
- **Behaviour:**
  - Toggles a distinct colour per component in the canvas, browser and
    timeline.
  - A feature that affects several components shows a swatch for each.
  - Physical materials and appearances are hidden while it is on.

- **Cycle Component Color:** right-click a component in the browser > Cycle
  Component Color gives it the next colour.
- **Swatches:** Timeline settings > **Component Color Swatch** shows or
  hides swatches in the browser and timeline even while canvas colours are
  off.

### 3.14 Display Mesh Face Groups

- **Where:** INSPECT > Display Mesh Face Groups; shortcut `Shift+F`.
- **Behaviour:** shows or hides face groups on mesh bodies. While shown,
  component colours, materials and appearances on those bodies are hidden.
   Relevant only once DeuteriumCAD has mesh bodies (checklist §4).

### 3.15 Validate

- **Where:** Design > INSPECT > Validate, Solid or Surface tab, direct
  modelling only.
- **Purpose:** checks imported models, repairs bad surfaces where it can and
  stitches surfaces into quilts or solids.
- **Fields:**
  1. **Validate Surfaces**: selection.
  2. **Tolerance**.
  3. **Checking Level**: **Basic** checks topology, geometry and
     uncertainty; **Standard** adds intersecting and overlapping faces.

---

## 4. DeuteriumCAD mapping

Status values:

| Status | Meaning |
|--------|---------|
| **OK** | DeuteriumCAD matches the target behaviour |
| **PARTIAL** | the capability exists with different inputs or missing options |
| **WRONG** | DeuteriumCAD does something that contradicts the target behaviour and must change |
| **GAP** | nothing exists |

Commands are from `crates/cad-api/src/commands.rs`; UI facts are from
`crates/cad-app/src/{app.rs,ui.rs,dialogs.rs}` as of commit `bc67675`.

### 4.0 Shared conventions

| Target behaviour | DeuteriumCAD today | Status |
|------------------|---------------|--------|
| Toolbox search on `S` (0.2) | command palette on `Space` (`dialogs.rs` palette, `cad_api::matching_commands`); the checklist records `Space` as a deliberate choice | PARTIAL (key differs by design) |
| `Space` = repeat last command; right-click > Repeat <command> | `Space` opens the palette; no repeat item | WRONG / GAP (decide whether to keep `Space` for the palette; add Repeat to the context menu either way) |
| `Q` = Press Pull | `Q` runs Press Pull (`model.press_pull`): a face → Offset Face, an edge → Fillet, the active or a selected sketch → Extrude; nothing selected: the status bar asks for a face, edge or sketch (G-1; audit 2026-10) | OK |
| `F` = Fillet (Fit is on the navigation bar / `F6`) | `F` starts Fillet (`model.fillet` on the selected edges; nothing selected: the status bar asks for edges; in a sketch it does nothing); Fit is `F6`, the navigation bar and the view menu of the navigation gizmo (G-2; audit 2026-10) | OK |
| `M` Move/Copy, `I` Measure, `A` Appearance, `Ctrl+B` Compute All, `Shift+N` component colours, `Shift+F` mesh face groups | `I` starts Measure; the others are unbound | PARTIAL |
| `V` toggle visibility of the selection (0.7) | `V` hides the selected bodies, sketches and construction planes, or shows them if none is shown (model mode); Hide / Show in the viewport, browser and timeline context menus | OK (the rule for mixed selections to verify) |
| `1`/`3` = window/paint selection | `1`/`2`/`3` = shaded / shaded+edges / wireframe | WRONG (conflict; decide before adding selection modes) |
| `Delete` deletes the selection | `Del`/`Backspace` deletes the selected sketch entities, feature or bodies | OK (but body semantics differ, see 4.1 Delete) |
| Ribbon groups: MODIFY holds Press Pull...Compute All; Mirror and Patterns are in CREATE; Change Parameters is in MODIFY | `ui_design.rs` has these groups: Mirror and the patterns in CREATE, Change Parameters and Compute All in MODIFY | OK |
| Pre-selection fills the first matching field | `bodies_or_selection` for `model.move`, `model.mirror` and the patterns (bodies selected as bodies); Extrude uses the active/selected sketch, else the selected planar faces; Fillet and Chamfer the selected edges and faces, Shell, Draft, Offset Face the selected faces | OK |
| Dialog: live preview, OK commits one undo step, Cancel discards | `Dialog::FeatureEdit` creates the feature first (`created`); OK collapses the command and every change made in the dialog into one undo step (`collapse_undo(undo_depth)`, fixed in the 2026-10 audit: each field change used to be its own step), Cancel rolls back to `undo_depth` | OK (different mechanism, same result) |
| Enter = OK in command dialogs | `Enter` with no value box focused is OK in `FeatureEdit` (in a value box it applies the value; the next `Enter` is OK); not in sketch mode (G-6) | OK |
| Esc = Cancel | `CadApp::escape` cancels the open dialog | OK |
| Selection fields inside dialogs (pick, count, ×, active field, auto-advance) | `crate::selector` (7.5): a field per input showing "Select" or its count, the active one taking the clicks, a click on a field activating it; Extrude/Revolve profiles keep `picking_profiles` (faces too for Extrude) | PARTIAL (no × clear button, no auto-advance) |
| Floating canvas value boxes and drag manipulators | the manipulators of chapter 8 (`cad_app::manipulator`, anchors from `feature.handles`): a handle to drag for the dialogs' distances and angles, the value shown by the hot handle and in the dialog's field | PARTIAL (no floating value box to type in) |
| Expressions with units in every numeric field | `expr` parameters accept numbers, units and parameter names | OK (syntax gaps in 4.1, Parameters) |
| Inline `Name = expression` in a value field creates a favourite parameter | the palette accepts `name = value` to set a parameter (`dialogs.rs:1211`); feature fields do not | PARTIAL |
| Every feature value is a model parameter | no model parameters | GAP |
| Failed feature kept in the timeline, yellow/red, Review Warning | `FeatureStatus::{Warning, Error}` with messages, shown in the dialog and messages panel; failed features pass bodies through | OK / PARTIAL (no Review Warning item) |
| Edit Feature by double-click | double-click opens `FeatureEdit`; `feature.edit` patches fields | OK (most new fields are missing; see per tool) |
| Repeat last command (marking menu) | palette shows recents | PARTIAL |
| Tangent Chain default on | Fillet and Chamfer `tangent_chain` (default on, the dialog's box), expanded at every regeneration; `select.chain` | OK (Shell and Draft have no tangent chain) |

### 4.1 MODIFY

| Target tool / option | DeuteriumCAD today | Status |
|----------------------|---------------|--------|
| **Press Pull** (profile → Extrude, edge → Fillet, face → Offset Face) | `model.press_pull` (key Q): selected faces → an Offset Face feature, edges → a Fillet, the active or a selected sketch → Extrude (no longer the last sketch of the timeline when nothing is selected); the dialog of what it makes has its handle to drag: Offset Face's arrow, Fillet's knob, Extrude's arrow (chapter 8) | OK |
| **Fillet** (all types, options and parameters) | `model.fillet` (`cad_model::blend`): constant radius on a set of edges of one body (faces add their edges), a `Blend` timeline feature editable by `feature.edit` (`radius` is a model expression); Tangent Chain on by default; convex edges cut, concave edges filled; straight edges between planes and circular edges between coaxial planes, cylinders and cones. Variable / chord-length / asymmetric radius, rolling-ball vs setback corners, G2, rule and full-round fillets are missing; edges meeting at a vertex are blended independently (no corner patch) | PARTIAL |
| **Chamfer** (all types, corner types, flip, sets) | `model.chamfer`: Equal Distance, Two Distances (`distance2` on the edge's second face) and Distance and Angle, `flip` swapping the faces (also on a single straight edge between planes, whose tool construction used to ignore it), same edge support as Fillet; distance handles to drag (chapter 8); Miter / Blend corners and multiple sets are missing | PARTIAL |
| **Shell** (faces/body, Inside/Outside/Both, thicknesses, Sharp/Rounded) | `model.shell` (`cad_model::tweak::shell`): open faces or a closed hollow of a body, Inside or Outside, one thickness, on bodies of planes, cylinders, cones, spheres, tori and revolved or extruded splines (seams, points on the axis, such bodies joined); a `FaceEdit` timeline feature (Shell1) | PARTIAL (no Both, no per-face thickness, sharp corners only; an opening or junction that the offset carries onto another face is refused) |
| **Draft** (Fixed Plane, Parting Line, sides, flip) | `model.draft`: Fixed Plane (`neutral`: an origin or construction plane or planar face), one angle, Flip Pull Direction; planar faces and cylinders along the pull (they become cones). From the ribbon the selection is read: a face square to all the others is the pull direction when it is the only one (two walls at a corner are both drafted, pulled along the origin plane square to them); the dialog's **Pull Direction** is always shown (an origin plane, or Select a plane or planar face in the viewport) | PARTIAL (no Parting Line, no two sides) |
| **Scale** (uniform/non-uniform about a point) | `model.scale`: uniform, about a point (default the bodies' middle), a timeline feature with a factor expression; dialog Scale Factor and Point | PARTIAL (no non-uniform) |
| **Combine** Target Body / Tool Bodies | `model.combine` `target`, `tools` | OK |
| Combine Operation Join / Cut / Intersect | `operation` = `join` (default) / `cut` / `intersect`; `new` is refused, by `model.combine` and by `feature.edit` (CB-6); the dialog offers join, cut and intersect only | OK |
| Combine Keep Tools | `keep_tools` (default false) | OK |
| Combine New Component | no components | GAP |
| Combine Objects To Cut (Auto-Select / "# Bodies", edit-time, Cut only) and the visible-bodies rule | none | GAP |
| Combine mesh-assisted fallback for near-coincident geometry | none (boolean either succeeds or fails) | GAP |
| Combine edit later | `feature.edit` `operation`, `keep_tools`, `tools` (the old key `targets` still works) and `target`; an empty tool list or the target among the tools is refused | OK |
| **Offset Face** | `model.offset_face` (`cad_model::tweak`): the faces move along their normals and the faces around them extend or shrink (planes, cylinders, cones, spheres, tori, B-splines); refused when a face would vanish | OK |
| **Replace Face** | `model.replace_face`: `target` a face of another body, a construction plane or an origin plane (MODIFY > Replace Face: the faces, then the target face or plane in the selection) | OK (no Tangent Chain) |
| **Split Face** | `model.split_face`: by a plane (origin, construction or planar face; MODIFY > Split Face asks for it after the faces), selected faces only, others gain a vertex at most (`cad_model::boolean::imprint`). Extension: **Offset** moves the cut along the plane's normal, and a **line** tool (straight edge, axis) cuts through it at an **Angle** (Plane at Angle convention: 0° is the line's reference plane); both are expressions, editable later. The dialog, when the tool starts and when the feature is edited, has **Offset** (0 mm) and, once the Splitting Tool is a line, **Angle** (0 deg); the canvas has an Offset arrow and an Angle arc (8.1, MAN-19 to MAN-21) | PARTIAL (no sketch or surface tools, no Split Type) |
| **Split Body** | `model.split_body`: by a plane or planar face, both parts kept (the body keeps the side the plane faces); MODIFY > Split Body asks for the plane after the body, or takes a selected straight edge or axis. Extension: the same **Offset** and **Angle** as Split Face, in the same dialog fields and with the same handles | PARTIAL (no sketch or surface tools) |
| Split Body **Extend Splitting Tool(s)** (on by default, SB-2, SB-3) | none: a planar face or construction plane cuts as the whole unbounded plane, so it always crosses the body (as Extend on would); it matters once sketch and surface tools exist | GAP (no checkbox) |
| **Silhouette Split** | `model.silhouette_split`: Split Faces Only along spheres' and cylinders' outlines for a view direction (the dialog starts from the camera's axis); a sphere seen square to its axis (the outline through its poles) is refused at once with the reason | PARTIAL (no Split Solid Body; no cones, tori, B-splines; no split through a sphere's poles) |
| **Move/Copy**, Move Object = Bodies | `model.move` `bodies` (or the selection) | OK |
| Move Object = Components / Faces / Sketch Objects | none (no components; no face move; only `sketch.move_point` for one point) | GAP |
| Free Move (X/Y/Z distance + X/Y/Z angle) | `translation` + **one** rotation (`axis_origin`, `axis`, `angle`) | PARTIAL |
| Translate (Component XYZ / Design XYZ / Pick Direction) | `translation` is a plain `vec3` of numbers in world coordinates: no expressions, no component frame, no picked direction | PARTIAL |
| Rotate (Axis = picked edge/axis, Angle) | `axis_origin` + `axis` vectors, `angle` expression | PARTIAL (no picked axis) |
| Point to Point; Point to Position (Coordinate Space, Reset Position) | none (an agent can compute a translation itself) | GAP |
| Set Pivot | the rotation centre is `axis_origin` (the dialog's Axis Point, which the GUI starts at the middle of the selection, where the triad stands); no pivot pick | PARTIAL |
| Create Copy | `model.move` `copy`: the bodies stay, moved copies are new bodies (names derived under the Move feature); the dialog's Create Copy check box; editable later (MV-6) | OK |
| Capture Position | no components or joints | GAP |
| Manipulator triad (arrows, rings, planar squares, value boxes, snapping increments) | X, Y and Z arrows at the middle of the bodies and a ring about the rotation axis through the Axis Point (chapter 8, MAN-11); Shift snaps to the grid step and to 5° | PARTIAL (no planar squares, no free-move centre, one ring, no value boxes) |
| Move edit later | `feature.edit` patches `translation`, `angle`, `axis`, `axis_origin` and `copy`; the dialog labels the angle "Rotation (about the axis)" | OK (no picked axis in the dialog) |
| **Align** (From/To: point, line, plane, circle, coordinate system; Flip; Angle +90°) | `model.align`: an Align timeline feature following its references: point, line (edge, axis, circle axis with centres meeting) and plane (faces facing; Flip) | PARTIAL (no coordinate systems, no +90° steps) |
| **Delete** (permanent, no timeline feature) | `edit.delete` (the Delete key, MODIFY > Delete, the right-click Delete): Remove features for bodies, features with their dependents after a question, faces of a surface (any face on the SURFACE tab) deleted without healing; one undo step for all (7.7) | WRONG (no destructive Delete without a timeline feature) |
| **Remove** (timeline Remove feature per body) | MODIFY > Remove runs `body.delete` (title Remove Body) for the selected bodies: a "Remove <body>" feature per body, labelled Remove in the timeline and dialogs, one undo step for the command; its dialog has no fields (DL-1, DL-3) | OK (the command keeps the name `body.delete`) |
| Delete Face with healing | none: `edit.delete` refuses a solid's face on the SOLID tab and names the alternatives; without healing `surface.delete_face` | GAP |
| Delete timeline feature | `feature.delete` | OK |
| **Physical Material**, **Appearance**, **Manage Materials** | `material.list` / `material.assign` / `material.appearance` / `material.define` and MODIFY > Physical Material, Appearance and Manage Materials windows: 27 library materials (Steel by default), materials defined in the design, paints and finishes; `body.info` `mass_g` follows the density; one undo step, no timeline feature (MA-1, MA-4); an unknown name lists the keys it could mean | PARTIAL (no per-face appearance, no textures) |
| **Change Parameters** dialog | `app.parameters` (desktop) opens a table with Name, Expression, Value, Comment and a delete button; `parameter.set/remove/rename/list` | PARTIAL |
| Parameters: Unit column, Parameter column, favourite star | none | GAP |
| Parameters: model parameters per feature | none | GAP |
| Parameters: Favorites, Filter User/Favorite, Search, column sort, Sort In Timeline Order | none | GAP |
| Parameters: + User Parameter dialog (Name, Unit, Expression, Comments) | inline add row with name and expression only | PARTIAL |
| Parameters: Automatic Compute toggle and Apply | always recomputes on focus loss | PARTIAL |
| Parameters: rename from the dialog | `parameter.rename` rewrites references; the dialog shows names as labels and cannot rename | PARTIAL |
| Parameters: refuse deleting a referenced parameter | `parameter.remove` refuses: "parameter 'w' is used by Box1; change those expressions first" | OK |
| Parameters: Import/Export CSV | none | GAP |
| Name rules (adds `"`, `$`, `°`, `µ` to letters/digits/underscore) | letters, digits, `_`; must start with a letter or `_` | PARTIAL |
| Expression operators `+ - * / ^ ( )` | supported | OK |
| `%`, comparisons, `if`, `and`/`or`/`not` | none | GAP |
| `;` as the argument separator | `;` and `,` both separate arguments (`expr.rs`) | OK |
| Constants `PI`, `E`, `Gravity`, `SpeedOfLight` | `pi` (lowercase) only | PARTIAL |
| Functions | has `sin cos tan asin acos atan atan2 sqrt abs floor ceil round min max pow`; missing `cosh sinh tanh acosh asinh atanh sign exp ln log random` | PARTIAL |
| Units: length `mm cm m hm micron µ in " ft yd mi nauticalMile mil`, angle `rad deg ˚ grad`, No Units, Text, other unit types | `mm cm m in inch ft deg rad` | PARTIAL |
| Text parameters | none | GAP |
| **Compute All** (`Ctrl+B`, full recompute) | `document.regenerate` `full: true` forgets the cached results (except above the freeze bar) and recomputes every feature; MODIFY > Compute All and `Ctrl+B` run it and the status bar says how many features in how long (G-5) | OK |
| **Convert** (mesh/form body) | `io.import` with `as_solid` turns STL into a faceted polyhedral solid at import | PARTIAL (faceted at import only) |

### 4.2 CONSTRUCT

| Target tool / option | DeuteriumCAD today | Status |
|----------------------|---------------|--------|
| Unified Construction Geometry dialog (Type, Method; switching keeps selections) | every CONSTRUCT entry opens a Construction Geometry dialog (`cad-app/src/construct_ui.rs`) with a selection field per input, filled from the selection and then by clicks; Type and Method cannot be switched inside it. An input that cannot work keeps the dialog open with the reason and adds nothing to the timeline; the feature dialog that follows is one undo step on OK and none on Cancel | PARTIAL |
| Offset Plane: Plane = planar face / origin / construction plane | `model.plane_offset` `base` (`XY`/`YZ`/`ZX`, plane feature id, `body/face`) | OK |
| Offset Plane: Extent = Distance | `distance` (expr) | OK |
| Offset Plane: Extent = To Object (vertex/sketch point) | `to` (vertex, sketch point, construction point, location); `distance` then offsets from it | OK |
| Offset Plane: Offset field, Resize Default/Extended, distance arrow | none | GAP |
| Offset Plane edit later | `feature.edit` `distance`, `base`, `to` | OK |
| Plane at Angle: Line = picked edge/axis/sketch line | `model.plane_angled` `line` (straight edge, sketch line, origin or construction axis); 0° lies in the line's reference plane (the edge's planar face, the sketch) | OK |
| Plane at Angle: Angle, Offset, Resize | `angle` (expr); no Offset or Resize | PARTIAL |
| Tangent Plane (Face, Reference Object, Angle) | `model.plane_tangent` (cylinder, cone, sphere, torus; `reference` point or plane; `angle` about the axis) | OK (no Offset) |
| Midplane | `model.plane_midplane`: parallel inputs give the halfway plane, meeting ones the bisector through the wedge | OK |
| Perpendicular Plane (Face/Plane, Plane Direction U/V, Reference Object, Distance) | `model.plane_perpendicular` (`at` location or point, `plane_direction`, `distance`) | PARTIAL (no Extent To Object) |
| Plane Through Two Edges, Plane Through Three Points | `model.plane_two_edges` (coplanar check), `model.plane_three_points` (first point the origin, collinear check) | OK |
| Plane Along Path (Proportional / Physical, past the ends) | `model.plane_along_path` (`type` proportional / physical; continues along the end tangents); on an axis the distance is a length from its origin whatever the type; To Object and Tangent Chain | PARTIAL (one edge or sketch curve, no chains) |
| Axes: Through Cylinder/Cone/Torus, Perpendicular to Face, Through Two Planes, Through Two Points, Through Edge | `model.axis_cylinder` (also a circular edge), `model.axis_perpendicular`, `model.axis_two_planes`, `model.axis_two_points`, `model.axis_edge`; drawn dashed, sized to their inputs, pickable | OK (no Resize) |
| Points: At Vertex (snap points), Through Two Edges, Through Three Planes, At Center, At Edge and Plane, Along Path | `model.point_vertex` (vertices, sketch points, locations; no snap points on faces), `model.point_two_edges`, `model.point_three_planes`, `model.point_center` (circular edges, sketch circles/arcs, sphere and torus faces), `model.point_edge_plane`, `model.point_along_path`; drawn as small crosses, pickable | OK (snap points PARTIAL) |
| UCS (origin, X/Y/Z angles, offsets, Z and X axis alignment) | `model.ucs` (`origin`, `z_axis`, `x_axis`, `angles`, `offsets`): a frame whose XY plane works as a plane everywhere; drawn as an RGB triad; dialog fields X/Y/Z Angle and Offset X/Y/Z | OK (no canvas handles, Ctrl face snapping) |
| Construction folder in the browser, light bulbs, default names | the browser has Origin, Bodies, Sketches and Construction folders; every body, sketch, construction plane and origin plane or axis has a light bulb, and so does every folder (it sets all its items; inherited folder visibility is not modelled); plane, axis, point and UCS features are `Plane1`, `Axis1`, `Point1`, `UCS1`, ... in the browser's Construction folder with light bulbs, in the timeline too (`feature.visibility`) | OK |
| Plane names on the canvas | not checked | (verify) |
| Pattern and mirror of construction geometry | patterns and mirror take bodies only | GAP |

### 4.3 INSPECT

| Target tool / option | DeuteriumCAD today | Status |
|----------------------|---------------|--------|
| **Measure** dialog (Selection Filter, Precision, Secondary Units, Clear Selection, Show Snap Points, Results, XYZ Delta, Selection 1/2) | the Measure window (`I`, INSPECT > Measure): Precision, Clear Selection, Results with click-to-copy values, two selections (`inspect.measure`) | PARTIAL (no selection filter, secondary units or snap points) |
| Measure distance/angle/minimum distance between two entities; edge length, radius, diameter, loop length; vertex XYZ | `inspect.measure` (`cad_brep::measure`) | OK |
| Click a value to copy; hover to highlight | click a value in the Measure window to copy it; no hover highlight | PARTIAL |
| **Interference** (Compute, groups, volumes, coincident faces, Show All, Remove Volume in direct mode) | `inspect.interference` (`cad_model::interference`): bodies tessellated once, every pair whose boxes meet intersected in parallel, each overlapping pair with its shared volume; `coincident` (and the window's Include Coincident Faces checkbox) also lists touching pairs as zero-volume groups; pairs the kernel cannot intersect (mesh bodies, a sphere that overlaps another body) are listed under `failed`; hidden bodies are left out unless named; the Interference Results window lists the groups, a click selects the two bodies, "No interferences detected." otherwise | PARTIAL (no Show All highlight or Remove Volume) |
| Curvature Comb, Zebra, Draft, Curvature Map, Isocurve, Environment Map, Accessibility, Minimum Radius analyses | `inspect.curvature_comb`, `zebra`, `draft`, `curvature_map`, `isocurve`, `environment_map`, `accessibility`, `minimum_radius` (geometry `cad_brep::analysis`; display `cad-app/src/analysis_view.rs`): colour maps per vertex, zebra stripes and the chrome look per pixel in the shader, combs and isocurves as lines; each opens its dialog with the fields of 3.3-3.10 (live), and answers with numbers (areas by colour, curvature range, smallest concave radius) | OK (no High Quality option; Environment Map has one built-in sky; Isocurve has no combs) |
| **Section Analysis** (cut plane, distance/angle, flip, colour, hatch) | `inspect.section`: XY/XZ (or ZX)/YZ or any plane, distance, flip, hatch; the view is clipped in the shader (body edges too), the cut filled and hatched | PARTIAL (no tilt angle manipulators, section colour from component) |
| **Center of Mass** glyph (associative, Analysis folder) | `inspect.center_of_mass`: the glyph (three circles and axes) at the centre of mass of the bodies, associative, in the Analysis folder; the point and volume are returned | OK (uniform density) |
| Analysis folder in the browser (Edit/Delete/visibility) | the browser's Analysis folder: a light bulb per analysis and for the folder, double-click or right-click Edit (the dialog shows the numbers at once), Delete; analyses are saved with the design (`DocumentDef::analyses`); a dialog is one undo step on OK and leaves none on Cancel or Esc; `opacity` is a percentage | OK |
| **Display Component Colors** (`Shift+N`), Cycle Component Color | INSPECT > Display Component Colors: a colour per component (per body without components), status line on/off | OK (no Cycle Component Color) |
| **Display Mesh Face Groups** (`Shift+F`) | INSPECT > Display Mesh Face Groups: face-group colours of mesh bodies on/off | OK |
| **Validate** (Basic/Standard, tolerance, repair, stitch) | `inspect.validate` (UTILITIES > UTILITY > Validate): `cad_brep::validate` issues and open shells per body, mesh bodies' open and non-manifold edges; `body.info` too (no repair or stitch) | PARTIAL |
| Compare, Feature Statistics, Sensors, Dependencies viewer (extensions beyond the INSPECT tools of chapter 3) | `inspect.compare`, `inspect.feature_stats`, `sensor.add` / `sensor.list` / `sensor.delete`, `feature.dependencies`; windows and folders in the app | OK |

### 4.4 Top 15 gaps, in suggested implementation order

1. **Fillet** (constant radius first, then selection sets, tangent chain,
   chord length, variable radius, rolling ball/setback corners, G2, rule and
   full round). Constant radius exists (`model.fillet`, key `F`); the
   rest is open.
2. **Chamfer** (Equal Distance, Two Distance with Flip, Distance And Angle;
   Chamfer/Miter/Blend corners).
3. **Press Pull** as the profile/edge/face dispatcher, plus **Offset Face**
   for the face path. `Q` currently starts Extrude.
4. **Delete vs Remove semantics.** `body.delete` adds a timeline feature,
   which is the Remove of 1.15. Rename it and add:
   - a destructive Delete with no feature;
   - Delete Face with healing.
5. **Move/Copy completeness:**
   - Create Copy;
   - Point to Point and Point to Position;
   - parametric (expression) translation in the Design or Component frame;
   - three-axis rotation for Free Move, and axes and directions picked from
     edges;
   - the manipulator triad;
   - fix the "Rotation (about Z)" label.
6. **Model parameters:** every feature value listed and editable in
   Parameters under its feature, with Unit column, favourites,
   filters/search/sort and Sort In Timeline Order.
7. **Expression language completeness:**
   - `;` as the argument separator;
   - `%`, comparisons, `if`/`and`/`or`/`not`;
   - `PI`/`E`/`Gravity`/`SpeedOfLight`;
   - the missing functions;
   - the missing length and angle units (`µ`/micron, `yd`, `mi`, `mil`,
     `hm`, `"`, `grad`, `˚`), No Units and Text.
8. **Parameter safety:** refuse deleting a referenced parameter, and allow
   rename from the dialog. Add the + User Parameter dialog (Name, Unit,
   Expression, Comments) and Automatic Compute/Apply.
9. **Shell:** faces to remove or a whole body; Inside/Outside/Both;
   Sharp/Rounded.
10. **Construct breadth:**
    - the unified Construction Geometry dialog;
    - Plane at Angle by picked edge;
    - Midplane, Tangent, Perpendicular, Two Edges, Three Points, Along
      Path;
    - construction **axes** and **points**, which are entirely missing.
11. **Measure** as an interactive tool:
    - minimum distance and angle between two picks;
    - edge length, radius, diameter, loop length, vertex XYZ;
    - Precision;
    - copy on click.
12. **Split Body / Split Face**, including Midplane splits, then Replace
    Face.
13. **Section Analysis** and the browser **Analysis** folder (then Zebra,
    Draft and Curvature Map, which share the colour-map renderer).
14. **Interference** (groups with volumes; coincident faces).
15. **Dialog conventions:**
    - selection fields with count/×/auto-advance;
    - Enter = OK;
    - floating value boxes and drag handles;
    - Tangent Chain;
    - the ribbon layout of 0.1 (Mirror/Patterns in CREATE; Change
      Parameters, Compute All `Ctrl+B` and the materials group in MODIFY);
    - resolve the `1`/`2`/`3` key conflict.

Also missing but lower priority: Draft, Scale, Align, Silhouette Split,
materials/appearances (mass needs density), Convert, UCS, the remaining
analyses, and component colour cycling (needs components).

---

## 5. Acceptance statements

Each statement is Given / When / Then and can become an automated test (API
level, through `cad-api` commands) or a manual check (UI level, marked
"(UI)"). Numbers are stable: append new ones at the end of a group.
Statements resting on (to verify) behaviour are marked †.

### 5.0 Shared conventions (G)

1. **G-1 (UI)** Given model mode with nothing selected, when `Q` is pressed,
   then Press Pull starts and asks for a face, edge or sketch profile (not
   Extrude).
2. **G-2 (UI)** Given model mode, when `F` is pressed, then Fillet starts;
   fit view is reachable from another binding (`F6` or the navigation bar).
3. **G-3 (UI)** Given bodies selected in model mode, when `M` is pressed,
   then Move/Copy opens with Move Object = Bodies and those bodies in
   Selection.
4. **G-4 (UI)** Given model mode, when `I` is pressed, then the Measure
   dialog opens.
5. **G-5** Given a regenerated document, when Compute All runs (`Ctrl+B` in
   the UI), then every feature is evaluated (`reused` = 0) and the bodies
   are identical to the incremental result.
6. **G-6 (UI)** † Given a feature dialog with valid inputs, when Enter is
   pressed with focus outside a text field, then the dialog commits like OK:
   exactly one timeline feature and one undo step are added.
7. **G-7 (UI)** Given a feature dialog started from the toolbar, when Esc is
   pressed, then the dialog closes, the timeline has the same features as
   before and the undo depth is unchanged.
8. **G-8 (UI)** † Given three edges selected in the canvas, when Fillet
   starts, then its Edges/Faces/Features field holds those three edges and a
   preview is drawn.
9. **G-9** Given a feature value field, when `Width = 30 mm` is entered and
   the command is committed, then user-visible parameter `Width` = 30 mm
   exists, is a favourite, and the field's stored expression is `Width`.
10. **G-10** Given a fillet whose edge is consumed by an upstream edit, when
    the document regenerates, then the fillet's status is warning or error
    with a non-empty message and the bodies pass through unchanged.
11. **G-11 (UI)** Given a committed feature, when its timeline icon is
    double-clicked and the dialog is then cancelled, then the feature
    definition and all bodies are unchanged.
12. **G-12** Given a box with one vertical edge rounded (three tangent-
    connected edges along the top: straight, arc, straight), when one top
    edge is picked with Tangent Chain on, then all three edges are selected;
    with it off, only the picked edge.
13. **G-13** Given Tangent Chain on in a later Fillet and an earlier fillet
    edited to add a tangent edge to that chain, when the timeline replays,
    then the later Fillet's set includes the new tangent-connected edge.

### 5.1 Press Pull (PP)

14. **PP-1** Given a closed sketch profile, when Press Pull picks it, then
    the Extrude dialog takes over and committing adds an Extrude feature
    (no "Press Pull" feature exists in the timeline).
15. **PP-2** Given a box edge, when Press Pull picks it and commits radius
    2 mm, then a Fillet feature exists and the body volume equals the box
    volume − (1 − π/4)·r²·L (L = edge length) within 1e-3 relative.
16. **PP-3** Given a box top face, when Press Pull picks it and drags +5 mm,
    then an Offset Face feature is added and the box height grows by 5 mm.
17. **PP-4** Given the Offset Face created by PP-3, when it is double-
    clicked, then the Offset Face dialog (not Press Pull) opens with
    distance 5 mm.

### 5.2 Fillet (FI)

18. **FI-1** Given a 20 mm cube and one edge with Constant radius 3 mm, when
    committed, then the volume is 8000 − (1 − π/4)·9·20 mm³ (≈ 7961.37)
    within 1e-3 relative and `validate(body)` is empty.
19. **FI-2** Given two selection sets (set 1: one edge r = 2 mm; set 2:
    another edge r = 4 mm), when committed, then one Fillet feature exists
    and each edge has its own radius.
20. **FI-3** Given Radius Type = Chord Length 2 mm on a 90° edge, then the
    distance between the two tangent lines is 2 mm (radius √2 mm).
21. **FI-4** Given Radius Type = Variable with Start 1 mm, End 3 mm and a
    middle point at Position 0.5 with radius 4 mm, then the fillet radius is
    1/4/3 mm at the start/middle/end of the edge.
22. **FI-5** Given Radius Type = Variable, when a face is picked, then the
    pick is refused (edges only).
23. **FI-6** Given Radius Type = Asymmetric with offsets 2 and 4 mm, when
    Flip is toggled, then the 2 mm and 4 mm sides swap.
24. **FI-7** Given an Asymmetric row, when Continuity is set to Curvature
    (G2), then the feature reports an error (Asymmetric requires G1).
25. **FI-8** Given Tangency Weight, then values below 0.1 or above 2.0 are
    rejected and the default is 1.0.
26. **FI-9** Given three edges meeting at a cube corner filleted with the
    same radius, then Corner Type = Rolling Ball yields a spherical corner
    patch, and Setback yields a corner blended into the adjacent faces.
27. **FI-10** Given Type = Rule Fillet, Rule = All Edges, a body picked and
    Round/Fillets = Rounds Only, then only convex edges are rounded.
28. **FI-11** Given Type = Rule Fillet, Rule = Between Faces/Features with a
    boss feature and the base face, then only the edges where they meet are
    filleted.
29. **FI-12** Given Type = Full Round Fillet on a rib's top face, when the
    centre face is clicked, then the side faces are inferred, the centre
    face is replaced by a round tangent to both sides, and no radius input
    is shown.
30. **FI-13** Given a radius larger than the adjacent face width, when
    committed, then the feature is kept in the timeline in the error state
    with a message, and the body passes through.
31. **FI-14** Given a committed fillet, then its radius appears as a model
    parameter of that Fillet; editing it in the Parameters dialog
    recomputes the fillet.
32. **FI-15** Given a fillet whose radius is `r` and user parameter r =
    2 mm, when r becomes 3 mm, then the fillet regenerates with 3 mm and
    downstream features recompute.

### 5.3 Chamfer (CH)

33. **CH-1** Given a 20 mm cube edge with Equal Distance 2 mm, then the
    volume is 8000 − ½·2·2·20 mm³ (within 1e-3) and validation is clean.
34. **CH-2** Given Two Distance 2 mm / 4 mm, when Flip is clicked, then the
    2 mm and 4 mm legs swap faces.
35. **CH-3** Given Two Distance with no second value typed, then the first
    value applies to both sides.
36. **CH-4** † Given Distance And Angle = 2 mm and 30° on a 90° edge, then
    the leg on the distance face is 2 mm and the other leg is 2·tan(30°) ≈
    1.155 mm (angle measured from the distance face; the convention to
    verify).
37. **CH-5** Given a face picked, then every edge of that face is chamfered.
38. **CH-6** Given Chamfer Type = Two Distance, when a feature is picked,
    then the pick is refused (features only with Equal Distance).
39. **CH-7** Given three chamfered edges meeting at a corner, then Corner
    Type Chamfer, Miter and Blend give three different corner topologies,
    each passing validation.

### 5.4 Shell (SH)

40. **SH-1** Given a 20 mm cube, its top face picked and Inside Thickness
    2 mm, then the volume is 8000 − 16·16·18 mm³ within 1e-3 relative and
    the top is open.
41. **SH-2** Given a body picked in the browser with no faces, then the
    result is a closed hollow body (two shells) with wall 2 mm.
42. **SH-3** Given Direction = Outside 2 mm with the top face removed, then
    the outer size grows to 24 × 24 mm and the inner cavity is the original
    cube.
43. **SH-4** Given Direction = Both (1 mm inside, 1 mm outside), then the
    wall is 2 mm centred on the original faces.
44. **SH-5** Given a face and its own body both picked, then the feature
    reports an error.
45. **SH-6** Given a thickness larger than half the smallest dimension, then
    the feature fails and stays in the timeline with an error. †

### 5.5 Draft (DR)

46. **DR-1** Given a 20 mm cube, Pull Direction = top face, Faces = the four
    side faces, Angle 5°, then each side face is rotated 5° about its
    intersection line with the fixed plane and validation is clean.
47. **DR-2** Given DR-1, when Flip Pull Direction is clicked, then the faces
    tilt the other way (the top grows instead of shrinking or vice versa).
48. **DR-3** Given a cylindrical face, then it cannot be picked in Faces
    (planar only).
49. **DR-4** Given Draft Sides = Two Side with Angle 1 = 3° and Angle 2 = 5°,
    then faces above and below the fixed plane get 3° and 5°.
50. **DR-5** Given Draft Sides = Symmetric, then exactly one angle field is
    shown.

### 5.6 Scale (SC)

51. **SC-1** Given a 10 mm cube with its minimum corner at the origin,
    Scale Type = Uniform, factor 2, Point = the origin, then the volume is
    8000 mm³ and the bounding box is (0,0,0)-(20,20,20); with Point = the
    cube centre (5,5,5), then the box is (−5,−5,−5)-(15,15,15).
52. **SC-2** † Given Scale Type = Non Uniform with X = 2, Y = 1, Z = 0.5, then
    the bounding box size is (20, 10, 5) mm.
53. **SC-3** Given a committed Scale, then the scale factor is a model
    parameter and accepts expressions.

### 5.7 Combine (CB)

54. **CB-1** Given two overlapping boxes, Operation = Join, then one body
    remains whose volume is the union volume, and the tool body is consumed.
55. **CB-2** Given Operation = Cut and Keep Tools on, then the target loses
    the overlap volume and the tool body still exists unchanged.
56. **CB-3** Given Operation = Intersect, then the target becomes the common
    volume.
57. **CB-4** Given a Combine with no overlap and Operation = Intersect, then
    the feature reports an error (empty result) and the bodies pass
    through. †
58. **CB-5** Given an existing Combine, when Edit Feature changes Operation
    from Join to Cut, then the result regenerates and downstream features
    recompute.
59. **CB-6** Given `model.combine` with `operation` = `new`, then the
    command is rejected (Combine has only Join, Cut and Intersect).

### 5.8 Offset Face, Replace Face, Split Face, Split Body, Silhouette Split (OF, RF, SF, SB, SS)

Status: PP-2, PP-3, SH-1, SH-2, SH-3, SH-6, DR-1, DR-2, OF-1, OF-2, RF-1,
SF-1 (with a plane for the sketch line) and SS-1 (sphere along its axis)
hold (`cad-api` tests `face_edits`, `cad-model` tests `tweak`); DR-3 is
relaxed (cylinders along the pull draft into cones).

60. **OF-1** Given the top face of a 10 mm cube offset by +3 mm, then the
    body height is 13 mm and the feature is an Offset Face.
61. **OF-2** Given an offset of −3 mm, then the height is 7 mm.
62. **RF-1** † Given a box top face as Source and an offset construction plane
    5 mm above as Target, then the top face moves onto the plane and the
    volume grows accordingly.
63. **SF-1** Given a box face split by a sketch line across it, then the body
    keeps its volume and gains one face (the face count rises by one), and
    each new face carries a derived persistent name.
64. **SB-1** Given a 20 mm cube centred on the origin split by the YZ origin
    plane, then two bodies of 4000 mm³ each exist in the browser and both
    validate.
65. **SB-2** Given a splitting surface that does not fully cross the body
    and Extend Splitting Tool off, then the split fails with an error; with
    Extend on it succeeds. †
66. **SS-1** Given a sphere, View Direction = Z and Operation = Split Faces Only,
    then the sphere's faces are split along the equator (silhouette for Z).
67. **SS-2** Given a sphere and Operation = Split Solid Body, then two
    hemispherical bodies result.

### 5.9 Move/Copy (MV)

68. **MV-1** Given Move Type = Translate, Direction = Design XYZ, X Distance
    10 mm, then the body's bounding box min x increases by 10 mm and the
    feature's X Distance is a model parameter.
69. **MV-2** Given Translate X Distance = `2*w` with w = 5 mm, when w becomes
    7 mm, then the body sits at +14 mm after regeneration.
70. **MV-3** Given Move Type = Rotate, Axis = a picked linear edge, Angle =
    90°, then the body rotates 90° about that edge's line and its volume is
    unchanged (relative 1e-9).
71. **MV-4** Given Point to Point with Origin Point = vertex A and Target
    Point = vertex B, then A coincides with B within 1e-6 mm.
72. **MV-5** Given Point to Position with Coordinate Space = Design and the
    point's own coordinates left in Position X/Y/Z, then the body does not
    move.
73. **MV-6** Given Create Copy checked, then the original body is unchanged
    and one new body with equal volume exists at the moved location.
74. **MV-7** Given Move Object = Bodies, when bodies from two components are
    picked, then the second pick is refused.
75. **MV-8 (UI)** Given Free Move dragged on the canvas, then OK stores a
    transform and no Free Move value appears in the parameters table.
76. **MV-9 (UI)** † Given Set Pivot snapped to a vertex and confirmed, then
    the rotation handles rotate about axes through that vertex; after OK the
    pivot is not remembered by the body.
77. **MV-10** Given a Move feature, when Edit Feature changes its distance,
    then later features recompute against the moved body.

### 5.10 Align (AL)

78. **AL-1** Given body A's planar face as From and body B's planar face as
    To, then the faces are coplanar after OK and an Align feature is in the
    timeline.
79. **AL-2 (UI)** Given an Align preview, when Flip is clicked, then A flips
    180°; when Angle is clicked twice, then A turns a further 180° (90° per
    click).
80. **AL-3** Given an Align feature and a later Move of body B, then body A
    does not follow (Align is a one-time placement, not a joint).

### 5.11 Delete and Remove (DL)

81. **DL-1** Given a body produced by an Extrude, when Remove is applied,
    then a Remove feature is appended, the body is absent from the browser,
    and rolling the marker before the Remove shows it again.
82. **DL-2** Given a body, when Delete is applied, then no timeline feature
    is added and the body is gone permanently (undo restores it).
83. **DL-3** Given Remove applied to two bodies at once, then two Remove
    features are added (one per body).
84. **DL-4** Given a fillet face selected, when Delete is pressed, then a
    Delete Face feature removes it and the neighbouring faces are extended so
    the body stays a valid closed solid with the sharp edge restored.
85. **DL-5** Given a face whose removal cannot be healed (for example one
    side face of a cube), when Delete is pressed, then the operation fails
    and the body is unchanged.

### 5.12 Materials and appearances (MA)

86. **MA-1** † Given a new body, then its physical material is the document
    default (Steel) and its reported mass is volume × the material density.
87. **MA-2** † Given Appearance with Apply To = Faces, when an appearance is
    dropped on one face, then only that face changes colour.
88. **MA-3** † Given a body appearance override, when the physical material
    changes, then the visible appearance stays the override.
89. **MA-4** † Given material or appearance changes, then no timeline
    feature is added and undo reverts them.

### 5.13 Parameters (PA)

90. **PA-1** Given + User Parameter with Name `width`, Unit mm, Expression
    `20`, then a row `width | mm | 20 | 20.00 mm` appears under User
    Parameters.
91. **PA-2** Given an Extrude with distance 10 mm, when the Parameters dialog
    opens, then a model parameter for that distance is listed under the
    Extrude with unit mm and value 10 mm.
92. **PA-3** Given model parameter `d1` referenced by `d2 = d1 * 2`, when d1
    is renamed to `depth`, then d2's expression reads `depth * 2` and all
    values are unchanged.
93. **PA-4** † Given user parameter `w` referenced by an extrude, when its
    deletion is requested, then the deletion is refused with a message
    naming the referencing feature.
94. **PA-5** Given unitless parameter `n = if(h <= 500 mm; 2; 3)` and h =
    400 mm, then n = 2; when h = 600 mm, then n = 3.
95. **PA-6** Given `7 % 3`, then the value is 1; given `max(10 mm; 2 cm)`,
    then 20 mm.
96. **PA-7** † Given a length parameter with expression `10 deg`, then the
    cell shows a unit-mismatch error and the previous value is kept.
97. **PA-8** Given `a = b + 1 mm` and `b = a + 1 mm`, then both report a
    circular-reference error.
98. **PA-9 (UI)** Given Filter Favorite Parameters on, then only starred
    rows are listed; given Search `wid`, then only rows whose name,
    expression or comment contains `wid` are listed.
99. **PA-10 (UI)** † Given Automatic Compute unchecked, when an expression
    changes, then the model does not regenerate until Apply or OK.
100. **PA-11** Given Export Parameters, then the CSV header is `Name, Unit,
     Expression, Value, Comments, Favorite` with one row per user parameter;
     importing it into an empty design with every row checked recreates the
     same parameters.
101. **PA-12** Given a Text parameter `'Rev A'` and `label + ' x'`, then the
     value is `Rev A x`.
102. **PA-13** Given `PI` and `E`, then they evaluate to 3.14159265358979 and
     2.71828182845905, unitless.
103. **PA-14** Given `round(2.5)` and `round(-2.5)`, then 3 and −3.
104. **PA-15** Given `1 in + 1 mm` in a length parameter, then the value is
     26.4 mm; given `1 micron`, then 0.001 mm († whether the `µ` symbol
     alone is accepted).

### 5.14 Construct (CO)

105. **CO-1** Given Offset Plane from XY with Distance 25 mm, then a plane
     parallel to XY at z = 25 mm exists, named Plane1, in the Construction
     folder, with a timeline icon.
106. **CO-2** Given Offset Plane with Extent = To Object and a vertex at
     z = 12 mm, then the plane is at z = 12 mm; when an upstream edit moves
     the vertex to z = 15 mm, then the plane follows.
107. **CO-3** Given Plane at Angle on a box's top front edge with Angle 30°,
     then the plane contains the edge and makes 30° with the top face.
108. **CO-4** Given Tangent Plane on a cylinder face with no Reference
     Object, then the plane is tangent along one ruling; changing Angle by
     90° moves the tangent line 90° around the axis.
109. **CO-5** Given Midplane of two parallel faces 40 mm apart, then the
     plane is 20 mm from each.
110. **CO-6** † Given Midplane of two planes meeting at 90°, then the result
     bisects the angle (45° to each).
111. **CO-7** Given Plane Through Two Edges with two parallel box edges, then
     the plane contains both; given two skew edges, then the second pick is
     refused.
112. **CO-8** Given Plane Through Three Points with three collinear vertices,
     then an error is reported and no plane is created.
113. **CO-9** Given Plane Along Path, Proportional 0.5 on a 100 mm line, then
     the plane is normal to the line at 50 mm; after the line becomes 200 mm
     it is at 100 mm.
114. **CO-10** Given Plane Along Path, Absolute 30 mm, when the path grows,
     then the plane stays 30 mm from the start.
115. **CO-11** Given Plane Along Path, Proportional 1.2 on a straight line,
     then the plane lies on the line's extension at 120 % of its length.
116. **CO-12** Given Perpendicular Plane on a planar face with Plane
     Direction U, then the plane is perpendicular to the face and contains
     its U direction; switching to V rotates it 90° about the face normal.
117. **CO-13** Given Axis Through Cylinder/Cone/Torus on a cylinder, then the
     axis coincides with the cylinder axis.
118. **CO-14** Given Axis Perpendicular To Face with a vertex on the face,
     then the axis passes through the vertex along the face normal.
119. **CO-15** Given Axis Through Two Planes with two parallel planes, then
     the second pick is refused.
120. **CO-16** Given Axis Through Two Points with coincident points, then an
     error is reported.
121. **CO-17** Given Axis Through Edge, then a circular edge cannot be picked.
122. **CO-18 (UI)** Given Point at Vertex hovering a cylinder face, then
     snap points (face centre, tangent points) are previewed before the
     click.
123. **CO-19** Given Point Through Two Edges with two non-parallel coplanar
     edges that do not touch, then the point is at their extended
     intersection.
124. **CO-20** Given Point Through Three Planes with the XY, YZ and XZ
     origin planes, then the point is at the origin.
125. **CO-21** Given Point at Center on a sphere of radius 10 centred at
     (1, 2, 3), then the point is at (1, 2, 3).
126. **CO-22** Given Point at Edge and Plane with a vertical edge at
     (5, 5, 10..20) and the XY plane, then the point is at (5, 5, 0).
127. **CO-23** Given Point Along Path on a 40 mm edge, Proportional 0, then
     the point is at the start; Physical 10 mm, then 10 mm along.
128. **CO-24 (UI)** Given the Offset Plane dialog, when Type is changed to
     Axis, then the dialog stays open showing axis methods and compatible
     selections are kept.
129. **CO-25 (UI)** Given Resize = Extended, then the plane's display fills
     the view, and features built on the plane are unaffected.
130. **CO-26** Given a construction plane on a face that an upstream edit
     deletes, then the plane feature shows the warning/error state.

### 5.15 Inspect (IN)

131. **IN-1** Given Measure on two parallel faces 15 mm apart, then Results
     shows Distance 15.000 mm (3 decimals).
132. **IN-2** Given Measure on two edges at 30°, then Angle = 30.0°.
133. **IN-3** Given Measure on a circular edge of radius 5 mm, then Selection
     1 shows Length 31.416 mm, Radius 5.000 mm, Diameter 10.000 mm and
     Center X/Y/Z.
134. **IN-4 (UI)** Given Precision set to 5 decimals, then every value
     redisplays with 5 decimals.
135. **IN-5 (UI)** Given a result value, when clicked, then its text is on
     the clipboard.
136. **IN-6** Given Selection Filter = Body and two bodies 3 mm apart, then
     Distance = 3 mm (minimum distance).
137. **IN-7 (UI)** Given Clear Selection, then Selection 1, Selection 2 and
     Results are empty.
138. **IN-8** Given two boxes overlapping in a 10 mm cube, when Interference
     computes, then one group with volume 1000 mm³ is listed.
139. **IN-9** Given two boxes sharing a face with Include Coincident Faces
     on, then one zero-volume group is listed; with it off, "No
     interferences detected." is reported.
140. **IN-10** Given a parametric design, then Interference Results show no
     Remove Volume column.
141. **IN-11 (UI)** Given Zebra Analysis opened, then the defaults are
     Vertical, Repeats 20, Opacity 100, Lock Stripes off, High Quality off;
     OK adds an item to the Analysis folder.
142. **IN-12** Given Draft Analysis on a cube with pull direction +Z and the
     default range −2°..2°, then the vertical sides (0° draft) are red, and
     the top and bottom are green/blue.
143. **IN-13** Given Curvature Map (Gaussian) on a sphere, then the colour is
     uniformly positive (red-yellow); on a cylinder, green.
144. **IN-14 (UI)** Given Section Analysis on the XZ origin plane, then one
     half is hidden and cut faces are hatched in component colour; Flip
     shows the other half; hiding the Analysis item restores the full view.
145. **IN-15** Given Center of Mass on a 10×20×30 mm box with a corner at the
     origin, then the glyph is at (5, 10, 15); when the box grows to 20 mm
     in X, then the glyph moves to x = 10.
146. **IN-16 (UI)** Given an analysis item, when right-click > Edit, then
     the dialog reopens with the stored selection and settings.
147. **IN-17** Given Minimum Radius Analysis with Minimum Radius 3 mm on a
     body with a 2 mm concave fillet, then that fillet face is red.
148. **IN-18** Given Accessibility Analysis with direction +Z on a block with
     an undercut, then the undercut faces are red and the rest green.
149. **IN-19 (UI)** Given `Shift+N`, then each component gets a distinct
     colour and materials/appearances are hidden; pressing it again restores
     them.
150. **IN-20** Given Curvature Comb on a circular edge, then all teeth have
     equal length; Density accepts only 2-100.

### 5.16 Additions (keep appending here)

151. **SC-4** Given Entities containing a sketch, then Scale Type offers
     only Uniform (Non Uniform is unavailable).
152. **SC-5** † Given Scale Factor −0.5, then the input is rejected (the
     factor must be > 0).
153. **SC-6** Given a uniform Scale, then exactly one unitless model
     parameter exists for it; given a non-uniform Scale, then three.
154. **CB-7 (UI)** Given an existing Combine with Operation = Cut, when Edit
     Feature opens, then the Objects To Cut option (Auto-Select / "# Bodies")
     is shown; it is not shown when the feature is first created.
155. **CB-8** Given Keep Tools on, then after OK the tool bodies remain
     visible in the browser and canvas.
156. **RF-2** Given Source Faces from two different bodies, then the second
     body's face is refused (all sources must be on one body).
157. **RF-3** Given a Target plane that does not cover the region the source
     face must move to, then the feature fails with an error.
158. **SF-2** Given Split Type = Along Vector with a direction that meets
     the face twice (a sketch circle projected through a curved face), then
     the face is divided along both crossings.
159. **SF-3** Given Split Type = Closest Point with a sketch curve off the
     face, then the split edge is the curve's shortest-distance projection
     onto the face.
160. **SF-4 (UI)** Given Extend Splitting Tool checked, when the command is
     repeated (right-click > Repeat Split Face), then the checkbox is still
     checked.
161. **SB-3** Given a new Split Body dialog, then Extend Splitting Tool(s)
     is checked by default.
162. **SS-3** Given Operation = Split Solid Body on a body whose silhouette
     from the view direction is not planar, then the feature fails.
163. **SS-4** Given Operation = Split Shelled Body on an unshelled solid,
     then the feature fails.
164. **DL-6** Given a timeline feature with dependents, when deletion would
     cascade, then deletion is refused (command level) or the user is asked
     to confirm (UI, †).
165. **G-14 (UI)** Given a command just completed, when the canvas is
     right-clicked, then "Repeat <command>" is offered.
166. **SB-4 (DeuteriumCAD)** Given a 10 mm cube centred on the origin split by
     the XY plane with Offset 2 mm, then the part above holds 300 mm³ and
     editing the offset to −1 mm regenerates it at 600 mm³.
167. **SB-5 (DeuteriumCAD)** Given the same cube split through the Z axis at
     Angle 45°, then both pieces are 500 mm³ prisms spanning the cube's full
     X and Y extents (the cut runs through two of the cube's edges).
168. **SB-6 / SF-5 (DeuteriumCAD)** Given a plane tool and a non-zero Angle,
     then the feature fails asking for a line; given a line tool, the angle
     turns the cut about it.
169. **G-15 (UI)** Given a feature dialog opened from the ribbon and a value
     typed into one of its fields (applied with Enter), when OK is clicked,
     then one undo restores the design as it was before the command (the
     creation and the edits are one step).
170. **G-16 (UI)** Given two bodies selected, when Delete is pressed, then
     both are removed and one undo brings both back.
171. **CB-9** Given `model.combine` with an empty tool list, or with the
     target among the tools, then the command is refused and nothing is
     added to the timeline.
172. **CB-10** † Given a plate and a boss standing on the plate's bottom plane
     joined by Combine, then the plate's bottom is one face (the boss's
     bottom does not leave a separate coplanar face), and Shell open at that
     face succeeds. (DeuteriumCAD keeps such a face whole because Shell, Offset
     Face and Draft need one face per surface there.)
173. **MV-11** Given Create Copy and a translation, then a new body equal in
     volume to the original stands at the moved place; editing Create Copy
     off moves the original instead and removes the copy.
174. **SC-7 (DeuteriumCAD)** Given a scale factor with units (`2 mm`), then the
     feature fails saying the factor is a plain number.
175. **SS-5 (DeuteriumCAD)** Given a sphere whose axis is Z and a view direction
     X, then Silhouette Split fails at once saying the outline would run
     through the poles.
176. **FI-16 (DeuteriumCAD)** Given one Fillet of several edges, then the faces it
     makes have distinct names (derived from each edge's name), so a later
     feature referring to one of them finds that one.
177. **PT-1 (DeuteriumCAD)** Given a rectangular pattern of 100 overlapping
     instances with Join, then the joined body's volume is the union's and
     it validates; the instances are united in a balanced tree (the result
     does not depend on the thread count).
178. **G-17 (UI)** † Given a feature dialog open while a plane, a face or
     profiles are being picked for it (Draft's Pull Direction Select, an
     Extrude's profile picking), when `Enter` is pressed, then the dialog
     stays open; `Esc` first ends the pick and leaves the dialog. (Enter
     acts as OK only once nothing is being picked; to verify.)
179. **DR-6** Given two side walls of a block that meet at a corner selected,
     when Draft starts from the ribbon, then both walls are drafted by the
     angle (neither is taken as the pull direction) about the origin plane
     square to them; the dialog shows Pull Direction, and Select there picks
     a plane or planar face in the viewport as the new pull direction.
180. **CB-11** Given the Combine dialog, then Target Body lists the bodies
     that exist before the feature and Tool Bodies ticks them (the target
     left out); ticking or unticking a body changes the tools, choosing
     another target changes it, and through `feature.edit` a target or tool
     made later in the timeline, consumed before it or unknown is refused
     with the reason. The fields are those of 1.7.
181. **MV-12** Given the Move/Copy dialog, when Axis Direction and Axis Point
     are typed (three numbers each), then the rotation is about that axis;
     anything but three numbers is refused and the dialog shows why. The
     Rectangular Pattern dialog's Direction and the Circular Pattern
     dialog's Axis Direction and Axis Point behave the same.
182. **SF-4 (DeuteriumCAD)** Given a sphere and Split Face with a plane through
     one of its poles, then the feature fails at once saying the plane runs
     through a pole (it used to search for half a minute); a plane a
     hundredth of a millimetre off the pole splits the face.
183. **NM-1 (DeuteriumCAD)** Given a design saved before October 2026 in which a
     feature refers to a face a fillet, chamfer or cut trimmed, or to a
     fillet's own faces or edges, by the names of that time, when it is
     opened, then every feature regenerates as it did then (the old names
     are mapped to the new ones; `crates/cad-api/tests/fixtures/
     legacy_naming`).
184. **SB-7 / SF-6 (UI, DeuteriumCAD)** Given Split Body or Split Face started
     from the ribbon, then its dialog shows Offset (0 mm) from the start
     and Angle (0 deg) only once the Splitting Tool holds a line (a
     straight edge or an axis; not a plane, a planar face or a
     construction plane); a value typed before the tool is picked is the
     created feature's; Edit Feature shows the same fields; when the tool
     changes from a line to a plane, the Angle is dropped rather than
     failing the feature (SB-6). Offset and Angle are extensions to the
     fields of 1.10 and 1.11, modelled on Offset Plane (2.1) and Plane at
     Angle (2.2).

169. **CO-27** Given Plane Along Path or Point Along Path on an axis path
     with Distance 12, then the result is 12 mm from the axis's origin,
     whatever the extent type (an axis has no end to take a fraction of).
170. **CO-28 (UI)** Given a Construction Geometry dialog whose last input
     makes the construction impossible (three points in a line), then the
     dialog stays open with the reason, no feature (failed or not) is added
     to the timeline and nothing is left to undo.
171. **CO-29 (UI)** Given a construction feature dialog in which values were
     changed several times, when OK is pressed, then one undo removes the
     feature; Cancel removes it and leaves no undo step.
172. **CO-30 (DeuteriumCAD, command)** Given a construction command that cannot
     build its feature, then it answers with the reason, the failed feature
     stays in the timeline with status error (for `feature.edit`), and one
     undo removes it.
173. **IN-21 (UI)** Given an analysis dialog, when Cancel or Esc is pressed,
     then the analysis is gone (or as it was before an Edit) and nothing is
     left to undo; when OK is pressed, then however many live changes were
     made it is one undo step, and OK with nothing changed is none.
174. **IN-22** Given an analysis `opacity` of 1, then it is 1 % (the dialog
     sends its percentage as is); 100 is fully opaque.
175. **IN-23** Given Interference over bodies of which one is a mesh body,
     then the pair is listed under `failed` with the reason and the message
     says so, rather than reporting no interference; bodies hidden in the
     browser are not checked unless named.
176. **IN-24 (DeuteriumCAD)** Given `inspect.interference` with `coincident`, then
     two boxes sharing a face are listed as a zero-volume group (IN-9).
177. **IN-25** Given Section Analysis with plane `ZX`, then it is the same as
     `XZ`.
178. **IN-26 (DeuteriumCAD)** Given `sensor.add` with an unknown body or min above
     max, then it is refused; `sensor.delete` of an unknown name is refused.
179. **IN-27 (UI)** Given Edit on an analysis, then its dialog shows the
     numbers the analysis gives (areas, curvature range ...) at once.

---

## 6. Open questions

Settle these before implementing the affected detail. Until then, choose
the least surprising behaviour.

**Defaults and messages**

1. The default numeric value of every radius, chord length, distance,
   thickness, angle and offset field, and the default Type, Radius Type,
   Corner Type, Shell Direction, Draft Sides and Move Type.
2. The error and warning text of every Modify tool. The only fixed messages
   are Interference's "No interferences detected." and the lost-reference
   warning in 0.5.

**Construct**

3. The **Extent Type** options of most Construct methods. Only Offset Plane
   (Distance/To Object), Perpendicular Plane (Distance/To Object), Plane
   Along Path (Proportional/Absolute/To Object) and Point Along Path
   (Proportional/Physical) have them settled. The Absolute/Physical naming
   differs between the plane and point methods.
4. The details of the recent Construct additions:
   - the unified Construction Geometry dialog's switching rules;
   - Perpendicular Plane;
   - offsets on most plane methods;
   - pattern and mirror of construction geometry;
   - plane names on the canvas.
5. Default names, display sizes and error messages for construction
   geometry, and two geometric conventions: the Midplane result for
   non-parallel inputs, and the zero-angle reference of Plane at Angle.

**Modify: Fillet, Chamfer, Shell, Draft, Press Pull**

6. **Draft Symmetric:** one angle field or two. This spec chooses one field.
7. **Shell:** the dialog's default type (Sharp vs Rounded Offset).
8. **Variable-radius fillet:** whether the Start and End positions can be
   moved.
9. **Setback corners:** whether they need options of their own (none are
   specified).
10. **Press Pull:**
    - whether the dialog title changes on hand-off;
    - the prompt text;
    - whether picking a fillet or chamfer face edits the original feature
      or adds an Offset Face;
    - whether the face path shows a Tangent Chain checkbox.

**Modify: Move/Copy, Align, Delete/Remove, materials**

11. **Move/Copy:**
    - the default Move Object and Move Type;
    - the planar-square and centre handles;
    - snapping increment defaults;
    - the exact Capture Position flow for components;
    - how Free Move is represented in a parametric timeline.
12. **Align:** the pairing rules for each From/To combination, its defaults,
    and its preview.
13. **Delete vs Remove:**
    - the extent of "everything related" when deleting a feature-made body;
    - the Delete Face feature name;
    - what happens to dependants when a timeline feature is deleted.
14. **Materials, appearances, Manage Materials:** most of sections
    1.16-1.18 is provisional (to verify).

**Parameters**

15. Whether **Apply** shows while Automatic Compute is checked or
    unchecked (this spec says unchecked).
16. Still open:
    - the rules for deleting referenced parameters;
    - names starting with a digit, case sensitivity and reserved words;
    - changing a user parameter's unit after creation;
    - CSV import of a name that already exists;
    - generated model-parameter names (`d1`, ...).

**Inspect**

17. **Measure:**
    - the Precision default and range, and the Secondary Units options;
    - whether Measure runs inside another command;
    - what a third pick does;
    - the canvas graphics;
    - whether XYZ Delta needs vertex selections or works for any two
      selections.
18. **Interference:**
    - the label of the objects field;
    - the default of Include Coincident Faces;
    - the control that creates components from results.
19. **Analyses:** defaults are open for:
    - Draft Analysis Tolerance and Opacity;
    - Curvature Map limits and scale;
    - Isocurve counts;
    - Minimum Radius values and units;
    - Curvature Comb density and scale.

    Whether more than one Section Analysis can be visible at once is also
    open.

**UI chrome**

20. Still open:
    - the dropdown order inside CONSTRUCT and INSPECT on the toolbar (0.1
      gives a provisional order);
    - marking-menu contents and Repeat command behaviour;
    - Enter and Esc semantics in command dialogs.

**Modify: Scale, Combine, face and split tools**

21. Most UI defaults for Scale, Combine, Offset Face, Replace Face, Split
    Face, Split Body and Silhouette Split are open. Specific points:
    - **Scale:** whether the per-axis fields are labelled "X Distance" or
      "X Scale"; whether components can be scaled in a parametric design;
      the manipulators.
    - **Combine:** what Objects To Cut and the visible-bodies rule mean when
      tool bodies are explicit; what the mesh-assisted fallback produces and
      whether the user is told.
    - **Split Body:** whether several bodies or several tools are accepted
      (the label is plural).
    - **Silhouette Split:** the default operation and which geometry it
      supports.
    - **Naming:** the feature names in the timeline and the names of the
      bodies that come out of Split Body or Silhouette Split.

---

## 7. SELECT in model mode

The SELECT panel of the Design workspace (the last panel of the SOLID tab,
after INSERT). Sketch-mode selection is specified in `sketch.md` (7.2); this
chapter covers the same tools on bodies, faces and edges, and their mapping
to DeuteriumCAD. It builds on the SELECT statements in `design-workspace.md`
and `sketch.md`.

### 7.1 Behaviour

- **Window Selection** is the default mode. Dragging a box from left to
  right selects the entities completely inside it (a solid outline);
  dragging from right to left also selects every entity the box touches (a
  dashed outline).
- **Freeform Selection** draws a lasso. A clockwise lasso encloses (takes
  what lies completely inside) and a counter-clockwise one crosses (takes
  what its outline touches) (`sketch.md` 7.2).
- **Paint Selection** selects what the pointer passes over while the button
  is held.
- **Selection Priority** decides what a click, and a drag in a priority mode,
  selects: the default (a click on a face or edge selects that; the body
  through its browser entry or a drag), or only bodies, only faces, only
  edges (components are a further priority).
- **Selection Filters** list the kinds that can be selected at all (bodies,
  faces, edges, vertices, components, sketch curves, joints, canvases ...).
- Shift adds to the selection and Ctrl removes from it.
- **Select Through** (a toggle in the filters): off, a window selects only
  what is visible from the camera; on, it also selects what lies behind
  other geometry. (Its default and its exact reach to verify.)
- **Select All** (`Ctrl+A`) selects every selectable object of the kind in
  force; hidden objects are never selected.
- **Invert Selection** selects what is not selected and deselects what was.
  (to verify)

### 7.2 DeuteriumCAD mapping

| Target | DeuteriumCAD | Status |
|--------|---------|--------|
| Window / Freeform / Paint, solid and dashed outlines | SELECT > Window / Freeform / Paint Selection (`model_select`): bodies, faces or edges by the priority; a window dragged right to left, or a counter-clockwise lasso, takes everything its outline touches (an edge that only crosses it between its sample points, a face the box lies inside, a body whose surface it covers), a window left to right or clockwise lasso what lies completely inside; Shift adds, Ctrl removes, neither replaces; a drag starts only once the pointer is more than egui's drag threshold (6 points) from the press; Esc gives a drag up (`model_select::gesture`, `drag`, `cancel`) | OK |
| Selection Priority | SELECT > Selection Priority: Default, Body, Face, Edge (no Component) | PARTIAL |
| Selection Filters | SELECT > Selection Filters: Bodies, Faces, Edges (no vertices, components, joints, canvases); when every kind is off a drag says so | PARTIAL |
| Select Through | not modelled: a window takes everything in its region, visible or not | GAP |
| Select All (`Ctrl+A`) | `select.all` (every visible body; `kind` faces or edges for those of the visible bodies; in a sketch its entities), run by `Ctrl+A` | OK |
| Invert Selection | SELECT > Invert Selection, `select.invert`: the visible bodies that were not selected, and only those | OK |
| Selecting from an agent | `select.set` takes bodies, features, faces, edges, sketch entities and texts, and refuses what does not exist; `mode` replace / add / remove / toggle | OK |
| Hover and click (7.4) | `pick::pick`: the edge within 6 pixels wins over the face, an edge is taken only where a ray through it meets nothing in front of it (it used to compare the depth of a point at the screen fraction of the segment, which under perspective lies behind the face, so edges running in depth could not be picked); a click selects the face or edge only, through `select.set` (Shift add, Ctrl remove, empty canvas clears); the status bar shows `Selection::summary`; the left button is followed by `model_select::gesture`, not egui's click and drag flags: a press is a click while the pointer stays within 6 points of where it went down, however long it is held (egui stops calling it a click after 0.8 s), the hover stays on what it went down on, and Shift and Ctrl count when the button events carry them (at the press or the release; the key state at the end of the frame has lost a key let go with the button) | OK |
| Double-click an edge, right-click helpers (7.4) | `select.loop` from a double-click; Select Tangent Chain / Loop / Tangent Faces / Feature Faces / Body Faces on the viewport menu (`select.chain`, `select.loop`, `select.tangent_faces`, `select.feature_faces`, `select.body_faces`, geometry in `cad_brep::chains`) | OK (the target behaviour to verify) |
| Selection fields in dialogs (7.5) | `crate::selector`: one component for Fillet, Chamfer, Shell, Draft (faces), Offset Face, Split Face, Silhouette Split, Emboss, Replace Face, Offset Plane and SURFACE Extend, Ruled, Untrim; picks on the bodies before the feature; `Dialog::Pending` waits for the first pick; the active field stays active until OK or Cancel (clicking it again no longer switches it off) and takes the same clicks as the canvas (`model_select::gesture`) | OK (Draft's pull direction keeps its own field) |
| Hover and selection colours (7.4, 7.5) | `crate::highlight`: a face under the pointer is tinted light blue, a selected face a stronger blue, over its own shading and colour; a hovered edge is a light thick line, a selected edge a blue one (3 and 3.5 points); a body selected or hovered as a body (Select Body Priority, a mesh body) is tinted whole; behind an active sketch the tints are fainter; the colours are the theme's (`appearance::Highlight`, every theme checked against its canvas). The tints are draws of the faces' index ranges of the resident meshes through their own pipeline (`LessEqual`, no depth bias, blended), the thick lines a few vertices widened on screen by the vertex shader (`render::WideVertex`): nothing is uploaded again when the hover or the selection changes. Inside a dialog the field's faces and edges are drawn so on the bodies before the feature (`selector::decorate`), the preview keeping its colour | OK |
| Shift as a selection mode in dialogs (7.5) | `selector::shift`: with Shift held, a click in the active field (or in Extrude's profiles, or in a dialog waiting for its first pick: Fillet, Chamfer, Shell, Offset Face, Press Pull, Extrude) is gathered (drawn selected, counted in the field) and nothing runs; when Shift comes up (or OK is pressed with it still down) the field takes the set in one `feature.edit` (or the waiting tool's command runs once), one undo step | OK |
| Tangent Chain (0.3, G-12, G-13) | `BlendFeature::tangent_chain`, on by default, expanded at every regeneration (`cad_brep::chains::tangent_chain`) | OK |
| Extrude of a planar face (7.6) | `model.extrude` `faces`, `ExtrudeFeature::faces` (`cad_model::face_profile`) | OK |
| Delete by context (7.7) | `edit.delete`; faces without healing `surface.delete_face` (`SurfaceEditKind::DeleteFaces`); healing Delete Face on a solid refused | PARTIAL (no healing Delete Face) |
| Showing and hiding (7.8) | hidden bodies keep their GPU meshes (`render::retain_meshes` keeps every scene key); the user's bulbs hold over the whole undo history (`Document::set_body_hidden`), a command's (auto hide) only over its own step | OK |

### 7.3 Acceptance statements

- **SL-1** Given two boxes side by side, when a window is dragged from left
  to right around one of them, then that body is selected and the other is
  not.
- **SL-2** Given a box, when a window 2 pixels wide is dragged from right to
  left across the middle of one of its edges, between the points where the
  edge is sampled, with Edge priority, then that edge is selected; dragged
  from left to right the same window selects nothing.
- **SL-3** Given a box and Face priority, when a thin window dragged from
  right to left lies wholly inside one face, then that face is selected.
- **SL-4** Given a lasso run clockwise around one box that reaches into a
  second, then only the first is selected; the same loop run
  counter-clockwise selects both.
- **SL-5** Given a hidden body, when Select All or Invert Selection runs,
  then the hidden body is not selected.
- **SL-6** Given bodies A and B with A selected, when Invert Selection runs,
  then B alone is selected, and selected faces and edges are dropped.
- **SL-7** Given every kind switched off in Selection Filters, when a drag
  ends, then the status bar says every kind is off and the selection is
  unchanged.
- **SL-8** Given `select.set` with a body, feature, face, edge or entity that
  does not exist, then it is refused with a reason and the selection stays
  as it was.
- **SL-9** Given `select.set` with `edges`, then the edges are selected and
  `select.get` lists them.
- **SL-10** Given a window over a thousand bodies, then the selection is
  made without a visible pause (a tenth of a second on the reference
  machine).

### 7.4 Clicking, hovering and the modifier keys

Written in October 2026 from Janelle's report on the wired build ("I can't
select a face of a body to extrude", "with fillet and chamfer there's no way
to select or group select or chain select or even change selection") and
from the statements of 0.3, 1.2, 1.3 and 1.15.

- Moving the pointer over a body highlights what a click would select (the
  pre-highlight): the edge when the pointer is within a few pixels of one,
  otherwise the face under it. (The pixel distance to verify; DeuteriumCAD uses
  6 pixels.)
- The pre-highlighted face turns a light blue; a selected face is drawn in
  a stronger blue, and stays so while other things are hovered; the face
  keeps its shading (and the body its colour or material) under the blue.
  A pre-highlighted edge is drawn as a light-blue thick line, a selected
  edge as a blue one, both thicker than the body's edges. A body selected
  as a body (its browser row, Select Body Priority, a window) or hovered as
  one is blue all over. Written from Janelle's report on the build of
  October 11, 2026 ("the face should change color to signify it's
  selected", "it should highlight when you hover over a face, and then
  when you click the face it should render that face differently"). The
  exact colours and line widths are (to verify); DeuteriumCAD's are in
  `appearance::Highlight`.
- A click selects only what is highlighted: a face or an edge, never its
  body too. The body is selected through its browser row, with Select Body
  Priority, or by a window or lasso in the default priority (7.1). A mesh
  body, which has no faces, is selected as a body.
- A plain click replaces the selection; Shift+click adds; Ctrl+click
  (Command on macOS) removes; a plain click on empty canvas clears the
  selection, a Shift or Ctrl click there keeps it.
- A click is a press and release with the pointer staying within a few
  pixels of where the button went down, however long the button is held;
  a window, lasso or paint starts only once the pointer has gone further.
  While the button is down for a click the pre-highlight stays on what it
  went down on. (The threshold to verify; DeuteriumCAD uses egui's, 6 points.)
- Shift and Ctrl count when they are held as the button goes down or comes
  up: a key let go together with the button, or just before its release,
  still adds or removes. A window, lasso or paint dragged with Shift adds
  what it takes, with Ctrl removes it; Esc gives a drag up and leaves the
  selection as it was. (The timing and Esc to verify.)
- The names in the browser follow the same rules: a press on a row is a
  click however long the button is held, as long as the pointer stays
  within a few pixels, and Shift or Ctrl held at the press or the release
  adds the item to the selection (or takes a selected one out).
  (to verify)
- The pre-highlight follows the pointer while Shift or Ctrl is held.
- The selection is summarised at the bottom of the window ("1 face, 2
  edges"); the lower right can also show a measurement of it.
- Double-clicking an edge selects its loop: the closed ring of edges around
  the face on the side of the pointer. (to verify)
- The right-click menu of a face or edge offers selection helpers: the
  tangent chain of an edge, the loop of an edge, the faces tangent to a
  face, the faces the face's feature made, and every face of its body.
  (The entries' names and order to verify.)

### 7.5 Selection fields inside command dialogs

- A feature dialog's selection field is a button showing what it holds
  ("Select" when empty, "3 edges" when filled); the active field is drawn
  highlighted and takes the clicks in the canvas. Clicking another field's
  button makes that field active; clicking the active one keeps it so. The
  field stays active through every pick until OK or Cancel.
- When the dialog opens, its first empty selection field is active; a
  selection made before the command fills the first field that accepts it
  (G-8). (Which field is active to verify.)
- In the active field a click on an entity it accepts adds it; a click on
  one it holds removes it; Shift+click adds; Ctrl+click toggles. Entities
  the field does not accept are not highlighted and cannot be picked (0.3).
  (to verify)
- A double-click in the active field adds a group: an edge's loop (as on
  the canvas, 7.4), and in a Faces field the faces tangent to the face.
  (to verify)
- Fillet and Chamfer: the Edges field also takes faces, whose edges are all
  added (a face whose edges are all held is removed again); Tangent Chain,
  on by default, adds the edges that continue a picked edge smoothly, and
  turning it off leaves only the picked edges (1.2, 1.3, 0.3).
- The preview follows every change of the selection; the selection can be
  changed until OK, which commits the feature and every change in one undo
  step; Cancel leaves nothing (0.2, 0.3).
- While a field is active, picking happens on the bodies as they were
  before the feature (the preview is shown, but an edge the preview rounded
  away can still be clicked to remove it); the timeline stands before the
  feature while it is edited. (to verify)
- What the active field holds is drawn in the selection colour on those
  bodies (an edge the fillet rounded away as a blue line where it was), the
  entity a click would take in the pre-highlight colour; the preview keeps
  its own colour. Extrude's held profiles are tinted blue in the sketch, the
  profile under the pointer lighter.
- **Shift held is a selection mode.** While Shift is down, clicks in the
  active field (and on Extrude's profiles, and in a command waiting for its
  first pick, such as Press Pull or Fillet with nothing selected) only add
  to the selection, shown in the selection colour, and the command does not
  compute; when Shift is released the preview is computed once for the
  whole selection. A plain click previews at once. (Janelle, October 11,
  2026: "when you're holding shift during extruding or any other
  operation, it would not apply the operation until you're not holding
  shift, because that's like a selection mode".)
- Fields in DeuteriumCAD that follow this: Fillet and Chamfer Edges; Shell,
  Draft, Offset Face, Split Face, Silhouette Split, Emboss and Press Pull
  (Offset Face) Faces; Replace Face's Source Faces and Target Face; Split
  Face's Splitting Tool; Draft's Pull Direction; Offset Plane's Reference;
  Extrude's Profiles (sketch profiles and planar faces); SURFACE Extend and
  Ruled Edges, Untrim Faces.

### 7.6 Extrude from a face

- Extrude's Profiles field takes planar faces of bodies as well as sketch
  profiles; a face is extruded with its outline and holes, along its
  outward normal; with a face of a body the default operation is Join
  (`solid-create.md` 2.1, statement 49).
- With a planar face selected, Extrude (`E`, SOLID > CREATE > Extrude)
  starts with that face as the profile. With nothing selected the dialog
  waits for a profile, and a click on a sketch profile or a planar face
  fills it.
- Press Pull on a face is Offset Face (1.1); on a sketch profile it is
  Extrude.

### 7.7 Delete by context

- In a sketch, Delete deletes the selected sketch geometry, constraints and
  dimensions (`sketch.md`).
- With bodies selected in model mode, DeuteriumCAD's Delete is Remove: a Remove
  feature per body, one undo step for all (1.15; DeuteriumCAD's choice, mapping
  4.1).
- With faces selected on the SURFACE tab, or faces of a surface body on any
  tab, Delete removes them without healing (the surface Delete Face):
  the face is unstitched from its neighbours and deleted, the rest of the
  body stays one body with the same id, a solid becomes a surface body; a
  timeline feature, one undo step. (The Delete key on the SURFACE tab to
  verify, 1.15.)
- With faces of a solid selected on the SOLID tab, Delete is the healing
  Delete Face (the neighbouring faces grow to close the gap). DeuteriumCAD has
  no healing Delete Face yet: Delete refuses with the reason and names the
  alternatives (the SURFACE tab's Delete, Remove of the whole body).
- With timeline features selected, Delete deletes them; when other
  features depend on them, it asks first and then deletes them with their
  dependents, in one undo step. (The question to verify, DL-6.)
- With only edges selected, Delete says that edges cannot be deleted.
  (to verify)

### 7.8 Showing and hiding

- Hide/Show (`V`, the light bulbs, the context menus) apply to the selected
  bodies, sketches and construction geometry; with a face or an edge
  selected they apply to its body. (The face and edge case to verify.)
- A hidden body stays hidden through edits of other bodies and of itself,
  regeneration, undo and redo; showing it draws it at once, whatever was
  done while it was hidden. (to verify)
- A light bulb is display state, not history: undo and redo restore the
  model and never change a light bulb the user set; a visibility change that
  a command made (Auto hide sketch on feature creation) is undone with that
  command. (to verify)

### 7.9 Acceptance statements (SEL)

- **SEL-1 (UI)** Given a box, a cylinder and a filleted block in the home
  view, when the pointer rests over a face of each kind (plane, cylinder,
  fillet), then that face is highlighted, and a click selects that face and
  not its body.
- **SEL-2 (UI)** Given the same scene, when the pointer is within 6 pixels
  of an edge (a straight edge, a circle, a fillet's boundary), then the edge
  is highlighted instead of the face and a click selects the edge.
- **SEL-3 (UI)** Given a face selected, when another face is Shift+clicked,
  then both are selected; when one of them is Ctrl+clicked, then it alone is
  deselected; when another face is clicked, then it alone is selected; when
  empty canvas is clicked, then nothing is selected.
- **SEL-4 (UI)** Given one face and two edges selected, then the status bar
  says "1 face, 2 edges".
- **SEL-5 (UI)** Given a mesh body, when it is clicked, then the body is
  selected; given Select Body Priority, when a face of a solid is clicked,
  then its body is selected.
- **SEL-6** Given a box with one vertical edge rounded, when `select.chain`
  runs on one straight top edge next to the round, then the selection is
  that edge, the round's top arc and the straight edge beyond it (G-12).
- **SEL-7** Given a box, when `select.loop` runs on a top edge with the top
  face, then the four edges of the top face are selected.
- **SEL-8** Given a block with a rounded edge, when `select.tangent_faces`
  runs on the round's face, then it and the two faces it meets smoothly are
  selected, and not the faces across sharp edges.
- **SEL-9** Given faces made by Fillet1, when `select.feature_faces` runs on
  one of them, then every face Fillet1 made is selected; `select.body_faces`
  selects every face of the body.
- **SEL-10** Given `select.set`, `select.chain` or the others with `mode`
  `add` or `remove`, then the named entities are added to or taken from the
  selection instead of replacing it.
- **SEL-11 (UI)** Given an edge, when it is double-clicked, then the loop of
  the face under the pointer is selected.
- **SEL-12 (UI)** Given nothing selected, when Fillet starts, then its
  dialog opens with the Edges field active and no feature yet; when an edge
  is clicked, then a fillet preview of that edge exists and the field says
  "1 edge".
- **SEL-13 (UI)** Given the Fillet dialog with one edge, when another edge
  is clicked, then the field says "2 edges" and the preview rounds both;
  when one is Ctrl+clicked, then "1 edge"; when a face is clicked, then all
  its edges are added; when OK is pressed, then one undo removes the fillet.
- **SEL-14** Given a box with one vertical edge rounded and Tangent Chain on
  (the default), when a fillet is made on one straight top edge next to the
  round, then the line, arc and line are all filleted; with Tangent Chain
  off only the picked edge is; when an upstream edit makes another edge
  tangent to the chain, then the fillet takes it on regeneration (G-13).
- **SEL-15 (UI)** Given the Shell, Draft, Offset Face or Split Face dialog,
  when a face is clicked in its Faces field, then the face is added and the
  preview follows; Ctrl+click removes it; the same holds for Press Pull on
  a face.
- **SEL-16 (UI)** Given the Replace Face dialog, when its Target field is
  clicked and then a face, then the target changes and the Source Faces
  field keeps its faces.
- **SEL-17 (UI)** Given a planar face of a box selected, when `E` is
  pressed, then an Extrude of that face starts (Join, along the face's
  outward normal) and the box grows by the face's area times the distance.
- **SEL-18 (UI)** Given nothing selected and a sketch with two profiles,
  when Extrude starts, then it waits for a profile; when a planar face of a
  body is clicked, then the face is the profile and the dialog can be
  confirmed.
- **SEL-19** Given `model.extrude` with `faces` naming a planar face, then
  the extrusion has the face's outline and holes; a curved face is refused
  with the reason.
- **SEL-20 (UI)** Given sketch entities selected in a sketch, when Delete is
  pressed, then they are deleted (as before).
- **SEL-21** Given two bodies selected, when `edit.delete` runs (the Delete
  key, the right-click menu, MCP), then each gets a Remove feature in one
  undo step (G-16).
- **SEL-22** Given a face of a surface body selected (or any face, with
  `surface: true`, the SURFACE tab), when `edit.delete` runs, then a Delete
  Face feature removes that face, the body keeps its id and the rest of its
  faces, a solid becomes a surface body, and one undo brings the face back.
- **SEL-23** Given a face of a solid selected on the SOLID tab, when
  `edit.delete` runs, then it is refused with the reason and the
  alternatives, and nothing is added to the timeline.
- **SEL-24** Given a feature with dependents selected, when `edit.delete`
  runs without `dependents`, then it is refused naming them; with
  `dependents: true` (the confirmation in the desktop) the feature and its
  dependents are deleted in one undo step; a feature without dependents is
  deleted at once.
- **SEL-25** Given only edges selected, when `edit.delete` runs, then it is
  refused saying edges cannot be deleted.
- **SEL-26 (UI)** Given a body hidden with its light bulb or `V`, when other
  bodies are extruded, combined, filleted and patterned, the hidden body is
  filleted, the design regenerates, operations are undone and redone and the
  design is saved and opened again, then showing the body draws it (its
  mesh is uploaded or kept for the frame) and its bulb is lit.
- **SEL-27** Given a body hidden, an operation, the body shown again and the
  operation undone, then the body stays shown; redo keeps it shown.
- **SEL-28 (UI)** Given a face selected, when `V` is pressed, then the
  face's body is hidden; pressing `V` again shows it.
- **SEL-29 (UI)** Given the Fillet dialog holding one edge, when an edge of
  the box's top face is double-clicked just inside that face, then the
  field holds the top face's four edges; given the Shell dialog holding the
  top of a block with a rounded edge, when the round is double-clicked, then
  the round and the two faces it blends into are added.

The statements below imitate a hand on a mouse (written in October 2026
from Janelle's report on the build with SEL-1 to SEL-29, "selection still
doesn't work correctly, inside or outside of a tool; no way to add to
selection or deselect"): the pointer wanders between press and release,
presses are held, the keys come up with the button, frames are 16 ms apart.

- **SEL-30 (UI)** Given the scene of SEL-1, when a face is clicked with the
  pointer moving 1 to 3 pixels between press and release, then it is
  selected and the status bar says "1 face"; another face Shift+clicked so
  is added ("2 faces"); one of them Ctrl+clicked so is removed; an edge
  Shift+clicked gives "1 face, 1 edge"; a plain click on empty canvas
  clears the selection. A double-click that wanders a pixel still selects
  the edge's loop (SEL-11).
- **SEL-31 (UI)** Given a face, when the button is held still on it for a
  second before the release, then the face is selected (it was a one-pixel
  window that emptied the selection); with Shift it is added.
- **SEL-32 (UI)** Given a face selected, when a crossing window about 10
  pixels across is dragged over a body with no key, then that body alone
  is selected ("Window selection: 1 body; selected: 1 body"); with Shift
  over another body, both are; with Ctrl over the first, it is removed.
- **SEL-33 (UI)** Given a face selected, when another face is clicked with
  Shift let go in the frame of the release, or just before it, then the face
  is added; Ctrl let go so removes.
- **SEL-34 (UI)** Given a press on a body, while the pointer stays within 6
  points no window is drawn, the selection is unchanged and the
  pre-highlight stays on what the button went down on; past 6 points the
  window is drawn from the press, and its release selects.
- **SEL-35 (UI)** Given a window being dragged, when Esc is pressed, then
  the window goes, it does not come back while the button stays down, and
  the release leaves the selection as it was.
- **SEL-36 (UI)** Given Shift or Ctrl held, when the pointer moves from face
  to face, then the pre-highlight follows it.
- **SEL-37 (UI)** Given a face selected, when a drag starts just inside the
  navigation bar or the navigation gizmo, then no window is drawn and the
  selection is unchanged.
- **SEL-38 (UI)** Given the Fillet dialog, when edges are clicked with the
  pointer wandering, then the first makes the fillet, the second is added
  ("2 edges" in the field and the status bar) with the field still active,
  Ctrl+click removes it, Shift+click adds it and leaves a held one, a plain
  click on a held edge removes it.
- **SEL-39 (UI)** Given the Chamfer dialog waiting for its first edge, when
  edges are pressed and held still for a second each, then each is picked;
  clicking the active Edges field keeps it active, and the canvas selection
  takes none of the picks.
- **SEL-40 (UI)** Given the scene of SEL-1, when the button is held still on
  a body's row in the browser for a second before the release, then that
  body is selected (the press used to be no click at all); another body's
  row so held with Shift is added, a selected one with Ctrl is taken out, a
  plain long press selects one body alone, and a sketch's row so held
  selects the sketch (with Shift, adds it) without opening it.
- **SEL-41 (UI)** Given a body selected, when another body's row in the
  browser is clicked with Shift let go in the frame of the release, or just
  before it, then the body is added; Ctrl let go so takes a selected body
  out; a sketch's row clicked so joins the selection.

The statements below come from Janelle's report on the build with SEL-30 to
SEL-41 ("I can see that I am selecting a face, but the face should change
color"): the selection was right, its colours did not reach the screen. A
face's highlight was drawn as a second draw of its triangles through the
face pipeline, whose `Less` depth test fails at the depth the face itself
wrote, so the tint never showed; edges were one-pixel lines. The tests read
the frame the renderer is given (and, where a GPU adapter exists, its
pixels, `render::highlight_tests`).

- **SEL-42 (UI)** Given the scene of SEL-1, when the pointer rests on the
  box's top, then the frame tints that face in the hover colour and no
  other; when it is clicked, then in the selection colour; when the front is
  Shift+clicked, then both are tinted selected; when the top is
  Ctrl+clicked, then it is tinted as hovered only (the pointer is on it) and
  the front stays selected; the box is drawn in its own colour throughout.
- **SEL-43 (UI)** Given the Fillet dialog holding the box's top front edge,
  then the frame draws that edge (on the box before the fillet) as a thick
  line in the selection colour; the bottom front edge under the pointer in
  the hover colour; the front face under the pointer tinted in the hover
  colour on the box before the fillet; the preview is not tinted.
- **SEL-44 (UI)** Given an edge under the pointer, then the frame draws it
  as a line of the hover colour and width; once clicked, of the selection
  colour and width; no face is tinted.
- **SEL-45 (UI)** Given a body selected as a body, then its whole mesh is
  tinted in the selection colour while its draws keep the body colour; given
  Select Body Priority and the pointer on another body, that body is tinted
  whole in the hover colour.
- **SEL-46 (UI)** Given a mesh body under the pointer, then it is tinted
  whole in the hover colour.
- **SEL-47 (UI)** Given a body selected and a sketch made active, then the
  body's tint is fainter than without the sketch, and still there.
- **SEL-48** Given each theme, then its edge highlight colours have a
  contrast of at least 3:1 with its canvas, its hover tint over the default
  body colour is clearly bluer than the body and its selection tint bluer
  still, and the hover is the lighter of the two.
- **SEL-49 (UI)** Given Fillet waiting for its first edge, when two edges
  are clicked with Shift held, then no feature and no undo step exist yet,
  the status bar says to release Shift and both edges are drawn selected;
  when Shift is released, then one fillet of both edges exists, one undo
  step; in its dialog a third edge clicked with Shift held is counted by
  the field ("3 edges") but not applied until Shift is released.
- **SEL-50 (UI)** Given an Extrude waiting for one of three profiles, when
  two profiles are clicked with Shift held, then the feature count and the
  undo depth are unchanged, the feature still waits and the two profiles
  are tinted selected (the third, under the pointer, in the hover tint);
  when Shift is released, then the Extrude takes both and its preview runs,
  one undo step; a plain click on the third adds it at once.

## 8. Canvas manipulators

Written in October 2026 from Janelle's report on the wired build
("extruding is missing handle, as is fillet and chamfer, and as far as I can
tell, all of the tools are missing a handle"). The target behaviour is in
`solid-create.md` 0.4 and in the tool sections above (1.1 Press Pull's
hand-off, 1.2 Fillet, 1.3 Chamfer, 1.4 Shell's thickness arrow, 1.5 Draft's
angle handle, 1.13 the Move triad, 2.1 Offset Plane); this chapter maps
DeuteriumCAD's handles onto it and lists the acceptance statements. The tests
are `crates/cad-app/src/manipulator/tests.rs` (the real application,
headless, dragged as a hand drags) and `crates/cad-api/src/tests/handles.rs`
(the anchors).

### 8.1 DeuteriumCAD mapping

| Target | DeuteriumCAD | Status |
|--------|---------|--------|
| Every numeric input of a modelling tool has a canvas handle (`solid-create.md` 0.4) | `feature.handles` (cad-api) gives a dialog's handles from the document as the feature sees it (the bodies before it, its sketch and profiles, its evaluated plane); `cad_app::manipulator` draws them over the model at a fixed size on the screen, hit-tests and drags them; each dialog has them while it is open | OK |
| Look: white, blue when active, a value box | white arrows, knobs and arcs on a dark rim, blue under the pointer or while dragged (the triad red, green and blue, lighter when active); the hot handle's value beside it in document units | PARTIAL (the value box cannot be typed in; the dialog's field can) |
| Dragging changes the value live with the preview | past the drag threshold the pointer's ray is projected onto the handle's axis (the closest point between the ray and the axis line) or onto an arc's plane (the angle about its axis, unwrapped past a half turn); the change since the press over the handle's scale is the change of the value; the dialog's field gets it at the display precision and `feature.edit` runs it as the field does | OK |
| Snapping while dragging | `Shift` snaps a distance to the grid step (the Grid Settings snap increment when set) and an angle to 5° | OK (the target increments to verify) |
| One undo step per drag, `Esc` | the release makes the drag's edits one step; `Esc` during the drag rolls them back, puts the field's text back and leaves no step (the dialog stays open); OK keeps the dialog one step | OK |
| Typing moves the handle | the handles are read again whenever the document changes | OK |
| A click on a handle | a press that goes past the drag threshold belongs to the handle (no window, no pick); a press released where it went down is an ordinary click on what lies under the handle, so a selection field goes on taking its clicks | OK (the target behaviour to verify) |
| Press Pull | a face: the Offset Face arrow; an edge: the Fillet knob; a profile: the Extrude arrow | OK |
| Fillet | a knob on the middle of the round over the first edge, pulled across the edge along the bisector of its faces (into the material at a convex edge, out of it at a concave one); with Chord Length it is scaled to the chord; none for a variable radius | OK |
| Chamfer | equal distances: an arrow at the middle of the cut; two distances: an arrow along each face from the edge (the first distance on the face of the edge's first coedge, Flip swaps them); distance and angle: the distance arrow | PARTIAL (no angle handle) |
| Shell | the thickness arrow on the first open face pointing into the body (out of it for Outside; on the top of a closed shell) | OK |
| Draft | an arc at the first face: the angle from the pull direction about the hinge (square to the face's normal and the pull), the face leaning in as it grows | PARTIAL (no pull-direction arrow) |
| Offset Face | an arrow on the first face along its normal | OK |
| Offset Plane | an arrow at the plane along its normal | OK |
| Move/Copy triad | see 4.1 (the triad row) | PARTIAL |
| Split Body, Split Face (DeuteriumCAD's Offset and Angle, modelled on Offset Plane's arrow and Plane at Angle's rotator, 2.1 and 2.2) | an arrow along the cutting plane's normal for Offset, its grip in the middle of the cut (the middle of the feature's edges in the cutting plane: the cut faces' outline, the lines Split Face draws; else of the plane's crossing of the body's box), its zero on the plane the offset starts from; with a line tool an arc about the line for Angle, centred level with the middle of the cut, its knob in the cutting plane on the side of the cut | OK |
| Other construction tools, Scale, Section Analysis, primitives | no handles | GAP |

### 8.2 Acceptance statements (MAN)

MAN-1 to MAN-6 (Extrude, Revolve, Hole, the patterns, Thicken) are in
`solid-create.md` 28.14.

- **MAN-7 (UI)** Given the Fillet dialog holding the box's top front edge at
  1 mm, then its handle is a knob on the middle of the round, pulled across
  the edge into the box; dragged 3 mm of radius, the field reads 4 mm and
  after OK the round is a cylinder of radius 4 mm. (to verify)
- **MAN-8 (UI)** Given the Chamfer dialog with two distances, then an arrow
  lies along each face from the edge, its grip on the cut; dragging the
  second 1 mm makes Distance 2 1 mm longer and leaves Distance alone; with
  Flip the arrows change faces with the distances (the kernel's tool
  construction used to ignore Flip on a single straight edge between
  planes; fixed with these handles). (The handles to verify.)
- **MAN-9 (UI)** Given Offset Plane from XY by 5 mm, when its arrow is
  dragged 7 mm, then the plane is at z 12 after OK. (to verify)
- **MAN-10 (UI)** Given Press Pull or Offset Face on the box's top, Shell
  open at the top, Draft of the front about XY, then each dialog shows its
  one handle; dragging them sets Distance 3 mm (from 1 mm), Thickness 2 mm
  (from 1 mm) and Angle 15° (from 3°); Cancel takes the handles away.
  (to verify)
- **MAN-11 (UI)** Given Move/Copy of the box, then the triad's three arrows
  stand at the box's middle with a ring about Z through it (the Axis Point
  starts there); the X arrow dragged 12 mm puts 12 mm in the Translation's
  first value and moves the box 12 mm along X, and OK keeps it.
- **MAN-12 (UI)** Given the Extrude dialog, when 25 is typed in Distance,
  then the arrow moves to the new top (the screen point of z 25).
- **MAN-13 (UI)** Given a handle dragged past the threshold, when `Esc` is
  pressed before the release, then the field shows its old text, the
  preview and the undo depth are as before the press, the dialog stays open
  and the release changes nothing. (to verify)
- **MAN-14 (UI)** Given Edit Feature on an extrude, when its arrow is
  dragged (many edits on the way), then the undo depth grows by one; OK
  keeps one step, and one Undo brings the old distance back.
- **MAN-15 (UI)** Given `Shift` held, when the extrude arrow is dragged
  7.3 mm, then the distance is a multiple of the grid step within half a
  step of 17.3 mm; Move's ring dragged 47° with `Shift` gives 45°.
  (to verify)
- **MAN-16 (UI)** Given the Shell dialog holding the top face, when its
  arrow is dragged, then the Faces field still holds the top and no
  selection window is drawn; when the arrow's grip (the middle of the top)
  is clicked without moving, then the click reaches the field, which gives
  the top up, and the dialog stays. (to verify)
- **MAN-17 (UI)** Given an inch document with length precision 3, then a
  dragged length goes into the field as `1 in` for 25.4 mm and `1.181 in`
  for 30 mm, a radius never below `0.001 in`, and an angle as `30.12 deg`.
- **MAN-18 (API)** Given each feature above, then `feature.handles` lists
  its handles with key, kind, unit, origin, axis, value, scale and grip: an
  extrude's grip on its far face, a fillet's knob on the round, a chamfer's
  arrows on the cut (flipped too), an offset plane's at the plane, a hole's
  depth at its bottom and its diameter on the rim, an offset face's on the
  moved face, a shell's on the inner wall, a draft's arc leaning in, the Move
  triad where the move takes the middle of the bodies, a revolve's arc at
  the distance of the profiles' middle, the pattern arrow at the last copy.
- **MAN-19 (API, DeuteriumCAD)** Given a 10 mm cube centred on the origin split
  by XY at Offset 2 mm, then `feature.handles` lists one arrow, `offset`,
  along +Z from the origin with its grip at (0, 0, 2) in the middle of the
  cut; set 1.5 mm further (as a drag sets the field) the cut is at z 3.5
  (150 mm³ above it) and the grip with it, and back through the plane at
  −3 mm 200 mm³ are above it. Given a split through a straight edge, then
  an `angle` arc about the edge follows the arrow, centred level with the
  middle of the cut, its knob in the cutting plane; a quarter turn by its
  parameter turns the cut and the arrow with it. Split Face's arrow sits
  in the middle of the lines it draws, and with a construction plane as
  its tool there is no arc. The split's handles are an extension modelled
  on Offset Plane's arrow manipulator (normal to the base) and Plane at
  Angle's rotator around the line (2.1, 2.2).
- **MAN-20 (UI, DeuteriumCAD)** Given a box and a construction plane at z 5,
  when Split Body starts from the ribbon with the box selected, then the
  waiting dialog shows Offset (no Angle while there is no line); when
  2 mm is typed there and the plane picked, then the preview cuts at z 7
  and the feature's dialog shows Offset 2 mm and the Offset arrow on the
  cut; typing 1 mm moves the arrow; dragging it 2 mm up makes the field
  3 mm and the preview follows, one undo step; OK keeps 3 mm.
- **MAN-21 (UI, DeuteriumCAD)** Given Split Face of the box's top with a
  construction plane, then its dialog shows Offset and no Angle, and the
  arrow lies on the line it draws. Given Split Body of the box through a
  straight edge standing over its middle, then the dialog shows Offset
  and Angle and the canvas an arc about the edge; dragged 45° with Shift,
  Angle reads 45 deg and after OK the halves are cut on the diagonal.
