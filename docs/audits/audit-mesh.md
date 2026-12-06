# Audit: MESH tab and mesh to CAD

Scope: checklist section 4 (the MESH tab): STL / OBJ / 3MF import as mesh
bodies, Mesh Info, Reduce, Remesh, Smooth, Generate Face Groups, Convert Mesh
(faceted, prismatic, hybrid, subdivision, patches, auto surface), the deviation
of a conversion from its mesh (the `deviation_*` metrics and Deviation
Analysis) and the mesh display, through the command API (`cad_api::execute`),
through MCP (`cad_mcp::call_tool` on a headless server) and through the
headless UI (the CPU harness, no window). Spec:
`docs/behaviour/mesh-to-cad.md` (1.4 to 1.6, 2.5, 5). Reference:
`docs/commands.md` (the mesh rows and `inspect.deviation`),
`docs/user-guide.md` (Meshes).

This audit was started by one agent and finished by another: the first built
the missing pieces (Reduce, Remesh, Smooth, deviation, the MESH tab's panels)
and their kernel tests; the second merged the branch with the FORM, sketch,
SOLID > MODIFY, SURFACE and CONSTRUCT / INSPECT audits, repaired what the
unfinished work had broken, added the API, MCP and UI tests of the new
commands and wrote this document. It is a **partial audit**: only the entries
the tables below mark `ok` were exercised, and the gaps are collected under
"Not covered".

Where the tests are:

| Layer | Tests |
|-------|-------|
| Kernel | `cad-mesh/src/edit.rs` (Reduce, Remesh, Smooth settings), `cad-mesh/src/deviation.rs` (signed distances, statistics, colours), `cad-mesh/src/shapes.rs` (the generated meshes), `cad-model/src/mesh_tests.rs` (every conversion method on the generated corpus), the existing `cad-mesh` and `cad-model` tests of the algorithms |
| API | `cad-api/src/tests/audit_mesh.rs` (10 tests), the existing `mesh_bodies.rs` (import, transforms, conversion, undo), `audit_insert.rs` (meshes come in as mesh bodies in one undo step) and `audit_inspect.rs` (analyses cope with mesh bodies) |
| MCP | `cad-mcp/tests/audit_mesh.rs` (3 tests) |
| UI | `cad-app/src/mesh_ui_tests.rs` (the new tests and the existing ones for Face Groups, Convert Mesh, Mesh Info, face group colours, OBJ / 3MF / drop), `cad-app/src/mesh_view_tests.rs` |
| Timings | `cad-model/src/mesh_tests.rs::auto_surface_timing` (`#[ignore]`, release); `cad-api/src/tests/mesh_renders.rs` (`#[ignore]`, needs the user's own mesh files) is older and was not run |

How to read the tables. A cell says what a test of that layer calls and checks,
not what the code is believed to do:

- `ok`: a test runs it and asserts the result; the text after the colon lists
  what the tests cover;
- `schema` (MCP only): the tool is listed and its schema equals the registry's
  (`every_mesh_command_is_a_tool_that_matches_the_registry`); no test calls it
  through the server;
- `-`: **not covered** by any test. The gaps are collected under "Not covered".
- `n/a`: the command does not exist yet (the spec has the tool; DeuteriumCAD lists it
  disabled with "(not available yet)").

**docs**: the row in `docs/commands.md` lists the registry's parameters, and the
user guide, the spec and the checklist line say what the code does (checked when
the audit was closed); **perf**: milliseconds of the operation on the model in
the notes (`-`: not timed). Only one timing test exists (see Performance).

### MESH tab (checklist 4)

CREATE

| Operation | API | MCP | UI | docs | perf | Notes |
|-----------|-----|-----|----|------|------|-------|
| Insert Mesh (STL, OBJ, 3MF) `io.import` | ok: a binary STL cube (closed, 12 triangles, volume 1000, welded to 8 vertices), generated spheres, one undo step, delete and undo, a file that is not a mesh and a missing path are refused and leave nothing, an STL and an OBJ exported from a box come back as mesh bodies (`mesh_bodies`, `audit_insert`) | ok: a generated STL sphere through `io_import` | ok: STL, OBJ and 3MF open as mesh bodies through Open, and dropped files open while others are left alone; the Insert Mesh button is on the tab | ok | - | the button's file chooser is not run (tests never open a native dialog); 3MF is not imported through the API or MCP, OBJ only as the round trip of an export |
| Tessellate `mesh.tessellate` | n/a | n/a | n/a: listed disabled | n/a | - | solid or surface body to a mesh body |
| Create Mesh Section Sketch `mesh.section_sketch` | n/a | n/a | n/a: listed disabled | n/a | - | |

PREPARE

| Operation | API | MCP | UI | docs | perf | Notes |
|-----------|-----|-----|----|------|------|-------|
| Repair `mesh.repair` | n/a | n/a | n/a: listed disabled | n/a | - | `cad-mesh` has hole filling and orientation; no command |
| Generate Face Groups `mesh.face_groups` | ok: Fast on a cube gives 6 groups, 100 degrees gives 1 (and `feature.edit` re-runs it), the count is in the answer and in `mesh.info`; refused: angle 0 and 200, `min_size` -1, another method; Reduce drops the groups with a message | ok: runs on a sphere, refused: angle 0 | ok: the dialog's fields, live group count, a typed angle, OK keeps the feature, Cancel removes it, Edit Feature reopens it; every group is drawn in its own colour, well separated | ok | - | Accurate and By curvature methods are not implemented |
| Combine Face Groups `mesh.combine_face_groups` | n/a | n/a | n/a: listed disabled | n/a | - | |

MODIFY

| Operation | API | MCP | UI | docs | perf | Notes |
|-----------|-----|-----|----|------|------|-------|
| Reduce `mesh.reduce` | ok: default half the triangles (a 1 728-triangle sphere: 700 to 864 come out, volume within 3 %), the body keeps its id and nothing is created, one undo step each (undo / redo), a value alone picks the type (`proportion`), Tolerance 0.2 mm, Uniform remesh type to a count (stays closed), `feature.edit` changes the count and the type, a refused edit changes nothing, save / reopen regenerates the same triangles; refused: faces 0, proportion 150, tolerance -1, an unknown type and remesh type, a body that is not a mesh | ok: `faces` 300 on a 528-triangle sphere, refused: faces 0, proportion 0, a solid body, no body argument | ok: the button opens a dialog with Mesh body, Type, Face Count, Remesh Type, Preserve Sharp Edges and Preserve Boundaries, it says "reduced 1728 to ..." while it is open, Cancel puts the mesh back, OK keeps the feature, Edit Feature shows the type and the count and a new type brings its own field, the browser row shows the new count | ok | - | Preserve Boundaries off and meshes with holes are not exercised |
| Remesh `mesh.remesh` | ok: Density 1 (more than 3 000 triangles from 1 728), an Edge Length of 3 mm (mean edge 2.2 to 3.8 mm, closed), save / reopen; refused: density 2, length 0, an unknown type | ok: density 1 grows the mesh, it stays closed; refused: density 3, length -1 | ok: dialog fields Mesh body, Type, Density, Edge Length and Preserve Sharp Edges, "remeshed 1728 to ...", Cancel | ok | - | the Adaptive type is covered in the kernel only (`remesh_density_and_length`) |
| Smooth `mesh.smooth` | ok: smoothness 0 leaves the volume unchanged to 1e-9, 1 keeps the triangle count and the shape (the sphere's volume grows 2 %, see Remaining issues); refused: 1.5 | ok: default smoothness keeps the triangles; refused: 2 | ok: dialog fields Mesh body, Smoothness, Preserve Sharp Edges and Preserve Boundaries, "smoothed ...", Cancel | ok | - | noise removal is checked in the kernel (`smooth_removes_noise_and_zero_changes_nothing`) |
| Convert Mesh `mesh.convert` | ok: all six methods on a sphere report `deviation_max`, `deviation_mean`, `deviation_rms`, `deviation_within` and `deviation_tolerance` (0.1 % of the diagonal), faceted and prismatic lie on the mesh (below 1e-6 mm), hybrid below 0.2 mm, subdivision, patches and auto surface below 0.3 mm; the mesh stays and each conversion adds one B-rep body; the existing tests convert a cube (valid solid, mesh kept) and keep a cube sharp with auto surface; refused: unknown method, `controls` 8 for subdivision, `controls` 4 for patches, `patches` 0 | ok: faceted through `mesh_convert` with its metrics; refused: unknown method | ok: the dialog picks the method (prismatic first, faceted through `feature.edit` gives a face per triangle), the dialog shows the messages (patch counts, deviation) | ok | 3 990 (Auto Surface of 101 568 triangles, release) | the Hybrid and Prismatic accuracy on real parts is covered by older, ignored tests that need the user's files |
| Move / Copy, Pattern, Delete of a mesh body | ok: move, linear pattern (three meshes), delete and undo; Combine with a solid is refused with "mesh body" | - | - | ok | - | existing `mesh_bodies.rs` |
| Direct Edit, Plane Cut, Shell, Combine, Reverse Normal, Erase And Fill, Mesh Align, Texture Extrude, Separate | n/a | n/a | n/a: listed disabled, and a test pins the list | n/a | - | |
| Scale Mesh, Physical Material, Appearance, Change Parameters, Compute All | - | - | - | - | - | shared entries of the MODIFY menu; not looked at |

INSPECT

| Operation | API | MCP | UI | docs | perf | Notes |
|-----------|-----|-----|----|------|------|-------|
| Mesh Info `mesh.info` | ok: triangles, closed, pieces, face groups, boundary edges, volume and area of a sphere within 3 % of the true values, mean edge length, refused for a solid body and for a body that does not exist | ok: counts and closedness after the edits | ok: the status bar says "12 triangles" and "closed" | ok | - | |
| Deviation Analysis `inspect.deviation` | ok: the reference defaults to the first mesh body; a faceted conversion is 0 from its mesh (maximum below 1e-6, all within the tolerance), moved 1 mm the maximum is 0.8 to 1.05 mm, the mean above 0.3 and under half within; `inspect.analysis_edit` with a tolerance of 2 mm takes it all in; listed in the Analysis folder; save / reopen keeps it; refused: no mesh body, tolerance 0, a reference that does not exist | ok: runs against a mesh and reports `bodies_from_reference`; refused: tolerance 0 | ok: the button opens the dialog (Reference, Tolerance, Opacity, the numbers); the converted body is drawn green on the mesh and cold / warm when moved 3 mm along the diagonal, the mesh itself is not coloured; Cancel removes it | ok | - | a B-rep body as the reference and several covered bodies are not tested; the colours are per tessellation vertex |
| Display Mesh Face Groups | - | - | ok: the entry turns the group colours off and on and says so in the status bar (`analysis_ui_tests`); with groups every group is drawn in its own colour (`mesh_ui_tests`) | ok | - | |
| The other analyses on a mesh body (Zebra, Draft, Curvature Map, Section, Center of Mass, ...) | ok: they run on a mesh, a sheet and both; a section of a 10 mm cube mesh is 100 mm2 and its draft from +Z has the top positive (`audit_inspect`, existing) | - | - | ok | - | |

Cross-cutting

| Check | API | MCP | UI | Notes |
|-------|-----|-----|----|-------|
| The mesh tools wait for a mesh body | ok: the palette (`matching_commands`) offers the six mesh commands only when the document has a mesh body, not for a solid body | - | ok: the buttons are disabled without one (no dialog, no feature) and say "(needs a mesh body)" | `Context::HasMeshBodies` is new |
| Every command is a tool and a ribbon entry | ok: `registry_is_consistent` covers every registered command | schema: all seven are tools that match the registry | ok: the MESH tab's panel menus list every mesh tool; exactly the seven commands above are enabled and thirteen are disabled | the disabled ones are the gap list |
| Undo / redo | ok: one undo step each, redo | ok: four undos take back the deviation, the conversion, the face groups and the remesh and leave the smoothed mesh | - | |
| Save / reopen | ok: Reduce, Smooth, Remesh, Convert Mesh and Deviation survive and regenerate the same mesh; a reopened copy regenerates after a feature is suppressed | - | - | |
| Refused input leaves no trace | ok: 21 refusals (17 bad settings, four for a solid body) add no feature; a refused `feature.edit` changes nothing | ok: 11 refusals come back as `isError` messages and add no feature | - | |

### Not covered

Tested nowhere (or only in the kernel), so do not read the tables above as a
guarantee for them:

- The Insert Mesh file chooser; importing 3MF through the API or MCP, and OBJ
  files that were not exported by DeuteriumCAD (groups, units, build items); large
  files.
- Tessellate, Create Mesh Section Sketch, Repair, Combine Face Groups,
  Direct Edit, Plane Cut, Shell, Combine, Reverse Normal, Erase And Fill, Mesh
  Align, Texture Extrude and Separate: not implemented.
- Generate Face Groups Accurate and By curvature, and combining, splitting and
  painting groups: not implemented.
- Reduce, Remesh and Smooth on meshes with holes, with Preserve Boundaries or
  Preserve Sharp Edges off, and on large meshes: the tests use closed spheres
  of 528 to 1 728 triangles (the kernel tests run the Adaptive Remesh type
  once and no other of these cases); the dialogs with typed values (only the
  defaults and `feature.edit` were driven).
- Deviation Analysis with a B-rep body as the reference, with several covered
  bodies or hidden ones, its tolerance slider and opacity, and a colour map on
  the mesh itself (the ignored picture tests draw one for the user's files).
- Convert Mesh methods other than faceted through MCP; the dialog for
  subdivision, patches and auto surface (patch count and control points).
- Mesh display modes (shaded, wireframe) and mesh to B-rep accuracy settings
  (not implemented).
- Meshes of millions of triangles in the UI (background work, progress and
  cancel, MTC-07 in the spec).
- The `#[ignore]` tests that need the user's meshes (`cad-api/src/tests/mesh_renders.rs`,
  `mesh_bodies.rs::hybrid_conversion_of_hard_surface_stls`) and the older
  `cad-mesh` timing tests were not run for this audit.

### Fixes made

Found while finishing the branch, with their tests:

| # | Problem | Fix | Regression test |
|---|---------|-----|-----------------|
| 1 | The unfinished branch had its line endings changed to CRLF in 22 files (its commit showed 33 547 lines added and 31 390 removed for 2 504 and 347 real ones) | converted back to LF | none (`git diff --stat` against the base) |
| 2 | Profiling code (`DEUTERIUMCAD_PROFILE`, `eprintln!`, `std::time::Instant` in unconditional kernel paths: `Instant::now()` panics on `wasm32`) in the quad remesher, `cad-subd`'s fit and patch solvers | removed | none |
| 3 | The new Deviation analysis kind made `cad-app` not compile (the analysis dialog's exhaustive match) and nothing drew it: no dialog fields, no viewport colours | dialog fields (Reference, Tolerance, Opacity, the numbers), the viewport colours by the distance from the reference body (cached per reference version), the reference is not coloured | `deviation_colours_the_converted_body_by_its_distance_from_the_mesh` (UI) |
| 4 | `cad-app` did not compile for a second reason: the timeline glyph match did not cover the new `MeshEdit` feature | a glyph | `reduce_remesh_and_smooth_open_their_dialogs_and_cancel_puts_the_mesh_back` |
| 5 | Out-of-range Convert Mesh and Face Groups settings were clamped or accepted silently (`controls` 100 became 12, `patches` 0 became 6, an angle of 0 or 500 degrees and a negative minimum size went through) | refused with the allowed range before a feature is added, by the same code for the command and for `feature.edit` | `bad_settings_are_refused_before_a_feature_is_added` (API), `bad_mesh_settings_come_back_as_messages` (MCP) |
| 6 | `feature.edit` on a mesh feature applied the valid settings of a change and then refused the rest, leaving the feature half edited | the change is applied to a copy and kept only when all of it is valid | `feature_edit_reopens_a_mesh_edit_and_a_refused_edit_changes_nothing` |
| 7 | Convert Mesh reported a deviation only for the organic methods | every method reports `deviation_max`, `deviation_mean`, `deviation_rms`, `deviation_within` and `deviation_tolerance` (and a message), the dialog shows them | `convert_mesh_reports_how_far_the_result_is_from_the_mesh` |
| 8 | The Reduce, Remesh, Smooth and Convert Mesh dialogs showed nothing of what they made | they show the feature's first messages (the triangle counts, the deviation) | `reduce_remesh_and_smooth_open_their_dialogs_and_cancel_puts_the_mesh_back`, `convert_mesh_dialog_picks_the_method` |
| 9 | The mesh commands were offered in the palette and enabled on the ribbon for any body | `Context::HasMeshBodies`; disabled with "(needs a mesh body)" | `the_palette_offers_the_mesh_commands_only_with_a_mesh_body`, `the_mesh_tools_need_a_mesh_body` |
| 10 | The unfinished tests: `hybrid_finds_the_cylinder_of_a_rounded_cylinder` asked for Fast groups at 5 degrees on a 64-sided cylinder whose facets turn 5.6 degrees (334 groups, no cylinder); a single-element loop failed clippy; a duplicate `"density"` pattern in the unit table failed clippy; a command description and a tooltip had runs of blanks where a line had been joined | the angle is 8 degrees, the loop is flat, the pattern is gone, the strings are repaired | the tests themselves |

### Performance

`cargo test --release -p cad-model auto_surface_timing -- --ignored --nocapture`
on the generated noisy blob (30 mm, 0.03 mm noise, about 100 000 triangles),
Auto Surface with 4 000 patches and 6 control points per side, run once when
the audit was closed on a machine shared with other work (3 build jobs):

| Stage | ms |
|-------|----|
| Layout (quad remesh of the 101 568-triangle blob) | 376 |
| Fit of the control cage | 531 |
| Patch fit (4 096 patches of 6 x 6 control points) | 3 068 |
| Body (B-rep from the patches) | 11 |
| **Total** | **3 990** |
| Validation of the 4 096-face body (0 issues) | 743 |

The fit reached a maximum deviation of 0.036 mm, a mean of 0.0075 mm and an RMS
of 0.0095 mm, with all vertices within the 0.1 mm tolerance of the test.

No timings of Reduce, Remesh, Smooth or Deviation Analysis were taken. The
kernel is deterministic (every point is measured on its own, the decimation
and smoothing run in a fixed order), but only the regeneration after a reopen
is tested, not the thread count.

### Remaining issues

- Smooth at the strongest setting grows a closed sphere mesh by about 2 %
  instead of shrinking it: the volume of a 1 728-triangle sphere (inscribed in
  the true sphere, 4 188.8 mm3) went from 4 153.6 to 4 240.2 mm3 at smoothness
  1. The noise removal itself is tested in the kernel.
- The Deviation colours are per tessellation vertex: the middle of a large
  planar face is not sampled, so a face that bows away from the mesh between
  its corners shows the colours of its corners.
- The Deviation dialog shows the reference's id and cannot change it (the
  command takes `reference`); its numbers are those of the dialog's last edit.
- Remesh refuses an edge length that would make more than five million
  triangles.
- Reduce, Remesh and Smooth drop the body's face groups (they number the old
  triangles); Generate Face Groups has to be run again.
- Everything under "Not covered".
