# Kernel notes for contributors

## Conventions

- Surfaces: `S(u, v)`, normal `S_u × S_v`. Cylinder/cone/sphere/torus use the
  ISO 10303-42 parameterisations (angle `u` about the frame `z`).
- Curves: circles are parameterised by angle from the frame `x` about `z`;
  lines by arc length from `origin`; polylines by segment index plus fraction;
  NURBS by their knot vector.
- Edges run from `start` (at `interval.t0`) to `end` (at `interval.t1`).
  Coedges reference an edge with `forward`; their pcurve shares the edge's
  parameterisation regardless of direction.
- Outer loops are counter-clockwise about the face normal; holes clockwise.
  In parameter space this means positive area when `same_sense == outer`.

## Pcurves and periodic surfaces

`fit_pcurve_hinted` returns exact pcurves for analytic pairs and fitted
B-splines otherwise. The `hint` is the parameter-space point where traversal
of the coedge starts, which selects the periodic branch; loops must be
continuous in parameter space. Seam edges appear twice in a loop, on
branches one period apart. Poles need degenerate edges whose pcurve spans
the gap.

A fitted pcurve projects a few hundred points of the edge onto the surface.
On a B-spline surface each projection is a Newton step from the previous
point; the global grid search behind it runs only when that step lands off
the surface, and its grid is evaluated once per face (`SeedGrid`,
`Body::face_pcurves`). The fit first tracks 65 points along the edge with
that fallback, then samples the curve from the nearest tracked point
(`Surface::closest_point_from`) and runs the global search only for a
sample that lands farther off the surface than the tracked points around
it. The
Newton search (`NurbsSurface::closest_point_seeded`) takes the Newton step
only where the Hessian of the squared distance is positive definite and a
Gauss-Newton step elsewhere, halves any step that goes uphill, steps the
free parameter alone when the other is clamped at the domain, and stops
when the step on the surface is down to the rounding of the coordinates
(1e-13 of their size). Without these it cycled off strongly curved
patches, crept along domain edges, and wandered in rounding noise, so that
nearly every projection ran its 60 iterations and noisy samples drove fits
to thousands of poles. The
interpolation behind the fit solves a banded system (`linalg::BandMatrix`),
so its memory grows with the point count, not its square. STEP import fits
the pcurves of all faces of a shell in parallel (`Body::loop_pcurves`) and
adds the faces in file order, so the body does not depend on the thread
count (`docs/audits/audit-step-import-quoting.md` has the timings).

## Booleans

1. Face pairs with overlapping boxes intersect in parallel (`ssi`).
2. Intersection curves are imprinted on both faces; coincident faces are
   imprinted against each other.
3. Faces are split into regions (`cad_geom::region`) and classified
   in/out/on by exact ray casting against the other body.
4. Surviving pieces are assembled: vertices and edges merged within tolerance
   (tangent contacts use the loose radius), degenerate pieces dropped.
   A face the other body only touched (all its pieces survive, the same way
   round, and no surviving face uses an edge between them) is kept whole
   (`keep_whole_faces`): a boss standing on a plate's bottom plane leaves
   one bottom face (CB-10 in the spec, still to verify), and Shell can
   open it. Should keeping a face whole open
   the body, the boolean runs again keeping the pieces (only then: a result
   open for another reason is not computed twice).
5. Names: a face of which one piece survives keeps its name; faces left in
   several pieces get `name.split(feature, k)`. Designs saved before this
   rule (and before blend tools were named after their edges) refer to the
   old names; `cad_doc`'s face and edge lookups map a missing old name to
   the face or edge it became (`regen/legacy.rs`: one piece of a chain of
   splits by the same feature, a blend tool's face or edge, or the edge
   where a tool met the body), exactly, by recomputing the old hashes.

Speed: the two inputs are tessellated in parallel and once (the unsplit
copies classify), faces are split in parallel, a crossing curve is tested
only against the boundary pieces whose parameter boxes it meets, the loops
of a face skip containment tests by their boxes, and edge twins are looked
up by their end vertices. Each step collects its results in input order, so
the body is the same for any thread count.

Many bodies: `union_all` puts bodies whose boxes do not touch together as
they are and unites each touching group in a balanced tree (a level's pairs
in parallel), O(n log n) instead of a chain's O(n²): joined patterns use it,
and Fillet/Chamfer unite their tools with it so all cutters go in with one
subtraction and all fillers with one union (one boolean per edge when that
fails). Blend tools are named after their edge (`TopoName::derived(feature,
"blend", [edge, …])`), so the faces of one feature's rounds are distinct.

