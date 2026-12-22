//! Mock IPC for tests and a background-thread TCP client for the P2 transport.
use futures_channel::mpsc as futures_mpsc;
use protocol::{
    connect_loopback, read_message, write_message, IpcError, RenderCommand, RequestId,
    TransportMessage, CURRENT_VERSION, MAX_FRAME_PAYLOAD_BYTES,
};
#[cfg(test)]
use protocol::{RenderEvent, RenderIpc, RenderProgress};
use scene_graph::contracts::SceneId;
use scene_graph::Scene;
#[cfg(test)]
use std::collections::VecDeque;
use std::{
    io,
    net::{Shutdown, TcpStream},
    sync::mpsc,
    thread,
    time::Duration,
};

#[cfg(test)]
#[derive(Default)]
pub struct MockIpcClient {
    events: VecDeque<RenderEvent>,
}

#[cfg(test)]
impl RenderIpc for MockIpcClient {
    fn send(&mut self, command: RenderCommand) -> Result<(), IpcError> {
        match command {
            RenderCommand::Start(request) => {
                let id = request.render_id;
                self.events.push_back(RenderEvent::Accepted {
                    render_id: id.clone(),
                });
                self.events.push_back(RenderEvent::Progress {
                    render_id: id.clone(),
                    progress: RenderProgress {
                        fraction: 0.5,
                        completed_units: 1,
                        total_units: 2,
                    },
                });
                self.events
                    .push_back(RenderEvent::Completed { render_id: id });
            }
            RenderCommand::Cancel { render_id } => {
                self.events.push_back(RenderEvent::Cancelled { render_id })
            }
            RenderCommand::Ping { request_id } => {
                self.events.push_back(RenderEvent::Pong { request_id })
            }
            RenderCommand::GetStatus {
                request_id,
                render_id,
            } => self.events.push_back(RenderEvent::Status {
                request_id,
                render_id,
                status: protocol::RenderStatus::Idle,
            }),
            RenderCommand::Shutdown { .. } => {}
        }
        Ok(())
    }

    fn try_recv(&mut self) -> Result<Option<RenderEvent>, IpcError> {
        Ok(self.events.pop_front())
    }
}

pub enum DaemonEvent {
    Message(TransportMessage),
    Frame {
        metadata: protocol::FrameBufferMetadata,
        bgra: Vec<u8>,
    },
    Disconnected(String),
}

/// Socket ownership stays on dedicated reader/writer threads. UI methods only enqueue messages.
pub struct DaemonIpcClient {
    outgoing: mpsc::Sender<TransportMessage>,
    socket: TcpStream,
}

