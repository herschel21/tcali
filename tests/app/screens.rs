//! The pictures of TCALI in the user guide and the README, drawn from the
//! real UI with demo data (no network, no account). Not part of the normal
//! test run: `scripts/screenshots.sh` runs it and turns the pages into PNGs.
//!
//! It writes `docs/manual/screens/NAME.tex` (one `\hbox` per terminal row,
//! for the guide) and `target/screens/NAME.html` (for the README's PNGs).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use serde_json::json;

use super::*;

const ME: &str = "me@example.com";

fn person(email: &str, name: &str, status: &str) -> Attendee {
    Attendee {
        email: email.into(),
        display_name: Some(name.into()),
        response_status: status.into(),
        ..Default::default()
    }
}

fn me(status: &str, organizer: bool) -> Attendee {
    Attendee {
        email: ME.into(),
        is_self: true,
        organizer,
        response_status: status.into(),
        ..Default::default()
    }
}

fn priya(status: &str) -> Attendee {
    person("priya.sharma@example.com", "Priya Sharma", status)
}
fn sam(status: &str) -> Attendee {
    person("sam.patel@example.com", "Sam Patel", status)
}
fn sarah(status: &str) -> Attendee {
    person("sarah.lee@example.com", "Sarah Lee", status)
}
fn alex(status: &str) -> Attendee {
    person("alex.kim@example.com", "Alex Kim", status)
}

fn meet(ev: &mut Event, code: &str) {
    ev.hangout_link = Some(format!("https://meet.google.com/{code}"));
}

fn at_day(d: NaiveDate, id: &str, title: &str, s: (u32, u32), e: (u32, u32)) -> Event {
    timed(id, title, d, s, e)
}

/// A believable week around Tue 3 Feb 2026, the tests' "today".
fn demo() -> Fake {
    let t = today();
    let day = |n: i64| t + Duration::days(n);
    let mut mine = Vec::new();

    let mut standup = at_day(t, "standup", "Daily standup", (9, 30), (9, 45));
    standup.recurring_event_id = Some("standup-series".into());
    meet(&mut standup, "abc-defg-hij");
    standup.attendees = vec![
        me("accepted", true),
        priya("accepted"),
        sam("accepted"),
        sarah("accepted"),
        alex("accepted"),
    ];
    mine.push(standup);

    let mut review = at_day(t, "review", "Design review", (11, 0), (12, 0));
    meet(&mut review, "xyz-abcd-efg");
    review.conference_data = Some(
        serde_json::from_value(json!({
            "entryPoints": [
                {"entryPointType": "video", "uri": "https://meet.google.com/xyz-abcd-efg"},
                {"entryPointType": "phone", "uri": "tel:+1-555-0100", "label": "+1 555-0100", "pin": "123456789"}
            ],
            "conferenceSolution": {"name": "Google Meet"}
        }))
        .unwrap(),
    );
    review.description = Some(
        "Walk through the new onboarding screens.\nNotes: https://docs.example.com/onboarding"
            .into(),
    );
    review.attendees = vec![
        Attendee {
            organizer: true,
            ..priya("accepted")
        },
        me("needsAction", false),
        sam("tentative"),
        sarah("accepted"),
        Attendee {
            email: "c_board@resource.calendar.google.com".into(),
            display_name: Some("BLR-5F-Board (8)".into()),
            resource: true,
            response_status: "accepted".into(),
            ..Default::default()
        },
    ];
    mine.push(review);

    let mut lunch = at_day(t, "lunch", "Lunch with Alex", (12, 30), (13, 30));
    lunch.location = Some("Café Blue, MG Road".into());
    lunch.color_id = Some("5".into());
    lunch.attendees = vec![
        Attendee {
            organizer: true,
            ..alex("accepted")
        },
        me("accepted", false),
    ];
    mine.push(lunch);

    let mut one = at_day(t, "one", "1:1 with Sam", (15, 0), (15, 30));
    one.location = Some("https://zoom.us/j/5550100".into());
    one.attendees = vec![me("accepted", true), sam("accepted")];
    mine.push(one);

    let mut focus = at_day(t, "focus", "Focus time", (16, 0), (17, 30));
    focus.event_type = Some("focusTime".into());
    focus.color_id = Some("8".into());
    mine.push(focus);

    // The rest of the week (and the next), for the strip, week and agenda.
    let mut hiring = at_day(day(-1), "hiring", "Hiring sync", (14, 0), (15, 0));
    meet(&mut hiring, "hir-ing0-syn");
    mine.push(hiring);
    let mut customer = at_day(day(1), "customer", "Customer call", (10, 0), (11, 30));
    meet(&mut customer, "cus-tome-rca");
    customer.attendees = vec![me("accepted", true), priya("accepted")];
    mine.push(customer);
    mine.push(at_day(day(2), "offsite", "Offsite prep", (13, 0), (15, 0)));
    let mut weekly = at_day(day(3), "weekly", "Weekly review", (16, 0), (17, 0));
    meet(&mut weekly, "wee-klyr-evw");
    mine.push(weekly);
    let mut one2 = at_day(day(7), "one2", "1:1 with Sam", (15, 0), (15, 30));
    one2.location = Some("https://zoom.us/j/5550100".into());
    mine.push(one2);
    mine.push(at_day(day(8), "dentist", "Dentist", (8, 30), (9, 15)));
    // Last week: people you met (for the guest list's suggestions).
    let mut kickoff = at_day(day(-6), "kickoff", "Project kickoff", (11, 0), (12, 0));
    kickoff.attendees = vec![me("accepted", true), sam("accepted"), sarah("accepted")];
    mine.push(kickoff);
    let mut sync = at_day(day(-5), "sync", "API sync", (14, 0), (14, 30));
    sync.attendees = vec![me("accepted", true), sam("accepted")];
    mine.push(sync);

    let team_cal = other_cal("team@group.calendar.google.com", "Team", "writer", true);
    let mut release = all_day("release", "Release 2.4 goes out", t);
    release.description = Some("Ship it.".into());
    let team = vec![
        release,
        at_day(day(-1), "planning", "Sprint planning", (10, 0), (11, 0)),
        at_day(day(1), "retro", "Retro", (16, 0), (17, 0)),
        at_day(day(3), "demo", "Demo day", (11, 0), (12, 30)),
        at_day(day(6), "planning2", "Sprint planning", (10, 0), (11, 0)),
    ];

    let busy = |d: NaiveDate, (sh, sm): (u32, u32), (eh, em): (u32, u32)| {
        (
            d.and_hms_opt(sh, sm, 0).unwrap(),
            d.and_hms_opt(eh, em, 0).unwrap(),
        )
    };
    Fake {
        events: mine,
        others: vec![(team_cal, team)],
        people: vec![(
            "sam.patel@example.com".into(),
            vec![
                busy(t, (13, 30), (14, 30)),
                busy(day(1), (10, 0), (11, 30)),
                busy(day(3), (14, 0), (15, 0)),
            ],
        )],
        ..Default::default()
    }
}

