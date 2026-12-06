//! A CPU stand-in for the GPU viewport in the headless pictures.
//!
//! With [`draw_viewport`] on, every frame the application builds
//! (`CadApp::build_frame`) is captured on this thread together with the
//! meshes it uploads, and the viewport's paint callback is drawn by
//! [`paint`]: the shaded draws with a depth buffer and a head light, the
//! highlight tints over the nearest surface, the bodies' edges and the
//! frame's lines. No zebra, materials, transparency or MSAA: enough to see
//! what is where and in which colour.

use super::Canvas;
use crate::render::{FrameData, MeshUpload};
use cad_math::{DMat4, DVec3, DVec4};
use egui::Rect;
use std::cell::RefCell;
use std::collections::HashMap;

/// The meshes uploaded so far and the last frame.
#[derive(Default)]
struct Captured {
    meshes: HashMap<u64, MeshUpload>,
    frame: Option<FrameData>,
}

thread_local! {
    static CAPTURED: RefCell<Option<Captured>> = const { RefCell::new(None) };
}

/// Draws the 3D viewport in this thread's pictures from now on (the
/// meshes are captured as the application uploads them: call it before
/// the bodies are made).
pub fn draw_viewport() {
    CAPTURED.with(|c| *c.borrow_mut() = Some(Captured::default()));
}

/// Keeps a frame the application built (only while [`draw_viewport`] is
/// on).
pub fn capture(frame: &FrameData) {
    CAPTURED.with(|c| {
        let mut c = c.borrow_mut();
        let Some(c) = c.as_mut() else {
            return;
        };
        for u in &frame.uploads {
            c.meshes.insert(u.key, u.clone());
        }
        c.frame = Some(FrameData {
            uploads: Vec::new(),
            view_proj: frame.view_proj,
            eye: frame.eye,
            light: frame.light,
            forward: frame.forward,
            ortho: frame.ortho,
            background: frame.background,
            keep: Vec::new(),
            objects: frame.objects.clone(),
            draws: frame.draws.clone(),
            highlights: frame.highlights.clone(),
            edge_draws: frame.edge_draws.clone(),
            lines: frame.lines.clone(),
            wide_lines: frame.wide_lines.clone(),
            viewport_px: frame.viewport_px,
            shaded: frame.shaded,
            depth_faces: frame.depth_faces,
            hidden_edges: frame.hidden_edges,
            right: frame.right,
            up: frame.up,
            clip: frame.clip,
            ..Default::default()
        });
    });
}

/// A depth and colour buffer the size of the viewport.
struct Target {
    x0: i64,
    y0: i64,
    w: usize,
    h: usize,
    depth: Vec<f32>,
    color: Vec<Option<[f32; 3]>>,
}

/// A vertex on the screen: pixel position and depth.
type Screen = (f64, f64, f32);

/// A world point on a `w` × `h` target: pixel position and depth;
/// `None` behind the camera.
fn project(m: &DMat4, w: usize, h: usize, p: [f32; 3]) -> Option<Screen> {
    let c = *m * DVec4::new(p[0] as f64, p[1] as f64, p[2] as f64, 1.0);
    if c.w <= 1e-9 {
        return None;
    }
    let (x, y, z) = (c.x / c.w, c.y / c.w, c.z / c.w);
    Some((
        (x * 0.5 + 0.5) * w as f64,
        (1.0 - (y * 0.5 + 0.5)) * h as f64,
        z as f32,
    ))
}

/// Calls `f(index, depth)` for the pixels of a `w` × `h` target the
/// triangle covers.
fn triangle(w: usize, h: usize, s: [Screen; 3], mut f: impl FnMut(usize, f32)) {
    let edge =
        |a: Screen, b: Screen, c: (f64, f64)| (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let area = edge(s[0], s[1], (s[2].0, s[2].1));
    if area.abs() < 1e-12 {
        return;
    }
    let span = |f: fn(&Screen) -> f64, n: usize| {
        let lo = s.iter().map(f).fold(f64::MAX, f64::min).floor().max(0.0) as usize;
        let hi = (s.iter().map(f).fold(f64::MIN, f64::max).ceil().max(0.0) as usize).min(n);
        lo..hi
    };
    for y in span(|v| v.1, h) {
        for x in span(|v| v.0, w) {
            let c = (x as f64 + 0.5, y as f64 + 0.5);
            let w0 = edge(s[1], s[2], c) / area;
            let w1 = edge(s[2], s[0], c) / area;
            let w2 = edge(s[0], s[1], c) / area;
            if w0 < -1e-9 || w1 < -1e-9 || w2 < -1e-9 {
                continue;
            }
            let z = (w0 * s[0].2 as f64 + w1 * s[1].2 as f64 + w2 * s[2].2 as f64) as f32;
            f(y * w + x, z);
        }
    }
}

impl Target {
    /// A one-pixel line with a depth test (a little in front of faces).
    fn line(&mut self, a: Screen, b: Screen, color: [f32; 3], through: bool) {
        let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil() as usize).max(1);
        for i in 0..=n {
            let t = i as f64 / n as f64;
            let (x, y) = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            if x < 0.0 || y < 0.0 || x >= self.w as f64 || y >= self.h as f64 {
                continue;
            }
            let k = y as usize * self.w + x as usize;
            let z = a.2 + (b.2 - a.2) * t as f32;
            if through || z <= self.depth[k] + 2e-4 {
                self.color[k] = Some(color);
            }
        }
    }
}

