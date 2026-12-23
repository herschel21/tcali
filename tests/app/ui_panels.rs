//! The main screen: richer rows, the details panel, Up next, the next day
//! and the busy bars.

use super::*;
use tcali::model::Attendee;

fn person(email: &str, status: &str) -> Attendee {
    Attendee {
        email: email.into(),
        response_status: status.into(),
        ..Default::default()
    }
}

/// Today, at 10:30:
/// - Standup 9:00–9:15, Meet, yours with 5 guests (over);
/// - Design review 10:00–11:00, Meet, room Conf, Boss invited you (not
///   answered; on now);
/// - Lunch 13:00–14:00 at "Café Blue, MG Road, Bangalore", Sam invited you
///   (accepted);
/// - Planning 15:00–16:00, Sam invited you (maybe).
///
/// Tomorrow: Retro 11:00–12:00.
pub fn busy_day() -> Fake {
    let mut fake = Fake::with_events();
    fake.events.clear();
    let me_organizer = Attendee {
        email: "me@example.com".into(),
        is_self: true,
        organizer: true,
        response_status: "accepted".into(),
        ..Default::default()
    };
    let mut standup = timed("s", "Standup", today(), (9, 0), (9, 15));
    standup.hangout_link = Some("https://meet.google.com/aaa-aaaa-aaa".into());
    standup.attendees = vec![me_organizer.clone()];
    for n in ["a", "b", "c", "d", "e"] {
        standup
            .attendees
            .push(person(&format!("{n}@example.com"), "accepted"));
    }
    let mut review = invite("r", "Design review", "needsAction");
    review.start = timed("x", "", today(), (10, 0), (11, 0)).start;
    review.end = timed("x", "", today(), (10, 0), (11, 0)).end;
    review.hangout_link = Some("https://meet.google.com/bbb-bbbb-bbb".into());
    review.attendees.push(Attendee {
        email: "c_conf@resource.calendar.google.com".into(),
        display_name: Some("Conf (8)".into()),
        resource: true,
        ..Default::default()
    });
    let mut lunch = invite("l", "Lunch", "accepted");
    lunch.start = timed("x", "", today(), (13, 0), (14, 0)).start;
    lunch.end = timed("x", "", today(), (13, 0), (14, 0)).end;
    lunch.attendees[0].email = "sam@example.com".into();
    lunch.location = Some("Café Blue, MG Road, Bangalore".into());
    let mut planning = invite("p", "Planning", "tentative");
    planning.start = timed("x", "", today(), (15, 0), (16, 0)).start;
    planning.end = timed("x", "", today(), (15, 0), (16, 0)).end;
    fake.events = vec![
        standup,
        review,
        lunch,
        planning,
        timed("t", "Retro", today() + Duration::days(1), (11, 0), (12, 0)),
    ];
    fake
}

pub fn busy_app(fake: &mut Fake) -> App {
    let mut app = started(fake);
    app.now = at(10, 30);
    app.select_day(today());
    app
}

fn line_of<'a>(screen: &'a str, text: &str) -> &'a str {
    screen
        .lines()
        .find(|l| l.contains(text))
        .unwrap_or_else(|| panic!("no {text}\n{screen}"))
}