impl DaemonIpcClient {
    /// Connects and completes the P2-A handshake. Call this from a worker thread.
    pub fn connect(port: u16) -> io::Result<(Self, futures_mpsc::Receiver<DaemonEvent>)> {
        let mut stream = connect_loopback(port)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        write_message(
            &mut stream,
            &TransportMessage::Hello {
                version: CURRENT_VERSION,
            },
        )?;
        match read_message(&mut stream)? {
            TransportMessage::HelloAccepted { version }
                if version.major == CURRENT_VERSION.major => {}
            TransportMessage::Error { error, .. } => {
                return Err(io::Error::new(io::ErrorKind::InvalidData, error.message))
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "daemon respondeu com handshake inválido",
                ))
            }
        }

        stream.set_read_timeout(None)?;
        stream.set_write_timeout(None)?;
        let reader = stream.try_clone()?;
        let writer = stream.try_clone()?;
        let (outgoing, outgoing_rx) = mpsc::channel::<TransportMessage>();
        let (events_tx, events_rx) = futures_mpsc::channel(2);
        let mut writer_events = events_tx.clone();
        thread::Builder::new()
            .name("studio-daemon-writer".into())
            .spawn(move || {
                let mut writer = writer;
                while let Ok(message) = outgoing_rx.recv() {
                    if let Err(error) = write_message(&mut writer, &message) {
                        let _ = send_event_blocking(
                            &mut writer_events,
                            DaemonEvent::Disconnected(error.to_string()),
                        );
                        let _ = writer.shutdown(Shutdown::Both);
                        break;
                    }
                }
            })?;
        let mut reader_events = events_tx;
        thread::Builder::new()
            .name("studio-daemon-reader".into())
            .spawn(move || {
                let mut reader = reader;
                loop {
                    match read_message(&mut reader) {
                        Ok(TransportMessage::Frame { metadata, pixels }) => {
                            let converted = frame_to_bgra8(&metadata, &pixels);
                            match converted {
                                Ok(bgra) => {
                                    if !send_event_blocking(
                                        &mut reader_events,
                                        DaemonEvent::Frame { metadata, bgra },
                                    ) {
                                        break;
                                    }
                                }
                                Err(error) => {
                                    let _ = send_event_blocking(
                                        &mut reader_events,
                                        DaemonEvent::Disconnected(format!(
                                            "frame inválido: {error}"
                                        )),
                                    );
                                    break;
                                }
                            }
                        }
                        Ok(message) => {
                            if !send_event_blocking(
                                &mut reader_events,
                                DaemonEvent::Message(message),
                            ) {
                                break;
                            }
                        }
                        Err(error) => {
                            let _ = send_event_blocking(
                                &mut reader_events,
                                DaemonEvent::Disconnected(error.to_string()),
                            );
                            break;
                        }
                    }
                }
            })?;
        Ok((
            Self {
                outgoing,
                socket: stream,
            },
            events_rx,
        ))
    }

    pub fn register_scene(&self, scene_id: SceneId, scene: Scene) -> Result<(), IpcError> {
        self.send_message(TransportMessage::RegisterScene {
            request_id: RequestId(format!("register-{}", scene_id.0)),
            scene_id,
            scene,
        })
    }

    pub fn remove_scene(&self, scene_id: SceneId) -> Result<(), IpcError> {
        self.send_message(TransportMessage::RemoveScene {
            request_id: RequestId(format!("remove-{}", scene_id.0)),
            scene_id,
        })
    }

    pub fn send_command(&self, command: RenderCommand) -> Result<(), IpcError> {
        self.send_message(TransportMessage::Command(command))
    }

    fn send_message(&self, message: TransportMessage) -> Result<(), IpcError> {
        message.validate().map_err(|message| IpcError { message })?;
        self.outgoing.send(message).map_err(|error| IpcError {
            message: error.to_string(),
        })
    }
}

fn send_event_blocking(
    sender: &mut futures_mpsc::Sender<DaemonEvent>,
    mut event: DaemonEvent,
) -> bool {
    loop {
        match sender.try_send(event) {
            Ok(()) => return true,
            Err(error) if error.is_full() => {
                event = error.into_inner();
                thread::sleep(Duration::from_millis(1));
            }
            Err(_) => return false,
        }
    }
}

