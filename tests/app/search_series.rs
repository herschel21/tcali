//! Search, repeating events and guests.

use super::*;

// -- search, repeating events, guests ----------------------------------------------

fn search_state(app: &App) -> &tcali::app::SearchState {
    match &app.modal {
        Some(Modal::Search(s)) => s,
        other => panic!("no search open: {other:?}"),
    }
}

#[test]
fn search_finds_events_and_opens_one() {
    let mut fake = Fake::with_events();
    let old = today() - Duration::days(30);
    let far = today() + Duration::days(100);
    fake.events
        .push(timed("old", "Dentist checkup", old, (8, 0), (8, 30)));
    fake.events
        .push(timed("far", "Dentist cleaning", far, (8, 0), (8, 30)));
    let mut app = started(&mut fake);
    press(&mut app, "/");
    press(&mut app, "dENT"); // j/k/q… are text here
    enter(&mut app);
    let jobs = app.take_jobs();
    assert_eq!(
        jobs,
        [Job::Search {
            cals: vec!["primary".into()],
            query: "dENT".into(),
            from: today() - Duration::days(365),
            to: today() + Duration::days(366),
        }]
    );
    assert_eq!(search_state(&app).note, "Searching…");
    run(&mut app, &mut fake, jobs);
    let s = search_state(&app);
    let found: Vec<&str> = s.results.iter().map(|r| r.summary.as_str()).collect();
    assert_eq!(found, ["Dentist checkup", "Dentist", "Dentist cleaning"]);
    assert_eq!(s.cursor, 1, "starts on the first upcoming one");
    assert_eq!(s.note, "3 events — ↑/↓ choose, Enter opens.");
    let screen = render(&app, 100, 30);
    assert!(screen.contains("── today ──"), "{screen}");
    assert!(
        screen.contains("▌Thu 05 Feb 2026  15:30 – 16:00  Dentist "),
        "{screen}"
    );

    // A result in a month that isn't loaded: its day opens, loads, and the
    // event is selected once it arrives.
    app.handle_key(key(KeyCode::Down));
    enter(&mut app);
    assert!(app.modal.is_none());
    assert_eq!(app.selected_day, far);
    drive(&mut app, &mut fake);
    assert_eq!(app.selected_row().unwrap().summary, "Dentist cleaning");

    // `/` brings the last search back, where it was.
    press(&mut app, "/");
    assert_eq!(search_state(&app).results.len(), 3);
    assert_eq!(search_state(&app).cursor, 2);
    ctrl(&mut app, 'u');
    press(&mut app, "zzz");
    enter(&mut app);
    drive(&mut app, &mut fake);
    assert_eq!(search_state(&app).note, "Nothing found for “zzz”.");
    assert!(search_state(&app).results.is_empty());
    enter(&mut app); // nothing to open: stays
    assert!(matches!(app.modal, Some(Modal::Search(_))));
    app.handle_key(key(KeyCode::Esc));
    assert!(app.modal.is_none());
}

#[test]
fn a_late_answer_to_an_old_search_is_dropped() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    press(&mut app, "/dent");
    enter(&mut app);
    press(&mut app, "x");
    enter(&mut app);
    let jobs = app.take_jobs();
    assert_eq!(jobs.len(), 2);
    let mut jobs = jobs.into_iter();
    run(&mut app, &mut fake, vec![jobs.next().unwrap()]);
    assert_eq!(
        search_state(&app).note,
        "Searching…",
        "dent's answer dropped"
    );
    run(&mut app, &mut fake, jobs.collect());
    assert_eq!(search_state(&app).note, "Nothing found for “dentx”.");
    // A search answered after closing is dropped too.
    enter(&mut app);
    enter(&mut app);
    app.handle_key(key(KeyCode::Esc));
    drive(&mut app, &mut fake);
    assert!(app.modal.is_none());
    assert!(!app.busy());
}

