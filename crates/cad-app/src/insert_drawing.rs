//! INSERT > Insert SVG and Insert DXF (`docs/behaviour/insert-svg-dxf.md`
//! §11.2): choose a file, read it on a worker thread with a progress bar and
//! Cancel, then place, heal and check it in a floating dialog with a live
//! preview on the sketch plane, and insert it with one `sketch.import_drawing`
//! (one undo step, the same command the MCP server offers).
//!
//! The preview splits the placement `M` of the command
//! (`cad_io::drawing::place::Placement::transform`) into `M = E · L`: `L`
//! (units, stretch, skew and the uniform scale) changes lengths, so healing
//! runs on the drawing under `L`; `E` (rotation, mirroring and the move) is
//! an isometry that only carries the healed curves, their flattened
//! polylines and the issues to the sketch. Moving or turning the drawing
//! therefore never re-heals or re-flattens; a scale, unit, layer or
//! tolerance change re-heals once (not during a drag: on release).
//!
//! In a sketch the drawing goes into the active sketch. In model mode it goes
//! into a new sketch on a plane: XY, or a selected planar face, or the plane
//! or face clicked while the dialog asks for one (it does at first);
//! the command's `plane` argument makes that sketch in the same
//! undo step, and the new sketch is active afterwards.

mod dialog;
#[cfg(test)]
mod tests;
mod view;

use crate::app::{CadApp, PlanePick};
use cad_doc::{FeatureId, FeatureKind, PlaneRef};
use cad_io::drawing::heal::{HealOptions, Healed, heal};
use cad_io::drawing::place::{Anchor, Fit, Placement};
use cad_io::drawing::{
    Affine2, Drawing, DxfOptions, Format, Progress, Seg, SvgOptions, UnitSource, read_dxf_bytes,
    read_svg_bytes,
};
use cad_math::{Frame, Point2, Vec2};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub use view::{draw, interact};

/// The units offered for a file: short name, long name, millimetres per
/// drawing unit.
pub const UNITS: [(&str, &str, f64); 9] = [
    ("mm", "millimetres", 1.0),
    ("cm", "centimetres", 10.0),
    ("m", "metres", 1000.0),
    ("in", "inches", 25.4),
    ("ft", "feet", 304.8),
    ("pt", "points (1/72 in)", 25.4 / 72.0),
    ("px @ 96 dpi", "pixels at 96 dpi", 25.4 / 96.0),
    ("px @ 72 dpi", "pixels at 72 dpi", 25.4 / 72.0),
    ("px @ 90 dpi", "pixels at 90 dpi", 25.4 / 90.0),
];

/// Index of "px @ 72 dpi" in [`UNITS`].
const PX72: usize = 7;

/// The join tolerance when the drawing has nothing smaller (mm).
pub const DEFAULT_TOLERANCE: f64 = 0.01;

/// The name of the command for a format.
pub fn title(format: Format) -> &'static str {
    match format {
        Format::Svg => "Insert SVG",
        Format::Dxf => "Insert DXF",
    }
}

/// The format of a file, by its extension.
pub fn format_of(path: &Path) -> Option<Format> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "svg" | "svgz" => Some(Format::Svg),
        "dxf" => Some(Format::Dxf),
        _ => None,
    }
}

// ---------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------

/// Everything the dialog sets.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// Units: `None` uses the file's (declared or assumed), else an index
    /// into [`UNITS`].
    pub units: Option<usize>,
    /// SVG: read hidden elements and layers too (re-reads the file).
    pub include_hidden: bool,
    /// Width and height change together.
    pub lock_aspect: bool,
    /// Uniform scale (when `fit` is `None`).
    pub scale: f64,
    /// Fit to a typed width or height instead of `scale`.
    pub fit: Option<Fit>,
    /// Non-uniform stretch of the drawing's x and y.
    pub stretch: [f64; 2],
    /// Skew angles in degrees.
    pub skew: [f64; 2],
    /// Rotation in degrees, counter-clockwise.
    pub rotate: f64,
    /// Mirror left-right, top-bottom.
    pub mirror: [bool; 2],
    /// The point of the drawing's box placed at `at`.
    pub anchor: Anchor,
    /// Where the anchor goes (sketch coordinates, mm).
    pub at: Vec2,
    /// Which layers are inserted (one flag per layer of the drawing).
    pub layers: Vec<bool>,
    /// Ends closer than this join (mm).
    pub tolerance: f64,
    /// The tolerance follows the default rule (§8.1) until it is typed.
    pub tolerance_auto: bool,
    /// Keep a curve drawn twice once.
    pub remove_duplicates: bool,
    /// Insert as construction geometry.
    pub construction: bool,
}

