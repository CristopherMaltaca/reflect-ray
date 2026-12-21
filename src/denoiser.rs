use rayon::prelude::*;

pub struct Aovs {
    pub width: u32,
    pub height: u32,
    pub beauty: Vec<[f32; 4]>,
    pub albedo: Vec<[f32; 4]>,
    pub normal: Vec<[f32; 4]>,
}
/// Implement this interface for OIDN or an ONNX model.
pub trait Denoiser: Send + Sync {
    fn denoise(&self, input: &Aovs) -> Vec<[f32; 4]>;
}
pub struct Bilateral;
impl Denoiser for Bilateral {
    fn denoise(&self, input: &Aovs) -> Vec<[f32; 4]> {
        let w = input.width as usize;
        let h = input.height as usize;
        (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % w) as i32, (i / w) as i32);
                let mut sum = [0.; 3];
                let mut total = 0.;
                for dy in -2i32..=2 {
                    for dx in -2i32..=2 {
                        let (xx, yy) = (x + dx, y + dy);
                        if xx < 0 || yy < 0 || xx >= w as i32 || yy >= h as i32 {
                            continue;
                        }
                        let j = yy as usize * w + xx as usize;
                        let mut nd = 0.;
                        let mut ad = 0.;
                        for k in 0..3 {
                            nd += (input.normal[i][k] - input.normal[j][k]).powi(2);
                            ad += (input.albedo[i][k] - input.albedo[j][k]).powi(2);
                        }
                        let weight = (-(dx * dx + dy * dy) as f32 / 4. - nd * 16. - ad * 12.).exp();
                        for k in 0..3 {
                            sum[k] += input.beauty[j][k] * weight;
                        }
                        total += weight;
                    }
                }
                [sum[0] / total, sum[1] / total, sum[2] / total, 1.]
            })
            .collect()
    }
}
pub fn display_image(hdr: &[[f32; 4]], w: u32, h: u32, exposure: f32) -> image::RgbaImage {
    let mut out = image::RgbaImage::new(w, h);
    for (p, c) in out.pixels_mut().zip(hdr) {
        for k in 0..3 {
            let v = (c[k] * 2f32.powf(exposure)).max(0.);
            p[k] = ((v / (1. + v)).powf(1. / 2.2) * 255. + 0.5) as u8;
        }
        p[3] = 255;
    }
    out
}
