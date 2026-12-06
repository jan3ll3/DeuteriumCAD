# Behaviour specification: Data Panel, projects, versions and milestones

How designs are stored, listed, saved and versioned: the **Data
Panel** (projects, folders, designs), the **Save** flow with **Version
Description** and **Milestone**, the version history (**History** dialog,
**Promote** / **Save As Latest**, **Open** of older versions), upload,
export, trash, pins, search and the offline cache. The last sections map it
to DeuteriumCAD's *library*: the same behaviour over storage locations that are
plain folders (local or on a networked drive) or, later, a Google Drive, each
shown as a tab.

There are two models of this feature. With **collaborative editing**
every save is recorded as a *change* in a **History** dialog and the user
makes a version deliberately (**Create Version**); in the classic model
every save is a numbered *version* (**v1**, **v2**, …) and the user can
flag a version as a **Milestone**. Janelle asked for the milestone model,
which is also what a local folder can do without a server, so DeuteriumCAD
follows the classic model and borrows the collaborative model's
**History** wording where it is clearer. Both are described; the mapping
says which one DeuteriumCAD implements.

## Table of contents

1. The Data Panel
2. Projects, folders and designs
3. Save, versions and milestones
4. Version history: open, promote, Save As Latest
5. Upload, export, trash, recovery
6. Offline cache and hubs
7. DeuteriumCAD mapping: the library
8. Design of the library (storage layout, backends, commands)
9. Acceptance statements

---

## 1. The Data Panel

- The Data Panel is hidden by default; **Show Data Panel** (the grid icon at
  the top-left of the application bar) opens it; **Ctrl+Alt+P** (Windows) /
  **Option+Command+P** (macOS) toggles it. It slides in at the left of
  the canvas and stays open until closed.
- Top of the panel: a drop-down **project filter** (for example **All
  Projects**, **PINNED** once a project is pinned), a **search** box that
  searches *inside* projects (design and folder names), not project
  names, and **New Project**.
- The panel has sections **Projects** and **Samples** (sample files that
  ship with the application; DeuteriumCAD has none).
- Projects list: name, thumbnail, last-updated; sortable by name or last
  updated. Hover shows **Pin** / **Unpin**; pinned projects move
  to the top and get the **PINNED** filter.
- Double-click a project to enter it. Inside: a **breadcrumb** path at the
  top (project name, folder names, Home icon; a long path collapses to an
  ellipsis that lists the whole path when clicked) and **Return to project
  list** (left arrow) at the top-left. Folders are listed first, then
  designs. Double-click a folder to enter it, a design to open it.
- Buttons inside a project: **New Folder**, **Upload**; a single combined
  button may offer both.
- Each design row shows a thumbnail, the name, the version number **vX**
  (lower-right of the thumbnail, a drop-down), the milestone flag in the
  upper-right of the thumbnail when its latest version is a milestone, and an
  expand arrow that reveals details with tabs **History** (versions),
  **Uses**, **Used In**, **Drawings**.
- A progress bar at the bottom of the panel shows uploads; **View Job
  Status** (clock icon, top-right of the application bar) lists jobs.
- **Filter** at the bottom of the project list narrows projects by typed
  name.

## 2. Projects, folders and designs

- A **project** is the top level: a shared workspace holding folders,
  designs, drawings and uploaded files, with members and roles. New
  projects are **secret** (private) by default; project types are
  open, closed, secret and folder-level.
- **New Project** asks only for a name. Projects are archived, not
  deleted (an **Archive** entry instead of Delete; archived projects can be
  reactivated).
- **New Folder** inside a project or folder asks for a name and Enter.
  Folders nest without limit. Right-click a folder: **Rename**, **Move
  to Trash**.
- A **design** right-click menu offers **Open**, **Rename**, **Move**,
  **Copy**, **Move to Trash**, **Create Milestone** (classic hubs),
  **History** / **Version History**, **Share**, **Details**, **Export**.
- **Rename**: in-place name field, Enter commits; the name changes
  everywhere it is referenced; name changes are not versioned.
- **Move**: dialog to pick a destination project and folder (or create one);
  Ctrl/Cmd-click selects several designs; comments move with the design.
  There is no drag and drop in the Data Panel.
