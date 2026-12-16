# ANÁLISE ARQUITETURAL DE REFERÊNCIA — GOOGLE ANTIGRAVITY SDK VS. AURADESK

- **Status:** Análise Arquitetural e Planejamento Documental (`AE-REFERENCE-01` — Nenhuma implementação autorizada)
- **Data:** 2026-12-16
- **Escopo:** Avaliar os conceitos de *Tools and Skills* do Google Antigravity SDK (`google-antigravity`) apresentados como referência e definir como incorporá-los (ou rejeitá-los) no Agent Engine próprio do AuraDesk (Tauri + Rust + SQLite + React/TypeScript + NEXORA HTTP).
- **Nota de Proveniência:** Este documento distingue explicitamente:
  - **Confirmado no código AuraDesk:** fatos observados diretamente em `crates/auradesk-core` e `crates/auradesk`.
  - **Material de referência fornecido:** documentação do Google Antigravity SDK (`google-antigravity` `v0.1.24`, visão geral e seção *Tools and skills*) apresentada pelo usuário.
  - **Inferência arquitetural:** propostas de adaptação e desenho para as fases `AE-02`, `AE-03`, `AE-04`, `AE-06`, `AE-07` e `AE-09`.

---

## 1. VISÃO GERAL DA REFERÊNCIA

De acordo com a documentação fornecida pelo usuário, o Google Antigravity SDK (`google-antigravity`) é uma biblioteca Python assíncrona (`v0.1.24`) organizada em três camadas (`Agent` -> `Conversation` -> `Connection`) que se comunica por WebSocket local (protobuf serializado em JSON) com um binário Go embarcado (`localharness`).

Na superfície de ferramentas e extensões (*Tools and skills*), o SDK adota cinco padrões relevantes para o AuraDesk:

1. **Tool Groups (`BuiltinTools`)**: coleções nomeadas (`default()`, `read_only()`, `nondestructive()`, `minimal()`, `file_tools()`, `all_tools()`, `none()`, `deprecated()`) para compor listas de exposição.
2. **Separação Visibilidade vs. Autorização em Runtime**: `CapabilitiesConfig` (`enabled_tools` / `disabled_tools`) remove ferramentas do prompt/declarações do modelo; `policies` (`allow`, `deny`, `ask_user`, `workspace_only`, `auto`) avalia cada chamada efetiva em runtime com base em argumentos e contexto.
3. **Truncamento de Saída (`ToolOutputTruncationConfig`)**: limite por orçamento estimado de tokens (`max_tokens`), preservando o prefixo inicial, descartando o excedente e anexando aviso explícito de truncamento ao modelo.
4. **Configuração de Execução de Shell (`RunCommandConfig`)**: separação explícita entre daemons em background (`enable_daemons`), limite de tempo (`timeout_seconds`) e sandbox de sistema operacional (`enable_sandbox`).
5. **Skills (`SKILL.md`)**: diretórios de especialização com frontmatter (`name`, `description`), pasta `references/` para carregamento sob demanda e declaração de ferramentas/dependências (`allowed_tools`, `dependent_tools`, `dependent_skills`).

---

## 2. COMPARAÇÃO COM A ARQUITETURA ATUAL DO AURADESK