/// A weekly "Weekly sync" series (11:00–11:30) with occurrences two weeks
/// back to one week ahead; you are a guest.
fn add_series(fake: &mut Fake) {
    let first = today() - Duration::days(14);
    let mut master = invite("s", "Weekly sync", "needsAction");
    let one = timed("s", "Weekly sync", first, (11, 0), (11, 30));
    master.start = one.start;
    master.end = one.end;
    master.recurrence = vec!["RRULE:FREQ=WEEKLY".into()];
    fake.events.push(master);
    for (i, weeks) in [-2i64, -1, 0, 1].iter().enumerate() {
        let d = today() + Duration::days(7 * weeks);
        let mut ev = invite(&format!("s_{i}"), "Weekly sync", "needsAction");
        let t = timed("x", "x", d, (11, 0), (11, 30));
        ev.start = t.start;
        ev.end = t.end;
        ev.recurring_event_id = Some("s".into());
        ev.original_start = Some(ev.start.clone());
        fake.events.push(ev);
    }
}

#[test]
fn search_shows_a_repeating_event_once_and_survives_a_failing_calendar() {
    let mut fake = multi_fake();
    add_series(&mut fake);
    fake.fail_search = Some((
        "team@group.calendar.google.com".into(),
        ApiError::Api("HTTP 500: boom".into()),
    ));
    let mut app = started(&mut fake);
    press(&mut app, "/sync");
    enter(&mut app);
    let jobs = app.take_jobs();
    let Job::Search { cals, .. } = &jobs[0] else {
        panic!("{jobs:?}")
    };
    assert_eq!(
        cals,
        &[
            "primary",
            "team@group.calendar.google.com",
            "en.indian#holiday@group.v.calendar.google.com"
        ],
        "shown calendars only"
    );
    run(&mut app, &mut fake, jobs);
    let s = search_state(&app);
    assert_eq!(s.results.len(), 1, "one line for the series");
    assert_eq!(s.results[0].id, "s_2", "its next occurrence: today's");
    assert_eq!(s.note, "1 event — Enter opens it. (Couldn't search Team.)");
    assert!(render(&app, 100, 30).contains("Weekly sync ↻"));

    // Every calendar failing is an error.
    fake.fail_search = Some(("primary".into(), ApiError::Api("HTTP 500: boom".into())));
    fake.others.clear();
    let mut app = started(&mut fake);
    press(&mut app, "/sync");
    enter(&mut app);
    drive(&mut app, &mut fake);
    assert_eq!(search_state(&app).note, "Search failed: HTTP 500: boom");
}

#[test]
fn editing_a_repeating_event_asks_which() {
    let mut fake = Fake::with_events();
    add_series(&mut fake);
    let mut app = started(&mut fake);
    press(&mut app, "j");
    assert_eq!(app.selected_row().unwrap().id, "s_2");
    assert!(render(&app, 100, 30).contains("Weekly sync ↻"));

    // This event: the occurrence, its repeat fixed.
    press(&mut app, "e");
    let screen = render(&app, 100, 30);
    assert!(screen.contains("Edit repeating event"), "{screen}");
    assert!(screen.contains("(•) This event") && screen.contains("( ) All events"));
    enter(&mut app);
    assert_eq!(
        user_jobs(&mut app),
        [Job::LoadForEdit {
            cal: "primary".into(),
            id: "s_2".into(),
            series: None,
        }]
    );
    press(&mut app, "e");
    enter(&mut app);
    drive(&mut app, &mut fake);
    assert_eq!(form(&app).repeat_note, Some("This occurrence only"));
    assert_eq!(app.status, "Editing this event only.");
    app.handle_key(key(KeyCode::Esc));

    // All events: the time moves for the whole series, which keeps its days.
    press(&mut app, "ej");
    enter(&mut app);
    drive(&mut app, &mut fake);
    assert_eq!(form(&app).series, Some(("s".to_string(), today())));
    assert!(render(&app, 100, 30).contains(" Edit all events "));
    set_form(
        &mut app,
        "Weekly sync",
        "2026-02-03 11:30",
        "2026-02-03 12:15",
    );
    ctrl(&mut app, 's');
    let jobs = user_jobs(&mut app);
    run(&mut app, &mut fake, jobs);
    assert_eq!(app.status, "All events updated.");
    drive(&mut app, &mut fake);
    let (id, p) = fake.updated.last().unwrap();
    assert_eq!(id, "s");
    let first = today() - Duration::days(14);
    assert_eq!(p.start, first.and_hms_opt(11, 30, 0).unwrap());
    assert_eq!(p.end, first.and_hms_opt(12, 15, 0).unwrap());
    assert_eq!(p.repeat, None, "the rule is left alone");
    assert_eq!(app.status, "Selected: Weekly sync · 11:00 – 11:30");
    assert_eq!(
        app.selected_row().unwrap().id,
        "s_2",
        "back on the occurrence"
    );

    // Moving the series to another day is refused here.
    press(&mut app, "ej");
    enter(&mut app);
    drive(&mut app, &mut fake);
    set_form(
        &mut app,
        "Weekly sync",
        "2026-02-04 11:30",
        "2026-02-04 12:00",
    );
    ctrl(&mut app, 's');
    assert!(
        form(&app).error.contains("keep their days"),
        "{}",
        form(&app).error
    );
}

