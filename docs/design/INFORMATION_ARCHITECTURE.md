# AuraDesk — Nova Arquitetura de Informação (Missão UX-00)

**Data:** 2026-12-14  
**Base:** Inventário e diagnóstico de [UX_AUDIT.md](./UX_AUDIT.md)  
**Restrições preservadas:** Todas as 18 rotas atuais em `router.tsx`, eventos `auradesk://navigate` e contratos IPC permanecem 100% compatíveis.

---

## 1. Modelo Conceitual: 3 Níveis de Experiência e 4 Domínios de Navegação

Para eliminar a dispersão atual de 11 abas planas e dois layouts concorrentes (`top` vs `sidebar`), a arquitetura do AuraDesk passa a operar sobre **3 níveis conceituais de experiência**, materializados em **4 domínios na navegação principal**:

| Nível Conceitual | Propósito na Experiência | Domínio(s) na Sidebar | Módulos Incluídos |
|---|---|---|---|
| **1. Workspace** | Interação direta com a Aura, contexto imediato do dia e execução das tarefas | **Workspace** + **Execução** | Cockpit Aura IA (`/`), Painel do Dia (`/dashboard`), Tarefas & Kanban (`/tasks`), Pomodoro & Foco (`/pomodoro`), Lembretes & Alertas (`/alerts`), Relatórios (`/reports`) |
| **2. Inteligência** | Continuidade de memória, conhecimento indexado, agentes, ferramentas e governança | **Inteligência & Automação** | Conversas & Contexto (`/sessions`), Memória Hindsight (`/hindsight`), Conhecimento LightRAG (`/knowledge`), Agentes & Orquestração (`/agents`) |
| **3. Sistema** | Configuração global, integrações privadas, atualizações, diagnósticos e janelas auxiliares | **Sistema** | Configurações (`/settings`), Command Palette (`Ctrl+K`), Modo Compacto (`/compact`), AlertLock (`/alert-lock`) |

```mermaid
flowchart LR
  Shell["AppShell (Sidebar Retrátil + Top Context Bar 48px)"]
  Shell --> W["Nível 1: Workspace"]
  Shell --> I["Nível 2: Inteligência"]
  Shell --> S["Nível 3: Sistema"]

  W --> W1["Aura IA / Cockpit + Mapa Galáctico (/)"]
  W --> W2["Painel do Dia (/dashboard)"]
  W --> W3["Tarefas & Kanban (/tasks)"]
  W --> W4["Pomodoro & Foco (/pomodoro)"]
  W --> W5["Lembretes & Alertas (/alerts)"]
  W --> W6["Relatórios (/reports)"]

  I --> I1["Conversas & Contexto (/sessions)"]
  I --> I2["Memória Hindsight (/hindsight)"]
  I --> I3["Conhecimento LightRAG (/knowledge)"]
  I --> I4["Agentes & Orquestração (/agents)"]

  S --> S1["Configurações (6 Seções) (/settings)"]
  S --> S2["Command Palette (Ctrl+K)"]
  S --> S3["Standalone: Compact / AlertLock"]
```

---

## 2. Estrutura Canônica da Navegação

### 2.1 Aposentadoria do Dual Layout (`top` vs `sidebar`)
O modo `navLayout: "top"` é descontinuado como arquitetura concorrente. O AuraDesk adota **uma única navegação estrutural previsível**:
- **Sidebar Retrátil (esquerda)** com 3 estados responsivos:
  - **Expandida (`240px`):** desktop padrão (`>= 1280px`).
  - **Rail de Ícones (`64px`):** modo compacto em desktop ou padrão em tablet (`768px–1279px`), com tooltips acessíveis e indicadores numéricos discretos.
  - **Drawer Overlay (`280px`):** mobile (`< 768px`), acionado pelo botão de menu na Top Context Bar — eliminando a bottom bar horizontal truncada.
- **Top Context Bar (`48px` fixa):** barra silenciosa superior contendo apenas:
  1. Gatilho de recolher/abrir Sidebar (`PanelLeft`) + Breadcrumb contextual (`Domínio / Tela atual` + contexto ativo, ex.: sessão ou banco selecionado).
  2. Indicadores de estado ao vivo em formato discreto (Pomodoro rodando com clock `tabular-nums`, alerta pendente ou proposta aguardando aprovação — clicáveis para navegar direto).
  3. Gatilho da **Command Palette** (`Ctrl+K`) + acesso rápido ao **Modo Compacto** (`PictureInPicture2`).

