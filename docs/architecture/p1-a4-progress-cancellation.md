# P1-A4 — Progresso e cancelamento

O Engine expõe `CancellationToken`, clonável e compartilhável entre threads, e `EngineProgress`, contendo RenderId, fração e unidades concluídas/totais. `RendererBackend::render` permanece compatível. Implementações podem sobrescrever `render_controlled`; a implementação padrão verifica cancelamento inicial, executa `render` e emite progresso completo.

O MockRenderer verifica cancelamento antes da validação/alocação, novamente após validar limite e entre linhas. Emite um snapshot por linha, monotônico, com fração entre zero e um e RenderId da requisição. Cancelar dentro de callback interrompe na próxima verificação. O retorno é erro `InternalError` com mensagem de cancelamento porque o contrato compartilhado ainda não possui categoria Cancelled para erros do backend. AOV parcial é descartado por ownership local e nunca retornado como sucesso.

Para usar, crie um token por trabalho e passe uma cópia ao controlador que solicita cancelamento. Forneça callback que consome `EngineProgress`; ignore-o com callback vazio se não precisar dos dados. O daemon poderá futuramente traduzir snapshots em eventos de protocolo e sinalizar o token ao receber Cancel, sem transferir a responsabilidade de ciclo de vida para o Engine.

O processamento e os resultados permanecem determinísticos. O limite de 1.048.576 pixels não muda. Cancelamento cooperativo é verificado por linha, portanto uma linha em andamento termina antes de observar a solicitação. Não há integração com daemon, IPC, GPU ou processamento neural.
