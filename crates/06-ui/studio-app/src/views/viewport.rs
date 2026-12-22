use crate::state::project_state::ProjectState;
use crate::state::render_controls::{actions_for, RenderConfigDraft};
use crate::state::scene_import::SceneImportStatus;
use gpui::{
    div, img, prelude::*, px, relative, rgb, size, App, Bounds, Context, ImageFrame, ImageSource,
    InteractiveElement, PathPromptOptions, Render, RenderImage, Window, WindowBounds,
    WindowOptions,
};
use protocol::{RenderId, RenderRequest, RenderStatus};
use scene_graph::contracts::{CameraId, SceneId};
use sketchup_bridge::{LocalSceneImporter, SceneImporter};
use std::{sync::Arc, time::Duration};

struct StudioView {
    state: ProjectState,
    config: RenderConfigDraft,
    next_id: u64,
    message: String,
    displayed_image: Option<Arc<RenderImage>>,
    displayed_render_id: Option<RenderId>,
}

impl StudioView {
    fn new() -> Self {
        Self {
            state: ProjectState::default(),
            config: RenderConfigDraft::default(),
            next_id: 1,
            message: "Cliente mock local pronto (sem GPU)".into(),
            displayed_image: None,
            displayed_render_id: None,
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.config.validate() {
            self.message = format!("Configuração inválida: {error}");
            cx.notify();
            return;
        }
        if !actions_for(self.state.render.status).can_start {
            self.message = "Aguarde a renderização atual terminar".into();
            cx.notify();
            return;
        }
        let request = RenderRequest {
            render_id: RenderId(format!("mock-{}", self.next_id)),
            scene_id: SceneId("mock-scene".into()),
            camera_id: CameraId("default".into()),
            settings: self.config.settings,
        };
        self.next_id += 1;
        self.displayed_image = None;
        self.displayed_render_id = None;
        let started = self.state.start_render(request);
        let did_start = started.is_ok();
        self.message = match started {
            Ok(()) => "Solicitação enviada".into(),
            Err(error) => format!("Falha de comunicação: {}", error.message),
        };
        if did_start {
            self.advance_one();
        }
        cx.notify();
    }

    fn import_scene(&mut self, cx: &mut Context<Self>) {
        if self.state.scene_import.status == SceneImportStatus::Loading {
            return;
        }
        self.state.scene_import.begin();
        self.message = "Selecionando arquivo de cena…".into();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Importar cena SketchUp (scene.json)".into()),
        });
        cx.notify();

