//! Render state reducer kept independent of GPUI widgets.
use crate::state::ipc_client::{IpcClient, MockIpcClient};
use protocol::{IpcError, RenderEvent, RenderId, RenderProgress, RenderRequest, RenderStatus};

#[derive(Clone, Debug)]
pub struct RenderSession {
    pub render_id: Option<RenderId>,
    pub status: RenderStatus,
    pub progress: Option<RenderProgress>,
    pub error: Option<String>,
}

impl Default for RenderSession {
    fn default() -> Self {
        Self {
            render_id: None,
            status: RenderStatus::Idle,
            progress: None,
            error: None,
        }
    }
}

#[derive(Default)]
pub struct ProjectState {
    client: IpcClient<MockIpcClient>,
    pub render: RenderSession,
}

impl ProjectState {
    pub fn start_render(&mut self, request: RenderRequest) -> Result<(), IpcError> {
        self.render = RenderSession {
            render_id: Some(request.render_id.clone()),
            status: RenderStatus::Preparing,
            progress: None,
            error: None,
        };
        if let Err(error) = self.client.start(request) {
            self.fail(error.message.clone());
            return Err(error);
        }
        Ok(())
    }

    pub fn cancel_render(&mut self) -> Result<(), IpcError> {
        if matches!(
            self.render.status,
            RenderStatus::Idle
                | RenderStatus::Completed
                | RenderStatus::Cancelled
                | RenderStatus::Failed
        ) {
            return Err(IpcError {
                message: "não existe renderização em andamento para cancelar".into(),
            });
        }
        match self.client.cancel() {
            Ok(()) => Ok(()),
            Err(error) => {
                self.fail(error.message.clone());
                Err(error)
            }
        }
    }

    pub fn query_render_status(&mut self) -> Result<(), IpcError> {
        let Some(render_id) = self.render.render_id.clone() else {
            return Err(IpcError {
                message: "não existe renderização para consultar".into(),
            });
        };
        if let Err(error) = self.client.request_status(render_id) {
            self.fail(error.message.clone());
            return Err(error);
        }
        Ok(())
    }

    /// Applies one communication event, returning false when the queue is empty.
    pub fn poll_one(&mut self) -> Result<bool, IpcError> {
        let event = match self.client.poll_next() {
            Ok(Some(event)) => event,
            Ok(None) => return Ok(false),
            Err(error) => {
                self.fail(error.message.clone());
                return Err(error);
            }
        };
        self.apply(event);
        Ok(true)
    }

    pub fn pump_all(&mut self) -> Result<usize, IpcError> {
        let mut count = 0;
        while self.poll_one()? {
            count += 1;
        }
        Ok(count)
    }

    #[cfg(test)]
    pub fn stale_event_count(&self) -> u64 {
        self.client.stale_event_count()
    }

    #[cfg(test)]
    pub fn mock_mut(&mut self) -> &mut MockIpcClient {
        self.client.transport_mut()
    }

    fn apply(&mut self, event: RenderEvent) {
        match event {
            RenderEvent::Ready { .. } | RenderEvent::Pong { .. } => {}
            RenderEvent::Status {
                status, render_id, ..
            } => {
                if self.is_current(&render_id) {
                    self.transition(status);
                }
            }
            RenderEvent::Accepted { .. } => {}
            RenderEvent::Progress { progress, .. } => {
                if self
                    .render
                    .status
                    .can_transition_to(RenderStatus::Rendering)
                    || self.render.status == RenderStatus::Rendering
                {
                    self.render.status = RenderStatus::Rendering;
                    let previous = self
                        .render
                        .progress
                        .map(|value| value.fraction)
                        .unwrap_or(0.0);
                    if progress.fraction >= previous {
                        self.render.progress = Some(progress);
                    }
                }
            }
            RenderEvent::FrameReady { .. } => {}
            RenderEvent::Completed { .. } => self.transition(RenderStatus::Completed),
            RenderEvent::Cancelled { .. } => self.transition(RenderStatus::Cancelled),
            RenderEvent::Failed { error, .. } => {
                self.render.status = RenderStatus::Failed;
                self.render.error = Some(error.message);
            }
        }
    }

