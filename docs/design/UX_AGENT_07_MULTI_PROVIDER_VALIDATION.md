# UX-AGENT-07 — Validação do Multi-Provider Runtime (ADR-0017)

**Data:** 2026-12-15  
**Escopo:** Implementação e validação do roteamento multi-provider real no Agent Engine (`MiniMax`, `OpenAI`, `OpenRouter`, `Ollama`, `Custom OpenAI-compatible`) com servidores HTTP locais controlados.

---

## 1. Arquivos Criados / Modificados

- [crates/auradesk-core/src/infrastructure/provider_runtime.rs](file:///home/ragton/Projetos/auradesk/crates/auradesk-core/src/infrastructure/provider_runtime.rs) (novo): `ProviderHttpTransport`, `ProviderRuntimeResolver`, `build_provider_adapter`, `OpenAiModelProvider` (Chat Completions + Responses), `OpenRouterModelProvider`, `OllamaModelProvider`, `CustomOpenAiModelProvider` e bridge para `MiniMaxModelProvider`.
- [crates/auradesk-core/src/infrastructure/mod.rs](file:///home/ragton/Projetos/auradesk/crates/auradesk-core/src/infrastructure/mod.rs): export de `provider_runtime`.
- [crates/auradesk/src/ai.rs](file:///home/ragton/Projetos/auradesk/crates/auradesk/src/ai.rs): `ReqwestProviderTransport` (timeout 60s, mapeamento de `Timeout`/`Unavailable`/`MalformedResponse`, sem logar segredos).
- [crates/auradesk/src/ipc/agents.rs](file:///home/ragton/Projetos/auradesk/crates/auradesk/src/ipc/agents.rs): `agents_run_with_model` migrado do acoplamento fixo a `MiniMaxModelProvider` para `ProviderRuntimeResolver::resolve`.
- [crates/auradesk/tests/multi_provider_runtime.rs](file:///home/ragton/Projetos/auradesk/crates/auradesk/tests/multi_provider_runtime.rs) (novo): testes de integração com servidores HTTP locais reais (`TcpListener` + `ReqwestProviderTransport`).
- [docs/architecture/ADR-0017-MULTI-PROVIDER-RUNTIME.md](file:///home/ragton/Projetos/auradesk/docs/architecture/ADR-0017-MULTI-PROVIDER-RUNTIME.md) (novo): ADR completo.

---

## 2. Resultados dos Testes

| Suíte | Resultado Real |
|---|---|
| `cargo check --workspace` | **Aprovado** (`0` erros, `0` warnings) |
| `cargo test --package auradesk-core --lib` | **31 passed, 0 failed** |
| `cargo test --package auradesk --lib ai::tests` | **7 passed, 0 failed** |
| `cargo test --package auradesk --test multi_provider_runtime` | **4 passed, 0 failed** (servidores HTTP locais controlados validando URL, headers, auth, body, `tool_calls`, `reasoning_effort`/`reasoning.effort`, erros 401/429/503, URL inválida, provider desconhecido, ausência de fallback silencioso, precedência de sessão e `AgentLoop`) |
| `cargo test --package auradesk --test reasoning_effort_integration` | **1 passed, 0 failed** |
| `cargo test --package auradesk --test nexora_operational_integration` | **4 passed, 0 failed** |
| `cargo test --package auradesk --test nexora_session_authorization` | **4 passed, 0 failed** |
| Frontend (`tsc --noEmit`, `lint`, `vitest run`, `vite build`) | **62 arquivos, 385 testes aprovados**, `vite build` em `5.42s` |
| Nix Build (`nix build path:/tmp/auradesk-ux04-src#auradesk -o /tmp/auradesk-adr0017-result`) | **Aprovado** (`exit 0`, `2m51s`) |

---

## 3. Limitações & Itens Não Executados

- **Chamadas contra APIs externas pagas (OpenAI / OpenRouter / MiniMax) e Ollama local real:** não executadas automaticamente por ausência de chaves externas ou daemon Ollama ativo neste ambiente; toda a serialização HTTP, headers, autenticação, erros e `AgentLoop` foram validados contra servidores HTTP locais reais (`TcpListener` + `ReqwestProviderTransport`).
- **Git:** nenhum commit, push ou deploy realizados.
