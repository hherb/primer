# The Primer

<p align="center">
  <img src="assets/curious_childs_primer.png" alt="Primer logo" width="380">
</p>

A Socratic AI learning companion for children — inspired by the Young Lady's Illustrated Primer in Neal Stephenson's *The Diamond Age*.

The Primer doesn't teach by telling. It teaches by asking. When a child says "Why is the sky blue?", the Primer doesn't recite Rayleigh scattering — it asks "What colour does the sky turn at sunset? Why do you think it changes?" and walks the child toward discovering the answer themselves.

## Design Principles

- **The Primer can run on local hardware without internet dependence.**
 While the Primer can make use of cloud services (AI API, web search) it is designed to work autonomously and airgapped if that is the user's preference or no connectivity available

- **The Primer never gives a direct answer when it can ask a guiding question instead.** 
If the child asks a pure factual question ("How far is the moon?"), it answers directly, then pivots: "Now that you know it's 384,000 km — how long would it take to drive there?"

- **The Primer does not try to maximise engagement.** 
If a child wants to stop, the Primer says "That's enough for today" without guilt. It detects frustration and disengagement from response patterns and adjusts — offering scaffolding, suggesting a topic change, or closing the session.

- **Comprehension is verified, not assumed.** The Primer probes understanding through transfer questions ("Can you explain it to someone who's never heard of it?"), application challenges ("What would happen if gravity were twice as strong?"), and contradiction probing ("Someone told me plants eat soil — what would you say to them?").

- **When the child asserts a claim, the Primer asks how she knows — it does not confirm or correct outright.** A child who is told she is wrong learns to defend; a child who is asked how she knows learns to look again. A substantive declarative claim that the child has not yet shown deep understanding of routes deterministically to `PedagogicalIntent::ProbeReasoning`, so the Primer's next turn asks how she knows or how she could check, rather than rubber-stamping or overruling her.

- **Voice-first is a pedagogical choice, not a hardware constraint.** The Primer treats voice interaction as its primary interface. A screen is available for text, diagrams, and code — but it is never required, and for younger children (roughly under 8) it is actively undesirable. The research basis is strong: children who gesture while explaining concepts are significantly more likely to transfer learning to novel problems (Goldin-Meadow, 2009), and a voice-only device frees the child's body to move, gesture, and manipulate objects while thinking. Conversational speech also demands active construction — you cannot skim a conversation the way you can skim text — which produces exactly the kind of effortful cognitive processing that drives deep learning. Screen-based interaction, by contrast, pins attention to a visual surface and displaces the parent-child interaction that remains the most powerful learning environment available. The Primer should feel like a conversation with a thoughtful adult, not like an app.

- **All data is local.** 
The learner model (what the child knows, how deeply they understand it, what topics sustain their attention) never leaves the device without explicit parental consent. Cloud inference sends conversation turns per-request; nothing is stored server-side.


## Status

