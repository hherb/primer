//! The Primer GUI library — Tauri commands, app state, settings.
//!
//! The binary at `src/main.rs` is a thin shim around [`run`]; everything
//! interesting (commands, state, persistence) lives here so it can be
//! unit-tested without the Tauri WebView in the loop.

#[cfg(all(feature = "macos-native", feature = "macos-native-26"))]
compile_error!(
    "`macos-native` and `macos-native-26` are mutually exclusive — pick one \
     (`macos-native-26` for macOS 26+, `macos-native` for older macOS)"
);

pub mod commands;
pub mod config;
pub mod csp;
pub mod diagnostics_toggle_contract;
pub mod kb_progress_contract;
#[cfg(not(target_os = "android"))]
pub mod log_sink;
pub mod modal_dialog_contract;
pub mod paths;
pub mod reasoning_markers;
pub mod responsive_layout_contract;
pub mod served_by_contract;
pub mod state;
pub mod subsystem_notice_contract;
pub mod types;
pub mod validation;
pub mod voice;
pub mod voice_stop_contract;
pub mod voice_turn_index_contract;
pub mod wiring;

use std::path::PathBuf;

/// Resolve `$HOME` and return a default path if it isn't set, mirroring
/// the CLI's tolerance for missing-HOME (the binary itself fails later
/// only when an unset HOME would force an empty session-DB path).
pub fn resolve_home() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Entry point used by `main.rs`. Initialises tracing, builds the
/// `AppState` (loading the persisted `GuiConfig` from `~/.primer/`),
/// registers every Tauri command, and starts the WebView event loop.
///
/// Returns once the user closes the window. A startup-time tracing
/// init failure is non-fatal — we log a stderr line and continue with
/// the unconfigured default subscriber, the same posture the CLI takes.
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing();

    // Desktop: resolve `$HOME`-based paths and manage `AppState` BEFORE
    // the builder runs (byte-identical to the pre-mobile behaviour).
    //
    // Mobile (Android/iOS): `$HOME` is wrong and `app.path()` needs the
    // constructed `App`, so the equivalent setup is deferred into the
    // `.setup()` hook below via `paths::init_mobile_state`. The builder
    // therefore starts un-managed on mobile.
    #[cfg(not(mobile))]
    let builder = {
        // `.env` + `~/.primer_env`, mirroring the CLI (issue #337): a
        // Dock-launched app does not inherit the shell profile, so the
        // default `ApiKeySource::Env` would otherwise never see
        // `ANTHROPIC_API_KEY`. Before any thread spawns (`set_var`).
        primer_engine::env_files::load_env_files();
        paths::set_packaged_seed_dir_if_present();
        // Must run before Tauri spawns any worker threads — `set_var` is
        // unsafe under concurrent libc-getenv on Unix. The Piper TTS in
        // voice mode needs the system `espeak-ng-data` directory; without
        // it, phoneme lookup fails at synthesis time (the `espeak-rs-sys`
        // bundled subset ships without `phontab` and other core files).
        // Mirrors the CLI's `probe_espeak_ng_data` at primer-cli/src/main.rs.
        //
        // Skipped when `macos-native` is active: the macOS-native path uses
        // AVSpeechSynthesizer (not Piper), so espeak-ng is structurally unused
        // and the warning would be unactionable noise for evaluators.
        #[cfg(all(
            feature = "speech",
            not(all(
                target_os = "macos",
                any(feature = "macos-native", feature = "macos-native-26")
            ))
        ))]
        probe_espeak_ng_data();

        let home = resolve_home();
        let config = config::load(&home).unwrap_or_else(|e| {
            // A malformed on-disk config shouldn't keep the GUI from
            // booting — the user needs an interface to fix it. Log and
            // start with defaults; `update_settings` will overwrite on
            // first save.
            tracing::error!("loading gui-config.json failed: {e}; using defaults");
            config::GuiConfig::default()
        });
        tauri::Builder::default().manage(state::AppState::new(home, config))
    };
    #[cfg(mobile)]
    let builder = tauri::Builder::default();

    let builder = commands::register(builder);

    // Mobile: construct + manage `AppState` here, where `app.path()` is
    // available. Desktop already managed it above, so no setup hook is
    // added there (keeps the desktop builder chain unchanged).
    #[cfg(mobile)]
    let builder = builder.setup(|app| paths::init_mobile_state(app));

    builder
        .run(tauri::generate_context!())
        .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)
}

