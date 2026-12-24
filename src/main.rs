//! Claude and Antigravity usage limits in one line: `record` saves them, `show` prints them.

mod clock;
mod limits;
mod line;
mod live;
mod store;

use std::env;
use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use limits::Limits;

const USAGE: &str = "usage: tally [show]    print every account's saved limits
       tally prompt    the same for a shell prompt: coloured although stdout is a pipe
       tally now       ask Claude Code and agy for live limits, then print them
       tally refresh   the same without printing, once for shells opened together
       tally record    save the limits in a Claude Code status line payload on stdin
       tally record agy  the same for the Antigravity CLI";

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let args: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
    let args: Vec<_> = args.iter().map(|a| a.as_ref()).collect();
    match args.as_slice() {
        [] | ["show"] => show(io::stdout().is_terminal()),
        ["prompt"] => show(true),
        ["now"] => return show_live(),
        ["refresh"] => {
            if let Some(paths) = paths() {
                let _ = live::refresh_if_due(&paths, now());
            }
        }
        ["record"] => record(
            store::claude_account(env::var_os("CLAUDE_CONFIG_DIR").as_deref()),
            Limits::from_claude,
        ),
        ["record", "agy"] => record(Some(store::AGY_ACCOUNT.to_owned()), Limits::from_agy),
        ["help" | "-h" | "--help"] => println!("{USAGE}"),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}

/// Prints the line, or nothing when no account has saved limits. `NO_COLOR` always wins.
fn show(colour: bool) {
    let Some(live::Paths { state: dir, .. }) = paths() else {
        return;
    };
    let now = now();
    let colour = colour && env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    let line = line::render(&store::load_all(&dir, now), now, colour, clock::local_time);
    if !line.is_empty() {
        // A closed terminal is no reason to complain while a shell starts.
        let _ = writeln!(io::stdout(), "{line}");
    }
}

/// Prints the line with live limits. Names the accounts that gave none, and fails if there are any.
fn show_live() -> ExitCode {
    let failed = paths().map_or_else(Vec::new, |paths| live::refresh(&paths, now()));
    show(io::stdout().is_terminal());
    if failed.is_empty() {
        return ExitCode::SUCCESS;
    }
    eprintln!("tally: no live limits for {}", failed.join(", "));
    ExitCode::FAILURE
}

/// Saves the payload on stdin. Silent on every failure: it runs inside another program's UI.
fn record(account: Option<String>, read: fn(&[u8], i64) -> Limits) {
    let mut payload = Vec::new();
    if io::stdin().read_to_end(&mut payload).is_err() {
        return;
    }
    let (Some(live::Paths { state: dir, .. }), Some(account)) = (paths(), account) else {
        return;
    };
    let now = now();
    let _ = store::save(&dir, &account, read(&payload, now), now);
}

fn paths() -> Option<live::Paths> {
    let home = PathBuf::from(env::var_os("HOME").filter(|h| !h.is_empty())?);
    let state = home.join(".local/state/tally");
    Some(live::Paths { home, state })
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
