//! `LoopObserver` impl that emits `primer://voice/*` Tauri events.

use serde::Serialize;
use tauri::Emitter;

use primer_core::i18n::{Locale, render_inference_error};
use primer_speech::voice_loop::{ExitReason, LoopObserver, TurnCompletePayload, VoiceState};

use super::responder::ExchangeIndicesSlot;

#[derive(Serialize, Clone)]
pub struct StateChangeEvent {
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct TranscriptEvent {
    pub text: String,
}

#[derive(Serialize, Clone)]
pub struct ResponseChunkEvent {
    /// The voice loop's 0-based reply counter, not a session turn index.
    pub primer_turn_index: usize,
    pub text: String,
}

/// The three indices are the exchange's true ones in `session.turns`
/// (issue #441), from the responder's [`ExchangeIndicesSlot`], not the
/// loop's own counters. A `null` index means that turn is not in the
/// session. `session_id` is still the loop's nil placeholder.
#[derive(Serialize, Clone)]
pub struct ResponseCompleteEvent {
    pub session_id: uuid::Uuid,
    pub child_turn_index: Option<usize>,
    pub primer_turn_index: Option<usize>,
    pub next_turn_index: usize,
}

#[derive(Serialize, Clone)]
pub struct VoiceExitEvent {
    pub reason: String,
}

#[derive(Serialize, Clone)]
pub struct VoiceInferenceErrorEvent {
    pub message: String,
}

pub struct TauriEventObserver<R: tauri::Runtime = tauri::Wry> {
    app: tauri::AppHandle<R>,
    /// Locale used to render user-facing strings for events that carry
    /// any (currently just `on_inference_error`). Bound at construction
    /// time from the session's resolved locale. The CLAUDE.md i18n
    /// contract is that `InferenceError::Other`'s inner string is
    /// dev-facing only and must never reach users; `render_inference_error`
    /// substitutes a generic message for that case.
    locale: Locale,
    /// Where the responder reports each exchange's session turn indices.
    indices: ExchangeIndicesSlot,
}

impl<R: tauri::Runtime> TauriEventObserver<R> {
    pub fn new(app: tauri::AppHandle<R>, locale: Locale, indices: ExchangeIndicesSlot) -> Self {
        Self {
            app,
            locale,
            indices,
        }
    }
}

impl<R: tauri::Runtime + 'static> LoopObserver for TauriEventObserver<R> {
    fn on_state_change(&mut self, state: VoiceState, hint: Option<&str>) {
        let payload = StateChangeEvent {
            state: state.name().to_string(),
            hint: hint.map(String::from),
        };
        if let Err(e) = self.app.emit("primer://voice/state_change", &payload) {
            tracing::warn!("emit primer://voice/state_change failed: {e}");
        }
    }

    fn on_transcript_finalized(&mut self, text: &str) {
        let payload = TranscriptEvent {
            text: text.to_string(),
        };
        if let Err(e) = self.app.emit("primer://voice/transcript", &payload) {
            tracing::warn!("emit primer://voice/transcript failed: {e}");
        }
    }

    fn on_response_chunk(&mut self, primer_turn_index: usize, chunk: &str) {
        let payload = ResponseChunkEvent {
            primer_turn_index,
            text: chunk.to_string(),
        };
        if let Err(e) = self.app.emit("primer://voice/response_chunk", &payload) {
            tracing::warn!("emit primer://voice/response_chunk failed: {e}");
        }
    }

    fn on_response_complete(&mut self, payload: TurnCompletePayload) {
        // The payload's indices are the loop's 0-based counters; the
        // frontend needs the session's (issue #441).
        let at = *self.indices.lock().unwrap_or_else(|e| e.into_inner());
        let evt = ResponseCompleteEvent {
            session_id: payload.session_id,
            child_turn_index: at.child,
            primer_turn_index: at.primer,
            next_turn_index: at.next,
        };
        if let Err(e) = self.app.emit("primer://voice/response_complete", &evt) {
            tracing::warn!("emit primer://voice/response_complete failed: {e}");
        }
    }

