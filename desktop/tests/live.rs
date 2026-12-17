use std::path::Path;
use std::process::Command;

/// `desktop live` against an options file that holds `text`; the add-on is never dialled,
/// because the token is read first.
fn live(name: &str, text: &str) -> std::process::Output {
    let file = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("desktop-live-{name}.json"));
    std::fs::write(&file, text).unwrap();
    Command::new(env!("CARGO_BIN_EXE_desktop"))
        .args(["live", "--host", "addon.invalid", "--options"])
        .arg(&file)
        .output()
        .unwrap()
}

#[test]
fn options_without_a_device_token_fail_clearly_and_are_not_printed() {
    let out = live("missing", r#"{"other": "invented-value"}"#);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("device_token is not set"), "{stderr}");
    assert!(!stderr.contains("invented-value"), "{stderr}");
}

#[test]
fn a_missing_host_is_a_usage_error() {
    let out = Command::new(env!("CARGO_BIN_EXE_desktop"))
        .args(["live", "--options", "x.json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}
