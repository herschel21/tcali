//! `settings.toml` next to `token.json`: a few `key = value` lines.
//!
//! ```toml
//! # Working hours for the free-time finder (whole hours).
//! work_hours = "9-18"
//! # Desktop reminder this many minutes before a meeting (0 = off).
//! remind_minutes = 5
//! # Days the agenda (A) lists.
//! agenda_days = 14
//! # Start in the agenda instead of the day view.
//! start_in_agenda = false
//! # New events get a Google Meet link unless you untick it.
//! meet_by_default = false
//! ```
//!
//! The format is a small subset of TOML (no tables, no arrays), so the file
//! stays valid TOML. Every setting is optional; unknown keys and bad values
//! are reported and otherwise ignored.

use std::path::Path;

/// Settings read from the file. `None` = not set (the default applies).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub work_hours: Option<(u32, u32)>,
    pub remind_minutes: Option<i64>,
    pub agenda_days: Option<i64>,
    pub start_in_agenda: Option<bool>,
    pub meet_by_default: Option<bool>,
}

/// Longest agenda allowed (it loads every month it touches).
pub const MAX_AGENDA_DAYS: i64 = 62;

/// Read `path`. A missing file is no settings and no problems.
pub fn load(path: &Path) -> (Settings, Vec<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Default::default(),
        Err(e) => (Settings::default(), vec![format!("can't read it: {e}")]),
    }
}

/// Parse the file's text: the settings found, and one message per line
/// that couldn't be used (`line 3: …`).
pub fn parse(text: &str) -> (Settings, Vec<String>) {
    let mut s = Settings::default();
    let mut problems = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            problems.push(format!("line {}: expected key = value", n + 1));
            continue;
        };
        let (key, value) = (key.trim(), unquote(value.trim()));
        let bad = |what: &str| format!("line {}: {key} should be {what}", n + 1);
        let result = match key {
            "work_hours" => crate::app::parse_work_hours(value)
                .map(|v| s.work_hours = Some(v))
                .ok_or_else(|| bad("like \"9-18\"")),
            "remind_minutes" => value
                .parse::<i64>()
                .ok()
                .filter(|m| (0..=24 * 60).contains(m))
                .map(|v| s.remind_minutes = Some(v))
                .ok_or_else(|| bad("minutes, 0 to 1440")),
            "agenda_days" => value
                .parse::<i64>()
                .ok()
                .filter(|d| (1..=MAX_AGENDA_DAYS).contains(d))
                .map(|v| s.agenda_days = Some(v))
                .ok_or_else(|| bad(&format!("a number of days, 1 to {MAX_AGENDA_DAYS}"))),
            "start_in_agenda" => parse_bool(value)
                .map(|v| s.start_in_agenda = Some(v))
                .ok_or_else(|| bad("true or false")),
            "meet_by_default" => parse_bool(value)
                .map(|v| s.meet_by_default = Some(v))
                .ok_or_else(|| bad("true or false")),
            _ => Err(format!("line {}: unknown setting \"{key}\"", n + 1)),
        };
        if let Err(p) = result {
            problems.push(p);
        }
    }
    (s, problems)
}

/// Drop a `#` comment (outside quotes).
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted => return &line[..i],
            _ => {}
        }
    }
    line
}

fn unquote(v: &str) -> &str {
    v.strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(v)
}

fn parse_bool(v: &str) -> Option<bool> {
    match v {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_every_setting() {
        let (s, problems) = parse(
            "# my settings\n\
             work_hours = \"8-17\"   # earlier\n\
             remind_minutes = 10\n\
             agenda_days = 7\n\
             start_in_agenda = true\n\
             meet_by_default = false\n",
        );
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(
            s,
            Settings {
                work_hours: Some((8, 17)),
                remind_minutes: Some(10),
                agenda_days: Some(7),
                start_in_agenda: Some(true),
                meet_by_default: Some(false),
            }
        );
    }

    #[test]
    fn reports_bad_lines_and_keeps_the_rest() {
        let (s, problems) = parse(
            "agenda_days = 7\n\
             work_hours = 18-9\n\
             colour = \"blue\"\n\
             remind_minutes = soon\n\
             agenda_days = 400\n\
             just some words\n\
             meet_by_default = yes\n",
        );
        assert_eq!(s.agenda_days, Some(7), "the good line counts");
        assert_eq!(s.work_hours, None);
        assert_eq!(
            problems,
            [
                "line 2: work_hours should be like \"9-18\"",
                "line 3: unknown setting \"colour\"",
                "line 4: remind_minutes should be minutes, 0 to 1440",
                "line 5: agenda_days should be a number of days, 1 to 62",
                "line 6: expected key = value",
                "line 7: meet_by_default should be true or false",
            ]
        );
    }

    #[test]
    fn missing_file_is_fine() {
        let (s, problems) = load(Path::new("/nonexistent/tcali/settings.toml"));
        assert_eq!(s, Settings::default());
        assert!(problems.is_empty());
    }
}
