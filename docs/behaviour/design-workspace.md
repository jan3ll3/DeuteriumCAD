# Behaviour specification: the Design workspace toolbar, its tabs and the 3D view

How the Design workspace is organised: the toolbar tabs, the panels of
each tab and the order of their dropdown menus, the contextual SKETCH and
FORM tabs, the navigation bar's display settings, the dialog every
tool opens (section 10, DLG-xx) and the navigation gizmo in the canvas's
top-right corner (section 11, NAV-xx). The individual tools are specified
elsewhere: `sketch.md` (SKETCH), `solid-create.md` (SOLID > CREATE),
`solid-modify-construct.md` (MODIFY, CONSTRUCT, INSPECT), `mesh-to-cad.md`
(MESH), `insert-svg-dxf.md` (INSERT); SURFACE and FORM tools in
`surface.md` and `form.md`.

Statements marked (to verify) are provisional: settle them before a test
pins them down.

## 1. Tabs

- The Design workspace toolbar has a row of tabs above the panels: SOLID,
  SURFACE, MESH, SHEET METAL, PLASTIC, UTILITIES. PLASTIC appears only
  with its extension. An ASSEMBLY tab may take the components and joints
  off SOLID.
- A tab keeps its own pinned commands; switching tabs never changes the
  selection or the active command (to verify).
- Contextual environments replace the tab row with a single highlighted tab
  and a FINISH button at the right end:
  - SKETCH while a sketch is edited (Finish Sketch);
  - FORM while a form (subdivision) body is edited, entered with Create Form
    (Finish Form);
  - also FLAT PATTERN, BASE FEATURE (Finish Base Feature).
- Panels run left to right on every modelling tab: CREATE, MODIFY, ASSEMBLE,
  CONSTRUCT, INSPECT, INSERT, SELECT. Each panel shows a few pinned
  icons and its title with a ▾ that opens a dropdown listing every command of
  the panel. Commands can be pinned to the toolbar from their
  three-dot menu.

## 2. SOLID tab

See `solid-create.md` 0.1 (CREATE) and `solid-modify-construct.md` 0.1
(MODIFY, CONSTRUCT, INSPECT) for the menu orders. ASSEMBLE, INSERT and
SELECT order (to verify):

- ASSEMBLE: New Component, Joint, As-built Joint, Joint Origin, Rigid
  Group, Drive Joints, Motion Link, Enable Contact Sets, Enable All
  Contact, Motion Study.
