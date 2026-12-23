//! A second time zone: where colleagues are. Times are shown in it too, and
//! a time typed with its label (`3pm LA`) is read in it.

use chrono::{Local, NaiveDateTime, TimeZone};
use chrono_tz::Tz;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecondZone {
    pub tz: Tz,
    /// Short name shown after its times, and typed after a time (`LA`).
    pub label: String,
}

impl SecondZone {
    /// From the settings: an IANA name (`America/Los_Angeles`) and an
    /// optional label (default: the city, `Los Angeles`).
    pub fn new(name: &str, label: Option<&str>) -> Result<Self, String> {
        let tz: Tz = name
            .trim()
            .parse()
            .map_err(|_| format!("\"{name}\" isn't a time zone (try \"America/Los_Angeles\")"))?;
        let label = match label.map(str::trim).filter(|l| !l.is_empty()) {
            Some(l) => l.to_string(),
            None => tz
                .name()
                .rsplit('/')
                .next()
                .unwrap_or(tz.name())
                .replace('_', " "),
        };
        Ok(SecondZone { tz, label })
    }

    /// Your local time `t` there.
    pub fn there(&self, t: NaiveDateTime) -> NaiveDateTime {
        convert(t, &Local, &self.tz).unwrap_or(t)
    }

    /// Their time `t` here (`None` if it doesn't exist there, as in a
    /// clock change).
    pub fn here(&self, t: NaiveDateTime) -> Option<NaiveDateTime> {
        convert(t, &self.tz, &Local)
    }

    /// `text` without the label at its end (`"3pm LA"` → `"3pm"`), if it
    /// has it.
    pub fn strip<'a>(&self, text: &'a str) -> Option<&'a str> {
        let t = text.trim_end();
        let n = self.label.chars().count();
        let cut = t.char_indices().rev().nth(n.checked_sub(1)?)?.0;
        let (rest, tail) = t.split_at(cut);
        (tail.eq_ignore_ascii_case(&self.label)
            && (rest.is_empty() || rest.ends_with(char::is_whitespace)))
        .then(|| rest.trim_end())
    }

    /// `20:30 LA`, with the day when it isn't `day_here`'s (`Mon 20:30 LA`).
    pub fn time(&self, t: NaiveDateTime) -> String {
        let there = self.there(t);
        if there.date() == t.date() {
            format!("{} {}", there.format("%H:%M"), self.label)
        } else {
            format!("{} {}", there.format("%a %H:%M"), self.label)
        }
    }

    /// `20:30–21:30 LA` (the day added when it differs from here).
    pub fn span(&self, start: NaiveDateTime, end: NaiveDateTime) -> String {
        let (s, e) = (self.there(start), self.there(end));
        let day = if s.date() != start.date() {
            s.format("%a ").to_string()
        } else {
            String::new()
        };
        format!(
            "{day}{}–{} {}",
            s.format("%H:%M"),
            e.format("%H:%M"),
            self.label
        )
    }
}

/// Wall-clock time `t` in `from` as wall-clock time in `to`.
pub fn convert<A: TimeZone, B: TimeZone>(
    t: NaiveDateTime,
    from: &A,
    to: &B,
) -> Option<NaiveDateTime> {
    Some(
        from.from_local_datetime(&t)
            .earliest()?
            .with_timezone(to)
            .naive_local(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn t(d: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 2, d)
            .unwrap()
            .and_hms_opt(h, m, 0)
            .unwrap()
    }

    #[test]
    fn names_and_labels() {
        let z = SecondZone::new("America/Los_Angeles", None).unwrap();
        assert_eq!(z.label, "Los Angeles");
        assert_eq!(
            SecondZone::new("Asia/Kolkata", Some(" IN ")).unwrap().label,
            "IN"
        );
        assert!(
            SecondZone::new("Mars/Olympus", None)
                .unwrap_err()
                .contains("isn't a time zone")
        );
    }

    #[test]
    fn converting() {
        let ist: Tz = "Asia/Kolkata".parse().unwrap();
        let la: Tz = "America/Los_Angeles".parse().unwrap();
        assert_eq!(convert(t(3, 9, 0), &ist, &la), Some(t(2, 19, 30)));
        assert_eq!(convert(t(2, 19, 30), &la, &ist), Some(t(3, 9, 0)));
        // 2:30 doesn't exist in LA on the March change.
        let gap = NaiveDate::from_ymd_opt(2026, 3, 8)
            .unwrap()
            .and_hms_opt(2, 30, 0)
            .unwrap();
        assert_eq!(convert(gap, &la, &ist), None);
    }

    #[test]
    fn stripping_the_label() {
        let z = SecondZone::new("America/Los_Angeles", Some("LA")).unwrap();
        assert_eq!(z.strip("3pm LA"), Some("3pm"));
        assert_eq!(z.strip("tomorrow 9am la "), Some("tomorrow 9am"));
        assert_eq!(z.strip("3pm"), None);
        assert_eq!(z.strip("3pmLA"), None);
        assert_eq!(z.strip("LA"), Some(""));
        let city = SecondZone::new("America/Los_Angeles", None).unwrap();
        assert_eq!(city.strip("fri 10:00 los angeles"), Some("fri 10:00"));
    }
}
