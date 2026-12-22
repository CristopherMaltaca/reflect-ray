# P2-B — Servidor local e integração do runtime

## Escopo

`render-daemon --serve [porta]` inicia o adaptador de transporte P2-A em IPv4 loopback (`127.0.0.1`). A porta padrão é `47832`, e `0` solicita uma porta efêmera. O host mantém o serviço ativo até receber `quit` pela entrada padrão. `LocalRenderServer::bind` e `shutdown` também estão disponíveis como API Rust.

O servidor não altera `protocol::RendererBackend` nem a interface GPUI. O cliente ainda precisa implementar a sessão TCP P2-A. A cena é enviada explicitamente pelo cliente em `RegisterScene`, cuja confirmação contém o `SceneId` escolhido pelo cliente.

## Sessão e mensagens

Cada conexão deve começar com `Hello` usando a versão principal compatível. O servidor responde `HelloAccepted`. Depois, um leitor de comandos, um escritor dedicado e encaminhadores de eventos de trabalho mantêm as direções do socket independentes. Um único escritor serializa todas as respostas e frames, evitando interleaving de bytes.

São tratados `RegisterScene`, `RemoveScene`, `Start`, `Cancel`, `GetStatus` e `Ping`. `Shutdown` remoto responde `InvalidRequest`; o encerramento do processo fica sob controle do host. O registro de cenas é isolado por conexão. IDs repetidos na mesma sessão são rejeitados e cenas desconhecidas geram `SceneUnavailable`. Remover o registro não invalida uma cena já resolvida por um render, pois o trabalho mantém sua referência compartilhada.

A fila de saída é limitada a duas mensagens. Progresso pode ser descartado quando essa fila estiver cheia, enquanto respostas, falhas, frames e estados terminais usam envio com backpressure. Há limite de dois renders ativos por sessão. O servidor limita clientes ao loopback e usa timeout de leitura como polling de shutdown. Um timeout ocioso mantém a sessão viva, e bytes parciais de uma mensagem são preservados para a leitura seguinte.

## Pipeline e pixels

`Start` resolve a cena registrada e encaminha a solicitação a `RenderJobManager`, que chama `MockRenderer.render_controlled()`. Progresso preserva o `RenderId`. AOVs incompletos não são publicados. Com denoising habilitado, o runtime utiliza `CheckedDenoiser`; sem denoising, transmite Beauty diretamente.

Na conclusão, a ordem é `FrameReady`, `Frame` e `Completed`. O payload contém Beauty em RGBA32F, quatro canais `f32` little-endian por pixel, espaço Linear sRGB e row stride de `width * 16`. O tamanho é verificado contra dimensões, overflow, finitude e o limite P2-A de 48 MiB. A largura e altura máximas efetivas também são limitadas pelas validações do renderer. O payload é serializado pelo framing P2-A, que usa JSON com bytes em Base64, portanto há overhead de rede e memória além do payload bruto.

## Cancelamento e encerramento

O leitor da sessão permanece disponível enquanto workers renderizam. `Cancel` sinaliza o token associado ao `RenderId`; progresso e resultado são encaminhados pelo worker de eventos. O shutdown do servidor fecha sockets, o que encerra leitores, cancela e aguarda trabalhos da sessão, aguarda encaminhadores e escritores e finalmente junta os workers de conexão. O encerramento é cooperativo e depende do renderer alcançar seus pontos de verificação. Eventos de terminal não são repetidos pelo adaptador. Falhas operacionais não são convertidas em cancelamento só porque uma solicitação de cancelamento ocorreu.

## Limitações e uso futuro

`FrameReady` e `Frame` transportam metadados e pixels por TCP, sem shared memory. O servidor gera somente uma imagem Beauty final, não expõe Albedo e Normals como frames separados. O protocolo de request contém `camera_id`, mas o modelo atual de cena/renderer não resolve essa câmera de modo específico. A integração da UI ainda precisa substituir o `MockIpcClient`, registrar as cenas importadas e consumir `Frame` respeitando framing, versão e limites. A interface pública síncrona existente de `RendererBackend::start` não é alterada por este servidor.

Execução manual:

```powershell
cargo run -p render-daemon --offline -- --serve 47832
```

Encerre digitando `quit`. Clientes de teste podem usar `connect_loopback(port)` e as funções `read_message` e `write_message` do crate `protocol`.
