//! Experimento GPUI isolado para avaliar navegação de uma cena 3D.
use futures_channel::mpsc::{self, UnboundedReceiver};
use glam::{Mat4, Vec2, Vec3, Vec4};
use gpui::{
    div, img, prelude::*, px, rgb, size, App, Bounds, Context, ImageFrame, ImageSource,
    MouseDownEvent, MouseMoveEvent, Render, RenderImage, Window, WindowBounds, WindowOptions,
};
use scene_graph::Scene;
use std::{
    sync::{mpsc as std_mpsc, Arc},
    thread,
    time::Instant,
};

struct NativeViewportPoc {
    worker: std_mpsc::SyncSender<GpuCommand>,
    events: Option<UnboundedReceiver<GpuEvent>>,
    listening: bool,
    gpu_ready: bool,
    max_dimension: u32,
    render_pending: bool,
    state_sequence: u64,
    submitted_sequence: u64,
    viewport_size: (u32, u32),
    image: Option<Arc<RenderImage>>,
    render_error: Option<String>,
    adapter_name: String,
    paint_ms: f32,
    submit_ms: f32,
    wait_ms: f32,
    convert_ms: f32,
    scene: Scene,
    yaw: f32,
    pitch: f32,
    distance: f32,
    pan: Vec3,
    dragging: bool,
    panning: bool,
    last_mouse: Vec2,
    selected: Option<usize>,
}

enum GpuCommand {
    Render {
        sequence: u64,
        width: u32,
        height: u32,
        view_projection: Mat4,
        selected: Option<usize>,
    },
    Shutdown,
}

