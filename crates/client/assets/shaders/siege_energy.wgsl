// The light in Siege's machines (`nodes.rs`), each part its instance's tag
// says: a generator's cell, a core's ball of plates, its shield, the ring on
// the floor, the glow round a cell, the thread of light that rises to it from
// its foot, and the beacon over one that is fought for. One shader, no texture. A tag also carries the side, how
// bright it burns (the client's one pulse, so all of a machine beats
// together), how far overloaded it is and who holds its ring.
//
// What is drawn over the frame is premultiplied: its light added, its alpha
// how much it hides, so a red line is red on snow and not white. All HDR for
// the bloom. WebGL2 runs it: uniforms and arithmetic only.

#import bevy_pbr::{
    mesh_functions,
    mesh_view_bindings::{view, globals},
    view_transformations::position_world_to_clip,
}

const TAU: f32 = 6.2831853;
// `nodes::Part`, in its order.
const CELL: u32 = 0u;
const BALL: u32 = 1u;
const SHIELD: u32 = 2u;
const RING: u32 = 3u;
const HALO: u32 = 4u;
const THREAD: u32 = 5u;
const BEACON: u32 = 6u;
// `nodes::GLOW_MAX`.
const GLOW_MAX: f32 = 4.0;
// `sim::world::NODE_*`.
const RISING: u32 = 1u;
const CONTESTED: u32 = 2u;
const FALLING: u32 = 3u;
// `sim::consts::NODE_REACH`: the ring's own line, metres out.
const REACH: f32 = 4.0;
// Where the floor cuts the shield, in the shell's own height (`nodes::SHIELD`).
const FLOOR_Y: f32 = -0.574;

struct Energy {
    // Each side's, linear HDR, red's then blue's: in its depths, in its
    // body, in its heart.
    deep: array<vec4<f32>, 2>,
    mid: array<vec4<f32>, 2>,
    hot: array<vec4<f32>, 2>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(0) var<uniform> energy: Energy;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // A plate's: how far in from its edge (0 on it, 1 its middle), and a
    // number of its own. The ring's: how far round (0 to 1), metres out.
    @location(2) uv: vec2<f32>,
}

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) local: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) @interpolate(flat) tag: u32,
}

@vertex
fn vertex(v: Vertex) -> Out {
    var out: Out;
    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    out.world = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(v.position, 1.0)).xyz;
    out.normal = mesh_functions::mesh_normal_local_to_world(v.normal, v.instance_index);
    out.clip = position_world_to_clip(out.world);
    out.local = v.position;
    out.uv = v.uv;
    out.tag = mesh_functions::get_tag(v.instance_index);
    return out;
}

fn hash(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(127.1, 311.7, 74.7))) * 43758.5453);
}

fn noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(hash(i), hash(i + vec3<f32>(1.0, 0.0, 0.0)), u.x),
                mix(hash(i + vec3<f32>(0.0, 1.0, 0.0)), hash(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(hash(i + vec3<f32>(0.0, 0.0, 1.0)), hash(i + vec3<f32>(1.0, 0.0, 1.0)), u.x),
                mix(hash(i + vec3<f32>(0.0, 1.0, 1.0)), hash(i + vec3<f32>(1.0, 1.0, 1.0)), u.x), u.y);
    return mix(a, b, u.z);
}

// A line `w` metres to either side of `at`, never thinner than a pixel
// (further off it is wider and dimmer, so it never crawls).
fn stroke(x: f32, at: f32, w: f32, px: f32) -> f32 {
    let wide = max(w, px * 0.75);
    return (1.0 - smoothstep(wide - px * 0.5, wide + px * 0.5, abs(x - at))) * mix(0.55, 1.0, w / wide);
}

