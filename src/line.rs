//! The printed line: `claude 31% (8pm) · 67%   org 62% (out ~7:20pm, resets 8pm) · 29%`.

use crate::clock::LocalTime;
use crate::limits::{Limits, Window};

const WARN_PERCENT: f64 = 80.0;
const CRITICAL_PERCENT: f64 = 95.0;
const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// A reading older than this shows its age, is dimmed and gives no projection.
const OLD: i64 = 5 * MINUTE;

const FIVE_HOURS: i64 = 5 * HOUR;
/// Earlier or lower than this, one big task would decide the projection.
const PACE_AFTER: i64 = 30 * MINUTE;
const PACE_FROM_PERCENT: f64 = 10.0;
/// Projections are rounded to this, to not look more exact than they are.
const PACE_STEP: i64 = 5 * MINUTE;

const DIM: &str = "2";
const YELLOW: &str = "33";
const RED: &str = "31";

/// All accounts on one line, five-hour window first; empty when there are none.
pub fn render(
    accounts: &[(String, Limits)],
    now: i64,
    colour: bool,
    local_time: impl Fn(i64) -> Option<LocalTime>,
) -> String {
    let paint = |code: &str, text: &str| match colour {
        true => format!("\x1b[{code}m{text}\x1b[0m"),
        false => text.to_owned(),
    };
    let time = |at: i64| local_time(at).map(|local| reset_text(local, at - now));
    let percent = |window: Window, old: bool| {
        // Compared as printed, so 79.6 is both shown and coloured as 80%.
        let percent = window.used_percent.round();
        let text = format!("{percent}%");
        if percent >= CRITICAL_PERCENT {
            paint(RED, &text)
        } else if percent >= WARN_PERCENT {
            paint(YELLOW, &text)
        } else if old {
            paint(DIM, &text)
        } else {
            text
        }
    };
    let five_hour = |window: Option<Window>, old: bool| {
        let Some(window) = window.filter(|w| !w.has_reset(now)) else {
            return paint(DIM, "–");
        };
        // At 0% the window may not have started, and its saved reset is then a placeholder.
        let reset = match window.used_percent > 0.0 {
            true => time(window.resets_at),
            false => None,
        };
        let suffix = match (reset, runs_out_at(window, now).and_then(time)) {
            (Some(reset), Some(out)) => {
                paint(DIM, " (")
                    + &paint(YELLOW, &format!("out ~{out}"))
                    + &paint(DIM, &format!(", resets {reset})"))
            }
            (Some(reset), None) => paint(DIM, &format!(" ({reset})")),
            (None, _) => String::new(),
        };
        percent(window, old) + &suffix
    };
    let seven_day = |window: Option<Window>, old: bool| {
        let Some(window) = window.filter(|w| !w.has_reset(now)) else {
            return paint(DIM, "–");
        };
        let reset = match window.used_percent.round() >= WARN_PERCENT {
            true => time(window.resets_at),
            false => None,
        };
        let suffix = reset.map(|reset| paint(DIM, &format!(" ({reset})")));
        percent(window, old) + &suffix.unwrap_or_default()
    };
    let account = |(name, limits): &(String, Limits)| {
        let age = age_text(limits, now);
        let old = age.is_some();
        let age = age
            .map(|age| paint(DIM, &format!(" ({age})")))
            .unwrap_or_default();
        format!(
            "{} {}{}{}{age}",
            paint(DIM, name),
            five_hour(limits.five_hour, old),
            paint(DIM, " · "),
            seven_day(limits.seven_day, old),
        )
    };
    accounts.iter().map(account).collect::<Vec<_>>().join("   ")
}

/// When a five-hour window reaches 100% at its average pace so far; `None` if it lasts until the
/// reset, is used up already, or the reading is too early, too low or too old to tell.
fn runs_out_at(window: Window, now: i64) -> Option<i64> {
    let started_at = window.resets_at - FIVE_HOURS;
    let elapsed = window.seen_at - started_at;
    let telling = elapsed >= PACE_AFTER
        && now - window.seen_at <= OLD
        && (PACE_FROM_PERCENT..100.0).contains(&window.used_percent);
    if !telling {
        return None;
    }
    let out = started_at + (elapsed as f64 * 100.0 / window.used_percent) as i64;
    let rounded = (out + PACE_STEP / 2).div_euclid(PACE_STEP) * PACE_STEP;
    (rounded < window.resets_at).then_some(rounded.max(now))
}

