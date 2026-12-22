//! Forgiving date/time entry for the event form (pure, no I/O).
//!
//! Start: `2026-02-05 14:30`, `14:30`, `2pm`, `2:30pm`, `noon`, `tomorrow 9am`,
//! `fri 3pm`, `5 feb 10:00`, `feb 5 2026 10am`, or a day alone (keeps the
//! time). End: any of those, or a length: `+30m`, `+1h`, `+1h30m`, `+1.5h`,
//! `+90` (minutes); for all-day events `+3d` / `+3` means three days long. A
//! bare end time earlier than the start is read as the next day (overnight).

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Weekday};

/// What a field is read against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ctx {
    /// The real today (for `today` / `tomorrow`).
    pub today: NaiveDate,
    /// Day used when only a time is typed; weekdays mean on-or-after it.
    pub anchor: NaiveDate,
    /// Time used when only a day is typed.
    pub time: NaiveTime,
}

/// Parse a start field.
pub fn parse_start(text: &str, all_day: bool, ctx: Ctx) -> Option<NaiveDateTime> {
    let (date, time) = parse_parts(text, ctx)?;
    combine(date, time, all_day, ctx)
}

/// Parse an end field; `start` is the parsed start, `time` the time to keep
/// when only a day is typed.
pub fn parse_end(
    text: &str,
    all_day: bool,
    start: NaiveDateTime,
    time: NaiveTime,
    today: NaiveDate,
) -> Option<NaiveDateTime> {
    let t = text.trim();
    if let Some(rest) = t.strip_prefix('+') {
        return if all_day {
            let days = parse_days(rest)?;
            (days >= 1).then(|| start + Duration::days(days - 1))
        } else {
            let mins = parse_minutes(rest)?;
            (mins > 0).then(|| start + Duration::minutes(mins))
        };
    }
    let ctx = Ctx {
        today,
        anchor: start.date(),
        time,
    };
    let (date, tm) = parse_parts(t, ctx)?;
    let end = combine(date, tm, all_day, ctx)?;
    // "22:00 → 01:00": a bare time before the start is the next morning.
    if !all_day && date.is_none() && end <= start {
        return Some(end + Duration::days(1));
    }
    Some(end)
}

/// Canonical text for a value (what the field is rewritten to).
pub fn canonical(t: NaiveDateTime, all_day: bool) -> String {
    if all_day {
        t.format("%Y-%m-%d").to_string()
    } else {
        t.format("%Y-%m-%d %H:%M").to_string()
    }
}

/// Human preview: `Thu 05 Feb 2026` or `Thu 05 Feb 2026, 14:30`.
pub fn describe(t: NaiveDateTime, all_day: bool) -> String {
    if all_day {
        t.format("%a %d %b %Y").to_string()
    } else {
        t.format("%a %d %b %Y, %H:%M").to_string()
    }
}

/// `45 min`, `1 h 30 min`, `2 d 3 h`; all-day: `1 day`, `3 days` (inclusive).
pub fn length_text(start: NaiveDateTime, end: NaiveDateTime, all_day: bool) -> String {
    if all_day {
        let days = (end.date() - start.date()).num_days() + 1;
        return format!("{days} day{}", if days == 1 { "" } else { "s" });
    }
    let mins = (end - start).num_minutes();
    let (d, h, m) = (mins / 1440, mins % 1440 / 60, mins % 60);
    let mut parts = Vec::new();
    if d > 0 {
        parts.push(format!("{d} d"));
    }
    if h > 0 {
        parts.push(format!("{h} h"));
    }
    if m > 0 || parts.is_empty() {
        parts.push(format!("{m} min"));
    }
    parts.join(" ")
}

// -- internals -------------------------------------------------------------------

fn combine(
    date: Option<NaiveDate>,
    time: Option<NaiveTime>,
    all_day: bool,
    ctx: Ctx,
) -> Option<NaiveDateTime> {
    if all_day {
        // A date is required; a time, if typed, is ignored.
        return date.map(|d| d.and_time(NaiveTime::MIN));
    }
    if date.is_none() && time.is_none() {
        return None;
    }
    Some(
        date.unwrap_or(ctx.anchor)
            .and_time(time.unwrap_or(ctx.time)),
    )
}

