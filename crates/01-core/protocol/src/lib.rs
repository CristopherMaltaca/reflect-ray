//! Process-neutral command, event, and pixel-buffer contracts.
mod transport;
use scene_graph::contracts::{CameraId, SceneId};
use serde::{Deserialize, Serialize};
pub use transport::{
    bind_loopback, connect_loopback, read_message, write_message, TransportMessage,
    MAX_FRAME_PAYLOAD_BYTES, MAX_WIRE_MESSAGE_BYTES,
};

/// Increment when the serialized command/event schema changes incompatibly.
pub const PROTOCOL_VERSION: u16 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RenderId(pub String);

/// CPU buffers produced by the existing renderer and consumed by the denoiser.
pub struct Aovs {
    pub width: u32,
    pub height: u32,
    pub beauty: Vec<[f32; 4]>,
    pub albedo: Vec<[f32; 4]>,
    pub normal: Vec<[f32; 4]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RequestId(pub String);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolVersion {
    pub major: u16,
    pub minor: u16,
}
pub const CURRENT_VERSION: ProtocolVersion = ProtocolVersion { major: 1, minor: 0 };

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RenderSettings {
    pub width: u32,
    pub height: u32,
    pub samples_per_pixel: u32,
    pub seed: u64,
    pub max_bounces: u32,
    pub denoise: bool,
    pub upscale: bool,
}

impl RenderSettings {
    pub fn validate(&self) -> Result<(), RenderError> {
        if self.width == 0
            || self.height == 0
            || self.samples_per_pixel == 0
            || self.max_bounces == 0
        {
            return Err(RenderError {
                code: RenderErrorCode::InvalidSettings,
                message: "Dimensões, amostras e rebotes devem ser positivos".into(),
            });
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RenderRequest {
    pub render_id: RenderId,
    pub scene_id: SceneId,
    pub camera_id: CameraId,
    pub settings: RenderSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RenderCommand {
    Start(RenderRequest),
    Cancel {
        render_id: RenderId,
    },
    GetStatus {
        request_id: RequestId,
        render_id: RenderId,
    },
    Ping {
        request_id: RequestId,
    },
    Shutdown {
        request_id: RequestId,
    },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RenderProgress {
    /// Completed work units divided by total work units, in the inclusive range 0..=1.
    pub fraction: f32,
    pub completed_units: u64,
    pub total_units: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PixelFormat {
    Rgba8Unorm,
    Rgba16Float,
    Rgba32Float,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorSpace {
    LinearSrgb,
    Srgb,
    Data,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FrameKind {
    Beauty,
    Albedo,
    Normals,
    Depth,
    Denoised,
    Upscaled,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FrameId(pub String);

/// Describes bytes owned by a frame transport; it does not own or map a GPU resource.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FrameBufferMetadata {
    pub render_id: RenderId,
    pub sequence: u64,
    pub width: u32,
    pub height: u32,
    pub row_stride_bytes: u32,
    pub pixel_format: PixelFormat,
    pub frame_id: FrameId,
    pub kind: FrameKind,
    pub color_space: ColorSpace,
    pub buffer_size_bytes: u64,
}

impl FrameBufferMetadata {
    pub fn validate(&self, actual_size: usize) -> Result<(), String> {
        let bpp = match self.pixel_format {
            PixelFormat::Rgba8Unorm => 4_u64,
            PixelFormat::Rgba16Float => 8,
            PixelFormat::Rgba32Float => 16,
        };
        if self.width == 0 || self.height == 0 {
            return Err("dimensões inválidas".into());
        }
        let row = u64::from(self.width)
            .checked_mul(bpp)
            .ok_or("overflow de largura")?;
        if u64::from(self.row_stride_bytes) < row {
            return Err("stride insuficiente".into());
        }
        let required = u64::from(self.row_stride_bytes)
            .checked_mul(u64::from(self.height))
            .ok_or("overflow de tamanho")?;
        if self.buffer_size_bytes != required || u64::try_from(actual_size).ok() != Some(required) {
            return Err("tamanho de buffer inválido".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RenderEvent {
    Ready {
        version: ProtocolVersion,
    },
    Pong {
        request_id: RequestId,
    },
    Status {
        request_id: RequestId,
        render_id: RenderId,
        status: RenderStatus,
    },
    Accepted {
        render_id: RenderId,
    },
    Progress {
        render_id: RenderId,
        progress: RenderProgress,
    },
    FrameReady {
        metadata: FrameBufferMetadata,
    },
    Completed {
        render_id: RenderId,
    },
    Cancelled {
        render_id: RenderId,
    },
    Failed {
        render_id: RenderId,
        error: RenderError,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderErrorCode {
    InvalidRequest,
    SceneUnavailable,
    BackendUnavailable,
    Internal,
    InvalidScene,
    InvalidSettings,
    DeviceUnavailable,
    OutOfMemory,
    DeviceLost,
    RenderFailure,
    NeuralFailure,
    ProtocolMismatch,
    InternalError,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderStatus {
    Idle,
    Preparing,
    Rendering,
    Denoising,
    Upscaling,
    Completed,
    Cancelled,
    Failed,
}
impl RenderStatus {
    pub fn can_transition_to(self, next: Self) -> bool {
        use RenderStatus::*;
        matches!(
            (self, next),
            (Idle, Preparing)
                | (Preparing, Rendering | Cancelled | Failed)
                | (
                    Rendering,
                    Denoising | Upscaling | Completed | Cancelled | Failed
                )
                | (Denoising, Upscaling | Completed | Cancelled | Failed)
                | (Upscaling, Completed | Cancelled | Failed)
                | (Completed | Cancelled | Failed, Idle)
        )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RenderError {
    pub code: RenderErrorCode,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IpcError {
    pub message: String,
}

/// Bidirectional command/event abstraction. The UI can use an in-process mock.
pub trait RenderIpc: Send + Sync {
    fn send(&mut self, command: RenderCommand) -> Result<(), IpcError>;
    fn try_recv(&mut self) -> Result<Option<RenderEvent>, IpcError>;
}

/// Transport for encoded CPU-visible pixels. Shared memory can implement this later.
pub trait FrameTransport: Send + Sync {
    fn publish(&mut self, metadata: FrameBufferMetadata, bytes: Vec<u8>) -> Result<(), IpcError>;
}

/// Backend boundary used by the worker. Cancellation is addressed by RenderId.
pub trait RendererBackend: Send {
    fn start(
        &mut self,
        request: RenderRequest,
        emit: &mut dyn FnMut(RenderEvent),
    ) -> Result<(), RenderError>;
    fn cancel(&mut self, render_id: &RenderId) -> Result<(), RenderError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_and_states() {
        let mut s = RenderSettings {
            width: 640,
            height: 400,
            samples_per_pixel: 32,
            seed: 0,
            max_bounces: 2,
            denoise: true,
            upscale: false,
        };
        assert!(s.validate().is_ok());
        s.width = 0;
        assert_eq!(
            s.validate().unwrap_err().code,
            RenderErrorCode::InvalidSettings
        );
        assert!(RenderStatus::Preparing.can_transition_to(RenderStatus::Rendering));
        assert!(!RenderStatus::Completed.can_transition_to(RenderStatus::Rendering));
    }
    #[test]
    fn frame_validation_and_serialization() {
        let mut frame = FrameBufferMetadata {
            render_id: RenderId("r".into()),
            sequence: 0,
            width: 2,
            height: 2,
            row_stride_bytes: 8,
            pixel_format: PixelFormat::Rgba8Unorm,
            frame_id: FrameId("f".into()),
            kind: FrameKind::Beauty,
            color_space: ColorSpace::Srgb,
            buffer_size_bytes: 16,
        };
        assert!(frame.validate(16).is_ok());
        assert!(frame.validate(15).is_err());
        frame.row_stride_bytes = 7;
        assert!(frame.validate(14).is_err());
        frame.width = u32::MAX;
        assert!(frame.validate(0).is_err());
        let event = RenderEvent::FrameReady { metadata: frame };
        let json = serde_json::to_string(&event).unwrap();
        assert!(matches!(
            serde_json::from_str::<RenderEvent>(&json).unwrap(),
            RenderEvent::FrameReady { .. }
        ));
        let command = RenderCommand::Ping {
            request_id: RequestId("q".into()),
        };
        let json = serde_json::to_string(&command).unwrap();
        assert!(matches!(
            serde_json::from_str::<RenderCommand>(&json).unwrap(),
            RenderCommand::Ping { .. }
        ));
    }
}
