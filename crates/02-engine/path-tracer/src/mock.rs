use crate::{control::cancelled_error, CancellationToken, EngineProgress, RendererBackend};
use glam::Vec3;
use protocol::{Aovs, RenderError, RenderErrorCode, RenderRequest};
use scene_graph::{Scene, Triangle};

/// Maximum image size for the CPU scene renderer, measured in pixels.
/// Three RGBA32F buffers use 48 bytes per pixel, so this caps storage at 48 MiB.
pub const MAX_MOCK_PIXELS: usize = 1_048_576;

/// Deterministic CPU renderer for the MVP scene format.
///
/// It traces camera rays against scene triangles and spheres, records first-hit
/// Albedo and signed Normals, and shades diffuse, mirror, and glass materials.
/// Beauty sampling is deterministic for identical scene/settings/seed values.
/// The returned `Aovs` owns its pixel vectors. No GPU resources or scene copies
/// are created.
///
/// # Example
///
/// ```
/// use path_tracer::{MockRenderer, RendererBackend};
/// use protocol::{RenderId, RenderRequest, RenderSettings};
/// use scene_graph::{contracts::{CameraId, SceneId}, Scene};
///
/// let scene = Scene::cornell();
/// let request = RenderRequest {
///     render_id: RenderId("example".into()),
///     scene_id: SceneId("cornell".into()),
///     camera_id: CameraId("main".into()),
///     settings: RenderSettings { width: 2, height: 2, samples_per_pixel: 1, seed: 0,
///         max_bounces: 1, denoise: false, upscale: false },
/// };
/// let aovs = MockRenderer.render(&scene, &request).unwrap();
/// assert_eq!(aovs.beauty.len(), 4);
/// ```
#[derive(Clone, Copy, Debug, Default)]
pub struct MockRenderer;

/// Typed outcome for controlled rendering, distinguishing cooperative cancellation
/// from an operational renderer error without inspecting error text or token state.
#[derive(Debug)]
pub enum ControlledRenderError {
    Cancelled,
    Failed(RenderError),
}

#[derive(Clone, Copy)]
struct Ray {
    origin: Vec3,
    direction: Vec3,
}

#[derive(Clone, Copy)]
struct Hit {
    distance: f32,
    position: Vec3,
    normal: Vec3,
    material: usize,
}

#[derive(Clone, Copy)]
struct TraceSample {
    seed: u64,
    x: u32,
    y: u32,
    index: u32,
}

fn random01(seed: u64, x: u32, y: u32, sample: u32, bounce: u32, dimension: u32) -> f32 {
    let mut value = (seed as u32)
        ^ ((seed >> 32) as u32).rotate_left(13)
        ^ x.wrapping_mul(0x9E37_79B9)
        ^ y.wrapping_mul(0x85EB_CA6B)
        ^ sample.wrapping_mul(0xC2B2_AE35)
        ^ bounce.wrapping_mul(0x27D4_EB2F)
        ^ dimension.wrapping_mul(0x1656_67B1);
    value ^= value >> 16;
    value = value.wrapping_mul(0x7FEB_352D);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846C_A68B);
    value ^= value >> 16;
    (value as f32) / (u32::MAX as f32)
}

fn intersect_triangle(ray: Ray, triangle: &Triangle) -> Option<(f32, Vec3)> {
    let a = Vec3::from(triangle.vertices[0]);
    let b = Vec3::from(triangle.vertices[1]);
    let c = Vec3::from(triangle.vertices[2]);
    let edge1 = b - a;
    let edge2 = c - a;
    let p = ray.direction.cross(edge2);
    let determinant = edge1.dot(p);
    if determinant.abs() < 1e-7 {
        return None;
    }
    let inverse = determinant.recip();
    let from_a = ray.origin - a;
    let u = from_a.dot(p) * inverse;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = from_a.cross(edge1);
    let v = ray.direction.dot(q) * inverse;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let distance = edge2.dot(q) * inverse;
    if distance <= 1e-4 {
        return None;
    }
    let mut normal = edge1.cross(edge2).normalize();
    if normal.dot(ray.direction) > 0.0 {
        normal = -normal;
    }
    Some((distance, normal))
}