- **Copy**: dialog **Copy To** with the project/folder; related drawings may
  be included; the copy is independent and external references still point
  at the originals.
- Permissions (Viewer, Reader, Editor, Manager, Folder Admin) and member
  management exist only in the web client; out of scope for a local
  library.

## 3. Save, versions and milestones

Classic model (what DeuteriumCAD implements):

- **File > New** (Ctrl+N) creates an untitled design; the first **Save**
  opens the **Save** dialog with **Name** and **Location** (a project/folder
  tree with **New Folder** and **New Project** buttons); the default location
  is the active project. The design becomes **v1**.
- Every later **Save** (Ctrl+S) opens a dialog with **Version Description**
  (free text, visible to everyone with access) and a **Milestone** check
  box; **OK** writes a new numbered version (**v2**, **v3**, …) with the
  description, author and time. Milestones are not available on the
  first save.
- A **milestone** is a version flagged as an important iteration. It carries
  an optional **milestone name** in addition to the version description;
  the milestone icon shows in the upper-right corner of the design's
  thumbnail (when the latest version is a milestone) and next to the version
  in the version list. Milestones are available on every hub, single-user
  (personal) storage included.
- **Create Milestone** later: from the version drop-down (hover a version,
  **More**, **Create Milestone**), from the design's right-click menu, or in
  the web client; asks for a version description and milestone name.
  **Edit Milestone** changes an existing milestone's name/description.
- **Save As** (File menu) saves a copy under a new **Name** and **Location**
  (same dialog with New Folder / New Project); the copy starts at v1; the
  original keeps its history.
- The title tab shows the design name and a dirty marker; closing a tab with
  unsaved changes prompts to save. Saving while a design is
  **out of date** (an older version is open and newer ones exist) is refused;
  **Save As Latest** is the way out (§4).
- A new version's description is visible to everyone with access to the
  project, and the data panel lists the new version at once.

Collaborative-editing model, for reference:

- **Save** records a *change* with a timestamp in the **History** dialog and
  never creates a version; an optional description can be added to a save
  afterwards in the History panel.
- **File > Create version** (also Browser right-click > **Create version**,
  and **Create version** in the History dialog) opens **Create Version**
  with a description; versions get an auto-assigned number shown in the
  description. In this model milestones are called versions.
- Exports are recorded in the History with an export index in the file
  name.

## 4. Version history: open, promote, Save As Latest

- The version list (classic): click **vX** on the design's thumbnail or
  expand the design and open the **History** tab; the newest version is at
  the top and is the one a double-click opens; the first three versions show,
  **Show All # Versions** expands the rest; each entry shows the number, the
  description, the author and the time, and the milestone flag.
- Version sizes (an extension): each version shows its size on disk in the
  hub ("812 B", "12.4 KB", "3.1 MB", powers of 1000), and the
  version list opens with a line giving the version count and the design's
  total size over all versions; a hub that cannot report a size shows none.
  `library.versions` returns `size` / `size_text` per version and
  `total_size` / `total_size_text` for the design. Versions are opaque bytes
  to the library (the native file is a binary container), never text.
- Hover a non-current version: **More** menu with **Open** (opens that
  version read-only in a new document tab, marked **Out-of-Date** in the
  application bar and with a warning icon on the root component), **Create
  Milestone**, **Copy**; **Promote** can also be offered directly on
  hover.
- **Promote** / **Save As Latest**: makes an older version the latest by
  writing a *new* version whose content is the older one (the history keeps
  every version; promoting v2 of three versions creates v4 = v2).
  The dialog warns that the new version will not contain the changes made
  in any newer versions, then asks for a **Version Description** and an
  optional **Milestone**. Editing an out-of-date version and choosing
  **File > Save As Latest** does the same with the edits.
- **Open** of several versions puts each in its own tab for side-by-side
  comparison; an older version is read-only until saved as a new design
  (**Save As**) or as latest.
- The collaborative **History** dialog adds filters by change type and lets
  a timestamp be clicked to open that state.

## 5. Upload, export, trash, recovery