impl Options {
    /// The defaults for `d`: the file's units, the anchor (SVG
    /// centred, DXF at its own origin), the visible layers.
    pub fn defaults(d: &Drawing) -> Self {
        Options {
            units: None,
            include_hidden: false,
            lock_aspect: true,
            scale: 1.0,
            fit: None,
            stretch: [1.0, 1.0],
            skew: [0.0, 0.0],
            rotate: 0.0,
            mirror: [false, false],
            anchor: match d.format {
                Format::Svg => Anchor::Center,
                Format::Dxf => Anchor::Origin,
            },
            at: Vec2::ZERO,
            layers: d.layers.iter().map(|l| l.visible).collect(),
            tolerance: DEFAULT_TOLERANCE,
            tolerance_auto: true,
            remove_duplicates: true,
            construction: false,
        }
    }

    /// Millimetres per drawing unit.
    pub fn mm_per_unit(&self, d: &Drawing) -> f64 {
        self.units
            .and_then(|i| UNITS.get(i))
            .map_or(d.units.mm_per_unit, |u| u.2)
    }

    /// The placement of the command.
    pub fn placement(&self, d: &Drawing) -> Placement {
        Placement {
            mm_per_unit: self.mm_per_unit(d),
            scale: self.scale,
            fit: self.fit,
            stretch: self.stretch,
            skew: [self.skew[0].to_radians(), self.skew[1].to_radians()],
            rotate: self.rotate.to_radians(),
            mirror_x: self.mirror[0],
            mirror_y: self.mirror[1],
            anchor: self.anchor,
            at: self.at,
        }
    }

    /// The isometric part `E` of the placement (rotation, mirroring, move).
    pub fn outer(&self) -> Affine2 {
        Affine2::translate(self.at)
            .then_after(&Affine2::scale(
                if self.mirror[0] { -1.0 } else { 1.0 },
                if self.mirror[1] { -1.0 } else { 1.0 },
            ))
            .then_after(&Affine2::rotate(self.rotate.to_radians()))
    }

    /// The layers inserted, by index.
    pub fn layer_indices(&self) -> Vec<usize> {
        (0..self.layers.len()).filter(|i| self.layers[*i]).collect()
    }

    /// Healing as the command does it.
    pub fn heal_options(&self) -> HealOptions {
        HealOptions {
            join_tolerance: self.tolerance,
            remove_duplicates: self.remove_duplicates,
            layers: Some(self.layer_indices()),
            ..Default::default()
        }
    }
}

/// The name the command uses for an anchor.
pub fn anchor_name(a: Anchor) -> &'static str {
    Anchor::ALL
        .iter()
        .find(|(x, _)| *x == a)
        .map_or("center", |(_, n)| *n)
}

/// The dialog's name for an anchor.
pub fn anchor_label(a: Anchor) -> &'static str {
    match a {
        Anchor::Origin => "File origin",
        Anchor::Center => "Centre",
        Anchor::BottomLeft => "Lower left",
        Anchor::BottomRight => "Lower right",
        Anchor::TopLeft => "Upper left",
        Anchor::TopRight => "Upper right",
    }
}

/// The size of a segment (the diagonal of its box).
fn seg_size(s: &Seg) -> f64 {
    let (lo, hi) = s.bounds();
    lo.distance(hi)
}

/// The default join tolerance (§8.1): 0.01 mm, at most a quarter of the
/// shortest segment that is not degenerate, at least 1e-6 mm.
pub fn default_tolerance(d: &Drawing, l: &Affine2, layers: &[bool]) -> f64 {
    let mut shortest = f64::INFINITY;
    for shape in &d.shapes {
        if !layers.get(shape.layer).copied().unwrap_or(true) {
            continue;
        }
        for seg in shape.contours.iter().flat_map(|c| &c.segs) {
            let s = seg_size(&seg.transformed(l));
            if s > 1e-6 && s < shortest {
                shortest = s;
            }
        }
    }
    DEFAULT_TOLERANCE.min(shortest / 4.0).max(1e-6)
}

// ---------------------------------------------------------------------
// The placed and healed drawing
// ---------------------------------------------------------------------

/// What the preview shows, recomputed only when its inputs change.
#[derive(Clone, Debug, Default)]
pub struct Cache {
    /// The placement the transforms below are for.
    pub placement: Option<Placement>,
    /// Why that placement cannot be used.
    pub error: Option<String>,
    /// The full placement `M` (drawing units to sketch mm).
    pub m: Affine2,
    /// The isometric part `E`.
    pub e: Affine2,
    /// The part that changes lengths, `L = E⁻¹ · M`.
    pub l: Affine2,
    /// The effective uniform scale (the fitted one when fitting).
    pub scale: f64,
    /// Box of the placed drawing (chosen layers, sketch coordinates).
    pub bounds: Option<(Point2, Point2)>,
    /// Box of the drawing under `L` (the manipulator's frame).
    pub local_bounds: Option<(Point2, Point2)>,
    /// The drawing on the chosen layers (what is placed and inserted).
    pub chosen: Drawing,
    /// The layer flags `chosen` was made for.
    chosen_layers: Option<Vec<bool>>,
    /// The inputs of `healed`.
    heal_key: Option<(Affine2, HealOptions)>,
    /// Layers, duplicates and `L` the automatic tolerance was found for.
    auto_key: Option<(Affine2, Vec<bool>)>,
    /// The drawing healed under `L`.
    pub healed: Healed,
    /// Changes whenever `healed` does.
    pub generation: u64,
    /// The healed curves flattened (under `L`), for `flat_tol`.
    pub flat: Vec<Vec<Point2>>,
    /// Chordal tolerance of `flat` (mm).
    pub flat_tol: f64,
    /// The generation `flat` belongs to.
    pub flat_generation: u64,
}

