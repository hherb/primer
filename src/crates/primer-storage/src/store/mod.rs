//! Internal `store` module: `SqliteSessionStore` plus the trait impls
//! and helpers that operate on it.
//!
//! See the crate-level docs in `lib.rs` for the locking and error
//! conventions. Sub-modules under `store::*` split the impl by axis
//! (`session_save`, `session_load`, `session_search`, `learner`) plus
//! pure helpers (`conv`, `embeddings`); FTS5 sanitisation lives in
//! `primer_core::fts_util`.

mod conv;
mod embeddings;
mod learner;
mod session;
mod session_load;
mod session_save;
mod session_search;

use std::cell::Cell;
use std::path::Path;
use std::sync::Mutex;

use primer_core::error::{PrimerError, Result};
use rusqlite::{Connection, OpenFlags};

thread_local! {
    /// Per-OS-thread counter incremented by every
    /// `SqliteSessionStore::open_for_locale` call.
    ///
    /// Visible only via [`__session_store_open_count_for_tests`]; used
    /// by the GUI's `resume_session` test to pin the one-open invariant
    /// (issue #86). Thread-local — not a process-wide atomic — because
    /// `cargo test` runs tests in parallel across OS threads and a
    /// global counter would race. Each `#[tokio::test]` runs on its own
    /// OS thread with a default `current_thread` runtime, so all opens
    /// within one test are observed on the same thread.
    static SESSION_STORE_OPEN_COUNT: Cell<usize> = const { Cell::new(0) };
}

/// Read the calling thread's session-store open counter.
///
/// **Test-only API.** Tests snapshot this before a flow and assert the
/// delta after; production code must not consult it. The `__` prefix
/// and `#[doc(hidden)]` attribute mark this as not part of the public
/// surface — it's `pub` only because the GUI's regression test for
/// issue #86 lives in a different crate.
///
/// The counter is thread-local, so it only behaves predictably inside
/// `#[tokio::test]` (the default `current_thread` runtime keeps every
/// `await` on one OS thread). Calling this from a `multi_thread`
/// runtime or from arbitrary async code will read whatever the
/// *current* thread happens to have observed, not a process-wide total.
#[doc(hidden)]
pub fn __session_store_open_count_for_tests() -> usize {
    SESSION_STORE_OPEN_COUNT.with(|c| c.get())
}

/// Read a concept's `concept_language_tag` from a session DB by name.
///
/// **Test-only API.** Used by the GUI's cross-crate end-to-end test
/// for issue #87 (resume_inherits_persisted_locale_end_to_end) to
/// inspect the on-disk artefact without pulling rusqlite into the
/// `primer-gui` crate's dev-deps. Opens a transient read-only
/// connection on the file at `path`, queries the `concepts` table by
/// `name`, and returns the tag — or `None` if no such row exists.
///
/// Production code must not call this. The `__` prefix and
/// `#[doc(hidden)]` attribute mark it as not part of the public
/// surface.
#[doc(hidden)]
pub fn __concept_language_tag_for_tests(path: &Path, name: &str) -> Option<String> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    conn.query_row(
        "SELECT concept_language_tag FROM concepts WHERE name = ?1",
        rusqlite::params![name],
        |r| r.get::<_, String>(0),
    )
    .ok()
}

/// SQLite-backed session store.
///
/// Each store is scoped to a single `Locale`. The application invariant
/// is one learner per DB file, and one learner has one locale, so the
/// store's locale matches the learner's. The locale is used as the
/// `concept_language_tag` value when concepts are first inserted into
/// the shared `concepts` table — `INSERT OR IGNORE` semantics mean the
/// first locale to introduce a concept name owns the tag forever.
#[derive(Debug)]
pub struct SqliteSessionStore {
    conn: Mutex<Connection>,
    locale: primer_core::i18n::Locale,
}

