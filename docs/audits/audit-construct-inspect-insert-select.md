# Audit: CONSTRUCT, INSPECT, INSERT and SELECT

Scope: checklist sections 2.4 to 2.7 (and 0.5): the construction methods, the
INSPECT tools, the INSERT entries and model-mode selection, through the command
API (`cad_api::execute`), through MCP (`cad_mcp::call_tool` on a headless
server) and through the headless UI (the CPU harness, no window).
Specs: `docs/behaviour/solid-modify-construct.md` (chapters 2, 3, 7),
`docs/behaviour/insert-svg-dxf.md`. Reference: `docs/commands.md`
(Construct, Inspect, Insert and Select), `docs/user-guide.md`.

Where the tests are:

| Layer | Tests |
|-------|-------|
| Kernel | `cad-model/src/construct.rs` (existing), `cad-model/src/interference.rs`, `cad-brep/src/measure.rs` (tree search), `cad-brep/src/analysis.rs` (section cap) |
| API | `cad-api/src/tests/audit_construct.rs`, `audit_construct_more.rs`, `audit_inspect.rs`, `audit_insert.rs` (and the existing `construct.rs`, `analysis.rs`, `measure.rs`, `images.rs`, `import_drawing.rs`) |
| MCP | `cad-mcp/tests/area_audit.rs` |
| UI | `cad-app/src/construct_ui_tests.rs`, `analysis_ui_tests.rs`, `model_select/tests.rs` (and the existing `measure.rs`, `image_ui/tests.rs`, `insert_drawing/tests.rs`, `design_audit_tests.rs`) |
| Timings | `cad-api/src/tests/audit_perf.rs` and `model_select::tests::window_selection_over_a_thousand_bodies` (both `#[ignore]`) |

How to read the tables. A cell says what a test of that layer calls and
checks, not what the code is believed to do:

- `ok`: a test runs it and asserts the result; the text after the colon lists
  what the tests cover;
- `schema` (MCP only): the tool is listed and its schema equals the registry's
  (`every_command_of_the_area_is_a_tool_that_matches_the_registry`); no test
  calls it through the server;
- `entry` (UI only): the ribbon entry responds when run on a small scene
  (`design_audit`: a dialog, a mode, a status line or a change, no panic, valid
  bodies, one undo, a clean cancel) and nothing else about it is checked;
- `-`: **not covered** by any test. The gaps are collected under "Not covered".

**docs**: the row in `docs/commands.md` lists the registry's parameters, and the
user guide, the spec and the checklist line say what the code does (checked
when the audit was closed); **perf**: milliseconds of the operation on the model
in the notes, measured when the audit was closed (test profile, optimised, 16
cores shared with other work; `-`: not timed on its own). The Performance
section has the figures from before the audit and from the audit branch.

### CONSTRUCT (checklist 2.4)

