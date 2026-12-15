# AuraDesk — Auditoria Global de UX/UI (Missão UX-00)

**Data:** 2026-12-14  
**Escopo:** `apps/web/src/` (auditoria integral de código-fonte, rotas, layouts, componentes, overlays e estilos)  
**Modo:** Somente leitura e diagnóstico (sem alterações de código, rotas, IPC, Rust, NEXORA ou Mapa Galáctico)

---

## 1. Fase 1 — Inventário Completo do Frontend

A inspeção de `apps/web/src/` contabilizou **66 arquivos de implementação** (excluindo arquivos `*.test.*` e `test/setup.ts`), distribuídos entre roteamento, shell, 11 views principais, 4 modos de janela standalone, 11 primitivos de UI, módulos de chat/voz/3D, hooks de estado e estilos.

### 1.1 Rotas e Modos de Execução (`apps/web/src/app/router.tsx`)

O roteador (`AppRouter`) opera em dois níveis: detecção síncrona de janela standalone (`detectStandaloneWindowMode()` via `__AURADESK_WINDOW_MODE__`, label da janela Tauri ou query param `?view=`) e `<BrowserRouter>` com **18 rotas planas**:

| Rota | Destino / Modo | Contexto | Observação Real |
|---|---|---|---|
| `/` | `<AppShell />` → `hermes` | Principal | Abre no Cockpit Aura IA + Mapa Galáctico |
| `/aura`, `/hermes` | `<AppShell />` → `hermes` | Principal | Aliases para a mesma view |
| `/dashboard` | `<AppShell />` → `dashboard` | Principal | Painel Geral + `AuraMonitoringPanel` |
| `/tasks`, `/kanban` | `<AppShell />` → `kanban` | Principal | Aliases para Tarefas & Kanban |
| `/pomodoro` | `<AppShell />` → `pomodoro` | Principal | Pomodoro & Foco |
| `/alerts`, `/reminders` | `<AppShell />` → `reminders` | Principal | Aliases para Lembretes & Alertas |
| `/reports` | `<AppShell />` → `reports` | Principal | Relatórios |
| `/sessions` | `<AppShell />` → `sessions` | Principal | Conversas & Contexto |
| `/hindsight` | `<AppShell />` → `hindsight` | Principal | Painel Hindsight / Memória NEXORA |
| `/knowledge` | `<AppShell />` → `knowledge` | Principal | Explorador LightRAG / RAGLight |
| `/agents` | `<AppShell />` → `agents` | Principal | Hub de Agentes |
| `/settings` | `<AppShell />` → `settings` | Principal | Configurações (9 sub-seções) |
| `/compact` | `<CompactPage />` | Standalone | Mini-barra flutuante (~304×104) |
| `/alert-popup` | `<AlertLockPage popupWindow />` | Standalone | Janela popup de alerta |
| `/alert-lock` | `<AlertLockPage />` | Standalone | Tela de bloqueio (ou `?backdrop=1` multi-monitor) |
| `*` | `<Navigate to="/" replace />` | Fallback | Redireciona para `/` |

> **Nota arquitetural:** Apesar de `router.tsx` declarar 15 rotas para `<AppShell />`, a navegação interna em `AppShell.tsx` **não usa `useNavigate`/`useLocation` do React Router** — ela gerencia `activeTab` via `useState` + `window.history.pushState({ tab }, "", target)` + listener `popstate` + evento Tauri `auradesk://navigate`.

### 1.2 Layouts e Navegação (`apps/web/src/app/layout/AppShell.tsx`)

- **`AppShell.tsx` (1.624 LOC):** Concentra estado de domínio global (tasks, projects, routines, proposals, reminders, alerts, pomodoro, settings, updater), polling a cada `refreshSec` (padrão 30s), listeners de eventos Tauri (`auradesk://*`), atalhos globais (`Ctrl+K` e sequências `g + tecla`) e dois modos de navegação alternáveis (`visualPrefs.navLayout`):
  - **Sidebar (`sidebarMode`: `"full"` 240px | `"icons"` 64px | `"hidden"`):** agrupada em 3 grupos (`intelligence`, `productivity`, `system`) com 11 itens.
  - **Top Nav (`topNavHidden`: boolean):** barra horizontal abaixo do header principal (`<header>`).
  - **Mobile (`< 768px`):** ambos os modos convertem-se em bottom bar fixa com scroll horizontal (`max-md:fixed max-md:bottom-0`) e labels truncados em `max-w-[46px]`.
