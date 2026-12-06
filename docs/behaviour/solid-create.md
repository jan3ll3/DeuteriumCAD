# Behaviour specification: SOLID > CREATE

Status: specification and source of truth for implementing the Design
workspace **Solid > Create** tools in DeuteriumCAD. Sibling documents in this
folder: `sketch.md` (sketch mode) and `solid-modify-construct.md` (Solid >
Modify and Construct, including Press Pull). Implementation ground rules are
in `AGENTS.md`: every operation is a command first (`cad-api::commands`),
persistent naming, millimetres and radians in the kernel, degrees only at the
UI boundary.

## How to read this document

Statements marked (to verify) are provisional: settle them before a test pins
them down.

Wording rules:

- Quoted UI strings (`One Side`, `Half Length`, `New Body`) are the exact UI
  labels (tool names, dialog fields, options, menu items); reproduce them
  exactly (capitalisation included) in DeuteriumCAD's dialogs and palette. MCP
  argument values stay snake_case (`one_side`, `half_length`, `new_body`).
- "Dialog" is the command dialog (the panel with OK / Cancel that opens when
  a command starts); "canvas" is the 3D viewport.
- Lengths are millimetres and angles degrees at the UI boundary, as in a
  metric document.
- Where two labels for the same control are in use, every variant is listed
  and the one to implement is named.

## Table of contents

