"""Siege's machines (docs/DESIGN.md §18), grown by rule: the generator, the
core and the minion, in rigid pieces the client puts together
(`crates/client/src/nodes.rs`), whole or as a wreck, and moves.

Nothing of a node is solid in the sim: people, minions and rounds pass
straight through it. So it must not promise cover: raked fins on a low foot
to over head height, and what matters over that.

    tools/models/build.sh siege

A piece is one mesh, no material and no map: `siege_steel.wgsl` paints them
all, by what each corner carries:
  COLOR_0     its paint, linear, and in its alpha the shade it stands in,
              traced against the whole machine and the ground;
  TEXCOORD_0  what it is made of (`KINDS`, over `KINDS_N`), and how worn an
              edge it is on (0..1).
A leg stands three times and a rib four, so each is one piece in the file.

Blender's frame here is the game's turned up: +X its x, +Z its up, -Y its z.
The sheets go to `traces/siege/`.
"""
import json
import math
import os
import random
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lib import *
from mathutils.bvhtree import BVHTree

OUT = os.path.join(MODELS, 'siege')
SHEETS = os.path.join(ROOT, 'traces', 'siege')

# What a corner is made of: the shader's order (`siege_steel.wgsl`). Its paint
# (sRGB), and how the sheet draws it: metal, roughness, glow.
KINDS = ['dark', 'steel', 'plate', 'side', 'rubber', 'inlay', 'copper', 'glass']
KINDS_N = 8
SIDE = '#c8261f'
LOOKS = {
    'dark': ('#34383d', 0.7, 0.5, 0.0),
    'steel': ('#8b9299', 0.85, 0.38, 0.0),
    'plate': ('#5f6b78', 0.4, 0.55, 0.0),
    'side': ('#ffffff', 0.1, 0.5, 0.0),
    'rubber': ('#17181a', 0.0, 0.85, 0.0),
    'inlay': ('#ffffff', 0.0, 0.3, 4.0),
    'copper': ('#a8693a', 0.8, 0.4, 0.0),
    'glass': ('#20242a', 0.0, 0.12, 0.0),
}
for _n, (_c, _m, _r, _g) in LOOKS.items():
    _tint = SIDE if _n in ('side', 'inlay') else _c
    PALETTE[_n] = (_tint, _m, _r, (_tint, _g) if _g else None, 0.0)

# The shade: rays a corner, how far they look, how dark all shade is.
RAYS = 48
REACH = 1.1
FLOOR = 0.16

# The generator: its height over all but its needle's, where its cell hangs
# (its middle), and a core's ball. `nodes.rs` has these too.
GEN_CELL_Z = 2.34
CORE_BALL_Z = 3.1
# How far a foot goes into the ground, which slopes under some of them.
SUNK = 0.35
LEGS = 3
RIBS = 4


def turned(prof, seg, material, bevel=0.0, turn=0.0, angle=32, arc=None):
    """A closed section (radius, height), counter-clockwise, spun about the
    upright, whole or over `arc` (degrees, its ends capped)."""
    bm = bmesh.new()
    n = len(prof)
    whole = arc is None
    a0, a1 = (0.0, 360.0) if whole else arc
    cols = seg if whole else seg + 1
    rows = []
    for i in range(cols):
        a = math.radians(a0 + (a1 - a0) * i / seg + turn)
        rows.append([bm.verts.new((r * math.cos(a), r * math.sin(a), z)) for r, z in prof])
    for i in range(seg):
        p, q = rows[i], rows[(i + 1) % cols]
        for j in range(n):
            k = (j + 1) % n
            f = [p[j], q[j], q[k], p[k]]
            # (A point on the axis is every column's own: a sliver, dropped.)
            if prof[j][0] < 1e-6 and prof[k][0] < 1e-6:
                continue
            if prof[j][0] < 1e-6:
                f = [p[j], q[k], p[k]]
            elif prof[k][0] < 1e-6:
                f = [p[j], q[j], p[k]]
            bm.faces.new(f)
    if not whole:
        bm.faces.new(rows[0])
        bm.faces.new(rows[-1][::-1])
    bmesh.ops.remove_doubles(bm, verts=bm.verts, dist=1e-5)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    me = bpy.data.meshes.new('turned')
    bm.to_mesh(me)
    bm.free()
    o = _link_(me, material)
    if bevel:
        _bev(o, bevel)
    return smooth(o, angle)


def _link_(me, material):
    o = bpy.data.objects.new(me.name, me)
    bpy.context.scene.collection.objects.link(o)
    me.materials.append(mat(material))
    return o


def _bev(o, w, seg=1):
    m = o.modifiers.new('bevel', 'BEVEL')
    m.width = w
    m.segments = seg
    m.limit_method = 'ANGLE'
    m.angle_limit = math.radians(35)


def about(o, deg):
    """Turned about the upright."""
    o.data.transform(Matrix.Rotation(math.radians(deg), 4, 'Z'))
    return o


def placed(o, m):
    o.data.transform(m)
    return o


def fin(points, width, material, bevel=0.012, at=0.0):
    """A plate cut to an outline (radius, height), `width` thick across."""
    return profile(points, width, plane='xz', at=at, material=material, bevel=bevel, seg=1)


def block(size, at, material, bevel=0.012, tilt=0.0):
    """A block at `at`, tipped `tilt` degrees about its across axis."""
    o = box(*size, material=material, bevel=bevel, seg=1)
    return placed(o, Matrix.Translation(Vector(at)) @ Matrix.Rotation(math.radians(tilt), 4, 'Y'))


def bolt(at, normal=(0, 0, 1), r=0.022, h=0.016, material='steel'):
    """A hexagon's head standing on a face."""
    o = cyl(r, h, axis='z', material=material, verts=6, bevel=0.0)
    q = Vector((0, 0, 1)).rotation_difference(Vector(normal).normalized())
    return placed(o, Matrix.Translation(Vector(at)) @ q.to_matrix().to_4x4() @ Matrix.Translation(Vector((0, 0, h / 2))))


def pin(a, b, r, material, verts=8, r2=None):
    """A round bar from a to b."""
    a, b = Vector(a), Vector(b)
    o = cyl(r, (b - a).length, axis='z', material=material, verts=verts, bevel=0.0, r2=r2)
    q = Vector((0, 0, 1)).rotation_difference((b - a).normalized())
    return placed(o, Matrix.Translation((a + b) / 2) @ q.to_matrix().to_4x4())


