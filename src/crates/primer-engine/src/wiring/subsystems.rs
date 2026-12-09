//! Per-subsystem construction: engagement classifier, concept extractor,
//! and comprehension classifier. Each follows the identical
//! "main backend + optional per-subsystem `--*-backend` / `--*-model`
//! override" dispatch matrix documented per function.
//!
//! Split out of the flat `wiring` module (behaviour-preserving). The
//! shared `BackendParams` and the `build_backend` dispatch live in the
//! parent `wiring` module and `wiring::backend`; this file borrows them
//! via `super::`.

use std::sync::Arc;

use primer_classifier::{
    ClassifierSettings, EngagementClassifier, LlmEngagementClassifier, StubEngagementClassifier,
};
use primer_core::error::{PrimerError, Result};
use primer_core::inference::InferenceBackend;
use primer_extractor::{
    ConceptExtractor, ExtractorSettings, LlmConceptExtractor, StubConceptExtractor,
};

use super::BackendParams;
use super::backend::build_backend;
use super::notice::{BackendNotice, served_identity};

/// Why a subsystem's `--*-model` override has no effect, or `None` when it
/// does (or there is none). The subsystem resolves to the deterministic stub,
/// which takes no model, either because its own backend override is `stub` or
/// because none is set and the served kind is `stub` — a stub primary, or a
/// stub fallback serving alone under `PrimaryUnavailable` (issue #365). The
/// builders warn with it rather than drop the override silently; the stub
/// still wins.
pub(super) fn stub_ignores_model(
    served_kind: &str,
    backend_override: Option<&str>,
    model: Option<&str>,
) -> Option<&'static str> {
    model?;
    match (served_kind, backend_override) {
        (_, Some("stub")) => Some("the subsystem backend is stub"),
        ("stub", None) => Some("the served backend is stub"),
        _ => None,
    }
}

/// Construct the engagement classifier according to the dispatch matrix.
///
/// `main_backend_name` / `main_model` are the kind + model that actually
/// serve turns (`served_identity`) — the fallback's under
/// `BackendNotice::PrimaryUnavailable`, never the configured primary's
/// (#351). The same holds for `build_extractor` and `build_comprehension`.
///
/// | served kind  | --classifier-backend | --classifier-model | outcome                               |
/// |--------------|----------------------|--------------------|---------------------------------------|
/// | stub         | (unset)              | (any)              | StubEngagementClassifier              |
/// | *            | "stub"               | (any)              | StubEngagementClassifier              |
/// | *            | some(X)              | None               | error (model required for non-stub)   |
/// | *            | some(X)              | some(M)            | LlmEngagementClassifier(new backend X, model M) |
/// | non-stub     | (unset)              | None               | LlmEngagementClassifier(Arc::clone main) |
/// | non-stub     | (unset)              | some(M)            | LlmEngagementClassifier(new backend same type, model M) |
pub async fn build_classifier(
    main_backend: Arc<dyn InferenceBackend>,
    main_backend_name: &str,
    main_model: &str,
    params: &BackendParams,
    settings: ClassifierSettings,
) -> Result<Arc<dyn EngagementClassifier>> {
    if let Some(reason) = stub_ignores_model(
        main_backend_name,
        params.classifier_backend.as_deref(),
        params.classifier_model.as_deref(),
    ) {
        tracing::warn!(
            model = ?params.classifier_model,
            "--classifier-model ignored: {reason} (deterministic, no model)"
        );
    }

    match (main_backend_name, params.classifier_backend.as_deref()) {
        // Explicit stub override always wins regardless of main backend.
        (_, Some("stub")) => Ok(Arc::new(StubEngagementClassifier::new())),

        // Main backend is stub and no classifier backend specified → default to stub.
        // (LlmEngagementClassifier wrapping a stub backend would silently return
        // Unknown on every classify call — that's worse than a deterministic stub.)
        ("stub", None) => Ok(Arc::new(StubEngagementClassifier::new())),

        // Explicit non-stub classifier backend → need a model too.
        (_, Some(cls_backend_name)) => {
            let model = params.classifier_model.clone().ok_or_else(|| {
                PrimerError::Inference(
                    "a classifier model is required when the classifier backend is not stub \
                     (`--classifier-model`, or Settings → Classifier subsystem → Model)"
                        .into(),
                )
            })?;
            let cls_backend = build_backend(cls_backend_name, model.clone(), params).await?;
            Ok(Arc::new(LlmEngagementClassifier::new(
                cls_backend,
                model,
                settings,
            )))
        }

        // No --classifier-backend specified, main is not stub.
        (_, None) => {
            match params.classifier_model.as_deref() {
                // No model override → reuse the main backend via Arc::clone.
                // The classifier identifier becomes "llm:<main-name>:<main-model>".
                None => Ok(Arc::new(LlmEngagementClassifier::new(
                    Arc::clone(&main_backend),
                    main_model.to_string(),
                    settings,
                ))),
                // Model override only → construct a fresh backend of the same TYPE
                // with the override model, because InferenceBackend::generate() does
                // not accept a model argument — model is baked in at construction.
                Some(override_model) => {
                    let cls_backend =
                        build_backend(main_backend_name, override_model.to_string(), params)
                            .await?;
                    Ok(Arc::new(LlmEngagementClassifier::new(
                        cls_backend,
                        override_model.to_string(),
                        settings,
                    )))
                }
            }
        }
    }
}

