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
    pub materials: Vec<Material>,
    pub triangles: Vec<Triangle>,
    #[serde(default)]
    pub spheres: Vec<Sphere>,
    pub camera: Camera,
    /// Direction from the surface toward the sun.
    pub sun: [f32; 3],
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
}
