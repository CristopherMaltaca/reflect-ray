//! Local SketchUp scene import state; importing never submits a scene to the renderer.
use scene_graph::scene::Scene;
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SceneImportStatus {
    #[default]
    Empty,
    Loading,
    Loaded,
    Failed(String),
}

pub struct ImportedScene {
    pub name: String,
    pub scene: Scene,
}

#[derive(Default)]
pub struct SceneImportState {
    pub status: SceneImportStatus,
    pub current: Option<ImportedScene>,
}

impl SceneImportState {
    pub fn begin(&mut self) {
        self.status = SceneImportStatus::Loading;
    }

    pub fn cancel(&mut self) {
        self.status = if self.current.is_some() {
            SceneImportStatus::Loaded
        } else {
            SceneImportStatus::Empty
        };
    }

    pub fn complete(&mut self, path: PathBuf, result: Result<Scene, String>) {
        match result {
            Ok(scene) => {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("scene.json")
                    .to_owned();
                self.current = Some(ImportedScene { name, scene });
                self.status = SceneImportStatus::Loaded;
            }
            Err(error) => self.fail(error),
        }
    }

    pub fn fail(&mut self, error: String) {
        self.status = SceneImportStatus::Failed(error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene() -> Scene {
        Scene::cornell()
    }

    #[test]
    fn import_state_reports_loading_success_and_basic_scene_counts() {
        let mut state = SceneImportState::default();
        assert_eq!(state.status, SceneImportStatus::Empty);
        state.begin();
        assert_eq!(state.status, SceneImportStatus::Loading);
        state.complete(PathBuf::from("room.json"), Ok(scene()));
        assert_eq!(state.status, SceneImportStatus::Loaded);
        let imported = state.current.as_ref().unwrap();
        assert_eq!(imported.name, "room.json");
        assert!(!imported.scene.materials.is_empty());
        assert!(imported.scene.triangles.len() + imported.scene.spheres.len() > 0);
    }

    #[test]
    fn new_success_replaces_scene_but_failure_preserves_last_valid_scene() {
        let mut state = SceneImportState::default();
        state.complete(PathBuf::from("first.json"), Ok(scene()));
        let first_name = state.current.as_ref().unwrap().name.clone();

        state.begin();
        state.complete(PathBuf::from("bad.json"), Err("JSON inválido".into()));
        assert_eq!(
            state.status,
            SceneImportStatus::Failed("JSON inválido".into())
        );
        assert_eq!(state.current.as_ref().unwrap().name, first_name);

        state.complete(PathBuf::from("second.json"), Ok(scene()));
        assert_eq!(state.status, SceneImportStatus::Loaded);
        assert_eq!(state.current.as_ref().unwrap().name, "second.json");
    }

    #[test]
    fn cancelling_picker_clears_loading_without_reporting_an_error() {
        let mut empty = SceneImportState::default();
        empty.begin();
        empty.cancel();
        assert_eq!(empty.status, SceneImportStatus::Empty);

        let mut loaded = SceneImportState::default();
        loaded.complete(PathBuf::from("room.json"), Ok(scene()));
        loaded.begin();
        loaded.cancel();
        assert_eq!(loaded.status, SceneImportStatus::Loaded);
        assert_eq!(loaded.current.as_ref().unwrap().name, "room.json");
    }
}
