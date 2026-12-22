# Reflect-Ray P1 — handover do Engine e Runtime

## Escopo entregue

P1-A1 a P1-A7 entregam contratos compartilhados existentes, renderer simulado determinístico CPU, AOVs Beauty/Albedo/Normals, progresso e cancelamento cooperativo tipado no caminho interno, denoiser CPU de passagem direta e execução assíncrona em workers do `render-daemon`.

Fluxo interno validado:

`SceneRegistry` → `RenderJobManager` → `MockRenderer::render_controlled_typed` → AOVs completos → `CheckedDenoiser` quando habilitado → `RenderOutput` e eventos do protocolo.

O `MockRenderer` é agora um renderer CPU simples e determinístico que intersecta triângulos e esferas da cena, gera Albedo e Normals no primeiro hit e aproxima diffuse, mirror e glass com até quatro rebotes. O nome legado `MockRenderer` foi preservado. Este caminho não é um path tracer físico de produção e ainda percorre primitivas sem BVH. O denoiser mock retorna Beauty sem alteração.

## APIs para o Dev B

- `scene_graph::Scene` e `SceneId` para preparar cenas.
- `render_daemon::SceneRegistry::{register, get, remove}` para registro explícito em memória.
- `render_daemon::RenderJobManager::{new, submit, cancel, shutdown}` para gerenciar trabalhos.
- `render_daemon::JobMessage` para consumir eventos e resultado.
- `render_daemon::RenderOutput { aovs, beauty }` para ler AOVs e Beauty final.
- `path_tracer::MockRenderer::render_controlled_typed` e `ControlledRenderError` para distinguir cancelamento cooperativo de falha operacional no Engine.
- `denoiser::CheckedDenoiser::denoise_checked` para o caminho validado do denoiser.
- `protocol::RendererBackend` permanece a interface síncrona legada.

## Exemplo de uso do runtime

```rust,ignore
use render_daemon::{RenderJobManager, SceneRegistry};
use protocol::{RenderId, RenderRequest, RenderEvent};
use scene_graph::{contracts::SceneId, Scene};

let scenes = SceneRegistry::default();
scenes.register(SceneId("room".into()), Scene::cornell())?;
let manager = RenderJobManager::new(scenes);
let request: RenderRequest = /* preencher IDs e RenderSettings */;
let events = manager.submit(request)?; // retorna sem esperar pelo render

for message in events {
    match message.event {
        RenderEvent::Progress { .. } => { /* atualizar progresso */ }
        RenderEvent::Completed { .. } => {
            let output = message.output.expect("conclusão contém resultado");
            // output.aovs contém Beauty/Albedo/Normals e output.beauty é Beauty final.
        }
        RenderEvent::Cancelled { .. } | RenderEvent::Failed { .. } => break,
        _ => {}
    }
}
manager.shutdown()?;
```

Em outra thread, enquanto o receptor aguarda, `manager.cancel(&render_id)?` sinaliza o token do trabalho correspondente. `shutdown()` cancela os trabalhos rastreados e aguarda os workers. IDs são únicos durante a vida do manager e não podem ser submetidos novamente antes de seu shutdown.

## Ownership, buffers e limites

O registry compartilha cenas via `Arc<Scene>`. Cada worker recebe seu `Arc`, portanto remoção posterior do registry não invalida o render. A saída é owned pelo consumidor do canal. O mock limita os três AOVs RGBA32F a 1.048.576 pixels, equivalente a 48 MiB de payload. Beauty final é mantida em vetor próprio, o que adiciona até 16 MiB para a resolução máxima. O caminho sem denoising copia Beauty para esse campo; os AOVs originais permanecem disponíveis.

O manager conserva handles até `shutdown`, evitando reuso ambíguo de `RenderId`. Locks protegem apenas mapas curtos. A renderização e os `join` acontecem sem manter o lock.

## Compatibilidade e testes

`protocol::RendererBackend::start` permanece síncrono e sem mudanças. `MockRenderer::with_scenes` adapta o pipeline ao contrato legado, consumindo eventos até o terminal. Como `start` recebe `&mut self`, a chamada legada não permite que outra chamada `cancel` na mesma instância mutável concorra enquanto `start` está bloqueado. A API de `RenderJobManager` é a alternativa interna assíncrona.

Os testes runtime usam canais `started`/`release` e timeouts defensivos para controlar cancelamento, falhas e shutdown sem `sleep`. Cobrem render com e sem denoising, cena ausente, configurações inválidas, progresso monotônico, falhas do renderer e denoiser, erro operacional próximo a cancelamento, trabalhos independentes, terminais únicos, shutdown e compatibilidade legada.

## Pendências conjuntas para integração com o Dev B

- **Registro de cenas pela UI:** ainda não existe comando/evento compartilhado para enviar cenas ao processo runtime. O runtime exige registro explícito e não inventa cenas.
- **Transporte de pixels:** `FrameReady` continua contendo apenas metadados. `RenderOutput` está disponível pelo canal interno, sem transporte entre processos.
- **Cancelamento público assíncrono:** precisa de integração de transporte/API compartilhada para que UI ou cliente remoto acesse `RenderJobManager::cancel` concorrentemente. O contrato público atual de `RendererBackend::start` é síncrono.
- `ControlledRenderError` tipa o cancelamento do `MockRenderer`. Outros backends devem implementar distinção tipada equivalente antes de usar o mesmo fluxo runtime.

Não há integração ponta a ponta com UI reivindicada neste handover. Nenhuma alteração foi feita em Core ou UI nesta etapa.
