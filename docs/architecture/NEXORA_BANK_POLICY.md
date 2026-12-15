# Decisão Arquitetural — Banks Dinâmicos por Agente (NEXORA × AuraDesk)

> **Status:** Aprovado na arquitetura da Fase 1.
> **Cronograma de implementação:** o Incremento 2 (`SecretScanner` + evolução aditiva do `MemoryPort`) permanece fechado e inalterado. A resolução e autorização efetiva de banks será implementada no **Incremento 4**, junto ao `NexoraMemoryAdapter`.

---

## 1. Categorias oficiais de memória

O AuraDesk adota três categorias explícitas de `bank_id` no NEXORA:

1. **`aura-main`**: memória global do usuário (preferências, contexto pessoal transversal).
2. **`project:<id>`**: memória isolada de projeto, vinculada ao registro correspondente na tabela `projects`.
3. **`bot:<slug>`**: memória especializada de cada agente/perfil criado dinamicamente pelo usuário.

A fonte de verdade da associação entre um agente e seu bank especializado é a coluna **`agent_bots.hindsight_bank`** (`crates/auradesk-core/migrations/V014__agents_skills_mcp_bots.sql`).

---

## 2. Regras obrigatórias de isolamento e segurança

1. **Não hardcodar agentes ou especialidades:** perfis (ex.: financeiro, vibe coder, editor de vídeo ou qualquer especialidade definida pelo usuário) são dados dinâmicos em `agent_bots` / `agent_skills`, nunca variantes fixas no código.
2. **Não criar banks automaticamente sem política explícita:** a criação de um bank no NEXORA (`PUT /v1/default/banks/{bank_id}`) exige política explícita de provisionamento; nenhuma operação de leitura/escrita deve criar banks arbitrários por efeito colateral.
3. **Não confiar apenas no `slug` recebido pelo frontend:** qualquer identificador vindo da UI ou IPC deve ser resolvido contra o catálogo persistido no backend.
4. **Validar a associação agente–bank no backend:** o backend resolve e valida `agent_bots.hindsight_bank` antes de construir a allowlist da execução e confirma que o `bank_id` retornado pelo NEXORA coincide com o solicitado.
5. **Impedir acesso cruzado entre agentes:** uma execução vinculada a `bot:<slug_a>` não pode ler nem gravar em `bot:<slug_b>`.
6. **Compartilhamento controlado com memória global ou de projeto:** o acesso conjunto a `aura-main` ou `project:<id>` durante a execução de um agente só ocorre quando explicitamente autorizado na política da sessão/execução, rotulando cada evidência com seu `bank_id` de origem.
7. **Preservar a configuração de banks existente:** banks e registros pré-existentes permanecem intactos; nenhuma limpeza ou migração destrutiva deve ser aplicada.
8. **Não alterar o mapa galáctico:** o mapa de memória existente continua consumindo os dados do NEXORA sem modificações na visualização ou contratos de UI.

---

## 3. Escopo entre incrementos

| Incremento | Escopo |
|---|---|
| **Incremento 2** *(concluído, fechado)* | `SecretScanner`, evolução aditiva do `MemoryPort`, contratos de domínio e testes de compatibilidade. Sem `NexoraMemoryAdapter` e sem allowlist HTTP. |
| **Incremento 3** *(aguardando autorização)* | `NexoraClient` HTTP centralizado + DTOs OpenAPI 1.3.0. |
| **Incremento 4** *(futuro)* | `NexoraMemoryAdapter` + resolução/autorização efetiva de `aura-main`, `project:<id>` e `bot:<slug>` via `agent_bots.hindsight_bank`. |

---

## 4. Vínculo Persistente de Sessões (`V022__chat_session_bindings.sql` — Incremento 4E-D)

Para impedir que uma sessão troque livremente de projeto ou agente entre turnos ou receba contexto não autorizado pelo cliente:

1. **Schema autoritativo em `chat_sessions` (`V022`):**
   - `scope_kind TEXT NOT NULL DEFAULT 'global' CHECK (scope_kind IN ('global', 'project', 'bot'))`
   - `project_id TEXT REFERENCES projects(id) ON DELETE SET NULL`
   - `bot_id TEXT REFERENCES agent_bots(id) ON DELETE SET NULL` (armazena sempre o **`agent_bots.id` canônico persistido**, nunca apenas o `slug` mutável)
   - `allow_global_read INTEGER NOT NULL DEFAULT 0 CHECK (allow_global_read IN (0, 1))`
2. **Imutabilidade no SQLite e no Domínio:**
   - Triggers (`trg_chat_sessions_binding_insert_check` e `trg_chat_sessions_binding_immutable`) impedem inconsistência (`global` com `project_id`/`bot_id`) e alteração posterior de `scope_kind`, `project_id` ou `bot_id`.
   - `ChatService::update_session` nunca altera esses campos.
3. **Resolução autoritativa de identidade e `BankAccessScope`:**
   - `ipc::agents::build_agent_memory_scope` exige `session_id` válido e delega para `BankAuthorizer::scope_for_session`.
   - `BankAuthorizer::resolve_and_authorize` revalida a associação contra o SQLite sempre que `enforce_session_binding = true`.
   - Tentativa de usar `session_id` inexistente, trocar `project_id` ou `bot_ref`, ou adulterar `BankAccessScope` falha explicitamente (`NotFound` / `Validation`) antes de qualquer operação de memória.
   - Se o projeto ou agente associado for removido (`ON DELETE SET NULL`), `scope_kind` permanece `'project'`/`'bot'` com referência nula e o backend **falha fechado** (nunca degrada silenciosamente para `global`).
4. **Compatibilidade com sessões legadas:**
   - Sessões existentes antes da `V022` recebem `scope_kind = 'global'`, `project_id = NULL`, `bot_id = NULL`, `allow_global_read = 0`, sem inferência automática a projetos ou bots.
