//! The text REPL: open or resume the session, read lines until a quit word
//! or the end of input, then close the session.

use std::io::{self, BufRead, Write};
use std::path::Path;

use primer_core::error::PrimerError;
use primer_core::i18n::{Locale, render_inference_error};
use primer_core::storage::SessionStore;
use primer_pedagogy::DialogueManager;
use primer_storage::SqliteSessionStore;

use crate::Cli;

/// Run the REPL on `dm` until the child quits or stdin closes, then close
/// the session.
pub(crate) async fn run_repl(
    cli: &Cli,
    dm: &mut DialogueManager,
    session_store: &SqliteSessionStore,
    session_path: &Path,
    cli_locale: Locale,
) -> anyhow::Result<()> {
    // ─── REPL ────────────────────────────────────────────────────────

    if let Some(resume_id) = cli.resume {
        match session_store.load_session(resume_id).await? {
            None => {
                eprintln!(
                    "Error: no session with id {resume_id} found in {}",
                    session_path.display()
                );
                std::process::exit(1);
            }
            Some(loaded) => {
                let n_turns = loaded.turns.len();
                dm.resume_session(loaded).await?;
                eprintln!("\nResumed session {resume_id} with {n_turns} prior turn(s).\n");
            }
        }
    } else {
        let greeting = dm.open_session().await?;
        println!("\nPrimer: {greeting}\n");
    }

    converse_and_close(cli, dm, io::stdin().lock(), cli_locale).await
}

/// Hold the conversation over `input`, then close the session on every exit:
/// a quit word, the end of input (Ctrl+D, piped stdin) or an error. The close
/// records the end time and waits for the last exchange's analysis calls, so
/// their rows reach the session DB before the process exits (issue #465).
async fn converse_and_close(
    cli: &Cli,
    dm: &mut DialogueManager,
    input: impl BufRead,
    cli_locale: Locale,
) -> anyhow::Result<()> {
    // Which backend served the last reply, and whether an analysis
    // subsystem keeps failing (#352): printed on stderr when they change.
    let mut notes = crate::operator_notes::OperatorNotes::default();

    let said_bye = read_lines(cli, dm, input, &mut notes, cli_locale).await;
    dm.close_session().await;
    if matches!(said_bye, Ok(true)) {
        println!("\nPrimer: That was a good conversation. Until next time.\n");
    }
    // The close waited for the last turn's calls: say so if they completed
    // a failure streak.
    if let Some(line) = notes.subsystem_change(dm) {
        eprintln!("{line}\n");
    }
    said_bye.map(|_| ())
}

/// Answer each line of `input`. Returns `true` when a quit word ended the
/// conversation and `false` when the input ended.
async fn read_lines(
    cli: &Cli,
    dm: &mut DialogueManager,
    input: impl BufRead,
    notes: &mut crate::operator_notes::OperatorNotes,
    cli_locale: Locale,
) -> anyhow::Result<bool> {
    let mut stdout = io::stdout();

    for line in input.lines() {
        let line = line?;
        let input = line.trim();

        // Exit commands.
        if input.is_empty() {
            continue;
        }
        if input.eq_ignore_ascii_case("quit")
            || input.eq_ignore_ascii_case("exit")
            || input.eq_ignore_ascii_case("bye")
        {
            return Ok(true);
        }

        // Generate the Primer's response, printing tokens as they arrive.
        // The "Primer: " prefix is held back until the first non-empty chunk
        // so that an immediate failure (no API key, ollama down) doesn't leave
        // a dangling "Primer: " above the error message.
        let mut prefix_printed = false;
        let result = dm
            .respond_to_streaming(input, |chunk| {
                if !prefix_printed {
                    print!("\nPrimer: ");
                    prefix_printed = true;
                }
                print!("{chunk}");
                let _ = io::stdout().flush();
            })
            .await;
        match result {
            Ok(_) => {
                if prefix_printed {
                    println!("\n");
                } else {
                    eprintln!("\n(no response generated)\n");
                }
                // Say so once when replies start (or stop) coming from the
                // fallback / routed backend, and when a classifier / extractor
                // / comprehension classifier has failed several calls in a row.
                // Only after a reply: a failed turn was served by nobody.
                for line in notes.after_reply(dm) {
                    eprintln!("{line}\n");
                }
            }
            Err(PrimerError::Inference(inf)) => {
                if prefix_printed {
                    println!();
                }
                tracing::warn!(error = %inf, "inference failed; surfacing user-friendly message");
                eprintln!("{}\n", render_inference_error(&inf, &cli_locale));
            }
            Err(other) => {
                if prefix_printed {
                    println!();
                }
                eprintln!("Error generating response: {other}\n");
            }
        }

        // Print pedagogical debug info when --verbose is set.
        if cli.verbose {
            if let Some(intent) = dm.last_intent() {
                eprintln!(
                    "[intent] {:?} -> {:?}",
                    dm.learner.current_engagement, intent
                );
            }
            if let Some(a) = dm.last_assessment() {
                let r = a.reasoning.as_deref().unwrap_or("");
                eprintln!(
                    "[classifier] {:?} conf={:.2} ({})",
                    a.state,
                    a.confidence,
                    dm.classifier_identifier()
                );
                if !r.is_empty() {
                    eprintln!("             — {r}");
                }
            }
            if let Some(e) = dm.last_extraction() {
                eprintln!(
                    "[extractor] child={:?} primer={:?} ({})",
                    e.child_concepts,
                    e.primer_concepts,
                    dm.extractor_identifier()
                );
            }
            if let Some(c) = dm.last_comprehension() {
                if c.assessments.is_empty() {
                    eprintln!("[comprehension] (none) ({})", dm.comprehension_identifier());
                } else {
                    let pairs: Vec<String> = c
                        .assessments
                        .iter()
                        .map(|a| format!("{}={}({:.2})", a.concept, a.depth, a.confidence))
                        .collect();
                    eprintln!(
                        "[comprehension] {} ({})",
                        pairs.join(" "),
                        dm.comprehension_identifier()
                    );
                }
            }
        }

        print!("{}: ", dm.learner.profile.name);
        stdout.flush()?;
    }

    Ok(false)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use clap::Parser;
    use primer_core::i18n::Locale;

    use super::converse_and_close;
    use crate::Cli;
    use crate::operator_notes::tests::dialogue_manager;

    /// Issue #465: input that ends without a quit word (Ctrl+D, piped stdin)
    /// still closes the session, as a quit word does.
    #[tokio::test]
    async fn the_session_is_closed_at_end_of_input_and_on_a_quit_word() {
        let cli = Cli::parse_from(["primer"]);
        for input in ["why is the sky blue?\n", "why is the sky blue?\nbye\n"] {
            let mut dm = dialogue_manager();
            converse_and_close(&cli, &mut dm, Cursor::new(input), Locale::English)
                .await
                .expect("repl");
            assert_eq!(dm.session.turns.len(), 2, "{input:?}");
            assert!(dm.session.ended_at.is_some(), "{input:?}");
        }
    }
}
