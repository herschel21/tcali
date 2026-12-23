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
    web_url(url).is_some()
}

/// `url` as the URL parser writes it back, if it is a plain web link:
/// percent-encoded, with no control characters, spaces or quotes left in
/// it. This form, never the text as typed in the invite, is what is shown,
/// copied and handed to the browser.
pub fn web_url(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    matches!(u.scheme(), "http" | "https").then(|| u.to_string())
}

/// The host a link really goes to (`zoom.us`), for showing next to a name
/// the invite chose.
fn host(url: &str) -> Option<String> {
    url::Url::parse(url).ok()?.host_str().map(str::to_string)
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
        if let Some(url) = web_url(candidate)
            && !out.contains(&url)
        {
            out.push(url);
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
///
/// A known provider is named from the link's real host. Otherwise the
/// name the event gives (an add-on's, which whoever sent the invite
/// controls) is shown with the host, so "Google Meet" pointing anywhere
/// else reads "Google Meet · elsewhere.example".
pub fn meeting_link(ev: &Event) -> Option<MeetingLink> {
    if let Some(cd) = &ev.conference_data
        && let Some(url) = cd
            .entry_points
            .iter()
            .filter(|e| e.kind == "video")
            .find_map(|e| web_url(&e.uri))
    {
        let label = match provider(&url) {
            Some(p) => p.to_string(),
            None => {
                let name = cd
                    .solution
                    .as_ref()
                    .and_then(|s| s.name.as_deref())
                    .map(printable)
                    .filter(|n| !n.trim().is_empty())
                    .unwrap_or_else(|| "Video call".into());
                match host(&url) {
                    Some(h) => format!("{} · {h}", name.trim()),
                    None => name,
                }
            }
        };
        return Some(MeetingLink { label, url });
    }
    if let Some(url) = ev.hangout_link.as_deref().and_then(web_url) {
        // Google sets this field itself; still, name it from its host.
        let label = match provider(&url) {
            Some(p) => p.to_string(),
            None => format!("Meet · {}", host(&url).unwrap_or_default()),
        };
        return Some(MeetingLink { label, url });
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
            '\t' | '\n' | '\r' | '\u{2028}' | '\u{2029}' => Some(' '),
            c if c.is_control() || is_invisible_control(c) => None,
            c => Some(c),
        })
        .collect()
}

/// Invisible characters an invite can use to make text look like something
/// else: Unicode direction marks and overrides (U+061C, U+200E/F,
/// U+202A–U+202E, U+2066–U+2069), zero-width space and word joiner (U+200B,
/// U+2060), the byte-order mark (U+FEFF) and the line / paragraph
/// separators (U+2028/9). Not the zero-width joiners (U+200C/D): emoji and
/// several scripts need them.
pub fn is_invisible_control(c: char) -> bool {
    matches!(
        c,
        '\u{061C}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{2060}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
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
        assert_eq!(
            meeting_link(&ev).unwrap().label,
            "Acme Rooms · acme.example"
        );
        assert!(meeting_link(&Event::default()).is_none());
    }

    #[test]
    fn an_invite_cannot_dress_a_link_up_as_a_known_call() {
        let call = |uri: &str, name: &str| Event {
            conference_data: Some(ConferenceData {
                entry_points: vec![ep("video", uri)],
                solution: Some(ConferenceSolution {
                    name: Some(name.into()),
                }),
            }),
            ..Default::default()
        };
        // The add-on's name, with where the link really goes.
        let m = meeting_link(&call("https://evil.example/join", "Google Meet")).unwrap();
        assert_eq!(m.label, "Google Meet · evil.example");
        // A lookalike host is not Zoom.
        let m = meeting_link(&call("https://zoom.us.evil.example/j/1", "Zoom")).unwrap();
        assert_eq!(m.label, "Zoom · zoom.us.evil.example");
        // A name with no text, or escape codes, still shows the host.
        let m = meeting_link(&call("https://x.example/", "\u{202E}\x1b[8m ")).unwrap();
        assert_eq!(m.label, "[8m · x.example");
        let m = meeting_link(&call("https://x.example/", "  ")).unwrap();
        assert_eq!(m.label, "Video call · x.example");
        // A real Meet link keeps its plain name whatever the add-on says.
        let m = meeting_link(&call("https://meet.google.com/abc", "Totally Zoom")).unwrap();
        assert_eq!(m.label, "Meet");
        // A hangoutLink that isn't Meet says where it goes.
        let ev = Event {
            hangout_link: Some("https://evil.example/".into()),
            ..Default::default()
        };
        assert_eq!(meeting_link(&ev).unwrap().label, "Meet · evil.example");
    }

    #[test]
    fn links_are_handed_on_in_their_normal_form() {
        // Control characters and spaces in an invite's link never reach the
        // browser, the clipboard or the screen as typed.
        let m = meeting_link(&Event {
            conference_data: Some(ConferenceData {
                entry_points: vec![ep("video", "https://zoom.us/j/1\x1b[8m?pwd=a b")],
                solution: None,
            }),
            ..Default::default()
        })
        .unwrap();
        assert_eq!(m.url, "https://zoom.us/j/1%1B[8m?pwd=a%20b");
        assert!(!m.url.chars().any(|c| c.is_control() || c == ' '));
        assert_eq!(
            extract_urls("see https://Zoom.US/j/2\x07x and https://zoom.us/j/2\x07x"),
            ["https://zoom.us/j/2%07x"],
            "one link, written one way"
        );
        assert_eq!(
            web_url("https://example.com"),
            Some("https://example.com/".into())
        );
        assert_eq!(web_url("file:///etc/passwd"), None);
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
        assert_eq!(printable("a\tb\nc\u{2028}d"), "a b c d");
        assert_eq!(printable("zero\u{200B}width\u{FEFF}"), "zerowidth");
        // Joiners stay: they hold emoji and scripts together.
        assert_eq!(printable("👩\u{200D}💻"), "👩\u{200D}💻");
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
