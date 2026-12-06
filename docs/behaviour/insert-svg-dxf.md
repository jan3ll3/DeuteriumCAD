# Behaviour specification: Insert SVG and Insert DXF

The source of truth for bringing 2D vector files (SVG, DXF) into a DeuteriumCAD
sketch. It specifies the workflow of **Insert SVG** and **Insert DXF**,
lists the problems a 2D importer must avoid, and then specifies DeuteriumCAD's
design, which is built for speed on complex files, closing faces (or
showing exactly where and why they do not close), getting the scale right,
and accepting files from many exporters. Sibling documents in this folder
cover the sketch environment (`sketch.md`) and the Solid tab.

**How to use it.**

- Sections 1–4 describe the workflow: Insert SVG (1), Insert DXF (2),
  working with the imported geometry afterwards (3), and the problems the
  importer must avoid (4).
- Sections 5–11 are DeuteriumCAD's design: the pipeline and the format-neutral
  drawing model (`cad_io::drawing`), the readers, units and placement,
  healing and diagnostics, conversion to sketch entities, solver and
  display performance, commands, and the GUI.
- Section 12 maps every behaviour to DeuteriumCAD (all `GAP` today except the
  drawing model), section 13 orders the work, section 14 lists acceptance
  statements (`ISV-xx` SVG, `IDX-xx` DXF, `IMP-xx` shared), section 15 lists
  the decisions the implementers still have to make.
- Follow `AGENTS.md`: readers live in `cad-io` (string/byte entry points, no
  file system needed), healing and conversion in the kernel crates, one
  `sketch.*` command per user action (one undo step), and the GUI in
  `cad-app`. The MCP server gets the commands automatically.

## Conventions

- Statements marked (to verify) are provisional: settle them before a test
  pins them down. Sections 5 onwards are DeuteriumCAD's own design decisions.
- **Bold** text is the exact UI wording (tool names, dialog fields,
  options, menu items).
- Lengths are in millimetres and angles in degrees at the user/command
  boundary; the kernel keeps mm and radians.
- "Drawing units" are the coordinates written in the file; "placed" means
  after units and the user's placement transform.

## Table of contents

