# Auditoria Geral de Arquitetura e Qualidade — AuraDesk & NEXORA

**Data da auditoria:** 2026-12-15  
**Escopo:** Estado atual do workspace `/home/ragton/Projetos/auradesk` (commit base `main` `2aac694` + delta local não commitado referente a ADR-0017, UX-AGENT-08 e ADR-0018) e integração com `/home/ragton/Projetos/hindsight-auradesk` (NEXORA).  
**Modo de execução:** Exclusivamente leitura e inspeção de código, documentação e execução de testes não destrutivos. Nenhuma alteração de código, schema, banco de dados, Nix Flake ou repositório Git foi aplicada.

---

## 1. Resumo executivo

O ecossistema **AuraDesk / NEXORA** apresenta uma base arquitetural **acima da média em organização de domínio, isolamento de segurança de memória e disciplina de contratos em Rust** (`crates/auradesk-core` desacoplado de Tauri/React, política rígida de banks `V022` com triggers imutáveis no SQLite, zero acesso direto ao PostgreSQL do NEXORA, Outbox durável para `Retain` e isolamento real de `SecretStore` fora do SQLite).

Entretanto, a evolução rápida em entregas incrementais recentes (ADR-0016, ADR-0017, UX-AGENT-08 e ADR-0018) produziu **cinco fendas arquiteturais concretas** que precisam ser reconhecidas antes de prosseguir para a **ADR-0019** (aposentadoria controlada das configurações legadas):

1. **Coexistência de duas fontes de verdade de IA:** o runtime novo (`agents_run_with_model` → `ProviderRuntimeResolver` → `ai_providers` + `SecretStore`) convive com o caminho legado (`ai_provider_status` e `hermes_chat_send` → `crates/auradesk/src/ai.rs::resolve_provider` → `settings.ai.*`), e o próprio frontend (`AuraChatPanel.tsx`) ainda grava em `settings` (`ai.provider` / `ai.model`) para manter o status sincronizado.
2. **Catálogo de capacidades da ADR-0018 ainda efêmero:** `provider_list_models` persiste apenas `Vec<String>` de IDs em `ai_providers.models`; os metadados estruturados de `DiscoveredModel` (`supports_tools`, `supports_reasoning`, `supports_vision`, `supports_streaming`, `context_window`, origem e confiança) ficam só em estado React na página de configurações e ainda não alimentam o `ProviderRuntimeResolver` nem o `AuraModelSelector`, que continuam usando heurísticas por nome de modelo.
3. **Configurações órfãs após UX-AGENT-08:** a remoção dos controles `group: "ai"` de `settingsSchema.ts` deixou `ai.system_prompt`, `ai.temperature`, `ai.max_tokens` e `ai.thinking` sem interface de edição, embora `context_engine.rs` e `ai.rs` continuem lendo essas chaves e `agents_run_with_model` ignore `ai.system_prompt`.
4. **Ausência de streaming e lacunas de retomada em `AgentLoop` (`run_with_model`):** `ModelProvider::generate` é bloqueante/síncrono (sem streaming por token). Além disso, `run_with_model_inner` só persiste em `agent_runs` ao atingir estado terminal ou `AwaitingApproval`, e `AgentRunService::approve_step` retoma o executor de DAG (`run`), não o loop com modelo (`run_with_model_context`).
5. **Escritas residuais em `local_memories` e divergência de `provider_probe`:** embora `NexoraMemoryAdapter` e `NexoraOutboxRepository` tenham zero escritas em `local_memories`, caminhos legados (`hindsight.rs`, `memory.rs` e o fallback de `context_engine.rs` quando `memory` é `None`) ainda gravam em `local_memories`; e `provider_probe::probe` ignora os adaptadores da ADR-0017 (assume `/chat/completions`, `gpt-4.1-mini` e `max_tokens: 1`).

---

## 2. Arquitetura encontrada

### 2.1 AuraDesk (`crates/auradesk-core`, `crates/auradesk`, `apps/web`)

- **Core agnóstico de UI (`crates/auradesk-core`):** concentra entidades de domínio (`ExecutionPlan`, `AgentLoop`, `ModelProvider`, `ModelRequest`, `ReasoningEffort`, `BankAccessScope` no adaptador/contratos, `OutboxState`) e serviços de aplicação (`AgentLoop`, `AgentRunService`, `ProviderRegistry`, `ContextEngineService`, `CapabilityRegistryService`, `ToolRuntimeService`, `ChatService`, `SettingsService`, `LocalMemoryService`).
- **Infraestrutura core (`crates/auradesk-core/src/infrastructure/`):**
  - `provider_runtime.rs`: `ProviderRuntimeResolver`, `ProviderHttpTransport` e os 5 adaptadores (`MiniMaxModelProvider` via ponte, `OpenAiModelProvider`, `OpenRouterModelProvider`, `OllamaModelProvider`, `CustomOpenAiModelProvider`).
  - `model_discovery.rs`: `discover_provider_models`, `DiscoveredModel`, `CapabilitiesSource`, `CapabilitiesConfidence`, `ProviderHttpGetTransport`.
  - `secret_store.rs`: `SecretStore` usando `secret-tool` no Linux e fallback em arquivo com permissão `0600`/`0700` sob `$XDG_DATA_HOME/com.ragton.auradesk/secrets/`.
  - `nexora_outbox.rs`: `NexoraOutboxRepository` sobre SQLite (`nexora_retain_outbox`).
- **Host Tauri (`crates/auradesk/src/`):**
  - `ipc/agents.rs`: `agents_run_with_model`, `agents_run_cancel`, `agents_step_approve`, `agents_events_list`, `build_agent_memory_scope`.
  - `ipc/providers.rs`: CRUD de `ProviderRegistry`, `providers_resolve`, `provider_test` (chama `provider_probe::probe`), `provider_list_models`.
  - `ipc/integrations.rs`: `ai_provider_status`, `ai_chat_history`, `hermes_chat_send`, `hermes_chat_cancel`.
  - `ai.rs`: contém o `ReqwestProviderTransport` (ADR-0017/0018) **e** o resolvedor/executor legado (`resolve_provider`, `provider_status`, `send_chat_prompt`).
  - `nexora/`: `client.rs` (HTTP para `127.0.0.1:8919`), `bank_policy.rs` (`BankAuthorizer`, `BankAccessScope`), `adapter.rs` (`NexoraMemoryAdapter` implementando `MemoryPort`), `outbox_worker.rs` (`NexoraOutboxWorker`), `runtime_state.rs` (`NexoraRuntime`).
- **Frontend (`apps/web/src/`):** React 18 + TypeScript + Vite (`vite.config.ts`). Usa `lib/ipc.ts` (ponte Tauri + fallback browser via `lib/ipcBrowserAura.ts`). Principais módulos auditados: `AppShell.tsx`, `AuraChatPanel.tsx`, `AuraModelSelector.tsx`, `ProvidersSection.tsx`, `settingsSchema.ts`, `AuraPyramidStation.tsx` (e `pyramid/*`).

### 2.2 NEXORA (`hindsight-auradesk` + cliente no AuraDesk)

- **Serviço independente:** `hindsight-api-slim` (FastAPI) exposto localmente em `http://127.0.0.1:8919`, com PostgreSQL próprio (`pgvector`) e evolução NEXORA em `hindsight_api/engine/aura/` (`episodes.py`, `classifier.py`, `promotion.py`, `provenance.py`, `working_memory.py`, `recall/episodes.py`).
- **Fronteira de acesso:** comprovado via busca no workspace Rust que **não existe driver ou conexão direta a PostgreSQL** no AuraDesk; toda comunicação operacional passa por `NexoraClient` HTTP.
- **Autorização e isolamento:** `chat_sessions` (`V022__chat_session_bindings.sql`) vincula `scope_kind` (`global` | `project` | `bot`), `project_id`, `bot_id` e `allow_global_read` com triggers de imutabilidade no SQLite, validados pelo `BankAuthorizer` no backend.

---

## 3. Diagrama da arquitetura

