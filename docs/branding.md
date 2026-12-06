# DeuteriumCAD branding

The display name is **DeuteriumCAD**. The desktop window, document titles,
application bar, About screen and document chooser labels use this name. The
blue orbit artwork is adapted into a transparent 256-pixel PNG for the native
window icon and in-app logo; the original JPEG is kept in
`crates/cad-app/assets/deuteriumcad-source.jpg`.

Launch with `cargo run -p cad-app` or the `deuteriumcad` binary; the MCP server
is `deuteriumcad-mcp`.

## Renamed from cadtool

The project was called cadtool before, and the app shipped briefly as
dueteriumCAD. Every name now reads DeuteriumCAD (`deuteriumcad` where it is an
identifier). What older builds saved still loads:

| What | Now | Still read |
|------|-----|------------|
| Preferences folder (application ID) | `deuteriumcad` | `cadtool`: copied over on first launch |
| Preference keys | `deuteriumcad_layout`, `deuteriumcad_library`, `deuteriumcad.local_recovery.v1` | the `cadtool` keys |
| Recovery folder | `DeuteriumCAD/Recovery` | `dueteriumCAD/Recovery`: moved over |
| Default library folder | `Documents/DeuteriumCAD Library` | `Documents/cadtool Library` when only it exists |
| Library env var | `DEUTERIUMCAD_LIBRARY` | `CADTOOL_LIBRARY` |
| Design files (`.cadt`) | format `deuteriumcad`, manifest `deuteriumcad.ron` | format `cadtool`, manifest `cadtool.ron` |
| Folder hub marker | `.deuteriumcad-hub.ron` | `.cadtool-hub.ron` |
| Design metadata | `deuteriumcad-design` | `cadtool-design` |
| Google Drive `appProperties` | `deuteriumcad`, `deuteriumcad_*` | `cadtool`, `cadtool_*` |
| Sketch clipboard | `deuteriumcad.sketch-clip` | `cadtool.sketch-clip` |

Files written by this build carry the new names, so older builds do not open
them. The test fixtures under `crates/cad-api/tests/fixtures` keep the old
names on purpose, to check that old designs still open.

## Startup

The Windows executable uses the GUI subsystem, so opening it directly does not
spawn a console window. Launch displays a borderless graphical splash with the
app icon, an animated activity strip and a loading message, then reveals the
workspace with its normal window controls. File launches name the design being
opened. The splash paints a complete frame before workspace initialization.
Closing the splash before initialization does not overwrite app preferences.
The activity strip is indeterminate; it does not claim a loading percentage.
A brief 350 ms minimum avoids a flash on fast starts.

Launching through a terminal or `cargo run` still leaves that terminal open;
the app does not close the shell that launched it. GPU/window setup occurs
before the splash; during synchronous model loading the displayed splash
remains visible, but its animation pauses until initialization returns.

![Startup splash](ui-preview/startup-splash.png)

## Preview

![About DeuteriumCAD](ui-preview/about.png)

![Application appearance](ui-preview/appearance-settings.png)
