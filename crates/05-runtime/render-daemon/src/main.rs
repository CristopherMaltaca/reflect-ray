use denoiser::{Bilateral, Denoiser};
use path_tracer as renderer;
use scene_graph::scene::Scene;

fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--generate-scene") => {
            std::fs::write(
                "scene.json",
                serde_json::to_string_pretty(&Scene::cornell())?,
            )?;
            println!("Cena salva em scene.json");
        }
        Some("--generate-bedroom") => {
            std::fs::write(
                "bedroom_scene.json",
                serde_json::to_string_pretty(&Scene::bedroom())?,
            )?;
            println!("Cena do quarto salva em bedroom_scene.json");
        }
        Some("--render") => {
            let bedroom = std::path::Path::new("bedroom_scene.json");
            let scene_path = if bedroom.exists() {
                bedroom
            } else {
                std::path::Path::new("scene.json")
            };
            let scene = if scene_path.exists() {
                Scene::load(scene_path)?
            } else {
                Scene::cornell()
            };
            let aovs = renderer::render(&scene, 640, 400, 32)?;
            let clean = Bilateral.denoise(&aovs);
            denoiser::display_image(&clean, aovs.width, aovs.height, 0.0).save("render.png")?;
            println!("Imagem salva em render.png");
        }
        _ => println!("Uso: render-daemon --generate-scene | --generate-bedroom | --render"),
    }
    Ok(())
}