```mermaid
flowchart TB
    subgraph FE["Frontend React + TypeScript (apps/web)"]
        Chat["AuraChatPanel.tsx + AuraModelSelector.tsx"]
        Settings["SettingsPage + ProvidersSection.tsx"]
        Shell["AppShell.tsx"]
        Galaxy["AuraPyramidStation.tsx (Mapa Galáctico)"]
        IPCClient["lib/ipc.ts (+ ipcBrowserAura.ts)"]
        Chat & Settings & Shell & Galaxy --> IPCClient
    end

    subgraph Tauri["Host Tauri Rust (crates/auradesk)"]
        IPCAgents["ipc/agents.rs (agents_run_with_model)"]
        IPCProv["ipc/providers.rs (provider_list_models, provider_test)"]
        IPCInteg["ipc/integrations.rs (ai_provider_status, hermes_chat_send)"]
        LegacyAI["ai.rs::resolve_provider (LEGADO)"]
        Probe["provider_probe.rs (DESCONECTADO DA ADR-0017)"]
        Transport["ai.rs::ReqwestProviderTransport"]
        NexoraMod["nexora/ (BankAuthorizer, NexoraMemoryAdapter, NexoraClient, OutboxWorker)"]
        HindsightLegacy["hindsight.rs / memory.rs (Caminhos legados)"]
    end

    subgraph Core["Core Agnóstico (crates/auradesk-core)"]
        AgentLoop["application/agent_runtime.rs::AgentLoop"]
        CtxEngine["application/context_engine.rs::ContextEngineService"]
        CapReg["CapabilityRegistry + ToolRuntimeService"]
        ProvReg["application/providers.rs::ProviderRegistry"]
        ProvRuntime["infrastructure/provider_runtime.rs::ProviderRuntimeResolver"]
        ModelDisc["infrastructure/model_discovery.rs"]
        SecretStore["infrastructure/secret_store.rs::SecretStore"]
        OutboxRepo["infrastructure/nexora_outbox.rs"]
        LocalMem["application/memories.rs::LocalMemoryService"]
    end

    subgraph Storage["Persistência & Serviços Externos"]
        SQLite[("SQLite Local\n(settings, ai_providers, chat_sessions, agent_runs, nexora_retain_outbox, local_memories)")]
        Keyring[("secret-tool / ~/.local/share/.../secrets")]
        NEXORA["NEXORA HTTP API (127.0.0.1:8919)"]
        PG[("PostgreSQL + pgvector (NEXORA)")]
        ExtLLMs["APIs Externas\n(OpenAI, OpenRouter, MiniMax, Ollama, Custom)"]
    end

    IPCClient --> IPCAgents & IPCProv & IPCInteg
    IPCAgents --> NexoraMod & ProvRuntime & AgentLoop
    AgentLoop --> CtxEngine & CapReg & ProvRuntime
    ProvRuntime --> ProvReg & SecretStore & Transport
    IPCProv --> ProvReg & ModelDisc & Probe
    ModelDisc --> Transport
    IPCInteg --> LegacyAI
    LegacyAI --> SQLite & ExtLLMs
    Transport --> ExtLLMs
    Probe --> ExtLLMs
    ProvReg & OutboxRepo & AgentLoop & CtxEngine --> SQLite
    SecretStore --> Keyring
    NexoraMod --> OutboxRepo & NEXORA
    HindsightLegacy --> LocalMem --> SQLite
    CtxEngine -. "fallback quando memory=None" .-> LocalMem
    NEXORA --> PG
```

---

## 4. Fluxos principais

### 4.1 Fluxo de execução do agente (`agents_run_with_model`) e comparação com status legado

```mermaid
sequenceDiagram
    autonumber
    actor User as Usuário
    participant UI as AuraChatPanel / AuraModelSelector
    participant IPC as ipc/agents.rs::agents_run_with_model
    participant Auth as BankAuthorizer + V022 SQLite
    participant Resolver as ProviderRuntimeResolver
    participant Loop as AgentLoop::run_with_model_context
    participant Ctx as ContextEngine + NexoraMemoryAdapter
    participant LLM as ModelProvider::generate (Reqwest)
    participant Tools as ToolRuntimeService

    User->>UI: Seleciona modelo (grava session + provider ativo + legacy ai.*)
    User->>UI: Envia prompt
    UI->>IPC: invoke("agents_run_with_model", goal, session_id, model, reasoning_effort)
    IPC->>Auth: build_agent_memory_scope(session_id, project_id, bot_ref)
    Auth-->>IPC: BankAccessScope autorizado (ou erro NotFound/Validation)
    IPC->>Resolver: resolve(db, SecretStore, ReqwestTransport, session_id, model)
    Resolver-->>IPC: ResolvedAgentProvider (sem fallback silencioso em erro de auth)
    IPC->>Loop: run_with_model_context(provider, tool_runtime, registry, db, nexora_adapter, model, system_prompt)
    Loop->>Ctx: build_context_with_memory + mem_port.recall (1x no turno inicial)
    loop até max_iterations ou deadline
        Loop->>LLM: generate(ModelRequest { messages, p0 tools, reasoning_effort })
        LLM-->>Loop: ModelResponse bloqueante (content, reasoning_content, tool_calls)
        alt tool_calls presentes
            Loop->>Tools: execute() com gate de aprovação e timeout por passo
            alt requires_approval
                Loop-->>IPC: persist_optional + AwaitingApproval
            else executado
                Tools-->>Loop: ToolResult + EvidenceEntry
            end
        else resposta final
            Loop-->>IPC: finish_model_run + persist_to_db(agent_runs, agent_events)
        end
    end
    IPC->>IPC: ChatService::append(user + assistant)
    IPC-->>UI: AgentExecutionSummary
```

### 4.2 Fluxo de memória (Recall vs Retain via Outbox durável)

```mermaid
flowchart LR
    AgentTurn["AgentLoop (início do turno)"] -->|"Recall síncrono c/ timeout"| Adapter["NexoraMemoryAdapter::recall"]
    Adapter -->|"Valida allowlist de banks"| ClientR["NexoraClient POST /recall"]
    ClientR -->|"Sucesso"| Tagged["Memórias marcadas c/ bank_id de origem"]
    ClientR -->|"Indisponível (degradação limpa)"| Empty["Sem bloqueio da execução do agente"]

    CompOrSave["ContextEngine compressão / retain_fact"] -->|"SecretScanner filtra segredos"| OutboxEnq["NexoraOutboxRepository::enqueue (SQLite state=pending)"]
    OutboxEnq -->|"wake channel"| Worker["NexoraOutboxWorker (singleton)"]
    Worker -->|"pending -> submitted"| PostRetain["NexoraClient POST /memories (operation_id UUID)"]
    PostRetain -->|"2xx / async op"| Poll["GET /operations/{id}"]
    Poll -->|"completed"| MarkDone["mark_completed (limpa payload_json)"]
    PostRetain -->|"erro transiente"| Backoff["record_retryable_failure (backoff exponencial)"]
    PostRetain -->|"erro permanente / exaurido"| MarkFail["state=failed (payload preservado p/ inspeção)"]
```

---

## 5. Avaliação das ADRs

| Documento / ADR | Decisão arquitetural | Implementação real | Conformidade | Evidência | Problemas | Pendências |
|---|---|---|---|---|---|---|
| **ADR-0014** | Estabilização Fase 1, remoção de mock data, Design System inicial e `AppShell` | Base aplicada e expandida com UI/Design System e remoção de dados simulados | **Conforme** | `apps/web/src/components/ui/`, `SettingsPage` | Warnings de `act(...)` e chunk Vite único de 978 kB | Code splitting e limpeza de warnings em teste |
| **ADR-0016** | Agent Engine próprio em `auradesk-core`, agnóstico de UI/Tauri, DAG/loop com aprovação, eventos em SQLite e `MemoryPort` | `AgentLoop`, `ExecutionPlan`, `AgentTaskState`, `ToolRuntimeService`, `CapabilityRegistry`, `ContextEngineService`, `agent_runs`/`agent_events` existem em `auradesk-core` | **Parcial** | `agent_runtime.rs`, `tool_runtime.rs`, `tests/agent_runtime.rs` (10), `tests/tool_runtime_p0.rs` (11), `tests/agent_policy_enforcement.rs` (6) | 1) `run_with_model` não persiste estado `Running` no início; 2) `AgentRunService::approve_step` só retoma `run()` (DAG), não `run_with_model_context()`; 3) `run_with_model_inner` expõe apenas ferramentas `p0:`; 4) `ModelProvider::generate` sem streaming | Unificar retomada de aprovação para runs baseados em modelo e persistência de estado inicial |
| **ADR-0017** | Roteamento multi-provider real no Agent Engine com 5 adaptadores (`minimax`, `openai`, `openrouter`, `ollama`, `custom`), credenciais via `SecretStore` e sem fallback silencioso | `ProviderRuntimeResolver::resolve` + 5 adaptadores em `provider_runtime.rs` + `ReqwestProviderTransport` integrados a `agents_run_with_model` | **Parcial** | `provider_runtime.rs`, `ipc/agents.rs:140`, `tests/multi_provider_runtime.rs` (4 testes com `TcpListener`), `ADR-0017` | 1) `ai_provider_status` e `hermes_chat_send` ainda usam `ai.rs::resolve_provider` legado; 2) `provider_probe::probe` ignora a ADR-0017; 3) sem streaming; 4) suporte a reasoning ainda inferido por nome de modelo | Validar com APIs reais externas + Ollama real; migrar `provider_probe` e consumidores legados |
| **ADR-0018** | Descoberta de modelos via `provider_list_models`, catálogo tipado com `Option<bool>` para capacidades + origem/confiança, preservação de modelos manuais | `model_discovery.rs` e `ipc/providers.rs::provider_list_models` implementam a coleta HTTP e exibem na sessão `ProvidersSection` | **Parcial / Divergente no uso em runtime** | `model_discovery.rs`, `ipc/providers.rs:227-287`, `tests/model_discovery.rs` (2 testes), `ProvidersSection.tsx` | 1) Metadados de capacidade NÃO são persistidos no SQLite (`ai_providers` guarda só `Vec<String>` de IDs); 2) `AuraModelSelector` e `provider_runtime` ainda inferem reasoning por regex/prefixo de nome; 3) lista no chat não consome capacidades descobertas | Persistir catálogo de capacidades e integrá-lo a `AuraModelSelector` e `ProviderRuntimeResolver` |
| **Políticas NEXORA** (`BANK`, `MEMORY_ADAPTER`, `OUTBOX`) | NEXORA como única memória cognitiva via HTTP; outbox durável no SQLite; isolamento `aura-main` / `project:<id>` / `bot:<slug>`; vínculo imutável `V022` | `NexoraClient`, `BankAuthorizer`, `NexoraMemoryAdapter`, `NexoraOutboxRepository`, `NexoraOutboxWorker`, triggers `V022` | **Parcial (núcleo NEXORA conforme; legado residual diverge)** | `nexora/*.rs`, `nexora_outbox.rs`, `V022`, `nexora_operational_integration.rs` (4), `nexora_session_authorization.rs` (4), `nexora_outbox.rs` (9) | Caminhos legados (`hindsight.rs:611,626`, `memory.rs:1444,1779`, `context_engine.rs:509` quando `memory=None`) ainda escrevem em `local_memories`; `agent_runtime.rs:271,296` ainda lê `local_memories` | Aposentar escritas em `local_memories` nos fluxos legados e reexecutar testes `nexora_live_*` com daemon ativo |

