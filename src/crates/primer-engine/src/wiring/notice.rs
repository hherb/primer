//! Operator-facing notices: the [`BackendNotice`] a main-backend build
//! reports, the [`served_identity`] it implies, and
//! [`subsystem_failure_notice`] for analysis subsystems that keep failing.

use primer_core::consts::pedagogy::SUBSYSTEM_FAILURE_NOTICE_STREAK;
use primer_core::subsystem::Subsystem;

/// A non-fatal degradation of the configured fallback / router legs,
/// returned by [`build_main_backend`](super::build_main_backend) so a UI can tell the user instead of
/// leaving it in a `tracing::warn!` nobody sees (issues #347, #338).
/// `reason` is the failed leg's construction error, rendered verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackendNotice {
    /// The configured fallback could not be built; the primary serves alone,
    /// so there is no fallback if it fails mid-session (plan `PrimaryAlone`).
    FallbackDropped { fallback: String, reason: String },
    /// The primary could not be built; every turn goes to the fallback
    /// (plan `SecondaryAlone`). `fallback_model` is its resolved model.
    PrimaryUnavailable {
        primary: String,
        fallback: String,
        fallback_model: Option<String>,
        reason: String,
    },
    /// Both legs built, but the fallback is the same backend and model as
    /// the primary, so it adds no protection: whatever takes the primary
    /// down takes the fallback down too (#352 item 2). The session runs
    /// unprotected. `fallback_model` is the resolved model (`None` for a
    /// backend that ignores it).
    FallbackIdentical {
        fallback: String,
        fallback_model: Option<String>,
    },
}

impl std::fmt::Display for BackendNotice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FallbackDropped { fallback, reason } => write!(
                f,
                "Fallback backend '{fallback}' is disabled for this session: {reason}"
            ),
            Self::PrimaryUnavailable {
                primary,
                fallback,
                reason,
                ..
            } => write!(
                f,
                "Backend '{primary}' is unavailable, so this session uses the \
                 fallback backend '{fallback}': {reason}"
            ),
            Self::FallbackIdentical {
                fallback,
                fallback_model,
            } => {
                let model = fallback_model
                    .as_deref()
                    .map(|m| format!(" with model '{m}'"))
                    .unwrap_or_default();
                write!(
                    f,
                    "Fallback backend '{fallback}'{model} is the same as the main backend, \
                     so it gives no protection if that fails. Choose a different fallback \
                     backend or model (`--fallback-backend` / `--fallback-model`, or \
                     Settings → Inference backend → Fallback backend / Fallback model)."
                )
            }
        }
    }
}

/// The `(backend kind, model)` that actually serves turns. Normally the
/// configured primary; but under [`BackendNotice::PrimaryUnavailable`] every
/// turn goes to the fallback, so return that instead. Both binaries feed it
/// to the subsystem builders (whose ids are provenance records, issue #351)
/// and the GUI sidebar shows it (issue #338). `served_name` is the
/// constructed backend's `name()`, used when the fallback has no model.
pub fn served_identity(
    kind: &str,
    main_model: &str,
    notice: Option<&BackendNotice>,
    served_name: &str,
) -> (String, String) {
    match notice {
        Some(BackendNotice::PrimaryUnavailable {
            fallback,
            fallback_model,
            ..
        }) => (
            fallback.clone(),
            fallback_model
                .clone()
                .unwrap_or_else(|| served_name.to_string()),
        ),
        _ => (kind.to_string(), main_model.to_string()),
    }
}

/// The operator-facing line for analysis subsystems that keep failing
/// (issue #352 item 4), or `None` when `failing` is empty. `failing` is
/// `DialogueManager::failing_subsystems`. English-only: the same deliberate
/// exception to the i18n discipline as [`BackendNotice`]'s `Display`
/// (CLAUDE.md). It names both the CLI flags and the GUI Settings section
/// of each subsystem (#341). `Subsystem::SessionStorage` gets a sentence
/// of its own: the session database refused to save the conversation or
/// its analysis results.
pub fn subsystem_failure_notice(failing: &[Subsystem]) -> Option<String> {
    let named: Vec<String> = failing
        .iter()
        .filter_map(|subsystem| {
            let (what, flag, section) = match subsystem {
                Subsystem::EngagementClassifier => {
                    ("engagement classifier", "classifier", "Classifier")
                }
                Subsystem::ConceptExtractor => ("concept extractor", "extractor", "Extractor"),
                Subsystem::ComprehensionClassifier => {
                    ("comprehension classifier", "comprehension", "Comprehension")
                }
                Subsystem::SessionStorage => return None,
            };
            Some(format!(
                "the {what} (`--{flag}-backend` / `--{flag}-model`, \
                 or Settings → {section} subsystem)"
            ))
        })
        .collect();
    let mut sentences = Vec::new();
    if !named.is_empty() {
        sentences.push(format!(
            "No usable results for {SUBSYSTEM_FAILURE_NOTICE_STREAK} or more calls in a row \
             from: {}. Check that each one's server is running and has its model, and that the \
             model answers in time with valid JSON; the log has the errors.",
            named.join("; ")
        ));
    }
    if failing.contains(&Subsystem::SessionStorage) {
        sentences.push(format!(
            "The session database refused {SUBSYSTEM_FAILURE_NOTICE_STREAK} or more saves in a \
             row, so some or all of the conversation, the learner model and the engagement, \
             concept and comprehension records are not being kept. Check \
             that its file and folder are writable and the disk is not full; the log has the \
             errors."
        ));
    }
    (!sentences.is_empty()).then(|| sentences.join(" "))
}
