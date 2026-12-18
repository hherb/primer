# Architecture overview

## The central design principle

Trait-based hardware abstraction. Backend selection is a runtime config choice, not a code change. This is what allows Phase 0 (cloud) to share code with Phase 1 (local NPU) and Phase 2 (voice).

Concretely: the pedagogical engine — the part that decides what the Primer says next, when to ask a Socratic question, when to suggest a break — never imports `reqwest`, never knows whether inference is happening on a cloud GPU or a local NPU, never cares whether speech is synthesized through Piper or skipped entirely. It talks to traits defined in `primer-core`, and at startup the wiring layer (`primer-engine`, shared by both the CLI and the GUI) wires concrete implementations into those slots. Swapping cloud Claude for a local llama.cpp build is a config flag, not a refactor. Adding a new speech engine means writing a new struct that implements `TextToSpeech` and registering it; nothing else changes.

This is the load-bearing decision in the codebase. Most other architectural choices follow from it.

## The crate graph

The workspace is fifteen crates (counting the sibling `primer-qnn-sys` FFI scaffold) organised in layers: two binaries at the top (`primer-cli`, the REPL, and `primer-gui`, the Tauri desktop app), a shared wiring layer (`primer-engine`) beside a pedagogical engine (`primer-pedagogy`), and a constellation of trait-implementing crates at the bottom that all depend on `primer-core` (which defines the shared traits and types).

Why does this matter to you? Because almost every contribution touches one of these crates, and the dependency arrows tell you what you can change in isolation and what ripples outward. A new inference backend is a self-contained PR inside `primer-inference`. A change to the `KnowledgeBase` trait signature, by contrast, ripples through every consumer. The diagram below is your map for the rest of this manual — subsequent chapters drill into individual crates, and each one assumes you know roughly where it sits.

> **Legend:** blue = trait/interface (defined in `primer-core`); green = concrete implementation. Subsequent chapters introduce amber (external boundary) and grey (stub / test-only) for diagrams that need them.

```mermaid
%%{init: {
  'theme': 'base',
  'themeVariables': {
    'fontSize': '16px',
    'fontFamily': 'system-ui, -apple-system, sans-serif',
    'primaryColor': '#1e3a5f',
    'primaryTextColor': '#ffffff',
    'primaryBorderColor': '#4a90d9',
    'lineColor': '#888888',
    'secondaryColor': '#2d5016',
    'tertiaryColor': '#5a3a1e'
  }
}}%%
graph LR
  classDef trait fill:#1e3a5f,stroke:#4a90d9,stroke-width:2px,color:#ffffff
  classDef impl  fill:#2d5016,stroke:#5cb85c,stroke-width:2px,color:#ffffff

  CLI[primer-cli]:::impl
  GUI[primer-gui]:::impl
  ENG[primer-engine]:::impl
  PED[primer-pedagogy]:::impl
  CORE[primer-core<br/>traits + types]:::trait
  INF[primer-inference]:::impl
  KB[primer-knowledge]:::impl
  STO[primer-storage]:::impl
  CLS[primer-classifier]:::impl
  EXT[primer-extractor]:::impl
  CMP[primer-comprehension]:::impl
  EMB[primer-embedding]:::impl
  KBL[primer-kb-load]:::impl
  SP[primer-speech]:::impl
  QNNSYS[primer-qnn-sys<br/>Genie FFI scaffold]:::impl

  CLI --> ENG
  GUI --> ENG
  CLI --> PED
  GUI --> PED
  CLI --> STO
  GUI --> STO
  CLI -.->|"speech feature"| SP
  GUI -.->|"speech feature"| SP
  ENG --> INF
  ENG --> KB
  ENG --> EMB
  ENG --> KBL
  ENG --> CLS
  ENG --> EXT
  ENG --> CMP
  PED --> CLS
  PED --> EXT
  PED --> CMP
  PED --> CORE
  KBL --> KB
  KBL --> EMB
  INF --> CORE
  KB --> CORE
  STO --> CORE
  CLS --> CORE
  EXT --> CORE
  CMP --> CORE
  EMB --> CORE
  KBL --> CORE
  SP --> CORE
  INF -.->|"qnn feature"| QNNSYS
```

ASCII fallback for environments where mermaid does not render:

```
primer-cli, primer-gui  →  primer-engine, primer-pedagogy, primer-storage (+ primer-speech with the `speech` feature)
primer-engine           →  primer-inference, primer-knowledge, primer-embedding, primer-kb-load, primer-classifier, primer-extractor, primer-comprehension
primer-pedagogy         →  primer-core, primer-classifier, primer-extractor, primer-comprehension
primer-kb-load          →  primer-knowledge, primer-embedding
every crate except primer-qnn-sys  →  primer-core

primer-qnn-sys (sibling — pulled into primer-inference behind the `qnn` cargo feature)
```

