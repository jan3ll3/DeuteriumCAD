# Behaviour specification: components and joints (ASSEMBLE)

How the ASSEMBLE panel builds a design out of components and moves them
with joints, and how DeuteriumCAD maps it. Tab layout and menu order:
`design-workspace.md` §3. The audit of this area (every command and UI
entry, the bugs fixed and the timings) is `docs/audits/audit-assemble.md`.

Statements marked (to verify) are provisional: settle them before a test
pins them down.

## 1. Components

- A design is a tree of components; each holds bodies, sketches,
  construction geometry and features, and can be placed more than once
  (occurrences).
- A body belongs to exactly one component; moving it to another component
  (dragging it in the browser) takes it out of the first.
- **New Component** makes an empty component and activates it, or makes
  one from selected bodies ("From Bodies"). While a component is
  active, new features and bodies go into it; activating the root returns
  to the whole design.
- A component can be **grounded**: joints never move it. The first
  component of a design is grounded by default (to verify). A rigid
  group with a grounded component in it does not move either
  (to verify).
- **Delete** of a component removes its bodies and the joints that use it.
- **Display Component Colors** gives every component its own colour
  (INSPECT).

## 2. Joints

- **Joint** picks a joint origin on each of two components; the first
  moves onto the second. Origins snap to face centres, edge
  midpoints and ends, circle centres and vertices; each has a frame whose
  z axis is the joint axis. The shortcut is `J`; As-built
  Joint is `Shift+J` (to verify).
- Placed origins meet with their faces against each other; **Flip**
  reverses the moving component; Offset moves it along z and
  Angle turns it about z.
- Motion types: Rigid, Revolute, Slider, Cylindrical, Pin-Slot, Planar,
  Ball. Limits (minimum, maximum, rest) can be set on each motion; a
  joint driven or dragged past a limit stops at it.
- **As-built Joint** joins components where they already are: only the
  position of the motion is picked, nothing moves when it is made.
- **Joint Origin** places a reusable origin on geometry, with offsets and
  angle. It belongs to the component of its geometry and moves with
  it: a joint made later onto a joint origin of a component that
  an earlier joint moved goes where the component now is.
- **Rigid Group** locks components together so they move as one;
  deleting or suppressing it frees them.

## 3. Motion

- **Drive Joints** sets a joint's value (angle or distance) and the
  components follow. A joint whose motion a Motion Link drives is
  moved by its lead (to verify).
- **Motion Link** ties joints: a value of one gives a value of the other
  (gears, rack and pinion, screws).
- **Enable Contact Sets** makes chosen components stop each other when
  moved; each contact set's components touch only each other.
  **Enable All Contact** makes every component do so. Parts that
  already overlap where a motion starts are not held by that overlap
  (to verify).
- **Motion Study** animates joints along a timeline of values, played
  back; it does not change the design.

## 4. DeuteriumCAD mapping

Components live on the document (`DocumentDef::components`,
`active_component`). A body belongs to the component it was placed in
(`Component::bodies`), else to the component whose feature made it
(`Component::features`, minus `removed`); `cad_doc::ComponentOwners`
answers the question for many bodies at once, and
`Document::component_map` / `bodies_by_component` give the whole map.
Joints, joint origins and rigid groups are timeline features
(`FeatureKind::Joint`, `JointOrigin`, `RigidGroup`); a joint moves its
component's bodies with a rigid transform from `cad_model::joint`, so later
features see them moved. Which bodies a joint moves (`JointFeature::moving`)
follows the components on every regeneration
(`Document::refresh_joints`): the bodies of the component and its rigid
partners that exist where the joint is in the timeline. Commands are in
`cad-api/src/commands/assemble.rs`; the ribbon and windows in
`cad-app/src/assemble_ui.rs`.

