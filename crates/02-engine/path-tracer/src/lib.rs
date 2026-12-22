mod mock;
mod pipeline;
pub use control::{CancellationToken, EngineProgress};
mod control;
pub use mock::ControlledRenderError;
pub use mock::MockRenderer;
pub use pipeline::render;

use anyhow::Result;
use protocol::{Aovs, RenderError, RenderRequest};
use scene_graph::Scene;

/// Boundary for interchangeable render implementations owned by the engine.
///
/// The caller borrows the validated MVP scene and request for the duration of
/// the call. The returned AOVs own their CPU-visible pixel data. A GPU backend
/// may stage or map data internally, while the transport remains outside this
/// trait. Progress and cancellation are reserved for a later protocol revision.
pub trait RendererBackend: Send {
    /// Executes one request and returns the beauty, albedo, and normal buffers.
    fn render(&mut self, scene: &Scene, request: &RenderRequest) -> Result<Aovs, RenderError>;

    /// Controlled form. Backends can override it for cooperative progress and cancellation.
    fn render_controlled(
        &mut self,
        scene: &Scene,
        request: &RenderRequest,
        token: &CancellationToken,
        progress: &mut dyn FnMut(EngineProgress),
    ) -> Result<Aovs, RenderError> {
        if token.is_cancelled() {
            return Err(control::cancelled_error());
        }
        let output = self.render(scene, request)?;
        progress(EngineProgress::complete(request.render_id.clone()));
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{RenderErrorCode, RenderId, RenderSettings};
    use scene_graph::contracts::{CameraId, SceneId};

    struct ContractBackend;
    impl RendererBackend for ContractBackend {
        fn render(&mut self, _scene: &Scene, request: &RenderRequest) -> Result<Aovs, RenderError> {
            if request.settings.width == 0 {
                return Err(RenderError {
                    code: RenderErrorCode::InvalidSettings,
                    message: "width must be positive".into(),
                });
            }
            Ok(Aovs {
                width: request.settings.width,
                height: request.settings.height,
                beauty: Vec::new(),
                albedo: Vec::new(),
                normal: Vec::new(),
            })
        }
    }

    #[test]
    fn backend_can_be_used_behind_trait_and_propagates_errors() {
        let scene = Scene::cornell();
        let request = RenderRequest {
            render_id: RenderId("render-test".into()),
            scene_id: SceneId("scene-test".into()),
            camera_id: CameraId("camera-test".into()),
            settings: RenderSettings {
                width: 8,
                height: 4,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 1,
                denoise: false,
                upscale: false,
            },
        };
        let backend: &mut dyn RendererBackend = &mut ContractBackend;
        let output = backend.render(&scene, &request).unwrap();
        assert_eq!((output.width, output.height), (8, 4));
        let invalid = RenderRequest {
            settings: RenderSettings {
                width: 0,
                ..request.settings
            },
            ..request
        };
        assert!(matches!(
            backend.render(&scene, &invalid),
            Err(RenderError {
                code: RenderErrorCode::InvalidSettings,
                ..
            })
        ));
    }

    #[test]
    fn existing_path_tracer_shader_parses() {
        let shader = include_str!("../../shaders/raygen.wgsl");
        let module = naga::front::wgsl::parse_str(shader).expect("WGSL inválido");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("shader inválido");
    }
}
