//! Several calendars, answering invitations, date entry.

use super::*;

// -- batch 4: calendars, RSVP, date entry ----------------------------------------

#[test]
fn calendars_load_and_show_together() {
    let mut fake = multi_fake();
    let app = started(&mut fake);
    let mut log = fake.log.clone();
    log.sort();
    assert_eq!(
        log,
        [
            "list 2026-01-01..2026-04-01",
            "list en.indian#holiday@group.v.calendar.google.com 2026-01-01..2026-04-01",
            "list team@group.calendar.google.com 2026-01-01..2026-04-01",
        ],
        "hidden calendars are not fetched"
    );
    assert_eq!(app.status, "Calendar refreshed.");
    // The shared standup shows once, from your own calendar.
    assert_eq!(summaries(&app), ["Holiday", "Standup", "Team lunch"]);
    let (lines, _) = ui::event_list_lines(&app);
    let colors: Vec<_> = lines
        .iter()
        .filter_map(|l| match l {
            ListLine::Row { summary, color, .. } => Some((summary.as_str(), *color)),
            _ => None,
        })
        .collect();
    assert_eq!(
        colors,
        [
            ("Holiday", Some((0x33, 0xb6, 0x79))),
            ("Standup", Some((0x4f, 0x7c, 0xff))),
            ("Team lunch", Some((0x33, 0xb6, 0x79))),
        ]
    );
    let screen = render(&app, 100, 30);
    assert!(screen.contains("▌  09:00 – 09:30  Standup"), "{screen}");
}

#[test]
fn event_colour_beats_calendar_colour() {
    let mut app = new_app();
    let mut ev = timed("x", "Tomato", today(), (9, 0), (10, 0));
    ev.color_id = Some("11".into());
    app.populate(&[ev, timed("y", "Plain", today(), (11, 0), (12, 0))]);
    assert_eq!(app.row_color(app.view()[0]), Some((0xd5, 0x00, 0x00)));
    assert_eq!(
        app.row_color(app.view()[1]),
        None,
        "fallback calendar has no colour"
    );
}

#[test]
fn picker_shows_and_hides_calendars() {
    use tcali::app::Effect;
    let mut fake = multi_fake();
    let mut app = started(&mut fake);
    fake.log.clear();
    press(&mut app, "c");
    let screen = render(&app, 100, 30);
    for needle in [
        "Calendars",
        "[x] ● me@example.com  main",
        "[x] ● Holidays  read-only",
        "[ ] ● Sam",
    ] {
        assert!(screen.contains(needle), "{needle:?} missing in\n{screen}");
    }
    // Order: primary, own, writer, then read-only.
    let names: Vec<_> = app
        .calendars()
        .iter()
        .map(|c| c.name().to_string())
        .collect();
    assert_eq!(names, ["me@example.com", "Team", "Sam", "Holidays"]);
    // Show Sam's calendar: fetched now, its event appears.
    press(&mut app, "jj ");
    assert_eq!(app.status, "Sam: shown");
    let fx = app.take_effects();
    assert!(
        matches!(&fx[..], [Effect::SaveCalendarPrefs(p)] if p.get("sam@example.com") == Some(&true)),
        "{fx:?}"
    );
    drive(&mut app, &mut fake);
    assert_eq!(fake.log, ["list sam@example.com 2026-01-01..2026-04-01"]);
    assert!(summaries(&app).contains(&"Sam's 1:1".to_string()));
    // Hide Team: its events go, without a fetch.
    press(&mut app, "k ");
    assert_eq!(app.status, "Team: hidden");
    assert!(!summaries(&app).contains(&"Team lunch".to_string()));
    assert!(app.take_jobs().is_empty());
    app.handle_key(key(KeyCode::Esc));
    assert!(app.modal.is_none());
    // The choices survive a restart (main passes the saved prefs in).
    let mut again = new_app();
    again.cal_prefs = app.cal_prefs.clone();
    again.refresh();
    drive(&mut again, &mut fake);
    let s = summaries(&again);
    assert!(
        s.contains(&"Sam's 1:1".to_string()) && !s.contains(&"Team lunch".to_string()),
        "{s:?}"
    );
}

