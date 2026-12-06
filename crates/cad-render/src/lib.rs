//! Rendering bodies on the CPU.
//!
//! The desktop application draws with the GPU; this crate draws the same
//! picture without one, for design thumbnails (saved inside design files
//! and shown by the Data Panel), for the MCP server running headless, and
//! for tests. It shades like the application (the same lighting terms and
//! colours), draws edges on top, and supersamples for smooth outlines.
//!
//! The view is orthographic and fitted to the bodies.

#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![allow(clippy::needless_range_loop)]

pub mod trace;

pub use trace::{
    Control, Material, TraceItem, TraceOptions, pass_schedule, path_trace, path_trace_progressive,
};

use cad_brep::tess::BodyMesh;
use cad_math::{Aabb3, Point3, Vec3};
use rayon::prelude::*;

/// Something to draw.
pub struct Item<'a> {
    /// Triangles (one or more face meshes).
    pub mesh: &'a BodyMesh,
    /// Linear RGB of the surface, 0..1.
    pub color: [f32; 3],
    /// Draw the edge polylines of the mesh.
    pub edges: bool,
    /// Per-vertex colours of the first face mesh (a deviation map), in
    /// place of `color`.
    pub vertex_colors: Option<&'a [[f32; 3]]>,
}

/// Colour of a deviation `d` on a ramp from green (0) through yellow
/// (`tol`) to red (`3·tol` and beyond); blue where `d` is unknown.
pub fn deviation_color(d: f64, tol: f64) -> [f32; 3] {
    if !d.is_finite() {
        return [0.3, 0.45, 0.9];
    }
    let t = (d / tol.max(1e-12)) as f32;
    if t <= 1.0 {
        [0.25 + 0.7 * t, 0.8, 0.3 - 0.1 * t]
    } else {
        let s = ((t - 1.0) / 2.0).min(1.0);
        [0.95, 0.8 * (1.0 - s) + 0.2 * s, 0.2]
    }
}

/// Where the camera looks from.
#[derive(Clone, Copy, Debug)]
pub struct View {
    /// From the eye towards the scene.
    pub forward: Vec3,
    /// Up on screen (projected to be perpendicular to `forward`).
    pub up: Vec3,
}

impl View {
    /// The home view: front, right and top visible (Z up).
    pub fn home() -> View {
        View {
            forward: Vec3::new(-1.0, 1.0, -0.8).normalize(),
            up: Vec3::Z,
        }
    }

    /// Looking along `forward` with Z up (or Y up when looking along Z).
    pub fn along(forward: Vec3) -> View {
        let f = forward.normalize();
        let up = if f.z.abs() > 0.99 { Vec3::Y } else { Vec3::Z };
        View { forward: f, up }
    }
}

/// Picture settings.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Size in pixels.
    pub width: usize,
    /// Size in pixels.
    pub height: usize,
    /// The view.
    pub view: View,
    /// Background at the top (fades darker towards the bottom, like the
    /// application); `None` for transparent.
    pub background: Option<[f32; 3]>,
    /// Edge colour.
    pub edge: [f32; 3],
    /// Samples per pixel along each axis (2 or 3 give smooth edges).
    pub supersample: usize,
    /// Empty border, as a fraction of the smaller side.
    pub margin: f64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            width: 800,
            height: 600,
            view: View::home(),
            background: Some([0.27, 0.30, 0.34]),
            edge: [0.07, 0.08, 0.10],
            supersample: 3,
            margin: 0.06,
        }
    }
}

/// The body colour of the application.
pub const BODY_COLOR: [f32; 3] = [0.72, 0.76, 0.80];

/// An RGBA image, 8 bits per channel, rows top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl Image {
    /// The pixel at (x, y).
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.width + x) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// PNG bytes.
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, self.width as u32, self.height as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().expect("PNG header");
            w.write_image_data(&self.rgba).expect("PNG data");
        }
        out
    }
}

/// Screen mapping: world point to (x, y) in supersampled pixels and depth
/// (larger is nearer).
struct Proj {
    right: Vec3,
    up: Vec3,
    fwd: Vec3,
    center: Point3,
    scale: f64,
    cx: f64,
    cy: f64,
}

impl Proj {
    fn of(p: Point3, s: &Proj) -> (f64, f64, f64) {
        let d = p - s.center;
        (
            s.cx + d.dot(s.right) * s.scale,
            s.cy - d.dot(s.up) * s.scale,
            -d.dot(s.fwd),
        )
    }
}

