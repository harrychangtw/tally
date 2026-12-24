//! The binary as Claude Code and a shell run it.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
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
        .env("PATH", home.join("bin"))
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

/// What was printed, less the reset times, which depend on when and where the test runs.
fn without_times(shown: &Output) -> String {
    let text = String::from_utf8_lossy(&shown.stdout);
    let mut parts = text.split(" (");
    let first = parts.next().unwrap().to_owned();
    parts.fold(first, |line, part| line + part.split_once(')').unwrap().1)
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
    assert_eq!(without_times(&shown), "claude 55% · 66%   org 43% · 29%\n");
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn records_agy_apart_from_claude() {
    let home = test_home("agy");
    let quota = r#"{"quota":{"gemini-weekly":{"remaining_fraction":0.5,"reset_time":"2000-01-01T00:00:00Z"}}}"#;
    assert_silent(&tally(&home, &["record", "agy"], None, quota));
    assert_silent(&tally(&home, &["record"], None, &payload(5, 6)));
    let shown = tally(&home, &[], None, "");
    assert_eq!(without_times(&shown), "claude 5% · 6%   agy – · –\n");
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

/// A stand-in for a command line tool, which counts its runs in `<name>.runs`.
fn fake_tool(home: &Path, name: &str, script: &str) {
    let path = home.join("bin").join(name);
    fs::create_dir_all(home.join("bin")).unwrap();
    let runs = home.join(format!("{name}.runs"));
    let script = format!("#!/bin/sh\necho run >> '{}'\n{script}\n", runs.display());
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn runs(home: &Path, name: &str) -> usize {
    fs::read_to_string(home.join(format!("{name}.runs"))).map_or(0, |text| text.lines().count())
}

#[test]
fn now_asks_every_account_and_names_the_silent_ones() {
    let home = test_home("now");
    fs::create_dir_all(home.join(".claude-org")).unwrap();
    // The account is in the answer, so a mix-up would show.
    let script = r#"case "$CLAUDE_CONFIG_DIR" in *-org) five=7;; "") five=3;; esac
echo "Current session: $five% used"
echo "Current week (all models): 0% used""#;
    fake_tool(&home, "claude", script);
    tally(&home, &["record"], None, &payload(5, 6));
    tally(&home, &["record"], Some("/x/.claude-org"), &payload(8, 9));
    let shown = tally(&home, &["now"], Some("/x/.claude-org"), "");
    // Without a reset time only 0% is believable, so the 5-hour numbers stay as saved.
    assert_eq!(without_times(&shown), "claude 5% · 0%   org 8% · 0%\n");
    assert_eq!(shown.status.code(), Some(1));
    let error = String::from_utf8(shown.stderr).unwrap();
    assert_eq!(error, "tally: no live limits for claude, org\n");
    fake_tool(
        &home,
        "claude",
        &script
            .replace("five=7", "five=0")
            .replace("five=3", "five=0"),
    );
    let shown = tally(&home, &["now"], None, "");
    assert_eq!(without_times(&shown), "claude 0% · 0%   org 0% · 0%\n");
    assert!(shown.status.success() && shown.stderr.is_empty());
    fs::remove_dir_all(home).unwrap();
}

#[test]
fn refresh_is_silent_and_shared_by_shells_opened_together() {
    let home = test_home("refresh");
    fake_tool(&home, "claude", "echo broken; exit 1");
    tally(&home, &["record"], None, &payload(5, 6));
    assert_eq!(runs(&home, "claude"), 0);
    assert_silent(&tally(&home, &["refresh"], None, ""));
    assert_silent(&tally(&home, &["refresh"], None, ""));
    assert_eq!(runs(&home, "claude"), 1);
    let shown = tally(&home, &[], None, "");
    assert_eq!(without_times(&shown), "claude 5% · 6%\n");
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