def cable(points, r, material='rubber', sides=5, steps=3):
    """A hose through these points."""
    pts = []
    p = [Vector(q) for q in points]
    for i in range(len(p) - 1):
        a, b, c, d = p[max(i - 1, 0)], p[i], p[i + 1], p[min(i + 2, len(p) - 1)]
        for k in range(steps):
            t = k / steps
            pts.append(0.5 * ((2 * b) + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t * t + (3 * b - a - 3 * c + d) * t ** 3))
    pts.append(p[-1])
    bm = bmesh.new()
    rows = []
    up = Vector((0.31, 0.17, 0.93)).normalized()
    for i, q in enumerate(pts):
        d = (pts[min(i + 1, len(pts) - 1)] - pts[max(i - 1, 0)]).normalized()
        u = d.cross(up).normalized()
        w = d.cross(u)
        rows.append([bm.verts.new(q + (u * math.cos(math.tau * j / sides) + w * math.sin(math.tau * j / sides)) * r) for j in range(sides)])
    for x, y in zip(rows, rows[1:]):
        for j in range(sides):
            bm.faces.new([x[j], x[(j + 1) % sides], y[(j + 1) % sides], y[j]])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    me = bpy.data.meshes.new('cable')
    bm.to_mesh(me)
    bm.free()
    return smooth(_link_(me, material), 70)


def along(line, t):
    """A point and its tangent's tilt a share `t` along a polyline (r, z)."""
    ln = [math.dist(a, b) for a, b in zip(line, line[1:])]
    s = t * sum(ln)
    for (a, b), d in zip(zip(line, line[1:]), ln):
        if s <= d or b is line[-1]:
            k = min(s / d, 1.0)
            return (a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k), math.degrees(math.atan2(b[0] - a[0], b[1] - a[1]))
        s -= d


def strap(line, off, thick, width, material, at=0.0, bevel=0.006, a=0.0, b=1.0, n=None):
    """A strip lying along an outline (r, z), `off` out from it, from a share
    `a` to `b` of its length."""
    cuts = [a] + [t for t in _shares(line) if a < t < b] + [b]
    out, inn = [], []
    for i, t in enumerate(cuts):
        (r, z), _ = along(line, t)
        # Its way out here: the mean of the two spans' normals.
        d0 = along(line, max(t - 1e-3, 0.0))[0]
        d1 = along(line, min(t + 1e-3, 1.0))[0]
        dr, dz = d1[0] - d0[0], d1[1] - d0[1]
        k = math.hypot(dr, dz)
        nr, nz = dz / k, -dr / k
        inn.append((r + nr * off, z + nz * off))
        out.append((r + nr * (off + thick), z + nz * (off + thick)))
    return fin(out + inn[::-1], width, material, bevel=bevel, at=at)


def _shares(line):
    ln = [math.dist(a, b) for a, b in zip(line, line[1:])]
    s, out = 0.0, []
    for d in ln:
        out.append(s / sum(ln))
        s += d
    return out


# ------------------------------------------------------------ the generator

# A leg's outline, foot to tip: its outside, then its inside.
LEG_OUT = [(1.20, 0.10), (1.13, 0.55), (0.96, 1.20), (0.74, 1.74), (0.655, 2.0), (0.62, 2.56), (0.52, 2.88)]
LEG_IN = [(0.97, 0.10), (0.95, 0.52), (0.80, 1.14), (0.60, 1.68), (0.535, 1.98), (0.525, 2.56), (0.45, 2.80)]


def gen_leg():
    p = [fin(LEG_OUT + LEG_IN[::-1], 0.085, 'dark', bevel=0.014)]
    # A paler web let into its flanks, a rib's breadth in from its edges.
    mid = [((a[0] * 0.55 + b[0] * 0.45), (a[1] + b[1]) / 2) for a, b in zip(LEG_OUT, LEG_IN)]
    p.append(strap(mid, -0.028, 0.056, 0.112, 'plate', a=0.1, b=0.56, bevel=0.008))
    p.append(strap(mid, -0.016, 0.032, 0.118, 'steel', a=0.62, b=0.93, bevel=0.006))
    # Its armour, in its side's paint, either side of a line of light.
    for s in (-1, 1):
        p.append(strap(LEG_OUT, -0.012, 0.05, 0.082, 'side', at=s * 0.066, a=0.17, b=0.555, bevel=0.012))
        p.append(strap(LEG_OUT, -0.012, 0.036, 0.05, 'plate', at=s * 0.052, a=0.70, b=0.93, bevel=0.01))
    p.append(strap(LEG_OUT, -0.01, 0.03, 0.030, 'inlay', a=0.13, b=0.60, bevel=0.0))
    # Its knee: the pin the head's weight hangs on.
    (r, z), _ = along(mid, 0.595)
    p.append(cyl(0.078, 0.17, axis='y', at=(r, 0, z), material='dark', verts=10, bevel=0.0))
    p.append(cyl(0.045, 0.20, axis='y', at=(r, 0, z), material='steel', verts=8, bevel=0.0))
    # Its shoe, bolted to the foot.
    p.append(fin([(0.80, -SUNK), (1.40, -SUNK), (1.40, 0.07), (1.30, 0.17), (1.0, 0.27), (0.84, 0.27), (0.80, 0.2)], 0.30, 'dark', bevel=0.018))
    p.append(fin([(0.90, 0.16), (1.31, 0.10), (1.29, 0.19), (1.02, 0.285), (0.92, 0.285)], 0.17, 'side', bevel=0.012))
    for s in (-1, 1):
        p.append(bolt((1.335, s * 0.085, 0.125), (0.75, 0, 0.66), r=0.026))
        p.append(bolt((0.90, s * 0.115, 0.27), r=0.024))
    return p


