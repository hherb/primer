//! Session lifecycle methods on `DialogueManager`: construction, opening,
//! resuming, closing, plus the small public accessors used by `--verbose`.
//!
//! The three lifecycle events (open / resume / close) all unconditionally
//! save the session and learner if stores are configured — unlike the
//! per-turn save site which gates on `learner_dirty`. Save failures emit
//! `tracing::warn!` rather than propagating, matching the soft-fail
//! posture used elsewhere.
//!
//! Break-suggestion timing decisions live in `decide_intent_at_with_pack`
//! — see `primer_core::session_timing` for the pure helper.

use std::sync::Arc;

use chrono::Utc;

use primer_core::config::PedagogyConfig;
use primer_core::conversation::{PedagogicalIntent, Session, Speaker, Turn};
use primer_core::error::Result;
use primer_core::inference::InferenceBackend;
use primer_core::knowledge::KnowledgeBase;
use primer_core::learner::LearnerModel;
use primer_core::subsystem::Subsystem;

use super::{DialogueManager, DialogueManagerStores, DialogueManagerSubsystems};
use crate::prompt_pack;

impl DialogueManager {
    /// Create a new dialogue manager for a session.
    ///
    /// `stores` bundles the optional `SessionStore` and `LearnerStore`;
    /// `subsystems` bundles the classifier and extractor along with
    /// their settings. Both bundles use `Arc<dyn …>` for the trait
    /// objects so the post-response spawned tasks can capture them
    /// without lifetime constraints — `tokio::spawn` requires `'static`.
    pub fn new(
        learner: LearnerModel,
        inference: Arc<dyn InferenceBackend>,
        knowledge: Arc<dyn KnowledgeBase>,
        stores: DialogueManagerStores,
        subsystems: DialogueManagerSubsystems,
        config: PedagogyConfig,
    ) -> Self {
        let session = Session::new(learner.profile.id);
        // `load_cached` returns a process-wide shared `Arc<dyn PromptPack>`
        // so successive `DialogueManager::new` calls in the same process
        // (tests, future multi-session flows) don't re-parse the embedded
        // TOML. PRIMER_PROMPTS_DIR bypasses the cache for translator
        // iteration.
        let prompt_pack = prompt_pack::load_cached(learner.profile.locale)
            .expect("prompt pack load failed; this should be impossible at runtime");
        Self {
            learner,
            session,
            inference,
            knowledge,
            storage: stores.session,
            learner_store: stores.learner,
            classifier: subsystems.classifier,
            classifier_settings: subsystems.classifier_settings,
            session_save_streak: Default::default(),
            learner_save_streak: Default::default(),
            analysis_save_streak: Arc::default(),
            classify_task: None,
            analysis_owed: false,
            extractor: subsystems.extractor,
            extractor_settings: subsystems.extractor_settings,
            post_response_task: None,
            comprehension: subsystems.comprehension,
            comprehension_settings: subsystems.comprehension_settings,
            vocab_settings: subsystems.vocab_settings,
            last_comprehension: None,
            last_break_suggested_at: None,
            secondary_served: Default::default(),
            #[cfg(test)]
            clock_override: None,
            config,
            last_extraction: None,
            learner_dirty: false,
            prompt_pack,
            embedder: subsystems.embedder,
        }
    }

    /// The opening move — the Primer greets the child and invites
    /// a topic. This is the very first turn in a session.
    pub async fn open_session(&mut self) -> Result<String> {
        let name = &self.learner.profile.name;
        let greeting = format!("Hello, {name}. What are you curious about today?");

        self.session.add_turn(Turn {
            speaker: Speaker::Primer,
            text: greeting.clone(),
            timestamp: Utc::now(),
            intent: Some(PedagogicalIntent::SocraticQuestion),
            concepts: vec![],
        });

        if let Some(ref store) = self.storage
            && let Err(e) = store.save_session(&self.session).await
        {
            tracing::warn!("session save failed: {e}");
        }
        if let Some(ref ls) = self.learner_store {
            // Lifecycle event: save unconditionally to materialise the row,
            // then reset the dirty flag — disk now reflects in-memory state.
            if let Err(e) = ls.save_learner(&self.learner).await {
                tracing::warn!("learner save failed (open_session): {e}");
            } else {
                self.learner_dirty = false;
            }
        }

        Ok(greeting)
    }