enum GpuEvent {
    Ready {
        name: String,
        max_dimension: u32,
    },
    Frame {
        sequence: u64,
        width: u32,
        height: u32,
        bgra: Vec<u8>,
        elapsed_ms: f32,
        submit_ms: f32,
        wait_ms: f32,
        convert_ms: f32,
    },
    Failed(String),
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuVertex {
    position: [f32; 3],
    color: [f32; 4],
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    scene_vertices: wgpu::Buffer,
    vertex_count: u32,
    adapter_name: String,
    max_dimension: u32,
}

impl Gpu {
    fn new(scene: &Scene) -> Result<Self, String> {
        use wgpu::util::DeviceExt;
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| "Nenhum adapter wgpu disponível".to_owned())?;
        let adapter_name = adapter.get_info().name;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("reflect-ray viewport PoC"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults(),
            },
            None,
        ))
        .map_err(|error| format!("Não foi possível criar device wgpu: {error}"))?;
        let mut vertices = Vec::with_capacity(scene.triangles.len() * 6);
        for triangle in &scene.triangles {
            let [a, b, c] = triangle.vertices;
            for (from, to) in [(a, b), (b, c), (c, a)] {
                vertices.push(GpuVertex {
                    position: from,
                    color: [0.71, 0.82, 0.94, 1.0],
                });
                vertices.push(GpuVertex {
                    position: to,
                    color: [0.71, 0.82, 0.94, 1.0],
                });
            }
        }
        let scene_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewport scene wire edges"),
            contents: bytemuck::cast_slice(&vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport camera uniform"),
            size: 64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewport camera layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewport camera bind group"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            }],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewport wireframe shader"), source: wgpu::ShaderSource::Wgsl(r#"
                struct Camera { view_projection: mat4x4<f32> };
                @group(0) @binding(0) var<uniform> camera: Camera;
                struct VertexIn { @location(0) position: vec3<f32>, @location(1) color: vec4<f32> };
                struct VertexOut { @builtin(position) position: vec4<f32>, @location(0) color: vec4<f32> };
                @vertex fn vs_main(input: VertexIn) -> VertexOut {
                    var output: VertexOut;
                    output.position = camera.view_projection * vec4<f32>(input.position, 1.0);
                    output.color = input.color;
                    return output;
                }
                @fragment fn fs_main(input: VertexOut) -> @location(0) vec4<f32> { return input.color; }
            "#.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewport pipeline layout"),
            bind_group_layouts: &[&camera_layout],
            push_constant_ranges: &[],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewport wireframe pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: "vs_main",
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GpuVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
        });
        let max_dimension = device.limits().max_texture_dimension_2d;
        Ok(Self {
            device,
            queue,
            pipeline,
            camera,
            camera_bind_group,
            scene_vertices,
            vertex_count: vertices.len() as u32,
            adapter_name,
            max_dimension,
        })
    }

    fn render(
        &self,
        width: u32,
        height: u32,
        vp: Mat4,
        scene: &Scene,
        selected: Option<usize>,
    ) -> Result<(Vec<u8>, f32, f32, f32), String> {
        use wgpu::util::DeviceExt;
        let started = Instant::now();
        let width = width.max(1);
        let height = height.max(1);
        self.queue
            .write_buffer(&self.camera, 0, bytemuck::cast_slice(&vp.to_cols_array()));
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("viewport offscreen color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let selected_vertices = selected.map(|index| {
            let triangle = &scene.triangles[index];
            let [a, b, c] = triangle.vertices;
            [(a, b), (b, c), (c, a)]
                .into_iter()
                .flat_map(|(from, to)| [from, to])
                .map(|position| GpuVertex {
                    position,
                    color: [1.0, 0.73, 0.25, 1.0],
                })
                .collect::<Vec<_>>()
        });
        let selected_buffer = selected_vertices.as_ref().map(|vertices| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("selected viewport edges"),
                    contents: bytemuck::cast_slice(vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                })
        });
        let padded_bytes_per_row = (width * 4 + wgpu::COPY_BYTES_PER_ROW_ALIGNMENT - 1)
            & !(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT - 1);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewport readback"),
            size: padded_bytes_per_row as u64 * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("viewport frame encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewport wireframe pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.035,
                            g: 0.045,
                            b: 0.06,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_vertex_buffer(0, self.scene_vertices.slice(..));
            pass.draw(0..self.vertex_count, 0..1);
            if let (Some(buffer), Some(vertices)) = (&selected_buffer, &selected_vertices) {
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(0..vertices.len() as u32, 0..1);
            }
        }
        encoder.copy_texture_to_buffer(
            wgpu::ImageCopyTexture {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyBuffer {
                buffer: &readback,
                layout: wgpu::ImageDataLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));
        let submit_ms = started.elapsed().as_secs_f32() * 1000.0;
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let wait_started = Instant::now();
        self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|error| format!("Callback de readback encerrado: {error}"))?
            .map_err(|error| format!("Readback de viewport falhou: {error}"))?;
        let wait_ms = wait_started.elapsed().as_secs_f32() * 1000.0;
        let convert_started = Instant::now();
        let mapped = slice.get_mapped_range();
        let row_bytes = width as usize * 4;
        let mut bgra = vec![0; row_bytes * height as usize];
        for y in 0..height as usize {
            let source_row = y * padded_bytes_per_row as usize;
            let destination_row = y * row_bytes;
            bgra[destination_row..destination_row + row_bytes]
                .copy_from_slice(&mapped[source_row..source_row + row_bytes]);
        }
        drop(mapped);
        readback.unmap();
        let convert_ms = convert_started.elapsed().as_secs_f32() * 1000.0;
        Ok((bgra, submit_ms, wait_ms, convert_ms))
    }
}

