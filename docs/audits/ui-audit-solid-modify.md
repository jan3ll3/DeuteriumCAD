# UI audit: SOLID > MODIFY, INSPECT and SELECT, from the user's seat

Date: 2026-10-13. Branch `audit/ui-solid-modify`, based on `origin/main` at
`9d012b3`. Scope: the SOLID tab's MODIFY panel (the six pinned buttons and every
entry of the ▾ menu), the INSPECT panel and the SELECT panel. Specs:
`docs/behaviour/solid-modify-construct.md` (chapters 1, 3, 7, 8) and
`docs/behaviour/design-workspace.md` (chapter 10, DLG-01..16). The earlier
audits (`audit-solid-modify.md`, `audit-construct-inspect-insert-select.md`) worked at
the command level; this one asks what happens when Janelle clicks the button.

Other agents are already on: Split Body / Split Face Offset, Angle and handles, the
mesh-only tools, 3D Print, the Render preview, and Generative. Fillet and Chamfer have
kernel work elsewhere; only their UI side is audited here.

## Method

Everything was driven through the real `CadApp` in the headless harness
(`headless::new_app`, `CadApp::headless()`), no window, no GPU, no input injected on
the desktop. About 40 throwaway probes (scratch `#[ignore]` tests in `cad-app`, deleted
before this commit) did, for each tool:

1. read the ribbon tables, `keymap`, `availability_in` and `cad_api::matching_commands`
   (reachability);
2. started the tool cold (nothing selected, as a user does after clicking the button)
   and with a preselection, listing the strings the dialog painted and its
   `Pending` / `FeatureEdit` state;
3. picked with clicks at 3D points (`click_3d`, Shift, `hand_drag`), typed values into
   the painted fields (numbers, `0.2 in`, `300/230`, parameter names, garbage), pressed
   OK, Cancel and Esc;
4. compared the result with analytic volumes and areas and ran
   `cad_brep::validate` on every body;
5. read `feature.handles` for the feature the dialog made, and re-opened every feature
   from the timeline (`form::edit_or_dialog`) to compare the edit dialog with the
   create dialog.

Models: the selection scene of `selection_tests` (box 30 × 20 × 10 at the origin, a
cylinder r 5 × 12 at (50, 10), a 20 × 20 × 10 block with a 3 mm round on one vertical
edge, iso view) and the bracket of `audit-solid-modify.md` (plate 80 × 50 × 10, two
bosses, a through hole). Rasterised screens were looked at with the Read tool; they
are in `target/preview/ui-audit/` of the worktree and are not committed (the 3D
viewport itself is not painted by the CPU harness, so the pictures show the ribbon,
dialogs, windows, handles and timeline, not the model).

Ratings: **OK** / **Minor gaps** / **Major gaps** / **Broken or unusable** / **Not
wired**. Severity: **P0** blocks basic use, **P1** a common flow goes wrong or dead-
ends, **P2** a missing option or a confusing dialog that matters, **P3** polish.
Sizes: **S** under half a day, **M** a few days, **L** more. **UI-only** marks a gap
where the command already supports the option (a cheap win).

Not verifiable headlessly (marked **[unverified]** where used): how the 3D preview,
the selection tints and the hidden-edge highlight look on the GPU; real pointer and
frame cadence; native file dialogs; whether a window's first-frame fade covers
anything for the user. Timings below are from the CPU harness on a loaded machine
(`opt-level 1` test profile) and are for orientation.

## Summary

No tool of the three panels is **Not wired**: every entry is enabled and opens something.
The kernel results were right everywhere they could be checked (Press Pull 5 mm: 9 000
mm³ against 9 000; Chamfer 2 mm: 5 940 against 5 940; Shell 2 mm: 2 672 against 2 672,
closed hollow 1 968 against 1 968; Draft 5°: 131.233 mm³ lost against 131.233; Scale ×2:
48 000 against 48 000; Combine join / cut / intersect 7 500 / 5 500 / 500 against
7 500 / 5 500 / 500; Offset Face 7 000; Replace Face 7 200 and 3 600; Split Body 3 000;
Fillet r 2: 5 973.77 against 5 974.25). The problems are in the UI around them.

