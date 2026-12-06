//! Procedural surface textures as real geometry: a closed mesh is remeshed
//! with short uniform edges and its vertices are pushed along their normals
//! by a pattern — knurling, ribs, hexagonal cells, Voronoi cells or noise
//! (displacement mapping). Patterns that live in a plane are
//! evaluated triplanar (blended by the normal), so they wrap round any
//! shape; Voronoi and noise are evaluated in space. A mask limits the
//! texture to some faces, fading out towards the others.

use crate::Mesh;
use crate::bvh::{Bvh, closest_on_triangle};
use crate::curvature::vertex_normals;
use crate::remesh::{RemeshOptions, remesh};
use crate::topology::MeshTopology;
use cad_math::Vec3;
use rayon::prelude::*;

/// A texture pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexturePattern {
    /// Diamond knurling (pyramids between crossing grooves).
    Knurl,
    /// Parallel ribs.
    Ribs,
    /// Hexagonal cells separated by grooves.
    Hex,
    /// Voronoi cells separated by grooves.
    Voronoi,
    /// Fractal value noise.
    Noise,
}

impl TexturePattern {
    /// By name.
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "knurl" | "knurling" | "diamond" => TexturePattern::Knurl,
            "ribs" | "ribbed" | "lines" => TexturePattern::Ribs,
            "hex" | "hexagon" | "honeycomb" => TexturePattern::Hex,
            "voronoi" | "cells" => TexturePattern::Voronoi,
            "noise" | "stipple" | "leather" => TexturePattern::Noise,
            _ => return None,
        })
    }
}

/// Texture settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextureOptions {
    /// Pattern.
    pub pattern: TexturePattern,
    /// Period of the pattern, mm.
    pub period: f64,
    /// Height of the relief, mm (negative: carved in).
    pub depth: f64,
    /// Edge length of the remeshed surface (about a sixth of the period).
    pub edge: f64,
    /// Seed of Voronoi and noise.
    pub seed: u32,
}

fn hash(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

fn hash3(i: i64, j: i64, k: i64, seed: u32) -> u32 {
    hash(
        (i as u32).wrapping_mul(73_856_093)
            ^ (j as u32).wrapping_mul(19_349_663)
            ^ (k as u32).wrapping_mul(83_492_791)
            ^ seed.wrapping_mul(2_654_435_761),
    )
}

fn unit(h: u32) -> f64 {
    (h & 0xff_ffff) as f64 / 16_777_216.0
}

/// Triangle wave in 0..1 with period 1: 1 at integers, 0 halfway.
fn tri(s: f64) -> f64 {
    let f = s - s.floor();
    (2.0 * (f - 0.5)).abs()
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A planar pattern in 0..1 (1 raised) at `(u, v)` in periods.
fn planar(pattern: TexturePattern, u: f64, v: f64) -> f64 {
    match pattern {
        TexturePattern::Knurl => tri(u + v).min(tri(u - v)),
        TexturePattern::Ribs => tri(u),
        TexturePattern::Hex => {
            // Distance to the nearest edge of a hexagonal tiling.
            let s3 = 3f64.sqrt();
            let (q, r) = (u * 2.0 / 3.0, (-u / 3.0 + s3 / 3.0 * v));
            let (x, z) = (q, r);
            let y = -x - z;
            let (mut rx, mut ry, mut rz) = (x.round(), y.round(), z.round());
            let (dx, dy, dz) = ((rx - x).abs(), (ry - y).abs(), (rz - z).abs());
            if dx > dy && dx > dz {
                rx = -ry - rz;
            } else if dy > dz {
                ry = -rx - rz;
            } else {
                rz = -rx - ry;
            }
            let _ = ry;
            // Back to the plane: offset from the cell centre.
            let cu = rx * 1.5;
            let cv = s3 * (rz + rx / 2.0);
            let (du, dv) = (u - cu, v - cv);
            // Hexagon "radius" along the three edge normals.
            let n = [(1.0, 0.0), (0.5, s3 / 2.0), (-0.5, s3 / 2.0)];
            let d = n
                .iter()
                .map(|(a, b): &(f64, f64)| (du * a + dv * b).abs())
                .fold(0.0, f64::max);
            smooth((s3 / 2.0 - d) / 0.18)
        }
        TexturePattern::Voronoi | TexturePattern::Noise => 0.0,
    }
}

/// A spatial pattern in 0..1 at `p` (in periods).
fn spatial(pattern: TexturePattern, p: Vec3, seed: u32) -> f64 {
    match pattern {
        TexturePattern::Voronoi => {
            let c = p.floor();
            let (mut d1, mut d2) = (f64::INFINITY, f64::INFINITY);
            for k in -1..=1 {
                for j in -1..=1 {
                    for i in -1..=1 {
                        let (a, b, cc) = (c.x as i64 + i, c.y as i64 + j, c.z as i64 + k);
                        let h = hash3(a, b, cc, seed);
                        let q = Vec3::new(
                            a as f64 + unit(h),
                            b as f64 + unit(hash(h)),
                            cc as f64 + unit(hash(hash(h))),
                        );
                        let d = q.distance(p);
                        if d < d1 {
                            d2 = d1;
                            d1 = d;
                        } else if d < d2 {
                            d2 = d;
                        }
                    }
                }
            }
            smooth((d2 - d1) / 0.15)
        }
        TexturePattern::Noise => {
            let mut sum = 0.0;
            let mut amp = 0.5;
            let mut q = p;
            for o in 0..4 {
                sum += amp * value_noise(q, seed.wrapping_add(o));
                amp *= 0.5;
                q *= 2.0;
            }
            (sum / 0.9375).clamp(0.0, 1.0)
        }
        _ => 0.0,
    }
}

fn value_noise(p: Vec3, seed: u32) -> f64 {
    let c = p.floor();
    let f = p - c;
    let w = Vec3::new(smooth(f.x), smooth(f.y), smooth(f.z));
    let v =
        |i: i64, j: i64, k: i64| unit(hash3(c.x as i64 + i, c.y as i64 + j, c.z as i64 + k, seed));
    let lerp = |a: f64, b: f64, t: f64| a + (b - a) * t;
    let x00 = lerp(v(0, 0, 0), v(1, 0, 0), w.x);
    let x10 = lerp(v(0, 1, 0), v(1, 1, 0), w.x);
    let x01 = lerp(v(0, 0, 1), v(1, 0, 1), w.x);
    let x11 = lerp(v(0, 1, 1), v(1, 1, 1), w.x);
    lerp(lerp(x00, x10, w.y), lerp(x01, x11, w.y), w.z)
}

/// The pattern's value (0..1) at a point with normal `n`.
pub fn pattern_value(o: &TextureOptions, p: Vec3, n: Vec3) -> f64 {
    let q = p / o.period;
    match o.pattern {
        TexturePattern::Voronoi | TexturePattern::Noise => spatial(o.pattern, q, o.seed),
        pat => {
            // Triplanar: the planes facing the normal most weigh most.
            let w = Vec3::new(n.x.abs().powi(4), n.y.abs().powi(4), n.z.abs().powi(4));
            let total = (w.x + w.y + w.z).max(1e-12);
            (w.x * planar(pat, q.y, q.z)
                + w.y * planar(pat, q.z, q.x)
                + w.z * planar(pat, q.x, q.y))
                / total
        }
    }
}

/// Faces a texture may cover: triangles of the textured faces and of the
/// others.
pub struct TextureMask<'a> {
    /// Triangles of the textured faces.
    pub textured: &'a [[Vec3; 3]],
    /// Triangles of every other face.
    pub others: &'a [[Vec3; 3]],
}

fn tree(tris: &[[Vec3; 3]]) -> Bvh {
    let boxes: Vec<(Vec3, Vec3)> = tris
        .iter()
        .map(|t| (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2])))
        .collect();
    Bvh::new(&boxes)
}

