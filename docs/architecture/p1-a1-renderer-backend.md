# P1-A1 — Renderer backend

O crate `path-tracer` publica `RendererBackend`, uma fronteira engine-side para implementations substituíveis. A assinatura recebe `&Scene` e `&RenderRequest` e retorna `Aovs` ou `RenderError`, usando exclusivamente os tipos compartilhados existentes. O backend lê a cena e requisição emprestadas durante a chamada e devolve buffers que possuem seus dados. O chamador mantém a cena viva durante `render`. Transporte e publicação de frames pertencem ao runtime.

A interface não inicializa GPU, não implementa um novo algoritmo, progresso ou cancelamento. Um futuro `GpuRenderer` poderá implementar a trait e delegar à função `render` existente, mantendo o mapeamento de falhas GPU para códigos de erro nesse crate. O daemon segue responsável por orquestração. A trait é síncrona e `Send`, adequada ao uso por worker futuro sem acoplar-se à UI ou runtime.

```rust
use path_tracer::RendererBackend;
use protocol::RenderRequest;
use scene_graph::Scene;

fn execute(backend: &mut dyn RendererBackend, scene: &Scene, request: &RenderRequest) {
    match backend.render(scene, request) {
        Ok(aovs) => println!("{}x{}", aovs.width, aovs.height),
        Err(error) => eprintln!("{:?}: {}", error.code, error.message),
    }
}
```

O teste `backend_can_be_used_behind_trait_and_propagates_errors` valida despacho dinâmico, dimensões de saída e propagação estruturada de erro, sem GPU. `MockRenderer` existente está no crate `render-daemon` e implementa o contrato do daemon, recebendo apenas `RenderRequest`. Ele não pode implementar esta interface de engine sem receber uma cena. Integrar os dois contratos requer mudança coordenada no runtime e fica para uma tarefa posterior. O Core e o daemon não foram modificados nesta etapa.
