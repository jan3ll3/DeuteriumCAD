struct Globals {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
    forward: vec4<f32>,
    misc: vec4<f32>,
    // Screen right and up in the world, for zebra stripes.
    right: vec4<f32>,
    up: vec4<f32>,
    // Section plane: points with dot(xyz, p) > w are cut away; xyz is zero
    // without a section.
    clip: vec4<f32>,
    // Viewport size in pixels (xy), for the widths of thick lines.
    viewport: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;

struct Object {
    color: vec4<f32>,
    // x: rim highlight; y: zebra stripes (0: off); z: horizontal; w: locked.
    params: vec4<f32>,
    // x: zebra opacity; y: environment map (chrome); z: metallic;
    // w: roughness (0: the plain CAD shading, no material).
    extra: vec4<f32>,
};
@group(1) @binding(0) var<uniform> obj: Object;

struct MeshIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

struct MeshOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

@vertex
fn vs_mesh(in: MeshIn) -> MeshOut {
    var out: MeshOut;
    out.clip = g.view_proj * vec4<f32>(in.pos, 1.0);
    out.world = in.pos;
    out.normal = in.normal;
    out.color = in.color;
    return out;
}

fn cut_away(p: vec3<f32>) -> bool {
    return dot(g.clip.xyz, g.clip.xyz) > 0.25 && dot(g.clip.xyz, p) > g.clip.w;
}

// The chrome look of Environment Map: a sky above the horizon, a ground
// below it.
fn environment(r: vec3<f32>) -> vec3<f32> {
    let h = r.z;
    if (h >= 0.0) {
        return mix(vec3<f32>(0.85, 0.88, 0.92), vec3<f32>(0.35, 0.55, 0.85), pow(h, 0.6));
    }
    return mix(vec3<f32>(0.32, 0.28, 0.24), vec3<f32>(0.12, 0.11, 0.1), pow(-h, 0.5));
}

// Physically based shading of a material appearance: GGX microfacets
// with Smith geometry and Schlick Fresnel under the key light, plus the
// sky/ground environment blurred by roughness for reflections.
fn shade_material(base: vec3<f32>, n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, metal: f32, roughness: f32) -> vec3<f32> {
    let rough = clamp(roughness, 0.04, 1.0);
    let h = normalize(l + v);
    let nl = max(dot(n, l), 0.0);
    let nv = max(dot(n, v), 1e-4);
    let nh = max(dot(n, h), 0.0);
    let vh = max(dot(v, h), 0.0);
    let f0 = mix(vec3<f32>(0.04), base, metal);
    let a = rough * rough;
    let a2 = a * a;
    let dd = nh * nh * (a2 - 1.0) + 1.0;
    let d = a2 / (3.14159265 * dd * dd);
    let k = (rough + 1.0) * (rough + 1.0) / 8.0;
    let g = (nv / (nv * (1.0 - k) + k)) * (nl / (nl * (1.0 - k) + k));
    let f = f0 + (vec3<f32>(1.0) - f0) * pow(1.0 - vh, 5.0);
    let spec = d * g * f / (4.0 * nv * nl + 1e-4);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metal);
    let direct = (kd * base / 3.14159265 + spec) * nl * 2.6;
    // Ambient: hemisphere light for the diffuse part, the environment for
    // the specular part (rougher: closer to its average).
    let hemi = 0.5 + 0.5 * n.z;
    let r = reflect(-v, n);
    let env = mix(environment(r), vec3<f32>(0.55, 0.58, 0.62), rough);
    let fr = f0 + (max(vec3<f32>(1.0 - rough), f0) - f0) * pow(1.0 - nv, 5.0);
    let ambient = kd * base * (0.30 + 0.25 * hemi) + env * fr * (1.0 - 0.5 * rough);
    return direct + ambient;
}

