"""Rebuild the embedded rack textures with Blender (bpy 4.5.3)."""

from math import cos, sin, tau
from pathlib import Path

import bpy
import numpy as np
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
SIZE = 192


def metal(name, value, roughness, anisotropy=0):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    nodes = mat.node_tree.nodes
    shader = nodes.get("Principled BSDF")
    shader.inputs["Base Color"].default_value = (value, value, value, 1)
    shader.inputs["Metallic"].default_value = 0.96
    shader.inputs["Roughness"].default_value = roughness
    if anisotropy:
        shader.inputs["Anisotropic"].default_value = anisotropy
        tangent = nodes.new("ShaderNodeTangent")
        tangent.direction_type = "RADIAL"
        tangent.axis = "Z"
        mat.node_tree.links.new(tangent.outputs[0], shader.inputs["Tangent"])
    return mat


def lathe(name, profile, mat, teeth=0):
    # Revolve the chamfered cross section. Cut vertical grooves around the grip.
    count = 4 * teeth if teeth else 256
    verts, faces = [], []
    for row, (radius, z) in enumerate(profile):
        for i in range(count):
            a = tau * i / count
            r = radius - (0.022 * (1 - cos(teeth * a)) if teeth else 0)
            verts.append((r * cos(a), r * sin(a), z))
            if row:
                j = row * count + i
                k = row * count + (i + 1) % count
                faces.append((j - count, k - count, k, j))
    faces.append(tuple(range(len(verts) - count, len(verts))))
    mesh = bpy.data.meshes.new(name)
    mesh.from_pydata(verts, [], faces)
    obj = bpy.data.objects.new(name, mesh)
    bpy.context.collection.objects.link(obj)
    obj.data.materials.append(mat)
    return obj


def softbox(location, power, width, height):
    bpy.ops.object.light_add(type="AREA", location=location)
    light = bpy.context.object
    light.rotation_euler = (-light.location).to_track_quat("-Z", "Y").to_euler()
    light.data.shape = "RECTANGLE"
    light.data.energy = power
    light.data.size = width
    light.data.size_y = height


