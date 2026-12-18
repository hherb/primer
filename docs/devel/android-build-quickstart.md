# Android build quickstart (primer-gui)

Builds a debug APK of the Primer GUI for `aarch64-linux-android` via Tauri
mobile. Two build flavours are covered:

- **BM25-only** (sub-project 1 — the packaging scaffold): the GUI, no NPU.
- **QNN-on-Android** (sub-project 2): the same APK with the `qnn` feature on and
  the QAIRT / Genie runtime `.so`s bundled into `jniLibs/arm64-v8a`.

A third flavour, the cloud / OpenAI-compatible test APK with on-device voice
(`--features android-native`), is covered in
[android-test-apk-build.md](android-test-apk-build.md).

The later sub-projects have since landed: per-platform path resolution and
on-device bring-up (sub-project 3), the Genie log-to-file diagnostics
(sub-project 4) and the first NPU token from the Primer's own `QnnBackend`
(sub-project 5, 2026-06-12), followed by stable multi-turn NPU replies
(2026-06-14). See ROADMAP Phase 1.2 for their status and the
[QNN validation runbook](qnn-validation-runbook.md) for the device steps. The
original plan is
[docs/superpowers/specs/2026-06-11-android-packaging-scaffold-design.md](../superpowers/specs/2026-06-11-android-packaging-scaffold-design.md).

Verified end-to-end on a macOS arm64 host on 2026-06-11: a clean BM25-only
`app-universal-debug.apk` (~196 MB, debug/unstripped) builds with no
fastembed/ort, and a QNN-feature APK (~406 MB, carrying the 9 QAIRT `.so`s)
builds with the libs staged from the device. No device is needed to *build*
either flavour (the QNN libs just have to be staged into `jniLibs` first).
The BM25-only debug APK was rebuilt on 2026-12-17 after the move to Tauri
2.13.1 / AGP 9.5.2 (issue #445); that build has not yet been installed or run
on a device.

## Prerequisites

- `cargo-tauri` 2.13 — `~/.cargo/bin/cargo-tauri --version`. Install or
  upgrade with `cargo install tauri-cli --version 2.13.1 --locked`, to match
  the `tauri` 2.13.1 crate in `src/Cargo.lock`. An older 2.11.1 CLI still
  builds the APK against the 2.13.1 crate, but `tauri android init` from a
  2.13 CLI writes a different template, so regenerate only with 2.13.
- Android SDK at `~/Library/Android/sdk`
- Android NDK **r29** (`29.0.14206865`) at `/opt/homebrew/share/android-ndk`
- **JDK 21** — Gradle needs exactly 21. On this host it is Android Studio's
  bundled JBR at `/Applications/Android Studio.app/Contents/jbr/Contents/Home`
  (Homebrew's `openjdk` is 25 and will not work; `/usr/libexec/java_home -v 21`
  does not find a standalone 21).
- `rustup target add aarch64-linux-android --toolchain 1.100`

### NDK discovery symlink (one-time)

Tauri's NDK probe (observed with CLI 2.11) scans
`$ANDROID_HOME/ndk/<version>/` and ignores `NDK_HOME`. Point it at the Homebrew-Cask NDK with a symlink:

```bash
ln -s /opt/homebrew/share/android-ndk "$HOME/Library/Android/sdk/ndk/29.0.14206865"
```

## Environment

```bash
export ANDROID_HOME="$HOME/Library/Android/sdk"
export NDK_HOME=/opt/homebrew/share/android-ndk
export JAVA_HOME="/Applications/Android Studio.app/Contents/jbr/Contents/Home"
```

## One-time scaffold (already committed)

`gen/android` is committed, so you normally skip this. Only re-run when
regenerating from scratch:

```bash
cd src/crates/primer-gui
~/.cargo/bin/cargo-tauri android init
```

> The `primer-gui` crate carries `[lib] crate-type = ["staticlib", "cdylib",
> "rlib"]` in `Cargo.toml`. The `cdylib` is what Android's `loadLibrary` loads;
> `rlib` keeps the desktop binary + unit tests building. `tauri android init`
> does **not** add this for a binary-only crate — it is committed manually.

## Gradle / AGP toolchain (committed)

The committed Android project is on **Gradle 9.9.2 + AGP 9.5.2 + Kotlin Gradle
plugin 2.2.10**, the versions Tauri CLI 2.13's own template uses (issue #445;
see `gen/android/gradle/wrapper/gradle-wrapper.properties` and
`gen/android/build.gradle.kts`). Two settings keep AGP 9 working with Tauri 2,
and both go away with Tauri 3:

- `gen/android/gradle.properties` sets `android.builtInKotlin=false` and
  `android.newDsl=false`. AGP 9 compiles Kotlin itself and switches to a new
  DSL, but Tauri 2's Android library and the app still apply the Kotlin Gradle
  plugin and are written for the old DSL. Gradle prints deprecation warnings
  for the old DSL on every build; they are expected.
