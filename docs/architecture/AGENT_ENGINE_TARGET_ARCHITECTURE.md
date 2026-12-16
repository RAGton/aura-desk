# ARQUITETURA-ALVO DO AGENT ENGINE (AURADESK / AURA)

- **Status da Revisão:** Arquitetura implementada de `AE-01B-FINAL` até `AE-09` (preservando `ADR-0016`..`ADR-0019` e Políticas NEXORA)
- **Data:** 2026-12-16
- **Escopo da Revisão:** Incorpora os contratos planejados de `ToolProfile` (Visibilidade vs. Autorização em Runtime), `ToolOutputTruncation` (`raw_output` / `model_output` / `truncation_metadata`), modelo de 4 camadas para `run_command` (`SandboxBackend`) e `SkillRegistry` (`SKILL.md`). Preserva `AE-01`/`AE-01B`, `ADR-0016`..`ADR-0019` e Políticas NEXORA.

---

## 1. PRINCÍPIOS FUNDAMENTAIS

1. **Um único Agent Engine central:** A Aura é um agente geral único com especializações dinâmicas carregadas sob demanda (`ToolProfile`, `SkillRegistry`, políticas e contexto), nunca múltiplos `AgentLoop`s duplicados.
2. **Separação de estado:**
   - **AuraDesk** é proprietário do estado operacional (`AgentRun`, `AgentTaskState`, `ExecutionCheckpoint`, `chat_sessions`, `chat_messages`).
   - **NEXORA** é dependência cognitiva externa acessada exclusivamente via API HTTP loopback oficial (`NexoraMemoryAdapter` + `Outbox`), sem acesso direto ao PostgreSQL e sem escrita permanente em `local_memories`.
3. **Execução desacoplada da UI:** O `Execution Runtime` (`AE-02`) rodará em background no backend Rust, independente da janela de chat aberta.
4. **Visibilidade ≠ Autorização:** Perfis de ferramentas (`AE-04`) filtram o que o modelo vê; `Permission Manager` (`ToolRuntimeService::authorize` + `ToolPolicyService`) no backend Rust sempre decide o que pode executar.
5. **Provedores e integrações substituíveis:** `ModelProvider`, `MCP Client` e `SandboxBackend` são interfaces desacopladas; ferramentas externas (MCP) e Skills passam obrigatoriamente pelo `Permission Manager`.

---

## 2. DIAGRAMA DA ARQUITETURA-ALVO

```mermaid
flowchart TD
    UI["Frontend (AuraChatPanel / Control Center)"] <-->|"IPC + Streams (agent-progress, agent-stream [AE-03])"| IPC["IPC Layer (crates/auradesk/src/ipc)"]
    IPC -->|"start / resume / cancel / approve"| ExecRT["Execution Runtime [AE-02] (Workers + ActiveRunRegistry)"]
    ExecRT <-->|"Snapshot / Restore / Validate [AE-01/01B]"| Ckpt["Execution Checkpoint Manager"]
    Ckpt <-->|"Persistência Transacional"| Persist["AgentRun Persistence (SQLite)"]
    ExecRT -->|"Drives"| Loop["AgentLoop Único (Observe -> Reason -> Act -> Verify)"]

    Loop <-->|"ExecutionPlan / Replan [AE-05]"| Planner["Planner"]
    Loop <-->|"Criteria / Evidence Check [AE-05]"| Verif["VerificationEngine"]
    Loop <-->|"Record / Query [AE-05]"| Ledger["EvidenceLedger"]
    Loop <-->|"Token Budget / Compaction [AE-06]"| Ctx["Context Engine"]
    Loop -->|"Lazy Load SKILL.md (No Privilege Escalation) [AE-07]"| Skills["Skill Registry"]
    Loop -->|"Generate / Stream (Capability-Aware) [AE-03]"| ProvRT["Provider Runtime + Streaming Layer"]
    Loop -->|"Visible Tools (ToolProfile) [AE-04]"| CapVis["Capability Visibility Resolver"]
    Loop -->|"Execute + Truncate Output [AE-04]"| ToolRT["Tool Runtime"]

    Ctx <-->|"Recall / Retain (HTTP API)"| Nexora["NEXORA Adapter + Outbox"]
    CapVis -->|"Reads Catalog"| ToolReg["Capability / Tool Registry"]
    ToolRT -->|"Authorize / HITL (Always Backend)"| Perm["Permission Manager"]
    Perm -->|"Allowed"| ToolReg
    ToolReg --> Native["P0 & Native Capabilities"]
    ToolReg --> MCP["MCP Client (Outbound stdio) [AE-04]"]
    ToolReg --> Desktop["Desktop Runtime [AE-08]"]
    Native -->|"run_command"| Sandbox["SandboxBackend + ProcessManager [AE-04/AE-09]"]
```

---

## 3. RESPONSABILIDADES E PROPRIEDADE DE ESTADO

