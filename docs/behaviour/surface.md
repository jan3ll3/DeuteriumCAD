# Behaviour specification: surface modelling (SURFACE tab)

How the SURFACE tab creates and edits surface bodies, and how DeuteriumCAD maps
it. Tab layout and menu order: `design-workspace.md` §3.

Statements marked (to verify) are provisional: settle them before a test
pins them down.

## 1. Surface bodies

- A surface body is a set of faces with no volume: open edges are used by
  one face only. The browser lists surface bodies under Bodies with their
  own icon.
- Surfaces are drawn two-sided; the back side has a different tint.
- Surface features sit in the timeline like solid ones and regenerate with
  their inputs.
- A set of surfaces stitched with no open edges becomes a solid.

## 2. CREATE

- **Extrude** (surface): profiles may be open or closed sketch curves
  (chain selection), extruded without caps; extents one side, two sides,
  symmetric; taper.
- **Revolve** (surface): sketch curves about an axis; full or angle.
- **Loft**: two or more sections (sketch curves, edges, points) in order,
  with rails or a centerline, end conditions (free, direction, tangent,
  smooth). Sections must all be open or all closed.
- **Patch**: a surface filling a closed boundary of sketch curves or edges;
  with edge continuity (connected, tangent, curvature) and interior rails.
  A planar boundary gives a planar face.
- **Offset**: a new surface from faces at a distance along their normals
  (flip direction); tangent chain selection; with "New Offset Body".
- **Ruled**: a strip from edges at a distance along the normal, tangent or
  a direction.
- **Thicken**: surface faces to a solid, thickness one side or symmetric,
  operation new body / join.

## 3. MODIFY

- **Trim**: cut surfaces with a curve, plane or surface and pick the pieces
  to remove.
- **Extend**: lengthen a surface past selected edges (natural, tangent,
  perpendicular).
- **Stitch**: join surfaces whose edges meet within a tolerance; a closed
  result becomes a solid ("Stitch" option).
- **Unstitch**: break faces of a body (or selected faces) into separate
  surface bodies.
- **Reverse Normal**: flip the normals of surface bodies (surfaces only).
- Untrim, Replace Face, Split Face/Body work on surfaces too.

## 3a. Selections, dialogs and the tab

- Every SURFACE tool opens a command dialog; the selection made before the
  tool fills its first input, and OK commits one timeline feature that
  Undo removes in one step (every command is one undo step). Cancel leaves
  the model as it was.
- A selection set holds an object once: picking a body again deselects it,
  so a body cannot be stitched to itself or thickened twice.
- Patch and Fill take the edges of a boundary in any direction: the loop
  is closed by connectivity, not by how each curve was drawn
  (to verify).
- Untrim works on the faces (or loops) selected; its type picks all trims,
  inner loops or edges. DeuteriumCAD drops inner loops only.
- The browser shows surface bodies under Bodies with a surface icon,
  different from the solid one.
- Unstitch takes several bodies (and faces) in one selection;
  DeuteriumCAD takes several bodies, one Unstitch feature each, in one undo
  step.
- Fillet and Chamfer round edges between faces; an open (boundary) edge
  of a surface has one face and nothing to round (to verify). Press
  Pull and Offset Face could offset a surface's face; DeuteriumCAD moves faces
  of solids only and refuses a surface's faces with
  the reason (SURFACE > Offset or Thicken instead). The refusals are the
  commands' own, so agents (MCP) and the desktop see the same, and no
  failed feature is left.
- Starting another command while a command dialog is open ends the open
  command, keeping what it made when its inputs are valid (to verify).
  DeuteriumCAD confirms the open feature dialog first (as OK: the feature and
  its edits one undo step), then starts the new tool.
- On the SURFACE tab, Delete with faces selected removes them without
  healing: each face is unstitched from its neighbours and deleted, the rest
  of the body stays one body, and a solid loses its volume and becomes a
  surface body; a timeline feature, one undo step. Faces of a surface body
  are deleted this way on any tab. The Delete key doing this on the tab is
  to verify (`solid-modify-construct.md` 7.7).
- The tab's pinned tools and menus: `design-workspace.md` §3.

## 4. DeuteriumCAD mapping

