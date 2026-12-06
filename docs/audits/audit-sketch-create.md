# Audit: sketch creation tools, snapping and inference

Scope: entering and leaving a sketch (checklist 1.1), every CREATE tool
(1.2: line, rectangles, circles, arcs, polygons, ellipse, slots, splines,
conic, point, text, project / intersect / include), snapping and inference
(`sketch_snap`, `sketch_refsnap`, the chain axis), the sketch palette options
(1.5) and profiles (1.6). Behaviour reference:
[`docs/behaviour/sketch.md`](../behaviour/sketch.md) sections
1, 2, 3.1 to 3.12, 3.16 and 8 and their acceptance statements (ENV, PAL,
MECH, LINE, MLINE, RECT, CIRC, ARC, POLY, ELL, SLOT, SPL, CON, PT, TXT,
PROJ, PRO). Mirror, the sketch patterns and Sketch Dimension sit under
CREATE in the spec but belong to the modify and dimension audits.

How each column was checked:

- **API**: `cad_api::execute` with valid arguments for every mode, invalid
  and arbitrary (fuzzed) arguments, sizes as expressions with units, on an
  empty document and on a model, then regeneration, save and reopen, undo
  and redo, rollback and a later edit
  (`crates/cad-api/src/tests/sketch_create_audit.rs`, beside the older
  `rectangle_modes`, `circle_modes`, `polygon_modes`, `slot_modes`,
  `ellipse_*`, `tests/splines.rs`, `tests/text.rs` and projection tests).
- **MCP**: a headless `cad_mcp::McpServer` through `tools/list` and
  `tools/call` (`crates/cad-mcp/tests/audit_sketch_create.rs`): tool names,
  required arguments, schemas and descriptions, a part modelled through the
  tools alone (create, rectangle, slot, polygon, ellipse, circle, extrude),
  every other creation tool called with valid arguments and its entities and
  profiles checked (point, polyline, the three arc modes, spline, conic,
  text with a font that is not installed, project, break link, intersect,
  include and an include refused), Redefine Sketch Plane (`feature_edit`
  with `plane`) refused and accepted, refusals as `isError` results that
  change nothing, unknown tools as protocol errors.
- **UI**: the real application headless. `sketch_mode/tests/audit_create.rs`
  starts every CREATE menu entry (the action its ribbon button, dropdown
  and panel menu run), draws its shape from clicks and checks the status
  line, that the tool stays, one undo step, `Esc` ending the tool and
  dropping a half-drawn shape; also the keys, Text, the Project family,
  entering and leaving, Redefine Sketch Plane. `parity_create.rs` and
  `parity_snap.rs` hold one test per acceptance statement; `projection.rs`,
  `display_options.rs`, `sketch_settings.rs` and `chrome_tests.rs` cover
  projection, the palette and profile picking.
- **docs**: `docs/commands.md`, `docs/user-guide.md`, the behaviour spec
  and the checklist say what the code does.
- **perf**: `sketch_mode/tests/perf_create.rs` (ignored; `cargo test -p
  cad-app perf_create -- --ignored --nocapture --test-threads 1`), on the
  test profile (workspace crates at opt-level 1, dependencies at 3: a
  release build is several times faster) on the 16-core development
  machine while other builds ran, so frame times vary by ±30 %. The test
  sketch has 5311 entities: 2770 curves (2500 lines, 500 of them
  construction diagonals of centre rectangles, 250 circles, 20 long lines
  across) and 961 profiles; the model has a plate and 400 blocks (4812
  edges) beside a finished copy of that sketch. Where the audit changed an
  algorithm, the old one is timed on the same input in the same run.

## Operations

