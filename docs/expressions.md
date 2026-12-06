# Parameters and expressions

Expressions drive user parameters, sketch dimensions and feature values
(distances, angles, counts, sizes).

## Syntax

```
10            plain number (a length context treats it as mm, an angle context as degrees)
10 mm  2.5in  length with unit: mm, cm, m, in, ft
45 deg  1 rad angle with unit
width / 2     reference to a parameter
2 * (a + b)   arithmetic: + - * / ^ and parentheses, unary minus
sin(30)       trig: sin cos tan take angles (plain numbers are degrees)
asin(0.5)     inverse trig returns angles
sqrt abs floor ceil round min max pow pi
```

Lengths evaluate to millimetres, angles to radians internally; the UI shows
`mm` and `deg`. Mixing a length with an angle is an error, as is referencing
an unknown or cyclic parameter. Errors are shown in the parameters table and
the feature that uses the expression is marked failed (its bodies pass
through unchanged).

## Where expressions live

- `parameter.set name expression` — the parameters table.
- Sketch dimensions: a dimensional constraint can hold an expression
  (`sketch.set_dimension`, or type it into the dimension label). Typing
  `Width=50` creates the user parameter `Width = 50 mm` (`deg` for an
  angle) and binds the dimension to `Width`.
- Feature fields: extrude distance, revolve angle, plane offset, primitive
  sizes, pattern spacing/count/angle.

Renaming a parameter rewrites every expression that references it. A
parameter that an expression references cannot be deleted.

## Model parameters

Every sketch dimension is a model parameter named `d1`, `d2`, … in
creation order (a deleted dimension's name is not reused). Any expression
may use it: `d1 / 2` in another dimension, `d3` as an extrude distance,
`depth = d2 * 2` as a user parameter. Its value is the dimension's length
in mm or its angle: the evaluated expression of a dimension that has one,
otherwise the set value, or the current measurement of a driven
(reference) dimension. `parameter.list` lists model parameters after the
user parameters; `parameter.set d1 …` changes the dimension;
`parameter.rename` or `sketch.rename_dimension` gives it a name of its own
(`Width`), rewriting every reference. Parameter names must be identifiers
that are not units, functions or `pi`, and user and model parameters share
one namespace.
