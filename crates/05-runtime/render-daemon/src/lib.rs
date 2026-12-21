//! Runtime-level contracts and deterministic mock backend for development.
use protocol::{
    RenderError, RenderEvent, RenderId, RenderProgress, RenderRequest, RendererBackend,
};

pub struct MockRenderer;

impl RendererBackend for MockRenderer {
    fn start(
        &mut self,
        request: RenderRequest,
        emit: &mut dyn FnMut(RenderEvent),
    ) -> Result<(), RenderError> {
        emit(RenderEvent::Accepted {
            render_id: request.render_id.clone(),
        });
        emit(RenderEvent::Progress {
            render_id: request.render_id.clone(),
            progress: RenderProgress {
                fraction: 1.0,
                completed_units: 1,
                total_units: 1,
            },
        });
        emit(RenderEvent::Completed {
            render_id: request.render_id,
        });
        Ok(())
    }

    fn cancel(&mut self, render_id: &RenderId) -> Result<(), RenderError> {
        let _ = render_id;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::RenderSettings;
    use scene_graph::contracts::SceneId;

    #[test]
    fn mock_emits_terminal_event_without_gpu() {
        let request = RenderRequest {
            render_id: RenderId("test-1".into()),
            scene_id: SceneId("scene-1".into()),
            camera_id: scene_graph::contracts::CameraId("default".into()),
            settings: RenderSettings {
                width: 2,
                height: 2,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 2,
                denoise: false,
                upscale: false,
            },
        };
        let mut events = Vec::new();
        MockRenderer
            .start(request, &mut |event| events.push(event))
            .unwrap();
        assert!(matches!(events.last(), Some(RenderEvent::Completed { .. })));
    }
}
