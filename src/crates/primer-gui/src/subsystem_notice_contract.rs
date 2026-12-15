//! Pin the banner for analysis subsystems that keep failing (issue #352
//! item 4).
//!
//! [`crate::types::TurnSignals::subsystem_notice`] carries the line while
//! the engagement classifier, concept extractor or comprehension classifier
//! has failed several calls in a row. The frontend must show it after each
//! sidebar refresh, hide it again once the subsystems recover, and clear it
//! when the session goes away or voice mode rebuilds its stack.
//!
//! There is no JS test runner in this crate, so, like
//! [`crate::served_by_contract`], the guard `include_str!`s the UI assets
//! and asserts the wiring.

#[cfg(test)]
mod tests {
    const APP_JS: &str = include_str!("../ui/app.js");
    const INDEX_HTML: &str = include_str!("../ui/index.html");
    const VOICE_JS: &str = include_str!("../ui/voice.js");

    /// The body of `function <name>(` in `js`, up to its closing `\n}\n`.
    fn fn_body<'a>(js: &'a str, signature: &str) -> &'a str {
        let start = js
            .find(signature)
            .unwrap_or_else(|| panic!("{signature} not found"));
        let body = &js[start..];
        &body[..body.find("\n}\n").expect("function body must close")]
    }

    #[test]
    fn the_banner_exists_and_starts_hidden() {
        assert!(INDEX_HTML.contains(
            r#"<div class="error-banner" id="subsystem-notice-banner" role="status" hidden></div>"#
        ));
        assert!(APP_JS.contains(
            r#"subsystemNoticeBanner: document.getElementById("subsystem-notice-banner"),"#
        ));
    }

    #[test]
    fn every_signals_refresh_shows_or_hides_the_notice() {
        // Before the cards: a throw while rendering them must not leave
        // the banner in its old state.
        assert!(
            fn_body(APP_JS, "async function refreshSignals(")
                .contains("renderSubsystemNotice(signals);\n    renderSignals(signals);")
        );
        let render = fn_body(APP_JS, "function renderSubsystemNotice(");
        assert!(render.contains("const notice = signals?.subsystem_notice;"));
        // Plain text, and hidden again when the notice is gone.
        assert!(render.contains("dom.subsystemNoticeBanner.textContent = notice || \"\";"));
        assert!(render.contains("dom.subsystemNoticeBanner.hidden = !notice;"));
    }

    #[test]
    fn the_notice_does_not_outlive_its_session() {
        for signature in [
            "function resetSessionHeader(",
            "async function handleSessionReady(",
        ] {
            assert!(
                fn_body(APP_JS, signature).contains("dom.subsystemNoticeBanner.hidden = true;"),
                "{signature} must hide the banner"
            );
        }
        // `start_voice_mode` rebuilds the stack, with fresh counters.
        assert!(
            VOICE_JS.contains("if (window.primerRefreshSidebar) window.primerRefreshSidebar();")
        );
    }
}
