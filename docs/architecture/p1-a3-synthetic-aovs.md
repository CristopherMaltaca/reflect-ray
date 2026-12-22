# P1-A3 — AOVs sintéticos

> Histórico do marco P1-A3. A geração de chart abaixo foi substituída pela implementação scene-aware em `docs/architecture/p2-c-scene-aware-cpu-render.md`.

O MockRenderer gera um chart para testes de viewport e transporte. Não representa a geometria nem uma renderização física da cena. A entrada Scene continua sendo validada; request fornece a resolução. Beauty, Albedo e Normals compartilham o mesmo mapeamento espacial e a ordem linear de pixels, com X crescente para a direita e Y crescente de cima para baixo, em linhas row-major.

Albedo contém quatro regiões base, com cores RGB linear constantes por região e alpha 1. Beauty multiplica a cor base por uma iluminação sintética escalar que varia com coordenadas normalizadas e soma ruído de teste com amplitude máxima aproximada de ±0,02, então limita RGB a [0, 1]. O ruído usa hash inteiro fixo de X/Y, sem estado global, RNG, horário ou IDs, e aparece apenas em Beauty. Normals contém vetores matemáticos assinados no intervalo [-1,1], unitários por região, com alpha 1. Não são cores codificadas RGB para visualização.

`Aovs` representa `Vec<[f32;4]>` e não declara espaço de cor. Portanto, não há conversão gamma nem tone mapping, e as cores são tratadas como valores lineares locais do teste. Os buffers são RGBA32F por elemento. O contrato não inclui Depth.

As propriedades por pixel são calculadas uma vez e usadas nos três canais. São alocados somente os três vetores de saída, sem buffers temporários completos. `MAX_MOCK_PIXELS` permanece 1.048.576, que limita o payload dos três buffers RGBA32F a 48 MiB, além do overhead do allocator. O produto width×height é verificado antes da alocação. Dimensões inválidas ou acima do limite retornam erro estruturado.

Os testes cobrem variação espacial, determinismo, coerência de albedo, normais finitas e unitárias, imagens mínimas e não quadradas, overflow e limite de dimensão. O mock continua exclusivamente CPU, não usa a cena para definir o padrão e não implementa ruído físico de Monte Carlo, iluminação real, Depth ou integração com denoiser.
