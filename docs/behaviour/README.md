# Behaviour specifications

These documents are DeuteriumCAD's own behaviour specifications: area by
area, they state how the application behaves (or must behave), and they are
the source of truth for implementation and review:

| File | Area |
|------|------|
| `sketch.md` | Sketch mode: entering/leaving, every Create and Modify tool, constraints, dimensions, selection, profiles, palette, preferences |
| `solid-create.md` | SOLID > CREATE: Extrude, Revolve, Sweep, Loft, Rib, Web, Emboss, Hole, Thread, primitives, patterns, Mirror, Thicken, Boundary Fill, components |
| `solid-modify-construct.md` | SOLID > MODIFY (Press Pull, Fillet, Chamfer, Shell, Draft, Scale, Combine, face/body splits, Move/Copy, Align, Delete/Remove, materials, Parameters dialog), CONSTRUCT, INSPECT and (chapter 7) SELECT in model mode |
| `document-units.md` | Document Settings: per-document length and angle units, precision, grid and snap; how typed values and expressions convert |
| `data-panel.md` | Data Panel: hubs, projects, folders, designs, Save with Version Description and Milestone, version history (open, promote / Save As Latest), upload, export, trash, pins, offline cache; DeuteriumCAD's library over folder and (later) Google Drive hubs |
| `insert-svg-dxf.md` | INSERT > Insert SVG and Insert DXF: the dialogs and units, the problems the importer must avoid (slow complex files, open profiles, DPI and unit-less scale), and DeuteriumCAD's design: exact readers into `cad_io::drawing`, healing and diagnostics, exact or simplified conversion, solver and display performance, `sketch.import_drawing` |
| `mesh-to-cad.md` | Mesh tab: Generate Face Groups, Convert Mesh (Faceted, Prismatic, Organic), patch-layout surfacing; DeuteriumCAD's methods (faceted, prismatic, hybrid, patch layouts, subdivision fit), face groups, deviation |
| `design-workspace.md` | The Design workspace toolbar: tabs, panels and their menus, the contextual SKETCH and FORM tabs, the navigation bar |
| `form.md` | FORM environment: Create Form, the primitives and CREATE tools, every MODIFY, SYMMETRY and UTILITIES tool, display modes; DeuteriumCAD's subdivision cages (`cad-subd`, `form.*`) |
| `surface.md` | SURFACE tab tools |
| `assemble.md` | Components, joints and the ASSEMBLE tools |
| `local-recovery.md` | Local autosave and recovery |
| `history-capture.md` | History capture modes: direct, suspended and parametric modelling (`document.modeling_mode`) |
| `generative.md` | Generative Design: preserve and obstacle geometry, constraints and loads (direction types, Flip), objectives, Pre-check, Generate with progress and Cancel, outcomes and Design from Outcome; DeuteriumCAD's study window and `generate.design` |

Each document describes the target behaviour, then maps it to DeuteriumCAD
(OK / PARTIAL / WRONG / GAP per behaviour), lists the gaps in order and ends
with numbered Given/When/Then acceptance statements. Statements marked
"(to verify)" are provisional: settle them before a test pins them down.

How to use them:

- Before implementing or changing a tool, read its section and the matching
  acceptance statements; turn the statements into tests where the behaviour
  is testable without a window (`crates/cad-app/src/headless.rs` runs the
  real app without a GPU).
- When the intended behaviour changes, fix the spec in the same change, and
  drop "(to verify)" from a statement once it is settled.
- When starting a new area (Assemble, Surface, Sheet Metal, Drawings…), add
  a document here first.
