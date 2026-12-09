//! The per-turn analysis subsystems (engagement classifier, concept
//! extractor, comprehension classifier) and the health signal they report.
//!
//! The three never propagate an error: each logs it and returns an empty
//! result, so a subsystem pointed at a dead server would stop recording
//! with only a log line (issue #352 item 4). Each LLM-backed implementation
//! keeps a [`FailureStreak`] and reports it through its trait's
//! `consecutive_failures`; the dialogue manager names the ones past
//! [`crate::consts::pedagogy::SUBSYSTEM_FAILURE_NOTICE_STREAK`].

/// One of the per-turn analysis subsystems.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subsystem {
    EngagementClassifier,
    ConceptExtractor,
    ComprehensionClassifier,
}

/// How many calls in a row a soft-failing subsystem has failed.
///
/// A backend error and unparseable output both count; see the module docs.
#[derive(Debug, Default)]
pub struct FailureStreak(std::sync::atomic::AtomicU32);

impl FailureStreak {
    /// Record one call's outcome. A success ends the streak.
    pub fn record(&self, ok: bool) {
        use std::sync::atomic::Ordering::Relaxed;
        if ok {
            self.0.store(0, Relaxed);
        } else {
            self.0.fetch_add(1, Relaxed);
        }
    }

    /// The current streak; 0 after a success or before any call.
    pub fn get(&self) -> u32 {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_streak_counts_failures_in_a_row_and_a_success_ends_it() {
        let streak = FailureStreak::default();
        assert_eq!(streak.get(), 0);
        streak.record(false);
        streak.record(false);
        assert_eq!(streak.get(), 2);
        streak.record(true);
        assert_eq!(streak.get(), 0);
        streak.record(false);
        assert_eq!(streak.get(), 1);
    }
}
