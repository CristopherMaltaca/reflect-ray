# P2-C — Integração do Studio com o daemon local

## Cliente e sessão

O Studio utiliza `DaemonIpcClient` em `state/ipc_client.rs`, mantendo o `MockIpcClient` sob `cfg(test)`. O cliente conecta com `protocol::connect_loopback` ao daemon em `127.0.0.1:47832`, envia `Hello(CURRENT_VERSION)` e exige `HelloAccepted` com major compatível. Uma thread dedicada escreve mensagens e outra lê o stream. As ações da UI apenas enfileiram mensagens; leitura e escrita de socket não bloqueiam GPUI. A fila de eventos para a UI é limitada a dois itens e aplica backpressure à leitura de frames.

A janela tenta conectar ao iniciar e oferece ação de reconexão. Falhas são apresentadas no painel sem gerar render ou imagem de simulação.

## Registro de cena

A cena inicial Cornell ou uma cena importada via seletor é validada por `Scene::load`. Se o JSON legado não trouxer `SceneId`, o Studio atribui um ID local determinístico para a sessão. Depois do handshake, a cena é enviada por `RegisterScene`, e somente após `SceneRegistered` o cliente considera o ID confirmado. Renderizações carregam esse ID confirmado. Se daemon cair, a confirmação é descartada e uma nova conexão registra novamente a cena atual.

A importação ocorre em thread de fundo. Uma cena ilegível não substitui a última cena válida. Se o registro remoto falhar, o painel informa que a operação ficou local.

## Render, progresso e cancelamento

`Start` usa 640×400, 4 spp, dois rebotes e o toggle de denoising. O renderer CPU agora intersecta a geometria da cena, então alterar cena, câmera ou material altera a imagem. Eventos são aplicados apenas ao `RenderId` ativo. Progresso atualiza o status, conclusão/cancelamento/falha libera o estado ocupado. Cancelar envia `RenderCommand::Cancel` e mostra “Cancelamento solicitado” até chegar o evento terminal. O Studio mantém uma imagem anterior até um frame novo válido ser recebido.

## Frame, cor e viewport

O servidor publica `FrameReady` e então `TransportMessage::Frame`. O cliente valida metadados, formato RGBA32F, dimensões, stride, overflow, payload e valores finitos antes de converter. A conversão roda na thread leitora e cria bytes BGRA8 para `ImageFrame::from_bgra`. Beauty em `LinearSrgb` recebe a curva de transferência linear→sRGB uma vez. Frames já marcados `Srgb` preservam seus valores. `Data` é rejeitado para exibição de Beauty. Alpha é linear, limitado a 0–1, sem gamma. GPUI exibe a imagem com ajuste de objeto `contain`, preservando proporção.

Frames de outro `RenderId` são descartados. `FrameReady` sozinho é somente metadata e não altera a imagem.

## Erros e limitações

Desconexão limpa o estado remoto de cena e do render, preservando a última imagem local válida. O usuário pode reconectar. Versão incompatível e erro de cena são reportados sem expor backtrace. O servidor atual não publica Albedo/Normals em frames. O `camera_id` é `default` porque o contrato de Scene ainda contém apenas uma câmera sem ID selecionável. O protocolo atual não inclui um evento explícito de “cancelamento aceito”, então o Studio aguarda `Cancelled` ou outro terminal para encerrar o estado.

## Executar

Em um terminal, inicie o daemon:

```powershell
cargo run -p render-daemon --offline -- --serve 47832
```

Em outro terminal, inicie o Studio:

```powershell
cargo run -p studio-app --offline
```

Use “Importar scene.json”, aguarde a confirmação do daemon e clique em Renderizar. Digite `quit` no terminal do daemon para encerrá-lo.

## Validação

Testes sem janela exercitam handshake e registro contra um servidor TCP de teste, verificam que Start utiliza o SceneId registrado e validam conversão linear-sRGB, passthrough sRGB, stride com padding e entradas malformadas. A comunicação real usa o servidor P2-B, mas a inspeção visual da janela depende de uma sessão gráfica interativa.