| Operation | API | MCP | UI | docs | perf (ms) | Notes |
|-----------|-----|-----|----|------|-----------|-------|
| Offset Plane `model.plane_offset` | ok: face, plane, construction plane, `to` object, negative, `"2 * w + 1 in"` following a parameter, rotated box | ok | ok: a selected face opens the dialog; the plane pick without a selection is `entry` only | ok | 0.26 | `base` re-based with `feature.edit` |
| Plane at Angle `model.plane_angled` | ok: 30 deg about the top-front edge of a turned box, `"30 deg"`, `"0.52.. rad"` | ok | ok | ok | - | 0 deg is the edge's first planar face |
| Tangent Plane `model.plane_tangent` | ok: cylinder at 0/90/215 deg, sphere, torus, reference point; plane refused | ok | ok | ok | - | a cone is not exercised (no cone primitive); it shares the code of the cylinder and sphere |
| Midplane `model.plane_midplane` | ok: parallel (halfway) and meeting at 90 deg (bisector through the edge), turned box | ok | ok | ok | 0.14 | |
| Perpendicular Plane `model.plane_perpendicular` | ok: U/V 90 deg apart, `distance`, curved face | ok | ok | ok | - | |
| Plane Through Two Edges `model.plane_two_edges` | ok: parallel, meeting; skew refused with the reason | ok | ok | ok | - | the failed feature stays for the agent (CO-30) |
| Plane Through Three Points `model.plane_three_points` | ok; collinear refused, two points refused | ok (schema fixed) | ok: collinear in the dialog leaves nothing | ok | 0.11 | |
| Plane Along Path `model.plane_along_path` | ok: fraction, length, past the end, negative, circle, **axis (fixed)** | ok | ok | ok | 0.10 | |
| Axis Through Cylinder/Cone/Torus `model.axis_cylinder` | ok: cylinder, torus, circular edge; plane refused | ok | ok | ok | - | |
| Axis Perpendicular to Face `model.axis_perpendicular` | ok: through a vertex, an origin plane on an empty design | ok | ok | ok | - | |
| Axis Through Two Planes `model.axis_two_planes` | ok; parallel refused | ok | ok: also by clicking the two faces, the axis drawn and picked | ok | - | |
| Axis Through Two Points `model.axis_two_points` | ok; coincident refused | ok | ok | ok | 0.075 | |
| Axis Through Edge `model.axis_edge` | ok: straight edge, axis | ok | ok | ok | - | |
| Point at Vertex `model.point_vertex` | ok: vertex, literal point | ok | ok | ok | - | |
| Point Through Two Edges `model.point_two_edges` | ok: extended crossing; parallel refused | ok | ok | ok | - | |
| Point Through Three Planes `model.point_three_planes` | ok; shared line refused | ok (schema fixed) | ok | ok | 0.067 | |
| Point at Center `model.point_center` | ok: sphere, torus, circular edge; cylinder face refused | ok | ok | ok | - | |
| Point at Edge and Plane `model.point_edge_plane` | ok; parallel refused | ok | ok | ok | - | |
| Point Along Path `model.point_along_path` | ok: fraction, length, axis | ok | ok | ok | - | |
| UCS `model.ucs` | ok: alignment, angles, offsets, vertex origin; zero Z refused | ok | ok | ok | 0.074 | |
| Construction folder, light bulbs, names | ok: names count up per kind | - | ok: the folder is listed, a hidden plane is not drawn | ok | - | |
| Undo/redo/save/reopen/rollback/edit/suppress | ok | ok: one undo | ok: Cancel leaves no undo step, OK is one step (**fixed**) | ok | 200 chained planes 35, edit of the root 0.55 | |

What `ok` means for the rows above. MCP: the tool is called with valid
arguments and the feature checked (`construction_tools_make_planes_axes_and_points`,
all 20); refusals come back as messages for seven of them (`construction_errors_come_back_as_messages`:
Midplane without inputs, Plane Through Three Points in a line, Axis Through Two
Points that coincide and Through Two Planes that are parallel, Point Through Three
Planes sharing a line, Plane Along Path with a bad `type`, Offset Plane with an
angle for a distance). UI: with the inputs selected, the entry makes the feature
and opens its dialog, Cancel removes it and leaves no undo step
(`every_construct_entry_makes_its_feature_from_a_selection_and_cancel_removes_it`,
all 20 entries). Filling the Construction Geometry dialog by clicks is exercised
for Axis Through Two Planes and, empty, for Plane Through Three Points; the
click paths of the other entries are not covered.

### INSPECT (checklist 2.5)

