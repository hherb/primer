# Speech and the voice loop

Voice mode is a working feature today: a child speaks, a VAD detects the end of the utterance, an STT backend transcribes it, the dialogue manager produces a response token-stream, a TTS backend starts synthesising it from its first complete phrase while the rest is still being generated, and cpal pushes the resulting audio out the speaker — all without leaving the local machine. The state machine that ties these stages together is `LISTEN → LATENT_THINK → SPEAK → LISTEN`, with strict no-barge-in in either direction. The default portable stack is Silero (VAD) + Whisper (STT) + Piper (TTS), but STT and TTS are now **decoupled runtime choices** (see "Decoupled STT and TTS" below), and on Apple platforms native backends are available too.

The state machine itself is the shared [`voice_loop`](../../src/crates/primer-speech/src/voice_loop/) module on `primer-speech` (behind the `voice-loop` cargo feature). Both binaries consume it: `primer-cli` in `--speech` mode (via a `StdoutObserver`) and `primer-gui` via its Voice-mode toggle (via a `TauriEventObserver` emitting `primer://voice/*` events). The earlier CLI-only `speech_loop.rs` is now the thin [`primer-cli/src/speech_loop/`](../../src/crates/primer-cli/src/speech_loop/) adapter (`DialogueResponder` + `StdoutObserver`) that calls into `voice_loop`; the loop logic, the mic/speaker construction, and the no-barge-in invariants all live in the shared module so the two binaries never fork their voice behaviour.

The chapter is necessarily long because the voice loop is the densest invariant-laden subsystem in the codebase. The compute pieces (VAD, STT, TTS) are well-trodden problems, but the glue around them — when the mic is muted, when the audio thread drops samples, how a phrase tail makes it through a streaming resampler, what happens when a 2-line response runs into a 500 ms ringbuf — is where most of the bugs lived during Phase 2 development, and where the comments in the [voice_loop module](../../src/crates/primer-speech/src/voice_loop/) carry hard-won detail. Read this chapter alongside those files when you touch voice code.

This chapter also relies heavily on vendored crates: four `[patch.crates-io]` patches (`piper-rs`, `silero-vad-rust`, `ort-sys`, `whisper-cpp-plus-sys`) plus the Supertonic fork at [src/vendor/supertonic-rs/](../../src/vendor/supertonic-rs/), which `primer-speech` takes as a path dependency (`supertonic-tts`) because upstream publishes no crate. That is not aesthetic; it is mechanical. The patches are documented below.

## The five speech traits and the Named base trait

The five speech traits all live in [primer-core/src/speech.rs](../../src/crates/primer-core/src/speech.rs):

| Trait | Purpose |
|---|---|
| [`VoiceActivityDetector`](../../src/crates/primer-core/src/speech.rs) | Audio frames in, per-chunk speech-state events out (`SpeechStart` / `SpeechEnd` / `None`). |
| [`SpeechToText`](../../src/crates/primer-core/src/speech.rs) | One-shot: full audio buffer in, transcript out. |
| [`StreamingSpeechToText`](../../src/crates/primer-core/src/speech.rs) | Open a [`TranscriptionSession`](../../src/crates/primer-core/src/speech.rs), push samples, drain segments. |
| [`TextToSpeech`](../../src/crates/primer-core/src/speech.rs) | One-shot: text in, audio buffer out. |
| [`StreamingTextToSpeech`](../../src/crates/primer-core/src/speech.rs) | Open a [`SynthesisSession`](../../src/crates/primer-core/src/speech.rs), push partial text, drain audio chunks per phrase. |

Every one of those traits inherits from a single base trait, [`Named`](../../src/crates/primer-core/src/speech.rs):

```rust
// src/crates/primer-core/src/speech.rs
pub trait Named {
    fn name(&self) -> &str;
}

pub trait VoiceActivityDetector: Named + Send { /* ... */ }
pub trait SpeechToText: Named + Send + Sync { /* ... */ }
pub trait StreamingSpeechToText: Named + Send + Sync { /* ... */ }
pub trait TextToSpeech: Named + Send + Sync { /* ... */ }
pub trait StreamingTextToSpeech: Named + Send + Sync { /* ... */ }
```

The reason: a single backend struct often implements both the one-shot variant and the streaming variant of the same family — the Whisper backend is both `SpeechToText` and `StreamingSpeechToText`; Piper is both `TextToSpeech` and `StreamingTextToSpeech`. If `name()` were declared on both leaf traits, an implementor would have to write it twice, and every direct call site would have to disambiguate via UFCS (`<T as SpeechToText>::name(...)`). With `Named` as a super-trait, each backend writes `name()` once and every leaf gets it for free. The unit test [`named_super_trait_resolves_via_each_speech_trait`](../../src/crates/primer-core/src/speech/tests.rs) is the canary that pins this invariant — adding a sixth speech trait should add a sixth assertion there.

## Concrete backends and feature gates

Stub backends always build. They live in [primer-speech/src/stub.rs](../../src/crates/primer-speech/src/stub.rs) and return canned silent buffers — they exist so the compile graph for the default workspace build stays light, and so unit tests can dispatch through trait objects without pulling in any real audio code.

Real backends are gated behind cargo features in [primer-speech/Cargo.toml](../../src/crates/primer-speech/Cargo.toml):

| Feature | Role | Pulls in | Notes |
|---|---|---|---|
| `silero` | VAD | [silero-vad-rust](../../src/vendor/silero-vad-rust/) (vendored) | The VAD on every non-macOS-26 build, including macOS-native. |
| `whisper` | STT | `whisper-cpp-plus` (its `-sys` crate [vendored](../../src/vendor/whisper-cpp-plus-sys/)) | The portable STT; required for Hindi. |
| `piper` | TTS | [piper-rs](../../src/vendor/piper-rs/) (vendored) | The portable streaming TTS. |
| `supertonic` | TTS | [supertonic-rs](../../src/vendor/supertonic-rs/) (vendored fork, `ort`-based) | One multilingual model (32 languages incl. Hindi/Japanese); Piper-class CPU RTF. |
| `cpal` | audio I/O | `cpal` + `ringbuf` + `rubato` | Mic capture + speaker output. |
| `voice-loop` | state machine | (the above building blocks) | The shared `LISTEN → LATENT_THINK → SPEAK` loop both binaries consume. |
| `macos-native` | STT + TTS | `objc2-speech` / AVFoundation | `SFSpeechRecognizer` STT + `AVSpeechSynthesizer` TTS on macOS 13+; en-US / de-DE. Silero stays the VAD. |
| `macos-native-26` | STT + VAD + TTS | Swift sidecar via `swift-bridge` | `SpeechAnalyzer`/`SpeechTranscriber`/`SpeechDetector` on macOS 26+; AVSpeechSynthesizer for TTS. **Mutually exclusive with `macos-native`** (a `compile_error!` enforces the XOR). |
| `android-native` | STT + VAD + TTS | `jni` + `serde_json` (cpal-free) | Android on-device `SpeechRecognizer` STT + `TextToSpeech` TTS + derived VAD via a Kotlin/JNI bridge; the Android analogue of `macos-native-26`. **Mutually exclusive with `macos-native` / `macos-native-26`** (`compile_error!` XOR). |

The portable building-block features are individually selectable for development — you can build with `--features silero` alone if you only want to exercise the VAD against a recorded WAV — but the `--speech` flag on `primer-cli` requires the full portable stack. The CLI's `speech` feature pulls Silero, Whisper, Piper, cpal, and the `voice-loop` state machine in transitively:

```bash
~/.cargo/bin/cargo build --features primer-cli/speech
```

