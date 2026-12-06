# Audit: sketch modify tools, constraints, dimensions and the solver

Scope: every sketch MODIFY tool (checklist 1.3), every constraint and
dimension with the named parameters (1.2 dimension lines, 1.4), the degree
of freedom display and the solver (`crates/cad-sketch/src/solver.rs`,
`constraint.rs`, `auto.rs`), through the command API, the MCP server and
the desktop application. Behaviour spec: `docs/behaviour/sketch.md`
sections 4 to 6 and 10.5 to 10.7, acceptance statements FIL, CHA, TRIM,
EXT, BRK, SCL, OFF, BLD, MOV, DEL, CST, DIM and the new SLV-01 to SLV-04
and DIM-20.

How each row was exercised:

- **API**: `crates/cad-api/src/tests/audit_sketch_modify_constrain.rs`. On
  a realistic model (a plate extruded from a sketch dimensioned by the user
  parameter `W`, and a working sketch with a dimensioned slot, a bolt
  circle of holes, a construction line and a spline) every command runs
  with invalid arguments (each must fail, change nothing and leave no undo
  step), then with valid ones using expressions and units (`0.5 cm`, `T/2`,
  `W/6`, `80 deg`, `Len=2.5 cm`); the valid run must be one undo step that
  undo and redo restore exactly, keep every body valid and the sketch
  solved, survive a save and reopen and a timeline rollback, and
  regenerate when `W` changes. Every constraint kind and dimension kind of
  `sketch.constrain` is added once in one sketch, and every command is
  refused on an empty document and without an active sketch. The same file
  checks the refusals of `sketch.move_point`, zero dimensions by every road
  (a value, a measured value, a parameter, a dependent dimension) and the
  refusals of `sketch.constrain` and `sketch.set_dimension` on a sketch
  whose block is on the solver's sparse path, and `health()` compares the
  degrees of freedom with an independent count. Cut, copy and paste,
  `sketch.break_link` and breaking or freeing an offset link are in
  `crates/cad-api/src/tests/audit_sketch_clipboard_links.rs` (the same
  checks: one undo step, exact undo and redo, save and reopen, refusals
  that change nothing, the clipboard and the selection included).
- **MCP**: `crates/cad-mcp/tests/sketch_modify_constrain.rs` on a headless
  server: every tool of the area is listed with a title, a description and
  a schema whose every property is described; a model is built, constrained
  and modified through `tools/call` only, every call checked against the
  schema (each argument declared, of a declared type, required ones there);
  undo, redo, save and reopen through MCP; cut, copy and paste, projection
  and offset links and the `sketch.move_point` refusals through tool calls;
  errors come back as tool errors
  with the API's message and leave no undo step; an unknown tool is a
  protocol error.
- **UI**: `crates/cad-app/src/sketch_mode/tests/audit_modify_constrain.rs`
  on the headless application: each MODIFY entry and Mirror and the
  patterns are started from their menu row, cancelled half way with `Esc`
  (nothing changes, no undo step, nothing to redo), then run to the end
  (one undo step, `Ctrl+Z` restores the sketch exactly, `Ctrl+Y` brings the
  edit back, the sketch still solves); every button of the CONSTRAINTS
  panel, on a selection it completes, adds exactly its own constraint on
  the selected entities (the expected kinds are written out in the test,
  so a button wired to the wrong constraint fails) in one undo step that
  `Ctrl+Z` removes exactly and `Ctrl+Y` brings back, and the solved
  geometry holds the relation to 1e-9 (a fixed circle does not move when
  its rim or centre is dragged); on a selection it does not take, it
  starts its tool without changing anything; the degrees of freedom shown
  on the canvas, in the properties panel and by the browser's red lock
  equal `degrees_of_freedom` of the solved sketch after every constraint,
  dimension, delete, undo and redo; `w=12`, `w*2` and a clicked dimension
  name in the value box make and use parameters that the lines follow, one
  undo step each; breaking an offset link (its glyph and `Del`) and
  `Ctrl+C` / `Ctrl+V` / `Ctrl+X` are one undo step each (a copy none) and
  undo exactly; the Dimension tool (`D`), AutoConstrain and Auto Dimension
  are one undo step with a status message. The tool-level
  tests that already existed (`modify_tools.rs`, `move_copy.rs`,
  `parity_constrain.rs`, `dimension_tests.rs`, `blend.rs`) cover the
  previews, manipulators and per-tool details.