---

## 6. Auditoria do Agent Engine

Evidência principal: `crates/auradesk-core/src/application/agent_runtime.rs` (2.007 linhas), `crates/auradesk/src/ipc/agents.rs` (259 linhas), `crates/auradesk-core/src/application/context_engine.rs` (1.064 linhas).

### Pontos sólidos
- **Separação de domínio no core:** `auradesk-core` não importa `tauri` nem crates de UI; `ModelProvider`, `MemoryPort` e `ToolRuntimeService` isolam o loop das implementações concretas de HTTP e cliente NEXORA.
- **Controle de execução e proteção contra loops:** `AgentLoop::run_with_model_inner` aplica `total_deadline_ms`, `max_iterations`, `max_tool_calls`, detecção de repetição sem progresso (`NO_PROGRESS_REPEAT` via `seen_tool_calls` com hash SHA-256 canônico dos argumentos) e `CancellationHandle` registrado em `ACTIVE_RUNS`.
- **Auditoria e ferramentas P0:** registra `EvidenceEntry` classificado (`observations`, `verifications`, `actions`) e `AgentExecutionEvent`, além de aplicar `ToolExecutionContext` com bloqueio de path traversal e symlinks fora da raiz (`tests/tool_runtime_p0.rs` — 11/11).
- **Independência parcial de provider no loop:** o loop conversa apenas com `dyn ModelProvider` e `ModelRequest`/`ModelMessage`, preservando `reasoning_content` separado de `content`.

### Problemas e desvios encontrados
1. **Persistência incompleta em voo e retomada quebrada (`agent_runtime.rs:1093-1456`, `1885-1905`):**
   - `run_with_model_inner` ajusta `self.status = AgentExecutionStatus::Running`, mas só chama `self.persist_optional(db)` ao atingir `AwaitingApproval` ou em `finish_model_run` (término). Um crash durante a execução ou uma chamada a `agents_run_cancel` no meio do processamento encontra a linha ausente em `agent_runs` (`restore_from_db` falha com `NotFound`), embora o sinal de `cancel_active_run` em memória possa atingir a execução ativa.
   - `AgentRunService::approve_step` carrega o run e executa `loop_inst.run(&mut executor)` (executor estático de DAG), **não** `loop_inst.run_with_model_context(...)`. Ou seja, um run do loop autônomo que pausar em `AwaitingApproval` (`agent_runtime.rs:1430-1456`) não retoma o ciclo LLM após aprovação via `agents_step_approve`.
2. **Restrição de ferramentas por prefixo (`agent_runtime.rs:1219`):**
   - `tools` é filtrado estritamente por `c.status == CapabilityStatus::Available && c.id.starts_with("p0:")`. Ferramentas MCP ou de plugins registradas em `CapabilityRegistry` fora do prefixo `p0:` ficam invisíveis para `run_with_model`.
3. **`system_prompt` divergente da configuração (`ipc/agents.rs:190` vs `context_engine.rs:379`):**
   - `agents_run_with_model` constrói o prompt com `build_aura_system_prompt("pt-BR", "", None)`, ignorando `SettingsKey::AiSystemPrompt` e `SettingsKey::AppLocale`, embora `ContextEngineService::resolve_system_prompt` leia ambas as chaves.
4. **Injeção de contexto compactado como prévia (`agent_runtime.rs:1123`):**
   - No turno inicial, o `AgentLoop` injeta `[CONTEXT_ENGINE]` usando `l.preview.trim()`, e também executa `mem_port.recall` uma vez (`limit: 5`, `bank: None`) no início do turno. Se o modelo precisar de contexto adicional em iterações seguintes, depende de ferramentas ou do histórico de mensagens em `task_state.messages`.
5. **Ferramenta `memory_recall` ainda acoplada a `LocalMemoryService` (`agent_runtime.rs:271,296`):**
   - Ao contrário do loop principal (que usa `MemoryPort`), o executor de ferramentas internas ainda consulta diretamente `LocalMemoryService::new(db).recall(...)`.

---

## 7. Auditoria do sistema Multi-Provider

Evidência principal: `crates/auradesk-core/src/infrastructure/provider_runtime.rs` (1.104 linhas), `crates/auradesk/src/ai.rs` (1.259 linhas), `crates/auradesk/src/provider_probe.rs` (105 linhas), `crates/auradesk/tests/multi_provider_runtime.rs` (4 testes).

### O que está sólido
- **Precedência clara em `ProviderRuntimeResolver::resolve` (`provider_runtime.rs:414-522`):**
  1. Se `session_id` tem `session.provider` (exceto `"offline"` e `"agent_engine"`), busca apenas entre provedores habilitados correspondentes; se ausente ou desabilitado, falha explicitamente com `ModelErrorKind::InvalidRequest` (**zero fallback silencioso**).
  2. Caso contrário, tenta `registry.active_provider_id()` (se habilitado).
  3. Em último caso, escolhe o menor `priority` entre os habilitados.
  4. Compatibilidade legada (`ai.minimax.api_key` / `MINIMAX_API_KEY`) é acionada **somente** quando `registered.is_empty()`.
- **Credenciais e ausência de vazamento:** credenciais são buscadas no backend em `SecretStore` (`ai:credential:{cred.id}`) ordenadas por `priority` da credencial. Ausência de chave para `minimax`/`openai`/`openrouter` retorna `ModelErrorKind::AuthFailed` sem fallback para outro provedor.
- **Adaptadores por protocolo:** `OpenAiModelProvider` (Chat Completions e Responses API), `OpenRouterModelProvider` (envia `HTTP-Referer`, `X-Title` e `reasoning.effort`), `OllamaModelProvider` (`/api/chat`, aceita ausência de chave, omite `tools` quando `supports_tools = false`), `CustomOpenAiModelProvider` (valida URL HTTP/HTTPS) e `MiniMaxModelProvider` (preservado via bridge).
- **Testes locais de protocolo reais:** `tests/multi_provider_runtime.rs` sobe servidores `TcpListener` locais e valida headers (`Authorization`, `HTTP-Referer`), payload (`reasoning_effort`, `reasoning.effort`, `options.num_predict`), ausência de silent fallback em HTTP 401 e propagação pelo `AgentLoop`.

### Lacunas e inconsistências
1. **Sem streaming em nenhum adaptador ADR-0017:** `ModelProvider::generate` retorna `Result<ModelResponse, ModelError>` síncrono; `OllamaModelProvider` fixa `"stream": false`; OpenAI/OpenRouter/Custom enviam requisições sem `stream: true`. O evento `auradesk://hermes-stream` só existe no caminho legado (`ai.rs` / CLIs).
2. **`provider_probe::probe` totalmente desalinhado da ADR-0017 (`provider_probe.rs:27-105`):**
   - Quando `base_url` é `None`, força `"https://api.openai.com/v1"` e modelo `"gpt-4.1-mini"`, sempre em `/chat/completions`, sempre enviando `"max_tokens": 1`. Um usuário cadastrando MiniMax, OpenRouter ou Ollama sem preencher URL/modelo manualmente terá falha no botão **Testar conexão**, e modelos `o1`/`o3`/`gpt-5` podem rejeitar `max_tokens`.
3. **Resolução duplicada de provider em `ai.rs`:** `ai_provider_status` (`ipc/integrations.rs:217`) e `hermes_chat_send` ainda chamam `ai::resolve_provider(db)`, lendo `settings` antigas em vez do `ProviderRegistry`.
4. **Custom/Ollama não recebem `reasoning_effort` e OpenAI/OpenRouter inferem por nome:** `OpenAiModelProvider::supports_reasoning` (`provider_runtime.rs:122-128`) e `OpenRouterModelProvider::supports_reasoning` (`218-229`) fazem match de prefixo/substring no nome do modelo; modelos fora dessas listas não recebem parâmetro de esforço mesmo que a API ou o catálogo o suportem, e modelos `reasoning` em OpenRouter não têm fallback para `xhigh`/`max` além de `"high"`.
5. **Ausência de validação contra APIs reais externas:** OpenAI, OpenRouter, MiniMax e Ollama daemon real não foram exercitados em testes ao vivo nesta auditoria (somente servidores `TcpListener` controlados).

