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

#[test]
fn broker_distinguishes_missing_profile_from_dangling_link() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let missing = std::env::temp_dir().join(format!(
        "manual-browser-profile-{}-{nonce}",
        std::process::id()
    ));
    let run = |profile: &Path| {
        Command::new(env!("CARGO_BIN_EXE_gentle-shell-gpui"))
            .arg("--manual-browser-broker")
            .arg(&manifest)
            .arg(profile)
            .arg("about:blank")
            .output()
            .unwrap()
    };

    // A missing profile passes validation; the launch then fails because the
    // program is a manifest, not a browser.
    let output = run(&missing);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.starts_with(b"Manual browser broker: "));
    assert!(!missing.exists());

    let link = missing.with_extension("link");
    if let Err(error) = std::os::windows::fs::symlink_file(&missing, &link) {
        assert_eq!(error.raw_os_error(), Some(1314), "{error}");
        return; // This Windows runner cannot create symlinks.
    }
    let output = run(&link);
    fs::remove_file(&link).unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}