| Dimensão | AuraDesk Atual (Confirmado no Código) | Referência Antigravity SDK | Avaliação |
|---|---|---|---|
| **Motor de Execução** | `AgentLoop` único em Rust (`crates/auradesk-core/src/application/agent_runtime.rs`), `AgentRunService`, `ExecutionCheckpointManager` (AE-01/AE-01B). | Binário Go `localharness` + wrapper Python (`Agent`, `Conversation`, `Connection`). | **Manter Rust próprio.** Substituir quebraria SQLite, Tauri IPC, checkpoints e `BankAccessScope`. |
| **Catálogo de Ferramentas** | `CapabilityRegistry` (`capability_registry.rs`) unifica 19 built-ins (`capabilities.rs`), P0 coding tools, MCP records e `AgentSkillRecord`; `select_for_prompt` faz pruning por intenção, mas sem perfis formais por modo. | `BuiltinTools` helpers (`read_only()`, `minimal()`, `nondestructive()`, `file_tools()`) + `CapabilitiesConfig` (`enabled_tools` / `disabled_tools`). | **Aproveitar padrão de Tool Profiles** sobre o `CapabilityRegistry` existente (`AE-04`). |
| **Autorização** | `ToolRuntimeService::authorize` valida schema, classifica `ToolRisk` por argumentos (`classify_tool_risk`) e consulta `ToolPolicyService` em SQLite (`Allow`, `RequireApproval`, `Deny`). `AgentLoop` pausa e persiste `ExecutionCheckpoint`. | `policies` (`allow`, `deny`, `ask_user`, `workspace_only`, `auto`) avaliadas em runtime após a exposição via `CapabilitiesConfig`. | **Conceito já alinhado.** Formalizar a fronteira Visibilidade (`CapabilityProfile`) vs. Autorização (`Permission Manager`) (`AE-04` / `AE-09`). |
| **Saída de Ferramentas** | `ToolResult` sem orçamento unificado de tokens para saída; `trim_model_history` corta em `max_history_messages` (40 mensagens). | `ToolOutputTruncationConfig(max_tokens=...)` preserva início e injeta aviso explícito de truncamento para o modelo. | **Aproveitar e evoluir (`AE-04` / `AE-06`)**: separar `raw_output`, `model_output` e `truncation_metadata`. |
| **Execução de Processos** | `ProcessManager` (`infrastructure/tool_runtime/terminal.rs`) suporta `run_command`, `process_status`, `process_terminate` com `default_timeout_ms` e `CancellationHandle`, mas sem sandbox real de SO ou limites cgroup/rlimit. | `RunCommandConfig` (`enable_daemons`, `timeout_seconds`, `enable_sandbox`) + `manage_task` automático. | **Aproveitar separação conceitual (`AE-04` / `AE-09`)**, exigindo backend real de sandbox no Linux antes de declarar isolamento. |
| **Skills** | `CapabilityRegistry::register_skills` aceita `AgentSkillRecord`, mas desconectado do `AgentLoop` (gap já registrado na `DEC-07`). | `SKILL.md` com frontmatter, `references/`, carregamento lazy, `allowed_tools`, `dependent_tools`, `dependent_skills`. | **Aproveitar formato e carregamento lazy (`AE-07`)**, mantendo `AgentLoop` único e bloqueando escalonamento de privilégios. |
| **Memória Cognitiva** | `ContextEngineService` (7 camadas) + `NexoraMemoryAdapter` + `Outbox` via HTTP API loopback; `BankAccessScope` isolado por projeto/sessão. | Não possui equivalente ao NEXORA; usa compactação e `CompactionConfig`. | **Manter NEXORA independente**; integrar orçamento de saída de ferramentas ao `ContextEngineService` (`AE-06`). |

---

## 3. CONCEITOS APROVEITÁVEIS VS. CONCEITOS NÃO APROVEITÁVEIS

### 3.1. Conceitos Aproveitáveis (com adaptação para Rust/Tauri)
1. **Perfis declarativos de ferramentas (`ToolProfile`)**: agrupamentos semelhantes a `read_only`, `minimal`, `nondestructive`, `file_tools` para reduzir ruído de schemas e tokens no prompt conforme modo ou especialidade.
2. **Separação estrita Visibilidade vs. Autorização**: perfil controla apenas o que o modelo vê; `ToolRuntimeService` + `Permission Manager` no backend Rust sempre decidem o que pode executar.
3. **Truncamento orientado a tokens com aviso explícito**: protege a janela de contexto sem enganar o modelo sobre dados omitidos.
4. **Configuração explícita de processos (`RunCommandConfig`)**: distingue timeout, ciclo de vida de daemons (`process_status` / `process_terminate`), política de permissão e isolamento de SO.
5. **Formato `SKILL.md` com carregamento lazy**: frontmatter estruturado, pasta `references/`, dependências declaradas e ciclo único no `AgentLoop`.

### 3.2. Conceitos Rejeitados / Não Aproveitáveis
1. **Runtime externo em Python + Go `localharness` via WebSocket/protobuf**: introduziria um segundo runtime, duplicaria estado de execução, quebraria `ExecutionCheckpointManager` (AE-01) e aumentaria a superfície de ataque e empacotamento no Tauri/NixOS.
2. **Acoplamento a presets/APIs de um único ecossistema (Gemini/Vertex)**: o AuraDesk já possui `ProviderRuntime` multi-provider (ADR-0017/0018/0019).
3. **`policy.allow_all()` como padrão permissivo em produção**: incompatível com a postura de segurança do AuraDesk (`RequireApproval` / `Deny` por risco de argumento).
4. **Subagentes/Workflows paralelos (`INVOKE_SUBAGENT`, `RUN_WORKFLOW`) no núcleo atual**: explicitamente fora de escopo até que `AE-02`..`AE-05` consolidem o `AgentLoop` único, `Planner` e `VerificationEngine`.
5. **Confiança implícita em `allowed_tools` de Skills**: no AuraDesk, uma Skill pode solicitar visibilidade ou declarar dependência de ferramenta, mas jamais conceder permissão ou contornar o `Permission Manager`.

