# AuraDesk — Auditoria UX/UI Inicial

**Escopo:** `apps/web` (frontend Tauri 2 + React 18 + Vite 5 + Tailwind 3)
**Data:** 2026-12-14
**Base:** `a0e7140` (`main` == `origin/main`)
**Método:** leitura de código + execução real do app (`vite dev` + Chromium/Playwright) em 1440×900, 834×1112 e 390×844, com captura de tela e medição de DOM por página.

---

## 1. Resumo executivo

O AuraDesk **não** precisa de redesign. A identidade (galáxia, pirâmide 3D, Liquid Glass, acento ciano) é coerente e distinta, e o sistema de design já tem tokens semânticos corretos. O problema real é outro:

> **O tema light está quebrado, o mobile está quebrado, e a camada de dados do browser mente sobre o que fez.**

| Eixo | Estado | Veredito |
|---|---|---|
| Identidade visual (dark) | Sólida, reconhecível, coerente com o produto | **Preservar** |
| Design system | Tokens existem e são bons; **nenhum primitivo de layout** (`Card`, `Panel`, `Stack`, `Icon`) | **Consolidar** |
| Tema light | Painéis cinza sobre canvas preto — visualmente quebrado | **P0** |
| Mobile (390px) | Título do header sobrepõe os controles; 11 destinos escondidos num scroller sem affordance | **P0** |
| Camadas de modais | 4 modais hand-rolled, 1 usando o primitivo; 1 sem `role="dialog"` | **P1** |
| Roteamento | 17 rotas, todas renderizam o mesmo `AppShell`; navegação por `pushState` manual | **P1** |
| Integridade funcional | Fallback de browser reporta sucesso para operações que não executaram | **P0** |
| Acessibilidade | Foco global e `prefers-reduced-motion` **presentes e corretos**; contraste do accent no light falha | **P1** |
| i18n | 1362 chaves, paridade pt/en total; 3 chaves mortas | **P1** |
| Testes | 341 testes / 54 arquivos, todos passando; 3 specs e2e | **Preservar** |

---

## 2. Inventário de páginas e rotas

Rotas defined em `apps/web/src/app/router.tsx:62-82`.

| Rota | Elemento | Conteúdo real | Observação |
|---|---|---|---|
| `/` | `AppShell` | tab `hermes` (default, `AppShell.tsx:125-138`) | cockpit da Aura |
| `/dashboard` | `AppShell` | `DashboardPage` | |
| `/kanban` · `/tasks` | `AppShell` | `KanbanPage` | aliases; a nav grava `/tasks` |
| `/pomodoro` | `AppShell` | `PomodoroPage` | |
| `/alerts` · `/reminders` | `AppShell` | `RemindersPage` | aliases; a nav grava `/alerts` |
| `/reports` | `AppShell` | `ReportsPage` | |
| `/aura` · `/hermes` | `AppShell` | `AuraChatPanel` | ambos caem no default `hermes` |
| `/sessions` | `AppShell` | `SessionsCenterPage` | |
| `/hindsight` | `AppShell` | `HindsightPanelPage` | 3508 linhas |
| `/knowledge` | `AppShell` | `LightRagExplorerPage` | 1551 linhas |
| `/agents` | `AppShell` | `AgentsHubPage` | 2314 linhas |
| `/settings` | `AppShell` | `SettingsPage` + 9 abas | |
| `/compact` | `CompactPage` | janela PiP | fora do shell |
| `/alert-popup` · `/alert-lock` | `AlertLockPage` | bloqueio de tela | fora do shell |
| `*` | `<Navigate to="/" replace/>` | **sem página 404** | |

**Achado estrutural (P1):** todas as rotas de conteúdo renderizam o **mesmo** `<AppShell/>`. A troca de página é estado React, não rota. Não existe `useNavigate` nem `<Link>` de `react-router-dom` no app — a navegação usa `window.history.pushState` (`AppShell.tsx:330-336`) + listener `popstate` (`AppShell.tsx:347-357`). Deep-link funciona no 1º load; back/forward depende de listener manual; `/kanban` e `/reminders` são aliases sem escrita própria.

### 2.1 Settings — 9 abas

`settingsSchema.ts:447-510` · navegação em `SettingsPage.tsx:544-571`

