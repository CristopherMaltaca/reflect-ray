use crate::{control::cancelled_error, CancellationToken, EngineProgress, RendererBackend};
use protocol::{Aovs, RenderError, RenderErrorCode, RenderRequest};
use scene_graph::Scene;

/// Maximum image size for the synthetic-buffer mock, measured in pixels.
/// Three RGBA32F buffers use 48 bytes per pixel, so this caps storage at 48 MiB.
pub const MAX_MOCK_PIXELS: usize = 1_048_576;

/// Deterministic CPU-only backend for exercising the engine renderer contract.
///
/// It does not inspect scene geometry or simulate physical lighting. It creates
/// a small spatial color chart with deterministic noise in Beauty only, using
/// the same region map for Albedo and signed unit-vector Normals. The returned
/// `Aovs` owns its pixel vectors. Inputs are borrowed and no GPU resources or
/// copies of the scene are created.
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

/// Typed outcome for controlled rendering, distinguishing cooperative cancellation
/// from an operational renderer error without inspecting error text or token state.
#[derive(Debug)]
pub enum ControlledRenderError {
    Cancelled,
    Failed(RenderError),
}

#[derive(Clone, Copy)]
struct Sample {
    albedo: [f32; 3],
    normal: [f32; 3],
    illumination: f32,
}

fn sample_at(x: u32, y: u32, width: u32, height: u32) -> Sample {
    let u = if width <= 1 {
        0.0
    } else {
        x as f32 / (width - 1) as f32
    };
    let v = if height <= 1 {
        0.0
    } else {
        y as f32 / (height - 1) as f32
    };
    // Deliberate asymmetric chart regions make orientation visible.
    let (albedo, normal) = if u < 0.5 && v < 0.5 {
        ([0.82, 0.18, 0.12], [0.0, 0.0, 1.0])
    } else if u >= 0.5 && v < 0.5 {
        ([0.12, 0.68, 0.24], [0.0, 0.6, 0.8])
    } else if u < 0.5 {
        ([0.12, 0.28, 0.86], [0.6, 0.0, 0.8])
    } else {
        ([0.88, 0.72, 0.14], [0.0, -0.6, 0.8])
    };
    let illumination = 0.25 + 0.65 * (0.65 * u + 0.35 * (1.0 - v));
    Sample {
        albedo,
        normal,
        illumination,
    }
}

fn noise(x: u32, y: u32) -> f32 {
    // Fixed integer hash, independent of platform RNG state and request IDs.
    let mut value = x.wrapping_mul(0x9E37_79B9) ^ y.wrapping_mul(0x85EB_CA6B) ^ 0xC2B2_AE35;
    value ^= value >> 16;
    value = value.wrapping_mul(0x7FEB_352D);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846C_A68B);
    value ^= value >> 16;
    (value as f32 / u32::MAX as f32 - 0.5) * 0.04
}

impl RendererBackend for MockRenderer {
    fn render(&mut self, scene: &Scene, request: &RenderRequest) -> Result<Aovs, RenderError> {
        self.render_controlled(scene, request, &CancellationToken::new(), &mut |_| {})
    }

    fn render_controlled(
        &mut self,
        scene: &Scene,
        request: &RenderRequest,
        token: &CancellationToken,
        progress: &mut dyn FnMut(EngineProgress),
    ) -> Result<Aovs, RenderError> {
        self.render_controlled_typed(scene, request, token, progress)
            .map_err(|error| match error {
                ControlledRenderError::Cancelled => cancelled_error(),
                ControlledRenderError::Failed(error) => error,
            })
    }
}

