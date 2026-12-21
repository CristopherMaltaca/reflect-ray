# ADR 2 - Separação em processos

Status: aceito para P0, implementação de transporte futura quando aplicável.

## Contexto

O projeto precisa de fronteiras explícitas para dois desenvolvedores e processos.

## Decisão

Planejar studio-app e render-daemon independentes, com mock atual.

## Alternativas consideradas

Threads no mesmo processo.

## Consequências

Isolamento futuro requer IPC e supervisão.
