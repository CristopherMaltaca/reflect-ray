# P2-C — Render CPU sensível à cena

O backend legado `path_tracer::MockRenderer` deixou de emitir o chart sintético P1-A3. A API e os controles cooperativos são mantidos. O backend agora gera câmera pinhole a partir de `Scene.camera`, intersecta triângulos e esferas, e produz Beauty, Albedo e Normals correlacionados espacialmente.

Beauty usa o `samples_per_pixel` solicitado, amostragem determinística baseada em coordenadas, seed, amostra e rebote, céu com contribuição direcional do sol e até quatro rebotes. Materiais tipo 0 recebem iluminação difusa e ambiente, tipo 1 reflete e tipo 2 refrata/reflete. Shadow rays dão oclusão direta básica. Albedo é a cor do material no primeiro hit, sem iluminação. Normals é normal unitária assinada do primeiro hit. Pixels sem geometria usam céu em Beauty e albedo/normal zero.

O limite anterior de 1.048.576 pixels continua valendo. Cancelamento é consultado antes das alocações e entre linhas. Progresso segue por linha e mantém o RenderId. Os buffers são RGBA32F. Nenhum contrato compartilhado foi alterado.

O Studio usa 4 spp para manter o MVP responsivo. O backend respeita o valor de spp da solicitação. Interseção percorre primitivas linearmente e não tem BVH, portanto cenas densas e resoluções altas podem ficar lentas. A aproximação de vidro usa um índice fixo e não implementa dispersão, Fresnel ou absorção volumétrica. O modelo da cena ainda oferece uma câmera única.

Testes cobrem a cena Cornell, AOVs de primeiro hit, determinismo, alteração de material e câmera, dimensões e cancelamento.
