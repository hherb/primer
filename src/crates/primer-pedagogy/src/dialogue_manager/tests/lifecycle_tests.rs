//! Lifecycle tests for the dialogue manager: open_session, resume_session,
//! close_session, and the resume-flow summary refresh logic.

use std::sync::Arc;

use chrono::Utc;
use primer_core::config::PedagogyConfig;
use primer_core::conversation::{Speaker, Turn};
use primer_core::learner::EngagementState;
use primer_extractor::ExtractorSettings;
use uuid::Uuid;

use super::super::test_support::*;
use super::super::*;

#[tokio::test]
async fn close_session_fires_engine_save_with_ended_at() {
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![
        Ok(chunk("Hi", false)),
        Ok(chunk("", true)),
    ]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let store = Arc::new(CountingStore::new());
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores {
            session: Some(Arc::clone(&store) as Arc<dyn SessionStore>),
            learner: None,
        },
        default_subsystems(),
        PedagogyConfig::default(),
    );

    let _ = dm.respond_to_streaming("hello", |_| {}).await.unwrap();
    // First save fired during respond_to_streaming.
    let saves_after_response = store.save_count();

    dm.close_session().await;

    // close_session also fires a save, this time with ended_at populated.
    assert_eq!(store.save_count(), saves_after_response + 1);
    assert!(dm.session.ended_at.is_some());
}

#[tokio::test]
async fn open_session_fires_engine_save() {
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let store = Arc::new(CountingStore::new());
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores {
            session: Some(Arc::clone(&store) as Arc<dyn SessionStore>),
            learner: None,
        },
        default_subsystems(),
        PedagogyConfig::default(),
    );

    let _ = dm.open_session().await.unwrap();

    // The greeting turn was recorded and persisted.
    assert_eq!(store.save_count(), 1);
    assert_eq!(store.last_turn_count(), 1);
}

// ─── resume_session and summary refresh ──────────────────────────

#[tokio::test]
async fn resume_session_loads_turns_without_greeting() {
    // Resume picks up the loaded turns verbatim. No greeting is
    // prepended; the turn count after resume_session matches the
    // loaded session exactly.
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores::default(),
        default_subsystems(),
        PedagogyConfig::default(),
    );
    let learner_id = dm.learner.profile.id;
    let loaded = make_test_session_with_turns(5, learner_id);
    let loaded_id = loaded.id;
    dm.resume_session(loaded).await.unwrap();
    assert_eq!(dm.session.turns.len(), 5);
    assert_eq!(dm.session.id, loaded_id);
    // The Primer never said "Hello, ..." — turn 0 is from our test fixture.
    assert_eq!(dm.session.turns[0].text, "turn 0");
}

#[tokio::test]
async fn resume_session_clears_ended_at_and_persists() {
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let store = Arc::new(CountingStore::new());
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores {
            session: Some(Arc::clone(&store) as Arc<dyn SessionStore>),
            learner: None,
        },
        default_subsystems(),
        PedagogyConfig::default(),
    );
    let mut loaded = make_test_session_with_turns(3, dm.learner.profile.id);
    loaded.ended_at = Some(Utc::now());
    dm.resume_session(loaded).await.unwrap();
    assert!(dm.session.ended_at.is_none(), "ended_at should be cleared");
    assert_eq!(store.save_count(), 1, "resume should fire one save");
}

#[tokio::test]
async fn resume_session_preserves_loaded_learner_id() {
    // The in-memory LearnerModel comes from CLI flags; the loaded
    // Session might belong to a different learner_id. Resume must
    // keep the loaded learner_id (no silent override).
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores::default(),
        default_subsystems(),
        PedagogyConfig::default(),
    );
    let dm_learner_id = dm.learner.profile.id;
    let other_learner = Uuid::new_v4();
    assert_ne!(dm_learner_id, other_learner);
    let loaded = make_test_session_with_turns(2, other_learner);
    dm.resume_session(loaded).await.unwrap();
    assert_eq!(
        dm.session.learner_id, other_learner,
        "session learner_id should not be overwritten by the manager's learner"
    );
}

