# Advanced features roadmap

The 22 requested advanced capabilities, how each fits DeuteriumCAD's
architecture (kernel crate → timeline feature → `cad-api` command → ribbon
and dialog; the MCP server picks every command up), and the order they are
built in, then further capabilities (23–39). Status marks as in `feature-checklist.md`: `[x]` done, `[~]`
partial, `[ ]` not started.

## Principles

- Everything stays pure Rust and deterministic; heavy numerics run with
  `rayon` over independent elements, never shared mutable state.
- Every capability is a command first, so agents can drive it through
  `deuteriumcad-mcp` and the GUI gets it at the same time.
- Geometry operations are timeline features that regenerate; simulation and
  optimisation results are document items (like INSPECT analyses), not
  geometry, until the user turns a result into a body.
- Exact where cheap, fitted where needed: operations that cannot keep
  analytic geometry (deformations, sweeps along free curves) fit B-splines
  with a stated tolerance and record it on the edges.

## Order of work

1. Materials and rendering (12, 21): needed by simulation (physical
   properties) and by procedural textures.
2. Sweeps (11): needed by springs, threads and pipes among the generators.
3. Mechanical generators (5).
4. Deformation and lattice deformation (1, 6) on one generic "map a body
   through a function" refit.
5. Simulation (13, 14, 15) on a voxel finite-element core, then topology
   optimisation (17) and parametric optimisation (18) on the same solver.
6. Advanced patterning and procedural shapes (4, 20).
7. Procedural surface textures (10).
8. The low-feasibility items (2, 3, 7, 8, 9, 16, 19, 22) after the
   foundations above.

## Geometry and modelling

| # | Feature | Approach in DeuteriumCAD | Status |
|---|---------|---------------------|--------|
| 1 | Solid deformation: bend, twist, taper, shear | `cad_model::deform`: a smooth map applied to a body by refitting every face as a B-spline over its parameter box and every edge at its own parameters (topology and names kept, fit deviation recorded as edge tolerance); `model.deform` bend / twist / taper / shear along an axis over a range | `[x]` SOLID > MODIFY > Deform ▸ |
| 2 | Advanced fillets and chamfers | done: constant-radius fillets and equal / two-distance chamfers of straight edges between planes and circular edges between coaxial planes, cylinders and cones (`cad_model::blend`, `model.fillet`, `model.chamfer`; the section across the edge is extruded or revolved and subtracted or united). Next: rolling-ball fillets on the boolean's surface/surface intersection for general edges, variable and chord-length radius, setbacks at vertices, G2 blends, distance/angle chamfers | `[~]` |
| 3 | Intelligent direct editing | face recognition (bosses, pockets, holes, fillets as features) on top of the hybrid conversion's surface fitting; Move Face, Delete Face with healing, Replace Face | `[ ]` |
| 4 | Advanced patterning | Pattern on Path (`model.pattern_path`: spacing or spread, turning with the path) and variable patterns placed by expressions in `i` and `n` (`model.pattern_variable`: translation, rotation, scale) | `[~]` fill a region, skip instances, patterns of features `[ ]` |
| 5 | Mechanical generators | parametric primitive features (every dimension an expression, editable in the dialog and timeline): `generate.spur_gear` (involute, module/teeth/pressure angle/bore), `generate.bolt` / `nut` / `washer` (ISO 4017/4032/7089, M3–M24), `model.coil`, `model.sphere`, `model.torus`; SOLID > CREATE > Mechanical ▸ | `[~]` helical gears, racks, modelled threads, shafts, pulleys `[ ]` |
| 6 | Lattice / freeform deformation | trivariate Bernstein (Sederberg–Parry) lattice around bodies on the same refit; `model.lattice` (divisions, margin, moves) and `model.lattice_move`; the cage is drawn while the dialog is open | `[~]` dragging control points in the viewport `[ ]` |
| 7 | Feature-aware transformations | transforms that keep design intent: scale a hole's diameter, keep fillet radii under scaling; needs the recognition of 3 | `[ ]` |
| 8 | Precision sculpting | FORM environment on `cad-subd` with soft selection and numeric gumball (see `design-workspace.md` §6) | `[ ]` |
| 9 | Advanced surface blending | G1/G2 blend surfaces between edges, Fill with continuity, match surface | `[ ]` |
| 10 | Procedural surface textures | knurl, ribs, hexagonal and Voronoi cells, fractal noise as real displacement: the body remeshed isotropically and pushed along its normals (triplanar for planar patterns), optionally only on chosen faces with a fade; a mesh body for printing or rendering (`generate.texture`, MESH > CREATE > Surface Texture: it only makes a mesh body, so it is not on SOLID) | `[x]` normal-map display without geometry `[ ]` |
| 11 | Advanced sweeps | sweep a profile along a path chain: perpendicular frames (rotation-minimising), fixed orientation, twist and taper along the path, guide rail; solid and surface | `[~]` perpendicular (rotation-minimising) and parallel orientation, twist, end scale, solid and surface (`model.sweep`, `surface.sweep`); guide rails, sharp-cornered paths `[ ]` |