- **docs**: the `docs/commands.md` row, the user guide section, the spec
  section and the checklist line were read against the behaviour.
- **perf**: the time of the command on the realistic model in a debug test
  build (`opt-level = 1` for the workspace, 3 for dependencies), from the
  API audit's table; the solver rows from `solver/perf_tests.rs`.

## Operations

| Operation | API | MCP | UI | docs | perf (ms) | notes |
|-----------|-----|-----|----|------|-----------|-------|
| `sketch.fillet` (two curves, a corner, radius `0.5 cm`) | ok | ok | ok (Fillet) | ok | 1.6 | invalid radius (≤ 0, too big, an angle, unknown parameter) refused |
| `sketch.chamfer` equal distance / two distances / distance and angle | ok | ok | ok (the three Chamfer rows) | ok | 1.6 | a bad type, distance 0 or too long, an angle in mm or 180° refused |
| `sketch.trim` | ok | ok | ok (Trim, `T`) | ok | 2.3 | |
| `sketch.extend` | ok | ok | ok (Extend) | ok | 1.4 | an end that meets nothing is refused (EXT-02: nothing changes) |
| `sketch.break` | ok | ok | ok (Break) | ok | 7.2 | |
| `sketch.offset` (closed chain, `T/2`) | ok | ok | ok (Offset, `O`) | ok | 6.1 | the dimension keeps `abs(T/2)`; 0, 1e12 mm, an angle, a collapsing inward offset refused |
| `sketch.mirror` | ok | ok | ok (Mirror) | ok | 0.8 | a circle as the axis refused |
| `sketch.pattern_rectangular` (`W/6`, two directions) | ok | ok | ok (Rectangular Pattern) | ok | 0.9 | count 0, a word, an angle as spacing, a zero direction, 1e12 mm refused |
| `sketch.pattern_circular` (`180 deg`) | ok | ok | ok (Circular Pattern) | ok | 7.3 | a length as the angle, no centre, an unknown centre point refused |
| `sketch.pattern_edit` | ok | ok | (glyph double-click: `modify_tools.rs`) | ok | 1.1 | |
| `sketch.move` translate / rotate / free move / point to point / copy | **fixed** | ok | ok (Move/Copy, `M`) | ok | 6.5 | an unknown mode, a rotation without a centre, an angle in mm refused; **moving the original of a linked offset in a large sketch came out partial and pulled the original out of shape** (now the offset moves with it: `moving_the_original_of_an_offset_carries_the_offset_along`, `a_linked_offset_follows_a_moved_original_exactly`) |
| `sketch.scale` (factor `K`) | ok | ok | ok (Sketch Scale) | ok | 3.0 | 0, negative, a length, 1e12 refused |
| `sketch.blend` g1 / g2 | ok | ok | ok (Blend Curve) | ok | 0.9 | |
| `sketch.move_point` | **fixed** | **fixed** | (drag: `select.rs` tests) | **fixed** | 1.4 | a line or a missing id used to "drag" nothing and leave an undo step; a drag that moves nothing (fixed, projected or fully constrained point, the origin, a point at its target) now fails like one the constraints cannot follow (a point on a fixed circle dragged to its centre), with nothing changed and no undo step (`move_point_refuses_drags_that_move_nothing`, MCP `errors_come_back_as_tool_errors_with_the_api_message`); the tool description says so |
| `sketch.delete` (constraints, `free`) | **fixed** | ok | ok (`Del`, offset glyph) | **fixed** | 0.4 – 3.5 | unknown ids, nothing, the origin used to succeed with an empty undo step; **deleting an offset constraint left the parallel, concentric and corner-centre constraints that keep the curves following the originals** (now removed with it, `unlinked`; `offset_links_are_what_ties_an_offset_to_its_original`, `audit_offset_link_delete_the_constraint`); `free` keeps the offset and makes the dimension driven, `driven: false` restores it as a plain value (`audit_offset_link_free_distance`) |
| `sketch.auto_constrain` | ok | ok | ok (palette AutoConstrain) | ok | 3.3 | angle > 45°, negative tolerance, unknown kind refused; **perf fixed** on imports (below) |
| `sketch.auto_dimension` baseline / chain | ok | ok | ok (right-click Auto Dimension) | ok | 1.4 | **perf fixed** on imports (below) |
| `sketch.constrain` geometric kinds (16) | ok | ok | ok (12 panel buttons) | ok | 0.8 | wrong entities refused saying what the constraint takes; a value, `driven`, an orientation or a label on a geometric kind refused |
| `sketch.constrain` dimension kinds (10, incl. `linear_diameter`) | **fixed** | ok | ok (`D`) | **fixed** | 4.8 – 15.5 | a zero length or diameter used to be accepted; `linear_diameter` was missing from `docs/commands.md` |
| `sketch.set_dimension` value / expression / driven / radius ↔ diameter / label | **fixed** | ok | ok (value box, right-click) | **fixed** | 1.3 – 1.7 | a value of 0 used to collapse the line; `driven: "maybe"` used to mean false |
| `sketch.rename_dimension` | ok | ok | ok (right-click Rename) | ok | 0.1 | a name in use, `2bad`, empty refused |
| `parameter.set` / `rename` / `remove` / `list` | **fixed** | ok | ok (Change Parameters) | **fixed** | 0.6 – 4.6 | renaming `W` rewrites the dimensions that use it; a value that brought a driving dimension to zero (`W = 0`, or a dimension `d1 - 10 mm` with `d1 = 10`) used to be accepted and collapse the geometry, now refused like the value box (`zero_dimensions_are_refused_by_every_road`) |
| `sketch.info` (degrees of freedom) | **fixed** | ok | ok (status bar) | **fixed** | | counted the degrees of freedom a second time (a full rank analysis) on every call |
| Boolean arguments of every command | **fixed** | ok | | **fixed** | | any word but true/yes/1 used to read as false |
| `edit.copy` / `edit.clipboard` | ok | ok | ok (`Ctrl+C`) | ok | 0.1 | no undo step; the clipboard reports the counts, bounds and source, `json: true` returns a clip `edit.paste` takes; unknown ids, nothing selected, the origin only, a body, no active sketch refused (`audit_sketch_clipboard_copy`) |
| `edit.paste` (`offset`, `at`, in place, another sketch, a clip) | ok | ok | ok (`Ctrl+V`) | ok | 0.4 – 2.7 | one undo step; the copies have their own points and the copied constraints and dimensions (an expression `W/2` follows `W`); 21 invalid calls refused (`audit_sketch_clipboard_paste`) |
| `edit.cut` | ok | ok | ok (`Ctrl+X`) | ok | 0.7 – 1.5 | one undo step that undoes exactly; a following paste restores the geometry (`audit_sketch_clipboard_cut`) |
| `sketch.break_link` (Project / Include; exercised with this area) | **fixed** | ok | | **fixed** | 0.5 – 0.9 | a refusal (nothing projected named) used to edit the sketch first and leave an undo step that dropped the redo steps (`regression_break_link_refusal_records_nothing`); the unlinked edge keeps where the model has it now and stays when `W` changes, undo brings the link back (`audit_sketch_break_link`, `audit_sketch_break_link_undo_restores_the_link`) |
| Stretch | | | | **fixed** | | not a tool of the spec (its Modify has none; Stretch Entities is a further capability): not implemented, now a `[ ]` line in the checklist (B.2); Move/Copy and dragging stretch the curves connected to what moves |

