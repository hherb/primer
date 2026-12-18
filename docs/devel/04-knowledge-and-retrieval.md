# Knowledge and retrieval

This chapter is about how the Primer grounds its replies in real, attributed text. It covers the [KnowledgeBase](../../src/crates/primer-core/src/knowledge.rs) trait, the SQLite + FTS5 implementation, the lexical (BM25) and hybrid (BM25 + dense-vector RRF) retrieval paths, the [Embedder](../../src/crates/primer-core/src/embedder.rs) trait and its concrete backends, the multi-layer seed corpus that ships in the repo and how startup loads and embeds it (including the per-model KB cache under `~/.primer/kb/`), the stopword filter and off-topic gate that keep small talk from pulling in passages, and the locale-aware schema that lets every language live side-by-side without contaminating each other's BM25 statistics. Two recipes at the end show how to extend the seed corpus and how to add a brand-new locale.

If you already read chapter 3 on inference and pedagogy, the dialogue manager you saw there pulls retrieved passages into the system prompt before every turn — this chapter is the back half of that pipeline.

## The KnowledgeBase trait

Every retrieval surface the dialogue manager sees is one trait, defined in [knowledge.rs](../../src/crates/primer-core/src/knowledge.rs). The contract is small on purpose: backends decide how to store and rank passages, but the trait shape is fixed so the engine never knows whether it is talking to a SQLite FTS5 index, a future on-device vector store, or a stub.

```rust
// src/crates/primer-core/src/knowledge.rs
#[async_trait]
pub trait KnowledgeBase: Send + Sync {
    async fn retrieve(&self, query: &str, params: &RetrievalParams) -> Result<Vec<Passage>>;

    async fn retrieve_for_context(
        &self,
        conversation_summary: &str,
        params: &RetrievalParams,
    ) -> Result<Vec<Passage>> { /* default: delegates to retrieve */ }

    async fn upsert_source(&self, _source: &SourceMeta) -> Result<()> { /* default no-op */ }
    async fn list_sources(&self) -> Result<Vec<SourceMeta>> { /* default empty */ }

    async fn retrieve_hybrid(
        &self,
        query: &str,
        embedder: &dyn Embedder,
        params: &HybridParams,
    ) -> Result<Vec<Passage>> { /* default: BM25-only fallback */ }
}
```

A few details worth pinning down before you read further. `Passage` is `{ id, source, text, score }`, where `score` is "higher = more relevant" regardless of the underlying ranker — backends must normalise their internal scoring into that direction before returning. `SourceMeta` is the per-source attribution + licence record (`id`, `license`, `attribution`, `source_url`, `retrieved_at`, `parent_source_id`); a passage's `source` field is a logical foreign key into `SourceMeta::id`, and `parent_source_id` (added in schema v4) optionally points one source row at an umbrella source for aggregated attribution. `RetrievalParams` is BM25-shaped (`top_k`, `min_score`, `source_filter`); `HybridParams` adds the wider candidate pool (`bm25_top_k`, `vector_top_k`), the RRF constant (`rrf_k`), the returned count (`final_top_k`), and the optional off-topic gate (`min_top_cosine`, see [Hybrid retrieval](#hybrid-retrieval)). Both `Default` impls read from [consts::retrieval](../../src/crates/primer-core/src/consts/retrieval.rs) so any tuning change happens in one place.

> **Note:** `retrieve_hybrid` has a default trait impl that falls back to BM25-only, so a backend without vector support stays valid and any consumer can call it. The dialogue manager's choice is a runtime one, not a `cfg!` branch: with an embedder wired it calls `retrieve_hybrid`, without one it calls `retrieve` (see [Hybrid retrieval](#hybrid-retrieval)).

## SqliteKnowledgeBase schema

The concrete backend is [SqliteKnowledgeBase](../../src/crates/primer-knowledge/src/lib.rs), which uses SQLite FTS5 as its lexical index and stores per-passage `f32` vectors as BLOBs for the dense leg. It is locale-scoped: every locale gets its own pair of tables plus its own embedding store, so a German corpus and an English corpus can coexist in one file without polluting each other's term statistics.

For locale `<pack_id>` (e.g. `en`, `de`), the per-locale layout is:

- `passages_<pack_id>` — the FTS5 virtual table, used for BM25 ranking.
- `passages_<pack_id>_content` — the external-content storage table that backs the FTS5 index. The plan and some older comments call this `passages_<pack_id>_meta`; the actual table name in source is `_content`.
- `embeddings_<pack_id>` — one row per passage, keyed by the content row's `rowid` (`ON DELETE CASCADE`, so deleting or replacing a passage drops its vector), with the `f32` vector stored as a BLOB column plus a `model_id` foreign key.

Two cross-locale tables travel alongside:

- `sources` — licence + attribution metadata, keyed by source id. Populated lazily by `upsert_source`. As of schema v4 it carries a nullable self-referential `parent_source_id` foreign key (enforced — the connection runs with `foreign_keys=ON`) so many per-article rows (e.g. `wiki-simple:en:mercury`) can point at one shared umbrella row (`wiki-simple:en`) for a single aggregated "Powered by …" credit line. Hand-drafted CC0 seed rows and the umbrella rows themselves have `parent_source_id = None`.
- `embedding_models` — `(name, dim)` registry for every embedder ever seen on this DB. Mismatched dim under an existing name is a hard error rather than a silent fallback.

