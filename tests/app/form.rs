//! The event form, delete, the job queue and layout.

use super::*;

// -- event form ----------------------------------------------------------------------

#[test]
fn new_event_form_validation() {
    let mut app = loaded_app();
    app.now = at(8, 40);
    press(&mut app, "n");
    assert_eq!(
        form(&app).start.value,
        "2026-02-03 09:00",
        "prefilled on the open day, from the next half hour"
    );
    assert_eq!(form(&app).end.value, "2026-02-03 10:00");
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(form(&app).error, "Title is required.");
    set_form(&mut app, "X", "2026-03-01 11:00", "2026-03-01 10:00");
    ctrl(&mut app, 's');
    assert_eq!(form(&app).error, "End must be after start.");
    set_form(&mut app, "X", "nope", "2026-03-01 10:00");
    ctrl(&mut app, 's');
    assert_eq!(
        form(&app).error,
        "Start: can't read \"nope\" — try 14:30, 2pm or tomorrow 9am."
    );
    assert!(render(&app, 100, 30).contains("Start: can't read"));
    app.handle_key(key(KeyCode::Esc));
    assert!(app.modal.is_none());
    assert!(app.take_jobs().is_empty(), "cancel sends nothing");
}

#[test]
fn form_typing_is_never_hijacked_by_shortcuts() {
    let mut app = loaded_app();
    press(&mut app, "n");
    press(&mut app, "a day to quit");
    assert_eq!(form(&app).title.value, "a day to quit");
    assert!(
        !form(&app).all_day,
        "'a' typed into a field does not toggle all-day"
    );
    assert!(!app.quit, "'q' typed into a field does not quit");
    // Off the text fields, app-wide keys still do nothing inside the modal.
    for _ in 0..3 {
        app.handle_key(key(KeyCode::Tab)); // start, end, all-day switch
    }
    assert_eq!(form(&app).focus, FormField::AllDay);
    press(&mut app, "a");
    assert!(form(&app).all_day);
    app.handle_key(key(KeyCode::Char(' ')));
    assert!(!form(&app).all_day);
    press(&mut app, "qdr");
    assert!(!app.quit);
    assert!(matches!(app.modal, Some(Modal::Form(_))));
    assert!(app.take_jobs().is_empty());
}

#[test]
fn text_input_editing() {
    let mut app = loaded_app();
    press(&mut app, "n");
    press(&mut app, "Tem");
    app.handle_key(key(KeyCode::Left));
    press(&mut app, "a");
    app.handle_key(key(KeyCode::End));
    press(&mut app, "x");
    app.handle_key(key(KeyCode::Backspace));
    press(&mut app, "s ✓");
    assert_eq!(form(&app).title.value, "Teams ✓");
    ctrl(&mut app, 'u');
    assert_eq!(form(&app).title.value, "");
}

#[test]
fn create_event_end_to_end() {
    let mut app = loaded_app();
    let mut fake = Fake::with_events();
    press(&mut app, "]n"); // tomorrow, new event
    press(&mut app, "Lunch");
    ctrl(&mut app, 's');
    assert_eq!(app.status, "Creating event…");
    drive(&mut app, &mut fake);
    assert_eq!(fake.log, ["create Lunch", "list 2026-01-01..2026-04-01"]);
    assert_eq!(app.selected_day, today() + Duration::days(1));
    assert_eq!(app.status, "Selected: Lunch · 09:00 – 10:00");
}

#[test]
fn create_all_day_same_day_is_valid() {
    let mut app = loaded_app();
    let mut fake = Fake::with_events();
    press(&mut app, "n");
    set_form(&mut app, "Holiday", "2026-02-10", "2026-02-10");
    for _ in 0..3 {
        app.handle_key(key(KeyCode::Tab)); // start, end, all-day
    }
    app.handle_key(key(KeyCode::Char(' ')));
    app.handle_key(key(KeyCode::Enter)); // Enter on the switch toggles…
    app.handle_key(key(KeyCode::Enter)); // …and again (back on)
    assert!(form(&app).all_day);
    ctrl(&mut app, 's');
    drive(&mut app, &mut fake);
    assert_eq!(app.selected_day, day(2026, 2, 10));
    assert_eq!(app.status, "Selected: Holiday · ALL DAY");
}