## UI entries

| Entry | Start | Esc half way | Finish: one undo step, Ctrl+Z / Ctrl+Y | notes |
|-------|-------|--------------|------------------------------------------|-------|
| MODIFY > Fillet | ok | ok | ok | |
| MODIFY > Chamfer > Equal Distance / Two Distance / Distance And Angle Chamfer | ok | ok | ok | |
| MODIFY > Trim | ok | ok | ok | `T` |
| MODIFY > Extend | ok | ok | ok | |
| MODIFY > Break | ok | ok | ok | |
| MODIFY > Sketch Scale | ok | ok | ok | |
| MODIFY > Offset | ok | ok | ok | `O` |
| MODIFY > Blend Curve | ok | ok | ok | |
| MODIFY > Move/Copy | ok | ok | ok | `M` |
| MODIFY > Change Parameters | ok | | | the Parameters dialog (`design_audit_tests.rs`) |
| CREATE > Mirror | ok | ok | ok | |
| CREATE > Rectangular Pattern / Circular Pattern | ok | ok | ok | the dialog's OK |
| CONSTRAINTS (12 buttons) | ok | ok | ok | selection first and tool first; the exact constraint kind on the selected entities and the relation on the solved geometry to 1e-9; Fix holds the circle against drags of its rim and centre |
| Sketch Dimension (`D`) | ok | ok | ok | the dimension and its value are one step; `Esc` in the value box keeps the measured value |
| Named parameters in the value box (`w=12`, `w*2`, click another dimension for its name) | ok | ok | ok | `parameter.list` has `w`; the lines follow `parameter.set`; `Ctrl+Z` steps back one dimension at a time |
| DOF display (canvas status, properties `P profile(s) · N DOF`, browser lock) | ok | | ok | equals `degrees_of_freedom` of the solved sketch after each constraint, dimension, delete, undo and redo; the lock appears at 0 and disappears when a dimension is deleted; **fixed**: one degree of freedom read "1 degrees of freedom" |
| Break an offset link (Offset glyph, `Del`) | ok | | ok | the Offset constraint goes, the curves stay; `Ctrl+Z` restores the link exactly |
| `Ctrl+C` / `Ctrl+V` / `Ctrl+X` | ok | ok | ok | a copy changes nothing and leaves no step; a paste brings the internal constraints and lands at once (`Esc` ends the Move/Copy that follows, keeping the paste, nothing to redo); a cut is one step |
| Palette AutoConstrain, right-click Auto Dimension | ok | | ok | the status bar says what was added |