Every operation is a `FeatureKind::Surface(SurfaceFeature)` timeline
feature (`cad-doc`), computed by `cad_model::surface`
(`extrude_surface`, `revolve_surface` with the solid builders), exposed as
`surface.*` commands (`cad-api/src/commands/surface.rs`) and opened from
the SURFACE tab with a feature dialog (`cad-app/src/dialogs.rs`).

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| Surface bodies (1) | open shells; `Body::is_sheet`; `body.info` `body_type: surface`; drawn two-sided; the browser row shows a surface icon | PARTIAL (no back-face tint) |
| Extrude (2) | `surface.extrude`: sketch curves (default: the curves selected in the sketch, else every non-construction curve) chained head to tail, a body per chain; normal / reverse / symmetric | OK (no taper, no extents to objects) |
| Revolve (2) | `surface.revolve`: axis from the sketch's only centerline, else its Y axis | OK |
| Loft (2) | `surface.loft` / `model.loft` (solid): sections are sketches in order; equal curve counts give a face per curve (flat between lines), others one smooth face; two sections ruled, more interpolated | PARTIAL (no rails, centerline, edge or point sections, end conditions) |
| Patch (2) | `surface.patch`: planar closed profiles (holes stay open) | PARTIAL (no edge boundaries, no continuity) |
| Offset (2) | `surface.offset`: new body; analytic faces offset exactly, B-spline faces fitted; smooth neighbours stay joined, sharp edges separate | OK |
| Thicken (2) | `surface.thicken`: one side (negative flips) or symmetric; the surface is consumed; closed tubes (lofted or swept from closed curves) thicken across their seam | PARTIAL (faces must meet smoothly; no join) |
| Stitch (3) | `surface.stitch`: into the first body, tolerance (default 0.01 mm), faces turned to agree, closed → solid; a body named twice counts once (Stitch, Thicken and Reverse Normal alike) | OK |
| Unstitch (3) | `surface.unstitch`: every face of each body (`body`, `bodies` or the selected bodies) a body of its own; one feature per body, one undo step | OK (whole bodies only, not selected faces) |
| Reverse Normal (3) | `surface.reverse_normal` | OK |
| Sweep (2) | `surface.sweep` / `model.sweep` (solid): profile sketch then path sketch selected; perpendicular or parallel orientation, twist, end scale | PARTIAL (no guide rails, edge paths, sharp corners) |
| Ruled (2) | `surface.ruled`: a strip per selected edge, `distance` along the face normal, along the face away from it (tangent) or along a direction (axis, straight edge, plane normal); strips that meet are stitched; a new body (`FeatureKind::SurfaceEdit`) | OK (no angle, no alternate side per edge) |
| Trim (3) | `surface.trim`: a plane / planar face (picked after the tool starts) or a solid body cuts the sheet; the side the plane's normal points to (or inside the solid) stays, Keep Other Side flips | PARTIAL (no curve or surface tools; sides chosen by flag, not by clicking pieces) |
| Extend (3) | `surface.extend`: open (boundary) edges of a sheet, `distance`, tangent (along the face) or perpendicular; the strip is stitched on | PARTIAL (no natural extension of curved faces: the strip is ruled) |
| Untrim (3) | `surface.untrim`: inner loops of open edges dropped from `faces`, else from every face of `body`, else from the selected faces, else from the selected surface body; on the tab, the selected faces of the sheet, else the whole sheet | PARTIAL (outer trims are kept) |
| Fill (2) | `surface.fill`: every flat closed loop of open edges gets a planar face, stitched on; a closed result is a solid; the loop's curves may run either way | PARTIAL (planar openings only; no tangent or curvature continuity) |
| Delete on the SURFACE tab (3a) | `edit.delete` with `surface` (the tab sets it), and for faces of surface bodies on any tab: `surface.delete_face`, a Delete Face feature per body (`SurfaceEditKind::DeleteFaces`, `cad_model::delete_faces`) | OK |

## 5. Acceptance statements

- **SF-01** Extruding an open polyline of two lines (10 and 5 mm) by 4 mm
  gives a surface body of two faces and area 60 mm².
- **SF-02** A surface loft between two coaxial circles (r 5 and 3, 10 apart)
  capped as a solid has the frustum's volume within 1e-3.
- **SF-03** A square to a square loft gives four flat faces.
- **SF-04** Thicken of a 10 × 6 patch by 2 gives a 120 mm³ box; symmetric
  puts half on each side.
- **SF-05** Unstitching a box gives six surface bodies; stitching them
  (one flipped) gives the box back as a solid.
- **SF-06** Offset of a box's faces gives six separate faces (sharp edges
  separate); offset of a half cylinder changes its radius by the distance.
- **SF-07** Reverse Normal refuses solids; offset after it goes the other
  way.
