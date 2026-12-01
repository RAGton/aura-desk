# AuraDesk — Estado da retomada do Agent Engine (ADR-0016)

**Data:** 2026-11-29
**Escopo desta passagem:** reconhecimento, análise de lacunas e redação da
ADR-0016. Nenhuma migration aplicada, nenhum serviço de produção alterado,
Nix Flake intacto, nenhum commit ou push realizado.

> Documento operacional (PT-BR). As ADRs em `docs/architecture/` e
> `docs/decisions/` seguem em inglês, por convenção da série.

---

## 1. O que foi encontrado

### 1.1 A ADR-0016 não existia

Nem no working tree, nem no histórico do Git, nem em qualquer branch remota.
O único registro de arquitetura com número `ADR-00NN` era a
`ADR-0014-phase1-stabilization-and-design-system.md`. A `ADR-0015` também
nunca foi commitada — o numeração tinha um buraco de um número.

Isso muda a natureza da missão: não havia uma ADR para "analisar", e sim uma
ADR para **escrever**, fundamentada nas decisões já aprovadas.

### 1.2 `docs/architecture/` estava vazio no working tree

`README.md` e `ADR-0014-...md` apareciam como **deletados** (sem commit), com o
diretório vazio desde 2026-11-29 03:05. O conteúdo dos dois arquivos está
íntegro no `HEAD` (`594d4f5`) e foi restaurado. A hipótese de reorganização
do diretório não se confirmou em nenhum artefato; o mais provável é resto de
uma sessão interrompida.

### 1.3 Não existe "arquivo principal de regras do agente"

Não há `AGENTS.md`, `CLAUDE.md`, `GEMINI.md` ou equivalente no repositório. A
"regra do agente" mais próxima e realmente operativa é a **seção 8 do
runbook** (`docs/FUTURE_IMPLEMENTATIONS_RUNBOOK.md`), que define os gates
obrigatórios de encerramento (fmt, clippy, testes, `check-strings`, lint/typecheck/test do front, E2E) e o protocolo de atualização do Hindsight ao final de cada tarefa. Ela foi respeitada nesta passagem como referência de gate — e é ela que expõe o estado real de hoje.

---

## 2. Estado real do Agent Engine (medido, não documentado)

O engine **não é greenfield**. A fundação do issue #22 foi mergeada em
`8a71bc8` e a sessão interrompida deixou um delta grande e **não commitado**
por cima. Inventário do que existe:

| Componente | Onde | Estado |
|---|---|---|
| Plano como DAG (`ExecutionPlan`, `PlanStep`) | `core/domain/agent_runtime.rs` | pronto |
| Loop (`AgentLoop`) com estados, eventos, retry, gate | `core/application/agent_runtime.rs` | pronto |
| Execução de ferramenta (`AgentToolExecutor`, `RegistryToolExecutor`, `MockToolExecutor`) | idem | pronto |
| Deadline por passo (worker thread, `agent_step_timeout:`) | idem | pronto |
| Cancelamento (`CancellationHandle` + registro global `ACTIVE_RUNS`) | idem | pronto |
| Aprovação por passo (`preflight` → `ToolExecutionDecision`) | idem | pronto |
| Trilha de eventos persistida (`agent_events`) | `V017` (não commitada) | pronto |
| Persistência do run (`agent_runs`) + `restore_from_db` | `V013` + core | pronto |
| Registro unificado de capacidades | `core/application/capability_registry.rs` | pronto |
| Context Engine (7 camadas, orçamento, compressão) | `core/application/context_engine.rs` | pronto |
| Orquestrador + planner por regras | `core/application/agents.rs::plan_goal` | parcial |
| Camada de memória unificada (Hindsight + LightRAG + local) | `auradesk/src/memory.rs` (não commitada) | pronto, **acima do core** |
| Superfície Tauri | `ipc/aura.rs` (`agents_plan_preview`, `agents_run_execute`, `agents_run_resume`) + `ipc/agents.rs` (cancel, approve, events) | pronto |
| Contrato de provider de modelo | — | **ausente** |
| Planner dirigido por LLM | — | **ausente** |
| Tool-calling em runtime | — | **ausente** |
| `MemoryPort` dentro do core | — | **ausente** |

### 2.1 Work in progress não commitado (estado de trabalho em risco)

`git status` mostra **31 arquivos modificados e 12 não rastreados**, com
~4.000 linhas adicionadas. Nada disso está no histórico. As partes que
pertencem ao Agent Engine:

- `crates/auradesk-core/src/application/agent_runtime.rs` (+899 linhas)
- `crates/auradesk-core/src/domain/agent_runtime.rs` (+95)
- `crates/auradesk-core/src/application/capability_registry.rs` (+173)
- `crates/auradesk-core/src/domain/capability_registry.rs` (+17)
- `crates/auradesk-core/src/application/context_engine.rs` (+723)
- `crates/auradesk-core/src/application/chat.rs` (+236)
- `crates/auradesk-core/src/infrastructure/migrate.rs` (+2 — registra `V017`)
- `crates/auradesk-core/migrations/V017__agent_events.sql` (novo, não rastreado)
- `crates/auradesk-core/tests/agent_runtime.rs` (+105)
- `crates/auradesk-core/tests/agent_policy_enforcement.rs` (novo, não rastreado)
- `crates/auradesk/src/ipc/agents.rs`, `ipc/context.rs`, `ipc/memory.rs`, `memory.rs` (novos, não rastreados)
- `crates/auradesk/src/{lib,runtime,ipc/mod}.rs` e `tauri.conf.json`

