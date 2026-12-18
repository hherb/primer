//! A turn dropped after its reply was recorded (issue #479): a Ctrl+C, a
//! voice-mode Stop or the GUI's cancel drops the turn's future while it
//! waits for the summary call or the save. The reply is already in the
//! session, so its save and its analysis must still happen: at the close,
//! or at the start of the next turn.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use futures::stream;
use primer_classifier::{EngagementClassifier, StubEngagementClassifier};
use primer_core::classifier::EngagementAssessment;
use primer_core::config::PedagogyConfig;
use primer_core::conversation::Turn;
use primer_core::error::Result;
use primer_core::inference::{GenerationParams, InferenceBackend, Prompt, TokenChunk, TokenStream};
use primer_core::learner::EngagementState;
use primer_core::storage::SessionStore;
use primer_storage::SqliteSessionStore;

use super::super::test_support::*;
use super::super::*;

/// How long the test lets a turn run before dropping it. The reply is a
/// ready stream, so the turn is parked in the summary call well within it.
const DROP_AFTER: Duration = Duration::from_millis(50);

/// Turns loaded before the exchange, enough for the summary to be due on
/// the first reply (two full default context windows).
const PRELOADED_TURNS: usize = 40;

/// Streams a one-chunk reply. Its first `summarize` call never returns,
/// which is where the test drops the turn; later calls answer at once.
struct HangsOnFirstSummary(AtomicBool);

#[async_trait]
impl InferenceBackend for HangsOnFirstSummary {
    fn name(&self) -> &str {
        "hangs-on-first-summary"
    }
    async fn is_available(&self) -> bool {
        true
    }
    async fn generate_stream(
        &self,
        _prompt: &Prompt,
        _params: &GenerationParams,
    ) -> Result<TokenStream> {
        let items: Vec<Result<TokenChunk>> = vec![Ok(chunk("ok.", false)), Ok(chunk("", true))];
        Ok(Box::pin(stream::iter(items)))
    }
    async fn summarize(&self, _turns: &[Turn], _target_chars: usize) -> Result<String> {
        if !self.0.swap(true, Ordering::Relaxed) {
            std::future::pending::<()>().await;
        }
        Ok("summary".into())
    }
}

/// A dialogue manager over a real in-memory session store, with a
/// classifier that always answers `FrustratedTrying`, whose first reply is
/// dropped in the summary call. Returns it with the store and the index of
/// the dropped exchange's child turn.
async fn dm_with_a_turn_dropped_after_its_reply() -> (DialogueManager, Arc<dyn SessionStore>, usize)
{
    let storage: Arc<dyn SessionStore> = Arc::new(
        SqliteSessionStore::open_for_locale(
            std::path::Path::new(":memory:"),
            primer_core::i18n::Locale::default(),
        )
        .unwrap(),
    );
    let classifier: Arc<dyn EngagementClassifier> = Arc::new(
        StubEngagementClassifier::with_response(EngagementAssessment {
            state: EngagementState::FrustratedTrying,
            confidence: 0.95,
            reasoning: None,
        }),
    );
    let mut subsystems = default_subsystems();
    subsystems.classifier = classifier;
    let mut dm = DialogueManager::new(
        test_learner(),
        Arc::new(HangsOnFirstSummary(AtomicBool::new(false))),
        Arc::new(EmptyKnowledge),
        DialogueManagerStores {
            session: Some(Arc::clone(&storage)),
            learner: None,
        },
        subsystems,
        PedagogyConfig::default(),
    );
    dm.session.turns = make_test_session_with_turns(PRELOADED_TURNS, dm.learner.profile.id).turns;

    let mut streamed = String::new();
    let dropped = tokio::time::timeout(
        DROP_AFTER,
        dm.respond_to_streaming("why?", |c| streamed.push_str(c)),
    )
    .await;
    assert!(dropped.is_err(), "the turn must be parked in the summary");
    assert_eq!(streamed, "ok.", "the reply streamed before the drop");
    assert_eq!(
        dm.session.turns.len(),
        PRELOADED_TURNS + 2,
        "the reply is recorded in the session"
    );
    (dm, storage, PRELOADED_TURNS)
}

/// The classification rows the store holds for the session.
async fn stored_assessments(
    dm: &DialogueManager,
    storage: &Arc<dyn SessionStore>,
) -> Vec<EngagementAssessment> {
    storage
        .load_recent_assessments(dm.session.id, dm.classifier_identifier(), 10)
        .await
        .unwrap()
}

