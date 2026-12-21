# Regras de dependência

## Grafo permitido

```text
studio-app ──> scene-graph, protocol
render-daemon ──> protocol, scene-graph, path-tracer, denoiser
protocol ──> scene-graph
path-tracer ──> protocol, scene-graph, wgpu
denoiser ──> protocol
upscaler ──> protocol
sketchup-bridge ──> scene-graph
style-refiner ──> bibliotecas de imagem/HTTP (isolado; sem dependência da UI)
```

`01-core` não pode depender de camadas de runtime, GPU, UI, modelos ou formatos privados de plugins. `06-ui` não importa `02-engine` ou `03-neural`; comandos e eventos passam por `01-core/protocol`. `render-daemon` é o ponto de composição dos backends. Dependências entre crates devem ser adicionadas pelo manifest do crate consumidor, usando versões compartilhadas da raiz quando forem dependências externas comuns.

`Cargo.lock` fixa o grafo resolvido para os executáveis. Licensing offline, contexto GPU especializado e BVH foram adiados: não há crates vazios para reservar esses nomes. Criar um crate quando houver uma interface ou implementação revisável.