@fragment
fn fs_mesh(in: MeshOut) -> @location(0) vec4<f32> {
    if (cut_away(in.world)) {
        discard;
    }
    var n = normalize(in.normal);
    let v = normalize(g.eye.xyz - in.world);
    if (dot(n, v) < 0.0) {
        n = -n;
    }
    let l = normalize(g.light.xyz);
    let diff = max(dot(n, l), 0.0);
    let hemi = 0.5 + 0.5 * n.z;
    let h = normalize(l + v);
    let spec = pow(max(dot(n, h), 0.0), 48.0) * 0.18;
    let base = mix(obj.color.rgb, in.color.rgb, in.color.a);
    var c = base * (0.28 + 0.22 * hemi + 0.55 * diff) + vec3<f32>(spec);
    let r = reflect(-v, n);
    if (obj.extra.w > 0.0) {
        c = shade_material(base, n, v, l, obj.extra.z, obj.extra.w);
    }
    if (obj.extra.y > 0.5) {
        c = environment(r) * (0.75 + 0.25 * diff) + vec3<f32>(spec * 2.0);
    }
    if (obj.params.y > 0.5) {
        // Zebra: stripes from the reflected view ray (or, locked, from the
        // normal against fixed world axes).
        var dir = r;
        var axis = select(g.right.xyz, g.up.xyz, obj.params.z > 0.5);
        if (obj.params.w > 0.5) {
            dir = n;
            axis = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), obj.params.z > 0.5);
        }
        let t = asin(clamp(dot(dir, axis), -1.0, 1.0)) / 3.14159265 + 0.5;
        let stripe = step(0.5, fract(t * obj.params.y));
        let z = vec3<f32>(0.08 + 0.87 * stripe) * (0.7 + 0.3 * diff);
        c = mix(c, z, obj.extra.x);
    }
    // Rim highlight for selected / hovered objects.
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.0) * obj.params.x;
    c = c + vec3<f32>(0.25, 0.45, 0.9) * rim;
    return vec4<f32>(c, obj.color.a);
}

// Hover and selection tints, laid over the shaded faces (`highlights`): the
// highlight colour lit enough for the form to read through it, blended by
// its alpha, with a rim of strength params.x.
@fragment
fn fs_highlight(in: MeshOut) -> @location(0) vec4<f32> {
    if (cut_away(in.world)) {
        discard;
    }
    var n = normalize(in.normal);
    let v = normalize(g.eye.xyz - in.world);
    if (dot(n, v) < 0.0) {
        n = -n;
    }
    let l = normalize(g.light.xyz);
    let diff = max(dot(n, l), 0.0);
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.0) * obj.params.x;
    let c = obj.color.rgb * (0.62 + 0.38 * diff) + vec3<f32>(0.25, 0.45, 0.9) * rim;
    return vec4<f32>(c, obj.color.a);
}

struct LineIn {
    @location(0) pos: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) cut: f32,
};

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) world: vec3<f32>,
    @location(2) cut: f32,
};

// Pulls a point of a line towards the viewer by a small fraction of its
// depth so lines win against coplanar faces but stay hidden behind faces
// that are clearly in front of them. A constant clip-space offset would let
// the grid show through bodies far from the camera.
fn pulled(pos: vec3<f32>) -> vec3<f32> {
    let to_eye = g.eye.xyz - pos;
    let depth = max(dot(pos - g.eye.xyz, g.forward.xyz), 1e-6);
    var dir = -g.forward.xyz;
    if (g.misc.w < 0.5) {
        // Perspective: move along the view ray so the projection is unchanged.
        dir = to_eye / max(length(to_eye), 1e-6);
    }
    return pos + dir * (depth * 0.0015);
}

@vertex
fn vs_line(in: LineIn) -> LineOut {
    var out: LineOut;
    out.clip = g.view_proj * vec4<f32>(pulled(in.pos), 1.0);
    out.color = in.color;
    out.world = in.pos;
    out.cut = in.cut;
    return out;
}

struct WideIn {
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) color: vec4<f32>,
    // x: 0 at a, 1 at b; y: side (-1 or 1); z: width in pixels; w: 1 when a
    // section plane cuts it; 2 also draws the highlight through faces.
    @location(3) params: vec4<f32>,
};

