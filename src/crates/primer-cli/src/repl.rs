//! The text REPL: open or resume the session, read lines until a quit word,
//! the end of input or Ctrl+C, then close the session.

use std::future::Future;
use std::io::{self, BufRead, Write};
use std::path::Path;

use tokio::sync::mpsc;

use primer_core::error::PrimerError;
use primer_core::i18n::{Locale, render_inference_error};
use primer_core::storage::SessionStore;
use primer_pedagogy::DialogueManager;
use primer_storage::SqliteSessionStore;

use crate::Cli;

/// Run the REPL on `dm` until the child quits, stdin closes or Ctrl+C is
/// pressed, then close the session.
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

    let lines = spawn_line_reader(io::BufReader::new(io::stdin()));
    converse_and_close(cli, dm, lines, crate::interrupt::ctrl_c(), cli_locale).await
}

/// How the conversation ended.
#[derive(Debug, PartialEq)]
enum Ending {
    QuitWord,
    EndOfInput,
    Interrupted,
}

/// Lines read ahead of the one being answered.
const LINES_READ_AHEAD: usize = 1;

/// Read `input` line by line on a detached OS thread. A blocking stdin read
/// cannot be cancelled, so it must not hold up the task that also waits for
/// Ctrl+C (issue #470). Not `spawn_blocking`: the runtime would wait for a
/// read that never returns before the process could exit. The thread stops
/// after a read error or when the receiver is dropped.
fn spawn_line_reader(input: impl BufRead + Send + 'static) -> mpsc::Receiver<io::Result<String>> {
    let (tx, rx) = mpsc::channel(LINES_READ_AHEAD);
    std::thread::spawn(move || {
        for line in input.lines() {
            let failed = line.is_err();
            if tx.blocking_send(line).is_err() || failed {
                break;
            }
        }
    });
    rx
}

/// Hold the conversation over `lines`, then close the session on every exit:
/// a quit word, the end of input (Ctrl+D, piped stdin), `interrupt` (Ctrl+C,
/// issue #470) or an error. The close records the end time and waits for the
/// last exchange's analysis calls, so their rows reach the session DB before
/// the process exits (issue #465).
async fn converse_and_close(
    cli: &Cli,
    dm: &mut DialogueManager,
    lines: mpsc::Receiver<io::Result<String>>,
    interrupt: impl Future<Output = ()>,
    cli_locale: Locale,
) -> anyhow::Result<()> {
    // Which backend served the last reply, and whether an analysis
    // subsystem keeps failing (#352): printed on stderr when they change.
    let mut notes = crate::operator_notes::OperatorNotes::default();

    let ending = read_lines(cli, dm, lines, interrupt, &mut notes, cli_locale).await;
    crate::interrupt::close_session(dm).await;
    if matches!(ending, Ok(Ending::QuitWord)) {
        println!("\nPrimer: That was a good conversation. Until next time.\n");
    }
    // The close waited for the last turn's calls and made its own saves:
    // say so if either completed a failure streak.
    if let Some(line) = notes.subsystem_change(dm) {
        eprintln!("{line}\n");
    }
    ending.map(|_| ())
}