#[test]
fn edit_prefills_and_updates_by_id() {
    let mut app = loaded_app();
    let mut fake = Fake::with_events();
    fake.events[2].description = Some("old notes".into());
    app.select_day(d2());
    press(&mut app, "je");
    drive(&mut app, &mut fake);
    let f = form(&app);
    assert_eq!(f.editing.as_deref(), Some("c"));
    assert_eq!(
        (
            f.title.value.as_str(),
            f.start.value.as_str(),
            f.end.value.as_str(),
            f.description.value.as_str()
        ),
        (
            "Dentist",
            "2026-02-05 15:30",
            "2026-02-05 16:00",
            "old notes"
        )
    );
    // Clear the description and rename.
    if let Some(Modal::Form(f)) = &mut app.modal {
        f.description = Default::default();
        f.title = tcali::app::TextInput::new("Dentist (moved)");
    }
    ctrl(&mut app, 's');
    assert_eq!(app.status, "Updating event…");
    drive(&mut app, &mut fake);
    let (id, p) = &fake.updated[0];
    assert_eq!(id, "c");
    assert_eq!(p.description, "", "clearing the description is sent");
    assert_eq!(app.status, "Selected: Dentist (moved) · 15:30 – 16:00");
}

#[test]
fn edit_all_day_shows_inclusive_end() {
    let mut app = loaded_app();
    let mut fake = Fake::with_events();
    app.select_day(d2());
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    let f = form(&app);
    assert!(f.all_day);
    assert_eq!(
        (f.start.value.as_str(), f.end.value.as_str()),
        ("2026-02-05", "2026-02-05")
    );
}

#[test]
fn edit_and_delete_need_a_selection() {
    let mut app = loaded_app();
    app.select_day(today() - Duration::days(30));
    press(&mut app, "d");
    assert!(app.status.starts_with("No events on this day"));
    press(&mut app, "e");
    assert!(app.status.starts_with("No events on this day"));
    assert!(app.modal.is_none() && user_jobs(&mut app).is_empty());
}

#[test]
fn loaded_event_does_not_replace_an_open_dialog() {
    let mut app = loaded_app();
    let mut fake = Fake::with_events();
    press(&mut app, "e"); // load queued…
    let jobs = app.take_jobs();
    press(&mut app, "n"); // …user opens a new-event form meanwhile
    for j in jobs {
        let r = execute(&mut fake, j);
        app.apply(r);
    }
    assert_eq!(form(&app).editing, None);
    assert!(app.status.contains("press e again"));
}

// -- delete --------------------------------------------------------------------------------

#[test]
fn delete_confirm_modal() {
    let mut app = loaded_app();
    let mut fake = Fake::with_events();
    app.select_day(d2());
    press(&mut app, "d");
    let Some(Modal::ConfirmDelete(c)) = &app.modal else {
        panic!("no confirm modal")
    };
    assert_eq!(c.summary, "Trip [2 > 1]");
    assert!(c.when.contains("ALL DAY"));
    let screen = render(&app, 100, 30);
    assert!(screen.contains("Delete event: Trip [2 > 1]"));
    assert!(screen.contains("This cannot be undone."));
    press(&mut app, "n");
    assert!(app.modal.is_none());
    press(&mut app, "d");
    app.handle_key(key(KeyCode::Enter)); // Cancel has focus by default
    assert!(app.modal.is_none() && app.take_jobs().is_empty());

    press(&mut app, "dy");
    drive(&mut app, &mut fake);
    assert_eq!(fake.log, ["delete b", "list 2026-01-01..2026-04-01"]);
    assert_eq!(app.status, "Event deleted.");
    assert_eq!(summaries(&app), ["Dentist"]);
}

// -- queue: operations are never dropped ----------------------------------------------

