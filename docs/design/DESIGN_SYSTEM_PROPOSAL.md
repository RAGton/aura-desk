# AuraDesk — Proposta de Design System (Missão UX-00)
## Identidade: Dark Premium + Ambient Intelligence

**Data:** 2026-12-14  
**Base técnica:** Tailwind CSS v3.4 (`apps/web/tailwind.config.js`), `class-variance-authority`, `clsx`, `tailwind-merge`, `lucide-react`  
**Princípio diretor:** Superfícies escuras estratificadas por luminância e bordas hairline de precisão. Sem glassmorphism excessivo, gradientes aleatórios ou sombras pesadas fora do Mapa Galáctico e overlays flutuantes.

---

## 1. Sistema de Temas

Substitui a matriz atual de 5 presets × 6 accents × 3 níveis de glass por **2 temas calibrados** + isolamento cósmico:

1. **Dark Premium (Padrão):** Neutros profundos de grafite/obsidiana fria (`#090B10` → `#161B26`), contraste mínimo WCAG AA (4.5:1 para texto, 3:1 para bordas interativas), acento principal ciano elétrico controlado (`#38BDF8`) e acento secundário índigo (`#818CF8`) restrito a inteligência/telemetria.
2. **Light Clean (Alternativa):** Superfícies neutras limpas (`#F4F6FA` → `#FFFFFF`), bordas `#CBD5E1`, sem `backdrop-filter` pesado em cards padrão. Elimina a necessidade da ponte de 240 linhas de remapeamento `bg-slate-*` em `globals.css`.
3. **Escopo Galáctico (`.aura-galaxy-surface` / `.aura-galaxy-chrome-scope`):** Preservado integralmente em `globals.css` para que o Mapa Galáctico (`AuraPyramidStation`) e seus HUDs mantenham identidade deep-space em ambos os temas.

---

## 2. Paleta de Cores e Tokens Semânticos (CSS Custom Properties)

Todos os tokens usam tripletos RGB para suportar modificadores de opacidade do Tailwind (`bg-aura-surface/80`), corrigindo os tokens quebrados detectados na auditoria (`aura-backdrop`, `aura-text-strong`, `bg-card`, `text-foreground`, `border-border`).

| Token CSS | Tailwind (`aura.*`) | Dark Premium (RGB / Hex) | Light Clean (RGB / Hex) | Uso Canônico |
|---|---|---|---|---|
| `--bg-canvas` | `bg-aura-canvas` | `9 11 16` (`#090B10`) | `244 246 250` (`#F4F6FA`) | Fundo base da aplicação |
| `--bg-surface` | `bg-aura-surface` | `15 19 28` (`#0F131C`) | `255 255 255` (`#FFFFFF`) | Cards, painéis principais, sidebar |
| `--bg-elevated` | `bg-aura-elevated` | `22 27 38` (`#161B26`) | `248 250 252` (`#F8FAFC`) | Cards aninhados, popovers, inputs em foco |
| `--bg-muted` | `bg-aura-muted` | `32 39 54` (`#202736`) | `226 232 240` (`#E2E8F0`) | Hover neutro, tracks de barra de progresso |
| `--bg-overlay` | `bg-aura-overlay` | `5 7 11` (`#05070B`) | `15 23 42` (`#0F172A`) | Scrim/backdrop de modais e Command Palette |
| `--text-primary` | `text-aura-primary` | `241 245 249` (`#F1F5F9`) | `15 23 42` (`#0F172A`) | Títulos, valores de KPI, corpo principal |
| `--text-secondary` | `text-aura-secondary` | `180 192 212` (`#B4C0D4`) | `51 65 85` (`#334155`) | Subtítulos, labels de tabela, descrições |
| `--text-muted` | `text-aura-text-muted` | `124 139 164` (`#7C8BA4`) | `100 116 139` (`#64748B`) | Metadados, timestamps, placeholders |
| `--border-subtle` | `border-aura-border` | `148 163 184` (`1px / 14%`) | `148 163 184` (`1px / 30%`) | Bordas hairline de containers e divisores |
| `--border-strong` | `border-aura-border-strong` | `148 163 184` (`1px / 28%`) | `100 116 139` (`1px / 45%`) | Hover de cards, inputs, botões outline |
| `--accent-primary` | `aura-accent` | `56 189 248` (`#38BDF8`) | `2 132 199` (`#0284C7`) | Ação primária, item ativo, foco |
| `--accent-secondary` | `aura-accent-secondary` | `129 140 248` (`#818CF8`) | `79 70 229` (`#4F46E5`) | Telemetria IA, agentes, memória |
| `--status-success` | `aura-success` | `52 211 153` (`#34D399`) | `5 150 105` (`#059669`) | Concluído, online, aprovado |
| `--status-warning` | `aura-warning` | `251 191 36` (`#FBBF24`) | `217 119 6` (`#D97706`) | Atenção, aguardando aprovação, DND |
| `--status-danger` | `aura-danger` | `251 113 133` (`#FB7185`) | `225 29 72` (`#E11D48`) | Erro, urgente, ação destrutiva |