        cx.spawn(async move |this, cx| {
            match selection.await {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        let worker_path = path.clone();
                        let (sender, receiver) = futures_channel::oneshot::channel();
                        std::thread::spawn(move || {
                            let result = LocalSceneImporter.import(worker_path.clone());
                            let _ = sender.send((worker_path, result));
                        });
                        let result = receiver.await;
                        let _ = this.update(cx, |view, cx| {
                            match result {
                                Ok((path, Ok(scene))) => {
                                    view.state.scene_import.complete(path, Ok(scene));
                                    let imported = view.state.scene_import.current.as_ref().unwrap();
                                    view.message = format!(
                                        "{} importada localmente: {} materiais, {} objetos. Não enviada ao renderer.",
                                        imported.name,
                                        imported.scene.materials.len(),
                                        imported.scene.triangles.len() + imported.scene.spheres.len()
                                    );
                                }
                                Ok((path, Err(error))) => {
                                    view.state.scene_import.complete(path, Err(error.clone()));
                                    view.message = format!("Falha ao importar cena: {error}");
                                }
                                Err(_) => {
                                    view.state.scene_import.fail(
                                        "A tarefa local de importação foi interrompida".into(),
                                    );
                                    view.message = "Falha ao importar cena local".into();
                                }
                            }
                            cx.notify();
                        });
                    } else {
                        let _ = this.update(cx, |view, cx| {
                            view.state.scene_import.cancel();
                            view.message = "Importação cancelada".into();
                            cx.notify();
                        });
                    }
                }
                Ok(Ok(None)) => {
                    let _ = this.update(cx, |view, cx| {
                        view.state.scene_import.cancel();
                        view.message = "Importação cancelada".into();
                        cx.notify();
                    });
                }
                Ok(Err(error)) => {
                    let message = format!("Falha no seletor de arquivos: {error}");
                    let _ = this.update(cx, |view, cx| {
                        view.state.scene_import.fail(message.clone());
                        view.message = message;
                        cx.notify();
                    });
                }
                Err(error) => {
                    let message = format!("Seletor de arquivos interrompido: {error}");
                    let _ = this.update(cx, |view, cx| {
                        view.state.scene_import.fail(message.clone());
                        view.message = message;
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if !actions_for(self.state.render.status).can_cancel {
            self.message = "Não há renderização ativa para cancelar".into();
            cx.notify();
            return;
        }
        self.message = match self.state.cancel_render() {
            Ok(()) => {
                let _ = self.state.pump_all();
                "Cancelamento solicitado".into()
            }
            Err(error) => format!("Falha ao cancelar: {}", error.message),
        };
        cx.notify();
    }

    fn query_status(&mut self, cx: &mut Context<Self>) {
        if !actions_for(self.state.render.status).can_query {
            self.message = "Ainda não há renderização para consultar".into();
            cx.notify();
            return;
        }
        self.message = match self.state.query_render_status() {
            Ok(()) => {
                let _ = self.state.pump_all();
                format!("Estado consultado: {:?}", self.state.render.status)
            }
            Err(error) => format!("Falha ao consultar estado: {}", error.message),
        };
        self.sync_image();
        cx.notify();
    }

    fn sync_image(&mut self) {
        let Some(image) = self.state.render.image.as_ref() else {
            if self.state.render.image_error.is_some() {
                self.displayed_image = None;
                self.displayed_render_id = None;
            }
            return;
        };
        if self.displayed_render_id.as_ref() == Some(&image.render_id) {
            return;
        }
        match ImageFrame::from_bgra(
            image.width,
            image.height,
            image.pixels_bgra.clone(),
            Duration::ZERO,
        ) {
            Ok(frame) => {
                self.displayed_image = Some(Arc::new(RenderImage::from_frames([frame])));
                self.displayed_render_id = Some(image.render_id.clone());
            }
            Err(error) => {
                self.displayed_image = None;
                self.displayed_render_id = None;
                self.message = format!("Falha ao carregar imagem do viewport: {error}");
            }
        }
    }

    fn advance_one(&mut self) {
        match self.state.poll_one() {
            Ok(true) => {
                self.message = format!("Estado: {:?}", self.state.render.status);
            }
            Ok(false) => self.message = "Nenhum evento pendente".into(),
            Err(error) => self.message = format!("Falha ao receber evento: {}", error.message),
        }
        self.sync_image();
    }
}

impl Render for StudioView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px_3()
                .py_2()
                .rounded_md()
                .bg(rgb(0x303641))
                .hover(|style| style.bg(rgb(0x414b59)))
                .child(label)
        };
        let render_status = self.state.render.status;
        let actions = actions_for(render_status);
        let status_label = match render_status {
            RenderStatus::Idle => "Pronto para renderizar",
            RenderStatus::Preparing => "Preparando renderização…",
            RenderStatus::Rendering => "Renderizando",
            RenderStatus::Denoising => "Removendo ruído",
            RenderStatus::Upscaling => "Aumentando resolução",
            RenderStatus::Completed => "Render concluído",
            RenderStatus::Cancelled => "Render cancelado",
            RenderStatus::Failed => "Falha na renderização",
        };
        let progress_fraction = match render_status {
            RenderStatus::Rendering | RenderStatus::Denoising | RenderStatus::Upscaling => {
                self.state.render.progress.map(|progress| progress.fraction)
            }
            _ => None,
        };
        let error = self.state.render.error.clone().unwrap_or_default();
        let image_error = self.state.render.image_error.clone().unwrap_or_default();
        let scene_import_label = match &self.state.scene_import.status {
            SceneImportStatus::Empty => "Nenhuma cena importada".to_owned(),
            SceneImportStatus::Loading => "Importação em andamento…".to_owned(),
            SceneImportStatus::Loaded => self
                .state
                .scene_import
                .current
                .as_ref()
                .map(|scene| {
                    format!(
                        "Cena local: {} · {} materiais · {} objetos",
                        scene.name,
                        scene.scene.materials.len(),
                        scene.scene.triangles.len() + scene.scene.spheres.len()
                    )
                })
                .unwrap_or_else(|| "Nenhuma cena importada".into()),
            SceneImportStatus::Failed(error) => format!("Falha na importação: {error}"),
        };
        let retained_scene_note = if matches!(
            &self.state.scene_import.status,
            SceneImportStatus::Failed(_)
        ) && self.state.scene_import.current.is_some()
        {
            "A última cena válida continua disponível localmente.".to_owned()
        } else {
            String::new()
        };
        let settings_summary = format!(
            "{}×{} · {} amostras · {} rebotes · seed {} · denoise {} · upscale {}",
            self.config.settings.width,
            self.config.settings.height,
            self.config.settings.samples_per_pixel,
            self.config.settings.max_bounces,
            self.config.settings.seed,
            if self.config.settings.denoise {
                "sim"
            } else {
                "não"
            },
            if self.config.settings.upscale {
                "sim"
            } else {
                "não"
            },
        );
        let viewport = window.viewport_size();
        let fitted = self.state.render.image.as_ref().and_then(|image| {
            crate::state::project_state::fit_image_size(
                image.width,
                image.height,
                viewport.width.as_f32() * 0.72,
                (viewport.height.as_f32() - 32.0).max(0.0),
            )
        });
        let viewport_content = if let (Some(image), Some(fitted)) = (&self.displayed_image, fitted)
        {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(
                    img(ImageSource::Render(image.clone()))
                        .w(px(fitted.width))
                        .h(px(fitted.height)),
                )
                .child("Prévia de demonstração local do mock; não é saída do renderer")
                .into_any_element()
        } else {
            div()
                .child("Nenhuma imagem de renderização disponível")
                .into_any_element()
        };

        div()
            .size_full()
            .flex()
            .bg(rgb(0x171a20))
            .text_color(rgb(0xe5e7eb))
            .child(
                div()
                    .w(relative(0.72))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(0x101216))
                    .child(viewport_content),
            )
            .child(
                div()
                    .id("studio-controls")
                    .w(relative(0.28))
                    .h_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .child("Reflect-Ray · cliente de render")
                    .child("Cliente IPC em processo; mock sem GPU ou modelos.")
                    .child("Importação local de cena SketchUp")
                    .child("A cena importada permanece local e ainda não é enviada ao renderer.")
                    .child(
                        button("import-scene", "Importar scene.json")
                            .on_click(cx.listener(|view, _, _, cx| view.import_scene(cx))),
                    )
                    .child(scene_import_label)
                    .child(retained_scene_note)
                    .child("Configuração da renderização")
                    .child(settings_summary)
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(button("width-down", "Largura −").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.config.settings.width =
                                        view.config.settings.width.saturating_sub(1).max(1);
                                    cx.notify();
                                },
                            )))
                            .child(button("width-up", "Largura +").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.config.settings.width =
                                        view.config.settings.width.saturating_add(1);
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(button("height-down", "Altura −").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.config.settings.height =
                                        view.config.settings.height.saturating_sub(1).max(1);
                                    cx.notify();
                                },
                            )))
                            .child(button("height-up", "Altura +").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.config.settings.height =
                                        view.config.settings.height.saturating_add(1);
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(button("samples-down", "Amostras −").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.config.settings.samples_per_pixel = view
                                        .config
                                        .settings
                                        .samples_per_pixel
                                        .saturating_sub(1)
                                        .max(1);
                                    cx.notify();
                                },
                            )))
                            .child(button("samples-up", "Amostras +").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.config.settings.samples_per_pixel =
                                        view.config.settings.samples_per_pixel.saturating_add(1);
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(button("bounces-down", "Rebotes −").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.config.settings.max_bounces =
                                        view.config.settings.max_bounces.saturating_sub(1).max(1);
                                    cx.notify();
                                },
                            )))
                            .child(button("bounces-up", "Rebotes +").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.config.settings.max_bounces =
                                        view.config.settings.max_bounces.saturating_add(1);
                                    cx.notify();
                                },
                            )))
                            .child(button("seed-up", "Seed +1").on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.config.settings.seed =
                                        view.config.settings.seed.saturating_add(1);
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                button(
                                    "toggle-denoise",
                                    if self.config.settings.denoise {
                                        "Denoise: sim"
                                    } else {
                                        "Denoise: não"
                                    },
                                )
                                .on_click(cx.listener(
                                    |view, _, _, cx| {
                                        view.config.settings.denoise =
                                            !view.config.settings.denoise;
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button(
                                    "toggle-upscale",
                                    if self.config.settings.upscale {
                                        "Upscale: sim"
                                    } else {
                                        "Upscale: não"
                                    },
                                )
                                .on_click(cx.listener(
                                    |view, _, _, cx| {
                                        view.config.settings.upscale =
                                            !view.config.settings.upscale;
                                        cx.notify();
                                    },
                                )),
                            ),
                    )
                    .child(
                        button(
                            "start-mock",
                            if actions.can_start {
                                "Iniciar renderização mock"
                            } else {
                                "Renderização em andamento"
                            },
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.start(cx))),
                    )
                    .child(
                        button(
                            "cancel-mock",
                            if actions.can_cancel {
                                "Cancelar renderização"
                            } else {
                                "Cancelar (indisponível)"
                            },
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.cancel(cx))),
                    )
                    .child(
                        button(
                            "status-mock",
                            if actions.can_query {
                                "Consultar estado"
                            } else {
                                "Consultar (indisponível)"
                            },
                        )
                        .on_click(cx.listener(|view, _, _, cx| view.query_status(cx))),
                    )
                    .child(
                        button("next-event", "Receber próximo evento").on_click(cx.listener(
                            |view, _, _, cx| {
                                view.advance_one();
                                cx.notify();
                            },
                        )),
                    )
                    .child(status_label)
                    .child(if let Some(fraction) = progress_fraction {
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(relative(0.72))
                                    .h(px(8.0))
                                    .rounded_md()
                                    .bg(rgb(0x3b414b))
                                    .child(
                                        div()
                                            .w(relative(fraction))
                                            .h_full()
                                            .rounded_md()
                                            .bg(rgb(0x5ba8e5)),
                                    ),
                            )
                            .child(format!("{:.0}%", fraction * 100.0))
                            .into_any_element()
                    } else {
                        div().into_any_element()
                    })
                    .child(error)
                    .child(image_error)
                    .child(self.message.clone()),
            )
    }
}

pub fn run() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(900.0), px(500.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|_| StudioView::new()),
        )
        .detach();
        cx.activate(true);
    });
}