## Materials and simulation

| # | Feature | Approach in DeuteriumCAD | Status |
|---|---------|---------------------|--------|
| 12 | Materials library | a built-in table of physical materials (density, Young's modulus, Poisson's ratio, yield and ultimate strength, thermal conductivity, specific heat, expansion) each with an appearance (base colour, metallic, roughness); per-body assignment stored in the document; mass and weight in `body.info` | `[x]` 27 materials, custom materials (`material.define`), assignment (`material.assign`), mass in `body.info`, MODIFY > Physical Material window |
| 13 | Stress analysis (FEA) | `cad-sim`: the body voxelised from its tessellation into 8-node bricks sized to span its box exactly, linear elasticity, Jacobi-preconditioned matrix-free CG (parallel, deterministic); fixed faces, forces, pressure, gravity; von Mises, displacement, safety factor, reactions as colour maps (`simulate.static`, SIMULATION tab) | `[x]` cantilever and axial bars checked against beam theory |
| 14 | Modal / vibration analysis | the same stiffness with a lumped mass matrix; lowest modes by subspace iteration with Rayleigh–Ritz (`simulate.modal`) | `[x]` first bending frequency within 5% of Euler–Bernoulli |
| 15 | Thermal simulation | steady conduction on the voxel mesh: fixed temperatures, heat inputs, convection (`simulate.thermal`) | `[x]` |

## Generative design and optimisation

| # | Feature | Approach in DeuteriumCAD | Status |
|---|---------|---------------------|--------|
| 16 | Generative design | one outcome done: preserve and obstacle bodies, a box or body design space, fixed faces and loads on the preserves, SIMP with the preserves pinned, a static check and a smoothed mesh outcome as a timeline feature (`generate.design`, `cad_sim::generative`). Next: outcome quality (faster solver for finer grids, crisper members, a safety-factor target); several outcomes in parallel with a comparison table; manufacturing constraints (symmetry, minimum member size, directions); the outcome converted and joined to the exact preserves (modelled mounting points kept exact, their holes kept open by automatic obstacles); loads as a magnitude along a picked direction (edge, axis, face normal) with draggable arrows in the view, pressure, moment/torque and bearing loads, and several load cases optimised together | `[~]` |
| 17 | Topology optimisation | SIMP with a sensitivity filter and optimality criteria on the voxel solver; the iso-surface by marching tetrahedra becomes a mesh body to convert (`simulate.topology`) | `[x]` |
| 18 | Parametric optimisation | Nelder–Mead over user parameters within ranges, minimising or maximising mass, volume, area, stress or displacement under penalised constraints (`optimize.parameters`) | `[x]` |
| 19 | Stress-driven geometry | variable-thickness lattices and fillets sized from the stress field of 13 | `[ ]` |
| 20 | Procedural shape generation | lattice infills clipped to a body: gyroid, Schwarz P, diamond TPMS shells and cubic struts as closed mesh bodies (`generate.lattice`, MESH > CREATE > Lattice Infill, marching tetrahedra on the voxel grid); variable patterns (4) | `[~]` graded lattices, conformal lattices, node-based programs `[ ]` |

## Rendering

| # | Feature | Approach in DeuteriumCAD | Status |
|---|---------|---------------------|--------|
| 21 | Fast real-time material rendering | the wgpu mesh shader gets per-object metallic/roughness and a physically based (GGX) specular with the environment for metals | `[x]` GGX + Smith + Schlick with roughness-blurred environment; appearances (`material.appearance`, MODIFY > Appearance) |
| 22 | PBR and ray-traced rendering | a CPU path tracer (`cad-render::trace`): BVH, GGX/Schlick metallic-roughness over Lambert, sky and sun with soft shadows, ground shadow catcher, transparency, filmic tone curve, deterministic per-pixel sampling; `render.image` (MCP) and UTILITIES > Render (a window: current view, background thread, progressive preview, then Save PNG…) | `[x]` HDR environments, depth of field, decals, GPU tracing `[ ]` |