| Operation | API | MCP | UI | docs | perf (ms) | Notes |
|-----------|-----|-----|----|------|-----------|-------|
| Measure `inspect.measure` | ok: vertex, edge, circle, face, body, point, sketch entity; IN-1/2/3/6; errors | ok: body to body, two points, refusals | ok (existing): `I`, picks of faces, edges and vertices, a third pick starts again, Clear Selection, `Esc`, sketch entities; click-to-copy and Precision are not tested | ok | see Performance | **slow on curved bodies** (fixed in part) |
| Interference `inspect.interference` | ok: volumes, `coincident`, mesh pairs reported, hidden left out, selection, repeated/missing bodies | ok: two overlapping boxes (600 mm3), refusals; no touching, failed or hidden case | ok: results window, Include Coincident Faces checkbox, click selects the pair, failed pairs named | ok | 100 boxes: 18; 50 boxes and cylinders: 12.5 | pairs with a sphere come back as `failed`: see Remaining issues |
| Curvature Comb `inspect.curvature_comb` | ok: 1/r on a circle; needs edges | ok | ok: asks for edges (a comb on selected edges is not tested) | ok | - | |
| Zebra / Isocurve / Environment Map | ok: defaults, edit, mesh and sheet bodies | ok | ok: dialog, Cancel, OK is one undo step, defaults (IN-11) | ok | see Performance | |
| Draft `inspect.draft` | ok: areas against +Z and +X | ok | ok: the body's mesh is replaced by a coloured one | ok | see Performance | |
| Curvature Map `inspect.curvature_map` | ok: sphere 1/r and Gaussian 1/r2 including poles, cylinder | ok | ok: dialog, Cancel, OK is one undo step | ok | see Performance | |
| Accessibility / Minimum Radius | ok: top 200, both ways 400; no tight area on a sphere | ok | ok: dialog, Cancel, OK is one undo step | ok | see Performance | |
| Section `inspect.section` | ok: box 120, miss 0, cylinder pi r2, `ZX` alias (**fixed**), mesh cube 100 | ok | ok: view clipped and capped | ok | see Performance | |
| Center of Mass `inspect.center_of_mass` | ok: (10, 5, 3), mesh, sheet body (null) | ok | ok: glyph | ok | see Performance | uniform density, volumes added |
| Analysis folder (list/edit/visibility/delete) | ok: save/reopen equal, undo/redo, bad edit changes nothing, **opacity is a percentage (fixed)** | ok: list, edit, visibility, delete, refusals | ok: Cancel leaves no undo step, OK one step, Edit shows numbers, dialog stable (**fixed**) | ok | - | |
| Feature Statistics `inspect.feature_stats` | ok: sorted, total = sum | ok | ok: window lists features slowest first | ok | - | |
| Sensors `sensor.add` / `list` / `delete` | ok: four quantities, alert, **unknown body / min above max / unknown name refused (fixed)** | ok: add with a limit, alert, delete | entry only; the Sensors browser folder is not tested | ok | see Performance | |
| Dependencies `feature.dependencies` | ok: parents/children | ok | ok: the window lists parents and children (opened directly; the timeline's right-click entry is not clicked) | ok | - | |
| Validate `inspect.validate` | ok: bodies, mesh, selection default | ok | ok: status line | ok | 0.63 (100 bodies) | |
| Compare `inspect.compare` | ok: added/removed 600, same, mesh refused | ok | ok: status line, asks for two bodies | ok | 3.4 (box/cylinder) | boolean-bound |
| Display Component Colors / Face Groups | - | - | ok: toggles, colours differ, status | ok | - | |

### INSERT (checklist 2.6)

| Operation | API | MCP | UI | docs | perf (ms) | Notes |
|-----------|-----|-----|----|------|-----------|-------|
| Insert Derive `model.derive` | ok: hidden body left out, one undo, saved without the source, missing/bad/empty file refused | schema | entry (no native dialog) | ok | - | no link back (documented) |
| Canvas `insert.canvas` | ok: units, expressions, save/reopen with the picture, undo, hide, six bad inputs; `opacity_percent` now in the schema | ok: inline PNG on a plane, `opacity_percent`, bad inputs | ok (existing `image_ui`): asks for a plane, then a textured quad | ok | - | |
| Decal `insert.decal` | ok: follows its face when the body changes | ok: on a face, bad input | ok (existing `image_ui`): needs a face and lies on it | ok | - | |
| Insert Mesh / Import `io.import` | ok: STL/OBJ/STEP round trips, junk and missing files refused, one undo | - (not in the MCP area list, no call) | entry (no native dialog) | ok | - | |
| Insert SVG / DXF `sketch.import_drawing` | ok: SVG ring+circle extrudes, DXF in inches by layer, six errors leave nothing | ok: SVG inspected and imported into a new sketch, bad inputs; no DXF | ok (existing, 18 tests) | ok | 10 000 segments: inspect 15, import 52, undo 5.6 | |

### SELECT (checklist 2.7 and 0.5)

| Operation | API | MCP | UI | docs | perf (ms) | Notes |
|-----------|-----|-----|----|------|-----------|-------|
| `select.set` / `select.get` / `select.clear` | - (edges, bodies, features and faces that do not exist and the selection being kept are not tested; sketch entities and texts are exercised by the sketch audits' tests) | ok: bodies, faces and edges set and read back, clear, **missing things refused, selection kept (fixed)** | - | ok | - | **edges added** to `select.set` |
| `select.all` / `select.invert` (new) | - (only the `#[ignore]` timing test calls them, without assertions) | ok: all and invert of bodies | ok: `Ctrl+A`, ribbon, hidden bodies left alone | ok | 0.07 | hidden bodies were selectable before (fixed); `kind` faces/edges and sketch entities are not tested |
| Window Selection | - | - | ok: encloses, **crosses edges between samples and faces under the window (fixed)** | ok | see Performance | |
| Freeform Selection | - | - | ok: clockwise encloses, counter-clockwise crosses | ok | - | |
| Paint Selection | - | - | ok (existing) | ok | - | |
| Selection Priority / Filters | - | - | ok (existing); all kinds off says so | ok | - | |
| Invert Selection | - | ok | ok: drops faces/edges, skips hidden (and the existing `invert_selection_swaps_the_selected_bodies`) | ok | - | |

## Not covered

Cells marked `-` above, and the cells that say `schema` or `entry`, are not
exercised by any test. Collected:

- **Select through the command API.** `select.set` of edges and the refusal of
  bodies, features and faces that do not exist (the selection stays), and
  `select.all` with `kind` faces or edges and in a sketch, have no asserting
  test at the API layer. MCP covers set, get, clear, all and invert of bodies
  and the refusals; the UI covers `Ctrl+A` and Invert Selection leaving hidden
  bodies alone. The `#[ignore]` timing test calls `select.all` and
  `select.invert` without checking the result.
- **MCP.** `model.derive` is listed with a schema that matches the registry but
  is never called through the server; `io.import` is neither in the area list
  nor called; Insert DXF is not called (SVG is); Interference is called for two
  overlapping boxes only (no touching, failed or hidden case).
- **UI.** Sensors (the browser folder and its Delete button: only the ribbon
  entry is exercised), the timeline's right-click Show dependencies entry,
  Measure's click-to-copy and Precision, a Curvature Comb on selected edges,
  the Offset Plane plane pick without a selection, filling the Construction
  Geometry dialog by clicks for every entry but Axis Through Two Planes, the
  Insert Derive and Insert Mesh dialogs (the entries respond; there is no
  native dialog to drive headless).
- **Window, Freeform and Paint Selection** exist in the UI only: there is no
  command, so there is no API or MCP test.
- **Tangent Plane on a cone**: the kernel has no cone primitive to try it on.
- **Interference on a sphere**: the kernel's boolean returns an empty body where
  a sphere meets a box, a cylinder or another sphere, so those pairs are
  reported as `failed` (one unit test with two spheres; the API's timing test
  prints the box, cylinder and sphere pairs but asserts nothing).

## Fixes made

Each has a regression test (named in brackets), except 14 (a wasm gate and a
flaky test helper).

1. **Plane Along Path / Point Along Path on an axis ignored the distance**
   (the default type is proportional, and an axis has no end to take a
   fraction of, so the plane always sat at the axis's origin). The distance is
   now a length from the axis's origin whatever the type.
   [`along_a_path_by_fraction_length_and_past_the_ends`]
2. **Analysis opacity: 1 meant fully opaque.** The command read values up to 1
   as fractions and above 1 as percentages, and the dialog's slider sends its
   percentage as is, so dragging it to 1 % made the analysis 100 % opaque and
   0.5 % made it 50 %. `opacity` is now always a percentage.
   [`the_analysis_folder_lists_edits_hides_deletes_and_survives_save_and_undo`]
3. **Section Analysis refused the `ZX` plane** that every other command
   accepts (`XZ` only). [`analyses_report_their_numbers_on_analytic_bodies`]
4. **Interference**, rebuilt as `cad_model::interference`:
   - a pair the kernel could not intersect (a mesh body, a failed boolean) was
     skipped as if it did not overlap; it is now listed under `failed` and the
     message says so;
   - an intersection that came out empty although a point of one body's surface
     lies well inside the other (the kernel's booleans with a sphere do
     this) is reported as failed instead of "No interferences detected.";
   - bodies that touch along part of a face (the kernel answers "empty result")
     are no longer failures; touching pairs are listed on request
     (`coincident`, and the window's Include Coincident Faces checkbox);
   - hidden bodies were checked; they are left out unless named;
   - every body was tessellated once per pair (4 950 times for 100 bodies):
     once each, in parallel, pairs intersected in parallel;
   - the window said "No interferences detected." for failed pairs; it lists
     them.
   [`interference_finds_volumes_touching_failures_and_the_selection`,
   `partial_face_contact_is_not_an_overlap`, `hidden_bodies_are_left_out`,
   kernel tests in `interference.rs`, `the_interference_window_*`]
5. **Sensors**: `sensor.add` accepted bodies that do not exist and limits the
   wrong way round, `sensor.delete` of an unknown name said nothing; every
   `sensor.list` tessellated each watched body once per sensor.
   [`sensors_and_dependencies`]
6. **Selection through the API**: `select.set` could not select edges (`edges`
   added), silently dropped bodies, features, faces and entities that do not
   exist (refused now, the selection is kept); there was no `select.all` or
   `select.invert` command (Ctrl+A and Invert Selection were app-only code that
   also selected hidden bodies and kept stale faces and edges).
   [`selection_tools_round_trip` (MCP), `select_all_and_invert_leave_hidden_bodies_alone_and_ctrl_a_runs_select_all`]
7. **MCP schema**: `points` of Plane Through Three Points and `planes` of Point
   Through Three Planes were declared objects but take lists; Canvas's `plane`
   was declared a string but takes ids and faces; `opacity_percent` was
   accepted but not declared; offsets were declared as lists of numbers but
   take expressions. [`every_command_of_the_area_is_a_tool_that_matches_the_registry`]
8. **Construction Geometry dialog left a failed feature in the timeline** when
   the last pick made the construction impossible (three points in a line):
   the error showed in the dialog but the feature stayed. It is rolled back.
   [`a_plane_that_cannot_be_made_leaves_nothing_in_the_timeline`]
9. **Feature dialogs: OK was one undo step per edit** (a Plane whose distance
   was changed three times needed four undos). OK folds the dialog into one
   step (main made the same fix in `Dialog::ok` and `Dialog::commit_open` while
   this audit was open; the merge kept main's code and this test).
   [`ok_keeps_the_feature_after_field_edits_and_one_undo_removes_it_all`]
10. **Analysis dialogs**: Cancel (and Esc) left two undo steps (create and
    delete), so Ctrl+Z brought the cancelled analysis back; OK left one per
    live edit; Edit showed no numbers until the first change.
    [`every_analysis_entry_opens_a_dialog_cancel_leaves_nothing_and_ok_is_one_undo_step`,
    `editing_an_analysis_cancel_restores_and_ok_is_one_step`]
11. **Window and lasso selection in model mode** missed what its outline
    crossed between sample points: an edge only seven points were tested of,
    a face a crossing window lay inside; and it rebuilt the camera matrix for
    every point. Crossing now tests segments and triangles against the region;
    bodies are tested in parallel. [`a_crossing_window_takes_an_edge_it_crosses_between_its_sample_points`,
    `a_crossing_window_inside_a_face_takes_that_face`, `a_lasso_clockwise_encloses_and_counter_clockwise_crosses`]
12. **Measure** tessellated each body to a micrometre (seconds for a sphere,
    5.6 s for a torus) and compared every triangle with every triangle. It
    searches a tree over a coarse tessellation and moves the closest points
    onto the exact surfaces and edge curves, so the distance is exact.
    [`the_exact_surfaces_give_the_distance_the_coarse_mesh_only_estimates`,
    `the_tree_finds_the_brute_force_pair_for_every_shape_size`]
13. **Analyses** tessellated their bodies one after the other; the cap of a
    section filled a list per triangle and per loop.
    [`a_cap_fills_many_loops_and_leaves_the_holes_open`]
14. Small: Canvas / Decal read their file without the wasm gate;
    `cube_stl` of the mesh tests wrote one file from several tests at once
    (a flaky "STL file too short").
15. **`feature.edit` of a construction feature's inputs**: `point` of a Point
    at Vertex was read as the centre of a Scale ("'point' must be [x, y, z]")
    whatever the feature, and after the document-units merge the typed-value
    conversion read `base: "YZ"` of an Offset Plane as an expression. Both
    are references and are left alone.
    [`editing_suppressing_and_reordering_construction`]
16. **Interference said "No interferences detected." for two spheres that share
    a thin lens.** The kernel's boolean returns an empty result for a sphere
    meeting a sphere, a box or a cylinder; what turns such an answer into
    `failed` is a check for a vertex of one body's mesh inside the other, which
    looked at 64 vertices spread over the mesh and missed a lens 2 mm thick. It
    also looks at the 64 vertices nearest to the middle of the other body now.
    Found by measuring again after the merge with main, whose faster booleans
    give this empty answer in milliseconds instead of timing out.
    [`two_spheres_sharing_a_thin_lens_are_not_reported_as_clear`]

## Performance

Test profile (optimised, debug info), 16 cores shared with other builds, so
the figures are for orientation. Three columns: **Before** is the code the
audit started from; **Audit branch** is this branch before main's FORM,
SURFACE and SOLID > MODIFY work was merged; **Merged** was measured when the
audit was closed, on the merge of both, with a lighter load on the machine.
The merged figures are lower largely because main's tessellation and boolean
speed-ups arrived in between, not because of anything done here.
Numbers come from
`cargo test -p cad-api audit_perf -- --ignored --nocapture --test-threads=1`
and `cargo test -p cad-app window_selection_over_a_thousand_bodies -- --ignored --nocapture`.

The model for the 100-body rows: 25 boxes, 25 cylinders, 25 spheres and 25
tori (radius 10 mm) on a grid at a pitch of 18 mm, neighbours overlapping.

| Operation | Before | Audit branch | Merged | What changed |
|-----------|--------|--------------|--------|--------------|
| `inspect.measure` body to body, 99 consecutive pairs | 564 s (5.7 s each) | 11.4 s (115 ms each) | 1.34 s (14 ms each) | coarse tessellation, tree search, exact refinement of the closest points |
| `inspect.measure` first body to last (box to torus) | 8.7 s | 215 ms | 20 ms | same |
| `inspect.measure` sphere face to box body | 1.14 s | 19.5 ms | 7.1 ms | same |
| `inspect.draft`, 100 bodies | 8.5 s | 0.67 s | 85 ms | bodies tessellated in parallel |
| `inspect.curvature_map` | 7.2 s | 0.72 s | 90 ms | same |
| `inspect.accessibility` | 8.0 s | 0.92 s | 194 ms | same |
| `inspect.minimum_radius` | 6.9 s | 0.72 s | 116 ms | same |
| `inspect.center_of_mass` | 5.9 s | 0.71 s | 85 ms | same |
| `inspect.section` | 6.2 s | 0.82 s | 117 ms | same |
| `sensor.add` x 20 and `sensor.list` | 3.5 s | 1.2 s | 161 ms | each body once, in parallel |
| `inspect.interference`, 100 boxes (342 overlapping pairs) | about 0.1 s | 59 ms | 18 ms | bodies once instead of twice per pair; pairs in parallel |
| `inspect.interference`, 25 boxes and 25 cylinders (61 candidate pairs) | 8.1 s | 7.3 s | 12.5 ms | was bound by the kernel's boolean (0.6 s for a box and a cylinder; 1.4 ms with main's boolean work) |
| `inspect.compare`, box and cylinder | 1.2 s | 1.3 s | 3.4 ms | bound by the boolean, as above |
| `inspect.validate`, 100 bodies | 0.7 ms | 1.2 ms | 0.63 ms | - |
| `select.all` / `select.invert` (100 bodies) and `select.all` faces | - | 0.15 / 0.15 / 0.23 ms | 0.07 (both) / 0.14 ms | - |
| 10 000-segment SVG: `sketch.inspect_drawing` / `sketch.import_drawing` / undo | - | 53 / 276 / 12 ms | 15 / 52 / 5.6 ms | measured, no change needed |
| a CONSTRUCT command | - | 0.1 to 0.8 ms | 0.07 to 0.26 ms | - |
| 200 chained planes, then an edit at the root | - | 86 ms, 1.2 ms | 35 ms, 0.55 ms | - |
| window selection over 1 000 bodies (boxes, cylinders, spheres), crossing by body / face / edge | not measured on the old code; its camera matrix was rebuilt for each of about 90 points per body, 1.5 µs each, so roughly 0.15 to 0.4 s (estimate) | 6.8 / 7.8 / 13.9 ms | 0.58 / 2.4 / 6.8 ms | camera matrix once, segments and triangles tested against the region, bodies in parallel |
| the same, enclosing | - | 6.4 / 9.2 / 15.4 ms | 2.7 / 4.0 / 6.1 ms | same |
| hover pick under the cursor, 1 000 bodies | 17.4 ms | 0.16 ms | 0.08 ms | one projection for all edge points, bodies whose box is clear of the cursor skipped |

Parallelism and GPU:

- rayon, results identical for any thread count: the closest-point search
  (queries in parallel chunks; a test compares 1, 2, 3 and 8 threads), pairs
  of Interference (outcomes collected in pair order; a test compares 1 and 4
  threads), tessellation of the bodies of an analysis or of the sensors, the
  bodies of a window selection (collected in body order).
- No new GPU work: the analyses that are per-pixel or per-fragment already are
  (Zebra, Environment Map, the Section clip), the colour maps are vertex
  colours uploaded once per body version, and the figures above are CPU
  searches over triangles and kernel booleans, not data-parallel arithmetic
  that a compute pass would speed up after an upload.

## Remaining issues

- **Kernel booleans with a sphere.** `cad_model::boolean(box, sphere,
  Intersect)` with a 20 mm box and a sphere of radius 10 centred at (28, 10, 10)
  returns a body without faces although the sphere dips 2 mm into the box; a
  cylinder or a second sphere meeting the sphere does the same. With main's
  boolean work the answer takes 0.3 to 5 ms (when the audit began it took 15 s,
  and sphere/torus pairs timed out); every pair with a torus gives a group in
  50 to 80 ms (their volumes are not checked). Interference reports a pair
  that gets this empty answer as failed instead of clear, but cannot make the
  boolean right.
  Reproduction:
  `cargo test -p cad-api timings_of_each_kind_of_overlapping_pair -- --ignored --nocapture`
  (the sphere rows say `failed 1`).
- **Curved bodies measured from a tessellation come out a little short.** A
  sphere of radius 10 gives 99.5 % of its volume and 99.8 % of its area in
  Measure (`body.info`, with the session's tessellation: 99.3 % and 99.7 %), a
  torus 98.9 % of its volume (`body.info`). The audit also found the cap
  around each pole of a sphere's mesh open, about 3 degrees (not checked again
  after the merge). A fine tessellation takes 0.11 s for a sphere (50 k
  triangles) and 0.49 s for a torus (81 k); it took 0.33 s and 5.6 s when the
  audit began. Reproduction: `timings_of_tessellation_and_distance_by_kind`.
- Interference: Remove Volume, interference bodies and the Show All highlight.
- Measure: selection filter, secondary units, Show Snap Points.
- Model-mode window selection ignores occlusion (no Select Through); Selection
  Priority has no Component, Selection Filters no vertices, components, joints,
  canvases; crossing selection of a mesh body uses its bounding box.
- Construction: resizing planes, Offset on most plane methods, canvas
  manipulators, patterns and mirrors of construction geometry.
- The `origin` of a construction axis is the start of its drawn segment, not
  the first point given.
- Derive has no link back to the source design.