- **Header global (`h-14`, `overflow-x-auto`):** Logo clicável (cicla sidebar ou oculta top nav), título `AuraDesk` + popover `coreMenuOpen` (status Tauri/Browser), botão `CommandPalette`, botão `CompactMode`, toggle de tema (Light/Dark), toggle `navLayout` (`sidebar`/`top`) e seletor de idioma (`pt-BR` / `en`).

### 1.3 Inventário das 15 Telas / Modos

#### A. 11 Telas Principais (dentro do `AppShell`)

| # | Tela | Arquivo(s) Principal(is) | LOC | Função Atual |
|---|---|---|---|---|
| 1 | **Aura IA (Cockpit + Mapa Galáctico)** | `features/aura-chat/AuraChatPanel.tsx`, `AuraChatSidebar.tsx`, `AuraThoughtBlock.tsx`, `AuraMarkdownView.tsx`, `components/AuraPyramidStation.tsx` *(preservado)*, `components/MemoryGlobeInspector.tsx`, `features/aura-chat/AuraVoiceSettingsModal.tsx` | 3.011 + 567 + 5.880 + 452 + 503 | Chat streaming + voz (STT/TTS/Live) + projetos locais (`localStorage`) + estação 3D/mapa galáctico + inspetor de globos de memória |
| 2 | **Conversas & Contexto** | `pages/SessionsCenterPage.tsx`, `components/ContextEngineView.tsx` | 1.119 + 607 | 3 sub-abas (`conversations`, `management`, `contextEngine`): lista, busca/filtros, metadata, orçamento de tokens, camadas de contexto e trilha de auditoria |
| 3 | **Hindsight (Memória NEXORA)** | `pages/HindsightPanelPage.tsx`, `features/hindsight/HindsightGraphView.tsx` | 3.508 + 407 | Busca global multi-escopo, lista lateral de bancos + stats do banco, 7 sub-abas (`memories`, `graph`, `mentalModels`, `documents`, `entities`, `directivesOps`, `globalHits`) |
| 4 | **LightRAG / Conhecimento** | `pages/LightRagExplorerPage.tsx` | 1.551 | Status/controle do serviço RAGLight + contadores + 4 sub-abas (`documents`, `entities`, `graph`, `search`) |
| 5 | **Hub de Agentes** | `pages/AgentsHubPage.tsx` | 2.314 | 4 sub-abas (`overview`: 8 agentes, tabela de tool policies, planner, runs e eventos; `bots`: presets + composer + grid; `skills`: catálogo + import + installer + grid; `mcp`: presets + form + cards + teste) |
| 6 | **Painel Geral (Dashboard)** | `pages/DashboardPage.tsx` + `features/aura-chat/AuraMonitoringPanel.tsx` | 857 + 377 | Grid customizável de 5 widgets (`hero` + Daily Plan, `kpis`, `next_task`, `routines`, `mini_alerts`) + seção de propostas + `AuraMonitoringPanel` (fila de propostas + log `ia_commands`) |
| 7 | **Tarefas & Kanban** | `pages/KanbanPage.tsx`, `components/KanbanBoard.tsx`, `components/TaskCard.tsx` | 372 + 422 + 494 | Toolbar de filtros, criação de projeto, criação de tarefa com campos expansíveis, importação GitHub e quadro 4 colunas (`todo`, `doing`, `waiting`, `done`) com drag-and-drop por ponteiro e edição inline |
| 8 | **Pomodoro & Foco** | `pages/PomodoroPage.tsx` | 422 | Relógio SVG circular, vínculo com tarefa, presets (`focus`, `short_break`, `long_break`), duração customizada, métricas e histórico de sessões |
| 9 | **Lembretes & Alertas** | `pages/RemindersPage.tsx` | 784 | Composer com atalhos (`+1m`, `+5m`, `+15m`, `+1h`, `Agora`), templates rápidos, toggle DND, fila de alertas ativos (com `except` inline) e lista de lembretes futuros (com edição inline) |
| 10 | **Relatórios** | `pages/ReportsPage.tsx` | 431 | 3 cards de período (`today`, `week`, `month`), gráfico SVG de 14 dias, tabela colapsável `<details>` e exportação CSV/JSON |
| 11 | **Configurações** | `pages/SettingsPage.tsx` + `pages/settings/*` (8 arquivos) | 827 + ~3.100 | Nav lateral com 9 seções (`general`, `desktop`, `focus`, `reminders`, `ai`, `hindsight`, `raglight`, `plugins`, `system`) |

#### B. 4 Modos Standalone

