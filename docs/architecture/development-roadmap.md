# Roteiro de desenvolvimento

## Marco 0 — contratos e build

Manter o workspace sem dependências invertidas; adicionar validação de manifests, testes de serialização e `cargo fmt`, `check`, `test` e `clippy` no CI.

## Marco 1 — fluxo mock

Evoluir o mock para cobrir cancelamento, erro, progresso e metadata de frame. Separar modelo de estado da UI de widgets GPUI e testar transições sem GPU.

## Marco 2 — worker local

Escolher protocolo de mensagens e ciclo de vida do processo, ligar `RenderIpc` ao daemon e portar o renderer MVP para `RendererBackend`, preservando CLI de diagnóstico.

## Marco 3 — cena e SketchUp

Versionar conversão Scene MVP → `SceneDocument`, definir unidades/eixos, estabilizar materiais e luzes e portar o exportador através de `SceneImporter` sem acoplar o core ao SDK.

## Marco 4 — perfis de renderização e IA

Medir resolução, AOVs, memória e latência antes de decidir BVH, tiles, OIDN/ONNX e upscaler local. Manter bibliotecas nativas isoladas em crates dedicados.

## Registro de validação visual do P1-B6

- A primeira tentativa do B4 não encontrou a janela do `studio-app`. No B5 e novamente no B6, `cargo run -p studio-app --offline` abriu uma janela enumerável pelo Windows.
- No B6 foram ajustados largura e amostras; a sessão foi iniciada, cancelada, iniciada novamente, avançada visualmente por 25%, 50% e 75%, concluída e a prévia identificada apareceu. Maximizar e restaurar a janela manteve o viewport e os controles visíveis; o painel de controles usa rolagem.
- A falha do renderer não tem uma ação na UI: seu tratamento foi verificado pelos testes do estado/mock. Os parâmetros visuais usam passos que impedem valores zero; somente os testes do validador exercitam entradas inválidas. O seletor válido/inválido/cancelado foi verificado visualmente no B5. Não houve SketchUp ou daemon real para validar.

## Estado de integração do P1

| Pendência | Componente responsável | Decisão necessária | Como verificar |
| --- | --- | --- | --- |
| Validar `scene.json` produzido pelo SketchUp real | Dev B / `plugins/sketchup` e `sketchup-bridge` | Obter uma exportação real e decidir ajustes compatíveis ao formato legado, sem alterar `SceneDocument` neste marco | Abrir exportação real no app e conferir materiais, triângulos, esferas e câmera; fixtures atuais cobrem somente JSON determinístico |
| Registrar a cena no daemon e associar o `SceneId` ao pedido | Dev A e Dev B / `scene-graph`, `protocol`, bridge e `render-daemon` | Definir composição, identidade/versionamento da cena e forma de referência no daemon; qualquer mudança de contrato exige revisão conjunta | Iniciar daemon, importar/carregar uma cena e confirmar que o mesmo `SceneId` chega ao renderer e aparece no estado da sessão |
| Transportar pixels reais ao viewport | Dev A e Dev B / renderer, `FrameTransport`, runtime e UI | Escolher transporte CPU ou memória compartilhada e ciclo de vida dos buffers; `FrameBufferMetadata` atual não contém pixels | Renderizar uma fixture/cena no daemon, receber bytes válidos e conferir dimensões, formato, stride e imagem no viewport |
| Validar falha de renderer pela interface com daemon real | Dev A e Dev B / `render-daemon`, protocolo e `studio-app` | Definir um erro reproduzível pelo daemon e a apresentação correspondente; manter erros do contrato estáveis | Provocar falha controlada no daemon, confirmar mensagem e estado terminal no app sem encerrar a UI |

Concluído no P1: cliente e estado IPC mock, controles de renderização, validação visual dos controles principais no Windows, importação local do formato legado por fixtures e prévia de demonstração identificada. Parcial: validação com SketchUp real, integração com daemon e entrega de imagem real. O mock enfileira eventos determinísticos e a UI avança eventos manualmente; não mede renderização nem consome a cena importada. Os controles numéricos atuais preservam valores positivos por incrementos/decrementos, portanto uma entrada zero inválida só é exercitada por teste do validador. A falha foi exercitada em testes automatizados, não visualmente por evento real do daemon.

## Resultado da fundação

Os contratos SceneGraph e de protocolo, testes básicos e documentação de processo foram estabelecidos. A integração de UI, daemon e conversão do formato legado permanecem nas etapas seguintes. Alterações nos contratos exigem revisão conjunta.
