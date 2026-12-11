//! Issue #341: engine construction errors reach both frontends verbatim
//! (CLI stderr and the desktop GUI's inline error / notice banner), so
//! every actionable hint must name BOTH the CLI flag and the GUI Settings
//! field — a GUI user has no flags, a CLI user has no Settings modal.
use super::*;
use primer_classifier::ClassifierSettings;
use primer_comprehension::ComprehensionSettings;
use primer_core::error::Result;
use primer_extractor::ExtractorSettings;
use std::sync::Arc;

/// `BackendParams` with only the subsystem overrides varying.
fn params(subsystem_backend: Option<&str>) -> BackendParams {
    BackendParams {
        api_key: None,
        ollama_url: "http://localhost:11434".into(),
        openai_compat_url: "http://localhost:8000".into(),
        openai_compat_api_key: None,
        deepseek_api_key: None,
        classifier_backend: subsystem_backend.map(String::from),
        classifier_model: None,
        extractor_backend: subsystem_backend.map(String::from),
        extractor_model: None,
        comprehension_backend: subsystem_backend.map(String::from),
        comprehension_model: None,
        qnn_bundle_dir: None,
        qnn_qairt_lib_dir: None,
        gguf_path: None,
        llamacpp_gpu_layers: None,
        llamacpp_n_ctx: None,
        reasoning_markers: Vec::new(),
        fallback_backend: None,
        fallback_model: None,
        router_mode: primer_core::router::RouterMode::LocalOnly,
        primary_ttft_budget_ms: None,
    }
}

/// The error text of a `Result` that must have failed.
fn err_text<T>(r: Result<T>) -> String {
    match r {
        Ok(_) => panic!("expected an error"),
        Err(e) => e.to_string(),
    }
}

/// Pins the dual rendering: the CLI flag AND the GUI Settings path.
fn assert_names_both(msg: &str, flag: &str, settings_path: &str) {
    assert!(msg.contains(flag), "CLI flag {flag:?} missing: {msg}");
    assert!(
        msg.contains(&format!("Settings → {settings_path}")),
        "GUI Settings path {settings_path:?} missing: {msg}"
    );
}

/// A feature-gated hint must say how to rebuild BOTH binaries.
fn assert_names_both_crates(msg: &str, feature: &str) {
    assert!(msg.contains(&format!("primer-cli/{feature}")), "{msg}");
    assert!(msg.contains(&format!("primer-gui/{feature}")), "{msg}");
}

#[test]
fn fallback_model_required_names_flag_and_setting() {
    let msg = resolve_fallback_model("ollama", None).unwrap_err();
    assert_names_both(
        &msg,
        "--fallback-model",
        "Inference backend → Fallback model",
    );
}

#[tokio::test]
async fn router_secondary_required_names_flag_and_setting() {
    let mut p = params(None);
    p.router_mode = primer_core::router::RouterMode::Hybrid;
    let msg = err_text(build_main_backend("stub", "m".into(), &p).await);
    assert_names_both(
        &msg,
        "--fallback-backend",
        "Inference backend → Fallback backend",
    );
}

#[tokio::test]
async fn cloud_key_required_names_flag_env_and_setting() {
    let msg = err_text(build_backend("cloud", "m".into(), &params(None)).await);
    assert_names_both(&msg, "--api-key", "Inference backend → API key");
    assert!(msg.contains("ANTHROPIC_API_KEY"), "{msg}");
}

#[tokio::test]
async fn subsystem_model_required_names_flag_and_setting() {
    let p = params(Some("ollama"));
    let main = build_backend("stub", "m".into(), &p).await.unwrap();

    let c = build_classifier(
        Arc::clone(&main),
        "stub",
        "m",
        &p,
        ClassifierSettings::default(),
    );
    assert_names_both(
        &err_text(c.await),
        "--classifier-model",
        "Classifier subsystem → Model",
    );

    let e = build_extractor(
        Arc::clone(&main),
        "stub",
        "m",
        &p,
        ExtractorSettings::default(),
    );
    assert_names_both(
        &err_text(e.await),
        "--extractor-model",
        "Extractor subsystem → Model",
    );

    let k = build_comprehension(main, "stub", "m", &p, ComprehensionSettings::default());
    assert_names_both(
        &err_text(k.await),
        "--comprehension-model",
        "Comprehension subsystem → Model",
    );
}

#[cfg(not(feature = "qnn"))]
#[tokio::test]
async fn qnn_feature_hint_names_both_crates() {
    let msg = err_text(build_backend("qnn", "m".into(), &params(None)).await);
    assert_names_both_crates(&msg, "qnn");
}

#[cfg(not(feature = "llamacpp"))]
#[tokio::test]
async fn llamacpp_feature_hint_names_both_crates() {
    let msg = err_text(build_backend("llamacpp", "m".into(), &params(None)).await);
    assert_names_both_crates(&msg, "llamacpp");
}

#[cfg(not(feature = "embedding"))]
#[test]
fn fastembed_feature_hint_names_both_crates() {
    let msg = build_fastembed_embedder(None).err().unwrap();
    assert_names_both_crates(&msg, "embedding");
}