- [0. Shared behaviour of all Create tools](#0-shared-behaviour-of-all-create-tools)
  (toolbar, shortcuts, dialog anatomy, value boxes, manipulators, preview,
  Operation and Objects To Cut, timeline/browser results, editing, message
  texts)
- [1. Create Sketch](#1-create-sketch)
- [2. Extrude](#2-extrude)
- [3. Revolve](#3-revolve)
- [4. Sweep](#4-sweep)
- [5. Loft](#5-loft)
- [6. Rib](#6-rib)
- [7. Web](#7-web)
- [8. Emboss](#8-emboss)
- [9. Hole](#9-hole)
- [10. Thread](#10-thread)
- [11-16. Primitives: common behaviour](#11-16-primitives-common-behaviour)
  - [11. Box](#11-box), [12. Cylinder](#12-cylinder),
    [13. Sphere](#13-sphere), [14. Torus](#14-torus),
    [15. Coil](#15-coil), [16. Pipe](#16-pipe)
- [17-19. Patterns: common behaviour](#17-19-patterns-common-behaviour)
  - [17. Rectangular Pattern](#17-rectangular-pattern),
    [18. Circular Pattern](#18-circular-pattern),
    [19. Pattern on Path](#19-pattern-on-path)
- [20. Mirror](#20-mirror)
- [21. Thicken](#21-thicken)
- [22. Boundary Fill](#22-boundary-fill)
- [23. Create Form (summary)](#23-create-form-summary)
- [24. Create Base Feature (summary)](#24-create-base-feature-summary)
- [25. Derive (summary)](#25-derive-summary)
- [26. New Component, design types and the active component](#26-new-component-design-types-and-the-active-component)
- [27. DeuteriumCAD mapping](#27-deuteriumcad-mapping)
- [28. Acceptance statements](#28-acceptance-statements)
- [29. Open questions](#29-open-questions)

## 0. Shared behaviour of all Create tools

Everything in this section applies to every tool below unless the tool's
section overrides it. Implement it once (dialog framework, selection boxes,
value boxes, manipulators, preview, commit, timeline entry) and reuse it.

### 0.1 Where the tools live

- All tools are in the **Design** workspace, **SOLID** tab, **CREATE**
  panel; every path is `Design > Solid > Create > <Tool>`. The panel shows
  a few pinned icons and a `CREATE` dropdown arrow listing every tool
  (to verify). Hole, Thread and some primitives also appear in the
  Generative Design, Simulation and Manufacture workspaces with a different
  layout.
- Dropdown order (top to bottom) (to verify), group separators shown as
  `---`:
  `New Component`, `Create Sketch`, `Create Form`, `Create Base Feature`,
  `Create PCB >` (out of scope), `Derive`, `---`, `Extrude`, `Revolve`,
  `Sweep`, `Loft`, `Rib`, `Web`, `Emboss`, `---`, `Hole`, `Thread`, `---`,
  `Box`, `Cylinder`, `Sphere`, `Torus`, `Coil`, `Pipe`, `---`,
  `Pattern >` (`Rectangular Pattern`, `Circular Pattern`, `Pattern on Path`),
  `Mirror`, `Thicken`, `Boundary Fill`.
  Boundary Fill sits near the bottom of the dropdown. `New Component` also
  sits on the Assembly tab and in the browser context menu (see section 26).
- Plastic-tab tools (Boss, Snap Fit, Lip, Rest) belong to the Plastic tab;
  out of scope here (checklist section 6).
- Rib and Web draft/fillet options and dialog **presets** are advanced
  options; DeuteriumCAD implements the base options first (presets: section
  0.2).
- Default shortcuts relevant to Create: `E` Extrude, `H` Hole, `Q` Press
  Pull (Modify; on a sketch profile it opens the Extrude dialog), `S` Model
  Toolbox (a searchable command box; "Add to Shortcuts" pins a command),
  `Ctrl+B` Compute All. Revolve, Sweep and Loft have no default shortcut;
  the other Create tools have none either (to verify). Shortcuts are bound
  per workspace and do not fire while a text field has focus. A shortcut can
  be assigned from the three-dot menu that appears when hovering a toolbar
  command.
- Context menu / marking menu: right-clicking a selected profile offers
  `Extrude`; with a planar face preselected it offers
  `Create Sketch`; `Press Pull` sits in the marking-menu slot
  to the right of the cursor. The marking menu has a "Repeat Last
  Command" entry for repeatable commands, displayed as
  `Repeat <Command>` (for example `Repeat Extrude`, `Repeat Thread`; the
  other labels to verify).

### 0.2 Command dialog anatomy

Every command dialog shares this anatomy; details still to verify are
marked:

- Inputs are stacked vertically in a fixed order, label on the left and
  control on the right, `OK` and `Cancel` at the bottom. All commands share a
  default dialog position and width; the height fits the visible rows; a
  resize by the user becomes the new default. A help button sits in
  the lower-left corner when the command has a help page.
- Dialog titles are the command name (`Revolve`, `Sweep`, `Loft`, `Box`...);
  editing an existing feature shows `Edit Feature` (or a tool-specific title
  such as `Edit Hole`, `Edit Thread`).
- Sweep and Loft dialogs have `Feature` and `Analysis` tabs (section 4.3).
- Control styles: labeled-icon dropdowns (Extrude's `Direction`,
  `Operation`, extents), button rows (single choice), checkboxes, value
  boxes, selection boxes, collapsible groups, tabs.
- **Selection box**: one selection box has focus at a time and the
  prompt shows beside the cursor; filters limit what can be picked; a
  pre-existing selection is used to fill the box when the command starts.
  Display (to verify): `Select` (arrow icon) while empty, `1 selected` /
  `N selected` with an `x` clear button when filled, active box highlighted
  in blue. When a box is satisfied the next required box takes focus
  (Revolve `Profile` to `Axis`, Sweep `Profile` to `Path`) (to verify).
- **Obstructed entities**: click and hold to get a pick list of everything
  under the cursor and choose the wanted item (for example `Profile`).
- Conditional rows appear and disappear as choices change; hidden rows keep
  their value while the command stays open (to verify).
- `OK` is disabled while inputs are invalid; an unparseable value is shown in
  red.
- **Presets** (advanced option): a preset dropdown with a `+` icon
  next to the first row and a `More` menu with `Save`, `Rename`, `Delete`,
  `Sort By` (`Name`, `Last Created`, `Last Modified`, `Last Used`) and `Set
  As Default` (`Current`, `Last Used`, `Defaults`); presets are stored
  locally; a modified preset shows an asterisk. Without presets the dialogs
  do **not** remember last-used values between invocations. DeuteriumCAD: no
  persistence by default; presets optional later.
- Keys:
  - `Enter` commits like `OK`. `Enter` while typing in a
    value box accepts the value and commits (to verify).
  - `Esc` cancels: preview discarded, nothing added to the timeline
    (to verify).
  - `Tab` moves between value boxes, including the boxes attached to
    manipulators (seen for the primitives' base input; the other tools to
    verify).
  - Pan and orbit during a command only pause it.
- Starting another command while a dialog is open executes the open command
  as if `OK` were pressed when its inputs are valid and cancels it otherwise
  (to verify).
- `Ctrl+Z` after OK undoes the whole command as **one** step named after the
  command.

### 0.3 Value boxes, expressions and parameters

- Every numeric box (dialog row or floating canvas box) accepts a value, an
  equation or a function with units; parameter names autocomplete while
  typing.
- Operators `+ - * / ^ %` and parentheses; `;` separates function arguments
  (commas are discouraged); comparisons and logic (`if(test; a; b)`, `and`,
  `or`, `not`); functions: trig and hyperbolic, `sqrt`, `sign`, `exp`,
  `floor`, `ceil`, `round`, `abs`, `max`, `min`, `ln`, `log`, `pow`,
  `random`; constants `PI`, `E`, `Gravity`, `SpeedOfLight`.
- Length units `mm cm m hm micron in ft yd mi nauticalMile mil`; angle units
  `rad deg grad`. A number without a unit uses the document unit (lengths)
  or degrees (angles) (to verify).
- Typing `Name=50` in any parametric field creates a user parameter `Name`
  (added to Favorites) and uses it.
- An icon in the field toggles between showing the expression and the value.
- Feature values become **model parameters** automatically; **Change
  Parameters** lists them grouped by component, then by feature, with columns
  `Parameter`, `Name`, `Unit`, `Expression`, `Value`, `Comments`. The auto
  names are `d1`, `d2`, ... (to verify).
- DeuteriumCAD's kernel uses millimetres and radians and its command layer takes
  expression strings; keep that boundary.

### 0.4 Canvas manipulators

- A distance row is paired with an **arrow manipulator** you drag; it stays
  hidden until there is enough input to place it. Dragging the
  arrow back through zero gives a negative value in the opposite direction
  (for example a drag to 20 mm, then on to -10 mm).
- Angle rows (taper, revolve angle) are paired with an angle widget,
  drawn as a rotary handle (to verify).
- Each manipulator carries a floating value box that accepts the same input
  as the dialog row.
- The active manipulator is a solid blue arrow with a white outline, inactive
  ones are white/grey outline arrows; the active dimension shows as a thin
  dimension line with a floating value such as `50.00` (two decimals, no
  unit).
- No snapping to geometry while dragging (to verify).

### 0.5 Live preview

- Every input change discards the previous preview and recomputes it.
- Preview body: translucent light blue; base profiles outlined in bright
  blue. Material removed by a cut previews as a translucent red volume
  (to verify).
- If the operation cannot be computed there is no preview and the dialog
  shows the warning/error text (to verify).

### 0.6 The Operation row

Tools that create solid material share one `Operation` dropdown, in this
order:

| Label | Meaning |
|-------|---------|
| `Join` | Adds the new material to the existing body or bodies it touches. |
| `Cut` | Removes the new volume from existing bodies. |
| `Intersect` | Keeps only the volume common to the new shape and the existing bodies. |
| `New Body` | Creates a separate body in the active component. |
| `New Component` | Creates a new component that contains the new body; **Hybrid Design only**. |

- Design types: **Part Design** (modelling tools, no child
  components, so no `New Component`), **Assembly Design** (assembling
  inserted components, modelling tools not available by default), **Hybrid
  Design** (internal and external components plus modelling). The default
  type is set in Preferences > General and preselected by File > New;
  `Ctrl+N` creates the default type. Part to Assembly/Hybrid conversion is
  allowed any time, the reverse only without child components.
- Surface-tab variants offer only `New Body` and `New Component`.
- Automatic operation:
  - no bodies: `New Body`;
  - extruding from a body face: `Join`;
  - when the new shape overlaps a solid the default moves to `Cut`; a drag
    shows New Body, then Join once the drag reaches the body, then Cut as
    the overlap deepens;
  - the same switching applies to Revolve, Sweep and Loft;
  - a manual choice is **locked**: switch automatically until the user picks
    an operation, then keep the user's choice. Automatic switching must
    never change a hand-picked operation.
- `Join` that touches nothing creates a new body (to verify).
- `Cut` or `Intersect` with nothing to act on: `No target body found to cut
  or intersect`.
- **Objects To Cut**: at creation only **visible** bodies take part
  (hidden bodies are ignored) and the dialog lets the user check or uncheck
  the intersected bodies; when an existing feature is edited the row offers
  `Auto-Select` (recompute the participating bodies from what is visible now)
  or `# Bodies` (keep the bodies used at creation). The row appears for
  `Cut` and for `Intersect`. With no bodies listed, every intersected body
  participates. When a cut fails, this list shows which bodies took part.
- New material goes to the **active component**.

### 0.7 Results in the timeline and browser

- Each committed command adds **one** timeline feature at the marker, with
  the tool's icon; the feature `name` is what the timeline shows.
  Names are the tool name plus a counter (`Extrude1`, `Revolve2`, `Hole1`,
  `Box1`) (to verify); per-tool patterns are in each section.
- New bodies are `Body1`, `Body2`, ... in the component's `Bodies` folder
  (to verify); a `New Component` result is `Component1` shown as the
  occurrence `Component1:1` containing `Body1` (to verify). A Hybrid
  design with child components is listed as an assembly in the data panel.
- The consumed sketch is hidden automatically: preference "Auto hide sketch
  on feature creation" (Preferences > General > Design, on by default).
- Timeline context menu: `Edit Feature`, `Rename`, `Suppress
  Features` / `Unsuppress Features` (dependants are suppressed too and shown
  dimmed), `Find in Browser`, `Create Group`, `Create Selection Set`;
  features can be dragged to reorder but not before what they depend on.
- Direct modelling (preference `Default Modeling Mode`: `Parametric Modeling
  Mode`, `Direct Modeling Mode`, `Prompt`): no timeline; features are
  listed in the browser and only some (Fillet, Chamfer, Hole) stay
  editable.

### 0.8 Editing an existing feature

- Double-click the timeline feature or right-click > `Edit Feature`;
  right-clicking a face of the result also offers `Edit Feature`.
  The same dialog opens with the stored values.
- While editing, the timeline rolls back to the feature and is restored on
  OK.
- Sketch-based features also offer `Edit Profile Sketch` (to verify).
- Health states: Healthy, Warning, Error, Suppressed,
  RolledBack, Unknown, each warning/error with a message; shown as
  yellow/red timeline markers with the message on hover (to verify).
  `Compute All` recomputes the whole timeline.

### 0.9 Known message texts

| Situation | Text |
|-----------|------|
| Cut or Intersect with nothing to act on | `No target body found to cut or intersect` |
| Extrude `To Object` target not reached | `Cannot complete extrusion` |
| Extrude profile that the kernel rejects (for example from a broken DXF) | `The extrude profile is not valid.` |
| Hole on sketch points with no body under them | the "no target body" error, reworded |
| Loft rail that misses a section | `The selected rail does not touch all the profiles` |
| G2 loft on imported geometry with gaps | `This function is not tolerant modeling compatible` |
| Anything else | each section gives the DeuteriumCAD wording to use |

## 1. Create Sketch

The entry point of every sketch-based Create tool. Sketch mode itself (tools,
constraints, Sketch Palette, Finish Sketch) is specified in `sketch.md`; this
section covers how the command behaves from the Create panel.

- Location: `Design > Solid > Create > Create Sketch`, also a quick button at
  the left of the Solid toolbar (to verify); with a planar
  face preselected the canvas marking menu offers `Create Sketch`.
  No default shortcut (to verify).
- A sketch is created on a construction plane or a planar face and belongs
  to the active occurrence's component; created on a face it projects that
  face's edges (a sketch on a face can also be created empty, without the
  projected edges); sketches can also be created inside a base feature or
  form feature while it is being edited.
- UI flow (to verify):
  1. If a planar face, construction plane or origin plane is preselected, the
     sketch is created on it at once; there is no dialog and no OK.
  2. Otherwise the three origin planes are shown temporarily at the origin
     and the cursor prompt asks for a plane or planar face; hovering
     highlights the candidate, clicking creates the sketch, `Esc` cancels.
- On creation (to verify):
  - a sketch `Sketch<n>` appears in the active component's `Sketches` folder
    and in the timeline;
  - with the preference "Auto look at sketch" on, the camera turns to look at
    the sketch plane (the preference also says whether the camera switches
    to orthographic);
  - the SKETCH contextual tab (with `Finish Sketch` at its right end) and
    the Sketch Palette open;
  - model edges are projected according to the preferences "Auto project
    edges on reference" and "Auto project geometry".
- Starting Extrude (or another sketch-based tool) while a sketch is active
  finishes the sketch and starts the tool with its profiles selectable
  (to verify).

## 2. Extrude

Adds depth to sketch profiles, planar faces or sketch text, optionally
tapered, as a solid or as a thin wall.

### 2.1 Location and entry

- `Design > Solid > Create > Extrude`; shortcut `E`; right-click a
  selected profile > `Extrude`. The Surface tab has its own Extrude for
  surface bodies (operations `New Body` and `New Component` only); the Form
  environment's Extrude is a different tool.
- `Press Pull` (`Q`, `Modify`) routes by what is picked: a sketch
  profile opens the **Extrude** dialog, an edge opens Fillet, a face opens
  Offset Face (`solid-modify-construct.md`). A Press Pull on a profile
  records an `Extrude` feature (to verify).
- **Profiles input**: closed sketch profiles (regions), planar faces
  and sketch text, all **coplanar**; one selection may mix profiles, planar
  faces and text. Thin Extrude also takes open profiles.
  Selecting a sketch in the browser or timeline selects all its profiles and
  geometry including text.
- **Automatic pick**: if only one profile is visible, Extrude selects
  it automatically (there is no setting to turn this off).
- **Preselection**: profiles selected before the command (for
  example Shift-click several, then right-click > `Extrude`) fill `Profiles`.
- Selection gestures: inside the command `Ctrl`/`Command` modifies the set
  while the preview is shown; a plain click on a profile
  toggles it (to verify); window selection of profiles (to verify); an
  obstructed profile is reached by click-and-hold and choosing `Profile` from
  the pick list. In a ring, clicking between the circles picks the
  ring and clicking inside the inner circle picks the disc (to verify).
- A non-coplanar pick is refused (how the UI signals it: to verify).

### 2.2 Dialog `Extrude`

Rows in this order (the exact on-screen order to verify). Alternative labels
for the same control are noted; **use the first label given**.

| # | Row | Control | Values (exact labels) | Default | Shown when |
|---|-----|---------|-----------------------|---------|------------|
| 0 | presets | preset dropdown, `+`, `More` | section 0.2 | | presets enabled (advanced option) |
| 1 | `Type` | two-icon button row (to verify) | `Extrude`, `Thin Extrude` | `Extrude` (to verify) | always |
| 2 | `Profiles` | selection | profiles, planar faces, sketch text, coplanar | the single visible profile, or the preselection | always |
| 3 | `Tangent Chain` | checkbox | adds tangentially connected curves automatically | on (to verify) | `Thin Extrude` |
| 4 | `Start` | dropdown | `Profile Plane`, `Offset`, `Object` (Surface tab variant: `Profile Plane`, `Offset Plane`, `From Object`) | `Profile Plane` | always |
| 4a | `Offset` | distance box | signed length | `0 mm` (to verify) | `Start` = `Offset` **or** `Object` |
| 4b | `Object` | selection | a face or construction plane; a face must be large enough to contain the projected profile | none | `Start` = `Object` |
| 5 | `Direction` | labeled-icon dropdown | `One Side`, `Two Sides`, `Symmetric` | `One Side` (to verify) | always |
| 5a | `Measurement` | icon buttons (to verify) | `Half Length`, `Whole Length` | `Half Length` (to verify) | `Symmetric` |
| 6 | `Extent Type` | labeled-icon dropdown | `Distance`, `To Object`, `All` (row label variants: `Extent`, `Extents`) | `Distance` (to verify) | always; once per side with `Two Sides` |
| 6a | `Distance` | distance box + arrow | signed length expression | `0 mm` with no solid preview until set (to verify) | `Distance` |
| 6b | `Object` | selection (`Select` button) | body, face, construction plane or point, sketch point/vertex (for example a sketch line end point), or a profile | none | `To Object` |
| 6c | `Extend` | dropdown | face or plane target: `To Selected Face`, `To Adjacent Faces`; body target: `To Body`, `Through Body` (older label variant: `Chain Faces` with `Extend Faces` / `Chain Faces`) | body: `To Body` (near side by default); face: `To Selected Face` (to verify) | `To Object` |
| 6d | `Offset` | distance box | signed offset from the target | `0 mm` | `To Object` |
| 6e | `Flip` | toggle | reverses the direction | off | `All` |
| 7 | `Taper Angle` | angle box + canvas widget | signed: **negative tapers inward, positive outward**; limits to verify | `0 deg` | always; one per side with `Two Sides` |
| 8 | `Wall Thickness` | distance box | length > 0 | (to verify) | `Thin Extrude` |
| 9 | `Wall Location` | icon buttons (to verify) | `Side 1`, `Center`, `Side 2` | `Side 1` (to verify) | `Thin Extrude`; per side with `Two Sides` |
| 10 | `Operation` | labeled-icon dropdown | `Join`, `Cut`, `Intersect`, `New Body`, `New Component` | automatic (section 0.6) | always; `New Component` only in Hybrid designs |
| 11 | `Objects To Cut` | creation: check/uncheck intersected bodies; edit: `Auto-Select` / `# Bodies` | bodies | all intersected **visible** bodies | `Cut` and `Intersect` |

**Semantics**:

- `Two Sides`: the dialog shows `Side 1` and `Side 2` sections, each with its
  own `Extent Type` and values (an `Object` row with a `Select` button when
  `To Object`) and its own taper; thin wall location and thickness are per
  side.
- `Measurement`: `Half Length` applies the distance to **each** side (total
  2 x d); `Whole Length` makes the distance the **total** (d / 2 per side).
  One taper angle applies to both sides.
- Distance sign: positive along the sketch-plane normal, negative opposite;
  the UI accepts negative values (a drag to -10 mm, for example).
- `All`: through every **visible** body along the direction; with several
  visible bodies the profile selection order decides direction and
  intersection behaviour; the result matches the preview. Hidden bodies are
  ignored by cuts and by `All`. `All` may be used on both sides.
- `To Object`: options are chaining (use the faces connected to the target
  versus extend the target), near or far side of a body (near by default),
  and a direction hint for ambiguous targets.
- `Wall Location`: `Side 1` and `Side 2` offset the wall to one side of the
  curves, `Center` straddles them; `Side 1` is the left of the curve
  direction seen from the sketch normal (to verify).
- Thin Extrude of a closed profile yields a hollow wall shape (to verify).

### 2.3 Canvas interaction

- The `Distance` row is paired with an **arrow** on the canvas that appears
  once a profile is selected; drag it or type in its floating value box.
  Dragging back through the profile plane gives a negative value.
  `Two Sides` shows two arrows. With `To Object`, clicking an arrow
  activates that side before the target is picked.
- The taper row is paired with an angle widget, drawn near the arrow
  (to verify); start-offset and wall-thickness handles (to verify).
- Typing `name=value` in the floating box creates a parameter.
- Automatic Join/Cut switching while dragging: section 0.6.

### 2.4 Preview, commit, cancel

- Live preview; cut volume in translucent red (to verify).
- `OK` or `Enter` commits; `Cancel` / `Esc` leave no trace
  (to verify); one undo step.

### 2.5 Results

- Timeline: one `Extrude<n>` feature (Thin Extrude is also an Extrude)
  (to verify); faces are classified as start faces (on the sketch
  plane), end faces and side faces; use these as `TopoName` tags.
- Bodies: with `New Body`, profiles that **touch** are merged into **one**
  body and cannot be kept apart; profiles that do not touch
  give separate bodies (to verify). `New Component` creates a component
  holding the new body. The merged body has no face where the
  profiles met: a rectangle and a circle overlapping it, picked as their
  three regions, extrude to one body whose faces are those of the union
  of the regions.
- DeuteriumCAD: `model.extrude` groups the picked profiles by the sketch
  curves they share (`cad_sketch::merge_profiles`): the shared pieces are
  dropped and the rest arranged again into the regions of the union, one
  body per connected group, for New Body as for Join, Cut and Intersect
  (the tools are the merged solids). Profiles that share a point only are
  separate bodies. A circular arc that crosses its circle's start is one
  cylindrical face (`cad_model::merge_faces` after the extrude). (EXT-M1)
  Acceptance 28.3 #47 and #47a.
- A spline that crosses itself (a figure-8 or infinity symbol drawn as
  one closed fit point spline) is split at its crossing by the sketch's
  profile extraction, so the sketch shows its lobes as separate profiles
  (the two lobes are shaded separately). DeuteriumCAD: the lobes are two
  profiles that share a point only, so one Extrude of both makes **two
  bodies that touch along the vertical line through the crossing**,
  each a sound solid of its own (two wall faces meeting at a real
  vertical edge at the crossing, never one wall whose seam is a crease);
  a loop that still crosses itself when it reaches the extrude (a
  profile built outside the sketch) is refused with `the profile's
  outline crosses itself` rather than extruded into a body that
  overlaps itself. (EXT-M2) Acceptance 28.3 #48a.
- The consumed sketch is hidden (preference, section 0.7).

### 2.6 Editing

- `Edit Feature` (double-click / context menu) reopens the dialog with the
  timeline rolled back; profiles can be added or removed, every row
  can change (to verify); cut features offer `Auto-Select` / `# Bodies`.
- A selected profile that disappears after a sketch edit makes the feature
  fail or warn; the user re-selects in `Edit Feature` (to verify).

### 2.7 Errors and warnings

| Condition | Behaviour |
|-----------|-----------|
| No profile selected | `OK` disabled |
| `Distance` = 0 | no solid preview, `OK` disabled; DeuteriumCAD wording "Distance must not be zero" (to verify) |
| Cut / Intersect with no overlapping visible body | `No target body found to cut or intersect` |
| `To Object` target not reached | `Cannot complete extrusion` |
| Start `Object` face smaller than the projected profile | fails (message text to choose) |
| Kernel rejects the profile | `The extrude profile is not valid.` |
| Taper large enough for the side faces to meet | fails, no preview (to verify) |
| Non-coplanar profiles | refused |
| Open curve with `Type` = `Extrude` | not selectable |

### 2.8 Expressions and parameters

`Distance`, `Offset`, `Taper Angle` and `Wall Thickness` accept expressions
(section 0.3); distance, taper and offsets are model parameters of the
feature.

## 3. Revolve

Spins one or more coplanar profiles or planar faces about a selected axis.

### 3.1 Location and entry

- `Design > Solid > Create > Revolve`; the dialog is titled `Revolve`.
  No default keyboard shortcut.
- With a profile preselected, `Profile` is filled and `Axis` becomes the
  active selection box (to verify).

### 3.2 Dialog `Revolve`

Rows in this order; whether `Direction` comes before the angle (rows 5 and
6) is to verify.

| # | Row | Control | Values (exact labels) | Default | Shown when |
|---|-----|---------|-----------------------|---------|------------|
| 1 | `Profile` | selection, multiple | coplanar sketch profiles or planar faces | preselection | always |
| 2 | `Axis` | selection, single | a linear or circular object: linear sketch curve, linear edge, cylindrical (or conical, toroidal) face, construction axis; origin axes are construction axes (to verify) | empty | always |
| 3 | `Project Axis` | checkbox | checked: the axis is projected onto the profile's sketch plane; unchecked: the axis is used where it is | unchecked (to verify) | always |
| 4 | `Extent Type` | dropdown | `Partial` (to an angle), `To Object` (to a body, face or plane), `Full` (360 degrees); older label variant `Angle` / `To` / `Full` (to verify) | `Partial` (to verify) | always |
| 5 | `Direction` | dropdown | with `Partial`: `One Side`, `Two Sides`, `Symmetric`; with `To Object`: `One Side`, `Two Sides`; hidden with `Full` | `One Side` (to verify) | `Partial`, `To Object` |
| 6 | `Angle` | angle value box plus canvas handle | the sweep angle; type it or drag the handle; `Two Sides` shows one angle per side | `360 deg` (to verify) | `Partial` |
| 6' | `Angle (To)` | selection | body, face, plane, vertex or construction point to revolve up to | empty | `To Object` |
| 7 | `Operation` | dropdown | section 0.6 | by context (to verify) | always |
| 8 | `Objects To Cut` | body list, `Auto-Select` / `# Bodies` | section 0.6 | | `Cut`, while editing |

Semantics:

- One side: the sign of the angle picks the rotation direction.
- `Symmetric`: the value applies to **each** side, so the total sweep is
  twice the value; there is no `Half Length` / `Whole Length` choice as in
  Extrude. This per-side meaning is the specification for DeuteriumCAD (how the
  dialog presents it: to verify).
- `Two Sides`: one angle per side; with `To Object` one target per side.
- `To Object` targets have options in the command layer (chained faces or
  extended entity, near or far side of a body, offset); the Revolve dialog
  shows none of them.
- Faces: the start faces lie on the sketch plane (for a symmetric revolve on
  the positive-normal side), end faces cap the other end, a full revolve has
  neither, side faces go around the perimeter.
- There is **no thin revolve** (no wall options).
- Project Axis: with the checkbox clear, an out-of-plane axis stays where it
  is; it is not projected silently (to verify).

### 3.3 Canvas interaction, preview, commit

- A draggable angle handle with a typed value as the alternative,
  shown as a rotary arrow on an arc about the axis with a floating value
  box, one per side for `Two Sides`, none for `Full` (to verify).
- Live preview before OK; OK/Enter, Cancel/Esc per section 0.2
  (to verify).

### 3.4 Results, editing, errors

- Timeline `Revolve<n>` (to verify; the feature `name` is what the
  timeline shows); bodies per section 0.7.
- Edit: double-click the timeline feature, right-click it > `Edit Feature`,
  or right-click a face of the result > `Edit Feature`; the dialog title is
  then `Edit Feature`.
- Errors (to verify): a profile that crosses the axis (material on both
  sides) fails; a profile edge lying on the axis is valid and closes the
  solid; an angle of 0 is invalid; two-sided angles totalling more than 360
  degrees are invalid. DeuteriumCAD wording for the axis case: "profile crosses
  the revolve axis".
- `Angle` accepts expressions and becomes a model parameter.

## 4. Sweep

Moves a profile, a planar face or a solid body along a path to form a new
body.

### 4.1 Location and entry

- `Design > Solid > Create > Sweep`; dialog `Sweep` with two tabs,
  `Feature` and `Analysis`. No default shortcut.

### 4.2 Dialog `Sweep`, Feature tab

Row order: Type, Profile, Body, Path, Guide Rail, Chain Selection,
Distance, Taper Angle, Twist Angle, Extent, Profile Scaling, Orientation,
Operation, Objects To Cut.

| Row | Control | Values (exact labels) | Default | Shown when |
|-----|---------|-----------------------|---------|------------|
| `Type` | dropdown | `Single Path`, `Path + Guide Rail`, `Path + Guide Surface`, `Solid Sweep` | `Single Path` (to verify) | always |
| `Profile` | selection | sketch profiles (several coplanar ones allowed) or a planar face | preselection | all types except `Solid Sweep` |
| `Body` | selection | one solid body (the tool body of a solid sweep) | | `Solid Sweep` |
| `Path` | selection | sketch curves and/or model edges, possibly from several sketches or bodies, which must connect end to end; one click on a curve adds every curve joined at its endpoints when chaining is on, tangency not required | | always |
| `Guide Rail` | selection | a curve controlling scale and orientation | | `Path + Guide Rail` |
| `Guide Surface` | selection | faces; tangent-connected faces are included by default | | `Path + Guide Surface` |
| `Chain Selection` | checkbox | selects tangentially connected geometry automatically (label variants: `Tangent Chain`, `Chaining`) | checked (to verify) | always (to verify) |
| `Distance` | value 0.00 to 1.00 plus drag handles on the path | fraction of the total path length, not a length | `1` | `Single Path`, `Path + Guide Surface`, and `Path + Guide Rail` with `Extent` = `Perpendicular To Path` |
| `Taper Angle` | angle value box | negative tapers inwards, positive outwards | `0 deg` | `Orientation` = `Perpendicular`, not with rails/surfaces |
| `Twist Angle` | angle value box | twist about the path, spread over the whole sweep length | `0 deg` | as `Taper Angle`; `Solid Sweep` needs a twist axis |
| `Extent` | dropdown | `Perpendicular To Path` (stops where the path is perpendicular to the rail's end; uses `Distance`), `Full Extents` (whole path; uses `Path Distance` and `Guide Rail Distance`) | `Perpendicular To Path` | `Path + Guide Rail` |
| `Profile Scaling` | dropdown | `Scale` (X and Y from the path-to-rail distance), `Stretch` (X only, height kept), `None` (rail gives orientation only) | `Scale` | `Path + Guide Rail` |
| `Flip Direction` | toggle | reverses the sweep direction; only for rail sweeps whose path runs on both sides of the profile | off (to verify) | `Path + Guide Rail` |
| `Orientation` | dropdown | `Perpendicular` (profile keeps its angle to the path), `Parallel` (profile keeps its orientation); `Solid Sweep` adds `Aligned` with an `Axis` selection | `Perpendicular` | `Single Path`, `Solid Sweep` |
| `Operation` | dropdown | section 0.6 | by context | always |
| `Objects To Cut` | body list | section 0.6 | | `Cut`, while editing |

Distances: the first distance defaults to 1.0; the second defaults to 0 on
a closed path and 1.0 otherwise and only matters when the path continues on
both sides of the profile (it is ignored with a guide rail). The UI labels
for the two distances when the profile sits in the middle of the path are
`Distance One` / `Distance Two` (to verify).

### 4.3 Analysis tab

`Analysis Type`: `None`, `Zebra`, `Curvature Map`, `Isocurve`; `Bodies`
selection of the bodies to analyse; the analysis is drawn on the live
preview. Default `None` (to verify). Same tab in Loft.

### 4.4 Canvas interaction

- `Distance` handles drag along the path; `Path Distance` and `Guide Rail
  Distance` handles appear with `Full Extents`. Taper and twist
  handles (to verify).

### 4.5 Results, editing, errors

- Timeline `Sweep<n>` (to verify); bodies per section 0.7.
- Practical rules: the rail must touch the profile exactly (use
  sketch Intersect, not Project, to make the contact point); several rail
  curves need tangency between them; twist cannot be limited to part of the
  path (split into several sweeps).
- Failures (message texts to choose) (to verify): self-intersection,
  path radius smaller than the profile, rail not touching the profile.

## 5. Loft

Creates a smooth shape between two or more profiles, faces, edge loops or
points.

### 5.1 Location and entry

- `Design > Solid > Create > Loft`; dialog `Loft` with `Feature` and
  `Analysis` tabs. No default shortcut.

### 5.2 Dialog `Loft`, Feature tab

Row order: Profiles, Guide Type, Rails/Guide, Chain Selection, Closed,
Takeoff Weight, Takeoff Angle, Tangency Weight, Tangent Edges, Operation,
Objects To Cut.

**Profiles table**:

- Each row holds a sketch profile, an edge or edge chain, a face (planar or
  not), or a sketch/construction point (with the point end conditions).
  At least two sections. Rows are in selection order and that is the loft
  order. Buttons: `Reorder`, `Add`, `Remove` (selected row). Drag-to-reorder
  (to verify). Point sections only first or last (to verify).
- Clicking a section's label on the canvas selects that row to edit its
  options; rails and centerlines have labels too.
- End conditions exist only on the first and last sections of an open
  (not `Closed`) loft.

**End condition labels** (implement the current set and accept the older
names as aliases):

| Labels | No condition | Sketch profile | Body edge or face | Point |
|--------|--------------|----------------|-------------------|-------|
| Current | `Connected` | `Direction` | `Connected (G0)`, `Tangent (G1)`, `Curvature (G2)` | `Sharp`, `Point Tangent` |
| Older names (aliases) | `Free` | `Direction` | `Tangent` (G1), `Smooth` (G2) | `Sharp`, `Point Tangent` |
| Where it applies | default for a new section | sketch sections only | edge sections, first/last only | `Sharp` is the default for points |

Labels to use (to verify): profile ends `Connected` (default) and
`Direction`; face/edge ends `Connected (G0)`, `Tangent (G1)`, `Curvature
(G2)`; point ends `Sharp` (default) and `Point Tangent`. The G0/G1/G2 names
are the same across Loft, Patch, Fillet and the Form environment.

**Sub-fields of the selected end**:

| Row | Shown for | Meaning | Default |
|-----|-----------|---------|---------------|
| `Takeoff Weight` | `Direction` | how strongly the takeoff angle pulls the loft | 1.0, must be > 0, unitless |
| `Takeoff Angle` | `Direction` | start angle measured from the sketch plane | 0 deg |
| `Tangency Weight` | `Tangent` / `Smooth` (G1/G2), `Point Tangent` | strength of the tangency | 1.0, must be > 0 |
| edge alignment | first/last section sharing a connected face, G1 or G2 | `Free Edges`, `Align Edges`, `Align to Surface` | `Free Edges` |

**Other rows**:

| Row | Control | Values | Default |
|-----|---------|--------|---------|
| `Guide Type` | two-option toggle | `Rails`, `Centerline` | `Rails` (to verify) |
| `Rails` / `Centerline` | selection table with Add / Remove | Rails: any number of 2D/3D curves, each must intersect every section, end on or past the first and last sections, and be tangent continuous; a model-edge rail has a G0/G1/G2 condition (default G0). Centerline: exactly one curve, need not intersect the sections, keeps the sections normal to it like a sweep. Choosing one kind replaces the other | |
| `Chain Selection` | on/off | on: adjacent edges are picked together as one section | on (to verify) |
| `Closed` | checkbox | joins the last section back to the first | off |
| `Tangent Edges` | `Merge` / `Keep` | `Merge` removes edges between tangent faces | `Merge` (to verify) |
| `Operation` | dropdown | section 0.6 | by context |
| `Objects To Cut` | body list | section 0.6 | |

### 5.3 Automatic behaviour

- Closed sections with the same number of corners are mapped corner to
  corner and oriented automatically; this does not apply to open sections,
  sections with different corner counts or centerline lofts.
- There is no manual point-mapping (connector) control.
- Start and end faces exist only when the loft is capped.

### 5.4 Results, editing, errors

- Timeline `Loft<n>` (to verify); bodies per section 0.7.
- Failures: a rail that does not touch every section (`The selected rail
  does not touch all the profiles`; the remedy is sketch Intersect rather
  than Project); curvature (G2) lofts on imported geometry with small gaps
  fail with a message about tolerant modelling (section 0.9); profiles or
  rails made of many short segments misbehave unless the pieces are
  tangent; switching an end from Tangent to Curvature can make the preview
  fail.

## 6. Rib

A thin feature built from an **open** sketch profile and extruded to the
nearest faces in a direction **parallel to the sketch plane**.

### 6.1 Location, entry, dialog `Rib`

- `Design > Solid > Create > Rib`; no default shortcut
  (to verify).
- Several rows have two labels; both are listed (label first, alias
  second). Implement the first label and accept the second as an alias.

| # | Row (label / alias) | Control | Values | Default | Shown when |
|---|---------------------|---------|--------|---------|------------|
| 0 | presets | header | `Last Used Values`, `Default Values`, `+`, `Reset`, `Save`, `Rename`, `Delete`, sort, `Set As Default` | | advanced option |
| 1 | `Profile` | selection | an open sketch profile (required) | preselection | always |
| 2 | `Direction` / `Thickness Direction` | icon toggle | `Symmetric` / `One Direction` (alias and icon: `One Side`): Symmetric puts half the thickness on each side of the profile, One Side puts all of it on one side | `Symmetric` (to verify) | always |
| 3 | `Start` | toggle | `Bottom` / `Top` (aliases: `From Bottom` / `From Top`): whether the thickness is measured from the bottom or the top | (to verify) | always |
| 4 | `Thickness` | distance box + handle | length > 0, measured **normal to the sketch plane** (to verify) | (to verify) | always |
| 5 | `Extent Type` | dropdown | `To Next` (stop at the nearest faces of a solid body) / `Depth` (alias `Distance`; fixed depth) | `To Next` (to verify) | always |
| 6 | `Depth` | distance box | length measured toward the nearest solid faces, parallel to the sketch plane | | `Extent Type` = `Depth` |
| 7 | `Flip Direction` | icon button | reverses the growth direction | | always |
| 8 | `Draft Angle` | angle box | taper of the rib walls | | advanced option |
| 9 | `Draft Pull Direction` + flip | selection + button | face or plane defining the pull | | advanced option |
| 10 | `Fillet Radius` | distance box | fillets where the rib meets the body | | advanced option |

- No Operation row: the rib always joins the body it reaches
  (to verify). A connected chain of open curves is accepted
  (to verify); Rib has no `Extend Curves` option (Web has).
- Manipulators: a distance handle for `Thickness`; a depth arrow for
  `Depth` (to verify).

### 6.2 Results and errors

- Timeline `Rib<n>` (to verify); consumed sketch hidden (section 0.7).
- Fails when no solid face is reached in the growth direction or the
  profile is closed (to verify); message texts to choose.

## 7. Web

A thin feature built from an **open** sketch profile and extruded to the
nearest faces in a direction **perpendicular to the sketch plane**;
dialog `Web`.

### 7.1 Dialog `Web`

| # | Row (label / alias) | Control | Values | Default | Shown when |
|---|---------------------|---------|--------|---------|------------|
| 0 | presets | header | as Rib | | advanced option |
| 1 | `Profile` | selection | open sketch profile(s); several curves (a grid of web lines) in one feature (to verify) | preselection | always |
| 2 | `Direction` / `Thickness Direction` | icon toggle | `Symmetric` / `One Direction` (`One Side`) | `Symmetric` (to verify) | always |
| 3 | `Start` | toggle | `Bottom` / `Top` | (to verify) | always |
| 4 | `Thickness` | distance box | wall thickness measured **in the sketch plane** across each curve | (to verify) | always |
| 5 | `Extent Type` | dropdown | `To Next` / `Depth` (alias `Distance`) | `To Next` (to verify) | always |
| 6 | `Depth` | distance box | depth perpendicular to the sketch plane toward the nearest solid faces | | `Depth` |
| 7 | `Flip Direction` | button | reverses the extrusion direction | | always |
| 8 | `Draft Angle` | angle box | | | advanced option |
| 9 | `Fillet Radius` | distance box | | | advanced option |
| 10 | `Extend Curves` | checkbox | checked: the web continues past the profile ends to the nearest solid faces; unchecked: it stops at the profile ends | checked | always |

Differences from Rib: direction perpendicular instead of parallel to
the sketch plane; `Extend Curves` exists; no draft pull direction.

### 7.2 Results and errors

- Timeline `Web<n>` (to verify); joined to the body (to verify); message
  texts to choose.

## 8. Emboss

Raises (`Emboss`) or recesses (`Deboss`) sketch profiles or sketch text on
faces of a solid body by a set depth, wrapping the profile onto the faces.

### 8.1 Dialog `Emboss`

| # | Row | Control | Values | Default | Notes |
|---|-----|---------|--------|---------|-------|
| 1 | `Sketch Profiles` | selection | 2D sketch profiles and sketch text, **not single-line fonts**; several must be coplanar | preselection | required |
| 2 | `Faces` | selection | faces of **one** solid body | | required |
| 3 | `Tangent Chain` | checkbox | also picks tangentially connected faces | on | |
| 4 | `Effect` | toggle | `Emboss` (adds material), `Deboss` (removes material) | `Emboss` (to verify) | linked to the sign of `Depth` |
| 5 | `Flip Normal` | icon button | flips the normal side of the selected profiles | | |
| 6 | `Depth` | distance box + depth handle | signed: positive embosses, negative debosses; changing the sign switches `Effect` and vice versa | (to verify) | model parameter |
| 7 | `Alignment` (group) | | appears once profiles and faces are selected | | |
| 7a | `Horizontal Distance` | distance box + handle | moves the profile horizontally on the faces | `0` | model parameter |
| 7b | `Vertical Distance` | distance box + handle | moves it vertically | `0` | model parameter |
| 7c | `Rotation Angle` | angle box + handle | rotates it | `0` | model parameter |

- Not present: size ratio/scale, a wrap-versus-project
  choice, To Object extents, an Operation dropdown. The profile is always
  wrapped onto the faces.
- What `Horizontal` and `Vertical` are measured against (sketch axes or
  face parameter directions): to verify.

### 8.2 Results, editing, errors

- The emboss stays linked to its sketch; editing the sketch updates it.
  Profiles, faces, tangent chain and the four values are editable.
  Timeline `Emboss<n>` (to verify).
- Profiles can distort on curved, slanted faces; failure when the depth is
  large against concave curvature or the profile runs off the faces
  (to verify); message texts to choose.

## 9. Hole

Drills simple, counterbore or countersink holes, optionally clearance-sized
or tapped from thread standards, into solid bodies.

### 9.1 Location and entry

- `Design > Solid > Create > Hole`; shortcut `H`.
  Hole and Thread are also present in the Generative Design, Simulation and
  Manufacture workspaces with a different layout.
- Points (or a selection set) can be preselected; they carry into the
  dialog.
- Dialog title `HOLE` when creating (to verify); the browser context menu
  item for an existing hole is `Edit Hole`.

### 9.2 Dialog `HOLE`

Rows in this order; the exact on-screen order and the control types are to
verify.

| # | Row | Control | Values (exact labels) | Default | Shown when |
|---|-----|---------|-----------------------|---------|------------|
| 1 | `Placement` | two-button group | `At Point (Single Hole)`, `From Sketch (Multiple Holes)` | `At Point` (to verify) | always |
| 2 | `Face/Point` | selection | At Point: a face, plane or sketch point for the centre; From Sketch: sketch points | preselection | always |
| 3 | `References` | selection (edges) | one required and one optional linear edge, each with a distance value box on the canvas (offsets measured perpendicular to each edge) | none | `At Point` only |
| 4 | `Extents` | dropdown | `Distance`, `To`, `All` | `Distance` (to verify) | always |
| 5 | `Flip Direction` | button | reverses the hole direction (placed next to Extents: to verify) | not flipped | always |
| 6 | `Hole Type` | button group | `Simple`, `Counterbore`, `Countersink`; **no Counterdrill or Spotface** (three values only) | `Simple` (to verify) | always |
| 7 | `Hole Tap Type` | button group | `Simple`, `Clearance`, `Tapped`, `Taper Tapped` | `Simple` | always |
| 8 | `Threads Library` (+ "more" menu) | dropdown | `Public Library` or a hub library; the "more" menu opens the threads library window | `Public Library` (to verify) | `Tapped`, `Taper Tapped` |
| 9 | tapped rows | dropdowns + checkbox | `Thread Type`, `Size`, `Design` (the Thread dialog says `Designation`), `Modeled`; `Class` and `Direction` (to verify) | `Modeled` off | `Tapped` |
| 10 | taper tapped rows | dropdowns | `Thread Type`, `Size`, `Design`; no class, cannot be modeled | | `Taper Tapped`, only with Hole Type `Simple` or `Countersink` |
| 11 | clearance rows | dropdowns | standard, fastener type, size, fit (`Close`, `Normal`, `Loose`); UI labels `Standard`, `Fastener Type`, `Size`, `Fit` (to verify) | | `Clearance` |
| 12 | `Drill Point` | button group | `Flat`, `Angle` | `Angle` (to verify) | always |
| 13 | hole graphic: `Depth` | value box (length > 0) | | (to verify) | `Extents` = `Distance` (greyed with `To`) |
| 14 | hole graphic: `Diameter` | value box (length > 0) | driven by the data when Tap Type is not `Simple` | (to verify) | always |
| 15 | hole graphic: `Tip Angle` | value box (angle) | | `118 deg` | `Drill Point` = `Angle` |
| 16 | hole graphic: `Counterbore Diameter`, `Counterbore Depth` | value boxes | | (to verify) | `Hole Type` = `Counterbore` |
| 17 | hole graphic: `Countersink Diameter`, `Countersink Angle` | value boxes | | angle `90 deg` (to verify) | `Hole Type` = `Countersink` |
| 18 | `Objects To Cut` | body list, `Auto-Select` / `# Bodies` | section 0.6 | | at creation or only while editing (to verify) |

- The dimension rows live inside a picture of the hole section in the dialog
  (the "dimension and settings preview").
- There is **no Operation row**: a hole always removes material; visible
  bodies participate at creation, hidden ones do not.
- All dimensions and reference offsets are model parameters and accept
  expressions.

### 9.3 Placement rules

- `At Point`: the hole axis is normal to the selected planar face or
  construction plane, which is also the start of the hole; the natural
  direction goes into the material, opposite to the face normal. Every
  position kind needs a planar face or construction plane, so there is no
  placement on curved faces; what the UI does on a cylindrical face is to
  verify.
- Stored position kinds and the gesture that makes each
  (to verify):

| Position kind | Stores | UI gesture |
|---------------------|--------|------------|
| point | plane + point (associative when the point is a vertex) | click on a face, or snap to a vertex |
| plane and offsets | one or two linear edges and their distances | `References` |
| at centre | a circular or elliptical edge's centre | snap to a circle centre |
| on edge | an edge and `start` / `mid` / `end` position | snap to an edge end or midpoint |
| sketch point(s) | sketch point(s); orientation from the sketch normal | pick sketch points |

- `From Sketch`: pick sketch points, `Ctrl` (Windows) / `Command` (macOS)
  to add more; points may come from several sketches but must be
  coplanar; one feature holds every hole. Window selection
  and "all points of a sketch" (to verify).
- After placement the canvas shows a centre point handle, edge (reference)
  handles and a depth handle; drag them or type values.

### 9.4 Extents and direction

- `Distance`: the `Depth` value, measured to the shoulder, with the drill
  tip added below it (to verify).
- `To`: up to a body, face, vertex, construction plane or construction
  point; an option makes the hole behave as if the target face extended past
  its boundary; no offset value.
- `All`: through everything in the chosen direction; no symmetric extent.
- `Flip Direction` reverses the hole.

### 9.5 Tap types

- `Simple`: every diameter typed by hand; switching back to Simple is how
  users regain manual control of the countersink diameter.
- `Clearance`: defined by standard, fastener type, size and fit from
  clearance tables; counterbore and countersink sizes are then driven by
  the fastener data. Changing the hole type resets the standard and size.
  The clearance diameters for each fit are to verify.
- `Tapped`: thread type, size and designation from the threads library,
  optional `Modeled`; the thread controls the hole diameter; tapped holes
  are always internal threads; right/left hand from the thread data. A
  tapped hole creates a thread feature that does **not** appear in the
  timeline (the hole represents it and suppresses/deletes it).
  Thread length can be full or a length with an offset; whether the dialog
  shows those rows is to verify.
- `Taper Tapped`: thread type, size, designation (for example
  `ISO Taper Internal`, `Rc 1/4`); no class; cannot be modeled; only on
  tapped holes, not in Thread.

### 9.6 Results, editing, errors

- One `Hole<n>` timeline feature per command, however many holes (the
  name to verify).
- Edit: browser right-click > `Edit Hole`, or Press Pull on the hole;
  timeline `Edit Feature` (to verify).
- Errors: a hole on sketch points without a body under them fails with the
  "no target body" error (section 0.9); a centre off the face fails
  (to verify); other message texts to choose.

## 10. Thread

Adds internal or external threads to cylindrical faces, cosmetic or
modeled.

### 10.1 Location and entry

- `Design > Solid > Create > Thread`; no default shortcut
  (to verify); reachable through the `S` toolbox search.
- Dialog `THREAD` (to verify); editing opens `Edit Thread`.
- Right-click `Repeat Thread` applies the last thread settings to another
  cylinder.

### 10.2 Dialog `THREAD`

| # | Row | Control | Values | Default | Shown when |
|---|-----|---------|--------|---------|------------|
| 1 | `Faces` | selection, multiple | cylindrical faces only (no cones); all internal or all external in one feature; faces may come from different bodies | preselection | always |
| 2 | `Modeled` | checkbox | on: thread geometry is cut/added; off: cosmetic | off | always |
| 3 | `Full Length` | checkbox | thread over the whole face | on | always |
| 4 | `Offset` | value box + manipulator | distance from the face end to the start of the thread | `0 mm` (to verify) | `Full Length` off |
| 5 | `Length` | value box + manipulator | thread length | (to verify) | `Full Length` off |
| 6 | `Threads Library` (+ "more") | dropdown | `Public Library` / hub library | `Public Library` (to verify) | always |
| 7 | `Thread Type` | dropdown | thread families from the library; the default follows the document units (metric vs inch family) | e.g. `ISO Metric profile` (metric) / `ANSI Unified Screw Threads` (inch) (to verify) | always |
| 8 | `Size` | dropdown | nominal sizes of the type; proposed from the face diameter (nearest standard size) | proposed | always |
| 9 | `Designation` | dropdown | designations of the size (pitch variants) | first (to verify) | always |
| 10 | `Class` | dropdown | classes valid for internal or external threads of that designation | first (to verify) | always |
| 11 | `Direction` | dropdown | `Right hand`, `Left hand` | `Right hand` | always |
| 12 | `Remember Size` | checkbox | keeps the current settings for the next use of Thread | off (to verify) | always |

Dropdown cascade: type, then size, then designation, then
class (class list depends on internal vs external); invalid combinations
give empty lists.

### 10.3 Behaviour

- Cosmetic threads are drawn as a texture/decal on the face and are not
  geometry (they do not reach STL); modeled threads
  change the geometry and can slow the model. Switch later with
  `Edit Thread`.
- Thread location: the thread starts at one end of the cylinder (high or
  low end along its axis); the offset is measured from that end; how the UI
  picks or flips the end is to verify.
- Whether a cylinder whose diameter does not match the chosen size is
  resized is to verify.
- Custom threads: the Threads Library window (`Tools > Utility > Manage
  Threads Library`, or the "more" menu in Hole and Thread) supports `Copy
  and Edit` into hub libraries. DeuteriumCAD loads thread tables from data files
  that survive updates.

### 10.4 Results, errors

- Timeline `Thread<n>` (to verify); threads made by tapped holes do not
  appear (section 9.5).
- Selecting a non-cylindrical face or mixing internal and external faces
  is rejected (to verify); message texts to choose.

## 11-16. Primitives: common behaviour

Box, Cylinder, Sphere, Torus, Coil and Pipe share the following
unless marked.

- Paths: `Design > Solid > Create > Box | Cylinder | Sphere | Torus | Coil |
  Pipe`. Surface-tab Box, Torus, Coil and Pipe exist only in Direct Modeling
  mode and offer only `New Body` / `New Component`; Form (subdivision)
  primitives use different dialogs (for example Rectangle Type, face counts,
  symmetry) and must not be copied into the solid tools.
- **Placement sequence** (all but Pipe): start the tool, pick a plane or
  planar face, then click on that plane. The dialog appears only once the
  base is defined:

| Tool | Click sequence on the plane | Dialog appears after |
|------|-----------------------------|----------------------|
| Box | first corner, opposite corner (or typed `Length` and `Width`) | the second corner |
| Cylinder | centre, point on the circumference (or typed `Diameter`) | the circumference |
| Sphere | centre only | the centre click |
| Torus | centre, point on the circumference (or typed `Diameter`) | the circumference |
| Coil | centre, point on the circumference (or typed `Diameter`) | the circumference |
| Pipe | no plane; the dialog opens at once and asks for a `Path` | immediately |

- While drawing the base, an on-canvas value box shows the live value;
  typing a number locks it (lock icon) and `Tab` moves to the next value,
  like the sketch rectangle/circle input; snapping to the origin works.
  Hover previews the origin planes before the pick. The camera does not
  re-orient; other snapping (to verify).
- Every value can be set by dragging its manipulator or by typing.
  Manipulator styling: active arrow solid blue, others grey; the base
  rectangle/circle outlined in bright blue; centre points as small hollow
  circles; the active dimension shown as a dimension line with a value such
  as `50.00`.
- `Operation`: `Join`, `Cut`, `Intersect`, `New Body`, `New Component`
  (Hybrid only) on all six; `Cut` and `Intersect` add `Objects To Cut`
  (`Auto-Select` / `# Bodies`, editing only). Default by the section 0.6
  rules (to verify).
- No sketch is created for Box, Cylinder, Sphere, Torus and Coil
  (to verify); Pipe uses an existing path sketch, which stays visible.
- The placement plane is a selection row of the dialog (`Placement` for Box
  and Cylinder, `Profile` for Torus and Coil); the label and whether it can
  be re-picked when editing are to verify.
- Timeline names `Box<n>`, `Cylinder<n>`, `Sphere<n>`, `Torus<n>`,
  `Coil<n>`, `Pipe<n>`; bodies `Body<n>` (to verify).
- Primitive default values are a free choice for DeuteriumCAD (keep the current
  `20` style sizes but make them drag-first).

## 11. Box

| # | Row | Control | Values | Default | Shown when |
|---|-----|---------|--------|---------|------------|
| 0 | placement plane | selection | plane or planar face | the picked plane | always |
| 1 | `Length` | distance box + arrows | length | from the clicks | always |
| 2 | `Width` | distance box + arrows | length | from the clicks | always |
| 3 | `Height` | distance box + arrow | length; negative goes to the other side of the plane (to verify) | (to verify) | always |
| 4 | `Operation` | dropdown | section 0.6 | by context | always |
| 5 | `Objects To Cut` | `Auto-Select` / `# Bodies` | | | `Cut` / `Intersect`, editing |

- The base is corner to corner only (no centre rectangle).
- Manipulators: one `Height` arrow at the centre of the top
  face along the plane normal and four outward arrows on the side faces
  (Length and Width can be dragged from either end); whether dragging the
  first-corner side moves the anchor is to verify.
- No Direction / Symmetric option.

## 12. Cylinder

| # | Row | Control | Values | Default |
|---|-----|---------|--------|---------|
| 0 | placement plane | selection | plane or planar face | picked plane |
| 1 | `Diameter` | distance box + radial arrow | **diameter**, not radius | from the clicks |
| 2 | `Height` | distance box + arrow | length, up or down | (to verify) |
| 3 | `Operation` (+ `Objects To Cut`) | dropdown | section 0.6 | by context |

Manipulators: `Height` arrow at the centre of the top face,
one radial arrow on the base circle for `Diameter`.

## 13. Sphere

| # | Row | Control | Values | Default |
|---|-----|---------|--------|---------|
| 0 | placement plane | selection | plane or planar face | picked plane |
| 1 | `Diameter` | distance box + arrow at a pole | length | (to verify) |
| 2 | `Operation` (+ `Objects To Cut`) | dropdown | section 0.6 | by context |

- One click places the centre **on** the plane, so the sphere straddles the
  plane.

## 14. Torus

| # | Row | Control | Values | Default |
|---|-----|---------|--------|---------|
| 0 | profile (plane + circle) | selection | | the picked base |
| 1 | `Inner Diameter` | distance box + radial arrow | diameter of the reference circle drawn on the plane | from the clicks |
| 2 | `Torus Diameter` | distance box + arrow | diameter of the tube cross-section | (to verify) |
| 3 | `Position` | dropdown | `Inside`, `On Center`, `Outside` | `On Center` (to verify) |
| 4 | `Operation` (+ `Objects To Cut`) | dropdown | section 0.6 | by context |

Geometry (derived from the definitions) with `Di` = Inner Diameter and
`d` = Torus Diameter: tube-centre radius `R` = `Di/2 - d/2` (`Inside`, needs
`d < Di`), `Di/2` (`On Center`), `Di/2 + d/2` (`Outside`). The dialog is
titled `Torus`.

## 15. Coil

### 15.1 Dialog `Coil`

Row order: Type, Rotation, Diameter (label variant: Radius), Revolutions,
Height, Pitch, Angle, Section, Section Position, Section Size, Operation.

| Row | Control | Values (exact labels) | Default | Meaning |
|-----|---------|-----------------------|---------|---------|
| `Type` | dropdown | `Revolution and Height`, `Revolution and Pitch`, `Height and Pitch`, `Spiral` | first entry (to verify) | how the coil is defined |
| `Rotation` | icon toggle | clockwise / counterclockwise | clockwise | winding direction |
| `Diameter` | distance box + radial arrow | length; measured to the centre of the section (how this combines with `Section Position`: to verify) | from the clicks | coil diameter |
| `Revolutions` | number box + handle | number of turns | (to verify) | |
| `Height` | distance box + arrow | from the start section's centre to the end section's centre | (to verify) | |
| `Pitch` | distance box | rise per revolution; radial pitch for `Spiral` | (to verify) | |
| `Angle` | angle box + handle | taper angle; absent for `Spiral` | `0 deg` (to verify) | |
| `Section` | dropdown | `Circular`, `Square`, `Triangular (External)`, `Triangular (Internal)` | `Circular` | section shape |
| `Section Position` | dropdown | `Inside`, `On Center`, `Outside` | `Inside` | section inside, centred on or outside the coil diameter |
| `Section Size` | distance box + arrow | diameter of the circle circumscribing the section | (to verify) | |
| `Operation` (+ `Objects To Cut`) | dropdown | section 0.6 | by context | |

Rows used by each `Type` (unused rows hidden: to verify):

| Type | Revolutions | Height | Pitch | Angle |
|------|-------------|--------|-------|-------|
| `Revolution and Height` | yes | yes | no | yes |
| `Revolution and Pitch` | yes | no | yes | yes |
| `Height and Pitch` | no | yes | yes | yes |
| `Spiral` | yes | no | yes | no |

Derived relations: `Height = Revolutions x Pitch` (centre to centre) for the
helical types; square side = `Section Size / sqrt(2)`; equilateral triangle
side = `Section Size x sqrt(3) / 2`.

### 15.2 Manipulators and errors

- Manipulators: a `Height`/`Pitch` arrow on the axis above the
  coil, a radial `Diameter` arrow and a revolutions handle on the base
  circle, a section-size arrow at the start section, an `Angle` arc handle.
- An excessive `Angle` or a `Section Size` larger than the pitch makes the
  turns overlap and the coil fails (DeuteriumCAD wording: "coil turns intersect:
  increase the pitch or reduce the section size").
- `Rotation` is the clockwise / counterclockwise toggle, not a 90 degree
  rotation of the coil about Y.

## 16. Pipe

### 16.1 Dialog `Pipe`

The dialog opens at once; there is no plane step. Row order: Path, Chain
Selection, Distance, Operation, Section, Section Size, Hollow, Section
Thickness.

| Row | Control | Values | Default | Shown when |
|-----|---------|--------|---------|------------|
| `Path` | selection | sketch curves and/or body edges, open or closed, connected; the pipe starts at the start of the first curve | | always |
| `Chain Selection` (alias: `Tangent Chain`) | checkbox | on: picking one curve picks the connected chain | on (to verify) | always |
| `Distance` | value 0..1 + handle along the path | fraction of the path length ("decimal percentage"); a closed path has two distances (forward, reverse) whose sum is at most 1 | `1` | always |
| `Operation` (+ `Objects To Cut`) | dropdown | section 0.6; may come up as `Cut` on edges of a solid | by context | always |
| `Section` | dropdown | `Circular`, `Square`, `Triangular` | `Circular` (to verify) | always |
| `Section Size` | distance box + arrow | outer size of the section | (to verify) | always |
| `Hollow` | checkbox | makes a tube | off (to verify) | always (solid only) |
| `Section Thickness` | distance box | wall thickness | `1 mm` when Hollow is switched on | `Hollow` on |

### 16.2 Behaviour

- Lines meeting at a sharp corner give a sharply bent pipe; filleting the
  sketch corner gives a smooth bend.
- Canvas: the path labelled `Path`, a `Distance` arrow at the far end along
  the path tangent, a `Section Size` arrow on the near end cap.
- A bend radius smaller than the section fails (to verify); message texts
  to choose.

## 17-19. Patterns: common behaviour

There is **one combined pattern dialog**: each of the three commands
(`Design > Solid > Create > Pattern > Rectangular Pattern | Circular
Pattern | Pattern On Path`) opens the same dialog with its `Type` preset,
and `Type` can be switched while the dialog is open. The classic labels of
the older three-dialog layout are listed below and served as aliases for
users who know them.

| Concept | Current label | Classic label (alias) (to verify) |
|---------|---------------|-----------------------------------|
| pattern kind | `Type`: `Rectangular Pattern`, `Circular Pattern`, `Pattern On Path` | separate commands |
| what is patterned | `Object Type` | `Pattern Type` |
| rectangular directions | `Axes`, groups `Axis 1` / `Axis 2` | `Directions` |
| extent vs spacing | `Distribution`: `Extent` / `Spacing` | `Distance Type` |
| one side vs both sides | `Direction`: `One Direction` / `Symmetric` | `Direction Type` |
| circular extent | `Distribution`: `Full` / `Partial` / `Symmetric` | `Type`: `Full` / `Angle` / `Symmetric` |
| circular angle | angle value (unnamed) | `Total Angle` |
| feature compute | `Compute Type` (Mirror still says `Compute Option`) | `Compute Option` |
| suppress instances | `Suppression` | `Suppression` |
| path orientation | `Orientation`: `Identical` / `Path Direction` | same |
| path start | `Start Point` (percentage) | `Start Point` (0-1) |

(The sketch-mode pattern tools are different commands and still use the old
wording, see `sketch.md`.)

Shared semantics:

- `Object Type`: `Faces` (faces of solid or surface bodies), `Bodies`,
  `Features` (timeline features), `Components`, `Construction Geometry`
  (planes, axes, points; one entity at a time). All selected objects must
  be of the same type. Default (to verify).
- `Objects` are picked in the canvas, browser or timeline.
- **Quantity counts the original**: the first instance is the source (its
  transform is the identity); `Quantity` = 1 on `Axis 2` gives a
  one-direction rectangular pattern; suppressed instances still count.
- `Distribution` `Extent`: instances spread evenly over the entered distance
  (first to last), pitch = `D / (N - 1)`; `Spacing`: the distance between
  neighbours, span = `D x (N - 1)`. Default `Extent`.
- `Direction` `One Direction` puts instances on one side of the source,
  `Symmetric` on both sides; with `Symmetric`, quantity and distance are
  per side, total `2N - 1` (to verify).
- A negative distance reverses the direction; a negative angle reverses a
  circular pattern; 360 degrees means full. The rectangular pattern has no
  Flip button (drag through zero or type a negative value) (to verify).
- `Compute Type` (only when `Object Type` = `Features`):

| Value | Meaning |
|-------|---------|
| `Optimized` | copies the feature's faces; fastest; can fail on split features, cannot create overlapping instances or instances touching faces other than the original feature's |
| `Identical` | replicates the original feature's result (tool body) and combines it, so all instances are identical |
| `Adjust` | recomputes each instance's extents and terminations separately (instances can differ, keeps design intent such as To-face terminations); slowest (about 10x) |

  Default: `Identical` for feature patterns. The setting is ignored in
  direct modelling.
- `Suppression` checkbox: shows a checkbox on every instance in the canvas;
  unticking one removes that instance; suppressed instance ids are stored
  with the feature. The original has no checkbox (to verify).
- Quantity, Distance and the angle are model parameters and accept
  expressions.
- The pattern dialog has **no Operation row**: patterned bodies become new
  bodies (to verify); feature patterns act on the body the features act on;
  component patterns create new occurrences (to verify).
- Feature names `RectangularPattern<n>`, `CircularPattern<n>`,
  `PathPattern<n>` (or `PatternOnPath<n>`), `Mirror<n>` (to verify).

## 17. Rectangular Pattern

Dialog `Rectangular Pattern`, rows in this order:

| # | Row | Control | Values | Default | Shown when |
|---|-----|---------|--------|---------|------------|
| 1 | `Type` | dropdown with icons | `Rectangular Pattern`, `Circular Pattern`, `Pattern On Path` | `Rectangular Pattern` | always |
| 2 | `Object Type` | dropdown with icons | `Faces`, `Bodies`, `Features`, `Components`, `Construction Geometry` | `Features` (to verify) | always |
| 3 | `Objects` | selection | per Object Type | preselection | always |
| 4 | `Axes` | selection, one or two | linear edges, axes, sketch lines; an existing rectangular pattern supplies both directions | | always |
| 5 | `Distribution` | dropdown | `Extent`, `Spacing` | `Extent` | always |
| 6 | `Axis 1`: `Quantity`, `Distance`, `Direction` | integer box, distance box, dropdown (`One Direction` / `Symmetric`) | | (to verify) | always |
| 7 | `Axis 2`: `Quantity`, `Distance`, `Direction` | same | `Quantity` = 1 means one direction | (to verify) | always |
| 8 | `Compute Type` | dropdown | `Optimized`, `Identical`, `Adjust` | `Identical` | `Object Type` = `Features` |
| 9 | `Suppression` | checkbox | | off (to verify) | always |

- The second direction need not be perpendicular: picking a second edge sets
  its angle; with no second axis the second direction is at 90 degrees to
  the first (in which plane: to verify).
- Canvas: each axis has a draggable quantity handle and distance handles,
  or values are typed; the preview shows all instances.

## 18. Circular Pattern

Dialog `Circular Pattern`:

| # | Row | Control | Values | Default | Shown when |
|---|-----|---------|--------|---------|------------|
| 1 | `Type` | dropdown | as above | `Circular Pattern` | always |
| 2 | `Object Type` | dropdown | as above | (to verify) | always |
| 3 | `Objects` | selection | | preselection | always |
| 4 | `Axis` | selection | linear object (sketch line, linear edge, construction axis) or a circular object/face that defines an axis (circle edge, cylindrical, conical, toroidal face) | | always |
| 5 | `Distribution` | dropdown | `Full` (spread over 360 degrees), `Partial` (one way from the source up to the angle), `Symmetric` (both ways up to the angle) | `Full` (to verify) | always |
| 5a | angle | angle box + angle handle | the pattern angle (classic `Total Angle`) | `360 deg` / `180 deg` (to verify) | `Partial`, `Symmetric` |
| 6 | `Quantity` | integer box + quantity handle | count including the original | (to verify) | always |
| 7 | `Compute Type` | dropdown | as above | `Identical` | `Features` |
| 8 | `Suppression` | checkbox | | off | always |

Spacing (to verify): `Full` = 360/N; `Partial` = A/(N-1)
(first to last instance spans the angle); `Symmetric`: the angle is the total
included angle centred on the source, step = A/(N-1). (This matches DeuteriumCAD's
current partial-angle behaviour.)

## 19. Pattern on Path

Dialog `Pattern on Path` (the Type entry is written `Pattern On Path`),
rows in this order:

| # | Row | Control | Values | Default |
|---|-----|---------|--------|---------|
| 1 | `Type` | dropdown | as above | `Pattern On Path` |
| 2 | `Object Type` | dropdown | as above | (to verify) |
| 3 | `Objects` | selection | | preselection |
| 4 | `Path` | selection | sketch curves or edges forming one connected path; picking one curve chains every end-connected curve (tangency not required) | |
| 5 | `Quantity` | integer box + handle | count including the original | (to verify) |
| 6 | `Distance` | distance box + handles | per `Distribution` | (to verify) |
| 7 | `Start Point` | percentage box + handle draggable along the path | offset of the first instance from the path start (stored as 0..1) | `0` (to verify) |
| 8 | `Distribution` | dropdown | `Extent`, `Spacing` | `Extent` (to verify) |
| 9 | `Direction` | dropdown | `One Direction`, `Symmetric` (along the path) | `One Direction` (to verify) |
| 10 | `Orientation` | dropdown | `Identical` (every instance keeps the source orientation), `Path Direction` (each instance follows the path tangent) | `Identical` (to verify) |
| 11 | `Compute Type` | dropdown | as above | `Identical` |
| 12 | `Suppression` | checkbox | | off |

- The pattern can flip its direction relative to the start point; the
  dialog shows no Flip control (the classic dialog had one: to verify).
  Accuracy suffers on strongly curving paths.

## 20. Mirror

`Design > Solid > Create > Mirror` (also on the Surface tab); dialog
`Mirror`, no Type row.

| # | Row | Control | Values | Default | Shown when |
|---|-----|---------|--------|---------|------------|
| 1 | `Object Type` | dropdown | `Faces`, `Bodies`, `Features`, `Components`, `Construction Geometry` | (to verify) | parametric designs |
| 2 | `Objects` | selection | canvas or browser | preselection | always |
| 3 | `Mirror Plane` | selection | a construction/origin plane or a planar face | | always |
| 4 | `Operation` | dropdown | `New Body` (a new mirrored body), `Join` (unites the mirror with the original where they touch; surfaces are stitched) | `New Body` | `Object Type` = `Bodies`, parametric |
| 5 | `Tolerance` | distance box | stitch tolerance for joining surface bodies | (to verify) | `Join` with surface bodies |
| 6 | `Compute Option` | dropdown | `Optimized`, `Identical`, `Adjust` (limitations as above; Optimized and Identical are faster than Adjust) | (to verify) | `Object Type` = `Features` |

- With `Join`, bodies that cannot be united or stitched stay separate; the
  setting is ignored for non-body objects.
- Mirrored construction geometry appears under `Construction` in the
  browser.
- Names of mirrored bodies (`Body<n>`) and components (to verify).

## 21. Thicken

Offsets faces, surfaces or quilts and adds side walls to make a solid; every
offset is the same distance from its original. `Design > Solid >
Create > Thicken`, dialog `Thicken`; also on the Surface tab (the Form
environment has its own Thicken).

| # | Row | Control | Values | Default | Notes |
|---|-----|---------|--------|---------|-------|
| 1 | faces (label `Faces`, to verify) | selection | faces and/or surface bodies, possibly from different bodies or components, need not touch | preselection | |
| 2 | `Chain Selection` | checkbox | includes tangentially connected faces | on | |
| 3 | `Thickness` | distance box + handle | signed: positive thickens to the exterior, negative to the interior | (to verify) | model parameter |
| 4 | `Direction` | toggle | `One Side`, `Symmetric` | `One Side` (to verify) | |
| 5 | `Thicken Type` | toggle | `Sharp Thicken`, `Rounded Thicken` (sharp or rounded corners) | `Sharp` | |
| 6 | `Operation` | dropdown | section 0.6; `Cut` / `Intersect` add `Objects To Cut` | `New Body` (to verify) | |

- The maximum thickness is where a face would vanish (Thicken cannot remove
  faces); the source surface stays in the browser.
- Errors: a failed thicken reports a message like `The operation could not
  create a valid result` (wording to verify). Timeline `Thicken<n>`
  (to verify).

## 22. Boundary Fill

Creates, joins or removes volumes enclosed by selected tools (solids,
surfaces, construction planes). `Design > Solid > Create > Boundary
Fill` (also Surface tab, near the bottom of the dropdown),
dialog `Boundary Fill`.

Workflow: select the tools, select the cell(s) forming the wanted
volume(s), choose the operation, OK.

| Row | Control | Values | Default |
|-----|---------|--------|---------|
| tools (`Select Tools` / `Tools`, label to verify) | selection | construction planes and open or closed bodies | |
| cells (`Select Cells`, label to verify) | list with one checkbox per cell + picking cells in the canvas (hover highlights a cell; selected cells shown green) | the cells found from the tools; selected cells are kept and used by the operation | none selected (to verify) |
| `Remove Tools` (label to verify) | checkbox | deletes the tool bodies as part of the feature | off (to verify) |
| `Operation` | dropdown | section 0.6 | `New Body` (to verify) |

- Several cells can be selected at once; picking cells in the canvas is
  fiddly, so the checkbox list is the reliable way.
- Computing the cells is a partial compute that happens as soon as tools are
  chosen; changing tools clears the cell selection.
- Timeline `Boundary Fill<n>` (to verify); message texts to choose.

## 23. Create Form (summary)

- Opens the Form (subdivision) contextual environment; Form > Create offers
  Box, Plane, Cylinder, Sphere, Torus, Quadball, Pipe, Face, Extrude,
  Revolve, Sweep, Loft form bodies (list to verify).
- The timeline gets one `Form<n>` container; form-body edits are recorded
  inside it, not as separate timeline items; `Finish Form` returns to the
  Solid tab and the body becomes a smooth solid/surface; editing the
  container re-enters the environment (to verify). The form feature can
  be entered and finished again from the command layer.
- Out of scope for the first DeuteriumCAD milestones (checklist section 8).

## 24. Create Base Feature (summary)

- `Design > Solid > Create > Create Base Feature` adds **one** base-feature
  element to the timeline; work done inside it is direct editing, not
  recorded in the timeline (some of it shows in the browser); operations
  inside only affect members of that base feature and their parameters
  cannot be edited later.
- `Finish Base Feature` returns to the parametric design (the button sits
  at the right end of the contextual tab: to verify).
- Suppressing or deleting the base feature affects everything inside;
  browser actions inside: Move/Copy, Create Selection Set, Dissolve, Delete,
  Find in Window.
- Only meaningful in parametric (history) designs.
  On exit a parametric copy ("result body") of each source body is made.
  Breaking a Derive link turns derived objects into base features.
- Timeline name `Base Feature<n>` (to verify).

## 25. Derive (summary)

- **Derive** (`Design > Solid > Create > Derive`) pushes and links objects
  from the active design into a new or existing design; **Insert Derive**
  (`Design > Solid > Insert > Insert Derive`) pulls from another design into
  the active component.
- Derivable: components, bodies, sketches, construction geometry,
  sheet-metal flat patterns, favourite and feature parameters; `Model
  Objects` from any internal component or `One Component As Design`.
- Dialog: `Destination` (`Create New Design` / `Add To Existing
  Design`), derive type (new design only: `Model Objects` / `One Component As
  Design`), selections, `Place Objects At Origin`, `Favorites`, `From
  Components`, OK; the destination opens in a new document tab.
- Result: a Derive feature in the timeline; derived items in the
  browser and canvas, parameters in the Parameters dialog; right-click >
  `Edit Derive Feature`; `Break Link` makes them base features; out-of-date
  derives show an icon and can be updated; a missing source shows
  "unresolved".
- DeuteriumCAD: out of scope until multi-document references exist; a
  `derive.*` command family would map to it.

## 26. New Component, design types and the active component

### 26.1 Design types

| Type | What it allows |
|------|----------------|
| `Part Design` | one component (the root) with modelling tools; cannot contain components; no New Component command or operation; Copy/Paste New and Convert Bodies to Components disabled |
| `Assembly Design` | inserting and assembling external components; modelling tools off by default (Utilities > `Modeling Tools` turns the modelling tabs on and allows internal components) |
| `Hybrid Design` | internal and external components, all tabs; shown as an assembly in data views when it has child components |

- File > New offers Part (Type `Standard` / `Sheet Metal`), Assembly, Hybrid
  and `Create New`; `Ctrl+N` creates the default type (Preferences > General
  > `Default document type`). Conversion: Browser > Document Settings
  > Design Type > pencil > `Convert Design Type`.
- The design type (Part, Assembly, Hybrid) is separate from the
  parametric/direct modelling mode.
- DeuteriumCAD: one document type for now = **Hybrid** semantics (so `New
  Component` is a valid operation once components exist).

### 26.2 New Component command

- Paths: Assembly designs `Assembly > Create > New Component`;
  Hybrid designs `Solid` (or Surface, Sheet Metal) `> Assemble > New
  Component`; not in Part designs. (An earlier layout listed it first in
  `Solid > Create` (to verify); section 0.1 refers to this move.)
- Dialog `New Component`:

| Row | Control | Values | Default | Shown when |
|-----|---------|--------|---------|------------|
| `External` | checkbox | checked: a new design inserted as an external component; unchecked: internal component | (to verify) | Hybrid only (Assembly designs are always external) |
| `Design Type` | dropdown | `Part` (`Standard` / `Sheet Metal`), `Assembly`, `Hybrid`, `Linked PCB` | | `External` |
| `Design Name` | text | unique | | `External` |
| `Component Type` | dropdown | `Standard`, `Sheet Metal` | `Standard` (to verify) | internal |
| `Component Name` | text | unique | `Component<n>` (to verify) | internal |
| `From Bodies` | checkbox | turns each selected body into its own component (no parent choice then) | off | internal |
| `Parent` | selection | a component in the browser | the **active component** | always (not with From Bodies) |
| `Location` | folder picker | project folder | the current design's folder | `External` |
| `Sheet Metal Rule` | dropdown | | | Sheet Metal |
| `Activate` | checkbox | internal: activates the new component; external: starts Edit In Place | on (to verify) | always |

- Browser alternative: right-click bodies (or the Bodies folder) > `Create
  Components from Bodies`; each body becomes a component under its original
  component and takes the body's name; sketches and features stay in the
  original component.

### 26.3 The `New Component` operation of Create tools

- In a Hybrid design, choosing `New Component` in Extrude, Revolve, Box,
  Cylinder, Thicken, Boundary Fill and the other tools creates a new
  component in the browser on OK and puts the created bodies in its `Bodies`
  folder.
- The sketch and the feature stay in the **parent** (active) component; this
  matters for Save Copy As, so the recommended workflow is to create and
  activate a component before modelling in it.
- Naming `Component<n>` with occurrence `Component<n>:1` (to verify).

### 26.4 Active component

- Activated with the radio button on the component's browser node. New
  sketches, bodies and construction geometry go into the active component;
  joints and motion studies always go to the root.
- The timeline shows only the active component's features (activating the
  root shows everything); other components turn translucent.
- Every design has a default (root) component.

## 27. DeuteriumCAD mapping

### 27.1 What DeuteriumCAD has today (read from the code, October 2026)

The baseline the mapping tables compare against; paths relative to the
repository root.

| Area | Current DeuteriumCAD behaviour | Where |
|------|---------------------------|-------|
| Create commands | `model.extrude`, `model.revolve`, `model.box`, `model.cylinder`, `model.mirror`, `model.pattern_linear`, `model.pattern_circular`; `sketch.create` (Sketch category) | `crates/cad-api/src/commands.rs` |
| Toolbar | Model mode CREATE group: Sketch, Extrude, Revolve, Box, Cylinder. MODIFY group: Combine, Move, **Mirror, Pattern, Circular** (target: CREATE). Sketch mode toolbar has an Extrude button. | `crates/cad-app/src/ui.rs` (`toolbar`) |
| Shortcuts | `E` starts Extrude **only outside sketch mode**; `Q` also starts Extrude (no Press Pull); no `H`; Space opens the operator search; Esc cancels the open dialog; Enter does not press OK in feature dialogs. | `crates/cad-app/src/app.rs`, `dialogs.rs::shortcut_for` |
| Dialog model | The feature is **added to the timeline first** with defaults; the generic `Dialog::FeatureEdit` then edits it through `feature.edit` on every field change. Cancel/Esc unwinds the undo stack to the depth before the dialog. OK just closes: creation and every edit remain **separate undo steps**. OK is always enabled; errors show after the fact. | `crates/cad-app/src/dialogs.rs` |
| Extrude | `distance` (expr, required), `sketch` (active/selected; UI falls back to the last sketch), `profiles` (interior points; empty = **all** profiles), `direction` `normal`/`reverse`/`symmetric`, `operation` `new`/`join`/`cut`/`intersect` (default `new`), `targets` (default: every body whose bounding box overlaps a tool, hidden or not). UI starts with distance `10`. Symmetric = **whole length** split in two. Each profile is a separate tool body, so New Body gives one body per profile even when profiles touch. Join with no target creates a body (message "nothing to join: created a new body"); Cut/Intersect with no target fail "nothing to cut" / "nothing to intersect"; zero distance fails "extrude distance is zero"; elliptical profile segments are unsupported. | `commands.rs`, `crates/cad-doc/src/regen.rs`, `crates/cad-model/src/extrude.rs` |
| Revolve | `axis_origin`, `axis_dir` (2D **sketch coordinates**; the UI pre-fills the sketch Y axis), `angle` (degrees, default 360, **sign ignored**), `sketch`, `profiles`, `operation`, `targets`. No axis entity, no Two Sides / Symmetric / To Object, no Project Axis. Error "profile crosses the revolve axis". | `commands.rs`, `regen.rs::eval_revolve`, `cad-model/src/revolve.rs` |
| Box | `corner` (world vec3), `size` ([x, y, z] expressions); world-axis aligned, no plane, no click placement, **no operation** (always a new body). | `commands.rs`, `regen.rs::eval_primitive` |
| Cylinder | `base`, `radius`, `height`, `axis` (default Z). **Radius, not diameter**; no plane/click placement; no operation. | same |
| Mirror | `bodies` (or selection), `plane` (default YZ; origin plane, plane feature or planar face), `join`. Bodies only. UI: needs selected bodies, then a plane pick. | `commands.rs`, `regen.rs::eval_transform` |
| Rectangular pattern | `model.pattern_linear`: `bodies`, `direction` (vec3), `spacing`, `count`, `join`. One direction, spacing semantics only, bodies only. | `commands.rs`, `cad-model/src/ops.rs` |
| Circular pattern | `model.pattern_circular`: `bodies`, `count`, `axis_origin`, `axis` (default Z), `total_angle` (default 360), `join`. Full circle: step 360/N; partial: step A/(N-1). Bodies only. | same |
| Naming | Feature names from a per-kind counter on the **kind label**: `Extrude1`, `Revolve1`, `Sketch1`, but Box and Cylinder are `Primitive<n>` and Move/Mirror/patterns are `Transform<n>`; the counter counts existing features of the kind, so deleting one can produce duplicate names. Body names are the creating feature's name (`Extrude1`, `Extrude1 (2)`), not `Body1`, `Body2`. | `crates/cad-doc/src/document.rs` (`auto_name`, `body_name`) |
| Sketch display | Every non-suppressed sketch whose light bulb is on is drawn in model mode (`sketch.visibility`, browser bulbs, `V`); the first extrude or revolve built on a sketch hides it (preference "Auto hide sketch on feature creation", Edit → Preferences, on by default; `hid_sketch` in the result; undo or a cancelled dialog shows it again). | `crates/cad-app/src/sketch_mode.rs::draw_inactive`, `crates/cad-api/src/commands/visibility.rs` |
| Timeline / failure | Failed features stay with warning/error colours and pass bodies through; messages panel; double-click opens the edit dialog; rollback marker; rename/suppress/delete/move commands. Editing does not roll the timeline back (downstream features stay visible while editing). | `ui.rs::timeline`, `regen.rs` |
| Expressions | Numbers, `mm cm m in ft deg rad`, `+ - * / ^`, `sin cos tan asin ... sqrt abs floor ceil round min max pow pi`, parameter names. No `;` argument separator, no `if/and/or/not`, `sign`, `exp`, `ln`, `log`, `random`, hyperbolic functions, constants `E`/`Gravity`/`SpeedOfLight`, units `hm micron yd mi nauticalMile mil grad`; no inline `name=value`; no model parameters per feature value. | `docs/expressions.md`, `crates/cad-doc/src/expr.rs` |
| Manipulators | The numeric inputs of the feature dialogs have canvas handles (arrows, knobs, angle arcs, the Move triad), drawn over the model at a fixed size on the screen and dragged; the value goes into the dialog's field; no floating value box to type in (MAN-xx, 28.14 and `solid-modify-construct.md` 8). | `crates/cad-app/src/manipulator.rs`, `crates/cad-api/src/commands/handles.rs` (`feature.handles`) |
| Components | None (no New Component, no active component, no design types). | checklist section 10 |

### 27.2 Shared behaviour

| Target behaviour (section) | DeuteriumCAD today | Status |
|----------------------------|---------------|--------|
| Mirror and Pattern live under CREATE (0.1) | SOLID > CREATE holds Mirror and the patterns (`ui_design.rs`) | OK |
| `E` Extrude in every mode, `H` Hole (0.1) | `E` outside sketch mode only; no `H` | PARTIAL / GAP |
| `Q` Press Pull (0.1) | `Q` = Extrude | PARTIAL (Press Pull belongs to `solid-modify-construct.md`) |
| `S` toolbox/search (0.1) | Space operator search | PARTIAL (keep Space, consider binding `S` too) |
| One undo step per committed command (0.2) | the feature dialog collapses its edits to the pre-dialog depth on OK (`Document::collapse_undo`); the design audit checks every ribbon entry undoes in one step | OK |
| `Enter` = OK (0.2) | not handled | GAP |
| `Esc` = Cancel, no trace (0.2) | Esc cancels and unwinds undo | OK |
| OK disabled while invalid, invalid value red (0.2) | OK always enabled, error after apply | GAP |
| Selection box rows ("Select", "N selected", x) (0.2) | Profiles row only (All / n selected toggle) | PARTIAL |
| Pre-emption: starting another command commits a valid dialog (0.2) | other commands run while the dialog stays open | GAP |
| Value boxes: expressions, `name=value`, autocomplete, full function set (0.3) | expressions with a smaller function/unit set | PARTIAL |
| Model parameters per feature value (0.3) | none | GAP |
| Arrow / angle manipulators with floating value boxes (0.4) | arrows, knobs and angle arcs at a fixed size on the screen (`cad_app::manipulator`, anchors from `feature.handles`), white, blue when under the pointer or dragged; the hot handle shows its value beside it (not editable there) and the dialog's field takes it in document units; a distance dragged back through zero goes negative and its arrow turns round; Shift snaps to the grid step and to 5° | PARTIAL (no floating value box to type in) |
| Live preview, cut previewed red (0.5) | the real feature is computed and drawn normally | PARTIAL (no cut colouring, no translucent preview) |
| Operation list incl. `New Component` (0.6) | `new`/`join`/`cut`/`intersect` | PARTIAL; `New Component` GAP |
| Automatic Join/Cut/New Body choice (0.6) | default `new`, no switching | GAP |
| Objects To Cut: visible bodies only, check list, `Auto-Select` / `# Bodies` on edit (0.6) | `targets` empty = automatic (bbox, includes hidden bodies), explicit list = fixed | PARTIAL: exclude hidden bodies, use real intersection, expose the check list |
| Cut with nothing to cut: `No target body found to cut or intersect` (0.9) | the same text | OK |
| Join with nothing: new body (0.6) | new body plus a message | OK |
| Feature names `<Tool><n>` (0.7) | `Box1`, `Cylinder1`, `Move1`, `Mirror1`, `RectangularPattern1`, …; a per-kind counter kept with the document never gives a name twice | OK |
| Bodies `Body<n>` (0.7) | `Body1`, `Body2`, … in the order they appear, kept with the document (a renamed body keeps its name) | OK |
| Consumed sketch auto-hidden (0.7) | all sketches always drawn | GAP |
| Timeline menu: Edit Feature, Rename, Suppress, Find in Browser, Create Group, Create Selection Set (0.7) | edit, rename, suppress, delete, move | PARTIAL |
| Editing rolls the timeline back to the feature (0.8) | no rollback while editing | GAP |
| `Edit Profile Sketch` (0.8) | `sketch.activate` on the sketch | PARTIAL |
| Health states and Compute All (0.8) | statuses OK; `document.regenerate` incremental | PARTIAL |
| Design types Part / Assembly / Hybrid, active component (0.6, 26) | single document type, no components | GAP |

### 27.3 Create Sketch (1)

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| Preselected planar face/plane creates the sketch immediately | `begin_plane_pick` uses the selected face | OK |
| Origin planes shown while picking | plane pick mode with hover; origin planes toggle in View | PARTIAL |
| Look at the sketch plane | `enter_sketch_view` | OK |
| Face edges projected into a sketch on a face | not done | GAP (`sketch.md`) |
| `Sketch<n>` in browser and timeline | yes | OK |
| Starting Extrude from an active sketch finishes the sketch | toolbar Extrude in sketch mode works; `E` does not | PARTIAL |

### 27.4 Extrude (2)

| Target row / behaviour | DeuteriumCAD command / argument | Status |
|------------------------|----------------------------|--------|
| `Type` `Extrude` | `model.extrude` | OK |
| `Type` `Thin Extrude`, `Wall Location`, `Wall Thickness`, `Tangent Chain`, open profiles | — | GAP (`type`, `wall_location`, `wall_thickness[2]`, `tangent_chain`) |
| `Profiles`: sketch regions | `profiles` (interior points) | OK |
| `Profiles`: planar faces | `faces` (`body/face` names; outline and holes along the outward normal; Join by default; the dialog takes clicked faces; `solid-modify-construct.md` 7.6, SEL-17 to SEL-19) | OK |
| `Profiles`: sketch text, several coplanar sketches | — | GAP (multi-sketch `profiles`) |
| Auto-pick only when exactly one profile is visible | empty `profiles` = all profiles | WRONG default (UI must start empty unless one profile; command default may stay "all" for agents but the dialog must not) |
| `Start` `Profile Plane` | implicit | OK |
| `Start` `Offset`, `Object` | — | GAP (`start`, `start_offset`, `start_object`) |
| `Direction` `One Side` (signed distance) | `direction: normal` (+ negative distance), `reverse` | OK |
| `Direction` `Two Sides` | — | GAP (`side2_*`) |
| `Direction` `Symmetric` + `Measurement` `Half Length` (default) / `Whole Length` | `direction: symmetric` = whole length | PARTIAL / WRONG default (add `measurement`, default half) |
| `Extent Type` `Distance` | `distance` | OK |
| `Extent Type` `To Object` (+ `Extend` options, `Offset`) | — | GAP (`extent: to_object`, `object`, `extend`, `extent_offset`) |
| `Extent Type` `All` (+ `Flip`) | — | GAP (`extent: all`, `flip`) |
| `Taper Angle` (per side, negative inward) | — | GAP (`taper`, `taper2`) |
| `Operation` | `operation` | PARTIAL (`new_component` GAP) |
| `Objects To Cut` | `targets` | PARTIAL (see 27.2) |
| Touching profiles merge into one New Body | one body per profile | WRONG |
| Distance 0 not allowed | error "extrude distance is zero" | PARTIAL (should block OK instead of failing) |
| Initial distance (no solid until set) | UI starts at `10` | DIFFERENT (decide after verification, section 29) |
| Arrow, taper and side manipulators | the distance arrow at the middle of the profiles (or of the face) on the far end of the extrusion, along it; Symmetric one arrow each way (MAN-1, MAN-2) | PARTIAL (no Taper Angle or Two Sides, so no taper or second-side handle) |
| Elliptical profile segments | unsupported in the kernel | GAP (kernel) |
| Face classification start/end/side for naming | `TopoName` tags from the kernel | OK (verify tags map to start/end/side) |

### 27.5 Revolve (3)

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| `Profile` (profiles, planar faces) | `profiles` | PARTIAL (faces GAP) |
| `Axis` as an entity (sketch line, edge, construction axis, cylindrical face) | `axis_origin`/`axis_dir` numbers in sketch space | GAP (`axis` reference with persistent name) |
| `Project Axis` | axis always in the sketch plane | PARTIAL |
| `Extent Type` `Partial` + `Angle` | `angle` | OK |
| `Extent Type` `Full` | `angle: 360` | PARTIAL (add explicit `full`) |
| `Extent Type` `To Object` | — | GAP |
| `Direction` `One Side` with signed angle | sign ignored (`abs`) | WRONG |
| `Direction` `Two Sides`, `Symmetric` (value per side) | — | GAP |
| `Operation` | `operation` | PARTIAL |
| UI starts with an empty `Axis` box | UI pre-fills the sketch Y axis | DIFFERENT |
| Angle manipulator (0.4) | an arc about the axis, swept by the middle of the profiles, its knob at the angle (MAN-3) | OK |

### 27.6 Sweep, Loft, Rib, Web, Emboss (4-8)

| Tool | DeuteriumCAD | Status and proposed command |
|------|---------|-----------------------------|
| Sweep | — | GAP: `model.sweep` {`type` single_path / path_rail / path_surface / solid, `profiles`, `body`, `path` (curves/edges, `chain`), `rail`, `guide_faces`, `distance1`, `distance2`, `orientation` perpendicular / parallel / aligned, `taper`, `twist`, `extent` perpendicular_to_path / full_extents, `scaling` scale / stretch / none, `flip`, `operation`, `targets`} |
| Loft | — | GAP: `model.loft` {`sections` [{`profile`/`face`/`edges`/`point`, `end` free / connected / direction / tangent / curvature / sharp / point_tangent, `takeoff_angle`, `takeoff_weight`, `tangency_weight`, `edge_alignment`}], `guide` rails / centerline, `rails`, `centerline`, `chain`, `closed`, `merge_tangent_edges`, `operation`, `targets`} |
| Rib | `model.rib` (`cad_model::rib`): straight open lines, `thickness_direction` symmetric / one_side (`flip_side`), `extent` to_next / depth, `flip`; joined to the body; closed outlines skipped, arcs refused | PARTIAL (no `start` bottom/top, no draft or fillet). Proposed in full: `model.rib` {`profile`, `thickness_direction` symmetric / one_side, `start` bottom / top, `thickness`, `extent` to_next / depth, `depth`, `flip`} (always join) |
| Web | `model.web`: as Rib, grown across the sketch plane, `extend` (default true) | PARTIAL. Proposed in full: `model.web` {as Rib + `extend_curves` (default true)} |
| Emboss | `model.emboss` (`cad_model::emboss`): a sketch's profiles and text raised (`type` emboss) or sunk (deboss) `depth` on the selected faces, projected along the sketch normal (curved faces follow) | PARTIAL (no wrap, no angle/alignment rows). Proposed in full: `model.emboss` {`profiles` (incl. text), `faces`, `tangent_chain`, `depth` (signed: + emboss, - deboss), `flip_normal`, `horizontal`, `vertical`, `rotation`} |

### 27.7 Hole, Thread (9-10)

| Tool | DeuteriumCAD | Status and proposed command |
|------|---------|-----------------------------|
| Hole | `model.hole` (`cad_model::hole`): placement at a sketch's free points and circle centres (From Sketch, default the selected sketch) or at points on a planar face (At Point: MODIFY click spot); extent distance / through (`extent`); `flip`; `type` simple / counterbore / countersink with `cbore_diameter`, `cbore_depth`, `csk_diameter`, `csk_angle`; `drill_point` flat / angle, `tip_angle` 118 deg; `tap` M3..M24 drives the tap drill (thread cosmetic); one Hole feature for many holes, editable; key H | PARTIAL (no references/edge offsets, no To extent, no clearance/taper tables, no modeled thread). Proposed in full: `model.hole` {`placement` point / sketch_points, `face`, `point`, `references` [{edge, offset}] (1-2), `points` (sketch points), `extent` distance / to / all, `depth`, `to_object`, `flip`, `type` simple / counterbore / countersink, `tap` simple / clearance / tapped / taper_tapped, `diameter`, `cbore_diameter`, `cbore_depth`, `csink_diameter`, `csink_angle`, `drill_point` flat / angle, `tip_angle` (default 118 deg), `clearance` {standard, fastener, size, fit}, `thread` {type, size, designation, class, hand, modeled, full_length, length, offset}, `targets`} (always cut) |
| Hole manipulators (0.4) | the depth arrow from the first position down the hole's axis (not for Through All), a knob on the rim for the diameter (not for a tapped hole) (MAN-4) | OK |
| Thread | `model.thread`: cosmetic ISO metric threads (M3..M24, or the size that fits), external on shafts and internal in holes, full length or `length` with `offset`; the helix is drawn on the face | PARTIAL (no modelled threads, no inch or pipe tables, no class or hand). Proposed in full: `model.thread` {`faces`, `modeled` (default false), `full_length` (default true), `offset`, `length`, `library`, `type`, `size`, `designation`, `class`, `hand` right / left, `remember`}; thread tables as data files |

### 27.8 Primitives (11-16)

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| Box on a plane or face: corner-corner clicks, `Length`, `Width`, `Height`, `Operation` | `model.box` `corner` + `size` in world axes | PARTIAL: add `plane`, plane-local `corner`, `length`/`width`/`height` names, `operation`, `targets`; click placement GAP |
| Cylinder on a plane: centre, `Diameter`, `Height`, `Operation` | `model.cylinder` `base`, `radius`, `height`, `axis` | WRONG (radius vs diameter); add `plane`, `operation` |
| Sphere | — | GAP: `model.sphere` {`plane`, `center`, `diameter`, `operation`} |
| Torus | — | GAP: `model.torus` {`plane`, `center`, `inner_diameter`, `torus_diameter`, `position` inside / on_center / outside, `operation`} |
| Coil | — | GAP: `model.coil` {`plane`, `center`, `diameter`, `type`, `revolutions`, `height`, `pitch`, `angle`, `clockwise`, `section` circular / square / triangular_external / triangular_internal, `section_position`, `section_size`, `operation`} |
| Pipe | `model.pipe` / `surface.pipe`: one pipe per chain of the path sketch (or {sketch, curves}); section circular / square / triangular, `size`, `hollow` wall; sharp corners between lines are bent (bend radius = section size, tighter on short lines) | PARTIAL (no distance1/2 partial length, no edge paths). Proposed in full: `model.pipe` {`path`, `chain`, `distance1`, `distance2`, `section` circular / square / triangular, `section_size`, `hollow`, `section_thickness`, `operation`, `targets`} |
| Names `Box1`, `Cylinder1`... | `Box1`, `Cylinder1` | OK |

### 27.9 Patterns and Mirror (17-20)

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| Combined pattern dialog with `Type` switch | two separate commands | PARTIAL (one dialog that switches between the commands) |
| `Object Type` `Bodies` | `bodies` | OK |
| `Object Type` `Features`, `Faces`, `Components`, `Construction Geometry` | — | GAP (`object_type`, `features`, `faces`) |
| Rectangular `Axes` as entity references | `direction` vec3 | PARTIAL (`axis1`/`axis2` references) |
| `Axis 2` group | — | GAP |
| `Distribution` `Extent` (default) / `Spacing` | `spacing` only | PARTIAL / WRONG default (add `distribution`, default extent) |
| `Direction` `One Direction` / `Symmetric` | — | GAP |
| Quantity includes the original | `count` includes the original | OK |
| Circular `Axis` entity incl. cylindrical faces | `axis_origin` + `axis` vec3 | PARTIAL |
| Circular `Distribution` `Full` / `Partial` | `total_angle` 360 / other | OK |
| Circular `Distribution` `Symmetric` | — | GAP |
| `Suppression` per instance | — | GAP (`suppressed: [ids]`) |
| `Compute Type` `Optimized` / `Identical` (default) / `Adjust` | — | GAP (needs feature patterns first) |
| Pattern on Path | — | GAP: `model.pattern_path` {`objects`, `path`, `quantity`, `distance`, `start_point` (0-1), `distribution`, `direction`, `orientation` identical / path_direction, `flip`, `suppressed`, `compute`} |
| No Operation for patterns (instances are separate bodies) | `join` flag | DIFFERENT (keep `join` as an extension, default false) |
| Mirror `Object Type` | bodies only | PARTIAL |
| Mirror `Mirror Plane` (plane or planar face) | `plane` | OK |
| Mirror `Operation` `New Body` / `Join` | `join` | OK (rename in the dialog to the target labels) |
| Mirror `Tolerance`, `Compute Option` | — | GAP |
| Names `RectangularPattern1`, `CircularPattern1`, `Mirror1` | the same | OK |
| Pattern manipulators | Rectangular: an arrow at the last copy along the direction, the drag spread over the gaps (the spacing); Circular: an arc about the axis at the middle of the bodies for the total angle (MAN-5) | PARTIAL (spacing only: no Extent distribution, no second direction) |

### 27.10 Thicken, Boundary Fill, Form, Base Feature, Derive, New Component (21-26)

| Tool | DeuteriumCAD | Status and proposed command |
|------|---------|-----------------------------|
| Thicken manipulator | `surface.thicken`'s thickness arrow on the surface along its normal, one each way when symmetric (MAN-6) | OK |
| Thicken | — | GAP: `model.thicken` {`faces`, `chain`, `thickness` (signed), `direction` one_side / symmetric, `type` sharp / rounded, `operation`, `targets`} (needs sheet bodies in the UI) |
| Boundary Fill | `model.boundary_fill` (`cad_model::boundary_cells`): closed tool bodies and planes; the cells (enclosed pieces of a box around the tools) numbered by centroid and listed in the feature's messages; `cells`, `merge`, `remove_tools` | PARTIAL (no surface tools, no cell picking, New Body only). Proposed in full: `model.boundary_fill` {`tools` (bodies, planes), `cells` (ids from a `model.boundary_cells` query), `remove_tools`, `operation`} |
| Create Form | — | GAP (checklist section 8) |
| Create Base Feature | — | GAP: `feature.base_begin` / `feature.base_finish` |
| Derive | — | GAP (multi-document) |
| New Component, operation `New Component`, active component | — | GAP: `component.create` {`name`, `parent`, `from_bodies`, `activate`}, `component.activate`, operation value `new_component` |

### 27.11 Priority list: what DeuteriumCAD lacks or gets wrong

In implementation order (kernel first, then command, then dialog, per
`AGENTS.md`):

1. Extrude extents: `Two Sides`, `To Object` (with `Extend` options and
   `Offset`), `All` (+ `Flip`), `Start` `Offset` / `Object`, and the
   `Symmetric` `Measurement` choice with `Half Length` as default (DeuteriumCAD's
   symmetric is whole length today).
2. Extrude `Taper Angle` (per side, negative inward) and `Thin Extrude`
   (`Wall Location`, `Wall Thickness`, open profiles, `Tangent Chain`).
3. Profile handling: touching profiles must merge into one New Body (DeuteriumCAD
   makes one body per profile); planar faces and sketch text as profiles;
   coplanar profiles from several sketches; the dialog starts empty unless
   exactly one profile is visible (DeuteriumCAD preselects all).
4. Operation semantics: automatic Join/Cut/New Body choice, `Objects To Cut`
   (visible bodies only, check list, `Auto-Select` / `# Bodies`), the exact
   text `No target body found to cut or intersect`, `New Component`.
5. Dialog framework: one undo step per committed command (DeuteriumCAD leaves
   creation plus every edit as separate steps), `Enter` = OK, OK disabled
   while invalid, pre-emption commits, `E` working in sketch mode, `H` for
   Hole.
6. Canvas manipulators (distance arrows, angle handles, floating value
   boxes) and a translucent preview with cut volumes in red.
7. Revolve: axis as an entity (sketch line, edge, construction axis,
   cylindrical face) with `Project Axis`; signed angle (DeuteriumCAD ignores the
   sign); `Two Sides`, `Symmetric`, `To Object`, explicit `Full`; the axis box
   starts empty.
8. Sweep (all four types) and Loft (sections, end conditions, rails,
   centerline, closed, merge tangent edges): missing.
9. Hole (placement, references, extents, hole and tap types, drill point,
   thread data) and Thread (cosmetic/modeled, tables): missing.
10. Primitives: Box and Cylinder placed on a plane by clicks, with
    `Operation` (DeuteriumCAD always makes a new body in world axes) and
    Cylinder `Diameter` (DeuteriumCAD takes a radius); Sphere, Torus, Coil, Pipe
    missing.
11. Patterns: `Object Type` (features, faces, components), `Axis 2`,
    `Distribution` with `Extent` as default (DeuteriumCAD: spacing only),
    `Symmetric`, `Suppression`, `Compute Type`, Pattern on Path; Mirror and
    the patterns belong in the CREATE toolbar group.
12. Mirror of features/faces/components with `Compute Option`.
13. Naming: `Box1`, `Cylinder1`, `Mirror1`, `RectangularPattern1` instead of
    `Primitive<n>` / `Transform<n>`; bodies `Body<n>`; never reuse a name
    after a delete.
14. Timeline/parameter behaviour: consumed sketches auto-hidden, the
    timeline rolled back while editing a feature, model parameters per
    feature value, inline `name=value`, the full set of expression
    functions and units (section 0.3).
15. Rib, Web, Emboss, Thicken, Boundary Fill and components (New Component,
    active component, design types): missing.

## 28. Acceptance statements

Numbered Given/When/Then statements to turn into kernel/command tests (`cargo
test`) or manual UI checks. Statements marked (to verify) are provisional:
settle them before a test pins them down. Volumes use the tolerances in
`AGENTS.md` (1e-3 relative for analytic surfaces, 5e-3 for NURBS), all in
mm.

### 28.1 Shared dialog behaviour

1. Given any Create dialog with a required selection empty, when it is shown, then `OK` is disabled.
2. Given the Extrude dialog, when `Distance` is set to `abc`, then the box is shown in red, the preview keeps the last valid result and `OK` is disabled.
3. Given a create dialog in which several values were edited, when the user presses `OK` and then `Ctrl+Z` once, then the document equals its state before the command (one undo step).
4. Given an open create dialog with a preview, when `Esc` is pressed, then the timeline has no new feature and the undo depth equals its value before the command. (to verify)
5. Given an open create dialog with valid inputs, when `Enter` is pressed, then the feature is committed exactly as with `OK`.
6. Given an open create dialog with valid inputs, when the user starts another command, then the first command is committed before the second starts; with invalid inputs it is cancelled.
7. Given a user parameter `width = 5 mm`, when a value box receives `2*width`, then the value is 10 mm and the stored expression is `2*width`.
8. Given any value box, when `Depth=12` is entered, then a user parameter `Depth` = 12 mm exists afterwards and the field references it.
9. Given an angle box, when `0.5 rad` is entered, then the value shown is 28.6479 deg.
10. Given a cut whose tool overlaps no body, when it is computed, then it fails with exactly `No target body found to cut or intersect`.
11. Given a Join whose tool overlaps no body, when committed, then a new body is created and no error is reported. (to verify)
12. Given two bodies overlapped by a cut tool, one of them hidden, when the cut is created, then only the visible body is cut.
13. Given a cut feature edited with `Objects To Cut` = `# Bodies`, when a new visible body overlapping the tool is added before it, then that body is not cut; with `Auto-Select` it is cut.
14. Given a document without components support (Part semantics), when the Operation dropdown opens, then `New Component` is absent; in Hybrid semantics it is listed last.
15. Given a profile sketched on the top face of a body, when Extrude opens, then `Operation` is `Join`.
16. Given a document with no bodies, when Extrude opens, then `Operation` is `New Body`.
17. Given the user has not touched `Operation`, when the distance arrow is dragged into the body, then `Operation` switches to `Cut`; given the user picked `Join` explicitly, then it stays `Join`.
18. Given "Auto hide sketch on feature creation" is on, when a feature consuming a sketch is committed, then the sketch is hidden in the canvas and browser.
19. Given an empty document, when two separate New Body extrudes are committed, then the timeline shows `Extrude1`, `Extrude2` and the browser shows `Body1`, `Body2`. (to verify)
20. Given `Extrude1` and `Extrude2` where `Extrude2` is deleted, when another extrude is created, then its name differs from every existing feature name. (to verify)
21. Given a timeline of three features, when the first is opened with `Edit Feature`, then the canvas shows the model as it was after the first feature, and after `OK` the marker is back at the end.
22. Given a feature that fails to regenerate, then its timeline entry is drawn in the error state and hovering it shows the message. (to verify)
23. Given the model-mode toolbar, then `Mirror` and the `Pattern` commands are in the CREATE group, not MODIFY.

### 28.2 Create Sketch

24. Given a planar face preselected, when Create Sketch runs, then a sketch is created on that face with no further click. (to verify)
25. Given nothing selected, when Create Sketch runs and `Esc` is pressed before a plane is picked, then no sketch is created. (to verify)
26. Given an active sketch with closed profiles, when `E` is pressed, then the sketch is finished and the Extrude dialog opens with that sketch's profiles selectable. (to verify)

### 28.3 Extrude

27. Given a sketch with exactly one profile and nothing selected, when Extrude starts, then that profile is already in `Profiles`.
28. Given a sketch with two profiles and nothing selected, when Extrude starts, then `Profiles` is empty and `OK` is disabled. (to verify)
29. Given a 20 x 10 rectangle on XY, when extruded `One Side` 5 mm, then the volume is 1000 and the body spans z 0..5.
30. Given the same rectangle, when extruded with `Distance` -5 mm, then the body spans z -5..0.
31. Given `Symmetric`, `Half Length`, 5 mm, then the body spans z -5..5 (volume 2000).
32. Given `Symmetric`, `Whole Length`, 5 mm, then the body spans z -2.5..2.5 (volume 1000).
33. Given `Two Sides` with Side 1 = 5 mm and Side 2 = 3 mm, then the body spans z -3..5 (volume 1600).
34. Given `Start` = `Offset` 2 mm and `Distance` 5 mm, then the body spans z 2..7.
35. Given `Start` = `Object` on a construction plane at z = 4, then the extrusion starts at z = 4.
36. Given `Start` = `Object` on a face smaller than the projected profile, then the feature fails.
37. Given `Extent Type` = `To Object` with a parallel face at z = 12, then the end face lies at z = 12 (volume 2400).
38. Given a body occupying z 10..20 above the profile, when `To Object` targets the body with `To Body`, then the extrusion ends at z = 10; with `Through Body` at z = 20. (to verify)
39. Given two visible stacked bodies, when `Extent Type` = `All` with `Cut`, then both are cut through.
40. Given `Extent Type` = `All` and a hidden body in the path, then the hidden body is unchanged.
41. Given the 20 x 10 rectangle with `Taper Angle` -10 deg and 5 mm, then the top face is smaller than the bottom and the volume is below 1000.
42. Given `Taper Angle` +10 deg, then the top face is larger and the volume exceeds 1000.
43. Given `Two Sides` with different taper angles, then each side uses its own taper.
44. Given an open 20 mm line, when `Thin Extrude` with `Wall Thickness` 2, `Center`, 5 mm, then the result is a 20 x 2 x 5 wall (volume 200) centred on the line.
45. Given the same line, when `Wall Location` changes from `Side 1` to `Side 2`, then the wall moves to the other side of the line.
46. Given `Thin Extrude` with `Tangent Chain` on and a tangent line-arc-line chain, when one curve is clicked, then the whole chain is selected.
47. Given two rectangles that share an edge, when both are extruded together as `New Body`, then exactly one body results.
47a. Given a rectangle and a circle overlapping its corner (Janelle's fixture `crates/cad-api/tests/fixtures/janelle`, Sketch1: the rectangle region, the quarter disc inside it and the rest of the disc), when the three regions are extruded together as `New Body`, then exactly one body results, it validates, its volume is the union's (rectangle minus the hole plus the disc's part outside the rectangle, times the height), it has one cylindrical face for the disc's outline and no face on the lines where the regions met; the same three regions as `Join` or `Cut` act as one tool.
48. Given two disjoint circles, when both are extruded together as `New Body`, then two bodies result. (to verify)
48a. Given a closed fit point spline that crosses itself once (fit points `(-20, 0)`, `(-12, 8)`, `(0, 0)`, `(12, -8)`, `(20, 0)`, `(12, 8)`, `(0, 0)`, `(-12, -8)`), then the sketch has two profiles, the lobes, each of two segments meeting at the crossing; when both are extruded together as `New Body`, then two bodies result, each validating with four faces (two walls, two caps) and a vertical edge through the crossing, and the fillet of each lobe's top outline rounds it on its own side (FIL-16).
49. Given a planar face of a body selected as the profile, when extruded `Join` 5 mm, then the body grows by face area x 5.
50. Given sketch text in a filled font, when extruded, then a body per letter region results; a single-line font is refused by the solid Extrude.
51. Given profiles from two different sketches on the same plane, when both are picked, then one Extrude accepts both.
52. Given a profile on a non-coplanar sketch, when it is added to `Profiles`, then it is refused.
53. Given `Distance` 0, then no solid preview is shown and `OK` is disabled. (to verify)
54. Given a cut through bodies A and B, when B is unchecked in `Objects To Cut`, then only A is cut.
55. Given the distance arrow, when it is dragged back through the profile plane, then `Distance` becomes negative.
56. Given a committed extrude, when `Edit Feature` deselects one of its two profiles and OK is pressed, then only the remaining profile's material exists. (to verify)
57. Given `To Object` on a face that does not cover the profile, then the feature fails with `Cannot complete extrusion`.
58. Given an extrude, then its faces are named as start (on the sketch plane), end and side faces, and those names survive a change of `Distance`.

### 28.4 Revolve

59. Given a rectangle x 10..20, y 0..10 and `Axis` = a sketch line on the Y axis, when `Full`, then the volume is 9424.78 (pi x (20^2 - 10^2) x 10).
60. Given the same input with `Partial` 90 deg, then the volume is a quarter of that.
61. Given `Partial` -90 deg, then the result is the mirror image of +90 deg about the profile plane.
62. Given `Symmetric` 45 deg, then the revolve spans -45..+45 deg (total 90).
63. Given `Two Sides` 30 deg and 60 deg, then the revolve spans -60..+30 deg.
64. Given an axis crossing the profile, then the feature fails; given an axis along a profile edge, then a closed solid without a hole results. (to verify)
65. Given a linear model edge out of the profile plane as `Axis`, when `Project Axis` is on, then the projected axis is used; off, the 3D edge is used.
66. Given a cylindrical face as `Axis`, then the face's axis is used.
67. Given `Extent Type` = `To Object` with a plane at 120 deg, then the revolve ends on that plane.
68. Given `Extent Type` = `Full`, then the `Direction` row is hidden.

### 28.5 Sweep

69. Given a circle r = 2 at the start of a straight 50 mm path, when `Single Path` with `Distance` 1, then the volume is pi x 4 x 50 (628.32).
70. Given the same with `Distance` 0.5, then the length is 25 mm.
71. Given a sweep, then `Taper Angle` and `Twist Angle` default to 0 and a negative taper narrows the profile along the path.
72. Given a curved path, when `Orientation` = `Parallel`, then the profile keeps its original orientation; with `Perpendicular` it stays normal to the path.
73. Given `Path + Guide Rail` and `Profile Scaling` = `Scale`, then the profile scales in both directions with the path-to-rail distance; `Stretch` scales one direction; `None` only orients.
74. Given `Chain Selection` on, when one segment of an end-connected path is clicked, then every connected segment is selected.
75. Given `Type` = `Solid Sweep` with a cylinder tool body and `Cut`, then the swept volume is removed from the target.
76. Given a guide rail that does not touch the profile, then the sweep fails.

### 28.6 Loft

77. Given 10 x 10 squares at z = 0 and z = 20, when lofted, then the result is a 10 x 10 x 20 box (volume 2000).
78. Given a 20 x 20 square at z = 0 and a centred 10 x 10 square at z = 10, when lofted with free ends, then the volume is 2333.33 (straight frustum: two-section lofts are ruled). (to verify)
79. Given a square and a point as the last section with `Sharp`, then a pyramid results.
80. Given three or more sections with `Closed` on, then the loft returns to the first section and end conditions are not offered.
81. Given three sections, when the rows are reordered, then the loft follows the new order.
82. Given rails, when a rail misses one section, then the loft fails.
83. Given `Guide Type` = `Centerline`, then only one centerline can be selected.
84. Given tangent-continuous sections with `Tangent Edges` = `Merge`, then no edges remain between tangent faces.
85. Given a `Direction` end condition, then `Takeoff Angle` defaults to 0 deg and `Takeoff Weight` to 1.
86. Given a single section, then `OK` is disabled (at least two required).

### 28.7 Rib and Web

87. Given a U-channel and an open line across its inside on the mid-plane, when Rib `Symmetric` 2 mm `To Next`, then a rib 2 mm thick centred on the sketch plane fills the gap between the walls and is joined to the channel.
88. Given the same, when `One Side` (or `One Direction`), then the whole thickness is on one side; `Flip Direction` reverses the growth.
89. Given `Extent Type` = `Depth` 5 mm, then the rib extends 5 mm from the curve.
90. Given a closed profile, then Rib and Web refuse it.
91. Given a grid of web lines with `Extend Curves` on, then the webs reach the walls; with it off they stop at the curve ends.
92. Given a Web, then its depth goes perpendicular to the sketch plane.

### 28.8 Emboss

93. Given filled-font text over a planar face, when `Depth` +1 mm, then raised letters are joined; when `Depth` is changed to -1 mm, then `Effect` switches to `Deboss` and the letters are cut.
94. Given a single-line font, then the text is refused.
95. Given faces from two different bodies, then the second body's faces are refused.
96. Given `Horizontal Distance` 5 mm and `Rotation Angle` 90 deg, then the emboss moves 5 mm and rotates 90 deg on the face.
97. Given text on a cylindrical face, then the letters are wrapped (arc length equals the sketch length; the exact metric to verify).

### 28.9 Hole

98. Given a face, when a `Simple` hole `Diameter` 5 mm, `Depth` 10 mm, `Drill Point` `Flat` is created, then the removed volume is 196.35.
99. Given `Drill Point` = `Angle`, then `Tip Angle` defaults to 118 deg.
100. Given `Counterbore` with counterbore diameter 10 mm and depth 3 mm, then a stepped hole results.
101. Given `Countersink` with countersink diameter 10 mm and angle 90 deg, then a conical entry results.
102. Given `From Sketch (Multiple Holes)` with four sketch points, then one Hole feature with four holes is created.
103. Given sketch points from two non-coplanar sketches, then they are refused.
104. Given `Extents` = `All`, then the hole goes through every visible body; `Flip Direction` reverses it.
105. Given `Tapped` M6x1, then the diameter is driven by the thread data and no separate Thread feature appears in the timeline.
106. Given `Hole Type` = `Counterbore`, then `Taper Tapped` is unavailable.
107. Given two reference edges with offsets 10 and 15 mm, then the hole centre is at those perpendicular distances, and editing the offsets moves it.
108. Given the Hole dialog, then it has no Operation row and hidden bodies are not cut.
109. Given sketch points with no body under them, then the hole fails with the "no target body" error.

### 28.10 Thread

110. Given a 6 mm shaft in a metric document, when Thread opens, then `Thread Type` is the metric default and the proposed size/designation is the 6 mm metric thread (M6x1).
111. Given `Modeled` off, then the body volume is unchanged and the thread is drawn as a texture.
112. Given `Full Length` off, `Offset` 2 mm, `Length` 5 mm, then the thread covers 2..7 mm from the face end.
113. Given one internal and one external cylindrical face, then they cannot be in the same Thread feature.
114. Given a conical face, then Thread refuses it.
115. Given `Remember Size` on, when Thread is started again, then the previous type, size, designation and class are pre-filled.

### 28.11 Primitives

116. Given Box on XY, when the clicks are (0,0) and (20,10) and `Height` is 5 mm, then the dialog shows `Length` 20, `Width` 10, `Height` 5 and the box spans z 0..5 (volume 1000).
117. Given Box on a body face with `Operation` = `Join`, then the box merges into that body.
118. Given Cylinder with `Diameter` 10 mm and `Height` 20 mm, then the volume is 1570.80 and the dialog row is labelled `Diameter`.
119. Given Sphere with `Diameter` 10 mm, then the volume is 523.60 and the centre lies on the picked plane.
120. Given Torus `Inner Diameter` 40, `Torus Diameter` 10, then the volume is 9869.60 with `On Center`, 7402.20 with `Inside` and 12337.01 with `Outside`.
121. Given Coil `Revolution and Height` with 5 revolutions and 20 mm height, then the pitch is 4 mm; `Height and Pitch` 20 mm / 4 mm gives 5 revolutions.
122. Given Coil `Type` = `Spiral`, then the `Height` and `Angle` rows are not used.
123. Given a coil whose `Section Size` exceeds the pitch, then the feature fails because the turns intersect.
124. Given Pipe on a 100 mm line with `Circular` `Section Size` 10 mm, `Distance` 1, then the volume is 7853.98; with `Hollow` and `Section Thickness` 1 mm it is 2827.43.
125. Given Pipe with `Distance` 0.5, then the pipe covers half the path.
126. Given Pipe, when `Hollow` is switched on, then `Section Thickness` appears with 1 mm.

### 28.12 Patterns and Mirror

127. Given a body, Rectangular Pattern `Quantity` 4, `Distribution` `Extent`, `Distance` 30 mm along X, then instances sit at 0, 10, 20 and 30 mm.
128. Given the same with `Spacing`, then instances sit at 0, 30, 60 and 90 mm.
129. Given `Axis 2` with `Quantity` 3, then the pattern has 4 x 3 = 12 instances including the original.
130. Given `Direction` = `Symmetric`, then instances appear on both sides of the original.
131. Given a negative `Distance`, then the pattern goes the other way.
132. Given `Suppression` on, when instance 3's checkbox is cleared, then that instance disappears and `Quantity` is unchanged.
133. Given Circular Pattern `Full`, `Quantity` 6, then instances are 60 deg apart.
134. Given Circular `Partial` 90 deg with `Quantity` 4, then instances sit at 0, 30, 60 and 90 deg. (to verify)
135. Given Circular `Symmetric` 90 deg with `Quantity` 3, then instances sit at -45, 0 and 45 deg. (to verify)
136. Given Pattern on Path with `Orientation` = `Path Direction`, then each instance turns with the path tangent; with `Identical` all keep the source orientation.
137. Given a feature pattern, then `Compute Type` defaults to `Identical`.
138. Given Mirror of a body with `Operation` = `New Body`, then a mirrored copy exists and the original is unchanged.
139. Given Mirror `Join` of a body touching the mirror plane, then one body results with twice the volume.
140. Given Mirror `Join` of a body not touching its image, then two separate bodies remain.
141. Given a planar body face as `Mirror Plane`, then the mirror uses that face's plane.

### 28.13 Thicken, Boundary Fill, New Component

142. Given a 10 x 10 planar surface, when Thicken 2 mm `One Side`, then the solid volume is 200; a negative thickness puts it on the other side.
143. Given Thicken `Symmetric` 2 mm, then the solid straddles the surface (whether 2 mm is per side or total: to verify).
144. Given two overlapping cylinders as Boundary Fill tools, then three cells are offered; selecting only the overlap cell with `New Body` creates the lens-shaped body.
145. Given `Remove Tools` on, then the tool bodies are removed by the feature.
146. Given a Hybrid design, when an Extrude uses `New Component`, then a new component holding the body appears under the active component, and the sketch and feature stay in the parent.

### 28.14 Manipulators (MAN)

The canvas handles of the Create tools (0.4), tested headless in
`crates/cad-app/src/manipulator/tests.rs` (dragged as a hand drags) and
`crates/cad-api/src/tests/handles.rs` (the anchors). The shared statements
(typing, Esc, undo, Shift, clicks, units) and the MODIFY and CONSTRUCT
handles are in `solid-modify-construct.md` 8.

- **MAN-1 (UI)** Given a 20 × 10 rectangle extruded 10 mm, when the Extrude
  dialog is open, then an arrow stands on the extrusion's top at the
  profile's middle, along the extrusion; dragged 5 mm up, the dialog's
  Distance follows during the drag (12.5 mm halfway) with the preview, it
  reads 15 mm on release, and OK keeps 15 mm (volume 3000).
- **MAN-2 (UI)** Given the same arrow, when it is dragged 13 mm down, then
  the distance is −3 mm and the body spans z −3..0; given Symmetric, then
  there is one arrow each way, and dragging the lower one 2 mm down makes the
  distance 4 mm longer (the body spans z −7..7). (The symmetric arrows to
  verify.)
- **MAN-3 (UI)** Given a Revolve of 180°, when its knob is dragged back a
  quarter turn round the axis, then the angle is 90°; the arc's radius is the
  distance from the axis to the middle of the profiles (`feature.handles`).
  (The angle handle's form to verify.)
- **MAN-4 (UI)** Given a hole 5 mm across and 4 mm deep on the top of a box,
  then its handles are the diameter knob on the rim and the depth arrow down
  the hole's axis; the depth dragged 3 mm reads 7 mm, the knob dragged 1 mm
  out reads a 7 mm diameter, and OK keeps both. (to verify)
- **MAN-5 (UI)** Given a Rectangular Pattern of three copies 30 mm apart,
  then its arrow is at the last copy; dragged 20 mm back, the spacing is
  20 mm. Given a Circular Pattern, then an arc about its axis at the middle
  of the bodies sets the total angle. (to verify)
- **MAN-6 (UI)** Given a surface body selected, when Thicken opens, then its
  thickness arrow stands on the surface along its normal. (to verify)

## 29. Open questions

Settle these before writing tests that depend on them (they are the main
points marked (to verify), most important first).

1. **Initial values**: Extrude `Distance` when the dialog opens (0 with no
   solid preview?), `Direction`, `Extent Type`, `Measurement` (`Half Length`
   assumed), `Wall Location`, `Wall Thickness`, `Tangent Chain`; Revolve
   angle (360 assumed) and `Project Axis`; every primitive dimension; pattern
   `Object Type`, `Quantity`, `Distance`; Mirror `Object Type`.
2. **Automatic operation**: the exact Join/Cut/New Body switching rules
   (a manually chosen operation is locked).
3. **Exact error and warning texts**: only the texts in section 0.9 are
   fixed; the rest are to choose.
4. **Exact on-screen row order and control styles**: the order given in
   each dialog table; open points are Revolve angle vs direction, Coil and
   Pipe.
5. **Manipulators**: shape of the taper/angle/offset handles, snapping and
   increments while dragging, `Tab` order between floating boxes.
6. **Preview colours**: cut volumes in red.
7. **Naming**: `Extrude1`, `Body1`, `Component1:1`, pattern feature names
   (`RectangularPattern1`? `PathPattern1`?), `d1` model parameter names,
   whether deleted names are reused.
8. **Symmetric semantics outside Extrude**: Revolve (per side), patterns
   (per side or total), circular `Partial`/`Symmetric` spacing (A/(N-1)
   assumed), Thicken `Symmetric` (per side or total).
9. **Label variants**: `Extent Type` / `Extent` / `Extents`; Extrude
   `Extend` vs `Chain Faces`; Loft end conditions (`Free` vs `Connected`,
   `Tangent`/`Smooth` vs `Tangent (G1)`/`Curvature (G2)`, `Sharp` vs
   `Point`); Rib/Web `Direction` vs `Thickness Direction`, `One Direction`
   vs `One Side`, `Start` `Top`/`Bottom` vs `From Top`/`From Bottom`,
   `Depth` vs `Distance`; Hole `Design` vs `Designation`; Pipe `Chain
   Selection` vs `Tangent Chain`; Coil `Diameter` vs `Radius`.
10. **Create Sketch, Create Form and preferences**: the Create Sketch flow
    (section 1), the Form environment's create list (section 23), the
    preference names and the full keyboard-shortcut list.
11. **Hole**: default diameter/depth, the clearance tables (Close/Normal/Loose
    diameters), whether Tapped shows `Class`, `Direction`, `Full Length`,
    length/offset rows, `Objects To Cut` at creation vs editing only, holes on
    curved faces, whether depth is measured to the shoulder or the tip.
12. **Thread**: the built-in family list and sizes, what happens when the
    face diameter matches no standard size (is the face resized?), how the
    start end is chosen and flipped.
13. **Primitives**: the label of the placement-plane row and whether the
    plane can be re-picked in `Edit Feature`; what Box's side arrows do to
    the anchor corner; Coil start point, growth side, clockwise reference
    and taper sign; Pipe square/triangle orientation and the UI of the second
    distance on closed paths.
14. **Patterns**: whether Pattern on Path has a Flip control, whether the
    original instance has a suppression checkbox, how suppressed ids survive
    a quantity change.
15. **Mirror**: defaults, and results when mirroring cut features or features
    that reference outside geometry.
16. **Components**: `Activate` default in `New Component`, the name scheme,
    whether the `New Component` operation appears in Assembly designs with
    Modeling Tools turned on.
17. **Press Pull on a profile**: does it record an `Extrude` or a `Press
    Pull` timeline entry?
18. **Pre-emption**: does starting another command commit (the default
    assumed in 0.2) or cancel the open dialog?
19. **CREATE dropdown order** (the list in 0.1 is provisional).
20. **Two-section lofts**: are they ruled (straight) by default?
