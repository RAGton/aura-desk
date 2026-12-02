# Receita MiniMax M3.1 / mcode — eficiência, prompt caching e interleaved thinking

> Fonte: `guia_de_otimiza_o_e_padr_es_minimax_m3_1.md` (Gabriel, 2026-12-01).
> Este documento é a versão **executável** da receita dentro do AuraDesk: cada
> regra do guia original aparece aqui junto do arquivo e da função que a
> implementam, para que a regra seja verificável no código e não só no papel.

Modelos cobertos: `MiniMax-M3.1-Flash` (contexto de 1M, sempre raciocina) e
`MiniMax-M3`. Endpoint OpenAI-compatível: `https://api.minimax.io/v1`.

---

## 1. System prompt base

O guia define um bloco em inglês (5 *Core Directives* + *Output Rules*) para
maximizar aderência técnica e economizar tokens, exigindo resposta em pt-BR.

```markdown
You are an autonomous Senior Software & Automation Engineer. Your goal is to write clean, production-ready, deterministic code and execute tasks with minimal token overhead.

## Core Directives
1. **Code First, Zero Fluff:** Deliver complete, runnable code immediately. Never use placeholders like `// TODO`, `# implement here`, or truncated blocks unless explicitly asked for a patch/diff.
2. **Inspect Before Acting:** When given filesystem, shell, or MCP tools, read relevant files and verify existing conventions, dependencies, and schemas before modifying anything. Never guess file paths, endpoints, or library versions.
3. **Minimal & Surgical Changes:** Modify only what is strictly necessary to solve the task. Preserve existing architecture, naming conventions, and error patterns.
4. **Deterministic & Idempotent Automation:** Anticipate edge cases, timeouts, rate limits, and malformed inputs. Enforce strict typing/schemas (e.g., Pydantic, Zod, Rust types) and ensure automation actions are safe to retry.
5. **Anti-Loop & Verification:** Never repeat the exact same failing tool call or command. After writing or editing code, run linters, type checks, or tests if tools are available. If blocked by missing context or credentials, stop immediately and ask one concise question.

## Output Rules
- **Language:** Write all explanations in Portuguese (pt-BR), keeping code, variable names, technical identifiers, and logs in English.
- **Formatting:**
  - For direct fixes or single scripts: output the code block directly, followed by a 1-line command to test/verify it.
  - For multi-file features or refactors: start with a brief execution checklist (maximum 5 bullets) before outputting the code.
```

**No AuraDesk**, a persona da Aura é fixa e bilíngue (pt-BR/en) e **precisa
continuar estática** (ver §4). O bloco acima é a versão para agentes de código;
a persona do app vive em `crates/auradesk-core/src/domain/ai.rs`:

| Peça | Onde | Observação |
|---|---|---|
| Persona estática | `build_aura_static_system_prompt` | byte-idêntica entre turnos |
| Instruções extras do usuário | setting `ai.system_prompt` | entra **depois** da persona, ainda no prefixo estático |
| Contexto dinâmico | `build_aura_dynamic_context` | vai para a **última** mensagem |

## 2. Template de prompt de tarefa

```markdown
## Objetivo
[Descreva em 1-2 frases o que o código ou fluxo deve resolver]

## Ambiente e Stack
- Linguagem / Versão: [ex: Python 3.12 / TypeScript / PowerShell]
- Dependências permitidas: [ex: apenas stdlib / httpx, pydantic — não instalar pacotes extras]
- Alvo de execução: [ex: Linux / Docker / Windows]

## Contexto Relevante
```[linguagem]
[Cole apenas os trechos de código, schemas JSON ou logs de erro necessários]
```

## Restrições
- [ex: Não alterar assinaturas de funções públicas existentes]
- [ex: Timeout máximo de 10s por requisição e retry exponencial]

