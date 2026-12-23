//! Quick add, Meet on create, multi-day events, reminders, declined.

use super::*;

// -- batch 3: quick add, Meet on create, multi-day, reminders, declined ------------

#[test]
fn quick_add_creates_and_opens_the_event() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    press(&mut app, "]]"); // somewhere else
    press(&mut app, "a");
    assert!(matches!(app.modal, Some(Modal::QuickAdd(_))));
    assert!(render(&app, 100, 30).contains("Quick add"));
    app.handle_key(key(KeyCode::Enter)); // empty: nothing happens
    assert!(matches!(app.modal, Some(Modal::QuickAdd(_))));
    press(&mut app, "Coffee qd at 15:00"); // shortcuts are just text here
    assert!(!app.quit && matches!(app.modal, Some(Modal::QuickAdd(_))));
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.status, "Adding event…");
    drive(&mut app, &mut fake);
    assert!(fake.log.contains(&"quick Coffee qd at 15:00".to_string()));
    assert_eq!(app.selected_day, today(), "jumped to the new event's day");
    assert_eq!(app.status, "Selected: Coffee qd · 15:00 – 16:00");

    press(&mut app, "a");
    press(&mut app, "nonsense");
    app.handle_key(key(KeyCode::Enter));
    drive(&mut app, &mut fake);
    assert_eq!(app.status, "Quick add failed: HTTP 400: Bad Request");
    press(&mut app, "a");
    app.handle_key(key(KeyCode::Esc));
    assert!(app.modal.is_none() && user_jobs(&mut app).is_empty());
}

#[test]
fn new_event_with_google_meet() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    press(&mut app, "nStandup 2");
    for _ in 0..4 {
        app.handle_key(key(KeyCode::Tab)); // start, end, all-day, Meet
    }
    assert_eq!(form(&app).focus, FormField::Meet);
    app.handle_key(key(KeyCode::Char(' ')));
    assert!(form(&app).meet);
    press(&mut app, "m");
    assert!(!form(&app).meet, "m toggles too");
    press(&mut app, "m");
    assert!(render(&app, 100, 30).contains("[x] Google Meet"));
    ctrl(&mut app, 's');
    drive(&mut app, &mut fake);
    assert!(fake.log.contains(&"create Standup 2 +meet".to_string()));
    // A plain new event does not ask for Meet.
    press(&mut app, "nPlain");
    ctrl(&mut app, 's');
    drive(&mut app, &mut fake);
    assert!(fake.log.contains(&"create Plain".to_string()));
}

#[test]
fn editing_an_event_with_a_call_keeps_it() {
    let mut fake = Fake::with_events();
    fake.events[0].hangout_link = Some("https://meet.google.com/aaa-bbbb-ccc".into());
    let mut app = started(&mut fake);
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    assert_eq!(form(&app).has_call.as_deref(), Some("Meet"));
    assert!(render(&app, 100, 30).contains("▶ Meet (kept)"));
    for _ in 0..4 {
        app.handle_key(key(KeyCode::Tab)); // start, end, all-day, skips Meet
    }
    assert_eq!(form(&app).focus, FormField::Repeat);
    ctrl(&mut app, 's');
    drive(&mut app, &mut fake);
    assert!(!fake.updated[0].1.add_meet, "no second Meet requested");
}

#[test]
fn multi_day_events_show_on_every_day() {
    let mut trip = all_day("t", "Offsite", day(2026, 2, 5));
    trip.end.date = Some("2026-02-08".into()); // Feb 5–7 (end exclusive)
    let overnight = Event {
        end: EventTime {
            date_time: Some(local_rfc(day(2026, 2, 4), 2, 0)),
            ..Default::default()
        },
        ..timed("o", "Deploy", today(), (22, 0), (23, 0))
    };
    let conf = Event {
        end: EventTime {
            date_time: Some(local_rfc(day(2026, 2, 12), 13, 0)),
            ..Default::default()
        },
        ..timed("c", "Conference", day(2026, 2, 10), (9, 0), (10, 0))
    };
    let to_midnight = Event {
        end: EventTime {
            date_time: Some(local_rfc(day(2026, 2, 21), 0, 0)),
            ..Default::default()
        },
        ..timed("m", "Late shift", day(2026, 2, 20), (20, 0), (21, 0))
    };
    let mut app = new_app();
    app.populate(&[trip, overnight, conf, to_midnight]);
    let rows = |app: &App| -> Vec<String> {
        ui::event_list_lines(app)
            .0
            .iter()
            .filter_map(|l| match l {
                ListLine::Row { time, summary, .. } => Some(format!("{time} {summary}")),
                ListLine::Section(s) => Some(s.to_string()),
                _ => None,
            })
            .collect()
    };
    assert_eq!(rows(&app), ["TIMED", "22:00 → Deploy"]);
    app.select_day(day(2026, 2, 4));
    assert_eq!(rows(&app), ["TIMED", "→ 02:00 Deploy"]);
    app.select_day(day(2026, 2, 6));
    assert_eq!(rows(&app), ["ALL-DAY", "ALL DAY Offsite (day 2/3)"]);
    app.select_day(day(2026, 2, 11));
    assert_eq!(rows(&app), ["ALL-DAY", "ALL DAY Conference (day 2/3)"]);
    app.select_day(day(2026, 2, 12));
    assert_eq!(rows(&app), ["TIMED", "→ 13:00 Conference (day 3/3)"]);
    app.select_day(day(2026, 2, 21));
    assert_eq!(
        rows(&app),
        [] as [&str; 0],
        "ending at midnight is not the next day"
    );
    for d in [5, 6, 7, 10, 11, 12] {
        assert!(cell(&app, day(2026, 2, d)).has_event, "Feb {d} has a dot");
    }
    assert!(!cell(&app, day(2026, 2, 8)).has_event);
}