impl MockRenderer {
    /// Controlled form with an unambiguous cancellation result for runtime adapters.
    pub fn render_controlled_typed(
        &mut self,
        scene: &Scene,
        request: &RenderRequest,
        token: &CancellationToken,
        progress: &mut dyn FnMut(EngineProgress),
    ) -> Result<Aovs, ControlledRenderError> {
        if token.is_cancelled() {
            return Err(ControlledRenderError::Cancelled);
        }
        scene.validate().map_err(|error| {
            ControlledRenderError::Failed(RenderError {
                code: RenderErrorCode::InvalidScene,
                message: error.to_string(),
            })
        })?;
        request
            .settings
            .validate()
            .map_err(ControlledRenderError::Failed)?;
        let pixels = (request.settings.width as usize)
            .checked_mul(request.settings.height as usize)
            .ok_or_else(|| {
                ControlledRenderError::Failed(RenderError {
                    code: RenderErrorCode::InvalidSettings,
                    message: "Dimensões excedem o espaço de endereçamento".into(),
                })
            })?;
        if pixels > MAX_MOCK_PIXELS {
            return Err(ControlledRenderError::Failed(RenderError {
                code: RenderErrorCode::InvalidSettings,
                message: format!("Mock limita imagens a {MAX_MOCK_PIXELS} pixels"),
            }));
        }
        if token.is_cancelled() {
            return Err(ControlledRenderError::Cancelled);
        }

        let mut beauty = Vec::with_capacity(pixels);
        let mut albedo = Vec::with_capacity(pixels);
        let mut normal = Vec::with_capacity(pixels);
        for y in 0..request.settings.height {
            if token.is_cancelled() {
                return Err(ControlledRenderError::Cancelled);
            }
            for x in 0..request.settings.width {
                let sample = sample_at(x, y, request.settings.width, request.settings.height);
                let grain = noise(x, y);
                beauty.push([
                    (sample.albedo[0] * sample.illumination + grain).clamp(0.0, 1.0),
                    (sample.albedo[1] * sample.illumination + grain).clamp(0.0, 1.0),
                    (sample.albedo[2] * sample.illumination + grain).clamp(0.0, 1.0),
                    1.0,
                ]);
                albedo.push([sample.albedo[0], sample.albedo[1], sample.albedo[2], 1.0]);
                normal.push([sample.normal[0], sample.normal[1], sample.normal[2], 1.0]);
            }
            progress(EngineProgress::new(
                request.render_id.clone(),
                u64::from(y + 1),
                u64::from(request.settings.height),
            ));
        }
        Ok(Aovs {
            width: request.settings.width,
            height: request.settings.height,
            beauty,
            albedo,
            normal,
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
    fn returns_spatially_varying_coherent_aovs_with_requested_dimensions() {
        let scene = Scene::cornell();
        let mut backend: Box<dyn RendererBackend> = Box::new(MockRenderer);
        let output = backend.render(&scene, &request(3, 2)).unwrap();
        assert_eq!((output.width, output.height), (3, 2));
        assert_eq!(output.beauty.len(), 6);
        assert_eq!(output.albedo.len(), 6);
        assert_eq!(output.normal.len(), 6);
        assert_ne!(output.beauty[0], output.beauty[5]);
        assert_ne!(output.albedo[0], output.albedo[5]);
        assert_ne!(output.normal[0], output.normal[5]);
        assert_eq!(output.albedo[0], [0.82, 0.18, 0.12, 1.0]);
        assert_eq!(output.normal[0], [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(output.normal[5], [0.0, -0.6, 0.8, 1.0]);
        assert!(output
            .beauty
            .iter()
            .flatten()
            .all(|value| value.is_finite()));
        assert!(output
            .normal
            .iter()
            .all(|n| (n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.0).abs() < 1e-6));
        assert!(output.albedo.iter().all(|a| a[3] == 1.0));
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

    #[test]
    fn controlled_render_reports_progress_and_completes() {
        let req = request(3, 4);
        let id = req.render_id.clone();
        let mut progress = Vec::new();
        let result = MockRenderer
            .render_controlled(
                &Scene::cornell(),
                &req,
                &CancellationToken::new(),
                &mut |p| progress.push(p),
            )
            .unwrap();
        assert_eq!(result.beauty.len(), 12);
        assert_eq!(progress.len(), 4);
        assert!(progress
            .iter()
            .all(|p| p.render_id == id && (0.0..=1.0).contains(&p.fraction)));
        assert!(progress.windows(2).all(|w| w[0].fraction <= w[1].fraction));
    }

    #[test]
    fn controlled_render_cancels_before_and_during_work() {
        let scene = Scene::cornell();
        let token = CancellationToken::new();
        token.cancel();
        assert!(matches!(
            MockRenderer.render_controlled(&scene, &request(2, 3), &token, &mut |_| {}),
            Err(RenderError {
                code: RenderErrorCode::InternalError,
                ..
            })
        ));
        let token = CancellationToken::new();
        let cancel = token.clone();
        let mut count = 0;
        let result = MockRenderer.render_controlled(&scene, &request(2, 5), &token, &mut |_| {
            count += 1;
            if count == 2 {
                cancel.cancel();
            }
        });
        assert!(matches!(
            result,
            Err(RenderError {
                code: RenderErrorCode::InternalError,
                ..
            })
        ));
        assert_eq!(count, 2);
    }

    #[test]
    fn cancellation_tokens_are_independent() {
        let a = CancellationToken::new();
        let b = CancellationToken::new();
        a.cancel();
        assert!(a.is_cancelled());
        assert!(!b.is_cancelled());
    }

    #[test]
    fn supports_minimum_and_non_square_images() {
        let scene = Scene::cornell();
        for (width, height) in [(1, 1), (1, 4), (5, 1), (7, 3)] {
            let result = MockRenderer
                .render(&scene, &request(width, height))
                .unwrap();
            assert_eq!(result.beauty.len(), (width * height) as usize);
            assert_eq!(result.albedo.len(), result.beauty.len());
            assert_eq!(result.normal.len(), result.beauty.len());
        }
    }

    #[test]
    fn albedo_is_unlit_and_noise_is_only_in_beauty() {
        let scene = Scene::cornell();
        let output = MockRenderer.render(&scene, &request(8, 6)).unwrap();
        for y in 0..6 {
            for x in 0..8 {
                let i = (y * 8 + x) as usize;
                let sample = sample_at(x, y, 8, 6);
                assert_eq!(
                    output.albedo[i],
                    [sample.albedo[0], sample.albedo[1], sample.albedo[2], 1.0]
                );
                assert!(output.beauty[i][0].is_finite());
            }
        }
        assert!(output
            .beauty
            .iter()
            .zip(&output.albedo)
            .any(|(b, a)| (b[0] - a[0]).abs() > 0.01));
    }
}