/// A drawing read and ready to place.
#[derive(Clone, Debug)]
pub struct Ready {
    /// The drawing as read.
    pub drawing: Drawing,
    /// The dialog's choices.
    pub opts: Options,
    /// The preview.
    pub cache: Cache,
}

impl Ready {
    /// A drawing with the default options, placed and healed.
    pub fn new(drawing: Drawing) -> Self {
        let opts = Options::defaults(&drawing);
        let mut r = Ready {
            drawing,
            opts,
            cache: Cache::default(),
        };
        r.refresh(false);
        r
    }

    /// Brings the cache up to the options; `defer_heal` keeps the healed
    /// curves of before (during a drag).
    pub fn refresh(&mut self, defer_heal: bool) {
        if self.cache.chosen_layers.as_ref() != Some(&self.opts.layers) {
            self.cache.chosen = self.drawing.on_layers(Some(&self.opts.layer_indices()));
            self.cache.chosen_layers = Some(self.opts.layers.clone());
            self.cache.placement = None;
        }
        let p = self.opts.placement(&self.drawing);
        if self.cache.placement.as_ref() != Some(&p) {
            self.place(&p);
            self.cache.placement = Some(p);
        }
        if defer_heal || self.cache.error.is_some() {
            return;
        }
        let l = self.cache.l;
        if self.opts.tolerance_auto {
            let key = (l, self.opts.layers.clone());
            if self.cache.auto_key.as_ref() != Some(&key) {
                self.opts.tolerance = default_tolerance(&self.cache.chosen, &l, &self.opts.layers);
                self.cache.auto_key = Some(key);
            }
        }
        let key = (l, self.opts.heal_options());
        if self.cache.heal_key.as_ref() != Some(&key) {
            self.cache.healed = heal(&self.cache.chosen.transformed(&l), &key.1);
            self.cache.heal_key = Some(key);
            self.cache.generation += 1;
        }
    }

    fn place(&mut self, p: &Placement) {
        let c = &mut self.cache;
        let m = match p.transform(&c.chosen) {
            Ok(m) => m,
            Err(cad_io::drawing::place::PlaceError::Empty) => {
                c.error = Some("Nothing to insert on the chosen layers".into());
                return;
            }
            Err(e) => {
                c.error = Some(e.to_string());
                return;
            }
        };
        let e = self.opts.outer();
        c.error = None;
        c.m = m;
        c.e = e;
        c.scale = match p.fit {
            None => p.scale,
            Some(_) => {
                let unscaled = Placement {
                    fit: None,
                    scale: 1.0,
                    ..p.clone()
                };
                match unscaled.transform(&c.chosen) {
                    Ok(m1) if m1.det().abs() > 0.0 => (m.det() / m1.det()).abs().sqrt(),
                    _ => p.scale,
                }
            }
        };
        // `L` straight from the placement without the turn, the mirror and
        // the move (not `E⁻¹ · M`), so moving or turning leaves it bit for
        // bit as it was and nothing is healed again.
        let inner = Placement {
            fit: None,
            scale: c.scale,
            rotate: 0.0,
            mirror_x: false,
            mirror_y: false,
            at: Point2::ZERO,
            ..p.clone()
        };
        c.l = match inner.transform(&c.chosen) {
            Ok(l) => l,
            Err(err) => {
                c.error = Some(err.to_string());
                return;
            }
        };
        c.bounds = bounds_under(&c.chosen, &m);
        c.local_bounds = bounds_under(&c.chosen, &c.l);
    }

    /// Lets the next refresh find the automatic tolerance again.
    pub fn reset_auto_tolerance(&mut self) {
        self.cache.auto_key = None;
    }

    /// The placed size (width, height) in mm.
    pub fn size(&self) -> Vec2 {
        self.cache.bounds.map_or(Vec2::ZERO, |(lo, hi)| hi - lo)
    }

    /// Turns a fit to a size into the scale it gives, so a drag or a stretch
    /// can work from it.
    pub fn freeze_fit(&mut self) {
        if self.opts.fit.is_some() {
            self.refresh(true);
            self.opts.scale = self.cache.scale;
            self.opts.fit = None;
        }
    }