**Phase 0.1 done; Phase 0.2 done; Phase 0.3 done.** The trait architecture and module boundaries are in place, the text REPL and the desktop app hold real Socratic conversations against the Anthropic Claude API, the DeepSeek API, a local Ollama model, any OpenAI-compatible server, in-process llama.cpp, or (on Android) the Qualcomm NPU, a hand-drafted CC0 seed corpus plus a 35-article Simple-English-Wikipedia layer (CC-BY-SA-3.0) and a 66-article German Klexikon layer (CC-BY-SA-4.0) auto-load on a fresh KB (locale-keyed), the hybrid (BM25 + dense-vector) retrieval pipeline is wired through, and both BM25-only AND hybrid retrieval defaults have been tuned via diagnostic sweeps over the 91-passage English corpus (hybrid achieves 100% loose / 100% strict recall on all 91 benchmark queries / 24 strict-subset canonical mappings; the issue #45 paraphrase queries that remained after the initial closure have been closed by adding a `seed:en:flowers` passage and a stomach-growl sentence to `seed:en:digestion`).

**What works today:**

- **Streaming generation** — tokens arrive in the terminal as the model produces them.
- **Conversation persistence** — every turn writes through to a normalised SQLite store (one DB per child under `~/.primer/`, kept separate from the RAG corpus on privacy grounds). The CLI closes the session properly however it ends — a quit word (`quit`, `exit`, `bye`), end of input (Ctrl+D), or Ctrl+C — so the last exchange's analysis is saved too; a second Ctrl+C during that close exits at once.
- **Session resume by UUID** — `--resume <uuid>` picks up a past conversation; no greeting is emitted on resume.
- **Long-term memory** — once a conversation grows past the active context window, a rolling LLM-generated summary plus FTS5 retrieval over older turns are injected into the system prompt, so the chat-message timeline stays bounded but the model has access to the whole history.
- **Engagement classifier** — runs one model behind the chat (configurable via `--classifier-backend` / `--classifier-model`), persisting per-turn assessments to `turn_classifications` for cross-session analysis. The classifier, the concept extractor and the comprehension classifier never interrupt a conversation when they fail; if one fails three calls in a row (for example, its server is not running, or its model is too slow), the desktop app shows a notice and the CLI prints a `Warning:` (in text and `--speech` mode), because it is producing no usable results. The same notice appears when the session database refuses three saves in a row, of the conversation or of these results (for example, its file is read-only or the disk is full).
- **Concept extractor** — runs after each completed exchange (configurable via `--extractor-backend` / `--extractor-model`), extracts the topics the child surfaced and the topics the Primer introduced, and writes them atomically to `turn_concepts` while updating the in-memory learner model.
- **Comprehension classifier** — chained after the concept extractor (configurable via `--comprehension-backend` / `--comprehension-model`), assesses the depth of the child's understanding for each concept the exchange touched. Per-concept `{depth, confidence, evidence}` rows persist to `turn_comprehensions`; the in-memory `LearnerModel.concepts.depth` is promoted via monotonic max (threshold-gated, never demoted by a single weak exchange).
- **Spaced-repetition vocabulary review** — concepts the child has previously encountered are gently surfaced back into the conversation at expanding intervals (1d / 3d / 7d / 14d / 30d) via a Leitner-box scheduler driven by the existing comprehension classifier (no extra LLM call). Strong re-confirmation advances the box; an `Aware` reading or sub-confidence resets it. The Primer's system prompt receives a passive hint list — the LLM weaves words in only if topically relevant; no drilling, no quizzing. Configurable via `--vocab-max-per-prompt N` (default 4). Schema v7 persists `box_level` alongside the existing depth/confidence/last-encountered state.
- **Session break suggestions** — after a configurable wallclock interval (default 30 minutes), the Primer's next utterance is phrased as a gentle, in-character break suggestion. Cadence resets on each suggestion so nudges stay gentle and spaced. Engagement-state overrides win: a frustrated child past the threshold gets `Scaffolding` or `Encouragement`, not a break nudge. The Primer never enforces a session halt — children can keep going through any number of suggestions. Configurable via `--session-break-after-mins N`.
- **Hybrid retrieval (BM25 + dense vector)** — the knowledge base and the long-term-memory layer both run a lexical leg (FTS5/BM25) and a semantic leg (cosine over per-passage f32 vectors) in parallel and fuse the two ranked lists via Reciprocal Rank Fusion (`k = 60`). When no embedder is wired the path falls back to BM25-only — every consumer can call the hybrid API unconditionally. Embedder identity is recorded in a per-DB `embedding_models` lookup table; mismatched dim or unrecorded model is a hard error, preventing silent quality regressions when a user re-opens a DB with a different embedder. Default-on via `--embedder-backend` (feature-aware: `fastembed` on a default build, `none` on a `--no-default-features` build); `fastembed` uses BGE-M3 (1024-dim multilingual, ~570 MB downloaded on first run, falling back to BM25-only with a warning — and a banner in the desktop app — if the download fails). Pass `--embedder-backend none` for BM25-only. The `embedding` cargo feature is now in the default set for both `primer-cli` and `primer-gui`. Android ships BM25-only by guidance (issue #157).
- **Knowledge-base bootstrapping (Phase 0.2)** — three corpora ship in-repo and auto-load on a fresh KB, locale-keyed: (1) A hand-drafted CC0 seed corpus of 56 passages across all five planned clusters (space, body, how-things-work, life, earth/weather) at `data/seed/seed_passages.en.jsonl`. (2) A 35-article Simple English Wikipedia layer at `data/seed/wiki_passages.en.jsonl` (CC-BY-SA-3.0; physics fundamentals, chemistry, biology, earth science, health) covering concepts the seed corpus does not. (3) A 66-article German children's-wiki layer from [Klexikon](https://klexikon.zum.de/) at `data/seed/wiki_passages.de.jsonl` (CC-BY-SA-4.0) — auto-loads when the CLI is started with `--language de`. The Python ingestion pipeline at `data/ingest/` re-generates each wiki layer from its own hand-curated whitelist via a `WikiSource`-parameterised pipeline; Simple English uses the MediaWiki TextExtracts API while Klexikon uses `parse&prop=wikitext&section=0` + an in-house wikitext stripper because Klexikon's MediaWiki has no TextExtracts extension. See `data/ingest/README.md`. A standalone `primer-kb-load` binary supports JSONL ingestion and `--reembed` backfill for re-embedding passages under a new model. The retrieval-quality integration test exercises 91 canonical child queries across the English layers (with 24 strict-subset canonical-id mappings on top of loose-substring assertions) and pins production behaviour against regression in CI. A parallel German benchmark (31 child-style German queries, 25 strict canonical-id mappings against the Klexikon corpus) ships alongside as `tests/retrieval_quality_de.rs` + `tests/retrieval_quality_hybrid_de.rs`. 5 of those queries are stress paraphrases authored to use child-style vocabulary deliberately mis-aligned with the canonical article's lead — BM25 misses 3 of the 5, the dense leg lifts 1 of those 3 (`bauch komische geräusche` → `verdauung`), and the other 2 are documented corpus-coverage gaps (`gänsehaut` and `ebbe/flut` — Klexikon's `haut` article doesn't describe the goosebumps reflex, and its `mond` article doesn't discuss tides; no embedding can bridge content that isn't there). The 3 BM25 misses live in `KNOWN_FAILING_QUERIES_DE` and the 2 hybrid corpus gaps in `KNOWN_FAILING_QUERIES_DE_HYBRID`, both with documented rationales mirroring the EN issue #45 option-(b) resolution.
- **Tuned hybrid retrieval defaults via diagnostic sweeps over the 91-passage corpus** — a 24-cell `(top_k × min_score)` BM25 sweep at `src/crates/primer-kb-load/tests/retrieval_sweep.rs` selected production defaults `KB_FINAL_TOP_K = 5` and `KB_BM25_ONLY_MIN_SCORE = 0.5`. A 54-cell hybrid sweep at `src/crates/primer-kb-load/tests/retrieval_sweep_hybrid.rs` (`--features fastembed --ignored`) tuned `HybridParams::default()` to `(bm25_top_k=30, vector_top_k=30, final_top_k=5, rrf_k=60)`, achieving 100% loose / 100% strict recall on all 91 benchmark queries / 24 strict-subset canonical mappings, and lifting the BM25-only strict miss for "how does the sun shine" (former issue #42). All 4 paraphrase queries re-added in issue #45 are now satisfied by the hybrid path — 2 via the dense leg ("what is inside a tiny bug" → seed:en:insects, "why does the brain need oxygen from the lungs" → seed:en:brain) and 2 via the seed-corpus expansion landed in the issue #45 closure ("what makes my tummy growl when I am hungry" → seed:en:digestion (stomach-growl sentence added); "why do flowers smell nice" → seed:en:flowers (new hand-drafted passage)). `KNOWN_FAILING_QUERIES_HYBRID` is therefore empty; new entries should be investigated before adding. Both `RetrievalParams::default()` and `HybridParams::default()` read from a single source of truth in `primer_core::consts`, with drift-prevention tests pinning the alignment. The hybrid path's regression test (`retrieval_quality_hybrid.rs`) ships in two flavours — a structural always-built check using `StubEmbedder`, and a recall floor under `--features fastembed` against real BGE-M3. The defensive `KB_BM25_ONLY_MIN_SCORE = 0.5` floor (a no-op for recall on the current corpus) is itself defended by an `#[ignore]`'d tripwire diagnostic at `src/crates/primer-kb-load/tests/bm25_floor_tripwire.rs` — fires loudly if future corpus expansion dilutes BM25 scores enough that the floor would start filtering genuine top-K hits (former issue #44). Parallel German diagnostic sweeps (`tests/retrieval_sweep_de.rs`, `tests/retrieval_sweep_hybrid_de.rs`) measure the same grid against the 66-passage Klexikon corpus + 31-query German benchmark — production defaults clear all non-paraphrase queries; the 5 stress paraphrases (issue #64) are excluded from the regression assertions via the `KNOWN_FAILING_QUERIES_DE*` lists and serve as the documented BM25-vs-hybrid-lift demonstration plus 2 corpus-coverage gaps the dense leg cannot bridge.
- **Graceful inference-error handling** — typed `InferenceError` variants, bounded jittered retry on transient conditions (rate limits, 5xx, network flap), single i18n-ready render boundary. A child whose API key is wrong sees an actionable message instead of a raw 401.
- **Reasoning-token stripping** — chain-of-thought from reasoning-mode models (DeepSeek-R1, QwQ, Qwen3, Gemma4-thinking, …) is removed before it reaches a child. A stateful streaming filter in `primer-core` (robust to markers split across stream chunks) suppresses text between built-in marker pairs (`<think>…</think>`, Gemma4 `<|channel>…<channel|>`) in both the Ollama and OpenAI-compatible backends (and, because `generate()` aggregates the stream, in the classifier/extractor/comprehension subsystems too); `--reasoning-marker '<OPEN>' '</CLOSE>'` appends custom pairs. If a model reasons but produces no visible answer, the child sees a friendly localized "thinking problem, try again" (EN/DE/HI) instead of a blank turn. The GUI exposes the same custom markers in Settings → Inference backend (a "Reasoning markers" textarea, one `open close` pair per line, shown for the ollama / openai-compat backends).
- **Learner-model persistence** — profile, concept-mastery state, learning preferences, and latest engagement snapshot persist across sessions via a `LearnerStore` trait + schema v4. A returning child carries forward their identity and progress.
- **Voice round-trip POC** (`--speech`, behind a Cargo feature) — full LISTEN → THINK → SPEAK → LISTEN loop wired end-to-end: Silero VAD opens the mic, Whisper transcribes, the dialogue manager generates the response, Piper synthesises it phrase-by-phrase. No barge-in by design (the Primer never speaks over the child and the child never speaks over the Primer); cancel-on-resume preserves Socratic etiquette without freezing the loop. The reply is spoken as it is generated, starting with its first sentence. Common text the speech recogniser invents on silence ("Thank you.", `[BLANK_AUDIO]`, subtitle credits, German "Das war's.") is dropped before it becomes a turn, and so are whole sentences Whisper invents on background noise (it no longer retries a low-confidence guess at random, and drops a transcript whose confidence is below a fixed floor), so none of it enters the child's learning record. The trade-off: unclear speech that Whisper scores below the floor is dropped, and the child has to repeat it.
- **Desktop GUI (Tauri 2)** — a small native window (`primer-gui` crate) that exposes the Primer to non-CLI users (parents, older children, the developer during evaluation). Launch shows a session picker — past sessions for the configured learner, clickable to resume — alongside a "Start new session" button that opens a settings modal mirroring every CLI flag (backend, model, locale, embedder, classifier/extractor/comprehension subsystems, vocab and break tuning, persistence). Chat surface is markdown-rendered bubbles with streaming caret; a right-hand sidebar (collapsible, default-open on desktop; a slide-in overlay drawer on phone widths below 940px) surfaces the per-turn signals the engine produces (intent badge, engagement state with confidence bar, extractor-surfaced concepts split by speaker, per-concept comprehension depth) plus a longitudinal Learner panel (vocab review queue with Leitner-box dots, concept-depth distribution bar, recent-engagement strip) and a Session timeline with click-to-scroll to any past turn. Vanilla HTML/CSS/JS (no npm framework); the Tauri backend embeds a long-lived `DialogueManager` and streams response tokens via `primer://chunk` / `primer://turn_complete` events.
- **Multilingual prompt packs + preview-locale gate** — every user-facing string is keyed off a `Locale` enum; per-locale prompt packs (`prompts/en.toml`, `prompts/de.toml`, `prompts/hi.toml`) carry the system prompt, age-band language guidance, intent instructions, engagement notes, and voice-mode UI copy. English and German are production-ready; Hindi is in preview (machine-translated, awaiting native-speaker review). The preview gate is two firewalls: a closed `PackStatus` enum exposed via `[meta] status = "preview"` (loader emits a one-time `tracing::warn!`) and exclusion from `Locale::ALL` (CLI/GUI pickers iterate that slice, so end users don't see preview locales). Developers can still exercise a preview locale via `--language hi`. See [`docs/localisation/`](docs/localisation/) for the contributor manual and per-locale status pages.
- **OpenAI-compatible inference backend** — `OpenAiCompatBackend` speaks `/v1/chat/completions` with SSE streaming, error classification, and bounded jittered retry. Talks to any OpenAI-API-shaped server: oMLX, LM Studio, vLLM, llama.cpp `--server`, Together, Groq, OpenRouter. Unlocks ~20–40% throughput gains on Apple Silicon via MLX-native servers. See [docs/superpowers/specs/2026-05-15-openai-compat-backend-design.md](docs/superpowers/specs/2026-05-15-openai-compat-backend-design.md).
- **Voice mode in the desktop GUI** (Phase A — composer-zone widget) — header "Voice mode" toggle carries on the open conversation by voice, with the earlier turns still in the Primer's memory; ending voice mode returns to the session picker, where that session can be resumed. The composer area swaps to an animated state widget (mic-pulse on LISTEN, thinking-spin on LATENT_THINK, speaker-pulse on SPEAK); the transcript and the evaluation sidebar stay visible alongside. Belt-and-suspenders cancel/exit: Stop button, Esc key, "goodbye"/"bye primer"/"stop primer" voice keywords, and the header toggle itself. Stop and Esc silence a reply that is being spoken (after the sentence being synthesised at that moment) and go back to listening. Locale-default Whisper + Piper assets auto-download to `~/.cache/primer/models/` on first launch via a consent dialog (or `disable_auto_download` for strict-offline). State machine is the same `primer-speech::voice_loop` shared with the CLI's `--speech` mode — one source of truth for the no-barge-in invariants. The reply is spoken as it is generated: the first sentence plays about 1.2 s after the child stops talking instead of after the whole answer. Build with `cargo run -p primer-gui --features speech` and click "Voice mode" in the header. The big-central-ear/mouth child-facing visual is Phase B, a separate spec gated on voice-mode reliability validation.

**Phase 0.2 and Phase 0.3 are both complete, and Phase 1 (local inference) is largely landed.** Hybrid retrieval, the hand-drafted CC0 seed corpus across all five planned clusters, a 35-article Simple-English-Wikipedia layer (CC-BY-SA-3.0), and tuned BM25-only AND hybrid retrieval defaults all ship today. **Phase 1.1** added in-process llama.cpp inference (`LlamaCppBackend`, behind the non-default `llamacpp` feature; CPU + Metal/CUDA/Vulkan offload) and an opt-in local→cloud fallback (`FallbackBackend`, CLI + GUI). **Phase 1.2** brought the Primer's own `QnnBackend` to a full multi-turn conversation on a Snapdragon phone's Hexagon NPU (~25.7 tok/s on-device — see the NPU and on-device-status sections below). **Phase 1.3** added a per-turn hybrid inference router (`RouterBackend`, `--router-mode`). The inference layer also grew context-limit graceful recovery (a truncated reply from any of the five backends triggers a friendly apology + auto-retry). On speech, alongside Whisper + Piper a **macOS-native** path and a **macOS 26 SpeechAnalyzer** path both ship, and **Supertonic** multilingual TTS (incl. Hindi/Japanese) is wired with GUI asset auto-download. Still ahead (see [ROADMAP.md](ROADMAP.md)): accelerator benchmarking, ambient-noise/echo hardening, and the Phase 3 hardware enclosure.

**Validated platforms (2026-05-26):** Phase 0 text REPL runs end-to-end on a RedMagic 11 Pro (Snapdragon 8 Elite, 24 GB RAM) via Termux — cloud backend against Anthropic, session persistence, full classifier/extractor/comprehension chain. See [docs/devel/redmagic-termux-quickstart.md](docs/devel/redmagic-termux-quickstart.md). On-device Ollama at 4B Q4 on CPU is functionally correct but **too slow for conversational use** — the standalone-phone path is dependent on Phase 1.2 (`QnnBackend` for the Hexagon NPU).

**Android-native on-device voice POC (2026-06-19):** a full Socratic **voice turn** ran on the RedMagic inside the Tauri-Android APK — the child speaks, Android's on-device `SpeechRecognizer` transcribes, the 4B `QnnBackend` on the Hexagon NPU generates a Socratic reply, `TextToSpeech` speaks it, and the loop returns to listening. No `ort`/Whisper/Piper/cpal (the Android analogue of the macOS-native speech path); the fully-offline (airplane-mode) round-trip is proven. It is a **POC with known robustness follow-ups** (the on-device recognizer degrades under sustained reuse / on a connectivity toggle): the recreate-per-arm fix is now **device-confirmed** (#254 — 27 clean arm cycles, airplane-toggle recovery), and a residual silent-dead-recognizer wedge (#259, a fresh recognizer dying with `ERROR_SERVER_DISCONNECTED` and emitting nothing) is recovered by a 12 s liveness watchdog, also device-confirmed. A sustained 10-turn acceptance run is still pending (#260), so it is not yet a polished end-user feature. Build with `--features android-native` (+ `qnn` for the NPU). See [ROADMAP.md](ROADMAP.md) sub-project 6 and [docs/handoffs/](docs/handoffs/).

**NPU validated (2026-06-09):** the Qualcomm Genie/QNN inference pipeline was proven on the same RedMagic 11 Pro (SM8850 / Snapdragon 8 Elite Gen 5) — Qwen3-4B-Instruct-2507 (w4a16, 4096 ctx) runs on the Hexagon NPU at **~9.4 tok/s decode, ~190 ms time-to-first-token, ~57 °C peak** (NPU-confirmed). This is **Phase 1.2 step 1.2.0** (device-validation gate) **passed**, via the `chatapp_android` proxy. The Primer's *own* `QnnBackend` then **generated tokens on the Hexagon NPU on 2026-06-12** (PR #218) through the Android APK — see the on-device status section below. Full report: [docs/handoffs/2026-06-08-qnn-validation-chatapp.md](docs/handoffs/2026-06-08-qnn-validation-chatapp.md).

## Architecture

The codebase is a Rust workspace under `src/`, organised into fifteen crates. The core design principle is **trait-based hardware abstraction**: the pedagogical engine doesn't know or care whether it's talking to a local 7B model on a phone's NPU, llama.cpp on a laptop, or Claude over the network. Backend selection is a runtime config choice, not a code change.

```
src/
├── Cargo.toml                  # workspace root
└── crates/
    ├── primer-core/            # traits + shared types (everyone depends on this)
    ├── primer-inference/       # LLM backends (stub, cloud, ollama, openai-compat, llama.cpp, QNN; + fallback/router decorators; RKNN TODO)
    ├── primer-qnn-sys/         # Phase 1.2 FFI scaffold: dlopen + raw Genie C API decls (Android-only path)
    ├── primer-speech/          # VAD + STT + TTS backends (Silero, Whisper, Piper, cpal; macos-native: SFSpeechRecognizer + AVSpeechSynthesizer; macos-native-26: SpeechAnalyzer + AVSpeechSynthesizer)
    ├── primer-knowledge/       # SQLite FTS5 + dense-vector hybrid knowledge base
    ├── primer-storage/         # SQLite session + learner-model persistence
    ├── primer-classifier/      # per-turn engagement classifier (LLM-backed + stub)
    ├── primer-extractor/       # per-exchange concept extractor (LLM-backed + stub)
    ├── primer-comprehension/   # per-exchange comprehension classifier (LLM-backed + stub)
    ├── primer-embedding/       # embedder backends (stub, fastembed/BGE-M3, ollama, openai-compat)
    ├── primer-kb-load/         # JSONL ingestion + auto-seed-on-empty + --reembed backfill
    ├── primer-pedagogy/        # Socratic dialogue engine (prompt builder + dialogue manager)
    ├── primer-engine/          # shared wiring helpers (backend construction, path resolution)
    ├── primer-cli/             # text-mode REPL binary
    └── primer-gui/              # Tauri 2 desktop app (chat bubbles + settings modal + sidebar)
```

### primer-core

Defines the trait contracts that all backends implement:

- `InferenceBackend` — text generation (streaming and non-streaming)
- `KnowledgeBase` — passage retrieval with BM25 ranking + optional hybrid (BM25 + dense-vector RRF) when an `Embedder` is wired
- `Embedder` — text → fixed-dimension f32 vector for the dense-vector retrieval leg
- `VoiceActivityDetector` — frame-by-frame speech-vs-silence classification
- `SpeechToText` / `StreamingSpeechToText` — audio → text (one-shot or chunked)
- `TextToSpeech` / `StreamingTextToSpeech` — text → audio (one-shot or phrase-by-phrase)
- `SessionStore` / `LearnerStore` — conversation and learner-model persistence

All speech traits inherit from a small `Named` trait so a backend that implements both the one-shot and streaming variant of a trait writes its `name()` impl exactly once.

Also defines the learner model types: `LearnerProfile`, `ConceptState` (Bloom's taxonomy depth tracking), `EngagementState`, `LearningPreferences`, and the conversation types (`Session`, `Turn`, `PedagogicalIntent`).

### primer-inference

Six backends today, all implementing `InferenceBackend::generate_stream()`, plus two decorators that combine them:

- **StubBackend** — returns canned Socratic responses. No model, no network, no dependencies. Use this for developing and testing the dialogue engine.
- **CloudBackend** — streams from the Anthropic Messages API via SSE (`event:`/`data:` framing). Requires an API key.
- **OllamaBackend** — streams from a local Ollama server via NDJSON (one JSON object per `\n`-terminated line). Useful for prototype testing against real local models without integrating llama.cpp directly.
- **OpenAiCompatBackend** — streams from any server speaking the OpenAI `/v1/chat/completions` SSE format (oMLX, LM Studio, vLLM, llama.cpp `--server`, Together, Groq, OpenRouter). The `deepseek` backend is this backend pointed at the DeepSeek API (`DEEPSEEK_API_KEY`; default model `deepseek-flash`), with DeepSeek's thinking mode turned off so the small token budgets of the analysis calls are not spent on reasoning.

- **LlamaCppBackend** *(behind the non-default `llamacpp` cargo feature; `llamacpp-metal`/`-cuda`/`-vulkan` add GPU offload)* — embedded llama.cpp inference from a local GGUF via `llama-cpp-2`, fully in-process (no server). The CLI reuses `--model` as the GGUF path, with `--llamacpp-gpu-layers` / `--llamacpp-n-ctx` to tune offload and context. The GGUF's embedded chat template is applied at prompt time. Reasoning-token stripping runs over the raw token stream just like the other backends. A measurement-first throughput benchmark (`cargo run --example llamacpp_bench --features llamacpp -- --model <gguf>`) reports p50/p95 TTFT + mean/min tok/s; on-device numbers are still pending.

- **FallbackBackend** and **RouterBackend** (decorators) — an optional local→cloud fallback (`--fallback-backend cloud --fallback-model <id>`) keeps a session alive when a local backend is unavailable at startup or fails before streaming a turn; it is off by default so a local-only setup never silently uses the cloud. The router picks a leg per turn (see [Inference routing](#inference-routing-hybrid-local--cloud) below). Under either decorator the first leg gets one retry, not the full retry budget, so two failing legs do not stack their waits. The desktop GUI mirrors both (Settings → Inference backend → "Fallback backend" picker + "Fallback model" field, default "no fallback — local only"; and a "Routing mode" picker).

- **QnnBackend** *(behind the `qnn` cargo feature on `primer-inference`; wired into `primer-cli` behind matching `--features qnn`)* — Qualcomm Hexagon NPU via the Genie SDK, lazy-dlopened from `primer-qnn-sys`. Steps 1.2.2–1.2.5 of the Phase 1.2 plan land the safe wrapper, CLI wiring, and the 4K context budget: `primer-meta.json` parsing, chat-template renderer via `minijinja`, mutex-serialised `GenieDialog` session, ABI smoke check at construction, per-token streaming via a `Box::into_raw` C-ABI callback feeding an `mpsc` channel (the receiver is wrapped as a `TokenStream` and the `GenieDialog_query` call runs inside `tokio::task::spawn_blocking` so the runtime stays healthy under multi-second decode latencies), and `--backend qnn --qnn-bundle-dir <path>` on the REPL with env-var fallbacks (`PRIMER_QNN_BUNDLE_DIR`, `PRIMER_QNN_QAIRT_LIB_DIR`) and a startup warning when every subsystem (classifier / extractor / comprehension) inherits the NPU backend — that configuration serialises all background LLM work behind the chat turn through the dialog mutex. Step 1.2.5 adds a per-backend context budget: because the QnnBackend's `name()` begins `qnn:`, the dialogue manager automatically shrinks the recent-turn window (20 → 8) and the KB retrieval top-K (5 → 3), truncates each knowledge passage to its relevant lead, and assembles the system prompt under a hard token ceiling (the pure `primer-core::prompt_budget` helpers; the Socratic base prompt is never trimmed — lower-value optional sections drop first) so the prompt + reply fit the 2048-token Genie context the on-device cl2048 bundle runs. Construction's ABI smoke check is rendered through the chat template (not a raw `"."`) so the model emits its stop token promptly instead of running to context-full, and a `GenieDialog_query` "context limit exceeded" return (status 4) completes the turn with the streamed reply rather than dropping it (other non-success codes stay hard errors). **A context-limit truncation now surfaces as a general `FinishReason::Length` on the terminal stream chunk, which the dialogue manager turns into graceful recovery (issue #224):** it streams a locale-aware apology to the child ("…something just happened to my memory — let me try again") and auto-retries with a progressively smaller prompt (drop knowledge → drop long-term memory + shrink the recent-turn window), up to two retries, then soft-stops with a gentle cue. Only the final clean answer is persisted; the visible self-correction is deliberate — it models for the child that no source of answers is invariably right. **The `FinishReason::Length` signal is general and now has all five producers** (2026-06-15): besides QNN, the cloud backend maps Anthropic's `stop_reason: "max_tokens"` (threaded onto the terminal chunk by `AnthropicEventTranslator`, since Anthropic sends it in a separate `message_delta` event from the end-of-stream `message_stop`), Ollama maps `done_reason: "length"`, openai-compat maps `finish_reason: "length"`, and llamacpp reports `Length` when its `max_tokens`/context budget is exhausted without a natural stop (eos / matched stop sequence / consumer drop) — its `LlamaEngine::infer` seam returns a `FinishReason` so the backend stamps it on the terminal chunk (issue #238). Each maps via a small pure mapper or seam, so a `max_tokens`-truncated reply from any backend triggers the same notify-and-retry recovery, with no dialogue-manager change (the loop was already backend-agnostic). **Even a truncated reply that never escaped its `<think>` block recovers** (issue #241): the shared reasoning filter lets a terminal `Length` win over the usual `ReasoningWithoutAnswer` "thinking problem" outcome, so the retry-with-a-smaller-prompt can let the model finish its reasoning rather than giving up the turn (a clean, non-truncated all-reasoning reply still surfaces `ReasoningWithoutAnswer`, since a retry would not help). **The load-bearing on-device fix is a per-query `GenieDialog_reset`:** the Primer re-sends the whole prompt every query and one Genie dialog handle is shared by the chat turn *and* the three background subsystems (classifier / extractor / comprehension), so Genie would otherwise append every query to the same KV context and saturate the 2048-token window within a turn or two. The backend now resets the dialog before every query, keeping each query independent. Step 1.2.6 ships the device benchmark harness — `cargo run --release --example qnn_bench --features qnn` loops a 30-prompt Socratic corpus, measures TTFT and steady-state decode tok/s, samples `/sys/class/thermal`, and emits a pass/fail verdict against the targets (≥ 15 tok/s sustained decode, < 3 s TTFT, ≤ 70 °C); its aggregation logic is host-tested. **Because the standalone harness can't reach the Hexagon DSP from a sideloaded/Termux process on the target ROM (the FastRPC node is SELinux-gated to packaged apps), throughput is instead instrumented inside the APK:** `generate_stream` appends a per-turn JSONL line (TTFT, decode tok/s) to `<app_data>/.primer/qnn_metrics.jsonl` via the shared `bench::StreamTimer` (gated by `PRIMER_QNN_METRICS_PATH`, set by the GUI startup hook; read on-device via `run-as cat`). The file is **size-capped at 1 MiB with single-backup rotation** (on-disk footprint bounded at ~2× the cap) and **recording is opt-in** via Settings → Diagnostics — **OFF by default**, so a child's device records nothing unless a developer enables it (issue #228). **Measured 2026-06-15 (RedMagic 11 Pro, cl2048, 20 queries): decode 25.7 tok/s mean (min 25.0) — 1.7× the ≥15 target; TTFT p50 ≈ 0.78 s / p95 ≈ 2.6 s (max 2.93 s) — under the 3 s target; peak ~52 °C** — the first real numbers from the Primer's own `QnnBackend`, ~2.7× the chatapp-proxy placeholder (~9.4 tok/s). **Step 1.2.0 (the device-validation gate) PASSED on the RedMagic 11 Pro (SM8850) on 2026-06-09** via the `chatapp_android` proxy — Qwen3-4B on the Hexagon NPU at ~9.4 tok/s / ~190 ms TTFT / ~57 °C, NPU-confirmed (see [docs/handoffs/2026-06-08-qnn-validation-chatapp.md](docs/handoffs/2026-06-08-qnn-validation-chatapp.md)). So `primer-inference::qnn` is now validated to run on hardware. The Android APK (sub-projects 1–5) installs/boots/renders on the RedMagic and, as of 2026-06-12 (PR #218), **generates tokens on the Hexagon NPU** — the Phase 1.2 finish line. Reaching it cleared three DSP-bring-up blockers read behind generic statuses via the PR #217 log-to-file path: staging the coherent QAIRT `2.45.0.260326` **V81** HTP libs (the runtime detects the SM8850 as V81 and demands `libQnnHtpV81Stub.so`, overturning the earlier "v79 runs on this part" assumption); a `<uses-native-library libcdsprpc.so>` manifest declaration so API-31+ permits FastRPC's vendor lib; and `jniLibs.useLegacyPackaging = true` so the DSP skel extracts to a real file FastRPC can push (`extractNativeLibs` defaulted false). The later contiguous-DSP-memory blocker (the 4th weight-shared context binary's ~698 MB NSP buffers vs the free CMA) was resolved on 2026-06-14 by a 2048-context model re-export, and a full multi-turn conversation now runs on the NPU, stable across reboots. See the on-device status section below.

Future backends (not yet implemented): `RknnBackend` (Rockchip RK1828 NPU).

### Inference routing (hybrid local + cloud)

`--router-mode` chooses how turns are routed between your local `--backend` and
an optional cloud `--fallback-backend`:

- `local-only` (default) — **never** uses the cloud. The runtime works with zero
  network.
- `cloud-preferred` — always tries the cloud secondary first, falling back to
  local if it is unreachable.
- `hybrid` — routes routine turns to local and complex/knowledge-intensive turns
  (a struggling child, hard factual questions) to the stronger cloud model.

If one leg fails to build at startup, for example because the cloud API key is
missing, the Primer still starts on the other leg and tells you which one: a
`Warning:` line in the CLI, a banner in the desktop app. When the fallback
answers every turn because the primary could not start, the desktop sidebar
names the fallback.

During a session, every reply that the secondary backend served is marked,
whether the primary failed or the router sent the turn there on purpose: the
desktop app puts a small "via <backend>" pill beside the reply, and the CLI
prints a `Note:` line on stderr each time the serving backend changes. You
can see which recorded replies left the device. Text the secondary streamed
but that was not kept as the reply (a cut-off attempt before a retry, or a
reply that broke off mid-stream) gets no mark.

**For absolute privacy, do nothing:** leave `--router-mode` at its `local-only`
default and/or never provide an API key. With no API key the cloud leg cannot be
built, so even a mis-set `hybrid` degrades to local-only. Routing to the cloud
happens only when you explicitly choose `hybrid`/`cloud-preferred` AND configure
a cloud secondary — that choice is the consent.

In `hybrid` mode you can also add a **latency nudge**: pass
`--primary-ttft-budget-ms <ms>` (or set it in the GUI's Settings → Inference) and
when the local backend's recent time-to-first-token drifts above that budget,
borderline-complex turns are nudged to the cloud secondary. It is **off by
default** (no budget, no nudge) and is a *nudge*, not a switch — trivial turns
stay local even when the local model is slow, so the local backend keeps being
exercised and the latency estimate recovers on its own once it speeds back up.
Set the budget from your device's measured TTFT.

### primer-pedagogy

The Socratic engine — where the Primer's personality lives. Two modules:

- **prompt_builder** — constructs system prompts that vary by the child's age, engagement state, and what the dialogue manager wants to accomplish next (ask a guiding question, check comprehension, scaffold with an analogy, extend a concept, close the session).
- **dialogue_manager** — orchestrates the conversation loop: receive child input, decide pedagogical intent, retrieve knowledge, build prompt, generate response, update the learner model.

### primer-knowledge

SQLite-backed hybrid knowledge base. The lexical leg is FTS5 with BM25 ranking; the semantic leg is an in-Rust cosine over per-passage f32 vectors (1:1 with FTS5 `content_rowid`, BLOB column). When an `Embedder` is wired, `KnowledgeBase::retrieve_hybrid` runs both legs in parallel and fuses the ranked lists via Reciprocal Rank Fusion (`primer_core::rrf::fuse`, `k = 60`); when no embedder is wired, the same call falls back transparently to BM25-only. Tables are per-locale so BM25 statistics stay locale-pure and tokenizers can diverge per language. Schema v3 added an `embedding_models` lookup table that records `(model_name, dim)` on first vector write — subsequent writes that report a different dim under the same name fail loudly, so silently swapping embedders on an existing DB is impossible. Small talk ("good morning", "can we stop now") is kept from pulling in unrelated passages: the BM25-only path drops per-locale stopwords (data files at `src/crates/primer-core/stopwords/<pack_id>.txt`), and the hybrid path gates on the best passage cosine when the KB has stored vectors. The pedagogical engine uses retrieved passages to ground the LLM's responses in verified information.

### primer-embedding

Concrete `Embedder` backends. `StubEmbedder` (deterministic FNV+xorshift hash → L2-normalised f32 vector; default dim 384; model id `"stub-fxhash-v1"`) is always built and is the runtime fallback when a real-model download fails. Behind the `fastembed` cargo feature: `FastEmbedBackend` wraps `fastembed-rs` with BGE-M3 as the default model (1024-dim multilingual, ~570 MB int8 — covers EN/DE/JA/HI in one model so the initial test cohort never hits a model swap). Behind the `ollama` cargo feature: `OllamaEmbedder` calls `/api/embeddings`. Behind the `openai-compat` cargo feature: `OpenAiCompatEmbedder` calls `/v1/embeddings`, sending a whole batch in one request. All four implement the `Embedder` trait and report a stable model name for the per-DB identity check.

### primer-kb-load

JSONL ingestion + auto-seed-on-empty + `--reembed` backfill for the knowledge base. `load_jsonl(kb, path)` ingests passages (idempotent: skips unchanged ids; a passage edited under the same id replaces the stored one and is re-embedded, so corpus corrections reach an existing cache). The startup cache also drops passages removed from the corpus. `auto_seed_if_empty(kb, locale)` discovers every `*.<pack_id>.jsonl` file in the first seed directory found via `$PRIMER_SEED_DIR` → `$XDG_DATA_HOME/primer/seed/` → walking up from `CARGO_MANIFEST_DIR`, and loads them all on a freshly-empty KB (all files are parsed before any is written, so a malformed line leaves the KB as it was). At startup both binaries call `prepare_kb`, which seeds the KB and, when an embedder is wired, embeds every passage that lacks a vector. By default that KB is a per-model cache under `~/.primer/kb/`, so the corpus is embedded once rather than on every start, and the off-topic gate works out of the box. That first embed takes about a minute and a half on an M-series Mac; the desktop app shows its progress ("Preparing the knowledge library… 16 / 91") while it runs. `reembed_kb(kb, embedder, force, batch_size)` backfills embeddings for passages missing one, and errors (rather than under-embedding) if the embedder returns a short batch. `force` first clears the locale's vectors (and unregisters models no locale still uses), so every passage is re-embedded and a model can come back at a new dim — the path for swapping embedder models on an existing KB. A standalone binary `primer-kb-load --reembed --knowledge-db <path> --locale <pack>` is feature-gated on `fastembed`. A retrieval-quality integration test asserts that canonical child queries surface passages with the expected key terms — corpus edits that regress retrieval get caught in CI.

### primer-storage

SQLite-backed conversation + learner-model persistence. Every child turn, every Primer turn, and every `close_session` writes through to disk in an append-only schema (turn rowids stay stable across saves). Categorical text columns (`speaker`, `pedagogical_intent`, `concept`, engagement state, understanding depth) are normalised into integer-keyed lookup tables; the matching Rust enums are the canonical source of truth and the storage layer validates the on-disk lookup tables against them on every `open()` — drift is a hard error. Schema version 2 added rolling-summary fields on `sessions` and a `turn_text_fts` FTS5 virtual table for retrieval of older turns. Version 3 added `turn_classifications` for the engagement classifier. Version 4 added the `learners` table + `learner_concepts` junction (one row per child per concept with depth, confidence, encounter count, last-encountered timestamp, notes) plus a `LearnerStore` trait (`save_learner` / `load_learner`) — concepts are monotonic on disk (a concept dropped from the in-memory `Vec` survives, mirroring real cognition), and `INSERT … ON CONFLICT DO UPDATE` upserts avoid the cascade-wipe footgun. Each migration runs inside a single transaction so a partial failure rolls back to the pre-migration state. Adoption of an existing session's `learner_id` on first-run-after-upgrade is a CLI-level concern via `SessionStore::most_recent_session_learner_id`, not part of the migration. Later versions added comprehension assessments (v5), the learner's locale and each concept's language tag (v6), the Leitner `box_level` for vocabulary review (v7), per-turn embeddings for hybrid long-term-memory retrieval (v8), and a cascade on `turn_classifications` so a session can be deleted (v9, the current version). The session DB is intentionally separate from the RAG corpus on privacy grounds (different file, different lifecycle); older databases are migrated in place on first open.

### primer-classifier

Per-turn engagement classifier. The `EngagementClassifier` trait has two implementations: `LlmEngagementClassifier` (wraps any `InferenceBackend` and prompts it for a structured engagement assessment) and `StubEngagementClassifier` (deterministic, for tests). Soft-fail policy throughout — classifier errors never propagate up; they degrade to "unknown / low confidence" and the conversation continues. Classification of turn N runs on a separate model in the natural inter-turn pause; its result is applied at the start of turn N+1's intent decision. Every assessment is persisted to `turn_classifications` for cross-session analysis and future training data.

### primer-extractor

Per-exchange concept extractor. The `ConceptExtractor` trait mirrors `EngagementClassifier`: an LLM-backed implementation (`LlmConceptExtractor`) plus a stub. One LLM call per completed (child, primer) exchange returns the topics the child surfaced and the topics the Primer introduced as separate lists; both are persisted atomically into `turn_concepts` and merged into the in-memory `LearnerModel.concepts`. Same soft-fail policy as the classifier.

### primer-comprehension

Per-concept comprehension classifier. The `ComprehensionClassifier` trait mirrors `EngagementClassifier` and `ConceptExtractor`: an LLM-backed implementation (`LlmComprehensionClassifier`) plus a stub. After each completed exchange, the dialogue manager chains the comprehension classifier behind the concept extractor: the deduped union of `child_concepts ∪ primer_concepts` (capped at `max_concepts_per_call`) becomes the candidate set the comprehension classifier assesses. The classifier returns a JSON array of per-concept `{depth, confidence, evidence}` rows (depth values from the existing `UnderstandingDepth` enum: `Aware | Recall | Comprehension | Application | Analysis`), persisted atomically to schema-v5 `turn_comprehensions`. Above-threshold assessments promote the corresponding `LearnerModel.concepts.depth` via monotonic max — never demoted by a single weak exchange. Same soft-fail policy as the classifier and extractor.

### primer-speech

The voice pipeline. Stub backends are always available; real backends sit behind Cargo features:

- **Silero VAD** (`silero` feature) — frame-by-frame voice-activity detection over a 16 kHz capture stream.
- **Whisper STT** (`whisper` feature) — `whisper.cpp` GGML/GGUF model. Audio is buffered while the child speaks and decoded once at the end of the utterance, so a long question is never cut. Temperature retries are off and transcripts below a confidence floor are dropped, so background noise does not become an invented sentence.
- **Piper TTS** (`piper` feature) — neural text-to-speech, synthesising one phrase at a time (`PhraseSplitter` chunks the LLM stream on `. ! ?` boundaries) so the Primer can begin speaking before generation has fully finished.
- **cpal I/O** (`cpal` feature) — cross-platform mic capture + speaker playback, gated by an `is_speaking` flag so the Primer's own audio never leaks back through the mic.

Apple-platform alternatives sit behind two mutually-exclusive cargo features:

- **`macos-native`** — `SFSpeechRecognizer` for STT (with `requiresOnDeviceRecognition = true`; never falls back to network) and `AVSpeechSynthesizer.writeUtterance:toBufferCallback:` for phrase-by-phrase streaming TTS via `PhraseSplitter`. Silero stays as the VAD on this path because macOS-26-only `SpeechDetector` would break the macOS 13 floor. en-US + de-DE only — Hindi is deferred until Apple ships on-device `hi-IN`. PCM chunks stream into the speaker ringbuf as `AVSpeechSynthesizer` emits them, so audio begins playing while later phrases are still being synthesised. (PRs #95, #112, #122, #123.)
- **`macos-native-26`** — landed (PR #134, 2026-05-23). Replaces Whisper + Silero + ONNX runtime with `SpeechAnalyzer` + `SpeechTranscriber` + `SpeechDetector` via a Swift sidecar bridged through `swift-bridge`. Motivated by an empirical latency probe (PR #131): SpeechAnalyzer is ~100× faster to first partial (~30 ms vs ~3.8 s) and ~2× faster to final (~800 ms vs ~1.8 s) than Whisper `ggml-small.en` on macOS 26.5. Mutually exclusive with `macos-native` at compile time. en-US + de-DE only; Hindi `hi-IN` errors loudly at construction (not on-device for `SpeechTranscriber` yet).

- **`android-native`** — the Android analogue: the OS `SpeechRecognizer` (on-device) for STT and `TextToSpeech` for TTS via a Kotlin/JNI bridge, with VAD derived from the recogniser's events. No cpal, ONNX runtime, Whisper or Piper. Mutually exclusive with the two Apple features. A device-verified POC (see the Status section).

A vendored **Supertonic TTS** backend (PRs #127, #128) is selectable behind a `supertonic` feature. As of PR #175 it implements the `TextToSpeech` + `StreamingTextToSpeech` traits (`SupertonicTts`, one voice per instance like `PiperTts`, 44.1 kHz native output, streaming via `PhraseSplitter`); the #170 v2/v3 ONNX-compat spike passed (Piper-class CPU RTF, 32 languages incl. Hindi/Japanese). **Stage C wires it into the voice loop with STT and TTS fully decoupled:** the three voice-loop builders take an injected `Arc<dyn StreamingTextToSpeech>` so the synthesiser is a runtime choice independent of the STT. Pick it on the CLI with `--tts supertonic --supertonic-dir <onnx-dir> --supertonic-voice-style <voice_styles/F1.json>` (over Whisper STT — the Hindi/Japanese path Piper and AVSpeech can't provide), or in the GUI via Settings → Speech, which now offers **separate STT (Whisper / macOS Native) and TTS (Piper / Supertonic / macOS Native) dropdowns**, each disabled with a rebuild hint when its feature isn't compiled in. **Stage D adds GUI consent-gated auto-download** of the ~380 MB Supertonic bundle: one locale-independent multilingual model (six `onnx/` files + the default `F1` voice style, modelled as seven single-file download entries) lands in `~/.cache/primer/models/supertonic/`, reusing the same consent modal + resumable downloader as Piper/Whisper. The same change makes `disable_auto_download` actually enforced for every backend (it was stored but never read) — when set, starting voice mode with missing assets shows an "add paths in Settings → Speech" banner instead of offering a download. On the CLI, Supertonic asset paths are still supplied manually via `--tts supertonic --supertonic-dir <onnx-dir> --supertonic-voice-style <voice_styles/F1.json>`. Build with `--features supertonic` on either binary.

Two pure helper modules (`vad_debounce`, `phrase_split`) carry the streaming state machines so they can be unit-tested without any backend dep. The shared `voice_loop` state machine (LISTEN → LATENT_THINK → SPEAK) is used by both the CLI's `--speech` mode and the GUI's voice mode; it streams the reply into TTS from its first complete sentence, holding the mic open for at least 1.2 s after the child stops so a child who resumes speaking cancels the reply instead of being spoken over. The `--speech` flag in `primer-cli` is gated by a top-level `speech` feature that pulls all four. See the [Voice mode](#voice-mode-experimental-poc) section below for setup.

### primer-engine

Small internal library that holds the shared wiring helpers — `build_backend` / `build_main_backend` (with the opt-in fallback and router), `build_served_subsystems` (the classifier, extractor and comprehension builders, on whichever leg actually serves), the three embedder builders, `resolve_session_db_path`, `resolve_knowledge_db` + `open_prepared_kb` (the per-model knowledge cache), learner reconciliation, locale-mismatch guards, and the operator-facing notice text (`BackendNotice`, `subsystem_failure_notice`). Both `primer-cli` and `primer-gui` import them so the REPL and the desktop app construct identical session stacks without copy-pasting setup code. Behaviour-neutral by design — the engine doesn't add policy, only shares plumbing.

### primer-cli

A text-mode REPL for developing and testing the dialogue without any hardware. This is the primary development interface for now. With `--features speech` it gains a `--speech` flag that swaps the text REPL for a voice loop driven by `primer-speech`. Operator messages go to stderr so stdout stays the conversation: a `Warning:` when a backend leg could not start or an analysis subsystem (or the session database) keeps failing, and a `Note:` when the backend serving the replies changes.

### primer-gui

A Tauri 2 desktop app that exposes the Primer to non-CLI users. Backend is Rust (embeds a long-lived `DialogueManager` via `primer-engine`'s wiring helpers; streams response tokens to the frontend through `primer://chunk` / `primer://turn_complete` events; persists settings to `~/.primer/gui-config.json` with mode 0600 so an inline API key can live there safely). Frontend is vanilla HTML/CSS/JS in Tauri's WebView — no npm framework. Three surfaces: a session picker at launch (lists past sessions for the configured learner; click to resume by UUID), a chat window with markdown-rendered bubbles + cancel-mid-stream, and a settings modal mirroring every CLI flag with two save modes ("Save & start new session" vs. "Save (next session only)"). A collapsible right-hand sidebar surfaces the same per-turn signals the CLI's `--verbose` flag prints, plus a longitudinal Learner panel (vocab review queue with Leitner-box dots, concept-depth distribution, recent-engagement strip) and a Session timeline with click-to-scroll to any past turn. Voice mode is built with `--features speech` (see the voice-mode bullet above).

## Building

Requires Rust 1.100+ (edition 2024). No system dependencies for the default build — SQLite is bundled, TLS uses rustls. The `--speech` voice loop additionally needs system `espeak-ng` (see [Voice mode](#voice-mode-experimental-poc)); the desktop GUI needs the platform's standard WebView (already present on macOS and Windows; on Debian/Ubuntu run `apt install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev`).

```bash
cd src
cargo build
```

## Running

### Stub mode (no model, no API key needed)

```bash
cargo run --bin primer
```

The stub backend returns canned Socratic responses. Useful for testing the dialogue flow, the learner model updates, and the pedagogical intent decisions without any model.

### Cloud mode (Anthropic Claude)

```bash
cargo run --bin primer -- --backend cloud --name Binti --age 8
# uses ANTHROPIC_API_KEY from the environment
```

Or override the model:

```bash
cargo run --bin primer -- --backend cloud --model claude-opus-4-7 --name Binti --age 8
```

### Ollama mode (local model via Ollama)

```bash
cargo run --bin primer -- --backend ollama --model llama3.2 --name Binti --age 8
# defaults to http://localhost:11434; override with --ollama-url
```

`--model` is required for ollama (e.g. `llama3.2`, `qwen2.5:7b`). The model must already be pulled (`ollama pull llama3.2`).

### Desktop GUI mode

A native window with chat bubbles, a session picker on launch, a settings modal mirroring every CLI flag, and a collapsible sidebar showing the pedagogical signals the engine produces per turn (intent, engagement, concepts, comprehension, vocab review queue). Aimed at parents and older children who want to evaluate or monitor the system without touching the CLI.

```bash
cargo run --bin primer-gui
```

Settings persist to `~/.primer/gui-config.json` (mode 0600). The first launch ships with the stub backend so you can click through the surface without an API key; pick **Settings** in the launch picker to switch to cloud or ollama and then **Save & start new session**. Sessions persist to the same per-learner SQLite file the CLI uses (`~/.primer/<slugified-name>.db`), so the GUI and the CLI share data — a session started in either can be resumed in the other. The desktop app also writes its diagnostic log to `~/.primer/logs/gui.log` (useful when it was launched from the Dock or Finder, which hides terminal output). On macOS and Linux both binaries keep `~/.primer/` itself owner-only (mode 0700, tightened on the next session start for older installs), so other logins on a shared computer cannot read a child's transcripts.

### Voice mode (experimental POC)

The voice loop is gated by the `speech` Cargo feature on `primer-cli`, so default builds stay light:

```bash
cargo build --features primer-cli/speech
```

System prerequisite: **espeak-ng** must be installed for Piper to phonemise text. The bundled `espeak-rs` ships an incomplete subset that fails on most voices.

```bash
# macOS
brew install espeak-ng
# Debian / Ubuntu
sudo apt install espeak-ng-data
```

Then download a whisper.cpp model and a Piper voice (the matching `.onnx` and `.onnx.json` sidecar):

```bash
cargo run --features primer-cli/speech --bin primer -- \
    --backend cloud --name Binti --age 8 \
    --speech \
    --whisper-model ~/models/ggml-small.en.bin \
    --voice-onnx ~/models/voices/en_GB-alba-medium.onnx \
    --voice-config ~/models/voices/en_GB-alba-medium.onnx.json \
    --voice en_GB-alba-medium
```

`--voice` is the `VoiceProfile.model_id` and **must** match the file stem of `--voice-onnx` — Piper rejects mismatches at session open. Piper voices are at <https://huggingface.co/rhasspy/piper-voices>; whisper.cpp models are at <https://huggingface.co/ggerganov/whisper.cpp>.

Build with `~/.cargo/bin/cargo` rather than a Homebrew rust if both are on `PATH` — silero requires a recent rustc that the project's `rust-toolchain.toml` pins, and Homebrew's older toolchain will fail to compile. The first build downloads ONNX Runtime via `ort`'s `download-binaries` feature; subsequent builds are cached.

This is a working POC, not production-grade. Latency, voice quality, and edge-case handling are all under active iteration.

### Configuring secrets

Both `.env` (project-local) and `~/.primer_env` (user-global) are auto-loaded at startup by the CLI and the desktop GUI. `~/.primer_env` is the reliable choice for the GUI, since an app launched from the Dock has no project working directory. Drop your `ANTHROPIC_API_KEY` into either:

```
ANTHROPIC_API_KEY=sk-ant-...
```

Project-local `.env` wins over the home file. Both are gitignored. See `.env.example` for the format.

### CLI options

```
--backend <stub|cloud|ollama|openai-compat|deepseek|qnn|llamacpp>
                                Inference backend (default: stub). qnn needs a
                                --features qnn build (Android NPU); llamacpp a
                                --features llamacpp* build.
--model <id>                    Model id (cloud default: claude-sonnet-4-6;
                                deepseek default: deepseek-flash; required for
                                ollama and openai-compat; the .gguf path for
                                llamacpp; ignored for qnn)
--ollama-url <url>              Ollama server URL (default: http://localhost:11434)
--openai-compat-url <url>       OpenAI-compatible server URL
                                (default: http://localhost:8000; or env OPENAI_COMPAT_URL).
                                Works with oMLX, LM Studio, vLLM, llama.cpp --server,
                                Together, Groq, OpenRouter.
--openai-compat-api-key <key>   Bearer token for the OpenAI-compatible server
                                (or env OPENAI_COMPAT_API_KEY). Optional for local
                                servers; required for remote providers.
--deepseek-api-key <key>        DeepSeek API key (or env DEEPSEEK_API_KEY)
--name <name>                   Child's name for the learner profile (default: Explorer)
--age <age>                     Child's age in years (default: 8)
--language <pack_id>            Locale pack (default: en; de is also stable, hi is a
                                preview). Stored with the learner; a resumed or
                                returning learner keeps the stored locale.
--languages <csv>               Preferred content languages, ISO 639-1, in order
                                (e.g. de,en). Stored with the learner; not yet used.
--knowledge-db <path>           Path to SQLite knowledge base (default: with an embedder,
                                an embedded cache under ~/.primer/kb/, one per model and
                                seed-corpus folder — the first run embeds the corpus,
                                which can take a few minutes, unless a cache for the same
                                model exists to start from; the folder is safe to delete;
                                without an embedder, in-memory)
--session-db <path>             Path to SQLite session store
                                (default: ~/.primer/<slugified-name>.db, created if missing)
--resume <uuid>                 Resume a past session by UUID. Reads from --session-db; errors if
                                the file or the id is missing. No greeting is emitted on resume.
--no-persist                    Run in-memory only — nothing is written to disk and the conversation
                                evaporates on exit. Mutually exclusive with --resume and --session-db.
--api-key <key>                 Anthropic API key (or set ANTHROPIC_API_KEY)
--fallback-backend <name>       Secondary backend used when the primary is unavailable
                                (e.g. cloud). Off by default — local-only unless you
                                opt in. Required when --router-mode is not local-only.
--fallback-model <id>           Model for the fallback backend (cloud default:
                                claude-sonnet-4-6; deepseek default: deepseek-flash;
                                required for ollama/openai-compat).
--router-mode <mode>            Per-turn routing policy: local-only (default, never
                                touches the cloud), cloud-preferred (cloud first, local
                                fallback), or hybrid (local for routine turns, cloud for
                                complex/knowledge-intensive turns). Requires
                                --fallback-backend when not local-only.
--primary-ttft-budget-ms <ms>   Latency nudge for hybrid routing (off by default).
                                When the local primary's recent time-to-first-token
                                exceeds this, borderline-complex turns are nudged to
                                the fallback. Set from your device's measured TTFT.
--classifier-backend <name>     Backend for the engagement classifier (default: same as --backend;
                                pass `stub` to force deterministic empty assessments).
--classifier-model <id>         Model for the engagement classifier (default: same as --model).
--classifier-timeout-ms <ms>    Bounded wait for the previous turn's classification before the next
                                intent decision (default: 3000ms).
--extractor-backend <name>      Backend for the concept extractor (default: same as --backend).
--extractor-model <id>          Model for the concept extractor (default: same as --model). Useful
                                for haiku-as-extractor + sonnet-as-chat on bigger machines.
--extractor-timeout-ms <ms>     Bounded wait for the previous turn's extraction (default: 5000ms).
--comprehension-backend <name>  Backend for the comprehension classifier (default: same as --backend).
--comprehension-model <id>      Model for the comprehension classifier (default: same as --model).
--comprehension-timeout-ms <ms> Bounded wait for the previous turn's comprehension assessment,
                                on top of the extractor's (default: 5000ms).
--reasoning-marker <OPEN> <CLOSE>
                                Extra reasoning-marker pair to strip from model output
                                (repeatable; ollama / openai-compat / deepseek).
--verbose                       Print pedagogical decisions ([intent], [classifier], [extractor],
                                [comprehension]) to stderr alongside the conversation. Stdout
                                stays clean.
--vocab-max-per-prompt N        Most overdue vocabulary concepts to hint per turn (default 4;
                                must be ≥1).
--session-break-after-mins N    Minutes between break-suggestion nudges (default 30; must be ≥1).
--embedder-backend <name>       Embedder backend for hybrid retrieval:
                                none|stub|fastembed|ollama|openai-compat
                                (default: fastembed on a default build = hybrid; none on a
                                --no-default-features build = BM25-only). `stub`
                                is for testing the hybrid pipeline only; `fastembed` ships in the
                                default `embedding` feature (downloads BGE-M3, ~570 MB on first
                                run); `ollama` requires --features primer-cli/ollama-embedding;
                                `openai-compat` requires --features primer-cli/openai-compat-embedding.
--embedder-model <id>           Embedder model name. Defaults: `bge-m3` for fastembed,
                                `nomic-embed-text` for ollama.
--embedder-ollama-url <url>     Ollama endpoint for `--embedder-backend ollama`
                                (default: http://localhost:11434).
--embedder-openai-compat-url <url>
                                OpenAI-compatible /v1/embeddings endpoint
                                (falls back to --openai-compat-url).
--embedder-openai-compat-model <name>
                                Required when --embedder-backend openai-compat.
```

Type `quit`, `exit` or `bye` to end a text session (Ctrl+D or Ctrl+C work too; each closes the session cleanly).

QNN flags (only with `--features qnn`): `--qnn-bundle-dir <dir>` (or env `PRIMER_QNN_BUNDLE_DIR`) and `--qnn-qairt-lib-dir <dir>` (or env `PRIMER_QNN_QAIRT_LIB_DIR`). llama.cpp flags (only with a `--features llamacpp*` build): `--llamacpp-gpu-layers <N>` and `--llamacpp-n-ctx <N>`.

Voice-mode flags (only when built with `--features primer-cli/speech`):

```
--speech                        Run the voice REPL instead of the text REPL. On the
                                whisper+piper build (the default speech path) requires
                                --whisper-model, --voice-onnx, --voice-config. On the
                                macOS-native build (--features speech,macos-native on
                                macOS) those three flags are not declared at all —
                                SFSpeechRecognizer + AVSpeechSynthesizer replace them.
--whisper-model <path>          Path to the whisper.cpp GGML/GGUF model file
                                (e.g. ~/models/ggml-small.en.bin). Not present on
                                the macOS-native build.
--voice-onnx <path>             Path to the Piper voice ONNX file
                                (e.g. ~/models/voices/en_GB-alba-medium.onnx). Not
                                present on the macOS-native build.
--voice-config <path>           Path to the matching Piper voice JSON sidecar
                                (e.g. ~/models/voices/en_GB-alba-medium.onnx.json).
                                Not present on the macOS-native build.
--voice <id>                    VoiceProfile.model_id; must match the file stem of
                                --voice-onnx (default: en_GB-alba-medium). Not
                                present on the macOS-native build.
--tts <piper|supertonic>        Voice-mode TTS backend (default: piper). On the
                                whisper+piper build only. supertonic needs
                                --features supertonic at build time plus
                                --supertonic-dir and --supertonic-voice-style.
--supertonic-dir <dir>          Supertonic onnx/ asset directory. Required when
                                --tts supertonic.
--supertonic-voice-style <file> Supertonic voice-style JSON (e.g.
                                voice_styles/F1.json). Required when --tts supertonic.
--mic-silence-ms <ms>           Override Silero's min_silence_ms (default: 600,
                                bounded to [50, 5000]). Used on both speech builds —
                                Silero remains the VAD on macOS-native too.
```

In voice mode, say "goodbye", "bye primer" or "stop primer" (German: "tschüss", "auf Wiedersehen") or press Ctrl+C to end the session; the session is closed and saved either way.

### Resuming a past session

Sessions are persisted automatically. To pick one up later, copy its UUID out of the session DB and pass it via `--resume`:

```bash
sqlite3 ~/.primer/explorer.db 'SELECT id FROM sessions ORDER BY started_at DESC LIMIT 1;'
cargo run --bin primer -- --resume <uuid>
```

When the resumed session has more than `context_window_turns` (default 20) turns, the Primer maintains long-term memory in two complementary ways: a rolling LLM-generated summary (refreshed on resume only when the loaded one is stale, then every 20 further pre-window turns during active conversation) and FTS5-based retrieval of relevant older turns based on the current child input. Both are injected into the system prompt — the chat-message timeline the model sees stays equal to the last 20 turns, so context budget is bounded even across hours of conversation. (Small-context backends such as the Qualcomm NPU use an 8-turn window and a token-budgeted system prompt instead — see the QnnBackend note above.)

### macOS evaluation build

For evaluators on macOS 13.4+ who want zero external dependencies and the
fastest install path (set both engines to macOS Native in Settings → Speech):

```bash
cd src
~/.cargo/bin/cargo tauri build --features "primer-gui/speech primer-gui/macos-native"
```

See [docs/macos_native_speech.md](docs/macos_native_speech.md) for details.

### Android build

`primer-gui` has a Tauri-mobile scaffold (`gen/android`) that builds a debug
APK for `aarch64-linux-android` host-side — no device needed to build:

```bash
cd src/crates/primer-gui
~/.cargo/bin/cargo-tauri android build --apk --debug --target aarch64 -- --no-default-features
```

This is the **packaging path to the first on-device QNN NPU token** (the Hexagon
DSP grant only applies to a normally-launched app, not a sideload). Two flavours
build today:

- **BM25-only** (sub-project 1): the GUI, no NPU — the command above (~196 MB).
- **QNN-on-Android** (sub-project 2): add `--features qnn` to compile the
  Qualcomm NPU backend into the APK and bundle the 9 QAIRT / Genie runtime `.so`s
  into `lib/arm64-v8a/`. The libs are proprietary (Qualcomm licence) and
  git-ignored — stage them into `jniLibs/arm64-v8a` first (`adb pull` from the
  device staging area or copy from a QAIRT SDK; see the
  [jniLibs staging README](src/crates/primer-gui/gen/android/app/src/main/jniLibs/arm64-v8a/README.md)),
  then `… --target aarch64 -- --no-default-features --features qnn` produces a
  ~406 MB APK carrying the libs (verified 2026-06-11 with the v79 bundle staged
  from the RedMagic 11 Pro).

Both flavours stay BM25-only (no `fastembed`/`ort` on Android, per #157). Full
prerequisites, env, and the QNN build steps:
[docs/devel/android-build-quickstart.md](docs/devel/android-build-quickstart.md).

**On-device status (2026-06-12, RedMagic 11 Pro / SM8850).** The Primer's own
`QnnBackend` **generated tokens on the Hexagon NPU** — the Phase 1.2 finish line.
Qwen3-4B-w4a16 ran on the DSP and emitted logits/tokens, confirmed in
`genie.log` (`logcat` is dead on this ROM). Getting there cleared three
DSP-bring-up blockers, each read behind a generic status via the PR #217
log-to-file path (PR #218): (1) **missing V81 host stub** → `GenieDialog_create`
-1 — staged a coherent QAIRT `2.45.0.260326` V81 set (host stub + DSP skel +
matching `libGenie`/`libQnnHtp` from the *same* build, no version skew; the
no-login direct-download path is documented in the [jniLibs README](src/crates/primer-gui/gen/android/app/src/main/jniLibs/arm64-v8a/README.md));
(2) **`libcdsprpc.so` not found in namespace** → added a
`<uses-native-library>` declaration so API-31+ permits the public FastRPC vendor
lib; (3) **DSP skel had no real file to push** → `jniLibs.useLegacyPackaging =
true` extracts native libs to the real `nativeLibraryDir` that `ADSP_LIBRARY_PATH`
points at (default `extractNativeLibs=false` left the skel only inside the APK).
The model bundle must be staged into the app's *internal* storage
(`/data/user/0/<pkg>/files/qnn-bundle`) — Android scoped storage hides
`adb`-written `/sdcard/Android/data/<pkg>` files from the app.

**Update (2026-06-14): the CMA blocker is resolved and the Primer now generates
coherent replies on the NPU, stable across a reboot.** The original failure was
contiguous DSP memory — the 4K-context bundle's 4th weight-shared context binary
needed a ~698 MB NSP buffer that exceeded available CMA (~637 MB even right after
a reboot). The fix was a **memory-optimized model re-export at `--context-length
2048`** (a single value, so the cl3072/cl4096 graphs that drive the large buffers
are never generated — reducing the runtime config `size` can't help because Genie
initializes every graph baked into the binary). With the cl2048 bundle, all 4
context binaries load, all 8 graphs execute, and a real templated turn streams a
coherent multi-token reply on the Hexagon NPU.

**Update (2026-06-14, later): a full multi-turn Socratic conversation now runs on
the NPU — near-instant and stable across turns, with zero context overflow.** The
last 2K-context blocker was **not** prompt size but **Genie dialog-context
accumulation**: the Primer re-sends the whole prompt each query, and one Genie
dialog handle is shared by the chat turn *and* the three background subsystems
(classifier / extractor / comprehension), so Genie appended every query to the
same KV context and saturated the 2048-token window within a turn or two. The fix
is a per-query `GenieDialog_reset` (a symbol QAIRT 2.45's `libGenie.so` exports)
so each query starts from an empty context — verified on-device across a 3-turn
conversation with no "context limit exceeded" in `genie.log`. Shipped alongside it:
a small-context prompt budget (8-turn window, per-passage KB truncation, a
token-ceilinged system-prompt assembly that never trims the Socratic base), a
chat-templated construction smoke check, and graceful turn completion on a
context-limit return. The **responsive mobile GUI layout has since landed**: below
a 940px breakpoint the chat goes full-width, the evaluation sidebar becomes a
slide-in overlay drawer (backdrop tap / Esc to dismiss), and the header condenses
its action buttons to icons so nothing runs off-screen in portrait or landscape.
The drawer is now a proper modal for keyboard/assistive-tech users — opening moves
focus into it and closing restores it to the toggle, while the chat behind the dim
backdrop is made `inert` and scroll-locked. It is also announced as a
`role="dialog"` / `aria-modal="true"` and is a **strict focus trap**: every header
control except the close toggle is made `inert` while it is open, so `Tab` cycles
only within the drawer and its toggle (all mobile-only; desktop is unchanged). The
drawer also carries its own in-dialog close button (a sticky `×` inside the
`aria-modal` subtree) so a confined screen-reader user always has a reachable
dismiss control. Remaining: pedagogy/answer-quality tuning on the 4B NPU model.

## Building the macOS DMG

Produces a signed and notarized `.dmg` for the desktop GUI, ready to hand to evaluators with no Gatekeeper friction. Voice mode is included. It starts on Whisper + Piper, which downloads about 530 MB of speech models on first use; for voice without that download, set both engines to macOS Native in Settings → Speech. Apple Silicon and macOS 13.4 or later only.

**One-time prerequisites:**

- Install the Tauri 2 CLI:
  ```bash
  ~/.cargo/bin/cargo install tauri-cli --version "^2.0"
  ```
- A `Developer ID Application` certificate from the Apple Developer Program in your login keychain. Verify with `security find-identity -p codesigning -v` — you should see a line matching `Developer ID Application: <Your Name> (TEAMID)`. If missing, create at developer.apple.com → Certificates → + → Developer ID Application, then double-click the downloaded `.cer` to install.
- `espeak-ng` (`brew install espeak-ng`). The script copies its data into the app, so evaluators do not need it.
- Notarization credentials: either an Apple ID with an app-specific password (the simplest; see `scripts/apple-notarize-env.sh.example`), or an App Store Connect API key with the "Developer" role (re-use the one you already have for App Store submission if applicable). At appstoreconnect.apple.com → Users and Access → Keys → +; download the `.p8` file (you only get one chance) and note the Key ID and Issuer ID. Either export the three variables in your shell profile:
  ```bash
  export APPLE_API_ISSUER="<Issuer ID>"
  export APPLE_API_KEY="<Key ID>"
  export APPLE_API_KEY_PATH="$HOME/.appstoreconnect/AuthKey_XXXXXX.p8"
  ```
  or — easier — copy `scripts/apple-notarize-env.sh.example` to `scripts/apple-notarize-env.sh`, fill in one of its two sets of three values, comment out the other, and `scripts/build-dmg.sh` auto-sources it on every run. The real file is gitignored so your credentials never land in version control.

**Build:**
```bash
./scripts/build-dmg.sh
```

Output: `src/target/aarch64-apple-darwin/release/bundle/dmg/Primer_0.1.0_aarch64.dmg`. The script notarizes twice, first the app and then the DMG. Each typically takes 3–10 minutes, and the script blocks until both are stapled.

**Installing on an evaluator's Mac:** double-click the DMG, drag `Primer.app` to Applications, launch — no Gatekeeper warning expected. The notary stamp is stapled to both the app and the DMG, so Gatekeeper accepts it offline.

**Updating the app icon:** the source is [assets/curious_childs_primer_icon.png](assets/curious_childs_primer_icon.png). Regenerate the full set with:
```bash
cp assets/curious_childs_primer_icon.png src/crates/primer-gui/icons/source.png
cd src/crates/primer-gui
~/.cargo/bin/cargo tauri icon icons/source.png
```

## Contributing

**Developer manual:** see [docs/devel/](docs/devel/) for the full contributor manual — getting started, architecture, subsystem deep-dives, and how-to recipes (add a new backend, schema migration, locale, …).

## License

AGPL-3.0 — see [LICENSE](LICENSE).
