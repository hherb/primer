//! Engagement classifier — trait + implementations.
//!
//! Classifies a child's engagement state given recent turns and the
//! prior assessment trajectory. One LLM-backed implementation
//! (`LlmEngagementClassifier`) wraps an `Arc<dyn InferenceBackend>` so
//! the crate stays free of `primer-inference` as a build dependency.
//! A stub implementation supports tests.

use async_trait::async_trait;

use primer_core::classifier::{EngagementAssessment, EngagementContext};
use primer_core::error::Result;

pub mod consts;
#[cfg(test)]
mod failure_streak_tests;
pub mod llm;
pub mod settings;
pub mod stub;

pub use llm::LlmEngagementClassifier;
pub use settings::ClassifierSettings;
pub use stub::StubEngagementClassifier;

/// Classifier of the child's engagement state.
///
/// Implementations may be LLM-backed (via `Arc<dyn InferenceBackend>`),
/// a fine-tuned local model, or a stub for tests. Soft-fail policy:
/// classifier errors must NEVER propagate up and abort the conversation.
/// Implementations log via `tracing::warn!` and return
/// `EngagementAssessment::unknown_low_confidence(...)` on any failure.
#[async_trait]
pub trait EngagementClassifier: Send + Sync {
    /// Stable identifier carrying impl + model-version. Stored in the
    /// classifiers lookup table; lets us re-classify the archive with a
    /// different classifier later without overwriting old labels.
    /// Examples: "llm:cloud-anthropic:claude-haiku-4-5", "stub",
    /// "bert-engagement-v1".
    fn identifier(&self) -> &str;

    /// The identifier this classifier stored its rows under before its
    /// format changed, if any. Resume reads rows under both, so a format
    /// change does not orphan a session's engagement history (issue #316).
    /// A legacy id that names no backend matches rows from any backend that
    /// served the same model; that ambiguity is accepted.
    fn legacy_identifier(&self) -> Option<&str> {
        None
    }

    /// How many calls in a row have soft-failed (a backend error or
    /// unparseable output); 0 after a success. Errors never propagate, so
    /// this is the only sign that the subsystem has stopped recording
    /// (issue #352 item 4). Implementations that cannot fail keep the
    /// default.
    fn consecutive_failures(&self) -> u32 {
        0
    }

    async fn classify(&self, ctx: EngagementContext<'_>) -> Result<EngagementAssessment>;
}
