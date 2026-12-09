# Primer — Next Session Brief

**Audience:** future Claude Code session continuing work on this repo.
**Last updated:** 2026-12-09 (UTC).

**Open PRs:**
1. **#438** (`fix/hindi-factual-suffixes-315`, against `main`): closes #315.
2. **#439** (`deps/cookie-0.18.3`, against `main`): Dependabot alert 18, lock file only.
3. **#440** (`fix/classifier-id-format-316`, against `main`): closes #316.
4. **#443** (`feat/served-by-signal-352`, **stacked on #440**): #352 item 1. The issue stays open for item 4. Merge #440 first; GitHub then retargets #443 to `main`.

Plus the docs PR #444 (`docs/next-session-2026-12-09`, from `main`) with this brief.

**Since the last brief:**
- **#434, #435, #436 and the docs PR #437 are merged** (`main` at `280299e`). #406 is CLOSED.
- **The sweep and inline-test detector showed nothing new at session start.**
- **Owner decisions taken this session:**
  - **#352 item 1** = a pill on every reply the secondary backend served (failover or router choice). The CLI prints one `Note:` line each time the serving backend changes.
  - **#316** = new id format for new rows, resume reads both formats, no schema change.
- **Issues filed:** #441 (voice-mode reply bubbles carry the wrong turn index) and #442 (the `llamacpp` feature does not build locally with Homebrew OpenSSL 4.x).

## What we shipped this session

> SHAs are branch-tip commits as pushed; squash-merge gives new ones on `main`.

### #438 — `5f73670`: sentence-final Hindi factual questions get a direct answer (closes #315)
- **Bug:** Hindi is verb-final, so a child's factual question usually *ends* with the question phrase ("सूरज क्या है"). The pack's `factual_prefixes` only matched the rarer inverted form, so most Hindi factual questions never routed to `DirectAnswer`.
- **Fix:**
  - **New optional pack key** `factual_suffixes` in `[question_detection]` (`#[serde(default)]`, so the other packs need no edit), and a new required trait method `PromptPack::factual_suffixes()`.
  - **New matcher** `matches_closer` in `prompt_builder/intent.rs`: it lowercases the text, trims trailing whitespace, ASCII punctuation and the danda (`।`), then checks `ends_with`. `is_factual_question_with_pack` is now "opener **or** closer".
  - **`hi.toml` ships 15 suffixes** (` क्या है`, ` कैसे काम करता है`, ` कहाँ है`, ` कौन है` and their gender/number forms). The prefixes stay, because the inverted form still works.
  - **Size:** three copies of an unescape loop in `toml_pack.rs` became one `render::unescape_all`, which keeps the file at 481 lines.
- **Tests:** 3 new (matcher on Hindi phrases, the end-to-end `DirectAnswer` route, and `only_the_hindi_pack_ships_factual_suffixes`). 221 `primer-pedagogy` tests pass.
- **Docs:** the `decide_intent` test counts are now 41 / 72 in CLAUDE.md, ROADMAP.md and `docs/devel/03-inference-and-pedagogy.md`.

### #439 — `1e0e458`: cookie 0.18.1 → 0.18.3 (Dependabot alert 18)
- **Lock file only** (`cargo update -p cookie --precise 0.18.3`). `cookie` is a transitive dependency of tauri/wry; the advisory does not apply to how the app uses it.
- **Checked:** `cargo test -p primer-gui` (259 pass).

### #440 — `42b9aae`: the engagement classifier's id names the backend; old rows stay readable (closes #316)
- **Bug:** the engagement classifier stored `llm:<model>` while the extractor and comprehension classifier stored `llm:<backend>:<model>`. Two backends serving the same model name were indistinguishable in `turn_classifications`.
- **Fix:**
  - **New rows** get `llm:<backend>:<model>` (`LlmEngagementClassifier::identifier`).
  - **Old rows stay readable:** a new trait default `EngagementClassifier::legacy_identifier() -> Option<&str>` (`None` by default; the LLM classifier returns `llm:<model>`). On resume, `DialogueManager::load_assessment_history` reads the current-id rows first and, when there are fewer than `history_depth`, fills up with legacy-id rows placed before them.
  - **No schema change** and no rewrite of stored rows.
