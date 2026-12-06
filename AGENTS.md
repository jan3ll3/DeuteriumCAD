# AGENTS.md — working on DeuteriumCAD

The operating manual for coding agents (any vendor) working on DeuteriumCAD.
`ARCHITECTURE.md` explains the design; `docs/` holds reference material.

## Project summary

Pure-Rust parametric CAD: B-rep kernel (`cad-math`, `cad-geom`, `cad-brep`),
sketcher (`cad-sketch`), modelling ops (`cad-model`), parametric document
with incremental regeneration (`cad-doc`), file formats (`cad-io`), mesh
bodies (`cad-mesh`), freeform forms (`cad-subd`), simulation and generative
design (`cad-sim`), CPU rendering (`cad-render`), the design library
(`cad-library`), a command layer shared by the GUI and the MCP server
(`cad-api`), the MCP server (`cad-mcp`) and the egui/wgpu desktop app
(`cad-app`).

## Build, test, lint

```sh
cargo build --workspace            # everything, including the GUI
cargo test --workspace             # all unit and integration tests
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
cargo run -p cad-app               # desktop app
cargo run -p cad-mcp -- --headless # MCP server on stdio
```

## Rules

1. No `unsafe`, no non-Rust dependencies.
2. Millimetres, radians, `f64`; use `cad_math::Tolerance`.
3. New modelling capability = kernel code + `cad-doc` feature + `cad-api`
   command (+ dialog + ribbon button with an `Icon`). Never GUI-only
   geometry.
4. Keep topology names deterministic (`TopoName`).
5. Tests accompany every kernel change; validate bodies and compare volumes.
6. Clippy and rustfmt must pass; CI enforces `-D warnings`.
7. Commit messages: imperative summary line, body explaining why.
   Do not add AI authorship or coauthor credits, generated-by signatures,
   or assistant session links to commits, pull requests, or repository files.
8. Desktop first, browser later: nothing below `cad-app` may depend on
   native-only APIs without a `cfg(not(target_arch = "wasm32"))` gate.
9. No license has been chosen; do not add license headers or files.
10. `docs/feature-checklist.md` is the roadmap: flip a capability's mark in
    the commit that delivers it.
11. GUI tests run the app headless; a headless `CadApp` has
    `allow_native_dialogs == false`, so file dialogs never open under test.
    Only `main` enables them (`CadApp::with_native_dialogs`).
12. No other CAD software named. Code, UI text, command descriptions and
    documentation describe DeuteriumCAD on its own terms; do not name or
    compare with other CAD products or kernels.
13. `docs/behaviour/` holds the behaviour specifications, each with a DeuteriumCAD
    mapping and acceptance statements; implement and verify UI behaviour
    against them, and add a document before starting a new area.

## Ground rules

- **No AI attribution.** Do not add AI authorship or coauthor credits,
  generated-by signatures, or assistant session links to commits, pull
  requests, or repository files.
- **No other CAD software named.** Code, UI text, command descriptions and
  documentation describe DeuteriumCAD on its own terms; do not name or
  compare with other CAD products or kernels.
- **Pure Rust, no unsafe.** Every crate is `#![forbid(unsafe_code)]`. Do not
  add C/C++ dependencies or a different geometry kernel.
- **Units and precision.** Lengths are millimetres, angles radians inside the
  kernel (degrees only at the UI/expression boundary), `f64` everywhere.
  Tolerances come from `cad_math::Tolerance` (linear 1e-6 mm); never compare
  with ad-hoc epsilons when a tolerance is in scope.
- **Every operation is a command.** New modelling capabilities go into the
  kernel crates first, then get a command in `cad-api::commands` so the GUI
  palette, dialogs and the MCP server all gain it at once. Do not add
  GUI-only modelling code.
- **Persistent naming.** Topology created by features carries
  `TopoName { feature, tag }`. Operations that create or split entities must
  derive names deterministically (`TopoName::derived`, `split`) so references
  survive regeneration.
- **Deterministic, parallel-safe.** Kernel code must give identical results
  regardless of thread count; use `rayon` over independent work (faces,
  bodies, dependency levels), never shared mutable state.
- **Keep clippy clean and tests green.** CI runs `cargo fmt --check`,
  `cargo clippy --workspace --all-targets -D warnings`, `cargo test --workspace`.
  Formatting: `rustfmt.toml` (max width 100). Numeric crates allow
  `needless_range_loop` and `manual_memcpy`.
- **Edition 2024, Rust 1.95+.** `gen` is a keyword; let-chains are used
  freely.

