//! UI-side command client. It owns transport correlation, but no GPUI state.
use protocol::{
    IpcError, RenderCommand, RenderError, RenderErrorCode, RenderEvent, RenderId, RenderIpc,
    RenderRequest, RenderStatus, RequestId, CURRENT_VERSION,
};
use std::collections::{HashMap, VecDeque};

pub struct IpcClient<T: RenderIpc> {
    transport: T,
    active_render: Option<RenderId>,
    pending_status: HashMap<RequestId, RenderId>,
    next_request: u64,
    #[cfg(test)]
    stale_events: u64,
}

impl<T: RenderIpc> IpcClient<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            active_render: None,
            pending_status: HashMap::new(),
            next_request: 1,
            #[cfg(test)]
            stale_events: 0,
        }
    }

    pub fn start(&mut self, request: RenderRequest) -> Result<(), IpcError> {
        request.settings.validate().map_err(render_error_to_ipc)?;
        self.active_render = Some(request.render_id.clone());
        self.transport.send(RenderCommand::Start(request))
    }

    pub fn cancel(&mut self) -> Result<(), IpcError> {
        let render_id = self.active_render.clone().ok_or_else(|| IpcError {
            message: "não existe renderização ativa para cancelar".into(),
        })?;
        self.transport.send(RenderCommand::Cancel { render_id })
    }

    pub fn request_status(&mut self, render_id: RenderId) -> Result<RequestId, IpcError> {
        let request_id = RequestId(format!("ui-status-{}", self.next_request));
        self.next_request += 1;
        self.pending_status
            .insert(request_id.clone(), render_id.clone());
        if let Err(error) = self.transport.send(RenderCommand::GetStatus {
            request_id: request_id.clone(),
            render_id,
        }) {
            self.pending_status.remove(&request_id);
            return Err(error);
        }
        Ok(request_id)
    }

    /// Returns the next event belonging to the active request, dropping obsolete events.
    pub fn poll_next(&mut self) -> Result<Option<RenderEvent>, IpcError> {
        loop {
            let Some(event) = self.transport.try_recv()? else {
                return Ok(None);
            };
            if !self.is_current(&event) {
                #[cfg(test)]
                {
                    self.stale_events += 1;
                }
                continue;
            }
            validate_event(&event)?;
            return Ok(Some(event));
        }
    }

    #[cfg(test)]
    pub fn stale_event_count(&self) -> u64 {
        self.stale_events
    }

    #[cfg(test)]
    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    fn is_current(&mut self, event: &RenderEvent) -> bool {
        match event {
            RenderEvent::Ready { .. } => true,
            RenderEvent::Pong { .. } => true,
            RenderEvent::Status {
                request_id,
                render_id,
                ..
            } => {
                let expected = self.pending_status.remove(request_id);
                expected.as_ref() == Some(render_id)
                    && self.active_render.as_ref() == Some(render_id)
            }
            RenderEvent::Accepted { render_id }
            | RenderEvent::Progress { render_id, .. }
            | RenderEvent::Completed { render_id }
            | RenderEvent::Cancelled { render_id }
            | RenderEvent::Failed { render_id, .. } => {
                self.active_render.as_ref() == Some(render_id)
            }
            RenderEvent::FrameReady { metadata } => {
                self.active_render.as_ref() == Some(&metadata.render_id)
            }
        }
    }
}

impl Default for IpcClient<MockIpcClient> {
    fn default() -> Self {
        Self::new(MockIpcClient::default())
    }
}

fn render_error_to_ipc(error: RenderError) -> IpcError {
    IpcError {
        message: format!("{:?}: {}", error.code, error.message),
    }
}

fn validate_event(event: &RenderEvent) -> Result<(), IpcError> {
    if let RenderEvent::Progress { progress, .. } = event {
        if !progress.fraction.is_finite()
            || !(0.0..=1.0).contains(&progress.fraction)
            || progress.total_units == 0
            || progress.completed_units > progress.total_units
        {
            return Err(IpcError {
                message: "evento de progresso inválido recebido do renderer".into(),
            });
        }
    }
    if let RenderEvent::Ready { version } = event {
        if version.major != CURRENT_VERSION.major {
            return Err(IpcError {
                message: format!(
                    "versão de protocolo incompatível: recebida {}.{}, esperada {}.{}",
                    version.major, version.minor, CURRENT_VERSION.major, CURRENT_VERSION.minor
                ),
            });
        }
    }
    Ok(())
}