> **O que sai do header persistente:** o seletor de idioma (`pt-BR` / `en`), o toggle de tema e o popover `coreMenuOpen` saem da barra superior fixa (evitando ruído e corte por `overflow-x-auto`) e passam a viver em **Configurações → Geral** e como ações rápidas na **Command Palette (`Ctrl+K`)**.

### 2.2 Organização Contextual da Sidebar (Sem Excesso de Navegação)

A sidebar mantém no máximo **2 seções dinâmicas** além dos links primários, evitando poluição visual:

1. **Bloco Principal (4 Domínios):**
   - **Workspace:** `Aura IA` (`/`), `Painel do Dia` (`/dashboard`)
   - **Execução:** `Tarefas & Kanban` (`/tasks`, badge de pendentes), `Pomodoro & Foco` (`/pomodoro`, clock se ativo), `Lembretes & Alertas` (`/alerts`, badge de alertas), `Relatórios` (`/reports`)
   - **Inteligência:** `Conversas & Contexto` (`/sessions`), `Hindsight` (`/hindsight`), `LightRAG` (`/knowledge`), `Agentes & Orquestração` (`/agents`, badge de `proposals.length`)
   - **Sistema (rodapé fixo da sidebar):** `Configurações` (`/settings`, dot se houver update pendente)
2. **Faixa Contextual Dinâmica (apenas quando relevante e com sidebar expandida):**
   - **Contexto Ativo do Workspace:** exibe em 1 linha compacta o projeto/sessão atual do chat (ex.: `Projeto: InfraWise` ou `Contexto geral`) e o agente/provider ativo (`aiStatus.activeProvider`), com clique rápido para trocar sessão ou abrir o painel correspondente — **sem duplicar** a árvore completa de `AuraChatSidebar` dentro da sidebar global.
   - A lista completa de sessões e pastas de chat permanece contextualizada dentro de **Aura IA** (drawer/coluna recolhível do chat) e de **Conversas & Contexto** (`/sessions`).

---

## 3. Mapa de Compatibilidade de Rotas

Nenhuma rota existente em `router.tsx` será removida. Todas continuam resolvendo para o módulo correspondente, com suporte futuro opcional a sub-rotas/query params para deep-linking:

| Rota Existente | TabKey Interna | Destino na Nova IA | Mudança de Contrato? |
|---|---|---|---|
| `/`, `/aura`, `/hermes` | `hermes` | Workspace → Aura IA (Cockpit) | Não |
| `/dashboard` | `dashboard` | Workspace → Painel do Dia | Não |
| `/tasks`, `/kanban` | `kanban` | Execução → Tarefas & Kanban | Não |
| `/pomodoro` | `pomodoro` | Execução → Pomodoro & Foco | Não |
| `/alerts`, `/reminders` | `reminders` | Execução → Lembretes & Alertas | Não |
| `/reports` | `reports` | Execução → Relatórios | Não |
| `/sessions` | `sessions` | Inteligência → Conversas & Contexto | Não |
| `/hindsight` | `hindsight` | Inteligência → Memória Hindsight | Não |
| `/knowledge` | `knowledge` | Inteligência → Conhecimento LightRAG | Não |
| `/agents` | `agents` | Inteligência → Agentes & Orquestração | Não |
| `/settings` | `settings` | Sistema → Configurações (6 seções) | Não |
| `/compact`, `/alert-popup`, `/alert-lock` | Standalone | Modos standalone preservados | Não |

---

## 4. Padrões Estruturais de Página

Todas as 10 telas padrão (excluindo o Cockpit 3D) passam a obedecer a **4 arquétipos espaciais consistentes**:

### 4.1 Padrão de Página Padrão (Dashboard, Pomodoro, Lembretes, Relatórios, Kanban)
- **Container:** `max-w-[1440px] mx-auto px-6 py-6 space-y-6` (em `< 768px`: `px-4 py-4 space-y-4`).
- **PageHeader canônico:** ícone em moldura `36×36`, título `text-xl font-semibold`, subtítulo `text-xs`, badges de status inline e no máximo **2 ações primárias** à direita (ex.: no Dashboard, o botão "Personalizar Layout" entra aqui, saindo da sidebar).
- **Toolbar unificada (quando há busca/filtros):** barra única de `44px–52px` de altura com busca à esquerda, filtros `Select` ao centro e botão "Limpar filtros" à direita.