def gen_body():
    p = []
    # Its foot: a low twelve-sided dish round a well its light rises from.
    p.append(turned([(0.44, -SUNK), (1.04, -SUNK), (1.04, 0.09), (0.95, 0.165), (0.62, 0.215), (0.50, 0.215), (0.44, 0.17)], 12, 'plate', bevel=0.012, turn=15))
    p.append(turned([(0.36, 0.10), (0.47, 0.10), (0.47, 0.245), (0.44, 0.275), (0.385, 0.275), (0.36, 0.245)], 18, 'steel', bevel=0.0))
    p.append(turned([(0.0, 0.09), (0.36, 0.09), (0.36, 0.13), (0.0, 0.15)], 18, 'inlay'))
    for k in range(3):
        a = 60 + 120 * k
        # Between the legs: a hatch with a line of light, and a vent.
        p.append(about(fin([(0.62, 0.19), (0.94, 0.14), (0.90, 0.205), (0.66, 0.245)], 0.40, 'dark', bevel=0.01), a))
        p.append(about(block((0.045, 0.30, 0.012), (0.785, 0, 0.226), 'inlay', bevel=0.0, tilt=10), a))
        p.append(about(block((0.10, 0.05, 0.05), (0.415, 0, 0.27), 'dark', bevel=0.0), a))
    # The lower collar, heavy: the cell sits in it.
    p.append(turned([(0.35, 1.77), (0.47, 1.735), (0.575, 1.80), (0.575, 1.93), (0.51, 2.0), (0.40, 2.0), (0.35, 1.94)], 20, 'dark', bevel=0.0))
    p.append(turned([(0.575, 1.85), (0.595, 1.86), (0.595, 1.893), (0.575, 1.903)], 20, 'inlay'))
    p.append(turned([(0.0, 1.86), (0.35, 1.82), (0.35, 1.90), (0.24, 1.985), (0.0, 1.985)], 12, 'copper', bevel=0.0))
    p.append(turned([(0.10, 1.70), (0.17, 1.70), (0.30, 1.83), (0.10, 1.85)], 12, 'steel'))
    p.append(turned([(0.0, 1.69), (0.10, 1.69), (0.10, 1.72), (0.0, 1.72)], 12, 'inlay'))
    for k in range(6):
        a = 30 + 60 * k
        p.append(about(block((0.12, 0.21, 0.23), (0.55, 0, 1.868), 'plate', bevel=0.016), a))
        p.append(about(bolt((0.61, 0, 1.868), (1, 0, 0), r=0.026, h=0.014), a))
    # Cables off the collar and down the first leg's flank to a box on the foot.
    for j, (y, r) in enumerate([(0.085, 0.022), (0.128, 0.017), (-0.09, 0.02)]):
        s = 1 if y > 0 else -1
        p.append(cable([(0.44, y * 1.9, 1.80), (0.60, y * 1.35, 1.63 - 0.05 * j), (0.76, y, 1.34), (0.89, y, 0.92), (0.98, y, 0.5), (0.95, y * 1.25, 0.30), (0.83, y * 1.6, 0.24)], r, steps=2))
    p.append(block((0.05, 0.30, 0.05), (0.85, 0, 1.08), 'steel', bevel=0.008, tilt=20))
    p.append(block((0.05, 0.27, 0.045), (0.955, 0, 0.62), 'steel', bevel=0.008, tilt=12))
    return p


def gen_head():
    p = []
    # The upper collar and its cap, the cage's bars down from it, and the
    # needle its fire leaves (`sim::consts::TOWER_EYE`).
    p.append(turned([(0.31, 2.70), (0.39, 2.68), (0.49, 2.705), (0.54, 2.77), (0.52, 2.885), (0.41, 2.955), (0.31, 2.955)], 20, 'dark'))
    p.append(turned([(0.0, 2.70), (0.21, 2.70), (0.31, 2.76), (0.31, 2.80), (0.0, 2.80)], 12, 'copper'))
    p.append(turned([(0.0, 2.93), (0.40, 2.925), (0.36, 2.985), (0.20, 3.03), (0.0, 3.03)], 12, 'side', bevel=0.0))
    p.append(turned([(0.535, 2.77), (0.556, 2.78), (0.552, 2.815), (0.53, 2.825)], 20, 'inlay'))
    p.append(turned([(0.0, 3.02), (0.13, 3.02), (0.11, 3.075), (0.05, 3.10), (0.0, 3.10)], 10, 'dark'))
    p.append(pin((0, 0, 3.09), (0, 0, 3.17), 0.03, 'steel'))
    p.append(turned([(0.0, 3.16), (0.034, 3.18), (0.024, 3.235), (0.0, 3.26)], 6, 'inlay'))
    for k in range(3):
        a = 60 + 120 * k
        p.append(about(fin([(0.10, 3.02), (0.17, 3.02), (0.15, 3.10), (0.075, 3.20), (0.055, 3.19), (0.10, 3.09)], 0.035, 'dark', bevel=0.006), a))
        p.append(about(block((0.11, 0.20, 0.20), (0.50, 0, 2.805), 'plate', bevel=0.014, tilt=-8), a))
        for s in (-13, 13):
            p.append(about(pin((0.44, 0, 1.99), (0.43, 0, 2.73), 0.017, 'steel', verts=6), a + s))
        p.append(about(block((0.045, 0.235, 0.035), (0.44, 0, 2.36), 'dark', bevel=0.0), a))
    return p


def gen_shards():
    """What is left of a broken one's cell: teeth of it standing in the lower
    collar, a bar or two, a strap of the cage bent out."""
    rng = random.Random(11)
    p = []
    for k in range(7):
        a = k * 51 + rng.uniform(-14, 14)
        h = rng.uniform(0.14, 0.40)
        w = rng.uniform(0.09, 0.15)
        lean = rng.uniform(-0.05, 0.10)
        p.append(about(fin([(0.27, 1.97), (0.27 + lean * 0.4, 1.97 + h * 0.6), (0.25 + lean, 1.97 + h), (0.225, 1.97 + h * 0.3), (0.23, 1.97)], w, 'glass', bevel=0.0), a))
    for a, top, out in ((47, 2.26, 0.12), (75, 2.12, 0.05), (166, 2.44, 0.26), (192, 2.18, 0.1), (290, 2.09, 0.04)):
        p.append(about(cable([(0.44, 0, 1.98), (0.45 + out * 0.3, 0, 1.98 + (top - 1.98) * 0.55), (0.45 + out, 0.02, top)], 0.017, 'steel', steps=3), a))
    # Two hoses torn off the head.
    p.append(cable([(0.22, 0.1, 1.97), (0.30, 0.24, 2.18), (0.50, 0.40, 2.12), (0.62, 0.50, 1.84), (0.60, 0.52, 1.55)], 0.022, steps=5))
    p.append(cable([(-0.05, -0.2, 1.97), (-0.12, -0.34, 2.16), (-0.24, -0.56, 2.0), (-0.27, -0.62, 1.62)], 0.018, steps=5))
    return p


def gen_cell():
    """The cell, about its own middle: six-sided, waisted into its seats."""
    return [turned([(0.0, -0.36), (0.17, -0.36), (0.29, -0.26), (0.315, -0.10), (0.315, 0.10), (0.29, 0.26), (0.17, 0.36), (0.0, 0.36)], 6, 'inlay', angle=20)]