---

## 3. Tipografia

- **Família Sans (UI):** `Inter, "SF Pro Text", -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif`
- **Família Mono (Código, IDs, Clocks, Tokens):** `"JetBrains Mono", "Fira Code", ui-monospace, SFMono-Regular, monospace`
- **Numéricos:** `tabular-nums` obrigatório em contadores, timestamps, relógio Pomodoro, métricas e barras de orçamento de tokens.

| Papel | Tamanho / Line-Height | Peso | Tracking |
|---|---|---|---|
| **Display (Relógio Pomodoro / KPI Hero)** | `36px–48px` / `1.05` | `700` | `-0.02em` |
| **Page Title (`h2` PageHeader)** | `20px` (`text-xl`) / `1.3` | `600` | `-0.015em` |
| **Section Title (`h3`)** | `14px` (`text-sm`) / `1.4` | `600` | `-0.01em` |
| **Card / Item Title** | `13px` (`text-[13px]`) / `1.45` | `600` | `0` |
| **Body / Input** | `13px–14px` / `1.5` | `400` | `0` |
| **Caption / Meta / Badge** | `11px–12px` / `1.4` | `500` | `0` |
| **Overline (Grupos da Sidebar / Headers de Tabela)** | `10px–11px` / `1.3` | `600` | `+0.06em` (`uppercase`) |

---

## 4. Escala de Espaçamento, Grid e Superfícies

- **Escala Base (4px):** `4px` (`1`), `8px` (`2`), `12px` (`3`), `16px` (`4`), `20px` (`5`), `24px` (`6`), `32px` (`8`).
- **Grid & Containers:**
  - Área de conteúdo padrão: `max-w-[1440px] mx-auto px-6 py-6` (`px-4 py-4` em `< 768px`).
  - Gap padrão entre seções: `24px` (`space-y-6`); entre cards de grid: `16px` (`gap-4`); interno de cards: `16px–20px` (`p-4` / `p-5`).
  - Top Context Bar: `48px` (`h-12`); Sidebar expandida: `240px`; Rail: `64px`.
- **Raios de Borda (Padronizados):**
  - `--radius-sm`: `6px` (badges, kbd, botões compactos)
  - `--radius-md`: `8px` (inputs, selects, botões padrão, itens de lista)
  - `--radius-lg`: `12px` (cards, painéis de seção, colunas Kanban)
  - `--radius-xl`: `16px` (modais, drawers, Command Palette)
- **Hierarquia de Superfícies (Substitui `.aura-glass` genérico):**
  - **Nível 0 (Canvas):** `bg-aura-canvas` — fundo sólido sem ruído.
  - **Nível 1 (Panel / Card):** `bg-aura-surface border border-aura-border/15 rounded-aura-lg` — sem `backdrop-filter`.
  - **Nível 2 (Elevated / Nested Card):** `bg-aura-elevated border border-aura-border/20 rounded-aura-md` — para cards dentro de painéis ou linhas selecionadas.
  - **Nível 3 (Floating Overlay):** `bg-aura-surface/95 backdrop-blur-xl border border-aura-border/25 shadow-aura-elevated` — **restrito** a `Dialog`, `Drawer`, `Popover`, `CommandPalette`, `Toast` e HUDs do Mapa Galáctico.