fn spawn_gpu_worker(
    scene: Scene,
) -> (
    std_mpsc::SyncSender<GpuCommand>,
    UnboundedReceiver<GpuEvent>,
) {
    let (command_tx, command_rx) = std_mpsc::sync_channel(1);
    let (event_tx, event_rx) = mpsc::unbounded();
    thread::Builder::new()
        .name("native-viewport-gpu".into())
        .spawn(move || {
            let gpu = match Gpu::new(&scene) {
                Ok(gpu) => gpu,
                Err(error) => {
                    let _ = event_tx.unbounded_send(GpuEvent::Failed(error));
                    return;
                }
            };
            if event_tx
                .unbounded_send(GpuEvent::Ready {
                    name: gpu.adapter_name.clone(),
                    max_dimension: gpu.max_dimension,
                })
                .is_err()
            {
                return;
            }
        let mut logged_first_frame = false;
            while let Ok(command) = command_rx.recv() {
                match command {
                    GpuCommand::Shutdown => break,
                    GpuCommand::Render {
                        sequence,
                        width,
                        height,
                        view_projection,
                        selected,
                    } => {
                        let started = Instant::now();
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            gpu.render(width, height, view_projection, &scene, selected)
                        }));
                        match result {
                            Ok(Ok((bgra, submit_ms, wait_ms, convert_ms))) => {
                            if !logged_first_frame {
                                eprintln!("viewport GPU first frame {}x{} on {}: total {:.2} ms (submit {:.2}, readback {:.2}, swizzle {:.2})", width, height, gpu.adapter_name, started.elapsed().as_secs_f32() * 1000.0, submit_ms, wait_ms, convert_ms);
                                logged_first_frame = true;
                            }
                                let event = GpuEvent::Frame {
                                    sequence,
                                    width,
                                    height,
                                    bgra,
                                    elapsed_ms: started.elapsed().as_secs_f32() * 1000.0,
                                    submit_ms,
                                    wait_ms,
                                    convert_ms,
                                };
                                if event_tx.unbounded_send(event).is_err() {
                                    break;
                                }
                            }
                            Ok(Err(error)) => {
                                let _ = event_tx.unbounded_send(GpuEvent::Failed(error));
                            }
                            Err(_) => {
                                let _ = event_tx.unbounded_send(GpuEvent::Failed(
                                    "O device wgpu perdeu-se durante o render da viewport".into(),
                                ));
                            }
                        }
                    }
                }
            }
        })
        .expect("não foi possível iniciar o worker GPU");
    (command_tx, event_rx)
}

impl NativeViewportPoc {
    fn new() -> Self {
        let scene = Scene::bedroom();
        let (worker, events) = spawn_gpu_worker(scene.clone());
        Self {
            worker,
            events: Some(events),
            listening: false,
            gpu_ready: false,
            max_dimension: 1,
            render_pending: false,
            state_sequence: 1,
            submitted_sequence: 0,
            viewport_size: (0, 0),
            image: None,
            render_error: None,
            adapter_name: "inicializando adapter…".into(),
            paint_ms: 0.0,
            submit_ms: 0.0,
            wait_ms: 0.0,
            convert_ms: 0.0,
            scene,
            yaw: 0.55,
            pitch: 0.25,
            distance: 12.0,
            pan: Vec3::ZERO,
            dragging: false,
            panning: false,
            last_mouse: Vec2::ZERO,
            selected: None,
        }
    }