## Workspace map

| Crate | Role | Entry points |
|-------|------|--------------|
| `cad-math` | vectors (glam f64), `Tolerance`, `Frame`, `Plane`, `Interval`, boxes, transforms, predicates, roots, spatial hash | `lib.rs` re-exports |
| `cad-geom` | `Curve2/Curve3/Surface` enums, NURBS, tessellation, curve/surface and surface/surface intersection, pcurve fitting, planar region extraction | `curve3.rs`, `surface.rs`, `ssi.rs`, `pcurve.rs`, `region.rs` |
| `cad-brep` | arena topology (`Body`, faces/loops/coedges/edges/vertices), naming, validation, tessellation, classification, mass properties, primitives | `topo.rs`, `tess.rs`, `validate.rs` |
| `cad-sketch` | 2D entities, constraints, Newton solver with minimum-norm steps, DOF analysis, profile extraction | `entity.rs`, `constraint.rs`, `solver.rs`, `profile.rs` |
| `cad-model` | extrude, revolve, booleans, transforms, patterns | `extrude.rs`, `revolve.rs`, `boolean.rs`, `ops.rs` |
| `cad-doc` | expressions with units, parameters, feature definitions, incremental DAG regeneration, undo, document | `expr.rs`, `params.rs`, `feature.rs`, `regen.rs`, `document.rs` |
| `cad-io` | native `.cadt` (RON), STEP AP214 read/write, STL, OBJ | `step/`, `stl.rs`, `obj.rs`, `native.rs` |
| `cad-mesh` | triangle mesh bodies (f32, face groups): BVH, deviation, reduce, remesh, smoothing, hole filling, quad meshing | `lib.rs`, `remesh.rs`, `reduce.rs`, `deviation.rs`, `quadmesh/` |
| `cad-subd` | subdivision form cages, Catmull-Clark limit patches, B-rep conversion | `form.rs`, `acc.rs`, `brep.rs`, `fit.rs` |
| `cad-sim` | voxel FEM: static stress, modal, thermal, topology optimisation, generative design, lattices | `fem.rs`, `studies.rs`, `topo.rs`, `generative.rs` |
| `cad-render` | CPU rendering: thumbnails, headless pictures, the progressive path tracer behind Render | `lib.rs`, `trace.rs` |
| `cad-library` | the Data Panel's hubs, projects, folders, designs and versions (folder and Google Drive stores) | `lib.rs`, `folder.rs`, `gdrive.rs` |
| `cad-api` | command registry + dispatcher, `Session`, loopback bridge, installed-font provider for sketch text | `commands.rs`, `remote.rs`, `fonts.rs` |
| `cad-mcp` | `deuteriumcad-mcp` binary: MCP over stdio, attaches to a running app or runs headless | `lib.rs`, `main.rs` |
| `cad-app` | `deuteriumcad` binary: egui/wgpu desktop application | `app.rs`, `ui.rs`, `sketch_mode.rs`, `dialogs.rs`, `render.rs` |

## How to do common things

- **Add a modelling feature**: implement the geometry in `cad-model` (with a
  test in `cad-model/src/tests.rs` that checks volume/area and
  `validate(&body).is_empty()`), add a `FeatureKind` variant and evaluator in
  `cad-doc` (`feature.rs` + `regen.rs`), then a `CommandSpec` and dispatch arm
  in `cad-api/src/commands.rs`, and finally a dialog field set in
  `cad-app/src/dialogs.rs` (`Dialog::feature_edit`), plus a ribbon button: a
  new `Icon` in `cad-app/src/icons.rs` and a `tool_button` in `ui.rs`. The MCP
  server picks the command up automatically.
- **Follow the behaviour specifications**: `docs/behaviour/` holds the
  behaviour specifications (sketch, solid create, solid modify/construct/
  inspect and more), each with a DeuteriumCAD mapping and acceptance statements;
  statements marked "(to verify)" are provisional. Implement and verify UI
  behaviour against them; add a document before starting a new area.
- **Update the checklist**: `docs/feature-checklist.md` lists every planned
  capability with a `[x]`/`[~]`/`[ ]` mark. When a capability
  lands or improves, flip its mark and name the command in the same commit;
  when planning work, pick from it in section order.