def wear(rng, x, y, edge, grain, button):
    # Correlated damage: long intact stretches, chipped corners and small pits.
    def noise(step):
        rows, cols = x.shape
        grid = rng.normal(size=(rows // step + 2, cols // step + 2))
        i, j = y // step, x // step
        u, v = x % step / step, y % step / step
        return (1 - v) * ((1 - u) * grid[i, j] + u * grid[i, j + 1]) + v * (
            (1 - u) * grid[i + 1, j] + u * grid[i + 1, j + 1]
        )

    coarse = noise(19 if button else 47)
    chips = noise(4) + grain * 0.69
    if button:
        return np.clip(0.8 + coarse * 1.6 + chips - edge, 0, 1)
    dx = np.minimum(x, x.max() - x)
    dy = np.minimum(y, y.max() - y)
    corners = np.exp(-np.hypot(dx, dy) / 36)
    exposed = 1.1 + coarse * 2.6 + 5 * corners + chips - edge
    bare = np.clip(exposed, 0, 1)
    # Locations are in editor points. The plate starts at (9,1), bottom row first.
    px, py = x + 9, 572 - y

    def scuff(distance, strength):
        contact = np.clip(1.7 * noise(12) + chips - 0.5, 0, 1)
        bare[:] = np.maximum(bare, strength * contact * np.exp(-0.28 * distance**2))

    for cx, cy, r in [
        (98, 318, 29),
        (217, 318, 29),
        (420, 424, 43),
        (623, 318, 29),
        (744, 318, 29),
        (623, 449, 29),
        (744, 449, 29),
    ]:
        scuff(np.hypot(px - cx, py - cy) - r - 2, 0.65)
    for left, cy, w in [
        (606, 28, 92),
        (704, 28, 92),
        (309, 312, 100),
        (47, 546, 148),
        (207, 546, 185),
        (404, 546, 193),
        (609, 546, 187),
    ]:
        scuff(np.maximum(abs(px - left - w / 2) - w / 2, abs(py - cy) - 17) - 1, 0.48)
    return bare


def aluminium(width, height, button, variant):
    """Build a deterministic paint mask in object space, before lighting."""
    rng = np.random.default_rng(width + variant)
    y, x = np.mgrid[:height, :width]
    edge = np.minimum.reduce([x, y, width - 1 - x, height - 1 - y])
    grain = rng.normal(size=x.shape)
    bare = wear(rng, x, y, edge, grain, button)
    base = 0.069 if button else 0.044
    paint = base * (1 + 0.065 * grain + 0.024 * rng.normal(size=(height, 1)))
    if button:
        # Polished area left by a fingertip.
        paint += 0.04 * np.exp(
            -((x / width - 0.54) ** 2 * 20 + (y / height - 0.48) ** 2 * 7)
        )
    else:
        for cx in (17, width - 17):
            for cy in (25, height - 26):
                distance = np.hypot(x - cx, y - cy)
                bare = np.maximum(
                    bare,
                    np.clip(
                        0.4
                        - abs(distance - rng.uniform(8.6, 10.6))
                        + grain * 0.8
                        + np.cos(np.arctan2(y - cy, x - cx) * 3 + rng.uniform(0, tau)),
                        0,
                        1,
                    ),
                )
        # Short abrasions cluster along exposed edges, away from the markings.
        for _ in range(240):
            px, py = rng.integers(width), rng.integers(height)
            if min(px, py, width - px, height - py) > 36 and rng.random() < 0.8:
                continue
            length = rng.integers(3, 31)
            slope = rng.uniform(-0.7, 0.7)
            for j in range(length):
                row = int(py + j * slope)
                if 0 <= row < height and px + j < width:
                    bare[row, px + j] = max(
                        bare[row, px + j],
                        rng.uniform(0.03, 0.27) * sin(j * tau / 2 / length),
                    )
    intensity = np.clip(paint + bare * 0.52, 0, 1)
    rgba = np.stack([intensity] * 3 + [np.ones_like(x)], axis=-1)
    img = bpy.data.images.new("Black aluminium", width, height, float_buffer=True)
    img.pixels.foreach_set(rgba.astype(np.float32).ravel())
    mat = metal("Black aluminium", base, 0.33 if button else 0.44)
    nodes = mat.node_tree.nodes
    links = mat.node_tree.links
    shader = nodes["Principled BSDF"]
    shader.inputs["Metallic"].default_value = 1.0
    shader.inputs["Anisotropic"].default_value = 0.48 if button else 0.68
    tangent = nodes.new("ShaderNodeTangent")
    tangent.direction_type = "UV_MAP"
    links.new(tangent.outputs[0], shader.inputs["Tangent"])
    tex = nodes.new("ShaderNodeTexImage")
    tex.image = img
    tex.extension = "EXTEND"
    links.new(
        nodes.new("ShaderNodeTexCoord").outputs["Generated"], tex.inputs["Vector"]
    )
    links.new(tex.outputs["Color"], nodes["Principled BSDF"].inputs["Base Color"])
    return mat


def panel(scene, button, variant=0):
    for obj in list(scene.objects):
        if obj.type == "MESH":
            bpy.data.objects.remove(obj, do_unlink=True)
    w, h = (160, 32) if button else (822, 572)
    unit = 2 / w
    camera = scene.camera
    camera.location = (0, 0, 10)
    camera.rotation_euler = (0, 0, 0)
    camera.data.ortho_scale = 2
    scene.render.resolution_x = w
    scene.render.resolution_y = h
    scene.cycles.samples = 32
    bpy.ops.mesh.primitive_cube_add(location=(0, 0, -4 * unit))
    plate = bpy.context.object
    plate.dimensions = (2, h * unit, 8 * unit)
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    bevel = plate.modifiers.new("Rolled edge", "BEVEL")
    bevel.width = unit * (2 if button else 3)
    bevel.segments = 5
    plate.data.materials.append(aluminium(w, h, button, variant))
    if not button:
        screw = metal("Steel", 0.26, 0.37)
        for i, (x, y) in enumerate([(17, 26), (805, 26), (17, 547), (805, 547)]):
            head = lathe("Fastener", [(8, 0), (8, 1), (6, 2.8), (5, 3)], screw)
            head.scale = (unit,) * 3
            head.location = ((x - w / 2) * unit, (h / 2 - y) * unit, 0)
            bpy.ops.mesh.primitive_cube_add(location=(*head.location.xy, 3 * unit))
            slot = bpy.context.object
            slot.scale = (5 * unit, 0.94 * unit, unit)
            slot.rotation_euler.z = (0.7, -0.4, -0.95, 0.2)[i]
            cut = head.modifiers.new("Slot", "BOOLEAN")
            cut.object = slot
            slot.hide_render = True
    return save(scene, "key" if button else "chassis", w, h, False)


def save(scene, name, w, h, alpha):
    path = ROOT / "target" / f"{name}.tga"
    path.parent.mkdir(exist_ok=True)
    scene.render.filepath = str(path)
    bpy.ops.render.render(write_still=True)
    data = path.read_bytes()
    assert data[2] == 2 and data[16] == 32 and not data[17] & 32
    pixels = np.frombuffer(
        data, dtype=np.uint8, count=w * h * 4, offset=18 + data[0]
    ).reshape(h, w, 4)[::-1]
    channels = [1, 3] if alpha else [1]
    return pixels[:, :, channels].tobytes()


def render():
    if not bpy.app.background:
        raise RuntimeError("Run with standalone Python and bpy in background mode")
    bpy.ops.wm.read_factory_settings(use_empty=True)
    scene = bpy.context.scene
    scene.render.engine = "CYCLES"
    scene.cycles.samples = 160
    scene.cycles.use_denoising = False
    scene.render.film_transparent = True
    scene.render.resolution_x = scene.render.resolution_y = SIZE
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "TARGA_RAW"
    scene.render.image_settings.color_mode = "RGBA"
    scene.view_settings.view_transform = "AgX"
    scene.world = bpy.data.worlds.new("Studio")
    scene.world.color = (0.075,) * 3

    bpy.ops.object.camera_add(location=(0, -1.9, 10))
    camera = scene.camera = bpy.context.object
    camera.rotation_euler = (
        (Vector((0, 0, -0.36)) - camera.location).to_track_quat("-Z", "Y").to_euler()
    )
    camera.data.type = "ORTHO"
    camera.data.ortho_scale = 2.16
    softbox((-3, 4, 5), 570, 4, 1.4)
    softbox((4, -1, 3), 185, 0.7, 3)
    softbox((-4, -3, 1), 110, 2, 1)

    grip = lathe(
        "Grip",
        [(0.95, -0.76), (1, -0.70), (1, -0.105), (0.96, -0.065)],
        metal("Grip", 0.115, 0.32),
        56,
    )
    lathe(
        "Chamfer",
        [(0.93, -0.075), (0.93, -0.05), (0.90, -0.018), (0.88, -0.018)],
        metal("Edge", 0.72, 0.22),
    )
    profile = [(0.875, -0.02), (0.86, 0)]
    for i in range(1, 81):
        profile.append((0.86 - i * 0.0107, 0.00045 * (i % 2)))
    cap = lathe("Face", profile, metal("Graphite", 0.09, 0.39, 0.86))
    # Adjacent ridges polish together under the fingers. Keep the studio lights fixed.
    grip.data.materials.append(metal("Exposed alloy", 0.72, 0.42))
    rng = np.random.default_rng(56)
    for name in ("graphite", "silver"):
        if name == "silver":
            cap.data.materials[0] = metal("Silver", 0.86, 0.33, 0.88)
            grip.data.materials[0] = metal("Rim", 0.22, 0.32)
        variants = []
        for _ in range(6 if name == "graphite" else 1):
            worn = set()
            for start in rng.integers(0, 56, 6):
                worn.update((start + i) % 56 for i in range(rng.integers(1, 5)))
            for face in grip.data.polygons:
                tooth = (face.index // 4) % 56
                face.material_index = int(tooth in worn and rng.random() < 0.84)
            variants.append(save(scene, name, SIZE, SIZE, True))
        (ROOT / "assets" / f"{name}.la8").write_bytes(b"".join(variants))
    softbox((-1.3, 0.85, 5), 65, 0.55, 3.5)
    # Horizontal deltas prevent runs of raw intensities from resembling local paths.
    plate = np.frombuffer(panel(scene, False), dtype=np.uint8).reshape(572, 822)
    delta = np.diff(plate, axis=1, prepend=np.uint8(0))
    (ROOT / "assets" / "chassis.l8").write_bytes(delta.tobytes())
    keys = [panel(scene, True, i) for i in range(7)]
    (ROOT / "assets" / "key.l8").write_bytes(b"".join(keys))


if __name__ == "__main__":
    render()