#[test]
fn read_only_calendars_cannot_be_changed() {
    let mut fake = multi_fake();
    let mut app = started(&mut fake);
    press(&mut app, "k"); // the cursor stayed on Standup while calendars loaded
    assert_eq!(app.selected_row().unwrap().summary, "Holiday");
    press(&mut app, "e");
    assert_eq!(
        app.status,
        "Holidays is read-only — you can't change its events."
    );
    press(&mut app, "d");
    assert!(app.modal.is_none() && user_jobs(&mut app).is_empty());
    app.handle_key(key(KeyCode::Enter));
    assert!(render(&app, 100, 30).contains("Calendar  ● Holidays  read-only"));
}

#[test]
fn colleague_calendars_do_not_remind_or_join() {
    use tcali::app::Effect;
    let mut fake = multi_fake();
    fake.others[2].1[0].hangout_link = Some("https://meet.google.com/sam-call".into());
    let mut app = new_app();
    app.cal_prefs.insert("sam@example.com".into(), true);
    app.refresh();
    drive(&mut app, &mut fake);
    assert!(summaries(&app).contains(&"Sam's 1:1".to_string()), "shown…");
    app.tick(at(9, 57));
    let fx = app.take_effects();
    assert!(
        fx.iter()
            .all(|e| !matches!(e, Effect::Notify { title, .. } if title.contains("Sam"))),
        "…but no reminder for Sam's meetings: {fx:?}"
    );
    app.tick(at(10, 5));
    app.take_effects();
    press(&mut app, "J");
    assert!(app.take_effects().is_empty(), "J ignores Sam's call");
    // Team (yours, owner) does remind.
    app.tick(at(11, 56));
    assert!(
        app.take_effects()
            .iter()
            .any(|e| matches!(e, Effect::Notify { title, .. } if title == "Team lunch"))
    );
}

#[test]
fn new_events_can_go_into_another_calendar() {
    let mut fake = multi_fake();
    let mut app = started(&mut fake);
    app.now = at(8, 40);
    press(&mut app, "nOffsite");
    for _ in 0..5 {
        app.handle_key(key(KeyCode::Tab)); // start, end, all-day, Meet, calendar
    }
    assert_eq!(form(&app).focus, FormField::Calendar);
    assert_eq!(form(&app).calendar_name(), "me@example.com");
    app.handle_key(key(KeyCode::Right));
    assert_eq!(form(&app).calendar_name(), "Team");
    app.handle_key(key(KeyCode::Right));
    assert_eq!(form(&app).calendar_name(), "Sam", "writer access counts");
    app.handle_key(key(KeyCode::Right));
    assert_eq!(
        form(&app).calendar_name(),
        "me@example.com",
        "read-only is never offered"
    );
    app.handle_key(key(KeyCode::Left));
    assert!(render(&app, 100, 30).contains("‹ Sam ›"));
    ctrl(&mut app, 's');
    drive(&mut app, &mut fake);
    assert!(
        fake.others[2]
            .1
            .iter()
            .any(|e| e.summary.as_deref() == Some("Offsite"))
    );
    // Sam's calendar was hidden: it is shown now, with the new event selected.
    assert!(app.cal_prefs.get("sam@example.com") == Some(&true));
    assert_eq!(app.status, "Selected: Offsite · 09:00 – 10:00");
    assert!(summaries(&app).contains(&"Sam's 1:1".to_string()));
}

