# UX-AGENT-03 — Evidências Antes / Depois & Comparação Técnica

**Data:** 2026-12-15  
**Ambiente:** Vite Dev (`http://localhost:5173/`) no navegador integrado + containers locais Podman (`auradesk-voice` `127.0.0.1:8925`, `auradesk-stt` `127.0.0.1:9000`).

---

## 1. Comparação Técnica da Pirâmide 3D (Anterior vs. Atual)

A inspeção direta do commit `HEAD` (`git show HEAD:apps/web/src/components/AuraPyramidStation.tsx`) confirma que **a tecnologia de renderização foi 100% preservada**:

| Aspecto | Implementação Anterior (`HEAD`) | Implementação Atual (UX-AGENT-03) |
|---|---|---|
| **Camada de fundo espacial** | `<AuraSpaceBackdrop contained immersive galaxyDark />` (WebGL) | `<AuraSpaceBackdrop contained immersive galaxyDark />` (WebGL idêntico) |
| **Camada da pirâmide e grafo 3D** | HTML5 `<canvas>` (`ctx = canvas.getContext("2d")`) com projeção 3D/4D customizada (`rotateView`, `projectView`, `project4Dto3D`) em arquivo monolítico de ~5880 linhas | Mesmo motor `<canvas>` 2D com projeção 3D/4D, modularizado em `pyramid/pyramidMath.ts`, `pyramid/galaxyTopology.ts`, `pyramid/pyramidRenderer.ts`, `pyramid/BankExplorerDrawer.tsx` e `pyramid/NodePreviewCard.tsx` |
| **Performance 60fps** | `createRadialGradient` recriado por nó/pulso; arestas desenhadas 1 a 1; `measureText` sem cache; `mem-${idx}` por índice | Cache de sprites de glow (`drawGlowSprite`); batching de arestas inativas por `(kind, rgb)`; cache de `measureText`; cálculo único por frame de `voiceHarmonic` e `dilation`; IDs determinísticos (`getFallbackMemoryId`) |
| **Estados da Aura** | `idle`, `thinking`, `speaking` (senoide sintética), `listening` | `idle`, `thinking`, `processing`, `tool-execution`, `speaking` (amplitude real via `AnalyserNode`), `error` + satélites reais de modelos ativos (`activeModels`) |
| **Acessibilidade e ponteiro** | Sem `tabIndex`/teclado no canvas; hover causava re-render completo | `tabIndex={0}`, setas orbitam câmera, `+`/`-` zoom, `Escape` fecha drawer/seleção, `activePointerIdRef` multi-touch, hover isolado em `NodePreviewCard` |

### Sobre a menção a "Canvas 2D" no `pyramidRenderer.ts`
O termo **Canvas 2D** refere-se exclusivamente à API nativa do browser (`canvas.getContext("2d")`) que já era usada em `HEAD` para projetar matematicamente os vértices 3D/4D (`Vec3`/`Vec4`) da pirâmide, pétalas, pentachoron e nós orbitais em 60fps — **em conjunto com** o canvas WebGL do `AuraSpaceBackdrop` (estrelas, nebulosas, buraco negro e galáxia espiral). Nenhuma engine foi removida nem substituída por animação CSS.

---

## 2. Identidade Aura (Antes vs. Depois)

| Local na Interface | Antes | Depois |
|---|---|---|
| Painel Geral (`dashboard.proposalsTitle`) | `"Propostas do Hermes AI"` / `"Hermes AI Proposals"` | `"Propostas da Aura"` / `"Aura Proposals"` |
| Ajustes — Provedor IA (`settings.items.aiProvider.hermesCli`) | `"Hermes CLI"` | `"Aura CLI"` |
| Status da Aura (`hermes.cliOnline` / `cliOffline`) | `"Hermes CLI detectado..."` / `"Hermes CLI offline..."` | `"Aura CLI detectado..."` / `"Aura CLI offline..."` |
| Toggle de streaming (`hermes.useCliLabel`) | `"Transmitir via Hermes CLI"` | `"Transmitir via Aura CLI"` |
| Importador externo de skills (`agentsHub.skills.*`) | `"Importar do Antigravity / Hermes"` (`~/.hermes/skills`) | **Preservado** (ferramenta externa de importação, não branding AuraDesk) |
| Contratos internos (chaves JSON, IPC `hermes_*`, Rust) | `hermes_chat_send`, `hermes.*` | **Preservados** |

