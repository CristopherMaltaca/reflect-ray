# P3 — viewport nativo com GPU e integração de cena

## Objetivo e estado

Investigar uma viewport interativa acelerada por GPU e integrada à experiência GPUI, mantendo o render final no `render-daemon`. Esta fase não converte a PoC em implementação definitiva, não usa WebView/Babylon e não altera contratos compartilhados.

A referência é a cena `Scene::bedroom()` (644 triângulos, 9 materiais) e frame 720×500 da PoC P2. O P2 projeta e rasteriza os segmentos na CPU e apresenta bytes pelo `ImageFrame`. P3 deve usar essa mesma cena e entrada para comparar os caminhos. O renderer final e sua IPC permanecem independentes.

## Evidência de integração GPUI/GPU

O Studio fixa GPUI no revision `a923622`; esse workspace usa wgpu `31.0.1`. O renderer Reflect-Ray usa wgpu `0.19`. GPUI contém a implementação interna `gpui_renderer_wgpu` e um contexto próprio, mas o app não tem API pública para obter o contexto criado pelo compositor ou inserir um pass customizado. Tipos de `Device`, `Queue` e `Texture` de versões diferentes não podem ser passados diretamente entre essas crates.

O handle público de `Window::window_handle()` identifica uma janela GPUI (`AnyWindowHandle`), não o raw window handle requerido por `wgpu::Instance::create_surface`. `PlatformWindow` dispõe dos handles de plataforma internamente, mas eles não são expostos ao app como ponto de extensão público. O elemento GPUI `surface` deste revision aceita `CVPixelBuffer` apenas em macOS/iOS. `NativeView` só funciona em macOS e exige API nativa insegura. Esses elementos não são uma solução portátil para o Windows.

## Arquitetura recomendada para este estudo

Usar um renderer de viewport isolado com wgpu `0.19`, `Instance`/adapter/`Device`/`Queue` próprios e persistentes, buffers de geometria residentes e target offscreen. Cena e estado de câmera/tamanho chegam como dados CPU-own. O resultado volta como bytes validados para `ImageFrame`/GPUI. O daemon preserva seu device independente e produz o render final. A apresentação inclui readback GPU→CPU e upload CPU→compositor, portanto não é zero-copy. É o caminho cross-platform que pode ser provado sem internals GPUI ou compartilhamento de GPU presumido.

```mermaid
flowchart LR
  SG[SceneGraph ou snapshot legado validado] -->|dados CPU imutáveis + revisão| VC[ViewportController: câmera, seleção, tamanho]
  VC -->|estado coalescido| VR[ViewportRenderer: dono wgpu 0.19]
  VR -->|geometria residente| GPU[Device/Queue próprios]
  GPU -->|target offscreen| RB[readback / staging]
  RB -->|Frame(sequence, scene_revision, pixels)| MB[mailbox latest-wins]
  MB -->|BGRA + metadata| GP[GPUI ImageFrame / img]
  SG -->|SceneId + cena| D[render-daemon]
  D --> E[Renderer final independente]
  E -->|Frame protocol| GP
```

O thread da UI não deve aguardar `map_async` ou `Device::poll(Wait)`. Um worker pode receber snapshots imutáveis e devolver frames por mailbox de capacidade 1, descartando respostas obsoletas. Um frame só é apresentado se `frame_sequence` e `scene_revision` ainda corresponderem ao pedido atual. Resize deve ser coalescido; recriar targets quando a dimensão física muda; suspender com tamanho zero; aplicar o scale factor uma vez. Validar limites do adapter, stride, formato, color space e valores.

## Contrato comum proposto — requer alinhamento

Esta é uma proposta de revisão entre Dev A e Dev B, não uma alteração aos contratos do workspace nesta fase.

| Tipo lógico | Campos/garantias propostos | Notas |
|---|---|---|
| `ViewportSceneSnapshot` | `scene_id`, `scene_revision`, snapshot CPU-owned validado | Preferir `SceneGraph` existente após conversão definida. Não conter tipos wgpu nem handles GPU. |
| `ViewportCameraState` | posição/alvo/up como arrays, projeção, FOV/tamanho ortográfico, near/far | Independente de GPUI/wgpu/glam; validar antes de enviar ao renderer. |
| `ViewportMetrics` | largura/altura lógica, `scale_factor`, dimensões físicas efetivas | UI converte DPI uma vez; renderer limita dimensões por caps do adapter. |
| `ViewportCommand` | substituir snapshot, atualizar câmera, resize, encerrar | Coalescer mudanças de câmera/tamanho em vez de manter fila de eventos antiga. |
| `ViewportFrameMetadata` | `sequence`, `scene_revision`, largura/altura, stride, pixel format, color space | Payload inicial são bytes CPU-own; handles GPU ficam privados ao renderer. |
| `ViewportSelection` | `ObjectId` e índice de primitiva opcional | `Scene` legado não possui IDs por objeto. A seleção por face da PoC é provisória; não alegar seleção de objeto até converter para `SceneGraph`. |