@fragment
fn fragment(in: Out, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let t = globals.time;
    let blue = in.tag & 1u;
    let part = (in.tag >> 4u) & 7u;
    let glow = f32((in.tag >> 8u) & 0xffu) / 255.0 * GLOW_MAX;
    let load = f32((in.tag >> 16u) & 0xffu) / 255.0;
    let held = (in.tag >> 24u) & 3u;
    let broken = ((in.tag >> 1u) & 1u) == 1u;
    let shut = ((in.tag >> 2u) & 1u) == 1u;
    let deep = energy.deep[blue].rgb;
    let mid = energy.mid[blue].rgb;
    let hot = energy.hot[blue].rgb;
    let to_eye = normalize(view.world_position - in.world);
    let nv = abs(dot(normalize(in.normal), to_eye));
    // How its UVs change across a pixel: read here, before what it is
    // branches (a browser's WebGPU refuses a derivative after).
    let across = fwidth(in.uv);

    if part == RING {
        let r = in.uv.y;
        let px = max(across.y, 1e-4);
        // Round it, clear of the seam where the angle starts again.
        let a = in.uv.x;
        if broken {
            // Its scorch, and the ghost of its line.
            let blot = noise(vec3<f32>(in.world.xz * 1.7, 3.0)) * 0.6 + noise(vec3<f32>(in.world.xz * 5.1, 9.0)) * 0.4;
            let ash = smoothstep(3.4, 0.9, r + (blot - 0.5) * 1.6) * 0.62;
            let line = stroke(r, REACH - 0.04, 0.03, px) * step(0.45, fract(a * 24.0));
            return vec4<f32>(mid * line * 0.10, max(ash, line * 0.35));
        }
        let line = stroke(r, REACH - 0.04, 0.035, px);
        if shut {
            // A core behind its shield: nothing done here counts, so its
            // line is broken and faint.
            let dash = smoothstep(0.35, 0.4, abs(fract(a * 32.0) - 0.5) + 0.12);
            let l = line * dash;
            return vec4<f32>(mid * l * 0.8, l * 0.5);
        }
        // The track it fills round: a dark bed, notched, a thin inner line.
        let inner = 3.56;
        let outer = 3.84;
        let bed = smoothstep(inner - px, inner + px, r) * (1.0 - smoothstep(outer - px, outer + px, r));
        let tooth = abs(fract(a * 60.0) - 0.5);
        let notch = 1.0 - smoothstep(0.40, 0.46, tooth) * (1.0 - smoothstep(0.02, 0.08, px));
        let full = step(a, load) * step(0.004, load);
        // Its head: where the overload has come to, white hot.
        let head = full * smoothstep(load - 0.035, load, a);
        // A light runs round what is filled, on while it climbs and back
        // while it is wound down.
        let way = select(select(0.0, 1.0, held == RISING), -1.0, held == FALLING);
        let run = pow(0.5 + 0.5 * cos((a * 10.0 - t * 1.1 * way) * TAU), 6.0) * abs(way);
        // Contested: it stands still in bars, and flickers.
        let bars = select(1.0, step(0.5, fract(a * 60.0 + (r - inner) * 2.5)), held == CONTESTED);
        let fill = bed * notch * full * bars;
        let thin = stroke(r, 3.47, 0.012, px);
        // A little of its light on the ground inside, nearer its foot more.
        let pool = smoothstep(4.0, 1.0, r) * smoothstep(REACH, REACH - 0.1, r);
        let edge = smoothstep(3.3, REACH - 0.06, r) * (1.0 - step(REACH - 0.04, r));
        var c = mid * line * (0.9 + 0.55 * glow) + mid * thin * 0.7;
        c += mid * fill * (0.55 + 0.35 * glow + run * 1.1) + hot * fill * (0.18 * glow + run * 0.35 + head * 1.4);
        c += mid * bed * notch * (1.0 - full) * 0.07;
        c += mid * (pool * 0.10 + edge * 0.10) * glow;
        let cover = max(max(line * 0.85, fill * 0.8), max(bed * 0.42, max(pool * 0.14, edge * 0.12) * min(glow, 1.0)));
        return vec4<f32>(c, max(cover, thin * 0.6));
    }

    if part == SHIELD {
        // A shell of plates of hard light: nothing where it is looked
        // through, bright where it turns away and along its seams, a band
        // climbing it, and brightest where it meets the floor.
        let rim = pow(1.0 - nv, 2.6);
        let px = across.x;
        let seam = (1.0 - smoothstep(0.05, 0.05 + px * 1.5 + 0.02, in.uv.x)) * mix(1.0, 0.35, smoothstep(0.1, 0.6, px));
        let y = in.local.y;
        let wave = pow(0.5 + 0.5 * sin(y * 5.8 - t * 1.6 + in.uv.y * 1.2), 5.0);
        let lit = pow(0.5 + 0.5 * sin(t * (0.6 + in.uv.y) + in.uv.y * 40.0), 14.0);
        let foot = smoothstep(FLOOR_Y + 0.22, FLOOR_Y, y);
        let back = select(0.55, 1.0, front);
        let k = rim * 0.95 + seam * (0.10 + rim * 0.9 + wave * 0.55) + lit * 0.10 + wave * 0.05 + 0.025 + foot * 0.35;
        let c = mid * k + hot * (rim * rim * 0.35 + seam * wave * 0.25);
        let cover = clamp(rim * 0.36 + seam * 0.16 + foot * 0.2 + 0.05 + lit * 0.05, 0.0, 0.8);
        return vec4<f32>(c * back, cover * back);
    }

    if part == HALO {
        // The glow round it, by how near the eye's ray passes its middle;
        // nothing at the sphere's edge, so it has none. Its far side is
        // drawn, so the frame stands dark in front of it.
        let near = 1.0 - nv * nv;
        let g = (exp(-near * 5.0) - exp(-5.0)) / (1.0 - exp(-5.0));
        return vec4<f32>(mid * g * 0.55 * glow, g * 0.22 * min(glow, 1.0));
    }

    if part == THREAD {
        // Light drawn up to it from its foot, in pulses, soft at its sides.
        let soft = nv * nv;
        let y = in.local.y;
        let beat = pow(0.5 + 0.5 * sin(y * 7.0 - t * 5.0), 3.0);
        let k = soft * (0.16 + 0.55 * beat) * glow;
        return vec4<f32>(mid * k + hot * k * soft * 0.25, k * 0.12);
    }

    if part == BEACON {
        // Thrown up over it, thinning as it climbs, in rising rungs.
        let h = in.local.y + 0.5;
        let soft = pow(nv, 9.0);
        let rung = pow(0.5 + 0.5 * sin(h * 44.0 - t * 11.0), 2.0);
        let k = soft * (1.0 - h) * (1.0 - h) * (0.16 + 0.55 * rung) * glow * (0.6 + 0.6 * load);
        return vec4<f32>(mid * k + hot * k * soft * 0.22, min(k * 0.35, 0.6));
    }

    // The cell and the ball, solid: light behind glass, deep where it faces
    // us and burning at its rim, brighter all through as it is overloaded.
    let p = in.local;
    let rim = pow(1.0 - nv, 2.2);
    var c = deep;
    if part == BALL {
        // Plates over a furnace: each its own beat, the seams between them
        // opening white as it goes.
        let px = across.x;
        let w = 0.10 + load * 0.22;
        let seam = 1.0 - smoothstep(w, w + 0.06 + px, in.uv.x);
        let beat = pow(0.5 + 0.5 * sin(t * (1.1 + in.uv.y) + in.uv.y * 37.0), 3.0);
        c = deep * (1.0 - load) + mid * (0.30 + 0.45 * beat + 0.6 * load);
        c += mid * rim * 0.8;
        c = mix(c, mid * 0.6 + hot * (0.55 + load * 0.6), seam);
    } else {
        // Light wound up through it, and lines of it that split and whiten.
        let n = noise(vec3<f32>(p.x * 6.0, p.y * 4.0 - t * 1.3, p.z * 6.0));
        let wind = pow(0.5 + 0.5 * sin(p.y * 17.0 - t * 3.4 + n * 5.0), 6.0);
        let q = p * vec3<f32>(15.0, 8.0, 15.0) + vec3<f32>(0.0, t * 0.9, 0.0) + n * 1.5;
        let crack = 1.0 - smoothstep(0.0, 0.04 + load * 0.09, abs(noise(q) - 0.5));
        c = deep + mid * (0.30 + 0.38 * nv + 0.35 * n) + hot * wind * 0.22 + hot * crack * (0.05 + load * 0.75);
        c += mid * rim * 0.5;
        // Dark at its ends, in their seats.
        c *= 1.0 - 0.7 * smoothstep(0.27, 0.36, abs(p.y));
    }
    return vec4<f32>(c * (0.12 + 0.88 * glow), 1.0);
}
