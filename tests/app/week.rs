//! The week view (`w`).

use super::*;

/// Tue 3 Feb (today): Standup 9:00, Planning 9:15, Lunch 13:00.
/// Mon: Retro 16:00. Thu: the trip (all day), Dentist 15:30. Fri: Demo day.
fn week_fake() -> Fake {
    let mut fake = Fake::with_events();
    fake.events
        .push(timed("p", "Planning", today(), (9, 15), (10, 30)));
    fake.events
        .push(timed("l", "Lunch with Sam", today(), (13, 0), (14, 0)));
    fake.events.push(timed(
        "y",
        "Retro",
        today() - Duration::days(1),
        (16, 0),
        (17, 0),
    ));
    fake.events.push(timed(
        "f",
        "Demo day",
        today() + Duration::days(3),
        (11, 0),
        (12, 30),
    ));
    fake
}

fn week_app(fake: &mut Fake) -> App {
    let mut app = started(fake);
    app.now = today().and_hms_opt(10, 42, 0).unwrap();
    press(&mut app, "w");
    app
}

/// The screen column where `text` starts on the line holding it.
fn column_of(screen: &str, text: &str) -> usize {
    let line = screen
        .lines()
        .find(|l| l.contains(text))
        .unwrap_or_else(|| panic!("{text} missing in\n{screen}"));
    line[..line.find(text).unwrap()].chars().count()
}

#[test]
fn the_week_as_a_grid() {
    let mut fake = week_fake();
    let app = week_app(&mut fake);
    assert!(app.week);
    assert!(
        app.status.starts_with("Week of Mon 02 Feb"),
        "{}",
        app.status
    );
    let screen = render(&app, 110, 34);
    assert!(
        screen.contains("WEEK · Mon 02 Feb – Sun 08 Feb 2026"),
        "{screen}"
    );
    for day in ["Mon 2", "Tue 3", "Wed 4", "Sun 8"] {
        assert!(screen.contains(day), "{day}");
    }
    // Each event in its day's column, under the day's name.
    let col = |t: &str| column_of(&screen, t);
    assert_eq!(col("Retro") - 1, col("Mon 2") - 1, "Monday");
    assert_eq!(col("Lunch with") - 1, col("Tue 3") - 1, "Tuesday");
    assert_eq!(col("Dentist") - 1, col("Thu 5") - 1, "Thursday");
    assert_eq!(col("Demo day") - 1, col("Fri 6") - 1, "Friday");
    assert!(screen.contains("Trip [2 > 1]"), "all-day line");
    // Overlap: both named, marked.
    assert!(screen.contains("⚠Standup +1"));
    assert!(screen.contains("⚠Planning"));
    // Now, in the time column.
    assert!(screen.lines().any(|l| l.starts_with("10:42")));
    assert!(
        !screen.contains("FEBRUARY"),
        "no month calendar in the week"
    );
    assert!(ui::key_hints(&app).contains(&("w", "day view")));
}

#[test]
fn moving_through_the_week() {
    let mut fake = week_fake();
    let mut app = week_app(&mut fake);
    // j/k: the open day's events, as in the day view.
    assert_eq!(app.selected_row().unwrap().summary, "Standup");
    press(&mut app, "j");
    assert_eq!(app.selected_row().unwrap().summary, "Planning");
    enter(&mut app);
    assert!(matches!(&app.modal, Some(Modal::Details(d)) if d.row.summary == "Planning"));
    app.handle_key(key(KeyCode::Esc));
    // ]: the next day, same week; past Sunday, the next week.
    press(&mut app, "]]]");
    assert_eq!(app.selected_day, today() + Duration::days(3));
    assert_eq!(app.selected_row().unwrap().summary, "Demo day");
    assert!(render(&app, 110, 34).contains("WEEK · Mon 02 Feb"));
    press(&mut app, "]]]");
    assert!(render(&app, 110, 34).contains("WEEK · Mon 09 Feb"));
    press(&mut app, "h");
    assert!(render(&app, 110, 34).contains("WEEK · Mon 02 Feb"));
}

#[test]
fn switching_views() {
    let mut fake = week_fake();
    let mut app = week_app(&mut fake);
    press(&mut app, "A");
    assert!(app.agenda && !app.week, "the agenda replaces the week");
    press(&mut app, "w");
    assert!(app.week && !app.agenda, "and the other way round");
    press(&mut app, "w");
    assert!(!app.week);
    assert_eq!(app.status, "Day view.");
    let screen = render(&app, 110, 34);
    assert!(!screen.contains("WEEK ·"));
    assert!(ui::key_hints(&app).contains(&("w", "week")));
    // The month calendar comes back while it has the keys.
    press(&mut app, "w");
    app.handle_key(key(KeyCode::Tab));
    assert!(!render(&app, 110, 34).contains("WEEK ·"));
}

#[test]
fn a_small_terminal_shows_more_hours() {
    let mut fake = week_fake();
    let app = week_app(&mut fake);
    let screen = render(&app, 80, 24);
    for t in ["07:00", "09:00", "16:00", "22:00"] {
        assert!(screen.lines().any(|l| l.starts_with(t)), "{t} in\n{screen}");
    }
    // Narrow columns: titles without times.
    assert!(screen.contains("▌Retro"));
}
