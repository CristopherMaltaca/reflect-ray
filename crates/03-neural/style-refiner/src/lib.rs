use anyhow::{Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{imageops::FilterType, RgbaImage};

/// Calls Cloudflare Workers AI from a background thread. The API input image
/// is resized to fit the model's documented reference-image size limit.
pub fn refine(image: &RgbaImage) -> Result<RgbaImage> {
    let account_id = std::env::var("CLOUDFLARE_ACCOUNT_ID")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let api_token = std::env::var("CLOUDFLARE_API_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty());

    if let (Some(account_id), Some(api_token)) = (account_id, api_token) {
        return refine_with_cloudflare(image, &account_id, &api_token);
    }

    let endpoint = std::env::var("ARCHVIZ_REFINE_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .context("Configure CLOUDFLARE_ACCOUNT_ID e CLOUDFLARE_API_TOKEN no arquivo .env")?;
    refine_with_custom_endpoint(image, &endpoint)
}

fn refine_with_cloudflare(
    image: &RgbaImage,
    account_id: &str,
    api_token: &str,
) -> Result<RgbaImage> {
    let model = std::env::var("CLOUDFLARE_IMAGE_MODEL")
        .unwrap_or_else(|_| "@cf/black-forest-labs/flux-2-klein-4b".to_string());
    let prompt = std::env::var("ARCHVIZ_REFINE_PROMPT").unwrap_or_else(|_| {
        "Polish this architectural interior render into a photorealistic image. Preserve the exact room layout, architecture, furniture placement, camera angle, and aspect ratio. Improve realistic materials, natural lighting, and soft shadows. Do not add, remove, or relocate objects.".to_string()
    });

    // Klein 4B requires reference images strictly smaller than 512x512.
    let scale = (511.0 / image.width().max(image.height()) as f32).min(1.0);
    let input = if scale < 1.0 {
        image::imageops::resize(
            image,
            ((image.width() as f32 * scale).round() as u32).max(1),
            ((image.height() as f32 * scale).round() as u32).max(1),
            FilterType::Lanczos3,
        )
    } else {
        image.clone()
    };
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(input).write_to(&mut png, image::ImageFormat::Png)?;
    let png = png.into_inner();

    let boundary = "archviz-workers-ai-boundary";
    let mut body = Vec::new();
    append_form_field(&mut body, boundary, "prompt", prompt.as_bytes());
    append_image_file(&mut body, boundary, "input_image_0", &png);
    append_form_field(
        &mut body,
        boundary,
        "width",
        image.width().to_string().as_bytes(),
    );
    append_form_field(
        &mut body,
        boundary,
        "height",
        image.height().to_string().as_bytes(),
    );
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());

    let url = format!("https://api.cloudflare.com/client/v4/accounts/{account_id}/ai/run/{model}");
    let response = match ureq::post(&url)
        .timeout(std::time::Duration::from_secs(180))
        .set("Authorization", &format!("Bearer {api_token}"))
        .set(
            "Content-Type",
            &format!("multipart/form-data; boundary={boundary}"),
        )
        .send_bytes(&body)
    {
        Ok(response) => response,
        Err(ureq::Error::Status(status, response)) => {
            let detail = response.into_string().unwrap_or_default();
            anyhow::bail!("Cloudflare Workers AI HTTP {status}: {detail}");
        }
        Err(error) => return Err(error.into()),
    };

    let response: serde_json::Value = response
        .into_json()
        .context("Resposta JSON inválida da Cloudflare Workers AI")?;
    let encoded = response["result"]["image"]
        .as_str()
        .context("Cloudflare não retornou result.image")?;
    let bytes = STANDARD.decode(encoded)?;
    let result = image::load_from_memory(&bytes)?.into_rgba8();
    anyhow::ensure!(
        result.width() > 0 && result.height() > 0,
        "Cloudflare retornou imagem vazia"
    );
    Ok(result)
}

fn append_form_field(body: &mut Vec<u8>, boundary: &str, name: &str, value: &[u8]) {
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").as_bytes(),
    );
    body.extend_from_slice(value);
    body.extend_from_slice(b"\r\n");
}

fn append_image_file(body: &mut Vec<u8>, boundary: &str, name: &str, value: &[u8]) {
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"render.png\"\r\n")
            .as_bytes(),
    );
    body.extend_from_slice(b"Content-Type: image/png\r\n\r\n");
    body.extend_from_slice(value);
    body.extend_from_slice(b"\r\n");
}

fn refine_with_custom_endpoint(image: &RgbaImage, endpoint: &str) -> Result<RgbaImage> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image.clone()).write_to(&mut png, image::ImageFormat::Png)?;
    let encoded = STANDARD.encode(png.into_inner());
    let body = serde_json::json!({"image": encoded});
    let request = ureq::post(endpoint).timeout(std::time::Duration::from_secs(120));
    let request = match std::env::var("ARCHVIZ_REFINE_TOKEN") {
        Ok(token) if !token.trim().is_empty() => {
            request.set("Authorization", &format!("Bearer {token}"))
        }
        _ => request,
    };
    let response: serde_json::Value = request.send_json(body)?.into_json()?;
    let encoded = response["image"].as_str().context("Resposta sem image")?;
    let bytes = STANDARD.decode(encoded)?;
    Ok(image::load_from_memory(&bytes)?.into_rgba8())
}
