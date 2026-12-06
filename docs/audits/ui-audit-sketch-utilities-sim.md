# UI audit: the SKETCH ribbon, the UTILITIES tab and the SIMULATION tab

Date: 2026-10-13. Branch `audit/ui-sketch-utilities-sim` (from `origin/main` at
`9d012b3`). No product code was changed; the throw-away probe tests used for
this audit were deleted before the commit.

Janelle asked for "a general audit of tools in use and their completeness,
effectiveness, and UI elements". The audits of 2026-10-11 worked at the command
level (API, MCP, a UI test that starts the tool). This one is from the user's
seat: what happens when she clicks each button, what she sees, and whether the
result is right.

Scope:

1. The SKETCH tab: CREATE (and its menus), MODIFY, CONSTRAINTS, the INSPECT /
   INSERT / FINISH buttons, the SELECT modes, the sketch palette and the
   right-click menu.
2. The UTILITIES tab: MAKE, ADD-INS, UTILITY.
3. The SIMULATION tab: every study and the results.

Handled by other agents, noted here in one line each and not audited in depth:
**3D Print** (becoming Export Mesh), **Render** (getting a preview window),
**Generative Design** (see "Generative Design" below for what this audit saw in
its window).

## How it was checked

Everything ran headlessly; no window was opened and no input was injected on the
desktop.

- **The real application, headless** (`headless::new_app`, 1480 x 920 at 1.0
  pixels per point): pointer events at the position of the button (found with
  the `ui::mark` registry), clicks in the viewport on faces and sketch geometry,
  keys, typed digits. The CPU renderer (`DEUTERIUMCAD_PREVIEW_DIR`) wrote PNGs of
  what the user would see; I looked at them with the Read tool (they are not
  committed).
- **Per-tool clicks.** Thirty ribbon buttons (Select, Point, Sketch Dimension,
  the 12 MODIFY icons, the 12 constraints, Measure, Insert SVG, Insert DXF) were
  clicked and the tool each started and its status line recorded. Thirty rows of
  the CREATE and MODIFY panel menus (families and submenus included, found by
  hovering the submenu) were clicked the same way. The seven split buttons'
  main parts were not clicked one by one (they carry no test mark); their
  variants were, through the menu rows, and `R`, `C`, `D` were used in the
  session below.
- **A realistic sketch session through the UI** (keys `R`, `C`, `D`, the Fillet
  ribbon button with a typed radius, the palette's AutoConstrain and Auto
  Dimension, the Extrude button): rectangle, circle, dimension, fillet, auto
  dimension to fully constrained, then the Extrude dialog.
- **The simulation studies** set up by clicking faces in the viewport and
  pressing the dialog's buttons, and the same commands timed alone with
  `app.run`. A standalone release-profile probe (a scratch Cargo project outside
  the repository, against the `cad-sim` crate) timed the solvers without the dev
  profile's optimisation level.
- **Timing caveat.** The test profile builds the workspace crates at
  opt-level 1 and dependencies at 3 (`Cargo.toml` `[profile.dev]`); the machine
  was shared with other agents' builds (16 cores, rayon work-stealing), so all
  times are indicative. The release probe is not a cure: a static solve of a
  1 536-element plate took 4.1 s there against 5.6 s in the dev profile, and
  the modal solves it timed took 73 s and 291 s. Ratios and orders of magnitude
  are what matter.

Not verifiable headlessly, marked **[unverified]** where it matters: the 3D
viewport itself (the CPU renderer skips GPU callbacks, so colour maps, the grid
and selection tints were checked through the frame data and the code, not by
eye), hover tooltips, the native file choosers behind Insert SVG / DXF, Open
Script, Export, and the exact position of egui windows in a real OS window
(they run the same code, but only the headless render was seen).

Ratings: **OK**, **Minor gaps**, **Major gaps**, **Broken or unusable**, **Not
wired**. Severity: **P0** blocks basic use, **P1** a main workflow is badly hurt,
**P2** a noticeable gap or defect, **P3** polish. Fix sizes: **S** (an hour or
two), **M** (a day), **L** (several days). **UI-only** means the command already
supports what the UI cannot do.

Read first (so that fixed items are not repeated):
[`docs/behaviour/sketch.md`](../behaviour/sketch.md) section 10
(the DeuteriumCAD mapping), [`audit-sketch-create.md`](audit-sketch-create.md),
[`audit-sketch-modify-constrain.md`](audit-sketch-modify-constrain.md) and
[`docs/simulation.md`](../simulation.md).

## Summary

The sketch environment holds up: every button and every menu row starts the tool
it names, the realistic session worked end to end, and what remains are
layout, reachability and "not available yet" items. The UTILITIES tab is thin
but honest; its windows have real layout problems. **The SIMULATION tab is where
the user-visible problems are**: studies freeze the application for seconds to
minutes, the setup window hides the tab it was opened from, the setup is blind
(nothing in the viewport shows the fixed faces or loads), Thermal fails for the
most common setup, and a result outlives the model it was computed on.

