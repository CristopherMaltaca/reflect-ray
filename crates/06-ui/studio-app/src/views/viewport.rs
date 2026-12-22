use crate::state::ipc_client::{DaemonEvent, DaemonIpcClient};
use futures_channel::{mpsc as futures_mpsc, oneshot};
use gpui::{
    div, img, prelude::*, px, relative, rgb, size, App, Bounds, Context, ImageFrame, ImageSource,
    PathPromptOptions, Render, RenderImage, Window, WindowBounds, WindowOptions,
};
use protocol::{
    FrameBufferMetadata, RenderCommand, RenderEvent, RenderId, RenderRequest, RenderSettings,
    TransportMessage,
};
use scene_graph::{contracts::SceneId, Scene};
use std::{
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

const DEFAULT_PORT: u16 = 47832;
const WIDTH: u32 = 640;
const HEIGHT: u32 = 400;
static SCENE_SEQUENCE: AtomicU64 = AtomicU64::new(1);

struct StudioView {
    scene: Scene,
    scene_id: SceneId,
    confirmed_scene: Option<SceneId>,
    registration_pending: Option<SceneId>,
    client: Option<DaemonIpcClient>,
    image: Option<Arc<RenderImage>>,
    active_render: Option<RenderId>,
    cancel_requested: bool,
    pending_render: bool,
    next_render: u64,
    busy: bool,
    denoise: bool,
    status: String,
    last_frame: Option<FrameBufferMetadata>,
    connection_attempted: bool,
}

impl StudioView {
    fn new() -> Self {
        let mut scene = Scene::cornell();
        let scene_id = ensure_scene_id(&mut scene);
        Self {
            scene,
            scene_id,
            confirmed_scene: None,
            registration_pending: None,
            client: None,
            image: None,
            active_render: None,
            cancel_requested: false,
            pending_render: false,
            next_render: 1,
            busy: false,
            denoise: true,
            status: "Cena local pronta · daemon desconectado".into(),
            last_frame: None,
            connection_attempted: false,
        }
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        if self.client.is_some() || self.status.starts_with("Conectando ao daemon") {
            return;
        }
        self.busy = true;
        self.status = format!("Conectando ao daemon em 127.0.0.1:{DEFAULT_PORT}…");
        let scene = self.scene.clone();
        let scene_id = self.scene_id.clone();
        self.registration_pending = Some(scene_id.clone());
        let (tx, rx) = oneshot::channel();
        let worker = thread::Builder::new()
            .name("studio-daemon-connect".into())
            .spawn(move || {
                let result = DaemonIpcClient::connect(DEFAULT_PORT).and_then(|(client, events)| {
                    client
                        .register_scene(scene_id, scene)
                        .map_err(|error| std::io::Error::other(error.message))?;
                    Ok((client, events))
                });
                let _ = tx.send(result.map_err(|error| error.to_string()));
            });
        if let Err(error) = worker {
            self.busy = false;
            self.registration_pending = None;
            self.status = format!("Não foi possível iniciar conexão: {error}");
            cx.notify();
            return;
        }
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.await {
                let _ = this.update(cx, |view, cx| match result {
                    Ok((client, events)) => {
                        view.client = Some(client);
                        view.status = "Conectado · aguardando confirmação da cena…".into();
                        view.busy = false;
                        view.listen(events, cx);
                    }
                    Err(error) => {
                        view.client = None;
                        view.confirmed_scene = None;
                        view.registration_pending = None;
                        view.pending_render = false;
                        view.busy = false;
                        view.status = format!("Daemon indisponível: {error}");
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn listen(&mut self, mut events: futures_mpsc::Receiver<DaemonEvent>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            use futures_util::StreamExt;
            while let Some(event) = events.next().await {
                if this
                    .update(cx, |view, cx| view.on_daemon_event(event, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn on_daemon_event(&mut self, event: DaemonEvent, cx: &mut Context<Self>) {
        match event {
            DaemonEvent::Disconnected(error) => {
                self.client = None;
                self.confirmed_scene = None;
                self.registration_pending = None;
                self.active_render = None;
                self.cancel_requested = false;
                self.pending_render = false;
                self.busy = false;
                self.status = format!("Conexão com daemon encerrada: {}", friendly_error(&error));
            }
            DaemonEvent::Message(TransportMessage::SceneRegistered { scene_id, .. }) => {
                if scene_id != self.scene_id {
                    return;
                }
                self.confirmed_scene = Some(scene_id);
                self.registration_pending = None;
                self.status = "Cena registrada no daemon".into();
                if self.pending_render {
                    self.pending_render = false;
                    self.send_render();
                }
            }
            DaemonEvent::Message(TransportMessage::Error {
                request_id: Some(_),
                error,
            }) => {
                self.busy = false;
                self.pending_render = false;
                self.registration_pending = None;
                self.status = format!("Daemon rejeitou a operação: {}", error.message);
            }
            DaemonEvent::Message(TransportMessage::Error {
                request_id: None,
                error,
            }) => {
                self.status = format!("Daemon rejeitou o comando: {}", error.message);
            }
            DaemonEvent::Frame { metadata, bgra } => {
                if self.cancel_requested || self.active_render.as_ref() != Some(&metadata.render_id)
                {
                    return;
                }
                match ImageFrame::from_bgra(metadata.width, metadata.height, bgra, Duration::ZERO) {
                    Ok(frame) => {
                        self.image = Some(Arc::new(RenderImage::from_frames([frame])));
                        self.last_frame = Some(metadata);
                        self.status = "Frame recebido do daemon".into();
                    }
                    Err(error) => {
                        self.status = format!("Frame inválido: {error}");
                    }
                }
            }
            DaemonEvent::Message(TransportMessage::Event(event)) => {
                self.on_render_event(event);
            }
            DaemonEvent::Message(_) => {}
        }
        cx.notify();
    }

    fn on_render_event(&mut self, event: RenderEvent) {
        match event {
            RenderEvent::Accepted { render_id } if self.is_current(&render_id) => {
                self.status = "Render aceito pelo daemon".into();
            }
            RenderEvent::Progress {
                render_id,
                progress,
            } if self.is_current(&render_id) => {
                self.status = format!("Renderizando · {:.0}%", progress.fraction * 100.0);
            }
            RenderEvent::FrameReady { metadata } if self.is_current(&metadata.render_id) => {
                self.status = "Recebendo frame…".into();
            }
            RenderEvent::Completed { render_id } if self.is_current(&render_id) => {
                self.active_render = None;
                self.cancel_requested = false;
                self.busy = false;
                self.status = "Render concluído".into();
            }
            RenderEvent::Cancelled { render_id } if self.is_current(&render_id) => {
                self.active_render = None;
                self.cancel_requested = false;
                self.busy = false;
                self.status = "Render cancelado".into();
            }
            RenderEvent::Failed { render_id, error } if self.is_current(&render_id) => {
                self.active_render = None;
                self.cancel_requested = false;
                self.busy = false;
                self.status = format!("Falha no render: {}", error.message);
            }
            _ => {}
        }
    }

    fn is_current(&self, id: &RenderId) -> bool {
        self.active_render.as_ref() == Some(id)
    }

    fn start_render(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.status = "Preparando render…".into();
        if self.client.is_none() {
            self.pending_render = true;
            self.connect(cx);
        } else if self.confirmed_scene.as_ref() == Some(&self.scene_id) {
            self.send_render();
            cx.notify();
        } else if self.registration_pending.as_ref() == Some(&self.scene_id) {
            self.pending_render = true;
            self.status = "Aguardando confirmação do registro da cena…".into();
            cx.notify();
        } else if let Some(client) = &self.client {
            self.pending_render = true;
            self.registration_pending = Some(self.scene_id.clone());
            self.status = "Registrando cena no daemon…".into();
            if let Err(error) = client.register_scene(self.scene_id.clone(), self.scene.clone()) {
                self.pending_render = false;
                self.registration_pending = None;
                self.busy = false;
                self.status = format!("Não foi possível registrar a cena: {}", error.message);
            }
            cx.notify();
        }
    }

    fn send_render(&mut self) {
        let Some(client) = &self.client else {
            self.busy = false;
            self.status = "Daemon desconectado".into();
            return;
        };
        let id = RenderId(format!("studio-{}", self.next_render));
        self.next_render += 1;
        self.active_render = Some(id.clone());
        self.cancel_requested = false;
        let request = RenderRequest {
            render_id: id,
            scene_id: self.scene_id.clone(),
            camera_id: self.scene_id_camera(),
            settings: RenderSettings {
                width: WIDTH,
                height: HEIGHT,
                samples_per_pixel: 4,
                seed: self.next_render,
                max_bounces: 2,
                denoise: self.denoise,
                upscale: false,
            },
        };
        if let Err(error) = client.send_command(RenderCommand::Start(request)) {
            self.active_render = None;
            self.busy = false;
            self.status = format!("Não foi possível iniciar o render: {}", error.message);
        } else {
            self.status = "Render enviado ao daemon".into();
        }
    }

    fn scene_id_camera(&self) -> scene_graph::contracts::CameraId {
        scene_graph::contracts::CameraId("default".into())
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.active_render.clone() else {
            return;
        };
        if let Some(client) = &self.client {
            match client.send_command(RenderCommand::Cancel { render_id: id }) {
                Ok(()) => {
                    self.cancel_requested = true;
                    self.status = "Cancelamento solicitado…".into()
                }
                Err(error) => {
                    self.status = format!("Falha ao solicitar cancelamento: {}", error.message)
                }
            }
        }
        cx.notify();
    }

    fn load_scene(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.registration_pending.is_some() {
            self.status = "Aguarde a operação atual terminar".into();
            cx.notify();
            return;
        }
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Abrir scene.json".into()),
        });
        self.busy = true;
        self.status = "Abrindo cena…".into();
        cx.spawn(async move |this, cx| {
            let selected = match selection.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next().map(Ok),
                Ok(Ok(None)) => None,
                Ok(Err(error)) => Some(Err(format!("seletor de arquivos falhou: {error}"))),
                Err(error) => Some(Err(format!("seletor de arquivos interrompido: {error}"))),
            };
            let Some(selected) = selected else {
                let _ = this.update(cx, |view, cx| {
                    view.busy = false;
                    view.status = "Abertura de cena cancelada".into();
                    cx.notify();
                });
                return;
            };
            let path = match selected {
                Ok(path) => path,
                Err(error) => {
                    let _ = this.update(cx, |view, cx| {
                        view.busy = false;
                        view.status = error;
                        cx.notify();
                    });
                    return;
                }
            };
            let (tx, rx) = oneshot::channel();
            let worker = thread::Builder::new()
                .name("studio-scene-load".into())
                .spawn(move || {
                    let result = Scene::load(Path::new(&path)).map_err(|error| error.to_string());
                    let _ = tx.send(result);
                });
            if let Err(error) = worker {
                let _ = this.update(cx, |view, cx| {
                    view.busy = false;
                    view.status = format!("Não foi possível iniciar leitura da cena: {error}");
                    cx.notify();
                });
                return;
            }
            let result = rx
                .await
                .map_err(|error| format!("leitura da cena interrompida: {error}"));
            let _ = this.update(cx, |view, cx| {
                view.busy = false;
                match result {
                    Ok(Ok(mut scene)) => {
                        view.scene_id = ensure_scene_id(&mut scene);
                        view.scene = scene;
                        let previous_scene_id = view.confirmed_scene.take();
                        view.registration_pending = None;
                        view.pending_render = false;
                        view.status = "Cena carregada localmente".into();
                        if let Some(client) = &view.client {
                            view.status = "Registrando cena no daemon…".into();
                            view.registration_pending = Some(view.scene_id.clone());
                            if let Some(previous_scene_id) = previous_scene_id {
                                let _ = client.remove_scene(previous_scene_id);
                            }
                            if let Err(error) =
                                client.register_scene(view.scene_id.clone(), view.scene.clone())
                            {
                                view.registration_pending = None;
                                view.status = format!(
                                    "Cena local válida, mas registro falhou: {}",
                                    error.message
                                );
                            }
                        }
                    }
                    Ok(Err(error)) => view.status = format!("Cena inválida ou ilegível: {error}"),
                    Err(error) => view.status = error,
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn ensure_scene_id(scene: &mut Scene) -> SceneId {
    if let Some(id) = &scene.scene_id {
        return id.clone();
    }
    let id = SceneId(format!(
        "studio-scene-{}",
        SCENE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    scene.scene_id = Some(id.clone());
    id
}

impl Render for StudioView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.connection_attempted {
            self.connection_attempted = true;
            self.connect(cx);
        }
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
            viewport = viewport.child("O viewport exibirá pixels recebidos do daemon");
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
        let mut panel = div()
            .w(relative(0.25))
            .h_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(0x20242b))
            .text_color(rgb(0xe5e7eb))
            .child("Reflect-Ray Studio")
            .child(
                button("connect", "Conectar ao daemon")
                    .on_click(cx.listener(|view, _, _, cx| view.connect(cx))),
            )
            .child(
                button("load-scene", "Importar scene.json")
                    .on_click(cx.listener(|view, _, _, cx| view.load_scene(cx))),
            )
            .child(
                button("render", "Renderizar (640 × 400 · 4 spp)")
                    .on_click(cx.listener(|view, _, _, cx| view.start_render(cx))),
            )
            .child(
                button("cancel", "Cancelar render")
                    .on_click(cx.listener(|view, _, _, cx| view.cancel(cx))),
            )
            .child(
                button(
                    "denoise",
                    if self.denoise {
                        "☑ Denoising"
                    } else {
                        "☐ Denoising"
                    },
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.denoise = !view.denoise;
                    cx.notify();
                })),
            )
            .child(self.status.clone());
        if let Some(frame) = &self.last_frame {
            panel = panel.child(format!(
                "Frame {} · {}×{} · {:?}",
                frame.frame_id.0, frame.width, frame.height, frame.pixel_format
            ));
        }
        div()
            .size_full()
            .flex()
            .text_color(rgb(0xe5e7eb))
            .child(viewport)
            .child(panel)
    }
}

fn friendly_error(error: &str) -> &str {
    if error.contains("timed out") || error.contains("não respondeu") {
        "daemon não respondeu"
    } else if error.contains("version") || error.contains("versão") {
        "versão incompatível"
    } else {
        "conexão encerrada"
    }
}

pub fn run() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1100.0), px(700.0)), cx);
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
