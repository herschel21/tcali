//! Everyday event features: location, reminder, colour, clashes, duplicate.

use super::*;
use tcali::model::{Attendee, EventPayload, Reminder, ReminderOverride, Reminders};

fn tab_to(app: &mut App, field: FormField) {
    for _ in 0..20 {
        if form(app).focus == field {
            return;
        }
        app.handle_key(key(KeyCode::Tab));
    }
    panic!("never reached {field:?}");
}

/// Save the form; the payload it sends.
fn saved(app: &mut App) -> (Option<String>, EventPayload) {
    ctrl(app, 's');
    let jobs = user_jobs(app);
    match &jobs[..] {
        [Job::Save { id, payload }] => (id.clone(), payload.clone()),
        other => panic!("{other:?}"),
    }
}

fn select(app: &mut App, title: &str) {
    app.select_day(today());
    for _ in 0..20 {
        if app.selected_row().is_some_and(|r| r.summary == title) {
            return;
        }
        press(app, "j");
    }
    panic!("no {title}");
}

fn me(status: &str) -> Attendee {
    Attendee {
        email: "me@example.com".into(),
        is_self: true,
        response_status: status.into(),
        ..Default::default()
    }
}

#[test]
fn place_reminder_and_colour_in_a_new_event() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    press(&mut app, "nLunch");
    tab_to(&mut app, FormField::Location);
    press(&mut app, "Cafe Roma");
    tab_to(&mut app, FormField::Reminder);
    // Reminder and Colour fit whole on their line, also on 80 columns.
    for w in [100, 80] {
        let screen = render(&app, w, 30);
        let line = screen.lines().find(|l| l.contains("Reminder")).unwrap();
        assert!(
            line.contains("‹ Calendar's default ›   Colour ● ‹ Calendar's ›"),
            "{line}"
        );
    }
    for _ in 0..3 {
        app.handle_key(key(KeyCode::Right));
    }
    assert!(render(&app, 100, 30).contains("‹ 10 min before ›"));
    assert!(ui::key_hints(&app).contains(&("←/→", "reminder")));
    tab_to(&mut app, FormField::Color);
    app.handle_key(key(KeyCode::Left)); // wraps to the last colour
    assert!(render(&app, 100, 30).contains("‹ Tomato ›"));
    let (id, p) = saved(&mut app);
    assert_eq!(id, None);
    assert_eq!(p.location.as_deref(), Some("Cafe Roma"));
    assert_eq!(p.reminder, Some(Reminder::Before(10)));
    assert_eq!(p.color, Some(Some("11".into())));

    // Left alone, a new event sends none of them.
    press(&mut app, "nTea");
    let (_, p) = saved(&mut app);
    assert_eq!((p.location, p.reminder, p.color), (None, None, None));
}

#[test]
fn an_edit_sends_only_what_changed() {
    let mut fake = Fake::with_events();
    let mut ev = timed("w", "Workshop", today(), (14, 0), (16, 0));
    ev.location = Some("https://zoom.us/j/1".into());
    ev.color_id = Some("5".into());
    ev.reminders = Some(Reminders {
        use_default: false,
        overrides: vec![ReminderOverride {
            method: "popup".into(),
            minutes: 20,
        }],
    });
    fake.events.push(ev);
    let mut app = started(&mut fake);
    select(&mut app, "Workshop");
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    let f = form(&app);
    assert_eq!(f.location.value, "https://zoom.us/j/1");
    assert_eq!(f.reminder_label(), "20 min before");
    assert_eq!(f.color_name(), "Banana");
    let (id, p) = saved(&mut app);
    assert_eq!(id.as_deref(), Some("w"));
    assert_eq!(
        (p.location, p.reminder, p.color),
        (None, None, None),
        "nothing changed: the Zoom link in the location is left alone"
    );

    // Change all three: 20 min stays a choice, between 15 and 30.
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    tab_to(&mut app, FormField::Location);
    ctrl(&mut app, 'u');
    tab_to(&mut app, FormField::Reminder);
    app.handle_key(key(KeyCode::Right));
    assert_eq!(form(&app).reminder_label(), "30 min before");
    app.handle_key(key(KeyCode::Left));
    app.handle_key(key(KeyCode::Left));
    assert_eq!(form(&app).reminder_label(), "15 min before");
    app.handle_key(key(KeyCode::Right));
    app.handle_key(key(KeyCode::Right));
    tab_to(&mut app, FormField::Color);
    app.handle_key(key(KeyCode::Right));
    assert_eq!(form(&app).color_name(), "Tangerine");
    let (_, p) = saved(&mut app);
    assert_eq!(p.location.as_deref(), Some(""), "cleared");
    assert_eq!(p.reminder, Some(Reminder::Before(30)));
    assert_eq!(p.color, Some(Some("6".into())));
}

#[test]
fn reminders_the_form_cant_show_are_kept() {
    let mut fake = Fake::with_events();
    let mut ev = timed("w", "Workshop", today(), (14, 0), (16, 0));
    let popup = |m| ReminderOverride {
        method: "popup".into(),
        minutes: m,
    };
    ev.reminders = Some(Reminders {
        use_default: false,
        overrides: vec![popup(10), popup(60)],
    });
    fake.events.push(ev);
    let mut app = started(&mut fake);
    select(&mut app, "Workshop");
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    assert_eq!(form(&app).reminder_label(), "As set in Google");
    let (_, p) = saved(&mut app);
    assert_eq!(p.reminder, None, "kept");
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    tab_to(&mut app, FormField::Reminder);
    app.handle_key(key(KeyCode::Right));
    assert_eq!(form(&app).reminder_label(), "Calendar's default");
    let (_, p) = saved(&mut app);
    assert_eq!(p.reminder, Some(Reminder::Default));
}

