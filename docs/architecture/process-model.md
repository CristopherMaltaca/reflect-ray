# Modelo de processos

## Estado preparado

`studio-app` roda GPUI e usa a trait `RenderIpc`. `MockIpcClient` fornece eventos determinísticos dentro do processo para validar fluxo visual sem adaptador GPU, daemon externo ou pesos. `render-daemon` conserva os comandos CLI do MVP (`--generate-scene`, `--generate-bedroom`, `--render`) e a chamada síncrona existente ao path tracer.

Ainda não existe transporte IPC entre processos: o mock do app não inicia o daemon. A próxima etapa deve definir enquadramento de mensagens, inicialização/reconexão do worker, logs e encerramento coordenado, sem alterar os tipos do protocolo sem bump de versão.

## Transporte de pixels futuro

`FrameBufferMetadata` descreve dimensões, stride, formato e sequência. `FrameTransport::publish` transfere propriedade de bytes CPU. A primeira implementação real deve usar memória compartilhada mapeada pelo worker e consumida pela UI. O identificador do segmento e sincronização de slots pertencem ao transporte, não ao formato da cena. Interoperação zero-copy entre wgpu e UI fica adiada até medições e suporte por plataforma.

Cancelamento é endereçado por `RenderId` com `RenderCommand::Cancel`; eventos terminais são `Cancelled`, `Completed` ou `Failed`. A semântica de corrida entre cancelamento e conclusão deve ser fixada antes do worker assíncrono.