| Target behaviour | DeuteriumCAD | Status |
|------------------|---------|--------|
| New Component (1) | `component.create`: from the selected bodies, or empty and active; `component.activate`, `component.edit` (name, grounded, bodies in or out), `component.delete` (bodies stay, outside any component; its joints keep moving them); Components browser folder (bulb, pin when grounded, dot when active; click selects its bodies; right-click Activate, Ground, Delete) | PARTIAL (no nesting, occurrences or external components; delete keeps the bodies) |
| Display Component Colors (1) | a colour per component, then per loose body | OK |
| Joint (2) | `assemble.joint` (`J`): origin and target from faces, edges, vertices, planes, axes, points or joint origins (the Construction Geometry dialog collects them, from the selection first, a selected joint origin included); faces meet (z opposed), `flip`, `offset`, `angle`; seven motion types; limits on the main value (held with a warning, typed in document units); grounded components (and rigid partners) are not moved, also when grounded later | PARTIAL (no snap points on edge midpoints or between two faces, no rest value, no lock) |
| As-built Joint (2) | `assemble.as_built_joint` (`Shift+J`): the selected component about a target, nothing moves at zero | OK |
| Joint Origin (2) | `assemble.joint_origin`: frame on geometry, offset, angle, flip; drawn as a triad where its component is now; a joint using it reads it where its component is | OK |
| Rigid Group (2) | `assemble.rigid_group`: a joint on one moves the group; deleting or suppressing the group frees them | PARTIAL (acts on the joints after it in the timeline) |
| Drive Joints (3) | `assemble.drive` (dialog prefilled with the selected or last joint that can be driven; the status bar says where it went): sets the main value, stops at a limit; with contact on, the motion is walked in steps and stops where contact components would overlap; one undo step; a frozen joint or one that follows a motion link is refused | OK |
| Motion Link (3) | `assemble.motion_link`: the joint's main value is the lead's times `to`/`from` (any motion types); `lead` null removes it | PARTIAL (one lead per joint; shown on the joint, not as its own browser item) |
| Contact Sets (3) | `assemble.contact`: off, all, or sets of components (the selected ones); a set's components stop only each other | PARTIAL (contact is checked when driving and in studies, not while dragging) |
| Motion Study (3) | `assemble.motion_study` (samples, the value reached, held at a limit, contact per step; no undo step) and the Motion Study window: joint, range (default its limits), steps, Compute, Play, step slider, contact flag; closing puts the design back | PARTIAL (one joint at a time, no keyframe timeline) |

## 5. Acceptance statements

- **AS-01** New Component with two boxes selected makes one component of
  both; with nothing selected the new component is active and the next
  box goes into it.
- **AS-02** A joint from the bottom face of a 10 × 4 × 2 block onto the
  top face of a 40 × 40 × 10 plate centres the block on the plate,
  resting on it (z 10 to 12).
- **AS-03** Driving that joint as revolute to 90° swaps the block's x and
  y extents; the plate does not move.
- **AS-04** A joint whose moving origin is on a grounded component is
  refused.
- **AS-05** With all contact on, a slider driven up 20 mm into a block
  overhead stops with the parts touching (within 0.01 mm).
- **AS-06** A slider linked to a revolute joint at 10 mm per 360° moves
  5 mm when the revolute joint is driven to 180°.
- **AS-07** A component in a rigid group with the moving one keeps its
  place on it.
- **AS-08** A motion study leaves the joint's values as they were.
- **AS-09** A body made while component A is active and placed in a new
  component B belongs to B only; added back to A it leaves B; taken out of
  A it belongs to no component.
- **AS-10** Deleting a component keeps its joints positioning its bodies.
- **AS-11** Grounding a jointed component holds it where it was before the
  joint (the joint warns); ungrounding it lets the joint move it again.
- **AS-12** A joint whose target is a joint origin on a component an
  earlier joint moved puts the moving part where that component now is;
  a joint origin on the moving component names that component.
- **AS-13** A body added to a component before its joint (the timeline
  rolled back) moves with the joint; a body a later feature consumes stays
  moved by the joint.
- **AS-14** Deleting or suppressing a rigid group lets its components go
  their own ways; undo brings the group back.
- **AS-15** Drive Joints records one undo step, also with contact on; a
  drive that fails (a length for an angle) changes nothing and records
  none; a rigid joint is refused.
- **AS-16** Driving or studying a frozen joint, or driving a joint that
  follows another, is refused with the reason.
- **AS-17** With contact sets {Block, Other} and {Stop, Base} the block
  passes the stop; with {Block, Stop} it stops. A set of one component is
  refused. A pin turning in a clearance hole is not in contact.
- **AS-18** Limits typed in an inch document are inches.
- **AS-19** A motion study of 300 steps leaves the design and its undo
  history unchanged.
- **AS-20** A drive past a limit stops at the limit and says so.