## Solver performance

Sketches of 500 and 2000 constrained curves (`solver/perf_tests.rs`;
`cargo test -p cad-sketch solver_perf -- --ignored --nocapture`, median of
three solves and of ten drag moves; `SOLVER_PERF_SIZES=500` picks a size and
`SOLVER_PERF_DENSE=1` also times the truss, the plate and the braced grid
of 500 curves with dense matrices only, which is the solver before this
audit, so the "before" figures can be reproduced):

- **truss**: a strip of triangles, every bar dimensioned (one coupled
  nonlinear block, nothing peels: the sparse path);
- **plate**: rectangles with sides, sizes and positions from their
  neighbour (one block that peels down to small cores);
- **braced grid**: a square grid of bars with `2k − 1` braces, every bar
  dimensioned (a 2D-coupled block: the sparse path);
- **floor plan**: walls as separate lines with coincident junctions,
  horizontal, vertical and equal constraints (what a DXF import gets after
  AutoConstrain). With the fixed corner a constant it peels completely:
  nothing is left to factor;
- **import**: 62 or 250 octagons of separate lines a hair apart, then
  AutoConstrain and Auto Dimension (equal and parallel constraints tie the
  outlines into one block with hub lines: the sparse path with the
  Woodbury update).

Solve / drag move / degrees of freedom alone, ms. "Dense" is the same build
with every block on the dense path (`SOLVER_PERF_DENSE=1`), the solver as
it was before the audit. The final columns are the branch at the end of the
review fixes; the release column is the one release run
(`cargo test --release -p cad-sketch solver_perf -- --ignored --nocapture`
with `SOLVER_PERF_SIZES=500,2000 SOLVER_PERF_DENSE=1`).

| Sketch | dense (debug) | dense (release) | final (debug) | final (release) |
|--------|---------------|-----------------|---------------|-----------------|
| truss 500 | 715 / 340 / 168 | 207 / 147 / 49 | 7.7 / 6.6 / 2.7 | 4.2 / 3.5 / 1.2 |
| plate 500 (peels) | 6.1 / 5.0 / 5.6 | 3.7 / 3.3 / 2.5 | 6.1 / 5.3 / 5.4 | 3.9 / 3.5 / 3.0 |
| braced grid 500 | 1012 / 409 / 237 | 311 / 170 / 79 | 12 / 13 / 6.6 | 8.4 / 9.3 / 5.3 |
| floor plan 500 (peels) | over 20 minutes before the pins change | | 6.1 / 5.2 / 4.8 | 4.0 / 3.1 / 3.3 |
| import 500: AutoConstrain, Auto Dimension | 108 s, 852 s (PR start) | | 9.3 s, 31 s | 5.0 s, 22 s |
| import 500 after both | 560 / 1242 / 500 (PR start) | | 12 / 27 / 11 | 11 / 18 / 9.5 |
| truss 2000 | not feasible | | 23 / 28 / 7.5 | 19 / 23 / 7.3 |
| plate 2000 (peels) | | | 24 / 20 / 20 | 24 / 18 / 18 |
| braced grid 2000 | | | 66 / 57 / 34 | 60 / 55 / 32 |
| floor plan 2000 (peels) | | | 23 / 20 / 20 | 23 / 19 / 18 |
| import 2000: AutoConstrain, Auto Dimension | | | 166 s, 567 s | 111 s, 444 s |
| import 2000 after both | | | 54 / 121 / 52 | 32 / 64 / 27 |