| # | Modo | Arquivo | LOC | Função Atual |
|---|---|---|---|---|
| 12 | **Modo Compacto** | `pages/CompactPage.tsx` | 276 | Mini-barra flutuante com relógio Pomodoro, badge de alertas, próxima tarefa e ação rápida de conclusão |
| 13 | **AlertLock (Bloqueio)** | `pages/AlertLockPage.tsx` | 292 | Bloqueio de tela fullscreen com `ReminderModal` em modo `locked` e desbloqueio de emergência (`Ctrl+Shift+U`) |
| 14 | **AlertPopup (Flutuante)** | `pages/AlertLockPage.tsx` (`popupWindow`) | — | Janela OS compacta com `ReminderModal inline` |
| 15 | **AlertLock Backdrop** | `pages/AlertLockPage.tsx` (`forceBackdrop`) | — | Fundo de bloqueio para monitores secundários |

### 1.4 Primitivos de UI e Overlays Compartilhados

- **Primitivos em `components/ui/` (11):** `Badge`, `Button`, `Dialog`, `EmptyState`, `Input`, `PageHeader`, `Select`, `Skeleton`, `Switch`, `Textarea`, `Toast`.
- **Overlays, Modais e Painéis Contextuais (7):**
  1. `CommandPalette.tsx` (430 LOC) — modal `Ctrl+K` com busca e ações rápidas.
  2. `ReminderModal.tsx` (290 LOC) — modal persistente de alerta/bloqueio (inline no browser ou standalone no Tauri).
  3. `AuraVoiceSettingsModal.tsx` (503 LOC) — modal customizado de voz neural/browser.
  4. `MemoryGlobeInspector.tsx` (452 LOC) — painel inspetor de memória flutuante sobre o Mapa Galáctico.
  5. `BackupRestoreSection.tsx` — `<Dialog>` de confirmação de importação `.zip`.
  6. Banner de atualização (`AppShell.tsx:1505-1583`) + `Toast` global (`AppShell.tsx:1496-1503`) + `Toast` duplicado local em `SettingsPage.tsx:595-608` e `ProvidersSection.tsx`.
  7. Popovers flutuantes ad-hoc sem primitivo: `coreMenuOpen` (`AppShell`), `layoutMenuOpen` e `statusMenuOpen` (`AuraChatPanel`), e Bank Explorer drawer (`AuraPyramidStation`).

---

## 2. Fase 2 — Diagnóstico de UX/UI

### 2.1 Defeitos Técnicos e Tokens Quebrados Encontrados no Código

| Severidade | Localização | Evidência Real | Impacto Visual / Funcional |
|---|---|---|---|
| **Crítico** | `CommandPalette.tsx:306` | `bg-aura-backdrop/75` | Token `--bg-backdrop` / `aura-backdrop` **não existe** em `tailwind.config.js` nem `globals.css`; o backdrop do modal fica transparente |
| **Crítico** | `ProvidersSection.tsx:284, 343` | `text-aura-text-strong` | Token **inexistente**; títulos e texto de `<select>` perdem cor semântica explícita |
| **Crítico** | `PluginsSection.tsx:174-400` | `bg-card/50`, `text-foreground`, `text-muted-foreground`, `border-border/40`, `bg-background` | Classes de template shadcn/ui padrão **não declaradas** em `tailwind.config.js` — toda a seção renderiza sem fundo de card, bordas ou hierarquia cromática correta |
| **Crítico** | `AuraMonitoringPanel.tsx:181, 324` | `.glass-panel` | Classe CSS **inexistente** em `globals.css` |
| **Alto** | `AppShell.tsx:1336` | `<header className="... overflow-x-auto">` | O popover `coreMenuOpen` (`absolute top-7`) é **recortado** pelo `overflow-x-auto` do header |
| **Alto** | `SettingsPage.tsx:529` | `overflow-y-auto` interno | Cria scroll vertical aninhado dentro do `<main overflow-y-auto>` do `AppShell` |
| **Alto** | `AuraVoiceSettingsModal.tsx:244` | `<div>` fixo sem `<Dialog />` | Falta `role="dialog"`, `aria-modal="true"`, fechamento por `Escape` e focus trap |
| **Médio** | `SettingsPage.tsx:595-608` | `<Toast>` próprio no canto inferior direito | Sobrepõe o `<Toast>` global do `AppShell` na mesma posição (`bottom-6 right-4`) |

### 2.2 Problemas de Fluxo, Redundância e Navegação