- **Tests:** `identifier_names_backend_and_model` (classifier) and `resume_session_rehydrates_rows_stored_under_the_legacy_identifier` (DM). The id assertions in `primer-engine` and `primer-gui` wiring tests were updated.
- **Mutation-checked:** removing the legacy read fails the resume test.

### #443 — `9351b16` + `1b57211`: every reply the secondary backend served is marked (#352 item 1)
- **Bug:** when a `FallbackBackend` or `RouterBackend` served a turn from its secondary leg, only a `tracing::warn!` said so. With a dead local server, every turn went to the cloud while the GUI still showed the local backend.
- **Fix, bottom up:**
  - **`primer-core`:** `ServedBySlot` (an `Arc<Mutex<Option<String>>>` with `record` / `clear` / `get`) and a new `GenerationParams.secondary_served: Option<ServedBySlot>` (`#[serde(skip)]`). `GenerationParams::report_secondary_served(name)` writes to the slot when one is set.
  - **`primer-inference`:** `FallbackBackend` reports after a successful failover; `RouterBackend` reports through a new `serving(leg, stream, params)` helper whenever the secondary leg serves.
  - **`primer-pedagogy`:** the `DialogueManager` owns one slot, passes it on the main inference call only, and clears it before each attempt, on a failed turn, and on `resume_session`. `last_secondary_served() -> Option<String>` reads it.
  - **GUI:** `TurnSignals.served_by`. After `primer://turn_complete` and `primer://voice/response_complete`, `app.js` marks the row that just finished streaming with a `via <backend>` pill (`markServedBy`, idempotent).
  - **CLI:** the pure `served_by_note(before, now)` prints one `Note:` line on stderr when the serving backend changes, in either direction.
- **Tests:** 3 slot tests in `primer-core`; one per decorator; `last_secondary_served_follows_the_leg_that_served_each_reply` (DM); `read_signals_names_the_fallback_backend_that_served_the_reply` (GUI, an ollama primary at `http://127.0.0.1:1` plus a stub fallback); the `served_by_contract.rs` JS contract test; `served_by_note` (CLI).
- **Mutation-checked:** both clearing points in the DM.
- **Smoke run on the real binary:** three fallback turns print the note exactly once; a plain run prints none.
- **Not done:** see the risks below. #352 item 4 is untouched.

### Final-check follow-ups (pushed to each PR after review)
- **#438 — `3204e3b`:**
  - A confusion opener now wins over a factual suffix. "मुझे नहीं पता कि यह क्या है" ("I don't know what this is") gets scaffolding again, as on `main`.
  - The trim also drops `॥`, `…` and `？`.
  - The anusvara spelling `कहां` is listed next to `कहाँ`.
  - The loader rejects a `factual_suffixes` entry that has no leading space.
  - A stale 40/68 count in `docs/devel/08-testing-and-debugging.md` is corrected.
  - 222 `primer-pedagogy` tests pass. The `prompt_builder` counts stay 41/72.
- **#440 — `ad8512d`:**
  - A cap test: the legacy fill keeps only the newest rows that fit the window, and is skipped once the window is full. Mutation-checked.
  - Doc fixes: cloud ids read `llm:cloud-anthropic:<model>`, and a stale resume comment is updated.
- **#443 — `660f67e`:**
  - #440's branch is merged in.
  - When every tier truncates and the recorded text is an earlier attempt's partial, the mark now follows that attempt. TDD; the new test also pins the per-attempt clear.
  - Doc and comment fixes, in `last_secondary_served`, README and `app.js`.
- **#439:** no findings.

