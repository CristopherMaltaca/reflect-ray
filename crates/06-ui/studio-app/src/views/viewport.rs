use style_refiner as refine;
use {
    denoiser::{self, Aovs, Bilateral, Denoiser},
    path_tracer as renderer,
    scene_graph::scene::Scene,
};
use gpui::{
    div, img, prelude::*, px, relative, rgb, size, App, Bounds, Context, ImageFrame, ImageSource,
    PathPromptOptions, Render, RenderImage, Window, WindowBounds, WindowOptions,
};
use image::RgbaImage;
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 400;

pub struct RenderView {
    scene: Scene,
    aovs: Option<Aovs>,
    clean: Option<Vec<[f32; 4]>>,
    image: Option<Arc<RenderImage>>,
    displayed: Option<RgbaImage>,
    imported_image: Option<RgbaImage>,
    refined: Option<RgbaImage>,
    denoise: bool,
    exposure: f32,
    sun_angle: f32,
    busy: bool,
    elapsed: Option<u128>,
    status: String,
}
impl RenderView {
    fn new() -> Self {
        let scene = Scene::load(Path::new("bedroom_scene.json"))
            .unwrap_or_else(|_| Scene::cornell());
        let status = if Path::new("bedroom_scene.json").exists() {
            "Quarto de teste carregado".into()
        } else {
            "Cena Cornell pronta".into()
        };
        let sun_angle = scene.sun[1]
            .atan2(scene.sun[0].hypot(scene.sun[2]))
            .to_degrees();
        Self {
            scene,
            aovs: None,
            clean: None,
            image: None,
            displayed: None,
            imported_image: None,
            refined: None,
            denoise: true,
            exposure: 0.,
            sun_angle,
            busy: false,
            elapsed: None,
            status,
        }
    }
    fn update_image(&mut self) {
        let image = if let Some(refined) = &self.refined {
            Some(refined.clone())
        } else if let Some(imported) = &self.imported_image {
            Some(imported.clone())
        } else if let Some(a) = &self.aovs {
            let hdr = if self.denoise {
                self.clean.as_ref().unwrap_or(&a.beauty)
            } else {
                &a.beauty
            };
            Some(denoiser::display_image(
                hdr,
                a.width,
                a.height,
                self.exposure,
            ))
        } else {
            None
        };
        self.image = image.as_ref().and_then(|im| {
            let mut bytes = im.as_raw().clone();
            for pixel in bytes.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
            ImageFrame::from_bgra(im.width(), im.height(), bytes, Duration::ZERO)
                .ok()
                .map(|frame| Arc::new(RenderImage::from_frames([frame])))
        });
        self.displayed = image;
    }
    fn set_scene(&mut self, result: anyhow::Result<Scene>, cx: &mut Context<Self>) {
        match result {
            Ok(scene) => {
                self.sun_angle = scene.sun[1]
                    .atan2(scene.sun[0].hypot(scene.sun[2]))
                    .to_degrees();
                self.scene = scene;
                self.aovs = None;
                self.clean = None;
                self.refined = None;
                self.imported_image = None;
                self.update_image();
                self.status = "Cena carregada".into();
            }
            Err(e) => self.status = format!("Erro ao carregar: {e:#}"),
        }
        cx.notify();
    }
    fn load(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Abrir scene.json".into()),
        });
        self.busy = true;
        cx.spawn(async move |this, cx| {
            let selection = selection.await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match selection {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            match path
                                .extension()
                                .and_then(|ext| ext.to_str())
                                .map(str::to_ascii_lowercase)
                                .as_deref()
                            {
                                Some("json") => view.set_scene(Scene::load(path), cx),
                                Some("png" | "jpg" | "jpeg" | "webp" | "bmp") => {
                                    match image::ImageReader::open(path)
                                        .map_err(anyhow::Error::from)
                                        .and_then(|reader| reader.decode().map_err(anyhow::Error::from))
                                    {
                                        Ok(image) => {
                                            view.imported_image = Some(image.into_rgba8());
                                            view.aovs = None;
                                            view.clean = None;
                                            view.refined = None;
                                            view.update_image();
                                            view.status = format!("Imagem aberta: {}", path.display());
                                        }
                                        Err(error) => {
                                            view.status = format!("Não consegui abrir a imagem: {error}");
                                        }
                                    }
                                }
                                _ => {
                                    view.status =
                                        "Escolha scene.json ou uma imagem PNG, JPG, WebP ou BMP".into();
                                }
                            }
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(e)) => view.status = format!("Erro ao abrir seletor: {e}"),
                    Err(e) => view.status = format!("Seletor interrompido: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn render_scene(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.imported_image.is_some() {
            self.status =
                "Imagem carregada como prévia 2D. Abra scene.json do SketchUp para renderizar em 3D."
                    .into();
            cx.notify();
            return;
        }
        self.busy = true;
        self.status = "Renderizando…".into();
        let mut scene = self.scene.clone();
        let angle = self.sun_angle.to_radians();
        let azimuth = scene.sun[0].atan2(scene.sun[2]);
        scene.sun = [
            azimuth.sin() * angle.cos(),
            angle.sin(),
            azimuth.cos() * angle.cos(),
        ];
        let (tx, rx) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let start = Instant::now();
            let result = std::panic::catch_unwind(|| {
                let aovs = renderer::render(&scene, WIDTH, HEIGHT, 32)?;
                let ms = start.elapsed().as_millis();
                let clean = Bilateral.denoise(&aovs);
                Ok::<_, anyhow::Error>((aovs, clean, ms))
            })
            .unwrap_or_else(|_| Err(anyhow::anyhow!("Falha no dispositivo GPU")));
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(Ok((a, c, ms))) => {
                        view.aovs = Some(a);
                        view.clean = Some(c);
                        view.elapsed = Some(ms);
                        view.refined = None;
                        view.status = "Render concluído".into();
                        view.update_image();
                    }
                    Ok(Err(e)) => view.status = format!("Erro: {e:#}"),
                    Err(e) => view.status = format!("Worker interrompido: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn refine(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(image) = self.displayed.clone() else {
            return;
        };
        self.busy = true;
        self.status = "Refinando…".into();
        let (tx, rx) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tx.send(refine::refine(&image));
        });
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(Ok(image)) => {
                        view.refined = Some(image);
                        view.update_image();
                        view.status = "Refinado".into();
                    }
                    Ok(Err(e)) => view.status = format!("Erro: {e:#}"),
                    Err(e) => view.status = format!("Worker interrompido: {e}"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn export(&mut self, cx: &mut Context<Self>) {
        if let Some(image) = &self.displayed {
            self.status = match image.save("render.png") {
                Ok(()) => "Salvo em render.png".into(),
                Err(e) => format!("Erro ao salvar: {e}"),
            };
            cx.notify();
        }
    }
}
impl Render for RenderView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut viewport = div()
            .w(relative(0.75))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgb(0x15171b));
        if let Some(image) = &self.image {
            viewport = viewport.child(img(ImageSource::Render(image.clone())).size_full());
        } else {
            viewport = viewport.child("Renderize a cena para visualizar");
        }
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px_3()
                .py_2()
                .rounded_md()
                .bg(rgb(0x303641))
                .hover(|s| s.bg(rgb(0x414b59)))
                .child(label)
        };
        let panel = div()
            .w(relative(0.25))
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(0x20242b))
            .text_color(rgb(0xe5e7eb))
            .child("ArchViz Hybrid")
            .child(button("load", "Abrir cena JSON ou imagem").on_click(cx.listener(
                |v, _, _, cx| v.load(cx),
            )))
            .child(
                button("cornell", "Usar Cornell Box").on_click(cx.listener(|v, _, _, cx| {
                    if !v.busy {
                        v.set_scene(Ok(Scene::cornell()), cx);
                    }
                })),
            )
            .child(
                button("render", "Renderizar cena 3D (32 spp)")
                    .on_click(cx.listener(|v, _, _, cx| v.render_scene(cx))),
            )
            .child(format!(
                "Tempo: {} ms",
                self.elapsed
                    .map(|n| n.to_string())
                    .unwrap_or_else(|| "—".into())
            ))
            .child(
                button(
                    "denoise",
                    if self.denoise {
                        "☑ Ativar AI Denoiser"
                    } else {
                        "☐ Ativar AI Denoiser"
                    },
                )
                .on_click(cx.listener(|v, _, _, cx| {
                    v.denoise = !v.denoise;
                    v.refined = None;
                    v.update_image();
                    cx.notify();
                })),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button("plus", "Exposição +").on_click(cx.listener(|v, _, _, cx| {
                            v.exposure = (v.exposure + 0.5).min(8.);
                            v.refined = None;
                            v.update_image();
                            cx.notify();
                        })),
                    )
                    .child(
                        button("minus", "Exposição -").on_click(cx.listener(|v, _, _, cx| {
                            v.exposure = (v.exposure - 0.5).max(-8.);
                            v.refined = None;
                            v.update_image();
                            cx.notify();
                        })),
                    ),
            )
            .child(format!("Ângulo do Sol: {:.0}°", self.sun_angle))
            .child(
                button("sun", "Ajustar sol +15°").on_click(cx.listener(|v, _, _, cx| {
                    v.sun_angle = if v.sun_angle >= 90. {
                        0.
                    } else {
                        v.sun_angle + 15.
                    };
                    cx.notify();
                })),
            )
            .child(
                button("refine", "Refinar com IA")
                    .on_click(cx.listener(|v, _, _, cx| v.refine(cx))),
            )
            .child(
                button("export", "Exportar PNG").on_click(cx.listener(|v, _, _, cx| v.export(cx))),
            )
            .child(self.status.clone());
        div()
            .size_full()
            .flex()
            .text_color(rgb(0xe5e7eb))
            .child(viewport)
            .child(panel)
    }
}
pub fn run() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1100.), px(700.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|_| RenderView::new()),
        )
        .detach();
        cx.activate(true);
    });
}


