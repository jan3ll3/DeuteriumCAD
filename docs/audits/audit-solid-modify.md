# Audit: SOLID > MODIFY

Date: 2026-10-10. Scope: checklist 2.2 (SOLID > MODIFY) with the
patterns and mirror of CREATE, the Physical Material, Appearance and
Configurations windows, and Compute All. Behaviour spec:
[`docs/behaviour/solid-modify-construct.md`](../behaviour/solid-modify-construct.md)
(sections 1.1–1.20, mapping 4.1, acceptance 5.1–5.12 and 5.16).

## Method

Every operation was exercised at three layers, each by tests that stay in
the suite:

- **API** (`crates/cad-api/src/tests/modify_audit.rs`): on an empty
  document (refused, nothing added, no undo step) and on a realistic part —
  a bracket: an 80 × 50 × `t` plate (`t` a user parameter) with two bosses
  r 8 joined to it and a through hole r 4 — with values given as numbers,
  numbers with units (`0.1 in`, `0.5 cm`, `0.05 rad`) and expressions (`t +
  3`, `k / 3`). Each result must validate (`cad_brep::validate`) and match
  the analytic volume change (a very fine tessellation; deltas within 0.2 %),
  be one undo step, and survive regenerate, save to `.cadt` and reopen,
  undo and redo, rolling the timeline back and forward, and an edit later
  (`feature.edit`, one undo step). Bad input is refused with a reason or kept
  in the timeline as a failed feature with its message.
- **MCP** (`crates/cad-mcp/tests/modify_audit.rs`): every command of the
  area is a tool with a title, a description naming its category and a
  schema whose types accept the arguments agents pass (face references as
  objects, construction plane ids as integers); a scenario of every command
  on the bracket gives the same answers through MCP as through
  `cad_api::execute`; refusals are `isError` results with the command's
  message; unknown tools are protocol errors.
- **UI** (`crates/cad-app/src/modify_audit_tests.rs`, the real application
  headless): every entry of SOLID > MODIFY (and CREATE's patterns and
  mirror) with the selection it needs opens its dialog (after the plane
  pick where it asks for one) showing the feature's title, OK and Cancel; a
  value typed into the dialog changes the feature; OK keeps it and **one
  undo** takes the whole command back; Cancel leaves nothing and says
  "Cancelled"; without a selection the entry says what to select and adds
  nothing; the windows open; Delete and Remove are one undo step; the pinned
  buttons run their tools; `Q`, `M`, `Delete`, `Ctrl+B`, `Enter` (OK) and
  `Esc` (Cancel) work; editing a feature later cancels cleanly.
- **Kernel** (`crates/cad-model/src/modify_tests.rs`): the regressions of
  the fixes below, analytic volumes, and results identical for one and four
  threads.
- **Performance**: `modify_perf` (cad-api, ignored), `modify_kernel_timings`
  (cad-model, ignored) and `modify_ui_frame_times` (cad-app, ignored) on the
  sizes of the audit brief: booleans between two ~500-face bodies, a fillet
  of 200 edges, a shell of a 300-face body, patterns and a mirror of 100
  instances.

## Results

API, MCP and UI: **ok** = exercised and correct after this audit; **fixed**
= a bug found and fixed (see Fixes); **partial** = works, with the limits in
Remaining issues. Perf: the operation on the bracket (`modify_perf`, debug
build `opt-level = 1`, 16-core machine shared with other builds), and the
large cases below the table.