/// Age of the oldest percentage on display, once that is worth a warning.
fn age_text(limits: &Limits, now: i64) -> Option<String> {
    let oldest = [limits.five_hour, limits.seven_day]
        .into_iter()
        .flatten()
        .filter(|w| !w.has_reset(now))
        .map(|w| w.seen_at)
        .min()?;
    match now - oldest {
        ..=OLD => None,
        age if age < HOUR => Some(format!("{}m", age / MINUTE)),
        age if age < 2 * DAY => Some(format!("{}h", age / HOUR)),
        age => Some(format!("{}d", age / DAY)),
    }
}

/// `4:50pm` or `2am`, with the weekday when the reset is a day or more away.
fn reset_text(at: LocalTime, seconds_ahead: i64) -> String {
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    let day = match seconds_ahead {
        ..DAY => String::new(),
        _ => format!("{} ", WEEKDAYS[at.weekday % 7]),
    };
    let minute = match at.minute {
        0 => String::new(),
        minute => format!(":{minute:02}"),
    };
    let half = if at.hour < 12 { "am" } else { "pm" };
    format!("{day}{}{minute}{half}", (at.hour + 11) % 12 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_098_568;

    fn limits(five: (f64, i64), seven: (f64, i64), seen_at: i64) -> Limits {
        Limits {
            five_hour: Window::new(five.0, five.1, seen_at, NOW),
            seven_day: Window::new(seven.0, seven.1, seen_at, NOW),
        }
    }

    fn clock(_: i64) -> Option<LocalTime> {
        Some(LocalTime {
            weekday: 6,
            hour: 16,
            minute: 50,
        })
    }

    fn plain(limits: Limits) -> String {
        render(&[("org".to_owned(), limits)], NOW, false, clock)
    }

    #[test]
    fn accounts_share_one_line() {
        let ahead = NOW + HOUR;
        let accounts = [
            (
                "claude".to_owned(),
                limits((55.6, ahead), (67.0, ahead), NOW),
            ),
            ("org".to_owned(), limits((43.0, ahead), (0.0, ahead), NOW)),
        ];
        assert_eq!(
            render(&accounts, NOW, false, clock),
            "claude 56% (4:50pm) · 67%   org 43% (4:50pm) · 0%"
        );
        assert_eq!(render(&[], NOW, true, clock), "");
    }

    #[test]
    fn weekly_reset_time_appears_from_80_percent() {
        let line = |seven| plain(limits((0.0, NOW + HOUR), (seven, NOW + HOUR), NOW));
        assert_eq!(line(79.4), "org 0% · 79%");
        assert_eq!(line(79.6), "org 0% · 80% (4:50pm)");
        assert_eq!(line(100.0), "org 0% · 100% (4:50pm)");
        let weekly = plain(limits((10.0, NOW + HOUR), (91.0, NOW + 2 * DAY), NOW));
        assert_eq!(weekly, "org 10% (4:50pm) · 91% (Sat 4:50pm)");
    }

    #[test]
    fn five_hour_reset_time_needs_a_started_window() {
        let line = |five| plain(limits((five, NOW + HOUR), (1.0, NOW + HOUR), NOW));
        assert_eq!(line(0.0), "org 0% · 1%");
        assert_eq!(line(0.4), "org 0% (4:50pm) · 1%");
        assert_eq!(line(100.0), "org 100% (4:50pm) · 1%");
    }

    #[test]
    fn projection_shows_only_when_the_window_runs_out_early() {
        // 2h40 into the window.
        let reset = NOW + 140 * MINUTE;
        let line = |five, seen_at| plain(limits((five, reset), (1.0, reset), seen_at));
        assert_eq!(line(31.0, NOW), "org 31% (4:50pm) · 1%");
        assert_eq!(line(62.0, NOW), "org 62% (out ~4:50pm, resets 4:50pm) · 1%");
        assert_eq!(line(62.0, NOW - OLD - 1), "org 62% (4:50pm) · 1% (5m)");
    }

    #[test]
    fn pace() {
        const RESET: i64 = 1_798_113_600;
        const START: i64 = RESET - FIVE_HOURS;
        let out = |used, minutes: i64| {
            let now = START + minutes * MINUTE;
            let window = Window::new(used, RESET, now, now).unwrap();
            runs_out_at(window, now).map(|at| (at - START) / MINUTE)
        };
        assert_eq!(out(62.0, 160), Some(260));
        assert_eq!(out(50.0, 60), Some(120));
        // Exactly on pace, or so close that it rounds to the reset.
        assert_eq!(out(50.0, 150), None);
        assert_eq!(out(50.3, 150), None);
        // Too early, too low, used up.
        assert_eq!(out(50.0, 29), None);
        assert_eq!(out(50.0, 30), Some(60));
        assert_eq!(out(9.9, 30), None);
        assert_eq!(out(100.0, 160), None);
        // Rounding never puts it in the past.
        assert_eq!(out(99.9, 162), Some(162));
    }

    #[test]
    fn a_passed_reset_or_absent_window_is_a_dash() {
        assert_eq!(
            plain(limits((99.0, NOW), (10.0, NOW + 1), NOW)),
            "org – · 10%"
        );
        assert_eq!(
            plain(limits((99.0, NOW - 1), (99.0, NOW - 1), NOW - DAY)),
            "org – · –"
        );
        let absent = Limits {
            five_hour: None,
            ..limits((0.0, NOW), (10.0, NOW + 1), NOW)
        };
        assert_eq!(plain(absent), "org – · 10%");
    }

    #[test]
    fn age_appears_after_five_minutes() {
        let line = |age| plain(limits((1.0, NOW + 1), (2.0, NOW + 1), NOW - age));
        assert_eq!(line(5 * MINUTE), "org 1% (4:50pm) · 2%");
        assert_eq!(line(5 * MINUTE + 1), "org 1% (4:50pm) · 2% (5m)");
        assert_eq!(line(HOUR - 1), "org 1% (4:50pm) · 2% (59m)");
        assert_eq!(line(HOUR), "org 1% (4:50pm) · 2% (1h)");
        assert_eq!(line(2 * DAY - 1), "org 1% (4:50pm) · 2% (47h)");
        assert_eq!(line(2 * DAY), "org 1% (4:50pm) · 2% (2d)");
        assert_eq!(line(-HOUR), "org 1% (4:50pm) · 2%");
    }

    #[test]
    fn age_is_that_of_the_oldest_window_on_display() {
        let mut mixed = limits((1.0, NOW + 1), (2.0, NOW + 1), NOW);
        mixed.seven_day.as_mut().unwrap().seen_at = NOW - 3 * HOUR;
        assert_eq!(plain(mixed), "org 1% (4:50pm) · 2% (3h)");
        mixed.seven_day.as_mut().unwrap().resets_at = NOW;
        assert_eq!(plain(mixed), "org 1% (4:50pm) · –");
    }

    #[test]
    fn colours_follow_the_shown_percentage() {
        let line = |five| {
            let limits = limits((five, NOW + HOUR), (1.0, NOW + HOUR), NOW);
            render(&[("org".to_owned(), limits)], NOW, true, clock)
        };
        assert!(line(79.0).starts_with("\x1b[2morg\x1b[0m 79%\x1b[2m (4:50pm)\x1b[0m\x1b[2m · "));
        assert!(line(80.0).contains("\x1b[33m80%\x1b[0m\x1b[2m (4:50pm)\x1b[0m"));
        assert!(line(94.4).contains("\x1b[33m94%"));
        assert!(line(95.0).contains("\x1b[31m95%"));
        assert!(line(95.0).contains("\x1b[33mout ~4:50pm\x1b[0m\x1b[2m, resets 4:50pm)"));
    }

    #[test]
    fn an_old_percentage_is_dimmed() {
        let limits = limits((7.0, NOW + HOUR), (90.0, NOW + HOUR), NOW - HOUR);
        let line = render(&[("org".to_owned(), limits)], NOW, true, clock);
        assert!(line.contains("\x1b[2m7%\x1b[0m"));
        assert!(line.contains("\x1b[33m90%\x1b[0m"));
    }

    #[test]
    fn twelve_hour_clock() {
        let text = |hour, minute, ahead| {
            let at = LocalTime {
                weekday: 0,
                hour,
                minute,
            };
            reset_text(at, ahead)
        };
        assert_eq!(text(0, 0, 0), "12am");
        assert_eq!(text(2, 5, 0), "2:05am");
        assert_eq!(text(12, 0, DAY - 1), "12pm");
        assert_eq!(text(23, 59, DAY), "Sun 11:59pm");
    }
}
