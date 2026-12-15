//! Pin that voice-mode chat bubbles carry session turn indices (issue #441).
//!
//! A bubble row's `data-turn-index` must be the turn's index in the
//! backend's `session.turns`: the sidebar's turn list scrolls to a bubble by
//! it. The voice loop numbers its replies from 0 and has no session, so the
//! frontend must not tag a row from the loop's counter. It tags both rows of
//! an exchange from the `primer://voice/response_complete` payload, which
//! carries the true indices (see `voice::observer`, compiled only with
//! `speech` or `android-native`).
//!
//! Where no such event comes (voice mode starting, which replaces the
//! session, and the loop exiting by itself), the frontend takes the turn
//! count from the backend and clears the index of every bubble past it.
//! A reply that was recorded but never got its event (speaking it failed)
//! takes the index of the session's last turn there (issue #455).
//!
//! There is no JS test runner in this crate, so, like
//! [`crate::served_by_contract`], the guard `include_str!`s the UI asset
//! and asserts the wiring.

#[cfg(test)]
mod tests {
    const APP_JS: &str = include_str!("../ui/app.js");
    const VOICE_JS: &str = include_str!("../ui/voice.js");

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
    fn response_complete_retags_the_exchange_from_the_event_payload() {
        assert!(
            listener("primer://voice/response_complete")
                .contains("retagVoiceExchange(replyRow, event.payload);")
        );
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
    fn the_resync_takes_the_turn_count_from_the_backend() {
        let body = fn_body(APP_JS, "async function resyncTurnIndices(");
        for wiring in [
            "turns = (await invoke(\"list_session_turns\")) ?? [];",
            "state.nextTurnIndex = turns.length;",
            // A quit phrase, or a row of the session voice mode replaced.
            "if (Number(row.dataset.turnIndex) >= turns.length) setTurnIndex(row, null);",
        ] {
            assert!(body.contains(wiring), "missing: {wiring}");
        }
    }

    /// No `response_complete` follows a quit phrase, a TTS error or a
    /// cancelled reply, and the text session lives on after each.
    #[test]
    fn every_voice_exit_resyncs_the_indices() {
        let listener = listener("primer://voice/exit");
        assert!(listener.contains("resyncTurnIndices("));
        assert!(
            !listener.contains("reason"),
            "the resync must not depend on why the loop exited"
        );
    }

    /// A reply recorded just before a TTS error gets no `response_complete`,
    /// so the exit hands its row to the resync, which gives it the index of
    /// the session's last turn when that is a reply no bubble carries yet
    /// (issue #455).
    #[test]
    fn a_reply_recorded_before_a_tts_error_gets_the_last_turns_index() {
        let listener = listener("primer://voice/exit");
        let capture = listener.find("const replyRow = currentReplyRow();");
        let finalise = listener.find("finaliseStreamingBubble(");
        assert!(
            capture.is_some() && capture < finalise,
            "the row must be captured before finalising forgets it"
        );
        assert!(listener.contains("resyncTurnIndices(replyRow);"));

        let body = fn_body(APP_JS, "async function resyncTurnIndices(");
        for wiring in [
            "const last = turns[turns.length - 1];",
            "!replyRow.dataset.turnIndex",
            "last?.speaker === \"primer\"",
            "`.bubble-row[data-turn-index=\"${last.index}\"]`",
            "setTurnIndex(replyRow, last.index);",
        ] {
            assert!(body.contains(wiring), "missing: {wiring}");
        }
    }

    /// `start_voice_mode` normally continues the session (#456); when that
    /// failed, the bubbles on screen belong to the old one.
    #[test]
    fn starting_voice_mode_resyncs_the_indices() {
        assert!(APP_JS.contains("window.primerResyncTurnIndices  = resyncTurnIndices;"));
        let start = VOICE_JS
            .find("function renderStartedSession(")
            .expect("renderStartedSession");
        let body = &VOICE_JS[start..];
        let body = &body[..body.find("\n  }\n").expect("function body must close")];
        assert!(
            body.contains("if (window.primerResyncTurnIndices) window.primerResyncTurnIndices();")
        );
    }

    /// Issue #456: both voice starts copy the open session before anything
    /// can close it, and continue it on the rebuilt stack before the
    /// responder takes the dialogue manager. Dropping either call compiles
    /// and brings back "voice mode forgets the conversation".
    #[test]
    fn both_voice_starts_continue_the_open_session() {
        for (name, src, teardown) in [
            (
                "start.rs",
                include_str!("commands/voice/start.rs"),
                "stop_voice_mode_inner(&state, false)",
            ),
            (
                "voice_android.rs",
                include_str!("commands/voice_android.rs"),
                "close_session_inner(&state)",
            ),
        ] {
            let at = |needle: &str| {
                src.find(needle)
                    .unwrap_or_else(|| panic!("{name}: missing {needle}"))
            };
            let copy = at("open_session_copy(&state)");
            assert!(copy < at(teardown), "{name}: copy after {teardown}");
            assert!(copy < at("close_session_inner(&state)"), "{name}");
            let resume = at("continue_open_session(&active_session, open_session)");
            assert!(
                at("build_active_session(&state.home, &cfg)") < resume,
                "{name}"
            );
            assert!(resume < at("ArcDmResponder::new("), "{name}");
        }
    }

    /// An observer built with its own slot would compile, and every event
    /// would then carry `null, null, 0`.
    #[test]
    fn both_voice_starts_hand_the_observer_the_responders_slot() {
        for src in [
            include_str!("commands/voice/start.rs"),
            include_str!("commands/voice_android.rs"),
        ] {
            assert!(src.contains("responder.indices_slot(),"));
        }
    }
}