- `gen/android/app/build.gradle.kts` pins Java to 1.8 in `compileOptions`.
  AGP 9 defaults Java to 11, the Kotlin target is 1.8, and the Kotlin plugin
  rejects a mismatch.

> **Gotcha — stale generated files.** The Kotlin files under
> `gen/android/app/src/main/java/org/theprimer/gui/generated/` are written by
> the Rust build and are not tracked. After a Tauri bump, a bare `./gradlew`
> run fails on the stale copies until `cargo-tauri android build` has
> regenerated them. Run the APK build first, then any direct Gradle task
> (e.g. `./gradlew :app:compileArm64DebugKotlin` from `gen/android`).

## Build a debug APK (BM25-only)

```bash
cd src/crates/primer-gui
~/.cargo/bin/cargo-tauri android build --apk --debug --target aarch64 -- --no-default-features
```

The APK lands at
`gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`.

**Note the `--` separator.** `cargo-tauri android build` forwards everything
after `--` verbatim to the inner `cargo build`. `--no-default-features` MUST go
after `--`; placing it before is not accepted. This is what keeps
`fastembed`/`ort` (the device-unverified aarch64-android ONNX-runtime download,
issue #157) out of the Android build. Android retrieval is BM25-only by
guidance. Confirm with a build-log grep — `fastembed`, `ort-sys`, `tokenizers`,
and `hf-hub` should all be absent from the aarch64 compile.

## Build the QNN APK (sub-project 2)

The QNN-on-Android APK adds two things to the BM25-only build: the `qnn` cargo
feature (compiled in via `--features qnn`, chaining to `primer-engine/qnn`), and
the 9 proprietary QAIRT / Genie `.so`s bundled into the APK's `lib/arm64-v8a/`.

**The `.so`s are git-ignored and must be staged manually first** (Qualcomm
licence + public AGPL repo). See
[the jniLibs staging README](../../src/crates/primer-gui/gen/android/app/src/main/jniLibs/arm64-v8a/README.md)
for the 9 files (the QAIRT `2.45.0.260326` **HTP V81** set for the SM8850),
their sha256 manifest, and the two staging routes: (A) fetch just those
entries from Qualcomm's unauthenticated Software Center download with
`remotezip` (no QPM, no login; works on macOS), or (B) copy them from a QAIRT
SDK install. All nine must come from the same SDK build so the
stub ↔ `libQnnHtp` ↔ skel triple matches. (An earlier `adb pull` from the
device staging area only had the V79 libs, which this part does not load.)

Then build with the `qnn` feature on (note `--features` is **additive** to
defaults, so `--no-default-features` is still required to stay BM25-only —
issue #157):

```bash
cd src/crates/primer-gui
~/.cargo/bin/cargo-tauri android build --apk --debug --target aarch64 -- --no-default-features --features qnn
```

Verify the libs landed in the APK:

```bash
unzip -l gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk \
  | grep -E 'lib/arm64-v8a/(libGenie|libQnn)'
# expect 9 QAIRT/Genie .so + the app's own libprimer_gui.so
```

`libcdsprpc.so` is intentionally **not** bundled — it is a device system/vendor
library (`/vendor/lib64/`) resolved at runtime; see the jniLibs README.

## On-device status

This page covers *building*. Installing and running the QNN APK on the
RedMagic 11 Pro is tracked in ROADMAP Phase 1.2 and the
[QNN validation runbook](qnn-validation-runbook.md):

- **Path resolution** (sub-project 3, done): on mobile the GUI resolves its
  config, session DBs and voice cache from Tauri's `app_data_dir()` instead
  of `$HOME`, and stages the seed corpus under `<app_data>/seed`. The model
  bundle must live in app *internal* storage, because scoped storage hides
  `adb`-written `/sdcard/Android/data/<pkg>` files from the app.
- **First NPU token** (sub-project 5, done 2026-06-12): needs the coherent
  QAIRT 2.45 **V81** library set from the jniLibs README, the
  `<uses-native-library android:name="libcdsprpc.so">` manifest entry, and
  `jniLibs.useLegacyPackaging = true` in `app/build.gradle.kts` (so
  `extractNativeLibs` is true and FastRPC finds the DSP skel as a real
  file). Check a built APK with
  `aapt2 dump xmltree --file AndroidManifest.xml <apk> | grep extractNativeLibs`.
- **Stable multi-turn replies** (done 2026-06-14): need the
  memory-optimized `--context-length 2048` (cl2048) bundle export, whose NSP
  buffers fit the free contiguous DSP memory, plus a `GenieDialog_reset`
  before every query.
- **Still open:** re-running the NPU path and voice mode on a device under
  Tauri 2.13 / AGP 9 (the APK built after that bump has not been installed).