#[test]
fn deleting_a_repeating_event_asks_which() {
    let mut fake = Fake::with_events();
    add_series(&mut fake);
    let mut app = started(&mut fake);
    press(&mut app, "jd");
    assert!(render(&app, 100, 30).contains("Only this one goes."));
    enter(&mut app);
    assert_eq!(
        user_jobs(&mut app),
        [Job::Delete {
            cal: "primary".into(),
            id: "s_2".into(),
            scope: tcali::app::Scope::This,
        }]
    );
    press(&mut app, "djj");
    assert!(render(&app, 100, 30).contains("Every occurrence goes."));
    enter(&mut app);
    assert_eq!(
        user_jobs(&mut app),
        [Job::Delete {
            cal: "primary".into(),
            id: "s".into(),
            scope: tcali::app::Scope::All,
        }]
    );
    press(&mut app, "dn"); // n cancels
    assert!(app.modal.is_none() && user_jobs(&mut app).is_empty());

    // This and following: the series ends before today's occurrence.
    press(&mut app, "dj");
    enter(&mut app);
    drive(&mut app, &mut fake);
    let from = local_rfc(today(), 11, 0);
    assert!(
        fake.log.contains(&format!("end s from {from}")),
        "{:?}",
        fake.log
    );
    assert_eq!(app.status, "This and following events deleted.");
    assert_eq!(summaries(&app), ["Standup"]);
    app.select_day(today() - Duration::days(7));
    drive(&mut app, &mut fake);
    assert_eq!(summaries(&app), ["Weekly sync"], "earlier ones stay");
}

#[test]
fn answering_a_repeating_invitation() {
    let mut fake = Fake::with_events();
    add_series(&mut fake);
    let mut app = started(&mut fake);
    press(&mut app, "j");
    enter(&mut app);
    assert!(render(&app, 100, 30).contains("↻ part of a repeating series"));
    press(&mut app, "a");
    assert!(render(&app, 100, 30).contains("Answer repeating event"));
    press(&mut app, "j");
    enter(&mut app);
    assert_eq!(
        user_jobs(&mut app),
        [Job::Respond {
            cal: "primary".into(),
            id: "s".into(),
            status: "accepted".into(),
            note: None,
        }]
    );
    enter(&mut app); // details again
    press(&mut app, "x");
    enter(&mut app); // no note
    enter(&mut app); // this occurrence
    drive(&mut app, &mut fake);
    assert_eq!(fake.responses, [("s_2".into(), "declined".into())]);
    assert_eq!(
        app.status,
        "Declined: Weekly sync — J and reminders will skip it."
    );
    enter(&mut app);
    press(&mut app, "x"); // already declined, but others may not be: asks
    assert!(matches!(app.modal, Some(Modal::DeclineNote(_))));
    enter(&mut app);
    assert!(matches!(app.modal, Some(Modal::Scope(_))));
}