/// The explicit date and time in `text` (either may be absent), or `None`
/// if any word is not understood.
fn parse_parts(text: &str, ctx: Ctx) -> Option<(Option<NaiveDate>, Option<NaiveTime>)> {
    let text = text.trim();
    for fmt in [
        "%Y-%m-%d %H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H.%M",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(text, fmt) {
            return Some((Some(dt.date()), Some(dt.time())));
        }
    }
    let lower = text.to_lowercase().replace(',', " ");
    let toks: Vec<&str> = lower.split_whitespace().collect();
    if toks.is_empty() {
        return None;
    }
    let (mut date, mut time) = (None, None);
    let mut i = 0;
    while i < toks.len() {
        let t = toks[i];
        let next = toks.get(i + 1).copied();
        if matches!(t, "at" | "on" | "@") {
            i += 1;
            continue;
        }
        // "3 pm"
        if let Some(n) = next.filter(|n| is_meridiem(n))
            && let Some(tm) = parse_time(&format!("{t}{n}"))
        {
            set_once(&mut time, tm)?;
            i += 2;
            continue;
        }
        if let Some(tm) = parse_time(t) {
            set_once(&mut time, tm)?;
            i += 1;
            continue;
        }
        if let Some(d) = day_word(t, ctx) {
            set_once(&mut date, d)?;
            i += 1;
            continue;
        }
        if let Ok(d) = NaiveDate::parse_from_str(t, "%Y-%m-%d") {
            set_once(&mut date, d)?;
            i += 1;
            continue;
        }
        // "5 feb [2026]" or "feb 5 [2026]"
        let dm = match (day_num(t), next.and_then(month_num)) {
            (Some(d), Some(m)) => Some((d, m)),
            _ => match (month_num(t), next.and_then(day_num)) {
                (Some(m), Some(d)) => Some((d, m)),
                _ => None,
            },
        };
        if let Some((d, m)) = dm {
            i += 2;
            let year = toks
                .get(i)
                .filter(|y| y.len() == 4)
                .and_then(|y| y.parse::<i32>().ok());
            let found = match year {
                Some(y) => {
                    i += 1;
                    NaiveDate::from_ymd_opt(y, m, d)
                }
                None => nearest_year(d, m, ctx.anchor),
            };
            set_once(&mut date, found?)?;
            continue;
        }
        return None;
    }
    Some((date, time))
}

/// Fill an empty slot; `None` if it was already set (two dates, two times).
fn set_once<T>(slot: &mut Option<T>, v: T) -> Option<()> {
    slot.replace(v).is_none().then_some(())
}

fn is_meridiem(s: &str) -> bool {
    matches!(s, "am" | "pm" | "a.m." | "p.m.")
}

/// `14:30`, `9.05`, `2pm`, `2:30pm`, `noon`, `midnight`. A bare number is
/// not a time (it could be a day), unless it has am/pm.
fn parse_time(t: &str) -> Option<NaiveTime> {
    match t {
        "noon" | "midday" => return NaiveTime::from_hms_opt(12, 0, 0),
        "midnight" => return Some(NaiveTime::MIN),
        _ => {}
    }
    let (body, pm) = if let Some(b) = t.strip_suffix("pm").or_else(|| t.strip_suffix("p.m.")) {
        (b, Some(true))
    } else if let Some(b) = t.strip_suffix("am").or_else(|| t.strip_suffix("a.m.")) {
        (b, Some(false))
    } else {
        (t, None)
    };
    let (h, m) = match body.split_once([':', '.']) {
        Some((h, m)) if m.len() == 2 => (h, m),
        Some(_) => return None,
        None if pm.is_some() => (body, "00"),
        None => return None,
    };
    if h.is_empty() || h.len() > 2 || !h.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !m.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (mut h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if let Some(pm) = pm {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = match (h, pm) {
            (12, false) => 0,
            (12, true) => 12,
            (h, true) => h + 12,
            (h, false) => h,
        };
    }
    NaiveTime::from_hms_opt(h, m, 0)
}

fn day_word(t: &str, ctx: Ctx) -> Option<NaiveDate> {
    match t {
        "today" | "tod" => return Some(ctx.today),
        "tomorrow" | "tmrw" | "tmr" | "tom" | "tmw" => return Some(ctx.today + Duration::days(1)),
        "yesterday" => return Some(ctx.today - Duration::days(1)),
        _ => {}
    }
    let wd = weekday(t)?;
    let ahead = (wd.num_days_from_monday() as i64
        - ctx.anchor.weekday().num_days_from_monday() as i64)
        .rem_euclid(7);
    Some(ctx.anchor + Duration::days(ahead))
}

fn weekday(t: &str) -> Option<Weekday> {
    const NAMES: [(&str, Weekday); 7] = [
        ("monday", Weekday::Mon),
        ("tuesday", Weekday::Tue),
        ("wednesday", Weekday::Wed),
        ("thursday", Weekday::Thu),
        ("friday", Weekday::Fri),
        ("saturday", Weekday::Sat),
        ("sunday", Weekday::Sun),
    ];
    if t == "weds" {
        return Some(Weekday::Wed);
    }
    if t.len() < 3 {
        return None;
    }
    NAMES
        .iter()
        .find(|(name, _)| name.starts_with(t))
        .map(|(_, wd)| *wd)
}

fn month_num(t: &str) -> Option<u32> {
    const NAMES: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let t = t.trim_end_matches('.');
    if t == "sept" {
        return Some(9);
    }
    if t.len() < 3 {
        return None;
    }
    NAMES
        .iter()
        .position(|n| n.starts_with(t))
        .map(|i| i as u32 + 1)
}

fn day_num(t: &str) -> Option<u32> {
    let t = ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|s| t.strip_suffix(s))
        .unwrap_or(t);
    if t.is_empty() || t.len() > 2 || !t.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    t.parse().ok().filter(|d| (1..=31).contains(d))
}

