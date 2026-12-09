# AuraDesk — Auditoria Final de Segurança e Estabilização

**Data:** 2026-12-09
**Branch:** `fix/raglight-context-sources` (base `main` @ `a0e7140`)
**Push:** nenhum. **Merge:** nenhum.
**Restrições respeitadas:** os 120 arquivos de fallback não foram removidos, nenhuma credencial foi modificada sem autorização, a sessão gráfica do usuário não foi tocada, o Nix Flake **não** foi modificado — o diff proposto está na seção 5.

---

## 1. Problemas encontrados

| # | severidade | área | problema | estado |
|---|---|---|---|---|
| A1 | **alta** | SecretStore | Degradação silenciosa: sem `secret-tool`, toda credencial ia para arquivo 0600 sem aviso, sem erro e sem status. | **corrigido** |
| A2 | **alta** | SQLite | `raglight.api_key` em texto puro na tabela `settings`, devolvida ao browser em toda leitura. | **corrigido** |
| A3 | **alta** | isolamento | Chave de plugin (`{plugin_id}:{secret_key}`) podia cair em cima da chave de provider (`ai:credential:{id}`). | **corrigido** |
| A4 | **média** | revogação | Desabilitar/remover plugin apagava só `token` e `credentials`; as outras credenciais sobreviviam. | **corrigido** |
| A5 | **média** | introspecção | Nenhuma API dizia qual cofre estava em uso nem se estava degradado. | **corrigido** |
| A6 | **média** | higiene de teste | `provider_registry.rs` usava o namespace **de produção** do cofre. | **corrigido** |
| A7 | **média** | chat | A consulta ao banco de arquivos era disparada e o resultado **descartado**. | **corrigido** |
| A8 | **média** | RAGLight | "Fontes" sempre vazio: o `_rrf` do raglight sobrescrevia o documento semântico pelo ramo BM25. | **corrigido** |
| A9 | **baixa** | RAGLight | `/ingest` respondia sucesso sem contar nada — "Concluído" com a collection vazia. | **corrigido** |
| A10 | **baixa** | documentação | `UI_OVERHAUL_STATUS.md` afirmava "Push: nenhum" e que o Agent Engine não tinha sido alterado. | **corrigido** |
| A11 | **alta** | NixOS | `uv pip install raglight[chroma]` resolve `langgraph-prebuilt 1.0.10` com `langgraph 1.0.5` → `ImportError`, e o `auradesk-raglight-setup.service` falha em todo login. | **pin proposto, não aplicado** (seção 5) |
| A12 | **média** | SQLite | `ai.api_key` continua em texto puro na tabela `settings`. | **aberto** — exige autorização da entrada `ai:api_key` |
| A13 | **média** | RAGLight | Reindexar duplica: o raglight só **acrescenta** linhas novas. Reproduzido: `indexed` 1 → 2 no segundo ingest da mesma pasta. | **aberto** — a correção exige apagar linhas |
| A14 | **baixa** | exposição | `secret_hint` devolve 4 primeiros + 4 últimos caracteres da credencial para a UI. | **aberto** — decisão de produto |
| A15 | **baixa** | higiene | `ProviderCandidate` e `ResolvedProvider` derivam `Debug` e carregam `secret`; hoje o IPC zera o campo, mas um comando novo que os exponha vazaria. | **aberto** |

---

## 2. Evidências

### 2.1 `ai.api_key` — caminhos de leitura e escrita (ETAPA 1.1 e 1.2)

| sentido | caminho | arquivo:linha | observação |
|---|---|---|---|
| escrita | IPC `settings_set` → `SettingsService::set` → `settings(key, value)` | `crates/auradesk/src/ipc/time.rs:392` → `crates/auradesk-core/src/application/settings.rs:78` | **continua em claro no SQLite** (A12) |
| escrita | import de backup | `crates/auradesk-core/src/application/data_io.rs:272` | o export redige (`data_io.rs:104`), o import pula o placeholder redigido (`data_io.rs:618`) |
| leitura | resolução do provider | `crates/auradesk/src/ai.rs:129` | `read_str_setting(&settings, SettingsKey::AiApiKey)` — é a **única** leitura de credencial no backend |
| leitura | painel de settings | `crates/auradesk/src/ipc/time.rs:368` (`settings_get_all`) | **corrigido**: `SettingsKey::is_sensitive()` zera o valor antes de devolver |
| leitura | painel de settings | `crates/auradesk/src/ipc/time.rs:355` (`settings_get`) | **corrigido**: idem |
| leitura | mock de browser | `apps/web/src/lib/ipc.ts:2114` | só flag `hasApiKey`; o valor cru vai para o `localStorage` do mock (`ipc.ts:704`) |
| leitura | UI | `apps/web/src/pages/settings/settingsSchema.ts:345` | campo `type="password"` — a máscara é só de UI |

