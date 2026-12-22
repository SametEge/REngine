//! Orbit camera and picking rays shared by the editor viewport and exported games.

use glam::{DVec3, Mat4, Quat, Vec2, Vec3, camera::rh};
use rengine_core::{EntityUid, ProjectSnapshot, Shape, Transform};

/// Nearest visible distance in meters.
pub const NEAR: f32 = 0.03;
/// Farthest visible distance in meters.
pub const FAR: f32 = 8192.0;

/// A camera that looks at a pivot from a distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Point in the middle of the picture.
    pub pivot: Vec3,
    /// Distance between the eye and the pivot.
    pub distance: f32,
    /// Bearing around the vertical axis in radians.
    pub yaw: f32,
    /// Downward angle in radians.
    pub pitch: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            pivot: Vec3::Y,
            distance: 14.0,
            yaw: 25_f32.to_radians(),
            pitch: 26_f32.to_radians(),
        }
    }
}

impl View {
    /// First view of a scene with a player: straight ahead, from above.
    pub fn course() -> Self {
        Self {
            pivot: Vec3::ZERO,
            distance: 16.,
            yaw: 0.,
            pitch: 0.83,
        }
    }

    /// View from the place and direction of a camera object.
    pub fn from_marker(t: Transform) -> Self {
        let (yaw, pitch, _) = Quat::from_array(t.rotation).to_euler(glam::EulerRot::YXZ);
        let mut view = Self {
            yaw,
            pitch: (-pitch).clamp(-1.54, 1.54),
            ..Self::default()
        };
        view.pivot = Vec3::from(t.translation) + view.orientation() * Vec3::NEG_Z * view.distance;
        view
    }

    /// Rotation from camera space to the world.
    pub fn orientation(&self) -> Quat {
        Quat::from_rotation_y(self.yaw) * Quat::from_rotation_x(-self.pitch)
    }

    /// Position of the camera.
    pub fn eye(&self) -> Vec3 {
        self.pivot + self.orientation() * Vec3::Z * self.distance
    }

    /// Half the height of the picture at a distance of one meter. Narrow windows see more
    /// of the height, so that a scene stays in view.
    pub fn slope(aspect: f32) -> f32 {
        0.33 * (1.5 / aspect).max(1.0)
    }

    /// Matrix from the world to normalized device coordinates.
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let aspect = aspect.max(0.001);
        let vertical_fov = 2.0 * Self::slope(aspect).atan();
        let forward = self.orientation() * Vec3::NEG_Z;
        let eye = self.pivot - forward * self.distance;
        rh::proj::directx::perspective(vertical_fov, aspect, NEAR, FAR)
            * rh::view::look_to_mat4(eye, forward, Vec3::Y)
    }

    /// Turn a direction on the keyboard into one on the ground.
    pub fn ground_direction(&self, direction: Vec3) -> Vec3 {
        Quat::from_rotation_y(self.yaw) * direction.normalize_or_zero()
    }

    /// Turn around the pivot by a pointer movement in points.
    pub fn orbit(&mut self, delta: Vec2) {
        self.yaw -= delta.x * 0.006;
        self.pitch = (self.pitch + delta.y * 0.006).clamp(-1.54, 1.54);
    }

    /// Move closer or away by a scroll distance in points.
    pub fn zoom(&mut self, scroll: f32) {
        self.distance = (self.distance * (-scroll * 0.003).exp()).clamp(0.15, 4000.0);
    }

    /// Ray through a point of a picture, measured from its top left corner.
    pub fn ray(&self, size: Vec2, point: Vec2) -> Ray {
        let delta = (point - size * 0.5) * (2.0 * Self::slope(size.x / size.y) / size.y);
        Ray {
            origin: self.eye(),
            direction: self.orientation() * Vec3::new(delta.x, -delta.y, -1.0).normalize(),
        }
    }
}

/// A line of sight.
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    /// First point, usually the camera.
    pub origin: Vec3,
    /// Unit direction.
    pub direction: Vec3,
}

impl Ray {
    /// Visible point on an endless plane.
    pub fn plane(self, point: Vec3, normal: Vec3) -> Option<Vec3> {
        let denom = self.direction.dot(normal);
        let distance = (point - self.origin).dot(normal) / denom;
        (denom.abs() > 1e-4 && (NEAR..FAR).contains(&distance))
            .then(|| self.origin + distance * self.direction)
    }