#[tokio::test]
async fn the_close_analyses_a_turn_dropped_after_its_reply() {
    let (mut dm, storage, _) = dm_with_a_turn_dropped_after_its_reply().await;

    dm.close_session().await;

    assert_eq!(
        stored_assessments(&dm, &storage).await.len(),
        1,
        "the dropped exchange's classification row must be saved"
    );
    assert_eq!(
        dm.learner.current_engagement,
        EngagementState::FrustratedTrying,
        "and its result applied to the learner model"
    );
}

#[tokio::test]
async fn the_next_turn_analyses_a_turn_dropped_after_its_reply() {
    let (mut dm, storage, _) = dm_with_a_turn_dropped_after_its_reply().await;

    dm.respond_to_streaming("and then?", |_| {}).await.unwrap();

    // The dropped exchange's row is on disk before the new reply starts;
    // the new exchange's own row lands with its task, drained by the close.
    assert!(
        !stored_assessments(&dm, &storage).await.is_empty(),
        "the dropped exchange's classification row must be saved"
    );
    dm.close_session().await;
    assert_eq!(stored_assessments(&dm, &storage).await.len(), 2);
    let saved = storage.load_session(dm.session.id).await.unwrap().unwrap();
    assert_eq!(
        saved.turns.len(),
        PRELOADED_TURNS + 4,
        "both exchanges are saved once each"
    );
}

/// A turn that ran to its end owes nothing: its analysis is not run twice.
#[tokio::test]
async fn a_completed_turn_is_analysed_once() {
    let storage: Arc<dyn SessionStore> = Arc::new(
        SqliteSessionStore::open_for_locale(
            std::path::Path::new(":memory:"),
            primer_core::i18n::Locale::default(),
        )
        .unwrap(),
    );
    let mut dm = DialogueManager::new(
        test_learner(),
        Arc::new(RepeatingBackend),
        Arc::new(EmptyKnowledge),
        DialogueManagerStores {
            session: Some(Arc::clone(&storage)),
            learner: None,
        },
        default_subsystems(),
        PedagogyConfig::default(),
    );

    dm.respond_to_streaming("why?", |_| {}).await.unwrap();
    assert!(!dm.analysis_owed, "a completed turn owes no analysis");
    dm.close_session().await;

    assert_eq!(stored_assessments(&dm, &storage).await.len(), 1);
}

/// A turn dropped in the summary call has already saved its reply and
/// started its analysis, so the next turn does not wait for tasks that
/// only start when it does.
#[tokio::test]
async fn a_turn_dropped_in_the_summary_has_already_started_its_analysis() {
    let (dm, storage, _) = dm_with_a_turn_dropped_after_its_reply().await;

    assert!(!dm.analysis_owed, "nothing is owed after the drop");
    assert!(dm.classify_task.is_some(), "the classifier task is running");
    let saved = storage.load_session(dm.session.id).await.unwrap().unwrap();
    assert_eq!(saved.turns.len(), PRELOADED_TURNS + 2, "the reply is saved");
}

/// The summary is refreshed after the turn's save, so a refreshed
/// summary is saved too.
#[tokio::test]
async fn a_refreshed_summary_is_saved() {
    let storage: Arc<dyn SessionStore> = Arc::new(
        SqliteSessionStore::open_for_locale(
            std::path::Path::new(":memory:"),
            primer_core::i18n::Locale::default(),
        )
        .unwrap(),
    );
    let mut dm = DialogueManager::new(
        test_learner(),
        // Already past its hanging first call, so it answers at once.
        Arc::new(HangsOnFirstSummary(AtomicBool::new(true))),
        Arc::new(EmptyKnowledge),
        DialogueManagerStores {
            session: Some(Arc::clone(&storage)),
            learner: None,
        },
        default_subsystems(),
        PedagogyConfig::default(),
    );
    dm.session.turns = make_test_session_with_turns(PRELOADED_TURNS, dm.learner.profile.id).turns;

    dm.respond_to_streaming("why?", |_| {}).await.unwrap();

    let saved = storage.load_session(dm.session.id).await.unwrap().unwrap();
    assert_eq!(saved.summary, "summary");
    assert_eq!(
        saved.summary_through_turn_index,
        dm.session.summary_through_turn_index
    );
    assert!(
        saved.summary_through_turn_index > 0,
        "the summary was refreshed"
    );
}