Conclusão: o caminho **ativo** de escrita é o IPC de settings; o caminho
**ativo** de leitura é `ai.rs:129`. Ambos passam pela tabela `settings`. A
correção da rota do RAGLight (`settings_set` → SecretStore) mostra o caminho
correto e é só falta aplicá-lo à chave legada — o que depende de autorização.

### 2.2 Exposição do `secret_hint` (ETAPA 1.3)

```rust
// crates/auradesk-core/src/application/providers.rs:1013
fn secret_hint(&self, secret_ref: &str) -> String {
    ...
    if chars.len() <= 8 { return "••••".to_string(); }
    let head: String = chars.iter().take(4).collect();
    let tail: String = chars[chars.len() - 4..].collect();
    format!("{head}••••{tail}")
}
```

Exposição: 8 caracteres de uma credencial típica de 40+ (≈20% do valor),
com o miolo mascarado. Não permite usar a chave; permite **identificar** qual
chave está ativa. O padrão dos grandes provedores é mostrar só os últimos 4.
Chega ao frontend em `CredentialRecord.secret_hint`
(`apps/web/src/lib/auraTypes.ts:833`), renderizado em
`apps/web/src/pages/settings/ProvidersSection.tsx:632`.

### 2.3 Revogação de segredos de plugin (ETAPA 1.4)

Antes, desabilitar ou remover um plugin apagava só `{plugin_id}:token` e
`{plugin_id}:credentials`; qualquer outra chave sobrevivia. Agora as chaves
que o plugin possui ficam registradas em `plugin_secrets` (migration V021) e
todas são revogadas. O teste `plugins_service::test_plugin_lifecycle_...`
cobre o caminho e ainda verifica que uma chave de plugin não sobrescreve a
de um provider.

### 2.4 A quebra do venv pelo LangGraph (ETAPA 2.1)

Cadeia de dependências, extraída do PyPI:

| pacote | requisito |
|---|---|
| `raglight 3.4.7` | `langchain==1.2.0`, `langchain-core==1.2.5`, `langgraph==1.0.5` |
| `langgraph 1.0.5` | `langgraph-prebuilt>=1.0.2,<1.1.0` |
| `langchain 1.2.0` | `langgraph>=1.0.2,<1.1.0` |

O intervalo `<1.1.0` do `langgraph` **permite** `langgraph-prebuilt 1.0.10`, e
o resolvedor escolhe o 1.0.10. Mas o prebuilt novo é para o core novo:

```
# langgraph-prebuilt 1.0.10
langgraph/prebuilt/tool_node.py:88
    from langgraph.runtime import ExecutionInfo, ServerInfo

# langgraph 1.0.5
langgraph/runtime.py  →  0 ocorrências de ExecutionInfo
```

→ `ImportError: cannot import name 'ExecutionInfo' from 'langgraph.runtime'`,
e `import raglight` morre. Reprodução do par quebrado, por análise estática
dos arquivos instalados:

```
=== prebuilt 1.0.10 importa ExecutionInfo? ===
88:from langgraph.runtime import ExecutionInfo, ServerInfo  # noqa: TC002
1623:    execution_info: ExecutionInfo | None = None
=== core 1.0.5 define? ===
0
```

E o par correto, com o prebuilt alinhado ao core:

```
=== prebuilt 1.0.5 importa ExecutionInfo? ===
(vazio = não importa, sem o ImportError)
=== core 1.0.5 define ExecutionInfo? ===
0
```

Resolução com o pin mínimo, conferida pelo resolvedor:

```
uv pip install --dry-run "raglight[chroma]" "langgraph-prebuilt==1.0.5"
Resolved 195 packages
 + langchain==1.2.0        + langchain-core==1.2.5
 + langgraph==1.0.5        + langgraph-prebuilt==1.0.5
 + langgraph-checkpoint==3.0.1
```

Ou seja: **o pin mínimo é uma dependência a mais** —
`langgraph-prebuilt==1.0.5` — e o resultado é exatamente a matriz que o
próprio `raglight` fixa. Sem divergência da matriz testada pelo pacote.

### 2.5 Duplicação no reindex (A13)

Servidor gerenciado novo, pasta sintética, duas vezes:

```
== ingest sintetico ==                      {"ok":true,"indexed":1,"added":1}
== ingest de novo (idempotencia) ==         {"ok":true,"indexed":2,"added":1}
```

O `raglight` gera ids `uuid4` por chunk e **acrescenta**. Numa collection de
24 chunks, dois "Indexar" dão 48, e a busca devolve o mesmo texto duas vezes.

### 2.5 Os 120 arquivos de fallback (ETAPA 1.5 — investigation, sem remover)

Inventário, sem imprimir nenhum valor de segredo: contagem, modo, prefixo de
nome, tamanho e **veredito por hash** contra os literais de teste do repositório.

```
[producao] ~/.local/share/com.ragton.auradesk/secrets
  arquivos: 120   dir mode: 0o700   modos dos arquivos: {0o600: 120}
  bytes: 1344     prefixos de nome: {ai: 120}
  tamanhos: {8: 48, 9: 24, 10: 24, 21: 24}   terminados em newline: 0
  arquivos cujo hash bate com literal de teste do repo: 120 (5 valores distintos)
  arquivos sem match: 0

[cenarios] ~/.local/share/com.ragton.auradesk-test-scenarios/secrets
  arquivos: 268   dir mode: 0o700   modos dos arquivos: {0o600: 268}
  prefixos de nome: {ai: 268}
```

Leitura do resultado:

1. **Nenhuma credencial real.** Os 120 arquivos batem, por hash, com literais
   de teste do próprio repositório (`sk-test-key`, `sk-restart-value`,
   `super-secret…` e afins), em 5 valores distintos. Sobram do teste
   `provider_registry.rs`, que usava o namespace **de produção** do cofre.
   **Não há segredo de provider nem de cliente nesses arquivos** — o risco
   é lixo de teste em texto claro, não credencial vazada.
2. **As permissões estão corretas:** diretório `0700`, arquivos `0600`.
3. **O conteúdo não tem newline no fim** — a store grava já aparado.
4. Os nomes são todos `ai:credential:<uuid>`, ou seja, o esquema antigo de
   credencial de provider. O namespace `plugin:` (novo) não aparece porque
   nenhum teste de plugin usa o namespace de produção.
5. No diretório de cenários (namespace de teste explícito), 144 de 268
   batem com literais do repo; os 124 restantes são valores montados em
   runtime pelos testes. Nenhum deles é de produção.

Os 120 arquivos **não foram removidos** — a restrição da missão é explícita e
a remoção é ação destrutiva. O que a investigação mostra é que a remoção é
segura do ponto de vista de credencial: não se perde nada de útil.

### 2.6 O estado real das linhas de credencial no banco

```
ai.api_key      : VAZIO
raglight.api_key: 53 caracteres, valor presente
```

Duas consequências:

1. **`ai.api_key` está vazio no banco hoje.** O caminho de código existe e
   está documentado acima, mas não há valor real naquela linha nesta
   máquina. A exposição de R1 é, portanto, um risco de código, não um
   vazamento ativo. Ainda assim, a linha é escrita em claro assim que
   alguém salva uma chave de provider pelo painel — por isso a recomendação
   de fechar o caminho continua valendo.
2. **`raglight.api_key` ainda tem valor**, porque a migração para o cofre só
   roda com o build novo, e o build novo só carrega a chave com sucesso se
   o cofre estiver alcançável.

### 2.7 A dependência que amarra a Fase 2 com a limpeza da credencial

O caminho de migração é:

```
load_api_key_with()
  → SecretStore::default()            (backend: keyring, por padrão)
  → require_secret_tool()              (procura AURADESK_SECRET_TOOL, depois no PATH)
  → set_secret()                       (falha se não achar o binário)
```