---

## 8. Auditoria do Model Discovery e Capabilities

Evidência principal: `crates/auradesk-core/src/infrastructure/model_discovery.rs` (456 linhas), `crates/auradesk/src/ipc/providers.rs` (`provider_list_models`), `apps/web/src/pages/settings/ProvidersSection.tsx`, `crates/auradesk/tests/model_discovery.rs` (2 testes).

### O que está sólido
- Contrato tipado em `DiscoveredModel` com tri-state (`Option<bool>`) para `supports_tools`, `supports_reasoning`, `supports_vision`, `supports_streaming`, `context_window: Option<u64>`, além de `CapabilitiesSource` (`ProviderApi`, `OfficialMetadata`, `VerifiedTest`, `Unknown`) e `CapabilitiesConfidence` (`High`, `Medium`, `Low`, `Unknown`).
- `discover_provider_models` não infere capacidades pelo nome do modelo (`capabilities_source = Unknown` e `Option::None` quando o endpoint não declara — ex.: OpenAI `/models`, Ollama `/api/tags`); extrai campos reais apenas quando a API declara (ex.: OpenRouter `supported_parameters`, `architecture.input_modalities`, `context_length`).
- Preserva modelos manuais já cadastrados no merge (`ipc/providers.rs:259-272`) e deduplica IDs antes de gravar `provider.models`.
- Para MiniMax (HTTP 404/405 em `/models`), degrada de forma limpa para `manual_only: true` mantendo os modelos configurados.

### Lacunas críticas (divergência parcial da ADR-0018)
1. **Metadados de capacidade não persistidos no SQLite (`ipc/providers.rs:259-285`):**
   - `provider_list_models` descarta o restante de `DiscoveredModel` ao persistir, gravando apenas `merged: Vec<String>` na coluna `models` de `ai_providers`. Ao recarregar a página ou reiniciar o app, `discoveryByProvider` (estado local do React em `ProvidersSection.tsx`) é perdido.
2. **Desconexão com o Chat (`AuraModelSelector.tsx`) e com o Agent Engine (`provider_runtime.rs`):**
   - `AuraModelSelector` não recebe nem exibe metadados do catálogo de capacidades; sua função `supportsReasoningEffort` (linhas 120-129) ainda usa regex no nome do modelo (`/^o[134]\b|gpt-5|reasoning|deepseek-r1/`).
   - `ProviderRuntimeResolver` e os adaptadores em `provider_runtime.rs` também não consultam `DiscoveredModel`; continuam com heurísticas estáticas de string.
   - Assim, uma capacidade desconhecida (`None`) é corretamente mantida como `None` no parser de descoberta, mas **ignorada na decisão de envio de parâmetros em tempo de execução**.
3. **Sem paginação de `/v1/models` e sem teste com provedor externo real:** o parser lê a lista `data` em resposta única e foi testado com servidor `TcpListener` local em `tests/model_discovery.rs` (2/2 passando).

---

## 9. Auditoria da arquitetura de memória (AuraDesk × NEXORA)

Princípio auditado: *"AuraDesk lembra o que está acontecendo. NEXORA lembra o que foi aprendido."*

### Estado real verificado no código
- **Acesso ao PostgreSQL do NEXORA:** busca global em `crates/` confirma **0 dependências e 0 conexões** a Postgres/SQLx/porta 5432 no código de produção do AuraDesk. Comunicação 100% HTTP via `NexoraClient`.
- **Autorização e Política de Banks (`aura-main`, `project:<id>`, `bot:<slug>`):**
  - Schema `V022__chat_session_bindings.sql` exige `scope_kind`, `project_id`, `bot_id` (UUID canônico em `agent_bots`, nunca só `slug` mutável) e `allow_global_read`.
  - Triggers no SQLite bloqueiam inconsistências no `INSERT` e qualquer mutação posterior do vínculo (`trg_chat_sessions_binding_immutable`).
  - `BankAuthorizer` resolve e valida a lista de banks permitidos contra o SQLite e falha fechado se o projeto/bot vinculado for removido (`ON DELETE SET NULL` com `scope_kind = 'project'/'bot'`).
  - `NexoraMemoryAdapter` marca as memórias recuperadas com sua origem (`bank_id`) e aplica `SecretScanner` antes de enfileirar no Outbox.
- **Outbox durável (`nexora_retain_outbox` — `V021`):**
  - Estados `pending -> submitted -> completed | failed` no SQLite do AuraDesk (`NexoraOutboxRepository`).
  - `NexoraOutboxWorker` singleton reconcilia operações `submitted` via `GET /operations/{id}`, usa backoff exponencial em falhas transientes, limpa `payload_json` ao completar e preserva payload em falha exaurida para auditoria. Falhas no NEXORA **não** travam a resposta do `AgentLoop`.
- **Mapa Galáctico (`AuraPyramidStation.tsx`):** preservado intacto em contratos e visualização (`2.145` linhas + módulos extraídos em `pyramid/*`).

### Divergências reais encontradas
1. **Escritas ativas em `local_memories` em caminhos não aposentados:**
   - `crates/auradesk/src/hindsight.rs:611` (`retain_conversation_turn`) e `:626` (`retain_task_completed`) gravam diretamente em `LocalMemoryService::new(db).retain(&cfg.default_bank, ...)` em paralelo ao envio legado para Hindsight.
   - `crates/auradesk-core/src/application/context_engine.rs:509` cai para `LocalMemoryService::new(self.db).retain("aura-main", &fact, None)` sempre que `build_context_with_memory` é chamado com `memory: None` (ex.: caminho `build_context` sem `MemoryPort`).
   - `crates/auradesk/src/memory.rs:1444,1779` mantém espelhamento para `LocalMemoryService`.
   - `crates/auradesk-core/src/application/agent_runtime.rs:271,296` ainda lê `LocalMemoryService` na ferramenta interna.
2. **Recall sistemático em todo novo run:** `AgentLoop::run_with_model_inner` executa `mem_port.recall` sempre no primeiro turno de uma sessão limpa em `task_state.messages.is_empty()` (`agent_runtime.rs:1134`), independentemente de o prompt demandar memória histórica (mitigado por ocorrer apenas 1x no início do `run_id`, não a cada iteração do loop, e por usar timeout curto no `NexoraClient`).
3. **Execução ao vivo do daemon NEXORA não validada nesta sessão:** `tests/nexora_live_project_isolation.rs` e `tests/nexora_live_readonly.rs` dependem do daemon `127.0.0.1:8919` em execução (foram aprovados na UX-AGENT-04, mas não reexecutados nesta auditoria read-only).

---

## 10. Persistência e segurança

- **SQLite (`crates/auradesk-core/src/infrastructure/db.rs`):** modo WAL, pools separados de leitura e escrita (`reader()` / `writer()`), schema versionado via migrações aditivas (`V001`..`V022`). Não foram executadas migrações nesta auditoria.
- **Proteção contra vazamento de segredos em backups e IPC:**
  - `providers.rs` e `providers_resolve` garantem que `candidate.secret = None` antes de cruzar a fronteira IPC; `provider_list_models` nunca devolve API Keys.
  - `backup_secret_redaction.rs` (12/12) comprova redação de `ai.api_key` em export/import de backup.
  - `SecretScanner` (`tests/secret_scanner_and_memory_port.rs`, 8/8) bloqueia/mascara segredos antes de `retain`.
- **`SecretStore` (`crates/auradesk-core/src/infrastructure/secret_store.rs`):**
  - Tenta `secret-tool` (libsecret/Keyring no Linux). Quando ausente ou sem sessão D-Bus/keyring (comum em sessões headless/mínimas), recorre ao arquivo `$XDG_DATA_HOME/com.ragton.auradesk/secrets/<key>`.
  - **Achado de segurança/documentação (P2):** o comentário de módulo no topo de `secret_store.rs:4` descreve *"encrypted/obfuscated fallback directory"*, porém a linha `79` grava **`std::fs::write(&p, secret)` em texto claro** protegido apenas por permissão Unix `0700`/`0600` (e em Linux `filename` usa `key.to_string()` direto, enquanto apenas `#[cfg(windows)]` aplica `windows_safe_filename`). Embora fora do SQLite e protegido pelo usuário Unix, a ausência de cifra em repouso no fallback deve ser documentada com transparência.
