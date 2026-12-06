# Architecture

DeuteriumCAD is organised as a stack of independent crates. Lower layers know
nothing about the layers above them; everything above `cad-model` works
through plain data (feature definitions, JSON commands) so it can be driven by
the GUI, by tests, or by an AI agent over MCP.

```
cad-app (egui + wgpu desktop)      cad-mcp (MCP server over stdio)
            \                          /
             \   JSON commands        /
              ----- cad-api ---------          command registry + Session
                       |
                    cad-doc                    parameters, timeline, regeneration, undo
                   /       \
             cad-model    cad-io               extrude/revolve/booleans/blends · STEP/STL/OBJ/3MF/native
                 |
             cad-sketch                        constraints, solver, profiles
                 |
              cad-brep                         topology, naming, tessellation
                 |
              cad-geom                         curves, surfaces, NURBS, intersections
                 |
              cad-math                         f64 vectors, tolerances, frames, predicates
```

Beside the stack: `cad-mesh` (mesh bodies, on `cad-math`), `cad-subd`
(freeform forms, on the geometry and B-rep layers and `cad-mesh`) and
`cad-sim` (voxel FEM, topology optimisation and generative design, on
`cad-mesh`) are used by `cad-doc` and `cad-model`; `cad-render` (CPU
pictures and the path tracer) and `cad-library` (the Data Panel's storage)
by `cad-api`.

## Geometry (`cad-geom`)

Curves and surfaces are closed enums (`Curve2`, `Curve3`, `Surface`), so every
kernel algorithm matches on a small fixed set of analytic types plus NURBS.
Analytic cases (plane/cylinder/cone/sphere/torus, line/circle/ellipse) are
handled exactly wherever possible: pcurves of lines on planes are lines in
parameter space, circles on cylinders are lines, meridians on spheres are
lines, and so on. Only genuinely free-form situations fall back to fitted
B-splines (`fit::interpolate_fn`, adaptive to a tolerance).

Surface/surface intersection (`ssi.rs`) combines analytic solutions with a
marching algorithm seeded from a coarse mesh overlap, refined by a 4×4
Newton iteration in both parameter spaces. Tangential contacts are repaired
by locating exact junction points with Gauss–Newton and re-chaining.

Tolerances: `LINEAR_TOL = 1e-6 mm`, `ANGULAR_TOL = 1e-9 rad`,
`PARAM_TOL = 1e-9`. Tangency uses a looser radius `3·sqrt(tol·size)`.

## Topology (`cad-brep`)

Generational arenas hold vertices, edges, coedges, loops, faces and shells.
Each face owns its surface and a flag `same_sense` relating face normal to
surface normal. Coedges carry pcurves parameterised exactly like the edge's
3D curve, so a coedge is `(edge, forward, pcurve)`. Degenerate edges model
cone apexes and sphere poles; seams are edges used twice by one loop.

Every entity has a `TopoName { feature, tag }`. Names are assigned by the
feature that creates an entity and derived deterministically when entities
are split or merged, which is what makes references such as "the top face of
Extrude 3" survive regeneration.

Tessellation triangulates faces in parameter space with a constrained
Delaunay triangulation scaled by the surface metric, inserts interior rows on
ruled surfaces, rejects slivers, and runs faces in parallel with `rayon`.
Edges are tessellated once and shared between adjacent faces, so meshes are
watertight.

## Sketching (`cad-sketch`)

Entities own their points. The solver treats every point coordinate and
radius as a variable, evaluates constraint residuals and analytic Jacobians,
and takes damped Newton steps of minimum norm `δ = Jᵀ(JJᵀ + λ(I + D))⁻¹(−r)`.
Minimum-norm steps are what make under-constrained sketches move as little
as possible when dragged, which is the behaviour users expect. Degrees of
freedom come from the Jacobian rank (SVD); conflicting constraints are
reported by residual. The system is split into independent blocks first:
variables held by a one-variable equation (reference and fixed geometry, a
driving offset's distance) are constants that tie nothing together, and an
equation with a variable of its own is peeled off a large block and solved
last. A block core of more than 256 variables is solved with sparse
factorizations (`solver/sparse.rs`): the same Newton step through a sparse
Cholesky of `J W⁻¹ Jᵀ` in minimum degree order, with columns that many
equations read added back by Woodbury's identity, and the rank and the free
entities from a sparse Givens QR. That QR has no column pivoting, so its rank
is checked against an estimate of the smallest singular value of its
triangle, and the dense SVD decides where that is close to the threshold. A
solve keeps each block's rank analysis for the free-entity analysis. A drag
keeps what its pointer moves share in a `DragCache` (the blocks, the
orderings, symbolic factorizations and buffers of the sparse ones, their
ranks; the Select tool holds one per gesture, and a move whose system has
another structure works everything out afresh), so a move costs its Newton
steps and lands where an uncached solve lands, bit for bit. A dimensioned
framework of about 2000 curves solves in 9 to 31 ms and drags at
2 to 10 ms per pointer move (release build). AutoConstrain and Auto
Dimension decide a candidate that the geometry satisfies already without a
solve: `solver::Incremental` keeps the system as constraints are added and,
per block, the sparse QR factor of its Jacobian; the candidate's rows are
rotated into it, which tells how much they raise the rank where that is
clear (the solver decides the rest and the candidates that move geometry).
On an import of 2000 lines they take 0.45 s and 0.16 s, with the
result of deciding every candidate by a solve
(`docs/audits/audit-sketch-modify-constrain.md`).
Tangency between curves that meet at an end point is
written through the joint (radius perpendicular to the line, or the two centres
and the joint collinear) because the distance form is rank-deficient there.
Ellipses are an entity with a centre point, a major-axis end point and a
minor-radius variable; profiles carry them as exact rational NURBS.

`cad_sketch::create` holds the creation modes (three-point and
centre rectangles, tangent circles and arcs, regular polygons, the five slot
kinds, ellipses, fit-point and control-point splines). Each builds its shape
together with the constraints that keep it behaving like that shape, validates
before it touches the sketch, and is exposed through `sketch.*` commands with
a `mode` argument (`cad-api/src/commands/sketch_create.rs`).

Profiles are closed regions found by splitting curves at mutual
intersections and walking the planar graph (`cad_geom::region`), returning
outer loops with holes and an interior point for selection.

## Modelling (`cad-model`)

Extrude and revolve build exact topology: planar/cylindrical/conical/
spherical/toroidal side faces for analytic profile segments and ruled or
revolved NURBS otherwise, with exact pcurves on caps and degenerate edges at
apexes. Booleans intersect face pairs in parallel, split faces by the
resulting curves using region extraction, classify pieces by exact ray
casting, and assemble the result with vertex/edge merging and tolerant
topology. Transforms and patterns rename copies deterministically.
`interference` checks many bodies at once: each is tessellated once, the
pairs whose boxes meet are intersected in parallel (a pair the boolean
refuses is moved a hair to tell touching from overlapping, and one it cannot
settle is reported, never passed over), and the groups come back in pair order
whatever the thread count.

## Document (`cad-doc`)

A `DocumentDef` is the serializable truth: a parameter table (expressions
with units), an ordered feature list, the rollback marker and body names. A
`Document` wraps the definition with undo/redo snapshots and the regeneration
cache.

Regeneration builds a dependency graph from the definitions: explicit feature
references plus, for every referenced body, its creating feature and every
later feature that may modify it. Features at the same depth evaluate in
parallel. Each feature's inputs are summarised by a signature (definition,
referenced parameter values, dependency stamps); unchanged signatures reuse
cached results, so editing a dimension recomputes only what depends on it.
Failures pass bodies through unchanged and are reported per feature.

`BodyId = { feature, index }`: a body is identified by the feature that
created it, and later features modify it in place, so references stay valid
along the whole timeline.

## I/O (`cad-io`)

The native format is a versioned RON envelope around `DocumentDef`. STEP
AP214 export writes exact analytic surfaces and curves; import parses Part 21
(including complex entity instances, units and assemblies) into a compact
table (interned type names, 24-byte parameters, an index per type, the
product structure indexed once), rebuilds topology
and lets the kernel fit pcurves (in parallel over the faces of a shell),
then closes gaps at poles with degenerate edges chosen to keep loop
orientation consistent. STL (binary/ASCII) and OBJ
cover meshes; STL import welds vertices and can produce a polyhedral solid.

## Commands (`cad-api`) and MCP (`cad-mcp`)

Every operation is a named command with a JSON schema and a context list
(model mode, sketch mode, selection kinds). `Session` holds the document,
selection, active sketch and the clipboard (sketch geometry cut or copied
with `edit.*`, a serde-serialisable `Clip`). The desktop app runs commands
from its palette and dialogs; the MCP server exposes the same registry as
tools and can attach to a running app over a loopback JSON-RPC bridge, so an
agent and a user share one live model.

## Desktop app (`cad-app`)

The viewport is a custom wgpu pass inside egui (MSAA, depth buffer): shaded
faces with per-object uniforms (selection/hover highlight), edge lines, grid,
origin planes. Picking is CPU ray casting against the tessellation. Sketch
mode draws with the egui painter on top of the 3D view and talks to the
solver live while dragging. Feature dialogs create the feature immediately and
edit it in place (live preview); Cancel rolls the edits back, leaving nothing
to redo. Sketch Move/Copy previews its move in the document the same way
(behind one undo snapshot that OK replaces with the `sketch.move` command),
and `CadApp::run` steps such a preview aside before every command, so no
command sees, saves or undoes an unfinished move. The spacebar palette
filters commands by the current context.

Visibility follows the browser's light bulbs. Which bodies, sketches and
construction planes are hidden is document state (`DocumentDef::hidden_bodies`
and `hidden_features`, set by `body.visibility`, `sketch.visibility` and
`feature.visibility`): it is saved with the file and takes no undo step of its
own. The viewport skips hidden sketches (the one being edited is always
drawn), sketch snapping ignores them, and `model.extrude` / `model.revolve` hide
the sketch of the first feature built on it (`Session::prefs.auto_hide_sketch`,
which the app keeps in its UI layout). The origin's planes and axes are window
state (`visibility::OriginVisibility`, kept with the layout), not part of the
model.

## Freeform forms (`cad-subd`)

FORM bodies are Catmull-Clark control cages (`cad_subd::Cage`: positions,
quads, creases, corners). Each quad's limit surface is a bicubic patch
whose control points are fixed combinations of cage vertices (`acc`:
exact where the corners are regular, Loop–Schaefer approximate around
star points); `brep` turns the patches into a B-rep with a face per quad
and shared edge curves. Open cages are evaluated directly
(`Cage::topology_open`: open edges count as creases, an open-edge vertex
of one quad is a corner). `refine::catmull_clark` is the exact
subdivision step (the limit surface kept); `form` holds the primitives and
every FORM edit as plain functions. In the document a `FeatureKind::Form`
holds the cages and regenerates their bodies; `cad-api`'s `form.*` commands
edit them; `cad-app/src/form.rs` is the FORM environment (cage display,
picking, drags, the tools' dialogs). Spec `docs/behaviour/form.md`,
audit `docs/audits/audit-form.md`.

## Performance notes

- Tessellation, boolean face-pair intersection and regeneration levels use
  `rayon`.
- Form surfaces: the patch stencils, the B-rep faces and exact subdivision
  run in parallel over vertices, quads and edges with fixed-order sums (the
  same result for any thread count, tested on 1, 4 and 7 threads; loops
  over fewer than 2048 items run as one task); a form of more than 1500
  faces is dragged as its cage and the move is run as `form.edit` once on
  release. A form body has at most 100 000 faces (its B-rep holds a
  bicubic face for each: 80 000 faces take about a second to build).
- Bodies are shared as `Arc<Body>`; the scene cache re-tessellates only when
  the `Arc` identity changes.
- Measure and window selection search triangles through a bounding volume
  tree (`cad_brep::measure`) and project onto the exact surfaces afterwards,
  rather than tessellating finely: a coarse mesh finds where, the geometry
  says how far. Analyses over many bodies tessellate them in parallel.
- The GPU keeps per-body vertex/index buffers; only changed bodies upload.
- Expression evaluation and dependency hashing are cheap relative to
  geometry; regeneration cost is dominated by booleans, which are parallel.

## Platforms: desktop first, browser later

Everything below `cad-app` compiles for `wasm32-unknown-unknown` today
(`cargo check --target wasm32-unknown-unknown -p cad-math -p cad-geom
-p cad-brep -p cad-sketch -p cad-model -p cad-doc -p cad-io -p cad-api`), and
the design keeps the door open:

- The kernel, document and command layer have no native dependencies; file
  formats have string/byte APIs (`read_step`, `write_step`, `read_stl`,
  `document_from_str`) next to the path-based helpers.
- Native-only pieces are isolated: the loopback TCP bridge
  (`cad_api::remote`) is `cfg`-gated off wasm, timing uses a stopwatch that
  degrades to zero in the browser, and file dialogs live in `cad-app`.
- egui/eframe and wgpu both target the web (WebGPU with a WebGL fallback);
  the viewport renderer uses only core wgpu features.

What a browser build needs when the time comes: an `eframe` web entry point,
`rfd`'s async file dialogs or the File System Access API for open/save, a
WebSocket (or `postMessage`) transport instead of TCP for the MCP bridge,
and `wasm-bindgen-rayon` (or single-threaded fallbacks) for the parallel
loops. None of these touch the kernel.