fn intersect(scene: &Scene, ray: Ray) -> Option<Hit> {
    let mut closest: Option<Hit> = None;
    for triangle in &scene.triangles {
        if let Some((distance, normal)) = intersect_triangle(ray, triangle) {
            if closest.is_none_or(|hit| distance < hit.distance) {
                closest = Some(Hit {
                    distance,
                    position: ray.origin + ray.direction * distance,
                    normal,
                    material: triangle.material,
                });
            }
        }
    }
    for sphere in &scene.spheres {
        let center = Vec3::from(sphere.center);
        let from_center = ray.origin - center;
        let half_b = from_center.dot(ray.direction);
        let discriminant =
            half_b * half_b - (from_center.length_squared() - sphere.radius * sphere.radius);
        if discriminant < 0.0 {
            continue;
        }
        let root = discriminant.sqrt();
        let mut distance = -half_b - root;
        if distance <= 1e-4 {
            distance = -half_b + root;
        }
        if distance <= 1e-4 || closest.is_some_and(|hit| distance >= hit.distance) {
            continue;
        }
        let position = ray.origin + ray.direction * distance;
        let mut normal = (position - center).normalize();
        if normal.dot(ray.direction) > 0.0 {
            normal = -normal;
        }
        closest = Some(Hit {
            distance,
            position,
            normal,
            material: sphere.material,
        });
    }
    closest
}

fn sky(direction: Vec3, sun: Vec3) -> Vec3 {
    let t = (0.5 * (direction.y + 1.0)).clamp(0.0, 1.0);
    let horizon = Vec3::new(0.38, 0.48, 0.62);
    let zenith = Vec3::new(0.12, 0.24, 0.42);
    let sun_glow = direction.dot(sun).max(0.0).powf(96.0) * 2.5;
    horizon.lerp(zenith, t) + Vec3::new(1.0, 0.78, 0.52) * sun_glow
}

fn reflect(direction: Vec3, normal: Vec3) -> Vec3 {
    direction - 2.0 * direction.dot(normal) * normal
}

fn cosine_direction(normal: Vec3, seed: u64, x: u32, y: u32, sample: u32, bounce: u32) -> Vec3 {
    let u1 = random01(seed, x, y, sample, bounce, 0);
    let u2 = random01(seed, x, y, sample, bounce, 1);
    let radius = u1.sqrt();
    let angle = std::f32::consts::TAU * u2;
    let local = Vec3::new(
        radius * angle.cos(),
        radius * angle.sin(),
        (1.0 - u1).sqrt(),
    );
    let helper = if normal.z.abs() < 0.999 {
        Vec3::Z
    } else {
        Vec3::X
    };
    let tangent = helper.cross(normal).normalize();
    let bitangent = normal.cross(tangent);
    (tangent * local.x + bitangent * local.y + normal * local.z).normalize()
}