### Checks run
- **#438:** `cargo test -p primer-pedagogy`; clippy, rustdoc, fmt.
- **#440:** tests on `primer-classifier`, `primer-pedagogy`, `primer-engine`, `primer-gui`.
- **#443:**
  - `cargo test --workspace` before the rebase: 1561 pass, 0 fail.
  - After the rebase onto #440: 1084 pass across the 7 touched crates; workspace clippy and fmt clean.
  - Clippy feature arms: `primer-inference` `qnn` and `llamacpp` (with the #442 workaround), `primer-gui` `speech` and `android-native`, `primer-cli` `speech`.
  - Rustdoc on the 5 crates with new docs.
- **Not run locally:** the Android cross-compile (CI runs it).
- **CI at close:** all checks green on #438, #439, #440 and #443 (#443 re-ran after the retarget onto #440's branch).

### Per-session sweep
- **Inline-test detector:** clean.
- **Oversized production files:** `primer-speech/src/macos/stt.rs` 504, `primer-inference/src/cloud.rs` 503. Unchanged.

## What's next (concrete acceptance criteria)

### 0. Owner review/merge: #440, then #443; #438 and #439 in any order; then the docs PR
- **Acceptance:** CI green on each. After the merges, `gh issue view 315 --json state` and `gh issue view 316 --json state` show CLOSED. #352 stays open for item 4.
- **Order:** #443 is stacked on #440. After #440 is squash-merged, GitHub retargets #443 to `main`; check `gh pr view 443 --json mergeable,baseRefName`. If it conflicts: `git rebase --onto origin/main fix/classifier-id-format-316 feat/served-by-signal-352`, then `git push --force-with-lease`.
- **Overlaps:** #438, #440 and #443 all edit CLAUDE.md. #440 and #443 edit the same bullet (the fallback one), which the stacking already handles; #438 edits two other bullets. #438 and #443 both edit ROADMAP.md, on different lines.

### 1. Sweep + inline-test detector: re-run EVERY session
Commands are in the resume block.

### 2. See #443's pill in a real webview (owner)
- **Text mode:** `cargo run -p primer-gui`, then Settings → Inference backend: Ollama with server URL `http://127.0.0.1:1`, Fallback backend `stub`. Start a session and send two messages. Each reply bubble should carry a small `via …` pill.
- **Voice mode** (`--features speech`): the same config. The reply bubble should get the pill, and the bubble should stop looking "in progress" when the reply ends (the voice listener now finalises it; see the risks).
- **CLI:** `cargo run --bin primer -- --backend ollama --model x --ollama-url http://127.0.0.1:1 --fallback-backend stub --embedder-backend none --no-persist` prints one `Note:` line on the first reply and none after.

### 3. Hear #427 (+ #431, #432) on real hardware (owner)
- **Desktop:** `cargo run -p primer-gui --features speech` → Voice mode → ask a two-sentence question. The first sentence should start ~1.2 s after you stop, while the bubble is still filling. Press Stop mid-reply: speech stops after the current phrase, and the next question still gets an answer (#423).
- **Also check:** "bye" ends voice mode with no reply. macOS-native CLI: still faster to first audio.
- **#431:** a reply with a blank line between paragraphs should pause there instead of running on.
- **#432:** mock coverage only (`tts_error_in_a_whole_reply_speak_reports_the_exit`). There is no easy on-device trigger: Piper loads the voice into memory at start, so changing the path or deleting the file mid-session never fails a running loop. If a real TTS error ever happens, the UI should leave voice mode with "Voice mode ended (error)".
- **Tune `MIN_THINK_HOLD`** (1.2 s) and `STREAM_TAIL_FLUSH_IDLE` (300 ms) if needed.
- **Android (#260 checklist):** per-phrase speak + session-held `speaking` flag.

### 4. Bugs filed this session (host-completable; TDD each)
- **#441: voice-mode reply bubbles carry the voice loop's 0-based counter in `data-turn-index`,** not the session turn index, so click-to-scroll from the sidebar's turn list lands on the wrong bubble.
  - **Acceptance:** `primer://voice/response_complete` carries the true session indices, the bubbles use them, and a contract test pins it.
- **#442: `--features llamacpp` does not build on macOS with Homebrew OpenSSL 4.x** (llama.cpp's bundled cpp-httplib fails to compile against it).
  - **Decide first:** document the workaround, set `CMAKE_DISABLE_FIND_PACKAGE_OpenSSL=ON` in `.cargo/config.toml` `[env]`, or bump `llama-cpp-2`.
  - **Acceptance:** `cargo clippy -p primer-inference --features llamacpp --all-targets -- -D warnings` passes on this machine with no extra environment variable, or the README says which variable to set.

### 5. #352 item 4: an overridden subsystem's runtime failures are log-only
- **The issue's text:** a subsystem override pointing at a dead server (`--classifier-backend ollama --classifier-model x` with ollama not running) builds fine, then soft-fails on every turn with only a `tracing::warn!`. Engagement, concepts and comprehension silently stop being recorded.
- **Earlier briefs described item 4 wrongly** as "mislabelled classifier rows from before #363". That is a separate carried risk, not part of #352.
- **Design note first.** Two options from the issue: reuse the per-turn signal (#443's `TurnSignals` is the obvious carrier), or count consecutive soft-fails and show a notice past a threshold (the threshold goes in `primer_core::consts`).
- **Acceptance:** a GUI session whose classifier points at a dead server shows a visible notice within a few turns, and the CLI prints a `Warning:`; a single transient failure shows nothing.

### 6. Optional follow-ups to #443 (owner call)
- **CLI `--speech`:** the voice loop prints no note when the secondary serves.
- **Pills are not persisted:** a resumed session shows no pills on old replies. Persisting needs a per-turn column (a lookup table, per the schema rule).
- **`cloud-preferred` mode** puts a pill on every reply. If that is noise, mark only replies the *non-preferred* leg served.

### 7. #325 stage 4 (optional): `clear_speaker` hook
- `LoopBackends` gets an optional `clear_speaker` that empties the ringbuf, so a Stop silences at once.
- **Acceptance:** a mock test where a cancel between phrases calls `clear_speaker` before the drain hook. Owner call after item 3.

### 8. Manual first-run GUI check for PR #396 (owner)
`mv ~/.primer/kb ~/.primer/kb.bak`, launch the GUI, Start new → Save & start; the button should count "… 0 / 91" upward.

### 9. Production-code splits (owner-approved lane, all feature-gated, so dual-verify)
- `stt.rs` (504) and `cloud.rs` (503) are marginal; split only if an edit grows them.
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
- **#260:** Android-voice on-device acceptance. Also check that a denied mic keeps the text session (#369), that a stop which times out (#421) leaves the next session's recognizer alive, and the #426/#427 per-phrase speak.
- **#192:** macOS-native STT + injected TTS smoke.
- **#170 Stages B, E and F:** the OpenRAIL-M disclosure ships before any default flip.
- **Whisper reuse ignored test (owner, from PR #262):** run `reused_stream_does_not_bleed_prior_utterance` in `primer-speech/tests/whisper_stream_reuse.rs` with real audio.
- **#135:** glib (blocked on Tauri 3).
- **Other:** QNN token stability, NPU tuning, latency-routing calibration.

## Open decisions / risks

### This session (#438, #439, #440, #443)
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
- **#443: the pill marks "the row that just finished streaming", not a turn index,** because voice-mode rows carry the wrong index (#441). If #441 is fixed, an index lookup becomes possible but is not needed.
- **#443: the pill shows the secondary's `name()`,** which for some backends is a kind and for others includes the model.
- **#443: under `cloud-preferred`, every reply gets a pill** (the secondary serves by design).
- **#443: pills are not persisted** and the CLI `--speech` loop prints nothing (item 6).
- **#443: subsystem calls never set the slot,** so a classifier call that fails over is not reported. That is #352 item 4's territory.
- **#443: `GenerationParams` gained a non-serialised field.** Every full struct literal needed `secondary_served: None`; prefer `..Default::default()` in new code.
- **#442: local `llamacpp` builds need a workaround** until it is fixed: `cargo clean -p llama-cpp-sys-2`, then prefix the cargo command with `CMAKE_DISABLE_FIND_PACKAGE_OpenSSL=ON`. CI is unaffected.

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
- **Neither PR has been heard on real audio** (item 2).

### From #424–#427 (merged)
- **None of #425–#427 has been heard on real audio.** All checks are mock/stub-driven (item 2).
- **#427: the hold is measured from the start of each LLM attempt** (just after STT finalize), not from the VAD `SpeechEnd`. With Whisper's finalize latency the effective silence before speech is a bit over 1.2 s.
- **#427: a Stop mid-reply lets the ringbuf play out** (stage 4 would fix it). Stop is now checked before every phrase push, so no *further* phrase is synthesised.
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
- **Manual first-run GUI check not run** (item 4 above). Progress is one event per 16-passage batch (~18 s apart on BGE-M3); the restart button's long text may wrap on a narrow modal; voice-mode rebuilds report nothing; the CLI prints only its one-line notice.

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
- **Mislabelled rows from before #363** keep the wrong id. This is not #352 item 4 (see item 5 above).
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

- **Reporting something back from inside a decorator (new, #443):** put a shared out-slot in `GenerationParams` (`ServedBySlot`, `#[serde(skip)]`) that only the caller who cares sets. A getter on the backend would not work: the subsystems share the same wrapped `Arc`, so their calls would overwrite the answer. A field on `TokenChunk` would have touched 39 struct literals across feature-gated crates. Clear the slot before each attempt and on a failed turn, and mutation-check both.
- **Marking the bubble a reply landed in (new, #443):** capture `currentReplyRow()` *before* `finaliseStreamingBubble`, then pass the row to the async sidebar refresh. Do not look the row up by `data-turn-index`: voice-mode rows carry the wrong index (#441).
- **Simulating a failover end to end (new, #443):** an ollama primary at `http://127.0.0.1:1` (connection refused at once) plus `--fallback-backend stub`. It works in a GUI test config and as a CLI smoke run, with no mock server.
- **Stacking a PR after the fact (new):** `git rebase <other-branch>`, resolve, `git push --force-with-lease`, `gh pr edit <N> --base <other-branch>`, and add "merge #X first" to the body. After a conflict in a long single-line bullet (CLAUDE.md), take one side whole and re-apply the other side's sentence with a script; hand-merging the line is error-prone. Check `git diff --check` before `rebase --continue`: a leftover marker makes the continue fail.
- **An optional prompt-pack key (new, #438):** `#[serde(default)]` on the section field means the other packs need no edit. Add a test that pins which packs ship the key (`only_the_hindi_pack_ships_factual_suffixes`), so a future pack adds it on purpose.
- **Changing a stored id format without a migration (new, #440):** add a trait default returning the old id (`legacy_identifier() -> Option<&str>`), and have the one reader that cares query both. Check whether treating the old rows as older is true for every writer; say so in a `shortcut:` comment when it is an assumption.
- **A one-package lock bump (new, #439):** `cargo update -p <crate> --precise <version>`, then `git diff --stat` must show `Cargo.lock` only and one changed package. (The "do not run `cargo update -p`" warning below is about a vendored `[patch]` crate, where it re-resolved unrelated packages.)
- **Rustdoc reads `<word>` in a doc comment as an HTML tag (new):** `"via <backend>"` failed the `-D warnings` gate with "unclosed HTML tag". Put it in backticks.
- **Never use `cargo run` under a scratch `HOME` (new):** rustup then installs the pinned toolchain into the scratch home. Build first, and run the built binary (`src/target/debug/primer`) under the scratch `HOME`; or keep the real `HOME` and pass `--no-persist`.
- **Copying a SQLite file safely (new, #434):** use `VACUUM INTO` on a `SQLITE_OPEN_READ_ONLY` connection (`primer_knowledge::snapshot_db`), not `fs::copy`, which can tear while another process writes. Write into a per-process temp file, then `std::fs::hard_link` it into place: unlike `rename`, a hard link fails if the target exists, so a concurrent winner's open file is never replaced.
- **Splitting a long `async fn` (new, #436):** move each block into a `fn(cli: &Cli) -> Struct`, where the struct's fields have the same names as the old locals, and destructure at the call site (`let Inference { backend, notice, .. } = build_inference(&cli).await;`). The rest of the body needs no edit. Watch for moves out of the owned struct (`cli.session_db` → `.clone()`) and `&cli` → `cli`.
- **A notice for a misconfiguration that still works (new, #435):** keep the rule a pure `fn(..) -> bool` tested on its own, and build the notice only in the `Wrapped` arm, so a real degradation (`FallbackDropped` / `PrimaryUnavailable`) still wins.

- **Reporting a generic loop's `?` exits once (new, #432):** instead of adding a report before every `?`, rename the body (`run_loop_body`), give it `&mut O`, and have the old entry point call it and report on `Err`. Inside the body, pass `observer` (not `&mut observer`) to helpers taking `&mut O`: it reborrows implicitly.
- **A hard boundary that survives a second splitter (new, #431):** when text passes through two splitters (the voice loop's, then each TTS backend's), make the first one's output end in a token the second treats as a hard boundary (`PHRASE_BREAK`), so an unterminated phrase is never re-glued. Test it through `StubTts` (it has its own splitter); a recording mock without one cannot catch it.
- **Paused-clock async tests (new, #427):** `#[tokio::test(start_paused = true)]` (needs tokio `test-util`; `primer-speech` has it as a dev-dependency). A `tokio::time::sleep` in a mock responder, or a `sleep_until` hold in the code under test, auto-advances as soon as every task is idle, so a 1.2 s hold or a 10 s "still generating" sleep costs nothing. Record `tokio::time::Instant::now()` in a mock to assert *when* something happened. Wake the test with a `tokio::sync::Notify` from the mock instead of polling.
- **Stacked PRs (new):** when several PRs edit one file, branch each from the previous one and open it with `gh pr create --base <previous-branch>`. Say "merge in order" in each body. GitHub retargets the next PR to `main` when its base merges (with the squash merges used here, check that the retargeted diff is still clean).
- **One `loop { select! }` instead of nested selects (new, #427):** the old LATENT_THINK had three near-copies of a select for "events open", "events closed", and "spurious event". A loop with `if <cond>` preconditions on arms (`events.recv(), if events_open`, `sleep_until(..), if !ready.is_empty()`) and `Some(d) = rx.recv()` patterns covers every case in one place, and `break <outcome>` gives the loop a value.
- **A shared flag set per call but cleared per call (new, #426):** a guard that clears a shared "busy" flag at the end of *each* call leaves a gap between calls that another task can observe. When the caller makes several calls per logical operation, own the flag for the operation (set on first call, clear in `Drop`). See `AndroidTtsSession`.

- **Vendoring a `-sys` crate for a one-line dep bump (new, #415):**
  1. `cp -R ~/.cargo/registry/src/*/<crate>-<ver> src/vendor/<crate>`.
  2. Edit the normalised `Cargo.toml` (the one cargo reads) and `Cargo.toml.orig`.
  3. Add a `[patch.crates-io]` entry with a rationale comment.
  4. **Do not run `cargo update -p`**: it re-resolved unrelated windows-sys versions. Run `git checkout Cargo.lock`, then `cargo metadata`, to get the minimal lock diff.
- **Proving a CI fix really ran (new):** `gh run view --job <id> --log | grep -E 'Image:|Compiling <crate>'`. It confirms both the runner image and that the crate was built fresh rather than restored from cache.

- **Per-call knobs a decorator sets on its legs (new):** add an `Option` field to `GenerationParams` (`#[serde(default)]`) and a method that returns a modified copy (`for_failover_leg`). Don't rebuild backends with different settings: the router's leg order changes per turn. Each decorator mock records `params.<field>` in a `Mutex<Vec<_>>`; clone the `Arc` before handing it to the decorator, so the test can still read it.
- **Counting retries over real HTTP (new):** `test_http::serve_503_counting()` answers every request with 503 and counts them, and `requests_until_pre_stream_error(|url| Backend::new(url, …), &params)` wraps it. Assert on request counts, not elapsed time.
- **Local Android cross-clippy (new):** `ring`'s build script needs the NDK C compiler. Set `CC_aarch64_linux_android`, `AR_aarch64_linux_android` and `CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER` from `~/Library/Android/sdk/ndk/29.*/toolchains/llvm/prebuilt/darwin-x86_64/bin` (command in the resume block).
- **One helper for a sequence both binaries repeat (new):** when the CLI's monolithic `async_main` copies a GUI construction step, move the step into `primer-engine` and test it there (#402's `open_prepared_kb`, #407's `build_served_subsystems`). The CLI then has nothing left to get wrong.
- **CI gates that skip a required job must fail open (new):** a job skipped because a `needs:` job failed counts as passing. Use `!cancelled() && (needs.X.result != 'success' || …)` so a broken filter runs everything.
- **Proving an `Arc` is shared, not rebuilt (new):** when an id can't tell a clone from a fresh build, hand in a test double whose output no real backend could produce (canned engagement JSON), and assert the consumer returns it. See `CannedAssessmentBackend` in `primer-engine/src/wiring/classifier_construction_tests.rs`.
- **Warn-only branches (new):** pull the condition into a pure `fn … -> Option<&'static str>` reason and test that, instead of capturing `tracing` output. See #403's `stub_ignores_model`.
- **Startup hints from progress callbacks (new):** instead of pre-checking state to guess whether a slow step will run, print from the step's own progress callback on its first `(0, total > 0)` call. #402's CLI embed hint was the example.
- **Python edit guards: assert per replacement, not a total count (new):** a file-wide `s.count(', None)')` also matched an unrelated earlier line and aborted the write. Use a `sub(a, b)` helper that asserts `s.count(a) == 1` for each edit.
- **Diacritic-insensitive matching (new):** `unicode_normalization::{UnicodeNormalization, char::is_combining_mark}`: `s.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase)` reproduces FTS5 `unicode61` folding. It does not fold `ß`.
- **Syncing derived rows against a source of truth (new):** before adding a hash column + schema bump, check whether the stored row already holds what you would hash. #392 compared stored `(source, text)` directly. Deleting from an external-content FTS5 table needs the old values: `INSERT INTO t(t, rowid, …) VALUES('delete', rowid, …)` (`LocaleSql::delete_fts`).
- **Splitting a lib.rs by byte offsets (new):** slice the file at two unique doc-comment anchors in Python, write the pieces to new files with their own `use` lines, add `mod x; pub use x::*;`, then `cargo build` to find the stale imports. Compare test counts with `git stash -u` / `stash pop`.
- **Progress from a long Rust step to the webview (new):** pass `&mut (dyn FnMut(..) + Send)` down the call chain (it keeps the Tauri command future `Send`). The command closes over `&AppHandle<R>` and calls `app.emit(CONST, payload)`. Test it with `tauri::test::mock_app()` + `app.listen(CONST, ..)`, then call the generic command with `app.handle().clone(), app.state()`. Rust listeners fire synchronously, so assert straight after the `await`.
- **Smoke-running the real CLI without touching the owner's home (new):** build first and run the built binary, never `cargo run` (see above). Make a scratch `HOME`, symlink `~/Library/Caches/primer` into `$HOME/Library/Caches/primer` (so BGE-M3 isn't re-downloaded: `dirs::cache_dir` follows `$HOME`), and set `PRIMER_SEED_DIR=/Users/hherb/src/primer/data/seed`. A directly-run binary has no `CARGO_MANIFEST_DIR`, so without it seed discovery finds nothing. Grep `RUST_LOG=primer=info,primer_kb_load=info,primer::retrieval=debug` for `ready` / `reembedding` / `gate`.
- **GUI tests must not use the default embedder (new):** `GuiConfig::default()` picks fastembed on a default build, and since #394 a session build then embeds the whole corpus (~100 s per test). Set `cfg.embedder.kind = "none"` in any test config that builds a session, or use a `StubEmbedder` when the KB is under test (`stage_tests.rs::knowledge_base_with_embedder_*`). A `primer-gui` test run over ~10 s is the symptom.
- **Old-behaviour baseline for the stopword filter (new):** open a KB under `Locale::Hindi` (empty list) and `load_jsonl` the EN seed files into it. That gives the pre-#386 ranking side by side with the filtered one in a single probe run.
- **Before/after sweep numbers (new):** `git stash -u` → run the `#[ignore]`'d sweep → `git stash pop`. To see which `KNOWN_FAILING_*` entries now pass, empty the list temporarily (perl), run `retrieval_quality`, then restore from a scratchpad backup.
- **Per-token blame for a leaky query (new):** run each token alone through `kb.retrieve` at the production params. #386's probe showed the very common words ("is", "the", "can") were already under the 0.5 floor, and the leaks came from mid-frequency function words plus content words.
- **Calibrating a retrieval threshold (new):** measure the distribution *before* designing the fix. A throwaway `tests/zz_probe.rs` that embeds every seed passage (read the JSONL, skip `#` comment lines) and prints per-query best cosine + BM25 hit counts answered #307 in one run. The committed version is `off_topic_gate.rs::off_topic_gate_probe`. When the distributions overlap, report the numbers and let the owner pick the trade-off.
- **Struct-literal field additions across the workspace (new):** `git grep -n "HybridParams {"` to list them. A regex keyed on `min_score: …,\n source_filter` also hits `RetrievalParams` literals, so check each match.
- **Driving a real streaming backend end to end (new):** `crate::test_http::serve_once(body)` in `primer-inference` answers one request with `200` + `body` and then closes, with no `Content-Length`. Point `OllamaBackend::new` / `OpenAiCompatBackend::new` / `CloudBackend::new` at the returned URL, then `crate::test_http::collect(stream)`. Use it for any spawn-loop behaviour (EOF, mid-stream error payloads) that buffer-level tests can't reach.
- **Restructuring a big match arm without retyping it (new):** a Python regex that captures the existing blocks and reassembles them, then `cargo fmt`, then verify with `git diff -w` that only the intended lines changed. Assert exactly one match before writing.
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
# Open at close: #438 (#315), #439 (cookie), #440 (#316), #443 (#352 item 1, stacked on #440: merge #440 first), docs PR.
# After merge: gh issue view 315 --json state; gh issue view 316 --json state; gh pr view 443 --json mergeable,baseRefName
S=/private/tmp/primer-scratch; mkdir -p "$S"   # or the session's scratchpad dir

# === Oversized-file sweep + inline-test detector (re-verify EVERY session) ===
cd /Users/hherb/src/primer/src
find crates -name '*.rs' -not -path '*/vendor/*' -not -name 'tests.rs' | xargs wc -l | awk '$1>500 && $2!="total"' | sort -rn
for f in $(find crates -name '*.rs' -not -path '*/vendor/*' -not -name 'tests.rs' | xargs wc -l | awk '$1>500 && $2!="total"{print $2}'); do \
  awk '/#\[cfg\(test\)\]/{ln=NR} ln && NR==ln+1 && /^[[:space:]]*mod .*\{/{print FILENAME" inline mod @"NR}' "$f"; done

# === #438 / #440 / #443 regression checks (the tests exist on main only after those PRs merge) ===
~/.cargo/bin/cargo test -p primer-pedagogy --lib -- hindi factual_suffixes legacy_identifier last_secondary_served
~/.cargo/bin/cargo test -p primer-classifier --lib identifier_names_backend_and_model
~/.cargo/bin/cargo test -p primer-inference --lib the_slot_names
~/.cargo/bin/cargo test -p primer-core --lib gen_params
~/.cargo/bin/cargo test -p primer-gui --lib -- served_by read_signals
~/.cargo/bin/cargo test -p primer-cli served_by_note
# === #442 workaround: llamacpp arm on macOS with Homebrew OpenSSL 4.x ===
~/.cargo/bin/cargo clean -p llama-cpp-sys-2 && CMAKE_DISABLE_FIND_PACKAGE_OpenSSL=ON ~/.cargo/bin/cargo clippy -p primer-inference --features llamacpp --all-targets -- -D warnings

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

- **#438:** in Hindi, a child's "what is …?" question ends with the question words instead of starting with them, so the Primer mostly failed to recognise it as a plain factual question. It now does, and answers directly before asking its own question. The word list still needs a native speaker's review. Closes #315.
- **#439:** a security update for one third-party library. Nothing changes for users.
- **#440:** the record of each engagement reading now says which AI server produced it, not only which model. Readings stored before the change are still used when a session is resumed. Closes #316.
- **#443:** when the backup AI answers instead of the main one, the reply now carries a small "via …" label in the app, and the command-line program prints a one-line note when the serving AI changes. Before, nothing on screen showed it. Part of #352. Nobody has looked at the label in the running app yet.