/// Configurable in-process communication mock. It queues protocol events only; it does not render.
#[derive(Default)]
pub struct MockIpcClient {
    events: VecDeque<RenderEvent>,
    statuses: HashMap<RenderId, RenderStatus>,
    fail_next_send: Option<String>,
    fail_next_receive: Option<String>,
    fail_next_render: bool,
    #[cfg(test)]
    last_request: Option<RenderRequest>,
}

impl MockIpcClient {
    #[cfg(test)]
    pub fn fail_next_send(&mut self, message: impl Into<String>) {
        self.fail_next_send = Some(message.into());
    }

    #[cfg(test)]
    pub fn fail_next_render(&mut self) {
        self.fail_next_render = true;
    }

    #[cfg(test)]
    pub fn fail_next_receive(&mut self, message: impl Into<String>) {
        self.fail_next_receive = Some(message.into());
    }

    #[cfg(test)]
    pub fn inject_event(&mut self, event: RenderEvent) {
        self.events.push_back(event);
    }

    #[cfg(test)]
    pub fn last_request(&self) -> Option<&RenderRequest> {
        self.last_request.as_ref()
    }
}

impl RenderIpc for MockIpcClient {
    fn send(&mut self, command: RenderCommand) -> Result<(), IpcError> {
        if let Some(message) = self.fail_next_send.take() {
            return Err(IpcError { message });
        }
        match command {
            RenderCommand::Start(request) => {
                #[cfg(test)]
                {
                    self.last_request = Some(request.clone());
                }
                let id = request.render_id;
                self.statuses.insert(id.clone(), RenderStatus::Preparing);
                if std::mem::take(&mut self.fail_next_render) {
                    let error = RenderError {
                        code: RenderErrorCode::RenderFailure,
                        message: "falha simulada pelo mock".into(),
                    };
                    self.statuses.insert(id.clone(), RenderStatus::Failed);
                    self.events.push_back(RenderEvent::Failed {
                        render_id: id,
                        error,
                    });
                } else {
                    self.events.push_back(RenderEvent::Accepted {
                        render_id: id.clone(),
                    });
                    for (fraction, completed_units) in [(0.25, 1), (0.5, 2), (0.75, 3)] {
                        self.events.push_back(RenderEvent::Progress {
                            render_id: id.clone(),
                            progress: protocol::RenderProgress {
                                fraction,
                                completed_units,
                                total_units: 4,
                            },
                        });
                    }
                    self.events.push_back(RenderEvent::Completed {
                        render_id: id.clone(),
                    });
                    self.statuses.insert(id, RenderStatus::Completed);
                }
            }
            RenderCommand::Cancel { render_id } => {
                self.events
                    .retain(|event| event_render_id(event) != Some(&render_id));
                self.statuses
                    .insert(render_id.clone(), RenderStatus::Cancelled);
                self.events.push_back(RenderEvent::Cancelled { render_id });
            }
            RenderCommand::GetStatus {
                request_id,
                render_id,
            } => {
                let status = self
                    .statuses
                    .get(&render_id)
                    .copied()
                    .unwrap_or(RenderStatus::Idle);
                self.events.push_back(RenderEvent::Status {
                    request_id,
                    render_id,
                    status,
                });
            }
            RenderCommand::Ping { request_id } => {
                self.events.push_back(RenderEvent::Pong { request_id });
            }
            RenderCommand::Shutdown { .. } => {}
        }
        Ok(())
    }

    fn try_recv(&mut self) -> Result<Option<RenderEvent>, IpcError> {
        if let Some(message) = self.fail_next_receive.take() {
            return Err(IpcError { message });
        }
        Ok(self.events.pop_front())
    }
}