    fn apply_event(&mut self, event: GpuEvent, cx: &mut Context<Self>) {
        match event {
            GpuEvent::Ready {
                name,
                max_dimension,
            } => {
                self.adapter_name = name;
                self.max_dimension = max_dimension;
                self.gpu_ready = true;
            }
            GpuEvent::Failed(error) => {
                self.render_pending = false;
                self.render_error = Some(error);
            }
            GpuEvent::Frame {
                sequence,
                width,
                height,
                bgra,
                elapsed_ms,
                submit_ms,
                wait_ms,
                convert_ms,
            } => {
                self.render_pending = false;
                if sequence == self.state_sequence {
                    match ImageFrame::from_bgra(width, height, bgra, std::time::Duration::ZERO) {
                        Ok(frame) => {
                            self.image = Some(Arc::new(RenderImage::from_frames([frame])));
                            self.paint_ms = elapsed_ms;
                            self.submit_ms = submit_ms;
                            self.wait_ms = wait_ms;
                            self.convert_ms = convert_ms;
                            self.render_error = None;
                        }
                        Err(error) => {
                            self.render_error = Some(format!("Frame da viewport inválido: {error}"))
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    fn view_projection(&self, aspect: f32) -> Mat4 {
        let target = Vec3::new(0.0, 1.3, -0.8) + self.pan;
        let direction = Vec3::new(
            self.yaw.cos() * self.pitch.cos(),
            self.pitch.sin(),
            self.yaw.sin() * self.pitch.cos(),
        );
        Mat4::perspective_rh(45f32.to_radians(), aspect.max(0.1), 0.05, 1000.0)
            * Mat4::look_at_rh(target + direction * self.distance, target, Vec3::Y)
    }

    fn project(&self, vertex: [f32; 3], vp: Mat4, bounds: Bounds<gpui::Pixels>) -> Option<Vec2> {
        let clip = vp * Vec4::new(vertex[0], vertex[1], vertex[2], 1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if !ndc.is_finite() || ndc.z < 0.0 || ndc.z > 1.0 {
            return None;
        }
        Some(Vec2::new(
            bounds.origin.x.as_f32() + (ndc.x + 1.0) * 0.5 * bounds.size.width.as_f32(),
            bounds.origin.y.as_f32() + (1.0 - ndc.y) * 0.5 * bounds.size.height.as_f32(),
        ))
    }

    fn pick(&mut self, position: Vec2, bounds: Bounds<gpui::Pixels>) {
        let vp = self.view_projection(bounds.size.width.as_f32() / bounds.size.height.as_f32());
        let mut nearest = (f32::INFINITY, None);
        for (index, triangle) in self.scene.triangles.iter().enumerate() {
            let projected = triangle
                .vertices
                .map(|vertex| self.project(vertex, vp, bounds));
            if projected.iter().any(Option::is_none) {
                continue;
            }
            let [a, b, c] = projected.map(Option::unwrap);
            if point_in_triangle(position, a, b, c) {
                let center = (a + b + c) / 3.0;
                let distance = center.distance(position);
                if distance < nearest.0 {
                    nearest = (distance, Some(index));
                }
            }
        }
        self.selected = nearest.1;
    }
}

impl Render for NativeViewportPoc {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.listening {
            self.listening = true;
            if let Some(mut events) = self.events.take() {
                cx.spawn(async move |this, cx| {
                    use futures_util::StreamExt;
                    while let Some(event) = events.next().await {
                        if this
                            .update(cx, |view, cx| view.apply_event(event, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
            }
        }
        let bounds = window.bounds();
        let scale_factor = window.scale_factor();
        let width = ((bounds.size.width.as_f32() * 0.76 * scale_factor).round() as u32)
            .clamp(1, self.max_dimension);
        let height = ((bounds.size.height.as_f32() - 72.0).max(1.0) * scale_factor).round() as u32;
        let height = height.clamp(1, self.max_dimension);
        if self.viewport_size != (width, height) {
            self.viewport_size = (width, height);
            self.state_sequence = self.state_sequence.wrapping_add(1);
        }
        if self.gpu_ready && !self.render_pending && self.submitted_sequence != self.state_sequence
        {
            let command = GpuCommand::Render {
                sequence: self.state_sequence,
                width,
                height,
                view_projection: self.view_projection(width as f32 / height as f32),
                selected: self.selected,
            };
            match self.worker.try_send(command) {
                Ok(()) => {
                    self.render_pending = true;
                    self.submitted_sequence = self.state_sequence;
                }
                Err(std_mpsc::TrySendError::Disconnected(_)) => {
                    self.render_error = Some("Worker GPU encerrado".into())
                }
                Err(std_mpsc::TrySendError::Full(_)) => {}
            }
        }
        let triangle_count = self.scene.triangles.len();
        let viewport = div()
            .id("native-viewport")
            .flex_1()
            .h_full()
            .bg(rgb(0x111820))
            .child(self.image.as_ref().map_or_else(
                || {
                    div().size_full().items_center().justify_center().child(
                        self.render_error
                            .clone()
                            .unwrap_or_else(|| "Inicializando viewport GPU…".into()),
                    )
                },
                |image| {
                    div()
                        .size_full()
                        .child(img(ImageSource::Render(image.clone())).size_full())
                },
            ))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.dragging = true;
                    this.panning = event.modifiers.shift;
                    this.last_mouse =
                        Vec2::new(event.position.x.as_f32(), event.position.y.as_f32());
                    let window_bounds = window.bounds();
                    let bounds = Bounds {
                        origin: gpui::point(px(0.0), px(40.0)),
                        size: gpui::size(
                            window_bounds.size.width * 0.76,
                            window_bounds.size.height - px(72.0),
                        ),
                    };
                    this.pick(this.last_mouse, bounds);
                    this.state_sequence = this.state_sequence.wrapping_add(1);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                if !event.dragging() {
                    this.dragging = false;
                    return;
                }
                if this.dragging {
                    let current = Vec2::new(event.position.x.as_f32(), event.position.y.as_f32());
                    let delta = current - this.last_mouse;
                    if this.panning {
                        let direction = Vec3::new(
                            this.yaw.cos() * this.pitch.cos(),
                            this.pitch.sin(),
                            this.yaw.sin() * this.pitch.cos(),
                        );
                        let right = direction.cross(Vec3::Y).normalize_or_zero();
                        let up = right.cross(direction).normalize_or_zero();
                        this.pan += right * (-delta.x * this.distance * 0.0015)
                            + up * (delta.y * this.distance * 0.0015);
                    } else {
                        this.yaw -= delta.x * 0.008;
                        this.pitch = (this.pitch + delta.y * 0.008).clamp(-1.4, 1.4);
                    }
                    this.last_mouse = current;
                    this.state_sequence = this.state_sequence.wrapping_add(1);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                gpui::MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    this.dragging = false;
                    this.panning = false;
                }),
            )
            .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, _, cx| {
                this.distance = (this.distance
                    * (1.0 - event.delta.pixel_delta(px(1.0)).y.as_f32() * 0.002))
                    .clamp(2.0, 80.0);
                this.state_sequence = this.state_sequence.wrapping_add(1);
                cx.notify();
            }));
        let paint_ms = self.paint_ms;
        let hierarchy = self.selected.map_or_else(
            || "Nenhuma face selecionada".into(),
            |i| {
                format!(
                    "Triangle #{i} · material {}",
                    self.scene.triangles[i].material
                )
            },
        );
        div()
            .size_full()
            .flex()
            .text_color(rgb(0xe5e7eb))
            .child(
                div()
                    .w(gpui::relative(0.76))
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(div().h_10().px_3().items_center().child(format!(
                        "Viewport GPU wgpu · {} · cena bedroom · {}×{}",
                        self.adapter_name, width, height
                    )))
                    .child(viewport)
                    .child(div().h_8().px_3().child(format!(
                        "{triangle_count} triângulos · {} materiais",
                        self.scene.materials.len()
                    ))),
            )
            .child(
                div()
                    .w(gpui::relative(0.24))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_3()
                    .bg(rgb(0x202832))
                    .child("Hierarquia")
                    .child(
                        div()
                            .id("fit-scene")
                            .px_2()
                            .py_1()
                            .bg(rgb(0x303641))
                            .child("Ajustar câmera")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.yaw = 0.55;
                                this.pitch = 0.25;
                                this.distance = 12.0;
                                this.pan = Vec3::ZERO;
                                this.state_sequence = this.state_sequence.wrapping_add(1);
                                cx.notify();
                            })),
                    )
                    .child(format!("Cena bedroom · {triangle_count} faces"))
                    .child(hierarchy)
                    .child("Arrastar: orbitar · Shift + arrastar: pan · roda: zoom")
                    .child(format!("Frame completo: {paint_ms:.2} ms"))
                    .child(format!(
                        "Submissão: {:.2} · espera readback: {:.2} · conversão: {:.2} ms",
                        self.submit_ms, self.wait_ms, self.convert_ms
                    ))
                    .child(format!("Faces enviadas à GPU: {triangle_count}")),
            )
    }
}

impl Drop for NativeViewportPoc {
    fn drop(&mut self) {
        let _ = self.worker.try_send(GpuCommand::Shutdown);
    }
}

fn point_in_triangle(point: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let cross = |u: Vec2, v: Vec2| u.x * v.y - u.y * v.x;
    let ab = cross(b - a, point - a);
    let bc = cross(c - b, point - b);
    let ca = cross(a - c, point - c);
    (ab >= 0.0 && bc >= 0.0 && ca >= 0.0) || (ab <= 0.0 && bc <= 0.0 && ca <= 0.0)
}

pub fn run() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1200.0), px(760.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|_| NativeViewportPoc::new()),
        )
        .detach();
        cx.activate(true);
    });
}
