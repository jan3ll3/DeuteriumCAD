# Behaviour specification: Generative Design

The source of truth for DeuteriumCAD's Generative Design (SIMULATION >
Generative Design, `generate.design`). It records how the Generative
Design workspace sets up, runs and explores a study, then maps it onto
DeuteriumCAD, which designs one outcome on the local voxel solver (`cad-sim`)
instead of many in the cloud.

Statements marked (to verify) are provisional: settle them before a test
pins them down. Quoted labels are the exact UI strings.

## 1. Where it lives

- Generative Design is its own workspace, chosen from the workspace
  switcher. Its workflow has three stages: edit the model, set up the
  study, then generate and explore outcomes.
- One tab, "Define", with the panels Study, Edit Model, Design Space,
  Design Conditions, Design Criteria, Materials, Generate, Explore,
  Inspect and Select.
- "Edit Model" is a contextual environment with the modelling tools, where
  preserve, obstacle and starting-shape bodies are made.
- Entering the workspace opens "New Generative Study"; picking
  "Structural Component" and "Create Study" gives a browser node
  "Study 1 - Structural Component". A generative model holds several
  studies; a study holds its objectives, materials and criteria.
- Browser: the study node holds "Preserve Geometry", "Obstacle Geometry",
  "Load Case1"… (each with "Constraints" and "Loads"), "Objectives" and
  "Manufacturing" (with "Materials"). Hover shows an edit icon.
- "Study Settings": an outcome-resolution slider from "Low" (faster) to
  "High" (more detail); the default is 40 of 100 (to verify).

## 2. Design space

- "Design Space" panel: "Preserve Geometry", "Obstacle Geometry",
  "Starting Shape", "Symmetry Plane", "Obstacle Offset".
- Each opens a dialog with a body selection: pick bodies on the canvas or
  in the browser, then OK; the browser shows the node, editable later.
- Canvas colours: preserve **green**, obstacle **red**, starting shape
  **yellow**; an obstacle offset is semi-transparent red.
- Preserve geometry stays in every outcome unchanged; obstacle geometry is
  space the outcome keeps out of; the starting shape is an optional first
  body (one per study) that must touch every preserve. A body with no type
  takes no part.
- "Obstacle Offset": a positive "Distance" grows chosen obstacle bodies
  (one offset per body); the model is untouched.
- "Symmetry Plane": construction planes, several allowed, mutually
  orthogonal for Unrestricted; preserves and obstacles must be symmetric
  about them.
- A body is one geometry type at a time (choosing it as an obstacle stops
  it being a preserve). (to verify)

## 3. Load cases: constraints and loads

- A load case is a set of constraints and loads acting together; at least
  one is required; several can be cloned and edited ("Clone Load Case",
  double-click to activate).
- Constraints and loads go on **preserve geometry only**, and a face, edge
  or vertex cannot carry both a load and a constraint.
- "Structural Constraints", "Type": "Fixed" (faces, edges or vertices;
  "Ux", "Uy", "Uz" all on by default), "Pin" (cylindrical faces), 
  "Frictionless" (faces, normal only), "Remote". Fixed constraints show as
  **padlock** glyphs; double-clicking one edits it.