fn event_render_id(event: &RenderEvent) -> Option<&RenderId> {
    match event {
        RenderEvent::Status { render_id, .. }
        | RenderEvent::Accepted { render_id }
        | RenderEvent::Progress { render_id, .. }
        | RenderEvent::Completed { render_id }
        | RenderEvent::Cancelled { render_id }
        | RenderEvent::Failed { render_id, .. } => Some(render_id),
        RenderEvent::FrameReady { metadata } => Some(&metadata.render_id),
        RenderEvent::Ready { .. } | RenderEvent::Pong { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{RenderProgress, RenderSettings};
    use scene_graph::contracts::{CameraId, SceneId};

    fn request(id: &str) -> RenderRequest {
        RenderRequest {
            render_id: RenderId(id.into()),
            scene_id: SceneId("scene-1".into()),
            camera_id: CameraId("camera-1".into()),
            settings: RenderSettings {
                width: 16,
                height: 16,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 1,
                denoise: false,
                upscale: false,
            },
        }
    }

    #[test]
    fn mock_queues_a_full_render_lifecycle() {
        let mut client = IpcClient::new(MockIpcClient::default());
        client.start(request("render-1")).unwrap();
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Accepted { .. })
        ));
        for expected in [0.25, 0.5, 0.75] {
            let Some(RenderEvent::Progress { progress, .. }) = client.poll_next().unwrap() else {
                panic!("expected progress event");
            };
            assert_eq!(progress.fraction, expected);
        }
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Completed { .. })
        ));
        assert!(client.poll_next().unwrap().is_none());
    }

    #[test]
    fn cancellation_replaces_queued_render_events() {
        let mut client = IpcClient::new(MockIpcClient::default());
        client.start(request("render-1")).unwrap();
        client.cancel().unwrap();
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Cancelled { .. })
        ));
    }

    #[test]
    fn controlled_render_failure_is_delivered_as_an_event() {
        let mut mock = MockIpcClient::default();
        mock.fail_next_render();
        let mut client = IpcClient::new(mock);
        client.start(request("render-1")).unwrap();
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Failed { .. })
        ));
    }

    #[test]
    fn old_render_events_are_discarded_after_a_new_start() {
        let mut client = IpcClient::new(MockIpcClient::default());
        client.start(request("render-old")).unwrap();
        client.start(request("render-new")).unwrap();
        assert!(
            matches!(client.poll_next().unwrap(), Some(RenderEvent::Accepted { render_id }) if render_id.0 == "render-new")
        );
        assert_eq!(client.stale_event_count(), 5);
    }

    #[test]
    fn invalid_progress_and_communication_failures_return_errors() {
        let mut client = IpcClient::new(MockIpcClient::default());
        client.start(request("render-1")).unwrap();
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Accepted { .. })
        ));
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Progress { .. })
        ));
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Progress { .. })
        ));
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Progress { .. })
        ));
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Completed { .. })
        ));
        client.transport_mut().inject_event(RenderEvent::Progress {
            render_id: RenderId("render-1".into()),
            progress: RenderProgress {
                fraction: f32::NAN,
                completed_units: 0,
                total_units: 1,
            },
        });
        assert!(client.poll_next().is_err());

        client.transport_mut().fail_next_send("socket fechado");
        assert!(client.request_status(RenderId("render-1".into())).is_err());
    }

    #[test]
    fn status_queries_are_correlated_with_the_render_id() {
        let mut client = IpcClient::new(MockIpcClient::default());
        client.start(request("render-1")).unwrap();
        let request_id = client.request_status(RenderId("render-1".into())).unwrap();
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Accepted { .. })
        ));
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Progress { .. })
        ));
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Progress { .. })
        ));
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Progress { .. })
        ));
        assert!(matches!(
            client.poll_next().unwrap(),
            Some(RenderEvent::Completed { .. })
        ));
        assert!(
            matches!(client.poll_next().unwrap(), Some(RenderEvent::Status { request_id: received, .. }) if received == request_id)
        );
    }

    #[test]
    fn progress_boundaries_are_valid_and_out_of_range_values_are_rejected() {
        let event = |fraction| RenderEvent::Progress {
            render_id: RenderId("render-1".into()),
            progress: RenderProgress {
                fraction,
                completed_units: 0,
                total_units: 1,
            },
        };
        assert!(validate_event(&event(0.0)).is_ok());
        assert!(validate_event(&event(1.0)).is_ok());
        assert!(validate_event(&event(-0.01)).is_err());
        assert!(validate_event(&event(1.01)).is_err());
        assert!(validate_event(&event(f32::INFINITY)).is_err());
    }
}
