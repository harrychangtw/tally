//! Live limits, asked from the official command line tools: no tokens, and no login read here.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use crate::limits::Limits;
use crate::store::{self, AGY_ACCOUNT, DEFAULT_ACCOUNT};

/// Shells opened within this many seconds of each other share one refresh.
const PAUSE: i64 = 15;
/// A tool that takes longer than this is stuck.
const TIMEOUT: Duration = Duration::from_secs(20);

/// Where a refresh finds the accounts and keeps its state.
pub struct Paths {
    pub home: PathBuf,
    pub state: PathBuf,
}

/// Refreshes every saved account, unless another refresh runs or started a moment ago.
pub fn refresh_if_due(paths: &Paths, now: i64) -> io::Result<()> {
    fs::create_dir_all(&paths.state)?;
    // Account names never start with a dot, so these two files cannot belong to one.
    // The lock is held until this process ends, so that two shells opened together refresh once.
    let lock = File::create(paths.state.join(".refresh.lock"))?;
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let stamp = paths.state.join(".refresh.last");
    let last = fs::read_to_string(&stamp)
        .ok()
        .and_then(|text| text.trim().parse::<i64>().ok());
    if last.is_some_and(|last| last.abs_diff(now) < PAUSE.unsigned_abs()) {
        return Ok(());
    }
    // Written first, so that a failing refresh is not tried again by every shell.
    fs::write(stamp, now.to_string())?;
    refresh(paths, now);
    Ok(())
}

/// Refreshes every saved account at once and returns the names of those that gave no answer.
pub fn refresh(paths: &Paths, now: i64) -> Vec<String> {
    let accounts = store::load_all(&paths.state, now);
    thread::scope(|scope| {
        let jobs: Vec<_> = accounts
            .into_iter()
            .map(|(name, _)| {
                let job = scope.spawn({
                    let name = name.clone();
                    move || refresh_account(paths, &name, now)
                });
                (name, job)
            })
            .collect();
        jobs.into_iter()
            .filter_map(|(name, job)| (!job.join().unwrap_or(false)).then_some(name))
            .collect()
    })
}

/// Whether both of the account's windows were read and saved.
fn refresh_account(paths: &Paths, name: &str, now: i64) -> bool {
    let limits = if name == AGY_ACCOUNT {
        let mut command = Command::new("agy");
        command.args(["usage", "--json"]);
        output(command, &paths.state).map(|o| Limits::from_agy_usage(&o, now))
    } else {
        claude_command(&paths.home, name)
            .and_then(|command| output(command, &paths.state))
            .map(|o| Limits::from_claude_usage(&o, now))
    };
    limits.is_some_and(|limits| {
        let complete = limits.five_hour.is_some() && limits.seven_day.is_some();
        store::save_live(&paths.state, name, limits, now).is_ok() && complete
    })
}

/// Claude Code's own usage report, without the user's settings, hooks and MCP servers.
/// `None` for an account whose directory is not `~/.claude-<name>`.
fn claude_command(home: &Path, name: &str) -> Option<Command> {
    let mut command = Command::new("claude");
    command.args(["-p", "/usage", "--no-session-persistence"]);
    command.args(["--strict-mcp-config", "--setting-sources", ""]);
    if name == DEFAULT_ACCOUNT {
        command.env_remove("CLAUDE_CONFIG_DIR");
    } else {
        let dir = home.join(format!(".claude-{name}"));
        if !dir.is_dir() {
            return None;
        }
        command.env("CLAUDE_CONFIG_DIR", dir);
    }
    Some(command)
}

/// What the command prints; `None` if it fails or does not finish in time.
fn output(mut command: Command, current_dir: &Path) -> Option<Vec<u8>> {
    let mut child = command
        .current_dir(current_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.read_to_end(&mut bytes);
        let _ = sender.send(read.map(|_| bytes));
    });
    let bytes = receiver.recv_timeout(TIMEOUT);
    if bytes.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    bytes.ok()?.ok().filter(|_| status.success())
}
