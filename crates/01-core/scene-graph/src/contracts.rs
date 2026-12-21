//! Versionable scene types shared across application and worker boundaries.
use serde::{Deserialize, Serialize};

/// Stable identifier assigned by the project layer.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SceneId(pub String);

macro_rules! id_type {
    ($($name:ident),+ $(,)?) => {$ (
        #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub struct $name(pub String);
    )+};
}
id_type!(MeshId, MaterialId, TextureId, ObjectId, CameraId, LightId);

/// Position in metres, normal in object space, and UV in texture space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Geometry {
    pub id: MeshId,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Texture {
    pub id: TextureId,
    /// Application-defined resource URI, resolved only by a trusted host.
    pub uri: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Material {
    pub id: MaterialId,
    pub base_color: [f32; 4],
    pub roughness: f32,
    pub metallic: f32,
    pub emission: [f32; 3],
    pub base_color_texture: Option<TextureId>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeshInstance {
    pub mesh: MeshId,
    pub material: MaterialId,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneObject {
    pub id: ObjectId,
    pub transform: Transform,
    pub instance: MeshInstance,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Projection {
    Perspective { vertical_fov_degrees: f32 },
    Orthographic { vertical_size: f32 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneCamera {
    pub id: CameraId,
    pub transform: Transform,
    pub projection: Projection,
    pub near_clip: f32,
    pub far_clip: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum SceneLightKind {
    Point {
        position: [f32; 3],
    },
    Directional {
        direction: [f32; 3],
    },
    Area {
        transform: Transform,
        size: [f32; 2],
    },
    Environment {
        texture: Option<TextureId>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneLight {
    pub id: LightId,
    pub color: [f32; 3],
    pub intensity: f32,
    pub kind: SceneLightKind,
}

/// Portable scene contract, independent of the legacy MVP JSON schema.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneGraph {
    pub id: SceneId,
    pub objects: Vec<SceneObject>,
    pub meshes: Vec<Geometry>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
    pub cameras: Vec<SceneCamera>,
    pub lights: Vec<SceneLight>,
    pub metadata: std::collections::BTreeMap<String, String>,
}

impl SceneGraph {
    /// Checks IDs, mesh indices, and references without accessing external resources.
    pub fn validate(&self) -> Result<(), String> {
        fn unique<'a>(ids: impl Iterator<Item = &'a str>) -> bool {
            let mut seen = std::collections::HashSet::new();
            ids.into_iter().all(|id| !id.is_empty() && seen.insert(id))
        }
        if self.id.0.is_empty()
            || !unique(self.objects.iter().map(|x| x.id.0.as_str()))
            || !unique(self.meshes.iter().map(|x| x.id.0.as_str()))
            || !unique(self.materials.iter().map(|x| x.id.0.as_str()))
            || !unique(self.textures.iter().map(|x| x.id.0.as_str()))
            || !unique(self.cameras.iter().map(|x| x.id.0.as_str()))
            || !unique(self.lights.iter().map(|x| x.id.0.as_str()))
        {
            return Err("IDs vazios ou duplicados".into());
        }
        for mesh in &self.meshes {
            if mesh.indices.len() % 3 != 0
                || mesh
                    .indices
                    .iter()
                    .any(|&i| i as usize >= mesh.vertices.len())
            {
                return Err("índices de malha inválidos".into());
            }
        }
        for object in &self.objects {
            if !self.meshes.iter().any(|x| x.id == object.instance.mesh)
                || !self
                    .materials
                    .iter()
                    .any(|x| x.id == object.instance.material)
            {
                return Err("referência de objeto inválida".into());
            }
        }
        for material in &self.materials {
            if let Some(id) = &material.base_color_texture {
                if !self.textures.iter().any(|x| &x.id == id) {
                    return Err("textura inexistente".into());
                }
            }
        }
        for light in &self.lights {
            if let SceneLightKind::Environment { texture: Some(id) } = &light.kind {
                if !self.textures.iter().any(|x| &x.id == id) {
                    return Err("textura de ambiente inexistente".into());
                }
            }
        }
        Ok(())
    }
}

/// Column-major affine transform represented without a graphics-library type.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub matrix: [[f32; 4]; 4],
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            matrix: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }
}

/// Indexed triangle mesh. Coordinate convention is project-defined and serialized explicitly.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub transform: Transform,
    pub material_index: u32,
}

/// Renderer-independent physically based material values.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct MaterialPbr {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum LightKind {
    Directional,
    Point,
    Spot,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Light {
    pub kind: LightKind,
    pub color: [f32; 3],
    pub intensity: f32,
    pub position: [f32; 3],
    pub direction: [f32; 3],
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct CameraContract {
    pub transform: Transform,
    pub vertical_fov_degrees: f32,
    pub near_clip: f32,
    pub far_clip: f32,
}

/// New versionable scene envelope for project and IPC contracts.
/// The existing `Scene` type remains the persisted MVP schema until its conversion is reviewed.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneDocument {
    pub schema_version: u16,
    pub scene_id: SceneId,
    pub meshes: Vec<Mesh>,
    pub materials: Vec<MaterialPbr>,
    pub lights: Vec<Light>,
    pub camera: CameraContract,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_scene_and_invalid_references() {
        let mut scene = SceneGraph {
            id: SceneId("scene".into()),
            objects: vec![SceneObject {
                id: ObjectId("object".into()),
                transform: Transform::default(),
                instance: MeshInstance {
                    mesh: MeshId("mesh".into()),
                    material: MaterialId("mat".into()),
                },
            }],
            meshes: vec![Geometry {
                id: MeshId("mesh".into()),
                vertices: vec![
                    Vertex {
                        position: [0.0; 3],
                        normal: [0.0, 0.0, 1.0],
                        uv: [0.0; 2]
                    };
                    3
                ],
                indices: vec![0, 1, 2],
            }],
            materials: vec![Material {
                id: MaterialId("mat".into()),
                base_color: [1.0; 4],
                roughness: 0.5,
                metallic: 0.0,
                emission: [0.0; 3],
                base_color_texture: None,
            }],
            textures: vec![],
            cameras: vec![],
            lights: vec![],
            metadata: Default::default(),
        };
        assert!(scene.validate().is_ok());
        let encoded = serde_json::to_string(&scene).unwrap();
        assert!(serde_json::from_str::<SceneGraph>(&encoded)
            .unwrap()
            .validate()
            .is_ok());
        scene.objects[0].instance.material = MaterialId("missing".into());
        assert!(scene.validate().is_err());
        scene.objects[0].instance.material = MaterialId("mat".into());
        scene.meshes[0].indices[0] = 3;
        assert!(scene.validate().is_err());
    }
}
