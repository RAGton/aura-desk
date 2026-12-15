# AuraDesk — Plano de Redesign Tela-a-Tela (Missão UX-00)

**Data:** 2026-12-14  
**Escopo:** Todas as **15 telas/modos identificados** + **Overlays Globais** (`CommandPalette`, `AuraVoiceSettingsModal`, `ReminderModal`).  
**Restrições:** Plano de especificação sem implementação imediata. `AuraPyramidStation.tsx` (Mapa Galáctico), rotas, IPC, Rust e NEXORA preservados integralmente.

---

## 1. Shell Global (`AppShell.tsx`)

- **Problema atual:** Dual layout (`top`/`sidebar`) com código duplicado; `<header overflow-x-auto>` corta o popover `coreMenuOpen`; controles de tema/idioma poluem a barra superior; mobile com 11 abas numa bottom bar truncada (`46px`).
- **Objetivo:** Fornecer um chassi previsível com Sidebar retrátil (`240px` / `64px` / drawer `<768px`), Top Context Bar de `48px` e contexto ativo discreto.
- **Nova disposição:**
  - **Sidebar (esquerda):** Brand mark + 4 domínios (*Workspace*, *Execução*, *Inteligência*, rodapé *Sistema*) + faixa contextual compacta (projeto/sessão ativa + provider ativo).
  - **Top Context Bar (`48px`):** Botão collapse sidebar + Breadcrumb (`Domínio / Tela`) + pills ao vivo (Pomodoro / Alertas / Propostas) + botão `Ctrl+K` + botão Modo Compacto.
- **Componentes:** `SidebarNav`, `TopContextBar`, `Popover`, `Toast` (canal único global).
- **Responsividade:** `>= 1280px` sidebar `240px` padrão; `768–1279px` rail `64px` padrão; `< 768px` drawer overlay acionado pela Top Context Bar.

```text
+-----------------------------------------------------------------------+
| [=] Workspace / Painel do Dia      [● 18:42 Foco] [2 Alertas] [Ctrl+K]|  48px Top Context Bar
+----------------+------------------------------------------------------+
| WORKSPACE      |                                                      |
|  * Aura IA     |                                                      |
|    Painel Dia  |                                                      |
| EXECUCAO       |              <main> Área de Conteúdo                 |
|    Tarefas [5] |              max-w-[1440px] mx-auto p-6             |
|    Pomodoro    |                                                      |
|    Lembretes   |                                                      |
|    Relatórios  |                                                      |
| INTELIGENCIA   |                                                      |
|    Sessões     |                                                      |
|    Hindsight   |                                                      |
|    LightRAG    |                                                      |
|    Agentes [3] |                                                      |
| -------------- |                                                      |
| Contexto:      |                                                      |
| Aura Main · AI |                                                      |
| SISTEMA        |                                                      |
|    Config.     |                                                      |
+----------------+------------------------------------------------------+
     240px / 64px
```

---

## 2. Telas de Workspace & Execução

### 2.1 Aura IA — Cockpit + Mapa Galáctico (`AuraChatPanel.tsx`, `AuraChatSidebar.tsx`)
- **Problema atual:** `AuraVoiceSettingsModal` não usa `<Dialog />`; `statusMenuOpen` e `layoutMenuOpen` usam divs absolutas manuais; `AuraChatSidebar` mistura filtros de projetos locais com lista de sessões sem separação visual clara.
- **Objetivo:** Manter a imersão do Mapa Galáctico (`AuraPyramidStation` 100% preservado) enquanto a coluna de chat ganha tipografia, espaçamento e controles padronizados.
- **Nova disposição:** Coluna de chat acoplável (`left`/`right`/`center`) com header limpo (título da sessão, `+ Nova`, `Layout` via `Popover`, `Voz` abrindo `Dialog`, `Limpar`, `Recolher`), faixa de projeto vinculado, transcript com `AuraThoughtBlock` + `AuraMarkdownView` e composer de 2 níveis.
- **Hierarquia:** Mapa Galáctico ao fundo (`z-0`); coluna de chat (`z-30`, glass controlado por `.aura-galaxy-chrome-scope`); drawer interno de sessões/projetos recolhível.
- **Componentes:** `AuraPyramidStation` (preservado), `MemoryGlobeInspector`, `Dialog` (para `AuraVoiceSettingsModal`), `Popover`, `Button`, `Badge`.
- **Responsividade:** Desktop split ou overlay lateral; `< 1024px` chat ocupa altura principal com estação recolhida/expansível no topo e `AuraChatSidebar` em drawer overlay.