The machine was shared with other agents' builds while these ran; the
numbers are medians but carry some noise. The debug build is
`opt-level = 1` for the workspace and 3 for dependencies, which is why it is
close to release here.

The application itself (`audit_modify_frame_times`, headless, debug): with
500 constrained lines a frame takes 4 ms idle and 3.6 ms while hovering, a
whole drag gesture (press, moves, release with its regeneration) 33 ms;
with 2000 lines 10 ms, 10 ms and 105 ms.

What changed, in `cad_sketch::solver`:

1. **Sparse factorizations for large blocks** (`solver/sparse.rs`): a block
   core of more than 256 variables used dense matrices (`J Jᵀ`, its
   Cholesky, an SVD for the rank and an eigen decomposition of `JᵀJ` for the
   free entities: O(n³), minutes at 2000 variables). It now takes the same
   damped minimum-norm Newton step with a sparse Cholesky of the normal
   matrix in minimum degree order (dense columns, read by more than `√m`
   equations, are added back by Woodbury's identity; nodes of degree above
   `3√n` are ordered last, as AMD does with dense rows), and the rank and
   the free entities from a sparse Givens QR in minimum degree order. Smaller
   blocks are solved exactly as before. The degrees of freedom, redundant
   equations, free entities, status and violated constraints equal those of
   the dense path: `sparse_blocks_count_like_the_dense_matrices` (trusses,
   grids, hubs of Equal constraints, a peeled plate),
   `sparse_and_dense_paths_agree_on_curves` (a staircase of tangent arcs
   with concentric circles, an ellipse, a G2 spline and a conic of several
   hundred variables, also free, with a repeated radius and pulled out of
   reach, and small sketches of every curve and constraint kind with every
   block forced onto the sparse path), `sparse_conflicts_are_reported_as_the_dense_path_reports_them`
   (a truss with an impossible bar) and
   `near_degenerate_blocks_count_like_the_dense_matrices` (a truss triangle
   exactly flat and 1e-11 to 1e-3 from flat).
2. **The sparse QR's rank is checked**: the Givens QR has no column
   pivoting, so its diagonal finds exact dependencies but can hide a near
   one (Kahan's matrix). An estimate of the smallest singular value of `R`
   (inverse iteration, never below the true value) now checks it, and the
   dense SVD decides where it is within ten times the rank threshold
   (blocks of up to 1500 variables; `a_nearly_singular_triangle_is_ranked_by_the_svd`,
   `the_smallest_singular_value_estimate_finds_what_the_diagonal_hides`).
   None of the sketches above needs it (the tests assert that nothing fell
   back).
3. **Pinned variables tie nothing together**: reference geometry (the
   origin, projections), fixed geometry and a driving offset's distance are
   held by one-variable equations. They are now constants for every other
   equation, so a sketch dimensioned from the origin is no longer one block;
   the pins are solved first. The counts are unchanged (the rank of the pins
   plus the rank of the rest). `slv_03_outlines_dimensioned_from_the_origin_stay_separate_blocks`.
4. **Redundant equations of peeled blocks were miscounted**: the peeled
   equations' rank was subtracted from the core's equations, so a redundant
   constraint inside a large block that peels went unnoticed (and the
   "redundant: refuse" check of the constraint tools and AutoConstrain's
   check let it through). Regression test: the plate with a repeated
   horizontal constraint.
5. **No work done twice**: `sketch.info` reports the solve's degrees of
   freedom instead of running the rank analysis again, and a solve keeps
   each block's rank analysis (the sparse QR or the dense rank) for the
   free-entity analysis instead of building the blocks and factoring the
   large ones a second time.
6. **No silent dense fallback**: a Jacobian entry outside the normal
   matrix's pattern used to send the whole block to the dense path (minutes
   at a few thousand variables); the pattern is now built from the
   Jacobian too and rebuilt with such an entry.

