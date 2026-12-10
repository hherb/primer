//! `Responder` impl that drives a shared `Arc<Mutex<DialogueManager>>`.
//!
//! The CLI's responder borrows `&mut DialogueManager` directly; the GUI
//! holds the DM behind an `Arc<Mutex<…>>` so other Tauri commands can
//! read its state while voice mode is active. This responder locks the
//! DM for the duration of one `respond_to_streaming` call — same blocking
//! semantic as text mode's `send_message`.
//!
//! Lifetime note: `run_loop` (spawn-based) wants `Box<dyn Responder + 'static>`.
//! `ArcDmResponder` owns an `Arc` and the returned future captures the
//! Arc directly, so the responder satisfies `'static` even though the
//! `Responder::respond` trait signature carries `'a` lifetimes on its
//! input slices.
//!
//! The responder also reports which session turns each exchange became
//! ([`ExchangeIndices`], issue #441): the voice loop numbers its replies
//! from 0 and has no session, so the frontend cannot tag its bubbles from
//! the loop's counter.

use std::sync::Arc;
use tokio::sync::Mutex;

use primer_core::conversation::{Speaker, Turn};
use primer_core::error::Result;
use primer_pedagogy::DialogueManager;
use primer_speech::voice_loop::Responder;

/// Where the latest voice exchange sits in `session.turns` (issue #441).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExchangeIndices {
    /// Index of the child's turn; `None` if the turn was never recorded.
    pub child: Option<usize>,
    /// Index of the Primer's reply; `None` if it was not recorded (an
    /// inference error, or a reply cancelled mid-stream).
    pub primer: Option<usize>,
    /// The session's turn count, i.e. the index the next turn will get.
    pub next: usize,
}

/// Out-slot the responder writes and the event observer reads when the
/// loop reports the exchange complete. A std mutex: both sides only copy.
pub type ExchangeIndicesSlot = Arc<std::sync::Mutex<ExchangeIndices>>;

/// The exchange that started when the session had `base` turns: the first
/// child turn from `base` on, and the first Primer turn after it.
pub fn exchange_indices(base: usize, turns: &[Turn]) -> ExchangeIndices {
    let find = |from: usize, who: Speaker| (from..turns.len()).find(|&i| turns[i].speaker == who);
    let child = find(base, Speaker::Child);
    ExchangeIndices {
        child,
        primer: child.and_then(|c| find(c + 1, Speaker::Primer)),
        next: turns.len(),
    }
}

/// `Responder` that wraps a shared dialogue manager handle and locks it
/// per turn. See module docs for the lifetime story.
pub struct ArcDmResponder {
    dm: Arc<Mutex<DialogueManager>>,
    indices: ExchangeIndicesSlot,
}

impl ArcDmResponder {
    pub fn new(dm: Arc<Mutex<DialogueManager>>) -> Self {
        Self {
            dm,
            indices: ExchangeIndicesSlot::default(),
        }
    }

    /// The slot this responder reports each exchange's turn indices in.
    pub fn indices_slot(&self) -> ExchangeIndicesSlot {
        Arc::clone(&self.indices)
    }
}

/// Holds the dialogue manager for one exchange and reports where the
/// exchange landed when dropped. On drop, not at the end of `respond`: the
/// voice loop drops that future on a cancel, which can come after the reply
/// was recorded (during the post-reply summary refresh).
struct ReportOnDrop<'a> {
    dm: tokio::sync::MutexGuard<'a, DialogueManager>,
    base: usize,
    slot: ExchangeIndicesSlot,
}

impl Drop for ReportOnDrop<'_> {
    fn drop(&mut self) {
        // A poisoned lock is recovered: the value is `Copy`, so a panic
        // elsewhere cannot have left it half-written.
        *self.slot.lock().unwrap_or_else(|e| e.into_inner()) =
            exchange_indices(self.base, &self.dm.session.turns);
    }
}