/// Draws `items`.
pub fn render(items: &[Item], opts: &Options) -> Image {
    let ss = opts.supersample.max(1);
    let (w, h) = (opts.width.max(1) * ss, opts.height.max(1) * ss);
    let fwd = opts.view.forward.normalize();
    let right = fwd.cross(opts.view.up).try_normalize().unwrap_or(Vec3::X);
    let up = right.cross(fwd);
    // Fit the bounding box.
    let mut bb = Aabb3::EMPTY;
    for it in items {
        bb.add_box(&it.mesh.bbox);
        for f in &it.mesh.faces {
            for p in &f.positions {
                bb.add_point(*p);
            }
        }
    }
    let center = if bb.is_empty() {
        Point3::ZERO
    } else {
        bb.center()
    };
    let (mut ext_x, mut ext_y) = (1e-9f64, 1e-9f64);
    if !bb.is_empty() {
        for i in 0..8 {
            let c = Point3::new(
                if i & 1 == 0 { bb.min.x } else { bb.max.x },
                if i & 2 == 0 { bb.min.y } else { bb.max.y },
                if i & 4 == 0 { bb.min.z } else { bb.max.z },
            );
            let d = c - center;
            ext_x = ext_x.max(d.dot(right).abs());
            ext_y = ext_y.max(d.dot(up).abs());
        }
    }
    let usable = 1.0 - 2.0 * opts.margin;
    let scale = (w as f64 * 0.5 * usable / ext_x).min(h as f64 * 0.5 * usable / ext_y);
    let proj = Proj {
        right,
        up,
        fwd,
        center,
        scale,
        cx: w as f64 * 0.5,
        cy: h as f64 * 0.5,
    };
    let light = (-fwd + up * 0.6 + right * 0.4).normalize();
    let view_dir = -fwd;
    let half = (light + view_dir).normalize();

    let mut depth = vec![f32::NEG_INFINITY; w * h];
    let mut color = vec![[0f32; 4]; w * h];
    // Triangles.
    for it in items {
        let flat = Vec3::new(it.color[0] as f64, it.color[1] as f64, it.color[2] as f64);
        for (fi, f) in it.mesh.faces.iter().enumerate() {
            let vc = if fi == 0 { it.vertex_colors } else { None };
            let colour = |i: usize| {
                vc.and_then(|c| c.get(i))
                    .map(|c| Vec3::new(c[0] as f64, c[1] as f64, c[2] as f64))
                    .unwrap_or(flat)
            };
            let pts: Vec<(f64, f64, f64)> =
                f.positions.iter().map(|p| Proj::of(*p, &proj)).collect();
            for t in f.indices.as_chunks::<3>().0 {
                let [a, b, c] = [t[0] as usize, t[1] as usize, t[2] as usize];
                let (pa, pb, pc) = (pts[a], pts[b], pts[c]);
                let area = (pb.0 - pa.0) * (pc.1 - pa.1) - (pb.1 - pa.1) * (pc.0 - pa.0);
                if area.abs() < 1e-12 {
                    continue;
                }
                let na = f.normals.get(a).copied().unwrap_or(Vec3::Z);
                let nb = f.normals.get(b).copied().unwrap_or(Vec3::Z);
                let nc = f.normals.get(c).copied().unwrap_or(Vec3::Z);
                let x0 = pa.0.min(pb.0).min(pc.0).floor().max(0.0) as usize;
                let x1 = (pa.0.max(pb.0).max(pc.0).ceil() as isize).min(w as isize - 1);
                let y0 = pa.1.min(pb.1).min(pc.1).floor().max(0.0) as usize;
                let y1 = (pa.1.max(pb.1).max(pc.1).ceil() as isize).min(h as isize - 1);
                if x1 < 0 || y1 < 0 {
                    continue;
                }
                for y in y0..=y1 as usize {
                    let py = y as f64 + 0.5;
                    for x in x0..=x1 as usize {
                        let px = x as f64 + 0.5;
                        let w0 = ((pb.0 - px) * (pc.1 - py) - (pb.1 - py) * (pc.0 - px)) / area;
                        let w1 = ((pc.0 - px) * (pa.1 - py) - (pc.1 - py) * (pa.0 - px)) / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                            continue;
                        }
                        let z = (w0 * pa.2 + w1 * pb.2 + w2 * pc.2) as f32;
                        let i = y * w + x;
                        if z <= depth[i] {
                            continue;
                        }
                        depth[i] = z;
                        let mut n = (na * w0 + nb * w1 + nc * w2)
                            .try_normalize()
                            .unwrap_or(Vec3::Z);
                        if n.dot(view_dir) < 0.0 {
                            n = -n;
                        }
                        let diff = n.dot(light).max(0.0);
                        let hemi = 0.5 + 0.5 * n.z;
                        let spec = n.dot(half).max(0.0).powf(48.0) * 0.18;
                        let base = colour(a) * w0 + colour(b) * w1 + colour(c) * w2;
                        let c = base * (0.28 + 0.22 * hemi + 0.55 * diff) + Vec3::splat(spec);
                        color[i] = [c.x as f32, c.y as f32, c.z as f32, 1.0];
                    }
                }
            }
        }
    }
    // Edges, slightly in front of the faces they bound.
    // In world units (depth is millimetres towards the eye).
    let bias = (ext_x.max(ext_y) * 2e-3) as f32;
    let ec = [opts.edge[0], opts.edge[1], opts.edge[2], 1.0];
    let thick = ss as isize / 2;
    for it in items.iter().filter(|it| it.edges) {
        for e in &it.mesh.edges {
            for seg in e.points.windows(2) {
                let (a, b) = (Proj::of(seg[0], &proj), Proj::of(seg[1], &proj));
                let len = ((b.0 - a.0).hypot(b.1 - a.1)).ceil().max(1.0) as usize;
                for k in 0..=len {
                    let t = k as f64 / len as f64;
                    let (x, y, z) = (
                        a.0 + (b.0 - a.0) * t,
                        a.1 + (b.1 - a.1) * t,
                        (a.2 + (b.2 - a.2) * t) as f32,
                    );
                    for dy in -thick..=thick {
                        for dx in -thick..=thick {
                            let (xi, yi) = (x as isize + dx, y as isize + dy);
                            if xi < 0 || yi < 0 || xi >= w as isize || yi >= h as isize {
                                continue;
                            }
                            let i = yi as usize * w + xi as usize;
                            if z + bias >= depth[i] {
                                color[i] = ec;
                            }
                        }
                    }
                }
            }
        }
    }
    // Resolve: background, then average the samples of each pixel.
    let (ow, oh) = (opts.width.max(1), opts.height.max(1));
    let rows: Vec<Vec<u8>> = (0..oh)
        .into_par_iter()
        .map(|oy| {
            let mut row = Vec::with_capacity(ow * 4);
            for ox in 0..ow {
                let mut acc = [0f32; 4];
                for sy in 0..ss {
                    for sx in 0..ss {
                        let (x, y) = (ox * ss + sx, oy * ss + sy);
                        let c = color[y * w + x];
                        let bgc = match opts.background {
                            Some(top) => {
                                let t = 1.0 - y as f32 / h as f32;
                                let k = 0.55 + 0.45 * t;
                                [top[0] * k, top[1] * k, top[2] * k, 1.0]
                            }
                            None => [0.0; 4],
                        };
                        let a = c[3];
                        for k in 0..4 {
                            acc[k] += c[k] * a + bgc[k] * (1.0 - a);
                        }
                    }
                }
                let n = (ss * ss) as f32;
                let alpha = acc[3] / n;
                for k in 0..3 {
                    // Linear-ish values straight to 8 bits, as the
                    // application's surface does.
                    let v = if opts.background.is_none() && alpha > 0.0 {
                        acc[k] / n / alpha
                    } else {
                        acc[k] / n
                    };
                    row.push((v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                }
                row.push((alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
            }
            row
        })
        .collect();
    Image {
        width: ow,
        height: oh,
        rgba: rows.concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cad_brep::tess::tessellate;
    use cad_geom::TessTol;
    use cad_math::Tolerance;

    #[test]
    fn a_box_fills_the_middle_and_leaves_the_corners_to_the_background() {
        let b = cad_brep::primitives::box_body(
            Point3::ZERO,
            Point3::new(10.0, 20.0, 5.0),
            1,
            Tolerance::default(),
        )
        .unwrap();
        let m = tessellate(&b, &TessTol::default());
        let img = render(
            &[Item {
                mesh: &m,
                color: BODY_COLOR,
                edges: true,
                vertex_colors: None,
            }],
            &Options {
                width: 120,
                height: 90,
                ..Options::default()
            },
        );
        let mid = img.pixel(60, 45);
        let corner = img.pixel(1, 1);
        assert!(mid[0] > 120, "body is lit: {mid:?}");
        assert!(corner[0] < 90, "background: {corner:?}");
        let png = img.to_png();
        assert_eq!(&png[1..4], b"PNG");
    }
}
