//! Interface boundary for future local super-resolution backends.
use protocol::RenderError;

pub trait UpscalerBackend: Send + Sync {
    fn upscale_rgba8(
        &self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<(u32, u32, Vec<u8>), RenderError>;
}
