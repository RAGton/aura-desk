# AE-03 — Provider Streaming & Resilience

**Status:** Implementado e validado (`cargo check --workspace`, `ae_03_streaming_resilience` + regressões)  
**Data:** 2026-12-16  
**Decisões:** `DEC-03`, `DEC-12`.

## Entregas
- `ModelStreamChunk`, `ModelStreamEvent` e `ModelErrorKind::Cancelled` em `crates/auradesk-core/src/domain/model_provider.rs`.
- Métodos `supports_streaming()` e `generate_streaming(...)` com fallback não-streaming padrão em `trait ModelProvider`.
- `ProviderHttpTransport::post_json_sse` (`provider_runtime.rs`) + implementação real em `ReqwestProviderTransport` (`crates/auradesk/src/ai.rs`) com leitura linha-a-linha via `BufReader` e cancelamento HTTP imediato via `CancellationHandle`.
- `stream_openai_chat_sse` com acumulação de deltas de texto/reasoning/tool_calls, retry seguro apenas antes do primeiro chunk emitido e redação de segredos via `SecretScanner::redact`.
- `AgentLoop::set_stream_sink` (`agent_runtime.rs`) conectado ao evento `auradesk://agent-stream` em `crates/auradesk/src/ipc/agents.rs`.
- Testes em `crates/auradesk-core/tests/ae_03_streaming_resilience.rs`.