# ----------------------------------------------------------------- the core

RIB_OUT = [(1.98, 0.10), (2.02, 0.75), (1.92, 1.55), (1.68, 2.42), (1.34, 3.24), (0.92, 3.98), (0.60, 4.42)]
RIB_IN = [(1.60, 0.10), (1.68, 0.78), (1.60, 1.50), (1.39, 2.28), (1.09, 3.02), (0.70, 3.72), (0.40, 4.14)]


def core_rib():
    p = [fin(RIB_OUT + RIB_IN[::-1], 0.15, 'dark', bevel=0.022)]
    mid = [((a[0] * 0.52 + b[0] * 0.48), (a[1] + b[1]) / 2) for a, b in zip(RIB_OUT, RIB_IN)]
    p.append(strap(mid, -0.055, 0.11, 0.19, 'plate', a=0.09, b=0.42, bevel=0.0))
    p.append(strap(mid, -0.045, 0.09, 0.19, 'plate', a=0.51, b=0.74, bevel=0.0))
    p.append(strap(mid, -0.03, 0.06, 0.20, 'steel', a=0.78, b=0.94, bevel=0.01))
    for s in (-1, 1):
        p.append(strap(RIB_OUT, -0.02, 0.085, 0.13, 'side', at=s * 0.105, a=0.13, b=0.44, bevel=0.02))
        p.append(strap(RIB_OUT, -0.02, 0.085, 0.12, 'side', at=s * 0.098, a=0.52, b=0.76, bevel=0.02))
        p.append(strap(RIB_OUT, -0.02, 0.06, 0.09, 'plate', at=s * 0.075, a=0.80, b=0.97, bevel=0.014))
    p.append(strap(RIB_OUT, -0.02, 0.055, 0.05, 'inlay', a=0.10, b=0.78, bevel=0.0))
    # Its joint, where the cradle's strut meets it.
    (r, z), _ = along(mid, 0.465)
    p.append(cyl(0.15, 0.27, axis='y', at=(r, 0, z), material='dark', verts=12, bevel=0.0))
    p.append(cyl(0.085, 0.32, axis='y', at=(r, 0, z), material='steel', verts=8, bevel=0.0))
    p.append(fin([(1.44, -SUNK), (2.30, -SUNK), (2.30, 0.09), (2.16, 0.24), (1.80, 0.36), (1.52, 0.36), (1.44, 0.28)], 0.46, 'dark', bevel=0.026))
    p.append(fin([(1.60, 0.24), (2.19, 0.15), (2.15, 0.275), (1.82, 0.385), (1.62, 0.385)], 0.27, 'side', bevel=0.018))
    for s in (-1, 1):
        p.append(bolt((2.225, s * 0.145, 0.165), (0.75, 0, 0.66), r=0.036, h=0.022))
        p.append(bolt((1.54, s * 0.17, 0.36), r=0.034, h=0.022))
    # The strut in to the cradle.
    p.append(fin([(1.60, 2.02), (1.66, 2.18), (1.22, 2.36), (1.14, 2.36), (1.14, 2.20), (1.22, 2.16)], 0.11, 'plate', bevel=0.014))
    return p


def core_body():
    p = []
    p.append(turned([(0.72, -SUNK), (1.74, -SUNK), (1.74, 0.10), (1.62, 0.19), (1.02, 0.27), (0.80, 0.27), (0.72, 0.21)], 16, 'plate', bevel=0.016, turn=11.25))
    p.append(turned([(0.62, 0.10), (0.77, 0.10), (0.77, 0.31), (0.73, 0.345), (0.66, 0.345), (0.62, 0.31)], 24, 'steel'))
    p.append(turned([(0.0, 0.10), (0.62, 0.10), (0.62, 0.15), (0.0, 0.18)], 24, 'inlay'))
    for k in range(4):
        a = 45 + 90 * k
        p.append(about(fin([(0.92, 0.24), (1.56, 0.16), (1.50, 0.255), (0.98, 0.32)], 0.78, 'dark', bevel=0.014), a))
        for r, w in ((1.08, 0.5), (1.24, 0.58), (1.40, 0.66)):
            p.append(about(block((0.05, w, 0.014), (r, 0, 0.312 - (r - 1.04) * 0.135), 'inlay' if r < 1.3 else 'side', bevel=0.0, tilt=8), a))
        p.append(about(block((0.16, 0.09, 0.08), (0.695, 0, 0.345), 'dark', bevel=0.012), a))
    # The cradle: a split ring in four, a claw in from each to the ball.
    for k in range(4):
        arc = (90 * k + 7 + 45 - 45, 90 * k + 83)
        p.append(turned([(0.90, 2.12), (1.06, 2.08), (1.19, 2.15), (1.19, 2.33), (1.10, 2.41), (0.97, 2.41), (0.90, 2.34)], 7, 'dark', arc=arc))
        p.append(turned([(1.19, 2.20), (1.215, 2.215), (1.215, 2.265), (1.19, 2.28)], 7, 'inlay', arc=(arc[0] + 4, arc[1] - 4)))
        p.append(turned([(1.0, 2.40), (1.12, 2.40), (1.09, 2.45), (1.03, 2.45)], 7, 'side', arc=(arc[0] + 6, arc[1] - 6)))
        a = 45 + 90 * k
        p.append(about(block((0.13, 0.34, 0.26), (1.14, 0, 2.25), 'plate', bevel=0.02), a))
        p.append(about(fin([(0.99, 2.18), (0.99, 2.34), (0.82, 2.46), (0.62, 2.72), (0.555, 2.70), (0.62, 2.50), (0.80, 2.26)], 0.13, 'steel', bevel=0.014), a))
        p.append(about(fin([(0.66, 2.62), (0.60, 2.74), (0.535, 2.71), (0.59, 2.58)], 0.18, 'copper', bevel=0.01), a))
        # Its joints, across the splits.
        p.append(about(block((0.20, 0.13, 0.19), (1.05, 0, 2.25), 'steel', bevel=0.016), 90 * k))
    # The well's feed up to the cradle: hoses down two ribs.
    for k, y in ((0, 0.12), (0, -0.13), (2, 0.12), (2, -0.13), (2, 0.18)):
        r = 0.03 if abs(y) < 0.15 else 0.022
        p.append(about(cable([(1.10, y * 1.6, 2.14), (1.34, y * 1.2, 1.98), (1.52, y, 1.62), (1.62, y, 1.0), (1.60, y, 0.52), (1.44, y * 1.4, 0.34), (1.26, y * 1.8, 0.30)], r, sides=4, steps=2), 90 * k))
    for k in (0, 2):
        p.append(about(block((0.08, 0.36, 0.07), (1.56, 0, 1.28), 'steel', bevel=0.01, tilt=3), 90 * k))
        p.append(about(block((0.08, 0.36, 0.07), (1.60, 0, 0.74), 'steel', bevel=0.01), 90 * k))
    return p


