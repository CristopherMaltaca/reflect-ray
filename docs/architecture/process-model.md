# Modelo de processos

O studio-app supervisionará o daemon e tratará interface, configuração e apresentação. O render-daemon tratará filas, GPU, reconstrução e cancelamento. Hoje a UI usa mock em processo e o daemon oferece CLI. A comunicação real ainda não existe. A importação local do `scene.json` termina no estado do `studio-app`: ela não registra a cena no daemon nem alimenta o pedido de renderização, que ainda usa o identificador mock `mock-scene`.

O mock de UI enfileira eventos previsíveis e não executa renderização. Na conclusão, o viewport pode mostrar a prévia local de demonstração. `FrameReady` contém somente metadata, sem bytes de imagem; a entrega de pixels reais permanece pendente.

```mermaid
sequenceDiagram
    participant UI as studio-app
    participant D as render-daemon futuro
    UI->>D: handshake de versão
    D-->>UI: Ready
    UI->>D: Start e referência de cena
    D-->>UI: Progress e FrameReady
    D-->>UI: Completed
```

O transporte deverá ser bidirecional, verificar versões, impor limites de mensagens antes da alocação, validar dados e restringir o acesso ao usuário local. Na desconexão, o supervisor deverá sinalizar falha, descartar resultados antigos por RenderId e reiniciar sob política limitada. Cancelamento é cooperativo e um trabalho cancelado não deve publicar novos resultados válidos.

Named Pipes oferecem controle de acesso no Windows. Unix Domain Sockets oferecem permissões de arquivo em Unix. TCP local é portátil, mas requer autenticação local e proteção contra conexões de outros usuários. A escolha fica pendente até definir plataformas e requisitos de segurança. Nenhuma destas opções foi implementada.
