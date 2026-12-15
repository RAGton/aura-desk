# Evidências Antes & Depois — `UX-AGENT-01`

**URL testada:** `http://localhost:5173/` (navegador integrado do Antigravity)  
**Resoluções validadas:** `1920×1080`, `1366×768`, `1024×768`, `390×844`

---

## 1. Resumo das Correções Aplicadas

| ID | Problema | Correção Aplicada | Arquivo |
| :--- | :--- | :--- | :--- |
| **UXA-01** | `Shift+Enter` enviava mensagem (`<input type="text">`) | Substituído por `<textarea>` com auto-resize (1–8 linhas, máx. 192px), `Enter` envia, `Shift+Enter` insere `\n`, histórico `ArrowUp`/`ArrowDown` preservado para multilinha | `AuraChatPanel.tsx` |
| **UXA-02 / UXA-11** | Popovers e modal de voz ignoravam `Escape` e não restauravam foco; `backdrop-blur`/`transform` deslocava popover `fixed` | `Popover` migrado com `createPortal(..., document.body)` + clamp de viewport + `Escape` com retorno de foco ao trigger; `AuraVoiceSettingsModal` com `Escape`, `role="dialog"` e clique no backdrop | `Popover.tsx`, `AuraChatPanel.tsx`, `AuraVoiceSettingsModal.tsx` |
| **UXA-03** | Colisão de botões no header (`+ Nova sessão de chat` ocluía `aura-sessions-sidebar-btn` e badge) | Botão `+ Nova sessão` compactado para ícone `28×28` com `aria-label`/`title`, `min-w-0` no título e `shrink-0` nos controles | `AuraChatPanel.tsx` |
| **UXA-04** | `AuraChatSidebar` em `390×844` abria como overlay transparente sobre o chat | Drawer sólido (`bg-slate-950/95`) com backdrop clicável escuro e `Escape` em `< xl` (`< 1280px`) | `AuraChatPanel.tsx` |
| **UXA-05** | Botão `"Mensagem mais recente"` sobrepunha bolhas e `Copiar`/`Editar` | Movido para faixa dedicada abaixo do `aura-transcript` e acima do composer (zero oclusão) | `AuraChatPanel.tsx` |
| **UXA-06** | `dock=center` cobria `Hindsight Memória` e `Expandir Universo 3D` | Margens verticais seguras (`lg:inset-y-12 lg:max-h-[calc(100%-6rem)]`) mantendo controles do palco 3D livres | `AuraChatPanel.tsx` |
| **UXA-07** | Em `1024×768` com `AuraChatSidebar` aberta, palco 3D encolhia para `254px` | `AuraChatSidebar` atua como drawer interno sobre a coluna de chat em `< xl` (`1024px`) e coluna fixa apenas em `xl+` (`1280px+`) | `AuraChatPanel.tsx`, `auraChatLayout.ts` |
| **UXA-08** | Desktop `left`/`right` usava `lg:absolute` com compensação via `hudInset` | Split view flex real (`lg:static`, `lg:order-1`/`lg:order-2`) com `hudInsetLeftPx = 0` e `hudInsetRightPx = 0` | `AuraChatPanel.tsx` |
| **UXA-09** | `TopContextBar` / `SidebarNav` exibiam `sessions.untitledSession` literal em sessão nova | Resolvido fallback traduzido `t("sessions.untitledSession")` (`"Nova conversa Aura"`) e sincronização com `activeSessionId` | `AppShell.tsx` |
| **UXA-10** | Legenda desktop `Ctrl K` aparecia no mobile `390×844` | Legenda oculta em `< sm` (`hidden sm:flex`) e adicionada indicação de `Shift+Enter` no desktop | `AuraChatPanel.tsx`, `pt-BR.json`, `en.json` |

---

## 2. Comparativo Visual Antes vs. Depois

