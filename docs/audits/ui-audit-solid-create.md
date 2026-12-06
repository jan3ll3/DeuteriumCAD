# UI audit: SOLID tab, CREATE / ASSEMBLE / CONSTRUCT / INSERT

Date: 2026-10-13. Branch `audit/ui-solid-create` (from `origin/main` at `9d012b3`).
Scope: every pinned button and every menu item of the SOLID tab's CREATE
panel (its ▾ menu, the Pattern group and the Mechanical group), ASSEMBLE,
CONSTRUCT and INSERT, judged from the user's seat: what happens when she
clicks the button. Specs: `docs/behaviour/solid-create.md`,
`solid-modify-construct.md` (construct), `assemble.md`, `insert-svg-dxf.md`,
`design-workspace.md` (tool-dialog contract DLG-xx). The command-level audits
of these areas (`audit-construct-inspect-insert-select.md`,
`audit-assemble.md`) are not repeated: the kernel and the commands are not
under test here, the dialogs and ribbon are.

Left out on purpose, noted in a line each:

- Split Body / Split Face offset and handles, Surface Texture and Lattice
  Infill (moving to MESH), 3D Print (becoming Export Mesh), Render preview,
  Generative: other agents are fixing them. Lattice Infill and Surface Texture
  are still in CREATE today (`ui_design.rs:1325-1326`); their dialogs were not
  looked at.
- Fillet kernel work (MODIFY); Create Form (FORM audit): Create Form is only
  checked for reachability.

## How it was checked

No window was opened, no input was injected on the desktop. Everything ran in
the CPU-rasterised headless harness (`CadApp::headless` through
`headless::new_app`, 1480 x 920 at 1 pt per pixel, the real `CadApp` and the
real egui code):

- **Reachability**: each entry of the four panels was found in the tables,
  its tooltip and key read (`entry_key`), the spacebar search driven
  (`palette_titles` with a body in the design and nothing / a body / a face / an
  edge selected), the ribbon laid out at 1920, 1480, 1280, 1024 and 800 points
  wide, the CREATE, ASSEMBLE, CONSTRUCT and INSERT menus opened by clicking the
  panel title, the Mechanical and Pattern groups opened by hovering their rows
  and an item clicked.
- **Dialogs**: for each tool a realistic scene (a 40 x 30 x 10 box, a tray with a
  pocket, sketches on XY / YZ / offset planes, a shaft, a plate and a block as
  two components, a half-cylinder sheet, two overlapping boxes) and the
  selection a user would have; the ribbon action run; what the dialog says
  read from the painted texts, the dialog state (`Dialog::FeatureEdit`
  fields, selection rows, `Pending` fields) and `cad_api::feature_handles`;
  OK and Cancel pressed by clicking the painted buttons; the result's volume
  and `validate`; the dialog opened again the way a double click on the
  timeline does it (`form::edit_or_dialog`) and compared with the create
  dialog; the command's parameter list (`CommandSpec::params`) compared with the
  dialog's fields.
- **Pictures**: PNGs of the dialogs and menus were looked at (not committed).
  The CPU rasteriser leaves the 3D viewport out (it is drawn on the GPU), so
  what is seen is the ribbon, browser, timeline, status bar, dialogs and the
  egui overlays (sketch outline, handle arrows).
- Timings are the headless run at the test profile (optimised, 16 shared
  cores): the time of the command plus a couple of UI frames. They say "fast"
  or "slow", not more.

Probe tests were throwaway (`#[ignore]` modules, deleted before the commit).
To reproduce a finding, the scene and the calls are given in the section.
**[unverified]** marks what the headless harness cannot show: native file
dialogs (Derive, Insert Mesh, Import, the Decal/Canvas image chooser, Insert
SVG/DXF file choosers), drags with a real mouse, the GPU viewport, and
anything depending on a document in inches.

## Summary

Rating: OK / Minor gaps / Major gaps / Broken (unusable) / Not wired.
Severity: P0 blocks basic use, P1 hurts everyday use, P2 real gap, P3 polish.

