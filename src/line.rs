//! The printed line: `claude 56% · 67%   org 91% (4:50pm) · 29% (3h)`.

use crate::clock::LocalTime;
use crate::limits::{Limits, Window};

const WARN_PERCENT: f64 = 80.0;
const CRITICAL_PERCENT: f64 = 95.0;
const MINUTE: i64 = 60;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// A reading older than this shows its age and is dimmed.
const OLD: i64 = 5 * MINUTE;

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
    let window = |window: Option<Window>, old: bool| {
        let Some(window) = window.filter(|w| !w.has_reset(now)) else {
            return paint(DIM, "–");
        };
        // Compared as printed, so 79.6 is both shown and coloured as 80%.
        let percent = window.used_percent.round();
        let text = format!("{percent}%");
        if percent < WARN_PERCENT {
            return if old { paint(DIM, &text) } else { text };
        }
        let code = if percent < CRITICAL_PERCENT {
            YELLOW
        } else {
            RED
        };
        let reset = local_time(window.resets_at)
            .map(|at| format!(" ({})", reset_text(at, window.resets_at - now)))
            .unwrap_or_default();
        paint(code, &text) + &paint(DIM, &reset)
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
            window(limits.five_hour, old),
            paint(DIM, " · "),
            window(limits.seven_day, old),
        )
    };
    accounts.iter().map(account).collect::<Vec<_>>().join("   ")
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
            "claude 56% · 67%   org 43% · 0%"
        );
        assert_eq!(render(&[], NOW, true, clock), "");
    }

    #[test]
    fn reset_time_appears_from_80_percent() {
        let line = |five| plain(limits((five, NOW + HOUR), (10.0, NOW + HOUR), NOW));
        assert_eq!(line(79.4), "org 79% · 10%");
        assert_eq!(line(79.6), "org 80% (4:50pm) · 10%");
        assert_eq!(line(100.0), "org 100% (4:50pm) · 10%");
        let weekly = plain(limits((10.0, NOW + HOUR), (91.0, NOW + 2 * DAY), NOW));
        assert_eq!(weekly, "org 10% · 91% (Sat 4:50pm)");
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
        assert_eq!(line(5 * MINUTE), "org 1% · 2%");
        assert_eq!(line(5 * MINUTE + 1), "org 1% · 2% (5m)");
        assert_eq!(line(HOUR - 1), "org 1% · 2% (59m)");
        assert_eq!(line(HOUR), "org 1% · 2% (1h)");
        assert_eq!(line(2 * DAY - 1), "org 1% · 2% (47h)");
        assert_eq!(line(2 * DAY), "org 1% · 2% (2d)");
        assert_eq!(line(-HOUR), "org 1% · 2%");
    }

    #[test]
    fn age_is_that_of_the_oldest_window_on_display() {
        let mut mixed = limits((1.0, NOW + 1), (2.0, NOW + 1), NOW);
        mixed.seven_day.as_mut().unwrap().seen_at = NOW - 3 * HOUR;
        assert_eq!(plain(mixed), "org 1% · 2% (3h)");
        mixed.seven_day.as_mut().unwrap().resets_at = NOW;
        assert_eq!(plain(mixed), "org 1% · –");
    }

    #[test]
    fn colours_follow_the_shown_percentage() {
        let line = |five| {
            let limits = limits((five, NOW + HOUR), (1.0, NOW + HOUR), NOW);
            render(&[("org".to_owned(), limits)], NOW, true, clock)
        };
        assert!(line(79.0).starts_with("\x1b[2morg\x1b[0m 79%\x1b[2m · "));
        assert!(line(80.0).contains("\x1b[33m80%\x1b[0m\x1b[2m (4:50pm)\x1b[0m"));
        assert!(line(94.4).contains("\x1b[33m94%"));
        assert!(line(95.0).contains("\x1b[31m95%"));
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
