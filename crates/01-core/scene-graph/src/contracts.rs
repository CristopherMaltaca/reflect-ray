//! Versionable scene types shared across application and worker boundaries.
use serde::{Deserialize, Serialize};

/// Stable identifier assigned by the project layer.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SceneId(pub String);

/// Column-major affine transform represented without a graphics-library type.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub matrix: [[f32; 4]; 4],
}

impl Default for Transform {
    fn default() -> Self {
        Self { matrix: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] }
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
pub enum LightKind { Directional, Point, Spot }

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