    /// Sets the placed width (`axis` 0) or height (1): with the aspect
    /// locked a uniform fit, else a stretch of that axis only.
    pub fn set_size(&mut self, axis: usize, value: f64) {
        if !(value.is_finite() && value > 0.0) {
            return;
        }
        if self.opts.lock_aspect {
            self.opts.fit = Some(if axis == 0 {
                Fit::Width(value)
            } else {
                Fit::Height(value)
            });
            self.refresh(true);
            return;
        }
        self.freeze_fit();
        // Exact in one step without rotation or skew; a few more steps
        // otherwise (the box of a turned drawing is not linear in the
        // stretch).
        for _ in 0..12 {
            self.refresh(true);
            let now = self.size()[axis];
            if now.is_nan() || now <= 0.0 || ((now - value) / value).abs() < 1e-12 {
                break;
            }
            self.opts.stretch[axis] *= value / now;
        }
        self.refresh(true);
    }

    /// Scales so that the file points `a` and `b` end up `wanted` apart.
    pub fn scale_to_reference(&mut self, a: Point2, b: Point2, wanted: f64) -> bool {
        self.freeze_fit();
        self.refresh(true);
        let measured = self.cache.m.apply(a).distance(self.cache.m.apply(b));
        match Placement::scale_for_reference(measured, wanted) {
            Some(k) => {
                self.opts.scale *= k;
                self.refresh(false);
                true
            }
            None => false,
        }
    }

    /// Sets the join tolerance just above the largest gap listed, so every
    /// listed gap closes.
    pub fn close_gaps(&mut self) -> Option<f64> {
        let largest = self
            .cache
            .healed
            .issues
            .iter()
            .filter_map(|i| match i.kind {
                cad_io::drawing::heal::IssueKind::Gap { size } => Some(size),
                _ => None,
            })
            .fold(0.0f64, f64::max);
        if largest <= 0.0 {
            return None;
        }
        let t = largest * 1.05 + 1e-9;
        self.opts.tolerance = t;
        self.opts.tolerance_auto = false;
        self.refresh(false);
        Some(t)
    }

    /// The command's arguments for these options, without the target.
    pub fn args(&self, path: &Path) -> Value {
        let o = &self.opts;
        let d = &self.drawing;
        let mut v = json!({
            "path": path.display().to_string(),
            "format": match d.format { Format::Svg => "svg", Format::Dxf => "dxf" },
            "mm_per_unit": o.mm_per_unit(d),
            "stretch_x": o.stretch[0],
            "stretch_y": o.stretch[1],
            "skew_x": o.skew[0],
            "skew_y": o.skew[1],
            "rotate": o.rotate,
            "mirror_x": o.mirror[0],
            "mirror_y": o.mirror[1],
            "anchor": anchor_name(o.anchor),
            "at": [o.at.x, o.at.y],
            "join_tolerance": o.tolerance,
            "remove_duplicates": o.remove_duplicates,
            "layers": o.layer_indices().iter().map(|i| d.layers[*i].name.clone()).collect::<Vec<_>>(),
            "construction": o.construction,
        });
        if d.format == Format::Svg {
            v["include_hidden"] = json!(o.include_hidden);
        }
        match o.fit {
            None => v["scale"] = json!(o.scale),
            Some(Fit::Width(w)) => v["fit_width"] = json!(w),
            Some(Fit::Height(h)) => v["fit_height"] = json!(h),
            Some(Fit::Box(w, h)) => {
                v["fit_width"] = json!(w);
                v["fit_height"] = json!(h);
            }
        }
        v
    }
}

/// Box of everything in `d` under `xf`.
fn bounds_under(d: &Drawing, xf: &Affine2) -> Option<(Point2, Point2)> {
    let mut lo = Point2::splat(f64::INFINITY);
    let mut hi = Point2::splat(f64::NEG_INFINITY);
    for s in d
        .shapes
        .iter()
        .flat_map(|s| &s.contours)
        .flat_map(|c| &c.segs)
    {
        let (a, b) = s.transformed(xf).bounds();
        lo = lo.min(a);
        hi = hi.max(b);
    }
    for (p, _) in &d.points {
        let p = xf.apply(*p);
        lo = lo.min(p);
        hi = hi.max(p);
    }
    lo.is_finite().then_some((lo, hi))
}

// ---------------------------------------------------------------------
// Reading in the background
// ---------------------------------------------------------------------

/// Reads a drawing, reporting to and stopping on the progress.
pub type ReadFn = Box<dyn FnOnce(&Progress) -> Result<Drawing, String> + Send>;

