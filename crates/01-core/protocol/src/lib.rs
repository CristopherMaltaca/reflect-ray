/// Render outputs shared across the worker boundary.
pub struct Aovs {
    pub width: u32,
    pub height: u32,
    pub beauty: Vec<[f32; 4]>,
    pub albedo: Vec<[f32; 4]>,
    pub normal: Vec<[f32; 4]>,
}
