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

## Pendência para P1-B6

- Repetir a verificação visual dos controles do P1-B4, incluindo parâmetros, progresso, cancelamento, novo início, entradas inválidas e redimensionamento da janela. A primeira tentativa não encontrou a janela do `studio-app` no Windows.

## Resultado da fundação

Os contratos SceneGraph e de protocolo, testes básicos e documentação de processo foram estabelecidos. A integração de UI, daemon e conversão do formato legado permanecem nas etapas seguintes. Alterações nos contratos exigem revisão conjunta.