```text
+-----------------------------------------------------------------------+
| [HUD Telemetria: Apex | Hindsight | RAGLight]      [Busca Galáxia]   |
|                                  +----------------------------------+ |
|                                  | [=] Nova Sessão    [Layout][Voz] | |
|      MAPA GALÁCTICO 3D           |----------------------------------| |
|    (AuraPyramidStation.tsx       | Transcript (Thought + Markdown)  | |
|     preservado integralmente)    |                                  | |
|                                  |----------------------------------| |
| [i] Menu Status                  | [Chips] + [Composer Voz / Texto] | |
+----------------------------------+----------------------------------+
```

### 2.2 Painel Geral / Dashboard (`DashboardPage.tsx`)
- **Problema atual:** Propostas aparecem duplicadas (`DashboardPage` + `AuraMonitoringPanel` no `AppShell`); botão "Personalizar Layout" fica preso na sidebar; Hero ocupa altura excessiva com gradiente pesado.
- **Objetivo:** Visão executiva limpa do dia (máx. 1 dobra em 1440×900) com ação rápida de foco, plano diário, KPIs e resumo único de propostas.
- **Nova disposição:**
  1. `PageHeader` com botão **"Personalizar Layout"** integrado no canto direito.
  2. **Linha 1 (Hero + Plano Diário):** card único horizontal compacto (saudação + CTA de foco à esquerda; notas e estado do plano diário à direita).
  3. **Linha 2 (4 KPIs `StatTile`):** Tarefas Pendentes, Concluídas Hoje, Minutos de Foco, Lembretes Pendentes.
  4. **Linha 3 (Grid 2 colunas):** Próxima Tarefa + Criação Rápida (esq.) | Rotinas Ativas com toggles (dir.).
  5. **Linha 4 (Resumo Operacional 2 colunas):** Alertas Ativos (esq.) | Resumo de Propostas Pendentes com link *"Revisar em Agentes →"* (dir., removendo `AuraMonitoringPanel` daqui).
- **Componentes:** `PageHeader`, `StatTile`, `Surface`, `Button`, `Badge`, `Switch`, `Skeleton`, `EmptyState`.
- **Responsividade:** `>= 768px` grid 2 colunas (4 cols nos KPIs); `< 768px` empilhamento 1 coluna (2×2 nos KPIs).

### 2.3 Tarefas & Kanban (`KanbanPage.tsx`, `KanbanBoard.tsx`, `TaskCard.tsx`)
- **Problema atual:** Formulário inline de "Novo Projeto" aparece no meio da página; `KanbanPage` alterna `rounded-2xl` e `rounded-aura-md` na mesma tela.
- **Objetivo:** Fluxo contínuo de captura, filtragem e movimentação de tarefas em 4 colunas.
- **Nova disposição:**
  1. `PageHeader` com ações `Novo Projeto` (abre `Dialog`) e `Importar GitHub`.
  2. Toolbar única: Busca + Filtro Prioridade + Filtro Projeto + Limpar.
  3. Barra de criação rápida de tarefa (campos avançados recolhidos por padrão).
  4. Quadro 4 colunas (`todo`, `doing`, `waiting`, `done`) com drag-and-drop e edição inline/drawer no `TaskCard`.
- **Componentes:** `PageHeader`, `Dialog`, `Surface`, `ConfirmButton`, `Badge`, `Input`, `Select`, `Skeleton`.
- **Responsividade:** `>= 1024px` 4 colunas; `768–1023px` 2×2; `< 768px` 1 coluna empilhada com drag via grip handle.

### 2.4 Pomodoro & Foco (`PomodoroPage.tsx`)
- **Problema atual:** Usa `.aura-glass` em vez de superfícies tonais limpas; falta `Skeleton` inicial.
- **Objetivo:** Estúdio de foco livre de distrações.
- **Nova disposição:** `PageHeader` + grid 12 colunas (`7 cols` Estúdio de Foco com anel SVG, indicador de ciclos, seletor de tarefa e botões de início/pausa/conclusão; `5 cols` 2 `StatTile` + lista rolável de histórico).
- **Componentes:** `PageHeader`, `Surface`, `StatTile`, `Button`, `Select`, `Input`, `Badge`, `Skeleton`.
- **Responsividade:** `>= 1024px` 7/5; `< 1024px` empilhado com timer no topo.