Both binaries go through `primer-engine` (the shared wiring layer), build the `DialogueManager` from `primer-pedagogy`, and open the session store from `primer-storage` themselves. They also list most concrete impl crates as direct dependencies so they can name settings and concrete types at startup; `primer-speech` is an optional dependency of both, pulled in only by a voice feature (`speech`, plus the GUI's `android-native`), so a default build compiles no audio stack. They never reach into an impl crate's internals; at runtime everything is used through the traits. `primer-engine` holds the construction helpers (backend selection, the knowledge-base open + seed + embed step, the analysis-subsystem builders, path resolution, learner reconciliation) so the CLI and the GUI build *identical* session stacks without copy-pasting setup code. The diagram leaves out dev-dependencies (several crates use `primer-storage` or `primer-embedding` only in tests).

The arrows point toward dependencies. `primer-core` is the hub: it defines `InferenceBackend`, `KnowledgeBase`, `SessionStore`, `LearnerStore`, `Embedder`, the speech traits, and the shared types they exchange (`Session`, `Turn`, `PedagogicalIntent`, `LearnerModel`, …). The one family of traits that lives elsewhere is the three analysis traits — `EngagementClassifier`, `ConceptExtractor`, `ComprehensionClassifier` — each defined in its own crate next to its implementations, which is why `primer-pedagogy` depends on those three crates. There is no path from `primer-core` back out to a concrete implementation, which is what keeps the abstraction honest.

> **Note:** `primer-qnn-sys` is a *sibling* crate, not part of the trait graph — it is the low-level `extern "C"` FFI scaffold for the Qualcomm Hexagon NPU (the six Genie C-API entry points the Primer needs). It is pulled into `primer-inference` only when the non-default `qnn` cargo feature is enabled, and is `target_os = "android"`-gated so a default desktop build never touches it.

## Crate-by-crate

| Crate | Owns | Chapter |
|---|---|---|
| `primer-core` | every trait + shared types + consts + i18n + retry | shared by all chapters |
| `primer-inference` | `InferenceBackend` impls (stub, cloud, ollama, openai-compat, llamacpp, qnn) + `FallbackBackend` + `RouterBackend` | [03](03-inference-and-pedagogy.md) |
| `primer-qnn-sys` | sibling Genie C-API FFI scaffold (Qualcomm NPU; `qnn` feature) | [03](03-inference-and-pedagogy.md) |
| `primer-pedagogy` | `DialogueManager`, `prompt_builder`, `decide_intent` | [03](03-inference-and-pedagogy.md) |
| `primer-engine` | shared wiring: backend construction + `BackendNotice`, analysis-subsystem builders, KB open/seed/embed (`open_prepared_kb`, the `~/.primer/kb/` cache), env-file loading, path resolution, learner reconciliation | [03](03-inference-and-pedagogy.md), [04](04-knowledge-and-retrieval.md) |
| `primer-knowledge` | `SqliteKnowledgeBase`, FTS5 + hybrid retrieval | [04](04-knowledge-and-retrieval.md) |
| `primer-embedding` | `Embedder` impls (stub, fastembed, ollama, openai-compat) | [04](04-knowledge-and-retrieval.md) |
| `primer-kb-load` | JSONL ingestion, auto-seed, `--reembed` | [04](04-knowledge-and-retrieval.md) |
| `primer-storage` | `SessionStore`, `LearnerStore`, schema migrations | [05](05-storage-and-sessions.md) |
| `primer-classifier` | engagement classifier | [06](06-classifiers-and-learner-model.md) |
| `primer-extractor` | concept extractor | [06](06-classifiers-and-learner-model.md) |
| `primer-comprehension` | comprehension classifier | [06](06-classifiers-and-learner-model.md) |
| `primer-speech` | VAD/STT/TTS impls (Silero, Whisper, Piper, Supertonic, macOS-native, Android-native) + the shared `voice_loop` state machine | [07](07-speech-and-voice-loop.md) |
| `primer-cli` | the REPL binary `primer` (and the `--speech` voice loop) | [03](03-inference-and-pedagogy.md), [08](08-testing-and-debugging.md) |
| `primer-gui` | the Tauri 2.x desktop app, also built as a Tauri-Android APK (session picker, streaming chat, settings, sidebar, voice mode) | [03](03-inference-and-pedagogy.md) |

A few orientation notes that the table can't carry on its own:

- **The binary is named `primer`, not `primer-cli`** — that's the crate name, but `[[bin]]` in `primer-cli/Cargo.toml` renames the produced executable. So `cargo run --bin primer` is correct. The crate is split by responsibility: `main.rs` wires the startup steps together, `cli.rs` holds the clap `Cli` struct, `setup/{inference,session,embedder}.rs` the three startup steps, `repl.rs` the text loop (including the `--verbose` lines), `interrupt.rs` the Ctrl+C handling, `operator_notes.rs` the stderr served-by and failing-subsystem lines, `cli_support.rs` the pure flag helpers, and `speech_loop/` the `--speech` glue.
- **`primer-engine` is the shared wiring layer, and both binaries go through it.** It owns backend construction, path resolution, and learner reconciliation, so `primer-cli` (the REPL) and `primer-gui` (the desktop app) construct *identical* session stacks without copy-pasting setup. A change to how a backend is built belongs here once, not in two places.
- **`primer-gui` is a fully working Tauri 2.x desktop app, not a scaffold.** (Older notes called it an "empty window" — that is stale.) It ships a launch session-picker, streaming chat, a settings modal, session persistence + resume, a pedagogy-signals + learner + turn-list sidebar, a responsive mobile layout, and voice mode behind `--features speech`. Backend and embedder parity with the CLI: `stub`/`cloud`/`ollama`/`openai-compat`/`deepseek`/`qnn`/`llamacpp` are all selectable from Settings, as are the fallback backend and router mode. The same crate builds as a Tauri-Android APK (with an Android-native voice path behind `android-native`).
- **`primer-pedagogy` holds the engine but knows nothing about HTTP, SQLite, or audio.** Its only internal dependencies are `primer-core` and the three analysis crates (for their traits); the inference backend, knowledge base, and stores all arrive as trait objects. You can read the whole thing without touching a single I/O dep.
- **`primer-inference` carries a roster of backends plus two decorators.** Concrete backends: `StubBackend`, `CloudBackend` (Anthropic), `OllamaBackend`, `OpenAiCompatBackend` (any OpenAI `/v1/chat/completions` server), `LlamaCppBackend` (in-process GGUF, `llamacpp` feature), and `QnnBackend` (Qualcomm Hexagon NPU, `qnn` feature; `RknnBackend` is still a TODO). Two decorators wrap a primary + secondary backend: `FallbackBackend` (opt-in local→cloud reliability) and `RouterBackend` (per-turn complexity/latency routing). Both report the *primary's* `name()` so context-budget detection stays correct.
- **The three "classifier" crates** (`primer-classifier`, `primer-extractor`, `primer-comprehension`) all share a structural pattern: a trait, an LLM-backed implementation that wraps `Arc<dyn InferenceBackend>`, and a stub for tests. They run *off* the main turn loop (spawned tasks, awaited at the start of the next turn), which is what keeps inference latency from compounding. They soft-fail — an error never reaches the child — but each one counts its failures in a row, and once one has failed three calls running, both binaries say so (a `Warning:` line from the CLI, a banner in the GUI). The dialogue manager keeps the same kind of count for a session store that keeps refusing saves.
- **`primer-storage` and `primer-knowledge` are deliberately separate.** Sessions (one DB per child, in `~/.primer/`) hold private learner data; the knowledge base holds the public RAG corpus. Privacy is the reason — see chapter 5.

## The five pedagogical principles

These are constraints on every change; if a change makes the Primer more answer-y or more engagement-maximising, it is wrong.

1. The Primer asks more questions than it answers; pure factual questions get a direct answer, then a Socratic pivot.
2. The Primer never tries to maximise engagement. It detects frustration/disengagement and offers breaks, scaffolding, or session close — never guilt.
3. All learner data is local; cloud inference sends turns per-request only.
4. Comprehension is verified through transfer questions, application, and contradiction probing — not assumed from a confident-sounding response.
5. When the child asserts a claim, the Primer asks how she knows or how she could check — it does not confirm or correct outright. A child who is told she is wrong learns to defend; a child who is asked how she knows learns to look again. This is routed deterministically via `PedagogicalIntent::ProbeReasoning` (a substantive declarative claim not yet at `Comprehension` depth) and stated in every prompt pack's core-principles list.

If a proposed change in code review feels off and you can't articulate why, check it against these five. They are not aspirational — they are encoded in the system prompt, in `decide_intent()`, in the retry budget, in the storage schema. Changes that quietly drift the product away from them are the most important ones to catch.

## Status

→ [README.md](../../README.md) for what works today.
→ [ROADMAP.md](../../ROADMAP.md) for the phase plan.
→ [primer_technical_spec.md](../../primer_technical_spec.md) for the long-form vision.