    /// Nearest visible object with its pose and the point that was hit.
    pub fn pick(self, project: &ProjectSnapshot) -> Option<(EntityUid, Transform, Vec3)> {
        project
            .entities()
            .iter()
            .filter(|(_, d)| !d.components.hidden && !d.components.marker())
            .filter_map(|(id, data)| {
                let distance = self.intersect(data.shape, data.transform)?;
                Some((*id, data.transform, distance))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(id, t, distance)| (id, t, self.origin + self.direction * distance as f32))
    }

    /// Distance to a shape. Imported models count as their box.
    pub fn intersect(self, shape: Shape, transform: Transform) -> Option<f64> {
        // Transform both vectors into primitive space without normalizing the direction.
        // This keeps distances in world units even for non-uniformly scaled objects.
        let inverse = Quat::from_array(transform.rotation).conjugate();
        let scale = Vec3::from(transform.scale);
        let o = (inverse * (self.origin - Vec3::from(transform.translation)) / scale).as_dvec3();
        let d = (inverse * self.direction / scale).as_dvec3();
        let mut best = f64::INFINITY;
        let mut hit = |t: f64| {
            if (NEAR as f64..FAR as f64).contains(&t) {
                best = best.min(t);
            }
        };
        match shape {
            Shape::Cube | Shape::Mesh(_) => {
                let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
                for (p, v) in o.to_array().into_iter().zip(d.to_array()) {
                    if v == 0.0 {
                        if p.abs() > 0.5 {
                            return None;
                        }
                        continue;
                    }
                    let (a, b) = ((-0.5 - p) / v, (0.5 - p) / v);
                    near = near.max(a.min(b));
                    far = far.min(a.max(b));
                }
                if near <= far {
                    hit(near);
                    hit(far);
                }
            }
            Shape::Plane => {
                let t = -o.y / d.y;
                let p = o + d * t;
                if p.x.abs() <= 0.5 && p.z.abs() <= 0.5 {
                    hit(t);
                }
            }
            Shape::Sphere => {
                for t in roots(d.dot(d), o.dot(d), o.dot(o) - 0.25) {
                    hit(t);
                }
            }
            Shape::Cylinder | Shape::Cone => {
                let cone = shape == Shape::Cone;
                let radial = |v: DVec3| v.x * v.x + v.z * v.z;
                for y in [-0.5, 0.5] {
                    let t = (y - o.y) / d.y;
                    if (!cone || y < 0.0) && radial(o + d * t) <= 0.25 {
                        hit(t);
                    }
                }
                // Both surfaces have a radius linear in height, r(t) = r + t * dr.
                let (r, dr) = if cone {
                    (0.25 - 0.5 * o.y, -0.5 * d.y)
                } else {
                    (0.5, 0.0)
                };
                for t in roots(
                    radial(d) - dr * dr,
                    o.x * d.x + o.z * d.z - r * dr,
                    radial(o) - r * r,
                ) {
                    if (o.y + d.y * t).abs() <= 0.5 {
                        hit(t);
                    }
                }
            }
        }
        best.is_finite().then_some(best)
    }
}

// Solve a*t² + 2*b*t + c = 0. Non-finite candidates are discarded by the clip test.
fn roots(a: f64, b: f64, c: f64) -> [f64; 2] {
    if a.abs() < 1e-15 {
        return [-0.5 * c / b, f64::INFINITY];
    }
    let discriminant = (b * b - a * c).sqrt();
    [(-b - discriminant) / a, (-b + discriminant) / a]
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: Transform = Transform {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };

    #[test]
    fn picking_ray_inverts_projection() {
        let view = View::default();
        for size in [Vec2::new(940.0, 540.0), Vec2::new(400.0, 600.0)] {
            let matrix = view.view_projection(size.x / size.y);
            for point in [view.pivot, Vec3::new(-1.0, 2.0, 1.0)] {
                let ndc = matrix.project_point3(point);
                let ray = view.ray(size, (Vec2::new(ndc.x, -ndc.y) + 1.) * size * 0.5);
                let to_point = point - ray.origin;
                assert!(to_point.cross(ray.direction).length() < 1e-4);
                assert!(to_point.dot(ray.direction) > 0.0);
            }
        }
    }

    #[test]
    fn pick_primitives_in_world_distance_even_after_rotation_and_scaling() {
        let ray = Ray {
            origin: Vec3::Z * 5.0,
            direction: Vec3::NEG_Z,
        };
        for shape in [Shape::Cube, Shape::Sphere, Shape::Cylinder] {
            assert_eq!(ray.intersect(shape, IDENTITY), Some(4.5));
        }
        assert_eq!(ray.intersect(Shape::Cone, IDENTITY), Some(4.75));
        assert_eq!(ray.intersect(Shape::Plane, IDENTITY), None);
        let scaled = Transform {
            rotation: Quat::from_rotation_y(std::f32::consts::FRAC_PI_2).to_array(),
            scale: [4.0, 0.1, 0.8],
            ..IDENTITY
        };
        assert!(
            ray.intersect(Shape::Cube, scaled)
                .is_some_and(|t| (t - 3.0).abs() < 1e-5)
        );
        let down = Ray {
            origin: Vec3::Y * 3.0,
            direction: Vec3::NEG_Y,
        };
        assert_eq!(down.intersect(Shape::Plane, IDENTITY), Some(3.0));
        assert_eq!(down.intersect(Shape::Cylinder, IDENTITY), Some(2.5));
        let miss = Ray {
            origin: Vec3::new(0.48, 0.48, 2.0),
            ..ray
        };
        assert_eq!(miss.intersect(Shape::Sphere, IDENTITY), None);
        assert_eq!(miss.intersect(Shape::Cone, IDENTITY), None);
    }

    #[test]
    fn a_camera_object_looks_along_its_own_direction_from_its_own_place() {
        let turned = Transform {
            translation: [3., 2., 1.],
            rotation: (Quat::from_rotation_y(0.7) * Quat::from_rotation_x(-0.3)).to_array(),
            ..IDENTITY
        };
        let view = View::from_marker(turned);
        assert!((view.eye() - Vec3::new(3., 2., 1.)).length() < 1e-4);
        let ahead = Quat::from_array(turned.rotation) * Vec3::NEG_Z;
        assert!((view.orientation() * Vec3::NEG_Z - ahead).length() < 1e-4);
    }
}
