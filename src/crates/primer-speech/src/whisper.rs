//! Whisper.cpp implementation of [`SpeechToText`] and
//! [`StreamingSpeechToText`].
//!
//! Wraps `whisper-cpp-plus`. A GGML/GGUF model file is loaded from disk on
//! construction (paths like `ggml-small.en.bin`; users typically download
//! these from huggingface.co/ggerganov/whisper.cpp). The same loaded
//! context is shared across all sessions via `Arc`.
//!
//! # One decode per utterance
//!
//! A streaming session only buffers audio in `push_audio` and decodes the
//! whole utterance once, in `finalize`. `whisper_cpp_plus::WhisperStream`
//! is deliberately not used: it decodes a sliding window every 3 s and
//! cuts its overlap to 200 ms after every second one, so anything said
//! without a pause for more than 6 s lost its beginning. One decode costs
//! less too, because the encoder does the same work for any window up to
//! 30 s.
//!
//! # No invented sentences
//!
//! On silence or noise Whisper guesses, and whisper.cpp's temperature
//! retry turned a failed guess into a confident-looking sentence that
//! differed from run to run (issue #486). The retry is off
//! (`WHISPER_TEMPERATURE_INC`), and `decode` returns nothing when the one
//! remaining guess scores below `WHISPER_MIN_MEAN_TOKEN_LOGPROB`. Short
//! silence phrases ("Thank you.", "SWR 2020") score above that floor; the
//! voice loop's phrase list drops those.
//!
//! # Build prerequisites
//!
//! The `whisper` feature compiles `whisper-cpp-plus-sys`, which builds
//! whisper.cpp from its bundled C++ source. The build host needs a C++
//! toolchain (g++ or clang) and CMake. After the first successful build
//! the static library is cached under the cargo target directory.

use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use primer_core::consts::speech::WHISPER_TEMPERATURE_INC;
use primer_core::error::{PrimerError, Result};
use primer_core::speech::{
    AudioBuffer, Named, SpeechToText, StreamingSpeechToText, Transcript, TranscriptSegment,
    TranscriptionSession,
};
use whisper_cpp_plus::{
    FullParams, SamplingStrategy, TranscriptionParams, WhisperContext, WhisperState,
};

use crate::decode_confidence::is_low_confidence;
use crate::time_ms::clamp_signed_ms_to_u64;
use state_cache::StateCache;

mod state_cache {
    //! Single-slot value cache for "construct is expensive, reuse is
    //! cheap" types. Used by [`super::WhisperStt`] to reuse a
    //! [`whisper_cpp_plus::WhisperState`] across utterances (≈500 ms
    //! of KV-cache allocation per cold-start; closes #133).
    //!
    //! The cache is **deliberately not lock-free**: per-instance
    //! contention is impossible by construction (one VAD-driven
    //! session active at a time per backend) so a plain `Mutex` keeps
    //! the type Send+Sync without atomics.
    //!
    //! Generic over `T` so the take/put invariants can be unit-tested
    //! against `i32` — `WhisperState` requires a real GGML model on
    //! disk to construct, which is outside the unit-test budget.

    use std::sync::Mutex;

    /// Single-slot cache for a value of type `T`.
    pub(super) struct StateCache<T> {
        slot: Mutex<Option<T>>,
    }

    impl<T> StateCache<T> {
        /// New empty cache. The first [`Self::take`] returns `None`,
        /// telling the caller to pay the cold-start cost.
        pub(super) fn new() -> Self {
            Self {
                slot: Mutex::new(None),
            }
        }

        /// Take the cached value if present. Returns `None` on a
        /// poisoned mutex too — the caller's cold-start path is the
        /// same recovery, so we don't propagate the poison. A poisoned
        /// mutex permanently disables reuse on this instance, so we log
        /// it once-per-call to make the (otherwise invisible) loss of
        /// the perf optimisation debuggable.
        pub(super) fn take(&self) -> Option<T> {
            match self.slot.lock() {
                Ok(mut g) => g.take(),
                Err(_) => {
                    tracing::warn!(
                        target: "primer::speech::whisper",
                        "WhisperState cache mutex poisoned on take(); falling back to cold-start"
                    );
                    None
                }
            }
        }