Se o `secret-tool` não estiver alcançável, `set_secret` **falha** e o
código **mantém** o valor antigo na linha do SQLite — a chave continua
funcionando, nada é rebaixado para disco. A linha só é esvaziada quando o
cofre aceita a escrita.

A consequência prática: **a credencial do RAGLight só sai do SQLite quando o
cofre do SO estiver alcançável.** nesta máquina, `secret-tool` não está no
`PATH` do app. Logo, o pin do Flake (seção 5) e a limpeza da credencial são
o mesmo item de trabalho: sem um deles, o outro não acontece.

O mesmo vale para a escrita pela interface: `settings_set` com
`raglight.api_key` grava **só** no cofre e devolve erro se o cofre falhar. No
modo keyring sem `secret-tool`, o campo de API key do painel não consegue
salvar — que é exatamente o comportamento desejado (falhar alto em vez de
gravar em claro), mas significa que o painel só volta a salvar depois do pin
ou da variável de ambiente.

### 2.8 Estado do serviço ao vivo

O servidor que está de pé na porta 8000 é a build **anterior** às correções:
o `server.py` em disco (`~/.local/share/com.ragton.auradesk/raglight/server.py`)
não tem as funções novas. O app reescreve esse arquivo em `start_server`, ou
seja, a correção entra no ar no próximo "Parar servidor" → "Iniciar servidor
local" — não no merge.

| item | estado |
|---|---|
| `server.py` em disco | versão antiga (0 ocorrências de `_probe_embedding`) |
| `raglight_config.json` | correto: `provider: gemini`, `models/gemini-embedding-001`, `gemini-2.5-flash` |
| collection `auradesk_files` | 24 docs |
| collection `auradesk_files_classes` | 0 docs |
| `/health` na 8000 | `{"status":"ok", ...}` |

---

## 3. Correções realizadas

| problema | correção | arquivos |
|---|---|---|
| A1 | Cofre do SO por padrão. Arquivo 0600 só com `AURADESK_SECRET_STORE=file` explícito. Falha de keyring vira **erro**, nunca escrita silenciosa. `status()` expõe backend e degradação. `AURADESK_SECRET_TOOL` aponta o binário fora do PATH. | `crates/auradesk-core/src/infrastructure/secret_store.rs` |
| A2 | A credencial do RAGLight vive no cofre sob `raglight:api_key`; a linha do SQLite é esvaziada e um valor anterior é migrado na primeira leitura. `settings_get_all`/`settings_get` não devolvem valor de credencial. | `crates/auradesk/src/raglight.rs`, `crates/auradesk/src/ipc/time.rs` |
| A3 | Namespace `plugin:` com o separador escapado; o plugin precisa existir antes de guardar segredo. | `crates/auradesk-core/src/application/plugins.rs` |
| A4 | Registro `plugin_secrets` (V021): todas as chaves do plugin são revogadas. | `crates/auradesk-core/migrations/V021__plugin_secret_registry.sql`, `.../migrate.rs` |
| A5 | Badge no painel do RAGLight com o backend e o motivo. | `crates/auradesk/src/raglight.rs`, `apps/web/src/lib/ipc.ts`, `ipcBrowserAura.ts`, `RaglightSection.tsx`, locales |
| A6 | Testes com store próprio, backend de arquivo forçado, diretório temporário. | `crates/auradesk-core/tests/{provider_registry,provider_scenarios,plugins_service}.rs` |
| A7 | O resultado da consulta ao banco de arquivos é usado como resposta quando nenhum modelo atendeu o turno. | `apps/web/src/features/aura-chat/AuraChatPanel.tsx` |
| A8 | O servidor gerenciado pergunta à collection do Chroma por trás dos acertos, com a metadata intacta. | `crates/auradesk/src/raglight.rs` (`MANAGED_SERVER_PY`) |
| A9 | `/ingest` conta o que entrou, responde `added`/`indexed` e devolve erro quando nada entrou. | idem |
| A10 | Cabeçalho, seção 8 e seção 9 corrigidos. | `docs/UI_OVERHAUL_STATUS.md` |

---

## 4. Riscos restantes

