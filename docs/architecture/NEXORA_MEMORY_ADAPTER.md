# AuraDesk × NEXORA — Memória First-Class, Identidade, Proveniência e Ciclo de Vida

**Regra fundamental:** *AuraDesk lembra o que está acontecendo. NEXORA lembra o que foi aprendido.*

---

## 1. Fluxo de memória no AuraDesk

```text
AgentLoop / Chamador síncrono (em spawn_blocking ou thread OS)
   │
   ▼ MemoryPort (auradesk-core)
NexoraMemoryAdapter (crates/auradesk/src/nexora/adapter.rs)
   ├── Leitura (recall / recall_episodes / reflect / get_operation_status)
   │      ├─ BankAuthorizer (RequesterIdentity + ExecutionIdentity + BankOwner)
   │      └─ NexoraAsyncBridge (RuntimeHandle::block_on) ─▶ NexoraClient (HTTP async) ─▶ NEXORA
   └── Escrita (retain / retain_item)
          ├─ SecretScanner (auradesk-core)
          ├─ BankAuthorizer (Write)
          └─ NexoraOutboxRepository (SQLite V021: Pending) ─▶ wake channel
                                                                  │
                                                                  ▼
                                                     NexoraOutboxWorker (singleton)
                                                       ├─ POST /memories (async=true, mesmo operation_id) ─▶ Submitted
                                                       ├─ GET /operations/{id} ─▶ Completed (limpa payload) | Failed
                                                       └─ run_cleanup() periódico ─▶ TTL purge (nunca apaga retry_exhausted)
```

---

## 2. Identidade, execução e propriedade de banks (`bank_policy.rs`)

Os contratos diferenciam explicitamente três papéis antes de qualquer chamada ao NEXORA:

- **`RequesterIdentity`**: quem originou o pedido (`User`, `AuraPrincipal`, `Bot { slug }`, `System`).
- **`ExecutionIdentity`**: quem executa o run atual (`AuraPrincipal` ou `Bot { bot_ref }`).
- **`BankOwner`**: quem possui o bank resolvido (`Global`, `Project(id)`, `Bot { bot_id, slug }`).

Regras aplicadas pelo `BankAuthorizer`:
1. **`aura-main` (`BankOwner::Global`):** exige `allow_global_read` / `allow_global_write` explícitos em `BankAccessScope`.
2. **`project:<id>` (`BankOwner::Project`):** valida existência em `projects` e vínculo com `active_project_id`.
3. **`bot:<slug>` / `agent_bots.hindsight_bank` (`BankOwner::Bot`):**
   - Quando `executor == Bot { bot_ref }`: valida `agent_bots` (`enabled == true`, binding válido sem reserva/colisão) e permite **somente** o bank do próprio agente (acesso cruzado entre bots é sempre bloqueado).
   - Quando `executor == AuraPrincipal`: **não possui acesso irrestrito aos banks de bots**; escrita é sempre negada e leitura só é permitida se o bank constar explicitamente em `authorized_shared_bot_reads` e pertencer a um bot válido e ativo.
4. **Vínculo autoritativo de sessão (`V022` / 4E-D):** `ipc::agents::build_agent_memory_scope` exige `session_id` persistido e chama `BankAuthorizer::scope_for_session`, que deriva `BankAccessScope` (`enforce_session_binding = true`) exclusivamente de `chat_sessions` (`scope_kind`, `project_id`, `bot_id`, `allow_global_read`). Toda chamada a `BankAuthorizer::resolve_and_authorize` com `enforce_session_binding = true` revalida o scope contra o SQLite antes de autorizar qualquer bank. Sessões antigas pré-`V022` permanecem `global`.

---

## 3. Proveniência e `bank_id` estrutural no Recall (`adapter.rs`)

- Todo `RecalledMemory` retornado por `recall_with_provenance` preserva `bank_id: Some(bank.bank_id)` estruturalmente (não apenas no título formatado).
- Quando `RecallResultDto.metadata` traz os campos reais de intake do NEXORA (`aura_provenance_kind`, `aura_provenance_confidence`, `aura_memory_kind`), o adapter os extrai com `known = true`.
- Quando esses campos estão ausentes (ex.: revisão `ca2ba748` ou memórias sem metadados Aura), retorna `MemoryProvenance::unknown()` (`known = false`) sem jamais inventar confiança.

---

## 4. Ciclo de vida da Outbox e plano mínimo para integração operacional

- **Proteção contra duplicidade:** `NexoraOutboxWorker::try_start` usa `AtomicBool` (`compare_exchange`) + `RunningGuard` RAII; uma segunda tentativa retorna `CoreError::Conflict`.
- **Limpeza periódica e observabilidade:** o loop dispara `run_cleanup()` a cada `cleanup_interval` (padrão 1h) e expõe `health()` (`running`, `ticks_completed`, `consecutive_errors`, `last_error`, `last_cleanup_report`).
- **Encerramento seguro:** `OutboxWorkerHandle::shutdown().await` sinaliza parada, acorda o loop e aguarda o término da task; operações `pending` e `submitted` sobrevivem intactas em `nexora_retain_outbox` para reconciliação após reinício.

### Estratégia recomendada para a próxima missão (integração no `AppState` / `AgentLoop`)
1. Construir um singleton `Arc<NexoraClient>` + `Arc<NexoraOutboxWorker>` no setup do `AppState` (`crates/auradesk/src/runtime.rs`), iniciando **uma única vez** via `try_start(&app.handle())` e guardando o `OutboxWorkerHandle` para `shutdown()` no evento de saída (`RunEvent::Exit`).
2. Em `crates/auradesk/src/ipc/agents.rs` (`agents_run_with_model`, que já executa dentro de `tauri::async_runtime::spawn_blocking`), montar `BankAccessScope` a partir da sessão/projeto/agente ativo e injetar `NexoraMemoryAdapter` (ligado ao `wake_sender()` do worker) no lugar do `HindsightMemoryAdapter`.
3. Em `ContextEngine`, substituir a gravação direta residual em `LocalMemoryService::retain` (`context_engine.rs:477`) pelo `MemoryPort` injetado.
