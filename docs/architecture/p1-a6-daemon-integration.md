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

O método legado `RendererBackend::render_controlled` continua retornando `RenderError`, com cancelamento representado por `InternalError`. O caminho interno agora usa `MockRenderer::render_controlled_typed`, que retorna `ControlledRenderError::Cancelled` somente nos pontos em que o próprio renderer observou o token, ou `ControlledRenderError::Failed(RenderError)` para erros operacionais. O runtime não infere cancelamento a partir do estado do token nem compara mensagens. Assim, um erro operacional `InternalError` que ocorra depois de o token ser sinalizado permanece `Failed`.

O denoiser simulado é de passagem direta e pode falhar em validação. Essas falhas são publicadas como `NeuralFailure`. O pipeline interno é abstraído por um contrato privado para permitir falhas controladas nos testes, sem mudar a API pública do manager.

## Testes de concorrência

Os testes injetam um pipeline controlável que sinaliza `started` e aguarda um canal `release`, ambos com timeouts defensivos. Isso permite solicitar cancelamento enquanto o worker está comprovadamente dentro do renderer e só então liberá-lo. Os casos verificam cancelamento cooperativo sem saída parcial, erro operacional antes do cancelamento, erro operacional `InternalError` após sinalizar o token, falha do denoiser e um único terminal. O teste de shutdown mantém o worker parado no canal, inicia shutdown, aguarda o job deixar de ser endereçável (o token já foi sinalizado antes do drain), libera o worker e confirma que o join termina e só há um terminal.

O Engine mantém a chamada compatível que converte `Cancelled` para `InternalError`; consumidores que precisem distinguir a causa devem usar a nova API tipada do `MockRenderer`. Outros backends ainda precisarão oferecer uma distinção tipada equivalente antes de serem usados nesse runtime.

## Compatibilidade e limites

`protocol::RendererBackend` e sua assinatura permanecem inalterados. `MockRenderer::with_scenes` fornece a adaptação síncrona: `start` submete e consome o canal até o terminal, e `cancel` encaminha o token. A chamada continua bloqueante. O `Default` usa registry vazio, de modo que requests sem cena registrada falham explicitamente.

O evento `FrameReady` contém metadados, não pixels. O resultado Beauty/AOV só está disponível pela API interna `JobMessage`. A UI atual não alimenta o `SceneRegistry` nem consome esses buffers.

Pendências futuras sujeitas à integração/revisão apropriada:

- Registro de cenas enviado pela UI.
- Transporte de pixels entre processos.
- API pública assíncrona compartilhada, se necessária.
- Injeção de backends de produção ou de teste no manager.