/// The reader of a file on disk: the same readers and options as the
/// command, plus the units guess for Illustrator files (72 px/in).
pub fn file_reader(path: PathBuf, format: Format, include_hidden: bool) -> ReadFn {
    Box::new(move |progress: &Progress| {
        let bytes = std::fs::read(&path).map_err(|e| format!("cannot read the file: {e}"))?;
        let mut d = match format {
            Format::Svg => {
                let opts = SvgOptions {
                    include_hidden,
                    ..Default::default()
                };
                read_svg_bytes(&bytes, &opts, *progress).map_err(|e| e.to_string())?
            }
            Format::Dxf => read_dxf_bytes(&bytes, &DxfOptions::default(), *progress)
                .map_err(|e| e.to_string())?,
        };
        // Illustrator writes 72 user units to the inch (ISV-06).
        if format == Format::Svg
            && matches!(d.units.source, UnitSource::Assumed(_))
            && String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]).contains("Illustrator")
        {
            d.units.mm_per_unit = UNITS[PX72].2;
            d.units.source =
                UnitSource::Assumed("pixels at 72 dpi (the file comes from Illustrator)".into());
        }
        Ok(d)
    })
}

/// A read running on a worker thread (or done at once where there are no
/// threads).
pub struct Loader {
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU32>,
    #[cfg(not(target_arch = "wasm32"))]
    rx: std::sync::mpsc::Receiver<Result<Ready, String>>,
    #[cfg(target_arch = "wasm32")]
    done: Option<Result<Ready, String>>,
}

impl std::fmt::Debug for Loader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Loader")
            .field("progress", &self.fraction())
            .finish()
    }
}

impl Loader {
    /// Starts reading and healing.
    pub fn spawn(read: ReadFn) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(0f32.to_bits()));
        let job = {
            let (cancel, progress) = (cancel.clone(), progress.clone());
            move || -> Result<Ready, String> {
                let report = move |f: f32| {
                    progress.store(f.to_bits(), Ordering::Relaxed);
                    !cancel.load(Ordering::Relaxed)
                };
                let d = read(&Progress::new(&report))?;
                if d.shapes.is_empty() && d.points.is_empty() {
                    let why = d
                        .notes
                        .iter()
                        .map(|n| n.message.clone())
                        .collect::<Vec<_>>()
                        .join("; ");
                    return Err(if why.is_empty() {
                        "the file has nothing to insert".into()
                    } else {
                        format!("the file has nothing to insert ({why})")
                    });
                }
                Ok(Ready::new(d))
            }
        };
        #[cfg(not(target_arch = "wasm32"))]
        {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(job());
            });
            Loader {
                cancel,
                progress,
                rx,
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let done = Some(job());
            Loader {
                cancel,
                progress,
                done,
            }
        }
    }

    /// How far the read has got (0..1).
    pub fn fraction(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed))
    }

    /// Asks the reader to stop.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The result once there is one.
    pub fn poll(&mut self) -> Option<Result<Ready, String>> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            match self.rx.try_recv() {
                Ok(r) => Some(r),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some(Err("the reader stopped".into()))
                }
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            self.done.take()
        }
    }
}

// ---------------------------------------------------------------------
// The open dialog
// ---------------------------------------------------------------------

/// Where the drawing goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Into this (active) sketch.
    Sketch(FeatureId),
    /// Into a new sketch on this plane.
    Plane(PlaneRef),
}

/// What the dialog is doing.
#[derive(Debug)]
pub enum Stage {
    /// The file is being read; the options to keep when it is a re-read.
    Loading(Loader, Option<Box<Options>>),
    /// Ready to place.
    Ready(Box<Ready>),
}

/// A part of the on-canvas manipulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    /// A part of the Move/Copy triad: arrows, ring, square.
    Gizmo(crate::sketch_mode::gizmo::Handle),
    /// A corner of the drawing's box (0..4 counter-clockwise from the lower
    /// left of the box under `L`): scale; with Shift, stretch one axis.
    Corner(usize),
}

/// A drag of the manipulator.
#[derive(Clone, Debug)]
pub struct Drag {
    /// What is dragged.
    pub grip: Grip,
    /// Where it started (sketch coordinates).
    pub from: Vec2,
    /// The options when it started (Esc puts them back).
    pub opts: Options,
    /// The same with a fit turned into its scale: what the drag changes.
    pub base: Options,
}

/// Scale by reference: two picked points and their real distance.
#[derive(Clone, Debug, Default)]
pub struct Reference {
    /// Clicks on the preview pick points.
    pub armed: bool,
    /// The picked points (drawing units).
    pub points: Vec<Point2>,
    /// The real distance typed (mm).
    pub distance: f64,
}

/// The open Insert SVG / Insert DXF dialog.
#[derive(Debug)]
pub struct InsertDrawing {
    /// The file.
    pub path: PathBuf,
    /// Its format.
    pub format: Format,
    /// Reading or ready.
    pub stage: Stage,
    /// Where the drawing goes.
    pub target: Target,
    /// The preview has been framed by the camera.
    pub framed: bool,
    /// A manipulator drag.
    pub drag: Option<Drag>,
    /// The grip under the pointer.
    pub hot: Option<Grip>,
    /// Scale by reference.
    pub reference: Reference,
    /// The issue clicked in the list (highlighted).
    pub selected_issue: Option<usize>,
    /// The last command error.
    pub error: Option<String>,
}