| Tool | Location | Rating | Sev | One-line issue |
|------|----------|--------|-----|----------------|
| Create Sketch | CREATE pinned, menu | OK | P3 | face preselected makes the sketch at once; plane pick says what to click |
| New Component | CREATE menu, ASSEMBLE pinned (small) | Minor gaps | P3 | no Ground / Parent; runs on OK with no preview |
| Create Form | CREATE menu | not audited | - | opens the FORM tab; not found by the spacebar search for "Create Form" |
| Create Base Feature | CREATE menu | Minor gaps | P3 | runs on OK, no start/finish block, field says "Objects" |
| Derive | CREATE menu, INSERT menu | Minor gaps | P3 | file chooser only [unverified]; no result report |
| Extrude (E) | CREATE pinned, menu | Major gaps | P1 | dialog has 3 fields; no Objects To Cut (UI-only); raw "normal/new" choices; never auto-Join/Cut; OK on a failing value commits a failed feature; with nothing selected it re-extrudes the last, already consumed, sketch |
| Revolve | CREATE pinned, menu | Major gaps | P2 | axis typed in sketch coordinates; sign of the angle ignored; no Objects To Cut (UI-only) |
| Sweep | CREATE menu | Major gaps | P2 | Orientation / Twist / End scale only; edit-later loses Profile and Path; no handles; sharp-cornered path refused |
| Loft | CREATE menu | Major gaps | P2 | only a section list; no rails, closed, end conditions, operation; edit-later loses the sections |
| Rib | CREATE menu | Broken | P1 | a rib across an open pocket fails its first run (the wall grows the wrong way) and the dialog has no Flip / Depth / Thickness; it says "edit or delete it" of a feature that is not there |
| Web | CREATE menu | Broken | P1 | the same dead end when its default direction misses (a line on the top plane); works for a line in a perpendicular plane |
| Emboss | CREATE menu | Broken (text) | P1 | text takes 31 s for one letter per evaluation (minutes for a word), again on every regenerate; plain profiles are fast; no handles; edit-later loses the sketch |
| Hole (H) | CREATE menu | Major gaps | P2 | position cannot be edited or referenced to edges (UI-only for the numbers); handles OK; no Hole pinned |
| Thread | CREATE menu | Major gaps | P2 | cosmetic only; Size / Full Length / Offset; no modelled, class, hand; no handle |
| Box | CREATE pinned, menu | Major gaps | P1 | a 20 mm cube at the world origin, overlapping what is there; no plane, no click, no Length/Width/Height, no Operation |
| Cylinder | CREATE pinned, menu | Major gaps | P1 | same; Radius not Diameter; base and axis cannot be set (and `base` cannot be edited even by `feature.edit`) |
| Sphere | CREATE menu | Major gaps | P2 | centre cannot be set in the dialog (UI-only: `center` works); Radius not Diameter |
| Torus | CREATE menu | Major gaps | P2 | centre / axis not in dialog (UI-only); Major / Minor radius, no position choice |
| Coil | CREATE menu | Major gaps | P2 | one coil type, round wire; base / axis not in dialog (UI-only) |
| Pipe | CREATE menu | Minor gaps | P3 | works; edit-later loses the path; no Operation, no Distance |
| Spur Gear, Hex Bolt, Hex Nut, Washer | CREATE > Mechanical | Minor gaps | P3 | parametric and valid; always at the origin, base / axis not in dialog (UI-only) |
| Lattice Infill, Surface Texture | CREATE menu | not audited | - | moving to MESH (other agent) |
| Rectangular Pattern | CREATE pinned, Pattern | Major gaps | P2 | direction is typed text (always +X at first); no axis pick, no second direction, no Extent distribution; edit-later loses Objects |
| Circular Pattern | Pattern | Major gaps | P2 | axis typed as numbers; no axis pick, no Symmetric |
| Pattern on Path | Pattern | Minor gaps | P3 | works; no handles; edit-later loses Objects and Path |
| Variable Pattern | Pattern | Minor gaps | P3 | DeuteriumCAD's own; rotation axis not in dialog (UI-only) |
| Mirror | CREATE pinned, menu | Minor gaps | P3 | bodies only; edit-later loses Objects and Plane |
| Thicken | CREATE menu | Minor gaps | P3 | field labelled "Faces" takes bodies; no Operation |
| Boundary Fill | CREATE menu | Major gaps | P2 | cells are typed numbers (no click in the viewport); Remove Tools off |
| Joint (J) | ASSEMBLE pinned (small), menu | Minor gaps | P2 | motion type is a second step; edit-later cannot change the two origins; no handles; "Left out:" prefix on its no-components note |
| As-built Joint | ASSEMBLE menu | Minor gaps | P3 | works; same edit-later loss |
| Joint Origin | ASSEMBLE menu | Minor gaps | P3 | works; no handle |
| Rigid Group | ASSEMBLE menu | OK | P3 | needs two or more components; says so |
| Drive Joints | ASSEMBLE menu | Major gaps | P2 | opens a raw API form (parameter names, the command's description, joint as a feature id) |
| Motion Link | ASSEMBLE menu | Major gaps | P2 | the same raw form with three feature ids |
| Enable Contact Sets | ASSEMBLE menu | Minor gaps | P2 | a toggle with no dialog; palette entry gives an API-worded error |
| Enable All Contact | ASSEMBLE menu | OK | P3 | toggle with a status line |
| Motion Study | ASSEMBLE menu | Minor gaps | P3 | window (joint, from, to, steps, Compute); one joint at a time |
| Offset Plane | CONSTRUCT pinned, menu | Minor gaps | P3 | Extent To Object not in the dialog (UI-only); arrow handle OK |
| Plane at Angle | CONSTRUCT pinned, menu | Minor gaps | P3 | no angle handle |
| Midplane | CONSTRUCT pinned, menu | OK | P3 | |
| Tangent / Perpendicular / Two Edges / Three Points / Along Path planes | CONSTRUCT menu | Minor gaps | P3 | no handles; no Offset / Resize; Reference Object not in dialog (Tangent) |
| 5 axes, 6 points | CONSTRUCT menu | OK | P3 | |
| UCS | CONSTRUCT menu | Minor gaps | P3 | Z / X axis alignment not in dialog (UI-only) |
| Insert Derive | INSERT menu | Minor gaps | P3 | as Derive |
| Decal | INSERT menu | Minor gaps | P3 | works once an image is chosen; chooser [unverified]; edit-later loses the face |
| Canvas | INSERT menu | Minor gaps | P3 | as Decal |
| Insert Mesh | INSERT pinned (small), menu | OK [unverified] | P3 | native chooser; not found by "Insert Mesh" in the spacebar search |
| Insert SVG / Insert DXF | INSERT pinned (small), menu | OK | P3 | rich dialog with live preview |
| Import | INSERT pinned (big), menu | OK [unverified] | P3 | native chooser |

## What works (so the gaps below are read in proportion)

- Every one of the 69 entries (33 in CREATE, 9 more in ASSEMBLE, 20 in CONSTRUCT,
  7 in INSERT; New Component and Derive appear in two panels) is reachable: pinned button or ▾ menu (the
  Mechanical and Pattern groups open on hover and their rows can be clicked),
  each has a tooltip "name - what to click (key)", an icon, and a right-click
  "Change Shortcut…" menu (`ui.rs:862`, `1677`). Keys: `E` Extrude, `H` Hole, `J`
  Joint, `Shift+J` As-built Joint (`keymap.rs:130-137`); no other tool of these
  panels has a default key, which agrees with `solid-create.md` 0.1.
- Every entry is enabled all the time (`availability`, `ui.rs:777`): a tool with
  nothing to act on opens a waiting dialog or says what to select instead of
  greying out.
- The spacebar search finds every tool by the first word of its name once the
  design has a body, whether nothing, a body, a face or an edge is selected
  (so contexts never hide a tool that applies). Exceptions: see X9.
- The tool-dialog contract (`design-workspace.md` 10) holds on what was run:
  the dialog opens at once; the selection goes into the first field that
  takes it; filled, the feature previews; `Enter` commits (Box dialog),
  `Esc` cancels with status "Cancelled" and no feature left (Cylinder dialog);
  Cancel of a failed Sweep restores the timeline; Box and Cylinder dialogs with
  two edits then OK are **one** undo step (one `document.undo` leaves the
  features as they were before the tool);
  starting `H` with a face selected makes a hole at the face at once; `E` in an
  active sketch finishes it and opens Extrude.
- Numbers came out right: Extrude of a 20 x 15 rectangle by 10 gives 3000.00;
  Extrude of the top face joins to 24000.00 (40 x 30 x 20); Extrude `cut` -4 from
  a sketch on the top face removes 400.00; a 100 mm^2 Emboss adds 100.00 mm^3;
  Revolve of 10..20 x 0..10 gives 9420.61 (analytic 9424.78, -0.04 % from the
  tessellation `body.info` uses); Sweep 1290.37 (analytic 1292.4); Thicken of
  a half cylinder 263.66 (analytic 263.9); Boundary Fill of two overlapping 20 mm
  cubes gives cells of 6000, 2000 and 6000; patterns give count bodies of equal
  volume. Every result body validated clean (`cad_brep::validate`).
- The big dialogs that were built as dialogs are good: Insert SVG (units,
  size, anchor, rotate, mirror, skew, layers, healing, counts, As
  construction, OK/Cancel, live preview), Hole (extents, type, tap, drill point,
  diameter, depth, tip angle, with a depth arrow and a diameter knob in the
  viewport), Joint (type, angle, offset, flip, limits).

## Findings that cut across tools (X1 to X10)

**X1. Edit Feature loses the selection fields the create dialog had.**
Creating through the tool dialog shows the inputs (Profile, Path, Objects,
Plane...). Reopening the same feature from the timeline (`form::edit_or_dialog`)
shows only the value fields, because `selector::selectors_for`
(`selector.rs:169-194`) lists native selection rows for fillet/chamfer, face edits,
two surface edits and Offset Plane only. Measured with the dialog opened both
ways (`labels()` of the dialog):

| Tool | create dialog rows | edit-later rows |
|------|--------------------|-----------------|
| Extrude, Revolve | Profiles | Profiles (kept) |
| Emboss, Offset Plane | Sketch Profiles + Faces / Plane | Faces / Reference (kept; Sketch lost) |
| Sweep | Profile, Path | none |
| Loft | Profiles | none |
| Pipe | Path | none |
| Hole | Position, Sketch Points | none |
| Thread | Faces | none |
| Rectangular / Circular / Variable Pattern | Objects | none |
| Pattern on Path | Objects, Path | none |
| Mirror | Objects, Mirror Plane | none |
| Thicken | Faces | none |
| Boundary Fill | Tools, Planes | none |
| Canvas / Decal | Plane / Face | none |
| Joint, As-built, every CONSTRUCT entry but Offset Plane | the inputs | none |

So a sweep's path, a pattern's bodies or a mirror's plane cannot be changed
after OK short of deleting and redoing the feature. Fix: give those kinds
`selectors_for` rows (or keep the `ToolRun` for edits); every kind then needs
`feature.edit` to accept its reference keys (not checked here). Size M.

**X2. The commands take parameters the dialogs cannot set ("UI-only gaps").**
Read from `CommandSpec::params` against the dialog fields. These are the cheap
wins, because the command already works (checked with `feature.edit` where
marked):

| Tool | Command parameter with no dialog field |
|------|----------------------------------------|
| Extrude, Revolve | `targets` (Objects To Cut) |
| Sweep | `profiles` (the whole sketch is swept) |
| Rib, Web | `curves`, `body` |
| Emboss | `profiles` (cannot pick letters / regions) |
| Hole | `points` (position; `feature.edit points` was accepted and re-ran the hole), `body` |
| Sphere | `center` (`feature.edit center` moved a sphere to x 30..35: verified) |
| Torus, Coil, Spur Gear | `center` / `base`, `axis` |
| Cylinder | `base`, `axis` (`base` cannot be edited at all: X7) |
| Hex Bolt, Hex Nut, Washer | `base`, `axis` |
| Variable Pattern | `axis`, `axis_origin` |
| Offset Plane | `to` (Extent To Object) |
| Tangent Plane | `reference` |
| UCS | `z_axis`, `x_axis` |
| Joint | `component` |

**X3. A tool whose first run fails is a dead end (Rib, Web, Emboss, Sweep...).**
`tool_dialog::run` rolls a failed run back and keeps the waiting dialog
(`tool_dialog.rs:2081-2094`), so no feature exists to edit, and the waiting dialog
has only the selection rows (Rib/Web: no value fields at all, `table.rs:278`).
Yet the message it shows is the API's: "Rib1 failed: invalid profile: the wall
meets no face in its direction; flip it or give a depth (feature 6 kept in the
timeline; edit or delete it)". Flip and Depth exist in the feature's dialog
(`dialogs.rs:1680-1715`) but the user never gets that dialog; and "feature 6 kept
in the timeline" is untrue (the timeline had the same features before and
after: checked). Extrude and Revolve of an active sketch do not go through this
path: a failing run there leaves the feature in Error with its dialog open
(R3: "profile crosses the revolve axis"). Fix: when a run
fails, keep the feature in Error and open its dialog (as Extrude does), or add
the options to the waiting dialog; and strip "(feature N kept ...)" from what
`error_text` shows. Size S.