1. **Duplicação de Propostas de IA:** `DashboardPage.tsx:812-854` renderiza os cards de propostas pendentes e, imediatamente abaixo, `AppShell.tsx:1181` renderiza `<AuraMonitoringPanel />` exibindo a **mesma lista de propostas** pela segunda vez + log `ia_commands`. Enquanto isso, o badge numérico `proposals.length` aparece no item de menu **Aura IA (`hermes`)** (`AppShell.tsx:878`), não em Agentes nem no Dashboard.
2. **Command Palette (`Ctrl+K`) incompleta:** `CommandPalette.tsx:105-162` lista apenas 7 abas (`dashboard`, `kanban`, `pomodoro`, `reminders`, `reports`, `hermes`, `settings`), omitindo `sessions`, `hindsight`, `knowledge` e `agents` — embora os atalhos `g+s`, `g+h`, `g+l`, `g+g` existam no `AppShell`.
3. **Configurações `ai` fragmentadas:** `SettingsPage` → seção `ai` mistura o painel moderno multi-provider (`ProvidersSection`) com campos legados de provider único (`ai.provider`, `ai.model`, `ai.base_url`, `ai.api_key` em `settingsSchema.ts:311-399`) e ainda embute a configuração do **GitHub** (`group: "github"`), que pertence ao fluxo do Kanban.
4. **Projetos desconectados entre Chat e Tarefas:** `AuraChatSidebar` gerencia projetos próprios em `localStorage` (`auraChatProjects.ts`), enquanto `KanbanPage` usa projetos reais do SQLite (`projectsApi`). Não há indicação visual clara da separação de escopo.
5. **Controle contextual deslocado:** O botão "Personalizar Layout" do Dashboard fica renderizado dentro da Sidebar/TopNav do `AppShell` (`AppShell.tsx:991, 1066`), desaparecendo quando a sidebar está recolhida (`icons`) ou oculta (`hidden`), em vez de viver no cabeçalho do próprio `DashboardPage`.
6. **Barra mobile superlotada:** Abaixo de `768px`, os 11 itens de navegação são comprimidos em uma bottom bar fixa com scroll horizontal e rótulos cortados (`max-w-[46px]`), prejudicando toque e descoberta.
7. **Sobrecarga cognitiva em telas monolíticas:**
   - `HindsightPanelPage.tsx` (3.508 LOC) empilha `PageHeader` + formulário condicional de criar banco + barra de busca global multi-escopo + sidebar com health strip + lista de bancos + card denso de stats/camadas/contadores + 7 sub-abas de conteúdo.
   - `AgentsHubPage.tsx` (2.314 LOC) mantém formulários completos de criação (Bot, Skill, MCP) sempre expandidos acima das listas em cada sub-aba, empurrando os itens existentes para baixo da dobra.

### 2.3 Diagnóstico Resumido por Tela

