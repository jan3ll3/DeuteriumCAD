# User guide

## Layout

- **Toolbar** (top): a ribbon of icon buttons, each with a short caption under
  its icon. Model mode has the CREATE, MODIFY, CONSTRUCT, INSPECT, INSERT and
  PARAMS groups. Sketch mode has the groups of the Sketch tab:
  - **CREATE**: Select, then Line, Rectangle, Circle, Arc, Polygon, Slot and
    Spline, each with a ▾ next to it that lists all its types by name
    (Line and Midpoint Line; 2-Point / 3-Point / Center Rectangle;
    Center Diameter, 2-Point, 3-Point, 2-Tangent, 3-Tangent Circle; Fit Point
    and Control Point Spline; ...) with icons and shortcuts. The
    button shows the type you used last and a click on it starts that type
    again; the shortcut keys do the same. Then Point, Project
    (`P`; its ▾ lists Intersect, Include 3D Geometry and the rest of the
    Project / Include family) and Sketch Dimension.
  - **MODIFY**: two rows of icons: Fillet, Chamfer, Trim, Extend, Break,
    Offset, Blend Curve, Move/Copy, Scale, Mirror, Rectangular and Circular
    Pattern.
  - **CONSTRAINTS**: the twelve constraint tools in two rows, in this
    order (Horizontal/Vertical, Coincident, Tangent, Equal,
    Parallel, Perpendicular, Fix/UnFix, Midpoint, Concentric, Collinear,
    Symmetry, Curvature; see [Constraints](#constraints)), and **SKETCH** (Look at, Extrude, Finish
    Sketch).

  The group titles CREATE ⏷ and MODIFY ⏷ (and the ⋮ at the right end of
  those groups) open the full menus, with the types in
  submenus and Project / Include (Project, Intersect, Include 3D Geometry,
  see [Project / Include](#project--include)), Text, Conic Curve, the
  chamfers, Blend Curve and Change Parameters. Entries DeuteriumCAD cannot do yet stay listed but
  disabled: "(not wired yet)" when the click sequence exists and the command
  behind it does not, "(not available yet)" otherwise. Rest the pointer on a
  button and its tooltip appears at once, with a description and the
  shortcut, e.g. "2-Point Rectangle - click two opposite corners (R)". The
  tooltip of a row in a menu, a dropdown or the sketch palette appears beside
  the row (to its left where there is no room on the right), so it never
  covers the rows below. In a narrow window the ribbon scrolls sideways
  (mouse wheel or scroll bar).
- **Browser** (left): the Origin, Bodies, Sketches and Construction folders
  and the Parameters entry. Every body, sketch, construction plane and origin
  plane or axis has a light bulb at the left of its name, and every folder has
  one on its row: click it to show or hide (see
  [Showing and hiding](#showing-and-hiding)). Bodies can be renamed, measured,
  exported and deleted from their right-click menu, and every tool that makes
  bodies has a **Body Name** field (blank: the default name shown in grey,
  `Body1`, `Body2`, …; Split Body keeps the body's name and calls the piece
  it cuts off `Body1-split1`, with a **Split Body Name** field for it); sketches and planes offer
  Edit, Rename, Hide, Suppress, Roll back and Delete. Click selects (a press
  held for a while too, as long as the pointer stays put), Shift or
  Ctrl+click adds to the selection or takes a selected item out (the key may
  come up together with the button); double-click a sketch to edit it.
- **Viewport** (centre): the model. Middle-drag pans, shift+middle-drag or
  right-drag orbits, scroll zooms, `F6` fits, `Home` goes to the home view.
  It carries the **navigation gizmo** in its top-right corner and the
  **navigation bar** at the bottom centre (see
  [Navigating the view](#navigating-the-view)).
  Feature dialogs (Extrude, Box, Mirror, ...) open just below the gizmo,
  inside the viewport, so they never cover the properties panel or the gizmo,
  and so do the tool windows (Parameters, Measure, Scripts and Add-Ins, the
  material windows, Configurations, Feature Statistics, Selection Priority
  and Filters, Motion Study, Edit Form, Keyboard Shortcuts, the command
  forms); see [Where dialogs and windows open](#where-dialogs-and-windows-open).
  In sketch mode the [sketch palette](#sketch-palette) docks there instead.
  Every feature dialog, on every tab, is one undo step: **OK** makes the
  feature and every change made in the dialog one step (one undo takes
  them all away), **Cancel** or `Esc` takes back the feature it made (or
  its changes, when it edits one) and leaves no undo step. Starting another
  feature tool, or editing another feature, while a dialog is open
  confirms that dialog first, as OK does.
- **Properties** (right): the selected feature or body, or the active sketch
  (tool, next click, profiles, degrees of freedom, constraint list).
- **Timeline** (bottom): one chip per feature. Click selects, double-click
  edits, right-click offers hide/show (sketches and construction planes),
  suppress, rename, delete and roll back. The blue marker is the rollback
  position; the arrow buttons move it.
- **Status bar**: the active tool's hint in sketch mode, the last command or a
  navigation hint in model mode; on the right the snap switches and the
  **Grid and Snaps** menu (see [Snapping](#snapping-and-inferred-constraints);
  the navigation bar has the same menu), messages, the MCP bridge address and
  the frame time.

### Arranging the window

- Drag the inner edge of the browser or the properties panel to resize it.
- **View** shows or hides the Browser, Properties, Sketch Palette, Timeline
  and Messages; **View → Reset Layout** shows them all again and restores
  the panel widths.
- In a sketch the right panel is the SKETCH panel: the active tool, the
  sketch palette (FEATURE OPTIONS and OPTIONS, each collapsible) and the
  sketch's profiles, degrees of freedom and constraints, with AutoConstrain,
  Auto Dimension and Finish Sketch always at the bottom.
- The arrangement is remembered: panel widths, which panels are shown, the
  grid and snap settings, the light bulbs of the origin,
  the preferences (Edit → Preferences) and the window size. It is stored with
  eframe's app data (on Windows `%APPDATA%\DeuteriumCAD\data`).

### Navigating the view

Z is up and the front looks along +Y. View changes made from the keyboard,
the navigation gizmo and the navigation bar turn the camera smoothly in a
quarter of a second; anything else that moves the camera (a drag, a
command) takes over at once.

- **Mouse**: middle-drag pans, Shift+middle-drag or right-drag orbits (a
  turntable about Z), Alt+left-drag orbits too, the wheel zooms about the
  cursor. `F6` fits the model (`F` is Fillet), `Home` goes to
  the home view.
- **Navigation gizmo** (top-right corner): the world axes as the camera
  sees them, X red, Y green and Z blue. The positive end of each axis is a
  solid circle with its letter on a short spoke from the centre; the
  negative end is a fainter circle, which shows its label (−X, −Y, −Z)
  when the pointer is over it. Small grey squares sit at the eight corners
  of the cube the axes span. The ends and squares facing you are drawn on
  top, and the one under the pointer lights up.

  ![The navigation gizmo](ui-preview/view-gizmo.png)
  ![The navigation gizmo under the pointer, with its arrows](ui-preview/view-gizmo-hover.png)

  - click an end to look from that side: −Y gives Front, +Y Back, +X Right,
    −X Left, +Z Top and −Z Bottom; clicking the side you are already
    looking from turns to the opposite side;
  - click a corner square for the isometric view from that corner (Top
    Front Right, Bottom Back Left, ...), +Z up; clicking the corner you
    are already looking from turns to the opposite corner;
  - while the pointer is over the gizmo a round backdrop and six arrows
    appear. The four straight arrows turn the view 90° about the screen's
    axes through the pivot, bringing round the side the arrow points at:
    from Front, the up arrow shows the top and the right arrow the right
    side. The two curved arrows at the top right roll the view 90°, the
    model turning the way the arrow curves. From a standard view the arrows
    always land exactly on a view along the axes, and four clicks on one
    arrow bring you back to where you started;
  - dragging the gizmo orbits exactly like dragging in the viewport (the
    middle button pans), and the wheel over it zooms;
  - the house at its top-left goes home; the ▾ at its bottom-right, like a
    right-click on the gizmo, opens the view menu: **Go Home**, **Fit**,
    **Orthographic** / **Perspective** / **Perspective with Ortho Faces**,
    **Set current view as Home** (**Fit to View** keeps the orientation and
    fits the model when you go home; **Fixed Distance** keeps the view
    exactly), **Reset Home** and the six standard views. Until a home is
    set it is the front-right-top isometric view, fitted.
- **Navigation bar** (bottom centre): Orbit, Look At, Pan, Zoom, Fit,
  Display Settings ▾ and Grid and Snaps ▾.
  - **Orbit**, **Pan** and **Zoom** are modes for mouse-only work: while one
    is on (its button is highlighted and the status bar says so) a left-drag
    in the viewport orbits, pans or zooms (drag up to zoom in) instead of
    selecting or sketching. `Esc` or a second click on the button ends it.
  - **Look At** turns the view square to the selected planar face, else to
    the active sketch plane; with neither it waits for a click on a planar
    face or a plane (`Esc` cancels).
  - **Fit** frames the model, like `F6`.
  - **Display Settings**: the visual style (Shaded, Shaded with Visible
    Edges Only, Wireframe; also the keys `1`, `2`, `3`), the camera
    (orthographic or perspective) and whether the layout grid and the origin
    planes show.
  - **Grid and Snaps**: the menu of the status bar (layout grid, snap to
    grid, grid settings, object snaps).
- From the MCP bridge, `view.orient` (`home` is the home view) and `view.fit`
  change the view at once, and `view.screenshot` first completes a view
  animation in progress.

Press **Space** anywhere for the command palette. It lists only the
commands that apply to the current context (model mode, sketch mode,
selection) and runs them with Enter.

## Modelling workflow

1. **Create Sketch** → click an origin plane, a construction plane or a planar
   face. The camera turns to look at the plane.
2. Draw with Line (`L`), Rectangle (`R`), Circle (`C`), Arc, Polygon,
   Ellipse, Slot, Spline, Conic Curve, Point, Text; the line, rectangle,
   circle, arc, polygon, slot and spline tools have modes (see
   [Sketching](#sketching)). While
   drawing, type a number
   or an expression into the value boxes to give the geometry exact
   dimensions. Lines chain; the cursor snaps to existing geometry, to the
   model and to other sketches, and the constraints it implies are added for
   you (model edges and other sketches' curves are projected into the sketch
   first). Project (`P`) brings model edges, faces and bodies into the
   sketch. Shape the result with the modify
   tools: Fillet, Chamfer, Trim (`T`), Extend, Break, Offset (`O`), Mirror, the
   patterns, Scale and Move/Copy (`M`); right-click for a menu with all of them
   (see [Modify tools](#modify-tools)).
3. Constrain: click a button of the CONSTRAINTS panel, then click the
   geometry (the tool stays for the next picks until `Esc`), or select the
   geometry first and use the button, the right-click menu or the command
   search (see [Constraints](#constraints)). Dimension (`D`): click a line, circle or arc (or a point and
   a second entity), then click where the dimension goes and type a value or
   an expression such as `width/2` (see [Sketch Dimension](#sketch-dimension)).
   Double-click a dimension to edit it later. `X` toggles construction
   geometry.
4. **Finish Sketch** or press `E` (or `Q`, Press Pull) to extrude directly. The Extrude dialog is a
   live preview: change distance, direction (normal/reverse/symmetric) and
   operation (new/join/cut/intersect) and the model updates. Click profiles in
   the viewport to choose which ones to use. The sketch disappears from the
   viewport as soon as the extrude uses it ([Auto hide](#showing-and-hiding));
   its light bulb in the browser brings it back. Clicking the sketch in the
   browser or its chip in the timeline while the Extrude (or Revolve) dialog
   is open picks all its profiles at once (one undo step); an Extrude can
   take another sketch's profiles that way.
5. Keep going: sketch on faces, revolve, mirror, pattern, combine. Everything
   is a feature in the timeline and can be edited later. Right-click a sketch
   in the browser or the timeline for **Edit sketch** and **Redefine Sketch
   Plane** (pick another plane or planar face: the sketch and everything built
   on it move there, one undo step; a face of a body made later in the
   timeline, or one the sketch cannot stand on, is refused with the reason in
   the status bar and nothing changes). Chosen while you edit that sketch, the
   pick happens outside it and you are back in the sketch afterwards, also
   when you cancel the pick with `Esc`.

### Tool dialogs

Every tool that takes a selection or a value works the same way, whether you
start it from the ribbon, a panel menu, its key, the command search (`Space`)
or the right-click menu, and whether you select first or pick in the tool:

- **Its dialog opens at once**, even when what you selected would let it run
  straight away. It has the tool's title, one **selection field** per input
  (Split Body: Body to Split, Splitting Tool; Combine: Target Body, Tool
  Bodies; Move/Copy: Objects; Mirror: Objects, Mirror Plane), the tool's
  values, **Clear All**, **OK** and **Cancel**.
- A field shows what it holds: **Select** while empty, a body's name, "3
  faces", "2 bodies", the plane's name. The field drawn highlighted is the
  active one; a line under the fields and the status bar say what it wants
  ("Split Body: select the body to split (a face or an edge of it will do)").
  Click another field to make it active; a field of one item that is filled
  hands the clicks to the next empty one.
- **Select first:** what is selected when the tool starts goes into the
  first field that takes it — bodies into a body field, faces and edges into
  a faces or edges field, a sketch into a sketch field, a construction plane
  or a planar face into a plane field. A face or an edge stands for its body
  in a body field (select a face of a surface and press Unstitch: the surface
  is unstitched). Anything that fits no field is left out and the dialog and
  the status bar say so (and why, for an open edge given to Fillet or a solid
  given to a surface tool).
- **Pick in the tool:** while a tool dialog is open, every click in the
  viewport goes to its active field and never changes the selection. In a
  body field a click on any face or edge takes its body (the whole body
  lights up under the pointer), and so does a click on the body's row in the
  browser (a sketch field takes a sketch's row or timeline chip the same
  way). A click adds what it hits, a click on
  something held removes it, Shift only adds (and holds the preview until you
  let go), Ctrl toggles. Window, Freeform and Paint selection drags fill the
  active field too (Ctrl takes away), Invert Selection gives a body field
  the bodies it does not hold and Select All (`Ctrl+A`) every visible body.
- The viewport shows what the fields hold in the selection blue (a body
  tinted whole) and what a click would take in the light hover blue; what was
  selected before the tool stands aside.
- **Clearing:** the **×** beside a field empties it (a required field emptied
  takes the preview away until you pick again); **Clear All** empties every
  field.
- **Preview:** once the required fields are filled the tool runs and the
  model shows the result; changing a field or a value updates it (the tool's
  values typed and handles dragged are kept when a field changes).
- **OK** is off until the required fields are filled; it keeps the result as
  one undo step. **Enter** is OK when OK is on, no pick is waiting and no
  value box has the keyboard. **Cancel** and **Esc** take everything back
  (nothing is left in the timeline or on the undo stack) and select again
  what was selected before.
- Remove, Delete, Interference, Compare, New Component, Create Base Feature,
  Sensor, Lattice Infill, Surface Texture and Export Mesh run on **OK**
  (there is nothing to preview): their fields wait for it. Interference with
  nothing in its field checks every visible body; New Component with none
  makes an empty component; Export Mesh starts with every visible body when
  nothing is selected.
- The windows that hold a selection work the same way: Measure's Selection 1
  and 2 (an × each, Clear Selection; what is selected when it starts is
  measured), the Physical Material and Appearance windows' **Bodies** field,
  and an analysis dialog's **Bodies** field (empty: every visible body).
- Create Sketch (a plane pick in the viewport), Create Form, the file
  choosers (Import, Insert Mesh, Derive), the display toggles and the
  selection modes have no dialog; `Del` deletes the selection at once, while
  MODIFY > Delete opens its dialog (with a tool dialog open `Del` deletes
  nothing: the dialog shows its fields, not the selection).
- **When the first run fails** the dialog stays open as it was, with nothing
  made, and says why in red (the reason only: nothing is "kept in the
  timeline"). It holds the options that put it right, so you change one and
  it runs again: **Flip Direction**, **Extent Type** and **Depth** of a Rib
  or Web whose wall meets no face, **Flip Direction** of a Hole that misses
  the body, **Tolerance** of a Stitch whose surfaces are further apart than
  0.01 mm, **View Direction** (X, Y, Z; the camera's axis at first) of a
  Silhouette Split.
- Choices read as the UI words them, the command still gets its own value:
  Extrude's Direction **One Side**, **One Side (Flipped)**, **Symmetric**;
  Operation **New Body**, **Join**, **Cut**, **Intersect**; Chamfer Type
  **Equal Distance**, **Two Distances**, **Distance and Angle**; Motion Type
  **Pin-Slot**; Rib Extent Type **To Next**, **Depth**; Hole Extents
  **Distance**, **All**. Combine's Operation and a Sensor's Quantity are
  chosen from lists in the dialog. Messages leave out the command layer's
  categories ("invalid parameter:", "invalid profile:") and the argument
  names an agent would pass, and results name bodies as the browser does
  (Interference, Deviation's Reference).

### Where dialogs and windows open

- Every tool dialog and tool window opens at the **top right of the
  viewport, under the navigation gizmo**, inside the viewport: never over the
  ribbon, the browser or the timeline. They stay where they open (they do
  not drag).
- Two or more at once stand in **columns**: each under the windows opened
  before it in the first column it fits (the right-hand one first), a gap
  between them; when no column has room it starts a new one to the left. A
  window moves only when one opened before it closes or changes size.
- **Esc closes the window opened last**, as its Cancel or close button does:
  a tool dialog takes back what it previewed, Motion Study puts the design
  back, Measure ends. The next `Esc` closes the one before it. When a text
  box has the keyboard, the first `Esc` leaves the box (in a command form or
  Rename, whose box keeps the keyboard, it cancels at once). A sketch dialog
  (Move/Copy, Project, the patterns, Text) and Insert SVG / DXF stand in the
  columns too, but their `Esc` goes to their tool as before; with no window
  open `Esc` ends the tool, leaves a plane pick, then clears the selection.
- Preferences, Document settings, Document recovery, the confirmations and
  the library dialogs open centred, as before; `Esc` closes them too.
- Menus, the marking menu, tooltips and the command search are not windows:
  `Esc` closes them first.

### Manipulators

While a modelling tool's dialog is open, each of its distances and angles
also has a handle in the viewport, drawn over the model at a fixed size on
the screen:

| Tool | Handle |
|------|--------|
| Extrude, Press Pull of a profile | an arrow at the middle of the profiles (or of the face), on the far end of the extrusion, along it; dragged back through the profile the distance goes negative and the arrow turns round; Symmetric shows one arrow each way (each moves half the distance) |
| Press Pull of a face, Offset Face | an arrow on the first face, along its normal |
| Fillet | a knob on the middle of the round over the first edge, pulled across the edge (into the material at a convex edge) for the radius |
| Chamfer | an arrow at the middle of the cut for equal distances; with two distances one arrow along each face, each for its own distance (Flip swaps the faces); with distance and angle the distance arrow |
| Offset Plane | an arrow at the plane, along its normal |
| Shell | an arrow on the first open face (the top of a closed shell) pointing into the body (out of it for Outside) |
| Draft | an arc at the face: the angle from the pull direction, the face leaning in as it grows |
| Hole | an arrow from the first hole position down its axis for the depth (not for Through All) and a knob on its rim for the diameter (not for a tapped hole) |
| Revolve | an arc about the axis, swept by the middle of the profiles |
| Thicken | an arrow on the surface, along its normal (both ways when symmetric) |
| Move/Copy | a triad at the middle of the bodies (red X, green Y, blue Z: drag an arrow to move along it) and a ring about the rotation axis through the Axis Point for the angle; the Axis Point starts at the middle of the selection |
| Rectangular Pattern | an arrow at the last copy, along the direction: dragging it stretches the pattern (the spacing changes by the drag over the number of gaps) |
| Circular Pattern | an arc about the axis at the middle of the bodies for the total angle |
| Split Body, Split Face | an arrow along the cutting plane's normal in the middle of the cut for the Offset (dragged through the plane it goes to the other side); with a line as the Splitting Tool an arc about the line for the Angle, its knob in the cutting plane |

- Hovering a handle lights it and shows its value next to it. Press on it and
  drag: once the pointer has moved past the drag threshold the handle
  follows it along its axis (round its arc), the dialog's field shows the
  value in the document's units at its display precision, and the preview
  follows. Hold `Shift` to snap a distance to the grid step (or the snap
  increment of Grid Settings) and an angle to 5°.
- Releasing ends the drag as one undo step; `Esc` while dragging puts the
  value back (and leaves no undo step), the dialog stays open. OK keeps the
  value, Cancel drops the feature or the edit as before.
- Typing in the field moves the handle to the new value.
- A press on a handle that is let go where it went down is an ordinary
  click: it picks what is under the handle (a selection field such as the
  Fillet's Edges goes on taking its clicks), and a drag that starts on a
  handle never draws a selection window.
- An agent reads the same handles with `feature.handles` (see the command
  reference).

### Surface modelling

The SURFACE tab makes and edits surface bodies: sheets with no volume,
drawn from both sides, that `body.info` reports as `surface`. Every
tool adds a timeline feature and opens its dialog with a live preview; OK
keeps it, Cancel takes it away, and after OK one undo removes it with every
change made in the dialog. A tool started without what it needs says in the
status bar what to select.

- **CREATE**: Extrude and Revolve take the selected sketch's curves, open
  or closed (in a sketch, the selected curves), a body per chain; Revolve
  turns about the sketch's centerline, else its Y axis. Sweep: select the
  profile sketch, then the path sketch, in the browser or timeline. Loft:
  select two or more section sketches in order. Ruled: click edges, then
  set the distance and the type (normal, tangent, or a direction). Patch
  fills the closed profiles of the selected sketch with flat sheets. Offset
  copies the selected faces (or a body's faces) along their normals. Fill
  closes the flat openings of the selected surface body; a closed result is
  a solid. Thicken turns the selected surface bodies into solids (one side
  or symmetric).
- **MODIFY**: Trim cuts the selected surface body with another selected
  solid or planar face, or asks you to pick a plane; it keeps one side
  (Keep Other Side flips it). Extend carries a surface on past the selected
  open edges (tangent or perpendicular). Stitch joins two or more selected
  surface bodies along edges that meet within the tolerance; with no open
  edges left the result is a solid. Unstitch breaks each selected body
  into a surface body per face (one step for all of them). Reverse Normal
  flips surface bodies. Untrim fills the holes of the selected faces of a
  surface body, else of the whole body.
- The browser marks surface bodies with their own icon. Fillet and
  Chamfer need edges between two faces, and Press Pull, Offset Face and
  Draft move faces of solids: on a surface's open edges or faces the
  commands refuse (for agents too) and the status bar says why (use Offset
  or Thicken there).
- A fillet or chamfer that does not fit (the radius wider than a
  neighbouring face, the edge too short, the faces nearly tangent) fails
  with the edge and the largest radius or distance that fits in its
  message, so the value can be corrected at once; agents get the same
  report without adding anything with `check: true`.

What is not there yet (trim by curves or surfaces, natural extend, patch
continuity, thicken across sharp edges) is listed in
[`behaviour/surface.md`](behaviour/surface.md); the commands
are in [`commands.md`](commands.md#surface-surface-tab).

## Freeform modelling (FORM)

The FORM environment: a smooth subdivision body shaped by pushing and
pulling a control cage.

- **Create Form** (SOLID or SURFACE > CREATE) opens the FORM tab alone, with
  CREATE, MODIFY, SYMMETRY, UTILITIES, CONSTRUCT, INSPECT and **FINISH
  FORM**, which returns to the tab you came from. To change a form later,
  edit its Form feature (double-click it in the timeline, its body in the
  view, or Edit feature in its right-click menu): the FORM tab opens on it.
- **CREATE**: Box, Plane, Cylinder, Sphere, Torus, Quadball, Pipe, Face,
  Extrude, Revolve, Sweep, Loft open their parameters. Sizes take
  expressions with units (`2 cm`, `2*width`); `faces_…` set how many cage
  faces run along each side (1 to 500); `symmetry` (length, width,
  height) keeps later edits mirrored. The first shape after Create Form
  makes a new Form feature; the next ones go into the form being edited
  (a new Form feature when that one is behind the freeze bar). A Face
  joins the last body where a corner meets it, else it is a body of its
  own. Pipe, Extrude, Revolve, Sweep and Loft take sketches (select them first
  and they are filled in); a pipe's rings stay square to its path and a
  swept profile turns with the path.
- **Picking**: the cage of the form being edited is drawn over its surface.
  Click a vertex, an edge or a face (in that order of preference); `Shift`
  adds or removes. Picks are coloured blue, the element under the cursor
  orange, creases red, frozen vertices light blue.
- **Dragging** a picked element moves the picks in the view plane: one undo
  step per drag. A form of more than 1500 faces (or with Enable Better
  Performance on) is dragged as its cage and the surface is rebuilt when you
  let go: the move is then made as Edit Form, so a move the form cannot
  take is put back and the status says why.
- **Edit Form** opens a window for exact moves, turns and scales of the
  picks, and Extrude (the Alt-drag) for faces or open edges.
- **MODIFY** tools work on the picks. Those without options (Crease,
  UnCrease, Fill Hole, Erase And Fill, UnWeld Edges, Freeze, UnFreeze,
  Delete) run at once; the others (Insert Edge, Insert Point, Subdivide,
  Merge Edge, Bridge, Weld Vertices, Bevel Edge, Slide Edge, Pull, Match,
  Flatten, Interpolate, Thicken, Make Uniform) open their parameters with
  the picks filled in (edges as `a-b` vertex pairs). Subdivide is exact by
  default: the faces split in four and the surface keeps its shape;
  `simple` splits the cage as it is; picked faces are split once by edge
  loops through them. A body has at most 100 000 faces (level 3 of a
  5000-face cage is refused). Pull and Match take the target body
  you selected (Shift-click it).
- **SYMMETRY**: Mirror - Internal and Circular - Internal make edits repeat
  on the partners; the Duplicate tools add the copies; Clear and Isolate
  Symmetry stop it.
- **UTILITIES**: Display Mode cycles Control Frame, Smooth and Box
  (`Ctrl+1` Box, `Ctrl+2` Control Frame, `Ctrl+3` Smooth); Repair Body
  (faces turned the wrong way are turned back, so a body that no longer
  regenerates works again), Make Uniform, Convert (a closed mesh body into a form, or the form into a
  Base Feature) and Enable Better Performance (the surface is hidden while
  you edit the cage).
- The status bar says what each tool did ("Insert Edge done", "3 frozen
  vertices kept", "9 vertices moved"); a tool that cannot run says why and
  changes nothing.

## Modifying solids (SOLID > MODIFY)

In the MODIFY panel of the SOLID tab, Press Pull, Fillet, Chamfer, Shell and
Combine (and Move/Copy) are pinned; its ▾ lists every tool. Select what a tool works on first (click faces,
edges or bodies in the viewport, bodies in the browser), then pick the
tool: its dialog opens with the feature already made as a live preview,
and its selection field stays active so further clicks add or remove faces
and edges (see [Selection fields in the dialogs](#selection-fields-in-the-dialogs)).
Fillet, Chamfer, Shell, Offset Face, Draft and Press Pull started with
nothing selected wait for the first pick instead.
Change a value (a number, a number with a unit such as `0.1 in`, or an
expression such as `t + 2`), press `Enter` to apply it, and `Enter` again
(or **OK**) to keep the feature; **Cancel** or `Esc` takes it all back.
OK keeps the command and every change made in its dialog as **one undo
step**. A tool that needs a selection the design cannot give (Fillet on a
design without bodies) says what to select in the status bar and adds
nothing. Double-click a feature in the timeline to edit it later; a feature
that cannot compute stays in the timeline in red with its reason in the
dialog and the messages panel.

| Tool | Select first | Dialog | Key |
|------|--------------|--------|-----|
| Press Pull | a face (Offset Face), an edge (Fillet) or a sketch (Extrude of its profiles) | the tool it hands over to | `Q` |
| Fillet | edges (or faces: all their edges) of one body (any edge between any two faces; with **Tangent Chain** on, the edges that continue a picked one smoothly go with it) | Edges, Radius, Chord Length (the radius follows the angle so the contact curves stay the value apart), Radius Points (`position: radius, ...` along the chain for a variable radius), Transition (linear / smooth), Tangent Chain | `F` |
| Chamfer | edges (or faces) of one body, as Fillet | Edges, Distance, type (equal / two distances / distance and angle), second distance, Angle, Flip, Tangent Chain | |
| Shell | the faces to open, or a body for a closed hollow | Thickness, Direction (inside / outside) | |
| Draft | the faces to tilt (a face square to all of them, when only one is, is the pull direction) | Angle, **Pull Direction** (an origin plane, or **Select** a plane or planar face in the viewport), Flip | |
| Scale | bodies | Scale Factor (a plain number), Point | |
| Combine | the target body, then the tool bodies | **Target Body** (a list), **Tool Bodies** (ticks; bodies made before the Combine), Operation (join / cut / intersect), Keep tools | |
| Offset Face | faces of one body | Distance | |
| Replace Face | the faces to replace, then a face of another body or a construction plane | | |
| Split Face | the faces, then pick the splitting plane (or select a straight edge or axis with the faces) | Offset (along the plane's normal), Angle (about a line tool; shown once the Splitting Tool is a straight edge or axis); both in the dialog from the start and as handles | |
| Split Body | one body, then pick the splitting plane (or select a straight edge or axis with it) | Offset, Angle, as Split Face | |
| Silhouette Split | spheres or cylinders (faces or the body); the view direction is the camera's axis | | |
| Deform ▸ Bend, Twist, Taper, Shear, Lattice | bodies | the deformation's values; the lattice cage is drawn while the dialog is open | |
| Move/Copy | bodies | Translation, Rotation, Axis Point and Axis Direction of the rotation, **Create Copy** (keep the bodies, add moved copies) | `M` |
| Align | a face or edge of the body to move, then the face, edge or plane it goes to | Flip | |
| Delete | bodies, faces, sketches or features | by the selection: Remove for bodies, Delete Face (no healing) for faces on the SURFACE tab or of a surface body, features with what depends on them after a question; one undo step (see [Delete](#delete)) | `Del` |
| Remove | bodies | a Remove feature per body (roll back or delete it to bring the body back) | |
| Physical Material, Appearance, Manage Materials | bodies | the material and appearance windows; no timeline feature, undo reverts | `A` (Appearance) |
| Change Parameters, Configurations | | the parameters table; named sets of parameter values and suppressed features | |
| Compute All | | recomputes every feature (not only what changed) and says how many and how long | `Ctrl+B` |

CREATE's Rectangular, Circular, Variable and Path patterns and Mirror work
the same way on the selected bodies; Mirror then asks for the plane. The
Rectangular Pattern dialog sets the Direction, the Circular Pattern dialog
the Axis Point and Axis Direction (three numbers each; anything else is
refused and the dialog says why).

`Enter` does not press OK while a plane, a face or profiles are being
picked for the open dialog; `Esc` first ends such a pick, then cancels.

Designs saved before October 2026 keep working: features that referred to
a face a fillet, chamfer or cut trimmed, or to a fillet's own faces and
edges, by the names of that time find them under their new names.

## Showing and hiding

Light bulbs decide what the viewport shows.

- **Browser.** The bulb at the left of a body, sketch, construction plane or
  origin plane or axis is lit while the item is shown; a click switches it off
  and on. The name of a hidden item is drawn dimmed. Each folder row (Origin,
  Bodies, Sketches, Construction) has a bulb too: a click shows everything in
  the folder, or hides everything when all of it is shown, and the bulb is
  dimmed while some items are shown and some are hidden. (A folder's bulb
  sets the bulbs of its items rather than hiding the folder on top of
  them.) The sketch being edited is always shown: its bulb is lit and
  cannot be clicked until the sketch is finished.
- **`V`** hides the selected bodies, sketches and construction planes, or shows
  them if none of them is shown (model mode; select them in the viewport, the
  browser or the timeline, Shift or Ctrl+click for several; a selected face or
  edge stands for its body). The viewport
  right-click menu and the right-click menu of a sketch or plane, in the
  browser and in the timeline, have **Hide** / **Show** for the same items; the
  viewport menu also has **Show all bodies**, **Show all sketches** and **Hide
  all sketches**, and Space finds them as "Show / Hide ...", "Show all
  sketches" and "Hide all sketches".
- **Hidden sketches** are not drawn and are not snapped to while you sketch;
  they still drive the model, so an extrude built on one keeps working. A
  hidden construction plane is not drawn and cannot be picked, except while
  you pick the plane of a new sketch: the plane picker lists every plane, the
  hidden origin planes included.
- **Auto hide sketch on feature creation** (Edit → Preferences, on by
  default): the first extrude or revolve built on a sketch hides it. Later
  features on the same sketch leave its bulb alone, so a sketch you showed
  again stays shown; a cancelled Extrude dialog and Undo show the sketch again.
  Editing a hidden sketch shows it while you edit it; when you finish, its bulb
  decides again.
- **Origin.** Each origin plane and axis has a bulb in the Origin folder; View
  → Origin planes and axes switches all of them. They are remembered between
  runs with the window layout, not saved in the document.
- What is hidden among the bodies, sketches and planes is saved with the
  document. Showing and hiding takes no undo step, and undo and redo leave
  the bulbs you set alone: a body you showed after an edit stays shown when
  the edit is undone. (What a command hid, such as the sketch an extrude
  used, comes back with the command's undo.) A hidden body keeps its mesh on
  the graphics card, so whatever happened while it was hidden, it is drawn
  again the moment it is shown.

## Sketching

### Tools and modes

| Tool (key) | Modes and clicks |
|------------|------------------|
| Line (`L`) | start point, then each next point. The chain goes on through every point you click, existing points included (the segment ends on the point and the chain continues from it). It ends when you click its **start point** again (the loop closes), on a double-click, or on the green ✓ (Check icon) next to the last point; the tool stays active for the next chain. `Enter` (with nothing typed) or `Esc` ends the tool, keeping the segments. **Press and drag from the last point** to draw an arc tangent to the last segment: the cursor sets its end, crossing to the other side of the segment flips it, releasing places it (an arc released on the chain's start closes the loop) and straight segments follow from its end |
| Midpoint Line | the midpoint, then an end point; the other end is the first mirrored through the midpoint. A point at the middle is tied to the line by a Midpoint constraint, so the line stays centred on it. A typed length is the whole length of the line. One line per two clicks, no chain |
| Rectangle (`R`) | 2-point (two corners; horizontal and vertical sides), 3-point (the ends of one edge, then the width; opposite sides parallel and one right angle), centre (centre, then a corner; two construction diagonals keep it centred) |
| Circle (`C`) | centre (centre, point on the circle), 2-point (ends of a diameter), 3-point, 2-tangent (two lines, then the radius and side with the cursor), 3-tangent (three lines) |
| Arc | 3-point (start, end, point on the arc; when the start or the end is on the end of a line or arc, the third point snaps onto the arc that continues that curve smoothly, with the Tangent glyph, and the arc gets a tangent constraint), centre (centre, start, end), tangent (the end of a line or arc, then the end of the arc) |
| Polygon | inscribed (centre, vertex), circumscribed (centre, middle of an edge), edge (both ends of one edge, then a click on the side of it the polygon goes on). The polygon stays regular: its vertices lie on a construction circle and its sides are equal (a circumscribed one also has its construction incircle) |
| Slot | centre-to-centre (both centres, width), overall (both ends, width), centre point (slot centre, one arc centre, width), 3-point arc (start, end, a point on the arc, width), centre-point arc (centre, start, end, width) |
| Ellipse | centre, end of the major axis, a point on the ellipse; construction lines along both axes come with it (they follow the ellipse and can be dimensioned or deleted) |
| Spline | **Fit point** spline: the curve passes through the points; clicking the first point again (after three points or more) closes it. **Control point** spline: the points are the control polygon and the curve touches only the first and the last (degree 5 or 3, chosen in the palette's FEATURE OPTIONS; fewer points lower it). Both finish with a double-click or the green ✓ next to the last point (two points or more) and stay active for the next spline; `Enter` finishes the spline and ends the tool, `Esc` drops it |
| Conic Curve | the start, the end, then the apex where the end tangents meet; `Tab` types rho (between 0 and 1: 0.5 is a parabola, less an elliptical arc, more a hyperbola). Dashed construction guides run from the ends to the apex; a selected conic has a rho handle on its shoulder |
| Point | one click (no key: `P` is Project) |
| Text | the Text dialog, then two corners of the frame (or a curve for Text On Path) and OK (see [Text](#text)) |
| Project (`P`), Intersect, Include 3D Geometry | a dialog; click model and sketch geometry, then OK (see [Project / Include](#project--include)) |

Arc, Polygon, Ellipse, Slot, Spline, Conic Curve and Text have no key
(`A` is Appearance, `Q` Press Pull). Every drawing tool stays
active after its shape (Text ends with its dialog); `Enter` with nothing
typed or `Esc` ends it, `Esc` dropping a shape that is half drawn. A shape
and the constraints and dimensions it brings are one undo step.

Pick a mode from the ▾ next to the tool's ribbon button, from the tool's
submenu of CREATE ⏷, or in the FEATURE OPTIONS of the sketch palette while
the tool is active; the shortcut keys and the ribbon button re-activate the
mode you used last in each tool family (only modes that can create geometry
are remembered). A click on top of an earlier click of the same shape (the
second point of a 3-point circle, the start of a centre-point arc on its
centre, ...) is refused with a message and the shape stays as it is. A
tangent arc starts on the end point of a line or arc (it is tangent to that
curve there). The 2-tangent circle follows the cursor: its centre is the
point of the angle bisector nearest to the cursor, so the cursor chooses the
radius and which of the four circles it is (two parallel lines have only one
radius). Project To Surface, Intersection Curve, Spun Profile and
Isoparametric Curve are listed as "not available yet".

A tool whose command is not registered says so in the status bar ("needs
sketch.chamfer") and does nothing; every tool described here has its command
in the registry of this build.

### Dimension input while drawing

After the first click, boxes next to the preview show the live values: length
and angle (from the sketch X axis) for lines, width and height for rectangles,
the diameter of a circle, the radius of a tangent circle, the radius of an arc
(and its sweep angle for the centre and tangent modes), the radius or edge
length and the side count of a polygon, the length (and angle) and then the
width of a slot, the major radius (and angle) and then the minor radius of an
ellipse. A locked minor radius replaces the point the ellipse would pass
through.

- Type a number or an expression (`width/2`, `1.5 in`, `30 deg`). The box turns
  blue and shows a gold lock: the value is locked and the preview follows it.
  Digits typed while no box has the keyboard go to the first box; press `Tab`
  first to type a parameter name. Letters typed into a box stay in it (they
  start no tool).
- `Tab` / `Shift+Tab` move between the boxes. `Enter` or the next click creates
  the entity with the locked values; `Esc` drops it and ends the tool. `Enter`
  with nothing typed ends the tool.
- A value the shape cannot take turns its box red and the click is refused with
  a message: zero or beyond 1e12, or a radius (diameter) below half the chord
  (the chord) a 3-point arc (circle) has to span.
- Locked values become driving dimension constraints on the new entity: length,
  angle (against a fixed construction line on the X axis, created once per
  sketch; an ellipse's angle is that of its major axis line), diameter, radius
  (also of an ellipse's minor radius and of a polygon's construction circle:
  the circumcircle of an inscribed polygon, the incircle of a circumscribed
  one), the distance between slot centres or between an ellipse's centre and
  the end of its major axis. Values left to the cursor make no dimension; a
  typed sweep angle shapes the arc but makes none either (there is no arc
  angle dimension yet). Expressions stay linked to the parameters. Creating an
  entity is one undo step.
- `Name=value` (for example `Width=50`) creates the user parameter `Width =
  50 mm` and the dimension follows it; the name must be new. The fillet,
  chamfer, offset and scale boxes take it too; the side count, sweep and
  move boxes, which make no dimension, do not.
- A locked value the sketch does not need (the entity is already defined
  by what it snapped to) becomes a driven dimension, and the status bar
  says so; a value the command refuses is named there with the reason.

### Sketch Dimension

Sketch Dimension (`D`, or right-click → Sketch Dimension) works by pick,
then place.

1. Click a line, circle, arc, ellipse or point. The dimension previews at the
   cursor: a line gives its length, a circle its diameter, an arc its
   radius, an ellipse its major radius (cursor along the major axis) or its
   minor radius.
2. Optionally click a second entity for a two-entity dimension: two points
   (their distance), a point and a line (the distance to the line), two
   parallel lines (their distance), two lines that meet (one angle), two
   concentric circles (the radial distance between them), a circle and a
   point or line (measured from the centre). Clicking an end point of the
   picked line places the dimension instead.
3. Click where the dimension goes. For two points or a line the cursor
   chooses how it measures: above or below the span horizontally, beside it
   vertically, off a corner along the points (lines and spans along an axis
   always measure their length). For an angle, the sector the click is in is
   measured. Right-click before placing for Horizontal / Vertical / Aligned
   Dimension, Radius / Diameter and Place as Driven.
4. The value box opens with the measured value selected: type a number, an
   expression, `Name=value` or click another dimension to use its name
   (`d1`), then `Enter`. An invalid entry turns red and is not applied: an
   expression that cannot be worked out, an angle for a length, a length of
   zero, or a negative length (only horizontal and vertical distances are
   signed); `Esc` keeps the measured value. Making the dimension and typing
   its value is one undo step.

`Esc` before placing drops the picks, a second `Esc` leaves the tool; the
tool stays active for the next dimension. A dimension the sketch does not
need asks *"This dimension would over-constrain the sketch. Make it
driven?"*: OK keeps it as a driven dimension (it measures, shown in
parentheses), Cancel removes it.

With **Scale Sketch at First Dimension** on (sketch palette), the first
dimension of a sketch without fixed or projected geometry scales the whole
sketch about the origin to the typed value, in the same undo step; the view
follows when the sketch leaves it.

### Snapping and inferred constraints

Within 8 points of the cursor, in this order of priority: existing points (end
points, centres, free points, the sketch origin), midpoints of lines and arcs,
intersections of two curves, the nearest point on a curve, horizontal or
vertical alignment with an existing point (dashed guide lines) and the grid
(Snap to Grid, a step that follows the zoom unless Grid Settings fix it). A
glyph marks what was found: square for points, circle for centres, triangle
for midpoints, cross for intersections, diamond for a point on a curve; the
square and the diamond with a dot inside for geometry outside the sketch.

Placing a point adds the constraints the snap implies: coincident, midpoint,
point on curve (two at an intersection), horizontal / vertical between points
for alignments. Exactly horizontal or vertical lines get a horizontal or
vertical constraint. The third point of a 3-point arc that starts or ends on
the end of a line or arc snaps onto the arc that continues that curve
smoothly (the Tangent glyph shows; geometry under the cursor comes first),
and the arc gets a tangent constraint. Only constraints the solver can keep
are added: a point snapped onto a spline or to the midpoint of an arc is placed there but not
constrained (point-on-spline and arc-midpoint constraints are not supported
yet). A point of a shape that is not at the snapped position (the end of a
centre-point arc lies on its circle, not under the cursor) takes no constraint
from that snap.

Two keys change a pick of the drawing tools while they are held:

- **Shift**: the point goes to the midpoint of the curve under the cursor
  (a line or arc of the sketch, or a straight edge, line or arc of the model
  or another sketch), however far along the curve the cursor is, with a
  midpoint constraint for a line. Over a circle, a spline or empty space it
  changes nothing.
- **Ctrl** (Cmd on a Mac): no snapping at all (not even to the grid) and no
  inferred constraint: the point lands exactly under the cursor.

A pick that snaps to geometry outside the sketch (a model corner, edge, edge
midpoint or circle centre, or a point or curve of another sketch) first
projects that geometry into the sketch, as linked purple reference geometry,
and then ties the new point to the projection: coincident with a projected
point or centre, at the midpoint of a projected line, on a projected curve.
This is **Auto project edges on reference** (on by default; the
switch is in the sketch palette's OPTIONS and in Grid and Snaps). Each piece
of geometry is projected once: the next pick there snaps to the projection
that is already in the sketch. The projection and the shape are one undo
step. Sketching on a face, the face's own edges work the same way. With the
switch off the point is only placed there, without projection or constraint.

Dragging a point with the Select tool snaps it to points, midpoints,
intersections and curves, and dropping it adds the matching coincident,
midpoint or point-on-curve constraint, once: a constraint the sketch already
has is not added again. The alignment guides only help to position a dragged
point; unlike when drawing they add no horizontal / vertical constraint on a
drop. The other end points of a joint (the corner of a line chain is one end
point per line, joined by a coincident constraint) move together with the
dragged point and do not attract it. A drop that would over-constrain the
sketch only keeps the move.

**Grid and Snaps** (status bar, bottom right) controls all of it:

- **Layout Grid** shows the grid, **Snap to Grid** makes the cursor jump to
  it (the palette's Sketch Grid and Snap are the same switches for the
  sketch). **Grid Settings** chooses an adaptive spacing (follows the zoom)
  or a fixed one in millimetres.
- **Object Snap** switches every geometric snap and inference on or off at
  once; with it off points land exactly at the cursor (or on the grid when
  Snap to Grid is on) and no constraints are inferred. Under it, each kind
  can be switched separately: End points & points (with the origin),
  Midpoints, Centers, Intersections, On curve, Horizontal/Vertical alignment
  (the dashed guides and the inference lines of the segment being drawn:
  horizontal and vertical through its start, and for a line chain the
  perpendicular of the previous segment or the tangent of the arc it leaves,
  each with its glyph; the pick keeps the relation as a constraint). An
  inference line catches the cursor within the same 8 px as a point does,
  whatever the segment's length, so a long segment snaps only when it is
  nearly exact. Hold Ctrl while picking to place the point with no snap and
  no constraint.
- **Snap to other sketches and model edges**: the points and curves of the
  other sketches, and the corners, edges, edge midpoints and circle centres of
  the visible bodies, projected onto the sketch plane, become snap targets
  (a square or diamond glyph with a dot); the other sketches stay on screen,
  dimmed, while you edit one. A hidden sketch or body (its light bulb is off,
  see [Showing and hiding](#showing-and-hiding)) is neither drawn nor snapped
  to. Of two such targets at one spot (the top and
  bottom corner of a box seen from above) the one nearer the sketch plane is
  used. Under it, **Auto project edges on reference** projects the geometry a
  pick snaps to and ties the point to it (see above); off, the point is only
  placed there.
- The **Object snap** and **Grid snap** buttons next to the menu switch the
  two masters with one click.

### Selecting and dragging

With the Select tool (`Esc` leaves any other tool):

- **Click** selects the point or curve under the cursor (a point before a
  curve) and replaces the selection. **Ctrl** (**Cmd** on a Mac) + click
  toggles it in or out of the selection, **Shift** + click only adds it. A
  click on empty canvas, or `Esc`, clears the selection (with Ctrl or Shift
  held an empty click leaves it alone). A click is a press and release with
  the pointer staying within a few pixels (6 points) of where the button
  went down, however long the button is held; moving further drags. Ctrl
  and Shift count when they are down as the button goes down or comes up,
  so letting go of the key together with the button is fine.
- **Profiles.** Inside a closed profile, where no curve or point is, the
  profile under the pointer is shaded light blue and a click selects it
  (shaded a stronger blue; Shift adds, Ctrl toggles, as for curves; the
  status bar counts "1 profile"). Extrude (`E`) then extrudes the selected
  profiles. Hovered and selected curves keep their own highlight colours.
  While an Extrude or Revolve dialog waits for profiles, the profile under
  the pointer is shaded light blue and the picked ones blue in the same way,
  and Shift held gathers several before the preview runs (see
  [Selection fields in the dialogs](#selection-fields-in-the-dialogs)).
- **Window, Freeform and Paint selection** are the Select tool's modes, on the
  keys `1`, `2` and `3` or as the three rows of the palette's FEATURE OPTIONS
  while the Select tool is active (the numbers no longer switch the display
  mode; that stays in the View menu and the command palette). Press on empty
  canvas and drag:
  - *Window*: a window dragged **left to right** (solid outline) takes the
    entities it encloses completely; dragged **right to left** (dashed
    outline, "crossing") it also takes those it touches.
  - *Freeform*: draw a lasso; run **clockwise** it takes what it encloses,
    run **counter-clockwise** it also takes what it touches.
  - *Paint*: drag across the entities to add them as the pointer passes.

  A window or lasso shows what it would take while it is dragged and selects
  it when the button goes up; with Ctrl or Shift held at the start (or
  pressed before the button comes up) the result is added to the selection.
  A press on a point or a curve is a drag of that point or curve instead,
  and `Esc` cancels a gesture. Points are taken like any other entity, so a
  window around a rectangle also takes its corner points.
- **Dragging** is not Move/Copy: what you drag follows the cursor and the
  solver keeps every constraint. A point follows the cursor, snaps to points,
  midpoints, intersections and curves, and a drop adds the matching
  constraints (see [Snapping](#snapping-and-inferred-constraints)). Where the
  constraints cannot follow the cursor the point stays at the last place they
  allow. A **circle or arc dragged by its rim changes size**: a
  circle grows or shrinks about its centre, an arc bulges between its end
  points; when its size is held (a diameter, an Equal) it moves instead so
  that its rim follows the cursor. A line, an ellipse or a spline, and any
  curve that is part of a larger selection, is **translated** by the
  cursor's motion: connected curves stretch, fixed geometry stays,
  horizontal / vertical and the other constraints keep holding (the sides
  next to a dragged side of a rectangle stretch with it). Fixed or fully
  constrained geometry does not move at all. Pressing on a curve selects it,
  and a curve that is part of the selection takes the rest of the selection
  along. A drag is one undo step; one that moved nothing, or that the sketch
  could not follow, leaves none.

### Modify tools

The modify tools stay active after each use; `Esc` cancels what is half done,
the next `Esc` leaves the tool. Each is one undo step. Hovering shows what the
click would do, drawn with the kernel's own result.

| Tool (key) | How it works |
|------------|--------------|
| Fillet | click a line or arc, then a second one (or click a corner where exactly two meet). The preview shows the arc; type a radius (the last radius is remembered) and press `Enter` or click. The radius dimension opens for editing afterwards. Curves that do not touch are trimmed or extended to the tangent points |
| Chamfer | the same two picks (lines only). The type selector chooses *Equal distance*, *Two distances* or *Distance and angle* and the boxes ask for the matching values |
| Trim (`T`) | hover a curve (line, arc, circle, spline or conic): the span between its nearest intersections shows in red; click removes it. Press and drag across several curves to trim every one you cross (one undo step). A curve nothing crosses is deleted; a circle or closed spline cut twice becomes an arc or open spline |
| Extend | hover near the end of a line, arc, spline or conic: the stretch up to the next curve shows dashed; click extends. A spline runs on the way its end was heading (its last span continued, no kink and no jump in curvature), a conic along the same conic. Dragging extends every curve it crosses |
| Break | click a line, arc, spline or conic where it should be split. A circle or closed spline needs two points: click the second, or press `Enter` or `Esc` to split it at the opposite point (halfway round a spline) |
| Offset (`O`) | click a curve; with **Chain selection** on (the tool's option row) the curves connected to it join. Move to the side you want: the distance box follows the cursor, or type a distance. Click or `Enter` creates it; `Shift`+click adds or removes curves. Curves selected before the tool started are taken over. The offset is associative: one offset dimension drives it and the offset glyph marks the curves; edit the dimension, or the originals, and the offset follows. Deleting the dimension frees the distance (the curves stay offset together; the glyph's menu has Add Offset Dimension), deleting the glyph breaks the link (the offset curves stay where they are and no longer follow the originals; while the link holds, moving an original with Move/Copy carries its offset along) |
| Mirror | select the curves (or select first, then start the tool), then click the mirror line. While something is selected a plain click on a line is the mirror line; `Shift`+click always adds to or removes from the selection |
| Rectangular / circular pattern | select the curves; a small dialog shows the values and the preview. *Rectangular*: a direction (the X axis, or pick a sketch line), quantity, distance type (*Spacing* between copies or *Extent* from the first to the last) and distance, optionally a second direction. *Circular*: click the centre (on a sketch point the pattern turns about that point), then quantity and angle (360 spreads the copies round the circle). OK creates the pattern. The pattern stays associative: the copies follow the originals, and a double-click on the pattern glyph (next to the original, or at the centre) reopens the dialog to change its values; the instances are made again |
| Scale | select the curves, click the point to scale from, then move the cursor (the factor is 1 where the cursor is as far from the point as the farthest part of the selection) or type a factor; click or `Enter` applies |
| Move/Copy (`M`) | a dialog and an on-screen manipulator, see [Move/Copy](#movecopy) |
| Blend Curve | joins the ends of two curves with a smooth spline. Choose **Tangent Blend Curve (G1)** or **Curvature Blend Curve (G2)** in the FEATURE OPTIONS; hover a curve (the end it would join is marked), click it near that end, then move over the second curve near the end to join: the blend is previewed; the click makes it and the tool waits for the next pair. Clicking the first curve again drops it. G1 is a cubic held tangent to both curves, G2 a quintic that also has their curvature where it meets them; Tangent or Curvature constraints keep the joints smooth when the geometry moves, and its control points can be dragged. Lines, arcs, conics and control point splines can be blended (not circles, ellipses or fit point splines); the curves are not trimmed (`sketch.blend`) |

Trimmed, extended and broken splines and conics keep their shape: a piece
of a control point spline is exactly that part of the curve, a piece of a
conic is again a conic (with its own apex, rho and guide lines), and a piece
of a fit point spline keeps the fit points on it, gains one at each cut and,
where needed, a few more taken from the curve so that it follows the
original within a ten-thousandth of its size. Tangent and curvature handles
stay with the fit points that remain.

**Spline edits** (right-click a spline, one of its points or one of its
handles):

- *Open/Close Spline Curve*, *Insert Spline Fit Point* / *Insert Spline
  Control Point* (the next click places it), *Toggle Curvature Display*.
- *Change Spline Degree* ▸ *Degree 3* / *Degree 5* on a control point
  spline (also in the palette's FEATURE OPTIONS while one is selected).
  Raising the degree keeps the shape exactly and adds control points;
  lowering it removes control points and can change the shape a little.
- *Convert to Control Point Spline* (the same curve, exactly, with its
  control points; handles go) and *Convert to Fit Point Spline* (fit points
  on the curve, enough for it to follow the original closely).
- On a fit point: *Activate/Deactivate Tangent Handle*: a construction line
  centred on the point that the curve's tangent follows. Its length weights
  the tangent: drag an end of the handle (both ends move together) to make
  the curve run along the tangent for longer or shorter.
  *Activate/Deactivate Curvature Handle*: a construction arc ending on the
  point, tangent to the tangent handle (which comes with it); the curve
  bends there as the arc does, so dragging the arc or giving it a radius
  dimension sets the curvature at that point.

These run `sketch.spline_close`, `sketch.spline_insert_point`,
`sketch.spline_degree`, `sketch.spline_convert`, `sketch.spline_handle` and
`sketch.spline_curvature_handle`.

With **Construction** switched on in the sketch palette, the copy Offset
makes is construction geometry (otherwise it keeps the kind of the curve it
copies), and so are the circles of the tangent-circle tools.

Chamfer, Scale and Move/Copy run `sketch.chamfer`, `sketch.scale` and
`sketch.move`. In the MODIFY menu the Chamfer submenu lists the three types
(Equal Distance, Distance And Angle, Two Distance); picking one starts the
tool with that type. The settings of Chamfer, Offset and Blend Curve (type,
chain selection, continuity) are the FEATURE OPTIONS of the [sketch palette](#sketch-palette)
while the tool is active; only when the palette is hidden (View menu) or
collapsed to its title bar do they appear in a small strip at the top of the
viewport instead. Move/Copy keeps its settings in its own dialog.

### Move/Copy

`M` (or MODIFY → Move/Copy, or the right-click menu) opens the
**Move/Copy** dialog next to the sketch palette, on what is selected; with
nothing selected it waits for you to pick.

- **Move Object** is *Sketch Objects* in a sketch. **Selection** counts what
  moves: click curves and points to add them, click again to take them out
  (`Shift` only adds); a drag across empty space adds what the window takes.
  Projected geometry stays where it is.
- **Move Type**: *Free Move* (X Distance, Y Distance and Angle), *Translate*
  (X and Y Distance), *Rotate* (Angle) or *Point to Point* (an Origin Point
  and a Target Point). Switching type keeps the selection where the last
  type put it.
- **The manipulator** sits at the middle of the selection and moves with it.
  Drag the red arrow along the sketch X axis or the green one along Y (with
  Snap on, in whole grid steps), the blue ring to turn the selection about
  the manipulator (`Shift` snaps the angle to 15°), or the white square in
  the middle to move it freely; it lands on points, midpoints and the grid as
  the drawing tools snap (`Ctrl` turns snapping off). Dragging the selected
  geometry itself moves it too (Rotate turns it). Free Move shows every
  part, Translate the arrows and the square, Rotate the ring. The part under
  the pointer lights up; the manipulator keeps its size on screen whatever
  the zoom.
- **Values**: the boxes at the arrow tips and on the ring and the dialog's
  fields show the values live. Type into them (numbers, units, expressions,
  parameter names; `Tab` moves between the boxes): the selection follows at
  once. A click on an arrow or the ring makes its box the one typing goes
  to.
- **Point to Point**: click the point to move from, then the point to move
  to, with the snapping of the drawing tools (`Shift` takes a midpoint,
  `Ctrl` the raw cursor); the selection follows the cursor until the second
  click. Click *Origin Point* or *Target Point* in the dialog to pick again.
- **Set Pivot**: click a point (it snaps) to put the manipulator there, or
  drag its square; the geometry stays. *Done* (`Enter`) keeps it, *Cancel*
  (`Esc`) puts it back. Turns then go about the new pivot.
- **Create Copy**: the originals stay and copies move; a copy carries the
  constraints and dimensions among the selection that survive the move.
- The sketch shows the result live, as the command makes it: curves joined
  to the selection stretch, fixed geometry stays, and constraints that hold
  the selection back are named in the dialog. **OK** or `Enter` applies it
  as one undo step (`sketch.move`: `translate`, `rotate`, `free_move` or
  `point_to_point`, with `copy`) and ends the command; **Cancel** or `Esc`
  puts everything back and leaves nothing to redo (`Esc` during a drag only
  ends the drag, and while Set Pivot is on it cancels the pivot). Choosing
  another tool drops the move too. Any other command (undo, saving, a
  command from an agent) sees the sketch without the unfinished move; if it
  changes the sketch the move starts over.

### Text

**Text** (CREATE ⏷, More tools) opens the Text dialog. With Type **Text**
click two opposite corners for the frame, with **Text On Path** click a
curve; type the text and press **OK**. The dialog has Font (the two fonts
that come with DeuteriumCAD, then the fonts installed on the computer; a font
the computer does not have is shown as "(not installed)" and the text is
set in Ubuntu Light until it is), Typeface **B** (bold) and **I** (italic),
Height (a number or an expression; it becomes the parameter `TextHeight1`,
`TextHeight2`, ...), Character Spacing, Placement and Fit to Path (on a
path), Flip and the alignments.

- **Pick a text by its letters.** With the Select tool, hover over a letter:
  the whole text lights up. Click to select it (with its frame), double-click
  to edit it, right-click for **Edit Text** and **Explode Text**, `Delete` to
  delete it with its frame (a text on a path leaves the path).
- **Copy it.** Select the text and copy and paste it (`Ctrl+C`, `Ctrl+V`),
  or use Move/Copy with Create Copy, Mirror or a pattern on its frame: the
  copy is a text of its own in a frame of its own, with its own height
  parameter.
- Each letter's region is a profile for Extrude; **Explode Text** turns the
  letters into lines and splines.

### Project / Include

CREATE ⏷ → Project / Include has **Project** (`P`), **Intersect**
and **Include 3D Geometry**. Each opens a small dialog next to the sketch
palette:

- **Geometry**: what you picked ("2 selected"; *Clear* empties it). While
  the dialog is open the viewport picks model geometry even in sketch mode:
  click to add, click again to remove. What the cursor is over is
  highlighted (a vertex ring, an edge, a tinted face), the picks are
  highlighted in blue and the status bar names them.
- **Selection Filter** (Project and Intersect): *Specified Entities* or
  *Bodies*. Changing it clears the picks.
- **Projection Link**: checked (the default), the result is linked purple
  geometry that follows the model on every change; unchecked, it is
  ordinary sketch geometry (the link is broken in the same undo step).
- **OK** or `Enter` applies and ends the tool; **Cancel** or `Esc` closes
  without changes. Each OK is one undo step.

| Tool | Specified Entities | Bodies |
|------|--------------------|--------|
| Project | model vertices, edges, faces (their edges) and the points and curves of other sketches, flattened onto the sketch plane | the body's outline seen along the sketch normal (edges between faces turned towards the sketch and faces turned away or seen edge-on; edges lying on top of each other come in once) |
| Intersect | faces: the curves where the sketch plane cuts them | the whole section through the body |
| Include 3D Geometry | vertices, edges and faces lying in the sketch plane (3D sketches are not there yet, so geometry off the plane is refused) | — |

Projected geometry is drawn purple, and yellow when what it came from is
gone (the sketch then shows a warning in the timeline). The commands behind
the dialog are `sketch.project`, `sketch.intersect`, `sketch.include` and
`sketch.break_link`.

### Insert SVG / Insert DXF

**INSERT > Insert SVG** and **Insert DXF** (model ribbon; in a sketch the
two small icons under Measure; also the File menu, the spacebar search, or
drop a `.svg`/`.svgz`/`.dxf` file on the window) bring a drawing's curves
into a sketch. After the file is chosen it is read in the background: a
progress bar with **Cancel** shows while a large file loads.

In a sketch the drawing goes into it. In model mode it goes into a new
sketch: on a selected planar face, else the dialog asks for a plane (click
an origin plane, construction plane or planar face; until then XY; **Pick
plane** asks again). The new sketch is made by the same undo step as the
insert and is active afterwards.

The dialog (top right of the view) shows the preview on the sketch plane in
teal, with markers for problems: red rings at open ends, orange brackets
with the size at gaps, magenta crosses where curves cross, yellow diamonds
where three or more ends meet. Every value follows the preview at once:

- **Units**: declared units are used as they are; a file without units is
  marked *Assumed* (SVG pixels at 96 dpi, 72 for Illustrator files; DXF by
  `$MEASUREMENT`). The list (mm, cm, m, in, ft, pt, px at 96/72/90 dpi) shows
  the size each choice gives.
- **Size**: width × height in mm. With **Lock** typing one scales both
  (the drawing is fitted to that width or height); without it only that
  direction stretches. **Scale** in %. **Scale by reference**: click two
  points of the preview (curve ends snap), type their real distance, Apply.
- **Position**: the **Anchor** (file origin, centre, a corner; SVG starts
  centred, DXF at its own origin) goes to **X / Y**; **Rotate** (degrees,
  counter-clockwise), **Mirror** X / Y, **Skew** X / Y. On the canvas the
  Move/Copy triad moves (arrows, square) and turns (ring, whole degrees,
  `Shift` 15°) the drawing; the corner squares scale it about the anchor
  (`Shift`: stretch one direction). `Esc` during a drag puts it back.
- **Layers** with their shape counts; layers hidden in the file start
  unchecked. SVG: **Include hidden elements** reads the file again with
  them.
- **Healing**: ends closer than the join tolerance become one point (auto:
  0.01 mm, at most a quarter of the shortest piece); **Remove duplicates**
  keeps a curve drawn twice once; **Close gaps up to …** raises the
  tolerance just above the largest gap listed. The counts (curves, closed
  loops, open ends, gaps, crossings, what was fixed) and the list of
  problems follow; click one to zoom the view to it. The reader's notes
  (skipped text, hatches, …) are under **Reader notes**.
- **As construction geometry**.

**OK** (`Enter`) inserts with `sketch.import_drawing` in one undo step; the
new curves are selected and the status bar gives the counts and the
profiles. **Cancel** (`Esc`) leaves nothing behind. Agents can check a file
first with `sketch.inspect_drawing`.

### Right-click menu

A right-click anywhere in the viewport in sketch mode opens the marking
menu (a right-drag still orbits unless you turn on the marking menu gestures
in Edit → Preferences, and clicking elsewhere or `Esc` closes it without doing
anything). The ring's eight wedges can be reassigned there too. It works with the Select tool and
with a tool active, and right-clicking a curve with the Select tool selects it
first. The entries:

- **Repeat** the last tool (`Repeat Line`, ...), then **OK** and **Cancel**
  while a tool is active (OK does what `Enter` does: ends a drawing tool
  (keeping its segments, creating the spline in progress), creates the offset
  or fillet that is shown, applies the pattern; Cancel does what `Esc` does).
- The tools: Line, Rectangle, Circle, Arc, Polygon, Slot, Spline, Point,
  Sketch Dimension, Fillet, Trim, Extend, Offset, Move/Copy, and *More tools*
  (Midpoint Line, Control Point Spline, Ellipse, Chamfer, Break, Mirror,
  Scale, the patterns, Project).
- **Auto Dimension** (after Sketch Dimension): dimensions the selection, or
  the whole sketch when nothing is selected, until it is fully constrained
  (see the palette's Auto Dimension below).
- The constraints the selection is a complete set of picks for, in the
  order of the CONSTRAINTS panel: with two lines selected Horizontal/Vertical,
  Equal, Parallel, Perpendicular, Fix/UnFix and Collinear, but not Tangent,
  Coincident or Midpoint. On points held together by a coincidence (the
  corner of a line chain) **Delete Coincident** lets them separate.
- On a dimension (right-clicking its text selects it): **Edit Dimension**,
  **Toggle Driven** / **Toggle Driving**, **Radius** or **Diameter** for a
  circle or arc, **Rename** (a small box for the new parameter name; every
  expression that uses the old one follows). While the Dimension tool has a
  pick: the placing choices (see [Sketch Dimension](#sketch-dimension)).
- **Normal/Construction**, then **Cut**, **Copy**, **Paste** and **Delete**
  (Cut and Copy need a selection, Paste a clipboard; see below), **Look At**
  and **Finish Sketch**.

### Cut, copy and paste

Select sketch geometry (click, `Shift`+click, `Ctrl+A`) and press `Ctrl+C`
to copy it, `Ctrl+X` to cut it (a copy, then the same deletion as `Delete`,
one undo step) and `Ctrl+V` to paste. The same three are in the Edit menu
and in the right-click menu of the sketch, and in the command search
(`Space`). The status bar says what happened ("Copied 4 entities").

- **What comes along.** The curves with their points and construction flags,
  and the constraints and dimensions among the copied entities, with their
  values, expressions and the places of their texts. A text comes with its
  frame (or the curve it is set on) and gets a height parameter of its own. Constraints to geometry
  that is not copied stay behind, and so does a **Fix** (the pasted geometry
  is free to move). The origin point cannot be copied; projected geometry is
  pasted as ordinary geometry. Only sketch geometry can be copied yet, not
  bodies.
- **Where it lands.** `Ctrl+V` and Edit → Paste put the geometry where it was
  copied, except that it moves aside by grid steps (down and to the right)
  for as long as it would land exactly on top of geometry that is already
  there: a copy pasted onto its source goes one step aside, the next paste
  one more (a paste you undid leaves its place free). Pasting into
  **another sketch** (edit it first) puts it at the same coordinates. The
  **Paste** entry of the right-click menu puts the middle of the geometry
  where you clicked.
- **Then Move/Copy starts**, with the pasted geometry selected
  (Translate, not copying; see [Move/Copy](#movecopy)): drag it into place
  or type X and Y, then OK or `Enter`; `Esc` leaves it where it was pasted.
  Moving is its own undo step, so one `Ctrl+Z` takes the move back and the
  next the paste.
- **Between instances.** A copy also goes to the system clipboard as JSON
  text, which is what lets `Ctrl+V` fire (the platform only reports a paste
  while the system clipboard holds text) and what pastes between two running
  copies of the application. If another program has since put something that
  is not text on the system clipboard, use Edit → Paste or the right-click
  menu instead of `Ctrl+V`.
- In a text box the keys are the box's own.

### Constraints

The CONSTRAINTS panel works **tool first**: click a button,
then the geometry; the tool's icon follows the cursor, the status bar asks for
the next pick, a pick the constraint cannot take is refused with what it takes
("Parallel takes two lines (not a circle)"), and once the picks are complete
the constraint goes in. The tool stays for the next ones until `Esc` (the
first `Esc` drops a half-made set of picks) or `Enter`, which ends it. **Selection
first**: with geometry selected that the constraint takes, the button, the
right-click menu or the command search (`Space`) applies it at once. Every
constraint is one undo step.

The first pick is the reference and stays where it is; the later picks move
(a point picked for Midpoint always goes to the middle).

| Tool | Takes, in order | What happens |
|------|-----------------|--------------|
| Horizontal/Vertical | a line (or several), or two points | each line becomes horizontal or vertical, whichever is nearer its direction; of two points the second lines up with the first. The command search also has Horizontal and Vertical on their own |
| Coincident | two points, or a point and a curve (either order) | the points become one; a point goes onto the line, circle, arc or ellipse |
| Tangent | a line, arc or circle, and an arc or circle; or a spline or conic and a curve that ends where it does | they touch (two lines cannot; ellipses are not supported yet). A fit point spline continues a line or arc ending at its first or last point; a control point spline or a conic is held tangent to a line, arc, conic or control point spline it meets end to end |
| Equal | the reference line, arc or circle, then any number of the same kind | each takes the reference's length or radius; the tool keeps the reference for the next pick |
| Parallel | two lines | |
| Perpendicular | two lines, or a line and an arc or circle | at right angles; a line normal to a circle runs through its centre |
| Fix/UnFix | any geometry | fixes it where it is (green, it cannot be dragged); applied again it releases it |
| Midpoint | a point and a line or arc (either order) | the point goes to the middle |
| Concentric | the reference circle, arc or ellipse, then any number | they take its centre |
| Collinear | the reference line, then any number of lines | they go onto its line |
| Symmetry | two points, two lines or two arcs/circles, then the line of symmetry | they become mirror images (lines end to end, circles and arcs by centre and radius) |
| Curvature | a control point spline or a conic, and a line, arc, conic or control point spline that ends where it does (either order) | the joint becomes curvature continuous (G2): tangent, with the same curvature on both sides. Lines and arcs together cannot be; fit point splines are not supported yet. Make the ends coincident first |

A constraint the sketch cannot satisfy, or one that other constraints already
imply (a Parallel between opposite sides of a rectangle), is not added: the
status bar says it conflicts or would over-constrain the sketch.

Large sketches: a fully dimensioned framework or outline of about 2000
curves solves in 9 to 31 ms and drags at 2 to 10 ms per pointer move (a
release build; a debug build is a little slower; the first move of a drag
costs a full solve, the next ones reuse what it worked out). AutoConstrain
and Auto Dimension take 57 ms and 33 ms on an imported drawing
of 500 lines and 0.45 s and 0.16 s on 2000 lines; afterwards the
2000-line drawing solves in about 20 ms and drags at about
9.9 ms per pointer move. The degrees of freedom in the status bar
are counted on the same solve (during a drag, on its first move).
Geometry that is fixed or projected, and the origin, are constants for the
solver: dimensioning every outline from the origin does not tie the outlines
together.

### Constraints and dimensions on screen

Constraint glyphs (horizontal, vertical, perpendicular, parallel, equal,
tangent, curvature, concentric, coincident, midpoint, fix, symmetric,
collinear) sit next to the constrained entities. A point on a
curve shows the coincident badge, while two coincident points (the corner of
a line chain) show none; right-click the point and choose **Delete Coincident** to separate
them. Hover for a description, click to select the constraint (the entities
it constrains are highlighted), `Delete` removes it.

Dimensions show extension lines, arrows and their value: `40`, `Ø20`, `R8`,
`30°`; `fx: 20` when an expression drives it, `(40)` when it is driven.
Hovering one shows its name (`d3 = 40`), lights up its geometry and gives a
tooltip with the expression; **Show Dimension Names** in the palette shows
every name. Click a dimension to select it (`Delete` removes it),
double-click it to edit its value (its text is selected, so typing replaces
it; `Enter` applies, `Esc` cancels; with the Dimension tool one click is
enough), drag its text to move it: only the text moves, it stays where it is
put relative to its geometry, and the move is one undo step.

Each entity is coloured by its own state: light while it can
still move, dark once its position and size are fully determined (even while
the rest of the sketch is free; only in the sketch being edited, the other
sketches stay light), green when it is fixed (Fix), purple when
it is projected or included geometry (and the sketch's origin point), yellow
when the geometry it was projected from is gone, orange and dashed for
construction geometry. A free end point of a curve shows as a white dot; an
end point shared with another curve or held by constraints shows none.
Centres and lone points always show, in the colour of their state. With
Show Points off only the lone points (no curve uses them) are drawn.

### Sketch palette

While a sketch is active the SKETCH PALETTE is part of the side panel at the
right (it never covers the canvas or a command dialog), under the tool and its next step:

- **FEATURE OPTIONS**: the types of the active tool (the line, rectangle,
  circle, arc, polygon, slot or spline types), the polygon side count and,
  for a control point spline, its degree (5 or 3). With the Select tool: the
  three selection modes. With Chamfer or Offset: their settings (the chamfer
  type, chain selection).
- **OPTIONS**: Linetype (Centerline and Construction convert the
  selection, or make the geometry drawn next centerlines or construction
  geometry when nothing is selected; `X` is Construction), Look At, Sketch
  Grid, Snap (to the grid), Show Profile (light fill of the closed
  profiles), Show Points, Show Dimensions, Show Dimension Names, Scale Sketch
  at First Dimension (a preference, off by default; see
  [Sketch Dimension](#sketch-dimension)), Show Constraints, Show
  Construction Geometries, Auto project edges on reference (a
  preference; see [Snapping](#snapping-and-inferred-constraints)) and Show
  Projected Geometries; hidden construction or projected geometry is not
  picked or snapped to either. Slice and 3D Sketch are listed, disabled.
- **AutoConstrain** and **Auto Dimension** (one row under OPTIONS):
  **AutoConstrain** adds the constraints the drawing already nearly has
  (corners that almost meet become coincident, lines within the angle
  tolerance of the axes horizontal or vertical, nearly parallel lines
  parallel, nearly equal lengths and radii equal, arcs that leave a line
  smoothly tangent, and so on) and closes those small gaps; it never adds a
  constraint that is implied by the others or that would fight them, and one
  `Ctrl+Z` takes everything back. **Auto Dimension** then adds dimensions
  (sizes first, then positions from the origin) until the sketch is fully
  constrained; with a selection it dimensions only the selection. The
  ⏷ menu next to them sets AutoConstrain's angle (degrees, default 0.5)
  and distance (mm, default 0.01) tolerances, and **Chain dimensions**
  makes Auto Dimension measure positions from the previous point instead of
  from the origin.
- **Finish Sketch**, and in the ⏷ dropdown next to it **Finish with
  AutoConstrain** (AutoConstrain, then Finish Sketch; when nothing could be
  applied the sketch still finishes and the messages panel says so).

The options carry over to the next sketch; the grid, snap, AutoConstrain and
Auto Dimension ones are remembered between runs. See
[Arranging the window](#arranging-the-window) for moving, collapsing and
hiding the palette.

### Sketch keys

| Key | Action |
|-----|--------|
| `L` `R` `C` `D` | line, rectangle, circle, dimension |
| `P` | project (Point, Arc and Spline have no key) |
| `A` | Appearance (the arc has no key) |
| `T` `O` `M` | trim, offset, move/copy |
| `1` `2` `3` | window, freeform, paint selection (the Select tool's mode; no longer the display mode) |
| `Ctrl`+click, `Shift`+click (Select tool) | toggle an entity in the selection, add an entity to it |
| `Shift` (held while picking) | snap to the midpoint of the curve under the cursor |
| `Ctrl` / `Cmd` (held while picking) | no snap and no inferred constraint |
| `X` | toggle construction (the selection, or new geometry when nothing is selected) |
| `E`, `Q` | finish the sketch and extrude (`Q` is Press Pull, which extrudes a sketch's profiles) |
| `Tab`, `Shift+Tab` | next / previous value box |
| `Enter` | with a value typed: accept it and place the point. With nothing typed: end a drawing tool at once (a line chain keeps its segments, a spline in progress is created through its points so far, any other half-drawn shape is dropped). It is not a click |
| `Esc` | in a drawing tool: drop the shape in progress and end the tool (what was made stays); in the other tools: cancel what is half done, then leave the tool; with no tool: clear the selection; with a menu open it only closes the menu |
| `Ctrl+Z` in a line chain | undo the last segment; the rubber band resumes where the segment before it ended |
| right-click | the sketch menu (see above) |
| `Delete` | delete the selected entities or constraints |
| `Ctrl+Z`, `Ctrl+Y` | undo / redo (also while a tool is active); holding them repeats |
| `Ctrl+X`, `Ctrl+C`, `Ctrl+V` | cut / copy / paste the selected geometry (paste starts Move/Copy on it) |

Holding any other key does not repeat it: a held `Enter`, `X` or tool key acts
once.

## Construction geometry

CONSTRUCT makes planes, axes, points and coordinate systems from the geometry
you have. Its menu lists, in order: Offset Plane, Plane at Angle,
Tangent Plane, Midplane, Perpendicular Plane, Plane Through Two Edges, Plane
Through Three Points, Plane Along Path; Axis Through Cylinder/Cone/Torus, Axis
Perpendicular to Face, Axis Through Two Planes, Axis Through Two Points, Axis
Through Edge; Point at Vertex, Point Through Two Edges, Point Through Three
Planes, Point at Center of Circle/Sphere/Torus, Point at Edge and Plane, Point
Along Path; and User Coordinate System. Space finds each by name.

- **Select first, or click afterwards.** Select what the tool needs (faces,
  edges, construction items) and pick the entry: it runs at once. With less
  selected, the **Construction Geometry** window names each missing input
  ("Point 2", "Second plane", ...) and asks for it; click a face, edge, vertex,
  origin plane or axis, or a construction plane, axis or point. **Clear** starts
  the inputs again and **Cancel** leaves nothing behind. An input that cannot
  work (three points in a line, parallel planes) keeps the window open and says
  why; nothing is added to the timeline.
- **Then the values.** The feature's own dialog opens as a live preview:
  distance, angle, plane direction, extent type. **OK** keeps the feature (one
  undo step, however many values you changed), **Cancel** removes it.
- **They stay linked.** A construction feature reads its inputs by their
  persistent names: change the body or the distance behind it and it follows,
  and so does everything built on it. If an input disappears (its face is
  deleted) the feature shows an error instead of a wrong plane. Double-click it
  in the timeline to edit its inputs or values.
- **Where they are.** The browser's Construction folder lists `Plane1`,
  `Axis1`, `Point1`, `UCS1`, ... with a light bulb each (and one for the
  folder); a hidden plane is neither drawn nor picked. Axes are drawn dashed,
  points as small crosses, a UCS as a red, green and blue triad.
- **Details.** Plane at Angle turns a plane about a line from the line's
  reference plane (a model edge's planar face, the sketch of a sketch line).
  Plane Along Path and Point Along Path take a fraction of the path or a
  length, and go on straight past either end; on an axis the distance is
  always a length. Midplane of two planes that meet is the bisector through
  the wedge. A UCS turns about its own X, Y and Z in that order, then moves by
  its offsets, along its own axes.

Agents use `model.plane_*`, `model.axis_*`, `model.point_*` and `model.ucs`
(see the commands reference).

## Inspecting a design

INSPECT in the model ribbon:

- **Measure** (`I`). Click one or two things: a vertex (near the end of an
  edge), an edge, a face, or with Shift a whole body; in a sketch a point or
  curve. The window shows each pick (position, length, radius, diameter,
  centre, area, loop length, volume) and, for two, the minimum distance with a
  dashed line between the closest points, the XYZ delta, the angle, and for two
  circles the centre, minimum and maximum distances. Click a value to copy it;
  **Precision** sets the decimals; **Clear Selection** starts over; a third
  pick starts a new measurement; `Esc` or `I` ends the tool.
- **Interference.** Checks the selected bodies (every visible body when fewer
  than two are selected) and lists each overlapping pair with the volume it
  shares; click a row to select the two bodies. "No interferences detected."
  when clear. Pairs the kernel cannot intersect (mesh bodies, a sphere that
  overlaps another body) are named instead of being passed over. **Include
  Coincident Faces** in the window (`coincident` for agents) also lists the
  pairs that only touch.
- **Analyses.** Curvature Comb, Zebra, Draft, Curvature Map, Isocurve,
  Environment Map, Accessibility, Minimum Radius, Section and Center of Mass
  each open a dialog that changes the view live and shows what it measures
  (areas by colour, the curvature range, the section area, the centre of
  mass). **OK** keeps it as one undo step, **Cancel** (or `Esc`) leaves no
  trace. Analyses live in the browser's **Analysis** folder with a light bulb,
  **Edit** (double-click) and **Delete**, and are saved with the design. They
  cover the selected bodies, else every visible body.
- **Feature Statistics** lists the timeline's features by regeneration time,
  slowest first; click one to select it.
- **Sensor** watches the mass, volume, area or the distance between two bodies
  of the selection and turns red outside the limits you give; the Sensors
  folder of the browser lists them.
- **Dependencies**: right-click a timeline feature and choose **Show
  dependencies**; the window lists what it reads and what reads it.
- **Validate** and **Compare** (UTILITIES > UTILITY) check the bodies'
  topology and show how the second of two selected bodies differs in volume
  from the first.
- **Display Component Colors** gives every component (body, without
  components) its own colour; **Display Mesh Face Groups** shows or hides the
  face-group colours of mesh bodies.

## Inserting

INSERT brings things into the design:

- **Insert Derive** takes the visible bodies of another DeuteriumCAD design (a
  `.cadt` file) as one feature, without its history and without a link back.
- **Decal** puts an image (PNG or JPEG) on a face, following it as the body
  changes; **Canvas** puts a reference image on a plane or planar face: width,
  offset, angle, opacity, flip, and shown through bodies. Both are timeline
  features and take their picture with them when the design is saved.
- **Insert Mesh** and **Import** bring STL, OBJ, 3MF (mesh bodies) and STEP
  (B-rep) files; **Insert SVG** and **Insert DXF** are described in
  [Insert SVG / Insert DXF](#insert-svg--insert-dxf).

## Rendering

**UTILITIES > MAKE > Render** opens the **Render** window, a picture of the
visible bodies path traced on the CPU with their appearances, from the view
the viewport has when you press Render. Nothing is rendered or saved until
you ask:

- **Size**: 1280 × 800, 1920 × 1080, 3840 × 2160, 1024 × 1024 (square), or
  **Custom** width and height (16 to 4096 pixels).
- **Quality**: **Draft** (16 samples per pixel), **Standard** (96) or **High**
  (384). More samples mean smoother shadows and reflections and a longer wait.
- **Ground**: a plane under the bodies that catches their shadows.
- **Render** starts the render on its own thread, so the program stays
  usable. The picture appears at once as a rough one-sample image and
  sharpens pass by pass while a progress bar counts the samples; it is
  shown scaled to fit the window with its proportions kept. **Stop** (the
  same button while rendering) ends the refining and keeps the picture so far.
  Once there is a picture the button reads **Re-render**; use it after moving
  the view (the window notes when the view or the settings have changed since
  the picture).
- Changing the size, quality or ground while a render runs cancels it, and
  so does closing the window. Moving the camera does not: the render keeps
  the view it started from.
- **Save PNG…** asks for a file and writes exactly the pixels shown, at the
  full size of the render; it does not render again. It is available as soon
  as there is a picture, also a rough or stopped one.

Agents render to a file with the `render.image` command (path, size,
samples, bounces, named view, ground); it traces the same scene the same way.

## Meshes (MESH tab)

STL, OBJ and 3MF files come in as **mesh bodies** (MESH > CREATE > Insert
Mesh, File > Import, Open, or drag and drop). A mesh body is drawn, picked
whole and moved, mirrored and patterned like any body, but solids cannot be
combined with it. The MESH tab has the panels CREATE, PREPARE, MODIFY,
ASSEMBLE, CONSTRUCT, INSPECT, INSERT and SELECT; its mesh tools wait for a
mesh body, and the tools DeuteriumCAD does not have yet (Tessellate, Repair,
Plane Cut, Shell, ...) are listed disabled in the panel menus.

- **Lattice Infill** and **Surface Texture** (CREATE) take a *solid* body and
  make a new *mesh body*: there is no B-rep for a lattice or a knurl, so they
  live here and not on the SOLID tab (they are useful for 3D printing, where
  a mesh is what the slicer wants). They are enabled with only solids in the
  design. Both open a dialog, run on **OK** and leave the solid as it was.
  - *Lattice Infill*: the body filled with a **gyroid**, **Schwarz P**,
    **diamond** (TPMS shells) or **cubic** (struts) lattice, a *Cell* size
    (10 mm) and a wall or strut *Thickness* (15 % of the cell); `generate.lattice`.
  - *Surface Texture*: a **knurl**, **ribs**, **hex** cells, **Voronoi** cells
    or **noise** pushed into the surface as real relief (*Period* 2 mm,
    *Depth* 20 % of it, negative carves in), on all faces or only the faces
    given; `generate.texture`.
- **Generate Face Groups** (PREPARE) divides a mesh body where neighbouring
  triangles turn by more than the *Angle Threshold*; groups smaller than the
  *Minimum Face Group Size* join a neighbour. Each group is drawn in its own
  colour and Convert Mesh follows the groups.
- **Reduce**, **Remesh** and **Smooth** (MODIFY) change the triangles of the
  mesh body in place. Each opens a dialog that applies the settings live and
  says how many triangles came out; **OK** keeps it as a timeline feature
  (Edit Feature reopens it), **Cancel** puts the mesh back. The body keeps
  its id and loses its face groups (they number the old triangles): generate
  them again afterwards.
  - *Reduce*: *Type* **Face Count** (default: half the triangles),
    **Proportion** (percent kept) or **Tolerance** (largest deviation, mm);
    *Remesh Type* **Adaptive** (small triangles where the shape has detail)
    or **Uniform**; *Preserve Sharp Edges* and *Preserve Boundaries*.
  - *Remesh*: *Type* **Uniform** or **Adaptive**; *Density* from 0 to 1 (0.5
    keeps the edge length, 1 halves it) or an *Edge Length*; *Preserve Sharp
    Edges* (boundaries always stay).
  - *Smooth*: *Smoothness* from 0 (unchanged) to 1; removes scan noise
    without shrinking the mesh.
- **Convert Mesh** (MODIFY) makes a B-rep body from the mesh and keeps the
  mesh: **Prismatic**, **Hybrid**, **Faceted**, **Subdivision**, **Patches**
  or **Auto Surface**. A mesh that is not closed gives a surface body, with a
  warning. The dialog (and the feature, as `deviation_*` metrics) says how
  far the mesh is from the result: the maximum, the mean, the RMS and the
  share within 0.1 % of the mesh's size.
- **Mesh Info** (INSPECT) reports a mesh's triangles, vertices, area, volume,
  whether it is closed, its connected pieces and its mean edge length.
- **Deviation Analysis** (INSPECT) colours the selected bodies (else every
  visible body) by their signed distance from a reference body, the first
  mesh body unless the command is given another `reference`: green within
  the tolerance (0.1 % of the reference's size), yellow to red outside the
  reference, cyan to blue inside it. The dialog shows the numbers and the
  tolerance; like the other analyses it lives in the Analysis folder.

## Simulation and Generative Design (SIMULATION tab)

The SIMULATION tab runs studies on DeuteriumCAD's voxel solver
(`docs/simulation.md`): **Static Stress**, **Modal**, **Thermal**,
**Shape** (topology optimisation) and **Generative**. Each opens a study
window at the top right of the canvas (the command search opens the same
windows). Its fields take clicks in the viewport like a feature dialog's:
click a field so it is highlighted, then click the model; a click adds, a
click on a picked one removes it, Shift only adds, × clears the field and
Esc stops picking. **+ Force** adds a load and makes its face field the
active one.

A force has a **Direction**: **Normal** (perpendicular to its faces,
pushing into them: the default), **Along** (a planar face's normal or a
straight edge you click) or **Vectors** (its X, Y, Z components in N);
**⇅ Flip** reverses Normal and Along, and **Magnitude** is in N. Blue
arrows on the loaded faces show which way it acts and how much.

### Generative Design

1. Model the parts to connect (bolt pads, bosses) and the keep-out regions
   (tool access, neighbouring parts) as bodies. Select the pads first if
   you like: they go straight into Preserve Geometry.
2. **SIMULATION > Generative**. With **Preserve Geometry** active, click
   each body to keep (green); click **Obstacle Geometry** and click the
   keep-out bodies (red). A body is one or the other.
3. Click **Fixed** and click the faces that are held (amber, with
   padlocks), then **+ Force** and the faces that carry the load; set its
   direction and magnitude. Constraints and loads go on preserves only, and
   a face takes one or the other.
4. Under DESIGN CRITERIA set the **Mass target** (the share of the design
   space to fill; 0.2), the **Material** (from the first preserve unless
   you pick one), the **Resolution** (elements along the longest side;
   more is finer and slower) and the **Iterations**. **Margin** is how far
   the design space reaches past the preserves (Auto: a fifteenth of their
   size).
5. The line over **Generate** says what is still missing; once it says
   **Ready**, click **Generate**. A progress bar counts the iterations while
   you keep working; **Cancel** stops it and adds nothing. A study of a few
   pads takes from a few seconds to a minute at the default resolution.
6. The outcome appears as a mesh body (a Generative feature in the
   timeline, one undo step), selected, with its mass, largest stress,
   displacement and safety factor in the window and the status bar.
   **Convert to B-rep** makes a smooth solid of it.
7. To change the study, double-click its feature in the timeline (or the
   outcome): the window opens with its inputs and **Generate again**
   designs it anew.

## Selecting in model mode

### Hover and click

- **Hover.** The face under the pointer turns light blue; within a few
  pixels of an edge the edge is drawn as a light-blue thick line instead (it
  wins over the face). What is highlighted is what a click
  takes. Edges behind other faces are never taken.
- **Selected** faces are drawn in a stronger blue and selected edges as
  blue thick lines; they stay so while you hover other things. A body
  selected as a body (its browser row, Select Body Priority, a window) or a
  mesh body under the pointer is tinted blue all over. The blue is a tint:
  the face keeps its shading and the body its colour or material under it.
  Behind an active sketch the tints are fainter, as the bodies are. The
  colours come with the theme (the **Appearance** menu, or Edit >
  Preferences > Appearance); every theme keeps them clear of its canvas.
- **Click** selects that face or edge, and only it: not its body. A mesh body
  (no faces) is selected as a body. Select the body itself in the browser,
  with SELECT > Selection Priority > Select Body Priority, or with a window.
- **Shift+click** adds to the selection, **Ctrl+click** removes from it; a
  plain click replaces it and a click on empty canvas clears it (with Shift or
  Ctrl held it is kept). The key counts when it is down as the button goes
  down or comes up, so letting it go together with the button is fine.
- A **click** is a press and release with the pointer staying within a few
  pixels (6 points) of where the button went down, however long the button
  is held; while it is down the highlight stays on what it went down on.
  Moving further starts a window (or lasso, or paint) instead.
- The status bar says what is selected ("1 face, 2 edges") at its right end,
  and after every click or window what it did ("Selected: 2 faces").
- **Double-click an edge** to select its loop: the ring of edges around the
  face on the side of the pointer (Shift adds the loop). Double-clicking a
  face still edits the feature that made its body.
- The right-click menu adds groups to the selection: **Select Tangent Chain**
  (the edges that continue the selected edges smoothly), **Select Loop**,
  **Select Tangent Faces** (the faces that meet the selected faces smoothly),
  **Select Feature Faces** (every face the feature of the selected face made)
  and **Select Body Faces**.
- Hide / Show (`V`) works on the bodies of the selected faces and edges
  too; tools whose targets are bodies (Move/Copy, the patterns, Combine,
  Split Body, Remove) need the bodies themselves selected.

### Window, Freeform and Paint

SELECT chooses how a drag on the canvas selects, and what it can take. A
drag starts once the pointer is more than 6 points from where the button
went down (a shorter one is a click):

- **Window Selection**: dragged left to right it takes what lies completely
  inside the box; dragged right to left (a dashed box) what the box touches,
  also a body whose edge crosses it or a face the box lies inside.
  **Freeform Selection**: a lasso, run clockwise it encloses, counter-clockwise
  it crosses. **Paint Selection**: whatever the pointer passes over.
- With no key what the drag takes replaces the selection; **Shift** adds it,
  **Ctrl** removes it. **Esc** while dragging gives the drag up and leaves the
  selection as it was. The status bar says what the drag took and what is
  selected now ("Window selection: 1 body added; selected: 2 bodies").
- **Selection Priority** decides what a click or a drag takes: the default
  (a click takes the face or edge, a drag takes bodies), or only bodies,
  faces or edges. **Selection Filters** switch bodies, faces and edges off as
  kinds.
- **Select All** (`Ctrl+A`) takes every visible body (every entity of the
  active sketch) and **Invert Selection** takes the visible bodies that were not
  selected, and only those. Hidden bodies are never taken.

### Selection fields in the dialogs

Every tool dialog has a selection field for each of its inputs (see [Tool
dialogs](#tool-dialogs) for how they are filled from the selection and
cleared): it shows **Select** while empty and what it holds otherwise ("3
edges", a body's name). The active field (drawn highlighted) takes the
clicks in the viewport, every one of them until OK or Cancel; click another
field to make it the active one (clicking the active one keeps it active).
Its **×** empties it, **Clear All** empties them all.

- In the active field a click adds what it hits, a click on something it
  holds removes it, **Shift** only adds and **Ctrl** toggles (Ctrl+click on a
  held edge removes it; the Modify tools change their selection with
  Ctrl+click once the preview shows). A click is the same as on the canvas:
  a wandering pointer or a held button still picks, and the field shows the
  new count. The field takes
  only what it lists (a Faces field ignores edges). A **double-click** on an
  edge adds its loop (the ring around the face on the pointer's side), on a
  face in a Faces field the faces that meet it smoothly.
- The picks land on the bodies as they were before the feature, while the
  preview shows the result: an edge the fillet rounded away is still there to
  click off again. What the field holds is drawn in the selection blue on
  those bodies (the rounded-away edge as a blue line where it was), what a
  click would take in the light hover blue; the preview keeps its own
  colour. The preview follows every change; OK keeps the feature and
  every change as one undo step, Cancel takes it all back. A field emptied by
  its last click leaves the feature waiting (OK is off) for a new pick.
- **Shift held is a selection mode**: while Shift is down your
  clicks only add to the field (drawn in the selection blue, counted in the
  field, "release Shift to apply" in the status bar) and nothing is
  computed; when you let go of Shift the field takes them all and the preview
  runs once. This works in the selection fields, for Extrude's profiles and
  planar faces, and in a tool still waiting for its first pick (Fillet,
  Chamfer, Shell, Offset Face, Press Pull and Extrude with nothing
  selected): the feature is made once, with everything you picked. A plain
  click still previews at once; OK with Shift still down applies the
  gathered picks first.
- **Fillet** and **Chamfer**: the Edges field takes edges and faces (a face
  adds all its edges; clicking it again when they are all held removes them).
  **Tangent Chain** (on by default) adds the edges that continue the picked
  ones smoothly, such as the arc of an earlier round and the edge after it;
  the chain is found again whenever the design recomputes.
- The other fields: Shell, Draft, Offset Face, Split Face, Silhouette Split
  and Emboss **Faces**; Replace Face **Source Faces** and **Target Face**;
  Split Face and Split Body **Splitting Tool** (a plane, a planar face or a
  straight edge or axis to cut through at an angle); Offset Plane **Plane**;
  SURFACE Extend and Ruled **Edges**; Untrim **Faces**; the body fields of
  Split Body, Combine, Move/Copy, Scale, Mirror, the patterns, Deform,
  Remove, Delete, Unstitch, Stitch, Thicken, Reverse Normal, Trim, Fill,
  Interference, Compare, the MESH tools and the ASSEMBLE tools; the sketch
  fields of Sweep, Loft, Pipe, Rib, Web, Emboss and the SURFACE Extrude,
  Revolve and Patch (click a sketch's curves or a profile, or its row in the
  browser); the construction tools' fields (faces, edges, planes, axes and
  points). Draft's Pull Direction keeps its own list and **Select** button.
- Started with nothing selected, every tool opens its dialog waiting for the
  first pick; once its required fields are filled the tool runs (Fillet's
  first edge makes the fillet). Press Pull turns a picked face into an
  Offset Face and a picked edge into a Fillet.

### Delete

`Del` (and Edit > Delete selection, the right-click **Delete**) deletes by
what is selected (`edit.delete`) at once; MODIFY > **Delete** opens its tool
dialog with the selection in its **Objects to Delete** field (a click on a
body adds it, on the SURFACE tab or on a surface a click takes the face) and
deletes on OK, the same way:

- in a sketch, the selected sketch geometry, constraints and dimensions;
- bodies get a **Remove** feature each (roll it back or delete it to bring
  the body back), one undo step for all;
- faces on the **SURFACE** tab, and faces of a surface body on any tab, are
  unstitched and deleted without healing (a **Delete Face** feature per body;
  the rest of the body stays one body, a solid becomes a surface body);
- a solid's face on the SOLID tab is refused: deleting it and healing the
  body (Delete Face) is not available yet; the status bar says to
  use the SURFACE tab's Delete or to select the body;
- timeline features are deleted at once when nothing depends on them; when
  other features do, a question lists them and **Delete All** deletes them
  too, one undo step;
- edges cannot be deleted (the status bar says so).

Agents use `select.set` (bodies, features, faces, edges, entities, with
`mode` replace, add, remove or toggle), `select.chain`, `select.loop`,
`select.tangent_faces`, `select.feature_faces`, `select.body_faces`,
`select.all`, `select.invert` and `edit.delete`; `select.get` returns the
selection with its summary.

## Parameters

Edit → Parameters (or the browser entry, or MODIFY → Change Parameters)
opens the table. **User Parameters** have a name, an expression (`10 mm`,
`2 * width`, `sin(30 deg) * 5 mm`) and a comment; ✕ deletes one, unless an
expression uses it (the table then says which). **Model Parameters** are the
sketch dimensions (`d1`, `d2`, … or the names you gave them) with their
expression or value, unit, sketch and whether they are driven: type a value
(`30`, `30 mm`) or an expression to change the dimension. ✎ renames a
parameter of either kind and every expression that uses it follows. Any
dimension or feature value can reference parameters and dimensions;
changing one regenerates only the affected features.

## Files

- **Save / Open** use the native `.cadt` format (text, versioned).
- **Import** STEP (`.step/.stp`) or STL. Imported bodies become an Import
  feature and can be cut, joined and patterned like any other body.
- **Export** STEP (exact geometry), STL or OBJ (meshes), or 3MF, by the
  extension you choose in the Save dialog. For a mesh with a say in how it is
  made, use **Export Mesh** (below).
- **Export Mesh** (UTILITIES > MAKE; also in the spacebar search) saves bodies
  as a mesh for a slicer or other software. Its dialog has a **Bodies** field
  (the selected bodies; with nothing selected, every visible body; clicks in
  the viewport add and remove bodies, × and Clear All empty it), the
  **Format** (STL binary, STL ASCII, OBJ, 3MF), the **Units** (millimeters,
  centimeters, inches: STL and OBJ have no unit, so the numbers are scaled;
  a 3MF names its unit) and the **Refinement** that cuts curved faces into
  triangles: **Low** (0.1 mm surface deviation, 25° normal deviation),
  **Medium** (0.02 mm, 15°), **High** (0.005 mm, 8°) or **Custom**, which
  shows the *Surface Deviation* (mm) and *Normal Deviation* (degrees) to
  type. The dialog says how many **Triangles** the result has and counts again
  when a value or the model changes. **OK** opens the Save dialog with the
  format's extension and writes the file; **Cancel** and **Esc** close it.
  With file dialogs off (a scripted session) OK says so in the status bar.
  A 3MF has one object per body with shared vertices, so a slicer sees closed
  solids. The command behind it is `io.export` (`format`, `ascii`, `units`,
  `refinement`, `chord`, `angle`, `dry_run`).
- **Insert SVG / Insert DXF** put 2D drawings into a sketch (see
  [Insert SVG / Insert DXF](#insert-svg--insert-dxf)).
- **Screenshot** saves the window as PNG.
- **Document settings…** (also in the sketch Grid Settings menu) sets the
  document's length and angle units, the decimal places of labels, and a
  fixed grid spacing and snap increment. They are saved with the document
  and changed as one undo step. Bare numbers you type (sketch boxes,
  dimension edits, dialogs, the Parameters window) are read in these units;
  a suffix always wins (`25.4mm`, `1/2in`, `5ft 3in`, `90°`), and
  expressions mix units (`Width + 1in`). Changing the units never rescales
  existing geometry: a 50.8 mm line reads `2 in` in an inch document. See
  [Document units](document-units.md).

## Library (Data Panel)

DeuteriumCAD's Data Panel keeps designs in **hubs** (storage
locations), each holding **projects**, folders and **designs**, and every save
of a design is a numbered **version** (`v1`, `v2`, ...) with a description
that can be flagged as a **milestone**. A hub is a plain folder, on the local
disk or on a mapped or networked drive (so a shared drive is a shared hub), or
a **Google Drive**, reached through Google's API rather than a sync client
(DeuteriumCAD only sees the files it created there; the same projects, versions
and milestones live in a `DeuteriumCAD Library` folder of that Drive). Inside a
folder hub every design is a `<Name>.cadtd` directory holding `design.ron`
and one `vN.cadt` document per version, so the history survives any copy of
the folder.

### The Data Panel

The grid icon at the left end of the menu bar, **View > Data Panel** or
**Ctrl+Alt+P** shows and hides the panel; it slides in at the left of the
window, ahead of the browser, and the app remembers whether it was open and
how wide.

- **Tabs** at the top, one per hub. A hub that cannot be used (its folder has
  gone, a Google Drive that is not signed in) shows the problem in its tab;
  a Drive tab offers **Sign in**.
- At a hub's root: **New Project** (type the name, Enter), the box that
  filters the projects by name, and the projects, pinned ones first, each
  with its last change. Hover a project for **Pin** / **Unpin**;
  double-click to enter it.
- Inside a project: the back arrow, the breadcrumbs (Home, the project, the
  folders; click one to go up), **New Folder**, **Upload** (`.cadt` files
  become designs at `v1`) and the search box, which finds folders and designs
  anywhere in the project. Folders come first, then the designs: the name,
  the latest version `vN`, a flag when that version is a milestone, and an
  arrow that opens the **version list**, newest first, with each version's
  description, author and time. Hover a version for **Open**, **Promote**
  and **Create Milestone** (or **Edit Milestone**). Double-click a folder to
  enter it, a design to open its latest version; the open design is drawn in
  blue.
- Right-click a folder or design: **Open**, **Rename** (in place: Enter
  commits, Esc cancels), **Move…** and **Copy…** (a tree of the hub's
  projects and folders), **Create Milestone**, **Version History** and
  **Move to Trash**. Right-click a project: **Open**, **Pin** / **Unpin**,
  **Rename**, **Move to Trash**.
- **Trash** at the bottom of a project lists what was trashed with where it
  came from: **Restore** puts it back, **Delete forever** (asked twice)
  removes it.
- A name that cannot be used (`/ \ : * ? " < > |`, leading dots) or that is
  taken is refused with the reason at the bottom of the panel and in the
  status bar.

### Saving

- **File > Save** (Ctrl+S) on a new document opens **Save**: a **Name** and
  a **Location** tree of the hubs' projects and folders, with **New Folder**
  and **New Project**; the design becomes `v1` and the menu bar shows its
  name and version (`Plate v1`).
- Ctrl+S on a design opens **Save Version**: a **Version Description**, and
  **Milestone** with a milestone name; OK (or Enter) writes the next version.
- **Opening an older version** (Open in the version list) marks the
  document **out of date** in the menu bar; Ctrl+S then opens **Save As
  Latest**, which warns that the new version will not contain the changes of
  the newer versions and writes what is open as the latest. **Promote** in
  the version list does the same with a stored version. Nothing is ever
  lost: the newer versions stay in the history.
- **File > Save As…** (Ctrl+Shift+S) makes a new design (at `v1`) from the
  document; **File > Save to File…** writes a plain `.cadt` file outside the
  library, and a document opened from a plain file is saved back to it.
- **File > Upload…** uploads `.cadt` files into the project or folder the
  panel shows.

### Preferences

**Edit > Preferences > General** has **Auto hide sketch on feature creation**
and the **Marking menu** (see [Right-click menu](#right-click-menu)):

- **Marking menu gestures** (off by default). Off, a right-drag always
  orbits. On, press the right button and flick the pointer 24 points or more
  towards a wedge within 0.3 s, then release: the wedge's command runs
  without the ring (a small label shows which one). A right-drag that is
  slower, or that starts after you hold the button for a moment, still
  orbits; a plain right-click opens the ring. The Sketch wedge opens the
  Sketch ring where you pressed. Shift + middle-drag and Alt + left-drag
  orbit whatever the setting.
- **Wedges of the first ring**: the eight wedges (Top, then clockwise) with
  what each runs. Click a wedge, search the list (the eight default items
  first, then every command that Space finds) and click the one you want;
  **Reset to defaults** puts back Repeat, PressPull, Redo, Hole,
  Sketch, Move/Copy, Undo, Delete. The choices apply to the ring and to the
  gestures, and are kept between runs. A command that does not apply right
  now (a sketch tool in model mode that needs a plane, say) is greyed in the
  ring.

**Edit > Preferences > Library…** lists the hubs (name, kind, path) with
**Remove** (the files stay). **Add a hub** takes a name and a folder
(**Add Folder…** picks it; it is created when missing). **Add Google
Drive…** asks for a tab name, the **Client id** and **Client secret** of an
OAuth client (type Desktop app) of a Google Cloud project, and a root folder
name (`DeuteriumCAD Library` by default); **Sign in** opens Google's consent page
in the browser and waits for it ("Waiting for the browser…", **Cancel**)
while the window stays usable. The hubs, with a Drive's client and its
sign-in, are kept with the window layout and come back at startup. On first
run the app makes a hub `Local` at `Documents/DeuteriumCAD Library` in your home
folder; `DeuteriumCAD --library DIR` or the `DEUTERIUMCAD_LIBRARY` environment variable
choose another folder.

See `docs/commands.md` (Library) for the `library.*` commands agents use.

## Agents

While the app runs it listens on `127.0.0.1:7391`. Start `deuteriumcad-mcp` as an
MCP server in your agent tool and it will operate on the live session; what
the agent does appears in the timeline and can be undone like any edit.