/// Lambert shading from the frame's light, both sides lit.
fn shade(base: [f32; 4], n: DVec3, light: DVec3) -> [f32; 3] {
    let d = n.normalize_or_zero().dot(light).abs() as f32;
    let k = 0.35 + 0.65 * d;
    [base[0] * k, base[1] * k, base[2] * k]
}

/// Draws the captured frame into the canvas over `rect` (points).
pub(super) fn paint(canvas: &mut Canvas, rect: Rect, ppp: f32) {
    CAPTURED.with(|c| {
        let c = c.borrow();
        let Some(Captured {
            meshes,
            frame: Some(f),
        }) = c.as_ref()
        else {
            return;
        };
        let (w, h) = (f.viewport_px[0] as usize, f.viewport_px[1] as usize);
        if w == 0 || h == 0 {
            return;
        }
        let m = DMat4::from_cols_array_2d(&f.view_proj.map(|c| c.map(|x| x as f64)));
        let light = DVec3::new(f.light[0] as f64, f.light[1] as f64, f.light[2] as f64);
        let mut t = Target {
            x0: (rect.min.x * ppp).round() as i64,
            y0: (rect.min.y * ppp).round() as i64,
            w,
            h,
            depth: vec![f32::INFINITY; w * h],
            color: vec![None; w * h],
        };
        let screen = |mesh: &MeshUpload| -> Vec<Option<Screen>> {
            mesh.vertices
                .iter()
                .map(|v| project(&m, w, h, v.pos))
                .collect()
        };
        let triangles = |mesh: &MeshUpload, range: &Option<std::ops::Range<u32>>| {
            let r = range.clone().unwrap_or(0..mesh.indices.len() as u32);
            let (a, b) = (r.start as usize, (r.end as usize).min(mesh.indices.len()));
            mesh.indices[a.min(b)..b]
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| t.map(|i| i as usize))
                .collect::<Vec<_>>()
        };
        // Shaded faces.
        if f.shaded || f.depth_faces {
            for d in &f.draws {
                let Some(mesh) = meshes.get(&d.key) else {
                    continue;
                };
                let object = f
                    .objects
                    .get(d.object as usize)
                    .map_or([0.7; 4], |o| o.color);
                let s = screen(mesh);
                for tri in triangles(mesh, &d.range) {
                    let (Some(a), Some(b), Some(cc)) = (s[tri[0]], s[tri[1]], s[tri[2]]) else {
                        continue;
                    };
                    let v = tri.map(|i| &mesh.vertices[i]);
                    let n: DVec3 = v
                        .iter()
                        .map(|v| {
                            DVec3::new(v.normal[0] as f64, v.normal[1] as f64, v.normal[2] as f64)
                        })
                        .sum();
                    let base = if v[0].color[3] > 0.0 {
                        v[0].color
                    } else {
                        object
                    };
                    let col = shade(base, n, light);
                    let (depth, color) = (&mut t.depth, &mut t.color);
                    triangle(w, h, [a, b, cc], |k, z| {
                        if (0.0..=1.0).contains(&z) && z < depth[k] {
                            depth[k] = z;
                            color[k] = f.shaded.then_some(col);
                        }
                    });
                }
            }
        }
        // Tints over the nearest surface.
        for d in &f.highlights {
            let Some(mesh) = meshes.get(&d.key) else {
                continue;
            };
            let tint = f
                .objects
                .get(d.object as usize)
                .map_or([0.0; 4], |o| o.color);
            let s = screen(mesh);
            for tri in triangles(mesh, &d.range) {
                let (Some(a), Some(b), Some(cc)) = (s[tri[0]], s[tri[1]], s[tri[2]]) else {
                    continue;
                };
                let (depth, color) = (&t.depth, &mut t.color);
                triangle(w, h, [a, b, cc], |k, z| {
                    if z <= depth[k] + 1e-5
                        && let Some(c) = &mut color[k]
                    {
                        for i in 0..3 {
                            c[i] = c[i] * (1.0 - tint[3]) + tint[i] * tint[3];
                        }
                    }
                });
            }
        }
        // Edges and lines.
        for key in &f.edge_draws {
            let Some(mesh) = meshes.get(key) else {
                continue;
            };
            for pair in mesh.edges.as_chunks::<2>().0 {
                let (Some(a), Some(b)) = (
                    project(&m, w, h, pair[0].pos),
                    project(&m, w, h, pair[1].pos),
                ) else {
                    continue;
                };
                let c = pair[0].color;
                t.line(a, b, [c[0], c[1], c[2]], false);
            }
        }
        for pair in f.lines.as_chunks::<2>().0 {
            let (Some(a), Some(b)) = (
                project(&m, w, h, pair[0].pos),
                project(&m, w, h, pair[1].pos),
            ) else {
                continue;
            };
            let c = pair[0].color;
            if c[3] > 0.25 {
                t.line(a, b, [c[0], c[1], c[2]], false);
            }
        }
        for v in &f.wide_lines {
            let (Some(a), Some(b)) = (project(&m, w, h, v.a), project(&m, w, h, v.b)) else {
                continue;
            };
            t.line(
                a,
                b,
                [v.color[0], v.color[1], v.color[2]],
                v.params[3] > 1.5,
            );
        }
        // Into the canvas.
        for y in 0..h {
            for x in 0..w {
                let Some(c) = t.color[y * w + x] else {
                    continue;
                };
                let (cx, cy) = (t.x0 + x as i64, t.y0 + y as i64);
                if cx < 0 || cy < 0 || cx as usize >= canvas.width || cy as usize >= canvas.height {
                    continue;
                }
                canvas.px[cy as usize * canvas.width + cx as usize] = [c[0], c[1], c[2], 1.0];
            }
        }
    });
}
