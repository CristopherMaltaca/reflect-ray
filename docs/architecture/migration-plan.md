# Plano de migração

## Migrado nesta preparação

- A cena e validação do MVP ficam em `01-core/scene-graph`; `Scene` conserva o JSON legado.
- O renderer wgpu e shader que já existiam ficam em `02-engine/path-tracer` e `02-engine/shaders`.
- O filtro bilateral fica em `03-neural/denoiser`; o refinador HTTP que já existia fica em `style-refiner`.
- Geração de cenas e renderização CLI foram para `05-runtime/render-daemon`.
- A UI GPUI ativa usa somente contratos core e um mock sem GPU. `views/mvp_viewport.rs` conserva o viewport MVP antigo, que combina controles UI, execução GPU, denoise e refinamento e precisa ser dividido antes de voltar à UI ativa.
- O refinamento atual usa Workers AI/HTTP configurável por `.env`; ele foi isolado, não convertido em inferência neural local. Os scripts SketchUp funcionais permanecem na raiz até o plugin estruturado ter paridade.

## Etapas seguintes

1. Criar uma conversão explícita entre o JSON MVP e `SceneDocument`, com testes de compatibilidade para `scene.json` e `bedroom_scene.json`.
2. Separar o viewport legado em estado/apresentação e comandos do worker; restaurar abertura, ajuste de exposição, exportação e refinamento por eventos IPC.
3. Implementar IPC local versionado, primeiro com canal confiável e depois com reconexão, shutdown e cancelamento concorrente.
4. Migrar execução GPU/denoise do caminho CLI para `RendererBackend` e cobrir com backend fake.
5. Definir e medir transporte de frames CPU/memória compartilhada em Windows, Linux e macOS.
6. Só então avaliar BVH, tiled rendering, OIDN/ONNX e interoperação GPU usando benchmarks e critérios de plataforma.

## Situação do P0

Os contratos `SceneGraph` e `protocol` coexistem com os tipos do MVP. Não há conversão automática entre eles. A execução do fluxo visual completo no app continua pendente da integração futura com o daemon. A versão de protocolo e os metadados não implementam transporte nem garantem interoperabilidade até o handshake ser desenvolvido.

## Auditoria inicial

A referência `ee68966` continha nove crates ativos, `Cargo.lock` e mudanças de arquivos ausentes no Git. O primeiro `cargo check --workspace --offline` falhou porque o contrato `protocol::Aovs`, importado pelo path tracer e denoiser, estava ausente. `thiserror` e `tracing` estavam declarados apenas em workspace.dependencies e foram removidos dali. O `Scene` legado concentra tipos de cena do MVP em paralelo com `SceneDocument`, sem conversão implementada. A interface ativa usa mock, enquanto o viewport MVP existe como código preservado e não conectado. A auditoria dos manifests não encontrou ciclos ou dependências de GPU no Core. O risco principal de migração continua sendo a conversão dos dados legados e a restauração do fluxo completo na UI.
