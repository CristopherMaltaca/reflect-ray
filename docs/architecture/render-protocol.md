# Protocolo de renderização

`CURRENT_VERSION` usa major/minor. O handshake futuro troca versões antes de comandos. Major diferente deve ser recusado, minor deve ser negociado por capacidades. Não há handshake implementado. `RenderRequest` referencia cena e câmera por ID. Futuramente uma cena poderá ser registrada uma vez e referenciada em trabalhos subsequentes, com transporte separado para os dados grandes.

Comandos existentes são Start, Cancel, GetStatus, Ping e Shutdown. Eventos são Ready, Accepted, Progress, FrameReady, Completed, Cancelled, Failed, Status e Pong. RequestId correlaciona consultas, ping e shutdown. RenderId correlaciona trabalhos. `RenderErrorCode` fornece categorias portáveis.

Transições implementadas em `RenderStatus::can_transition_to` são Idle → Preparing → Rendering, com Denoising e Upscaling opcionais, seguido de Completed. Os estados ativos podem terminar em Cancelled ou Failed, e estados terminais retornam a Idle. Não há máquina de estados nem transporte em produção.