impl InsertDrawing {
    /// The ready drawing.
    pub fn ready(&self) -> Option<&Ready> {
        match &self.stage {
            Stage::Ready(r) => Some(r),
            Stage::Loading(..) => None,
        }
    }

    /// The ready drawing, to change.
    pub fn ready_mut(&mut self) -> Option<&mut Ready> {
        match &mut self.stage {
            Stage::Ready(r) => Some(r),
            Stage::Loading(..) => None,
        }
    }

    /// The file name for the dialog.
    pub fn file_name(&self) -> String {
        self.path.file_name().map_or_else(
            || self.path.display().to_string(),
            |n| n.to_string_lossy().into(),
        )
    }
}

/// The plane frame a target puts the drawing on.
pub fn target_frame(app: &CadApp, target: &Target) -> Option<Frame> {
    match target {
        Target::Sketch(id) => app.session.document.plane_of(*id),
        Target::Plane(p) => plane_frame(app, p),
    }
}

/// The frame a new sketch on `p` gets (as `cad_doc::regen` resolves it).
pub fn plane_frame(app: &CadApp, p: &PlaneRef) -> Option<Frame> {
    use cad_doc::regen::{sketch_frame, world_plane};
    match p {
        PlaneRef::XY => Some(world_plane(0)),
        PlaneRef::YZ => Some(world_plane(1)),
        PlaneRef::ZX => Some(world_plane(2)),
        PlaneRef::Plane(f) => app.session.document.plane_of(*f),
        PlaneRef::Face { body, name, .. } => {
            let b = app.session.document.body(body.0)?;
            let face = b.faces.get(b.face_by_name(*name)?)?;
            let cad_geom::Surface::Plane(ps) = &face.surface else {
                return None;
            };
            let n = if face.same_sense {
                ps.frame.z
            } else {
                -ps.frame.z
            };
            Some(sketch_frame(&cad_math::Plane::new(ps.frame.origin, n)))
        }
    }
}

/// A name for a target.
pub fn target_label(app: &CadApp, target: &Target) -> String {
    match target {
        Target::Sketch(id) => app
            .session
            .document
            .feature(*id)
            .map_or_else(|| "the active sketch".into(), |f| f.name.clone()),
        Target::Plane(p) => match p {
            PlaneRef::XY => "new sketch on XY".into(),
            PlaneRef::YZ => "new sketch on YZ".into(),
            PlaneRef::ZX => "new sketch on ZX".into(),
            PlaneRef::Plane(f) => format!(
                "new sketch on {}",
                app.session
                    .document
                    .feature(*f)
                    .map_or("a plane".into(), |f| f.name.clone())
            ),
            PlaneRef::Face { .. } => "new sketch on a face".into(),
        },
    }
}

// ---------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------

/// The ribbon, menu and search entry: asks for a file (native dialogs only;
/// a headless application says so in the status bar), then opens the
/// dialog. `None` offers both formats.
pub fn start(app: &mut CadApp, format: Option<Format>) {
    let what = format.map_or("Insert SVG / DXF", title);
    if !app.native_dialog_allowed(what) {
        return;
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut dlg = rfd::FileDialog::new().set_title(what);
        dlg = match format {
            Some(Format::Svg) => dlg.add_filter("SVG", &["svg", "svgz"]),
            Some(Format::Dxf) => dlg.add_filter("DXF", &["dxf"]),
            None => dlg.add_filter("SVG / DXF", &["svg", "svgz", "dxf"]),
        };
        if let Some(p) = dlg.pick_file() {
            open_path(app, &p);
        }
    }
}

/// Opens the dialog for a file (the chooser's result, a dropped file, or a
/// test's file).
pub fn open_path(app: &mut CadApp, path: &Path) {
    let Some(format) = format_of(path) else {
        app.status = format!("{}: not an SVG or DXF file", path.display());
        return;
    };
    let read = file_reader(path.to_path_buf(), format, false);
    open_with(app, path.to_path_buf(), format, read);
}

/// Opens the dialog with a reader of its own (tests use a slow one).
pub fn open_with(app: &mut CadApp, path: PathBuf, format: Format, read: ReadFn) {
    close(app);
    let target = match app.session.active_sketch {
        Some(id) => {
            // The sketch tools step aside while the dialog has the viewport.
            app.sketch.set_tool(crate::sketch_mode::SketchTool::Select);
            Target::Sketch(id)
        }
        None => {
            // A selected planar face is taken; else XY until a plane is
            // clicked.
            let face = app.session.selection.faces.first().copied();
            let plane = face.map_or(PlaneRef::XY, |f| PlaneRef::Face {
                body: cad_doc::BodyRef(f.body),
                name: f.name,
                hint: None,
            });
            if face.is_none() {
                app.plane_pick = Some(PlanePick::InsertDrawing);
            }
            Target::Plane(plane)
        }
    };
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into(),
    );
    app.status = format!("{}: reading {name}…", title(format));
    app.insert = Some(InsertDrawing {
        path,
        format,
        stage: Stage::Loading(Loader::spawn(read), None),
        target,
        framed: false,
        drag: None,
        hot: None,
        reference: Reference::default(),
        selected_issue: None,
        error: None,
    });
}

