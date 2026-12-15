//! Ctrl+C (issue #470). Once a listener is installed, SIGINT no longer kills
//! the process, so every wait that should end on Ctrl+C has to listen: the
//! REPL's prompt and reply, the `--speech` loop, and the session close.

use primer_pedagogy::DialogueManager;

/// Exit status after a second Ctrl+C cuts the close short: 128 + SIGINT,
/// what a shell reports for a process killed by Ctrl+C. A single Ctrl+C
/// whose close completes is a normal end and exits 0.
pub(crate) const EXIT_INTERRUPTED: i32 = 130;

/// Resolves on the next Ctrl+C. If the handler cannot be installed it never
/// resolves, so Ctrl+C keeps its default effect of killing the process.
pub(crate) async fn ctrl_c() {
    if let Err(e) = tokio::signal::ctrl_c().await {
        tracing::warn!(error = %e, "cannot listen for Ctrl+C");
        std::future::pending::<()>().await;
    }
}

/// Close the session. The close can wait up to ~10 s for the last
/// exchange's analysis calls; a Ctrl+C meanwhile exits at once.
pub(crate) async fn close_session(dm: &mut DialogueManager) {
    tokio::select! {
        () = dm.close_session() => {}
        () = ctrl_c() => {
            eprintln!("\nInterrupted while closing the session.");
            std::process::exit(EXIT_INTERRUPTED);
        }
    }
}
