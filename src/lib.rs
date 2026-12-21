pub mod denoiser;
pub mod renderer;
pub mod scene;

#[cfg(test)]
mod tests {
    #[test]
    fn shader_validates() {
        let module =
            naga::front::wgsl::parse_str(include_str!("shader.wgsl")).expect("WGSL inválido");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("Shader inválido");
    }

    #[test]
    fn cornell_is_valid() {
        assert!(crate::scene::Scene::cornell().validate().is_ok());
    }
}