- **Add a sketch tool**: entity support in `cad-sketch`, a `sketch.*` command,
  then a `SketchTool` variant in `cad-app/src/sketch_mode.rs` and its ribbon
  button (an `Icon` in `icons.rs`, a `tool_button` in `ui.rs::sketch_ribbon`).
  A tool that edits existing geometry (click curves, a preview on a clone of
  the solved sketch, then the command) lives in `sketch_mode/modify/` and ends
  in a `Spec::Command` that `sketch_commit` runs; a tool whose command is not
  registered yet reports "needs <command>" (`SketchTool::is_wired` follows the
  registry). The right-click menu is `sketch_mode/menu.rs`.
- **Debug a boolean**: `cad_brep::validate::validate` lists topology issues;
  `cad_geom::pcurve::pcurve_deviation` checks pcurves; tessellate with
  `TessTol::fine()` and compare `mass_props` against the expected volume.
- **Run the app headless**: `cargo run -p cad-app -- --smoke 20 --no-bridge`
  renders a few frames and exits (needs a display or `xvfb-run`).
- **See the UI without a window**: `DEUTERIUMCAD_PREVIEW_DIR=target/preview cargo
  test -p cad-app preview` writes PNGs of the icon sheets and the ribbon,
  rasterised on the CPU by `cad-app/src/headless.rs`, which can also run the
  real `CadApp` (no window, no GPU) so tests can drive and inspect the UI.
- **Drive the app from an agent**: start `deuteriumcad` (it listens on
  `127.0.0.1:7391`), then run `deuteriumcad-mcp`; it forwards every tool call to
  the live session. Without a running app it works headlessly.

## Testing expectations

- Geometry tests assert against analytic volumes/areas with relative
  tolerances (1e-3 for analytic surfaces, 5e-3 for NURBS approximations).
- Round-trip tests (STEP, STL, native) must validate the re-imported body.
- Regeneration tests count `evaluated` vs `reused` features to guard
  incremental behaviour.
- Add a test for every bug fixed in the kernel.
- GUI tests run the real application headless (`headless::new_app`,
  `CadApp::headless()`, the `sketch_mode` test `Harness`), never a window. An
  application built that way has `allow_native_dialogs == false`: Open, Save,
  Import, Export and the screenshot chooser only report in the status bar
  instead of opening an `rfd` dialog on the machine the tests run on. Only
  `main` turns them on (`CadApp::with_native_dialogs`); never do it in a test.

## Platform rules

- Desktop first, browser later: keep everything below `cad-app` free of
  native-only dependencies, gate TCP/threads/timers with
  `cfg(not(target_arch = "wasm32"))`, and keep string/byte I/O entry points
  next to path-based ones. `cargo check --target wasm32-unknown-unknown` on
  the core crates must keep passing.
- The spacebar search (`cad-app/src/dialogs.rs`, `cad-api::matching_commands`)
  must list every operation available in the current state; a new command
  with the right `contexts` appears there automatically. Keyboard
  shortcuts live in one table, `cad-app/src/keymap.rs` (`DEFAULTS`); the
  key handling, tooltips, menus and the search all read the keymap, and
  users change it from a tool's right-click menu.
- DeuteriumCAD's own licence has not been decided: do not add licence
  headers. Third-party notices are in `THIRD-PARTY-NOTICES.txt` (built into
  the app, Help > About); after any change to `Cargo.lock` run
  `python tools/third_party_notices.py` (a test fails when a locked package
  is missing). See `docs/licensing.md`.

## Things to be careful about

- `rustfmt` reformats aggressively; when patching files with scripts, anchor
  on short unique strings or line numbers after formatting.
- Periodic surfaces: pcurves may live on any branch (`u + k·2π`); loops must
  be continuous in parameter space. `add_coedge_auto` follows the previous
  coedge's end; poles need degenerate edges (`add_degenerate_edge`).
- `BodyId` is `{feature, index}`: bodies are identified by the feature that
  created them, so timeline edits keep references stable.
- Every `cad-api` command is one undo step (`Document::collapse_undo`).

## Using the MCP server as an agent

The server exposes every command as a tool (`model_extrude`,
`sketch_rectangle`, `document_info`, ...). Typical flow:

1. `sketch_create` with a plane (`XY`, a plane feature id, or
   `body/face` from `body_faces`).
2. Draw with `sketch_rectangle`, `sketch_circle`, `sketch_line`, ... and
   constrain with `sketch_constrain` / drive with `parameter_set`.
3. `model_extrude` / `model_revolve` with `operation` new|join|cut|intersect.
4. Inspect with `document_info`, `body_info`, `body_faces`; fix with
   `feature_edit`; revert with `document_undo`.
5. `io_export` to STEP/STL/OBJ, `document_save` for the native format.

Body ids look like `feature:index`; face names like `feature:tag`.