- **SF-08** On the SURFACE tab, Extrude with a sketch of open lines selected
  makes a surface body and opens its dialog.
- **SF-09** A ruled strip 3 mm along the normal from a 10 mm edge of a flat
  plate has area 30 mm²; editing it to 4 mm tangent gives 40 mm² in the
  plate's plane. A direction along the edge is refused.
- **SF-10** Extending the 6 mm edge of a 10 × 6 plate by 2 gives one body
  of 72 mm².
- **SF-11** Trimming a 10 × 6 plate with a box over its first 4 mm keeps
  24 mm²; Keep Other Side keeps 36 mm². On the tab, Trim with only the
  sheet selected asks for a plane and trims with the picked one.
- **SF-12** Untrim of a plate with a 1 mm hole gives back the full 60 mm².
- **SF-13** Fill of an open 10 × 6 × 4 tube gives a 240 mm³ solid.
- **SF-14** Fill closes an opening bounded by two splines drawn from the
  same point (the loop runs one of them backwards): an extruded pair of
  such splines fills into a solid of the enclosed area × the height.
- **SF-15** A body named twice counts once: Stitch of `[a, a]` is refused
  as one body, Thicken of `[a, a]` makes one solid, Reverse Normal of
  `[a, a]` flips once.
- **SF-16** Over MCP, `surface_loft` sections, `surface_sweep` /
  `surface_pipe` paths, `surface_trim` planes and `surface_ruled`
  directions accept what their descriptions say (sketch ids or reference
  objects).
- **SF-17** SURFACE > CREATE pins Create Sketch, Extrude, Revolve, Sweep,
  Loft, Patch, Offset; SURFACE > MODIFY pins Trim, Extend, Stitch,
  Unstitch, Reverse Normal, and its menu has no doubled separator.
- **SF-18** Each SURFACE entry with the selection it needs opens its
  dialog with a live feature; Cancel leaves no feature and the bodies as
  they were; OK then one undo removes it; without the selection the status
  bar says what to select and nothing changes.
- **SF-19** Untrim from the tab with a face of a holed sheet selected
  fills that face's hole.
- **SF-20** The browser row of a surface body shows the surface icon; a
  solid's does not.
- **SF-21** A loft between two circles (r 5 and 3, 10 apart) left open
  thickens by 0.4 symmetric into a solid of its area × 0.4 within 5e-3;
  its offset is one closed sheet.
- **SF-22** Thicken, two edits in its dialog and OK: one undo removes the
  feature and gives the sheet back; redo brings the edited solid.
- **SF-23** On the SURFACE tab, Fillet or Chamfer with an open edge of a
  surface selected, and Offset Face or Press Pull with a surface's face
  selected, add no feature and say why in the status bar. The commands
  (`model.fillet`, `model.chamfer`, `model.press_pull`,
  `model.offset_face`, `model.draft`) refuse the same through
  `cad_api::execute` and MCP (`isError`, the reason, no feature, no undo
  step), and `feature.edit` does not move such a feature onto them.
- **SF-24** `feature.edit` of a surface feature with a sketch id that does
  not exist or is not a sketch (loft sections, patch sketch, paths), or a
  body that is not live before the feature (ruled edges, trim tool), is
  refused and leaves the feature as it was; a body that a later feature
  consumes is still accepted.
- **SF-25** Over MCP, a 10 × 6 plate trimmed with `plane: {"face": …}` at
  the face of a box at x = 4 (normal −X) keeps 24 mm²; a ruled strip 2 long
  from its far 4 mm edge with `direction: {"edge": …}` along a vertical
  box edge has 8 mm². Every SURFACE tool property names its types.
- **SF-26** `surface.unstitch` of a box and a plate together gives seven
  surface bodies in one undo step.
- **SF-27** With the Thicken dialog open after two edits, starting Offset
  from the ribbon confirms Thicken: one undo removes the offset, the next
  the thicken with its edits.
- **SF-28** Thicken of a half cylinder (r 5) is `A·t·(1 ± t/2r)` on the
  convex or concave side and `A·t` symmetric, within 5e-3, for the sheet
  as made and reversed; a thickness past the radius on the concave side is
  refused.
- **SF-29** On the SURFACE tab, Delete with the top face of a box selected
  leaves a surface body of five faces with the box's id and one Delete Face
  feature; Delete with a face of that surface body on the SOLID tab removes
  it too; one undo each brings the face back (SEL-22).