| Tela | Distribuição & Densidade | Hierarquia & Consistência | Responsividade & A11y | Veredicto |
|---|---|---|---|---|
| **AppShell** | Header denso com 5 botões + idioma; dual layout `top`/`sidebar` gera manutenção dobrada | Boa semântica `aria-current`, mas `overflow-x-auto` no header corta popover | Mobile com 11 abas em bottom bar apertada | **Reestruturar** (Sidebar única retrátil + Top Context Bar) |
| **Aura IA (Cockpit)** | Equilíbrio forte entre mapa 3D e coluna de chat acoplável; composer com 2 níveis claro | Controles secundários bem recolhidos em `statusMenuOpen` e `layoutMenuOpen` | Modal de voz sem `Dialog`; header do chat quebra linha bem | **Refinar** (preservar Mapa Galáctico; padronizar modal de voz e sidebar contextual) |
| **Sessões & Contexto** | 3 sub-abas claras; `management` usa split 5/7 bem proporcionado | Usa `rounded-aura-*` consistentemente, diferente das páginas com `rounded-2xl` | Falta link direto de "Inspecionar Contexto" na linha da sessão | **Refinar** (padronizar Master-Detail e tabs) |
| **Hindsight** | **Superlotada** (3.508 LOC); busca global compete com filtro do banco selecionado | Bom uso de `HindsightGraphView`, mas painel esquerdo tem 3 blocos empilhados | Coluna lateral extensa antes do conteúdo em `< 1024px` | **Reorganizar** (sub-navegação limpa + Drawer de criação/inspeção) |
| **LightRAG** | Boa honestidade de estado offline/online com ações diretas de serviço | Mistura `aura-glass` no banner offline e `bg-aura-surface/80` no online | Grafo SVG limitado a 80 entidades sem zoom/pan (ao contrário do Hindsight) | **Refinar** (padronizar cards e adotar controles de grafo) |
| **Hub de Agentes** | **Densa** (2.314 LOC); formulários fixos no topo das sub-abas `bots`, `skills`, `mcp` | Usa `aura-glass-pill` no título de seção e `bg-aura-surface/80` nos cards | Tabela de Tools tem `min-w-[740px]` com scroll horizontal em tablet | **Reorganizar** (centralizar Propostas aqui; mover criação para Drawer/Modal) |
| **Dashboard** | Hero grande + Daily Plan + 4 KPIs + Next Task + Routines + Mini Alerts + Propostas duplicadas | Hero com gradiente pesado; botão de customização fora da página | Grid `md:grid-cols-2` adapta bem, mas fica longo com `AuraMonitoringPanel` | **Enxugar** (remover `AuraMonitoringPanel`; manter resumo único de propostas) |
| **Kanban** | Boa separação Toolbar → Composer → 4 Colunas; campos extras recolhíveis | `TaskCard` bem estruturado com `alt+Arrow` e drag handle para touch | Em `md` (2×2) funciona bem; em `< md` (1 col) é limpo | **Refinar** (padronizar superfícies; mover "Novo Projeto" para Dialog) |
| **Pomodoro** | Split 7/5 muito equilibrado entre estúdio de foco e histórico/métricas | Anel SVG claro; contraste de cores consistente | Bom suporte a tecla `Espaço` e targets de 44px nos presets | **Manter estrutura**, aplicar tokens Dark Premium |
| **Lembretes** | Composer com 6 botões de ação na mesma linha (`+1m` a `Agora`) fica largo | Mistura `aura-glass` nos blocos e `aura-glass-pill` nos itens | `datetime-local` e selects quebram bem, mas toolbar superior é densa | **Refinar** (agrupar ações de tempo e padronizar cards) |
| **Relatórios** | 3 cards de período limpos + gráfico SVG 14 dias + `<details>` tabela | Boa leitura `tabular-nums`; skeletons presentes | Gráfico tem `min-w-[560px]` com scroll horizontal em mobile | **Manter estrutura**, aplicar tokens e tooltip acessível |
| **Configurações** | Sidebar 230px + grid 2 cols; `PluginsSection` e `ProvidersSection` visualmente quebrados | Mistura 3 gerações de CSS (`slate-*`, `aura-*`, shadcn `card/foreground`) | Scroll aninhado na página; mobile transforma tabs verticais em tira horizontal | **Consolidar** (9 → 6 seções; corrigir tokens e remover scroll aninhado) |
| **Compact / AlertLock** | Foco total no objetivo; `AlertLock` tem fail-safe `Ctrl+Shift+U` exemplar | `ReminderModal` bem acessível; `CompactPage` precisa contraste mais nítido | Dimensionados para janelas OS pequenas e multi-monitor | **Refinar tokens** mantendo contratos |

### 2.4 Consolidação Recomendada (Agrupamentos e Separações)

- **Centralizar Aprovações & Auditoria:** mover `<AuraMonitoringPanel />` (Propostas + `ia_commands`) do rodapé do Dashboard para uma aba dedicada em **Agentes & Orquestração** (`AgentsHubPage`), deixando no Dashboard apenas um card compacto de resumo ("N propostas aguardando decisão → Revisar em Agentes").
- **Consolidar Configurações (9 → 6 seções):**
  1. **Geral & Aparência** (`general`: idioma, tema Dark Premium/Light Clean, densidade/intervalo de refresh)
  2. **Workspace & Desktop** (`desktop`: autostart, modo compacto, monitores, inatividade, GitHub sync do Kanban)
  3. **Foco & Rotinas** (`focus`: Pomodoro + Rotinas)
  4. **Lembretes & Alertas** (`reminders`: som, bloqueio de tela, fila, TTL de propostas, teste de bloqueio)
  5. **IA, Voz & Memória** (`ai`: Providers multi-key, parâmetros padrão de modelo, Voz neural/browser, Hindsight, RAGLight)
  6. **Plugins & Sistema** (`system`: Plugins privados N2, Updates via GitHub Releases, Logs, Backup `.zip`)
- **Unificar padrão de criação:** substituir formulários inline expansivos em `AgentsHubPage`, `HindsightPanelPage` (criar banco) e `KanbanPage` (criar projeto) pelo componente compartilhado `Dialog` ou `Drawer`.
