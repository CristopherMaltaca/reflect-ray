//! Local TCP server that adapts P2-A messages to the P1 runtime.
use crate::{RenderJobManager, SceneRegistry};
use protocol::{
    bind_loopback, FrameBufferMetadata, FrameId, FrameKind, PixelFormat, RenderCommand,
    RenderError, RenderErrorCode, RenderEvent, RenderId, RenderStatus, TransportMessage,
    CURRENT_VERSION, MAX_FRAME_PAYLOAD_BYTES,
};
use std::{
    collections::{HashMap, HashSet},
    io::{self, Read},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

const MAX_ACTIVE_RENDERS_PER_CLIENT: usize = 2;
const WRITER_QUEUE_DEPTH: usize = 2;
const SOCKET_WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const SESSION_READ_TIMEOUT: Duration = Duration::from_secs(1);

struct SharedServer {
    stopping: AtomicBool,
    next_client_id: AtomicU64,
    clients: Mutex<HashMap<u64, TcpStream>>,
    workers: Mutex<Vec<JoinHandle<()>>>,
}

/// Loopback-only server. `shutdown` closes client sockets, cancels sessions and joins workers.
pub struct LocalRenderServer {
    port: u16,
    shared: Arc<SharedServer>,
    accept_worker: Option<JoinHandle<()>>,
}

impl LocalRenderServer {
    /// Starts listening on 127.0.0.1. Port zero selects an ephemeral port.
    pub fn bind(port: u16) -> io::Result<Self> {
        let listener = bind_loopback(port)?;
        let bound_port = listener.local_addr()?.port();
        let shared = Arc::new(SharedServer {
            stopping: AtomicBool::new(false),
            next_client_id: AtomicU64::new(1),
            clients: Mutex::new(HashMap::new()),
            workers: Mutex::new(Vec::new()),
        });
        let accept_shared = Arc::clone(&shared);
        let accept_worker = thread::Builder::new()
            .name("render-daemon-accept".into())
            .spawn(move || accept_loop(listener, accept_shared))?;
        Ok(Self {
            port: bound_port,
            shared,
            accept_worker: Some(accept_worker),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Stops accepting clients, closes active sockets, and waits without holding locks.
    pub fn shutdown(mut self) -> io::Result<()> {
        self.shared.stopping.store(true, Ordering::Release);
        // Wake blocking accept using a loopback-only connection.
        let _ = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, self.port));
        let clients = {
            let clients = self
                .shared
                .clients
                .lock()
                .map_err(|_| io::Error::other("client registry poisoned"))?;
            clients
                .values()
                .filter_map(|stream| stream.try_clone().ok())
                .collect::<Vec<_>>()
        };
        for stream in clients {
            let _ = stream.shutdown(Shutdown::Both);
        }
        if let Some(worker) = self.accept_worker.take() {
            worker
                .join()
                .map_err(|_| io::Error::other("accept worker panicked"))?;
        }
        let workers = {
            let mut workers = self
                .shared
                .workers
                .lock()
                .map_err(|_| io::Error::other("worker registry poisoned"))?;
            std::mem::take(&mut *workers)
        };
        for worker in workers {
            worker
                .join()
                .map_err(|_| io::Error::other("client worker panicked"))?;
        }
        Ok(())
    }
}

impl Drop for LocalRenderServer {
    fn drop(&mut self) {
        if let Some(worker) = self.accept_worker.take() {
            self.shared.stopping.store(true, Ordering::Release);
            let _ = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, self.port));
            let clients = self
                .shared
                .clients
                .lock()
                .map(|clients| {
                    clients
                        .values()
                        .filter_map(|stream| stream.try_clone().ok())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for stream in clients {
                let _ = stream.shutdown(Shutdown::Both);
            }
            let _ = worker.join();
            let workers = self
                .shared
                .workers
                .lock()
                .map(|mut workers| std::mem::take(&mut *workers))
                .unwrap_or_default();
            for worker in workers {
                let _ = worker.join();
            }
        }
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<SharedServer>) {
    while !shared.stopping.load(Ordering::Acquire) {
        let (stream, address) = match listener.accept() {
            Ok(connection) => connection,
            Err(_) if shared.stopping.load(Ordering::Acquire) => break,
            Err(_) => continue,
        };
        if !address.ip().is_loopback() || shared.stopping.load(Ordering::Acquire) {
            let _ = stream.shutdown(Shutdown::Both);
            continue;
        }
        if stream.set_read_timeout(Some(SESSION_READ_TIMEOUT)).is_err() {
            let _ = stream.shutdown(Shutdown::Both);
            continue;
        }
        let id = shared.next_client_id.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut clients) = shared.clients.lock() {
            if shared.stopping.load(Ordering::Acquire) {
                let _ = stream.shutdown(Shutdown::Both);
                continue;
            }
            match stream.try_clone() {
                Ok(clone) => {
                    clients.insert(id, clone);
                }
                Err(_) => {
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
            }
        } else {
            let _ = stream.shutdown(Shutdown::Both);
            continue;
        }
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name(format!("render-daemon-client-{id}"))
            .spawn(move || {
                let _ = handle_client(stream, id, worker_shared);
            });
        match worker {
            Ok(worker) => {
                if let Ok(mut workers) = shared.workers.lock() {
                    workers.push(worker);
                }
            }
            Err(_) => {
                if let Ok(mut clients) = shared.clients.lock() {
                    clients.remove(&id);
                }
            }
        }
    }
}

fn handle_client(
    mut reader: TcpStream,
    client_id: u64,
    shared: Arc<SharedServer>,
) -> io::Result<()> {
    let result = handle_session(&mut reader, &shared);
    let _ = reader.shutdown(Shutdown::Both);
    if let Ok(mut clients) = shared.clients.lock() {
        clients.remove(&client_id);
    }
    result
}

fn handle_session(reader: &mut TcpStream, shared: &Arc<SharedServer>) -> io::Result<()> {
    let hello = match protocol::read_message(reader) {
        Ok(message) => message,
        Err(error) => {
            let mut writer = reader.try_clone()?;
            let _ = protocol::write_message(
                &mut writer,
                &error_message(RenderErrorCode::ProtocolMismatch, error.to_string()),
            );
            return Err(error);
        }
    };
    if !matches!(hello, TransportMessage::Hello { version } if version.major == CURRENT_VERSION.major)
    {
        protocol::write_message(
            reader,
            &error_message(
                RenderErrorCode::ProtocolMismatch,
                "handshake Hello ausente ou incompatível".into(),
            ),
        )?;
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid handshake",
        ));
    }

    let writer_stream = reader.try_clone()?;
    writer_stream.set_write_timeout(Some(SOCKET_WRITE_TIMEOUT))?;
    let (outgoing, outgoing_rx) = mpsc::sync_channel(WRITER_QUEUE_DEPTH);
    let writer_worker = thread::Builder::new()
        .name("render-daemon-writer".into())
        .spawn(move || {
            let mut writer = writer_stream;
            while let Ok(message) = outgoing_rx.recv() {
                if protocol::write_message(&mut writer, &message).is_err() {
                    let _ = writer.shutdown(Shutdown::Both);
                    break;
                }
            }
        })?;
    send_control(
        &outgoing,
        TransportMessage::HelloAccepted {
            version: CURRENT_VERSION,
        },
    )?;

    let scenes = SceneRegistry::default();
    let manager = RenderJobManager::new(scenes.clone());
    let active = Arc::new(Mutex::new(HashSet::<RenderId>::new()));
    let statuses = Arc::new(Mutex::new(HashMap::<RenderId, RenderStatus>::new()));
    let mut forwarders = Vec::new();
    let mut input = Vec::new();

    let session_result = loop {
        if shared.stopping.load(Ordering::Acquire) {
            break Ok(());
        }
        let message = match read_session_message(reader, &mut input) {
            Ok(Some(message)) => message,
            Ok(None) => continue,
            Err(error) => break Err(error),
        };
        match message {
            TransportMessage::RegisterScene {
                request_id,
                scene_id,
                scene,
            } => {
                let result = if scenes.get(&scene_id).is_ok() {
                    Err(RenderError {
                        code: RenderErrorCode::InvalidRequest,
                        message: "SceneId já registrado nesta sessão".into(),
                    })
                } else {
                    scenes.register(scene_id.clone(), scene)
                };
                let response = match result {
                    Ok(()) => TransportMessage::SceneRegistered {
                        request_id,
                        scene_id,
                    },
                    Err(error) => TransportMessage::Error {
                        request_id: Some(request_id),
                        error,
                    },
                };
                send_control(&outgoing, response)?;
            }
            TransportMessage::RemoveScene {
                request_id,
                scene_id,
            } => match scenes.remove(&scene_id) {
                Ok(removed) => send_control(
                    &outgoing,
                    TransportMessage::SceneRemoved {
                        request_id,
                        scene_id,
                        removed,
                    },
                )?,
                Err(error) => send_control(
                    &outgoing,
                    TransportMessage::Error {
                        request_id: Some(request_id),
                        error,
                    },
                )?,
            },
            TransportMessage::Command(RenderCommand::Start(request)) => {
                let id = request.render_id.clone();
                let can_start = active
                    .lock()
                    .map(|jobs| jobs.len() < MAX_ACTIVE_RENDERS_PER_CLIENT)
                    .unwrap_or(false);
                if !can_start {
                    send_control(
                        &outgoing,
                        failed_event(
                            id,
                            RenderErrorCode::BackendUnavailable,
                            "limite de renders simultâneos por sessão atingido",
                        ),
                    )?;
                    continue;
                }
                match manager.submit(request.clone()) {
                    Ok(events) => {
                        if let Ok(mut jobs) = active.lock() {
                            jobs.insert(id.clone());
                        }
                        if let Ok(mut current) = statuses.lock() {
                            current.insert(id.clone(), RenderStatus::Preparing);
                        }
                        let tx = outgoing.clone();
                        let active_jobs = Arc::clone(&active);
                        let current_status = Arc::clone(&statuses);
                        let forwarder_id = id.clone();
                        let forwarder = thread::Builder::new()
                            .name(format!("render-forward-{}", id.0))
                            .spawn(move || {
                                forward_events(
                                    events,
                                    tx,
                                    request.settings.denoise,
                                    active_jobs,
                                    current_status,
                                    forwarder_id,
                                );
                            });
                        match forwarder {
                            Ok(worker) => forwarders.push(worker),
                            Err(error) => {
                                let _ = manager.cancel(&id);
                                send_control(&outgoing, failed_event(id, RenderErrorCode::BackendUnavailable, format!("não foi possível criar encaminhador de eventos: {error}")))?;
                            }
                        }
                    }
                    Err(error) => {
                        send_control(&outgoing, failed_event(id, error.code, error.message))?
                    }
                }
            }
            TransportMessage::Command(RenderCommand::Cancel { render_id }) => {
                if let Err(error) = manager.cancel(&render_id) {
                    send_control(
                        &outgoing,
                        TransportMessage::Error {
                            request_id: None,
                            error,
                        },
                    )?;
                }
            }
            TransportMessage::Command(RenderCommand::GetStatus {
                request_id,
                render_id,
            }) => {
                let status = statuses
                    .lock()
                    .ok()
                    .and_then(|map| map.get(&render_id).copied())
                    .unwrap_or(RenderStatus::Idle);
                send_control(
                    &outgoing,
                    TransportMessage::Event(RenderEvent::Status {
                        request_id,
                        render_id,
                        status,
                    }),
                )?;
            }
            TransportMessage::Command(RenderCommand::Ping { request_id }) => {
                send_control(
                    &outgoing,
                    TransportMessage::Event(RenderEvent::Pong { request_id }),
                )?;
            }
            TransportMessage::Command(RenderCommand::Shutdown { request_id }) => {
                send_control(
                    &outgoing,
                    TransportMessage::Error {
                        request_id: Some(request_id),
                        error: RenderError {
                            code: RenderErrorCode::InvalidRequest,
                            message:
                                "shutdown remoto não está habilitado; encerre o host do daemon"
                                    .into(),
                        },
                    },
                )?;
            }
            _ => send_control(
                &outgoing,
                error_message(
                    RenderErrorCode::InvalidRequest,
                    "mensagem não permitida após handshake".into(),
                ),
            )?,
        }
    };

    let _ = manager.shutdown();
    for forwarder in forwarders {
        let _ = forwarder.join();
    }
    drop(outgoing);
    let _ = writer_worker.join();
    session_result
}

/// Reads one framed message while retaining partial bytes across socket timeouts.
/// A timeout with no complete message is an idle poll, not a disconnect.
fn read_session_message<R: Read>(
    reader: &mut R,
    buffer: &mut Vec<u8>,
) -> io::Result<Option<TransportMessage>> {
    loop {
        if buffer.len() >= 4 {
            let length = u32::from_be_bytes(buffer[..4].try_into().unwrap()) as usize;
            if length == 0 || length > protocol::MAX_WIRE_MESSAGE_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "comprimento de mensagem inválido ou excessivo",
                ));
            }
            let frame_length = 4_usize.checked_add(length).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "comprimento de frame excedido")
            })?;
            if buffer.len() >= frame_length {
                let body = &buffer[4..frame_length];
                let message: TransportMessage = serde_json::from_slice(body).map_err(|error| {
                    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
                })?;
                message
                    .validate()
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                buffer.drain(..frame_length);
                return Ok(Some(message));
            }
        }

        let mut chunk = [0_u8; 8192];
        match reader.read(&mut chunk) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "conexão encerrada durante leitura da mensagem",
                ));
            }
            Ok(count) => buffer.extend_from_slice(&chunk[..count]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(None)
            }
            Err(error) => return Err(error),
        }
    }
}

