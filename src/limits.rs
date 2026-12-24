//! The two usage windows of one account, and which of two readings to keep.

use serde_json::Value;

/// No window is longer than a week; a reset further away than this is not a real one.
const MAX_RESET_AHEAD: i64 = 8 * 24 * 3600;
/// Resets closer together than this belong to the same window.
const SAME_WINDOW: i64 = 60;

/// One reading of one usage window. Times are Unix seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    pub used_percent: f64,
    pub resets_at: i64,
    pub seen_at: i64,
}

/// The limits of one account. A window that was never seen is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limits {
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
}

impl Window {
    /// A window, or `None` when the values cannot be a real reading at `now`.
    pub fn new(used_percent: f64, resets_at: i64, seen_at: i64, now: i64) -> Option<Self> {
        let plausible = used_percent.is_finite()
            && used_percent >= 0.0
            && resets_at > 0
            && resets_at <= now.saturating_add(MAX_RESET_AHEAD);
        plausible.then_some(Self {
            used_percent,
            resets_at,
            seen_at,
        })
    }

    pub fn has_reset(&self, now: i64) -> bool {
        self.resets_at <= now
    }

    /// The newer of two readings. An idle session can repeat an old payload at any time, so
    /// arrival order proves nothing: the later window wins, and usage only grows within one.
    fn newer(self, other: Self) -> Self {
        let ahead = other.resets_at.saturating_sub(self.resets_at);
        let other_wins = if ahead.saturating_abs() > SAME_WINDOW {
            ahead > 0
        } else if other.used_percent == self.used_percent {
            other.seen_at > self.seen_at
        } else {
            other.used_percent > self.used_percent
        };
        if other_wins { other } else { self }
    }
}

impl Limits {
    /// Reads `rate_limits` from a Claude Code status line payload; whatever is missing or malformed is `None`.
    pub fn from_claude(payload: &[u8], now: i64) -> Self {
        let payload: Value = serde_json::from_slice(payload).unwrap_or_default();
        let window = |name: &str| {
            let window = &payload["rate_limits"][name];
            let resets_at = window["resets_at"].as_f64()? as i64;
            Window::new(window["used_percentage"].as_f64()?, resets_at, now, now)
        };
        Self {
            five_hour: window("five_hour"),
            seven_day: window("seven_day"),
        }
    }

