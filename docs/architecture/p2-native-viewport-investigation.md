# Investigação do viewport 3D nativo — P2

## Resumo

O Studio atual apresenta imagens recebidas do `render-daemon`; não possui uma cena 3D interativa. O engine `path-tracer` usa wgpu 0.19, cria `Instance`, adapter, `Device` e `Queue` para cada render e faz readback dos AOVs para memória CPU. O protocolo envia bytes e metadata, não handles ou buffers GPU.

O GPUI usado pelo Studio está fixado no revision `a923622`. A superfície pública examinada fornece pintura GPUI e imagens criadas de pixels CPU, mas não expõe o `Device`/`Queue` de seu compositor nem um slot de surface wgpu externa. Portanto, compartilhar buffers ou compor uma textura do engine diretamente no GPUI não é uma capacidade disponível no pin atual.

## Arquitetura observada

```mermaid
flowchart LR
  SC[scene.json / Scene] --> UI[studio-app]
  UI -->|RegisterScene, Start, Cancel| D[render-daemon]
  D --> E[RendererBackend / path-tracer]
  E -->|AOVs CPU| D
  D -->|Frame + metadata, TCP| UI
  UI -->|ImageFrame BGRA8| GP[GPUI img]
```

`scene_graph::Scene` (triângulos, esferas, materiais e uma câmera) é a representação usada pelo render atual. Há também `SceneGraph`/`SceneDocument` mais ricos em `contracts.rs`, sem conversão integrada ao renderer. A importação de `scene.json` registra a cena atual no daemon; o viewport da aplicação continua sendo uma imagem 2D retornada pelo daemon.

## Alternativas

| Opção | Vantagens | Custos e riscos | Parecer |
|---|---|---|---|
| Renderer próprio do viewport, com wgpu e contexto persistente | Interação de baixa latência; câmera e cena podem atualizar sem esperar render final; recursos podem permanecer residentes | Precisa de um surface apresentável compatível com a janela/GPUI; a API pública do GPUI pinado não oferece composição de texture externa; device, sincronização, resize/DPI, foco e ciclo de vida ficam por definir | Alvo técnico recomendado para experimento de renderer, sujeito a spike de surface/host antes de produção |
| Integrar pass customizado ao renderer interno GPUI | Um compositor e ciclo de janela | Não existe API pública encontrada para acessar device/queue ou inserir pass arbitrário; internals/fork gerariam acoplamento ao revision | Não adotar sem API pública upstream ou decisão explícita de manter fork |
| Render offscreen e atualizar `RenderImage` | Usa a apresentação GPUI e o enquadramento do daemon já existentes | Readback e cópia GPU→CPU, conversão e upload em toda atualização; torna drag/zoom dependentes de latência do renderer; implementação atual recria device por render | Fallback de integração, não caminho recomendado para navegação contínua |
| Widget/engine de terceiros com loop próprio | Pode trazer controles e render prontos | Outro runtime, outra propriedade de GPU e maior superfície de dependências; integração de input/layout ainda necessária | Não justificado para este PoC |

## PoC e recursos

O PoC de `studio-app`, ativado com `cargo run -p studio-app --no-default-features --features native-viewport-poc --offline`, é deliberadamente isolado do fluxo principal. Usa a cena `Scene::bedroom()` compartilhada com o engine e projeta uma visualização wireframe CPU em um frame BGRA exibido por `ImageFrame` no GPUI. Não chama o daemon nem representa o renderer final. A seleção 2D é feita por teste ponto-em-triângulo na geometria projetada; não há teste de oclusão. O PoC demonstra o fluxo visual de navegação/seleção, mas não compartilhamento GPU, rasterização acelerada ou desempenho de produção.

Na verificação visual Windows desta investigação, a janela abriu, exibiu 644 triângulos e 9 materiais; arrastar orbitou e a roda mudou o zoom. Um clique selecionou `Triangle #238 · material 4` e destacou a face. Shift+arrastar faz pan e “Ajustar câmera” restaura o enquadramento inicial. A última medição apresentada pelo próprio PoC foi cerca de 12 ms para projetar/desenhar os segmentos dos 644 triângulos. É uma única observação sem warm-up, sem repetição e sem identificação de GPU; não serve para comparar arquiteturas nem afirmar FPS. Resize de janela e comportamento com cenas maiores ainda precisam de teste.