#[cfg(not(feature = "ollama-embedding"))]
#[tokio::test]
async fn ollama_embedder_feature_hint_names_both_crates() {
    let msg = build_ollama_embedder(None, None).await.err().unwrap();
    assert_names_both_crates(&msg, "ollama-embedding");
}

#[cfg(not(feature = "openai-compat-embedding"))]
#[tokio::test]
async fn openai_compat_embedder_feature_hint_names_both_crates() {
    let msg = build_openai_compat_embedder(None, None, None)
        .await
        .err()
        .unwrap();
    assert_names_both_crates(&msg, "openai-compat-embedding");
}

#[cfg(feature = "openai-compat-embedding")]
#[tokio::test]
async fn openai_compat_embedder_model_required_names_flag_and_setting() {
    let msg = build_openai_compat_embedder(None, None, None)
        .await
        .err()
        .unwrap();
    assert_names_both(&msg, "--embedder-openai-compat-model", "Embedder → Model");
}

/// The GUI has no inline DeepSeek key field, so the hint must name the env
/// var (and the files both binaries auto-load) as well as the CLI flag.
#[tokio::test]
async fn deepseek_missing_key_names_env_var_and_flag() {
    let msg = err_text(build_backend("deepseek", "deepseek-flash".into(), &params(None)).await);
    assert!(msg.contains("DEEPSEEK_API_KEY"), "{msg}");
    assert!(msg.contains("~/.primer_env"), "{msg}");
    assert!(msg.contains("--deepseek-api-key"), "{msg}");
}

#[tokio::test]
async fn deepseek_builds_with_key() {
    let p = BackendParams {
        deepseek_api_key: Some("k".into()),
        ..params(None)
    };
    let backend = build_backend("deepseek", "deepseek-flash".into(), &p)
        .await
        .expect("deepseek backend builds with a key");
    assert_eq!(backend.name(), "openai-compat");
}

/// An empty `DEEPSEEK_API_KEY=` (as `.env.example` ships it) is no key: it
/// must surface the missing-key hint, not build and 401 on the first turn.
#[tokio::test]
async fn deepseek_blank_key_is_missing() {
    for blank in ["", "  "] {
        let p = BackendParams {
            deepseek_api_key: Some(blank.into()),
            ..params(None)
        };
        let msg = err_text(build_backend("deepseek", "deepseek-flash".into(), &p).await);
        assert!(msg.contains("DEEPSEEK_API_KEY"), "{msg}");
    }
}

#[tokio::test]
async fn cloud_blank_key_is_missing() {
    let p = BackendParams {
        api_key: Some(String::new()),
        ..params(None)
    };
    let msg = err_text(build_backend("cloud", "m".into(), &p).await);
    assert!(msg.contains("ANTHROPIC_API_KEY"), "{msg}");
}

/// Issue #352 item 4: the notice for subsystems that keep failing names,
/// for each one, its CLI flags and its Settings section; healthy
/// subsystems produce no notice at all.
#[test]
fn subsystem_failure_notice_names_flags_and_settings_for_each_failing_subsystem() {
    use primer_core::subsystem::Subsystem;

    assert_eq!(subsystem_failure_notice(&[]), None);

    let one = subsystem_failure_notice(&[Subsystem::ConceptExtractor]).unwrap();
    assert!(
        one.starts_with("No usable results for 3 or more calls in a row from: the concept"),
        "{one}"
    );
    // A slow model and broken JSON count too, not only a dead server.
    assert!(one.contains("answers in time with valid JSON"), "{one}");
    assert!(
        one.contains("`--extractor-backend` / `--extractor-model`"),
        "{one}"
    );
    assert!(one.contains("Settings → Extractor subsystem"), "{one}");
    assert!(!one.contains("classifier"), "names only what fails: {one}");

    let rest = subsystem_failure_notice(&[
        Subsystem::EngagementClassifier,
        Subsystem::ComprehensionClassifier,
    ])
    .unwrap();
    for part in [
        "the engagement classifier (`--classifier-backend` / `--classifier-model`",
        "Settings → Classifier subsystem",
        "the comprehension classifier (`--comprehension-backend` / `--comprehension-model`",
        "Settings → Comprehension subsystem",
    ] {
        assert!(rest.contains(part), "missing {part:?} in: {rest}");
    }
    assert!(
        rest.find("engagement classifier") < rest.find("; the comprehension classifier"),
        "in the order given, joined by \"; \": {rest}"
    );

    // A store that refuses saves (issues #457 item 3, #469) gets a sentence
    // of its own, alone or after the subsystems'.
    let store = subsystem_failure_notice(&[Subsystem::SessionStorage]).unwrap();
    assert!(
        store.starts_with("The session database refused 3 or more saves in a row"),
        "{store}"
    );
    assert!(!store.contains("No usable results"), "{store}");
    // Issue #469: the turns and the learner model go unsaved too.
    assert!(
        store.contains("the conversation, the learner model and"),
        "{store}"
    );
    let both = subsystem_failure_notice(&[Subsystem::ConceptExtractor, Subsystem::SessionStorage])
        .unwrap();
    assert!(
        both.starts_with("No usable results")
            && both.contains("the errors. The session database refused"),
        "{both}"
    );
}
