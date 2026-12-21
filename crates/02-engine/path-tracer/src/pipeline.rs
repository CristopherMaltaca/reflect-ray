use protocol::Aovs;
use scene_graph::Scene;
use anyhow::{anyhow, Result};
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Primitive {
    a: [f32; 4],
    b: [f32; 4],
    c: [f32; 4],
    color: [f32; 4],
}

fn vec4(v: [f32; 3], w: f32) -> [f32; 4] {
    [v[0], v[1], v[2], w]
}

/// Blocking GPU work. Call only from a worker thread.
pub fn render(scene: &Scene, width: u32, height: u32, spp: u32) -> Result<Aovs> {
    scene.validate()?;
    anyhow::ensure!(
        width > 0 && height > 0 && (1..=32).contains(&spp),
        "Dimensões ou spp inválidos"
    );
    let bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|n| n.checked_mul(16))
        .ok_or_else(|| anyhow!("Dimensões excessivas"))?;
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
    }))
    .ok_or_else(|| anyhow!("GPU compatível com wgpu não encontrada"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("path tracer"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
        },
        None,
    ))?;
    let limits = device.limits();
    anyhow::ensure!(
        bytes <= u64::from(limits.max_storage_buffer_binding_size)
            && width.div_ceil(8) <= limits.max_compute_workgroups_per_dimension
            && height.div_ceil(8) <= limits.max_compute_workgroups_per_dimension,
        "Resolução excede os limites da GPU"
    );
    let primitive_count = scene.triangles.len().saturating_add(scene.spheres.len());
    anyhow::ensure!(
        primitive_count
            <= limits.max_storage_buffer_binding_size as usize / std::mem::size_of::<Primitive>(),
        "Geometria excede o limite do buffer GPU"
    );
    let mut primitives = Vec::new();
    for t in &scene.triangles {
        let m = &scene.materials[t.material];
        primitives.push(Primitive {
            a: vec4(t.vertices[0], 0.),
            b: vec4(t.vertices[1], 0.),
            c: vec4(t.vertices[2], 0.),
            color: vec4(m.color, m.kind as f32),
        });
    }
    for s in &scene.spheres {
        let m = &scene.materials[s.material];
        primitives.push(Primitive {
            a: vec4(s.center, s.radius),
            b: [0.; 4],
            c: [0.; 4],
            color: vec4(m.color, m.kind as f32),
        });
    }
    let count = primitives.len();
    if count == 0 {
        return Err(anyhow!("Cena vazia"));
    }
    let cam = &scene.camera;
    let params: [[f32; 4]; 5] = [
        vec4(cam.eye, cam.fov.to_radians().tan()),
        vec4(cam.target, 0.),
        vec4(cam.up, 0.),
        vec4(scene.sun, 0.),
        [width as f32, height as f32, spp as f32, count as f32],
    ];
    // fov stores the tangent of the half angle
    let mut params = params;
    params[0][3] = (cam.fov.to_radians() * 0.5).tan();
    let input = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("geometry"),
        contents: bytemuck::cast_slice(&primitives),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("camera"),
        contents: bytemuck::cast_slice(&params),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let output = || {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("AOV"),
            size: bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        })
    };
    let beauty = output();
    let albedo = output();
    let normal = output();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("path tracer"),
        source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/raygen.wgsl").into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("path tracer"),
        layout: None,
        module: &shader,
        entry_point: "main",
    });
    let layout = pipeline.get_bind_group_layout(0);
    let buffers = [&uniform, &input, &beauty, &albedo, &normal];
    let entries: Vec<_> = buffers
        .iter()
        .enumerate()
        .map(|(i, b)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: b.as_entire_binding(),
        })
        .collect();
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &entries,
    });
    let staging: Vec<_> = (0..3)
        .map(|_| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        })
        .collect();
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: None,
            timestamp_writes: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
    }
    for (src, dst) in [&beauty, &albedo, &normal].iter().zip(&staging) {
        encoder.copy_buffer_to_buffer(src, 0, dst, 0, bytes);
    }
    queue.submit(Some(encoder.finish()));
    let read = |buffer: &wgpu::Buffer| -> Result<Vec<[f32; 4]>> {
        let slice = buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::Maintain::Wait);
        rx.recv()??;
        let data = slice.get_mapped_range();
        let result = bytemuck::cast_slice(&data).to_vec();
        drop(data);
        buffer.unmap();
        Ok(result)
    };
    Ok(Aovs {
        width,
        height,
        beauty: read(&staging[0])?,
        albedo: read(&staging[1])?,
        normal: read(&staging[2])?,
    })
}


