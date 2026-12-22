//! Static primitive meshes, all centered at the origin with unit bounds.

use std::f32::consts::{PI, TAU};

use glam::Vec3;
pub(super) use rengine_assets::ModelVertex as Vertex;
use rengine_core::Shape;
use wgpu::util::DeviceExt;

use crate::Mesh;

#[derive(Default)]
struct Geometry {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

impl Geometry {
    fn vertex(&mut self, position: Vec3, normal: Vec3) {
        self.vertices.push(Vertex {
            position: position.to_array(),
            normal: normal.to_array(),
            uv: if normal.y.abs() > 0.7 {
                [position.x + 0.5, position.z + 0.5]
            } else if normal.x.abs() > 0.7 {
                [position.z + 0.5, 0.5 - position.y]
            } else {
                [position.x + 0.5, 0.5 - position.y]
            },
            color: [1.; 3],
        });
    }

    fn triangle(&mut self, points: [Vec3; 3]) {
        let [a, b, c] = points;
        let normal = (b - a).cross(c - a).normalize();
        let base = self.vertices.len() as u32;
        for position in points {
            self.vertex(position, normal);
        }
        self.indices.extend([base, base + 1, base + 2]);
    }

    fn quad(&mut self, center: Vec3, u: Vec3, v: Vec3) {
        let normal = u.cross(v).normalize();
        let base = self.vertices.len() as u32;
        for offset in [-u - v, u - v, u + v, v - u] {
            self.vertex(center + offset * 0.5, normal);
        }
        self.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    fn round(&mut self, cone: bool) {
        const SIDES: u32 = 16;
        let circle = |i: u32| {
            let (z, x) = (TAU * (i % SIDES) as f32 / SIDES as f32).sin_cos();
            Vec3::new(x, 0.0, z) * 0.5
        };
        let top = Vec3::Y * 0.5;
        for i in 0..SIDES {
            let (a, b) = (circle(i), circle(i + 1));
            self.triangle([-top, a - top, b - top]);
            if cone {
                self.triangle([a - top, top, b - top]);
            } else {
                self.triangle([top, b + top, a + top]);
                self.quad((a + b) * 0.5, Vec3::Y, b - a);
            }
        }
    }

    fn sphere(&mut self) {
        const RINGS: u32 = 16;
        const SIDES: u32 = 24;
        for row in 0..=RINGS {
            let (r, y) = (PI * row as f32 / RINGS as f32).sin_cos();
            for col in 0..SIDES {
                let (z, x) = (TAU * col as f32 / SIDES as f32).sin_cos();
                let normal = Vec3::new(r.max(0.0) * x, y, r.max(0.0) * z);
                self.vertex(normal * 0.5, normal);
                if row == RINGS {
                    continue;
                }
                let a = row * SIDES + col;
                let b = row * SIDES + (col + 1) % SIDES;
                if row > 0 {
                    self.indices.extend([a, b, a + SIDES]);
                }
                if row + 1 < RINGS {
                    self.indices.extend([b, b + SIDES, a + SIDES]);
                }
            }
        }
    }

    fn build(shape: Shape) -> Self {
        let mut mesh = Self::default();
        let (x, y, z) = (Vec3::X, Vec3::Y, Vec3::Z);
        match shape {
            Shape::Cube => {
                for (n, u, v) in [(x, y, z), (y, z, x), (z, x, y)] {
                    mesh.quad(n * 0.5, u, v);
                    mesh.quad(-n * 0.5, v, u);
                }
            }
            Shape::Sphere => mesh.sphere(),
            Shape::Cylinder => mesh.round(false),
            Shape::Cone => mesh.round(true),
            Shape::Plane => mesh.quad(Vec3::ZERO, z, x),
            Shape::Mesh(_) => {} // Imported geometry bypasses the primitive builder.
        }
        mesh
    }
}

impl Mesh {
    pub(super) fn upload(device: &wgpu::Device, shape: Shape) -> Self {
        let geometry = Geometry::build(shape);
        Self::from_slices(device, &geometry.vertices, &geometry.indices)
    }

    pub(super) fn from_slices(device: &wgpu::Device, vertices: &[Vertex], indices: &[u32]) -> Self {
        Self {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Mesh vertices"),
                contents: bytemuck::cast_slice(vertices),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            }),
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Mesh indices"),
                contents: bytemuck::cast_slice(indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
            index_count: indices.len() as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primitives_have_unit_bounds_and_consistent_outward_winding() {
        for shape in crate::PRIMITIVES {
            let mesh = Geometry::build(shape);
            let mut bounds = Vec3::ZERO;
            for vertex in &mesh.vertices {
                bounds = bounds.max(Vec3::from(vertex.position).abs());
                assert!(Vec3::from(vertex.normal).is_normalized());
            }
            let height = if shape == Shape::Plane { 0.0 } else { 0.5 };
            assert!(bounds.abs_diff_eq(Vec3::new(0.5, height, 0.5), 1e-6));
            for tri in mesh.indices.as_chunks::<3>().0 {
                let positions = |i: usize| Vec3::from(mesh.vertices[tri[i] as usize].position);
                let (a, b, c) = (positions(0), positions(1), positions(2));
                let normal = (b - a).cross(c - a);
                assert!(
                    normal.dot(Vec3::from(mesh.vertices[tri[0] as usize].normal)) > 0.0,
                    "{shape:?}"
                );
                if shape != Shape::Plane {
                    assert!(normal.dot(a) > 0.0, "{shape:?}");
                }
            }
        }
    }
}
