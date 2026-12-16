# DECISÕES ARQUITETURAIS PENDENTES — AGENT ENGINE

- **Status da Revisão:** Decisões `DEC-01`..`DEC-15` implementadas em `AE-01B-FINAL`..`AE-09` (ver suítes `ae_01`..`ae_09` em `crates/auradesk-core/tests/`)
- **Data:** 2026-12-16
- **Escopo da Revisão:** Preserva `DEC-01`..`DEC-12`, formaliza a revisão de `DEC-07` (com histórico de alteração) e registra `DEC-13`, `DEC-14` e `DEC-15` decorrentes da análise do Google Antigravity SDK.

---

## DEC-01 — Contrato de Retomada de Execução com Modelo (`agents_step_approve` / `agents_run_resume`)
- **Fase:** AE-01 (Implementada em `AE-01`/`AE-01B`)
- **Decisão adotada:** `agents_step_approve(approve=true)` restaura o checkpoint via `ExecutionCheckpointManager` e retoma `run_with_model_context` diretamente, mantendo `agents_run_resume` para runs recuperados/pausados.

## DEC-02 — Modelo de Execução Assíncrona e Limite de Concorrência
- **Fase:** AE-02
- **Recomendação:** Pool assíncrono com `Semaphore` configurável (ex.: default 2–4 runs globais) + lock lógico por `session_id` + reconciliação de órfãos no startup.

## DEC-03 — Contrato de Streaming e Capabilities Explícitas
- **Fase:** AE-03
- **Recomendação:** Evento `auradesk://agent-stream` (deltas por `run_id` e `iteration`) separado de `auradesk://agent-progress`, consultando `supports_streaming` antes de abrir stream, com fallback não-streaming.

## DEC-04 — Transporte e Segurança para MCP Outbound
- **Fase:** AE-04
- **Recomendação:** Transporte `stdio` primeiro, lifecycle gerenciado com timeout/cleanup, proveniência explícita e risco padrão `High` (`RequireApproval`) no `Permission Manager`.

## DEC-05 — Fronteira entre Planner Estruturado e Loop Reativo
- **Fase:** AE-05
- **Recomendação:** Roteamento leve que aciona `Planner` apenas para objetivos multi-etapa, mantendo caminho rápido para perguntas simples e exigindo `VerificationEngine` + `EvidenceLedger` quando o plano estiver ativo.

## DEC-06 — Estratégia em Camadas para Token Budgeting e Compactação
- **Fase:** AE-06
- **Recomendação:** Estratégia em camadas: (a) `context_window` validada do modelo, (b) tokenizer específico quando justificável, (c) estimativa conservadora apenas como fallback, (d) margem de segurança para system prompt/tools, preservando `PendingToolApproval`, `bank_id` e `EvidenceLedger`.

## DEC-07 — Formato, Proveniência e Escopo de Skills Dinâmicas (Revisada em `AE-REFERENCE-01`)
- **Fase:** AE-07
- **Decisão atual (AE-ROADMAP-01):** Adotar `SKILL.md` com frontmatter YAML, proveniência (`builtin`, `workspace`, `user`), versionamento e carregamento lazy sem alterar políticas do `Permission Manager`, iniciando `SkillRegistry` após `AE-04` e integrando ao `Context Engine` (`AE-06`).
- **Problema identificado:** A definição anterior não especificava como tratar subdiretórios `references/`, declarações de ferramentas (`allowed_tools`, `dependent_tools`) e encadeamento entre Skills (`dependent_skills`), nem limites contra ciclos ou inchaço de contexto.
- **Proposta:** Estender o contrato de `SKILL.md` para suportar opcionalmente:
  - `references/` carregado exclusivamente sob demanda (lazy), dentro do orçamento de tokens do `ContextEngineService` (`AE-06`);
  - `allowed_tools` e `dependent_tools` interpretados apenas como solicitação de visibilidade ao `ToolProfile` (`AE-04`), jamais como concessão de permissão;
  - `dependent_skills` resolvido com detecção obrigatória de ciclos e limite máximo de profundidade/tamanho;
  - sanitização anti-injection e bloqueio de diretivas privilegiadas para origens `workspace`/`user`.
