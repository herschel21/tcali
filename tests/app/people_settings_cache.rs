//! Finding a time with people, settings and the saved copy.

use super::*;

// -- find a time with people, settings, the saved copy --------------------------------

#[test]
fn find_a_time_with_people() {
    let mut fake = Fake::with_events(); // Standup today 09:00–09:30
    fake.events
        .push(timed("l", "Lunch", today(), (12, 0), (13, 0)));
    fake.people = vec![("sam@example.com".into(), vec![(at(13, 0), at(15, 0))])];
    let mut app = started(&mut fake);
    app.tick(at(8, 50));
    press(&mut app, "f");
    assert!(render(&app, 100, 30).contains("Tab: add people to find a time with"));
    app.handle_key(key(KeyCode::Tab));
    press(&mut app, "bob"); // letters type, they don't move the list
    enter(&mut app);
    let st = |app: &App| match &app.modal {
        Some(Modal::Free(st)) => st.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        st(&app).error.as_deref(),
        Some("\"bob\" isn't an email address.")
    );
    app.handle_key(key(KeyCode::Tab));
    ctrl(&mut app, 'u');
    press(&mut app, "sam@example.com, x@other.org");
    enter(&mut app);
    assert!(st(&app).pending);
    assert!(render(&app, 100, 30).contains("Checking their calendars…"));
    let jobs = user_jobs(&mut app);
    assert_eq!(
        jobs,
        [Job::FreeBusy {
            ids: vec!["sam@example.com".into(), "x@other.org".into()],
            from: today(),
            to: today() + Duration::days(14),
        }]
    );
    run(&mut app, &mut fake, jobs);
    let screen = render(&app, 120, 30);
    assert!(screen.contains("you + 1 person"), "{screen}");
    assert!(
        screen.contains("Can't see: x@other.org (not shared with you)."),
        "{screen}"
    );
    assert!(screen.contains("today       09:30 – 12:00"), "{screen}");
    assert!(
        screen.contains("            15:00 – 18:00"),
        "Sam is busy 13–15: {screen}"
    );
    assert!(!screen.contains("13:00 – 18:00"));
    // Enter again with the same people: no second request.
    app.handle_key(key(KeyCode::Tab));
    enter(&mut app);
    assert!(user_jobs(&mut app).is_empty());
    // Booking the gap invites them.
    press(&mut app, "j");
    enter(&mut app);
    let f = form(&app);
    assert_eq!(f.start.value, "2026-02-03 15:00");
    assert_eq!(f.guests.emails(), ["sam@example.com", "x@other.org"]);
    assert!(f.notify, "a new event emails its guests");

    // An answer that arrives after the finder closed is dropped.
    app.handle_key(key(KeyCode::Esc));
    press(&mut app, "f");
    app.handle_key(key(KeyCode::Tab));
    press(&mut app, "sam@example.com");
    enter(&mut app);
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Esc));
    drive(&mut app, &mut fake);
    assert!(app.modal.is_none(), "the late answer is ignored");
}

#[test]
fn settings_change_the_defaults() {
    let mut fake = Fake::with_events();
    let mut app = new_app();
    let (s, problems) = tcali::settings::parse(
        "agenda_days = 7\nstart_in_agenda = true\nmeet_by_default = true\n\
         work_hours = \"8-12\"\nremind_minutes = 0\n",
    );
    assert!(problems.is_empty());
    app.apply_settings(&s);
    app.refresh();
    drive(&mut app, &mut fake);
    assert!(app.agenda);
    assert_eq!(app.work_hours, (8, 12));
    assert_eq!(app.remind_mins, 0);
    assert!(matches!(&ui::event_list_lines(&app).0[0],
        ListLine::DayTitle(t) if t == "AGENDA · Tue 03 Feb – Mon 09 Feb 2026"));
    press(&mut app, "n");
    assert!(form(&app).meet, "Meet on by default");
    app.handle_key(key(KeyCode::Esc));

    // A long agenda loads every month it reaches.
    fake.log.clear();
    // From 25 Oct, 62 days reach 25 Dec: December is loaded too, beyond
    // the open day's neighbours (Sep–Nov).
    app.agenda_days = 62;
    app.select_day(day(2025, 10, 25));
    drive(&mut app, &mut fake);
    assert!(
        fake.log.iter().any(|l| l.ends_with("..2026-01-01")),
        "{:?}",
        fake.log
    );
}

#[test]
fn the_saved_copy_shows_at_once_and_survives_a_failed_refresh() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    let saved = app.take_cache().expect("saved after a good refresh");
    assert!(app.take_cache().is_none(), "once per refresh");
    assert_eq!(saved.events.len(), 3);
    assert_eq!(saved.calendars[0].id, "primary");

    // Next start, offline: the saved copy is on screen before any load.
    let mut app = new_app();
    app.load_cache(saved.clone());
    assert_eq!(summaries(&app), ["Standup"]);
    assert_eq!(
        ui::offline_note(&app).as_deref(),
        Some("saved copy from 00:00 · r refreshes")
    );
    fake.fail_list = Some(ApiError::Api("network down".into()));
    app.refresh();
    assert!(render(&app, 120, 30).contains("saved copy from 00:00 · refreshing…"));
    drive(&mut app, &mut fake);
    assert_eq!(summaries(&app), ["Standup"], "still there");
    assert!(app.cached_at.is_some());
    assert!(app.take_cache().is_none(), "a failed refresh saves nothing");
    assert_eq!(app.status, "Refresh failed: network down");

    // Signed out: the saved copy stays too.
    fake.fail_calendars = Some(ApiError::Auth("token revoked".into()));
    app.refresh();
    drive(&mut app, &mut fake);
    assert_eq!(summaries(&app), ["Standup"]);

    // Back online: fresh events replace it, and it is saved again.
    fake.fail_list = None;
    fake.fail_calendars = None;
    fake.events[0].summary = Some("Standup (moved)".into());
    app.refresh();
    drive(&mut app, &mut fake);
    assert_eq!(summaries(&app), ["Standup (moved)"]);
    assert_eq!(app.cached_at, None);
    assert!(ui::offline_note(&app).is_none());
    assert!(app.take_cache().is_some());
}

#[test]
fn a_notice_stays_until_a_key_is_pressed() {
    let mut fake = Fake::with_events();
    fake.fail_calendars = Some(ApiError::Auth("no token".into()));
    let mut app = new_app();
    app.notice = Some("settings.toml line 3: unknown setting \"colour\"".into());
    app.refresh();
    drive(&mut app, &mut fake);
    assert!(app.status.starts_with("Authentication failed"));
    let screen = render(&app, 120, 30);
    assert!(
        screen.contains("line 3: unknown setting \"colour\""),
        "{screen}"
    );
    press(&mut app, "j");
    assert!(!render(&app, 120, 30).contains("unknown setting"));
}
