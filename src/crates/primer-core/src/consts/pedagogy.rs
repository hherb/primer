//! Pedagogy-engine defaults that aren't specific to one feature module.
//!
//! The two context-window constants back [`crate::config::PedagogyConfig`]:
//! the global value is the large-context (cloud) default; the
//! `_SMALL_CONTEXT` value is used when the active backend is detected as a
//! small-context (≈4K-token) backend via
//! [`crate::backend::is_small_context_backend`] (Phase 1.2 step 1.2.5).

/// Recent-turn window for the global (cloud / large-context) path:
/// how many of the most recent conversation turns are sent to the LLM
/// as chat messages each turn. Pre-window turns reach the model only
/// through the rolling summary and long-term-memory retrieval.
pub const DEFAULT_CONTEXT_WINDOW_TURNS: usize = 20;

/// Recent-turn window for small-context (≈4K-token) backends. A
/// 4K-token budget must hold the system prompt, retrieved passages,
/// the rolling summary, *and* the recent turns — ~12 turns of
/// child+Primer exchange leaves headroom for the rest where the
/// 20-turn default would overflow. Phase 1.2 step 1.2.5.
pub const DEFAULT_CONTEXT_WINDOW_TURNS_SMALL_CONTEXT: usize = 8;

/// How many calls in a row a per-turn analysis subsystem (engagement
/// classifier, concept extractor, comprehension classifier) must fail
/// before the session reports it (issue #352 item 4). Each runs at most
/// once per completed turn (the comprehension classifier only when concepts
/// were extracted), so for the classifier and the extractor this is a
/// number of turns. More than one, so a single transient failure stays
/// log-only. Also how many saves of one kind in a row the session store
/// must refuse (`Subsystem::SessionStorage`). The kinds are counted apart:
/// the per-turn session save, the learner save when the learner model
/// changed, and the saves of the three's results (up to three an exchange;
/// the concept and comprehension saves only when there is something to
/// save). The session save is made every turn, so an unwritable store
/// reaches it within three exchanges.
pub const SUBSYSTEM_FAILURE_NOTICE_STREAK: u32 = 3;
const _: () = assert!(SUBSYSTEM_FAILURE_NOTICE_STREAK > 1);

/// How long one concept-extractor or comprehension-classifier call may run
/// before it is cut off and counted as a failure (issue #457 item 1). Far
/// past their blocking timeouts on purpose: the dialogue manager detaches a
/// chain still running at its blocking timeout so a slow local model still
/// persists its results. This only ends a call that never returns, which
/// would otherwise leak one task per turn and never be reported. The time
/// a call waits in a single-slot local server's queue (behind the next
/// reply) counts toward it; revisit if device benchmarks show real calls
/// near it.
pub const SUBSYSTEM_CALL_TIMEOUT_MS: u64 = 60_000;