### 2.5 Lembretes & Alertas (`RemindersPage.tsx`)
- **Problema atual:** Composer com 5 botões de tempo + input + botão "Agora" gera quebra irregular; mistura estilos `aura-glass` e `aura-glass-pill`.
- **Objetivo:** Triagem rápida de alertas disparados e agendamento ágil de novos lembretes.
- **Nova disposição:** `PageHeader` (com badge de fila + toggle DND) → Composer estruturado (linha 1: título + presets agrupados; linha 2: nota, som, recorrência, data/hora; linha 3: templates rápidos) → Seção Alertas Ativos (prioridade visual) → Seção Próximos Lembretes.
- **Componentes:** `PageHeader`, `Surface`, `ConfirmButton`, `Button`, `Input`, `Select`, `Badge`, `EmptyState`.
- **Responsividade:** `< 768px` botões de preset quebram em grid 2×3.

### 2.6 Relatórios (`ReportsPage.tsx`)
- **Problema atual:** Mistura classes `slate-*` com tokens `aura-*` na legenda e barras.
- **Objetivo:** Leitura comparativa clara de Hoje, Semana e Mês + evolução de 14 dias.
- **Nova disposição:** `PageHeader` (com Exportar CSV / JSON) → 3 cards de período (`today`, `week`, `month`) → Gráfico SVG 14 dias → Tabela detalhada colapsável.
- **Componentes:** `PageHeader`, `Surface`, `StatTile`, `Button`, `Badge`, `Skeleton`, `EmptyState`.
- **Responsividade:** 3 cols `>= 768px`, 1 col `< 768px`; gráfico com scroll horizontal suave em telas estreitas.

---

## 3. Telas de Inteligência & Automação

### 3.1 Conversas & Contexto (`SessionsCenterPage.tsx`, `ContextEngineView.tsx`)
- **Problema atual:** Usa botões estilizados manualmente como tabs; lista de conversas não tem atalho direto para abrir a aba de Context Engine daquela sessão.
- **Objetivo:** Gerenciar ciclo de vida de sessões e auditar orçamento/camadas de contexto.
- **Nova disposição:** `PageHeader` (`+ Nova Sessão`) → `Tabs` (`Conversas`, `Gerenciamento`, `Motor de Contexto`) → Barra de busca/filtros → Conteúdo (Lista ou Master-Detail 5/7 em Gerenciamento, ou Gauge + 7 Camadas + Auditoria no Motor de Contexto).
- **Componentes:** `PageHeader`, `Tabs`, `Surface`, `ConfirmButton`, `Skeleton`, `EmptyState`, `Badge`.
- **Responsividade:** Master-Detail empilha em `< 1024px`.

### 3.2 Hindsight / Memória NEXORA (`HindsightPanelPage.tsx`)
- **Problema atual:** Tela mais densa do app (3.508 LOC): 7 sub-abas + busca global multi-escopo sempre visível + sidebar dupla (health + lista de bancos + stats detalhados) + formulários inline.
- **Objetivo:** Separar claramente **exploração do banco selecionado** da **busca global** e **criação de banco**.
- **Nova disposição:**
  1. `PageHeader` com ações `+ Criar Banco` (abre `Dialog`) e `Atualizar`.
  2. Barra compacta de Busca Global (colapsável ou direcionando para a aba `Resultados Globais`).
  3. Layout Master-Detail (`3 cols` sidebar de Bancos + Health pill compacto | `9 cols` workspace do banco selecionado com `Tabs`: `Memórias`, `Grafo`, `Modelos Mentais`, `Documentos`, `Entidades`, `Diretivas & Ops`, `Busca Global`).
  4. Inspeção de memória/documento/entidade abre em `Drawer` lateral direito ou painel dedicado sem deslocar a lista.
- **Componentes:** `PageHeader`, `Tabs`, `Dialog`, `Drawer`, `Surface`, `ConfirmButton`, `HindsightGraphView`, `Skeleton`.
- **Responsividade:** `< 1024px` seletor de banco vira dropdown no topo para não empurrar o conteúdo.