| # | Tool | Location | Rating | Sev | One-line issue |
|---|------|----------|--------|-----|----------------|
| | **SKETCH** | | | | |
| S1 | Ribbon layout | SKETCH tab | Minor gaps | P2 | The ribbon is 1466 px wide: Extrude and Finish Sketch are off screen in a window under 1470 px (a 1366 laptop); INSPECT, INSERT and SELECT are folded into one SKETCH group |
| S2 | Select, Window / Freeform / Paint, filters | CREATE (first button), palette, keys `1` `2` `3` | OK | P3 | The three modes and the filters live only in the palette (and keys); no SELECT panel on the ribbon |
| S3 | Line, Midpoint Line | CREATE split button, `L` | OK | | Verified from ribbon, menu and palette |
| S4 | Rectangle (3), Circle (5), Arc (3), Polygon (3), Slot (5), Fit / Control Point Spline | CREATE split buttons, `R` `C` | OK | | Every variant started from the dropdown rows; hints and palette rows match |
| S5 | Ellipse, Conic Curve, Text | CREATE menu only | OK | P3 | No ribbon button; reachable only through CREATE (menu) or the right-click "More tools" |
| S6 | Point | CREATE | OK | | |
| S7 | Mirror | MODIFY icon, CREATE menu | OK | P3 | Sits in MODIFY on the ribbon but in CREATE in the menus (and in the spec) |
| S8 | Circular / Rectangular Pattern | MODIFY icons, CREATE menu | Minor gaps | P3 | The dialog cannot set Symmetric or suppress instances; the commands can (UI-only, M) |
| S9 | Project | CREATE split button, `P` | OK | | |
| S10 | Intersect, Include 3D Geometry | CREATE menu > Project / Include | OK | | |
| S11 | Project To Surface, Intersection Curve, Spun Profile, Isoparametric Curve | CREATE menu > Project / Include | Not wired | P3 | Four greyed rows "(not available yet)"; there are no commands (L) |
| S12 | Sketch Dimension | CREATE, `D` | OK | | Typed 50 on a line: line became 50 long, dimension kept |
| S13 | Fillet, Chamfer (3 types), Trim, Extend, Break, Offset, Blend Curve, Move/Copy, Sketch Scale | MODIFY icons and menu | OK | | All started by click; a typed fillet radius worked in the session |
| S14 | Constraints (12 tools) | CONSTRAINTS | OK | P3 | Icon-only; no panel menu |
| S15 | AutoConstrain, Auto Dimension, Finish with AutoConstrain | Palette footer only | Minor gaps | P3 | Gone when the palette is hidden; AutoConstrain is not in the right-click menu; the ribbon's Finish button has no dropdown |
| S16 | Measure | SKETCH group, `I` | OK | | Line to circle: distance, deltas, lengths, radius, area |
| S17 | Insert SVG, Insert DXF | SKETCH group | OK | | Native chooser **[unverified]**; covered by the Insert audit |
| S18 | Extrude, Finish Sketch | SKETCH group | Minor gaps | P3 | Both throw the camera to the iso view and fit it (`dialogs.rs:4980`, `app.rs:1458`) |
| S19 | Palette: Slice | OPTIONS | Not wired | P2 | Disabled, "(not available yet)" (`sketch_settings.rs:955`) (M) |
| S20 | Palette: 3D Sketch | OPTIONS | Not wired | P3 | Disabled, "(not available yet)" (`sketch_settings.rs:1014`) (L) |
| S21 | Right-click: marking menu ring and context menu | Right-click | Minor gaps | P2 | The Hole wedge is permanently disabled (`marking_menu.rs:195`) though `model.hole` exists (UI-only, S); the view cube is drawn over the context menu's shortcut column |
| S22 | Keyboard shortcuts | `keymap.rs` `DEFAULTS` | OK | | `L R C P D T O M X` and `1 2 3`, as specified |
| | **UTILITIES** | | | | |
| U1 | 3D Print | MAKE | (other agent) | | Becoming Export Mesh |
| U2 | Render | MAKE | (other agent) | | Getting a preview window |
| U3 | Scripts and Add-Ins | ADD-INS | Minor gaps | P2 | The window opens at the screen's top-left over the ribbon; Esc does not close it; ✓ ✗ → show as boxes; no Save; a failing script keeps its earlier steps |
| U4 | Agent | ADD-INS | Minor gaps | P3 | A button that only writes one line to the status bar |
| U5 | Change Parameters | UTILITY (big button) | Minor gaps | P2 | Opens top-left over the ribbon; the delete and rename buttons are boxes; no unit column or favourites; one error text leaks `None` |
| U6 | Compute All | UTILITY (icon), `Ctrl+B` | OK | | "Compute All: 30 features recomputed in 20 ms" |
| U7 | Preferences | UTILITY (icon) | Minor gaps | P2 | Three pages; no units, orientation, navigation, graphics preferences |
| U8 | Compare | UTILITY menu | Minor gaps | P3 | A pick-two-bodies dialog, then one status line; no visual difference |
| U9 | Validate | UTILITY menu | Minor gaps | P3 | One status line; only the first problem; the Messages panel is not opened |
| U10 | Panel menus (MAKE, ADD-INS, UTILITY) | The three-dot buttons | OK | P3 | Scripts, Compute All, Preferences are unlabelled icons on the ribbon |
| | **SIMULATION** | | | | |
| M1 | Study windows (all studies) | Opened from STUDY | Major gaps | P1 | The window opens at the top-left and covers the STUDY buttons and the browser; Esc does not close it (S) |
| M2 | Static Stress | STUDY | Major gaps | P1 | Picking works but the setup is blind; one result; the UI freezes for the length of the solve; the stress is mesh dependent |
| M3 | Modal Frequencies | STUDY | Broken or unusable | P0 | 10 s on a 100 x 10 x 10 bar at the default resolution; 518 s on an 80 x 60 x 6 plate with a hole; the UI is frozen throughout |
| M4 | Thermal | STUDY | Major gaps | P1 | Heat and convection without a fixed temperature fail: "select a body first" |
| M5 | Shape Optimization | STUDY | Major gaps | P1 | The mesh result sits inside the opaque source body; the source is not hidden |
| M6 | Generative Design | STUDY | (other agent) | | Same window placement and blind setup as the others |
| M7 | Results: Clear, legend, Physical Material | RESULTS | Major gaps | P1 | Legend with min and max only; no deformation, probe or result choice; results survive edits, undo, Remove Body and New |
| M8 | Studies as documents | | Major gaps | P1 | Not in the browser or timeline, not saved; reopening loses the setup |
| M9 | Studies from the spacebar search | Space | Minor gaps | P2 | Opens a raw command form (type `body/name`, JSON lists), or fails silently (Thermal) |
| M10 | Optimize Parameters | Space only | Not wired | P2 | `optimize.parameters` has no button, window or result view; only a JSON form |