fn forward_events(
    events: mpsc::Receiver<crate::JobMessage>,
    outgoing: mpsc::SyncSender<TransportMessage>,
    denoise: bool,
    active: Arc<Mutex<HashSet<RenderId>>>,
    statuses: Arc<Mutex<HashMap<RenderId, RenderStatus>>>,
    render_id: RenderId,
) {
    for message in events {
        let terminal = matches!(
            message.event,
            RenderEvent::Completed { .. }
                | RenderEvent::Cancelled { .. }
                | RenderEvent::Failed { .. }
        );
        let is_progress = matches!(message.event, RenderEvent::Progress { .. });
        if let RenderEvent::Progress { render_id, .. } = &message.event {
            if let Ok(mut current) = statuses.lock() {
                current.insert(render_id.clone(), RenderStatus::Rendering);
            }
        }
        if let (RenderEvent::Completed { render_id }, Some(output)) =
            (&message.event, message.output)
        {
            if let Ok(mut current) = statuses.lock() {
                current.insert(render_id.clone(), RenderStatus::Completed);
            }
            match encode_beauty_frame(
                render_id,
                output.aovs.width,
                output.aovs.height,
                &output.beauty,
                denoise,
            ) {
                Ok(frame) => {
                    let metadata = match &frame {
                        TransportMessage::Frame { metadata, .. } => metadata.clone(),
                        _ => unreachable!(),
                    };
                    if !send_progress_or_control(
                        &outgoing,
                        TransportMessage::Event(RenderEvent::FrameReady { metadata }),
                        false,
                    ) || !send_progress_or_control(&outgoing, frame, false)
                        || !send_progress_or_control(
                            &outgoing,
                            TransportMessage::Event(message.event),
                            false,
                        )
                    {
                        break;
                    }
                }
                Err(error) => {
                    let _ = send_progress_or_control(
                        &outgoing,
                        failed_event(render_id.clone(), error.code, error.message),
                        false,
                    );
                }
            }
        } else {
            if terminal {
                let status = match &message.event {
                    RenderEvent::Cancelled { .. } => RenderStatus::Cancelled,
                    RenderEvent::Failed { .. } => RenderStatus::Failed,
                    _ => RenderStatus::Completed,
                };
                if let Ok(mut current) = statuses.lock() {
                    current.insert(render_id.clone(), status);
                }
            }
            if !send_progress_or_control(
                &outgoing,
                TransportMessage::Event(message.event),
                is_progress,
            ) {
                break;
            }
        }
        if terminal {
            if let Ok(mut jobs) = active.lock() {
                jobs.remove(&render_id);
            }
            break;
        }
    }
}