/// `5 feb` without a year: the 5 Feb closest to `anchor`.
fn nearest_year(d: u32, m: u32, anchor: NaiveDate) -> Option<NaiveDate> {
    (anchor.year() - 1..=anchor.year() + 1)
        .filter_map(|y| NaiveDate::from_ymd_opt(y, m, d))
        .min_by_key(|c| (*c - anchor).num_days().abs())
}

/// `30m`, `1h`, `1h30m`, `1h30`, `1.5h`, `90` (minutes), `1d`, `1w`.
fn parse_minutes(s: &str) -> Option<i64> {
    let parts = amounts(s)?;
    let mut total = 0.0;
    let mut last_unit: Option<&str> = None;
    for (n, unit) in &parts {
        let per = match unit.as_str() {
            // "+90" → minutes; "1h30" → 30 minutes.
            "" if matches!(
                last_unit,
                None | Some("h" | "hr" | "hrs" | "hour" | "hours")
            ) =>
            {
                1.0
            }
            "m" | "min" | "mins" | "minute" | "minutes" => 1.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 60.0,
            "d" | "day" | "days" => 1440.0,
            "w" | "wk" | "wks" | "week" | "weeks" => 10080.0,
            _ => return None,
        };
        last_unit = Some(unit.as_str());
        total += n * per;
    }
    Some(total.round() as i64)
}

/// `3`, `3d`, `2w` → days (all-day lengths).
fn parse_days(s: &str) -> Option<i64> {
    let mut total = 0.0;
    for (n, unit) in amounts(s)? {
        total += n * match unit.as_str() {
            "" | "d" | "day" | "days" => 1.0,
            "w" | "wk" | "wks" | "week" | "weeks" => 7.0,
            _ => return None,
        };
    }
    (total.fract() == 0.0).then_some(total as i64)
}

