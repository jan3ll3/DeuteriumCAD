# Audit: FORM environment

Scope: checklist §8 (and the Create Form line of §2.1), the FORM contextual
tab (CREATE, MODIFY, SYMMETRY, UTILITIES, FINISH FORM), the cage display,
picking and dragging, every `form.*` command, the Form feature in the
timeline and its regeneration, and the `cad-subd` crate (evaluation,
subdivision, creases). Specs: `docs/behaviour/form.md` (FM-01 …
FM-21) and `design-workspace.md` §6.

How each column was checked:

- **API**: `cad_api::execute` with valid inputs, invalid inputs (bad sizes,
  angles for lengths, out-of-range picks, unknown modes, a form id that is
  not a form, a frozen form), expressions with units, on an empty document
  and on a 5046-face form; one undo step each, undo / redo, save to `.cadt`
  and reopen, rollback, an earlier form edited later in the timeline (the
  later features reused). Every CREATE, MODIFY, SYMMETRY and UTILITIES
  command also runs through one loop that asserts the change, one undo
  step, undo back to the timeline before, redo, every body valid, and then
  saves and reopens the document (same timeline, same volumes); the
  rollback of a form that would not regenerate has a test of its own
  (`commands::form::tests`). Tests `crates/cad-api/src/tests/form_audit.rs`
  and `tests/forms.rs`.
- **MCP**: `cad_mcp::call_tool` on `McpServer::headless()`: every `form_*`
  tool listed with its schema (edges as vertex pairs, Face's points as
  3D), each run once and its effect read back with `form_info` (the vertex
  moved by the translation, faces added by Insert Edge / Subdivide /
  Bevel, creases, frozen vertices, symmetry set and cleared, the flattened
  vertices on a plane, welds counted, openings closed), errors returned as
  `isError` results with the API's message. Tests
  `crates/cad-mcp/src/form_tests.rs`.
- **UI**: the real application headless (`crate::headless::new_app`).
  `crates/cad-app/src/form/ribbon_tests.rs` drives every entry of the FORM
  CREATE, MODIFY, SYMMETRY and UTILITIES menus from the ribbon on a
  selection that suits it (picked vertices, edges or faces; the sketches or
  the target body selected; a strip, a cut sheet, a box with a hole, a tube
  with a gap where the tool needs one): its dialog opens with the form,
  body, picks, sketches and target filled in (or the tool runs at once),
  Run, the change checked, one undo step, the status names the tool, undo
  restores the timeline and redo repeats it; the display settings make no
  undo step. `form/tests.rs` covers Cancel, a second Create Form, picking,
  drags, keys, Esc, Edit Feature and the Edit Form window; the FORM menus
  are also in `design_audit_tests.rs` (outside the environment they answer
  "create a form shape first").
- **docs**: a row in `docs/commands.md` (FORM section), the user guide's
  "Freeform modelling (FORM)", the behaviour spec and the checklist mark.
- **perf (ms)**: best of three on a shared, fully loaded 16-core machine
  (other agents were building; read the numbers as upper bounds; measured
  again after the review fixes), on a
  29 × 29 × 29 box form of 5046 faces unless the row says otherwise, as
  `cargo test -p cad-api form_command_timings -- --ignored --nocapture`
  prints them (the command including the regeneration of the form).

## Commands