    /// Pick up an existing session loaded from storage. Replaces
    /// `open_session()` for resumed flows: no greeting is emitted, the
    /// loaded turns are kept in place, and `ended_at` is cleared so
    /// the session is "active again".
    ///
    /// If the loaded session has pre-window content the existing
    /// summary doesn't yet cover, this method refreshes the summary so
    /// the model has long-term memory of the conversation from turn
    /// one. A summary that already covers the current pre-window range
    /// is preserved verbatim — no point burning an LLM call to
    /// regenerate identical work.
    ///
    /// Note: this method does not reconcile the in-memory `LearnerModel`
    /// with `loaded.learner_id`. Loading the matching learner is the
    /// caller's job (`primer_engine::reconcile_persisted_learner`, which
    /// both binaries run before building the manager). The session's
    /// `learner_id` is preserved as loaded.
    pub async fn resume_session(&mut self, loaded: Session) -> Result<()> {
        // Drain tasks spawned by the outgoing session before swapping it out:
        // their turn indices point into that session, so applying them later
        // would write its concepts onto the resumed one's turns (issue #314).
        // The learner is the same child, so its updates still belong.
        self.await_pending_background().await;
        self.last_extraction = None;
        self.last_comprehension = None;
        self.session = loaded;
        self.session.ended_at = None;
        self.last_break_suggested_at = None;
        self.secondary_served.clear();
        self.refresh_summary_if_stale().await;

        // Rehydrate recent_assessments + current_engagement from persisted
        // classifications. Filtered by the current classifier's identifier (and
        // its legacy identifier, #316) so resuming with a different classifier starts a fresh trajectory rather
        // than mixing outputs from different classifiers.
        if let Some(store) = self.storage.clone() {
            match self.load_assessment_history(store.as_ref()).await {
                Ok(recent) => {
                    // Mirror the live path's confidence gate (`apply_assessment`):
                    // every Ok classification is persisted, including
                    // sub-threshold ones the live session correctly ignored.
                    // Adopting an unfiltered `latest.state` here could resume
                    // straight into e.g. a noisy low-confidence `Disengaging`,
                    // which — combined with the original `started_at` being
                    // hours old — would route the first resumed turn to
                    // `SessionClose`.
                    if let Some(latest) = recent
                        .iter()
                        .rev()
                        .find(|a| a.confidence >= self.classifier_settings.confidence_threshold)
                    {
                        self.learner.current_engagement = latest.state;
                    }
                    self.learner.recent_assessments = recent;
                }
                Err(e) => {
                    // Soft-fail like every other store call on this path: a
                    // resume with an empty trajectory beats aborting with the
                    // manager half-mutated (session already swapped in,
                    // summary possibly refreshed but not yet saved).
                    tracing::warn!("loading recent assessments failed during resume: {e}");
                }
            }
        }

        if let Some(ref store) = self.storage
            && let Err(e) = store.save_session(&self.session).await
        {
            tracing::warn!("session save failed during resume: {e}");
        }
        if let Some(ref ls) = self.learner_store {
            // Lifecycle event: save unconditionally, reset dirty.
            if let Err(e) = ls.save_learner(&self.learner).await {
                tracing::warn!("learner save failed (resume_session): {e}");
            } else {
                self.learner_dirty = false;
            }
        }
        Ok(())
    }

    /// The active classifier's stored trajectory for the current session,
    /// oldest first, at most `history_depth` rows: the rows under its
    /// identifier and, when those don't fill the window, the rows under its
    /// legacy identifier before them (issue #316).
    async fn load_assessment_history(
        &self,
        store: &dyn primer_core::storage::SessionStore,
    ) -> Result<Vec<primer_core::classifier::EngagementAssessment>> {
        let depth = self.classifier_settings.history_depth;
        let mut recent = store
            .load_recent_assessments(self.session.id, self.classifier.identifier(), depth)
            .await?;
        // shortcut: treats every legacy-id row as older than every current-id
        // row, which holds unless a pre-#316 build wrote to this DB afterwards;
        // upgrade to one multi-id query if that order ever matters.
        if let (Some(legacy), true) = (self.classifier.legacy_identifier(), recent.len() < depth) {
            let mut history = store
                .load_recent_assessments(self.session.id, legacy, depth - recent.len())
                .await?;
            history.append(&mut recent);
            recent = history;
        }
        Ok(recent)
    }

    /// Name of the secondary backend that served the most recent reply.
    /// `None` when the primary served it, when the backend has no
    /// secondary leg, or when the last turn failed (issue #352). A cancelled
    /// (dropped) turn leaves the previous value until the next attempt. Text
    /// that is shown but not recorded (a truncated attempt before a retry, a
    /// reply that broke mid-stream) is never marked. The GUI marks the reply
    /// with it; the CLI prints a note when it changes.
    pub fn last_secondary_served(&self) -> Option<String> {
        self.secondary_served.get()
    }

