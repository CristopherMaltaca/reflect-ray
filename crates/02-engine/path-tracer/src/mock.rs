use crate::RendererBackend;
use protocol::{Aovs, RenderError, RenderErrorCode, RenderRequest};
use scene_graph::Scene;

/// Maximum image size for the constant-buffer mock, measured in pixels.
/// Three RGBA32F buffers use 48 bytes per pixel, so this caps storage at 48 MiB.
pub const MAX_MOCK_PIXELS: usize = 1_048_576;

/// Deterministic CPU-only backend for exercising the engine renderer contract.
///
/// It does not inspect scene geometry or simulate lighting. Beauty and albedo
/// are constant neutral colors, while normals point along +Z. The returned
/// `Aovs` owns all pixel vectors. Inputs are borrowed for the call and no GPU
/// resources or copies of the scene are created.
///
/// # Example
///
/// ```
/// use path_tracer::{MockRenderer, RendererBackend};
/// use protocol::{RenderId, RenderRequest, RenderSettings};
/// use scene_graph::{contracts::{CameraId, SceneId}, Scene};
///
/// let scene = Scene::cornell();
/// let request = RenderRequest {
///     render_id: RenderId("example".into()),
///     scene_id: SceneId("cornell".into()),
///     camera_id: CameraId("main".into()),
///     settings: RenderSettings { width: 2, height: 2, samples_per_pixel: 1, seed: 0,
///         max_bounces: 1, denoise: false, upscale: false },
/// };
/// let aovs = MockRenderer.render(&scene, &request).unwrap();
/// assert_eq!(aovs.beauty.len(), 4);
/// ```
#[derive(Clone, Copy, Debug, Default)]
pub struct MockRenderer;

impl RendererBackend for MockRenderer {
    fn render(&mut self, scene: &Scene, request: &RenderRequest) -> Result<Aovs, RenderError> {
        scene.validate().map_err(|error| RenderError {
            code: RenderErrorCode::InvalidScene,
            message: error.to_string(),
        })?;
        request.settings.validate()?;
        let pixels = (request.settings.width as usize)
            .checked_mul(request.settings.height as usize)
            .ok_or_else(|| RenderError {
                code: RenderErrorCode::InvalidSettings,
                message: "Dimensões excedem o espaço de endereçamento".into(),
            })?;
        if pixels > MAX_MOCK_PIXELS {
            return Err(RenderError {
                code: RenderErrorCode::InvalidSettings,
                message: format!("Mock limita imagens a {MAX_MOCK_PIXELS} pixels"),
            });
        }

        Ok(Aovs {
            width: request.settings.width,
            height: request.settings.height,
            beauty: vec![[0.18, 0.18, 0.18, 1.0]; pixels],
            albedo: vec![[0.5, 0.5, 0.5, 1.0]; pixels],
            normal: vec![[0.0, 0.0, 1.0, 1.0]; pixels],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{RenderId, RenderSettings};
    use scene_graph::contracts::{CameraId, SceneId};

    fn request(width: u32, height: u32) -> RenderRequest {
        RenderRequest {
            render_id: RenderId("mock-test".into()),
            scene_id: SceneId("scene-test".into()),
            camera_id: CameraId("camera-test".into()),
            settings: RenderSettings {
                width,
                height,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 1,
                denoise: false,
                upscale: false,
            },
        }
    }

    #[test]
    fn returns_constant_owned_aovs_with_requested_dimensions() {
        let scene = Scene::cornell();
        let mut backend: Box<dyn RendererBackend> = Box::new(MockRenderer);
        let output = backend.render(&scene, &request(3, 2)).unwrap();
        assert_eq!((output.width, output.height), (3, 2));
        assert_eq!(output.beauty.len(), 6);
        assert_eq!(output.albedo.len(), 6);
        assert_eq!(output.normal.len(), 6);
        assert!(output
            .beauty
            .iter()
            .all(|pixel| *pixel == [0.18, 0.18, 0.18, 1.0]));
        assert!(output
            .albedo
            .iter()
            .all(|pixel| *pixel == [0.5, 0.5, 0.5, 1.0]));
        assert!(output
            .normal
            .iter()
            .all(|pixel| *pixel == [0.0, 0.0, 1.0, 1.0]));
    }

    #[test]
    fn equivalent_requests_are_deterministic() {
        let scene = Scene::cornell();
        let mut a = MockRenderer;
        let mut b = MockRenderer;
        let x = a.render(&scene, &request(4, 3)).unwrap();
        let y = b.render(&scene, &request(4, 3)).unwrap();
        assert_eq!(x.beauty, y.beauty);
        assert_eq!(x.albedo, y.albedo);
        assert_eq!(x.normal, y.normal);
    }

    #[test]
    fn rejects_invalid_and_excessive_dimensions_before_allocation() {
        let scene = Scene::cornell();
        let mut backend = MockRenderer;
        for result in [
            backend.render(&scene, &request(0, 2)),
            backend.render(&scene, &request(2048, 2048)),
            backend.render(&scene, &request(u32::MAX, u32::MAX)),
        ] {
            assert!(matches!(
                result,
                Err(RenderError {
                    code: RenderErrorCode::InvalidSettings,
                    ..
                })
            ));
        }
    }

    #[test]
    fn rejects_invalid_scene() {
        let mut scene = Scene::cornell();
        scene.triangles[0].material = usize::MAX;
        assert!(matches!(
            MockRenderer.render(&scene, &request(1, 1)),
            Err(RenderError {
                code: RenderErrorCode::InvalidScene,
                ..
            })
        ));
    }
}