#[test]
fn editing_keeps_the_events_calendar() {
    let mut fake = multi_fake();
    let mut app = started(&mut fake);
    press(&mut app, "jj"); // Team lunch
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    assert_eq!(form(&app).calendar_name(), "Team");
    assert!(!form(&app).calendar_choosable());
    for _ in 0..5 {
        app.handle_key(key(KeyCode::Tab));
    }
    assert_eq!(
        form(&app).focus,
        FormField::Repeat,
        "calendar line is skipped"
    );
    ctrl(&mut app, 's');
    drive(&mut app, &mut fake);
    assert_eq!(fake.updated[0].1.calendar, "team@group.calendar.google.com");
}

#[test]
fn calendar_list_failure_falls_back_to_the_main_calendar() {
    let mut fake = Fake {
        fail_calendars: Some(ApiError::Api("HTTP 500: Backend Error".into())),
        ..Fake::with_events()
    };
    let app = started(&mut fake);
    assert_eq!(
        app.status,
        "Could not load your calendar list (HTTP 500: Backend Error) — showing your main calendar."
    );
    assert_eq!(summaries(&app), ["Standup"]);
    let mut fake = Fake {
        fail_calendars: Some(ApiError::Auth("token refresh failed: nope".into())),
        ..Fake::with_events()
    };
    let app = started(&mut fake);
    assert!(
        app.status.starts_with("Authentication failed"),
        "{}",
        app.status
    );
    assert!(fake.log.is_empty(), "nothing else is tried");
}

#[test]
fn rsvp_from_the_details_panel() {
    let mut fake = Fake::with_events();
    fake.events.push(invite("i", "Planning", "needsAction"));
    let mut app = started(&mut fake);
    press(&mut app, "j");
    app.handle_key(key(KeyCode::Enter));
    let screen = render(&app, 100, 30);
    assert!(
        screen.contains("not answered yet   a accept · m maybe · x decline (with a note)"),
        "{screen}"
    );
    press(&mut app, "x");
    assert!(render(&app, 100, 30).contains("A note for boss@example.com (optional):"));
    enter(&mut app); // no note
    assert_eq!(app.status, "Sending your answer…");
    drive(&mut app, &mut fake);
    assert_eq!(fake.responses, [("i".to_string(), "declined".to_string())]);
    assert_eq!(
        app.status,
        "Declined: Planning — J and reminders will skip it."
    );
    assert!(
        render(&app, 100, 30).contains("You       declined"),
        "panel updated in place"
    );
    assert!(
        app.view().iter().any(|r| r.id == "i" && r.declined),
        "list updated"
    );
    // Declining again only changes the note; Esc keeps the answer as it is.
    press(&mut app, "x");
    app.handle_key(key(KeyCode::Esc));
    assert_eq!(app.status, "Not declined.");
    assert!(user_jobs(&mut app).is_empty());
    press(&mut app, "m");
    drive(&mut app, &mut fake);
    assert_eq!(app.status, "Maybe: Planning");
    press(&mut app, "a");
    drive(&mut app, &mut fake);
    assert_eq!(app.status, "Accepted: Planning");
}

#[test]
fn rsvp_guards() {
    let mut fake = Fake::with_events();
    let mut own = invite("o", "My meeting", "accepted");
    own.attendees[0].organizer = false;
    own.attendees[1].organizer = true;
    fake.events.push(own);
    let mut app = started(&mut fake);
    app.handle_key(key(KeyCode::Enter)); // Standup: no guests
    press(&mut app, "a");
    assert_eq!(
        app.status,
        "Not an invitation — there is nothing to answer."
    );
    app.handle_key(key(KeyCode::Esc));
    press(&mut app, "j");
    app.handle_key(key(KeyCode::Enter));
    press(&mut app, "x");
    assert_eq!(
        app.status,
        "You organize this event — there is nothing to answer."
    );
    assert!(user_jobs(&mut app).is_empty());
    assert!(!render(&app, 100, 30).contains("a accept"));
    // A colleague's copy: answering it would answer for them.
    let mut fake = multi_fake();
    fake.others[2].1[0] = Event {
        id: "s1".into(),
        ..invite("s1", "Sam's invite", "needsAction")
    };
    let mut app = new_app();
    app.cal_prefs.insert("sam@example.com".into(), true);
    app.refresh();
    drive(&mut app, &mut fake);
    let i = app.view().iter().position(|r| r.id == "s1").unwrap();
    for _ in 0..i {
        press(&mut app, "j");
    }
    app.handle_key(key(KeyCode::Enter));
    press(&mut app, "a");
    assert_eq!(
        app.status,
        "Answer invitations from your own calendar's copy of the event."
    );
    assert!(user_jobs(&mut app).is_empty());
}