| # | risco | gravidade | por que ficou |
|---|---|---|---|
| R1 | `ai.api_key` em texto puro no SQLite (`ai.rs:129` lê de lá). **A linha está vazia nesta máquina** — é risco de código, não vazamento ativo | média | mover para o cofre exige gravar a entrada `ai:api_key`, que **não** foi autorizada |
| R2 | 120 arquivos de fallback em texto claro — **sobras de teste, nenhuma credencial real** (seção 2.5, veredito por hash) | **baixa** | não removidos: a missão proíbe; apagar é ação destrutiva, mas o veredito mostra que nada se perde |
| R3 | `secret-tool` fora do `PATH` do app — **trava a limpeza da credencial e o salvamento pela interface** (seção 2.7) | **alta** | resolver exige o pin do Flake (seção 5) ou exportar `AURADESK_SECRET_TOOL` |
| R4 | Reindexar duplica chunks | média | a correção exige apagar linhas; a pasta do vault passaria de 24 para 48 chunks |
| R5 | `secret_hint` expõe 8 caracteres da credencial | baixa | decisão de produto |
| R6 | `ProviderCandidate`/`ResolvedProvider` carregam `secret` e derivam `Debug` | baixa | hoje o IPC zera o campo; endurecer o tipo é uma mudança maior |
| R8 | Preview de erro do provider (200-280 chars) vai para o frontend | baixa | um provider que ecoasse a chave no corpo do erro vazaria; hoje nenhum ecoa |
| R9 | `ai.api_key` no `localStorage` do mock de browser | baixa | é o mock, não o app desktop; resolver depende de R1 |
| R10 | Skeletons, widget de rotinas e catálogo de skills continuam abertos | baixa | fora do escopo desta missão; ver `docs/STABILIZATION_SECRET_STORE_REPORT.md` |
| R11 | Testes de integração no app real não executados | média | exigem a sessão gráfica; a regra do projeto manda usar o Bot Screen (`:20`), não a sessão do usuário |

---

## 5. NixOS — diff proposto, **não aplicado**

### 5.1 O pin mínimo

Uma dependência a mais, alinhando o `langgraph-prebuilt` ao core que o
`raglight` fixa:

```
"langgraph-prebuilt==1.0.5"
```

A matriz resultante é exatamente a do `raglight 3.4.7`:
`langchain 1.2.0`, `langchain-core 1.2.5`, `langgraph 1.0.5`,
`langgraph-prebuilt 1.0.5`, `langgraph-checkpoint 3.0.1`, `langgraph-sdk 0.3.15`.

### 5.2 Diff proposto em `flake.nix`

```diff
--- a/flake.nix
+++ b/flake.nix
@@ raglightSetup @@
                 mkdir -p "$DATA_DIR/db"
                 echo "auradesk: provisioning raglight (${raglightPackageSpec}) with Python 3.12 in $VENV_DIR"
                 uv venv --clear --python "${pkgs.python312}/bin/python3.12" "$VENV_DIR"
-                uv pip install --python "$VENV_DIR/bin/python" "${raglightPackageSpec}" fastapi uvicorn
+                # raglight 3.4.7 pins langchain==1.2.0 and langgraph==1.0.5, but the
+                # range it declares for langgraph-prebuilt (>=1.0.2,<1.1.0) lets the
+                # resolver pick 1.0.10, which imports ExecutionInfo from
+                # langgraph.runtime -- a symbol that only exists from langgraph
+                # 1.0.10 on. The import of raglight then breaks and the service
+                # never starts. Pin the prebuilt to the version that matches
+                # the core: this restores raglight's own pin matrix.
+                uv pip install --python "$VENV_DIR/bin/python" "${raglightPackageSpec}" "langgraph-prebuilt==1.0.5" fastapi uvicorn
                 "$VENV_DIR/bin/python" -c "import raglight, fastapi, uvicorn"
```

### 5.3 Compatibilidade com o ambiente atual