The schema is at [USER_VERSION](../../src/crates/primer-knowledge/src/schema.rs) `4`. Migrations layer additively, each idempotent and transaction-wrapped: v2 added `sources`; v3 added `embedding_models` and the per-locale `embeddings_<pack>` tables; v4 added the nullable `sources.parent_source_id` self-FK (the `ADD COLUMN` is guarded by a `pragma_table_info` check, so a fresh DB — which already gets the column from `create_sources_table` — no-ops it). Because the FK is enforced, the loader upserts umbrella (parent-less) rows before child rows. A pre-locale legacy `passages` table (from before the locale-aware refactor) is migrated into the requested locale's `passages_<pack>_content` pair on first open and the legacy table is dropped — the migration assumes the legacy corpus matches the locale being opened, which is the only sound assumption when locale wasn't tracked at write time.

To open a knowledge base, prefer the locale-explicit constructor:

```rust
use primer_core::i18n::Locale;
use primer_knowledge::SqliteKnowledgeBase;

let kb = SqliteKnowledgeBase::open_for_locale(path, Locale::English)?;
```

The shorter `SqliteKnowledgeBase::open(path)` exists for back-compat but is `#[deprecated]` — it silently routes a non-English corpus through the English-default migration path, which is exactly the bug class the deprecation message warns about.

> **Why:** Hot-path SQL is precomputed once per instance in the private `LocaleSql` struct (`LocaleSql::new(pack)`) and fed to `Connection::prepare_cached`, so the corpus-bootstrap loop (`insert_passage`, the embedded-insert path, `--reembed` upsert, `retrieve`, the vector k-NN scan) pays a statement-cache hash lookup per row, not a `format!` + FTS5/SQL re-parse. `LocaleSql` is the single source of truth for that per-row SQL; the one-shot schema/migration SQL stays inline next to its logic.

## BM25 ranking

SQLite FTS5 ranks results with BM25, which is the lexical-overlap baseline that has powered most search engines since the 1990s. One quirk worth knowing: FTS5 returns BM25 scores as **negative** numbers (more negative = more relevant), because internally the ranker is sorted ascending. The `KnowledgeBase` public API negates this when it builds a `Passage`, so callers always see "higher = more relevant" — the `score` field is monotonic in the natural sense. If you ever read raw `bm25(...)` values in a debugging session, remember the sign flip when comparing them to what the trait returns.

