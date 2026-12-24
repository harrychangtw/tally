//! Times of day: Unix seconds from and to what people read.

use std::mem::MaybeUninit;

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// A moment on the wall clock; `weekday` counts from Sunday.
#[derive(Clone, Copy)]
pub struct LocalTime {
    pub weekday: usize,
    pub hour: u32,
    pub minute: u32,
}

/// A Unix time on this Mac's clock.
pub fn local_time(unix: i64) -> Option<LocalTime> {
    let tm = local_tm(unix)?;
    Some(LocalTime {
        weekday: tm.tm_wday as usize,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
    })
}

fn local_tm(unix: i64) -> Option<libc::tm> {
    let mut tm = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: both pointers are valid for the call, and `tm` is only read when localtime_r
    // reports that it filled it in.
    unsafe {
        if libc::localtime_r(&unix, tm.as_mut_ptr()).is_null() {
            return None;
        }
        Some(tm.assume_init())
    }
}

/// Unix seconds of a local time written like `Dec 24 at 9:50pm` or `Dec 26 at 2am`, in the year
/// that puts it closest to `now`.
pub fn unix_from_local(text: &str, now: i64) -> Option<i64> {
    let (date, time) = text.split_once(" at ")?;
    let (month, day) = date.split_once(' ')?;
    let month = MONTHS.iter().position(|m| *m == month)?;
    let day: u8 = day.parse().ok().filter(|d| (1..=31).contains(d))?;
    let (time, noon) = match time.strip_suffix("am") {
        Some(time) => (time, 0),
        None => (time.strip_suffix("pm")?, 12),
    };
    let (hour, minute) = time.split_once(':').unwrap_or((time, "0"));
    let hour: u8 = hour.parse().ok().filter(|h| (1..=12).contains(h))?;
    let minute: u8 = minute.parse().ok().filter(|m| *m < 60)?;
    let today = local_tm(now)?;
    (today.tm_year - 1..=today.tm_year + 1)
        .filter_map(|year| {
            let mut tm = today;
            tm.tm_year = year;
            tm.tm_mon = month as i32;
            tm.tm_mday = day.into();
            tm.tm_hour = i32::from(hour % 12 + noon);
            tm.tm_min = minute.into();
            tm.tm_sec = 0;
            tm.tm_isdst = -1;
            // SAFETY: `tm` is a valid struct that nothing else borrows.
            let unix = unsafe { libc::mktime(&mut tm) };
            (unix != -1).then_some(unix)
        })
        .min_by_key(|unix| unix.abs_diff(now))
}

/// Unix seconds of a time written like `2026-12-24T10:04:54Z`.
pub fn unix_from_utc(text: &str) -> Option<i64> {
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
    fn local_times_survive_the_round_trip() {
        const NOW: i64 = 1_798_098_568;
        for (text, hour, minute) in [
            ("Dec 24 at 9:50pm", 21, 50),
            ("Dec 26 at 2am", 2, 0),
            ("Dec 26 at 12pm", 12, 0),
            ("Jan 1 at 12:05am", 0, 5),
        ] {
            let unix = unix_from_local(text, NOW).unwrap();
            assert!(unix.abs_diff(NOW) < 10 * 24 * 3600, "{text}");
            let local = local_time(unix).unwrap();
            assert_eq!((local.hour, local.minute), (hour, minute), "{text}");
        }
    }

    #[test]
    fn other_texts_are_not_local_times() {
        for text in [
            "",
            "9:50pm",
            "Dec 24 at 21:50",
            "Dec 24 at 13pm",
            "Dec 32 at 1am",
            "Foo 1 at 1am",
        ] {
            assert_eq!(unix_from_local(text, 1_798_098_568), None, "{text}");
        }
    }
}
