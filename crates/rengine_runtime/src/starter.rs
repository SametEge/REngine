//! The starter project uses the same primitives and edit path as the inspector.

use glam::{Quat, Vec3};
use rengine_core::{
    EntityUid, OpBatch, ProjectSnapshot, SceneEntity, SceneError, SceneOp, Shape, Transform,
};
use uuid::Uuid;

pub(super) const GROUND: f32 = 0.46;

#[derive(Default)]
struct Builder(Vec<SceneOp>);

impl Builder {
    fn add(
        &mut self,
        name: impl Into<String>,
        shape: Shape,
        position: [f32; 3],
        scale: [f32; 3],
        rotation: Quat,
        rgb: u32,
    ) -> EntityUid {
        // The built-in project must refer to the same objects after a restart.
        // Only pre-authored primitives use these IDs. New spawns remain random.
        let entity = include_str!("pine-ridge.ids")
            .lines()
            .nth(self.0.len())
            .and_then(|id| EntityUid::try_from(id.to_owned()).ok())
            .unwrap_or_else(EntityUid::generate);
        let [_, r, g, b] = rgb.to_be_bytes();
        self.0.push(SceneOp::SpawnEntity {
            entity,
            data: SceneEntity {
                components: Default::default(),
                gameplay: None,
                name: name.into(),
                shape,
                transform: Transform {
                    translation: position,
                    rotation: rotation.to_array(),
                    scale,
                },
                color: [r, g, b].map(|c| f32::from(c) / 255.0),
            },
        });
        entity
    }

    fn pine(&mut self, i: usize, x: f32, z: f32, height: f32) {
        self.add(
            format!("Forest / Pine {i:02} / Trunk"),
            Shape::Cylinder,
            [x, GROUND + height * 0.18, z],
            [height * 0.088, height * 0.36, height * 0.088],
            Quat::IDENTITY,
            0x734631,
        );
        for (layer, (y, diameter, color)) in [
            (0.45, 0.56, 0x176456),
            (0.62, 0.45, 0x23856b),
            (0.79, 0.33, 0x46aa80),
        ]
        .into_iter()
        .enumerate()
        {
            self.add(
                format!("Forest / Pine {i:02} / Tier {}", layer + 1),
                Shape::Cone,
                [x, GROUND + y * height, z],
                [diameter * height, 0.48 * height, diameter * height],
                Quat::IDENTITY,
                color,
            );
        }
    }

    fn tent(&mut self) {
        let yaw = Quat::from_rotation_y(-0.12);
        let pos = |x, y, z| (yaw * Vec3::new(x, y, z) + Vec3::new(-1.25, GROUND, -0.58)).to_array();
        let angle = 0.93_f32;
        let length = 1.98;
        let h = length * angle.sin();
        let w = length * angle.cos();
        for (sign, side) in [(-1.0, "West"), (1.0, "East")] {
            let slope = yaw * Quat::from_rotation_z(-sign * angle);
            self.add(
                format!("Camp / Tent / {side} canvas"),
                Shape::Cube,
                pos(sign * w * 0.5, h * 0.5, 0.0),
                [length, 0.08, 2.8],
                slope,
                0xff8535,
            );
            for (z, edge) in [(1.42, "front"), (-1.42, "rear")] {
                self.add(
                    format!("Camp / Tent / {side} {edge} seam"),
                    Shape::Cube,
                    pos(sign * w * 0.5, h * 0.5, z),
                    [length + 0.08, 0.095, 0.09],
                    slope,
                    0xffd48a,
                );
            }
            self.add(
                format!("Camp / Tent / {side} trim"),
                Shape::Cube,
                pos(sign * (w - 0.09), 0.12, 0.0),
                [0.23, 0.1, 2.81],
                slope,
                0xbb4b24,
            );
        }
        self.add(
            "Camp / Tent / Groundsheet",
            Shape::Cube,
            pos(0.0, 0.035, 0.0),
            [2.0 * w, 0.07, 2.87],
            yaw,
            0x633e31,
        );
        self.add(
            "Camp / Tent / Sleeping bag",
            Shape::Cube,
            pos(0.15, 0.12, 0.19),
            [0.76, 0.11, 1.99],
            yaw,
            0x285769,
        );
        self.add(
            "Camp / Tent / Pillow",
            Shape::Cube,
            pos(0.15, 0.235, -0.52),
            [0.59, 0.12, 0.35],
            yaw,
            0xffdfa1,
        );
        self.add(
            "Camp / Tent / Ridgepole",
            Shape::Cylinder,
            pos(0.0, h, 0.0),
            [0.095, 3.17, 0.095],
            yaw * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            0x73422a,
        );
        self.add(
            "Camp / Tent / Back pole",
            Shape::Cylinder,
            pos(0.0, h * 0.5, -1.42),
            [0.1, h, 0.1],
            yaw,
            0x73422a,
        );
    }

