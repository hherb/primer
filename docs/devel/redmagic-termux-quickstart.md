# RedMagic 11 — Phase 0 quickstart (Termux)

This guide gets the Primer's Phase 0 text REPL running on a RedMagic 11 Pro
(Snapdragon 8 Elite, 24 GB RAM) inside Termux, end-to-end. Validated
2026-05-26 on a stock device — see "What works, what doesn't" at the end
for the honest current state, including the load-bearing finding that
**on-device CPU inference is too slow for conversational use** and the
phone is dependent on cloud or the NPU backend. (The NPU backend has since
landed, but it runs from the Tauri-Android APK, not from Termux — see
"Phase-implication note" below.)

The companion design lives at [docs/superpowers/specs/2026-05-26-redmagic-termux-port-design.md](../superpowers/specs/2026-05-26-redmagic-termux-port-design.md);
the implementation plan at [docs/superpowers/plans/2026-05-26-redmagic-termux-port.md](../superpowers/plans/2026-05-26-redmagic-termux-port.md).

## Prereqs

- Termux installed **from F-Droid**, not Play Store. The Play Store
  version's package manager has been broken for years.
- Storage permission granted (Android settings → Apps → Termux →
  Permissions, or `termux-setup-storage` after install).
- An Anthropic API key (for the cloud backend smoke — this is the
  recommended Phase 0 setup on RedMagic; see the inference-perf note
  below for why local Ollama is not yet usable).

## Install build prereqs

```bash
pkg update -y && pkg upgrade -y
pkg install -y rust clang make pkg-config openssl-tool git
rustc --version    # expect ≥ 1.100 (the workspace pin in src/rust-toolchain.toml)
```

If pkg's `rustc` is older than 1.100, install rustup so the workspace's
pinned-toolchain file is honored:

```bash
pkg install -y rustup
rustup default stable
rustc --version    # should now be ≥ 1.100
```

Grant Termux storage access if you haven't already:

```bash
termux-setup-storage
```

This creates `~/storage/shared/ → /sdcard/`, which you'll want for any
later file transfer off the device (e.g. log capture for the project
maintainers — see "Capturing a session" below).

## Clone and build

```bash
cd ~
git clone https://github.com/hherb/primer.git
cd primer/src     # NB: the workspace root is src/, not the repo root
cargo build --bin primer --no-default-features
```

The build takes a while on first run (lots of dependencies to compile
from source). `cargo build --bin primer` builds only the dependency
graph for the `primer` binary — it does NOT build `primer-gui` (Tauri
desktop), `primer-speech` (the speech feature is off by default), or
`primer-kb-load` as a binary.

> **Why `--no-default-features`:** since this guide was first validated,
> hybrid retrieval became default-on: the default build now includes the
> `embedding` feature (fastembed + ONNX Runtime), whose prebuilt
> aarch64-android runtime download is still device-unverified (see
> "Hybrid retrieval" below). `--no-default-features` gives the BM25-only
> build this guide was validated with, and its `--embedder-backend`
> default is `none`. Every `cargo run` / `cargo test` below carries the
> same flag; drop it and cargo rebuilds with the default features.
> The CI `android-cross-compile` job builds the same way.

> **Empirical surprise:** `cargo test --workspace` did successfully
> compile `primer-gui` to a test binary in our run, despite Tauri 2.x's
> webkit2gtk dep being unix-host-only. Either Termux's repos quietly
> supply a stub or Tauri's test profile links differently from release.
> Either way: more permissive than expected. Don't rely on it — the
> documented path is `--bin primer` only.

## Smoke 1: stub backend (no network, no API key)

```bash
echo "hi" | cargo run --bin primer --no-default-features
```

The Primer responds with a canned Socratic line. This confirms the
binary works end-to-end without any external dependency. Type `quit`
to exit if you start an interactive session.

## Smoke 2: cloud backend (Anthropic) — recommended Phase 0 setup

