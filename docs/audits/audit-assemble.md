# Audit: ASSEMBLE

Scope: checklist sections 2.3 and 10 (and the New Component line of 2.1):
components (new, from bodies, activate, ground, delete), joints with origins,
limits and motion (seven types exist; Rigid, Revolute, Slider and, as-built,
Cylindrical are exercised), as-built joints, joint origins, rigid groups,
drives, motion links, contact sets, the motion study, the browser's component
tree, Display Component Colors and the freeze bar with components, through
the command API (`cad_api::execute`) and the headless UI (the CPU harness, no
window). **No test calls an ASSEMBLE tool through MCP** (`cad_mcp::call_tool`);
the MCP column is `-` throughout.
Spec: `docs/behaviour/assemble.md`. Reference: `docs/commands.md`
(Assemble), `docs/user-guide.md` (Display Component Colors).

How this document was made. The audit was started by an earlier run that
stopped before writing it down: what survived was the code, the regression
tests and the spec edits on this branch. The tables below were written
afterwards from those tests and the code, and claim only what a test on this
branch calls and asserts; everything else says `-`.

Where the tests are:

| Layer | Tests |
|-------|-------|
| Kernel | `cad-model/src/joint.rs`: `overlap_touch_and_clearance` (new, contact between solids); the existing `names_round_trip`, `faces_meet_then_the_values_move_about_the_fixed_origin`, `flip_keeps_the_axes_the_same_way`, `slider_and_as_built_moves` |
| API | `cad-api/src/tests/assembly.rs` (7 existing tests) and `assembly/audit.rs` (16 regression tests, new) |
| MCP | none |
| UI | `cad-app/src/assemble_ui/tests.rs` (3 tests; two lines follow the new `component_color_keys` and `close_study`), `analysis_ui_tests.rs::display_component_colors_and_face_groups_toggle_with_a_status` and `design_audit_tests.rs::design_audit` (every ribbon entry of the ASSEMBLE menu runs on a small scene) |
| Timings | `cad-api/src/tests/assembly/perf.rs::assembly_perf` (`#[ignore]`) |

How to read the tables. A cell says what a test of that layer calls and
checks, not what the code is believed to do:

- `ok`: a test runs it and asserts the result; the text after the colon lists
  what the tests cover;
- `entry` (UI only): the ribbon entry responds when `design_audit` runs it on
  a small scene (a box and a cylinder, no components: a dialog, a mode, a
  status line or a change, no panic, valid bodies, one undo, a clean cancel)
  and nothing else about it is checked;
- `-`: **not covered** by any test. The gaps are collected under "Not
  covered".

**docs**: the row in `docs/commands.md` lists the registry's parameters, and
the spec and the checklist line say what the code does (checked when the
audit was closed); **perf**: see the Performance section (`-`: not timed on
its own). **fixed** marks a bug found by the audit, with its regression test
under "Fixes made".

### Components (checklist 2.1 and 10)