def core_crown():
    p = []
    p.append(turned([(0.34, 4.10), (0.47, 4.06), (0.62, 4.14), (0.66, 4.24), (0.60, 4.40), (0.46, 4.48), (0.34, 4.46)], 20, 'dark'))
    p.append(turned([(0.655, 4.20), (0.68, 4.215), (0.675, 4.27), (0.645, 4.29)], 20, 'inlay'))
    p.append(turned([(0.0, 4.44), (0.46, 4.44), (0.42, 4.53), (0.24, 4.60), (0.0, 4.60)], 16, 'side'))
    p.append(turned([(0.0, 4.02), (0.20, 4.02), (0.34, 4.14), (0.34, 4.20), (0.0, 4.20)], 12, 'copper'))
    # What feeds the ball, down from the crown.
    p.append(turned([(0.0, 3.70), (0.05, 3.72), (0.11, 3.86), (0.15, 4.04), (0.0, 4.06)], 10, 'steel'))
    for k in range(4):
        a = 45 + 90 * k
        p.append(about(fin([(0.16, 4.10), (0.34, 4.12), (0.40, 4.02), (0.26, 3.80), (0.20, 3.82), (0.26, 4.0)], 0.06, 'dark', bevel=0.01), a))
        p.append(about(block((0.12, 0.24, 0.24), (0.62, 0, 4.27), 'plate', bevel=0.02, tilt=-10), a))
        p.append(about(bolt((0.68, 0, 4.26), (1, 0, 0.18), r=0.036, h=0.02), a))
        p.append(about(block((0.05, 0.10, 0.13), (0.36, 0, 4.585), 'dark', bevel=0.0), 90 * k))
    return p


def core_half():
    """Half of the split ring that turns round the ball, about its middle."""
    arc = (-78, 78)
    p = [turned([(0.735, -0.05), (0.80, -0.075), (0.875, -0.05), (0.875, 0.05), (0.80, 0.075), (0.735, 0.05)], 14, 'dark', arc=arc)]
    p.append(turned([(0.715, -0.02), (0.74, -0.026), (0.74, 0.026), (0.715, 0.02)], 14, 'inlay', arc=(-74, 74)))
    p.append(turned([(0.87, -0.034), (0.895, -0.028), (0.895, 0.028), (0.87, 0.034)], 9, 'side', arc=(-52, 52)))
    for a in (-78, 78):
        p.append(about(block((0.20, 0.10, 0.20), (0.805, 0, 0.0), 'steel', bevel=0.018), a))
    p.append(block((0.12, 0.22, 0.19), (0.845, 0, 0.0), 'plate', bevel=0.016))
    return p


def core_husk():
    """The ball, burst: a bowl of it left in the cradle's claws, its rim torn."""
    rng = random.Random(4)
    bm = bmesh.new()
    seg, r0, r1 = 18, 0.6, 0.55
    rims = [rng.uniform(-0.16, 0.30) + (0.22 if k % 5 == 0 else 0.0) for k in range(seg)]
    grid = {}
    for shell_, r in enumerate((r0, r1)):
        for k in range(seg):
            top = math.asin(max(-0.9, min(0.9, rims[k])))
            for j in range(5):
                th = -math.pi / 2 * 0.86 + (top + math.pi / 2 * 0.86) * j / 4
                a = math.tau * k / seg
                grid[shell_, k, j] = bm.verts.new((r * math.cos(th) * math.cos(a), r * math.cos(th) * math.sin(a), r * math.sin(th) + CORE_BALL_Z))
    for k in range(seg):
        n = (k + 1) % seg
        for j in range(4):
            bm.faces.new([grid[0, k, j], grid[0, n, j], grid[0, n, j + 1], grid[0, k, j + 1]])
            bm.faces.new([grid[1, k, j + 1], grid[1, n, j + 1], grid[1, n, j], grid[1, k, j]])
        bm.faces.new([grid[0, k, 4], grid[0, n, 4], grid[1, n, 4], grid[1, k, 4]])
        bm.faces.new([grid[1, k, 0], grid[1, n, 0], grid[0, n, 0], grid[0, k, 0]])
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    me = bpy.data.meshes.new('husk')
    bm.to_mesh(me)
    bm.free()
    p = [smooth(_link_(me, 'glass'), 25)]
    for k in range(4):
        a = rng.uniform(0, 360)
        p.append(about(fin([(0.10, 2.66), (0.30, 2.60), (0.34 + rng.uniform(0, 0.1), 3.0 + rng.uniform(0, 0.25)), (0.22, 2.9)], 0.10, 'glass', bevel=0.0), a))
    return p


# --------------------------------------------------------------- the minion

