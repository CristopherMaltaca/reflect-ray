# Visão geral da arquitetura

Reflect-Ray é organizado como workspace Rust por fronteiras de mudança. O app desktop desenha a interface e fala contratos do `01-core`; o daemon concentra orquestração e chama os backends. O código existente do MVP permanece reconhecível nas camadas de cena, engine e denoiser.

## Camadas

- `01-core`: identificadores, cena compartilhada, mensagens e metadados de frame. Não conhece GPUI, wgpu, ONNX Runtime, OIDN ou APIs do SketchUp. Licensing offline está adiado até existir um contrato de validação.
- `02-engine`: path tracer atual. O shader existente foi mantido; BVH e contexto GPU especializado ainda não têm crates.
- `03-neural`: interface de denoiser, filtro bilateral CPU que já existia e interface para upscaler. O refinador HTTP existente está isolado em `style-refiner` e não é inferência local.
- `04-bridges`: contrato de importação do SketchUp. O exportador Ruby antigo continua em `plugins/sketchup`; a ponte Rust ainda não converte cenas.
- `05-runtime`: daemon CLI mantém geração de cenas e renderização MVP; também contém um backend mock sem GPU.
- `06-ui`: app GPUI de demonstração usa `RenderIpc` com mock em processo e não depende de engine ou neural.

A auditoria encontrou `bedroom_scene.json`, os scripts Ruby ativos na raiz (`sketchup_exporter.rb` e `sketchup_bedroom_test.rb`) e `.env.example` para o refinador HTTP. `plugins/sketchup` contém apenas placeholders da estrutura e ainda não substitui os scripts existentes. `assets` e `models` não tinham conteúdo além de `.gitkeep`; não foram encontrados testes de integração pré-existentes.

O formato `Scene` existente continua sendo o formato JSON MVP (triângulos, esferas e um sol). `SceneDocument` e os tipos PBR novos são contratos para migração incremental, não uma conversão automática dos arquivos existentes.

## Fluxo planejado

```mermaid
flowchart LR
  UI[studio-app] -->|comandos futuros| Runtime[render-daemon]
  Runtime --> Engine[path-tracer]
  Engine -->|beauty e AOVs| Neural[denoiser e upscaler]
  Neural --> Runtime
  Runtime -->|frames futuros| UI
```

A ligação entre processos ainda é planejada. O app ativo usa um mock em processo e não executa o pipeline de renderização. O CLI legado usa renderer e denoiser existentes.