fn trace(
    scene: &Scene,
    mut ray: Ray,
    max_bounces: u32,
    sun: Vec3,
    sample: TraceSample,
) -> (Vec3, Option<(Vec3, Vec3)>) {
    let mut radiance = Vec3::ZERO;
    let mut throughput = Vec3::ONE;
    let mut first_hit = None;
    for bounce in 0..max_bounces.min(4) {
        let Some(hit) = intersect(scene, ray) else {
            radiance += throughput * sky(ray.direction, sun);
            break;
        };
        let material = &scene.materials[hit.material];
        let albedo = Vec3::from_array(material.color);
        if first_hit.is_none() {
            first_hit = Some((albedo, hit.normal));
        }
        match material.kind {
            0 => {
                let shadow_ray = Ray {
                    origin: hit.position + hit.normal * 1e-3,
                    direction: sun,
                };
                let visible = if intersect(scene, shadow_ray).is_some() {
                    0.08
                } else {
                    1.0
                };
                let ambient = 0.12 + 0.16 * hit.normal.y.max(0.0);
                let direct = visible * (0.18 + 0.72 * hit.normal.dot(sun).max(0.0));
                radiance += throughput * albedo * (ambient + direct);
                if bounce + 1 >= max_bounces.min(4) {
                    break;
                }
                throughput *= albedo;
                ray = Ray {
                    origin: hit.position + hit.normal * 1e-3,
                    direction: cosine_direction(
                        hit.normal,
                        sample.seed,
                        sample.x,
                        sample.y,
                        sample.index,
                        bounce,
                    ),
                };
            }
            1 => {
                throughput *= albedo;
                let direction = reflect(ray.direction, hit.normal).normalize();
                if bounce + 1 >= max_bounces.min(4) {
                    radiance += throughput * sky(direction, sun);
                    break;
                }
                ray = Ray {
                    origin: hit.position + hit.normal * 1e-3,
                    direction,
                };
            }
            2 => {
                let cosine = -ray.direction.dot(hit.normal).clamp(-1.0, 1.0);
                let eta = 1.0 / 1.5;
                let k = 1.0 - eta * eta * (1.0 - cosine * cosine);
                let direction = if k < 0.0 {
                    reflect(ray.direction, hit.normal)
                } else {
                    ray.direction * eta + hit.normal * (eta * cosine - k.sqrt())
                };
                throughput *= albedo;
                if bounce + 1 >= max_bounces.min(4) {
                    radiance += throughput * sky(direction.normalize(), sun);
                    break;
                }
                ray = Ray {
                    origin: hit.position + direction.normalize() * 1e-3,
                    direction: direction.normalize(),
                };
            }
            _ => unreachable!("scene validation restricts material kinds"),
        }
        if bounce >= 2 {
            let survival = throughput.max_element().clamp(0.1, 0.9);
            if random01(sample.seed, sample.x, sample.y, sample.index, bounce, 2) > survival {
                break;
            }
            throughput /= survival;
        }
    }
    (radiance, first_hit)
}

impl RendererBackend for MockRenderer {
    fn render(&mut self, scene: &Scene, request: &RenderRequest) -> Result<Aovs, RenderError> {
        self.render_controlled(scene, request, &CancellationToken::new(), &mut |_| {})
    }

    fn render_controlled(
        &mut self,
        scene: &Scene,
        request: &RenderRequest,
        token: &CancellationToken,
        progress: &mut dyn FnMut(EngineProgress),
    ) -> Result<Aovs, RenderError> {
        self.render_controlled_typed(scene, request, token, progress)
            .map_err(|error| match error {
                ControlledRenderError::Cancelled => cancelled_error(),
                ControlledRenderError::Failed(error) => error,
            })
    }
}

