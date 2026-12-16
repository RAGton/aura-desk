# UX-AGENT-11 — Aura Conversational Experience

## Fase 1 — Conversation UX Foundation (UX-AGENT-11A)

**Data:** 2026-12-16  
**Status:** Concluída (aguardando autorização para Fase 2 — Streaming Real)

### 1. Auditoria Inicial (Fase Zero)
- Branch `main` (`cf2a656`), alterações locais da `UX-AGENT-10` e do `Kanban` preservadas.
- `AuraChatPanel.tsx` possuía 3.711 linhas concentrando composer, timeline de progresso, card de aprovação, voz e controle de sessão.
- `AgentLoop` utiliza `ModelProvider::complete` (sem streaming incremental por token ainda).

### 2. Componentes Extraídos e Contratos
1. **`AuraComposer`** (`apps/web/src/features/aura-chat/components/AuraComposer.tsx`)
   - Componente controlado: recebe `prompt`, `onChangePrompt`, `onKeyDown`, `onSubmit`, `sending`, `onStop`, `attachments`/`onAttachmentsChange`, `leftControls` e `rightControls`.
   - Suporta `Enter` para enviar, `Shift+Enter` para quebra de linha, seleção de arquivos, drag-and-drop, `Ctrl+V` de imagens, validação de tipo/tamanho (10 MB) e revogação de `URL.createObjectURL` no unmount/remoção.
2. **`AuraApprovalCard`** (`apps/web/src/features/aura-chat/components/AuraApprovalCard.tsx`)
   - Recebe `approval` (`runId`, `sessionId`, `toolCallId`, `toolName`, `risk`, `reason`), `busy`, `status` (`pending | processing | completed | error`), `errorMessage`, `onApprove` e `onReject`.
   - Decisão e permissão permanecem exclusivamente no backend (`agentsApi.approveStep`).
3. **`AgentExecutionTimeline`** (`apps/web/src/features/aura-chat/components/AgentExecutionTimeline.tsx`)
   - Recebe `visible`, `currentLabel` e `events` reais (`executionId`, `sessionId`, `kind`, `label`), com deduplicação por `id`.

### 3. Auditoria de Fechamento (`UX-AGENT-11A.1`)
- **`AuraComposer`:** **APROVADO COM RESSALVAS** — seleção de arquivos, preview, remoção, drag-and-drop, `Ctrl+V` de imagens, validação de tipo/tamanho (10 MB) e revogação de `ObjectURL` implementados e testados; envio efetivo de anexos via IPC (`agentsApi.runWithModel`) permanece **PENDENTE** para a Fase 2 por ausência de payload multimodal no contrato atual.
- **`AuraApprovalCard`:** **APROVADO** — preserva `runId`, `sessionId` e `toolCallId`, previne ações duplicadas (`disabled`), exibe estados `pending | processing | completed | error` e mantém autorização exclusivamente no backend.
- **`AgentExecutionTimeline`:** **APROVADO** — consome `auradesk://agent-progress` com deduplicação por `id`, sem progresso simulado ou exposição de segredos.
- **`AuraMarkdownView`:** **APROVADO COM RESSALVAS** — renderização segura sem `dangerouslySetInnerHTML`, cópia de código com feedback, e adicionada sanitização de links externos (`isSafeHref` bloqueando `javascript:`/`data:`, `rel="noopener noreferrer"`). Tabelas Markdown responsivas e syntax highlighting dedicado ficam como melhoria incremental sem dependência externa.

### 4. Limitações e Próximos Passos (Fase 2 — `UX-AGENT-11B`)
- `AuraComposer` está pronto e testado, mas a integração de envio de anexos no `AuraChatPanel` depende do contrato de payload multimodal/anexos no IPC (Fase 2).
- Streaming real (`ModelProvider::complete_stream` → `AgentLoop` → `auradesk://agent-stream`) e máquina de estados de voz (`11C`) ficam para as próximas fases.