    fn transition(&mut self, next: RenderStatus) {
        if self.render.status == next || self.render.status.can_transition_to(next) {
            self.render.status = next;
        }
    }

    fn is_current(&self, render_id: &RenderId) -> bool {
        self.render.render_id.as_ref() == Some(render_id)
    }

    fn fail(&mut self, message: String) {
        self.render.status = RenderStatus::Failed;
        self.render.error = Some(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::RenderSettings;
    use scene_graph::contracts::{CameraId, SceneId};

    fn request(id: &str) -> RenderRequest {
        RenderRequest {
            render_id: RenderId(id.into()),
            scene_id: SceneId("scene-1".into()),
            camera_id: CameraId("camera-1".into()),
            settings: RenderSettings {
                width: 32,
                height: 24,
                samples_per_pixel: 2,
                seed: 0,
                max_bounces: 2,
                denoise: false,
                upscale: false,
            },
        }
    }

    #[test]
    fn state_tracks_preparation_progress_and_completion() {
        let mut state = ProjectState::default();
        state.start_render(request("render-1")).unwrap();
        assert_eq!(state.render.status, RenderStatus::Preparing);
        assert!(state.poll_one().unwrap()); // Accepted.
        assert_eq!(state.render.status, RenderStatus::Preparing);
        assert!(state.poll_one().unwrap()); // First progress event.
        assert_eq!(state.render.status, RenderStatus::Rendering);
        assert_eq!(state.render.progress.unwrap().fraction, 0.5);
        assert!(state.poll_one().unwrap()); // Completed.
        assert_eq!(state.render.status, RenderStatus::Completed);
    }

    #[test]
    fn cancellation_and_failure_are_terminal_states() {
        let mut cancelled = ProjectState::default();
        cancelled.start_render(request("render-cancel")).unwrap();
        cancelled.cancel_render().unwrap();
        cancelled.pump_all().unwrap();
        assert_eq!(cancelled.render.status, RenderStatus::Cancelled);

        let mut failed = ProjectState::default();
        failed.mock_mut().fail_next_render();
        failed.start_render(request("render-fail")).unwrap();
        failed.pump_all().unwrap();
        assert_eq!(failed.render.status, RenderStatus::Failed);
        assert!(failed.render.error.as_deref().unwrap().contains("simulada"));
    }

    #[test]
    fn communication_failure_is_visible_in_state() {
        let mut state = ProjectState::default();
        state.mock_mut().fail_next_send("falha de teste");
        assert!(state.start_render(request("render-error")).is_err());
        assert_eq!(state.render.status, RenderStatus::Failed);
        assert_eq!(state.render.error.as_deref(), Some("falha de teste"));

        let mut receive_failure = ProjectState::default();
        receive_failure
            .start_render(request("render-receive-error"))
            .unwrap();
        receive_failure.mock_mut().fail_next_receive("worker caiu");
        assert!(receive_failure.poll_one().is_err());
        assert_eq!(receive_failure.render.status, RenderStatus::Failed);
        assert_eq!(receive_failure.render.error.as_deref(), Some("worker caiu"));
    }

    #[test]
    fn invalid_local_actions_do_not_fake_a_renderer_failure() {
        let mut state = ProjectState::default();
        assert!(state.cancel_render().is_err());
        assert!(state.query_render_status().is_err());
        assert_eq!(state.render.status, RenderStatus::Idle);
    }

    #[test]
    fn starting_a_new_render_keeps_old_events_out_of_the_new_session() {
        let mut state = ProjectState::default();
        state.start_render(request("render-old")).unwrap();
        state.start_render(request("render-new")).unwrap();
        assert!(state.poll_one().unwrap());
        assert_eq!(state.render.render_id.as_ref().unwrap().0, "render-new");
        assert_eq!(state.render.status, RenderStatus::Preparing);
        assert_eq!(state.stale_event_count(), 3);
    }

    #[test]
    fn status_query_updates_only_the_current_render() {
        let mut state = ProjectState::default();
        state.start_render(request("render-1")).unwrap();
        state.query_render_status().unwrap();
        state.pump_all().unwrap();
        assert_eq!(state.render.status, RenderStatus::Completed);
    }
}