fn encode_beauty_frame(
    render_id: &RenderId,
    width: u32,
    height: u32,
    pixels: &[[f32; 4]],
    denoise: bool,
) -> Result<TransportMessage, RenderError> {
    let row_stride = width
        .checked_mul(16)
        .ok_or_else(|| frame_error("row stride overflow"))?;
    let expected_pixels = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| frame_error("pixel count overflow"))?;
    if width == 0 || height == 0 || pixels.len() != expected_pixels {
        return Err(frame_error("beauty dimensions do not match payload"));
    }
    let byte_len = pixels
        .len()
        .checked_mul(16)
        .ok_or_else(|| frame_error("frame payload overflow"))?;
    if byte_len > MAX_FRAME_PAYLOAD_BYTES {
        return Err(frame_error("frame payload exceeds transport limit"));
    }
    let mut bytes = Vec::with_capacity(byte_len);
    for pixel in pixels {
        for channel in pixel {
            if !channel.is_finite() {
                return Err(frame_error("beauty contains non-finite value"));
            }
            bytes.extend_from_slice(&channel.to_le_bytes());
        }
    }
    Ok(TransportMessage::Frame {
        metadata: FrameBufferMetadata {
            render_id: render_id.clone(),
            sequence: 0,
            width,
            height,
            row_stride_bytes: row_stride,
            pixel_format: PixelFormat::Rgba32Float,
            frame_id: FrameId(format!("{}-beauty", render_id.0)),
            kind: if denoise {
                FrameKind::Denoised
            } else {
                FrameKind::Beauty
            },
            color_space: protocol::ColorSpace::LinearSrgb,
            buffer_size_bytes: byte_len as u64,
        },
        pixels: bytes,
    })
}