| Aba | Seção |
|---|---|
| `general` | Geral & Aparência |
| `desktop` | Desktop & Monitores |
| `focus` | Pomodoro & Rotinas |
| `reminders` | Lembretes & Alertas |
| `ai` | Aura IA & GitHub → `ProvidersSection` (718 l.) |
| `hindsight` | Memória Hindsight → `HindsightSection` (418 l.) |
| `raglight` | RAGLight Arquivos → `RaglightSection` (652 l.) |
| `plugins` | Plugins Privados → `PluginsSection` (509 l.) |
| `system` | Sistema & Backup → `UpdatesAndLogsSection` + `BackupRestoreSection` |

### 2.2 Features

`apps/web/src/features/`
- **aura-chat/** (19 arquivos): `AuraChatPanel` (3011 l.), `AuraChatSidebar` (567 l.), `AuraVoiceSettingsModal` (503 l.), `AuraMonitoringPanel` (377 l.), `AuraMarkdownView` (331 l.), `AuraThoughtBlock` (51 l.) + 8 serviços de voz (`auraVoiceService` 511 l., `auraSpeechToText` 372 l., `auraToneAnalyzer` 365 l., `auraLiveVoice` 355 l., `auraSpeechQueue` 240 l., `auraVoiceEngine` 200 l., `auraAudioPlayer` 175 l.).
- **hindsight/**: `HindsightGraphView` (407 l.).

Componentes fora de `features/`: `AuraPyramidStation` (5880 l.), `AuraSpaceBackdrop` (798 l.), `ContextEngineView` (607 l.), `KanbanBoard` (422 l.), `CommandPalette` (430 l.), `MemoryGlobeInspector` (452 l.), `TaskCard` (494 l.), `ReminderModal` (290 l.), `AuraDeskLogo` (178 l.).

---

## 3. Inventário de componentes

### 3.1 Primitivos (`src/components/ui/`) — 11

| Componente | API | Adoção (JSX de produção) |
|---|---|---|
| `Button` | CVA — variant `primary/secondary/ghost/danger/outline`, size `sm/md/lg/icon`, prop `loading` | **278** |
| `Badge` | CVA — `default/info/success/warning/danger/neutral` | **150** |
| `Input` | `label/hint/error/containerClassName` | 76 |
| `Select` | idem | 27 |
| `Textarea` | idem | 8 |
| `Skeleton` | `lines` | 44 |
| `EmptyState` | `icon/title/description/action` | 41 |
| `PageHeader` | `icon/title/subtitle/badges/actions` | 9 |
| `Switch` | `checked/onCheckedChange/size`, `role="switch"` | 10 |
| `Toast` | `TOAST_STYLES` (record, **não** CVA) | 4 |
| `Dialog` | focus trap, Tab/Escape, `aria-modal`, scroll lock | **1** |

`Input`/`Select`/`Textarea` são três cópias de ~75 linhas com o mesmo bloco `label/hint/error`.
**Não existe `<Card>`, `<Panel>`, `<Stack>` nem wrapper de ícone.** Daí a duplicação (§4.3).

### 3.2 Biblioteca de UI

Não há `components.json` / shadcn instalado. Deps no estilo shadcn (`class-variance-authority`, `clsx`, `tailwind-merge`, `cn()` em `lib/utils.ts`) **sem `@radix-ui/*`**. Os primitivos são manuais, com convenções shadcn. `Dialog` e `Switch` reimplementam o que o Radix resolveria.

### 3.3 Estado

- `zustand@5.0.0` está em `package.json:29` e **não é importado em lugar nenhum** → dependência morta.
- O estado global real são **30+ `useState` dentro de `AppShell.tsx:176-262`**, passados por props para as páginas.
- Hooks de domínio: `useTasksController` (334 l.), `usePomodoroController` (281 l.), `useAlertsController` (230 l.), `lib/useTasks.ts` (79 l., único com `loading`/`error` explícitos).
- Polling de 30 s em `AppShell.tsx:561-567`, pausa em aba oculta; 9 listeners Tauri em `AppShell.tsx:596-666` (**só no Tauri** — no browser só há polling).

---

## 4. Avaliação visual

### 4.1 Tokens — a base é boa

Fonte de verdade única: `src/styles/globals.css` (959 linhas).

| Grupo | Dark | Light |
|---|---|---|
| bg | canvas `4 7 17`, surface `15 23 42`, elevated `30 41 59` | canvas `238 244 251`, surface `255 255 255` |
| text | primary `248 250 252`, secondary `203 213 225`, muted `148 163 184` | primary `15 23 42`, secondary `51 65 85`, muted `71 85 105` |
| accent | primary = ciano `56 189 248`, secondary `99 102 241` | primary = ciano `56 189 248` **(não sobrescrito — ver P0-1/P1-7)** |
| status | success `16 185 129`, warning `245 158 11`, danger `244 63 94` | success `6 95 70`, warning `146 64 14`, danger `159 18 57` |
| raio | `sm .5rem` · `md .75rem` · `lg 1rem` · `xl 1.25rem` | idem |
| sombra | surface `0 12px 36px -12px rgba(2,6,23,.72)` · elevated `0 20px 44px -16px` | idem |

O Tailwind expõe **só** cor, raio e sombra (`tailwind.config.js`): **não há** `spacing`, `fontFamily`, `screens`, `keyframes`, `animation`.

### 4.2 O que está certo (não tocar)

- Contraste do tema dark: `text-muted`/canvas **7.85:1**, danger **5.48:1**, accent **9.39:1**, warning **9.37:1** — todos passam WCAG AA.
- `prefers-reduced-motion` tratado **duas vezes**: global em `globals.css:930-959` (mata animation/transition e pausa 13 classes) **e** via `matchMedia` em `AuraSpaceBackdrop.tsx:710` e `AuraPyramidStation.tsx:4498`.
- Foco visível global `:focus-visible { outline: 2px solid rgb(var(--border-focus)) }` (`globals.css:220-223`) + `focus-visible:ring-*` em 36 arquivos. **Zero** usos de `focus:ring` (não-visible).
- 208 `aria-label`; nenhum botão só-ícone comprovadamente sem nome acessível.
- Identidade: galáxia WebGL, pirâmide 3D, Liquid Glass, acento ciano. **Coerente e memorável.**
- `AuraChatPanel` (3011 l.) é a peça mais ambiciosa e a melhor executada do app.

### 4.3 Onde a consistência quebra

| Métrica | Valor | Consequência |
|---|---|---|
| Classes Tailwind de cor **fora dos tokens** | **~980** em 33 arquivos | duas linguagens visuais convivendo |
| `text-[Npx]` arbitrário | **369** (11px ×261, 10px ×92, 9px ×12) | tipografia sem escala |
| Superfícies escritas à mão (`border border-aura*`) | **161** | sem primitivo `Card` |
| Raios | tokens `rounded-aura-*` 190 usos **vs** `rounded-xl` 139 + `rounded-2xl` 52 + `rounded-lg` 68 | escala de raio inconsistente |
| Mesma superfície com 4 raios | `rounded-2xl aura-glass` ×35, `rounded-xl aura-glass-pill` ×21, `rounded-xl aura-glass-elevated` ×6, `rounded-2xl aura-glass-elevated` ×6 | "mesma" coisa com formas diferentes |
| Modais hand-rolled com overlay `fixed inset-0 z-50` | **4** | só 1 usa `ui/Dialog` |
| Paleta Tailwind crua por arquivo | `AuraChatPanel` 184 · `DashboardPage` 91 · `MemoryGlobeInspector` 81 | hotspots de inconsistência |
| `bg-[#hex]` / `text-[#hex]` hardcoded | **0** | ✅ |
| `style={{}}` | 14, todos dinâmicos | ✅ |

**A dívida está concentrada num único lugar:** `globals.css:341-585` são ~245 linhas de "ponte de compatibilidade" que remapeiam ~120 utilitários Tailwind crus (`bg-slate-950/95`, `text-sky-300`, `border-slate-800`) para os tokens do tema light. É o mecanismo que torna a migração gradual possível — mas também a prova de que a migração está pela metade.

### 4.4 Avaliação por página (1440×900)

| Página | Hierarquia | Espaçamento | Tipografia | Contraste | Consistência | Densidade | Navegação | Ações claras | Notas |
|---|---|---|---|---|---|---|---|---|---|
| **Aura IA** (`/hermes`) | ✅ | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ | melhor página; header da estação colide com chips em mobile |
| **Painel Geral** | ✅ | ✅ | ⚠️ | ✅ | ⚠️ | ⚠️ | ✅ | ✅ | widgets customizáveis; rótulos pequenos |
| **Kanban** | ⚠️ | ⚠️ | ⚠️ | ✅ | ⚠️ | ✅ | ✅ | ✅ | título carrega instrução "(Arraste ou Clique para Mover)"; badge "Exibindo 0 de 0 tarefas" redundante com os contadores de coluna; 2 linhas de filtro para 1 tarefa |
| **Relatórios** | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | — |
| **Agentes** | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | **grid de 3 colunas transborda o viewport** (3ª coluna cortada a 1440px) |
| **Configurações** | ⚠️ | ⚠️ | ✅ | ⚠️ | ⚠️ | ⚠️ | ⚠️ | ✅ | cabeçalho da aba ("GERAL & APARÊNCIA") repete o nome da aba; seção "Aparência & Liquid Glass" dentro da aba "Geral & Aparência"; nav lateral com altura ≠ coluna de conteúdo; `<select>` nativo com seta do browser |
| **Hindsight** | ✅ | ✅ | ✅ | ✅ | ⚠️ | ⚠️ | ✅ | ✅ | 40 superfícies escritas à mão |
| **LightRAG** | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ | ✅ | 34 superfícies escritas à mão |
| **Sessões** | ✅ | ✅ | ✅ | ✅ | ⚠️ | ✅ | ✅ | ✅ | — |
| **Pomodoro** | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | — |
| **Lembretes** | ✅ | ⚠️ | ✅ | ✅ | ⚠️ | ✅ | ✅ | ⚠️ | validação de data inválida cai silenciosamente (§5.3) |

### 4.5 Avaliação responsiva (390×844, medido)

**Header (`AppShell.tsx:1336-1494`)** — P0.
Medição do DOM a 390 px: `h1` ocupa `left 62 → right 137`; o grupo de controles ocupa `left 89 → right 374`. **Sobreposição de 48 px.** O título "AuraDesk" (`bg-clip-text text-transparent`) invade os botões. Causa: `justify-between` + `shrink-0` no grupo direito + `overflow-x-auto` no header. O `overflow-x-auto` nunca resolve, porque o conteúdo da esquerda não é recortado.

**Navegação (bottom bar, `AppShell.tsx:1014-1063`)** — P1.
Os 11 destinos viram um `flex` horizontal com `overflow-x-auto` e rótulo truncado em `max-w-[46px]`. Só ~3 itens ficam visíveis, **sem nenhuma afordância de scroll** (nada sugere que existam mais 8). Em 390 px, "Hindsight" já está cortado na borda.

**Cockpit da Aura** — P1.
A estação 3D ocupa ~50% da altura do viewport mobile, empurrando a conversa para baixo. Os chips "Núcleo IA / Hindsight Memória / RAGLight Arquivos / Órbita estável" **sobrepõem** o campo de busca (texto cortado em "Buscar na galáxia 3D (memór…").

**Settings** — P1. A nav vira um scroller horizontal de abas, cortado, sem afordância.

**Tablet (834 px)** — a sidebar continua em modo full (240 px) e o conteúdo fica com ~590 px: apertado, mas utilizável. O `max-md` só dispara abaixo de 768 px.

### 4.6 Tema light — P0

Medido em `/settings` com `data-theme="light"`:

- O canvas da área principal continua **preto com estrelas** (o `AuraSpaceBackdrop` é um canvas WebGL que **nunca** muda de tema — flag `galaxyDark` é no-op por design, `AuraSpaceBackdrop.tsx:1-16`).
- Os painéis light (`--aura-surface: rgba(244,249,255,.64)`) são translúcidos: compostos **sobre o canvas preto** resultam em **cinza lamacento** (~156,159,163), não branco.
- A sidebar e o header ficam claros sobre preto — a moldura da janela fica partida.
- Itens ativos da nav (ex.: "Configurações", "Geral & Aparência"): ciano claro sobre ciano claro → **contraste baixo**.

Ou seja: **o tema light não está "menos polido", está quebrado.** Não é questão de refinar — é uma composição de superfície incorreta.

---

## 5. Avaliação funcional

### 5.1 Inventário de elementos interativos

| Elemento | Comportamento esperado | Situação |
|---|---|---|
| Botão primário | Executar ação real, com feedback | ⚠️ 278 usos de `<Button>`, mas **111 `<button>` crus** fora do primitivo; `Button size="icon"` **nunca usado** — botões só-de-ícone contornam o design system |
| Menu | Abrir navegação | ✅ sidebar + top-nav + Command Palette (`Ctrl+K`) + atalhos `g`+tecla |
| Modal | Executar fluxo completo, fechar por ESC/clique fora, foco preso | ⚠️ **4 modais hand-rolled** (`ui/Dialog`, `CommandPalette`, `ReminderModal`, `AuraVoiceSettingsModal`); só 1 usa o primitivo; `AuraVoiceSettingsModal.tsx:244` **sem `role="dialog"`/`aria-modal`** |
| Formulário | Validar e enviar | ⚠️ sem `zod`/`react-hook-form`; validação manual e inconsistente; erro **nunca** aparece junto ao campo — só toast global |
| Filtro | Atualizar resultados | ✅ Kanban: busca + prioridade + projeto, todos ligados ao estado |
| Configuração | Persistir alterações | ✅ `SettingsPage` grava via IPC e tem teste (`SettingsPage.settingsWork.test.tsx`) |
| Toast | Notificar sucesso/erro | ⚠️ só 4 usos do componente; erros de IPC via `statusBanner` global |
| Loading | Comunicar progresso | ⚠️ `Skeleton` 44 usos, mas **páginas de listagem sem estado de carregamento** |
| Empty state | Comunicar vazio | ✅ `EmptyState` 41 usos |

### 5.2 Estados de carregamento e erro

- `refreshAll` (`AppShell.tsx:398-420`) faz 12 chamadas em `Promise.all` com `.catch(() => [])` em 5 endpoints opcionais → **falha silenciosa**, sem aviso ao usuário.
- `HindsightSection.tsx:48` — `catch` com comentário `// ignore in mocked environments`: erro de status do Hindsight **invisível**.
- `lib/ipc.ts:2329` — `default: return null` no fallback: comando não implementado retorna `null` sem erro. (Hoje nenhum dos 185 comandos cai nele — armadilha latente, não bug ativo.)

### 5.3 Formulários — defeitos concretos

- `RemindersPage.tsx:178-188` (`handleFormSubmit`): **data inválida cai silenciosamente** em `submitWithOptions(1)` (relatório de 1 minuto) em vez de mostrar erro. O usuário recebe confirmação de um lembrete que pediu para não receber.
- `RemindersPage.tsx:190-200` (`handleResolveAll`): `await` sequencial no loop **sem `try/catch`** → erro no meio deixa alertas parcialmente resolvidos, sem toast.
- `SettingsPage.tsx:310-316` valida inteiro > 0; `RemindersPage.tsx:621` tem `required`; `pattern=` existe em **um** lugar (`SettingsPage.tsx:320`). Nenhuma biblioteca de validação.

### 5.4 Integridade do fallback de browser — P0

**Cobertura: completa.** Os 185 comandos invocados por `wrapInvoke` têm todos um `case` no fallback (81 em `ipc.ts:1120`, 106 em `ipcBrowserAura.ts:1323`). **Não falta comando.**

O problema é o oposto: **o fallback afirma ter feito o que não fez.**

| Comando | Local | Comportamento no browser |
|---|---|---|
| `plugins_execute_action` | `ipcBrowserAura.ts:4048-4081` | **sempre `status: "success"`**, sem executar nada |
| `updater_install_now` | `ipc.ts:2304-2321` | `status: "up_to_date"`, `progressPct: 100` — **falso 100%** |
| `agents_run_execute` / `agents_run_resume` | `ipcBrowserAura.ts:3727-3771` | marca `completed`, `finalResult: { executedIn: "browser_sandbox" }` |
| `github_sync_issues` | `ipc.ts:1831-1843` | `created: 0, updated: 0, skipped: N` — nunca sincroniza |
| `hindsight_run_maintenance` | `ipc.ts:2176-2188` | `ok: true, banksProcessed: 1` — não rodou |
| `plugins_discover` / `plugins_install` | `ipcBrowserAura.ts:3912-3968` | injeta **"Demo Operations Plugin"** fictício (`auradesk.local`) |
| `hermes_chat_send` | `ipc.ts:923-1077` | chat **simulado por regex** — só entende "criar tarefa:", "criar lembrete:", "resumo/summar/status" |
| `agents_overview` / `agents_bots_list` | `ipcBrowserAura.ts:3324-3342` | catálogo **estático** de 8 roles, `source: "agent_runtime"` |

O chat por regex, em particular, é o mais perigoso: a UI mostra uma resposta inteligente que não existe.

**O que o browser faz de verdade:** `hindsight_*` (30 comandos) e `memory_*` (3) fazem proxy HTTP real via `fetchHindsight` → `/__hindsight` (proxy Vite → `127.0.0.1:8919`). `knowledge_*` e `raglight_status` fazem health-check real em `/__lightrag` e `/__raglight`. `provider_credential_*` lança `credentials_unavailable_in_browser` (decisão de segurança **correta**).

### 5.5 i18n

- `i18next` + `i18next-browser-languagedetector` (`lib/i18n.ts:1-25`), `fallbackLng: "pt-BR"`, `supportedLngs: ["pt-BR","en"]`.
- `locales/pt-BR.json` e `locales/en.json`: **1362 chaves cada, paridade total** (diff = 0 nos dois sentidos).
- Strings hardcoded em inglês no TSX: **1** (`aria-label="AuraDesk"`, nome de produto — aceitável).
- **3 chaves mortas** (chamadas mas ausentes dos locales → a string da chave aparece na tela):
  - `dashboard.taskCreated` — `AppShell.tsx:767` (existe `kanban.taskCreated`)
  - `agentsHub.eventsError` — `AgentsHubPage.tsx:2270` (passa `{ message: runEventsError }`, nunca exibido)
  - `hermes.station.bankCategoryAll` — `AuraPyramidStation.tsx:5389` (protegido por `i18n.exists()`, o bloco **nunca aparece**)
- `AuraChatSidebar.tsx:217,383` e `AuraVoiceSettingsModal.tsx:258,497` usam `defaultValue` **em inglês** — idioma errado num app cujo fallback é pt-BR.

### 5.6 Acessibilidade

| Item | Estado |
|---|---|
| `prefers-reduced-motion` | ✅ duplo (CSS + JS) |
| Foco visível | ✅ global, consistente, 0 usos de `focus:ring` |
| Nome acessível em botão só-ícone | ✅ 208 `aria-label` |
| `role="dialog"` + `aria-modal` | ⚠️ `AuraVoiceSettingsModal.tsx:244` sem ambos |
| Contraste do accent no light | ❌ **1.94:1** — `--accent-primary: var(--aura-accent-rgb, 3 105 161)` (`globals.css:124`); o fallback `3 105 161` **nunca** aplica porque `--aura-accent-rgb` sempre existe (definido em `:root`, `globals.css:10`). Só o JS (`lib/theme.ts:118-127`) corrige em runtime — **após** o primeiro paint, e nunca se o JS falhar |
| Contraste `--border-subtle` no light | ⚠️ 2.32:1 (falha 3:1 de non-text), usado com `/0.4` |

### 5.7 Testes

- Unit/integration: **54 arquivos, 341 testes, todos passando** (baseline medido).
- E2E: 3 specs (`flows.spec.ts`, `chat-layout.spec.ts`, `galaxy-theme.spec.ts`).
- Cobertura: thresholds `lines/branches 70` (`test:coverage`).
- **Duas rotas de dados para tasks**: `lib/useTasks.ts` (não assina eventos) vs `AppShell` (assina `auradesk://tasks-updated`). Divergem.
- `isTauriRuntime` (`ipc.ts:544-550`) tem um ramo `if ("mock" in invoke)` que **nunca** dispara — o mock do teste não define `mock` como propriedade de `invoke`. O caminho Tauri pretendido por `ipc.test.ts` provavelmente não é exercitado.

---

## 6. Problemas encontrados — priorizados

### P0 — crítico

| # | Problema | Evidência | Impacto |
|---|---|---|---|
| **P0-1** | **Tema light quebrado**: canvas preto (galaxy WebGL nunca muda de tema) sob painéis light translúcidos → cinza lamacento; moldura da janela partida; itens ativos com baixo contraste | `globals.css:106-206`; `AppShell.tsx:1318-1325`; `AuraSpaceBackdrop.tsx:1-16`; captura `/settings` light | tema inteiro inutilizável |
| **P0-2** | **Command Palette sem scrim**: `bg-aura-backdrop/75` é classe inválida (existe `aura.overlay`, não `aura.backdrop`) → `backgroundColor` computado `rgba(0,0,0,0)` | `CommandPalette.tsx:306`; `tailwind.config.js:9-30`; medição Playwright | overlay inútil, paleta "flutua" sobre o conteúdo |
| **P0-3** | **Header mobile: título sobrepõe os controles** — `h1` `right=137` vs grupo de controles `left=89` a 390 px | `AppShell.tsx:1336-1494`; medição Playwright a 390 px | controles ilegivíveis em ~50% dos dispositivos |
| **P0-4** | **Falsos sucessos no fallback de browser**: 5 comandos reportam operação concluída sem executá-la | §5.4 | o usuário é enganado sobre o que o sistema fez |

### P1 — importante

| # | Problema | Evidência |
|---|---|---|
| **P1-1** | Roteador inerte: 17 rotas → mesmo `AppShell`; navegação manual por `pushState`; sem `useNavigate`/`Link`; sem 404 | `router.tsx:62-82`; `AppShell.tsx:330-357` |
| **P1-2** | Sem primitivo de layout: 161 superfícies à mão, mesma superfície com 4 raios | §4.3 |
| **P1-3** | 4 modais hand-rolled, 1 sem `role="dialog"` | `ui/Dialog.tsx:88`; `CommandPalette.tsx:306`; `ReminderModal.tsx:146`; `AuraVoiceSettingsModal.tsx:244` |
| **P1-4** | 3 chaves i18n mortas | §5.5 |
| **P1-5** | ~980 cores Tailwind cruas + 369 tamanhos de fonte arbitrários convivendo com os tokens | §4.3 |
| **P1-6** | Estado global monolítico (30+ `useState` em `AppShell`) + `zustand` dependência morta | `AppShell.tsx:176-262`; `package.json:29` |
| **P1-7** | Contraste do accent no light = 1.94:1 no fallback CSS | `globals.css:124`; `lib/theme.ts:118-127` |
| **P1-8** | Erro de formulário nunca aparece junto ao campo | §5.3 |
| **P1-9** | Nav mobile: 11 destinos num scroller sem afordância, rótulos em 46 px | `AppShell.tsx:1014-1063` |
| **P1-10** | `handleFormSubmit` de lembretes cai silenciosamente em `submitWithOptions(1)` com data inválida; `handleResolveAll` sem `try/catch` | `RemindersPage.tsx:178-200` |
| **P1-11** | `text-aura-text-strong` — classe inválida ×4 (texto herda a cor do pai) | `ProvidersSection.tsx:284,343,436,628` |
| **P1-12** | Grid de 3 colunas da página Agentes transborda o viewport em 1440 px | captura `/agents` |

### P2 — recomendado

| # | Problema | Evidência |
|---|---|---|
| **P2-1** | Kanban: título carrega instrução; badge "Exibindo 0 de 0 tarefas" redundante; 2 linhas de filtro | `KanbanPage.tsx` |
| **P2-2** | Settings: cabeçalho de seção repete o nome da aba; nav lateral com altura ≠ conteúdo; `<select>` nativo | `SettingsPage.tsx` |
| **P2-3** | `Input`/`Select`/`Textarea` = 3 cópias de 75 linhas | `components/ui/` |
| **P2-4** | `Toast` usa record em vez de CVA; `Button size="icon"` nunca usado | `ui/Toast.tsx`; `ui/Button.tsx` |
| **P2-5** | Sem token de tamanho de ícone (`h-3.5` dominante ×196, 5 tamanhos em uso) | 35 arquivos |
| **P2-6** | `IpcError.kind` inerte: heurística frágil, zero consumidores | `ipc.ts:505-538` |
| **P2-7** | `default: return null` silencioso no fallback | `ipc.ts:2329` |
| **P2-8** | Duas rotas de dados para tasks | `lib/useTasks.ts` vs `AppShell.tsx` |
| **P2-9** | Erros engolidos: `.catch(() => [])` ×5, `HindsightSection.tsx:48` | §5.2 |
| **P2-10** | `defaultValue` de i18n em inglês | `AuraChatSidebar.tsx:217,383`; `AuraVoiceSettingsModal.tsx:258,497` |
| **P2-11** | `updater_install_now` reporta 100% no browser | `ipc.ts:2304-2321` |
| **P2-12** | `isTauriRuntime` com ramo `"mock" in invoke` inalcançável | `ipc.ts:544-550` |

### P3 — refinamento visual

| # | Item | Evidência |
|---|---|---|
| **P3-1** | Keyframes CSS não expostas como `animate-*` no Tailwind | `globals.css:600-710`; `tailwind.config.js` |
| **P3-2** | Glassmorphism em praticamente toda superfície — hierarquia rasa | `globals.css:244-322` |
| **P3-3** | Ponte de compatibilidade CSS de ~245 linhas remapeando utilitários crus | `globals.css:341-585` |
| **P3-4** | Badge "Exibindo 0 de 0 tarefas" e chips de capability em `font-mono` 10 px | `AgentsHubPage.tsx` |
| **P3-5** | Escala tipográfica sem degraus declarados (369 `text-[Npx]`) | §4.3 |

---

## 7. Riscos técnicos

| Risco | Probabilidade | Impacto | Mitigação |
|---|---|---|---|
| Migrar 980 classes de cor crua em 33 arquivos | alta | alto | migrar por *hotspot* (`AuraChatPanel`, `DashboardPage`, `MemoryGlobeInspector`), nunca em bloco; o token já tem o valor equivalente |
| Trocar o `pushState` manual pelo router | média | alto | o `AppShell` já tem `activeTab`/`selectedNavTab` e um `selectTab` central — é ponto único de migração |
| Mexer no canvas WebGL da galáxia | média | alto | o `galaxyDark` já é flag no-op documentada; a correção do light é no *scrim*, não no canvas |
| Remover `zustand` | baixa | baixo | dependência sem uso; remover é seguro (verificar `pnpm-lock.yaml`) |
| Adicionar Radix | média | médio | 4 modais hand-rolled → unificar em `ui/Dialog` é suficiente; Radix é opcional |
| Escrever `Card`/`Panel` e converter 161 superfícies | alta | médio | começar pelos 3 hotspots (Hindsight 40, LightRAG 34, Agents 28) |

**Invariantes a preservar (contrato do repo):**
- `check-strings` — nenhuma string de UI hardcoded (exceto `description:` de capability MCP, que é em inglês por design).
- Paridade pt/en de locales.
- ADR-0014 (paridade browser ↔ Tauri) — qualquer mudança no fallback de browser precisa manter o comportamento observável idêntico.
- `apps/web/src/lib/ipc.ts` é o **único** lugar que chama `invoke`.

---

## 8. Priorização — o que fazer primeiro

**Onda 1 — corrigir o que está quebrado (P0)**
1. Tema light: dar ao light um canvas próprio (o galaxy permanece no dark, tema padrão, e no cockpit 3D) e recompor as superfícies.
2. `bg-aura-backdrop` → `bg-aura-overlay` (Command Palette) e `text-aura-text-strong` → `text-aura-primary` (4×).
3. Header mobile: título some abaixo de `sm`; header sem `overflow-x-auto`; controles reordenados.
4. Fallback de browser: os 5 falsos sucessos passam a reportar **degradação explícita** (`unavailable_in_browser`), nunca sucesso.

**Onda 2 — consolidar o design system (P1-2, P1-3, P1-5)**
5. Primitivos `Card`/`Panel`, `Stack`, `Icon` (escala de tamanho), `Field` (unifica Input/Select/Textarea).
6. Migrar os 3 hotspots de superfície para `Card`/`Panel`.
7. Unificar os 4 modais em `ui/Dialog`.

**Onda 3 — navegação e ergonomia (P1-1, P1-8, P1-9, P1-10)**
8. Roteador real: `<Routes>` por página, `useNavigate`, página 404.
9. Bottom bar mobile: 4 destinos primários + "Mais" (sheet com o resto).
10. Validação de formulário com erro no campo + `role="alert"`.

**Onda 4 — refinamento (P2, P3)**
11. Tipografia: escala de tokens (`text-aura-xs/sm/base/md/lg`) migrando os 369 `text-[Npx]`.
12. Chrome do dashboard: hierarquia de profundidade real (canvas → surface → elevated → overlay).
13. Feedback de atividade: skeleton nas listagens, empty states nos pontos cegos.

**Fora de escopo (depende de backend, documentado):**
- Chat por regex → LLM real: `hermes_chat_send` precisa de um backend funcional no browser (hoje é degradação, não bug).
- `plugins_*` reais, `updater_*` real, `github_sync_issues` real: dependem do backend Tauri; no browser devem degradar explicitamente.
- `agents_overview` estático: idem.

---

## 9. Verificação do baseline

| Checagem | Comando | Resultado |
|---|---|---|
| Tipos | `pnpm --filter @auradesk/web typecheck` | ✅ passa |
| Testes | `pnpm --filter @auradesk/web test` | ✅ **54 arquivos / 341 testes**, 8.74 s |
| Erros de console | Playwright, 14 rotas | 2 erros de rede (proxy `/__lightrag/health`, `/__raglight/health` → 500 — esperado: serviços locais ausentes) |
| Tauri | não exercitado (sem shell nativo neste ambiente) | — |