- **Riscos de concorrência / integridade:**
  - `AuraChatPanel.tsx:921-935` dispara 3 chamadas IPC sequenciais ao trocar modelo (`sessionsApi.update`, `providersApi.setActive`, `settingsApi.set`), o que pode deixar estado parcialmente atualizado se uma chamada falhar no meio (não atômico entre sessão, provider ativo e settings legadas).
  - `AgentLoop` (`run_with_model_inner`) só grava em `agent_runs` ao finalizar ou pausar para aprovação, gerando janela de perda de estado observável em crash súbito do processo Tauri.
  - `local_memories` continua exposto como resíduo legado na tabela e em rotas antigas (`hindsight.rs`).

---

## 11. Frontend e experiência de uso

Evidência principal: `AuraChatPanel.tsx` (3.521 linhas), `AuraModelSelector.tsx` (405 linhas), `ProvidersSection.tsx` (924 linhas), `AppShell.tsx`, `ipc.ts` (3.336 linhas), `ipcBrowserAura.ts` (4.328 linhas).

### Pontos positivos
- **UX-AGENT-08 concluída no formulário de Settings:** `settingsSchema.ts` não possui mais o grupo duplicado `ai`, concentrando o cadastro/edição de provedores em `ProvidersSection.tsx` → *Novo provider*.
- **Seletor no chat bem integrado (`AuraModelSelector.tsx`):** exibe provider e modelo ativos, agrupa por provider habilitado, bloqueia troca durante execução em andamento (`isModelSwitchLocked`) e oferece controle de `ReasoningEffort` (`Low`, `Medium`, `High`, `Extra High`).
- **Acessibilidade e design system:** tokens e primitivos unificados da UX-01/UX-02 respeitados.

### Problemas funcionais e arquiteturais encontrados
1. **Acoplamento a APIs legadas no chat e AppShell:**
   - `AuraChatPanel.tsx:931-934` continua escrevendo `settingsApi.set("ai.provider", ...)` e `settingsApi.set("ai.model", ...)` a cada troca de modelo, mantendo o caminho legado vivo.
   - `AppShell.tsx` ainda lê `ai_provider_status` (`ipc/integrations.rs:217` → `ai::provider_status`), e o fallback browser em `ipc.ts:2109-2113` e `ipcBrowserAura.ts:350-351` calcula status lendo `db.settings["ai.provider"]`, `"ai.model"`, `"ai.base_url"` e `"ai.api_key"`.
2. **Capacidades descobertas não chegam ao chat:** `ProvidersSection` mantém `discoveryByProvider` só em memória de componente; `AuraModelSelector` não mostra badges reais de `tools`/`vision`/`contextWindow` vindos da descoberta e usa `supportsReasoningEffort` baseado em regex do nome do modelo.
3. **Configurações órfãs:** usuário perdeu na UI o acesso a `ai.system_prompt`, `ai.temperature`, `ai.max_tokens` e `ai.thinking` após UX-AGENT-08.
4. **Inconsistência potencial no botão "Testar conexão" (`ProvidersSection`):** aciona `provider_test`, que chama `provider_probe::probe`, quebrando para providers sem `base_url` explícita que não sejam OpenAI compatíveis com `/chat/completions` e `gpt-4.1-mini`.
5. **Arquivos monolíticos no frontend:** `ipcBrowserAura.ts` (4.328 linhas), `AuraChatPanel.tsx` (3.521 linhas) e `ipc.ts` (3.336 linhas) concentram múltiplas responsabilidades e elevam o custo de evolução segura.

---

## 12. Qualidade dos testes

### Comandos executados diretamente nesta auditoria (read-only)

| Categoria | Comando executado | Resultado real | O que efetivamente comprova |
|---|---|---|---|
| **Core unit (`auradesk-core --lib`)** | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk-core --lib -- --test-threads=2` | **31 passaram, 0 falharam** | Regras puras de domínio, helpers e parsers |
| **Core integração (`auradesk-core --tests`)** | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk-core --tests -- --test-threads=2` | **20 suítes, 162 passaram, 0 falharam** (193 total no `auradesk-core`) | Contrato SQLite/migrações (`V001..V022`), `AgentLoop` (10), `ToolRuntime` P0 (11), políticas (6), `ProviderRegistry` (6+8), `NexoraOutbox` (9), redação de backup (12), bindings `V022` (4) |
| **App unit (`auradesk --lib`)** | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk --lib -- --test-threads=2` | **70 passaram, 0 falharam** | Lógica interna do binário Tauri (`memory`, `hindsight`, `ai`, `nexora`) |
| **App integração offline (`auradesk --test ...`)** | `nix develop path:/tmp/auradesk-ux04-src -c cargo test --package auradesk --test multi_provider_runtime --test model_discovery --test reasoning_effort_integration --test nexora_operational_integration --test nexora_session_authorization --test nexora_client --test nexora_adapter_and_outbox` | **7 suítes, 31 passaram, 0 falharam** | Wire format real com `TcpListener` local (ADR-0017: 4, ADR-0018: 2), `ReasoningEffort` (1), `NexoraClient` HTTP mock (9), Outbox+Adapter (7), `AgentLoop`+`ContextEngine`+Outbox sem `local_memories` (4), `BankAuthorizer` (4) |
| **Frontend typecheck** | `pnpm --filter @auradesk/web typecheck` | **Exit 0 (`tsc --noEmit`)** | Tipagem estrita TypeScript sem erros |
| **Frontend lint** | `pnpm --filter @auradesk/web lint` | **Exit 0 (executa `tsc --noEmit`)** | **Atenção:** script `lint` não roda ESLint, apenas repete `tsc --noEmit` |
| **Frontend testes (Vitest)** | `pnpm --filter @auradesk/web test` | **62 arquivos, 386 passaram, 0 falharam** | Fluxos de UI com mocks IPC (`ipcBrowserAura`); emite warnings React `act(...)` no stderr em `AppShell.tabs.test.tsx` |
| **Frontend build (Vite)** | `pnpm --filter @auradesk/web build` | **Exit 0 (`built in 2.12s`)** | Bundle de produção válido (`dist/assets/index-Bl0xUaIF.js`: 978,83 kB, com warning de chunk > 500 kB) |

### Classificação nas 10 categorias de evidência

1. **Testes unitários:** **Forte** (31 `auradesk-core` + 70 `auradesk`).
2. **Testes de integração (SQLite/Core):** **Forte** (162 testes em 20 arquivos em `auradesk-core/tests/`).
3. **Testes com servidor HTTP local:** **Bom** (`multi_provider_runtime` 4/4, `model_discovery` 2/2, `nexora_client` 9/9, `nexora_adapter_and_outbox` 7/7 — validam URL, headers, body e HTTP 401/429 contra `TcpListener` real).
4. **Testes de IPC/Tauri:** **Parcial** — comandos Rust internos e integração SQLite/HTTP são testados, mas os handlers `#[tauri::command]` com `AppState` e `WebView` não são exercitados end-to-end por uma suíte automatizada de IPC real do Tauri.
5. **Testes de frontend:** **Bom para estado/UI, baseado em mocks para IPC** (386 testes Vitest sobre `ipcBrowserAura.ts`, não validam o backend Rust real).
6. **Testes de build:** **Comprovado no Vite** nesta sessão; compilação Workspace Rust comprovada pelos comandos `cargo test`; build do pacote Nix não reexecutado nesta sessão (executado previamente na validação da ADR-0018).
7. **Testes reais com providers externos (OpenAI / OpenRouter / MiniMax):** **NÃO TESTADO / PENDENTE** — ausência de credenciais ativas e bloqueio de validação ao vivo impede afirmar comportamento frente às APIs comerciais reais além do que foi modelado nos testes locais.
8. **Testes reais com Ollama:** **NÃO TESTADO** — não havia daemon Ollama local em execução durante a auditoria.
9. **Testes reais de memória com NEXORA:** **NÃO EXECUTADO NESTA SESSÃO** — `nexora_live_project_isolation` e `nexora_live_readonly` exigem o serviço `127.0.0.1:8919` no ar (já validado anteriormente em UX-AGENT-04, não revalidado agora).
10. **Validação manual no NixOS (áudio TTS/STT/keybind/mic/keyring Tauri nativo):** **PARCIAL / PENDENTE DE QA HUMANO CONTÍNUO** — não executada nesta sessão estritamente de auditoria de código.

### Gaps específicos nos testes
- **Script `lint` enganoso (`@auradesk/web`):** executa apenas `tsc --noEmit`, sem ESLint.
- **Falta teste cobrindo `provider_probe::probe` para `minimax`/`ollama`/`openrouter`:** exatamente por isso o bug de hardcode OpenAI no `probe` passou despercebido.
- **Falta teste de `AgentRunService::approve_step` em `run_with_model`:** teria revelado imediatamente que `approve_step` só retoma o executor de DAG, não runs com modelo.
- **Warnings de `act(...)` no Vitest** (`AppShell.tabs.test.tsx`) reduzem higiene dos logs.

---

## 13. Qualidade de engenharia

