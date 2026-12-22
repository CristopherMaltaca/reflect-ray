# P2-A — transporte local e enquadramento

## Escopo e decisão

Esta etapa prepara contratos e funções de framing, sem conectar ainda `studio-app` ao `render-daemon`. Foi escolhido TCP IPv4 em `127.0.0.1`: é suportado pelo `std`, funciona em Windows e também permite os testes portáveis do workspace. Named Pipes são uma opção Windows específica, mas não havia abstração ou dependência existente para eles. TCP loopback não fornece autenticação: qualquer processo local capaz de conectar à porta pode enviar dados. O chamador deve controlar o ciclo de vida do listener e configurar timeouts.

## API disponível

No crate `protocol`:

- `TransportMessage` representa handshake, registro/remoção de cena, comandos, eventos, frames e erros.
- `bind_loopback(port)` cria `TcpListener` preso a `127.0.0.1`. Porta `0` permite porta efêmera.
- `connect_loopback(port)` conecta exclusivamente a `127.0.0.1`.
- `write_message(writer, message)` valida, serializa JSON e grava um frame com prefixo de 4 bytes big-endian.
- `read_message(reader)` lê o prefixo e a mensagem completa, trata leituras curtas e valida o resultado.
- `MAX_WIRE_MESSAGE_BYTES` é 80 MiB para a mensagem serializada.
- `MAX_FRAME_PAYLOAD_BYTES` é 48 MiB para bytes de pixels decodificados.

O formato de controle é JSON UTF-8 com tag serde da variante, enquadrado por `u32` big-endian contendo o tamanho do JSON. Bytes de frame são Base64 dentro do JSON para evitar ponteiros e permitir desserialização segura. O limite de 80 MiB inclui o overhead Base64. O payload é validado contra `FrameBufferMetadata` depois da leitura e decodificação.

## Versionamento

`Hello` e `HelloAccepted` transportam `ProtocolVersion`. A validação rejeita majors diferentes de `CURRENT_VERSION.major` e permite minors diferentes dentro do major atual. Uma sessão deve enviar Hello primeiro e responder HelloAccepted antes de comandos de aplicação. A implementação desta etapa fornece os tipos e validação, mas ainda não implementa sessão, negociação de features ou servidor daemon.

## Registro de cenas e comandos

O lado cliente/composição atribui um `SceneId` estável e envia `RegisterScene { request_id, scene_id, scene }`. A validação exige cena válida e, quando o documento contém `scene_id`, que ele corresponda ao campo explícito. O daemon pode confirmar com `SceneRegistered` e ecoar o mesmo ID. `RemoveScene`/`SceneRemoved` compartilham o `request_id` para correlação. Render, cancelamento, consulta, ping e shutdown reutilizam `RenderCommand`; eventos de progresso e terminais reutilizam `RenderEvent`.

Essa atribuição não registra por si só no `SceneRegistry`. Um servidor futuro precisa tratar as mensagens e chamar a API de runtime. O `SceneId` não é gerado implicitamente pelo framing.

## Entrega de pixels

`TransportMessage::Frame` carrega `FrameBufferMetadata` existente e `pixels: Vec<u8>`. Metadados incluem `RenderId`, `FrameId`, sequência, dimensão, formato, espaço de cor, stride e tamanho do buffer. `FrameBufferMetadata::validate` confere dimensões, stride mínimo, multiplicação de tamanho e igualdade com o payload. O limite de payload de frame é 48 MiB. Não são enviados ponteiros nem referências de memória. `FrameReady` continua sendo um evento de metadata, separado da mensagem que contém bytes.

## Erros e segurança de leitura

`read_message` lê o prefixo primeiro, rejeita comprimento zero ou acima de 80 MiB e só então aloca o corpo. `read_exact` relata mensagens truncadas como `UnexpectedEof`. JSON malformado, versão major incompatível, progressos fora do intervalo, cena inválida, settings inválidos e metadados/payload de frame inconsistentes retornam `InvalidData`. Desconexões e timeouts são propagados como erros de I/O.

O limite de enquadramento restringe a alocação inicial, mas não é um limite de CPU/tempo para JSON complexo. A API não impõe timeout, autenticação ou rate limit. O host deve definir timeouts e limitar clientes/conexões.

## Como Dev A e Dev B podem consumir

Dev A pode aceitar um listener criado por `bind_loopback`, ler `TransportMessage`, validar/registrar cenas, encaminhar `Command` ao manager e emitir eventos. Dev B pode conectar via `connect_loopback`, enviar Hello, registrar cenas com ID escolhido pela camada de projeto e enviar Start/Cancel, consumindo Event e Frame. Esta etapa não substitui `MockIpcClient`, não adiciona polling/threads GPUI e não conecta a API ao processo daemon.

## Testes desta etapa

Os testes do crate cobrem round-trip de cenas, comandos, eventos de progresso e frames; leituras e escritas curtas; bytes de payload; tamanho divergente e excessivo; overflow/stride inválido; versão major incompatível; settings inválidos; mensagem truncada/malformada; e troca TCP local com porta efêmera e timeout defensivo.

## Pendências para integração posterior

- Implementar servidor daemon que faça handshake e despache registro, remoção e comandos ao runtime.
- Implementar cliente TCP na UI e substituir o mock somente após teste de integração.
- Definir status/ack, autorização local e limites de concorrência/conexões.
- Converter `RenderOutput` em formatos de frame transportáveis e enviar bytes ao viewport.
- Testar cancelamento remoto, desconexão e reinício do daemon de ponta a ponta.
- Decidir com revisão conjunta se TCP loopback e Base64 são adequados para frames grandes ou se deve ser negociado outro encoding/transporte.
