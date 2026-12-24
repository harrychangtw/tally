//! Saved limits: one small text file per account.
//!
//! Each line is `<window> <used percent> <resets at> <seen at>`.

use std::ffi::OsStr;
use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;
use std::thread;
use std::time::Duration;

use crate::limits::{Limits, Window};

const EXTENSION: &str = "limits";
/// The account in `~/.claude`.
pub const DEFAULT_ACCOUNT: &str = "claude";
/// The Antigravity CLI, which has one account.
pub const AGY_ACCOUNT: &str = "agy";
const LOCK_TRIES: u32 = 100;
const LOCK_PAUSE: Duration = Duration::from_millis(10);

/// The short name of the account behind a `CLAUDE_CONFIG_DIR`: `~/.claude-org` is `org`, and
/// `~/.claude` or no value is `claude`.
pub fn claude_account(config_dir: Option<&OsStr>) -> Option<String> {
    let Some(dir) = config_dir.filter(|d| !d.is_empty()) else {
        return Some(DEFAULT_ACCOUNT.to_owned());
    };
    let name = Path::new(dir).file_name()?.to_string_lossy();
    let name = name.trim_start_matches('.');
    let name = name.strip_prefix("claude-").unwrap_or(name);
    (!name.is_empty()).then(|| name.to_owned())
}

/// Merges a reading into the account's file: only what is newer is kept.
pub fn save(dir: &Path, account: &str, reading: Limits, now: i64) -> io::Result<()> {
    update(dir, account, reading, now, Limits::merge)
}

/// Saves a reading known to be live: it replaces what was saved before it, even when it is lower.
pub fn save_live(dir: &Path, account: &str, reading: Limits, now: i64) -> io::Result<()> {
    update(dir, account, reading, now, |saved, live| {
        live.replace(saved)
    })
}

/// Combines a reading with the account's file. A lock covers the read and the write, and a rename
/// replaces the file whole, so parallel sessions lose nothing and `load_all` needs no lock.
fn update(
    dir: &Path,
    account: &str,
    reading: Limits,
    now: i64,
    combine: impl Fn(Limits, Limits) -> Limits,
) -> io::Result<()> {
    if reading.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let lock = File::create(dir.join(format!("{account}.lock")))?;
    lock_briefly(&lock)?;
    let path = dir.join(format!("{account}.{EXTENSION}"));
    let saved = match fs::read(&path) {
        Ok(bytes) => parse(&bytes, now),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Limits::default(),
        // It may hold a newer reading than this one, so leave it alone.
        Err(error) => return Err(error),
    };
    let merged = combine(saved, reading);
    if merged == saved {
        return Ok(());
    }
    let temporary = dir.join(format!("{account}.tmp"));
    fs::write(&temporary, to_text(&merged))?;
    fs::rename(&temporary, &path)
}

/// Every account with saved limits: `claude` first, `agy` last, the others by name.
pub fn load_all(dir: &Path, now: i64) -> Vec<(String, Limits)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut accounts: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != EXTENSION {
                return None;
            }
            let limits = parse(&fs::read(&path).ok()?, now);
            let name = path.file_stem()?.to_string_lossy().into_owned();
            (!limits.is_empty()).then_some((name, limits))
        })
        .collect();
    let rank = |name: &str| match name {
        DEFAULT_ACCOUNT => 0,
        AGY_ACCOUNT => 2,
        _ => 1,
    };
    accounts.sort_by(|(a, _), (b, _)| (rank(a), a).cmp(&(rank(b), b)));
    accounts
}

/// Takes the lock, or gives up after a second: a suspended session may hold it for good.
fn lock_briefly(lock: &File) -> io::Result<()> {
    for _ in 0..LOCK_TRIES {
        match lock.try_lock() {
            Err(TryLockError::WouldBlock) => thread::sleep(LOCK_PAUSE),
            Err(TryLockError::Error(error)) => return Err(error),
            Ok(()) => return Ok(()),
        }
    }
    Err(io::ErrorKind::WouldBlock.into())
}

/// Reads a saved file's contents. A damaged line counts as never seen.
fn parse(bytes: &[u8], now: i64) -> Limits {
    let mut limits = Limits::default();
    for line in String::from_utf8_lossy(bytes).lines() {
        match parse_line(line, now) {
            Some(("five_hour", window)) => limits.five_hour = Some(window),
            Some(("seven_day", window)) => limits.seven_day = Some(window),
            _ => {}
        }
    }
    limits
}

fn parse_line(line: &str, now: i64) -> Option<(&str, Window)> {
    let mut fields = line.split(' ');
    let name = fields.next()?;
    let used_percent = fields.next()?.parse().ok()?;
    let resets_at = fields.next()?.parse().ok()?;
    let seen_at = fields.next()?.parse().ok()?;
    Some((name, Window::new(used_percent, resets_at, seen_at, now)?))
}