// A corner of the quad of a thick line segment: the segment projected, then
// widened across its screen direction by half the width on each side and
// lengthened by as much past each end, so that consecutive segments of a
// polyline overlap at their joints instead of leaving notches.
@vertex
fn vs_wide(in: WideIn) -> LineOut {
    var out: LineOut;
    out.color = in.color;
    out.cut = in.params.w;
    let at_b = in.params.x > 0.5;
    out.world = select(in.a, in.b, at_b);
    var ca = g.view_proj * vec4<f32>(pulled(in.a), 1.0);
    var cb = g.view_proj * vec4<f32>(pulled(in.b), 1.0);
    // Both ends behind the eye: nothing to draw (outside the depth range).
    let near = 1e-4;
    if (ca.w < near && cb.w < near) {
        out.clip = vec4<f32>(0.0, 0.0, 2.0, 1.0);
        return out;
    }
    // A segment through the eye plane is cut there, so both ends have a
    // place on the screen.
    if (ca.w < near) {
        ca = ca + (cb - ca) * ((near - ca.w) / (cb.w - ca.w));
    }
    if (cb.w < near) {
        cb = cb + (ca - cb) * ((near - cb.w) / (ca.w - cb.w));
    }
    let half_size = max(g.viewport.xy * 0.5, vec2<f32>(1.0, 1.0));
    let sa = ca.xy / ca.w * half_size;
    let sb = cb.xy / cb.w * half_size;
    var d = vec2<f32>(1.0, 0.0);
    let len = length(sb - sa);
    if (len > 1e-6) {
        d = (sb - sa) / len;
    }
    let across = vec2<f32>(-d.y, d.x);
    let along = select(-1.0, 1.0, at_b);
    let off = (across * in.params.y + d * along) * (in.params.z * 0.5);
    let c = select(ca, cb, at_b);
    let depth = select(c.z, 0.0, in.params.w > 1.5);
    out.clip = vec4<f32>(c.xy + off / half_size * c.w, depth, c.w);
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    if (in.cut > 0.5 && cut_away(in.world)) {
        discard;
    }
    return in.color;
}

// Hidden edges (Shaded / Wireframe with Hidden Edges): drawn where faces
// are in front of them, faint.
@fragment
fn fs_line_hidden(in: LineOut) -> @location(0) vec4<f32> {
    if (in.cut > 0.5 && cut_away(in.world)) {
        discard;
    }
    return vec4<f32>(mix(in.color.rgb, vec3<f32>(0.75, 0.77, 0.8), 0.5), in.color.a * 0.35);
}

struct BgOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_bg(@builtin(vertex_index) i: u32) -> BgOut {
    var out: BgOut;
    let x = f32(i32(i & 1u) * 4 - 1);
    let y = f32(i32(i >> 1u) * 4 - 1);
    out.clip = vec4<f32>(x, y, 0.9999, 1.0);
    out.uv = vec2<f32>(x, y) * 0.5 + 0.5;
    return out;
}

@fragment
fn fs_bg(in: BgOut) -> @location(0) vec4<f32> {
    let top = vec3<f32>(g.misc.x, g.misc.y, g.misc.z);
    let bottom = top * 0.55;
    let c = mix(bottom, top, in.uv.y);
    return vec4<f32>(c, 1.0);
}

// ----- Images (Canvas, Decal) -----

@group(2) @binding(0) var img_tex: texture_2d<f32>;
@group(2) @binding(1) var img_samp: sampler;

struct ImageIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    // x: opacity; y: 1 when lit.
    @location(3) params: vec2<f32>,
};

struct ImageOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) params: vec2<f32>,
};

@vertex
fn vs_image(in: ImageIn) -> ImageOut {
    var out: ImageOut;
    out.clip = g.view_proj * vec4<f32>(in.pos, 1.0);
    out.world = in.pos;
    out.normal = in.normal;
    out.uv = in.uv;
    out.params = in.params;
    return out;
}

@fragment
fn fs_image(in: ImageOut) -> @location(0) vec4<f32> {
    let c = textureSampleLevel(img_tex, img_samp, in.uv, 0.0);
    if (cut_away(in.world)) {
        discard;
    }
    // Outside the picture (a decal's triangles reach past it).
    if (in.uv.x < 0.0 || in.uv.y < 0.0 || in.uv.x > 1.0 || in.uv.y > 1.0) {
        discard;
    }
    var rgb = c.rgb;
    if (in.params.y > 0.5) {
        let n = normalize(in.normal);
        let l = normalize(g.light.xyz);
        rgb = rgb * (0.55 + 0.45 * abs(dot(n, l)));
    }
    let a = c.a * in.params.x;
    if (a < 0.004) {
        discard;
    }
    return vec4<f32>(rgb, a);
}