Parallelism and GPU: the work is a sequence of sparse factorizations whose
result depends on the order of operations; splitting them over threads
would change the rounding and so the results with the thread count.
Jacobian assembly could be parallel and bit-identical, but it is under 1% of
a solve, so it stays sequential. Independent blocks could be solved in
parallel with identical results; with pinned variables decoupled they are
many and small, and the cost is dominated by the largest block, so this was
not done. The solver runs in the kernel crates, which do not use the GPU;
f64 sparse factorizations do not suit it either.

### Follow-up: drags and the automatic constraints at scale

The two open performance issues of this audit (branch `perf/sketch-solver`).
Release build, medians of three runs each (the machine shared with other
sessions' builds); "before" is `main` before the branch, measured on the
same machine in the same series, alternating with the branch.

| Sketch | before | after |
|--------|--------|-------|
| import 500: AutoConstrain, Auto Dimension | 2.9 s, 10.7 s | 57 ms, 33 ms |
| import 2000: AutoConstrain, Auto Dimension | 62 s, 239 s | 0.45 s, 0.16 s |
| drag move, import 500 after both | 8.7 ms | 2.3 ms |
| drag move, import 2000 after both | 47.7 ms | 9.9 ms |
| drag move, truss 2000 | 9.3 ms | 2.1 ms |
| drag move, braced grid 2000 | 28.8 ms | 3.7 ms |
| drag move, plate 2000 (peels) | 7.0 ms | 1.8 ms |
| drag move, floor plan 2000 (peels) | 7.1 ms | 2.2 ms |

A drag move "after" is a move of a gesture with its cache (the first move of
a gesture costs what an uncached move costs). The constraints and dimensions
AutoConstrain and Auto Dimension add, their values, the counts in their
results and every coordinate of the result are bit for bit those of `main`
on both imports (checked against a dump of `main`'s results while the work
was done, and by `SOLVER_PERF_EXACT=1`, which runs the 500-line import with
the solver deciding every candidate: 2.9 s and 12.9 s in the same binary,
the same result); a cached drag move gives the positions and
the result of an uncached one, bit for bit (`solver_perf` asserts it on every
move it times).

What changed:

7. **A drag keeps what its moves share** (`cad_sketch::DragCache`,
   `solve_with_drag_cached`, `solve_with_rim_drag_cached`; the Select tool
   holds one per point or rim drag gesture): the block decomposition with
   what peeling took out, the minimum degree ordering, symbolic Cholesky
   factorization, assembly plan and buffers of every block on the sparse
   path, and each block's rank, so a move makes no ordering, no
   factorization of the pattern and no rank analysis. Every move still
   builds the system from the sketch and checks that its structure (the
   variables, the variables each equation reads, the pinned ones) is the
   one cached and that the peeling's tests on the values come out the same
   (a constraint added or deleted mid-drag, a curve degenerating: the move
   works everything out afresh, as an uncached solve does). The degrees of
   freedom and redundant equations reported during the gesture are the
   first move's; the solve on release counts them again. The Newton step
   itself got cheaper for every solve, with the same arithmetic: the normal
   matrix is assembled through a plan of where each product goes, the
   matrices are stored flat and reused instead of cloned, the columns of
   Woodbury's update are solved in one pass over the factor (in parallel
   groups, each column with exactly the operations of a solve on its own),
   only the lower triangle of the small Woodbury matrix is formed (the only
   part its Cholesky reads), and a step that brings every residual within
   the tolerance ends the iteration at once (counted as before).
   `cached_drags_solve_as_uncached_ones` (a truss, a braced grid, a plate
   that peels, the staircase of curves, small dense blocks, the import with
   its Woodbury update), `a_drag_cache_keeps_the_factorizations_between_moves`,
   `a_drag_cache_follows_a_change_of_the_constraints`,
   `a_drag_cache_peels_again_when_the_tests_come_out_differently`,
   `cached_rim_drags_solve_as_uncached_ones`, and in the application
   `a_point_drag_keeps_the_solvers_cache_for_the_gesture`.
