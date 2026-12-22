# P1-A2 — Mock Renderer do Engine

`path_tracer::MockRenderer` implementa a interface `path_tracer::RendererBackend` como backend CPU determinístico para validar o contrato do Engine. Ele valida a cena MVP com `Scene::validate`, valida `RenderSettings` pelo método compartilhado do Core e retorna `Aovs` próprios. Não interpreta geometria, material, câmera ou identificadores da requisição, e não representa uma imagem renderizada da cena.

A chamada pública é `render(&mut self, scene: &Scene, request: &RenderRequest) -> Result<Aovs, RenderError>`. A cena e a requisição são emprestadas até o retorno. O resultado possui os vetores. Cada pixel usa RGBA de `f32`. Beauty é `[0.18, 0.18, 0.18, 1.0]`, albedo é `[0.5, 0.5, 0.5, 1.0]` e normal é `[0.0, 0.0, 1.0, 1.0]`. O contrato atual `Aovs` inclui esses três buffers e não contém Depth.

As dimensões zero e configurações inválidas retornam `InvalidSettings`. A quantidade de pixels é multiplicada com `checked_mul` antes da alocação. `MAX_MOCK_PIXELS` limita o total a 1.048.576 pixels. Com três buffers RGBA32F, a alocação fica limitada a 48 MiB de payload, além de overhead do allocator. Pedidos que ultrapassem o limite são recusados antes de criar vetores. Falhas de validação de cena retornam `InvalidScene`.

Testes cobrem despacho por `dyn RendererBackend`, dimensões e comprimentos dos buffers, valores, determinismo, dimensões inválidas, pedido excessivo, overflow de produto e cena inválida. O doctest demonstra instanciação e chamada. Todos funcionam sem GPU.

O `MockRenderer` de `render-daemon` emite eventos Accepted, Progress e Completed e testa a orquestração do daemon. O mock deste crate testa processamento e resultados `Aovs`. Eles têm objetivos distintos. O daemon atual implementa `protocol::RendererBackend` e não é consumidor desta interface de Engine. Uma adaptação futura deverá compor o mock do Engine por trás do contrato runtime, passar a cena já resolvida e mapear erros, preservando eventos e controle do trabalho no daemon. Essa integração não foi feita no P1-A2 e pertence à etapa de integração posterior. Não houve alteração no Core, daemon ou outros crates nesta tarefa.

A futura implementação GPU pode implementar a mesma trait, usar os dados emprestados durante a chamada, entregar buffers `Aovs` com ownership próprio e mapear falhas do dispositivo para `RenderError`. Não há inicialização de GPU, transporte de pixels, progresso, cancelamento, profundidade ou geração simulada avançada neste mock.
