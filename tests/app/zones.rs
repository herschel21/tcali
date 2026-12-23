//! A second time zone (settings: `second_zone`).

use super::*;
use chrono::{Local, NaiveDateTime};
use chrono_tz::Tz;
use tcali::zones::{SecondZone, convert};

fn la() -> SecondZone {
    SecondZone::new("America/Los_Angeles", Some("LA")).unwrap()
}

fn la_tz() -> Tz {
    "America/Los_Angeles".parse().unwrap()
}

/// Their wall-clock time `t` as ours.
fn here(t: NaiveDateTime) -> NaiveDateTime {
    convert(t, &la_tz(), &Local).unwrap()
}

/// Ours as theirs, `HH:MM`.
fn there(t: NaiveDateTime) -> String {
    convert(t, &Local, &la_tz())
        .unwrap()
        .format("%H:%M")
        .to_string()
}

fn zoned(fake: &mut Fake) -> App {
    let mut app = started(fake);
    app.zone = Some(la());
    app
}

#[test]
fn the_setting_reaches_the_app() {
    let mut app = new_app();
    app.apply_settings(&tcali::settings::parse("second_zone = \"America/Los_Angeles\"\n").0);
    assert_eq!(
        app.zone.as_ref().map(|z| z.label.as_str()),
        Some("Los Angeles")
    );
}

#[test]
fn typing_a_time_in_their_zone() {
    let mut fake = Fake::with_events();
    let mut app = zoned(&mut fake);
    press(&mut app, "nCall with LA");
    set_form(&mut app, "Call with LA", "tomorrow 9am LA", "10:30 la");
    let tomorrow = today() + Duration::days(1);
    let start = here(tomorrow.and_hms_opt(9, 0, 0).unwrap());
    let end = here(tomorrow.and_hms_opt(10, 30, 0).unwrap());
    let f = form(&app);
    assert_eq!(f.parsed_start(), Some(start));
    assert_eq!(f.parsed_end(), Some(end), "the end is read there too");
    let screen = render(&app, 100, 34);
    assert!(screen.contains("09:00 LA"), "{screen}");
    assert!(screen.contains("10:30 LA · 1 h 30 min"), "{screen}");

    // A plain time is ours, and still shows theirs.
    set_form(&mut app, "Call with LA", "tomorrow 9am", "+30m");
    let nine = tomorrow.and_hms_opt(9, 0, 0).unwrap();
    assert_eq!(form(&app).parsed_start(), Some(nine));
    assert_eq!(form(&app).parsed_end(), Some(nine + Duration::minutes(30)));
    assert!(render(&app, 100, 34).contains(&format!("{} LA", there(nine))));
}

#[test]
fn whole_days_have_no_zone() {
    let mut fake = Fake::with_events();
    let mut app = zoned(&mut fake);
    press(&mut app, "nTrip");
    match &mut app.modal {
        Some(Modal::Form(f)) => f.all_day = true,
        _ => panic!(),
    }
    set_form(&mut app, "Trip", "fri LA", "fri");
    assert_eq!(form(&app).parsed_start(), None, "no zone for a whole day");
    set_form(&mut app, "Trip", "fri", "sat");
    let f = form(&app);
    assert!(!f.start_preview().unwrap().contains("LA"));
    assert!(!f.end_preview().unwrap().contains("LA"));
}

#[test]
fn their_time_beside_ours() {
    let mut fake = Fake::with_events();
    let mut app = zoned(&mut fake);
    app.select_day(today());
    let screen = render(&app, 120, 40);
    assert!(
        screen.contains(&format!("now {} · ", app.now.format("%H:%M"))),
        "{screen}"
    );
    // Details: Standup 9:00–9:30, in LA too.
    while app.selected_row().is_some_and(|r| r.summary != "Standup") {
        press(&mut app, "j");
    }
    enter(&mut app);
    let (s, e) = (at(9, 0), at(9, 30));
    let screen = render(&app, 100, 40);
    assert!(
        screen.contains(&format!("{}–{} LA", there(s), there(e))),
        "{screen}"
    );
    app.handle_key(key(KeyCode::Esc));

    // Free time.
    press(&mut app, "f");
    let Some(Modal::Free(st)) = &app.modal else {
        panic!("no free time")
    };
    let slot = app.free_slots_for(st)[0];
    let screen = render(&app, 120, 40);
    assert!(
        screen.contains(&format!("{}–{} LA", there(slot.start), there(slot.end))),
        "{screen}"
    );
}

#[test]
fn the_week_shows_both_clocks() {
    let mut fake = Fake::with_events();
    let mut app = zoned(&mut fake);
    press(&mut app, "w");
    let screen = render(&app, 140, 40);
    let nine = at(9, 0);
    let line = screen
        .lines()
        .find(|l| l.starts_with(&format!("09:00 {}", there(nine))))
        .unwrap_or_else(|| panic!("{screen}"));
    assert!(line.len() > 12);
    assert!(
        screen
            .lines()
            .any(|l| l.trim_start().starts_with("LA ") && l.contains("Mon 2")),
        "{screen}"
    );
}