- "Structural Loads", "Type": "Force" (faces, edges or vertices; "Force
  Per Entity" with several), "Pressure" (always normal, "Flip
  Direction"), "Moment", "Bearing load", "Remote force", "Remote moment".
- Direction ("Direction Type"): "Normal" (perpendicular to the target),
  "Angle (delta)" ("X Angle", "Y Angle", "Z Angle" from a "Reference",
  by default the first selected entity; "Select" changes it), "Vectors
  (x,y,z)" ("Fx", "Fy", "Fz"). "Flip Direction" reverses; a negative
  magnitude does too.
- A force shows as **blue arrows** whose direction follows the sign.
- Gravity is a load of every load case, on by default, toggled in the
  browser.

## 4. Design criteria

- "Objectives and Limits": objective "Minimize Mass" or "Maximize
  Stiffness" (one).
- Limits: "Safety Factor" (yield over the largest von Mises stress, for
  example 2.00), "Mass Target" (required with Maximize Stiffness, only
  there), "Modal Frequency", "Displacement" (global or local),
  "Buckling". They are goals the solver may miss. Minimize Mass and a
  safety factor of 2.00 are the defaults (to verify).
- Minimize Mass picks its own iteration count and keeps the stiffest
  result at or over the safety factor.

## 5. Manufacturing and materials

- "Manufacturing": at least one method; "Unrestricted", "Additive" and
  "Milling" ticked by default; also "2-axis Cutting" and "Casting". Each
  method gives its own outcomes; Unrestricted is the baseline.
- "Study Materials": materials from the libraries dragged into "In This
  Study", per method; a new study holds AlSi10Mg. Each material gives its
  own outcomes.

## 6. Pre-check, Generate, progress

- "Pre-check" (optional) colours the Generate icon: red (cannot
  generate), yellow (can, review), green (ready). Errors: fewer than two
  preserves, no material, no constraint or no load on a preserve, a
  starting shape that misses a preserve. Warnings: a missing body or a
  load or constraint whose face is gone. The message wording is not
  fixed. The binding minimum is two preserves, not one.
- "Previewer": a quick preview after a ready Pre-check, Unrestricted and
  one material.
- "Generate" lists studies with their status and the cloud cost; the run
  is in the cloud and may continue with the application closed.
- "Job Status": status per study (processing, "Complete", "Failed");
  "Cancel" works until the first iteration of an outcome exists.
- Outcomes appear as they arrive; no run time is promised.

## 7. Explore

- "Explore Generative Results" opens once a run completes; views:
  thumbnails (with an iteration bar), properties, scatter plot, table.
- An outcome reports volume, mass, maximum von Mises stress, minimum
  safety factor and maximum displacement; status "Converged" or
  "Completed".
- Outcome View: "Model View", "Transparent View", "Stress View" (red where
  the safety factor is under target), "Design Preview"; the iteration bar
  scrubs through iterations.
- "Design from Outcome" (button "Create design") makes a design from an
  outcome in the cloud; the result is an editable form (subdivision)
  body.

## 8. DeuteriumCAD mapping

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| Workspace, Define tab | SIMULATION > STUDY > Generative Design opens the study window | PARTIAL (one window, no workspace) |
| Preserve Geometry (green) | window field "Preserve Geometry" (`preserves`), green tint on the canvas | OK |
| Obstacle Geometry (red) | field "Obstacle Geometry" (`obstacles`), red tint | OK |
| A body is one type | picking a preserve as an obstacle moves it | OK |
| Starting Shape, Symmetry Plane, Obstacle Offset | `space` (a body to design inside) via the command only; no symmetry, no offset | GAP |
| Design space size | box around the preserves grown by "Margin" (`margin`, Auto = a fifth of their size) | DeuteriumCAD's own |
| Load cases | one load case | GAP |
| Constraints/loads on preserves only | the face fields refuse faces of other bodies; Pre-check names one gone off a preserve | OK |
| A face takes a load or a constraint | refused with a message | OK |
| Fixed (padlock) | field "Fixed" (`fixed`), amber faces with padlocks; Ux/Uy/Uz always all | PARTIAL |
| Pin, Frictionless, Remote | — | GAP |
| Force, Normal / Vectors / Flip | "Load n" rows: "Normal" (`direction: "normal"`), "Vectors" (`force`), "⇅ Flip" (`flip`); blue arrows with the magnitude | OK |
| Angle (delta) from a Reference | "Along": a planar face's normal or a straight edge (`direction: "body/name"`), no angles | PARTIAL |
| Pressure, Moment, Bearing, Remote | — | GAP |
| Gravity | — | GAP |
| Objectives | Maximize Stiffness for a mass target ("Mass target", `volume_fraction` of the design space) | PARTIAL |
| Safety Factor limit | reported (`safety_factor`), a warning under 1, not a target | PARTIAL |
| Manufacturing | Unrestricted only | PARTIAL |
| Study Materials | "Material": from the first preserve or one from the library (`material`) | PARTIAL (one) |
| Study Settings resolution | "Resolution" (`resolution`, elements along the longest side) and "Iterations" | OK |
| Pre-check | a line over Generate: what blocks it (red), a warning, or "Ready"; Generate is off until ready | OK |
| Generate in the cloud | Generate designs on another thread on this machine; the window stays live | DeuteriumCAD's own |
| Job Status, Cancel | a progress bar ("Optimizing: iteration 12 of 25 · 8 s") and Cancel at any iteration; nothing is added when cancelled | OK |
| Outcomes, Explore | one outcome: a mesh body in the timeline (a Generative feature), selected; mass, stress, displacement, safety factor in the window and the status bar | PARTIAL |
| Design from Outcome | "Convert to B-rep" (`mesh.convert`, subdivision: B-spline faces) | PARTIAL (no form-body history) |
| Edit a study | double-click the Generative feature: the window opens with its inputs; Generate again edits it | OK |

## 9. Gap list, in order

1. Several load cases; gravity as a load.
2. Starting shape and symmetry planes in the window; obstacle offset.
3. Pin and Frictionless constraints; pressure and moment loads.
4. Minimize Mass with a safety-factor target (a search over the mass
   target); a displacement limit.
5. Several outcomes (materials, mass targets) to compare, with an
   iteration scrubber.
6. Manufacturing constraints: minimum member size, additive overhang,
   2.5-axis and 3-axis milling directions.
7. A Pre-check that also runs the setup (elements touching each fixed
   face and load) before Generate.

## 10. Acceptance

- GD-01 Given bodies selected, when SIMULATION > Generative Design is
  clicked, then the window opens with them in Preserve Geometry, the next
  empty field active and the status bar saying what it wants. (met:
  `cad-app` `sim_ui::tests::gd_01_*`)
- GD-02 Given the window, when the user clicks a body in the viewport with
  Preserve Geometry active, then the body joins it (a click anywhere on it,
  face or edge), is tinted green, and a second click removes it; with
  Obstacle Geometry active a body is tinted red and leaves the preserves.
  (met: `gd_02_*`)
- GD-03 Given Fixed active, when a face of a preserve is clicked, then it
  is held, tinted amber with a padlock; a face of a body that is not a
  preserve is refused with a message, and so is a loaded face. (met:
  `gd_03_*`)
- GD-04 Given + Force, then a load row is added with its face field active;
  its faces get blue arrows pointing along the force with its magnitude;
  Normal pushes into the face, Flip reverses it, Along takes a planar face
  or a straight edge, Vectors takes X, Y, Z. (met: `gd_04_*`; command
  `cad-api` `tests::generative::load_directions_*`)
- GD-05 Given an incomplete study, then Generate is off and the line above
  it names the first missing input (preserves, Fixed, a load, a load's
  faces or direction). (met: `gd_05_*`)
- GD-06 Given a ready study, when Generate is clicked, then the frames go
  on while it designs (no frame waits for the solver), a progress bar
  counts the iterations and Cancel stops it with nothing added. (met:
  `gd_06_*`)
- GD-07 Given a finished design, then one undo step adds the Generative
  feature, its outcome body is drawn and selected, and the window reports
  mass, maximum stress and safety factor; Convert to B-rep makes a solid of
  B-spline faces from it. (met: `gd_07_*`)
- GD-08 Given the outcome designed on another thread, then the feature's
  regeneration takes it instead of designing again, and gives what a
  regeneration alone gives. (met: `cad-doc`
  `tests::generative::an_outcome_designed_elsewhere_is_taken_as_is`)
- GD-09 Given a Generative feature in the timeline, when it is edited
  (double-click), then the study window opens with its inputs and Generate
  edits it, in the background too. (met: `gd_09_*`)
- GD-10 Given the defaults (resolution 32, mass target 0.2, automatic
  margin) on the three-pad wall bracket, then a run finishes in under 10 s
  in a release build on a desktop and the outcome is a bracket of a few
  hundred grams, not a block around the preserves. (met: 5.9 s, 285 g;
  `cad-sim` ignored test `time_the_wall_bracket_at_the_defaults`)
