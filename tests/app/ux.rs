//! Range loading, help, fading status, auto-refresh, "now", J.

use super::*;

// -- UX batch: range loading, help, fading status, auto-refresh, now, J ------------

#[test]
fn months_load_on_demand_and_never_twice() {
    let mut fake = Fake::with_events();
    fake.events.push(timed(
        "apr",
        "April thing",
        day(2026, 4, 20),
        (10, 0),
        (11, 0),
    ));
    let mut app = started(&mut fake);
    assert_eq!(fake.log, ["list 2026-01-01..2026-04-01"]);
    // April is not loaded yet: its day is "Loading…" until the fetch lands.
    app.select_day(day(2026, 4, 20));
    assert_eq!(
        app.take_jobs(),
        [Job::LoadRange {
            cal: "primary".into(),
            from: day(2026, 4, 1),
            to: day(2026, 6, 1)
        }],
        "only the missing months (Apr–May), in one request"
    );
    let (lines, _) = ui::event_list_lines(&app);
    assert_eq!(lines.last(), Some(&ListLine::Empty("Loading…".into())));
    // Moving around inside the pending window does not request it again.
    press(&mut app, "][");
    assert!(app.take_jobs().is_empty());
    let r = execute(
        &mut fake,
        Job::LoadRange {
            cal: "primary".into(),
            from: day(2026, 4, 1),
            to: day(2026, 6, 1),
        },
    );
    app.apply(r);
    assert_eq!(summaries(&app), ["April thing"]);
    assert!(cell(&app, day(2026, 4, 20)).has_event);
}

#[test]
fn paging_the_mini_calendar_loads_its_dots() {
    let mut fake = Fake::with_events();
    fake.events.push(all_day("x", "Far away", day(2026, 7, 4)));
    let mut app = started(&mut fake);
    for _ in 0..5 {
        app.handle_key(key(KeyCode::PageDown));
    }
    drive(&mut app, &mut fake);
    assert_eq!((app.cal_year, app.cal_month), (2026, 7));
    assert!(cell(&app, day(2026, 7, 4)).has_event);
    assert_eq!(
        app.selected_day,
        today(),
        "paging does not change the open day"
    );
}

#[test]
fn failed_month_load_is_retried_later() {
    let mut fake = Fake {
        fail_list: Some(ApiError::Api("offline".into())),
        ..Fake::with_events()
    };
    let mut app = started(&mut fake);
    assert_eq!(app.status, "Refresh failed: offline");
    fake.fail_list = None;
    press(&mut app, "]"); // any navigation asks again for what is missing
    drive(&mut app, &mut fake);
    assert_eq!(summaries(&app), [] as [&str; 0]);
    press(&mut app, "["); // back to today
    assert_eq!(summaries(&app), ["Standup"]);
}

#[test]
fn reload_keeps_the_cursor_on_the_same_event_and_drops_deleted_ones() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    app.select_day(d2());
    press(&mut app, "j");
    assert_eq!(app.selected_row().unwrap().summary, "Dentist");
    // Elsewhere, someone adds an earlier event and deletes the trip.
    fake.events.retain(|e| e.id != "b");
    fake.events
        .push(timed("early", "Early call", d2(), (8, 0), (8, 30)));
    press(&mut app, "r");
    drive(&mut app, &mut fake);
    assert_eq!(summaries(&app), ["Early call", "Dentist"]);
    assert_eq!(
        app.selected_row().unwrap().summary,
        "Dentist",
        "cursor followed the event"
    );
}

#[test]
fn help_overlay_and_footer_fit() {
    let mut app = loaded_app();
    // At 80 columns the footer keeps the most useful keys and "? all keys".
    let hints: Vec<&str> = ui::fit_hints(&app, 80).iter().map(|(k, _)| *k).collect();
    assert_eq!(&hints[..5], ["n", "a", "/", "e", "d"]);
    assert_eq!(hints.last(), Some(&"?"));
    let screen = render(&app, 80, 24);
    assert!(screen.contains("? ") && screen.contains("all keys"));
    assert!(ui::fit_hints(&app, 300).len() == ui::key_hints(&app).len() + 1);

    press(&mut app, "?");
    let screen = render(&app, 100, 60);
    for needle in [
        "Keys",
        "previous / next day",
        "join the call on now",
        "Event form",
    ] {
        assert!(screen.contains(needle), "{needle:?} missing");
    }
    press(&mut app, "q");
    assert!(app.modal.is_none(), "any key closes the overlay");
    assert!(!app.quit, "…without quitting");
}

