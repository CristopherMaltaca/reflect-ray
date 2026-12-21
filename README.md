# Reflect-Ray

Workspace Rust para preparar um renderizador arquitetural local-first com interface GPUI, engine wgpu e backends de reconstrução de imagem. A organização e os contratos estão descritos em [`docs/architecture`](docs/architecture/overview.md).

## Estrutura

- `crates/01-core`: cena e contratos serializáveis independentes de plataforma.
- `crates/02-engine`: renderer wgpu existente; BVH e contexto GPU especializado adiados.
- `crates/03-neural`: filtro bilateral MVP, refinador HTTP legado e interfaces futuras.
- `crates/04-bridges`: fronteira de importação SketchUp.
- `crates/05-runtime`: daemon CLI e backend mock.
- `crates/06-ui`: GPUI com cliente mock que funciona sem GPU.
- `plugins/sketchup`, `assets`, `tests`, `docs/architecture`: integração existente e material de preparação.

## Comandos MVP

```sh
cargo run -p render-daemon -- --generate-scene
cargo run -p render-daemon -- --generate-bedroom
cargo run -p render-daemon -- --render
cargo run -p studio-app
```

O daemon carrega `bedroom_scene.json` se existir, senão tenta `scene.json` e por fim usa Cornell Box. O app GPUI ativo demonstra o fluxo de eventos pelo mock; o viewport MVP anterior foi preservado em `crates/06-ui/studio-app/src/views/mvp_viewport.rs` enquanto se separa a apresentação da integração com worker.

## Validação

```sh
cargo fmt --check
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets
```
