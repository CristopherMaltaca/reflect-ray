use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::RgbaImage;

/// Blocking HTTP adapter. Run on a worker; GPUI awaits the result.
pub fn refine(image: &RgbaImage) -> Result<RgbaImage> {
    let endpoint = std::env::var("ARCHVIZ_REFINE_URL")
        .context("Configure ARCHVIZ_REFINE_URL para usar o refinamento")?;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image.clone()).write_to(&mut png, image::ImageFormat::Png)?;
    let body = serde_json::json!({"image": STANDARD.encode(png.into_inner())});
    // Contract: JSON request and response with a base64 PNG field named "image".
    let response: serde_json::Value = ureq::post(&endpoint)
        .timeout(std::time::Duration::from_secs(120))
        .send_json(body)?
        .into_json()?;
    let encoded = response["image"].as_str().context("Resposta sem image")?;
    let bytes = STANDARD.decode(encoded)?;
    Ok(image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)?.into_rgba8())
}