---

## 4. ANÁLISE ARQUITETURAL DETALHADA POR DOMÍNIO

### 4.1. Tool Profiles e Capability Registry (`AE-04`)
- **Problema atual:** O `CapabilityRegistry` já consolida 19 built-ins, ferramentas P0 (`filesystem`, `terminal`, `git`, `verification`), registros MCP e Skills, mas a seleção para o prompt depende de `select_for_prompt` por tags/intenção sem perfis determinísticos por modo operacional.
- **Proposta:** Introduzir no domínio de `capability_registry` estruturas declarativas (nomes sugeridos: `ToolProfile`, `CapabilityProfile`, `ResolvedCapabilities`):
  - `ToolProfile` define conjuntos nomeados (`ReadOnly`, `Minimal`, `FileTools`, `NonDestructive`, `FullCoding`, `Custom`) via listas de inclusão/exclusão mutuamente exclusivas (espelhando a validação `enabled_tools` vs. `disabled_tools` do SDK).
  - `CapabilityProfile` associa um `ToolProfile` ao modo da sessão (ex.: chat consultivo, coding autônomo, auditoria read-only) ou a uma Skill ativa.
  - `ResolvedCapabilities` cruza o perfil ativo com: (1) disponibilidade no `CapabilityRegistry` (`CapabilityStatus::Available`), (2) capabilities reais do modelo/provider (`supports_tools` via `DEC-12`), e (3) filtros de sessão/workspace.
- **Regra inviolável:** `ToolProfile` filtra **apenas visibilidade** (quais `ToolDefinition` vão para o `ModelRequest`). Ele **nunca** autoriza execução.

### 4.2. Visibility vs. Runtime Authorization (`AE-04` / `AE-09`)
- **Capability Visibility (Camada de Exposição):** decide quais ferramentas o modelo enxerga. Reduz custo de tokens, evita alucinação de chamada de ferramenta inapropriada e isola modos consultivos (`ReadOnly`).
- **Runtime Authorization (Camada de Segurança no Backend Rust):** `ToolRuntimeService::authorize` + `Permission Manager` avaliam **toda** chamada recebida do modelo, mesmo que a ferramenta esteja visível:
  - Inspeciona argumentos reais (ex.: flags destrutivas em `run_command`, acesso a `.env`, chaves SSH, tokens, caminhos fora do workspace / symlinks via `ERR_PATH_TRAVERSAL` / `ERR_SYMLINK_ESCAPE`).
  - Resolve em `Allow`, `Deny` ou `RequireApproval`.
  - Quando `RequireApproval`, integra-se diretamente ao fluxo `AE-01`: `ExecutionCheckpointManager` persiste `PendingToolApproval` com `args` originais e `args_hash`, pausa em `AwaitingApproval` e exige validação humana antes da execução única.
  - Emite registro auditável da decisão sem expor segredos.

### 4.3. Tool Output Truncation (`AE-04` / `AE-06`)
- **Problema atual:** Ferramentas como `run_command`, `read_file` ou busca podem retornar payloads grandes sem orçamento formal de tokens alinhado ao `ContextEngineService`.
- **Proposta de contrato tripartido:**
  - `raw_output`: saída bruta limitada por teto rígido de memória/bytes na captura do processo/arquivo (para evitar OOM). Não deve ser retida indefinidamente em memória ou no histórico enviado ao modelo.
  - `model_output`: representação truncada pelo orçamento de tokens da ferramenta/execução (`ToolOutputBudget`), preservando o início (ou início + cauda de erro para logs de build/testes, conforme estratégia por categoria) e anexando aviso explícito ao modelo indicando quantos tokens/bytes foram omitidos e como inspecionar o restante (ex.: leitura paginada por faixa de linhas).
  - `truncation_metadata`: estrutura com `truncated: bool`, `original_bytes`, `original_estimated_tokens`, `retained_tokens`, `strategy`, e referência opcional a artefato/evidência temporária.
- **Política de retenção e segurança:**
  - Aplicar redação de segredos (`secret_scanner.rs`) **antes** de persistir `truncation_metadata`, `EvidenceLedger` ou retornar `model_output`.
  - Definir retenção limitada para saídas brutas espelhadas em disco/SQLite (TTL por execução ou limite por run) para não inflar o banco local.