- **Justificativa:** Permite reaproveitar o padrão modular e econômico em tokens observado no Antigravity SDK sem abrir brechas de segurança ou criar loops paralelos.
- **Impacto:** Afeta `SkillRegistry` (`AE-07`), `ToolProfile` (`AE-04`) e `ContextEngineService` (`AE-06`).
- **Compatibilidade:** Compatível com `AgentSkillRecord` e `CapabilityRegistry::register_skills` existentes via mapeamento aditivo de metadados.
- **Riscos:** Prompt injection em skills de projeto (`workspace`) e explosão de contexto por `references/` extensos; mitigados por sanitização, limites rígidos e orçamento de tokens.
- **Alternativas consideradas:** (a) Carregar toda a pasta da Skill no turno 0 (rejeitada por consumo excessivo de tokens); (b) Permitir que `allowed_tools` sobreponha `ToolPolicyService` (rejeitada por violar segurança no backend).

## DEC-08 — Stack de Automação Desktop Linux (Wayland, NixOS e X11)
- **Fase:** AE-08
- **Recomendação:** `xdg-desktop-portal` + `AT-SPI2` (DBus) + input controlado (`libei`/`ydotool`) com fallback X11, atrás do `Permission Manager`.

## DEC-09 — Formato e Versionamento de Checkpoints (`Execution Checkpoint Manager`)
- **Fase:** AE-01 (Implementada em `AE-01`/`AE-01B`)
- **Decisão adotada:** `ExecutionCheckpoint` versionado (`CHECKPOINT_VERSION = 1`) com `integrity_hash` (SHA-256) e zero segredos persistidos.

## DEC-10 — Política de Recuperação e Idempotência de Efeitos Externos
- **Fase:** AE-02 (parcialmente aplicada em `AE-01B` via `ToolExecutionPhase::ExecutionStarted`)
- **Recomendação:** Registrar início (`tool_call_id` + `started_at`) antes da execução e conclusão depois; no recovery, operações não-idempotentes sem resultado vão para `NeedsReconciliation`.

## DEC-11 — Política de Concorrência por Ferramenta
- **Fase:** AE-04
- **Recomendação:** Metadados explícitos por ferramenta (`read_only`, `idempotent`, `resource_scope`, `max_concurrency`, `requires_approval`) antes de habilitar paralelismo read-only.

## DEC-12 — Estratégia de Persistência e Consumo de Capabilities (ADR-0018)
- **Fase:** AE-03
- **Recomendação:** Persistir cache de capabilities descobertas por `provider_kind + model_id` (`supports_streaming`, `supports_reasoning`, `supports_tools`, `capabilities_source`, `capabilities_confidence`) consultado pelo `ProviderRuntime`, mantendo fallback seguro em baixa confiança.

## DEC-13 — Separação Estrita entre `ToolProfile` (Visibilidade) e `Permission Manager` (Autorização em Runtime)
- **Fase:** AE-04 (com reforço em `AE-09`)
- **Decisão atual / Contexto:** `CapabilityRegistry::select_for_prompt` faz pruning por intenção/tags, mas não existe separação formal entre perfis de visibilidade por modo operacional e políticas de autorização em runtime.
- **Problema identificado:** Sem perfis formais (`ReadOnly`, `Minimal`, `FileTools`, `NonDestructive`), o modelo recebe schemas desnecessários; sem fronteira explícita, perfis ou Skills poderiam ser confundidos com autorização.
- **Proposta:** Adotar `ToolProfile` / `CapabilityProfile` como filtro exclusivo de visibilidade pré-modelo (`ResolvedCapabilities`) e manter `ToolRuntimeService::authorize` + `ToolPolicyService` como autoridade única pós-chamada no backend Rust (`Allow`, `Deny`, `RequireApproval`).
- **Justificativa:** Reduz ruído e tokens mantendo defesa em profundidade no backend.
- **Impacto:** `capability_registry.rs`, `tool_runtime.rs`, `agent_runtime.rs`.
- **Compatibilidade:** Totalmente aditivo sobre `CapabilityRegistry` e `ToolPolicyService`.
- **Riscos:** Divergência entre o que o modelo vê e o que é negado em runtime; mitigado por mensagens estruturadas de `ERR_POLICY_DENIED`.
- **Alternativas consideradas:** (a) Confiar apenas na remoção de visibilidade sem checagem em runtime (rejeitada: modelo ou prompt injection pode forjar chamada); (b) Expor sempre todas as ferramentas (rejeitada: alto custo de tokens e maior erro de seleção).