| Operation / entry | Command | API | MCP | UI | docs | perf before → after (ms) | Notes |
|---|---|---|---|---|---|---|---|
| Press Pull (`Q`) | `model.press_pull` | ok | ok | fixed | fixed | 0.3 → 0.5 → 0.1 | face → Offset Face, edge → Fillet, sketch → Extrude; nothing selected now asks (it extruded the last sketch) |
| Fillet (`F`) | `model.fillet` | fixed | ok | fixed | ok | 4 631 → 15.8 → 1.5 | convex and concave, straight and circular edges match the analytic change; many edges go in together (fix 1); names per edge (fix 2); trimmed faces keep their names (fix 28), older designs' names still resolve (fix 30); `F` starts it (fix 35) |
| Chamfer | `model.chamfer` | fixed | ok | fixed | ok | 987 → 16.5 | equal and two distances exact; type and second distance edited later |
| Shell | `model.shell` | fixed | ok | fixed | ok | refused → 19.9 | inside, outside and closed exact; the bracket shells since fix 6 |
| Draft | `model.draft` | ok | fixed | fixed | fixed | 1.6 → 4.4 → 0.1 | the exact frustum; angle in deg and rad; flip; two walls at a corner both drafted and the Pull Direction field always shown, with Select (fix 32); small tweaks inline (fix 40) |
| Scale | `model.scale` | fixed | ok | fixed | ok | 1.1 → 0.2 | factor expression; a factor with units refused (fix 20) |
| Combine | `model.combine` | fixed | fixed | fixed | fixed | 544 → 2.8 → 0.4 | join, cut, intersect and keep tools exact; `new`, no tools, own tool refused (fix 10); tools and target edited (fix 11), in the dialog too, later bodies refused (fix 33) |
| Offset Face | `model.offset_face` | ok | ok | fixed | fixed | 0.3 → 5.0 → 0.6 | a boss's side r 8 → 9 and → 7; the 5.0 was the thread pool's wake-up on a handful of vertices (fix 40) |
| Replace Face | `model.replace_face` | ok | fixed | fixed | fixed | refused → refused | follows its target plane; the timing case (the top onto XY) leaves no plate and is refused, as it should |
| Split Face | `model.split_face` | fixed | fixed | fixed | fixed | 1 034 → 3.1 → 1.5 | plane + offset in mm and in; one more face, the same volume; a plane through a sphere's pole refused at once (fix 31) |
| Split Body | `model.split_body` | ok | fixed | fixed | fixed | 1 863 → 5.1 | both halves analytic; a plane that misses is a failed feature with its reason |
| Silhouette Split | `model.silhouette_split` | fixed | fixed | ok | fixed | — | sphere along its axis, lying cylinder along Z then Y; through the poles refused at once (fix 9) |
| Deform ▸ Bend, Twist, Taper, Shear | `model.deform` | ok | ok | fixed | fixed | 10.2 → 4.9 (twist), 10.1 → 4.6 (bend) | twist and shear keep the volume, taper is the frustum, bend within 2 % (fitted B-splines) |
| Deform ▸ Lattice | `model.lattice`, `model.lattice_move` | fixed | ok | fixed | fixed | 12.3 → 9.5 | zero moves keep the volume; moved points barrel the bar; refusals change nothing (fix 21) |
| Move/Copy (`M`) | `model.move` | fixed | fixed | fixed | fixed | 0.4 → 0.1 | rotate, then translate; axis edited (fix 19), in the dialog too, malformed values refused (fix 34); Create Copy (fix 18) |
| Align | `model.align` | ok | fixed | fixed | fixed | 0.2 → 0.1 | face onto face; follows the plate when it thickens; flip |
| Delete (`Del`) | Remove features, `feature.delete` | — | — | fixed | fixed | — | one undo step for all (fix 15); the destructive Delete is missing (Remaining 1) |
| Remove | `body.delete` | fixed | fixed | fixed | fixed | 0.2 → 0.1 | "Remove <body>", no fields in its dialog (fix 12) |
| Physical Material, Manage Materials | `material.assign`, `material.list`, `material.define` | fixed | ok | ok | fixed | — | mass follows the density; one undo step, no timeline feature; a defined material survives reopening; names suggested (fix 25), typos too (fix 41); the window is operated in the UI test |
| Appearance (`A`) | `material.appearance` | fixed | ok | ok | fixed | — | a paint picked in the window, one undo step |
| Change Parameters | `app.parameters` (UI), `parameter.*` | ok | ui-only | ok | ok | — | the bracket's thickness drives every feature after it |
| Configurations | `config.*` | ok | ok | fixed | fixed | — | Thin and Thick switch the bracket; the CSV table; in the window values could not be typed and the New button lost its clicks to the view cube (fixes 36, 37) |
| Compute All (`Ctrl+B`) | `document.regenerate` `full` | fixed | ok | fixed | fixed | — | full recompute (fix 17): every feature evaluated and none reused, the frozen ones kept, tested at every layer |
| CREATE > Rectangular Pattern | `model.pattern_linear` | fixed | fixed | fixed | fixed | 143 → 3.8 → 1.5 | 3 → 5 copies; joined overlapping copies exact; direction edited (fix 19), in the dialog too (fix 34); joins in a tree (fix 7) |
| CREATE > Circular Pattern | `model.pattern_circular` | fixed | fixed | fixed | fixed | 52 → 3.0 → 1.5 | full turn and 90°; axis edited, in the dialog too (fix 34) |
| CREATE > Pattern on Path | `model.pattern_path` | ok | fixed | ok | fixed | — | a sketch id now fits the schema |
| CREATE > Variable Pattern | `model.pattern_variable` | ok | ok | ok | fixed | — | |
| CREATE > Mirror | `model.mirror` | ok | fixed | ok | fixed | 137 → 6.0 (100 bodies), 27 364 → 433 (joined) | new and joined; plane by id |

