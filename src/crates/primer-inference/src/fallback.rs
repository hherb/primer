//! Fallback inference backend — an opt-in decorator that serves a primary
//! backend and falls back to a secondary one when the primary fails
//! *before any token streams* (the pre-stream boundary).
//!
//! Trigger policy (see docs/superpowers/specs/2026-06-05-local-cloud-fallback-design.md):
//! - `generate_stream` tries the primary. If `primary.generate_stream().await`
//!   returns `Ok(stream)`, that stream is returned verbatim — a later (mid-stream)
//!   error propagates and the partial turn drops at the dialogue-manager layer,
//!   exactly as without a fallback. **No mid-stream fallback / re-generation.**
//! - If the primary returns `Err` (pre-stream failure), the secondary is tried.
//! - The primary gets one pre-stream retry (`GenerationParams::for_failover_leg`);
//!   only the secondary keeps its full retry budget, so the two don't stack (#312).
//! - When the secondary serves, its name is recorded in the caller's
//!   `GenerationParams::secondary_served` slot, if one was passed (#352).
//!
//! Startup/construction fallback (primary fails to *build*) is handled one layer
//! up in `primer-engine::wiring::build_main_backend`, not here.

use async_trait::async_trait;
use std::sync::Arc;

use primer_core::error::Result;
use primer_core::inference::{GenerationParams, InferenceBackend, Prompt, TokenStream};

/// Decorator wrapping a primary and a secondary backend.
pub struct FallbackBackend {
    primary: Arc<dyn InferenceBackend>,
    secondary: Arc<dyn InferenceBackend>,
}

impl FallbackBackend {
    /// Construct a fallback wrapper. `primary` is tried first on every
    /// request; `secondary` serves only when the primary fails pre-stream.
    pub fn new(primary: Arc<dyn InferenceBackend>, secondary: Arc<dyn InferenceBackend>) -> Self {
        Self { primary, secondary }
    }
}

#[async_trait]
impl InferenceBackend for FallbackBackend {
    /// Returns the **primary's** name verbatim. Load-bearing: the per-backend
    /// context budget (`primer_core::backend::is_small_context_backend`,
    /// prefix-anchored on `"qnn:"`) keys off `name()`. The prompt window is
    /// sized once per turn for the common case (primary); a cloud secondary
    /// handles a smaller window fine.
    fn name(&self) -> &str {
        self.primary.name()
    }

    async fn is_available(&self) -> bool {
        self.primary.is_available().await || self.secondary.is_available().await
    }

