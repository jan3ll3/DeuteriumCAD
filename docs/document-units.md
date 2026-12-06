# Document units and settings

Open **File → Document settings** to choose length and angle units, decimal
precision, grid spacing and snap increment. These settings are saved in native
design files and library versions. Blank grid spacing means adaptive spacing;
a blank snap increment follows the grid. Existing application grid preferences
remain the fallback when no document spacing is set. Snap increments apply when Snap to Grid
is enabled. Settings changes support Undo and Redo.

Bare text uses the document's units. Explicit units override that default, so
an inch document accepts `1`, `1in`, `25.4mm`, `2.54cm` or `1/12ft` for the same
length. Fractions such as `1/2in` and `2 1/2in`, feet and inches such as
`5ft 3in` or `5′ 3″`, Unicode `µm` / `μm` and `90°`, scientific notation,
and common full unit names are accepted. Suffixes are case insensitive.

Supported length presets are `nm`, `um`, `mm`, `cm`, `dm`, `m`, `km`, `thou`
(`mil`), `in`, `ft`, `yd`, `mi`, and `nmi`. Angular presets are `deg`, `rad`,
`grad` (`gon`), `turn` (`rev`), `arcmin`, and `arcsec`.

Expressions can mix compatible units, for example `1in + 2mm` or `Width + 1`.
Bare addends use the document's default units; multiplication factors stay
dimensionless. Counts, directions, scales and ratios remain dimensionless.
Wrong physical dimensions, unknown suffixes and nonfinite values are rejected.

Sketch input boxes, dimension edits, generic command forms, feature edits and
the API share the converter. Parameters, sketch labels and Measure display
document units and precision; Measure converts area and volume too. Display
precision never changes modelling accuracy. Changing units never rescales
existing geometry or stored feature expressions. A typed value (a bare
number, a number with a unit, a fraction, a compound length) reaches the
command as a plain number in millimetres or degrees, so a dimension typed
as `2` in an inch document stays a value (editable and draggable, no `fx:`)
whose label reads `2 in`; a typed expression (`Width * 2`, `2 + 3`) is saved
as an expression with its meaning pinned to physical units.

For API clients, `document.settings` lists settings and supported units;
`document.set_settings` accepts a partial `settings` object. For example:

```json
{"settings":{"length_unit":"in","angle_unit":"deg","length_precision":4,"grid_spacing_mm":6.35,"snap_increment_mm":3.175}}
```

JSON numbers retain the existing API convention: coordinates in millimeters
and angular command values in degrees. To use a document default or an explicit
suffix, send text, e.g. `"1"` or `"1in"`. Vector components can mix numbers and
unit-bearing text. User parameter expressions without a physical unit remain
dimensionless; give those parameters an explicit suffix when defining a length
or angle. Older native documents without settings open with millimeters and
degrees. Mass units and document material defaults remain future work.

## Validation and preview

The Document units validation workflow checks formatting, workspace Clippy,
document/API/native-persistence tests, and native UI tests. Its
`document-units-preview` artifact contains a rendered settings dialog after
the opening animation has settled. Validation does not modify the branch.
