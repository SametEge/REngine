"""REngine's fixed headless worker. Arguments select data, never code or paths."""

import math
import sys
from pathlib import Path

import bpy
from mathutils import Matrix, Vector


def finish(obj, color, bevel=0.0, metallic=0.0):
    material = bpy.data.materials.new(name="Surface")
    if bpy.app.version < (5, 0, 0):
        material.use_nodes = True
    # glTF reads the Principled BSDF. Viewport display colors alone do not export.
    shader = next(n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED")
    shader.inputs["Base Color"].default_value = (*color, 1.0)
    shader.inputs["Metallic"].default_value = metallic
    shader.inputs["Roughness"].default_value = 0.38 if metallic else 0.72
    obj.data.materials.append(material)
    if bevel:
        mod = obj.modifiers.new("Rounded edges", "BEVEL")
        mod.width = bevel
        mod.segments = 2
        bpy.ops.object.modifier_apply(modifier=mod.name)


def board(center, dimensions, color, angle=0.0):
    bpy.ops.mesh.primitive_cube_add(size=1, location=center)
    obj = bpy.context.object
    obj.data.transform(Matrix.Diagonal((*dimensions, 1.0)))
    obj.rotation_euler[1] = angle
    finish(obj, color, 0.012)


def crate():
    frame = (0.57, 0.29, 0.11)
    dark = (0.22, 0.08, 0.03)
    board((0, 0, 0), (1.78, 1.78, 1.78), dark)
    for x in (-0.89, 0.89):
        for y in (-0.89, 0.89):
            board((x, y, 0), (0.20, 0.20, 1.98), frame)
    for z in (-0.89, 0.89):
        for d in (-0.89, 0.89):
            board((d, 0, z), (0.20, 1.58, 0.20), frame)
            board((0, d, z), (1.58, 0.20, 0.20), frame)
    for y in (-0.92, 0.92):
        for i in range(-2, 3):
            board((0.315 * i, y, 0), (0.30, 0.06, 1.58), (0.36 + 0.025 * i, 0.15, 0.05))
        board((0, y * 1.065, 0), (2.08, 0.065, 0.17), frame, math.pi / 4)


def barrel():
    ring = (0.045, 0.061, 0.078)
    for side in (-1, 1):
        r1, r2 = (0.85, 0.70) if side == 1 else (0.70, 0.85)
        bpy.ops.mesh.primitive_cone_add(vertices=24, radius1=r1, radius2=r2, depth=1,
                                       location=(0, 0, side * 0.5))
        finish(bpy.context.object, (0.42, 0.17, 0.047), 0.012)
        for z in (0.41, 0.89):
            bpy.ops.mesh.primitive_cylinder_add(vertices=24, radius=0.89 - z * 0.15, depth=0.115,
                                               location=(0, 0, side * z))
            finish(bpy.context.object, ring, 0.012, metallic=0.85)


def create(task):
    if task == "crate":
        crate()
    elif task == "barrel":
        barrel()
    elif task == "optimize":
        if "FINISHED" not in bpy.ops.import_scene.gltf(filepath=str(Path("input.glb").resolve())):
            raise RuntimeError("Import failed")
    else:
        presets = {
            "torus": bpy.ops.mesh.primitive_torus_add,
            "monkey": bpy.ops.mesh.primitive_monkey_add,
            "sphere": bpy.ops.mesh.primitive_uv_sphere_add,
            "cone": bpy.ops.mesh.primitive_cone_add,
            "cylinder": bpy.ops.mesh.primitive_cylinder_add,
            "cube": bpy.ops.mesh.primitive_cube_add,
        }
        presets[task]()
        if task in ("torus", "sphere"):
            bpy.ops.object.shade_smooth()
        if task in ("cube", "cylinder"):
            finish(bpy.context.object, (0.82, 0.85, 0.88), 0.04)


def prepare(height, ratio):
    # The caller supplies a flat canonical GLB or a local preset. Freeze transforms
    # before simplification and fit the result after any changes to the silhouette.
    meshes = [obj for obj in bpy.context.scene.objects if obj.type == "MESH"]
    for obj in meshes:
        bpy.context.view_layer.objects.active = obj
        obj.select_set(True)
        if ratio < 1.0 and len(obj.data.polygons) > 4:
            mod = obj.modifiers.new("Triangle budget", "DECIMATE")
            mod.ratio = ratio
            mod.use_collapse_triangulate = True
            bpy.ops.object.modifier_apply(modifier=mod.name)
    bpy.context.view_layer.update()
    corners = [obj.matrix_world @ Vector(point) for obj in meshes for point in obj.bound_box]
    height_now = max(point.z for point in corners) - min(point.z for point in corners)
    if height_now <= 0:
        raise ValueError("The result has no height")
    scale = Matrix.Scale(height / height_now, 4)
    for obj in meshes:
        obj.matrix_world = scale @ obj.matrix_world
    bpy.context.view_layer.update()
    if "FINISHED" not in bpy.ops.export_scene.gltf(
        filepath=str(Path("output.glb").resolve()),
        export_format="GLB",
        export_yup=True,
        export_apply=True,
        export_animations=False,
        export_extras=False,
        use_selection=True,
    ):
        raise RuntimeError("Export failed")


def main():
    task, height, ratio = sys.argv[sys.argv.index("--") + 1:]
    if bpy.app.version < (4, 2, 0):
        raise RuntimeError("Unsupported Blender version")
    bpy.ops.import_scene.gltf.get_rna_type()
    bpy.ops.export_scene.gltf.get_rna_type()
    if task == "check":
        Path("version.txt").write_text(".".join(map(str, bpy.app.version)), encoding="ascii")
        return
    bpy.ops.wm.read_factory_settings(use_empty=True)
    create(task)
    prepare(float(height), float(ratio))


main()