## Further capabilities

Capabilities chosen for their value to DeuteriumCAD's users and agents and for
their fit with the architecture. Each gets a behaviour specification in
`docs/behaviour/` before it is built.

| # | Feature | Approach in DeuteriumCAD | Status |
|---|---------|---------------------|--------|
| 23 | Configurations / design tables | named sets of parameter values (and feature suppression) stored in the document; activating one sets the parameters and regenerates; a table view and CSV import/export; every configuration exportable in one go | `[x]` `config.*` (create from current, activate, set, suppress, CSV `config.table` / `config.import`, `config.export` of every configuration), MODIFY > Configurations window |
| 24 | Measured values in expressions, sensors | expression functions over the model (`volume(Body1)`, `mass(...)`, `area(...)`, `distance(a, b)`) re-evaluated on regeneration; sensors are conditions on them (`mass(Body1) < 250 g`) that warn in the timeline when broken; optimisation (18) can target them | `[~]` sensors (`sensor.add`: mass, volume, area, distance between bodies, min/max limits; INSPECT > Sensor and a Sensors browser folder with alerts); measured values inside expressions `[ ]` |
| 25 | Feature statistics | regeneration time per feature, evaluated vs reused, slowest first; points at the features to suppress, freeze or simplify | `[x]` `inspect.feature_stats`, INSPECT > Feature Statistics window |
| 26 | Freeze bar | features above the bar keep their last result and are not regenerated until thawed: big imported or meshed bodies stop costing time | `[x]` `timeline.freeze`; timeline right-click Freeze up to here / Unfreeze all, a blue bar and tinted frozen features; edits to frozen features refused |
| 27 | Reference viewer (parents and children) | the dependency graph of a feature (what it reads, what reads it), with the reason for each link (sketch plane, body, face reference, parameter); before deleting or reordering, what breaks | `[x]` `feature.dependencies`; timeline right-click Show dependencies |
| 28 | Face rules / relate faces | on the tweak engine: a face edit carries along faces that are coplanar, coaxial or concentric with it; relate commands set one face to another's plane or axis; Delete Face heals holes, pockets and fillets away | `[ ]` |
| 29 | User-defined features / feature templates | a group of timeline features saved with its inputs (a sketch plane, a face, a body) and parameters; inserting it asks for new inputs and copies the features with references remapped | `[ ]` |
| 30 | Custom feature scripts | a script with declared parameters registered as a feature type: a timeline feature that reruns the script through the command API on regeneration, so agents and users can add their own tools | `[ ]` |
| 31 | Weldments / structural members | profiles (tube, box, angle, channel, I-beam, from a library or a sketch) swept along sketch lines; corner treatments (mitre, butt, trimmed to each other); a cut list with lengths and angles | `[ ]` |
| 32 | Mould tools | parting line from the silhouette (Silhouette Split exists), shut-off surfaces, parting surface, then core and cavity by splitting a mould block; with draft analysis | `[ ]` |
| 33 | Defeature / shrinkwrap | a simplified copy for sharing or simulation: holes, fillets and small features under a size removed, or an outer envelope only (voxel or convex wrap); stays linked to the original | `[ ]` |
| 34 | 3D wireframe curves | intersection curves, projected and composite curves, 3D splines through points, helices and spirals as construction features; usable as sweep paths and loft rails | `[ ]` |
| 35 | Boundary and N-sided surfaces | surfaces through a network of curves in two directions with G0/G1/G2 to neighbouring faces; joins item 9 | `[ ]` |
| 36 | Design checks | rules run after regeneration (minimum wall thickness, minimum fillet radius, draft for moulding, undercuts, standard hole sizes) with a pass/fail report and a highlight on the faces | `[ ]` |
| 37 | 3D annotations (PMI / MBD) | GD&T frames, datums and dimensions attached to faces and edges in 3D, saved in STEP AP242 | `[ ]` |
| 38 | Branches and merges | named versions and branches of the timeline, compare (Compare exists), merge feature edits | `[ ]` |
| 39 | Direct dimension drag | the dimensions of the selected feature drawn in the viewport and dragged or typed in place | `[ ]` |

Order: the inexpensive, high-value tools on the existing document model
first (23, 24, 25, 26, 27), then 28 and 29 on the tweak engine and the
timeline, then 31, 33, 34 and 36; 30 and 38 after the command API settles;
32, 35 and 37 with the surfacing and drawing work.