**X4. OK commits an invalid value.** `Extrude` with Distance `abc`: the field
turns the feature to Error ("'abc': unknown parameter `abc`") and the dialog
shows it in red, but OK stays on and pressing it closes the dialog with a failed
`Extrude1` left in the timeline (checked: status Error after OK). `5 foo`
answers "invalid parameter: syntax error at 2: unexpected trailing input".
Spec 28.1 statements 1 and 2 want OK off and the box red. `footer()` is given
`ready = !awaiting_profiles` only (`dialogs.rs:3754-3760`). Inline `Name=value`
parameters (spec 0.3, statement 8) are refused: "unexpected character `=`".
Size S for OK off when `status == Error`.

**X5. The words are the API's in too many places.**
Choice boxes show the raw enum (`normal`, `reverse`, `symmetric`, `new`, `join`,
`pin_slot`, `to_next`): `dialogs.rs:3495`, `3508`, joint types at `601`, Rib
extent at `1701`. Dialog errors keep the command's prefix ("invalid parameter:
", "invalid profile:"). Drive Joints and Motion Link print the command's
description paragraph and parameter names (X8). The palette's Contact Sets
error says "(select their bodies or pass 'sets')". After most CREATE tools start the
status bar only repeats the tool's name ("Box", "Extrude", "Cylinder") instead of
what to do next; after Extrude of a sketch with several profiles it says
"Suppress Feature" (the last command run: `app.rs:1598-1607`). Size S each.

**X6. Canvas handles exist for seven of the 69 entries.** `feature.handles`
(`handles.rs:224-283`) returns anchors for Extrude (distance), Revolve (angle),
Hole (diameter, depth), Rectangular Pattern (spacing), Circular Pattern (total
angle), Thicken (thickness) and Offset Plane (distance), plus the MODIFY tools.
None for: Sweep, Loft, Rib, Web, Emboss, Thread, Box, Cylinder, Sphere, Torus,
Coil, Pipe, the gear and fasteners, Pattern on Path, Variable Pattern, Boundary
Fill, Plane at Angle and every other plane, Joint, Joint Origin, Canvas, Decal.
Missing: manipulators for Box (three), Cylinder, Sphere, Torus, Coil, Sweep
(distance, taper), Rib thickness, Emboss depth, Plane at Angle, Plane Along Path
and the joint offset / angle. Size M each (the anchors are small functions).

