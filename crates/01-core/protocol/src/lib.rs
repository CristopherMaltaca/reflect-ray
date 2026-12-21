//! Process-neutral command, event, and pixel-buffer contracts.
use scene_graph::contracts::SceneId;
use serde::{Deserialize, Serialize};

/// Increment when the serialized command/event schema changes incompatibly.
pub const PROTOCOL_VERSION: u16 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RenderId(pub String);

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RenderSettings {
    pub width: u32,
    pub height: u32,
    pub samples_per_pixel: u32,
    pub seed: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RenderRequest {
    pub render_id: RenderId,
    pub scene_id: SceneId,
    pub settings: RenderSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RenderCommand {
    Start(RenderRequest),
    Cancel { render_id: RenderId },
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RenderProgress {
    /// Completed work units divided by total work units, in the inclusive range 0..=1.
    pub fraction: f32,
    pub completed_units: u64,
    pub total_units: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PixelFormat { Rgba8Unorm, Rgba16Float, Rgba32Float }

/// Describes bytes owned by a frame transport; it does not own or map a GPU resource.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FrameBufferMetadata {
    pub render_id: RenderId,
    pub sequence: u64,
    pub width: u32,
    pub height: u32,
    pub row_stride_bytes: u32,
    pub pixel_format: PixelFormat,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RenderEvent {
    Accepted { render_id: RenderId },
    Progress { render_id: RenderId, progress: RenderProgress },
    FrameReady { metadata: FrameBufferMetadata },
    Completed { render_id: RenderId },
    Cancelled { render_id: RenderId },
    Failed { render_id: RenderId, error: RenderError },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderErrorCode { InvalidRequest, SceneUnavailable, BackendUnavailable, Internal }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RenderError {
    pub code: RenderErrorCode,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IpcError { pub message: String }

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
    fn start(&mut self, request: RenderRequest, emit: &mut dyn FnMut(RenderEvent)) -> Result<(), RenderError>;
    fn cancel(&mut self, render_id: &RenderId) -> Result<(), RenderError>;
}
