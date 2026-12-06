# Behaviour specification: Sketch environment

The source of truth for how DeuteriumCAD's sketch mode behaves. It describes
the target behaviour of the Sketch environment, maps each behaviour to what
DeuteriumCAD has today, and ends with numbered acceptance statements that
implementation agents can turn into tests or manual checks. Sibling documents
in this folder cover the Solid tab (`solid-create.md`,
`solid-modify-construct.md`).

**How to use it.**

- Sections 1–9 describe the target behaviour. Section 10 maps every behaviour
  to a DeuteriumCAD command or tool, or marks it `GAP`. Section 11 lists acceptance
  statements; section 12 lists open questions.
- Follow `AGENTS.md`: geometry and solver work goes in the kernel crates
  (`cad-sketch`, `cad-geom`), every user action becomes one `sketch.*` command
  in `cad-api` (one undo step), and the GUI tool lives in
  `cad-app/src/sketch_mode.rs`.

## Conventions

Statements marked (to verify) are provisional: settle them before a test pins
them down.

- **Bold** text is the exact UI wording (tool names, dialog fields, options,
  menu items).
- "Pick" means a left click in the canvas. "Tool" means a command started from
  the Sketch tab, the toolbox (**S**), a shortcut key or the marking menu.
- Lengths show in the design units (mm in a metric design) and angles in
  degrees. DeuteriumCAD keeps mm and radians in the kernel and converts at the
  UI/expression boundary.

## Table of contents

