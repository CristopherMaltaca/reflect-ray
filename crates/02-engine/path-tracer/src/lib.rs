mod pipeline;
pub use pipeline::render;

#[cfg(test)]
mod tests {
    #[test]
    fn existing_path_tracer_shader_parses() {
        let shader = include_str!("../../shaders/raygen.wgsl");
        let module = naga::front::wgsl::parse_str(shader).expect("WGSL inválido");
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("shader inválido");
    }
}