#[test]
fn reminders_fire_once_before_timed_events() {
    use tcali::app::Effect;
    let mut app = new_app();
    let mut events = day_with_calls();
    let mut declined = timed("x", "Skipped sync", today(), (10, 0), (10, 30));
    declined.attendees = vec![tcali::model::Attendee {
        email: "me@example.com".into(),
        response_status: "declined".into(),
        is_self: true,
        ..Default::default()
    }];
    events.push(declined);
    events.push(all_day("h", "Holiday", today()));
    app.populate(&events);
    app.tick(at(9, 50));
    assert!(
        app.take_effects().is_empty(),
        "10:00 is more than 5 min away"
    );
    app.tick(at(9, 56));
    let fx = app.take_effects();
    assert_eq!(
        fx.len(),
        1,
        "one reminder (the declined sync is skipped): {fx:?}"
    );
    let Effect::Notify { title, body } = &fx[0] else {
        panic!("{fx:?}")
    };
    assert_eq!(title, "Review");
    assert_eq!(
        body,
        "10:00 – 11:00 (in 4 min)\n▶ Meet — press J in TCALI to join"
    );
    assert_eq!(app.status, "Starting in 4 min: Review — J to join");
    app.tick(at(9, 57));
    app.populate(&events); // a refresh must not repeat it
    app.tick(at(9, 58));
    assert!(app.take_effects().is_empty());
    app.tick(at(10, 56)); // the Zoom call: location is the link, not repeated
    let fx = app.take_effects();
    assert_eq!(
        fx,
        [Effect::Notify {
            title: "Client".into(),
            body: "11:00 – 12:00 (in 4 min)\n▶ Zoom — press J in TCALI to join".into()
        }]
    );
    let mut quiet = new_app();
    quiet.remind_mins = 0;
    quiet.populate(&events);
    quiet.tick(at(9, 56));
    assert!(quiet.take_effects().is_empty(), "0 turns reminders off");

    // A lead time past a day (however it was set) is a day, not a crash.
    let reminders = |mins: i64| {
        let mut app = new_app();
        app.remind_mins = mins;
        app.populate(&events);
        app.tick(at(8, 0));
        app.take_effects()
    };
    let a_day = reminders(24 * 60);
    assert!(!a_day.is_empty());
    assert_eq!(reminders(i64::MAX), a_day);
}

#[test]
fn declined_events_are_dimmed_and_skipped() {
    use tcali::model::Attendee;
    let mut ev = timed("x", "Vendor pitch", today(), (10, 0), (11, 0));
    ev.hangout_link = Some("https://meet.google.com/ddd-dddd-ddd".into());
    ev.attendees = vec![
        Attendee {
            email: "boss@example.com".into(),
            display_name: Some("The Boss".into()),
            response_status: "accepted".into(),
            organizer: true,
            ..Default::default()
        },
        Attendee {
            email: "me@example.com".into(),
            response_status: "declined".into(),
            is_self: true,
            ..Default::default()
        },
        Attendee {
            email: "room-4@resource.calendar.google.com".into(),
            resource: true,
            response_status: "accepted".into(),
            ..Default::default()
        },
    ];
    let mut app = new_app();
    app.remind_mins = 0;
    app.populate(&[ev, timed("l", "Lunch", today(), (12, 0), (13, 0))]);
    app.tick(at(10, 15));
    let (lines, _) = ui::event_list_lines(&app);
    assert!(lines.iter().any(
        |l| matches!(l, ListLine::Row { summary, declined: true, .. } if summary == "Vendor pitch")
    ));
    assert!(render(&app, 100, 30).contains("Vendor pitch declined"));
    assert!(!lines.iter().any(|l| matches!(l, ListLine::Row { declined: true, phase: Phase::Ongoing, summary, .. } if summary.contains('●'))));
    assert_eq!(
        app.ambient(),
        "Next: Lunch at 12:00 (in 1 h 45 min)",
        "declined is not 'Now'"
    );
    press(&mut app, "J");
    assert!(app.take_effects().is_empty(), "J skips declined calls");
    app.handle_key(key(KeyCode::Enter));
    let screen = render(&app, 100, 34);
    for needle in [
        "You       declined",
        "Guests    2 · 1 yes",
        "✓ The Boss  organizer",
        "✗ me@example.com",
    ] {
        assert!(screen.contains(needle), "{needle:?} missing in\n{screen}");
    }
    // Rooms are not guests (2 above): they get their own line.
    let room = screen
        .lines()
        .find(|l| l.contains("room-4"))
        .unwrap_or_else(|| panic!("no room line in\n{screen}"));
    assert!(room.contains("Room "), "{room}");
}
