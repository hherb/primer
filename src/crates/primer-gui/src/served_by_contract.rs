//! Pin the `via <backend>` pill on a reply the secondary backend served
//! (issue #352 item 1).
//!
//! When a `FallbackBackend` / `RouterBackend` serves a reply from its
//! secondary leg, [`crate::types::TurnSignals::served_by`] names that
//! backend. The frontend must mark the reply that just completed, in text
//! and in voice mode. It marks the *row that finished streaming*, not a row
//! found by turn index: voice-mode rows are numbered by the voice loop, not
//! by the session.
//!
//! There is no JS test runner in this crate, so, like
//! [`crate::voice_stop_contract`], the guard `include_str!`s the UI assets
//! and asserts the wiring.

#[cfg(test)]
mod tests {
    const APP_JS: &str = include_str!("../ui/app.js");
    const STYLES_CSS: &str = include_str!("../ui/styles.css");

    /// The body of `function <name>(` in `js`, up to its closing `\n}\n`.
    fn fn_body<'a>(js: &'a str, signature: &str) -> &'a str {
        let start = js
            .find(signature)
            .unwrap_or_else(|| panic!("{signature} not found"));
        let body = &js[start..];
        &body[..body.find("\n}\n").expect("function body must close")]
    }

    #[test]
    fn both_turn_complete_listeners_hand_the_finished_reply_row_to_the_refresh() {
        let body = fn_body(APP_JS, "function setupTurnCompleteListener(");
        for event in ["primer://turn_complete", "primer://voice/response_complete"] {
            let listener = &body[body.find(event).unwrap_or_else(|| panic!("{event}"))..];
            let listener = &listener[..listener.find("\n  });").expect("listener closes")];
            let row = listener
                .find("const replyRow = currentReplyRow();")
                .unwrap_or_else(|| panic!("{event}: must capture the reply row"));
            let finalise = listener
                .find("finaliseStreamingBubble(")
                .unwrap_or_else(|| panic!("{event}: must finalise the bubble"));
            assert!(
                row < finalise,
                "{event}: capture the row before finalising clears it"
            );
            assert!(
                listener.contains("refreshSidebar(replyRow);"),
                "{event}: must pass the row to the refresh"
            );
        }
    }

    #[test]
    fn the_refresh_marks_the_row_with_the_signal() {
        assert!(
            fn_body(APP_JS, "async function refreshSidebar(").contains("refreshSignals(replyRow)")
        );
        assert!(
            fn_body(APP_JS, "async function refreshSignals(")
                .contains("markServedBy(replyRow, signals.served_by)")
        );
    }

    #[test]
    fn the_pill_is_idempotent_plain_text_and_styled() {
        let body = fn_body(APP_JS, "function markServedBy(");
        assert!(
            body.contains(r#"row.querySelector(".served-by-pill")"#),
            "a second refresh must not add a second pill"
        );
        // The backend name is operator config, but keep it out of innerHTML.
        assert!(body.contains("pill.textContent = `via ${backend}`;"));
        assert!(!body.contains("innerHTML"));
        assert!(STYLES_CSS.contains(".served-by-pill {"));
    }
}
