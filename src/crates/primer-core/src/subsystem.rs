//! The per-turn analysis subsystems (engagement classifier, concept
//! extractor, comprehension classifier) and the health signal they report.
//!
//! The three never propagate an error: each logs it and returns a
//! placeholder (an `Unknown`, zero-confidence assessment from the
//! classifier, an empty result from the other two). So a subsystem pointed
//! at a dead server would yield nothing usable with only a log line (issue
//! #352 item 4). Each LLM-backed implementation
//! keeps a [`FailureStreak`] and reports it through its trait's
//! `consecutive_failures`; the dialogue manager names the ones past
//! [`crate::consts::pedagogy::SUBSYSTEM_FAILURE_NOTICE_STREAK`].

/// One of the per-turn analysis subsystems.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Subsystem {
    EngagementClassifier,
    ConceptExtractor,
    ComprehensionClassifier,
    /// Not a subsystem of its own: the session (and learner) store, when
    /// it keeps refusing saves: of the turns or of the learner model (issue
    /// #469), or of what the three above produced (issue #457 item 3). The
    /// dialogue manager owns these streaks, because the saves are its.
    SessionStorage,
}

/// How many calls in a row a soft-failing subsystem has failed.
///
/// A backend error, unparseable output and a call that never returned all
/// count; see [`FailureStreak::call`].
#[derive(Debug, Default)]
pub struct FailureStreak(std::sync::atomic::AtomicU32);

impl FailureStreak {
    /// Start one call. Its outcome is recorded when the returned guard
    /// drops: a failure, unless [`PendingCall::ok`] was set. So a call that
    /// is cut off counts as the failure it is: the dialogue manager aborts
    /// a classifier call still running at its blocking timeout, and that
    /// call produced nothing.
    pub fn call(&self) -> PendingCall<'_> {
        PendingCall {
            streak: self,
            ok: false,
        }
    }

    /// The current streak; 0 after a success or before any call.
    pub fn get(&self) -> u32 {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// One subsystem call in flight; see [`FailureStreak::call`].
#[derive(Debug)]
pub struct PendingCall<'a> {
    streak: &'a FailureStreak,
    /// Set when the call produced a usable result. A success ends the streak.
    pub ok: bool,
}

impl Drop for PendingCall<'_> {
    fn drop(&mut self) {
        use std::sync::atomic::Ordering::Relaxed;
        if self.ok {
            self.streak.0.store(0, Relaxed);
        } else {
            self.streak.0.fetch_add(1, Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(streak: &FailureStreak, ok: bool) {
        streak.call().ok = ok;
    }

    #[test]
    fn failure_streak_counts_failures_in_a_row_and_a_success_ends_it() {
        let streak = FailureStreak::default();
        assert_eq!(streak.get(), 0);
        record(&streak, false);
        record(&streak, false);
        assert_eq!(streak.get(), 2);
        record(&streak, true);
        assert_eq!(streak.get(), 0);
        record(&streak, false);
        assert_eq!(streak.get(), 1);
    }

    #[test]
    fn a_call_dropped_without_an_outcome_is_a_failure() {
        let streak = FailureStreak::default();
        drop(streak.call());
        assert_eq!(streak.get(), 1);
        // Nothing is counted while the call is still in flight.
        let call = streak.call();
        assert_eq!(streak.get(), 1);
        drop(call);
        assert_eq!(streak.get(), 2);
    }
}
