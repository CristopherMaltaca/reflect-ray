# Render Studio

Workspace Rust para um MVP de renderização arquitetural com wgpu e interface GPUI.

## Divisão dos módulos

- `crates/01-core`: contratos compartilhados de cena e protocolo, sem dependências de GPU ou GPUI.
- `crates/02-engine`: path tracer wgpu e shaders.
- `crates/03-neural`: denoiser bilateral atual e refinamento por serviço de imagem.
- `crates/04-bridges`: integração nativa com SketchUp.
- `crates/05-runtime`: processo worker de renderização.
- `crates/06-ui`: aplicação GPUI e controles do MVP.

## MVP migrado

O path tracer, cena Cornell e de quarto, denoiser, refinamento opcional e interface continuam disponíveis. A aplicação aceita `--generate-scene`, `--generate-bedroom` e `--render`. O comando de renderização salva `render.png`.

```sh
cargo check --workspace
cargo run -p studio-app -- --generate-bedroom
cargo run -p studio-app -- --render
cargo run -p studio-app
```

A interface carrega `bedroom_scene.json` se existir; caso contrário inicia com a Cornell Box. Configure `CLOUDFLARE_ACCOUNT_ID` e `CLOUDFLARE_API_TOKEN` para refinamento via Cloudflare Workers AI, ou `ARCHVIZ_REFINE_URL` para endpoint compatível.