def minion():
    """A hovering gun, its feet at the origin and +X its front: inside the
    upright cylinder a round must meet to hit one (`sim::consts::HIT_R` by its
    height), and filling most of its upper half, where one is shot. All
    shoulders over a keel, in slabs one outside the other, each shorter fore
    and aft than the last (a cylinder's plan), and no neck: what has a head on
    a body is a toy."""
    p = []

    def slab(points, y0, y1, material, bevel=0.014):
        for s in (-1, 1):
            p.append(fin(points, y1 - y0, material, bevel=bevel, at=s * (y0 + y1) / 2))

    # Its keel and hull, dark, under all the armour.
    p.append(fin([(-0.07, 0.34), (0.08, 0.34), (0.23, 0.66), (0.275, 0.98), (0.235, 1.03), (0.235, 1.17), (0.255, 1.22), (0.15, 1.40),
                  (-0.10, 1.44), (-0.27, 1.30), (-0.305, 1.0), (-0.22, 0.62)], 0.30, 'dark', bevel=0.012))
    # Its breast: two plates raked back from a ridge down the middle.
    for s in (-1, 1):
        plate = fin([(0.085, 0.36), (0.115, 0.36), (0.262, 0.66), (0.318, 0.985), (0.285, 1.02), (0.23, 0.68)], 0.150, 'side', bevel=0.012, at=s * 0.084)
        p.append(placed(plate, Matrix.Rotation(math.radians(-9 * s), 4, 'Z')))
        brow = fin([(0.20, 1.165), (0.318, 1.150), (0.300, 1.215), (0.17, 1.425), (-0.05, 1.475), (-0.05, 1.43), (0.13, 1.38)], 0.150, 'side', bevel=0.012, at=s * 0.084)
        p.append(placed(brow, Matrix.Rotation(math.radians(-9 * s), 4, 'Z')))
    p.append(fin([(0.10, 0.40), (0.13, 0.40), (0.285, 0.72), (0.338, 0.965), (0.30, 1.00)], 0.034, 'steel', bevel=0.006))
    # Its cheeks, and its shoulders over them: the broadest thing about it.
    slab([(0.0, 0.46), (0.10, 0.54), (0.225, 0.86), (0.235, 1.0), (0.05, 1.06), (-0.24, 1.04), (-0.22, 0.70), (-0.10, 0.50)], 0.13, 0.222, 'plate')
    slab([(0.225, 1.165), (0.245, 1.21), (0.12, 1.40), (-0.08, 1.43), (-0.225, 1.30), (-0.235, 1.13)], 0.13, 0.222, 'side')
    slab([(0.02, 0.80), (0.12, 0.90), (0.165, 1.10), (0.115, 1.33), (-0.03, 1.40), (-0.14, 1.32), (-0.165, 1.06), (-0.10, 0.86)], 0.21, 0.302, 'side', bevel=0.022)
    slab([(0.0, 0.93), (0.055, 0.97), (0.085, 1.10), (0.05, 1.23), (-0.05, 1.25), (-0.085, 1.10), (-0.05, 0.97)], 0.295, 0.318, 'dark', bevel=0.006)
    slab([(-0.028, 1.00), (0.018, 1.00), (0.028, 1.18), (-0.018, 1.18)], 0.31, 0.325, 'inlay', bevel=0.0)
    # A gun under each: two barrels out of one breech.
    for s in (-1, 1):
        p.append(block((0.21, 0.092, 0.135), (-0.015, s * 0.256, 0.755), 'dark', bevel=0.016))
        for z in (0.722, 0.79):
            p.append(pin((0.06, s * 0.256, z), (0.225, s * 0.250, z), 0.026, 'steel', verts=7))
            p.append(pin((0.185, s * 0.252, z), (0.238, s * 0.249, z), 0.034, 'dark', verts=7))
    # Its eye, deep under its brow: one lens in a slot of light.
    p.append(block((0.03, 0.30, 0.030), (0.238, 0, 1.095), 'inlay', bevel=0.0))
    p.append(cyl(0.066, 0.075, axis='x', at=(0.262, 0, 1.095), material='dark', verts=12, bevel=0.0))
    p.append(cyl(0.047, 0.05, axis='x', at=(0.284, 0, 1.095), material='inlay', verts=12, bevel=0.0))
    # What holds it up: a great thruster under its keel and two beside it.
    for x, y, k in ((0.0, 0.0, 1.0), (-0.05, 0.165, 0.62), (-0.05, -0.165, 0.62)):
        at = Matrix.Translation(Vector((x, y, 0.16 + 0.12 * (1 - k)))) @ Matrix.Diagonal((k, k, k, 1))
        p.append(placed(turned([(0.075, 0.0), (0.098, 0.0), (0.118, 0.07), (0.150, 0.20), (0.155, 0.28), (0.09, 0.33), (0.075, 0.10)], 10, 'dark', angle=22), at))
        # Its fire: down its throat, and in a band round its lip.
        p.append(placed(turned([(0.0, 0.02), (0.078, 0.02), (0.06, 0.05), (0.0, 0.05)], 10, 'inlay'), at))
        p.append(placed(turned([(0.112, 0.052), (0.124, 0.060), (0.134, 0.098), (0.124, 0.102)], 10, 'inlay'), at))
    p.append(block((0.10, 0.36, 0.07), (-0.05, 0, 0.40), 'dark', bevel=0.014))
    # Its back: a pack of vents, light in them, between two swept blades.
    p.append(fin([(-0.26, 0.74), (-0.30, 1.16), (-0.335, 1.10), (-0.32, 0.80)], 0.17, 'steel', bevel=0.01))
    for z in (0.86, 0.95, 1.04):
        p.append(block((0.02, 0.11, 0.030), (-0.332, 0, z), 'inlay', bevel=0.0, tilt=5))
    # (Swept flat: stood up, two blades were ears.)
    slab([(-0.12, 1.33), (0.03, 1.40), (-0.20, 1.515), (-0.315, 1.53), (-0.27, 1.40)], 0.115, 0.150, 'steel', bevel=0.007)
    p.append(block((0.16, 0.05, 0.05), (-0.17, 0, 1.415), 'steel', bevel=0.01, tilt=-18))
    return p


# --------------------------------------------------- shade, wear, the files