- [1. Insert SVG](#1-insert-svg)
- [2. Insert DXF](#2-insert-dxf)
- [3. After the insert: working with imported geometry](#3-after-the-insert-working-with-imported-geometry)
- [4. Problems to avoid](#4-problems-to-avoid)
- [5. DeuteriumCAD design: goals and pipeline](#5-deuteriumcad-design-goals-and-pipeline)
- [6. Readers](#6-readers)
- [7. Units, scale and placement](#7-units-scale-and-placement)
- [8. Healing and diagnostics](#8-healing-and-diagnostics)
- [9. Conversion to sketch entities](#9-conversion-to-sketch-entities)
- [10. Performance: solver, profiles, display](#10-performance-solver-profiles-display)
- [11. Commands and GUI](#11-commands-and-gui)
- [12. DeuteriumCAD mapping](#12-deuteriumcad-mapping)
- [13. Gap list (implementation order)](#13-gap-list-implementation-order)
- [14. Acceptance statements](#14-acceptance-statements)
- [15. Decisions for the implementers](#15-decisions-for-the-implementers)

---

## 1. Insert SVG

### 1.1 Where it is

- **Design** workspace, **Insert** menu, **Insert SVG**. The Sketch
  contextual tab also has an **INSERT** panel with **Insert DXF**, **Insert
  SVG** and **Canvas** (see `sketch.md` §1.4).
- SVG suits detailed artwork such as logos, text and PCB silkscreens.

### 1.2 Procedure

1. **Insert > Insert SVG**.
2. In the **Insert** file dialog, browse to an SVG file and click
   **Insert**; the **Insert SVG** dialog opens.
3. Click a planar face (or plane) in the canvas. A sketch is created on it
   and the image geometry is centred on the sketch origin. When a sketch
   is active the SVG goes into the active sketch (the exact rule for active
   versus new sketch: to verify).
4. Position the image with the on-canvas manipulator (move, rotate, scale
   handles) or with the values in the dialog; all values are relative to the
   image origin.
5. **OK** places the geometry; the sketch with the SVG shows in the canvas.
   The scale is set before OK: moving or rescaling afterwards is ordinary
   sketch editing (see 3).

### 1.3 Dialog fields

| Field | Behaviour |
|-------|-----------|
| **X Distance** | Moves the geometry horizontally; positive to the right of the origin. |
| **Y Distance** | Moves the geometry vertically; positive moves it **above** the origin, as for DXF (D1: one convention for both formats, P15). |
| **Z Angle** | Rotates about the origin; positive is counter-clockwise, as in the sketch (D1; a clockwise-positive angle for SVG alone is one of the inconsistencies of P15). |
| **Horizontal Flip** | Mirrors across the Y axis. |
| **Vertical Flip** | Mirrors across the X axis. |
| **Scale** | One uniform factor, typed or dragged with the manipulator; separate X/Y scale and skew are part of the placement controls (7.3). |
| **Control Point Frame** | Shows the control point frame of the imported splines for reshaping. |

A dialog with only these fields would lack a units field, a DPI field,
"fit to size" and a reference distance, which users need; 7.2 to 7.4 add
them.

### 1.4 Units and scale

- SVG pixels convert at 96 px = 1 inch (25.4 mm), the CSS reference, but
  only when the file declares no units: the units the file declares
  (`width="210mm"`, the `viewBox`) are honoured (7.2). An importer that uses
  the pixel value alone turns 100 × 100 pt into 26.458 mm (100 px at
  96 px/in).
- SVG editors differ in the user unit they write: 96 per inch (the CSS
  reference), 72 per inch (a 96 px/in import of such a file comes in at
  75 % size and needs a scale of 1.333) or 90 per inch (older editors); 6.3
  lists the producers. Users should not have to work around this by
  setting a document scale in the editor (3.77953, 2.64583 or 0.264583 user
  units per mm, depending on the editor version) or a special export DPI.
- The dialog's **Scale** value is applied exactly once.
- **Scale entire sketch at first dimension** (a preference) works on
  imported SVG geometry too (`sketch.md` §6).
- The scripting interface takes the file, an X/Y offset of the SVG origin
  from the sketch origin and a scale factor, and says what a scale of 1
  means in length (7.1, `sketch.import_drawing` in 11.1).

### 1.5 What the import creates

- Imported geometry is free by default. Fixing it (shown green) protects it
  from accidental change but makes users unfix it with **Fix/UnFix**
  (select all, toggle the lock) before editing, so fixing is an option
  (9.2, P14).
- Curves arrive as splines; arcs drawn as Bézier paths in the source arrive
  as splines, not circles or arcs (Simplified mode can refit them, 9.3).
  Curves flattened by the exporter (some SVG editors export polylines)
  arrive as many short lines. Imported splines are ordinary control point
  splines, edited like native ones (9.1); **Control Point Frame** shows
  their control points.
- Strokes are imported as their centre-line path, without width (D8); a
  stroked and filled shape, or an exporter that writes the fill and the
  stroke as two paths, gives doubled outlines, which healing removes (8.2,
  P5).
- Text: `<text>` is skipped with a note, or (option) becomes sketch text
  (6.1, D7); a single text box that can only be extruded as a whole is not
  enough. Converting text to paths before export avoids the question.
- Unsupported content: a generic message that the file holds no or
  unsupported information is not enough; every skipped element (clipPath,
  mask, use, pattern, image) is named with a count (6.1, IMP-15).
- The imported geometry matches what browsers and other programs render
  from the same SVG (strokes as centre lines aside).

## 2. Insert DXF

### 2.1 Where it is

- **Design** workspace, **Insert > Insert DXF**; also in the Sketch
  tab's **INSERT** panel. An electronics workspace's own **Insert
  DXF/DWG** is out of scope here.
- Opening or uploading a DXF as a design is a separate route, not
  specified here.

### 2.2 Procedure

1. **Insert > Insert DXF**.
2. Select a planar face (or plane) to place the sketch on. With an
   active sketch and **Single Sketch**, the active sketch is selected
   automatically.
3. Browse to the DXF; it appears in the canvas with its origin at the
   sketch origin (no centring, unlike SVG). The units can be chosen as soon
   as the file is read.
4. Adjust the settings, **OK** inserts it into a new sketch.

### 2.3 Dialog fields

| Field | Behaviour |
|-------|-----------|
| **Plane** | Planar face or construction plane for the sketch. |
| **Position: X Distance / Y Distance** | Offsets of the DXF origin; positive X right, positive Y **above**. Rotation, flip and scale come from the shared placement controls (7.3). |
| **Units** | The units that scale the imported DXF: at least mm, cm, m, in, ft (the full list is in 7.2). |
| **Insert Mode** | **Single Sketch** (selected layers into one sketch) or **One Sketch per Layer** (one sketch per selected layer). |
| **DXF Layers** | All layers checked by default; uncheck the ones not wanted. Off and frozen layers are listed unchecked (IDX-04). |
| **Control Point Frame** | Shows the control point frame for modifying the geometry. |

Splines import as splines; turning runs of short lines into arcs and
splines is Simplified mode's job (9.3), not a separate tool.

### 2.4 Units

- When the file has no units (`$INSUNITS` 0 or missing), the dialog says
  so and uses the design's units until the user picks units in the list
  (7.2). A centimetre default would make millimetre drawings arrive 10× too
  large; 25.4× errors (inch/mm confusion) are the other common mistake, so
  each choice shows the resulting size.

### 2.5 What the import creates and what it skips

- Lines, arcs and circles import directly, without exploding them in the
  source program first. Imported geometry follows the same Fix rule as SVG
  geometry (1.5, `sketch.md` §1.4).
- Splines import as true splines of their own degree (6.2, 9.1), so files
  with splines and Béziers need no exploding. Some DXF writers produce
  degree-5 control-vertex splines, which low-end programs cannot read, and
  some write fit-point splines with only their end points; the reader takes
  degree-5 splines exactly (D16).
- Hatches are skipped by default (sketches have no hatches). A DXF that
  holds only HATCH entities (some illustration programs write such files)
  must not import nothing with OK greyed out: the dialog offers the hatch
  boundaries (6.2, P11).
- TEXT/MTEXT and dimensions are skipped with notes, or (options) become
  sketch text and dimension graphics (6.2, D7).
- Paper-space layouts are not imported (model space only), except when
  model space is empty (6.2).
- 3D geometry is ignored.
- Blocks: INSERT entities expand into the block's geometry (6.2), not into
  components.
- Versions and writers vary: some R14 exporters write LWPOLYLINEs as
  SPLINEs, and some R14 files open blank in other programs; every version
  from R12 to R2018 reads (6.2, IDX-14).

### 2.6 API

- The import options name the construction plane or planar face the
  sketches are created on, the X, Y offset of the DXF origin from the
  sketch origin (default (0, 0)), single sketch or one sketch per layer,
  the layers to import (initially all) and the units (`units`, 11.1).
- The result lists the created sketches: one per layer that contains 2D
  geometry, or one in all with the single-sketch option, whatever the
  number of layers; 3D geometry is ignored.

## 3. After the insert: working with imported geometry

- **Fix/UnFix** (Sketch > Constraints) toggles the lock; fixed geometry is
  green.
- **Sketch Scale** (Modify > Scale) scales selected geometry uniformly about
  a base point by a factor or the manipulator. An exact size comes from
  measuring a known feature and scaling by the ratio, or from placing a
  dimension with **Scale entire sketch at first dimension** on
  (`sketch.md` §6), which works on imported geometry too; scale by
  reference at import (7.4) makes both unnecessary.
- Non-uniform scale and skew of existing sketch geometry are not available
  (non-uniform scale exists only for bodies). At import they are part of
  the placement (7.3), so extruding, scaling the body non-uniformly and
  projecting back, or stretching in the vector editor first, is not needed.
- Large imported sketches must not need workarounds such as turning
  **Show Profile** off, fixing every imported curve so the solver ignores
  it, splitting the drawing into several sketches or redrawing it natively:
  section 10 keeps unconstrained imported geometry out of the solve. A
  script that builds geometry entity by entity can defer recompute until it
  is done.
- Finding open profiles: closed regions are shaded when Show Profile is on;
  free end points are white, connected ones black. Without a check that
  lists the gaps, users draw temporary lines across the drawing ("divide
  and conquer") to find the leak, then Extend/Trim/Coincident to fix it;
  the import diagnostics (8.3) list every gap instead.
- Closing sketch gaps: a command that takes a sketch and a gap tolerance
  and merges the points within it can subtly change the placement of
  geometry, run for a long time on a large file and still miss cases;
  healing at import (8) does the job with a stated tolerance and reports
  what it moved.

## 4. Problems to avoid

Problems that 2D importers commonly show, their causes, and what DeuteriumCAD
does about each (section numbers refer to the design below).

| # | Problem | What users see | Cause | DeuteriumCAD answer |
|---|---------|----------------|-------|----------------|
| P1 | Very slow or hanging import of complex SVG/DXF | Import runs for minutes, in one case a day; "not responding"; an SVG that imported before loops and crashes after an update | The sketcher solves and searches every entity: one that handles about a hundred items well gives a poor experience with a 9,000-item SVG, and DXFs with thousands or tens of thousands of entities make whole-sketch operations appear hung | Exact segments read in linear time, healing with spatial hashing, entities committed in one batch, the solver skipping unconstrained geometry, progress and cancel (5, 8, 10) |
| P2 | Slow sketch after import | Moving, scaling, editing or finishing the sketch takes long; a Mac Pro was as slow as a home PC | Single-threaded solve of every curve on every change; profile detection over all curves; points redrawn | Constraint-group partitioning, cached tessellation and profiles, spatial picking (10) |
| P3 | Profiles that do not close | Regions not shaded, extrude refuses; the leak is invisible | Tiny gaps between path ends, curves that "do not precisely overlap", special curve types | Healing with a stated tolerance, every open end and gap listed and drawn with its size (8) |
| P4 | No way to find the gap | Users draw lines across the art to bisect ("divide and conquer"); gap-closing add-ins cost money and fail at times | No diagnostic in the sketcher | Diagnostics list with click-to-zoom, "close all gaps up to x" (8.4) |
| P5 | Doubled / overlapping outlines | Two lines a hair apart; stroke and fill both outlined; tiny sliver profiles | Exporters write fill and stroke as two paths, image traces produce near-duplicates | Duplicate removal, overlap report, fill/stroke filters (6.1, 8) |
| P6 | Wrong scale from SVG | 75 % (files at 72 dpi), 133 %, differences between editor versions, declared mm ignored; scale applied twice | 96 px/in used for everything, `width`/`viewBox` units ignored | Declared units honoured, DPI choice with exporter hints, size readout (7) |
| P7 | Wrong scale from DXF | 10× (cm default) or 25.4× off; the units list appears only after a delay | `$INSUNITS` missing or 0; a fallback to design units or cm | Units read from the header, a clear "no units" state with the resulting size shown for each choice (7.2) |
| P8 | No exact size | Only a uniform factor; users measure and divide or rely on scale-at-first-dimension (which fails on SVG) | Dialog has no size fields | Fit to width/height, scale by a reference distance picked on the preview (7.4) |
| P9 | No non-uniform scale, skew | Must extrude, scale the body, project back, or edit the source | Sketch scale is uniform only | Exact stretch, skew, mirror in placement (7.3) |
| P10 | Text missing or odd | `<text>`, TEXT, MTEXT, dimensions skipped, or one text box | Text not supported or not converted | Notes for every skipped text; option to make sketch text (6) |
| P11 | Hatches missing / empty import | Hatch-only files import nothing | Hatches skipped | Skipped with a note; offer to import hatch boundaries (6.2) |
| P12 | Splines become many lines, or arcs become splines | Polylines of hundreds of tiny segments; circles unselectable as circles | Exporters flatten or write Béziers; the importer keeps what it gets | Exact import keeps arcs/ellipses as such; Simplified mode refits lines into arcs and splines within a tolerance (9.3) |
| P13 | Import fails or shows nothing | A generic "unsupported information" message; paper-space DXF; R14 quirks of some writers | Unsupported elements/entities, layouts, versions | Broad reader coverage, paper-space fallback, notes that say what was skipped and why (6) |
| P14 | Imported geometry locked | Green, must be unfixed (sometimes twice) | Fixed by design | No constraints by default; Fix only on request (9.4) |
| P15 | Inconsistent conventions | SVG +Y below / clockwise angle, DXF +Y above | Two separate tools | One dialog and one placement model for both (7.3, decision D1) |

---

## 5. DeuteriumCAD design: goals and pipeline

### 5.1 Goals

1. **Complex files import fast and stay usable**. The reference
   worst case is a traced illustration: 38 filled paths, 539 closed
   sub-paths, about 11,000 segments, of which 3,916 are rotated elliptical
   arcs with radii down to 0.01, 2,656 quadratic and 1,650 cubic Béziers
   (the rest lines). It must read, heal and convert in well under a few
   seconds on a desktop, and the sketch must stay interactive afterwards
   (targets in 10.5).
2. **Faces close, or the user sees where and why not**.
3. **Scale is easy and right**: declared units honoured, DPI choice for
   unit-less SVG, fit to width/height, scale by a known distance picked on
   the preview; plus non-uniform stretch, skew, rotate, mirror and move.
4. **Many exporters accepted** (SVG editors, DXF files from other CAD
   programs, laser/CNC software; 6.3), with notes for everything skipped.
5. **A familiar workflow**: INSERT > Insert SVG / Insert DXF, pick a
   plane or use the active sketch, a dialog with manipulators, layers, one
   sketch or one per layer.
6. **Agents can do it too**: commands for import and for inspection without
   change.

### 5.2 Pipeline

```
 file bytes ──read──▶ Drawing (exact, file units, y up, notes)        cad_io::drawing::{svg,dxf}
     │                    │  progress 0–40 %, cancel
     │                    ▼
     │            select (layers, fills/strokes, hidden, text, hatches, paper space)
     │                    ▼
     │            place: Affine2 = user placement ∘ units      Drawing::transformed (exact)
     │                    ▼
     │            heal + diagnose (tolerance in mm, placed)     cad_sketch (or cad_geom) import::heal
     │                    │  progress 40–70 %
     │                    ▼
     │            convert (exact | simplified)                  cad_sketch import::convert
     │                    │  progress 70–100 %
     │                    ▼
     └──────────▶ commit: entities appended in one batch, one undo step   sketch.import_drawing
```

- The **preview** in the dialog uses the same `Drawing`, flattened once in
  file units and drawn through the placement matrix, so moving, rotating or
  scaling the preview never re-reads or re-heals. Healing and
  diagnostics depend on the placed size (the tolerance is in mm), so they
  rerun (debounced) when the scale or tolerance changes; with a spatial hash
  this is fast enough for the worst case (IMP-27).
- Nothing is approximated before the conversion step, and the conversion is
  exact unless the user asks for simplified geometry. The data
  model already guarantees this: `Seg::transformed` is exact for every
  segment kind under any affine map, including stretch and skew of arcs
  (`crates/cad-io/src/drawing/mod.rs`, `transforms_are_exact_for_every_segment_kind`).

### 5.3 The drawing model (exists)

`cad_io::drawing` (commit 7f0856b) is the format-neutral result of every
reader:

| Type | Meaning |
|------|---------|
| `Drawing` | `format`, `shapes`, `layers`, loose `points`, `units`, `notes`; `bounds()`, `segment_count()`, `transformed(&Affine2)` |
| `Shape` | One SVG element or DXF entity (an INSERT expands into its block's shapes): `contours`, `layer`, `style`, `source` (element id/tag and line, or entity type and handle) |
| `Contour` | Segments in order, `closed` when the file closes it (`Z`, closed polyline) |
| `Seg` | `Line`, `Arc` (elliptical, circular when `rx == ry`; centre, radii, rotation, start parameter, signed sweep up to a full turn), `Quad`, `Cubic`, `Nurbs` (degree, knots, control points, optional weights) |
| `Style` | `fill: Option<FillRule>`, `stroke`, `color` |
| `Layer` | `name`, `color`, `visible` (off/frozen DXF layers, hidden SVG groups) |
| `Units` | `mm_per_unit` and `UnitSource::Declared(..)` or `Assumed(..)` |
| `Note` | message, source, count (repeats counted, not repeated) |
| `Affine2` | `matrix(a b c d e f)`: `translate`, `scale(sx, sy)`, `rotate`, `skew`, `then_after`, `inverse`, `is_similarity` |
| `Progress` | fraction callback that can cancel (`Cancelled`), with `part(from, to)` for sub-steps |

Readers take `&str`/`&[u8]` (no file system; the browser build; AGENTS.md
platform rules).

## 6. Readers

Both readers must never panic and never hang on malformed input: limits on
nesting depth (`<use>`/`<g>`, block INSERT recursion, 64 levels), cycle
detection for references, and every non-finite number dropped with a note.

### 6.1 SVG reader

**Document and coordinates**

- Parse XML with a pure-Rust parser (decision D10). Accept `.svg`; `.svgz`
  (gzip) if a pure-Rust inflater is accepted (D10).
- Root `width`/`height` with absolute units (`mm`, `cm`, `in`, `pt`, `pc`,
  `Q`) and a `viewBox`: the unit of the drawing is `width / viewBox.width`
  (and the same for height; when they disagree, `preserveAspectRatio`
  decides the uniform scale and alignment, default `xMidYMid meet`) →
  `UnitSource::Declared("millimetres (width=210mm)")`.
- `width`/`height` in `px` or unit-less, or missing: user units are CSS
  pixels → `UnitSource::Assumed("96 px/in")`, with the exporter hint of 6.3
  (72 px/in for Illustrator). `%` sizes are relative to nothing: note,
  treated as missing.
- Nested `<svg>` elements establish their own viewport and viewBox
  transform. `em`/`ex` lengths use 16 px per em with a note.
- y axis: SVG's y points down; the reader flips it (`y ↦ −y` after all
  transforms) so the `Drawing` has y up, as the model requires.

**Geometry elements**

| Element | Result |
|---------|--------|
| `<path d>` | All commands, absolute and relative: `M L H V C S Q T A Z`; implicit repeated commands; `S`/`T` reflect the previous control point (or use the current point when the previous command was not a curve); `A` converted from endpoint to centre parameterisation (SVG 2 appendix: radii scaled up when too small, zero radius → line, `large-arc`/`sweep` flags); each `M` starts a new contour; `Z` closes it; numbers in all SVG forms (`1e-3`, `.5.5`, `-1-2`, flags without separators `a1 1 0 00 1 1`). |
| `<rect>` | 4 lines, or with `rx`/`ry` 4 lines and 4 elliptical (circular when equal) quarter arcs; `rx`/`ry` clamped to half the side; zero width or height → nothing, with a note. |
| `<circle>`, `<ellipse>` | One full `Arc`. |
| `<line>`, `<polyline>`, `<polygon>` | Lines; polygon closed. |
| `<g>` | Transform and style inheritance. |
| `<use>` | Instance of the referenced element (`href` or `xlink:href`) with `x`, `y` and its transform; `<symbol>` with its own viewBox. |
| `<defs>`, `<symbol>`, `<clipPath>`, `<mask>`, `<marker>`, `<pattern>` | Not drawn by themselves (only through `<use>`). Clipping and masking are not applied: the full geometry is imported, with a note "clip path ignored on n elements" (D9). |
| `<text>`, `<tspan>`, `<textPath>` | Skipped with a note and the text content, or (option) a sketch text (`sketch.text`) at the anchor with the font size; fonts mapped by family name, fallback noted (D7). |
| `<image>` | Skipped; note suggests Insert Canvas. |
| `<foreignObject>`, `<filter>`, gradients | Skipped (gradients only affect paint: a gradient fill counts as filled). |

**Transforms and styles**

- `transform` lists (`matrix`, `translate`, `scale`, `rotate(a cx cy)`,
  `skewX`, `skewY`) on every element, composed with `Affine2::compose`; the
  segments are transformed exactly (`Seg::transformed`).
- Style from presentation attributes, `style="..."`, and `<style>` sheets
  with simple selectors (element, `.class`, `#id`, grouped selectors, and
  descendant selectors of those); `!important` honoured; inheritance down
  the tree. Properties read: `fill`, `fill-rule`, `fill-opacity`, `stroke`,
  `stroke-width`, `display`, `visibility`, `opacity`, colour values (named,
  `#rgb`, `#rrggbb`, `rgb()`), `none`. Illustrator writes its styles as
  classes in a `<style>` block, so this is required, not optional.
- `display:none` and elements inside hidden groups are skipped by default
  (listed, can be included); `visibility:hidden`, zero opacity likewise.
- Layers: Inkscape layers (`<g inkscape:groupmode="layer"
  inkscape:label="...">`), else top-level `<g>` with an `id` (Illustrator
  layer groups, Affinity `serif:id`), else one layer "SVG".
- `Shape.source`: the element's `id` if any, else tag and line number.

### 6.2 DXF reader

**File level**

- ASCII and binary DXF (binary files are recognised by the 22-byte
  sentinel line at the start of the file, `SENTINEL` in
  `cad-io/src/drawing/dxf/lex.rs`);
  versions R12 (AC1009) to 2018 (AC1032); unknown versions read with a note.
- Group-code pairs parsed streaming (no whole-file token vector needed);
  progress reported by byte offset.
- Text encoding: UTF-8 for AC1021 (2007) and later; `$DWGCODEPAGE`
  (ANSI_1252 etc.) before; `\U+XXXX` escapes decoded. Invalid bytes replaced,
  with a note.
- Sections: `HEADER` (`$INSUNITS`, `$MEASUREMENT`, `$EXTMIN/$EXTMAX`),
  `TABLES` (`LAYER`: name, colour, off = negative colour, frozen = flag 1;
  `BLOCK_RECORD`), `BLOCKS`, `ENTITIES`. `OBJECTS` ignored.
- Model space only by default (group 67 = 1 or the `*Paper_Space` blocks are
  paper space); when model space is empty and paper space is not, the
  dialog offers the paper-space content.

**Entities**

| Entity | Result |
|--------|--------|
| `LINE` | Line. |
| `CIRCLE`, `ARC` | Full or partial circular `Arc`; angles in degrees, counter-clockwise; OCS (see below). |
| `ELLIPSE` | Elliptical `Arc` from centre, major-axis vector, ratio, start/end parameters. |
| `LWPOLYLINE` | Lines and bulge arcs (`bulge = tan(θ/4)`, negative = clockwise); closed flag; constant/varying widths ignored with a note; OCS elevation. |
| `POLYLINE` + `VERTEX` + `SEQEND` (R12 style) | 2D polylines as LWPOLYLINE; curve-fit/spline-fit polylines use their fit vertices (flag 8) and skip the frame vertices (flag 16); 3D polylines planar in Z = const imported, non-planar skipped; polyface/polygon meshes skipped. |
| `SPLINE` | `Nurbs` from degree (71), knots (40), control points (10), weights (41, rational flag 4), closed/periodic flags (unclamped periodic knot vectors are kept; conversion clamps them exactly). A spline with fit points (11) and no control points is interpolated through the fit points with the end tangents (12/13) when given, with a note (the parameterisation may differ slightly from the writing program's). |
| `POINT` | `Drawing::points`. |
| `INSERT` | The block's shapes under `T(insertion) · R(rotation) · S(sx, sy) · T(−base point)` (non-uniform and negative scales allowed: they are exact), `MINSERT` rows/columns, nested blocks recursively; entities on layer `0` take the INSERT's layer, colour `BYBLOCK` the INSERT's colour; `ATTRIB` treated as text. |
| `HATCH` | Skipped with a count by default (boundaries usually duplicate drawn geometry); option "Import hatch boundaries" reads the boundary paths (polyline paths with bulges, edge paths of lines, arcs, ellipses, splines). When the file has nothing but hatches, the dialog says so and turns the option on. |
| `SOLID`, `TRACE` | Closed 3- or 4-sided outline (option, default on), with a note. |
| `TEXT`, `MTEXT`, `ATTRIB` | Note with content, or (option) sketch text (D7). SHX fonts are not available; a fallback is named in the note. |
| `DIMENSION` | Skipped with a note; option "Import dimension graphics" expands its anonymous `*D` block. |
| `LEADER`, `MLEADER`, `TOLERANCE`, `IMAGE`, `WIPEOUT`, `VIEWPORT`, `3DFACE`, `MESH`, `3DSOLID`, `REGION`, `BODY`, `SURFACE` | Skipped with a note naming the type and count (3DSOLID, REGION and BODY carry proprietary solid-modeller data: the note says "explode in the source program"). |
| Unknown entities | Skipped with a note naming the type. |

**Coordinate systems**

- OCS entities (CIRCLE, ARC, LWPOLYLINE, 2D POLYLINE, INSERT, TEXT, SOLID,
  HATCH) with extrusion `(0, 0, 1)` are taken as is; with `(0, 0, −1)`
  (common from mirrored geometry in other CAD programs and from some CAM
  software) the arbitrary-axis algorithm reduces to `x ↦ −x`, so arcs come
  out mirrored as the writing program shows them. Any other extrusion
  direction is 3D and skipped with a note (3D geometry is ignored, 2.5).
- Constant non-zero Z/elevation is dropped with one note; WCS entities with
  varying Z are projected only if planar in a Z plane, else skipped.

### 6.3 Exporter notes

What the readers must cope with, per producer. Statements about exporters
are provisional; confirm them with test files from each program (decision
D13 asks for a corpus).

| Producer | Typical file | Reader handling |
|----------|-------------|-----------------|
| Inkscape 1.x | SVG with `width="…mm"` and a viewBox in mm (Declared); layers as `inkscape:groupmode="layer"`; `sodipodi:type="arc"` circles still carry a `d`; text as `<text>` unless converted | Units declared; layers read; `d` used |
| Inkscape 0.92 and earlier | 90 px/in user units | Shown as Declared when width has units; else Assumed 96 with "Inkscape 0.9x: 90 px/in" in the DPI list |
| Inkscape DXF (R14 / R12 exporters) | R14 export of LWPOLYLINE can produce SPLINEs | Splines read exactly; Simplified mode can refit |
| Adobe Illustrator | `<!-- Generator: Adobe Illustrator ... -->`; user units at 72 per inch, often `width`/`height` in px or absent ("Responsive" export); styles as `.st0` classes; stroke and fill sometimes as two paths; 3-decimal precision leaves gaps | Hint: Assumed 72 px/in when the generator comment says Illustrator (shown, changeable); classes resolved; duplicates removed; healing closes rounding gaps |
| CorelDRAW | SVG with mm/in width and viewBox in its own units; strokes "with no thickness" | Units declared; stroke-only shapes listed under "stroke" filter |
| Affinity Designer/Photo | SVG at the document DPI (default 72) unless exported at 96; `serif:id` layer names; DXF export may contain only HATCH entities | DPI list includes 72; layer names from `serif:id`; hatch-only DXF offer (6.2) |
| Figma | SVG in px at 1×, no absolute units, clip paths on frames, strokes for icons (to verify) | Assumed 96 px/in; clip ignored with note; stroke filter |
| Open-source 2D CAD programs | DXF R12/R2000+ with `$INSUNITS`; some can explode text and hatches on export | Units declared |
| Full-featured 2D/3D CAD programs | Blocks, nested INSERTs, OCS mirrored entities, MTEXT, dimensions, paper-space layouts, REGIONs with proprietary solid-modeller data | Full block expansion, OCS, notes for the rest |
| Drawing exports of mechanical CAD programs | DXF with SPLINE and ELLIPSE entities, units set (to verify) | Exact splines and ellipses |
| Sketch DXF exports of parametric modellers | R14 (AC1014); degree-5 control-vertex splines; units issues (cm vs mm) reported both ways | Exact degree-5 splines (DeuteriumCAD's spline supports the degree, decision D16); units from header |
| Laser/CNC software (laser cutters, CNC routers, plasma tables) | Many short LINEs or LWPOLYLINEs instead of arcs; R12 files; unitless files | Healing chains segments into contours; Simplified mode turns runs of lines into arcs and splines; the unitless prompt |

## 7. Units, scale and placement

### 7.1 One transform

The placed geometry is the drawing under one exact affine map:

```
M = T(move) · R(angle) · K(skew_x, skew_y) · S(sx · flip_h, sy · flip_v) · T(−anchor) · U(units)
```

- `U` scales drawing units to mm (`Units::mm_per_unit`, or the user's
  choice). `anchor` is a point in mm of the unplaced drawing (see 7.3).
  The order is fixed so each control in the dialog means one thing
  regardless of the others: scale and skew happen about the anchor, rotation
  after them, move last.
- `M` is passed to `Drawing::transformed` (exact). The command accepts the
  components or a raw `matrix` (agents, scripts) (11.1).

### 7.2 Units

- **Declared** units (SVG absolute width/height with viewBox; DXF
  `$INSUNITS` ≠ 0) are used without asking and shown as "Declared:
  millimetres (from width="210mm")".
- **Assumed** units are shown with a warning colour and a choice:
  - SVG: a DPI list — 96 (CSS, Inkscape 1.x), 72
    (Illustrator, Affinity default, points), 90 (Inkscape 0.9x), 300, 600,
    custom — preselected from the generator hint; the list shows the
    resulting width × height in mm next to each choice.
  - DXF: a units list — mm, cm, m, in, ft, yd, µm, mil — preselected as
    the design's units (mm), or inches when `$MEASUREMENT` = 0 (imperial);
    each entry shows the size the drawing would have, so a 254 × 120 mm
    part is easy to tell from a 6452 × 3048 mm one.
- `$INSUNITS` codes follow the DXF reference table (1 in, 2 ft, 4 mm,
  5 cm, 6 m, 8 µin, 9 mil, 10 yd, 13 µm, 14 dm, …); unknown codes are
  Assumed with a note.

### 7.3 Placement controls

| Control | Meaning | Default |
|---------|---------|---------|
| Anchor | Which point of the drawing goes to the sketch origin before the move: **File origin**, **Centre** of the bounds, **Lower left**, **Lower centre**, or a point picked on the preview | SVG: Centre (1.2); DXF: File origin (2.2) |
| Move X / Y | Translation in mm, sketch axes (+Y up) | 0 |
| Rotate | Degrees, counter-clockwise positive | 0 |
| Scale X / Y | Factors, linked by a lock (uniform when locked) | 1 / 1, locked |
| Width / Height | Placed size of the bounds in mm; typing one sets the scale (both when locked) — "fit to width/height" | from the scale |
| Scale by reference | Pick two points on the preview (snapping to segment ends, arc centres and midpoints), type their real distance; sets a uniform scale (or only X or only Y when chosen) | — |
| Mirror | Horizontal flip (across the sketch Y axis), vertical flip | off |
| Skew X / Y | Degrees (−89…89) | 0 |

- Sign conventions follow the sketch (+Y up, counter-clockwise rotation)
  for both formats, never +Y below and clockwise for SVG alone — decision
  D1.
- The manipulator on the preview: move arrows and a free-move centre, a
  rotation ring, corner handles for uniform scale, edge-midpoint handles for
  one-axis stretch, and (with Alt, decision D14) skew along an edge; every
  drag writes the fields, every field moves the manipulator.
- Very large coordinates (survey DXFs at 10⁶ mm) are placed through the
  anchor, so the sketch geometry sits near the origin and keeps precision;
  the bounds readout shows the original coordinates.

### 7.4 Readouts

The dialog always shows the placed bounds (width × height in mm), the
units source, and, with **Scale by reference**, the measured distance before
and after.

## 8. Healing and diagnostics

Healing runs on the placed segments (tolerances in mm). It is the same for
SVG and DXF.

### 8.1 Tolerance

- **Join tolerance** `t` (mm): default 0.01 mm, but never more than a quarter
  of the shortest segment that is not degenerate (so tiny features of the
  worst case, radii down to 0.01 drawing units, are not collapsed), and never
  below `Tolerance::linear` (1e-6 mm). The dialog shows `t` and the largest
  gap it closed (D5).
- **Suspicious distance** `g = max(20 t, 0.5 % of the bounds' diagonal)`:
  open ends closer than `g` to another free end are reported as **gaps**
  (with the distance); farther ones as plain **open ends**.

### 8.2 Steps (in order)

1. **Degenerate pieces** — lines shorter than `t`, arcs with a radius or
   sweep length below `t`, Béziers and NURBS whose control polygon is shorter
   than `t` — are removed and counted. Their end points are merged so the
   contour stays connected.
2. **End snapping** — all segment ends go into a spatial hash with cell size
   `t`; ends within `t` of each other are clustered (union-find,
   deterministic order by contour and segment index) and moved to one point
   per cluster. The representative is the end of the earliest segment in
   file order (so exact joints written by the file stay exact; other ends
   move by at most `t`). Ends of the same contour that meet close it.
3. **Chaining** — open contours whose ends now coincide are joined into
   longer contours across shapes of the same layer (option "Join across
   shapes", default on), so laser-cutter DXFs made of loose LINEs become
   contours.
4. **Duplicates** — segments with the same geometry (same kind and control
   data within `t`, in either direction; or, for different kinds, five
   sample points within `t` of the other curve) are removed, keeping the
   first. Whole duplicate contours (fill and stroke copies) are counted as
   one item each.
5. **Overlaps** — partial overlaps that are not duplicates (collinear lines
   sharing a stretch, arcs on the same circle with overlapping sweeps) are
   reported with the overlap's extent; option "Merge overlaps" replaces them
   by their union for lines and arcs.
6. **Intersections** — candidate pairs from a bounding-box grid; true
   crossings (not at shared joints) are reported: inside one contour as
   **self-intersections**, between contours of one filled shape as
   **crossings** (warning), between different shapes as **overlapping
   shapes** (information: normal in layered artwork, decision D9).
7. **Open contours** — every contour that is still open after 2–3 gives two
   open ends, each either a gap (with the other end and the distance) or an
   open end.

Healing never moves a point by more than `t`, never deletes a segment
longer than `t` except exact duplicates, and is deterministic regardless of
thread count (parallel stages work per grid cell and merge in a fixed
order).

### 8.3 Diagnostics

| Kind | Severity | Location | Fix offered |
|------|----------|----------|-------------|
| Gap (two free ends, distance `d`) | warning | both ends | "Close gaps up to d" (raises `t` just enough) |
| Open end | warning | the end | — (shown in the sketch as a white point) |
| Self-intersection | warning | the crossing point | — |
| Crossing contours within a filled shape | warning | the point | — |
| Overlapping shapes | info | the region's bounds | — |
| Overlap (partial) | info | the overlapping stretch | "Merge overlaps" |
| Duplicates removed | info | the first copy | (already fixed; can be turned off) |
| Degenerate pieces removed | info | each | (already fixed) |
| Skipped content (reader notes) | info | element/entity source | per note (e.g. "Import hatch boundaries") |

- Every diagnostic carries the shape's `source` (SVG id/line, DXF handle) so
  the user can find it in the original file.
- The dialog lists them grouped by kind with counts; a click zooms the
  preview to the location and blinks it; markers are drawn on the preview
  (red ring for open ends, orange bracket with the distance for gaps, a
  cross for intersections).
- A summary line: "38 shapes, 539 contours closed, 2 open (1 gap of
  0.004 mm), 12 duplicates removed".
- After OK, the remaining open ends stay visible in the sketch as white free
  end points (existing sketch display, `sketch.md` §1.9), and the import
  report stays available from the sketch (decision D4).

## 9. Conversion to sketch entities

### 9.1 Exact mode (default)

| Placed segment | Sketch entity (`cad_sketch::Entity`) | Notes |
|----------------|--------------------------------------|-------|
| `Line` | `Line` | |
| `Arc`, `rx = ry` (relative 1e-9), full | `Circle` | centre point + radius |
| `Arc`, `rx = ry`, partial | `Arc` | sketch arcs run counter-clockwise: a clockwise sweep is made by swapping the end points |
| `Arc`, `rx ≠ ry`, full | `Ellipse` | centre, major point at `c + R(rot)·(rx, 0)` (the larger axis), `minor` |
| `Arc`, `rx ≠ ry`, partial | `Conic` pieces | split into `n = ceil(|sweep| / 90°)` equal pieces; each piece of parameter sweep `θ` has `apex = c + A·(cos t_m, sin t_m) / cos(θ/2)` (`A = R(rot)·diag(rx, ry)`, `t_m` the middle parameter) and `rho = w / (1 + w)` with `w = cos(θ/2)`; exact (affine image of a circular arc) |
| `Quad` | control point `Spline`, degree 2, 3 points | exact; or a `Conic` with `rho = 0.5` (decision D2); a degenerate (collinear) quad becomes a `Line` |
| `Cubic` | control point `Spline`, degree 3, 4 points | exact (a clamped uniform degree-3 B-spline on 4 points is the Bézier); a degenerate cubic becomes a `Line` |
| `Nurbs`, non-rational | control point `Spline` of the same degree with `knots: Some(..)` when not clamped uniform | unclamped/periodic knot vectors clamped exactly by knot insertion; closed flag kept |
| `Nurbs`, rational | `Arc`/`Conic`/`Ellipse` when it is a conic (degree 2, equal end weights), else a non-rational control point spline fitted within `Tolerance` × 10 with a note (D16) | |
| loose point | `Point` | |

- **Shared joints, no coincident constraints.** Segment ends that healing
  merged are one `Point` entity used by every curve that meets there; a
  closed contour's last segment ends on its first point. There are no
  coincident constraints, tangency constraints or dimensions.
- Points of a spline's control polygon that are not ends are the spline's
  own points (as in `sketch.spline`), not shared.
- Entity order follows file order (shape, contour, segment), so ids are
  deterministic.

### 9.2 Options

- **As construction** — all imported curves are construction geometry.
- **Fix imported geometry** — the imported geometry cannot move (opt-in;
  D3: per-point `Fix` constraints or a locked flag).
- **Into**: the active sketch, a new sketch on a picked plane, or one new
  sketch per selected layer named after the layer (**Single Sketch** /
  **One Sketch per Layer**).
- Imported geometry never snaps to or merges with existing sketch geometry
  (no inference); a later option may connect ends within `t` of existing
  points (D12).

### 9.3 Simplified mode

For files made of thousands of tiny pieces (flattened exports, laser/CNC
DXFs) or for a lighter sketch:

- Tolerance `s` (mm, default 0.01 mm): every simplified curve stays within
  `s` of the healed original (Hausdorff distance, checked by sampling).
- Runs of collinear lines merge into one line; runs of lines and arcs that
  follow a circle become one arc (fit, then check); remaining smooth runs
  (tangent-continuous within 1°) become one control point spline fitted by
  least squares with as few control points as meet `s`; corners (tangent
  break > 1°) are kept as joints.
- Exact circles, ellipses and arcs from the file are never refitted.
- The dialog shows the entity count before → after and the largest
  deviation.

### 9.4 Commit

- All entities are appended in one batch (no per-entity solve, no per-entity
  undo snapshot) and the sketch is solved once; the command is one undo step
  (`Document::collapse_undo`; AGENTS.md).
- New sketches (Into: new / per layer) are created by the same command, in
  the same undo step.
- The sketch keeps an **import record** (file name, format, options, matrix,
  counts, the diagnostics) for the report and a possible re-import (D4); the
  geometry itself is ordinary sketch geometry with no link to the file.

## 10. Performance: solver, profiles, display

### 10.1 Solver: only constrained geometry costs

The current solver (`cad_sketch::solver`) builds one dense system over every
point and radius of the sketch. With 20,000+ imported entities that is
hopeless. The import design requires:

- **Partition by constraint graph.** Variables that no constraint (or
  dimension, or drag) touches are constants and stay out of the system.
  The rest is split into connected components of the constraint graph, each
  solved on its own (in parallel with rayon, results merged in a fixed
  order, so results do not depend on thread count).
- **DOF without SVD for free geometry.** Free entities contribute their
  variable count (2 per point, 1 per radius/minor) to the degrees of
  freedom and are all "under-constrained" for colouring, computed by
  counting.
- **Drags.** Dragging a free imported point moves that point (and the
  curves that use it) without a solve; dragging constrained geometry solves
  only its component.
- Results for sketches without imported geometry must be identical to
  today's solver (a regression test runs the existing solver tests).

### 10.2 Profiles

- `extract_profiles` must find intersection candidates through a spatial
  grid (cad-math spatial hashing) instead of all pairs, and cache the
  arrangement per sketch revision, so 539 non-crossing loops cost about as
  much as their segments.
- Show Profile stays a palette toggle; it is not needed for speed.

### 10.3 Display and picking

- Each entity's tessellation is cached and invalidated only when the entity
  changes; all sketch curves go into one batched line buffer.
- Hover, picking, window selection and snapping query a spatial grid of the
  entities' boxes, not a linear scan; inference candidates are limited to
  the cells near the cursor.

### 10.4 The preview

- The `Drawing` is flattened once (in file units, chordal tolerance chosen
  for the screen) and drawn with the placement matrix; changing placement
  only changes the matrix.
- Reading, healing and converting run on a worker thread with `Progress`
  callbacks; the dialog shows a progress bar and **Cancel**, and the UI keeps
  repainting. Cancel during read or heal discards the work; cancel never
  leaves a partial import in the document.

### 10.5 Targets

Measured in a release build on a 2020-era desktop (4–6 cores, e.g. Ryzen 5
3600 / Core i5-10400) with the worst-case illustration of 5.1:

| Step | Target |
|------|--------|
| Read SVG → `Drawing` | ≤ 0.3 s |
| Heal + diagnose | ≤ 0.5 s |
| Convert + commit (incl. the one solve and profile extraction) | ≤ 1.0 s |
| Whole import, file chosen → geometry in the sketch | ≤ 2 s |
| Preview update after a placement change | ≤ 50 ms |
| Re-heal after a scale or tolerance change | ≤ 300 ms |
| Sketch frame (pan, hover) after the import, CPU side | ≤ 16 ms |
| Draw a line and dimension it in the same sketch (solve) | ≤ 10 ms |
| Profile recomputation after one edit | ≤ 200 ms |
| Undo / redo of the import | ≤ 0.5 s |
| Save and reopen the `.cadt` | ≤ 1 s each |

A progress dialog appears only when a step takes more than 0.3 s.
Above 100,000 resulting entities the dialog recommends Simplified mode
before OK (it does not refuse; D15).

## 11. Commands and GUI

### 11.1 Commands

**`sketch.import_drawing`** — imports an SVG or DXF into a sketch; one undo
step. Parameters (all optional except the source):

| Parameter | Type | Meaning |
|-----------|------|---------|
| `path` / `data` | string | File path, or the file content (`data`, with `format`; base64 for binary DXF) for agents and the browser build |
| `format` | `svg` \| `dxf` | Default from the extension or content sniffing |
| `sketch` | id | Target sketch (default: the active sketch) |
| `plane` | ref | Create a new sketch on this plane/face instead |
| `mode` | `single` \| `per_layer` | Insert Mode (2.3) |
| `layers` | string list | Layers to import (default: all visible) |
| `include` | object | `hidden`, `fills`, `strokes`, `text` (`skip` \| `sketch_text`), `hatches`, `dimensions`, `paper_space`, `solids` |
| `units` | string or number | `file`, a unit name (`mm`, `in`, …) or mm per drawing unit |
| `dpi` | number | For unit-less SVG |
| `anchor` | `origin` \| `center` \| `lower_left` \| `lower_center` \| vec2 | 7.3 |
| `move`, `rotate`, `scale`, `skew`, `mirror` | vec2 (mm), degrees, number or vec2, vec2 (degrees), `{h, v}` | 7.3 |
| `width` / `height` | expr (mm) | Fit to size (with `scale` unlocked when both are given) |
| `reference` | `{a, b, distance}` | Points in drawing units and their real distance |
| `matrix` | 6 numbers | Raw placement after units (overrides the components) |
| `heal` | object | `tolerance`, `join_across_shapes`, `remove_duplicates`, `merge_overlaps` |
| `convert` | object | `mode` (`exact` \| `simplified`), `tolerance`, `construction`, `fix` |

Returns: the sketch ids, entity counts by kind, counts of closed and open
contours, profiles, the diagnostics (counts by kind and the first 100 with
locations and sources), the reader notes, the placed bounds, the units used
and their source, and step timings.

**`sketch.inspect_drawing`** — the same inputs, no change to the document (no
undo entry): returns format, units (declared/assumed and the reason),
bounds in drawing units and placed mm, layers with entity counts and
visibility, shape and segment counts by kind, the notes, the healing
diagnostics, and the entity count exact and simplified would produce. Agents
use it to choose options before importing.

- Both are `sketch.*` commands with the contexts `Model` and `Sketch`, so the
  spacebar search, the GUI and the MCP server get them (AGENTS.md).
- Lengths accept expressions with units (`"2 in"`); angles are degrees at
  the boundary.

### 11.2 GUI

The entry points are those of 1.1 and 2.1.

1. **INSERT > Insert SVG** and **INSERT > Insert DXF** in the Design Insert
   panel and in the Sketch tab's INSERT panel (new panel), plus spacebar
   search. Each opens the file chooser (native only when
   `allow_native_dialogs`; headless builds report in the status bar).
2. With no active sketch, the user picks a plane or planar face (as Create
   Sketch); with an active sketch, the import goes there (changeable in the
   dialog).
3. Reading starts on a worker thread; a progress bar with **Cancel** shows
   when it takes longer than 0.3 s.
4. The **Insert SVG / Insert DXF** dialog (one dialog, format-specific rows
   shown or hidden):
   - **Placement**: anchor, Move X/Y, Rotate, Scale X/Y with lock, Width /
     Height, **Scale by reference** button, Mirror H/V, Skew X/Y.
   - **Units**: declared/assumed line, DPI list (SVG) or units list (DXF)
     with the resulting size per choice.
   - **Content**: layers (checkbox, colour swatch, entity count, off/frozen
     marker; All/None), **Insert Mode** (Single Sketch / One Sketch per
     Layer), filled shapes, stroke-only shapes, hidden elements, text,
     hatches, dimensions, paper space.
   - **Healing**: join tolerance, join across shapes, remove duplicates,
     merge overlaps.
   - **Result**: Exact / Simplified (+ tolerance), As construction, Fix.
   - **Diagnostics**: grouped list with counts, click to zoom, "Close gaps up
     to …" button; the summary line.
   - **OK** / **Cancel**.
5. The **preview** is drawn on the sketch plane: closed contours of filled
   shapes lightly shaded, open contours in red, diagnostic markers, layer
   colours optional; the manipulator of 7.3. The camera looks at the plane
   (as when a sketch starts) and fits the preview once.
6. **OK** runs the command (progress if long); the sketch is active with the
   imported geometry; the status bar shows the summary. **Cancel** or Esc
   leaves nothing behind.

---

## 12. DeuteriumCAD mapping

| Target behaviour (section) | DeuteriumCAD | Status |
|----------------------------|---------|--------|
| Insert SVG entry points (1.1) | model ribbon INSERT > Insert SVG, sketch ribbon (small icon under Measure: a panel of its own does not fit the default window), File menu, spacebar search, drag and drop (`cad-app/src/insert_drawing.rs`) | OK |
| Insert DXF entry points (2.1) | as Insert SVG | OK |
| Plane/face pick or active sketch (1.2, 2.2) | active sketch; in model mode a selected planar face, else a plane clicked while the dialog asks (XY until then); `sketch.import_drawing` `plane` makes the sketch in the same undo step | OK |
| SVG centred on the sketch origin (1.2) | anchor Centre default (7.3) | OK |
| DXF origin at the sketch origin, X/Y position (2.3) | anchor File origin default, Move X/Y (7.3) | OK |
| X/Y Distance, Z Angle, flips, uniform Scale, manipulator (1.3) | placement controls and manipulator (7.3), `Affine2` exact; the manipulator is the Move/Copy triad (move, turn) and corner squares (scale, `Shift` stretch); no edge-midpoint or skew handles (D14: fields only) | OK |
| Units dropdown, "no units" warning (2.3, 2.4) | declared/assumed units line, one list for both formats (mm, cm, m, in, ft, pt, px at 96/72/90 dpi) with the size per choice | OK |
| 96 px/in for SVG (1.4) | default for unit-less SVG, 72 for Illustrator files, DPI choice (7.2) | OK |
| Single Sketch / One Sketch per Layer, layer list (2.3) | `layers` (11.1) and the dialog's layer list with counts, hidden layers unchecked; One Sketch per Layer not yet | PARTIAL |
| Control Point Frame (1.3, 2.3) | imported Béziers and NURBS become control point splines, whose control points are sketch points; no dialog option to show the frame | PARTIAL |
| Imported geometry free by default, fixed on request (1.5) | not fixed by default; **Fix** option (9.2) | GAP |
| Curves as splines; arcs kept (1.5, 2.5) | exact mapping (9.1): lines, arcs, circles, ellipses, conics, control point splines | GAP |
| Hatches, text, dimensions, paper space skipped (2.5) | skipped with notes, options to include (6.2) | PARTIAL (`Note` in the model) |
| Blocks (2.5) | INSERT expansion, exact (6.2) | GAP |
| 3D ignored (2.6) | non-±Z extrusions skipped with a note (6.2) | GAP |
| Scripting interface for both imports (1.4, 2.6) | `sketch.import_drawing`, `sketch.inspect_drawing` (11.1) | OK |
| Sketch Scale uniform (3) | `sketch.scale` | OK |
| Non-uniform scale / skew of a sketch (3) | in placement (7.3); not for existing sketch geometry | GAP |
| Fix/UnFix (3) | `sketch.constrain` with Fix | OK |
| Show Profile, white open ends (3) | palette Show Profile, white free end points | OK |
| Close Sketch Gaps (3) | healing at import (8), "Close gaps up to …" in the dialog | OK |
| Sketch performance with thousands of entities (P1, P2) | solver partition, spatial profiles/picking (10) | GAP |
| Progress and cancel | the file is read and healed on a worker thread; progress bar with Cancel (always shown while reading, not only after 0.3 s); re-healing after an option change runs on the UI thread (not during a drag) | OK |

## 13. Gap list (implementation order)

1. **SVG reader** (`cad_io::drawing::svg`, 6.1) with tests per element,
   path syntax, transforms, styles, units; the worst-case fixture (D13).
2. **DXF reader** (`cad_io::drawing::dxf`, 6.2) ASCII then binary; blocks,
   OCS, splines, hatches option; a small corpus per producer.
3. **Healing and diagnostics** (8) with a spatial hash; tests for every
   diagnostic kind and the tolerance rules.
4. **Exact conversion and batch commit** (9.1, 9.4), conic split of
   elliptical arcs; volume/area checks of extruded profiles from imported
   shapes.
5. **Solver partition** (10.1) and **spatial profiles/picking** (10.2,
   10.3), guarded by the existing solver tests and the performance targets.
6. **Commands** `sketch.import_drawing`, `sketch.inspect_drawing` (11.1).
7. **GUI**: INSERT panel buttons and icons, the dialog, preview and
   manipulator, progress (11.2).
8. **Simplified mode** (9.3).
9. Text as sketch text, hatch boundaries, dimension graphics, paper space,
   merge overlaps, re-import (options).

## 14. Acceptance statements

Status of every statement: GAP (not implemented) unless noted. The GUI
(`cad-app/src/insert_drawing/tests.rs`, headless) covers ISV-02, ISV-04,
ISV-05, ISV-06, IDX-04 (dialog), IMP-01, IMP-04, IMP-10, IMP-11, IMP-12,
IMP-14, IMP-23 and IMP-24; ISV-01 and IDX-01 hold with the plane rule of
the mapping (12); ISV-03 holds for the fields and the triad and corner
grips.

### 14.1 SVG

- **ISV-01** Given a design with no active sketch, when **Insert SVG** is chosen and a file is picked, then the user is asked for a plane or planar face and the geometry goes into a new sketch on it; given an active sketch, the geometry goes into the active sketch.
- **ISV-02** Given an SVG and default placement, when the dialog opens, then the preview's bounds are centred on the sketch origin.
- **ISV-03** Given the dialog, when Move X/Y, Rotate, Mirror H/V or the uniform scale is changed by typing or by dragging the manipulator, then the preview follows within one frame and the fields follow the drag.
- **ISV-04** Given `width="100mm" height="50mm" viewBox="0 0 200 100"` and a rectangle covering the viewBox, when imported, then it is 100 × 50 mm (± 1e-9 relative) and the units line says "Declared".
- **ISV-05** Given an SVG with `width="96" height="96"` (no units) holding a 96 × 96 square, when imported with the defaults, then the square is 25.4 mm and the units line says "Assumed: 96 px/in"; choosing 72 px/in makes it 33.867 mm.
- **ISV-06** Given an SVG whose generator comment names Adobe Illustrator and that has no absolute size, then the DPI preselection is 72 px/in, shown as assumed with the reason.
- **ISV-07** Given a path with a rotated elliptical arc command (`A 30 10 25 1 0 …`), when imported exactly, then it becomes `Conic` entities (none sweeping more than 90° of parameter) whose points lie on the SVG arc within 1e-9 relative, sharing points at the joints.
- **ISV-08** Given `C`, `S`, `Q` and `T` commands, absolute and relative, then cubic pieces become degree-3 control point splines with the same 4 control points and quadratic pieces degree-2 splines with 3 (or conics, D2); `S`/`T` reflect the previous control point.
- **ISV-09** Given `<rect rx="5">`, `<circle>`, `<ellipse>`, `<line>`, `<polyline>`, `<polygon>`, then they import as 4 lines + 4 arcs, a circle, an ellipse, a line, open lines and closed lines respectively.
- **ISV-10** Given a circle inside `<g transform="scale(2,1)">`, then it imports as an `Ellipse` with semi-axes 2r and r; inside `skewX(20)`, as an ellipse matching the skewed circle within 1e-9 relative.
- **ISV-11** Given `<use href="#s" x="10">` of a `<symbol>` in `<defs>`, three times, then three instances import at their offsets and the symbol's own geometry is not imported a fourth time.
- **ISV-12** Given an Inkscape SVG with three layers, one hidden, then the dialog lists three layers, the hidden one unchecked; **One Sketch per Layer** creates two sketches named after the checked layers.
- **ISV-13** Given an SVG with `<text>`, when imported with defaults, then no text geometry is created and the notes list "n text elements skipped" with their content; with "Text: sketch text" a sketch text is created at each anchor.
- **ISV-14** Given an SVG where each outline is written twice (one filled path, one stroked copy), then each outline is imported once and diagnostics report the duplicates removed.
- **ISV-15** Given `<clipPath>`, `<mask>`, `<image>`, `<pattern>` and `<filter>` elements, then none of them produce geometry by themselves and the notes name each kind with a count.
- **ISV-16** Given an SVG styled only through `<style>` classes (`.st0{fill:none;stroke:#000}`, `.st1{display:none}`), then fill/stroke filtering and hiding follow the classes.
- **ISV-17** Given a path written as a chain of relative commands that returns to its start and ends with `z`, then the contour is closed with no open-contour diagnostic.
- **ISV-18** Given an SVG with `display:none` elements, then they are skipped by default and listed; with "hidden elements" on they import.
- **ISV-19** Given a nested `<svg x y width height viewBox>`, then its content is placed and scaled by its own viewport.
- **ISV-20** Given the SVG y-down coordinates, then a shape at the top of the SVG canvas imports above (greater sketch y than) one at the bottom.

### 14.2 DXF

- **IDX-01** Given no active sketch, when **Insert DXF** is chosen, then a plane is picked and the drawing's origin is at the sketch origin; Move X/Y offsets it (positive Y up).
- **IDX-02** Given `$INSUNITS = 1` (inches) and a LINE of length 1, then it imports as 25.4 mm and the units line says "Declared: inches".
- **IDX-03** Given a DXF without `$INSUNITS` (or 0), then the dialog shows "This file has no units" with a units list (default mm, the design's units) that shows the resulting size per choice; with `$MEASUREMENT = 0` the default is inches.
- **IDX-04** Given layers A, B (off) and C (frozen), then the dialog lists all three with entity counts, A checked, B and C unchecked and marked; only checked layers import.
- **IDX-05** Given three layers with geometry and **One Sketch per Layer**, then three sketches named after the layers are created in one undo step; with **Single Sketch** and an active sketch, everything goes into the active sketch.
- **IDX-06** Given an LWPOLYLINE with bulges and the closed flag, then it imports as lines and circular arcs that share their joint points and close.
- **IDX-07** Given an ARC with extrusion (0, 0, −1), then it imports mirrored in x, where the writing program shows it.
- **IDX-08** Given an ELLIPSE (full and partial), then the full one is an `Ellipse` and the partial one `Conic` pieces, exact within 1e-9 relative.
- **IDX-09** Given a non-rational SPLINE (degree 3 and degree 5) with non-uniform knots, then it is a control point spline with the same degree, control points and knots; a rational spline that is a circular arc imports as an `Arc`; a fit-point-only spline imports through its fit points with a note.
- **IDX-10** Given an INSERT with scale (2, −1), rotation 30°, inside another INSERT, and a MINSERT 2 × 3, then every instance is placed exactly; entities on layer `0` inside the block take the INSERT's layer; a block that inserts itself is reported once and not expanded further.
- **IDX-11** Given a DXF whose only entities are HATCHes, then the dialog says the file contains only hatches and turns on "Import hatch boundaries", and the boundaries import as closed contours. Given hatches next to drawn geometry, they are skipped by default with a count.
- **IDX-12** Given TEXT, MTEXT, DIMENSION, LEADER, IMAGE, 3DFACE and REGION entities, then none creates geometry by default and the notes list each type with its count.
- **IDX-13** Given a DXF whose geometry is only in paper space, then the dialog offers to import the paper-space content; with model-space geometry present, paper space is skipped with a note.
- **IDX-14** Given the same drawing saved as R12 (POLYLINE/VERTEX), R2000, R2018 ASCII and binary DXF, then all four import to the same geometry.
- **IDX-15** Given a laser-cutter DXF of 5,000 loose LINEs whose ends meet within 1e-4 mm, then healing chains them into closed contours and every outline is a closed profile.
- **IDX-16** Given POINT entities, then sketch points are created at their positions.
- **IDX-17** Given a DXF written by a sketch DXF export (DeuteriumCAD's own or another parametric modeller's) with degree-5 splines in R14, then it imports with the same splines.

### 14.3 Shared

- **IMP-01** Given an import, when Ctrl+Z is pressed once, then every imported entity and every sketch the import created disappear; Ctrl+Y restores them.
- **IMP-02** Given an exact import, then no constraints or dimensions are added; every healed joint is one point entity used by the curves meeting there; `sketch.info` reports the same constraint count as before.
- **IMP-03** Given **Fix imported geometry**, then dragging an imported point does not move it and the geometry is shown fixed.
- **IMP-04** Given two lines whose ends are 0.004 mm apart, when imported with join tolerance 0.01 mm, then they share a point; with 0.001 mm the diagnostics list a gap of 0.004 mm at that place and "Close gaps up to 0.004 mm" closes it.
- **IMP-05** Given zero-length lines and exact duplicate segments, then they are removed and counted, and no remaining point moved more than the tolerance.
- **IMP-06** Given an open contour, then the diagnostics list its two ends with locations and the source element/handle; clicking the item zooms the preview there; after OK the ends show as white free points.
- **IMP-07** Given a figure-eight contour and two crossing contours of one filled shape, then a self-intersection and a crossing are reported at the crossing points.
- **IMP-08** Given the worst-case illustration (5.1), when imported with the defaults, then every one of the 539 closed sub-paths is closed after healing and extrusion can pick each region they bound.
- **IMP-09** Given placement with scale (2, 0.5), skew X 15°, rotation 30° and a horizontal mirror, then every imported curve's sampled points equal `M` applied to the file's points within 1e-9 relative; circles become ellipses; mirrored arcs keep their extent.
- **IMP-10** Given a drawing 80 × 40 mm, when Width is set to 120 with the lock on, then it is 120 × 60 mm; with the lock off and Height 50, 120 × 50 mm.
- **IMP-11** Given **Scale by reference** with two picked vertices 37.2 mm apart in the preview and a typed distance of 50 mm, then after import those vertices are 50 mm apart (± 1e-9 relative).
- **IMP-12** Given a change of DPI or units, then the preview and the size readout update immediately and no re-read happens.
- **IMP-13** Given Simplified mode with tolerance 0.01 mm on a DXF of 2,000 short lines approximating circles and a spline, then the result has fewer entities (reported before → after), circles come out as arcs or circles, and no point of the result is farther than 0.01 mm from the healed original.
- **IMP-14** Given a large file, when reading or converting takes longer than 0.3 s, then a progress bar with Cancel shows; Cancel returns to the document unchanged with no undo entry.
- **IMP-15** Given a file with unsupported content, then nothing is dropped silently: every skipped element or entity is counted in a note naming it.
- **IMP-16** Given the worst-case illustration on the reference desktop in a release build, then read ≤ 0.3 s, heal ≤ 0.5 s, convert and commit ≤ 1 s, total ≤ 2 s.
- **IMP-17** Given that sketch after the import, then a frame of pan/hover costs ≤ 16 ms on the CPU, drawing and dimensioning a new line solves in ≤ 10 ms, dragging a free imported point updates in one frame, and profiles recompute in ≤ 200 ms after one edit.
- **IMP-18** Given a sketch with 10,000 free imported curves and one dimensioned rectangle, then solving costs no more than twice what the rectangle alone costs, and the reported DOF equals the rectangle's plus the free geometry's variable count.
- **IMP-19** Given `sketch.inspect_drawing` on a file, then it returns units with their source, bounds, layers, counts and diagnostics, and the document revision and undo stack are unchanged.
- **IMP-20** Given `sketch.import_drawing` with `data` (file content) instead of `path`, then the import is the same; `cad-io` keeps building for `wasm32-unknown-unknown`.
- **IMP-21** Given the same file and options on 1 and on 8 threads, then the entities, their ids and coordinates are identical.
- **IMP-22** Given malformed input (truncated file, NaN/inf coordinates, 10⁶-deep nesting, `<use>` or block cycles, a 1 GB number string), then the reader returns an error or notes and never panics or hangs (fuzzed).
- **IMP-23** Given the spacebar search in the design and in a sketch, then Insert SVG and Insert DXF are listed (AGENTS.md).
- **IMP-24** Given a headless app (`allow_native_dialogs == false`), when Insert SVG is chosen, then no native dialog opens and the status bar reports it; the dialog can be driven with a file given by the test (AGENTS.md).
- **IMP-25** Given an active sketch with constrained, dimensioned geometry, when a drawing is imported into it, then the existing geometry and its constraints are unchanged and no imported point is merged with an existing one.
- **IMP-26** Given a document with the worst-case import, when saved and reopened, then the sketch is identical and each step takes ≤ 1 s.
- **IMP-27** Given the open dialog on the worst-case file, then a placement change redraws the preview in ≤ 50 ms and a scale or tolerance change re-heals and updates diagnostics in ≤ 300 ms.
- **IMP-28** Given a DXF with coordinates around (2,500,000, 1,200,000) mm, when imported with anchor Lower left, then the geometry sits at the origin and joints within 1e-6 mm in the file stay joined.
- **IMP-29** Given **As construction**, then every imported curve is construction geometry and no profile is formed from it.
- **IMP-30** Given an import, then the sketch keeps an import report (file, options, counts, diagnostics) that can be shown again after OK (D4).

## 15. Decisions for the implementers

- **D1 Sign conventions.** Separate conventions for SVG (+Y below,
  clockwise angles) and DXF (+Y above) would disagree. Proposal: one
  convention for both, the sketch's (+Y up, counter-clockwise). Confirm.
- **D2 Quadratic Béziers.** Degree-2 control point spline (what users expect
  to edit as a "Bézier") or a `Conic` with `rho = 0.5` (exact too, the apex
  is the middle control point, fewer variables). Proposal: spline.
- **D3 Fix.** Thousands of `Fix` constraints are many equations for a solver
  that would otherwise skip the geometry; a per-entity "locked" flag in
  `EntityMeta` that the solver treats as constants is cheaper. Proposal:
  locked flag, shown and toggled like Fix.
- **D4 Import record.** Keep file name, options, matrix and diagnostics with
  the sketch (for the report and a later "re-import / replace")? Proposal:
  keep the record, no live link.
- **D5 Default join tolerance.** 0.01 mm capped at a quarter of the shortest
  segment (8.1) — check against the worst case and the corpus.
- **D6 DWG.** No pure-Rust DWG reader exists; DWG stays out of scope (the
  checklist line "DWG / DXF import" remains partly open).
- **D7 Text.** Skip with notes (default) or sketch text; font matching by
  family name, SHX fonts unavailable. Proposal: notes first, sketch text as
  an option later.
- **D8 Strokes.** Import the stroke's centre line (1.5) or outline it by
  half the stroke width (offset curves, end caps, joins)?
  Proposal: centre line now; "outline strokes" later.
- **D9 Overlapping filled shapes.** Layered colour traces stack shapes that
  overlap; the sketch then has many small regions. Options: import as is
  (proposal), import only the union outline (needs curve booleans), or one
  sketch per colour/layer.
- **D10 Dependencies.** An XML parser (`roxmltree` or `quick-xml`, pure Rust,
  no unsafe in our crate) and, for `.svgz`, a pure-Rust inflater
  (`miniz_oxide`). Check they build for wasm32.
- **D11 Solver partition.** The change in 10.1 touches every sketch; keep
  results bit-identical where possible and run the full solver test suite.
- **D12 Connecting to existing geometry.** Should an import into a sketch
  join imported ends to existing points within the tolerance? Proposal: not
  by default.
- **D13 Test corpus.** The worst-case illustration: commit the user's file
  (licence/privacy?) or a synthetic generator with the same statistics (38
  shapes, 539 closed contours, ~11,000 segments with 3,916 rotated
  elliptical arcs down to radius 0.01, 2,656 quads, 1,650 cubics). Plus
  small files from each exporter in 6.3.
- **D14 Skew handles.** Whether the manipulator offers skew at all (fields
  only is simpler).
- **D15 Entity limit.** Warn above 100,000 entities (proposal) or refuse?
- **D16 Spline degree and rational splines.** DeuteriumCAD's control point
  spline needs degrees 2–5 and non-uniform knots (it has `knots`); rational
  NURBS that are not conics need either rational sketch splines or a fit
  within tolerance (proposal: fit, with a note).
