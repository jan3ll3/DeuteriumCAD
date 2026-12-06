# Simulation

DeuteriumCAD's simulation runs on its own voxel finite-element solver
(`crates/cad-sim`), exposed as `simulate.*` commands (so agents can run
studies through `deuteriumcad-mcp`) and the SIMULATION tab.

## Model

- The body's tessellation is filled with 8-node bricks: about `resolution`
  (default 32) along its longest side, with cell sizes per axis stretched so
  the grid spans the body's box exactly. A brick is solid when its centre is
  inside the body (a ray along z through each column, filled between
  entering and leaving hits).
- Constraints and loads name faces (`body/name`, as `body.faces` lists
  them); they act on the surface nodes within 0.75 of an element of the
  face.
- Properties come from the body's physical material (`material.assign`):
  Young's modulus, Poisson's ratio, density, yield strength, conductivity.
- Units: mm, N, MPa, tonnes (frequencies in Hz), W, °C.
- Solves are matrix-free: products gather per node in parallel and give the
  same result on any thread count. Conjugate gradients with a Jacobi
  preconditioner.

## Studies

| Command | What | Answers |
|---------|------|---------|
| `simulate.static` | linear elasticity; `fixed` faces, `loads` (force N, pressure MPa, or a magnitude N normal, along a vector or along a planar face or straight edge, with `flip`), `gravity` | max von Mises (MPa), max displacement (mm), safety factor, reactions; colour map of stress or displacement |
| `simulate.modal` | lumped mass, subspace iteration with Rayleigh–Ritz | the lowest `modes` frequencies (Hz); mode 1 drawn |
| `simulate.thermal` | steady conduction; `temperatures`, `heat` (W), `convection` (W/m²K, ambient) | min and max temperature; temperature map |
| `simulate.topology` | SIMP minimum compliance at `volume_fraction`, sensitivity filter, optimality criteria | compliance history; the shape as a mesh body (marching tetrahedra) |
| `optimize.parameters` | Nelder–Mead over user parameters | best values (left in the parameters), objective, constraint status |
| `generate.design` | generative design, one outcome: SIMP between `preserves` (held solid) in a box around them (`margin`) or a `space` body, without `obstacles`; loads (force components, or a magnitude normal to the faces, along a vector or along a planar face or straight edge, with `flip`) and fixed faces on the preserves; islands that miss the supports dropped; the result checked by a static solve and Taubin-smoothed | a timeline feature: the outcome as a mesh body, designed again when an input moves; `metrics` mass (g), max von Mises, max displacement, safety factor |
| `simulate.clear` | stops showing the result | |

## Accuracy

Linear bricks are stiff in bending with few elements through a thickness:
a cantilever with four bricks through its depth deflects about 80% of
Euler–Bernoulli; axial stiffness, conduction and frequencies are within a
few per cent (`crates/cad-sim/src/tests.rs`). Raise `resolution` for thin
parts. Stress is evaluated at element centres, so peak surface stress is
underestimated by about half an element's gradient.

## Generative design

`generate.design` (SIMULATION > Generative Design, or Generative Design
in the command search) grows a part from its connections. The behaviour
specification is `docs/behaviour/generative.md`.

1. Model the regions to keep as bodies: the bolt pads, bosses and faces the
   part must attach through (preserves). Model bodies where material must
   not go, such as bolt and tool access or clearance to neighbouring parts
   (obstacles). A bolt hole in a preserve is filled unless an obstacle
   occupies it.
2. Pick the fixed faces and the loaded faces on the preserves, with a force
   per load set.
3. Choose the share of the design space to fill (`volume_fraction`, the
   mass target; 0.2 by default) and the resolution.