The Apple-native backends layer on top: build with `--features primer-cli/speech,primer-cli/macos-native` (macOS 13+) or `--features primer-cli/speech,primer-cli/macos-native-26` (macOS 26+). The `macos-native`/`macos-native-26` XOR is enforced at compile time in `primer-speech/src/lib.rs`, `primer-cli/src/main.rs`, and `primer-gui/src/lib.rs`. The GUI mirrors these features as `primer-gui/speech`, `primer-gui/macos-native`, and `primer-gui/macos-native-26`.

Two pure helper modules round out the crate: [vad_debounce.rs](../../src/crates/primer-speech/src/vad_debounce.rs) carries the silence-debounce state machine ("how many consecutive silent chunks before we declare the utterance over?") and [phrase_split.rs](../../src/crates/primer-speech/src/phrase_split.rs) carries the streaming phrase splitter that the Piper (and Supertonic, and AVSpeechSynthesizer) backend uses to chunk LLM output on `. ! ?` boundaries. Both are dependency-free of the rest of the crate so they can be unit-tested without a backend.

## Decoupled STT and TTS

STT and TTS are independent runtime choices (issue #170). STT picks *which voice-loop builder skeleton* runs; TTS picks *which synthesiser is injected into it*; they vary independently. The three voice-loop builders no longer construct their own TTS — each takes an injected `tts: Arc<dyn StreamingTextToSpeech>` plus a `VoiceProfile`.

Two shared helpers in [voice_loop/selectors.rs](../../src/crates/primer-speech/src/voice_loop/selectors.rs) are the single construction path both binaries use:

- `build_tts(TtsBackend, &TtsAssets) -> (Arc<dyn StreamingTextToSpeech>, VoiceProfile)` — feature-gated per arm; an uncompiled choice returns a `PrimerError::Speech` with a "rebuild with `--features X`" hint (the same shape as the qnn backend pattern).
- `build_voice_backends(SttBackend, tts, voice, whisper_model, …)` — cfg-dispatches to the Whisper / macos-native / macos-native-26 builder skeleton.

The `SttBackend { Whisper, MacosNative }` and `TtsBackend { Piper, Supertonic, MacosNative }` enums live in `primer-speech`, gated on the `voice-loop` building blocks. The CLI uses them directly via `--tts piper|supertonic` (with `--supertonic-dir` / `--supertonic-voice-style` required when `--tts supertonic`, enforced by a clap `ArgGroup` plus a runtime `validate_speech_assets` completeness check). The GUI defines its *own* mirror `config::SttBackend` / `config::TtsBackend` enums (because the `primer-gui/src/config/` module — split into `types/` + `persistence` + `view` submodules behind a flat `pub use` façade in `mod.rs`, with `types/` itself a directory module — is always compiled but `primer-speech` is an optional dep) and offers separate STT and TTS dropdowns in Settings → Speech; the GUI→`primer_speech` enum conversion happens at the `speech`-gated `voice/backends.rs` boundary.

> **Why:** decoupling is what lets Supertonic (the multilingual TTS, the reason Hindi voice works) pair with Whisper STT independently — Hindi has no on-device Apple STT, so the Hindi voice path is Whisper-STT + Supertonic-TTS. macOS-native STT/TTS have no `hi-IN` anyway, so the CLI macos-native build stays compile-time AVSpeech.

> **Gotcha:** the three cpal-based voice-loop builders (shared by both binaries) are gated so each file is built by exactly one cargo feature: [backends.rs](../../src/crates/primer-speech/src/voice_loop/backends.rs) (Whisper + injected TTS), [backends_macos_native.rs](../../src/crates/primer-speech/src/voice_loop/backends_macos_native.rs) (SFSpeechRecognizer + Silero + injected TTS), [backends_macos_native_26.rs](../../src/crates/primer-speech/src/voice_loop/backends_macos_native_26.rs) (SpeechAnalyzer + derived VAD + injected TTS). All three re-export at `voice_loop::*` — **call sites must use the public re-export** (`voice_loop::build_local_backends_macos_native`), not the inner module path, so a future internal rename doesn't break callers. Shared mic/speaker/closure helpers live in `voice_loop::backends_common` so the post-mic construction is verified once, not copied three times. (The cpal-free Android builder is the fourth; see below.)

## Apple-native speech backends

Two Apple-native feature stacks exist for macOS (and, eventually, iOS — the modules are internally Apple-portable via `cfg(target_vendor = "apple")`).

- **`macos-native`** ([primer-speech/src/macos/](../../src/crates/primer-speech/src/macos/)) uses `SFSpeechRecognizer` with `requiresOnDeviceRecognition = true` (a hard error if the locale isn't on-device — it never falls back to the network, per [[project_strict_offline_first]]) for STT, and a streaming `AVSpeechSynthesizer` (`writeUtterance:toBufferCallback:` + `PhraseSplitter`) for TTS. Silero stays the VAD (the macOS-26-only `SpeechDetector` would break the macOS 13 floor). Locales: `en-US`, `de-DE`.
- **`macos-native-26`** ([primer-speech/src/macos26/](../../src/crates/primer-speech/src/macos26/)) uses `SpeechAnalyzer` + `SpeechTranscriber` + `SpeechDetector` via a Swift sidecar at `crates/primer-speech/swift-sources/Macos26PipelineImpl.swift`, bridged to Rust through `swift-bridge` and compiled to `libMacos26Pipeline.a` by the crate's `build.rs` (`swiftc`). It reuses `MacosTextToSpeech` for TTS (AVSpeechSynthesizer is unchanged on macOS 13+ and 26+). VAD events are *derived* from transcriber activity by `DerivedVadStateMachine`. Empirically ~100× faster to first partial than Whisper (~30 ms vs ~3.8 s). Locales: `en-US`, `de-DE` (Hindi errors loudly — `SpeechTranscriber` has no `hi-IN` as of macOS 26.5).

Both are the friction-free demo surface, not production children's hardware: asset download is OS-managed (silent), and the `macos-native`/`macos-native-26` XOR is enforced by a `compile_error!`. See the long-form gotchas in [CLAUDE.md](../../CLAUDE.md) for the main-thread / `dispatch2` requirements, the streaming `mpsc<SynthesisEvent>` channel discipline, and the `dispatch2` whole-struct-capture (RFC 2229) trap.

## Android-native speech backend

The `android-native` feature ([primer-speech/src/android/](../../src/crates/primer-speech/src/android/)) is the Android analogue of `macos-native-26`: a fully on-device, **cpal-free** voice path that uses the OS's own engines — Android `SpeechRecognizer` (ASI/SODA) for STT, `TextToSpeech` for TTS — plus a *derived* VAD, all reached through a Kotlin/JNI bridge. It reuses the shared `voice_loop` state machine and pairs naturally with the NPU `QnnBackend`, so the whole turn runs offline inside the Tauri-Android APK. It is a device-verified **POC** (the on-device acceptance turn ran on a RedMagic 11 Pro, 2026-06-19) with robustness follow-ups tracked in issue #260.

The Rust side splits along the same pure-core / device-edge line as the rest of the crate — decision logic compiles and is host-tested on every build; only the JNI calls are `#[cfg(target_os = "android")]`:

| Module | Role |
|---|---|
| [bridge.rs](../../src/crates/primer-speech/src/android/bridge.rs) | The `AndroidSpeechBridge` trait (Rust→Kotlin, one-directional sync calls; events flow back by polling) + a scriptable `MockBridge` for host tests. |
| [capabilities.rs](../../src/crates/primer-speech/src/android/capabilities.rs) | Pure `SpeechCapabilities` / `TtsVoiceInfo` types + `select_offline_voice` (rejects any network-required or not-installed voice, per [[project_strict_offline_first]]). |
| [events.rs](../../src/crates/primer-speech/src/android/events.rs) | The `#[serde(tag = "kind")]` `SpeechEvent` enum (`Partial` / `Final` / `EndOfSpeech` / `SttError` / `TtsDone` / `TtsError`) whose JSON shape matches the Kotlin emitter exactly. |
| [vad.rs](../../src/crates/primer-speech/src/android/vad.rs) | `AndroidDerivedVad` — synthesises `VadEvent` edges from recognizer callbacks (first non-empty partial/final → `SpeechStart`; `EndOfSpeech`/`Final` → `SpeechEnd`). Mirrors `macos26/vad.rs` but kept separate (discrete `onEndOfSpeech` vs. continuous partials). |
| [stt.rs](../../src/crates/primer-speech/src/android/stt.rs) | The recognizer consumer: pure `arm_action` / `process_event` / `should_rearm` / `should_force_rearm` helpers plus the async `run_recognizer_loop` driver. |
| [tts.rs](../../src/crates/primer-speech/src/android/tts.rs) | `AndroidTts` — a `StreamingTextToSpeech` that blocks until the OS reports `onDone` and emits **no** PCM (Android plays the audio itself). |
| [jni_bridge.rs](../../src/crates/primer-speech/src/android/jni_bridge.rs) | The real `JniSpeechBridge` over JNI (`target_os = "android"`). |
| [vm.rs](../../src/crates/primer-speech/src/android/vm.rs) | A set-once `VmCache` for the process-wide `JavaVM` and the `PrimerSpeech` class `GlobalRef`, both populated by `nativeInit`. |

The voice-loop builder [voice_loop/backends_android_native.rs](../../src/crates/primer-speech/src/voice_loop/backends_android_native.rs) (`build_android_voice_backends`) is cpal-free: it reuses `ChannelStt` verbatim (final transcripts feed it over an mpsc), wires `AndroidTts`, and spawns the recognizer consumer task. The GUI selects it via the `#[cfg(feature = "android-native")]` Tauri commands in [primer-gui/src/commands/voice_android.rs](../../src/crates/primer-gui/src/commands/voice_android.rs) (`start/stop/cancel_voice_response_android`, `open_app_settings`), with `android_voice_available()` as the compile-time capability flag.

The Kotlin half lives at [PrimerSpeech.kt](../../src/crates/primer-gui/gen/android/app/src/main/java/org/theprimer/gui/PrimerSpeech.kt); `MainActivity.onCreate` calls `PrimerSpeech.init(ctx)` then the Rust-exported `nativeInit()` and requests the `RECORD_AUDIO` permission.

> **Gotcha — classloader.** `JNIEnv::find_class()` on a native-attached thread uses the system classloader, which cannot see app classes. `nativeInit` therefore caches the `PrimerSpeech` class as a `GlobalRef` (in `vm.rs`), and every bridge call resolves the class from that cached ref rather than `find_class`. Confirmed on-device 2026-06-19.

> **Gotcha — main-Looper + poll model.** `SpeechRecognizer` and `TextToSpeech` must be created and driven on the main Looper, but JNI calls arrive on a native attached thread, so every Kotlin method posts to a `Handler(Looper.getMainLooper())` and blocks on a `CountDownLatch`. Recognizer callbacks push JSON onto a thread-safe `LinkedBlockingQueue`, which the Rust side drains via `pollSpeechEvent(timeoutMs)` — there are **no** Kotlin→Rust upcalls.

> **Gotcha — `onEndOfSpeech` is not enqueued.** Android fires `onEndOfSpeech` *before* `onResults`, so forwarding it would drive `SpeechEnd` before the transcript is queued and produce an empty utterance. `onResults` (final) is the single terminal edge.

> **Gotcha — recreate-per-arm + the silent-dead-recognizer watchdog.** The on-device recognizer degrades under sustained reuse and on a mid-session connectivity (airplane) toggle, so `startListening` destroys and recreates the recognizer on **every** arm (#254, device-confirmed: 27 clean arm cycles, airplane-toggle recovery). A residual failure mode remained (#259): a fresh recognizer can die with a terminal `ERROR_SERVER_DISCONNECTED` and emit *nothing*, wedging the armed loop. The fix is a liveness watchdog — `should_force_rearm` forces a re-arm when no recognizer event arrives within `RECOGNIZER_WATCHDOG_TIMEOUT` (12 s, comfortably longer than the healthy ~5 s `NO_MATCH` idle cadence). No-barge-in is in place via the shared `speaking` `Arc<AtomicBool>` (the recognizer is paused during SPEAK). Because SPEAK now pushes a reply one phrase at a time, `AndroidTtsSession` raises the flag on its first `push_text` and clears it only when the session is dropped, so there is no gap between phrases in which the recognizer could re-arm.

> **Gotcha — permission-denied UX.** `start_voice_mode_android` checks `has_record_audio_permission()` up front and returns a typed `StartVoiceModeError::PermissionDenied` (rendered as a "microphone needed" banner with an **Open settings** button → `open_app_settings()`). A genuine JNI failure surfaces as a generic error, *not* `PermissionDenied`, so it never misdirects the user to the settings page.

## Why piper-rs is vendored at src/vendor/piper-rs/

The upstream `piper-rs` 0.1.9 release was built against a pre-`rc.10` revision of the [ort](https://github.com/pykeio/ort) ONNX-runtime crate. The rest of the workspace pins `ort = "=2.0.0-rc.10"` (the version that `silero-vad-rust 6.2` was built against), so dropping in upstream `piper-rs` produces a duplicate-`ort` error at link time.

The vendored copy at [src/vendor/piper-rs/](../../src/vendor/piper-rs/) carries a small patch fixing three call sites where the `ort` API surface changed at `rc.10`:

- `Value::from_array` now wants owned arrays.
- `Session::run` now takes `&mut self`.
- `try_extract_tensor` now returns `(&Shape, &[T])`.

The patch is wired up in the workspace [Cargo.toml](../../src/Cargo.toml):

```toml
# src/Cargo.toml
[patch.crates-io]
piper-rs = { path = "vendor/piper-rs" }
silero-vad-rust = { path = "vendor/silero-vad-rust" }
```

The intersection of `ort` versions between `piper-rs` 0.1.x and `silero-vad-rust` 6.2 is empty, so until upstream releases an `rc.10`-compatible version the fork stays. The smoke binary [tts_hello.rs](../../src/crates/primer-speech/examples/tts_hello.rs) covers the basic synth path so a future upstream update can be validated end-to-end with one command.

## Why silero-vad-rust is vendored at src/vendor/silero-vad-rust/

Three patches, all small:

1. **`is_multiple_of(N)` → `% N == 0`.** Upstream uses `is_multiple_of`, which was unstable when the patch was written. It has been stable since Rust 1.87, so this rewrite is now obsolete and harmless; the vendor copy stays for patch 2.
2. **`load-dynamic` removed from the `ort` feature list.** Removing it lets us link ONNX Runtime statically. Combined with the explicit `download-binaries` and `copy-dylibs` features that [primer-speech/Cargo.toml](../../src/crates/primer-speech/Cargo.toml) lists for `ort`, this achieves a fully static `libonnxruntime` link with no `dlopen` failure at runtime.
3. **Crate-level `#![allow(unused_variables, dead_code)]`** to silence two upstream warnings under Primer's `-D warnings` build profile.

The patch ships as the entire vendored crate at [src/vendor/silero-vad-rust/](../../src/vendor/silero-vad-rust/) and is wired into [src/Cargo.toml](../../src/Cargo.toml) alongside `piper-rs` (see snippet in the previous section). Drop the vendor patch once a `silero-vad-rust` release drops `load-dynamic` from its `ort` features.

## Why ort-sys is vendored at src/vendor/ort-sys/

The third vendored crate is `ort-sys` 2.0.0-rc.10 — a **verbatim** copy of the crates.io release with a single one-arm cfg patch in `src/internal/dirs.rs`: the Linux `cache_dir()` arm is broadened from `#[cfg(target_os = "linux")]` to `#[cfg(any(target_os = "linux", target_os = "android"))]`. rc.10 gates `cache_dir()` on windows/linux/macos with no catch-all, so on an Android host the function is configured out and `build.rs`'s `use ...::cache_dir` fails to resolve (E0432) — the Termux build blocker (issue #157). The Linux XDG logic works unchanged on Android because Termux populates `$XDG_CACHE_HOME` / `$HOME`.

It is wired into [src/Cargo.toml](../../src/Cargo.toml) alongside the others:

```toml
# src/Cargo.toml
[patch.crates-io]
piper-rs = { path = "vendor/piper-rs" }
silero-vad-rust = { path = "vendor/silero-vad-rust" }
ort-sys = { path = "vendor/ort-sys" }
whisper-cpp-plus-sys = { path = "vendor/whisper-cpp-plus-sys" }
```

> **Gotcha:** keep the rest byte-identical to rc.10 — the patch is a single cfg attribute so a future rebase onto a newer rc is a trivial re-apply. It is **rc.10-shaped, not main-shaped**: upstream `main` already made `cache_dir()` unconditional, so do not "modernise" the patch while the workspace remains pinned to rc.10. Both the `embedding` (fastembed) and `speech` (silero/whisper/piper) feature stacks pin `ort = "=2.0.0-rc.10"`, which is why this patch is load-bearing for both — drop it only once the workspace can move off the rc.10 pin entirely.

## Why whisper-cpp-plus-sys is vendored at src/vendor/whisper-cpp-plus-sys/

The fourth patch is `whisper-cpp-plus-sys` 0.1.4, verbatim except for its `bindgen` build-dependency, bumped from `0.69` to `0.72.1` (in both `Cargo.toml` and `Cargo.toml.orig`). Under libclang 22 (Ubuntu 26.04, which is today's `ubuntu-latest`, and current Fedora / Arch) bindgen older than 0.72.1 emits `whisper_full_params` as an empty placeholder struct, so `whisper-cpp-plus` fails with dozens of E0609 errors (rust-bindgen#3264, fixed by #3278; issue #414). The patch replaced an earlier CI workaround that pinned `LIBCLANG_PATH` to LLVM 21. The crate downloads whisper.cpp at build time, so the vendored copy is only ~100 KB. Drop it once an upstream release depends on bindgen ≥ 0.72.1 (0.1.5 still pins 0.69).

## Whisper STT details: language, decoding, confidence and the state cache

Four non-obvious facts about the Whisper backend bite if missed.

**Whisper's transcription language must be set explicitly from the learner's locale.** `WhisperStt::new(path)` defaults `language` to `"en"`. Without `.with_language(locale.pack_id())` in `voice_loop::backends::build_local_backends`, the multilingual `ggml-small.bin` model (used for `de`) is forced into English transcription mode, German audio comes out as approximate English, and the LLM then responds in English on a German-locale session. `Locale::pack_id()` returns ISO-639-1 — exactly the form Whisper accepts. This is pinned by `whisper::tests::pack_id_is_iso_639_1_for_whisper`.

**The whole utterance is decoded once, in `finalize`.** `push_audio` only buffers. The audio thread discards what `push_audio` returns, so `TranscriptionSession::finalize` must return everything the child said. `whisper_cpp_plus::WhisperStream` does not: it decodes a sliding window every 3 s and cuts its overlap to 200 ms after every second one, so a child who spoke for more than 6 s without a pause lost the beginning. One decode is also cheaper, because the encoder does the same work for any window up to 30 s; whisper.cpp steps through longer audio itself (issue #485). **Do not go back to `WhisperStream`.** The `#[ignore]`'d `finalize_returns_the_start_of_a_long_utterance` in [tests/whisper_stream_reuse.rs](../../src/crates/primer-speech/tests/whisper_stream_reuse.rs) pins this against a real model.

**Whisper drops its own low-confidence guesses** (issue #486). On silence or noise whisper.cpp's temperature-fallback retries sample at random and return a different, confident-looking invented sentence on each decode. `WhisperStt::open_session` therefore turns the retry off (`consts::speech::WHISPER_TEMPERATURE_INC` = 0; whisper.cpp's default is 0.2), and `decode` in [whisper.rs](../../src/crates/primer-speech/src/whisper.rs) returns no segments when the mean token log-probability is below `consts::speech::WHISPER_MIN_MEAN_TOKEN_LOGPROB` (−1.0, whisper.cpp's own `logprob_thold`). The check is the pure [`decode_confidence::is_low_confidence`](../../src/crates/primer-speech/src/decode_confidence.rs), compiled on every build so CI tests it. Measured with the retry off (`ggml-small.bin` / `ggml-small.en.bin`, synthetic speech): invented sentences scored −2.35 and −2.41, speech −0.11 to −0.61, and the short silence phrases ("Thank you.") −0.61 to −0.96 — above the floor, which is why the phrase list in the next section still matters. **Do not turn the retry back on:** with it the invented sentences score like speech and the floor cannot see them. The trade-off: unclear real speech below the floor is dropped instead of retried. Pinned by the `#[ignore]`'d `noise_yields_no_invented_sentence` (needs `PRIMER_WHISPER_MODEL_MULTILINGUAL`).

**`WhisperStt` reuses a single `WhisperState` across utterances via a single-slot `StateCache`** (issue #133). The first `open_session` constructs a fresh state (≈500 ms wallclock for KV-cache + GPU compute-buffer allocation on Apple Silicon); every later one takes the cached state. The re-cache policy is **happy-path-only**: the state goes back after a successful decode, and is dropped on an error or when a session is dropped without `finalize`, because it may then hold decoder state we cannot characterise — paying one cold start is safer than silently biasing the next utterance. The cache is single-slot by design (one VAD-driven session at a time per backend); mutex poisoning is non-fatal (logged, falls back to a fresh construction). The real-model check is the `#[ignore]`'d `reused_stream_does_not_bleed_prior_utterance`, which needs `PRIMER_WHISPER_MODEL` plus two 16 kHz mono WAVs in `PRIMER_WHISPER_AUDIO_A` / `_B` (on macOS, `say -o x.aiff …` + `afconvert -f WAVE -d LEI16@16000 -c 1` makes them without a microphone).

## STT noise never becomes a child turn

Whisper does not return an empty string on silence, a breath or room noise; it returns a confident hallucination — "Thank you.", `[BLANK_AUDIO]`, a subtitle credit. Before issue #326 that text became a persisted child turn and fed the concept extractor and the comprehension classifier, whose depth promotion is monotonic, so a phantom exchange could never be undone.

The guard is the pure [`noise_transcript::strip_noise(transcript, locale) -> &str`](../../src/crates/primer-speech/src/voice_loop/noise_transcript.rs). It returns what the child said, or `""` when the whole transcript is noise:

- it has no letter or digit at all (`"..."`, `"♪♪"`);
- it is one short bracketed or asterisked annotation (`[BLANK_AUDIO]`, `(no speech)`, `*sigh*`, up to `consts::speech::NOISE_ANNOTATION_MAX_CHARS` = 40 characters), possibly repeated;
- every sentence in it is one of the locale's known silence phrases ("Thank you. Thank you."). German has its own list, including Whisper's German artefacts "Das war's." and "SWR 2020" (issue #484); every other locale uses the English one;
- it contains a subtitle-credit substring (`amara.org`, `untertitel im auftrag`, …), whatever the locale.

Otherwise short `[…]` / `(…)` annotations at either end are stripped, repeatedly, and the rest is kept (`"[BLANK_AUDIO] why is the sky blue"` keeps only the question, issue #419). It works on the joined string because the audio thread joins Whisper's segments before `ChannelStt`. LATENT_THINK applies it to each iteration's new STT text *before* appending it to the transcript, so noise alone leaves the transcript empty and takes the empty path (no LLM call, no dialogue-manager turn, no observer transcript), and a noise continuation after a cancel neither joins nor erases the child's real question. Drops log at `tracing::debug!(target: "primer::speech")`. Because it is string-based it also covers the Android and macOS-native recognisers.

> **Gotcha:** the phrase list is matched by equality on the whole utterance, so a child who says *only* "thank you", "you", "danke" or "das war's" is dropped too. A silence phrase inside real speech ("Thank you. Why …?") is kept.

## The voice-loop state machine

The voice loop lives in the shared [voice_loop module](../../src/crates/primer-speech/src/voice_loop/) on `primer-speech`. Its three entry points are in [state_machine/entry.rs](../../src/crates/primer-speech/src/voice_loop/state_machine/entry.rs): `run_loop` (Arc-based, for the GUI), `run_loop_borrowed` (`'r`-lifetime `&mut DialogueManager`, for tests) and `run_loop_borrowed_until` (the same with an external stop receiver, for the CLI, which owns the DM directly). `primer-cli`'s `speech_loop` module is a thin consumer of it. `run_loop` returns a `LoopHandle` with a `stop_tx` (GUI End-voice-mode; the CLI's Ctrl+C sends the same stop through `run_loop_borrowed_until`) and a `cancel_response_tx` (GUI Stop button + Esc; aborts the in-flight LLM + TTS and returns to LISTEN). Per-binary behaviour differences live entirely in the `LoopObserver` implementation each binary supplies (CLI: `StdoutObserver`; GUI: `TauriEventObserver`).

`state_machine` is a directory module split by responsibility (issue #325, stage 1):

| File | Role |
|---|---|
| [mod.rs](../../src/crates/primer-speech/src/voice_loop/state_machine/mod.rs) | Flat `pub use` façade + the private `FALLBACK_LINE` spoken after an LLM error. |
| [types.rs](../../src/crates/primer-speech/src/voice_loop/state_machine/types.rs) | Public types: `LoopConfig`, `LoopBackends`, `Responder`, `LoopHandle`, `DrainHook`, `VoiceLoopError`, `VAD_EVENT_CHANNEL_CAPACITY`. |
| [entry.rs](../../src/crates/primer-speech/src/voice_loop/state_machine/entry.rs) | The three entry points above. |
| [inner.rs](../../src/crates/primer-speech/src/voice_loop/state_machine/inner.rs) | `run_loop_inner`: the LISTEN loop and the turn commit, calling `think.rs` and `speak.rs`. |
| [think.rs](../../src/crates/primer-speech/src/voice_loop/state_machine/think.rs) | LATENT_THINK: STT finalize, the noise guard, the quit check, the LLM `select!` and its cancels; returns a `Think` outcome. |
| [speak.rs](../../src/crates/primer-speech/src/voice_loop/state_machine/speak.rs) | SPEAK: mic gate, synthesis (`speak` for a finished reply, `speak_streaming` for one still being generated), drain. |
| `mocks.rs`, `stream_tests.rs` | Tests (`stream_tests.rs` runs on tokio's paused clock, hence the `test-util` dev-dependency). |

At runtime it cycles through these logical states:

```
LISTEN  → mic open, VAD watching for SpeechStart
  ↓ (SpeechStart)
LATENT_THINK + LISTEN  → child speaking; the STT session buffers the audio;
                         on SpeechEnd, finalize transcript
  ↓ (SpeechEnd)
THINK   → mic still open (cancel-on-SpeechStart aborts the LLM if the
          child resumes); noise dropped, quit phrase checked; call the
          dialogue manager; LLM streams the reply into a PhraseSplitter
  ↓ (first complete phrase ready AND MIN_THINK_HOLD elapsed,
  ↓  or the whole reply finished first)
SPEAK   → mic muted; each phrase is pushed to TTS as it completes
          while the LLM keeps streaming; cpal pushes to speakers;
          await drain hook
  ↓ (drain complete)
LISTEN  → next utterance
```

Two invariants:

- **The Primer never speaks over the child.** During LATENT_THINK and THINK the mic stays open. SPEAK starts only once the reply's first complete phrase is ready **and** `consts::speech::MIN_THINK_HOLD` (1.2 s, owner decision D1 of #325) has passed since the attempt began. If the child starts speaking again before that, the `cancel-on-SpeechStart` path aborts the in-flight inference call cleanly and the turn is retried with the longer utterance.
- **The child never speaks over the Primer.** During SPEAK the mic is hard-muted via the `is_speaking` flag (next section) — incoming samples are drained and discarded, the active STT session is dropped, and local buffers are cleared. The mic does not re-open until the speaker ringbuf is fully drained.

### Streaming the reply into TTS

Until issue #325 SPEAK waited for the whole reply. Now `think.rs` forwards each `on_chunk` delta over a per-attempt unbounded channel into a `PhraseSplitter`. At the first complete phrase (and once the hold has passed) it hands the transcript and the buffered chunks to the observer and calls `speak.rs::speak_streaming`, which pushes each later phrase to TTS as it completes while the deltas keep reaching the observer live. Details that matter when touching this code:

- **The closing sentence is not held back.** The token stream only ends after the dialogue manager's post-reply work (the save, and periodically a summary LLM call). So when the stream sits on a complete final sentence with no new delta for `consts::speech::STREAM_TAIL_FLUSH_IDLE` (300 ms), SPEAK says it anyway (`PhraseSplitter::ends_at_boundary` decides).
- **Stop is honoured per phrase.** A phrase push blocks, so the `select!` alone would miss a press once the reply has resolved. `speak_streaming` and `speak` re-read Stop and the external stop before every push (`say`) and drop the TTS session without `finalize`.
- **A Stop silences the speaker** (#325 stage 4). Synthesis runs ahead of playback, so up to 5 s of audio can sit in the speaker ringbuf. When a press cut the reply short, `end_of_turn` calls `LoopBackends.clear_speaker` after the flush sentinel and before the drain wait. It also listens for Stop and the external stop during the drain wait and clears then. The hook (`ClearSpeaker`, built by `backends_common::make_clear_speaker`) sets `SpeakerSink::discard_flag`; the cpal output callback empties the ringbuf at its next run (`cpal_io::discard_if_requested`), because only the consumer side can drop samples. It is `None` in tests and on Android, where the OS owns playback. A reply spoken in full, or ended by a TTS error, is never cleared. A press during a blocking `push_text` is seen only when that push returns.
- **An error after audio has started** speaks the held partial sentence and then *appends* `FALLBACK_LINE` (shown after a `\n\n` separator). The spoken-but-unrecorded prefix is accepted (owner decision D4). Before audio has started, an LLM error replaces the streamed chunks with `FALLBACK_LINE` alone.
- **The end-of-turn tail always runs** (flush sentinel, drain hook, un-gate, stale-event drain), a TTS error included.
- **A reply that completes before the hold** takes the older whole-reply path (`speak`), which still pushes it phrase by phrase and honours Stop the same way.
- **A quit phrase is caught straight after STT**, before any LLM call (`Think::Quit`, owner decision D2), so it records no dialogue-manager turn.
- **Stale Stop presses are drained** before each LLM attempt (issue #423): a cancel only applies to the response it was pressed against, so presses queued during LISTEN never cancel the next question. A press during SPEAK stops that reply (see above).
- **A loop error is reported as an exit** (issue #429). An `Err` from `run_loop_inner` (a TTS push/finalize failure, an STT `open_session` failure) emits `on_state_change(Exit)` + `on_exit(ExitReason::Error)` (wire name `"error"`) before returning, so the GUI leaves voice mode with a "Voice mode ended (error)" toast instead of sitting on a dead mic.

> **Why:** No barge-in is pedagogical, not a POC limitation. Learning to listen — to wait for the answer rather than interrupting — is part of the educational experience the Primer is trying to deliver. Don't "fix" this by adding barge-in support; ask first.

## The is_speaking flag and drain-hook discipline

The mute mechanism is an `Arc<AtomicBool>` plumbed from [`run_loop`](../../src/crates/primer-speech/src/voice_loop/state_machine/entry.rs) into the audio capture thread. The audio thread polls the flag every 5 ms; while it reads `true`, it drains and discards mic samples instead of feeding them to the VAD.

Around SPEAK, the flag is set to `true` before the first phrase is pushed to cpal, and cleared only after the speaker ringbuf has fully drained. The drain wait runs through the [`DrainHook`](../../src/crates/primer-speech/src/voice_loop/state_machine/types.rs) abstraction:

```rust
// src/crates/primer-speech/src/voice_loop/state_machine/types.rs
pub type DrainHook =
    Box<dyn FnMut() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> + Send>;
```

In production, the hook is a `tokio::task::spawn_blocking` wrapper around [`primer_speech::wait_for_drain`](../../src/crates/primer-speech/src/cpal_io.rs). `wait_for_drain` polls the speaker ringbuf's `occupied_len()` until it reads zero on three consecutive 10 ms checks (defending against momentary cpal buffer underruns being misread as "drained"), then waits an additional 80 ms grace period for cpal's own internal output buffer to flush, with a 5 s sanity cap that includes the grace window. The production hook is built once, in `voice_loop::backends_common::make_drain_hook`. In tests, `run_loop` accepts `None` as the hook because mock speaker sinks have no real ringbuf to drain.

> **Gotcha:** Calling `std::thread::sleep` directly inside `on_audio` (which runs in the same task as `run_loop`) would block other tasks for up to 5 s and panic outright on a single-threaded tokio runtime. Going through `spawn_blocking` is what keeps the synchronous wait off the tokio worker. If you change the drain mechanism, preserve this property — the on_audio path must never sleep on the runtime thread.

> **Gotcha (macOS-native CLI):** on a `cfg(all(target_os = "macos", feature = "macos-native"))` build, `primer-cli` runs its tokio runtime as `Builder::new_current_thread()` on the OS main thread, because AVSpeechSynthesizer dispatches its PCM callbacks to the GCD main queue and a plain `NSRunLoop::runUntilDate` from a CLI cannot drain it. Background tokio tasks (classifier, extractor, comprehension, embedding) are then cooperatively scheduled on main and stall during synthesis — they catch up at the start of the next turn via `await_pending_post_response`, which is exactly when the dialogue manager already expects them, so user-visible behaviour is unchanged.

The speaker producer is wrapped in `Arc<Mutex<HeapProd<f32>>>` so both the `on_audio` push path and the drain hook can access it. The mutex is uncontended in practice — push and observe never overlap by the state-machine design — but is needed because Rust's type system cannot prove that on its own.

## Speaker ringbuf sizing

The speaker SPSC ring buffer is sized for ~5 s of 48 kHz mono audio:

```rust
// src/crates/primer-speech/src/cpal_io.rs
const SPEAKER_RINGBUF_CAPACITY: usize = 240_000;
```

The previous size of 24,000 samples (~500 ms) had a subtle and devastating failure mode: when Piper synthesised a multi-phrase response faster than cpal drained, the ringbuf filled, the producer dropped samples on push failure, and only the first phrase made it through. The child would hear "The Sun is a star." and silence where the rest of the answer should have been. The 240,000-sample capacity comfortably absorbs a multi-second phrase without back-pressure.

> **Gotcha:** Never shrink the speaker ringbuf below 240,000 samples. The previous 24,000-sample buffer dropped phrases — only the first phrase of a multi-phrase response made it through. If you find yourself reducing this for a memory-constrained build target, you need a different fix (e.g. block-on-full instead of drop-on-full), not a smaller buffer.

## Markdown stripping for TTS

The LLM produces markdown — `*emphasis*`, `**strong**`, `` `code` `` — and Piper has no idea what to do with asterisks or backticks. They come out as literal "asterisk asterisk" or get phonemised into something garbled. So before pushing to the TTS backend, the voice loop runs the response through [`strip_markdown_for_tts`](../../src/crates/primer-speech/src/voice_loop/tts_markdown.rs), which removes paired markers and leaves bare unmatched ones alone:

| Input | Stripped |
|---|---|
| `*why*` | `why` |
| `**important**` | `important` |
| `` `code` `` | `code` |
| `a* footnote` | `a* footnote` (bare unmatched stays) |
| `5*3=15` | `5 times 3=15` (digit-flanked `*` → multiplication) |
| `5**2` | `5 times 2` (digit-flanked `**` → exponent) |
| `value *= 5` | `value *= 5` (operator stays) |

The digit-flanking rule reads multiplication and exponent notation aloud naturally — without it, "5*3" would be voiced "five star three" or worse. The visible transcript retains the original markdown unchanged; only the TTS path strips. The complete coverage is in the [unit tests in tts_markdown.rs](../../src/crates/primer-speech/src/voice_loop/tts_markdown.rs).

SPEAK pushes the reply one phrase at a time (#325 stage 2), through `tts_markdown::tts_phrase`, applied by `say` to each phrase of a finished reply (split by `raw_phrases`) or of a streamed one. Each phrase is split with the same `PhraseSplitter` the TTS backends use, stripped on its own, and ends in `phrase_split::PHRASE_BREAK` (`"\n\n"`). That suffix is load-bearing: `PhraseSplitter` treats a blank line as a hard boundary, so the backend's own splitter completes every pushed phrase at once, even one with no `. ! ?`. A trailing space would hold an unterminated phrase and glue it to the next one (issue #430: the dialogue manager's truncation-retry notice follows a cut-off partial after a blank line). Because stripping is per phrase, an emphasis pair spanning two sentences is left unmatched and its markers are spoken (owner decision D3).

> **Gotcha:** the shipped backends trim a phrase before synthesis (Piper, Supertonic and macOS through their `PhraseSplitter`, Android explicitly), so no engine sees the `"\n\n"`. A future backend that synthesises `push_text` input verbatim must trim too.

## The dedicated audio-capture thread

The audio capture path runs on its own `std::thread`, **not** a tokio task. It owns the silero VAD instance, the active whisper session (which only buffers until `finalize`), and the mic-side resampler. It emits two kinds of output:

- `VadEvent`s (`SpeechStart`, `SpeechEnd`, `None`) over a `tokio::sync::mpsc` channel that `run_loop` consumes.
- On `SpeechEnd`, the finalised transcript over a separate channel that `run_loop` reads via a [`ChannelStt`](../../src/crates/primer-speech/src/voice_loop/channel_stt.rs) wrapper — a thin adapter that implements `StreamingSpeechToText` against the channel so `run_loop` can treat audio capture as a regular trait object.

This split keeps test/production cleanly separated: mocks bypass `cpal` entirely by injecting events and transcripts directly into those channels. The whole audio stack (cpal, ringbufs, rubato resampler, silero, whisper) is dark to unit tests, which is what makes the [voice_loop state-machine tests](../../src/crates/primer-speech/src/voice_loop/state_machine/) (`mocks.rs`, `stream_tests.rs`) tractable. `ChannelStt` is cpal-free, so the Android builder reuses it unchanged.

There is also an ordering contract worth flagging: the audio thread MUST send the transcript on the transcript channel **before** emitting `VadEvent::SpeechEnd` on the event channel. `run_loop` relies on that ordering to call `finalize` on a session that already has its final segment queued. Reversing the order would race.

## Resampler tail-handling

Sample-rate conversion runs through `rubato`'s `FftFixedIn`. The mic side resamples device-rate → 16 kHz for the VAD and Whisper; the speaker side resamples voice-config rate → device output rate for cpal. Both share the same hazard: `FftFixedIn` buffers FFT state internally, and any input sample that doesn't fall on a chunk boundary is held back inside the resampler until enough trailing samples arrive to complete the next FFT.

That's a problem at end-of-utterance. Without help, the last syllable or word of each phrase — and often the entire last phrase of a multi-phrase response — gets silently discarded because the resampler is still holding its tail.

Two mechanisms together solve this:

1. **A `leftover: Vec<f32>` buffer carried across `on_audio` calls.** Each call prepends the previous call's leftover before processing, so phrase tails are stitched into the next call rather than zero-padded mid-stream.
2. **An end-of-turn flush sentinel.** When `on_audio` is called with an empty `Vec`, it zero-pads any remaining leftover up to the chunk boundary and then drives **four extra silence chunks** (~186 ms of input silence at the relevant rates) through the resampler to drain its FFT-buffered output. Empirically, fewer chunks were not enough — `FftFixedIn` needs a non-trivial silence tail to flush its lookahead.

If you change the resampler config, validate against the multi-phrase end-of-response case specifically. A test that passes a single phrase will not catch a regression here.

## espeak-ng requirement and probe

Piper uses `espeak-ng` to phonemise text before feeding it into the ONNX voice model. The `espeak-rs` crate ships an embedded subset of the espeak-ng data files, but that subset is **incomplete** — it is missing files like `phontab` that most non-English voices need, and even the English voices fail in subtle ways without the full data set.

The fix is to install `espeak-ng` system-wide and point Piper at the system data directory:

```bash
# macOS (Apple Silicon and Intel)
brew install espeak-ng

# Debian / Ubuntu
sudo apt install espeak-ng-data

# Fedora / RHEL
sudo dnf install espeak-ng-data
```

At startup, a `probe_espeak_ng_data` function walks three candidate locations and sets the `PIPER_ESPEAKNG_DATA_DIRECTORY` environment variable to the parent of the first complete `espeak-ng-data` directory it finds. There are two copies: the CLI's in [primer-cli/src/main.rs](../../src/crates/primer-cli/src/main.rs) (runs before the tokio runtime starts; logs to stderr) and the GUI's in [primer-gui/src/lib.rs](../../src/crates/primer-gui/src/lib.rs) (runs before the Tauri builder spawns workers; logs via `tracing`). The GUI's looks first in its own `.app` bundle (`paths::resolve_packaged_espeak_parent`), where `scripts/build-dmg.sh` puts a complete copy so the installed app needs no Homebrew. When refactoring, move the shared implementation into `primer-speech` rather than letting the two diverge further. The system candidate locations:

```
/opt/homebrew/share   # macOS Apple Silicon (brew install espeak-ng)
/usr/local/share      # macOS Intel / generic
/usr/share            # Linux (apt/dnf)
```

It checks for the presence of `espeak-ng-data/phontab` rather than just the directory existence, because `espeak-rs`'s incomplete subset would otherwise satisfy a directory-only probe and leave you with phoneme failures at runtime. If `PIPER_ESPEAKNG_DATA_DIRECTORY` is already set when the probe runs, the probe respects it.

> **Gotcha:** Voice id must be passed explicitly. Pass `--voice <model-id>` matching the file stem of `--voice-onnx` (e.g. `--voice en_GB-alba-medium` for `en_GB-alba-medium.onnx`). Before this fix, `run_loop` hardcoded `VoiceProfile::default()` (`en_US-amy-medium`) as the voice profile passed to Piper's `open_session`, and Piper rejected any non-default voice with a model-id mismatch error. The CLI now also validates that `--voice` matches the `--voice-onnx` filename stem and errors at parse time if not.

> **Gotcha:** Build with rustup, not Homebrew rust. This was already mentioned in [chapter 1](01-getting-started.md), but it bears repeating here because speech is where the bug surfaces hardest. [rust-toolchain.toml](../../src/rust-toolchain.toml) pins Rust 1.100, but that pin is honoured only by rustup's proxy binaries. If a Homebrew-installed `cargo` shadows on `PATH`, Cargo silently uses whatever Homebrew has (older or newer than the pin), and builds and clippy results can differ from CI. Always invoke as `~/.cargo/bin/cargo` for any speech-feature build.

> **Gotcha:** Voice rate is `0.9` (length_scale ≈ 1.111), not 1.0. Each phrase is followed by 200 ms of injected silence before the next chunk is pushed to cpal. Both numbers were tuned against the target audience: too fast and a 7-year-old loses the thread; too breathless and the pacing feels artificial. The rate is set on the [`VoiceProfile`](../../src/crates/primer-core/src/speech.rs) that `build_tts` returns in [voice_loop/selectors.rs](../../src/crates/primer-speech/src/voice_loop/selectors.rs); the pause is `consts::speech::DEFAULT_INTER_PHRASE_SILENCE_MS`, which [speak.rs](../../src/crates/primer-speech/src/voice_loop/state_machine/speak.rs) turns into zero samples at each `PhraseEnd`. Adjust either if needed, but treat it as a UX call, not a code call.

## How the two binaries drive the loop

The loop itself is shared; what each binary does around it is not.

**CLI (`--speech`).** [`speech_loop::run`](../../src/crates/primer-cli/src/speech_loop/mod.rs) calls `run_loop_borrowed_until` with a `DialogueResponder` that owns the CLI's `OperatorNotes`, the same state the text REPL uses. After each reply it prints the served-by `Note:` when a fallback or router secondary served the reply, and the failing-subsystems `Warning:` / `Note:` when that changes (issue #458). The CLI closes the session (`DialogueManager::close_session`) after the voice loop returns, an error included, so a voice session gets its end time and the last exchange's analysis rows like a text one (issue #465). A run that recorded no turn closes nothing, so a failed start saves no empty session. Ctrl+C sends the loop's external stop and then closes the session; a second Ctrl+C during the close exits at once with status 130 (issue #470).

**GUI (Voice mode).** The Tauri commands live in [primer-gui/src/commands/voice/](../../src/crates/primer-gui/src/commands/voice/) (desktop) and [commands/voice_android.rs](../../src/crates/primer-gui/src/commands/voice_android.rs) (Android). Behaviour worth knowing:

- **Voice mode continues the open session** (issue #456). `start_voice_mode` copies the open session before it stops anything (`session::open_session_copy`), rebuilds the session stack, and resumes the copy on the new dialogue manager (`session::continue_open_session`, the picker's resume path). A failed continuation is logged and voice mode starts on a fresh session. Because it goes through `resume_session`, a voice start in a session longer than the context window can wait on one summary call.
- **A failed start keeps the text session** (#366). Assets are resolved and the audio backends built *before* the text session is closed, so a cancelled consent modal, `auto_download_disabled`, a backend init error or a denied microphone leaves the session (and the sticky toggle) alone. Desktop holds the `is_speaking` gate on from the backend build until just before `run_loop`, so speech during the session build is discarded rather than becoming the first voice turn.
- **A stop that times out aborts the loop** (issue #371). `stop_voice_mode` waits up to `VOICE_LOOP_STOP_TIMEOUT` (5 s) and then aborts the task (`join_or_abort`, with an `AbortOnDrop` guard on the inner `run_loop` handle) instead of detaching it, so a wedged loop can neither keep the mic (desktop) nor later stop the next session's recognizer (Android). An abort only lands at an `.await`, so a loop stuck inside a blocking call is cancelled when that call returns. After an explicit End voice mode the frontend returns to the session picker, because the stop drops the active session.
- **Voice bubbles carry session turn indices** (issues #441, #455). The loop numbers its replies from 0 and has no session, so the GUI's `ArcDmResponder` ([voice/responder.rs](../../src/crates/primer-gui/src/voice/responder.rs)) records each exchange's true `session.turns` indices, and `TauriEventObserver` sends them in `primer://voice/response_complete` as `child_turn_index` / `primer_turn_index` (`null` when that turn was not recorded, e.g. after an inference error or a mid-stream cancel) plus `next_turn_index`. `ui/app.js::retagVoiceExchange` applies them; `resyncTurnIndices` reconciles the bubbles against `list_session_turns` when `start_voice_mode` returns and on every `primer://voice/exit` (a quit phrase is shown but is never a turn; a reply recorded just before a TTS error gets its index there). Pinned by `voice_turn_index_contract.rs`.

## GUI voice-mode asset auto-download

The CLI takes explicit asset paths (`--whisper-model`, `--voice-onnx`, `--voice-config`, `--supertonic-dir`, …) and never downloads anything. The GUI, by contrast, can auto-download voice assets on first use, consent-gated. Asset cache lives under `~/.cache/primer/models/` with per-locale sub-dirs `voice/<locale>/` and `whisper/` for Piper/Whisper, and a **locale-independent** root `supertonic/` (`onnx/` + `voice_styles/`) for Supertonic — Supertonic is one multilingual model serving every locale, so it does not use the per-locale layout.

First-run is consent-gated via the `download_voice_assets` Tauri command + a consent modal driven by [ui/voice.js](../../src/crates/primer-gui/ui/voice.js). The IPC takes only `kinds: Vec<String>` (e.g. `"piper_onnx"`, `"whisper_model"`, the seven `supertonic_*` kinds) — never paths or URLs; the server re-resolves the destination + canonical URL itself, keeping the trust boundary tight (a compromised webview cannot direct the host to write outside the cache or fetch from a non-canonical URL). Downloads are hardened for timeout (default 30 min), resume (`<dest>.partial` + `Range` requests), and oversize (capped at 150 % of the declared size). The Supertonic bundle is modelled as **7 single-file `kind`s** so the existing single-file resume/oversize infra is reused unchanged for its two large files.

> **Gotcha:** `SpeechSettings.disable_auto_download` in `gui-config.json` is now actually enforced for every backend (it was a stored-but-ignored no-op before Supertonic Stage D). When set, a missing asset routes to an informational "add paths in Settings → Speech" banner (`StartVoiceModeError::AutoDownloadDisabled`) with no Download button, honouring [[project_strict_offline_first]].

---

### Recipe — Add a speech backend

Worked example: a hypothetical streaming STT backend that wraps a different upstream model (say, a `Vosk`-based one). Seven steps.

**1. Pick the trait.** The five traits map cleanly to the three logical roles:

| Role | Trait | Audio direction |
|---|---|---|
| VAD | [`VoiceActivityDetector`](../../src/crates/primer-core/src/speech.rs) | frames in, events out |
| STT | [`SpeechToText`](../../src/crates/primer-core/src/speech.rs) (one-shot) or [`StreamingSpeechToText`](../../src/crates/primer-core/src/speech.rs) (live) | audio in, text out |
| TTS | [`TextToSpeech`](../../src/crates/primer-core/src/speech.rs) (one-shot) or [`StreamingTextToSpeech`](../../src/crates/primer-core/src/speech.rs) (live) | text in, audio out |

For a live STT backend, implement `StreamingSpeechToText` plus a [`TranscriptionSession`](../../src/crates/primer-core/src/speech.rs). For batch use, the one-shot trait alone is fine.

**2. Implement it.** `Named::name()` is written once via super-trait inheritance:

```rust
// src/crates/primer-speech/src/vosk.rs (sketch)
use primer_core::speech::{
    Named, StreamingSpeechToText, TranscriptionSession, TranscriptSegment,
};
use primer_core::error::Result;

pub struct VoskStt { /* model handle */ }

impl Named for VoskStt {
    fn name(&self) -> &str { "vosk" }
}

impl StreamingSpeechToText for VoskStt {
    fn sample_rate(&self) -> u32 { 16_000 }

    fn open_session(&self) -> Result<Box<dyn TranscriptionSession>> {
        // ... allocate a per-utterance recogniser
        todo!()
    }
}
```

Note that `StreamingSpeechToText` is `Send + Sync` — the backend is shared across sessions. Per-utterance state lives inside the `TranscriptionSession` (which is `Send` but not `Sync`). Don't move per-utterance buffers into the backend struct.

**3. Gate behind a cargo feature.** In [primer-speech/Cargo.toml](../../src/crates/primer-speech/Cargo.toml), add the dep as `optional = true` and a feature that enables it. Naming convention: lowercase backend name, matching the existing pattern (`silero`, `whisper`, `piper`, `cpal`):

```toml
# src/crates/primer-speech/Cargo.toml
[dependencies]
vosk = { version = "0.x", optional = true }

[features]
vosk = ["dep:vosk"]
```

If your backend needs `ort`, list `ort` features explicitly with `default-features = false`, mirroring the pattern in the existing `[dependencies]` block — without `download-binaries` and `copy-dylibs` ONNX Runtime cannot be found at link time, and the failure mode at build time is misleading.

**4. Vendor or patch incompatible deps.** If your upstream uses a different `ort` revision (or any other workspace-wide pinned dep), drop a vendored copy under [src/vendor/<crate>/](../../src/vendor/) and add the patch to [src/Cargo.toml](../../src/Cargo.toml):

```toml
# src/Cargo.toml
[patch.crates-io]
my-upstream-crate = { path = "vendor/my-upstream-crate" }
```

Keep the vendored copy minimal — preserve upstream `LICENSE`, `README.md`, and original `Cargo.toml.orig` (rename the original `Cargo.toml` to `Cargo.toml.orig` before editing). The patch should be the smallest possible change to make the API compatible. Note in this chapter and in the vendored crate's `BUILDING.md` what the patch does and when it can be dropped — see [vendor/piper-rs/BUILDING.md](../../src/vendor/piper-rs/BUILDING.md) for the precedent.

**5. Wire into the voice-loop selectors.** The voice loop selects backends by trait object via the two shared helpers in [voice_loop/selectors.rs](../../src/crates/primer-speech/src/voice_loop/selectors.rs): `build_tts(TtsBackend, …)` for synthesisers and `build_voice_backends(SttBackend, …)` for STT skeletons. Add a feature-gated arm to the relevant enum and helper, returning a `PrimerError::Speech` "rebuild with `--features X`" hint on the uncompiled-feature path (mirror the existing arms). Then thread the new choice through the CLI flag (`--tts` / the STT selection) and the GUI's mirror `config::TtsBackend` / `config::SttBackend` enums. Keep the construction error path graceful — a missing model file should produce a clear error message naming the flag and the file, not a panic.

**6. Add a smoke example.** Following the precedent of [tts_hello.rs](../../src/crates/primer-speech/examples/tts_hello.rs), add an example at `src/crates/primer-speech/examples/<name>.rs` that exercises the backend without the full REPL — for an STT backend, that means reading a fixed WAV file and printing the transcript. Mark it `required-features` in [Cargo.toml](../../src/crates/primer-speech/Cargo.toml) so it only builds when the relevant feature is on:

```toml
# src/crates/primer-speech/Cargo.toml
[[example]]
name = "vosk_hello"
required-features = ["vosk"]
```

The smoke example is what lets a contributor (and a future you, after a vendor-patch dependency bump) validate the backend in isolation in seconds.

**7. Add system-dep installation notes** to [chapter 8](08-testing-and-debugging.md) if your backend needs a system package. Piper's espeak-ng dependency lives there for exactly this reason; whisper.cpp's cmake/C++-toolchain requirement also belongs in chapter 8. If your backend is pure-Rust with no system deps, no chapter-8 entry is needed.

When you're done: build with `--features primer-speech/<your-feature>`, run the smoke example, and verify it produces sensible output. Then build with `--features primer-cli/speech` — confirming that your new backend doesn't break the existing voice loop is the load-bearing integration test.
