# NEXORA Retain Outbox — Política de Persistência, Recuperação e Limpeza

## 1. Migration (`V021__nexora_retain_outbox.sql`)

A tabela operacional `nexora_retain_outbox` foi introduzida na migration **`V021__nexora_retain_outbox.sql`** (em vez de `V020` porque `V020__chat_reasoning_content.sql` já estava ocupada no repositório).

Ela armazena **exclusivamente estado operacional de entrega** para `POST /v1/default/banks/{bank_id}/memories` (`async = true` + `operation_id`), nunca substituindo o NEXORA nem gravando em `local_memories`.

---

## 2. Máquina de estados e imutabilidade do UUID

Estados permitidos:
- `pending`: operação persistida antes de qualquer envio ou aguardando retry (`next_retry_at`).
- `submitted`: HTTP `POST /memories` aceitou a operação assíncrona. **Aceito ≠ persistido.**
- `completed`: `GET /v1/default/banks/{bank_id}/operations/{operation_id}` confirmou conclusão no NEXORA.
- `failed`: falha terminal, obrigatoriamente classificada em `failure_kind`:
  - `permanent`: erro não recuperável (ex.: payload inválido, `401`, `409`, bank negado).
  - `retry_exhausted`: tentativas transitórias esgotadas sem confirmação de entrega.

**Regra de UUID:** o `operation_id` (UUID v4) é gerado ou validado **uma única vez** no `enqueue` e **nunca é alterado ou regenerado** em retries, reconciliações ou recuperação manual.

---

## 3. Política de payload (obrigatória)

| Estado | `failure_kind` | `payload_json` | Metadados | Ação permitida |
|---|---|---|---|---|
| `pending` | `NULL` | **Preservado** | Preservados | Retry com o mesmo `operation_id` |
| `submitted` | `NULL` | **Preservado** | Preservados | Reconciliar via `GET /operations/{id}` |
| `completed` | `NULL` | **Removido (`NULL`) imediatamente** | Preservados até TTL | Purge automático pós-TTL |
| `failed` | `permanent` | Preservado inicialmente | Preservados | Descarte controlado (`discard_failed_payload`) ou purge pós-TTL |
| `failed` | `retry_exhausted` | **Preservado indefinidamente** | Preservados | Somente recuperação manual (`requeue_for_manual_recovery`, mantendo o mesmo UUID) |

O repositório rejeita (`CoreError::Conflict`) qualquer tentativa de descartar payload de uma operação `pending`, `submitted`, `completed` ou `failed (retry_exhausted)`.

---

## 4. Recuperação após crash ou reinicialização

Ao reiniciar o AuraDesk, `NexoraOutboxRepository::load_recovery_plan(now, limit)` retorna três filas ordenadas por `created_at ASC`:
1. `submitted_in_flight`: operações que já tinham sido aceitas antes do crash; devem ser consultadas em `GET /operations/{id}` usando o mesmo `operation_id`. Se o servidor desconhecer (`404`) ou relatar erro transitório, `record_retryable_failure` retorna a linha para `pending` mantendo o UUID original.
2. `pending_due`: operações com `next_retry_at IS NULL OR next_retry_at <= now`, reenviadas com o **mesmo `operation_id`**.
3. `retry_exhausted_manual`: operações preservadas com payload intacto para revisão/reenvio manual explícito (`requeue_for_manual_recovery`), sem perda silenciosa.

---

## 5. Política de limpeza (`OutboxCleanupPolicy` / `purge_expired`)

Valores padrão:
- `completed_retention_days`: **7 dias** após `completed_at`.
- `permanent_failed_retention_days`: **30 dias** após `updated_at`.

Operações em `pending`, `submitted` e `failed (retry_exhausted)` **nunca** são removidas automaticamente pela limpeza.
