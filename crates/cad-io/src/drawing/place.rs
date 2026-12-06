//! Where and how big a drawing lands: units, scale, stretch, skew,
//! rotation, mirroring and position as one exact [`Affine2`].
//!
//! The steps, in order: drawing units to millimetres; the anchor of the
//! drawing's box moved to the origin; stretch (non-uniform scale) and skew;
//! rotation; mirroring; a uniform scale (given, or computed so the placed
//! drawing fits a width, a height or a box); and the move to `at`. Scaling
//! by a known distance (pick two points of the drawing, give their real
//! distance) is a uniform scale of `wanted / measured`, which
//! [`Placement::scale_for_reference`] computes.

use super::{Affine2, Drawing};
use cad_math::{Point2, Vec2};
use serde::{Deserialize, Serialize};

/// The point of the drawing's box that lands at [`Placement::at`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Anchor {
    /// The file's own origin.
    Origin,
    /// The middle of the box.
    #[default]
    Center,
    /// Bottom left corner.
    BottomLeft,
    /// Bottom right corner.
    BottomRight,
    /// Top left corner.
    TopLeft,
    /// Top right corner.
    TopRight,
}

impl Anchor {
    /// Every anchor, by name.
    pub const ALL: [(Anchor, &'static str); 6] = [
        (Anchor::Origin, "origin"),
        (Anchor::Center, "center"),
        (Anchor::BottomLeft, "bottom_left"),
        (Anchor::BottomRight, "bottom_right"),
        (Anchor::TopLeft, "top_left"),
        (Anchor::TopRight, "top_right"),
    ];

    /// The anchor called `name`.
    pub fn from_name(name: &str) -> Option<Anchor> {
        let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        Anchor::ALL.iter().find(|(_, s)| *s == n).map(|(a, _)| *a)
    }

    /// The point of the box `(lo, hi)`.
    pub fn of(self, lo: Point2, hi: Point2) -> Point2 {
        match self {
            Anchor::Origin => Point2::ZERO,
            Anchor::Center => (lo + hi) * 0.5,
            Anchor::BottomLeft => lo,
            Anchor::BottomRight => Point2::new(hi.x, lo.y),
            Anchor::TopLeft => Point2::new(lo.x, hi.y),
            Anchor::TopRight => hi,
        }
    }
}

/// Fit the placed drawing into a size (millimetres), replacing `scale`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Fit {
    /// This wide.
    Width(f64),
    /// This high.
    Height(f64),
    /// Inside a box this wide and high (aspect kept).
    Box(f64, f64),
}

/// How a drawing is placed in the sketch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    /// Millimetres per drawing unit (the file's declared units, or the
    /// units / DPI chosen for a file that declares none).
    pub mm_per_unit: f64,
    /// Uniform scale after everything else.
    pub scale: f64,
    /// Fit to a size instead of `scale`.
    pub fit: Option<Fit>,
    /// Non-uniform stretch along x and y.
    pub stretch: [f64; 2],
    /// Skew angles (radians): `x += tan(skew[0])·y`, `y += tan(skew[1])·x`.
    pub skew: [f64; 2],
    /// Rotation (radians, counter-clockwise).
    pub rotate: f64,
    /// Mirror left-right.
    pub mirror_x: bool,
    /// Mirror top-bottom.
    pub mirror_y: bool,
    /// The point of the drawing's box that lands at `at`.
    pub anchor: Anchor,
    /// Where it lands (sketch coordinates, millimetres).
    pub at: Point2,
}

impl Default for Placement {
    fn default() -> Self {
        Placement {
            mm_per_unit: 1.0,
            scale: 1.0,
            fit: None,
            stretch: [1.0, 1.0],
            skew: [0.0, 0.0],
            rotate: 0.0,
            mirror_x: false,
            mirror_y: false,
            anchor: Anchor::Origin,
            at: Point2::ZERO,
        }
    }
}