Child input is sanitised before it touches FTS5, by [sanitize_fts_phrase](../../src/crates/primer-core/src/fts_util.rs) — the one copy both this crate and the long-term-memory layer in `primer-storage` call (issue #378). Tokens are stripped of non-alphanumeric characters, then every surviving token is quoted and OR-joined. The FTS5 keywords `AND` / `OR` / `NOT` / `NEAR` are kept: quoted, they are plain terms, not operators, and children say "not" and "near" as content words (issue #309). An empty result short-circuits the query. BM25 + `LIMIT k` keeps the OR-join from producing noise.

### Stopwords

The OR-join has one weakness: small talk ("can we stop now") matches passages through its filler words. So BM25-only knowledge-base retrieval drops per-locale stopwords first (issue #386), through `sanitize_fts_phrase_excluding(query, |t| primer_core::stopwords::is_stopword(locale, t))`. The lists are data, one file per locale at [primer-core/stopwords/](../../src/crates/primer-core/stopwords/) (`en.txt`, `de.txt`, and an empty `hi.txt`), embedded with `include_str!`. They live in `primer-core` rather than in the prompt pack because `primer-knowledge` cannot depend on `primer-pedagogy`. Entries are in the punctuation-stripped form the sanitiser produces ("don't" is listed as "dont"), and the lookup folds case and diacritics the way the FTS5 `unicode61` tokenizer does, so a decomposed or typed "fur" matches "für"; `de.txt` also lists the `ae`/`oe`/`ue` spellings ("fuer") (issue #391).

Some words are deliberately *not* stopwords: `not`, `nicht`, `near` (issue #309), `how` (dropping it cost recall) and `ill` (it also means "sick"). Where stopwords are dropped:

- **BM25-only `retrieve`** — always.
- **The hybrid BM25 leg** — only when the vector leg is empty, so the result is BM25 alone. Beside a non-empty vector leg the stopwords are kept: there the off-topic defence is the cosine gate, and dropping them cost "what is inside a tiny bug" its `seed:en:insects` hit.
- **Long-term-memory turn retrieval** in `primer-storage` — never; a child's own turns are the corpus there.

On the BM25-only path this cut off-topic small talk that retrieves anything from 19 of 33 utterances to 10; the 10 that still match do so through content words ("good", "stop", "name", …) and are pinned both ways (they must still leak, so the list can't go stale) as `KNOWN_LEAKING_OFF_TOPIC_BM25` by [off_topic_bm25.rs](../../src/crates/primer-kb-load/tests/off_topic_bm25.rs).

## Hybrid retrieval

Lexical search is great when the child uses the corpus's own vocabulary and shaky when they don't. Hybrid retrieval addresses the second case by running a second leg over dense vectors — semantic similarity in an embedding space — and fusing both ranked lists.

`SqliteKnowledgeBase::retrieve_hybrid` (which forwards to `retrieve_hybrid_inner` in [retrieval.rs](../../src/crates/primer-knowledge/src/retrieval.rs)) does exactly that:

1. Validate the embedder against the DB's `embedding_models` registry (a registered model id at a different dim is a hard error).
2. Embed the query through the supplied [Embedder](../../src/crates/primer-core/src/embedder.rs) and run an in-Rust cosine scan over the stored vectors for that model, keeping the top `vector_top_k` (default 30). Non-finite cosines are skipped so the list stays best-first.
3. Apply the off-topic gate (below).
4. Run BM25 with `top_k = bm25_top_k` (default 30 — wider than what's ultimately returned, so the fusion stage has a candidate pool to work with). Stopwords are dropped only if the vector leg came back empty.
5. Fuse the two ranked lists via Reciprocal Rank Fusion (`primer_core::rrf::fuse(&[ranked_lists], k)`) with `rrf_k = 60` — the industry-standard default. Smaller values weight the very top of each list more heavily; larger values flatten the curve.
6. Apply `min_score` and `source_filter`, and return the top `final_top_k` (default 5).

`HybridParams::default()` reads from [consts::retrieval](../../src/crates/primer-core/src/consts/retrieval.rs); a `hybrid_default_mirrors_consts` test pins the alignment so a code reviewer doesn't have to chase two sources of truth.

> **Note:** Bumping the candidate pool sizes (`KB_BM25_TOP_K`, `KB_VECTOR_TOP_K`) is cheap — it only affects in-memory work, not what ends up in the prompt. Bumping `KB_FINAL_TOP_K` is what costs prompt tokens, because every returned passage is injected into the system prompt every turn.

The fallback story is important. The dialogue manager's [retrieve_knowledge](../../src/crates/primer-pedagogy/src/dialogue_manager/retrieval.rs) calls `retrieve_hybrid` when an `Embedder` is wired and plain `retrieve` (with `KB_BM25_ONLY_MIN_SCORE`) when none is (`--embedder-backend none`); a hybrid error is logged and falls back to that same BM25-only call. Separately, the trait's default `retrieve_hybrid` impl delegates to `retrieve` with `final_top_k` and `min_score`, so a knowledge base without vector support can still be handed an embedder.

### The off-topic gate

RRF always returns *something*, so before issue #307 small talk ("what is your name") injected the nearest-but-irrelevant passages into the prompt and inflated the router's `retrieved_passages` signal. `HybridParams.min_top_cosine` is a query-level gate: when the vector leg's best cosine is below it, hybrid retrieval returns nothing, BM25 hits included (on small talk those are stopword matches). Cosine scales are model-specific, so the dialogue manager sets it via `primer_core::knowledge::kb_query_gate_min_cosine(embedder.model_id())`: `Some(KB_QUERY_GATE_MIN_COSINE_BGE_M3 = 0.45)` for model id `bge-m3`, `None` for every other id (and in `HybridParams::default()`). The match is on the exact id string, so an ollama/openai-compat embedder whose model is literally named `bge-m3` inherits the fastembed calibration. A gated query logs at `tracing::debug!(target: "primer::retrieval")`.

Measured BGE-M3 best cosines are 0.473–0.772 on-topic and 0.365–0.473 off-topic. The ranges touch, so 0.45 keeps a recall margin and lets a few near-boundary utterances through; those are listed in `KNOWN_LEAKING_OFF_TOPIC` and pinned both ways by [off_topic_gate.rs](../../src/crates/primer-kb-load/tests/off_topic_gate.rs) (`--features fastembed`), whose `#[ignore]`'d `off_topic_gate_probe` re-measures the numbers when the corpus or model changes.

Two edge cases:

- **An empty vector leg is never gated.** With no stored vectors for this model (an explicit `--knowledge-db` nobody re-embedded, say), the result is BM25 alone, stopwords dropped.
- **A partly embedded KB (issue #389).** The cosine only judged passages that have a vector. When the gate fires, BM25 hits on passages *without* a vector survive as BM25-only results (stopwords dropped, `KB_BM25_ONLY_MIN_SCORE` floor), because `knn_scan` also returns the set of embedded ids. On a fully embedded KB that set covers everything and the result is empty.

BM25-only retrieval and the dialogue manager's hybrid-error fallback have no cosine gate; their off-topic defence is the [stopword filter](#stopwords). Long-term-memory turn retrieval ignores `min_top_cosine`.

## The Embedder trait

The dense leg requires a way to turn text into a fixed-dimension `f32` vector. That contract lives in [embedder.rs](../../src/crates/primer-core/src/embedder.rs):

```rust
// src/crates/primer-core/src/embedder.rs
#[async_trait]
pub trait Embedder: Named + Send + Sync {
    async fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>>;
    fn dim(&self) -> usize;
    fn model_id(&self) -> &str;
}
```

`Embedder` inherits from `Named`, which is the same single-source-of-truth `name()` trait that all the speech traits inherit from — backends never have to write `name()` twice. `model_id` is a stable identifier (e.g. `"bge-m3"`, `"stub-fxhash-v1"`) persisted alongside every stored vector so cross-model mixing is detectable at open time.

Four concrete impls live in [primer-embedding](../../src/crates/primer-embedding/src/lib.rs): `StubEmbedder` is always built; `FastEmbedBackend`, `OllamaEmbedder`, and `OpenAiCompatEmbedder` each sit behind their own Cargo feature.

> **Note:** The `--embedder-backend` runtime default (and the GUI's equivalent) is **feature-aware**: `fastembed` when the default `embedding` feature is compiled in (the default build), `none` on a `--no-default-features` build. This is the load-bearing trick that lets a flagless run do the right thing for whatever was compiled, without ever hard-failing. `none` is BM25-only; `stub` is for testing the hybrid pipeline structurally only.

### StubEmbedder

Always built, no feature flag. It hashes each input through FNV + xorshift to produce a deterministic, L2-normalised `f32` vector of configurable dimension (default 384). Model id is `"stub-fxhash-v1"`. This is the embedder every workspace test uses when it needs a non-trivial vector backend without a model download. See [stub.rs](../../src/crates/primer-embedding/src/stub.rs).

> **Gotcha:** `--embedder-backend stub` is for testing the hybrid pipeline structurally only. In production it dilutes BM25 with semantic noise from a hash function — two synonyms produce orthogonal vectors — and should never be the default. If you see suspicious recall behaviour, the first thing to check is which embedder is actually wired.

### FastEmbedBackend

Behind the `fastembed` feature. Wraps [fastembed-rs](https://github.com/Anush008/fastembed-rs) `5.7.0` to load BGE-M3, a 1024-dimensional multilingual embedding model that covers EN/DE/JA/HI in one binary so the initial test cohort never hits a model swap. The int8-quantised weights weigh in at about 570 MB. See [fastembed_backend.rs](../../src/crates/primer-embedding/src/fastembed_backend.rs).

> **Gotcha:** First-run BGE-M3 download is ~570 MB into `~/.cache/primer/models/` and uses the same `cdn.pyke.io` ONNX-runtime download as the speech feature. Construction failure falls back to BM25-only with a `tracing::warn!` — the conversation still works, which is strictly better than refusing to start. The desktop GUI also shows it as a persistent `#retrieval-notice-banner` (`SessionInfo.retrieval_notice`, issue #353); a configured `none` shows nothing. The desktop GUI also tees all `tracing` output into `~/.primer/logs/gui.log` (rotated to `gui.log.1` at startup past 5 MiB, issue #355), because a Dock/Finder launch discards stdout; Android keeps logcat.

### OllamaEmbedder

Behind the `ollama` feature. Calls the local Ollama daemon's `/api/embeddings` endpoint (default model `nomic-embed-text`, default URL `http://localhost:11434`), one input at a time. This is the developer-prototyping path — useful for trying out a different embedding model without rebuilding the binary, but not the recommended runtime backend because it adds a network hop in the hot path. See [ollama.rs](../../src/crates/primer-embedding/src/ollama.rs).

### OpenAiCompatEmbedder

Behind the `openai-compat` feature. Calls a server's `/v1/embeddings` endpoint with **native batch support** — it sends the full batch in a single request (unlike `OllamaEmbedder`, which loops one-at-a-time), and sorts the response by `index` to match input order since the spec allows out-of-order replies. Works with oMLX, LM Studio, vLLM, and remote providers. Dim-mismatch is a hard error, same as the others.

> **Gotcha:** The `embedding` and `speech` cargo features both pin `ort = "=2.0.0-rc.10"`. Bumping fastembed past `5.7.0` will break the speech build until the vendored silero/whisper/piper crates get rc.11+ patches. The two feature stacks share an ort version by load-bearing constraint, not by accident.

> **Why:** Mismatched embedding dim under an existing `model_id` is a hard error in both `primer-knowledge` (schema v3) and `primer-storage` (schema v8). Silent fallback would invisibly degrade retrieval; the loud failure is the single mechanism that prevents that bug class. To deliberately swap models on an existing knowledge-base file, run `primer-kb-load --reembed --force --knowledge-db <path> --locale <pack>`: `--force` first calls `SqliteKnowledgeBase::clear_embeddings`, which deletes the locale's vectors and unregisters every `embedding_models` row no locale still uses, in one transaction, so the model can re-register at a new dim (issue #377). The startup cache (next section) does the same on its own when the wired model's id is registered at a different dim.

## Startup: seeding, embedding, and the KB cache

A fresh KB starts empty. Rather than ask every contributor to populate one by hand, startup fills it from the seed corpus that ships in the repo and, when an embedder is wired, gives every passage a vector. Both binaries do this through one helper, [primer_engine::open_prepared_kb](../../src/crates/primer-engine/src/knowledge.rs) (issue #395), so the policy lives in one tested place; each binary keeps only its own UX.

### Where the KB lives

[primer_engine::resolve_knowledge_db](../../src/crates/primer-engine/src/paths.rs) picks one of three `KnowledgeDb` variants, and the variant decides how startup prepares it:

- **`Explicit(path)`** — an explicit `--knowledge-db` always wins. It is seeded only when empty and never embedded at startup; the user manages its vectors with `primer-kb-load --reembed`.
- **`Cache(path)`** — the default with an embedder wired, a home directory, and persistence on (issues #388, #401): `~/.primer/kb/<slug(model_id)>-<hash>.db`, where `<hash>` is the FNV-1a-64 hex of the canonicalised seed-corpus folder (`primer_engine::seed_corpus_dir`), or `~/.primer/kb/<slug(model_id)>.db` when no seed file was found. Keying by model keeps one model's vectors from ever meeting another's dim; keying by corpus folder keeps an installed app's bundled corpus and a dev checkout's `data/seed/` from pruning each other. An edit inside one folder still updates its cache in place.
- **`InMemory`** — `:memory:`, used without an embedder (no vectors worth caching) and under `--no-persist` / the GUI's `no_persist` / no HOME. Seeded on every start, and embedded on every start when an embedder is wired.

The cache is derived data that holds no child data, so housekeeping around it ([knowledge/cache.rs](../../src/crates/primer-engine/src/knowledge/cache.rs), issue #406) is soft and only logs on failure. A cache file that does not exist yet starts as a snapshot of the newest cache for the same model (`primer_knowledge::snapshot_db`, a `VACUUM INTO` copy hard-linked into place so a concurrent start is never clobbered), so a new worktree or an upgrade re-embeds only the passages that differ. Once a hashed cache is ready, the pre-#401 `<slug>.db` beside it is deleted. Caches of other corpus folders are kept, one per folder; `~/.primer/kb/` is safe to delete by hand.

### prepare_kb

`open_prepared_kb` opens the file under the session's locale and calls [prepare_kb](../../src/crates/primer-kb-load/src/prepare.rs)`(kb, seed_files, top_up, embedder, on_progress)`:

1. **Seed.** The corpus loads when the KB is empty, or always when `top_up` is set — which only the cache passes, so a grown or edited corpus reaches an already-seeded cache. Unchanged passages are skipped, an edited one is replaced (issue #392, below), and `top_up` also **prunes** stored passages the corpus no longer has (issue #398), so the cache mirrors whichever corpus this run discovered. That is why only the cache may top up: a user-managed file can hold several corpora. An empty corpus prunes nothing. A seed failure is an error.
2. **Embed.** With an embedder (never for an `Explicit` file), every passage without a vector is embedded in batches of `DEFAULT_EMBED_BATCH_SIZE` (16). If the embedder's model id is registered at a different dim, all vectors are cleared and every passage re-embedded. An embed failure is soft: it comes back in `PrepareStats.embed_error`, the session runs with BM25 on the passages left without a vector (see the partial-embedding case under [The off-topic gate](#the-off-topic-gate)), and the next start retries. The CLI prints it as a `Warning:`; the GUI shows the `#retrieval-notice-banner`.

The first embed is the slow one: about 100 s for BGE-M3 over the 91 English passages on an M-series Mac; later opens of the cache cost about nothing. `on_progress` (`EmbedProgress`, a `&mut (dyn FnMut(done, total) + Send)`) sees `(0, total)` before the first batch and then one call per batch up to `(total, total)`, and nothing when no passage needs a vector (issue #393). The CLI uses it to print a one-line "Embedding the knowledge base…" notice; the GUI's `start_session` / `resume_session` commands forward it as the `primer://kb/embedding { done, total }` event, which the session picker and the settings modal render as progress.

`auto_seed_if_empty(kb, locale)` is the older, simpler entry point — seed from `discover_seed_files(locale)` when `kb.passage_count()` is zero, otherwise return `Ok(None)` — and is still what the retrieval-quality tests use.

### Multi-file discovery

Discovery is the interesting part. `discover_seed_files(locale)` walks a fixed precedence list of candidate directories:

1. `$PRIMER_SEED_DIR` — environment override, useful for tests and packaged builds.
2. `$XDG_DATA_HOME/primer/seed/` — the standard cross-distro user data path. Falls back to `~/.local/share/primer/seed/` when `XDG_DATA_HOME` is unset.
3. `$CARGO_MANIFEST_DIR/.../data/seed/` — the in-repo path, walking up from the crate's manifest dir up to five levels. This is what makes `cargo run` from `src/` work without any environment setup.

Whichever directory yields at least one matching file wins, and **all** matching `*.<pack_id>.jsonl` files in that directory are returned, sorted lexicographically and loaded in that order. "Matching" means a regular file whose name ends in `.<pack>.jsonl` — distractors like `wiki_passages.de.jsonl` (wrong locale) and `README.md` (wrong extension) are correctly ignored when the locale is English.

This is what makes the multi-layer corpus work transparently. Today, for `Locale::English`, the in-repo seed dir holds two files:

- `seed_passages.en.jsonl` — 56 hand-drafted passages, CC0-1.0, covering the five planned clusters (space, body, how-things-work, life, earth/weather).
- `wiki_passages.en.jsonl` — 35 lead paragraphs from Simple English Wikipedia, CC-BY-SA-3.0, covering physics fundamentals, chemistry, biology, earth science, and health.

Both load on a fresh English KB, giving 91 passages out of the box. The German layer already ships too: `wiki_passages.de.jsonl` (66 articles from the Klexikon children's wiki, CC-BY-SA-4.0) auto-loads on a `--language de` session with no code change. The older `discover_seed_jsonl(locale)` API still exists for back-compat (it returns just the canonical `seed_passages.<pack>.jsonl`); new code should prefer `discover_seed_files`.

The loader half — `load_jsonl(kb, path)` — is idempotent, and the JSONL is the source of truth for its ids. A stored passage with the same `id`, source, and text is skipped; one whose source or text changed is **replaced** (issue #392): its FTS row is un-indexed and its content row deleted, its vector goes with it by cascade, and the embed step refills it. No schema bump was needed, because the stored text is the comparison. `LoadStats` counts `inserted`, `replaced`, `skipped_existing`, and (cache top-up only) `pruned`. Re-running on the same JSONL writes nothing at all. The compare is re-run inside the write transaction (`SqliteKnowledgeBase::insert_seed_new`, taken `IMMEDIATE`), so two processes topping up one shared cache can't both write a passage. The `sources` table uses upsert semantics so attribution stays current. A JSONL line may carry an optional nested `parent_source` object (the umbrella-attribution case from schema v4); when present, the loader registers the umbrella source row first (de-duped across every passage that shares it, since the `parent_source_id` FK is enforced) and links the passage's own source to it.

Loading is also all-or-nothing (issue #308). The seed path (`load_seed_files`, and the top-up behind `prepare_kb`) parses every seed file before writing any, then writes the whole corpus — source rows (umbrellas first) and passages — in one transaction. So a malformed line or a failed write in any file leaves the KB as it was, and the next startup retries the seed instead of being stuck half-seeded. Parse errors name the file and line. A passage `id` repeated within one file is rejected, because nothing enforces uniqueness in SQL; one repeated across seed files keeps its first occurrence (issue #383).

> **Note:** The seed step runs on every startup, but it is cheap after the first: on an `InMemory` KB it is the full (small) load, on an `Explicit` file a `passage_count` check, and on the cache a parse plus a compare against the stored passages that writes nothing when nothing changed.

## Wikipedia-shaped ingestion pipeline

The wiki layers are regenerated by a Python pipeline at [data/ingest/](../../data/ingest/), not at build time — the developer runs it once and commits the resulting JSONL. This keeps Rust builds hermetic (no network, no Python dep) and makes changes to the corpus reviewable as ordinary diffs.

The design is: pure functions where possible; network is the test boundary, injected via an `http_client` parameter so the unit tests can run with a mocked transport.

The pipeline is parameterised by a frozen [`WikiSource`](../../data/ingest/wiki/source.py) dataclass (`pack_id`, `api_url`, `web_base_url`, `id_prefix`, `human_label`, `license`, `topic_tags`, `disambiguation_patterns`, `fetch_strategy`, `batch_size`) so multiple Wikipedia-shaped sources share one fetch / passage-emit / JSONL-write path. Two presets ship today:

- **`SIMPLE_ENGLISH`** — Simple English Wikipedia; the `text_extracts` strategy uses `action=query&prop=extracts&exintro=1&explaintext=1` with `batch_size=20` (MediaWiki's per-IP cap), so one request fetches twenty leads for a single rate-limit slot.
- **`KLEXIKON`** — the German children's wiki at `klexikon.zum.de`; the `klexikon_wikitext` strategy uses `action=parse&prop=wikitext&section=0` plus `strip_klexikon_wikitext` (Klexikon's MediaWiki has no TextExtracts extension), `batch_size=1` (the `parse` API takes one page per call).

Both strategy fetchers raise loudly on missing pages, empty extracts, and disambiguation pages (matched per-source against the lead's first 300 characters; the cure is a more specific title like `Base (chemistry)` rather than `Base`). Each emitted passage carries a nested `parent_source` umbrella object (`id = "<id_prefix>:<pack_id>"`, e.g. `wiki-simple:en`) so the Rust loader can de-dupe per-article rows under one aggregated attribution row (schema v4).

The implementation lives under [data/ingest/wiki/](../../data/ingest/wiki/): `source.py` (the `WikiSource` dataclass + presets + slugify + the `to_passage` emitter), `strip.py` (Klexikon wikitext → plain text), and `fetch.py` (HTTP dispatch + per-strategy fetchers). [simple_wikipedia.py](../../data/ingest/simple_wikipedia.py) is now just the CLI entry point (pipeline orchestrator + argparse).

> **Note:** Every HTTP call goes through one retry boundary — `retry_http_get` in [retry.py](../../data/ingest/retry.py) — which retries on HTTP 429 / 5xx with exponential backoff and honours `Retry-After` for the delta-seconds form. Network errors propagate unchanged. Tune the retry constants there, not at the call sites.

The whitelists are hand-curated, one per source: [simple_wikipedia_whitelist.txt](../../data/ingest/simple_wikipedia_whitelist.txt) (en) and `klexikon_whitelist.txt` (de). To expand the English one, [build_whitelist.py](../../data/ingest/build_whitelist.py) pulls candidates from Wikipedia's Vital Articles Level 4 list — they still need manual review because the Vital list includes plenty of articles that aren't appropriate for an eight-year-old.

> **Gotcha:** Python tooling in this repo is **uv-only** — use `uv` for venvs, installs, and runs; never `pip` directly and never `python3 -m venv`.

To regenerate a wiki layer:

```bash
cd data/ingest
uv venv
uv pip install -r requirements.txt
uv run python simple_wikipedia.py --language en   # Simple English → wiki_passages.en.jsonl
uv run python simple_wikipedia.py --language de   # Klexikon → wiki_passages.de.jsonl
```

Re-runs are deterministic — output is sorted by `id`, JSON-serialised with `ensure_ascii=True`, so diffs only reflect real article-content changes upstream. Commit the regenerated `data/seed/wiki_passages.<pack>.jsonl` alongside whatever change motivated the rerun.

## Sweep tests

Sweep tests pin the retrieval defaults against the shipped corpus. They live in [primer-kb-load/tests/](../../src/crates/primer-kb-load/tests/), not under `primer-knowledge/`, because they exercise the full ingestion + retrieval pipeline end-to-end. There is a parallel pair per locale; the harness itself is shared at [tests/common/sweep/](../../src/crates/primer-kb-load/tests/common/sweep/) — split (issue #98) into [mod.rs](../../src/crates/primer-kb-load/tests/common/sweep/mod.rs) (the shared scaffold), [bm25.rs](../../src/crates/primer-kb-load/tests/common/sweep/bm25.rs) (the BM25 grid + selection), and [hybrid.rs](../../src/crates/primer-kb-load/tests/common/sweep/hybrid.rs) (the `fastembed`-gated hybrid grid). Each per-locale sweep file is a thin `#[ignore]` shim that imports from the submodule path directly (`common::sweep::bm25::{…}` / `common::sweep::hybrid::{…}` — no re-exports) and supplies the locale, cluster list, and benchmark queries.

For English (the 91-passage corpus, 91-query benchmark with 24 strict-subset canonical-id mappings):

- [retrieval_sweep.rs](../../src/crates/primer-kb-load/tests/retrieval_sweep.rs) — BM25-only sweep. Always built; `#[ignore]`'d so it doesn't run in default CI. Run via `cargo test -p primer-kb-load --test retrieval_sweep -- --ignored sweep_retrieval_params --nocapture`. The 24-cell sweep is what produced today's defaults: `KB_FINAL_TOP_K = 5` and `KB_BM25_ONLY_MIN_SCORE = 0.5`.
- [retrieval_sweep_hybrid.rs](../../src/crates/primer-kb-load/tests/retrieval_sweep_hybrid.rs) — hybrid (BM25 + dense-vector RRF) sweep. Gated on `--features fastembed` AND `#[ignore]`'d, so even `cargo test --features fastembed` skips it without `--ignored`. Run via `cargo test -p primer-kb-load --features fastembed --test retrieval_sweep_hybrid -- --ignored sweep_retrieval_params_hybrid --nocapture`. The 54-cell sweep produced today's hybrid defaults: `KB_BM25_TOP_K = 30`, `KB_VECTOR_TOP_K = 30`, `KB_FINAL_TOP_K = 5`, `RRF_K = 60`. Hybrid achieves 100% loose / 100% strict recall on all 91 queries / 24 mappings.

The German Klexikon corpus has a parallel benchmark (31 child-style queries, 25 strict mappings) driving `retrieval_sweep_de.rs` (24-cell BM25, sized to five clusters — `Cluster::Wiki` is omitted because Klexikon *is* the wiki for `de`) and `retrieval_sweep_hybrid_de.rs` (54-cell hybrid under `--features fastembed`).

The standing regression tests (always-on, not `#[ignore]`'d) live in [retrieval_quality.rs](../../src/crates/primer-kb-load/tests/retrieval_quality.rs) (BM25-only) and [retrieval_quality_hybrid.rs](../../src/crates/primer-kb-load/tests/retrieval_quality_hybrid.rs) (hybrid; the real-`fastembed` recall floor is gated on the feature, but a `StubEmbedder` structural sanity check runs on every build). German has the analogous `retrieval_quality_de.rs` and `retrieval_quality_hybrid_de.rs`.

The list of queries the BM25-only path is allowed to miss lives in [tests/common/mod.rs](../../src/crates/primer-kb-load/tests/common/mod.rs) as `KNOWN_FAILING_QUERIES`. The English hybrid analogue, `KNOWN_FAILING_QUERIES_HYBRID`, is **empty today** — the dense leg lifted every BM25 strict miss in the benchmark, including the canonical "how does the sun shine" case (closed issue #42). German carries non-empty lists (`KNOWN_FAILING_QUERIES_DE`, `KNOWN_FAILING_QUERIES_DE_HYBRID`) for a handful of stress paraphrases that hit genuine Klexikon corpus-coverage gaps (e.g. the `haut` article doesn't describe goosebumps; the `mond` article doesn't discuss tides). New entries on any hybrid list mean either a real semantic regression or a corpus-coverage gap the dense leg can't bridge; investigate before committing.

---

### Recipe — Add or tune seed passages

You want to add a passage on a topic the corpus doesn't cover well, or tweak an existing passage so a struggling query finally resolves. The flow is JSONL-first: the data file is the source of truth, and the test suite tells you whether the change earned its keep.

**1. Edit the JSONL.** Choose the right layer. Hand-drafted, CC0 content goes in `data/seed/seed_passages.<pack>.jsonl`; new wiki content goes through the [Wikipedia-shaped ingestion pipeline](#wikipedia-shaped-ingestion-pipeline) and lands in `wiki_passages.<pack>.jsonl`. To add a third layer (say, a curriculum source), create a new `<your_layer>.<pack>.jsonl` in `data/seed/`; the discovery code picks it up automatically.

A row looks like this:

```jsonl
{"id":"seed:en:sun","source":"seed:en:sun","license":"CC0-1.0","attribution":"The Primer seed corpus","text":"The Sun is the star at the centre of our solar system. …","topics":["space","sun","fusion"]}
```

`id` is the deduplication key — make it stable and unique (a repeat within one file fails the load). The hand-drafted layer uses `seed:<pack>:<topic>` ids and gives each passage a source row of the same name; the wiki layers use `<id_prefix>:<pack>:<slug>` plus a `parent_source` umbrella. `source` doubles as the `sources`-table foreign key. `text` is the passage body (the field is `text`, not `body`). `source_url` is optional. `topics` is informational only and not persisted. Lines starting with `#` are comments.

Editing an existing row is fine: on the next start the default KB cache replaces the passage and re-embeds it (issue #392), and removing a row prunes it from the cache (issue #398). An explicit `--knowledge-db` file is not topped up; reload it with `primer-kb-load` (which replaces edited passages but never prunes).

**2. Register the source if it is new.** If you used an `id`/`source` that doesn't appear elsewhere in the JSONL, the loader will create a `sources` row from the per-row `license`/`attribution`/`source_url` fields automatically. Just make sure those fields are correct on every row that uses the new source — the loader takes whichever value it sees first.

**3. Run the BM25 quality test.** This is the always-on regression check; it must stay green:

```bash
cd src
cargo test -p primer-kb-load --test retrieval_quality
```

If a previously-failing query now passes, remove its entry from `KNOWN_FAILING_QUERIES` in [tests/common/mod.rs](../../src/crates/primer-kb-load/tests/common/mod.rs) so it becomes a regression guarantee: nothing fails if you leave it, the test just keeps skipping it. (The sanity test in [common/sanity_tests.rs](../../src/crates/primer-kb-load/tests/common/sanity_tests.rs) only rejects entries that no longer appear in `QUERIES`.) If your change could alter which small-talk utterances retrieve anything, also run [off_topic_bm25.rs](../../src/crates/primer-kb-load/tests/off_topic_bm25.rs) — its leak list is pinned both ways — and, when expanding the corpus, the `#[ignore]`'d [bm25_floor_tripwire.rs](../../src/crates/primer-kb-load/tests/bm25_floor_tripwire.rs), which warns when the top-K score margin over `KB_BM25_ONLY_MIN_SCORE` closes.

**4. (Optional but encouraged) Run the BM25 sweep.** This re-confirms the tuned defaults still hold up after your corpus change:

```bash
cargo test -p primer-kb-load --test retrieval_sweep -- --ignored sweep_retrieval_params --nocapture
```

**5. Run the hybrid quality + sweep.** If you have `fastembed` set up locally:

```bash
cargo test -p primer-kb-load --features fastembed --test retrieval_quality_hybrid
cargo test -p primer-kb-load --features fastembed --test retrieval_sweep_hybrid -- --ignored sweep_retrieval_params_hybrid --nocapture
```

If a previously-failing hybrid query now passes, remove its entry from `KNOWN_FAILING_QUERIES_HYBRID`. A corpus change also moves the cosines the off-topic gate was calibrated on: run `cargo test -p primer-kb-load --features fastembed --test off_topic_gate`, and its `-- --ignored off_topic_gate_probe --nocapture` probe if that fails.

**6. Commit JSONL + test-list change in one commit.** A single commit per "I improved retrieval on X" keeps the history reviewable. Include the recall delta in the commit message body if you have it from the sweep output.

### Recipe — Add a new locale

Adding a new locale means picking a stable pack id, writing a translation pack, providing a seed corpus, and exercising the locale-guard on resume. There are no schema migrations involved — locale-scoped tables are created on demand the first time `open_for_locale` sees the new pack.

**1. Add the variant to `Locale`.** Edit [primer-core/src/i18n.rs](../../src/crates/primer-core/src/i18n.rs). At time of writing, `English` and `German` exist, plus `Hindi` as a preview locale (in the enum but deliberately left out of `Locale::ALL`, so the CLI/GUI pickers don't offer it; see [docs/localisation/hi/README.md](../localisation/hi/README.md)). This recipe uses Japanese (`"ja"`) as a fresh worked example. Pick a stable ISO 639-1 pack id (`"ja"`, `"fr"`, …); it is what every per-locale file and table is keyed by, so it should not change once you start using it. Several `match locale` blocks are exhaustive (the inference-error renderer in the same file, the stopword lists, …), so the compiler lists the places that need an arm. Add the variant to `Locale::ALL` only once the locale is ready for end users.

**2. Add the prompt pack.** Mirror [primer-pedagogy/prompts/en.toml](../../src/crates/primer-pedagogy/prompts/en.toml) at `primer-pedagogy/prompts/<pack_id>.toml`; [docs/localisation/README.md](../localisation/README.md) is the contributor guide to every layer a locale needs. Every piece of pedagogical text the Primer sends to the LLM lives there, including `break_suggestion_intro` with the `{minutes}` substitution token. The pattern is reusable for any future locale-aware unit substitution — the locale's TOML owns its own unit word ("minutes" / "Minuten" / etc). A new pack can start with `[meta] status = "preview"`.

**2b. Add a stopword list.** Create `primer-core/stopwords/<pack_id>.txt` (one lowercase, punctuation-stripped token per line; an empty file is a valid no-op, as `hi.txt` shows) and add its arm in `list_source` and `set` in [stopwords.rs](../../src/crates/primer-core/src/stopwords.rs). Keep negations and question words that carry meaning off the list (see [Stopwords](#stopwords)).

**3. Add the seed JSONL.** Discovery loads every `*.<pack_id>.jsonl` in the seed dir, so any one file is enough: hand-drafted passages in `data/seed/seed_passages.<pack_id>.jsonl`, or a wiki layer alone (German ships only `wiki_passages.de.jsonl`). To build a wiki layer, regenerate `data/seed/wiki_passages.<pack_id>.jsonl` via the [ingestion pipeline](#wikipedia-shaped-ingestion-pipeline) — Simple English Wikipedia won't apply directly, but the `WikiSource` dataclass is built to adapt: add a new preset for any per-language MediaWiki-shaped source (the German Klexikon preset is the worked example).

**4. Open the KB for the new locale.** No code change beyond the call site:

```rust
let kb = SqliteKnowledgeBase::open_for_locale(path, Locale::Japanese)?;
```

The first open creates `passages_ja`, `passages_ja_content`, and `embeddings_ja` automatically. Existing locale tables in the same file are untouched. Subsequent opens re-check via `CREATE IF NOT EXISTS`, so the operation is idempotent.

**5. Test the resume guard.** Open a session under the new locale, save it, then try to resume with `--language` set to a different pack. The CLI must error with the two-resolution hint (drop `--language`, or pass `--language <stored>`); the longitudinal vocabulary record depends on this. Without the guard, `concepts.concept_language_tag` would silently start tagging new rows under the wrong locale.

**6. Run the locale-related tests.**

```bash
cd src
cargo test -p primer-pedagogy locale
cargo test -p primer-knowledge locale
```

**7. Cross-link to chapter 5 on storage.** Per-learner locale is stored alongside the session because mismatching `concept_language_tag` would silently corrupt the longitudinal vocabulary record — the same reason the resume guard exists. See chapter 5 for the `learners.locale` field added in storage schema v6.