/// Construct the concept extractor according to the same dispatch matrix
/// as `build_classifier`:
///
/// | served kind  | --extractor-backend | --extractor-model | outcome                                |
/// |--------------|---------------------|-------------------|----------------------------------------|
/// | stub         | (unset)             | (any)             | StubConceptExtractor                   |
/// | *            | "stub"              | (any)             | StubConceptExtractor                   |
/// | *            | some(X)             | None              | error (model required for non-stub)    |
/// | *            | some(X)             | some(M)           | LlmConceptExtractor(new backend X, model M) |
/// | non-stub     | (unset)             | None              | LlmConceptExtractor(Arc::clone main)   |
/// | non-stub     | (unset)             | some(M)           | LlmConceptExtractor(new backend same type, model M) |
pub async fn build_extractor(
    main_backend: Arc<dyn InferenceBackend>,
    main_backend_name: &str,
    main_model: &str,
    params: &BackendParams,
    settings: ExtractorSettings,
) -> Result<Arc<dyn ConceptExtractor>> {
    if let Some(reason) = stub_ignores_model(
        main_backend_name,
        params.extractor_backend.as_deref(),
        params.extractor_model.as_deref(),
    ) {
        tracing::warn!(
            model = ?params.extractor_model,
            "--extractor-model ignored: {reason} (deterministic, no model)"
        );
    }

    match (main_backend_name, params.extractor_backend.as_deref()) {
        (_, Some("stub")) => Ok(Arc::new(StubConceptExtractor::new())),
        ("stub", None) => Ok(Arc::new(StubConceptExtractor::new())),
        (_, Some(ext_backend_name)) => {
            let model = params.extractor_model.clone().ok_or_else(|| {
                PrimerError::Inference(
                    "an extractor model is required when the extractor backend is not stub \
                     (`--extractor-model`, or Settings → Extractor subsystem → Model)"
                        .into(),
                )
            })?;
            let ext_backend = build_backend(ext_backend_name, model.clone(), params).await?;
            Ok(Arc::new(LlmConceptExtractor::new(
                ext_backend,
                model,
                settings,
            )))
        }
        (_, None) => match params.extractor_model.as_deref() {
            None => Ok(Arc::new(LlmConceptExtractor::new(
                Arc::clone(&main_backend),
                main_model.to_string(),
                settings,
            ))),
            Some(override_model) => {
                let ext_backend =
                    build_backend(main_backend_name, override_model.to_string(), params).await?;
                Ok(Arc::new(LlmConceptExtractor::new(
                    ext_backend,
                    override_model.to_string(),
                    settings,
                )))
            }
        },
    }
}

