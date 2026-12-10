//! Shared wiring helpers for the Primer binaries.
//!
//! `primer-cli` and `primer-gui` both need the same backend-construction
//! matrix (main backend → classifier → extractor → comprehension →
//! embedder), the same filesystem path resolution for the per-learner
//! session DB, and the same learner-reconciliation logic on launch.
//!
//! This crate hosts those helpers so the two binaries stay in lockstep
//! without code duplication. The helpers are pure (or near-pure) and
//! carry no behaviour change versus their previous home in `primer-cli`.

pub mod env_files;
pub mod knowledge;
pub mod learner;
pub mod paths;
pub mod wiring;

pub use knowledge::open_prepared_kb;
pub use learner::{
    adopt_or_mint_learner_id, create_learner_with_id, parse_languages, reconcile_persisted_learner,
    verify_resume_locale_match,
};
pub use paths::{
    IN_MEMORY, KB_CACHE_DIR, KnowledgeDb, PRIMER_HOME_DIR, create_private_dir_all,
    ensure_session_db_dir, resolve_knowledge_db, resolve_session_db_path, seed_corpus_dir,
    should_show_first_run_banner, slug,
};
pub use wiring::{
    BackendNotice, BackendParams, ServedSubsystems, SubsystemSettings, build_backend,
    build_classifier, build_comprehension, build_extractor, build_fastembed_embedder,
    build_main_backend, build_ollama_embedder, build_openai_compat_embedder,
    build_served_subsystems, default_qairt_lib_dir, served_identity, subsystem_failure_notice,
};