- **Coesão vs God Files:** contraste acentuado entre os módulos novos (bem modulares: `nexora/*`, `provider_runtime.rs`, `model_discovery.rs`, `pyramid/*`) e arquivos centrais muito extensos:
  - `apps/web/src/lib/ipcBrowserAura.ts`: 4.328 linhas
  - `apps/web/src/features/aura-chat/AuraChatPanel.tsx`: 3.521 linhas
  - `apps/web/src/lib/ipc.ts`: 3.336 linhas
  - `crates/auradesk/src/memory.rs`: 2.515 linhas
  - `apps/web/src/components/AuraPyramidStation.tsx`: 2.145 linhas
  - `crates/auradesk-core/src/application/agent_runtime.rs`: 2.007 linhas
  - `crates/auradesk/src/ai.rs`: 1.259 linhas
- **Documentação e lint interno:** `provider_runtime.rs`, `model_discovery.rs` e `providers.rs` carregam `#![allow(missing_docs)]`, suprimindo avisos de documentação pública.
- **Caminhos legados ainda ativos:** coexistência de `ai.rs::resolve_provider` vs `ProviderRuntimeResolver`, `provider_probe::probe` isolado da ADR-0017, e `LocalMemoryService` sendo gravado por `hindsight.rs` e fallback de `context_engine.rs`.
- **Segurança/observabilidade:** logging sem exposição de chaves de API nos fluxos novos, mas mensagens de erro em `provider_probe.rs:75` devolvem preview de 200 caracteres do body HTTP externo ao frontend (baixo risco, porém merece atenção caso um servidor devolva echo de cabeçalho).

---

## 14. Problemas classificados por severidade

| ID | Sev | Descrição | Evidência no código | Impacto real | Prob. | Recomendação | Bloqueia ADR-0019? |
|---|---|---|---|---|---|---|---|
| **AUD-01** | **P1** | **Fontes duplas de verdade entre `ai_providers` e `settings.ai.*`** (`ai_provider_status`, `hermes_chat_send`, `ipcBrowserAura` e gravação dupla em `AuraChatPanel.tsx:931-934`) | `crates/auradesk/src/ai.rs:123-220`; `crates/auradesk/src/ipc/integrations.rs:217`; `AuraChatPanel.tsx:931-934`; `ipc.ts:2109-2113`; `ipcBrowserAura.ts:350-351` | Status do AppShell/fallback pode divergir do `ProviderRuntimeResolver`; apagar `ai.*` sem migrar `ai_provider_status` quebra a UI | Alta | **Escopo central da ADR-0019:** migrar `ai_provider_status`, `AppShell` e `ipcBrowserAura` para `ProviderRegistry`/`ProviderRuntimeResolver` antes de aposentar `ai.*` | **É o objeto da ADR-0019** (exige planejamento explícito nela) |
| **AUD-02** | **P1** | **Capacidades descobertas da ADR-0018 são efêmeras e desconectadas do runtime e do seletor de chat** | `crates/auradesk/src/ipc/providers.rs:259-285` (grava só `Vec<String>` em `ai_providers.models`); `ProvidersSection.tsx:100`; `AuraModelSelector.tsx:120-129`; `provider_runtime.rs:122-128,218-229` | Capacidades (`tools`, `reasoning`, `vision`, `context_window`) somem ao recarregar e o runtime continua inferindo `reasoning` por regex de nome de modelo | Alta | Persistir metadados de `DiscoveredModel` por `(provider_id, model_id)` no SQLite e consumi-los em `AuraModelSelector` e `ProviderRuntimeResolver` | Não bloqueia, mas deve ser priorizado logo após ou em paralelo |
| **AUD-03** | **P1** | **`provider_probe::probe` ignora ADR-0017 (hardcode OpenAI/URL/modelo/`max_tokens: 1`)** | `crates/auradesk/src/provider_probe.rs:27-57` | Botão "Testar conexão" falha injustamente para MiniMax/OpenRouter/Ollama sem `base_url` ou modelos de raciocínio (`o1`/`o3`/`gpt-5`) | Alta | Refatorar `provider_probe::probe` para usar `build_provider_adapter` / lógica de endpoint da ADR-0017 | Não (corrigir em bugfix focado) |
| **AUD-04** | **P1** | **Configurações órfãs após UX-AGENT-08 (`ai.system_prompt`, `temperature`, `max_tokens`, `thinking`) e `agents_run_with_model` ignorando `AiSystemPrompt`** | `apps/web/src/pages/settings/settingsSchema.ts` (sem `group: "ai"`); `context_engine.rs:379`; `ai.rs:186-203`; `crates/auradesk/src/ipc/agents.rs:190` | Usuário não consegue mais editar `system_prompt`/`temperature`/`max_tokens` pela UI, enquanto backend legado e `context_engine.rs` ainda dependem deles | Média | Decidir na ADR-0019 quais chaves migram para configurações do agente/sessão e expor UI apropriada ou removê-las com migração | **Sim (decisão obrigatória na ADR-0019)** |
| **AUD-05** | **P1** | **Ausência de streaming por token nos adaptadores ADR-0017 / `AgentLoop`** | `domain/model_provider.rs::ModelProvider::generate`; `provider_runtime.rs:325` (`stream: false`) | Respostas do Agent Engine chegam apenas em bloco após conclusão completa do turno LLM (latência percebida alta em respostas longas) | Alta | Evoluir `ModelProvider` para suportar callback/canal incremental de chunks preservando compatibilidade com `generate` | Não |
| **AUD-06** | **P1** | **Lacuna de persistência em voo e retomada de aprovação em `AgentLoop::run_with_model`** | `crates/auradesk-core/src/application/agent_runtime.rs:1093,1455,1885-1905` | Execução em andamento sem row prévia em `agent_runs` impede `restore_from_db`; `approve_step` retoma DAG (`run()`), não `run_with_model_context()` | Média | Persistir `AgentExecutionStatus::Running` no início de `run_with_model_inner` e rotear `approve_step` conforme presença de `task_state` | Não |
| **AUD-07** | **P2** | **Escritas ativas residuais em `local_memories`** | `crates/auradesk/src/hindsight.rs:611,626`; `crates/auradesk/src/memory.rs:1444,1779`; `context_engine.rs:509`; `agent_runtime.rs:271,296` | Fluxos legados e fallback sem `MemoryPort` continuam gravando/lendo `local_memories` apesar da política NEXORA | Média | Encaminhar fluxos ativos de chat/tarefas para `NexoraMemoryAdapter` e restringir `LocalMemoryService` a leitura histórica | Não |
| **AUD-08** | **P2** | **`SecretStore` fallback grava arquivo em texto claro apesar de docstring sugerir cifra/ofuscação** | `crates/auradesk-core/src/infrastructure/secret_store.rs:4,69-87` | Quando `secret-tool` está indisponível no Linux, chaves ficam em plaintext (`0600`) no disco (ainda protegido por usuário Unix, mas diverge da docstring) | Média | Atualizar documentação com precisão ou adicionar cifra vinculada à máquina/keyring se exigido pelo threat model | Não |
| **AUD-09** | **P2** | **Falta de validação ao vivo com APIs externas reais, Ollama e suíte live NEXORA nesta rodada** | `tests/multi_provider_runtime.rs` e `model_discovery.rs` usam apenas `TcpListener` local; `nexora_live_*` não rodaram sem daemon | Contratos HTTP reais de produção (OpenAI Responses, OpenRouter headers/modelos, Ollama tool calls) dependem de validação externa final | Média | Executar bateria controlada com Ollama local + 1 provider cloud com credencial de teste + `nexora_live_*` | Recomendado antes do release final |
| **AUD-10** | **P2** | **Ferramentas do `AgentLoop` filtradas estritamente por `id.starts_with("p0:")`** | `crates/auradesk-core/src/application/agent_runtime.rs:1219` | Ferramentas futuras (MCP, plugins) registradas em `CapabilityRegistry` são omitidas do modelo | Média | Substituir filtro de prefixo por política explícita de escopo/permissão da capacidade | Não |
| **AUD-11** | **P2** | **Troca de modelo no chat dispara 3 gravações IPC não atômicas** | `apps/web/src/features/aura-chat/AuraChatPanel.tsx:921-935` | Falha parcial pode deixar `session.model` diferente de `active_provider_id` ou `settings` | Baixa | Consolidar mudança em comando/serviço atômico ou remover escrita em `settings` na ADR-0019 | Não |
| **AUD-12** | **P3** | **God files, `#![allow(missing_docs)]`, script `lint` sem ESLint e chunk Vite de 978 kB** | `ipcBrowserAura.ts` (4.328 L), `AuraChatPanel.tsx` (3.521 L), `ipc.ts` (3.336 L); `apps/web/package.json` (`lint: tsc --noEmit`); `vite build` output | Aumenta atrito de manutenção, revisão e tempo de carregamento inicial | Alta | Fatiar módulos gradualmente, configurar ESLint real, habilitar `missing_docs` e lazy-load de rotas pesadas (ex.: `AuraPyramidStation`) | Não |

---

## 15. Dívidas técnicas