    fn fire(&mut self) -> Vec<EntityUid> {
        let (x, z) = (0.65, 0.88);
        for i in 0..9 {
            let a = i as f32 * std::f32::consts::TAU / 9.0;
            self.add(
                format!("Camp / Fire / Hearth {:02}", i + 1),
                Shape::Sphere,
                [x + 0.52 * a.cos(), GROUND + 0.08, z + 0.52 * a.sin()],
                [0.29, 0.25, 0.35],
                Quat::from_rotation_y(-a),
                0x8e918c,
            );
        }
        for (i, a) in [0.8, -0.8].into_iter().enumerate() {
            self.add(
                format!("Camp / Fire / Firewood {}", i + 1),
                Shape::Cylinder,
                [x, GROUND + 0.095 + 0.065 * i as f32, z],
                [0.18, 0.99, 0.18],
                Quat::from_rotation_y(a) * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
                0x603827,
            );
        }
        [
            (-0.15, 0.49, 0.07, 0xf85c24),
            (0.1, 0.81, -0.075, 0xff9039),
            (0.06, 0.45, 0.16, 0xffda60),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (dx, height, dz, color))| {
            self.add(
                format!("Camp / Fire / Flame {}", i + 1),
                Shape::Cone,
                [x + dx, GROUND + 0.2 + height * 0.5, z + dz],
                [0.34, height, 0.34],
                Quat::from_rotation_z(0.22 - dx * 2.3),
                color,
            )
        })
        .collect()
    }
}

pub(super) struct Starter {
    pub project: ProjectSnapshot,
    pub selected: EntityUid,
    pub flames: Vec<EntityUid>,
}

pub(super) fn build() -> Result<Starter, SceneError> {
    let mut scene = Builder::default();
    for (name, y, diameter, height, color) in [
        ("Bedrock", 0.13, 9.8, 0.25, 0x504545),
        ("Clay", 0.285, 10.0, 0.21, 0xa46848),
        ("Meadow", GROUND - 0.065, 10.12, 0.13, 0x89b665),
    ] {
        scene.add(
            format!("Landscape / {name}"),
            Shape::Cylinder,
            [0.0, y, 0.0],
            [diameter, height, diameter * 0.8],
            Quat::IDENTITY,
            color,
        );
    }
    scene.tent();
    let flames = scene.fire();
    let selected = scene.add(
        "Camp / Supply crate",
        Shape::Cube,
        [2.04, GROUND + 0.37, 0.87],
        [0.8, 0.74, 0.8],
        Quat::from_rotation_y(-0.25),
        0xd59654,
    );
    scene.add(
        "Camp / Log bench",
        Shape::Cylinder,
        [1.25, GROUND + 0.235, -0.74],
        [0.49, 1.94, 0.49],
        Quat::from_rotation_y(0.32) * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        0x95502f,
    );
    for (i, (x, z, h)) in [
        (-3.46, 0.47, 2.36),
        (-3.54, -1.11, 3.17),
        (-2.28, -2.41, 2.31),
        (-0.55, -2.77, 3.75),
        (0.94, -2.71, 2.5),
        (2.89, -1.64, 3.28),
        (3.67, -0.37, 2.03),
        (3.34, 1.65, 1.58),
        (-2.29, 2.28, 1.37),
    ]
    .into_iter()
    .enumerate()
    {
        scene.pine(i + 1, x, z, h);
    }
    for (i, (x, z, w)) in [
        (-0.52, 1.22, 0.93),
        (-0.34, 1.77, 0.83),
        (0.01, 2.24, 0.87),
        (0.61, 2.68, 0.78),
        (1.14, 3.04, 0.9),
        (1.64, 3.48, 0.74),
    ]
    .into_iter()
    .enumerate()
    {
        scene.add(
            format!("Trail / Step {:02}", i + 1),
            Shape::Cylinder,
            [x, GROUND + 0.025, z],
            [w, 0.065, 0.44],
            Quat::from_rotation_y(0.35 + i as f32 * 0.1),
            0xd5c5a1,
        );
    }
    for (i, (x, z, w)) in [
        (-3.77, 1.54, 0.92),
        (-3.21, 1.91, 0.6),
        (-3.74, 1.96, 0.42),
        (2.38, -2.31, 1.15),
        (1.89, -2.48, 0.53),
        (3.83, 0.75, 0.91),
        (3.48, 1.06, 0.56),
        (-1.45, 3.02, 0.65),
        (-1.06, 3.28, 0.32),
    ]
    .into_iter()
    .enumerate()
    {
        scene.add(
            format!("Landscape / Stone {:02}", i + 1),
            Shape::Sphere,
            [x, GROUND + 0.085, z],
            [w, w * 0.76, w * 0.89],
            Quat::from_rotation_z(0.46),
            0x929d9a,
        );
    }
    let mut project = ProjectSnapshot::default();
    for ops in scene.0.chunks(64) {
        project.apply(&OpBatch {
            batch_id: Uuid::new_v4(),
            base_revision: project.revision(),
            ops: ops.to_vec(),
        })?;
    }
    Ok(Starter {
        project,
        selected,
        flames,
    })
}