Podem ser reutilizados já: os dados CPU da cena, contagens de triângulos/materiais e IDs lógicos; no daemon, o registro de cena e o render final continuam independentes. Não há reutilização segura, neste momento, de `wgpu::Buffer`, texture ou device entre GPUI e daemon. Mesmo dentro de um processo, seria necessário um dono comum de device/queue. Entre processos, handles compartilhados, sincronização e formatos dependem do backend nativo; o protocolo TCP atual não define essa propriedade.

## Donos e decisões pendentes

| Pendência | Responsável | Decisão necessária | Como verificar |
|---|---|---|---|
| Câmera e geometria autoritativas | Dev A + Dev B | Definir conversão estável de `Scene` legado para `SceneDocument`/viewport, unidades e eixos | Mesma fixture produz orientação, limites e seleção conhecidos nos dois caminhos |
| Surface nativa e composição GPUI | Dev A (GPU) + Dev B (UI) | Investigar API pública upstream, janela filha ou apresentação via pixels; decidir custo de fallback | Spike de resize, DPI, foco e fechar janela em Windows e um backend adicional |
| Device e recursos residentes | Dev A | Definir propriedade de `Instance`/adapter/device e longevidade do cache | Capturar alocações/recriações sob drag e medir VRAM; confirmar device único por sessão |
| Sincronização de cena/câmera/frame | Dev A + Dev B | Definir snapshots/versionamento e descarte de frames obsoletos | Importar cena durante interação e verificar que nenhum frame antigo sobrescreve a nova |
| Contrato de transporte | Dev A | Avaliar se bytes CPU continuam suficientes ou se será preciso transporte compartilhado específico de plataforma | Medir custo de cópia com resolução e frequência definidas; qualquer mudança de contrato requer revisão conjunta |
| Importação SketchUp real | Dev B + ambiente de SketchUp | Validar exportação real e conversão para a representação escolhida | Fixture exportada pelo aplicativo e teste visual com hierarquia/material/câmera |

## Recomendação provisória

Recomendo manter uma arquitetura híbrida: o viewport de navegação deve ter um renderer interativo nativo independente com cena/câmera CPU-owned, enquanto `render-daemon` continua responsável pelo render final. Compartilhar os dados validados da cena e IDs é viável conceitualmente; compartilhar buffers GPU não é viável no desenho atual e não deve ser presumido. O viewport independente tem a melhor hipótese de latência durante orbit/pan/zoom, mas esta PoC CPU não compara latência com um modo interativo wgpu. Não há dados suficientes para afirmar qual alternativa usa menos CPU/GPU ou memória. Antes de escolher apresentação integrada no GPUI, deve-se resolver o spike de surface/composição. Não duplicar a representação canônica: uma conversão com dono definido deve alimentar as duas visualizações.

## Critérios de avaliação

Usar a mesma cena `bedroom` e depois uma exportação real de SketchUp. Registrar modelo de GPU, backend, driver, resolução da janela, escala DPI, vsync e tamanho da cena. Medir três execuções depois de aquecimento de 60 s: frame time mediano e p95, FPS, CPU do processo, RAM, VRAM e latência de seleção. Separar tempo de atualização da cena, submissão GPU, readback e composição GPUI. Repetir com aproximadamente 1 mil, 100 mil e 1 milhão de triângulos, se as fixtures estiverem disponíveis. O PoC wireframe não fornece tais medições de renderer; serve para validar a experiência de entrada, layout e navegação.

## Próximos passos

1. Dev B estabiliza input, câmera, seleção, hierarquia e resize no PoC, sem alterar contratos de cena.
2. Dev A faz spike independente de surface/device e mede composição offscreen versus apresentação nativa no Windows; confirma também caminho portátil.
3. Dev A e Dev B comparam ambos usando a mesma fixture e critérios acima; só então escolhem uma fronteira de crate/IPC e propõem eventual mudança de contrato.
4. Manter o daemon como caminho de render final até a decisão; não declarar viewport de produção, SketchUp real ou compartilhamento zero-copy como entregues.

## Referências técnicas

- [GPUI: discussão sobre renderização externa](https://github.com/zed-industries/gpui/issues/11)
- [Demonstração comunitária de composição wgpu](https://github.com/zed-industries/zed/discussions/60572)
- [Proposta comunitária de integração de compositor](https://github.com/zed-industries/zed/discussions/66371)
- [wgpu `TextureView`](https://docs.rs/wgpu/latest/wgpu/struct.TextureView.html) e [wgpu `Surface`](https://docs.rs/wgpu/latest/wgpu/struct.Surface.html)
