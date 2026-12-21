# ADR 6 - Metadados de imagem independentes

Status: aceito para P0, implementação de transporte futura quando aplicável.

## Contexto

O projeto precisa de fronteiras explícitas para dois desenvolvedores e processos.

## Decisão

Descrever bytes sem ponteiros ou handles no contrato.

## Alternativas consideradas

Incluir handles por plataforma.

## Consequências

Transporte e sincronização são decisões futuras.
