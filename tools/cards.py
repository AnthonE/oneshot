#!/usr/bin/env python3
"""Siege's card pictures (`crates/client/src/cards.rs`), made by rule: ours,
no mesh, photograph or font of anybody's in them.

    tools/cards.py [name…]        # → crates/client/assets/cards/<name>{,-s}.jpg
    tools/cards.py --cut [name…]  # cut again from the last render

Each is a small scene built here and rendered in Blender 4.0 (Cycles on the
CPU, so it needs no display), then graded, given its bloom and cut with numpy
and Pillow to two sizes: the offer's picture, and a hand's slot's, which is
framed closer and sharpened, since the UI's pictures have no mips.

One family: dark steel on a near black ground, a white key from the upper
left, a hard rim and a glow behind in the card's one accent (`ACCENT`, the
same as `cards.rs`' `accent`), the subject on a diagonal and filling the
square. The render goes to traces/cards/, beside a sheet of all six at the
sizes they are seen.
"""

import math
import os
import random
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORK = os.path.join(ROOT, "traces", "cards")
OUT = os.path.join(ROOT, "crates", "client", "assets", "cards")

# Rendered this big, at this many samples a pixel; cut to these, px.
RENDER_PX = int(os.environ.get("CARDS_PX", "768"))
SAMPLES = int(os.environ.get("CARDS_SAMPLES", "96"))
BIG_PX = 320
SMALL_PX = 112
# How much of the frame's middle a hand's slot shows.
SMALL_CROP = 0.92

# Each card's one colour, sRGB.
ACCENT = {
    "grapple": (1.00, 0.52, 0.16),
    "rewind": (0.66, 0.47, 1.00),
    "bird": (0.55, 0.88, 1.00),
    "leap": (0.55, 0.92, 0.28),
    "shock": (1.00, 0.86, 0.22),
    "cloak": (0.16, 0.86, 0.74),
}


def linear(c):
    return tuple(x / 12.92 if x <= 0.04045 else ((x + 0.055) / 1.055) ** 2.4 for x in c)


# ---- in Blender ----------------------------------------------------------