        /// Put a value back into the cache. Drops the value (without
        /// caching) when the mutex is poisoned — symmetric with
        /// [`Self::take`]: the next caller will simply construct a
        /// fresh value, which is functionally identical to a cache
        /// miss. Logs the (otherwise silent) drop so the perf
        /// regression is debuggable.
        pub(super) fn put(&self, value: T) {
            match self.slot.lock() {
                Ok(mut g) => *g = Some(value),
                Err(_) => {
                    tracing::warn!(
                        target: "primer::speech::whisper",
                        "WhisperState cache mutex poisoned on put(); dropping value"
                    );
                    drop(value);
                }
            }
        }
    }
}

/// Sample rate Whisper requires (16 kHz mono f32).
const SAMPLE_RATE: u32 = 16_000;

/// Default transcription language (ISO 639-1). English is the only
/// language Whisper's `.en` distillates support; multilingual models
/// auto-detect when given a non-`en` value but using "en" by default
/// keeps things deterministic for the Primer's English-first audience.
const DEFAULT_LANGUAGE: &str = "en";

/// `best_of` for the streaming sampler. 1 = greedy decoding (fastest,
/// lowest quality drop in our latency-dominated streaming path). Beam
/// search would lift WER on noisy/child audio but at multiplicative
/// cost; revisit only after profiling shows headroom.
const STREAMING_BEST_OF: i32 = 1;

/// whisper.cpp reports segment times in 10 ms units.
const MS_PER_WHISPER_TICK: i64 = 10;

/// Backend identifier returned by [`WhisperStt::name`].
const BACKEND_NAME: &str = "whisper-cpp";

/// Whisper.cpp speech-to-text backend.
///
/// Loads a GGML/GGUF model from disk on construction; the same loaded
/// context is shared across all sessions via `Arc`, which makes one
/// `WhisperStt` cheap to clone and safe to call from many tasks. Both
/// the one-shot [`SpeechToText`] and the streaming
/// [`StreamingSpeechToText`] traits are implemented; pick whichever
/// matches the call site.
///
/// Streaming sessions reuse a single [`WhisperState`] across utterances
/// via the private `StateCache` — `WhisperState::new` allocates ≈75 MB of KV
/// cache + GPU compute buffers (≈500 ms wallclock on Apple Silicon). The
/// single-slot cache is sized to the one-active-session-at-a-time
/// invariant the voice loop imposes — a racing second `open_session`
/// falls back to a fresh construction, which is functionally identical to
/// the cold-start. Closes #133.
pub struct WhisperStt {
    ctx: Arc<WhisperContext>,
    language: String,
    cache: Arc<StateCache<WhisperState>>,
}

impl WhisperStt {
    /// Load a whisper.cpp model from `model_path`. The model must be in
    /// GGML/GGUF format (e.g. `ggml-small.en.bin`).
    pub fn new(model_path: impl AsRef<Path>) -> Result<Self> {
        let ctx = WhisperContext::new(model_path.as_ref())
            .map_err(|e| PrimerError::Speech(format!("load whisper model: {e}")))?;
        Ok(Self {
            ctx: Arc::new(ctx),
            language: DEFAULT_LANGUAGE.to_string(),
            cache: Arc::new(StateCache::new()),
        })
    }

    /// Set the transcription language (ISO 639-1; default `"en"`).
    pub fn with_language(mut self, lang: impl Into<String>) -> Self {
        self.language = lang.into();
        self
    }

    /// Currently-configured transcription language (ISO 639-1).
    /// Returns the default (`"en"`) when [`Self::with_language`] was never called.
    /// Public so callers — most importantly `build_local_backends` — can
    /// be tested for correct locale propagation without loading a real
    /// Whisper context end-to-end.
    pub fn language(&self) -> &str {
        &self.language
    }
}

