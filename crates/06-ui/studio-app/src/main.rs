#[cfg(feature = "desktop")]
#[path = "views/viewport.rs"]
mod ui;

use denoiser::{self, Denoiser};
use path_tracer as renderer;
use scene_graph::scene;

fn load_local_env() {
    let Ok(contents) = std::fs::read_to_string(".env") else {
        return;
    };
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || std::env::var_os(key).is_some() {
            continue;
        }
        let value = value.trim();
        let value = if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            &value[1..value.len() - 1]
        } else {
            value
        };
        // Keep environment variables already provided by the shell.
        unsafe { std::env::set_var(key, value) };
    }
}

fn main() -> anyhow::Result<()> {
    load_local_env();
    match std::env::args().nth(1).as_deref() {
        Some("--generate-scene") => {
            let json = serde_json::to_string_pretty(&scene::Scene::cornell())?;
            std::fs::write("scene.json", json)?;
            println!("Cena salva em scene.json");
        }
        Some("--generate-bedroom") => {
            let json = serde_json::to_string_pretty(&scene::Scene::bedroom())?;
            std::fs::write("bedroom_scene.json", json)?;
            println!("Cena do quarto salva em bedroom_scene.json");
        }
        Some("--render") => {
            use denoiser::Denoiser;
            let path = if std::path::Path::new("bedroom_scene.json").exists() {
                std::path::Path::new("bedroom_scene.json")
            } else {
                std::path::Path::new("scene.json")
            };
            let scene = if path.exists() {
                scene::Scene::load(path)?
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
            println!("Use --generate-scene, --generate-bedroom ou --render.");
        }
    }
    Ok(())
}



