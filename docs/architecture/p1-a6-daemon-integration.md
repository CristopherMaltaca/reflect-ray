# P1-A6 — Integração interna do runtime

## Estado

A integração do renderer e do denoiser está concluída internamente no crate `render-daemon`. A UI e o transporte entre processos ainda não registram cenas nem recebem pixels, então esta documentação não descreve integração de ponta a ponta com a UI.

## Registro de cenas

`SceneRegistry` mantém `SceneId -> Arc<Scene>` em memória. `register` valida a cena, `get` retorna um `Arc` ou `SceneUnavailable`, e `remove` remove o registro. O worker conserva seu `Arc` mesmo que o registro seja removido depois da submissão. IDs desconhecidos nunca geram uma cena substituta.

## RenderJobManager

`RenderJobManager::new(registry)` cria o gerenciador. `submit(RenderRequest)` resolve a cena antes de aceitar o trabalho, rejeita um `RenderId` já submetido e retorna imediatamente um `std::sync::mpsc::Receiver<JobMessage>`. Cada trabalho tem um `CancellationToken`, thread nomeada e canal próprio. `cancel(&RenderId)` sinaliza sem esperar a thread. `shutdown()` sinaliza os tokens, retira os handles sob lock e faz `join` depois de liberar o lock. O descarte do gerenciador chama `shutdown`.

O fluxo do worker é `MockRenderer.render_controlled` → AOVs validados → `CheckedDenoiser::denoise_checked` se `settings.denoise` → validação de Beauty → evento terminal. Com denoising desligado, Beauty é preservado por cópia para o campo de resultado, enquanto os AOVs originais permanecem disponíveis. `RenderOutput` possui os AOVs e o buffer Beauty final. Apenas `Completed` inclui `output: Some(...)`. Falhas e cancelamentos não publicam buffers parciais.

`JobMessage` encaminha `Accepted`, progresso com `RenderId` e um único terminal (`Completed`, `Cancelled` ou `Failed`). O worker deixa de enviar progresso antes do terminal. A API mantém registros até `shutdown`, evitando reutilização ambígua de IDs durante o ciclo de vida do gerenciador.

## Cancelamento e erros

O engine expõe cancelamento como `RenderErrorCode::InternalError`. No worker, `Cancelled` só é emitido quando o token daquele trabalho está sinalizado e o renderer retorna `InternalError`, combinação correspondente ao caminho cooperativo atual. Um `InternalError` sem token sinalizado continua sendo `Failed`. A API síncrona legada não permite cancelar concorrentemente através da mesma instância mutável enquanto `start` está bloqueado.

O denoiser simulado é de passagem direta e pode falhar em validação. Essas falhas são publicadas como `NeuralFailure`. A implementação atual não injeta implementações alternativas de renderer/denoiser no manager, portanto falhas artificiais desses componentes são cobertas nos crates próprios, enquanto os testes do daemon verificam caminho normal, validação de cena, progresso, cancelamento e terminais.

## Compatibilidade e limites

`protocol::RendererBackend` e sua assinatura permanecem inalterados. `MockRenderer::with_scenes` fornece a adaptação síncrona: `start` submete e consome o canal até o terminal, e `cancel` encaminha o token. A chamada continua bloqueante. O `Default` usa registry vazio, de modo que requests sem cena registrada falham explicitamente.

O evento `FrameReady` contém metadados, não pixels. O resultado Beauty/AOV só está disponível pela API interna `JobMessage`. A UI atual não alimenta o `SceneRegistry` nem consome esses buffers.

Pendências futuras sujeitas à integração/revisão apropriada:

- Registro de cenas enviado pela UI.
- Transporte de pixels entre processos.
- API pública assíncrona compartilhada, se necessária.
- Injeção de backends de produção ou de teste no manager.
