#[cfg(feature = "desktop")]
mod refine;
#[cfg(feature = "desktop")]
mod ui;

use archviz_hybrid::{denoiser, renderer, scene};

fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--generate-scene") => {
            let json = serde_json::to_string_pretty(&scene::Scene::cornell())?;
            std::fs::write("scene.json", json)?;
            println!("Cena salva em scene.json");
        }
        Some("--render") => {
            use denoiser::Denoiser;
            let scene = if std::path::Path::new("scene.json").exists() {
                scene::Scene::load(std::path::Path::new("scene.json"))?
            } else {
                scene::Scene::cornell()
            };
            let aovs = renderer::render(&scene, 640, 400, 32)?;
            let clean = denoiser::Bilateral.denoise(&aovs);
            denoiser::display_image(&clean, aovs.width, aovs.height, 0.).save("render.png")?;
            println!("Imagem salva em render.png");
        }
        _ => {
            #[cfg(feature = "desktop")]
            ui::run();
            #[cfg(not(feature = "desktop"))]
            println!("Use --generate-scene ou --render.");
        }
    }
    Ok(())
}
