//! Meeting and web links inside an event (pure; no I/O).
//!
//! Where a call link can live, in priority order:
//! 1. `conferenceData.entryPoints[type=video]` — Meet, or add-ons (Zoom, Teams…)
//! 2. `hangoutLink` — Google Meet
//! 3. a known video-call URL pasted into `location`
//! 4. a known video-call URL in the `description` (often HTML)

use crate::model::Event;

/// A call link and the provider's name for display ("Meet", "Zoom", …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetingLink {
    pub label: String,
    pub url: String,
}

/// Video-call provider for a URL, if it is a known one.
pub fn provider(url: &str) -> Option<&'static str> {
    let host = url::Url::parse(url).ok()?.host_str()?.to_ascii_lowercase();
    let is = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    Some(if is("meet.google.com") {
        "Meet"
    } else if is("zoom.us") || is("zoom.com") || is("zoomgov.com") {
        "Zoom"
    } else if is("teams.microsoft.com") || is("teams.live.com") {
        "Teams"
    } else if is("webex.com") {
        "Webex"
    } else if is("meet.jit.si") {
        "Jitsi"
    } else if is("whereby.com") {
        "Whereby"
    } else if is("chime.aws") {
        "Chime"
    } else if is("gotomeeting.com") || is("goto.com") {
        "GoTo"
    } else {
        return None;
    })
}

/// Only plain web links are ever opened (event text comes from other
/// people's invites; never hand `file:`, custom schemes, etc. to the OS).
pub fn is_web_url(url: &str) -> bool {
    matches!(url::Url::parse(url), Ok(u) if matches!(u.scheme(), "http" | "https"))
}

