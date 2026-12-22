//! Render state reducer kept independent of GPUI widgets.
use crate::state::ipc_client::{IpcClient, MockIpcClient};
use crate::state::scene_import::SceneImportState;
use protocol::{IpcError, RenderEvent, RenderId, RenderProgress, RenderRequest, RenderStatus};

const MOCK_PREVIEW_ASSET: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/mock-render.ppm"
));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewOrigin {
    MockDemoAsset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewportImage {
    pub render_id: RenderId,
    pub width: u32,
    pub height: u32,
    /// Tightly packed BGRA8 pixels for GPUI's `ImageFrame` API.
    pub pixels_bgra: Vec<u8>,
    pub origin: PreviewOrigin,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FittedImageSize {
    pub width: f32,
    pub height: f32,
}

/// Fits an image inside the viewport without changing its aspect ratio or cropping it.
pub fn fit_image_size(
    image_width: u32,
    image_height: u32,
    viewport_width: f32,
    viewport_height: f32,
) -> Option<FittedImageSize> {
    if image_width == 0
        || image_height == 0
        || !viewport_width.is_finite()
        || !viewport_height.is_finite()
        || viewport_width <= 0.0
        || viewport_height <= 0.0
    {
        return None;
    }
    let scale = (viewport_width / image_width as f32).min(viewport_height / image_height as f32);
    Some(FittedImageSize {
        width: image_width as f32 * scale,
        height: image_height as f32 * scale,
    })
}

#[derive(Clone, Debug)]
pub struct RenderSession {
    pub render_id: Option<RenderId>,
    pub status: RenderStatus,
    pub progress: Option<RenderProgress>,
    pub error: Option<String>,
    pub image: Option<ViewportImage>,
    pub image_error: Option<String>,
    frame_metadata_received: bool,
}

impl Default for RenderSession {
    fn default() -> Self {
        Self {
            render_id: None,
            status: RenderStatus::Idle,
            progress: None,
            error: None,
            image: None,
            image_error: None,
            frame_metadata_received: false,
        }
    }
}

#[derive(Default)]
pub struct ProjectState {
    client: IpcClient<MockIpcClient>,
    pub render: RenderSession,
    pub scene_import: SceneImportState,
}

impl ProjectState {
    pub fn start_render(&mut self, request: RenderRequest) -> Result<(), IpcError> {
        if matches!(
            self.render.status,
            RenderStatus::Preparing
                | RenderStatus::Rendering
                | RenderStatus::Denoising
                | RenderStatus::Upscaling
        ) {
            return Err(IpcError {
                message: "já existe uma renderização em andamento".into(),
            });
        }
        self.render = RenderSession {
            render_id: Some(request.render_id.clone()),
            status: RenderStatus::Preparing,
            progress: None,
            error: None,
            image: None,
            image_error: None,
            frame_metadata_received: false,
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
            RenderEvent::FrameReady { .. } => {
                self.render.frame_metadata_received = true;
                self.render.image = None;
                self.render.image_error = Some(
                    "FrameReady contém metadata, mas o protocolo atual não transporta pixels"
                        .into(),
                );
            }
            RenderEvent::Completed { render_id } => {
                self.transition(RenderStatus::Completed);
                if !self.render.frame_metadata_received {
                    match decode_mock_preview(Some(MOCK_PREVIEW_ASSET), render_id) {
                        Ok(image) => self.render.image = Some(image),
                        Err(error) => self.render.image_error = Some(error),
                    }
                }
            }
            RenderEvent::Cancelled { .. } => self.transition(RenderStatus::Cancelled),
            RenderEvent::Failed { error, .. } => {
                self.render.status = RenderStatus::Failed;
                self.render.error = Some(error.message);
                self.render.image = None;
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

fn decode_mock_preview(bytes: Option<&[u8]>, render_id: RenderId) -> Result<ViewportImage, String> {
    let bytes = bytes.ok_or_else(|| "asset mock indisponível".to_string())?;
    let text =
        std::str::from_utf8(bytes).map_err(|error| format!("asset mock inválido: {error}"))?;
    let uncommented = text
        .lines()
        .map(|line| line.split('#').next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" ");
    let mut tokens = uncommented.split_whitespace();
    if tokens.next() != Some("P3") {
        return Err("formato de asset mock inválido: esperado P3".into());
    }
    let width = parse_ppm_number(tokens.next(), "largura")?;
    let height = parse_ppm_number(tokens.next(), "altura")?;
    let max_value = parse_ppm_number(tokens.next(), "valor máximo")?;
    if width == 0
        || height == 0
        || width > 4096
        || height > 4096
        || max_value == 0
        || max_value > 65535
    {
        return Err("dimensões ou faixa do asset mock inválidas".into());
    }
    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| "dimensões do asset mock excedem o limite".to_string())?;
    let expected_bytes = pixel_count
        .checked_mul(4)
        .ok_or_else(|| "asset mock grande demais".to_string())?;
    let mut pixels_bgra = Vec::with_capacity(pixel_count * 4);
    for _ in 0..pixel_count {
        let red = parse_ppm_number(tokens.next(), "canal vermelho")?;
        let green = parse_ppm_number(tokens.next(), "canal verde")?;
        let blue = parse_ppm_number(tokens.next(), "canal azul")?;
        if [red, green, blue]
            .into_iter()
            .any(|value| value > max_value)
        {
            return Err("canal de cor fora da faixa no asset mock".into());
        }
        let to_byte = |value: u32| {
            ((u64::from(value) * 255 + u64::from(max_value) / 2) / u64::from(max_value)) as u8
        };
        pixels_bgra.extend_from_slice(&[to_byte(blue), to_byte(green), to_byte(red), 255]);
    }
    if tokens.next().is_some() || pixels_bgra.len() != expected_bytes {
        return Err("quantidade de pixels inválida no asset mock".into());
    }
    Ok(ViewportImage {
        render_id,
        width,
        height,
        pixels_bgra,
        origin: PreviewOrigin::MockDemoAsset,
    })
}

fn parse_ppm_number(token: Option<&str>, label: &str) -> Result<u32, String> {
    token
        .ok_or_else(|| format!("asset mock sem {label}"))?
        .parse::<u32>()
        .map_err(|_| format!("{label} inválido no asset mock"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{
        ColorSpace, FrameBufferMetadata, FrameId, FrameKind, PixelFormat, RenderSettings,
    };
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
        assert_eq!(state.render.progress.unwrap().fraction, 0.25);
        assert!(state.poll_one().unwrap()); // Second progress event.
        assert_eq!(state.render.progress.unwrap().fraction, 0.5);
        assert!(state.poll_one().unwrap()); // Third progress event.
        assert_eq!(state.render.progress.unwrap().fraction, 0.75);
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
    fn duplicate_start_is_rejected_and_new_render_can_start_after_cancellation() {
        let mut state = ProjectState::default();
        state.start_render(request("render-first")).unwrap();
        let duplicate = state.start_render(request("render-duplicate"));
        assert!(duplicate.unwrap_err().message.contains("em andamento"));
        state.cancel_render().unwrap();
        state.pump_all().unwrap();
        assert_eq!(state.render.status, RenderStatus::Cancelled);
        state.start_render(request("render-second")).unwrap();
        assert_eq!(state.render.render_id.as_ref().unwrap().0, "render-second");
    }

    #[test]
    fn sent_request_keeps_its_settings_after_draft_changes() {
        let mut state = ProjectState::default();
        let mut sent = request("render-snapshot");
        sent.settings.width = 1280;
        sent.settings.samples_per_pixel = 8;
        state.start_render(sent).unwrap();

        // A later UI edit builds the next draft; it cannot mutate the owned request.
        let mut next_draft = request("unused-draft").settings;
        next_draft.width = 320;
        next_draft.samples_per_pixel = 2;
        let captured = state.mock_mut().last_request().unwrap();
        assert_eq!(captured.settings.width, 1280);
        assert_eq!(captured.settings.samples_per_pixel, 8);
        assert_ne!(captured.settings.width, next_draft.width);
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
        state.pump_all().unwrap();
        state.start_render(request("render-new")).unwrap();
        assert!(state.poll_one().unwrap());
        assert_eq!(state.render.render_id.as_ref().unwrap().0, "render-new");
        assert_eq!(state.render.status, RenderStatus::Preparing);
        assert_eq!(state.stale_event_count(), 0);
    }

    #[test]
    fn status_query_updates_only_the_current_render() {
        let mut state = ProjectState::default();
        state.start_render(request("render-1")).unwrap();
        state.query_render_status().unwrap();
        state.pump_all().unwrap();
        assert_eq!(state.render.status, RenderStatus::Completed);
    }

    #[test]
    fn image_starts_empty_and_completed_mock_render_loads_labeled_local_preview() {
        let mut state = ProjectState::default();
        assert!(state.render.image.is_none());
        state.start_render(request("render-image")).unwrap();
        state.pump_all().unwrap();
        let image = state.render.image.as_ref().unwrap();
        assert_eq!(image.render_id.0, "render-image");
        assert_eq!(image.origin, PreviewOrigin::MockDemoAsset);
        assert_eq!((image.width, image.height), (48, 30));
        assert_eq!(image.pixels_bgra.len(), (48 * 30 * 4) as usize);
    }

    #[test]
    fn latest_render_replaces_its_preview_and_obsolete_events_are_ignored() {
        let mut state = ProjectState::default();
        state.start_render(request("render-old")).unwrap();
        state.pump_all().unwrap();
        assert_eq!(
            state.render.image.as_ref().unwrap().render_id.0,
            "render-old"
        );

        state.start_render(request("render-new")).unwrap();
        assert!(state.render.image.is_none());
        state.pump_all().unwrap();
        assert_eq!(
            state.render.image.as_ref().unwrap().render_id.0,
            "render-new"
        );

        state.start_render(request("render-newest")).unwrap();
        state.pump_all().unwrap();
        state.start_render(request("render-current")).unwrap();
        state.pump_all().unwrap();
        assert_eq!(
            state.render.image.as_ref().unwrap().render_id.0,
            "render-current"
        );
    }

    #[test]
    fn frame_metadata_without_pixels_is_not_misrepresented_as_a_renderer_image() {
        let mut state = ProjectState::default();
        state.start_render(request("render-metadata")).unwrap();
        state.mock_mut().inject_event(RenderEvent::FrameReady {
            metadata: FrameBufferMetadata {
                render_id: RenderId("render-metadata".into()),
                sequence: 1,
                width: 48,
                height: 30,
                row_stride_bytes: 192,
                pixel_format: PixelFormat::Rgba8Unorm,
                frame_id: FrameId("frame-1".into()),
                kind: FrameKind::Beauty,
                color_space: ColorSpace::Srgb,
                buffer_size_bytes: 5760,
            },
        });
        state.pump_all().unwrap();
        assert!(state.render.image.is_none());
        assert!(state
            .render
            .image_error
            .as_deref()
            .unwrap()
            .contains("não transporta pixels"));
    }

    #[test]
    fn invalid_or_missing_mock_image_is_reported_without_panicking() {
        assert!(decode_mock_preview(Some(b"not an image"), RenderId("r".into())).is_err());
        let error = decode_mock_preview(None, RenderId("r".into()));
        assert_eq!(error.unwrap_err(), "asset mock indisponível");
    }

    #[test]
    fn viewport_fit_preserves_aspect_ratio_without_cropping() {
        let fitted = fit_image_size(1600, 900, 800.0, 700.0).unwrap();
        assert_eq!(fitted.width, 800.0);
        assert_eq!(fitted.height, 450.0);
        assert!((fitted.width / fitted.height - 16.0 / 9.0).abs() < f32::EPSILON);
        assert!(fit_image_size(0, 10, 800.0, 700.0).is_none());
    }

    #[test]
    fn late_progress_does_not_restart_cancelled_or_failed_sessions() {
        let late_progress = |id: &str| RenderEvent::Progress {
            render_id: RenderId(id.into()),
            progress: RenderProgress {
                fraction: 1.0,
                completed_units: 4,
                total_units: 4,
            },
        };

        let mut cancelled = ProjectState::default();
        cancelled.start_render(request("render-cancelled")).unwrap();
        cancelled.cancel_render().unwrap();
        cancelled.pump_all().unwrap();
        cancelled
            .mock_mut()
            .inject_event(late_progress("render-cancelled"));
        cancelled.poll_one().unwrap();
        assert_eq!(cancelled.render.status, RenderStatus::Cancelled);
        assert!(cancelled.render.progress.is_none());

        let mut failed = ProjectState::default();
        failed.mock_mut().fail_next_render();
        failed.start_render(request("render-failed")).unwrap();
        failed.pump_all().unwrap();
        failed
            .mock_mut()
            .inject_event(late_progress("render-failed"));
        failed.poll_one().unwrap();
        assert_eq!(failed.render.status, RenderStatus::Failed);
        assert!(failed.render.progress.is_none());
    }
}
