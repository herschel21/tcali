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
//!
//! # Groups you can add by name, in the guest list and in free time.
//! [groups]
//! design = "priya@example.com, sam@example.com"
//! ```
//!
//! The format is a small subset of TOML (plain values and one `[groups]`
//! table), so the file stays valid TOML. Every setting is optional; unknown
//! keys and bad values are reported and otherwise ignored.

use std::path::Path;

/// Settings read from the file. `None` = not set (the default applies).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub work_hours: Option<(u32, u32)>,
    pub remind_minutes: Option<i64>,
    pub agenda_days: Option<i64>,
    pub start_in_agenda: Option<bool>,
    pub meet_by_default: Option<bool>,
    /// `second_zone` (and `second_zone_label`): another time zone to show.
    pub second_zone: Option<crate::zones::SecondZone>,
    /// `[groups]`: name → the addresses in it, in file order.
    pub groups: Vec<(String, Vec<String>)>,
}

/// Longest agenda allowed (it loads every month it touches).
pub const MAX_AGENDA_DAYS: i64 = 62;

/// Reminders come at most a day ahead.
pub const MAX_REMIND_MINUTES: i64 = 24 * 60;

/// Minutes before an event for its reminder, `0` (off) to a day: from
/// `remind_minutes` in settings.toml or `TCALI_REMIND_MINS`.
pub fn parse_remind_minutes(value: &str) -> Option<i64> {
    value
        .trim()
        .parse::<i64>()
        .ok()
        .filter(|m| (0..=MAX_REMIND_MINUTES).contains(m))
}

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
    // Inside `[groups]` (TOML: every key after it belongs to it).
    let mut in_groups = false;
    // Read together at the end (in either order).
    let (mut zone, mut zone_label, mut label_line) = (None, None, None);
    for (n, raw) in text.lines().enumerate() {
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            in_groups = section.trim() == "groups";
            if !in_groups {
                problems.push(format!(
                    "line {}: unknown section [{}]",
                    n + 1,
                    section.trim()
                ));
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            problems.push(format!("line {}: expected key = value", n + 1));
            continue;
        };
        let (key, value) = (key.trim(), unquote(value.trim()));
        if in_groups {
            match parse_group(value) {
                Ok(emails) => s.groups.push((unquote(key).to_string(), emails)),
                Err(why) => problems.push(format!("line {}: group \"{key}\": {why}", n + 1)),
            }
            continue;
        }
        let bad = |what: &str| format!("line {}: {key} should be {what}", n + 1);
        let result = match key {
            "work_hours" => crate::app::parse_work_hours(value)
                .map(|v| s.work_hours = Some(v))
                .ok_or_else(|| bad("like \"9-18\"")),
            "remind_minutes" => parse_remind_minutes(value)
                .map(|v| s.remind_minutes = Some(v))
                .ok_or_else(|| bad(&format!("minutes, 0 to {MAX_REMIND_MINUTES}"))),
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
            "second_zone" => {
                zone = Some((n + 1, value.to_string()));
                Ok(())
            }
            "second_zone_label" => {
                zone_label = Some(value.to_string());
                label_line = Some(n + 1);
                Ok(())
            }
            _ => Err(format!("line {}: unknown setting \"{key}\"", n + 1)),
        };
        if let Err(p) = result {
            problems.push(p);
        }
    }
    if let Some((n, name)) = zone {
        match crate::zones::SecondZone::new(&name, zone_label.as_deref()) {
            Ok(z) => s.second_zone = Some(z),
            Err(why) => problems.push(format!("line {n}: second_zone: {why}")),
        }
    } else if let Some(n) = label_line {
        problems.push(format!("line {n}: second_zone_label needs second_zone"));
    }
    (s, problems)
}

/// `text` (a settings file) with group `name` set to `emails`: its line is
/// replaced if the group exists, else added at the end of `[groups]`
/// (which is added if missing). Every other line is kept as it was.
pub fn with_group(text: &str, name: &str, emails: &[String]) -> String {
    let entry = format!("{name} = \"{}\"", emails.join(", "));
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let header = |l: &str| {
        let l = strip_comment(l).trim();
        l.starts_with('[') && l.ends_with(']')
    };
    let start = lines
        .iter()
        .position(|l| strip_comment(l).trim().replace(' ', "") == "[groups]");
    match start {
        Some(start) => {
            let end = (start + 1..lines.len())
                .find(|&i| header(&lines[i]))
                .unwrap_or(lines.len());
            let same = (start + 1..end).find(|&i| {
                strip_comment(&lines[i])
                    .split_once('=')
                    .is_some_and(|(k, _)| unquote(k.trim()) == name)
            });
            match same {
                Some(i) => lines[i] = entry,
                None => {
                    // After the section's last line with something on it.
                    let at = (start + 1..end)
                        .rev()
                        .find(|&i| !lines[i].trim().is_empty())
                        .map_or(start + 1, |i| i + 1);
                    lines.insert(at, entry);
                }
            }
        }
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push("# Groups you can add by name, as guests or in free time".into());
            lines.push("[groups]".into());
            lines.push(entry);
        }
    }
    lines.join("\n") + "\n"
}