## Fix first

1. **Run studies off the UI thread, with progress and Cancel; stop Modal from
   taking minutes on thin parts** (M2, M3). The dialog calls `app.run`
   synchronously inside the frame (`sim_ui.rs:344`). Modal does up to 40
   subspace iterations of 12 conjugate-gradient solves to 1e-9 (`cad-sim`
   `studies.rs:219-288`), which on a plate costs 83 s at 16 elements and 518 s
   at the default 32. L, plus M for the solver.
2. **Anchor the study, Scripts and Parameters windows like the tool dialogs**
   (right edge under the view cube) and let Esc close them (M1, U3, U5).
   `sim_ui.rs:212`, `script_ui.rs:77` and `dialogs.rs:2908` have no
   `.pivot(...)`/`.default_pos(...)`, where the tool dialogs, Measure and the
   sketch dialogs anchor `RIGHT_TOP`. A few other windows share the problem
   (Configurations, Motion Study, Feature Statistics, Materials, Keyboard
   Shortcuts); one common default placement would settle all of them. S,
   UI-only. Highest return for the effort.
3. **Thermal: take the body from the heat and convection sets too** (M4).
   `sim_ui.rs:127-138` looks at `fixed` and the temperature sets only. S,
   UI-only.
4. **Make the study setup visible** (M2): tint the fixed and loaded faces in the
   viewport, list the faces by name with a remove button each, say which
   material is used (default: steel), let a load take a direction (face normal),
   a pressure, and gravity a direction. The commands already take pressure
   (`simulate.static` `loads[].pressure`). M, partly UI-only.
5. **Shape Optimization: show the result** (M5): hide or ghost the source body
   when the optimised mesh body is made, or draw the density on the new body. S.
6. **Results**: a result picker (stress, displacement, safety factor: `show` is a
   command argument the dialog never sets), min and max markers and a probe, a
   deformation scale, a summary panel instead of one status line, and clear the
   result when the body changes (M7). S for clearing stale results, L for the
   rest.
7. **Keep a study as an object** (browser or timeline, saved with the design,
   editable) (M8). L.
8. **Route the spacebar entries to the study windows** and give Optimize
   Parameters a window (M9, M10). `dialogs::run_named` falls through to
   the generic form for every `simulate.*` command (`dialogs.rs:5023-5041`). S
   for the routing, M for Optimize.
9. **Honest errors** (M2): an empty Fixed list says "the faces in 'fixed' touch no
   element; raise the resolution"; a face on another body says "face 1:5 is not
   on the study's body" (an internal id). S.
10. **Warn that the numbers depend on the mesh** (M2): the same plate gives a
    maximum stress of 13.7, 50.2 and 89.3 MPa at 16, 32 and 64 elements, a
    safety factor of 18.2, 5.0 and 2.8, with no hint. M.
11. **Sketch ribbon width** (S1): pin Finish Sketch (and Extrude) at the right
    end outside the scrolling area, or fold the ribbon at narrow widths. S to M.
12. **Enable the Hole wedge** of the marking menu (S21). One line, `H` already
    works. S, UI-only.
13. **Slice** in the sketch palette (S19). M.
14. **Replace the glyphs the font lacks** (✕ ✎ ✓ ✗ →) with drawn icons or ASCII
    (U3, U5, M2, S8). S.
15. **Pattern dialogs: Symmetric and Suppress** (S8). M, UI-only.

---

# 1. SKETCH

## 1.1 The ribbon (S1, S14, S18)

What I ran: entered a sketch on a fresh document at 1480 x 920 and read the
ribbon (PNG `sk-ribbon`: Select, Line, 2-Point Rect, Center Circle, 3-Point Arc,
Inscribed, Slot, Fit Spline, Point, Project, Dimension under "CREATE", twelve
small icons under "MODIFY", twelve under "CONSTRAINTS", then Measure with the
two Insert icons, Extrude and the green Finish Sketch under "SKETCH").
Measured the ribbon at window widths 1280, 1366, 1480, 1600 and 1920 (the
ribbon is a horizontally scrolling strip, `ui.rs:621`).

