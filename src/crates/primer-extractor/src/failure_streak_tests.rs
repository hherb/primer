//! The failure streak the concept extractor reports (issue #352 item 4): a
//! backend error and unparseable output each extend it, and a good reply
//! ends it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use primer_core::conversation::{Speaker, Turn};
use primer_core::error::{PrimerError, Result};
use primer_core::extractor::ExtractionContext;
use primer_core::inference::{GenerationParams, InferenceBackend, Prompt, TokenChunk, TokenStream};

use crate::{ConceptExtractor, ExtractorSettings, LlmConceptExtractor};

/// Answers each call with the next scripted reply; `None` is a backend error.
struct ScriptedBackend(Mutex<VecDeque<Option<&'static str>>>);

#[async_trait]
impl InferenceBackend for ScriptedBackend {
    fn name(&self) -> &str {
        "scripted"
    }
    async fn is_available(&self) -> bool {
        true
    }
    async fn generate_stream(
        &self,
        _prompt: &Prompt,
        _params: &GenerationParams,
    ) -> Result<TokenStream> {
        let reply = self.0.lock().unwrap().pop_front().expect("script ran out");
        let text = reply.ok_or_else(|| PrimerError::Inference("server is down".into()))?;
        let chunk = TokenChunk {
            text: text.to_string(),
            done: true,
            ..Default::default()
        };
        Ok(Box::pin(futures::stream::once(async move { Ok(chunk) })))
    }
}

fn turn(speaker: Speaker) -> Turn {
    Turn {
        speaker,
        text: "why is the sky blue?".into(),
        timestamp: chrono::Utc::now(),
        intent: None,
        concepts: vec![],
    }
}

#[tokio::test]
async fn the_streak_counts_soft_failures_and_a_good_reply_ends_it() {
    // A backend error, unparseable output, a good reply, another error,
    // then a valid reply with no concepts (small talk has none): a success.
    let script = [
        None,
        Some("not json"),
        Some(r#"{"child_concepts": ["sky"], "primer_concepts": []}"#),
        None,
        Some(r#"{"child_concepts": [], "primer_concepts": []}"#),
    ];
    let backend = Arc::new(ScriptedBackend(Mutex::new(script.into())));
    let extractor = LlmConceptExtractor::new(backend, "m".into(), ExtractorSettings::default());
    let (child, primer) = (turn(Speaker::Child), turn(Speaker::Primer));

    assert_eq!(extractor.consecutive_failures(), 0);
    for expected in [1, 2, 0, 1, 0] {
        let ctx = ExtractionContext {
            child_turn: &child,
            primer_turn: &primer,
            recent_turns: &[],
        };
        extractor.extract(ctx).await.unwrap();
        assert_eq!(extractor.consecutive_failures(), expected);
    }
}

/// Issue #457: output that parses but holds nothing usable is a failure too.
#[tokio::test]
async fn wrong_shape_json_and_all_dropped_concepts_extend_the_streak() {
    // Neither expected key, a wrong key, every concept over the cap; then
    // two valid replies: both lists empty, and one key left out.
    let script = [
        Some("{}"),
        Some(r#"{"topics": ["sky"]}"#),
        Some(r#"{"child_concepts": ["gravity"], "primer_concepts": []}"#),
        Some(r#"{"child_concepts": [], "primer_concepts": []}"#),
        Some("{}"),
        Some(r#"{"child_concepts": ["sky"]}"#),
    ];
    let backend = Arc::new(ScriptedBackend(Mutex::new(script.into())));
    let settings = ExtractorSettings {
        per_concept_chars: 3,
        ..ExtractorSettings::default()
    };
    let extractor = LlmConceptExtractor::new(backend, "m".into(), settings);
    let (child, primer) = (turn(Speaker::Child), turn(Speaker::Primer));

    for (expected, kept) in [(1, 0), (2, 0), (3, 0), (0, 0), (1, 0), (0, 1)] {
        let ctx = ExtractionContext {
            child_turn: &child,
            primer_turn: &primer,
            recent_turns: &[],
        };
        let extraction = extractor.extract(ctx).await.unwrap();
        assert_eq!(extractor.consecutive_failures(), expected);
        assert_eq!(extraction.child_concepts.len(), kept);
    }
}

/// Far longer than the 10 ms cap under test, far shorter than a CI job.
const TEST_LIMIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Accepts every call and never answers.
struct HangingBackend;

#[async_trait]
impl InferenceBackend for HangingBackend {
    fn name(&self) -> &str {
        "hanging"
    }
    async fn is_available(&self) -> bool {
        true
    }
    async fn generate_stream(
        &self,
        _prompt: &Prompt,
        _params: &GenerationParams,
    ) -> Result<TokenStream> {
        std::future::pending().await
    }
}

/// Issue #457 item 1: a call that never returns is cut off at its
/// `call_timeout` and counted, instead of hanging on unnoticed.
#[tokio::test]
async fn a_call_that_never_returns_is_cut_off_and_counted() {
    let settings = ExtractorSettings {
        call_timeout: std::time::Duration::from_millis(10),
        blocking_timeout: std::time::Duration::ZERO,
        ..ExtractorSettings::default()
    };
    let extractor = LlmConceptExtractor::new(Arc::new(HangingBackend), "m".into(), settings);
    let (child, primer) = (turn(Speaker::Child), turn(Speaker::Primer));
    let ctx = ExtractionContext {
        child_turn: &child,
        primer_turn: &primer,
        recent_turns: &[],
    };
    // The outer limit makes a missing cap a failure, not a hung test run.
    let extraction = tokio::time::timeout(TEST_LIMIT, extractor.extract(ctx))
        .await
        .expect("the call cap did not fire")
        .unwrap();
    assert!(extraction.child_concepts.is_empty() && extraction.primer_concepts.is_empty());
    assert_eq!(extractor.consecutive_failures(), 1);
}