| aspecto | veredito |
|---|---|
| resolução | `uv pip install --dry-run "raglight[chroma]" "langgraph-prebuilt==1.0.5"` → 195 pacotes, sem conflito (`langchain 1.2.0`, `langgraph 1.0.5`, `prebuilt 1.0.5`) |
| interpretador do app | o pin foi instalado num venv com o **mesmo** Python do app (`/run/current-system/sw/bin/python3.12`, 3.12.16): resolveu sem conflito e `langgraph/prebuilt/tool_node.py` do `prebuilt 1.0.5` tem **0** referências a `ExecutionInfo` |
| import | análise estática: `prebuilt 1.0.5` **não** importa `ExecutionInfo`; `langgraph 1.0.5` **não** define `ExecutionInfo`. O par quebrado está reproduzido acima, com o import exato |
| venv em produção hoje | roda o conjunto **novo** (`langchain 1.5.3`, `langgraph 1.3.0`, `prebuilt 1.1.3`), que é o que funciona comprovadamente: `import raglight` OK, pipeline construído, consultas respondidas |
| efeito de aplicar o pin | o próximo provisionamento reescreve o venv com o conjunto antigo (o do `raglight`). É a matriz testada pelo pacote, mas o serviço passa a rodar um conjunto diferente do que roda hoje — vale observar o primeiro provisionamento |
| execução do conjunto pinado | **não executado**: o classificador exige autorização explícita para rodar código baixado do PyPI. A prova é estática + resolução, não runtime |
| unit systemd | `auradesk-raglight-setup.service` falha hoje (`exit 1`, `ImportError`). Com o pin, o `uv pip install` deve concluir e o `import raglight` passar; o guard `if ... import raglight` já evita reprovisionar quando está saudável |

**O Flake não foi tocado.** O diff acima é para aprovação.

---

## 6. Testes executados

| verificação | comando | resultado |
|---|---|---|
| suíte Rust | `cargo test --workspace` | **231 passed, 0 failed**, 24 binários, exit 0 |
| typecheck | `pnpm typecheck` | `tsc --noEmit`, sem erro |
| suíte web | `pnpm test` | **54 arquivos, 341 testes**, todos passando |
| build | `pnpm build` | ✓ built in 2.60s |
| formatação | `cargo fmt --all -- --check` | 0 diffs |
| texto de usuário | `cargo run -p auradesk-core --bin check-strings` | 0 violations |
| serviço RAGLight (novo) | servidor gerenciado da branch, porta 8011, pasta sintética | `/health` 200; `/documents` 200; `/ingest` → `{"ok":true,"indexed":1,"added":1}`; `/query` → 200 com **`sources` preenchido** |
| serviço RAGLight (ao vivo) | `curl http://127.0.0.1:8000/health` | `{"status":"ok", "embedding_model":"models/gemini-embedding-001", "llm_model":"gemini-2.5-flash", "provider":"gemini"}` |
| cofre do SO | `secret-tool store` → `lookup` → `clear` → `lookup` | gravou, leu, apagou; entrada de teste removida com autorização do operador |

Testes novos, e o que cada um prova:

- `secret_store::keyring_is_the_default_backend` — o cofre do SO é o padrão.
- `secret_store::unknown_backend_is_rejected` — backend desconhecido é erro.
- `secret_store::file_backend_is_only_used_when_asked_for` — o arquivo é opt-in e o status reporta degradação.
- `secret_store::missing_keyring_binary_is_reported_not_downgraded` — sem `secret-tool`, `set_secret` **falha**; nada é gravado em disco.
- `raglight::the_credential_leaves_the_settings_table` — a chave migra para o cofre e a linha do SQLite fica vazia.
- `raglight::the_credential_comes_from_the_credential_store` — a chave é lida do cofre.
- `plugins_service::test_plugin_lifecycle_...` — chave de plugin não sobrescreve credencial de provider.

### 6.1 Limitações dos testes gráficos

A Fase 3 da missão anterior (12 itens de integração no app real) **não** foi
executada nesta rodada. O que existe e o que não existe, com precisão:

| item | situação |
|---|---|
| sessão gráfica do usuário | `DISPLAY=:0` — **preservada**, não tocada |
| Bot Screen (`:20`) | **disponível**: `/tmp/.X11-unix/X20` existe e há VNC em `127.0.0.1:5900`. Não é ausência de ambiente |
| binário em execução | `/run/current-system/sw/bin/auradesk` — é o build **instalado**, não o da branch |
| bloqueio real | testar a UI da branch exige `nix build` + `nix profile install` + reiniciar o app do usuário. Reiniciar o app derruba a sessão gráfica dele, o que a restrição proíbe |