### 4.2 Padrão Master-Detail (Sessões, Hindsight, LightRAG, Agentes)
- **Sub-navegação por Tabs em underline/pill limpo** logo abaixo do `PageHeader` (máximo 4–5 abas por tela; em Hindsight, consolidar `Directives` e `Operations` ou mover busca global para modal/barra unificada).
- **Split 35% / 65% (4 cols / 8 cols em grid 12)** para lista selecionável à esquerda e painel de detalhe/inspeção à direita, com scroll independente apenas quando necessário e sem scroll aninhado duplo.
- **Criação sob demanda:** formulários de criação (Novo Banco, Novo Bot, Nova Skill, Novo MCP, Novo Projeto) abrem em **Dialog** ou **Drawer direito**, mantendo a área principal focada em leitura e operação.

### 4.3 Padrão de Painéis Contextuais (Drawers & Inspectors)
- **Drawer lateral direito (`380px–440px`):** usado para detalhes profundos sem perder a lista de origem (ex.: detalhes de tarefa no Kanban, preview de documento no LightRAG/Hindsight, detalhes de execução de agente).
- **Popovers ancorados:** substituem menus `absolute` manuais (`coreMenuOpen`, `layoutMenuOpen`, `statusMenuOpen`) com posicionamento seguro fora de containers com `overflow-x-auto`.
- **Modais (`Dialog`):** toda confirmação destrutiva irreversível (ou importação de backup) e formulários curtos usam o primitivo `Dialog` com focus trap e `Escape`.

### 4.4 Padrão de Configurações (Consolidação 9 → 6 Seções)

Todas as **51 chaves de `SettingsKey`** e todos os painéis (`ProvidersSection`, `HindsightSection`, `RaglightSection`, `PluginsSection`, `UpdatesAndLogsSection`, `BackupRestoreSection`) são preservados integralmente, reorganizados em **6 seções lógicas**:

| Nova Seção | Agrupa (Originais) | Conteúdo Real Preservado |
|---|---|---|
| **1. Geral & Aparência** | `general` (`app` + `appearance`) | Idioma (`app.locale`), Tema (`Dark Premium` / `Light Clean` / `system`), taxa de atualização do dashboard (`dashboard.refresh_sec`). |
| **2. Workspace & Desktop** | `desktop` + `github` | Autostart, modo compacto, monitor preferido e fallback, detecção de inatividade (auto-pause Pomodoro, suprimir rotinas) e integração GitHub do Kanban (`github.repo`, `github.filter_labels`, `github.auto_sync`). |
| **3. Foco & Rotinas** | `focus` (`pomodoro` + `routines`) | Durações Pomodoro (`focus_min`, `short_min`, `long_min`, `cycles_to_long`) e rotinas (`daily_planning_time`, `water_interval_min`, `break_interval_min`). |
| **4. Lembretes & Alertas** | `reminders` | Som, bloqueio de tela, tamanho máximo da fila (`alerts.max_queue_size`), validade de propostas (`proposals.ttl_hours`) e botão de teste de bloqueio. |
| **5. IA, Voz & Memória** | `ai` + `hindsight` + `raglight` + Voz | Multi-provider (`ProvidersSection`), parâmetros padrão de modelo (`ai.*`), configurações de Voz Neural/Browser, Memória Hindsight (`HindsightSection`) e RAGLight (`RaglightSection`) organizados em sub-abas internas limpas. |
| **6. Plugins & Sistema** | `plugins` + `system` | Plugins privados N2 (`PluginsSection`), Updates via GitHub Releases & Logs (`UpdatesAndLogsSection`), Backup & Restore `.zip` (`BackupRestoreSection`) e toggle `updates.auto_update`. |

---

## 5. Fronteira de Isolamento do Mapa Galáctico

O **Cockpit Aura IA (`/`)** é tratado como uma **experiência espacial própria** dentro do `AppShell`:
- O `AuraPyramidStation.tsx` (5.880 LOC), `AuraSpaceBackdrop.tsx` (WebGL) e `MemoryGlobeInspector.tsx` mantêm sua paleta cósmica própria (`.aura-galaxy-surface` / `.aura-galaxy-chrome-scope`), **independente do tema global** (Dark Premium ou Light Clean).
- Nenhuma outra tela (`Dashboard`, `Kanban`, `Pomodoro`, `Lembretes`, `Relatórios`, `Sessões`, `Hindsight`, `LightRAG`, `Agentes`, `Configurações`) renderiza o canvas WebGL ao fundo — garantindo performance, foco cognitivo e contraste superior.