1. Remoção progressiva de `ai.rs::resolve_provider` e unificação com `ProviderRuntimeResolver`.
2. Modularização de `AuraChatPanel.tsx`, `ipcBrowserAura.ts`, `ipc.ts` e `memory.rs`.
3. Remoção de `#![allow(missing_docs)]` nos novos módulos `provider_runtime.rs`, `model_discovery.rs` e `providers.rs`.
4. Eliminação dos warnings de React `act(...)` em `AppShell.tabs.test.tsx`.
5. Paginação em `GET /v1/models` caso provedores retornem listas paginadas no futuro.
6. Code-splitting do bundle frontend (`index-Bl0xUaIF.js` atualmente em 978,83 kB).

---

## 16. Funcionalidades comprovadas (com evidência nesta auditoria)

- **Core Agent Engine (lógica, loop, budgets, deadlocks, cancelamento por handle, P0 tools com sandbox de path/symlink):** comprovado por 193 testes em `auradesk-core` (31 lib + 162 integração).
- **Resolução multi-provider sem silent fallback + payloads HTTP por protocolo (OpenAI, OpenRouter, Ollama, Custom, MiniMax):** comprovado por `tests/multi_provider_runtime.rs` (4/4) contra `TcpListener` local.
- **Discovery parser, deduplicação e preservação de modelos manuais:** comprovado por `tests/model_discovery.rs` (2/2) contra `TcpListener` local.
- **Propagação end-to-end de `ReasoningEffort` (`low..xhigh`) até `ModelRequest`:** comprovado por `tests/reasoning_effort_integration.rs` (1/1).
- **Autorização imutável de sessões/projetos (`V022`), `SecretScanner`, Outbox durável e zero gravação em `local_memories` no caminho `AgentLoop` + `NexoraMemoryAdapter`:** comprovado por `nexora_operational_integration` (4/4), `nexora_session_authorization` (4/4), `nexora_adapter_and_outbox` (7/7), `nexora_client` (9/9), `nexora_outbox` (9/9), `chat_session_bindings` (4/4).
- **Redação de segredos em backups e `ProviderRegistry` CRUD:** comprovado por `backup_secret_redaction` (12/12) e `provider_registry` / `provider_scenarios` (14/14).
- **Compilação TypeScript e Vitest UI (mocks IPC):** 62 arquivos / 386 testes + `vite build`.

---

## 17. Funcionalidades parcialmente comprovadas

- **Retomada após `AwaitingApproval`:** comprovada para executor estático DAG (`AgentLoop::run`), incompleta para `run_with_model_context`.
- **Descoberta de capacidades (ADR-0018):** comprovada na camada parser/UI transitória (`ProvidersSection`), **não** persistida nem consumida pelo runtime/chat.
- **Botão "Testar conexão" (`provider_probe`):** funciona para endpoints OpenAI-compatíveis com `base_url` e modelo preenchidos, falha por design para defaults de MiniMax/Ollama/OpenRouter.
- **Isolamento de `SecretStore`:** testado em cenários de armazenamento/redação; fallback no Linux grava plaintext `0600` quando `secret-tool` não está disponível.
- **Frontend sem `ai.*`:** UI de Settings limpa (UX-AGENT-08), porém `AuraChatPanel`, `AppShell` e `ipcBrowserAura` ainda lêem/escrevem chaves legadas.

---

## 18. Funcionalidades não testadas nesta sessão

- Chamadas reais contra **OpenAI**, **OpenRouter** e **MiniMax** em produção (dependência de chaves externas e rede).
- Execução real contra daemon local do **Ollama**.
- Suíte ao vivo do **NEXORA** (`nexora_live_project_isolation` e `nexora_live_readonly` — daemon `127.0.0.1:8919` offline durante a auditoria).
- Teste end-to-end nativo do **WebView Tauri no NixOS** (microfone STT, reprodução TTS GStreamer, `secret-tool` real no desktop, streaming real em janela nativa).

---

## 19. Bloqueadores

- **Não há bloqueadores estruturais P0** que impeçam evoluir o projeto ou invalidem a arquitetura central.
- **Pré-requisitos antes de executar a ADR-0019 em código:**
  1. **Versionar o trabalho pendente atual** (ADR-0017 + UX-AGENT-08 + ADR-0018 estão no working tree sem commit) antes de iniciar uma nova entrega grande, evitando misturar diffs de quatro frentes diferentes.
  2. **Definir dentro do próprio plano da ADR-0019** o destino de:
     - `ai_provider_status` (`crates/auradesk/src/ai.rs` + `AppShell.tsx` + `ipc.ts` / `ipcBrowserAura.ts`);
     - escrita legada em `AuraChatPanel.tsx:932-933`;
     - chaves órfãs `ai.system_prompt`, `ai.temperature`, `ai.max_tokens`, `ai.thinking` (principalmente `AiSystemPrompt` lido por `context_engine.rs` e ignorado por `agents_run_with_model`).

---

## 20. Avaliação de prontidão para ADR-0019

**Veredito de prontidão:** **Pronta para ser planejada e iniciada com escopo explícito (com ressalvas controláveis).**

### Mapa exaustivo das chaves legadas `ai.*` encontradas hoje

| Chave / Símbolo legado | Onde ainda é LIDO | Onde ainda é GRAVADO | Fallback / Risco ao remover agora |
|---|---|---|---|
| `ai.provider` (`SettingsKey::AiProvider`) | `crates/auradesk/src/ai.rs:125`; `apps/web/src/lib/ipc.ts:2109`; `ipcBrowserAura.ts:350` | `AuraChatPanel.tsx:932`; seed `V010` | `ai_provider_status` (usado por `AppShell` e fallback browser) perderia origem se removido antes de migrar para `ProviderRegistry` |
| `ai.model` (`SettingsKey::AiModel`) | `ai.rs:129`; `ipc.ts:2111`; `ipcBrowserAura.ts:351` | `AuraChatPanel.tsx:933`; seed `V010` | Idem acima |
| `ai.base_url` (`SettingsKey::AiBaseUrl`) | `ai.rs:128`; `ipc.ts:2112` | Seed `V010` | Usuários que só tinham configuração `settings` legada perderiam URL base se não houver importação idempotente para `ai_providers` |
| `ai.api_key` (`SettingsKey::AiApiKey`) | `ai.rs:130`; `ipc.ts:2113` | Seed `V010`; testado em `backup_secret_redaction` | Precisa migração automática segura para `SecretStore` + `ai_providers` antes de remoção, sem apagar credencial existente em silêncio |
| `ai.minimax.api_key` (SecretStore) | `provider_runtime.rs:424` (só se `registered.is_empty()`) | — | Baixo risco se preservado temporariamente como fallback de bootstrap quando zero providers estão cadastrados |
| `ai.system_prompt` (`SettingsKey::AiSystemPrompt`) | `context_engine.rs:379`; `ai.rs:131` | Seed `V010` (**sem UI após UX-AGENT-08**) | Configuração já está **órfã na UI** e desconectada de `agents_run_with_model`; precisa destino claro |
| `ai.temperature`, `ai.max_tokens`, `ai.thinking` | `ai.rs:186-203` | Sem UI após UX-AGENT-08 | Idem acima (`hermes_chat_send` legado ainda lê; `agents_run_with_model` não usa) |
| `ai.reasoning_effort` (`SettingsKey::AiReasoningEffort`) | `ipc/agents.rs:157`; `ai.rs:199`; `AuraChatPanel.tsx:306` | `AuraChatPanel.tsx:323` | **Ativo e em uso real** — NÃO deve ser aposentado como legado; manter ou evoluir explicitamente |
| `ai.active_provider_id` (`SettingsKey::AiActiveProviderId`) | `application/providers.rs:986`; `ipcBrowserAura.ts` | `application/providers.rs:1004` | **Fonte canônica do `ProviderRegistry`** — NÃO é legado; preservar |

### Estratégia segura para a ADR-0019
- **Gradual e reversível:** (1) criar migrador idempotente único de legado `settings.ai.{provider,base_url,model,api_key}` → `ai_providers` + `SecretStore` (caso `ai_providers` esteja vazio); (2) migrar `ai_provider_status`, `AppShell`, `AuraChatPanel` e `ipcBrowserAura` para lerem exclusivamente do `ProviderRegistry`; (3) decidir explicitamente o lar de `ai.system_prompt` / geração (`temperature`, `max_tokens`); (4) só então desativar leituras/escritas antigas em `ai.rs`, mantendo redação de backup para `ai.api_key` por compatibilidade histórica.

---

## 21. Plano recomendado de evolução

1. **Higiene Git do ciclo atual (imediato):** revisar, organizar e versionar os arquivos pendentes de ADR-0017, UX-AGENT-08 e ADR-0018 antes de abrir novas mudanças estruturais.
2. **Patch cirúrgico de consistência (pré/paralelo à ADR-0019):**
   - Corrigir `provider_probe::probe` para reutilizar os endpoints e headers da ADR-0017.
   - Persistir estado `Running` no início de `AgentLoop::run_with_model_inner` e suportar retomada de `task_state` em `AgentRunService::approve_step`.
   - Conectar `SettingsKey::AiSystemPrompt` / `AppLocale` em `agents_run_with_model` (ou unificar com a ADR-0019).