impl SqliteSessionStore {
    /// Open (or create) a session store at `path`, defaulting to the
    /// English locale. Back-compat shim for callers that pre-date the
    /// locale-aware API.
    #[deprecated(
        since = "0.1.0",
        note = "use open_for_locale to make the locale explicit; the shim defaults to English and would silently mis-tag concepts inserted into a non-English DB"
    )]
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_for_locale(path, primer_core::i18n::Locale::default())
    }

    /// Open (or create) a session store at `path` scoped to `locale`.
    /// Use `:memory:` for an in-memory database.
    ///
    /// Creates the schema if missing, sets `PRAGMA foreign_keys = ON`,
    /// asserts/sets `PRAGMA user_version`, and applies the v2 through
    /// current (`schema::USER_VERSION`) migrations to bring older DBs up
    /// to date. The migrations are idempotent — safe to run on a fresh DB
    /// or any older one. A version
    /// newer than this build understands is a hard error rather than a
    /// silent downgrade.
    pub fn open_for_locale(path: &Path, locale: primer_core::i18n::Locale) -> Result<Self> {
        SESSION_STORE_OPEN_COUNT.with(|c| c.set(c.get() + 1));
        let conn = Connection::open(path)
            .map_err(|e| PrimerError::Storage(format!("open failed: {e}")))?;

        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(|e| PrimerError::Storage(format!("PRAGMA foreign_keys failed: {e}")))?;

        // Read existing user_version. A fresh DB returns 0; v1 DBs from
        // before the rolling-summary work return 1; current builds stamp
        // `USER_VERSION` (9 today) once the migration chain below has run.
        let existing_version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(|e| PrimerError::Storage(format!("read user_version failed: {e}")))?;

        if existing_version > crate::schema::USER_VERSION {
            return Err(PrimerError::Storage(format!(
                "incompatible schema version: file is at user_version={existing_version}, this build expects {}",
                crate::schema::USER_VERSION
            )));
        }

        conn.execute_batch(crate::schema::SCHEMA_SQL)
            .map_err(|e| PrimerError::Storage(format!("schema creation failed: {e}")))?;

        // v2 migrations: idempotent on every open. Adds summary columns
        // and the FTS5 turn-text index if not already present.
        crate::schema::apply_v2_migrations(&conn)?;

        // v3 migrations: idempotent on every open. Adds engagement_states,
        // classifiers, and turn_classifications tables.
        crate::schema::apply_v3_migrations(&conn)?;

        // v4 migrations: idempotent on every open. Adds understanding_depths,
        // learners, and learner_concepts tables (schema-only — adoption of
        // existing-session learner_id is the CLI's job).
        crate::schema::apply_v4_migrations(&conn)?;

        // v5 migrations: idempotent on every open. Adds
        // comprehension_classifiers and turn_comprehensions tables for
        // per-concept comprehension assessments.
        crate::schema::apply_v5_migrations(&conn)?;

        // v6 migrations: idempotent on every open. Adds
        // learners.locale and concepts.concept_language_tag columns
        // (default 'en' for pre-v6 rows) for the i18n architecture.
        crate::schema::apply_v6_migrations(&conn)?;

        // v7 migrations: idempotent on every open. Adds
        // learner_concepts.box_level (default 0 for pre-v7 rows) for
        // the Leitner-box spaced-repetition vocabulary feature.
        crate::schema::apply_v7_migrations(&conn)?;

        // v8 migrations: idempotent on every open. Adds
        // embedding_models + embeddings_turns for hybrid long-term-
        // memory retrieval (Phase 0.2.5).
        crate::schema::apply_v8_migrations(&conn)?;

        // v9 migrations: idempotent on every open. Rebuilds
        // turn_classifications so its turn_id cascades and a session
        // delete no longer fails on the FK (issue #331).
        crate::schema::apply_v9_migrations(&conn)?;

        if existing_version != crate::schema::USER_VERSION {
            conn.execute_batch(&format!(
                "PRAGMA user_version = {};",
                crate::schema::USER_VERSION
            ))
            .map_err(|e| PrimerError::Storage(format!("set user_version failed: {e}")))?;
        }

        // Validate-and-seed the lookup tables. Borrows the connection
        // directly; no transaction needed because the writes are
        // idempotent INSERTs.
        let speakers = crate::catalog::expected_speakers();
        let intents = crate::catalog::expected_intents();
        let engagement_states = crate::catalog::expected_engagement_states();
        let understanding_depths = crate::catalog::expected_understanding_depths();
        crate::schema::validate_and_seed_lookup(&conn, "speakers", &speakers)?;
        crate::schema::validate_and_seed_lookup(&conn, "pedagogical_intents", &intents)?;
        crate::schema::validate_and_seed_lookup(&conn, "engagement_states", &engagement_states)?;
        crate::schema::validate_and_seed_lookup(
            &conn,
            "understanding_depths",
            &understanding_depths,
        )?;

        Ok(Self {
            conn: Mutex::new(conn),
            locale,
        })
    }

    /// Locale this store is scoped to. Used as the
    /// `concept_language_tag` value when concepts are first inserted.
    pub fn locale(&self) -> primer_core::i18n::Locale {
        self.locale
    }

    /// Re-tag the store's locale without re-opening the SQLite file.
    ///
    /// Used by the GUI's resume path (issue #86): the store is first
    /// opened under cfg's locale, the persisted learner row is read to
    /// determine the effective locale, and — if they differ — this
    /// updates the locale field so subsequent writes (notably
    /// `concept_language_tag` inserts) use the persisted value. The
    /// SQLite-file schema is locale-neutral on this side (one
    /// `concepts` table across all locales, tagged via a column), so
    /// the connection itself doesn't need to be re-opened.
    ///
    /// Distinct from the KB side, where each locale gets its own
    /// `passages_<pack>` tables and re-opening is mandatory.
    pub fn set_locale(&mut self, locale: primer_core::i18n::Locale) {
        self.locale = locale;
    }
}

#[cfg(test)]
mod tests {
    mod learner_tests;
    mod session_tests;

    use super::*;
    use primer_core::i18n::Locale;
    use tempfile::tempdir;

    #[test]
    fn open_for_locale_increments_counter() {
        let dir = tempdir().unwrap();
        let before = __session_store_open_count_for_tests();
        let _store =
            SqliteSessionStore::open_for_locale(&dir.path().join("a.db"), Locale::English).unwrap();
        assert_eq!(
            __session_store_open_count_for_tests() - before,
            1,
            "one increment per open"
        );
        let _store2 =
            SqliteSessionStore::open_for_locale(&dir.path().join("b.db"), Locale::German).unwrap();
        assert_eq!(
            __session_store_open_count_for_tests() - before,
            2,
            "two opens visible in counter"
        );
    }

    #[test]
    fn set_locale_swaps_in_place_without_reopening() {
        let dir = tempdir().unwrap();
        let mut store =
            SqliteSessionStore::open_for_locale(&dir.path().join("a.db"), Locale::English).unwrap();
        assert_eq!(store.locale(), Locale::English);
        let before = __session_store_open_count_for_tests();
        store.set_locale(Locale::German);
        assert_eq!(store.locale(), Locale::German);
        assert_eq!(
            __session_store_open_count_for_tests() - before,
            0,
            "set_locale must not re-open"
        );
    }
}