| Operation | API | MCP | UI | docs | perf (ms) | notes |
|---|---|---|---|---|---|---|
| `form.box` | ✓ | ✓ | ✓ | ✓ | 0.5; 30 a side: 48 | `form` param added (was missing: shapes went into the last form); sizes checked positive; `symmetry` at creation added; the faces of every primitive are counted before its cage is built (500 a side built 1.5 million quads before the refusal); with the default form behind the freeze bar a shape starts a Form feature of its own (it failed with "Form1 is frozen") |
| `form.plane` | ✓ | ✓ | ✓ | ✓ | 0.2; 30 a side: 10 | lengths as expressions with units (`2 cm`, `2*w`) |
| `form.cylinder` | ✓ | ✓ | ✓ | ✓ | 0.5; 30 a side: 10 | an angle given as a diameter is refused |
| `form.sphere` | ✓ | ✓ | ✓ | ✓ | 0.5; 30 a side: 8.8 | |
| `form.torus` | ✓ | ✓ | ✓ | ✓ | 0.9; 30 a side: 8.9 | tube thicker than the ring refused |
| `form.quadball` | ✓ | ✓ | ✓ | ✓ | 0.4; 30 a side: 63 | |
| `form.pipe` | ✓ | ✓ | ✓ | ✓ | 1.3; 30 × 30: 8.6 | **fixed**: rings twisted half a turn where the path's tangent passed through vertical (frames from the tangent alone); now rotation-minimising frames (`transport_frames`), closed paths close up |
| `form.face` | ✓ | ✓ | ✓ | ✓ | 0.1 | **fixed**: the dialog could not take its points (`array` fields came through as a string); `points3` type and parser; coincident corners refused; **fixed**: a face apart from the edited body was put into that body's cage, turning a closed body into a sheet; it is now a body of its own, and joins only where a corner meets |
| `form.extrude` | ✓ | ✓ | ✓ | ✓ | 0.9 | **fixed**: a strip one face wide (e.g. `faces_height` 1) could not be evaluated (see `cad-subd` below); zero distance refused |
| `form.revolve` | ✓ | ✓ | ✓ | ✓ | 1.0 | **fixed**: a profile ending on the axis made degenerate faces; it now makes poles (star points, a closed ball from a half circle); touching the axis elsewhere or in a partial turn is refused; closed results face outward; an angle beyond ±360° is refused (it was clamped) |
| `form.sweep` | ✓ | ✓ | ✓ | ✓ | 0.9; 30 × 30: 12 | **fixed**: the profile was only moved along the path; it now turns with it; a path in the profile's own sketch is refused |
| `form.loft` | ✓ | ✓ | ✓ | ✓ | 0.5 | sections are not matched for direction (open issue) |
| `form.info` | ✓ | ✓ | – | ✓ | 7.1 | `corners` and `counts` added |
| `form.edit` translate | ✓ | ✓ | ✓ | ✓ | 40 | **fixed**: a vertex number past the cage's end panicked; now refused with the range; vertex numbers and edges as whole floats (`3.0`) accepted, as feature ids were; an edit that would leave no faces (welding the corners of a one-face plane) is refused before it is stored (it failed in regeneration) |
| `form.edit` rotate / scale | ✓ | ✓ | ✓ | ✓ | 7.0 (r) | `rotate` without `rotate_axis` was ignored; now about z; zero axis and non-positive scale refused |
| `form.edit` extrude | ✓ | ✓ | ✓ | ✓ | 56 | zero distance refused; frozen vertices and symmetry are not applied to extrusions (open issue) |
| `form.edit` with Mirror - Internal | ✓ | ✓ | ✓ | ✓ | 65 | partners found through a hash grid (`VertexLookup`) |
| `form.insert_edge` | ✓ | ✓ | ✓ | ✓ | 42 | **fixed**: `other_side` was missing from the schema; asking for the other side of an open edge used the same side silently, now refused |
| `form.insert_point` | ✓ | ✓ | ✓ | ✓ | 43 | Simple only (no Exact insertion mode) |
| `form.subdivide` | ✓ | ✓ | ✓ | ✓ | exact 174; simple 170; one face 41; exact level 2 (→ 80 736 faces) 1155; level 3 refused in 0.2 | **new**: exact Catmull-Clark refinement (`cad_subd::refine`, default; the limit position of every vertex is kept), `levels`, refusal over 100 000 faces before building; with `faces`, `levels` over 1 and an explicit `mode` exact are refused (they were ignored, exact silently fell back to Simple); level 2 of the 5046-face form works end to end, level 3 (322 944 faces) is over the limit |
| `form.crease` / `form.uncrease` | ✓ | ✓ | ✓ | ✓ | 39 / 6.8 (r) | |
| `form.delete` | ✓ | ✓ | ✓ | ✓ | 36 | nothing picked: refused (was a no-op undo step); deleting an edge removes its faces (the spec merges them, open issue) |
| `form.fill_hole` | ✓ | ✓ | ✓ | ✓ | 55 (an opening of 116 edges) | Fill Star only |
| `form.erase_fill` | ✓ | ✓ | ✓ | ✓ | 41 | **fixed**: on an open form it filled whichever opening was listed last (an end of a tube instead of the hole it made); now `cad_subd::form::erase_and_fill` fills its own hole; picked faces accepted; an open-edge vertex refused |
| `form.weld` / `form.merge_edge` | ✓ | ✓ | ✓ | ✓ | 8.0 (r) / 8.1 (r) | `mode` to_second added (the first-to-second weld); an odd number of vertices refused; corners no longer repeated after a weld; **fixed**: a single picked vertex welded every open-edge pair in reach; now refused ("pick vertices in pairs") |
| `form.unweld` | ✓ | ✓ | ✓ | ✓ | 5.9 (r) | |
| `form.bridge` | ✓ | ✓ | ✓ | ✓ | 65 (two openings of 64 edges, 20 faces across) | **fixed**: its `faces` count was read as face numbers first, so every Bridge with `faces` failed ("'faces' must be an array of ids"); the UI no longer fills face picks into it |
| `form.bevel` | ✓ | ✓ | ✓ | ✓ | 41 | no segments (open issue) |
| `form.slide` | ✓ | ✓ | ✓ | ✓ | 37 | |
| `form.pull` | ✓ | ✓ | ✓ | ✓ | control points 37; surface points 57 | `pull_type` surface_points added; nearest points found in parallel (each vertex on its own) |
| `form.match` | ✓ | ✓ | ✓ | ✓ | 38 | position only (open issue) |
| `form.flatten` | ✓ | ✓ | ✓ | ✓ | 4.0 (r) | an unknown plane is refused (was ignored) |
| `form.interpolate` | ✓ | ✓ | ✓ | ✓ | 49; points to surface 47 | 2118 ms → about 10 ms in the kernel (stencils once, not a closed copy of the cage built 500 times); `mode` points_to_surface added |
| `form.thicken` | ✓ | ✓ | ✓ | ✓ | 111 (4900-face sheet) | zero thickness refused; no end treatments (open issue) |
| `form.freeze` / `form.unfreeze` | ✓ | ✓ | ✓ | ✓ | 45 / 6.4 (r) | |
| `form.mirror_internal` | ✓ | ✓ | ✓ | ✓ | 51 | mirror pairs 33 → 11 ms (hash grid instead of a scan per vertex) |
| `form.circular_internal` | ✓ | ✓ | ✓ | ✓ | 44 | zero axis and more than 64 copies refused; a count outside 2–64 is refused with that range (the message said "faces") |
| `form.mirror_duplicate` | ✓ | ✓ | ✓ | ✓ | 114 (4900-face sheet) | **fixed**: corners were not copied; a form across the plane gave "edge used twice", now "the form must lie on one side of the mirror plane" |
| `form.circular_duplicate` | ✓ | ✓ | ✓ | ✓ | 257 (4900-face quarter, four copies) | **fixed**: corners were not copied; overlapping copies now say so instead of "vertex joins two separate fans" |
| `form.clear_symmetry` | ✓ | ✓ | ✓ | ✓ | 5.7 (r) | |
| `form.isolate_symmetry` | ✓ | ✓ | ✓ | ✓ | 6.3 (r) | removes the whole body's symmetry, not just the picked faces (checklist now `[~]`) |
| `form.repair` | ✓ | ✓ | ✓ | ✓ | 15 | **fixed**: when the face turned the wrong way was the first one, Repair turned all the others to agree with it, leaving the body inside out; each piece now keeps the way most of its faces look (a closed piece faces outward) and the note counts the faces turned |
| `form.make_uniform` | ✓ | ✓ | ✓ | ✓ | 55 | **fixed**: iterations 101–500 were silently clamped and over 500 the error spoke of "faces"; outside 1–100 is now refused with that range |
| `form.convert` | ✓ | ✓ | ✓ | ✓ | form → Base Feature 208 | closed meshes only (open issue); a form with no bodies is refused before an empty Base Feature; the ribbon tooltip claimed B-rep → form, fixed |
| `form.display_mode` | ✓ | ✓ | ✓ | ✓ | 0.0 | **fixed**: `mode` was ignored everywhere and the command did nothing in the application over the bridge; now the application sets it (Ctrl+1 / 2 / 3 added), headless checks `mode` |
| `form.performance` | ✓ | ✓ | ✓ | ✓ | 0.0 | **fixed**: `on` ignored, nothing in the application over the bridge |
| `document.save` / `document.open` with a 5046-face form | ✓ | – | – | – | save 66; open + regeneration 146; regenerate, nothing changed 2.6 | the cage round-trips exactly (FM-17) |

