# Auditoria Real da Tela do Agente Aura (`UX-AGENT-01`)

**Data:** 2026-12-15  
**Ambiente:** `http://localhost:5173/` (Vite dev server — modo browser)  
**Resoluções testadas:** `1920×1080`, `1366×768`, `1024×768`, `390×844`  
**Serviços observados no ambiente:**
- **Núcleo IA / Hermes CLI:** Modo offline do navegador (`IA: offline · offline`, `Hermes CLI offline — analisador local de propostas ativo`).
- **Hindsight Memória:** Daemon ativo (`12 banks`, 48 memórias em órbita 3D).
- **RAGLight Arquivos:** Desativado.
- **Voz / STT Local:** Online (`/__voice/health` HTTP `200`, `/__voice/v1/audio/voices` HTTP `200` com 72 vozes, `/__stt/health` HTTP `200`).

> [!NOTE]
> **Limitações do Modo Browser (Cenário C):** Fora do runtime Tauri, `ipcBrowserAura.ts` executa `hermes_chat_send` de forma síncrona no analisador local offline e `hermes_chat_cancel` retorna `false`. Streaming de tokens em tempo real e cancelamento de geração LLM não existem no modo browser e serão validados posteriormente no app Tauri.

---

## 1. Reconhecimento dos 18 Pontos da Interface

| # | Área | Status Real Observado |
| :--- | :--- | :--- |
| 1 | Área principal da conversa | `aura-chat-panel` (`340px` em `left`/`right`, `460px` em `center`, `530px` com sidebar aberta). Sobrepõe parte do palco 3D em `center` e colide com controles em cabeçalho estreito. |
| 2 | Campo de digitação | `<input type="text">` de linha única (`0` `<textarea>`). Não aceita quebra de linha (`Shift+Enter` envia) e trunca o placeholder em `340px`. |
| 3 | Botão de envio | `button "Enviar"` desabilitado quando vazio; quebra para 2ª linha quando `"Parar voz"` (TTS) aparece junto dos controles de voz em largura de `340px`. |
| 4 | Botões de voz / anexos | Possui `Conversa Live`, `Transcrever Áudio`, `Voz` e modal `Configurações de voz`. Não há botão de anexo (`<input type="file">` = `0`). |
| 5 | Seleção/exibição de modelo e provider | Exibido no `TopContextBar` (`offline · offline`), Menu de Status e HUD do palco. Não há seletor de modelo dentro do painel de chat. |
| 6 | Identificação de agente/sessão | Cabeçalho mostra ícone + badge de contagem (`18`), mas **não exibe título da sessão nem nome do agente**; `+ Nova sessão de chat` colide sobre o badge e o toggle da sidebar. |
| 7 | Indicadores de execução | Badge `"Aura respondendo"` aparece brevemente no HUD do palco; `"Parar voz"` aparece no composer durante TTS. Sem spinner/indicador no transcript em modo offline. |
| 8 | Ferramentas / quick chips | 3 chips acima do composer (`Propor tarefa`, `Propor lembrete`, `Resumo do dia`) + 4 sugestões no estado vazio. |
| 9 | Mensagens do usuário | Alinhadas à direita, avatar `V`, botão `Editar`, horário. |
| 10 | Respostas do agente | Alinhadas à esquerda, avatar `A`, ações `Ouvir`, `Copiar`, `Refazer`, horário. |
| 11 | Estados de carregamento/erro | Modo offline responde sincronamente; estado vazio orienta com `"O que a Aura deve assumir?"` e 4 sugestões. |
| 12 | Cancelamento de execução | Não existe no modo browser (apenas `"Parar voz"` para TTS). |
| 13 | Histórico e troca de sessões | `AuraChatSidebar` funcional (criar sessão, buscar, filtrar por projeto/contexto geral, persistência em reload). Em `390×844` abre como overlay transparente sobre todo o chat. |
| 14 | Painéis laterais | `SidebarNav` global (`240px`) + `AuraChatSidebar` (`208px`/`224px`). Em `1024×768` com ambas abertas, o palco 3D encolhe para `254px`. |
| 15 | Menus e popovers | `aura-status-menu-btn`, `aura-layout-popover` e `AuraVoiceSettingsModal` fecham por clique fora/botão, mas **nenhum fecha com `Escape`**. |
| 16 | Scroll | `aura-transcript` com scroll único vertical (`479.5px` em `1366×768`), sem scroll horizontal na página. Botão `"Mensagem mais recente"` sobrepõe mensagens e ações `Copiar`/`Editar`. |
| 17 | Redimensionamento e dock | `Esquerda` (`340px`), `Centro` (`460px`), `Direita` (`340px`); transparências `Clara`/`Equilibrada`/`Sólida`; tamanhos `Compacto`/`Normal`/`Largo`. |
| 18 | Legenda de atalhos | Rodapé `Enter envia · ↑ ↓ histórico · Ctrl K comandos` permanece visível até no mobile `390×844` e omite `Shift+Enter`. |