/// Why a placement cannot be used.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum PlaceError {
    /// A value is zero, negative where it may not be, or not a number.
    #[error("{0}")]
    Invalid(String),
    /// Nothing to place.
    #[error("the drawing is empty")]
    Empty,
}

impl Placement {
    /// The scale that makes the distance `measured` (in placed units at
    /// scale 1) come out as `wanted`.
    pub fn scale_for_reference(measured: f64, wanted: f64) -> Option<f64> {
        (measured.is_finite() && wanted.is_finite() && measured > 0.0 && wanted > 0.0)
            .then(|| wanted / measured)
    }

    fn check(&self) -> Result<(), PlaceError> {
        let bad = |what: &str| Err(PlaceError::Invalid(what.to_string()));
        if !(self.mm_per_unit.is_finite() && self.mm_per_unit > 0.0) {
            return bad("the size of a drawing unit must be positive");
        }
        if !(self.scale.is_finite() && self.scale > 0.0) {
            return bad("the scale must be positive");
        }
        if self.stretch.iter().any(|s| !s.is_finite() || *s <= 0.0) {
            return bad("the stretch factors must be positive (use mirroring to flip)");
        }
        if self
            .skew
            .iter()
            .any(|a| !a.is_finite() || a.abs() >= 89f64.to_radians())
        {
            return bad("skew angles must be below 89 degrees");
        }
        if !self.rotate.is_finite() || !self.at.is_finite() {
            return bad("the rotation and position must be numbers");
        }
        if let Some(f) = self.fit {
            let ok = match f {
                Fit::Width(w) | Fit::Height(w) => w.is_finite() && w > 0.0,
                Fit::Box(w, h) => w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0,
            };
            if !ok {
                return bad("the size to fit must be positive");
            }
        }
        Ok(())
    }

