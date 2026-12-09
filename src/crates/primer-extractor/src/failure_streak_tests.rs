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