---

## 2. Verificação das 8 Hipóteses

| Hipótese | Veredito | Evidência Medida no Navegador |
| :--- | :--- | :--- |
| **H1** (Painel `lg+` sobreposto em `z-30` cobrindo o mapa) | **Confirmada em `center` / parcial em `left`/`right`** | Em `1366×768` (`dock=center`), `aura-chat-panel` (`x=573..1033`) cobre `Hindsight Memória` (`x=506.9..792.5`) e `Expandir Universo 3D` (`x=923.8..1045`). Em `left`/`right` o layout já divide ou usa insets, mas precisa split view explícito e limpo com `hudInset=0`. |
| **H2** (`Input` de linha única sem `Shift+Enter`) | **Confirmada** | `inputCount: 1, textareaCount: 0`. `Shift+Enter` enviou a mensagem imediatamente (`shiftEnterDidSubmit: true`, `shiftEnterHasNewline: false`). |
| **H3** (Popovers sem detecção de colisão / `Escape`) | **Parcial (Escape falhou em todos)** | Em `1366×768`, `layout-popover` e `status-menu` abriram sem corte de borda, porém **nenhum dos dois nem o modal de voz fecharam com `Escape`**. |
| **H4** (Mobile `390×844` palco `36%` empurra composer) | **Descartada na base / Crítica na sidebar** | Com sidebar fechada, `stage=286.55px` e `panel=509.45px` mantêm o composer (`y=652.5..844`) na tela. Porém, ao abrir `AuraChatSidebar`, ela vira overlay transparente sobre o chat inteiro. |
| **H5** (Altura reduzida após UX-02 `TopContextBar` 48px) | **Confirmada** | Em `1024×768` e `1366×768`, a barra de `48px` reduz a área útil vertical para `720px`, agravando compressão com 3 colunas. |
| **H6** (Navegação de sessões duplicada) | **Confirmada** | `TopContextBar` e cabeçalho do chat não refletem a troca de sessão na `AuraChatSidebar` (título estático). |
| **H7** (Botão `"Mensagem mais recente"` sobrepõe mensagens) | **Confirmada** | Em `1366×768` (`scroll` para cima), o botão (`y=521.5..564.5`) fica exatamente sobre a última mensagem visível e oclui `Copiar` / `Editar`. |
| **H8** (`dock=center` `h-[62%]` corta/aperta em 768px) | **Confirmada** | Em `1366×768`, `dock=center` sobrepõe os controles superiores do palco 3D (`y=60..95`) além de comprimir o transcript. |

---

## 3. Catálogo de Problemas Encontrados

### 3.1 Bugs Funcionais

- **UXA-01 — `Shift+Enter` envia mensagem em vez de inserir quebra de linha**
  - **Gravidade:** Crítica
  - **Componente:** `AuraChatPanel.tsx` (`Input` em L2896–2913, `handlePromptKeyDown` em L1442)
  - **Passos para reproduzir:** Digitar texto no campo do composer e pressionar `Shift+Enter`.
  - **Atual:** Dispara submit do `<form>` (`shiftEnterDidSubmit: true`) e envia o texto como linha única.
  - **Esperado:** `Shift+Enter` insere `\n` e expande o campo (1 a 8 linhas); `Enter` envia.
  - **Evidência:** `assets/ux-agent/before/before-1366x768-initial.png`
  - **Causa técnica:** Uso de `<Input type="text">` dentro de `<form onSubmit={handleSubmit}>` sem `<textarea>` nem checagem de `Shift+Enter`.