impl Responder for ArcDmResponder {
    fn respond<'a>(
        &'a mut self,
        transcript: &'a str,
        mut on_chunk: Box<dyn FnMut(&str) + Send + 'a>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<String>> + Send + 'a>> {
        let dm_arc = Arc::clone(&self.dm);
        let slot = Arc::clone(&self.indices);
        Box::pin(async move {
            let dm = dm_arc.lock().await;
            let base = dm.session.turns.len();
            let mut exchange = ReportOnDrop { dm, base, slot };
            let mut full = String::new();
            exchange
                .dm
                .respond_to_streaming(transcript, |chunk| {
                    full.push_str(chunk);
                    on_chunk(chunk);
                })
                .await?;
            Ok(full)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GuiConfig;
    use crate::wiring::build_active_session;
    use tempfile::TempDir;

    #[tokio::test]
    async fn responder_locks_dm_and_streams_stub_response() {
        // Build a stub-backed DM via the standard wiring so this test
        // tracks the same construction path the GUI uses in production.
        let home = TempDir::new().unwrap();
        let mut cfg = GuiConfig::default();
        cfg.persistence.no_persist = true;
        // No embedder: the default fastembed one would embed the corpus (#388).
        cfg.embedder.kind = "none".to_string();
        let active = build_active_session(home.path(), &cfg).await.unwrap();

        let mut responder = ArcDmResponder::new(Arc::clone(&active.dialogue_manager));
        let mut chunks: Vec<String> = Vec::new();
        let chunks_box: Box<dyn FnMut(&str) + Send + '_> = Box::new(|c: &str| {
            chunks.push(c.to_string());
        });
        let full = responder
            .respond("Hello, Primer.", chunks_box)
            .await
            .expect("stub responder produces a reply");

        assert!(!full.is_empty(), "stub backend always produces some text");
        // The chunks should reconstruct the full text.
        let joined: String = chunks.concat();
        assert_eq!(joined, full);
    }

    fn turn(speaker: Speaker) -> Turn {
        Turn {
            speaker,
            text: String::new(),
            timestamp: chrono::Utc::now(),
            intent: None,
            concepts: Vec::new(),
        }
    }

    #[test]
    fn exchange_indices_finds_the_exchange_after_base() {
        use Speaker::{Child, Primer};
        let turns: Vec<Turn> = [Child, Primer, Child, Primer].map(turn).into();
        let found = |child, primer, next| ExchangeIndices {
            child,
            primer,
            next,
        };
        // A full exchange appended to a two-turn session.
        assert_eq!(exchange_indices(2, &turns), found(Some(2), Some(3), 4));
        // The reply was not recorded (inference error).
        assert_eq!(exchange_indices(2, &turns[..3]), found(Some(2), None, 3));
        // Nothing was recorded: the earlier exchange must not be reported.
        assert_eq!(exchange_indices(2, &turns[..2]), found(None, None, 2));
        // A child turn left by a cancelled attempt, then the real exchange.
        let turns: Vec<Turn> = [Child, Child, Primer].map(turn).into();
        assert_eq!(exchange_indices(1, &turns), found(Some(1), Some(2), 3));
    }

    async fn stub_session(home: &TempDir, backend: &str) -> crate::state::ActiveSession {
        let mut cfg = GuiConfig::default();
        cfg.persistence.no_persist = true;
        cfg.embedder.kind = "none".to_string();
        cfg.backend.kind = backend.to_string();
        if backend == "ollama" {
            // Connection refused at once: every reply fails pre-stream.
            cfg.backend.model = Some("x".to_string());
            cfg.backend.ollama_url = "http://127.0.0.1:1".to_string();
        }
        build_active_session(home.path(), &cfg).await.unwrap()
    }

    #[tokio::test]
    async fn responder_reports_each_exchanges_session_turn_indices() {
        let home = TempDir::new().unwrap();
        let active = stub_session(&home, "stub").await;
        let mut responder = ArcDmResponder::new(Arc::clone(&active.dialogue_manager));
        let slot = responder.indices_slot();
        // The session opens with no turns of its own here; read the base
        // rather than assume it, so a future greeting turn cannot break this.
        let base = active.dialogue_manager.lock().await.session.turns.len();

        for exchange in 0..2 {
            responder.respond("Why?", Box::new(|_| {})).await.unwrap();
            let at = base + 2 * exchange;
            assert_eq!(
                *slot.lock().unwrap(),
                ExchangeIndices {
                    child: Some(at),
                    primer: Some(at + 1),
                    next: at + 2,
                }
            );
        }
    }

    /// The voice loop drops the `respond` future on a cancel, and that can
    /// come after the reply was recorded (the summary refresh that follows
    /// it is an LLM call). The slot must say what the session holds.
    #[tokio::test]
    async fn an_exchange_dropped_after_the_reply_was_recorded_still_reports_it() {
        use Speaker::{Child, Primer};
        let home = TempDir::new().unwrap();
        let active = stub_session(&home, "stub").await;
        let slot = ExchangeIndicesSlot::default();
        let dm = active.dialogue_manager.lock().await;
        let base = dm.session.turns.len();
        let mut exchange = ReportOnDrop {
            dm,
            base,
            slot: Arc::clone(&slot),
        };
        exchange.dm.session.turns.extend([Child, Primer].map(turn));
        drop(exchange);

        assert_eq!(
            *slot.lock().unwrap(),
            ExchangeIndices {
                child: Some(base),
                primer: Some(base + 1),
                next: base + 2,
            }
        );
    }

    #[tokio::test]
    async fn a_failed_reply_still_reports_the_recorded_child_turn() {
        let home = TempDir::new().unwrap();
        let active = stub_session(&home, "ollama").await;
        let mut responder = ArcDmResponder::new(Arc::clone(&active.dialogue_manager));
        let slot = responder.indices_slot();
        let base = active.dialogue_manager.lock().await.session.turns.len();

        assert!(responder.respond("Why?", Box::new(|_| {})).await.is_err());
        assert_eq!(
            *slot.lock().unwrap(),
            ExchangeIndices {
                child: Some(base),
                primer: None,
                next: base + 1,
            }
        );
    }
}
