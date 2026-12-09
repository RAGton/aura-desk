# AuraDesk — Estabilização, Cofre de Segredos e Recuperação do RAG

**Data:** 2026-12-09
**Branch:** `fix/raglight-context-sources` (a partir de `main` @ `a0e7140`)
**Push:** nenhum — conforme a missão.

> Documento operacional (PT-BR). Relatório de execução real: nada aqui é
> suposição, cada afirmação tem arquivo, linha ou comando de evidência.

---

## 1. Diagnóstico atualizado

### 1.1 O estado da branch da missão

A missão partiu da premissa de que a branch `feature/ui-overhaul-multi-provider`
tinha 11 commits e nenhum push. **A premissa não confere com o repositório:**

| afirmação da missão | estado real | evidência |
|---|---|---|
| branch atual é `feature/ui-overhaul-multi-provider` | branch atual é `main` | `git branch --show-current` → `main` |
| 11 commits, sem push | 0 commits à frente de `main`; **73 atrás** | `git rev-list --count main..feature/ui-overhaul-multi-provider` → `0`; `git rev-list --count feature/ui-overhaul-multi-provider..main` → `73` |
| trabalho não integrado | **já mergeado** na `main` | `git merge-base --is-ancestor feature/ui-overhaul-multi-provider main` → true; merge `fe99146` (PR #36) |
| sem push | **no origin** | `git ls-remote --heads origin feature/ui-overhaul-multi-provider` → `e865b12` |

O `docs/UI_OVERHAUL_STATUS.md` repetia a premissa errada ("Push: nenhum",
"Nada foi enviado para o repositório remoto"). Corrigido nesta execução.

O trabalho desta execução vive em `fix/raglight-context-sources`,branch nova a
partir da `main`, porque a branch da missão já está integrada.

### 1.2 O ambiente real do cofre de segredos

| fato | valor | evidência |
|---|---|---|
| `secret-tool` no `PATH` | **ausente** | `which secret-tool` → not found |
| `secret-tool` no nix store | **presente** | `/nix/store/8m7dc8jxfsw2b3drl98hh4nj6nda5nyl-libsecret-0.21.8.2/bin/secret-tool` |
| serviço de segredos do SO | **respondendo** | `secret-tool store` + `lookup` contra `com.ragton.auradesk` retornaram o valor gravado; daemon `kwalletd6` ativo (PID 39762) |
| sessão D-Bus | presente | `DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus` |
| pastas de fallback em texto claro | **120 arquivos** em `~/.local/share/com.ragton.auradesk/secrets/`, 268 em `~/.local/share/com.ragton.auradesk-test-scenarios/secrets/` | leitura do diretório |

O cofre do SO **funciona** nesta máquina. O que faltava era o binário no
`PATH` — e o `SecretStore` degradava para arquivo sem avisar ninguém.

### 1.3 O RAGLight (achado anterior, mesma execução)

O serviço respondia `{"ok":true}` no `/ingest` mesmo quando a embedding
falhava: o erro virava warning engolido (`⚠️ Future raised an exception ... in
add`) e a collection ficava vazia. Causa raiz do vazio: a chave Gemini do
usuário não tem `text-embedding-004` nem `gemini-2.0-flash` (404), só
`models/gemini-embedding-001`, `models/gemini-embedding-2` e
`models/gemini-embedding-2-preview`.

---

## 2. Problemas encontrados

| # | severidade | problema | evidência |
|---|---|---|---|
| P1 | **alta** | `SecretStore` degrada para arquivo 0600 **em silêncio** quando o `secret-tool` falta ou falha. `set_secret` devolvia `Ok(())` nos dois casos. | `crates/auradesk-core/src/infrastructure/secret_store.rs` (antes da correção, linhas 63-87) |
| P2 | **alta** | A chave da API do RAGLight vivia em texto puro na tabela `settings` do SQLite (`raglight.api_key`) e era devolvida ao browser em toda leitura de settings. | `crates/auradesk/src/raglight.rs:254`, `crates/auradesk/src/ipc/time.rs:368-380` |
| P3 | **alta** | Colisão de namespace: a chave de um plugin (`{plugin_id}:{secret_key}`) podia cair exatamente em cima da chave de um provider (`ai:credential:{id}`). Um plugin chamado `ai` com a chave `credential:cred-1` sobrescrevia a credencial do provider. | `crates/auradesk-core/src/application/plugins.rs` (antes: `set_plugin_secret`) |
| P4 | **média** | Revogação incompleta: desabilitar ou remover um plugin apagava só as chaves `token` e `credentials`; qualquer outra credencial do plugin sobrevivia. | `crates/auradesk-core/src/application/plugins.rs` (antes: linhas 403-406 e 712-715) |
| P5 | **média** | Não existia introspecção do backend: nenhuma API dizia qual cofre estava em uso, nem se estava degradado. | `crates/auradesk/src/ipc/providers.rs`, `apps/web/src/pages/settings/` |
| P6 | **média** | Higiene de teste: `provider_registry.rs` usava o namespace **de produção** (`com.ragton.auradesk`) do cofre; foi ele que deixou os 120 arquivos de fallback. | `crates/auradesk-core/tests/provider_registry.rs:81,162,196` |
| P7 | **média** | O chat da Aura disparava a consulta ao RAGLight e **descartava o resultado**: a resposta vinha só do Hermes, que sem modelo configurado devolve a mensagem de ajuda offline. | `apps/web/src/features/aura-chat/AuraChatPanel.tsx:1121-1134` (antes) |
| P8 | **média** | A lista "Fontes" da busca sempre vinha vazia: o `_rrf` do raglight sobrescreve o documento semântico (que tem `source`) pelo ramo BM25 (construído sem metadata). | `raglight/vectorstore/vector_store.py:66-82` |
| P9 | **baixa** | `/ingest` não era honesto: respondia sucesso sem contar nada, então a UI mostrava "Concluído" com a collection vazia. | `crates/auradesk/src/raglight.rs`, `MANAGED_SERVER_PY` |
| P10 | **baixa** | `docs/UI_OVERHAUL_STATUS.md` afirmava "Push: nenhum" e que o Agent Engine não tinha sido alterado — as duas coisas são falsas. | `docs/UI_OVERHAUL_STATUS.md:5,222-224,239` |

---

## 3. Correções aplicadas

| problema | correção | arquivos |
|---|---|---|
| P1 | Backend do cofre do SO por padrão. O arquivo 0600 só é usado com `AURADESK_SECRET_STORE=file` **explícito**. Falha do keyring é erro reportado, nunca escrita silenciosa em disco. `status()` expõe backend e degradação. `AURADESK_SECRET_TOOL` aponta o binário fora do PATH. | `crates/auradesk-core/src/infrastructure/secret_store.rs` |
| P2 | A credencial vive no cofre sob a referência `raglight:api_key`. A linha do SQLite é esvaziada; um valor anterior é migrado na primeira leitura. `settings_get_all` e `settings_get` não devolvem mais valor de credencial ao web. | `crates/auradesk/src/raglight.rs`, `crates/auradesk/src/ipc/time.rs` |
| P3 | Segredos de plugin no namespace `plugin:`, com o separador escapado. O plugin precisa existir antes de guardar segredo. | `crates/auradesk-core/src/application/plugins.rs` |
| P4 | Registro `plugin_secrets` (migration **V021**): todas as chaves que o plugin possui são revogadas ao desabilitar ou remover. | `crates/auradesk-core/migrations/V021__plugin_secret_registry.sql`, `crates/auradesk-core/src/infrastructure/migrate.rs` |
| P5 | Badge no painel do RAGLight: "credencial no cofre do sistema" ou "armazenamento inseguro", com o motivo no tooltip. | `crates/auradesk/src/raglight.rs`, `apps/web/src/lib/ipc.ts`, `apps/web/src/lib/ipcBrowserAura.ts`, `apps/web/src/pages/settings/RaglightSection.tsx`, locales |
| P6 | Os testes usam store próprio, com backend de arquivo forçado e diretório temporário. | `crates/auradesk-core/tests/provider_registry.rs`, `provider_scenarios.rs`, `plugins_service.rs` |
| P7 | O resultado da consulta ao banco de arquivos é mantido e usado como resposta quando nenhum modelo atendeu o turno. | `apps/web/src/features/aura-chat/AuraChatPanel.tsx` |
| P8, P9 | O servidor gerenciado pergunta à collection do Chroma por trás dos acertos (metadata preservada) e o `/ingest` passa a contar o que realmente entrou, devolvendo erro quando nada entrou. | `crates/auradesk/src/raglight.rs` (`MANAGED_SERVER_PY`) |
| P10 | Cabeçalho, item 1 da seção 8 e a seção 9 do documento corrigidos. | `docs/UI_OVERHAUL_STATUS.md` |

---

## 4. Evidências dos testes

### 4.1 Suíte Rust

```
cargo test --workspace
```

**231 passed, 0 failed, 24 binários de teste, exit 0.** Totais por binário:

| binário | resultado |
|---|---|
| `auradesk` (lib) | 69 passed, 0 failed |
| `auradesk-core` (lib) | 35 passed, 0 failed |
| `auradesk-core` (secret_store, filtro) | 6 passed, 0 failed |
| `auradesk-core` (backup_secret_redaction) | 6 passed, 0 failed |
| `auradesk-core` (provider_registry) | 3 passed, 0 failed |
| `auradesk-core` (provider_scenarios) | 10 passed, 0 failed |
| `auradesk-core` (plugins_service) | 1 passed, 0 failed |
| `auradesk-core` (settings_key_contract) | 12 passed, 0 failed |
| `auradesk-core` (outros) | 16 + 4 + 3 passed, 0 failed |

Testes novos, com o que eles provam:

- `secret_store::keyring_is_the_default_backend` — o cofre do SO é o padrão.
- `secret_store::unknown_backend_is_rejected` — backend desconhecido é erro.
- `secret_store::file_backend_is_only_used_when_asked_for` — o arquivo é opt-in e o status diz que está degradado.
- `secret_store::missing_keyring_binary_is_reported_not_downgraded` — sem `secret-tool`, `set_secret` **falha**; não escreve em disco.
- `raglight::the_credential_leaves_the_settings_table` — a chave migra para o cofre e a linha do SQLite fica vazia.
- `raglight::the_credential_comes_from_the_credential_store` — a chave é lida do cofre.
- `plugins_service::test_plugin_lifecycle_...` — uma chave de plugin que colidiria com a de um provider **não** sobrescreve a credencial do provider.

### 4.2 Suíte web

```
pnpm typecheck   → tsc --noEmit, sem erro
pnpm test        → Test Files 54 passed (54), Tests 341 passed (341)
pnpm build       → ✓ built in 2.36s
```

### 4.3 Verificações de segurança e formatação

```
cargo fmt --all -- --check                    → sem diff
cargo run -p auradesk-core --bin check-strings → 0 violations
```

O `check-strings` exige que todo texto que chegue ao usuário venha de um
arquivo de locale. As novas mensagens de diagnóstico do cofre entraram no
`crates/auradesk-core/check-strings-allowlist.txt`, junto com as demais
exceções existentes.

### 4.4 Prova do cofre contra a máquina real

```
secret-tool store --label 'AuraDesk Secret (probe)' service com.ragton.auradesk key __auradesk_probe__
secret-tool lookup service com.ragton.auradesk key __auradesk_probe__   → probe-value
secret-tool clear  service com.ragton.auradesk key __auradesk_probe__    → exit 0
secret-tool lookup service com.ragton.auradesk key __auradesk_probe__   → exit 1 (ausente)
```

A entrada de teste foi removida, com autorização explícita do operador.

---

## 5. Estado do SecretStore

**Antes:** cofre do SO quando `secret-tool` existia, senão arquivo 0600, sem
aviso, sem erro e sem status. Na prática, nesta máquina, **sempre** arquivo.

**Depois:**

| situação | comportamento |
|---|---|
| `AURADESK_SECRET_STORE` ausente ou `keyring` | usa o cofre do SO. Se o `secret-tool` não estiver disponível, **erro** (`secret_store_keyring_unavailable`). Nada é gravado em disco. |
| `AURADESK_SECRET_STORE=file` | usa arquivo 0600, com aviso no `status()` (`degraded: true`) e o caminho no detalhe. Opt-in explícito. |
| `AURADESK_SECRET_STORE` com valor desconhecido | erro `secret_store_unknown_backend`. |
| `AURADESK_SECRET_TOOL=/caminho/secret-tool` | aponta o binário fora do `PATH`. |

Garantias verificadas no código:

- **Persistência:** o cofre do SO persiste entre reinícios; o arquivo 0600 também (diretório 0700, arquivo escrito via temporário + rename, para nunca ficar com permissão larga).
- **Isolamento:** providers usam `ai:credential:<uuid>`; plugins usam `plugin:<id>:<chave>` com o separador escapado; os dois conjuntos não se cruzam.
- **Nunca em log:** o `SecretStore` não tem `log`/`println!`; os erros carregam só o status de saída e a chave, nunca o valor. O `Debug` de `ProviderCandidate` e de `ResolvedProvider` carrega `secret`, mas nenhum caminho de log os imprime.
- **Nunca em SQLite/localStorage:** `ai_credentials.secret_ref` guarda só a referência. A credencial do RAGLight saiu da tabela `settings`. O browser mock ainda guarda `ai.api_key` no seu banco em memória (é mock, não produção).

### 5.1 O que falta para a produção usar o cofre do SO

O `secret-tool` está no nix store, mas não no `PATH` do app. Duas saídas:

1. **Sem tocar no Nix Flake** (o que a missão proíbe): exportar
   `AURADESK_SECRET_TOOL=/nix/store/8m7dc8jxfsw2b3drl98hh4nj6nda5nyl-libsecret-0.21.8.2/bin/secret-tool`
   no ambiente do app.
2. **Com uma linha no Flake** (precisa de autorização): incluir `libsecret`
   em `raglightRuntimeLibs` no `flake.nix`, para o binário entrar no `PATH`
   do pacote.

---

## 6. Pendências restantes

| # | pendência | por quê |
|---|---|---|
| R1 | **`ai.api_key` continua no SQLite.** A chave legada de provider é lida em `crates/auradesk/src/ai.rs:129`. Migrá-la para o cofre exige a entrada `ai:api_key`, que o operador **não autorizou** nesta execução (a autorização foi só para `raglight:api_key`). | precisa de autorização nominal |
| R2 | **120 arquivos de fallback em texto claro** em `~/.local/share/com.ragton.auradesk/secrets/`, deixados pelos testes que usavam o namespace de produção. Não foram apagados: apagá-los é ação destrutiva sem autorização. | precisa de autorização nominal |
| R3 | **`secret-tool` fora do `PATH` do app.** As duas saídas estão na seção 5.1. | opção 2 exige mudar o Flake |
| R4 | **`secret_hint` expõe 4 primeiros + 4 últimos caracteres** da credencial (`providers.rs:1012-1032`), e o preview de erro do provider (200-280 chars) vai para o frontend. Não é o valor inteiro, mas é material de credencial. | decisão de produto |
| R5 | **`ProviderCandidate` e `ResolvedProvider` derivam `Debug` e carregam `secret`.** Hoje o IPC zera o campo, mas um novo comando que os exponha vazaria a credencial. | endurecer o tipo |
| R6 | **`settings_get_all` devolve `ai.api_key` em claro** (a credencial legada ainda está na tabela). A lacuna do RAGLight foi fechada; a legada depende de R1. | depende de R1 |
| R7 | **Browser mock grava `ai.api_key` no `localStorage`** (`ipc.ts:704`). É o mock de navegador, não o app desktop, mas o texto da missão cita `localStorage` explicitamente. | depende de R1 |
| R8 | **Skeletons** ausentes no Dashboard, Kanban e Pomodoro; **widget de rotinas** sem distinguir "configurado" de "padrão do sistema"; **catálogo de skills** com o markdown embutido no frontend. Os três foram verificados no código: continuam abertos, do jeito que o documento descreve. | Fase 4 — implementar só com escopo definido |
| R9 | **Skeletons e demais itens do ADR-0016** permanecem como a auditoria de documentação registrou. A ADR-0016 não foi iniciada, conforme a missão. | fora do escopo |
| R10 | **Testes de integração reais no app** (Fase 3, 12 itens) não foram executados: exigem a sessão gráfica real e a regra do projeto manda usar o Bot Screen (`:20`), não a sessão do usuário. O que rodou foi a suíte automatizada. | pendente de janela para o Bot Screen |

---

## 7. Recomendação para integração da branch

1. **A branch da missão já está integrada.** `feature/ui-overhaul-multi-provider` foi mergeada na `main` em `fe99146` (PR #36). Não há "integração a fazer" — o trabalho está em `main` há mais de um mês.
2. **Esta execução é uma branch nova a partir da `main`** (`fix/raglight-context-sources`), com 6 commits de estabilização. Nada foi enviado ao remoto, conforme a missão.
3. **Ordem sugerida de merge:** P1/P2/P3/P4 (segurança) primeiro, P5 (visibilidade), P7/P8/P9 (RAG), P6 (higiene de teste). Cada commit é autocontido e passa na suíte.
4. **Antes de produção:** resolver R3 (opção 1 é imediata e não exige mudança de infra) e R1 (autorização de `ai:api_key`). Sem R1, ainda há uma credencial em texto puro no banco.
5. **O ADR-0016 não foi iniciado**, conforme pedido.
