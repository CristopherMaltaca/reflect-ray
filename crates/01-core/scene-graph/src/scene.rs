use crate::contracts::SceneId;
use anyhow::{ensure, Result};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Serialize, Deserialize)]
pub struct Material {
    pub color: [f32; 3],
    /// 0 diffuse, 1 mirror, 2 glass
    pub kind: u32,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Triangle {
    pub vertices: [[f32; 3]; 3],
    pub material: usize,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Sphere {
    pub center: [f32; 3],
    pub radius: f32,
    pub material: usize,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Camera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub fov: f32,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Scene {
    /// Optional stable project identifier; absent in legacy scene JSON.
    #[serde(default)]
    pub scene_id: Option<SceneId>,
    pub materials: Vec<Material>,
    pub triangles: Vec<Triangle>,
    #[serde(default)]
    pub spheres: Vec<Sphere>,
    pub camera: Camera,
    /// Direction from the surface toward the sun.
    pub sun: [f32; 3],
}

fn push_quad(
    triangles: &mut Vec<Triangle>,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    d: [f32; 3],
    material: usize,
) {
    triangles.push(Triangle {
        vertices: [a, b, c],
        material,
    });
    triangles.push(Triangle {
        vertices: [a, c, d],
        material,
    });
}

fn push_box(triangles: &mut Vec<Triangle>, min: [f32; 3], max: [f32; 3], material: usize) {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    push_quad(
        triangles,
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        material,
    );
    push_quad(
        triangles,
        [x1, y0, z1],
        [x0, y0, z1],
        [x0, y1, z1],
        [x1, y1, z1],
        material,
    );
    push_quad(
        triangles,
        [x0, y0, z1],
        [x0, y0, z0],
        [x0, y1, z0],
        [x0, y1, z1],
        material,
    );
    push_quad(
        triangles,
        [x1, y0, z0],
        [x1, y0, z1],
        [x1, y1, z1],
        [x1, y1, z0],
        material,
    );
    push_quad(
        triangles,
        [x0, y1, z0],
        [x1, y1, z0],
        [x1, y1, z1],
        [x0, y1, z1],
        material,
    );
    push_quad(
        triangles,
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y0, z0],
        [x0, y0, z0],
        material,
    );
}

impl Scene {
    pub fn load(path: &Path) -> Result<Self> {
        let scene: Self = serde_json::from_reader(std::fs::File::open(path)?)?;
        scene.validate()?;
        Ok(scene)
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.materials.is_empty(), "Cena sem materiais");
        ensure!(
            !self.triangles.is_empty() || !self.spheres.is_empty(),
            "Cena sem geometria"
        );
        ensure!(
            self.materials
                .iter()
                .all(|m| m.kind <= 2 && m.color.iter().all(|v| v.is_finite() && *v >= 0.0)),
            "Material inválido"
        );
        ensure!(
            self.triangles.iter().all(|t| {
                let [a, b, c] = t.vertices.map(Vec3::from);
                a.is_finite()
                    && b.is_finite()
                    && c.is_finite()
                    && (b - a).cross(c - a).length_squared() > 1e-12
            }) && self
                .spheres
                .iter()
                .all(|s| Vec3::from(s.center).is_finite() && s.radius.is_finite()),
            "Coordenadas inválidas ou triângulo degenerado"
        );
        ensure!(
            self.triangles
                .iter()
                .all(|t| t.material < self.materials.len())
                && self
                    .spheres
                    .iter()
                    .all(|s| s.material < self.materials.len() && s.radius > 0.0),
            "Geometria inválida"
        );
        let forward = Vec3::from(self.camera.target) - Vec3::from(self.camera.eye);
        ensure!(
            forward.is_finite()
                && Vec3::from(self.camera.up).is_finite()
                && forward.cross(Vec3::from(self.camera.up)).length_squared() > 1e-8
                && self.camera.fov > 0.0
                && self.camera.fov < 179.0,
            "Câmera inválida"
        );
        ensure!(
            Vec3::from(self.sun).is_finite() && Vec3::from(self.sun).length_squared() > 1e-8,
            "Sol inválido"
        );
        Ok(())
    }
    pub fn cornell() -> Self {
        let materials = vec![
            Material {
                color: [0.75, 0.75, 0.72],
                kind: 0,
            },
            Material {
                color: [0.7, 0.09, 0.06],
                kind: 0,
            },
            Material {
                color: [0.08, 0.5, 0.18],
                kind: 0,
            },
            Material {
                color: [0.85, 0.85, 0.85],
                kind: 1,
            },
            Material {
                color: [0.95, 0.98, 1.0],
                kind: 2,
            },
        ];
        let mut triangles = Vec::new();
        let mut quad = |a, b, c, d, m| {
            triangles.push(Triangle {
                vertices: [a, b, c],
                material: m,
            });
            triangles.push(Triangle {
                vertices: [a, c, d],
                material: m,
            });
        };
        quad(
            [-2., 0., -2.],
            [2., 0., -2.],
            [2., 0., 2.],
            [-2., 0., 2.],
            0,
        );
        quad(
            [-2., 3., -2.],
            [-2., 3., 2.],
            [2., 3., 2.],
            [2., 3., -2.],
            0,
        );
        // Back wall with an open window.
        quad(
            [-2., 0., -2.],
            [-2., 1., -2.],
            [2., 1., -2.],
            [2., 0., -2.],
            0,
        );
        quad(
            [-2., 2.5, -2.],
            [-2., 3., -2.],
            [2., 3., -2.],
            [2., 2.5, -2.],
            0,
        );
        quad(
            [-2., 1., -2.],
            [-2., 2.5, -2.],
            [-1., 2.5, -2.],
            [-1., 1., -2.],
            0,
        );
        quad(
            [1., 1., -2.],
            [1., 2.5, -2.],
            [2., 2.5, -2.],
            [2., 1., -2.],
            0,
        );
        quad(
            [-2., 0., 2.],
            [-2., 3., 2.],
            [-2., 3., -2.],
            [-2., 0., -2.],
            1,
        );
        quad([2., 0., -2.], [2., 3., -2.], [2., 3., 2.], [2., 0., 2.], 2);
        let lo = [-1.35, 0., -0.9];
        let hi = [-0.15, 1.15, 0.3];
        let [x, y, z] = lo;
        let [a, b, c] = hi;
        quad([x, y, z], [a, y, z], [a, b, z], [x, b, z], 3);
        quad([a, y, c], [x, y, c], [x, b, c], [a, b, c], 3);
        quad([x, y, c], [x, y, z], [x, b, z], [x, b, c], 3);
        quad([a, y, z], [a, y, c], [a, b, c], [a, b, z], 3);
        quad([x, b, z], [a, b, z], [a, b, c], [x, b, c], 3);
        Self {
            scene_id: Some(SceneId("cornell-default".into())),
            materials,
            triangles,
            spheres: vec![Sphere {
                center: [0.9, 0.65, -0.4],
                radius: 0.65,
                material: 4,
            }],
            camera: Camera {
                eye: [0., 1.55, 5.8],
                target: [0., 1.3, -0.2],
                up: [0., 1., 0.],
                fov: 45.,
            },
            sun: [-0.35, 0.65, 1.],
        }
    }

    /// Furnished architectural bedroom test scene, in metres and Y-up.
    pub fn bedroom() -> Self {
        let materials = vec![
            Material {
                color: [0.79, 0.77, 0.72],
                kind: 0,
            }, // warm wall
            Material {
                color: [0.30, 0.19, 0.11],
                kind: 0,
            }, // oak
            Material {
                color: [0.88, 0.87, 0.84],
                kind: 0,
            }, // cabinet
            Material {
                color: [0.57, 0.58, 0.59],
                kind: 0,
            }, // upholstery
            Material {
                color: [0.96, 0.95, 0.92],
                kind: 0,
            }, // bedding
            Material {
                color: [0.23, 0.22, 0.20],
                kind: 0,
            }, // dark accents
            Material {
                color: [0.72, 0.70, 0.66],
                kind: 1,
            }, // mirror
            Material {
                color: [0.32, 0.27, 0.21],
                kind: 0,
            }, // floor
            Material {
                color: [0.09, 0.10, 0.12],
                kind: 0,
            }, // TV
        ];
        let mut triangles = Vec::new();
        // Floor and three walls. The open front lets the test camera see inside.
        push_quad(
            &mut triangles,
            [-2.45, 0., -4.6],
            [2.45, 0., -4.6],
            [2.45, 0., 3.0],
            [-2.45, 0., 3.0],
            7,
        );
        push_quad(
            &mut triangles,
            [-2.45, 0., -4.6],
            [-2.45, 2.85, -4.6],
            [2.45, 2.85, -4.6],
            [2.45, 0., -4.6],
            0,
        );
        push_quad(
            &mut triangles,
            [-2.45, 0., 3.0],
            [-2.45, 2.85, 3.0],
            [-2.45, 2.85, -4.6],
            [-2.45, 0., -4.6],
            1,
        );
        push_quad(
            &mut triangles,
            [2.45, 0., -4.6],
            [2.45, 2.85, -4.6],
            [2.45, 2.85, 3.0],
            [2.45, 0., 3.0],
            0,
        );

        // Rear wall returns around a bedroom door.
        push_quad(
            &mut triangles,
            [-2.45, 0., -4.6],
            [-2.45, 2.85, -4.6],
            [-1.58, 2.85, -4.6],
            [-1.58, 0., -4.6],
            1,
        );
        push_quad(
            &mut triangles,
            [-0.78, 0., -4.6],
            [-0.78, 2.85, -4.6],
            [2.45, 2.85, -4.6],
            [2.45, 0., -4.6],
            0,
        );
        push_quad(
            &mut triangles,
            [-1.58, 2.15, -4.6],
            [-1.58, 2.85, -4.6],
            [-0.78, 2.85, -4.6],
            [-0.78, 2.15, -4.6],
            0,
        );
        push_box(
            &mut triangles,
            [-1.53, 0.02, -4.56],
            [-0.83, 2.10, -4.53],
            2,
        );
        push_box(
            &mut triangles,
            [-0.91, 0.92, -4.49],
            [-0.86, 1.00, -4.46],
            5,
        );

        // Dark oak wainscot and subtle vertical wall slats.
        push_box(&mut triangles, [-2.40, 0.55, -3.9], [-2.34, 1.38, 2.0], 1);
        for i in 0..13 {
            let z = -3.85 + i as f32 * 0.44;
            push_box(
                &mut triangles,
                [-2.325, 0.58, z],
                [-2.30, 1.35, z + 0.025],
                5,
            );
        }

        // Bed base, upholstered surround, mattress, duvet, headboard and pillows.
        push_box(&mut triangles, [-1.78, 0.12, -2.65], [0.52, 0.58, 2.15], 1);
        push_box(&mut triangles, [-1.87, 0.48, -2.78], [0.61, 0.76, -2.50], 3);
        push_box(&mut triangles, [-1.74, 0.58, -2.45], [0.48, 0.92, 2.02], 4);
        push_box(&mut triangles, [-1.72, 0.925, -0.65], [0.46, 0.94, 2.02], 3);
        push_box(&mut triangles, [-1.68, 0.95, -0.35], [0.42, 0.97, 2.02], 4);
        push_box(
            &mut triangles,
            [-1.60, 0.93, -2.32],
            [-0.66, 1.04, -1.50],
            3,
        );
        push_box(&mut triangles, [-0.60, 0.93, -2.32], [0.34, 1.04, -1.50], 3);
        push_box(&mut triangles, [-1.82, 0.05, 1.85], [-1.24, 0.62, 2.58], 1);

        // Floating desk, drawers and wall cabinetry at the rear.
        push_box(&mut triangles, [-0.30, 0.86, -4.12], [1.12, 0.98, -3.50], 1);
        push_box(&mut triangles, [0.35, 0.10, -4.08], [1.08, 0.84, -3.54], 2);
        for i in 0..3 {
            let y = 0.18 + i as f32 * 0.21;
            push_box(&mut triangles, [0.40, y, -3.51], [1.02, y + 0.17, -3.47], 2);
            push_box(
                &mut triangles,
                [0.60, y + 0.12, -3.44],
                [0.83, y + 0.145, -3.42],
                5,
            );
        }
        push_box(&mut triangles, [0.12, 0.98, -4.18], [1.08, 2.68, -3.82], 1);
        push_box(&mut triangles, [1.12, 0.08, -4.25], [2.28, 2.76, -3.94], 2);
        push_box(&mut triangles, [1.15, 0.08, -3.90], [1.20, 2.74, -3.84], 5);
        push_box(&mut triangles, [1.70, 0.55, -3.86], [1.74, 1.25, -3.80], 5);
        push_box(&mut triangles, [1.74, 0.55, -3.86], [1.78, 1.25, -3.80], 5);
        push_box(&mut triangles, [1.78, 0.55, -3.86], [1.82, 1.25, -3.80], 5);

        // Framed arched mirror. Upper semicircle and rectangular lower half.
        let cx = -0.02;
        let base_y = 1.18;
        let radius = 0.86;
        let z = -4.50;
        for i in 0..24 {
            let a0 = std::f32::consts::PI * i as f32 / 24.0;
            let a1 = std::f32::consts::PI * (i + 1) as f32 / 24.0;
            let p0 = [cx + radius * a0.cos(), base_y + radius * a0.sin(), z];
            let p1 = [cx + radius * a1.cos(), base_y + radius * a1.sin(), z];
            let q0 = [
                cx + (radius - 0.065) * a0.cos(),
                base_y + (radius - 0.065) * a0.sin(),
                z + 0.015,
            ];
            let q1 = [
                cx + (radius - 0.065) * a1.cos(),
                base_y + (radius - 0.065) * a1.sin(),
                z + 0.015,
            ];
            push_quad(&mut triangles, p0, p1, q1, q0, 2);
        }
        push_quad(
            &mut triangles,
            [cx - radius, base_y, z],
            [cx - radius, base_y + radius, z],
            [cx + radius, base_y + radius, z],
            [cx + radius, base_y, z],
            2,
        );
        push_quad(
            &mut triangles,
            [cx - radius + 0.065, base_y + 0.04, z + 0.015],
            [cx + radius - 0.065, base_y + 0.04, z + 0.015],
            [cx + radius - 0.065, base_y + radius - 0.04, z + 0.015],
            [cx - radius + 0.065, base_y + radius - 0.04, z + 0.015],
            6,
        );
        push_box(&mut triangles, [-0.88, 1.10, -4.30], [0.85, 1.22, -3.78], 1);

        // TV and low media console on the right wall.
        push_box(&mut triangles, [2.32, 1.12, -2.55], [2.36, 2.23, -0.63], 5);
        push_box(&mut triangles, [2.29, 1.18, -2.48], [2.31, 2.16, -0.70], 8);
        push_box(&mut triangles, [1.58, 0.60, -0.35], [2.38, 0.82, 2.30], 1);
        push_box(&mut triangles, [1.78, 0.08, 0.25], [2.40, 0.59, 2.40], 1);
        push_box(&mut triangles, [1.73, 0.58, 0.26], [2.28, 0.61, 2.32], 2);

        // Side window on the right wall with a light opening.
        push_quad(
            &mut triangles,
            [2.44, 1.42, -3.72],
            [2.44, 2.52, -3.72],
            [2.44, 2.52, -2.82],
            [2.44, 1.42, -2.82],
            0,
        );
        push_box(&mut triangles, [2.37, 1.39, -3.76], [2.46, 1.46, -2.78], 2);
        push_box(&mut triangles, [2.37, 2.48, -3.76], [2.46, 2.55, -2.78], 2);
        push_box(&mut triangles, [2.37, 1.42, -3.76], [2.46, 2.52, -3.69], 2);
        push_box(&mut triangles, [2.37, 1.42, -2.85], [2.46, 2.52, -2.78], 2);

        Self {
            scene_id: Some(SceneId("bedroom-test".into())),
            materials,
            triangles,
            spheres: vec![],
            camera: Camera {
                eye: [0.0, 1.62, 6.8],
                target: [0.0, 1.42, -1.15],
                up: [0.0, 1.0, 0.0],
                fov: 48.0,
            },
            sun: [0.42, 0.72, 0.55],
        }
    }
}
