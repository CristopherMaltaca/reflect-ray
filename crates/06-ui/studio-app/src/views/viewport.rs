use crate::state::project_state::ProjectState;
use gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, Context, Render, Window, WindowBounds,
    WindowOptions,
};
use protocol::{RenderId, RenderRequest, RenderSettings};
use scene_graph::contracts::{CameraId, SceneId};

struct StudioView {
    state: ProjectState,
    next_id: u64,
    message: String,
}

impl StudioView {
    fn new() -> Self {
        Self {
            state: ProjectState::default(),
            next_id: 1,
            message: "Cliente mock local pronto (sem GPU)".into(),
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
        cx.notify();
    }

    fn advance_one(&mut self) {
        match self.state.poll_one() {
            Ok(true) => {
                self.message = format!("Estado: {:?}", self.state.render.status);
            }
            Ok(false) => self.message = "Nenhum evento pendente".into(),
            Err(error) => self.message = format!("Falha ao receber evento: {}", error.message),
        }
    }
}

impl Render for StudioView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let progress = self
            .state
            .render
            .progress
            .map(|value| format!("{:.0}%", value.fraction * 100.0))
            .unwrap_or_else(|| "—".into());
        let error = self.state.render.error.clone().unwrap_or_default();

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .bg(rgb(0x171a20))
            .text_color(rgb(0xe5e7eb))
            .child("Reflect-Ray · cliente de render")
            .child("Cliente IPC em processo. O mock não usa GPU nem modelos.")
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
            .child(format!(
                "Estado: {:?} · Progresso: {progress}",
                self.state.render.status
            ))
            .child(error)
            .child(self.message.clone())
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