| Tool | Location | Rating | Sev | One-line issue |
|---|---|---|---|---|
| Press Pull | MODIFY pinned (big) + menu, `Q` | Minor gaps | P2 | cold dialog ignores sketch-profile clicks; Press Pull on a fillet round fails; duplicate rows when it turns into Fillet |
| Fillet | MODIFY pinned (big) + menu, `F` | Major gaps | P1 | a click inside a face adds a hidden edge that crosses the pointer (iso view: **intended (Janelle, 2026-10-13): not a defect**, see X3); all rows of every radius type shown at once; variable radius is a text box |
| Chamfer | MODIFY pinned (small) + menu | Minor gaps | P2 | Type unreachable before the first pick; Distance 2 and Angle always shown; raw `equal_distance` labels; same hidden-edge pick (**intended (Janelle, 2026-10-13): not a defect**) |
| Shell | MODIFY pinned (small) + menu | Minor gaps | P2 | no Both / Outside Thickness / Rounded / Tangent Chain; Faces and Body rows both shown |
| Draft | MODIFY menu | Minor gaps | P2 | Pull Direction missing from the create dialog; no sides, parting line, Tangent Chain, pull arrow |
| Scale | MODIFY menu | Major gaps | P2 | Point is a text box; no Non Uniform; no handle; bodies cannot be re-picked when editing |
| Combine | MODIFY pinned (small) + menu | Minor gaps | P2 | Target / Tool rows appear twice after the first edit; Operation is a free-text box when cold; Intersect with no overlap makes the body vanish silently; no New Component |
| Offset Face | MODIFY menu | OK | P3 | error wording ("invalid profile") |
| Replace Face | MODIFY menu | Minor gaps | P2 | no Tangent Chain; the Target field must be clicked first and the refusal message is cryptic |
| Split Face | MODIFY menu | Major gaps | P2 | create dialog has no Offset / Angle (being fixed); Angle shown for a plane tool; no sketch / surface tools, Split Type, Extend; tooltip promises sketch and surface |
| Split Body | MODIFY menu | Major gaps | P2 | same; the edit dialog cannot change the body or the tool |
| Silhouette Split | MODIFY menu | Major gaps | P1 | view direction hidden (guessed from the camera), no field to change it, failure leaves a dead end with a false message; no Operation |
| Deform: Bend, Twist, Taper, Shear | MODIFY ▸ Deform | Major gaps | P2 | no axis, origin or direction fields; no handles; Length shows `10.000000`; the spacebar opens a raw form instead |
| Deform: Lattice | MODIFY ▸ Deform | **Broken or unusable** | P1 | makes a lattice with zero moves and a drawn cage; no way to move a point or set the divisions |
| Move/Copy | MODIFY pinned (small) + menu, `M` | Major gaps | P2 | no Move Type (Point to Point, Rotate by edge...), axis only as numbers, no pivot pick; edit cannot change bodies |
| Align | MODIFY menu | Major gaps | P2 | no Angle (+90°) step; the edit dialog only has Flip, no From / To |
| Delete | MODIFY menu, `Del` | Minor gaps | P2 | the dialog turns a clicked face into its whole body; the Del key refuses the same face |
| Remove | MODIFY menu | OK | P3 | shares Delete's key and keymap id |
| Physical Material | MODIFY menu | Minor gaps | P3 | window opens over the ribbon; bodies only |
| Appearance | MODIFY menu, `A` | Major gaps | P2 | bodies only (no faces), no appearance editor, no textures |
| Manage Materials | MODIFY menu | Major gaps | P2 | the same window as Physical Material: no way to create, edit or duplicate a material (UI-only) |
| Change Parameters | MODIFY menu | Minor gaps | P3 | window opens over the ribbon; gaps already in `audit-solid-modify.md` |
| Configurations | MODIFY menu | OK | P3 | window opens over the ribbon |
| Compute All | MODIFY menu, `Ctrl+B` | OK | - | |
| Measure | INSPECT pinned (big) + menu, `I` | Minor gaps | P3 | no selection filter, secondary units, snap points |
| Section Analysis | INSPECT pinned (small) + menu | Major gaps | P2 | planes only XY / XZ / YZ (the command takes any plane), no angle, no section colour (UI-only) |
| Interference | INSPECT pinned (small) + menu | Minor gaps | P2 | results list raw ids (`1:0 / 5:0`); no Show All, no Remove Volume |
| Zebra | INSPECT pinned (small) + menu | OK | P3 | no High Quality |
| Draft Analysis | INSPECT pinned (small) + menu | Minor gaps | P2 | direction only +Z, -Z, +X, +Y (no -X, -Y, no pick of an edge or face) (UI-only) |
| Curvature Map | INSPECT pinned (small) + menu | Minor gaps | P3 | no Smooth / Bands display, no High Quality |
| Center of Mass | INSPECT pinned (small) + menu | OK | P3 | the Bodies row is painted twice |
| Curvature Comb | INSPECT menu | OK | P3 | |
| Isocurve | INSPECT menu | Minor gaps | P3 | no curvature combs |
| Environment Map | INSPECT menu | Major gaps | P2 | no environment list, rotation or mirror finish; Bodies row twice |
| Accessibility | INSPECT menu | Minor gaps | P2 | same four directions as Draft Analysis |
| Minimum Radius | INSPECT menu | Minor gaps | P3 | no Maximum Tool Radius, no Sharp Curves |
| Feature Statistics | INSPECT menu | OK | P3 | window opens over the ribbon |
| Sensor | INSPECT menu | Minor gaps | P3 | Quantity is a free-text box; same icon as Measure |
| Display Component Colors | INSPECT menu | Minor gaps | P3 | no `Shift+N`, no Cycle Component Color |
| Display Mesh Face Groups | INSPECT menu | Minor gaps | P3 | no `Shift+F`; shown as on before any mesh exists |
| Window / Freeform / Paint Selection | SELECT menu | Minor gaps | P3 | one icon for all three; no keys in model mode; no Select Through; not in the spacebar search |
| Selection Priority | SELECT menu | Minor gaps | P3 | floating window at the top left; no Component |
| Selection Filters | SELECT menu | Minor gaps | P3 | Bodies, Faces, Edges only; same window position; not in the spacebar search |
| Invert Selection | SELECT pinned (small) + menu | OK | - | |

## Cross-cutting findings