- **UXA-02 — Popovers e modal de voz ignoram a tecla `Escape` e não restauram foco**
  - **Gravidade:** Alta
  - **Componente:** `AuraChatPanel.tsx` (`statusMenuOpen` L2081, `layoutMenuOpen` L2386) e `AuraVoiceSettingsModal.tsx` (L244)
  - **Passos para reproduzir:** Abrir menu de status `(i)`, popover de layout ou modal de voz e pressionar `Escape`.
  - **Atual:** Todos permanecem abertos (`expAfterEsc: "true"`, `popoverVisAfterEsc: true`). No modal de voz, bloqueia cliques abaixo até clicar em `Fechar`.
  - **Esperado:** `Escape` fecha o popover/modal ativo e devolve o foco ao botão trigger.
  - **Evidência:** `assets/ux-agent/before/before-1366x768-status-menu.png`, `assets/ux-agent/before/before-1366x768-layout-popover.png`
  - **Causa técnica:** Popovers customizados ad-hoc sem usar o primitivo `<Popover>` da UX-01 e ausência de listener `keydown` para `Escape` em `AuraVoiceSettingsModal.tsx`.

### 3.2 Problemas de Layout

- **UXA-03 — Colisão severa de botões no cabeçalho do chat (`+ Nova sessão de chat` oclui badge e toggle da sidebar)**
  - **Gravidade:** Crítica
  - **Componente:** `AuraChatPanel.tsx` (Header L2217–2289)
  - **Passos para reproduzir:** Abrir o AuraDesk em `1366×768` ou `1024×768` com mensagens na conversa e alternar `AuraChatSidebar`.
  - **Atual:** Com largura de `340px` (sidebar fechada) ou `306px`/`322px` (sidebar aberta), `+ Nova sessão de chat` sobrepõe o badge de contagem (`"18"`) e oclui `[data-testid="aura-sessions-sidebar-btn"]`, fazendo o botão `"Ocultar conversa"` cair para segunda linha.
  - **Esperado:** Botões do cabeçalho alinhados sem sobreposição (`min-w-0`, rótulos compactos ou agrupados, botões sempre clicáveis).
  - **Evidência:** `assets/ux-agent/before/before-1366x768-sidebar.png`, `assets/ux-agent/before/before-1366x768-scroll-overlap.png`
  - **Causa técnica:** Header `flex` com muitos botões de largura fixa/texto longo em coluna estreita (`306px`–`340px`) sem priorização nem compressão responsiva.

- **UXA-04 — `AuraChatSidebar` em mobile (`390×844`) abre como overlay transparente ilegível sobre o chat**
  - **Gravidade:** Crítica
  - **Componente:** `AuraChatPanel.tsx` (L2188–2213) e `AuraChatSidebar.tsx`
  - **Passos para reproduzir:** Redimensionar para `390×844` e clicar no ícone da sidebar de sessões (`[data-testid="aura-sessions-sidebar-btn"]`).
  - **Atual:** A sidebar (`248px`) flutua sobre o chat sem backdrop escuro, misturando texto da lista de sessões com o transcript e ocluindo o header/composer.
  - **Esperado:** Em `< xl` / mobile, abrir como drawer sólido com backdrop clicável que fecha ao clicar fora ou pressionar `Escape`.
  - **Evidência:** `assets/ux-agent/before/before-390x844-mobile-sidebar.png`
  - **Causa técnica:** `div className="absolute inset-y-0 left-0 z-40 ..."` sem backdrop e herdando classe translúcida `transparency.header` no mobile.

- **UXA-05 — Botão `"Mensagem mais recente"` sobrepõe mensagens e bloqueia `Copiar` / `Editar`**
  - **Gravidade:** Alta
  - **Componente:** `AuraChatPanel.tsx` (L2781–2792)
  - **Passos para reproduzir:** Enviar 8+ mensagens e rolar o transcript para cima.
  - **Atual:** O botão `absolute bottom-3` flutua sobre o conteúdo do transcript na altura `y=521.5..564.5`, cobrindo texto e ações das mensagens visíveis.
  - **Esperado:** Posicionamento seguro que não oclua ações das mensagens (ou padding/ancoragem limpa acima do composer).
  - **Evidência:** `assets/ux-agent/before/before-1366x768-scroll-overlap.png`
  - **Causa técnica:** Botão `absolute bottom-3` sobreposto ao container de scroll sem reserva ou deslocamento adequado.