impl Named for WhisperStt {
    fn name(&self) -> &str {
        BACKEND_NAME
    }
}

#[async_trait]
impl SpeechToText for WhisperStt {
    async fn transcribe(&self, audio: &AudioBuffer) -> Result<Transcript> {
        if audio.sample_rate != SAMPLE_RATE {
            return Err(PrimerError::Speech(format!(
                "Whisper requires {SAMPLE_RATE}Hz audio, got {}Hz",
                audio.sample_rate
            )));
        }
        let ctx = self.ctx.clone();
        let samples = audio.samples.clone();
        let language = self.language.clone();
        let text = tokio::task::spawn_blocking(move || -> Result<String> {
            let params = TranscriptionParams::builder().language(&language).build();
            let result = ctx
                .transcribe_with_params(&samples, params)
                .map_err(|e| PrimerError::Speech(format!("whisper transcribe: {e}")))?;
            Ok(result.text)
        })
        .await
        .map_err(|e| PrimerError::Speech(format!("whisper join: {e}")))??;

        Ok(Transcript {
            text,
            language: Some(self.language.clone()),
            confidence: None,
        })
    }
}

impl StreamingSpeechToText for WhisperStt {
    fn sample_rate(&self) -> u32 {
        SAMPLE_RATE
    }

    fn open_session(&self) -> Result<Box<dyn TranscriptionSession>> {
        // Taken here, not in `finalize`, so a cold start is paid while the
        // child is still speaking.
        let state = match self.cache.take() {
            Some(state) => state,
            None => WhisperState::new(&self.ctx)
                .map_err(|e| PrimerError::Speech(format!("open whisper state: {e}")))?,
        };
        // whisper.cpp's default `no_context = true` clears the prompt
        // history on every decode, so a reused state carries nothing over
        // from the previous utterance (`tests/whisper_stream_reuse.rs`).
        let params = FullParams::new(SamplingStrategy::Greedy {
            best_of: STREAMING_BEST_OF,
        })
        .language(&self.language)
        .temperature_inc(WHISPER_TEMPERATURE_INC)
        .print_progress(false);
        Ok(Box::new(WhisperSession {
            state,
            params,
            audio: Vec::new(),
            cache: Arc::clone(&self.cache),
        }))
    }
}

/// One utterance: its audio so far, and the decoder state `finalize` uses.
/// A session dropped without `finalize` drops the state too; the next
/// `open_session` then pays the cold start again.
struct WhisperSession {
    state: WhisperState,
    params: FullParams,
    /// The whole utterance, 16 kHz mono.
    ///
    /// shortcut: unbounded (64 kB per second of speech); cap it if a VAD
    /// that never reports silence turns up in practice.
    audio: Vec<f32>,
    cache: Arc<StateCache<WhisperState>>,
}

impl TranscriptionSession for WhisperSession {
    /// Only buffers; see the module doc for why nothing is decoded here.
    fn push_audio(&mut self, samples: &[f32]) -> Result<Vec<TranscriptSegment>> {
        self.audio.extend_from_slice(samples);
        Ok(vec![])
    }

    fn finalize(self: Box<Self>) -> Result<Vec<TranscriptSegment>> {
        let Self {
            mut state,
            params,
            audio,
            cache,
        } = *self;
        if audio.is_empty() {
            cache.put(state);
            return Ok(vec![]);
        }
        // On an error the state is dropped, not cached: it may hold decoder
        // state we cannot characterise, and one cold start is better than
        // silently biasing the next utterance.
        let segments = decode(&mut state, params, &audio)
            .map_err(|e| PrimerError::Speech(format!("whisper decode: {e}")))?;
        cache.put(state);
        Ok(segments)
    }
}