/// Construct the comprehension classifier according to the same dispatch matrix
/// as `build_extractor`:
///
/// | served kind  | --comprehension-backend | --comprehension-model | outcome                                    |
/// |--------------|-------------------------|-----------------------|--------------------------------------------|
/// | stub         | (unset)                 | (any)                 | StubComprehensionClassifier                |
/// | *            | "stub"                  | (any)                 | StubComprehensionClassifier                |
/// | *            | some(X)                 | None                  | error (model required for non-stub)        |
/// | *            | some(X)                 | some(M)               | LlmComprehensionClassifier(new backend X, model M) |
/// | non-stub     | (unset)                 | None                  | LlmComprehensionClassifier(Arc::clone main) |
/// | non-stub     | (unset)                 | some(M)               | LlmComprehensionClassifier(new backend same type, model M) |
pub async fn build_comprehension(
    main_backend: Arc<dyn InferenceBackend>,
    main_backend_name: &str,
    main_model: &str,
    params: &BackendParams,
    settings: primer_comprehension::ComprehensionSettings,
) -> Result<Arc<dyn primer_comprehension::ComprehensionClassifier>> {
    if let Some(reason) = stub_ignores_model(
        main_backend_name,
        params.comprehension_backend.as_deref(),
        params.comprehension_model.as_deref(),
    ) {
        tracing::warn!(
            model = ?params.comprehension_model,
            "--comprehension-model ignored: {reason} (deterministic, no model)"
        );
    }

    match (main_backend_name, params.comprehension_backend.as_deref()) {
        (_, Some("stub")) => Ok(Arc::new(
            primer_comprehension::StubComprehensionClassifier::new(),
        )),
        ("stub", None) => Ok(Arc::new(
            primer_comprehension::StubComprehensionClassifier::new(),
        )),
        (_, Some(comp_backend_name)) => {
            let model = params.comprehension_model.clone().ok_or_else(|| {
                PrimerError::Inference(
                    "a comprehension model is required when the comprehension backend is not stub \
                     (`--comprehension-model`, or Settings → Comprehension subsystem → Model)"
                        .into(),
                )
            })?;
            let comp_backend = build_backend(comp_backend_name, model.clone(), params).await?;
            Ok(Arc::new(
                primer_comprehension::LlmComprehensionClassifier::new(
                    comp_backend,
                    model,
                    settings,
                ),
            ))
        }
        (_, None) => match params.comprehension_model.as_deref() {
            None => Ok(Arc::new(
                primer_comprehension::LlmComprehensionClassifier::new(
                    Arc::clone(&main_backend),
                    main_model.to_string(),
                    settings,
                ),
            )),
            Some(override_model) => {
                let comp_backend =
                    build_backend(main_backend_name, override_model.to_string(), params).await?;
                Ok(Arc::new(
                    primer_comprehension::LlmComprehensionClassifier::new(
                        comp_backend,
                        override_model.to_string(),
                        settings,
                    ),
                ))
            }
        },
    }
}

/// The settings for the three LLM subsystems [`build_served_subsystems`]
/// builds. The caller keeps its copy: the dialogue manager needs them too.
pub struct SubsystemSettings {
    pub classifier: ClassifierSettings,
    pub extractor: ExtractorSettings,
    pub comprehension: primer_comprehension::ComprehensionSettings,
}

/// The three LLM subsystems plus the served kind + model they were built on.
pub struct ServedSubsystems {
    /// What serves turns: the fallback's kind under
    /// `BackendNotice::PrimaryUnavailable`, else the configured primary's.
    pub served_kind: String,
    /// The served backend's model id (see [`served_identity`]).
    pub served_model: String,
    pub classifier: Arc<dyn EngagementClassifier>,
    pub extractor: Arc<dyn ConceptExtractor>,
    pub comprehension: Arc<dyn primer_comprehension::ComprehensionClassifier>,
}

/// Resolve what actually serves turns ([`served_identity`]) and build the
/// classifier, extractor and comprehension classifier on it, in that order.
///
/// `primary_kind` / `main_model` are the *configured* primary (the model
/// already rebound from any `*-pending` placeholder); `notice` is what
/// `build_main_backend` returned. Both binaries call this one helper, so
/// neither can hand the builders the unavailable primary's kind (#351, #364).
/// The error names the failing subsystem, e.g.
/// `"constructing concept extractor: …"`.
pub async fn build_served_subsystems(
    backend: &Arc<dyn InferenceBackend>,
    primary_kind: &str,
    main_model: &str,
    notice: Option<&BackendNotice>,
    params: &BackendParams,
    settings: &SubsystemSettings,
) -> std::result::Result<ServedSubsystems, String> {
    let (served_kind, served_model) =
        served_identity(primary_kind, main_model, notice, backend.name());
    let (kind, model) = (served_kind.as_str(), served_model.as_str());

    let classifier = build_classifier(
        Arc::clone(backend),
        kind,
        model,
        params,
        settings.classifier.clone(),
    )
    .await
    .map_err(|e| format!("constructing engagement classifier: {e}"))?;
    let extractor = build_extractor(
        Arc::clone(backend),
        kind,
        model,
        params,
        settings.extractor.clone(),
    )
    .await
    .map_err(|e| format!("constructing concept extractor: {e}"))?;
    let comprehension = build_comprehension(
        Arc::clone(backend),
        kind,
        model,
        params,
        settings.comprehension.clone(),
    )
    .await
    .map_err(|e| format!("constructing comprehension classifier: {e}"))?;

    Ok(ServedSubsystems {
        served_kind,
        served_model,
        classifier,
        extractor,
        comprehension,
    })
}