#[test]
fn clashes_are_marked_and_warned() {
    let mut fake = Fake::with_events(); // Standup 09:00–09:30 today
    fake.events
        .push(timed("p", "Planning", today(), (9, 15), (10, 0)));
    let mut declined = timed("x", "Skipped", today(), (9, 0), (9, 45));
    declined.attendees = vec![me("declined")];
    fake.events.push(declined);
    fake.events
        .push(timed("l", "Lunch", today(), (13, 0), (14, 0)));
    let mut app = started(&mut fake);
    let screen = render(&app, 100, 30);
    let line = |title: &str| {
        screen
            .lines()
            .find(|l| l.contains(title))
            .unwrap_or_else(|| panic!("{title}: {screen}"))
            .to_string()
    };
    assert!(line("Standup").contains('⚠'));
    assert!(line("Planning").contains('⚠'));
    assert!(!line("Skipped").contains('⚠'), "declined: doesn't count");
    assert!(!line("Lunch").contains('⚠'));

    // A new event over Planning: a warning, but it can still be saved.
    press(&mut app, "n");
    let day = today().format("%Y-%m-%d");
    set_form(
        &mut app,
        "Call",
        &format!("{day} 09:45"),
        &format!("{day} 10:30"),
    );
    let screen = render(&app, 100, 30);
    assert!(screen.contains("⚠ Clashes with Planning ("), "{screen}");
    set_form(
        &mut app,
        "Call",
        &format!("{day} 08:30"),
        &format!("{day} 09:30"),
    );
    assert!(render(&app, 100, 30).contains("⚠ Clashes with Standup (09:00"));
    assert!(render(&app, 100, 30).contains("and 1 more"));
    set_form(
        &mut app,
        "Call",
        &format!("{day} 11:00"),
        &format!("{day} 12:00"),
    );
    assert!(!render(&app, 100, 30).contains("Clashes"));
    let (id, _) = saved(&mut app);
    assert_eq!(id, None);

    // Editing an event doesn't clash with itself.
    select(&mut app, "Lunch");
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    assert!(!render(&app, 100, 30).contains("Clashes"));
}

#[test]
fn duplicate_copies_an_event_into_a_new_one() {
    let mut fake = Fake::with_events();
    let mut ev = timed("m", "Design review", today(), (11, 0), (12, 0));
    ev.location = Some("Room 4".into());
    ev.description = Some("Agenda: onboarding".into());
    ev.color_id = Some("11".into());
    ev.hangout_link = Some("https://meet.google.com/abc-defg-hij".into());
    ev.attendees = vec![
        me("accepted"),
        Attendee {
            email: "priya@example.com".into(),
            ..Default::default()
        },
    ];
    fake.events.push(ev);
    let mut app = started(&mut fake);
    select(&mut app, "Design review");
    press(&mut app, "D");
    assert!(
        app.status.starts_with("Copy of \"Design review\""),
        "{}",
        app.status
    );
    let f = form(&app);
    assert_eq!(f.editing, None, "a new event");
    assert_eq!(f.title.value, "Design review");
    assert_eq!((f.focus, f.start.selected), (FormField::Start, true));
    assert_eq!(f.location.value, "Room 4");
    assert_eq!(f.color_name(), "Tomato");
    assert!(f.meet, "a new Meet link, not the original's");
    assert_eq!(f.guests.emails(), ["priya@example.com"]);
    // Typing replaces the selected start: the end keeps the length.
    press(&mut app, "tomorrow 3pm");
    let (id, p) = saved(&mut app);
    assert_eq!(id, None);
    assert_eq!(
        p.start,
        (today() + Duration::days(1)).and_hms_opt(15, 0, 0).unwrap()
    );
    assert_eq!(p.end - p.start, Duration::hours(1));
    assert!(p.add_meet);
    assert_eq!(p.location.as_deref(), Some("Room 4"));
    assert_eq!(p.description, "Agenda: onboarding");
    assert_eq!(p.color, Some(Some("11".into())));
    assert_eq!(p.guests, Some(vec!["priya@example.com".to_string()]));
    assert!(p.notify);

    // From the details panel too.
    select(&mut app, "Design review");
    enter(&mut app);
    assert!(ui::key_hints(&app).contains(&("D", "duplicate")));
    press(&mut app, "D");
    assert!(matches!(app.modal, Some(Modal::Form(_))));
    app.handle_key(key(KeyCode::Esc));

    // Nothing selected.
    app.select_day(today() - Duration::days(3));
    press(&mut app, "D");
    assert!(app.modal.is_none());
    assert_eq!(app.status, "Select an event to copy first.");
}

#[test]
fn reminders_read_from_google() {
    let ev = |r: &str| -> Event {
        serde_json::from_str(&format!(
            r#"{{"id":"e","start":{{"dateTime":"2026-02-03T09:00:00Z"}},"end":{{"dateTime":"2026-02-03T10:00:00Z"}}{r}}}"#
        ))
        .unwrap()
    };
    assert_eq!(ev("").reminder(), Some(Reminder::Default));
    assert_eq!(
        ev(r#","reminders":{"useDefault":true}"#).reminder(),
        Some(Reminder::Default)
    );
    assert_eq!(
        ev(r#","reminders":{"useDefault":false}"#).reminder(),
        Some(Reminder::Off)
    );
    assert_eq!(
        ev(r#","reminders":{"useDefault":false,"overrides":[{"method":"popup","minutes":1440}]}"#)
            .reminder()
            .map(|r| r.label()),
        Some("1 day before".into())
    );
    assert_eq!(
        ev(r#","reminders":{"useDefault":false,"overrides":[{"method":"email","minutes":10}]}"#)
            .reminder(),
        None,
        "email only: kept as it is"
    );
}