O restante é front-end (Agents Hub, Context Engine View, Memory Globe, chat,
localizações) e testes Vitest.

**Risco principal:** um `git checkout .` destrói o único plano de execução
persistente do Engine. Antes de qualquer refactor, isto deve ser commitado
em um branch de feature — decisão do usuário, não executada aqui.

### 2.2 Divergências entre documentação e implementação

| # | Documentação afirma | Código faz | Impacto |
|---|---|---|---|
| D-1 | Issue #22 pede "planner, orchestrator e executor" | `plan_goal` é match de palavras-chave (`lower.contains("navegador")`, …) | O plano é determinístico e não entende a intenção; nenhum plano é gerado por modelo |
| D-2 | Issue #22: "o mesmo runtime serve a interface e ao servidor MCP" | `auradesk-mcp` expõe 19 tools de domínio; nenhuma de runtime de agente | O requisito de paridade MCP segue aberto |
| D-3 | Issue #22: "status Paused/Cancelled nativos no schema" (comentário de reabertura em 2026-11-26) | `agent_runs.status` aceita apenas `planned, awaiting_approval, running, completed, blocked, failed` | `paused` e `cancelled` **não podem ser gravados**; `restore_from_db` mapeia `blocked`→`Paused` |
| D-4 | Issue #24: interface de memória desacoplada | `memory.rs` implementa `MemorySource` **em `crates/auradesk`**, acima do `auradesk-core` | O Engine (que vive no core) não pode consumir memória sem inverter a dependência de ADR-0002 |
| D-5 | Issue #24: "a UI chama `hindsightApi` diretamente" | a UI já chama `memory_search`/`memory_detail`/`memory_neighbors` (camada unificada) | A UI foi migrada; o lado do Engine é que não foi |
| D-6 | Issue #25: catálogo completo nunca vai ao modelo | a seleção contextual existe (`agents_capabilities_select`) | **Alinhado** — mas nada do catálogo ainda é enviado a um modelo, porque não há tool-calling |
| D-7 | Issue #26: Context Engine com orçamento e checkpoints | `context_engine.rs` monta as 7 camadas e comprime | **Alinhado** no núcleo; falta checkpoint/restauração e o Engine ainda não consome o `ContextPackage` |
| D-8 | `docs/architecture/README.md` indexava ADR-0014 | diretório estava vazio no working tree | Restaurado nesta passagem |
| D-9 | README raiz cita "12 ADRs" em `docs/decisions/` | há 13 arquivos (`0001`–`0013`) | Contagem desatualizada, pré-existente |

---

## 3. Estado dos gates (medido agora)

| Gate | Resultado | Observação |
|---|---|---|
| `cargo test --workspace` | ✅ **194 testes passando**, 0 falhas | inclui `agent_runtime` (9) e `agent_policy_enforcement` (6), novos e não rastreados |
| `pnpm --filter @auradesk/web typecheck` | ✅ limpo | |
| `pnpm --filter @auradesk/web test` | ✅ **50 arquivos / 331 testes** | os erros de `HTMLCanvasElement.getContext` são ruído de jsdom, não falhas |
| `cargo clippy --workspace --all-targets -- -D warnings` | ❌ **58 erros** | **pré-existente**, todos `missing_docs` em `domain/plugin.rs` (52), `application/plugins.rs` (5), `infrastructure/event_bus.rs` (1) — nenhum desses arquivos é parte do WIP. `auradesk-core` usa `#![warn(missing_docs)]`, e `-D warnings` promove a warning a erro |
| `cargo fmt --all -- --check` | ❌ **18 arquivos com diff** | **pré-existente**: 14 dos 18 não são tocados pelo WIP. O padrão de diff (quebra de cadeia de método, `vec![…]`) é a reformatação do `rustfmt` 1.8.0 (Rust 1.90.0, a versão fixada no `flake.nix`) — o código foi formatado com um `rustfmt` anterior. `cargo fmt` não foi executado, para não gerar um diff massivo fora do escopo |
| `cargo run -p auradesk-core --bin check-strings` | ❌ **57 violações** | **pré-existente**: `domain/plugin.rs` (52), `voice.rs` (15), `application/capability_registry.rs` (11), `ipc/voice.rs` (5), `event_bus.rs` (5), `application/plugins.rs` (5), `hindsight_explore.rs` (2), `lib.rs` (1), `secret_store.rs` (1). As linhas citadas em `capability_registry.rs` estão todas abaixo do primeiro hunk do WIP e são idênticas no `HEAD` — **o WIP não introduziu nenhuma violação nova** |
| Hindsight `:8919` | ✅ `{"status":"healthy","database":"connected"}` | serviço de **usuário** (`systemctl --user`), não de sistema — `systemctl status hindsight.service` responde "could not be found". Backend: PostgreSQL local (`~/.pg0`) |

