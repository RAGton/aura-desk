# ADR-0017 — Multi-Provider Runtime no Agent Engine

**Status:** Implementado (aguardando revisão e validação externa)  
**Data:** 2026-12-15

---

## 1. Problema Arquitetural

Embora o AuraDesk já possuísse `ProviderRegistry`, `SecretStore`, seleção de modelo/provider por sessão e `ReasoningEffort`, o comando IPC `agents_run_with_model` (`crates/auradesk/src/ipc/agents.rs`) instanciava `MiniMaxModelProvider` de forma fixa independentemente do provider configurado. Como consequência, OpenAI, OpenRouter, Ollama e servidores Custom OpenAI-compatible não eram roteados pelos adaptadores corretos no `AgentLoop`.

---

## 2. Decisão Arquitetural

Centralizar a resolução, validação e instanciação de adaptadores em `crates/auradesk-core/src/infrastructure/provider_runtime.rs`:

```mermaid
flowchart LR
  UI["AuraChatPanel / AuraModelSelector"] --> IPC["agents_run_with_model (IPC)"]
  IPC --> Resolver["ProviderRuntimeResolver"]
  Resolver --> Session["ChatService (sessão)"]
  Resolver --> Registry["ProviderRegistry (SQLite)"]
  Resolver --> Secrets["SecretStore (Keyring)"]
  Resolver --> Factory["build_provider_adapter()"]
  Factory --> MM["MiniMaxModelProvider"]
  Factory --> OAI["OpenAiModelProvider"]
  Factory --> OR["OpenRouterModelProvider"]
  Factory --> OL["OllamaModelProvider"]
  Factory --> CU["CustomOpenAiModelProvider"]
  MM & OAI & OR & OL & CU --> Loop["AgentLoop -> ModelProvider::generate"]
  Loop --> Transport["ProviderHttpTransport (ReqwestProviderTransport)"]
```

### Regras de Precedência e Segurança
1. **Precedência de provider:** `chat_sessions.provider` (quando configurado e diferente de `offline`/`agent_engine`) → `ProviderRegistry::active_provider_id()` → provider habilitado de menor `priority`.
2. **Precedência de modelo:** `model` explícito da chamada → `chat_sessions.model` → `provider.default_model` → `provider.models[0]`.
3. **Zero fallback silencioso:** se o provider selecionado exigir API Key e não houver credencial válida no `SecretStore`, retorna `ModelErrorKind::AuthFailed` explicitamente (jamais cai silenciosamente para outro provider).
4. **Compatibilidade retroativa:** o fallback legado (`ai.minimax.api_key` / `MINIMAX_API_KEY`) só entra em vigor quando `ProviderRegistry::list()` está completamente vazio.
5. **Segredos isolados:** `SecretStore` fornece credenciais apenas em memória no backend; nenhum segredo é retornado por IPC nem registrado em logs.

---

## 3. Contrato dos Adaptadores & Particularidades

| Provider (`kind`) | Endpoint | Autenticação | Tool Calls | Reasoning Effort | Limitações Explícitas |
|---|---|---|---|---|---|
| `minimax` | `POST {base}/chat/completions` (`https://api.minimax.io/v1`) | `Authorization: Bearer` (obrigatória) | Sim (`function`) | `reasoning_effort` (`low`/`medium`/`high`/`xhigh`/`max`) + `thinking` em `M3.1`; omite `temperature` em `M3/M3.1` | — |
| `openai` | `POST {base}/chat/completions` ou `POST {base}/responses` (`https://api.openai.com/v1`) | `Authorization: Bearer` (obrigatória) | Sim (`function` / `function_call`) | `reasoning_effort` (Chat Completions) / `reasoning.effort` (Responses) apenas em `o1`/`o3`/`o4`/`gpt-5`; `xhigh`/`max` mapeado para `high` | Execução síncrona no `AgentLoop` (`ModelProvider::generate`) |
| `openrouter` | `POST {base}/chat/completions` (`https://openrouter.ai/api/v1`) | `Authorization: Bearer` + `HTTP-Referer` + `X-Title` | Sim (`function`) | `reasoning: { effort }` apenas em modelos compatíveis (`o1`/`o3`/`o4`/`gpt-5`/`deepseek-r1`/`m3.1`/`thinking`/`claude-3.7`/`claude-4`) | — |
| `ollama` | `POST {base}/api/chat` (`http://127.0.0.1:11434`, normaliza `/v1` se presente) | Opcional (`Authorization` omitido se vazio) | Condicional a `supports_tools` (omite `tools` se `false`) | Não envia campos não suportados | Não simula suporte a tools quando `supports_tools=false` |
| `custom` | `POST {base}/chat/completions` (`base_url` obrigatório `http://` ou `https://`) | Opcional | Condicional a `supports_tools` | Não envia parâmetros proprietários | Compatibilidade limitada ao subconjunto OpenAI Chat Completions |

---

## 4. Estratégia de Testes

- Servidores HTTP locais controlados (`TcpListener` + `ReqwestProviderTransport`) em `crates/auradesk/tests/multi_provider_runtime.rs` validando URL, headers (`Authorization`, `HTTP-Referer`, `X-Title`), body JSON, `tool_calls`, `reasoning_effort`, parsing de resposta, mapeamento HTTP (`401`, `429`, `503`), URL inválida, provider desconhecido, ausência de fallback silencioso, precedência de sessão e execução completa no `AgentLoop`.