fn to_text(limits: &Limits) -> String {
    [
        ("five_hour", limits.five_hour),
        ("seven_day", limits.seven_day),
    ]
    .into_iter()
    .filter_map(|(name, window)| {
        let w = window?;
        Some(format!(
            "{name} {} {} {}\n",
            w.used_percent, w.resets_at, w.seen_at
        ))
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const NOW: i64 = 1_798_098_568;

    /// An empty directory of its own for each test.
    fn test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tally-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn reading(five: f64, seven: f64) -> Limits {
        Limits {
            five_hour: Window::new(five, NOW + 3600, NOW, NOW),
            seven_day: Window::new(seven, NOW + 86_400, NOW, NOW),
        }
    }

    #[test]
    fn account_names() {
        for (dir, name) in [
            (None, Some("claude")),
            (Some(""), Some("claude")),
            (Some("/Users/x/.claude"), Some("claude")),
            (Some("/Users/x/.claude-org"), Some("org")),
            (Some("/Users/x/.claude-org/"), Some("org")),
            (Some("/Users/x/work"), Some("work")),
            (Some("/"), None),
        ] {
            assert_eq!(
                claude_account(dir.map(OsStr::new)).as_deref(),
                name,
                "{dir:?}"
            );
        }
    }

    #[test]
    fn lists_claude_first_and_agy_last() {
        let dir = test_dir("list");
        for account in ["beta", "agy", "claude", "alpha"] {
            save(&dir, account, reading(41.5, 28.0), NOW).unwrap();
        }
        let all = load_all(&dir, NOW);
        let names: Vec<_> = all.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["claude", "alpha", "beta", "agy"]);
        assert_eq!(all[0].1, reading(41.5, 28.0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nothing_saved_is_an_empty_list() {
        let dir = test_dir("none");
        assert!(load_all(&dir, NOW).is_empty());
        save(&dir, "claude", Limits::default(), NOW).unwrap();
        assert!(!dir.exists());
    }

    #[test]
    fn old_and_absent_readings_do_not_overwrite() {
        let dir = test_dir("old");
        save(&dir, "claude", reading(50.0, 60.0), NOW).unwrap();
        save(&dir, "claude", reading(40.0, 59.0), NOW + 5).unwrap();
        save(&dir, "claude", Limits::default(), NOW + 6).unwrap();
        assert_eq!(load_all(&dir, NOW)[0].1, reading(50.0, 60.0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_live_reading_replaces_a_higher_one() {
        let dir = test_dir("live");
        save(&dir, "claude", reading(50.0, 60.0), NOW).unwrap();
        let live = Limits {
            seven_day: None,
            ..reading(40.0, 0.0)
        };
        save_live(&dir, "claude", live, NOW).unwrap();
        save_live(&dir, "claude", Limits::default(), NOW).unwrap();
        assert_eq!(load_all(&dir, NOW)[0].1, reading(40.0, 60.0));
        // A slow refresh that started before the saved reading does not lower it.
        let mut slow = reading(30.0, 61.0);
        slow.five_hour.as_mut().unwrap().seen_at -= 10;
        slow.seven_day.as_mut().unwrap().seen_at -= 10;
        save_live(&dir, "claude", slow, NOW).unwrap();
        let saved = load_all(&dir, NOW)[0].1;
        assert_eq!(saved.five_hour, reading(40.0, 0.0).five_hour);
        assert_eq!(saved.seven_day.unwrap().used_percent, 61.0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_file_is_ignored_then_repaired() {
        let dir = test_dir("damaged");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("claude.limits");
        for damage in [
            &b""[..],
            b"\xff\xfe\x00",
            b"five_hour",
            b"five_hour 50",
            b"five_hour NaN 1798102200 1798098568\n",
            b"five_hour 50 99999999999999 1798098568\n",
        ] {
            fs::write(&path, damage).unwrap();
            assert!(load_all(&dir, NOW).is_empty(), "{damage:?}");
        }
        save(&dir, "claude", reading(3.0, 4.0), NOW).unwrap();
        assert_eq!(load_all(&dir, NOW)[0].1, reading(3.0, 4.0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn one_damaged_line_keeps_the_other() {
        let dir = test_dir("line");
        fs::create_dir_all(&dir).unwrap();
        let text = "five_hour x\nseven_day 4 1798102200 1798098568\n";
        fs::write(dir.join("claude.limits"), text).unwrap();
        let limits = load_all(&dir, NOW)[0].1;
        assert_eq!(limits.five_hour, None);
        assert_eq!(limits.seven_day.unwrap().used_percent, 4.0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_unreadable_file_is_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = test_dir("unreadable");
        save(&dir, "claude", reading(50.0, 60.0), NOW).unwrap();
        let path = dir.join("claude.limits");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        assert!(save(&dir, "claude", reading(40.0, 59.0), NOW).is_err());
        assert!(load_all(&dir, NOW).is_empty());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(load_all(&dir, NOW)[0].1, reading(50.0, 60.0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_lock_held_for_good_does_not_block_forever() {
        let dir = test_dir("held");
        fs::create_dir_all(&dir).unwrap();
        let held = File::create(dir.join("claude.lock")).unwrap();
        held.lock().unwrap();
        let error = save(&dir, "claude", reading(1.0, 2.0), NOW).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
        drop(held);
        save(&dir, "claude", reading(1.0, 2.0), NOW).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn parallel_writers_keep_the_highest_of_each_window() {
        let dir = test_dir("parallel");
        thread::scope(|scope| {
            for writer in 0..8 {
                let dir = &dir;
                scope.spawn(move || {
                    for step in 0..50 {
                        let n = f64::from(writer * 50 + step);
                        save(dir, "claude", reading(n / 4.0, (399.0 - n) / 4.0), NOW).unwrap();
                        let seen = load_all(dir, NOW);
                        let limits = seen[0].1;
                        assert!(limits.five_hour.is_some() && limits.seven_day.is_some());
                    }
                });
            }
        });
        assert_eq!(load_all(&dir, NOW)[0].1, reading(99.75, 99.75));
        fs::remove_dir_all(dir).unwrap();
    }
}