| Cenário & Resolução | Antes | Depois |
| :--- | :--- | :--- |
| **Split View (`1920×1080`)** | ![Antes 1920x1080](assets/ux-agent/before/before-1920x1080-initial.png) | ![Depois 1920x1080](assets/ux-agent/after/after-1920x1080-split.png) |
| **Multilinha & Composer (`1366×768`)** | ![Antes 1366x768](assets/ux-agent/before/before-1366x768-initial.png) | ![Depois Multilinha 1366x768](assets/ux-agent/after/after-1366x768-multiline.png) |
| **Scroll & `"Mensagem mais recente"` (`1366×768`)** | ![Antes Scroll 1366x768](assets/ux-agent/before/before-1366x768-scroll-overlap.png) | ![Depois Scroll 1366x768](assets/ux-agent/after/after-1366x768-scroll-fixed.png) |
| **Header & `AuraChatSidebar` (`1366×768`)** | ![Antes Sidebar 1366x768](assets/ux-agent/before/before-1366x768-sidebar.png) | ![Depois Sidebar 1366x768](assets/ux-agent/after/after-1366x768-sidebar.png) |
| **Popover Layout `dock=right` (`1366×768`)** | ![Antes Popover 1366x768](assets/ux-agent/before/before-1366x768-layout-popover.png) | ![Depois Popover Right 1366x768](assets/ux-agent/after/after-1366x768-layout-popover-right.png) |
| **Dock `center` & HUD 3D (`1366×768`)** | ![Antes Dock Center 1366x768](assets/ux-agent/before/before-1366x768-dock-center.png) | ![Depois Dock Center 1366x768](assets/ux-agent/after/after-1366x768-dock-center.png) |
| **Layout `1024×768` com Sidebar** | ![Antes 1024x768](assets/ux-agent/before/before-1024x768-layout.png) | ![Depois 1024x768](assets/ux-agent/after/after-1024x768-layout.png) |
| **Mobile (`390×844`) — Base** | ![Antes Mobile 390x844](assets/ux-agent/before/before-390x844-mobile.png) | ![Depois Mobile 390x844](assets/ux-agent/after/after-390x844-mobile.png) |
| **Mobile (`390×844`) — Sidebar Drawer** | ![Antes Mobile Sidebar 390x844](assets/ux-agent/before/before-390x844-mobile-sidebar.png) | ![Depois Mobile Sidebar 390x844](assets/ux-agent/after/after-390x844-mobile-sidebar.png) |

---

## 3. Matriz de Resultados dos Cenários (Regressão Real no Navegador)

| Cenário | Resoluções | Resultado | Observações Reais |
| :--- | :--- | :--- | :--- |
| **A — Conversa normal** | `1920×1080`, `1366×768`, `1024×768`, `390×844` | **Aprovado** | Auto-scroll funciona, sem scroll duplo, faixa `"Mensagem mais recente"` não sobrepõe bolhas nem `Copiar`/`Editar` (`jumpBelowTranscript: true`, `jumpAboveComposer: true`). |
| **B — Campo de entrada** | `1366×768` (+ unitários Vitest) | **Aprovado** | `<textarea>` multilinha confirmado (`textareaCount: 1, inputCount: 0`); `Shift+Enter` insere `\n` (`"Linha 1\nLinha 2"`); `Enter` envia e limpa; `ArrowUp` recupera histórico; vazio não envia. |
| **C — Execução do agente** | `1366×768` | **Parcial (limitação do modo browser)** | Resposta síncrona offline e feedback de TTS validados. **Não executado (requer Tauri):** streaming de tokens em tempo real e cancelamento de geração LLM (`hermes_chat_cancel` retorna `false` fora do Tauri). |
| **D — Sessões** | `1366×768`, `1024×768`, `390×844` | **Aprovado** | Criação, troca, persistência em reload, zero colisão no header (`28×28` vs `28×32`, `overlapsOpen: false`), `"Nova conversa Aura"` traduzido no `TopContextBar` e `SidebarNav`. |
| **E — Ferramentas e popovers** | `1366×768` (`right` e `center`) | **Aprovado** | `Escape` fecha `aura-status-menu-btn`, `aura-layout-popover` e `AuraVoiceSettingsModal` restaurando foco aos triggers; portal `document.body` mantém `aura-layout-popover` 100% dentro da viewport (`x=1034..1258` em `right`, `x=700..924` em `center`). |
| **F — Scroll e resoluções** | `1920×1080`, `1366×768`, `1024×768`, `390×844` | **Aprovado** | Split view `stage` + `panel` sem sobreposição no desktop (`786+340`, `1340+340`); `1024×768` preserva `stage=444px` com drawer interno; `390×844` com `horizontalOverflow: false`, `verticalOverflow: false` e drawer sólido com backdrop. |