def scene(name):
    import bmesh
    import bpy
    from mathutils import Euler, Matrix, Vector, noise

    rnd = random.Random(f"card {name}")
    acc = linear(ACCENT[name])
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    sc.cycles.device = "CPU"
    sc.cycles.samples = SAMPLES
    sc.cycles.use_denoising = False
    sc.cycles.max_bounces = 6
    sc.cycles.sample_clamp_indirect = 4.0
    sc.render.threads_mode = "FIXED"
    sc.render.threads = int(os.environ.get("CARDS_THREADS", "3"))
    sc.render.resolution_x = sc.render.resolution_y = RENDER_PX
    sc.render.image_settings.file_format = "PNG"
    sc.render.image_settings.color_depth = "16"
    sc.view_settings.view_transform = "Filmic"
    sc.view_settings.look = "High Contrast"
    world = bpy.data.worlds.new("w")
    sc.world = world
    world.use_nodes = True
    world.node_tree.nodes["Background"].inputs[0].default_value = (0.012, 0.014, 0.02, 1)

    # -- materials

    def mat(label, color, metal=0.0, rough=0.5, glow=0.0, glow_color=None, alpha=1.0, coat=0.0):
        m = bpy.data.materials.new(label)
        m.use_nodes = True
        b = m.node_tree.nodes["Principled BSDF"].inputs
        b["Base Color"].default_value = (*color, 1)
        b["Metallic"].default_value = metal
        b["Roughness"].default_value = rough
        b["Coat Weight"].default_value = coat
        if glow:
            b["Emission Color"].default_value = (*(glow_color or color), 1)
            b["Emission Strength"].default_value = glow
        b["Alpha"].default_value = alpha
        return m

    def worn(m, scale=6.0, low=0.22, high=0.5):
        """Scratched steel: its roughness by noise."""
        t = m.node_tree
        n = t.nodes.new("ShaderNodeTexNoise")
        n.inputs["Scale"].default_value = scale
        n.inputs["Detail"].default_value = 8
        co = t.nodes.new("ShaderNodeTexCoord")
        t.links.new(co.outputs["Object"], n.inputs["Vector"])
        r = t.nodes.new("ShaderNodeMapRange")
        r.inputs["To Min"].default_value = low
        r.inputs["To Max"].default_value = high
        t.links.new(n.outputs["Fac"], r.inputs["Value"])
        t.links.new(r.outputs["Result"], t.nodes["Principled BSDF"].inputs["Roughness"])
        return m

    steel = worn(mat("steel", (0.30, 0.32, 0.36), metal=1.0))
    dark = worn(mat("dark", (0.055, 0.06, 0.075), metal=0.7), low=0.3, high=0.6)
    edge = worn(mat("edge", (0.75, 0.78, 0.84), metal=1.0), low=0.12, high=0.3)
    hot = mat("hot", acc, glow=7.0)
    core = mat("core", (1, 1, 1), glow=14.0, glow_color=tuple(0.45 + 0.55 * x for x in acc))
    warm = mat("warm", acc, glow=2.2)

    # -- things

    def put(me, m, at=(0, 0, 0), rot=(0, 0, 0), scale=(1, 1, 1), smooth=True, parent=None):
        ob = bpy.data.objects.new(me.name, me)
        sc.collection.objects.link(ob)
        ob.location = at
        ob.rotation_euler = rot
        ob.scale = scale if hasattr(scale, "__len__") else (scale,) * 3
        if m is not None:
            me.materials.clear()
            me.materials.append(m)
        for p in me.polygons:
            p.use_smooth = smooth
        ob.parent = parent
        return ob

    def from_bm(make, label="m"):
        bm = bmesh.new()
        make(bm)
        me = bpy.data.meshes.new(label)
        bm.to_mesh(me)
        bm.free()
        return me

    def box(size, bevel=0.0, seg=3):
        def make(bm):
            bmesh.ops.create_cube(bm, size=1.0, matrix=Matrix.Diagonal((*size, 1)))
            if bevel:
                bmesh.ops.bevel(bm, geom=bm.edges[:], offset=bevel, segments=seg, affect="EDGES", profile=0.6)

        return from_bm(make)

    def cone(r1, r2, h, n=48):
        return from_bm(lambda bm: bmesh.ops.create_cone(bm, cap_ends=True, segments=n, radius1=r1, radius2=r2, depth=h))

    def ball(r, n=4):
        return from_bm(lambda bm: bmesh.ops.create_icosphere(bm, subdivisions=n, radius=r))

    def tube(points, radius, m, parent=None, cyclic=False, res=6):
        """A round bar along `points`, each (x, y, z[, its share of radius])."""
        cu = bpy.data.curves.new("tube", "CURVE")
        cu.dimensions = "3D"
        cu.bevel_depth = radius
        cu.bevel_resolution = res
        cu.use_fill_caps = True
        s = cu.splines.new("POLY")
        s.points.add(len(points) - 1)
        s.use_cyclic_u = cyclic
        s.use_smooth = True
        for p, q in zip(s.points, points):
            p.co = (*q[:3], 1)
            p.radius = q[3] if len(q) > 3 else 1.0
        cu.materials.append(m)
        ob = bpy.data.objects.new("tube", cu)
        sc.collection.objects.link(ob)
        ob.parent = parent
        return ob

    def empty(at=(0, 0, 0), rot=(0, 0, 0), scale=1.0):
        ob = bpy.data.objects.new("empty", None)
        sc.collection.objects.link(ob)
        ob.location, ob.rotation_euler, ob.scale = at, rot, (scale,) * 3
        return ob

    def aimed(d, twist=0.0):
        """The rotation that lays +Z along `d`."""
        return (Vector(d).to_track_quat("Z", "Y") @ Euler((0, 0, twist)).to_quaternion()).to_euler()

    def shard(length, wide, thick, tip=0.35):
        """A crystal blade along +Z from its root: six sides, two points."""

        def make(bm):
            ring = [
                bm.verts.new((wide * 0.5 * math.cos(a), thick * 0.5 * math.sin(a), length * tip))
                for a in (math.tau * i / 6 for i in range(6))
            ]
            a, b = bm.verts.new((0, 0, 0)), bm.verts.new((0, 0, length))
            for i in range(6):
                bm.faces.new((ring[i], ring[(i + 1) % 6], b))
                bm.faces.new((ring[(i + 1) % 6], ring[i], a))

        return from_bm(make, "shard")

    # -- the light and the camera, one for all

    def camera(at, look, lens=60, roll=0.0):
        cam = bpy.data.cameras.new("cam")
        ob = bpy.data.objects.new("cam", cam)
        sc.collection.objects.link(ob)
        ob.location = at
        q = (Vector(look) - Vector(at)).to_track_quat("-Z", "Y") @ Euler((0, 0, roll)).to_quaternion()
        ob.rotation_euler = q.to_euler()
        cam.lens = lens
        cam.sensor_width = 36
        sc.camera = ob
        return ob

    def lamp(at, look, power, color, size):
        li = bpy.data.lights.new("lamp", "AREA")
        li.energy, li.color, li.size = power, color, size
        ob = bpy.data.objects.new("lamp", li)
        sc.collection.objects.link(ob)
        ob.location = at
        ob.rotation_euler = aimed(Vector(at) - Vector(look))
        ob.visible_camera = False
        return ob

    def studio(cam, look=(0, 0, 0), key=260, rim=520, back=1.0, back_at=(0.0, 0.0), back_size=2.6):
        """The key from the upper left, the accent's rim from behind on both
        sides, and the glow on the ground behind."""
        m = cam.matrix_world.copy() if False else Matrix.LocRotScale(cam.location, cam.rotation_euler, None)
        right, up, to = (m.to_3x3() @ Vector(v) for v in ((1, 0, 0), (0, 1, 0), (0, 0, 1)))
        c = Vector(look)
        lamp(c - right * 3.2 + up * 3.6 + to * 3.4, c, key, (1.0, 0.97, 0.93), 1.4)
        lamp(c + right * 3.4 + up * 0.8 - to * 2.4, c, rim, acc, 1.1)
        lamp(c - right * 3.0 - up * 1.6 - to * 2.6, c, rim * 0.7, acc, 1.1)
        lamp(c + up * 4.0 - to * 1.6, c, rim * 0.35, (0.8, 0.88, 1.0), 1.0)
        # The ground behind: its glow falls off from the subject.
        g = bpy.data.materials.new("back")
        g.use_nodes = True
        t = g.node_tree
        t.nodes.clear()
        o = t.nodes.new("ShaderNodeOutputMaterial")
        e = t.nodes.new("ShaderNodeEmission")
        co = t.nodes.new("ShaderNodeTexCoord")
        ln = t.nodes.new("ShaderNodeVectorMath")
        ln.operation = "LENGTH"
        ramp = t.nodes.new("ShaderNodeValToRGB")
        el = ramp.color_ramp.elements
        el[0].position, el[0].color = 0.0, (*(x * 0.42 for x in acc), 1)
        el[1].position, el[1].color = 1.0, (0.004, 0.005, 0.009, 1)
        mid = el.new(0.42)
        mid.color = (*(x * 0.085 + 0.004 for x in acc), 1)
        div = t.nodes.new("ShaderNodeMath")
        div.operation = "DIVIDE"
        div.inputs[1].default_value = back_size
        t.links.new(co.outputs["Object"], ln.inputs[0])
        t.links.new(ln.outputs["Value"], div.inputs[0])
        t.links.new(div.outputs[0], ramp.inputs[0])
        t.links.new(ramp.outputs[0], e.inputs[0])
        e.inputs[1].default_value = back
        t.links.new(e.outputs[0], o.inputs[0])
        me = from_bm(lambda bm: bmesh.ops.create_grid(bm, x_segments=1, y_segments=1, size=14))
        ob = put(me, g, c - to * 4.5 + right * back_at[0] + up * back_at[1])
        ob.rotation_euler = aimed(to)
        ob.visible_shadow = False
        ob.visible_diffuse = ob.visible_glossy = False

    def streaks(n, start, along, spread, length, radius, m):
        """Thin lines of speed, all one way."""
        along = Vector(along).normalized()
        side = along.orthogonal().normalized()
        other = along.cross(side)
        for _ in range(n):
            a, r = rnd.uniform(0, math.tau), spread * (0.35 + 0.65 * rnd.random())
            p = Vector(start) + side * math.cos(a) * r + other * math.sin(a) * r + along * rnd.uniform(-1.5, 1.5)
            ln = length * rnd.uniform(0.4, 1.0)
            k = radius * rnd.uniform(0.5, 1.0)
            tube([(*(p + along * ln * u), math.sin(math.pi * u) ** 0.5 + 0.02) for u in (0, 0.2, 0.5, 0.8, 1)], k, m, res=2)

    # -- the six

    if name == "grapple":
        # A four-armed barbed hook thrown up and to the right, its line taut
        # back to the lower left corner.
        # Two of its arms lie nearly in the picture, two come out of it.
        way = Vector((0.72, -0.34, 0.76)).normalized()
        flat = way.cross(Vector((0, 1, 0))).normalized()
        turn = Matrix((flat, way.cross(flat), way)).transposed()
        root = empty(at=(0.30, 0, 0.34), rot=(turn @ Matrix.Rotation(math.radians(16), 3, "Z")).to_euler(), scale=1.24)
        put(cone(0.115, 0.095, 1.1), steel, (0, 0, -0.12), parent=root)
        put(cone(0.17, 0.17, 0.2, 8), dark, (0, 0, -0.52), parent=root, smooth=False)
        put(cone(0.18, 0.18, 0.05), hot, (0, 0, -0.38), parent=root)
        put(cone(0.18, 0.13, 0.34, 8), dark, (0, 0, 0.42), parent=root, smooth=False)
        put(cone(0.13, 0.0, 0.42, 8), edge, (0, 0, 0.78), parent=root, smooth=False)
        for k in range(4):
            arm = empty(rot=(0, 0, math.tau * k / 4))
            arm.parent = root
            # Out of the head, over, and back down to its point.
            pts = []
            for i in range(25):
                u = i / 24
                a = math.radians(-58 + 172 * u)
                pts.append((0.42 + 0.46 * math.sin(a), 0, 0.12 + 0.44 * math.cos(a), 1.0 - 0.35 * u))
            tube(pts, 0.098, edge, parent=arm)
            tube([(x + 0.012, 0, z + 0.1, 0.4 + 0.6 * math.sin(math.pi * i / 14)) for i, (x, _, z, _) in enumerate(pts[4:19])], 0.022, hot, parent=arm)
            x, _, z, _ = pts[-1]
            d = Vector((pts[-1][0] - pts[-3][0], 0, pts[-1][2] - pts[-3][2])).normalized()
            put(cone(0.15, 0.0, 0.50, 4), edge, (x + d.x * 0.18, 0, z + d.z * 0.18), aimed(d), parent=arm, smooth=False)
            # The barb, back from the point on its inside.
            back = (Vector((-d.x, 0, -d.z)) + Vector((-0.75, 0, 0.1))).normalized()
            put(cone(0.07, 0.0, 0.36, 4), edge, (x + back.x * 0.1, 0, z + back.z * 0.1), aimed(back), parent=arm, smooth=False)
        # The line: three strands laid round each other.
        for s in range(3):
            pts = []
            for i in range(420):
                u = i / 419
                a = math.tau * (s / 3 + u * 26)
                pts.append((0.036 * math.cos(a), 0.036 * math.sin(a), -0.6 - 5.2 * u))
            tube(pts, 0.036, steel if s else edge, parent=root, res=3)
        put(from_bm(lambda bm: bmesh.ops.create_uvsphere(bm, u_segments=24, v_segments=12, radius=0.1)), steel, (0, 0, -0.62), parent=root)
        streaks(22, (0.0, 1.6, 0.0), way, 1.7, 1.2, 0.009, warm)
        cam = camera((0.6, -6.2, 0.9), (0.12, 0, 0.12), lens=62)
        studio(cam, back=1.15, back_at=(0.5, 0.5), key=420)

    elif name == "leap":
        # A pair of heavy boots straight off a burst of light, toes down.
        def boot(at, rot, side):
            r = empty(at=at, rot=rot, scale=1.0)
            put(box((0.40, 0.92, 0.13), 0.05), dark, (0, -0.16, 0.02), parent=r)
            for i in range(6):
                put(box((0.42, 0.075, 0.07), 0.015), dark, (0, -0.54 + i * 0.15, -0.06), parent=r)
            # The foot: a last lofted heel to toe.
            def foot(bm):
                rows = []
                for i in range(13):
                    u = i / 12
                    y = 0.30 - 0.90 * u
                    w = 0.17 + 0.045 * math.sin(math.pi * min(1, u * 1.1)) - 0.10 * max(0, u - 0.82) / 0.18
                    h = 0.42 - 0.24 * min(1.0, u / 0.7) ** 1.2 - 0.09 * max(0, u - 0.8) / 0.2
                    rows.append([
                        bm.verts.new((w * math.copysign(abs(math.cos(a)) ** 0.7, math.cos(a)), y, 0.08 + h * abs(math.sin(a)) ** 0.75))
                        for a in (math.pi * j / 12 for j in range(13))
                    ])
                for p, q in zip(rows, rows[1:]):
                    for j in range(12):
                        bm.faces.new((p[j], p[j + 1], q[j + 1], q[j]))
                bm.faces.new(rows[0])
                bm.faces.new(rows[-1][::-1])
                bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
            put(from_bm(foot), steel, parent=r)
            put(box((0.40, 0.24, 0.17), 0.06), edge, (0, -0.53, 0.13), parent=r)
            # The shaft, its plates and its two bands.
            put(cone(0.20, 0.27, 1.0, 40), dark, (0, 0.13, 0.86), parent=r)
            put(box((0.30, 0.14, 0.74), 0.06), steel, (0, -0.10, 0.90), (math.radians(4), 0, 0), parent=r)
            put(box((0.24, 0.10, 0.22), 0.04), edge, (0, -0.14, 1.12), (math.radians(4), 0, 0), parent=r)
            for z, w in ((0.52, 0.235), (0.98, 0.262)):
                put(cone(w, w + 0.012, 0.085, 40), steel, (0, 0.13, z), parent=r)
            put(cone(0.285, 0.285, 0.07, 40), edge, (0, 0.13, 1.36), parent=r)
            put(box((0.04, 0.30, 0.05), 0.01), hot, (side * 0.205, 0.05, 0.22), parent=r)
            put(box((0.03, 0.05, 0.5), 0.01), hot, (side * 0.255, 0.10, 0.80), (0, side * math.radians(4), 0), parent=r)
            # What throws it: a flame off the sole.
            for y in (-0.42, 0.12):
                put(cone(0.0, 0.115, 0.62, 24), core, (0, y, -0.38), parent=r)
                put(cone(0.0, 0.19, 1.05, 24), veil, (0, y, -0.55), parent=r)

        veil = mat("veil", acc, glow=1.8, alpha=0.35)
        turn = math.radians(-52)
        boot((-0.42, 0.15, 0.32), (math.radians(26), 0, turn), -1)
        boot((0.42, -0.25, -0.02), (math.radians(16), 0, turn), 1)
        # The burst under them: rings on the ground and its rays.
        for r, z, k in ((0.75, -1.22, 0.05), (1.25, -1.22, 0.032), (1.8, -1.22, 0.02)):
            tube([(r * math.cos(a), r * math.sin(a), z) for a in (math.tau * i / 96 for i in range(96))], k, core if r < 1 else hot, cyclic=True)
        for i in range(46):
            a = math.tau * (i + rnd.random() * 0.6) / 46
            r0, ln = 0.8 + 0.3 * rnd.random(), rnd.uniform(0.4, 1.5)
            up = rnd.uniform(0.05, 0.55)
            p, d = Vector((math.cos(a) * r0, math.sin(a) * r0, -1.2)), Vector((math.cos(a), math.sin(a), up)).normalized()
            put(shard(ln, 0.05, 0.05, 0.25), hot, p, aimed(d), smooth=False)
        for _ in range(60):
            a, r = rnd.uniform(0, math.tau), rnd.uniform(0.4, 1.9)
            s = rnd.uniform(0.02, 0.07)
            put(ball(s, 1), dark if rnd.random() < 0.6 else warm, (r * math.cos(a), r * math.sin(a), -1.2 + rnd.random() ** 2 * 1.6), smooth=False)
        floor = mat("floor", (0.03, 0.032, 0.04), metal=0.2, rough=0.35)
        put(from_bm(lambda bm: bmesh.ops.create_circle(bm, cap_ends=True, radius=3.2, segments=64)), floor, (0, 0, -1.28))
        cam = camera((0.0, -6.6, 0.35), (0.0, 0, 0.1), lens=64)
        studio(cam, back=1.1, back_at=(0, -0.7), key=330)

    elif name == "rewind":
        # A dial seen from the side a little, its hand swept back through
        # its own ghosts.
        root = empty(rot=(math.radians(90 - 8), math.radians(4), math.radians(-24)))
        put(cone(1.52, 1.52, 0.14, 96), dark, (0, 0, -0.12), parent=root)
        for r, k, m in ((1.55, 0.085, steel), (1.36, 0.022, warm)):
            tube([(r * math.cos(a), r * math.sin(a), 0) for a in (math.tau * i / 128 for i in range(128))], k, m, parent=root, cyclic=True)
        for i in range(12):
            a = math.tau * i / 12
            big = i % 3 == 0
            ln = 0.30 if big else 0.17
            put(box((ln, 0.10 if big else 0.055, 0.07), 0.015), edge if big else steel,
                ((1.24 - ln / 2) * math.cos(a), (1.24 - ln / 2) * math.sin(a), 0.0), (0, 0, a), parent=root)

        def hand(a, m, k=1.0, z=0.1):
            def make(bm):
                pts = [(-0.24, 0.0), (-0.10, 0.075), (0.78, 0.062), (0.82, 0.15), (1.18, 0.0), (0.82, -0.15), (0.78, -0.062), (-0.10, -0.075)]
                top = [bm.verts.new((x, y * k, 0.03)) for x, y in pts]
                bot = [bm.verts.new((x, y * k, -0.03)) for x, y in pts]
                bm.faces.new(top)
                bm.faces.new(bot[::-1])
                for i in range(len(pts)):
                    j = (i + 1) % len(pts)
                    bm.faces.new((bot[i], bot[j], top[j], top[i]))
            put(from_bm(make), m, (0, 0, z), (0, 0, a), parent=root, smooth=False)

        now = math.radians(128)
        hand(now, core, 1.1, 0.16)
        ghosts = 9
        for i in range(1, ghosts + 1):
            u = i / ghosts
            g = mat(f"ghost{i}", acc, glow=3.2 * (1 - u) ** 1.3 + 0.35, alpha=0.62 * (1 - u) + 0.10)
            hand(now - math.radians(14 + 13.5 * i), g, 1.0 - 0.25 * u, 0.13 - 0.012 * i)
        put(cone(0.17, 0.13, 0.2, 48), steel, (0, 0, 0.2), parent=root)
        put(cone(0.07, 0.05, 0.06, 32), core, (0, 0, 0.32), parent=root)
        # Which way it went: an arc outside the dial with its head.
        arc = [math.radians(20 + 118 * i / 48) for i in range(49)]
        tube([(1.86 * math.cos(a), 1.86 * math.sin(a), 0.05, 0.25 + 0.75 * i / 48) for i, a in enumerate(arc)], 0.055, hot, parent=root)
        a = arc[-1]
        put(cone(0.19, 0.0, 0.40, 3), hot, (1.86 * math.cos(a + 0.09), 1.86 * math.sin(a + 0.09), 0.05),
            aimed((-math.sin(a + 0.1), math.cos(a + 0.1), 0)), parent=root, smooth=False)
        cam = camera((0, -7.6, 0.5), (0, 0, 0.12), lens=62)
        studio(cam, back=1.0, key=300, back_at=(-0.4, 0.3))

    elif name == "shock":
        # A ring of force going out over the ground from one blow, and what
        # stood in it going with it.
        floor = mat("floor", (0.045, 0.045, 0.05), metal=0.3, rough=0.42)

        def ground(bm):
            bmesh.ops.create_grid(bm, x_segments=170, y_segments=170, size=5.0)
            for v in bm.verts:
                r = v.co.to_2d().length
                v.co.z = 0.05 * noise.noise(v.co * 1.7) + 0.16 * math.exp(-((r - 1.32) / 0.16) ** 2) - 0.14 * math.exp(-((r / 0.7) ** 2))

        put(from_bm(ground), floor, smooth=False)
        # The wall of it: a crown of blades leaning out, over a bright ring.
        for k, (r, thick, m) in enumerate(((1.45, 0.075, core), (1.62, 0.03, hot), (2.25, 0.016, warm))):
            pts = []
            for i in range(160):
                a = math.tau * i / 160
                w = r * (1 + 0.018 * noise.noise(Vector((math.cos(a) * 4, math.sin(a) * 4, k * 3.1))))
                pts.append((w * math.cos(a), w * math.sin(a), 0.2 - 0.05 * k))
            tube(pts, thick, m, cyclic=True)
        blade = mat("blade", acc, glow=2.6, alpha=0.75)
        for i in range(72):
            a = math.tau * (i + 0.5 * rnd.random()) / 72
            d = Vector((math.cos(a), math.sin(a), rnd.uniform(0.25, 0.95))).normalized()
            ln = rnd.uniform(0.35, 1.0) * (1.25 if i % 6 == 0 else 0.8)
            put(shard(ln, 0.11, 0.03, 0.2), blade, (1.42 * math.cos(a), 1.42 * math.sin(a), 0.16), aimed(d, a), smooth=False)
        # The blow's own middle, a post of light.
        put(cone(0.24, 0.0, 2.0, 32), core, (0, 0, 0.95))
        put(cone(0.40, 0.0, 1.1, 32), mat("veil", acc, glow=2.0, alpha=0.4), (0, 0, 0.55))
        put(ball(0.27, 3), core, (0, 0, 0.08))
        # Thrown things: slabs, spinning out and up.
        for i in range(30):
            a = math.tau * (i + rnd.random()) / 30
            r = rnd.uniform(1.8, 2.9)
            s = rnd.uniform(0.09, 0.27)
            put(box((s, s * 0.75, s * 0.4), s * 0.05, 1), steel if i % 2 else dark,
                (r * math.cos(a), r * math.sin(a), rnd.uniform(0.35, 1.5)), [rnd.uniform(0, 6) for _ in range(3)], smooth=False)
        cam = camera((0.0, -6.2, 3.5), (0.0, 0, 0.28), lens=50, roll=math.radians(-7))
        studio(cam, back=0.7, key=150, rim=380, back_at=(0, 1.2))

    elif name == "cloak":
        # A helmeted soldier, solid on one side and blowing away on the other:
        # plates over a suit, each its own body, cut fine enough to crumble.
        bm = bmesh.new()

        def fine(verts):
            """`verts`' faces cut till no edge is longer than a crumb."""
            faces = {f for v in verts for f in v.link_faces}
            for _ in range(7):
                faces = set(bmesh.ops.triangulate(bm, faces=list(faces))["faces"])
                long = [e for e in {e for f in faces for e in f.edges} if e.calc_length() > 0.05]
                if not long:
                    break
                near = {f for e in long for f in e.link_faces}
                new = bmesh.ops.subdivide_edges(bm, edges=long, cuts=1)["geom"]
                faces = {f for f in faces if f.is_valid} | near | {g for g in new if isinstance(g, bmesh.types.BMFace)}
                faces = {f for f in faces if f.is_valid}

        def sph(at, s):
            fine(bmesh.ops.create_icosphere(bm, subdivisions=4, radius=1.0, matrix=Matrix.Translation(at) @ Matrix.Diagonal((*s, 1)))["verts"])

        def plate(at, size, bevel=0.05, tilt=0.0, foot=1.0):
            """A bevelled block, leaning `tilt` out, its foot that share as wide."""
            vs = bmesh.ops.create_cube(bm, size=1.0)["verts"]
            for v in vs:
                if v.co.z < 0:
                    v.co.x *= foot
            m = Matrix.Translation(at) @ Matrix.Rotation(math.radians(tilt), 4, "Y") @ Matrix.Diagonal((*size, 1))
            bmesh.ops.transform(bm, matrix=m, verts=vs)
            out = bmesh.ops.bevel(bm, geom=list({e for v in vs for e in v.link_edges}), offset=bevel, segments=2, affect="EDGES", profile=0.6)
            fine(out["verts"])

        # The helmet: a dome, a brow, a jaw drawn in to the chin, its vents.
        sph((0, 0.03, 1.06), (0.42, 0.48, 0.47))
        plate((0, -0.10, 1.24), (0.80, 0.78, 0.10), 0.04, foot=1.06)
        plate((0, -0.17, 0.78), (0.62, 0.64, 0.26), 0.08, foot=0.62)
        plate((0, -0.47, 0.72), (0.20, 0.10, 0.18), 0.03)
        for s in (-1, 1):
            plate((s * 0.42, 0.02, 0.98), (0.09, 0.30, 0.34), 0.03)
        # The suit under the plates, the collar, the chest and the belly.
        sph((0, 0.06, 0.45), (0.25, 0.25, 0.32))
        sph((0, 0.08, -0.10), (0.74, 0.34, 0.52))
        sph((0, 0.08, -0.85), (0.50, 0.30, 0.85))
        plate((0, -0.02, 0.44), (0.76, 0.60, 0.15), 0.05, foot=1.2)
        for s in (-1, 1):
            plate((s * 0.29, -0.17, 0.06), (0.54, 0.44, 0.50), 0.09, foot=0.86)
            plate((s * 0.17, -0.19, -0.42), (0.31, 0.36, 0.24), 0.05, foot=0.92)
            plate((s * 0.16, -0.18, -0.72), (0.29, 0.36, 0.24), 0.05, foot=0.92)
            # The shoulder: two plates, one over the other; the arm.
            plate((s * 0.88, 0.0, 0.22), (0.60, 0.64, 0.20), 0.07, tilt=s * 24, foot=1.12)
            plate((s * 0.96, 0.0, 0.03), (0.46, 0.56, 0.20), 0.06, tilt=s * 16)
            sph((s * 0.93, 0.03, -0.25), (0.19, 0.21, 0.42))
            plate((s * 1.00, -0.03, -0.78), (0.36, 0.42, 0.62), 0.08, foot=0.80)

        def gone(p):
            """How far into the going side `p` is: 0 whole, 1 gone."""
            return (p.x + 0.10 + 0.55 * noise.noise(p * 2.3) + 0.22 * noise.noise(p * 7.0) - 0.10 * p.z) / 0.62

        cells = []
        lost = []
        for f in bm.faces:
            c = f.calc_center_median()
            if gone(c) > 0.42:
                lost.append(f)
                if rnd.random() < 0.30:
                    cells.append((c.copy(), f.normal.copy()))
        bmesh.ops.delete(bm, geom=lost, context="FACES")
        # The lip of what is left burns.
        rimv = {v for e in bm.edges if e.is_boundary for v in e.verts}
        me = bpy.data.meshes.new("body")
        bm.to_mesh(me)
        me.use_auto_smooth = True
        me.auto_smooth_angle = math.radians(32)
        lip = [v.co.copy() for v in rimv]
        bm.free()
        suit = worn(mat("suit", (0.15, 0.17, 0.21), metal=0.75, coat=0.4), low=0.25, high=0.5)
        nodes = suit.node_tree
        nodes.nodes["Principled BSDF"].inputs["Coat Roughness"].default_value = 0.15
        put(me, suit)
        lipme = ball(0.017, 1)
        lipme.materials.append(core)
        for p in lip:
            if rnd.random() < 0.35:
                o = bpy.data.objects.new("lip", lipme)
                sc.collection.objects.link(o)
                o.location = p
        # What has gone, as chips carried off to the side.
        chip = [box((1, 1, 1), 0.0) for _ in range(3)]
        for c, m in zip(chip, (warm, hot, steel)):
            c.materials.append(m)
        for p, n in cells:
            g = min(max(gone(p) - 0.42, 0.0), 1.6)
            keep = math.exp(-1.7 * g)
            if rnd.random() > 0.25 + 0.75 * keep:
                continue
            o = bpy.data.objects.new("chip", rnd.choices(chip, (5, 3, 3))[0])
            sc.collection.objects.link(o)
            o.location = p + n * 0.03 * rnd.random() + Vector((g * 0.55 * rnd.random(), 0, g * 0.18 * rnd.uniform(-0.3, 1.0)))
            o.scale = [rnd.uniform(0.018, 0.05) * (0.35 + 0.65 * keep)] * 3
            o.rotation_euler = [rnd.uniform(0, 6) for _ in range(3)] if g > 0.3 else (0, 0, 0)
        # The visor: a band across the helmet, on the side still here.
        def visor(bm):
            rows = []
            for i in range(25):
                a = math.radians(-198 + 126 * i / 24)
                rows.append([bm.verts.new((0.455 * math.cos(a), 0.535 * math.sin(a), z)) for z in (0.95, 1.17)])
            for p, q in zip(rows, rows[1:]):
                if gone(p[0].co) < 0.42:
                    bm.faces.new((p[0], q[0], q[1], p[1]))
        put(from_bm(visor), mat("visor", acc, glow=4.5))
        turn = math.radians(20)
        cam = camera((6.3 * math.sin(-turn), -6.3 * math.cos(turn), 0.75), (0.10, 0, 0.18), lens=66)
        studio(cam, back=0.9, key=420, rim=620, back_at=(-0.2, 0.4))

    elif name == "bird":
        # A bird of ice, wings up at the top of a beat, coming at us.
        ice = bpy.data.materials.new("ice")
        ice.use_nodes = True
        b = ice.node_tree.nodes["Principled BSDF"].inputs
        b["Base Color"].default_value = (0.42, 0.74, 0.95, 1)
        b["Roughness"].default_value = 0.10
        b["Transmission Weight"].default_value = 0.35
        b["IOR"].default_value = 1.31
        b["Emission Color"].default_value = (0.16, 0.50, 0.85, 1)
        b["Emission Strength"].default_value = 0.10
        b["Coat Weight"].default_value = 0.6
        frost = mat("frost", (0.86, 0.95, 1.0), rough=0.3, glow=0.12, glow_color=(0.5, 0.8, 1.0))
        root = empty(at=(0.10, 0, -0.28), rot=(math.radians(-10), math.radians(-10), math.radians(20)), scale=1.02)
        # Facing -Y. Its body a long cut stone, the neck and head before it.
        def stone(rows, m, sides=7, jag=0.06):
            """Lofted through (y, z, half width, half height), cut in facets."""
            def make(bm):
                rings = []
                for i, (y, z, w, h) in enumerate(rows):
                    rings.append([
                        bm.verts.new((w * math.cos(a) * (1 + rnd.uniform(-jag, jag)), y, z + h * math.sin(a) * (1 + rnd.uniform(-jag, jag))))
                        for a in (math.tau * (j + 0.5 * (i % 2)) / sides for j in range(sides))
                    ])
                for p, q in zip(rings, rings[1:]):
                    for j in range(sides):
                        k = (j + 1) % sides
                        bm.faces.new((p[j], p[k], q[j]))
                        bm.faces.new((p[k], q[k], q[j]))
                bm.faces.new(rings[0][::-1])
                bm.faces.new(rings[-1])
                bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
            put(from_bm(make), m, parent=root, smooth=False)

        stone([(-1.02, 0.40, 0.05, 0.05), (-0.90, 0.43, 0.17, 0.17), (-0.70, 0.40, 0.20, 0.20), (-0.50, 0.26, 0.17, 0.19),
               (-0.22, 0.08, 0.31, 0.33), (0.18, 0.0, 0.33, 0.31), (0.62, -0.03, 0.19, 0.17), (0.95, -0.02, 0.06, 0.05)], ice)
        put(cone(0.095, 0.0, 0.42, 5), frost, (0, -1.17, 0.36), aimed((0, -1, -0.28)), parent=root, smooth=False)
        for s in (-1, 1):
            put(ball(0.045, 1), core, (s * 0.145, -0.90, 0.47), parent=root, smooth=False)
            put(shard(0.34, 0.09, 0.05), frost, (s * 0.06, -0.74, 0.55), aimed((s * 0.25, 0.8, 0.55)), parent=root, smooth=False)
            # The wing: an arm of two bones, and blades fanned off it.
            j0, j1, j2 = Vector((s * 0.20, -0.12, 0.14)), Vector((s * 0.78, -0.30, 0.88)), Vector((s * 1.38, -0.02, 1.52))
            for p, q, w in ((j0, j1, 0.23), (j1, j2, 0.17)):
                d = q - p
                put(shard(d.length * 1.1, w, w * 0.6, 0.3), frost, p, aimed(d), parent=root, smooth=False)
            n = 15
            for row, (reach, wide, m) in enumerate(((1.0, 0.23, ice), (0.52, 0.17, frost))):
                for i in range(n):
                    u = i / (n - 1)
                    p = j0.lerp(j1, u / 0.45) if u < 0.45 else j1.lerp(j2, (u - 0.45) / 0.55)
                    # From straight back at the body to out along the arm.
                    a = math.radians(4 + 72 * u ** 1.25)
                    d = Vector((s * math.sin(a), math.cos(a) * 0.80, -0.55 * math.cos(a) + 0.42 * math.sin(a) * u))
                    ln = (0.62 + 0.92 * u - 0.18 * u * u) * reach * rnd.uniform(0.93, 1.07)
                    put(shard(ln, wide * (1.0 - 0.25 * u), 0.05, 0.4), m, p + Vector((0, -0.02 * row, 0.04 * row)), aimed(d, rnd.uniform(-0.25, 0.25)), parent=root, smooth=False)
        for i in range(7):
            a = math.radians(-36 + 12 * i)
            put(shard(1.15 - 0.10 * abs(i - 3), 0.19, 0.05, 0.6), ice if i % 2 else frost, (0, 0.72, -0.02),
                aimed((math.sin(a), math.cos(a), -0.12), 0.1), parent=root, smooth=False)
        # What it sheds.
        for _ in range(70):
            p = Vector((rnd.gauss(0, 1.3), rnd.uniform(0.2, 2.4), rnd.gauss(-0.1, 0.9)))
            put(shard(rnd.uniform(0.05, 0.2), 0.05, 0.03), rnd.choice((frost, hot, ice)), p, [rnd.uniform(0, 6) for _ in range(3)], smooth=False)
        cam = camera((0.0, -7.0, -0.9), (0.02, 0, 0.42), lens=62)
        studio(cam, back=1.25, key=700, rim=420, back_at=(0, 0.3), back_size=2.8)

    sc.render.filepath = os.path.join(WORK, f"{name}.png")
    bpy.ops.render.render(write_still=True)


