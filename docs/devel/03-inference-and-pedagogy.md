# Inference and pedagogy

This chapter walks through the two halves of the Primer's "thinking" pipeline: the inference layer that produces text, and the pedagogical engine that decides what to ask for. If you want to add a new model backend, change how the Primer responds to a particular kind of child input, or just understand the lifecycle of a single conversational turn, start here.

## The InferenceBackend trait

Every LLM in the system — cloud-hosted Claude, a local Ollama daemon, an in-process llama.cpp model, the Qualcomm NPU, the canned-response stub used in tests — sits behind a single trait. The pedagogical engine holds an `Arc<dyn InferenceBackend>` and never knows which one it is talking to. The contract is five methods, of which three are required (no default impl): `name` (the human-readable backend identifier), `is_available` (a runtime readiness check), and `generate_stream` (an asynchronous stream of token chunks). The remaining two — `generate` (one-shot collected response) and `summarize` (condense a slice of turns into a paragraph of long-term memory) — ship with default impls that delegate down to `generate_stream`, so a real backend usually only has to override `generate_stream` plus the two `name` / `is_available` methods.

`generate_stream` is the canonical surface because it's the one the conversation loop actually drives: streaming lets the TTS pipeline (Phase 2) begin speaking before generation is complete, and a chunk-at-a-time REPL feels less laggy than a wait-for-the-whole-paragraph one. The non-streaming `generate` exists only because some flows — the rolling-summary refresh, the structured-output classifier / extractor / comprehension prompts — want a complete string and don't benefit from incremental delivery, so the trait provides them a default that collects the stream once it lands.

```rust
// src/crates/primer-core/src/inference.rs
#[async_trait]
pub trait InferenceBackend: Send + Sync {
    fn name(&self) -> &str;
    async fn is_available(&self) -> bool;

    async fn generate(&self, prompt: &Prompt, params: &GenerationParams) -> Result<String> { /* default impl */ }

    async fn generate_stream(
        &self,
        prompt: &Prompt,
        params: &GenerationParams,
    ) -> Result<TokenStream>;

    async fn summarize(&self, turns: &[Turn], target_chars: usize) -> Result<String> { /* default impl */ }
}
```