- **Upload** (Data Panel button, or **File > Upload**): dialog with a **Drag
  and Drop Here** area, **Select Files**, the target **Location** with
  **Change Location**, and **Upload**; files land in the current folder as
  v1; a job runs in **Job Status** and survives a closed window or a lost
  connection. Upload takes many CAD formats; DeuteriumCAD uploads its own
  `.cadt` documents and the formats it imports (STEP, STL, OBJ).
- **File > Export**: dialog with **Name**, **Type** (the native format,
  STEP, STL, OBJ, IGES, SAT, 3MF, DXF, DWG, FBX, SKP, SMT, USDz and other
  exchange formats) and **Location** (a local file); exports are not associative.
  DeuteriumCAD exports STEP, STL and OBJ (`io.export`).
- **Move to Trash** (design or folder right-click; Ctrl/Cmd-click for
  several): the item goes to the project's **Trash** folder keeping its
  folder structure; **Restore** returns it to its original place; **Delete
  forever** removes it; trash management is in the web client. Deleting
  a folder deletes its contents.
- **File > Recover Documents** lists locally cached recovery files after a
  crash: **Open** (then Save makes it the latest version) or **Delete**.

## 6. Offline cache and hubs

- Data lives in a **hub** (personal or team); the Data Panel shows one hub at
  a time and a hub switcher at its top.
- Opened designs are cached locally; **Offline mode** (automatic on
  outage or no connection, manual from **Job Status**) allows editing cached
  designs; uploads, new folders, milestones/versions and history are
  unavailable offline; saves queue and sync "last save wins".
  Designs, folders and projects can be cached deliberately for a number of
  days set in preferences.
- **Open from my computer** opens a local file outside any project; saving
  it then asks for a Location in the hub.

---

## 7. DeuteriumCAD mapping: the library

DeuteriumCAD's equivalent is the **library**: one or more **hubs**, each a storage
location shown as a tab in the Data Panel. The first backend is a plain
folder (local disk or a mapped/networked drive) configured in preferences;
the second will be a Google Drive folder through its API. Everything the
panel does goes through `library.*` commands, so the MCP server and tests get
it too.

