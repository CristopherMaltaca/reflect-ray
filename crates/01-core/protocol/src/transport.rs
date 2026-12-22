//! Length-prefixed local TCP transport for protocol messages.
use crate::{
    FrameBufferMetadata, ProtocolVersion, RenderCommand, RenderEvent, RequestId, CURRENT_VERSION,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use scene_graph::{contracts::SceneId, Scene};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    io::{self, Read, Write},
    net::{SocketAddrV4, TcpListener, TcpStream},
};

/// Maximum encoded JSON envelope size accepted from the local transport.
pub const MAX_WIRE_MESSAGE_BYTES: usize = 80 * 1024 * 1024;
/// Maximum decoded pixel payload in one frame message.
pub const MAX_FRAME_PAYLOAD_BYTES: usize = 48 * 1024 * 1024;

/// Typed control and frame messages carried over the length-prefixed stream.
#[derive(Clone, Serialize, Deserialize)]
pub enum TransportMessage {
    Hello {
        version: ProtocolVersion,
    },
    HelloAccepted {
        version: ProtocolVersion,
    },
    RegisterScene {
        request_id: RequestId,
        scene_id: SceneId,
        scene: Scene,
    },
    SceneRegistered {
        request_id: RequestId,
        scene_id: SceneId,
    },
    RemoveScene {
        request_id: RequestId,
        scene_id: SceneId,
    },
    SceneRemoved {
        request_id: RequestId,
        scene_id: SceneId,
        removed: bool,
    },
    Command(RenderCommand),
    Event(RenderEvent),
    Frame {
        metadata: FrameBufferMetadata,
        #[serde(with = "base64_bytes")]
        pixels: Vec<u8>,
    },
    Error {
        request_id: Option<RequestId>,
        error: crate::RenderError,
    },
}

mod base64_bytes {
    use super::*;

    pub fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&BASE64.encode(bytes))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let encoded = String::deserialize(deserializer)?;
        BASE64.decode(encoded).map_err(serde::de::Error::custom)
    }
}

impl TransportMessage {
    /// Checks handshake compatibility, request settings, scene validity, and pixel metadata.
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::Hello { version } | Self::HelloAccepted { version } => {
                validate_version(*version)?;
            }
            Self::RegisterScene {
                scene_id, scene, ..
            } => {
                scene.validate().map_err(|error| error.to_string())?;
                if scene
                    .scene_id
                    .as_ref()
                    .is_some_and(|embedded| embedded != scene_id)
                {
                    return Err("SceneId diverge do identificador fornecido no registro".into());
                }
            }
            Self::Command(RenderCommand::Start(request)) => {
                request.settings.validate().map_err(|error| error.message)?
            }
            Self::Command(_)
            | Self::SceneRegistered { .. }
            | Self::RemoveScene { .. }
            | Self::SceneRemoved { .. }
            | Self::Error { .. } => {}
            Self::Event(RenderEvent::Ready { version }) => validate_version(*version)?,
            Self::Event(RenderEvent::Progress { progress, .. }) => {
                if !progress.fraction.is_finite()
                    || !(0.0..=1.0).contains(&progress.fraction)
                    || progress.total_units == 0
                    || progress.completed_units > progress.total_units
                {
                    return Err("evento de progresso inválido".into());
                }
            }
            Self::Frame { metadata, pixels } => {
                if pixels.len() > MAX_FRAME_PAYLOAD_BYTES {
                    return Err("payload de frame excede o limite".into());
                }
                metadata.validate(pixels.len())?;
            }
            Self::Event(_) => {}
        }
        Ok(())
    }
}

fn validate_version(version: ProtocolVersion) -> Result<(), String> {
    if version.major != CURRENT_VERSION.major {
        return Err(format!(
            "versão principal incompatível: recebida {}, esperada {}",
            version.major, CURRENT_VERSION.major
        ));
    }
    Ok(())
}

/// Writes one JSON message prefixed by its unsigned big-endian byte length.
/// `write_all` handles short writes from TCP and other streams.
pub fn write_message<W: Write>(writer: &mut W, message: &TransportMessage) -> io::Result<()> {
    message.validate().map_err(invalid_data)?;
    let body = serde_json::to_vec(message).map_err(invalid_data)?;
    if body.is_empty() || body.len() > MAX_WIRE_MESSAGE_BYTES {
        return Err(invalid_data("mensagem excede o limite de enquadramento"));
    }
    let length = u32::try_from(body.len()).map_err(invalid_data)?;
    writer.write_all(&length.to_be_bytes())?;
    writer.write_all(&body)
}

