//! The failure streak the engagement classifier reports (issue #352 item 4): a
//! backend error and unparseable output each extend it, and a good reply
//! ends it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use primer_core::classifier::EngagementContext;
use primer_core::error::{PrimerError, Result};
use primer_core::inference::{GenerationParams, InferenceBackend, Prompt, TokenChunk, TokenStream};

use crate::{ClassifierSettings, EngagementClassifier, LlmEngagementClassifier};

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

#[tokio::test]
async fn the_streak_counts_soft_failures_and_a_good_reply_ends_it() {
    // A backend error, unparseable output, a good reply, another error.
    let script = [
        None,
        Some("not json"),
        Some(r#"{"state": "Engaged", "confidence": 0.9, "reasoning": "asks why"}"#),
        None,
    ];
    let backend = Arc::new(ScriptedBackend(Mutex::new(script.into())));
    let classifier =
        LlmEngagementClassifier::new(backend, "m".into(), ClassifierSettings::default());

    assert_eq!(classifier.consecutive_failures(), 0);
    for expected in [1, 2, 0, 1] {
        let ctx = EngagementContext {
            recent_child_turns: &[],
            prior_assessments: &[],
        };
        classifier.classify(ctx).await.unwrap();
        assert_eq!(classifier.consecutive_failures(), expected);
    }
}