- **UXA-06 — `dock=center` sobrepõe controles e HUD do Mapa Galáctico**
  - **Gravidade:** Alta
  - **Componente:** `AuraChatPanel.tsx` (L2171–2175)
  - **Passos para reproduzir:** Abrir menu de layout e selecionar `Centro` em `1366×768`.
  - **Atual:** O painel (`w=460, h=720`, `inset-y-0`) invade a faixa superior do palco (`y=60..95`), cobrindo `Hindsight Memória` e `Expandir Universo 3D`.
  - **Esperado:** Overlay centralizado com margens verticais seguras (`lg:inset-y-12` ou `max-h-[calc(100%-6rem)]`) preservando os controles superiores do mapa.
  - **Evidência:** `assets/ux-agent/before/before-1366x768-dock-center.png`
  - **Causa técnica:** `lg:inset-y-0 lg:h-full` no modo `dock === "center"` com `showTranscript === true`.

- **UXA-07 — Em `1024×768`, 3 colunas abertas comprimem palco 3D para `254px` e empilham HUD em 5 linhas**
  - **Gravidade:** Alta
  - **Componente:** `AuraChatPanel.tsx` (L2189, `auraChatLayout.ts` L162–170)
  - **Passos para reproduzir:** Abrir o app em `1024×768` e abrir a `AuraChatSidebar`.
  - **Atual:** `SidebarNav` (`240px`) + `AuraChatSidebar` (`208px`) + chat (`322px`) deixam apenas `254px` para o mapa 3D, sobrepondo a pirâmide e quebrando controles do HUD.
  - **Esperado:** Em `< xl` (`1024px`), `AuraChatSidebar` deve funcionar como drawer interno sobre a área do chat (sem subtrair largura do mapa) e o painel lateral em split view deve respeitar largura máxima segura.
  - **Evidência:** `assets/ux-agent/before/before-1024x768-layout.png`
  - **Causa técnica:** `lg:static lg:w-[208px]` ativa coluna lateral fixa já a partir de `1024px` (`lg`), somada ao `SidebarNav` global de `240px`.

- **UXA-08 — Layout desktop `left`/`right` deve usar split view estrutural explícito sem `hudInset` artificial**
  - **Gravidade:** Média
  - **Componente:** `AuraChatPanel.tsx` (L1991–2000, L2025–2033, L2168–2186) e `auraChatLayout.ts`
  - **Atual:** Painel em `lg:absolute` com compensação via `hudInsetLeftPx` / `hudInsetRightPx`.
  - **Esperado:** Colunas flex reais lado a lado em `lg+` (`dock=left/right`), com `hudInset=0`, reservando espaço real tanto para o mapa quanto para o chat.
  - **Evidência:** `assets/ux-agent/before/before-1920x1080-initial.png`

### 3.3 Usabilidade e Hierarquia Visual

- **UXA-09 — Cabeçalho não identifica claramente a sessão ativa nem o agente/provider**
  - **Gravidade:** Média
  - **Componente:** `AuraChatPanel.tsx` (L2251–2267), `AppShell.tsx`
  - **Atual:** Título da sessão é escondido/comprimido pela colisão de botões e `TopContextBar` exibe texto estático sem refletir a sessão selecionada na `AuraChatSidebar`.
  - **Esperado:** Cabeçalho exibe sessão ativa + badge de agente/binding de forma legível, sem poluição.

- **UXA-10 — Barra de ações do composer quebra `"Enviar"` para 2ª linha durante TTS e trunca placeholder em `340px`**
  - **Gravidade:** Média
  - **Componente:** `AuraChatPanel.tsx` (L2896–3123)
  - **Atual:** Placeholder corta em `"ou \"resum"` a `340px`; botão `"Parar voz"` empurra `"Enviar"` para baixo; legenda `Ctrl K comandos` aparece no mobile `390px`.
  - **Esperado:** Placeholder conciso que cabe em `340px`, controles compactos na barra inferior sem quebrar o botão principal, e atalhos desktop ocultos em mobile (`hidden sm:flex`).

### 3.4 Acessibilidade

- **UXA-11 — Falta de retorno de foco e fechamento por teclado (`Escape`) em menus/modais**
  - **Gravidade:** Alta (vinculado a UXA-02)
  - **Componente:** `Popover.tsx`, `AuraChatPanel.tsx`, `AuraVoiceSettingsModal.tsx`
  - **Esperado:** `Escape` fecha o overlay e restaura foco ao botão disparador; backdrop clicável em drawers/modais.