| Operation or entry | API | MCP | UI | docs | perf (ms) | notes |
|---|---|---|---|---|---|---|
| `sketch.create` / Create Sketch, a drawing key with no sketch | ok | ok | ok | fixed | 3.3 (on a face of the 401-body model) | origin planes (`XZ` alias), construction plane, face, `name`; an unknown plane is refused with no feature; `L` with no sketch picks a plane, then starts Line |
| `sketch.activate` / Edit sketch | ok | ok | ok | ok | < 1 | a feature that is not a sketch is refused |
| `sketch.finish` / Finish Sketch | ok | ok | ok | fixed | < 1 | the camera stays; with no sketch active it returns `sketch: null` (documented) |
| Redefine Sketch Plane | fixed | fixed | new | new | — | `feature.edit {plane}` existed without a UI entry (spec: GAP); now right-click > Redefine Sketch Plane (ENV-14). The command refuses a plane made at or after the sketch in the timeline before anything changes and rolls back one the sketch fails on (a face that is not planar), with the reason and no undo or redo step, so MCP gets the same answer as the GUI (the first version of the fix checked this in the GUI only, by applying the edit and undoing it, which left the bad edit on the redo stack). From inside the sketch the pick runs outside it and the sketch is entered again after the pick or `Esc` |
| `sketch.point` / Point | ok | ok | ok | ok | — | no key, as specified |
| `sketch.line` / Line (chain) | fixed | ok | ok | ok | — | a line of zero length was accepted |
| `sketch.line` midpoint / Midpoint Line | ok | ok | ok | ok | — | |
| `sketch.polyline` | fixed | ok | n/a | fixed | — | API only (EXTRA); a repeated point made a zero-length line, a closed two-point polyline two coincident lines |
| `sketch.rectangle` 2-point, 3-point, centre | ok | ok | ok | ok | 30 (commit next to the 2770-curve sketch, with its regeneration) | areas 800 / 500 / 200, volumes analytic |
| `sketch.circle` five modes | ok | ok | ok | fixed | — | `radius` / `diameter` as text with units or parameters (the document unit input of PR #5, merged during the audit; tested here, also in an inch document) |
| `sketch.arc` three modes | ok | ok | improved | fixed | — | ARC-04: the third pick of a 3-point arc snaps onto the circle tangent to the curve an end continues, Tangent glyph and constraint (was ignored); Arc has no `A` key (the guide and the spec said it had) |
| `sketch.polygon` inscribed, circumscribed, edge, plain | ok | ok | ok | ok | — | `radius` and `rotation` as text with units |
| `sketch.slot` five modes | ok | ok | ok | ok | — | `width` as text with units |
| `sketch.ellipse` | ok | ok | ok | ok | — | `minor` as text with units |
| `sketch.spline` fit point, control point | ok | ok | ok | fixed | — | the command description, `commands.md` and a kernel comment said a closed spline has a corner at its first point; a closed fit point spline is smooth there (tested) |
| `sketch.conic`, `sketch.conic_rho` / Conic Curve | ok | ok | ok | ok | — | |
| `sketch.text`, `text_edit`, `text_explode` / Text | fixed | ok | ok | ok | — | the result now names its `sketch` like the other creation commands; a frame at 1e12 mm was accepted: it now has the creation commands' extent and solve checks (`CreationGuard`), and the fuzz test makes text too; OK and Cancel of the dialog, one undo step |
| `sketch.project`, `intersect`, `include`, `break_link` / Project, Intersect, Include 3D Geometry | ok | ok | ok | ok | — | the four other Project / Include entries are listed disabled |
| `sketch.construction`, `sketch.centerline` / Linetype, `X` | ok | ok | ok | fixed | — | the guide said Centerline was not available |
| `sketch.visibility` / light bulb | ok | ok | ok | ok | — | |
| `sketch.info` profiles | fixed | ok | n/a | fixed | 0.1 for all 961 areas | areas were polygon areas, ~1e-3 short for a circle; now integrated over the exact curves |
| Profiles: overlaps, islands, construction, centerlines (PRO-01, 02, 06, PAL-03) | ok | ok | ok | ok | 22 to extract (was 38), fastest of 7 | `cad_geom::region::assign_regions` compared every loop with every region; now a sweep over the boxes sorted by their left edge (same result) |
| Extrude / Revolve profile picking (PRO-03, PRO-05) | ok | ok | ok | ok | — | `chrome_tests.rs` |
| Pick the sketch in the browser or the timeline while Extrude waits (PRO-04) | ok | ok | new | new | — | all its profiles as an explicit list, one undo step, the feature goes live; an Extrude takes another sketch's profiles too, a Revolve only its own sketch's (`dialogs::sketch_pick`) |
| A creation in a sketch that already fails | new | n/a | n/a | new | — | the solve check only guarded sketches that solved; now a failing sketch must not fail worse (no other failure status, no newly violated constraint), else the shape is rolled back (`creating_in_a_sketch_that_already_conflicts_keeps_it_no_worse`) |
| Status line of the drawing tools | n/a | n/a | fixed | n/a | — | it was set before the tool handled the frame, so it lagged one frame behind the cursor (an ellipse's "must lie off the major axis" stayed after the cursor left the axis); now set after the tool (`the_status_line_follows_the_cursor_in_the_same_frame`, which fails without the fix) |
| Snap search (points, end points, centres, midpoints, intersections, on curve, origin, alignment, grid) | ok | n/a | ok | ok | 0.4 to 0.8 mean per cursor move | unit tests in `sketch_snap.rs`; MECH-06 to 08 named tests added |
| H/V, perpendicular and tangent inference (chain axis) | ok | n/a | ok | ok | — | LINE-07, LINE-08 named tests added |
| Shift (midpoint) and Ctrl (raw) pick modifiers | ok | n/a | ok | ok | — | MECH-09, MECH-10 named tests added |
| Reference snaps and Auto project edges on reference | ok | n/a | ok | ok | gathering 13 081 points and 5 978 curves: one thread 4.3 to 5.1 → the pool 2.3 to 4.8 (mostly about 2.5), fastest of 5; the point roles 91 to 107 → 0.3 | the roles of another sketch's points asked the whole sketch once per point; the sketches, the bodies and a big sketch's curves are now gathered in parallel and joined in a fixed order (`collect_is_the_same_on_any_number_of_threads`) |
| Show Construction / Projected Geometries (hidden entities) | ok | n/a | ok | ok | list 3.2 to 4.3 → 1.5; skip test per pass 1.6 to 2.2 → 0.08 | the list was a `Vec::contains` per curve and per candidate, and was built twice a frame; now sorted, bisected and cached per solved sketch, and the active sketch's copy shares the cache's `Arc` (a frame of an unchanged sketch copies a pointer, no element-wise comparison) |
| Palette OPTIONS and FEATURE OPTIONS | n/a | n/a | ok | fixed | — | the guide put the palette over the canvas, called Centerline unavailable and Show Projected Geometries disabled |
| Keys `L` `R` `C` `P` `D` (`A` is Appearance, `Q` Press Pull) | n/a | n/a | ok | fixed | — | |
| Hover frames over the 2770-curve sketch (Select / Line tool) | n/a | n/a | ok | n/a | 8 to 10 (constraint glyphs about 3 of them) | the glyphs now share one projection per frame, the drawn selection is a set |
| First frames after entering a sketch on the big model | n/a | n/a | ok | n/a | 19 to 26 (was 22 to 33), then 11 to 15 (about 100 more before the point roles fix) | the model itself costs 11 to 15 a frame without a sketch; what the first frame adds is broken down under "Parallelism and GPU" |
| Profile extraction after one point of the 2770-curve sketch moved | n/a | n/a | n/a | n/a | 16 (was 32), fastest of 7 | the memo reuses the groups that did not change; the region assignment was the rest |

## Fixes made

- **Zero-length lines and repeated polyline points** (`sketch.line`,
  `sketch.polyline`): refused or dropped instead of making degenerate lines
  (regression: `invalid_arguments_are_refused_and_change_nothing`, the fuzz
  test checks that no line of zero length ever appears).
- **Absurd or unsolvable shapes** (every creation command): a shape that
  makes the sketch more than a kilometre across (and a hundred times its
  size) is refused, as the modify commands do, and so is one after which a
  sketch that solved no longer solves; found by the fuzz test
  (`creation_commands_survive_arbitrary_arguments`: a slot with an end at
  1e12 mm left the sketch `Conflicting`).
- **Sizes as text**: `radius`, `diameter`, `width`, `minor` and the
  polygon `rotation` took plain numbers only on the main branch the audit
  started from (`"10 mm"` was "not a number"). The audit first added
  expression arguments to the creation commands; the document unit input
  merged meanwhile (PR #5, `cad_api::commands::unit_input`) converts text
  for every number argument, so the creation commands use that instead, and
  the audit keeps the tests (`sizes_take_expressions_with_units_and_parameters`,
  also in an inch document) and the argument descriptions.
- **Exact profile areas** (`cad_sketch::profile::loop_area`): `sketch.info`
  reported polygon areas (a Ø20 circle as 313.749 instead of 314.159);
  now Green's theorem over the exact curves, within 1e-9
  (`profile_areas_are_those_of_the_exact_curves`).
- **3-point arc tangent inference** (ARC-04, `sketch_snap::arc_tangent_snap`):
  new, with the spec decision in sketch.md 3.5.
- **Redefine Sketch Plane** in the browser and timeline menus (ENV-14),
  with the refusal in the command (`sketch_create::replane_before`,
  `check_replane`) rather than in the GUI.
- **Pick the sketch to take all its profiles** (PRO-04) in the browser and
  the timeline while an Extrude or Revolve is open.
- **The status line lagged one frame** behind the cursor in the drawing
  tools (set before the tool handled the frame).
- **Text and failing sketches**: `sketch.text` gets the extent and solve
  checks of the other creation commands (`CreationGuard`), and a creation in
  a sketch that already fails is rolled back when the sketch fails worse.
- **Degenerate loops in the region sweep**: a loop whose box is empty or not
  finite is now left out explicitly by the sweep (the old all-pairs test
  would have put an empty box inside every region; no real outline has one,
  so the regions are the same: `loops_with_an_empty_or_non_finite_box_are_no_holes`).
- **Performance**: the hidden-entity list (sorted, bisected, cached), the
  reference point roles (one pass), the region assignment of profile
  extraction (sweep over boxes sorted by their left edge; the same result,
  `a_grid_of_nested_shapes_keeps_every_hole_with_its_region`), one
  projection for all constraint glyphs, the selection as a set while drawing.
- **Docs**: the user guide claimed keys `A` (Arc) and `Q` (Spline), a
  floating palette, an unavailable Centerline and a disabled Show Projected
  Geometries; `commands.md` and the command description gave closed fit
  point splines a corner; the spec's "what DeuteriumCAD has today" (10.1) listed
  the tools of a much older build; the checklist summary counts were stale.

## How the baselines were measured

The "before" of the profile extraction (37.8 and 32.1 ms) is main's
`crates/cad-geom/src/region.rs` (which compared every loop with every
region) built in place of this branch's file in the same worktree and timed
with the same ignored test, fastest of seven. Since the old code cannot sit
beside the new one in `perf_create.rs` (it uses private helpers of the
module), a test that is not ignored guards the scaling instead: it counts
the box tests of the region assignment for a row of 50 and of 200 squares
with a hole each and requires them to grow linearly, where every loop
against every region would be 2n² (`region_assignment_box_tests_grow_linearly_along_a_row`
in `cad-geom`). The "before" of the hidden list, the skip test, the point
roles and the reference gathering on one thread are timed in the same run
as the new code (`hidden_entities_before`, `point_role` per point, a
one-thread rayon pool).

## Parallelism and GPU

What the first frame after entering a sketch on the 401-body model adds to
a steady sketch frame (11 to 15 ms; three runs of
`perf_create_entering_a_sketch_on_a_big_model`):

- the reference geometry for the snaps: 4 to 6 ms of the frame (frames that
  gather it again 17.6 to 19.4 ms against 13.2 to 14.2 ms cached). Now
  gathered in parallel: every other sketch, every body, and the curves of a
  big sketch (most of the work: 2770 curves) are separate tasks whose parts
  are joined in timeline, body and curve order, so the result is identical
  for any number of threads (tested with 1, 2, 3 and 8). The gathering went
  from 4.3 to 5.1 ms on one thread to 2.3 to 2.7 ms on the pool in two runs
  of three (4.8 ms in the third, while other builds held the cores);
- the curve polylines of the sketches on screen, tessellated again because
  entering reset the sketch state and moved the camera to a new zoom step:
  about 1 to 4 ms. `SketchState::reset` now keeps the curve and hidden
  caches (they check themselves against the solved sketch), and the curves
  that do need tessellating are done in parallel in curve order;
- the model drawn from the new view (Look At): 0 to 4 ms over a hover
  frame (model frames after a camera move 12.2 to 17.1 ms, hover frames
  12.6 to 13.9 ms);
- the rest (the palette and the panels laid out for the first time) about
  2 ms.

Constraint glyphs take about 3 ms of a hover frame over the 2770-curve
sketch (8.1 ms with them, 4.8 ms without). Building their 2500 specs takes
0.3 ms (`sketch_glyphs::glyph_specs`, timed in
`perf_create_snap_and_profiles_on_a_2000_curve_sketch`); the rest is
placing and painting thousands of glyph shapes through egui's painter on
the UI thread, which rayon cannot share out (the projection they need is
already computed once per frame since this audit), so the glyphs stay
serial.

Nothing in this area is worth a GPU: a cursor move searches a few thousand
boxes in well under a millisecond (0.3 to 0.8 ms), and the profile
extraction is branchy geometry on a few thousand small pieces. Profile
extraction already runs its connected groups and its pair intersections
on rayon in a fixed order (`cad_sketch::profile`, `cad_geom::region`).

## Remaining issues

- **Extrude cuts of many holes are very slow** (solid create / booleans,
  not this area): one cut of n circles subtracts the n tools one after the
  other from the growing body (`cad_doc::regen::combine`), and a single
  cylinder through a plate already takes about two seconds on the test
  profile: 4 holes 7.6 s, 9 holes 48 s, 16 holes 150 s, 36 holes 779 s.
  Reproduction: `cargo test -p cad-api cut_time_by_hole_count -- --ignored
  --nocapture` (and `cut_time_variants`: the same with and without coplanar
  faces, big and small plates, all 7 to 10 s for four holes).
- **`body.info` volumes come from the display tessellation** (inspect, not
  this area): 15° per facet, so a cylinder's volume is 1.1 % short (r 2,
  h 3: 37.27 instead of 37.70). Reproduction: `model.cylinder` or an
  extruded circle, then `body.info`.
- Still open from the spec (new behaviour, each its own work item; the
  spec lists them as GAP or PARTIAL): the face outline projected when a
  sketch is created on a face (ENV-03), Auto look at sketch settings
  (ENV-05), the rectangle direction from a construction axis (RECT-06,
  itself still to verify in the spec), parallel inference, a radius box while
  dragging a tangent arc out of a line chain, a construction centre line in
  the centre-to-centre slot, the distance and angle boxes of the arc slots'
  first stages, the angle dimension of a typed sweep (MECH-04: `cad-sketch`
  has no arc angle dimension yet).
- `cargo check --target wasm32-unknown-unknown` of the core crates was not
  run on the development machine: the target is not installed there (and
  CI does not run it). The changes to `cad-geom` and `cad-sketch` add no
  platform code (a `thread_local!` counter in `cad-geom` exists in test
  builds only).