---

## 5. Componentes, Estados, Ícones e Movimento

### 5.1 Primitivos Existentes (Ajustes) vs Novos Primitivos Necessários

| Tipo | Componente | Papel no Design System |
|---|---|---|
| **Existente (Refinar)** | `Button`, `Badge`, `Input`, `Select`, `Textarea`, `Switch`, `Dialog`, `Toast`, `Skeleton`, `EmptyState`, `PageHeader` | Unificar raios (`rounded-aura-md`/`lg`), remover classes `slate-*` residuais, garantir `min-h-9` (e `44px` em `pointer: coarse`). |
| **Novo** | `Surface` / `Card` | Padroniza Nível 1 (`surface`) e Nível 2 (`elevated`) com bordas hairline consistentes. |
| **Novo** | `Tabs` | Substitui os 4 estilos ad-hoc de sub-abas (`Sessions`, `Hindsight`, `LightRAG`, `AgentsHub`) por uma barra de tabs única (`underline` ou `segmented`) com navegação por setas (`role="tablist"`). |
| **Novo** | `Drawer` | Painel deslizante lateral direito (`380px–440px`, fullscreen em mobile) com focus trap, `Escape` e restauração de foco, substituindo formulários inline gigantes e inspetores soltos. |
| **Novo** | `Popover` | Menu ancorado seguro (usando portal ou posicionamento fora de `overflow-x-auto`) para substituir `coreMenuOpen`, `layoutMenuOpen` e `statusMenuOpen`. |
| **Novo** | `ConfirmButton` | Padroniza a confirmação em 2 cliques com timeout de 4s (usado em `TaskCard`, `SessionsCenterPage`, `HindsightPanelPage`, `AgentsHubPage`, `PluginsSection`, `RemindersPage`). |
| **Novo** | `StatTile` | Card compacto de métrica com label, valor `tabular-nums`, ícone e delta opcional (unifica KPIs de Dashboard, Pomodoro, Relatórios, Hindsight e LightRAG). |

### 5.2 Estados de Interação, Ícones e Feedback
- **Ícones:** `lucide-react` exclusivo, `strokeWidth={1.75}`, tamanhos padronizados: `14px` (`h-3.5 w-3.5`) dentro de botões/badges, `16px` (`h-4 w-4`) em navegação e headers de card, `20px` (`h-5 w-5`) em `PageHeader`.
- **Foco de teclado:** `:focus-visible` obrigatório com `ring-2 ring-aura-focus ring-offset-2 ring-offset-aura-canvas`.
- **Feedback:**
  - **Um único canal de Toast global** (`AppShell`, `bottom-5 right-5`), removendo os `<Toast>` duplicados em `SettingsPage` e `ProvidersSection`.
  - **Erros inline acionáveis** (`role="alert"`) com botão "Tentar novamente" quando aplicável.
  - **Carregamento:** `Skeleton` obrigatório em toda view assíncrona (corrigindo ausência em `Dashboard`, `Kanban` e `Pomodoro`).

### 5.3 Animações e `prefers-reduced-motion`
- **Transições funcionais:** `150ms cubic-bezier(0.2, 0, 0, 1)` para hover/cor/foco; `220ms cubic-bezier(0.16, 1, 0.3, 1)` para abertura de `Dialog`, `Drawer` e troca de abas.
- **Proibições:** remover `.aura-card-interactive:hover { transform: translateY(-2px) }` de KPIs e cards estáticos de formulário (usar apenas destaque sutil de borda).
- **Acessibilidade de movimento:** manter regra global `@media (prefers-reduced-motion: reduce)` em `globals.css` zerando durações/iterações de animação e pausando animações do backdrop/pirâmide.
