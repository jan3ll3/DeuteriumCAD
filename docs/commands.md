# Command reference

Every operation in DeuteriumCAD is a command: the desktop palette (Space), the
dialogs, and the MCP tools (`deuteriumcad-mcp`) all go through the same registry
in `cad-api`. Tool names replace `.` with `_` (`model.extrude` →
`model_extrude`). Lengths are millimetres, angles degrees, and any `expr`
parameter accepts a number or an expression string (`"2*width"`, `"10 mm"`).
A boolean is `true` / `false` (the strings `"true"`, `"yes"`, `"on"`, `"1"`
and `"false"`, `"no"`, `"off"`, `"0"` too); any other word is refused. A
command that fails changes nothing and leaves no undo step.

Ids: features are integers; bodies are `"feature:index"`; faces and edges are
`"feature:tag"` names; a sketch plane is `"XY"`, `"YZ"`, `"ZX"`, a plane
feature id, or `"body/face"`.

Names of new bodies: every command that makes bodies (extrude, revolve,
primitives, patterns, mirror, surfaces, forms, mesh and generative tools,
imports, …) takes `body_name?`. Left out, a body gets the next `Body1`,
`Body2`, …; further new bodies of one command are named `name (2)`,
`name (3)`, …. `feature.edit` takes `body_name` in its changes to rename
them later. Split Body keeps the body's name and names the piece it cuts
off after it, `Body1-split1`, `Body1-split2`, …; its `body_name?` renames
the body (pieces still named after it follow) and `split_name?` the piece.