## DEC-14 — Contrato de Truncamento de Saída de Ferramentas e Retenção de Evidências
- **Fase:** AE-04 (execução) e `AE-06` (orçamento/compactação)
- **Decisão atual / Contexto:** Não há orçamento unificado de tokens para saídas de ferramentas; `trim_model_history` corta apenas por contagem fixa de mensagens (`40`).
- **Problema identificado:** Saídas extensas de `run_command`, leitura de arquivos ou MCP podem estourar a janela de contexto ou ocultar o motivo da omissão para o modelo.
- **Proposta:** Introduzir o contrato `raw_output` (limitado em memória e redigido por `secret_scanner`), `model_output` (truncado por orçamento de tokens com preservação de início/trecho crítico e aviso explícito ao modelo) e `truncation_metadata` (com retenção limitada por TTL se houver spillover).
- **Justificativa:** Protege o orçamento do `ContextEngineService` e dá transparência ao modelo para inspecionar faixas específicas quando necessário.
- **Impacto:** `tool_runtime.rs`, `context_engine.rs`, `agent_runtime.rs`, futuro `mcp_client`.
- **Compatibilidade:** Aditivo sobre `ToolResult`; não quebra `ExecutionCheckpoint`.
- **Riscos:** Perda de linhas de erro no final de logs grandes; mitigado por estratégia configurável por categoria (ex.: cabeça + cauda em logs de erro).
- **Alternativas consideradas:** (a) Truncar silenciosamente por caracteres (rejeitada: degrada raciocínio do modelo); (b) Persistir integralmente toda saída bruta no SQLite (rejeitada: risco de crescimento ilimitado do banco e vazamento de dados).

## DEC-15 — Decomposição em 4 Camadas para `run_command` e Abstração `SandboxBackend`
- **Fase:** AE-04 (timeout/lifecycle/permissão) e `AE-09` (sandbox OS real)
- **Decisão atual / Contexto:** `ProcessManager` (`terminal.rs`) implementa `run_command`, `process_status`, `process_terminate` e timeout, mas sem isolamento real de sistema operacional.
- **Problema identificado:** Copiar um booleano `enable_sandbox` sem backend OS real criaria falsa garantia de segurança no Linux/NixOS.
- **Proposta:** Separar explicitamente: (1) timeout, (2) lifecycle de daemons (`enable_daemons` + cleanup no `Execution Runtime`), (3) política de permissão no backend, e (4) trait `SandboxBackend` (`AE-09`, ex.: `Bubblewrap`/`Landlock`/namespaces + limites de recursos) com detecção explícita de suporte no host e comportamento **fail-closed** quando sandbox é exigido e indisponível.
- **Justificativa:** Evita acoplamento prematuro a uma única ferramenta de sandbox e garante honestidade operacional em ambientes Linux/NixOS variados.
- **Impacto:** `infrastructure/tool_runtime/terminal.rs`, `application/tool_runtime.rs`, políticas de segurança (`AE-09`).
- **Compatibilidade:** Preserva assinaturas atuais de `ProcessManager` em `AE-01`..`AE-03` e evolui incrementalmente em `AE-04` e `AE-09`.
- **Riscos:** Indisponibilidade de `bwrap` ou restrições de unprivileged user namespaces em alguns kernels; mitigado por detecção de host e erro explícito sem degradação silenciosa.
- **Alternativas consideradas:** (a) Aceitar `enable_sandbox = true` como no-op quando indisponível (rejeitada: vulnerabilidade crítica); (b) Acoplar diretamente a Docker/container pesado por comando (rejeitada: latência e peso incompatíveis com desktop app).