3. **Executar ADR-0019 (Aposentadoria controlada das configurações legadas):** migração idempotente, unificação de `ai_provider_status` em `ProviderRegistry`, remoção da escrita dupla no `AuraChatPanel` e tratamento das chaves órfãs (`system_prompt`, `temperature`, `max_tokens`, `thinking`).
4. **Completar fechamento da ADR-0018 (Capacidades persistidas):** persistir tabela/JSON de `DiscoveredModel` com origem/confiança no SQLite e conectar `AuraModelSelector` e `ProviderRuntimeResolver` a ela, aposentando regex por nome de modelo.
5. **Streaming no `ModelProvider` + `AgentLoop`:** adicionar suporte incremental de chunks/SSE em `ModelProvider` para resposta progressiva no chat.
6. **Validação ao vivo + limpeza de dívida:** rodar Ollama real, 1 provider cloud real, `nexora_live_*`, aposentadoria final de gravações `local_memories` em `hindsight.rs`/`context_engine.rs` e modularização gradual dos God files do frontend (`AuraChatPanel.tsx`, `ipcBrowserAura.ts`).

---

## Avaliação Final Obrigatória (Seção 15)

### Notas por dimensão (0 a 10)

| Dimensão | Nota | Justificativa baseada em evidências |
|---|---:|---|
| Arquitetura geral | **7.8 / 10** | Separação limpa entre `auradesk-core`, host Tauri, NEXORA HTTP e React; penalizada pela coexistência temporária dos caminhos legado e novo. |
| Agent Engine | **7.5 / 10** | `AgentLoop` sólido em limites, P0 tools, evidências e cancelamento; penalizado por ausência de streaming, `approve_step` focado só em DAG, persistência apenas terminal/approval em `run_with_model` e filtro `p0:`. |
| Multi-Provider | **7.6 / 10** | `ProviderRuntimeResolver` bem desenhado, sem silent fallback, 5 adaptadores testados via `TcpListener`; penalizado por `provider_probe` desconectado, ausência de streaming e falta de teste externo ao vivo. |
| Model Discovery | **6.5 / 10** | Modelo de dados tri-state (`DiscoveredModel`) excelente na teoria; penalizado na prática porque capacidades não persistem no SQLite e não alimentam chat nem runtime. |
| Memória e NEXORA | **8.2 / 10** | Zero acesso ao Postgres, `BankAuthorizer` + triggers `V022` exemplares e Outbox durável exemplar; penalizado pelas escritas residuais em `local_memories` em caminhos legados (`hindsight.rs`, fallback `context_engine.rs`). |
| Persistência | **8.0 / 10** | SQLite WAL com pools reader/writer separados, 22 migrações ordenadas, imutabilidade `V022` e Outbox com CAS; penalizado por ausência de checkpoint inicial em `run_with_model`. |
| Segurança | **8.2 / 10** | Segredos isolados no backend, `SecretScanner`, redação em backups, sandbox de ferramentas P0 e política fail-closed de banks; penalizado pela divergência entre docstring e gravação plaintext no fallback de `SecretStore`. |
| Testes | **7.5 / 10** | Quantidade e rigor excelentes no core/offline HTTP (193 core + 31 app offline + 386 Vitest); penalizado por `lint` rodar apenas `tsc`, mocks no frontend e ausência de validação ao vivo de APIs externas/Ollama/Tauri nativo. |
| Frontend | **7.0 / 10** | Design system consistente e remoção do formulário duplicado em Settings; penalizado por God files (`AuraChatPanel` 3.521 L, `ipcBrowserAura` 4.328 L), escrita dupla `settingsApi.set`, capacidades ausentes no chat e chunk de 978 kB. |
| Manutenibilidade | **6.8 / 10** | Módulos novos muito legíveis contrastam com arquivos gigantes, `#![allow(missing_docs)]` e caminhos duplos de execução/status. |
| Prontidão para evolução | **7.7 / 10** | Contratos e abstrações (`ProviderRuntimeResolver`, `MemoryPort`, `ProviderHttpTransport`) facilitam evolução se dívidas atuais forem fechadas com disciplina antes de acumular novas ADRs. |

### Nota geral de maturidade técnica
**7.5 / 10** — Arquitetura estruturalmente sólida no núcleo Rust e na fronteira de segurança/memória, em estágio de transição onde a consolidação dos caminhos novos sobre os legados é o fator decisivo para atingir nível de produção pleno.

### Cinco pontos mais fortes
1. Isolamento estrito de memória e autorização (`BankAuthorizer` + triggers imutáveis `V022` + zero Postgres direto no AuraDesk).
2. Outbox durável `nexora_retain_outbox` com máquina de estados, backoff, reconciliação após crash e limpeza de payload pós-conclusão.
3. Core agnóstico de UI (`auradesk-core`) com `ToolRuntimeService` P0 protegido contra path/symlink traversal e loop protegido por deadlines e detecção de repetição.
4. `ProviderRuntimeResolver` sem silent fallback e testes de protocolo HTTP reais via `TcpListener` (não apenas mocks de trait).
5. Separação de segredos em `SecretStore` fora do SQLite com `SecretScanner` e redação de backup comprovada.

### Cinco maiores riscos
1. Aposentar chaves `ai.*` na ADR-0019 sem migrar `ai_provider_status` (`ai.rs`), `AppShell`, `ipcBrowserAura` e as chaves órfãs (`ai.system_prompt`, `temperature`, `max_tokens`).
2. Acumular regras por heurística de nome de modelo enquanto o catálogo rico da ADR-0018 permanece sem persistência e desconectado do runtime.
3. Falha no botão *Testar conexão* (`provider_probe`) causar falsa impressão de quebra em provedores válidos (MiniMax, Ollama, OpenRouter).
4. Ausência de validação ao vivo contra APIs reais (OpenAI/OpenRouter/MiniMax/Ollama) mascarar diferenças sutis de payload em produção.
5. Crescimento contínuo de God files (`AuraChatPanel.tsx`, `ipcBrowserAura.ts`, `agent_runtime.rs`) reduzir velocidade e segurança de futuras refatorações.

### O que foi bem projetado
- Fronteira AuraDesk × NEXORA (`NexoraClient`, `NexoraOutboxRepository`, `BankAuthorizer`, `SecretScanner`).
- Desacoplamento de transporte HTTP (`ProviderHttpTransport`, `ProviderHttpGetTransport`).
- Precedência explícita e fail-closed de resolução de providers na ADR-0017.
- Contrato de ferramentas P0 e `EvidenceEntry` no `AgentLoop`.

### O que foi mal projetado / inacabado
- Deixar `provider_probe` fora da camada ADR-0017.
- Cortar a UI de `ai.*` na UX-AGENT-08 antes de migrar consumidores de `ai.system_prompt`/`temperature`/`max_tokens` e `ai_provider_status`.
- Implementar descoberta de capacidades na ADR-0018 sem persistência em SQLite nem ligação ao `AgentLoop` e `AuraModelSelector`.
- Manter gravações em `local_memories` ativas dentro de `hindsight.rs` e no fallback de `context_engine.rs`.

### O que precisa ser corrigido antes de continuar (ou como condição imediata)
1. **Versionar (commit organizado)** o estado atual de ADR-0017 + UX-AGENT-08 + ADR-0018 para limpar a base de trabalho antes de novas alterações.
2. Na **ADR-0019**, incluir obrigatoriamente a migração de `ai_provider_status` (`AppShell`, `ipc.ts`, `ipcBrowserAura.ts`), remoção da escrita legada no `AuraChatPanel.tsx` e definição explícita para as chaves órfãs (`ai.system_prompt`, `temperature`, `max_tokens`, `thinking`).
3. Corrigir rapidamente `provider_probe::probe` (pode ser patch independente ou primeiro passo pré-ADR-0019).

### O que pode evoluir posteriormente sem bloquear a ADR-0019
- Persistência e consumo runtime do catálogo de capacidades da ADR-0018.
- Suporte a streaming por token no `ModelProvider` e `AgentLoop`.
- Unificação de `AgentRunService::approve_step` e persistência inicial de `run_with_model`.
- Aposentadoria final das escritas em `local_memories` em `hindsight.rs` e modularização dos God files do frontend.

### Veredito final

**APROVADO COM RESSALVAS**

**Justificativa técnica:** A fundação construída (`auradesk-core`, `ProviderRuntimeResolver`, `NexoraClient`/`Outbox`/`BankAuthorizer`, `ToolRuntimeService` P0 e UI base) é arquiteturalmente consistente e não apresenta falhas P0 que invalidem o ecossistema ou impeçam a **ADR-0019**. Pelo contrário, **a ADR-0019 é exatamente a etapa necessária para eliminar a principal incoerência atual** (convivência entre `ProviderRegistry` e `settings.ai.*`), desde que: (a) as mudanças atualmente abertas no working tree sejam consolidadas antes; (b) `ai_provider_status` (`ai.rs` / `AppShell` / `ipcBrowserAura`) e o `AuraChatPanel` sejam migrados junto com o desligamento das chaves antigas; e (c) as configurações órfãs (`ai.system_prompt`, `temperature`, `max_tokens`, `thinking`) recebam destino explícito e reversível.
