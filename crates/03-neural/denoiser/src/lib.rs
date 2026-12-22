pub use protocol::Aovs;
use rayon::prelude::*;

/// Boundary for image reconstruction implementations. Bilateral is the existing MVP implementation.
pub trait DenoiserBackend: Send + Sync {
    fn denoise(&self, input: &Aovs) -> Vec<[f32; 4]>;
}
pub use DenoiserBackend as Denoiser;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DenoiseError(pub String);

/// Validates AOV shape and returns an owned denoised beauty buffer.
pub trait CheckedDenoiser: Send + Sync {
    fn denoise_checked(&self, input: &Aovs) -> Result<Vec<[f32; 4]>, DenoiseError>;
}

/// Deterministic CPU mock that passes the beauty buffer through unchanged.
#[derive(Clone, Copy, Debug, Default)]
pub struct MockDenoiser;

impl CheckedDenoiser for MockDenoiser {
    fn denoise_checked(&self, input: &Aovs) -> Result<Vec<[f32; 4]>, DenoiseError> {
        let count = (input.width as usize)
            .checked_mul(input.height as usize)
            .ok_or_else(|| DenoiseError("dimensões excedem o espaço de endereçamento".into()))?;
        if count == 0
            || input.beauty.len() != count
            || input.albedo.len() != count
            || input.normal.len() != count
        {
            return Err(DenoiseError(
                "dimensões e comprimentos dos AOVs incompatíveis".into(),
            ));
        }
        if input.beauty.iter().flatten().any(|v| !v.is_finite()) {
            return Err(DenoiseError("Beauty contém valor não finito".into()));
        }
        Ok(input.beauty.clone())
    }
}

impl DenoiserBackend for MockDenoiser {
    fn denoise(&self, input: &Aovs) -> Vec<[f32; 4]> {
        self.denoise_checked(input).unwrap_or_default()
    }
}

pub struct Bilateral;
impl DenoiserBackend for Bilateral {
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

#[cfg(test)]
mod tests {
    use super::*;
    fn aovs() -> Aovs {
        Aovs {
            width: 2,
            height: 1,
            beauty: vec![[0.2, 0.3, 0.4, 1.0]; 2],
            albedo: vec![[0.5; 4]; 2],
            normal: vec![[0.0, 0.0, 1.0, 1.0]; 2],
        }
    }
    #[test]
    fn passthrough_is_deterministic_and_preserves_size() {
        let a = aovs();
        let d = MockDenoiser;
        assert_eq!(
            d.denoise_checked(&a).unwrap(),
            d.denoise_checked(&a).unwrap()
        );
        assert_eq!(d.denoise(&a).len(), 2);
    }
    #[test]
    fn rejects_bad_lengths_and_non_finite_beauty() {
        let mut a = aovs();
        a.albedo.pop();
        assert!(MockDenoiser.denoise_checked(&a).is_err());
        let mut a = aovs();
        a.beauty[0][0] = f32::NAN;
        assert!(MockDenoiser.denoise_checked(&a).is_err());
    }
}