    /// The analysis subsystems whose last `SUBSYSTEM_FAILURE_NOTICE_STREAK`
    /// calls or more produced nothing usable (issue #352 item 4). Their
    /// errors never propagate, so without this a subsystem pointed at a
    /// dead server shows only in the log. Read live: a call counts when it
    /// ends, which for a turn's background calls is normally during the
    /// next turn. A classifier call cut off at its blocking timeout counts
    /// as a failure, and so does an extractor or comprehension call cut off
    /// at its `call_timeout` (issue #457 item 1). `Subsystem::SessionStorage`
    /// is named when the stores refused that many saves of one kind in a
    /// row: of the turns, of the learner model, or of the analysis results
    /// (issues #457 item 3, #469).
    pub fn failing_subsystems(&self) -> Vec<Subsystem> {
        super::apply::at_failure_streak(
            // Hand-listed: a new `Subsystem` variant needs an entry here.
            &[
                (
                    Subsystem::EngagementClassifier,
                    self.classifier.consecutive_failures(),
                ),
                (
                    Subsystem::ConceptExtractor,
                    self.extractor.consecutive_failures(),
                ),
                (
                    Subsystem::ComprehensionClassifier,
                    self.comprehension.consecutive_failures(),
                ),
                (
                    Subsystem::SessionStorage,
                    self.session_save_streak
                        .get()
                        .max(self.learner_save_streak.get())
                        .max(self.analysis_save_streak.get()),
                ),
            ],
            primer_core::consts::pedagogy::SUBSYSTEM_FAILURE_NOTICE_STREAK,
        )
    }

    /// Last `PedagogicalIntent` selected by `decide_intent` (used by `--verbose`).
    /// Returns `None` until at least one turn has been processed.
    pub fn last_intent(&self) -> Option<PedagogicalIntent> {
        self.session
            .turns
            .iter()
            .rev()
            .find(|t| t.speaker == Speaker::Primer)
            .and_then(|t| t.intent)
    }

    /// Most recent classifier output applied to the learner (used by `--verbose`).
    /// Returns `None` until at least one classification has completed.
    pub fn last_assessment(&self) -> Option<&primer_core::classifier::EngagementAssessment> {
        self.learner.recent_assessments.last()
    }

    /// Stable identifier of the active engagement classifier (used by `--verbose`).
    pub fn classifier_identifier(&self) -> &str {
        self.classifier.identifier()
    }

    /// Most recent extractor output applied to the learner (used by `--verbose`).
    /// Returns `None` until at least one extraction has completed.
    pub fn last_extraction(&self) -> Option<&primer_core::extractor::ConceptExtraction> {
        self.last_extraction.as_ref()
    }

    /// Stable identifier of the active concept extractor (used by `--verbose`).
    pub fn extractor_identifier(&self) -> &str {
        self.extractor.identifier()
    }

    /// Most recent comprehension result applied to the learner (used by `--verbose`).
    /// Cleared on `new` and `resume_session`. Returns `None` until the first
    /// completed exchange whose comprehension has been awaited.
    pub fn last_comprehension(&self) -> Option<&primer_core::comprehension::ComprehensionResult> {
        self.last_comprehension.as_ref()
    }

    /// Stable identifier of the active comprehension classifier (used by `--verbose`).
    pub fn comprehension_identifier(&self) -> &str {
        self.comprehension.identifier()
    }

    /// Stable identifier of the active embedder, or `None` when
    /// hybrid retrieval is disabled (`--embedder-backend none`).
    /// `Embedder` inherits `Named`, so `name()` is reachable via the
    /// trait object without an explicit `use`.
    pub fn embedder_identifier(&self) -> Option<&str> {
        self.embedder.as_deref().map(|e| e.name())
    }

    /// End the session gracefully. Drains the in-flight classifier and
    /// post-response tasks so the final turn's assessment and concepts land
    /// on disk, records `ended_at`, and
    /// (if storage is configured) fires a final save so the timestamp
    /// lands on disk. Save failures are logged via `tracing::warn!` rather
    /// than propagated — matching `respond_to_streaming`'s save-failure
    /// semantics.
    pub async fn close_session(&mut self) {
        // Drain the post-response classifier + extractor tasks spawned
        // after the most recent turn. Without this, a quick exit
        // ("respond_to_streaming" immediately followed by "close_session")
        // races the runtime shutdown and the last turn_classifications /
        // turn_concepts rows may never be persisted. Drained in parallel
        // — see await_pending_background for the wallclock argument.
        self.await_pending_background().await;

        self.session.ended_at = Some(Utc::now());
        if let Some(ref store) = self.storage {
            let session_id = self.session.id;
            let turn_count = self.session.turns.len();
            tracing::debug!(
                target: "primer_pedagogy::persistence",
                session_id = %session_id,
                turn_count,
                "close_session: saving final state"
            );
            match store.save_session(&self.session).await {
                Ok(()) => tracing::debug!(
                    target: "primer_pedagogy::persistence",
                    session_id = %session_id,
                    turn_count,
                    "close_session: save ok"
                ),
                Err(e) => tracing::warn!(
                    target: "primer_pedagogy::persistence",
                    session_id = %session_id,
                    turn_count,
                    error = %e,
                    "close_session: save failed"
                ),
            }
        }
        if let Some(ref ls) = self.learner_store {
            // Lifecycle event: final flush, save unconditionally and
            // reset dirty (the manager is going away but be tidy).
            if let Err(e) = ls.save_learner(&self.learner).await {
                tracing::warn!("learner save failed (close_session): {e}");
            } else {
                self.learner_dirty = false;
            }
        }
    }
}