/// Split `1h30m` into `[(1, "h"), (30, "m")]`.
fn amounts(s: &str) -> Option<Vec<(f64, String)>> {
    let s: String = s
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if s.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    while chars.peek().is_some() {
        let mut num = String::new();
        while let Some(c) = chars.peek().filter(|c| c.is_ascii_digit() || **c == '.') {
            num.push(*c);
            chars.next();
        }
        let mut unit = String::new();
        while let Some(c) = chars.peek().filter(|c| c.is_ascii_alphabetic()) {
            unit.push(*c);
            chars.next();
        }
        let n: f64 = num.parse().ok()?;
        out.push((n, unit));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    fn at(date: NaiveDate, h: u32, m: u32) -> NaiveDateTime {
        date.and_hms_opt(h, m, 0).unwrap()
    }

    /// Today Tue 3 Feb 2026; the form is on Thu 5 Feb at 09:00.
    fn ctx() -> Ctx {
        Ctx {
            today: d(2, 3),
            anchor: d(2, 5),
            time: NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
        }
    }

    fn start(s: &str) -> Option<NaiveDateTime> {
        parse_start(s, false, ctx())
    }

    #[test]
    fn starts() {
        let cases = [
            ("2026-02-10 14:30", at(d(2, 10), 14, 30)),
            ("2026-02-10T14:30", at(d(2, 10), 14, 30)),
            ("14:30", at(d(2, 5), 14, 30)),
            ("9.05", at(d(2, 5), 9, 5)),
            ("2pm", at(d(2, 5), 14, 0)),
            ("2 PM", at(d(2, 5), 14, 0)),
            ("2:30pm", at(d(2, 5), 14, 30)),
            ("12am", at(d(2, 5), 0, 0)),
            ("12pm", at(d(2, 5), 12, 0)),
            ("noon", at(d(2, 5), 12, 0)),
            ("tomorrow 9am", at(d(2, 4), 9, 0)),
            ("Tomorrow at 10:15", at(d(2, 4), 10, 15)),
            ("today", at(d(2, 3), 9, 0)),
            ("fri 3pm", at(d(2, 6), 15, 0)),
            ("thursday", at(d(2, 5), 9, 0)),
            ("mon", at(d(2, 9), 9, 0)),
            ("5 feb 10:00", at(d(2, 5), 10, 0)),
            ("Feb 12th, 4pm", at(d(2, 12), 16, 0)),
            (
                "12 mar 2027 08:00",
                at(NaiveDate::from_ymd_opt(2027, 3, 12).unwrap(), 8, 0),
            ),
            ("2026-03-01", at(d(3, 1), 9, 0)),
        ];
        for (text, want) in cases {
            assert_eq!(start(text), Some(want), "{text:?}");
        }
    }

    #[test]
    fn rejects_nonsense() {
        for text in [
            "",
            "   ",
            "soon",
            "14",
            "25:00",
            "13pm",
            "2026-02-30 10:00",
            "1:5",
            "fri sat",
            "2pm 3pm",
            "31 feb",
            "mo",
        ] {
            assert_eq!(start(text), None, "{text:?}");
        }
    }

    #[test]
    fn day_month_without_year_is_nearest_to_the_anchor() {
        let c = Ctx {
            anchor: NaiveDate::from_ymd_opt(2026, 12, 20).unwrap(),
            ..ctx()
        };
        assert_eq!(
            parse_start("5 jan 10am", false, c),
            Some(at(NaiveDate::from_ymd_opt(2027, 1, 5).unwrap(), 10, 0))
        );
    }

    #[test]
    fn all_day_needs_a_date() {
        assert_eq!(parse_start("fri", true, ctx()), Some(at(d(2, 6), 0, 0)));
        assert_eq!(
            parse_start("2026-02-06", true, ctx()),
            Some(at(d(2, 6), 0, 0))
        );
        assert_eq!(parse_start("2pm", true, ctx()), None);
    }

    #[test]
    fn ends() {
        let s = at(d(2, 5), 22, 0);
        let keep = NaiveTime::from_hms_opt(23, 0, 0).unwrap();
        let end = |t: &str| parse_end(t, false, s, keep, d(2, 3));
        assert_eq!(end("+30m"), Some(at(d(2, 5), 22, 30)));
        assert_eq!(end("+1h30m"), Some(at(d(2, 5), 23, 30)));
        assert_eq!(end("+1h30"), Some(at(d(2, 5), 23, 30)));
        assert_eq!(end("+1.5h"), Some(at(d(2, 5), 23, 30)));
        assert_eq!(end("+90"), Some(at(d(2, 5), 23, 30)));
        assert_eq!(end("+ 2 hours"), Some(at(d(2, 6), 0, 0)));
        assert_eq!(end("23:45"), Some(at(d(2, 5), 23, 45)));
        assert_eq!(end("1am"), Some(at(d(2, 6), 1, 0)), "overnight");
        assert_eq!(
            end("2026-02-05 21:00"),
            Some(at(d(2, 5), 21, 0)),
            "explicit is kept"
        );
        assert_eq!(
            end("sat"),
            Some(at(d(2, 7), 23, 0)),
            "day alone keeps the end time"
        );
        assert_eq!(end("+0m"), None);
        assert_eq!(end("+1x"), None);
        assert_eq!(end("+"), None);
    }

    #[test]
    fn all_day_ends() {
        let s = at(d(2, 5), 0, 0);
        let end = |t: &str| parse_end(t, true, s, NaiveTime::MIN, d(2, 3));
        assert_eq!(end("+1d"), Some(s), "one day long = same day");
        assert_eq!(end("+3"), Some(at(d(2, 7), 0, 0)));
        assert_eq!(end("+1w"), Some(at(d(2, 11), 0, 0)));
        assert_eq!(end("sat"), Some(at(d(2, 7), 0, 0)));
        assert_eq!(end("+2h"), None);
        assert_eq!(end("+0"), None);
    }

    #[test]
    fn previews() {
        let s = at(d(2, 5), 9, 0);
        assert_eq!(describe(s, false), "Thu 05 Feb 2026, 09:00");
        assert_eq!(describe(s, true), "Thu 05 Feb 2026");
        assert_eq!(canonical(s, false), "2026-02-05 09:00");
        assert_eq!(length_text(s, at(d(2, 5), 9, 45), false), "45 min");
        assert_eq!(length_text(s, at(d(2, 5), 10, 30), false), "1 h 30 min");
        assert_eq!(length_text(s, at(d(2, 6), 11, 0), false), "1 d 2 h");
        assert_eq!(length_text(s, s, true), "1 day");
        assert_eq!(length_text(s, at(d(2, 7), 0, 0), true), "3 days");
    }
}