    /// The transform for `drawing`.
    pub fn transform(&self, drawing: &Drawing) -> Result<Affine2, PlaceError> {
        self.check()?;
        let (lo, hi) = drawing.bounds().ok_or(PlaceError::Empty)?;
        let k = self.mm_per_unit;
        let anchor = self.anchor.of(lo, hi) * k;
        let to_mm = Affine2::translate(-anchor).then_after(&Affine2::scale(k, k));
        let shape = Affine2::scale(
            if self.mirror_x { -1.0 } else { 1.0 },
            if self.mirror_y { -1.0 } else { 1.0 },
        )
        .then_after(&Affine2::rotate(self.rotate))
        .then_after(&Affine2::skew(self.skew[0], self.skew[1]))
        .then_after(&Affine2::scale(self.stretch[0], self.stretch[1]));
        let unscaled = shape.then_after(&to_mm);
        let scale = match self.fit {
            None => self.scale,
            Some(fit) => {
                let (plo, phi) = drawing
                    .transformed(&unscaled)
                    .bounds()
                    .ok_or(PlaceError::Empty)?;
                let size: Vec2 = phi - plo;
                let s = match fit {
                    Fit::Width(w) => w / size.x,
                    Fit::Height(h) => h / size.y,
                    Fit::Box(w, h) => (w / size.x).min(h / size.y),
                };
                if !(s.is_finite() && s > 0.0) {
                    return Err(PlaceError::Invalid(
                        "the drawing has no width or height to fit".into(),
                    ));
                }
                s
            }
        };
        Ok(Affine2::translate(self.at)
            .then_after(&Affine2::scale(scale, scale))
            .then_after(&unscaled))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawing::{Contour, Seg, Shape};

    fn rect_drawing() -> Drawing {
        // 0..100 x 0..50 drawing units.
        let mut d = Drawing::default();
        d.layer("0");
        let p = [
            Point2::new(0.0, 0.0),
            Point2::new(100.0, 0.0),
            Point2::new(100.0, 50.0),
            Point2::new(0.0, 50.0),
        ];
        d.shapes.push(Shape {
            contours: vec![Contour {
                segs: (0..4)
                    .map(|i| Seg::Line {
                        a: p[i],
                        b: p[(i + 1) % 4],
                    })
                    .collect(),
                closed: true,
            }],
            ..Default::default()
        });
        d
    }

    fn placed_bounds(d: &Drawing, p: &Placement) -> (Point2, Point2) {
        d.transformed(&p.transform(d).unwrap()).bounds().unwrap()
    }

    #[test]
    fn units_anchor_and_position() {
        let d = rect_drawing();
        // 96 dpi pixels to millimetres, centred at (10, 20).
        let p = Placement {
            mm_per_unit: 25.4 / 96.0,
            anchor: Anchor::Center,
            at: Point2::new(10.0, 20.0),
            ..Default::default()
        };
        let (lo, hi) = placed_bounds(&d, &p);
        let w = 100.0 * 25.4 / 96.0;
        assert!((hi.x - lo.x - w).abs() < 1e-9);
        assert!(((lo + hi) * 0.5).distance(Point2::new(10.0, 20.0)) < 1e-9);
    }

    #[test]
    fn fit_stretch_skew_rotate_mirror() {
        let d = rect_drawing();
        let fit = |f| Placement {
            fit: Some(f),
            anchor: Anchor::BottomLeft,
            ..Default::default()
        };
        let (lo, hi) = placed_bounds(&d, &fit(Fit::Width(30.0)));
        assert!((hi.x - lo.x - 30.0).abs() < 1e-9 && (hi.y - lo.y - 15.0).abs() < 1e-9);
        let (lo, hi) = placed_bounds(&d, &fit(Fit::Box(30.0, 10.0)));
        assert!((hi.y - lo.y - 10.0).abs() < 1e-9 && (hi.x - lo.x - 20.0).abs() < 1e-9);
        // Stretch: twice as wide, same height.
        let p = Placement {
            stretch: [2.0, 1.0],
            ..Default::default()
        };
        let (lo, hi) = placed_bounds(&d, &p);
        assert!((hi.x - lo.x - 200.0).abs() < 1e-9 && (hi.y - lo.y - 50.0).abs() < 1e-9);
        // Skew 45° in x: the top edge shifts right by its height.
        let p = Placement {
            skew: [45f64.to_radians(), 0.0],
            ..Default::default()
        };
        let (lo, hi) = placed_bounds(&d, &p);
        assert!((hi.x - lo.x - 150.0).abs() < 1e-9, "{lo:?} {hi:?}");
        // Rotate a quarter turn about the bottom-left anchor, then mirror.
        let p = Placement {
            rotate: std::f64::consts::FRAC_PI_2,
            mirror_x: true,
            anchor: Anchor::BottomLeft,
            ..Default::default()
        };
        let (lo, hi) = placed_bounds(&d, &p);
        assert!(lo.distance(Point2::new(0.0, 0.0)) < 1e-9, "{lo:?}");
        assert!(hi.distance(Point2::new(50.0, 100.0)) < 1e-9, "{hi:?}");
        assert_eq!(Placement::scale_for_reference(40.0, 10.0), Some(0.25));
        assert!(Placement::scale_for_reference(0.0, 10.0).is_none());
    }

    #[test]
    fn bad_values_are_refused() {
        let d = rect_drawing();
        for p in [
            Placement {
                scale: 0.0,
                ..Default::default()
            },
            Placement {
                stretch: [-1.0, 1.0],
                ..Default::default()
            },
            Placement {
                skew: [1.6, 0.0],
                ..Default::default()
            },
            Placement {
                fit: Some(Fit::Width(f64::NAN)),
                ..Default::default()
            },
        ] {
            assert!(p.transform(&d).is_err(), "{p:?}");
        }
        assert_eq!(
            Placement::default().transform(&Drawing::default()),
            Err(PlaceError::Empty)
        );
        assert_eq!(Anchor::from_name("Bottom Left"), Some(Anchor::BottomLeft));
    }
}
