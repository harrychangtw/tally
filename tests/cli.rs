//! The binary as Claude Code and a shell run it.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn test_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("tally-cli-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    home
}

fn tally(home: &Path, args: &[&str], config_dir: Option<&str>, input: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tally"));
    command
        .args(args)
        .env("HOME", home)
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("NO_COLOR");
    if let Some(dir) = config_dir {
        command.env("CLAUDE_CONFIG_DIR", dir);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // `show` may exit without reading its input.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

fn payload(five: u32, seven: u32) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let reset = now + 3600;
    format!(
        r#"{{"rate_limits":{{"five_hour":{{"used_percentage":{five},"resets_at":{reset}}},
        "seven_day":{{"used_percentage":{seven},"resets_at":{reset}}}}}}}"#
    )
}

fn assert_silent(output: &Output) {
    assert!(output.status.success());
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
}

#[test]
fn records_two_accounts_and_shows_them() {
    let home = test_home("two");
    assert_silent(&tally(
        &home,
        &["record"],
        Some("/x/.claude-org"),
        &payload(43, 29),
    ));
    assert_silent(&tally(&home, &["record"], None, &payload(55, 66)));
    let shown = tally(&home, &[], None, "");
    assert_eq!(
        String::from_utf8(shown.stdout).unwrap(),
        "claude 55% · 66%   org 43% · 29%\n"
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn records_agy_apart_from_claude() {
    let home = test_home("agy");
    let quota = r#"{"quota":{"gemini-weekly":{"remaining_fraction":0.5,"reset_time":"2000-01-01T00:00:00Z"}}}"#;
    assert_silent(&tally(&home, &["record", "agy"], None, quota));
    assert_silent(&tally(&home, &["record"], None, &payload(5, 6)));
    let shown = tally(&home, &[], None, "");
    assert_eq!(
        String::from_utf8(shown.stdout).unwrap(),
        "claude 5% · 6%   agy – · –\n"
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn prompt_is_coloured_through_a_pipe() {
    let home = test_home("prompt");
    assert_silent(&tally(&home, &["prompt"], None, ""));
    tally(&home, &["record"], None, &payload(96, 1));
    let shown = tally(&home, &["prompt"], None, "");
    assert!(
        String::from_utf8(shown.stdout)
            .unwrap()
            .contains("\x1b[31m96%\x1b[0m")
    );
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn stays_silent_without_data_or_a_place_to_save() {
    let home = test_home("silent");
    assert_silent(&tally(&home, &["show"], None, ""));
    assert_silent(&tally(&home, &["record"], None, "not json"));
    fs::write(home.join(".local"), "in the way").unwrap();
    assert_silent(&tally(&home, &["record"], None, &payload(1, 2)));
    assert_silent(&tally(&home, &[], None, ""));
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn an_unknown_command_fails_with_usage() {
    let output = tally(Path::new("/"), &["shwo"], None, "");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .starts_with("usage:")
    );
}