#[test]
fn form_reads_natural_times_and_keeps_the_length() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    press(&mut app, "nReview");
    let tab_to = |app: &mut App, f: FormField| {
        while form(app).focus != f {
            app.handle_key(key(KeyCode::Tab));
        }
    };
    tab_to(&mut app, FormField::Start);
    ctrl(&mut app, 'u');
    press(&mut app, "tomorrow 2pm");
    assert_eq!(
        form(&app).start_preview().as_deref(),
        Some("Wed 04 Feb 2026, 14:00")
    );
    // The end moved with the start: still one hour.
    assert_eq!(form(&app).end.value, "2026-02-04 15:00");
    assert_eq!(
        form(&app).end_preview().as_deref(),
        Some("Wed 04 Feb 2026, 15:00 · 1 h")
    );
    let screen = render(&app, 100, 30);
    assert!(screen.contains("→ Wed 04 Feb 2026, 14:00"), "{screen}");
    // ] nudges by 15 minutes, and the end follows.
    press(&mut app, "]]");
    assert_eq!(form(&app).start.value, "2026-02-04 14:30");
    assert_eq!(form(&app).end.value, "2026-02-04 15:30");
    tab_to(&mut app, FormField::End);
    ctrl(&mut app, 'u');
    press(&mut app, "+45m");
    assert_eq!(
        form(&app).end_preview().as_deref(),
        Some("Wed 04 Feb 2026, 15:15 · 45 min")
    );
    press(&mut app, "[");
    assert_eq!(
        form(&app).end.value,
        "2026-02-04 15:00",
        "a nudged length becomes a time"
    );
    ctrl(&mut app, 'u');
    press(&mut app, "soon");
    assert!(render(&app, 100, 30).contains("? not understood"));
    ctrl(&mut app, 's');
    assert_eq!(
        form(&app).error,
        "End: can't read \"soon\" — try 15:00 or +1h."
    );
    ctrl(&mut app, 'u');
    press(&mut app, "4pm");
    ctrl(&mut app, 's');
    drive(&mut app, &mut fake);
    let ev = fake
        .events
        .iter()
        .find(|e| e.summary.as_deref() == Some("Review"))
        .unwrap();
    assert_eq!(tcali::model::event_time_display(ev), "14:30 – 16:00");
    assert_eq!(app.selected_day, day(2026, 2, 4));
}

#[test]
fn all_day_form_takes_days() {
    let mut app = loaded_app();
    press(&mut app, "nTrip");
    for _ in 0..3 {
        app.handle_key(key(KeyCode::Tab)); // start, end, all-day
    }
    app.handle_key(key(KeyCode::Char(' '))); // all-day on
    let Some(Modal::Form(f)) = &mut app.modal else {
        panic!()
    };
    f.start = tcali::app::TextInput::new("fri");
    f.end = tcali::app::TextInput::new("+3d");
    let p = form(&app).validate().unwrap();
    assert!(p.all_day);
    assert_eq!(
        (p.start.date(), p.end.date()),
        (day(2026, 2, 6), day(2026, 2, 8))
    );
    assert_eq!(
        form(&app).end_preview().as_deref(),
        Some("Sun 08 Feb 2026 · 3 days")
    );
}
