//! Import boundary for SketchUp scene conversion. No native SketchUp API is linked here.
use scene_graph::scene::Scene;

pub trait SceneImporter {
    type Source;
    fn import(&self, source: Self::Source) -> Result<Scene, String>;
}