- INSERT: Insert Derive, Decal, Canvas, Insert Mesh, Insert SVG, Insert
  DXF, Insert Catalogue Component (a supplier's online part catalogue),
  Insert a manufacturer part.
- SELECT: Window Selection, Freeform Selection, Paint Selection, Selection
  Priority (Select Body Priority, Select Face Priority, Select Edge
  Priority, Select Component Priority), Selection Filters, Select Other
  (hold the left button), Invert Selection.

Pinned SOLID icons (default layout): CREATE: Create Sketch,
Extrude, Revolve, Hole, Pattern; MODIFY: Press Pull, Fillet, Chamfer, Shell,
Combine; ASSEMBLE: New Component, Joint; CONSTRUCT: Offset Plane; INSPECT:
Measure; INSERT: Insert Mesh; SELECT: Select.

## 3. SURFACE tab (order to verify)

- CREATE: New Component, Create Sketch, Create Form, Create Base Feature,
  Derive, --, Extrude, Revolve, Sweep, Loft, Ruled, Patch, Offset, Fill,
  --, Thicken, Boundary Fill, --, Pattern ▸ (Rectangular Pattern, Circular
  Pattern, Pattern on Path), Mirror.
  Pinned: Create Sketch, Extrude, Revolve, Sweep, Loft, Patch, Offset.
- MODIFY: Press Pull, Fillet, Chamfer, Trim, Extend, Stitch, Unstitch,
  Reverse Normal, Untrim, Scale, Combine, Offset Face, Replace Face, Split
  Face, Split Body, Silhouette Split, Move/Copy, Align, Delete, Physical
  Material, Appearance, Manage Materials, Change Parameters, Compute All.
  Pinned: Trim, Extend, Stitch, Unstitch, Reverse Normal.
- ASSEMBLE, CONSTRUCT, INSPECT, INSERT, SELECT as on SOLID.

## 4. MESH tab

Specified in `mesh-to-cad.md`: INSERT, PREPARE, MODIFY, INSPECT; plus
CREATE (Create Face Groups, Tessellate) and the shared ASSEMBLE, CONSTRUCT,
INSERT and SELECT panels. DeuteriumCAD adds Lattice Infill and Surface
Texture to CREATE: they take a solid body and make only a mesh body, so they
are not on SOLID.

## 5. UTILITIES tab (to verify)

- MAKE: 3D Print, Manufacture (send to Manufacture workspace). DeuteriumCAD's
  3D Print is **Export Mesh**: a tool dialog (Bodies, Format STL binary /
  STL ASCII / OBJ / 3MF, Units mm / cm / in, Refinement Low / Medium / High /
  Custom with the surface and normal deviation, the number of triangles)
  whose OK opens the Save dialog; Render follows it. There is no export
  tool on the MESH tab.
- ADD-INS: Scripts and Add-Ins, an add-in store.
- UTILITY: Compare (two designs or versions), Validate (direct-modelling
  designs), Find Similar Components, Change Parameters, Compute All.
- DeuteriumCAD adds: Agent (the MCP bridge status); `deuteriumcad-mcp` is the
  scripting interface.

## 6. FORM contextual tab (subdivision environment)

Entered with CREATE > Create Form; the timeline gets a Form feature and the
toolbar shows only FORM until Finish Form.

- CREATE: Box, Plane, Cylinder, Sphere, Torus, Quadball, Pipe, Face,
  Extrude, Revolve, Sweep, Loft.
- MODIFY: Edit Form, Insert Edge, Subdivide, Insert Point, Merge Edge,
  Bridge, Fill Hole, Erase And Fill, Weld Vertices, UnWeld Edges, Crease,
  UnCrease, Bevel Edge, Slide Edge, Pull, Flatten, Match, Interpolate,
  Thicken, Freeze, UnFreeze, Delete.
  Pinned: Edit Form, Insert Edge, Subdivide, Crease.
- SYMMETRY: Mirror - Internal, Circular - Internal, Mirror - Duplicate,
  Circular - Duplicate, Clear Symmetry, Isolate Symmetry.
- UTILITIES: Display Mode (Box, Control Frame, Smooth; keys Ctrl+1, 2, 3),
  Repair Body, Make Uniform, Convert, Enable Better Performance.
- CONSTRUCT, INSPECT, INSERT and SELECT as on SOLID; FINISH FORM at the
  right end.

## 7. Navigation bar and display settings

Bottom centre of the canvas, left to right: Orbit ▾ (Free Orbit,
Constrained Orbit), Look At, Pan, Zoom, Zoom Window, Fit, Display Settings
▾, Grid and Snaps ▾, Viewports ▾.

Display Settings ▾:

- Visual Style ▸: Shaded, Shaded with Hidden Edges, Shaded with Visible
  Edges Only, Wireframe, Wireframe with Hidden Edges, Wireframe with Visible
  Edges Only.
- Environment ▸ (lighting presets), Effects ▸ (Ground Shadow, Object
  Shadow, Ambient Occlusion, Anti-aliasing, Reflections, Texture).
- Object Visibility ▸: All Analysis, All Joints, All Contact Sets, Origins,
  Component Origins, Construction: Planes, Axes, Points; Sketches, Sketch
  Dimensions, Bodies, Mesh Bodies, Canvases, Decals, Center of Mass
  (exact list to verify).
- Camera ▸: Orthographic, Perspective, Perspective with Ortho Faces.
- Ground Plane Offset, Enter Full Screen.

Viewports ▾: Single, Multiple (four views: top, front, right, home),
Synchronize.

## 8. DeuteriumCAD mapping

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| Tab row (1) | `ui::RibbonTab`: SOLID, SURFACE, MESH, UTILITIES; SHEET METAL and PLASTIC are not shown (no tools); contextual SKETCH and FORM. The tabs stand in the menu bar's row, after the menus, to keep the header compact (decision, Janelle 2026-10-13) | PARTIAL |
| Panels and dropdowns (2, 3, 5) | `ui::model_ribbon` builds each tab from tables of `ToolEntry` (`ui_design.rs`); every command of sections 2 to 6 is listed in its panel's dropdown in that order, unavailable ones disabled with "(not available yet)"; SOLID > CREATE adds a Mechanical ▸ group (Spur Gear, ISO bolt, nut, washer) after Pipe | OK (layout) |
| Commands behind the entries | the existing `cad-api` commands; see `docs/feature-checklist.md` for what each entry still lacks | PARTIAL |
| FORM tab (6) | Create Form enters the FORM contextual tab; Finish Form leaves it | see `form.md` |
| Navigation bar and display settings (7) | `navbar.rs`: Orbit with its ▾ (Free / Constrained Orbit), Look At, Pan, Zoom, Zoom Window, Fit, Display Settings ▾ (the six visual styles, Object Visibility, Camera with Perspective with Ortho Faces), Grid and Snaps ▾ | PARTIAL (no Environment, Effects, Ground Plane Offset, Full Screen or Viewports) |
| Navigation gizmo (11) | `view_gizmo.rs`, see 11.2 | OK (in review) |

## 9. Acceptance statements

- **DW-01** In model mode the tab row shows SOLID, SURFACE, MESH, UTILITIES
  in that order; clicking a tab shows its panels.
- **DW-02** Every panel of SOLID and SURFACE has a title with ▾ that opens
  a menu listing the panel's tools in the order of sections 2 and 3; a tool
  DeuteriumCAD lacks is listed disabled with "(not available yet)".
- **DW-03** A pinned icon and its menu entry run the same command.
- **DW-04** Create Form shows the FORM tab alone with FINISH FORM; Finish
  Form returns to the tab the user came from.
- **DW-05** While a sketch is edited only the SKETCH tab shows.

## 10. Tool dialogs

How a tool's dialog behaves, the same for every tool of every tab
(SOLID, SURFACE, MESH, ASSEMBLE, CONSTRUCT, INSPECT, INSERT, SELECT),
whichever way it is started. `solid-modify-construct.md` 0.2 and 0.3 hold
the details of selection inside commands; this section is the contract
DeuteriumCAD implements once for all of them.

### 10.1 Target behaviour

- **The dialog opens at once.** A command started from the toolbar, a
  panel menu, its shortcut, the toolbox search or the marking menu opens
  its dialog, whether or not something is selected; with a
  selection that fills its inputs the preview shows straight away.
- **Pre-selection** fills the first selection input that accepts it (edges
  then `F`: Fillet on those edges; a face then `Q`: Press Pull on the face)
  (to verify). An input whose filter is bodies takes the body of a face
  or an edge picked on the canvas (the canvas highlights the whole body
  under the pointer).
- **Layout:** the command name as the title; a row per input; selection
  inputs show an arrow and **Select** while empty (required ones marked) or
  **N selected** with a clear (×) button; the active input is highlighted;
  the values; OK and Cancel at the bottom (to verify;
  `solid-modify-construct.md` 0.2).
- **Selection while a command runs:** clicks on the canvas go to the active
  input; the input's filter decides what can be picked; a click on a held
  entity removes it, Ctrl toggles, Shift adds (to verify;
  `solid-modify-construct.md` 0.3). A satisfied single-pick input hands
  the focus to the next one (to verify); window and freeform selection
  work inside an input.
- **OK** (or Enter) commits one feature, one undo step; **Cancel** (or Esc)
  discards everything the command did (to verify;
  `solid-modify-construct.md` 0.2).
- The status bar (or the tooltip of the input) says what the active input
  wants.

### 10.2 DeuteriumCAD mapping

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| One dialog contract | `crate::tool_dialog`: the tool table (`tool_dialog/table.rs`: command, title, fields in the order of the spec, values, when it runs); `start` is the one path every entry point takes (`dialogs::run_named`, `ui_design::run_app`, the keymap, the marking menu) | OK |
| Selection inputs | `tool_dialog::selection_row` (label, what it holds, ×), shared by the waiting dialog (`selector::Pending`), the feature's dialog (`Dialog::FeatureEdit`: its own fields and those of the tool run, `ToolRun`), Measure, the material windows and the analysis dialogs | OK |
| Pre-selection | `tool_dialog::prefill`: each field in order takes what it accepts as it is, then a body field the faces and edges left over as their bodies; the rest is left out with a note | OK |
| Preview and edits | filled, a previewing tool runs its command; a field the feature cannot change itself runs it again from the dialog's undo depth with the values changed since (`tool_dialog::rerun`); the feature keeps its id | OK |
| Tools that run on OK | Remove, Delete, Interference, Compare, New Component, Create Base Feature, Sensor, Lattice Infill, Surface Texture, Export Mesh (its values are lists and numbers; `crate::export_mesh`, a form over `io.export` with a live triangle count; OK opens the Save dialog); an analysis without its input (Curvature Comb's edges, Deviation's mesh) | OK |
| FORM tools | their command forms on the cage picks of the Edit Form environment (OK / Cancel) | PARTIAL |
| Create Sketch, Create Form, file choosers, display toggles | a plane pick, an environment, native file dialogs, toggles: no dialog (listed with the reason in `design_audit_tests::NO_DIALOG`) | OK |
| A first run that fails | the waiting dialog keeps its fields, says why without the command layer's "(feature N kept in the timeline …)" (the run was taken back: `wording::rolled_back`), and holds the options that fix it (`tool_dialog/table.rs`: Rib / Web Flip Direction, Extent Type, Depth; Hole Flip Direction; Stitch Tolerance; Silhouette Split View Direction), which run it again when changed | OK |
| Choice wording | the standard words for the choices (`wording::choice`: One Side, New Body, Equal Distance, Pin-Slot, To Next…), the command's value behind them; enums of the waiting dialog chosen from lists (`table::choices`: Combine Operation, Sensor Quantity, Rib Extent Type, Silhouette View Direction); messages without the API's categories and argument names (`wording::for_user`) | OK |

### 10.3 Acceptance statements

- **DLG-01** Every tool with an input opens its dialog at once from every
  entry point (ribbon button, panel menu, keyboard shortcut, command
  search, right-click marking menu), also when the selection would let it
  run straight away. The entries without one are listed with the reason.
- **DLG-02** The dialog shows the tool's title, a row per selection field
  (its label; what it holds: **Select** while empty, a body's name, "3
  faces", "2 bodies", the plane's name; an × while it holds something),
  the tool's values, a line saying what the active field wants, **Clear
  All**, **OK** and **Cancel**. (to verify)
- **DLG-03** The status bar says what the active field wants ("Split Body:
  select the body to split (a face or an edge of it will do)"), and why a
  pick or a run was refused.
- **DLG-04** OK is off until every required field holds enough (a field
  that another may stand in for, as Shell's faces or body, counts as
  filled when the other is). Enter is OK when OK is on, no pick is pending
  (Shift picks, a plane pick) and no text box has the keyboard.
  (to verify)
- **DLG-05** Cancel and Esc take everything back: no feature, no undo step,
  and the selection the tool started with is selected again. (to verify)
- **DLG-06** OK keeps the result as one undo step, however many times the
  preview ran. (to verify)
- **DLG-07** The selection the tool starts with goes into the first field
  that takes it: bodies into a body field, faces and edges into a faces or
  edges field, a sketch into a sketch field, a construction plane or a
  planar face into a plane field. In a body field a face or an edge stands
  for its body when no later field takes it as it is, or when the field
  would stay empty otherwise (to verify: a face standing for its body in
  pre-selection).
- **DLG-08** What fits no field is left out and the dialog and the status
  bar say so ("left out 2 edges (Split Body takes …)"), with the reason
  when it is the wrong kind (an open edge for Fillet, a solid for a field
  of surface bodies). (to verify)
- **DLG-09** While a tool dialog is open every click in the viewport goes
  to its active field and never changes the selection; a click on a face
  or an edge in a body field takes the body, which the viewport lights
  whole under the pointer; a body's row in the browser (a sketch's row or
  timeline chip for a sketch field) goes into the field the same way.
- **DLG-10** Clicking a field makes it the active one; a field of one item
  that is filled hands the clicks to the next field still empty.
  (to verify)
- **DLG-11** Filled, a previewing tool runs at once. A change to a field the
  feature cannot change by itself (Split Body's body, Combine's tools,
  Move's bodies) runs the command again from where the dialog started, with
  the values typed and the handles dragged since; the feature keeps its id.
  (to verify)
- **DLG-12** A field's × empties it: a required field emptied takes the
  preview away (the dialog waits for it again, OK off); Clear All empties
  every field. (to verify)
- **DLG-13** The viewport shows what the fields hold in the selection colour
  (a body tinted whole, faces and edges as when selected) and what a click
  would take in the hover colour; the selection made before the tool stands
  aside.
- **DLG-14** Window, Freeform and Paint selection in a tool dialog fill its
  active field (what the field takes; Ctrl takes away), Invert Selection
  gives a body field the bodies it does not hold and Select All every
  visible body; `Del` deletes nothing while a tool dialog is open.
  (to verify, apart from window selection in an input)
- **DLG-15** The tools that run on OK (Remove, Delete, Interference, Compare,
  New Component, Create Base Feature, Sensor, Lattice Infill, Surface
  Texture, Export Mesh) hold their fields until OK; Interference with its
  field empty checks every visible body, New Component makes an empty
  component, Export Mesh starts with the selected bodies, else every visible
  body. (to verify)
- **DLG-16** The windows that hold a selection follow the contract: Measure's
  Selection 1 and 2 (an × each, Clear Selection; the selection Measure
  starts with is measured), the Physical Material and Appearance windows'
  Bodies field and an analysis dialog's Bodies field (none: every visible
  body), each filled by clicks in the viewport while it is open.
  (to verify)
- **DLG-17** A tool whose first run fails stays a waiting dialog with
  nothing made; it says why, never that a feature was kept in the timeline,
  and it shows the options that put the run right (a Rib's Flip Direction,
  Extent Type and Depth, a Hole's Flip Direction, Stitch's Tolerance,
  Silhouette Split's View Direction); changing one runs it again.
  (decision; `recovery_tests.rs`)

### 10.4 Where dialogs and windows open, and Esc

**Target.** A command's dialog opens at the top right of the canvas, under
the navigation gizmo; one command runs at a time (to verify); Esc cancels the
running command (10.1). Change Parameters and Scripts and Add-Ins are
dialogs of their own (placement to verify).

**DeuteriumCAD** (decision, 2026-10-13, Janelle's group A of the UI audits):

- Every tool dialog and tool-like window opens at the top right of the
  viewport, under the view buttons (`tool_dialog::dialog_corner`), placed
  each frame by `crate::dock::place`: the tool dialogs (waiting and
  feature), Parameters, the command forms (FORM options, Drive Joints,
  Motion Link, the command search's forms), Rename, Keyboard Shortcuts,
  Measure, the analysis dialogs, the Interference results, Physical
  Material / Appearance / Manage Materials, Scripts and Add-Ins,
  Configurations, Dependencies, Feature Statistics, Selection Priority,
  Selection Filters, Motion Study, Edit Form, the sketch dialogs (Move/Copy,
  Project, the patterns, Text) and Insert SVG / DXF. They do not drag.
- Several at once stand in columns: in the order they opened, each goes
  under the windows of the first column it fits (the right-hand one first;
  a column takes a window no wider than it, the leftmost may widen); when
  none has room a new column starts to the left. No window covers another
  until the viewport has no room for another column; a window moves only
  when one opened before it closes or changes size. The tool
  dialogs and Parameters share one slot (`CadApp::dialog`), so of those one
  is open at a time: one command runs at a time.
- **Esc** closes the window opened last, as its Cancel or close button does
  (`dock::escape`): a tool dialog takes back its preview, Draft's pull pick
  ends first, Motion Study puts the design back, Measure ends. A sketch
  dialog or Insert SVG / DXF takes the Esc for its tool as before. Before the
  windows: a manipulator or selection drag, the command search, Insert SVG /
  DXF, the marking menu, a navigation-bar tool. After them: a plane pick,
  the sketch tool, FORM picks, then the selection.
- Preferences, Document settings, Document recovery, About, the
  confirmations and the library dialogs stay centred; Esc closes them too.
  Menus, popups, the marking menu, tooltips and the command search are not
  windows of the dock.

**Acceptance statements** (`window_tests.rs`):

- **DLG-18** Each window above opens inside the viewport, its right edge on
  the viewport's margin, under the view buttons: never over the ribbon, the
  browser or the timeline.
- **DLG-19** Windows open together do not overlap; Esc closes the newest
  first, then the one before, the tool dialog with Cancel's effect; with no
  window open Esc clears the selection.
- **DLG-20** A sketch dialog opened last takes Esc for its tool and the
  sketch stays active; the next Esc closes the window opened before it.
- **DLG-21** No glyph the windows paint is missing from the fonts (egui's
  defaults: no font files are added), so none is drawn as an empty box.

## 11. Navigation gizmo

The widget in the canvas's top-right corner that shows how the model is
turned and changes the view with a click. It replaces the view cube, and
the XYZ triad that stood in the canvas's bottom-left corner (Janelle,
2026-10-14; in review: she sees and uses it before approving it).

### 11.1 Target behaviour

**Layout.** A square of about 125 points (`BOX`, 124) pinned by its
top-right corner at the canvas margin, holding from the middle out:

- **The axes.** The three world axes turned with the camera, as an
  orthographic camera draws them through the orbit pivot: X red, Y green,
  Z blue (the colours of the origin axes in the 3D view). The positive end
  of each axis is a solid circle with its letter (X, Y, Z) in a dark ink
  taken from the canvas colour, joined to the centre by a short spoke. The
  negative end is a fainter circle (its colour mixed into the canvas, with
  a rim of its colour), smaller, without a spoke and without a letter.
- **The corner patches.** Eight small rounded squares (about 7 points) at
  the corners of the cube the axes span (±X ±Y ±Z), a little inside it
  (`CORNER_AT`, 0.78 of the axis length), so they sit between the circles
  and the arrows. They are a quiet neutral grey with a thin dark rim,
  quieter than the axis ends, so the axes still read first.
- **Depth.** The circles and the patches are drawn back to front by where
  they lie: an end or patch facing the viewer lies over those behind it,
  and a click takes the one on top. Ends and patches turned away from the
  viewer are a little darker.
- **The home button** (a house) in the top-left corner and **the menu
  button** (▾) in the bottom-right corner, always shown.
- **The 90° arrows**, shown only while the pointer is over the gizmo: four
  straight arrows (▲ above the axes, ▼ below, ◀ left, ▶ right) and two
  curved arrows on an arc at the top right, the one nearer ▲ turning
  counter-clockwise, the one nearer ▶ clockwise.

**Hover.** While the pointer is anywhere over the gizmo's square (the axes,
the arrows, the buttons or the space between them) a subtle round backdrop
disc appears behind the axes and the arrows show; both fade in and out
over 0.15 s, and the corner patches brighten with them. The circle, patch
or arrow under the pointer is highlighted: a circle turns lighter with a
white rim, a patch and an arrow turn white. A negative end under
the pointer grows to the size of a positive end and shows its label (−X,
−Y, −Z, with a minus sign). Over the home or menu button nothing on the
axes is highlighted. While the gizmo is dragged or a menu is open nothing
is highlighted.

**Clicking an end** looks at the model from that side, animated, keeping
the orbit pivot and the distance:

| End | View | Looking along | Up on the screen |
|-----|------|---------------|------------------|
| −Y | Front | +Y | +Z |
| +Y | Back | −Y | +Z |
| +X | Right | −X | +Z |
| −X | Left | +X | +Z |
| +Z | Top | −Z | +Y (the front at the bottom) |
| −Z | Bottom | +Z | −Y (the front at the top) |

These are the standard views of the gizmo's view menu and of the menu
bar's View menu. Clicking the end of the side the view already looks from (to within 0.5°)
turns to the opposite side: from Front, the −Y circle (in the middle, on
top of +Y) gives Back.

**Clicking a corner patch** turns, animated and keeping the pivot and the
distance, to the isometric view from that corner: looking from the corner
(±1, ±1, ±1) towards the centre with +Z up the screen, so the three axes
on its side are foreshortened alike. Its name lists the sides it shows,
top or bottom, front or back, right or left ("Top Front Right"). Looking
from a corner (to within 0.5°), its patch lies in the middle on top of
everything; clicking it turns to the opposite corner (Top Front Right
gives Bottom Back Left).

**The straight arrows** turn the view 90° about the screen's horizontal
axis (▲, ▼) or vertical axis (◀, ▶) through the orbit pivot (the camera
target); the pivot and the distance stay. An arrow brings round the side
that lies beyond the edge of the screen it points at: the camera moves
over that edge. From Front, ▲ gives Top, ▼ Bottom, ▶ Right and ◀ Left. The
turn is about the screen's own axes, so it carries on past the poles: from
Top, ▲ gives Back seen upside down (+Z down the screen), and four clicks on
one arrow come back to the start.

**The curved arrows** roll the view 90° about the viewing direction; the
model turns on the screen the way the arrow curves. After the clockwise
arrow, what pointed up on the screen points right: from Front, +Z points
right and +X down. The counter-clockwise arrow does the reverse.

**Exactness.** The arrows compose exact quarter turns (the camera's axes
are swapped and negated; no sine or cosine is evaluated) and snap an
orientation that lies within the angular tolerance (`ANGULAR_TOL`,
1e-9 rad) of one of the 24 axis-aligned orientations onto it. From an
axis-aligned orientation an arrow lands exactly on another; four clicks on
one arrow, or an arrow and its opposite, give back exactly the orientation
they started from, however often they are repeated. Clicks quicker than the
animation add up from the orientation it is heading for. From an
orientation off the axes an arrow turns exactly 90° and nothing is
snapped.

**Dragging** the gizmo past the usual drag threshold orbits exactly like
dragging in the canvas, with the orbit type of the navigation bar's Orbit ▾;
a press and release without moving is a click. The middle button pans
(Shift+middle orbits). The wheel over the gizmo zooms.

**Animation.** Every view change made with the gizmo and its menu, like
those of the keys and the navigation bar, animates over a quarter of a
second; a drag or a command moves the camera at once and ends an animation
where it is.

**The home button** goes to the home view, as the `Home` key does: the
front-right-top isometric view fitted to the model, unless another home was
set.

**The view menu** (the ▾, or a right-click anywhere on the gizmo): Go Home
(`Home`), Fit (`F6`), Orthographic / Perspective / Perspective with Ortho
Faces, Set current view as Home ▸ (Fit to View: going home turns to this
orientation and fits the model; Fixed Distance: going home returns to this
exact camera placement), Reset Home (back to the isometric view; off while
no home is set), then the standard views Top, Front, Right, Back, Bottom,
Left. A choice closes the menu. The shortcuts shown are the keymap's.

**Status bar.** An end says the view it turned to ("Front view"), a corner
patch its isometric view ("Top Front Right isometric view"); an arrow
says the view it landed on, with its roll when it is not the standard one
("Front view, rolled 90°", "Back view, rolled 180°"), or what it did when it
landed on no side ("Turned up 90°", "Rolled 90° clockwise").

**Docking.** Tool dialogs and windows open under the gizmo's square
(10.4). The bottom-left corner of the canvas holds nothing of the gizmo;
in a sketch the solve status stands there.

### 11.2 DeuteriumCAD mapping

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| Axes, corner patches, depth order, picking | `view_gizmo.rs`: `GizmoView` (`items`: the ends and the patches back to front; `pick` front first, then the arrows), `AxisEnd` (view, name, label, colour), `Corner` (rotation, name, label), `paint_corner` | OK |
| Hover, backdrop, fade | `gizmo_ui`: `ViewGizmoState::hover`; the backdrop and the arrows faded with `Context::animate_bool_with_time` (`FADE_SECONDS`); `paint_gizmo` | OK |
| Clicks on ends | `click_end`: `looks_at`, `AxisEnd::opposite`, `StandardView::rotation`, `turn_to` | OK |
| Clicks on corner patches | `click_corner`: `looks_from_corner`, `Corner::opposite`, `Corner::rotation`, `turn_to` | OK |
| Arrows | `Arrow::turn` (exact quarter turns), `snap`, `click_arrow` | OK |
| Drag, pan, wheel | `gizmo_ui`: `CadApp::orbit_view`, `Camera::pan`, `Camera::zoom` | OK |
| Home, view menu, animation | `go_home`, `set_home`, `reset_home`, `menu_contents`, `Camera::animate_to` | OK |
| Docking | `CadApp::view_gizmo_rect`, `tool_dialog::dialog_corner`, `crate::dock` | OK |
| 45° (edge) views | not on the gizmo (the view cube's edges gave them) | GAP (to review) |

### 11.3 Acceptance statements

(`crates/cad-app/src/view_gizmo/tests.rs`; pictures:
`docs/ui-preview/view-gizmo.png`, `view-gizmo-hover.png`)

- **NAV-01** The gizmo stands in the canvas's top-right corner, a square of
  `BOX` points at the margin, at 1× and 1.5×; a feature dialog opens under
  it, never over it.
- **NAV-02** The axes turn with the camera: from Front, +X points right,
  +Z up and the Y ends lie in the middle; from Top, +Y points up; in any
  orientation each axis points as an orthographic camera draws it.
- **NAV-03** The ends are painted farthest first; a click takes the
  nearest end under the pointer (from Front, −Y over +Y); the three ends
  facing the viewer can always be clicked.
- **NAV-04** The labels: X, Y, Z on the positive ends always, −X, −Y, −Z on
  a negative end only under the pointer; every label is in the fonts.
- **NAV-05** Away from the gizmo neither the backdrop nor the arrows are
  drawn; over it, between its axes too, they fade in; the arrow or end
  under the pointer is brighter; over the home button nothing on the axes
  is highlighted.
- **NAV-06** From the isometric view each end turns, animated, exactly to
  its view in the table of 11.1, keeping the pivot and the distance; the
  status bar names the view.
- **NAV-07** Looking from a side, its end lies in the middle on top;
  clicking it turns to the opposite side, for all six.
- **NAV-08** From Front, ▲ gives Top, ▼ Bottom, ▶ Right and ◀ Left, each
  exactly the standard view; the clockwise arrow gives Front with −X up, the
  counter-clockwise one Front with +X up; each animates.
- **NAV-09** From every axis-aligned orientation every arrow lands exactly
  on an axis-aligned orientation; four clicks on one arrow pass four
  different views and return bit for bit to the start; an arrow and its
  opposite cancel exactly; an orientation within `ANGULAR_TOL` of an
  axis-aligned one snaps onto it, one off the axes turns by 90° unsnapped;
  two clicks quicker than the animation add up.
- **NAV-10** A drag on the gizmo orbits as a drag in the canvas does
  (−0.008 rad per pixel about Z with Constrained Orbit) and is not a click;
  a middle drag pans; the wheel over it zooms.
- **NAV-11** The house goes home, as the `Home` key does; Set current view
  as Home with Fixed Distance or Fit to View, and Reset Home, behave as in
  11.1; the bridge's `view.orient` home goes there at once.
- **NAV-12** The ▾ and a right-click on the gizmo open the view menu; its
  camera choices, Set current view as Home ▸ Fixed Distance, Reset Home and
  the standard views work, and a choice closes the menu.
- **NAV-13** No triad is drawn in the canvas's bottom-left corner.
- **NAV-14** Each corner patch turns, animated, exactly to the view from
  its corner with +Z up, the three axes on its side foreshortened alike,
  keeping the pivot and the distance; the status bar names it. Looking from
  a corner its patch is in the middle on top, and clicking it gives the
  opposite corner, for all eight. The patches are painted among the ends by
  depth, the ones facing the viewer can always be clicked, they stay inside
  the backdrop clear of the arrows, and one under the pointer is picked and
  lit.