#[test]
fn save_not_dropped_while_list_in_flight() {
    let mut app = new_app();
    let mut fake = Fake::with_events();
    app.refresh(); // startup load still in flight
    press(&mut app, "nQ");
    ctrl(&mut app, 's');
    assert_eq!(
        app.status,
        "Queued — waiting for the current operation to finish…"
    );
    assert!(app.busy());
    drive(&mut app, &mut fake);
    assert_eq!(
        fake.log,
        // The calendar list loads first, so the save goes before any
        // month; the reload after it fetches the months once.
        ["create Q", "list 2026-01-01..2026-04-01"],
        "both ran, in order"
    );
    assert!(!app.busy());
}

#[test]
fn refresh_failure_after_save_is_reported() {
    let mut app = loaded_app();
    let mut fake = Fake {
        fail_list_after_save: true,
        ..Fake::with_events()
    };
    press(&mut app, "nX");
    ctrl(&mut app, 's');
    drive(&mut app, &mut fake);
    assert_eq!(app.status, "Refresh failed: network down");
    assert!(app.status_error);
}

#[test]
fn execute_runs_jobs() {
    let mut fake = Fake::with_events();
    let r = execute(
        &mut fake,
        Job::LoadForEdit {
            cal: "primary".into(),
            id: "zzz".into(),
            series: None,
        },
    );
    assert!(matches!(
        r,
        JobResult::Loaded {
            result: Err(ApiError::Api(_)),
            ..
        }
    ));
}

// -- layout -------------------------------------------------------------------------------------

#[test]
fn renders_at_common_and_tiny_sizes() {
    let mut app = loaded_app();
    app.select_day(d2());
    for (w, h) in [(80, 24), (100, 30), (120, 40)] {
        let screen = render(&app, w, h);
        assert!(screen.contains("TCALI"));
        assert!(screen.contains("Dentist"));
        assert!(screen.contains("February 2026"));
    }
    press(&mut app, "n");
    let _ = render(&app, 30, 8); // must not panic
    let _ = render(&app, 1, 1);
}

#[test]
fn long_titles_are_ellipsized() {
    let mut app = new_app();
    app.populate(&[timed(
        "x",
        &"Very long title ".repeat(10),
        today(),
        (9, 0),
        (10, 0),
    )]);
    let screen = render(&app, 80, 24);
    assert!(screen.contains('…'));
}

#[test]
fn new_event_starts_at_the_next_half_hour_today() {
    let mut app = loaded_app();
    let open = |app: &mut App| {
        press(app, "n");
        let f = form(app);
        let times = (f.start.value.clone(), f.end.value.clone());
        app.handle_key(key(KeyCode::Esc));
        times
    };
    let t = |s: &str, e: &str| (s.to_string(), e.to_string());
    app.now = at(15, 20);
    assert_eq!(open(&mut app), t("2026-02-03 15:30", "2026-02-03 16:30"));
    app.now = at(15, 30);
    assert_eq!(open(&mut app), t("2026-02-03 15:30", "2026-02-03 16:30"));
    app.now = at(15, 31);
    assert_eq!(open(&mut app), t("2026-02-03 16:00", "2026-02-03 17:00"));
    app.now = at(23, 40);
    assert_eq!(
        open(&mut app),
        t("2026-02-04 00:00", "2026-02-04 01:00"),
        "late at night: the next half hour is tomorrow"
    );
    // Any other day, past or future: the start of working hours.
    app.now = at(15, 20);
    app.select_day(day(2026, 2, 6));
    assert_eq!(open(&mut app), t("2026-02-06 09:00", "2026-02-06 10:00"));
    app.select_day(day(2026, 2, 2));
    assert_eq!(open(&mut app), t("2026-02-02 09:00", "2026-02-02 10:00"));
    app.work_hours = (8, 17);
    app.select_day(day(2026, 2, 6));
    assert_eq!(open(&mut app), t("2026-02-06 08:00", "2026-02-06 09:00"));
}

