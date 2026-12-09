# AuraDesk — UI Overhaul, Conversation Experience & Multi-Provider Engine

**Data:** 2026-11-29 (revisado em 2026-12-09)
**Branch:** `feature/ui-overhaul-multi-provider` (base `594d4f5`)
**Push:** mergeado na `main` em `fe99146` (PR #36). A versão original deste
documento dizia "nenhum — conforme a missão"; isso deixou de ser verdade
quando o PR foi mergeado. O estado do cofre de segredos e a execução de
estabilização estão em `docs/STABILIZATION_SECRET_STORE_REPORT.md`.

> Documento operacional (PT-BR). As ADRs em `docs/architecture/` e
> `docs/decisions/` seguem em inglês, por convenção da série.

---

## 1. O que foi entregue

| Fase | Resultado | Commits |
|---|---|---|
| 0 — Preservação | Estado do working tree preservado antes de qualquer correção | `7e41fe6` |
| 1 — Auditoria | Quatro inventários completos (P0–P3) + correções | `0bb47e9`, `77d59f9`, `af481cf`, `e1ee7ac` |
| 2 — Conversas | Conversa nova por lançamento, título contextual, histórico | `969d5c7` |
| 3 — Multi-provider | Registro de providers e chaves, fallback automático, interface | `af1eb43`, `21a5567` |
| 4 — Configurações | Toda configuração apresentada foi verificada e corrigida | `af481cf`, `e1ee7ac` |
| 5 — Acabamento visual | Correções de consistência e responsividade | `4639950` |
| 6 — Testes | Os 13 cenários obrigatórios, sem uma chave real | `587860b` |

---

## 2. A auditoria (FASE 1)

Quatro subagentes varreram a interface inteira em paralelo. Um deles (o
escopo *settings/shell*) falhou por limite de tokens e foi refeito — o
relatório perdido cobria justamente `SettingsPage.tsx`, `pages/settings/**`,
`AppShell.tsx`, `router.tsx`, `CommandPalette.tsx`, `AlertLockPage.tsx`,
`CompactPage.tsx` e `components/ui/**`.

### 2.1 Resumo dos achados

| Relatório | P0 | P1 | P2 | P3 |
|---|---|---|---|---|
| Produtividade (Kanban, Pomodoro, Relatórios, Lembretes) | 0 | 2 | 5 | 5 |
| Conversas (chat, sessões, título) | 1 | 4 | 7 | 1 |
| Agentes e contexto (Agents Hub, Hindsight, sessões) | 0 | 1 | 10 | 2 |
| Configurações e shell | 0 | 0 | 5 | 7 |

### 2.2 Achados que se provaram falsos

Dois achados dos subagentes foram descartados depois de ler o código: o grid
do Pomodoro já estava correto e `estimate_min` já era `Option<Option<i32>>`.
A hipótese mais forte do quarto relatório — "alguma chave de configuração
escrita pelo frontend é rejeitada pelo backend" — também foi **refutada** por
verificação programática: as 51 chaves de `SettingsKey` fazem round trip
(`as_str` ↔ `from_str`).

### 2.3 Correções relevantes

- **Perda de dados (P1):** o editor de memória do Hindsight escrevia o texto
  de uma memória por cima de outra. Agora o editor guarda o `id` da memória
  que abriu e recusa salvar sobre outra.
- **Aprovação por passo (P2):** "Aprovar e executar" aprovava **todos** os
  passos bloqueados de uma vez. Agora aprova só o próximo passo.
- **Trilha de auditoria (P2):** uma falha na consulta da trilha aparecia
  como "nenhum evento". Agora o erro é mostrado.
- **Inspeção de memória (P2):** o inspetor do globo absorvia as falhas. Agora
  informa que os detalhes não puderam ser carregados.
- **Exclusões destrutivas (P2):** banco, sessão e bot passam a exigir um
  segundo clique.
- **Configurações que não faziam nada (P2):**
  - `hindsight.graph_node_limit` e `hindsight.recall_top_k` existiam em
    `as_str` mas **não** em `from_str` — o backend rejeitava as duas.
  - `hindsight.recall_top_k` não era lido por ninguém: só afetava o botão de
    consulta de teste. Agora define a recuperação real da Aura.
  - O dashboard oferecia "3s", mas o intervalo era fixado em 5s.
  - O filtro de tipo de memória era ignorado no caminho unificado da busca.
  - A missão do banco era escrita também no campo *background* do daemon.
- **Plugins (P2):** a instalação montava `~/.local/share/...` à mão, que o
  Rust não expande — a instalação falhava sempre. O backend agora resolve o
  `~`, aceita o id do plugin e procura o diretório real.
- **Paleta de comandos (P2):** modal sem *focus trap* e que não fechava com
  `Escape` quando o foco saía do campo. Agora usa a semântica correta de
  combobox/listbox, fecha com `Escape` e prende o foco.
- **Navegação (P2/P3):** no layout superior, o modo "oculto" da barra lateral
  removia **toda** a navegação. Agora o logo dobra a navegação superior e o
  header traz o caminho de volta.
- **Chave da API (P3):** aparecia em texto claro; agora é mascarada.
- **Plugins (P3):** a seção inteira estava em português fixo, ignorando o
  idioma escolhido; e três controles não tinham nome acessível.

---

## 3. Conversas (FASE 2)

- **Conversa nova por lançamento.** O `AppShell` cria (ou reaproveita uma
  conversa vazia) **uma única vez** por lançamento — não a cada renderização,
  nem a cada troca de aba.
- **Título contextual.** `derive_conversation_title` remove a abertura, o
  verbo e o artigo, e corta em fronteira de palavra:
  *"Preciso configurar um servidor Proxmox"* → **"Servidor Proxmox"**.
  O título é determinístico (sem LLM), não bloqueia a resposta, preserva o
  título escrito à mão e tem fallback determinístico.
- **CLI do Hermes.** A resposta do CLI passou a ser **persistida** — antes
  perdia-se no restart.

---

## 4. Multi-provider (FASE 3)

- `ProviderRegistry` (`crates/auradesk-core/src/application/providers.rs`):
  vários providers, várias chaves por provider, ordem de uso, estado
  operacional, cooldown por categoria de erro.
- **Classificação de erro:** 401, 403, 429, quota, timeout, conexão, 5xx,
  modelo indisponível, requisição inválida, conteúdo recusado. Só as falhas
  que justificam trocam de chave o fazem; uma requisição malformada nunca é
  repetida.
- **Segredos:** vivem no `SecretStore` (cofre do SO quando disponível). O
  banco guarda apenas a referência e uma dica mascarada; nada de segredo no
  SQLite, no `localStorage` ou nos logs. O fallback do browser declara que
  **não guarda segredos**.

---

## 5. Acabamento visual (FASE 5)

Um quinto inventário percorreu o shell, o painel, o Kanban, o Pomodoro, os
Relatórios, os Lembretes, as Sessões e o chat, olhando para carregamento,
estado vazio, estado de erro, responsividade, consistência, foco de teclado e
animação.

### 5.1 Correções aplicadas

- **Descrição de uma configuração espremida (P2):** a coluna de texto da
  linha de configuração perdia a largura para o controle e a descrição
  quebrava uma palavra por linha. Agora o texto tem um mínimo legível e o
  controle desce para a linha de baixo quando não cabe.
- **Cabeçalho do chat cortado (P2):** os controles do cabeçalho rolavam para
  fora do painel no layout de quatro colunas. Agora quebram linha.
- **Histórico do chat (P2):** a conversa que ainda estava sendo lida
  aparecia como "O que a Aura deve assumir?" — o estado vazio. Agora há um
  estado de carregamento, e a falha da leitura é mostrada em vez de virar
  uma lista vazia.
- **Customizador do painel (P2):** o botão só existia a partir de 768 px.
- **Cabeçalho do aplicativo (P2):** em 360–400 px o seletor de idioma era
  cortado. O cabeçalho agora rola na horizontal.
- **Foco de teclado (P2):** os cards de indicador e as ações das mensagens
  do chat não mostravam onde o foco estava.
- **Botões em voo (P3):** criar uma tarefa no painel agora mostra o estado
  da operação — o duplo clique não cria duas tarefas.
- **Erro dos Relatórios (P3):** a mensagem existia, mas nunca era exibida.
- **Raios de canto (P3):** os filtros e os botões do Kanban usavam raios
  diferentes na mesma barra.
- **Relógio do Pomodoro (P3):** a cor mudava entre o estado ocioso e o ativo.
- **Colunas do Kanban no celular (P3):** 360 px de altura por coluna.
- **Alvos de toque (P3):** os botões de ícone do chat agora têm o tamanho
  mínimo de um dedo em telas de toque (`pointer: coarse`).

### 5.2 Achado refutado por verificação

O relatório apontou que as cores `slate-*` fixas quebrariam o tema claro.
**Falso.** `styles/globals.css` já tem uma ponte de compatibilidade que
remapeia `text-slate-50/100/200` para `text-primary` e `text-slate-300/400/500`
para `text-secondary`/`text-muted` no tema claro, com uma exceção explícita
para o cromo da galáxia. A medição do estilo computado no navegador
confirmou: o rótulo de um indicador do painel resolve para `rgb(51, 65, 85)`
(=`--text-secondary`) e o compositor do chat continua escuro com texto claro.

### 5.3 O que segue como melhoria menor

- O **widget de rotinas** do painel mostra os intervalos padrão quando o
  resumo ainda não chegou. Os valores são os das configurações reais — não
  são dados inventados — mas o painel não distingue "configurado" de
  "padrão do sistema" enquanto o resumo não carrega.
- Os **botões de catálogo de skills** gravam skills reais, com um texto
  modelo embutido no frontend. O registro é verdadeiro; o conteúdo não vem
  de um catálogo do backend.
- **Dashboard, Kanban e Pomodoro** ainda não mostram um *skeleton* durante o
  primeiro carregamento (os Relatórios, as Sessões e o Hindsight já
  mostram).

---

## 6. Configurações (FASE 4)

Verificação mecânica: as 51 chaves de `SettingsKey` são referenciadas fora
do próprio enum e todas fazem round trip. Um teste novo
(`crates/auradesk-core/tests/settings_key_contract.rs`) fixa esse contrato
para que uma chave morta não volte a entrar.

---

## 7. Os 13 cenários obrigatórios (FASE 6)

Todos automatizados, **sem uma única chave real**. O segredo do teste é
escrito pelo próprio teste e nunca sai da máquina.

| # | Cenário | Onde |
|---|---|---|
| 1 | Fechar e reabrir o aplicativo | `AppShell.launchSession.test.tsx` |
| 2 | Criar nova conversa automaticamente | `AppShell.launchSession.test.tsx` |
| 3 | Preservar conversas antigas | `AppShell.launchSession.test.tsx` |
| 4 | Renomear conversa automaticamente | `AuraChatPanel.autoTitle.test.tsx` |
| 5 | Cadastrar dois providers | `provider_scenarios.rs` |
| 6 | Cadastrar várias chaves no mesmo provider | `provider_scenarios.rs` |
| 7 | Reiniciar e confirmar persistência das credenciais | `provider_scenarios.rs` |
| 8 | Simular quota excedida | `provider_scenarios.rs` |
| 9 | Confirmar troca automática de chave | `provider_scenarios.rs` |
| 10 | Simular falha de todas as chaves | `provider_scenarios.rs` |
| 11 | Confirmar fallback para outro provider | `provider_scenarios.rs` |
| 12 | Ausência de duplicação de mensagens | `AuraChatPanel.noDuplication.test.tsx` |
| 13 | Funcionamento das configurações | `SettingsPage.settingsWork.test.tsx` |

**Gates na fechamento da fase:** `cargo test --workspace` (24 binários
verdes), `pnpm typecheck` ✅, `pnpm test` (54 arquivos / 341 testes) ✅,
`pnpm build` ✅.

---

## 8. Decisões que continuam em aberto

1. **Cofre de segredos — resolvido em 2026-12-09.** Esta máquina tem
   `secret-tool` no nix store e o serviço de segredos do SO responde
   (KWallet via D-Bus), mas o binário não está no `PATH`. O `SecretStore`
   agora usa o cofre do SO por padrão, só aceita o fallback em arquivo 0600
   mediante configuração explícita (`AURADESK_SECRET_STORE=file`), nunca
   degrada em silêncio e expõe o backend usado. A entrada `raglight:api_key`
   foi tirada do SQLite. O que continua aberto: `ai.api_key` (chave legada
   de provider) ainda vive na tabela `settings` — ver o relatório de
   estabilização.
2. **As seis decisões abertas da ADR-0016** (planner opt-in, `ModelProvider`
   em `auradesk`, `MemoryPort` estreito no core, reuso de `memory.rs`, sem
   paralelismo, `V018` separada) continuam sem aprovação — o Agent Engine
   não foi alterado nesta missão.
3. **Catálogo de skills e bots de exemplo.** Os botões de catálogo gravam
   skills reais, mas com conteúdo-modelo embutido no frontend. Não é uma
   funcionalidade simulada (o registro é real), mas o conteúdo não vem de
   um catálogo do backend.

---

## 9. O que **não** foi tocado

- O **Hindsight** (unidade, API, Postgres, contêineres de voz) — nenhuma
  alteração.
- O **Nix Flake** e a infraestrutura de produção.
- As migrations **V018/V019** foram escritas e registradas, mas **não** foram
  aplicadas à mão: a aplicação as aplica sozinha na abertura.
- Nada foi enviado para o repositório remoto — **falso**: o PR #36 foi
  mergeado na `main` em `fe99146`.
