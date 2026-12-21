//! In-process transport mock. It provides deterministic lifecycle events and never touches a GPU.
use protocol::{IpcError, RenderCommand, RenderEvent, RenderIpc, RenderProgress};
use std::collections::VecDeque;

#[derive(Default)]
pub struct MockIpcClient {
    events: VecDeque<RenderEvent>,
}

impl RenderIpc for MockIpcClient {
    fn send(&mut self, command: RenderCommand) -> Result<(), IpcError> {
        match command {
            RenderCommand::Start(request) => {
                let id = request.render_id;
                self.events.push_back(RenderEvent::Accepted {
                    render_id: id.clone(),
                });
                self.events.push_back(RenderEvent::Progress {
                    render_id: id.clone(),
                    progress: RenderProgress {
                        fraction: 0.5,
                        completed_units: 1,
                        total_units: 2,
                    },
                });
                self.events
                    .push_back(RenderEvent::Completed { render_id: id });
            }
            RenderCommand::Cancel { render_id } => {
                self.events.push_back(RenderEvent::Cancelled { render_id })
            }
            RenderCommand::Ping { request_id } => {
                self.events.push_back(RenderEvent::Pong { request_id })
            }
            RenderCommand::GetStatus {
                request_id,
                render_id,
            } => self.events.push_back(RenderEvent::Status {
                request_id,
                render_id,
                status: protocol::RenderStatus::Idle,
            }),
            RenderCommand::Shutdown { .. } => {}
        }
        Ok(())
    }

    fn try_recv(&mut self) -> Result<Option<RenderEvent>, IpcError> {
        Ok(self.events.pop_front())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{RenderId, RenderRequest, RenderSettings};
    use scene_graph::contracts::SceneId;

    #[test]
    fn mock_sends_start_and_returns_progress_and_completion() {
        let mut ipc = MockIpcClient::default();
        ipc.send(RenderCommand::Start(RenderRequest {
            render_id: RenderId("render-1".into()),
            scene_id: SceneId("scene-1".into()),
            camera_id: scene_graph::contracts::CameraId("default".into()),
            settings: RenderSettings {
                width: 4,
                height: 4,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 2,
                denoise: false,
                upscale: false,
            },
        }))
        .unwrap();
        assert!(matches!(
            ipc.try_recv().unwrap(),
            Some(RenderEvent::Accepted { .. })
        ));
        assert!(matches!(
            ipc.try_recv().unwrap(),
            Some(RenderEvent::Progress { .. })
        ));
        assert!(matches!(
            ipc.try_recv().unwrap(),
            Some(RenderEvent::Completed { .. })
        ));
        assert!(ipc.try_recv().unwrap().is_none());
    }
}