```bash
echo 'ANTHROPIC_API_KEY=sk-ant-...' >> ~/.primer_env
chmod 600 ~/.primer_env
cd ~/primer/src
cargo run --bin primer --no-default-features -- --backend cloud --name TestChild --age 8
```

This is the load-bearing Phase 0 setup. Sessions persist locally to
`~/.primer/testchild.db` (slug derived from `--name`). The full
auto-seeded knowledge base (91 English passages: the 56 hand-drafted
`seed_passages.en.jsonl` plus the 35-article `wiki_passages.en.jsonl`)
loads at startup, in one transaction. The default log level prints
something like this on stderr:

```
INFO … loading seed corpus into empty knowledge base … files=2
INFO … loaded JSONL into knowledge base inserted=91 replaced=0 pruned=0 skipped=0 …
```

Engagement, concept-extraction, and comprehension classifiers all wire
through to the same cloud backend by default:

```
Engagement classifier: llm:cloud-anthropic:claude-sonnet-4-6
Concept extractor: llm:cloud-anthropic:claude-sonnet-4-6
Comprehension classifier: llm:cloud-anthropic:claude-sonnet-4-6
```

Type `quit` to exit (or press Ctrl+D or Ctrl+C); every exit closes the
session cleanly, so its end time and the last exchange's analysis rows
are saved. A first-run banner explains the persistence path.

### Resume a prior session

```bash
sqlite3 ~/.primer/testchild.db \
    'SELECT id FROM sessions ORDER BY started_at DESC LIMIT 1;'
# Copy the UUID, then:
cargo run --bin primer --no-default-features -- --backend cloud \
    --name TestChild \
    --resume <uuid>
```

> **Gotcha:** `--resume` reads from `--session-db`, which defaults to
> `~/.primer/<slug-of-name>.db`. If you change `--name` (or drop it,
> defaulting to `Explorer`) on the resume command, the CLI looks in
> the wrong DB file and errors with `no session with id X found in
> /…/explorer.db`. Pass the same `--name` you used on the original
> session, OR pass `--session-db ~/.primer/testchild.db` explicitly.

## Smoke 3: on-device Ollama backend

```bash
ollama list    # confirm Ollama is up and pick a model
cargo run --bin primer --no-default-features -- \
    --backend ollama --model <model-name> \
    --name TestChild2 --age 8 \
    --ollama-url http://localhost:11434
```

> **Critical perf finding (2026-05-26):** With Ollama running on the
> RedMagic 11 Pro's CPU only (Termux's Ollama package has no Vulkan/QNN
> path), **a 4-bit-quantised 4B model is too slow for conversational
> Socratic dialogue.** Token-rate is fine for general chat but
> insufficient for the kind of back-and-forth a child needs to stay
> engaged. The spec called this out as the "phone-as-Primer viability"
> question; the empirical answer is that on-device inference on
> current-generation Snapdragon 8 Elite hardware **requires NPU
> acceleration** to be conversational. That is ROADMAP Phase 1.2 (QNN
> backend), and it's load-bearing for the standalone-phone product
> story, not optional.

For now the cloud backend (Smoke 2) is the recommended Phase 0 setup
on this device.

> **Gotcha (reasoning-mode models):** Models that emit chain-of-thought
> reasoning (DeepSeek-R1, Gemma "thinking" variants, Qwen QwQ,
> `medgemma1.5`, etc.) would leak their internal reasoning into the
> visible, child-facing response. When this guide was first written the
> `OllamaBackend` did not strip it; it now does: a streaming
> `ReasoningFilter` removes `<think>…</think>` (DeepSeek-R1, QwQ, Qwen3)
> and Gemma 4's `<|channel>…<channel|>` before anything reaches the
> child. A model with other markers (e.g. `<unused94>thought`) needs
> them passed explicitly with `--reasoning-marker '<OPEN>' '<CLOSE>'`
> (repeatable). A model that reasons but gives no visible answer gets a
> friendly "thinking problem, try again" message.

## Where your child's data lives

- Per-learner session DB: `~/.primer/<slug>.db` →
  `/data/data/com.termux/files/home/.primer/<slug>.db` on Android.
