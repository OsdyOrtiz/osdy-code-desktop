//! Chromium launch and CDP wire rules for browser manuals.

use std::{
    ffi::OsString,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use crate::{
    i18n::{Language, tr},
    ides::Os,
    web_browsers::{BROWSERS, WebBrowser, is_web_url},
};

pub const VIEWPORT: [u32; 2] = [1440, 900];

/// Ignore infinite animations such as spinners. The deadline also covers
/// pages where animation frames stop arriving.
pub const SETTLE_ANIMATIONS: &str = r#"new Promise(resolve => {
    let frameId;
    const deadline = setTimeout(() => {
        cancelAnimationFrame(frameId);
        resolve();
    }, 3000);
    let quiet = 0;
    function frame() {
        const running = document.getAnimations().some(animation =>
            animation.playState === "running" &&
            Number.isFinite(animation.effect?.getComputedTiming().endTime));
        quiet = running ? 0 : quiet + 1;
        if (quiet > 2) {
            clearTimeout(deadline);
            resolve();
        } else {
            frameId = requestAnimationFrame(frame);
        }
    }
    frame();
})"#;

pub fn candidates(chosen: Option<&WebBrowser>) -> Vec<&'static WebBrowser> {
    let mut ids = ["chrome", "edge", "brave", "chromium"];
    if let Some(index) = chosen.and_then(|browser| ids.iter().position(|id| *id == browser.id)) {
        ids[..=index].rotate_right(1);
    }
    ids.iter()
        .filter_map(|id| BROWSERS.iter().find(|browser| browser.id == *id))
        .collect()
}

/// Welcome copy for the browser selected by the manual launcher, if any.
pub fn setup_suggestion(browser: Option<&WebBrowser>, language: Language) -> String {
    match browser {
        Some(browser) => {
            tr(language, "Manuals will use {browser}.").replace("{browser}", browser.name)
        }
        None => tr(
            language,
            "To generate a manual, install Google Chrome, Microsoft Edge, Brave or Chromium.",
        )
        .into(),
    }
}

pub fn program(os: Os, found: &Path) -> PathBuf {
    match (os, found.file_stem()) {
        (Os::Mac, Some(executable)) => found.join("Contents/MacOS").join(executable),
        _ => found.into(),
    }
}

pub fn launch_args(profile: &Path, url: &str, handles: Option<(usize, usize)>) -> Vec<OsString> {
    let mut args = vec![OsString::from("--remote-debugging-pipe")];
    if let Some((read, write)) = handles {
        args.push(format!("--remote-debugging-io-pipes={read},{write}").into());
    }
    let mut profile_arg = OsString::from("--user-data-dir=");
    profile_arg.push(profile);
    args.push(profile_arg);
    args.extend(
        [
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-timer-throttling",
            "--disable-backgrounding-occluded-windows",
            "--disable-renderer-backgrounding",
            // Manuals document internal apps served over plain HTTP. Chrome
            // 154+ blocks those behind an HTTPS warning page
            // (net::ERR_BLOCKED_BY_CLIENT) unless both features are off.
            "--disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable",
            "--window-size=1600,1050",
        ]
        .map(OsString::from),
    );
    if is_web_url(url) {
        args.push(url.into());
    }
    args
}

/// Relay one CDP stream verbatim until its input closes, then drop the output.
pub fn relay(mut input: impl Read, mut output: impl Write) -> io::Result<u64> {
    io::copy(&mut input, &mut output)
}

pub fn encode(id: u64, method: &str, params: Value, session: Option<&str>) -> Vec<u8> {
    let mut message = json!({"id": id, "method": method, "params": params});
    if let Some(session) = session {
        message["sessionId"] = json!(session);
    }
    let mut bytes = serde_json::to_vec(&message).expect("JSON value serializes");
    bytes.push(0);
    bytes
}

pub fn frames(pending: &mut Vec<u8>, chunk: &[u8]) -> Vec<Vec<u8>> {
    let mut messages = Vec::new();
    let mut parts = chunk.split(|byte| *byte == 0);
    let mut part = parts.next().unwrap_or_default();
    for next in parts {
        pending.extend_from_slice(part);
        messages.push(std::mem::take(pending));
        part = next;
    }
    pending.extend_from_slice(part);
    messages
}