#[test]
fn tabbing_into_a_time_selects_it_so_typing_replaces_it() {
    let mut app = loaded_app();
    app.now = at(10, 5);
    press(&mut app, "nLunch");
    let screen = render(&app, 100, 30);
    assert!(!screen.contains("type 3pm"), "no hint while on the title");
    assert!(
        screen.find("Start:").unwrap() < screen.find("All-day").unwrap(),
        "the times come right after the title"
    );

    app.handle_key(key(KeyCode::Tab));
    assert_eq!(form(&app).focus, FormField::Start);
    assert!(form(&app).start.selected);
    assert!(render(&app, 100, 30).contains("type 3pm, 14:30, tomorrow 10am"));
    press(&mut app, "1pm");
    let f = form(&app);
    assert_eq!(f.start.value, "1pm", "replaced, not appended");
    assert_eq!(f.start_preview().as_deref(), Some("Tue 03 Feb 2026, 13:00"));
    assert_eq!(f.end.value, "2026-02-03 14:00", "the end keeps the hour");

    app.handle_key(key(KeyCode::Tab));
    assert_eq!(form(&app).focus, FormField::End);
    assert!(!form(&app).start.selected);
    assert!(render(&app, 100, 30).contains("type 16:00, +30m, +1h"));
    press(&mut app, "+45m");
    let p = form(&app).validate().unwrap();
    assert_eq!((p.start, p.end), (at(13, 0), at(13, 45)));

    // Back on the start: `[` moves it and keeps it selected; Backspace
    // clears a selected value; an arrow key keeps it and edits in place.
    app.handle_key(key(KeyCode::BackTab));
    assert!(form(&app).start.selected);
    press(&mut app, "]");
    assert_eq!(form(&app).start.value, "2026-02-03 13:15");
    assert!(form(&app).start.selected);
    app.handle_key(key(KeyCode::Left));
    assert!(!form(&app).start.selected);
    press(&mut app, "0");
    assert_eq!(form(&app).start.value, "2026-02-03 13:105");
    app.handle_key(key(KeyCode::Tab));
    app.handle_key(key(KeyCode::BackTab));
    app.handle_key(key(KeyCode::Backspace));
    assert_eq!(form(&app).start.value, "");
    assert!(
        render(&app, 100, 30).contains("3pm, 14:30, tomorrow 10am"),
        "placeholder"
    );

    // Editing an event selects its time the same way.
    app.handle_key(key(KeyCode::Esc));
    press(&mut app, "e");
    let mut fake = Fake::with_events();
    drive(&mut app, &mut fake);
    app.handle_key(key(KeyCode::Tab));
    assert!(form(&app).start.selected);
    press(&mut app, "8:30");
    let p = form(&app).validate().unwrap();
    assert_eq!(
        (p.start, p.end),
        (at(8, 30), at(9, 0)),
        "Standup keeps 30 min"
    );
}

#[test]
fn a_selected_time_stays_readable_next_to_its_hint() {
    let mut app = loaded_app();
    app.now = at(10, 5);
    press(&mut app, "n");
    app.handle_key(key(KeyCode::Tab));
    let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
    term.draw(|f| ui::draw(f, &app)).unwrap();
    let buf = term.backend().buffer();
    let (x, y) = (0..30u16)
        .flat_map(|y| (0..100u16).map(move |x| (x, y)))
        .find(|&(x, y)| {
            (0..16u16).all(|i| {
                x + i < 100
                    && buf[(x + i, y)].symbol() == &"2026-02-03 10:30"[i as usize..=i as usize]
            })
        })
        .expect("the start value on screen");
    let row: String = (0..100u16).map(|x| buf[(x, y)].symbol()).collect();
    assert!(
        row.contains("type 3pm"),
        "the hint is on the same row: {row}"
    );
    for i in 0..16 {
        let cell = &buf[(x + i, y)];
        assert_eq!(
            (cell.fg, cell.bg),
            (ui::BG, ui::ACCENT),
            "dark on light, at {i}"
        );
    }
}
