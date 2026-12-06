# DeuteriumCAD

A ground-up parametric CAD system written in Rust: a boundary-representation
solid modelling kernel, constraint-based sketching, a history-based parametric
document with incremental regeneration, and a desktop interface built on
`egui` and `wgpu`.

## Workspace layout

| Crate        | Purpose |
|--------------|---------|
| `cad-math`   | f64 vectors, tolerances, planes, frames, boxes, transforms, exact predicates, polynomial roots |
| `cad-geom`   | Curves (line, circle, ellipse, NURBS), surfaces (plane, cylinder, cone, sphere, torus, NURBS), evaluation, projection, tessellation, intersections |
| `cad-brep`   | Arena-allocated B-rep topology with persistent naming, validation, trimmed-face tessellation, mass properties |
| `cad-sketch` | 2D sketch entities, geometric/dimensional constraints, Newton–Levenberg solver, degree-of-freedom analysis, closed-profile extraction |
| `cad-model`  | Modelling operations: extrude, revolve, primitives, booleans |
| `cad-doc`    | Parametric document: named parameters and expressions with units, feature timeline, dependency graph, incremental and parallel regeneration, undo |
| `cad-io`     | Native document format, STEP AP214 import/export, STL import/export, OBJ export |
| `cad-mesh`   | Triangle mesh bodies: imports kept as meshes, deviation, reduce, remesh, smoothing, hole filling, quad meshing |
| `cad-subd`   | Freeform subdivision form cages: Catmull-Clark limit surfaces and conversion to B-rep |
| `cad-sim`    | Voxel finite elements: static stress, modal frequencies, thermal, topology optimisation, generative design |
| `cad-render` | CPU rendering: design thumbnails, headless pictures and the progressive path tracer behind Render |
| `cad-library`| The design library (Data Panel): hubs, projects, folders, designs and versions on a folder or Google Drive |
| `cad-api`    | Command registry shared by the GUI palette, dialogs and the MCP server; session state; loopback bridge |
| `cad-mcp`    | `deuteriumcad-mcp`: Model Context Protocol server over stdio (attaches to a running app or runs headless) |
| `cad-app`    | `deuteriumcad`: the desktop application (egui + wgpu) |

## Highlights

- Exact analytic surfaces (plane, cylinder, cone, sphere, torus) plus NURBS;
  booleans with tangency handling; persistent naming so references survive
  edits.
- A modelling interface with a browser, a timeline with rollback,
  live-preview feature dialogs, sketch mode with constraints and dimensions,
  and a spacebar command palette filtered by context.
- Fully parametric: named parameters with units, expressions on every
  dimension, incremental regeneration that recomputes only what changed, with
  independent branches evaluated in parallel.
- Agents are first-class: every command is an MCP tool. Run `deuteriumcad-mcp`
  next to the app and an assistant edits the same live model.

## Building

```sh
cargo build --release
cargo run --release --bin deuteriumcad
cargo test --workspace
```

Requires a stable Rust toolchain (1.95 or newer). Model units are
millimetres; all kernel math is double precision.

DeuteriumCAD was called cadtool before. Preferences, recovery copies,
libraries and `.cadt` designs saved under the old name still open; see
[docs/branding.md](docs/branding.md#renamed-from-cadtool).

## Spacebar search

Press **Space** anywhere to get every operation available in the current
state: model mode, sketch mode, with a selection, with undo available.
Fuzzy-typed queries (`ext`, `cp` for circular pattern, `mass properties`)
rank matches with highlights, recent commands come first, shortcuts are
shown, and `width = 20` sets a parameter directly.

## MCP

```jsonc
// MCP client configuration
{ "mcpServers": { "deuteriumcad": { "command": "/path/to/deuteriumcad-mcp" } } }
```

Start `deuteriumcad` first to work on the open document; without it the server
runs a headless session (add `--headless` to force that, `--open FILE` to
load a document).

See [ARCHITECTURE.md](ARCHITECTURE.md) for the design,
[AGENTS.md](AGENTS.md) for contributor rules, and [docs/](docs/README.md)
for the user guide, command reference, file format notes and the
[feature checklist](docs/feature-checklist.md) that marks every planned
capability against what DeuteriumCAD has.

## License

Not decided yet. Until a license file is added, all rights are reserved by
the repository owner.