#[test]
fn status_messages_fade() {
    let mut app = loaded_app();
    app.tick(at(9, 0));
    app.set_status("Event created.", false);
    app.tick(at(9, 0) + Duration::seconds(4));
    assert_eq!(app.status, "Event created.");
    app.tick(at(9, 0) + Duration::seconds(6));
    assert_eq!(app.status, "");
    app.set_status("Refresh failed: offline", true);
    app.tick(at(9, 0) + Duration::seconds(20));
    assert_eq!(app.status, "Refresh failed: offline", "errors stay longer");
    app.tick(at(9, 0) + Duration::seconds(30));
    assert_eq!(app.status, "");
    // "Refreshing…" stays until the work is done, however long it takes.
    app.refresh();
    app.tick(at(9, 5));
    assert_eq!(app.status, "Refreshing Google Calendar…");
    drive(&mut app, &mut Fake::with_events());
    app.tick(at(9, 5) + Duration::seconds(10));
    assert_eq!(app.status, "");
}

#[test]
fn refreshes_automatically_when_idle() {
    let mut fake = Fake::with_events();
    let mut app = new_app();
    app.tick(at(9, 0));
    app.refresh();
    drive(&mut app, &mut fake);
    fake.log.clear();
    app.tick(at(9, 4));
    assert!(app.take_jobs().is_empty(), "not yet");
    press(&mut app, "n"); // a dialog is open: never refresh under the user
    app.tick(at(9, 6));
    assert!(app.take_jobs().is_empty());
    app.handle_key(key(KeyCode::Esc));
    app.tick(at(9, 6));
    drive(&mut app, &mut fake);
    assert_eq!(fake.log, ["list 2026-01-01..2026-04-01"]);
    assert_eq!(app.status, "", "quiet: no status message");
}

#[test]
fn now_marker_and_past_events() {
    let mut app = new_app();
    app.populate(&day_with_calls());
    app.tick(at(10, 30));
    let (lines, _) = ui::event_list_lines(&app);
    let shape: Vec<String> = lines
        .iter()
        .map(|l| match l {
            ListLine::Row { summary, phase, .. } => format!("{summary}:{phase:?}"),
            ListLine::Now(t) => t.clone(),
            other => format!("{other:?}").chars().take(8).collect(),
        })
        .collect();
    assert_eq!(
        shape[2..],
        [
            "Standup:Past",
            "Review:Ongoing",
            "now 10:30",
            "Client:Upcoming",
            "Lunch:Upcoming"
        ]
    );
    let screen = render(&app, 100, 30);
    assert!(screen.contains("── now 10:30 ─"));
    assert!(screen.contains("● 10:00 – 11:00  Review"));
    // Other days have no marker.
    press(&mut app, "]");
    assert!(
        !ui::event_list_lines(&app)
            .0
            .iter()
            .any(|l| matches!(l, ListLine::Now(_)))
    );
}

#[test]
fn ambient_line_shows_now_and_next() {
    let mut app = new_app();
    app.populate(&day_with_calls());
    app.tick(at(10, 30));
    assert_eq!(
        app.ambient(),
        "Now: Review until 11:00  ·  Next: Client at 11:00 (in 30 min)  —  J joins Meet"
    );
    assert!(
        render(&app, 120, 30).contains("Now: Review until 11:00"),
        "shown when no message"
    );
    app.tick(at(10, 55));
    assert!(
        app.ambient().ends_with("J joins Zoom"),
        "the imminent call wins"
    );
    app.tick(at(15, 0));
    assert_eq!(app.ambient(), "Nothing more today.");
}

#[test]
fn j_joins_the_right_call_from_any_day() {
    use tcali::app::Effect;
    let mut app = new_app();
    app.remind_mins = 0; // reminders are tested separately
    app.populate(&day_with_calls());
    press(&mut app, "]]]"); // looking at another day entirely
    app.tick(at(8, 52));
    press(&mut app, "J");
    assert_eq!(
        app.take_effects(),
        [Effect::OpenUrl(
            "https://meet.google.com/aaa-aaaa-aaa".into()
        )]
    );
    app.tick(at(10, 20));
    press(&mut app, "J");
    assert_eq!(
        app.take_effects(),
        [Effect::OpenUrl(
            "https://meet.google.com/bbb-bbbb-bbb".into()
        )]
    );
    app.tick(at(10, 58)); // Review ends at 11:00, Client starts at 11:00
    press(&mut app, "J");
    assert_eq!(
        app.take_effects(),
        [Effect::OpenUrl("https://zoom.us/j/123".into())]
    );
    app.tick(at(12, 30)); // Lunch has no call; nothing else today
    press(&mut app, "J");
    assert!(app.take_effects().is_empty());
    assert_eq!(
        app.status,
        "No call right now, and no upcoming calls loaded."
    );
    app.tick(at(8, 0));
    press(&mut app, "J");
    assert_eq!(
        app.status,
        "No call right now. Next call: Standup today at 09:00 (in 1 h 00 min)."
    );
}