/// Reads a complete framed message, validating the advertised length before allocation.
/// `read_exact` handles partial TCP reads and reports truncated frames as `UnexpectedEof`.
pub fn read_message<R: Read>(reader: &mut R) -> io::Result<TransportMessage> {
    let mut header = [0_u8; 4];
    reader.read_exact(&mut header)?;
    let length = u32::from_be_bytes(header) as usize;
    if length == 0 || length > MAX_WIRE_MESSAGE_BYTES {
        return Err(invalid_data(
            "comprimento de mensagem inválido ou excessivo",
        ));
    }
    let mut body = vec![0_u8; length];
    reader.read_exact(&mut body)?;
    let message: TransportMessage = serde_json::from_slice(&body).map_err(invalid_data)?;
    message.validate().map_err(invalid_data)?;
    Ok(message)
}

/// Binds only to IPv4 loopback. Port zero requests an ephemeral port.
pub fn bind_loopback(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind(SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, port))
}

/// Connects only to IPv4 loopback.
pub fn connect_loopback(port: u16) -> io::Result<TcpStream> {
    TcpStream::connect(SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, port))
}

fn invalid_data(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColorSpace, FrameId, FrameKind, PixelFormat, RenderProgress, RenderSettings};
    use crate::{RenderId, RenderRequest};
    use scene_graph::contracts::CameraId;
    use std::{io::Cursor, thread, time::Duration};

    fn request() -> RenderRequest {
        RenderRequest {
            render_id: RenderId("r-1".into()),
            scene_id: SceneId("scene-1".into()),
            camera_id: CameraId("camera-1".into()),
            settings: RenderSettings {
                width: 2,
                height: 2,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 1,
                denoise: false,
                upscale: false,
            },
        }
    }

    fn frame(bytes: Vec<u8>) -> TransportMessage {
        TransportMessage::Frame {
            metadata: FrameBufferMetadata {
                render_id: RenderId("r-1".into()),
                sequence: 0,
                width: 2,
                height: 2,
                row_stride_bytes: 8,
                pixel_format: PixelFormat::Rgba8Unorm,
                frame_id: FrameId("frame-1".into()),
                kind: FrameKind::Beauty,
                color_space: ColorSpace::Srgb,
                buffer_size_bytes: 16,
            },
            pixels: bytes,
        }
    }

    struct ShortWriter {
        bytes: Vec<u8>,
        max: usize,
    }
    impl Write for ShortWriter {
        fn write(&mut self, input: &[u8]) -> io::Result<usize> {
            let count = input.len().min(self.max);
            self.bytes.extend_from_slice(&input[..count]);
            Ok(count)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct ShortReader<R> {
        inner: R,
        max: usize,
    }
    impl<R: Read> Read for ShortReader<R> {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            let count = output.len().min(self.max);
            self.inner.read(&mut output[..count])
        }
    }

    #[test]
    fn framed_messages_round_trip_scene_commands_events_and_frame_bytes() {
        let mut scene = Scene::cornell();
        scene.scene_id = Some(SceneId("scene-1".into()));
        let messages = [
            TransportMessage::Hello {
                version: CURRENT_VERSION,
            },
            TransportMessage::RegisterScene {
                request_id: RequestId("q-1".into()),
                scene_id: SceneId("scene-1".into()),
                scene,
            },
            TransportMessage::SceneRegistered {
                request_id: RequestId("q-1".into()),
                scene_id: SceneId("scene-1".into()),
            },
            TransportMessage::RemoveScene {
                request_id: RequestId("q-2".into()),
                scene_id: SceneId("scene-1".into()),
            },
            TransportMessage::SceneRemoved {
                request_id: RequestId("q-2".into()),
                scene_id: SceneId("scene-1".into()),
                removed: true,
            },
            TransportMessage::Command(RenderCommand::Start(request())),
            TransportMessage::Command(RenderCommand::Cancel {
                render_id: RenderId("r-1".into()),
            }),
            TransportMessage::Event(RenderEvent::Progress {
                render_id: RenderId("r-1".into()),
                progress: RenderProgress {
                    fraction: 0.5,
                    completed_units: 1,
                    total_units: 2,
                },
            }),
            frame(vec![7; 16]),
        ];
        for message in messages {
            let mut writer = ShortWriter {
                bytes: Vec::new(),
                max: 3,
            };
            write_message(&mut writer, &message).unwrap();
            let mut reader = ShortReader {
                inner: Cursor::new(writer.bytes),
                max: 2,
            };
            let decoded = read_message(&mut reader).unwrap();
            decoded.validate().unwrap();
        }
        let mut writer = ShortWriter {
            bytes: Vec::new(),
            max: 5,
        };
        write_message(&mut writer, &frame(vec![7; 16])).unwrap();
        let decoded = read_message(&mut Cursor::new(writer.bytes)).unwrap();
        assert!(matches!(decoded, TransportMessage::Frame { pixels, .. } if pixels == vec![7; 16]));
    }

    #[test]
    fn frame_payload_length_and_metadata_must_match() {
        assert!(frame(vec![0; 16]).validate().is_ok());
        assert!(frame(vec![0; 15]).validate().is_err());
        let mut overflow = frame(Vec::new());
        if let TransportMessage::Frame { metadata, .. } = &mut overflow {
            metadata.width = u32::MAX;
            metadata.row_stride_bytes = 1;
        }
        assert!(overflow.validate().is_err());
        assert!(frame(vec![0; MAX_FRAME_PAYLOAD_BYTES + 1])
            .validate()
            .is_err());
    }

    #[test]
    fn rejects_incompatible_versions_and_invalid_requests() {
        assert!(TransportMessage::Hello {
            version: ProtocolVersion { major: 2, minor: 0 }
        }
        .validate()
        .is_err());
        let mut invalid = request();
        invalid.settings.width = 0;
        assert!(TransportMessage::Command(RenderCommand::Start(invalid))
            .validate()
            .is_err());
    }

    #[test]
    fn rejects_truncated_malformed_and_oversized_messages() {
        let mut truncated = Cursor::new(vec![0, 0, 0, 10, b'{', b'}']);
        assert!(
            matches!(read_message(&mut truncated), Err(error) if error.kind() == io::ErrorKind::UnexpectedEof)
        );
        let mut malformed_body = vec![0, 0, 0, 1, b'{'];
        assert!(read_message(&mut Cursor::new(&mut malformed_body)).is_err());
        let oversized = (MAX_WIRE_MESSAGE_BYTES as u32 + 1).to_be_bytes();
        assert!(
            matches!(read_message(&mut Cursor::new(oversized)), Err(error) if error.kind() == io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn tcp_loopback_client_and_server_exchange_framed_messages() {
        let listener = bind_loopback(0).unwrap();
        assert!(listener.local_addr().unwrap().ip().is_loopback());
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, address) = listener.accept().unwrap();
            assert!(address.ip().is_loopback());
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let message = read_message(&mut stream).unwrap();
            assert!(matches!(message, TransportMessage::Hello { .. }));
            write_message(
                &mut stream,
                &TransportMessage::HelloAccepted {
                    version: CURRENT_VERSION,
                },
            )
            .unwrap();
        });
        let mut client = connect_loopback(port).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        write_message(
            &mut client,
            &TransportMessage::Hello {
                version: CURRENT_VERSION,
            },
        )
        .unwrap();
        assert!(matches!(
            read_message(&mut client).unwrap(),
            TransportMessage::HelloAccepted { .. }
        ));
        server.join().unwrap();
    }

    #[test]
    fn scene_ids_are_assigned_by_registering_client_and_confirmed_explicitly() {
        let id = SceneId("client-assigned-id".into());
        let mut scene = Scene::cornell();
        scene.scene_id = Some(id.clone());
        let registration = TransportMessage::RegisterScene {
            request_id: RequestId("register-1".into()),
            scene_id: id.clone(),
            scene,
        };
        assert!(registration.validate().is_ok());
        let confirmation = TransportMessage::SceneRegistered {
            request_id: RequestId("register-1".into()),
            scene_id: id,
        };
        assert!(confirmation.validate().is_ok());
    }
}