#[test]
fn rows_say_more() {
    let mut fake = busy_day();
    let app = busy_app(&mut fake);
    let (lines, _) = ui::event_list_lines(&app);
    let row = |name: &str| {
        lines
            .iter()
            .find_map(|l| match l {
                ListLine::Row {
                    summary,
                    place,
                    people,
                    answer,
                    when,
                    ..
                } if summary == name => Some((place.clone(), *people, *answer, when.clone())),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {name}"))
    };
    assert_eq!(row("Standup"), (None, 5, None, None), "yours, and over");
    assert_eq!(
        row("Design review"),
        (
            Some("Conf (8)".into()),
            1,
            Some("not answered"),
            Some("ends in 30 min".into())
        )
    );
    assert_eq!(
        row("Lunch"),
        (
            Some("Café Blue".into()),
            1,
            Some("✓ going"),
            Some("in 2 h 30 min".into())
        )
    );
    assert_eq!(row("Planning").2, Some("maybe"));

    // Wide: everything. Narrow: the least important goes first, and the
    // time until it always has a gap before it.
    // (129: as wide as the list gets without the details panel.)
    let wide = render(&app, 129, 34);
    assert!(!wide.contains(" Details "));
    let l = line_of(&wide, "Design review");
    assert!(
        l.contains("Design review ▶ Meet · not answered · Conf (8) · 1 guest"),
        "{l}"
    );
    assert!(l.contains("ends in 30 min"), "{l}");
    let narrow = render(&app, 90, 26);
    let l = line_of(&narrow, "Design review");
    assert!(
        l.contains("Design review ▶ Meet") && !l.contains("Conf"),
        "{l}"
    );
    assert!(l.contains("  ends in 30 min"), "{l}");
    // Event rows (they have a "09:00 – 10:00" time).
    for l in narrow
        .lines()
        .filter(|l| l.contains(" in ") && l.contains(" – "))
    {
        assert!(l.contains("  in ") || l.contains("  ends in "), "{l}");
    }
}

#[test]
fn details_beside_the_list_on_wide_screens() {
    assert_eq!(ui::details_panel_width(104), None);
    assert_eq!(ui::details_panel_width(105), Some(44));
    assert_eq!(ui::details_panel_width(400), Some(72));
    let mut fake = busy_day();
    let mut app = busy_app(&mut fake);
    let wide = render(&app, 160, 34);
    assert!(line_of(&wide, " Details ").contains("╭"));
    assert!(wide.contains("meet.google.com/aaa-aaaa-aaa"), "Standup's");
    // It follows the selection.
    press(&mut app, "j");
    let wide = render(&app, 160, 34);
    assert!(wide.contains("meet.google.com/bbb-bbbb-bbb"), "{wide}");
    assert!(!wide.contains("meet.google.com/aaa-aaaa-aaa"));
    // Too narrow: no panel; Enter still opens details.
    assert!(!render(&app, 120, 34).contains(" Details "));
    enter(&mut app);
    assert!(render(&app, 120, 34).contains(" Event details "));
    // No event selected.
    app.handle_key(key(KeyCode::Esc));
    app.select_day(today() + Duration::days(5));
    assert!(render(&app, 160, 34).contains("Select an event to see it here."));
}

#[test]
fn when_and_where_details() {
    let mut fake = busy_day();
    let mut call = timed(
        "z",
        "Zoom call",
        today() + Duration::days(1),
        (9, 0),
        (9, 30),
    );
    call.location = Some("https://zoom.us/j/123".into());
    fake.events.push(call);
    let mut app = busy_app(&mut fake);
    // (When and where of a row today or, below it, tomorrow.)
    let when_of = |app: &App, name: &str| {
        ui::event_list_lines(app)
            .0
            .into_iter()
            .chain(ui::next_day_lines(app, 0, 99))
            .find_map(|l| match l {
                ListLine::Row {
                    summary,
                    when,
                    place,
                    ..
                } if summary == name => Some((when, place)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no row {name}"))
    };
    // Rounded up: at 9:59:30 it is "in 1 min", not "in 0 min".
    app.now = at(9, 59) + Duration::seconds(30);
    assert_eq!(
        when_of(&app, "Design review").0.as_deref(),
        Some("in 1 min")
    );
    // More than 12 hours away: no countdown.
    app.now = at(20, 0);
    assert_eq!(when_of(&app, "Zoom call").0, None, "13 h away");
    app.now = at(21, 30);
    assert_eq!(
        when_of(&app, "Zoom call").0.as_deref(),
        Some("in 11 h 30 min")
    );
    // A link in Location is the call, not a place.
    assert_eq!(when_of(&app, "Zoom call").1, None);
}

#[test]
fn up_next_under_the_calendar() {
    let mut fake = busy_day();
    // Declined: never "up next".
    let mut no = invite("n", "Declined", "declined");
    no.start = timed("x", "", today(), (12, 0), (12, 30)).start;
    no.end = timed("x", "", today(), (12, 0), (12, 30)).end;
    fake.events.push(no);
    let mut app = busy_app(&mut fake);
    let card = |app: &App| {
        let s = render(app, 120, 34);
        s.lines()
            .map(|l| l.chars().take(25).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    };
    // On now, with a call starting within 10 minutes of now: J joins it.
    let c = card(&app);
    for text in [
        "╭ NOW ",
        "Design review",
        "10:00 – 11:00",
        "ends in 30 min",
        "▶ Meet · J joins",
        "Conf (8)",
    ] {
        assert!(c.contains(text), "{text}\n{c}");
    }
    app.now = at(11, 30);
    let c = card(&app);
    for text in ["╭ UP NEXT ", "Lunch", "in 1 h 30 min", "Café Blue"] {
        assert!(c.contains(text), "{text}\n{c}");
    }
    assert!(!c.contains("J joins"));
    // A call more than 10 minutes away: shown, not joinable yet.
    app.now = at(9, 40);
    let c = card(&app);
    assert!(c.contains("Design review") && c.contains("▶ Meet"), "{c}");
    assert!(!c.contains("J joins"), "{c}");
    // After the last one today: tomorrow's.
    app.now = at(17, 0);
    let c = card(&app);
    assert!(
        c.contains("╭ UP NEXT · tomorrow ") && c.contains("Retro"),
        "{c}"
    );
    // Nothing left: no card.
    app.now = at(23, 0) + Duration::days(1);
    assert!(!card(&app).contains("UP NEXT"));
}

#[test]
fn the_next_day_under_a_short_one() {
    let mut fake = busy_day();
    let mut app = busy_app(&mut fake);
    let s = render(&app, 100, 30);
    assert!(s.contains(" NEXT · TOMORROW · Wed, 2026-02-04"), "{s}");
    assert!(line_of(&s, "Retro").contains("11:00 – 12:00"));
    // Not when it wouldn't fit, nor in the agenda.
    assert!(render(&app, 100, 18).contains("NEXT ·"), "just fits");
    assert!(!render(&app, 100, 16).contains("NEXT ·"));
    press(&mut app, "A");
    assert!(!render(&app, 100, 30).contains("NEXT ·"));
    press(&mut app, "A");
    // A day before an empty one.
    app.select_day(today() + Duration::days(1));
    let s = render(&app, 100, 30);
    assert!(s.contains(" NEXT · Thursday, 2026-02-05"), "{s}");
    // Selection stays in the open day: j doesn't reach the next day.
    press(&mut app, "jjj");
    assert_eq!(
        app.selected_row().map(|r| r.summary.as_str()),
        Some("Retro")
    );
}

#[test]
fn busy_bars_in_the_week_strip() {
    let mut fake = busy_day();
    // Overlaps count once; declined and free time don't count.
    fake.events
        .push(timed("o", "Overlap", today(), (9, 10), (9, 30)));
    let mut no = invite("n", "Declined", "declined");
    no.start = timed("x", "", today(), (17, 0), (18, 0)).start;
    no.end = timed("x", "", today(), (17, 0), (18, 0)).end;
    fake.events.push(no);
    let mut free = timed("f", "Free", today(), (18, 0), (19, 0));
    free.transparency = Some("transparent".into());
    fake.events.push(free);
    let app = busy_app(&mut fake);
    // 9:00–9:30, 10–11, 13–14, 15–16.
    assert_eq!(app.busy_minutes(today()), 210);
    assert_eq!(app.busy_minutes(today() + Duration::days(1)), 60);
    assert_eq!(app.busy_minutes(today() + Duration::days(2)), 0);
    assert_eq!(ui::busy_bar(&app, today()).as_deref(), Some("██░░ 4h"));
    assert_eq!(
        ui::busy_bar(&app, today() + Duration::days(1)).as_deref(),
        Some("█░░░ 1h")
    );
    assert_eq!(ui::busy_bar(&app, today() + Duration::days(2)), None);
    let s = render(&app, 100, 30);
    assert!(s.contains("██░░ 4h") && s.contains("█░░░ 1h"), "{s}");
}

#[test]
fn the_form_shows_reminder_and_colour_whole() {
    let mut fake = busy_day();
    let mut app = busy_app(&mut fake);
    press(&mut app, "n");
    let s = render(&app, 100, 34);
    let l = line_of(&s, "Reminder");
    assert!(
        l.contains("‹ Calendar's default ›   Colour ● ‹ Calendar's ›"),
        "{l}"
    );
    // Still fits an 80-column terminal.
    let s = render(&app, 80, 30);
    assert!(line_of(&s, "Reminder").contains("‹ Calendar's ›"));
}