def corners(o, tree, dust=0.0):
    """Every corner of a piece: where it is, its normal, its colour and shade,
    its kind and wear; shared where all of that is the same."""
    me = o.data
    me.calc_loop_triangles()
    me.calc_normals_split()
    names = [m.name.split('.')[0] for m in me.materials]
    nv = len(me.vertices)
    normal = [v.normal.copy() for v in me.vertices]
    # How convex the skin is at each vertex.
    bend = [0.0] * nv
    count = [0] * nv
    for e in me.edges:
        a, b = e.vertices
        d = (me.vertices[b].co - me.vertices[a].co)
        ln = d.length + 1e-9
        bend[a] += -d.dot(normal[a]) / ln
        bend[b] += d.dot(normal[b]) / ln
        count[a] += 1
        count[b] += 1
    worn = [max(0.0, min(1.0, (bend[i] / max(count[i], 1) - 0.12) / 0.35)) for i in range(nv)]
    dirs = []
    for i in range(RAYS):
        z = (i + 0.5) / RAYS
        r = math.sqrt(1 - z * z)
        a = i * math.pi * (3 - math.sqrt(5))
        dirs.append((r * math.cos(a), r * math.sin(a), z))
    total = sum(d[2] for d in dirs)
    shade = {}

    def shaded(i, n):
        key = (i, round(n.x, 1), round(n.y, 1), round(n.z, 1))
        if key not in shade:
            t = n.orthogonal().normalized()
            b = n.cross(t)
            at = me.vertices[i].co + n * 0.006
            hit = 0.0
            for dx, dy, dz in dirs:
                loc, _, _, dist = tree.ray_cast(at, t * dx + b * dy + n * dz, REACH)
                if loc is not None:
                    hit += dz * (1.0 - dist / REACH)
            shade[key] = FLOOR + (1 - FLOOR) * max(0.0, 1.0 - hit / total * 1.15)
        return shade[key]

    verts, index, tris = [], {}, []
    for t in me.loop_triangles:
        kind = names[t.material_index]
        c = srgb(LOOKS[kind][0])
        row = []
        for li, vi in zip(t.loops, t.vertices):
            n = Vector(me.loops[li].normal).normalized()
            p = me.vertices[vi].co
            s = 1.0 if kind == 'inlay' else shaded(vi, n)
            w = worn[vi] if kind not in ('inlay', 'rubber', 'glass') else 0.0
            key = (round(p.x, 4), round(p.y, 4), round(p.z, 4), round(n.x, 2), round(n.y, 2), round(n.z, 2), kind)
            if key not in index:
                index[key] = len(verts)
                verts.append(((p.x, p.z, -p.y), (n.x, n.z, -n.y), (*c, s), (KINDS.index(kind) / KINDS_N, w)))
            row.append(index[key])
        if len(set(row)) == 3:
            tris.append(row)
    return verts, tris


def glb(path, verts, tris):
    """One mesh of one primitive: floats for where, bytes for the rest."""
    pos = np.array([v[0] for v in verts], '<f4')
    nrm = np.array([v[1] for v in verts], '<f4')
    nrm /= np.linalg.norm(nrm, axis=1, keepdims=True)
    col = np.round(np.clip(np.array([v[2] for v in verts]), 0, 1) * 65535).astype('<u2')
    uv = np.round(np.clip(np.array([v[3] for v in verts]), 0, 1) * 65535).astype('<u2')
    idx = np.array(tris, '<u2' if len(verts) < 65536 else '<u4').ravel()
    blob, views, accs = b'', [], []

    def put(a, comp, kind, target, norm=False, bounds_=False):
        nonlocal blob
        blob += b'\0' * (-len(blob) % 4)
        views.append({'buffer': 0, 'byteOffset': len(blob), 'byteLength': a.nbytes, 'target': target})
        acc = {'bufferView': len(views) - 1, 'componentType': comp, 'count': len(a), 'type': kind}
        if norm:
            acc['normalized'] = True
        if bounds_:
            acc['min'], acc['max'] = [float(x) for x in a.min(axis=0)], [float(x) for x in a.max(axis=0)]
        accs.append(acc)
        blob += a.tobytes()
        return len(accs) - 1

    attrs = {'POSITION': put(pos, 5126, 'VEC3', 34962, bounds_=True), 'NORMAL': put(nrm, 5126, 'VEC3', 34962),
             'COLOR_0': put(col, 5123, 'VEC4', 34962, norm=True), 'TEXCOORD_0': put(uv, 5123, 'VEC2', 34962, norm=True)}
    i = put(idx, 5123 if idx.dtype == np.dtype('<u2') else 5125, 'SCALAR', 34963)
    blob += b'\0' * (-len(blob) % 4)
    doc = {'asset': {'version': '2.0', 'generator': 'oneshot siege.py'}, 'scene': 0, 'scenes': [{'nodes': [0]}],
           'nodes': [{'mesh': 0}], 'meshes': [{'primitives': [{'attributes': attrs, 'indices': i}]}],
           'accessors': accs, 'bufferViews': views, 'buffers': [{'byteLength': len(blob)}]}
    js = json.dumps(doc, separators=(',', ':')).encode()
    js += b' ' * (-len(js) % 4)
    with open(path, 'wb') as f:
        f.write(struct.pack('<4sII', b'glTF', 2, 28 + len(js) + len(blob)))
        f.write(struct.pack('<I4s', len(js), b'JSON') + js + struct.pack('<I4s', len(blob), b'BIN\0') + blob)


def tree_of(standing, ground=True):
    """What a machine shades itself with: pieces, each where it stands."""
    verts, polys = [], []
    for o, m in standing:
        base = len(verts)
        verts.extend(m @ v.co for v in o.data.vertices)
        polys.extend([base + i for i in p.vertices] for p in o.data.polygons)
    if ground:
        b = len(verts)
        verts.extend(Vector(v) for v in ((-9, -9, 0), (9, -9, 0), (9, 9, 0), (-9, 9, 0)))
        polys.append([b, b + 1, b + 2, b + 3])
    return BVHTree.FromPolygons(verts, polys)


def joined(name, parts):
    o = join(parts, name=name)
    m = o.modifiers.new('weighted', 'WEIGHTED_NORMAL')
    m.keep_sharp = True
    bpy.ops.object.select_all(action='DESELECT')
    o.select_set(True)
    bpy.context.view_layer.objects.active = o
    bpy.ops.object.modifier_apply(modifier='weighted')
    return o


def turn_z(deg):
    return Matrix.Rotation(math.radians(deg), 4, 'Z')


def deliver(name, o, tree):
    os.makedirs(OUT, exist_ok=True)
    verts, tris = corners(o, tree)
    path = os.path.join(OUT, name + '.glb')
    glb(path, verts, tris)
    print(f'MODEL {name}: {len(tris)} tris, {len(verts)} verts, {os.path.getsize(path) / 1e3:.0f} kB')
    return len(tris)