/// Reads the file again (hidden elements switched), keeping the placement.
pub fn reload(app: &mut CadApp, include_hidden: bool) {
    let Some(st) = &mut app.insert else {
        return;
    };
    let Some(r) = st.ready() else {
        return;
    };
    let mut keep = r.opts.clone();
    keep.include_hidden = include_hidden;
    let read = file_reader(st.path.clone(), st.format, include_hidden);
    st.stage = Stage::Loading(Loader::spawn(read), Some(Box::new(keep)));
    st.drag = None;
    st.reference = Reference::default();
    st.selected_issue = None;
}

/// Closes the dialog without inserting anything.
pub fn close(app: &mut CadApp) {
    if let Some(st) = app.insert.take()
        && let Stage::Loading(l, _) = &st.stage
    {
        l.cancel();
    }
    if app.plane_pick == Some(PlanePick::InsertDrawing) {
        app.plane_pick = None;
        app.hover_plane = None;
    }
}

/// Cancel / Esc: closes, leaving the document as it was.
pub fn cancel(app: &mut CadApp) {
    let had = app.insert.is_some();
    close(app);
    if had {
        app.reset_status();
        app.status = "Insert cancelled".into();
    }
}

/// A plane or face was clicked while the dialog asked for one.
pub fn plane_picked(app: &mut CadApp, plane: PlaneRef) {
    let Some(st) = &mut app.insert else {
        return;
    };
    st.target = Target::Plane(plane);
    st.framed = false;
    app.status = format!("{}: the drawing goes on {}", title(st.format), {
        let t = st.target.clone();
        target_label(app, &t)
    });
    view::frame_preview(app, true);
}

/// Starts or stops asking for a plane (model mode).
pub fn toggle_plane_pick(app: &mut CadApp) {
    if app.plane_pick == Some(PlanePick::InsertDrawing) {
        app.plane_pick = None;
        app.hover_plane = None;
    } else if app
        .insert
        .as_ref()
        .is_some_and(|s| matches!(s.target, Target::Plane(_)))
    {
        app.plane_pick = Some(PlanePick::InsertDrawing);
        app.status = "Click a plane or planar face for the drawing".into();
    }
}

/// OK: runs `sketch.import_drawing` with the dialog's choices. Returns the
/// command's result.
pub fn accept(app: &mut CadApp) -> Option<Value> {
    let st = app.insert.as_ref()?;
    let r = st.ready()?;
    if let Some(e) = &r.cache.error {
        let e = e.clone();
        if let Some(st) = &mut app.insert {
            st.error = Some(e);
        }
        return None;
    }
    let mut args = r.args(&st.path);
    let new_sketch = match &st.target {
        Target::Sketch(id) => {
            args["sketch"] = json!(id.0);
            false
        }
        Target::Plane(p) => {
            args["plane"] = CadApp::plane_arg(p);
            true
        }
    };
    let format = st.format;
    match app.run("sketch.import_drawing", args) {
        Ok(v) => {
            close(app);
            if new_sketch {
                let selected = app.session.selection.sketch_entities.clone();
                app.enter_sketch_view();
                app.session.selection.sketch_entities = selected;
                app.session.revision += 1;
            }
            let msg = summary(format, &v);
            app.session.log(msg.clone());
            // In a sketch the status bar shows the sketch's notices.
            app.sketch.say(msg.clone());
            app.status = msg;
            Some(v)
        }
        Err(e) => {
            if let Some(st) = &mut app.insert {
                st.error = Some(e.to_string());
            }
            None
        }
    }
}

/// The status line after an insert: what was made and the profiles.
pub fn summary(format: Format, v: &Value) -> String {
    let n = |x: &Value| x.as_u64().unwrap_or(0);
    let c = &v["created"];
    let mut kinds = Vec::new();
    for (key, one, many) in [
        ("lines", "line", "lines"),
        ("arcs", "arc", "arcs"),
        ("circles", "circle", "circles"),
        ("ellipses", "ellipse", "ellipses"),
        ("conics", "conic", "conics"),
        ("splines", "spline", "splines"),
        ("points", "point", "points"),
    ] {
        let k = n(&c[key]);
        if k > 0 {
            kinds.push(format!("{k} {}", if k == 1 { one } else { many }));
        }
    }
    let h = &v["heal"];
    let mut s = format!(
        "{}: {} curves ({}) · {} closed, {} open ends · {} profiles",
        title(format),
        n(&c["curves"]),
        kinds.join(", "),
        n(&h["closed_loops"]),
        n(&h["open_ends"]),
        n(&v["profiles"]),
    );
    let fixed = n(&h["gaps_closed"]) + n(&h["duplicates_removed"]);
    if fixed > 0 {
        s += &format!(
            " · {} gaps closed, {} duplicates removed",
            n(&h["gaps_closed"]),
            n(&h["duplicates_removed"])
        );
    }
    s
}