- Long-term memory + summaries + FTS5 retrieval index: same DB
  (storage schema v9 at the time of this writing).
- Knowledge base: in-memory (`:memory:`) by default on the BM25-only
  build (no embedder); pass `--knowledge-db <path>` to persist. With an
  embedder wired, the CLI instead keeps a per-model cache under
  `~/.primer/kb/`.

Per [CLAUDE.md](../../CLAUDE.md) and roadmap principle #3: all learner
data stays local. Cloud inference is stateless — only per-turn messages
travel over the wire, never the persisted learner model.

## Capturing a session for the maintainers

If you want to pass a full transcript back (debugging, regression
reporting, contributing to the doc):

```bash
pkg install -y util-linux            # for the `script` command
script -a ~/storage/shared/primer-session.log
# ... do work in this sub-shell, including cargo runs ...
exit                                 # cleanly flushes the log
```

`script` records the whole pty session including ANSI control codes;
`cat session.log | col -bp > session.clean.log` strips most of the
noise. The `~/storage/shared/` path puts the file on the device's
shared storage so you can pull it off via SSH+scp (see below),
LocalSend, or USB.

To pull off via SSH (which Termux ships):

```bash
# On phone:
pkg install -y openssh
passwd                                # set a password
sshd                                  # start server on port 8022
ifconfig wlan0 | grep "inet "         # capture phone's WiFi IP
whoami                                # capture termux username

# On dev box:
scp -P 8022 <termux-user>@<phone-ip>:/data/data/com.termux/files/home/storage/shared/primer-session.log ~/Desktop/
```

`ssh` uses lowercase `-p` for the port number; `scp` uses uppercase
`-P`. Historical mistake nobody can fix.

## Troubleshooting

### `tee: /tmp/foo.log: Permission denied` (or similar `/tmp` writes)

`/tmp` is **not writable** in Termux's Android sandbox. Use `$TMPDIR`
(Termux sets it to a writable per-app temp dir) or just `~/`:

```bash
cargo test --workspace --no-default-features --no-fail-fast 2>&1 | tee ~/cargo-test.log
# or
cargo build --bin primer --no-default-features 2>&1 | tee $TMPDIR/cargo-build.log
```

### `error[E0463]: can't find crate for core` during cargo build

The Android target needs to be installed for the workspace's pinned
toolchain (1.100), not just the default toolchain. After
`rustup default stable`, the target install applies automatically; if
you used `pkg install rust` and then added the target manually, run:

```bash
rustup target add aarch64-linux-android --toolchain 1.100
```

(For on-device builds you don't need the Android target at all — that
target is for cross-compiling FROM a desktop. On-device builds use
`aarch64-linux-android` as the host target, which `pkg install rust`
already provides.)

### `cargo test --workspace` looks hung mid-run

Almost certainly not hung — phone CPUs are slow and there are well
over a thousand tests across the workspace. In a second Termux tab:

```bash
ls -la ~/cargo-test.log     # mtime updates → progress
tail -f ~/cargo-test.log    # watch live
ps aux | grep cargo         # confirms cargo + test binary active
```

If you want live per-test output: `--test-threads=1 --nocapture`.

### `Error: no session with id X found in /…/explorer.db`

You ran `--resume` without matching `--name` or `--session-db` to the
original session — the CLI defaulted the session DB path to a different
file. See the "Gotcha" callout under "Resume a prior session" above.

## Hybrid retrieval (`--embedder-backend fastembed`)

🟡 **The compile blocker is fixed; an on-device build is still unverified.**

As of 2026-05-27 this failed:

```bash
cargo build -p primer-cli --features embedding
```

at the `ort-sys` build script:

```
error[E0432]: unresolved import `self::internal::dirs::cache_dir`
   --> ort-sys-2.0.0-rc.10/build.rs:26:5
   |
26 | use self::internal::dirs::cache_dir;
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ no `cache_dir` in `internal::dirs`
   |
note: found an item that was configured out
   --> ort-sys-2.0.0-rc.10/src/internal/dirs.rs:177:8
   |
175 | #[cfg(target_os = "linux")]
176 | #[must_use]
177 | pub fn cache_dir() -> Option<std::path::PathBuf> {
```