# ---- the cut -------------------------------------------------------------


def cut(name):
    import numpy as np
    from PIL import Image, ImageFilter

    im = Image.open(os.path.join(WORK, f"{name}.png"))
    a = np.asarray(im).astype(np.float32)[..., :3]
    a /= 65535.0 if a.max() > 255 else 255.0

    def blurred(x, r):
        k = np.arange(-int(3 * r) - 1, int(3 * r) + 2)
        k = np.exp(-0.5 * (k / r) ** 2)
        k /= k.sum()
        for axis in (0, 1):
            x = np.apply_along_axis(np.convolve, axis, x, k, mode="same")
        return x

    # The bloom: what is bright, spread at three widths.
    n = a.shape[0]
    bright = np.clip(a - 0.62, 0, 1) * 1.6
    for r, k in ((0.008, 0.45), (0.025, 0.35), (0.075, 0.30)):
        a = a + k * blurred(bright, r * n)
    # The corners darker, so a card has an edge on any ground.
    y, x = np.mgrid[0:n, 0:n] / (n - 1) * 2 - 1
    d = np.sqrt(x * x + y * y)[..., None]
    a = a * (1 - 0.55 * np.clip((d - 0.75) / 0.65, 0, 1) ** 1.5)
    a = np.clip(a, 0, 1)
    a = a + 0.10 * (a - 0.35) * (a > 0.02)
    full = Image.fromarray((np.clip(a, 0, 1) * 255 + 0.5).astype(np.uint8))
    os.makedirs(OUT, exist_ok=True)
    big = full.resize((BIG_PX, BIG_PX), Image.LANCZOS).filter(ImageFilter.UnsharpMask(0.8, 60, 0))
    big.save(os.path.join(OUT, f"{name}.jpg"), quality=90, subsampling=0, optimize=True)
    m = round(n * (1 - SMALL_CROP) / 2)
    small = full.crop((m, m, n - m, n - m)).resize((SMALL_PX, SMALL_PX), Image.LANCZOS)
    small = small.filter(ImageFilter.UnsharpMask(1.2, 90, 0))
    small.save(os.path.join(OUT, f"{name}-s.jpg"), quality=90, subsampling=0, optimize=True)


