//! Import boundary for SketchUp scene conversion. No native SketchUp API is linked here.
use scene_graph::scene::Scene;
use std::path::PathBuf;

pub trait SceneImporter {
    type Source;
    fn import(&self, source: Self::Source) -> Result<Scene, String>;
}

/// Loads the legacy JSON scene exported by the existing SketchUp Ruby exporter.
/// The importer performs local file I/O only and does not contact SketchUp or a renderer.
#[derive(Clone, Copy, Debug, Default)]
pub struct LocalSceneImporter;

impl SceneImporter for LocalSceneImporter {
    type Source = PathBuf;

    fn import(&self, source: Self::Source) -> Result<Scene, String> {
        Scene::load(&source).map_err(|error| format!("{}: {error:#}", source.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join(name)
    }

    #[test]
    fn imports_valid_legacy_scene_json() {
        let scene = LocalSceneImporter
            .import(fixture("valid-scene.json"))
            .unwrap();
        assert_eq!(scene.materials.len(), 1);
        assert_eq!(scene.triangles.len(), 1);
        assert!(scene.spheres.is_empty());
    }

    #[test]
    fn rejects_invalid_json_and_scenes_that_fail_legacy_validation() {
        let invalid_json = LocalSceneImporter.import(fixture("invalid-json.json"));
        assert!(matches!(invalid_json, Err(error) if error.contains("invalid-json.json")));
        let invalid_scene = LocalSceneImporter.import(fixture("invalid-scene.json"));
        assert!(matches!(invalid_scene, Err(error) if error.contains("Cena sem materiais")));
    }

    #[test]
    fn reports_missing_local_files() {
        let missing = std::env::temp_dir().join(format!(
            "reflect-ray-missing-scene-{}.json",
            std::process::id()
        ));
        let result = LocalSceneImporter.import(missing.clone());
        assert!(matches!(result, Err(error) if error.contains(&missing.display().to_string())));
    }
}