| Target behaviour | DeuteriumCAD library | Status |
|------------------|-----------------|--------|
| Data Panel toggled by the grid icon / Ctrl+Alt+P (1) | `View > Data Panel`, the grid icon at the left of the application bar, `Ctrl+Alt+P` | OK (`cad-app/src/data_panel.rs`; open state and width kept with the layout) |
| Hub switcher (6) | tabs at the top of the panel, one per configured hub; `library.hubs`, `library.add_hub` (kind `folder` with a path, or kind `gdrive` restored from a refresh token), `library.remove_hub`; Google Drive through the Drive API (`cad_library::gdrive`, OAuth consent with `library.drive_login` / `drive_finish`) | OK (folder and Google Drive tabs; Edit > Preferences > Library adds folders and Google Drives with the browser sign-in) |
| Projects list, pins, search, filter (1) | `library.list` at the hub root lists projects with `pinned`, `updated`; `library.pin`; the search box filters designs and folders of the open project by name | OK (the search box filters the projects at the root and searches every folder of the open project inside one; no sort menu) |
| New Project / New Folder (2) | `library.new_project`, `library.new_folder`; in-panel name field, Enter | OK |
| Breadcrumbs, double-click to enter/open (1) | breadcrumb row with Home; `library.open` on double-click | OK (no ellipsis for long paths: the row wraps) |
| Design row: thumbnail, name, vX, milestone flag, History (1, 4) | name, `vN`, flag; `library.versions` for the history list; thumbnails GAP | PARTIAL (name, `vN`, flag, the version list with Open / Promote / Create and Edit Milestone; no thumbnails, no Uses / Used In / Drawings tabs; every version is listed, no Show All) |
| First Save: Name + Location dialog (3) | `library.save` with `hub`, `path` (project/folder), `name`; the dialog's location tree offers New Folder / New Project | OK |
| Later saves: Version Description + Milestone (3) | `library.save` with `description`, `milestone` (name); writes `vN+1`; Ctrl+S opens the dialog | OK (the Save Version dialog) |
| Save As (3) | `library.save_as`: a new design at v1, the open document now belongs to it | OK (File > Save As…, Ctrl+Shift+S; File > Save to File… writes a plain `.cadt`) |
| Create Milestone / Edit Milestone on any version (3) | `library.set_milestone {version, name, description}` and clearing it | OK (version list and the design's right-click menu; Remove Milestone) |
| Open an older version read-only, Out-of-Date marker (4) | `library.open {version}` sets the session's design ref with that version; Save is refused ("out of date"); the title shows `(v2, out of date)` | OK (one document at a time: no side-by-side tabs) |
| Promote / Save As Latest (4) | `library.promote {version, description, milestone}` writes a new version with the old content (or the edited content from an out-of-date document) | OK (the Promote and Save As Latest dialogs with the warning) |
| Upload (5) | `library.upload {file}` copies a `.cadt` as v1 or imports STEP/STL/OBJ then saves v1 | PARTIAL (Upload button and File > Upload… for `.cadt` files; no drag and drop, no job status; other formats are imported and saved) |
| Export (5) | `io.export` unchanged (local file) | OK |
| Move to Trash / Restore / Delete forever (5) | `library.trash`, `library.restore`, `library.delete` (project `.trash` folder keeps the structure) | OK (the project's Trash entry; Delete forever asks first) |
| Rename / Move / Copy (2) | `library.rename`, `library.move`, `library.copy` (copy keeps the version history) | OK (rename in place; Move… / Copy… with a location tree; one item at a time) |
| Recover Documents (5) | GAP | GAP |
| Offline cache, permissions, members, comments, drawings tabs (6, 2) | not applicable to a folder hub; Google Drive gets a local cache later | GAP |

## 8. Design of the library

**Crate `cad-library`** (pure Rust, below `cad-api`; no network code in the
folder backend, so it builds for the desktop and, with `std::fs` gated, for
the browser).

Storage layout of a folder hub (`root` is the configured folder):

```
<root>/.deuteriumcad-hub.ron            hub marker: { name, created }
<root>/<Project>/                  one directory per project
<root>/<Project>/project.ron       { pinned, created, archived }
<root>/<Project>/<Folder>/...      folders nest freely
<root>/<Project>/.../<Name>.cadtd/ a design: a directory bundle
    design.ron                     { name, created, versions: [ { number, description,
                                     milestone: Option<name>, author, time, size } ] }
    v1.cadt, v2.cadt, ...          the document at each version (native format)
<root>/<Project>/.trash/...        trashed folders and designs, original paths kept
```

Rules:

- A version is immutable once written; **Save** appends `v(N+1).cadt` and
  the metadata entry; **Promote** appends a copy of an older version's file;
  **Create/Edit Milestone** changes only metadata. Writes go to a temporary
  file then rename, so a crash or a flaky network drive never leaves a
  half-written version.
- Names: project, folder and design names are file-system names; the panel
  refuses `/ \ : * ? " < > |` and leading dots, and rejects a duplicate name
  in the same folder.
- `design.ron` is the source of truth for versions; a `vN.cadt` without an
  entry is ignored and reported by `library.check`.
- Timestamps are seconds since the Unix epoch (UTC) formatted at the UI;
  the author is the OS user name.
- The `Store` trait has every operation of §7 and is implemented by
  `FolderStore` and by `gdrive::DriveStore` over Drive's v3 REST API (the
  same folder layout under My Drive; a design folder's `appProperties` carry
  its latest version, milestone flag and version count so listings need no
  downloads; Drive's own trash with the original path in `appProperties`;
  the API behind a `Transport` trait with an in-memory mock for tests and an
  HTTPS transport behind the `gdrive` feature; OAuth 2.0 installed-app flow
  with PKCE and a loopback redirect, scope `drive.file`).

**Session**: `Session.library` holds `Option<DesignRef { hub, path, version,
latest }>` beside `Session.path`; `document.save` on a library document is
`library.save`; opening a local file (`document.open`) clears it.

**Data Panel GUI** (`cad-app/src/data_panel.rs`): a left slide-out ahead of
the browser panel, toggled by the grid icon and `Ctrl+Alt+P`; tabs per hub;
project list with Pin and the project filter; breadcrumbs; New Project / New
Folder / Upload; rows with name, `vN`, the milestone flag, an expand arrow
that shows the version list (Open, Promote, Create Milestone on hover); the
right-click menu of §2; dialogs: **Save** (Name, Location tree with New
Folder / New Project), **Save Version** (Version Description, Milestone
check box, milestone name), **Save As Latest** (warning, then the same two
fields), **Move** / **Copy To** (location tree), **Rename** (inline).
Preferences: the hub list (name, kind, path) in the eframe storage next to
`UiLayout`, editable in **Edit > Preferences > Library** with **Add
Folder…** (a native folder picker, guarded like the other dialogs) and
**Remove**.

## 9. Acceptance statements

- **LIB-01** Given a hub folder with no marker, when it is added as a hub, then `.deuteriumcad-hub.ron` is written and the panel shows an empty project list. Status: OK in the GUI (`a_default_hub_is_made_on_first_run_only`, `projects_and_folders_are_made_in_the_panel` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-02** Given a hub, when **New Project** is used with name `Bracket`, then `<root>/Bracket/project.ron` exists and the project appears in the list. Status: OK in the GUI (`projects_and_folders_are_made_in_the_panel` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-03** Given a new untitled document, when Ctrl+S is pressed, then the **Save** dialog asks for Name and Location; after OK the design exists as `v1` and the title shows the name. Status: OK in the GUI (`the_first_save_asks_for_a_name_and_a_location` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-04** Given a saved design, when Ctrl+S is pressed, then the dialog asks for a **Version Description** and offers **Milestone**; OK writes `v2` with that description and the panel shows `v2`. Status: OK in the GUI (`save_version_asks_for_a_description_and_a_milestone` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-05** Given v1..v3, when v2 is promoted with a description, then v4 exists with v2's content, v3 is still listed, and the open document is v4. Status: OK in the GUI (`the_version_list_promotes_and_flags_milestones` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-06** Given a version flagged as a milestone, then the flag shows next to that version and, when it is the latest, on the design's row; **Create Milestone** on a later version moves the row flag. Status: OK in the GUI (`the_version_list_promotes_and_flags_milestones` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-07** Given v1..v3, when v2 is opened, then the document is read-only for Save (Save says the design is out of date and offers Save As Latest), the title says `v2`. Status: OK in the GUI (`an_older_version_is_out_of_date_until_saved_as_latest` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-08** Given a design, when **Move to Trash** is chosen, then it leaves the folder and `library.list` of the trash shows it at its original path; **Restore** puts it back; **Delete forever** removes the bundle. Status: OK in the GUI (`trash_restore_and_delete_forever` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-09** Given a design, when it is renamed, then its bundle directory and `design.ron` name change and the version history is intact. Status: OK in the GUI (`rename_in_place_commits_on_enter_and_cancels_on_esc` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-10** Given a design, when it is copied to another folder, then the copy has the same versions and the original is untouched. Status: OK in the GUI (`copy_and_move_pick_a_location` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-11** Given two hubs configured, then the panel shows one tab per hub and the open document's tab is the one it was saved in. Status: OK in the GUI (`two_hubs_are_two_tabs_and_the_open_documents_hub_is_shown` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-12** Given a `.cadt` file on disk, when it is uploaded into a folder, then a design with v1 equal to that file exists there. Status: OK in the GUI (`upload_and_plain_files` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-13** Given a document that was opened with `document.open` from a plain file, when it is saved with Ctrl+S, then it saves to that file and not into a hub. Status: OK in the GUI (`upload_and_plain_files` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
- **LIB-14** Given a hub on a path that no longer exists, then the panel's tab shows the problem and the other hubs still work. Status: OK in the GUI (`a_broken_hub_shows_its_problem_and_the_others_still_work`, `open_state_width_and_hubs_survive_a_restart`, `a_google_drive_hub_without_a_sign_in_shows_its_problem` in `cad-app/src/data_panel/tests.rs`) and the commands (`cad-api/src/tests/library.rs`).