(r): the command left the cage as it was (turning one vertex about itself,
uncreasing an edge that was not creased, welding with no pair in reach,
flattening vertices already flat, …), so the form's regeneration was
reused and the row shows the command's own cost. Every other row includes
regenerating the form's 5046 bicubic faces (about 40–90 ms of it).

## Application entries

| Entry | UI | notes |
|---|---|---|
| CREATE > Create Form (SOLID, SURFACE) | ✓ | **fixed**: a second Create Form put its first shape into the previous form (the shape dialogs passed neither `form` nor `new`); the shape dialogs now carry `form` and `new` |
| FINISH FORM | ✓ | back to the tab it came from |
| Edit Feature on a Form feature (timeline double-click, browser and timeline menus, properties Edit, double-click on its body, `feature.edit` from the search) | ✓ | **fixed**: opened an empty feature dialog; now enters FORM on that form |
| Cage display (Control Frame, Box, Smooth) | ✓ | edges cached per revision (a `BTreeSet` and a clone of the cage were built every frame) |
| Picking (vertex, edge, face; Shift) | ✓ | 20 172 edges: 9.45 → 0.80 ms with nothing under the cursor, 1.11 → 0.09 ms on a vertex (one projection per vertex instead of three per edge, no clone, cached edges; same picks) |
| Dragging the picks | ✓ | **fixed**: the drag picked under the pointer after it had moved past the drag threshold, so a drag that started on a vertex often missed it; now picked at the press origin. A form over 1500 faces (or with Better Performance) drags as a cage: a 10 088-face cage step 296 → 14 ms (49 ms in the first measurement), the surface rebuilt once on release, one undo step. **fixed** in review: the release only regenerated (a form that failed stayed failing, no status, no autosave); the move is now run as `form.edit` from where the drag started, with its rollback and status. The cage's edges are cached on its faces, not on the document revision, so a drag no longer rebuilds them every frame |
| Edit Form window | ✓ | Apply with nothing set no longer makes an empty undo step |
| MODIFY tools with options (Insert Edge, Insert Point, Subdivide, Merge Edge, Bridge, Weld, Bevel, Slide, Pull, Match, Flatten, Interpolate, Thicken, Make Uniform) | ✓ | **fixed**: they ran at once with the defaults (Thicken always 2 mm, Bevel always 0.25 …); now their parameters open prefilled with the picks (Pull and Match with the selected target body; Bridge's `faces` left for the count across). Each driven from the ribbon in `ribbon_tests.rs` |
| MODIFY tools without options (Crease, UnCrease, Fill Hole, Erase And Fill, UnWeld, Freeze, UnFreeze, Delete), SYMMETRY Clear / Isolate, Repair, Convert | ✓ | run at once; status "… done" or the command's note; each driven from the ribbon in `ribbon_tests.rs` (Repair on a body that no longer regenerates, Convert of the form and of a selected mesh) |
| CREATE shapes, SYMMETRY with options (Mirror / Circular - Internal and Duplicate), Make Uniform | ✓ | parameters prefilled (the edited form, the selected sketches for Pipe, Extrude, Revolve, Sweep and Loft, YZ for the mirrors); each shape goes into the edited form; each driven from the ribbon in `ribbon_tests.rs` |
| Command form fields | ✓ | **fixed**: integer and id fields were sent as floats (`3.0`), which the API refused ("'form' must be a feature id") for every FORM dialog that names its form; integers stay integers, and the API also takes whole floats |
| Ctrl+1 / Ctrl+2 / Ctrl+3 | ✓ | new (editable in the keymap as `form:box`, `form:frame`, `form:smooth`) |
| Esc | ✓ | closes the Edit Form window, cancels a drag (nothing to undo), then drops the cage picks |
| Undo / redo with picks | ✓ | **fixed**: picks the cage no longer had stayed selected after an undo and were sent to the next command |
| Spacebar search | ✓ | the MODIFY / SYMMETRY / UTILITIES commands are listed when a Form feature exists (new `Context::Form`), the shapes in model mode, none while sketching |

## `cad-subd`

| Operation | Before | After | notes |
|---|---|---|---|
| `check` (5046 faces) | 19.4 ms | 5.7 ms (1 thread), 5.0 ms (4 threads) | open cages evaluated directly (`Cage::topology_open`) instead of gluing a reversed copy; one map entry per edge instead of a `Vec` |
| `limit_points` | 22.5 ms | 6.0 ms (1 thread), 5.8 ms (4 threads) | |
| `surface_body` (the regeneration core) | 95.0 ms | 41.2 ms (1 thread), 50.7 ms (4 threads) | the patches' control points worked out directly from the positions (`acc::control_nets`) instead of building lists of weights first; surfaces and edge curves built in parallel, put together in quad order |
| patch control points | 39.6 ms (1 thread), 31.6 ms (4 threads) + 3.8 ms (1 thread), 4.4 ms (4 threads) (weights, then points) | 2.6 ms (1 thread), 3.2 ms (4 threads) (`control_nets`) | the same points to 1e-12 (tested); the weights (still used to fit cages to meshes) are worked out once per vertex and corner instead of four and five times |
| B-rep faces from the patches | – | 29.7 ms (1 thread), 32.8 ms (4 threads) | the rest of a form's regeneration |
| `mirror_pairs` | 32.8 ms | 9.4 ms (1 thread), 9.9 ms (4 threads) | hash grid |
| `interpolate` (900 vertices) | 2118.5 ms | 7.7 ms (1 thread), 11.1 ms (4 threads) | stencils once, Jacobi rounds in parallel (fixed-order sums) |
| Exact subdivision, levels 1 / 2 / 3 (first version → after the review) | – | 1 thread: 3.2 → 1.8 / 17.2 → 8.2 / 75.3 → 31.7 ms; 4 threads: 5.5 → 2.0 / 32.7 → 8.0 / 60.5 → 40.2 ms; 8 threads: 3.7 → 1.7 / 17.3 → 8.6 / 190.6 → 33.1 ms | new; 5046 → 20 184 → 80 736 → 322 944 faces. The first version was slower on more threads (a `Vec` of sharp neighbours allocated per vertex, a parallel sort of every quad side, the output assembled by `extend` and `flat_map_iter`); now the edge table is a counting sort, the vertex rule allocates nothing, the outputs are written in place and loops under 2048 items run as one task. Both versions are kept side by side (`refine/tests.rs`): the same cages bit for bit, the same for 1, 4 and 7 threads. Best of three runs of `cargo test -p cad-subd subdivision_timings -- --ignored --nocapture` on the fully loaded machine: extra threads found no free cores, so no parallel speed-up showed, but none costs time any more |
| `surface_body` of the level-2 cage (80 736 faces, 161 472 B-rep edges) | – | 1342 ms (1 thread), 1204 ms (4 threads) | why a form body stops at 100 000 faces: level 3 would be four times the time and memory of this B-rep, every regeneration |
| `insert_edge_loop`, `erase_and_fill` | 1.2 ms, – | 0.8 ms (1 thread), 0.9 ms (4 threads), 3.8 ms (1 thread), 4.3 ms (4 threads) | |

**Fixed in the kernel**: open cages with an inner edge between two open-edge
vertices (any strip one face wide: `form.plane` 1 × n, `form.extrude` with
`faces_height` 1, sweeps of one-segment profiles) failed with "edge used twice
in the same direction": the reversed copy they were glued to shared those
edges. `Cage::topology_open` evaluates them directly; the surface is the same
for every cage that worked before (identical stencils).

GPU: none of these operations needed it once the algorithms were fixed; the
heavy ones (exact subdivision, the patch stencils, the B-rep faces) are
parallel on the CPU, deterministic for any thread count. Tested for 1, 4
and 7 threads: exact subdivision (`refine/tests.rs`), the patch control
points, the B-rep body (its surfaces, curves and names), the limit
stencils, Interpolate and Pull on cages of 700 to 1200 faces
(`form/tests.rs`), and `form.pull` (both kinds), `form.edit` and
`form.interpolate` through `cad_api::execute` on a 1014-face form
(`form_audit.rs`).

## Fixes made

All with regression tests (named after what they check):

1. Shapes went into the last Form feature after a second Create Form (UI)
   and a bad `form` id silently made a new Form feature (API).
2. Out-of-range vertex numbers panicked `form.edit`, `form.flatten`,
   `form.interpolate` (now `check_refs`).
3. `form.bridge` never worked with `faces` given.
4. `form.erase_fill` filled the wrong opening on open forms.
5. Pipes twisted where the path turned through vertical; sweeps did not
   turn with the path.
6. One-face-wide open strips could not be evaluated.
7. Revolving a profile that ends on the axis made degenerate faces (now
   poles); closed revolves face outward.
8. Mirror / Circular - Duplicate dropped corners; mirror duplicating a form
   across the plane gave a topology error instead of saying why.
9. `form.display_mode` / `form.performance` ignored their arguments and did
   nothing over the bridge.
10. Edit Feature on a Form feature opened an empty dialog.
11. Drags missed the element they started on.
12. FORM dialogs could not run (ids sent as floats; Face's points as a
    string).
13. MODIFY tools with options ran with their defaults only.
14. Stale picks after undo; Esc did not drop picks.
15. A frozen Form feature (behind the freeze bar) could still be edited.
16. `form.insert_edge` lacked `other_side` in its schema; rotate without an
    axis was ignored; zero extrude / thickness / axis and negative sizes
    made broken bodies.
17. In review: Repair Body turned a body inside out when its first face
    was the one facing the wrong way.
18. In review: a Face apart from the edited body was put into its cage
    (a closed body became a sheet).
19. In review: a big form's drag ended with a bare regeneration (no
    rollback, no status); it now ends as `form.edit`.
