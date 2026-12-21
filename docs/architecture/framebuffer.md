# Framebuffer

`FrameBufferMetadata` identifica trabalho, frame, sequência, tipo, dimensões, formato, espaço de cor, stride e tamanho total. `validate` exige dimensões não nulas, stride suficiente e tamanho igual a stride vezes altura, usando multiplicação verificada. Os bytes e o mecanismo de transporte ficam separados dos metadados. Beauty, Albedo, Normals, Depth, Denoised e Upscaled são tipos conceituais, com formatos RGBA disponíveis.

Em memória compartilhada futura, o daemon possui o buffer até publicar uma geração completa por sincronização explícita. O consumidor reconhece a geração antes de liberar ou reutilizar o buffer. O protocolo deve validar capacidade e tamanho antes de mapear, manter o recurso vivo até liberação ou desconexão e impedir leituras parciais. Handles são específicos do transporte e não pertencem aos metadados portáveis. Nenhuma memória compartilhada foi implementada.