8. **Candidates that hold are decided without a solve**
   (`solver/incremental.rs`): a candidate the geometry satisfies already
   (every residual within the solver's tolerance) moves nothing when it is
   solved, so the solver's verdict comes down to the rank: every equation
   raises it (added), none (implied) or some (redundant). `Incremental`
   keeps the solver's system as constraints are added (following the
   geometry the solver leaves when it decides a candidate that moves
   things) and, per block, the sparse QR factor of the Jacobian; the
   candidate's rows are rotated into a copy-on-write view of it. The
   decision is taken only where it is clear: a value that starts a new row
   of `R` at least `1e-6` of the Jacobian's scale, a dropped one at most
   `1e-12` (a thousand times from the rank threshold either way), and the
   block's factorization as clear, with its smallest singular value
   estimated well above the threshold; otherwise the solver decides. A
   block whose factor fills in (a hub line's columns early in the order)
   is factored again in a fresh minimum degree order. On the imports
   nearly nine in ten of the candidates are decided this way; the coincidences that
   close the gaps are solved. `candidates_decided_without_a_solve_are_decided_as_the_solver_decides`
   (an import, hand-drawn rectangles with holes, curves with a tangency and a
   collinearity stated before their joints, reference and fixed geometry;
   both schemes; also that most of an import is decided this way),
   `a_decision_without_a_solve_counts_as_the_solver_counts`, and in debug
   builds every candidate of every AutoConstrain and Auto Dimension test
   checks that the system kept is the one the solver builds from the sketch.
9. **The candidate rules no longer cost a solve's worth each**: the parts a
   trial copies are found from their constraints instead of a scan of the
   whole sketch; the rules for pairs of lines work out each line's
   direction and its classes in the relations once per rule and test the
   cheap geometric condition first; the angle dimensions look at the lines
   that meet the line (by the classes of their end points) instead of every
   line. `the_rules_find_the_candidates_they_found_before` compares them
   with the rules as written before on sketches with and without relations
   and two tolerances; `the_copy_of_some_parts_is_that_of_a_scan_of_the_sketch`.

## Fixes

| Fix | Where | Test |
|-----|-------|------|
| Sparse factorizations for large solver blocks | `cad-sketch/src/solver.rs`, `solver/sparse.rs` | `solver/perf_tests.rs`, `solver/sparse.rs` tests, SLV-01 and SLV-02 (`slv_01_*`, `slv_02_*`) |
| The sparse QR's rank checked, the dense SVD deciding near the threshold | `cad-sketch/src/solver.rs` (`block_rank_of`), `solver/sparse.rs` (`min_singular_estimate`) | `a_nearly_singular_triangle_is_ranked_by_the_svd`, `near_degenerate_blocks_count_like_the_dense_matrices` |
| A pattern miss rebuilds the pattern instead of going dense | `cad-sketch/src/solver.rs` (`NormalSetup`) | the sparse tests assert no dense fallback |
| The free-entity analysis reuses the solve's rank analysis | `cad-sketch/src/solver.rs` (`Run`, `free_variables`) | every solver test (identical results) |
| Pinned variables as constants in the block decomposition | `cad-sketch/src/solver.rs` (`System::blocks`) | `slv_03_outlines_dimensioned_from_the_origin_stay_separate_blocks` |
| Redundant equations of peeled blocks counted | `cad-sketch/src/solver.rs` (`run`) | `sparse_blocks_count_like_the_dense_matrices` (plate with a repeated horizontal) |
| `sketch.delete` refuses unknown ids, nothing, the origin | `cad-api/src/commands.rs` | `regressions_found_by_the_audit`, `new_sketches_carry_an_origin_point_that_cannot_be_deleted` |
| `sketch.move_point` refuses what is not a point, a drag the constraints cannot follow and a drag that moves nothing | `cad-api/src/commands.rs` | `regressions_found_by_the_audit`, `move_point_refuses_drags_that_move_nothing`, MCP `errors_come_back_as_tool_errors_with_the_api_message` |
| Zero and negative length dimensions refused by `sketch.constrain`, `sketch.set_dimension`, `parameter.set` and through dependent dimensions | `cad-api/src/commands/dimensions.rs` (`bad_value`, `newly_bad`) | `regressions_found_by_the_audit`, `zero_dimensions_are_refused_by_every_road`, DIM-20 |
| Over-constraining, conflicting and impossible dimensions refused on a sketch on the sparse path | (behaviour checked) | `refusals_on_a_sketch_on_the_sparse_path` |
| Booleans: a word that is not yes or no is an error | `cad-api/src/commands.rs` (`bool_opt`) | `regressions_found_by_the_audit` |
| `sketch.info` degrees of freedom from the solve | `cad-api/src/commands.rs` | `regressions_found_by_the_audit`; `health()` compares with an independent `degrees_of_freedom` |
| Move/Copy of an offset's original carries the offset along | `cad-sketch/src/modify/transform.rs`, `modify/offset.rs` (`offset_followers`) | `moving_the_original_of_an_offset_carries_the_offset_along`, `a_linked_offset_follows_a_moved_original_exactly` |
| Deleting an offset constraint breaks the whole link | `cad-sketch/src/modify/offset.rs` (`offset_links`), `cad-api/src/commands.rs` (`sketch.delete`, `unlinked`) | `offset_links_are_what_ties_an_offset_to_its_original`, `audit_offset_link_delete_the_constraint` |
| `sketch.break_link` refusals leave no undo step | `cad-api/src/commands/sketch_project.rs` | `regression_break_link_refusal_records_nothing` |
| "1 degrees of freedom" on the canvas and in the AutoConstrain / Auto Dimension notices | `cad-app/src/sketch_mode.rs`, `sketch_settings.rs` | `audit_dof_display_follows_the_constraints` |
| Tool descriptions of `sketch.move_point`, `sketch.delete`, `sketch.constrain`, `sketch.set_dimension`, `parameter.set`, `sketch.move` say what they refuse or do | `cad-api/src/commands.rs` | MCP listing test |
| Docs: `linear_diameter` in `sketch.constrain`, `sketch.move_point` and `sketch.info` rows, the stale "no offset or pattern constraint" GAP in the spec, performance claims brought to the measured figures, Stretch | `docs/commands.md`, `docs/behaviour/sketch.md`, `docs/user-guide.md`, `docs/feature-checklist.md`, `ARCHITECTURE.md` | |
| A drag keeps its blocks, orderings, symbolic factorizations and ranks between pointer moves; cheaper Newton steps | `cad-sketch/src/solver.rs` (`DragCache`, `run_drag`, `NormalSetup`, `woodbury`), `solver/sparse.rs` (`Cholesky::solve_many`), `cad-app/src/sketch_mode/select.rs` | `solver/drag_tests.rs`, `a_point_drag_keeps_the_solvers_cache_for_the_gesture` |
| AutoConstrain and Auto Dimension decide the candidates that hold already without a solve | `cad-sketch/src/solver/incremental.rs`, `auto.rs` (`Engine::try_add`) | `candidates_decided_without_a_solve_are_decided_as_the_solver_decides`, `a_decision_without_a_solve_counts_as_the_solver_counts` |
| AutoConstrain's rules and Auto Dimension's angles without going through every pair the slow way; a part's copy from its constraints | `cad-sketch/src/auto.rs` (`LineInfo`, `LineIndex`, `Parts::sketch_of`) | `the_rules_find_the_candidates_they_found_before`, `the_copy_of_some_parts_is_that_of_a_scan_of_the_sketch` |

## Remaining issues

- A drag move still builds the system from the sketch (about 2 ms of a
  move on the 2000-line import) and, on a sketch with hub lines, solves for
  the columns of Woodbury's update on every Newton step (about a third of
  a move there). Keeping the system between moves would need the
  geometry-dependent parts of the equations (the side of a tangency, the
  pairing of a symmetry, the pins) checked on every move.