O contrato de render final (`SceneId`, `RenderRequest`, `FrameBufferMetadata`) permanece separado. Render interativo e final podem receber a mesma revisão de cena, mas têm câmera e cadência independentes.

## Alternativas

| Integração | Situação no revision pinado | Consequência |
|---|---|---|
| wgpu offscreen próprio + `ImageFrame` | Apresentação de pixels CPU disponível em GPUI; renderer próprio usa wgpu 0.19 | Cross-platform e demonstrável; readback e upload em cada frame. Recomendada para PoC P3. |
| Pass customizado no renderer GPUI interno | Sem hook público para acessar o device ou inserir pass | Exigiria API upstream, fork ou dependência de internals e wgpu 31.0.1. Não adotar sem decisão explícita. |
| Surface wgpu a partir da janela GPUI | Raw window/display handles não estão disponíveis na API pública para o app | Requer extension point GPUI ou código específico de plataforma. |
| GPUI `surface` / `NativeView` | `CVPixelBuffer` em plataformas Apple; NativeView apenas macOS neste revision | Não fornece caminho comum para Windows/Linux. |
| Compartilhar device do `render-daemon` com UI | Processos distintos; protocolo TCP leva frames em bytes | Não compartilhar wgpu handles. Interop cross-process seria específico de OS/backend e requer projeto de sincronização/ownership. |

## Ownership e ciclo de vida

- `ViewportRenderer` é dono de `Instance`, adapter, device, queue, pipeline, buffers e target. Recursos GPU não escapam desse componente.
- `ViewportController` envia snapshots imutáveis de cena, câmera e métricas. O worker não acessa entidades GPUI.
- Revisões substituem as anteriores. Descartar frames velhos ao trocar cena, câmera, tamanho ou encerrar.
- Buffers podem ser reutilizados no renderer de viewport com cache por `scene_revision`; não são os mesmos buffers do daemon.
- Device loss, map error e falta de memória viram estado visível, sem panic na UI. Resize, DPI, minimizar e fechar reconfiguram/liberam targets pelo dono do device.
- Render final continua responsável por qualidade, amostragem e imagem final. A viewport pode usar wireframe/shading básico, mas deve derivar dos mesmos dados de cena validados.

## Métricas CPU vs GPU

Usar `Scene::bedroom()` (644 triângulos, 9 materiais), mesma pose inicial e viewport 720×500 quando comparar o P2 com tamanho fixo. Para resize, repetir em outra dimensão explicitamente informada. Identificar GPU, driver, backend wgpu, escala DPI, resolução física e versão do app. A máquina de referência observada é AMD Radeon RX 580 2048SP, driver `31.0.21924.61`, ~4 GiB reportados pelo driver, display `1920×1080`.

Reportar separadamente: tempo CPU de preparar geometria, submissão GPU, duração GPU se timestamp queries forem suportadas, readback/map, conversão/`ImageFrame`, latência completa de atualização e resposta da seleção. Fornecer mediana/p95 após aquecimento e amostras repetidas; FPS sob interação contínua, CPU, RAM e VRAM somente se realmente medidos. O valor P2 de ~12 ms foi uma leitura única e não serve como amostra comparável.

O usuário observou cerca de 15–20 FPS na primeira versão GPU. A instrumentação local mediu 73,76 ms no primeiro frame de 912×688; 67,29 ms vinham da conversão RGBA→BGRA pixel a pixel. A saída foi mudada para `Bgra8Unorm` e a retirada do padding passou a copiar linhas contíguas. Na nova medição do primeiro frame, no mesmo adapter, 912×688 levou 7,50 ms no total: submissão/preparo 5,00 ms, readback 1,30 ms, cópia de linhas 1,14 ms. São valores de um primeiro frame e não FPS/mediana/p95; a conversão de `ImageFrame` no GPUI não está incluída. O `Device::poll(Wait)` permanece no worker e o target/buffer de readback ainda são criados por atualização. Repetir medições após warm-up e avaliar cache por dimensão.

Testar cena maior que 100k/1M triângulos apenas se houver fixture disponível e identificá-la. Se o backend não suportar timestamp queries, marcar duração GPU isolada como indisponível, sem inferi-la do wall time.

## Próximas tarefas

1. **Dev A:** confirmar contrato, autoridade de `SceneGraph` versus legado, conversão e seleção.
2. **Dev B:** implementar/medir renderer GPU offscreen; preservar controles; testar resize e descarte de frame obsoleto; comparar P2 e P3 com a mesma cena.
3. **Juntos:** revisar readback, latência e limites de cena. Reconsiderar zero-copy só com API pública GPUI compatível e ownership claro.
4. Antes de produção: testar exportação real SketchUp, escala diferente de 100%, resize repetido, falta de adapter, perda de device e um backend não Windows.

O estudo só pode ser concluído com viewport GPU visível dentro do GPUI, cena Reflect-Ray, câmera/seleção/resize, evidência visual, métricas repetíveis e recomendação revisada pelos dois desenvolvedores. A PoC não é implementação definitiva.