**X7. Primitives are born at the world origin, with no way to place them.**
Box, Cylinder, Sphere, Torus, Coil, Spur Gear, Hex Bolt, Hex Nut and Washer run
`created_dialog` with fixed defaults (`dialogs.rs:4846-4857`, `5173`): a 20 mm
cube / r 10 cylinder / r 10 sphere... at (0, 0, 0), a separate body that overlaps
whatever is there (Box on the 40 x 30 x 10 plate: two bodies, volumes 12000 and
8000, no join). A selected face or plane is ignored (checked with the top
face selected). There is no plane to pick, no click-and-drag, no Operation. The
command layer has no `operation` for them either (only Extrude and Revolve have
one, `commands.rs:1250`, `1272`). And `feature.edit` of a Cylinder's `base` fails
with "invalid parameter: 'plane' must be a string, feature id or object"
because `commands.rs:9208-9210` reads `base` as a plane for every feature kind
(the same collision earlier audits fixed for `point`); other features with a
`base` (Coil, Hex Bolt, Hex Nut, Washer) probably do the same [unverified].

**X8. Drive Joints and Motion Link are the generic parameter form.**
`assemble_ui.rs:119-169` fills a `Dialog::CommandForm` (`dialogs.rs:2273`): a
window titled "Drive Joints" at the top-left, over the ribbon and browser, whose
first thing is the command's description ("Sets a joint's main value ('value':
degrees or mm, or an expression); a limit holds it ('held_at_limit'); ...
Returns the value reached ('value', radians or mm)..."), then rows named
`joint` (a feature id, "3") and `value*`. It works (typing 90 gives "Joint1:
driven to 90 deg"; a bad value says "invalid parameter: Joint1: 'abc':
unknown parameter `abc`") but is nothing like the specified dialog. Motion Link is
the same with `joint`, `lead*`, `from`, `to*`.

**X9. Search and ribbon details.** The spacebar search does not find "Create Form"
(top rows: Create Milestone, Form Info, Sphere (Form), Cylinder (Form)...) or
"Insert Mesh" (no palette entry has that name; "Import" finds it). Two menu items
have other palette titles (Hex Bolt (ISO 4017) is "Hex Bolt", Enable Contact
Sets is "Contact Sets"). The ribbon never collapses: at 1024 points wide
everything fits (SELECT ends at 1022), at 800 the INSERT buttons run off the
right edge (Import x 839-883 ... Insert SVG 915-943 of 800) with no overflow
menu. ASSEMBLE is two icon-only small buttons (`ui_design.rs:2179`, `big = 0`)
where the spec shows New Component and Joint large; Hole, a tool users
reach for constantly, is only in the menu (the spec pins Hole and Pattern,
`design-workspace.md` 2).
Dialog titles run long: "Rectangular Pattern · Rectangular..." is truncated
(`PNG pt1`). Several menu rows share an icon (Revolve / Drive Joints / Motion
Study; Joint / As-built / Motion Link; Combine / Rigid Group; Axis x 5; Point x 6
and Joint Origin; Thread / Surface Texture): P3.

**X10. Speed.** Not an issue for the usual cases: every command above ran in
under 0.4 s including the UI frames (Coil 0.34 s, Loft 0.21 s, Emboss of a
square 0.20 s, patterns of 100 and 72 copies 1.7 ms and 1.0 ms). Two things
are slow: **100 holes from a sketch of 100 points take 4.3 s** (43 ms a hole,
and every edit in the dialog or drag of its depth arrow runs the feature again);
**text Emboss is unusable: the letter "A" (a 25 x 15 mm text frame on the top
of a 40 x 30 x 10 box) took 31.3 s in `model.emboss`, a full regenerate of
that two-feature design 35.2 s, and the whole "AB" probe (one sketch, one
emboss) took 436 s**
(result right and valid: +8.70 mm^3 for the A at 1 mm; 23 faces). Plain profiles
are fast (a 10 x 10 square: 0.20 s with the UI frames). Every regenerate,
undo, Compute All or edit of the dialog pays the cost again. Not profiled
further; the kernel is `cad_model::emboss`.

## Tools, one by one

Each section: where it is, which dialog, command parameters the UI cannot set,
selection and values, handles, what was run and seen, comparison with the spec,
suggested fix with size. "Spec" means `solid-create.md` unless said.

### Create Sketch (pinned, menu)

- Reach: first pinned button (big, "Sketch"), menu row 2, no key; palette
  "Create Sketch". `AppAction::NewSketch` -> `begin_plane_pick`.
- Run: with nothing selected the status says "Select a plane or planar face"
  and a plane pick starts; Esc ends the pick and makes no sketch (statement
  25); with the top face of the box selected the sketch is created at once and
  is the active sketch (statement 24).
- Rating OK, P3. Missing against the spec: none that matters for this audit
  (projection of face edges into the new sketch is a sketch-audit item).

### New Component (menu; also ASSEMBLE pinned)

- Dialog: tool dialog `component.create` (`table.rs:207`), runs on OK: Bodies
  (optional, "none: an empty component"), Name. Selection of two bodies goes
  into the row (`held=2`); OK makes `Component1` holding both
  (`component.list` confirms); with nothing selected, OK makes an empty active
  component and the status says "Component2: a new empty component, active (new
  bodies go into it)".
- Gaps: no Ground option, no Parent (components do not nest), no preview (runs
  on OK), no `New Component` entry in the Operation lists (spec 0.6 allows it only in
  Hybrid designs). Rating Minor gaps, P3. In ASSEMBLE it is an icon-only small
  button (X9).

### Create Base Feature (menu)

- Dialog: tool dialog on OK, one row "Objects" (bodies). Run: OK -> "Base
  Feature: the bodies no longer depend on the features before it". The spec opens
  a Base Feature environment that edits inside it; this is a one-shot capture
  (checklist 2.1 says so). Rating Minor gaps, P3.

### Derive (menu, INSERT > Insert Derive)

- Opens a native file chooser; the headless build says "Derive: file dialogs
  are off in this session". Everything after the chooser [unverified]. The command
  takes only `path`; no list of what will come in, no result summary beyond the
  timeline. Rating Minor gaps, P3.

### Extrude (`E`; pinned, menu)

- Reach: big pinned button, menu row, key `E` (tooltip shows it); works from an
  active sketch (finishes it, opens the dialog) and from the model; palette
  "Extrude".
- Dialog: not in the tool table; `App::start_extrude` (`app.rs:1458`) makes the
  feature with distance 10 and opens `Dialog::FeatureEdit` (`dialogs.rs:1079`):
  **Profiles** (All / n selected, ×, All), **Distance**, **Direction**
  (`normal | reverse | symmetric`), **Operation** (`new | join | cut |
  intersect`), then Clear All, OK, Cancel, "live preview". PNG `e1`: the dialog hangs
  under the view cube; a white arrow stands over the blue profile.
