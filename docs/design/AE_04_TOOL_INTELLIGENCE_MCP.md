# AE-04 — Tool Intelligence, Profiles, Truncation & MCP Outbound

**Status:** Implementado e validado (`cargo check --workspace`, `ae_04_tool_intelligence` + regressões)  
**Data:** 2026-12-16  
**Decisões:** `DEC-04`, `DEC-11`, `DEC-13`, `DEC-14`.

## Entregas
- `ToolProfileKind`, `ToolProfile`, `ResolvedCapabilities` (`domain/capability_registry.rs`) e `CapabilityVisibilityResolver` (`application/capability_registry.rs`), mantendo visibilidade estritamente separada de autorização em runtime (`ToolRuntimeService::authorize`).
- `TruncationStrategy`, `TruncationMetadata`, `PreparedToolOutput` e `ToolOutputTruncator` (`domain/tool_runtime.rs`) com redação prévia via `SecretScanner::redact` e aviso explícito ao modelo, integrados ao `AgentLoop::record_tool_outcome` (`tool_output_max_tokens` configurável).
- `ToolConcurrencyPolicy` (`DEC-11`) e `can_execute_parallel_batch` bloqueando paralelismo para mutações e ferramentas sem `is_parallel_safe()`.
- Cliente MCP outbound `stdio` (`McpStdioClient`, `McpClientTransport`, `register_discovered_mcp_tools` em `infrastructure/mcp_client.rs`) com handshake `initialize`, `tools/list`, `tools/call`, timeout, cancelamento, cleanup em `Drop` e risco/permissão padrão `RequireApproval`.
- Testes em `crates/auradesk-core/tests/ae_04_tool_intelligence.rs`.