def sheet():
    """All there are at the sizes they are seen: 150 px, 56 and 30."""
    from PIL import Image

    names = [n for n in ACCENT if os.path.exists(os.path.join(OUT, f"{n}.jpg"))]
    s = Image.new("RGB", (166 * len(names) + 16, 270), (92, 96, 90))
    for i, n in enumerate(names):
        big, small = (Image.open(os.path.join(OUT, f)) for f in (f"{n}.jpg", f"{n}-s.jpg"))
        x = 16 + 166 * i
        s.paste(big.resize((150, 150), Image.BILINEAR), (x, 16))
        s.paste(small.resize((56, 56), Image.BILINEAR), (x, 182))
        s.paste(small.resize((30, 30), Image.BOX), (x + 72, 182))
    s = s.resize((s.width * 2, s.height * 2), Image.NEAREST)
    s.save(os.path.join(WORK, "sheet.png"))
    for n in names:
        print(n, *(f"{os.path.getsize(os.path.join(OUT, f)) / 1024:.0f} kB" for f in (f"{n}.jpg", f"{n}-s.jpg")))


def main():
    args = sys.argv[1:]
    only_cut = "--cut" in args
    names = [a for a in args if a != "--cut"] or list(ACCENT)
    for n in names:
        if n not in ACCENT:
            sys.exit(f"cards: no card called {n} ({' '.join(ACCENT)})")
    os.makedirs(WORK, exist_ok=True)
    for n in names:
        if not only_cut:
            done = subprocess.run(
                ["blender", "-b", "--factory-startup", "--python-exit-code", "1", "-P", os.path.abspath(__file__), "--", n],
                capture_output=True, text=True,
            )
            if done.returncode:
                sys.exit(f"cards: {n}\n{done.stdout[-3000:]}{done.stderr[-3000:]}")
        cut(n)
    sheet()


if __name__ == "__main__":
    if "--" in sys.argv and "blender" in os.path.basename(sys.argv[0]).lower():
        scene(sys.argv[sys.argv.index("--") + 1])
    else:
        main()