fn send_progress_or_control(
    outgoing: &mpsc::SyncSender<TransportMessage>,
    message: TransportMessage,
    is_progress: bool,
) -> bool {
    if is_progress {
        match outgoing.try_send(message) {
            Ok(()) | Err(mpsc::TrySendError::Full(_)) => true,
            Err(mpsc::TrySendError::Disconnected(_)) => false,
        }
    } else {
        outgoing.send(message).is_ok()
    }
}

fn send_control(
    outgoing: &mpsc::SyncSender<TransportMessage>,
    message: TransportMessage,
) -> io::Result<()> {
    outgoing
        .send(message)
        .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "local writer disconnected"))
}

fn frame_error(message: &str) -> RenderError {
    RenderError {
        code: RenderErrorCode::RenderFailure,
        message: message.into(),
    }
}

fn failed_event(
    render_id: RenderId,
    code: RenderErrorCode,
    message: impl Into<String>,
) -> TransportMessage {
    TransportMessage::Event(RenderEvent::Failed {
        render_id,
        error: RenderError {
            code,
            message: message.into(),
        },
    })
}

fn error_message(code: RenderErrorCode, message: String) -> TransportMessage {
    TransportMessage::Error {
        request_id: None,
        error: RenderError { code, message },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{
        connect_loopback, read_message, write_message, ProtocolVersion, RenderRequest,
        RenderSettings, RequestId,
    };
    use scene_graph::contracts::{CameraId, SceneId};
    use scene_graph::Scene;
    use std::io::Write;

    struct PausingReader {
        bytes: Vec<u8>,
        offset: usize,
        pause_at: usize,
        paused: bool,
    }

    impl std::io::Read for PausingReader {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            if self.offset >= self.pause_at && !self.paused {
                self.paused = true;
                return Err(io::ErrorKind::WouldBlock.into());
            }
            let count = output
                .len()
                .min(self.bytes.len().saturating_sub(self.offset))
                .min(
                    if self.paused {
                        self.bytes.len()
                    } else {
                        self.pause_at
                    }
                    .saturating_sub(self.offset),
                );
            if count == 0 {
                return Ok(0);
            }
            output[..count].copy_from_slice(&self.bytes[self.offset..self.offset + count]);
            self.offset += count;
            Ok(count)
        }
    }

    #[test]
    fn session_timeout_keeps_partial_message_for_the_next_read() {
        let message = TransportMessage::Hello {
            version: CURRENT_VERSION,
        };
        let mut bytes = Vec::new();
        protocol::write_message(&mut bytes, &message).unwrap();
        let mut reader = PausingReader {
            pause_at: 7,
            bytes,
            offset: 0,
            paused: false,
        };
        let mut buffer = Vec::new();
        assert!(read_session_message(&mut reader, &mut buffer)
            .unwrap()
            .is_none());
        assert!(matches!(
            read_session_message(&mut reader, &mut buffer).unwrap(),
            Some(TransportMessage::Hello { version }) if version.major == CURRENT_VERSION.major
        ));
    }

    fn request(
        render_id: &str,
        scene_id: &str,
        denoise: bool,
        width: u32,
        height: u32,
    ) -> RenderRequest {
        RenderRequest {
            render_id: RenderId(render_id.into()),
            scene_id: SceneId(scene_id.into()),
            camera_id: CameraId("camera".into()),
            settings: RenderSettings {
                width,
                height,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 1,
                denoise,
                upscale: false,
            },
        }
    }

    fn client(server: &LocalRenderServer) -> TcpStream {
        let mut stream = connect_loopback(server.port()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        write_message(
            &mut stream,
            &TransportMessage::Hello {
                version: CURRENT_VERSION,
            },
        )
        .unwrap();
        assert!(matches!(
            read_message(&mut stream).unwrap(),
            TransportMessage::HelloAccepted { .. }
        ));
        stream
    }

    #[test]
    fn tcp_session_delivers_complete_frames_with_and_without_denoising() {
        let server = LocalRenderServer::bind(0).unwrap();
        let mut stream = client(&server);
        let scene_id = SceneId("client-scene".into());
        let mut scene = Scene::cornell();
        scene.scene_id = Some(scene_id.clone());
        write_message(
            &mut stream,
            &TransportMessage::RegisterScene {
                request_id: RequestId("reg".into()),
                scene_id: scene_id.clone(),
                scene,
            },
        )
        .unwrap();
        assert!(
            matches!(read_message(&mut stream).unwrap(), TransportMessage::SceneRegistered { scene_id: got, .. } if got == scene_id)
        );
        for (render_id, denoise, expected_kind) in [
            ("tcp-denoised", true, FrameKind::Denoised),
            ("tcp-raw", false, FrameKind::Beauty),
        ] {
            write_message(
                &mut stream,
                &TransportMessage::Command(RenderCommand::Start(request(
                    render_id,
                    "client-scene",
                    denoise,
                    4,
                    3,
                ))),
            )
            .unwrap();
            let mut progress = Vec::new();
            let mut frame_seen = false;
            let mut completed = false;
            for _ in 0..20 {
                match read_message(&mut stream).unwrap() {
                    TransportMessage::Event(RenderEvent::Progress {
                        render_id: got,
                        progress: value,
                    }) => {
                        assert_eq!(got, RenderId(render_id.into()));
                        progress.push(value.fraction);
                    }
                    TransportMessage::Event(RenderEvent::FrameReady { metadata }) => {
                        assert_eq!(metadata.render_id, RenderId(render_id.into()))
                    }
                    TransportMessage::Frame { metadata, pixels } => {
                        assert_eq!(metadata.render_id, RenderId(render_id.into()));
                        assert_eq!(metadata.pixel_format, PixelFormat::Rgba32Float);
                        assert_eq!(metadata.kind, expected_kind);
                        assert_eq!(metadata.width, 4);
                        assert_eq!(metadata.height, 3);
                        assert_eq!(metadata.validate(pixels.len()), Ok(()));
                        assert_eq!(pixels.len(), 4 * 3 * 16);
                        frame_seen = true;
                    }
                    TransportMessage::Event(RenderEvent::Completed { render_id: got }) => {
                        assert_eq!(got, RenderId(render_id.into()));
                        completed = true;
                        break;
                    }
                    TransportMessage::Event(RenderEvent::Failed { error, .. }) => {
                        panic!("{error:?}")
                    }
                    _ => {}
                }
            }
            assert!(frame_seen && completed);
            assert!(!progress.is_empty());
            assert!(progress.windows(2).all(|pair| pair[0] <= pair[1]));
        }
        server.shutdown().unwrap();
    }

    #[test]
    fn invalid_handshake_and_unknown_scene_are_rejected() {
        let server = LocalRenderServer::bind(0).unwrap();
        let mut bad = connect_loopback(server.port()).unwrap();
        bad.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let hello = serde_json::to_vec(&TransportMessage::Hello {
            version: ProtocolVersion { major: 9, minor: 0 },
        })
        .unwrap();
        bad.write_all(&(hello.len() as u32).to_be_bytes()).unwrap();
        bad.write_all(&hello).unwrap();
        assert!(
            matches!(read_message(&mut bad).unwrap(), TransportMessage::Error { error, .. } if error.code == RenderErrorCode::ProtocolMismatch)
        );
        let mut stream = client(&server);
        write_message(
            &mut stream,
            &TransportMessage::Command(RenderCommand::Start(request(
                "missing", "absent", false, 1, 1,
            ))),
        )
        .unwrap();
        assert!(
            matches!(read_message(&mut stream).unwrap(), TransportMessage::Event(RenderEvent::Failed { error, .. }) if error.code == RenderErrorCode::SceneUnavailable)
        );
        server.shutdown().unwrap();
    }
}