**X1. The create dialog and the edit dialog are two different dialogs (P2, M, UI-only).**
Cold, a tool opens `Pending` (`tool_dialog/table.rs`, `pending_window`,
`tool_dialog.rs:2676`) with only the first-pick fields and a few values; the first pick
runs the command and the dialog becomes `FeatureEdit` (`Dialog::feature_edit`,
`dialogs.rs:1075`) with the feature's own fields. So the options a user needs before
the first pick are missing or shaped differently: Chamfer's Type, Distance 2 and Angle
appear only after an edge is picked; Shell's Direction, Draft's Pull Direction and Flip,
Silhouette Split's direction, Scale's Point, Move/Copy's Translation, Rotation, Axis and
Create Copy likewise. Fillet's Pending has a *Two Lengths check box*, the edit dialog a
*Fillet Type drop-down*. A Pending value is a plain text box even for an enum
(Combine's Operation is a text box holding `join`, Sensor's Quantity holds `mass`). Fix:
build the Pending rows from the same field list the edit dialog uses, with the same
widgets.

**X2. Editing a feature later cannot change what it acts on for every Transform
feature (P1, M, UI-only).** `selectors_for` (`selector.rs:169`) returns selection rows
only for Blend, FaceEdit, SurfaceEdit and Offset Plane. Reopening from the timeline gave:
Scale (Scale Factor, Point, nothing else), Move (Translation, Rotation, Axis Point, Axis
Direction, Create Copy: no bodies), Align (**Flip only**: no From, no To), Split Body
(Offset only: no body, no tool), Bend (Angle, Length), Lattice ("No editable
parameters"). Fillet, Chamfer, Shell, Draft, Offset Face, Replace Face, Split Face,
Silhouette Split and Combine do have their selection fields.

**X3. Face clicks in a Fillet or Chamfer edges field pick hidden edges (P1, S).** See
Fillet below. It is the pick function `pick_blend_edges` (`pick.rs:62`), shared by both.
**Intended (Janelle, 2026-10-13): not a defect.** Reaching edges through faces is the
blend fields' chosen behaviour (SEL-44); it stays, and is recorded as a DeuteriumCAD decision
in `docs/behaviour/solid-modify-construct.md` 1.2 (Fillet selection rules).

**X4. Spacebar search misses entries and reaches raw forms (P2, S, UI-only).**
`AGENTS.md` says the search must list every operation available in the current state.
Not found by their ribbon name: Window Selection, Freeform Selection, Paint Selection,
Selection Priority, Selection Filters, Display Component Colors, Display Mesh Face
Groups (no registry command and no `EXTRAS` row, `dialogs.rs:3912`). "Bend", "Twist",
"Taper", "Shear" find the single **Deform** command, whose run (`run_named` default arm,
`dialogs.rs:5024`) opens a generic *CommandForm* of text boxes: `type*` (typed as
`bend | twist | taper | shear`), `bodies` (empty although a body is selected),
`angle`, `scale`, `length`, `axis`, `origin`, `direction`, with the command's description as
help text (picture `palette-deform-form.png`), instead of the Bend / Twist dialogs.
"Compute All" ranks `document.regenerate` below Accessibility Analysis, Lattice Infill
and Boundary Fill. "Manage Materials" finds "Materials Library" (fine), "Move/Copy"
finds "Move Bodies" (fine). Material assign through the spacebar is also a raw form.

**X5. Tool windows open at the top left, on top of the ribbon (P3, S).** Selection
Priority, Selection Filters, Physical Material, Appearance, Change Parameters and Feature
Statistics are default-position `egui::Window`s and appear at the window's top left,
covering the File / Edit menu bar, the CREATE and MODIFY panels and the Browser
(pictures `select-priority-window.png`, `window-material.png`, `window-appearance.png`,
`window-parameters.png`, `window-featurestats.png`). Selection Priority is four radio
buttons and Selection Filters three check boxes that the spec shows as a menu. The tool
dialogs (`feature_dialog`) use `fixed_pos` at the top right under the view cube; they
cannot be dragged.

**X6. A check box's label does nothing when clicked (P3, S).** In every dialog the label
and the box are separate widgets (`dialogs.rs:3517`, `tool_dialog.rs:2760`): a click on
"Tangent Chain", "Create Copy" or "Keep tools" left the flag as it was (verified:
Tangent Chain true after the label, false after the box; Create Copy 3 bodies after the
label, 4 after the box).

**X7. Failure messages mislead (P3, S).** A tool that fails when it first runs rolls
itself back and stays a waiting dialog, but its message still ends "(feature 5 kept in
the timeline; edit or delete it)" (Split Body, Silhouette Split, Press Pull on a round;
the timeline of the Silhouette case was checked and nothing was kept, and
`tool_dialog::run` rolls back on every failure, `tool_dialog.rs:2084`). Wording seen in dialogs: "invalid profile:
a face would turn inside out..." for Shell, Offset Face and Press Pull (there is no
profile), "invalid parameter: invalid parameter: 'radii' is a list of..." (doubled
prefix), "degenerate input: the draft angle must be under 80°".

**X8. Keys and Repeat (P3, S).** The keymap (`keymap.rs:130`) has `Q`, `F`, `M`, `I`,
`A`, `Ctrl+B`, `Ctrl+A`, `Del`; there is no `Shift+N` (Display Component Colors),
`Shift+F` (Display Mesh Face Groups; the toggle starts on), and `1` / `3` do nothing in
model mode (sketch scope only). The marking menu's Repeat repeats the last *sketch*
tool only (`marking_menu.rs:194`, `:256`), so there is no "Repeat Fillet". Delete and
Remove share one keymap id (`app_id`, `keymap.rs:427`): both rows show `Del`, and
changing one key changes both.