#[tokio::test]
async fn resume_session_triggers_summary_refresh_when_above_window() {
    // A loaded session with > context_window_turns should get its
    // summary refreshed unconditionally on resume so the Primer has
    // long-term memory of pre-window turns from turn one.
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores::default(),
        default_subsystems(),
        PedagogyConfig::default(),
    );
    // Window is 20; 25 turns gives 5 pre-window turns.
    let loaded = make_test_session_with_turns(25, dm.learner.profile.id);
    dm.resume_session(loaded).await.unwrap();
    assert_eq!(
        backend.summary_call_count(),
        1,
        "summary should refresh on resume"
    );
    assert!(
        !dm.session.summary.is_empty(),
        "summary should be populated after refresh"
    );
    assert_eq!(
        dm.session.summary_through_turn_index, 5,
        "summary boundary should land at total - window"
    );
}

#[tokio::test]
async fn resume_session_uses_small_context_window_for_qnn_backend() {
    // Step 1.2.5: a small-context backend (name starts with "qnn:") uses
    // the constrained recent-turn window instead of the global default
    // (20). The summary boundary lands at `total - window`, so for a
    // 25-turn session the boundary is `25 - window` — not the index 5
    // that the 20-turn default would produce. Reference the const so the
    // expectation tracks the value, not a stale literal.
    use primer_core::consts::pedagogy::DEFAULT_CONTEXT_WINDOW_TURNS_SMALL_CONTEXT as SMALL_WINDOW;
    let backend = std::sync::Arc::new(
        ScriptedBackend::new(vec![Ok(chunk("", true))]).with_name("qnn:test-model"),
    );
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores::default(),
        default_subsystems(),
        PedagogyConfig::default(),
    );
    let total = 25usize;
    let loaded = make_test_session_with_turns(total, dm.learner.profile.id);
    dm.resume_session(loaded).await.unwrap();
    assert_eq!(
        dm.session.summary_through_turn_index,
        total - SMALL_WINDOW,
        "qnn backend should use the small-context window: boundary at total({total}) - {SMALL_WINDOW}"
    );
}

#[tokio::test]
async fn resume_session_skips_summary_when_inside_first_window() {
    // Sessions that fit inside the active window have nothing to
    // summarize; resume must not waste an inference call.
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores::default(),
        default_subsystems(),
        PedagogyConfig::default(),
    );
    // Window is 20; 5 turns is well inside.
    let loaded = make_test_session_with_turns(5, dm.learner.profile.id);
    dm.resume_session(loaded).await.unwrap();
    assert_eq!(backend.summary_call_count(), 0);
    assert_eq!(dm.session.summary, "");
}

#[tokio::test]
async fn resume_session_skips_refresh_when_summary_already_current() {
    // Loaded session has 25 turns and a summary that already covers
    // turns[..5] — exactly the pre-window range. There is no new
    // pre-window content for the summary to absorb, so resume must
    // not burn an LLM call regenerating identical work.
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores::default(),
        default_subsystems(),
        PedagogyConfig::default(),
    );
    let mut loaded = make_test_session_with_turns(25, dm.learner.profile.id);
    loaded.summary = "Pre-existing summary covering turns 0..5.".to_string();
    loaded.summary_through_turn_index = 5;
    dm.resume_session(loaded).await.unwrap();
    assert_eq!(
        backend.summary_call_count(),
        0,
        "summary already covers the pre-window range; resume must not regenerate"
    );
    assert_eq!(
        dm.session.summary, "Pre-existing summary covering turns 0..5.",
        "existing summary must be preserved verbatim"
    );
}