impl MockRenderer {
    /// Controlled form with an unambiguous cancellation result for runtime adapters.
    pub fn render_controlled_typed(
        &mut self,
        scene: &Scene,
        request: &RenderRequest,
        token: &CancellationToken,
        progress: &mut dyn FnMut(EngineProgress),
    ) -> Result<Aovs, ControlledRenderError> {
        if token.is_cancelled() {
            return Err(ControlledRenderError::Cancelled);
        }
        scene.validate().map_err(|error| {
            ControlledRenderError::Failed(RenderError {
                code: RenderErrorCode::InvalidScene,
                message: error.to_string(),
            })
        })?;
        request
            .settings
            .validate()
            .map_err(ControlledRenderError::Failed)?;
        let pixels = (request.settings.width as usize)
            .checked_mul(request.settings.height as usize)
            .ok_or_else(|| {
                ControlledRenderError::Failed(RenderError {
                    code: RenderErrorCode::InvalidSettings,
                    message: "Dimensões excedem o espaço de endereçamento".into(),
                })
            })?;
        if pixels > MAX_MOCK_PIXELS {
            return Err(ControlledRenderError::Failed(RenderError {
                code: RenderErrorCode::InvalidSettings,
                message: format!("Mock limita imagens a {MAX_MOCK_PIXELS} pixels"),
            }));
        }
        if token.is_cancelled() {
            return Err(ControlledRenderError::Cancelled);
        }

        let mut beauty = Vec::with_capacity(pixels);
        let mut albedo = Vec::with_capacity(pixels);
        let mut normal = Vec::with_capacity(pixels);
        let camera_eye = Vec3::from(scene.camera.eye);
        let forward = (Vec3::from(scene.camera.target) - camera_eye).normalize();
        let right = forward.cross(Vec3::from(scene.camera.up)).normalize();
        let up = right.cross(forward).normalize();
        let sun = Vec3::from(scene.sun).normalize();
        let aspect = request.settings.width as f32 / request.settings.height as f32;
        let half_fov = (scene.camera.fov.to_radians() * 0.5).tan();
        let sample_count = request.settings.samples_per_pixel;
        for y in 0..request.settings.height {
            if token.is_cancelled() {
                return Err(ControlledRenderError::Cancelled);
            }
            for x in 0..request.settings.width {
                let mut accumulated = Vec3::ZERO;
                let mut first_albedo = Vec3::ZERO;
                let mut first_normal = Vec3::ZERO;
                for sample in 0..sample_count {
                    let jitter_x = random01(request.settings.seed, x, y, sample, 0, 3);
                    let jitter_y = random01(request.settings.seed, x, y, sample, 0, 4);
                    let screen_x = (2.0 * (x as f32 + jitter_x) / request.settings.width as f32
                        - 1.0)
                        * aspect
                        * half_fov;
                    let screen_y = (1.0
                        - 2.0 * (y as f32 + jitter_y) / request.settings.height as f32)
                        * half_fov;
                    let direction = (forward + right * screen_x + up * screen_y).normalize();
                    let (radiance, first_hit) = trace(
                        scene,
                        Ray {
                            origin: camera_eye,
                            direction,
                        },
                        request.settings.max_bounces,
                        sun,
                        TraceSample {
                            seed: request.settings.seed,
                            x,
                            y,
                            index: sample,
                        },
                    );
                    accumulated += radiance;
                    if sample == 0 {
                        if let Some((hit_albedo, hit_normal)) = first_hit {
                            first_albedo = hit_albedo;
                            first_normal = hit_normal;
                        }
                    }
                }
                let beauty_sample = accumulated / sample_count as f32;
                beauty.push([
                    beauty_sample.x.max(0.0),
                    beauty_sample.y.max(0.0),
                    beauty_sample.z.max(0.0),
                    1.0,
                ]);
                albedo.push([first_albedo.x, first_albedo.y, first_albedo.z, 1.0]);
                normal.push([first_normal.x, first_normal.y, first_normal.z, 1.0]);
            }
            progress(EngineProgress::new(
                request.render_id.clone(),
                u64::from(y + 1),
                u64::from(request.settings.height),
            ));
        }
        Ok(Aovs {
            width: request.settings.width,
            height: request.settings.height,
            beauty,
            albedo,
            normal,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{RenderId, RenderSettings};
    use scene_graph::contracts::{CameraId, SceneId};

    fn request(width: u32, height: u32) -> RenderRequest {
        RenderRequest {
            render_id: RenderId("mock-test".into()),
            scene_id: SceneId("scene-test".into()),
            camera_id: CameraId("camera-test".into()),
            settings: RenderSettings {
                width,
                height,
                samples_per_pixel: 1,
                seed: 0,
                max_bounces: 1,
                denoise: false,
                upscale: false,
            },
        }
    }

    fn front_plane() -> Scene {
        let mut scene = Scene::cornell();
        scene.materials = vec![scene_graph::Material {
            color: [0.8, 0.2, 0.1],
            kind: 0,
        }];
        scene.triangles = vec![
            Triangle {
                vertices: [[-5.0, -5.0, 0.0], [5.0, -5.0, 0.0], [5.0, 5.0, 0.0]],
                material: 0,
            },
            Triangle {
                vertices: [[-5.0, -5.0, 0.0], [5.0, 5.0, 0.0], [-5.0, 5.0, 0.0]],
                material: 0,
            },
        ];
        scene.spheres.clear();
        scene.camera.eye = [0.0, 0.0, 2.0];
        scene.camera.target = [0.0, 0.0, 0.0];
        scene.camera.up = [0.0, 1.0, 0.0];
        scene.camera.fov = 45.0;
        scene.sun = [0.0, 0.0, 1.0];
        scene
    }

    #[test]
    fn renders_scene_geometry_into_coherent_aovs() {
        let scene = Scene::cornell();
        let mut backend: Box<dyn RendererBackend> = Box::new(MockRenderer);
        let output = backend.render(&scene, &request(32, 24)).unwrap();
        assert_eq!((output.width, output.height), (32, 24));
        assert_eq!(output.beauty.len(), 32 * 24);
        assert_eq!(output.albedo.len(), output.beauty.len());
        assert_eq!(output.normal.len(), output.beauty.len());
        assert!(output.albedo.iter().any(|pixel| pixel[0] > 0.0));
        assert!(output.albedo.iter().any(|pixel| pixel[0] == 0.0));
        assert!(output
            .albedo
            .iter()
            .filter(|pixel| pixel[0] > 0.0)
            .any(|pixel| pixel[..3] != output.albedo[0][..3]));
        assert!(output
            .beauty
            .iter()
            .flatten()
            .all(|value| value.is_finite()));
        assert!(output.normal.iter().all(|n| {
            let length = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
            length < 1e-6 || (length - 1.0).abs() < 1e-5
        }));
        assert!(output.albedo.iter().all(|a| a[3] == 1.0));
    }

    #[test]
    fn equivalent_requests_are_deterministic() {
        let scene = Scene::cornell();
        let mut a = MockRenderer;
        let mut b = MockRenderer;
        let x = a.render(&scene, &request(4, 3)).unwrap();
        let y = b.render(&scene, &request(4, 3)).unwrap();
        assert_eq!(x.beauty, y.beauty);
        assert_eq!(x.albedo, y.albedo);
        assert_eq!(x.normal, y.normal);
    }

    #[test]
    fn rejects_invalid_and_excessive_dimensions_before_allocation() {
        let scene = Scene::cornell();
        let mut backend = MockRenderer;
        for result in [
            backend.render(&scene, &request(0, 2)),
            backend.render(&scene, &request(2048, 2048)),
            backend.render(&scene, &request(u32::MAX, u32::MAX)),
        ] {
            assert!(matches!(
                result,
                Err(RenderError {
                    code: RenderErrorCode::InvalidSettings,
                    ..
                })
            ));
        }
    }

    #[test]
    fn rejects_invalid_scene() {
        let mut scene = Scene::cornell();
        scene.triangles[0].material = usize::MAX;
        assert!(matches!(
            MockRenderer.render(&scene, &request(1, 1)),
            Err(RenderError {
                code: RenderErrorCode::InvalidScene,
                ..
            })
        ));
    }

    #[test]
    fn controlled_render_reports_progress_and_completes() {
        let req = request(3, 4);
        let id = req.render_id.clone();
        let mut progress = Vec::new();
        let result = MockRenderer
            .render_controlled(
                &Scene::cornell(),
                &req,
                &CancellationToken::new(),
                &mut |p| progress.push(p),
            )
            .unwrap();
        assert_eq!(result.beauty.len(), 12);
        assert_eq!(progress.len(), 4);
        assert!(progress
            .iter()
            .all(|p| p.render_id == id && (0.0..=1.0).contains(&p.fraction)));
        assert!(progress.windows(2).all(|w| w[0].fraction <= w[1].fraction));
    }

    #[test]
    fn controlled_render_cancels_before_and_during_work() {
        let scene = Scene::cornell();
        let token = CancellationToken::new();
        token.cancel();
        assert!(matches!(
            MockRenderer.render_controlled(&scene, &request(2, 3), &token, &mut |_| {}),
            Err(RenderError {
                code: RenderErrorCode::InternalError,
                ..
            })
        ));
        let token = CancellationToken::new();
        let cancel = token.clone();
        let mut count = 0;
        let result = MockRenderer.render_controlled(&scene, &request(2, 5), &token, &mut |_| {
            count += 1;
            if count == 2 {
                cancel.cancel();
            }
        });
        assert!(matches!(
            result,
            Err(RenderError {
                code: RenderErrorCode::InternalError,
                ..
            })
        ));
        assert_eq!(count, 2);
    }

    #[test]
    fn cancellation_tokens_are_independent() {
        let a = CancellationToken::new();
        let b = CancellationToken::new();
        a.cancel();
        assert!(a.is_cancelled());
        assert!(!b.is_cancelled());
    }

    #[test]
    fn supports_minimum_and_non_square_images() {
        let scene = Scene::cornell();
        for (width, height) in [(1, 1), (1, 4), (5, 1), (7, 3)] {
            let result = MockRenderer
                .render(&scene, &request(width, height))
                .unwrap();
            assert_eq!(result.beauty.len(), (width * height) as usize);
            assert_eq!(result.albedo.len(), result.beauty.len());
            assert_eq!(result.normal.len(), result.beauty.len());
        }
    }

    #[test]
    fn albedo_is_scene_material_color_and_beauty_is_lit() {
        let scene = front_plane();
        let output = MockRenderer.render(&scene, &request(8, 6)).unwrap();
        assert!(output
            .albedo
            .iter()
            .all(|pixel| *pixel == [0.8, 0.2, 0.1, 1.0]));
        assert!(output
            .normal
            .iter()
            .all(|pixel| pixel[2] > 0.99 && pixel[3] == 1.0));
        assert!(output
            .beauty
            .iter()
            .all(|pixel| pixel.iter().all(|v| v.is_finite())));
        assert_ne!(output.beauty[0][0], output.albedo[0][0]);
    }

    #[test]
    fn changing_scene_material_changes_rendered_pixels() {
        let mut scene = front_plane();
        let red = MockRenderer.render(&scene, &request(4, 4)).unwrap();
        scene.materials[0].color = [0.1, 0.2, 0.9];
        let blue = MockRenderer.render(&scene, &request(4, 4)).unwrap();
        assert_ne!(red.albedo, blue.albedo);
        assert_ne!(red.beauty, blue.beauty);
    }

    #[test]
    fn moving_camera_changes_visible_scene_geometry() {
        let mut scene = Scene::cornell();
        let first = MockRenderer.render(&scene, &request(8, 6)).unwrap();
        scene.camera.eye = [1.8, 1.55, 5.8];
        scene.camera.target = [0.0, 1.3, -0.2];
        let second = MockRenderer.render(&scene, &request(8, 6)).unwrap();
        assert_ne!(first.albedo, second.albedo);
    }

    #[test]
    fn sphere_intersections_write_first_hit_albedo_and_signed_normal() {
        let mut scene = front_plane();
        scene.triangles.clear();
        scene.spheres = vec![scene_graph::Sphere {
            center: [0.0, 0.0, 0.0],
            radius: 1.0,
            material: 0,
        }];
        let output = MockRenderer.render(&scene, &request(8, 6)).unwrap();
        let center = (3 * 8 + 4) as usize;
        assert_eq!(output.albedo[center], [0.8, 0.2, 0.1, 1.0]);
        assert!(output.normal[center][2] > 0.8);
        let length_squared = output.normal[center][..3]
            .iter()
            .map(|value| value * value)
            .sum::<f32>();
        assert!((length_squared - 1.0).abs() < 1e-5);
    }
}
