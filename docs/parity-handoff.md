# Sketch work: state and what is left

Written at the end of the sketch sessions so the next session can pick up where
this one stopped. The source of truth for marks is
`docs/feature-checklist.md`; the behaviour specs and acceptance tests are in
`docs/behaviour/sketch.md`.

## Done in these sessions

- Sketch palette inside the side (Properties) panel, Finish Sketch pinned at
  its foot.
- Centerline linetype, linear diameter dimension, revolve/mirror axis
  pre-pick.
- Measure (`I`, `inspect.measure`), selection filters, radial marking menu.
- Splines: smooth (periodic) closed fit splines, tangency to a line or arc
  ending at the spline, tangent start dragged out of a line end, Open/Close,
  Insert Fit/Control Point (knot insertion keeps the shape), tangent handles,
  curvature comb (`sketch.spline_close`, `sketch.spline_insert_point`,
  `sketch.spline_handle`).
- Conic Curve (`sketch.conic`, `sketch.conic_rho`) with a draggable Rho
  handle on a selected conic; conic tangency in the solver.
- Text (`sketch.text`, `sketch.text_edit`, `sketch.text_explode`), Text
  dialog, frame or path placement, height parameter, explode.
- Kernel fixes: exact pcurves for extruded spline sides (closed splines
  doubled their side face); B-spline surface grids sized by their iso-curves.

## Left to do (in rough priority order)

1. **Associative offset and pattern constraints**: done on this branch
   (`ConstraintKind::Offset`, `cad_sketch::pattern`, `sketch.pattern_edit`).
   Left: regenerating an offset's corner structure when the originals
   change their corners, offset of splines, two-sided and symmetric offsets;
   the pattern dialog's instance checkboxes (suppression is API-only) and
   its Symmetric choice; a parameter change that flips an offset is not
   refused (only dimension edits are).
2. **Text gaps**: a text parameter (needs string-valued parameters in
   `cad-doc::params`). Done since: Bold (outline emboldening), system fonts
   (`cad_api::fonts`, a `FontProvider` registered by the apps), picking a
   text by its glyphs, copy/cut/paste, Move/Copy, Mirror and patterns of
   texts (each copy has its own `TextHeight<n>`).
3. **Spline gaps**: offset of splines and conics (curvature handles,
   handle length as tangent weight, Change Spline Degree, convert
   fit/control and trim/extend/break of splines and conics are done:
   `sketch.spline_curvature_handle`, `sketch.spline_degree`,
   `sketch.spline_convert`, and `sketch.trim` / `sketch.extend` /
   `sketch.break` on splines and conics).
4. ~~Marking-menu gestures~~ (done: opt-in preference, flick 24 points in 0.3 s, `marking_gesture`) and
   customisation (done: Preferences > Marking menu, `marking_slots`). Left: two-stroke marks.
5. Remaining ignored acceptance tests: run
   `grep -rn '#\[ignore' crates/cad-app/src/sketch_mode/tests` for the list
   (each says what it waits for).

## Design choices to keep

- The sketch palette lives in the side panel instead of floating over the
  canvas (done): nothing covers the geometry, and Finish Sketch stays put.
- Manipulators stay available after creation (the conic's Rho handle shows on
  any selected conic, with its value), so a value can be revisited without
  reopening a dialog.
- Insert Spline Point is a pick on the curve with a live marker, rather than
  a mode with no feedback.
- Right-drag marking-menu gestures clash with right-drag orbit;
  DeuteriumCAD keeps orbit and offers the ring on a click. If gestures are added,
  make them opt-in.