#[tokio::test]
async fn resume_session_refreshes_when_existing_summary_is_stale() {
    // Loaded session has 30 turns and a summary that only covers
    // turns[..3]. The current pre-window range is turns[..10], so
    // there are 7 pre-window turns the summary doesn't yet know
    // about. Resume must refresh.
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores::default(),
        default_subsystems(),
        PedagogyConfig::default(),
    );
    let mut loaded = make_test_session_with_turns(30, dm.learner.profile.id);
    loaded.summary = "Stale summary covering only turns 0..3.".to_string();
    loaded.summary_through_turn_index = 3;
    dm.resume_session(loaded).await.unwrap();
    assert_eq!(backend.summary_call_count(), 1);
    assert_eq!(dm.session.summary_through_turn_index, 10);
}
/// A classifier whose id format changed keeps its history: rows stored under
/// the legacy id are read too, older than the rows under the current id
/// (issue #316).
#[tokio::test]
async fn resume_session_rehydrates_rows_stored_under_the_legacy_identifier() {
    let (states, current) =
        resume_with_legacy_rows(ClassifierSettings::default().history_depth).await;
    assert_eq!(
        states,
        [
            EngagementState::FrustratedTrying,
            EngagementState::Disengaging,
            EngagementState::Engaged,
        ],
        "legacy rows come first (oldest), then the current id's rows"
    );
    assert_eq!(current, EngagementState::Engaged);
}

/// The legacy read only fills what the current id's rows leave of the
/// window, keeping the newest legacy rows (issue #316).
#[tokio::test]
async fn resume_session_legacy_fill_is_capped_at_history_depth() {
    let (states, _) = resume_with_legacy_rows(2).await;
    assert_eq!(
        states,
        [EngagementState::Disengaging, EngagementState::Engaged]
    );
    let (states, _) = resume_with_legacy_rows(1).await;
    assert_eq!(
        states,
        [EngagementState::Engaged],
        "a full window skips the legacy read"
    );
}

/// Stores two legacy-id rows, one current-id row and one unrelated row, then
/// resumes with `history_depth` and returns the rehydrated states and the
/// resumed engagement.
async fn resume_with_legacy_rows(history_depth: usize) -> (Vec<EngagementState>, EngagementState) {
    use primer_classifier::{EngagementClassifier, StubEngagementClassifier};
    use primer_core::classifier::{EngagementAssessment, EngagementContext};
    use primer_core::storage::SessionStore;
    use primer_storage::SqliteSessionStore;

    const CURRENT_ID: &str = "llm:stub:m";
    const LEGACY_ID: &str = "llm:m";

    struct Renamed(StubEngagementClassifier);
    #[async_trait::async_trait]
    impl EngagementClassifier for Renamed {
        fn identifier(&self) -> &str {
            CURRENT_ID
        }
        fn legacy_identifier(&self) -> Option<&str> {
            Some(LEGACY_ID)
        }
        async fn classify(
            &self,
            ctx: EngagementContext<'_>,
        ) -> primer_core::error::Result<EngagementAssessment> {
            self.0.classify(ctx).await
        }
    }

    let storage: Arc<dyn SessionStore> = Arc::new(
        SqliteSessionStore::open_for_locale(
            std::path::Path::new(":memory:"),
            primer_core::i18n::Locale::default(),
        )
        .unwrap(),
    );

    // Three child turns: the first two classified before the id change, the
    // third after it. A fourth row under an unrelated id must stay out.
    let learner = test_learner();
    let mut session = Session::new(learner.profile.id);
    for _ in 0..3 {
        session.add_turn(Turn {
            speaker: Speaker::Child,
            text: "x".into(),
            timestamp: Utc::now(),
            intent: None,
            concepts: vec![],
        });
    }
    storage.save_session(&session).await.unwrap();
    for (turn_index, state, id) in [
        (0, EngagementState::FrustratedTrying, LEGACY_ID),
        (1, EngagementState::Disengaging, LEGACY_ID),
        (2, EngagementState::Engaged, CURRENT_ID),
        (2, EngagementState::FrustratedStuck, "llm:other-model"),
    ] {
        let assessment = EngagementAssessment {
            state,
            confidence: 0.9,
            reasoning: None,
        };
        storage
            .save_classification(session.id, turn_index, &assessment, id)
            .await
            .unwrap();
    }

    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let mut dm = DialogueManager::new(
        learner,
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores {
            session: Some(Arc::clone(&storage) as Arc<dyn SessionStore>),
            learner: None,
        },
        DialogueManagerSubsystems {
            classifier: Arc::new(Renamed(StubEngagementClassifier::new())),
            classifier_settings: ClassifierSettings {
                history_depth,
                ..ClassifierSettings::default()
            },
            extractor: stub_extractor(),
            extractor_settings: ExtractorSettings::default(),
            comprehension: stub_comprehension(),
            comprehension_settings: primer_comprehension::ComprehensionSettings::default(),
            vocab_settings: crate::VocabSettings::default(),
            embedder: None,
        },
        PedagogyConfig::default(),
    );
    let loaded = storage.load_session(session.id).await.unwrap().unwrap();
    dm.resume_session(loaded).await.unwrap();

    let states = dm
        .learner
        .recent_assessments
        .iter()
        .map(|a| a.state)
        .collect();
    (states, dm.learner.current_engagement)
}