*Observação honesta da QA visual:* durante os primeiros milissegundos de hidratação antes de `i18n` resolver as chaves, a pílula de status exibiu brevemente a chave `hermes.station.aiOffline`; na tabela histórica de auditoria do banco local aparecem registros antigos com `actor = "hermes"` criados em execuções anteriores.

---

## 3. Evidências Visuais (Screenshots Reais)

### Antes (UX-AGENT-02)
- Header / Sidebar organizados antes da árvore expansível por projeto (`1366×768`):
  ![Sidebar organizada UX-AGENT-02](./assets/ux-agent-02/ux02-sidebar-organized-1366x768.png)

### Depois (UX-AGENT-03)

1. **Pirâmide 3D + Núcleo Holográfico + WebGL Backdrop (`1920×1080`, estado Idle + satélite real `offline · MiniMax-M3.1-Flash`):**
   ![Pirâmide 3D e WebGL 1920x1080](./assets/ux-agent-03/ux03-pyramid-webgl-1920x1080.png)

2. **Universo 3D Expandido (`1366×768`, modo `Modo Pirâmide` / `Expandir Universo 3D` com nós Hindsight rotulados):**
   ![Universo 3D expandido 1366x768](./assets/ux-agent-03/ux03-pyramid-expanded-1366x768.png)

3. **Árvore Expansível de Projetos com 3 Conversas Independentes (`1366×768`, projeto `MultiChatQA` expandido com `Alpha msg 101`, `Beta msg 202`, `Gamma msg 303`):**
   ![Árvore de Projetos com 3 chats 1366x768](./assets/ux-agent-03/ux03-projects-tree-3chats-1366x768.png)

4. **Menu de Status com Identidade Aura (`1366×768`, `Aura CLI offline — analisador local de propostas ativo`):**
   ![Menu de status Aura 1366x768](./assets/ux-agent-03/ux03-status-menu-1366x768.png)

5. **Configurações AI Provider (`1366×768`, `Aura CLI`):**
   ![Configurações Aura CLI 1366x768](./assets/ux-agent-03/ux03-settings-aura-ia-1366x768.png)

---

## 4. Cenários Testados na QA Real (Navegador Integrado `http://localhost:5173/`)

| Cenário | Resultado | Observações |
|---|---|---|
| Identidade Aura (Status Menu, Painel Geral, Configurações) | **Aprovado** | Zero referências de produto `Hermes` visíveis após hidratação |
| Pirâmide 3D + WebGL Backdrop (`1920×1080` e `1366×768`) | **Aprovado** | 2 canvases presentes (`AuraSpaceBackdrop` WebGL + `AuraPyramidStation` Canvas 2D), zero erros de console |
| Voz TTS no Navegador (`POST /__voice/v1/audio/speech`) | **Aprovado** | HTTP `200`, reprodução, `Parar voz`, `Ouvir` e replay sem erros |
| Projeto `MultiChatQA` com 3 chats independentes (`Alpha`, `Beta`, `Gamma`) | **Aprovado** | Históricos isolados por chat, recolher/expandir funcional, persistência após reload e aba `Comum` separada |
| Áudio audível no aplicativo Tauri instalado (`/run/current-system/sw/bin/auradesk`) | **Pendente** | Exige rebuild Nix do `flake.nix` para incluir `gst-plugins-base/good/bad` e `pipewire` no `GST_PLUGIN_SYSTEM_PATH_1_0` do wrapper instalado |

---

## 5. Adicional — Seletor de Modelo no Chat (UX-AGENT-03)

### Arquitetura e Fonte Única de Verdade
- **Componente:** `apps/web/src/features/aura-chat/AuraModelSelector.tsx` (`buildAvailableModelGroups` + `AuraModelSelector`) utilizando primitivos do Design System (`Popover`, `Button`, `Badge`) e tokens `aura-*`.
- **Posicionamento:** inserido no cabeçalho de `AuraChatPanel.tsx` imediatamente à esquerda do controle de configurações de voz (`Volume2`), com modo compacto responsivo e sem sobreposição em `1920×1080`, `1366×768` e `1024×768`.
- **Fonte única de verdade (zero estado paralelo):**
  - Lê providers reais habilitados via `providersApi.list()`, combinados apenas com `aiStatus` / `activeSession` reais quando aplicável (nunca fabrica providers/modelos).
  - Ao trocar de modelo sem sair da conversa (`handleSelectModel`), atualiza a sessão ativa via `sessionsApi.update(activeSessionId, { provider, model })`, sincroniza `providersApi.setActive` (quando há `providerId`) e `settingsApi.set("ai.provider" / "ai.model")`, recarrega o estado (`loadData()`) e exibe feedback via `<Toast>` (`role="status"`).
  - `agentsApi.runWithModel` recebe `model: activeSession.model` quando há modelo real configurado (preservando o comportamento padrão sem `model` quando `activeSession.model === "offline"`).
  - Durante execução ativa (`sending || streaming`), o seletor bloqueia trocas silenciosas e exibe aviso explícito (`hermes.modelSelector.busyWarning`).
  - Correção complementar em `apps/web/src/lib/ipc.ts`: `BrowserDbState` e `loadBrowserDb()` passaram a preservar `aiProviders` no fallback de navegador (`localStorage`).