#[test]
fn midnight_rolls_today_forward() {
    let mut app = loaded_app();
    app.tick(today().and_hms_opt(23, 59, 0).unwrap());
    app.tick((today() + Duration::days(1)).and_hms_opt(0, 0, 30).unwrap());
    assert_eq!(app.today, today() + Duration::days(1));
    assert_eq!(app.selected_day, app.today, "the open 'today' follows");
}

#[test]
fn countdowns() {
    use tcali::app::countdown;
    assert_eq!(countdown(Duration::seconds(-5)), "now");
    assert_eq!(countdown(Duration::seconds(30)), "in 1 min");
    assert_eq!(countdown(Duration::minutes(59)), "in 59 min");
    assert_eq!(countdown(Duration::minutes(125)), "in 2 h 05 min");
    assert_eq!(countdown(Duration::days(1)), "in 1 day");
    assert_eq!(countdown(Duration::days(3)), "in 3 days");
}

#[test]
fn help_lines_fit_80_columns() {
    for (_, keys) in ui::HELP {
        for (k, d) in keys.iter() {
            assert!(
                k.chars().count() <= 17 && d.chars().count() <= 51,
                "{k}: {d}"
            );
        }
    }
}

#[test]
fn invisible_characters_in_an_invite_never_reach_the_screen() {
    // A right-to-left override makes "report\u{202E}fdp.exe" show as
    // "reportexe.pdf" in a terminal that does bidi; zero-width and
    // separator characters hide or break text.
    let mut ev = timed("x", "report\u{202E}fdp.exe", today(), (9, 0), (10, 0));
    ev.description = Some("Agenda\u{200B}\u{2066} item\u{2028}two\u{FEFF}".into());
    ev.location = Some("\u{202D}Room 4".into());
    let mut app = new_app();
    app.populate(&[ev]);
    let hidden = |screen: &str| {
        screen
            .chars()
            .filter(|c| tcali::links::is_invisible_control(*c))
            .count()
    };
    let list = render(&app, 100, 30);
    assert_eq!(hidden(&list), 0);
    assert!(list.contains("reportfdp.exe"), "{list}");
    enter(&mut app);
    let details = render(&app, 100, 30);
    assert_eq!(hidden(&details), 0);
    assert!(
        details.contains("reportfdp.exe") && details.contains("Room 4"),
        "{details}"
    );
    // Only the screen is cleaned: the event keeps its text for Google.
    assert!(summaries(&app)[0].contains('\u{202E}'));
}

#[test]
fn colours_for_macos_terminal() {
    use ratatui::style::Color;
    use tcali::ui::{nearest_256, only_256_colours, to_256_colours};
    // Only macOS's own Terminal, and not when it says it can do more.
    assert!(only_256_colours(Some("Apple_Terminal"), None));
    assert!(!only_256_colours(Some("Apple_Terminal"), Some("truecolor")));
    assert!(!only_256_colours(Some("iTerm.app"), None));
    assert!(!only_256_colours(None, None));
    // Colours land on the nearest of the 256.
    assert_eq!(nearest_256(Color::Rgb(0, 0, 0)), Color::Indexed(16));
    assert_eq!(nearest_256(Color::Rgb(255, 255, 255)), Color::Indexed(231));
    assert_eq!(nearest_256(Color::Rgb(255, 0, 0)), Color::Indexed(196));
    assert_eq!(nearest_256(Color::Rgb(128, 128, 128)), Color::Indexed(244));
    assert_eq!(
        nearest_256(Color::Rgb(0x4f, 0x7c, 0xff)),
        Color::Indexed(69)
    );
    assert_eq!(nearest_256(Color::Reset), Color::Reset);
    assert_eq!(nearest_256(Color::Indexed(3)), Color::Indexed(3));
    // The whole screen: no true colour is left.
    let mut fake = Fake::with_events();
    let app = started(&mut fake);
    let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
    term.draw(|f| {
        ui::draw(f, &app);
        to_256_colours(f.buffer_mut());
    })
    .unwrap();
    let buf = term.backend().buffer();
    assert!(
        buf.content
            .iter()
            .all(|c| !matches!(c.fg, Color::Rgb(..)) && !matches!(c.bg, Color::Rgb(..)))
    );
    assert!(
        buf.content
            .iter()
            .any(|c| matches!(c.bg, Color::Indexed(_))),
        "the screen still has its colours"
    );
}