### Large cases

The sizes of the audit brief, through the commands (`modify_perf`; before =
`origin/main` at the start of the audit, after = this branch; both debug
builds, `opt-level = 1`, on the shared machine):

| Case | before (ms) | after (ms) | review fixes (ms) | |
|---|---|---|---|---|
| Combine join, two perforated plates of 490 and 553 faces | 24 062 | 1 166 | 554 | 21× |
| Combine cut, the same | 27 443 | 1 077 | 547 | 25× |
| Combine intersect, the same | 24 869 | 1 169 | 548 | 21× |
| Fillet of 200 hole edges (r 0.5) | > 2 800 000 (20 edges: 613 156) | 248 | 92 | > 10 000× |
| Chamfer of 200 hole edges (0.5) | (as the fillet) | 229 | 96 | |
| Shell of a 300-face prism, open top | 143 | 68 | 26 | 2× |
| Rectangular pattern, 100 instances | 143 | 3.8 | 1.5 | |
| Rectangular pattern, 100 overlapping instances joined | 351 176 | 207 | 82 | 1 700× |
| Circular pattern, 100 instances | 52 | 3.0 | 1.5 | |
| Mirror of 100 bodies | 137 | 6.0 | 1.9 | |
| Mirror of the bracket, joined (touching faces) | 27 364 | 433 | 174 | 63× |

The third column was measured after the review fixes, on the same build
profile but with the machine much less loaded than for the first two (the
same code ran about twice as fast), so compare it with care; the changes
that account for part of it are measured on their own below.

Kernel alone (`modify_kernel_timings`, after): boolean 942–997 ms for the
plates, fillet of 200 edges 224 ms, chamfer of 200 edges 265 ms, 100
overlapping copies united 376 ms in a tree against 3 310 ms in a chain,
shell of the 300-face prism 73 ms. After the review fixes, quieter machine:
booleans 529–536 ms, fillet of 200 edges 91 ms (104 ms with the old
triangulating cache, A/B on the same machine: fix 40), chamfer 89 ms,
union of 100 copies 68 ms in a tree against 665 ms in a chain, shell
21 ms.

Small tweaks (`tweak_timings_by_thread_count`, Offset Face and Draft of
the bracket, per call): before fix 40 0.04 ms on one thread but 0.52 ms
(Offset Face) and 0.28 ms (Draft) through a 16-thread pool, the pool's
wake-up for a handful of vertices; after it 0.03 ms either way (stages
under 64 items run on the calling thread). That was the audit's
unexplained 0.3 → 5.0 ms for Offset Face and 1.6 → 4.4 ms for Draft (the
command adds a regeneration around it).