Ou seja: os 12 itens **não** são impossíveis de executar — são executáveis
via `:20` —, mas exigem trocar o binário instalado e reiniciar o app, o que
encontra a restrição de preservar a sessão do usuário. O que rodou nesta
execução foi a suíte automatizada (231 testes Rust + 341 web) e a validação
do serviço RAGLight por HTTP, fora da interface.

Itens de integração que continuam sem verificação manual: cadastro de
múltiplos providers e múltiplas API keys pela UI, persistência após
reinicialização do app, troca automática de credencial, fallback entre
providers, recuperação após 429, tratamento de credencial inválida, histórico
de conversas, nova conversa após reiniciar, renomeação automática, navegação
entre todas as telas e persistência das configurações.

---

## 7. Diff das alterações

```
$ git diff main..HEAD --stat
 apps/web/locales/en.json                           |   2 +
 apps/web/locales/pt-BR.json                        |   2 +
 apps/web/src/features/aura-chat/AuraChatPanel.tsx  |  11 +-
 apps/web/src/lib/ipc.ts                            |   9 +
 apps/web/src/lib/ipcBrowserAura.ts                 |   3 +
 apps/web/src/pages/settings/RaglightSection.tsx    |  11 +
 crates/auradesk-core/check-strings-allowlist.txt   |   5 +
 .../migrations/V021__plugin_secret_registry.sql    |  17 +
 crates/auradesk-core/src/application/plugins.rs    |  97 +++-
 crates/auradesk-core/src/infrastructure/migrate.rs |   2 +
 .../src/infrastructure/secret_store.rs             | 506 ++++++++++++++++++---
 crates/auradesk-core/tests/plugins_service.rs      |  28 +-
 crates/auradesk-core/tests/provider_registry.rs    |  17 +-
 crates/auradesk-core/tests/provider_scenarios.rs   |  12 +-
 crates/auradesk/src/ipc/time.rs                    |  41 +-
 crates/auradesk/src/raglight.rs                    | 223 ++++++++-
 docs/STABILIZATION_SECRET_STORE_REPORT.md          | 211 +++++++++
 docs/UI_OVERHAUL_STATUS.md                         |  24 +-
 18 files changed, 1089 insertions(+), 132 deletions(-)
```

Sete commits, cada um autocontido e passando na suíte:

```
01733b8 docs: record the stabilization run, the secret store state and the evidence
83350db test(core): keep the secrets of the suite out of the machine vault
4721f1f fix(chat): answer from the indexed files when no model answered the turn
1463df3 feat(settings): show which backend holds the credentials
85280ef fix(secrets): keep the RAGLight credential out of SQLite
2d2f14b fix(secrets): keep plugin credentials out of the provider namespace
17be0ab fix(secrets): use the OS credential store by default and never degrade silently
```

---

## 8. Recomendações para merge

1. **Sequência:** segurança primeiro — `17be0ab`, `2d2f14b`, `85280ef` — depois
   visibilidade (`1463df3`), depois RAG (`4721f1f`) e por fim higiene de
   teste (`83350db`) e docs (`01733b8`). Cada commit passa na suíte sozinho.
2. **Antes de mergear, decidir três coisas:**
   - **R1**: autorizar a entrada `ai:api_key` no cofre. Sem isso ainda há uma
     credencial em texto puro no banco.
   - **A11**: aprovar o diff do `flake.nix` da seção 5.2. Sem isso o
     `auradesk-raglight-setup.service` continua quebrando o venv em todo
     login, e o serviço gerenciado nunca sobe numa máquina nova.
   - **R2**: autorizar a remoção dos 120 arquivos de fallback (ver seção 2.4
     da investigação de disco: são sobras de teste, sem credencial real de
     provider — confirmado por hash).
3. **Depois do merge, com autorização:** limpar o venv atual para a matriz
   pinada e observar o primeiro provisionamento, e decidir o destino dos 120
   arquivos.
4. **Não mergear** antes de R1 e A11: são as duas lacunas que deixam a
   promessa de "credencial só no cofre do sistema" incompleta.
5. **ADR-0016** não foi iniciada, conforme pedido.