- Command (`commands.rs:1231`): distance, sketch, faces, profiles, direction,
  operation, `targets`. Not settable in the dialog: **`targets`** (the Objects
  To Cut field; UI-only, size S: a list like Combine's Tool Bodies).
- Handles: one distance arrow (symmetric: one each way) (spec MAN-1/2).
- Run and seen:
  - E1 active sketch, one profile: Extrude1, 3000.00 mm^3, one undo removes it,
    the sketch is hidden afterwards.
  - E2 finished sketch with three profiles, nothing selected: the feature
    waits suppressed, Profiles shows "Select", OK does nothing, the status bar
    says "Suppress Feature" (stale, `app.rs:1598`); Cancel restores.
  - E3 sketch on the **top face** of the box: Operation is `new` (spec 0.6: Join
    on a face, Cut when the drag enters the body; `solid-create.md` 28.1
    statements 15 and 17). Distance -4 with `new` makes a separate 400 mm^3 body
    inside the plate; switching Operation to `cut` gives 11600 and a valid body.
    Symmetric 10 spans z 5..15 (whole length; the spec's default is half
    length, 27.4).
  - E4/E9 typed values: `abc`, `0` and `2*width` leave the feature in Error with
    a red message; `5 foo` is "invalid parameter: syntax error at 2..."; OK
    still closes the dialog and leaves the failed feature (X4).
  - E8 **nothing selected, the previous sketch already extruded**: Extrude
    opens on that hidden sketch and makes a second identical body on top of the
    first (volumes 3000.00 and 3000.00): `app.rs:1494-1510` falls back to "the
    last sketch with profiles" whatever its state. Press Pull was fixed not to
    do this (earlier audit); the Extrude button still does. The spec waits for a
    profile pick.
  - E5 a body but no sketch: waiting dialog "Select a sketch profile or a planar
    face"; E6 an empty design: status "Create a sketch first"; E7 top face
    selected: joins, 24000.00.
- Against the spec (27.4 / 27.11, still open): Two Sides, Start (Offset /
  Object), Extent (To Object, All), Taper Angle, Thin Extrude, Measurement,
  New Component, auto Join/Cut/New Body, OK disabled while invalid.
- Fix first: OK off on Error (S), Objects To Cut field (S), proper labels (One
  Side / Symmetric, New Body / Join / Cut / Intersect) (S), no silent last-sketch
  fallback (S), auto Operation from where the sketch lies and the arrow drag (M);
  the command-level extents and taper are the large part (L, kernel + command).
  Rating Major gaps, P1.

### Revolve (pinned, menu)

- Reach: big pinned button, menu; no key.
- Dialog: with an active or selected sketch `dialogs::run_named` makes the
  feature (axis: the sketch's one centerline, else its Y axis) and opens
  FeatureEdit: Profiles, **Angle**, **Axis point** (`0mm, 0mm`), **Axis direction**
  (`0, 1`), **Operation**; with only a finished sketch and nothing selected the
  tool dialog waits for a profile ("Profile", Angle). The axis boxes are text in
  **sketch coordinates**; an axis cannot be picked (a sketch line, a model edge or
  a construction axis) and `Project Axis` does not exist.
- Not settable: `targets` (UI-only, S).
- Handles: an angle arc.
- Run and seen: R1 10..20 x 0..10 rectangle, no centerline: Revolve1, 9420.61
  (analytic 9424.78), valid; R3 profile across the axis: red "invalid profile:
  profile crosses the revolve axis" with the feature left in Error and OK still on
  (X4); R4 **Angle 90 and -90 give the same body** (bbox z -20..0 both): the
  sign is ignored, there is no direction flip or Two Sides, and the way to turn
  the other way is to reverse the typed axis direction (spec 27.5 "WRONG").
  With a finished sketch and nothing selected the tool waits for a profile
  (not the silent last-sketch fallback Extrude has: the two tools disagree).
- Fix: axis as a selection that fills the two boxes (sketch line / construction
  line; UI plus `axis` reference in the command, M to L); signed angle and
  Symmetric / Two Sides (M, command); Objects To Cut (S). Rating Major gaps, P2.

### Sweep (menu)

- Dialog: tool table (`table.rs:240`): **Profile** and **Path**, two one-sketch
  rows; with both sketches selected in that order the sweep runs at once; then
  FeatureEdit: **Orientation** (`perpendicular | parallel`), **Twist angle**, **End
  scale**. No Distance, Taper, Guide Rail, Operation (the command has none:
  `commands.rs:1296`). A sketch is taken whole: `profiles` is not in the dialog
  (UI-only, S) so you cannot sweep one of two regions.
- Handles: none (the spec: distance and taper).
- Run and seen: circle r3 on XY along a line plus a tangent arc on YZ:
  Sweep1, 1290.37 mm^3 (analytic 1292.4), valid. Edit later: three fields, **no
  Profile or Path rows** (X1). A path made of two lines with a corner: the
  waiting dialog says "Sweep1 failed: invalid profile: the path has a sharp
  corner; sweep along tangent-continuous curves (fillet the corner) (feature 3
  kept in the timeline; edit or delete it)" and nothing is in the timeline (X3).
- Rating Major gaps, P2. Fix: Operation, Distance, Taper, rails (command, L);
  `profiles` and the edit-later rows (S / M); handles (M).

### Loft (menu)

- Dialog: tool table (`table.rs:252`): **Profiles**, many sketches in the order
  picked, at least two (OK waits for two); FeatureEdit: **Solid (cap the ends)**
  and nothing else. The command takes only `sections` (`commands.rs:1279`).
- Handles: none. Run: circle r10 at z0, 12 x 12 square at z20: Loft1 4069.90 mm^3,
  valid; three sections (circle, square, circle r4 at z40): 6037.61, valid.
  Edit later: only the checkbox, the section list is gone (X1) and so is any way
  to reorder them.
- Missing against the spec (28.6): rails and centerline, Closed, end
  conditions (tangent / curvature / takeoff), Tangent Edges merge, face and
  point sections, Operation, reordering. Rating Major gaps, P2 (the missing
  options are command work, L).

### Rib and Web (menu)

- Dialog: tool table (`table.rs:278`): one row **Curves** (a sketch); no values
  or flags. After a successful run FeatureEdit shows Thickness Direction, Other
  Side (one side), Thickness, Extent Type (`to_next | depth`), Depth, Flip
  Direction and (Web) Extend Curves (`dialogs.rs:1680-1715`). Not settable:
  `curves` (which lines), `body` (UI-only, S).
- Run and seen, on the tray (40 x 20 x 10 with a 36 x 16 pocket, floor at z 2):
  - a line across the pocket drawn on the **top plane** (z = 10): **Rib and Web
    both fail the first run** with "the wall meets no face in its direction; flip
    it or give a depth", and that is the end of the road (X3): the options that
    fix it are in a dialog the user never reaches. The API test of this scene
    passes `flip: true`;
  - the natural Rib scene, a line 6 mm above the floor drawn across the pocket
    in the YZ plane at x = 20: **Web works** (3392 -> 3968 mm^3, valid, dialog:
    Thickness Direction, Thickness, Extent Type, Flip Direction, Extend Curves, no
    handles) but **Rib fails the same way**: its wall grows "up" from the line
    where nothing is above it in the open pocket, and the way to the floor is Flip.
  So whenever the default direction finds no face the tool strands the user.
- Rating Broken, P1 (both). Fix: keep the failed feature and open its dialog, or
  add Flip / Thickness / Depth to the waiting dialog (S); pick the direction
  toward the nearest face when it is unambiguous (M).

### Emboss (menu)

- Dialog: tool table (`table.rs:291`): **Sketch Profiles** (a sketch) and **Faces**;
  FeatureEdit adds **Type** (`emboss | deboss`) and **Depth**. PNG `m1`: two
  rows, Type, Depth, no duplicate Faces row. Not settable: `profiles` (cannot pick
  one letter or one region; UI-only, S). No Horizontal / Vertical Distance,
  Rotation Angle, wrap (spec 28.8 statements 96, 97).
- Handles: none (the spec: depth arrow and position).
- Run and seen: 10 x 10 square sketch on z = 0 with the top face (z = 10) of
  the box: Emboss1, volume 12000 -> 12100, valid; edit later keeps the Faces row
  and loses the Sketch row. Text: the letter A ran in 31.3 s, AB in minutes
  (X10); the result is right (+8.70 mm^3 for an A at 1 mm) and valid.
- Rating Broken for text, P1 (fine for plain profiles). Fix: profile the
  kernel (L), handles (M), `profiles` row (S).

### Hole (`H`; menu)

- Reach: menu only (not pinned), key `H`, palette "Hole". With a face selected
  `H` makes a hole at the face's middle at once; with nothing selected the tool
  waits.
- Dialog: tool table (`table.rs:303`): **Position** (a face and where you click)
  or **Sketch Points** (a sketch of points and circle centres), one standing
  for the other; FeatureEdit (`dialogs.rs:339`): Extents (`distance | through`),
  Flip Direction, Hole Type (`simple | counterbore | countersink`), Tapped
  (none, M3..M24), Drill Point (`angle | flat`), Diameter, Depth, Tip Angle and the
  counterbore / countersink rows. PNG `h2`.
- Not settable: `points` (the numbers of the position; `feature.edit points`
  was accepted: UI-only, S), `body`. No edge references / offsets (the spec's main
  way to place a hole: the command has none either, spec 27.7).
- Handles: diameter knob, depth arrow (spec MAN-4).
- Run and seen: clicking the top face at (12, 8) puts the hole there
  (`points [12, 8, 10]`); a second click moves it to the new spot (single hole);
  two sketch points give two 5 mm holes (11609.3 against 12000 - 392.7);
  100 points: 4.3 s (X10). Edit later: all value fields, no position rows or
  fields (X1/X2).
- Rating Major gaps, P2. Fix: Position X/Y fields in the dialog (S), edge
  references (command, L), pin Hole in CREATE (S).

### Thread (menu)

- Dialog: tool table `Faces` (cylindrical faces); FeatureEdit: **Size**
  (`auto, M3..M24`), **Full Length**, (Length when off), **Offset**. The message
  line says "M6x1 external thread, 12.00 mm long (cosmetic)". Body volume
  unchanged (337.8).
- Missing (spec 28.10 / 27.7): Modeled, Thread Type, Designation, Class,
  Direction (hand), Remember Size; no handle. Rating Major gaps, P2 (modelled
  threads are the large item, L; the dialog rows follow the command).

### Box, Cylinder (pinned, menu)

- Reach: small pinned buttons (icon only, tooltip "Box - a box primitive"), menu
  rows; palette "Box" / "Cylinder".
- Dialog: `created_dialog` (`dialogs.rs:4849-4857`): the feature is made at once
  with defaults and FeatureEdit opens. Box (`dialogs.rs:1258`): **Corner**
  (`0mm, 0mm, 0mm`) and **Size** (`20, 20, 20`), each one text box of three
  comma-separated numbers; PNG `p_box` shows just those two rows. Cylinder:
  **Radius**, **Height**.
- Not settable: Cylinder `base` and `axis` (UI-only, S; `base` also cannot be
  edited by `feature.edit`: X7).
- Handles: none.
- Run and seen: on the 40 x 30 x 10 plate a Box makes `Box2` 20 x 20 x 20 at the origin,
  overlapping the plate (12000 and 8000, two bodies); with the top face selected
  first it is the same; zero size shows "degenerate input: box with zero extent" in
  red, a negative size is accepted; the status bar says "Box". Esc, Enter,
  undo behave (X-works).
- Against the spec (28.11 statements 116-118): pick a plane or face, click two
  corners or drag, Length / Width / Height boxes, Diameter, Operation (New
  Body / Join / Cut / Intersect). Rating Major gaps, P1 for these two because
  they are pinned and are the first tools a newcomer tries.
- Fix: Plane / face row with the preselection and a plane pick (M), Operation
  (command, M), Length / Width / Height and Diameter labels (S), drag handles
  (M), Position fields (S). Placement by clicking on the plane is L.

### Sphere, Torus, Coil (menu)

- Dialogs (`dialogs.rs:280-336`): Sphere **Radius**; Torus **Major radius**,
  **Minor radius**; Coil **Diameter**, **Pitch**, **Revolutions**, **Section size**.
  The spec: Diameter, Inner Diameter / Torus Diameter with a position
  (Inside / On Center / Outside), Coil Type (four), Height, Angle, Clockwise,
  Section (circular / square / triangular) and its position. Not settable:
  `center` (Sphere, Torus), `axis`, `base` (Coil): UI-only, S (verified for Sphere:
  `feature.edit center` moved it). Values: Sphere 4175.4 (4188.8 analytic, the
  tessellation), Torus 9838.5 (9869.6), Coil 987.8 (987.9); all valid;
  Coil start 0.34 s. No handles; no Operation.
- Rating Major gaps, P2.

### Pipe (menu)

- Dialog: tool table `Path`; FeatureEdit **Section** (`circular | square |
  triangular`), **Section Size**, **Hollow** (+ **Section Thickness** when on). Run: a
  line, a line and an arc: Pipe1 2056.35 mm^3, valid; edit later loses the Path
  row. No Distance (partial length), no Operation, no handles. Rating Minor gaps,
  P3.

### Mechanical: Spur Gear, Hex Bolt, Hex Nut, Washer (menu group)

- Reach: CREATE > Mechanical ▸ opens on hover and a click on a row works
  (PNG `menu_create_mechanical`: Spur Gear, Hex Bolt (ISO 4017), Hex Nut (ISO
  4032), Washer (ISO 7089)). Dialogs: Module, Number of teeth, Pressure angle,
  Gear thickness, Bore diameter (gear); Size and Length (bolt); Size (nut, washer).
  All valid (gear 12248.5, bolt 1777.8, nut 760.2, washer 232.8). Always at the
  origin; `center` / `base` / `axis` not in the dialogs (X2). Rating Minor gaps,
  P3. The palette finds them as "Spur Gear", "Hex Bolt", "Hex Nut", "Washer".

### Rectangular Pattern (pinned), Circular Pattern, Pattern on Path, Variable Pattern

- Reach: Rectangular Pattern is a small pinned button; the others are in
  CREATE > Pattern ▸ (the group opens on hover).
- Dialogs: tool table; Objects (bodies; a face or an edge stands for its
  body). Rectangular FeatureEdit: **Spacing**, **Count**, **Direction** (text `1, 0, 0`,
  always +X at first: `table.rs:1107`), **Join instances**; the waiting dialog
  calls them Quantity / Distance. Circular: **Count**, **Total angle**, **Axis
  Point**, **Axis Direction** (text, world Z through the origin at first), Join. Path:
  **Quantity**, **Spacing (empty: full path)**, **Turn with the path**, Join.
  Variable: **Quantity**, **X / Y / Z (in i, n)**, Angle, Scale, Join.
- Handles: spacing arrow (rectangular), total angle arc (circular); none for
  Path and Variable.
- Run and seen: 3 / 6 / 5 copies of an 8 mm cube, all 512.00 mm^3, valid; counts include the
  original. 100 copies in 1.7 ms, 72 in 1.0 ms. Edit later loses the Objects
  (and Path) rows (X1).
- Against the spec (27.9, 28.12): no axis or edge pick (the user types a
  vector), no second direction, no Extent distribution (only spacing), no
  Symmetric, no feature / face / component patterns, no suppression, no Compute
  option. Variable Pattern's rotation axis is not in its dialog (UI-only, S).
- Rating Major gaps, P2 for Rectangular and Circular; Minor gaps P3 for Path and
  Variable. Fix: an Axis / Direction selection that fills the vector from an
  edge, axis or face normal (UI-only for the vector, M), second direction and
  Extent (command, M-L).

### Mirror (pinned, menu)

- Dialog: Objects + Mirror Plane (a plane, a planar face); with a body and a
  construction plane selected it runs at once, with only a body it asks for the
  plane; FeatureEdit **Join with source**. Run: Mirror1 gives two 512.00 bodies,
  valid. Edit later loses Objects and Plane. Bodies only (no features / faces /
  components). Rating Minor gaps, P3.

### Thicken (menu)

- Dialog: the row is labelled **Faces** but takes surface bodies; a selected solid
  is left out with "X is a solid: select surface bodies"; FeatureEdit
  **Thickness**, **Symmetric**; handle: a thickness arrow on the surface. Run: half
  cylinder sheet r10 x 8 by 1: 263.66, valid. No Operation, no Direction flip other than a
  negative thickness. Rating Minor gaps, P3.

### Boundary Fill (menu)

- Dialog: **Tools** (bodies), **Planes**, then **Cells (numbers, or all)** (a text
  box), **One Body**, **Remove Tools**; the feature's message lists the cells
  ("3 cells: #1 6000.0 mm^3 at (8.3, 8.3, 10.0); #2 2000.0 ... at (15.0, 15.0,
  10.0); #3 ..."). PNG `bf1`. Cells cannot be clicked in the viewport; Remove
  Tools is off, so the two overlapping tools stay (5 bodies, overlapping), the
  user has to delete them. No handles. Rating Major gaps, P2. Fix: cell highlight
  and click selection (L), Remove Tools on by default as the spec has it (S).

### Lattice Infill, Surface Texture

Not audited (moving to MESH). Today they sit in CREATE (`ui_design.rs:1325-1326`)
and Surface Texture shares the Thread icon.

### Joint (`J`; ASSEMBLE pinned small, menu)

- Dialog: tool table (`construct_ui::slots`): **Component 1 (moves)** and
  **Component 2**, each a face, edge, vertex or joint origin (PNG `as3`; the
  rows show just "Face"); with two faces selected the joint is made at once
  (block z 10..12 on the plate); FeatureEdit: **Motion Type** (`rigid` ... `ball`,
  raw words), Angle, Offset Z, Flip, and for non-rigid types Limits. Joint made
  with no components: "joints connect components: make two with New Component
  first" (shown as "Left out: ..." in the dialog).
- Note: the motion type is a second step (the first result is always rigid);
  changing it by clicking the Motion Type box works (checked). No handles
  (the spec: offset and angle arrows). Edit later loses both origin rows (X1).
- Not settable: `component` (S). Rating Minor gaps, P2.

### As-built Joint, Joint Origin, Rigid Group (menu)

- As-built: **Component** (a body of it) + **Position**; Joint Origin: **Position**;
  Rigid Group: **Components** (two or more bodies, OK waits). All open at once
  with the right prompts ("Rigid Group: select bodies of two or more
  components"). Joint Origin FeatureEdit: Offset, Angle, Flip. As-built /
  Joint Origin: Minor gaps P3; Rigid Group: OK P3.

### Drive Joints, Motion Link (menu)

- See X8. Raw `CommandForm`: Drive Joints (`joint` = "3", `value*`) works and says
  "Joint1: driven to 90 deg"; Motion Link refuses with "it ties two joints; make
  another first" when there is one joint, else opens `joint`, `lead*`, `from`,
  `to*`. The specified Drive Joints is a dialog with a joint list and a slider or value
  box (spec assemble.md); here you type feature ids. Rating Major gaps, P2. Fix: a
  tool dialog with a joint row (click the joint glyph or pick it in the browser) and
  a value box, a Lead and Follower row for the link (M).

### Enable Contact Sets, Enable All Contact (menu)

- Both are toggles with a status line and no dialog: Enable All Contact turns
  contact on ("All contact on: driven joints stop where components meet",
  `contact: All`); Enable Contact Sets with nothing selected says "select bodies
  of the components that should stop each other"; the palette entry "Contact Sets"
  with one body selected answers "Contact Sets: a contact set needs two or more
  components (select their bodies or pass 'sets')". There is no way to see or edit
  the sets. Contact Sets: Minor gaps, P2; All Contact: OK, P3.

### Motion Study (menu)

- Opens a window: Joint (Joint1), From (0 deg), To (360 deg), Steps (24), Compute
  (the texts painted when it opened); the Play button and step slider appear after
  Compute per the ASSEMBLE audit [not driven here]. One joint at a time
  (documented). Rating Minor gaps, P3.

### CONSTRUCT (Offset Plane, Plane at Angle, Midplane pinned; all 20 in the menu)

- Reach: Offset Plane big, Plane at Angle and Midplane small; the menu holds
  the 8 planes, 5 axes, 6 points and UCS in the spec's order with separators; palette
  finds each by its first word.
- Dialogs: every entry opens a waiting dialog titled with the tool, headed
  "Construction Geometry" (Offset Plane has no heading; the joints say
  "Assemble"), with one row per input and a prompt in the status bar ("Plane at
  Angle: select a straight edge or axis"); a selection that fills them runs at
  once. After the run: Offset Plane **Offset**; Plane at Angle / Tangent
  Plane **Angle**; Perpendicular Plane **Plane Direction** (u | v) and **Distance**;
  Plane Along Path and Point Along Path **Extent Type**
  (`proportional | physical`) and **Distance**; UCS **X / Y / Z Angle** and **Offset
  X / Y / Z**; Midplane, Two Edges, Three Points, the five axes and the other points:
  nothing to edit.
- Handles: Offset Plane only (distance arrow). Missing: Plane at Angle (angle arc),
  Tangent Plane, Perpendicular Plane (distance), Plane Along Path and Point Along
  Path (distance along the path).
- Not settable (UI-only, S each): Offset Plane `to` (Extent To Object), Tangent
  Plane `reference`, UCS `z_axis` / `x_axis`. Not in the command either: Offset
  field, Resize, switching Type and Method inside the dialog (checklist 2.4 says so).
- Rating: Offset Plane, Plane at Angle, the other planes and UCS Minor gaps P3;
  Midplane, axes and points OK P3.

### Insert Derive, Decal, Canvas (INSERT menu)

- Decal / Canvas: tool table (`table.rs:920`, `931`): **Face** / **Plane** and
  **Image** with "no file" and **Choose…** (native chooser [unverified]); with a
  body selected the note says "left out 1 body (Decal takes faces)". With an
  image path set the feature runs: Width (100 mm), Offset X / Y, Angle, Opacity,
  Flip Horizontal, (Canvas: Display Through). No handles; edit later loses the
  Plane / Face row. Rating Minor gaps, P3. Insert Derive is Derive.

### Insert Mesh, Insert SVG, Insert DXF, Import (INSERT)

- Pinned (Import big, the others small icons) and in the menu; the headless
  build answers "Insert SVG: file dialogs are off in this session" (the native
  chooser itself [unverified]). Insert SVG with a file (opened with
  `insert_drawing::open_path`): the Insert SVG dialog (PNG `insert_svg_dialog`):
  Units (declared / assumed), Size with Lock and Scale, Scale by reference,
  Position (Anchor, X / Y), Rotate, Mirror, Skew, Layers, Include hidden elements,
  Healing (Join ends closer than, Remove duplicates), the counts ("5 curves · 2
  closed loops · 0 open ends · 0 gaps · 0 crossings"), As construction geometry,
  OK, Cancel, "live preview"; the outline of the page is drawn in the viewport
  with a transform gizmo. This is the best dialog of the four panels.
  Insert Mesh is not found by "Insert Mesh" in the spacebar search (Import
  is). Ratings: Insert SVG / DXF OK P3; Insert Mesh and Import OK P3
  [unverified].

## Fix first

Ranked by what a user hits first, then by cost:

1. **Rib and Web: do not strand the user after a failed first run** (X3, S). Keep
   the failed feature in Error and open its dialog, or add Flip, Thickness, Depth
   to the waiting dialog; drop "(feature N kept in the timeline...)".
2. **Box and Cylinder (and the other primitives): let the user place them** (X7,
   M): a Plane / face row that takes the preselection, Length / Width / Height and
   Diameter labels, Position fields, an Operation row; fix `base` in
   `feature.edit` (`commands.rs:9208`, S). Click-and-drag placement and handles
   follow (L, M).
3. **Extrude's dialog**: OK off when the feature is in Error (S, X4); Objects To
   Cut (S); readable choices (S); Operation that follows the sketch (Join on a face,
   Cut when it enters a body) (M); stop re-extruding the last consumed sketch (S,
   `app.rs:1494`).
4. **Edit Feature must show what the create dialog showed** (X1, M): selection
   rows for Sweep, Loft, Pipe, Hole, Thread, the patterns, Mirror, Thicken, Boundary
   Fill, Canvas, Decal, the joints and the construction tools.
5. **Fill the UI-only gaps** (X2, S each, one PR): Sphere / Torus / Coil / gear /
   fastener position and axis, Hole position, `targets` on Extrude and Revolve,
   Sweep `profiles`, Offset Plane Extent To Object, Tangent Plane reference, UCS
   axes, Variable Pattern axis.
6. **Text Emboss performance** (L): 31 s for one letter, minutes for a word.
7. **Drive Joints and Motion Link as real tool dialogs** with a joint picker (X8, M).
8. **Revolve**: axis from a sketch line or edge, a signed angle, Two Sides /
   Symmetric (M-L, partly command work).
9. **Pattern and Mirror axes, directions and planes as selections**, and a
   second direction (X-patterns, M-L).
10. **Handles for the tools that lack them** (X6, M each): Box, Cylinder,
    Sphere, Torus, Coil, Sweep, Rib / Web thickness, Emboss depth, Plane at
    Angle, Plane Along Path, Joint offset and angle.
11. **Wording pass over dialog errors and status lines** (X5, S): no "invalid
    parameter:", no feature ids, no API description paragraph, a status line that
    says what to do next.
12. Hole pinned in CREATE; ASSEMBLE buttons large; an overflow for the ribbon
    under about 1030 points; distinct icons for the shared ones (X9, S each).
13. Boundary Fill cell picking and Remove Tools on by default (L / S).

## Not verified here

- Native file choosers (Derive, Insert Mesh, Import, the Decal / Canvas image
  chooser, the Insert SVG / DXF chooser), real mouse drags of the handles,
  tooltips as painted, the 3D viewport (GPU) so what a preview looks like,
  documents in inches (the dialogs convert with `stored_expression`; not driven).
- Create Form (FORM audit); the click
  paths of the CONSTRUCT dialogs beyond preselection (covered by
  `construct_ui_tests.rs`); the Components browser folder and Motion Study window
  widgets (covered by the ASSEMBLE audit's tests).
- Which `feature.edit` reference keys exist for the kinds named in X1.
- Whether `base` collides in `feature.edit` for Coil, Hex Bolt, Hex Nut and Washer
  (only the Cylinder was tried).