Volume checks against analytic values are the primary tests; add one for
every new configuration you fix.

## Face merging

`cad_model::merge_faces` (`merge.rs`) dissolves the faces a boolean or an
extrude of adjacent profiles leaves on one surface, as the spec requires
(`docs/behaviour/solid-modify-construct.md`, COM-01..04):

1. **Candidates.** Every edge with two coedges on two different faces
   whose surfaces coincide — planes with the same outward normal at the
   edge's midpoint and the same offset; cylinders about the same axis line
   with the same radius; cones with the same axis, apex and half angle;
   spheres with the same centre and radius; tori with the same axis,
   centre and radii — all within `Tolerance` (B-spline surfaces are never
   merged). Faces are grouped by union-find over those edges.
2. **The merged face.** A group's keeper is the face of the largest area
   (the tessellated area; ties go to the first in arena order); the merged
   face takes its surface, sense and name. The group's boundary is walked
   on the original loops: the successor of a coedge is the next coedge in
   its loop, and when that lies on a dissolved edge the walk crosses to
   the partner coedge on the other face and continues after it, which
   turns the faces' loops into the loops of their union (outer loops join;
   a ring of faces round a hole leaves the hole's loop). Pcurves are
   re-expressed on the keeper's surface (its own coedges keep theirs,
   shifted by whole periods to continue the loop; the others are fitted
   with the previous coedge's end as the hint).
3. **Seams.** On a periodic surface a loop that does not close in
   parameter space (its end differs from its start by a period) winds
   round the surface: the merged face then keeps one of the dissolved
   edges as its seam (the first by edge name; both its coedges end up in
   the one loop) and the walk is repeated, until every loop closes. Two
   half cylinders joined give one cylindrical face with one seam; a 270°
   arc split at its circle's start gives one face with no seam.
