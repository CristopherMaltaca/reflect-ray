use protocol::{RenderError, RenderErrorCode, RenderId};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// Shareable cooperative cancellation flag for one render job.
#[derive(Clone, Debug, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Monotonic progress snapshot associated with a render job.
#[derive(Clone, Debug, PartialEq)]
pub struct EngineProgress {
    pub render_id: RenderId,
    pub fraction: f32,
    pub completed_units: u64,
    pub total_units: u64,
}

impl EngineProgress {
    pub(crate) fn new(render_id: RenderId, completed_units: u64, total_units: u64) -> Self {
        let fraction = if total_units == 0 {
            1.0
        } else {
            completed_units as f32 / total_units as f32
        };
        Self {
            render_id,
            fraction: fraction.clamp(0.0, 1.0),
            completed_units: completed_units.min(total_units),
            total_units,
        }
    }
    pub(crate) fn complete(render_id: RenderId) -> Self {
        Self::new(render_id, 1, 1)
    }
}

pub(crate) fn cancelled_error() -> RenderError {
    RenderError {
        code: RenderErrorCode::InternalError,
        message: "Renderização cancelada".into(),
    }
}