### 4.4. RunCommandConfig e Isolamento (`AE-04` / `AE-09`)
O conceito `RunCommandConfig` deve ser decomposto em **quatro camadas distintas** no AuraDesk para evitar falsa sensação de segurança:
1. **Timeout (`timeout_ms` / `timeout_seconds`):** já parcialmente suportado por `ProcessManager`; define prazo máximo de execução síncrona ou por comando antes de `ERR_COMMAND_TIMEOUT`.
2. **Controle de Ciclo de Vida (`enable_daemons`, `process_status`, `process_terminate`):** controla se `run_command` pode promover processos em background e expõe ferramentas pareadas de inspeção/encerramento, com cleanup garantido no cancelamento (`CancellationHandle`) e no shutdown do `Execution Runtime`.
3. **Restrição de Permissões (Policy / Workspace):** valida `cwd` autorizado, bloqueia comandos proibidos e exige HITL para risco `High`/`Critical` (`ToolRuntimeService::authorize`).
4. **Sandbox Real de Sistema Operacional (`SandboxBackend`):** abstração no backend Rust (`Noop` explícito vs. `Bubblewrap`/`Landlock`/`firejail`/namespaces Linux + `rlimit`/cgroups para CPU/memória/rede).
   - **Regra crítica:** `enable_sandbox = true` **nunca** pode ser aceito silenciosamente como "isolado" se o backend não conseguir comprovar a disponibilidade do mecanismo no host Linux/NixOS. Deve falhar fechado (`Deny` / erro explícito de sandbox indisponível) ou degradar apenas sob política explícita configurada pelo usuário.

### 4.5. Skills via `SKILL.md` (`AE-07`)
- **Estrutura e Parsing:** Diretórios de Skills por proveniência (`builtin`, `workspace`, `user`) contendo `SKILL.md` (frontmatter YAML com `name`, `description`, `version`, `allowed_tools`, `dependent_tools`, `dependent_skills`) e subdiretório opcional `references/`.
- **Carregamento Lazy e Execução:** No início do turno, apenas metadados leves (`name`, `description`) entram no índice de descoberta; o corpo de `SKILL.md` e arquivos em `references/` são carregados sob demanda quando a especialidade é ativada, respeitando o orçamento do `ContextEngineService` (`AE-06`).
- **Resolução de Dependências e Limites:**
  - Grafo direcionado de `dependent_skills` com detecção obrigatória de ciclos e limite máximo de profundidade/tamanho de contexto.
  - Cache com invalidação por hash/mtime do arquivo.
- **Segurança e `AgentLoop` único:**
  - Skills **especializam o mesmo `AgentLoop`**; nunca instanciam um loop paralelo.
  - `allowed_tools` e `dependent_tools` atuam sobre a **visibilidade** (pedindo ativação no `CapabilityProfile`), mas **jamais** elevam privilégios ou ignoram o `Permission Manager`.
  - Conteúdo de Skills de origem `workspace` ou `user` é tratado como dado não confiável sujeito a sanitização contra prompt injection e bloqueio de diretivas que tentem suprimir políticas de aprovação.

---

## 5. COMPATIBILIDADE COM RUST/TAURI E RISCOS DE CÓPIA DIRETA

### 5.1. Compatibilidade com Rust e Tauri
- **Enums e Traits idiomáticos:** `ToolProfile`, `PolicyRule`, `SandboxBackend` e `SkillManifest` encaixam-se naturalmente em enums e traits Rust fortemente tipados e serializáveis via `serde`, mantendo contratos estáveis no `auradesk-core` sem acoplar a Tauri.
- **Persistência em SQLite:** `ExecutionCheckpoint`, `ToolPolicyService` e `ContextEngineService` já usam `rusqlite` no backend; os novos metadados (truncamento, cache de capabilities, registro de processos) seguem o mesmo padrão sem necessidade de daemon externo.

### 5.2. Riscos de Copiar Diretamente o SDK
1. **Perda da garantia de retomada (`AE-01`):** o modelo `policies` + REPL em memória do SDK não resolve crash/approval resume persistido; no AuraDesk, toda decisão `ask_user` precisa continuar passando pelo `ExecutionCheckpointManager` e `ToolExecutionRecord`.
2. **Ilusão de sandbox (`enable_sandbox = true`):** copiar apenas o campo booleano sem implementar e validar isolamento real no kernel Linux/NixOS criaria vulnerabilidade crítica.
3. **Inchaço de contexto por Skills:** carregar `SKILL.md` + `references/` sem integrar ao `ContextEngineService` (`AE-06`) causaria estouro de janela de contexto em modelos locais ou de menor contexto.
4. **Conflito com NEXORA:** qualquer tentativa de transformar Skills em proprietárias de memória de longo prazo violaria o isolamento do NEXORA (`bank_id` + API HTTP loopback).
