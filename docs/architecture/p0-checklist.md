# Checklist P0

- Workspace e nove crates existentes — implementados, grafo local sem ciclos.
- SceneGraph portátil e IDs — implementados, preservando o formato MVP. Conversão de cenas legadas está pendente.
- Comandos, eventos, configurações e estados — contratos e validações básicos implementados. Handshake e transporte são futuros.
- Metadados de frame — implementados com validação de stride e tamanho. Memória compartilhada é futura.
- Arquitetura de processos e ADRs — documentados. O app ativo ainda usa mock em processo.
- Testes dos contratos — implementados sem GPU. O teste da cena é uma referência mínima em código.
- Ownership e roteiro — documentados. Revisão conjunta de contratos compartilhados exigida.
- Preservação do MVP — renderer, denoiser, CLI e scripts preservados. O viewport legado não está conectado à UI ativa, situação preexistente.
- IPC real, inferência, BVH e Shared Memory — adiados intencionalmente para etapas futuras.
- Formatação, compilação, testes e clippy — executados com sucesso no Windows. Cargo tree foi verificado offline.