- AutoConstrain candidates that move geometry (the coincidences that close
  an import's gaps, a hand-drawn sketch's corners and directions) are still
  solved one by one on the parts they touch; on a large drawing whose parts
  are already joined into one block, each is a solve of that block. The
  rules for pairs of lines, and the check of each pair they find against
  what is known already, remain quadratic in the number of lines (fast per
  pair, but about half of AutoConstrain's time at 2000 lines, where the
  four direction classes of the octagons make half a million parallel
  pairs).
- The minimum degree ordering keeps the exact elimination graph; a
  quotient-graph AMD would be faster on the largest blocks.
- The rank check falls back to the dense SVD only for blocks of up to 1500
  variables; a larger block whose sparse QR is nearly singular keeps the
  QR's rank (none of the tested sketches gets there).
- The behaviour for zero and negative dimension values is still to
  verify (DIM-20).
- Some refusals show internal text ("unknown feature FeatureId(999999)",
  `cad_doc::DocError`'s `Display`).
- `sketch.offset` stores the distance `T/2` as `abs(T/2)`; deleting an
  offset dimension with `free` drops its expression, and `driven: false`
  brings it back as a plain value (the spec: to verify).
- `wasm32-unknown-unknown` is not installed on this machine, so
  `cargo check --target wasm32-unknown-unknown` was not run; the changed
  core code adds no dependency and nothing platform-specific.
