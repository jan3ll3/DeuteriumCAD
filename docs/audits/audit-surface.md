# Audit: SURFACE tab

Scope: checklist section 3 (`feature-checklist.md`, "Design workspace —
Surface tab"), the SURFACE > CREATE and SURFACE > MODIFY menus
(`cad-app/src/ui_design.rs`), the `surface.*` commands
(`cad-api/src/commands/surface.rs`, `surface_edit.rs`), their evaluators
(`cad-doc/src/regen.rs` `eval_surface`, `regen/construct.rs`
`eval_surface_edit`), the kernel (`cad-model/src/surface.rs`,
`surface_edit.rs`, the surface halves of `extrude.rs`, `revolve.rs`,
`sweep.rs`, `pipe.rs`), and the evaluation and tessellation of surface
bodies (`cad-geom` NURBS and pcurves, `cad-brep/src/tess.rs`). Behaviour
spec: [`behaviour/surface.md`](../behaviour/surface.md).

## How each entry was exercised

- **API**: `cad-api/src/tests/surface_audit.rs` (with `surfaces.rs` and
  `surface_edits.rs`): valid and invalid input, expressions with units
  (in, cm, deg), the empty document, one undo step per command (undo and
  redo), and a surface model edited upstream through a parameter, saved to
  `.cadt`, reopened, rolled back to before a feature, undone and redone.
  Every resulting body is validated (`body.info` `validation_issues`) and
  areas and volumes are compared with analytic values.
- **MCP**: `cad-mcp/tests/surface_tools.rs`: every surface tool listed
  with its title, its `[Surface]` description and a schema whose required
  keys exist and whose properties are described; a model built through
  `call_tool` with the arguments an agent sends; errors come back as
  `isError` with the reason.
- **UI**: `cad-app/src/surface_audit_tests.rs`, headless (the real
  `CadApp`, no window): every SURFACE entry with the selection it needs
  opens its feature dialog with the expected fields, the feature works and
  leaves valid bodies, the dialog is on screen, Cancel restores the bodies
  exactly, OK then one undo removes it and redo brings it back; without the
  selection the status line says what to select and nothing changes; every
  dialog field edits its feature; the tab layout follows the spec; the
  browser marks surface bodies. The generic DESIGN ribbon audit
  (`design_audit_tests.rs`) still covers the entries the tab shares with
  SOLID.
- **Kernel**: `cad-model/src/surface_audit_tests.rs` (with
  `surface_tests.rs`, `surface_edit/tests.rs`): larger models (a 200-face
  stitch, a 198-gon prism round trip, 50-curve and 50-face trims, a
  freeform thicken, revolved splines), analytic areas and volumes,
  `validate(&body).is_empty()`, pcurves checked against their edges.
- **Perf**: `#[ignore]` timing runs print the numbers below:
  `cargo test -p cad-model surface_audit_timings -- --ignored --nocapture`,
  `cargo test -p cad-api surface_command_timings -- --ignored --nocapture`,
  `cargo test -p cad-app surface_ui_timings -- --ignored --nocapture`.
  Test builds are optimised; the machine (16 cores) was shared with other
  builds, so single numbers vary by up to about 2×; each is the best of
  three runs.

## Audit table

API, MCP, UI: `ok` = exercised and correct after the fixes below; `fixed`
= a bug was found and fixed (see Fixes); `n/a` = no such entry. Perf: the
command through `cad_api::execute` with its regeneration, on the model of
`surface_command_timings` (a 50-sided tube, a 33-point spline sheet,
sections and paths).

| Operation / entry | API | MCP | UI | docs | perf (ms) | notes |
|---|---|---|---|---|---|---|
| CREATE > Extrude (`surface.extrude`) | ok | ok | ok | row added | 0.5 | a body per chain; units; symmetric; refuses zero, angles, unknown parameters and ids that are not sketches |
| CREATE > Revolve (`surface.revolve`) | fixed | ok | ok | row added | 4.4 (was 1615) | a spline profile took seconds (pcurves fitted by projection); now exact iso pcurves |
| CREATE > Sweep (`surface.sweep`) | ok | fixed | ok | row added | 0.9 | the `path` schema refused sketch ids |
| CREATE > Loft (`surface.loft`) | fixed | fixed | ok | row added | 0.2 | the `sections` schema refused sketch ids; a missing sketch id left a failed feature |
| CREATE > Ruled (`surface.ruled`) | ok | fixed | ok | row added | 3.4 (50 edges) | the `direction` schema refused reference objects (now run with `{"edge": …}` through execute and MCP) |
| CREATE > Patch (`surface.patch`) | ok | ok | ok | row added, tip fixed | 0.2 | planar profiles only (spec) |
| CREATE > Offset (`surface.offset`) | ok | ok | ok | row added | 0.7 (50 faces), 2.7 (spline sheet) | |
| CREATE > Fill (`surface.fill`) | fixed | ok | ok | row added | 2.6 (100-gon tube) | panicked on round holes; refused curves drawn head to head; capped a flat sheet's own outline |
| CREATE > Thicken (`surface.thicken`) | fixed | ok | fixed | row added | 5.6 (was 2512) | a body named twice thickened twice; splines on planes fitted for a second; volume check tessellated the solid; closed freeform tubes refused ("sharp edges") |
| `surface.pipe` (palette and MCP; not on the tab) | ok | fixed | n/a | row added | 1.3 | the `path` schema refused sketch ids |
| MODIFY > Trim (`surface.trim`) | ok | fixed | ok | row added, tip fixed | 13.9 (50 faces, plane) | the `plane` schema refused `{"face": …}` (now run with one through execute and MCP); trim by curves or surfaces not available (open) |
| MODIFY > Extend (`surface.extend`) | ok | ok | ok | row added | 1.2 (10 edges) | ruled, not natural (spec) |
| MODIFY > Stitch (`surface.stitch`) | fixed | ok | ok | row added | 1.0 (50 bodies) | panicked on full-circle edges; a body named twice was stitched to itself |
| MODIFY > Unstitch (`surface.unstitch`) | fixed | ok | ok | row added | 0.4 | took the first selected body only; now every selected body (or `bodies`), one undo step |
| MODIFY > Reverse Normal (`surface.reverse_normal`) | fixed | ok | ok | row added | 0.1 | a body named twice flipped back |
| MODIFY > Untrim (`surface.untrim`) | fixed | ok | fixed | row added, tip fixed | 0.1 | with a face selected, `body` was ignored and it failed |
| Feature dialogs (all of the above) | n/a | n/a | fixed | user guide | | OK did not make the feature and its edits one undo step; a dialog replaced by another tool was never confirmed |
| `feature.edit` of surface features | fixed | ok | n/a | commands.md | | ids that are not sketches, and bodies not live before the feature, left failed features |
| Shared MODIFY entries on surfaces (Press Pull, Fillet, Chamfer, Offset Face, Draft) | fixed | fixed | fixed | commands.md rows | | open edges and surface faces left failed features; the commands refuse them with the reason (GUI and MCP alike) |
| Shared CREATE/MODIFY entries on surfaces (New Component, Create Sketch, Create Form, Base Feature, Derive, Boundary Fill, patterns, Mirror, Scale, Combine, Replace/Split Face, Split Body, Silhouette Split, Deform, Move/Copy, Align, Delete, Remove, materials, parameters, configurations, Compute All) | n/a | n/a | ok | | | each responds on a sheet, a face and an open edge; Boundary Fill with one sheet opens with its reason |
| Save to `.cadt` and reopen | ok | n/a | n/a | | | one feature of every SURFACE kind (every trim tool, ruled type) regenerates to the same bodies |
| SURFACE tab layout | n/a | n/a | fixed | spec | 1.7 per frame | pinned tools differed from the spec; a doubled separator in MODIFY |
| Surface bodies in the browser | n/a | n/a | fixed | spec, checklist | | no surface icon |
| Tessellation of surface bodies | n/a | n/a | ok | | 16 (was 48) | a freeform face (8 × 33 spline loft), default tolerance |
| Spacebar search | ok | n/a | ok | | | every surface command listed with bodies in the model, found by its tool name |

## Checklist lines

| Line | Before | After |
|---|---|---|
| Surface bodies as first-class objects | `[~]`, browser icon `[ ]` | `[~]`, browser icon `[x]`, back-face tint `[ ]` |
| Create (Patch, Extrude, Revolve, Sweep, Loft, Ruled, Offset, Thicken, …) | `[~]`; Loft, Thicken, Sweep `[x]` | `[~]`; Loft, Thicken, Sweep `[~]` with what is missing (the spec says PARTIAL) |
| Modify (Trim, Extend, Stitch, Unstitch, Untrim, Reverse Normal, …) | `[~]`; Untrim `[x]` | `[~]`; Untrim `[~]` (inner loops only) |
| Surface-based solids | `[~]` | unchanged |
| B.6 Surfacing extras | `[ ]` | `[~]`: Knit with gap control `[x]` (`surface.stitch`), Untrim / Delete Hole and Fill Surface `[~]`, Replace Face `[x]` on solids |
| Status summary | 91 / 52 / 192 (stale) | regenerated from the boxes: 120 / 121 / 106 (with main's FORM, sketch and SOLID > MODIFY audits merged) |

## Performance

Kernel, best of three (`surface_audit_timings`), the code of `main` and of
this branch timed back to back under the same load; the last column is
this branch on a quieter moment:

| Operation | main (ms) | branch (ms) | quiet (ms) | What changed |
|---|---|---|---|---|
| stitch 200 plates (10 × 20 grid) | 2.7 | 2.8 | 1.8 | (pcurve refits dominate) |
| stitch 2000 plates (40 × 50 grid) | 50 | 35 | 27 | candidate edges from a grid of chord midpoints |
| stitch the 200 faces of a 198-gon prism into a solid | 10.9 | 6.0 | 3.9 | same |
| trim a 50-curve sheet with a plane | 3.2 | 1.5 | 1.5 | |
| trim a 50-face sheet with a solid / a plane | 16 / 11 | 10.6 / 10.1 | 3.5 / 3.2 | (boolean imprint; unchanged) |
| tessellate a 200-face flat sheet | 4.5 | 3.1 | 0.4 | |
| tessellate a freeform face (8 × 33 spline loft), default | 72 | 19.5 | 9.0 | allocation-free NURBS evaluation, row-by-row grid classification, parallel grid evaluation |
| the same, fine tolerance | 383 | 73 | 41 | same |
| thicken the freeform sheet | 144 | 11.7 | 6.8 | no full tessellation for the volume sign |
| tessellate the thickened freeform | 114 | 28 | 16 | as tessellation |
| offset the freeform sheet / the extruded spline | 10.5 / 15.7 | 3.5 / 2.1 | 2.1 / 1.5 | NURBS evaluation, exact planar pcurves |
| thicken an extruded 33-point spline | 1257 | 4.2 | 3.0 | exact pcurves of planar B-splines |
| revolve a 33-point spline 270° | 10971 | 2.4 | 1.7 | exact iso-line pcurves on the revolved B-spline |
| offset a 200-face prism | 6.1 | 6.0 | 3.6 | |
| ruled strips on 60 edges / extend 20 edges / fill a 100-gon tube | 4.6 / 2.2 / 4.5 | 2.7 / 1.7 / 3.7 | 1.7 / 1.2 / 2.0 | |

Desktop, headless (`surface_ui_timings`), before → after: the frame that
shows a loft through 8 splines of 33 points (its viewport tessellation)
191 → 39 ms; Thicken from the ribbon (thicken, dialog, tessellation in
one frame) 354 → 54 ms; a frame with the freeform on screen 2.8 → 2.0 ms;
a frame on the SURFACE tab 2.0 → 1.7 ms.

Parallelism and GPU:

- Tessellation already ran faces in parallel; a single large freeform face
  was sequential. Its interior grid is now classified row by row in
  parallel and its points and normals evaluated in parallel, collected in
  order, so the mesh is the same for any thread count (tests compare the
  classification point by point and the NURBS values bit for bit).
- Stitch stays sequential: its merges change the body as they go and
  their order fixes the result; the grid makes the candidate search
  linear instead.
- Offset and thicken work per face but are no longer slow; left serial.
  Tried after review: rayon over the faces' offset surfaces and over the
  rows and curves of the B-spline offset fit (bit for bit the same on one
  thread). Timed against the serial code three times back to back on the
  shared machine, it gained nothing on the freeform sheet (offset
  2.1 / 2.4 / 3.7 → 3.2 / 2.6 / 2.9 ms, thicken 6.7 / 10.7 / 11.4 →
  6.9 / 8.3 / 11.2 ms) and slowed the 200-face prism (3.3 / 4.1 / 5.6 →
  6.0 / 5.6 / 6.2 ms): a 65 × 65 grid and 200 planar faces are too little
  work per task. Not kept.
- The checks added after review cost little: Fillet refused on 50 open
  edges 0.02 ms, Offset Face refused on 50 faces 0.04 ms, a `feature.edit`
  of a 50-edge ruled surface checked and regenerated 0.5 ms; Unstitch of
  two bodies (50 + 1 faces) 0.36 ms.
- No GPU compute: the costs were algorithmic (projection fits, a dense
  volume check, allocation in the inner loop) and branchy CPU work; the
  viewport already draws on the GPU.

## Fixes

1. Stitch panicked ("stale arena handle") when two edges were full circles
   (one vertex at both ends): stitching an unstitched cylinder, or Fill on
   a sheet with a round hole. Regression: `stitch_and_fill_across_full_circle_edges`.
2. Fill sampled each edge of an opening in its own direction; two curves
   drawn from the same point folded the polygon and the opening read as
   not flat. Regression: `fill_caps_an_opening_of_curves_that_run_against_each_other`.
3. Fill capped the outline of a flat sheet with a second face on the
   sheet (a holed plate became a 120 mm² zero-volume "solid"). Regression:
   `extend_and_ruled_around_a_holed_plate`, `stitch_and_fill_across_full_circle_edges`.
4. A body named twice in Stitch (stitched to its own copy), Thicken (two
   solids) or Reverse Normal (flipped back) counted twice; the command and
   the evaluator now dedupe and the kernel refuses a self-stitch.
   Regressions: `stitch_refuses_the_same_body_twice`,
   `offset_thicken_stitch_and_reverse_take_units_and_refuse_bad_input`.
5. `surface.untrim` with `body` failed with "select faces first" whenever
   a face was selected, so Untrim on the tab failed with a face of the
   sheet selected. Regressions: `untrim_takes_the_body_even_with_a_face_selected`,
   `untrim_from_the_ribbon_with_a_face_of_the_sheet_selected`.
6. Ids that are not sketches or bodies left failed features in the
   timeline; they are refused by the command. Regression:
   `create_commands_take_units_and_refuse_bad_input`.
7. MCP schemas contradicted the descriptions: `sections` and `path`
   allowed objects only (an agent's sketch id was invalid), `plane` and
   `direction` strings only. Regression: `every_surface_tool_is_listed_with_a_usable_schema`.
8. Revolve of a spline took seconds and Thicken of an extruded spline over
   a second (pcurves fitted by projection to 1e-5 mm). Regressions:
   `a_revolved_spline_has_exact_iso_pcurves_and_pappus_area` (every pcurve
   on the revolved B-spline must be an iso-line, as written down; a
   projection fit is not: a structural guard instead of a clock), the
   timing runs.
9. OK in a feature dialog left the feature and each edit as separate undo
   steps. Regression: `ok_makes_a_surface_feature_and_its_dialog_edits_one_undo_step`.
10. The SURFACE tab's pinned tools differed from the spec and MODIFY had a
    doubled separator; Trim, Untrim and Patch tooltips described tools
    DeuteriumCAD does not have. Regression: `the_surface_tab_layout_follows_the_spec`.
11. Surface bodies had no browser icon. Regression: `the_browser_marks_surface_bodies`.
12. Thicken and Offset of a closed freeform tube (a loft between circles,
    a swept circle) failed with "sharp edges": the tube's sides meet at its
    seam at a slight crease (0.36° for a loft of two circles), so the two
    sides offset apart. Both sides of a closed face now offset along the
    mean normal, and a fitted offset edge is matched within its own
    tolerance. Regressions: `a_closed_freeform_tube_thickens`,
    `every_surface_feature_kind_survives_save_and_reopen`.
13. Fillet, Chamfer and Press Pull on an open edge of a surface, and Offset
    Face, Draft and Press Pull on a surface's face, left failed features in
    the timeline. The commands refuse them with the reason (first in the
    desktop only; after review in `model.fillet`, `model.chamfer`,
    `model.offset_face`, `model.draft` and through them `model.press_pull`,
    so agents get the same, and `feature.edit` refuses moving such a
    feature onto them); the status bar shows the command's reason. Press
    Pull or Extrude with nothing to extrude took the last sketch even when
    it had no profile (a failed extrude); it takes the last sketch with a
    profile, as its comment said. Regressions:
    `shared_entries_respond_on_surface_bodies`,
    `shared_tools_on_a_surface_say_why_in_the_status_bar`,
    `shared_solid_tools_refuse_open_edges_and_surface_faces`,
    `surface_tool_errors_come_back_as_tool_errors`.
14. `feature.edit` of a surface feature took any id (a loft section, a
    patch sketch or a path that is no sketch, ruled edges or a trim tool of
    a body that does not exist) and left the feature failed. Refused now,
    before anything changes; a body consumed by a later feature is still
    accepted. Regression: `feature_edit_refuses_ids_a_surface_feature_cannot_use`.
15. A feature dialog replaced by another tool (the user starts Offset with
    Thicken open) was dropped unconfirmed: its feature and each edit stayed
    separate undo steps. The open dialog is confirmed first, as OK.
    Regression: `another_tool_confirms_the_open_dialog_as_one_undo_step`.
16. Unstitch took only the first selected body. Every selected body (or
    `bodies`) now, one feature each, one undo step. Regression:
    `unstitch_takes_several_bodies_in_one_step`.
17. A loft section list typed in a command form as "3, x" lost the "x"
    silently (two sections lofted where three were meant); the token goes
    to the command, which names it. Regression:
    `a_mistyped_section_list_is_reported_not_shortened`.
18. The `geometry` arguments (`surface.trim` `plane`, `surface.ruled`
    `direction` and the construction commands' inputs) had an empty MCP
    schema; they name their types and list the accepted forms.
    Regression: `every_surface_tool_is_listed_with_a_usable_schema`.

## Remaining issues

- Trim by sketch curves or by surfaces, and picking the pieces to remove,
  are not available (only a plane, a planar face or a solid, keeping a
  side by flag). The "trim with 50 curves" target is measured as a sheet
  of 50 boundary curves and one of 50 faces.
- Extend has no natural (curvature-continuous) mode: strips are ruled.
- Patch fills planar sketch profiles only (no edge boundaries, continuity
  or interior rails); Fill closes planar openings only.
- Loft has no rails, centerline, point sections or end conditions; Sweep
  no guide rails; Thicken refuses faces that meet at sharp edges and has
  no Join; Untrim drops inner loops only; Unstitch takes whole bodies, not
  selected faces.
- Boundary Fill with one surface body as its only tool opens its dialog on
  a feature that fails ("encloses nothing") instead of refusing up front;
  the dialog shows the reason and Cancel takes it away.
- Surface bodies have no back-face tint (every uniform channel of the
  mesh shader is in use).
- `Curve3::bbox` pads circles and ellipses by the sagitta of a 1/64 step
  (0.12 % of the radius), so `body.info` reports a box slightly larger
  than a sheet with round edges.
- A loft through closed sections is interpolated with free end
  conditions, so its surface meets itself at the seam with a slight
  crease (0.36° between two circles of 25 samples) instead of smoothly;
  offsets and thicken now cope, but the surface is not G1 there.
- Press Pull and Offset Face do not move faces of surface bodies (the
  spec offsets them); the commands refuse them and point to SURFACE > Offset
  and Thicken.
- `fit_pcurve` on B-spline surfaces can still take a second when the
  projection noise exceeds its uv tolerance (dense interpolation with
  thousands of points); revolve and planar splines no longer go that way,
  other callers may.