// ---------------------------------------------------------------------
// Every frame
// ---------------------------------------------------------------------

/// Before the UI: takes dropped .svg / .dxf files and collects the
/// reader's result.
pub fn frame(app: &mut CadApp, ctx: &egui::Context) {
    let dropped: Vec<PathBuf> = ctx.input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|f| f.path().to_path_buf())
            .collect()
    });
    if let Some(p) = dropped.into_iter().find(|p| format_of(p).is_some()) {
        open_path(app, &p);
    }
    poll(app);
    if let Some(st) = &app.insert {
        if matches!(st.stage, Stage::Loading(..)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        // The sketch the drawing was going into is gone (undo, remote edit).
        if let Target::Sketch(id) = st.target
            && !app
                .session
                .document
                .feature(id)
                .is_some_and(|f| matches!(f.kind, FeatureKind::Sketch(_)))
        {
            close(app);
            app.status = "Insert closed: its sketch is gone".into();
        }
    }
}

/// Collects a finished read.
pub fn poll(app: &mut CadApp) {
    let Some(st) = &mut app.insert else {
        return;
    };
    let Stage::Loading(loader, keep) = &mut st.stage else {
        return;
    };
    let Some(result) = loader.poll() else {
        return;
    };
    let keep = keep.take();
    match result {
        Ok(mut ready) => {
            if let Some(mut k) = keep.map(|b| *b) {
                k.layers = ready.opts.layers.clone();
                ready.opts = k;
                ready.cache = Cache::default();
                ready.refresh(false);
            }
            let format = st.format;
            // In model mode on a plane already chosen (a selected face) the
            // camera turns to it, as when a sketch starts; while a plane is
            // still to be clicked it stays where it is.
            let look = matches!(st.target, Target::Plane(_))
                && app.plane_pick != Some(PlanePick::InsertDrawing);
            st.stage = Stage::Ready(Box::new(ready));
            app.status = format!(
                "{}: place the drawing, then OK (Enter) · Esc cancels",
                title(format)
            );
            view::frame_preview(app, look);
        }
        Err(e) => {
            let format = st.format;
            close(app);
            app.status = if e.contains("cancel") {
                format!("{}: cancelled", title(format))
            } else {
                format!("{}: {e}", title(format))
            };
            app.session.log(app.status.clone());
        }
    }
}

/// Keys while the dialog is open: Enter is OK, Esc cancels (or ends what
/// is in progress first); nothing else reaches the shortcuts of the model
/// or the sketch behind it. Returns whether the dialog is open.
pub fn shortcuts(app: &mut CadApp, ctx: &egui::Context) -> bool {
    if app.insert.is_none() {
        return false;
    }
    let (esc, enter) = ctx.input(|i| {
        (
            crate::sketch_mode::key_down(i, egui::Key::Escape),
            crate::sketch_mode::key_down(i, egui::Key::Enter),
        )
    });
    // Esc in a field only leaves the field; Enter there only takes the
    // value (egui does both).
    let typing = ctx.egui_wants_keyboard_input();
    if esc && !typing && !egui::Popup::is_any_open(ctx) {
        escape(app);
    } else if enter && !typing {
        accept(app);
    }
    true
}

/// Esc: ends a drag (putting the values back), stops a plane or reference
/// pick, else cancels the dialog. Returns whether the dialog was open.
pub fn escape(app: &mut CadApp) -> bool {
    let Some(st) = &mut app.insert else {
        return false;
    };
    if let Some(d) = st.drag.take() {
        if let Some(r) = st.ready_mut() {
            r.opts = d.opts;
            r.refresh(false);
        }
        return true;
    }
    if app.plane_pick == Some(PlanePick::InsertDrawing) {
        app.plane_pick = None;
        app.hover_plane = None;
        return true;
    }
    if st.reference.armed {
        st.reference = Reference::default();
        return true;
    }
    cancel(app);
    true
}

/// Does the dialog take the viewport's clicks and drags this frame?
pub fn takes_viewport(app: &CadApp) -> bool {
    app.insert.as_ref().is_some_and(|s| s.ready().is_some())
        && app.plane_pick != Some(PlanePick::InsertDrawing)
}

/// Shows the dialog (or the progress of the read).
pub fn show(app: &mut CadApp, ctx: &egui::Context) {
    dialog::show(app, ctx);
}
