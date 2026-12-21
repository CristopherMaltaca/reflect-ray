# ArchViz Hybrid

MVP desktop em Rust com GPUI e path tracing headless em wgpu. A interface mantém as imagens HDR e filtrada em memória para alternância imediata. O filtro atual é bilateral guiado por normal e albedo, sem modelo neural.

## Estrutura

```
Cargo.toml
Cargo.lock
sketchup_exporter.rb
src/
  main.rs        entrada e geração de cena
  lib.rs         módulos do motor e testes
  scene.rs       esquema JSON e Cornell Box
  renderer.rs    dispositivo GPU e leitura dos AOVs
  shader.wgsl    interseções e iluminação
  denoiser.rs    trait, filtro e conversão para PNG
  refine.rs      adaptador HTTP opcional
  ui.rs          entidade GPUI e controles
```

## Pré-requisitos

Rust stable recente e driver GPU com suporte a compute (D3D12, Vulkan ou Metal). GPUI é fixado por revisão Git no Cargo.toml e requer Git e acesso à rede no primeiro build.

- Windows: Visual Studio 2022 Build Tools com desenvolvimento para desktop C++, MSVC e Windows SDK com `fxc.exe`. Use o Developer PowerShell. Se necessário, informe o caminho do compilador via `GPUI_FXC_PATH`.
- Linux: compilador C/C++, pkg-config, bibliotecas de desenvolvimento Vulkan, X11, Wayland, xkbcommon, fontconfig e freetype. Em Debian/Ubuntu, instale `build-essential pkg-config libvulkan-dev libx11-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libfontconfig1-dev libfreetype6-dev`. A lista pode variar por distribuição.
- macOS: Xcode Command Line Tools e GPU Metal. Instale com `xcode-select --install`.

## Executar

```sh
cargo check --locked
cargo test --locked
cargo run --release --locked
```

A cena Cornell já está disponível ao iniciar. Clique em Renderizar. Carregar Cena abre o seletor de arquivos. Use o botão Cornell Box para restaurar a cena de teste. Exportar salva a imagem exibida em `render.png`.

Para testar o motor sem compilar GPUI

```sh
cargo test --no-default-features --locked
cargo run --release --no-default-features --locked -- --render
```

O comando headless usa `scene.json` se existir e grava `render.png`.

Para gerar a cena de teste em JSON sem abrir a interface

```sh
cargo run --release --locked -- --generate-scene
```

No Console Ruby do SketchUp, execute `load 'D:/arquitetura/sketchup_exporter.rb'` e selecione o destino `scene.json`. Abra-o no aplicativo. O exportador percorre grupos e componentes e converte polegadas para metros e Z para Y. Nomes de materiais contendo vidro ou glass indicam vidro. Metal, mirror ou espelho indicam espelho. Os demais são difusos. Texturas, transparência, câmera ortográfica, cortes e materiais avançados ficam fora do MVP. No JSON, `kind` aceita 0 (difuso), 1 (espelho) e 2 (vidro).

## Refinamento opcional

Defina `ARCHVIZ_REFINE_URL` antes de iniciar. O botão Refinar com IA envia um POST JSON com `image` contendo PNG em base64. O endpoint deve responder JSON no mesmo formato. Um adaptador específico é necessário para APIs com outro contrato, incluindo autenticação. Nenhuma imagem é enviada sem clicar no botão.

## Limitações

O renderizador percorre todas as primitivas a cada raio, sem BVH. Destina-se a cenas pequenas. O céu é uma iluminação ambiente simplificada e os materiais usam modelos ideais. Os AOVs de guia usam a primeira amostra de cada pixel. A interface usa resolução fixa de 640 × 400 e 32 spp. O tempo exibido inclui inicialização da GPU e leitura dos buffers, excluindo o filtro. A trait permite integrar OIDN ou ONNX futuramente.
