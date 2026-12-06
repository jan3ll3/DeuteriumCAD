# History capture modes

This is DeuteriumCAD's behavior contract for direct modeling and suspended
parametric modeling, including the requested replacement interruption.

- `document.modeling_mode` reads the mode, or changes it using `mode`:
  `direct`, `suspend`, or `parametric`.
- Direct modeling replaces the existing feature history with the current
  body state. Undo restores the history. Returning to parametric modeling
  records future operations after that state.
- Suspend preserves earlier features and creates one **Direct Edit** base
  feature. Solid edits update that block; their individual definitions are
  discarded. Resume records future features after the finished block.
- The block replaces the entire earlier body set. It preserves body IDs,
  topology names, names, visibility, materials and component membership.
  Changing earlier features after resuming can change the rolled-back
  model but cannot reshape bodies beyond the replacement interruption.
- Sketches and construction geometry created during direct modeling remain
  as working objects. They do not retroactively drive the captured solid.
- Earlier suspended features cannot be edited, deleted or reordered.
  Rollback and the freeze bar are available again after resuming. Switch
  modes at the end of history with the active sketch finished.
- Each API command is one undo step. Desktop dialogs keep temporary
  features for live preview and capture the completed state on OK. Cancel
  restores the previous state. Failed direct commands change nothing.
- Direct command results identify the replacement base feature, with
  `created` listing only the bodies created by that command. `operation`
  retains its original result, including warnings and applied-size metrics;
  its temporary feature ID is no longer an editable history entry.
- Modes and geometry persist in `.cadt` files, including a suspended block
  that is reopened and edited before resuming.

GUI: **Edit > Modeling Mode**, or **UTILITIES > UTILITY > History**.
The dialog explains all three choices. The timeline displays the current
direct mode and provides a Resume action while capture is disabled.

Acceptance is exercised in `cad-doc` history-mode tests, `cad-api` command
tests, and headless `cad-app` dialog tests.