/// All http(s) URLs in free text or HTML, in order, without duplicates.
pub fn extract_urls(text: &str) -> Vec<String> {
    let text = decode_entities(text);
    let mut out: Vec<String> = Vec::new();
    let mut rest = text.as_str();
    while let Some(pos) = find_url_start(rest) {
        let tail = &rest[pos..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`'))
            .unwrap_or(tail.len());
        let mut candidate = &tail[..end];
        // Trailing sentence punctuation / closing brackets are not part of it.
        while let Some(c) = candidate.chars().last() {
            let unbalanced_paren =
                c == ')' && candidate.matches('(').count() < candidate.matches(')').count();
            if matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ']' | '}') || unbalanced_paren {
                candidate = &candidate[..candidate.len() - c.len_utf8()];
            } else {
                break;
            }
        }
        if is_web_url(candidate) && !out.iter().any(|u| u == candidate) {
            out.push(candidate.to_string());
        }
        rest = &tail[end.max(1)..];
    }
    out
}

fn find_url_start(s: &str) -> Option<usize> {
    let lower = s.to_ascii_lowercase();
    match (lower.find("https://"), lower.find("http://")) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The link to join the event's call, if it has one.
pub fn meeting_link(ev: &Event) -> Option<MeetingLink> {
    if let Some(cd) = &ev.conference_data
        && let Some(ep) = cd
            .entry_points
            .iter()
            .find(|e| e.kind == "video" && is_web_url(&e.uri))
    {
        let label = provider(&ep.uri)
            .map(str::to_string)
            .or_else(|| cd.solution.as_ref().and_then(|s| s.name.clone()))
            .unwrap_or_else(|| "Video call".into());
        return Some(MeetingLink {
            label,
            url: ep.uri.clone(),
        });
    }
    if let Some(url) = ev.hangout_link.as_deref().filter(|u| is_web_url(u)) {
        return Some(MeetingLink {
            label: "Meet".into(),
            url: url.to_string(),
        });
    }
    for text in [ev.location.as_deref(), ev.description.as_deref()]
        .into_iter()
        .flatten()
    {
        for url in extract_urls(text) {
            if let Some(p) = provider(&url) {
                return Some(MeetingLink {
                    label: p.into(),
                    url,
                });
            }
        }
    }
    None
}

/// Dial-in options, e.g. `+1 555-123-4567 · PIN 123456789#`.
pub fn phone_entries(ev: &Event) -> Vec<String> {
    let Some(cd) = &ev.conference_data else {
        return Vec::new();
    };
    cd.entry_points
        .iter()
        .filter(|e| e.kind == "phone")
        .map(|e| {
            let number = e
                .label
                .clone()
                .unwrap_or_else(|| e.uri.trim_start_matches("tel:").to_string());
            match e.pin.as_ref().or(e.passcode.as_ref()) {
                Some(pin) => format!("{number} · PIN {pin}#"),
                None => number,
            }
        })
        .collect()
}

/// Web links in the location/description other than the call link itself.
pub fn other_links(ev: &Event) -> Vec<String> {
    let join = meeting_link(ev).map(|m| m.url);
    let mut out: Vec<String> = Vec::new();
    for text in [ev.location.as_deref(), ev.description.as_deref()]
        .into_iter()
        .flatten()
    {
        for url in extract_urls(text) {
            if Some(&url) != join.as_ref() && !out.contains(&url) {
                out.push(url);
            }
        }
    }
    out
}

/// Text from an event (other people write invites), safe to print straight
/// to a terminal: control characters (escape sequences that could retitle
/// the window, write the clipboard or hide text) and the invisible
/// direction overrides that reorder what you see are dropped; tabs and
/// line breaks become spaces. The TUI doesn't need this (ratatui drops
/// control characters itself); anything that prints with `println!` does.
pub fn printable(s: &str) -> String {
    s.chars()
        .filter_map(|c| match c {
            '\t' | '\n' | '\r' => Some(' '),
            c if c.is_control() || is_bidi_control(c) => None,
            c => Some(c),
        })
        .collect()
}

/// Unicode direction marks and overrides (U+061C, U+200E/F, U+202A–U+202E,
/// U+2066–U+2069).
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn decode_entities(s: &str) -> String {
    s.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Google stores rich descriptions as HTML; render them as plain text.
pub fn plain_text(html: &str) -> String {
    let mut s = html.to_string();
    for tag in ["<br>", "<br/>", "<br />", "</p>", "</div>", "</li>", "<BR>"] {
        s = s.replace(tag, &format!("{tag}\n"));
    }
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = decode_entities(&out);
    // Trim each line and collapse runs of blank lines.
    let mut lines: Vec<&str> = Vec::new();
    for line in out.lines().map(str::trim_end) {
        if line.trim().is_empty() && lines.last().is_none_or(|l| l.trim().is_empty()) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.trim().is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ConferenceData, ConferenceSolution, EntryPoint};

    fn ep(kind: &str, uri: &str) -> EntryPoint {
        EntryPoint {
            kind: kind.into(),
            uri: uri.into(),
            ..Default::default()
        }
    }

    #[test]
    fn providers() {
        assert_eq!(
            provider("https://meet.google.com/abc-defg-hij"),
            Some("Meet")
        );
        assert_eq!(
            provider("https://us02web.zoom.us/j/123?pwd=x"),
            Some("Zoom")
        );
        assert_eq!(
            provider("https://teams.microsoft.com/l/meetup-join/x"),
            Some("Teams")
        );
        assert_eq!(provider("https://notzoom.us.evil.com/j/1"), None);
        assert_eq!(provider("https://example.com"), None);
    }

    #[test]
    fn extracts_urls_from_text_and_html() {
        let html = r#"Agenda.<br>Join: <a href="https://zoom.us/j/1?pwd=a&amp;b=2">https://zoom.us/j/1?pwd=a&amp;b=2</a>.
            Docs (https://docs.google.com/d/x), ref https://en.wikipedia.org/wiki/Foo_(bar)."#;
        assert_eq!(
            extract_urls(html),
            [
                "https://zoom.us/j/1?pwd=a&b=2",
                "https://docs.google.com/d/x",
                "https://en.wikipedia.org/wiki/Foo_(bar)",
            ]
        );
        assert!(extract_urls("no links, javascript:alert(1)").is_empty());
    }

    #[test]
    fn only_web_urls_are_openable() {
        assert!(is_web_url("https://meet.google.com/x"));
        assert!(!is_web_url("file:///etc/passwd"));
        assert!(!is_web_url("tel:+15551234"));
        assert!(!is_web_url("javascript:alert(1)"));
    }

    #[test]
    fn meeting_link_priority() {
        let mut ev = Event {
            description: Some("Backup: https://zoom.us/j/999".into()),
            ..Default::default()
        };
        assert_eq!(meeting_link(&ev).unwrap().label, "Zoom");
        ev.location = Some("https://teams.microsoft.com/l/x".into());
        assert_eq!(meeting_link(&ev).unwrap().label, "Teams");
        ev.hangout_link = Some("https://meet.google.com/aaa-bbbb-ccc".into());
        assert_eq!(
            meeting_link(&ev).unwrap().url,
            "https://meet.google.com/aaa-bbbb-ccc"
        );
        ev.conference_data = Some(ConferenceData {
            entry_points: vec![
                ep("phone", "tel:+1-555-0100"),
                ep("video", "https://meet.google.com/zzz-zzzz-zzz"),
            ],
            solution: Some(ConferenceSolution {
                name: Some("Google Meet".into()),
            }),
        });
        let m = meeting_link(&ev).unwrap();
        assert_eq!(
            (m.label.as_str(), m.url.as_str()),
            ("Meet", "https://meet.google.com/zzz-zzzz-zzz")
        );
        // Other links exclude the call link itself.
        assert_eq!(
            other_links(&ev),
            ["https://teams.microsoft.com/l/x", "https://zoom.us/j/999"]
        );
    }

    #[test]
    fn add_on_conference_uses_solution_name() {
        let ev = Event {
            conference_data: Some(ConferenceData {
                entry_points: vec![ep("video", "https://acme.example/room/1")],
                solution: Some(ConferenceSolution {
                    name: Some("Acme Rooms".into()),
                }),
            }),
            ..Default::default()
        };
        assert_eq!(meeting_link(&ev).unwrap().label, "Acme Rooms");
        assert!(meeting_link(&Event::default()).is_none());
    }

    #[test]
    fn phone_dial_ins() {
        let mut phone = ep("phone", "tel:+1-555-0100");
        phone.label = Some("+1 555-0100".into());
        phone.pin = Some("123456".into());
        let ev = Event {
            conference_data: Some(ConferenceData {
                entry_points: vec![phone, ep("phone", "tel:+44-20-1234")],
                solution: None,
            }),
            ..Default::default()
        };
        assert_eq!(
            phone_entries(&ev),
            ["+1 555-0100 · PIN 123456#", "+44-20-1234"]
        );
    }

    #[test]
    fn printable_drops_escape_sequences_and_direction_overrides() {
        // Set the clipboard (OSC 52), retitle the window, colour, a hidden
        // hyperlink (OSC 8), clear the screen, and a C1 control.
        let title = "\x1b]52;c;ZXZpbA==\x07\x1b]0;pwned\x07\x1b[31mStandup\x1b[0m \
                     \x1b]8;;https://evil.example\x1b\\Join\x1b]8;;\x1b\\\x1b[2J\u{9b}";
        let out = printable(title);
        assert!(!out.chars().any(char::is_control), "{out:?}");
        assert!(out.contains("Standup") && out.contains("Join"), "{out:?}");
        // Right-to-left override: "exe.pdf" would display as "fdp.exe".
        assert_eq!(printable("report\u{202E}fdp.exe"), "reportfdp.exe");
        assert_eq!(printable("a\tb\nc"), "a b c");
        assert_eq!(
            printable("Café · 10:00 – 11:00 🎉"),
            "Café · 10:00 – 11:00 🎉"
        );
    }

    #[test]
    fn html_to_plain_text() {
        let html =
            "<p>Hello <b>team</b>,</p><p></p><br><ul><li>one</li><li>two &amp; three</li></ul>";
        assert_eq!(plain_text(html), "Hello team,\n\none\ntwo & three");
        assert_eq!(plain_text("plain\n\n\n\ntext"), "plain\n\ntext");
    }
}
