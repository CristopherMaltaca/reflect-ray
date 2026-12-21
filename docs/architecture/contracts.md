# Contratos compartilhados

Os contratos estão em `crates/01-core`. `PROTOCOL_VERSION` começa em 1 e deve ser incrementada quando uma mudança incompatível afetar mensagens serializadas.

## Cena

`SceneId` é um identificador opaco de projeto. `SceneDocument` versiona malhas indexadas, materiais PBR, luzes, câmera e transformações com arrays simples, sem tipos de biblioteca gráfica. O `Scene` atual preserva compatibilidade JSON do MVP e inclui um `scene_id` opcional com default para ler arquivos antigos. Não converter os campos antigos para `SceneDocument` sem uma migração de formato testada.

## Renderização e eventos

`RenderRequest` contém `RenderId`, `SceneId` e `RenderSettings` (dimensões, amostras e seed). `RenderCommand` inicia ou cancela. `RenderEvent` informa aceitação, progresso, frame, término, cancelamento e erro estruturado. O dono da operação mantém a identidade; cancelamento aponta para o mesmo `RenderId`.

`FrameBufferMetadata` identifica uma sequência e especifica largura, altura, stride em bytes e `PixelFormat`. O metadata não possui pixels nem expõe recursos wgpu. `FrameTransport` transfere bytes CPU por propriedade explícita.

## Interfaces

- `RendererBackend` em protocol: start/cancel e emissão de eventos.
- `DenoiserBackend` e `UpscalerBackend`: interfaces independentes dos runtimes de inferência.
- `SceneImporter` em `sketchup-bridge`: converte uma fonte em `Scene`.
- `RenderIpc` e `FrameTransport`: limites de comandos/eventos e frames.

Tipos de erro carregam código estável e mensagem legível. Mensagens não devem conter credenciais, caminhos privados ou stack traces como parte do contrato público.