    async fn generate_stream(
        &self,
        prompt: &Prompt,
        params: &GenerationParams,
    ) -> Result<TokenStream> {
        // One retry on the primary, then the secondary (#312).
        match self
            .primary
            .generate_stream(prompt, &params.for_failover_leg())
            .await
        {
            Ok(stream) => Ok(stream),
            Err(e) => {
                tracing::warn!(
                    target: "primer::fallback",
                    primary = self.primary.name(),
                    secondary = self.secondary.name(),
                    error = %e,
                    "primary backend failed pre-stream; falling back to secondary"
                );
                let stream = self.secondary.generate_stream(prompt, params).await?;
                // Tell a caller who asked that this reply is not the primary's (#352).
                params.report_secondary_served(self.secondary.name());
                Ok(stream)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::{StreamExt, stream};
    use primer_core::error::PrimerError;
    use primer_core::inference::TokenChunk;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// What a `MockBackend` does when `generate_stream` is called.
    #[derive(Clone)]
    enum Behavior {
        /// Pre-stream OK: emit one `done` chunk with this text.
        Ok(String),
        /// Pre-stream error (the `.await` itself returns `Err`).
        PreStreamErr,
        /// Pre-stream OK, but the first stream item is an `Err` (mid-stream).
        MidStreamErr,
    }

    struct MockBackend {
        name: String,
        calls: Arc<AtomicUsize>,
        behavior: Behavior,
        /// `params.max_retry_attempts` of every call, in order.
        caps: std::sync::Mutex<Vec<Option<u32>>>,
    }

    impl MockBackend {
        /// Returns the backend plus a shared call-counter for assertions.
        fn new(name: &str, behavior: Behavior) -> (Arc<Self>, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            let b = Arc::new(Self {
                name: name.to_string(),
                calls: calls.clone(),
                behavior,
                caps: Default::default(),
            });
            (b, calls)
        }
    }

    #[async_trait]
    impl InferenceBackend for MockBackend {
        fn name(&self) -> &str {
            &self.name
        }
        async fn is_available(&self) -> bool {
            !matches!(self.behavior, Behavior::PreStreamErr)
        }
        async fn generate_stream(
            &self,
            _prompt: &Prompt,
            params: &GenerationParams,
        ) -> Result<TokenStream> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.caps.lock().unwrap().push(params.max_retry_attempts);
            match &self.behavior {
                Behavior::Ok(text) => {
                    let chunk = TokenChunk {
                        text: text.clone(),
                        done: true,
                        ..Default::default()
                    };
                    Ok(Box::pin(stream::once(async move { Ok(chunk) })))
                }
                Behavior::PreStreamErr => {
                    Err(PrimerError::Inference("primary pre-stream down".into()))
                }
                Behavior::MidStreamErr => Ok(Box::pin(stream::once(async {
                    Err(PrimerError::Inference("mid-stream boom".into()))
                }))),
            }
        }
    }

    fn prompt() -> Prompt {
        Prompt {
            system: String::new(),
            messages: vec![],
        }
    }

    /// Drive a stream to completion, accumulating text or surfacing the error.
    async fn drive(mut s: TokenStream) -> Result<String> {
        let mut out = String::new();
        while let Some(item) = s.next().await {
            let chunk = item?;
            out.push_str(&chunk.text);
            if chunk.done {
                break;
            }
        }
        Ok(out)
    }

    /// `(primary, secondary)` behaviours → the name left in the caller's
    /// `secondary_served` slot (issue #352).
    async fn served_by(primary: Behavior, secondary: Behavior) -> Option<String> {
        use primer_core::inference::ServedBySlot;
        let (primary, _) = MockBackend::new("llamacpp:m", primary);
        let (secondary, _) = MockBackend::new("cloud", secondary);
        let fb = FallbackBackend::new(primary, secondary);
        let slot = ServedBySlot::default();
        let params = GenerationParams {
            secondary_served: Some(slot.clone()),
            ..Default::default()
        };
        let _ = fb.generate_stream(&prompt(), &params).await;
        slot.get()
    }

    #[tokio::test]
    async fn the_slot_names_the_secondary_only_when_it_serves() {
        let ok = || Behavior::Ok("x".into());
        assert_eq!(served_by(ok(), ok()).await, None, "primary served");
        assert_eq!(
            served_by(Behavior::PreStreamErr, ok()).await.as_deref(),
            Some("cloud"),
            "failover: the secondary served"
        );
        assert_eq!(
            served_by(Behavior::PreStreamErr, Behavior::PreStreamErr).await,
            None,
            "both legs down: nobody served"
        );
    }

    #[tokio::test]
    async fn primary_ok_uses_primary_and_never_calls_secondary() {
        let (primary, pcalls) = MockBackend::new("llamacpp:m", Behavior::Ok("hi".into()));
        let (secondary, scalls) = MockBackend::new("cloud", Behavior::Ok("SHOULD-NOT".into()));
        let fb = FallbackBackend::new(primary, secondary);
        let out = drive(
            fb.generate_stream(&prompt(), &GenerationParams::default())
                .await
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(out, "hi");
        assert_eq!(pcalls.load(Ordering::SeqCst), 1);
        assert_eq!(
            scalls.load(Ordering::SeqCst),
            0,
            "secondary must not be called"
        );
    }

    #[tokio::test]
    async fn primary_pre_stream_err_falls_back_to_secondary() {
        let (primary, pcalls) = MockBackend::new("llamacpp:m", Behavior::PreStreamErr);
        let (secondary, scalls) = MockBackend::new("cloud", Behavior::Ok("from-cloud".into()));
        let fb = FallbackBackend::new(primary, secondary);
        let out = drive(
            fb.generate_stream(&prompt(), &GenerationParams::default())
                .await
                .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(out, "from-cloud");
        assert_eq!(pcalls.load(Ordering::SeqCst), 1);
        assert_eq!(
            scalls.load(Ordering::SeqCst),
            1,
            "secondary must serve the turn"
        );
    }

    #[tokio::test]
    async fn mid_stream_err_propagates_and_secondary_not_called() {
        let (primary, pcalls) = MockBackend::new("llamacpp:m", Behavior::MidStreamErr);
        let (secondary, scalls) = MockBackend::new("cloud", Behavior::Ok("SHOULD-NOT".into()));
        let fb = FallbackBackend::new(primary, secondary);
        // generate_stream().await is Ok (pre-stream succeeded); the error appears
        // mid-stream while driving — it must propagate, NOT fall back.
        let stream = fb
            .generate_stream(&prompt(), &GenerationParams::default())
            .await
            .unwrap();
        let result = drive(stream).await;
        assert!(result.is_err(), "mid-stream error must propagate");
        assert_eq!(pcalls.load(Ordering::SeqCst), 1);
        assert_eq!(scalls.load(Ordering::SeqCst), 0, "no mid-stream fallback");
    }

    #[tokio::test]
    async fn both_pre_stream_err_propagates_secondary_error() {
        let (primary, _) = MockBackend::new("llamacpp:m", Behavior::PreStreamErr);
        let (secondary, scalls) = MockBackend::new("cloud", Behavior::PreStreamErr);
        let fb = FallbackBackend::new(primary, secondary);
        let result = fb
            .generate_stream(&prompt(), &GenerationParams::default())
            .await;
        assert!(result.is_err(), "both legs down ⇒ error");
        assert_eq!(scalls.load(Ordering::SeqCst), 1, "secondary was attempted");
    }

    #[tokio::test]
    async fn primary_gets_the_failover_cap_and_secondary_the_full_budget() {
        // Issue #312: the primary's own retries must not stack in front of
        // the secondary's. Only the last leg keeps its retry budget.
        let (primary, _) = MockBackend::new("llamacpp:m", Behavior::PreStreamErr);
        let (secondary, _) = MockBackend::new("cloud", Behavior::PreStreamErr);
        let fb = FallbackBackend::new(primary.clone(), secondary.clone());
        let _ = fb
            .generate_stream(&prompt(), &GenerationParams::default())
            .await;
        let cap = Some(primer_core::consts::retry::FAILOVER_LEG_MAX_ATTEMPTS);
        assert_eq!(*primary.caps.lock().unwrap(), vec![cap]);
        assert_eq!(*secondary.caps.lock().unwrap(), vec![None]);
    }

    /// Issue #312's worst case, end to end over real HTTP: both legs down
    /// (always 503). The primary spends the failover cap (one retry), only
    /// the secondary its full retry budget — the budgets no longer stack.
    #[tokio::test]
    async fn two_down_legs_spend_the_cap_plus_one_full_budget() {
        use crate::ollama::OllamaBackend;
        use crate::test_http::serve_503_counting;
        let (u1, primary_reqs) = serve_503_counting().await;
        let (u2, secondary_reqs) = serve_503_counting().await;
        let fb = FallbackBackend::new(
            Arc::new(OllamaBackend::new(u1, "m".into())),
            Arc::new(OllamaBackend::new(u2, "m".into())),
        );
        let result = fb
            .generate_stream(&prompt(), &GenerationParams::default())
            .await;
        assert!(result.is_err());
        assert_eq!(
            primary_reqs.load(Ordering::SeqCst),
            primer_core::consts::retry::FAILOVER_LEG_MAX_ATTEMPTS as usize
        );
        assert_eq!(
            secondary_reqs.load(Ordering::SeqCst),
            primer_core::consts::retry::DEFAULT_MAX_ATTEMPTS as usize
        );
    }

    #[tokio::test]
    async fn name_returns_primary_name() {
        let (primary, _) = MockBackend::new("qnn:Qwen3-4B", Behavior::Ok("x".into()));
        let (secondary, _) = MockBackend::new("cloud", Behavior::Ok("y".into()));
        let fb = FallbackBackend::new(primary, secondary);
        assert_eq!(fb.name(), "qnn:Qwen3-4B");
    }

    #[tokio::test]
    async fn is_available_true_if_either_leg_available() {
        // primary unavailable (PreStreamErr ⇒ is_available false), secondary ok
        let (primary, _) = MockBackend::new("llamacpp:m", Behavior::PreStreamErr);
        let (secondary, _) = MockBackend::new("cloud", Behavior::Ok("z".into()));
        let fb = FallbackBackend::new(primary, secondary);
        assert!(fb.is_available().await);
    }
}