20. In review: a shape with no `form` failed while the default form was
    behind the freeze bar; it now starts a Form feature.
21. In review: inputs that were quietly changed or ignored are refused
    with their range: a single vertex to Weld or Merge Edge, `levels` or
    `mode` exact with picked faces in Subdivide, a revolve beyond 360°,
    Make Uniform iterations outside 1–100, Circular counts outside 2–64;
    whole floats are accepted as vertex numbers; primitives are counted
    before they are built; an edit that would leave no faces is refused;
    the circular-duplicate overlap message lost a run of spaces.
22. Stale checklist marks: Create Form `[ ]` → `[x]`; Symmetry and
    Utilities `[x]` → `[~]` (Isolate Symmetry, Convert of B-rep or open
    meshes); the FORM tab line `[~]` → `[x]`.

## Remaining issues

- No 3D manipulator, soft selection, loop / ring picks or grow / shrink.
- Insert Edge / Insert Point have no Exact mode (uniform Catmull-Clark
  cannot insert a knot exactly); Fill Hole has no Reduced Star / Collapse;
  Bridge needs openings of equal length and has no Follow Curve; Bevel has
  no segments; Merge Edge works within one body.
- Match is by position only and not associative; Thicken has no end
  treatments; deleting an edge removes its faces instead of merging them.