| Command | Parameters | Effect |
|---------|------------|--------|
| `document.new` | `name?` | New empty document |
| `document.open` | `path` | Open a `.cadt` file |
| `document.save` | `path?`, `text?` | Save (defaults to the current path) |
| `document.info` | | Timeline, bodies, parameters, selection, problems |
| `document.undo` / `document.redo` | | Undo / redo one command |
| `document.regenerate` | `full?` | Recompute: incremental, or with `full` every feature again (Compute All, `Ctrl+B`; features above the freeze bar keep their results) |
| `document.rollback` | `count?` | Timeline marker (omit = end) |
| `document.settings` | | The document's units, display precision, grid spacing and snap increment, with the supported length and angle units (see [Document units](document-units.md)) |
| `document.set_settings` | `settings` (object: `length_unit?`, `angle_unit?`, `length_precision?`, `angle_precision?`, `grid_spacing_mm?`, `snap_increment_mm?`) | Changes the document settings as one undo step; nothing is rescaled. Text arguments of every command are read in these units (`"2"` is 2 in in an inch document; `"25.4mm"` always converts); JSON numbers stay millimetres and degrees |
| `preferences.set` | `auto_hide_sketch?`, `marking_gestures?`, `marking_slots?` | Session preferences (the desktop application keeps them between runs); returns them all, also in `document.info` (see [Visibility](#visibility-light-bulbs)) |
| `library.hubs` / `library.add_hub` / `library.remove_hub` | / `name`, `kind?` (`folder` / `gdrive`), `path`, `create?`, `client_id?`, `client_secret?`, `refresh_token?`, `root_name?`, `account?` / `name`; `library.add_hub` also `root_id?` | The configured hubs (storage locations, one Data Panel tab each); a folder hub gets a `.deuteriumcad-hub.ron` marker; a Google Drive hub is restored from a stored refresh token (see [Library](#library-data-panel)) |
| `library.drive_login` / `library.drive_finish` / `library.drive_tokens` | `name`, `client_id`, `client_secret?` / `name`, `timeout?`, `root_name?`, `account?` / `name` | Google sign-in for a Drive hub: the consent URL to open, then the wait for the browser's redirect (keeps the tokens, opens the hub, returns the refresh token to persist) |
| `library.list` | `hub?`, `path?` | Projects at the root (pinned first) or the folders and designs of `Project/Folder`, with each design's latest version and milestone flag |
| `library.new_project` / `library.new_folder` / `library.pin` | `name` / `path`, `name` / `project`, `pinned?`; `library.new_project` also `hub?` | Create a project or a folder; pin a project |
| `library.rename` / `library.move` / `library.copy` | `path`, `name` / `path`, `to` / `path`, `to`, `name?`; `library.rename` also `hub?` | Rename, move or copy a folder or design (histories kept; the open document follows) |
| `library.trash` / `library.trash_list` / `library.restore` / `library.delete` / `library.trash_project` | `path` / `project` / `path` / `path` / `project`; `library.trash` also `hub?` | A project's trash: move in, list, restore to the original path, delete forever; trash a whole project |
| `library.versions` | `hub?`, `path?` | The version history of a design (number, description, milestone, author, time) |
| `library.open` | `path`, `version?`, `hub?` | Opens a design's latest (or an older, then out-of-date) version as the document |
| `library.save` | `path?`, `description?`, `milestone?`, `hub?` | Saves the document as the next version; a first save needs `path` and makes `v1` |
| `library.save_as` / `library.save_as_latest` | `path`, `description?` / `description?`, `milestone?`; `library.save_as` also `hub?` | A new design at `v1`; the open (even out-of-date) version saved as the newest |
| `library.promote` / `library.set_milestone` | `version`, `description?`, `milestone?` / `version`, `name?`, `description?`, `clear?`; `library.promote` also `hub?`, `path?` | Promote an older version (a copy becomes the latest); create, edit or clear a milestone |
| `library.upload` | `path`, `file`, `name?`, `description?`, `hub?` | Copies a `.cadt` file into a folder as a new design |
| `parameter.set` | `name`, `expression`, `comment?` | Create/update a user parameter; on a model parameter (a sketch dimension such as `d1`) set the dimension (a number is its value, text an expression; no comment). A value that would bring a driving sketch dimension to zero, or a length dimension below zero (see `sketch.set_dimension`), is refused and nothing changes |
| `parameter.remove` / `parameter.rename` | `name` / `old`, `new` | Remove a user parameter nothing references (model parameters go with their dimension) / rename a user or model parameter, rewriting every reference |
| `parameter.list` | | User parameters, then model parameters (see [Dimensions and model parameters](#dimensions-and-model-parameters)) |
| `feature.list` / `feature.get` | / `id` | Timeline with status, details |
| `feature.rename` / `feature.suppress` / `feature.delete` / `feature.move` | `id`, …; `feature.suppress` also `suppressed?`; `feature.move` also `index` | |
| `feature.visibility` | `id`, `visible` | Shows or hides a sketch or construction plane (its light bulb); see [Visibility](#visibility-light-bulbs) |
| `feature.edit` | `id`, `changes` | Patch fields: distance, angle, direction, operation, profiles, targets, size, radius, height, spacing, count, total_angle, translation, join, plane, base, name. On a sketch, `plane` is Redefine Sketch Plane: a plane made at or after the sketch in the timeline (a face of a body built later, for example from this sketch, or a later construction plane) is refused before anything changes, and a plane the sketch fails on (a face that is not planar) is rolled back with the reason; neither leaves an undo or redo step. Each feature's own keys are in the SOLID > MODIFY table below; a key the feature does not have is refused or ignored, never applied elsewhere |
| `feature.handles` | `id` | The canvas manipulators of the feature's dialog (read-only): for each, `key` (the `feature.edit` key it sets) and `component` (the axis of a vector: Move's `translation`), `kind` (`arrow` a distance along `axis`, negative the other way; `knob` a radius or diameter pulled along `axis`; `arc` an angle about `axis`, right-handed from `reference`; `triad` one arrow of a translation), `unit` (`length` mm, `angle` degrees), `origin` (where the value is zero; an arc's centre), `value`, `scale` (the grip is at `origin + axis · value · scale`; an arc's at the angle `value · scale`, `radius` mm out, a radius of 0 being drawn at a fixed size on the screen), `grip`, `min`, `max`. Extrude and Press Pull (`distance`, both ways when symmetric), Revolve (`angle`), Fillet (`radius`: a knob on the middle of the round over the first edge), Chamfer (`distance`, `distance2`), Offset Plane, Offset Face (`distance`), Shell (`thickness`, into the body), Draft (`angle` about the hinge, from the pull direction), Hole (`depth`, `diameter`), Thicken (`thickness`), Move/Copy (`translation` x, y, z and `angle`), Rectangular Pattern (`spacing`, at the last copy), Circular Pattern (`total_angle`), Split Body and Split Face (`offset` along the cutting plane's normal, its grip in the middle of the cut; `angle` about a line tool); none for other features |
| `sketch.create` | `plane?` (`XY`, `YZ`, `ZX` (or `XZ`), a construction plane id, a planar face `body/name`; default the selected face, else XY), `name?` | New sketch, becomes active; `feature.edit {id, changes: {plane}}` redefines its plane later |
| `sketch.activate` / `sketch.finish` | `id` / | Enter (Edit Sketch) / leave sketch mode; `sketch.finish` with no sketch active returns `sketch: null` |
| `sketch.visibility` | `sketch?`, `visible` | Shows or hides a sketch (its light bulb); the active or the selected sketch when `sketch` is omitted |
| `sketch.point` `sketch.line` `sketch.rectangle` `sketch.circle` `sketch.arc` `sketch.polyline` `sketch.polygon` `sketch.spline` `sketch.slot` `sketch.ellipse` | geometry, `mode?` (none for point, polyline, ellipse), `sketch?` (default: the active sketch, else the one selected), `construction?`; `sketch.polyline` also `closed?` | Add entities; returns ids, named points, construction helpers, constraints and the profile count (modes below). Sizes (`radius`, `diameter`, `width`, `minor`) and the polygon `rotation` take a number (mm, degrees) or text with units or parameters, converted when the command runs. A line needs two distinct ends; a polyline drops a point repeated in a row. A shape that makes the sketch more than 1 km across (and 100 times its size) is refused; one after which a sketch that solved no longer solves, or a failing sketch fails worse (another status, a constraint violated that was not), is rolled back |
| `sketch.constrain` | `kind`, `entities`, `value?`, `driven?`, `orientation?`, `label?` / `label_at?`, `redundant?` | geometric: horizontal_vertical, horizontal, vertical, coincident, point_on_curve, tangent, equal, parallel, perpendicular, fix, unfix, midpoint, concentric, collinear, symmetric, curvature (alias g2: G2 where a control point spline or conic meets a line, arc, conic or control point spline end to end); tangent also joins a fit point spline to a line or arc ending at it, and a control point spline or conic to a curve it meets end to end; dimensions: distance, point_line_distance, linear_diameter (a point or a parallel line and a centerline: twice the distance), horizontal_distance, vertical_distance, length, angle, radius, diameter, concentric_distance; constraint and dimension rules below |
| `sketch.set_dimension` | `constraint`, `value?`, `driven?`, `kind?`, `label?` / `label_at?` | Value or expression (`Name=value` creates a parameter), driven/driving toggle, radius/diameter switch, where the text is. A length, distance, radius, diameter or offset that is (or whose expression comes to) zero is refused, and so is a negative one except for horizontal, vertical and concentric distances; `sketch.constrain` refuses the same values. The check covers every dimension the change reaches: a change that would bring another dimension whose expression uses this one (or a parameter it uses, through `parameter.set`) to such a value is refused too |
| `sketch.rename_dimension` | `constraint`, `name`, `sketch?` | Rename a dimension's model parameter, rewriting every reference |
| `sketch.delete` | `entities?`, `constraints?`, `texts?`, `free?` | Deletes; without arguments the selection. Every id named must exist (an unknown id, or only the sketch's origin point, is refused and nothing changes), and with nothing named nothing may be selected either. A text (`texts`, or one picked as a unit) goes with its frame, a text on a path leaves the path; the height parameter of a text that is gone is deleted when nothing uses it (`removed_parameters`) `free?` lists offset constraints that lose only their dimension (it becomes driven) and keep the curves offset by one common free distance; the dimension's expression goes with it, and `sketch.set_dimension` with `driven: false` puts the dimension back as a plain value (Add Offset Dimension); deleting the offset constraint itself breaks the link: the parallel, concentric and corner-centre constraints that tie the offset curves to their originals go with it (`unlinked` lists them), so the curves stay where they are and no longer follow |
| `sketch.construction` / `sketch.centerline` | `entities`, `construction?` / `centerline?` | `sketch.centerline`: lines only; a centerline is never construction |
| `sketch.move_point` | `point`, `to`, `sketch?` | Drags a point to a position with the solver (the rest of the sketch follows by the smallest change; fixed and projected geometry stays); `point` must be a point of the sketch; where the constraints cannot follow, nothing moves and the command fails, and a drag that would move nothing (a fixed, projected or fully constrained point, the origin, or a point already at `to`) fails too; a failed drag changes nothing and leaves no undo step. Returns the solve `status` and `dof` |
| `sketch.info` | `sketch?` | Entities, constraints, patterns, texts, the solve (`status`, `dof`, `redundant`, `violated`, `under_constrained`: the entities that can still move), `degrees_of_freedom`, and the closed profiles (`area` integrated over the exact curves, `interior_point`, `holes`, `segments`), largest first |
| `sketch.fillet` | `entities` (two lines/arcs, or one corner point), `radius`, `picks?` | Tangent arc between two curves; both are trimmed or extended to the tangent points. Adds coincident, tangent and radius constraints; dimensions on the old corner survive through a "virtual sharp" point |
| `sketch.text` | `content`, `corner` + `corner2` or `path`, `height?` (default 5, number or expression), `font?` (Ubuntu Light, Hack or an installed family), `spacing?` (%), `align?`, `valign?`, `italic?`, `bold?`, `flip_h?`, `flip_v?`, `above?`, `fit?`, `parameter?` (default true) | Text in a square frame of construction lines or along a curve; the height gets a user parameter `TextHeight<n>`. A font that is not installed is kept by name and the text is set in Ubuntu Light (`warnings`, and a message on the sketch). A frame absurdly far out, or a text after which the sketch solves worse, is refused as for the other creation commands. Returns `sketch`, `text`, `frame`, `corners`, `parameter`, `warnings` (see [Text](#text)) |
| `sketch.text_edit` | `text`, then any of the `sketch.text` style arguments, `content?`, `font?`, `spacing?`, `align?`, `valign?`, `italic?`, `bold?`, `flip_h?`, `flip_v?`, `above?`, `fit?` | Changes a text (a new height sets its parameter) |
| `sketch.text_explode` | `text` | The text becomes lines and control point splines; its frame and unused height parameter go |
| `sketch.conic` | `start`, `end`, `apex`, `rho?` (0 < rho < 1, default 0.5), `guides?` (default true) | Conic arc tangent at its ends to the lines towards the apex; rho 0.5 is a parabola, less an elliptical arc, more a hyperbola. Returns the conic and its `start`, `end` and `apex` points; the guides are construction lines |
| `sketch.conic_rho` | `entity`, `rho` | Changes a conic's rho |
| `sketch.spline_close` | `entity?` or `at?`, `closed?` | Opens or closes a spline (toggles without `closed`); a closed fit point spline is smooth through its first point |
| `sketch.spline_insert_point` | `at`, `entity?` | Adds a fit point on the curve (the spline re-fits through it) or, for a control point spline, a control point by knot insertion (the shape stays). Returns `point` |
| `sketch.spline_handle` | `point`, `entity?`, `active?`, `length?` | Tangent handle of a fit point: a construction line centred on it that the curve's tangent follows; its length weights the tangent (the default, a fifth of the chord length, is the natural weight); deactivating it also removes a curvature handle (toggles without `active`). Returns `handle`. A Tangent constraint between a spline and a line or arc ending at its first or last point makes the spline continue that curve |
| `sketch.spline_curvature_handle` | `point`, `entity?`, `active?`, `radius?` | Curvature handle of a fit point: a construction arc ending on it, held tangent to the point's tangent handle (activated with it); the spline's curvature there is the arc's (1 / radius, towards its centre), so dragging or dimensioning the arc bends the curve (toggles without `active`; the default radius is the curve's radius of curvature there). Returns `arc`; `sketch.info` lists `curvature_handles` |
| `sketch.spline_degree` | `degree` (1–5), `entity?` or `at?` | Change Spline Degree of a control point spline: raising is exact (the shape stays, control points are added), lowering removes control points and approximates the curve by least squares with the ends kept. Returns `degree`, `control_points` |
| `sketch.spline_convert` | `to?` (`fit` / `control`, default: the other type), `entity?` or `at?` | Fit point spline to control point spline (exact: the control points of the interpolating curve; tangent handles and tangent constraints go) or back (fit points on the curve, one per control point and more until the curve follows within a ten-thousandth of its size). Returns `type` |
| `sketch.trim` | `at`, `entity?` | Removes the part of a line, arc, circle, spline or conic between the nearest intersections on either side of `at`; an uncrossed curve is deleted, a circle or closed spline cut twice becomes an arc or open spline. Control point splines and conics are cut exactly (conic pieces are conics with their own apex, rho and guides); fit point splines keep their fit points and gain one at each cut |
| `sketch.extend` | `at`, `entity?` | Extends the end of a line, arc, spline or conic nearest to `at` to the first curve in its way; a spline runs on along the polynomial of its end span, a conic along the same conic |
| `sketch.break` | `at`, `entity?`, `at2?` | Splits a line, arc, circle, spline or conic at a point (a circle becomes two arcs, a closed spline two open splines at `at` and `at2`) with a coincident constraint at the break; the pieces reproduce the curve |
| `sketch.offset` | `distance` (expression ok), `entities?`, `toward?`, `chain?`, `construction?` | Offsets connected lines/arcs, loops and circles; convex corners are rounded, concave ones trimmed. Associative: one `Offset` dimension (returned in `distance_constraints`) holds every offset curve at the distance from its original (lines parallel at it, arcs and circles concentric with the radius changed by it, rounded corners of that radius), so the value or the originals drive the whole offset; `sketch.info` lists its `pairs` (`parent`, `child`, `side`). A dimension change that would turn an offset line round or collapse it is refused (Match Topology) |
| `sketch.mirror` | `axis`, `entities?` | Mirrors entities about a line; symmetric constraints (equal radius for circles) |
| `sketch.pattern_rectangular` | `entities?`, `direction?` or `direction_line?`, `count?`, `spacing?` or `distance?`, `symmetric?`, `direction2?` or `direction2_line?`, `count2?`, `spacing2?` or `distance2?`, `symmetric2?` (counts and distances may be expressions) | Associative grid of copies (a rectangular pattern constraint): the copies follow the originals, the direction lines and the pattern's values and add no degree of freedom; `distance` is an extent kept when the quantity changes. Returns `pattern` |
| `sketch.pattern_circular` | `center` or `center_point`, `count`, `angle?` (degrees), `symmetric?`, `entities?` | Associative rotated copies about a centre (a point of the sketch with `center_point`); 360 spreads the instances evenly round the circle, `symmetric` spreads them over the angle on both sides of the original. Returns `pattern` |
| `sketch.pattern_edit` | `pattern` or `entity`, `count?`, `spacing?`/`distance?`, `extent?`, `symmetric?`, `count2?`, `spacing2?`/`distance2?`, `extent2?`, `symmetric2?`, `angle?`, `suppress?`, `unsuppress?` | Changes a pattern and regenerates its instances (new copies from the originals, surplus and suppressed ones deleted); instances are `[i, j]` (or `k` round a centre). A value given as an expression stays bound to it (`parameter.set` then regenerates the instances); `sketch.info` lists `patterns` |
| `sketch.chamfer` | `distance` (expression ok), `type?` (`equal_distance` / `two_distances` / `distance_angle`), `distance2?`, `angle?` (degrees, default 45), `entities` (two lines, or one corner point), `picks?` | Chamfer line across the corner of two lines; both are trimmed or extended to it and joined by coincident constraints. The distances are dimensions from the old corner, kept as a construction point (virtual sharp) on both lines; `equal_distance` has one dimension and two construction legs held equal, `two_distances` two independent dimensions, `distance_angle` a distance along the first line and the angle between it and the chamfer. Lines only. Returns `line`, `points`, `corner`, `virtual_sharp`, `distance_constraints`, `angle_constraint`, `legs` |
| `sketch.scale` | `factor` (> 0, expression ok), `point` (`[x, y]`) or `point_entity` (point id), `entities?` | Scales about the point; curves connected to the selection stretch; length dimensions among the scaled geometry are multiplied by the factor (their expressions are dropped with a note, `dropped_expressions`), angles stay. Fixed points stay put. Returns `status`, `achieved_factor`, `max_deviation`, `scaled_constraints`, `held`, `holding_constraints` |
| `sketch.move` | `mode?` (`translate` with `delta`; `free_move` with `delta` and `angle` in degrees about the pivot `center` (Free Move: the turn, then the shift); `rotate` with `center`, `angle` in degrees; `point_to_point` with `from`, `to`), `copy?`, `entities?` | Move/Copy. Moves the entities (points coincident with them come along, so connected curves stretch, and an associative offset of the moved geometry moves with it) and lets the solver settle the sketch; with `copy` creates transformed copies that carry the constraints and dimensions among the selection that survive the transform (no fix constraints; horizontal/vertical dimensions only under translations and half turns). Horizontal/vertical constraints of rotated lines become parallel/perpendicular ones. Returns `status`, `achieved`, `max_deviation`, `moved`, `held`, `holding_constraints`, `copies`, `mapping` |
| `sketch.blend` | `entities?` (two curves, default: the selection), `picks?` (one point per curve), `continuity?` (`g1` default, or `g2`), `construction?` | Blend Curve: a control point spline from an end of the first curve to an end of the second (the end nearest each pick, else the two closest ends), coincident with them; `g1` is a cubic held by Tangent constraints, `g2` a quintic held by Curvature constraints. Lines, arcs, conics and open control point splines; the curves are not trimmed. Returns `spline`, `control_points`, `joined`, `joints` |
| `edit.copy` | `entities?` (default: the selection), `sketch?` | Copies sketch geometry to the clipboard of the session: the curves and points with their construction flags and the constraints and dimensions among them, and the texts whose frame or path is copied (see [Cut, copy and paste](#cut-copy-and-paste)). Returns `copied`, `entities`, `notes`, `clipboard` |
| `edit.cut` | `entities?`, `sketch?` | `edit.copy`, then the deletion of the Delete key, as one undo step |
| `edit.paste` | `sketch?` (default: the active sketch), `offset?` (`[dx, dy]`), `at?` (`[x, y]`), `clip?` | Pastes the clipboard: new entities with their own points that keep the copied constraints and dimensions (never a fix) and become the selection; one undo step. Returns `entities`, `mapping`, `constraints`, `constraint_mapping`, `offset`, `selected`, `notes`, `texts` (`[copied text, new text]`) and `text_parameters` |
| `edit.clipboard` | `json?` | What is on the clipboard (counts, source, bounding box, a one-line `text`); `json: true` adds the serialised `clip` |
| `sketch.auto_constrain` | `kinds?`, `tolerance?` (mm, default 0.01), `angle?` (degrees, default 0.5), `finish?`, `sketch?` | AutoConstrain: adds the geometric constraints the geometry nearly satisfies and closes the gaps; never a redundant or conflicting one. `finish: true` is Finish with AutoConstrain. Returns `added`, `by_kind`, `constraints` (`id`, `kind`, `rule`, `entities`), `dof_before`, `dof`, `max_move`, `tried`, `redundant`, `rejected` (see [AutoConstrain and Fully Define Sketch](#autoconstrain-and-fully-define-sketch)) |
| `sketch.auto_dimension` | `entities?`, `datum?` (point id or `"origin"`), `scheme?` (`baseline` / `chain`), `tolerance?`, `sketch?` | Fully Define Sketch: adds measured driving dimensions (named `d1`, `d2`, …) until no degree of freedom is left, or as few as possible. Returns `dimensions` (`constraint`, `kind`, `name`, `value`, `unit`, `driven`, `entities`), `constraints` (alignments), `dof_before`, `dof`, `fully_constrained`, `datum`, `scheme` |
| `model.extrude` | `distance`, `sketch?`, `profiles?`, `faces?` (planar faces as `"body/name"`; default the selected faces when there is no sketch), `direction?`, `operation?`, `targets?` | new / join / cut / intersect; hides the sketch when it is the first feature to use it (result `hid_sketch`). A face is extruded with its outline and holes along its outward normal and joins its body by default; a curved face is refused. `feature.edit` takes `faces` (of the bodies before the extrude) and `sketch: 0` to drop the sketch's profiles |
| `model.revolve` | `axis_origin`, `axis_dir`, `angle?`, `profiles?`, `operation?`, `targets?` | Same auto hide of the sketch |
| `model.box` / `model.cylinder` | `corner`, `size` / `base`, `radius`, `height`, `axis?` | Primitives |
| `model.plane_offset` / `model.plane_angled` / `model.plane_tangent` / `model.plane_midplane` / `model.plane_perpendicular` / `model.plane_two_edges` / `model.plane_three_points` / `model.plane_along_path` | geometry inputs (`"origin"`, `"X"`, `"XY"`, feature id, `"body/name"`, `[x, y, z]`, `{sketch, entity}`), `distance` / `angle`, … | Construction planes (default inputs: the selection); every parameter in [Construct, Inspect, Insert and Select](#construct-inspect-insert-and-select) |
| `model.ucs` | `origin`, `z_axis?`, `x_axis?`, `angles?`, `offsets?` | User coordinate system (a plane with a full frame); see [Construct, Inspect, Insert and Select](#construct-inspect-insert-and-select) |
| `model.axis_cylinder` / `model.axis_perpendicular` / `model.axis_two_planes` / `model.axis_two_points` / `model.axis_edge` | geometry inputs | Construction axes; see [Construct, Inspect, Insert and Select](#construct-inspect-insert-and-select) |
| `model.point_vertex` / `model.point_two_edges` / `model.point_three_planes` / `model.point_center` / `model.point_edge_plane` / `model.point_along_path` | geometry inputs, `distance`, `type` | Construction points; see [Construct, Inspect, Insert and Select](#construct-inspect-insert-and-select) |
| `generate.design` | `preserves?`, `obstacles?`, `space?`, `fixed`, `loads` (`{faces, force}` or `{faces, magnitude, direction, flip}`), `volume_fraction?`, `margin?`, `material?`, `resolution?`, `iterations?` | Generative design (one outcome), a timeline feature with mass/stress metrics |
| `model.loft` / `model.sweep` / `model.pipe` | `sections` (two or more sketch ids, as numbers or strings, or `{sketch, curves}`) / `path` (a sketch id, as a number or a string, or `{sketch, curves}`), …; `model.sweep` also `profiles?`, `orientation?`, `twist?`, `scale?`; `model.pipe` also `size?`, `hollow?` | The solid versions of [`surface.loft`, `surface.sweep` and `surface.pipe`](#surface-surface-tab), same inputs |
| `body.list` / `body.info` / `body.faces` | / `body` | Bounding boxes, mass properties, validation, faces with normals |
| `inspect.measure` | `a`, `b?` (selections) | Minimum distance and closest points, angle, centre distances; per selection position, length, radius, area, loop length, volume. A selection is `{entity, sketch}`, `{vertex\|edge\|face: "body/name"}`, `{body}` or `{point: [x, y, z]}` |
| `body.rename` / `body.visibility` | `body`, … | `body.visibility` takes `body` and `visible` (a body's light bulb); `body.delete` is in the SOLID > MODIFY table |
| `io.import` | `path`, `as_solid?` | STEP → B-rep bodies, STL/OBJ/3MF → mesh bodies (or polyhedral solids with `as_solid`), in an Import feature |
| `mesh.convert` | `body`, `method?`, `patches?`, `controls?` | Convert Mesh feature: a B-rep body from a mesh body; the mesh stays (a mesh that is not closed becomes a surface body, with a warning). `prismatic` (default): flat regions become planar faces, curved regions stay faceted; `hybrid`: each face group (the body's, or Fast groups) becomes a face on its best analytic surface (plane, cylinder, cone, sphere, torus) with exact intersection edges, freeform groups stay faceted; `faceted`: a planar face per triangle; `subdivision` (`patches?`, default 400): a smooth body fitted to a closed mesh over a cage from decimation, 4 control points per side (another `controls` is refused); `patches` (`patches?` default 400, `controls?` 5-12 default 6): denser B-spline patches over the cage layout; `auto_surface` (`patches?` default 4000, `controls?` 4-12 default 6): B-spline patches over a feature-aligned quad layout, sharp edges kept as creases. A count out of range, a `controls` out of range and an unknown `method` are refused with the allowed values. The feature's `metrics` say how far the mesh is from the result for every method: `deviation_max`, `deviation_mean`, `deviation_rms` (mm, over the mesh vertices), `deviation_within` (share within the tolerance, 0-1), `deviation_tolerance` (mm, 0.1 % of the mesh's diagonal) |
| `mesh.face_groups` | `body`, `method?` (`fast`), `angle?` (degrees, above 0 to 180, default 20), `min_size?` (percent of the area, 0-100, default 0.1) | Face Groups feature: divides a mesh body into regions where neighbouring triangles turn by more than `angle`; groups smaller than `min_size` are merged into a neighbour. Answers with `groups` (how many); Convert Mesh follows the groups. Another `method` is refused |
| `mesh.reduce` | `body`, `type?` (`face_count` default, `proportion`, `tolerance`), `faces?` (default half the triangles), `proportion?` (percent to keep, default 50), `tolerance?` (largest deviation, mm, default 0.05), `remesh_type?` (`adaptive` default, `uniform`; ignored by `tolerance`), `preserve_sharp?` (true), `preserve_boundaries?` (true) | Reduce feature: fewer triangles on the mesh body, which keeps its id and loses its face groups. `adaptive` is quadric error decimation (small triangles where the shape has detail), `uniform` an isotropic remesh to the count; a value alone picks its type (`faces` means `face_count`); edges sharper than 40 degrees are the sharp edges. Answers with `triangles` and `vertices` after. A count below 1, a percentage outside (0, 100], a tolerance that is not positive and an unknown `type` or `remesh_type` are refused |
| `mesh.remesh` | `body`, `type?` (`uniform` default, `adaptive`), `density?` (0-1, default 0.5), `length?` (target edge length, mm; overrides `density`), `preserve_sharp?` (true) | Remesh feature: the triangles of a mesh body rebuilt at a new size (edges split, collapsed, flipped and relaxed, vertices kept on the original surface); 0.5 keeps the mean edge length, 1 halves it, 0 doubles it; boundaries always stay; the body keeps its id and loses its face groups. Answers with `triangles` and `vertices` after |
| `mesh.smooth` | `body`, `smoothness?` (0-1, default 0.5), `preserve_sharp?` (true), `preserve_boundaries?` (true) | Smooth feature: Taubin smoothing of a mesh body (removes noise without shrinking it; the triangles stay the same); 0 changes nothing. Vertices on sharp edges move only along them and boundary vertices stay unless the flags are false. Answers with `triangles` and `vertices` |
| `mesh.info` | `body` | Triangles, vertices, groups, area, volume, centroid, closed, boundary and non-manifold edges, degenerate triangles, `pieces` (connected pieces), `mean_edge_length`, `face_groups` and the bounding box of a mesh body |
| `io.export` | `path` (not with `dry_run`), `bodies?` (default every visible body), `format?` (`step`, `stl`, `stl_ascii`, `obj`, `3mf`; default by extension), `ascii?`, `units?` (`mm` default, `cm`, `m`, `in`), `refinement?` (`low`, `medium`, `high`, `custom`), `chord?` (mm), `angle?` (degrees), `dry_run?` | STEP, or a mesh file for a slicer: STL (binary or ASCII), OBJ or 3MF in the unit chosen. A mesh is cut at the `refinement` preset (chord deviation 0.1 / 0.02 / 0.005 mm, normal angle 25 / 15 / 8 degrees) or at the `chord` and `angle` given (which refine `custom`); with none, at the session's display tolerance. `dry_run` only counts the triangles. Answers with `path`, `bodies`, `format`, `units`, `triangles`, `bytes`, `chord`, `angle`. Bad `format`, `units` or `refinement`, a `chord` not above 0, an `angle` outside 0.5-90, `ascii` on a non-STL, a format the extension contradicts and `units` other than mm for STEP are refused. The Export Mesh dialog (UTILITIES > MAKE) is a form over it |
| `select.set` / `select.all` / `select.invert` / `select.clear` / `select.get` | `select.set`: `bodies?`, `features?`, `faces?`, `edges?`, `entities?`, `texts?`; `select.all`: `kind?` | Selection (named things must exist); `texts` selects sketch texts as units together with their frame lines (or path), `select.get` lists `sketch_texts`; see [Construct, Inspect, Insert and Select](#construct-inspect-insert-and-select) |
| `view.fit` `view.orient` `view.display` `view.screenshot` `app.parameters` `app.quit` | `view.display`: `mode`; `view.screenshot`: `path` | Desktop only (available over MCP when attached to the app) |

The mesh commands (and `feature.edit` on their features, with `targets` for the mesh body) check their settings before a feature is added, so the palette, the dialogs and MCP clients get the same defaults and errors. They need a mesh body: the palette lists them only when the document has one (the `HasMeshBodies` context). Each is one undo step; Reduce, Remesh and Smooth change the mesh in place (the body keeps its id).

The sketch modify commands act on the solved geometry of the active sketch
(or `sketch`), take `entities` from the selection when it is omitted, and
return `entities` (new ids), `modified`, `removed`, `constraints` (added),
`dropped_constraints` (those that no longer made sense, with their kind) and
`replaced_constraints` (`[old, new]` pairs: a dimension that was converted).
Their expression arguments (`radius`, `distance`, `distance2`, `angle`,
`factor`) accept `Name=value` too: the user parameter is created
and the value reads `Name` (a fillet radius then follows the parameter). A
modify command that fails changes nothing, such a parameter included.
Trim, extend and break pick the curve nearest to `at` when `entity` is not
given. Splines can be mirrored, patterned, moved and scaled but not trimmed,
extended, broken, filleted, chamfered or offset yet.

Moves and scales respect the constraints: the transformed points are held
where the transform puts them while the rest of the sketch follows; when the
constraints forbid that (a fixed point, a dimension to geometry that does not
move) the solver settles the moved sketch and the selection ends up as far as
the constraints let it go. `status` is `complete`, `partial` (the sketch
changed by less than asked: see `achieved` or `achieved_factor`, the notes and
`holding_constraints`) or `blocked` (nothing changed and no undo step was
recorded; the command still succeeds and says why).

## Primitives, generators, features and studies

Commands of the CREATE, MODIFY, SIMULATION and UTILITIES tabs not described
elsewhere on this page, as the registry describes them (every parameter
with its type is also in the MCP resource `deuteriumcad://commands`).

### Create

| Command | Parameters | Effect |
|---------|------------|--------|
| `model.sphere` | `radius?`, `center?` | A sphere primitive ('radius' expression, default 10, at 'center'). |
| `model.torus` | `major?`, `minor?`, `center?`, `axis?` | A torus primitive about 'axis' (default Z): 'major' radius of the ring (default 20) and 'minor' radius of its section (default 5). |
| `model.coil` | `diameter?`, `pitch?`, `turns?`, `section?`, `base?`, `axis?` | A helical coil (spring) of round section: 'diameter' of the coil (20), 'pitch' per turn (5), 'turns' (5), 'section' wire diameter (2), from 'base' along 'axis'. |
| `generate.spur_gear` | `module?`, `teeth?`, `pressure_angle?`, `thickness?`, `bore?`, `center?`, `axis?` | An involute spur gear: 'module' (2), 'teeth' (20), 'pressure_angle' degrees (20), face width 'thickness' (10), 'bore' diameter (0: none); pitch diameter = module × teeth. |
| `generate.bolt` | `size?`, `length?`, `base?`, `axis?` | An ISO 4017 hex head bolt: 'size' M3 to M24 (M8), shank 'length' (20) along 'axis' from 'base' (under the head). Threads are not modelled. |
| `generate.nut` | `size?`, `base?`, `axis?` | An ISO 4032 hex nut: 'size' M3 to M24 (M8); the bore is the thread's minor diameter. |
| `generate.washer` | `size?`, `base?`, `axis?` | An ISO 7089 plain washer: 'size' M3 to M24 (M8). |
| `model.base_feature` | `bodies?` | Captures bodies ('bodies', else the selected bodies) as they are now in a Base Feature that replaces them: the features before no longer drive them (direct edits such as Offset Face, Press Pull and Fillet go on after it). The bodies keep their names. |
| `model.boundary_fill` | `tools?`, `planes?`, `cells?`, `merge?`, `remove_tools?` | Bodies from the cells of space that tool bodies ('tools', else the selected bodies) and planes ('planes', else the selected construction planes) enclose. The cells are numbered from 1 in centroid order (x, y, z) and listed in the feature's messages; 'cells' keeps some (default all), 'merge' makes one body of them, 'remove_tools' removes the tool bodies. |
| `model.hole` | `sketch?`, `face?`, `points?`, `diameter?`, `depth?`, `extent?`, `type?`, `tip_angle?`, `cbore_diameter?`, `cbore_depth?`, `csk_diameter?`, `csk_angle?`, `tap?`, `flip?`, `body?` | Drills holes into a body (a Hole timeline feature). Placement: 'sketch' (its free points and circle centres, or 'points' as entity ids; default the selected sketch), or 'face' (a planar face or plane) with 'points' [[x, y, z], ...]. Shape: 'diameter' (5 mm), 'depth' (10 mm) or 'extent' through, 'tip_angle' (118 deg; 'flat'), 'type' simple \| counterbore ('cbore_diameter', 'cbore_depth') \| countersink ('csk_diameter', 'csk_angle'), 'flip', 'tap' (M3..M24: the bore is the tap drill, the thread cosmetic). 'body': the body drilled (default: the face's or the sketch's body). |
| `model.rib` | `sketch?`, `curves?`, `thickness?`, `thickness_direction?`, `flip_side?`, `extent?`, `depth?`, `flip?`, `body?` | A thin wall from open sketch lines ('sketch', 'curves'; default the active sketch's selected curves or all), 'thickness' across the sketch plane ('thickness_direction' symmetric \| one_side, 'flip_side'), grown in the sketch plane from the line ('flip' the other side) to the next faces ('extent' to_next) or 'depth', and joined to 'body' (default: the sketch's body, the only body or the selected one). |
| `model.web` | `sketch?`, `curves?`, `thickness?`, `thickness_direction?`, `flip_side?`, `extent?`, `depth?`, `flip?`, `extend?`, `body?` | Thin walls from open sketch lines, 'thickness' in the sketch plane, grown across it ('flip' the other way) to the next faces or 'depth'; 'extend' (default true) runs them on past the line ends to the next faces. Options otherwise as model.rib. |
| `model.thread` | `faces?`, `size?`, `length?`, `offset?` | An ISO metric thread on cylindrical faces of one body ('faces', else the selected faces): shafts get external threads, holes internal ones. 'size' M3..M24 or auto (the size that fits), 'length' (default the full face; 'full'), 'offset' from the face's end. Cosmetic: the helix is drawn, the geometry is unchanged (modelled threads are not available yet). A timeline feature. |
| `model.emboss` | `sketch?`, `faces?`, `depth?`, `type?`, `profiles?` | Raises a sketch's profiles (text included; 'profiles' points inside some, default all) 'depth' off faces of a body ('faces', else the selected faces), or sinks them ('type' deboss). The profiles are projected along the sketch normal, so they follow curved faces. A timeline feature. |
| `generate.lattice` | `body?`, `type?`, `cell?`, `thickness?`, `resolution?` | Fills a solid body with a lattice as a new mesh body: 'type' gyroid (default), schwarz_p, diamond or cubic (struts); 'cell' size (10 mm), wall or strut 'thickness' (15% of the cell); 'resolution' of the sampling grid. |
| `generate.texture` | `body?`, `pattern?`, `period?`, `depth?`, `edge?`, `faces?`, `seed?` | Embosses a procedural texture into a solid body as a new mesh body (for printing and rendering): 'pattern' knurl (default), ribs, hex, voronoi or noise; 'period' (2 mm), 'depth' (20% of the period; negative carves in), 'edge' length of the remeshed surface, 'faces' to limit it to ('body/name'; it fades out towards the others), 'seed'. |

### Edit

| Command | Parameters | Effect |
|---------|------------|--------|
| `document.modeling_mode` | `mode?` | Reads or changes design history capture. direct discards earlier history and edits the solid in place; suspend preserves earlier history and collects solid edits in one independent replacement block; parametric resumes history after the current solid state. Mode changes and direct edits are undoable and saved in native documents. |
| `document.capture_direct` |  | Folds pending solid edits into the current replacement snapshot while history capture is disabled. Headless commands do this automatically; desktop previews wait until their dialog commits. |

### Render

| Command | Parameters | Effect |
|---------|------------|--------|
| `render.image` | `path`, `width?`, `height?`, `samples?`, `bounces?`, `view?`, `ground?` | Path traces the visible bodies with their appearances (material.appearance) under a sky and sun, with a ground that catches shadows, to a PNG at 'path': 'width' × 'height' (800 × 600), 'samples' per pixel (64), 'bounces' (4), 'view' home / front / back / left / right / top / bottom or a direction [x, y, z], 'ground'. |

### Simulation

| Command | Parameters | Effect |
|---------|------------|--------|
| `simulate.static` | `fixed`, `loads?`, `body?`, `gravity?`, `resolution?`, `show?` | Linear static stress of a solid body on a voxel finite-element mesh ('resolution' elements along the longest side, default 32): 'fixed' faces ['body/name'], 'loads' [{faces, force: [x, y, z] N}, {faces, pressure: MPa} or {faces, magnitude: N, direction: 'normal' (into the faces, the default) or [x, y, z], flip}], 'gravity'. Uses the body's physical material. Answers the largest von Mises stress, displacement, safety factor and reactions; the stress (or 'show': 'displacement') is drawn on the body. |
| `simulate.modal` | `fixed`, `modes?`, `body?`, `resolution?` | Natural frequencies (Hz) and mode shapes of a solid body with 'fixed' faces; 'modes' (6). |
| `simulate.thermal` | `temperatures?`, `heat?`, `convection?`, `conductivity?`, `body?`, `resolution?` | Steady-state heat conduction: 'temperatures' [{faces, value}], 'heat' [{faces, power W}], 'convection' [{faces, coefficient W/m²K, ambient}]; conductivity from the body's material (or 'conductivity' W/m·K). |
| `simulate.topology` | `fixed`, `loads`, `volume_fraction?`, `iterations?`, `body?`, `resolution?` | Topology optimisation (SIMP, minimum compliance): keeps 'volume_fraction' (0.4) of the body under 'fixed' faces and 'loads' over 'iterations' (30); the optimised shape is added as a mesh body (convert it with mesh.convert). |
| `simulate.clear` |  | Stops showing the last simulation result. |
| `optimize.parameters` | `parameters`, `objective`, `constraints?`, `iterations?` | Varies user parameters ('parameters' [{name, min, max, unit}]) to minimise (or 'goal': 'max') an 'objective' {metric, body} — metric mass (g), volume, area, max_von_mises or max_displacement (these two with 'study': simulate.static arguments) — under 'constraints' [{metric, body, min, max, study}], by Nelder–Mead over regenerations ('iterations', 40). The best values stay in the parameters. |

### Utilities

| Command | Parameters | Effect |
|---------|------------|--------|
| `script.run` | `text?`, `path?` | Runs a script of commands in order: 'text' (or the file at 'path'), one command per line as `name {json args}` (# comments), or a JSON list of {"command", "args"}. Stops at the first error and says which step failed. Each command is its own undo step. |

## Surface (SURFACE tab)

Surface bodies are open shells (`body.info` says `body_type: surface`).
Each command below adds one timeline feature and is one undo step; the
feature regenerates with its inputs and is changed later with
`feature.edit` (the keys in the last column). Bodies named twice in
`bodies` count once. A command whose arguments are wrong changes nothing,
and so does a `feature.edit` that names an id the feature cannot use (a
sketch that does not exist or is not a sketch, a body that is not live
before the feature);
one whose geometry fails keeps its feature in the timeline with the error
(the message says so), like every feature command. Behaviour and gaps:
[`behaviour/surface.md`](behaviour/surface.md); audit:
[`audits/audit-surface.md`](audits/audit-surface.md).

| Command | Parameters | Effect | `feature.edit` |
|---------|------------|--------|----------------|
| `surface.extrude` | `distance`, `sketch?`, `curves?`, `direction?` (`normal` / `reverse` / `symmetric`) | Open or closed sketch curves (default: the curves selected in the active sketch, else every curve that is neither construction nor a centerline) chained head to tail, a surface body per chain, no caps | `distance`, `direction`, `curves`, `sketch` |
| `surface.revolve` | `sketch?`, `curves?`, `axis_origin?`, `axis_dir?` (sketch coordinates), `angle?` (default 360) | Curves spun about an axis in the sketch plane: the given one, else the sketch's only centerline, else its Y axis | `angle`, `axis_origin`, `axis_dir`, `curves`, `sketch` |
| `surface.sweep` | `path` (sketch id or `{sketch, curves}`: one tangent-continuous chain), `sketch?`, `curves?`, `orientation?` (`perpendicular` / `parallel`), `twist?` (degrees), `scale?` | Profile curves (open or closed) swept along the path into surface bodies | `orientation`, `twist`, `scale` |
| `surface.pipe` | `path?` (default: the active or selected sketch), `section?` (`circular` / `square` / `triangular`), `size?` (default 5 mm) | The tube surface of a pipe along each chain of the path | `path`, `section`, `size` |
| `surface.loft` | `sections` (two or more sketch ids or `{sketch, curves}`, in order; each one chain, all open or all closed), `solid?` | Two sections give a ruled surface, more a smooth one; sections with equal curve counts are joined curve by curve (a square to a square gives four flat faces); `solid` caps closed sections (`model.loft` is the solid version) | `sections`, `solid` |
| `surface.patch` | `sketch?`, `profiles?` (points inside them; default all) | A flat surface body per closed profile; holes stay open | `profiles`, `sketch` |
| `surface.offset` | `distance`, `faces?` (`body/name`, one body) or `body?` (default: the selected faces, else every face of the selected body) | A new surface body along the faces' normals (negative: against them); faces meeting smoothly stay joined, at sharp edges they separate; analytic faces are offset exactly, B-spline faces fitted | `distance` |
| `surface.thicken` | `thickness`, `bodies?` (default: selected), `symmetric?` | A solid per surface body, the thickness along its normals (negative: against them; `symmetric`: half each way); the surface is consumed. Faces must meet smoothly | `thickness`, `symmetric` |
| `surface.ruled` | `edges?` (`body/name`, one body; default: selected), `distance?` (default 5 mm), `type?` (`normal` / `tangent` / `direction`), `direction?` (an axis such as `"Z"` or a construction axis id, a straight edge as `"body/name"` or `{"edge": "body/name"}`, or a plane; implies `direction`) | A strip of straight lines from each edge: along the face normal, along the face away from it, or along the direction; strips that meet are stitched; a new surface body | `distance`, `type`, `direction`, `edges` |
| `surface.fill` | `body?` (default: the selected surface body) | Each flat closed loop of open edges gets a planar face, stitched on; a closed result becomes a solid | |
| `surface.trim` | `body?`, `plane?` (`XY` / `YZ` / `ZX`, a construction plane, `"body/name"` or `{"face": "body/name"}` of a planar face) or `tool?` (a solid body), `flip?` | Cuts the surface body and keeps the side the plane's normal points to, or what lies inside the solid; `flip` keeps the other side. Default tool: another selected body or face | `flip`, `plane`, `tool` |
| `surface.extend` | `edges?` (open edges of a surface body; default: selected), `distance?` (default 5 mm, positive), `type?` (`tangent`, also `natural`, / `perpendicular`) | A ruled strip past each edge, along the face or square to it, stitched on | `distance`, `type`, `edges` |
| `surface.stitch` | `bodies?` (two or more surface bodies; default: selected), `tolerance?` (default 0.01 mm) | Joins them into the first body along edges that meet within the tolerance, turning faces to agree; a closed result becomes a solid (its faces outwards); "open edges remain" otherwise | `tolerance` |
| `surface.unstitch` | `body?` or `bodies?` (default: the selected bodies) | Every face of each body becomes a surface body of its own; the bodies are consumed. One Unstitch feature per body, one undo step for all; `created` lists every new body | |
| `surface.reverse_normal` | `bodies?` (surface bodies; default: selected) | Flips which side faces out; solids are refused | |
| `surface.untrim` | `faces?` (`body/name`) or `body?` (default: the selected faces, else every face of the selected surface body) | Drops the inner loops of open edges (fills the holes) | |
| `surface.delete_face` | `faces?` (`body/name`; default: the selected faces) | Delete Face without healing (the Delete key on the SURFACE tab): the faces are unstitched from their neighbours and deleted, a Delete Face feature per body, one undo step; the rest of each body stays one body with the same id, a solid becomes a surface body; every face of a body is refused (Remove the body instead) | `faces` |

## SOLID > MODIFY

The commands of the SOLID > MODIFY menu, with the patterns and mirror
of CREATE (they share `docs/behaviour/solid-modify-construct.md` and
the audit `docs/audits/audit-solid-modify.md`). Each adds one timeline
feature and is one undo step; a feature that cannot compute is kept in the
timeline in the error state and the command answers with its message ("…
kept in the timeline; edit or delete it"). `faces` and `edges` are
`'body/name'` references (`body.faces`, `body.edges`, `select.get`); left
out, the selection is used. Geometry inputs (`plane`, `line`, `neutral`,
`target`, `from`, `to`, `direction`) take `"XY"`/`"YZ"`/`"XZ"`, `"X"`/`"Y"`/
`"Z"`, a construction feature id, `"body/name"`, `[x, y, z]` or
`{"face" | "edge" | "vertex": "body/name"}`. `edit` lists the keys
`feature.edit` changes.

| Command | Parameters | Effect | `edit` |
|---------|------------|--------|--------|
| `model.press_pull` | `distance`, `faces?`, `edges?` | Press Pull by what is given or selected: faces → an Offset Face feature, edges → a Fillet of radius \|distance\|, an active or selected sketch → an Extrude of its profiles; nothing → refused ("select faces, edges or a sketch"); refuses what Offset Face and Fillet refuse (faces of a surface body, open edges) | as the feature made |
| `model.fillet` | `radius`, `chord?`, `radii?`, `transition?`, `edges?`, `faces?` (all their edges), `tangent_chain?` (default true), `check?`, `length2?`, `two_lengths?`, `resolve_overlaps?`, `auto_limit?`, `deform_beyond_limit?` | Constant-radius rolling-ball round of edges of one body (the edges given and those of the faces, else the selected edges and faces): convex edges lose material, concave ones gain it. Any edge (straight, circular, elliptic, spline, intersection curve) between any two faces (planes, cylinders, cones, spheres, tori, NURBS): the blend is an exact cylinder or torus where the pair allows it, a rational B-spline canal surface otherwise, and the faces are re-trimmed along the contact curves (the kernel's direct construction; a single straight edge between planes or circular edge between coaxial faces keeps the older tool construction and its names). `tangent_chain` extends each picked edge over the edges that continue it smoothly (G1) and blends the chain as one, closed chains included; off, each edge is blended on its own. Chains meeting at a vertex (corners) take the tool construction when it applies and are refused otherwise. `check: true` adds nothing and returns `fits`, per edge `max_radius` (the largest radius that fits, to 0.5 %) with `reason` (`leaves_face`, `nearly_tangent`, `self_intersecting`, `too_short`, `topology`) and `message`, and the `chains`; a fillet that does not fit fails naming the edge and the largest radius. `chord: true` keeps the chord (the distance between the two contact curves) at `radius` along the edge, the radius following the angle between the faces (`max_chord` in the report); `radii` (`[[position, radius], ...]`, positions 0..1 along the chain by arc length, or the text `0: 2, 1: 3`) gives a variable radius with a `transition` of `linear` (default) or `smooth`, a rational canal surface through the stations. An open edge (one face, as along a surface body's boundary) is refused with the reason and no feature is added, also by `feature.edit` | `radius`, `chord`, `radii`, `transition`, `edges`, `tangent_chain` |
| `model.chamfer` | `distance`, `type?` (`equal_distance` \| `two_distances` \| `distance_angle`), `distance2?`, `angle?` (default 45 deg), `flip?`, `edges?`, `faces?` (all their edges), `tangent_chain?`, `check?`, `resolve_overlaps?`, `auto_limit?` | Flat cut of edges on the same edge and face classes as `model.fillet`: an exact plane (straight edge between planes), cone or cylinder (circular edge between coaxial faces) or a ruled B-spline between the two set-back curves. `two_distances` sets back `distance` on the edge's first face and `distance2` on the second; `distance_angle` sets back `distance` on the first face and cuts at `angle` from it (measured in the section across the edge); `flip` swaps the faces. `tangent_chain` and `check` (with `max_distance`) as for `model.fillet`; open edges are refused the same way | `distance`, `type`, `distance2`, `angle`, `flip`, `edges`, `tangent_chain` |
| `model.shell` | `thickness`, `faces?` (open), `body?` (closed hollow), `direction?` (`inside` \| `outside`) | Hollows a solid to walls `thickness` thick, open at the faces (none: a closed hollow, two shells) | `thickness`, `direction`, `faces` |
| `model.draft` | `angle`, `faces?`, `neutral?` (default XY), `flip?` | Tilts faces by `angle` about where they cross the neutral plane so the part leaves a mould along its normal; planar faces stay planar, cylinders along the pull become cones; faces of a surface body are refused as for `model.offset_face` | `angle`, `neutral`, `flip`, `faces` |
| `model.scale` | `factor` (plain number or expression, > 0), `bodies?`, `point?` (default: the bodies' middle) | Uniform scale in place; a factor with units is refused | `factor`, `point` |
| `model.combine` | `target`, `tools` (≥ 1, not the target), `operation?` (`join` default, `cut`, `intersect`), `keep_tools?` | Combine; the target keeps its id, the tools are consumed unless `keep_tools`; `new` is refused (Combine has no New Body) | `operation`, `keep_tools`, `tools` (old key `targets`), `target` (bodies that exist before the Combine; one made later, consumed or unknown is refused) |
| `model.offset_face` | `distance`, `faces?` | Moves faces along their normals (negative: into the body); the faces around them extend or shrink (planes, cylinders, cones, spheres, tori, B-splines). Faces of a surface body are refused with the reason (use `surface.offset` or `surface.thicken`) and no feature is added, also by `feature.edit` | `distance`, `faces` |
| `model.replace_face` | `target`, `faces?` | The faces take the surface of `target` (a face of another body, a construction or origin plane); the faces around them extend or shrink; follows the target | `target`, `faces` |
| `model.split_face` | `plane` or `line` + `angle?`, `offset?`, `faces?` or `body?` | Splits faces where the plane (moved `offset` along its normal, or through the line at `angle`) crosses them; the body keeps its volume and gains faces with derived names; a plane through a sphere's pole fails at once | `plane`, `line`, `offset`, `angle`, `faces` |
| `model.split_body` | `body?`, `plane?` (default: the selected face or plane) or `line` + `angle?`, `offset?`, `body_name?`, `split_name?` | Cuts a body in two; it keeps the side the plane faces and its name, the other part is a new body named after it (`Body1-split1`); a plane that misses the body fails the feature | `plane`, `line`, `offset`, `angle`, `body_name`, `split_name` |
| `model.silhouette_split` | `direction?` (default Z), `faces?` or `body?` | Splits spheres at the great circle square to the direction and cylinders lying across it along their outline lines (Split Faces Only) | `direction`, `faces` |
| `model.move` | `bodies?`, `translation?` (mm), `axis?`, `axis_origin?`, `angle?`, `copy?` | Move/Copy: rotates by `angle` about the axis, then translates; `copy` (Create Copy) leaves the bodies and adds moved copies as new bodies | `translation`, `angle`, `axis`, `axis_origin` (three numbers each, else refused), `copy` (a flag, else refused) |
| `model.align` | `from`, `to`, `bodies?` (default: the body of `from`), `flip?` | Moves bodies rigidly so `from` meets `to`: planes coplanar facing each other (`flip`: the same way), lines and circle axes collinear, points coincident; follows its references | `from`, `to`, `flip` |
| `body.delete` | `body` | Remove: a Remove feature (named "Remove <body>") takes the body out; roll back, undo or delete the feature to bring it back; the Delete key (`edit.delete`) does the same for the selected bodies, one undo step for all | none (a Remove has nothing to change) |
| `model.deform` | `type` (`bend` \| `twist` \| `taper` \| `shear`), `bodies?`, `angle?`, `scale?`, `length?`, `axis?`, `origin?`, `direction?` | Simple deform (bend, twist, taper or shear) in place along an axis; faces become fitted B-splines | `angle`, `scale`, `length`, `axis`, `origin`, `direction` |
| `model.lattice` / `model.lattice_move` | `bodies?`, `divisions?` ([l, m, n], default [2, 2, 2]), `margin?`, `moves?` / `feature`, `moves` ([{index, offset}]), `relative?` | Free-form deformation by a control lattice; `lattice_move` sets (or adds to) control point offsets; an index outside the lattice is refused | `divisions`, `margin`, `moves` |
| `model.pattern_linear` | `direction`, `spacing`, `count`, `bodies?`, `join?` | Rectangular Pattern: `count` instances, the original included, along one direction | `direction` (three numbers, else refused), `spacing`, `count`, `join` |
| `model.pattern_circular` | `count`, `bodies?`, `axis?` (default Z), `axis_origin?`, `total_angle?` (360), `join?` | Circular Pattern: a full turn spaces the instances evenly, a partial one puts the last at `total_angle` | `count`, `total_angle`, `axis`, `axis_origin` (three numbers each, else refused), `join` |
| `model.pattern_path` | `path` (a sketch id, as a number or a string, or {sketch, curves}), `bodies?`, `count?`, `spacing?`, `aligned?`, `join?` | Pattern on Path: along one chain of sketch curves, `spacing` apart or spread end to end | `count`, `spacing`, `aligned`, `join` |
| `model.pattern_variable` | `count`, `bodies?`, `translation?` ([x, y, z] in `i`, `n`), `angle?`, `axis?`, `axis_origin?`, `scale?`, `join?` | Copies placed, turned and scaled by expressions per instance (DeuteriumCAD's own) | the same keys |
| `model.mirror` | `bodies?`, `plane?` (default YZ), `join?` | Mirrored new bodies, or each body joined with its image | `plane`, `join` |
| `material.list` | `category?` | The physical material library (27 materials), the design's own materials and the appearances | |
| `material.assign` | `material` (key or name; `default` clears), `bodies?` | Physical Material of bodies; mass in `body.info` follows the density; one undo step, no timeline feature | |
| `material.appearance` | `appearance` (key or name; `default` clears), `bodies?` | Appearance of bodies, separate from the physical material | |
| `material.define` | `name`, `key?`, `base?`, `category?`, `density?`, `youngs_modulus?`, `poisson?`, `yield_strength?`, `tensile_strength?`, `conductivity?`, `specific_heat?`, `expansion?`, `color?`, `metallic?`, `roughness?`, `opacity?` | A material saved with the design | |
| `config.create` / `config.list` / `config.activate` / `config.set` / `config.suppress` / `config.delete` | `name`, …; `config.set` also `expression` | Configurations (MODIFY > Configurations): named sets of user parameter values and suppressed features; activating one regenerates the design | |
| `config.table` / `config.import` / `config.export` | / `csv?` or `path?` / `directory`, `format?` | The configurations as a CSV design table, read back from one, or every configuration exported as a file | |

## FORM bodies

Freeform bodies from control cages (`cad_subd`): a Form feature holds one
cage per body; its surface is the smooth (Catmull-Clark) limit of the cage,
a bicubic face per cage face, a solid when the cage is closed. Spec:
`docs/behaviour/form.md`; audit: `docs/audits/audit-form.md`.

- A new shape goes into `form` (default: the selected or last Form feature;
  a new Form feature when there is none, when that one is behind the freeze
  bar, or when `new` is set). A `form` that is not a Form feature, or is
  frozen, is an error.
- The MODIFY, SYMMETRY and UTILITIES tools change one cage: `body` (default
  the last) of `form`, at `vertices` (numbers), `edges` (`[a, b]` vertex
  pairs) and `faces` (numbers) as `form.info` lists them: whole numbers
  (`3`, `3.0` or `"3"`). Numbers the cage does not have are refused.
- Lengths are expressions with units (`"2 cm"`, `"2*w"`) and must be
  positive (an angle is refused); face counts are 1 to 500 per side; a form
  body has at most 100 000 faces, counted before a primitive or a
  subdivision is built (so level 3 of a cage of 5000 faces, 320 000 faces,
  is refused: its B-rep would hold a bicubic face for each).
- Every command is one undo step; a refused command leaves no step. A form
  behind the freeze bar refuses edits. An edit that would leave a body with
  no faces is refused; a form that would not regenerate is put back as it
  was and the error says why.
- `symmetry` on the primitives (`length`, `width` or `height`: the frame's
  x, y or z) mirrors later edits about the plane through the shape's
  middle.

| Command | Parameters | Effect |
|---------|------------|--------|
| `form.box` | `form?`, `plane?`, `center?`, `new?`, `size?` [x, y, z] (default 20), `faces_x?` `faces_y?` `faces_z?` (default 2), `symmetry?` | Box cage centred on the plane's origin (or `center`) |
| `form.plane` | `form?`, `plane?`, `center?`, `new?`, `length?`, `width?` (default 20), `faces_x?`, `faces_y?`, `symmetry?` | Flat open sheet |
| `form.cylinder` | `form?`, `plane?`, `center?`, `new?`, `diameter?`, `height?` (default 20), `faces_around?` (even, default 8), `faces_height?` (2), `capped?`, `symmetry?` | Cylinder along the plane's normal; open ends unless `capped`; the surface has the diameter |
| `form.sphere` | `form?`, `plane?`, `center?`, `new?`, `diameter?`, `faces_around?` (8), `faces_height?` (4), `symmetry?` | Sphere with poles (star points); mean surface radius = diameter / 2 |
| `form.torus` | `form?`, `plane?`, `center?`, `new?`, `major_diameter?` (40), `minor_diameter?` (10, smaller), `faces_around?`, `faces_tube?`, `symmetry?` | Torus |
| `form.quadball` | `form?`, `plane?`, `center?`, `new?`, `diameter?`, `faces?` (per side), `symmetry?` | Cube projected onto a sphere: quads only |
| `form.pipe` | `form?`, `sketch`, `curves?`, `diameter?` (5), `faces?` (along, 8), `faces_around?` (8), `new?` | Round cage along the longest chain of the sketch's curves; rings square to the path, carried along it without twisting (a closed path closes the pipe) |
| `form.face` | `form?`, `points` (four [x, y, z]), `new?` | A face; joined to the form's last body where a corner meets it, else a body of its own |
| `form.extrude` | `form?`, `sketch`, `curves?`, `distance?` (non-zero), `faces?`, `faces_height?`, `new?` | Open surface from sketch curves along the sketch normal |
| `form.revolve` | `form?`, `sketch`, `curves?`, `axis_origin?` + `axis?` (default the sketch's y axis), `angle?` (degrees, default 360, at most 360 either way), `faces?`, `faces_around?`, `new?` | Open surface of revolution (closed around at 360) |
| `form.sweep` | `form?`, `sketch`, `curves?`, `path` (another sketch), `faces?`, `faces_along?`, `new?` | The profile carried along the path, turning with it (rotation-minimising frames) |
| `form.loft` | `form?`, `sections` (sketches in order, two or more, all open or all closed), `faces?`, `new?` | Surface through the sections |
| `form.info` | `form?` | Per body: `vertices`, `faces`, `creases`, `corners`, `frozen`, `symmetry`, `open_edges`, `closed`, `counts` |
| `form.edit` | `form?`, `body?`, `vertices?`, `edges?`, `faces?`, `translate?`, `rotate?` (degrees) + `rotate_axis?` (default z), `scale?` (positive), `extrude?` (non-zero) | Edit Form: move, turn and scale the picks about their middle; `extrude` extrudes the faces (or open edges) instead. Frozen vertices stay; symmetry partners follow |
| `form.insert_edge` | `form?`, `body?`, `edges`, `position?` (0..1, default 0.5), `other_side?` | An edge loop beside each edge, through the faces next to it |
| `form.insert_point` | `form?`, `body?`, `edges`, `position?` | A point on each edge, joined by an edge loop |
| `form.subdivide` | `form?`, `body?`, `faces?`, `mode?` (`exact` default, `simple`), `levels?` (1 to 4) | Every face into four: `exact` is a Catmull-Clark step (the shape stays: every vertex keeps its limit position), `simple` splits at the middles (the shape changes); with `faces`, those faces are split once by edge loops through them (Simple: `levels` over 1 and an explicit `mode` exact are refused) |
| `form.crease` / `form.uncrease` | `form?`, `body?`, `edges` | Sharp / smooth edges |
| `form.delete` | `form?`, `body?`, `vertices?`, `edges?`, `faces?` | Removes the faces, the faces of the edges and of the vertices |
| `form.fill_hole` | `form?`, `body?`, `vertices?` (a vertex on the opening; default the first opening), `edges?` | Fill Star: faces round a new centre |
| `form.erase_fill` | `form?`, `body?`, `vertices?` (a vertex inside the form) or `faces?` | Removes the faces (around the vertex) and fills the hole they leave |
| `form.weld` / `form.merge_edge` | `form?`, `body?`, `vertices?` (pairs), `mode?` (`midpoint`, `to_second`), `tolerance?` (default 0.1) | Joins the pairs (an odd number, a single vertex included, is refused), or with no vertices every pair of open-edge vertices closer than `tolerance`; collapsed faces go |
| `form.unweld` | `form?`, `body?`, `edges` | Separates the faces on either side of the edges |
| `form.bridge` | `form?`, `body?`, `vertices` (one on each of two openings of equal length), `faces?` | Faces joining the openings |
| `form.bevel` | `form?`, `body?`, `edges`, `position?` (0.05..0.45) | Edge loops on both sides of the edges |
| `form.slide` | `form?`, `body?`, `edges`, `amount?` (fraction; negative the other way) | Slides the edges across their faces |
| `form.pull` / `form.match` | `form?`, `body?`, `vertices?`/`edges?`/`faces?`, `target` (a body), `pull_type?` (`control_points` default, `surface_points`) | Moves the vertices onto the nearest points of the target, or (surface points) the cage so its surface is there |
| `form.flatten` | `form?`, `body?`, three or more vertices, `plane?`, `edges?`, `faces?` | Onto the plane, else their best fitting plane |
| `form.interpolate` | `form?`, `body?`, `vertices?` (default all), `mode?` (`surface_to_points` default, `points_to_surface`), `edges?`, `faces?` | The surface through the control points, or the control points onto the surface |
| `form.thicken` | `form?`, `body?`, `thickness?` (default 2, non-zero; negative: the other way) | An open form made closed |
| `form.freeze` / `form.unfreeze` | `form?`, `body?`, `vertices?`/`edges?`/`faces?` | Locks / frees vertices against edits |
| `form.mirror_internal` | `form?`, `body?`, `plane?` (default YZ) | Edits of a vertex move its mirror partner; the note counts vertices without one |
| `form.circular_internal` | `form?`, `body?`, `origin?`, `axis?` (default z), `count?` (2 to 64; others refused) | Edits repeat round the axis |
| `form.mirror_duplicate` / `form.circular_duplicate` | as the internal ones; `form.mirror_duplicate` also `body?`, `plane?`; `form.circular_duplicate` also `origin?`, `axis?` | A mirrored copy / `count` − 1 turned copies joined where they meet, symmetry kept |
| `form.clear_symmetry` / `form.isolate_symmetry` | `form?`, `body?` | Symmetry off for the body |
| `form.repair` | `form?`, `body?` | Removes collapsed faces and unused vertices, turns faces to agree: each piece keeps the way most of its faces look (a closed piece faces outward); the note counts the faces removed or turned |
| `form.make_uniform` | `form?`, `body?`, `iterations?` (1 to 100, default 4; others refused) | Relaxes the vertex spacing along the surface; open edges, creases and corners stay |
| `form.convert` | `mesh?` (a closed mesh body) or `form?` | Mesh → new Form feature; else the form's bodies → a Base Feature |
| `form.display_mode` | `mode?` (`box`, `frame`, `smooth`; none: cycle) | Application setting (Ctrl+1 / Ctrl+2 / Ctrl+3 in FORM); headless it only checks `mode` |
| `form.performance` | `on?` (none: toggle) | Application setting: the surface hidden while the cage is edited |

## Text

`sketch.text` sets text in a frame (four construction lines held square) or
along a curve; `sketch.text_edit` changes it, `sketch.text_explode` turns it
into curves. Style arguments: `font`, `spacing`, `align`, `valign`,
`italic`, `bold`, `flip_h`, `flip_v`, `above`, `fit`.

- **Fonts.** Ubuntu Light (default) and Hack come with the application. The
  desktop application and the MCP server also offer the fonts installed on
  the machine by family name (Windows `%WINDIR%\Fonts` and the per-user
  folder, macOS `/System/Library/Fonts`, `/Library/Fonts`, `~/Library/Fonts`,
  Linux `/usr/share/fonts`, `/usr/local/share/fonts`, `~/.fonts`,
  `~/.local/share/fonts`; `cad_api::fonts::install_system_fonts`, registered
  with the kernel as a `cad_sketch::text::FontProvider`, so the kernel crates
  hold no font files and still build for the browser). A family has one face,
  its regular one. A name that is not installed is not an error: the text
  keeps the name (a document made on another machine is not changed), is set
  in Ubuntu Light, and the command returns a `warning` while regeneration
  puts a message on the sketch.
- **Bold** emboldens the outlines (the technique of FreeType's
  `FT_Outline_Embolden`): every point of every glyph contour moves outward by
  3 % of the height along the mitre of its neighbouring directions, the glyph
  shifts so its left edge stays, and the advance grows by the same 6 %. The
  outlines stay closed loops of lines and Bézier splines, so glyph regions
  are still profiles; the result is exact and the same on every machine
  that has the font. It applies to every font, also to a family that has a
  bold face of its own.
- **Picking.** In the Select tool a glyph picks its whole text: hovering
  highlights it, a click selects the text and its frame lines (a text on a
  path selects the text and its path; `select.set` with `texts` does the
  same), `Shift` adds, `Ctrl` toggles, a double-click opens Edit Text, the
  right-click menu offers Edit Text and Explode Text, and Delete deletes
  the text and its frame (a path stays), as one undo step. The text counts as
  selected only while its frame lines (or path) are still selected.

## Cut, copy and paste

`edit.copy`, `edit.cut` and `edit.paste` move sketch geometry through the
clipboard of the session (`Session::clipboard`, a `Clip`), between sketches or
inside one. Only sketch geometry can be copied yet: with a body, face, edge or
feature selected and no sketch entities `edit.copy` and `edit.cut` fail with
"only sketch geometry can be copied yet".

- **What is copied.** `entities` (curves and points of the sketch; default:
  the selection). The points of a curve come with it, a point several curves
  share is copied once, so shared corners stay shared. Every kind of curve is
  copied (lines, circles, arcs, ellipses, splines), with its construction
  flag; geometry projected from the model is copied as ordinary, unlinked
  geometry; the sketch's origin point is never part of a copy (`edit.copy`
  with only the origin fails, next to other entities it is left out). The
  geometry is the *solved* one, parameters applied.
- **Constraints and dimensions.** Those that relate only copied entities are
  kept, with their values, driven and suppressed flags, the expressions that
  drive the dimensions and the places of their texts. A constraint that
  reaches an entity that is not copied stays behind, and so does every fix
  constraint (reported in `notes`): pasted geometry is free to move.
- **`edit.cut`** copies, then deletes with `sketch.delete` semantics (a
  deleted point takes the curves built on it; the origin stays). One undo
  step; undo brings the geometry back and leaves the clipboard alone.
- **`edit.paste`** makes new entities in the target sketch, which may be
  another sketch (`sketch`, default the active sketch; the same coordinates
  in its plane). Without `offset` or `at` the geometry lands where it was
  copied; `offset` moves it by `[dx, dy]` mm; `at` puts the middle of its
  bounding box at `[x, y]` (not together with `offset`). Pasting with neither
  onto geometry that is already there (a copy onto its source) adds a note:
  the copies lie exactly on top of it. The pasted curves and loose points are the selection when
  the target is the active sketch (`selected`). `mapping` lists
  `[copied entity, new entity]` pairs, points included, with the ids the
  entities had in the source sketch; `constraint_mapping` the same for
  constraints. One undo step; a failed paste changes nothing (the usual
  checks of the modify commands apply: an absurd result is refused and the
  sketch must still solve).
- **Texts.** A text goes with its frame (all four frame lines) or the curve
  it is set on: copying them copies the text, `edit.paste` (and
  `sketch.move` with `copy`, `sketch.mirror`, the patterns, which report
  `copied_texts` and `text_parameters`) makes a text bound to the copied
  frame, with the same content and style. Each copy has a height parameter of
  its own, `TextHeight<n>`, defined by the expression behind the original's
  (`4 mm`, `Size * 2`, ...; one that cannot be read in the target document
  becomes the height in millimetres), so editing it changes the copy only.
  Cut and `sketch.delete` release the parameter of a text that goes. A mirror
  of a frame is a mirror image of its text.
- **Expressions.** A pasted dimension keeps the expression that drove its
  original when it can still be read here. One that names a dimension that
  was cut away is dropped with a note and the dimension keeps its value
  (otherwise the sketch would fail to regenerate). A copy pasted into the
  same document keeps following the parameters the original follows.
- **The clip.** `edit.clipboard` summarises it; with `json: true` it returns
  the whole clip, which `edit.paste` accepts as `clip` (and then keeps as the
  clipboard). The serialised form is
  `{"format": "deuteriumcad.sketch-clip", "version": 1, "source": {"sketch", "name"},
  "cut", "geometry": {"sketch": <entities, constraints>, "sources": [[clip
  entity, source entity]], "constraint_sources": [...], "notes": [...]},
  "expressions": [[constraint, "text"]], "labels": [[constraint, [dx, dy]]],
  "text_heights": [[text, "expression"]]}`. The desktop application also puts it on the
  system clipboard as text, which is how `Ctrl+V` pastes between two running
  instances. `document.new` and `document.open` keep the clipboard (copy
  between documents) but make it forget its source.

## Visibility (light bulbs)

Bodies, sketches and construction planes have a light bulb in the browser:
`body.visibility {body, visible}`, `sketch.visibility {sketch?,
visible}` and `feature.visibility {id, visible}` (a sketch or a construction
plane; any other feature has none and the command fails). `visible` is
required. `feature.list`, `feature.get` and `document.info` report `hidden` for
sketches and construction planes, `body.list` for bodies.

- **Display state.** What is hidden is saved with the document (`.cadt`), but a
  light bulb takes no undo step and never changes the model: a hidden sketch
  still drives its extrudes, and nothing regenerates. An undo goes back to the
  visibility the older state had (so undoing an extrude shows its sketch
  again), and deleting a feature forgets its bulb.
- **Hidden sketches** are not drawn in the viewport and their points and
  curves are not snap targets for the other sketches (nor offered by the
  Project tool's picking), though `sketch.project` can still name one of their
  entities. The sketch being edited is always drawn, whatever its bulb says,
  and editing never changes the bulb; once finished the sketch is hidden again
  if its bulb is off.
- **Hidden construction planes** are not drawn and cannot be picked, except
  while the plane of a new sketch is being picked, which lists every plane
  (hidden origin planes included).
- **Auto hide** ("Auto hide sketch on feature creation", on by
  default): `model.extrude` and `model.revolve` hide their sketch when they are
  the first feature built on it, and say so in the result (`hid_sketch`: the
  sketch id). A feature that fails (it stays in the timeline to be fixed)
  leaves the sketch showing; a sketch that is hidden already, or one that a
  second feature uses after the user showed it again, is left as it is. The
  extrude and the hiding are one undo step, so undo and a cancelled extrude
  dialog show the sketch again.
- `preferences.set {auto_hide_sketch}` switches auto hide off or on and returns
  `{"preferences": {"auto_hide_sketch": …}}`; without arguments it only
  returns them. Preferences belong to the session, not to the document; the
  desktop application keeps them (Edit → Preferences) between runs.
- `preferences.set {marking_gestures, marking_slots}` set the marking menu's
  preferences: `marking_gestures` (default `false`) lets a quick right-button
  flick towards a wedge run it instead of orbiting; `marking_slots` is the
  eight wedges of the first ring, clockwise from the top, each a built-in
  item (`repeat`, `press_pull`, `redo`, `hole`, `sketch`, `move`, `undo`,
  `delete`: the defaults) or the name of any command; an empty list
  restores the defaults. A refused call (a wrong count, an unknown name)
  changes nothing.
- The origin's planes and axes also have light bulbs, but only in the desktop
  application's browser: they are window state, not document state, and there
  is no command for them.

## Sketch creation modes

`sketch.line`, `sketch.rectangle`, `sketch.circle`, `sketch.arc`, `sketch.polygon`,
`sketch.slot` and `sketch.spline` take an optional `mode` (case-insensitive, `-` and spaces count
as `_`); without it each takes the arguments it always did. Two results differ from the old commands on purpose: `sketch.slot` now builds a proper stadium with tangent and equal-radius constraints (the caps of the old slot bulged into the slot), and `sketch.spline` really passes through its points. Points are `[x, y]` in sketch
millimetres; angles (`rotation`) are degrees. Sizes (`radius`, `diameter`,
`width`, `minor`) and `rotation` may also be text: a value with a unit or an
expression of parameters (`"10 mm"`, `"0.5 in"`, `"W/2"` with a parameter
`W`, `"45 deg"`; bare text is in the document's units, see
[document-units.md](document-units.md)). It is converted when the command
runs, so the shape gets the value and keeps no link to the text (add a
dimension with `sketch.constrain` and the expression as its value to drive
it); a length given as an angle, or the other way round, is refused. The creation commands return
`entities` (the curves that were drawn, in loop order), `construction` (helper
curves that were marked as construction geometry), `points` (named key points
such as `center`), `constraints` (the ids of the constraints that were added),
`profiles` (the number of closed profiles now in the sketch) and the
regeneration summary. A rejected call changes nothing; an accepted one is one
undo step. As for the modify commands, a shape that would make the sketch
more than a kilometre across (and a hundred times its size) is refused, and
so is one after which a sketch that solved no longer solves.

| Command | `mode` and arguments | Constraints added |
|---------|----------------------|-------------------|
| `sketch.line` | `two_point` (default): `start`, `end`. `midpoint`: `midpoint` the middle of the line and `end` one end; the other end is `end` mirrored through the midpoint (the line runs from `2·midpoint − end` to `end`) | midpoint: a point at the middle (named `midpoint`) tied to the line by a `Midpoint` constraint, so the line stays centred on it; four degrees of freedom remain |
| `sketch.rectangle` | `two_point` (default): `corner1`, `corner2` opposite corners, axis-aligned. `three_point`: `corner1`, `corner2` the ends of the first edge, `corner3` a point on the far edge (sets height and side), any orientation. `center`: `center`, `corner1` a corner, axis-aligned | two_point: horizontal/vertical on the edges. three_point: parallel on both opposite pairs, one perpendicular. center: horizontal/vertical, plus two construction diagonals whose `Midpoint` is the centre point (resizing keeps the centre) |
| `sketch.circle` | `center_diameter` (default): `center`, `radius` or `diameter`. `two_point`: `point1`, `point2` the ends of a diameter. `three_point`: `point1`, `point2`, `point3`. `two_tangent`: `lines` (two line entity ids), `radius` (optional for parallel lines), `hints`. `three_tangent`: `lines` (three ids), `hints` | tangent modes: one `Tangent` per line. Of the up to four solutions the one whose centre is nearest to `hints` (summed distance; default the lines' midpoints) is created |
| `sketch.arc` | `three_point`: `start`, `mid`, `end` (default when `mid` is given). `center_point`: `center`, `start`, `end`, counter-clockwise (default otherwise). `tangent`: `curve` (id of a line or arc), `end`, and optionally `start` (a point near the end of `curve` to continue from; default its end) or `point` (id of that end point entity) | tangent: `Coincident` with the end point and `Tangent` to `curve` |
| `sketch.polygon` | omitted: closed polyline inscribed in the circle of `radius` (`center`, `radius`, `sides`, `rotation`), no constraints. `inscribed`: same arguments, vertices on a construction circle. `circumscribed`: `radius` is the inradius (across flats / 2), `rotation` the angle of the first side's touching point. `edge`: `point1`, `point2` one side, `sides`; built on the left of `point1`→`point2`, or on its right with `right: true`; the first line runs from `point1` to `point2` either way | `PointOnCurve` per vertex on the construction circle and `Equal` between consecutive sides; circumscribed also a construction incircle (concentric) tangent to the first side. Four degrees of freedom remain: centre, size, rotation |
| `sketch.slot` | `center_to_center` (default): `start`, `end` the end-arc centres, `width`. `overall`: `start`, `end` the outermost points of the two ends. `center_point`: `center` the middle, `end` the centre of one end arc. `three_point_arc`: `start`, `mid`, `end` on the centre arc. `center_point_arc`: `center`, `start`, `end` counter-clockwise on the centre arc. All need `width` | `Tangent` between each cap and the straight edges or side arcs it meets. Straight slots: `Equal` cap radii; centre_point: also a construction centre line with `Midpoint`. Arc slots: the side arcs share one centre point (concentric) and the caps are equal by construction (an `Equal` would be redundant); two construction lines run from the centre to the cap centres, to dimension the centre-arc radius and sweep |
| `sketch.ellipse` | `center`, `major` the end of the major semi-axis, and `through` (a point on the ellipse) or `minor` (semi-minor radius); `axis_lines: true` also adds construction lines along both axes (returned in `construction`, major first; the GUI tool always asks for them) | none on the ellipse itself; the axis lines have the centre as their `Midpoint`, are `Perpendicular`, and the minor line ends on the ellipse (`PointOnCurve`): no freedom added, and a dimension on a line (an angle on the major one) drives the ellipse |
| `sketch.spline` | `fit_point` (default): the curve passes through every one of `points`. `control_point`: `points` are the control polygon of a clamped B-spline that touches only its first and last point. Both: `closed`, `degree` (1 to 5, default 3) | none. A closed fit point spline runs smoothly (periodic) through its first point and bounds a profile; a closed control point spline returns to its first point with a corner there. A fit point given twice in a row counts once. (Splines drawn before `mode` existed had their points as control points, whatever the command said; saved documents keep them as control-point splines.) |

Named `points` (entity ids): `center` for circles, arcs, polygons (not the plain
one), slots (centre-point and arc modes), ellipses and the centre rectangle;
`midpoint`, `start` and `end` for the midpoint line;
`major` for ellipses; `start` and `end` for arcs (for `three_point` the points
at the positions you gave, otherwise the counter-clockwise ends); `joint` (the
new arc's point on the curve it continues) and `end` (its free end) for
tangent arcs; `start_center` and `end_center` for slots (for `three_point_arc`
at the positions you gave).

Shapes keep their constraints while their points are dragged (`sketch.move_point`),
but a large jump, or dragging a corner of a three-point rectangle across the
opposite side, can collapse a shape to zero size: drag in small steps, as the
desktop application does.

Constraints on ellipses: `horizontal` / `vertical` on the ellipse fix its major
axis direction, `radius` / `diameter` drive the semi-minor radius, a
`distance` between its centre and major-axis end point drives the semi-major
radius, `concentric` and `point_on_curve` (exact) work as for circles.

Results are JSON. Commands that change the model return a `regeneration`
summary (`evaluated`, `reused`, `failed`, `bodies`, `elapsed_ms`) and the
feature's status; a failed feature stays in the timeline so it can be fixed
with `feature.edit` or removed with `feature.delete`.

Every feature that creates or changes B-rep bodies checks them when it
regenerates: imports and mesh conversions are only reported, forms get the
topology checks without tessellation (they are edited by dragging), and rigid
moves, copies, joints and the direct-modelling snapshot are not checked (they
cannot change a body). Its result has `valid` (no problems on any of them)
and `checks`, one entry per body: `body`, `name`, `valid`, `solid`, `volume`
(mm³, closed solids, see below) and `problems` in words, faces and edges
named as `body.faces` and `body.edges` name them. The checks are the ones of
`inspect.validate`, plus what the operation promises about volumes: a cut,
hole, inward shell or deboss never makes the body larger nor removes more
than its tools hold; a join, rib, web, emboss, mirror join or pattern join
never makes it smaller (nor smaller than a tool, nor larger than its parts
together); an intersection is no larger than the body or the tool; Split Face
keeps the volume; the pieces of Split Body add up to the body and lie on
their own sides of the plane. Volumes are measured on the tessellation with
the cap between each triangle of a curved face and the surface added (which
leaves well under 0.1 % of the chords' error), and compared within a
twentieth of those caps plus a hundredth of the chord tolerance times the
area, over the curved faces that differ between the two sides.

- The feature **fails** (status `error`, the bodies stay as they were before
  it) when a body it made is empty, a solid came out inside out or with the
  centroid of its volume outside its box, or a promise is broken. The
  message says which, e.g. `the result is wrong, so it was not applied: the
  cut made Body1 larger: 1000.0 mm³ before, 1250.0 mm³ after`; `checks`
  still shows what was found.
- Any other problem (parameter curves off their edges, open loops, a face
  pointing into the material or the solid overlapping itself) keeps the
  result: status `warning`, the problems in `messages` and `checks`.
- A promise is not checked against an input that is not a valid solid
  itself; the feature that made that input reported it.

## Sketch solver behaviour

- Every document sketch carries a projected origin point, entity id
  `4294967295` (`Sketch::ORIGIN`), reported with `"reference": true` by
  `sketch.info`. Reference geometry is pinned by the solver: it drives the
  sketch but is never moved by it, and it cannot be deleted.
- `fix` pins every variable of the entity it is applied to: a point, both
  ends of a line, the centre and radius of a circle, the centre and the
  ends of an arc, the control points of a spline. Fixed geometry (and
  projected geometry) holds its points: `sketch.move` and dragging do not
  carry them away. `unfix` removes the fixes of the entities (each must be
  fixed); fixing an entity that is fixed already is refused.
- Geometric constraints take their entities the way the constraint
  tools take their picks (`cad_sketch::constraint_tools`, spec §5.3); a
  wrong entity is refused with what the constraint takes, e.g. "Parallel
  takes two lines (not a circle)":

  | kind | entities, in pick order | makes |
  |------|-------------------------|-------|
  | horizontal_vertical | lines (or ellipse axes), or two points | each line horizontal or vertical, whichever is nearer; the second point lined up with the first, horizontally or vertically |
  | horizontal, vertical | lines (or ellipse axes), or two points | each line horizontal (vertical), or the two points at one height (one above the other) |
  | coincident | two points, or a point and a curve in either order | the points joined, or the point on the line, circle, arc or ellipse (point_on_curve) |
  | point_on_curve | a point and a line, circle, arc or ellipse | the point on the curve |
  | tangent | a line, arc or circle, and an arc or circle | tangency (two lines, ellipses and splines refused) |
  | equal | lines, or arcs and circles: the reference, then any number | each later one equal to the first |
  | parallel | two lines | |
  | perpendicular | two lines, or a line and an arc or circle | for a circle or arc: the line runs through its centre |
  | fix | any entities | each fixed |
  | midpoint | a point and a line or arc, in either order | the point at the middle (the curve is held, the point moves) |
  | concentric | circles, arcs or ellipses: the reference, then any number | each later one about the first one's centre |
  | collinear | lines: the reference, then any number | each later line on the first one's line (lines that meet take one equation, not a redundant pair) |
  | symmetric | two points, two lines or two arcs/circles, then the line of symmetry (in a selection of three the one line is the axis) | mirror images: points, the end points of lines (paired the nearer way), the centres and radii of circles and arcs |

  All constraints of one command are one undo step and are returned as
  `constraints` (the first also as `constraint`).
- `sketch.constrain` solves with the first entity anchored, so the later
  picks move towards the first one. When the sketch can no longer be
  solved after the new constraint, the command rolls back and fails with
  "conflicts with the existing constraints"; `sketch.set_dimension` does
  the same for a value the sketch cannot satisfy. With `redundant:
  "refuse"` (what the application's constraint tools pass) a geometric
  constraint the others already imply is refused as
  well ("would over-constrain the sketch"); the default `"allow"` adds it,
  which the drawing tools' automatic constraints rely on. A new dimension
  is always refused when it would over-constrain the sketch (below), and so
  is an expression that cannot be evaluated.
- `sketch.info` → `solve.under_constrained` lists the entities that still
  have a free degree of freedom; the others are fully constrained (the
  sketch draws them dark).
- Deleting a point with `sketch.delete` also deletes the curves built on
  it, so no curve is left pointing at a missing point.

## Dimensions and model parameters

Dimensions are the constraints distance, point_line_distance,
horizontal_distance, vertical_distance, length, angle, radius, diameter
and concentric_distance (the radius of the second circle or arc minus the
first: the dimension between concentric circles). They follow the sketch
specification (see `docs/behaviour/sketch.md` §6).

- **Labels.** Where a dimension's text sits is stored with the sketch as
  an offset from the dimension's *anchor*: the middle of the measured
  points (of the line for a length), the middle between the point and its
  foot for a point-line distance, the centre for radii, diameters and
  concentric distances, the vertex for an angle (the middle between
  parallel lines). The label follows its geometry. `label: [x, y]` sets
  the offset, `label_at: [x, y]` the position in sketch coordinates (it is
  converted to an offset on the current geometry), `label: "auto"` goes
  back to the automatic placement; `sketch.constrain` places a new
  dimension's label in the same undo step, `sketch.set_dimension` moves
  one (only the display changes: nothing is solved again or rebuilt).
  Dimensions without a label are placed automatically, a fixed distance
  on screen outside the sketch. `sketch.info` reports `label` (the offset,
  null when automatic) and `label_at`; `sketch.scale` scales the offsets
  of the dimensions it scales, and modify tools that replace a dimension
  hand its label to the replacement. For an angle the label's side picks
  which of the two equal sectors is drawn.

- **Driving and driven.** A dimension drives the geometry by default. A
  *driven* (reference) dimension is no equation: it measures the geometry,
  never takes a degree of freedom and never conflicts; its `value` (in
  `sketch.info` and the command results) is always the current
  measurement. `sketch.constrain {…, driven: true}` adds one (no `value`);
  `sketch.set_dimension {constraint, driven: true | false}` toggles it.
  Making a dimension driven drops its expression for good;
  making it driving keeps the last measurement, so nothing moves, and
  fails when it would over-constrain the sketch.
- **Over-constraint.** A new driving dimension the sketch does not need
  (the solver's count of redundant equations grows) or cannot satisfy
  (it conflicts) is not added: the error names the alternative,
  `driven: true` or `driven: "auto"`. With `driven: "auto"` the command
  adds the dimension as driven instead of failing and says so
  (`driven: true`, `over_constrained: true`, `note`); otherwise it is a
  normal driving dimension. Other constraints keep the old rule: only a
  conflicting one is refused. Dimensioning entities that already carry the
  same dimension, without a `value`, returns the existing dimension
  (`existing: true`, nothing added) so a dimension tool edits it.
- **Values.** Without a `value` a new dimension takes the measured value,
  so nothing moves (an angle: the angle between the lines nearest 90°).
  `value` is a number (degrees for angles), an expression, or
  `Name=value`: `Width=50` creates the user parameter `Width = 50 mm`
  (`deg` on an angle; an expression other than a plain number is stored as
  typed) and binds the dimension to `Width`; the name must be new. One
  command is one undo step, parameter included.
- **Zero and negative values.** A driving length, distance, radius,
  diameter or offset dimension is never zero, and only horizontal,
  vertical and concentric distances (signed offsets) may be negative; the
  value box refuses the same. `sketch.constrain` and `sketch.set_dimension`
  refuse such a value or an expression that comes to one, `parameter.set`
  refuses a parameter value that would bring a dimension using it there,
  and a change that would bring another dimension whose expression refers
  to the changed one there is refused too. A dimension added without a
  `value` whose measured value is zero is refused as well (a horizontal
  distance between two points one above the other: use Vertical or
  Coincident instead). Angles take any value. Nothing changes and no undo
  step is left.
- **Orientation.** `distance` and `length` take `orientation`: `aligned`
  (default; a `Distance`, or the `Length` of one line), `horizontal` or
  `vertical` (a `HorizontalDistance` / `VerticalDistance` between two points
  or the ends of one line, ordered so the value is a positive size). The
  kinds `horizontal_distance` and `vertical_distance` still take a signed
  value in pick order.
- **Radius and diameter.** `sketch.set_dimension {constraint, kind:
  "radius" | "diameter"}` switches a radius or diameter dimension of a
  circle or arc (driven ones included): the value halves or doubles, an
  expression `e` becomes `(e)/2` or `(e)*2` (and is unwrapped again on the
  way back), the geometry and the name stay.
- **Names.** Every dimension is a model parameter named `d1`, `d2`, … in
  creation order (a per-document counter: a deleted dimension's name is not
  reused, and names of user parameters are skipped). `sketch.info` reports
  `name`, `driven`, `expression` and `unit` for each dimension. Rename with
  `sketch.rename_dimension` or `parameter.rename`: every expression that
  references the old name is rewritten. Names must be identifiers, not
  units or functions (`mm`, `deg`, `sin`, …), and unique among user and
  model parameters. Modify tools that replace a dimension (a fillet turns
  the lengths of the corner into distances to its virtual sharp) hand the
  name to the replacement.
- **References.** Any expression — another dimension, a feature value such
  as an extrude distance, a user parameter — may use a dimension's name;
  its value is the dimension's length in mm or its angle. A driving
  dimension with an expression is evaluated from it together with the
  user parameters; any other dimension contributes its stored value (the
  set value, or the last measurement of a driven one). Regeneration stores
  measurements back and settles references to driven dimensions, so they
  are current after every command. A feature that references a dimension
  of an earlier sketch depends on that sketch and is recomputed after it.
- **Deleting.** A user parameter that any expression references (another
  parameter, a dimension, a feature value) cannot be removed; the error
  lists the users. A model parameter goes away with its dimension.
- `parameter.list` returns user parameters (`name`, `kind: "user"`,
  `expression`, `value`, `unit`, `display`, `comment`, `error`), then model
  parameters in timeline order: `name`, `kind: "model"`, `expression` (the
  bound expression, or the value as `"40 mm"`), `bound`, `value`, `unit`
  (`mm` or `deg`), `display`, `comment` (always empty), `error`, `sketch`,
  `sketch_name`, `constraint`, `dimension` (the kind, e.g. `Length`) and
  `driven`. Values are millimetres or degrees.

## Project / Include

- `sketch.project {edges: ["body/name"], vertices: ["body/name"], faces: ["body/name"], bodies: ["feature:index"], sketch_entities: [{sketch, entity}]}`
  projects model edges, vertices, faces, bodies and other sketches' entities
  into the active sketch along its normal. The result is *reference*
  geometry: pinned by the solver and refreshed from the model on every
  regeneration (the projection link). Lines stay lines (a segment along
  the normal becomes a point), circles parallel to the plane stay circles or
  arcs, tilted circles become ellipses (edge-on: a segment), everything else
  becomes a fit-point spline through sampled points. A face stands for the
  edges around it and a body for its outline seen along the normal (the
  silhouette for the Bodies filter): the edges between a face turned towards
  the sketch and one turned away from it or seen edge-on, compared at the
  middle of the edge (contour lines of curved faces that are not edges, such
  as the sides of a cylinder seen across its axis, are not found). For both,
  edges seen end-on and edges whose projection lies on top of one already
  made in the same command are left out, so a wall seen from above gives one
  line and a prism its outline once. Each projected curve keeps its own
  edge link. A lost reference is re-resolved from its recorded position when
  possible and reported otherwise ("projection of entity N lost" in the
  sketch feature's messages; the GUI draws it yellow).
- `sketch.intersect {bodies: ["feature:index"], faces: ["body/name"]}`
  (Intersect) creates reference curves where the sketch plane cuts
  whole bodies, or only the given faces (default: the selected bodies and
  faces). Planar faces give lines; cylinders give circles, ellipses or
  lines; spheres, and cones and tori cut across their axis, give circles;
  other surfaces (oblique cones and tori, NURBS) give curves from the
  marching intersector. Edges lying in the plane come out once, so a plane
  on a face gives its outline. Pieces continuing one another on one line,
  circle or ellipse are merged (a box gives four lines, a cylinder one
  ellipse). Open elliptical arcs and marched curves become fit-point
  splines in the sketch. The curves are linked: every regeneration
  sections the body as it is before the sketch and finds each curve again
  by the face it lies on (when the face has several, the curves are shared
  out by distance to the recorded mid points, so projections on one face
  keep to different curves; a body intersected twice links both copies);
  a curve that disappears is reported as a lost projection and keeps its
  last geometry. A plane that cuts nothing is refused.
  Returns the same fields as `sketch.project`.
- `sketch.include {edges: ["body/name"], vertices: ["body/name"], faces: ["body/name"]}`
  (Include 3D Geometry) brings edges, vertices and faces (the edges around
  them) in at their true position. 3D sketches are not supported yet, so
  only geometry lying in the sketch plane is accepted (it is then linked
  like `sketch.project`); out-of-plane geometry is refused with an error
  pointing to `sketch.project`.
- `sketch.break_link {entities?, sketch?}` turns projected, intersected or
  included geometry into ordinary sketch geometry that keeps where the
  model has it now and no longer follows it; without `entities` the
  selection. Ids that are not projected are passed over when at least one
  is; with none projected the call is refused and nothing changes (no undo
  step). One undo step; undo brings the link back.
- `body.edges {body}` lists edges (`name`, `curve`, `start`, `end`, `mid`,
  `closed`) and vertices (`name`, `point`) with the `body/name` references
  the project command and `select.get` use.
- `sketch.info` lists `projections` (`entity`, `points`, `source`).

## AutoConstrain and Fully Define Sketch

Both commands work on the solved geometry of the sketch (the sketch must
solve; a conflicting one is refused) and are one undo step; a run that adds
nothing records none. They add nothing the solver does not accept: each
candidate is added on its own to a copy of the parts of the sketch it
touches, solved, and kept only when the sketch still solves, every equation
it brings raised the rank (the degrees of freedom went down and no redundant
equation appeared) and no point or radius moved more than twice the gap it
closes. So a constraint the existing ones imply is skipped (two horizontal
lines are parallel already; the opposite sides of a rectangle are equal
already), and so is one that conflicts with them (a line held 0.3° off
horizontal by an angle dimension does not become horizontal). The
regenerated sketch is checked again as `sketch.constrain` checks a
dimension; if it no longer solves or has more redundant equations than
before, the command changes nothing.

`sketch.auto_constrain` (AutoConstrain; `finish: true` is Finish
with AutoConstrain, which finishes the sketch even when nothing could be
added and then says so in `note`). Candidates are tested on the geometry as
it was drawn, kind by kind in this order, entities in id order (pairs in
lexicographic order), so the result is deterministic. A gap must also be at
most a quarter of the size (length, radius) of the curves it joins, so a
large tolerance cannot collapse small features; pairs of reference geometry
are skipped.

| Kind | Candidates | Test (`tolerance` mm, `angle` degrees) |
|------|------------|------|
| `coincident` | two points (line and arc ends, free points, centres, the origin) not on one curve and not both centres | within `tolerance` |
| `concentric` | two circles, arcs or ellipses | centres within `tolerance` |
| `midpoint` | a point and a line it does not end | within `tolerance` of the midpoint |
| `point_on_curve` | a point and a line, circle, arc or ellipse, away from the curve's ends | within `tolerance` of the curve |
| `tangent` | a line and an arc, or two arcs, meeting at a shared or coincident end | directions at the joint within `angle` |
| `collinear` | two lines that do not meet | directions within `angle`, every end within `tolerance` of the other line; already parallel lines (both horizontal, say) get the start of the second on the first instead (`point_on_curve`, rule `collinear`) |
| `symmetric` | two points off a construction line | the mirror image of one within `tolerance` of the other |
| `horizontal`, `vertical` | a line or an ellipse's major axis | within `angle` of the axis |
| `parallel` | two lines | directions within `angle` |
| `perpendicular` | two lines that meet (shared or coincident ends, or an end on the other line) | within `angle` of a right angle |
| `equal` | two lines; two circles or arcs | lengths or radii within `tolerance` |

The stronger statement comes first: a coincidence before the tangency at
that joint, collinear and symmetric before the horizontal they imply,
horizontal/vertical before parallel and perpendicular. `kinds` (a list or a
comma-separated string; `horizontal_vertical`, `all`) limits the rules;
`by_kind` counts what each added, `max_move` is the largest distance
anything moved.

`sketch.auto_dimension` (Auto Dimension, fully defining a sketch) dimensions what can
still move, with values measured from the geometry, so nothing moves:

1. Sizes: a circle's diameter, an arc's radius, an ellipse's centre-to-axis
   end distance and minor radius; a horizontal (vertical) line's horizontal
   (vertical) distance, any other line's length. Curves held equal share one
   size.
2. Angles: a line that is neither horizontal nor vertical gets its angle to
   a line it meets (a horizontal or vertical one first), else to the first
   horizontal or vertical line; none when there is no such line.
3. Positions: line ends, centres, arc and ellipse axis ends, spline points
   and free points get horizontal and vertical distances from the datum
   (`datum`, default the sketch origin; a datum point that can move is
   located from the origin first): `baseline` measures every point from the
   datum, nearest first; `chain` measures each from the previous point along
   the axis, outwards from the datum on both sides. An offset within
   `tolerance` of zero becomes an alignment (vertical points for a shared x,
   horizontal points for a shared y), listed in `constraints`.

`entities` limits it to some entities (a curve's size and key points, a
point's position). The dimensions are ordinary driving dimensions: they are
named by the regeneration, can be renamed, set and made driven with
`sketch.set_dimension`. Running it on a fully constrained sketch adds
nothing (`note`).

Cost: the solver is dense, so a trial costs about the cube of the size of the
parts it touches. Separate features stay separate parts, and a sketch of a
hundred-odd entities takes a fraction of a second (both commands); features
tied together (equal sizes across many copies) become one part, and several
hundred such entities take tens of seconds.

## Library (Data Panel)

The Data Panel (`docs/behaviour/data-panel.md`) over plain
storage. A **hub** is a storage location, one tab of the panel: today a
folder on a local disk or a mapped / networked drive (`library.add_hub
{name, path}`; the folder gets a `.deuteriumcad-hub.ron` marker and is used as
is, so an existing share works). A hub holds **projects** (directories with a
`project.ron`), projects hold folders and **designs**; a design is a
`<Name>.cadtd` directory with `design.ron` (its versions) and one `vN.cadt`
document per version, written atomically.

- Paths are `Project/Folder/Name` strings; `hub` defaults to the open
  document's hub, else the only configured hub (several hubs need it).
- `library.save` is **Save**: the first save of a document needs
  `path` and creates `v1`; every later save appends `v(N+1)` with
  `description` (the Version Description) and `milestone` (`true` or a
  milestone name; not on a first save). The document then belongs to that
  design (`document.info` `library`: hub, path, name, version, latest,
  out_of_date) and `document.save` to a plain file is a separate thing
  (`document.open` of a plain file detaches from the library).
- `library.open {path, version?}` loads a version. An older version is **out
  of date**: `library.save` is refused; `library.save_as_latest` writes the
  open document as the newest version (Save As Latest); `library.promote
  {version}` appends a copy of an older version without opening it (Promote)
  and reloads the document when that design is open at its latest.
- `library.set_milestone {version, name}` is Create / Edit Milestone;
  `clear: true` removes the flag. A design row of `library.list` reports
  `latest`, `versions` and whether the latest version is a milestone.
- Trash: `library.trash` moves a folder or design into the project's
  `.trash` (an index keeps the original path), `library.restore` puts it back,
  `library.delete` removes it for good, `library.trash_project` moves a whole
  project to the hub's `.trash`.
- `library.upload {path, file}` stores a `.cadt` file as a new design at
  `v1` (import other formats with `io.import` and save).
- **Google Drive hubs** (`kind: "gdrive"`, feature `gdrive`, on by default in
  the desktop app): the same layout in a folder under My Drive (`root_name`,
  default `DeuteriumCAD Library`; design folders carry their latest version,
  milestone flag and version count in `appProperties`, so a listing needs no
  downloads; trashed items use Drive's own trash with their original path in
  `appProperties`). Sign in once with `library.drive_login {name, client_id,
  client_secret}` (returns the consent URL; the scope is `drive.file`, so
  Google only shows DeuteriumCAD the files it created), open the URL, then
  `library.drive_finish {name}` waits for the browser's redirect on a
  loopback port, keeps the tokens and opens the hub; the application stores
  the returned `refresh_token` and restores the hub at startup with
  `library.add_hub {kind: "gdrive", name, client_id, client_secret,
  refresh_token}`. The OAuth client id and secret come from a Google Cloud
  project (an OAuth client of type Desktop app). A Drive hub whose sign-in
  is missing or failing is still listed by `library.hubs` with `ok: false`
  and the reason. Transport: `ureq` over the operating system's TLS stack.
- Each command is one undo step for the document (open and save change the
  document; the others leave it alone).

## Construct, Inspect, Insert and Select

The CONSTRUCT, INSPECT, INSERT and SELECT panels of the model ribbon, one row
per command. Specs: `docs/behaviour/solid-modify-construct.md`
(chapters 2, 3 and 7) and `insert-svg-dxf.md`; audit:
[`audits/audit-construct-inspect-insert-select.md`](audits/audit-construct-inspect-insert-select.md).

### Construction geometry

Every construction command adds one timeline feature (`Plane1`, `Axis1`,
`Point1`, `UCS1`, ... in creation order) and returns it as `feature`: a plane
has `plane` (`origin`, `x`, `y`, `normal`), an axis `axis` (`origin` the start
of the drawn segment, `direction`, `end`), a point `point`; all to a micrometre.
The result follows its inputs: edit an input or a distance with `feature.edit`
(or change the body it reads, or a parameter) and everything built on it
follows. A construction feature is one undo step; its light bulb is
`feature.visibility`.

An **input** (the `geometry` parameters below) is one of: `"origin"`; an origin
axis `"X"`, `"Y"`, `"Z"`; an origin plane `"XY"`, `"YZ"`, `"ZX"`; the id of a
construction plane, axis or point; `"body/name"` (a face, edge or vertex, as
`body.faces` and `body.edges` print them); `[x, y, z]` (a fixed point); or an
object `{face|edge|vertex: "body/name"}`, `{sketch, entity}`, `{point: [x, y, z]}`,
`{feature: id}`, `{plane: ...}`. An input left out is taken from the selection
(faces, then edges, then construction features, in that order).

Lengths accept expressions with units (`"2*w + 1 in"`), angles are degrees
(`30`, `"30 deg"`, `"0.5 rad"`). `type` of the path commands is `proportional`
(default: `distance` is a fraction of the path, 0 to 1 and beyond) or
`physical` (`distance` is a length in mm); past either end of an edge the path
continues straight along the end tangent. The path of an axis (`"X"`, a
construction axis) has no end: its `distance` is always a length from its
origin (the start of the segment drawn, for a construction axis).

A command that cannot build its feature (collinear points, parallel planes,
the wrong kind of face) answers with the reason and **keeps the failed feature
in the timeline** with status `error` so it can be edited (`feature.edit`) or
removed (`feature.delete`, or one `document.undo`); the desktop dialogs remove
it for you.

| Command | Parameters | Result |
|---------|------------|--------|
| `model.plane_offset` | `distance?` (0), `base?` (plane or planar face; XY by default), `to?` (a point: the plane passes through it, `distance` then moves it on) | Plane parallel to the base |
| `model.plane_angled` | `line?` (straight edge, sketch line, axis), `angle?` (0) | Plane through the line, turned from the line's reference plane (an edge's first planar face, the sketch of a sketch line). The older form takes `base`, `axis_origin`, `axis_dir` |
| `model.plane_tangent` | `face?` (cylinder, cone, sphere, torus), `angle?`, `reference?` (a point it touches through, or a plane it is parallel to at 0 deg) | Plane tangent to the face, the touching line turned about the face's axis |
| `model.plane_midplane` | `a?`, `b?` (planes, planar faces) | Halfway between parallel planes, else the bisector through the wedge |
| `model.plane_perpendicular` | `face?`, `at?` (a point; the middle of the face), `plane_direction?` (`u`, `v`), `distance?` | Plane square to the face at the point, holding its U or V direction, moved along its own normal |
| `model.plane_two_edges` | `a?`, `b?` (straight edges, sketch lines, axes) | Plane holding both; refused when they are skew |
| `model.plane_three_points` | `points?` (three inputs) | First point the origin, second sets X; refused when in line |
| `model.plane_along_path` | `path?`, `distance?`, `type?` | Plane normal to the path at the distance |
| `model.ucs` | `origin?`, `z_axis?`, `x_axis?` (edges, axes, faces, planes), `angles?` `[x, y, z]` degrees about its own axes in that order, `offsets?` `[x, y, z]` along its own axes | A frame; its XY plane is a plane everywhere (sketches, offsets) |
| `model.axis_cylinder` | `face?` (cylinder, cone, torus, sphere face, or a circular edge) | The axis of the surface |
| `model.axis_perpendicular` | `face?`, `at?` | Normal to the face through the point projected on it |
| `model.axis_two_planes` | `a?`, `b?` | Where the planes meet; refused when parallel |
| `model.axis_two_points` | `a?`, `b?` | Through both; refused when they coincide |
| `model.axis_edge` | `edge?` (straight edge, sketch line, axis; a circular edge gives its axis) | Along the edge |
| `model.point_vertex` | `point?` | At a vertex, sketch point or location |
| `model.point_two_edges` | `a?`, `b?` | Where the lines (extended) cross; refused when parallel or skew |
| `model.point_three_planes` | `planes?` (three inputs) | Where they meet; refused when they share a line |
| `model.point_center` | `entity?` (circular edge, sketch circle or arc, sphere or torus face) | The centre |
| `model.point_edge_plane` | `edge?`, `plane?` | Where the line (extended) pierces the plane; refused when parallel |
| `model.point_along_path` | `path?`, `distance?`, `type?` | The point along the path |

### Inspect

Measure and Interference change nothing and take no undo step. An analysis is
an item of the design's Analysis folder (saved with the design, one undo step
per command, named `Zebra1`, `Draft1`, ...); each creating command takes
`bodies` (default: the selected bodies, else every visible body) and answers
with the analysis (`analysis` id, `name`) and what it shows in numbers.

| Command | Parameters | Result |
|---------|------------|--------|
| `inspect.measure` | `a`, `b?` selections: `{entity, sketch?}`, `{vertex\|edge\|face: "body/name"}`, `{body}`, `{point: [x, y, z]}` | Per selection `kind`, `position`, `length`, `radius`, `diameter`, `center`, `area`, `loop_length`, `volume` (mm, mm2, mm3); for two: `distance` (minimum, mm) with the closest `points` and their `delta`, `angle` (degrees, lines and planes), and for two circular selections `center_distance`, `min_distance`, `max_distance`. The closest points are found on a coarse tessellation (a tree search over its triangles) and moved onto the exact surfaces and edge curves, so the distance of curved geometry is exact; areas and volumes of curved faces and bodies come from the tessellation (a sphere's area comes out about 0.2 % short, its volume about 0.5 %) |
| `inspect.interference` | `bodies?` (default selected, else every visible), `coincident?` | `interferences` (`bodies`, `volume`, `coincident` for touching pairs), `failed` (pairs the kernel could not intersect, with the reason: mesh bodies, or a sphere that overlaps a box, a cylinder or another sphere, where the kernel's boolean answers with an empty body), `pairs_checked`, `message` ("No interferences detected." when clear). Bodies are tessellated once and the pairs whose boxes meet are intersected in parallel; bodies that only touch (even along part of a face) are not an overlap, and a pair the kernel cannot settle is listed under `failed`, never passed over |
| `inspect.zebra` | `direction?` (`vertical`, `horizontal`), `repeats?` (1-100, 20), `opacity?` (percent, 100), `locked?`, `bodies?` | Stripes on the faces |
| `inspect.draft` | `direction?` (pull, +Z), `low?`, `high?` (degrees, -2 and 2), `opacity?`, `bodies?` | `positive_draft_area`, `insufficient_draft_area`, `negative_draft_area` (mm2) |
| `inspect.curvature_map` | `mode?` (`gaussian`, `principal_minimum`, `principal_maximum`), `scale?`, `opacity?`, `bodies?` | `min_curvature`, `max_curvature`, `min_gaussian`, `max_gaussian` (1/mm), `smallest_concave_radius` |
| `inspect.isocurve` | `lines?` (`both`, `u`, `v`), `count?` (1-100, 8), `bodies?` | u/v parameter lines of the faces |
| `inspect.environment_map` | `bodies?` | Reflect a sky on the faces |
| `inspect.accessibility` | `direction?` (+Z), `both?`, `opacity?`, `bodies?` | `reachable_area`, `unreachable_area` (mm2) for a tool coming from the direction |
| `inspect.minimum_radius` | `radius?` (1 mm), `opacity?`, `bodies?` | `area_tighter_than_radius`, `smallest_concave_radius` |
| `inspect.section` | `plane?` (`XY`, `XZ` or `ZX`, `YZ`) or `origin?`+`normal?`, `offset?` (along the normal), `flip?`, `hatch?`, `bodies?` | `section_area` (mm2) of the cut |
| `inspect.center_of_mass` | `bodies?` | `center_of_mass` and `volume` (uniform density, the bodies' volumes added) |
| `inspect.deviation` | `reference?` (default the first mesh body), `bodies?`, `tolerance?` (mm, default 0.1 % of the reference's size), `opacity?` (percent) | A Deviation analysis: the covered bodies (not the reference) are coloured by their signed distance from the reference body: green within `tolerance`, yellow to red outside the reference, cyan to blue inside, saturated at three tolerances. Answers with `bodies_from_reference` (the covered bodies' points against the reference) and `reference_from_bodies` (the reference's points against the covered bodies), each with `max`, `mean`, `rms`, `within` (share within the tolerance, 0-1) and `points`. A reference that is not a body, a tolerance that is not positive and, without `reference`, a document with no mesh body are refused |
| `inspect.curvature_comb` | `edges?` (`"body/name"`; default the selected edges), `density?` (2-100, 30), `scale?` | Each edge's `max_curvature` |
| `inspect.analysis_list` | | The Analysis folder with each item's settings |
| `inspect.analysis_edit` | `analysis`, the settings of its kind, `bodies?` | Changes it and answers with the numbers again |
| `inspect.analysis_visibility` | `analysis`, `visible?` (true) | Its light bulb |
| `inspect.analysis_delete` | `analysis` | Removes it |
| `inspect.validate` | `bodies?` (default selected, else all) | Per body `ok` and `problems` in words (topology, pcurves, closed shells; for closed solids also a positive volume, the volume's centroid inside the body's box and every face pointing out of the material; mesh bodies: open and non-manifold edges, degenerate triangles) |
| `inspect.compare` | `a?`, `b?` (default the two selected) | `added` (only in b), `removed` (only in a), `volume_a`, `volume_b`, `same` |
| `inspect.feature_stats` | | Regeneration time per feature, slowest first, and the total |
| `sensor.add` | `quantity?` (`mass` g, `volume`, `area`, `distance` between two bodies), `bodies?`, `name?`, `min?`, `max?` | A sensor re-evaluated after every change; `alert` when outside its limits |
| `sensor.list` / `sensor.delete` | / `name` | Every sensor's `value`, `unit`, `alert`; remove one |
| `feature.dependencies` | `id` | What the feature reads (`parents`) and what reads it (`children`), each with the reason |

### Insert

| Command | Parameters | Result |
|---------|------------|--------|
| `model.derive` | `path` (a `.cadt`) | The visible bodies of another design as an Import-like feature (no history, no link back) |
| `insert.canvas` | `path` or `base64` (+`name`), `plane?` (XY by default, or a face), `width?` (100 mm), `offset?`, `angle?`, `opacity?` / `opacity_percent?`, `flip?`, `through?` | A reference image on a plane; PNG and JPEG |
| `insert.decal` | `path` or `base64`, `face?`, `width?`, `offset?`, `angle?`, `opacity?` / `opacity_percent?`, `flip?`, `name?` | An image on a face, following it |
| `io.import` | `path`, `as_solid?` | STEP, STL, OBJ, 3MF into an Import feature (mesh bodies stay meshes) |
| `sketch.inspect_drawing` / `sketch.import_drawing` | see the Insert SVG / Insert DXF section of the user guide; `plane?` makes a new sketch in the same undo step; `sketch.inspect_drawing` also `path?`, `data?`, `format?`, `units?`, `mm_per_unit?`, `dpi?`, `scale?`, `fit_width?`, `fit_height?`, `stretch_x?`, `stretch_y?`, `skew_x?`, `skew_y?`, `rotate?`, `mirror_x?`, `mirror_y?`, `anchor?`, `at?`, `join_tolerance?`, `layers?`, `include_hidden?`, `remove_duplicates?`, `find_crossings?`, `max_issues?`; `sketch.import_drawing` also `construction?` | SVG and DXF curves in a sketch, with the profiles and every problem found |

### Select

| Command | Parameters | Result |
|---------|------------|--------|
| `select.set` | `bodies?`, `features?`, `faces?`, `edges?` (`"body/name"`), `entities?`, `texts?`, `mode?` (`replace` default, `add`, `remove`, `toggle`) | Replaces the selection, or adds the named things to it, takes them from it or toggles each (the desktop's click, Shift+click and Ctrl+click). Everything named must exist; a refusal leaves the selection as it was |
| `select.all` | `kind?` (`bodies`, `faces`, `edges`; in a sketch `entities`) | Every visible body (`Ctrl+A`), or every face or edge of the visible bodies, or every entity of the active sketch |
| `select.invert` | | The visible bodies (sketch entities) that were not selected, and only those |
| `select.clear` / `select.get` | | Deselect everything; the selection, with `summary` ("1 face, 2 edges") |
| `select.chain` | `edges?` (default: the selected edges), `mode?` (`replace`, `add`, `remove`) | Tangent Chain: the edges and every edge that continues one of them smoothly through a vertex (a line, the arc of a round, the line after it), the given edges first |
| `select.loop` | `edge?` (default: the first selected edge), `face?` (default: a selected face the edge bounds, else its first face), `mode?` | The closed ring of edges around the face along the edge, starting with it (the desktop's double-click on an edge); refused when the edge does not bound the face |
| `select.tangent_faces` | `faces?` (default: the selected faces), `mode?` | The faces and every face reached across smooth edges (the same normal on both sides): a round and the faces it blends into |
| `select.feature_faces` | `faces?` or `feature?` with `body?`, `mode?` | Every face the feature that made a face made, on its body (or every face `feature` made on `body`, or on every body) |
| `select.body_faces` | `bodies?` (default: the bodies of the selection), `mode?` | Every face of the bodies |
| `edit.delete` | `surface?` (the SURFACE tab's Delete), `dependents?`; in a sketch the arguments of `sketch.delete` | The Delete key by what is selected: in a sketch its geometry (`sketch.delete`); features, refused naming the features that depend on them unless `dependents` (then those go too); bodies a Remove feature each (`body.delete`); faces of a surface body, or any face with `surface`, a Delete Face feature per body (no healing; a solid becomes a surface body); a solid's face without `surface` is refused (no healing Delete Face yet) naming the alternatives; only edges are refused. One undo step; a refusal changes nothing. Returns `features`, `bodies`, `face_features` |

## Assemble (components, joints, motion)

The ASSEMBLE panel of the model ribbon and the freeze bar, one row per
command. Spec: `docs/behaviour/assemble.md`; audit:
[`audits/audit-assemble.md`](audits/audit-assemble.md).

A component holds bodies: the ones placed in it (`component.create`,
`component.edit`) and the ones that features made while it was active. A body
is in one component at most; one placed in another component, or taken out,
leaves the first. A component is given by its name or its id. Joints, joint
origins and rigid groups are timeline features, so `feature.edit`,
`feature.suppress`, `feature.delete`, rollback and undo apply to them. A joint
moves the bodies of its component, and of the components rigidly grouped with
it, that exist where the joint is in the timeline (it follows the components
when they change); a grounded component is never moved. Geometry inputs
(`origin`, `target`, `at`) are as in
[Construction geometry](#construction-geometry): `{"face" | "edge" | "vertex":
"body/name"}`, `"body/name"`, a plane or axis name (`"XY"`, `"Z"`), `[x, y, z]`,
or the id of a construction feature or of a joint origin. Joint `type` is
`rigid` (the default of Joint), `revolute` (the default of As-built Joint),
`slider`, `cylindrical`, `pin_slot`, `planar` or `ball`; its main value is an
angle, or a distance for `slider` and `planar`. A command refused for its
arguments changes nothing and records no undo step; a joint or joint origin
that is accepted and then fails to evaluate stays in the timeline as a failed
feature, to be edited.

| Command | Parameters | Effect |
|---------|------------|--------|
| `component.create` | `bodies?` (default: the selected bodies), `name?` (default `Component<n>`) | A component holding the bodies, taken out of any other component; with none it is empty and becomes the active component, which takes the bodies of the features made next. Names are unique and not empty |
| `component.list` | | `components` (`id`, `name`, `grounded`, `active`, `bodies`) and the `active` id |
| `component.activate` | `component?` (id or name; `null` activates the whole design) | The active component takes the bodies of the features made next |
| `component.edit` | `component?` (default: the selected body's), `name?`, `grounded?`, `add_bodies?`, `remove_bodies?` | Renames, grounds (joints no longer move it; a joint already moving it holds it still and warns) or changes its bodies: added ones leave their component, removed ones end up in none |
| `component.delete` | `component?` | Removes the component; its bodies stay, outside any component, and its joints keep moving them. Contact sets forget it |
| `assemble.joint` | `origin` (on the component to move), `target`, `type?`, `angle?`, `slide?`, `offset?`, `angle2?` (ball), `slide2?` (planar), `flip?`, `limits?` (`[min, max]` of the main value, or `"min, max"`, typed in the document's units), `component?` (default: the origin's) | A Joint feature: the moving component goes so that the origin sits on the target with the faces meeting (`flip`: the same way), then the values move it. Refused when the component, or one rigidly grouped with it, is grounded, or when both origins are on the component that moves. A value outside `limits` is held at the limit and the feature warns |
| `assemble.as_built_joint` | `target` (its z axis is the joint axis), `component?` (default: the selected body's), `type?`, `angle?`, `slide?`, `angle2?`, `slide2?`, `limits?` | A joint where the component already is: nothing moves at zero values |
| `assemble.joint_origin` | `at?` (default: the selected face or edge), `offset?` (along its axis), `angle?` (about it), `flip?` | A Joint Origin feature, drawn as a triad where its component is; joints take it by id and read it where its component is now |
| `assemble.rigid_group` | `components?` (two or more; default: those of the selected bodies) | Components that move together: a joint after the group in the timeline on one of them moves them all. Deleting or suppressing the group frees them |
| `assemble.drive` | `joint?` (default: the selected joint), `value` (degrees or mm, or an expression) | Sets the joint's main value as one undo step. Returns `value` (radians or mm) and `unit`; `held_at_limit` when a limit stopped it; with contact on, `stopped_by_contact` when it stopped where contact components would overlap. A rigid joint, a frozen one and one that follows a motion link are refused |
| `assemble.motion_link` | `joint?`, `lead` (a joint earlier in the timeline; `null` removes the link), `from?` (lead's value, default 360 deg or 10 mm), `to` (this joint's value for it) | The joint's main value is the lead's times `to`/`from`, any motion types that move |
| `assemble.contact` | `mode?` (`off`, `all`, `sets`; default `sets`), `sets?` (lists of two or more components; default: one set of the components of the selected bodies) | Enable All Contact stops any two components; Enable Contact Sets only the components of the same set. Contact is checked while driving and in motion studies, not while dragging. Touching faces are not contact; neither is a pin in a clearance hole |
| `assemble.motion_study` | `joint?`, `from?`, `to?` (default 0 to 360 deg or 0 to 10 mm), `steps?` (default 12, 1 to 360) | `steps + 1` samples with `value`, `actual` (the value the joint takes: a limit holds it), `held`, `ok` and `contact`. The design is left as it was and no undo step is recorded. A frozen joint is refused |
| `timeline.freeze` | `feature?` (last feature to freeze), `count?`, `off?` | Moves the freeze bar: features up to it keep their results and are not regenerated or edited until thawed; `off` (or count 0) thaws all |