fn distance(tree: &Bvh, tris: &[[Vec3; 3]], p: Vec3) -> f64 {
    tree.closest(p, |i| {
        let t = tris[i as usize];
        let (q, _) = closest_on_triangle(p, t[0], t[1], t[2]);
        (q.distance_squared(p), ())
    })
    .map_or(f64::INFINITY, |(_, d2, _)| d2.sqrt())
}

/// Textures a closed mesh (welded, consistently oriented).
pub fn texture(mesh: &Mesh, mask: Option<TextureMask>, o: &TextureOptions) -> Mesh {
    let topo = MeshTopology::new(mesh);
    let fine = remesh(mesh, &topo, &RemeshOptions::uniform(o.edge.max(1e-3)));
    let ftopo = MeshTopology::new(&fine);
    let normals = vertex_normals(&fine, &ftopo);
    let fade = o.period * 0.5;
    let trees = mask.as_ref().map(|m| (tree(m.textured), tree(m.others)));
    let positions: Vec<[f32; 3]> = (0..fine.positions.len())
        .into_par_iter()
        .map(|i| {
            let p = fine.point(i as u32);
            let n = normals[i];
            let w = match (&mask, &trees) {
                (Some(m), Some((ts, os))) => {
                    let dt = distance(ts, m.textured, p);
                    let dot = distance(os, m.others, p);
                    if dt > dot { 0.0 } else { smooth(dot / fade) }
                }
                _ => 1.0,
            };
            let q = p + n * (o.depth * w * pattern_value(o, p, n));
            [q.x as f32, q.y as f32, q.z as f32]
        })
        .collect();
    Mesh::new(positions, fine.triangles.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_varies_within_zero_and_one() {
        for pattern in [
            TexturePattern::Knurl,
            TexturePattern::Ribs,
            TexturePattern::Hex,
            TexturePattern::Voronoi,
            TexturePattern::Noise,
        ] {
            let o = TextureOptions {
                pattern,
                period: 2.0,
                depth: 1.0,
                edge: 0.3,
                seed: 7,
            };
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            for i in 0..40 {
                for j in 0..40 {
                    let p = Vec3::new(i as f64 * 0.17, j as f64 * 0.13, 0.31);
                    let v = pattern_value(&o, p, Vec3::Z);
                    assert!((0.0..=1.0).contains(&v), "{pattern:?} {v}");
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
            assert!(hi - lo > 0.5, "{pattern:?} spans {lo}..{hi}");
        }
        assert_eq!(
            TexturePattern::parse("Honeycomb"),
            Some(TexturePattern::Hex)
        );
    }
}