/// The demo app at 10:50, Design review selected.
fn demo_app(fake: &mut Fake) -> App {
    let mut app = started(fake);
    app.now = at(10, 50);
    app.select_day(today());
    while app
        .selected_row()
        .is_some_and(|r| r.summary != "Design review")
    {
        press(&mut app, "j");
    }
    // The status line then shows what's next, as it does when idle.
    app.status.clear();
    app
}

fn draw_buffer(app: &App, w: u16, h: u16) -> Buffer {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| ui::draw(f, app)).unwrap();
    term.backend().buffer().clone()
}

/// A run of cells that look the same.
struct Run {
    fg: String,
    bg: Option<String>,
    bold: bool,
    italic: bool,
    strike: bool,
    under: bool,
    text: String,
}

fn hex(c: Color, default: &str) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("{r:02X}{g:02X}{b:02X}"),
        _ => default.to_string(),
    }
}

const FG: &str = "DBE2F0";
const BG: &str = "0D1220";

/// Each row of the screen as runs of same-looking cells.
fn runs(buf: &Buffer) -> Vec<Vec<Run>> {
    let area = buf.area;
    (0..area.height)
        .map(|y| {
            let mut row: Vec<Run> = Vec::new();
            for x in 0..area.width {
                let cell = &buf[(x, y)];
                let sym = cell.symbol();
                if sym.is_empty() {
                    continue; // the second half of a wide character
                }
                let m = cell.modifier;
                let bg = Some(hex(cell.bg, BG)).filter(|b| b != BG);
                let next = Run {
                    fg: hex(cell.fg, FG),
                    bg,
                    bold: m.contains(Modifier::BOLD),
                    italic: m.contains(Modifier::ITALIC),
                    strike: m.contains(Modifier::CROSSED_OUT),
                    under: m.contains(Modifier::UNDERLINED),
                    text: sym.to_string(),
                };
                match row.last_mut() {
                    Some(r)
                        if r.fg == next.fg
                            && r.bg == next.bg
                            && (r.bold, r.italic, r.strike, r.under)
                                == (next.bold, next.italic, next.strike, next.under) =>
                    {
                        r.text.push_str(sym)
                    }
                    _ => row.push(next),
                }
            }
            row
        })
        .collect()
}

/// TeX for the guide: ASCII punctuation as `\char"XX `, the rest as is.
fn tex_text(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || !c.is_ascii() {
            out.push(c);
        } else {
            let _ = write!(out, "\\char\"{:X} ", c as u32);
        }
    }
    out
}

fn to_tex(name: &str, buf: &Buffer) -> String {
    let mut out = format!("% TCALI screen '{name}': real output, rendered with demo data.\n");
    let rows: Vec<String> = runs(buf)
        .into_iter()
        .map(|row| {
            let mut line = String::from("\\hbox{\\tstrut ");
            for r in row {
                let mut inner = format!("\\color[HTML]{{{}}}", r.fg);
                if r.bold {
                    inner.push_str("\\bfseries ");
                }
                if r.italic {
                    inner.push_str("\\itshape ");
                }
                let mut text = tex_text(&r.text);
                if r.strike {
                    text = format!("\\tstrike{{{text}}}");
                }
                if r.under {
                    text = format!("\\tunder{{{text}}}");
                }
                let _ = match r.bg {
                    Some(bg) => write!(
                        line,
                        "\\colorbox[HTML]{{{bg}}}{{\\tstrut {{{inner}{text}}}}}"
                    ),
                    None => write!(line, "{{{inner}{text}}}"),
                };
            }
            line.push('}');
            line
        })
        .collect();
    out.push_str(&rows.join("\n\\kern-0.2pt\n"));
    out.push('\n');
    out
}