def camera_sheet(standing, name, size, height, wide=1120, tall=680, views=((28, 8), (200, 24))):
    """The machine put together, from a player's eye and from over it."""
    s = bpy.context.scene
    s.render.engine = 'CYCLES'
    s.cycles.samples = 12
    s.cycles.use_denoising = False
    s.view_settings.view_transform = 'Standard'
    s.render.resolution_x = wide // len(views)
    s.render.resolution_y = tall
    w = bpy.data.worlds.get('w') or bpy.data.worlds.new('w')
    w.use_nodes = True
    w.node_tree.nodes['Background'].inputs['Color'].default_value = (0.45, 0.52, 0.62, 1)
    w.node_tree.nodes['Background'].inputs['Strength'].default_value = 0.8
    s.world = w
    for o in bpy.context.scene.objects:
        o.hide_render = True
    copies = []
    for o, m in standing:
        c = bpy.data.objects.new('c', o.data)
        s.collection.objects.link(c)
        c.matrix_world = m
        copies.append(c)
    bpy.ops.mesh.primitive_plane_add(size=30)
    g = bpy.context.object
    gm = bpy.data.materials.new('ground')
    gm.use_nodes = True
    gm.node_tree.nodes['Principled BSDF'].inputs['Base Color'].default_value = (0.32, 0.22, 0.15, 1)
    gm.node_tree.nodes['Principled BSDF'].inputs['Roughness'].default_value = 0.95
    g.data.materials.append(gm)
    # A person beside it, for its size.
    man = cyl(0.3, 1.8, axis='z', at=(0, 0, 0.9), material='rubber', verts=16)
    man.location = (size * 0.15, size * 0.62, 0)
    copies += [g, man]
    sun = bpy.data.objects.new('sun', bpy.data.lights.new('sun', 'SUN'))
    s.collection.objects.link(sun)
    sun.data.energy = 3.0
    sun.rotation_euler = (math.radians(48), math.radians(-12), math.radians(60))
    cam = bpy.data.objects.new('cam', bpy.data.cameras.new('cam'))
    s.collection.objects.link(cam)
    s.camera = cam
    cam.data.lens = 40
    files = []
    for i, (yaw, pitch) in enumerate(views):
        a, b = math.radians(yaw), math.radians(pitch)
        d = size * 2.1
        at = Vector((0, 0, height))
        cam.location = at + Vector((math.cos(a) * math.cos(b), math.sin(a) * math.cos(b), math.sin(b))) * d
        cam.rotation_euler = (at - cam.location).to_track_quat('-Z', 'Y').to_euler()
        f = os.path.join(SHEETS, f'{name}-{i}.png')
        s.render.filepath = f
        bpy.ops.render.render(write_still=True)
        files.append(f)
    for c in copies + [sun, cam]:
        bpy.data.objects.remove(c, do_unlink=True)
    print('SHEET', ' '.join(files))


def main():
    only = os.environ.get('SIEGE_ONLY', 'gen core minion').split()
    look = os.environ.get('SIEGE_SHEETS', '1') == '1'
    os.makedirs(SHEETS, exist_ok=True)
    scene()
    I = Matrix.Identity(4)
    if 'gen' in only:
        leg, body, head = joined('leg', gen_leg()), joined('body', gen_body()), joined('head', gen_head())
        shards, cell = joined('shards', gen_shards()), joined('cell', gen_cell())
        legs = [(leg, turn_z(120 * k)) for k in range(LEGS)]
        at = Matrix.Translation(Vector((0, 0, GEN_CELL_Z)))
        whole = legs + [(body, I), (head, I), (cell, at)]
        tree = tree_of(whole)
        n = deliver('gen_leg', leg, tree) * LEGS + deliver('gen_body', body, tree) + deliver('gen_head', head, tree)
        n += deliver('gen_cell', cell, tree_of([(cell, I)], ground=False))
        print('MODEL a generator:', n, 'tris')
        deliver('gen_shards', shards, tree_of(legs + [(body, I), (shards, I)]))
        if look:
            camera_sheet(whole, 'gen', 2.9, 1.5)
            camera_sheet(legs + [(body, I), (shards, I), (head, GEN_HANG)], 'gen-wreck', 2.9, 1.5)
    if 'core' in only:
        rib, body, crown = joined('rib', core_rib()), joined('cbody', core_body()), joined('crown', core_crown())
        half, husk = joined('half', core_half()), joined('husk', core_husk())
        ribs = [(rib, turn_z(90 * k)) for k in range(RIBS)]
        ball = sphere(0.6, at=(0, 0, 0), material='inlay', segments=24)
        at = Matrix.Translation(Vector((0, 0, CORE_BALL_Z)))
        tilt = Matrix.Rotation(math.radians(10), 4, 'X')
        halves = [(half, at @ tilt), (half, at @ tilt @ turn_z(180))]
        whole = ribs + [(body, I), (crown, I), (ball, at)]
        tree = tree_of(whole)
        n = deliver('core_rib', rib, tree) * RIBS + deliver('core_body', body, tree) + deliver('core_crown', crown, tree)
        n += deliver('core_half', half, tree_of([(half, I), (half, turn_z(180)), (ball, I)], ground=False)) * 2
        print('MODEL a core, its ball and shield aside:', n, 'tris')
        deliver('core_husk', husk, tree_of(ribs + [(body, I), (husk, I)]))
        if look:
            camera_sheet(whole + halves, 'core', 4.9, 2.3)
            camera_sheet([(rib, turn_z(90 * k) @ RIB_FALL[k]) for k in range(RIBS)] + [(body, I), (husk, I), (crown, CROWN_FALL)]
                         + [(half, m) for m in HALF_FALL], 'core-wreck', 4.9, 2.3)
    if 'minion' in only:
        m = joined('minion', minion())
        r = max(math.hypot(v.co.x, v.co.y) for v in m.data.vertices)
        print(f'MODEL minion reaches {r:.3f} m out')
        deliver('minion', m, tree_of([(m, I)]))
        if look:
            camera_sheet([(m, I)], 'minion', 1.7, 0.8, views=((35, 6), (160, 30)))


# How a wreck's pieces lie (`nodes.rs` has the same): the generator's head hung
# off its second leg, the core's ribs leaned out, its crown down in them, its
# split ring thrown.
def _hang(at, axis, deg, to):
    """Turned about a point, then moved."""
    c = Vector(at)
    return Matrix.Translation(Vector(to)) @ Matrix.Translation(c) @ Matrix.Rotation(math.radians(deg), 4, Vector(axis)) @ Matrix.Translation(-c)


GEN_HANG = turn_z(120) @ _hang((0, 0, 2.8), (0, 1, 0), 58, (0.36, 0, -0.27)) @ turn_z(-120)
RIB_FALL = [Matrix.Identity(4), _hang((1.9, 0, 0.1), (0, 1, 0), 15, (0, 0, 0)), Matrix.Identity(4), _hang((1.9, 0, 0.1), (0, 1, 0), 7, (0, 0, 0))]
CROWN_FALL = _hang((0, 0, 4.2), (1, 0, 0), 38, (0.0, 0.25, -0.62))
HALF_FALL = [_hang((0, 0, 0), (0.2, 1, 0), 14, (1.15, 0.9, 0.42)), _hang((0, 0, 0), (1, 0.4, 0), 62, (-0.2, -1.35, 0.75))]

main()