    fn on_inference_error(&mut self, err: &primer_core::error::InferenceError) {
        // User-facing rendering: render_inference_error substitutes a
        // generic message for InferenceError::Other (the dev-only
        // variant) so its inner string never leaks across the IPC
        // boundary. The full Debug form is logged separately for
        // dev observability.
        tracing::warn!(target: "primer_gui::voice", "inference error: {err:?}");
        let evt = VoiceInferenceErrorEvent {
            message: render_inference_error(err, &self.locale),
        };
        if let Err(e) = self.app.emit("primer://voice/inference_error", &evt) {
            tracing::warn!("emit primer://voice/inference_error failed: {e}");
        }
    }

    fn on_exit(&mut self, reason: ExitReason) {
        let evt = VoiceExitEvent {
            reason: reason.name().to_string(),
        };
        if let Err(e) = self.app.emit("primer://voice/exit", &evt) {
            tracing::warn!("emit primer://voice/exit failed: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `tauri::test::mock_app` constructs an AppHandle that records emitted
    /// events into a buffer we can read back. Pin the wire shape: a JSON
    /// state_change payload must carry exactly `state` (and optionally
    /// `hint`), nothing more.
    #[test]
    fn state_change_event_serialises_to_expected_json() {
        let evt = StateChangeEvent {
            state: "listen".to_string(),
            hint: None,
        };
        let json = serde_json::to_value(&evt).unwrap();
        assert_eq!(json, serde_json::json!({"state": "listen"}));
    }

    #[test]
    fn state_change_with_hint_includes_hint_field() {
        let evt = StateChangeEvent {
            state: "listen".to_string(),
            hint: Some("user_cancel".to_string()),
        };
        let json = serde_json::to_value(&evt).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"state": "listen", "hint": "user_cancel"})
        );
    }

    #[test]
    fn response_chunk_event_shape() {
        let evt = ResponseChunkEvent {
            primer_turn_index: 3,
            text: "hello".to_string(),
        };
        let json = serde_json::to_value(&evt).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"primer_turn_index": 3, "text": "hello"})
        );
    }

    /// Issue #441: `response_complete` carries the session's turn indices
    /// from the responder's slot, not the loop counters in the payload.
    #[test]
    fn response_complete_carries_the_slots_session_indices() {
        use crate::voice::responder::ExchangeIndices;
        use std::sync::{Arc, Mutex};
        use tauri::Listener;

        let app = tauri::test::mock_app();
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = Arc::clone(&seen);
        app.listen("primer://voice/response_complete", move |e| {
            sink.lock().unwrap().push(e.payload().to_string());
        });
        let slot = ExchangeIndicesSlot::default();
        let mut observer =
            TauriEventObserver::new(app.handle().clone(), Locale::English, Arc::clone(&slot));
        let loop_payload = || TurnCompletePayload {
            session_id: uuid::Uuid::nil(),
            child_turn_index: 0,
            primer_turn_index: 0,
        };

        *slot.lock().unwrap() = ExchangeIndices {
            child: Some(4),
            primer: Some(5),
            next: 6,
        };
        observer.on_response_complete(loop_payload());
        *slot.lock().unwrap() = ExchangeIndices {
            child: Some(6),
            primer: None,
            next: 7,
        };
        observer.on_response_complete(loop_payload());

        let seen: Vec<serde_json::Value> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|p| serde_json::from_str(p).unwrap())
            .collect();
        let indices = |v: &serde_json::Value| {
            (
                v["child_turn_index"].clone(),
                v["primer_turn_index"].clone(),
                v["next_turn_index"].clone(),
            )
        };
        use serde_json::json;
        assert_eq!(indices(&seen[0]), (json!(4), json!(5), json!(6)));
        assert_eq!(indices(&seen[1]), (json!(6), json!(null), json!(7)));
    }
}