- Isolate Symmetry removes the whole body's symmetry; frozen vertices and
  symmetry are not applied to Alt-extrusions.
- Loft sections are not matched for direction; Box / Plane have no 2-Point
  or One Side placement; one mirror plane at creation.
- Convert takes closed meshes only, and no B-rep body.
- A crease that ends inside the surface (a dart) is evaluated with the
  smooth rule, so exact subdivision moves its end slightly.
- On this shared machine parallel speed-ups did not show (the machine was
  at 100 % with other agents' builds, so four or eight threads were no
  faster than one); since the review the parallel code is no slower than
  one thread either. Re-measure on an idle machine.
- A form body has at most 100 000 faces: Exact Subdivide of a 5000-face
  cage works at level 2 (80 736 faces, 1.2 s end to end) and is refused at
  level 3 (322 944 faces). The kernel subdivides that in 32 ms; it is the
  B-rep (a bicubic face per cage face, 1.2 s and 160 000 edges at level
  2) and its tessellation that would not fit an interactive session. A
  display-only refinement of the cage would lift it.
- `cargo check --target wasm32-unknown-unknown` was not run: the target is
  not installed on this machine (installing it would download it). The
  core crates gained no dependency; `cad-subd` (built into `cad-doc`) only
  uses rayon, as before; `cad-api`, which gained rayon, is not one of the
  crates the check covers.
