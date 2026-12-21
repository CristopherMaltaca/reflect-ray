# Scene graph

`SceneGraph` é o novo contrato portátil. `Scene` e `SceneDocument` existentes permanecem disponíveis e seus formatos não são convertidos automaticamente.

As posições usam metros, espaço destro, Z para cima, X para a direita e Y para frente. O SketchUp usa polegadas internamente e deve convertê-las na ponte. As matrizes usam colunas e vetores-coluna, com transformação local para mundo. A câmera olha para -Z no seu espaço local. O mapeamento para clip space wgpu é responsabilidade do renderer. Cores de materiais e luzes são lineares em primárias sRGB, com alfa linear. UV usa origem no canto inferior esquerdo, U para a direita e V para cima. Importadores devem converter coordenadas de textura conforme a origem do arquivo.

IDs são tipados por recurso. Objetos instanciam geometrias compartilhadas com material e transformação próprios. `validate` verifica IDs únicos e não vazios, índices triangulares e referências a geometria, material e textura. Validação física, recursos externos e conversão do JSON legado ficam para uma etapa posterior. O teste unitário cria uma cena mínima de referência.
