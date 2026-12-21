use crate::state::ipc_client::MockIpcClient;
use gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, Context, Render, Window, WindowBounds,
    WindowOptions,
};
use protocol::{RenderCommand, RenderId, RenderIpc, RenderRequest, RenderSettings};

struct StudioView {
    ipc: MockIpcClient,
    next_id: u64,
    status: String,
}

impl StudioView {
    fn new() -> Self {
        Self {
            ipc: MockIpcClient::default(),
            next_id: 1,
            status: "Mock local pronto (sem GPU)".into(),
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let id = RenderId(format!("mock-{}", self.next_id));
        self.next_id += 1;
        let command = RenderCommand::Start(RenderRequest {
            render_id: id,
            scene_id: scene_graph::contracts::SceneId("mock-scene".into()),
            camera_id: scene_graph::contracts::CameraId("default".into()),
            settings: RenderSettings {
                width: 640,
                height: 400,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 2,
                denoise: false,
                upscale: false,
            },
        });
        match self.ipc.send(command) {
            Ok(()) => {
                while let Ok(Some(event)) = self.ipc.try_recv() {
                    self.status = match event {
                        protocol::RenderEvent::Accepted { .. } => "Render mock aceito".into(),
                        protocol::RenderEvent::Progress { progress, .. } => {
                            format!("Progresso mock: {:.0}%", progress.fraction * 100.0)
                        }
                        protocol::RenderEvent::Completed { .. } => "Render mock concluído".into(),
                        protocol::RenderEvent::Cancelled { .. } => "Render mock cancelado".into(),
                        protocol::RenderEvent::Failed { error, .. } => {
                            format!("Falha: {}", error.message)
                        }
                        protocol::RenderEvent::FrameReady { .. } => "Frame mock recebido".into(),
                        protocol::RenderEvent::Ready { .. } => "Daemon pronto".into(),
                        protocol::RenderEvent::Pong { .. } => "Daemon respondeu".into(),
                        protocol::RenderEvent::Status { status, .. } => {
                            format!("Estado: {status:?}")
                        }
                    };
                }
            }
            Err(error) => self.status = format!("Falha IPC: {}", error.message),
        }
        cx.notify();
    }
}

impl Render for StudioView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().flex_col().gap_4().p_6().bg(rgb(0x171a20)).text_color(rgb(0xe5e7eb))
            .child("Reflect-Ray · preparação arquitetural")
            .child("A UI usa o contrato IPC com um mock em processo. Nenhuma GPU ou modelo é carregado.")
            .child(div().id("start-mock").px_3().py_2().rounded_md().bg(rgb(0x303641))
                .hover(|style| style.bg(rgb(0x414b59))).child("Executar render mock")
                .on_click(cx.listener(|view, _, _, cx| view.start(cx))))
            .child(self.status.clone())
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