impl Drop for DaemonIpcClient {
    fn drop(&mut self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}

/// Validates and converts transport RGBA32F linear-sRGB bytes to GPUI BGRA8 sRGB bytes.
pub fn frame_to_bgra8(
    metadata: &protocol::FrameBufferMetadata,
    bytes: &[u8],
) -> Result<Vec<u8>, String> {
    metadata.validate(bytes.len())?;
    if metadata.frame_id.0.is_empty() {
        return Err("FrameId ausente".into());
    }
    if !matches!(
        metadata.kind,
        protocol::FrameKind::Beauty | protocol::FrameKind::Denoised
    ) {
        return Err("tipo de frame não é uma imagem Beauty exibível".into());
    }
    if metadata.pixel_format != protocol::PixelFormat::Rgba32Float {
        return Err("formato de frame não suportado pelo viewport".into());
    }
    if bytes.len() > MAX_FRAME_PAYLOAD_BYTES {
        return Err("payload RGBA32F inválido".into());
    }
    let count = (metadata.width as usize)
        .checked_mul(metadata.height as usize)
        .ok_or("dimensões de frame excedem o espaço de endereçamento")?;
    let output_size = count.checked_mul(4).ok_or("tamanho de frame excedido")?;
    let mut output = Vec::with_capacity(output_size);
    let row_bytes = (metadata.width as usize)
        .checked_mul(16)
        .ok_or("stride da linha excedido")?;
    for row in bytes.chunks_exact(metadata.row_stride_bytes as usize) {
        for pixel in row[..row_bytes].as_chunks::<16>().0 {
            let mut rgba = [0_u8; 4];
            for (index, channel) in rgba[..3].iter_mut().enumerate() {
                let start = index * 4;
                let value = f32::from_le_bytes(pixel[start..start + 4].try_into().unwrap());
                if !value.is_finite() {
                    return Err("frame contém valor não finito".into());
                }
                let value = value.max(0.0);
                let srgb = match metadata.color_space {
                    protocol::ColorSpace::LinearSrgb => {
                        if value <= 0.0031308 {
                            12.92 * value
                        } else {
                            1.055 * value.powf(1.0 / 2.4) - 0.055
                        }
                    }
                    protocol::ColorSpace::Srgb => value,
                    protocol::ColorSpace::Data => {
                        return Err("espaço de cor Data não pode ser exibido como Beauty".into())
                    }
                };
                *channel = (srgb.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
            let alpha = f32::from_le_bytes(pixel[12..16].try_into().unwrap());
            if !alpha.is_finite() {
                return Err("frame contém alpha não finito".into());
            }
            rgba[3] = (alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            output.extend_from_slice(&[rgba[2], rgba[1], rgba[0], rgba[3]]);
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;
    use protocol::{FrameBufferMetadata, FrameId, FrameKind, PixelFormat, RenderId};
    use scene_graph::contracts::CameraId;
    use std::{net::TcpListener, thread};

    fn frame_metadata() -> FrameBufferMetadata {
        FrameBufferMetadata {
            render_id: RenderId("r1".into()),
            sequence: 0,
            width: 1,
            height: 1,
            row_stride_bytes: 16,
            pixel_format: PixelFormat::Rgba32Float,
            frame_id: FrameId("f1".into()),
            kind: FrameKind::Beauty,
            color_space: protocol::ColorSpace::LinearSrgb,
            buffer_size_bytes: 16,
        }
    }

    #[test]
    fn frame_conversion_validates_layout_and_converts_linear_srgb_once() {
        let mut bytes = Vec::new();
        for value in [0.0_f32, 0.5, 1.0, 1.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        assert_eq!(
            frame_to_bgra8(&frame_metadata(), &bytes).unwrap(),
            [255, 188, 0, 255]
        );
        assert!(frame_to_bgra8(&frame_metadata(), &bytes[..15]).is_err());
        let mut invalid = bytes;
        invalid[..4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(frame_to_bgra8(&frame_metadata(), &invalid).is_err());
    }

    #[test]
    fn frame_conversion_preserves_srgb_and_ignores_valid_row_padding() {
        let mut metadata = frame_metadata();
        metadata.color_space = protocol::ColorSpace::Srgb;
        metadata.row_stride_bytes = 20;
        metadata.height = 2;
        metadata.buffer_size_bytes = 40;
        let mut bytes = Vec::new();
        for value in [0.0_f32, 0.5, 1.0, 1.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&[123; 4]);
        for value in [0.0_f32, 0.5, 1.0, 1.0] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        bytes.extend_from_slice(&[234; 4]);
        assert_eq!(
            frame_to_bgra8(&metadata, &bytes).unwrap(),
            [255, 128, 0, 255, 255, 128, 0, 255]
        );
    }

    #[test]
    fn tcp_client_registers_and_sends_start_with_confirmed_scene_id() {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            assert!(matches!(
                read_message(&mut stream).unwrap(),
                TransportMessage::Hello { .. }
            ));
            write_message(
                &mut stream,
                &TransportMessage::HelloAccepted {
                    version: CURRENT_VERSION,
                },
            )
            .unwrap();
            let registration = read_message(&mut stream).unwrap();
            let (request_id, scene_id) = match registration {
                TransportMessage::RegisterScene {
                    request_id,
                    scene_id,
                    ..
                } => (request_id, scene_id),
                _ => panic!("expected registration"),
            };
            write_message(
                &mut stream,
                &TransportMessage::SceneRegistered {
                    request_id,
                    scene_id: scene_id.clone(),
                },
            )
            .unwrap();
            match read_message(&mut stream).unwrap() {
                TransportMessage::Command(RenderCommand::Start(request)) => {
                    assert_eq!(request.scene_id, scene_id)
                }
                _ => panic!("expected start"),
            }
            assert!(matches!(
                read_message(&mut stream).unwrap(),
                TransportMessage::Command(RenderCommand::Cancel { render_id })
                    if render_id == RenderId("r1".into())
            ));
            write_message(
                &mut stream,
                &TransportMessage::Event(RenderEvent::Accepted {
                    render_id: RenderId("r1".into()),
                }),
            )
            .unwrap();
            write_message(
                &mut stream,
                &TransportMessage::Event(RenderEvent::Progress {
                    render_id: RenderId("r1".into()),
                    progress: RenderProgress {
                        fraction: 0.5,
                        completed_units: 1,
                        total_units: 2,
                    },
                }),
            )
            .unwrap();
            let metadata = frame_metadata();
            write_message(
                &mut stream,
                &TransportMessage::Event(RenderEvent::FrameReady {
                    metadata: metadata.clone(),
                }),
            )
            .unwrap();
            let mut pixels = Vec::new();
            for value in [0.25_f32, 0.5, 0.75, 1.0] {
                pixels.extend_from_slice(&value.to_le_bytes());
            }
            write_message(&mut stream, &TransportMessage::Frame { metadata, pixels }).unwrap();
            write_message(
                &mut stream,
                &TransportMessage::Event(RenderEvent::Cancelled {
                    render_id: RenderId("r1".into()),
                }),
            )
            .unwrap();
        });
        let id = SceneId("scene-confirmed".into());
        let mut scene = Scene::cornell();
        scene.scene_id = Some(id.clone());
        let (client, mut events) = DaemonIpcClient::connect(port).unwrap();
        client.register_scene(id.clone(), scene).unwrap();
        client
            .send_command(RenderCommand::Start(protocol::RenderRequest {
                render_id: RenderId("r1".into()),
                scene_id: id,
                camera_id: CameraId("default".into()),
                settings: protocol::RenderSettings {
                    width: 2,
                    height: 2,
                    samples_per_pixel: 1,
                    seed: 0,
                    max_bounces: 1,
                    denoise: false,
                    upscale: false,
                },
            }))
            .unwrap();
        client
            .send_command(RenderCommand::Cancel {
                render_id: RenderId("r1".into()),
            })
            .unwrap();
        server.join().unwrap();
        let received = futures_executor::block_on(async {
            let mut received = Vec::new();
            for _ in 0..6 {
                received.push(events.next().await.expect("daemon event stream closed"));
            }
            received
        });
        assert!(matches!(
            received[0],
            DaemonEvent::Message(TransportMessage::SceneRegistered { .. })
        ));
        assert!(matches!(
            received[1],
            DaemonEvent::Message(TransportMessage::Event(RenderEvent::Accepted { .. }))
        ));
        assert!(matches!(
            received[2],
            DaemonEvent::Message(TransportMessage::Event(RenderEvent::Progress { .. }))
        ));
        assert!(matches!(
            received[3],
            DaemonEvent::Message(TransportMessage::Event(RenderEvent::FrameReady { .. }))
        ));
        assert!(matches!(received[4], DaemonEvent::Frame { .. }));
        assert!(matches!(
            received[5],
            DaemonEvent::Message(TransportMessage::Event(RenderEvent::Cancelled { .. }))
        ));
    }

    #[test]
    fn client_rejects_incompatible_handshake() {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_message(&mut stream).unwrap();
            write_message(
                &mut stream,
                &TransportMessage::Error {
                    request_id: None,
                    error: protocol::RenderError {
                        code: protocol::RenderErrorCode::ProtocolMismatch,
                        message: "major incompatível".into(),
                    },
                },
            )
            .unwrap();
        });
        assert!(DaemonIpcClient::connect(port).is_err());
        server.join().unwrap();
    }

    #[test]
    fn mock_sends_start_and_returns_progress_and_completion() {
        let mut ipc = MockIpcClient::default();
        ipc.send(RenderCommand::Start(protocol::RenderRequest {
            render_id: RenderId("render-1".into()),
            scene_id: SceneId("scene-1".into()),
            camera_id: scene_graph::contracts::CameraId("default".into()),
            settings: protocol::RenderSettings {
                width: 4,
                height: 4,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 2,
                denoise: false,
                upscale: false,
            },
        }))
        .unwrap();
        assert!(matches!(
            ipc.try_recv().unwrap(),
            Some(RenderEvent::Accepted { .. })
        ));
        assert!(matches!(
            ipc.try_recv().unwrap(),
            Some(RenderEvent::Progress { .. })
        ));
        assert!(matches!(
            ipc.try_recv().unwrap(),
            Some(RenderEvent::Completed { .. })
        ));
        assert!(ipc.try_recv().unwrap().is_none());
    }
}