```text
+-----------------------------------------------------------------------+
| [Brain] Hindsight NEXORA                  [+ Criar Banco] [Atualizar] |
| [Busca Global: ________________________] [Escopos: H | L | Local] [->] |
+-------------------+---------------------------------------------------+
| ● Daemon Online   | [Memórias] [Grafo] [Modelos] [Docs] [Ent.] [Ops]  |
|-------------------|---------------------------------------------------|
| BANCOS (3)        | Filtro: [Todas] [world] [experience] [obs.]       |
| > aura-main   142 |---------------------------------------------------|
|   estudos      38 | • Memória #1  [world]                   [Editar]  |
|   garos        19 | • Memória #2  [experience]              [Editar]  |
|-------------------|                                                   |
| [Consolidar Agora]|  (Clique abre Drawer lateral com detalhe/edição)  |
+-------------------+---------------------------------------------------+
```

### 3.3 LightRAG / Conhecimento (`LightRagExplorerPage.tsx`)
- **Problema atual:** Mistura estilos de card entre estado online/offline; grafo SVG sem controles de zoom/pan.
- **Objetivo:** Diagnóstico honesto do serviço RAGLight + navegação de documentos, entidades, grafo e busca semântica.
- **Nova disposição:** `PageHeader` → Card de status/controle do serviço + 4 `StatTile` → `Tabs` (`Documentos`, `Entidades`, `Grafo`, `Busca`) → Split lista + detalhe (`Drawer` ou coluna direita).
- **Componentes:** `PageHeader`, `Tabs`, `StatTile`, `Surface`, `Drawer`, `Skeleton`, `EmptyState`.
- **Responsividade:** `StatTile` em 2×2 no mobile, 4 cols no desktop.

### 3.4 Agentes & Orquestração (`AgentsHubPage.tsx` + `AuraMonitoringPanel.tsx`)
- **Problema atual:** Formulários completos de criação (Bot, Skill, MCP) ocupam o topo inteiro de cada aba; `AuraMonitoringPanel` (Propostas + `ia_commands`) está perdido no Dashboard.
- **Objetivo:** Centro único de governança, aprovação humana e extensibilidade de agentes.
- **Nova disposição:**
  1. `PageHeader` com badge de propostas pendentes e botão `Atualizar`.
  2. `Tabs` (`Aprovações & Auditoria`, `Agentes & Ferramentas`, `Bots & Squads`, `Skills`, `MCP Plugins`):
     - **Aprovações & Auditoria:** recebe `<AuraMonitoringPanel />` (corrigindo `.glass-panel` para `Surface`).
     - **Agentes & Ferramentas:** grid de 8 agentes + tabela de Tool Registry com busca e políticas + Planner & Runs.
     - **Bots / Skills / MCP:** presets no topo + botão `+ Novo` abrindo `Dialog`/`Drawer` + grid de cards limpo.
- **Componentes:** `PageHeader`, `Tabs`, `Dialog`, `Drawer`, `Surface`, `ConfirmButton`, `Badge`, `Switch`, `Select`, `Skeleton`.
- **Responsividade:** Tabela de tools com scroll horizontal contido em container próprio; grids `1 col` / `2 cols` / `3 cols`.

---

## 4. Sistema, Modais e Modos Standalone

### 4.1 Configurações (`SettingsPage.tsx` + `pages/settings/*`)
- **Problema atual:** 9 seções fragmentadas; scroll aninhado (`overflow-y-auto` duplo); `PluginsSection` com classes shadcn quebradas; `ProvidersSection` com `text-aura-text-strong` inexistente; `<Toast>` duplicado.
- **Objetivo:** Estrutura limpa em **6 seções** sem perda de nenhuma das 51 chaves de configuração.
- **Nova disposição:** `PageHeader` → Grid `220px` nav vertical (`aria-orientation="vertical"`) + Painel único com 6 seções:
  1. `Geral & Aparência`
  2. `Workspace & Desktop` (inclui GitHub sync)
  3. `Foco & Rotinas`
  4. `Lembretes & Alertas`
  5. `IA, Voz & Memória` (sub-tabs: Providers, Parâmetros IA, Voz, Hindsight, RAGLight)
  6. `Plugins & Sistema` (sub-tabs: Plugins Privados, Updates & Logs, Backup `.zip`)