#[tokio::test]
async fn resume_session_rehydrates_recent_assessments() {
    use primer_classifier::{EngagementClassifier, StubEngagementClassifier};
    use primer_core::classifier::EngagementAssessment;
    use primer_core::storage::SessionStore;
    use primer_storage::SqliteSessionStore;

    let storage: Arc<dyn SessionStore> = Arc::new(
        SqliteSessionStore::open_for_locale(
            std::path::Path::new(":memory:"),
            primer_core::i18n::Locale::default(),
        )
        .unwrap(),
    );
    let classifier: Arc<dyn EngagementClassifier> = Arc::new(StubEngagementClassifier::new());

    // Pre-seed: save a session with one child turn and one classification.
    let learner = test_learner();
    let mut session = Session::new(learner.profile.id);
    session.add_turn(Turn {
        speaker: Speaker::Child,
        text: "x".into(),
        timestamp: Utc::now(),
        intent: None,
        concepts: vec![],
    });
    storage.save_session(&session).await.unwrap();
    storage
        .save_classification(
            session.id,
            0,
            &EngagementAssessment {
                state: EngagementState::FrustratedTrying,
                confidence: 0.9,
                reasoning: Some("test".into()),
            },
            "stub",
        )
        .await
        .unwrap();

    // Create a DialogueManager and resume the persisted session.
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let settings = ClassifierSettings::default();
    let mut dm = DialogueManager::new(
        learner,
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores {
            session: Some(Arc::clone(&storage) as Arc<dyn SessionStore>),
            learner: None,
        },
        DialogueManagerSubsystems {
            classifier: Arc::clone(&classifier),
            classifier_settings: settings,
            extractor: stub_extractor(),
            extractor_settings: ExtractorSettings::default(),
            comprehension: stub_comprehension(),
            comprehension_settings: primer_comprehension::ComprehensionSettings::default(),
            vocab_settings: crate::VocabSettings::default(),
            embedder: None,
        },
        PedagogyConfig::default(),
    );

    let loaded = storage
        .load_session(session.id)
        .await
        .unwrap()
        .expect("must load");
    dm.resume_session(loaded).await.unwrap();

    // Verify rehydration.
    assert_eq!(
        dm.learner.recent_assessments.len(),
        1,
        "recent_assessments must be populated from the persisted classification"
    );
    assert_eq!(
        dm.learner.recent_assessments[0].state,
        EngagementState::FrustratedTrying,
        "rehydrated state must match what was saved"
    );
    assert_eq!(
        dm.learner.current_engagement,
        EngagementState::FrustratedTrying,
        "current_engagement must reflect the most recent rehydrated assessment"
    );
}

#[tokio::test]
async fn close_session_always_saves_learner_regardless_of_dirty() {
    // Lifecycle events flush unconditionally — they're explicit
    // checkpoints, not "save when dirty" sites.
    let (learner, store) = dirty_flag_test_setup(EngagementState::Engaged);
    let backend = std::sync::Arc::new(RepeatingBackend);
    let knowledge = std::sync::Arc::new(EmptyKnowledge);

    let mut dm = DialogueManager::new(
        learner,
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores {
            session: None,
            learner: Some(Arc::clone(&store) as Arc<dyn LearnerStore>),
        },
        default_subsystems(),
        PedagogyConfig::default(),
    );

    let _ = dm.open_session().await.unwrap();
    let after_open = store.save_count();
    dm.close_session().await;
    assert!(
        store.save_count() > after_open,
        "close_session must save unconditionally"
    );
}

