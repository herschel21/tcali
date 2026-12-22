//! The agenda, free time and small terminals.

use super::*;

// -- agenda, free time, small terminals ----------------------------------------------

#[test]
fn agenda_lists_two_weeks() {
    let mut fake = Fake::with_events();
    let mut trip = all_day("t3", "Conference", today() + Duration::days(7));
    trip.end.date = Some((today() + Duration::days(10)).to_string());
    fake.events.push(trip);
    let mut app = started(&mut fake);
    press(&mut app, "A");
    assert!(app.agenda);
    assert_eq!(
        app.status,
        "Agenda: Tue 03 Feb – Mon 16 Feb. A goes back to one day."
    );
    let (lines, _) = ui::event_list_lines(&app);
    let text: Vec<String> = lines
        .iter()
        .map(|l| match l {
            ListLine::DayTitle(t) | ListLine::DayHeader(t) => format!("# {t}"),
            ListLine::Row { time, summary, .. } => format!("{time} {summary}"),
            ListLine::Now(t) => format!("-- {t}"),
            other => format!("{other:?}"),
        })
        .collect();
    assert_eq!(
        text,
        [
            "# AGENDA · Tue 03 Feb – Mon 16 Feb 2026",
            "# TODAY · Tue, 2026-02-03",
            "-- now 00:00",
            "09:00 – 09:30 Standup",
            "# Thursday, 2026-02-05",
            "ALL DAY Trip [2 > 1]",
            "15:30 – 16:00 Dentist",
            "# Tuesday, 2026-02-10",
            "ALL DAY Conference (day 1/3)",
            "# Wednesday, 2026-02-11",
            "ALL DAY Conference (day 2/3)",
            "# Thursday, 2026-02-12",
            "ALL DAY Conference (day 3/3)",
        ]
    );
    // j/k move across days; the status names the day.
    press(&mut app, "jj");
    assert_eq!(app.status, "Selected: Dentist · Thu 05 Feb 15:30 – 16:00");
    assert_eq!(app.selected_row().unwrap().id, "c");
    // The window moves with the open day.
    press(&mut app, "]");
    assert!(matches!(&ui::event_list_lines(&app).0[0],
        ListLine::DayTitle(t) if t == "AGENDA · Wed 04 Feb – Tue 17 Feb 2026"));
    assert!(ui::key_hints(&app).contains(&("A", "day view")));
    // Back to one day: the selected event's day opens, still selected.
    press(&mut app, "jA");
    assert!(!app.agenda);
    assert_eq!(app.selected_day, d2());
    assert_eq!(app.selected_row().unwrap().summary, "Dentist");
}

#[test]
fn free_time_skips_busy_declined_and_free_events() {
    let mut fake = Fake::with_events(); // Standup today 09:00–09:30, Dentist Thu 15:30
    let mut declined = invite("x", "Vendor pitch", "declined");
    declined.start = timed("x", "x", today(), (13, 0), (14, 0)).start;
    declined.end = timed("x", "x", today(), (13, 0), (14, 0)).end;
    let mut free = timed("f", "Focus (free)", today(), (15, 0), (16, 0));
    free.transparency = Some("transparent".into());
    fake.events.extend([
        timed("l", "Lunch", today(), (12, 0), (13, 0)),
        declined,
        free,
        all_day("h", "Holiday-ish", today()),
    ]);
    let mut app = started(&mut fake);
    app.tick(at(8, 50));
    let slots: Vec<String> = app
        .free_slots(30)
        .iter()
        .take(5)
        .map(|s| {
            format!(
                "{} {}–{}",
                s.start.date().format("%a"),
                s.start.format("%H:%M"),
                s.end.format("%H:%M")
            )
        })
        .collect();
    assert_eq!(
        slots,
        [
            "Tue 09:30–12:00",
            "Tue 13:00–18:00",
            "Wed 09:00–18:00",
            "Thu 09:00–15:30",
            "Thu 16:00–18:00",
        ]
    );
    // Weekends are skipped; a long meeting skips short gaps.
    assert!(
        app.free_slots(30)
            .iter()
            .all(|s| chrono::Datelike::weekday(&s.start).num_days_from_monday() < 5)
    );
    assert_eq!(app.free_slots(180)[0].start, at(13, 0));
    // Later in the day: from the next quarter hour.
    app.tick(at(14, 7));
    assert_eq!(app.free_slots(30)[0].start, at(14, 15));
    // Other working hours.
    app.work_hours = (8, 12);
    app.tick(at(7, 0));
    let first = app.free_slots(30);
    assert_eq!((first[0].start, first[0].end), (at(8, 0), at(9, 0)));
    assert_eq!(tcali::app::parse_work_hours(" 8-17 "), Some((8, 17)));
    for bad in ["17-8", "9-25", "9", "a-b", "9-9"] {
        assert_eq!(tcali::app::parse_work_hours(bad), None, "{bad}");
    }
    // A future day: from its start.
    app.work_hours = tcali::app::WORK_HOURS;
    app.select_day(today() + Duration::days(7));
    assert_eq!(
        app.free_slots(30)[0].start,
        (today() + Duration::days(7)).and_hms_opt(9, 0, 0).unwrap()
    );
}