Full source at [inference.rs](../../src/crates/primer-core/src/inference.rs). The `Prompt` type carries a `system: String` plus a `Vec<Message>` of role-tagged history; `TokenStream` is `Pin<Box<dyn Stream<Item = Result<TokenChunk>> + Send>>`. Each `TokenChunk` also carries a `finish_reason: FinishReason` (`Stop` | `Length`) that is meaningful only on the terminal chunk — see [Context-limit graceful recovery](#context-limit-graceful-recovery) below. `GenerationParams` additionally carries three fields that only matter under a decorator backend (see below): `routing: Option<RoutingSignals>`, which only the `RouterBackend` reads; `max_retry_attempts: Option<u32>`, a per-call cap on pre-stream retries (see [The retry layer](#the-retry-layer)); and `secondary_served: Option<ServedBySlot>`, a per-call out-slot in which a decorator records the name of its secondary leg when that leg served the call (`#[serde(skip)]`; set by the dialogue manager for the main reply only). Leaf backends ignore all three, apart from the HTTP backends honouring `max_retry_attempts`.

## The concrete backends

The trait has grown well past the original three implementations. They split into two groups: the **leaf backends** (each talks to one model or service) and the **decorator backends** (`FallbackBackend`, `RouterBackend`) that wrap one or two leaves to add reliability or routing. This section covers the leaves; the decorators have their own sections below.

Each leaf backend owns its model name at construction — `InferenceBackend::generate(prompt, params)` does **not** take a model parameter. So picking a different model for, say, the classifier means constructing a *separate* backend instance with that model, not reusing the chat backend with a per-call override.

### StubBackend

Canned Socratic responses, no model, no network. It wraps the last user message in a fixed Socratic question ("That's an interesting thought about … can you tell me *why* …?"), its `summarize` returns a canned string naming the turn count, and it emits one final `TokenChunk` to satisfy the streaming signature — a degenerate but valid stream that the rest of the pipeline handles correctly. This is the default for `cargo run --bin primer` (no API key required) and the backend most workspace tests use (alongside small purpose-built mocks), which is why most of the dialogue manager's behaviour can be exercised with no model at all. See [stub.rs](../../src/crates/primer-inference/src/stub.rs).

### CloudBackend (Anthropic SSE)

The Anthropic Messages API streams via Server-Sent Events: `event:` and `data:` lines separated by blank lines, with JSON payloads that carry `content_block_delta` events. `CloudBackend` parses this with a hand-rolled `SseBuffer` and a `parse_anthropic_event` function — no SSE crate dependency. The byte stream is consumed by a spawned tokio task that forwards parsed chunks through a `futures::channel::mpsc::unbounded` channel; the `TokenStream` returned to the caller wraps the receiver. One detail to know: the Anthropic API treats system instructions as a top-level field on the request body, not a message role, so `CloudBackend` maps `Role::System` entries from the `Prompt`'s message list to `"user"` when serialising. See [cloud.rs](../../src/crates/primer-inference/src/cloud.rs).

### OllamaBackend (NDJSON)

Ollama's `/api/chat` endpoint streams newline-delimited JSON: one complete object per `\n`-terminated line, each carrying a `message.content` fragment and a final `done: true` line. `OllamaBackend` parses this with `NdjsonBuffer` and `parse_ollama_line`, with the same spawned-task-plus-mpsc shape as the cloud backend. At EOF all three backends call their buffer's `finish()` and drain once more, so a final line flushed without `\n` (e.g. a terminal `done_reason: "length"`) is still parsed rather than masked by the synthetic end-of-stream chunk. The divergence here is that Ollama's chat API has no separate system field, so the backend prepends a `system`-role message to the messages array rather than mapping it onto a `"user"` slot. See [ollama.rs](../../src/crates/primer-inference/src/ollama.rs).

> **Gotcha:** The backends differ in how they handle system messages — `CloudBackend` rewrites `Role::System` to `"user"` (because the real system field is sent at the top level), while `OllamaBackend` and `OpenAiCompatBackend` both prepend a `system`-role message inline. Watch this divergence when reworking prompt assembly; it's an easy place to silently leak instruction text into the wrong slot.

### OpenAiCompatBackend (OpenAI chat-completions SSE)

Any server speaking the OpenAI `/v1/chat/completions` SSE format — oMLX, LM Studio, vLLM, llama.cpp's own `--server`, or remote providers like Together, Groq, and OpenRouter — goes through `OpenAiCompatBackend`. The SSE format is structurally different from Anthropic's (it carries bare `data:` payloads rather than typed `event:` + `data:` pairs), so the parser is deliberately separate: `OpenAiSseBuffer` yields the `data:` payloads, ignores comment / event / id lines, and terminates on either `data: [DONE]` or a non-null `finish_reason`. Error classification lives in `classify_openai_compat_status` (401/403 → `Auth`, 429 → `RateLimited`, 404+model → `ModelNotFound`, 5xx → `ServiceUnavailable`). An `Authorization: Bearer` header is sent when an API key is configured (optional for local servers, required for remote providers). See [openai_compat/](../../src/crates/primer-inference/src/openai_compat/).

The `--backend deepseek` choice is this same backend: `OpenAiCompatBackend::deepseek(model, api_key)` targets `consts::inference::DEEPSEEK_API_URL` and calls `with_thinking_disabled()`, which sends DeepSeek's `thinking: {"type": "disabled"}` request field. Thinking is DeepSeek's default and would otherwise spend the small token budgets of the classifier / extractor / comprehension calls before any answer. The key comes from `--deepseek-api-key` / `DEEPSEEK_API_KEY`; the default model is `consts::inference::DEFAULT_DEEPSEEK_MODEL` (`deepseek-flash`). Its `name()` is `"openai-compat"`, like any other server this backend talks to.

### LlamaCppBackend (in-process llama.cpp)

`LlamaCppBackend` runs GGUF inference in-process via the `llama-cpp-2` bindings, behind the non-default `llamacpp` cargo feature (with `llamacpp-metal` / `-cuda` / `-vulkan` variants for GPU passthrough). There is no network and no daemon — the model is loaded from a path and inference runs in the same process. It mirrors the trait-abstracted seam pattern: a `LlamaEngine` trait (`engine.rs`) sits between the backend and `llama-cpp-2`, so the backend's mpsc + `spawn_blocking` streaming bridge, the reasoning-marker strip, and the pure helpers are all compiled and tested on the default `cargo test` via a `MockLlamaEngine`; only `RealLlamaEngine`'s `llama-cpp-2` calls are feature-gated. The GGUF's embedded chat template is applied via `model.apply_chat_template` (with a generic fallback when absent — no sidecar). The CLI reuses `--model` as the GGUF path; `--llamacpp-gpu-layers` and `--llamacpp-n-ctx` tune offload and context. Its `name()` is `"llamacpp:<model>"` (`primer_core::backend::LLAMACPP_NAME_PREFIX`), which is deliberately *not* small-context. See [llamacpp/](../../src/crates/primer-inference/src/llamacpp/).

> **Gotcha:** The GPU-variant feature chaining is load-bearing. The `llamacpp-metal` / `-cuda` / `-vulkan` features in `primer-engine`, `primer-cli`, and `primer-gui` each list the base `llamacpp` feature as a dependency. Without it, a GPU-only build leaves the base feature inactive and the wiring layer falls through to the "rebuild with --features llamacpp" stub even though llama.cpp is fully compiled. Verify after touching these with `cargo tree -p primer-cli --features llamacpp-metal -f '{p} -> {f}' | grep primer-engine`.

> **Gotcha:** BOS handling is **per-model**, not a hard-coded `AddBos::Always` (issue #201). `str_to_token` runs with `parse_special` on, so a chat template that embeds a *literal* BOS marker — Gemma's `<bos>`, Llama 3's `<|begin_of_text|>` — already yields a BOS token; prepending another via `AddBos::Always` produces a quality-degrading double-BOS. `RealLlamaEngine` resolves two model-constant inputs once at load (the BOS token's text form `bos_piece`, and the parsed `tokenizer.ggml.add_bos_token` metadata) and feeds them to the pure `should_prepend_bos(rendered, bos_piece, meta_add_bos)` in [llamacpp/params.rs](../../src/crates/primer-inference/src/llamacpp/params.rs): (1) if the rendered prompt already begins with `bos_piece`, never add another (`false`); (2) otherwise honour the `add_bos_token` metadata when present; (3) when absent, default to `true` — the historical add-once behaviour, correct for Qwen / Llama 2 / Mistral whose templates embed no literal BOS. The pure helpers (`parse_add_bos_metadata`, `template_embeds_bos`, `should_prepend_bos`, and the `BosDecision` diagnostic projection via `bos_decision`) are host-tested on the default `cargo test`; only the real-model assertion is owner-gated.

### QnnBackend (Qualcomm Hexagon NPU)

`QnnBackend` drives the Qualcomm Hexagon NPU through the Genie SDK, behind the non-default `qnn` cargo feature. Like the llamacpp backend it is built on a trait-abstracted seam (a `GenieLibrary` / `GenieDialog` surface) so the construction → smoke-check → streaming-query → drop path is host-tested without any FFI symbol; the real impl wraps the `primer-qnn-sys` runtime-`dlopen` of `libGenie.so`. The model id comes from the bundle's `primer-meta.json`, not from `--model`. Genie forbids concurrent queries against one dialog handle, so `generate_stream` serialises callers through a mutex and runs the query inside `tokio::task::spawn_blocking`. See [qnn/](../../src/crates/primer-inference/src/qnn/).

> **Note:** QNN is the codebase's only **small-context** backend today. Its `name()` is `"qnn:<model_id>"`; the dialogue manager detects that prefix via `primer_core::backend::is_small_context_backend` (anchored on `QNN_NAME_PREFIX = "qnn:"`) and switches to a shorter recent-turn window (8 vs 20), a smaller KB top-K (3 vs 5), and a hard system-prompt token ceiling assembled by the pure `primer_core::prompt_budget` helpers (the Socratic base prompt is never trimmed; lower-value optional sections drop first). The prefix const lives in `primer-core` — re-exported as `primer_inference::qnn::QNN_NAME_PREFIX` — precisely because `primer-pedagogy` matches on it but cannot depend on `primer-inference`. A future 4K-bound non-Qualcomm backend joins by adding its prefix to `is_small_context_backend`; no rename needed.

`RknnBackend` (Rockchip NPU) remains a TODO — the trait is ready for it.

## Reasoning-token stripping

Reasoning-mode models (DeepSeek-R1, QwQ, Qwen3, Gemma4) emit a chain-of-thought block before their visible answer. None of that may reach a child. `primer_core::reasoning::ReasoningFilter` is a stateful streaming filter — robust to markers split across chunks — that strips it. It is wired into `OllamaBackend`, `OpenAiCompatBackend`, and `LlamaCppBackend` `generate_stream` (and therefore `generate`, which aggregates the stream) via the shared `primer_inference::reasoning_stream::process_filtered_chunk` helper. The classifier / extractor / comprehension subsystems inherit the strip because they call the same backends.

The built-in marker table (`primer_core::consts::reasoning::DEFAULT_MARKERS`) covers symmetric `<think>…</think>` and Gemma4's asymmetric `<|channel>…<channel|>`. Custom pairs can be appended at runtime: the CLI `--reasoning-marker '<OPEN>' '</CLOSE>'` (repeatable), and the GUI's Settings → Inference backend "Reasoning markers" textarea (one `open close` pair per line). Suppressed reasoning is logged at `tracing::debug!(target: "primer::reasoning")`.

> **Why:** If a model reasons but emits no visible answer, the backend surfaces `InferenceError::ReasoningWithoutAnswer`, rendered through the i18n boundary as a friendly "thinking problem, try again". The partial turn then drops at the dialogue-manager layer like any mid-stream error — the child never sees raw chain-of-thought, even in the degenerate all-reasoning case.

## Context-limit graceful recovery

When a model's context window fills before it finishes, the terminal stream chunk carries `FinishReason::Length` instead of `FinishReason::Stop`. The dialogue manager detects this, streams a locale-aware apology to the child, and auto-retries with a progressively smaller prompt via the pure `PromptBudgetTier` ladder (Full → drop-knowledge → drop-LTM + shrink window), up to two retries, then soft-stops with a gentle cue. Only the final clean answer is persisted; the apology and soft-stop strings live in the prompt packs (en/de/hi). The visible self-correction is deliberately pedagogical — it models that no answer source is invariably right.

There are **five producers** of `FinishReason::Length`, each mapped by a small pure helper so the recovery loop stays backend-agnostic:

- **QNN** — Genie's `GENIE_STATUS_WARNING_CONTEXT_EXCEEDED` (`= 4` in `GenieCommon.h`).
- **CloudBackend** — Anthropic's `stop_reason: "max_tokens"`, threaded onto the terminal chunk by `AnthropicEventTranslator` (Anthropic delivers it in a separate `message_delta` event).
- **OllamaBackend** — `done_reason: "length"`.
- **OpenAiCompatBackend** — `finish_reason: "length"`.
- **LlamaCppBackend** — the `LlamaEngine::infer` signature returns `Result<FinishReason>`, reporting `Length` when the token / context budget is exhausted without a natural stop.

> **Gotcha:** `Length` takes precedence over `ReasoningWithoutAnswer`. If a reply is truncated *and* everything emitted stayed inside a `<think>` block (no visible answer), the shared `process_filtered_chunk` filter lets `Length` win — the dialogue manager apologises and retries with a smaller prompt (which may let the model finish reasoning and produce a visible answer) rather than giving up the turn. A *clean* (`Stop`) all-reasoning reply still surfaces `ReasoningWithoutAnswer`, because a retry would not help.

## FallbackBackend — local→cloud reliability

`FallbackBackend` is an opt-in decorator that wraps a primary and a secondary `Arc<dyn InferenceBackend>` for reliability. It is wired via the CLI `--fallback-backend` / `--fallback-model` flags (their presence is the explicit cloud-fallback consent; absent ⇒ local-only, the privacy default) and mirrored in the GUI's Settings → Inference backend. The supported direction is local-primary → cloud-fallback.

Two key invariants: it falls back **only at the pre-stream boundary** (the `generate_stream().await` `Result`) — a mid-stream error propagates and the partial turn drops as usual, so the Primer never double-speaks — and its `name()` returns the **primary's** name verbatim, which is load-bearing for `is_small_context_backend` detection. Construction-time fallback (when the primary fails to build at startup) is handled by the pure `plan_main_backend` truth table. See [fallback.rs](../../src/crates/primer-inference/src/fallback.rs).

`primer_engine::wiring::build_main_backend` returns `(backend, Option<BackendNotice>)`, so a degraded or pointless configuration is reported, not only logged ([notice.rs](../../src/crates/primer-engine/src/wiring/notice.rs)). It is the same for the fallback and the router paths:

- `FallbackDropped` — the fallback could not be built; the primary serves alone.
- `PrimaryUnavailable` — the primary could not be built; every turn goes to the fallback. `primer_engine::served_identity` then names the fallback as the serving backend, for the subsystem builders and the GUI sidebar.
- `FallbackIdentical` — both legs built, but the fallback is the primary's kind and model over again (a model-less leg such as stub matches on kind), so it adds no protection (#352 item 2).

The notice's `Display` is an English, operator-facing line: the CLI prints it as a `Warning:` on stderr and the GUI shows it in a persistent banner.

> **Note:** A reply served by the secondary leg mid-session is reported per turn (#352 item 1). The dialogue manager hands a `ServedBySlot` in through `GenerationParams.secondary_served` on the main reply; `FallbackBackend` and `RouterBackend` call `params.report_secondary_served(self.secondary.name())` when that leg serves, by failover or by routing choice. The slot is per call, so the subsystems' calls through the same shared `Arc` never touch it. The dialogue manager clears it before each stream attempt and after a failed turn, and exposes the result as `DialogueManager::last_secondary_served()`. The GUI puts a "via <backend>" pill on that reply; the CLI prints a `Note:` on stderr when the value changes.

## RouterBackend — per-turn inference routing

`RouterBackend` is the Phase 1.3 per-turn router, built by the same wiring path as `FallbackBackend`. `--router-mode local-only|cloud-preferred|hybrid` (default `local-only`, today's behaviour) selects the policy; `hybrid` / `cloud-preferred` wrap the `--backend` primary plus the `--fallback-*` secondary. Configuring a router with no secondary is a hard construction error.

The pure policy lives in `primer_core::router`: `complexity_score()` combines an intent weight, a retrieved-passage term, and a message-length / question term, and `order_legs(mode, score)` picks the leg order. The dialogue manager threads each turn's `RoutingSignals` (its `PedagogicalIntent` + retrieved-passage count) into `GenerationParams.routing`; non-router backends ignore it. Like `FallbackBackend`, `name()` returns the primary's name and fallover happens only at the pre-stream boundary.

> **Note:** Latency-aware switching has shipped but is config-gated and **off by default** (`--primary-ttft-budget-ms` / the GUI "Primary TTFT budget (ms)" field). The router owns a rolling primary-leg TTFT EMA (router-owned so cloud-routed turns can't pollute the local estimate) and folds a `latency_term` into the `hybrid` score only when a budget is set and exceeded. It is a *nudge*, not a circuit-breaker: a slow local leg tips a borderline turn to the secondary while a trivial turn stays local, which keeps routine turns sampling the local TTFT so the EMA self-heals. With no budget set, behaviour is byte-identical to the no-latency router.

## The retry layer

Retries happen only at the request-send and status-check phase. The cloud, Ollama and openai-compat backends each wrap their pre-stream HTTP call in `primer_core::retry::retry_with_backoff` — once `generate_stream` has begun consuming bytes from a 2xx response, mid-stream errors propagate cleanly and the partial Primer turn is dropped at the dialogue-manager layer (the child turn stays; the half-formed response does not). This deliberately keeps the retry surface narrow: a retry that re-issued mid-stream would either replay tokens the child has already heard or silently re-prompt the model, both of which we want to avoid.

The retry helper lives in `primer-core` and is HTTP-neutral — no `reqwest` dependency. Backends translate their own status codes via `classify_anthropic_status` / `classify_ollama_status` / `classify_openai_compat_status` into `InferenceError` variants before invoking it; the helper inspects `is_retryable()` and the optional `retry_after` to decide what to do.

Defaults are tuned for conversational latency. Three attempts means two backoffs (250 + 500 ms, ±50 % jitter), so at most ~1.1 s of waiting, plus request time, before the failure surfaces to the dialogue manager. `Retry-After` headers up to 5 s are honoured exactly; longer waits surface immediately rather than leaving a child staring at a 30-second silent gap. Each retry decision emits `tracing::info!(target: "primer::retry", attempt, kind, delay_ms)` so a future voice-mode change can subscribe and play a "give me a moment" bridging phrase. See [retry.rs](../../src/crates/primer-core/src/retry.rs) and the defaults in [consts/retry.rs](../../src/crates/primer-core/src/consts/retry.rs).

Budgets don't stack under a decorator (issue #312). `FallbackBackend` (its primary) and `RouterBackend` (its first leg, when a second leg exists) call that leg with `GenerationParams::for_failover_leg()`, which caps it at `consts::retry::FAILOVER_LEG_MAX_ATTEMPTS` (= 2: the first try plus one retry; a `const` assert keeps it ≥ 2): after that the other leg takes over. The cloud, Ollama and openai-compat backends apply the cap through `RetrySettings::capped`. Only the last leg keeps its full budget, so two down legs cost two requests plus one full budget.

## The typed InferenceError

Inference failures are categorised so the retry helper, the i18n layer, and the call site can each act on them coherently. `InferenceError` lives in [error.rs](../../src/crates/primer-core/src/error.rs) and has seven variants:

- `Auth` — 401 / 403, or any auth-shape failure.
- `RateLimited { retry_after: Option<Duration> }` — 429 with the optional header parsed.
- `ServiceUnavailable` — 5xx, or daemon-down on Ollama.
- `NetworkUnavailable` — connect / timeout / DNS / TLS failure at the transport layer.
- `ModelNotFound { model: String }` — Ollama 404 on a configured model name.
- `ReasoningWithoutAnswer` — a reasoning-mode model emitted only a chain-of-thought block and no visible answer (see [Reasoning-token stripping](#reasoning-token-stripping)). Not retryable.
- `Other(String)` — catch-all for unmapped conditions, plus `From<&str>` and `From<String>` impls so producers can write `format!(...).into()`.

> **Why:** `Other`'s inner string is dev-facing only — it never reaches users. The i18n layer in `primer_core::i18n::render_inference_error` substitutes a generic message for `Other` and the call site logs the full error via `tracing::warn!`. Never embed user-facing English in `InferenceError` variant fields (no `hint: String`); never render `Other`'s inner string to the child. This is the discipline that lets a future locale PR be purely additive.

> **Gotcha:** Do **not** re-wrap a typed `InferenceError` back into `Other` at the inference-call site. The old re-wrap (formerly around `dialogue_manager.rs:534`, now in the inference path of `dialogue_manager/turn/stream.rs::stream_inference_response`) was removed during the Phase 0.1 i18n work — it would have flattened `Auth` / `RateLimited` / `Length` etc. into an opaque string and defeated both the retry helper and the context-limit recovery loop. Propagate typed errors via `?`.

## DialogueManager

`DialogueManager` is the orchestrator that turns a child's input into a Primer turn. It records the child's message, decides the pedagogical intent, retrieves passages from the knowledge base and relevant older turns from long-term memory, builds the system prompt, calls the inference backend, records the response, saves the session and learner, spawns the post-turn classifier / extractor / comprehension tasks, and last refreshes the rolling summary if due (saving the session again when it changed). Every collaborator is held as an `Arc<dyn ...>` trait object — the inference backend and the knowledge base passed to `DialogueManager::new`, plus the stores, classifier, extractor, comprehension classifier and optional embedder bundled in `DialogueManagerStores` / `DialogueManagerSubsystems` (`Arc`, because the spawned background tasks need `'static` captures) — so swapping backends is a wiring change in the binaries, not a code change.

It lives at [src/crates/primer-pedagogy/src/dialogue_manager/](../../src/crates/primer-pedagogy/src/dialogue_manager/) and is a directory module split by axis. The split is deliberate: each file is small enough to read in one sitting, and the boundaries match the things you are likely to change together. When adding a new method, place it in the file matching its responsibility and use `pub(super)` visibility for cross-module access.

- `mod.rs` — struct, type aliases, and module glue
- `lifecycle.rs` — `new` / `open_session` / `resume_session` / `close_session` plus accessors
- `turn/` — the per-turn hot path, itself split by responsibility:
  - `turn/mod.rs` — the `respond_to` / `respond_to_streaming` orchestrator and `finish_dropped_turn`
  - `turn/prompt.rs` — child- and primer-turn recording plus `build_turn_prompt` (intent-aware prompt assembly, due-vocab selection, the small-context budgeted path)
  - `turn/stream.rs` — `StreamOutcome`, `stream_inference_response`, and the context-limit `run_recovery_loop`
  - `turn/persist.rs` — the per-turn session / learner save and the fire-and-forget embedding task
  - `turn/spawn_tasks.rs` — `spawn_analysis_tasks`: the classifier and the extractor → comprehension spawns
- `background.rs` — await / drain / apply for the classifier, extractor, and comprehension tasks
- `retrieval.rs` — knowledge-base and long-term-memory retrieval
- `summary.rs` — the two summary-refresh cadences (active vs. resume)
- `learner_update.rs` — the engagement-state heuristic (still a placeholder, word-count-based)
- `budget_tier.rs` — the `PromptBudgetTier` ladder the recovery loop walks
- `apply.rs` — pure free functions plus their unit tests

> **Note:** When adding a new method to `DialogueManager`, place it in the file matching its responsibility and use `pub(super)` visibility for cross-module access. Inside the `turn/` submodules `pub(super)` resolves to `turn`, not `dialogue_manager`, so a helper there that `background.rs`, `summary.rs` or the tests must reach needs `pub(in crate::dialogue_manager)` instead (as `build_turn_prompt` and `finish_dropped_turn` have). Tests follow the same axis split — `tests/lifecycle_tests.rs`, `tests/turn_tests.rs`, `tests/background_tests.rs`, `tests/dropped_turn_tests.rs`, with shared mocks and builders in `dialogue_manager/test_support.rs` (sibling of `mod.rs`, not under the `tests/` subdir).

> **Gotcha:** A caller may drop the `respond_to_streaming` future at any `.await` — the CLI's Ctrl+C, a voice-mode Stop, the GUI's `cancel_response`. Dropped before the reply was recorded, the turn simply has no Primer turn. The summary refresh runs last, after the save and the spawns, so a turn dropped there owes nothing. Dropped after the reply was recorded but during the save, the turn still owes its save and its analysis tasks: the orchestrator sets `analysis_owed` as soon as it records the reply, and `finish_dropped_turn` runs the save and `spawn_analysis_tasks` at the top of the next `await_pending_background`, so the next turn, a resume and the close all finish it (issue #479). New post-reply work therefore goes through `spawn_analysis_tasks`, never a bare `tokio::spawn` in the orchestrator.

The dialogue manager also reports a dependency that keeps failing without ever propagating an error. `DialogueManager::failing_subsystems()` names each `primer_core::subsystem::Subsystem` whose failure streak has reached `consts::pedagogy::SUBSYSTEM_FAILURE_NOTICE_STREAK` (3): the three analysis subsystems, read through their `consecutive_failures()`, and `Subsystem::SessionStorage`, from three streaks of the dialogue manager's own (the per-turn session save, the learner save, and the background analysis saves). `primer_engine::subsystem_failure_notice` turns the list into one operator-facing line, shown as a GUI banner and as a CLI `Warning:` / `Note:`. See [chapter 6](06-classifiers-and-learner-model.md) for how the streaks are counted.

## decide_intent()

`decide_intent` is the brain of the Socratic behaviour: a deterministic heuristic that reads the learner model and the recent session turns and returns a `PedagogicalIntent`. It is the single most important function to test rigorously when adding pedagogical features, because every turn passes through it and every changed branch shifts what the Primer says next. The core is `decide_intent_at_with_pack(pack, learner, session, now, break_gate)`, which the dialogue manager calls every turn; `decide_intent` (English pack, current time, no break gate), `decide_intent_with_pack` and `decide_intent_at` are thin wrappers so tests and callers without a clock or a locale pack still get sensible defaults. It lives in [prompt_builder/intent.rs](../../src/crates/primer-pedagogy/src/prompt_builder/intent.rs), next to the opener / assertion classifiers it uses (`prompt_builder` is a directory module whose `mod.rs` re-exports everything, so the `prompt_builder::<name>` paths are unchanged).

Characterization tests in the `prompt_builder::tests` module (in the sibling file [prompt_builder/tests.rs](../../src/crates/primer-pedagogy/src/prompt_builder/tests.rs)) pin the current behaviour — 41 cases pinning intent routing (72 total in the module at the time of writing), covering factual-question routing (by the pack's opening phrases, and for verb-final Hindi by the pack's sentence-final `factual_suffixes`, so "X क्या है?" takes the factual path — `DirectAnswer`, or `AnswerThenPivot` straight after one — unless it is a confusion statement; issue #315), the `Encouragement` / `SessionClose` split for sustained disengagement, time-driven `SuggestBreak`, `ProbeReasoning` for a substantive declarative claim the child hasn't yet shown deep understanding of (the Primer asks *how she knows* rather than confirming or correcting — pure `is_probeable_assertion` heuristic + a per-pack instruction string), and the engagement-state overrides that always win over wallclock cadence. These tests are how the codebase keeps the Socratic principle from drifting under refactoring pressure.

> **Note:** When you change intent routing, add a characterization test for the new branch BEFORE the implementation. The test pins the routing case so a future refactor can't quietly regress it; the order — test first — is what makes this work, because writing the test against an existing implementation tends to encode the bug rather than the intent.

---

### Recipe — Add a new `InferenceBackend`

Worked example: adding a hypothetical `OpenAIBackend`. (A real OpenAI chat-completions backend already ships as `OpenAiCompatBackend` — read [openai_compat/](../../src/crates/primer-inference/src/openai_compat/) as the closest reference implementation. The recipe below is kept as a generic walkthrough.)

The trait surface a new backend has to satisfy is unchanged: implement `name`, `is_available`, and `generate_stream` (the only required method); `generate` and `summarize` come for free via the default impls. Each backend owns its model name at construction — no per-call model parameter.

1. **Implement the trait.** Create `primer-inference/src/openai.rs`. Implement `generate_stream` against the OpenAI chat-completions endpoint; let the default `generate` and `summarize` impls do their work unless you have a reason to override them.

2. **Hand-roll the streaming.** OpenAI uses SSE like Anthropic; you can lift `SseBuffer` from [cloud.rs](../../src/crates/primer-inference/src/cloud.rs) or write a `parse_openai_event` analogue. Forward parsed chunks via `futures::channel::mpsc::unbounded` driven by a spawned tokio task — the same shape the existing HTTP backends use. At EOF call your buffer's `finish()` and drain once more, so a terminal event flushed without its trailing newline still parses (issue #313).

3. **Map errors to `InferenceError`.** Add a `classify_openai_status(status: StatusCode) -> Option<InferenceError>` helper. Map 401 → `Auth`, 429 → `RateLimited { retry_after }` (parse the `Retry-After` header), 404 → `ModelNotFound { model }`, 5xx → `ServiceUnavailable`, transport errors → `NetworkUnavailable`, anything else → `Other(...)`. Never embed user-facing English in the variant fields — keep them as locale-neutral data.

4. **Wrap the pre-stream phase in `retry_with_backoff`.** Pattern lifted from [cloud.rs](../../src/crates/primer-inference/src/cloud.rs):

   ```rust
   // src/crates/primer-inference/src/openai.rs (excerpt)
   let resp = retry_with_backoff(retry_settings, || async {
       let r = client.post(&url).headers(headers.clone()).json(&body).send().await?;
       if !r.status().is_success() {
           return Err(classify_openai_status(r.status()));
       }
       Ok(r)
   }).await?;
   ```

   The retry helper handles `is_retryable()` and `Retry-After` honouring for you; you only have to do the status-to-variant mapping correctly. Apply `params.max_retry_attempts` through `RetrySettings::capped` so the backend's budget doesn't stack under a decorator.

5. **Strip reasoning tokens.** If the backend may serve reasoning-mode models, route each chunk through `primer_inference::reasoning_stream::process_filtered_chunk` (the shared helper `OllamaBackend` / `OpenAiCompatBackend` / `LlamaCppBackend` all use) so chain-of-thought never reaches a child. This also gives you `ReasoningWithoutAnswer` handling for free.

6. **Map the finish reason.** Translate the provider's truncation signal to `FinishReason::Length` on the terminal `TokenChunk` (every other reason stays `FinishReason::Stop`). Write a small pure `map_*_finish_reason` helper, mirroring the existing five producers. This is what hooks your backend into the dialogue manager's context-limit recovery loop — no dialogue-manager change is needed.

7. **Wire into the shared builder.** Backend construction is string-dispatched in `build_backend` in [primer-engine/src/wiring/backend.rs](../../src/crates/primer-engine/src/wiring/backend.rs), which both the CLI ([setup/inference.rs](../../src/crates/primer-cli/src/setup/inference.rs)) and the GUI reach through `primer_engine::wiring::build_main_backend` (that is also where the decorators — `FallbackBackend`, `RouterBackend` — are built). There's no typed `Backend` enum; add an `"openai"` arm that constructs your backend from `BackendParams` (add a field there for its key or URL), and an arm in `resolve_fallback_model` if it may serve as a fallback. The GUI resolves the main model in `resolve_main_model` in [primer-gui/src/wiring/backend_params.rs](../../src/crates/primer-gui/src/wiring/backend_params.rs) and offers the choice in Settings → Inference backend.

8. **Add the CLI flags.** Document `openai` in the `--backend` / `--fallback-backend` help text in [cli.rs](../../src/crates/primer-cli/src/cli.rs), plus `--openai-api-key` (with an env-var fallback and `hide_env_values`, so `--help` never prints a key) following the existing `--api-key` / `ANTHROPIC_API_KEY` and `--deepseek-api-key` / `DEEPSEEK_API_KEY` pattern. Treat a blank key as unset, as `build_backend` does for the others.

9. **Write integration tests.** Stub the HTTP layer with `wiremock` or similar. At minimum cover: success → chunks arrive in order; 429 → retry honours `Retry-After`; mid-stream disconnect → error propagates and the dialogue-manager-layer test confirms the partial turn is not recorded; truncation → terminal chunk carries `FinishReason::Length`.

10. **Update [README.md](../../README.md)** to mention the new backend in the supported-backends list, and (if behaviour diverges) add a one-line gotcha to [CLAUDE.md](../../CLAUDE.md).

### Recipe — Add a new `PedagogicalIntent`

Worked example: adding `Celebrate` (acknowledge a breakthrough moment, then pivot back to inquiry).

1. **Add the variant to the enum.** Edit the `PedagogicalIntent` definition in [conversation.rs](../../src/crates/primer-core/src/conversation.rs). The enum is unit-only (no explicit discriminants — IDs are assigned separately).

   ```rust
   // src/crates/primer-core/src/conversation.rs
   pub enum PedagogicalIntent {
       // ...existing variants...
       Celebrate,
   }
   ```

2. **Add the variant to `PedagogicalIntent::ALL`.** Same file. The `ALL` array is the single source of truth that the storage layer's lookup-table seeder walks. A unit test (`assert_eq!(PedagogicalIntent::ALL.len(), N)`) will fail if you skip this — that's a feature.

   ```rust
   // src/crates/primer-core/src/conversation.rs
   impl PedagogicalIntent {
       pub const ALL: &'static [PedagogicalIntent] = &[
           // ...existing variants...
           PedagogicalIntent::Celebrate,
       ];
   }
   ```

3. **Bump the length assertion.** The `all_contains_every_variant`-style test in `conversation.rs` (search for `PedagogicalIntent::ALL.len()`) pins the count. Change `assert_eq!(PedagogicalIntent::ALL.len(), 10);` to `11`.

4. **Assign the integer ID.** Edit [catalog.rs](../../src/crates/primer-storage/src/catalog.rs). Add a match arm to BOTH `intent_id()` and `intent_name()` (they have to stay in sync — there's a unit test for that). Pick the next unused id; never reuse a retired one — historical rows in the session DB carry the old id, and reusing the integer would silently rewrite history.

   ```rust
   // src/crates/primer-storage/src/catalog.rs
   pub fn intent_id(intent: PedagogicalIntent) -> i64 {
       match intent {
           // ...existing arms...
           PedagogicalIntent::Celebrate => 11,
       }
   }

   pub fn intent_name(intent: PedagogicalIntent) -> &'static str {
       match intent {
           // ...existing arms...
           PedagogicalIntent::Celebrate => "Celebrate",
       }
   }
   ```

5. **Add a routing branch in `decide_intent`.** In `decide_intent_at_with_pack` in [prompt_builder/intent.rs](../../src/crates/primer-pedagogy/src/prompt_builder/intent.rs), add the heuristic that routes to `Celebrate`. Keep it deterministic — engagement-state overrides should still win, and the time-driven `SuggestBreak` branch should still take precedence over a celebration when both apply.

6. **Give it an instruction in every prompt pack.** The per-intent instruction text is data, not Rust: the system-prompt builder calls `pack.intent_instruction(intent)`. Add `PedagogicalIntent::Celebrate` to `ALL_INTENTS` and a `"celebrate"` arm to `intent_key` in [prompt_pack/intents.rs](../../src/crates/primer-pedagogy/src/prompt_pack/intents.rs), then a `celebrate = "…"` entry to the `[intent]` table of each pack in [prompts/](../../src/crates/primer-pedagogy/prompts/) (`en`, `de`, `hi`) describing how the Primer should celebrate (briefly, then pivot back to inquiry — never break principle 2).

   Also give it a weight in `intent_weight` in [primer_core::router](../../src/crates/primer-core/src/router.rs) (the match is exhaustive, so the compiler asks for it): it decides how strongly the intent pushes a `hybrid` turn towards the secondary backend.

7. **Add a characterization test.** In the `prompt_builder::tests` module (in the sibling file `prompt_builder/tests.rs`):

   ```rust
   // src/crates/primer-pedagogy/src/prompt_builder/tests.rs
   #[test]
   fn celebrate_when_child_makes_correct_synthesis() {
       let intent = decide_intent(&fixture_for_synthesis_moment());
       assert_eq!(intent, PedagogicalIntent::Celebrate);
   }
   ```

8. **Open any test session DB.** The `validate_and_seed_lookup` helper in [schema/lookup.rs](../../src/crates/primer-storage/src/schema/lookup.rs), called from the store's `open()`, walks `PedagogicalIntent::ALL` on every `open()`; once steps 2-4 above are done, your new variant gets seeded automatically. No migration step required.