/// Add or replace group `name` in the settings file at `path` (created if
/// missing), atomically.
pub fn save_group(path: &Path, name: &str, emails: &[String]) -> std::io::Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    // Owner-only, like the other files: groups list people's addresses.
    crate::auth::write_private(path, with_group(&text, name, emails).as_bytes())
}

/// A group's addresses: commas between them, at least one, all valid.
fn parse_group(value: &str) -> Result<Vec<String>, String> {
    let emails = crate::model::split_guests(value);
    if let Some(bad) = emails.iter().find(|e| !crate::model::looks_like_email(e)) {
        return Err(format!("\"{bad}\" isn't an email address"));
    }
    if emails.is_empty() {
        return Err("no email addresses".into());
    }
    Ok(emails)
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
    fn reminder_minutes_are_off_to_a_day() {
        assert_eq!(parse_remind_minutes(" 10 "), Some(10));
        assert_eq!(parse_remind_minutes("0"), Some(0));
        assert_eq!(parse_remind_minutes("1440"), Some(1440));
        for bad in [
            "1441",
            "-5",
            "9223372036854775807",
            "99999999999999999999",
            "soon",
            "",
        ] {
            assert_eq!(parse_remind_minutes(bad), None, "{bad}");
        }
        let (s, problems) = parse("remind_minutes = 99999999999");
        assert_eq!(s.remind_minutes, None);
        assert_eq!(
            problems,
            ["line 1: remind_minutes should be minutes, 0 to 1440"]
        );
    }

    #[test]
    fn reads_every_setting() {
        let (s, problems) = parse(
            "# my settings\n\
             work_hours = \"8-17\"   # earlier\n\
             remind_minutes = 10\n\
             agenda_days = 7\n\
             start_in_agenda = true\n\
             second_zone_label = \"LA\"\n\
             second_zone = \"America/Los_Angeles\"\n\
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
                second_zone: Some(
                    crate::zones::SecondZone::new("America/Los_Angeles", Some("LA")).unwrap()
                ),
                groups: vec![],
            }
        );
    }

    #[test]
    fn a_bad_second_zone() {
        let (s, problems) = parse("second_zone = \"Mars/Olympus\"\n");
        assert_eq!(s.second_zone, None);
        assert_eq!(
            problems,
            [
                "line 1: second_zone: \"Mars/Olympus\" isn't a time zone (try \"America/Los_Angeles\")"
            ]
        );
        let (_, problems) = parse("\nsecond_zone_label = LA\n");
        assert_eq!(problems, ["line 2: second_zone_label needs second_zone"]);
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

    #[test]
    fn groups() {
        let (s, problems) = parse(
            "agenda_days = 7\n\
             [groups]\n\
             design = \"priya@example.com, sam@example.com\"\n\
             \"on call\" = \"ana@example.com\"   # quoted name\n\
             leads = \"ana@example.com, bob\"\n\
             empty = \"\"\n\
             [colours]\n",
        );
        assert_eq!(s.agenda_days, Some(7));
        assert_eq!(
            s.groups,
            vec![
                (
                    "design".to_string(),
                    vec![
                        "priya@example.com".to_string(),
                        "sam@example.com".to_string()
                    ]
                ),
                ("on call".to_string(), vec!["ana@example.com".to_string()]),
            ]
        );
        assert_eq!(
            problems,
            [
                "line 5: group \"leads\": \"bob\" isn't an email address",
                "line 6: group \"empty\": no email addresses",
                "line 7: unknown section [colours]",
            ]
        );
    }

    #[test]
    fn saving_a_group_keeps_the_rest_of_the_file() {
        let e = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // No file yet.
        let t = with_group("", "design", &e(&["a@x.com", "b@x.com"]));
        assert_eq!(
            t,
            "# Groups you can add by name, as guests or in free time\n[groups]\ndesign = \"a@x.com, b@x.com\"\n"
        );
        // Settings, no groups: added after a blank line.
        let t = with_group("work_hours = \"9-18\"  # mine\n", "ops", &e(&["o@x.com"]));
        assert!(
            t.starts_with("work_hours = \"9-18\"  # mine\n\n# Groups"),
            "{t}"
        );
        // A new group goes after the last one; a known one is replaced.
        let file = "remind_minutes = 5\n\n[groups]\n# the team\ndesign = \"a@x.com\"\nops = \"o@x.com\"\n\n";
        let t = with_group(file, "leads", &e(&["l@x.com"]));
        assert_eq!(
            t,
            "remind_minutes = 5\n\n[groups]\n# the team\ndesign = \"a@x.com\"\nops = \"o@x.com\"\nleads = \"l@x.com\"\n\n"
        );
        let t = with_group(&t, "design", &e(&["a@x.com", "c@x.com"]));
        let (s, problems) = parse(&t);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(s.remind_minutes, Some(5));
        assert_eq!(
            s.groups,
            vec![
                ("design".to_string(), e(&["a@x.com", "c@x.com"])),
                ("ops".to_string(), e(&["o@x.com"])),
                ("leads".to_string(), e(&["l@x.com"])),
            ]
        );
        assert!(t.contains("# the team\n"), "comments stay");
    }
}
