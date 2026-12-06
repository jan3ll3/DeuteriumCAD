# Local autosave and document recovery

DeuteriumCAD keeps local recovery copies of open documents.

Recovery copies are enabled by default, every 60 seconds. Change the interval
(30, 60, 120 or 300 seconds) or disable them in Edit → Preferences → General.
These preferences persist between launches. Blank, unchanged documents do not
produce recovery copies. Saving manually still writes the normal `.cadt` file
or a library version; autosave does not overwrite those destinations.

On launch, Document recovery lists copies from previous sessions. Recover opens
an unsaved copy with no original file or library destination attached. Use Save
or Save to File to keep it. The recovery copy remains on disk until a successful
save. Remind me later leaves copies available for the next launch; File → Recover
documents reopens the list. Discard requires confirmation inside the dialog.

Storage is local to the current user:

- Windows: `%LOCALAPPDATA%/DeuteriumCAD/Recovery`
- macOS: `~/Library/Application Support/DeuteriumCAD/Recovery`
- Linux: `$XDG_STATE_HOME/DeuteriumCAD/Recovery`, or `~/.local/state/DeuteriumCAD/Recovery`

Snapshots use the full native container format, including imported geometry.
Serialization and disk writes run on a background thread. Each document gets a
separate session directory and an OS file lock; another running instance cannot
offer an active document for recovery. A new snapshot is published atomically
after its document file is complete. Failed or interrupted writes preserve the
previous complete copy. Malformed records appear as unreadable entries without
blocking valid copies. Snapshot files from older generations are pruned after
the new copy is published.

Switching documents and normal shutdown flush the latest committed edits.
Unsaved copies are retained across normal shutdown as well as crashes. Active
sketch drags are not recorded until committed, and Move/Copy previews are
suspended before capturing a recovery copy. After a crash, changes since the
last completed autosave can be lost. Feature-edit previews are skipped until
accepted; switching documents or closing cancels them before the final flush.
Disabling autosave preserves existing copies but stops writing new ones.
Recovery data is not automatically expired.

Tests use isolated temporary directories and the normal native load/save path.
The branch workflow checks formatting, workspace Clippy and the CAD application
tests, and renders actual headless UI previews in `docs/ui-preview`.
