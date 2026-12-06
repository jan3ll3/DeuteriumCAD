//! Vector icons for the ribbon toolbar and the browser's light bulbs.
//!
//! Every glyph is drawn from egui painter primitives (segments, polylines,
//! circles, rectangles and a few filled polygons) on a [`GRID`] × [`GRID`]
//! design grid, so there are no bitmap or font assets. Glyphs are monochrome:
//! they use the colour passed to [`paint`], with fainter tints of it for
//! secondary detail.
//!
//! Strokes are a whole number of *physical* pixels wide (2 px at 100 % and
//! 150 % scale, 3 px at 200 %) and straight edges are snapped to the pixel
//! grid, so icons stay crisp at fractional DPI scales.
//!
//! To add an icon: add a variant to the `icons!` list, then a match arm in
//! `draw`. The unit test paints every variant, so a glyph that
//! panics or leaves its box is caught by `cargo test`.

use egui::emath::GuiRounding;
use egui::epaint::{EllipseShape, Mesh, Vertex};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, pos2, vec2};
use std::f32::consts::FRAC_1_SQRT_2;

/// Edge of the square design grid in points; glyphs are authored on it and
/// scaled to the rectangle given to [`paint`].
pub const GRID: f32 = 20.0;

/// Declares [`Icon`] and the test-only list of all its variants from one list,
/// so the two cannot drift apart.
macro_rules! icons {
    ($($(#[$doc:meta])* $name:ident,)*) => {
        /// One variant per toolbar button, and the browser's light bulbs.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon {
            $($(#[$doc])* $name,)*
        }

        impl Icon {
            /// Every variant, in declaration order.
            #[cfg(test)]
            pub const ALL: &'static [Icon] = &[$(Icon::$name,)*];
        }
    };
}

icons! {
    // ----- browser -----
    /// Lit light bulb: the item is shown.
    Bulb,
    /// Light bulb that is off: the item is hidden.
    BulbOff,
    /// Roll history to the beginning.
    TimelineStart,
    /// Roll history back one feature.
    TimelinePrevious,
    /// Roll history forward one feature.
    TimelineNext,
    /// Roll history to the end.
    TimelineEnd,
    // ----- model mode -----
    /// Pencil over a plane.
    Sketch,
    /// Arrow rising from a profile.
    Extrude,
    /// Profile turning about an axis.
    Revolve,
    /// Isometric box.
    Box,
    /// Cylinder.
    Cylinder,
    /// Two overlapping shapes.
    Combine,
    /// Four-way arrows.
    Move,
    /// Shape reflected about an axis.
    Mirror,
    /// Grid of squares.
    Pattern,
    /// Ring of dots.
    CircularPattern,
    /// Two stacked planes.
    OffsetPlane,
    /// Ruler.
    Measure,
    /// Arrow into a tray.
    Import,
    /// A Bézier curve with its handles over a tray: Insert SVG.
    InsertSvg,
    /// A drawing sheet with a circle and a line over a tray: Insert DXF.
    InsertDxf,
    /// Table of named values.
    Parameters,
    // ----- mesh tab -----
    /// A faceted shape over a tray: Insert Mesh.
    InsertMesh,
    /// A faceted shape split into regions: Generate Face Groups.
    FaceGroups,
    /// A faceted square, an arrow and a solid box: Convert Mesh.
    ConvertMesh,
    /// A faceted shape with an info badge: Mesh Info.
    MeshInfo,
    /// A dense triangle fan becoming a coarse one: Reduce.
    Reduce,
    /// Even triangles with a turning arrow: Remesh.
    Remesh,
    /// A jagged line becoming a smooth curve: Smooth.
    SmoothMesh,
    /// A curve over a reference line with deviation marks: Deviation.
    Deviation,
    // ----- sketch tools -----
    /// Cursor arrow.
    Select,
    /// Segment with end points.
    Line,
    /// Two-corner rectangle.
    Rectangle,
    /// Centre-radius circle.
    Circle,
    /// Three-point arc.
    Arc,
    /// Regular polygon inscribed in a circle (vertices on the circle).
    Polygon,
    /// Slot (stadium) from centre to centre.
    Slot,
    /// Spline through fit points.
    Spline,
    /// Point with crosshair.
    Point,
    /// Dimension with arrows.
    Dimension,
    // ----- sketch tool variants -----
    /// Segment drawn from its midpoint.
    MidpointLine,
    /// Rotated rectangle from three points.
    RectangleThreePoint,
    /// Rectangle from its centre and a corner.
    RectangleCenter,
    /// Circle through both ends of a diameter.
    CircleTwoPoint,
    /// Circle through three points.
    CircleThreePoint,
    /// Circle tangent to two lines.
    CircleTwoTangent,
    /// Circle tangent to three lines.
    CircleThreeTangent,
    /// Arc about a centre.
    ArcCenter,
    /// Arc continuing a line tangentially.
    ArcTangent,
    /// Polygon around a circle (edges touch the circle).
    PolygonCircumscribed,
    /// Polygon built on one edge.
    PolygonEdge,
    /// Slot from end to end.
    SlotOverall,
    /// Slot from its centre and one arc centre.
    SlotCenterPoint,
    /// Curved slot through three points.
    SlotThreePointArc,
    /// Curved slot about a centre.
    SlotCenterPointArc,
    /// Spline with its control polygon.
    SplineControl,
    /// Ellipse.
    Ellipse,
    /// Conic curve with its tangent lines.
    Conic,
    /// Letter A: sketch text.
    Text,
    /// Geometry projected onto a plane.
    Project,
    /// A block cut by a plane, the section outlined.
    Intersect,
    /// An edge in space brought in as it is.
    Include,
    // ----- sketch modify tools -----
    /// Rounded corner.
    Fillet,
    /// Bevelled corner.
    Chamfer,
    /// Curve with its trimmed part dashed.
    Trim,
    /// Curve growing to a boundary.
    Extend,
    /// Curve split at a point.
    Break,
    /// Concentric copies of a curve.
    Offset,
    /// Two curve ends joined by a smooth spline.
    Blend,
    /// Small and large square.
    Scale,
    /// Dash-dot line: centerline linetype.
    Centerline,
    // ----- constraints -----
    /// The Horizontal/Vertical constraint: a horizontal and a vertical
    /// stroke meeting in a corner.
    HorizontalVertical,
    /// Horizontal constraint.
    Horizontal,
    /// Vertical constraint.
    Vertical,
    /// Collinear constraint: two segments on one line.
    Collinear,
    /// Symmetry constraint: two points mirrored about a dashed axis.
    Symmetry,
    /// Curvature (G2) constraint: a curve flowing into another.
    Curvature,
    /// Perpendicular constraint.
    Perpendicular,
    /// Parallel constraint.
    Parallel,
    /// Equal constraint.
    Equal,
    /// Tangent constraint.
    Tangent,
    /// Concentric constraint.
    Concentric,
    /// Coincident constraint.
    Coincident,
    /// Midpoint constraint.
    Midpoint,
    /// Fix constraint (padlock).
    Fix,
    // ----- sketch actions -----
    /// Dashed line: toggle construction geometry.
    Construction,
    /// Eye: look at the sketch plane.
    LookAt,
    /// Check mark: finish the sketch.
    FinishSketch,
    // ----- data panel -----
    /// Three by three squares: show or hide the Data Panel.
    DataPanel,
    /// House: back to the project list.
    Home,
    /// Arrow pointing left: up one level.
    Back,
    /// Box with a lid: a project.
    LibraryProject,
    /// Folder.
    Folder,
    /// Flag on a pole: a milestone.
    Milestone,
    /// Push pin: a pinned project.
    Pin,
    /// Waste bin: the trash.
    Trash,
    // ----- Design workspace tabs -----
    /// NewComponent (Design workspace ribbon).
    NewComponent,
    /// Form (Design workspace ribbon).
    Form,
    /// BaseFeature (Design workspace ribbon).
    BaseFeature,
    /// Derive (Design workspace ribbon).
    Derive,
    /// Sweep (Design workspace ribbon).
    Sweep,
    /// Loft (Design workspace ribbon).
    Loft,
    /// Rib (Design workspace ribbon).
    Rib,
    /// Web (Design workspace ribbon).
    Web,
    /// Emboss (Design workspace ribbon).
    Emboss,
    /// Hole (Design workspace ribbon).
    Hole,
    /// Thread (Design workspace ribbon).
    Thread,
    /// Sphere (Design workspace ribbon).
    Sphere,
    /// Torus (Design workspace ribbon).
    Torus,
    /// Coil (Design workspace ribbon).
    Coil,
    /// Pipe (Design workspace ribbon).
    Pipe,
    /// Spur gear generator.
    Gear,
    /// Hex bolt generator.
    Bolt,
    /// Hex nut generator.
    Nut,
    /// Washer generator.
    Washer,
    /// Bend deformation.
    Bend,
    /// Twist deformation.
    Twist,
    /// Taper deformation.
    Taper,
    /// Shear deformation.
    Shear,
    /// Lattice deformation.
    Lattice,
    /// Static stress study.
    Stress,
    /// Modal study.
    Modal,
    /// Thermal study.
    Thermal,
    /// Shape optimization.
    ShapeOptimization,
    /// Path-traced render.
    Render,
    /// PatternPath (Design workspace ribbon).
    PatternPath,
    /// Thicken (Design workspace ribbon).
    Thicken,
    /// BoundaryFill (Design workspace ribbon).
    BoundaryFill,
    /// PressPull (Design workspace ribbon).
    PressPull,
    /// Shell (Design workspace ribbon).
    Shell,
    /// Draft (Design workspace ribbon).
    Draft,
    /// OffsetFace (Design workspace ribbon).
    OffsetFace,
    /// ReplaceFace (Design workspace ribbon).
    ReplaceFace,
    /// SplitFace (Design workspace ribbon).
    SplitFace,
    /// SplitBody (Design workspace ribbon).
    SplitBody,
    /// SilhouetteSplit (Design workspace ribbon).
    SilhouetteSplit,
    /// Align (Design workspace ribbon).
    Align,
    /// Delete (Design workspace ribbon).
    Delete,
    /// Material (Design workspace ribbon).
    Material,
    /// Appearance (Design workspace ribbon).
    Appearance,
    /// ComputeAll (Design workspace ribbon).
    ComputeAll,
    /// Joint (Design workspace ribbon).
    Joint,
    /// Axis (Design workspace ribbon).
    Axis,
    /// ConstructionPoint (Design workspace ribbon).
    ConstructionPoint,
    /// PlaneAngle (Design workspace ribbon).
    PlaneAngle,
    /// Midplane (Design workspace ribbon).
    Midplane,
    /// PlaneTangent (Design workspace ribbon).
    PlaneTangent,
    /// PlanePoints (Design workspace ribbon).
    PlanePoints,
    /// Ucs (Design workspace ribbon).
    Ucs,
    /// SectionAnalysis (Design workspace ribbon).
    SectionAnalysis,
    /// Interference (Design workspace ribbon).
    Interference,
    /// CenterOfMass (Design workspace ribbon).
    CenterOfMass,
    /// CurvatureComb (Design workspace ribbon).
    CurvatureComb,
    /// CurvatureMap (Design workspace ribbon).
    CurvatureMap,
    /// Zebra (Design workspace ribbon).
    Zebra,
    /// DraftAnalysis (Design workspace ribbon).
    DraftAnalysis,
    /// EnvironmentMap (Design workspace ribbon).
    EnvironmentMap,
    /// Isocurve (Design workspace ribbon).
    Isocurve,
    /// Accessibility (Design workspace ribbon).
    Accessibility,
    /// MinRadius (Design workspace ribbon).
    MinRadius,
    /// ComponentColors (Design workspace ribbon).
    ComponentColors,
    /// Decal (Design workspace ribbon).
    Decal,
    /// Canvas (Design workspace ribbon).
    Canvas,
    /// Ruled (Design workspace ribbon).
    Ruled,
    /// Patch (Design workspace ribbon).
    Patch,
    /// OffsetSurface (Design workspace ribbon).
    OffsetSurface,
    /// FillSurface (Design workspace ribbon).
    FillSurface,
    /// Stitch (Design workspace ribbon).
    Stitch,
    /// Unstitch (Design workspace ribbon).
    Unstitch,
    /// ReverseNormal (Design workspace ribbon).
    ReverseNormal,
    /// Untrim (Design workspace ribbon).
    Untrim,
    /// ExportMesh (Design workspace ribbon).
    ExportMesh,
    /// Scripts (Design workspace ribbon).
    Scripts,
    /// Agent (Design workspace ribbon).
    Agent,
    /// Compare (Design workspace ribbon).
    Compare,
    /// Validate (Design workspace ribbon).
    Validate,
    /// Preferences (Design workspace ribbon).
    Preferences,
    /// SelectWindow (Design workspace ribbon).
    SelectWindow,
    /// SelectionFilter (Design workspace ribbon).
    SelectionFilter,
    /// InvertSelection (Design workspace ribbon).
    InvertSelection,
    /// EditForm (Design workspace ribbon).
    EditForm,
    /// InsertEdge (Design workspace ribbon).
    InsertEdge,
    /// Subdivide (Design workspace ribbon).
    Subdivide,
    /// InsertPoint (Design workspace ribbon).
    InsertPoint,
    /// MergeEdge (Design workspace ribbon).
    MergeEdge,
    /// Bridge (Design workspace ribbon).
    Bridge,
    /// FillHole (Design workspace ribbon).
    FillHole,
    /// Crease (Design workspace ribbon).
    Crease,
    /// Uncrease (Design workspace ribbon).
    Uncrease,
    /// BevelEdge (Design workspace ribbon).
    BevelEdge,
    /// SlideEdge (Design workspace ribbon).
    SlideEdge,
    /// Pull (Design workspace ribbon).
    Pull,
    /// Flatten (Design workspace ribbon).
    Flatten,
    /// Match (Design workspace ribbon).
    Match,
    /// Interpolate (Design workspace ribbon).
    Interpolate,
    /// Freeze (Design workspace ribbon).
    Freeze,
    /// MirrorInternal (Design workspace ribbon).
    MirrorInternal,
    /// ClearSymmetry (Design workspace ribbon).
    ClearSymmetry,
    /// DisplayMode (Design workspace ribbon).
    DisplayMode,
    /// RepairBody (Design workspace ribbon).
    RepairBody,
    /// MakeUniform (Design workspace ribbon).
    MakeUniform,
    /// Convert (Design workspace ribbon).
    Convert,
    /// FinishForm (Design workspace ribbon).
    FinishForm,
}

/// Paints `icon` centred in `rect` (a square of about 20 × 20 points) with
/// `color` as the ink colour.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let ppp = painter.pixels_per_point().max(0.5);
    let side = rect.width().min(rect.height());
    if !(side.is_finite() && side > 0.0) {
        return;
    }
    let k = side / GRID;
    // Start the grid on a physical pixel so integer design coordinates stay
    // on the pixel lattice at 100 % scale.
    let origin = (rect.center() - vec2(GRID, GRID) * (0.5 * k)).round_to_pixels(ppp);
    // Whole-pixel stroke widths keep straight edges crisp.
    let main_px = (1.5 * ppp).round().max(2.0);
    let thin_px = (0.5 * main_px).round().max(1.0);
    let dim = color.gamma_multiply(0.5);
    let mut pen = Pen {
        origin,
        k,
        ppp,
        ink: color,
        dim,
        tint: color.gamma_multiply(0.22),
        main: Stroke::new(main_px / ppp, color),
        thin: Stroke::new(thin_px / ppp, color),
        soft: Stroke::new(main_px / ppp, dim),
        hair: Stroke::new(thin_px / ppp, dim),
        bold: Stroke::new((main_px + 1.0) / ppp, color),
        out: Vec::with_capacity(24),
    };
    draw(&mut pen, icon);
    painter.extend(pen.out);
}

/// A point on the design grid.
type P = (f32, f32);

/// Drawing state for one glyph: maps design coordinates to screen points and
/// collects shapes.
struct Pen {
    /// Screen position of design point (0, 0).
    origin: Pos2,
    /// Points per design unit.
    k: f32,
    /// Physical pixels per point.
    ppp: f32,
    /// Full-strength colour.
    ink: Color32,
    /// Faint colour for secondary detail.
    dim: Color32,
    /// Very faint colour for fills.
    tint: Color32,
    /// Primary stroke.
    main: Stroke,
    /// Detail stroke (about half the primary width).
    thin: Stroke,
    /// Primary-width stroke in the faint colour.
    soft: Stroke,
    /// Detail-width stroke in the faint colour.
    hair: Stroke,
    /// One pixel wider than the primary stroke, for emphasis.
    bold: Stroke,
    /// Shapes collected so far.
    out: Vec<Shape>,
}

impl Pen {
    /// Maps a design point to screen space without snapping.
    fn raw(&self, p: P) -> Pos2 {
        pos2(self.origin.x + p.0 * self.k, self.origin.y + p.1 * self.k)
    }

    /// Maps a design point to the centre lattice of a stroke, so straight
    /// strokes of that width land on whole pixels.
    fn at(&self, p: P, s: Stroke) -> Pos2 {
        let mut x = self.origin.x + p.0 * self.k;
        let mut y = self.origin.y + p.1 * self.k;
        s.round_center_to_pixel(self.ppp, &mut x);
        s.round_center_to_pixel(self.ppp, &mut y);
        pos2(x, y)
    }

    /// Maps a design point to the nearest physical pixel boundary (for fills).
    fn edge(&self, p: P) -> Pos2 {
        self.raw(p).round_to_pixels(self.ppp)
    }

    /// Straight segment with snapped end points.
    fn line(&mut self, a: P, b: P, s: Stroke) {
        let (a, b) = (self.at(a, s), self.at(b, s));
        self.out.push(Shape::line_segment([a, b], s));
    }

    /// Open polyline with snapped corners (for axis-aligned and angular shapes).
    fn path(&mut self, pts: &[P], s: Stroke) {
        let v = pts.iter().map(|&p| self.at(p, s)).collect();
        self.out.push(Shape::line(v, s));
    }

    /// Closed polyline with snapped corners.
    fn ring(&mut self, pts: &[P], s: Stroke) {
        let v = pts.iter().map(|&p| self.at(p, s)).collect();
        self.out.push(Shape::closed_line(v, s));
    }

    /// Open polyline through unsnapped points (for sampled curves).
    fn curve(&mut self, pts: &[P], s: Stroke) {
        let v = pts.iter().map(|&p| self.raw(p)).collect();
        self.out.push(Shape::line(v, s));
    }

    /// Closed polyline through unsnapped points.
    fn curve_closed(&mut self, pts: &[P], s: Stroke) {
        let v = pts.iter().map(|&p| self.raw(p)).collect();
        self.out.push(Shape::closed_line(v, s));
    }

    /// Rectangle outline.
    fn rect(&mut self, a: P, b: P, s: Stroke) {
        let r = Rect::from_two_pos(self.at(a, s), self.at(b, s));
        self.out
            .push(Shape::rect_stroke(r, 0.0, s, StrokeKind::Middle));
    }

    /// Filled rectangle on the pixel grid.
    fn fill_rect(&mut self, a: P, b: P, c: Color32) {
        let r = Rect::from_two_pos(self.edge(a), self.edge(b));
        self.out.push(Shape::rect_filled(r, 0.0, c));
    }

    /// Circle outline.
    fn circle(&mut self, c: P, r: f32, s: Stroke) {
        let c = self.at(c, s);
        self.out.push(Shape::circle_stroke(c, r * self.k, s));
    }

    /// Filled disc.
    fn disc(&mut self, c: P, r: f32, col: Color32) {
        let c = self.raw(c);
        self.out.push(Shape::circle_filled(c, r * self.k, col));
    }

    /// Ellipse with optional fill.
    fn ellipse(&mut self, c: P, rx: f32, ry: f32, fill: Color32, s: Stroke) {
        let center = self.raw(c);
        self.out.push(Shape::Ellipse(EllipseShape {
            center,
            radius: vec2(rx * self.k, ry * self.k),
            fill,
            stroke: s,
            angle: 0.0,
        }));
    }

    /// Samples an elliptical arc. Angles are in degrees with 0 along +x and
    /// 90 along +y, i.e. clockwise on screen (the design grid has y down).
    fn arc_points(&self, c: P, rx: f32, ry: f32, from: f32, to: f32) -> Vec<P> {
        let sweep = (to - from).abs().to_radians();
        let len = sweep * rx.max(ry) * self.k;
        let n = ((len / 0.7).ceil() as usize).clamp(6, 160);
        (0..=n)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / n as f32).to_radians();
                (c.0 + rx * a.cos(), c.1 + ry * a.sin())
            })
            .collect()
    }

    /// Circular arc stroke.
    fn arc(&mut self, c: P, r: f32, from: f32, to: f32, s: Stroke) {
        let pts = self.arc_points(c, r, r, from, to);
        self.curve(&pts, s);
    }

    /// Cubic Bézier sampled into a point list.
    fn bezier(&self, p0: P, p1: P, p2: P, p3: P) -> Vec<P> {
        let len = [(p0, p1), (p1, p2), (p2, p3)]
            .iter()
            .map(|(a, b)| ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt())
            .sum::<f32>()
            * self.k;
        let n = ((len / 0.7).ceil() as usize).clamp(8, 160);
        (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let u = 1.0 - t;
                let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                (
                    w[0] * p0.0 + w[1] * p1.0 + w[2] * p2.0 + w[3] * p3.0,
                    w[0] * p0.1 + w[1] * p1.1 + w[2] * p2.1 + w[3] * p3.1,
                )
            })
            .collect()
    }

    /// Dashed segment (`on`/`off` are design units).
    fn dashed(&mut self, a: P, b: P, s: Stroke, on: f32, off: f32) {
        let pts = [self.at(a, s), self.at(b, s)];
        self.out
            .extend(Shape::dashed_line(&pts, s, on * self.k, off * self.k));
    }

    /// Filled convex polygon with an optional outline.
    fn poly(&mut self, pts: &[P], fill: Color32, outline: Stroke) {
        let v = pts.iter().map(|&p| self.raw(p)).collect();
        self.out.push(Shape::convex_polygon(v, fill, outline));
    }

    /// Filled triangle.
    fn tri(&mut self, a: P, b: P, c: P, col: Color32) {
        self.poly(&[a, b, c], col, Stroke::NONE);
    }

    /// Filled polygon that may be concave (triangulated into a mesh, so
    /// pair it with an outline stroke to anti-alias the edge).
    fn poly_concave(&mut self, pts: &[P], col: Color32) {
        let v: Vec<Pos2> = pts.iter().map(|&p| self.raw(p)).collect();
        let mut mesh = Mesh::default();
        mesh.vertices
            .extend(v.iter().map(|&p| Vertex::untextured(p, col)));
        for [a, b, c] in triangulate(&v) {
            mesh.add_triangle(a as u32, b as u32, c as u32);
        }
        self.out.push(Shape::mesh(mesh));
    }

    /// Arrow head with its tip at `tip`, pointing along the unit vector `dir`.
    fn head(&mut self, tip: P, dir: P, len: f32, half: f32, col: Color32) {
        let base = (tip.0 - dir.0 * len, tip.1 - dir.1 * len);
        let n = (-dir.1, dir.0);
        self.tri(
            tip,
            (base.0 + n.0 * half, base.1 + n.1 * half),
            (base.0 - n.0 * half, base.1 - n.1 * half),
            col,
        );
    }

    /// Shaft plus head from `from` to `to`.
    fn arrow(&mut self, from: P, to: P, len: f32, half: f32, s: Stroke) {
        let d = unit(from, to);
        let shaft_end = (to.0 - d.0 * len * 0.6, to.1 - d.1 * len * 0.6);
        self.line(from, shaft_end, s);
        self.head(to, d, len, half, s.color);
    }
}