### 3.1 Correção do registro histórico

A missão descrevia `hindsight.service` como serviço de sistema ativo. O estado
verificado é: unit de usuário em `~/.config/systemd/user/hindsight.service`,
`active (exited)` desde 2026-11-29 11:18, API oficial respondendo em
`127.0.0.1:8919` com pool de conexões saudável, e Postgres local como
persistência. Nada foi reiniciado ou alterado.

---

## 4. O que esta passagem **não** fez

- Não aplicou nenhuma migration (`V017` está escrita e registrada, mas não
  executada contra o banco de produção).
- Não alterou `hindsight.service`, o Postgres, os containers de voz
  (`auradesk-voice` TTS :8925, `auradesk-stt` STT :9000) nem o `flake.nix`.
- Não fez commit, push, merge, stash, reset nem branch.
- Não rodou `cargo fmt` (evita diff massivo fora de escopo).
- Não alterou código de produção — o único código tocado foi documentação.
- Não deletou nada. A restauração de `docs/architecture/` usou
  `git checkout --` sobre arquivos cujo conteúdo está integralmente no `HEAD`.

---

## 5. Plano de retomada (ordenado por dependência)

Cada etapa é uma unidade commitável. As decisões [N] da ADR-0016 precisam de
resposta antes das etapas 2 e 3.

| Etapa | Entregável | Critério de aceite |
|---|---|---|
| **0. Preservar** | Branch + commit do WIP atual | O delta de ~4.000 linhas deixa de depender do working tree |
| **1. Unificar o plano** | Uma só representação (`PlanStep`) em `plan_json`; `AgentPlanStep` sai do caminho de execução | `restore_from_db` reconstrói exatamente o plano executado; G-3 fechado |
| **2. `ModelProvider`** | Trait em `core/domain/model_provider.rs` + impl real em `auradesk` (já tem `reqwest`) + fake para teste | `auradesk-core` continua sem dependência de HTTP; teste do loop com provider falso |
| **3. Planner por modelo** | `Planner` trait + `ModelPlanner` com parser validado (tool conhecida, dependências válidas) | Plano inválido é rejeitado com erro, não executado |
| **4. Tool-calling** | `tool_calls` do provider viram passos; a resposta real alimenta a avaliação do passo | O loop decide em runtime pedir outra ferramenta; G-6 fechado |
| **5. `MemoryPort`** | Trait `recall`/`retain` no core + impl sobre a camada unificada existente | O Engine lê memória sem conhecer Hindsight/LightRAG; G-5 fechado |
| **6. Migration de status** | `V018__agent_run_status.sql` alargando o CHECK de `agent_runs.status` | `paused` e `cancelled` sobrevivem a um restart; G-4 fechado |
| **7. Cancelamento real** | Handle propagado ao handler de tool; padrão de child process de `hermes.rs` reusado | Cancelar uma execução com tool pendente não deixa processo órfão; G-7 fechado |
| **8. Superfície MCP** | Tool MCP que dispara/observa run | O mesmo runtime serve desktop e MCP; G-9 fechado |
| **9. Observabilidade** | Métricas por run, tokens, correlação run↔turn | O Control Center mostra custo e latência por execução; G-8 fechado |

Etapas 2–5 destravam o loop completo de #22. Etapas 6–9 endurecem.

---

## 6. Perguntas em aberto (bloqueiam etapas 2, 3, 5 e 6)

1. Planner por modelo: **padrão** ou **opt-in** por agente/sessão?
   Recomendação: opt-in, com o planner de regras como fallback (determinístico
   e gratuito; um planner por modelo custa round-trip e pode gerar plano inválido).
2. Onde mora a implementação do `ModelProvider`?
   Recomendação: em `crates/auradesk`, injetado como trait object — o core
   segue sem dependência de HTTP (ADR-0002).
3. Porta de memória: **porta no core** ou **adaptador no core**?
   Recomendação: porta estreita no core (`recall`/`retain`), adaptador fora.
   Uma porta `MemorySource` completa no core arrastaria conceitos de Hindsight
   para dentro do core e desfaria a separação que o workstream do Hindsight precisa.
4. A implementação da porta reaproveita `auradesk/src/memory.rs`?
   Recomendação: sim, em vez de escrever um segundo cliente Hindsight.
5. Paralelismo de passos dentro de um plano?
   Recomendação: não nesta versão (ADR §15); revisitar quando as tools
   expuserem chaves de idempotência.
6. Migration de status: aplicar junto com o código ou em separado?
   Recomendação: `V018` dedicada, aplicada separadamente, nunca automaticamente.

---

## 7. Referências

- ADR-0016: `docs/architecture/ADR-0016-agent-engine.md`
- Issues #22, #24, #25, #26 (backlog aprovado do runtime)
- ADR-0002 (core agnóstico), ADR-0011 (propose/approve), ADR-0014 (fase 1)
- Runbook: `docs/FUTURE_IMPLEMENTATIONS_RUNBOOK.md` §8 (gates de encerramento)
