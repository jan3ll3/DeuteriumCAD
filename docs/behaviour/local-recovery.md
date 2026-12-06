# Local recovery

Behavior requested for this branch: periodic local recovery copies, followed
by a recovery notification/dialog on the next launch. Exact timings and
visuals beyond the statements below are not fixed (to verify).

DeuteriumCAD acceptance:

- Changed documents receive a full native recovery copy every 60 seconds by
  default, including imported geometry. Preferences persist and offer 30, 60,
  120 and 300 seconds, plus disabling automatic recovery writes.
- Normal `document.save`, `library.save`, `library.save_as` and
  `library.save_as_latest` retain their destinations and semantics. A failed
  manual save leaves the recovery copy intact; success retires it.
- `document.new`, `document.open`, `library.open`, and promotion that reloads the
  current library design retain unsaved edits in a separate recovery session.
- On startup, old recovery sessions trigger a dialog. Recover opens an unsaved
  copy, Later keeps it, and Discard asks for confirmation. File → Recover
  documents allows managing deferred copies.
- Background writes publish complete snapshots atomically, preserving the
  previous complete copy if interrupted. Multiple running instances do not
  offer each other's active documents for recovery.
- Transient sketch drags, Move/Copy previews and feature-edit previews are not
  automatically saved as committed work. Shutdown flushes committed edits.

Implementation and local storage paths: [local-recovery.md](../local-recovery.md).