| Componente | Estado Atual | Proprietário de Estado? | Responsabilidade Principal |
|---|---|---|---|
| **Execution Runtime** | Parcial (`AE-01` implementado; background em `AE-02`) | Sim (`ActiveRunRegistry`) | Gerenciar ciclo de vida de `AgentRun`, cancelamento, retomada e reconciliação de órfãos. |
| **Execution Checkpoint Manager** | Implementado (`AE-01/01B`) | Sim (via SQLite) | Criar snapshots versionados de `AgentTaskState` (`CHECKPOINT_VERSION = 1`, SHA-256), validar integridade e detectar operações incertas (`NeedsReconciliation`). |
| **AgentLoop** | Implementado (`run_with_model_inner`) | Não | Orquestrar o ciclo único `Observe -> Reason -> Act -> Verify` por iteração. |
| **Capability Visibility Resolver** | Planejado (`AE-04`) | Não | Resolver `ToolProfile` ativo + capabilities do modelo (`supports_tools`) para compor a lista de `ToolDefinition` exposta ao modelo. Nunca concede permissão. |
| **Permission Manager** | Parcial (`ToolRuntimeService::authorize` + `ToolPolicyService`) | Não (lê políticas do SQLite) | Avaliar risco por argumento, impedir bypass por MCP/Skills/Planner, exigir HITL (`AwaitingApproval`) e registrar trilha auditável. |
| **Tool Runtime + Truncation** | Parcial (`ToolRuntimeService`; truncamento em `AE-04`) | Não | Executar ferramentas autorizadas respeitando concorrência (`DEC-11`), timeouts, idempotência e contrato `ToolOutputTruncation`. |
| **SandboxBackend + ProcessManager** | `ProcessManager` existente; `SandboxBackend` planejado (`AE-09`) | Sim (processos em execução) | Gerenciar daemons/timeouts (`AE-04`) e aplicar isolamento real de SO (`Bubblewrap`/`Landlock`/namespaces + limites de recursos) em `AE-09`. |
| **Context Engine** | Existe (`ContextEngineService`), integração ao loop em `AE-06` | Não | Gerenciar orçamento de tokens em camadas, compactação segura, consumo de `ToolOutputTruncation` e recall dinâmico do NEXORA. |
| **Skill Registry** | `register_skills` desconectado; completo em `AE-07` | Não | Descobrir, validar `SKILL.md` (`references/`, dependências acíclicas, proveniência) e carregar instruções sob demanda sem elevar privilégios. |
| **Planner / Verification / EvidenceLedger** | Planejado (`AE-05`) | `EvidenceLedger` no checkpoint | Decompor objetivos multi-etapa em DAG, coletar evidências e validar critérios antes de `Completed`. |
| **Provider Runtime + Streaming** | Multi-provider existente; streaming em `AE-03` | Não | Resolver provider/modelo, consultar capabilities persistidas (`DEC-12`), fazer streaming `auradesk://agent-stream` quando suportado e fallback seguro. |
| **MCP Client (Outbound)** | Planejado (`AE-04`) | Não | Gerenciar processos `stdio` com timeout/cleanup e expor ferramentas ao `CapabilityRegistry` (risco inicial `High`). |
| **Desktop Runtime** | Planejado (`AE-08`) | Não | Operar desktop Linux (`xdg-desktop-portal`, `AT-SPI2`, DBus, fallback X11) atrás do `Permission Manager`. |

---

## 4. CONTRATOS PRINCIPAIS (EXISTENTES E PLANEJADOS)

### 4.1. Execution Checkpoint Manager (Existente — `AE-01`/`AE-01B`)
- **Persistido:** `run_id`, `session_id`, `bank_scope`, `status`, `iteration`, `provider_kind`, `model_id`, `system_prompt`, `timestamp`, `integrity_hash` (SHA-256), `AgentTaskState` (`messages`, `tool_records` com `ToolExecutionPhase`, `pending_approval` com `args_hash`, `approved_fingerprints`).
- **Reconstruído (zero segredos):** Credenciais resolvidas em runtime via `SecretStore` + `ProviderRuntimeResolver`.

### 4.2. Tool Profiles e Visibilidade vs. Autorização (Planejado — `AE-04`)
- **`ToolProfile`:** Conjuntos nomeados (`ReadOnly`, `Minimal`, `FileTools`, `NonDestructive`, `FullCoding`, `Custom`) com inclusão/exclusão mutuamente exclusivas.
- **`ResolvedCapabilities`:** Interseção entre `ToolProfile`, `CapabilityStatus::Available` e `supports_tools` do modelo.
- **Invariante:** Estar em `ResolvedCapabilities` apenas torna o schema visível ao modelo; a execução continua sujeita a `ToolRuntimeService::authorize` (`Allow` / `Deny` / `RequireApproval`).

### 4.3. Tool Output Truncation (Planejado — `AE-04` / `AE-06`)
- **`raw_output`:** Saída bruta limitada por teto rígido de memória na captura; submetida ao `secret_scanner` antes de qualquer persistência temporária.
- **`model_output`:** Conteúdo reduzido ao `ToolOutputBudget` (tokens), preservando início (ou início + cauda de erro conforme categoria) com aviso explícito de truncamento e contagem omitida para o modelo.
- **`truncation_metadata`:** `truncated: bool`, `original_bytes`, `original_estimated_tokens`, `retained_tokens`, `strategy`, referência opcional com TTL.

### 4.4. RunCommand em 4 Camadas (Planejado — `AE-04` / `AE-09`)
1. **Timeout:** prazo máximo por execução (`ERR_COMMAND_TIMEOUT`).
2. **Lifecycle (`ProcessManager`):** flag explícita para daemons (`enable_daemons`), `process_status`, `process_terminate` e cleanup vinculado ao `CancellationHandle`.
3. **Permissões (`Permission Manager`):** validação de `cwd`, flags perigosas e HITL para `High`/`Critical`.
4. **Sandbox OS (`SandboxBackend` — `AE-09`):** isolamento real de filesystem/rede/CPU/memória com detecção de suporte no host e política fail-closed quando exigido.

### 4.5. Skills (`SKILL.md`) (Planejado — `AE-07`)
- **Manifesto:** `SKILL.md` (frontmatter YAML: `name`, `description`, `version`, `allowed_tools`, `dependent_tools`, `dependent_skills`) + pasta `references/`.
- **Invariantes:** Carregamento lazy sob orçamento do `ContextEngineService`, detecção de ciclos em `dependent_skills`, sanitização anti-injection para origem `workspace`/`user`, execução no mesmo `AgentLoop` e zero elevação de privilégios.