4. **Edges.** Afterwards, at every vertex of exactly two edges that lie
   on the same line or circle and bound the same two faces, the two edges
   become one (the longer one's name, the union of the intervals), with
   its coedges' pcurves fitted again.
5. **Names.** The dissolved faces' names are appended to
   `Body::dissolved` as `(old, keeper)` pairs, which booleans carry over
   from their operands, so `cad_doc`'s legacy name resolution finds the
   merged face for a reference saved before the merge; a dissolved edge
   is gone and a reference to it fails.

The merge runs after every `boolean` (not after `imprint`, whose point is
the split) and after `extrude`, and is deterministic: groups, keepers,
seams and the loop walks follow arena order and edge names only.

## Blends (fillets and chamfers)

**Two-length fillets** (`Blend::FilletTwoLengths`, FIL-21): the first and
second values set contact lengths along the adjacent surfaces, with the same
deterministic side ordering and Flip rule as two-distance chamfers. The
contact tangents in each normal section determine a rational quadratic's
middle control. Its weight is the cosine of half the tangent turning angle.
On perpendicular planar faces this is a quarter ellipse; equal lengths give
the usual circular round. Sections are interpolated as a rational NURBS
surface, with shape and contact refinement and normal solid validation.
Non-coplanar or nearly parallel contact tangents are refused. Single edges,
closed rims, and tangent chains are supported, including the rounded hex-hole
rim. Two/three-way corner joins and folded spines are supported (FIL-22).
Auto Limit scales
both lengths together, preserving their ratio. `BlendKind::Fillet.length2`
stores the second expression (default absent for old files); `radius` stores
the first length in this mode. Commands, feature edits, and the desktop
dialog expose the mode; two arrows independently edit the two contact
lengths. Deform Beyond Limit remains a constant-radius option.

**Automatic limiting and conic overdrag** (`blend/limit.rs`, FIL-19/20):
`auto_limit` defaults on in the GUI and the commands; files saved before
it existed load with it off, so their blends stay strict. `check` keeps
`fits` for the requested size and reports the size a request that does not
fit would be limited to as `applied_size`. Where rounds meet on a shared
face, Auto Limit first tries the size at which their contacts just touch
(the strip check's estimate, exact for straight edges between planes),
where the face is eliminated: bisecting towards it left a sliver of the
face (0.1 um wide on a 10 mm wall) that the next blend along the outline
tripped over. A failed positive size is bracketed by smaller complete constructions
and refined with a bounded search; the largest tested valid candidate is
kept. Requested expressions are retained, with `blend_requested_size`,
`blend_applied_size`, and `blend_limit` metrics and an informational warning
showing the actual size. Chamfer distances and variable-radius stops scale
together to preserve proportions. Strict errors remain available with
`auto_limit: false`. Handles sit at the applied size, stop further overdrag
within the same gesture at the discovered limit, and show the capped value.
If no size works, a failed handle edit restores the last valid preview.
Spline/elliptic edges use a saved, revalidated applied-size seed and two
refinements, avoiding a full fit diagnostic during each overdrag. This
reports a conservative tested limit, not a guarantee of the global maximum
on non-monotonic geometry. The seed is persisted for stable native reloads
and is updated only for geometry edits, not name/visibility changes.

`deform_beyond_limit` is opt-in for constant fillets. It uses the direct
contact-fit radius limit, then keeps those contacts and their tangent
directions while lowering the weight of the quadratic rational section.
The relative weight is `sqrt(applied / requested)`, bounded below by 0.05;
the shape approaches a chamfer as the requested size grows and is labelled
Blend Size rather than Radius. The resulting canal is a NURBS surface, not
a circular fillet. Contact curves, end caps and chain junction sections use
the same conic parameterization, including shared corners and spine folds;
if deformation cannot produce a validated closed solid, the capped standard
blend remains, with an explanatory message. This is not a G2 blend or a
general deformation of the entire solid.

**Blends larger than a corner arc** (`blend/over_arc.rs`): a wall's
convex corner arc no wider than a fillet's radius or a chamfer's distance
cannot be followed; the spine, or the chamfer's contact on the plane,
would fold back over the whole arc. The arc's radius is not a limit on the
size, though: the arc leaves the chain, and the blends on either side meet
over it as at a sharp corner. Each blend is extended past the arc. They
are trimmed against each other along their crossing (the crease), from
where their contacts on the plane cross down to where the crease meets the
arc's cylinder. Each is then trimmed by the cylinder from there to its own
contact on the wall beside the arc. The cylinder keeps what lies under the
blends; the arc and the seams above the trims go. A two-fillet mitre's
crossing is found by Gauss-Newton, which converges even where the outline
turns by only a few degrees.

**Non-circular corners and folds** (FIL-22): two-way joins intersect the
actual weighted blend surfaces and share a mitre edge. Three-way joins find
the contact crossings on the three original faces and connect them with
quintic rational boundaries on the blend surfaces. Cubic Hermite cap
parameters match the normal derivatives at the shared vertices, avoiding
incompatible twists. A degree-seven rational triangular patch then fits
the neighbouring tangent planes; its boundaries stay fixed. The solve uses
local coordinates, and the triangle is converted exactly into a tensor
NURBS with a collapsed side and a named degenerate pole edge. Dense boundary
checks enforce tangency within the geometric fitting tolerance; planar
corners also check the patch's interior Jacobian and support-normal cone.
Regular constant-radius spherical corners keep their existing construction.

Two-length fold detection follows the contact curves rather than their
midpoint: the outer contact can fold before the midpoint does. The existing
intersection tracer then trims the actual non-circular surfaces and fits
matching crease pcurves. Convex, concave, oblique and transformed corners,
complete rounded boxes, folded elliptic/conic sections, deterministic names,
native reloads and STEP round trips are regression cases. Volumes are
compared with independent surface or swept-section integrals. Corner valence
above three, mixed convex/concave vertices, singular patches and boundaries
that cannot meet the fitting tolerance still report a specific failure;
Auto Limit retains a tested solid where possible.

Blend selection fields prefer edges in a wider screen aperture and ignore
face occlusion for edge hover/picks. Hidden bodies remain excluded. Faces
are still picked away from edges, and a picked face contributes all its
edges. Selected and hovered edges are drawn through faces while the blend
field is active, respecting section-plane cuts. Entering or leaving a tool
invalidates hover caching even when the pointer has not moved.
Double-clicking over a visible face still adds that face's edge loop when
a rear edge projects across its interior; a single click prefers the edge.

**Resolve Overlaps** (`resolve_overlaps`, FIL-18/CHM-07) keeps the requested
constant radius or chamfer distances when a face or short end is consumed.
The direct construction is tried first; for straight edges between planes
and circular edges between coaxial planes, cylinders and cones, solid tool
booleans can resolve overlaps and trim the result against the original body.
For a cylinder's two overlapping rims, an exact radial section is trimmed
and revolved instead, avoiding periodic seams in the tool boolean. This
handles constant rounds and equal-distance chamfers past half the height
while keeping the cap face names.
Tools are built for the expanded tangent chains, not just the picked seeds.
Every tool result must be nonempty, have closed shells, and pass `validate`;
an open shell is rejected even when its topology passes sheet validation.
It is off by default in the commands and the dialogs: trimming touching
tools against each other can take minutes on a prism's top (an octagon's
top edges at radius 25: 70 to 110 s against 3 ms strict), and Auto Limit
repeats the construction for every size it tries. A deformed (Deform
Beyond Limit) result must pass `validate` as well.
Convexity comes from the edge's oriented coedges, independent of size.
New GUI fillets/chamfers enable this option; commands default it off, and
saved designs without the field retain strict behavior. `check: true` with
the option on verifies the whole selection while retaining strict per-edge
fit limits in the reports. This does not clamp the requested size or provide
overlap resolution for variable/chord rounds, distance-angle cuts, or general
spline/surface tools.

Shared-face overlap checks compare strips through face material. On planar
faces, the connector between the original edges must remain in the trimmed
UV loops without crossing an intervening boundary. Edges separated by a
hole or notch cannot be compared as if their supporting half-planes were
strips of solid material. A rounded hexagonal hole's rim is consequently a
valid closed chain of twelve edges, including when the rim radius exceeds
the corner radius several times over.

A single straight edge ending at a tangent cylindrical or spherical wall
extends its stations by the curved-wall reach (`sqrt(2 R r)`) as well as the
blend size. End intersection searches prefer the outward root, so a cap
lands on the wall's trimmed branch rather than the opposite side of its
supporting cylinder. Tangent Chain can be disabled without returning the
open shell the older tool path produced at that end.

`cad_model::blend` has two constructions. The older one builds a tool body
per edge (the corner section extruded along a straight edge between planes
or revolved about the axis of a circular edge between coaxial planes,
cylinders and cones) and subtracts or unites it; it is kept for exactly
those cases when a single edge is blended on its own, because its names
are what saved designs refer to. Everything else goes through the direct
construction in `blend/`, which edits the topology without a boolean:

1. **Chains.** The picked edges are grouped into tangent chains (edges that
   meet G1 within the angular tolerance, whose side faces continue or
   are tangent across the junction, and whose material lies on the same
   side: the sign of `(nL × d) · nR` agrees at the vertex), oriented end
   to end; a chain may close on itself, and a ring edge (start and end
   at one vertex) is closed only when it is smooth through that vertex,
   else it is an open chain whose ends meet at a corner. `tangent_chain:
   false` makes every edge its own chain.
2. **Sides.** For an edge, the *left* face is the one whose coedge runs
   along the edge's parameter, the *right* the other. With the outward
   normals `nL`, `nR` and the edge tangent `d`, the direction into the left
   face is `nL × d`; the edge is convex when `(nL × d) · nR < 0`. The ball
   centre lies at `F − r·n` inside the material at a convex edge and at
   `F + r·n` at a concave one. The normals along an edge are taken at the
   edge's own pcurves (`Body::edge_normal`), never at a surface's closest
   point: a wall extruded from a self-crossing spline passes through the
   crossing line twice, and the closest point there may belong to the
   other branch. The station solver seeds its first station from the
   pcurves for the same reason, and a B-spline wall whose `u` ends meet
   smoothly (the extrusion of a closed spline, `closed_in_u`) is
   periodic in `u` for the solver: a station past the seam is solved on
   the real surface on the branch nearest the previous station instead
   of being continued along the tangent (which bent the contact curve
   by a few tenths of a micron next to the seam) or landing on the far
   end of the seam (which put a jump of one period into the contact
   pcurve).
3. **Stations** (`blend/station.rs`). At parameters along the edge, the
   rolling ball is solved directly: the unknowns are the footpoints
   `(uL, vL, uR, vR)`, the equations `L + s·r·nL = R + s·r·nR` (the two
   offsets meet) and `(centre − E(t)) · d = 0` (the centre lies in the
   edge's normal plane at `t`), solved by damped Newton on a numerical
   Jacobian, seeded from the planar corner construction at `E(t)`. This is
   the offset-surface intersection of a rolling-ball fillet computed point
   by point instead of by fitting the offsets and running `ssi`, and it
   takes any `Surface`. A station carries the centre, the two contact
   points with their `(u, v)` and the section plane. Stations are sampled
   adaptively (the chordal tolerance of the edge, then refined until the
   interpolated contact curves and their pcurves are within the pcurve
   tolerance). Beyond the ends of the edge the stations are extrapolated
   tangentially so the blend can be trimmed by an oblique end face.
   A chamfer station puts the contact points at the set-back distances
   along the faces (measured on the surface) and has no ball. A
   variable radius is a function of the edge's parameter (stops along the
   chain mapped to each piece by arc length, continued linearly past the
   ends); a chord-length fillet solves each station twice, the radius
   from the chord and the angle between the contact normals. The
   adaptive refinement also covers the extension stations, so the canal
   surface stays within the fit tolerance where the radius changes.
4. **Surfaces** (`blend/surface.rs`). A straight edge between planes gives
   a `Cylinder` (axis along the spine, `u = 0` at the left contact line);
   a circular edge between coaxial revolved faces a `Torus` (major radius
   the spine circle's, `u` the edge's angle, `v` the section angle);
   otherwise a NURBS canal surface, cubic in `t` through the stations and
   a rational quadratic across, whose control rows are the left contact,
   the tangent intersection weighted `cos(φ/2)` and the right contact:
   exact circular arcs at the stations, conics within the fit tolerance
   between them. The contact curves are the surface's `v = 0` and `v = 1`
   rows (the same B-spline, so their pcurves on the blend are straight
   lines), and their pcurves on the faces interpolate the stations'
   `(u, v)` with the same knots. Chamfers use a plane, a cone/cylinder or
   a ruled (degree 1 across) B-spline.
5. **Ends** (`blend/topology.rs`). At a junction of two chain edges the
   section circle of the shared station is the edge between the two blend
   pieces (exact for both, so the chain is G1). Where a side face changes
   across the junction, the edge between the two side faces is split at
   the contact point. At an open end the blend must meet a third face
   `F3` that borders both side faces at the end vertex: the end curve is
   found in the blend's parameter space by solving `F3(S(t, s)) = 0` in
   `t` for each `s` across (the exact section when `F3` is a plane normal
   to the spine), the neighbouring edges of the side faces are split
   where the contact curves reach `F3`, and the corner of `F3` is cut off
   by the end curve. **Corners** (`blend/corner.rs`): where three
   blended edges meet at a vertex of three faces with the same section,
   the corner ball touching all three faces is solved (Gauss-Newton on
   the three footpoints: the three offsets meet), every blend stops where
   its contacts reach the ball's feet, closes with a great-circle arc of
   that ball, and the corner is the spherical triangle between the three
   arcs (an exact `Sphere`, its frame's `x` towards the feet so the patch
   sits away from the seam and the poles); equal chamfers stop where
   their set-back curves cross on each face, close with the straight
   line between the crossings and get the flat triangle through them.
   **Mitres** (`corner::mitre_corner`): where two blended edges meet at
   a vertex of three edges whose third edge is left alone (a figure-8's
   waist, a box's top edges with sharp vertical edges), the two blends
   are built past the vertex and trimmed against each other: `X` is
   where their contact curves on the shared face cross (found as the
   closest approach of the two curves near the corner — at a reflex
   corner it lies beyond the vertex, on the extensions), `W` where their
   contacts on the other two faces meet, on the third edge; the mitre
   `S1(t1, s1) = S2(t2, s2)` is walked from `W` (where the surfaces
   cross squarely) towards `X` (where both are tangent to the shared
   face and so to each other) by Newton on `(t1, t2, s2)` per level of
   `s1`, interpolated as a cubic with its pcurves on both blends taken
   from the solved parameters (fitting them would cost a second each).
   Both chain ends close on the one mitre edge, the third edge is split
   at `W` and its piece at the vertex goes, and no corner face is added.
   Different sizes at a corner, a blended edge meeting unblended ones at
   a vertex of more than three edges, a fillet running into another
   fillet, and faces narrower than the blend are refused with the reason
   (the tool construction takes over where it applies; its cutters do
   not reach past an end that lies in material, as they did and notched
   the neighbouring lobe at a reflex corner) — FIL-08's N-sided patch
   and FIL-09 remain.
   **Folds** (`blend/fold.rs`, FIL-14). Where the radius exceeds the
   edge's radius of curvature on a span that curves towards the
   material, the spine runs backwards between two cusps and the canal
   surface crosses itself (a swallowtail). `fold::split` finds those
   runs on refined stations (consecutive centres that do not advance)
   and splits the edge at the middle of each, on a copy of the body, so
   the chain goes through the fold as two pieces with a section at the
   split; those pieces are solved with the fold allowed (`stations(..,
   allow_fold)`, `compute_with(.., fold_pieces)`). After every chain is
   applied, `fold::trim` cuts the blend at the crease: `X` is where the
   two pieces' contact curves on the face across the fold cross (the
   closest approach of the curves outside the fold run — the crossing
   lies before the first cusp and after the second), and the crease is
   walked from `X` by Newton on `(tP, tN, sN)` per level of `sP` until
   the two sides close on the section at `Q` (the level at which the
   swallowtail vanishes, the edge's curvature maximum); the contact
   pieces between `X` and the section, and the section above `Q`, go,
   the crease edge joins the two blend faces, its pcurves taken from
   the solved parameters. Names: the split pieces `edge.split(feature,
   k)`, the crease `derived(feature, "crease", [edge, k])`, its ends
   `fold_x` and `fold_q`. The result is the boundary of the union of the
   rolling balls (Janelle's blob at radius 5 against a curvature radius
   of 3.1: the removed volume agrees with the numerical integral to
   1e-4). A fold reaching an edge's end, or a fold whose crossing cannot
   be found, is refused as before with the curvature bound. The trimmed
   faces keep the whole canal surface, folded sheet included, in their
   parametrisation: a projection-based classification near such a face
   can land on the folded sheet, which `cad_brep::classify_point` does
   when a ray meets it (tests probe the tessellation instead). A cap
   round of exactly the cylinder's radius is a dome (the tool
   construction's section touches the axis; the cap vanishes), a larger
   one is refused with the bound.
   **Strips** (`blend/strip.rs`, FIL-17). Two blends on edges of one
   face that do not meet at a corner each consume a strip of the face
   between their edge and their contact curve. Before any construction,
   `strip::check` solves the coarse stations of every blended edge,
   collects the contact samples per face (samples within `2w·cot(θ/2)`
   of a corner shared with another blended edge are left out: the mitre
   ends the contact before them) and, for every pair of traces on a
   face whose edges share no vertex, measures how far one contact
   reaches into the other blend's strip (the depth of the sample past
   the nearest point of the other contact polyline, towards that
   blend's edge). A sample past an end of the other contact is not
   beside its strip and is skipped: the half-plane through that end
   reached around a closed outline, so rounds of one tangent chain far
   apart, or on the two sides of a short edge, were refused as
   crossing. A positive depth is refused with the size at which
   the contacts would just touch, `size · (wA + wB − depth) / (wA +
   wB)` (exact for straight edges between planes). Contacts within the
   pcurve tolerance of each other coincide: the construction goes
   ahead, `split_at` lets a contact that lands on the far vertex of a
   neighbouring edge reuse that vertex when it is a contact vertex of
   this feature (the whole piece between the contacts is doomed), and
   `strip::eliminate` removes every face whose loop is down to two
   coincident contact edges of the feature: the second blend's loop
   takes the first blend's contact edge (`replace_run` refits its
   pcurve), the face is recorded in `Body::dissolved` as part of the
   first blend's face, the shared edge is named `derived(feature,
   "seam", [contact])`, and `merge_faces` then joins blends on one
   surface (a regular prism at its inradius: one cylinder). The tool
   construction is not used where contacts cross or coincide, and is
   the fallback only for a `Fail::Topology` of the direct one (a corner
   it does not handle), never for a size that does not fit (its union
   of touching tools is wrong and slow there). On a planar strip
   between straight edges rounded
   with one radius, crossing contacts mean the balls protrude through
   the far faces (the same radius, `L tan(θ/2) / 2`), so the refusal is
   exact there; a strip consumed only in part (different radii, curved
   faces) is refused too, the crease between the blends not being built
   yet.
6. **Rewiring.** In each side face's loop the coedges of the edge and of
   the doomed pieces of its neighbours are replaced by the contact edge;
   in `F3` the two doomed pieces at the vertex are replaced by the end
   curve; the blend face's loop is contact-left, end, contact-right
   reversed, start reversed, turned so that it is counter-clockwise about
   the outward normal (`same_sense` from the ball side); the old edge and
   its vertices go. Names: the blend face is `derived(feature, "fillet" |
   "chamfer", [edge])`, a contact edge `derived(feature, "contact", [edge,
   face])`, a section `derived(feature, "section", [edge, next edge])`,
   an end curve `derived(feature, "cap", [edge, F3])`, vertices
   `derived(feature, "vertex", [the edges that meet])`; split neighbours
   keep their names on the surviving piece. The faces the blend trims keep
   their names and loops otherwise.
7. **Diagnostics** (`blend/diagnose.rs`). The feasibility of a radius on
   an edge is decided by the stations alone (no topology): the solves
   converge, the contact `(u, v)` stay inside the face loops of the
   `TessCache`, the end contacts land on the neighbouring edges, and
   consecutive centres advance along the edge (no fold-back). The maximum
   radius is the largest feasible one, found by bisection to 0.5 % between
   zero and the body's size; the reason is the first check that fails
   just above it. That search runs only for `check: true`
   (`blend_check`). A blend that fails during a regeneration fails at
   once: the stations are sampled coarsely first (a few per cent of the
   size, 10° of turning) and refined where the cubic through them misses
   the midpoints, a fold is detected on the first sampling before any
   refinement, and the error carries the failure's reason with an
   *estimate* of the limit: for a fold-back the bound from the edge's
   curvature (`fold_bound`: the spine advances by `|E'| + σ·r·(m'·d)`
   with `m = (nL + nR)/(1 + nL·nR)` from the faces' normals along the
   edge, so the bound is the smallest `|E'|/(−σ·m'·d)`; exact for an
   extruded profile's edge, within 1 % of the searched limit there),
   otherwise six steps of bisection on the coarse stations (`compute_with
   (quick)`). Janelle's spline-edge fillet failed in 33 s before (5,643
   stations at the pcurve tolerance, then 17 full solves of the search)
   and fails in about 10 ms now. The stations past an edge's end are all
   solved on the real surfaces or all continued along the edge's tangent
   (a mix zigzags between tangent and chord and reads as a fold).

Every chain is built independently (in parallel, results merged in edge
order), then applied to one copy of the body in order, so the result is
the same for any thread count. A direct construction that fails on a chain
the tool path can do falls back to it; otherwise the error carries the
diagnostics.

## Tessellation

Faces are triangulated in parameter space with a metric-scaled constrained
Delaunay triangulation. Edge polylines are computed once per body and shared,
so adjacent faces meet exactly. Ruled surfaces get interior rows so long thin
faces are not bridged by chords.

## Analytic surface fitting

`cad_geom::fit_surface` fits planes, spheres, cylinders, cones and tori to
oriented samples (`FitSample`: point, normal, weight such as a triangle
area). It is the core of mesh to CAD (face groups by the Accurate method and
the Hybrid conversion, `docs/behaviour/mesh-to-cad.md`).

- `fit_plane`, `fit_sphere`, `fit_cylinder`, `fit_cone`, `fit_torus` (or
  `fit_kind`) return a `SurfaceFit`: a real `Surface` with the usual frame
  conventions, the weighted RMS and mean and the maximum geometric distance
  (`Surface::distance`), and `reversed` when the sample normals point
  against the surface normal (a hole, the inside of a sphere).
- `fit_best(samples, tol)` tries the kinds in order of simplicity (plane,
  sphere, cylinder, cone, torus) and returns the first whose maximum
  deviation is within `tol`, so a plane wins over a huge cylinder, a
  cylinder over a cone with a tiny angle and a sphere over a torus with no
  tube offset. `fit_best_with` takes a quantile instead of the maximum for
  scan data with outliers; `None` means the group needs a freeform patch.
- Initial estimates come from the normals: the cylinder axis is the
  smallest eigenvector of the normal covariance; the sphere centre is the
  point nearest to all normal lines; cone and torus axes are the line that
  meets all normal lines (a linear line complex in Plücker coordinates,
  since every normal of a surface of revolution crosses its axis), then the
  meridian profile `(ρ, h)` gives the radius and half angle (a line) or the
  major and minor radii (a circle). Cones also start from the plane of the
  normals' tips and from the best cylinder, keeping the best.
- Levenberg-Marquardt then minimises the true geometric distance, first on
  a fixed stride subsample of about 4 000 samples, then on all of them.
- Degenerate input (fewer samples than parameters, coincident or collinear
  points, normals that do not determine the model, radii beyond 10⁵ times
  the patch size) gives `None`. Sums run in fixed chunks in parallel and
  are combined in order, so results do not depend on the thread count.
- Normals only seed the fit; the distance is measured to the points. Fit
  mesh vertices (which lie on the surface) rather than facet centroids,
  which sit inside a convex surface by the chord sagitta.
- 100 000 samples take under 10 ms per model in release builds.
- A fit through vertices alone can be exact and still wrong: the end
  circles of a long cylinder lie on a sphere, two flat strips at a crease
  on a sphere through their corners. The Hybrid conversion
  (`cad_model::hybrid_body`, `docs/behaviour/mesh-to-cad.md` §3.1)
  therefore also checks the vertex normals against the surface and the
  mesh edges' midpoints against the tolerance, and prefers a later kind
  that is several times closer.

## Quad remeshing

`cad_mesh::quad_remesh` (`crates/cad-mesh/src/quadmesh/`) turns a
consistently oriented manifold triangle mesh (closed or open) into a
feature-aligned, quad-dominant polygon mesh of a target edge length (or face
count), plus an all-quad version by one Catmull-Clark split whose vertices
are projected back onto the input: the layout a subdivision cage needs. It
follows the instant field-aligned meshes method (Jakob et al. 2015) for
the fields, with Knöppel et al.'s (2013) soft alignment to the principal
curvature directions and Pietroni et al.'s (2021) rule that feature lines are layout lines by
construction. The input is first remeshed isotropically to about a quarter
of the edge length (features kept as lines, their corners locked), so fan
and sliver tessellations from CAD exports do not matter. A 4-RoSy cross
field and a position field (a quad lattice per vertex) are smoothed by
colour-ordered parallel Gauss-Seidel sweeps over a hierarchy that never
merges across a feature; the cross is fixed to the tangent on feature lines
and boundaries, lattice lines are snapped onto them and feature corners are
lattice points, and the position field starts from the lattice carried out
from the corners, so a box comes out as its exact grid. Extraction collapses
mesh edges whose ends share a lattice point under the link condition and
dissolves the cell diagonals of what is left, so the result is always a
2-manifold with the input's topology (genus, boundary loops); feature
vertices only merge along their line, so every feature line is a chain of
output edges (`PolyMesh::creases`). Triangles left at singularities and
dislocations are paired off by moving one through the quads to the other,
and the vertices relaxed tangentially and reprojected. Feature bits shorter
than the edge length are dropped first (scans and sliver tessellations are
full of them). Where faces fold against the surface (walls or handles
thinner than the edge length) the length is reduced by a quarter and the
remesh repeated (`refine_attempts`), and what remains is reported in
`QuadRemeshStats::warnings`. The 176 000-triangle ocarina (genus 13) takes
about 1.5 s at 3 mm, the fields under 0.5 s of it; results do not depend on
the thread count.

## Mesh editing and deviation

`cad_mesh::edit` puts the Reduce, Remesh and Smooth dialogs
(`docs/behaviour/mesh-to-cad.md` 1.5, 2.5) over the algorithms of
`reduce` (quadric error decimation), `remesh` (isotropic or adaptive) and
`smooth` (Taubin): each takes a mesh and settings and returns the new mesh
with a one-line account, or the reason the settings are refused. Reduce to a
face count with the Uniform remesh type is an isotropic remesh to the edge
length of equilateral triangles that tile the area in that count; Tolerance
is always adaptive. Edges sharper than 40 degrees are the sharp edges.

`cad_mesh::Proximity` is a bounding volume hierarchy over triangles
(`Proximity::new` for a mesh, `from_triangles` for a tessellation) that
answers the nearest point of the surface and a signed distance, positive on
the side the nearest triangle faces. `distances` measures many points in
parallel, one point per task, so the result does not depend on the thread
count; `Deviation::of` sums the distances up (maximum, mean, RMS and the
share within a tolerance) and `deviation_color` is the colour ramp of the
Deviation Analysis. `cad_model::mesh_deviation` measures the vertices of a
mesh against a body (a mesh body's triangles, or the fine tessellation of a
B-rep body, within 0.005 mm of its faces); the Convert Mesh feature reports
it for every method. `cad_mesh::shapes` builds closed meshes with known
measurements (`sphere`, `filleted_cylinder`, `blob`) for the tests and the
timing runs.
