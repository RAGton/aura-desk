# ADR-0018 — Model Discovery & Capabilities Catalog

**Status:** Implementado (aguardando revisão)  
**Data:** 2026-12-15

---

## 1. Contexto & Decisão

Complementando a ADR-0017 (Multi-Provider Runtime), a ADR-0018 adiciona descoberta automática de modelos via comando IPC `provider_list_models` e um catálogo tipado de capacidades com estado tri-state (`Option<bool>` / `boolean | null`) para distinguir explicitamente suporte confirmado de capacidade desconhecida.

---

## 2. Endpoints & Contratos por Provider

| Provider (`kind`) | Endpoint | Autenticação (`SecretStore`) | Capacidades Extraídas | Comportamento Fallback |
|---|---|---|---|---|
| `openai` | `GET {base}/models` (`https://api.openai.com/v1/models`) | `Authorization: Bearer` (obrigatória) | `None` (`Unknown`) — nunca inferidas apenas pelo nome | Erro explícito (`AuthFailed`, `RateLimited`, `MalformedResponse`) |
| `openrouter` | `GET {base}/models` (`https://openrouter.ai/api/v1/models`) | `Authorization: Bearer` (opcional) + `HTTP-Referer` + `X-Title` | `context_length`, `supported_parameters` (`tools`, `reasoning`), `architecture.input_modalities` (`image`) com `CapabilitiesSource::ProviderApi` e `CapabilitiesConfidence::High` | Erro explícito |
| `ollama` | `GET {base}/api/tags` (`http://127.0.0.1:11434/api/tags`, normaliza `/v1`) | Opcional | `supports_streaming: Some(true)`; demais `None` (`Unknown`) | Erro explícito |
| `minimax` | `GET {base}/models` (`https://api.minimax.io/v1/models`) | `Authorization: Bearer` (obrigatória) | `ProviderApi` quando HTTP 200 | Se HTTP `404`/`405`, retorna `manual_only: true` preservando modelos configurados manualmente |
| `custom` | `GET {base}/models` (`base_url` obrigatório) | Opcional | `None` (`Unknown`) | Erro explícito |

---

## 3. Catálogo Tipado (`DiscoveredModel`)

Campos implementados em `crates/auradesk-core/src/infrastructure/model_discovery.rs` e `apps/web/src/lib/auraTypes.ts`:
- `provider_id`, `model_id`, `display_name`
- `supports_tools: Option<bool>`, `supports_reasoning: Option<bool>`, `supports_vision: Option<bool>`, `supports_streaming: Option<bool>`, `context_window: Option<u64>`
- `capabilities_source`: `provider_api | official_metadata | verified_test | unknown`
- `capabilities_confidence`: `high | medium | low | unknown`

### Preservação de Modelos Manuais & Segurança
- `provider_list_models` mescla modelos descobertos com os `provider.models` manuais existentes (nunca apaga modelos manuais).
- Credenciais são lidas exclusivamente no backend via `SecretStore` e nunca trafegam ao frontend.
- `AuraModelSelector` exibe aviso explícito (`aura-model-selector-missing-notice`) caso o modelo selecionado deixe de constar no catálogo do provider.

---

## 4. Limitações

- OpenAI `/v1/models` e Ollama `/api/tags` não retornam flags estruturadas de `tools`/`reasoning`/`vision`; esses campos permanecem `null` (`unknown`) até que metadados oficiais ou testes verificados sejam registrados.
- Paginação por cursor não é necessária para `/v1/models` e `/api/tags` (retornam lista completa em `data`/`models`).