/// Tauri mobile (Android/iOS) entry point.
///
/// The `tauri::mobile_entry_point` macro generates the `extern "C"`
/// symbol the generated Android `MainActivity` (and a future iOS host)
/// calls via JNI/FFI. It drives the same [`run`] builder the desktop
/// `main.rs` shim uses, so mobile and desktop share one app-construction
/// path. A startup error is logged rather than propagated — there is no
/// caller to return a `Result` to on the FFI boundary.
///
/// Compiled only under the `mobile` cfg (set by `tauri-build` for Android
/// and iOS targets), so the desktop build is byte-identical to before.
///
/// On-device path resolution is handled by [`run`]'s `.setup()` hook via
/// [`paths::init_mobile_state`], which resolves the app data dir from
/// Tauri's path API (not `$HOME`) and stages the seed corpus from an
/// app-readable directory (the APK asset namespace is not `std::fs`-
/// readable). Config, session DB, and the voice cache all derive from
/// that single app-data base.
#[cfg(mobile)]
#[tauri::mobile_entry_point]
fn mobile_entry_point() {
    if let Err(e) = run() {
        eprintln!("primer-gui (mobile) exited with error: {e}");
    }
}

fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    // Android discards a process's stdout/stderr, so the default
    // stdout-writing subscriber produces nothing visible in `adb logcat`.
    // Route `tracing` through a logcat writer (tag "primer") so on-device
    // diagnostics — backend construction, path resolution, errors — are
    // observable. ANSI is off because logcat renders escape codes literally.
    #[cfg(target_os = "android")]
    {
        if let Err(e) = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(paranoid_android::AndroidLogMakeWriter::new(
                "primer".to_owned(),
            ))
            .with_ansi(false)
            .try_init()
        {
            eprintln!("tracing init failed: {e}");
        }
    }
    // Desktop: stdout for terminal launches, teed into `~/.primer/logs/
    // gui.log` because a Dock launch discards stdout (issue #355). A log file
    // that can't be opened only costs the file; stdout logging still runs.
    #[cfg(not(target_os = "android"))]
    {
        use tracing_subscriber::util::SubscriberInitExt;
        let log = log_sink::desktop_log_path(&resolve_home());
        let file = log_sink::open_log_file(&log, log_sink::GUI_LOG_MAX_BYTES)
            .inspect_err(|e| eprintln!("cannot open log file {}: {e}", log.display()))
            .ok();
        if let Err(e) = log_sink::desktop_subscriber(filter, file).try_init() {
            eprintln!("tracing init failed: {e}");
        }
    }
}

/// Probe common system locations for an `espeak-ng-data` directory and
/// set `PIPER_ESPEAKNG_DATA_DIRECTORY` to the parent of the first complete
/// one found. `espeak-rs-sys` ships an incomplete subset (missing `phontab`
/// and other core files); without a system install Piper's phonemizer
/// fails. Skipped if the env var is already set externally.
///
/// MUST run before Tauri (and any tokio runtime threads) start.
/// `set_var` is `unsafe` because concurrent `getenv` from any other
/// thread is UB on Unix libc. Called from the synchronous prefix of
/// [`run`] before the Tauri builder kicks off any worker thread.
///
/// Mirrors `primer-cli/src/main.rs::probe_espeak_ng_data` byte-for-byte
/// except for the verbose flag — the GUI logs hits via `tracing::info!`
/// instead of stderr.
///
/// Not compiled when `macos-native` is active — espeak-ng is unused on that
/// path (AVSpeechSynthesizer does its own phonemisation) and the warning
/// would be unactionable noise for evaluators.
#[cfg(all(
    feature = "speech",
    not(all(
        target_os = "macos",
        any(feature = "macos-native", feature = "macos-native-26")
    ))
))]
fn probe_espeak_ng_data() {
    if std::env::var_os("PIPER_ESPEAKNG_DATA_DIRECTORY").is_some() {
        return;
    }
    const ESPEAK_PARENT_CANDIDATES: &[&str] = &[
        "/opt/homebrew/share", // macOS Apple Silicon (brew install espeak-ng)
        "/usr/local/share",    // macOS Intel / generic
        "/usr/share",          // Linux (apt/dnf install espeak-ng-data)
    ];
    for parent in ESPEAK_PARENT_CANDIDATES {
        let probe = std::path::Path::new(parent).join("espeak-ng-data/phontab");
        if probe.is_file() {
            tracing::info!(
                target: "primer-gui::startup",
                "found espeak-ng-data under {parent}; setting PIPER_ESPEAKNG_DATA_DIRECTORY"
            );
            // SAFETY: we are running before the Tauri builder (and any
            // tokio runtime, worker threads, or third-party library
            // threads) have been started. No other thread can be
            // calling getenv concurrently, so this `set_var` is sound.
            unsafe {
                std::env::set_var("PIPER_ESPEAKNG_DATA_DIRECTORY", parent);
            }
            return;
        }
    }
    tracing::warn!(
        target: "primer-gui::startup",
        "no system espeak-ng-data found under {ESPEAK_PARENT_CANDIDATES:?}; \
         Piper TTS will fail at synthesis time. Install via `brew install espeak-ng` \
         (macOS) or `apt install espeak-ng-data` (Linux)."
    );
}