**X9. Always-enabled entries (P3, S).** `availability_in` (`ui.rs:777`) only checks that
the command exists. Fillet, Shell, Combine and the rest are enabled on an empty design
and open a dialog that waits; the spec greys most of them out without a body (to verify). Tooltips also overpromise: Split
Face says "with a sketch, plane or surface" (planes and lines only), Press Pull says
"extrude a profile by dragging" (a cold Press Pull does not take a profile), Fillet and
Chamfer say "the selected edges" (a face works too).

**X10. Ribbon (P3, S).** Only Press Pull and Fillet are big buttons; Chamfer, Shell,
Combine and Move/Copy are four small icons with no caption (two rows, hover for the name;
picture `ribbon-wide.png`), INSPECT pins Measure big and six analyses as small icons.
At 1 024 px the SELECT panel is cut off ("SELE") behind the ribbon's horizontal scroll.
Icons: Fillet and Chamfer are near-identical at 16 px [subjective]; Delete and Remove
share one icon, Physical Material and Manage Materials one, Change Parameters and
Configurations one, Sensor and Measure one, Window / Freeform / Paint Selection one.

## MODIFY

### Press Pull

- **Reach.** First pinned button, menu row 1, `Q`, spacebar (top hit "Press Pull").
  Always enabled. `press_pull` (`dialogs.rs:5049`): a selected face starts the
  `model.press_pull` tool dialog (an Offset Face), an edge starts Fillet, an active or
  selected sketch starts Extrude; nothing selected opens a waiting dialog with one
  field "Face or Edge" and Distance `1 mm` (`table.rs:487`).
- **Dialog.** Click the top face: title "Offset Face · OffsetFace1", Faces `1 face ×`,
  Distance `1 mm`, a live preview, an arrow handle (`distance:arrow`). Typing `5` gives
  9 000 mm³ (exact); `-15` on the 10 mm slab shows the error in red in the dialog ("invalid
  profile: a face would turn inside out: the change is too large for the faces around it",
  the body left unchanged); `0.2 in` gives 9 048; `abc` says "'abc': unknown parameter `abc`";
  a parameter `w * 2` follows `w`. OK is one undo step (timeline back to `[Box1, Cylinder1,
  Box2, Fillet1]`), valid bodies. Press Pull then an edge becomes "Fillet · Fillet2" with
  the radius knob, but the dialog paints **both** the tool row "Face or Edge `1 edge ×`"
  and the feature row "Edges `1 edge ×`".
- **Effectiveness.** 0.6 ms to start on the bracket (36 ms with three frames).
- **Gaps against the spec.** (a) Cold, a click inside a sketch profile does nothing (no hit,
  no message; `Takes::FaceOrEdge`), where the specified field takes a profile and hands over to
  Extrude: the user must select the sketch first. (b) Press Pull on a fillet round
  (preselected face of the block's 3 mm round) fails: "OffsetFace1 failed: invalid
  profile: the faces around a corner no longer meet"; the spec changes the fillet's size
  (spec 1.1).
- **Fix.** Accept `Item::Profile` in the cold field and start Extrude (S, UI-only);
  drop the duplicate row (S); Press Pull of a blend face edits the blend's radius (M,
  API). Rating **Minor gaps, P2**.

### Fillet

- **Reach.** Second pinned button (big), menu row 2, `F`, spacebar top hit. Always
  enabled (empty design too).
- **Create dialog (cold).** Edges `Select`, Radius `1 mm`, check boxes Two Lengths,
  Tangent Chain (on), Resolve Overlaps, Auto Limit (on), Deform Beyond Limit; Length 2 and
  Flip appear when Two Lengths is ticked (picture `fillet-cold.png`).
- **Edit dialog (after the first pick).** Edges `1 edge ×`, **Fillet Type** (Constant
  Radius / Two Lengths), Radius, **Chord Length** (check box), **Radius Points** (a text
  box, empty), **Transition** (linear), Tangent Chain, Resolve Overlaps, Auto Limit,
  Deform Beyond Limit; a knob handle "Radius 1 mm" (picture `fillet-edge.png`). Chord,
  Radius Points and Transition are shown whatever the type; the spec has one Radius Type
  drop-down (Constant, Chord Length, Variable, Asymmetric) and a table of radius points.
- **Results.** r 1: 5 993.47 (analytic 5 993.56); r 2: 5 973.77 (5 974.25); `0.1 in`:
  5 957.69 (5 958.5); the top face's four edges at r 1 (face preselected): 5 978.53
  (5 978.54 before the small corner overlap); variable `0: 1, 1: 3`: 5 971.94 (about 5 972.1); two lengths work with two
  arrows; `-2` is refused ("the radius must be positive") in the dialog. A radius of 15 on
  a 10 mm face is accepted and valid (4 590 mm³: the round eats the front face). Esc leaves
  the timeline as it was and says "Cancelled". Every body validates.