### Evidências Visuais (Antes vs. Depois)

- **Antes (cabeçalho sem seletor de modelo, `1366×768`):**
  ![Cabeçalho sem seletor de modelo](./assets/ux-agent-03/before-model-selector-1366x768.png)

- **Depois (seletor `qwen3:8b` ativo ao lado do botão de voz, sem sobreposição em `1024×768`):**
  ![Seletor de modelo no cabeçalho 1024x768](./assets/ux-agent-03/after-model-selector-1024x768.png)

### Matriz de Validação

| Verificação | Resultado | Escopo / Observações |
|---|---|---|
| `tsc --noEmit` + `pnpm --filter @auradesk/web run lint` | **Aprovado** | 0 erros após edição final (`Toast` + `ipc.ts`) |
| `pnpm --filter @auradesk/web test` | **Aprovado** | 61 arquivos de teste, 382 testes aprovados (`AuraModelSelector.test.tsx`: 3/3 cobrindo agrupamento/destaque ativo, bloqueio durante execução + modo compacto, e troca/persistência + `[role="status"]` + envio em `agentsApi.runWithModel`) |
| `pnpm --filter @auradesk/web build` | **Aprovado** | `tsc -b --noEmit && vite build` concluído em 2.13s |
| QA ao vivo no navegador integrado (`1920×1080`, `1366×768`, `1024×768`) | **Aprovado (pré-Toast)** | Confirmado posicionamento ao lado da voz, zero sobreposição de bounding boxes nas 3 resoluções, agrupamento por provider, troca na mesma conversa (`ollama` · `qwen3:8b`) e persistência após `page.reload()` (`BROWSER_HOST_FACTS`: `visited_origins: http://localhost:5173`) |
| Re-verificação ao vivo pós-`Toast` + pós-`loadBrowserDb` (`aiProviders`) | **Bloqueado / Pendente** | Nova tentativa de subagente de navegador retornou `NO_ACTIVE_WEBVIEW_BROWSER` (`no active webview browser windows connected to Language Server`); persistência de `aiProviders` e feedback `role="status"` validados via Vitest |
| Execução nativa no runtime Tauri desktop | **Pendente** | Validação desktop nativa não executada nesta etapa |

---

## 6. Atualização UX-AGENT-04 — QA Visual `1366×768` e `1920×1080`

- **`1366×768` (`http://127.0.0.1:5173/`):** **Aprovado** (`BROWSER_HOST_FACTS`: `visited_origins: http://127.0.0.1:5173`, zero `ConsoleErrors` no HUD). Confirmados Pirâmide 3D + WebGL Backdrop, identidade Aura, árvore recolhível `Conversas e pastas` e `[data-testid="aura-model-selector-btn"]` ao lado do botão de voz sem sobreposição (`chatHeaderOverlaps: []`). Observação menor: ao recolher e reabrir a sidebar de conversas em `1366×768`, o painel `Estação Neural Aura` estreitou de `482px` para `400px` e o botão `Centralizar` quebrou para uma segunda linha sobre a pílula `auto · auto`.
  - Evidência: ![QA UX-AGENT-04 1366x768](./assets/ux-agent-04/ux04-qa-1366x768.png)
- **`1920×1080` (`http://127.0.0.1:5173/`):** **Bloqueado na re-execução UX-AGENT-04** (`WINDOW_CLOSED_OR_RELOADED` ao redimensionar a janela do host do navegador). Evidência anterior em `1920×1080` permanece registrada em `./assets/ux-agent-03/ux03-pyramid-webgl-1920x1080.png`.