What I saw:

- The ribbon content is 1466 px wide at every window width: Measure and the
  Insert icons begin at x = 1282, Extrude and Finish Sketch end at 1466. In a
  window narrower than about 1470 px (a 1366 x 768 laptop, or a 1280 px
  window; the application allows 800) **Extrude and Finish Sketch are off the
  screen** until the ribbon
  is scrolled (mouse wheel over the ribbon). Finish Sketch also exists in the
  palette footer (`sketch_settings.rs:613`), so the sketch can always be left;
  Extrude has no second home except `E` and the Extrude entry of the SOLID tab.
- The spec lists the panels CREATE, MODIFY, CONSTRAINTS, INSPECT, INSERT,
  SELECT, FINISH SKETCH (`sketch.md` 1.4). The ribbon folds INSPECT (Measure),
  INSERT (Insert SVG, Insert DXF), Extrude and FINISH into one "SKETCH" group
  (`ui.rs:706-748`, the comment says a panel each would not fit the default
  window) and has no SELECT panel: the selection modes live in the palette.
- CREATE shows seven split buttons (Line, Rectangle, Circle, Arc, Polygon, Slot,
  Spline) plus Select, Point, Project and Sketch Dimension. Ellipse, Conic
  Curve and Text have no button: they are in CREATE (menu) and in the
  right-click "More tools". Mirror and the two patterns are three of the twelve
  MODIFY icons (`ui.rs:1419-1432`), but the CREATE menu lists them (the spec
  puts them in CREATE) and the MODIFY menu does not.
- MODIFY and CONSTRAINTS are icons without captions; the tooltips name them
  **[unverified: hover not exercised]**. The CONSTRAINTS group has no panel
  menu (`ui.rs:688` uses `group`, not `group_menu`).
- Extrude from the sketch ribbon finished the sketch, switched to the SOLID tab
  and opened the Extrude dialog with the profiles numbered "1" and "2" in the
  viewport and OK disabled until one is picked (PNG `sk-session-extrude-dialog`):
  good. Both Extrude and Finish Sketch set the camera to the iso view and fit it
  (the camera went from looking down -Z at distance 330 to the iso direction at
  261.7 on Finish Sketch); `docs/audits/audit-sketch-create.md` says "the camera
  stays" for the command, and `sketch.md` 10.2 notes that the camera change
  is not part of the spec. P3.

Suggested fixes: pin the right-hand SKETCH group outside the scroll area (S),
or let panels collapse to a drop-down at narrow widths (M); move Mirror and the
patterns to a CREATE group on the ribbon (S); let Finish Sketch leave the view
alone (S).

## 1.2 Every button and every menu row starts its tool (S3 to S14)

What I ran: clicked the 30 ribbon buttons and the 30 CREATE / MODIFY menu rows
with real pointer events (families through the hovered submenu).