fn html_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A page with the screen in a window, for a PNG.
fn to_html(buf: &Buffer) -> String {
    let mut rows = String::new();
    for row in runs(buf) {
        rows.push_str("<div class=row>");
        for r in row {
            let mut style = format!("color:#{}", r.fg);
            if let Some(bg) = &r.bg {
                let _ = write!(style, ";background:#{bg}");
            }
            if r.bold {
                style.push_str(";font-weight:bold");
            }
            if r.italic {
                style.push_str(";font-style:italic");
            }
            if r.strike {
                style.push_str(";text-decoration:line-through");
            }
            if r.under {
                style.push_str(";text-decoration:underline");
            }
            let _ = write!(
                rows,
                "<span style=\"{style}\">{}</span>",
                html_text(&r.text)
            );
        }
        rows.push_str("</div>\n");
    }
    format!(
        r#"<!DOCTYPE html>
<html><head><meta charset="utf-8"><style>
html, body {{ margin: 0; background: transparent; }}
body {{ padding: 40px; display: inline-block; }}
.window {{ background: #{BG}; border-radius: 12px; overflow: hidden;
  box-shadow: 0 18px 40px rgba(0,0,0,.35), 0 0 0 1px rgba(255,255,255,.06); }}
.bar {{ height: 40px; background: #161d33; position: relative;
  font: 14px "DejaVu Sans Mono", monospace; color: #8a93a8;
  display: flex; align-items: center; justify-content: center; }}
.dots {{ position: absolute; left: 16px; top: 14px; display: flex; gap: 8px; }}
.dots i {{ width: 12px; height: 12px; border-radius: 50%; display: block; }}
.screen {{ padding: 14px 16px 16px; font: 15px/17.5px "DejaVu Sans Mono", monospace; }}
.row {{ white-space: pre; height: 17.5px; }}
.row span {{ display: inline-block; height: 17.5px; vertical-align: top; }}
</style></head><body><div class="window">
<div class="bar"><div class="dots"><i style="background:#ff5f57"></i><i style="background:#febc2e"></i><i style="background:#28c840"></i></div>tcali</div>
<div class="screen">
{rows}</div></div></body></html>
"#
    )
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

/// Write the screen as `docs/manual/screens/NAME.tex` (`tex`) and
/// `target/screens/NAME.html` (`png`).
fn save(name: &str, app: &App, (w, h): (u16, u16), tex: bool, png: bool) {
    let buf = draw_buffer(app, w, h);
    if tex {
        let p = root()
            .join("docs/manual/screens")
            .join(format!("{name}.tex"));
        std::fs::write(p, to_tex(name, &buf)).unwrap();
    }
    if png {
        let dir = root().join("target/screens");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{name}.html")), to_html(&buf)).unwrap();
    }
}

#[test]
#[ignore = "writes the screenshots: run scripts/screenshots.sh"]
fn make_screenshots() {
    let size = |h| (100, h);

    let mut fake = demo();
    let app = demo_app(&mut fake);
    save("day", &app, size(27), true, true);

    let mut app = demo_app(&mut fake);
    press(&mut app, "w");
    save("week", &app, size(30), true, true);

    let mut app = demo_app(&mut fake);
    enter(&mut app);
    save("details", &app, size(30), true, true);

    let mut app = demo_app(&mut fake);
    press(&mut app, "nTeam sync");
    app.handle_key(key(KeyCode::Tab));
    save("form", &app, size(30), true, false);

    let mut app = demo_app(&mut fake);
    press(&mut app, "nTeam sync");
    for _ in 0..20 {
        if form(&app).focus == FormField::Guests {
            break;
        }
        app.handle_key(key(KeyCode::Tab));
    }
    press(&mut app, "pri");
    app.handle_key(key(KeyCode::Enter));
    press(&mut app, "sa");
    save("guests", &app, size(31), true, true);

    let mut app = demo_app(&mut fake);
    press(&mut app, "/");
    press(&mut app, "review");
    app.handle_key(key(KeyCode::Enter));
    drive(&mut app, &mut fake);
    save("search", &app, size(20), true, false);

    let mut app = demo_app(&mut fake);
    press(&mut app, "A");
    save("agenda", &app, size(27), true, true);

    let mut app = demo_app(&mut fake);
    press(&mut app, "f");
    save("free", &app, size(28), true, false);

    let mut app = demo_app(&mut fake);
    press(&mut app, "f");
    app.handle_key(key(KeyCode::Tab));
    press(&mut app, "sam");
    app.handle_key(key(KeyCode::Enter));
    app.handle_key(key(KeyCode::Enter));
    drive(&mut app, &mut fake);
    save("free_people", &app, size(28), true, true);
}