Root cause: `ort-sys 2.0.0-rc.10`'s `cache_dir()` helper is gated on
`target_os` being one of `windows | linux | macos`. There is no
`target_os = "android"` arm, so the import in `build.rs:26` doesn't
resolve and the build script fails before any compilation begins. The
error only appears when the *host* is Android (Termux); a cross-compile
from a desktop never hits it.

The workspace pins ORT at `2.0.0-rc.10` because the vendored
silero / whisper / piper (and supertonic) crates require it (see
CLAUDE.md), so moving past rc.10 is not an option yet. The fix
(issue #157) is a verbatim vendored copy of rc.10 at
[src/vendor/ort-sys/](../../src/vendor/ort-sys/) whose only change
broadens the Linux `cache_dir()` arm to
`any(target_os = "linux", target_os = "android")`, wired in through
`[patch.crates-io]` in `src/Cargo.toml`. The Linux XDG logic works
unchanged on Termux, which sets `$HOME` / `$XDG_CACHE_HOME`. (An upstream
PR was not an option: pykeio/ort's contributing guide rejects
AI-assisted PRs, and upstream `main` has already made `cache_dir()`
unconditional anyway.) A CI step (`scripts/check-ort-sys-android-cfg.sh`)
guards the patch, because no CI job builds on an Android host.

**Still device-unverified:** whether the `ort-sys` build script can then
download a prebuilt ONNX Runtime for `aarch64-linux-android` from
cdn.pyke.io, and whether hybrid retrieval works end to end on the phone.

**Until that is checked on a device, the recommended Android setting is
the BM25-only build** (`--no-default-features`, which defaults to
`--embedder-backend none`). This is a graceful fallback, not a broken
feature — the retrieval-quality benchmark suite passes at 100% strict
recall on the 91-query English benchmark under BM25-only defaults.

Tracking issue: [#157](https://github.com/hherb/primer/issues/157).

## What works, what doesn't (validated 2026-05-27; rows updated since)

| Feature                                       | Status                                    |
| --------------------------------------------- | ----------------------------------------- |
| `cargo build --bin primer` (validated as the then-default BM25-only build; today `--no-default-features`) | ✅ works on Termux |
| `cargo test --workspace` (then-default features) | 🟡 runs; full pass tally not captured this session |
| Cloud REPL (`--backend cloud`)                | ✅ works; recommended Phase 0 setup        |
| On-device Ollama REPL (`--backend ollama`)    | 🟡 functional but ⚠️ **too slow for conversational use at 4B Q4 on CPU** |
| NPU REPL (`--backend qnn`, `--features qnn`)  | ❌ not from Termux: the DSP's FastRPC node is SELinux-gated to packaged apps on this ROM. The NPU runs from the Tauri-Android APK instead — see below |
| Session persistence (`~/.primer/<slug>.db`)   | ✅ works                                   |
| `--resume <uuid>` flow                        | ✅ works (mind the `--name` gotcha)        |
| Auto-seeded knowledge base (91 passages)      | ✅ works                                   |
| Engagement / extractor / comprehension chain  | ✅ wires up; full quality not bench'd here |
| Hybrid retrieval (`--embedder-backend fastembed`) | 🟡 `ort-sys` compile blocker fixed by a vendored patch; on-device build unverified (see section above) |
| Voice mode (`--speech`)                       | ❌ not validated on Termux. On-device voice ships in the APK instead (`android-native`, Android's own recognizer + TTS) |
| GUI                                           | ❌ not under Termux; the GUI runs on the phone as a Tauri-Android APK ([android-build-quickstart.md](android-build-quickstart.md)) |
| Reasoning-mode models on Ollama               | ✅ `<think>` and Gemma 4 markers stripped; other markers via `--reasoning-marker` |

## Phase-implication note

The "phone-as-Primer viability" question raised in the [technical spec](../background_research/primer_technical_spec.md)
asks whether a current consumer phone can deliver acceptable Socratic
dialogue latency. The empirical answer from this validation:

- **CPU-only on Snapdragon 8 Elite:** no — even 4B Q4 is too slow.
- **NPU-accelerated (QNN, Phase 1.2):** yes — since this guide was
  written, the Primer's own `QnnBackend` runs multi-turn Socratic
  conversations on the Hexagon NPU from the Tauri-Android APK. Measured
  2026-06-15 (Qwen3-4B, 2048-token context, 20 queries): decode 25.7
  tok/s mean (min 25.0), TTFT p50 ≈ 0.78 s / p95 ≈ 2.6 s, peak ~52 °C —
  all within the Phase 1.2 targets. See ROADMAP Phase 1.2.
- **Cloud backend on the phone over WiFi:** yes — fully usable today.

This sharpens the priority of ROADMAP Phase 1.2 (`QnnBackend`) relative
to Phase 1.1 (`LlamaCppBackend`): a CPU-targeted llama.cpp path on
Snapdragon CPU will not be conversational either. The Phase 1.1 work
is still valuable as a portable fallback, but the standalone-phone
product story flows through Phase 1.2.

## Run the QNN benchmark (Phase 1.2)

> **Does not reach the NPU on the RedMagic's ROM.** The Hexagon DSP's
> FastRPC node is SELinux-gated to packaged apps, so a sideloaded or Termux
> binary (this example, or `primer --backend qnn`) is denied. The
> measured numbers above come from inside the APK instead:
> `QnnBackend::generate_stream` appends one JSONL line per turn (TTFT,
> decode tok/s) to `<app_data>/.primer/qnn_metrics.jsonl` (read with
> `run-as cat`). Recording is opt-in via the GUI's Settings → Diagnostics
> and off by default. The example below stays useful on a device or ROM
> that lets a shell process reach the DSP.

The `qnn_bench` example is the **device throughput + thermal test** for the
NPU backend. It loops a corpus of Socratic dialogue-continuation prompts
for a fixed wall-clock window, measures time-to-first-token and
steady-state decode rate per prompt, samples `/sys/class/thermal` every two
seconds, and prints a pass/fail verdict against the Phase 1.2 acceptance
targets: **sustained decode ≥ 15 tok/s, TTFT < 3 s, peak ≤ 70 °C**.

Prereqs: a QAIRT SDK install (`libGenie.so` + dependencies) and a
pre-compiled Genie bundle (e.g. Qwen3-4B from AI Hub). The QAIRT install
and bundle-fetch steps are in the [QNN validation runbook](qnn-validation-runbook.md).

```bash
cd ~/primer/src
~/.cargo/bin/cargo run --release --example qnn_bench --features qnn -- \
    --bundle-dir ~/primer-bundles/qwen3-4b \
    --duration-secs 900 \
    --thermal-out ~/storage/shared/primer-thermal.csv
```

Flags: `--bundle-dir` (required), `--qairt-lib-dir` (defaults to
`<bundle>/../qairt/lib/aarch64-android/`), `--prompts` (defaults to the
shipped `data/bench/socratic_prompts.jsonl`), `--duration-secs`,
`--thermal-out` (CSV path; omit to skip), and `--min-decode-tps` /
`--max-ttft-ms` / `--max-peak-temp-c` to relax the targets when probing a
smaller model. The process **exits non-zero if any target fails**, so it
can gate a device-side script. `/tmp` is not writable under Termux — write
the CSV under `~/storage/shared/` or `$TMPDIR`.

The pure aggregation logic (percentiles, pass/fail, thermal parsing) lives
in the always-compiled `primer-inference::bench` module and is host-tested
by the default `cargo test -p primer-inference`; only the backend
round-trip and the sysfs reads are device-only. A sibling
`llamacpp_bench` example (`--features llamacpp`) measures a GGUF model on
the CPU the same way; it only gates pass/fail when you pass the target
flags.