- **Bug: face clicks pick a hidden edge (P1).** **intended (Janelle, 2026-10-13): not a defect** (X3). With Fillet active, Shift-click on the top
  front edge and the top right edge (2 edges), then a plain click in the middle of the top
  face: the dialog says "Fillet2: 3 edges" and the stored edges are
  `(15,0,10) (30,10,10) (0,10,0)`; the third is the box's **bottom** left edge (volume
  lost 15.2 mm³, not the 21.5 of the top face's four edges). `pick_blend_edges`
  (`pick.rs:62`) widens the edge aperture to 1.75 × and reaches edges *through* faces
  (SEL-44); in an iso view of a prismatic part the three hidden edges of the far corner
  cross the centre of the visible faces, so a click on a face's middle takes one of them.
  The field text gives no hint which edge it took. A preselected face behaves (4 edges).
- **Auto Limit rewrites silently (P2).** Typing `500` replaces the field by `49.892 mm`
  and leaves a 0.058 mm³ sliver; the feature has no message, only metrics
  (`blend_applied_size`). The user is not told the size was limited.
- **Handles.** Knob for constant radius and chord, two arrows for two lengths, **none for a
  variable radius**.
- **Fix.** (The hidden-edge pick stays: intended, see X3.) Prefer a hidden edge only when no face is under the pointer within the normal
  aperture, or only with a modifier; name the picked edge in the status; say when Auto
  Limit changed the value (S). Replace Chord / Radius Points / Transition by a Radius Type
  drop-down that shows only the rows of the type, a small points table for Variable (M,
  UI-only). Missing against the spec: Rule Fillet, Full Round, selection sets (+ / ×), G2
  continuity, Tangency Weight, Corner Type (Setback). Rating **Major gaps, P1**.

### Chamfer

- **Reach.** Pinned small button, menu row 3, no key, spacebar top hit. Always enabled.
- **Create dialog.** Edges `Select`, Distance `1 mm`, Tangent Chain, Resolve Overlaps, Auto
  Limit. The **Type cannot be chosen before an edge is picked**.
- **Edit dialog.** Chamfer Type (`equal_distance`, `two_distances`, `distance_angle`, raw
  strings), Distance, **Distance 2 and Angle always shown** (even for Equal Distance), Flip,
  Tangent Chain, Resolve Overlaps, Auto Limit.
- **Results.** Equal 2: 5 940 (exact); two distances 3 / 1: 5 955 (exact); distance 3 and 30°:
  5 922.06 (analytic 5 922.06). One arrow (equal), two arrows (two distances), one arrow
  for distance and angle: **no angle handle**. Same hidden-edge pick as Fillet (**intended (Janelle, 2026-10-13): not a defect**).
- **Fix.** Type drop-down in the create dialog, the spec's names, show only the rows of the
  type, an angle handle (S-M, UI-only plus `handles.rs`). Missing: Miter and Blend corners,
  selection sets. Rating **Minor gaps, P2**.

### Shell

- **Reach.** Pinned small button, menu row 4, no key. Always enabled.
- **Dialog.** Cold: Faces `Select`, Body `Select`, Inside Thickness `1 mm`. After a face:
  Faces `1 face ×`, Body `Select`, Inside Thickness, Direction (inside / outside); a
  thickness arrow handle. A selected body goes into Body and makes a closed hollow.