The design space is a box around the preserves grown by `margin` (a
fifteenth of their size by default: a snug box keeps the elements fine on
the part, the outcome lean and the run short), or a `space` body. Elements
of the preserves are held solid; the rest is optimised for stiffness
(minimum compliance) at the volume asked for. The result is the elements
over half dense that connect to a support; when those miss a load (a small
volume fraction on coarse elements, still grey where it carries the load)
it is the densest elements instead, as many as the volume fraction asks
for. It is checked with a static solve: the feature's metrics give its
mass, the largest von Mises stress, displacement and the safety factor
against the material's yield strength (a warning when it is below 1). The
outcome is a mesh body. Convert Mesh with `method` `subdivision` (or
`patches`) turns it into a smooth solid of B-spline faces (a few per cent
more volume than the mesh); `faceted` gives an exact solid of flat
triangles. The surface is taken on a grid twice as fine as the analysis,
so struts one element thick stay attached.

A load is `{faces, force: [x, y, z]}` (N) or `{faces, magnitude,
direction, flip}`: the magnitude normal to the faces pushing into them
(`direction` `"normal"`, the default), along a vector, or along a planar
face's outward normal or a straight edge (`"body/name"`, kept as a
reference: the load turns with it), reversed by `flip`. `simulate.static`
and `simulate.topology` take the same forms.

### The study window

The window stands at the top right of the canvas, as the tool dialogs do.
Its selection fields take clicks in the viewport, as a feature dialog's
do: click a field, then the model; a click adds, a click on a picked one
removes it, Shift only adds, Esc stops picking. **Preserve Geometry** and
**Obstacle Geometry** take whole bodies (a click on any face or edge of a
body takes the body; a body is one or the other), **Fixed** and each
**Load** take faces of the preserves (a face takes a constraint or a load,
not both), a load's **Along** field a planar face or a straight edge.
What is selected when the window opens goes into it: bodies into Preserve
Geometry, faces into Fixed.

On the canvas the preserves are tinted green and the obstacles red, fixed
faces amber with padlocks, loaded faces blue with arrows along the force
and its magnitude (a push ends on the face, a pull starts from it). A
line over Generate says what is missing (preserves,
a Fixed face, a load, a load's faces or direction) and Generate stays off
until nothing is.

Generate builds the study's setup from the model as the command would
(`Document::generative_setup`) and designs it on another thread
(`cad_sim::generate_with`): the window shows a progress bar ("Optimizing:
iteration 12 of 25 · 8 s") and Cancel, which stops at the next iteration
and adds nothing; the frames go on and the model can be turned meanwhile.
When it is done the outcome is handed to the document
(`Document::remember_generative`) and `generate.design` runs as one undo
step, its regeneration taking the outcome instead of designing it again
(if the model changed in the meantime the window says so: Generate
again). The outcome body is selected, the window reports its mass, stress,
displacement and safety factor, and **Convert to B-rep** runs
`mesh.convert` (subdivision) on it. Double-clicking the Generative feature
(or its outcome) opens the window on the study: Generate again edits it,
in the background too.

Run times on the three-pad wall bracket of the `cad-app` tests (two wall
pads and a boss 60 mm out carrying 1000 N, a block in the way; automatic
margin, mass target 0.2, 25 iterations; `cad-sim`'s ignored test
`time_the_wall_bracket_at_the_defaults`), release build on a 16-core
desktop: 2.4 s at resolution 24 and 5.9 s at the default 32 (285 g of
steel, safety factor 28). A debug build (workspace crates at `opt-level`
1) takes about half as long again, and a machine busy with other builds
several times longer: the old window, which designed on the UI thread,
froze for 180 s in such a run. The old defaults (a margin of a fifth of
the preserves' size, 0.3) took as long and gave a 1.25 kg block that
swallowed the preserves and the obstacle.

Existing modelled parts work as preserves: model the mounting points of a
bracket, select them as preserves and the study grows the material that
joins them.

One outcome per study for now: several outcomes to compare, load cases,
manufacturing constraints (symmetry, minimum member size, extrusion and
milling directions), stress or displacement limits as targets (Minimize
Mass) and a solid outcome merged with the exact preserves are the next
steps (`docs/behaviour/generative.md` 9).

## Not yet

Thermal stress, buckling, contacts between bodies, pins and prescribed
displacements, local mesh refinement, result probes and slices, animated
mode shapes, free-free modal analysis.
