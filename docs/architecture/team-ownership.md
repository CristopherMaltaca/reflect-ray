# Responsabilidade da equipe

- **Dev A — engine e neural:** `02-engine` e `03-neural`. Mantém formatos GPU e runtimes de modelos encapsulados, implementa backends e mede desempenho. Publica alterações de contrato propostas em `01-core` por revisão conjunta.
- **Dev B — interface e integrações:** `06-ui` e `04-bridges`. Mantém GPUI fora do core, consome apenas protocol/core e converte formatos de software 3D por importadores isolados.
- **Integração compartilhada:** `01-core` define contratos; `05-runtime` compõe engine, neural e IPC. Mudanças nesses diretórios devem ser pequenas e discutidas pelos dois domínios antes de alterar mensagens públicas.

Arquivos de ownership recomendados para branches paralelas: Dev A evita mudanças em `06-ui` e `04-bridges`; Dev B evita alterações internas em `02-engine` e `03-neural`. Ambos podem propor contratos em `01-core` e revisar `05-runtime` em conjunto.

## Responsabilidades e contratos

Dev A responde por gpu-context, accel-bvh, path-tracer, shaders, denoiser, upscaler e style-refiner. Ele consome SceneGraph, RenderSettings e os metadados de frame e lidera requisitos de geometria, renderização e buffers. Dev B responde por studio-app, sketchup-bridge e plugins/sketchup, consome SceneGraph e o protocolo e lidera requisitos de integração, comunicação e consumo de resultados. Licensing, scene-graph, protocol, render-daemon e testes de integração são compartilhados. Toda alteração de contrato compartilhado requer revisão dos dois desenvolvedores. Crates futuros ainda não existem necessariamente.