/// Session-store spy that records `update_turn_concepts` calls so
/// tests can assert the extractor's persistence side effect. Also
/// records `save_comprehensions` calls so chain tests can assert
#[tokio::test]
async fn close_session_drains_extractor_task() {
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("Hi", true))]));
    let extractor = Arc::new(primer_extractor::StubConceptExtractor::with_response(
        ConceptExtraction {
            child_concepts: vec!["x".into()],
            primer_concepts: vec![],
        },
    ));
    let store = Arc::new(ConceptCapturingStore::new());

    let stores = DialogueManagerStores {
        session: Some(store.clone() as Arc<dyn primer_core::storage::SessionStore>),
        learner: None,
    };

    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        std::sync::Arc::new(EmptyKnowledge)
            as std::sync::Arc<dyn primer_core::knowledge::KnowledgeBase>,
        stores,
        subsystems_with_extractor(extractor as Arc<dyn ConceptExtractor>),
        PedagogyConfig::default(),
    );

    dm.respond_to("hi").await.unwrap();
    // close_session must drain so the extractor's update_turn_concepts
    // call has landed by the time close returns.
    dm.close_session().await;

    let captures = store.captured();
    assert!(
        !captures.is_empty(),
        "expected extraction to land before close returns"
    );
}

// ─── Chained post-response (extraction → comprehension) ──────────

// ─── Task 8: last_break_suggested_at + clock seam ────────────────

#[tokio::test]
async fn new_initialises_last_break_suggested_at_to_none() {
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores::default(),
        default_subsystems(),
        primer_core::config::PedagogyConfig::default(),
    );
    assert!(dm.last_break_suggested_at_for_test().is_none());
}

#[tokio::test]
async fn resume_session_clears_last_break_suggested_at() {
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("", true))]));
    let knowledge = std::sync::Arc::new(EmptyKnowledge);
    let mut dm = DialogueManager::new(
        test_learner(),
        backend.clone(),
        knowledge.clone(),
        DialogueManagerStores::default(),
        default_subsystems(),
        primer_core::config::PedagogyConfig::default(),
    );
    dm.set_last_break_suggested_at_for_test(Some(chrono::Utc::now()));
    assert!(dm.last_break_suggested_at_for_test().is_some());

    let session_to_resume = primer_core::conversation::Session::new(dm.learner.profile.id);
    dm.resume_session(session_to_resume).await.unwrap();

    assert!(
        dm.last_break_suggested_at_for_test().is_none(),
        "resume_session should clear last_break_suggested_at"
    );
}

/// Issue #314: a post-response task spawned in the previous session must
/// not be applied to a session swapped in by `resume_session` — its turn
/// indices point into the old session, and they are in bounds for any
/// resumed session with ≥2 turns.
#[tokio::test]
async fn resume_session_does_not_apply_previous_sessions_pending_extraction() {
    let backend = std::sync::Arc::new(ScriptedBackend::new(vec![Ok(chunk("Hi!", true))]));
    let extractor = Arc::new(primer_extractor::StubConceptExtractor::with_response(
        ConceptExtraction {
            child_concepts: vec!["gravity".into()],
            primer_concepts: vec!["physics".into()],
        },
    ));
    let mut dm = DialogueManager::new(
        test_learner(),
        backend,
        std::sync::Arc::new(EmptyKnowledge),
        DialogueManagerStores::default(),
        subsystems_with_extractor(extractor as Arc<dyn ConceptExtractor>),
        PedagogyConfig::default(),
    );
    dm.respond_to("tell me about gravity").await.unwrap();

    let learner_id = dm.learner.profile.id;
    dm.resume_session(make_test_session_with_turns(4, learner_id))
        .await
        .unwrap();
    // Whatever is still pending would be applied at the next turn's start.
    dm.await_pending_background().await;

    for turn in &dm.session.turns {
        assert!(
            turn.concepts.is_empty(),
            "old exchange's concepts leaked into resumed turn {turn:?}"
        );
    }
    assert!(dm.last_extraction().is_none());
    assert!(dm.last_comprehension().is_none());
    // Drained, not aborted: the same child still learned the concept.
    assert!(
        dm.learner
            .concepts
            .iter()
            .any(|c| c.concept_id == "gravity"),
        "outgoing exchange's concepts should still reach the learner"
    );
}

