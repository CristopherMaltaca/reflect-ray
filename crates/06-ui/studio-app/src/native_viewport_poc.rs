//! Experimento GPUI isolado para avaliar navegação de uma cena 3D.
use glam::{Mat4, Vec2, Vec3, Vec4};
use gpui::{
    div, img, prelude::*, px, rgb, size, App, Bounds, Context, ImageFrame, ImageSource,
    MouseDownEvent, MouseMoveEvent, Render, RenderImage, Window, WindowBounds, WindowOptions,
};
use scene_graph::Scene;
use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Instant,
};

struct NativeViewportPoc {
    scene: Scene,
    yaw: f32,
    pitch: f32,
    distance: f32,
    pan: Vec3,
    dragging: bool,
    panning: bool,
    last_mouse: Vec2,
    selected: Option<usize>,
    paint_nanos: Arc<AtomicU64>,
    projected_triangles: Arc<AtomicU64>,
}

impl NativeViewportPoc {
    fn new() -> Self {
        Self {
            scene: Scene::bedroom(),
            yaw: 0.55,
            pitch: 0.25,
            distance: 12.0,
            pan: Vec3::ZERO,
            dragging: false,
            panning: false,
            last_mouse: Vec2::ZERO,
            selected: None,
            paint_nanos: Arc::new(AtomicU64::new(0)),
            projected_triangles: Arc::new(AtomicU64::new(0)),
        }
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        const WIDTH: u32 = 720;
        const HEIGHT: u32 = 500;
        let started = Instant::now();
        let vp = self.view_projection(WIDTH as f32 / HEIGHT as f32);
        let mut pixels = [0x18, 0x16, 0x11, 255].repeat((WIDTH * HEIGHT) as usize);
        let mut projected = 0u64;
        for (index, triangle) in self.scene.triangles.iter().enumerate() {
            let points = triangle.vertices.map(|vertex| {
                let clip = vp * Vec4::new(vertex[0], vertex[1], vertex[2], 1.0);
                if clip.w <= 0.0 {
                    return None;
                }
                let ndc = clip.truncate() / clip.w;
                if !ndc.is_finite() || ndc.z < 0.0 || ndc.z > 1.0 {
                    return None;
                }
                Some(Vec2::new(
                    (ndc.x + 1.0) * 0.5 * WIDTH as f32,
                    (1.0 - ndc.y) * 0.5 * HEIGHT as f32,
                ))
            });
            if points.iter().any(Option::is_none) {
                continue;
            }
            projected += 1;
            let points = points.map(Option::unwrap);
            let color = if self.selected == Some(index) {
                [87, 200, 255, 255]
            } else {
                [184, 163, 141, 255]
            };
            for edge in 0..3 {
                draw_line(
                    &mut pixels,
                    WIDTH,
                    HEIGHT,
                    points[edge],
                    points[(edge + 1) % 3],
                    color,
                );
            }
        }
        self.paint_nanos
            .store(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        self.projected_triangles.store(projected, Ordering::Relaxed);
        let frame = ImageFrame::from_bgra(WIDTH, HEIGHT, pixels, std::time::Duration::ZERO).ok();
        let image = frame.map(|frame| std::sync::Arc::new(RenderImage::from_frames([frame])));
        let viewport = div()
            .id("native-viewport")
            .flex_1()
            .h_full()
            .bg(rgb(0x111820))
            .child(image.map_or_else(
                || div().size_full().child("Não foi possível criar o frame"),
                |image| {
                    div()
                        .size_full()
                        .child(img(ImageSource::Render(image)).size_full())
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
                cx.notify();
            }));
        let triangle_count = self.scene.triangles.len();
        let paint_ms = self.paint_nanos.load(Ordering::Relaxed) as f64 / 1_000_000.0;
        let projected = self.projected_triangles.load(Ordering::Relaxed);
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
                    .child(
                        div()
                            .h_10()
                            .px_3()
                            .items_center()
                            .child("Viewport nativo GPUI · cena bedroom · wireframe CPU"),
                    )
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
                                cx.notify();
                            })),
                    )
                    .child(format!("Cena bedroom · {triangle_count} faces"))
                    .child(hierarchy)
                    .child("Arrastar: orbitar · Shift + arrastar: pan · roda: zoom")
                    .child(format!("Paint anterior: {paint_ms:.2} ms"))
                    .child(format!("Faces projetadas: {projected}")),
            )
    }
}

fn draw_line(pixels: &mut [u8], width: u32, height: u32, from: Vec2, to: Vec2, color: [u8; 4]) {
    let steps = (to - from).length().ceil().max(1.0) as u32;
    for step in 0..=steps {
        let point = from.lerp(to, step as f32 / steps as f32);
        let x = point.x.round() as i32;
        let y = point.y.round() as i32;
        if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
            continue;
        }
        let offset = ((y as u32 * width + x as u32) * 4) as usize;
        pixels[offset..offset + 4].copy_from_slice(&color);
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