#[test]
fn free_time_finder_books_a_gap() {
    let mut fake = Fake::with_events();
    fake.events
        .push(timed("l", "Lunch", today(), (12, 0), (13, 0)));
    let mut app = started(&mut fake);
    app.tick(at(8, 50));
    press(&mut app, "f");
    let screen = render(&app, 100, 30);
    assert!(
        screen.contains("Free time") && screen.contains("‹ 30 min ›"),
        "{screen}"
    );
    assert!(
        screen.contains("today       09:30 – 12:00   2 h 30 min"),
        "{screen}"
    );
    assert!(screen.contains("Mon–Fri 09:00–18:00"));
    press(&mut app, "ll"); // 60 min
    assert!(render(&app, 100, 30).contains("‹ 1 h ›"));
    press(&mut app, "j");
    enter(&mut app);
    let f = form(&app);
    assert_eq!(
        (f.start.value.as_str(), f.end.value.as_str()),
        ("2026-02-03 13:00", "2026-02-03 14:00")
    );
    assert_eq!(f.focus, FormField::Title);
    app.handle_key(key(KeyCode::Esc));
    press(&mut app, "f");
    press(&mut app, "q");
    assert!(app.modal.is_none());

    // Without events (sign-in failed), it doesn't pretend you are free.
    let mut fake = Fake::with_events();
    fake.fail_list = Some(ApiError::Api("network down".into()));
    let mut app = started(&mut fake);
    press(&mut app, "f");
    drive(&mut app, &mut fake);
    assert!(render(&app, 100, 30).contains("aren't loaded — press r"));
}

#[test]
fn the_form_scrolls_in_a_short_terminal() {
    let mut app = loaded_app();
    press(&mut app, "n");
    let screen = render(&app, 80, 16);
    assert!(
        screen.contains("Event title:") && screen.contains("Save"),
        "{screen}"
    );
    assert!(
        screen.contains("▼ more") && !screen.contains("▲ more"),
        "{screen}"
    );
    while form(&app).focus != FormField::Description {
        app.handle_key(key(KeyCode::Tab));
    }
    let screen = render(&app, 80, 16);
    assert!(
        screen.contains("Description (optional):") && screen.contains("Save"),
        "{screen}"
    );
    assert!(
        screen.contains("▲ more") && !screen.contains("Event title:"),
        "{screen}"
    );
    // Errors stay in view.
    ctrl(&mut app, 's');
    assert!(render(&app, 80, 16).contains("Title is required."));
    // Full size: no scrolling.
    let screen = render(&app, 80, 30);
    assert!(!screen.contains("more ") && screen.contains("Event title:"));
}
