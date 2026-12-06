# UI themes and dock layout

The modern UI uses the Rust/egui desktop interface and vector icons; the CAD
kernel and modelling commands are unchanged by it.

## Modern UI experiment

The application header is one compact row on its own darker surface, and it
is the window's title bar (the operating system's is off, except on macOS):
the logo, the menus, the workspace tabs as rounded selection pills (none in a
sketch, FORM alone in the Form environment), the document's name, a clickable
command search and the minimize, maximize / restore and close buttons. Its
empty part moves the window (Windows snaps it as usual), a double click there
maximizes or restores it, and the window's edges resize it
(`cad-app/src/window_frame.rs`); tools sit in quiet,
rounded surface groups with readable dropdown titles. The browser and inspector
use a consistent accent marker, title and dock controls, with more room around
their contents. Navigation floats in a rounded toolbar above the history strip.

Tool menu rows are 28 points high, have a minimum width of 220 points, and long
menus scroll within the window. Selected tools, menu rows and the draggable
history cursor use the current theme accent. The tool-dialog OK action has an
accent fill and outline. Tooltips still appear immediately, and compact, hidden
and focus layouts continue to work.

Generate full design, sketch and menu previews in Carbon, Aluminum and Iridium:

```sh
DEUTERIUMCAD_PREVIEW_DIR=target/modern-ui-preview cargo test -p cad-app preview_modern_ui
```

Carbon sketch workspace:

![Modern Carbon sketch workspace](ui-preview/modern-sketch-carbon.png)

[Carbon design workspace](ui-preview/modern-design-carbon.png),
[Aluminum design workspace](ui-preview/modern-design-aluminum.png),
[Iridium sketch workspace](ui-preview/modern-sketch-iridium.png), and
[Create menu](ui-preview/modern-create-menu.png).

## Themes

Use the **Appearance** menu for a quick preset switch, or open
**Edit > Preferences > Appearance** for colour swatches and layout controls.

| Preset | Chrome | Accent |
| --- | --- | --- |
| Carbon | Neutral charcoal | Blue |
| Aluminum | Light studio grey | Blue |
| Cobalt | Deep navy | Ice blue |
| Titanium | Warm dark grey | Amber |
| Copper | Deep bronze | Copper |
| Chromium | Cool silver | Teal |
| Iridium | Smoky violet | Lavender |
| Gold | Ink black | Gold |

All presets retain a dark modelling canvas for the existing sketch colours and
constraint glyphs. The ribbon groups, tool families, browser tree, sketch
palette, navigation tools and timeline keep their established grouped-toolbar
behaviour. Theme selection survives a restart. Previously saved Graphite, Light and
Midnight choices automatically map to Carbon, Aluminum and Cobalt.

The viewport's hover and selection colours follow the theme accent
(`appearance::Highlight`, `ThemePreset::highlight`). Accents are brightened for
the dark canvas; hover is lighter and selection has a stronger tint. Thick edge
lines retain at least 3:1 contrast against every canvas, and profile selection
has a stronger alpha than hover.

## Make room for the canvas

Every dock has **Expanded**, **Minimized** and **Hidden** states in
**View > Toolbar and panel layout**, also available in Appearance preferences.
These apply to the ribbon, browser, properties/sketch palette, timeline,
navigation, status bar, messages and Data Panel.

- **−** minimizes a panel or toolbar to an edge rail. Click its title or **»**
  to expand it again.
- **×** hides it completely. Restore it from View or Appearance preferences.
- Right-click the ribbon background to minimize or hide the ribbon.
- The existing View visibility switches still control whether a panel is enabled.
- **Focus** on the application bar temporarily hides all docks. **Restore UI**
  returns the previous arrangement. Focus mode is not saved between runs.
- **View > Reset Layout** restores panel widths and default dock states while
  preserving the selected theme and sketch preferences.

## Real application previews

The branch's `UI branch checks and previews` Actions workflow runs Clippy, the
desktop UI tests, and the existing CPU headless renderer. It saves the real UI
frames under `docs/ui-preview/` on this branch and as the `ui-screenshots`
artifact. These are UI captures; the headless renderer omits GPU-rendered solids
and the GPU grid. The sketch geometry is drawn by the application's normal
overlay renderer.

Generate them locally with:

```sh
DEUTERIUMCAD_PREVIEW_DIR=target/ui-preview cargo test -p cad-app appearance::tests::preview_appearance
```

The workflow only runs on this UI branch, has a 30-minute timeout and does not
publish or merge the changes.

## Gallery

Carbon:

![Carbon](ui-preview/theme-carbon.png)

Aluminum:

![Aluminum](ui-preview/theme-aluminum.png)

Cobalt:

![Cobalt](ui-preview/theme-cobalt.png)

Titanium:

![Titanium](ui-preview/theme-titanium.png)

Copper:

![Copper](ui-preview/theme-copper.png)

Chromium:

![Chromium](ui-preview/theme-chromium.png)

Iridium:

![Iridium](ui-preview/theme-iridium.png)

Gold:

![Gold](ui-preview/theme-gold.png)

Minimized docks:

![Minimized docks](ui-preview/docks-minimized.png)

Appearance settings:

![Appearance settings](ui-preview/appearance-settings.png)

Focus canvas:

![Focus canvas](ui-preview/focus-canvas.png)
