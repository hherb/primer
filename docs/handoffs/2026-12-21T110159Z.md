# Primer — Next Session Brief

**Audience:** future Claude Code session continuing work on this repo.
**Last updated:** 2026-12-21 (UTC): one code PR, #325 stage 4 (a Stop silences voice-mode speech at once).

**Open at close:** this session's PR (`feat/voice-stop-clears-speaker`), code + this brief in one PR. Nothing stacked under it; it merges straight onto `main`. No new issue.

**Since the last brief:**
- **#496 is merged** (the lifecycle saves count in the save-failure streaks).
- **No host-completable issue is open** (#260, #192, #170 need the owner or a device). The owner picked #325 stage 4 from the optional list (old item 7).
- **Upstream re-check:** `whisper-cpp-plus-sys` is still 0.1.5 with bindgen `^0.69`, so the vendor patch stays. No open Dependabot alert.

## What we shipped this session

> SHAs are branch-tip commits as pushed; squash-merge gives new ones on `main`.

### `ce055a3`: a Stop silences voice-mode speech at once (#325 stage 4)
- **The problem:** synthesis runs ahead of playback, so up to 5 s of audio sits in the speaker buffer. A Stop (the GUI's Stop button or Esc, End voice mode, the CLI's Ctrl+C) kept further sentences from being synthesised but let the buffer play out.
- **Two more gaps, found while writing the tests:**
  - A Stop pressed after the last sentence was queued (during the drain wait) was dropped as stale. This is the common case: the whole reply is usually synthesised before it has been heard.
  - A reply that was complete before the 1.2 s hold (the whole-reply `speak` path) ignored the Stop button and the external stop altogether.
- **The fix** (`primer-speech`):
  - `LoopBackends.clear_speaker: Option<ClearSpeaker>` (`state_machine/types.rs`). `single_locale` sets `None`, so no call site changed.
  - `speak.rs::end_of_turn` now takes the SPEAK result and the two press receivers. It calls the hook after the flush sentinel when a press cut the reply short, `select!`s on the presses during the drain wait (clearing on the first), and returns the late press as the outcome.
  - `speak` goes through `say` like `speak_streaming` and returns a `SpeakOutcome`; `inner.rs` handles `Stopped` and `Cancelled` as for a streamed reply. `tts_markdown::tts_phrases` is no longer production code (its tests keep a local helper).
  - `cpal_io.rs`: `SpeakerSink::discard_flag()` and `discard_if_requested`, called at the top of the three output callbacks. Only the consumer side of the ring buffer can drop samples, so the hook just sets a flag.
  - `backends_common::make_clear_speaker`; the three cpal builders set the hook. Android has none (the OS plays the audio).
- **Tests:**
  - `state_machine/stream_tests.rs` +5, each run over a streamed and a whole reply: a cancel and an external stop between phrases (`flush`, `clear`, `drain` in that order; no further push), the same two during the drain (`flush`, `drain`, `clear`), and a finished reply (never cleared).
  - `cpal_io/tests.rs` +1: `discard_if_requested_empties_the_buffer_once`.
  - The whole-reply and the drain-wait tests failed before their fixes.
- **Docs:** CLAUDE.md (the voice-loop and markdown bullets), `docs/devel/07-speech-and-voice-loop.md`, README (the voice-mode bullet), ROADMAP (the #325 line), the design note `docs/superpowers/specs/2026-11-25-stream-llm-into-tts-design.md`.

### Checks run
- `cargo test --workspace`: 1640 passed, 0 failed (the new tests are behind `voice-loop` / `cpal`, so this count does not move).
- `primer-speech` tests on five feature arms: `voice-loop` 162, `…,macos-native` 185, `…,macos-native-26` 212, `android-native,voice-loop` 198, the full Whisper + Piper + Supertonic arm 171. Clippy `-D warnings` on the same five.
- `primer-cli --features speech` tests (40), `primer-gui --features speech --lib voice` (79); clippy on `primer-cli` (`speech`; `speech,macos-native`) and `primer-gui` (`speech`; `android-native`).
- Workspace clippy, rustdoc `-D warnings` (workspace + six speech arms), fmt.
- **Not run:** a real microphone or speaker. Nobody has heard this.

### Per-session sweep
- **Inline-test detector:** clean.
- **Oversized production files:** unchanged: `primer-speech/src/macos/stt.rs` 508, `primer-inference/src/cloud.rs` 503. `cpal_io.rs` is now 494; split it before the next edit that grows it.

## What's next (concrete acceptance criteria)

### 0. Merge this session's PR (`feat/voice-stop-clears-speaker`)
- **Acceptance:** every check passes; `cargo test (default features)` is the required one.

### 1. Sweep + inline-test detector: re-run EVERY session
Commands are in the resume block.

### 2. See #451, #452 and #443 in a real webview (owner)
- **#452 banner:** `cargo run -p primer-gui`, then Settings → Classifier subsystem: untick "match main", backend Ollama, any model; Settings → Inference backend: choose Ollama, set its server URL to `http://127.0.0.1:1`, then switch the backend back to stub (the URL field is hidden for stub, but its value is still saved). Send five messages. A banner naming the engagement classifier should appear after the fourth reply.
- **#451 indices** (`--features speech`): have three voice exchanges, then click each turn in the sidebar's Session list. Each click should scroll to its own bubble. Say "bye", type a text message, and click its turn: it should scroll to that message. Also type two text messages first and then turn voice mode on: since #477 the sidebar list keeps the two text turns (voice mode continues the session, #456), they still scroll to their bubbles, and after one voice exchange its two turns are listed after them and scroll to the new bubbles.
- **#443 pill, text mode:** Settings → Inference backend: Ollama with server URL `http://127.0.0.1:1`, Fallback backend `stub`. Each reply bubble should carry a small `via …` pill. In voice mode, the bubble should also stop looking "in progress" when the reply ends.
- **#464:** there is no easy trigger for a TTS error after a complete reply (see item 3, #432). If one ever happens, the reply's entry in the sidebar's Session list should scroll to its bubble.
- **#468 banner:** mock coverage only. A possible trigger, not tried: start a session with a real model, make the session database's folder read-only (`chmod a-w ~/.primer`), and send three messages about a topic. A banner starting "The session database refused" should appear. Since #473 (#472) it appears with the stub backend too, within three messages (#474 counts the turn saves, each kind of save in its own streak). Restore with `chmod u+w ~/.primer`.
- **CLI:** `cargo run --bin primer -- --backend stub --classifier-backend ollama --classifier-model x --ollama-url http://127.0.0.1:1 --embedder-backend none --no-persist` prints one `Warning:` after the fourth reply.

### 2a. Say something long in voice mode (owner, #485)
- `cargo run -p primer-gui --features speech` → Voice mode → speak for about 10 s without a pause. The transcript bubble should hold the whole sentence, from its first word. Repeat with a German learner.
- macOS-native build (`--features primer-cli/speech,primer-cli/macos-native`): the transcript must not repeat its own beginning.

### 2b. Check that quiet or unclear speech still gets an answer (owner, #488)
- `cargo run -p primer-gui --features speech` → Voice mode. Speak normally, then quietly, then from across the room, in English and in German.
- **Expected:** every sentence gets a transcript bubble. A sentence that gets none was dropped by the new floor (or by the VAD).
- To see which: `RUST_LOG=primer::speech=debug` logs "whisper: dropped a low-confidence decode" for the floor.
- If real speech is dropped, raise the tolerance by lowering `WHISPER_MIN_MEAN_TOKEN_LOGPROB` (for example to -1.5; the invented sentences scored -2.35 and -2.41).
- **Real children's recordings** are the proper test (the second half of #486's acceptance). None exist in the repo.

### 3. Hear #427 (+ #431, #432) on real hardware (owner)
- **Desktop:** `cargo run -p primer-gui --features speech` → Voice mode → ask a two-sentence question. The first sentence should start ~1.2 s after you stop, while the bubble is still filling. Press Stop mid-reply: speech stops at once (see "Stop silences at once" below), and the next question still gets an answer (#423).
- **Also check:** "bye" ends voice mode with no reply. macOS-native CLI: still faster to first audio.
- **#431:** a reply with a blank line between paragraphs should pause there instead of running on.
- **#432:** mock coverage only (`tts_error_in_a_whole_reply_speak_reports_the_exit`). There is no easy on-device trigger: Piper loads the voice into memory at start, so changing the path or deleting the file mid-session never fails a running loop. If a real TTS error ever happens, the UI should leave voice mode with "Voice mode ended (error)".
- **Stop silences at once (this session):** ask for a long answer ("tell me everything about the moon") and press Stop (or Esc) while it speaks. The voice should end within about a tenth of a second, at most after the sentence being synthesised, and the widget should go back to listening. Press Stop again after the last sentence has appeared in the bubble but while it is still being spoken: the same. Then ask a new question: it must be answered, and its first words must not be cut off or preceded by a scrap of the old reply.
- **The same for "End voice mode"** and, in the CLI (`--speech`), for Ctrl+C: silence at once.
- **Tune `MIN_THINK_HOLD`** (1.2 s) and `STREAM_TAIL_FLUSH_IDLE` (300 ms) if needed.
- **Android (#260 checklist):** per-phrase speak + session-held `speaking` flag.

### 4. Host-completable issues (TDD each)
- **None open.** The open issues (#260, #192, #170) need the owner or a device.
- Optional candidates:
  - **#475 follow-up:** the `--speech` stop is seen only at the voice loop's `select!` points; on the macOS-native build (current-thread runtime) a Ctrl+C during synchronous TTS synthesis takes effect when that phrase ends. Fine unless someone notices.
  - **#476 follow-up:** expose `call_timeout` (CLI flag + GUI setting) only if a slow local model needs more than 60 s.
  - **#481 follow-up:** upgrade the installed Tauri CLI to 2.13 (`cargo install tauri-cli --version 2.13.1 --locked`, owner's machine) and update the two docs that name 2.11.1 (`docs/devel/android-build-quickstart.md`, `docs/devel/android-test-apk-build.md`). Not needed: CLI 2.11.1 builds the APK against the 2.13.1 crate.
- **Done this session:** #325 stage 4 (old item 7).
- **Done by #496:** the #474 follow-up (lifecycle saves counted).
- **Done by #494:** the #480 follow-up (summary refresh last).
- **Done by #490:** the `llama-cpp-2` bump.
- **Done by #492:** the Gemma check. Gemma 4 loads and now answers (Jinja fallback); Ollama's gemma3 blobs still fail to load (recorded in ROADMAP #201).
- **Optional, Jinja-fallback follow-ups:**
  - Templates that call `strftime_now` (Llama 3.1+ date line) would fail to render under minijinja. Not reached today: llama.cpp's built-in engine handles Llama 3. Add the function if a model that needs it falls through.
  - Run `llamacpp_smoke` on an upstream (non-Ollama) Gemma 3 GGUF to see whether the gemma3 load failure is Ollama's conversion only. Needs a download (owner).

### 5. See the changes of #474–#481 in the real app (owner)
- **#481, Android:** build the APK (command in the resume block), `adb install -r` it on the RedMagic, start a session and send one message. Then the `--features qnn` build: the first NPU token must still arrive (the DSP needs `extractNativeLibs`, which is still `true` in the built manifest). Then voice mode (`--features android-native`).
- **#481, desktop:** `cargo run -p primer-gui`, start a session, send a message, open Settings. Nothing should look or behave differently under Tauri 2.13.
- **#480:** hard to trigger by hand. The window is the summary call, every 20 turns. If a Ctrl+C or a Stop ever lands there, the session's last exchange should still have its row in `turn_classifications`.
- **#477:** start a text session, send two messages, turn voice mode on, ask "what did I just ask you?". The Primer should know. The session picker should then list one session, not two. Also resume a session with the sticky voice toggle on: the voice reply should use the resumed turns.
- **#475:** `cargo run --bin primer -- --backend stub --embedder-backend none`, one exchange, Ctrl+C: the process ends, and the session in `~/.primer/<name>.db` has `ended_at` set. A second Ctrl+C while it closes exits at once. With `--speech` (microphone): Ctrl+C ends the voice loop and closes the session.
- **#474:** the #468 banner check in item 2 now also fires with the stub backend.

### 6. Optional follow-ups to #443 (owner call)
- **Pills are not persisted:** a resumed session shows no pills on old replies. Persisting needs a per-turn column (a lookup table, per the schema rule).
- **`cloud-preferred` mode** puts a pill on every reply. If that is noise, mark only replies the *non-preferred* leg served.

### 7. Optional follow-ups to #325 stage 4 (owner call after item 3)
- **A Stop during a blocking push.** `push_text` blocks while the speaker buffer is full (a reply longer than about 5 s of audio), so a press is seen only when the sentence being pushed fits. To end that wait too, let `push_all_with_bail` return early on the discard request.
  - **Acceptance:** a `cpal_io` test where a full buffer plus a discard request makes the push return without writing the rest.
- **Android.** `TextToSpeech` plays the audio itself, so a Stop still lets the current sentence finish. The Kotlin bridge would need a `stop()` call wired as `clear_speaker`. Device-gated (#260).

### 8. Manual first-run GUI check for PR #396 (owner)
`mv ~/.primer/kb ~/.primer/kb.bak`, launch the GUI, Start new → Save & start; the button should count "… 0 / 91" upward.

### 9. Production-code splits (owner-approved lane, all feature-gated, so dual-verify)
- `stt.rs` (508) and `cloud.rs` (503) are marginal; split only if an edit grows them.
- **Optional follow-up to #436:** `setup/inference.rs`, `setup/session.rs` and `setup/embedder.rs` still call `std::process::exit` on user errors. Returning `anyhow` errors would make them testable, but it changes the exit codes (2 for router errors).
- **Recipe that worked for #409 / #416 / #425 / #436:**
  1. In Python, slice the file at unique, asserted anchors.
  2. Assert that the pieces rebuild the whole file.
  3. `cargo clippy` lists the stale imports.
  4. Compare the code lines with a normalised diff (a multiset of stripped lines).
  5. Compare test counts with `--list | grep -c ': test$'` before and after.
  - Save the script to the scratchpad and chain follow-up edits with `&&`: a failed assert must stop them.
  - For a big `async fn` body, wrap each moved block in a `fn` that takes `&Cli` and returns a struct whose fields have the *same names* as the old locals. The caller then destructures it, and the rest of the body is unchanged.

### Carried / owner-or-hardware-gated
- **#260:** Android-voice on-device acceptance. Also check that a denied mic keeps the text session (#369), that a stop which times out (#421) leaves the next session's recognizer alive, the #426/#427 per-phrase speak, and the #451 bubble indices.
- **#192:** macOS-native STT + injected TTS smoke.
- **#170 Stages B, E and F:** the OpenRAIL-M disclosure ships before any default flip.
- **Other:** QNN token stability, NPU tuning, latency-routing calibration.

## Open decisions / risks

### Owner decisions needed
- **None blocking.** Still to confirm from #488: the floor of -1.0, and dropping unclear speech instead of decoding it again.

### This session (#325 stage 4: a Stop silences the speaker)
- **Nobody has heard it.** The tests are mock-driven: they prove the order of the calls, and that the cpal callback's helper empties the buffer. The real callback path (flag set, buffer emptied at the next run, drain returning early) has not run with a sound device.
- **A Stop during SPEAK now acts on that reply.** Before, a press during the drain wait or during a whole-reply SPEAK stayed queued and was dropped as stale before the next question. A child (or parent) who presses Stop late now cuts the last words off. That is the point of the button, but it is new behaviour.
- **A cut-off reply is still recorded in full** when it was already generated: only the audio is cut. The session and the bubble keep the whole text. (A reply cut while it was still generating is dropped, as before, D4.)
- **A Stop while the buffer is full waits for the current sentence** (item 7).
- **Android still finishes the current sentence** (item 7).
- **After a TTS error the queued audio still plays out.** Only a press clears.
- **The clear is a request.** The cpal callback honours it at its next run (about 10 ms). If the output stream has died, the flag stays set; nothing reads it then.
- **The flush sentinel runs before the clear.** If the buffer is full at that moment, the flush waits for room (about a quarter of a second of playback) before the clear lands.
- **A second press of a double-click stays queued** and is dropped as stale before the next question (#423), as before.
- **`speak` now returns `SpeakOutcome` and takes the two press receivers.** It is `pub(super)`, so nothing outside the state machine sees the change.
- **`LoopBackends` has a new public field.** A struct literal outside this repo would need `clear_speaker: None`; in the repo only two tests build one by hand.

### From #496 (merged; lifecycle saves counted)
- **A failed close can now raise the notice after the session ended.** The CLI prints it as a `Warning:` after its last line; the GUI shows the banner on its post-close sidebar refresh. Intended: the close is the save that sets `ended_at`.
- **The three analysis saves still share one streak** (unchanged): one of them failing alone can be hidden by the others.

### From #494 (merged; summary refresh last)
- **On a serialised backend** (single-instance Ollama, `OLLAMA_NUM_PARALLEL=1`) the summary call now queues behind the turn's classifier and extractor calls, so on a summary turn (every 20 turns) `respond_to_streaming` returns later than before: the GUI's `turn_complete` and the voice loop's end of turn (its stream closes only after the post-reply work) wait for them. The next reply no longer waits for them, so the total is about the same; on a parallel backend (cloud) it is shorter.
- **A summary turn now saves the session twice** (the second only when the summary changed). Both saves count in `session_save_streak`, so an unwritable store reaches the notice threshold one save sooner on such a turn.
- **A turn dropped in the summary call keeps the old summary** in memory and on disk; the next turn's `refresh_summary_if_due` runs it again.

### From #492 (merged; Jinja fallback)
- **A template llama.cpp knows still goes through llama.cpp.** Only a failed built-in render falls through to minijinja. A model whose template llama.cpp *mis*-detects (a substring match on the wrong format) would still be rendered wrongly; that was so before too.
- **The fallback is logged at `debug` only** (`llama.cpp chat template failed, using Jinja`), once per turn. A template that does not compile is logged at `warn`, once at load.
- **The Jinja render's `bos_token` is the literal BOS text** (e.g. `<bos>`), so a template that starts with it tokenizes to one BOS and the #201 guard skips the prepend: confirmed on Gemma 4. A template that writes `{{ bos_token }}` mid-prompt (none known) would get an extra BOS token there.
- **minijinja 2.20 → 2.24 also reaches QNN.** Its template tests pass; no device run.
- **pycompat widens what QNN's `primer-meta.json` templates may use;** a template that failed before may now render. Nothing that rendered before renders differently (the context only gained `bos_token` / `eos_token`, empty for QNN).
- **Only Gemma 4 e4b was run** through the fallback. The bigger Gemma 4 sizes in the Ollama store (12b, 26b, 31b) were not.

### From #490 (merged)
- **The stop now also fires on end-of-turn tokens** (`is_eog`). For a model whose EOS is not its end-of-turn token, replies used to run on until `max_tokens` or a stop sequence; now they end at the turn. This is the intended behaviour, but it changes the output of any such model. Granite and Shieldstral end their replies correctly.
- **A failed `LlamaBackend::init()` is now cached for the process.** Before, the next call would try again. The only error `init` returns is "already initialised", which nothing else in the process triggers.
- **The UTF-8 decode is checked only by reading and by the English replies above.** No test feeds a multi-byte character split across tokens. The decoder call is the one the llama-cpp-2 docs show.
- **Gemma, Qwen3 and Llama 3.2 were not re-run** on the new release (the 2026-06-24 BOS confirmation used them).

### From #488 (merged)
- **Nobody has spoken into a microphone.** The evidence is synthetic speech (`say`) and generated noise through the real models.
- **No child's voice was tested.** Children's speech is less clear than a synthetic adult voice and may score lower. Item 2b is the check.
- **Unclear speech below the floor gets no reply.** The voice loop goes back to listening, as after any empty transcript. Before, such speech was decoded again at random, which could also return something the child did not say.
- **A decode that loops is no longer retried.** Whisper can repeat one phrase many times on long audio; the retry was its remedy. Such a loop scores high and is kept. Not seen in this session's speech clips.
- **The floor is one mean over the whole utterance.** A long utterance with real speech and an invented tail is kept whole.
- **The short silence phrases still pass the floor** (-0.61 to -0.96), so the phrase list and its trade-off (a lone "thank you" is dropped) stay.
- **The one-shot `WhisperStt::transcribe` is unchanged.** It still uses the retry; the voice loops do not call it.
- **The German speech run is incomplete:** 9 of 12 clips. The three missing are the third sentence at 2 % volume and under added noise.
- **The noise clips are generated** (silence, white noise, a 50 Hz hum, a low-passed "breath"). Real room noise may decode differently.
- **Latency was not measured.** With the retry off, a failed decode costs one pass instead of up to six, so noise should be handled faster, not slower.

### From #484 / #485 (merged)
- **#485: nobody has spoken into a microphone.** The evidence is synthetic speech through the real VAD and models.
- **#485: the macOS-native repeat was found by reading, not reproduced.** A test binary cannot get the speech-recognition permission.
- **#485: a very long utterance waits longer for its answer** (about 2 s for 31 s of speech on this Mac; a CPU-only Linux box will be slower). In exchange nothing is decoded while the child speaks.
- **#485: the utterance buffer has no cap** (64 kB per second; `shortcut:` comment on `WhisperSession.audio`).
- **#485: a session dropped without `finalize` no longer logs a warning**; the only cost is one cold start.
- **#484: a German child who says only "Das war's." gets no reply.**

### From #480–#482 (merged)
- **#480: the analysis of a dropped turn is late, not lost.** It runs at the next turn, a resume or the close. A process killed outright after the drop (no close) still loses it, as it loses the reply.
- **#480: the turn after a dropped one can start later.** Its start-of-turn wait now covers tasks that were only just spawned: up to 3 s for the classifier and 10 s for the extractor + comprehension with the default timeouts.
- **#480: the dropped summary call is not repeated at the close.** The next turn refreshes it (it is still due); a resume refreshes it when stale.
- **#480: nobody has dropped a turn during a real summary call.** The tests use a backend whose `summarize` hangs.
- **#481: the APK has not been installed or run.** The NPU path, voice mode and the webview are untested under AGP 9 and Tauri 2.13.
- **#481: nobody has looked at the desktop app's window** under Tauri 2.13 (two minor versions of the framework, wry 0.55 → 0.58). The built binary was started once: it stayed up for 10 s, printed nothing and logged no warning, and was then stopped. That run created `~/.primer/logs/gui.log` (empty), as any launch does. Its tests pass.
- **#481: Linux is verified by CI only** (all checks pass, CodeQL on `main` included).
- **#482: the CI failure was not reproduced,** so the fix rests on reading the code: the missing flush and the test server's early close are both real, and either can produce an empty partial.
- **#482: an error exit now waits for one flush** of the partial file. On a failing disk that adds one more I/O error to the log; the error returned is still the stream's.
- **#481: `android.builtInKotlin=false` and `android.newDsl=false` are stopgaps** from Tauri's template. Gradle prints deprecation warnings for the old DSL on every build. Both go with Tauri 3.
- **#481: the Tauri CLI on this machine is still 2.11.1.** It builds against the 2.13.1 crate. A CLI upgrade would regenerate nothing by itself, but `tauri android init` from a 2.13 CLI writes a different template (`compileSdk = 37`, a release `optimization` block).
- **#481: Gradle 9.9.2 and Kotlin plugin 2.2.10 are not the newest** (9.9.3 and 2.5.0 exist). They are the versions Tauri tests with.
- **#481: a bare `./gradlew` run after a Tauri bump fails** on the stale, untracked files under `app/src/main/java/org/theprimer/gui/generated/` until `cargo-tauri android build` has regenerated them.
- **A slip this session, recovered:** a `git stash` was appended by mistake to a command that only inspected the APK, while the workspace gate was running in the background. `git stash pop` restored the changes within a minute. The gate's log shows it never compiled Tauri 2.11 (`grep -c 'Compiling tauri v2.11'` = 0), so its results are for the new lock file.

### From #473–#477 (merged)
- **#473:** a concept-less exchange now makes one counted analysis save (the classification) instead of two.
- **#474: one streak per kind of save** (session, learner, analysis). The three analysis saves still share one, so one of them failing alone for its own table can be masked by the others' successes (the `shortcut:` comment on `analysis_save_streak`).
- **#474: the notice shows after the third reply** with an unwritable store, as for a failing subsystem; sooner only when an exchange makes several analysis saves.
- **#474: `Subsystem::AnalysisStorage` is renamed `SessionStorage`.** An exhaustive `match` outside this repo would need the new name; inside, only `subsystem_failure_notice` matches on it.
- **#475: Ctrl+C now ends the CLI cleanly rather than killing it.** A piped run waits for the close (up to ~10 s); a second Ctrl+C exits with 130. If the handler cannot be installed, Ctrl+C keeps killing the process.
- **#475: a reply interrupted while it streams is dropped** like a mid-stream error: the child's turn is saved, the Primer's is not. One interrupted after the stream ended (during the summary refresh or the save) keeps the reply; its analysis rows come at the close or the next turn since #480 (#479).
- **#475: a single Ctrl+C that closes cleanly exits 0.** Scripts cannot tell it from a quit word.
- **#475: the stdin reader thread reads one line ahead.** It is detached and dies with the process.
- **#475: nobody has pressed Ctrl+C in `--speech` with a microphone.**
- **#476: a local model slower than 60 s per extractor/comprehension call** is now counted as failing, and its result is lost. A reply can still start up to 10 s late while such a call hangs; the cap only ends the leak and makes it visible.
- **#477: the rebuilt stack still has fresh subsystem counters** and re-reads the learner model; only the session (turns, summary, LTM) is carried over.
- **#477: a voice start under a locale different from the resumed session's** still fails at the build (the locale guard), as before.
- **#477: nobody has turned voice mode on after text turns in the real app.**

### From #467 / #468 (merged)
- **#467: a piped run without `quit` now exits later.** The close waits for the pending analysis calls, up to 10 s with the default timeouts.
- **#467: Ctrl+C is not covered** (#470). The CLI has no signal handler, so Ctrl+C kills the process without a close in both modes. *Superseded by #475: Ctrl+C now closes the session in both modes.*
- **#467: nobody has run `--speech` with a microphone.** The voice path's new code is the close after the loop returns.
- **#467: a stdin read error now closes the session** before the error is returned.
- **#467: at end of input the REPL prints no farewell line.** Only a quit word prints it.
- **#467: `speech_loop::run` is now `pub(crate)`** and takes a third argument.
- **#468: one streak for all three kinds of save.** A save that fails for one table only is masked by the others' successes (there is a `shortcut:` comment on the field). *Superseded by #474: one streak per kind of save (session, learner, analysis).*
- **#468: the notice can show after the second reply.** An exchange with concepts makes two or three analysis saves, so an unwritable store reaches the threshold faster than a failing subsystem does. The count is read straight after a reply, when that turn's saves are normally still to come.
- **#468: the notice names only the analysis records.** The conversation and the learner model are not being saved either when the database is unwritable (#469). *Superseded by #474: the notice now names `SessionStorage` and covers all three.*
- **#468: no concepts, no notice** (#472). An exchange without concepts counts as one refused save and one good one, so the streak never reaches 3. That covers the stub backend, a failing extractor and plain small talk.
- **#468: the streak lives in the `DialogueManager`,** so it restarts with every session build, resume included.
- **#468: `Subsystem` has a fourth variant.** An exhaustive `match` on it outside this repo stops compiling; in the repo only `subsystem_failure_notice` matches on it.
- **#468: nobody has seen the banner in the desktop app** with a database that refuses writes.

### From #461–#464 (merged)
- **#461: a `primer-cli` build with `macos-native` or `macos-native-26` but without `speech`** now leaves `primer-speech` out entirely. Before, it compiled the crate with that feature and used nothing from it.
- **#462: a comprehension reply whose only entries are invented concepts now counts as a failure.** Three in a row raise the notice. A model that assesses a concept the child did not engage with by naming something else would trip this; the prompt tells it to leave such concepts out.
- **#462: `"child_concepts": null` is read as "key absent".** With both keys `null` the reply is a failure.
- **#462: a lower-case or padded depth name is now kept** (`" comprehension "`). Rows that were silently dropped before will now land in `turn_comprehensions` and can promote depths.
- **#462: the `debug` lines for dropped assessments** name the concept the model returned. That is child-conversation content in the log at `debug` level, like other `debug` lines.
- **#463: nobody has run `--speech` with a microphone.** The voice path differs from the tested one only by the `eprintln!` loop in `DialogueResponder::respond`.
- **#463: the lines print on stderr while the reply is being spoken or just after,** between the transcript lines on stdout. In a terminal they interleave.
- **#463: a streak completed by the very last voice exchange was not printed.** #467 fixes it.
- **#464: nobody has watched it in a webview.** The logic ran under node with a fake DOM.
- **#464: the rule assumes the session's last turn belongs to the row that was streaming at exit.** That holds because the dialogue manager records the child turn before the reply, so an unrecorded reply always leaves a child turn last.

### From #450–#452 (merged)
- **#450: the setting applies to every build run from `src/`,** on every platform, CI included. llama.cpp is now always built without TLS support in its (unused) HTTP client.
- **#450: no GGUF was loaded.** The lint arm compiles and links the library; nothing ran it.
- **#450: the `llama-cpp-2` bump followed in #490.**
- **#451: the `primer://voice/response_complete` payload changed shape.** The two index fields are nullable and `next_turn_index` is new. `app.js` is the only reader.
- **#451: nobody has watched it in a webview or on a device.** The logic ran under node with a fake DOM; the Rust side is tested.
- **#451: after a TTS error, a reply that was already recorded kept no index.** Fixed by #464.
- **#451: voice mode starts a new session** (#456, pre-existing). The old session's bubbles stay on screen without indices, and the Primer has none of that conversation in context.
- **#451: the resync asks the backend for the turn list on every voice exit,** also when "End voice mode" has just dropped the session. It then gets no session, clears every index, and the picker reset follows.
- **#451: `ReportOnDrop` holds the dialogue-manager lock for the exchange** (as before) and writes the slot in `drop`. The voice loop reports `response_complete` only after the `respond` future has ended or been dropped, so the observer never reads a value from the exchange before.
- **#451: the slot is shared by one responder and one observer per voice loop.** A `response_complete` without a preceding `respond` call would resend the previous exchange's indices; the state machine never does that.
- **#452: the count is read live,** straight after each reply, when that turn's calls are normally still running. So the notice normally shows after the fourth reply; a call that fails within milliseconds can show it after the third.
- **#452: unparseable output and a call cut off at its timeout count as failures,** so a small model that never produces valid JSON, or one slower than `--classifier-timeout-ms`, raises the notice too. That is intended: it produced nothing usable. The text names those causes.
- **#452: a slow classifier that used to be silently dropped every turn now shows the notice.** That is new, visible behaviour on a slow device. Raising `--classifier-timeout-ms` clears it.
- **#452: the notice text is English-only and operator-facing,** like the other notices. For a single subsystem it still says "each one's server".
- **#452: an extractor or comprehension call that never returns is not counted** (#457 item 1). Wrong-shape JSON is counted since #462, and #468 counts a refused analysis save (but see #472).
- **#452: the count restarts with every session build** (start, resume, settings restart, voice-mode start).
- **#452: the comprehension classifier keeps its last streak** while the extractor returns nothing, because it is not called then.
- **#452: the threshold (3) was chosen without the owner.** It is `consts::pedagogy::SUBSYSTEM_FAILURE_NOTICE_STREAK`.
- **#452: every `TurnSignals` now carries one more field,** and the three subsystem traits one more defaulted method. Out-of-tree implementations keep working.
- **#453: the two cargo warnings are gone with #461** (merged).
- **Force-pushes may be refused** by the permission system in an autonomous session. Stack with a merge commit instead (see Patterns).

### From #438–#443 (merged)
- **#438: the suffix list has not been reviewed by a native speaker.** The Hindi pack is still `preview`; the `REVIEW` comment in `hi.toml` says so.
- **#438: a statement that ends in a listed phrase gets `DirectAnswer`** ("मुझे पता है कि सूरज क्या है", "I know what the sun is"). It then skips `ProbeReasoning`. Rare. A sentence that opens with a confusion opener is the exception (final-check fix).
- **#438: only whitespace, ASCII punctuation, `।`, `॥`, `…` and `？` are trimmed.** A trailing emoji defeats the match, and the question takes the normal Socratic route.
- **#443: text the secondary streamed but that was not recorded gets no pill:** a cut-off attempt before a retry, or a reply that broke mid-stream. The README now says so.
- **#439: nothing but the lock file changed.**
- **#440: legacy-id rows are treated as older than every current-id row.** That is true for a session that moved from an old build to a new one. It is wrong only if an old binary writes to the same session afterwards (there is a `shortcut:` comment in `load_assessment_history`).
- **#440: the id is longer** wherever it is shown (the CLI's `Engagement classifier:` line, the GUI sidebar).
- **#440: offline queries over `turn_classifications` must accept both id shapes** for sessions that span the change.
- **#440: the id is fixed at construction from `backend.name()`.** For a classifier that shares the wrapped main backend, that is the primary's name, also on a turn the secondary served.
- **#443: the pill has not been seen in a real webview.** The logic was run under node with a fake DOM, and the Rust side is tested (item 2).
- **#443: the voice-mode `response_complete` listener now calls `finaliseStreamingBubble`.** Before, it only refreshed the sidebar. This is what lets the pill find the finished row, but it is a behaviour change in voice mode that nobody has watched.
- **#443: the pill marks "the row that just finished streaming", not a turn index.** After #451 a recorded reply has its true index, but a reply the session did not record has none, so the row is still the right handle.
- **#443: the pill shows the secondary's `name()`,** which for some backends is a kind and for others includes the model.
- **#443: under `cloud-preferred`, every reply gets a pill** (the secondary serves by design).
- **#443: pills are not persisted** (item 6). The CLI `--speech` loop prints the note since #463.
- **#443: subsystem calls never set the slot,** so a classifier call that fails over is not reported. #452 reports a subsystem only when its calls *fail*.
- **#443: `GenerationParams` gained a non-serialised field.** Every full struct literal needed `secondary_served: None`; prefer `..Default::default()` in new code.

### From #434–#436 (merged)
- **#434: other folders' caches still accumulate,** one per folder ever used (a few MB each), by owner choice. Only the legacy `<model>.db` is deleted.
- **#434: a copied cache carries every locale of its source.** Each locale is topped up and pruned the first time it is opened, so another folder's DE passages sit in the copy until a DE session starts.
- **#434: "newest" means the newest mtime.** That is usually the most recently embedded cache, but a cache that was only opened (nothing written) keeps its old mtime.
- **#434: an older pre-#401 binary** run on the same machine recreates `<model>.db` and pays one embed.
- **#435: llamacpp and qnn legs** read their GGUF path or bundle from shared params, so two such legs are the same model in practice. They are flagged only when their configured model strings also match.
- **#435: the notice is English-only and operator-facing,** like the others.
- **#436: no behaviour change was intended,** but there are many `cfg` arms. The Android cross-compile was left to CI.

### From #431 / #432 (merged)
- **#431 (owner call from #430): the truncated partial is still spoken**, now as its own phrase. It is already on screen; dropping it in voice mode would need the DM to mark which chunks are the cut-off attempt.
- **#431: any blank line in a reply now ends a phrase**, also in the middle of a sentence an LLM wraps across a blank line (rare). Nothing is lost, only a pause is added.
- **#431: the pushed text now ends in `"\n\n"`.** Piper / Supertonic / macOS / `StubTts` trim phrases before synthesis and Android gets `trim()`ed text, so no engine sees the newlines. A future backend that synthesises `push_text` input verbatim must trim too.
- **#432: the GUI toast says only "error".** The detail is in `gui.log` (`primer::speech` warn). The text session the voice build created stays in `state.session`, exactly as after a "bye" exit.
- **#432: an `Err` now emits `Exit` before the join resolves.** `stop_voice_mode` still returns the `Err` if the user presses End voice mode afterwards; the frontend already left voice mode on the exit event.
- **Neither PR has been heard on real audio** (item 3).

### From #424–#427 (merged)
- **None of #425–#427 has been heard on real audio.** All checks are mock/stub-driven (item 3).
- **#427: the hold is measured from the start of each LLM attempt** (just after STT finalize), not from the VAD `SpeechEnd`. With Whisper's finalize latency the effective silence before speech is a bit over 1.2 s.
- **#427: a Stop mid-reply lets the ringbuf play out.** *Superseded by this session's PR: a Stop clears the speaker.* Stop is now checked before every phrase push, so no *further* phrase is synthesised.
- **#427: `STREAM_TAIL_FLUSH_IDLE` is a heuristic.** A model that stalls >300 ms right after a `.` that isn't a sentence end ("3." before "14") gets a phrase break there; nothing is lost.
- **#427: a cancelled streamed turn fires `on_response_complete`** (its chunks are already in a bubble); a cancel before SPEAK does not. Deliberate, but not pinned by a test.
- **#427: a spoken-but-cut-off reply is not in the session (D4 A).** If the child replies to it, the LLM has no context for it. Revisit option B if device logs show it often.
- **#427: the GUI now gets `on_transcript_finalized` mid-generation**, and chunks live during SPEAK. Before, both came after completion. The GUI observer handles chunks incrementally, but this is not watched in the webview.
- **#427: spurious VAD events keep the VAD arm open** (behaviour change; see the #427 section of `docs/handoffs/2026-11-25T100104Z.md`).
- **#426: D3:** an emphasis pair spanning a sentence boundary speaks its `*`.
- **#424: a Stop pressed during STT finalize**, a few ms before the LLM call, is dropped as stale.

### From #420 / #421 (merged)
- **#420: a parenthesised aside at an edge is dropped** ("(I think) it is the moon" → "it is the moon"). Whisper rarely brackets real words, but the hedge is lost when it does.
- **#420: an annotation in the middle (`why [BLANK_AUDIO] is it`) is kept verbatim.**
- **#420: the `. ! ?` sentence split also splits "4.5"**, but neither half is a silence phrase, so it is kept.
- **#421: the abort only lands at an `.await`.** A loop wedged inside a blocking call (a whisper finalize, Android TTS `onDone`) is cancelled only when that call returns. The 5 s stop still returns on time.
- **#421: the Android abort path has not been seen on a device** (it is in #260's checklist).


### From #418 (merged)
- **A lone "thank you" / "thanks for watching" / "you" (EN) or "vielen dank" / "danke" / "danke schön" (DE) is dropped silently.** These are the commonest Whisper silence artefacts, but a child can really say the first ones. There is a `shortcut:` comment in `silence_phrases_for`, and the PR flags it for the owner. The principled upgrade is Whisper's per-segment `no_speech_prob`, which `TranscriptSegment` discards today.
- **The filter applies to every STT backend.** Android and macOS-native don't hallucinate the Whisper subtitle strings, but the phrase table still drops a genuine "thank you" there.
- **No Hindi table:** the default arm is English, so a Hindi session gets the English phrases.
- **Filed from the review:** #419, fixed by #420 (at the string level, not per segment).
- **Not done (#326's other suggestions):** Parlor's ~300 ms tail-silence padding before Whisper (it lowers how often the filter has to fire), and the `no_speech_prob` gate.
- **The verbose `[stt] empty transcript` eprintln also fires for dropped noise.** That is harmless; the `debug!` line says which case it was.

### From #415 / #416 (merged)
- **#415: one more vendor patch to carry.** Drop it when an upstream `whisper-cpp-plus-sys` release depends on bindgen ≥ 0.72.1 (0.1.5 still pins 0.69).
- **#415: the vendored crate still downloads whisper.cpp from GitHub at build time.** The runtime stays offline.
- **#416: CI has no `macos-native-26` arm;** it was verified locally only.
- **Local gotcha:** a stale CMake cache in `espeak-rs-sys` causes `'math.h' file not found`. Run `cargo clean -p espeak-rs-sys`.

### From #410 (merged)
- **A transient blip on a local primary now fails over at once** to the secondary (often cloud) instead of retrying locally. More turns can reach the cloud on a flaky local server. The `--fallback-backend` / router opt-in is the consent, but the owner should confirm the trade-off (it is flagged in the PR).
- **Under the router, the cap follows leg order, not leg identity.** In `CloudPreferred` mode, or for a high-score hybrid turn, the *cloud* leg gets one attempt and local keeps the full budget.
- **The pin is a request count, not wall-clock.** The ceiling is now one full budget: ~1.75 s of backoff, or up to 2 × 5 s with `Retry-After`.
- **QNN and llamacpp ignore the cap** (they have no retry loop). Only the three HTTP backends read it.
- **`GenerationParams` is `Serialize`/`Deserialize`:** the new field defaults to `None` when absent.

### From #409 (merged)
- **No behaviour change.** It is still device-unverified: the Genie FFI path only runs on Android.

### From #413 (merged; DeepSeek backend)
- **`deepseek` uses `OpenAiCompatBackend::deepseek`**, with thinking disabled. The key comes from `DEEPSEEK_API_KEY`; the GUI reads the env var only.

### From #407 (merged)
- **The CLI prints its three `Engagement classifier: …` / `Concept extractor: …` / `Comprehension classifier: …` lines after all three are built**, not one at a time. On a failure, the earlier lines no longer print; the error still names the subsystem.
- **`build_served_subsystems` returns `Result<_, String>`**, not `PrimerError`, so both binaries keep their exact error text.

### From #408 (merged)
- **`dorny/paths-filter@v3` is a third-party action pinned by tag.** It needs `pull-requests: read` on the `changes` job only.
- **The ignore list lives in two places:** the `changes` filter and the `push` `paths-ignore`. Keep them in sync.
- **`validate gradle wrapper` is gated too**, so a docs-only PR skips it.

### From #403 (merged)
- **The stub-model warn fires on a stub primary run with a `--*-model` override.** Before, that run was silent.
- **The warn text says "the subsystem backend is stub" / "the served backend is stub"** instead of naming `--<subsystem>-backend`.
- **#362's pin covers `build_classifier` only.** Extractor and comprehension were already pinned by their ids.

### From #405 (merged; #401)
- **Upgrade cost:** fixed by #434. The legacy `<model>.db` seeds the new hashed cache and is then deleted.
- **Orphans accumulate**, one per seed dir ever used (a few MB each). #434 deletes only the legacy `<model>.db` and makes a new folder's first run cheap (copy-seed).
- **A moved checkout or a renamed app bundle is a new folder**, so it costs one full re-embed.
- **No seed files found** falls back to `<model>.db`, the legacy name.
- **The CLI's KB caller has no test seam.** Only the GUI caller is pinned.

### From #402 (merged)
- **The CLI embed hint prints after seeding, not before.** On a cache that is already complete it is correctly silent.
- **The GUI "knowledge base ready" log target is now `primer::startup`** (was `primer-gui::startup`).
- **`open_prepared_kb` returns `PrimerError::Knowledge`**; the GUI converts it with `.map_err(|e| e.to_string())`.
- **`primer-engine` now pulls `primer-kb-load`**, and with it `clap` + `tracing-subscriber` as normal deps.

### From #399 / #400 (merged)
- **#399: folding is per lookup, not per list.** Two different words that fold to one key both count as stopwords. Today this is harmless (`würde`/`wurde`, `hätte`/`hatte` are both on the list or both filler). Re-check whenever a new umlaut word is added.
- **#399: `ß` is not folded to `ss`**, so `weiß` (the colour white) stays a content word. A typed `weiss` is not a stopword either, which is correct for the same reason.
- **#399: no NFC pass on the query.** Non-stopword NFD tokens already match, because the tokenizer folds diacritics.
- **#399: the lookup now always allocates a folded `String`** per token. That is a handful per query, so trivial.
- **#400: the cache mirrors whatever corpus discovery found.** Pointing `PRIMER_SEED_DIR` at a smaller corpus prunes the cache to it. The next start with the full corpus re-inserts and re-embeds (~1 s per passage on BGE-M3). Nothing is lost: the cache is derived.
- **#400: a duplicate id stored before #383** is pruned only once (`stored_passages_in` keys by id), so one copy would survive. Latent.

### From #397 (merged)
- **Every startup with a cache reads every passage's text.** This is linear in corpus size; trivial at 91/66.
- **Any whitespace change in a seed line's `text` counts as an edit**, and costs one re-embed.
- **`load_jsonl` into a user-managed KB rewrites edited rows.** Those rows stay BM25-only (#389) until `primer-kb-load --reembed`.

### From #396 (merged)
- **Manual first-run GUI check not run** (item 8 above). Progress is one event per 16-passage batch (~18 s apart on BGE-M3); the restart button's long text may wrap on a narrow modal; voice-mode rebuilds report nothing; the CLI prints only its one-line notice.

### From #394 (merged)
- **First-run cost is large:** ~106 s for BGE-M3 over 91 EN passages on an M-series Mac. The first `--language de` run pays again for its 66 passages. Weaker hardware will be slower. Android stays `--embedder-backend none` (#157), so no cache is built there.
- **The cache is per machine, per model and per seed-corpus folder (#401), and holds no child data.** It is created with `create_private_dir_all` anyway. Deleting `~/.primer/kb/` is safe: it rebuilds on the next open.
- **An explicit `--knowledge-db` that was never re-embedded is still BM25-only with `min_score = 0.0` on the hybrid path.** That is the (b) half of #388, not done. Only the stopword filter (#386) defends it.
- **An embed failure at startup is a `warn!` only** (CLI stderr and GUI `gui.log`). The session runs BM25 plus #389 hits and retries on the next open.
- **Model-slug collisions:** `slug()` lowercases, so model ids "BGE-M3" and "bge-m3" share a file. The second model then finds no missing passages, and its vector leg is empty (a `warn!`, BM25 fallback). This is rare: both names would have to be configured on one machine.
- **#389 hits use `KB_BM25_ONLY_MIN_SCORE`, not `HybridParams.min_score`** (that one is an RRF floor and meaningless for BM25 scores).
- **The GUI now builds the embedder before opening the stores.** A locale-mismatch error therefore surfaces only after the (seconds-long) fastembed load.

### Carried from earlier sessions
- **#390 (stopwords):**
  - **The lists are hand-built.** Every added word must not appear in a real child question. Re-run `retrieval_quality{,_de}` + `off_topic_bm25` + `bm25_floor_tripwire`.
  - **BM25 margin narrowed:** min top-K 0.80 and worst top-1 1.12, against the 0.5 floor.
  - **Hindi has no list.**
- **#387 (off-topic gate):**
  - **Recall margin is thin:** 0.023 below the lowest benchmark query ("was ist schall", 0.473). An on-topic question just under 0.45 gets **no** grounding (now possibly some, via #389, on a partly embedded KB).
  - **Only `bge-m3` is gated**, and the gate depends on the model id string.
  - **`HybridParams` is shared with LTM**, which ignores `min_top_cosine`.
- **#385:** a resume right after a turn can block for up to the background budget (10 s worst case).
- **#384:** `finish()` only recovers a complete-but-unterminated final unit.
- **#381:** a `force` reembed clears the locale's vectors up front. A model still used by another locale stays pinned at its old dim.
- **#374:** a corrupt `embedding_models` row is a hard retrieval error (intended).
- **#369 residual:** a session-build failure after the close still loses the text session (`shortcut:` in `start.rs`).
- **#370:** v9 drop/rename runs with `foreign_keys = ON`.
- **Mislabelled rows from before #363** keep the wrong id. #352 item 4 (#452) does not change them.
- **#360 permissions:** existing `0644` DB files are protected only by the `0700` parent; Windows and Android are untouched.
- **GUI logging:** rotation only at startup; the log may hold child text.
- **Notice text is English-only** and operator-facing.
- **Stale CMake cache after Xcode/SDK upgrades:**
  1. `find src/target -name CMakeCache.txt -maxdepth 6 | xargs grep -l 'MacOSX<old>'`
  2. `cargo clean -p <those sys crates>`
- **The `github` MCP server fails to connect** (bad Authorization header). The `gh` CLI works.
- **zsh gotchas:**
  - `$var` is not word-split; use `${=spec}`.
  - **Quote `echo '==='`**; an unquoted `===` errors with "== not found".
  - Use `git grep … -- '*.rs'`.
- **Cargo stops at the first failing test crate.** `primer-knowledge` has no `fastembed` feature; use `-p primer-kb-load --features fastembed` for the fastembed arm.
- **A foreground `cargo test --workspace` exceeds the 600 s tool timeout** when something slow sneaks in. Run it with `run_in_background` and grep the log.


## Patterns to reuse, not reinvent

- **Test the whole claim, not the brief's acceptance line (new, #325 stage 4):** the brief asked for one test ("a cancel between phrases calls `clear_speaker` before the drain hook"). Running the same assertion over the other reply path and at the other moment a press can arrive showed two cases where Stop did nothing at all. Loop a test over every path that reaches the code (`for script in [streamed_reply(), whole_reply()]`).
- **An order-of-calls test (new):** give each hook a closure that pushes a `&'static str` into one shared `Vec` (`log("flush")`, `log("clear")`, `log("drain")`) and assert the whole vector. One assertion then covers "called", "not called" and "in this order".
- **A mock wait that a missing fix cannot hang (new):** the mock drain waits for the clear with `tokio::time::timeout(QUEUED_AUDIO, cleared.notified())`. On the paused clock the timeout costs nothing, and without the fix the test fails on its assertion instead of hanging.
- **A press from inside a synchronous call (new):** `PressAt` in `stream_tests.rs` now holds a `Box<dyn FnOnce() + Send>`, so a test can send the Stop button *or* the external stop (a oneshot, which a cloned `mpsc::Sender` could not stand in for) from inside push number N or from inside the drain hook.
- **Do not put a paused-clock elapsed-time assertion around a scripted reply (new):** the script's own `Step::Sleep` advances the clock. Assert on the order of events instead.
- **Clearing an SPSC ring buffer from the producer side (new):** not possible; set an `AtomicBool` the consumer callback swaps and acts on (`discard_if_requested`). Keep the callback helper a plain `fn` over `HeapCons` so it is tested without a device.
- **Do not edit a file while a background gate compiles it (new):** two clippy steps of this session's gate saw the old test file and had to be re-run. Wait, or re-run every step that started before the edit.
- **`ScheduleWakeup` is for `/loop` only:** a background command re-invokes the session by itself when it exits.
- **Measure an issue's proposed fix before applying it (new, #488):** #486 proposed one line. A side-by-side probe (same clips, setting on and off, three decodes each through one reused state) showed the line alone left the bug in place, and showed the number that separates the cases.
- **Whisper's own scores are readable (new, #488):** `WhisperState::full_get_token_data(segment, token)` returns `plog` (log-probability), `p` and `id` per token. Their mean over all tokens is the score whisper.cpp compares with `logprob_thold`.
- **An example that calls only a `-sys`-backed crate may not link (new, #488):** `___clang_call_terminate` undefined. The C++ runtime comes in through `primer_speech`; add `use primer_speech as _;` to the example.
- **Check `uptime` before timing anything (new, #488):** decode times ranged from 1.2 to 40 s for the same clip while another job loaded the machine.
- **A pure helper for a feature-gated backend goes in an always-compiled module (new, #488):** CI runs no `primer-speech` tests under `whisper`, so a test inside `whisper.rs` never runs there. `decode_confidence.rs` follows `time_ms.rs`: `pub mod`, `pub fn`, tests on the default build.
- **Measure speech behaviour without a microphone (#485):** `say -v Samantha -o x.aiff "…" && afconvert -f WAVE -d LEI16@16000 -c 1 x.aiff x.wav` (German voice: `Anna`). Pad 0.5 s of silence before and 1 s after, run `SileroVad` over it to get the real start and end, then push the slice into `WhisperStt`. A throw-away file under `crates/primer-speech/examples/` with `--features whisper,silero` is enough; delete it afterwards.
- **A test should use an API the way production does (new, #485):** the reuse test joined `push_audio` and `finalize` output, the voice loops use `finalize` alone, so the test could not see the loss.
- **Check what a caller does with the `Ok` value (new, #485):** `&& let Err(e) = call()` silently drops it.
- **A flag for work a dropped future still owes (#480):** set the flag in the same synchronous stretch as the state change (no `.await` between them), clear it inside the one function that does the follow-up work (`spawn_analysis_tasks`), and finish owed work at an entry point every later path already goes through (`await_pending_background`: next turn, resume, close). Test it with a backend that hangs once at the `.await` in question and `tokio::time::timeout(…)` around the turn to drop it; assert on a real store, so the order of the saves is checked too.
- **Re-check "blocked upstream" items at the start of each session (#481):** `gh api "search/code?q=<symbol>+repo:<org>/<repo>" --jq '.items[].path'` shows whether the blocking symbol is still in the code (only changelog hits means it is gone). #445 had been unblocked for two Tauri releases, and #135 (expected to need Tauri 3) was cleared by the same bump.
- **Copy upstream's released template for a toolchain migration (#481):** `gh api "repos/<org>/<repo>/contents/<path>?ref=<release tag>" -H "Accept: application/vnd.github.raw"` reads a file at a tag. Take its versions and flags as they are and diff the rest against the project's copy; the one build failure this session (Java 11 against Kotlin 1.8) was a block the project's file lacked and the template had.
- **Check what a built APK really contains (#481):** `aapt2 dump xmltree --file AndroidManifest.xml <apk> | grep extractNativeLibs`, `unzip -l <apk> | grep lib/arm64-v8a/`, and `unzip -p <apk> classes.dex | strings | grep -c <class path>` for each dex file.
- **A CI failure on a dependency bump is not always the bump (#482):** check whether the failing test's own dependencies changed (`git diff origin/main origin/<branch> -- src/Cargo.lock | grep -E -A1 'name = "(reqwest|hyper|tokio)"'`), re-run the job once (`gh run rerun <run-id> --failed`) to tell a flake from a break, and then fix the flake's cause instead of leaving the re-run as the answer.
- **Flush a tokio `File` before every return, not only on success (#482):** `write_all` returns before the bytes are on disk, and dropping the file does not wait. Take the flush out of the fallible block and combine afterwards: `let r = work.await; let flushed = file.flush().await; drop(file); r.and(flushed)`.
- **A test server that closes mid-body must wait for the client (#482):** have the client's progress callback `notify_one()` a `tokio::sync::Notify` and let the server `notified().await` before it closes. A close that travels with the last bytes can reach the client as an error first.
- **Keep state-changing git commands out of inspection commands:** see the slip under "This session". After any accidental stash during a background build, check from the build's log which inputs it used before trusting its result.
- **A blocking read that must not hold up a `select!` (#475):** read on a detached `std::thread` and forward over a bounded `tokio::sync::mpsc` with `blocking_send`. Not `spawn_blocking`: the runtime waits for blocking tasks at shutdown, and a stdin read never returns. Pass the reader as `impl BufRead + Send + 'static` so a test feeds a `Cursor`, and the interrupt as `impl Future<Output = ()>` so a test passes `ready(())`, `pending()` or a `sleep`.
- **Once you listen for Ctrl+C, listen everywhere (#475):** a tokio SIGINT listener replaces the default kill for the rest of the process. Every later wait that should end on Ctrl+C (the close too) needs its own `select!` arm.
- **Add a sibling entry point instead of a parameter (#475):** `run_loop_borrowed_until` takes the new argument and `run_loop_borrowed` delegates with a never-firing receiver, so the 12 test call sites are untouched.
- **Cap a call inside the component that owns its failure count (#476):** wrapping `backend.generate` in `tokio::time::timeout` inside the subsystem drops the in-flight call, and the `FailureStreak` guard records the failure on drop. No new plumbing in the dialogue manager.
- **Stack the PRs of one session (owner request 2026-12-15):** three of this session's five PRs branched from `main` and all five edited the same one-line CLAUDE.md bullet, so they conflicted one after another. Before opening a second PR, check whether it touches files the first one touches; if so, branch from the first PR's branch and set it as the base. CLAUDE.md's long one-line bullets conflict almost always. Before handing over, simulate the sequence: `git merge-tree --write-tree --name-only $(git commit-tree origin/<base>^{tree} -p origin/main -m squash) origin/<child>` lists what a squash of the base leaves conflicting in the child.
- **A child of a squash-merged base keeps `--ours` only if it holds the base's final tip:** merge the base branch into the child before the base is merged. Otherwise the child's stale copy of the base's lines wins and silently reverts them (the first recipe in this brief had that bug for #476/#477).
- **Copy state before a teardown that may drop it (#477):** `open_session_copy` runs before step 0, because stopping a voice loop drops the session that a later step wants to continue. Prefer the stored copy afterwards (the close brought it up to date) and fall back to the in-memory copy.
- **A helper used only behind features, tested on the default build (#477):** gate it with `#[cfg(any(feature = "speech", feature = "android-native", test))]`.
- **Branch before you commit:** a commit landed on the previous PR's branch. Recovery: `git branch <new> HEAD && git reset --hard origin/<old>` on the old branch, then push the new branch.
- **A cleanup that must run on every exit of a loop (#467):** move the loop into its own `fn` that returns its outcome (`read_lines -> Result<bool>`), and let a small wrapper run it, do the cleanup, and return the outcome (`converse_and_close`). No exit can then skip the cleanup, and `?` inside the loop stays as it is. Pass the input as `impl BufRead` so a test drives it with a `Cursor`; `Cli::parse_from(["primer"])` gives the test a default `Cli`.
- **A new enum variant instead of a sibling accessor (#468):** when every consumer passes one list through one formatter (`subsystem_failure_notice(&dm.failing_subsystems())`), a new variant reaches all of them with one `match` arm. A second accessor would have needed an edit in the CLI, the GUI and the banner contract.
- **Count the events per iteration before asserting inside a loop (#468):** the first version of the save-streak test asserted "nothing reported yet" at the top of each of three iterations. Each exchange makes two saves, so the threshold of three was reached in the second. Assert before the loop and after it.
- **Check what a comment claims before copying it (#467):** two `primer-speech` comments call `stop_tx` the "CLI Ctrl+C" path. `git grep -i ctrl_c -- src/crates/primer-cli` finds nothing: the CLI has no signal handler (#470).
- **"Parsed fine" is not "usable" (#462):** `#[serde(default)]` on every key of an LLM-output struct turns any JSON object into a valid empty answer. Make the key that defines the answer an `Option` and fail when it is absent. Keep "the list is empty" (a valid answer) apart from "the list had entries and all were dropped" (a failure) by counting the entries before filtering.
- **One stateful helper for a line both loops print (#463):** when two front ends print the same "only on a change" line, move the remembered value into a small struct with a method that takes the source of truth (`OperatorNotes::after_reply(&dm) -> Vec<String>`). Returning the lines instead of printing them makes it testable without capturing stderr.
- **A `DialogueManager` in a `primer-cli` test (#463):** `primer_engine::create_learner_with_id`, `SqliteKnowledgeBase::open_for_locale(":memory:", …)` (the plain `open` is deprecated and fails clippy), stub extractor and comprehension, `Default::default()` for the stores and config. A mock backend reports a secondary-served reply with `params.report_secondary_served(name)`; a mock classifier overrides `consecutive_failures()`. See `operator_notes.rs`.
- **Optional dependencies behind a feature (#461):** `optional = true` works with `workspace = true`. List `dep:x` in the feature that uses it, and write `x?/feature` in every *other* feature that only forwards to it; a plain `x/feature` would switch the dependency on.
- **The node fake-DOM check is now a script worth rebuilding the same way (#464):** slice functions out of `app.js` by signature up to `\n}\n`, `eval` them next to a fake `dom.chatScroll` that answers only the selectors the code uses (throw on any other), and run a table of `(rows, turns, expected)` cases. Run it on the fix and, after `git stash`, on the old code.
- **A count instead of a flag for "this keeps failing" (#452):** when a component swallows its own errors, give it a streak counter (`primer_core::subsystem::FailureStreak`) and a defaulted trait method, and let the owner compare against a const. Test it with a scripted backend whose replies go error, garbage, good, error and assert the streak after each (1, 2, 0, 1); a test that only fails, or only succeeds, cannot tell "recorded a success" from "never recorded". Record the outcome from a drop guard (`FailureStreak::call()`), so a call that is aborted or panics counts as a failure without a line at every exit.
- **Reporting session facts from a responder to an observer (#451):** the voice state machine has no session, so the GUI's responder writes what it knows into a shared slot (`ExchangeIndicesSlot`) and the GUI's observer reads it when the loop reports the turn complete. Write the slot from a drop guard that owns the lock guard (`ReportOnDrop`), not at the end of the future: a cancelled future is dropped and never reaches a final write, and a provisional value written up front is wrong when the cancel comes late.
- **A test filter that silently selects nothing new (final check of #451):** `cargo test --lib commands::voice` does not run `voice::responder::tests`. When a PR adds tests in a feature-gated module, run the CI step's exact command and look for the new test names in its output.
- **A review agent per concern, in parallel, on detached worktrees (final check):** `git worktree add --detach <scratch>/prN origin/<branch>` gives each open PR a read-only checkout, so reviewers for several PRs can run at once while the main checkout stays free for fixes. Tell them not to run cargo. Remove the worktrees afterwards.
- **Running `app.js` functions under node (#451):** slice the functions out by signature (up to `\n}\n`), `eval` them next to a ten-line fake DOM (`Row` with `dataset`, `children`, `appendChild`, `removeAttribute`), and drive the event sequence. It catches index and ordering bugs the `include_str!` contract tests cannot. The script was `dom_check.js` in the session scratchpad; rebuild it from this description.
- **Stacking without a force-push:** `git merge <other-branch>` into the PR branch, resolve, push normally, `gh pr edit <N> --base <other-branch>`. For a conflict in a long single-line CLAUDE.md bullet, take the other branch's line (`git checkout --theirs CLAUDE.md` in a merge) and re-apply this branch's sentence with a script that asserts one match.
- **Before bumping a `-sys` crate to fix a native build (#450):** check `~/.cargo/registry/src/*/` for a newer copy and grep its sources for the failing line first, then build it. A C++ fix can come with a renamed Rust API; if the Rust path cannot be run here, prefer a build setting and leave the bump as its own task.
- **A cargo `[env]` entry reaches only build scripts that read it (#450):** CMake does not read `CMAKE_DISABLE_FIND_PACKAGE_*` from the environment. Only build scripts that forward `CMAKE_*` (grep each `build.rs` for `starts_with("CMAKE_")`) pass it on. Prove a setting took effect from the CI log: `gh run view --job <id> --log | grep 'Compiling <crate>'`.
- **A one-shot init that can fail, behind a `OnceLock` (#490):** store the `Result` (`OnceLock<Result<T, String>>`) and call `get_or_init`. It runs the init once and makes concurrent callers wait. "Try init, ignore the error, read the cell" races: the cell is still empty while the winner's init runs.
- **Real GGUFs without a download (#490):** `ollama show --modelfile <tag> | awk '/^FROM \//{print $2}'` prints the blob path, which `llama-cpp-2` loads as a normal GGUF (granite4.1 did; Ollama's own gemma3/gemma4 conversions did not on 0.1.146). Use a chat model for `llamacpp_bench`: a classifier that answers in one token makes every run "degenerate".
- **`cargo update -p X --precise V` after editing the manifest picks the newest match:** with the requirement already raised, the lock went to 0.1.161 instead of the 0.1.159 asked for, and re-resolved an unrelated `windows-core`. Bump the lock first, or check `git diff Cargo.lock`.
- **Reporting something back from inside a decorator (#443):** put a shared out-slot in `GenerationParams` (`ServedBySlot`, `#[serde(skip)]`) that only the caller who cares sets. A getter on the backend would not work: the subsystems share the same wrapped `Arc`, so their calls would overwrite the answer. A field on `TokenChunk` would have touched 39 struct literals across feature-gated crates. Clear the slot before each attempt and on a failed turn, and mutation-check both.
- **Marking the bubble a reply landed in (#443):** capture `currentReplyRow()` *before* `finaliseStreamingBubble`, then pass the row to the async sidebar refresh. Do not look the row up by `data-turn-index`: a reply the session did not record has none (#451).
- **Simulating a failover end to end (#443):** an ollama primary at `http://127.0.0.1:1` (connection refused at once) plus `--fallback-backend stub`. It works in a GUI test config and as a CLI smoke run, with no mock server.
- **Stacking a PR after the fact:** `git rebase <other-branch>`, resolve, `git push --force-with-lease`, `gh pr edit <N> --base <other-branch>`, and add "merge #X first" to the body. After a conflict in a long single-line bullet (CLAUDE.md), take one side whole and re-apply the other side's sentence with a script; hand-merging the line is error-prone. Check `git diff --check` before `rebase --continue`: a leftover marker makes the continue fail.
- **An optional prompt-pack key (#438):** `#[serde(default)]` on the section field means the other packs need no edit. Add a test that pins which packs ship the key (`only_the_hindi_pack_ships_factual_suffixes`), so a future pack adds it on purpose.
- **Changing a stored id format without a migration (#440):** add a trait default returning the old id (`legacy_identifier() -> Option<&str>`), and have the one reader that cares query both. Check whether treating the old rows as older is true for every writer; say so in a `shortcut:` comment when it is an assumption.
- **A one-package lock bump (#439):** `cargo update -p <crate> --precise <version>`, then `git diff --stat` must show `Cargo.lock` only and one changed package. (The "do not run `cargo update -p`" warning below is about a vendored `[patch]` crate, where it re-resolved unrelated packages.)
- **Rustdoc reads `<word>` in a doc comment as an HTML tag:** `"via <backend>"` failed the `-D warnings` gate with "unclosed HTML tag". Put it in backticks.
- **Never use `cargo run` under a scratch `HOME`:** rustup then installs the pinned toolchain into the scratch home. Build first, and run the built binary (`src/target/debug/primer`) under the scratch `HOME`; or keep the real `HOME` and pass `--no-persist`.
- **Copying a SQLite file safely (#434):** use `VACUUM INTO` on a `SQLITE_OPEN_READ_ONLY` connection (`primer_knowledge::snapshot_db`), not `fs::copy`, which can tear while another process writes. Write into a per-process temp file, then `std::fs::hard_link` it into place: unlike `rename`, a hard link fails if the target exists, so a concurrent winner's open file is never replaced.
- **Splitting a long `async fn` (#436):** move each block into a `fn(cli: &Cli) -> Struct`, where the struct's fields have the same names as the old locals, and destructure at the call site (`let Inference { backend, notice, .. } = build_inference(&cli).await;`). The rest of the body needs no edit. Watch for moves out of the owned struct (`cli.session_db` → `.clone()`) and `&cli` → `cli`.
- **A notice for a misconfiguration that still works (#435):** keep the rule a pure `fn(..) -> bool` tested on its own, and build the notice only in the `Wrapped` arm, so a real degradation (`FallbackDropped` / `PrimaryUnavailable`) still wins.

- **Reporting a generic loop's `?` exits once (#432):** instead of adding a report before every `?`, rename the body (`run_loop_body`), give it `&mut O`, and have the old entry point call it and report on `Err`. Inside the body, pass `observer` (not `&mut observer`) to helpers taking `&mut O`: it reborrows implicitly.
- **A hard boundary that survives a second splitter (#431):** when text passes through two splitters (the voice loop's, then each TTS backend's), make the first one's output end in a token the second treats as a hard boundary (`PHRASE_BREAK`), so an unterminated phrase is never re-glued. Test it through `StubTts` (it has its own splitter); a recording mock without one cannot catch it.
- **Paused-clock async tests (#427):** `#[tokio::test(start_paused = true)]` (needs tokio `test-util`; `primer-speech` has it as a dev-dependency). A `tokio::time::sleep` in a mock responder, or a `sleep_until` hold in the code under test, auto-advances as soon as every task is idle, so a 1.2 s hold or a 10 s "still generating" sleep costs nothing. Record `tokio::time::Instant::now()` in a mock to assert *when* something happened. Wake the test with a `tokio::sync::Notify` from the mock instead of polling.
- **Stacked PRs:** when several PRs edit one file, branch each from the previous one and open it with `gh pr create --base <previous-branch>`. Say "merge in order" in each body. GitHub retargets the next PR to `main` when its base merges (with the squash merges used here, check that the retargeted diff is still clean).
- **One `loop { select! }` instead of nested selects (#427):** the old LATENT_THINK had three near-copies of a select for "events open", "events closed", and "spurious event". A loop with `if <cond>` preconditions on arms (`events.recv(), if events_open`, `sleep_until(..), if !ready.is_empty()`) and `Some(d) = rx.recv()` patterns covers every case in one place, and `break <outcome>` gives the loop a value.
- **A shared flag set per call but cleared per call (#426):** a guard that clears a shared "busy" flag at the end of *each* call leaves a gap between calls that another task can observe. When the caller makes several calls per logical operation, own the flag for the operation (set on first call, clear in `Drop`). See `AndroidTtsSession`.

- **Vendoring a `-sys` crate for a one-line dep bump (#415):**
  1. `cp -R ~/.cargo/registry/src/*/<crate>-<ver> src/vendor/<crate>`.
  2. Edit the normalised `Cargo.toml` (the one cargo reads) and `Cargo.toml.orig`.
  3. Add a `[patch.crates-io]` entry with a rationale comment.
  4. **Do not run `cargo update -p`**: it re-resolved unrelated windows-sys versions. Run `git checkout Cargo.lock`, then `cargo metadata`, to get the minimal lock diff.
- **Proving a CI fix really ran:** `gh run view --job <id> --log | grep -E 'Image:|Compiling <crate>'`. It confirms both the runner image and that the crate was built fresh rather than restored from cache.

- **Per-call knobs a decorator sets on its legs:** add an `Option` field to `GenerationParams` (`#[serde(default)]`) and a method that returns a modified copy (`for_failover_leg`). Don't rebuild backends with different settings: the router's leg order changes per turn. Each decorator mock records `params.<field>` in a `Mutex<Vec<_>>`; clone the `Arc` before handing it to the decorator, so the test can still read it.
- **Counting retries over real HTTP:** `test_http::serve_503_counting()` answers every request with 503 and counts them, and `requests_until_pre_stream_error(|url| Backend::new(url, …), &params)` wraps it. Assert on request counts, not elapsed time.
- **Local Android cross-clippy:** `ring`'s build script needs the NDK C compiler. Set `CC_aarch64_linux_android`, `AR_aarch64_linux_android` and `CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER` from `~/Library/Android/sdk/ndk/29.*/toolchains/llvm/prebuilt/darwin-x86_64/bin` (command in the resume block).
- **One helper for a sequence both binaries repeat:** when the CLI's monolithic `async_main` copies a GUI construction step, move the step into `primer-engine` and test it there (#402's `open_prepared_kb`, #407's `build_served_subsystems`). The CLI then has nothing left to get wrong.
- **CI gates that skip a required job must fail open:** a job skipped because a `needs:` job failed counts as passing. Use `!cancelled() && (needs.X.result != 'success' || …)` so a broken filter runs everything.
- **Proving an `Arc` is shared, not rebuilt:** when an id can't tell a clone from a fresh build, hand in a test double whose output no real backend could produce (canned engagement JSON), and assert the consumer returns it. See `CannedAssessmentBackend` in `primer-engine/src/wiring/classifier_construction_tests.rs`.
- **Warn-only branches:** pull the condition into a pure `fn … -> Option<&'static str>` reason and test that, instead of capturing `tracing` output. See #403's `stub_ignores_model`.
- **Startup hints from progress callbacks:** instead of pre-checking state to guess whether a slow step will run, print from the step's own progress callback on its first `(0, total > 0)` call. #402's CLI embed hint was the example.
- **Python edit guards: assert per replacement, not a total count:** a file-wide `s.count(', None)')` also matched an unrelated earlier line and aborted the write. Use a `sub(a, b)` helper that asserts `s.count(a) == 1` for each edit.
- **Diacritic-insensitive matching:** `unicode_normalization::{UnicodeNormalization, char::is_combining_mark}`: `s.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase)` reproduces FTS5 `unicode61` folding. It does not fold `ß`.
- **Syncing derived rows against a source of truth:** before adding a hash column + schema bump, check whether the stored row already holds what you would hash. #392 compared stored `(source, text)` directly. Deleting from an external-content FTS5 table needs the old values: `INSERT INTO t(t, rowid, …) VALUES('delete', rowid, …)` (`LocaleSql::delete_fts`).
- **Splitting a lib.rs by byte offsets:** slice the file at two unique doc-comment anchors in Python, write the pieces to new files with their own `use` lines, add `mod x; pub use x::*;`, then `cargo build` to find the stale imports. Compare test counts with `git stash -u` / `stash pop`.
- **Progress from a long Rust step to the webview:** pass `&mut (dyn FnMut(..) + Send)` down the call chain (it keeps the Tauri command future `Send`). The command closes over `&AppHandle<R>` and calls `app.emit(CONST, payload)`. Test it with `tauri::test::mock_app()` + `app.listen(CONST, ..)`, then call the generic command with `app.handle().clone(), app.state()`. Rust listeners fire synchronously, so assert straight after the `await`.
- **Smoke-running the real CLI without touching the owner's home:** build first and run the built binary, never `cargo run` (see above). Make a scratch `HOME`, symlink `~/Library/Caches/primer` into `$HOME/Library/Caches/primer` (so BGE-M3 isn't re-downloaded: `dirs::cache_dir` follows `$HOME`), and set `PRIMER_SEED_DIR=/Users/hherb/src/primer/data/seed`. A directly-run binary has no `CARGO_MANIFEST_DIR`, so without it seed discovery finds nothing. Grep `RUST_LOG=primer=info,primer_kb_load=info,primer::retrieval=debug` for `ready` / `reembedding` / `gate`.
- **GUI tests must not use the default embedder:** `GuiConfig::default()` picks fastembed on a default build, and since #394 a session build then embeds the whole corpus (~100 s per test). Set `cfg.embedder.kind = "none"` in any test config that builds a session, or use a `StubEmbedder` when the KB is under test (`stage_tests.rs::knowledge_base_with_embedder_*`). A `primer-gui` test run over ~10 s is the symptom.
- **Old-behaviour baseline for the stopword filter:** open a KB under `Locale::Hindi` (empty list) and `load_jsonl` the EN seed files into it. That gives the pre-#386 ranking side by side with the filtered one in a single probe run.
- **Before/after sweep numbers:** `git stash -u` → run the `#[ignore]`'d sweep → `git stash pop`. To see which `KNOWN_FAILING_*` entries now pass, empty the list temporarily (perl), run `retrieval_quality`, then restore from a scratchpad backup.
- **Per-token blame for a leaky query:** run each token alone through `kb.retrieve` at the production params. #386's probe showed the very common words ("is", "the", "can") were already under the 0.5 floor, and the leaks came from mid-frequency function words plus content words.
- **Calibrating a retrieval threshold:** measure the distribution *before* designing the fix. A throwaway `tests/zz_probe.rs` that embeds every seed passage (read the JSONL, skip `#` comment lines) and prints per-query best cosine + BM25 hit counts answered #307 in one run. The committed version is `off_topic_gate.rs::off_topic_gate_probe`. When the distributions overlap, report the numbers and let the owner pick the trade-off.
- **Struct-literal field additions across the workspace:** `git grep -n "HybridParams {"` to list them. A regex keyed on `min_score: …,\n source_filter` also hits `RetrievalParams` literals, so check each match.
- **Driving a real streaming backend end to end:** `crate::test_http::serve_once(body)` in `primer-inference` answers one request with `200` + `body` and then closes, with no `Content-Length`. Point `OllamaBackend::new` / `OpenAiCompatBackend::new` / `CloudBackend::new` at the returned URL, then `crate::test_http::collect(stream)`. Use it for any spawn-loop behaviour (EOF, mid-stream error payloads) that buffer-level tests can't reach.
- **Restructuring a big match arm without retyping it:** a Python regex that captures the existing blocks and reassembles them, then `cargo fmt`, then verify with `git diff -w` that only the intended lines changed. Assert exactly one match before writing.
- **JS behaviour without a JS runner:** use an `include_str!` contract test in `primer-gui/src/*_contract.rs`. Slice the function body by a unique anchor string and assert the call is there. See `voice_stop_contract.rs` and `diagnostics_toggle_contract.rs`. Mutation-check by stashing the `ui/` changes and re-running.
- **Cross-file JS hooks:** app.js exports `window.primer*` functions at the bottom; voice.js lists the ones it uses in its header comment. Add new hooks in both places.
- **Migration tests:** pin *behaviour* (cascade fires, UNIQUE rejects), not DDL text. Build `fresh_vN_conn()` by chaining the earlier helpers. Fixtures should call the real `apply_vN_migrations`; never hand-roll the DDL.
- **Effective backend:** use `primer_engine::served_identity(...)` everywhere. Never re-derive it from `config.backend.kind`.
- **End-to-end degraded-primary GUI tests:** pair a `qnn` primary with a `cloud` fallback and an Inline key (`primary_unavailable_cloud_fallback_config()`).
- **Misbehaving-embedder tests:** wrap `StubEmbedder` and alter its output (`DropsLastEmbedder` in `primer-kb-load/src/tests.rs`). `Named` lives at `primer_core::speech::Named`.
- **Corrupt-row DB tests:** register a row, then `UPDATE … SET <int col> = 'not-a-number'` to force a read-side type error (`conn_with_corrupt_dim`).
- **Forcing a mid-transaction write failure:** open a second `Connection` on the same temp file and add `CREATE TRIGGER … BEFORE INSERT … WHEN NEW.id = 'bad' BEGIN SELECT RAISE(ABORT, 'x'); END`, or `DROP` the FTS table. See `insert_passages_rolls_back_*` in `primer-knowledge/src/tests.rs`.
- **Mutation-check a transaction:** remove the transaction entirely. Writing through `&conn` while a `BEGIN` is still open on the same connection is NOT a valid mutant: those writes are still inside the transaction.
- **DM background-task tests:** `await_pending_background()` is `pub(super)` and reachable from `dialogue_manager/tests/*`. Call it directly to force "what the next turn would apply" without scripting a second turn.
- **Env-var-dependent code:** inject `impl Fn(&str) -> Option<String>`; never use `set_var`. For seed discovery, test `load_seed_files(kb, &paths)` directly instead of setting `PRIMER_SEED_DIR`.
- **Mutation-check new tests:**
  1. Back up the file to the scratchpad.
  2. Apply the mutation with `perl -0pi`.
  3. Run the filtered tests.
  4. Restore the file.
- **Python `sub()` edits:** a helper that asserts the match count stops before the write.
- **Bug-fix recipe:**
  1. Branch off `origin/main`, and check `git branch --show-current` **before** editing. An earlier session started #314 on the previous fix's branch, and had to `git stash` → `checkout main` → `checkout -b` → `stash pop` before committing.
  2. Failing test, then fix, then green.
  3. Test + clippy each touched crate, plus its feature arms. Then fmt and rustdoc.
  4. `git grep` the docs for drift.
  5. Commit with `Closes #N`, push, open the PR.
  6. File any out-of-scope half as an issue.
- **Split recipe, substantive-line diff, Dependabot triage:** see `docs/handoffs/2026-10-16T202752Z.md`.
- **Driving a real `#[tauri::command]` in a test:** make it generic over `R: tauri::Runtime`, then call it with `tauri::test::mock_app()` + `app.manage(AppState::new(..))` + `app.state()`. See `commands/voice/tests.rs::app_with_text_session`. A command taking only `tauri::State` needs no generic.
- **Migration that changes an existing FK:** follow v9 (`pragma_foreign_key_list` guard + a create / copy / drop / rename tx).
- **Session start:** check `git status` first, and read `NEXT_SESSION.md` AFTER `git pull`.


## Exact commands needed to resume

```bash
cd /Users/hherb/src/primer && git status --short && git checkout main && git pull --ff-only && git log --oneline -8 && gh pr list --state open
# Open at close: feat/voice-stop-clears-speaker (this session's PR). If not merged yet: git checkout feat/voice-stop-clears-speaker
S=/private/tmp/primer-scratch; mkdir -p "$S"   # or the session's scratchpad dir

# === Oversized-file sweep + inline-test detector (re-verify EVERY session) ===
cd /Users/hherb/src/primer/src
find crates -name '*.rs' -not -path '*/vendor/*' -not -name 'tests.rs' | xargs wc -l | awk '$1>500 && $2!="total"' | sort -rn
for f in $(find crates -name '*.rs' -not -path '*/vendor/*' -not -name 'tests.rs' | xargs wc -l | awk '$1>500 && $2!="total"{print $2}'); do \
  awk '/#\[cfg\(test\)\]/{ln=NR} ln && NR==ln+1 && /^[[:space:]]*mod .*\{/{print FILENAME" inline mod @"NR}' "$f"; done

# === #325 stage 4: a Stop silences the speaker (this session) ===
~/.cargo/bin/cargo test -p primer-speech --features voice-loop --lib -- clears_the_speaker does_not_clear_the_speaker   # 5 tests
~/.cargo/bin/cargo test -p primer-speech --features cpal --lib discard_if_requested                                   # 1 test
~/.cargo/bin/cargo test -p primer-speech --features voice-loop --lib stream_tests                                     # 18 tests
# If a speech build fails with "'math.h' file not found": ~/.cargo/bin/cargo clean -p espeak-rs-sys

# === Lifecycle saves counted (#496) ===
~/.cargo/bin/cargo test -p primer-pedagogy --lib lifecycle_tests   # 21 tests (+3: refused_lifecycle_*, a_good_close_save_ends_the_streak)

# === Summary refresh last (#494) ===
~/.cargo/bin/cargo test -p primer-pedagogy --lib dropped_turn_tests   # 5 tests

# === Jinja chat-template fallback (#492) ===
~/.cargo/bin/cargo test -p primer-inference --lib -- chat_template generic_chat_template   # 17 tests
~/.cargo/bin/cargo test -p primer-inference --features qnn --lib chat_template              # 19 (qnn adds two matching tests)
G4=/Users/hherb/.ollama/models/blobs/sha256-e8b6a059ba86947a44ace84d6e5679795bc41862c25c30513142588f0e9dba1d   # gemma4:e4b-it-qat; or: ollama show --modelfile gemma4:e4b-it-qat | awk '/^FROM \//{print $2; exit}'
PRIMER_LLAMACPP_TEST_GGUF=$G4 PRIMER_LLAMACPP_EXPECT_PREPEND_BOS=false ~/.cargo/bin/cargo test --release -p primer-inference --features llamacpp-metal --test llamacpp_smoke -- --ignored --nocapture 2>&1 | grep -E 'model said|bos decision|test result'   # 2 passed

# === #490 regression checks ===
~/.cargo/bin/cargo clean -p llama-cpp-sys-2 && ~/.cargo/bin/cargo clippy -p primer-inference --features llamacpp --all-targets -- -D warnings   # no OpenSSL setting needed
G=$(ollama show --modelfile granite4.1:3b-q5_K_M | awk '/^FROM \//{print $2}')
PRIMER_LLAMACPP_TEST_GGUF=$G ~/.cargo/bin/cargo test --release -p primer-inference --features llamacpp-metal --test llamacpp_smoke -- --ignored --nocapture 2>&1 | grep -E 'model said|bos decision|test result'   # 2 passed, in parallel
~/.cargo/bin/cargo run --release -p primer-inference --example llamacpp_bench --features llamacpp-metal -- --model $G --duration-secs 30 2>&1 | grep -A3 '==='   # 0 degenerate

# === #488 (#486) regression checks ===
~/.cargo/bin/cargo test -p primer-speech --lib decode_confidence                                         # 6 tests
PRIMER_WHISPER_MODEL_MULTILINGUAL=~/.cache/primer/models/whisper/ggml-small.bin \
  ~/.cargo/bin/cargo test --release -p primer-speech --features whisper --test whisper_stream_reuse -- --ignored noise_yields   # 1 test

# === #484 / #485 regression checks ===
~/.cargo/bin/cargo test -p primer-speech --features voice-loop --lib noise_transcript                    # #484: 10 tests
~/.cargo/bin/cargo test -p primer-speech --features macos-native --lib macos::stt                        # #485: 2 tests
(cd $S && say -v Samantha -o a.aiff "The sky is blue." && say -v Samantha -o b.aiff "My favourite animal is a giraffe because it has a very long neck." && for f in a b; do afconvert -f WAVE -d LEI16@16000 -c 1 $f.aiff $f.wav; done)
PRIMER_WHISPER_MODEL=~/.cache/primer/models/whisper/ggml-small.en.bin PRIMER_WHISPER_AUDIO_A=$S/a.wav PRIMER_WHISPER_AUDIO_B=$S/b.wav \
  ~/.cargo/bin/cargo test -p primer-speech --features whisper --test whisper_stream_reuse -- --include-ignored   # 13 tests after #488 (12 on main before it); the #486 test no-ops without PRIMER_WHISPER_MODEL_MULTILINGUAL

# === #480-#482 regression checks ===
~/.cargo/bin/cargo test -p primer-pedagogy --lib dropped_turn_tests                                      # #480: 3 tests
awk '/^name = "(tauri|glib)"$/{n=$3; getline; print n, $3}' Cargo.lock                                   # #481: tauri 2.13.1, one glib 0.22.x
(cd crates/primer-gui && NDK_HOME=~/Library/Android/sdk/ndk/29.0.14206865 ~/.cargo/bin/cargo-tauri android build --apk --debug --target aarch64 -- --no-default-features 2>&1 | tail -3)   # #481: "Finished 1 APK"
(cd crates/primer-gui/gen/android && ./gradlew :app:compileArm64DebugKotlin --console=plain | grep BUILD)   # #481: run after the APK build, which regenerates generated/*.kt
~/Library/Android/sdk/build-tools/36.1.0/aapt2 dump xmltree --file AndroidManifest.xml crates/primer-gui/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk | grep extractNativeLibs   # #481: expect =true
~/.cargo/bin/cargo test -p primer-gui --features speech --lib voice::download                            # #482: 22 tests

# === #473-#477 regression checks ===
~/.cargo/bin/cargo test -p primer-pedagogy --lib keeps_refusing                                          # #473/#474: 2 tests
~/.cargo/bin/cargo test -p primer-cli -- ctrl_c the_session_is_closed                                    # #475: 3 tests
~/.cargo/bin/cargo test -p primer-speech --features voice-loop --lib borrowed_loop_returns              # #475
~/.cargo/bin/cargo test -p primer-extractor -p primer-comprehension never_returns                       # #476: 2 tests
~/.cargo/bin/cargo test -p primer-gui --lib -- continues_the_open_session no_session_to_continue        # #477: 2 tests

# === #467 / #468 regression checks ===
~/.cargo/bin/cargo test -p primer-cli the_session_is_closed                                             # #467
rm -f $S/s.db; printf 'why is the sky blue\n' | PRIMER_SEED_DIR=/Users/hherb/src/primer/data/seed ./target/debug/primer --backend stub --embedder-backend none --session-db $S/s.db >/dev/null 2>&1; sqlite3 $S/s.db "select sum(ended_at is not null) from sessions"   # #467: expect 1 (build first: cargo build --bin primer)
~/.cargo/bin/cargo test -p primer-engine --lib subsystem_failure_notice                                 # #468 (passes without it too; #468 adds the session-store wording)

# === #461-#464 regression checks ===
~/.cargo/bin/cargo check --workspace --all-targets 2>&1 | grep -A2 'unused dependency'   # #461: expect empty
for f in "" speech qnn llamacpp macos-native "speech,macos-native" "speech,macos-native-26" "speech,supertonic"; do echo "== $f"; ~/.cargo/bin/cargo clippy -p primer-cli ${f:+--features} ${f:+$f} --all-targets -- -D warnings 2>&1 | grep -E '^error'; done
~/.cargo/bin/cargo clippy -p primer-cli --no-default-features --all-targets -- -D warnings
~/.cargo/bin/cargo test -p primer-extractor -p primer-comprehension --lib -- wrong_shape depth_names   # #462
~/.cargo/bin/cargo test -p primer-cli both_lines_are_reported_once                                      # #463
~/.cargo/bin/cargo test -p primer-gui --lib voice_turn_index_contract                                   # #464: 8 tests

# === #450 / #451 / #452 regression checks ===
~/.cargo/bin/cargo clean -p llama-cpp-sys-2 && ~/.cargo/bin/cargo clippy -p primer-inference --features llamacpp --all-targets -- -D warnings   # #450: no env var needed
for f in "" speech android-native; do ~/.cargo/bin/cargo test -p primer-gui ${f:+--features} ${f:+$f} --lib -- voice_turn_index_contract subsystem_notice_contract keeps_failing voice::responder voice::observer 2>&1 | grep '^test result'; done
~/.cargo/bin/cargo test -p primer-core --lib subsystem
~/.cargo/bin/cargo test -p primer-classifier -p primer-extractor -p primer-comprehension --lib streak
~/.cargo/bin/cargo test -p primer-pedagogy --lib -- at_failure_streak keeps_failing reported_by_name cut_off_at_its_timeout
for f in speech android-native; do ~/.cargo/bin/cargo test -p primer-gui $([ $f = android-native ] && echo --no-default-features) --features $f --lib voice 2>&1 | grep '^test result'; done   # the CI steps: 77 / 32
~/.cargo/bin/cargo test -p primer-engine --lib subsystem_failure_notice
~/.cargo/bin/cargo test -p primer-cli subsystem_notice_line

# === #438 / #440 / #443 regression checks ===
~/.cargo/bin/cargo test -p primer-pedagogy --lib -- hindi factual_suffixes legacy_identifier last_secondary_served
~/.cargo/bin/cargo test -p primer-classifier --lib identifier_names_backend_and_model
~/.cargo/bin/cargo test -p primer-inference --lib the_slot_names
~/.cargo/bin/cargo test -p primer-core --lib gen_params
~/.cargo/bin/cargo test -p primer-gui --lib -- served_by read_signals
~/.cargo/bin/cargo test -p primer-cli served_by_note

# === #434 / #435 / #436 regression checks ===
~/.cargo/bin/cargo test -p primer-engine --lib -- knowledge:: build_main_backend
~/.cargo/bin/cargo test -p primer-knowledge --lib snapshot_db
for f in "" speech qnn llamacpp "speech,macos-native" "speech,macos-native-26"; do echo "== $f"; ~/.cargo/bin/cargo clippy -p primer-cli ${f:+--features} ${f:+$f} --all-targets -- -D warnings 2>&1 | grep -E '^error'; done

# === #424-#427, #431, #432: voice loop on every speech arm (stream_tests needs tokio test-util, already a dev-dep) ===
for f in voice-loop voice-loop,silero,cpal,macos-native voice-loop,silero,cpal,macos-native-26 android-native,voice-loop voice-loop,silero,whisper,piper,cpal,supertonic; do \
  echo "== $f"; ~/.cargo/bin/cargo test -p primer-speech --features $f 2>&1 | grep -E 'FAILED|panicked|^error'; done
~/.cargo/bin/cargo test -p primer-speech --features voice-loop --lib -- stream_tests stale_cancel cancel_during speak_pushes tts_phrases phrase_split tts_error
~/.cargo/bin/cargo test -p primer-speech --features android-native --lib -- android::tts
# === #421: voice stop abort (speech + android-native arms) ===
~/.cargo/bin/cargo test -p primer-gui --features speech --lib -- join_or_abort aborting_a_wrapper
~/.cargo/bin/cargo test -p primer-gui --features android-native --lib -- join_or_abort aborting_a_wrapper
# === #415: whisper path with the vendored bindgen 0.72.1 ===
~/.cargo/bin/cargo clippy -p primer-cli --features speech --all-targets -- -D warnings
# === #410 regression checks ===
~/.cargo/bin/cargo test -p primer-inference --lib -- fallback router failover_leg_cap
~/.cargo/bin/cargo test -p primer-core --lib -- retry gen_params
# === #409: qnn arm (host + android; NDK env for ring) ===
~/.cargo/bin/cargo test -p primer-inference --features qnn 2>&1 | grep '^test result'
B=~/Library/Android/sdk/ndk/29.0.14206865/toolchains/llvm/prebuilt/darwin-x86_64/bin; CC_aarch64_linux_android=$B/aarch64-linux-android24-clang AR_aarch64_linux_android=$B/llvm-ar CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$B/aarch64-linux-android24-clang ~/.cargo/bin/cargo clippy -p primer-inference --features qnn --target aarch64-linux-android --all-targets -- -D warnings

actionlint .github/workflows/ci.yml   # after any workflow edit

# === Pick the next bug ===
gh issue list --state open --limit 40

# === Standard workspace gate (one cargo pass at a time; run the test pass in the background) ===
~/.cargo/bin/cargo test --workspace > $S/ws.log 2>&1; grep -E 'test result: FAILED|^error|over 60' $S/ws.log  # expect empty
~/.cargo/bin/cargo clippy --workspace --all-targets -- -D warnings
~/.cargo/bin/cargo clippy -p primer-gui --features speech --all-targets -- -D warnings
~/.cargo/bin/cargo clippy -p primer-gui --features android-native --all-targets -- -D warnings
~/.cargo/bin/cargo clippy -p primer-kb-load --features fastembed --all-targets -- -D warnings
~/.cargo/bin/cargo fmt --all -- --check
~/.cargo/bin/cargo test -p primer-kb-load --features fastembed --test off_topic_gate --test retrieval_quality_hybrid --test retrieval_quality_hybrid_de

# === Rustdoc gate (CI-enforced); feature arms mirror ci.yml ===
RUSTDOCFLAGS="-D warnings" ~/.cargo/bin/cargo doc --workspace --no-deps --document-private-items
for spec in "-p primer-speech --features voice-loop,silero,whisper,piper,cpal,supertonic" "-p primer-speech --features android-native" "-p primer-speech --features voice-loop,android-native" \
  "-p primer-inference --features qnn" "-p primer-inference --features llamacpp" "-p primer-gui --features speech" "-p primer-gui --features android-native" \
  "-p primer-cli --features speech" "-p primer-speech --features voice-loop,silero,cpal,macos-native" "-p primer-speech --features voice-loop,silero,cpal,macos-native-26"; do \
  RUSTDOCFLAGS="-D warnings" ~/.cargo/bin/cargo doc ${=spec} --no-deps --document-private-items >/dev/null 2>&1; echo "$spec exit=$?"; done
```

## Reporting back

- **This session:** in voice mode, pressing Stop (or Esc, or ending voice mode, or Ctrl+C in the terminal) now silences the Primer at once. Before, it finished speaking whatever was already queued, up to five seconds, and in two cases the press did nothing at all: after the last sentence was queued, and during a short reply.
- **To merge:** this session's PR. Nothing else is open.
- **Needed from you:** listen to it once (item 3, "Stop silences at once"). Everything so far is tested with mocks only.
