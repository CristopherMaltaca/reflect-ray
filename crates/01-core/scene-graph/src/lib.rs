pub mod scene;
pub mod contracts;
pub use scene::{Camera, Material, Scene, Sphere, Triangle};

#[cfg(test)]
mod tests {
    use super::scene::Scene;

    #[test]
    fn mvp_scenes_validate_and_receive_ids() {
        let cornell = Scene::cornell();
        let bedroom = Scene::bedroom();
        assert!(cornell.validate().is_ok());
        assert!(bedroom.validate().is_ok());
        assert!(cornell.scene_id.is_some());
        assert!(bedroom.scene_id.is_some());
    }

    #[test]
    fn legacy_json_without_scene_id_remains_readable() {
        let mut json = serde_json::to_value(Scene::cornell()).unwrap();
        json.as_object_mut().unwrap().remove("scene_id");
        let scene: Scene = serde_json::from_value(json).unwrap();
        assert!(scene.scene_id.is_none());
        assert!(scene.validate().is_ok());
    }
}