- **Results.** Top open, 2 mm: 2 672 (exact); body only, 1 mm: 1 968 (exact); outside
  closed: 2 448. Thickness 12 on a 10 mm slab: error in the dialog ("invalid profile: a face
  would turn inside out...").
- **Gaps.** Direction is not in the create dialog; no Both, no Outside Thickness, no Rounded
  Offset type, no Tangent Chain; the Faces and Body rows are both shown (the spec: one
  selection). Rating **Minor gaps, P2**; fix S-M.

### Draft

- **Reach.** Menu row 5 only (not pinned), no key. Always enabled.
- **Dialog.** Cold: Faces, Angle `3 deg` only. After the first face: Angle, **Pull Direction**
  (`XY` drop-down and a Select button), Flip Pull Direction; an angle arc handle.
- **Results.** Front face 5°: lost 131.233 mm³ (exact for the hinge at the bottom); -5° gains
  it; the cylinder's side becomes a cone (826.8 mm³); 95° says "degenerate input: the draft
  angle must be under 80°".
- **Gaps.** Pull Direction is not in the create dialog; no Draft Sides (One / Two /
  Symmetric), Parting Line, Tangent Chain, pull-direction arrow. Rating **Minor gaps, P2**.

### Scale

- **Reach.** Menu (after Draft), no key.
- **Dialog.** Entities `Body1 ×`, Scale Factor, **Point as a text box** (`15mm, 10mm, 5mm`);
  no handle (`feature.handles` empty). Factor 2: 48 000 (exact); `300/230` works; `0` and `-1`
  say "the scale factor must be positive". Reopened from the timeline the Entities row is
  gone (X2).
- **Gaps.** Point cannot be picked, no Non Uniform (X / Y / Z factors), no scale handle.
  Rating **Major gaps, P2**; fix: point pick and Scale Type (M), selectors on edit (S).

### Combine

- **Reach.** Pinned small button, menu, no key.
- **Dialog.** Cold: Target Body `Select`, Tool Bodies `Select`, **Operation: a text box
  holding `join`**, Keep Tools. Two bodies preselected: Target `Body1`, Tools `Body4`
  (the first selected is the target). Choosing join / cut / intersect from the drop-down:
  7 500 / 5 500 / 500 mm³ (exact), valid.
- **Bug: duplicate rows (P2).** After the first edit (choosing Cut or Intersect) the dialog
  shows the selection rows *and* the Target Body combo and the Tool Bodies check-box list
  (picture `combine-dialog-2.png`), because `FeatureEdit` rebuilds its fields without hiding
  the ones the tool run stands for (`dialogs.rs:1122`). The Keep tools label changes case
  (`Keep Tools` cold, `Keep tools` after).
- **Silent removal (P2).** Intersect of two bodies that do not meet makes the target
  disappear with status OK; the message "Body1 was removed entirely" is in the feature
  result but the dialog only paints messages of failed or warned features. The spec fails.
- **Gaps.** New Component, Objects To Cut. Rating **Minor gaps, P2**; fix S.

### Offset Face

- **Reach.** Menu, no key. Dialog: Faces, Distance `1 mm`, an arrow handle. Right
  face +5: 7 000 (exact); -31 on 30 mm: the usual "invalid profile" error; valid bodies.
- **Gaps.** None that matter (the spec has no more fields). Rating **OK**, P3 for the
  message wording (X7).

### Replace Face

- **Reach.** Menu. Dialog: Source Faces, Target Face; no handle.
- **Flow.** Select the source, then click the **Target Face row** (a multi-face field does not
  advance, as specified); a click on another body's face before that is refused "source
  faces of one body at a time (click the held ones away first)", which does not say that
  the target field must be activated. Top onto the cylinder's top: 7 200 (exact); onto a
  plane at z 6: 3 600 (exact). The target is labelled `face` (lower case); the edit dialog
  says "No editable parameters".
- **Gaps.** No Tangent Chain. Rating **Minor gaps, P2**; fix S (advance to Target, better
  message).

### Split Face and Split Body

- **Reach.** Menu, no key. Cold: Faces to Split + Splitting Tool, Body to
  Split + Splitting Tool (the body field advances to the tool by itself, the face field
  does not).
- **Create dialog.** No values at all (no Offset, no Angle: being fixed elsewhere). After
  the run the edit dialog has Offset `0 mm` and, for Split Face, **Angle `0 deg` even when
  the tool is a plane** (`face_edit_fields`, `dialogs.rs:588` tests for `GeomRef::Plane` and
  `Face` but a construction plane is `GeomRef::Construction`). No handles.
- **Results.** Split Face by a plane at x 15: the box gains one face (6 to 7), volume
  unchanged. Split Body by the same plane: 4 bodies, the plate half 3 000 (exact). A plane at
  the body's boundary: "SplitBody1 failed: degenerate input: the plane does not cut the body
  (feature 5 kept in the timeline; edit or delete it)" in a waiting dialog (X7).
- **Gaps.** Sketch and surface tools, Split Type (Along Vector, Closest Point), Extend
  Splitting Tool, `body:` of Split Face (the dialog requires faces); the tooltip of Split Face
  promises a sketch or surface. The Split Body edit dialog cannot change the body or the
  tool (X2). Rating **Major gaps, P2** each; fix M.

### Silhouette Split

- **Reach.** Menu, no key.
- **Dialog.** Cold: Faces, Body. **No view direction field.** `hidden_args`
  (`table.rs:1112`) takes the camera's dominant axis: the iso camera (forward
  `(-0.62, 0.62, -0.49)`) gives `Y`. The sphere of the test (axis Z) then fails: "unsupported:
  the view direction is square to the sphere's axis, so the outline would run through its
  poles; view it along another direction", and the dialog stays a waiting dialog **with no
  field to change the direction**: the only way out is to orbit the camera and click
  again (from the Top view the same sphere splits into 2 faces). Once a feature exists the
  edit dialog has "View Direction" `X / Y / Z` only (the command also takes an edge or a
  plane normal). A standing cylinder in the iso view splits to 5 faces.
- **Gaps.** No Operation (Split Faces Only / Split Shelled Body / Split Solid Body), no
  direction pick. Rating **Major gaps, P1**; fix: a View Direction field (axis drop-down,
  Select an edge or plane) in the create dialog (S-M, UI-only), keep the failed feature
  editable.

### Deform: Bend, Twist, Taper, Shear