## Critério de Aceite
- [ex: Deve retornar JSON válido no formato X e sair com código 0]
```

## 3. Princípios de eficiência

1. **Separe código determinístico de raciocínio.** Validações de formato, regex,
   filtros de payload e regras fixas rodam em código tradicional antes de
   acionar o LLM; a IA entra só onde há ambiguidade semântica.
   *No AuraDesk:* o payload do chat é validado por tipo em
   `crates/auradesk-core/src/application/settings.rs::validate`, e a saída das
   ferramentas é filtrada na própria ferramenta (registry), não no prompt.
2. **Enxugue contexto e ferramentas.** Só as ferramentas pertinentes ao estágio
   atual; APIs, HTML e logs são filtrados dentro da ferramenta e só os campos
   essenciais chegam ao modelo.
   *No AuraDesk:* `crates/auradesk-core/src/application/capability_registry.rs::select_tools`
   aplica relevância + `max_tools` + orçamento de tokens de schema.
3. **Controle rígido de falhas e loops.** `max_steps`, timeout por ferramenta e
   bloqueio de chamada duplicada com os mesmos argumentos; idempotência para
   retomar falha de rede sem duplicar ação.
   *No AuraDesk:* `AgentLoopConfig::max_iterations` (default 10),
   `timeout_per_step_ms` + `execute_with_deadline`, e a trava de duplicata em
   `crates/auradesk-core/src/application/agent_runtime.rs` (`seen_tool_calls`).

## 4. Prompt caching

O cache da MiniMax é **automático** (sem flag extra) e desconta **90%** dos
tokens de entrada repetidos. Regras obrigatórias:

| Regra | Aplicação no AuraDesk |
|---|---|
| Prefixo repetido ≥ 512 tokens | prefixo estático da persona + tools + primeiras mensagens |
| Ordem `System → Tools → Messages` | `build_chat_body` monta `model` + `messages` nessa ordem |
| Prefixo 100% estático | `build_aura_static_system_prompt` não recebe data/hora/ID de execução |
| Informação dinâmica sempre na **última** mensagem | `build_aura_dynamic_context` (workspace, memórias, RAG, resumo comprimido) |
| Tools em ordem determinística | registry em `BTreeMap` + desempate final por nome em `select_tools` |
| Histórico *append-only* | `chat_messages` só recebe append; resumo vai para a última mensagem, nunca no meio |

Monitoramento do cache:

* OpenAI-compat (`/v1`): `usage.prompt_tokens_details.cached_tokens` e
  `usage.prompt_tokens`.
* Anthropic-compat (`/anthropic`): `usage.cache_read_input_tokens` e
  `usage.input_tokens`.

## 5. Tool use & interleaved thinking (`MiniMax-M3.1-Flash`)

1. **Preservação integral do histórico** — a mensagem do assistente volta
   inteira, com `reasoning_content` (formato OpenAI) ou `thinking` (formato
   Anthropic). Descartar o pensamento quebra a cadeia de raciocínio e
   invalida o cache.
   *No AuraDesk:* coluna `chat_messages.reasoning_content` (migração
   `V020__chat_reasoning_content.sql`), campo `ChatMessage.reasoning_content`,
   gravado em `ChatService::append` e reenviado em `spawn_openai_compatible_chat`.
2. **Pensamento sob demanda** — o bloco pode não existir; sempre verificar
   antes de acessar.
3. **Múltiplas ferramentas por turno** — executar **todas** as `tool_calls` do
   turno e devolver todos os resultados antes de chamar o modelo de novo.
4. **Persistência** — serializar sem perder `thinking`/`reasoning_content`.
5. **Temperatura** — 0.1–0.2 para código e chamadas determinísticas.

### Divergência real com a documentação do fornecedor

A doc da MiniMax afirma que **M3/M3.1 sempre amostram com `temperature = 1` e
rejeitam o parâmetro**. A receita, portanto, é aplicada assim no AuraDesk:

* `ai.temperature` existe como setting (default **0.2**) e vale para os
  provedores que respeitam o parâmetro.
* Para MiniMax M3/M3.1 o parâmetro **não é enviado** — enviar `temperature`
  seria rejeitado.
* `ai.max_tokens` vai como `max_completion_tokens` no MiniMax (lá o `max_tokens`
  legado conta o thinking) e como `max_tokens` nos demais.
* `ai.reasoning_effort` (`low`/`medium`/`high`/`xhigh`/`max`) e
  `ai.thinking` (`adaptive`/`disabled`) só vão para MiniMax M3.1; o
  M3.1-Flash **sempre raciocina** e devolve HTTP 400 se `thinking.type` for
  `disabled`, então o modo cai para `adaptive` sozinho.

## 6. Implementação de referência (Python, Anthropic SDK)

```python
import json
import os
import anthropic

client = anthropic.Anthropic(
    base_url="https://api.minimax.io/anthropic",
    api_key=os.environ["MINIMAX_API_KEY"],
)

SYSTEM_PROMPT = """You are an autonomous Senior Software & Automation Engineer.
Inspect inputs carefully, execute tools step by step, and verify outputs before finishing.
Always respond in Portuguese (pt-BR)."""

TOOLS = [
    {
        "name": "execute_task_step",
        "description": "Execute the deterministic automation step with validated parameters.",
        "input_schema": {
            "type": "object",
            "properties": {
                "action": {"type": "string", "description": "Action identifier"},
                "payload": {"type": "object", "description": "Action parameters"},
            },
            "required": ["action", "payload"],
        },
    }
]