/// Chrome's result envelope, not the outer CDP reply with its request ID.
pub fn evaluate_result(reply: &Value) -> Result<String, String> {
    if let Some(exception) = reply.get("exceptionDetails") {
        return Err(exception["exception"]["description"]
            .as_str()
            .or_else(|| exception["text"].as_str())
            .unwrap_or("JavaScript evaluation failed")
            .to_owned());
    }
    let value = reply
        .get("result")
        .and_then(Value::as_object)
        .ok_or_else(|| "Invalid browser evaluation reply".to_owned())?;
    Ok(value.get("value").unwrap_or(&Value::Null).to_string())
}

/// Suggest a crop around an in-bounds capture mark. Equal fractions on both
/// axes preserve the original image aspect ratio, independent of DPR.
pub fn suggested_crop(target: crate::manual::Rectangle) -> crate::manual::Rectangle {
    let size = (target.width.max(target.height) + 0.16).clamp(0.25, 1.);
    let origin = |start: f64, extent: f64| (start - (size - extent) / 2.).clamp(0., 1. - size);
    crate::manual::Rectangle {
        x: origin(target.x, target.width),
        y: origin(target.y, target.height),
        width: size,
        height: size,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ides::{Base, Lookup},
        web_browsers::choice,
    };
    use serde_json::json;

    #[test]
    fn only_supported_browsers_with_the_chosen_one_first() {
        let ids = |chosen| candidates(chosen).iter().map(|b| b.id).collect::<Vec<_>>();
        let order = ["chrome", "edge", "brave", "chromium"];
        assert_eq!(ids(None), order);
        assert_eq!(ids(choice(&json!("firefox"))), order);
        assert_eq!(
            ids(choice(&json!("brave"))),
            ["brave", "chrome", "edge", "chromium"]
        );
        let chrome = choice(&json!("chrome")).unwrap();
        assert_eq!(
            chrome.pipe_lookups(Os::Linux),
            [
                Lookup::Command("google-chrome"),
                Lookup::Command("google-chrome-stable")
            ]
        );
        assert_eq!(
            chrome.pipe_lookups(Os::Mac)[0],
            Lookup::Path(Base::Root, "Applications/Google Chrome.app".into())
        );
        assert_eq!(
            chrome.pipe_lookups(Os::Windows),
            chrome.lookups(Os::Windows)
        );
    }

    #[test]
    fn welcome_names_the_manual_browser_or_suggests_supported_ones() {
        let edge = choice(&json!("edge"));
        assert!(edge.is_some());
        assert_eq!(
            setup_suggestion(edge, Language::English),
            "Manuals will use Microsoft Edge."
        );
        assert_eq!(
            setup_suggestion(edge, Language::Spanish),
            "Los manuales se generarán con Microsoft Edge."
        );
        assert_eq!(
            setup_suggestion(None, Language::English),
            "To generate a manual, install Google Chrome, Microsoft Edge, Brave or Chromium."
        );
        assert_eq!(
            setup_suggestion(None, Language::Spanish),
            "Para generar un manual, instalá Google Chrome, Microsoft Edge, Brave o Chromium."
        );
    }

    #[test]
    fn launch_runs_the_executable_and_passes_only_safe_arguments() {
        for name in [
            "Google Chrome",
            "Microsoft Edge",
            "Brave Browser",
            "Chromium",
        ] {
            let bundle = format!("/Applications/{name}.app");
            assert_eq!(
                program(Os::Mac, Path::new(&bundle)),
                PathBuf::from(format!("{bundle}/Contents/MacOS/{name}"))
            );
        }
        for (os, exe) in [
            (Os::Linux, "/usr/bin/chromium"),
            (
                Os::Windows,
                "C:/Program Files/Google/Chrome/Application/chrome.exe",
            ),
        ] {
            assert_eq!(program(os, Path::new(exe)), PathBuf::from(exe));
        }
        let profile = Path::new("App Data/manual-browser");
        let common = [
            "--user-data-dir=App Data/manual-browser",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-timer-throttling",
            "--disable-backgrounding-occluded-windows",
            "--disable-renderer-backgrounding",
            "--disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable",
            "--window-size=1600,1050",
        ];
        let web = "http://localhost:8000/";
        assert_eq!(
            launch_args(profile, web, None),
            ["--remote-debugging-pipe"]
                .into_iter()
                .chain(common)
                .chain([web])
                .map(OsString::from)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            launch_args(profile, web, Some((100, 200))),
            [
                "--remote-debugging-pipe",
                "--remote-debugging-io-pipes=100,200"
            ]
            .into_iter()
            .chain(common)
            .chain([web])
            .map(OsString::from)
            .collect::<Vec<_>>()
        );
        for url in [
            "about:blank",
            "--remote-debugging-port=9222",
            "file:///some/file",
            "https://example.org/ bad",
        ] {
            assert_eq!(
                launch_args(profile, url, None),
                ["--remote-debugging-pipe"]
                    .into_iter()
                    .chain(common)
                    .map(OsString::from)
                    .collect::<Vec<_>>()
            );
        }
        assert_eq!(VIEWPORT, [1440, 900]);
    }

    #[test]
    fn suggested_crop_keeps_context_and_page_aspect_at_corners_and_edges() {
        use crate::manual::Rectangle;

        for [x, y, width, height] in [
            [0., 0., 0.02, 0.02],
            [0.98, 0.98, 0.02, 0.02],
            [0., 0.35, 0.05, 0.30],
            [0.1, 0.1, 0.8, 0.8],
        ] {
            let target = Rectangle {
                x,
                y,
                width,
                height,
            };
            let crop = super::suggested_crop(target);
            assert!(crop.in_bounds());
            assert!(crop.x <= x && crop.y <= y);
            assert!(crop.x + crop.width >= x + width && crop.y + crop.height >= y + height);
            assert!((crop.width - crop.height).abs() < 1e-12);
            assert!(crop.width >= 0.25);
            assert!(crop.width > width && crop.height > height);
            if width == 0.02 {
                assert_eq!(crop.width, 0.25);
                assert_eq!(crop.x, if x == 0. { 0. } else { 0.75 });
                assert_eq!(crop.y, if y == 0. { 0. } else { 0.75 });
            }
        }
    }

    #[test]
    fn broker_relay_copies_both_streams_until_eof_without_changing_bytes() {
        for bytes in [b"request\0next\0".as_slice(), b"reply\0\xff\0"] {
            let mut input = std::io::Cursor::new(bytes);
            let mut output = Vec::new();
            assert_eq!(relay(&mut input, &mut output).unwrap(), bytes.len() as u64);
            assert_eq!(output, bytes);
            assert_eq!(relay(&mut input, &mut output).unwrap(), 0);
            assert_eq!(output, bytes);
        }
    }

    #[test]
    fn cdp_is_json_with_nul_terminated_frames_across_partial_reads() {
        let first = encode(1, "Target.getTargets", json!({}), None);
        let second = encode(
            2,
            "Runtime.evaluate",
            json!({"expression":"'a\0b'"}),
            Some("s"),
        );
        assert_eq!(first.last(), Some(&0));
        assert_eq!(second.last(), Some(&0));
        let mut pending = vec![];
        assert!(frames(&mut pending, &first[..3]).is_empty());
        let mut middle = first[3..].to_vec();
        middle.extend_from_slice(&second[..2]);
        let decoded = frames(&mut pending, &middle);
        assert_eq!(decoded.len(), 1);
        assert_eq!(
            serde_json::from_slice::<Value>(&decoded[0]).unwrap(),
            json!({"id":1,"method":"Target.getTargets","params":{}})
        );
        assert_eq!(pending, second[..2]);
        let last = [&second[2..], &first].concat();
        let decoded = frames(&mut pending, &last);
        assert_eq!(decoded.len(), 2);
        assert_eq!(
            serde_json::from_slice::<Value>(&decoded[0]).unwrap(),
            json!({"id":2,"method":"Runtime.evaluate","params":{"expression":"'a\0b'"},"sessionId":"s"})
        );
        assert_eq!(decoded[1], first[..first.len() - 1]);
        assert!(pending.is_empty());
    }

    #[test]
    fn evaluate_normalizes_strings_values_undefined_and_exceptions() {
        for value in [
            json!("started"),
            json!("started:paired"),
            json!("a\"b\nc"),
            json!({"ready":true}),
            json!(123),
            Value::Null,
        ] {
            assert_eq!(
                evaluate_result(&json!({"result":{"value":value}})),
                Ok(value.to_string())
            );
        }
        for result in [
            json!({"type":"undefined"}),
            json!({"type":"number","unserializableValue":"NaN"}),
        ] {
            assert_eq!(
                evaluate_result(&json!({"result":result})),
                Ok("null".into())
            );
        }
        assert_eq!(
            evaluate_result(
                &json!({"exceptionDetails":{"text":"Uncaught","exception":{"description":"Error: failed"}}})
            ),
            Err("Error: failed".into())
        );
        assert_eq!(
            evaluate_result(&json!({"exceptionDetails":{"text":"Uncaught"}})),
            Err("Uncaught".into())
        );
        assert!(evaluate_result(&json!({})).is_err());
    }
}