- **Componentes:** `PageHeader`, `Tabs`, `Surface`, `SettingRow`, `Dialog`, `ConfirmButton`, `Switch`, `Select`, `Input`.
- **Responsividade:** `< 768px` nav vira lista horizontal/select compacto no topo; remove `overflow-y-auto` interno.

### 4.2 Modais & Overlays Globais
- **Command Palette (`CommandPalette.tsx`):** corrigir `bg-aura-backdrop/75` → `bg-aura-overlay/75`; incluir todas as **11 telas** na navegação + ações de tema, idioma e modo compacto.
- **Voice Settings (`AuraVoiceSettingsModal.tsx`):** migrar container manual para o primitivo `<Dialog />` (garantindo `role="dialog"`, `Escape`, focus trap e compatibilidade Light/Dark).
- **Reminder Modal (`ReminderModal.tsx`):** alinhar bordas e tokens para `aura-surface`/`aura-danger`/`aura-warning`, preservando comportamento `locked` e confirmação de leitura.

### 4.3 Modos Standalone (`CompactPage.tsx`, `AlertLockPage.tsx`)
- **CompactPage (`/compact`):** aplicar superfície `bg-aura-surface` com borda `border-aura-border/30`, relógio `tabular-nums` e targets mínimos de `28px` no micro-widget.
- **AlertLockPage (`/alert-lock`, `/alert-popup`, `forceBackdrop`):** preservar integralmente os fluxos de segurança, multi-monitor e `Ctrl+Shift+U` (`emergencyUnlock`), unificando apenas os tokens de cor/superfície.

---

## 5. Ordem Recomendada de Implementação, Riscos e Dependências

### Sequência Sugerida (Fases UX-01 a UX-06)

| Fase | Escopo | Dependências |
|---|---|---|
| **UX-01 — Design System & Primitivos** | Atualizar `globals.css` e `tailwind.config.js` (tokens corretos, Dark Premium / Light Clean); criar `Surface`, `Tabs`, `Drawer`, `Popover`, `ConfirmButton`, `StatTile`; corrigir `CommandPalette` (`bg-aura-overlay/75` + 11 abas). | Nenhuma (base para tudo) |
| **UX-02 — AppShell & Navegação** | Implementar Sidebar retrátil (`240px`/`64px`/drawer mobile) + Top Context Bar `48px` + faixa contextual + canal único de `Toast`. | UX-01 |
| **UX-03 — Workspace & Execução** | Refatorar `DashboardPage` (remover `AuraMonitoringPanel`, mover Customizer para `PageHeader`, resumo único de propostas), `KanbanPage`, `PomodoroPage`, `RemindersPage`, `ReportsPage`. | UX-01, UX-02 |
| **UX-04 — Inteligência & Automação** | Centralizar `AuraMonitoringPanel` em `AgentsHubPage`; aplicar `Tabs` + `Drawer`/`Dialog` em `AgentsHubPage`, `HindsightPanelPage`, `LightRagExplorerPage`, `SessionsCenterPage`. | UX-01, UX-02 |
| **UX-05 — Cockpit Voz & Configurações** | Migrar `AuraVoiceSettingsModal` para `<Dialog>`; consolidar `SettingsPage` (9 → 6 seções); corrigir tokens de `PluginsSection` e `ProvidersSection`. | UX-01, UX-02 |
| **UX-06 — Modos Standalone & Polimento E2E** | Alinhar `CompactPage` e `AlertLockPage`; validar `prefers-reduced-motion`, contraste WCAG AA, teclado e testes Vitest/Playwright. | UX-01 a UX-05 |

### Riscos e Mitigações
1. **Quebra de seletores de teste (`data-testid`):** Os 54 arquivos de teste Vitest e a suíte Playwright dependem de `data-testid` existentes (`aura-chat-panel`, `sessions-center-page`, `agents-hub-page`, `settings-tab-*`, `reminder-modal`, `compact-widget`). **Mitigação:** preservar todos os `data-testid` e `aria-label` públicos durante a refatoração.
2. **Regressão de eventos Tauri (`auradesk://navigate`, `auradesk://toggle-live-voice`):** `AppShell` deve continuar aceitando todas as 11 `TabKey` originais.
3. **Vazamento de tema claro para o Mapa Galáctico:** manter o escopo `.aura-galaxy-surface` / `.aura-galaxy-chrome-scope` intacto ao remover a ponte legada `bg-slate-*` de `globals.css`.