    /// Reads the Gemini `quota` from an Antigravity CLI status line payload, which says what is
    /// left, not what is used. A bucket without a reset time has not been used: `None`.
    pub fn from_agy(payload: &[u8], now: i64) -> Self {
        let payload: Value = serde_json::from_slice(payload).unwrap_or_default();
        let window = |name: &str| {
            let bucket = &payload["quota"][name];
            let used_percent = (1.0 - bucket["remaining_fraction"].as_f64()?) * 100.0;
            let resets_at = unix_from_utc(bucket["reset_time"].as_str()?)?;
            Window::new(used_percent, resets_at, now, now)
        };
        Self {
            five_hour: window("gemini-5h"),
            seven_day: window("gemini-weekly"),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.five_hour.is_none() && self.seven_day.is_none()
    }

    /// Combines two readings window by window, keeping the newer one of each.
    pub fn merge(self, other: Self) -> Self {
        let pick = |a: Option<Window>, b: Option<Window>| match (a, b) {
            (Some(a), Some(b)) => Some(a.newer(b)),
            (a, b) => a.or(b),
        };
        Self {
            five_hour: pick(self.five_hour, other.five_hour),
            seven_day: pick(self.seven_day, other.seven_day),
        }
    }
}

/// Unix seconds of a time written like `2026-12-24T10:04:54Z`.
fn unix_from_utc(text: &str) -> Option<i64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let numbers = |text: &str, separator| -> Option<[i64; 3]> {
        let parts: Result<Vec<u16>, _> = text.split(separator).map(str::parse).collect();
        parts
            .ok()?
            .try_into()
            .ok()
            .map(|p: [u16; 3]| p.map(i64::from))
    };
    let [year, month, day] = numbers(date, '-')?;
    // Whole seconds are enough.
    let [hour, minute, second] = numbers(time.split('.').next()?, ':')?;
    let in_range = (1970..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second <= 60;
    // Years start in March here, so a leap day is the last day of its year.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    in_range.then_some(((days * 24 + hour) * 60 + minute) * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_098_568;

    fn window(used_percent: f64, resets_at: i64, seen_at: i64) -> Window {
        Window {
            used_percent,
            resets_at,
            seen_at,
        }
    }

    #[test]
    fn payload_with_both_windows() {
        let payload = br#"{"version":"2.1.352","rate_limits":{
            "five_hour":{"used_percentage":55,"resets_at":1798102200},
            "seven_day":{"used_percentage":66.5,"resets_at":1798221600}}}"#;
        let limits = Limits::from_claude(payload, NOW);
        assert_eq!(limits.five_hour, Some(window(55.0, 1_798_102_200, NOW)));
        assert_eq!(limits.seven_day, Some(window(66.5, 1_798_221_600, NOW)));
    }

    #[test]
    fn each_window_may_be_absent_alone() {
        let payload =
            br#"{"rate_limits":{"seven_day":{"used_percentage":1,"resets_at":1798221600}}}"#;
        let limits = Limits::from_claude(payload, NOW);
        assert_eq!(limits.five_hour, None);
        assert!(limits.seven_day.is_some());
    }

    #[test]
    fn unusable_payloads_are_empty() {
        for payload in [
            "",
            "not json",
            "[]",
            "{}",
            r#"{"rate_limits":null}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":5}}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":"5","resets_at":1798102200}}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":-1,"resets_at":1798102200}}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":5,"resets_at":1798102200000}}}"#,
        ] {
            assert!(
                Limits::from_claude(payload.as_bytes(), NOW).is_empty(),
                "{payload}"
            );
        }
    }

    #[test]
    fn agy_quota_is_turned_into_percent_used() {
        let payload = br#"{"quota":{
            "3p-5h":{"remaining_fraction":0.1,"reset_time":"2026-12-24T09:00:00Z"},
            "gemini-5h":{"remaining_fraction":0.75,"reset_time":"2026-12-24T10:04:54Z"},
            "gemini-weekly":{"remaining_fraction":0.5,"reset_time":"2026-12-28T12:33:28Z"}}}"#;
        let limits = Limits::from_agy(payload, NOW);
        assert_eq!(limits.five_hour, Some(window(25.0, 1_798_106_694, NOW)));
        assert_eq!(limits.seven_day, Some(window(50.0, 1_798_461_208, NOW)));
    }

    #[test]
    fn unusable_agy_payloads_are_empty() {
        for payload in [
            "",
            r#"{"quota":null}"#,
            r#"{"quota":{"gemini-5h":{"remaining_fraction":1}}}"#,
            r#"{"quota":{"gemini-5h":{"remaining_fraction":1,"reset_time":"soon"}}}"#,
        ] {
            assert!(
                Limits::from_agy(payload.as_bytes(), NOW).is_empty(),
                "{payload}"
            );
        }
    }

    #[test]
    fn utc_times() {
        for (text, unix) in [
            ("1970-01-01T00:00:00Z", Some(0)),
            ("2000-02-29T23:59:59Z", Some(951_868_799)),
            ("2000-03-01T00:00:00Z", Some(951_868_800)),
            ("2026-12-24T10:04:54.250Z", Some(1_798_106_694)),
            ("2027-01-01T00:00:00Z", Some(1_798_761_600)),
            ("2026-13-01T00:00:00Z", None),
            ("2026-12-24T10:04:54+08:00", None),
            ("2026-12-24", None),
            ("", None),
        ] {
            assert_eq!(unix_from_utc(text), unix, "{text}");
        }
    }

    #[test]
    fn a_window_resets_at_its_reset_time() {
        assert!(!window(5.0, NOW + 1, NOW).has_reset(NOW));
        assert!(window(5.0, NOW, NOW).has_reset(NOW));
    }

    #[test]
    fn newer_reading_wins_in_either_order() {
        let old = window(90.0, NOW, NOW - 100);
        let same_window_more_used = window(91.0, NOW + 1, NOW - 200);
        let next_window = window(2.0, NOW + 18_000, NOW);
        for (a, b, newer) in [
            (old, same_window_more_used, same_window_more_used),
            (old, next_window, next_window),
            (same_window_more_used, next_window, next_window),
        ] {
            assert_eq!(a.newer(b), newer);
            assert_eq!(b.newer(a), newer);
        }
    }

    #[test]
    fn an_equal_reading_refreshes_the_time_seen() {
        let (early, late) = (window(9.0, NOW, 1), window(9.0, NOW, 2));
        assert_eq!(early.newer(late), late);
        assert_eq!(late.newer(early), late);
    }

    #[test]
    fn merge_keeps_a_window_the_other_reading_lacks() {
        let five = Limits {
            five_hour: Some(window(5.0, NOW, NOW)),
            seven_day: None,
        };
        let seven = Limits {
            five_hour: None,
            seven_day: Some(window(7.0, NOW, NOW)),
        };
        let both = Limits {
            five_hour: five.five_hour,
            seven_day: seven.seven_day,
        };
        assert_eq!(five.merge(seven), both);
        assert_eq!(both.merge(Limits::default()), both);
    }
}
