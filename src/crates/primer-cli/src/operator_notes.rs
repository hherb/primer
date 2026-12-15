//! The two operator lines the CLI prints on stderr after a reply: which
//! backend served it, when that changes (issue #352 item 1), and whether an
//! analysis subsystem keeps failing (issue #352 item 4). The text REPL and
//! the `--speech` loop both print them through [`OperatorNotes`] (issue
//! #458), so stdout carries only the conversation in either mode.

use primer_pedagogy::DialogueManager;

use crate::cli_support::{served_by_note, subsystem_notice_line};

/// What the last reply reported, so that each line prints only on a change.
#[derive(Default)]
pub(crate) struct OperatorNotes {
    /// The secondary backend that served the previous reply, if one did.
    served_by: Option<String>,
    /// The failing-subsystems notice after the previous check, if any.
    subsystem_notice: Option<String>,
}

impl OperatorNotes {
    /// The lines to print after a successful reply. Not for a failed turn:
    /// that one was served by nobody.
    pub(crate) fn after_reply(&mut self, dm: &DialogueManager) -> Vec<String> {
        let now = dm.last_secondary_served();
        let served = served_by_note(self.served_by.as_deref(), now.as_deref());
        self.served_by = now;
        served
            .into_iter()
            .chain(self.subsystem_change(dm))
            .collect()
    }

    /// The subsystem line alone, for a check that follows no reply (after
    /// the session closes, when the last turn's calls have finished).
    pub(crate) fn subsystem_change(&mut self, dm: &DialogueManager) -> Option<String> {
        let now = primer_engine::subsystem_failure_notice(&dm.failing_subsystems());
        let line = subsystem_notice_line(self.subsystem_notice.as_deref(), now.as_deref());
        self.subsystem_notice = now;
        line
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use async_trait::async_trait;
    use primer_classifier::{ClassifierSettings, EngagementClassifier};
    use primer_core::classifier::{EngagementAssessment, EngagementContext};
    use primer_core::consts::pedagogy::SUBSYSTEM_FAILURE_NOTICE_STREAK;
    use primer_core::error::Result;
    use primer_core::i18n::Locale;
    use primer_core::inference::{
        GenerationParams, InferenceBackend, Prompt, TokenChunk, TokenStream,
    };
    use primer_pedagogy::{DialogueManager, DialogueManagerSubsystems};

    use super::OperatorNotes;

    /// Answers like a decorator whose secondary leg served the call.
    struct SecondaryServes;

    #[async_trait]
    impl InferenceBackend for SecondaryServes {
        fn name(&self) -> &str {
            "primary"
        }
        async fn is_available(&self) -> bool {
            true
        }
        async fn generate_stream(
            &self,
            _prompt: &Prompt,
            params: &GenerationParams,
        ) -> Result<TokenStream> {
            params.report_secondary_served("the-secondary");
            let chunk = TokenChunk {
                text: "Why do you think so?".into(),
                done: true,
                ..Default::default()
            };
            Ok(Box::pin(futures::stream::once(async move { Ok(chunk) })))
        }
    }

    /// A classifier that reports a failure streak at the notice threshold.
    struct KeepsFailing;

    #[async_trait]
    impl EngagementClassifier for KeepsFailing {
        fn identifier(&self) -> &str {
            "keeps-failing"
        }
        fn consecutive_failures(&self) -> u32 {
            SUBSYSTEM_FAILURE_NOTICE_STREAK
        }
        async fn classify(&self, _ctx: EngagementContext<'_>) -> Result<EngagementAssessment> {
            Ok(EngagementAssessment::unknown_low_confidence("test"))
        }
    }

    /// A manager on in-memory stores, shared with the REPL test.
    pub(crate) fn dialogue_manager() -> DialogueManager {
        dialogue_manager_with_backend(Arc::new(SecondaryServes))
    }

    /// [`dialogue_manager`] with another main backend.
    pub(crate) fn dialogue_manager_with_backend(
        backend: Arc<dyn primer_core::inference::InferenceBackend>,
    ) -> DialogueManager {
        let learner = primer_engine::create_learner_with_id(
            uuid::Uuid::new_v4(),
            "Tester",
            8,
            Locale::English,
            vec!["en".into()],
        );
        let knowledge = primer_knowledge::SqliteKnowledgeBase::open_for_locale(
            Path::new(":memory:"),
            Locale::English,
        )
        .expect("kb");
        let subsystems = DialogueManagerSubsystems {
            classifier: Arc::new(KeepsFailing),
            classifier_settings: ClassifierSettings::default(),
            extractor: Arc::new(primer_extractor::StubConceptExtractor::new()),
            extractor_settings: Default::default(),
            comprehension: Arc::new(primer_comprehension::StubComprehensionClassifier::new()),
            comprehension_settings: Default::default(),
            vocab_settings: Default::default(),
            embedder: None,
        };
        DialogueManager::new(
            learner,
            backend,
            Arc::new(knowledge),
            Default::default(),
            subsystems,
            Default::default(),
        )
    }

    /// Issue #458: a reply the secondary served and a failing subsystem each
    /// give one line after the first reply, and none while nothing changes.
    #[tokio::test]
    async fn both_lines_are_reported_once() {
        let mut dm = dialogue_manager();
        let mut notes = OperatorNotes::default();

        dm.respond_to("why is the sky blue?").await.expect("reply");
        let lines = notes.after_reply(&dm);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].starts_with("Note: ") && lines[0].contains("the-secondary"));
        assert!(lines[1].starts_with("Warning: ") && lines[1].contains("engagement"));

        dm.respond_to("because of the air?").await.expect("reply");
        assert!(notes.after_reply(&dm).is_empty());
        assert_eq!(notes.subsystem_change(&dm), None);
    }
}
