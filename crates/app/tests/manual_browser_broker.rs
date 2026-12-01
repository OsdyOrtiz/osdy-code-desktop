#![cfg(windows)]

use std::{ffi::OsStr, fs, path::Path, process::Command};

#[test]
fn broker_rejects_invalid_arguments_without_output() {
    let profile_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    // Use an existing non-executable file so a validation regression cannot
    // start a real browser.
    let manifest = profile_dir.join("Cargo.toml");
    let before = fs::read(&manifest).unwrap();
    let program = manifest.as_os_str();
    let profile = profile_dir.as_os_str();
    let url = OsStr::new("about:blank");
    let cases: [(&str, &[&OsStr]); 5] = [
        ("missing URL", &[program, profile]),
        (
            "extra argument",
            &[program, profile, url, OsStr::new("extra")],
        ),
        (
            "invalid URL",
            &[program, profile, OsStr::new("file:///manual")],
        ),
        ("empty profile path", &[program, OsStr::new(""), url]),
        ("profile path is a file", &[program, program, url]),
    ];

    for (case, args) in cases {
        let output = Command::new(env!("CARGO_BIN_EXE_gentle-shell-gpui"))
            .arg("--manual-browser-broker")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{case}: {output:?}");
        assert!(output.stdout.is_empty(), "{case}: {output:?}");
        assert!(output.stderr.is_empty(), "{case}: {output:?}");
        assert_eq!(fs::read(&manifest).unwrap(), before, "{case}");
    }
}