Where the time went (profiled with timers in the boolean's phases): the
two plates' triangulation for face boxes took 7–13 s of each boolean; the
classification another 0.3 s per face with hundreds of holes; the
fillet's union spent 3 s on plane–torus intersections that marched
because the analytic circles were placed off the plane (fix 5), and the
chamfer's 40 s on marched cylinder–cone intersections (now analytic).

Parallelism: the inputs' caches, face splitting, the vertices, edges and
pcurves of face tweaks, blend tools and each level of `union_all` run on
rayon, each collecting results in input order (the tests run Shell and
`union_all` on one thread and on four and compare the bodies). GPU: none
of these operations is suited to it (branchy exact geometry on few large
items); display tessellation was already parallel and in the background.

UI (`modify_ui_frame_times`: the whole application's egui pass, without
painting, on the bracket patterned to 100 bodies): 3.6 ms per frame with
nothing open, 3.6 with the Fillet dialog, 4.0 with the Physical Material
window, 3.8 with Configurations, 3.9 with Parameters. Not a bottleneck,
so nothing in the UI was changed for speed.

## Fixes

1. **Fillet and chamfer of many edges were impractically slow** (kernel):
   200 hole edges took longer than 47 minutes (each edge one boolean on the
   growing body, each boolean triangulating both bodies). The tools of the
   edges are now built in parallel and go in together: one subtraction of
   every cutter and one union of every filler (`cad_model::boolean::
   union_all`), with the one-boolean-per-edge path kept as the fallback.
   200 edges: under a second.
2. **Fillet faces shared names** (kernel, persistent naming): every round of
   one Fillet had the same face names, so a later feature referring to one
   of them found the first edge's. Each tool is now named after its edge
   (`TopoName::derived(feature, "blend", [edge, …])`).
3. **Booleans triangulated both bodies twice** (kernel): `prepare` built a
   display mesh only to bound each face, and classification tessellated the
   inputs a second time. Faces are bounded from their loops (curved ones
   with `Surface::bbox`), the cache is built without triangulating
   (`cad_brep::tess::tess_cache`, in parallel) and kept for classification.
   A boolean between two 500-face perforated plates: 17–30 s → about 1 s.
4. **Boundary crossings and imprints tested every boundary piece** (kernel):
   a curve crossing a face with hundreds of holes was intersected with
   every hole's edges, and a coincident face pair imprinted every edge of
   the big face on the small one. Pieces whose boxes are apart are skipped
   (exact: they cannot meet), loops skip containment by their boxes, edge
   twins are found by their end vertices, faces are split in parallel.
5. **Plane–torus intersection put the circles off the plane** (kernel,
   `cad_geom::ssi`): for a plane square to a torus's axis but not through
   its centre, the circles came out mirrored about the centre (a fillet's
   tangent circle 1 mm below a plate), then fitted slowly onto the plane.
   Fixed, with a regression test; circles in a plane with their own start
   or sense now get an exact pcurve (an equal-axis ellipse).
6. **A union left the faces it only touched split** (kernel): a boss standing
   on a plate's bottom plane left its bottom disc as a separate coplanar
   face, and Shell then refused the body ("two neighbouring faces would lie
   on one surface"). Such faces are kept whole (`keep_whole_faces`), with a
   fallback to the pieces should that ever open the body.
7. **Joined patterns were O(n²)** (cad-doc): copies were united one by one
   with the growing body. `union_all` unites them in a balanced tree (a
   level's pairs in parallel): 100 overlapping copies 5.0 s → 0.55 s.
8. **Shell/Offset Face solved vertices, edges and pcurves one by one**
   (kernel): now in parallel, applied in order (same body for any thread
   count, tested).
9. **A silhouette through a sphere's poles searched for half a minute
   before failing** (kernel): refused at once with the reason.
10. **Combine accepted `operation: "new"`** (API): silently a join. Refused,
    by `model.combine` and `feature.edit`; the dialog offers join, cut and
    intersect only. An empty tool list or the target among its tools is
    refused before anything is added.
11. **Combine could not be edited properly** (API): `feature.edit` took the
    tools under `targets` and could not change the target. `tools` and
    `target` are accepted (`targets` still works).
12. **A Remove feature's dialog offered Combine's fields** (UI): changing its
    operation would bring the body back; it now has no fields, is named
    "Remove <body>" and labelled Remove.
13. **OK did not make the dialog one undo step** (UI): every field change
    in a feature dialog was its own undo step, so one undo after OK only
    took back the last change. OK collapses the command and its edits into
    one step, for new features and for edits of existing ones.
14. **Enter did nothing in feature dialogs** (UI): Enter is OK when no value
    box has the keyboard (in a value box it applies the value).
15. **Delete and Remove of several bodies were several undo steps** (UI):
    one step now.
16. **Press Pull with nothing selected extruded the last sketch of the
    timeline** (UI): it now says what to select unless a sketch is active or
    selected (spec G-1).
17. **Compute All only recomputed what changed** (API/UI): `document.regenerate`
    `full: true` forgets the cached results (except above the freeze bar);
    the ribbon entry and `Ctrl+B` use it and say how many features in how
    long (spec G-5).
18. **Move/Copy could not copy** (API/UI): `copy` (Create Copy) leaves the
    bodies and adds moved copies; the dialog has the check box (MV-6).
19. **Move's axis, a linear pattern's direction and a circular pattern's
    axis could not be edited** (API): `feature.edit` patched `axis_origin`
    as a 2D vector (ignored) and refused `direction` as a vector ("must be
    a string"). Now `axis`, `axis_origin` and `direction` are edited.
20. **A scale factor with units was taken as a number** (cad-doc): `2 mm`
    scaled by 2. Refused with the reason.
21. **`model.lattice_move` changed the lattice before refusing** (API): a
    list with a valid and an invalid index applied the first and left an
    undo step behind the error. Checked before anything changes; the
    feature must exist and be a lattice.
22. **Unknown feature errors printed `FeatureId(1)`** (cad-doc): now
    "unknown feature 1 (feature.list lists the timeline)".
23. **MCP schemas did not accept what the commands take** (MCP): `bool` and
    `int` parameters had no type; `from`/`to` of Align, `target` of Replace
    Face, `plane`/`line` of Split Face, `neutral` of Draft and `direction`
    of Silhouette Split were typed as strings although they take face
    objects and feature ids; `plane` parameters refused integer ids; Pattern
    on Path's `path` refused a sketch id. Geometry parameters now take
    `string | integer | array | object` with a description of the forms;
    `bodies` of Move, Mirror and the patterns are optional (the selection),
    as the commands treat them.
24. **Thin MCP descriptions** (MCP): Combine, Move, Mirror, the patterns,
    Scale and Remove now say what they do, their defaults and that they are
    timeline features; `body.delete` is titled Remove Body.
25. **Unknown material names gave no hint** (API): `aluminum` now answers
    "did you mean aluminum_6061, aluminum_7075?" (and `red` "paint_red").
26. **A plane given as `{"face": "body/name"}` was refused** by commands
    that take a plane (Split Body, Mirror) although the construction
    commands take that form: accepted.
27. **docs/commands.md had no rows** for Press Pull, Shell, Draft, Scale,
    Offset/Replace/Split Face, Split Body, Silhouette Split, Align, Deform,
    Lattice, the path and variable patterns, materials and configurations;
    the user guide had no SOLID > MODIFY section; the spec's DeuteriumCAD
    mapping still called materials, Compute All, Create Copy and Combine's
    `new` gaps; the checklist's status counts were stale. All updated.
28. **A blend renamed the faces it trimmed** (kernel, persistent naming):
    a boolean gave every piece of a split face a derived name, also when
    only one piece survived, so the faces at a filleted or chamfered edge
    (the plate's bottom at a rounded corner) were renamed and a later
    Offset Face on them failed ("a face of Body1 is gone"; found by the MCP
    scenario). The one surviving piece keeps its face's name.
29. **Coaxial cylinder–cone and cylinder–torus intersections were
    marched** (kernel, `cad_geom::ssi`): a chamfer's or fillet's tool at a
    hole meets the hole's wall in a circle; marching it took tenths of a
    second per edge (a chamfer of 200 hole edges took 40 s). They are
    analytic now (265 ms for the 200 edges).

### Fixes from the review of the audit

30. **Designs saved before fixes 2 and 28 lost references** (cad-doc,
    persistent naming): a feature referring to a face a fillet, chamfer or
    cut trimmed by its old piece name (`name.split(feature, k)`, a chain of
    them for several booleans), or to a fillet's own face or edge by the
    tool's built name, failed ("a face of Body1 is gone"). Face and edge
    lookups now map a missing old name to the face or edge it became
    (`cad_doc::regen::legacy`; the blend's tools are rebuilt to learn the
    old names, `cad_model::blend_tool_names`), exactly. Seven `.cadt`
    fixtures saved by `origin/main` (Offset Face, Shell and Offset Surface
    of trimmed and fillet faces, a fillet of a fillet's arc) regenerate
    with main's volumes and areas; the old name of four rounds still means
    the first edge's.
31. **Split Face through a sphere's poles searched for half a minute**
    (kernel): `split_faces_by_plane` refuses a plane through a pole (within
    the body's tolerance) before the split; a plane 0.01 mm off splits at
    once. The silhouette's pole check uses the tolerance too.
32. **Draft from the ribbon took the first of two perpendicular walls as
    the pull direction** (UI): a face square to all the others is the pull
    direction only when it is the only one; the dialog always shows Pull
    Direction (an origin plane, or Select a plane or planar face in the
    viewport).
33. **Combine's target and tools could only be changed through the API**
    (UI): the dialog has Target Body and Tool Bodies from the bodies made
    before it; `feature.edit` refuses a target or tool made later, consumed
    or unknown, instead of failing at regeneration.
34. **Move's axis, a linear pattern's direction and a circular pattern's
    axis were API-only, and malformed values were ignored** (UI, API): the
    dialogs have the fields; anything but three numbers (or a `copy` that
    is not a flag) is refused with the reason.
35. **`F` fitted the view** (UI, spec G-2): `F` starts Fillet and `F6`
    fits; in a sketch `F` does nothing.
36. **A configuration's value could not be typed** (UI): the cell was
    rebuilt from the stored value every frame, so each key was lost.
37. **The view cube took the clicks of windows over it** (UI): it was drawn
    in front of windows; it is with them now, as the navigation bar is (the
    Configurations window opens over it).
38. **Enter pressed OK during a pick** (UI): not while a plane, face or
    profiles are being picked for the dialog; `Esc` ends Draft's pick
    first.
39. **A boolean ran twice whenever its result was open** (kernel): the
    whole-face fallback runs only when a face was kept whole.
40. **Small face tweaks paid for the thread pool** (kernel): see above;
    `blend_edges` classifies with the loops-only cache.
41. **Material suggestions repeated keys and missed typos** (API).
42. **Two MCP descriptions had runs of spaces** (MCP): a test checks every
    tool and parameter description.

Tests added with them: Compute All counts evaluated and reused features in
cad-doc, through the API, MCP and the UI (`Ctrl+B` names the count); a
second MCP scenario runs the success paths of Shell, Replace Face,
Silhouette Split, Pattern on Path, Combine intersect, Move with Create
Copy, a defined material, configurations from CSV and exported, and
Compute All, with analytic values; the UI drives the new fields, the
Physical Material, Appearance and Configurations windows, `F` and `F6`;
thread-count determinism of a 16-edge fillet, a two-plate union and a
100-hole Offset Face; a non-ignored guard that 25 hole edges are filleted
in one go with the analytic volume.

## Remaining issues

Each is a gap against the spec (its mapping, section 4.1) or a
limit found by the audit; none is a wrong result of what exists.

1. **Delete is Remove.** The Delete key removes bodies with Remove
   features; the destructive Delete (no timeline feature) and Delete
   Face with healing do not exist (DL-2, DL-4, DL-5).
2. **Fillet options.** Variable, chord-length and asymmetric radius, tangent
   chain, G2, rule and full round fillets, several radius sets in one
   feature; edges meeting at a vertex are blended independently (no
   rolling-ball or setback corner patch). Edges other than straight edges
   between planes and circular edges between coaxial planes, cylinders and
   cones are refused.
3. **Chamfer options.** Distance and angle, corner types, Flip.
4. **Shell.** Both sides, a thickness per face, rounded corners.
5. **Draft.** Parting line and two-sided drafts. Flip is a check box, not
   the canvas arrow.
6. **Scale.** Non-uniform.
7. **Combine.** New Component, Objects To Cut, a mesh-assisted fallback
   for near-coincident geometry.
8. **Split Face / Split Body / Silhouette Split.** Sketch and surface
   tools; Split Solid Body for silhouettes; cones, tori and B-splines for
   silhouettes; a sphere seen square to its axis (the outline through its
   poles), or split by a plane through a pole, is refused (the split cannot
   cut through a pole).
9. **Move/Copy.** The free manipulator, Point to Point and Point to
   Position, an axis picked from an edge in the dialog, translations as
   expressions (they are millimetre vectors; document units convert typed
   text).
10. **Align.** Coordinate systems, +90° steps.
11. **Patterns.** A second direction, suppressed instances, patterns of
    features and faces.
12. **Appearance.** Per-face appearances and textures.
13. **Press Pull** has no drag manipulator.
14. **Remaining boolean cost.** A boolean between two 500-face plates
    still spends most of its second splitting the two faces with a
    thousand loops each (`cad_geom::region`); `Body::bbox` is conservative
    (B-spline control hulls), so face-pair filtering admits a few extra
    pairs.
15. **Remove of several bodies** makes one Remove feature per body (one
    undo step for all); the spec makes one feature for the selection. A
    Remove of several bodies needs a new feature form and its migration.
16. **Older designs' names**: the mapping (fix 30) undoes chains of up to
    six splits by one feature and the blend of single tools exactly; where
    a Fillet of several edges went in together (fix 1) the edges where its
    tools meet the body are cut in another order than before, and an old
    reference to one of those edges may not be found (the feature reports the
    edge gone and can be edited).
17. **wasm32.** `cargo check --target wasm32-unknown-unknown` of the core
    crates was not run: the target is not installed on the audit machine
    and CI does not run it. The new kernel code uses rayon as the kernel
    already did and nothing native.
