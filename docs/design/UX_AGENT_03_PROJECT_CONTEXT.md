# UX-AGENT-03 — Projetos com Múltiplas Conversas e Contexto Compartilhado

**Data:** 2026-12-15  
**Referência obrigatória:** `docs/architecture/NEXORA_BANK_POLICY.md` (`V022__chat_session_bindings.sql`).

---

## 1. Arquitetura de Persistência (Sem Migrations Necessárias)

A inspeção do schema e do backend Rust confirmou que o modelo de dados já suporta **N conversas independentes por projeto**:

1. **Tabela `projects` & `chat_sessions` (`V022__chat_session_bindings.sql`):**
   - `chat_sessions.scope_kind IN ('global', 'project', 'bot')`
   - `chat_sessions.project_id TEXT REFERENCES projects(id) ON DELETE SET NULL` (relação **1:N**; não há restrição `UNIQUE` em `project_id`).
   - `chat_sessions.allow_global_read INTEGER NOT NULL DEFAULT 0`
   - Triggers (`trg_chat_sessions_binding_insert_check`, `trg_chat_sessions_binding_immutable`) impedem alteração posterior de `scope_kind`, `project_id` ou `bot_id`.
2. **Criação e Recuperação de Sessões:**
   - Criar uma nova conversa dentro de um projeto chama `sessionsApi.create({ projectId })`, gerando um novo `sessionId` com `scopeKind = 'project'` e histórico próprio em `chat_messages`.
   - Criar uma conversa dentro do projeto **nunca** cria um novo projeto.
   - Sessões antigas permanecem `scopeKind = 'global'` sem inferência automática de projeto.

---

## 2. Contexto Compartilhado Autorizado via ContextEngine & NEXORA

Em `crates/auradesk/src/ipc/agents.rs` (`build_agent_memory_scope`), toda execução vinculada a uma sessão de projeto passa por `BankAuthorizer::scope_for_session` e `NexoraMemoryAdapter`:

| Camada de Contexto | Escopo / Bank | Regra de Acesso |
|---|---|---|
| **Histórico da sessão atual** | `chat_messages` filtradas por `session_id` | Isolado por conversa; cada chat do projeto mantém seu próprio histórico |
| **Memória compartilhada do projeto** | `project:<id>` | Todos os chats vinculados ao mesmo `project_id` consultam e retêm fatos autorizados nesse bank via API NEXORA |
| **Memória global autorizada** | `aura-main` | Somente leitura quando `allow_global_read = 1` na sessão |
| **Memória específica de agente** | `bot:<slug>` | Exclusiva de sessões `scope_kind = 'bot'` (`agent_bots.hindsight_bank`) |

### Garantias de Isolamento Preservadas
- **Recuperação seletiva:** o `ContextEngine` recupera memórias relevantes com proveniência (`bank_id`) — **nunca** copia históricos brutos de outros chats para o prompt.
- **Zero acesso cruzado entre projetos:** `BankAuthorizer` valida o vínculo no SQLite; uma sessão de `Projeto A` jamais acessa `project:<id_B>`.
- **Sem criação automática de banks:** nenhuma leitura/escrita cria banks fora da política explícita.
- **Sem acesso direto ao PostgreSQL do NEXORA:** toda comunicação passa pela API do NEXORA (`NexoraMemoryAdapter`).

---

## 3. Organização Hierárquica na UI (`AuraChatSidebar.tsx`)

Implementada a árvore expansível/recolhível na aba **Todos** e na aba **Projetos**:

```text
Projetos / Workspaces
  ▾ Projeto A                         [3]  [+]
      Contexto compartilhado · project:<id>
      ├─ Chat 1 (ativo)
      ├─ Chat 2
      ├─ Chat 3
      + Nova conversa
  ▸ Projeto B                         [1]  [+]
```

- **Expandir / Recolher:** estado persistido em `localStorage` (`auradesk_expanded_projects_v1`), com expansão automática para o projeto da sessão ativa, filtro selecionado ou busca ativa.
- **Sem duplicação de elementos no DOM:** sessões exibidas dentro de um projeto expandido são filtradas da lista plana inferior (`flatSessions`), mantendo `data-testid` único por sessão.
- **Separação estrita:**
  - Aba **Comum** (`aura-project-general`): exibe apenas conversas comuns (`scopeKind === 'global'` sem vínculo de projeto).
  - Aba **Agentes** (`aura-tab-agents`): exibe apenas sessões e launchers de agentes (`scopeKind === 'bot'`).
- **Ações por conversa:** seleção imediata, renomeação inline e arquivamento reversível (sem exclusão permanente).

---

## 4. Atualização UX-AGENT-04 — Validação Real com Agent Engine + API NEXORA (`127.0.0.1:8919`)

Teste de integração real executado em `crates/auradesk/tests/nexora_live_project_isolation.rs` (`cargo test --package auradesk --test nexora_live_project_isolation -- --ignored --nocapture`, **1 passed, 0 failed** em `5.18s`), usando `Db::open_in_memory()` e API HTTP oficial do NEXORA (sem acesso direto ao PostgreSQL e sem alterar `aura-main` ou dados de produção):

- **Bancos de teste identificáveis provisionados via `PUT /v1/default/banks/{bank_id}`:**
  - Projeto X (`UX04-TEST-PROJ-X`): `project:9322c928-8680-4d1e-b7b1-c4c6ebdd413b`
  - Projeto Y (`UX04-TEST-PROJ-Y`): `project:e0bfb629-db7f-4b4d-a88b-719746a552f2`
- **Fluxo comprovado:**
  1. **Chat A (Projeto X):** reteve `"UX04-SENTINEL-HELIOS-7443: No Projeto X, o servico Helios opera no protocolo Quasar-7 na porta 7443."` via `NexoraMemoryAdapter::retain_item` (`operation_id=8b1e48bb-7e15-48f1-8a4a-2bbfdeb41d11`, `OutboxState::Completed`).
  2. **Chat B (Projeto X, histórico vazio):** recuperou `"No Projeto X, o serviço Helios opera no protocolo Quasar-7 na porta 7443."` de `project:9322c928-8680-4d1e-b7b1-c4c6ebdd413b` via `recall_with_provenance` e recebeu o bloco `[HISTORICAL_MEMORY` no `AgentLoop` (`ContextEngineService`) sem copiar histórico bruto do Chat A.
  3. **Chat C (Projeto Y):** não recuperou nenhum fato de Projeto X em `bank_y` e teve leitura cruzada em `bank_x` bloqueada por `BankAuthorizer` (`CoreError::Validation`).
  4. **Isolamento Global ↔ Projeto:** sessão global foi bloqueada de acessar `bank_x`, e sessão de projeto (`allow_global_read=false`) foi bloqueada de acessar `aura-main`.
- **Limpeza:** os dois bancos de teste identificáveis não foram removidos automaticamente; aguardam autorização explícita para remoção via `DELETE /v1/default/banks/{bank_id}`.