- [Recent additions](#recent-additions)
- [1. Entering and leaving a sketch](#1-entering-and-leaving-a-sketch)
  - [1.1 Create Sketch](#11-create-sketch)
  - [1.2 Sketch coordinate system](#12-sketch-coordinate-system)
  - [1.3 Look At and Auto look at sketch](#13-look-at-and-auto-look-at-sketch)
  - [1.4 The Sketch contextual tab](#14-the-sketch-contextual-tab)
  - [1.5 Finish, edit, redefine, copy, export](#15-finish-edit-redefine-copy-export)
  - [1.6 Sketch Palette](#16-sketch-palette)
  - [1.7 Linetypes: normal, construction, centerline](#17-linetypes-normal-construction-centerline)
  - [1.8 Grid and snaps](#18-grid-and-snaps)
  - [1.9 Display colours and states](#19-display-colours-and-states)
- [2. Mechanics shared by all drawing tools](#2-mechanics-shared-by-all-drawing-tools)
- [3. Create tools](#3-create-tools)
  - [3.1 Line](#31-line) · [3.2 Midpoint Line](#32-midpoint-line) · [3.3 Rectangle](#33-rectangle) · [3.4 Circle](#34-circle) · [3.5 Arc](#35-arc) · [3.6 Polygon](#36-polygon) · [3.7 Ellipse](#37-ellipse) · [3.8 Slot](#38-slot) · [3.9 Spline](#39-spline) · [3.10 Conic Curve](#310-conic-curve) · [3.11 Point](#311-point) · [3.12 Text](#312-text) · [3.13 Mirror](#313-mirror) · [3.14 Circular Pattern](#314-circular-pattern) · [3.15 Rectangular Pattern](#315-rectangular-pattern) · [3.16 Project / Include](#316-project--include) · [3.17 Other Create entries](#317-other-create-entries)
- [4. Modify tools](#4-modify-tools)
  - [4.1 Fillet](#41-fillet) · [4.2 Chamfer](#42-chamfer) · [4.3 Trim](#43-trim) · [4.4 Extend](#44-extend) · [4.5 Break](#45-break) · [4.6 Sketch Scale](#46-sketch-scale) · [4.7 Offset](#47-offset) · [4.8 Blend Curve](#48-blend-curve) · [4.9 Move/Copy and copy/paste](#49-movecopy-and-copypaste) · [4.10 Change Parameters](#410-change-parameters) · [4.11 Delete](#411-delete)
- [5. Constraints](#5-constraints)
- [6. Dimensions](#6-dimensions)
- [7. Selection and manipulation](#7-selection-and-manipulation)
- [8. Profiles](#8-profiles)
- [9. 3D sketch, sketching on faces, preferences](#9-3d-sketch-sketching-on-faces-preferences)
- [10. DeuteriumCAD mapping](#10-deuteriumcad-mapping)
- [11. Acceptance statements](#11-acceptance-statements)
- [12. Open questions](#12-open-questions)

## Recent additions

| Behaviour | Section |
|-----------|---------|
| Offset with **Direction** **One Side** / **Two Sides** / **Symmetric**, offset of an offset, and topology matching | 4.7 |
| **AutoConstrain** (suggested constraints and dimensions) with a constraint-amount slider, a datum option, editing dimensions while the dialog is open, and symmetry prediction | 5.7 |
| Text parameters usable in sketch text | 3.12 |
| **Midpoint Line** command; rectangles can take their direction from a construction axis | 3.2, 3.3 |
| **Isoparametric Curve** under Project/Include; **Auto look at sketch** with **Off** / **Always Orthographic** / **User Camera Settings** | 3.16, 1.3 |
| Stable sketch input, improved **Mirror**, several texts on one path | 3.12, 3.13 |
| Silhouette projection; selecting all sketch geometry at once in Extrude; selecting sketch planes from the browser and timeline; Sketch Palette toggle between **Polyline** and **Midpoint Line** | 3.1, 3.16, 8 |
| Sketch colours legible on every viewport environment; relinking isoparametric curves in **Manage Lost Projections** | 1.9, 3.16 |
| **Finish with AutoConstrain**; text curve quality; flat faces made by a centerline Loft accepted as sketch planes; plane names shown on canvas during plane picking | 1.5, 5.7 |
| Profiles stay selectable after editing a sketch with Section View or **Slice** active | 8 |
| Scale and mirror of a whole sketch available as commands to scripts and agents | 4.6, 3.13 |

---

## 1. Entering and leaving a sketch

### 1.1 Create Sketch

**Where it is.**

- **Design** workspace, **Solid** tab, **Create** panel, **Create Sketch**.
  The same command appears on the **Surface**, **Form**, **Sheet Metal** and
  Base Feature tabs.
- The shortcut table has no key for Create Sketch. Starting a sketch
  tool (for example **L** for Line) while no sketch is active first asks for a
  plane and then starts the tool.
- The marking menu's first ring has a **Sketch** item at the bottom that opens
  a sketch sub-ring (see 7.6).

**What can be picked.**

- Origin planes (**XY**, **XZ**, **YZ**), construction (work) planes and
  planar faces of bodies.
- Flat faces produced by a centerline Loft.
- Picking a sketch entity or a sketch node in the browser edits that sketch
  instead of creating a new one.
- A 2D sketch lies on one plane; a 3D sketch (palette **3D Sketch**) can place
  geometry anywhere in space (see 9.1).
- A planar face or plane selected before starting the command is used
  directly (to verify).

**While waiting for the pick.**

- The three origin planes are shown temporarily even when the Origin folder
  is hidden; the plane under the cursor highlights.
- Construction and origin planes show their names on the canvas.
- Exact prompt text: (to verify).

**After the pick.**

- The **Sketch** contextual tab appears and is highlighted as a temporary mode,
  showing the most-used sketch tools; constraints are shown by default.
- The **Sketch Palette** opens in the canvas (right side).
- The new sketch appears as **Sketch1**, **Sketch2**, … in the active
  component's **Sketches** browser folder and as an item in the timeline.
- The camera turns to the plane according to **Auto look at sketch** (1.3).
- The design origin is present in every sketch as a fixed, projected
  reference point that geometry can snap and be constrained to.
- Sketching on a planar face projects that face's edges into the sketch
  automatically, as linked (purple) geometry. Only the edges of the
  chosen face are brought in. Scripts can also create an empty sketch on a
  face, without its edges.
- Other tabs stay usable. Starting any 3D modelling tool finishes the sketch
  automatically and removes the Sketch tab.

### 1.2 Sketch coordinate system

Every sketch has its own x and y axes in model space. The values below are
provisional (to verify); on XZ the sketch's y axis points along world −Z.

| Origin plane | Sketch x | Sketch y | Normal | Look At view (Y-up) |
|--------------|----------|----------|--------|---------------------|
| XY | (1, 0, 0) | (0, 1, 0) | (0, 0, 1) | FRONT: +X right, +Y up |
| XZ | (1, 0, 0) | (0, 0, −1) | (0, 1, 0) | TOP: +X right, −Z up |
| YZ | (0, 0, −1) | (0, 1, 0) | (1, 0, 0) | RIGHT: −Z right, +Y up |

- **Default modeling orientation** (Preferences > **General**): **Z up** is
  the default and **Y up** the alternative; a change needs a restart.
- The sketch axes are expected not to depend on that preference (the origin
  planes are fixed world entities); only the view's "up" and the Home view
  change (to verify). In Z-up, what Look At shows on XZ and YZ depends on
  whether the sketch axes are aligned with the screen (to verify).
- Axes of a sketch on an arbitrary planar face: (to verify).
- There is no command to re-orient a sketch's axes.
- **Check before implementing:** settle the sketch axes on each origin plane
  in both orientation modes, and the view after Look At.

### 1.3 Look At and Auto look at sketch

- **Look At** in the Sketch Palette is a button that turns the camera to look
  straight at the active sketch plane. The navigation bar also has
  **Look At**, which makes a picked face, edge or line parallel to the screen.
- Preference **Auto look at sketch** (Preferences > General > **Design**) has
  three settings:

  | Setting | Camera on a new sketch |
  |---------|------------------------|
  | **Off** | does not move |
  | **User Camera Settings** | looks at the sketch, keeps perspective/orthographic as it was |
  | **Always Orthographic** | looks at the sketch and switches to an orthographic camera |

  - Which setting is the default: (to verify). Whether the camera goes
    back to perspective after **Finish Sketch** under Always Orthographic:
    (to verify).
- The preference acts on newly created sketches and also when a sketch is
  edited.
- The view is fitted to what is already in the sketch, so an empty sketch is
  framed around the origin; a known workaround is to Look At the target face
  before creating the sketch.
- With the palette's **3D Sketch** on, the view does not turn.
- The camera move is animated; Graphics preference **Animate view
  transitions** turns the animation off.
- **Finish Sketch** leaves the camera where it is (to verify).

### 1.4 The Sketch contextual tab

- Panel order: **CREATE**, **MODIFY**, **CONSTRAINTS**, **INSPECT**,
  **INSERT**, **SELECT**, **FINISH SKETCH**. AutoConstrain may instead sit in
  an **AUTOMATE** panel (**Sketch > Automate**) (to verify).
- **CREATE**: the drawing tools of section 3 plus **Sketch Dimension**.
- **MODIFY**: the tools of section 4.
- **CONSTRAINTS**: the constraint tools of section 5 and **AutoConstrain**.
- **INSPECT**: **Measure** (shortcut **I**); other entries
  (to verify).
- **INSERT**: **Insert DXF** (fixed sketch objects; **Single Sketch** or
  **One Sketch per Layer**), **Insert SVG** (a fixed sketch object),
  **Canvas** (an image on a planar face or sketch plane), as in the Design
  workspace's Insert panel.
- **SELECT**: selection modes and filters (section 7).
- **FINISH SKETCH**: the finish button with a check-mark icon at the right end
  of the tab, plus a dropdown that holds **Finish with AutoConstrain**. Whether
  the tab and button are highlighted blue or the button is green: (to verify).
- There is no separate sketch-error inspector (to verify). **Manage Lost
  Projections** exists (3.16).

### 1.5 Finish, edit, redefine, copy, export

**Finish Sketch.**

- Ways to finish: the **Finish Sketch** button on the tab; marking menu
  **Sketch > Finish Sketch** (gesture: down, then halfway up); starting any 3D
  tool such as Extrude. The sketch closes and the Design workspace tabs
  return.
- Whether the Sketch Palette also has a finish button at the bottom:
  (to verify).
- **Finish with AutoConstrain** (Finish Sketch dropdown):
  - Finishes the sketch and adds AI-suggested constraints and dimensions in
    one step, shown in the undo list as **Undo Finish with AutoConstrain**.
  - Progress message "Constraining your sketch…" with **Cancel**, which
    finishes without constraining.
  - Not available offline, in 3D sketches, or for sketches with 0 or more
    than 250 entities.
  - On failure the sketch still finishes and a notification says that
    nothing was applied.

**Edit Sketch.**

- Right-click the sketch in the browser or the timeline > **Edit Sketch**, or
  double-click it in the timeline. Double-clicking in the browser:
  (to verify).
- While a sketch is edited, the timeline is rolled back to it and later
  features are hidden until Finish (to verify).

**Other sketch-node commands.**

- **Redefine Sketch Plane** (right-click): re-pick the plane, for example when
  the original face was lost.
- Copy and paste: select sketch geometry (Shift-click or window), right-click
  **Copy** or Ctrl+C; make the target sketch active; right-click empty canvas
  **Paste** or Ctrl+V; optionally move the pasted geometry. Pasting needs an
  active target sketch.
- **Export DXF** (browser right-click on a sketch): a dialog for the unit
  (default: the design's units) and optional **Visible Geometry**: **Points**,
  **Projected Geometry**, **Construction Geometry**; **OK** opens a save
  dialog.
- **Show Dimensions** on a sketch node in the browser shows a finished
  sketch's dimensions so they can be referenced from another sketch.

**Visibility after finishing.** Preference **Auto hide sketch on feature
creation** (on by default) hides a sketch when a feature consumes it; only for
the first feature that uses it (to verify), after which the eye icon decides.

### 1.6 Sketch Palette

The palette has two sections:

- **Contextual Options** (also called **Feature Options**): options of the
  active tool or of the selection. Examples: the line types while Line is
  active (a direct toggle between **Polyline** and **Midpoint Line**), all
  slot types while a slot tool is active, the chamfer types, **Spline Degree**
  for a control point spline; for a selected spline **Normal/Construction**
  and **Curvature Comb**; for a selected control point spline **Change Spline
  Degree**.
- **Options**:

| Option | Effect | Default |
|--------|--------|---------|
| **Linetype**: **Construction**, **Centerline** | With geometry selected, converts it; with nothing selected, makes new geometry of that type (1.7) | off |
| **Look At** | Button: camera faces the sketch plane | — |
| **Sketch Grid** | Shows or hides the sketch grid | on |
| **Snap** | Snapping to the sketch grid | (to verify) |
| **Slice** | Temporarily cuts away bodies in front of the sketch plane so sketch geometry inside a body is visible | off |
| **Show Profile** | Blue shading of closed profiles | on |
| **Show Points** | Shows sketch points | on |
| **Show Dimensions** | Shows dimensions | on |
| **Show Constraints** | Shows constraint badges | on |
| **Show Construction Geometries** | Shows construction geometry | on |
| **Show Projected Geometries** | Shows projected geometry | on |
| **3D Sketch** | Allows 3D sketching in this sketch (9.1) | off |

- The palette has no section of constraint icons; constraints live in the
  tab's **Constraints** panel.

### 1.7 Linetypes: normal, construction, centerline

| | Normal | Construction | Centerline |
|---|---|---|---|
| Purpose | Profile geometry | Reference only | Revolve axes and symmetry lines |
| Bounds profiles | yes | **no** | **yes** |
| Toggle | — | **X** ("Normal / Construction"), palette **Linetype > Construction**, right-click **Normal/Construction** | palette **Linetype > Centerline**, right-click **Normal/Centerline**; no default key |
| Display | solid; colour by constraint state (1.9) | dashed orange | dash-dot, or dashed orange like construction (to verify) |
| Special behaviour | — | usable for constraints and dimensions | **Revolve** pre-selects a centerline as its axis; a dimension to a centerline is a diameter (twice the distance) dimension; a lone valid centerline is pre-picked as the **Mirror Line** |

- With nothing selected, turning on a Linetype makes everything drawn next of
  that type until it is turned off.
- Whether pressing **X** while a tool is mid-shape changes the next entity:
  (to verify).

### 1.8 Grid and snaps

- Palette **Sketch Grid** shows or hides the sketch grid; palette **Snap**
  turns snapping to that grid on or off.
- Navigation bar **Grid and Snaps** menu:
  - **Layout Grid**: show or hide the layout grid.
  - **Layout Grid Lock**: sketch geometry snaps to the grid.
  - **Snap to Grid**: snap to the nearest grid line while drawing.
  - **Grid Settings**: dialog for spacing and display.
  - **Incremental Move**: move selections in fixed steps.
  - **Set Increments**: dialog for the step size.
- The grid is adaptive (spacing follows zoom), and zooming over an adaptive
  grid stays fast.
- Grid Settings contents (adaptive vs fixed, major spacing, minor
  subdivisions, defaults) and how the palette options relate to the
  navigation-bar ones: (to verify).

### 1.9 Display colours and states

| State | Appearance |
|-------|-----------|
| Under-constrained normal geometry | solid **blue** |
| Fully constrained geometry (this entity can no longer move) | **black**; **white** in a dark environment |
| Fixed (**Fix/UnFix**) | **green** |
| Construction | dashed **orange** |
| Centerline | dash-dot, or dashed orange (to verify) |
| Projected / included (linked) | **purple** (lavender) |
| Projection whose source is lost | **yellow** (or orange; to verify); yellow warning on the sketch in the timeline |
| AutoConstrain suggestions | **purple** |
| Closed profiles (**Show Profile** on) | translucent **blue** shading |
| Profile under the pointer / selected profile | a lighter / a stronger translucent blue over the shading, with or without Show Profile |
| Free curve end points | white dots |
| Point-to-point coincident points | no dot, no glyph |
| Points where two or more constrained entities meet | black dot |
| Interior fit points of a spline | grey dots |
| Constraint glyphs while creating geometry | grey |
| Selected geometry | a darker colour; exact hover and selection colours (to verify) |
| Fully constrained sketch in the browser | a red lock on the sketch icon |

- Colour is per entity: each curve turns black as soon as its own position
  and size are fully determined, while the rest of the sketch can stay blue.
- Sketch colours stay legible in every viewport environment, light or dark.
- The colours do the work of a **degree-of-freedom count**: dragging blue
  entities finds under-constrained geometry. A text command (enabled with
  **Show Text Commands** under **File > View**) reports the count and
  highlights the entities.

---

## 2. Mechanics shared by all drawing tools

### 2.1 Tool lifecycle

- A drawing tool stays active after each shape. Every tool ends with an
  optional "repeat" step and then **Enter** to complete the tool. Midpoint
  Line has no repeat step.
- **Enter** with no typed value pending ends the tool. With a typed
  value pending, Enter accepts it and places the point (for example for Edge
  Polygon, Ellipse and the circle diameter).
- **Esc** exits the tool; geometry already committed stays, the
  rubber-band shape in progress is discarded. Esc in the middle of
  a rectangle clears it; Esc before finishing a fit point spline deletes that
  spline. Whether one Esc cancels only the shape and a second
  leaves the tool: (to verify).
- Starting another tool ends the current one.
- The on-canvas **Check** icon ends the current line chain or spline; the tool
  stays active.
- While a command is active, a quick right-drag to the right in the marking
  menu is **OK**. The marking menu's first ring has **Repeat last
  command**. The spacebar re-runs the last command after Esc (to verify).
- **Contextual Options** switches between the types of a tool family (line,
  rectangle, circle, arc, polygon, slot, chamfer) without leaving the tool.
- Keyboard shortcuts do not fire while a text field (value box) has focus.

### 2.2 Heads-up value inputs

- After the first pick, value boxes appear next to the rubber-band preview;
  for a line they are length, then angle.
- **Tab** moves to the next box (polygons, Edge Polygon, Ellipse, slots,
  lines and rectangles).
- Typing a value and pressing Tab locks it and shows a (gold) lock icon;
  Tab-ing back to the box re-selects it for editing. An unlocked
  value keeps following the cursor; locked values constrain the preview, and
  the final pick supplies the remaining freedom, for example the quadrant of a
  2-point rectangle.
- Typed values become driving sketch dimensions on the new geometry (editable
  later by double-click); values left to the mouse create no dimension.
- Angles are typed in degrees. Units and expressions (`25 mm`,
  `1 in`, parameter names, `d1*2`) are presumed to use the same parser as
  Sketch Dimension (6.4) (to verify).
- In a 3D sketch the keys change meaning: **Tab** cycles the rotation handles
  of the 3D Sketch Manipulator, **Alt** cycles the sketch planes, **Up Arrow**
  locks the XY position so Z can be changed.
- The names of the boxes (length, width, height, distance) vary between
  tools; each tool section below gives the order.

### 2.3 Inference, snapping and automatic constraints

- As the cursor moves, object-snap symbols appear near geometry or the grid;
  on the pick, the matching "logical" constraints are created automatically.
- Snap targets and what they create:

| Target | Feedback | Constraint on pick |
|--------|----------|--------------------|
| End point or sketch point (including the origin) | point highlight | point-to-point coincident (points merge, no glyph) |
| Midpoint of a line | triangle (midpoint) glyph | **Midpoint** |
| Centre of a circle or arc | hovering the curve reveals its centre, circle glyph | coincident to the centre |
| Point on a curve | coincident glyph | point-on-curve coincident |
| Sketch grid (palette **Snap** on) | — | none |
| Intersection of two curves | — | (to verify) |

- Direction inference:
  - Near-horizontal or near-vertical segments get **Horizontal**/**Vertical**,
    shown with a glyph before the pick. Points also snap
    horizontally or vertically in line with the origin.
  - A chained segment at 90° to the previous one gets **Perpendicular** at
    the corner.
  - Arcs and splines started from a curve end get **Tangent**.
  - Parallel inference and dashed alignment ("track") lines to distant points:
    (to verify).
- Modifier keys:
  - **Shift** is bound to **Sketch Coincident Constraint at Midpoint** in the
    shortcut table: holding Shift while hovering a curve snaps to its
    midpoint.
  - Holding **Ctrl** (Windows) or **Cmd** (macOS) while picking suppresses
    snapping and automatic constraints. There is no preference to
    switch automatic constraints off, and Shift does not suppress them.
- Display: glyphs are grey while geometry is being created;
  point-to-point coincidence leaves no glyph, point-on-curve shows the
  coincident glyph. Right-click a point > **Delete Coincident** removes
  an inferred coincidence.

---

## 3. Create tools

All Create tools are on the **Sketch** tab under **Create** and need an active
sketch (**Create Sketch**, or right-click a sketch > **Edit Sketch**).
Menu paths:

- **Create > Line**, **Create > Midpoint Line**
- **Create > Rectangle >** **2-Point Rectangle** / **3-Point Rectangle** /
  **Center Rectangle**
- **Create > Circle >** **Center Diameter Circle** / **2-Point Circle** /
  **3-Point Circle** / **2-Tangent Circle** / **3-Tangent Circle**
- **Create > Arc >** **3-Point Arc** / **Center Point Arc** / **Tangent Arc**
- **Create > Polygon >** **Circumscribed Polygon** / **Inscribed Polygon** /
  **Edge Polygon**
- **Create > Ellipse**
- **Create > Slot >** **Center To Center Slot** / **Overall Slot** /
  **Center Point Slot** / **Three Point Arc Slot** / **Center Point Arc Slot**
- **Create > Spline >** **Fit Point Spline** / **Control Point Spline**
- **Create > Conic Curve**, **Create > Point**, **Create > Text**,
  **Create > Mirror**, **Create > Circular Pattern**,
  **Create > Rectangular Pattern**
- **Create > Project/Include >** **Project**, **Intersect**,
  **Include 3D Geometry**, **Project To Surface**, **Intersection Curve**,
  **Spun Profile**, **Isoparametric Curve**
- **Create > Sketch Dimension**

Default keys among them: **L** Line, **R** 2-Point Rectangle, **C** Center
Diameter Circle, **P** Project, **D** Sketch Dimension; everything else is
reached from the menu, the toolbox (**S**) or the marking menu.

### 3.1 Line

| Item | Behaviour |
|------|-----------|
| Location | **Create > Line**, first tool of the Create panel; marking menu Sketch sub-ring |
| Key | **L** |
| Contextual Options | line types: a direct toggle **Polyline** / **Midpoint Line** (plain Line is labelled "Polyline" in the palette while the Create menu says **Line** (to verify)); Linetype **Construction** / **Centerline** |
| Inputs | length, then angle; Tab locks; typing 0° gives a horizontal line with a **Horizontal** constraint |
| Dimensions | a typed length becomes a length dimension; whether a typed angle becomes an angular dimension or an H/V/perpendicular constraint (to verify) |
| Angle reference | first segment from the sketch x axis; chained segments relative to the previous segment (90 = perpendicular) (to verify) |

Click sequence:

1. Pick the first end point.
2. Pick the next point, or type length and angle and then pick (or Enter).
3. Keep picking to add segments. Each segment starts at the previous end
   point, sharing that point.
4. Arc segment: pause over the current end point, then press and drag. A
   tangent arc to the previous segment follows the cursor; moving to the
   other side of the previous segment flips it; a radius can be typed.
   After the arc is placed, further picks make straight segments again.
   Whether there is a perpendicular (normal) arc variant: (to verify).
5. End the chain by picking its start point (closes the profile) or by
   clicking the **Check** icon; a double-click also ends the chain. The tool
   stays active for a new chain.
6. **Enter** ends the tool; **Esc** exits, keeping committed segments.

Automatic constraints: shared end points between consecutive segments (no
glyph); Horizontal/Vertical; Perpendicular at chained right
angles; coincident to snapped geometry; Tangent for drag arcs; Midpoint via
the triangle glyph or Shift.

Edge cases:

- Pressing and holding on the end point turns the next segment into an arc,
  so ordinary picks must be quick clicks.
- Starting a chain on an existing end point merges with it;
  starting on the interior of a curve gives a point-on-curve constraint
  without splitting the curve (to verify).
- Picking an existing point that is not the chain start: the points merge and
  the chain continues (to verify).
- Zero-length picks are ignored (to verify).

### 3.2 Midpoint Line

- **Create > Midpoint Line**, also reached by the palette toggle from Line; no
  default key.
- Steps: pick the midpoint; pick an end point, or type length and angle and
  pick; **Enter** ends the tool. No repeat step or chaining.
- Geometry: the second point is one end and the other end is mirrored through
  the midpoint, so with midpoint P and pick Q the line runs from 2P − Q to Q.
- Unknown: whether the typed length is the full or half length, whether a
  midpoint point and a **Midpoint** constraint are created, the angle
  reference, whether the tool stays active (to verify).

### 3.3 Rectangle

| Type | Picks | Inputs | Result |
|------|-------|--------|--------|
| **2-Point Rectangle** (key **R**) | first corner; opposite corner in any quadrant | two sizes (width and height) | 4 lines with shared corners, 2 **Horizontal** + 2 **Vertical**; no construction geometry; first corner on the origin plus both sizes typed gives a fully constrained rectangle |
| **3-Point Rectangle** | first corner; second corner (length and direction of the first side); third pick sets the width, the side follows the cursor | first distance, second distance | lines kept parallel in pairs with a **Perpendicular** at a corner instead of H/V; exact constraint count (to verify); for rectangles not aligned with X/Y |
| **Center Rectangle** | centre; corner | two sizes, full width and height (not halves) | 4 lines with H/V plus construction diagonals through the centre point; how the centre is tied to the diagonals (probably **Midpoint**) (to verify) |

- Contextual Options switches the type while any rectangle tool is active.
  A common flow is **R**, then picking Center or 3-Point in the palette.
- Typed sizes become dimensions; the tool stays active; **Enter** ends, **Esc**
  exits. A rectangle placed by two picks only is unconstrained
  in size and can be dragged by a side or a corner.
- A rectangle can take its direction from a selected construction axis.
  Which types support it, the palette control and the constraints it creates:
  (to verify). Working hypothesis: the sides become parallel/perpendicular to
  the picked axis instead of horizontal/vertical.
- Defining points: a 2-point rectangle takes two opposite corners; a 3-point
  rectangle takes the two base corners and a third point that sets the
  height; a center rectangle takes the centre and a corner.

### 3.4 Circle

| Type | Picks | Input | Result |
|------|-------|-------|--------|
| **Center Diameter Circle** (key **C**) | centre; then a pick, or a typed diameter and pick/Enter | **Diameter** | circle with a centre point; a typed value becomes a diameter dimension |
| **2-Point Circle** | the two ends of a diameter | diameter | centre at the midpoint; snapped picks make the circle pass through those points; no construction diameter line (to verify) |
| **3-Point Circle** | three points on the circumference | none | circle through the three picks; collinear picks create nothing (to verify) |
| **2-Tangent Circle** | two lines, then a pick or a typed radius and pick | **Radius** | circle tangent to both lines, tangency kept by constraints; lines only, not parallel; the cursor quadrant picks one of the four solutions (to verify) |
| **3-Tangent Circle** | three lines, picked one by one or by window selection | none | circle tangent to all three, tangency kept; no two lines parallel; which solution (inside the triangle formed by the lines) (to verify) |

- Contextual Options switches the type; the tool stays active; **Enter**
  ends. Pressing **C** again also starts another circle.
- Defining data: centre and radius; two points; three points; two lines, a
  radius and a hint point (2-Tangent); three lines and a hint point
  (3-Tangent). The hint point chooses among the solutions.

### 3.5 Arc

| Type | Picks | Input | Result |
|------|-------|-------|--------|
| **3-Point Arc** | start; end (a chord distance can be typed); a point on the arc | chord distance after the start; a radius at the third stage (to verify) | arc from start to end through the third pick. A **Tangent** glyph appears where the arc would be tangent to neighbouring geometry; picking there adds **Tangent**. Putting the third point on a special location (such as a centre) creates a constraint |
| **Center Point Arc** | centre; start point (sets the radius); end point or typed angle | angle; radius after the centre (to verify) | sweep follows the cursor around the centre (to verify); a positive sweep is counter-clockwise |
| **Tangent Arc** | start on the end of an existing curve (the tangency target); end point or typed radius | radius | **Tangent** and coincident at the start |

- Arcs are stored counter-clockwise; clockwise input swaps start and end. No
  default keys.

**DeuteriumCAD behaviour for the 3-Point Arc's Tangent glyph** (every rule below is
provisional, to verify):

- When the start or the end of the arc was picked on the end point of a
  line or an arc, exactly one circle through both ends leaves that end
  along the curve's tangent (continuing it, not doubling back over it)
  (to verify).
- While the third pick is on the stretch of that circle the arc would span
  (within the 8-point capture radius), the cursor lands on the circle and
  the **Tangent** glyph shows next to it; the pick adds a **Tangent**
  constraint between the curve and the arc, in the same undo step as the
  arc. The curve stays where it is (to verify).
- Geometry under the cursor (points, midpoints, curves) wins over the
  inference; it beats only the grid and point alignment. With both ends on
  curve ends the circle nearer to the cursor wins. **Ctrl** (**Cmd**)
  places the raw cursor without it, as for every inference (2.3), and a
  typed radius replaces it (the arc then follows the radius) (to verify).

### 3.6 Polygon

| Type | Picks | Inputs (Tab order) | Geometry |
|------|-------|--------------------|----------|
| **Circumscribed Polygon** | centre; size; drag to orient; pick | radius, then number of sides | the edge midpoints lie on the circle, so the radius is the apothem (half the across-flats size) |
| **Inscribed Polygon** | centre; vertex | radius, then number of sides | the vertices lie on the circle; radius = circumradius |
| **Edge Polygon** | first edge point; second point (length, Tab, angle, then Enter or pick); number of sides; pick the side of the edge | length, angle, sides | regular polygon built on that edge on the cursor's side |

- Default side count 6, minimum 3 (to verify).
- Result: N lines sharing their vertices, a centre point, and a single
  **Polygon** constraint that keeps the polygon regular (to verify). The
  Polygon constraint holds the centre point and the vertex points and needs
  closed, equal-length lines with equal angles; it is also available as a
  constraint command. Whether a construction circle is also created:
  (to verify). The rotation stays free until constrained.
- Defining data: centre, side count, angle, radius and inscribed or
  circumscribed (the angle places an edge centre or a corner); an edge
  polygon takes the edge's two points, the side count and the side.

### 3.7 Ellipse

- **Create > Ellipse**, a single type, no default key.
- Picks: centre; first axis point (length, Tab, angle, then Enter or pick); a
  point on the ellipse (type the other axis length and press Enter, or pick).
- Result: an ellipse, a centre point and major/minor axis lines; deleting an
  axis line detaches it from the ellipse. Whether the axis lines are
  construction geometry: (to verify).
- The first axis point defines the major axis; what the tool does when the
  second length is larger, and which dimensions typed values create (major
  and minor radius dimensions exist): (to verify).

### 3.8 Slot

The width is the diameter of the end arcs. The second pick of every
slot type takes a distance and (except for arc slots) an angle via Tab.

| Type | Picks | Inputs |
|------|-------|--------|
| **Center To Center Slot** | centre of end arc 1; centre of end arc 2; width (pick a point on a straight side or type) | distance, Tab, angle; width |
| **Overall Slot** | slot end 1; slot end 2 (overall length); width | distance, Tab, angle; width |
| **Center Point Slot** | slot centre; one end-arc centre (the other is mirrored); width | distance, Tab, angle; width |
| **Three Point Arc Slot** | end centre 1; end centre 2; a point on the arc through the centres (or its radius); width | distance; radius; width |
| **Center Point Arc Slot** | centre of the centre arc; first end centre; second end centre (sweep angle); width | distance; angle; width |

- Result: a straight slot is 2 lines + 2 end arcs; an arc slot is 2
  concentric arcs + 2 end arcs. Expected extras: the end-arc
  centre points, a construction centre line (or centre arc) joining the
  centres, tangency at the four joints, equal end arcs, concentric arcs for
  arc slots, dimensions for typed values (to verify). There is no slot
  object: a slot is plain geometry held by constraints.
- Contextual Options lists all slot types while a slot tool is active.

### 3.9 Spline

**Create > Spline > Fit Point Spline** and **Create > Spline > Control Point
Spline** (also called a CV spline). Either kind can be open or closed and
normal or construction. No default key; **Fit Point Spline** is on the
marking menu's Sketch sub-ring.

**Fit Point Spline**:

1. Pick the first end point.
2. Pick further points; the curve passes through every picked point.
3. Finish the spline either by picking its start point again (a closed,
   periodic spline that bounds a profile) or by clicking the **Check** icon
   (open spline).
4. Optionally draw another spline.
5. **Enter** ends the tool.

- Whether double-click or Esc also finishes: (to verify); Esc
  before finishing deletes the spline being drawn.
- Starting tangent to existing geometry: press on the end point of a line, arc
  or spline and drag away to start the spline; a **Tangent** constraint
  appears when the spline is finished.
- A spline closed by the tool is periodic. An open spline whose end points
  were merely made coincident is not periodic and can have a kink at the
  joint.

**Control Point Spline**:

1. Optionally choose **Spline Degree** in the palette: **Degree 5** (default,
   recommended for general modelling) or **Degree 3** (recommended for the
   sculpt environment; fewer points, G2 throughout).
2. Pick the first end point.
3. Pick further points; they form the control frame.
4. Click the **Check** icon to finish; optionally draw another.
5. **Enter** ends the tool.

- The curve passes through the first and last control points only; pulling a
  point away increases tension. Control point splines have no tangent or
  curvature handles. Whether picking the start point closes the spline:
  (to verify).
- Creation offers degree 3 or 5 only, although a spline's degree can be
  anything from 1 to 9.

**Editing**:

- Selecting a spline shows its handles; drag a handle's ends to change the
  shape.
- Right-click a spline: **Open/Close Spline Curve** and **Insert Spline Fit
  Point** (fit point splines), **Insert Spline Control Point** (control point
  splines; the shape does not change, the frame is recomputed),
  **Toggle Curvature Display** with **Setup Curvature Display** (**Density**,
  **Scale**).
- Right-click a fit point's handle: **Activate Curvature Handle** /
  **Deactivate Curvature Handle**.
- A tangent handle is a sketch **line** and a curvature handle a sketch
  **arc**; deleting that entity deactivates the handle. Handles
  can therefore be constrained and dimensioned like other geometry (for
  example a horizontal tangent handle).
- Activating a curvature handle activates the fit point's tangent handle as
  well. The arc acts as the osculating circle (curvature = 1 / radius,
  bending towards the centre) (to verify).
- Tangent handles are symmetric about their fit point: both ends move
  together. The handle's length changes the shape (a longer handle keeps the
  curve along the tangent for longer); handles keep their length and angle
  after a parameter change instead of reverting to the default. The exact
  weighting: (to verify).
- Palette **Change Spline Degree** on a selected control point spline: raising
  the degree adds control points; lowering removes points and can change the
  shape. Which degrees it offers: (to verify); creation offers **Degree 3**
  and **Degree 5**, and the degree of an existing spline can be changed.
  Raising keeps the shape exactly (exact degree elevation is the standard
  operation and the one that "adds control points") (to verify). Access from
  the right-click menu: (to verify).
- While **Move/Copy** is active, clicking a spline point shows or hides that
  spline's manipulator handles.
- **Curvature** (G2) constraints join a spline to another curve (5.3).
- Converting a fit point spline to a control point spline or back is an
  extension (below). The related base operation builds a fit point spline
  whose fit points reproduce a given curve exactly.
- Trim, Extend, Break and split work on both spline kinds; a spline trim
  deletes the original and makes new splines (see 4.3). The shape of
  an extension (natural, tangent or curvature continuous): (to verify).

**DeuteriumCAD behaviour for the open points above** (decisions):

- **Change Spline Degree** (`sketch.spline_degree`, palette rows Degree 3 /
  Degree 5 while a control point spline is selected, and a Change Spline
  Degree submenu in the right-click menu): raising is exact degree
  elevation (each knot gains multiplicity, so the control polygon gains
  points and the curve is unchanged within 1e-9); lowering keeps the end
  points and fits the interior control points by least squares on a knot
  vector with the multiplicities lowered (at least one each), so the
  polygon loses points; a spline whose degree was raised comes back
  exactly. The curve's end points keep their point entities and
  constraints; other control points are new points.
- **Convert** (`sketch.spline_convert`, right-click **Convert to Control
  Point Spline** / **Convert to Fit Point Spline**, an extension):
  fit to control is exact (the control points and knots of the
  interpolating curve; tangent and curvature handles and tangent
  constraints go, since control point splines have none); control to fit
  puts one fit point on the curve per control point (at the Greville
  parameters) and adds fit points from the curve until the fit point
  spline follows it within a ten-thousandth of its size. A closed control
  point spline has a corner where it closes and becomes a smooth closed fit
  point spline.
- **Handle length** weights the tangent: the derivative at the fit point is
  the natural speed (the chord length) times the handle length over a fifth
  of the chord length, so the default handle (a fifth of the chord) keeps
  the shape the spline had without a weight, and a handle twice as long
  doubles the tangent's magnitude.
- **Curvature handle** (`sketch.spline_curvature_handle`, right-click
  **Activate/Deactivate Curvature Handle** on a fit point or on one of its
  handles): a construction arc that ends on the fit point and is held
  tangent to the point's tangent handle (activated with it); the curve's
  curvature at the point is one over the arc's radius, bending towards the
  arc's centre (a second derivative along the normal, no tangential
  acceleration). It starts with the curve's own curvature there, so
  activating it barely changes the shape. Deactivating the tangent handle,
  deleting the arc or deleting the spline removes it.
- Curvature comb: palette **Curvature Comb** or right-click **Toggle Curvature
  Display**; the Design workspace also has **Inspect > Curvature Comb
  Analysis**.

### 3.10 Conic Curve

1. **Create > Conic Curve**.
2. Pick the first end point.
3. Pick the second end point.
4. Pick the vertex (the apex where the end tangents meet).
5. Set the shape by dragging the **Rho** manipulator or typing a Rho value.
6. **Enter** ends the tool.

- Rho must satisfy 0 < Rho < 1 and can be changed after creation.
  Rho < 0.5 gives an elliptical arc, 0.5 a parabola, > 0.5 a hyperbola (the
  standard conic convention).
- Result: the conic plus start, end and apex sketch points. Dashed guide
  lines run from each end point to the vertex; they serve for tangency
  constraints. Whether the guides are real construction
  lines, the default Rho, and whether Rho appears as a dimension or parameter:
  (to verify).
- Conics support trim, extend, split and break like other curves.
  DeuteriumCAD: a piece of a conic is again a conic on the same curve (its apex
  where the piece's end tangents meet, its own rho), an extension runs on
  along the same conic, and the guides follow the pieces (a piece that keeps
  an original end keeps that guide with its constraints).

### 3.11 Point

- **Create > Point**; pick to place, keep picking for more points, **Enter**
  ends the tool.
- Points snap to the grid and to geometry; a point picked on a curve or
  point gets a coincident constraint.
- Points do not bound profiles (they count as construction geometry). They
  locate holes (the Hole feature can place one hole per sketch point),
  construction planes and axes.
- Palette **Show Points** toggles their display; unconnected points are always
  shown.

### 3.12 Text

**Create > Text** opens the **Text** dialog; **Type** is **Text** or
**Text On Path** (there is no separate fit type; **Fit to Path** is a
checkbox).

- **Text**: pick one corner of the text frame, then the opposite corner.
  Rotate the frame with its rotation manipulator or by angle; pick a snap point
  of the frame to move the rotation pivot.
- **Text On Path**: pick a sketch curve as the **Path** (scripts can also use
  a model edge).

Dialog fields in order:

| Field | Values |
|-------|--------|
| **Text** | one or more lines; text in single quotes, joinable with text parameters, e.g. `'Example Text'+ExistingTextParameter1` |
| **Path** | Text On Path only |
| **Font** | single-line fonts (names ending in SHX) are listed first |
| **Typeface** | **Bold**, **Italic** (no underline) |
| **Height** | in design units |
| **Character Spacing** | percentage added to the font's spacing, default **0%** |
| **Placement** | **Above** / **Below** the path (Text On Path only) |
| **Fit to Path** | spreads the text over the whole path (Text On Path only) |
| **Flip** | **Horizontal**, **Vertical** (both allowed) |
| **Alignment** | **Align Left** / **Align Center** / **Align Right**; for Text also **Align Top** / **Align Middle** / **Align Bottom** |
| **OK** | creates the text |

- Default font and height: (to verify).
- Creating text adds two model parameters (the text and its height).
- The four frame lines of a Text-type text can be dimensioned and constrained
  to control size, position and angle. Text on a path follows the path
  when it changes.
- Text regions can be picked as Extrude profiles and as input to **Emboss**;
  single-line (SHX) fonts extrude only as surfaces; Latin fonts are
  recommended for Emboss, Extrude and Explode.
- Editing: double-click the text or right-click **Edit Text**.
- Picking: the text is picked by its glyphs: hovering a glyph highlights the
  whole text, a click selects it as one object (with the frame), a
  double-click edits it, a right-click offers **Edit Text** and **Explode
  Text**, **Delete** deletes the text and its frame.
- Copying: a text copies with its frame (or the path it is set on): **Copy**
  / **Paste**, **Move/Copy** with **Create Copy**, **Mirror** and the
  patterns make a text bound to the copied frame, which can be edited and
  dimensioned on its own. Each copy has its own height parameter
  (creating text adds the parameters; the copy is a new text) (to verify).
- **Bold** and **Italic** are toggles of the **Typeface** row that apply to
  any font; bold thickens the strokes by a small fraction of the height.
  The kind of emboldening applied when a font has no bold face: (to verify).
- **Font** lists the fonts installed on the machine; a document that names a
  font the machine does not have is shown in a fallback font with a warning
  and keeps the name.
- **Explode Text** (right-click) turns the text into ordinary sketch curves.
  Its parameters are deleted: both if nothing references the text parameter,
  otherwise only the height parameter.
- Text parameters can be used in sketch text, several texts can sit on one
  path, and text curves follow the glyph outlines closely. Text is placed by
  its frame, not by a single pick with an angle field.

### 3.13 Mirror

1. **Create > Mirror** opens the **Mirror** dialog.
2. Select the sketch geometry (the field is labelled **Objects**).
3. Click **Mirror Line** in the dialog and select a line: a normal or
   construction sketch line, not a curve.
4. Click **OK**.

- Result: mirrored copies, each tied to its original by a **Symmetry**
  constraint about the mirror line. Only sketch points and curves are
  mirrored.
- From scripts the mirror also accepts a linear model edge or construction
  axis (projected into the sketch) and a planar face or construction plane
  (intersected with the sketch plane); whether the dialog accepts those:
  (to verify).
- A lone valid centerline is pre-picked as the mirror line.
- Geometry touching the mirror line: shared points are expected to merge
  (to verify).

### 3.14 Circular Pattern

1. **Create > Circular Pattern** opens the **Circular Pattern** dialog.
2. Select the geometry.
3. Select the **Center Point**.
4. Set **Angular Spacing**: **Full** (evenly over 360°), **Angle** (evenly over
   **Total Angle** in one direction) or **Symmetric** (evenly over **Total
   Angle** on both sides of the original).
5. Set **Quantity** (manipulator or value).
6. Click **OK**.

- The spacing choice may be labelled **Type**, as in the solid pattern
  (to verify).
- Edit: double-click the **Circular Pattern** glyph at the pattern centre to
  reopen the dialog; the patterned geometry can be changed while editing.
- Suppress: clear the checkbox of an instance on the canvas to suppress it;
  clearing **Suppress** restores all instances and hides the checkboxes.
- Model: a circular pattern constraint holding the entities, the centre
  point, the created copies, **Quantity** and **Total Angle** as model
  parameters, a symmetric flag and per-instance suppression. The copies are
  driven by this one pattern constraint rather than by individual
  constraints. Quantity counts the original. A negative angle reverses the
  direction; a flip button in the dialog: (to verify).

### 3.15 Rectangular Pattern

1. **Create > Rectangular Pattern** opens the **Rectangular Pattern** dialog.
2. Select the geometry.
3. Optionally select sketch lines to define one or both **Directions**.
4. Set **Distance Type**: **Extent** (copies spread over the total
   **Distance**) or **Spacing** (each copy **Distance** from the next).
5. For each direction set **Quantity**, **Distance** and **Direction Type**:
   **One Direction** or **Symmetric** (copies on both sides).
6. Click **OK**.

- Edit: double-click the **Rectangular Pattern** glyph next to the original;
  per-instance suppression works as in the circular pattern.
- Model: a rectangular pattern constraint. Without a picked direction,
  direction one is the sketch x axis and direction two is perpendicular to
  direction one. Quantities and distances are model parameters; a quantity
  of 1 is valid; the original cannot be suppressed.

### 3.16 Project / Include

Submenu: **Project**, **Intersect**, **Include 3D Geometry**, **Project To
Surface**, **Intersection Curve**, **Spun Profile**, **Isoparametric Curve**;
exact order (to verify). There is no separate "Project Cut Edges" command:
Intersect with a body does that job.

**Project** (key **P**):

- **Project** dialog: **Geometry** selection; **Selection Filter**:
  **Specified Entities** (faces, edges, points) or **Bodies** (the body's
  silhouette); **Projection Link** checkbox (checked = associative, the sketch
  updates when the source changes); **OK** or Enter. Projection Link is
  checked by default (to verify).
- Accepted sources: curves and points of other sketches, bodies
  (silhouette), edges, faces (all their edges), vertices, construction axes and
  points, construction planes perpendicular to the sketch (projected as a
  line).
- Result: purple projected geometry, locked by default. It can be
  referenced by constraints and dimensions but is not driven by them.
  The **Bodies** filter yields closed profiles ready to extrude.
- Break the link: right-click projected geometry > **Break Link**; the change
  is one-way, and linked geometry is not user-editable.
- Palette **Show Projected Geometries** hides projected geometry without
  deleting it. Automatic projection: 1.1 (face edges) and 9.2
  (preferences).

**Lost projections**: when a source disappears, a yellow warning appears
on the sketch in the timeline and the affected geometry is highlighted orange
or yellow. Right-click the sketch in the timeline > **Manage Lost
Projections** opens a dialog listing the lost items. For each, choose an
**Operation**: **Re-Link** (pick a new body, face, edge or point; a face for
isoparametric curves), **Break Link** (keep the geometry in place,
non-associative) or **Delete Geometry**. **Options** has **Delete All**,
**Break Link All** and a **Fade Other Geometry** checkbox. **OK** applies.

**Intersect**: creates curves where the selected objects cross the
sketch plane. Dialog: **Geometry**; **Selection Filter**: **Specified
entities** (faces, edges) or **Bodies** (the section through the whole body);
**OK** or Enter. Nothing is created if nothing crosses the plane. Whether the
result is linked: (to verify).

**Include 3D Geometry**: brings faces (their edges), edges and points
into the active sketch as 3D geometry at their real position, without
flattening them onto the sketch plane. The result is linked.

**Project To Surface**: select the faces (**Faces**), then the curves
(**Curves**: sketch geometry, edges, vertices, work points); **Project Type**:
**Closest Point** or **Along Vector** (direction from a linear edge, a face
normal, a sketch line or a construction line); **OK** or Enter. The result is
3D curves on the faces; a new sketch is recommended to hold them. A
Projection Link option: (to verify).

**Intersection Curve**: select a sketch **Curve**, then the faces,
surfaces, work planes or 2D sketch curves to intersect with; **OK** or Enter.
The result cannot live in the same sketch as the picked curve.

**Spun Profile**: dialog with **Selection Filter** (Specified Entities /
Bodies), the entities, **Projection Link**, the axis, **Project Axis**,
**Tolerance**, **Flip**, then **OK** or Enter. The result is purple projected
geometry showing the silhouette spun about the axis (used for turning).

**Isoparametric Curve**: select a face; select a point on it; choose **U**,
**V** or **Both**; choose **Single** (proportional or physical distance) or
**Distributed** (by quantity); set the distance or quantity; **Projection
Link** is on by default; **OK** or Enter. Linked curves follow surface
changes; lost ones can be re-linked in Manage Lost Projections.

### 3.17 Other Create entries

- **Sketch Dimension**: section 6.
- **Fit Curve to Mesh Section** is a sketch command too; its menu location:
  (to verify).
- Offset, Fillet, Trim, Extend, Break, Sketch Scale and Move/Copy are in the
  **Modify** panel, not Create (section 4).

---

## 4. Modify tools

Location: **Sketch** tab > **Modify**, available only in an active sketch.

| Tool | Key | Ends with |
|------|-----|-----------|
| **Fillet** | none (**F** is the model **Fillet**; whether F opens the sketch fillet inside a sketch: (to verify)) | Enter |
| **Chamfer** > **Equal Distance Chamfer** / **Distance And Angle Chamfer** / **Two Distance Chamfer** | none | Enter |
| **Trim** | **T** | Enter |
| **Extend** | none | Enter |
| **Break** | none | Enter |
| **Sketch Scale** (menu entry **Modify > Scale**) | none | **OK** or Enter |
| **Offset** | **O** | **OK** |
| **Blend Curve** (**Tangent Blend Curve (G1)**, **Curvature Blend Curve (G2)**) | none | (to verify) |
| **Move/Copy** | **M** | **OK** |
| **Change Parameters** | none | dialog |

- Mirror, Circular Pattern and Rectangular Pattern are in **Create**
  (3.13–3.15). There are no separate rotate or flip tools; rotation is
  **Move/Copy > Rotate**. There is no Stretch tool either: Move/Copy and
  dragging stretch the curves connected to what moves.
- Repeating tools (Trim, Extend, Break, Fillet, Chamfer) stay active until
  **Enter**; **Esc** also ends them. Dialog tools (Offset,
  Scale, Move/Copy) end with **OK**.
- Valid picks highlight on hover for every tool.
- The 3D-sketch tool list contains no Modify tools.
- Note for the DeuteriumCAD checklist: sketch chamfers are part of the target
  behaviour (4.2).

### 4.1 Fillet

Steps:

1. **Modify > Fillet**.
2. Pause over the first object and pick it.
3. Pause over the second object (a preview appears) and pick it.
4. Drag the radius manipulator or type a radius.
5. **Enter** ends the tool.

- Valid inputs: two intersecting lines; a vertex where two lines meet; two
  parallel lines; an intersecting line and arc; two intersecting arcs.
- The initial preview radius is proportional to the smaller of the two
  objects; there is no fixed default.
- Geometry: a tangent arc is inserted and both curves are trimmed (or
  extended) to the tangent points. A fillet needs open curves (no
  circles or ellipses); a point near one end of each curve picks the corner
  quadrant.
- Constraints: a **radius dimension**; **Tangent** on each side and
  coincident joints. Constraints and dimensions attached to the
  removed corner vertex are deleted (to verify).
- Several fillets in one run (shared radius, **Equal** constraints, a single
  dimension?) and the radius rule for parallel lines: (to verify).

### 4.2 Chamfer

**Modify > Chamfer >** **Equal Distance Chamfer**, **Distance And Angle
Chamfer**, **Two Distance Chamfer**; Contextual Options switches between them
while one is active.

- Picks: a vertex, or two lines that intersect, share an end point or meet
  at an extended intersection. Only lines and vertices are valid; they
  highlight on hover. The initial distance is proportional to the smaller
  object.

| Type | Steps | Dimensions created |
|------|-------|-------------------|
| **Equal Distance Chamfer** | pick a vertex (preview at once) or two lines; drag the distance handle or type; Enter | two distances, the second driven by the first so they stay equal |
| **Distance And Angle Chamfer** | same picks; distance, then angle; Enter | one distance along the **first** line from the corner and one angle measured from the first line |
| **Two Distance Chamfer** | same picks; first distance (the first handle move adjusts both), then the second; Enter | two independent distances |

- The part of each line beyond the chamfer is trimmed away.

### 4.3 Trim

Steps:

1. **Modify > Trim** (key **T**).
2. Hover over geometry to preview the trim.
3. Pick to trim back to the next intersection; keep picking to trim more.
4. **Enter** ends the tool.

- **Drag-trim**: press and drag so the cursor path touches several segments;
  every touched segment is trimmed.
- No intersections: the whole curve is deleted.
- Rule: the span nearest the pick is removed, bounded by the nearest
  intersections with other geometry of the active sketch on either side, or
  by the curve end. Whether an intersection with the *extension* of another
  curve (a "nearest extended intersection") can bound a trim: (to verify).
- The span to be removed previews in **red**.
- Cutting geometry: any other geometry of the active sketch, including
  construction and projected curves. Projected curves are linked
  and not editable; trimming one presumably needs Break Link first
  (to verify).

Result identity (matters for persistent naming):

| Case | Result |
|------|--------|
| End span of an open line or arc | the original entity is shortened and kept |
| Middle span of an open line or arc | the original is deleted; two new entities |
| Closed curve (circle, ellipse) | the original is deleted; a new open curve (arc) |
| Any spline trim | the original is deleted; new spline(s) |
| No intersections | the original is deleted; nothing remains |

- Constraints are created by default: each new end point gets a
  point-on-curve coincidence with the cutting curve.
- Splines and conics: DeuteriumCAD keeps the original entity for the piece that
  holds the start (as for lines and arcs) instead of deleting it. A control
  point spline piece is the exact part of the curve (knot insertion; its
  degree stays), a conic piece a conic on the same curve. A fit point spline
  piece keeps the fit points on it (with their handles, whose lengths scale
  with the piece so the weights stay) and gains one at each cut, plus fit
  points from the curve where the re-fitted curve would stray by more than
  a ten-thousandth of the size. A closed spline cut at two or more places
  becomes one open spline. Self-intersections of a spline do not cut it.
  After a middle trim the two pieces keep collinear (lines) or
  concentric/equal (arcs) relations (to verify). Constraints and dimensions
  on the removed span or its end point are deleted (to verify).

### 4.4 Extend

Steps: **Modify > Extend**; hover to preview the added segment; pick to
extend to the next intersection; keep picking; **Enter** ends the tool.

- No intersection in the extension direction: nothing happens.
- The end nearest the pick is extended.
- Results: normally the curve is lengthened in place; if the
  extension joins it to another curve, both are deleted and one merged curve is
  created; an arc extended into a full circle is replaced by a circle.
- Preview colour red. The new end point becomes coincident
  with the target curve. Drag-extend: (to verify). Fit point and control
  point splines can both be extended.
- DeuteriumCAD extends a spline along the polynomial of its end span (the
  natural extension: curvature and its derivatives run on without a jump;
  a control point spline keeps its number of control points), a fit point
  spline by a new end fit point there (the old end becomes an interior fit
  point), and a conic along the same conic, as far as the conic stays one
  arc. A closed spline has no end to extend.

### 4.5 Break

Steps: **Modify > Break**; hover to preview the break points; pick to
break; keep picking; **Enter** ends the tool.

- The picked curve is split at the intersection(s) with other sketch geometry
  nearest the pick, giving two or three pieces; the picked span becomes its
  own curve. Break never splits at the pick location itself. With no
  intersections nothing happens.
- Constraints are created between the new pieces; their types
  (shared end points, collinear, concentric/equal): (to verify).
- A circle crossed twice is split into two arcs.
- Splitting at an arbitrary point is a separate split operation.
- DeuteriumCAD's Break splits at the pick (the split operation), for splines and
  conics too: the pieces reproduce the curve (exactly for control point
  splines and conics) and are joined by a Coincident constraint; a closed
  spline takes two points like a circle (the second defaults to halfway
  round).

### 4.6 Sketch Scale

Steps: **Modify > Scale**; pick the geometry (add more if needed); pick
the point to scale from; type a scale factor or drag the canvas manipulator;
**OK** or Enter.

- Field labels **Entities**, **Point**, **Scale Factor** (default 1):
  (to verify).
- Scaling takes the entities, a reference point and a factor, and scales
  points and curves uniformly.
- Effect on existing dimensions (scaled, deleted, or blocking the scale):
  (to verify).

### 4.7 Offset

Steps:

1. **Modify > Offset** (key **O**) opens the **Offset** dialog.
2. Pick a sketch curve, a chain of connected curves, or a sketch profile.
3. Choose **Direction**: **One Side** (one **Distance**), **Two Sides**
   (**Distance 1** and **Distance 2**) or **Symmetric** (one **Distance** on
   both sides).
4. Click **OK**.

- Result: offset curves, offset distance dimension(s) and an offset
  constraint; the offset glyph shows on both the original and the offset.
- Deleting the offset glyph removes the association; deleting only the
  dimension keeps the association but frees the distance; right-click the
  glyph > **Add Offset Dimension** puts it back.
- **Match Topology** limits the distance so the offset keeps the parent's
  topology; with it on, offsetting line-arc-line inward by more than the arc
  radius fails instead of collapsing the arc.
- An ellipse picked near an axis offsets to an ellipse (exact distance only at
  the axes); picked elsewhere it offsets to an oval at constant distance.
- An existing offset can be offset again; **Two Sides** works with linked or
  unlinked dimensions; edits that would change a child's topology are
  refused. The dialog may also show **Chain Selection**, **Link Dimensions**
  and an **Offset position** field (to verify).
- Direction: positive offsets go to the right of the curve flow; closed
  curves run counter-clockwise, so positive is outward. How the dialog
  chooses the side (cursor side, arrow drag, negative value or flip):
  (to verify). Whether corner gaps close with sharp extensions or arcs:
  (to verify).
- Model: the dimension is an offset-curves dimension (parameter, driving
  flag); the offset constraint lists parent and child curves, the distance
  and whether topology is matched.

### 4.8 Blend Curve

Steps: **Modify > Blend Curve**; in the palette choose **Tangent Blend
Curve (G1)** or **Curvature Blend Curve (G2)**; pick the first curve or edge;
pick the second near the end to blend to (a preview shows); picking a selected
curve again deselects it.

- The blend joins the two curves with the chosen continuity (tangent or
  curvature constraint) at both joints. Whether the source curves are
  trimmed: (to verify).
- The end of each curve that is joined is the end nearer to where the curve
  was picked (to verify); the result is a spline that the joint constraints
  hold to the curves when they move (to verify).
- Which curves can be blended (fit point or control point splines, conics,
  model edges): (to verify).

### 4.9 Move/Copy and copy/paste

- **Modify > Move/Copy** (key **M**, also right-click a selection >
  **Move/Copy**) moves the selected sketch geometry; moving it off the sketch
  plane makes the sketch 3D. Inside a sketch the move belongs to the
  sketch; no timeline Move feature is created.
- The **Move/Copy** dialog is shared with the Design workspace:
  **Move Object** (**Components** / **Bodies** / **Faces** / **Sketch
  Objects**), **Selection**, **Move Type**, **Set Pivot**, **Create Copy**
  (tick it before adjusting).

| Move Type | Fields |
|-----------|--------------|
| **Free Move** | **X/Y/Z Distance**, **X/Y/Z Angle** |
| **Translate** | **Direction**: **Component XYZ** / **Design XYZ** (X/Y/Z Distance) or **Pick Direction** (an edge or axis plus **Distance**) |
| **Rotate** | **Axis**, **Angle** |
| **Point to Point** | **Origin Point**, **Target Point** |
| **Point to Position** | **Coordinate Space** (**Component** / **Design**), **Position X/Y/Z**, **Reset Position** |

- Constraints: a scripted move respects constraints that would prevent the
  motion; how the dialog handles such a conflict (drops the constraint,
  refuses, or snaps back): (to verify). Copying (by command or by
  copy/paste) carries the geometric constraints and dimensions along where
  they survive the transform and drops the rest, for example a horizontal
  dimension under a rotation. Whether **Create Copy** behaves the same:
  (to verify).
- Copy/paste steps: 1.5. Right-click > **Copy** / **Ctrl+C** copies the
  selected sketch geometry; **Ctrl+X** and right-click > **Cut** are the
  matching shortcut and menu entry. Pasting needs an
  active target sketch, which may be another sketch than the source;
  the copies keep their internal constraints and dimensions (see above).
  Pasting a body or component in the browser opens Move/Copy for the pasted
  object (`solid-modify-construct.md` 1.13); whether pasting sketch
  geometry opens it as well, and where the geometry lands (in place, or at
  the cursor): (to verify). DeuteriumCAD pastes in place or beside the source
  (menu: at the click) and starts Move/Copy on the pasted geometry.

### 4.10 Change Parameters

- Opens the **Parameters** dialog (Σ icon). Every dimension creates a
  model parameter automatically (**d1**, **d2**, …).
- Typing `Width=50` in a dimension's value box creates a user parameter named
  Width and adds it to **Favorites**. Dialog columns: (to verify) (see
  `docs/expressions.md` and the parameters dialog in DeuteriumCAD).

### 4.11 Delete

- **Del** deletes the selection. Deleting a curve also deletes the
  constraints and dimensions attached to it.
- Some entities cannot be deleted because others depend on them. What
  happens to curves when their shared end point is deleted, and whether the
  projected origin point can be deleted: (to verify).
- Right-click a point > **Delete Coincident** removes a point-to-point
  coincidence and lets the points separate.
- Undo/Redo: **Ctrl+Z** / **Ctrl+Y** on Windows, **Cmd+Z** /
  **Cmd+Shift+Z** on macOS. Whether each pick inside a repeating tool
  (Trim, Break, …) is its own undo step: (to verify).

---

## 5. Constraints

### 5.1 Inventory

- Twelve constraint tools, in this order: **Horizontal/Vertical**,
  **Coincident**, **Tangent**, **Equal**, **Parallel**, **Perpendicular**,
  **Fix/UnFix**, **Midpoint**, **Concentric**, **Collinear**, **Symmetry**,
  **Curvature** (ordered by frequency of use) (to verify).
- **Curvature** is the G2 constraint, also known as **Smooth**.
- **AutoConstrain** and **AutoConstrain From Datum** are in the same panel
  (or in an **Automate** panel, 1.4) (5.7).
- **Fix/UnFix** is not a constraint object: it sets the entity's fixed flag.
- Constraint types created by tools rather than by panel buttons: **Polygon**
  (Polygon tool), **Offset** (Offset), **Circular Pattern** and **Rectangular
  Pattern** (sketch patterns), and the 3D ones coincident-to-surface,
  line-on-planar-surface, line-parallel-to-planar-surface,
  perpendicular-to-surface. Horizontal and vertical exist for lines and
  for point pairs.
- There are no default keyboard shortcuts for constraints.
- Constraint tools exist only on the Sketch tab while a sketch is active.

### 5.2 Interaction common to all constraint tools

- **Tool first**: start the tool; its icon follows the cursor; pick the
  geometry. The geometry snaps to satisfy the constraint and a constraint
  badge appears next to it. The tool stays active for more picks until
  **Esc**.
- **Selection first**: with geometry selected, the right-click menu narrows to
  the constraints that apply to that selection.
- **Which entity moves**: for Equal, two-point Horizontal/Vertical and
  Concentric the first pick is the reference and later picks move. For the
  other constraints the same rule is assumed: the later pick moves unless it
  is itself constrained (to verify).

### 5.3 Rules per constraint

| Constraint | Picks, in order | What changes | Notes |
|------------|-----------------|--------------|-------|
| **Horizontal/Vertical** | one line, or two points | a line becomes horizontal or vertical, whichever is closer to its current direction; with two points the second lines up with the first | reversing the pick order reverses which point moves |
| **Coincident** | two points, or a point and a curve | (to verify) | point-to-point: no badge; point-on-curve: coincident badge |
| **Tangent** | a curve and another curve or line that touch without crossing | (to verify) | |
| **Equal** | the reference first, then any number of lines (lengths) or arcs/circles (radii) | each later pick takes the reference's size | |
| **Parallel** | two lines | (to verify) | |
| **Perpendicular** | two objects (a line and a curve) | (to verify) | |
| **Fix/UnFix** | any geometry | size and position locked, geometry turns green; apply again to unfix | |
| **Midpoint** | a point, then a line or arc | the point goes to the midpoint (moving side to verify) | triangle glyph |
| **Concentric** | two or more circles, arcs or ellipses | later centres move to the first | |
| **Collinear** | two or more lines | (to verify) | |
| **Symmetry** | the entities (two or more objects), then the line of symmetry | the entities mirror across the line | |
| **Curvature** | a spline, then a connected curve (spline–spline or spline–curve) | G2 continuity at the joint | one entity must be a spline |

### 5.4 Constraint display

- Constraint badges (glyphs) are drawn next to the constrained geometry;
  palette **Show Constraints** turns them on or off. Turning them off
  makes dimensions easier to read.
- Coincident display: free curve ends are white dots; point-to-point
  coincidence shows neither dot nor badge; point-on-curve coincidence shows the
  coincident badge; spline interior fit points are grey; a black dot marks a
  point where two or more constrained entities meet.
- Remove a point-to-point coincidence: right-click the point > **Delete
  Coincident**.
- Select a badge and press **Del** to delete the constraint.
  Hovering a badge highlights the geometry it ties together. The
  badge's own right-click menu and a mode that shows only the selected
  entity's badges: (to verify).
- Selection filter **Sketch Geometry Constraint** decides whether badges can
  be picked.

### 5.5 Automatic constraints

See 2.3 (inference while drawing) and the per-tool sections for the
constraints each tool creates.

### 5.6 Constraint state and over-constraint

- Colours: 1.9. Each entity is coloured by its own state. Constrained
  geometry cannot be dragged.
- The colours stand in for a degree-of-freedom count or DOF arrows:
  dragging finds what is still free, and a text command reports the count
  (1.9).
- Over-constraining **dimension**: a warning appears, and confirming creates
  a driven dimension instead. Exact dialog text: (to verify).
- Over-constraining **geometric constraint**: it is not applied and a warning
  appears (to verify); exact text (to verify).
- Turning a driven dimension back to driving fails if that would
  over-constrain the sketch.
- Solve speed on large sketches (a few thousand constrained curves, such as
  imported drawings after AutoConstrain) decides whether they stay easy to
  drag (to verify). DeuteriumCAD's targets are its own (10.6, SLV-01 to SLV-04,
  tests `slv_01_*` to `slv_04_*` in
  `crates/cad-sketch/src/solver/perf_tests.rs`).

### 5.7 AutoConstrain

- **Sketch > Constraints > AutoConstrain** (or **Sketch > Automate >
  AutoConstrain**, 1.4) opens the **AutoConstrain** dialog and generates
  results; the first **Result** tile is selected and its suggested
  constraints and dimensions are drawn in purple on the canvas.
- Controls: a slider from **Reduce Constraints** to **Add Constraints**;
  **Modify Geometry** with a **Tolerance** slider and custom settings;
  **Generate more** (adds two results); **Start Over** (regenerate after
  editing dimensions on the canvas); deleting a suggestion enables **Refresh**
  on its tile; tile menu **More** > **Set datum** (pick a point to re-base the
  dimensions); **OK** applies.
- Each tile shows its constraint and dimension counts and a status of
  **Fully Constrained** (lock) or **Partially Constrained** (open lock).
- The tool is AI-based; its results are to be checked before use. Companion
  command **AutoConstrain From Datum**.
- **Finish with AutoConstrain**: 1.5.

---

## 6. Dimensions

### 6.1 Sketch Dimension flow

- **Sketch > Create > Sketch Dimension**, the Create dropdown, the marking
  menu's Sketch sub-ring, or key **D**.
- Flow:
  1. Pick the geometry (one or two entities, 6.2). After the first pick the
     preview shows the single-entity dimension; picking a second entity
     switches to a two-entity dimension.
  2. Move the cursor: the position chooses the orientation or the angle
     quadrant (6.3).
  3. Pick empty canvas to place the dimension.
  4. A value box opens, pre-filled with the measured value. Type a number, an
     expression, or click another dimension to use its parameter, then press
     **Enter**. (The box opens after the placement pick.)
- The tool stays active for further dimensions; **Esc** or another tool ends
  it. Dimensioned geometry turns black once fully defined.
- Whether the value box opens on creation is a preference (UI label to
  verify). Esc inside the box keeps the dimension at its measured value
  (to verify).

### 6.2 What each selection produces

| Selection | Dimension |
|-----------|-----------|
| One line | length; aligned, horizontal or vertical by cursor position |
| Two points | distance; horizontal, vertical or aligned by cursor position |
| Point and line | perpendicular distance (offset dimension) |
| Two parallel lines | distance between them |
| Two non-parallel lines | angle; the placement position picks one of the four angle sectors |
| Circle | diameter (shown with "D"/Ø) |
| Arc | radius (shown with "R") |
| Circle or arc with a line, point or circle | distance to the centre by default; right-click **Pick Circle/Arc Tangent** to measure to the tangent point, **Pick Circle/Arc Center** to go back |
| Two concentric circles/arcs | concentric-circle (radial difference) dimension |
| Centerline with a point or parallel line | linear diameter dimension (twice the distance) |
| Ellipse | major-radius and minor-radius dimensions |
| Offset curves | offset dimension (created by Offset) |
| Point or line with a face or plane (3D) | point–surface and line–planar-surface distance |
| Arc length | **not supported**: there is no arc-length dimension type |
| Spline | no spline dimension type; fit-point dimensioning (to verify) |

There are exactly thirteen dimension types: angular, concentric circle,
diameter, line-to-planar-surface distance, point-to-surface distance,
ellipse major radius, ellipse minor radius, linear diameter, linear, offset
curves, offset, radial and tangent distance; linear orientations are
aligned, horizontal and vertical.

### 6.3 Placement and the right-click menu while placing

- Linear dimensions follow the cursor: moving across the geometry switches
  between horizontal and vertical, moving off along the normal gives aligned.
  Right-click before placing offers the orientations, including
  **Aligned**; a horizontal line offers no separate aligned choice.
- Angles: the sector containing the placement point is measured.
- Circles and arcs: right-click before placing **Radius** / **Diameter**.
- Circle/arc distances: **Pick Circle/Arc Tangent** / **Pick Circle/Arc
  Center**.
- Right-click before placing also offers **Driven** / **Driving**.

### 6.4 Value box, expressions, parameters, units

- Accepted input: numbers with or without units, expressions with
  `+ - * / ^ %`, functions such as `if`, `sqrt`, `round` (arguments separated
  by `;`), constants `PI` and `E`, parameter names, and other dimensions
  (click them or type their name, e.g. `d3`).
- `Width=50` creates a user parameter named Width and adds it to
  **Favorites**.
- An invalid expression turns the text red and cannot be committed.
  A dimension driven by an expression is displayed with an `fx:` prefix.
- A zero length, distance, radius or diameter, or a negative one, cannot be
  committed either (the sketch would collapse); signed offsets are the
  exception (the wording, and which dimension types take a negative value:
  to verify).
- Every dimension creates a model parameter (**d1**, **d2**, …) whose name
  shows on hover and can be renamed in **Change Parameters**.
- Units and display precision come from Preferences > **Unit and Value
  Display**.

### 6.5 Driving and driven dimensions

- Right-click a dimension > **Toggle Driven** / **Toggle Driving**.
  Driven dimensions are shown in parentheses and follow the
  geometry instead of moving it.
- A driven dimension can be referenced (click it or type its name).
  Driven dimensions cannot be referenced by tangent or offset dimensions, and
  driven tangent/offset dimensions cannot be referenced at all.
- If a dimension's expression references only driving dimensions, making it
  driven replaces the expression with a static value that does not come back
  when it is made driving again.
- New dimensions are driving by default; making one driving fails if it would
  over-constrain the sketch. Over-constraint prompt: 5.6.

### 6.6 Editing and display

- Double-click a dimension to edit its value or expression.
- Drag the dimension text or line to reposition it; only the position
  changes.
- Palette **Show Dimensions** hides or shows dimensions in the active sketch;
  browser right-click on a sketch > **Show Dimensions** shows a finished
  sketch's dimensions. Selection filter **Dimension**.

### 6.7 Scale entire sketch at first dimension

- The preference is labelled **Scale entire sketch at first dimension**, under
  Preferences > General > **Design**.
- With it on, sketch geometry is scaled automatically when the first
  dimension is added.
- Behaviour: when the first dimension is placed in a sketch, the whole sketch
  is rescaled uniformly so that the dimensioned geometry gets the typed
  value. If the rescaled geometry no longer fits the view, the view zooms
  out to fit (to verify). Whether it works on imported SVG geometry:
  (to verify).
- Default: **off** (to verify).
- Exact conditions (no existing dimensions, no fixed or projected geometry)
  and the centre of the scaling: (to verify).
- Recommendation for DeuteriumCAD (a design decision): scale
  about the projected origin; apply only when the sketch has no driving
  dimension and no fixed or projected entity; make it one undo step together
  with the new dimension; follow with a view fit when the geometry leaves the
  view.

---

## 7. Selection and manipulation

### 7.1 Click selection

- Click to select. **Ctrl** (Windows) / **Cmd** (macOS) toggles an item in or
  out of the selection; **Shift** only adds.
- Click empty canvas or press **Esc** to clear the selection.
- A click inside a closed profile, where no curve or point is, selects the
  profile: it is shaded a stronger blue, and the profile under the pointer
  a lighter blue; Shift adds, Ctrl toggles, as for curves. A selected
  profile is what Extrude (`E`) takes.
- Double-clicking a curve to select its connected chain: (to verify).
- A click is a press and release with the pointer within a few pixels of
  where the button went down, however long the button is held; moving
  further drags the point or curve under the press, or a window from it.
  Shift and Ctrl count when held at the press, during it or at the release,
  so a key let go together with the button still adds or toggles
  (to verify) (DeuteriumCAD: egui's drag threshold, 6 points, as in model mode,
  solid-modify-construct.md 7.4).

### 7.2 Window, freeform and paint selection

- **Window Selection** (key **1**, the default): dragging left to right selects
  only fully enclosed objects; dragging right to left (crossing) also selects
  objects the box touches. The area inside the boundary is tinted and
  translucent; a solid versus dashed outline for the two directions:
  (to verify).
- **Freeform Selection** (key **2**): enclosed versus crossing depends on the
  drawing direction (clockwise/counter-clockwise, or left-to-right/
  right-to-left: to verify).
- **Paint Selection** (key **3**): drag across items to select them.

### 7.3 Select Other, filters, priority, sets

- Click and hold to open **Select Other**, a list of the objects under the
  cursor with **Depth** and **Parents** tabs.
- **Select Through** lets window and freeform selection pick hidden objects.
- Filters relevant to sketches: **Sketch Curves**, **Sketch Points**,
  **Sketch Profiles**, **Sketch Geometry Constraint**, **Dimension**, **Text
  Selection**. Priorities exist for bodies, faces, edges and components,
  not for sketch geometry.
- Also: **Select By Name**, **Select By Boundary**, **Select By Size**,
  **Invert Selection**, **Seed And Boundary**, and selection sets (canvas
  right-click > **Create Selection Set**).

### 7.4 Dragging

- Under-constrained geometry can be dragged; the solver keeps all constraints
  satisfied while it moves. Fully constrained and fixed geometry does not
  move. Which other entities move during a drag (minimal change versus
  rigid): (to verify).
- Dragging a dimension's text moves the text only.
- **Move/Copy** with **Free Move** is the explicit alternative (4.9).

### 7.5 Delete and undo

See 4.11.

### 7.6 Marking menu

- Right-click in the canvas opens the radial marking menu around the cursor
  with an overflow (context) menu below; drag toward a wedge and click; dismiss
  with a click in the centre, a click outside, or **Esc**.
- First ring (Design defaults): **Repeat last command**, **PressPull**,
  **Redo**, **Hole**, **Sketch** (at the bottom; opens a sub-ring),
  **Move/Copy**, **Undo**, **Delete**.
- **Sketch** sub-ring: **Finish Sketch**, **2-Point Rectangle**, **Fit Point
  Spline**, **Project**, **Line**, **Offset**, **Sketch Dimension**, **Center
  Diameter Circle**; an up arrow returns to the first ring.
- Gestures: Line = straight down; Offset = down-left; 2-Point Rectangle = down
  then upper-right; Fit Point Spline = an L shape; Finish Sketch = down then
  halfway up; while a command runs, a quick drag to the right = **OK**.
- Overflow menu: **Pan**, **Zoom**, **Orbit**, **Isolate**/**Unisolate**, a
  workspace list and saved shortcut keys; contents change with the workspace,
  tab, environment and active command.
- **Cut**, **Copy** and **Paste** are context-menu entries for sketch
  geometry (right-click **Copy**, and right-click empty canvas **Paste**, in
  the steps of 1.5); their place in the menu: (to verify).
- Sketch items in the overflow menu with sketch geometry selected:
  **Normal/Construction**, **Normal/Centerline**, **Delete Coincident**;
  **Fix/UnFix**, the applicable constraints, **Toggle Driven**/**Toggle
  Driving** on dimensions, **Break Link** on projected geometry, **Edit Text**
  and **Explode Text** on text, the spline items of 3.9. Exact
  order: (to verify).

#### 7.6.1 Gestures and the right button

The marking menu is an expert interface: with the right button held, the
pointer is dragged towards an item and released, and the ring is not drawn
when the motion is quick (novice mode shows the ring and a wedge is picked
from it; expert mode is the mark alone; the gestures are listed in 7.6
above). In DeuteriumCAD the same right button orbits (as does Shift + middle
button), so the two clash.

DeuteriumCAD defines the disambiguation itself (how fast or how far a drag must be
before the ring is skipped, and whether a pause draws it), and makes it
opt-in so that nobody who has not asked for it loses the right-drag orbit:

- Preference **Marking menu gestures** (Edit > Preferences > General,
  `preferences.set marking_gestures`), **off** by default, remembered between
  runs. Off: a right-drag always orbits, a right-click opens the ring (all as
  in 7.6).
- On: the right-button press at point P0 at time T0 starts watching. While
  the button is down, with P the pointer and T the time:
  - **Flick**: the first time |P - P0| >= 24 points (`FLICK_DISTANCE`) with
    T - T0 <= 0.30 s (`FLICK_TIME`). No orbit happens from then on. On
    release the wedge that the vector P0 -> P points into (the wedges of the
    ring, clockwise from the top, 45 degrees each) runs, as a click in that
    wedge of the ring would. A release with |P - P0| < 24 points cancels. The
    ring is not drawn; a small label with the wedge's name follows the
    pointer (an extension).
  - **Orbit**: the first time |P - P0| >= 24 points with T - T0 > 0.30 s. The
    drag orbits as usual; the motion since the press, which was held back so
    that a flick does not turn the view for a moment, is applied at once.
  - **Click**: the button is released before either: an ordinary
    right-click, which opens the ring (also after a long press without
    movement); a drag shorter than 24 points orbits by that small motion.
  - The wedge Sketch opens the Sketch ring at P0 instead of running; a
    second stroke is a click in that ring (two-stroke marks such as "down
    then upper-right" are not recognised; which strokes continue without the
    ring: to verify).
  - A wedge that cannot run now (Hole, Undo with nothing to undo) reports
    that in the status bar.
  - Shift + middle-drag, Alt + left-drag and the navigation bar still orbit
    whatever the preference says; the preference does nothing while a
    navigation bar tool is active.
- Quick orbits with the right button lose to the flick by design: with the
  preference on, begin a right-drag orbit slowly (under 24 points in the
  first 0.3 s) or hold the button for a moment first.

#### 7.6.2 Customising the wedges

The first ring has eight positions (north, northeast, east, southeast, south,
southwest, west, northwest), each holding one command, and scripts can
change them. DeuteriumCAD adds a user interface for it:

- Edit > Preferences > General > Marking menu lists the eight wedges of the
  first ring (Top, Top right, Right, Bottom right, Bottom, Bottom left, Left,
  Top left). Choosing a wedge shows a search box over a list: the eight
  default items first, then every command of the registry (the commands of
  the Space search, found by the same fuzzy match). Clicking one assigns it.
- A slot is either a built-in item (`repeat`, `press_pull`, `redo`, `hole`,
  `sketch`, `move`, `undo`, `delete`: the defaults, in that order from
  the top) or the name of any command. A command runs as the ribbon runs it
  (dialogs for feature creation, direct execution otherwise) and is disabled
  in the ring when the command does not apply in the current context (the
  context filter of the Space search).
- **Reset to the defaults** puts the eight defaults back. The Sketch
  ring is not customisable.
- Slots persist with the preferences (`preferences.set marking_slots`: eight
  strings, `[]` resets; a command that no longer exists shows the default
  item). They apply to the ring and to the gestures alike.

### 7.7 Keyboard shortcuts

| Key | Command |
|-----|---------|
| **L** | Line |
| **R** | 2-Point Rectangle |
| **C** | Center Diameter Circle |
| **T** | Trim |
| **O** | Offset |
| **P** | Project |
| **X** | Normal / Construction |
| **D** | Sketch Dimension |
| **I** | Measure |
| **Shift** (hold) | Sketch Coincident Constraint at Midpoint |
| **Ctrl** / **Cmd** (hold while picking) | no snapping, no automatic constraints |
| **1** / **2** / **3** | Window / Freeform / Paint Selection |
| **Del** | Delete |
| **E** | Extrude (finishes the sketch) |
| **Q** | Press Pull |
| **H** | Hole |
| **F** | Fillet (model) |
| **M** | Move (Move/Copy) |
| **S** | Model Toolbox (searchable shortcut box) |
| **A** | Appearance |
| **J** / **Shift+J** | Joint / As-built Joint |
| **V** | Toggle Visibility |
| **Shift+N** | Display Component Colors |
| **Shift+S** | Scripts and Add-Ins |
| **Ctrl/Cmd+B** | Compute All |
| **Ctrl+Z** / **Ctrl+Y** (macOS **Cmd+Z** / **Cmd+Shift+Z**) | Undo / Redo |
| **Ctrl+C** / **Ctrl+V** / **Ctrl+X** | Copy / Paste / Cut |
| **Ctrl+N** / **Ctrl+O** / **Ctrl+S** / **Ctrl+Shift+S** / **Ctrl+Alt+C** | New / Open / Save / Recovery Save / Show-Hide Text Commands |
| **Esc** | cancel or end the tool; clear the selection |
| **Enter** | accept a typed value; end the tool |
| **Tab** | next value box (3D sketch: next rotation handle) |
| **Alt**, **Up Arrow** | 3D sketch: cycle sketch planes; lock XY to change Z |
| Mouse | middle button pans, wheel zooms, Shift+middle orbits |

- Shortcuts do not work while a text field has focus.
- Custom keys: hover a command, open its three-dot menu, **Change Keyboard
  Shortcut**; Finish Sketch can be given a key.

---

## 8. Profiles

- A **closed profile** is connected geometry forming a closed boundary; it is
  shaded blue (when **Show Profile** is on) and can be used by Extrude with
  New Body, Join, Cut or Intersect. **Open profiles** serve surfaces,
  **Thin Extrude** and loft guides; Rib and Web take open profiles.
- Normal geometry, projected geometry and centerlines bound profiles;
  construction geometry and points do not.
- Overlapping curves split the plane into separate profiles without
  trimming. A closed loop inside another gives an island: the outer profile
  is the ring between them and the inner region is its own profile; picking
  both fills the whole area.
- Text regions are profiles for Extrude and Emboss.
- **Extrude** profile selection:
  - Pick one or more coplanar profiles or planar faces by clicking inside
    them; clicking a selected profile again deselects it.
  - Picking the sketch in the browser or timeline selects all its profiles and
    geometry, including text, at once.
  - If exactly one profile is visible when Extrude opens, it is pre-selected.
  - With the **All** extent, profiles are used in the order picked.
  - **Type**: **Extrude** or **Thin Extrude** (open or closed profiles,
    **Tangent Chain** option).
  - The profile under the pointer is shaded light blue, the picked ones a
    stronger blue.
  - Shift held while picking profiles is a selection mode: the clicks only
    add, and the extrusion is computed once when Shift is released; a plain
    click computes at once (Janelle, October 2026). Ctrl: (to verify).
- **Revolve**: a coplanar profile; the axis can be a linear sketch curve, an
  edge, a cylindrical face or an axis; **Project Axis** checkbox; a centerline
  is pre-picked as the axis.
- Projected bodies (**Bodies** filter) give closed profiles, and silhouette
  projection is reliable; offsets of projected splines form selectable
  closed profiles.

---

## 9. 3D sketch, sketching on faces, preferences

### 9.1 3D sketch

- Turned on per sketch with the palette's **3D Sketch** checkbox; the
  preference **Allow 3D sketching of lines and splines** sets it for future
  sketches. When it is on, an icon at the start of each line prompts for
  a plane.
- The **3D Sketch Manipulator** has a temporary **Plane**, an **Axis** for
  orthogonal directions and a **Rotation Handle**; it is shared by all
  3D-capable tools, starts at the origin with XY active, and its origin
  follows the last placed point.
- Steps: check **3D Sketch**; start a tool; switch the plane (**XY**, **YZ**,
  **ZX**) or drag a rotation handle; pick on the active plane or type rotation
  and distance values; **Finish Sketch**.
- Keys: **Up Arrow** locks the Z axis, **Alt** cycles the sketch planes,
  **Tab** cycles the rotation handles; right-click offers **Reset Triad
  Orientation**, **Show Rotation Handles**, **Show Planes**.
- Tools that work in 3D: Line, Arc, Spline, Rectangle, Circle, Ellipse, Point,
  Text, Conic Curve (Polygon too: to verify).
- Constraints that work in 3D: Horizontal/Vertical, Coincident, Tangent,
  Equal, Parallel, Perpendicular, Fix/Unfix, Midpoint, Concentric, Collinear
  (Curvature too: to verify), plus the surface constraints of 5.1.
- The camera does not auto-look-at a sketch with 3D Sketch on.
  Snapping to earlier sketches works in 3D mode only through auto-projection
  on the current sketch plane.

### 9.2 Sketching on faces and automatic projection

- A sketch on a planar face starts with that face's edges projected
  (purple, linked); only that face's edges.
- **Auto project edges on reference**: model edges are projected
  automatically when constraints or dimensions reference them in the active
  sketch, and only while the view looks straight at the sketch plane.
- **Auto project geometry on active sketch plane**: projects geometry that is
  not in the active sketch plane onto it.
- With auto-projection on, moving the cursor near other geometry while
  sketching projects its curves; dimensioning can project geometry even with
  both options off (to verify). Defaults of both options: (to verify).

### 9.3 Preferences that affect sketching

| Preference (location) | Effect | Default |
|-----------------------|--------|---------|
| **Auto look at sketch** (General > Design): **Off** / **User Camera Settings** / **Always Orthographic** | 1.3 | (to verify) |
| **Auto project edges on reference** (General > Design) | 9.2 | (to verify) |
| **Auto project geometry on active sketch plane** (General > Design) | 9.2 | (to verify) |
| **Auto hide sketch on feature creation** (General > Design) | 1.5 | on |
| **Allow 3D sketching of lines and splines** (General > Design) | 9.1, future sketches | (to verify) |
| **Scale entire sketch at first dimension** (General > Design) | 6.7 | off (to verify) |
| Edit dimension on creation (label to verify) | value box opens when a dimension is created (6.1) | on (to verify) |
| **Default modeling orientation** (General) | **Z up** (default) or **Y up**; restart needed (1.2) | Z up |
| **Animate view transitions** (Graphics) | animated Look At (1.3) | on (to verify) |
| Units and precision (**Unit and Value Display**) | dimension display (6.4) | design units |

---

## 10. DeuteriumCAD mapping

State of DeuteriumCAD as read from the code on 2026-10-08:
`crates/cad-api/src/commands.rs` (sketch commands), `crates/cad-sketch/src/`
(entities, constraints, solver, profiles), `crates/cad-app/src/sketch_mode.rs`
(tools), `crates/cad-app/src/app.rs` (keys, look-at, plane picking, colours),
`crates/cad-app/src/ui.rs` (toolbar, browser), `crates/cad-doc/src/` (sketch
feature, origin-plane frames).

Status values: **OK** (matches the target behaviour), **PARTIAL** (exists,
incomplete), **WRONG** (exists but behaves differently from the target),
**GAP** (missing),
**EXTRA** (deuteriumcad-only; keep unless it conflicts), **CONFLICT** (the same
input does something else in DeuteriumCAD).

### 10.1 What DeuteriumCAD has today

- Commands (creation area, audited in `docs/audits/audit-sketch-create.md`):
  `sketch.create` (origin plane, construction plane or planar face; a
  sketch's plane is redefined with `feature.edit {plane}`), `sketch.activate`
  (title "Edit Sketch"), `sketch.finish`, `sketch.visibility`,
  `sketch.point`, `sketch.line` (two-point, midpoint), `sketch.rectangle`
  (two-point, three-point, centre), `sketch.circle` (centre-diameter,
  2-point, 3-point, 2-tangent, 3-tangent), `sketch.arc` (3-point,
  centre-point, tangent), `sketch.polyline`, `sketch.polygon` (inscribed,
  circumscribed, edge, plain), `sketch.ellipse`, `sketch.slot` (five modes),
  `sketch.spline` (fit point, control point) and its edits, `sketch.conic`,
  `sketch.conic_rho`, `sketch.text` / `text_edit` / `text_explode`,
  `sketch.project` / `intersect` / `include` / `break_link`,
  `sketch.construction`, `sketch.centerline`, `sketch.move_point`,
  `sketch.info`; sizes (radius, diameter, width, minor radius, polygon
  rotation) take numbers or expressions with units and parameters, evaluated
  when the command runs; `view.orient {"view":"sketch"}` for Look At;
  `model.extrude` / `model.revolve` consume profiles. The constraint,
  dimension and modify commands are listed in 10.5 to 10.7.
- Kernel entities: `Point`, `Line`, `Circle`, `Arc` (counter-clockwise
  centre/start/end), `Ellipse`, `Spline` (fit point or control point,
  degree 1 to 5, open or closed, tangent and curvature handles), `Conic`
  (rational quadratic), texts and associative patterns. Entity flags
  `construction`, `centerline` and `reference` (projected geometry and the
  origin point). Constraints: coincident, point-on-curve, fix, horizontal,
  vertical, parallel, perpendicular, equal, tangent, curvature, concentric,
  midpoint, symmetric, collinear, offset and the dimensions (distance,
  point–line distance, linear diameter, horizontal/vertical distance,
  length, angle, radius, diameter, concentric distance); which entities
  each takes is `cad_sketch::constraint_tools` (see 10.6). The solver reports
  `Ok` / `Conflicting` / `NotConverged`, the sketch DOF, redundant and
  violated constraints and the entities still free. Profiles come from a
  planar arrangement (overlaps split, holes kept, construction ignored,
  text glyphs included), memoised per connected group.
- GUI tools (`SketchTool`): Select, Line and Midpoint Line, the three
  rectangles, five circles, three arcs, three polygons, Ellipse, five slots,
  Fit Point and Control Point Spline, Conic Curve, Point, Text, Project,
  Intersect and Include 3D Geometry, Dimension, the constraint tools and
  the modify tools.

### 10.2 Environment

| Target behaviour | DeuteriumCAD today | Status |
|------------------|---------------|--------|
| Create Sketch on origin plane, construction plane, planar face (1.1) | `sketch.create {plane}`; GUI plane pick (`CadApp::begin_plane_pick`, `pick_plane`) with XY/YZ/XZ handles, construction planes and planar faces | OK |
| Pre-selected face used directly (1.1) | `begin_plane_pick` uses the first selected face | OK (the target is to verify) |
| Sketch tool key with no sketch asks for a plane, then starts the tool (1.1) | **L**, **R**, **C**, **D** and **P** with no sketch active (and no dialog open) start the plane pick of a new sketch (the status bar names the tool) and the tool, in the mode used last, starts in the new sketch; `Esc` forgets it (`CadApp::begin_sketch_with`) | OK |
| Projected origin point in every sketch (1.1) | every document sketch carries `Sketch::ORIGIN`, a reference point the solver pins at (0, 0) (`reference: true` in `sketch.info`); old files get it on load | OK |
| Face edges projected when sketching on a face (1.1, 9.2) | `sketch.project` / `sketch.break_link` / `body.edges`: edges, vertices, faces, body outlines and other sketches' entities become linked reference geometry refreshed on regeneration; a pick that snaps to an edge of the face (or any model or sketch geometry) projects it first (Auto project edges on reference, `sketch_mode::project::auto_project`); the Project tool takes the whole face; the face's outline is not projected when the sketch is created | PARTIAL |
| Sketch in the browser Sketches folder and the timeline (1.1) | browser "Sketches (n)" list, timeline chips | OK |
| Lock icon on fully constrained sketches (1.9) | a red lock after the sketch's name in the browser when it is solved with no degree of freedom left and has geometry of its own (`browser::fully_constrained`) | OK |
| Sketch axes on origin planes (1.2) | `cad_doc::regen::world_plane`: XY x=+X y=+Y; YZ x=+Y y=+Z; ZX x=+Z y=+X | likely **WRONG** (target: XZ x=+X y=−Z, YZ x=−Z y=+Y); confirm 1.2 first, then migrate with a file-format version bump |
| Look At button (1.3) | toolbar "Look at" (`CadApp::look_at_sketch`), `view.orient sketch` | OK |
| Auto look at on create/edit with Off / User Camera / Always Orthographic (1.3) | always looks at the plane on create and activate (`enter_sketch_view`); no preference | PARTIAL |
| Finish Sketch button; camera unchanged (1.5) | `sketch.finish`, green toolbar button | OK |
| Starting a 3D tool finishes the sketch (1.5) | `model.extrude` clears the active sketch; the GUI then forces the iso view and a fit (`start_extrude`) | PARTIAL (the camera change is not part of the target behaviour) |
| Finish with AutoConstrain (1.5) | palette Finish Sketch dropdown (⏷) **Finish with AutoConstrain**, `sketch.auto_constrain {finish: true}`: the constraints are one undo step and the sketch finishes also when nothing could be applied (the result's `note`; in the app the messages panel opens) | OK (no progress message or Cancel: it runs locally and quickly; no 250-entity limit) |
| Edit Sketch from browser/timeline (1.5) | double-click in the browser, "Edit sketch" context items, `sketch.activate` | OK; timeline roll-back during edit: GAP |
| Copy and paste of sketch geometry between sketches (1.5, ENV-11) | `edit.copy`, `edit.cut`, `edit.paste`, `edit.clipboard`; `Ctrl+C` / `Ctrl+X` / `Ctrl+V`, the Edit menu and the right-click menu (see 10.5) | OK |
| Redefine Sketch Plane (1.5) | `feature.edit {id, changes: {plane}}` on the sketch (one undo step; the features built on it follow); right-click the sketch in the browser or the timeline > Redefine Sketch Plane, then pick the plane (`CadApp::begin_redefine_sketch_plane`, `PlanePick::RedefineSketch`). The command decides what is allowed, so MCP and the GUI agree: a plane made at or after the sketch in the timeline (a face of a body built later, often from this sketch, or a later construction plane) is refused before anything changes; a plane the sketch fails on (a face that is not planar) is rolled back (`rollback_to`: no undo or redo step); the GUI shows the reason. Chosen while the sketch is edited, the pick runs outside it and the sketch is entered again after the pick or `Esc` | OK (the target may offer only pickable planes (to verify); DeuteriumCAD refuses after the pick) |
| Export DXF, Show Dimensions of a finished sketch (1.5) | none | GAP |
| Auto hide sketch on feature creation; sketch visibility toggle (1.5) | a light bulb per sketch in the browser and on its Sketches folder (`sketch.visibility`, `feature.visibility`, `V`, Hide / Show in the menus, Show / Hide all sketches); a hidden sketch is not drawn (`draw_inactive`) or snapped to (`sketch_refsnap`), and the sketch being edited is always drawn; `model.extrude` / `model.revolve` hide the sketch of the first feature built on it unless Edit → Preferences "Auto hide sketch on feature creation" (`preferences.set`) is off; one undo step with the feature | OK (what happens to an edited hidden sketch after Finish is to verify: DeuteriumCAD leaves the bulb alone, so the sketch is hidden again) |
| Sketch tab panels CREATE, MODIFY, CONSTRAINTS, INSPECT, INSERT, SELECT, FINISH SKETCH (1.4) | ribbon groups CREATE (split buttons with a dropdown of the types of line, rectangle, circle, arc, polygon, slot and spline, the button keeping the type used last, and a Project / Include split button), MODIFY, CONSTRAINTS, SKETCH; the CREATE ⏷ and MODIFY ⏷ panel menus list every tool of sections 3 and 4 in that order, the missing ones disabled (`ui::sketch_ribbon`, `ui::CREATE_MENU`, `ui::MODIFY_MENU`); no INSPECT, INSERT, SELECT panels | PARTIAL |
| Sketch Palette with Contextual Options and Options (1.6) | the SKETCH PALETTE is part of the side panel in sketch mode (deliberately not a floating window: it never covers the canvas or the command dialogs), titled SKETCH: the tool and its next step, collapsible sections, AutoConstrain / Auto Dimension / Finish Sketch pinned at the bottom; View → Sketch Palette hides the sections: FEATURE OPTIONS (types of the active tool, polygon sides, the control point spline degree, the selection modes of the Select tool, the settings of Chamfer / Offset (Move/Copy has its dialog); a strip over the viewport shows the last ones only while the palette is hidden or collapsed) and OPTIONS (`sketch_settings::palette_sections`, `palette_footer`, `ui::properties`) | OK (Slice and 3D Sketch listed disabled) |
| Linetype Construction/Centerline for new geometry (1.7) | `construction` flag on the create commands and `sketch.centerline`; `X` and the palette's Linetype > Construction / Centerline (and right-click Normal/Construction, Normal/Centerline) convert the selection, or with nothing selected make everything drawn next construction (or the lines drawn next centerlines, in the same undo step) until turned off; the two exclude each other | OK |
| Centerline linetype (1.7) | `EntityMeta::centerline` (lines only, never construction), `sketch.centerline`; drawn dash-dot in the construction orange; bounds profiles; a dimension between a centerline and a point or a parallel line is a linear diameter (`ConstraintKind::LinearDiameter`, `Ø`, twice the distance, DIM-09); Revolve pre-picks a lone centerline as its axis (PAL-04) and Mirror pre-picks it as the mirror line, previewed, `Enter` mirrors (MIR-03) | OK |
| Show Profile / Points / Dimensions / Constraints / Construction / Projected (1.6) | palette Show Profile, Show Points, Show Dimensions, Show Constraints, Show Construction Geometries and Show Projected Geometries (`SketchOptions`); hidden construction or projected curves, and the points only they use, are neither drawn nor hovered, picked, window-selected or snapped to (`sketch_mode::hidden_entities`, `SnapOptions::hidden`); the origin and points shared with shown geometry stay | OK |
| Slice (1.6) | none | GAP |
| Sketch Grid, Snap to grid, Grid Settings (1.8) | palette Sketch Grid and Snap; status-bar Grid and Snaps menu: Layout Grid, Snap to Grid, Grid Settings (adaptive or fixed spacing), Object Snap with per-kind switches, snapping to other sketches and model edges (`sketch_settings`, `sketch_refsnap`) | OK (no Layout Grid Lock, Incremental Move) |
| 3D Sketch (9.1) | none | GAP |
| Per-entity colour by constraint state (1.9) | each entity from the solver's `solve.under_constrained`: free in the normal colour, fully constrained dark (`colors::SKETCH_FIXED`) while the rest stays free (`sketch_mode::colors::SketchStates`); nothing is shown as constrained while the solve fails | OK |
| Fixed green, projected purple, lost-projection yellow (1.9) | Fix → `colors::FIXED` (a fixed curve's points too); reference geometry and the origin point → `colors::PROJECTED`; a projection the sketch's warnings report lost ("projection of entity N lost") → `colors::LOST`, with the warning in the timeline | OK |
| Construction dashed orange (1.9) | `colors::CONSTRUCTION`, dashed 6/4 | OK |
| Free end points white, shared points unmarked (1.9) | a free, unshared end point is a white dot; shared or held end points show none; centres and lone points always show in the colour of their state; spline points grey; Show Points off leaves the lone points (PAL-07) | OK |
| No DOF count required (1.9) | bottom-left status "N degrees of freedom · M profile(s)", "Fully constrained", "Conflicting constraints (n)"; DOF in the properties panel | EXTRA (keep) |

### 10.3 Shared mechanics

| Target behaviour | DeuteriumCAD today | Status |
|------------------|---------------|--------|
| Tools stay active after each shape (2.1) | every Create tool stays active after its shape; a line chain goes on from its last end (MECH-01) | OK |
| Enter ends the tool (2.1) | `Enter` with no typed value pending ends a drawing tool at once: a line chain keeps its segments, a spline in progress is created first (Enter is the tool's OK), any other half-drawn shape is dropped (`sketch_mode::end_tool`); with a typed value pending it accepts the value and places the point; the right-click menu's OK does the same (MECH-01) | OK |
| Esc discards the shape in progress and ends the tool (2.1) | in a Create tool one `Esc` drops the shape in progress and ends the tool, keeping what the tool made (`CadApp::escape`, `SketchTool::is_create`; MECH-02); an open dimension box closes first; the modify tools still take two (the picks, then the tool), and the menu's Cancel is `Esc` | OK (that the modify tools take two is to verify) |
| On-canvas Check icon (2.1) | a green ✓ next to the last point of a line chain (after its first segment) and of a spline (from two points); clicking it ends the chain or spline, the tool stays active, the value boxes keep clear of it (`sketch_mode::chain`) | OK |
| Contextual Options switch the type without ending the tool (2.1) | the FEATURE OPTIONS rows of the sketch palette and the ribbon dropdowns switch the type of the active family; the tool stays active and the shape in progress starts over in the new type (MECH-11, MLINE-02) | OK (whether the first pick is kept across the switch is to verify) |
| No shortcuts while a value box has the keyboard (2.1) | a focused box takes letters (`CadApp::handle_shortcuts` returns while egui wants the keyboard); digits typed with no box focused go to the first box, letters then stay shortcuts (`sketch_boxes::capture_events`; MECH-05) | OK |
| Heads-up value boxes, Tab locking, typed values become dimensions (2.2) | every Create tool shows its boxes after the first pick (`sketch_tools::resolve`, `sketch_boxes`): typing locks a value (blue box, gold lock), the preview keeps it and follows the cursor for the rest, `Tab` / `Shift+Tab` cycle the boxes and select their text, `Enter` or the pick commits; typed values become driving dimensions (`driven: auto`: driven only where they would over-constrain, with a note), untyped values none (MECH-03, MECH-04); expressions, parameter names and `Name=value` work | OK (a typed sweep angle of a centre-point or tangent arc shapes the arc but makes no dimension: `cad-sketch` has no arc angle dimension) |
| Snap to points (2.3) | existing points, centres and the origin within 8 px (`sketch_snap::find_snap`); the target is highlighted and a glyph shows at the cursor; the pick makes the point coincident | OK |
| Snap to midpoints, centres, curve interiors, intersections, grid; glyph preview (2.3) | midpoints (triangle glyph, Midpoint constraint), centres (circle), the nearest point on a curve (diamond, point-on-curve), curve/curve intersections (cross, two point-on-curve), the grid when Snap to Grid is on; points beat midpoints, which beat intersections, which beat curve interiors; the snapped curve is highlighted | OK |
| Automatic Horizontal/Vertical (2.3) | inference lines through the segment's start: the cursor within the 8 px capture radius of the horizontal or vertical line lands on it (so a long segment snaps only when nearly exact, a short one from a wide angle), a dashed guide and the H or V glyph show, and the pick creates the constraint (`sketch_snap::Axis`); a point aligned within 8 px with another point or the origin gets a dashed guide and a point-to-point Horizontal/Vertical | OK |
| Automatic Perpendicular, Tangent, Midpoint (2.3) | a chained segment, or the first segment of a chain started on the end of an existing line or arc, also snaps to the perpendicular of that line or the tangent of that arc (H/V come first), with the glyph; the pick creates Perpendicular / Tangent; Midpoint from the midpoint snap and from Shift; `[ ]` parallel inference | OK (the third pick of a 3-point arc snaps onto the circle tangent to a line or arc one of its ends continues, with the Tangent glyph, and adds Tangent: `sketch_snap::arc_tangent_snap`, ARC-04) |
| Shift = midpoint snap; Ctrl/Cmd = no snap, no constraints (2.3) | in the drawing tools: held Shift snaps the pick to the midpoint of the hovered line, arc or model edge (`sketch_snap::midpoint_snap`), held Ctrl/Cmd places it at the raw cursor with no snap and no inferred constraint (`sketch_mode::pick_snap`); the Select tool's modifiers are selection modifiers (7.1) | OK |
| Coincident created for every snapped pick (2.3) | every pick that is a point of the new shape takes the constraints its snap implies (`sketch_commit::bind`: coincident, midpoint, point on curve, alignment): line, arc, rectangle and polygon corners, circle, arc, polygon and ellipse centres, the middle of a midpoint line or centre-point slot, slot arc centres, spline fit points, points; a pick that only lies on the circle, arc or ellipse it defines puts the point it snapped to on that curve; picks that are no point of the shape (a circumscribed polygon's side middle, an overall slot's ends, an edge polygon's side pick, widths) bind nothing | OK |
| One placed shape = one undo step (11, MECH-12) | the GUI collapses a shape's commands, its snap constraints and its dimensions into one undo step (`Document::collapse_undo`) | OK |

### 10.4 Create tools

| Target behaviour | DeuteriumCAD today | Status |
|------------------|---------------|--------|
| Line, chaining (3.1) | `sketch.line`, tool Line (**L**): each pick adds a segment from the last end, joined to it by a Coincident; length and angle boxes (the angle from the sketch X axis), typed values become length and angle dimensions (LINE-09); a chained segment infers Perpendicular to the previous line or Tangent to the previous arc (2.3) | PARTIAL (the joint is a Coincident constraint and still shows a badge, CST-12) |
| Line: chain ends only on the start point, Check icon or double-click (3.1) | the chain goes on through every existing point that is clicked and ends when its start point (or a point coincident with it) is clicked again, on a double-click or on the Check icon (`chain::after_segment`), the tool staying active; `Enter` and `Esc` end the tool, keeping the segments (LINE-03, LINE-04, LINE-05, LINE-10) | OK |
| Line: press-drag from the end point for a tangent arc (3.1) | press within 10 points of the chain's last point and drag: a `sketch.arc` mode `tangent` preview follows the cursor (it flips to the other side of the segment), the release places it with Coincident and Tangent constraints and the chain goes on from the arc's end (released on the chain's start it closes the loop) (LINE-06) | PARTIAL (no radius box during the drag) |
| Midpoint Line (3.2) | `sketch.line` mode `midpoint` (`Sketch::add_line_midpoint`: line from 2P − Q to Q, a point at P, a Midpoint constraint); tool Line > Midpoint Line, palette row (switching from Line keeps the tool active), CREATE menu, right-click menu; the typed length is the whole length; the tool stays active, no chain (MLINE-01, MLINE-02) | OK (typed length and angle reference to verify) |
| 2-Point Rectangle (3.3) | `sketch.rectangle`, tool (**R**): 4 lines sharing their corners, 2 Horizontal + 2 Vertical; width and height boxes, the cursor's quadrant (or a negative value) picks the side, typed sizes become length dimensions; both picked corners take their snaps; a rectangle of two picks only resizes by dragging (RECT-01, RECT-02, RECT-05) | OK |
| 3-Point Rectangle, Center Rectangle (3.3) | `sketch.rectangle` modes `three_point` (2 Parallel + 1 Perpendicular instead of H/V; width and angle boxes for the first side, then the height) and `center` (H/V, two construction diagonals with the centre point as their Midpoint, full-size width and height boxes) from the GUI tools; the picks take their snaps (RECT-03, RECT-04) | OK |
| Rectangle direction from a construction axis (3.3) | none | GAP (RECT-06, to verify) |
| Center Diameter Circle (3.4) | `sketch.circle`, tool (**C**): centre, then the radius pick or a typed diameter (a diameter dimension); the centre takes its snap, a radius pick on a point puts that point on the circle (CIRC-01) | OK |
| 2-Point, 3-Point, 2-Tangent, 3-Tangent Circle (3.4) | `sketch.circle` modes `two_point`, `three_point`, `two_tangent`, `three_tangent` and the GUI tools for all four: picks on points put them on the circle, collinear 3-point picks make nothing; the tangent ones click lines only (an arc or circle is refused), the 2-tangent radius and quadrant follow the cursor or a typed radius (CIRC-02 to CIRC-06) | OK |
| 3-Point Arc: start, end, point on arc (3.5) | `sketch.arc {start, end, mid}`, tool Arc > 3-Point Arc (no key), same pick order, a radius box at the third pick (below half the chord refused); the ends take their snaps (ARC-01); with an end on the end of a line or arc the third pick snaps onto the circle that continues that curve, shows the Tangent glyph and adds Tangent (ARC-04, see 3.5) | OK |
| Center Point Arc (3.5) | tool Arc > Center Point: centre, start (radius box), end; the sweep follows the cursor around the centre either way (continuous past 180°) and can be typed (ARC-02) | OK (a typed sweep makes no dimension) |
| Tangent Arc (3.5) | `sketch.arc` mode `tangent`; tool Arc > Tangent: click the end point of a line or arc, then the end of the arc (radius and sweep boxes, Coincident and Tangent constraints, a typed radius is a radius dimension; ARC-03) | OK |
| Circumscribed / Inscribed / Edge Polygon with a Polygon constraint (3.6) | the tools run `sketch.polygon` modes `inscribed`, `circumscribed` and `edge`: the vertices lie on a construction circle and the sides are equal, so the polygon stays regular when dragged (a circumscribed one also has its construction incircle), and the centre is a point that takes the centre pick's snap; radius, then side-count boxes (a typed radius is a radius dimension of the circle it was typed for, the circumcircle or the incircle); the edge polygon takes both ends of an edge (length and angle boxes), then a pick on the side it goes on (`right`), with a side-count box; 3–64 sides in the GUI (3–360 in the command) (POLY-01 to POLY-04) | OK (a construction circle and Equal constraints stand in for a single Polygon constraint) |
| Ellipse (3.7) | `Entity::Ellipse` and `sketch.ellipse` (point-on-curve exact); tool Ellipse: centre point, major-axis end (major radius and angle boxes), then the point it passes through or a typed minor radius; construction major and minor axis lines come with it (`axis_lines`, `Sketch::add_ellipse_axes`): they follow the ellipse, can be deleted on their own and take dimensions (a typed angle is an angle on the major axis line) (ELL-01, ELL-02) | PARTIAL (no tangent or equal to an ellipse, no elliptical arcs) |
| Center To Center Slot (3.8) | tool Slot: 2 lines + 2 arcs joined by Coincident, 4 Tangent, equal caps and sides; length and angle boxes, then the width (the cap diameter); typed values become distance, angle and diameter dimensions; the arc centres take their snaps (SLOT-01) | OK (no construction centre line) |
| Overall, Center Point, Three Point Arc, Center Point Arc Slot (3.8) | all five slot modes (`sketch.slot` `mode`), the arc slots in either sweep direction; a locked width is the cap diameter; the centre-point slot's middle is the Midpoint of a construction centre line and takes the first pick's snap (SLOT-02 to SLOT-04) | OK (the first stages of the arc slots have no distance, radius or angle boxes) |
| Fit Point Spline through the picked points (3.9) | `sketch.spline` mode `fit_point` (default) interpolates the picks and the preview is the curve the command makes; clicking the first point again (three points or more) closes the spline into a profile; the Check icon or a double-click finishes it and the tool stays, `Enter` finishes it and ends the tool, `Esc` drops it (SPL-01, SPL-02); a closed fit point spline is smooth through its first point (the same derivative on both sides of the seam); pressing on the end of a line or arc and dragging starts the spline there and ties it with a Tangent constraint when it is finished (SPL-03) | OK |
| Control Point Spline, degree 3/5 (3.9) | tool Spline > Control Point Spline: `sketch.spline` mode `control_point` with the degree of the palette (5 by default, or 3; fewer points lower it), the control polygon and the curve previewed, finished by a double-click or the Check icon (`Enter` also ends the tool); the curve touches only its first and last points (SPL-05, SPL-06) | OK |
| Spline handles, insert point, open/close, curvature comb (3.9) | right-click on a spline or one of its points (`sketch_mode/spline_edit.rs`): Open/Close Spline Curve (`sketch.spline_close`), Insert Spline Fit Point or Insert Spline Control Point, after which the next click on the spline places the point (`sketch.spline_insert_point`; a control point is added by knot insertion, so the shape does not change), Toggle Curvature Display (a curvature comb with hairs on the outside of the bend, a quarter of the curve's size at the tightest bend), and on a fit point Activate/Deactivate Tangent Handle (`sketch.spline_handle`: a construction line centred on the point that the curve's tangent follows, its length weighting the tangent; it is selected so it can be constrained or dragged at once) and Activate/Deactivate Curvature Handle (`sketch.spline_curvature_handle`: a construction arc tangent to the tangent handle whose curvature the curve takes there; also on the handles' own menus), Change Spline Degree (Degree 3 / Degree 5, also in the palette for a selected control point spline; `sketch.spline_degree`), Convert to Control Point / Fit Point Spline (`sketch.spline_convert`) (SPL-04, SPL-07 to SPL-14) | OK |
| Conic Curve (3.10) | tool Conic Curve (CREATE ⏷, More tools in the right-click menu): click the start, the end and the apex; the preview follows the apex with Rho 0.5 (a parabola) or the value typed in the Rho box (Tab), which refuses values outside (0, 1); `sketch.conic` makes an exact rational quadratic (`Entity::Conic`, middle weight rho/(1 - rho)) with start, end and apex points and dashed construction guides from the ends to the apex; selecting a conic shows a Rho handle on its shoulder that drags along the line from the middle of the chord to the apex (`sketch.conic_rho` on release); Tangent with a line or arc ending at a conic end keeps the apex on that tangent (CON-01, CON-02) | OK (an extension: the Rho handle stays available on any selected conic, with its value shown) |
| Point (3.11) | `sketch.point`, tool Point (no key): each pick a point, `Enter` ends the tool; the pick takes the constraints of its snap (coincident, point on curve, ...) and points bound no profile (PT-01, PT-02) | OK |
| Text (3.12) | Text tool (CREATE ⏷, More tools): the Text dialog opens with it (Type Text / Text On Path, Text, Path, Font, Typeface, Height, Character Spacing 0 %, Placement and Fit to Path for Text On Path only, Flip, Alignment); two clicks give the frame corners (or a click the path) and the text is previewed as typed; OK runs `sketch.text` (or `sketch.text_edit`); the frame is four construction lines held square, and the text follows its frame or path; the height is a user parameter `TextHeight<n>`; each glyph region is a profile; right-click Edit Text / Explode Text on the frame or path, double-click a frame line to edit (TXT-01 to TXT-05) | PARTIAL (no text parameter, as parameters hold numbers); a text is picked by its glyphs (hover highlights the text, a click selects it with its frame, double-click edits, right-click Edit/Explode, Delete removes the text and its frame, TXT-06 to TXT-08); it copies with its frame (Copy/Paste, Move/Copy, Mirror, patterns: a copy of the text with its own `TextHeight<n>` parameter, TXT-09 and TXT-10); Typeface Bold is outline emboldening of every glyph contour (3 % of the height to each side, the advance widened by as much; `bold`, TXT-11); native builds list the installed fonts after the two bundled ones, and a missing font falls back to Ubuntu Light with a warning (TXT-12) |
| Mirror, Circular Pattern, Rectangular Pattern (3.13–3.15) | `sketch.mirror` (Symmetric constraints), `sketch.pattern_rectangular`, `sketch.pattern_circular` as associative pattern records (`cad_sketch::pattern`: the solver ties each copy to its source; quantities, distances and angles are values or expressions; `sketch.pattern_edit` changes them and regenerates the instances, PAT-02; suppressed instances by command, PAT-03; Symmetric for both, PAT-06; a direction line turns the pattern; a centre point moves it); a pattern glyph whose double-click reopens the dialog; tools Mirror (select, then the mirror line) and the two patterns (a floating dialog with a live preview; the manipulators: an arrow at the last copy of each direction drags its extent, through the original it flips, and a ball at the end of the circular pattern's angle turns it, whole degrees or 15° with `Shift`) | PARTIAL (the dialog has no instance checkboxes or Symmetric choice yet; the quantity of a symmetric pattern counts every instance, one more on the positive side when it is even, to verify) |
| Project / Include family, Manage Lost Projections (3.16) | `sketch.project` (edges, vertices, faces, bodies as their silhouette edges, sketch entities) with a live link, `sketch.break_link`; lost names re-resolved from a hint or reported as warnings (drawn yellow); Intersect as `sketch.intersect` (bodies or faces, linked section curves re-found by face, nothing created when nothing crosses the plane); Include 3D Geometry as `sketch.include` for geometry in the sketch plane only (no 3D sketches yet); GUI: CREATE ⏷ → Project / Include → Project (**P**), Intersect, Include 3D Geometry with the dialog of 3.16 (Geometry picked in the viewport with hover highlight, Selection Filter Specified Entities / Bodies, Projection Link, OK / Enter, Cancel / Esc; `sketch_mode::project`); silhouettes of curved faces that are not edges, Manage Lost Projections, project to surface, intersection curve, spun profile and isoparametric curve missing | PARTIAL |
| — | `sketch.polyline` (connected lines from a point list) | EXTRA |

### 10.5 Modify tools

| Target behaviour | DeuteriumCAD today | Status |
|------------------|---------------|--------|
| Fillet (4.1) | `sketch.fillet`; tool Fillet: two picks or a corner, radius box (the last radius is remembered), the radius manipulator (an arrow on the middle of the arc pointing the way the radius grows; a drag sets the radius in round steps that follow the zoom, `Ctrl` free, overrides a typed value, `Esc` puts it back; a press on it is not the click that makes the fillet), live preview, the radius dimension opens | OK |
| Trim, Extend, Break (4.3–4.5), key **T** for Trim | `sketch.trim`, `sketch.extend`, `sketch.break` on lines, arcs, circles, splines and conics; hover preview (red span, dashed stretch), click, press-drag across several curves (one undo step); a circle or closed spline takes two break points (TRIM-07, EXT-04, BRK-03) | OK (Break splits at the pick, like the split operation, not at the nearest crossings) |
| Chamfer (×3), Sketch Scale (4.2, 4.6) | `sketch.chamfer` (equal distance, two distances, distance-angle) and `sketch.scale`; tools Chamfer (type selector, one or two boxes, preview, the distance handles: an arrow at each end of the cut along its line; for distance and angle a ball at the second end turns the cut about the first) and Scale (select, point, factor following the cursor in round steps, exact at a snapped point or with `Ctrl`) | OK |
| Offset (4.7) | `sketch.offset` with one associative `Offset` dimension (children at the signed distance from their parent lines, arcs, circles and corner vertices; OFF-01, OFF-03, OFF-05); offset glyphs on the originals and the offset curves; deleting the dimension frees the distance and Add Offset Dimension restores it, deleting the glyph breaks the link (with the parallel, concentric and corner-centre constraints that tie the curves to their originals, `offset_links`); Move/Copy of the originals carries the linked offset along; dimension edits that would turn round or collapse an offset line are refused (OFF-04 for edits; creation already refuses collapsing offsets); tool Offset (`O`): chain selection, distance follows the cursor in round steps that follow the zoom (`Ctrl`: exactly at the cursor) or is typed, live preview | PARTIAL (no two-sided or symmetric offsets; a parameter change that flips an offset is not refused, only a dimension edit) |
| Blend Curve (4.8) | `sketch.blend` (`cad_sketch::modify::blend`): a control point spline from the end of one curve to the end of another, its end points coincident with the curve ends; Tangent Blend Curve (G1, `continuity` `g1`) is a cubic held by two Tangent constraints, Curvature Blend Curve (G2, `g2`) a quintic held by two Curvature constraints, built so that the joints are G1/G2 before any solve; the end of each curve nearest its pick is joined (without picks the two closest ends); lines, arcs, conics and open control point splines can be blended, the curves are not trimmed. Tool Blend Curve (MODIFY ribbon and menu, More tools in the right-click menu; `sketch_mode/modify/blend.rs`): the palette's FEATURE OPTIONS choose Tangent Blend Curve (G1) or Curvature Blend Curve (G2); hovering a curve marks the end it would join, the first click picks it, over the second curve the blend is previewed as the command makes it, the click makes it (one undo step) and the tool waits for the next pair; clicking the first curve again drops it, `Esc` drops the first pick then ends the tool, `Enter` with nothing picked ends it (BLD-01) | PARTIAL (no fit point splines, ellipses or model edges; the blend's shape is not adjustable beyond dragging its control points) |
| Move/Copy of sketch objects (4.9) | `M`, MODIFY and the right-click menu open the Move/Copy dialog on the selection (Move Object Sketch Objects; Selection by click, `Shift` or a window; Move Type Free Move / Translate / Rotate / Point to Point; X and Y Distance and Angle; Origin and Target Point picks that snap like the drawing tools; Set Pivot with Done / Cancel; Create Copy; OK / Cancel, `Enter` / `Esc`) with the manipulator at the pivot (red X and green Y arrows with value boxes at their tips, a blue ring with an angle box and 15° steps with `Shift`, a square that moves freely; dragging the selection itself moves it; `sketch_mode::gizmo`) and a live preview in the document, as the command makes it; OK runs one `sketch.move` (`translate`, `rotate`, `free_move`, `point_to_point`, `copy`), Cancel rolls the preview back with nothing to redo (`sketch_mode::modify::move_copy`); point dragging with `sketch.move_point` | PARTIAL (Point to Position, Translate's Pick Direction and moves off the sketch plane missing; how the dialog treats constraints that hold the selection back is to verify: DeuteriumCAD moves as far as they allow and names them) |
| Change Parameters (4.10) | Parameters dialog, `parameter.*` commands | OK |
| Delete with attached constraints and dimensions (4.11) | `sketch.delete` removes constraints referencing deleted entities | OK |
| Deleting a shared end point (4.11) | deleting a point deletes the curves built on it | OK (the target is to verify) |
| Delete Coincident (4.11) | right-click Delete Coincident on selected points held together removes their point-to-point coincidences in one `sketch.delete` (`sketch_mode::constrain::delete_coincident`) | OK |
| Cut, Copy, Paste of sketch geometry, also into another sketch (1.5, 4.9, 7.6, 7.7, ENV-11) | `edit.copy` / `edit.cut` / `edit.paste` / `edit.clipboard` (`cad_sketch::modify::Fragment`, the machinery of Move/Copy with copies): the clipboard of the session holds the curves with their points and construction flags and the constraints and dimensions among them (values, driven flags, expressions, text places; never a fix; constraints to geometry that is not copied stay behind); a paste is one undo step and selects the new geometry; `Ctrl+X` / `Ctrl+C` / `Ctrl+V` (as the platform's Cut / Copy / Paste events; a copy also goes to the system clipboard as JSON text), Edit menu, right-click menu (Paste at the click), command search; `Ctrl+V` pastes in place, moved aside by grid steps while the copies would land exactly on top of existing geometry (a copy onto its source, a second paste); after a paste Move/Copy starts on the pasted geometry | OK (bodies and components cannot be copied yet; whether Move/Copy opens after pasting sketch geometry and where it places it: to verify) |

Acceptance statement BLD-01 (11.11) is the test of that name in
`crates/cad-app/src/sketch_mode/tests/blend.rs`, driven through the
ribbon, the palette and the pointer; the kernel side (G1 and G2 measured at
the joints, before and after a solve and a drag) is in
`cad_sketch::modify::blend` and the command side in
`crates/cad-api/src/tests/blend.rs`.

### 10.6 Constraints

| Target behaviour | DeuteriumCAD today | Status |
|------------------|---------------|--------|
| The 12 panel constraints (5.1) | the ribbon's CONSTRAINTS panel shows the twelve in the order of 5.1 (`ConstraintTool::PANEL`): Horizontal/Vertical, Coincident, Tangent, Equal, Parallel, Perpendicular, Fix/UnFix, Midpoint, Concentric, Collinear, Symmetry, Curvature; every one is a `sketch.constrain` kind, and what each takes, in which order, is `cad_sketch::constraint_tools`, shared by the command, the tools and the menu | OK |
| Horizontal/Vertical, the nearer axis; two points line up (5.3, CST-01, CST-02) | `horizontal_vertical`: each line horizontal or vertical by its direction (several at once), of two points the second lines up with the first; Horizontal and Vertical on their own in the command search | OK |
| Coincident: two points, or a point and a curve (5.3) | `coincident` joins two points, and puts a point on a line, circle, arc or ellipse in either pick order (`PointOnCurve`; a point and a curve used to make a coincidence with no equation); the point-on-line equation is the signed distance, so a line can no longer satisfy it by shrinking to a dot; a point on a spline is refused | OK (on a spline: GAP) |
| Tangent (5.3) | a line, arc or circle and an arc or circle (at a joint through the joint, else by distance); two lines are refused with the reason; a fit point spline with a line or arc ending at its first or last point (the spline is interpolated with that direction); a control point spline or a conic with a line, arc, conic or control point spline it meets end to end (the solver keeps the first leg of the spline, or the way to the apex, on the joint's tangent); ellipses are refused (not supported yet) | PARTIAL (no ellipse tangency; no tangency of a spline that does not end on the other curve) |
| Equal: the reference, then any number (5.3, CST-03) | the first pick is the reference, any number of lines (or of arcs and circles, not both) follow; a tool run keeps the reference for each next pick | OK |
| Parallel, Perpendicular (5.3) | two lines; Perpendicular also takes a line and an arc or circle, the line running through its centre (the line-and-curve form) | OK |
| Fix/UnFix on any entity, green, toggle (5.3, CST-07) | `fix` on any entities, `unfix` releases them; the tool and the menu toggle (all fixed: released, otherwise the others fixed); drawn green with their points (`colors::FIXED`); a fixed curve is not carried by a drag or `sketch.move` (the move kernel held only fixed points); projected geometry is refused (fixed already) | OK |
| Midpoint: a point, then a line or arc (5.3, CST-08) | either pick order, the curve held and the point moved; arcs too (`Eq::ArcMidpoint`, any sweep; a midpoint on an arc used to make no equation); triangle badge on the point | OK |
| Concentric, Collinear: two or more (5.3, CST-04) | the reference, then any number of circles, arcs or ellipses (lines); collinear lines that meet take one equation, no redundant pair | OK |
| Symmetry: the entities, then the line (5.3, CST-05) | two points, two lines (end points paired the nearer way) or two arcs/circles (centres mirrored, one radius), then the line of symmetry; a vertex the two lines share lies on the axis; a selection of three in any order finds its one line; ellipses and splines refused | OK (ellipses, splines: GAP) |
| Curvature (G2) (5.3, CST-06) | `ConstraintKind::Curvature`, `sketch.constrain` kind `curvature` (alias `g2`), the Curvature button and right-click entry: a control point spline or a conic and a line, arc, conic or control point spline it meets end to end, in either order (the first pick is the reference); the solver adds the tangency and the equality of the curvature vectors at the joint, from the spline's first three control points and knots (a conic's from its end, apex and weight); lines and arcs together are refused (they cannot be G2), as are curves that do not meet; a G2 badge on both curves | PARTIAL (fit point splines are refused: their curvature at an end depends on every fit point) |
| Polygon, Offset, pattern constraints (5.1) | polygons stay regular through equal sides on a construction circle (no polygon constraint object); the offset constraint is `ConstraintKind::Offset` (one dimension holds every child curve at its distance from its parent, `sketch.offset`), the pattern constraints are the associative patterns of `cad_sketch::pattern` (the solver ties every copy to its source, `sketch.pattern_rectangular`, `sketch.pattern_circular`, `sketch.pattern_edit`) | OK (polygon: by equal sides, not a constraint of its own) |
| Tool-first constraint tools with the icon at the cursor, staying active (5.2, CST-09) | `SketchTool::Constraint` (`sketch_mode::constrain`): the button starts the tool and its icon follows the cursor; each pick is checked and a wrong one refused with what the constraint takes ("Parallel takes two lines (not a circle)"); complete picks apply the constraint, the tool stays until `Esc` (the first drops picks in progress) | OK |
| Selection first: the menu narrows to what applies (5.2, CST-10) | a selection the constraint takes is applied at once by its button or the command search; the right-click menu lists only the constraints the selection completes (`menu::applicable_constraints`); a selection that only begins the picks becomes the tool's first picks | OK |
| First pick is the reference, later picks move (5.2) | `sketch.constrain` solves with the reference picks anchored (`solve_anchored`; Midpoint holds the curve, Symmetry the first entity and the axis) | OK (other constraints' moving side to verify) |
| Constraint badges on the canvas, hover, delete via badge (5.4, CST-11) | glyph badges next to the geometry; hovering highlights what it ties together with a tooltip; a click selects the constraint, `Del` deletes it; the properties panel lists them too | OK (list: EXTRA) |
| Coincidence display, Delete Coincident (5.4, CST-12, DEL-02) | two coincident points show no badge; a point on a curve shows the coincident badge; right-click a point > Delete Coincident removes its point-to-point coincidences (`sketch.delete {constraints}`) | OK |
| Show Constraints toggle (5.4) | palette Show Constraints | OK |
| Conflicting or over-constraining constraint refused with a warning (5.6, CST-13) | `sketch.constrain` rolls back a constraint the sketch cannot satisfy; with `redundant: "refuse"`, which the tools, the menu and the command search pass, also one other constraints already imply; the reason stays in the status bar ("The Parallel constraint conflicts with the existing constraints…", "…would over-constrain the sketch…"); a dimension is refused when it is redundant, with the driven alternative named (6.5) | OK (the warning's wording to verify) |
| AutoConstrain (5.7) | `sketch.auto_constrain` (`cad_sketch::auto`): a deterministic rule set instead of AI suggestions — coincident, concentric, midpoint, point on curve, tangent at joints, collinear, symmetric about construction lines, horizontal/vertical, parallel, perpendicular (lines that meet) and equal, for geometry within a distance (default 0.01 mm, the Modify Geometry tolerance) and angle (default 0.5°) tolerance; each candidate checked with the solver and kept only when the sketch still solves and the rank grew (no redundant, no conflicting constraint); applied at once, one undo step; palette AutoConstrain, the tolerances in the menu next to it as preferences | PARTIAL (no result tiles, purple preview, Reduce/Add slider or Generate more; suggested dimensions come from `sketch.auto_dimension`) |
| AutoConstrain From Datum, Set datum (5.7) | `sketch.auto_dimension {datum}` (fully defines the sketch: sizes, angles, then positions from the datum as baseline or chain; palette Auto Dimension, right-click Auto Dimension) | PARTIAL (dimensions only; no review step) |
| Zero and negative dimensions refused (6.4) | the value box refuses them (`check_value`), and so do `sketch.constrain` and `sketch.set_dimension` (also when an expression comes to zero), `parameter.set` (a user parameter a dimension uses) and a change that would bring another dimension whose expression refers to the changed one there; a dimension added without a value whose measured value is zero (a horizontal distance between points one above the other) is refused too: no length, distance, radius, diameter or offset dimension is zero, only horizontal, vertical and concentric distances are negative; nothing changes and no undo step is left | OK |
| Large sketches (5.6) | the solver splits the sketch into independent blocks; pinned variables (reference geometry, fixed geometry, a driving offset's distance) are constants that tie nothing together, so dimensions from the origin do not join everything into one block; blocks that peel are peeled; cores of more than 256 variables are solved with sparse factorizations (the Newton step's normal equations by a sparse Cholesky in minimum degree order, with the columns that many equations read, such as the reference line of many Equal constraints, added back by Woodbury's identity; the rank and the free entities by a sparse Givens QR); the QR has no column pivoting, so its rank is checked with an estimate of the smallest singular value of its triangle and the dense SVD decides where that is close to the threshold (blocks of up to 1500 variables); a solve keeps each block's rank analysis for the free entities; deterministic and with the degrees of freedom, redundant equations and free entities of the dense matrices (tested on trusses, grids, tangent arc chains with circles, an ellipse, a G2 spline and a conic, redundant, conflicting and near-degenerate blocks); a floor plan of walls peels completely; `solver/perf_tests.rs` measures 500 and 2000 curves (SLV-01 to SLV-04) | EXTRA |

Acceptance statements (11.12): CST-01 to CST-05 and CST-07 to CST-13 are
tests named after them in `crates/cad-app/src/sketch_mode/tests/parity_constrain.rs`,
driven through the ribbon, the right-click menu, the command search and the
pointer; the same file has one test per constraint kind of 5.1 (what it
takes and the refusal of what it does not, the relation measured, its
badge, `Del` on the badge, the relation surviving a drag). CST-06 runs
with a control point spline (a fit point spline is refused); CST-14
(AutoConstrain's result tiles) is `#[ignore]`d there with the reason. The kernel side is in
`cad_sketch::constraint_tools` and `solver/tool_tests.rs`, the command side
in `crates/cad-api/src/tests/constraints.rs`.

### 10.7 Dimensions

| Target behaviour | DeuteriumCAD today | Status |
|------------------|---------------|--------|
| Sketch Dimension on **D**, stays active (6.1) | tool Dimension (**D**), stays active | OK |
| Pick one or two entities, move, pick to place (6.1) | `sketch_mode/dimension.rs`: the first pick (point, line, circle, arc, ellipse), an optional second pick, then the placement click; the dimension previews at the cursor; the value box opens after placement; `Esc` before placing drops the picks | OK |
| Two points: horizontal / vertical / aligned by cursor position (6.2, 6.3) | `orientation_at`: above/below the span horizontal, beside it vertical, off a corner aligned (spans along an axis: aligned), passed as `orientation`; right-click before placing: Horizontal / Vertical / Aligned Dimension | OK |
| Angle between two lines, point–line, tangent distance, linear diameter, concentric, ellipse (6.2) | angle of the sector the placement is in (`angle_sector`), point–line, parallel lines, concentric circles (`concentric_distance`: radial difference), circle/arc with a point or line from the centre, ellipse major (centre–major distance) or minor radius by the cursor; tangent distance, linear diameter and both ellipse radii at once missing | PARTIAL |
| Circle → diameter, arc → radius, right-click toggle (6.2, 6.3) | circle → diameter, arc → radius; Radius / Diameter on the right-click menu before placing and on a placed dimension (`sketch.set_dimension {kind}`, the geometry stays) | OK |
| Value box pre-filled, expressions, Enter commits (6.4) | `DimEdit` box with the value (selected) or stored expression; `Enter` applies, `Esc` keeps the measured value; an invalid entry (or one referring to itself) turns red and is refused | OK |
| `Width=50` creates a parameter; references to other dimensions (d1) (6.4) | `Width=50` in the value box, the drawing value boxes and the modify commands' values creates the user parameter `Width = 50 mm` and binds the dimension; every dimension is a model parameter `d1`, `d2`, … usable in any expression; clicking another dimension while typing inserts its name; names show on hover or with Show Dimension Names; the Parameters dialog lists them; no Favorites | PARTIAL (no Favorites) |
| Dimension graphics: extension lines, arrows, `fx:` prefix, parentheses for driven, draggable text (6.5, 6.6) | extension lines, arrows, the value, `fx:` for expression-driven dimensions, `(40)` for driven ones; labels stored relative to their anchor (`dimension_labels`, `sketch.set_dimension {label}`), dragged with the Select tool | OK |
| Double-click a dimension to edit (6.6) | double-click edits; a single click selects (with the Dimension tool a single click edits) | OK |
| Driven dimensions, Toggle Driven, over-constraint prompt (6.5) | `Constraint::driven`; right-click Toggle Driven / Toggle Driving; a new dimension that would over-constrain asks "This dimension would over-constrain the sketch. Make it driven?" (`driven: "auto"`; OK keeps it driven, Cancel rolls it back); a typed value while drawing that would over-constrain becomes driven with a status notice | OK |
| Scale entire sketch at first dimension (6.7) | palette option Scale Sketch at First Dimension (off by default): the first driving length dimension of a sketch without fixed or projected geometry scales every entity about the origin (`sketch.scale`), one undo step with the dimension, then the view fits when the sketch left it | OK |
| Value box opens on creation (6.1) | always (not for a driven dimension) | OK |

Acceptance statements (11.13): DIM-01 to DIM-07, DIM-10 to DIM-19 and
PREF-03 are tests in `crates/cad-app/src/sketch_mode/tests/dimension_tests.rs`
(through the headless application) and `crates/cad-api/src/tests/dimensions.rs`
(through the commands); DIM-11 has no Favorites. Open, as `#[ignore]`d tests
in `parity_constrain.rs`: DIM-08 (Pick Circle/Arc Tangent) and the
Favorites of DIM-11.

### 10.8 Selection and manipulation

| Target behaviour | DeuteriumCAD today | Status |
|------------------|---------------|--------|
| Click selects; Ctrl/Cmd toggles; Shift adds (7.1) | click selects (point preferred over curve); Ctrl/Cmd+click toggles, Shift+click adds (`sketch_mode::select`) | OK |
| Esc or empty click clears the selection (7.1) | yes (an empty click with Ctrl or Shift held keeps the selection) | OK |
| Window/crossing, Freeform, Paint selection on 1/2/3 (7.2) | keys 1, 2, 3 and the palette's FEATURE OPTIONS set the Select tool's mode: a window dragged left to right takes what it encloses (solid outline), right to left also what it touches (dashed); a lasso encloses when run clockwise and crosses counter-clockwise (the direction rule is to verify, see 7.2); paint adds what the pointer passes; what a gesture would take is highlighted while it is dragged; Ctrl or Shift adds to the selection; points are taken like curves | OK |
| Click inside a closed profile (7.1) | with the Select tool, where no point, curve, text or glyph is under the pointer, the profile under it is tinted in the theme's profile hover colour and a click selects it (`Selection::sketch_profiles`, a point inside each; Shift adds, Ctrl toggles, a plain click on a curve or empty canvas drops it), tinted in the selection colour with or without Show Profile; Extrude (`E`) takes the selected profiles (`sketch_mode::select::select_profile`, PRO-08 to PRO-10) | OK |
| Select Other, selection filters (7.3) | Select Other: with the Select tool, pressing and holding the button still (0.6 s) over overlapping entities opens a list with Depth (the entities under the cursor, nearest first, a point's own curves left out) and Parents (the sketch) tabs; hovering a row highlights the entity, a click selects it with the modifiers held at the press, `Esc` or a click elsewhere closes it, the release of the opening press selects nothing (`sketch_mode::select_other`, SEL-04); selection filters for the Select tool in the palette's FEATURE OPTIONS: Sketch Curves, Sketch Points, Sketch Constraints, Dimensions (what a click, hover, drag or window takes; `select::SelectFilter`) | OK (no Sketch Profiles or Text filters: profiles are picked by a click inside, texts by their glyphs) |
| Drag under-constrained curves and points (7.4) | dragging is not Move/Copy: a point follows the cursor with `solve_with_drag` (snaps, drop adds constraints); a circle or arc dragged on its own by its rim changes size (`solve_with_rim_drag`: a circle about its centre, an arc bulging between its ends; with its size held it moves so that the rim follows); a line, an ellipse or a spline, and a curve that is part of a larger selection, is translated by the cursor's motion with the kernel code of `sketch.move` (connected curves stretch, constraints hold, fixed and projected geometry stays); fixed or fully constrained geometry does not move (SEL-06); one undo step per drag, none when nothing moved or the sketch cannot follow | OK (which other entities move, and the arc's behaviour, to verify) |
| Drag dimension text (7.4) | drag the text with the Select tool: only the label moves (one undo step, `sketch.set_dimension {label}`) | OK |
| Marking menu (7.6) | right-click in the viewport (sketch and model mode) opens the ring of eight around the cursor (`marking_menu`): Repeat, PressPull (Extrude), Redo, Hole (disabled: no Hole feature), Sketch, Move/Copy, Undo, Delete; Sketch opens the Sketch ring (Finish Sketch, 2-Point Rectangle, Fit Point Spline, Project, Line, Offset, Sketch Dimension, Center Diameter Circle; in model mode they ask for the plane first), its centre goes back; the wedge the pointer points into is highlighted and a click there runs it; the overflow menu beside or under the ring is the context menu (OK / Cancel, the tools, Move/Copy and the constraints for the selection, Delete Coincident, Normal/Construction, Normal/Centerline, Cut, Copy, Paste, Delete, Look At, Finish Sketch); `Esc`, the centre or a click outside closes it; a click on the canvas only closes it (SEL-08) | OK as menu; gestures opt-in (7.6.1: Marking menu gestures preference, off by default; a flick of 24 points within 0.3 s runs the wedge, a slower right-drag orbits; thresholds (to verify), the two-stroke marks of 7.6 are not recognised); the eight wedges are customisable (7.6.2, SEL-10 to SEL-14) |
| Ctrl+A select all (not a default key) | selects all sketch entities | EXTRA |

Acceptance statements (11.14): SEL-01, SEL-02, SEL-03 and SEL-07 are tests
in `crates/cad-app/src/sketch_mode/tests/select.rs`, SEL-09 in
`menu_tests.rs`; SEL-05, SEL-06 (also the rim drags) and KEY-01 to KEY-04
are tests named after them in `parity_constrain.rs`, SEL-04 and SEL-08 too;
SEL-10 to SEL-14 are in `crates/cad-app/src/marking_gesture/tests.rs`.

### 10.9 Keyboard shortcuts

| Key | Target | DeuteriumCAD in a sketch | Status |
|-----|--------|---------------------|--------|
| **L** / **R** / **C** / **D** | Line / 2-Point Rectangle / Center Diameter Circle / Sketch Dimension | same | OK |
| **X** | Normal / Construction | toggles construction on the selection | OK |
| **T** / **O** / **M** | Trim / Offset / Move | Trim / Offset / Move/Copy | OK |
| **I** | Measure | Measure in a sketch (sketch points and curves) and in model mode (vertices, edges, faces, Shift: bodies): the Measure window and a dashed line between the closest points (`measure`, `inspect.measure`) | OK |
| **V** | Toggle Visibility | model mode: hides or shows the selected bodies, sketches and construction planes (all hidden if any is shown, else all shown); in a sketch: nothing | PARTIAL |
| **P** | Project | Project (Point, Arc and Spline have no key) | OK |
| **A** | Appearance | opens the Appearance window (it no longer starts the Arc tool) | OK |
| **Q** | Press Pull | finishes the sketch and opens Extrude, as in model mode (Press Pull on a sketch extrudes its profiles; it no longer starts the Spline tool) | OK (Extrude stands in for Press Pull) |
| **E** | Extrude, finishing the sketch | finishes the sketch and opens Extrude | OK |
| constraint tools | no default keys (5.1) | none | OK |
| **S** | toolbox search | Space opens the command search (a recorded design choice in the checklist); it lists and starts the constraint tools too | EXTRA |
| **Shift** (hold) | midpoint snap | midpoint snap in the drawing tools; with the Select tool it adds to the selection (Shift+click, Shift+window) | OK |
| **Ctrl/Cmd** (hold) | suppress snapping and automatic constraints | suppresses them in the drawing tools; with the Select tool it toggles an entity in the selection (Ctrl+click) | OK |
| **1** / **2** / **3** | Window / Freeform / Paint Selection | Window / Freeform / Paint Selection (the display modes moved to the View menu and the command palette) | OK |
| **F** | Fillet (model) | Fillet in model mode; nothing in a sketch; Fit is `F6` | PARTIAL (model scope; no sketch binding) |
| **Tab** | next value box | next value box (`Shift+Tab` the previous one) | OK |
| **Enter** | accept value / end tool | accepts a typed value; with none ends the tool (a spline in progress is created first; a constraint tool's picks go with it) | OK |
| **Esc**, **Del**, **Ctrl+Z**, **Ctrl+Y** | as in 7.7 | same | OK |
| letters in a text box (7.7) | go into the box | go into the box: no tool starts while a value box or the command search has the keyboard (KEY-04) | OK |
| custom keys (7.7) | Change Keyboard Shortcut on a command | right-click a ribbon button, a menu row or a search row: **Change Shortcut…** (press the keys, Assign; Remove; Reset), also Help > Keyboard Shortcuts (`crate::keymap`); kept between runs | OK |
| **Ctrl+C** / **Ctrl+V** / **Ctrl+X** | Copy / Paste / Cut | Copy / Paste / Cut of the selected sketch geometry (not in a text box; in model mode they report that only sketch geometry can be copied yet) | OK |

The default keys are `keymap::DEFAULTS`; `dialogs::shortcut_for` reads them.
A key carries one sketch command and one model command at most (M: Move in
a sketch, Move/Copy in the model); assigning a key takes it from the
command of the same scope that had it. Space, Esc, Delete and Ctrl+X/C/V
are fixed.

### 10.10 Profiles

| Target behaviour | DeuteriumCAD today | Status |
|------------------|---------------|--------|
| Closed regions from overlapping curves, islands, construction ignored (8) | `cad_sketch::extract_profiles` (planar arrangement, holes; the reported area is integrated over the exact curves, `cad_sketch::profile::loop_area`) | OK |
| Centerlines bound profiles (8) | centerlines are normal geometry for profile extraction (PAL-03) | OK |
| Profile shading in the sketch (8, Show Profile) | palette Show Profile (on by default) fills the closed profiles of the active sketch lightly; while an Extrude or Revolve picks profiles they are outlined and numbered, the picked ones tinted in the selection colour and outlined in the accent colour, the one under the pointer tinted in the hover colour (also for an Extrude waiting with no sketch to extrude) | OK |
| Shift while picking profiles (8) | Shift held: profile and planar-face clicks are gathered (tinted selected) and the feature is not edited; when Shift comes up one `feature.edit` takes them all and the preview runs once, one undo step (`selector::shift`, PRO-11) | OK |
| Extrude pre-selects the profile only when exactly one exists (8) | Extrude and Revolve from the GUI: with one profile it is used at once; with several the new feature waits suppressed, its dialog shows Profiles "Select" and OK stays disabled until a profile is clicked (`CadApp::wait_for_profiles`); the commands keep "no profiles listed means all" for agents | OK |
| Click inside to add, click again to remove (8) | clicks inside profiles pick them while the Extrude or Revolve dialog is open (no toggle to switch on); a click on a picked profile removes it, removing the last one waits for a profile again (not "All"); each click is one undo step; the profile under the pointer is highlighted with a pointing-hand cursor; the All button takes every profile | OK |
| Pick the sketch in the browser to select all its profiles (8) | while an Extrude or Revolve dialog is open, clicking a sketch's row in the browser or its timeline chip picks every profile of that sketch as an explicit list (one undo step; a feature waiting for a profile goes live; later clicks inside profiles remove single ones); an Extrude takes another sketch's profiles too (its sketch changes), a Revolve only its own sketch's; the click does not select the sketch then (`dialogs::sketch_pick`, PRO-04); the commands keep "no profiles listed means all" | OK (only the profiles: the target also takes the sketch's text and open geometry for Thin Extrude; DeuteriumCAD's text regions are profiles already) |
| Revolve pre-picks a centerline axis (8) | a sketch with exactly one centerline revolves about it; otherwise the sketch's Y axis until the axis is edited | OK (no axis picking in the dialog yet) |

### 10.11 Preferences

DeuteriumCAD has no preferences dialog. **Auto hide sketch on feature creation**
is in Edit → Preferences (`preferences.set`; kept between runs with the
window layout, default on). **Auto project edges on reference** is a
switch in the sketch palette's OPTIONS and in Grid and Snaps, on by default
and remembered between runs (`SnapSettings::auto_project`): a pick of a
drawing tool that snaps to a model vertex or edge or to another sketch's
entity projects it (once per source) and ties the point to the projection
(OK; it does not depend on the view looking straight at the plane, which
9.2 requires, and dimensions do not project yet). **Scale entire sketch at
first dimension** is the palette option Scale Sketch at First Dimension, off by
default (OK, 6.7). **Auto hide sketch** is implemented (OK, 1.5:
`preferences.set {auto_hide_sketch}`, bulbs, `V`). Status: **GAP** for Auto
look at sketch, Auto project geometry on active sketch plane, Allow 3D
sketching and the dimension-edit-on-create switch.

### 10.12 Suggested order of work

Kernel and command fixes first (AGENTS.md: kernel, then command, then GUI):

1. Foundations: projected origin point in every sketch; per-entity
   constrained state from the solver (for colours and the browser lock); Fix
   as a property of any entity; delete semantics for shared points;
   compound sketch commands so one placed shape (with its automatic
   constraints) is one undo step; refuse conflicting constraints.
2. Drawing interaction: heads-up value boxes with Tab locking that turn typed
   values into dimensions; an inference engine (points, midpoints, centres,
   on-curve, intersections, grid, H/V, perpendicular, tangent, alignment) with
   glyph previews, Shift midpoint and Ctrl/Cmd suppression; coincidences for
   every tool; Line chain rules and the drag-to-arc gesture (done: the chain
   rules, the Check icon and the drag-to-arc).
3. Dimension tool rework: one/two-entity selection, placement pick,
   orientation by cursor, right-click options, driven dimensions, real
   dimension graphics with draggable text, parameter names (d1…), first
   dimension scaling.
4. Display and palette: constraint badges, Sketch Palette options, Linetype
   mode and centerlines, profile shading, colour scheme.
5. Missing create modes: 3-point and centre rectangles, circle variants,
   tangent and centre arcs, polygon types with a Polygon constraint, slot
   variants, ellipse, a true fit-point spline (interpolating, periodic when
   closed) beside the control-point spline.
6. Modify tools: Trim, Extend, Break, Fillet, Chamfer, Offset (offset
   constraint), Mirror and patterns (pattern constraints), Move/Copy, Scale.
7. Project/Include with linked geometry and face-edge projection.
8. Shortcut alignment (A, P, Q, E, T, O, M, 1/2/3, Shift) and the marking menu
   (done: all the keys; the constraint tools are tool first with the panel
   of 5.1; left: the radial marking menu, Select Other, Appearance for `A`).

---

## 11. Acceptance statements

Each statement is Given/When/Then. Turn the statements into tests; settle
the ones marked (to verify) first. Where possible test at the lowest layer:
geometry and constraint results in `cad-sketch` / `cad-model` tests, command results and undo steps in `cad-api` tests (one command = one
undo step), interaction in GUI checks (`cargo run -p cad-app -- --smoke`, or
manually). Lengths in mm, angles in degrees at the UI.

The statements of the Create tools and their shared mechanics (MECH-01 to
05, MECH-11, MECH-12, LINE, MLINE, RECT, CIRC, ARC, POLY, ELL, SLOT, SPL,
CON, PT, TXT) are headless tests of the same names (`mech_01_...`) in
`crates/cad-app/src/sketch_mode/tests/parity_create.rs`, driven through the
real UI; a statement DeuteriumCAD cannot meet yet is an ignored test that says
why. The snapping and inference statements MECH-06 to MECH-10, LINE-07 and
LINE-08 are tests of the same names in `parity_snap.rs`, ENV-14 is
`redefine_sketch_plane_moves_the_sketch_and_refuses_a_later_face` and
`redefine_sketch_plane_from_inside_the_sketch_comes_back_to_it` in
`audit_create.rs` (the refusals through the command API and MCP:
`redefine_sketch_plane_*` in `crates/cad-api/src/tests/sketch_create_audit.rs`
and `crates/cad-mcp/tests/audit_sketch_create.rs`), PRO-04 is
`picking_the_sketch_in_the_browser_takes_all_its_profiles` and
`picking_the_sketch_in_the_timeline_takes_all_its_profiles` in
`chrome_tests.rs`, and PRO-01, PRO-02 and PRO-06 are checked through the
command API in `crates/cad-api/src/tests/sketch_create_audit.rs`; PRO-08
to PRO-10 are tests named after them in
`crates/cad-app/src/sketch_mode/tests/profile_tint.rs`, PRO-11 is
`sel_50_shift_held_gathers_profiles_and_letting_go_previews_once` in
`crates/cad-app/src/selector/tests.rs`.

### 11.1 Environment (ENV)

- **ENV-01** Given no active sketch, when Create Sketch starts, then the XY, XZ and YZ origin planes are shown (even if the origin is hidden) and only origin planes, construction planes and planar faces can be picked.
- **ENV-02** Given Create Sketch waiting for a plane, when a planar face is picked, then a sketch "SketchN" is added to the browser's Sketches folder and the timeline, the Sketch tab becomes active and the Sketch Palette opens.
- **ENV-03** Given a planar face of a body, when a sketch is created on it, then that face's boundary edges exist in the sketch as projected (linked, purple) geometry, and no edges of other faces do.
- **ENV-04** Given any new sketch, then it contains the projected design origin as a fixed point that new geometry can snap and be constrained to.
- **ENV-05** Given Auto look at sketch = User Camera Settings and a perspective camera, when a sketch is created, then the camera animates to look straight at the plane and stays perspective; with Always Orthographic it ends orthographic; with Off it does not move.
- **ENV-06** Given the palette's 3D Sketch is checked, when a sketch is created, then the camera does not turn.
- **ENV-07** Given an active sketch, when Finish Sketch is used (tab button or marking menu Sketch > Finish Sketch), then sketch mode ends and the Solid tab returns; the camera does not move. (camera to verify)
- **ENV-08** Given an active sketch with a closed profile, when Extrude starts (button or **E**), then the sketch finishes automatically and the Extrude dialog opens.
- **ENV-09** Given a finished sketch, when it is double-clicked in the timeline or Edit Sketch is chosen from its browser or timeline context menu, then it becomes the active sketch.
- **ENV-10** Given Auto hide sketch on feature creation on, when an Extrude that uses the sketch is committed, then the sketch is hidden.
- **ENV-11** Given geometry copied with Ctrl+C in sketch A, when sketch B is active and Ctrl+V is pressed, then copies appear in sketch B with their internal constraints and can be moved.
- **ENV-12** Given a fully constrained sketch, then its browser icon shows a lock; when one entity becomes under-constrained, then the lock disappears.
- **ENV-13** Given a sketch on the XZ origin plane, then its y axis points along world −Z (settle the table in 1.2 first). (to verify)
- **ENV-14** Given a sketch with an extrude built on it, when Redefine Sketch Plane is chosen from its right-click menu and another plane is picked, then the sketch and the extruded body are on that plane, as one undo step.

### 11.2 Palette, linetypes and display (PAL, COL)

- **PAL-01** Given nothing selected and Linetype > Construction on, when a line is drawn, then it is dashed construction geometry and bounds no profile.
- **PAL-02** Given selected normal curves, when **X** is pressed, then they become construction; pressing **X** again makes them normal.
- **PAL-03** Given a closed loop drawn as centerline geometry, then it bounds a profile; the same loop as construction bounds none.
- **PAL-04** Given a sketch with exactly one centerline and one closed profile, when Revolve starts, then the centerline is pre-selected as the axis.
- **PAL-05** Given Show Profile on, then each closed region is shaded translucent blue; when it is turned off, the shading disappears.
- **PAL-06** Given Show Constraints off, then no constraint badges are drawn; given Show Dimensions off, then no dimensions are drawn; given Show Projected Geometries off, then projected geometry is hidden but not deleted.
- **PAL-07** Given Show Points off, then curve end points are not drawn, but unconnected points still are.
- **PAL-08** Given Slice on and a body crossing the sketch plane, then the part of the body between the camera and the sketch plane is not drawn.
- **PAL-09** Given Sketch Grid off, then no grid is drawn; given Snap on, then picks snap to grid points.
- **COL-01** Given an under-constrained line, then it is solid blue; when its own position, direction and length become fully determined, then that line turns black while the other entities stay blue.
- **COL-02** Given Fix/UnFix applied to a circle, then the circle is green and cannot be dragged.
- **COL-03** Given projected geometry whose source is deleted, then it is drawn yellow and the sketch shows a warning in the timeline.
- **COL-04** Given a free line end, then it shows a white dot; given two lines sharing an end point, then the shared point shows neither dot nor badge.

### 11.3 Shared mechanics (MECH)

- **MECH-01** Given any drawing tool after a completed shape, then the tool is still active; when Enter is pressed with no value pending, then the tool ends.
- **MECH-02** Given a shape in progress, when Esc is pressed, then the shape in progress is discarded, committed geometry stays and the tool ends.
- **MECH-03** Given the Line tool after its first pick, when 50 is typed and Tab pressed, then the length box shows a lock at 50 mm, focus moves to the angle box, and the preview keeps 50 mm while following the cursor direction.
- **MECH-04** Given values typed into a tool's boxes, when the shape is completed, then each typed value exists as a driving dimension on that shape and the untyped values have no dimension.
- **MECH-05** Given a value box with focus, when **L** is typed, then the letter goes into the box and the Line tool does not start.
- **MECH-06** Given the cursor near a line's midpoint, then a triangle (midpoint) glyph shows, and the pick creates a Midpoint constraint.
- **MECH-07** Given the cursor over a circle, then its centre becomes a snap target; picking it makes the new point coincident with the centre.
- **MECH-08** Given the cursor on the interior of a curve, then a coincident glyph shows; the pick creates a point-on-curve constraint and does not split the curve. (no split: to verify)
- **MECH-09** Given Ctrl (Windows) or Cmd (macOS) held, when a point is picked near existing geometry, then it lands at the raw cursor position with no snap and no automatic constraint.
- **MECH-10** Given Shift held while hovering a line, when the user picks, then the point lands on the line's midpoint with a Midpoint constraint.
- **MECH-11** Given a rectangle tool mid-command, when another rectangle type is chosen in Contextual Options, then the tool switches type without ending.
- **MECH-12** Given one placed shape with its automatic constraints, when Ctrl+Z is pressed once, then the shape and all constraints created with it disappear together. (required by the one-command-one-undo rule)

### 11.4 Line and Midpoint Line (LINE, MLINE)

- **LINE-01** Given an active sketch, when **L** is pressed, then the Line tool starts.
- **LINE-02** Given the Line tool, when A, B and C are picked, then lines A–B and B–C exist sharing point B (no badge) and the tool waits for the next point after C.
- **LINE-03** Given a chain A–B–C, when A is picked again, then the loop closes on the shared point A, a closed profile appears, and the tool stays active with no chain in progress.
- **LINE-04** Given a chain in progress, when the Check icon is clicked or the user double-clicks, then the chain ends without a new segment and the tool stays active.
- **LINE-05** Given a chain in progress, when an existing point other than the chain start is picked, then the new end merges with it and the chain continues from it. (to verify)
- **LINE-06** Given a chain ending at E, when the user presses on E and drags, then a tangent-arc preview follows the cursor, crossing to the other side of the previous segment flips it, placing it creates an arc tangent to the previous line, and later picks draw lines again.
- **LINE-07** Given a rubber-band segment within the horizontal inference band, when picked, then a Horizontal constraint is created and its glyph shown; the same for Vertical.
- **LINE-08** Given a chained segment at 90° to the previous one, when picked, then a Perpendicular constraint is created at the corner.
- **LINE-09** Given 50 and 30 typed into the boxes of a first segment and Enter pressed, then a 50 mm segment at 30° from the sketch x axis exists with a 50 mm length dimension and the chain continues. (angle reference to verify)
- **LINE-10** Given a chain in progress, when Esc is pressed, then the placed segments remain and the rubber band is discarded.
- **MLINE-01** Given Midpoint Line, when P and then Q are picked, then a line from 2P − Q to Q exists whose midpoint is P.
- **MLINE-02** Given the Line tool active, when Midpoint Line is chosen in the Sketch Palette, then the tool switches without ending.

### 11.5 Rectangle (RECT)

- **RECT-01** Given **R**, when corner A is picked, 30 Tab 15 Tab typed and the lower-left quadrant picked, then a 30 × 15 rectangle extends from A into that quadrant with four shared corners, 2 Horizontal + 2 Vertical constraints and dimensions 30 and 15.
- **RECT-02** Given a 2-Point Rectangle placed by two picks only, then it has its H/V constraints, no dimensions, and can be resized by dragging a corner.
- **RECT-03** Given 3-Point Rectangle with picks A, B, C, then side AB has the length and direction of AB, the other side equals C's distance from line AB, and parallel/perpendicular constraints replace H/V.
- **RECT-04** Given Center Rectangle at the origin with 63 and 76 typed, then a rectangle centred on the origin with full-size dimensions 63 and 76 and construction diagonals exists and is fully constrained.
- **RECT-05** Given a rectangle corner picked on an existing point, then that corner is coincident with the point.
- **RECT-06** Given a construction axis chosen as the rectangle direction, when a 2-Point Rectangle is drawn, then its sides are parallel and perpendicular to that axis. (to verify)

### 11.6 Circle and Arc (CIRC, ARC)

- **CIRC-01** Given **C**, when a centre is picked, 40 typed and Enter pressed, then a Ø40 circle with a diameter dimension exists and the tool stays active.
- **CIRC-02** Given 2-Point Circle with picks A and B, then the diameter is |AB|, the centre is the midpoint of AB, and A and B lie on the circle (coincident when snapped).
- **CIRC-03** Given 3-Point Circle with three non-collinear picks, then the circle passes through all three; with collinear picks no circle is created. (collinear case to verify)
- **CIRC-04** Given 2-Tangent Circle, two non-parallel lines and radius 5 typed, when the user picks in one quadrant, then an R5 circle tangent to both lines lies in that quadrant with two Tangent constraints. (quadrant rule to verify)
- **CIRC-05** Given 3-Tangent Circle and three lines forming a triangle, then the circle is tangent to all three with three Tangent constraints.
- **CIRC-06** Given 2-Tangent Circle, when an arc is picked instead of a line, then the pick is rejected.
- **ARC-01** Given 3-Point Arc with picks S, E, M, then an arc from S to E through M exists, and S and E are coincident with the points they snapped to.
- **ARC-02** Given Center Point Arc with centre C, start S and 90 typed, then an arc of radius |CS| sweeping 90° from S in the direction of the cursor's motion exists. (direction to verify)
- **ARC-03** Given Tangent Arc started on the end of a line, then the arc is tangent to the line at that end (Tangent plus shared point) and a typed radius sets its radius.
- **ARC-04** Given 3-Point Arc whose third pick is where the Tangent glyph appears next to an adjoining line, then a Tangent constraint is created.

### 11.7 Polygon, Ellipse, Slot (POLY, ELL, SLOT)

- **POLY-01** Given Circumscribed Polygon with centre O, 10, Tab, 6 and a pick, then a hexagon whose edge midpoints are 10 from O (20 across flats) exists, rotated toward the cursor.
- **POLY-02** Given Inscribed Polygon with radius 10 and 6 sides, then every vertex is 10 from the centre.
- **POLY-03** Given Edge Polygon with picks P1 and P2, 5 sides and the cursor to the right of P1→P2, then a regular pentagon with edge P1P2 lies on that side.
- **POLY-04** Given any polygon, when one vertex is dragged, then the polygon stays regular (equal sides and angles). (to verify)
- **ELL-01** Given Ellipse with centre O, first axis 20 Tab 30 Enter, then 10 Enter, then an ellipse with semi-axes 20 (at 30°) and 10 exists with a centre point and two axis lines.
- **ELL-02** Given an ellipse, when its major axis line is deleted, then the ellipse remains.
- **SLOT-01** Given Center To Center Slot with centres 40 apart (angle 0) and width 10, then end arcs of diameter 10 with centres 40 apart exist and the straight sides are tangent to both.
- **SLOT-02** Given Overall Slot with end picks 50 apart and width 10, then the overall length is 50 and the arc centres are 40 apart.
- **SLOT-03** Given Center Point Slot with an end centre 20 from the slot centre and width 10, then the arc centres sit symmetrically at ±20 about the picked centre.
- **SLOT-04** Given Center Point Arc Slot with centre C, end centres at radius 30 sweeping 60° and width 8, then two concentric arcs of radius 26 and 34 joined by two end arcs of diameter 8 exist.

### 11.8 Spline, Conic, Point, Text (SPL, CON, PT, TXT)

- **SPL-01** Given Fit Point Spline with picks P1, P2, P3 and then the Check icon, then an open spline passing through P1, P2 and P3 exists and the tool stays active; Enter ends it.
- **SPL-02** Given a fit point spline in progress with at least three points, when the first point is picked again, then a closed periodic spline exists and bounds a profile.
- **SPL-03** Given an existing line, when the user presses on its end point and drags away to start a fit point spline, then after finishing a Tangent constraint ties the line and the spline.
- **SPL-04** Given a fit point spline, when it is right-clicked, then the menu offers Open/Close Spline Curve, Insert Spline Fit Point and Toggle Curvature Display, and not Insert Spline Control Point.
- **SPL-05** Given Control Point Spline just started, then the palette shows Spline Degree with Degree 5 selected and Degree 3 available.
- **SPL-06** Given a control point spline, then it passes through its first and last control points and in general not through the others.
- **SPL-07** Given a control point spline with N control points, when Insert Spline Control Point is used, then it has N + 1 control points and its shape is unchanged within linear tolerance.
- **SPL-08** Given a fit point with an active tangent handle, when the handle line is made horizontal, then the spline's tangent at that point is horizontal.
- **SPL-09** Given a selected control point spline of degree 3, when **Degree 5** is chosen under Change Spline Degree (palette or right-click), then the spline has degree 5, more control points, and the same shape within 1e-9; choosing **Degree 3** again gives back the original control point count and shape. (exactness: a DeuteriumCAD decision)
- **SPL-10** Given a control point spline of degree 5, when its degree is lowered to 3, then it has fewer control points, the same end points, and a shape close to the original.
- **SPL-11** Given a fit point spline, when Convert to Control Point Spline is chosen, then it is a control point spline with the same shape within 1e-9 and the same end point entities; its tangent handles are gone. (an extension)
- **SPL-12** Given a control point spline, when Convert to Fit Point Spline is chosen, then it is a fit point spline whose fit points lie on the original curve and that follows the original within a ten-thousandth of its size. (an extension)
- **SPL-13** Given a fit point with an active tangent handle, when the handle is made twice as long (symmetrically), then the tangent's direction is unchanged, its magnitude doubles and the curve around the point changes. (the weighting is a DeuteriumCAD decision)
- **SPL-14** Given a fit point, when Activate Curvature Handle is chosen, then a construction arc ending on the point and tangent to the (now active) tangent handle exists and the spline's curvature there is 1 / the arc's radius; making the arc tighter makes the curve bend more there; Deactivate Curvature Handle removes the arc and keeps the tangent handle. (the mapping to verify)
- **CON-03** Given a conic crossed by two lines, when the span between them is trimmed, then two conics remain, each on the original curve within 1e-9, each with rho in (0, 1) and guides from its ends to its apex. (the shape is a DeuteriumCAD decision)
- **CON-01** Given Conic Curve with start, end, vertex and Rho 0.5, then a parabolic arc tangent at its ends to the lines from each end to the vertex exists, with start, end and apex points.
- **CON-02** Given the Rho input, when a value ≤ 0 or ≥ 1 is entered, then it is rejected.
- **PT-01** Given Point, when three empty locations are picked and Enter pressed, then three sketch points exist and the tool ends.
- **PT-02** Given Point, when a line is picked, then the point gets a point-on-curve constraint to the line; points never bound a profile.
- **TXT-01** Given Text with Type Text, when two opposite corners are picked, ABC typed and OK clicked, then a text inside a four-line frame exists and two model parameters (text and height) appear in Parameters.
- **TXT-02** Given the Text dialog just opened, then Character Spacing is 0%, and Placement and Fit to Path show only for Text On Path.
- **TXT-03** Given Text On Path on a sketch arc, when the arc's radius changes, then the text follows the arc.
- **TXT-04** Given a text whose parameter nothing references, when Explode Text is used, then the text becomes plain sketch curves and both its parameters are deleted.
- **TXT-05** Given text in a sketch, when Extrude starts, then each glyph region can be picked as a profile.
- **TXT-06** Given a text in a sketch and the Select tool, when the cursor is over a glyph (inside its outline or on it), then the whole text is highlighted; when it is clicked, then the text is selected as one object, with its frame lines, and nothing else is.
- **TXT-07** Given a selected text, when its glyph is double-clicked, then the Edit Text dialog opens with the text's values; when it is right-clicked, then the menu offers Edit Text and Explode Text.
- **TXT-08** Given a selected text, when Delete is pressed, then the text and its frame are deleted (a text on a path leaves the path), as one undo step, and the text's height parameter is deleted with it when nothing uses it.
- **TXT-09** Given a text with its frame selected, when Copy and Paste (or Move/Copy with Create Copy) run, then a second text with the same content and style exists in a frame of its own, bound to that frame, with a height parameter of its own whose expression is the original's. (the parameter to verify)
- **TXT-10** Given Mirror or a pattern whose objects include a text frame, then every copy carries a text bound to its frame (a mirrored frame mirrors the text). (to verify)
- **TXT-11** Given Typeface Bold on a text, then every glyph is thicker than the regular text, its outlines are still closed loops that bound profiles, and turning Bold off restores the regular outlines.
- **TXT-12** Given the Font list, then the two fonts that come with the application and the installed fonts are listed; given a text whose font is not installed, then it is set in Ubuntu Light, a warning says so and the font name is kept.

### 11.9 Mirror and patterns (MIR, PAT)

- **MIR-01** Given selected curves and a sketch line as Mirror Line, when OK is clicked, then mirrored copies exist and each original–copy pair is tied by a Symmetry constraint about the line.
- **MIR-02** Given the Mirror Line field, when an arc is picked, then it is not accepted.
- **MIR-03** Given a sketch with exactly one valid centerline, when Mirror opens, then that centerline is pre-selected as the Mirror Line.
- **PAT-01** Given Circular Pattern of a circle about a Center Point with Angular Spacing Full and Quantity 6, when OK is clicked, then six instances 60° apart exist (the original plus five) with a pattern glyph at the centre.
- **PAT-02** Given a sketch pattern, when its glyph is double-clicked, then the dialog reopens with the current values, and changing Quantity updates the copies.
- **PAT-03** Given a pattern with Suppress on, when an instance's checkbox is cleared, then that instance disappears; when Suppress is cleared, all instances return.
- **PAT-04** Given Rectangular Pattern with no direction picked, then direction one is the sketch x axis and direction two is perpendicular to it.
- **PAT-05** Given Rectangular Pattern with Quantity 3 and Distance 20, then with Extent the instances sit at 0, 10, 20 and with Spacing at 0, 20, 40.
- **PAT-06** Given Circular Pattern with Angular Spacing Symmetric, Total Angle 90 and Quantity 3, then the instances sit at −45°, 0° and +45° relative to the original.

### 11.10 Project / Include (PROJ)

- **PROJ-01** Given an active sketch, when **P** is pressed, then the Project dialog opens with Selection Filter and Projection Link.
- **PROJ-02** Given Project with Projection Link checked and a model edge picked, when OK is clicked, then a purple, locked curve exists in the sketch; when the source edge later moves, the projected curve follows on recompute.
- **PROJ-03** Given Project with Selection Filter Bodies, then the body's silhouette is projected as closed profiles that can be extruded.
- **PROJ-04** Given a linked projection whose source was deleted, then the sketch shows a warning in the timeline and Manage Lost Projections offers Re-Link, Break Link and Delete Geometry; Break Link keeps the geometry in place without association.
- **PROJ-05** Given Intersect with Bodies and a body crossing the sketch plane, then a closed section profile is created; if nothing crosses the plane, nothing is created.
- **PROJ-06** Given Include 3D Geometry on an edge outside the sketch plane, then the new sketch curve lies at the edge's 3D position, not flattened.
- **PROJ-07** Given Intersection Curve, when the picked curve belongs to the active sketch, then the operation is refused.
- **PROJ-08** Given projected geometry, when it is dragged or a dimension tries to change it, then it does not move; it can still be the reference of a constraint or dimension.
- **PROJ-09** Given Auto project edges on reference on and the view normal to the sketch, when a dimension references a model edge, then the edge is projected first and the dimension attaches to the projection.

### 11.11 Modify tools (FIL, CHA, TRIM, EXT, BRK, SCL, OFF, BLD, MOV, DEL, CPY)

- **FIL-01** Given two lines meeting at a vertex, when Fillet picks the vertex and 5 is typed, then a tangent R5 arc replaces the corner, the lines end at the tangent points and a radius dimension of 5 exists.
- **FIL-02** Given two picked lines, then the preview's initial radius is proportional to the shorter line.
- **FIL-03** Given two parallel lines, then Fillet accepts them and joins them with an arc tangent to both. (shape to verify)
- **FIL-04** Given Fillet active, then each new pair can be filleted until Enter ends the tool.
- **CHA-01** Given Equal Distance Chamfer at a corner with distance 3, then the corner becomes a line from 3 along one line to 3 along the other, and editing one distance changes the other.
- **CHA-02** Given Two Distance Chamfer, when one distance is edited, then the other does not change.
- **CHA-03** Given Distance And Angle Chamfer, then one distance along the first picked line and one angle from that line are dimensioned.
- **TRIM-01** Given an active sketch, when **T** is pressed, then Trim starts.
- **TRIM-02** Given a line crossed by two other lines, when the cursor hovers between the crossings, then only that span previews (red) for removal; when picked, the span is removed and two new lines remain, each ending on a crossing line.
- **TRIM-03** Given a line with one crossing, when its end span is trimmed, then the same line entity is shortened and its new end lies on the crossing curve.
- **TRIM-04** Given a curve with no intersections, when it is picked with Trim, then the whole curve is deleted.
- **TRIM-05** Given Trim, when the user press-drags across three segments, then all three are trimmed.
- **TRIM-06** Given a circle crossed twice by a line, when one side is trimmed, then the circle is replaced by an arc ending at the two intersections.
- **TRIM-07** Given a control point spline crossed by two lines, when the span between them is trimmed, then two splines remain whose points lie on the original curve within 1e-9 and whose cut ends lie on the lines (point-on-curve constraints); a fit point spline trimmed the same way keeps its fit points on the kept spans and follows the original within a ten-thousandth of its size. (the exactness is a DeuteriumCAD decision)
- **EXT-01** Given a line whose extension meets another curve, when the cursor hovers near that end with Extend, then the added segment previews; picking extends the nearer end to the intersection.
- **EXT-02** Given a line whose extension meets nothing, when it is picked with Extend, then nothing changes.
- **EXT-03** Given an arc whose extension closes on itself, when it is extended, then a circle replaces it.
- **EXT-04** Given an open spline (or a conic) whose end, continued, meets a line, when Extend picks near that end, then the end moves onto the line along the curve's natural continuation (the end span's polynomial; the same conic), the rest of the curve is unchanged, and the new end is tied to the line. (the continuation is a DeuteriumCAD decision)
- **BRK-03** Given a spline or conic, when Break picks a point on it, then two curves joined by a coincident constraint reproduce it (within 1e-9 for control point splines and conics); a closed spline takes a second point (Enter: halfway round). (a DeuteriumCAD decision, after the split operation)
- **BRK-01** Given a line crossed by two lines, when Break picks it between the crossings, then the line becomes three curves split at the crossings, not at the pick point.
- **BRK-02** Given a curve with no intersections, when it is picked with Break, then nothing changes.
- **SCL-01** Given Sketch Scale with entities, base point P and factor 2, when OK is clicked, then the geometry is scaled by 2 about P.
- **OFF-01** Given **O**, a closed rectangle chain, One Side and Distance 3, when OK is clicked, then a rectangle offset by 3 exists with an offset dimension and offset glyphs on both chains.
- **OFF-02** Given Two Sides with Distance 1 = 2 and Distance 2 = 5, then offsets exist on both sides at 2 and 5; given Symmetric with Distance 2, both sides are at 2.
- **OFF-03** Given an offset, when its glyph is deleted, then the curves are no longer associated; when only its dimension is deleted, the association stays, and right-click glyph > Add Offset Dimension restores the dimension.
- **OFF-04** Given line–arc–line with Match Topology on, when offset inward by more than the arc radius, then the offset fails.
- **OFF-05** Given an offset with dimension 3, when the dimension is changed to 5, then the offset curves move to 5 from their parents.
- **OFF-06** Given an ellipse picked near an axis, then the offset is an ellipse; picked away from the axes, then the offset is a constant-distance oval.
- **BLD-01** Given Curvature Blend Curve (G2) and two open curves picked near the ends to join, then a curve joining them with curvature continuity at both joints exists.
- **MOV-01** Given selected sketch curves, when **M** is pressed, then Move/Copy opens with Sketch Objects and that selection.
- **MOV-02** Given Move/Copy with Create Copy ticked and a 90° Rotate, when OK is clicked, then the copies keep their internal constraints and a horizontal dimension of the originals is not copied.
- **MOV-03** Given geometry moved with Move/Copy inside a sketch, then no Move feature is added to the timeline.
- **DEL-01** Given a selected line with dimensions and constraints, when **Del** is pressed, then the line and every constraint and dimension attached to it are deleted.
- **DEL-02** Given a point-to-point coincidence, when Delete Coincident is chosen on the point, then the two points become independent.
- **DEL-03** Given any sketch edit, when Ctrl+Z is pressed, then it is undone; Ctrl+Y (Cmd+Shift+Z) redoes it.
- **CPY-01** Given a selected rectangle with width and height dimensions and a fixed corner, when Ctrl+C is pressed and then Ctrl+V in the same sketch, then a second rectangle with the same two dimensions (and the horizontal and vertical constraints) exists, it is not fixed, it is selected and Move/Copy is active on it; one Ctrl+Z removes it. (the Move/Copy start for sketch geometry to verify)
- **CPY-02** Given geometry copied in sketch A, when sketch B is the active sketch and Paste is chosen, then the copies are in sketch B at the same coordinates and sketch A is unchanged.
- **CPY-03** Given selected sketch geometry, when Ctrl+X is pressed, then it is removed together with its constraints and dimensions, the next Paste brings it back with them, and one Ctrl+Z restores the cut. (the details to verify)
- **CPY-04** Given a pasted copy of a dimension that is driven by a user parameter, when the parameter changes, then both dimensions change. (to verify)
- **CPY-05** Given no sketch is active and a body is selected, when Ctrl+C is pressed, then nothing is copied (DeuteriumCAD: the status bar says that only sketch geometry can be copied yet). (to verify)

### 11.12 Constraints (CST)

- **CST-01** Given Horizontal/Vertical and a line at 10° to the horizontal, when it is picked, then it becomes horizontal; a line at 80° becomes vertical.
- **CST-02** Given Horizontal/Vertical with free points P1 then P2, then P2 moves into line with P1.
- **CST-03** Given Equal with A, then B, then C, then A keeps its size and B and C take it, in one tool run.
- **CST-04** Given Concentric with arc A then arc B, then B's centre moves onto A's.
- **CST-05** Given Symmetry, when two points and then a line are picked, then the points become mirror images about the line.
- **CST-06** Given Curvature with a spline and a connected arc, then the joint becomes G2 continuous.
- **CST-07** Given Fix/UnFix on a line, then the line turns green and cannot be dragged; applying Fix/UnFix again releases it.
- **CST-08** Given Midpoint with a point and then a line, then the point sits at the line's midpoint and a triangle badge shows.
- **CST-09** Given a constraint tool after one constrained pair, then the tool stays active for the next pair until Esc.
- **CST-10** Given two lines selected, when the canvas is right-clicked, then only constraints valid for two lines are offered (for example Parallel, Perpendicular, Collinear, Equal).
- **CST-11** Given a constraint badge selected, when **Del** is pressed, then that constraint is deleted.
- **CST-12** Given a point-to-point coincidence, then no badge is drawn; given a point-on-curve coincidence, then the coincident badge is drawn.
- **CST-13** Given a fully constrained rectangle, when a conflicting Parallel or Horizontal is applied, then it is not added and a warning appears. (to verify)
- **CST-14** Given AutoConstrain on an under-constrained sketch, then a dialog of result tiles opens with the first selected and its suggestions drawn purple; OK adds them; a fully constraining result shows a lock.
- **SLV-01** Given a sketch of about 2000 curves coupled into one block that does not peel (a dimensioned truss, a braced grid), when it is solved, then it solves in under 100 ms (release: 19 ms and 60 ms) and its degrees of freedom, redundant equations and free entities are those the dense matrices give; a floor plan of walls of that size peels completely and solves in about 25 ms.
- **SLV-02** Given such a sketch, when a point is dragged, then each pointer move after the first of the gesture is solved in under 20 ms, at the positions a solve of that move alone gives (release: 2.1 ms for the truss, 3.7 ms for the braced grid, 9.9 ms for an imported drawing of 2000 lines after AutoConstrain and Auto Dimension); a constraint added or deleted during the drag holds from the next move.
- **SLV-03** Given a sketch whose positions are all dimensioned from the origin, then the dimensions do not couple the dimensioned outlines into one system (the origin is a constant).
- **SLV-04** Given an imported drawing of separate lines, when AutoConstrain and then Auto Dimension run, then the result is fully constrained with nothing redundant and it drags. On 2000 lines each takes under a second (release: 57 ms and 33 ms for 500 lines, 0.45 s and 0.16 s for 2000), adding the constraints and dimensions that deciding every candidate by a solve adds.

### 11.13 Dimensions (DIM)

- **DIM-01** Given **D**, then Sketch Dimension starts; after a dimension is placed the tool stays active until Esc.
- **DIM-02** Given Sketch Dimension and a line, when the cursor moves off the line along its normal and the user picks, then an aligned length dimension is placed and a value box opens holding the current length.
- **DIM-03** Given two points, when the cursor moves above or below them, then the preview is the horizontal distance; moved to the side, the vertical distance; right-click before placing offers Aligned.
- **DIM-04** Given Sketch Dimension, when one line and then a second, non-parallel line are picked, then a single angle dimension is created (not a length), measuring the sector where it is placed.
- **DIM-05** Given two parallel lines, then the dimension is their perpendicular distance.
- **DIM-06** Given a point and a line, then the dimension is the perpendicular distance from the point to the line.
- **DIM-07** Given a circle, then a diameter dimension results; given an arc, a radius; right-click before placing switches between Radius and Diameter.
- **DIM-08** Given a line and a circle, when Pick Circle/Arc Tangent is chosen before placing, then the distance is measured to the tangent point instead of the centre.
- **DIM-09** Given a centerline and a parallel line 10 away, then the dimension reads 20 (linear diameter).
- **DIM-10** Given the value box, when `d1/2` is typed and Enter pressed, then the dimension follows d1 at half its value and shows an `fx:` prefix.
- **DIM-11** Given the value box, when `Width=50` is typed, then a user parameter Width = 50 mm exists in Favorites and the dimension references it.
- **DIM-12** Given the value box, when an invalid expression is typed, then the text turns red and cannot be committed.
- **DIM-13** Given a dimension that would over-constrain the sketch, when it is placed, then a driven dimension is offered; accepting creates one shown in parentheses that does not drive geometry.
- **DIM-14** Given a driving dimension, when Toggle Driven is chosen, then it becomes driven and its geometry is free; Toggle Driving on a driven dimension that would over-constrain fails.
- **DIM-15** Given a placed dimension, when it is double-clicked, then its value box opens and Enter applies the new value.
- **DIM-16** Given dimension text dragged elsewhere, then only the text position changes.
- **DIM-17** Given any new dimension, then a model parameter named d<N> exists and appears in Change Parameters.
- **DIM-18** Given Scale entire sketch at first dimension on and a sketch without dimensions, when the first dimension is set to twice its measured value, then every entity of the sketch scales by 2 and the view fits the result if it left the screen.
- **DIM-19** Given an arc, then no arc-length dimension can be created; only radius or diameter.
- **DIM-20** Given a length or radius dimension, when 0 (or an expression that comes to 0, or a negative length) is entered, or a parameter it uses is set so that it comes to 0, then it is refused, the geometry stays and no undo step is left. (to verify)

### 11.14 Selection, dragging, marking menu, shortcuts (SEL, KEY)

- **SEL-01** Given a selected curve, when another is Ctrl-clicked (Cmd on macOS), then it is added; Ctrl-clicking a selected curve removes it; Shift-click only adds.
- **SEL-02** Given Window Selection, when the user drags left to right, then only entities fully inside are selected; dragging right to left also selects entities the box touches.
- **SEL-03** Given the canvas, when 1, 2 or 3 is pressed, then the selection mode becomes Window, Freeform or Paint.
- **SEL-04** Given overlapping entities under the cursor, when the left button is held, then a Select Other list with Depth and Parents tabs appears.
- **SEL-05** Given an under-constrained rectangle, when one side is dragged, then the side follows the cursor and the H/V and shared-corner relations stay satisfied.
- **SEL-06** Given a fully constrained entity, when it is dragged, then it does not move.
- **SEL-07** Given a selection, when Esc is pressed or empty canvas clicked, then the selection is cleared.
- **SEL-08** Given the marking menu in an active sketch, then the first ring shows Repeat last command, PressPull, Redo, Hole, Sketch, Move/Copy, Undo, Delete, and the Sketch sub-ring shows Finish Sketch, 2-Point Rectangle, Fit Point Spline, Project, Line, Offset, Sketch Dimension, Center Diameter Circle.
- **SEL-09** Given selected sketch lines, when the canvas is right-clicked, then the overflow menu contains Normal/Construction.
- **SEL-10** Given Marking menu gestures on, when the right button is pressed and the pointer moves 24 points or more towards a wedge within 0.3 s and the button is released, then that wedge's command runs, the ring is not shown and the view does not orbit (test `a_quick_flick_runs_the_wedge_it_points_to_and_does_not_orbit`; also in sketch mode, and the Sketch wedge opens the Sketch ring at the press). (DeuteriumCAD thresholds, to verify)
- **SEL-11** Given Marking menu gestures on, when the right button is held 0.3 s or longer before the pointer travels 24 points, then the drag orbits (as far as it does with the preference off) and nothing runs; a right-click, also a long one, opens the ring; a flick that returns to the press runs nothing (tests `a_slow_drag_orbits_and_runs_nothing`, `the_orbit_of_a_slow_drag_has_not_lagged_behind_the_pointer`, `a_right_click_still_opens_the_ring_with_gestures_on`, `a_flick_that_returns_to_the_press_runs_nothing`).
- **SEL-12** Given Marking menu gestures off (the default), then a right-drag always orbits, however quick, and runs no command (test `with_the_preference_off_a_right_drag_always_orbits`).
- **SEL-13** Given a wedge assigned to a registry command, then the ring shows its title there and a click or a flick runs it; a wedge that cannot run says so in the status bar (tests `a_wedge_can_run_any_command`, `a_flick_to_an_unavailable_wedge_says_so`).
- **SEL-14** Given Edit > Preferences, then the user can switch the gestures, assign each of the eight wedges from the search list and reset them to the defaults, and both settings are kept between runs; an unknown stored command falls back to the default item (tests `the_preferences_assign_and_reset_the_wedges`, `marking_menu_preferences_survive_a_restart`, the `marking_gesture` test for a slot whose command is gone, and `marking_menu_preferences_validate_and_reset` for `preferences.set`).
- **SEL-15** Given the Select tool, when the button is held still for a second on a line before the release (the pointer wandering a pixel), then the line is selected and nothing moves or leaves an undo step; held so with Shift on another line or an end point, it is added; with Ctrl on a selected line, it is taken out; on empty canvas a long press with Shift leaves the selection alone and without a key clears it, as a click does (test `sel_15_a_press_held_still_for_a_second_is_a_click`; egui ended the click after 0.8 s, and the press dragged the line by the pixel or dragged the point without selecting it). (DeuteriumCAD thresholds, to verify)
- **SEL-16** Given a line selected, when another is clicked with Shift let go in the frame of the release, or just before it, then it is added; Ctrl let go so toggles a line out or in; on empty canvas such a click keeps the selection (test `sel_16_shift_and_ctrl_count_when_let_go_with_the_button`).
- **SEL-17** Given the Select tool, when lines are clicked with the pointer wandering 1 to 3 pixels between press and release, then a click selects, Shift adds, Ctrl toggles and a plain click on empty canvas clears, and nothing is dragged (test `sel_17_a_click_that_wanders_a_few_pixels_still_selects`).
- **SEL-18** Given the Select tool, when a press on a line moves up to 6 points, then nothing moves; past 6 points the line follows the whole motion from the press; on empty canvas a window starts from the press only past 6 points, and Ctrl or Shift held at the press (let go before the window starts) or pressed during it and let go with the release makes it add to the selection (test `sel_18_past_the_threshold_a_drag_moves_a_curve_or_draws_a_window_from_the_press`).
- **KEY-01** Given an active sketch and no tool, when L, R, C, D, T, O, P and X are pressed, then Line, 2-Point Rectangle, Center Diameter Circle, Sketch Dimension, Trim, Offset, Project and Normal/Construction run respectively.
- **KEY-02** Given an active sketch, when **A** is pressed, then Appearance opens (no arc tool); **Q** starts Press Pull; **E** starts Extrude and finishes the sketch.
- **KEY-03** Given an active sketch, when **S** is pressed, then the searchable toolbox opens (DeuteriumCAD: Space by recorded design decision, see 10.9).
- **KEY-04** Given a text box with focus, when shortcut letters are typed, then they go into the box.

### 11.15 Profiles (PRO)

- **PRO-01** Given two overlapping circles, then three profiles exist (two crescents and the lens) without any trimming.
- **PRO-02** Given a rectangle with a circle inside, then two profiles exist, the ring and the disc; picking both in Extrude extrudes the whole rectangle.
- **PRO-03** Given exactly one profile in the sketch, when Extrude opens, then it is pre-selected; given several, none is.
- **PRO-04** Given Extrude open, when the sketch is picked in the browser, then all its profiles are selected at once.
- **PRO-05** Given Extrude with a profile selected, when that profile is picked again, then it is deselected (and with nothing selected the Extrude has no profile, it does not fall back to all).
- **PRO-06** Given a closed loop of construction lines, then it is not a profile.
- **PRO-07** Given an open chain of lines, when Extrude Type is Thin Extrude, then the open chain is accepted.
- **PRO-08** Given two rectangles in the active sketch and the Select tool, when the pointer rests inside one, then that profile is tinted in the hover colour; when it is clicked, then it is selected and tinted in the selection colour ("1 profile"); Shift+click adds the other, Ctrl+click takes the first away; a click on empty canvas clears them.
- **PRO-09** Given the pointer on a side of a rectangle, then the side is hovered and selected, not the profile; a plain click on a curve drops the selected profiles, a Shift+click inside a profile adds it to the selected curves.
- **PRO-10** Given a profile selected in the active sketch, when `E` is pressed, then an Extrude of that profile starts and does not wait for a profile.
- **PRO-11** Given an Extrude waiting for one of three profiles, when two are clicked with Shift held, then nothing is computed and both are tinted selected; when Shift is released, then the Extrude takes both and its preview runs once (one undo step).

### 11.16 3D sketch and preferences (3D, PREF)

- **3D-01** Given 3D Sketch checked and Line started, then the 3D Sketch Manipulator appears at the origin with XY active; Alt cycles planes, Tab cycles rotation handles, Up Arrow locks XY to change Z.
- **3D-02** Given 3D Sketch on, when a point is placed on the manipulator's YZ plane, then the sketch point lies off the sketch's original plane.
- **3D-03** Given a 3D sketch, then Polygon, Slot and the Modify tools are not offered (not in the 3D tool list).
- **PREF-01** Given Auto hide sketch on feature creation off, when an Extrude uses the sketch, then the sketch stays visible.
- **PREF-02** Given Allow 3D sketching of lines and splines on, when a new sketch is created, then its 3D Sketch option starts on.
- **PREF-03** Given Scale entire sketch at first dimension off, when the first dimension is added, then only the dimensioned entity changes.
- **PREF-04** Given Auto look at sketch Off, when Edit Sketch is used, then the camera does not move.

---

## 12. Open questions

### 12.1 Behaviour to settle

Settle these before relying on them. The fastest way to settle most of them
is a hands-on session plus a check that, after each shape is drawn through
the UI, lists the sketch's curves, constraints and dimensions (`sketch.info`).

- **Inference**: the full list of inferred constraint types, the snap
  distance, dashed alignment (track) lines, parallel inference, intersection
  snapping, and whether Ctrl/Cmd suppression is part of the target.
- **Line**: the angle reference of the value box; what a typed angle creates;
  how a drag-arc is completed (release or pick); a perpendicular arc variant;
  picking an existing point other than the chain start; zero-length picks.
- **Constraint sets created by tools**: Center Rectangle (diagonals and how
  the centre is tied), 3-Point Rectangle (counts), polygons (Polygon
  constraint only, or a construction circle too), slots (centre line, equal,
  tangency), ellipse axis lines (construction?), Midpoint Line (midpoint
  constraint; full or half length).
- **Tool details**: polygon default side count and limits; the
  construction-axis rectangle option; one or two Esc presses; spacebar
  repeat; units and expressions in value boxes; Center Point Arc sweep
  direction; 2/3-Tangent Circle solution choice.
- **Environment**: sketch axes on each origin plane and the effect of Z-up;
  what Look At shows in Z-up; camera on Edit and on Finish; the default
  of Auto look at sketch; timeline roll-back during Edit Sketch; the panel
  list of the Sketch tab (is there an AUTOMATE panel?); a Finish button in
  the palette; the palette's Snap default; the Grid Settings dialog and how
  it relates to the palette options.
- **Preferences**: defaults of both auto-project options, Allow 3D sketching,
  Scale entire sketch at first dimension (and its conditions and scaling
  centre), and the UI label of the dimension-edit-on-create switch.
- **Modify tools**: constraints created by Trim, Extend, Break and Fillet;
  several fillets in one run; fillets between parallel lines; how Offset picks
  the side, closes corners, and whether Chain Selection is a field;
  how Move/Copy resolves constraint conflicts; Sketch Scale's effect on
  dimensions; undo granularity inside repeating tools.
- **Constraints and dimensions**: which entity moves for Coincident, Tangent,
  Parallel, Perpendicular, Collinear and Midpoint; the over-constraint dialog
  wording and the conflicting-constraint warning; the orientation items of
  the right-click menu; the `fx:` prefix; Esc in the value box; how the linear
  diameter is triggered for non-centerline lines; spline dimensions.
- **Selection**: Shift versus Ctrl; the freeform direction rule; double-click
  chain selection; window outline styles; hover and selection colours; which
  entities move when dragging.
- **Marking menu**: the exact items with sketch geometry selected and while a
  tool runs.
- **Text**: default font and height; the edit command label; whether there
  is an angle field; how several texts on one path are created.
- **Patterns**: "Angular Spacing" versus "Type"; a flip control; whether
  Quantity counts the original; what deleting the pattern glyph does.
- **Projection**: the default of Projection Link; the Break Link menu item;
  whether Intersect, Include 3D Geometry and Project To Surface stay linked;
  the menu order; where Spun Profile sits.
- **Splines and conics**: closing a control point spline; conversion between
  spline kinds (DeuteriumCAD offers it as an extension); which degrees Change
  Spline Degree lists and whether raising keeps the shape exactly; the
  mapping from a curvature handle arc to the curvature and from a tangent
  handle's length to the tangent's weight; the shape of a spline extension;
  curvature comb defaults; default Rho; whether the conic guide lines are
  real entities.
- **Blend Curve**: whether the source curves are trimmed; which end of a
  curve is joined; which curve types (fit point splines, model edges) a
  blend accepts.
- **Delete**: deleting a shared end point or the projected origin.

### 12.2 Points with two candidate behaviours

| Topic | Candidates |
|-------|------------|
| AutoConstrain location | **Sketch > Constraints** or **Sketch > Automate** |
| Finish Sketch colour | the tab and button highlighted blue, or a green Finish Sketch button |
| Palette section name | **Feature Options** or **Contextual Options** |
| Multi-select modifier | Ctrl/Cmd toggles and Shift adds, or Shift and Ctrl/Cmd both simply select several items |
| Freeform selection | clockwise/counter-clockwise or left-to-right/right-to-left decides enclosed versus crossing |
| Auto project geometry label | "on active sketch plane" or "not in the active sketch plane" |
| Third origin plane name | **XZ** (as in the browser) or **ZX** |
| Centerline display | dash-dot, or dashed orange exactly like construction |
| Slot names | **Center To Center** or **Center to Center**; **Three Point** or **3 Point** |
| Rectangle inputs | "width and height", "length, width" or "first distance, second distance" |
| Text angle | a text angle field besides the frame's rotation, or none |