What I saw: every one started the right tool with the right status hint ("Step
1/2: Click the first corner", "Click the start point", ...). Disabled rows
(Project To Surface and the three other missing ones) do nothing when clicked,
as intended. The palette's FEATURE OPTIONS list the variants of the family and
mark the current one (Line: Line, Midpoint Line; Rectangle: three; Circle: five;
Arc: three; Polygon: three plus Sides; Slot: five; Spline: two, and the control
point spline adds Spline Degree 5 and 3; Chamfer: three types; Offset: Chain
selection; Blend Curve: G1, G2; Select: the three modes and four filters).
Ellipse, Conic, Point, Text, Mirror, Fillet, Trim, Extend, Break, Move/Copy,
Scale and the patterns show only their hint (their options are in value boxes
and dialogs, as specified).

The earlier audits (`audit-sketch-create.md`, `audit-sketch-modify-constrain.md`)
exercised each tool's shape, snaps, value boxes and one-undo-step behaviour; I
did not repeat that. The status line follows the cursor, `Esc` ends a tool, and
the keys match the spec.

## 1.3 A realistic session through the UI

Keys and ribbon only: `R`, two clicks (rectangle 80 x 50); `C`, centre and edge
(circle r 5); `D`, click the circle, place, type 10, Enter (Ø10); the Fillet
ribbon button, two picks, type 8, Enter (radius 8, 5 entities and 5 constraints
added); the palette's AutoConstrain ("AutoConstrain found nothing to add");
Auto Dimension ("added 5 dimensions · fully constrained"); the Extrude button.
PNG `sk-session-before-extrude`: the dimensioned sketch (50, 70, 25, 15, 30,
Ø10, R8) with constraint glyphs, "Fully constrained" at the lower left, the
palette's Constraints (16) list. No stalls and no wrong results. Two small
things: the tool that was active (Fillet) stayed set after the sketch was left
by Extrude (the state resets on entering the next sketch), and the Dimension
tool's typed value sets a line to the typed length by moving both ends about
its midpoint (-40..40 became -25..25).

## 1.4 Pattern dialogs (S8)

The Rectangular and Circular Pattern dialogs have direction picks, Spacing or
Extent, counts and distances, and arrow manipulators. They have no
Symmetric choice and no way to suppress an instance, although
`sketch.pattern_rectangular` / `pattern_circular` take `symmetric` and
`symmetric2` and `sketch.pattern_edit` suppresses instances: the dialog always
sends `symmetric: false` (`sketch_mode/modify/pattern.rs:347,376`).
`sketch.md` 10.5 records the same gap. UI-only, M.

## 1.5 Project / Include (S9 to S11)

Project, Intersect and Include 3D Geometry run with their dialog (hover
highlight, OK, Esc) and are covered by the create audit. The same submenu shows
four more rows, Project To Surface, Intersection Curve, Spun Profile and
Isoparametric Curve, greyed with "(not available yet)" (`ui.rs:1288-1311`; PNG
`sk-project-submenu`). There are no commands behind them. The spec has all seven.
P3, L.

## 1.6 AutoConstrain, Auto Dimension, Finish with AutoConstrain (S15)

They are the palette footer (`sketch_settings.rs:537-543`), so they disappear
with the palette (View > Sketch Palette off): checked with the palette hidden,
neither button is on screen. The right-click context menu has Auto Dimension
but not AutoConstrain (`sketch_mode/menu.rs:169-260`); the spacebar search finds
both. Finish with AutoConstrain is only in the palette Finish button's dropdown,
not on the ribbon's Finish Sketch button as the spec has it. P3, S: add AutoConstrain
to the context menu and a dropdown to the ribbon button.

## 1.7 Measure, Insert SVG and DXF, Select (S2, S16, S17)

Measure from the sketch ribbon: with a line and a circle picked, the window
(docked under the view cube) shows Distance 27.456, Delta X/Y/Z, the line's
Length 121.655, the circle's Length, Radius, Diameter, Area and Center, and the
canvas draws the dashed line between the closest points (PNG `sk-measure`). OK.
Insert SVG / DXF start the file chooser: off in tests, the placement dialogs
are covered by the Insert audit (**[unverified]** here). The selection modes
(Window, Freeform, Paint) and filters are palette rows under the Select tool
(`sketch_mode/select.rs:1240`); with another tool active they are not shown, and
no ribbon button shows them. P3.

## 1.8 Palette: Slice and 3D Sketch (S19, S20)

OPTIONS lists every option of the spec; two are greyed: **Slice** and **3D Sketch**,
both "(not available yet)" (`sketch_settings.rs:955-959`, `1014-1018`). Slice
matters in daily use: with a sketch inside or behind a body it is how you see
the sketch. `sketch.md` 1.6 and 9.1 list both as GAP. Slice P2 (M), 3D Sketch
P3 (L).

## 1.9 The right-click menu (S21)

Right-click opens the marking menu ring with the sketch context menu as its
overflow (`marking_menu.rs`, `sketch_mode/menu.rs`; PNG `sk-rightclick-line`).
With a line selected the overflow lists Repeat, the create tools, Sketch
Dimension, Auto Dimension, Fillet, Trim, Extend, Offset, More tools, "1
selected", Move/Copy, the constraints that fit (Horizontal/Vertical, Fix/UnFix),
Normal/Construction, Normal/Centerline, Cut, Copy, Paste, Delete, Look At,
Finish Sketch. Findings:

- The **Hole** wedge of the ring is always disabled: `enabled()` returns `false`
  for it (`marking_menu.rs:195`) and `run()` does nothing (`:257`). The module
  comment (`:18`) says "with no Hole feature yet"; `model.hole` exists and `H`
  runs it. UI-only, S.
- The overflow menu opened near the right edge is partly covered by the view
  cube: the shortcut letters of Line, Rectangle and Circle are hidden behind it.
  P3.
- No AutoConstrain entry (see 1.6).

## 1.10 What is still open from the earlier audits

Not re-audited, still true in the code: the face outline is not projected when a
sketch is created on a face (ENV-03), Auto look at sketch preferences (ENV-05),
Export DXF of a sketch and Show Dimensions of a finished sketch, tangent
distance and linear diameter dimensions, no ellipse tangency, no two-sided
offset (`sketch.md` 10.2 to 10.7).

---

# 2. UTILITIES

PNG `util-ribbon`: MAKE (3D Print, Render), ADD-INS (Agent, and a `</>` icon for
Scripts and Add-Ins), UTILITY (Parameters, and two icons: Compute All and
Preferences). Compare and Validate are in the UTILITY panel menu only
(`ui_design.rs:2253-2268`).

## 2.1 3D Print and Render (U1, U2)

Other agents. Not audited here.

## 2.2 Scripts and Add-Ins (U3)

Clicked the `</>` icon: `script_ui::open` shows a window with a code editor
containing a two-line example (a box and a cylinder), Run and Open Script...
Run: "✓ model.box → Box1", "✓ model.cylinder → Cylinder1", "Ran 2 commands";
the whole script is one undo step (undo depth 1). A script with a bad step
stopped at it and said why ("✗ step 2 model.cylinder: invalid parameter:
missing 'base'"): good, but step 1 stays applied.

Findings:

- **Window placement.** `egui::Window::new("Scripts and Add-Ins")` has no pivot
  or default position (`script_ui.rs:77`), so the window opens at the screen's
  top-left over the ribbon and the browser (PNG `util-scripts-error`), unlike
  every tool dialog, Measure and the sketch dialogs, which dock under the view
  cube. **[unverified in a real window]**.
- **Esc does not close it** (checked: still open after Esc). The Parameters window
  does close on Esc; Preferences does not.
- **Glyphs.** ✓, ✗ and → are drawn as empty boxes: "□ model.box □ Box1" (zoomed
  crop `zoom-scripts`; `script_ui.rs:54,58`). The app uses egui's default fonts
  (no font set-up in `cad-app`), and the GPU build uses the same font data, so
  expect the same **[unverified on GPU]**.
- No Save Script, no script list or folder, no Stop, no highlighting; missing:
  a dialog that lists scripts and add-ins with Run / Edit / Debug. The checklist already
  says a Python API and an add-in manager are `[ ]`.
- No mention of the window in `docs/user-guide.md` (the guide has no Scripts or
  SIMULATION section).

P2 for the placement and the glyphs, P3 for the rest. S for the placement and
glyphs.

## 2.3 Agent (U4)

`AppAction::Agent` sets one status-bar line ("Agents drive DeuteriumCAD through
deuteriumcad-mcp: it attaches to this app on 127.0.0.1:7391 ...",
`ui_design.rs:213-217`); no window, no state (listening or not, the port, a
connected client), nothing to copy. The status bar also shows "MCP
127.0.0.1:7391" when the bridge is on. P3, UI-only, S: a small window with the
address, the command to run and the connection state.

## 2.4 Change Parameters (U5)

Opened from the UTILITY panel: the Parameters window (user parameters with
Name, Expression, Value, Comment; Add row; Model Parameters; a units and
functions help line). `W = 40 mm`, `T = W / 8 = 5 mm` showed correctly; removing
`W` was refused with the reason ("parameter 'W' is used by parameter T; change
those expressions first").

Findings:

- Same top-left placement as the Scripts window (`dialogs.rs:2908`), covering the
  ribbon.
- The **delete (✕) and rename (✎) buttons are empty boxes** (zoomed crop
  `zoom-params`: `dialogs.rs:2870,2955`); only the tooltip says what they do.
  The same ✕ is used in the Study window's load rows (`sim_ui.rs:192`), the
  pattern dialog (`pattern.rs:828`) and `ui.rs:2581`.
- A bad expression says "syntax error at 7: unexpected token None" (`10 mm +`).
- Missing: a Unit column, Favourites and a delete per row in the table; here the
  unit comes from the expression and there are no favourites (`sketch.md` 6.4).
- The Comment column is cut to about nine characters at the default width.

P2 (placement, boxes), P3 (rest). S.

## 2.5 Compute All (U6)

Icon only (`Ctrl+B`). Clicked: "Compute All: 30 features recomputed in 20.06 ms"
in the status bar. OK.

## 2.6 Preferences (U7)

Centred window (PNG `util-prefs-general`) with three pages. General: Auto hide
sketch on feature creation, Local recovery (automatic copies, interval, Manage
recovery documents), Marking menu (gestures switch and the eight wedges with
Reset). Appearance: eight themes and the dock layout. Library: hubs and Drive.
Missing from Preferences (also `[ ]` in the checklist 0.3): default
modelling orientation, units (they are in Document Settings), orbit, zoom and
pan scheme, graphics quality, auto look at sketch, default sketch plane,
capture design history. Esc does not close the window. P2, M.

## 2.7 Compare and Validate (U8, U9)

Compare opens the tool dialog (Body1, Body2 prefilled from the selection,
Clear All, OK, Cancel; PNG `util-compare-two-selected`; docked under the view
cube); OK writes one status line ("the second body adds 9600 mm³ and lacks 8000
mm³"). Validate runs at once and writes "Validate: N bodies, no problems" or the
first problem of each bad body; the Messages panel is not opened, and "1 bodies"
is not pluralised (`dialogs.rs:4838-4842`). Missing: Compare showing the
difference; here there is nothing to look at. P3.

---

# 3. SIMULATION

PNG `sim-ribbon`: STUDY (Static Stress, Modal, Thermal, Shape, Generative), the
three-dot menu, RESULTS (Clear). The panel menus add Physical Material to
RESULTS. There is no SELECT panel on this tab: faces are picked with plain
clicks.

## 3.1 The study windows (M1)

Each study button opens `sim_ui::show`: a plain `egui::Window`
(`sim_ui.rs:212`) with no position. In the headless render it opens at the
screen's top-left, **over the STUDY buttons themselves and the browser** (PNGs
`sim-results-menu`, `sim-ui-static-result`): the first thing the user does after
opening Static Stress is lose the button for Thermal. A scripted click on the
next study button hit the window instead; the studies could only be switched by
closing the window first. Esc does not close it. The window is not tied to the
tab: it can be open over any tab (PNG `simdlg-thermal` has it over the SOLID
ribbon). **[unverified in a real window]** for the exact position; the code
path is the same.

Suggested: give it the right-docked position of the tool dialogs (S), close on
Esc (S).

## 3.2 Static Stress (M2)

What I ran (a 100 x 10 x 10 bar): opened Static Stress; rotated to the Left view;
clicked the end face (status bar: "1 face"); pressed "+ 1 selected" (Fixed: 1
face); Right view; clicked the other end; "+ force on 1" (force 0, 0, -100 N);
Solve. Result: "max stress 36.6319 MPa · max displacement 0.1805 mm · safety
factor 6.8246" in the window and the status bar; the colour map is applied to
the body (`decorate`, a draw with the result mesh) with a legend at the lower
left: "Von Mises stress, 36.6319 MPa at the top, 1.3193 MPa at the bottom, Clear
result" (PNG `sim-ui-static-result`).

So **picking faces in the viewport works**; what is missing:

- **The setup is blind.** After adding, the window says "Fixed 1 face(s)" and a
  load row "1 face(s) X 0 Y 0 Z -100". Nothing in the viewport marks the fixed
  or the loaded faces (the frame had one draw and no markers; the faces only
  show as selected while they stay selected), the faces are not named, a Fixed
  face cannot be removed on its own (only Clear), and there are no arrows.
- **Loads are three numbers in global axes** per face set. No direction from a
  face, no pressure (`simulate.static` takes `loads[].pressure` MPa), no moment
  or remote force, gravity is a checkbox for -Z only (`sim_ui.rs:148`).
- **The result is always von Mises stress.** `simulate.static` takes `show:
  "displacement"`; the window has no way to set it. No safety factor map, no
  deformed shape or deformation scale, no min / max markers, no probe, no
  section. The numbers are one line of small text.
- **The material is never named.** A body without a physical material is
  simulated as steel (`material::DEFAULT_MATERIAL`) and the summary leaves the
  material out (`sim_ui.rs:360-391`, though the command returns it).
- **The study is a dialog**, not an object (see 3.8).
- **Solve freezes the application** (`sim_ui.rs:344-352`, synchronous on the UI
  thread; there is no progress bar and no Cancel). Times on the test profile:

  | model | resolution | static | thermal | modal |
  |---|---|---|---|---|
  | bar 100 x 10 x 10 | 32 (default) | 0.08 s | 0.01 s | 10.3 s |
  | bar | 64 | 0.77 s | 0.20 s | 29.9 s |
  | bar | 96 (slider maximum) | 1.84 s | 0.37 s | not finished in 2 min |
  | plate 80 x 60 x 6, hole Ø16 | 16 | 1.65 s | 0.42 s | 82.8 s |
  | plate | 32 (default) | 5.6 s | 1.24 s | 517.8 s |
  | plate | 64 | 14.8 s | | |

  Shape Optimization (30 iterations) took 7.9 s on the bar at 16 elements.
- **The stress depends on the mesh.** The plate (500 N down on one end, the
  other fixed) gives a maximum von Mises stress of 13.7, 50.2 and 89.3 MPa and a
  safety factor of 18.2, 5.0 and 2.8 at 16, 32 and 64 elements (displacement
  0.284, 0.349, 0.378 mm converges; the stress does not: the load and the
  support are singular edges). The bar: 36.6, 47.0, 51.7 MPa at 32, 64, 96. The
  window shows one safety factor with no warning and no convergence hint; the
  slider is labelled "Elements (longest side)", not a size in mm.
- **Errors.** Solve with no Fixed face: "invalid parameter: the faces in 'fixed'
  touch no element; raise the resolution" (the real cause is an empty list).
  Loading a face of another body: "face 1:5 is not on the study's body" (an
  internal id). No load and no gravity: "add 'loads' or 'gravity': nothing loads
  the body" (a JSON key). Solve is enabled with nothing set up.
- **Stale results.** See 3.7.

Rating: Major gaps, P1. UI-only items: result choice, pressure, material name,
markers, the error text.

## 3.3 Modal Frequencies (M3)

The window has Fixed and Elements only; `modes` (default 6) cannot be set; only
mode 1 is drawn ("Mode 1 (relative displacement)"), the frequencies are one
line of text ("frequencies 857.1, 857.1, 5132.0, ... Hz"). No animation, no
other modes. The serious problem is the run time. `solve_modal` does subspace
iteration (up to 40 iterations, 12 vectors, a conjugate-gradient solve to 1e-9
each, `cad-sim/src/studies.rs:219-290`):

- the 100 x 10 x 10 bar: 10 s at the default resolution, 30 s at 64;
- the 80 x 60 x 6 plate with a hole: 83 s at 16, **518 s (8.6 minutes) at the
  default 32**;
- a standalone release-profile build of `cad-sim` on a plain 80 x 60 x 6 plate:
  73 s at 16 elements (192 elements in the grid) and 291 s at 24.

`docs/simulation.md` says "raise `resolution` for thin parts": for Modal that
makes it slower, not better. The UI is frozen the whole time (3.2). Broken or
unusable for plates and brackets, P0.

## 3.4 Thermal (M4)

Window rows: Temperature, Heat (W), Convection, each with "+ N selected"
(PNG `simdlg-thermal`; the three buttons look the same and are not labelled
with what they do beyond the row title; units appear only after adding a set).
Run times are fine (0.4 s at 16, 1.2 s at 32 on the plate; 13 ms on the bar).

**Bug.** With only a Heat set and a Convection set (a heat source cooled by
convection, the usual thermal setup), Solve answers "select a body first (or
pass 'body')". `sim_ui::args` takes the study body from the first face of
`fixed` or `loads` (`sim_ui.rs:127-138`); for Thermal `fixed` is empty and
`loads` holds the temperature sets, so Heat and Convection are never consulted
(reproduced: `args` = `{convection:[...], heat:[...], temperatures:[],
resolution:32}` with no `body`). It only works when a Temperature set exists, or
a body happens to be selected. UI-only, S.

## 3.5 Shape Optimization (M5)

Window: Fixed, Loads, "Volume to keep" slider, Elements. Result: a mesh body
"Topology Optimization" in the timeline, "volume kept 0.4000" as the only
answer (no compliance history, no mass), `iterations` and `volume_fraction`
limits not settable except the slider. **The source body stays visible and
opaque, coloured with the density map, and the optimised mesh lies inside it**
(bodies: Body1 visible, Body2 mesh visible, no hiding), so the result cannot be
seen until the user hides Body1. The optimised shape should show. UI-only, S.

## 3.6 Generative Design (M6)

Another agent is fixing it. What this audit saw: the window opens in the same
top-left place (PNG `simdlg-generative`), has Preserve and Obstacle rows ("+ N
selected" over the selected bodies, with the Fixed and Loads rows below), the
same blind setup, and `margin`, `space`, `material` and `iterations` cannot be
set.

## 3.7 Results, Clear, Physical Material (M7)

The legend is bottom-left with the title, the maximum, the minimum and Clear
result. `simulate.clear` (RESULTS > Clear, or the legend button) removes it.
**Nothing else removes a result**: `session.simulation` is only cleared at
`cad-api/src/commands/simulate.rs:17`. After a static solve I stretched the box
to twice its length (the result stayed), undid (stayed), removed the body (the
legend stayed) and made a new document (the legend "Von Mises stress" was still
on the empty document). A stale colour map on edited geometry is wrong, and the
user has no cue. P2, S to clear it on any document change.

RESULTS > Physical Material opens the material window; the study neither shows
the material nor offers it.

## 3.8 Studies as documents (M8)

A static, modal or thermal study exists only as the open window plus the last
result in the session: it is not in the browser or the timeline, not saved with
the design (`docs/simulation.md`: "it is not saved with the design"), and
closing and reopening the window starts empty (checked: reopened with 0 Fixed
faces). Missing: keeping studies (setup, materials, results) in the file. Shape
Optimization and Generative Design make timeline features, so those results at
least persist. L.

## 3.9 Studies from the spacebar search (M9)

Because `dialogs::run_named` knows nothing of `simulate.*` (the fall-through at
`dialogs.rs:5023-5041` opens the generic form for commands with required
parameters), searching "Static Stress" in the command palette opens a raw
Command Form with `fixed*` (a text box for "body/name" strings), `loads`
("[{faces, force} | {faces, pressure}]"), `body`, `gravity`, `resolution`;
Modal, Shape Optimization and Generative Design the same; **Thermal opens
nothing** (it has no required parameter, so the generic path runs it with no
arguments and the outcome is a status-bar message). The ribbon route is the only
one that opens the study windows. UI-only, S.

## 3.10 Optimize Parameters (M10)

`optimize.parameters` (Nelder-Mead over user parameters against mass, volume,
stress or displacement) has no button and no window; the only way in from the UI
is the spacebar search, which opens a form with JSON text boxes
(`parameters*: [{name, min, max, unit}]`, `objective*: {metric, body, goal}`).
Not wired, P2. M for a window.

---

# Evidence index

PNGs written during the audit (not committed; I looked at each):

| File | What it shows |
|---|---|
| `sk-ribbon` | The sketch ribbon at 1480 px |
| `sk-create-menu`, `sk-modify-menu`, `sk-project-submenu` | The panel menus; the four greyed Project / Include rows |
| `sk-session-before-extrude`, `sk-session-extrude-dialog` | The finished session sketch; the Extrude dialog with OK disabled |
| `sk-measure` | Measure in a sketch, docked under the view cube |
| `sk-rightclick-line` | The marking ring and the overflow menu partly under the view cube |
| `util-ribbon`, `util-menu-UTILITY`, `util-menu-ADD-INS` | The UTILITIES tab and its panel menus |
| `util-compare-two-selected` | The Compare tool dialog |
| `util-prefs-general`, `util-params`, `util-scripts-error` | The windows; Parameters and Scripts at the top-left |
| `zoom-params`, `zoom-scripts`, `zoom-sim` | Zoomed crops: the box glyphs |
| `sim-ribbon`, `sim-results-menu`, `sim-ui-static-setup`, `sim-ui-static-result` | The SIMULATION tab, the study window over it, the legend |
| `simdlg-thermal`, `simdlg-generative` | Two study windows |

Translucent windows in some of my first PNGs were the headless clock: egui's
window fade-in had not finished; they are not a finding.

Commands behind the numbers (all through `app.run`): `simulate.static`,
`simulate.modal`, `simulate.thermal`, `simulate.topology` on the bar
(`model.box` 100 x 10 x 10) and on the plate (`model.box` 80 x 60 x 6 combined
with a Ø16 cylinder); `feature.edit`, `body.delete`, `document.new` for the
stale-result check; `parameter.set`, `parameter.remove`, `script.run`.
