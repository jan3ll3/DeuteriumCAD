# Document units and settings

Target behaviour: **Document Settings** (the node at the top of the
browser, or File > Document Settings) sets the units of the active design:
millimeters, centimeters, meters, inches or feet; angles are entered and
shown in degrees. **Preferences > Default Units** chooses the units a new
design starts with. Changing a document's units changes how values are
displayed and how bare numbers are read; existing geometry keeps its size.
A value typed with a unit suffix converts (`2 in` in a millimeter document
is 50.8 mm), and dimension and parameter expressions can mix units
(`10 mm + 1 in`) and reference parameters by name. Expression text is kept
as typed, and a dimension is marked with `fx` when an expression with
parameters or operators drives it (to verify).

DeuteriumCAD: **File > Document settings…** (also from the sketch Grid Settings
menu) holds the document's length unit, angle unit, the display precision
of each, a fixed grid spacing and a snap increment, saved in the document
and changed as one undo step (`document.settings`,
`document.set_settings`). 13 length units (nm to nautical mile) and 6
angle units (deg, rad, grad, turn, arcmin, arcsec) are offered.
Bare numbers typed into sketch boxes, dimension editors, feature dialogs,
command forms and command text arguments are read in document units and
reach the commands as plain values in millimetres and degrees: a dimension
typed as `2` in an inch document is a value (editable and draggable, no
`fx:`) whose label reads `2 in`. A typed expression (`Width * 2`, `2 + 3`)
is stored as an expression with its units frozen. Numeric JSON arguments
keep the commands' canonical millimetres and degrees. Changing units or
precision never rescales geometry or stored expressions. See
[../document-units.md](../document-units.md) for the input grammar and the
supported presets.

Acceptance:

- UNITS-01 A `.cadt` saved before settings existed opens with mm, degrees,
  3 and 2 decimal places.
- UNITS-02 `document.set_settings` is one undo step; an invalid value
  changes nothing.
- UNITS-03 In an inch document a line drawn with `2` typed in its length
  box is 50.8 mm long, its dimension has no expression and its label reads
  `2 in`.
- UNITS-04 `1in + 2mm`, `2 1/2in`, `5ft 3in`, `90°` and `1 µm` parse to
  27.4 mm, 63.5 mm, 1600.2 mm, π/2 and 0.001 mm.
- UNITS-05 Changing the length unit leaves every body's volume and every
  stored expression unchanged.