| Operation | API | MCP | UI | docs | perf | Notes |
|-----------|-----|-----|----|------|------|-------|
| New Component `component.create` | ok: from bodies, empty (it becomes active and takes the next body made), default names, a duplicate name refused, one undo step per command; a body placed in a second component leaves the first (**fixed**) | - | ok: the ribbon takes the selected bodies; with none it starts an active component and says so | ok | 0.87 each (500) | a missing body and an empty name are refused in the code, untested |
| Activate `component.activate` | ok: `null` returns to the whole design, a named one and back (the body made next lands in the right place) | - | - (only in the browser's right-click menu, which no test clicks) | ok | - | |
| Edit `component.edit` (ground, bodies) | ok: ground and unground, add and remove bodies (**fixed**: a body is in one component only) | - | - (the browser's right-click Ground is not clicked) | ok | - | rename and the duplicate-name refusal are not tested |
| Delete `component.delete` | ok: its joint keeps moving the block (**fixed**) | - | - | ok | - | contact sets forgetting the component: not tested |
| `component.list` | ok: bodies, active flag and id of each component | - | - | ok | 1.0 (500 components) | |
| Display Component Colors | - (a UI setting, no command) | - | ok: the toggle and its status; a colour per body without components; with components the keys are their positions (`new_component_takes_the_selection_or_starts_an_active_one`) | ok | - | one pass over the bodies per frame (`component_color_keys`); not timed on its own |
| Components folder of the browser | - | - | - (the bulb, a click selecting the component's bodies, the pin and dot marks and the right-click menu are not clicked by any test) | ok | - | one pass per frame (`bodies_by_component`), not timed on its own; 500 per-id lookups take 19.9 ms (Performance) |

### Joints (checklist 2.3 and 10)

| Operation | API | MCP | UI | docs | perf | Notes |
|-----------|-----|-----|----|------|------|-------|
| Joint `assemble.joint` (`J`) | ok: rigid, revolute and slider from two faces (placement on the plate, then a drive), the moving component taken from the origin, a grounded component refused, a joint origin as the target, a body added to the component before the joint or consumed after it, limits hold the value with a warning, limits typed in the document's units (**fixed**), grounding a jointed component holds it (**fixed**) | - | ok: with two faces selected the ribbon opens the Joint dialog and the block sits on the plate; without components the status says to make one | ok | 4.44 each (499 chained) | **Pin-Slot, Planar and Ball are created by no test**; Cylindrical only as-built; `flip`, `offset`, `angle2`, `slide2`, `limits` and `component` when making a joint are not tested; the key `J` is not pressed |
| As-built Joint `assemble.as_built_joint` (`Shift+J`) | ok: revolute turned 90 deg about the world Z axis from where it is; cylindrical driven in a clearance hole; the kernel test checks that nothing moves at zero | - | entry | ok | 2.76 each (500) | |
| Joint Origin `assemble.joint_origin` | ok: on a face with an offset (its frame sits 5 mm above), a joint to it by id; one on a component a joint moved goes with it (**fixed**) | - | entry (the triad is drawn: `lines` is non-empty for a joint; an origin's own triad is not looked at) | ok | - | `angle` and `flip` are not tested |
| Rigid Group `assemble.rigid_group` | ok: a joint on one component moves the group; deleting or suppressing the group frees the components and undo brings it back (**fixed**); a group of one (a duplicate member) refused | - | ok: needs two or more components; two selected bodies make a group (status) | ok | - | only the joints after the group in the timeline see it (documented) |

### Motion and contact (checklist 10)

| Operation | API | MCP | UI | docs | perf | Notes |
|-----------|-----|-----|----|------|------|-------|
| Drive Joints `assemble.drive` | ok: a quarter turn, a slider, one undo step also with contact (**fixed**), a failed drive changes nothing and records no step (**fixed**), a rigid joint, a frozen one and a follower are refused (**fixed**), a limit stops the drive and says so (**fixed**) | - | ok: the Drive dialog opens with the joint filled in and offers no rigid joint; the status line after OK (`after_command`) is not tested | ok | 8.9 (500 joints); 135.6 with all contact; 26.1 for the head of a 500-chain | |
| Motion Link `assemble.motion_link` | ok: a slider follows a revolute joint (360 deg for 10 mm), driving the follower is refused with the reason, `lead: null` removes the link (**fixed**) | - | entry | ok | - | refusals of rigid joints and of a lead after the follower: not tested |
| Enable Contact Sets / Enable All Contact `assemble.contact` | ok: all components stop a slider at an obstacle; sets stop only their own members (**fixed**); a set of one component and an empty list refused; a pin in a clearance hole and touching faces are not contact (**fixed**) | - | ok: two selected bodies make a set, Enable All Contact toggles on and off | ok | 135.6 (a drive among 500 components) | not checked while dragging (not implemented) |
| Motion Study `assemble.motion_study` | ok: samples and contact per step, the design unchanged, a 300-step study leaves the design and the undo history alone (**fixed**), limits reported as `held` with the value reached, a frozen joint refused | - | ok: the functions behind the window run a study, show a step in the view and close it, which puts the design back (the window's widgets are not clicked); the ribbon entry is `entry` | ok | 102.7 (24 steps, all contact, 500 components); 483.1 (12 steps, 500-chain) | the window's joint switch, default range from the limits, Play and closing by the ribbon entry are not tested |

### Timeline and freeze bar with components

| Operation | API | MCP | UI | docs | perf | Notes |
|-----------|-----|-----|----|------|------|-------|
| Freeze bar `timeline.freeze` with joints | ok: a joint above the bar is neither driven nor studied (the reason says frozen) | - | - | ok | - | `assemble.motion_link` also refuses it in the code, untested; no ASSEMBLE test moves the bar itself or checks what stays cached above it |
| Undo, rollback, suppress, delete | ok: undo of a drive and of a rigid group's delete; rollback to before a joint, adding a body there, rolling forward; suppressing a group | - | - | ok | - | deleting or suppressing a joint itself, editing a joint in its dialog, reordering joints in the timeline and the failed-joint case are not tested |
| Save and reopen with components, joints, groups, contact | - | - | - | ok | - | **not tested**, the new `removed` list of a component included |

## Not covered

Cells marked `-` above, and the cells that say `entry`, are not exercised by
any test. Collected:

- **MCP.** No ASSEMBLE command, and neither `timeline.freeze`, is called
  through `cad_mcp::call_tool`, and no test compares the tools' schemas with
  the registry for this area. The parameter lists changed in this audit (As-built
  Joint takes `angle2` and `slide2`; the descriptions of Drive, Motion Link,
  Contact and Motion Study were rewritten) without such a check.
- **Joint types.** Pin-Slot, Planar and Ball joints are not created, driven or
  studied by any test, and the kernel's `joint_transform` has no test for them
  (it has for Rigid, Revolute and Slider; Cylindrical is driven once, as-built).
- **Joint and component parameters.** `flip`, `offset`, `angle2`, `slide2`,
  `limits` and an explicit `component` of Joint; `angle` and `flip` of Joint
  Origin; renaming a component and the refusals of a missing body, an empty or
  a taken name on `component.edit`; the refusals of Motion Link for rigid joints
  and for a lead after the follower; `assemble.contact` with an unknown mode;
  the clamp of `steps` of a study.
- **Files.** Saving and reopening a design with components, joints, rigid
  groups and contact, and opening one saved before the `removed` list of a
  component existed.
- **Contact.** The overlap test is exercised on boxes, a box with a hole and a
  pin; spheres, tori, cones and mesh bodies (which keep the tessellation's
  answer) are not. Contact is not checked while dragging: there is no
  dragging of components.
- **UI.** The Components folder of the browser (bulbs, click-to-select, pin and
  dot marks, right-click Activate, Ground, Delete); the keys `J` and `Shift+J`;
  the Joint Origin, As-built Joint and Motion Link ribbon entries beyond
  `entry`; the Drive status line; the Motion Study window's joint switch,
  default range from the joint's limits, Play and closing by the ribbon entry;
  the Construction Geometry dialog picking a joint origin; the triad of a
  joint origin drawn where its component is.
- **Nested components, occurrences, external components, Capture Position,
  Bill of Materials, interference across components and large-assembly modes**
  are not implemented (checklist 10).

## Fixes made

Each has a regression test (named in brackets) unless the text says otherwise;
the acceptance statements AS-09 to AS-20 of the spec are the same fixes.

1. **A body could belong to two components.** A component held the bodies
   placed in it and every body its features made, so a body made while Wheel
   was active and then put in a new component Axle was in both, and
   `component_of` answered with whichever came first. Placed bodies now
   belong to the component they are placed in; a body a component's feature
   made belongs there unless it was taken out (`Component::removed`);
   `ComponentOwners` answers for many bodies at once. (AS-09)
   [`a_body_belongs_to_one_component_only`]
2. **Delete Component** left its joints with nothing to move. A joint whose
   component is gone keeps the bodies it moved; contact sets forget the
   component. (AS-10) [`deleting_a_component_keeps_its_joints_working`]
3. **Grounding a component a joint moves** changed nothing: the joint went
   on moving it. Joints never move a grounded component: the joint holds the
   part where it was before the joint, warns, and moves it again when it is
   ungrounded. Making a joint on a grounded component is refused (and, in the
   code, on one rigidly grouped with a grounded one: no test). (AS-11)
   [`grounding_a_jointed_component_holds_it`, the existing
   `a_grounded_component_is_not_moved`]
4. **A joint origin did not go with its component.** A joint made onto a
   Joint Origin on a component that an earlier joint had moved put the part
   where the origin had been, and the origin's triad stayed behind. Joints and
   the triad now read the origin where its component is
   (`Document::assembly_frame`), and the dependency graph makes the joint
   depend on the body under the origin. (AS-12)
   [`a_joint_origin_on_a_jointed_component_moves_with_it`]
5. **Which bodies a joint moves went stale.** It was worked out when the joint
   or a component was edited: a body added to the component before the joint
   (timeline rolled back), or consumed by a later feature, or a rigid group
   deleted or suppressed, was not followed. Every regeneration now brings the
   joints up to date with the bodies that exist where each joint is in the
   timeline. (AS-13, AS-14)
   [`a_body_added_before_a_joint_moves_with_its_component`,
   `a_joint_keeps_bodies_a_later_feature_consumes`,
   `a_deleted_rigid_group_no_longer_carries_its_components`]
6. **Drive Joints took many undo steps with contact on** (one per probe of the
   search for the contact), and a drive that failed left what it had
   changed. A drive is one undo step; a failed one (a length for an angle)
   changes nothing and records none; a rigid joint is refused. (AS-15)
   [`a_drive_with_contact_takes_one_undo_step`, `a_failed_drive_changes_nothing`]
7. **A motion study recorded one undo step per step and rolled back at the
   end.** With more than 256 steps the oldest undo entries were evicted, so
   the rollback stopped at one of the study's own steps: the design was left at
   an intermediate value and the history before the study was gone. A study
   now changes the joint without recording a step and puts its definition
   back. The Motion Study window does the same (it used to roll the document
   back). (AS-19)
   [`a_long_motion_study_leaves_the_design_and_its_history_alone`]
8. **Frozen and following joints.** Driving or studying a joint above the
   freeze bar changed its definition behind the bar, whose cached result
   stands whatever changed, and driving a joint that follows a Motion Link set
   a value the link overrides; neither said anything. Both are refused with the
   reason ("drive its lead"); `lead: null` removes a link. (AS-16)
   [`frozen_joints_are_not_driven_linked_or_studied`,
   `a_linked_joint_is_driven_through_its_lead`]
9. **Contact sets stopped every pair of their components.** The components of
   all the sets were pooled, so `{Block, Other}` and `{Stop, Base}` stopped
   Block at Stop. Each set stops only its own members; a set of one component
   is refused. (AS-17) [`contact_sets_only_stop_components_of_the_same_set`]
10. **Contact was decided by boxes and a boolean.** Boxes that overlapped went
    to the kernel's boolean, a boolean that failed counted as contact, and a
    drive that started in contact never moved. Contact is now decided by the
    solids: triangles of the two tessellations that pass through each other
    (faces that only touch do not count), one inside the other, then the
    volume of the exact intersection; mesh bodies keep the tessellation's
    answer. A pin in a clearance hole and touching faces are not contact, and
    pairs that already overlap where the motion starts do not hold it. Only
    moved bodies are checked, against the bodies they stop, in parallel.
    (AS-17)
    [`a_pin_in_a_clearance_hole_is_not_in_contact`, the kernel test
    `overlap_touch_and_clearance`, the existing
    `contact_stops_a_slider_at_an_obstacle`]
11. **Limits were typed in millimetres or degrees whatever the document's
    units**, so `"0, 1"` in an inch document meant 1 mm. They convert like every
    other typed value (an angle limit for an angle joint, a length for a slider).
    (AS-18) [`limits_typed_in_document_units`]
12. **A drive past a limit** left the stored value beyond the limit and the
    feature warning. It stops at the limit, stores it and answers
    `held_at_limit`; a study reports the value the joint takes (`actual`) and
    `held` for each step. (AS-20) [`a_drive_past_a_limit_stops_there`]
13. **A failed ASSEMBLE command left its undo steps**; `assemble.rs` now rolls
    back what a refused command recorded (a joint whose geometry fails stays in
    the timeline to be edited, as every feature does). No separate test; the
    failed-drive test covers a drive.
14. **Performance of large assemblies** (see Performance): the dependency
    graph looked for the features that modify each referenced body by scanning
    every earlier feature (500 joints each modifying their bodies), the
    browser and the component colours looked up every body's component for
    every component each frame, and `component.list` did the same. They
    find the modifying features once and the owners in one pass.
    [`assembly_perf`, timings only]
15. **UI.** The Drive Joints dialog opens on the selected or last joint that
    can be driven, and the status line says where the joint went and why it
    stopped; Motion Link's dialog proposes the joint before it as the lead;
    the Motion Study window starts from the joint's limits, shows document
    units, restores the previous joint when the joint is switched and closes
    when its ribbon entry is pressed again; the Construction Geometry dialog
    offers the joint origins; joint origins are drawn and picked where their
    component is now; `J` and `Shift+J` start Joint and As-built Joint. Only the
    Drive dialog's prefill and the study's run, step and close have a test (the
    rest: see Not covered).

## Performance

Test profile (the workspace at opt-level 1 with debug info, dependencies
optimised), 16 logical cores shared with other builds, so the figures are for
orientation. They come from one run of
`cargo test -p cad-api assembly_perf -- --ignored --nocapture --test-threads=1`
on the merge of main and this audit (the run takes 5.4 s). **Only the code
after the fixes was timed**: the code the audit started from was not run, so
there is no "before" column, and what each fix was aimed at (fixes 5, 10 and
14) is stated from the code, not from a measurement.

The models. *Flat*: a grounded plate and 500 blocks on a grid, each block its
own component held by an as-built revolute joint about the plate (500
independent joints, 501 bodies). *Chain*: 500 links in a row, each jointed
(revolute, 3 deg) onto the top of the one before, the first one grounded (every
joint depends on the one before it).

| Operation | Flat (ms) | Chain (ms) |
|-----------|-----------|------------|
| `component.create`, each of 500 | 0.87 | 0.87 |
| `assemble.as_built_joint` (flat) / `assemble.joint` (chain), each | 2.76 | 4.44 |
| full regeneration of the finished design in a new document | 6.9 | 20.1 |
| `feature.edit` of one joint's angle | 5.8 | - |
| `component.list` | 1.0 | - |
| `assemble.drive`, no contact | 8.9 | 26.1 (the first joint: everything after it moves) |
| `assemble.drive`, Enable All Contact, 90 to 180 deg | 135.6 (not stopped) | - |
| `assemble.motion_study`, Enable All Contact, 24 steps | 102.7 | - |
| `assemble.motion_study`, no contact, 12 steps | - | 483.1 |
| 500 `component_bodies` and 500 `component_of` calls | 19.9 | - |

Reading them:

- A drive or a study step regenerates the design once; the chain's 26 ms is
  one regeneration of 500 dependent joints, and its 13-sample study takes
  37 ms per sample. With contact on, a drive regenerates once per probe (up to 32
  along the way and 12 more to find where contact starts) and checks only the
  bodies that moved against the bodies they stop, in parallel.
- The last row is the per-id way of asking which bodies a component holds and
  which component a body is in. The browser, `component.list` and the
  component colours ask once for all of them (`bodies_by_component`,
  `component_map`, `component_color_keys`); `component.list` is the second
  row and takes 1.0 ms, the other two are not timed on their own.
- Contact is timed on boxes only; the figures say nothing about spheres,
  tori or mesh bodies.
- Parallelism: the pairs of a contact check are tested with rayon and the
  answer is the same for any thread count (`overlaps` collects in pair
  order); regeneration of independent joints runs level by level on the
  existing worker pool. Nothing here uses the GPU: the work is dependency
  walking, rigid transforms of bodies and triangle tests, not data-parallel
  arithmetic that would pay for an upload.

## Remaining issues

- **Contact is checked when driving and in studies, not while dragging**, and a
  drive tests 32 positions along the way then halves 12 times: an obstacle
  that the moving part crosses completely between two neighbouring positions
  (less than a thirty-second of the motion) could still be jumped.
- **Rigid Group** acts on the joints after it in the timeline.
- **Motion Link**: one lead per joint, shown on the joint, not as its own
  browser item.
- **Joints**: no snap points on edge midpoints or between two faces, no rest
  value, no lock.
- **Components**: no nesting, occurrences or external components. Delete keeps
  the bodies (the spec removes them). Components are grounded by hand; the first
  component is not grounded by default (the spec's default is still to
  verify).
- Pin-Slot, Planar and Ball joints exist but are untested (see Not covered).