/// Unit vector from `a` to `b`.
fn unit(a: P, b: P) -> P {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = (dx * dx + dy * dy).sqrt().max(f32::EPSILON);
    (dx / l, dy / l)
}

/// Ear-clipping triangulation of a simple polygon.
fn triangulate(pts: &[Pos2]) -> Vec<[usize; 3]> {
    let n = pts.len();
    let mut out = Vec::new();
    if n < 3 {
        return out;
    }
    let cross = |a: Pos2, b: Pos2, c: Pos2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    let area: f32 = (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum();
    let orient = if area >= 0.0 { 1.0 } else { -1.0 };
    let mut idx: Vec<usize> = (0..n).collect();
    while idx.len() > 3 {
        let m = idx.len();
        let ear = (0..m).find(|&i| {
            let (a, b, c) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            if cross(pts[a], pts[b], pts[c]) * orient <= 0.0 {
                return false;
            }
            !idx.iter().any(|&q| {
                q != a && q != b && q != c && {
                    let d1 = cross(pts[a], pts[b], pts[q]) * orient;
                    let d2 = cross(pts[b], pts[c], pts[q]) * orient;
                    let d3 = cross(pts[c], pts[a], pts[q]) * orient;
                    d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0
                }
            })
        });
        let Some(i) = ear else { break };
        out.push([idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]]);
        idx.remove(i);
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

/// Rotates the local point `(u, v)` about `o`: `u` runs along the unit vector
/// `d`, `v` along its right-hand normal.
fn frame(o: P, d: P, u: f32, v: f32) -> P {
    (o.0 + d.0 * u - d.1 * v, o.1 + d.1 * u + d.0 * v)
}

/// Regular hexagon of the polygon glyphs (circumradius 7.2 about the centre).
const HEXAGON: [P; 6] = [
    (17.2, 10.0),
    (13.6, 16.2),
    (6.4, 16.2),
    (2.8, 10.0),
    (6.4, 3.8),
    (13.6, 3.8),
];

/// Outline of the straight slot glyphs: arc centres (6, 10) and (14, 10),
/// width 8.
fn stadium(p: &Pen) -> Vec<P> {
    let mut pts = p.arc_points((14.0, 10.0), 4.0, 4.0, -90.0, 90.0);
    pts.extend(p.arc_points((6.0, 10.0), 4.0, 4.0, 90.0, 270.0));
    pts
}

/// Centre and centre-line radius of the curved slot glyphs; the slot runs
/// from 220 to 320 degrees.
const ARC_SLOT: (P, f32) = ((10.0, 17.5), 8.6);

/// Outline of the curved slot glyphs: an arch about [`ARC_SLOT`] with
/// round ends.
fn arc_slot(p: &Pen) -> Vec<P> {
    let (c, r) = ARC_SLOT;
    let h = 2.0;
    let (a0, a1) = (220.0f32, 320.0f32);
    let end = |a: f32| {
        let a = a.to_radians();
        (c.0 + r * a.cos(), c.1 + r * a.sin())
    };
    let mut pts = p.arc_points(c, r + h, r + h, a0, a1);
    pts.extend(p.arc_points(end(a1), h, h, a1, a1 + 180.0));
    pts.extend(p.arc_points(c, r - h, r - h, a1, a0));
    pts.extend(p.arc_points(end(a0), h, h, a0 + 180.0, a0 + 360.0));
    pts
}

/// Draws one glyph.
fn draw(p: &mut Pen, icon: Icon) {
    let (ink, dim, tint) = (p.ink, p.dim, p.tint);
    let (main, thin, soft, hair, bold) = (p.main, p.thin, p.soft, p.hair, p.bold);
    match icon {
        // ----- browser -----
        Icon::Bulb | Icon::BulbOff => {
            // Glass (more than a half circle, cut off at the neck), screw
            // cap and filament; a lit bulb is filled and gives off rays.
            let lit = icon == Icon::Bulb;
            let glass = p.arc_points((10.0, 9.2), 5.0, 5.0, 132.3, 407.7);
            if lit {
                p.poly(&glass, ink.gamma_multiply(0.55), Stroke::NONE);
            }
            p.curve(&glass, main);
            p.line((6.64, 12.9), (7.9, 14.3), thin);
            p.line((13.36, 12.9), (12.1, 14.3), thin);
            p.poly(
                &[(7.9, 14.3), (12.1, 14.3), (12.1, 16.6), (7.9, 16.6)],
                ink,
                Stroke::NONE,
            );
            p.poly(
                &[(8.9, 16.6), (11.1, 16.6), (10.6, 18.4), (9.4, 18.4)],
                dim,
                Stroke::NONE,
            );
            p.path(
                &[
                    (8.7, 12.9),
                    (8.7, 10.4),
                    (10.0, 9.0),
                    (11.3, 10.4),
                    (11.3, 12.9),
                ],
                thin,
            );
            if lit {
                for angle in [-90.0f32, -135.0, -45.0, 180.0, 0.0] {
                    let (s, c) = angle.to_radians().sin_cos();
                    p.curve(
                        &[
                            (10.0 + 6.8 * c, 9.2 + 6.8 * s),
                            (10.0 + 8.3 * c, 9.2 + 8.3 * s),
                        ],
                        thin,
                    );
                }
            }
        }
        // ----- model mode -----
        Icon::TimelineStart | Icon::TimelinePrevious | Icon::TimelineNext | Icon::TimelineEnd => {
            let next = matches!(icon, Icon::TimelineNext | Icon::TimelineEnd);
            let (tip, tail) = if next { (14.0, 6.0) } else { (6.0, 14.0) };
            p.line((tail, 4.0), (tip, 10.0), main);
            p.line((tip, 10.0), (tail, 16.0), main);
            if matches!(icon, Icon::TimelineStart | Icon::TimelineEnd) {
                let x = if next { 17.0 } else { 3.0 };
                p.line((x, 3.0), (x, 17.0), main);
            }
        }
        Icon::Sketch => {
            // Sketch plane under a pencil.
            let plane = [(1.5, 15.0), (8.0, 11.5), (14.5, 15.0), (8.0, 18.5)];
            p.poly(&plane, tint, hair);
            let d = (FRAC_1_SQRT_2, -FRAC_1_SQRT_2);
            let t = (6.0, 15.0);
            let q = |u: f32, v: f32| frame(t, d, u, v);
            // Wood cone, body and eraser.
            p.tri(t, q(3.4, -2.0), q(3.4, 2.0), ink);
            p.poly(
                &[q(3.4, -2.0), q(12.5, -2.0), q(12.5, 2.0), q(3.4, 2.0)],
                tint,
                thin,
            );
            p.poly(
                &[q(12.5, -2.0), q(14.8, -2.0), q(14.8, 2.0), q(12.5, 2.0)],
                dim,
                Stroke::NONE,
            );
        }
        Icon::Extrude => {
            let top = [(2.5, 15.0), (10.0, 11.5), (17.5, 15.0), (10.0, 18.5)];
            p.poly(&top, tint, thin);
            p.arrow((10.0, 14.0), (10.0, 2.0), 5.0, 3.4, main);
        }
        Icon::Revolve => {
            // Profile on an axis with an arrow sweeping around it.
            p.dashed((4.0, 1.5), (4.0, 18.5), thin, 2.2, 1.6);
            p.poly(
                &[(4.0, 5.5), (10.0, 5.5), (10.0, 14.5), (4.0, 14.5)],
                tint,
                thin,
            );
            let pts = p.arc_points((4.0, 10.0), 11.5, 7.0, -78.0, 70.0);
            p.curve(&pts, main);
            if let Some(&last) = pts.last() {
                let prev = pts[pts.len() - 4];
                p.head(last, unit(prev, last), 5.0, 3.4, ink);
            }
        }
        Icon::Box => {
            let (t, ur, lr, b, ll, ul, c) = (
                (10.0, 2.0),
                (17.0, 6.0),
                (17.0, 14.0),
                (10.0, 18.0),
                (3.0, 14.0),
                (3.0, 6.0),
                (10.0, 10.0),
            );
            p.poly(&[t, ur, c, ul], tint, Stroke::NONE);
            p.ring(&[t, ur, lr, b, ll, ul], main);
            p.path(&[ul, c, ur], thin);
            p.line(c, b, thin);
        }
        Icon::Cylinder => {
            p.line((3.0, 5.5), (3.0, 14.5), main);
            p.line((17.0, 5.5), (17.0, 14.5), main);
            let bottom = p.arc_points((10.0, 14.5), 7.0, 2.8, 0.0, 180.0);
            p.curve(&bottom, main);
            p.ellipse((10.0, 5.5), 7.0, 2.8, tint, main);
        }
        Icon::Combine => {
            p.rect((2.5, 4.5), (11.5, 13.5), main);
            p.disc((13.0, 11.0), 5.6, tint);
            p.circle((13.0, 11.0), 5.6, main);
        }
        Icon::Move => {
            let c = 10.0;
            p.line((c, 4.5), (c, 15.5), main);
            p.line((4.5, c), (15.5, c), main);
            p.head((c, 1.0), (0.0, -1.0), 4.0, 3.2, ink);
            p.head((c, 19.0), (0.0, 1.0), 4.0, 3.2, ink);
            p.head((1.0, c), (-1.0, 0.0), 4.0, 3.2, ink);
            p.head((19.0, c), (1.0, 0.0), 4.0, 3.2, ink);
        }
        Icon::Mirror => {
            p.dashed((10.0, 1.5), (10.0, 18.5), thin, 2.2, 1.6);
            p.poly(&[(7.5, 5.0), (7.5, 15.0), (2.0, 15.0)], tint, main);
            p.poly(&[(12.5, 5.0), (12.5, 15.0), (18.0, 15.0)], dim, soft);
        }
        Icon::Pattern => {
            for row in 0..3 {
                for col in 0..3 {
                    let (x, y) = (2.0 + col as f32 * 6.0, 2.0 + row as f32 * 6.0);
                    let c = if row == 0 && col == 0 { ink } else { dim };
                    p.fill_rect((x, y), (x + 4.0, y + 4.0), c);
                }
            }
        }
        Icon::CircularPattern => {
            p.circle((10.0, 10.0), 6.6, hair);
            for i in 0..6 {
                let a = (-90.0 + 60.0 * i as f32).to_radians();
                let c = (10.0 + 6.6 * a.cos(), 10.0 + 6.6 * a.sin());
                p.disc(
                    c,
                    if i == 0 { 2.5 } else { 2.0 },
                    if i == 0 { ink } else { dim },
                );
            }
        }
        Icon::OffsetPlane => {
            let low = [(3.0, 14.0), (10.0, 10.5), (17.0, 14.0), (10.0, 17.5)];
            let high = [(3.0, 7.5), (10.0, 4.0), (17.0, 7.5), (10.0, 11.0)];
            p.poly(&low, Color32::TRANSPARENT, soft);
            p.poly(&high, tint, main);
            p.dashed((10.0, 11.0), (10.0, 14.0), hair, 1.2, 1.0);
        }
        Icon::Measure => {
            // Ruler rotated 45 degrees with graduations on one edge.
            let d = (FRAC_1_SQRT_2, -FRAC_1_SQRT_2);
            let o = (10.0, 10.0);
            let q = |u: f32, v: f32| frame(o, d, u, v);
            let outline = [q(-8.5, -3.0), q(8.5, -3.0), q(8.5, 3.0), q(-8.5, 3.0)];
            p.poly(&outline, tint, main);
            for (i, u) in [-5.0f32, -2.5, 0.0, 2.5, 5.0].into_iter().enumerate() {
                let len = if i % 2 == 0 { 3.2 } else { 2.0 };
                p.curve(&[q(u, -3.0), q(u, -3.0 + len)], thin);
            }
        }
        Icon::Import => {
            p.path(
                &[(3.0, 12.0), (3.0, 17.0), (17.0, 17.0), (17.0, 12.0)],
                main,
            );
            p.line((10.0, 2.0), (10.0, 9.0), main);
            p.head((10.0, 14.0), (0.0, 1.0), 6.0, 4.0, ink);
        }
        Icon::InsertSvg => {
            // A vector path with the handles of its two ends, dropped into
            // a tray.
            p.path(
                &[(2.5, 14.0), (2.5, 18.0), (17.5, 18.0), (17.5, 14.0)],
                thin,
            );
            let curve = p.bezier((3.0, 12.5), (5.0, 1.5), (15.0, 13.5), (17.0, 3.0));
            p.curve(&curve, main);
            p.line((3.0, 12.5), (5.0, 1.5), hair);
            p.line((17.0, 3.0), (15.0, 13.5), hair);
            p.fill_rect((4.0, 0.5), (6.0, 2.5), dim);
            p.fill_rect((14.0, 12.5), (16.0, 14.5), dim);
            p.disc((3.0, 12.5), 1.8, ink);
            p.disc((17.0, 3.0), 1.8, ink);
        }
        Icon::InsertDxf => {
            // A drawing sheet (a part outline with a hole) over a tray.
            p.path(
                &[(2.5, 14.0), (2.5, 18.0), (17.5, 18.0), (17.5, 14.0)],
                thin,
            );
            p.fill_rect((4.0, 2.0), (16.0, 14.5), tint);
            p.rect((4.0, 2.0), (16.0, 14.5), soft);
            p.path(&[(6.5, 12.0), (6.5, 4.5), (13.5, 4.5), (13.5, 8.0)], main);
            p.circle((10.5, 9.5), 2.0, main);
            p.disc((13.5, 8.0), 1.2, ink);
        }
        Icon::Parameters => {
            // Table of named values.
            p.fill_rect((2.5, 3.5), (17.5, 7.5), tint);
            p.rect((2.5, 3.5), (17.5, 16.5), main);
            p.line((2.5, 7.5), (17.5, 7.5), thin);
            p.line((2.5, 12.0), (17.5, 12.0), thin);
            p.line((8.0, 3.5), (8.0, 16.5), thin);
        }
        Icon::InsertMesh => {
            // A faceted gem (a mesh) dropped into a tray.
            p.path(
                &[(2.5, 14.5), (2.5, 18.0), (17.5, 18.0), (17.5, 14.5)],
                thin,
            );
            let ring = [
                (10.0, 1.5),
                (16.5, 5.0),
                (14.5, 11.5),
                (5.5, 11.5),
                (3.5, 5.0),
            ];
            p.poly(
                &[ring[0], ring[1], (10.0, 6.5), ring[4]],
                tint,
                Stroke::NONE,
            );
            p.ring(&ring, main);
            for v in [ring[0], ring[1], ring[2], ring[3], ring[4]] {
                p.line((10.0, 6.5), v, hair);
            }
            p.disc((10.0, 6.5), 1.3, ink);
        }
        Icon::FaceGroups => {
            // A hexagonal mesh in three regions, each with its own tone.
            let c = (10.0, 10.0);
            let v: Vec<P> = (0..6)
                .map(|i| {
                    let a = (-90.0 + 60.0 * i as f32).to_radians();
                    (10.0 + 8.2 * a.cos(), 10.0 + 8.2 * a.sin())
                })
                .collect();
            p.poly(
                &[c, v[0], v[1], v[2]],
                ink.gamma_multiply(0.75),
                Stroke::NONE,
            );
            p.poly(&[c, v[2], v[3], v[4]], tint, Stroke::NONE);
            p.poly(&[c, v[4], v[5], v[0]], dim, Stroke::NONE);
            p.ring(&v, main);
            for i in [0, 2, 4] {
                p.line(c, v[i], thin);
            }
        }
        Icon::ConvertMesh => {
            // Triangles to a solid.
            let sq = [(1.5, 5.0), (7.0, 5.0), (7.0, 15.0), (1.5, 15.0)];
            p.poly(&sq, tint, Stroke::NONE);
            p.ring(&sq, main);
            p.line((1.5, 5.0), (7.0, 15.0), hair);
            p.line((1.5, 10.0), (7.0, 10.0), hair);
            p.line((4.25, 5.0), (4.25, 15.0), hair);
            p.arrow((7.6, 10.0), (11.2, 10.0), 3.0, 2.3, thin);
            let (t, ur, lr, b, ll, ul, c) = (
                (15.25, 4.0),
                (18.5, 5.9),
                (18.5, 14.1),
                (15.25, 16.0),
                (12.0, 14.1),
                (12.0, 5.9),
                (15.25, 10.0),
            );
            p.poly(&[t, ur, c, ul], tint, Stroke::NONE);
            p.ring(&[t, ur, lr, b, ll, ul], main);
            p.path(&[ul, c, ur], thin);
            p.line(c, b, thin);
        }
        Icon::MeshInfo => {
            // A faceted gem with an information badge.
            let ring = [
                (8.0, 1.5),
                (14.0, 4.5),
                (12.0, 10.5),
                (4.0, 10.5),
                (2.0, 4.5),
            ];
            p.poly(&[ring[0], ring[1], (8.0, 6.0), ring[4]], tint, Stroke::NONE);
            p.ring(&ring, main);
            for v in ring {
                p.line((8.0, 6.0), v, hair);
            }
            p.circle((14.0, 14.0), 4.4, main);
            p.disc((14.0, 11.9), 0.9, ink);
            p.line((14.0, 13.6), (14.0, 16.4), thin);
        }
        Icon::Reduce => {
            // Many triangles on the left, few on the right, an arrow between.
            let l = [(1.5, 16.0), (1.5, 4.0), (8.0, 16.0)];
            p.poly(&l, tint, Stroke::NONE);
            p.ring(&l, main);
            for t in [0.25f32, 0.5, 0.75] {
                p.line(
                    (1.5, 4.0 + 12.0 * t),
                    (8.0 * t + 1.5 * (1.0 - t), 16.0),
                    hair,
                );
                p.line((1.5, 4.0), (1.5 + 6.5 * t, 16.0), hair);
            }
            p.arrow((9.0, 10.0), (12.0, 10.0), 2.6, 2.0, thin);
            let r = [(13.0, 16.0), (13.0, 4.0), (18.5, 16.0)];
            p.poly(&r, tint, Stroke::NONE);
            p.ring(&r, main);
        }
        Icon::Remesh => {
            // A strip of even triangles under a turning arrow.
            let (y0, y1) = (10.0, 17.0);
            p.fill_rect((2.0, y0), (18.0, y1), tint);
            p.rect((2.0, y0), (18.0, y1), main);
            for i in 0..4 {
                let x = 2.0 + 4.0 * i as f32;
                p.line((x, y1), (x + 4.0, y0), hair);
                if i > 0 {
                    p.line((x, y0), (x, y1), hair);
                }
            }
            let arc: Vec<P> = (0..=12)
                .map(|i| {
                    let a = (200.0 + 140.0 * i as f32 / 12.0).to_radians();
                    (10.0 + 6.5 * a.cos(), 8.5 + 5.0 * a.sin())
                })
                .collect();
            p.curve(&arc, thin);
            let end = arc[arc.len() - 1];
            p.head(end, (0.45, 0.9), 3.2, 2.6, ink);
        }
        Icon::SmoothMesh => {
            // A jagged polyline above, a smooth curve below.
            p.curve(
                &[
                    (2.0, 7.0),
                    (4.0, 3.5),
                    (6.0, 8.0),
                    (8.0, 3.0),
                    (10.0, 7.5),
                    (12.0, 3.5),
                    (14.0, 8.0),
                    (16.0, 4.0),
                    (18.0, 7.0),
                ],
                soft,
            );
            p.arrow((10.0, 9.0), (10.0, 12.0), 2.4, 1.8, thin);
            let wave: Vec<P> = (0..=16)
                .map(|i| {
                    let x = 2.0 + i as f32;
                    (x, 15.5 - 1.6 * (x * 0.55).sin())
                })
                .collect();
            p.curve(&wave, main);
        }
        Icon::Deviation => {
            // A reference line, the fitted curve near it, and the gaps
            // between them marked.
            p.dashed((2.0, 12.0), (18.0, 12.0), hair, 1.4, 1.0);
            let curve: Vec<P> = (0..=16)
                .map(|i| {
                    let x = 2.0 + i as f32;
                    (x, 12.0 - 4.5 * ((x - 2.0) * 0.39).sin())
                })
                .collect();
            p.curve(&curve, main);
            for x in [6.0f32, 10.0, 14.0] {
                let y = 12.0 - 4.5 * ((x - 2.0) * 0.39).sin();
                p.line((x, 12.0), (x, y), thin);
            }
            p.disc((10.0, 12.0 - 4.5 * (8.0f32 * 0.39).sin()), 1.4, ink);
        }
        // ----- sketch tools -----
        Icon::Select => {
            let arrow = [
                (5.0, 2.0),
                (5.0, 16.5),
                (8.6, 13.2),
                (11.0, 18.5),
                (13.4, 17.4),
                (11.1, 12.2),
                (15.6, 12.2),
            ];
            p.poly_concave(&arrow, ink);
            p.curve_closed(&arrow, thin);
        }
        Icon::Line => {
            p.line((4.0, 16.0), (16.0, 4.0), main);
            p.disc((4.0, 16.0), 2.3, ink);
            p.disc((16.0, 4.0), 2.3, ink);
        }
        Icon::Rectangle => {
            p.fill_rect((3.0, 5.0), (17.0, 15.0), tint);
            p.rect((3.0, 5.0), (17.0, 15.0), main);
            p.disc((3.0, 5.0), 2.3, ink);
            p.disc((17.0, 15.0), 2.3, ink);
        }
        Icon::Circle => {
            p.circle((10.0, 10.0), 6.5, main);
            p.disc((10.0, 10.0), 1.6, ink);
        }
        Icon::Arc => {
            // Quarter circle through start, mid and end points.
            let (c, r) = ((14.0, 16.0), 11.0);
            p.arc(c, r, 180.0, 270.0, main);
            for (a, size) in [(180.0f32, 2.3), (225.0, 1.7), (270.0, 2.3)] {
                let a = a.to_radians();
                p.disc((c.0 + r * a.cos(), c.1 + r * a.sin()), size, ink);
            }
        }
        Icon::Polygon => {
            // Vertices on the circle.
            p.circle((10.0, 10.0), 7.2, thin);
            p.ring(&HEXAGON, main);
            p.disc(HEXAGON[0], 1.8, ink);
        }
        Icon::Slot => {
            let outline = stadium(p);
            p.curve_closed(&outline, main);
            p.disc((6.0, 10.0), 1.1, ink);
            p.disc((14.0, 10.0), 1.1, ink);
        }
        Icon::Spline => {
            let (p0, p1, p2, p3) = ((3.0, 14.5), (7.0, 2.0), (13.0, 18.0), (17.0, 5.5));
            let pts = p.bezier(p0, p1, p2, p3);
            p.curve(&pts, main);
            p.disc(p0, 2.0, ink);
            p.disc((10.0, 10.0), 2.0, ink);
            p.disc(p3, 2.0, ink);
        }
        Icon::Point => {
            p.line((10.0, 2.0), (10.0, 18.0), thin);
            p.line((2.0, 10.0), (18.0, 10.0), thin);
            p.disc((10.0, 10.0), 3.0, ink);
        }
        Icon::Dimension => {
            p.line((3.0, 3.0), (3.0, 14.0), thin);
            p.line((17.0, 3.0), (17.0, 14.0), thin);
            p.line((6.0, 10.0), (14.0, 10.0), thin);
            p.head((3.0, 10.0), (-1.0, 0.0), 4.5, 2.4, ink);
            p.head((17.0, 10.0), (1.0, 0.0), 4.5, 2.4, ink);
        }
        // ----- sketch tool variants -----
        Icon::MidpointLine => {
            p.line((4.0, 16.0), (16.0, 4.0), main);
            p.disc((4.0, 16.0), 1.6, dim);
            p.disc((16.0, 4.0), 1.6, dim);
            p.disc((10.0, 10.0), 2.6, ink);
        }
        Icon::RectangleThreePoint => {
            let q = [(4.0, 11.5), (11.5, 4.0), (16.5, 9.0), (9.0, 16.5)];
            p.poly(&q, tint, main);
            for c in &q[..3] {
                p.disc(*c, 2.0, ink);
            }
        }
        Icon::RectangleCenter => {
            p.fill_rect((3.0, 5.0), (17.0, 15.0), tint);
            p.rect((3.0, 5.0), (17.0, 15.0), main);
            p.dashed((10.0, 10.0), (17.0, 15.0), hair, 1.6, 1.2);
            p.disc((10.0, 10.0), 2.0, ink);
            p.disc((17.0, 15.0), 2.3, ink);
        }
        Icon::CircleTwoPoint => {
            p.circle((10.0, 10.0), 6.5, main);
            p.dashed((3.5, 10.0), (16.5, 10.0), hair, 1.6, 1.2);
            p.disc((3.5, 10.0), 2.0, ink);
            p.disc((16.5, 10.0), 2.0, ink);
        }
        Icon::CircleThreePoint => {
            let (c, r) = ((10.0, 10.0), 6.5);
            p.circle(c, r, main);
            for a in [-90.0f32, 150.0, 30.0] {
                let a = a.to_radians();
                p.disc((c.0 + r * a.cos(), c.1 + r * a.sin()), 2.0, ink);
            }
        }
        Icon::CircleTwoTangent => {
            // Two lines meeting at a corner and a circle touching both.
            p.line((3.0, 2.5), (3.0, 17.0), soft);
            p.line((3.0, 17.0), (17.5, 17.0), soft);
            p.circle((9.0, 11.0), 6.0, main);
        }
        Icon::CircleThreeTangent => {
            // Triangle and its incircle.
            p.ring(&[(2.0, 17.5), (18.0, 17.5), (10.0, 3.0)], soft);
            p.circle((10.0, 12.78), 4.72, main);
        }
        Icon::ArcCenter => {
            let c = (5.0, 15.0);
            p.arc(c, 11.0, 270.0, 360.0, main);
            p.dashed(c, (5.0, 4.0), hair, 1.6, 1.2);
            p.dashed(c, (16.0, 15.0), hair, 1.6, 1.2);
            p.disc(c, 2.0, ink);
        }
        Icon::ArcTangent => {
            // A line continued by an arc that leaves it tangentially.
            p.line((2.0, 16.0), (9.0, 16.0), soft);
            p.arc((9.0, 9.0), 7.0, 90.0, -45.0, main);
            p.disc((9.0, 16.0), 2.0, ink);
            let a = (-45.0f32).to_radians();
            p.disc((9.0 + 7.0 * a.cos(), 9.0 + 7.0 * a.sin()), 2.0, ink);
        }
        Icon::PolygonCircumscribed => {
            // Edges touching the circle.
            let r = 8.4;
            let ring: Vec<P> = (0..6)
                .map(|i| {
                    let a = (60.0 * i as f32).to_radians();
                    (10.0 + r * a.cos(), 10.0 + r * a.sin())
                })
                .collect();
            p.circle((10.0, 10.0), r * 0.866, thin);
            p.ring(&ring, main);
            p.disc((10.0, 10.0), 1.3, dim);
        }
        Icon::PolygonEdge => {
            p.ring(&HEXAGON, soft);
            p.line(HEXAGON[1], HEXAGON[2], bold);
            p.disc(HEXAGON[1], 2.0, ink);
            p.disc(HEXAGON[2], 2.0, ink);
        }
        Icon::SlotOverall => {
            let outline = stadium(p);
            p.curve_closed(&outline, main);
            p.disc((2.0, 10.0), 1.7, ink);
            p.disc((18.0, 10.0), 1.7, ink);
        }
        Icon::SlotCenterPoint => {
            let outline = stadium(p);
            p.curve_closed(&outline, main);
            p.dashed((10.0, 10.0), (14.0, 10.0), hair, 1.2, 1.0);
            p.disc((10.0, 10.0), 1.7, ink);
            p.disc((14.0, 10.0), 1.1, ink);
        }
        Icon::SlotThreePointArc => {
            let (c, r) = ARC_SLOT;
            let outline = arc_slot(p);
            p.curve_closed(&outline, main);
            for a in [220.0f32, 270.0, 320.0] {
                let a = a.to_radians();
                p.disc((c.0 + r * a.cos(), c.1 + r * a.sin()), 1.3, ink);
            }
        }
        Icon::SlotCenterPointArc => {
            let (c, r) = ARC_SLOT;
            let outline = arc_slot(p);
            p.curve_closed(&outline, main);
            for a in [220.0f32, 320.0] {
                let a = a.to_radians();
                let e = (c.0 + r * a.cos(), c.1 + r * a.sin());
                p.dashed(c, e, hair, 1.2, 1.0);
                p.disc(e, 1.1, ink);
            }
            p.disc(c, 1.5, ink);
        }
        Icon::SplineControl => {
            let cv = [(3.0, 15.0), (6.0, 3.5), (14.0, 16.5), (17.0, 5.0)];
            p.path(&cv, hair);
            let pts = p.bezier(cv[0], cv[1], cv[2], cv[3]);
            p.curve(&pts, main);
            for c in cv {
                p.fill_rect((c.0 - 1.4, c.1 - 1.4), (c.0 + 1.4, c.1 + 1.4), ink);
            }
        }
        Icon::Ellipse => {
            p.ellipse((10.0, 10.0), 8.0, 5.0, Color32::TRANSPARENT, main);
            p.disc((10.0, 10.0), 1.4, ink);
        }
        Icon::Conic => {
            // Curve inside the triangle of its end tangents.
            let (a, apex, b) = ((3.0, 16.0), (10.0, 3.0), (17.0, 16.0));
            p.dashed(a, apex, hair, 1.6, 1.2);
            p.dashed(apex, b, hair, 1.6, 1.2);
            let pts = p.bezier(a, (7.67, 7.33), (12.33, 7.33), b);
            p.curve(&pts, main);
            p.disc(a, 1.8, ink);
            p.disc(b, 1.8, ink);
        }
        Icon::Text => {
            p.path(&[(4.0, 17.0), (10.0, 3.0), (16.0, 17.0)], main);
            p.line((6.6, 11.5), (13.4, 11.5), main);
        }
        Icon::Project => {
            // An edge above a plane and its image on the plane.
            let plane = [(1.5, 14.5), (10.0, 11.0), (18.5, 14.5), (10.0, 18.0)];
            p.poly(&plane, tint, hair);
            p.line((5.0, 3.5), (15.0, 3.5), main);
            p.dashed((5.0, 3.5), (5.0, 12.5), hair, 1.4, 1.1);
            p.dashed((15.0, 3.5), (15.0, 12.5), hair, 1.4, 1.1);
            p.line((5.0, 14.5), (15.0, 14.5), soft);
            p.head((5.0, 13.0), (0.0, 1.0), 2.6, 1.6, dim);
            p.head((15.0, 13.0), (0.0, 1.0), 2.6, 1.6, dim);
        }
        Icon::Intersect => {
            // A column through a plane, the section outlined.
            let plane = [(1.5, 11.5), (10.0, 8.0), (18.5, 11.5), (10.0, 15.0)];
            p.poly(&plane, tint, hair);
            p.line((6.0, 3.0), (6.0, 17.5), soft);
            p.line((14.0, 3.0), (14.0, 17.5), soft);
            p.line((6.0, 3.0), (14.0, 3.0), soft);
            p.ring(
                &[(6.0, 11.5), (10.0, 9.8), (14.0, 11.5), (10.0, 13.2)],
                main,
            );
        }
        Icon::Include => {
            // An edge lying in the plane, brought in as it is.
            let plane = [(1.5, 13.5), (10.0, 10.0), (18.5, 13.5), (10.0, 17.0)];
            p.poly(&plane, tint, hair);
            p.line((4.5, 13.5), (15.5, 13.5), main);
            p.disc((4.5, 13.5), 1.8, ink);
            p.disc((15.5, 13.5), 1.8, ink);
            p.line((10.0, 2.0), (10.0, 8.0), main);
            p.line((7.0, 5.0), (13.0, 5.0), main);
        }
        // ----- sketch modify tools -----
        Icon::Fillet => {
            p.path(&[(3.0, 11.0), (3.0, 17.0), (9.0, 17.0)], hair);
            p.line((3.0, 3.0), (3.0, 11.0), main);
            p.line((9.0, 17.0), (17.0, 17.0), main);
            p.arc((9.0, 11.0), 6.0, 180.0, 90.0, main);
        }
        Icon::Chamfer => {
            p.path(&[(3.0, 11.0), (3.0, 17.0), (9.0, 17.0)], hair);
            p.path(&[(3.0, 3.0), (3.0, 11.0), (9.0, 17.0), (17.0, 17.0)], main);
        }
        Icon::Trim => {
            // The part beyond the cutting line goes away.
            p.line((11.0, 2.5), (11.0, 17.5), soft);
            p.line((2.5, 10.0), (11.0, 10.0), main);
            p.dashed((11.0, 10.0), (18.0, 10.0), hair, 1.6, 1.2);
            p.disc((11.0, 10.0), 1.6, ink);
        }
        Icon::Extend => {
            p.line((16.5, 2.5), (16.5, 17.5), soft);
            p.line((2.5, 10.0), (9.0, 10.0), main);
            p.dashed((9.0, 10.0), (12.5, 10.0), thin, 1.4, 1.0);
            p.head((16.0, 10.0), (1.0, 0.0), 4.0, 2.8, ink);
        }
        Icon::Break => {
            // A curve split in two where another crosses it.
            p.dashed((10.0, 2.5), (10.0, 17.5), hair, 1.6, 1.2);
            p.line((2.5, 12.5), (7.5, 10.5), main);
            p.line((12.5, 9.5), (17.5, 7.5), main);
            p.disc((7.5, 10.5), 1.9, ink);
            p.disc((12.5, 9.5), 1.9, ink);
        }
        Icon::Offset => {
            let c = (10.0, 18.0);
            p.arc(c, 10.0, 210.0, 330.0, main);
            p.arc(c, 5.5, 210.0, 330.0, soft);
            p.line((10.0, 8.0), (10.0, 10.5), thin);
            p.head((10.0, 12.5), (0.0, 1.0), 2.6, 2.0, ink);
        }
        Icon::Blend => {
            // Two lines whose ends a smooth S-curve joins.
            p.line((2.0, 15.5), (7.0, 15.5), soft);
            p.line((13.0, 4.5), (18.0, 4.5), soft);
            let pts = p.bezier((7.0, 15.5), (11.0, 15.5), (9.0, 4.5), (13.0, 4.5));
            p.curve(&pts, main);
            p.disc((7.0, 15.5), 1.8, ink);
            p.disc((13.0, 4.5), 1.8, ink);
        }
        Icon::Scale => {
            p.rect((2.5, 2.5), (17.5, 17.5), hair);
            p.fill_rect((2.5, 11.0), (9.0, 17.5), tint);
            p.rect((2.5, 11.0), (9.0, 17.5), main);
            p.arrow((8.0, 12.0), (16.0, 4.0), 4.5, 2.6, main);
        }
        Icon::Centerline => {
            // Dash-dot pattern along the diagonal.
            let (a, b) = ((3.0f32, 17.0f32), (17.0f32, 3.0f32));
            let at = |t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            for (t0, t1) in [(0.0, 0.3), (0.39, 0.43), (0.52, 0.82), (0.91, 1.0)] {
                p.line(at(t0), at(t1), main);
            }
        }
        // ----- constraints -----
        Icon::HorizontalVertical => {
            p.line((4.0, 16.0), (17.0, 16.0), main);
            p.line((4.0, 16.0), (4.0, 3.0), main);
            p.disc((17.0, 16.0), 2.2, ink);
            p.disc((4.0, 3.0), 2.2, ink);
            p.disc((4.0, 16.0), 1.6, dim);
        }
        Icon::Collinear => {
            p.line((2.0, 15.0), (8.0, 12.0), main);
            p.line((12.0, 10.0), (18.0, 7.0), main);
            p.dashed((8.0, 12.0), (12.0, 10.0), hair, 1.2, 1.0);
            p.disc((2.0, 15.0), 1.6, ink);
            p.disc((18.0, 7.0), 1.6, ink);
        }
        Icon::Symmetry => {
            p.dashed((10.0, 2.0), (10.0, 18.0), thin, 2.0, 1.6);
            p.tri((3.0, 6.0), (3.0, 14.0), (7.5, 10.0), ink);
            p.tri((17.0, 6.0), (17.0, 14.0), (12.5, 10.0), ink);
        }
        Icon::Curvature => {
            let left = p.bezier((2.0, 16.0), (6.0, 16.0), (8.0, 10.0), (10.0, 10.0));
            let right = p.bezier((10.0, 10.0), (12.0, 10.0), (14.0, 4.0), (18.0, 4.0));
            p.curve(&left, main);
            p.curve(&right, soft);
            p.disc((10.0, 10.0), 1.8, ink);
        }
        Icon::Horizontal => {
            p.line((3.0, 10.0), (17.0, 10.0), main);
            p.disc((3.0, 10.0), 2.4, ink);
            p.disc((17.0, 10.0), 2.4, ink);
        }
        Icon::Vertical => {
            p.line((10.0, 3.0), (10.0, 17.0), main);
            p.disc((10.0, 3.0), 2.4, ink);
            p.disc((10.0, 17.0), 2.4, ink);
        }
        Icon::Perpendicular => {
            p.line((3.0, 16.0), (17.0, 16.0), main);
            p.line((10.0, 16.0), (10.0, 3.0), main);
            p.path(&[(10.0, 12.0), (14.0, 12.0), (14.0, 16.0)], thin);
        }
        Icon::Parallel => {
            p.line((3.0, 13.0), (12.0, 4.0), main);
            p.line((8.0, 18.0), (17.0, 9.0), main);
        }
        Icon::Equal => {
            p.line((3.0, 7.0), (17.0, 7.0), main);
            p.line((3.0, 13.0), (17.0, 13.0), main);
        }
        Icon::Tangent => {
            p.circle((10.0, 12.0), 5.0, main);
            p.line((2.0, 7.0), (18.0, 7.0), main);
        }
        Icon::Concentric => {
            p.circle((10.0, 10.0), 7.0, main);
            p.circle((10.0, 10.0), 3.0, main);
        }
        Icon::Coincident => {
            p.tri((2.0, 5.5), (2.0, 14.5), (8.0, 10.0), ink);
            p.tri((18.0, 5.5), (18.0, 14.5), (12.0, 10.0), ink);
            p.disc((10.0, 10.0), 1.7, ink);
        }
        Icon::Midpoint => {
            p.line((2.0, 14.0), (18.0, 14.0), main);
            p.line((2.0, 11.0), (2.0, 17.0), thin);
            p.line((18.0, 11.0), (18.0, 17.0), thin);
            p.tri((6.5, 3.5), (13.5, 3.5), (10.0, 11.0), ink);
        }
        Icon::Fix => {
            // Padlock.
            let shackle = p.arc_points((10.0, 7.0), 3.5, 3.5, 180.0, 360.0);
            let mut s = vec![(6.5, 10.0)];
            s.extend(shackle);
            s.push((13.5, 10.0));
            p.curve(&s, main);
            p.fill_rect((4.0, 9.5), (16.0, 18.0), tint);
            p.rect((4.0, 9.5), (16.0, 18.0), main);
            p.disc((10.0, 13.0), 1.5, ink);
            p.line((10.0, 13.0), (10.0, 16.0), thin);
        }
        // ----- sketch actions -----
        Icon::Construction => {
            p.dashed((3.0, 17.0), (17.0, 3.0), main, 3.6, 2.6);
        }
        Icon::LookAt => {
            let upper = p.bezier((1.5, 10.0), (5.0, 3.0), (15.0, 3.0), (18.5, 10.0));
            let lower = p.bezier((18.5, 10.0), (15.0, 17.0), (5.0, 17.0), (1.5, 10.0));
            let mut eye = upper;
            eye.extend(lower);
            p.curve_closed(&eye, main);
            p.circle((10.0, 10.0), 3.2, thin);
            p.disc((10.0, 10.0), 1.6, ink);
        }
        // ----- data panel -----
        Icon::DataPanel => {
            for row in 0..3 {
                for col in 0..3 {
                    let (x, y) = (2.5 + col as f32 * 6.0, 2.5 + row as f32 * 6.0);
                    p.fill_rect((x, y), (x + 3.5, y + 3.5), ink);
                }
            }
        }
        Icon::Home => {
            p.poly(
                &[
                    (4.5, 9.5),
                    (10.0, 4.5),
                    (15.5, 9.5),
                    (15.5, 17.0),
                    (4.5, 17.0),
                ],
                tint,
                Stroke::NONE,
            );
            p.path(&[(2.5, 10.5), (10.0, 3.0), (17.5, 10.5)], main);
            p.path(&[(4.5, 9.0), (4.5, 17.0), (15.5, 17.0), (15.5, 9.0)], main);
            p.fill_rect((8.5, 12.0), (11.5, 17.0), ink);
        }
        Icon::Back => {
            p.arrow((17.0, 10.0), (3.0, 10.0), 6.0, 4.5, main);
        }
        Icon::LibraryProject => {
            p.poly(
                &[(3.0, 8.0), (17.0, 8.0), (17.0, 17.0), (3.0, 17.0)],
                tint,
                main,
            );
            p.rect((2.0, 4.0), (18.0, 8.0), main);
            p.line((8.0, 11.0), (12.0, 11.0), main);
        }
        Icon::Folder => {
            p.poly(
                &[
                    (2.0, 5.0),
                    (8.0, 5.0),
                    (10.0, 7.0),
                    (18.0, 7.0),
                    (18.0, 16.0),
                    (2.0, 16.0),
                ],
                tint,
                main,
            );
            p.line((2.0, 9.0), (18.0, 9.0), thin);
        }
        Icon::Milestone => {
            p.line((5.0, 2.0), (5.0, 18.0), main);
            p.poly(&[(5.0, 3.0), (16.5, 6.5), (5.0, 10.5)], ink, Stroke::NONE);
        }
        Icon::Pin => {
            p.disc((10.0, 6.5), 4.0, ink);
            p.line((5.0, 10.5), (15.0, 10.5), main);
            p.line((10.0, 10.5), (10.0, 18.0), main);
        }
        Icon::Trash => {
            p.line((3.0, 5.0), (17.0, 5.0), main);
            p.path(&[(8.0, 5.0), (8.0, 2.5), (12.0, 2.5), (12.0, 5.0)], thin);
            p.poly(
                &[(5.0, 5.0), (15.0, 5.0), (14.0, 18.0), (6.0, 18.0)],
                tint,
                main,
            );
            p.line((8.5, 8.0), (8.5, 15.0), thin);
            p.line((11.5, 8.0), (11.5, 15.0), thin);
        }
        Icon::FinishSketch => {
            p.path(&[(3.0, 10.5), (7.5, 15.0), (17.0, 4.5)], bold);
        }
        // ----- Design workspace: SOLID / SURFACE -----
        Icon::NewComponent => {
            // A box with a star: new.
            p.poly(
                &[(3.0, 8.0), (10.0, 5.0), (17.0, 8.0), (10.0, 11.0)],
                tint,
                thin,
            );
            p.ring(
                &[
                    (3.0, 8.0),
                    (10.0, 11.0),
                    (17.0, 8.0),
                    (17.0, 15.0),
                    (10.0, 18.5),
                    (3.0, 15.0),
                ],
                main,
            );
            p.line((10.0, 11.0), (10.0, 18.5), thin);
            p.line((15.5, 1.0), (15.5, 5.0), thin);
            p.line((13.5, 3.0), (17.5, 3.0), thin);
        }
        Icon::Form => {
            // A smooth blob with control points on its cage.
            let blob = p.bezier((3.0, 12.0), (2.0, 2.0), (18.0, 2.0), (17.0, 12.0));
            let mut pts = blob.clone();
            pts.extend(p.bezier((17.0, 12.0), (16.0, 18.0), (4.0, 18.0), (3.0, 12.0)));
            p.poly(&pts, tint, Stroke::NONE);
            p.curve_closed(&pts, main);
            for c in [(3.0, 4.0), (17.0, 4.0), (17.0, 17.0), (3.0, 17.0)] {
                p.disc(c, 1.3, ink);
            }
            p.ring(&[(3.0, 4.0), (17.0, 4.0), (17.0, 17.0), (3.0, 17.0)], hair);
        }
        Icon::BaseFeature => {
            p.rect((3.0, 6.0), (17.0, 16.0), main);
            p.fill_rect((3.0, 6.0), (17.0, 9.0), dim);
            p.line((6.0, 12.5), (14.0, 12.5), thin);
        }
        Icon::Derive => {
            p.rect((2.5, 2.5), (9.5, 9.5), soft);
            p.rect((10.5, 10.5), (17.5, 17.5), main);
            p.arrow((6.0, 11.0), (9.5, 14.0), 3.5, 2.6, thin);
        }
        Icon::Sweep => {
            let path = p.bezier((3.0, 16.0), (6.0, 4.0), (12.0, 16.0), (17.0, 5.0));
            p.curve(&path, thin);
            p.ellipse((4.5, 14.0), 2.0, 3.2, tint, main);
            p.ellipse((15.5, 5.5), 2.0, 3.2, tint, main);
        }
        Icon::Loft => {
            p.rect((2.5, 13.0), (9.5, 17.5), main);
            p.circle((14.0, 5.5), 3.5, main);
            p.line((2.5, 13.0), (10.5, 5.5), hair);
            p.line((9.5, 13.0), (17.5, 5.5), hair);
        }
        Icon::Rib => {
            p.path(&[(2.5, 4.0), (2.5, 17.0), (17.5, 17.0)], main);
            p.poly(&[(2.5, 7.0), (2.5, 17.0), (12.5, 17.0)], tint, thin);
        }
        Icon::Web => {
            p.rect((2.5, 2.5), (17.5, 17.5), main);
            p.line((2.5, 10.0), (17.5, 10.0), thin);
            p.line((10.0, 2.5), (10.0, 17.5), thin);
        }
        Icon::Emboss => {
            p.poly(
                &[(2.5, 13.0), (10.0, 9.5), (17.5, 13.0), (10.0, 16.5)],
                tint,
                thin,
            );
            p.path(
                &[
                    (6.0, 12.5),
                    (8.0, 5.0),
                    (10.0, 10.0),
                    (12.0, 5.0),
                    (14.0, 12.5),
                ],
                main,
            );
        }
        Icon::Hole => {
            p.ellipse((10.0, 6.0), 7.5, 3.0, tint, main);
            p.ellipse((10.0, 6.0), 3.5, 1.4, dim, thin);
            p.dashed((6.5, 6.5), (6.5, 16.5), hair, 1.6, 1.2);
            p.dashed((13.5, 6.5), (13.5, 16.5), hair, 1.6, 1.2);
            p.arc((10.0, 16.5), 3.5, 0.0, 180.0, thin);
        }
        Icon::Thread => {
            p.line((6.0, 2.5), (6.0, 17.5), thin);
            p.line((14.0, 2.5), (14.0, 17.5), thin);
            for y in [4.0, 8.0, 12.0, 16.0] {
                p.line((6.0, y + 1.5), (14.0, y - 1.5), main);
            }
        }
        Icon::Sphere => {
            p.disc((10.0, 10.0), 7.5, tint);
            p.circle((10.0, 10.0), 7.5, main);
            p.ellipse((10.0, 10.0), 7.5, 2.6, Color32::TRANSPARENT, hair);
        }
        Icon::Torus => {
            p.ellipse((10.0, 10.0), 7.5, 5.0, tint, main);
            p.ellipse((10.0, 9.5), 3.5, 1.6, dim, thin);
        }
        Icon::Coil => {
            for i in 0..4 {
                let y = 4.0 + i as f32 * 3.5;
                let a = p.arc_points((10.0, y), 6.5, 1.8, 0.0, 180.0);
                p.curve(&a, main);
                let b = p.arc_points((10.0, y + 1.75), 6.5, 1.8, 180.0, 360.0);
                p.curve(&b, hair);
            }
        }
        Icon::Gear => {
            let mut rim = Vec::new();
            for i in 0..48 {
                let a = (i as f32 / 48.0) * std::f32::consts::TAU;
                // Ten teeth: square-ish bumps on a circle.
                let tooth = ((a * 10.0 / std::f32::consts::TAU).fract() < 0.5) as i32 as f32;
                let r = 5.6 + 1.9 * tooth;
                rim.push((10.0 + r * a.cos(), 10.0 + r * a.sin()));
            }
            p.poly(&rim, tint, main);
            p.circle((10.0, 10.0), 2.2, thin);
        }
        Icon::Bolt => {
            p.poly(
                &[(4.0, 3.0), (16.0, 3.0), (16.0, 7.0), (4.0, 7.0)],
                tint,
                main,
            );
            p.line((8.0, 3.0), (8.0, 7.0), hair);
            p.line((12.0, 3.0), (12.0, 7.0), hair);
            p.rect((7.5, 7.0), (12.5, 17.0), main);
            for y in [9.5, 12.0, 14.5] {
                p.line((7.5, y), (12.5, y - 1.2), hair);
            }
        }
        Icon::Nut => {
            let hex: Vec<(f32, f32)> = (0..6)
                .map(|i| {
                    let a = (30.0 + 60.0 * i as f32).to_radians();
                    (10.0 + 7.5 * a.cos(), 10.0 + 7.5 * a.sin())
                })
                .collect();
            p.poly(&hex, tint, main);
            p.circle((10.0, 10.0), 3.2, main);
        }
        Icon::Washer => {
            p.disc((10.0, 10.0), 7.5, tint);
            p.circle((10.0, 10.0), 7.5, main);
            p.circle((10.0, 10.0), 3.5, main);
        }
        Icon::Bend => {
            let outer = p.arc_points((17.0, 17.0), 13.5, 13.5, 180.0, 270.0);
            let inner = p.arc_points((17.0, 17.0), 8.5, 8.5, 180.0, 270.0);
            p.curve(&outer, main);
            p.curve(&inner, main);
            p.line((3.5, 17.0), (8.5, 17.0), main);
            p.line((17.0, 3.5), (17.0, 8.5), main);
        }
        Icon::Twist => {
            for k in 0..3 {
                let x = 5.0 + k as f32 * 5.0;
                let a = p.bezier(
                    (x - 2.5, 17.0),
                    (x + 4.0, 12.0),
                    (x - 4.0, 8.0),
                    (x + 2.5, 3.0),
                );
                p.curve(&a, if k == 1 { main } else { thin });
            }
            p.line((2.5, 17.0), (17.5, 17.0), hair);
            p.line((2.5, 3.0), (17.5, 3.0), hair);
        }
        Icon::Taper => {
            p.poly(
                &[(3.0, 17.0), (17.0, 17.0), (13.0, 3.0), (7.0, 3.0)],
                tint,
                main,
            );
        }
        Icon::Shear => {
            p.poly(
                &[(3.0, 17.0), (11.0, 17.0), (17.0, 3.0), (9.0, 3.0)],
                tint,
                main,
            );
            p.rect((3.0, 3.0), (11.0, 17.0), hair);
        }
        Icon::Lattice => {
            for i in 0..3 {
                let t = 3.0 + i as f32 * 7.0;
                p.line((3.0, t), (17.0, t), thin);
                p.line((t, 3.0), (t, 17.0), thin);
            }
            p.poly(
                &[
                    (6.0, 15.0),
                    (14.0, 15.0),
                    (15.0, 9.0),
                    (10.0, 5.5),
                    (5.0, 9.0),
                ],
                tint,
                main,
            );
            for c in [(10.0, 5.5), (17.0, 3.0)] {
                p.disc(c, 1.4, main.color);
            }
        }
        Icon::Stress => {
            // A cantilever with a load arrow and a red root.
            p.fill_rect((2.5, 4.0), (4.0, 16.0), dim);
            p.poly(
                &[(4.0, 8.0), (17.0, 9.5), (17.0, 12.0), (4.0, 13.0)],
                tint,
                main,
            );
            p.disc((5.5, 10.5), 1.6, Color32::from_rgb(220, 60, 50));
            p.arrow((15.5, 2.5), (15.5, 8.5), 2.6, 2.0, main);
        }
        Icon::Modal => {
            let a = p.bezier((2.5, 10.0), (6.0, 2.5), (14.0, 17.5), (17.5, 10.0));
            p.curve(&a, main);
            let b = p.bezier((2.5, 10.0), (6.0, 17.5), (14.0, 2.5), (17.5, 10.0));
            p.curve(&b, thin);
            p.line((2.5, 4.0), (2.5, 16.0), main);
        }
        Icon::Thermal => {
            p.rect((8.5, 2.5), (11.5, 13.0), main);
            p.disc((10.0, 15.0), 2.8, Color32::from_rgb(220, 70, 50));
            p.fill_rect((9.3, 7.0), (10.7, 14.0), Color32::from_rgb(220, 70, 50));
            for y in [5.0, 8.0, 11.0] {
                p.line((12.0, y), (14.0, y), thin);
            }
        }
        Icon::ShapeOptimization => {
            p.rect((2.5, 4.0), (17.5, 16.0), hair);
            p.poly(
                &[
                    (2.5, 4.0),
                    (6.0, 4.0),
                    (10.0, 9.5),
                    (17.5, 13.0),
                    (17.5, 16.0),
                    (13.0, 16.0),
                    (8.0, 12.0),
                    (2.5, 9.0),
                ],
                tint,
                main,
            );
            p.line((2.5, 16.0), (8.0, 12.0), thin);
        }
        Icon::Render => {
            // A teapot-ish sphere on a ground with a sun.
            p.disc((15.0, 4.5), 2.2, Color32::from_rgb(240, 190, 60));
            p.line((2.5, 15.5), (17.5, 15.5), thin);
            p.disc((9.0, 10.5), 5.0, tint);
            p.circle((9.0, 10.5), 5.0, main);
            p.disc((7.3, 8.8), 1.3, Color32::from_white_alpha(200));
        }
        Icon::Pipe => {
            let path = p.bezier((3.0, 16.0), (3.0, 6.0), (8.0, 4.0), (17.0, 4.0));
            p.curve(&path, bold);
            p.ellipse((3.0, 16.0), 2.6, 1.2, dim, thin);
            p.ellipse((17.0, 4.0), 1.2, 2.6, dim, thin);
        }
        Icon::PatternPath => {
            let path = p.bezier((2.0, 16.0), (6.0, 2.0), (14.0, 18.0), (18.0, 4.0));
            p.curve(&path, hair);
            for c in [(3.5, 12.5), (10.0, 10.0), (16.5, 7.5)] {
                p.fill_rect((c.0 - 2.0, c.1 - 2.0), (c.0 + 2.0, c.1 + 2.0), dim);
                p.rect((c.0 - 2.0, c.1 - 2.0), (c.0 + 2.0, c.1 + 2.0), thin);
            }
        }
        Icon::Thicken => {
            let top = p.bezier((2.5, 8.0), (7.0, 3.0), (13.0, 11.0), (17.5, 6.0));
            let bottom = p.bezier((2.5, 13.0), (7.0, 8.0), (13.0, 16.0), (17.5, 11.0));
            p.curve(&top, main);
            p.curve(&bottom, soft);
            p.line((2.5, 8.0), (2.5, 13.0), thin);
            p.line((17.5, 6.0), (17.5, 11.0), thin);
        }
        Icon::BoundaryFill => {
            p.rect((2.5, 5.0), (12.5, 15.0), soft);
            p.circle((12.5, 10.0), 5.0, soft);
            p.poly(
                &[(7.5, 5.0), (12.5, 5.0), (12.5, 15.0), (7.5, 15.0)],
                tint,
                main,
            );
        }
        Icon::PressPull => {
            p.poly(
                &[(3.0, 12.0), (10.0, 8.5), (17.0, 12.0), (10.0, 15.5)],
                tint,
                main,
            );
            p.arrow((10.0, 12.0), (10.0, 2.0), 4.0, 3.0, main);
            p.arrow((14.0, 6.0), (14.0, 9.5), 2.8, 2.2, thin);
        }
        Icon::Shell => {
            p.rect((2.5, 3.0), (17.5, 17.0), main);
            p.fill_rect((5.0, 3.0), (15.0, 14.5), tint);
            p.path(&[(5.0, 3.0), (5.0, 14.5), (15.0, 14.5), (15.0, 3.0)], thin);
        }
        Icon::Draft => {
            p.path(&[(2.5, 17.0), (17.5, 17.0)], main);
            p.poly(
                &[(5.0, 17.0), (8.0, 4.0), (12.0, 4.0), (15.0, 17.0)],
                tint,
                main,
            );
            p.dashed((8.0, 4.0), (8.0, 17.0), hair, 1.4, 1.0);
        }
        Icon::OffsetFace => {
            p.rect((3.0, 6.0), (12.0, 17.0), soft);
            p.poly(
                &[(3.0, 2.5), (17.0, 2.5), (17.0, 6.0), (3.0, 6.0)],
                tint,
                main,
            );
            p.arrow((15.0, 13.0), (15.0, 7.5), 3.0, 2.4, thin);
        }
        Icon::ReplaceFace => {
            p.rect((3.0, 8.0), (17.0, 17.0), soft);
            let s = p.bezier((2.0, 6.0), (7.0, 1.0), (13.0, 9.0), (18.0, 4.0));
            p.curve(&s, main);
            p.arrow((10.0, 8.0), (10.0, 5.0), 2.6, 2.2, thin);
        }
        Icon::SplitFace => {
            p.poly(
                &[(2.5, 10.0), (10.0, 5.0), (17.5, 10.0), (10.0, 15.0)],
                tint,
                main,
            );
            p.line((6.0, 7.5), (13.5, 12.5), bold);
        }
        Icon::SplitBody => {
            p.poly(
                &[(2.5, 4.0), (8.5, 4.0), (8.5, 16.0), (2.5, 16.0)],
                tint,
                main,
            );
            p.poly(
                &[(11.5, 4.0), (17.5, 4.0), (17.5, 16.0), (11.5, 16.0)],
                tint,
                main,
            );
            p.dashed((10.0, 1.5), (10.0, 18.5), thin, 1.8, 1.2);
        }
        Icon::SilhouetteSplit => {
            p.disc((10.0, 10.0), 7.0, tint);
            p.circle((10.0, 10.0), 7.0, main);
            p.line((2.5, 10.0), (17.5, 10.0), bold);
            p.arrow((10.0, 1.5), (10.0, 4.0), 2.6, 2.0, thin);
        }
        Icon::Align => {
            p.rect((2.5, 9.0), (8.5, 15.0), soft);
            p.rect((11.5, 3.0), (17.5, 15.0), main);
            p.line((2.0, 15.0), (18.0, 15.0), thin);
            p.arrow((5.5, 7.5), (5.5, 4.0), 2.6, 2.0, thin);
        }
        Icon::Delete => {
            p.line((4.0, 4.0), (16.0, 16.0), bold);
            p.line((16.0, 4.0), (4.0, 16.0), bold);
        }
        Icon::Material => {
            p.disc((10.0, 10.0), 7.5, tint);
            p.circle((10.0, 10.0), 7.5, main);
            p.disc((7.5, 7.5), 2.0, dim);
        }
        Icon::Appearance => {
            p.poly(
                &[(4.0, 16.0), (4.0, 9.0), (8.0, 9.0), (8.0, 16.0)],
                tint,
                thin,
            );
            p.poly(
                &[(5.0, 9.0), (7.0, 9.0), (8.5, 2.5), (10.5, 3.5)],
                dim,
                thin,
            );
            for (c, r) in [((13.5, 9.0), 2.5), ((15.0, 14.5), 2.0), ((11.0, 15.0), 1.6)] {
                p.circle(c, r, main);
            }
        }
        Icon::ComputeAll => {
            let a = p.arc_points((10.0, 10.0), 7.0, 7.0, 200.0, 500.0);
            p.curve(&a, main);
            if let Some(&last) = a.last() {
                let prev = a[a.len() - 4];
                p.head(last, unit(prev, last), 4.5, 3.2, ink);
            }
        }
        Icon::Joint => {
            p.rect((2.5, 10.0), (9.0, 17.0), main);
            p.rect((11.0, 3.0), (17.5, 10.0), main);
            p.disc((10.0, 10.0), 2.4, ink);
        }
        Icon::Axis => {
            p.dashed((3.0, 17.0), (17.0, 3.0), main, 3.0, 1.6);
            p.disc((10.0, 10.0), 1.8, ink);
        }
        Icon::ConstructionPoint => {
            p.poly(
                &[(2.5, 13.0), (10.0, 9.5), (17.5, 13.0), (10.0, 16.5)],
                tint,
                hair,
            );
            p.circle((10.0, 8.0), 2.6, main);
            p.line((10.0, 2.0), (10.0, 5.0), thin);
            p.line((10.0, 11.0), (10.0, 13.0), thin);
        }
        Icon::PlaneAngle => {
            p.poly(
                &[(2.5, 15.0), (10.0, 12.0), (17.5, 15.0), (10.0, 17.5)],
                Color32::TRANSPARENT,
                soft,
            );
            p.poly(
                &[(4.0, 14.0), (8.0, 4.0), (16.0, 6.0), (12.0, 16.0)],
                tint,
                main,
            );
            p.arc((10.0, 15.0), 4.5, 200.0, 250.0, thin);
        }
        Icon::Midplane => {
            p.line((3.5, 4.5), (16.5, 4.5), soft);
            p.line((3.5, 15.5), (16.5, 15.5), soft);
            p.poly(
                &[(3.5, 10.0), (10.0, 8.0), (16.5, 10.0), (10.0, 12.0)],
                tint,
                main,
            );
        }
        Icon::PlaneTangent => {
            p.circle((10.0, 11.5), 5.5, soft);
            p.poly(
                &[(3.0, 5.0), (10.0, 3.0), (17.0, 5.0), (10.0, 7.0)],
                tint,
                main,
            );
        }
        Icon::PlanePoints => {
            p.poly(
                &[(3.0, 13.0), (8.0, 4.0), (17.0, 7.0), (12.0, 16.0)],
                tint,
                main,
            );
            for c in [(8.0, 4.0), (17.0, 7.0), (12.0, 16.0)] {
                p.disc(c, 1.7, ink);
            }
        }
        Icon::Ucs => {
            p.arrow((4.0, 16.0), (17.0, 16.0), 3.4, 2.4, main);
            p.arrow((4.0, 16.0), (4.0, 3.0), 3.4, 2.4, main);
            p.arrow((4.0, 16.0), (11.0, 9.0), 3.0, 2.2, thin);
        }
        Icon::SectionAnalysis => {
            p.poly(
                &[(3.0, 6.0), (11.0, 3.0), (11.0, 14.0), (3.0, 17.0)],
                tint,
                main,
            );
            p.poly(
                &[(11.0, 3.0), (17.0, 6.0), (17.0, 17.0), (11.0, 14.0)],
                Color32::TRANSPARENT,
                soft,
            );
            p.fill_rect((9.0, 5.0), (13.0, 15.0), dim);
        }
        Icon::Interference => {
            p.rect((2.5, 3.0), (12.0, 12.5), main);
            p.rect((8.0, 7.5), (17.5, 17.0), main);
            p.fill_rect((8.0, 7.5), (12.0, 12.5), ink);
        }
        Icon::CenterOfMass => {
            p.circle((10.0, 10.0), 7.0, main);
            p.poly(&[(10.0, 3.0), (10.0, 10.0), (3.0, 10.0)], ink, Stroke::NONE);
            p.poly(
                &[(10.0, 10.0), (17.0, 10.0), (10.0, 17.0)],
                ink,
                Stroke::NONE,
            );
        }
        Icon::CurvatureComb => {
            let c = p.bezier((2.5, 15.0), (6.0, 6.0), (14.0, 6.0), (17.5, 15.0));
            p.curve(&c, main);
            let tips = p.bezier((2.5, 12.0), (6.0, 1.5), (14.0, 1.5), (17.5, 12.0));
            for i in (0..c.len()).step_by(3) {
                p.line(c[i], tips[i], hair);
            }
            p.curve(&tips, thin);
        }
        Icon::CurvatureMap => {
            p.fill_rect((2.5, 3.0), (7.5, 17.0), dim);
            p.fill_rect((7.5, 3.0), (12.5, 17.0), tint);
            p.rect((2.5, 3.0), (17.5, 17.0), main);
            p.disc((14.5, 10.0), 2.0, ink);
        }
        Icon::Zebra => {
            p.circle((10.0, 10.0), 7.5, main);
            for (i, x) in [5.0f32, 9.0, 13.0].into_iter().enumerate() {
                let w = if i == 1 { bold } else { main };
                let s = p.bezier(
                    (x - 1.0, 3.5),
                    (x + 2.0, 8.0),
                    (x - 2.0, 12.0),
                    (x + 1.0, 16.5),
                );
                p.curve(&s, w);
            }
        }
        Icon::DraftAnalysis => {
            p.poly(
                &[(5.0, 17.0), (8.0, 4.0), (12.0, 4.0), (15.0, 17.0)],
                tint,
                main,
            );
            p.fill_rect((5.5, 13.0), (14.5, 17.0), dim);
            p.arrow((17.5, 14.0), (17.5, 2.5), 3.0, 2.2, thin);
        }
        Icon::EnvironmentMap => {
            p.disc((10.0, 10.0), 7.5, tint);
            p.circle((10.0, 10.0), 7.5, main);
            p.disc((7.5, 7.0), 2.4, ink);
            p.arc((10.0, 10.0), 5.0, 20.0, 110.0, thin);
        }
        Icon::Isocurve => {
            p.rect((2.5, 2.5), (17.5, 17.5), main);
            for x in [6.5, 10.0, 13.5] {
                let s = p.bezier((x, 2.5), (x + 2.0, 7.0), (x - 2.0, 12.0), (x, 17.5));
                p.curve(&s, hair);
            }
            p.line((2.5, 10.0), (17.5, 10.0), hair);
        }
        Icon::Accessibility => {
            p.poly(
                &[
                    (3.0, 17.0),
                    (3.0, 9.0),
                    (8.0, 9.0),
                    (8.0, 13.0),
                    (13.0, 13.0),
                    (13.0, 17.0),
                ],
                tint,
                main,
            );
            p.arrow((15.0, 2.5), (10.5, 10.5), 3.2, 2.4, thin);
        }
        Icon::MinRadius => {
            p.arc((10.0, 12.0), 6.0, 180.0, 360.0, main);
            p.arrow((10.0, 12.0), (14.2, 7.8), 3.0, 2.2, thin);
            p.disc((10.0, 12.0), 1.4, ink);
        }
        Icon::ComponentColors => {
            p.fill_rect((2.5, 2.5), (9.5, 9.5), ink);
            p.fill_rect((10.5, 2.5), (17.5, 9.5), dim);
            p.fill_rect((2.5, 10.5), (9.5, 17.5), tint);
            p.rect((10.5, 10.5), (17.5, 17.5), main);
        }
        Icon::Decal => {
            p.rect((2.5, 4.0), (17.5, 16.0), soft);
            p.poly(
                &[(5.0, 7.0), (13.0, 6.0), (14.0, 13.0), (6.0, 14.0)],
                tint,
                main,
            );
            p.disc((8.0, 9.5), 1.4, ink);
        }
        Icon::Canvas => {
            p.rect((2.5, 3.0), (17.5, 15.0), main);
            p.path(
                &[
                    (3.0, 14.0),
                    (8.0, 8.0),
                    (11.0, 11.0),
                    (13.5, 8.5),
                    (17.0, 14.0),
                ],
                thin,
            );
            p.line((6.0, 15.0), (4.0, 18.5), thin);
            p.line((14.0, 15.0), (16.0, 18.5), thin);
        }
        Icon::Ruled => {
            p.line((2.5, 15.0), (17.5, 15.0), main);
            for x in [4.0f32, 8.0, 12.0, 16.0] {
                p.line((x, 15.0), (x - 1.5, 6.0), thin);
            }
            p.line((2.5, 6.0), (14.5, 6.0), soft);
        }
        Icon::Patch => {
            let pts = [(3.0, 5.0), (16.0, 3.0), (17.0, 15.0), (4.0, 17.0)];
            p.poly(&pts, tint, Stroke::NONE);
            p.ring(&pts, main);
            p.line((3.5, 11.0), (16.5, 9.0), hair);
            p.line((9.5, 4.0), (10.5, 16.0), hair);
        }
        Icon::OffsetSurface => {
            let a = p.bezier((2.5, 14.0), (7.0, 9.0), (13.0, 17.0), (17.5, 12.0));
            let b = p.bezier((2.5, 7.0), (7.0, 2.0), (13.0, 10.0), (17.5, 5.0));
            p.curve(&a, soft);
            p.curve(&b, main);
            p.arrow((10.0, 13.0), (10.0, 7.5), 2.8, 2.2, thin);
        }
        Icon::FillSurface => {
            p.path(
                &[
                    (3.0, 15.0),
                    (3.0, 5.0),
                    (10.0, 3.0),
                    (17.0, 5.0),
                    (17.0, 15.0),
                ],
                main,
            );
            p.poly(
                &[
                    (3.0, 15.0),
                    (3.0, 5.0),
                    (10.0, 3.0),
                    (17.0, 5.0),
                    (17.0, 15.0),
                ],
                tint,
                Stroke::NONE,
            );
            p.dashed((3.0, 15.0), (17.0, 15.0), thin, 1.6, 1.2);
        }
        Icon::Stitch => {
            p.poly(
                &[(2.5, 4.0), (9.5, 4.0), (9.5, 16.0), (2.5, 16.0)],
                tint,
                main,
            );
            p.poly(
                &[(10.5, 4.0), (17.5, 4.0), (17.5, 16.0), (10.5, 16.0)],
                tint,
                main,
            );
            for y in [6.0, 10.0, 14.0] {
                p.line((8.0, y - 1.0), (12.0, y + 1.0), thin);
            }
        }
        Icon::Unstitch => {
            p.poly(
                &[(2.5, 4.0), (8.0, 4.0), (8.0, 16.0), (2.5, 16.0)],
                tint,
                main,
            );
            p.poly(
                &[(12.0, 4.0), (17.5, 4.0), (17.5, 16.0), (12.0, 16.0)],
                tint,
                main,
            );
            p.arrow((10.0, 10.0), (8.5, 10.0), 1.6, 1.6, thin);
            p.arrow((10.0, 10.0), (11.5, 10.0), 1.6, 1.6, thin);
        }
        Icon::ReverseNormal => {
            p.poly(
                &[(2.5, 11.0), (10.0, 8.0), (17.5, 11.0), (10.0, 14.0)],
                tint,
                main,
            );
            p.arrow((7.0, 11.0), (7.0, 2.5), 3.0, 2.2, soft);
            p.arrow((13.0, 8.0), (13.0, 17.5), 3.0, 2.2, main);
        }
        Icon::Untrim => {
            p.rect((2.5, 3.0), (17.5, 17.0), soft);
            p.poly(
                &[
                    (2.5, 3.0),
                    (11.0, 3.0),
                    (11.0, 9.0),
                    (17.5, 9.0),
                    (17.5, 17.0),
                    (2.5, 17.0),
                ],
                tint,
                main,
            );
            p.arrow((11.0, 9.0), (15.5, 4.5), 2.6, 2.0, thin);
        }
        // ----- UTILITIES -----
        Icon::ExportMesh => {
            // Insert Mesh's faceted gem and tray, with an arrow leaving.
            p.path(
                &[(2.5, 14.5), (2.5, 18.0), (17.5, 18.0), (17.5, 14.5)],
                thin,
            );
            let ring = [
                (7.5, 2.9),
                (12.2, 5.4),
                (10.7, 10.1),
                (4.3, 10.1),
                (2.8, 5.4),
            ];
            p.poly(&[ring[0], ring[1], (7.5, 6.5), ring[4]], tint, Stroke::NONE);
            p.ring(&ring, main);
            for v in ring {
                p.line((7.5, 6.5), v, hair);
            }
            p.disc((7.5, 6.5), 1.0, ink);
            p.arrow((15.2, 12.5), (15.2, 3.0), 3.2, 2.4, main);
        }
        Icon::Scripts => {
            p.path(&[(7.0, 5.0), (2.5, 10.0), (7.0, 15.0)], main);
            p.path(&[(13.0, 5.0), (17.5, 10.0), (13.0, 15.0)], main);
            p.line((11.5, 3.5), (8.5, 16.5), thin);
        }
        Icon::Agent => {
            p.rect((3.0, 6.0), (17.0, 16.0), main);
            p.disc((7.5, 11.0), 1.5, ink);
            p.disc((12.5, 11.0), 1.5, ink);
            p.line((10.0, 2.5), (10.0, 6.0), thin);
            p.disc((10.0, 2.5), 1.2, ink);
        }
        Icon::Compare => {
            p.rect((2.5, 3.0), (9.0, 17.0), main);
            p.rect((11.0, 3.0), (17.5, 17.0), soft);
            p.line((10.0, 1.5), (10.0, 18.5), thin);
        }
        Icon::Validate => {
            p.circle((10.0, 10.0), 7.5, main);
            p.path(&[(6.0, 10.5), (9.0, 13.5), (14.5, 6.5)], bold);
        }
        Icon::Preferences => {
            p.circle((10.0, 10.0), 3.0, main);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                let (s, c) = a.sin_cos();
                p.curve(
                    &[
                        (10.0 + 4.6 * c, 10.0 + 4.6 * s),
                        (10.0 + 6.8 * c, 10.0 + 6.8 * s),
                    ],
                    bold,
                );
            }
        }
        // ----- SELECT -----
        Icon::SelectWindow => {
            p.dashed((2.5, 3.0), (17.5, 3.0), thin, 1.6, 1.2);
            p.dashed((2.5, 15.0), (17.5, 15.0), thin, 1.6, 1.2);
            p.dashed((2.5, 3.0), (2.5, 15.0), thin, 1.6, 1.2);
            p.dashed((17.5, 3.0), (17.5, 15.0), thin, 1.6, 1.2);
            p.tri((10.0, 8.0), (10.0, 18.5), (14.5, 14.5), ink);
        }
        Icon::SelectionFilter => {
            p.poly(
                &[
                    (2.5, 3.0),
                    (17.5, 3.0),
                    (11.5, 10.5),
                    (11.5, 17.0),
                    (8.5, 15.5),
                    (8.5, 10.5),
                ],
                tint,
                main,
            );
        }
        Icon::InvertSelection => {
            p.rect((2.5, 2.5), (17.5, 17.5), thin);
            p.fill_rect((2.5, 2.5), (10.0, 10.0), ink);
            p.fill_rect((10.0, 10.0), (17.5, 17.5), ink);
        }
        // ----- FORM -----
        Icon::EditForm => {
            p.ring(&[(3.0, 13.0), (8.0, 6.0), (17.0, 8.0), (13.0, 16.0)], thin);
            p.disc((8.0, 6.0), 1.6, ink);
            p.arrow((8.0, 6.0), (8.0, 2.0), 2.6, 2.0, main);
            p.arrow((8.0, 6.0), (13.0, 6.0), 2.6, 2.0, main);
        }
        Icon::InsertEdge => {
            p.rect((2.5, 3.0), (17.5, 17.0), main);
            p.line((10.0, 3.0), (10.0, 17.0), bold);
        }
        Icon::Subdivide => {
            p.rect((2.5, 2.5), (17.5, 17.5), main);
            p.line((10.0, 2.5), (10.0, 17.5), thin);
            p.line((2.5, 10.0), (17.5, 10.0), thin);
        }
        Icon::InsertPoint => {
            p.line((2.5, 14.0), (17.5, 6.0), main);
            p.disc((10.0, 10.0), 2.2, ink);
        }
        Icon::MergeEdge => {
            p.line((3.0, 6.0), (17.0, 6.0), main);
            p.line((3.0, 14.0), (17.0, 14.0), main);
            p.arrow((10.0, 6.5), (10.0, 9.5), 2.2, 1.8, thin);
            p.arrow((10.0, 13.5), (10.0, 10.5), 2.2, 1.8, thin);
        }
        Icon::Bridge => {
            p.line((2.5, 4.0), (8.0, 4.0), main);
            p.line((12.0, 16.0), (17.5, 16.0), main);
            p.poly(
                &[(2.5, 4.0), (8.0, 4.0), (17.5, 16.0), (12.0, 16.0)],
                tint,
                Stroke::NONE,
            );
            p.line((5.0, 4.0), (15.0, 16.0), hair);
        }
        Icon::FillHole => {
            p.rect((2.5, 2.5), (17.5, 17.5), main);
            p.poly(
                &[(6.0, 6.0), (14.0, 6.0), (14.0, 14.0), (6.0, 14.0)],
                tint,
                thin,
            );
        }
        Icon::Crease => {
            p.path(&[(2.5, 15.0), (10.0, 4.0), (17.5, 15.0)], bold);
            p.disc((10.0, 4.0), 1.6, ink);
        }
        Icon::Uncrease => {
            let s = p.bezier((2.5, 15.0), (7.0, 2.0), (13.0, 2.0), (17.5, 15.0));
            p.curve(&s, main);
        }
        Icon::BevelEdge => {
            p.path(
                &[
                    (2.5, 17.0),
                    (2.5, 9.0),
                    (6.0, 5.5),
                    (11.0, 5.5),
                    (11.0, 3.0),
                ],
                main,
            );
            p.line((6.0, 5.5), (2.5, 9.0), bold);
        }
        Icon::SlideEdge => {
            p.rect((2.5, 3.0), (17.5, 17.0), thin);
            p.line((8.0, 3.0), (8.0, 17.0), main);
            p.arrow((8.0, 10.0), (14.5, 10.0), 2.6, 2.0, thin);
        }
        Icon::Pull => {
            let s = p.bezier((2.5, 14.0), (7.0, 9.0), (13.0, 17.0), (17.5, 12.0));
            p.curve(&s, main);
            for x in [5.0f32, 10.0, 15.0] {
                p.arrow((x, 4.0), (x, 10.0), 2.4, 1.8, thin);
            }
        }
        Icon::Flatten => {
            p.line((2.5, 15.0), (17.5, 15.0), main);
            let s = p.bezier((2.5, 9.0), (7.0, 4.0), (13.0, 12.0), (17.5, 7.0));
            p.curve(&s, soft);
            p.arrow((10.0, 7.0), (10.0, 13.0), 2.4, 1.8, thin);
        }
        Icon::Match => {
            p.line((2.5, 16.0), (17.5, 16.0), main);
            p.path(&[(4.0, 4.0), (7.0, 9.0), (13.0, 10.0), (16.0, 14.0)], thin);
            p.disc((16.0, 14.0), 1.4, ink);
        }
        Icon::Interpolate => {
            let s = p.bezier((2.5, 14.0), (6.0, 2.0), (14.0, 18.0), (17.5, 6.0));
            p.curve(&s, main);
            for c in [(2.5, 14.0), (8.0, 8.5), (12.0, 11.5), (17.5, 6.0)] {
                p.disc(c, 1.5, ink);
            }
        }
        Icon::Freeze => {
            for a in [0.0f32, 60.0, 120.0] {
                let (s, c) = a.to_radians().sin_cos();
                p.line(
                    (10.0 - 7.5 * c, 10.0 - 7.5 * s),
                    (10.0 + 7.5 * c, 10.0 + 7.5 * s),
                    main,
                );
            }
        }
        Icon::MirrorInternal => {
            p.dashed((10.0, 1.5), (10.0, 18.5), thin, 2.2, 1.6);
            let a = p.bezier((10.0, 4.0), (3.0, 3.0), (3.0, 17.0), (10.0, 16.0));
            let b = p.bezier((10.0, 4.0), (17.0, 3.0), (17.0, 17.0), (10.0, 16.0));
            p.curve(&a, main);
            p.curve(&b, soft);
        }
        Icon::ClearSymmetry => {
            p.dashed((10.0, 2.5), (10.0, 17.5), soft, 2.2, 1.6);
            p.line((4.0, 4.0), (16.0, 16.0), main);
            p.line((16.0, 4.0), (4.0, 16.0), main);
        }
        Icon::DisplayMode => {
            p.rect((2.5, 2.5), (9.5, 9.5), thin);
            p.disc((14.0, 6.0), 3.5, dim);
            p.ring(&[(2.5, 11.0), (9.5, 11.0), (9.5, 17.5), (2.5, 17.5)], hair);
            p.circle((14.0, 14.0), 3.5, main);
        }
        Icon::RepairBody => {
            p.line((4.0, 16.0), (12.0, 8.0), bold);
            p.circle((14.0, 6.0), 3.5, main);
            p.fill_rect((12.5, 2.0), (15.5, 5.0), Color32::TRANSPARENT);
        }
        Icon::MakeUniform => {
            for x in [2.5f32, 7.5, 12.5, 17.5] {
                p.line((x, 2.5), (x, 17.5), thin);
            }
            for y in [2.5f32, 7.5, 12.5, 17.5] {
                p.line((2.5, y), (17.5, y), thin);
            }
        }
        Icon::Convert => {
            p.rect((2.5, 4.0), (8.5, 10.0), main);
            p.circle((14.5, 13.0), 3.5, main);
            p.arrow((6.0, 12.0), (10.5, 15.5), 2.6, 2.0, thin);
        }
        Icon::FinishForm => {
            p.path(&[(3.0, 10.5), (7.5, 15.0), (17.0, 4.5)], bold);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{self, Headless};
    use egui::{Align2, FontId};

    const BG: Color32 = Color32::from_rgb(36, 38, 42);
    const INK: Color32 = Color32::from_gray(200);
    /// Space around each icon inside its cell, in points.
    const PAD: f32 = 6.0;
    const COLS: usize = 10;

    /// One painted cell of a sheet.
    struct Cell {
        icon: Icon,
        /// Rectangle handed to `paint`.
        icon_rect: Rect,
        /// Rectangle owned by this icon; nothing else paints in it.
        cell: Rect,
    }

    /// Paints every icon at each of `sizes` (rows of `COLS` cells), with the
    /// variant name under the first row when `labels` is set.
    fn sheet(ppp: f32, sizes: &[f32], labels: bool) -> (headless::Image, Vec<Cell>) {
        let label_h = if labels { 12.0 } else { 0.0 };
        let rows_per_size = Icon::ALL.len().div_ceil(COLS);
        let widest = sizes.iter().cloned().fold(0.0, f32::max) + 2.0 * PAD;
        let height: f32 = sizes
            .iter()
            .map(|s| rows_per_size as f32 * (s + 2.0 * PAD + label_h))
            .sum();
        let size = vec2(COLS as f32 * widest.max(48.0), height);
        let mut cells = Vec::new();
        let img = Headless::new(size, ppp).with_background(BG).frame(|ui| {
            let painter = ui.painter().clone();
            let mut y = 0.0;
            for &s in sizes {
                let side = s + 2.0 * PAD;
                let col_w = widest.max(48.0);
                for (i, &icon) in Icon::ALL.iter().enumerate() {
                    let (row, col) = (i / COLS, i % COLS);
                    let cell = Rect::from_min_size(
                        pos2(col as f32 * col_w, y + row as f32 * (side + label_h)),
                        vec2(col_w, side),
                    );
                    let icon_rect = Rect::from_center_size(cell.center(), vec2(s, s));
                    paint(&painter, icon_rect, icon, INK);
                    if labels {
                        painter.text(
                            pos2(cell.center().x, cell.bottom() - 1.0),
                            Align2::CENTER_TOP,
                            format!("{icon:?}"),
                            FontId::proportional(8.0),
                            Color32::from_gray(120),
                        );
                    }
                    cells.push(Cell {
                        icon,
                        icon_rect,
                        cell,
                    });
                }
                y += rows_per_size as f32 * (side + label_h);
            }
        });
        (img, cells)
    }

    fn differs(img: &headless::Image, x: usize, y: usize) -> bool {
        let bg = BG.to_array();
        let p = img.pixel(x, y);
        (0..3).any(|i| p[i].abs_diff(bg[i]) > 2)
    }

    /// Every glyph paints without panicking, draws something, and stays
    /// inside its box (plus half a stroke) at common DPI scales and sizes.
    #[test]
    fn every_icon_paints_inside_its_box() {
        for ppp in [1.0, 1.25, 1.5, 2.0] {
            let (img, cells) = sheet(ppp, &[16.0, 20.0, 28.0], false);
            for c in &cells {
                let inner = c.icon_rect.expand(1.0);
                let (mut inside, mut outside) = (0usize, 0usize);
                let px = |v: f32| (v * ppp).floor() as usize;
                for y in px(c.cell.top())..px(c.cell.bottom()) {
                    for x in px(c.cell.left())..px(c.cell.right()) {
                        if !differs(&img, x, y) {
                            continue;
                        }
                        let centre = pos2((x as f32 + 0.5) / ppp, (y as f32 + 0.5) / ppp);
                        if inner.contains(centre) {
                            inside += 1;
                        } else {
                            outside += 1;
                        }
                    }
                }
                assert!(inside > 8, "{:?} @{ppp}: nothing painted", c.icon);
                assert_eq!(
                    outside,
                    0,
                    "{:?} @{ppp}: {outside} pixels outside the {}pt box",
                    c.icon,
                    c.icon_rect.width()
                );
            }
        }
    }

    /// Dumps contact sheets when `DEUTERIUMCAD_PREVIEW_DIR` is set.
    #[test]
    fn preview_icon_sheets() {
        let Some(dir) = headless::output_dir() else {
            return;
        };
        for (ppp, zoom) in [(1.0, 2), (1.25, 2), (1.5, 2), (2.0, 1)] {
            let (img, _) = sheet(ppp, &[20.0], true);
            img.save_png(&dir.join(format!("icons@{ppp}.png")), zoom);
        }
        let (img, _) = sheet(4.0, &[20.0], true);
        img.save_png(&dir.join("icons@4.png"), 1);
    }
}