/// A manager over a session store and a learner store, both refusable.
fn manager_with_refusable_stores(
    store: &Arc<ConceptCapturingStore>,
    learner_store: &Arc<CountingLearnerStore>,
) -> DialogueManager {
    DialogueManager::new(
        test_learner(),
        Arc::new(RepeatingBackend),
        Arc::new(EmptyKnowledge),
        DialogueManagerStores {
            session: Some(store.clone() as Arc<dyn SessionStore>),
            learner: Some(learner_store.clone() as Arc<dyn primer_core::storage::LearnerStore>),
        },
        default_subsystems(),
        PedagogyConfig::default(),
    )
}

/// #474 follow-up: the open / resume / close saves count like the turn
/// saves, so a store that refuses only those (a session opened, resumed
/// and closed without a turn) is reported, by the session saves' streak.
#[tokio::test]
async fn refused_lifecycle_session_saves_are_reported() {
    use primer_core::consts::pedagogy::SUBSYSTEM_FAILURE_NOTICE_STREAK;
    use primer_core::subsystem::Subsystem;
    assert_eq!(
        SUBSYSTEM_FAILURE_NOTICE_STREAK, 3,
        "one save per lifecycle event"
    );

    let store = Arc::new(ConceptCapturingStore::new());
    let learner_store = Arc::new(CountingLearnerStore::new());
    let mut dm = manager_with_refusable_stores(&store, &learner_store);
    store.refuse_saves(true);

    dm.open_session().await.unwrap();
    let loaded = dm.session.clone();
    dm.resume_session(loaded).await.unwrap();
    assert_eq!(dm.failing_subsystems(), vec![]);
    dm.close_session().await;
    assert_eq!(dm.failing_subsystems(), vec![Subsystem::SessionStorage]);
}

/// The same for the learner saves the three lifecycle events make.
#[tokio::test]
async fn refused_lifecycle_learner_saves_are_reported() {
    use primer_core::subsystem::Subsystem;

    let store = Arc::new(ConceptCapturingStore::new());
    let learner_store = Arc::new(CountingLearnerStore::new());
    let mut dm = manager_with_refusable_stores(&store, &learner_store);
    learner_store.refuse_saves(true);

    dm.open_session().await.unwrap();
    let loaded = dm.session.clone();
    dm.resume_session(loaded).await.unwrap();
    dm.close_session().await;
    // One refused save per lifecycle event, counted in the learner streak.
    assert_eq!(dm.learner_save_streak.get(), 3);
    assert_eq!(dm.failing_subsystems(), vec![Subsystem::SessionStorage]);
}

/// A good lifecycle save ends a streak the turn saves built up.
#[tokio::test]
async fn a_good_close_save_ends_the_streak() {
    use primer_core::consts::pedagogy::SUBSYSTEM_FAILURE_NOTICE_STREAK;
    use primer_core::subsystem::Subsystem;

    let store = Arc::new(ConceptCapturingStore::new());
    let learner_store = Arc::new(CountingLearnerStore::new());
    let mut dm = manager_with_refusable_stores(&store, &learner_store);
    store.refuse_saves(true);
    for _ in 0..SUBSYSTEM_FAILURE_NOTICE_STREAK {
        dm.respond_to_streaming("why?", |_| {}).await.unwrap();
        dm.await_pending_background().await;
    }
    assert_eq!(dm.failing_subsystems(), vec![Subsystem::SessionStorage]);
    // The session saves alone reached the threshold, not only the
    // analysis saves the same store refuses.
    assert!(dm.session_save_streak.get() >= SUBSYSTEM_FAILURE_NOTICE_STREAK);
    let analysis_streak = dm.analysis_save_streak.get();
    assert!(analysis_streak >= SUBSYSTEM_FAILURE_NOTICE_STREAK);

    store.refuse_saves(false);
    dm.close_session().await;
    // The close makes no analysis save, so that streak is unchanged.
    // Only the session saves' streak ended.
    assert_eq!(dm.analysis_save_streak.get(), analysis_streak);
    assert_eq!(dm.session_save_streak.get(), 0);
}
