// Siege's machines (`nodes.rs`: the generator, the core, the minion):
// `bevy_pbr`'s own fragment over a mesh that carries what it is made of and
// no map (`tools/models/siege.py`): each corner's paint and the shade it
// stands in (COLOR_0), its kind and how worn an edge it is on (TEXCOORD_0).
// One material paints them all. What sets one apart is in its instance's tag
// (`nodes::Steel`): its side, whose colour its armour and its lights wear;
// how bright those lights burn; and whether it is a wreck.
//
// Over that, the wear every built thing here has: a mottle, scuffs, coats
// chipped off their edges, the map's own dust. Arithmetic only, so it binds
// and runs the same on WebGL2.

#import bevy_pbr::{
    mesh_functions,
    forward_io::{VertexOutput, FragmentOutput},
    mesh_view_bindings::{view, globals},
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
}

struct Steel {
    // Each side's paint (linear), and its light (HDR), red's then blue's.
    paint: array<vec4<f32>, 2>,
    light: array<vec4<f32>, 2>,
    // What the map lays on what stands on it, linear; w how much.
    dust: vec4<f32>,
}

@group(#{MATERIAL_BIND_GROUP}) @binding(100) var<uniform> steel: Steel;

// `siege.py`'s KINDS, in its order.
const KINDS: f32 = 8.0;
const DARK: u32 = 0u;
const STEEL: u32 = 1u;
const PLATE: u32 = 2u;
const SIDE: u32 = 3u;
const RUBBER: u32 = 4u;
const INLAY: u32 = 5u;
const COPPER: u32 = 6u;
const GLASS: u32 = 7u;
// The metal under a coat, linear, and its roughness.
const BARE: vec3<f32> = vec3<f32>(0.42, 0.43, 0.45);
const BARE_ROUGH: f32 = 0.4;
const SOOT: vec3<f32> = vec3<f32>(0.010, 0.009, 0.008);
const EMBER: vec3<f32> = vec3<f32>(2.6, 0.55, 0.05);
// The mottle's and the chips' cycles a metre.
const MOTTLE: f32 = 5.0;
const CHIP: f32 = 24.0;
// `nodes::GLOW_MAX`: what the tag's 8 bits of glow run to.
const GLOW_MAX: f32 = 4.0;
// Where a generator's cell and a core's ball hang over its foot, metres
// (`siege.py`), and how far their light carries onto the frame round them.
const CELL_Y: f32 = 2.34;
const BALL_Y: f32 = 3.1;

fn hash3(c: vec3<i32>) -> f32 {
    // WGSL will not mix `^` with `*` unparenthesised.
    var h = (bitcast<u32>(c.x) * 0x8da6b343u) ^ (bitcast<u32>(c.y) * 0xd8163841u) ^ (bitcast<u32>(c.z) * 0xcb1ab31fu);
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    h = h ^ (h >> 16u);
    return f32(h >> 8u) * (1.0 / 16777216.0);
}

fn vnoise(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash3(i), hash3(i + vec3<i32>(1, 0, 0)), u.x);
    let b = mix(hash3(i + vec3<i32>(0, 1, 0)), hash3(i + vec3<i32>(1, 1, 0)), u.x);
    let c = mix(hash3(i + vec3<i32>(0, 0, 1)), hash3(i + vec3<i32>(1, 0, 1)), u.x);
    let d = mix(hash3(i + vec3<i32>(0, 1, 1)), hash3(i + vec3<i32>(1, 1, 1)), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}

// How much of a noise at `freq` cycles/m a pixel `px` metres across can
// carry: whole at six pixels a cycle, gone at two.
fn band(px: f32, freq: f32) -> f32 {
    return clamp(1.5 - px * freq * 3.0, 0.0, 1.0);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);
    var c = vec3<f32>(0.2);
    var shade = 1.0;
#ifdef VERTEX_COLORS
    c = in.color.rgb;
    shade = in.color.a;
#endif
    var kind = DARK;
    var worn = 0.0;
#ifdef VERTEX_UVS_A
    kind = u32(in.uv.x * KINDS + 0.5);
    worn = in.uv.y;
#endif
    let tag = mesh_functions::get_tag(in.instance_index);
    let blue = tag & 1u;
    let broken = f32((tag >> 1u) & 1u);
    let machine = (tag >> 2u) & 3u;
    let roofed = f32((tag >> 4u) & 1u);
    let glow = f32((tag >> 8u) & 0xffu) / 255.0 * GLOW_MAX;

    var rough = 0.5;
    var metal = 0.0;
    // How much of a coat it has to lose.
    var coat = 0.0;
    switch kind {
        case 0u: { rough = 0.52; metal = 0.55; coat = 0.75; }
        case 1u: { rough = 0.4; metal = 0.75; }
        case 2u: { rough = 0.56; metal = 0.3; coat = 0.9; }
        case 3u: { rough = 0.5; metal = 0.05; coat = 1.0; c = steel.paint[blue].rgb; }
        case 4u: { rough = 0.88; }
        case 5u: { rough = 0.35; c = steel.paint[blue].rgb * 0.25; }
        case 6u: { rough = 0.42; metal = 0.75; }
        default: { rough = 0.12; }
    }

    // Where the pixel lies on the machine: it wears its marks as it moves.
    let m = mesh_functions::get_world_from_local(in.instance_index);
    let wp = in.world_position.xyz;
    let off = wp - m[3].xyz;
    let at = vec3<f32>(dot(m[0].xyz, off), dot(m[1].xyz, off), dot(m[2].xyz, off));
    let px = max(length(dpdx(wp)), length(dpdy(wp)));
    let mottle = (0.6 * mix(0.5, vnoise(at * MOTTLE), band(px, MOTTLE))
        + 0.4 * mix(0.5, vnoise(at * MOTTLE * 3.7 + vec3<f32>(7.3, 1.9, 4.1)), band(px, MOTTLE * 3.7)) - 0.5) * 2.0;
    let lit = kind == INLAY;
    if !lit {
        c *= 1.0 + 0.22 * mottle;
        rough += 0.12 * mottle;
        // Grime run down it from what stands over it.
        let run = mix(0.5, vnoise(vec3<f32>(at.x * 14.0, at.y * 1.6, at.z * 14.0)), band(px, 14.0));
        let steep = 1.0 - smoothstep(0.5, 0.9, abs(pbr_input.N.y));
        c *= 1.0 - 0.3 * smoothstep(0.55, 0.8, run) * steep;
        // Its coat off its edges, ragged up close and a paler line from afar.
        let rag = mix(0.5, vnoise(at * CHIP), band(px, CHIP));
        let chip = coat * mix(0.35 * worn, smoothstep(0.72, 0.8, worn + (rag - 0.5) * 0.8), band(px, CHIP));
        c = mix(c, BARE, chip);
        metal = mix(metal, 0.8, chip);
        rough = mix(rough, BARE_ROUGH, chip);
        // The map's dust: thrown up its foot, and lying on what faces up.
        let up = clamp(pbr_input.N.y, 0.0, 1.0);
        let low = select(1.0 - smoothstep(0.05, 0.9, at.y), 0.0, machine == 0u);
        let dust = clamp((low * 0.55 + up * up * 0.3) * (0.7 + mottle * 0.8), 0.0, 1.0) * steel.dust.w * (1.0 - roofed);
        c = mix(c, steel.dust.rgb, dust);
        metal *= 1.0 - dust;
        rough = mix(rough, 0.92, dust);
    }
    var add = vec3<f32>(0.0);
    let light = steel.light[blue].rgb;
    if broken > 0.5 {
        // A wreck: burnt from the top down, its lights out, a few embers
        // still going in the cracks of it.
        let burnt = clamp(0.76 + 0.24 * mottle + 0.12 * smoothstep(0.4, 1.8, at.y), 0.0, 0.94);
        c = mix(c, SOOT, burnt);
        metal *= 1.0 - burnt * 0.8;
        rough = mix(rough, 0.93, burnt);
        if lit || kind == GLASS {
            c = vec3<f32>(0.015);
            rough = 0.25;
        }
        let ash = vnoise(at * 9.0 + vec3<f32>(0.0, globals.time * 0.12, 0.0));
        add = EMBER * smoothstep(0.80, 0.92, ash) * smoothstep(0.9, 0.35, shade)
            * (0.6 + 0.4 * sin(globals.time * 2.3 + at.x * 9.0)) * band(px, 9.0) * smoothstep(1.2, 1.9, at.y);
    } else if lit {
        // A light, hottest across its middle, in its side's colour.
        let nv = clamp(dot(pbr_input.N, pbr_input.V), 0.0, 1.0);
        add = light * glow * (0.55 + 0.45 * nv);
    } else if machine != 0u {
        // What its cell throws on the frame that holds it.
        let h = select(CELL_Y, BALL_Y, machine == 2u);
        let to = vec3<f32>(0.0, h, 0.0) - at;
        let d = length(to);
        let size = select(0.34, 0.6, machine == 2u);
        // (The world's normal into the machine's own frame, as `at` is.)
        let n = vec3<f32>(dot(m[0].xyz, pbr_input.N), dot(m[1].xyz, pbr_input.N), dot(m[2].xyz, pbr_input.N));
        let near = size * size / max(d * d, size * size * 0.6);
        add = light * glow * near * clamp(dot(n, to / max(d, 1e-3)) * 0.8 + 0.2, 0.0, 1.0) * (c * 0.9 + 0.04) * 1.3;
    }

    pbr_input.material.base_color = vec4<f32>(c, 1.0);
    pbr_input.material.perceptual_roughness = clamp(rough, 0.06, 1.0);
    pbr_input.material.metallic = clamp(metal, 0.0, 1.0);
    pbr_input.diffuse_occlusion = pbr_input.diffuse_occlusion * shade;
    pbr_input.specular_occlusion = pbr_input.specular_occlusion * shade * shade;
    // A little of its shade in the sun too: a crease no shadow map can hold.
    pbr_input.material.base_color = vec4<f32>(c * mix(0.55, 1.0, shade), 1.0);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = vec4<f32>(out.color.rgb + add, out.color.a);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