#[test]
fn new_event_that_repeats_with_guests() {
    let mut app = loaded_app();
    press(&mut app, "nSync");
    for _ in 0..5 {
        app.handle_key(key(KeyCode::Tab));
    }
    assert_eq!(form(&app).focus, FormField::Repeat);
    assert!(render(&app, 100, 30).contains("‹ Does not repeat ›"));
    for _ in 0..3 {
        app.handle_key(key(KeyCode::Right));
    }
    assert!(render(&app, 100, 30).contains("‹ Weekly on Tuesday ›"));
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(form(&app).focus, FormField::Kind);
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(form(&app).focus, FormField::Guests);
    assert!(!render(&app, 100, 30).contains("Email guests"));
    press(&mut app, "sam@example.com, bob");
    assert!(render(&app, 100, 30).contains("[x] Email guests"));
    ctrl(&mut app, 's');
    assert_eq!(form(&app).error, "Guests: \"bob\" isn't an email address.");
    for _ in 0..3 {
        app.handle_key(key(KeyCode::Backspace));
    }
    press(&mut app, "ana@example.org");
    ctrl(&mut app, 's');
    let jobs = user_jobs(&mut app);
    let [Job::Save { id: None, payload }] = &jobs[..] else {
        panic!("{jobs:?}")
    };
    assert_eq!(
        payload.guests,
        Some(vec!["sam@example.com".into(), "ana@example.org".into()])
    );
    assert!(payload.notify);
    assert_eq!(payload.repeat.as_deref(), Some("RRULE:FREQ=WEEKLY"));
}

#[test]
fn editing_guests_keeps_quiet_unless_they_change() {
    let mut fake = Fake::with_events();
    let mut ev = timed("g", "Review", today(), (16, 0), (17, 0));
    ev.attendees = vec![
        Attendee {
            email: "me@example.com".into(),
            is_self: true,
            organizer: true,
            response_status: "accepted".into(),
            ..Default::default()
        },
        Attendee {
            email: "sam@example.com".into(),
            response_status: "accepted".into(),
            ..Default::default()
        },
    ];
    fake.events.push(ev);
    let mut app = started(&mut fake);
    press(&mut app, "je");
    drive(&mut app, &mut fake);
    assert_eq!(form(&app).guests.emails(), ["sam@example.com"]);
    assert!(!form(&app).notify);
    assert!(render(&app, 100, 30).contains("[ ] Email guests"));
    ctrl(&mut app, 's');
    drive(&mut app, &mut fake);
    let p = &fake.updated.last().unwrap().1;
    assert_eq!((p.guests.clone(), p.notify), (None, false), "a quiet edit");

    press(&mut app, "e");
    drive(&mut app, &mut fake);
    while form(&app).focus != FormField::Guests {
        app.handle_key(key(KeyCode::Tab));
    }
    press(&mut app, ", ana@example.com");
    assert!(form(&app).notify, "a changed guest list emails by default");
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(form(&app).focus, FormField::Notify);
    press(&mut app, " ");
    assert!(!form(&app).notify, "…unless you say not to");
    app.handle_key(key(KeyCode::BackTab));
    press(&mut app, " ");
    assert!(!form(&app).notify, "and that choice sticks");
    app.handle_key(key(KeyCode::Tab));
    press(&mut app, " ");
    ctrl(&mut app, 's');
    let jobs = user_jobs(&mut app);
    run(&mut app, &mut fake, jobs);
    assert_eq!(app.status, "Event updated. Guests emailed.");
    drive(&mut app, &mut fake);
    let p = &fake.updated.last().unwrap().1;
    assert_eq!(
        p.guests,
        Some(vec!["sam@example.com".into(), "ana@example.com".into()])
    );
    assert!(p.notify);
}