/// Decode `audio` in one pass (whisper.cpp itself steps through anything
/// longer than its 30 s window) and collect the segments. Returns none
/// when the decode is a low-confidence guess (see the module doc).
fn decode(
    state: &mut WhisperState,
    params: FullParams,
    audio: &[f32],
) -> whisper_cpp_plus::Result<Vec<TranscriptSegment>> {
    state.full(params, audio)?;
    let token_logprobs = (0..state.full_n_segments()).flat_map(|i| {
        let state = &*state;
        (0..state.full_n_tokens(i))
            .filter_map(move |t| state.full_get_token_data(i, t))
            .map(|token| token.plog)
    });
    if is_low_confidence(token_logprobs) {
        tracing::debug!(
            target: "primer::speech",
            "whisper: dropped a low-confidence decode (no speech)"
        );
        return Ok(vec![]);
    }
    (0..state.full_n_segments())
        .map(|i| {
            let (start, end) = state.full_get_segment_timestamps(i);
            Ok(TranscriptSegment {
                text: state.full_get_segment_text(i)?,
                start_ms: clamp_signed_ms_to_u64(start * MS_PER_WHISPER_TICK),
                end_ms: clamp_signed_ms_to_u64(end * MS_PER_WHISPER_TICK),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use primer_core::i18n::Locale;

    /// Pin `Locale::pack_id()` to ISO-639-1 codes that Whisper accepts
    /// as transcription language. `build_local_backends` passes this
    /// value through to [`WhisperStt::with_language`] so multilingual
    /// Whisper models transcribe in the learner's locale instead of the
    /// default `"en"`. Regression guard for the bug where German speech
    /// was transcribed as English under the multilingual `small.bin`
    /// model because the locale was never wired through.
    #[test]
    fn pack_id_is_iso_639_1_for_whisper() {
        assert_eq!(Locale::English.pack_id(), "en");
        assert_eq!(Locale::German.pack_id(), "de");
    }
}

#[cfg(test)]
mod state_cache_tests {
    //! Unit tests for the [`state_cache::StateCache`] type used by
    //! [`WhisperStt`] to reuse a [`WhisperState`] across utterances
    //! (closes #133). The cache itself is generic so we test against
    //! `i32` — that side-steps `WhisperState`'s "needs a real GGML
    //! model on disk" construction cost and lets us pin the
    //! take/put invariants without an integration test.
    use super::state_cache::StateCache;

    /// A freshly-constructed cache holds nothing — first `take()`
    /// returns `None`, which is what tells [`WhisperStt::open_session`]
    /// to pay the cold-start cost (≈500 ms KV-cache allocation).
    #[test]
    fn new_cache_is_empty() {
        let cache: StateCache<i32> = StateCache::new();
        assert!(cache.take().is_none());
    }

    /// After `put`, the next `take` returns the value. This is the
    /// hot path: a finalised session returns its state and the next
    /// `open_session` picks it up.
    #[test]
    fn put_then_take_returns_value() {
        let cache: StateCache<i32> = StateCache::new();
        cache.put(42);
        assert_eq!(cache.take(), Some(42));
    }

    /// `take` consumes the cached value — the second `take` sees
    /// nothing. This is what makes the cache a single-slot reservation:
    /// if two `open_session` calls race, the loser falls back to
    /// constructing a fresh state rather than sharing a state that
    /// holds per-utterance state (audio_buf, prompt_tokens, n_iter).
    #[test]
    fn take_empties_cache() {
        let cache: StateCache<i32> = StateCache::new();
        cache.put(42);
        let _ = cache.take();
        assert!(cache.take().is_none());
    }

    /// `put` overwrites whatever was there. Pins the "last put wins"
    /// invariant for the rare-but-possible case where two
    /// `open_session` calls race: both `take()` (one gets the cached
    /// state, the other constructs fresh), both finalize, both
    /// `put()`. The second `put` replaces the first; the displaced
    /// state is dropped. Safe: both states were independently in
    /// known-clean post-flush states when they were put back.
    #[test]
    fn put_replaces_existing_value() {
        let cache: StateCache<i32> = StateCache::new();
        cache.put(1);
        cache.put(2);
        assert_eq!(cache.take(), Some(2));
    }
}