- **Reach.** MODIFY ▸ Deform submenu, no key; spacebar goes to a raw form (X4).
- **Dialog.** Cold: Objects. After a body: Angle (45 / 45 / End scale 0.5 / 20) and Length
  (`10.000000`, the body's extent as a raw number). The command's `axis`, `origin` and
  `direction` have **no field** (UI-only gap, always along Z); no handles.
- Rating **Major gaps, P2**; fix: axis and direction fields (S), angle handle (M).

### Deform: Lattice

- Cold: Objects. After a body: Lattice1 with **"No editable parameters"**
  (`dialogs.rs:275`), a cage drawn in the viewport while the dialog is open
  (`deform_view.rs:11`, drawing only), `feature.handles` empty. There is no way to move a
  control point, to set the divisions or the margin, although `model.lattice` takes
  `divisions`, `margin`, `moves` and `model.lattice_move` exists. The result is a feature
  that changes nothing. Rating **Broken or unusable, P1**. Fix: control-point picking and a
  triad / drag for the picked point, divisions and margin fields (M-L, UI-only).

### Move/Copy

- **Reach.** Pinned small button, menu, `M` (starts the dialog with a selected body).
- **Dialog.** Cold: Objects only. After a body: Translation (`0mm, 0mm, 0mm` as a text
  box), Rotation (about the axis), Axis Point, Axis Direction, Create Copy; a triad of X,
  Y, Z arrows and a ring (`feature.handles`). Typing `10, 0, 5` moves the box exactly;
  `10 mm, 0, 5` and a parameter name are accepted (an unknown one says "unknown parameter
  `t`"); Rotation 90 about Z is exact; Create Copy adds a copy (3 to 4 bodies, through
  the box, not the label, X6). 0.3 ms to start.
- **Gaps.** No Move Object (faces, components), no Move Type (Translate, Rotate with a
  picked axis, Point to Point, Point to Position), the axis and pivot are numbers, no Set
  Pivot, no planar squares or value boxes on the triad, no Capture Position. Editing cannot
  change the bodies (X2). Rating **Major gaps, P2**; fix: Move Type and picked axes
  (M-L, UI-only for the axis pick).

### Align

- **Reach.** Menu. Dialog: From, To (cold: From advances to To); the result is a
  Flip box. Face onto face turns the cylinder over onto the plate's top plane (valid bodies); no handle.
- **Gaps.** No Angle (+90°) button, no coordinate systems or circles in the picker, and the
  **edit dialog has only Flip** (no From or To). Rating **Major gaps, P2**; fix S-M.

### Delete and Remove

- **Reach.** Menu; `Del` runs Delete; both rows show `Del` (X8). Both open a
  waiting dialog that runs on OK and is one undo step (timeline `... Remove Body1`, one undo
  restores).
- **Delete bug (P2).** A click on the top face puts `Body1` in the field (on the SOLID tab a
  click takes the body, `resolve`, `tool_dialog.rs:1252`) and OK **removes the whole body**; with the same face
  selected beforehand the `Del` key refuses ("Delete Face on a solid (Body1) would remove
  the face and heal the body, which DeuteriumCAD cannot do yet..."). The specified Delete of a face
  heals it. Fix: refuse faces of solids in the dialog too, with the same message (S).
  Rating Delete **Minor gaps, P2**, Remove **OK**.

### Physical Material, Appearance, Manage Materials

- **Reach.** Menu; `A` is Appearance. Each opens a library window with a Bodies
  field (preselection goes in, a click adds), Search, entries applied on click, one undo step.
- **Gaps.** Bodies only (no faces or components for Appearance), no editor for an
  appearance or a material, no textures; **Manage Materials opens the Physical Material
  window** (`ui_design.rs:750`): there is no way to create, edit or duplicate a material
  from the UI although `material.define` exists (UI-only). The windows open at the top left
  over the ribbon (X5). Ratings **Minor gaps P3** (Physical Material), **Major gaps P2**
  (Appearance, Manage Materials).

### Change Parameters, Configurations, Compute All

- Change Parameters opens the Parameters window (user parameters with Add, a model
  parameters list); Configurations a window; both at the top left over the ribbon. Gaps
  against the spec are in `audit-solid-modify.md`. Compute All runs at once: "Compute All: 4
  features recomputed in 13.46 ms". Ratings **Minor gaps P3**, **OK**, **OK**.

## INSPECT

- **Measure** (`I`, pinned big). The window opens at the top right with Precision, Clear
  Selection, Selection 1 and 2 (an × each), Distance, Angle, Delta X / Y / Z, and per
  selection Area, Loop Length, Radius, Diameter, Center. Top face to front face: Distance 0,
  Angle 90°, areas 600 and 300 mm² (exact); the cylinder's top to the box's top: 15.133 mm
  (analytic 15.133). The third pick starts a new measurement; the selection of the model is
  left alone. Missing: Selection Filter, Secondary Units, Show Snap Points, the XYZ Delta
  choice (the three deltas are always shown). **Minor gaps, P3.**
- **Interference** (pinned small). Cold it opens a waiting dialog with Objects (none: every
  visible body) and Include Coincident Faces; OK runs it; the results window lists a group
  with `1:0 / 5:0` and `500.000 mm³` (analytic 500): **raw body ids, not names**
  (`analysis_ui.rs:774`). No Show All highlight or Remove Volume. **Minor gaps, P2**; S for
  names.
- **Analyses** (Section, Zebra, Draft, Curvature Map, Center of Mass, Comb, Isocurve,
  Environment Map, Accessibility, Minimum Radius). Each opens a live dialog at once; cold it
  applies to every visible body (8 to 41 ms on the small scene), with a body selected it
  uses that body; Curvature Comb with nothing selected waits for edges, with a body
  selected it says "left out 1 body (takes edges)". Gaps (all UI-only; the commands have
  them):
  - **Section Analysis**: Cut Plane is three buttons XY / XZ / YZ plus Distance, Flip, Show
    Hatch (`analysis_ui.rs:529`); `inspect.section` takes `origin`, `normal`, `offset`, so a
    face, a construction plane or a tilt cannot be set from the dialog; no Section Color.
    **Major gaps, P2.**
  - **Draft Analysis and Accessibility**: Direction is `+Z -Z +X +Y` only (no `-X`, `-Y`, no
    pick of an edge, axis or face, as the spec has). **Minor gaps, P2.**
  - **Environment Map**: only a Bodies row (painted twice); no environment list, Rotate or
    Mirror finish. **Major gaps, P2.**
  - **Zebra**: no High Quality (OK). **Curvature Map**: no Smooth / Bands, no High Quality.
    **Isocurve**: no Curvature Combs, Density, Scale. **Minimum Radius**: no Maximum Tool
    Radius, no Sharp Curves. **Center of Mass**: Bodies painted twice.
- **Feature Statistics** (window with Feature, ms, Status, slowest first; top left over the
  ribbon), **Sensor** (Quantity is a text box holding `mass`; same icon as Measure),
  **Display Component Colors** and **Display Mesh Face Groups** (toggles; status line; no
  keys; the face-group toggle is already on).

## SELECT

- **Pinned** is only Invert Selection (small); Window, Freeform and Paint Selection, Selection
  Priority and Selection Filters are in the ▾ menu. The active mode is marked in the menu
  (blue bar on Freeform in `menu-select.png`) but nowhere else; the three modes share one
  icon.
- **Window / Freeform / Paint**: a left-to-right window around the box selected 1 body,
  right-to-left into it 2; a paint drag across the box and cylinder 2 bodies; the status bar
  says what was taken ("Window selection: 1 body; selected: 1 body"). The code comment says
  a crossing window is dashed (`model_select.rs:975`) but both directions are drawn with the
  same solid stroke [read from code, not seen on the GPU]. No `1` / `3` keys in model mode,
  no Select Through, no Select Other.
- **Selection Priority** (radio window: Default, Body, Face, Edge): Body priority on a click
  in the face gave 1 body. No Component. **Selection Filters** (Bodies, Faces, Edges +
  Select All Kinds): with Faces off a click on a face took the body. Both windows open at
  the top left (X5) and cannot be found by the spacebar (X4).
- **Invert Selection** with Body1 selected gave Body2 and Body3 (the selection summary
  "2 bodies"); `Ctrl+A` 3 bodies. **OK.**

## Fix first

1. **Lattice is unusable** (P1, M-L, UI-only): no control-point picking, no divisions or
   margin, so the feature is a no-op with a drawn cage.
2. ~~**Fillet and Chamfer face clicks take hidden edges**~~ **intended (Janelle, 2026-10-13): not a defect** (X3). (P1, S): `pick_blend_edges` through
   faces; a click inside a face of a box in the iso view adds a far-corner edge, silently.
3. **Silhouette Split's direction is hidden and unreachable after a failure** (P1, S-M,
   UI-only): add the View Direction field to the create dialog; fix the false "kept in the
   timeline" text (X7).
4. **Edit dialogs of Move, Scale, Align, Split Body and Deform cannot re-pick what they act
   on** (P1/P2, M, UI-only; X2): add selection rows for Transform features.
5. **Create and edit dialogs disagree** (P2, M, UI-only; X1): build the waiting dialog from
   the feature's field list (Chamfer Type, Shell Direction, Draft Pull Direction, Scale Point,
   Move values, drop-downs instead of text for Combine's Operation).
6. **Spacebar search** (P2, S, UI-only; X4): list the selection modes, Priority, Filters,
   component colours and face groups; route "Bend / Twist / Taper / Shear" to the Deform
   dialogs and Material assign to the windows, not to raw forms.
7. **Combine**: duplicate Target / Tool rows after the first edit, free-text Operation, silent
   disappearance on a non-overlapping Intersect (P2, S).
8. **Dialog relevance and missing options that the commands already support** (P2, S-M,
   UI-only): Fillet's one Radius Type with a points table; Chamfer shows only the rows of
   its type; Deform axis and direction; Section's face / plane / tilt; Draft Analysis and
   Accessibility directions with `-X`, `-Y` and a pick.
9. **Delete's dialog removes a whole body for a clicked face** (P2, S): refuse as the `Del`
   key does.
10. **Press Pull cold with a profile; Press Pull on a fillet round** (P2, S and M).
11. **Auto Limit rewrites the typed value silently** (P2, S): say that the size was limited;
    the 500 mm case leaves a 0.058 mm³ sliver.
12. Polish (P3, S): tool windows open over the ribbon (X5), check-box labels (X6), error
    wording and the "kept in the timeline" text (X7), `Shift+N` / `Shift+F` / Repeat (X8),
    greyed entries and tooltips (X9), icons and captions (X10), Interference's body names,
    Delete and Remove sharing a key id.

## What was checked and found fine

Every entry starts a dialog or window with the right title from the ribbon, the menu, its
key where it has one, and the spacebar (Press Pull, Fillet, Chamfer, Shell, Draft, Scale,
Combine, Offset Face, Replace Face, Split Face, Split Body, Silhouette Split, Move/Copy,
Align, Delete, Remove, Measure and the analyses). A preselection goes into the first field
that takes it (face into Faces, edge into Edges, two bodies into Target and Tool, a body
into Shell's Body); OK is one undo step and Cancel or Esc leave the timeline unchanged
("Cancelled"). Values accept numbers, units (`0.2 in`), expressions (`300/230`) and
parameters (`w * 2` follows `w = 4 mm` and then `w = 1 mm`); bad values name the problem
in the dialog. Handles exist for Press Pull / Offset Face, Fillet (not variable), Chamfer
(not the angle), Shell, Draft, Move/Copy. Starting any tool on the 80 × 50 bracket took 0.3
to 72 ms (Shell the slowest; 13 to 105 ms with three frames). Timeline, Undo and Cancel
behaved in every probe; every body validated.