/// Answer each of `lines` until a quit word, the end of input or
/// `interrupt`. An interrupt while a reply streams drops the reply, as a
/// mid-stream error does: the child's turn stays, the Primer's is not
/// recorded. One after the stream ended (during the dialogue manager's
/// post-reply work) keeps the reply.
async fn read_lines(
    cli: &Cli,
    dm: &mut DialogueManager,
    mut lines: mpsc::Receiver<io::Result<String>>,
    interrupt: impl Future<Output = ()>,
    notes: &mut crate::operator_notes::OperatorNotes,
    cli_locale: Locale,
) -> anyhow::Result<Ending> {
    let mut stdout = io::stdout();
    tokio::pin!(interrupt);

    loop {
        let line = tokio::select! {
            () = &mut interrupt => {
                println!();
                return Ok(Ending::Interrupted);
            }
            line = lines.recv() => match line {
                Some(line) => line?,
                None => return Ok(Ending::EndOfInput),
            },
        };
        let input = line.trim();

        // Exit commands.
        if input.is_empty() {
            continue;
        }
        if input.eq_ignore_ascii_case("quit")
            || input.eq_ignore_ascii_case("exit")
            || input.eq_ignore_ascii_case("bye")
        {
            return Ok(Ending::QuitWord);
        }

        // Generate the Primer's response, printing tokens as they arrive.
        // The "Primer: " prefix is held back until the first non-empty chunk
        // so that an immediate failure (no API key, ollama down) doesn't leave
        // a dangling "Primer: " above the error message.
        let mut prefix_printed = false;
        let reply = dm.respond_to_streaming(input, |chunk| {
            if !prefix_printed {
                print!("\nPrimer: ");
                prefix_printed = true;
            }
            print!("{chunk}");
            let _ = io::stdout().flush();
        });
        let result = tokio::select! {
            result = reply => result,
            () = &mut interrupt => {
                println!();
                return Ok(Ending::Interrupted);
            }
        };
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
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use clap::Parser;
    use primer_core::i18n::Locale;

    use super::{Ending, converse_and_close, read_lines, spawn_line_reader};
    use crate::Cli;
    use crate::operator_notes::OperatorNotes;
    use crate::operator_notes::tests::{dialogue_manager, dialogue_manager_with_backend};

    /// Issue #465: input that ends without a quit word (Ctrl+D, piped stdin)
    /// still closes the session, as a quit word does.
    #[tokio::test]
    async fn the_session_is_closed_at_end_of_input_and_on_a_quit_word() {
        let cli = Cli::parse_from(["primer"]);
        for input in ["why is the sky blue?\n", "why is the sky blue?\nbye\n"] {
            let mut dm = dialogue_manager();
            let lines = spawn_line_reader(Cursor::new(input));
            converse_and_close(
                &cli,
                &mut dm,
                lines,
                std::future::pending(),
                Locale::English,
            )
            .await
            .expect("repl");
            assert_eq!(dm.session.turns.len(), 2, "{input:?}");
            assert!(dm.session.ended_at.is_some(), "{input:?}");
        }
    }

    /// Issue #470: Ctrl+C at the prompt, with the input still open, ends the
    /// conversation and closes the session.
    #[tokio::test]
    async fn the_session_is_closed_on_ctrl_c_at_the_prompt() {
        let cli = Cli::parse_from(["primer"]);
        let mut dm = dialogue_manager();
        // The sender stays alive: only the interrupt can end the loop.
        let (_tx, lines) = tokio::sync::mpsc::channel(1);
        converse_and_close(
            &cli,
            &mut dm,
            lines,
            std::future::ready(()),
            Locale::English,
        )
        .await
        .expect("repl");
        assert!(dm.session.ended_at.is_some());
    }

    /// Issue #470: Ctrl+C during a reply that never comes drops the reply
    /// and ends the conversation.
    #[tokio::test]
    async fn ctrl_c_during_a_reply_ends_the_conversation() {
        let cli = Cli::parse_from(["primer"]);
        // The interrupt fires once the reply is under way, not on a timer.
        let entered = std::sync::Arc::new(tokio::sync::Notify::new());
        let mut dm =
            dialogue_manager_with_backend(std::sync::Arc::new(HangingBackend(entered.clone())));
        let lines = spawn_line_reader(Cursor::new("why is the sky blue?\n"));
        let interrupt = entered.notified();
        let ending = read_lines(
            &cli,
            &mut dm,
            lines,
            interrupt,
            &mut OperatorNotes::default(),
            Locale::English,
        )
        .await
        .expect("repl");
        assert_eq!(ending, Ending::Interrupted);
        // The child's turn is recorded, the reply is not.
        assert_eq!(dm.session.turns.len(), 1);
    }

    /// Signals when a reply is asked for, then never answers.
    struct HangingBackend(std::sync::Arc<tokio::sync::Notify>);

    #[async_trait::async_trait]
    impl primer_core::inference::InferenceBackend for HangingBackend {
        fn name(&self) -> &str {
            "hanging-test"
        }
        async fn is_available(&self) -> bool {
            true
        }
        async fn generate_stream(
            &self,
            _: &primer_core::inference::Prompt,
            _: &primer_core::inference::GenerationParams,
        ) -> primer_core::error::Result<primer_core::inference::TokenStream> {
            self.0.notify_one();
            std::future::pending().await
        }
    }
}
