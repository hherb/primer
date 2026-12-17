//! Tests for the result bookkeeping of `MacosSttSession`. The recognizer
//! itself needs a speech-recognition permission a test binary cannot get.

use super::*;

fn segment(text: &str) -> TranscriptSegment {
    TranscriptSegment {
        text: text.to_string(),
        start_ms: 0,
        end_ms: 0,
    }
}

/// Results are cumulative, so a late partial and the final one must not
/// both reach the transcript.
#[test]
fn only_the_newest_of_several_results_is_kept() {
    let (tx, rx) = mpsc::channel();
    let mut latest = None;
    tx.send(segment("why is the sky")).unwrap();
    tx.send(segment("why is the sky blue")).unwrap();
    keep_newest(&rx, &mut latest);
    assert_eq!(latest.unwrap().text, "why is the sky blue");
}

/// When no final result arrives in time, the last partial, drained by an
/// earlier `push_audio`, is still what the child said.
#[test]
fn an_empty_drain_keeps_the_earlier_result() {
    let (_tx, rx) = mpsc::channel();
    let mut latest = Some(segment("why is the sky"));
    keep_newest(&rx, &mut latest);
    assert_eq!(latest.unwrap().text, "why is the sky");
}
