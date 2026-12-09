//! Pin that voice-mode chat bubbles carry session turn indices (issue #441).
//!
//! A bubble row's `data-turn-index` must be the turn's index in the
//! backend's `session.turns`: the sidebar's turn list scrolls to a bubble by
//! it. The voice loop numbers its replies from 0 and has no session, so the
//! frontend must not tag a row from the loop's counter. It tags both rows of
//! an exchange from the `primer://voice/response_complete` payload, which
//! carries the true indices (see `voice::observer`, compiled only on the
//! speech builds).
//!
//! There is no JS test runner in this crate, so, like
//! [`crate::served_by_contract`], the guard `include_str!`s the UI asset
//! and asserts the wiring.

#[cfg(test)]
mod tests {
    const APP_JS: &str = include_str!("../ui/app.js");

    /// The body of `function <name>(` in `js`, up to its closing `\n}\n`.
    fn fn_body<'a>(js: &'a str, signature: &str) -> &'a str {
        let start = js
            .find(signature)
            .unwrap_or_else(|| panic!("{signature} not found"));
        let body = &js[start..];
        &body[..body.find("\n}\n").expect("function body must close")]
    }

    /// The `listen("<event>", …)` callback inside the turn-complete setup.
    fn listener(event: &str) -> &'static str {
        let body = fn_body(APP_JS, "function setupTurnCompleteListener(");
        let from = &body[body.find(event).unwrap_or_else(|| panic!("{event}"))..];
        &from[..from.find("\n  });").expect("listener closes")]
    }

    #[test]
    fn a_streaming_voice_reply_is_not_tagged_with_the_loop_counter() {
        let body = fn_body(APP_JS, "function appendPrimerChunk(");
        assert!(
            !body.contains("dataset.turnIndex"),
            "the voice loop's counter is not a session turn index"
        );
        assert!(body.contains("row.dataset.voiceTurn = String(voiceTurn);"));
    }

    #[test]
    fn response_complete_retags_the_exchange_before_the_bubble_is_finalised() {
        let listener = listener("primer://voice/response_complete");
        let retag = listener
            .find("retagVoiceExchange(replyRow, event.payload);")
            .expect("must retag the exchange from the event payload");
        let finalise = listener
            .find("finaliseStreamingBubble(")
            .expect("must finalise the bubble");
        assert!(retag < finalise, "finalising clears the reply row");
    }

    #[test]
    fn the_retag_uses_the_payloads_session_indices() {
        let body = fn_body(APP_JS, "function retagVoiceExchange(");
        for wiring in [
            "setTurnIndex(lastChildRow(), payload.child_turn_index);",
            "setTurnIndex(replyRow, payload.primer_turn_index);",
            "state.nextTurnIndex = payload.next_turn_index;",
        ] {
            assert!(body.contains(wiring), "missing: {wiring}");
        }
        // A turn the session did not record must lose its index.
        assert!(
            fn_body(APP_JS, "function setTurnIndex(")
                .contains("if (index == null) row.removeAttribute(\"data-turn-index\");")
        );
    }

    #[test]
    fn a_quit_phrase_bubble_gives_its_index_back() {
        let listener = listener("primer://voice/exit");
        assert!(listener.contains("reason !== \"keyword\") return;"));
        assert!(listener.contains("setTurnIndex(lastChildRow(), null);"));
        assert!(listener.contains("state.nextTurnIndex -= 1;"));
    }
}
