use crate::state::project_state::ProjectState;
use gpui::{
    div, img, prelude::*, px, relative, rgb, size, App, Bounds, Context, ImageFrame, ImageSource,
    Render, RenderImage, Window, WindowBounds, WindowOptions,
};
use protocol::{RenderId, RenderRequest, RenderSettings, RenderStatus};
use scene_graph::contracts::{CameraId, SceneId};
use std::{sync::Arc, time::Duration};

struct StudioView {
    state: ProjectState,
    next_id: u64,
    message: String,
    displayed_image: Option<Arc<RenderImage>>,
    displayed_render_id: Option<RenderId>,
}

impl StudioView {
    fn new() -> Self {
        Self {
            state: ProjectState::default(),
            next_id: 1,
            message: "Cliente mock local pronto (sem GPU)".into(),
            displayed_image: None,
            displayed_render_id: None,
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let request = RenderRequest {
            render_id: RenderId(format!("mock-{}", self.next_id)),
            scene_id: SceneId("mock-scene".into()),
            camera_id: CameraId("default".into()),
            settings: RenderSettings {
                width: 640,
                height: 400,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 2,
                denoise: false,
                upscale: false,
            },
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

    fn cancel(&mut self, cx: &mut Context<Self>) {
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
                    .w(relative(0.28))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .child("Reflect-Ray · cliente de render")
                    .child("Cliente IPC em processo; mock sem GPU ou modelos.")
                    .child(
                        button("start-mock", "Iniciar mock")
                            .on_click(cx.listener(|view, _, _, cx| view.start(cx))),
                    )
                    .child(
                        button("cancel-mock", "Cancelar")
                            .on_click(cx.listener(|view, _, _, cx| view.cancel(cx))),
                    )
                    .child(
                        button("status-mock", "Consultar estado")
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