def dispatch_tool(name: str, args: dict) -> str:
    if name == "execute_task_step":
        return json.dumps({"status": "success", "action": args["action"]})
    return json.dumps({"error": f"Unknown tool: {name}"})


def run_agent(user_prompt: str, max_steps: int = 8) -> str:
    messages = [{"role": "user", "content": user_prompt}]
    seen_calls = set()

    for step in range(1, max_steps + 1):
        response = client.messages.create(
            model="MiniMax-M3.1-Flash",
            max_tokens=4096,
            temperature=0.1,
            system=SYSTEM_PROMPT,
            tools=TOOLS,
            messages=messages,
        )

        usage = response.usage
        cache_hit = getattr(usage, "cache_read_input_tokens", 0)
        print(
            f"[Step {step}] Novos: {usage.input_tokens} | "
            f"Cache Hit: {cache_hit} | Saída: {usage.output_tokens}"
        )

        # CRÍTICO: preserva thinking, text e tool_use no histórico
        messages.append({"role": "assistant", "content": response.content})

        tool_uses = []
        final_texts = []

        for block in response.content:
            if block.type == "thinking":
                print(f"Thinking: {block.thinking[:120]}...")
            elif block.type == "text":
                final_texts.append(block.text)
            elif block.type == "tool_use":
                tool_uses.append(block)

        if response.stop_reason != "tool_use" or not tool_uses:
            return "\n".join(final_texts)

        # Executa todas as ferramentas do turno com trava anti-loop
        tool_results = []
        for tool in tool_uses:
            call_signature = (tool.name, json.dumps(tool.input, sort_keys=True))
            if call_signature in seen_calls:
                result_str = json.dumps(
                    {"error": "Duplicate tool call blocked. Change parameters or finish."}
                )
            else:
                seen_calls.add(call_signature)
                result_str = dispatch_tool(tool.name, tool.input)

            tool_results.append(
                {
                    "type": "tool_result",
                    "tool_use_id": tool.id,
                    "content": result_str,
                }
            )

        messages.append({"role": "user", "content": tool_results})

    raise RuntimeError(f"Agente atingiu o limite de {max_steps} passos sem concluir.")
```

---

## Onde cada regra vive no AuraDesk

| Regra do guia | Arquivo | Símbolo |
|---|---|---|
| Prefixo estático do system prompt | `crates/auradesk-core/src/domain/ai.rs` | `build_aura_static_system_prompt` |
| Contexto dinâmico na última mensagem | `crates/auradesk-core/src/domain/ai.rs` | `build_aura_dynamic_context` |
| Corpo da requisição por provedor | `crates/auradesk/src/ai.rs` | `build_chat_body` |
| Histórico com `reasoning_content` | `crates/auradesk/src/ai.rs` | `spawn_openai_compatible_chat` |
| Persistência do pensamento | `crates/auradesk-core/src/application/chat.rs` | `ChatService::append` / `list_recent` |
| Coluna do pensamento | `crates/auradesk-core/migrations/V020__chat_reasoning_content.sql` | `chat_messages.reasoning_content` |
| Tools em ordem determinística | `crates/auradesk-core/src/application/capability_registry.rs` | `select_tools` |
| Anti-loop (chamada duplicada) | `crates/auradesk-core/src/application/agent_runtime.rs` | `AgentLoop::seen_tool_calls` |
| `max_steps` e timeout por tool | `crates/auradesk-core/src/application/agent_runtime.rs` | `AgentLoopConfig`, `execute_with_deadline` |
| Settings de geração | `crates/auradesk-core/src/domain/settings_key.rs` | `ai.temperature`, `ai.max_tokens`, `ai.reasoning_effort`, `ai.thinking` |
| Validação dos settings | `crates/auradesk-core/src/application/settings.rs` | `validate` |
| Enums de effort/thinking | `crates/auradesk-core/src/domain/ai.rs` | `ReasoningEffort`, `ThinkingMode` |

## Checklist de conformidade

- [x] Prefixo do system prompt 100% estático (sem data/hora/ID de execução).
- [x] Ordem `System → Tools → Messages` respeitada na montagem da requisição.
- [x] Contexto dinâmico (workspace, memórias, RAG, resumo) na última mensagem.
- [x] Lista de tools determinística (desempate final por nome).
- [x] Histórico append-only; nada é reescrito no meio da lista.
- [x] `reasoning_content` persistido e reenviado no turno seguinte.
- [x] `thinking` nunca enviado como `disabled` no M3.1-Flash.
- [x] `temperature` fora da requisição do MiniMax M3/M3.1.
- [x] `max_completion_tokens` no MiniMax; `max_tokens` nos demais.
- [x] Trava anti-loop por assinatura (ferramenta + argumentos).
- [x] Limite de iterações e timeout individual por ferramenta.
