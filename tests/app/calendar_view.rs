//! The month calendar, the day list and keyboard focus.

use super::*;

// -- mini calendar -------------------------------------------------------------

#[test]
fn calendar_month_renders() {
    let app = loaded_app();
    let screen = render(&app, 80, 24);
    assert!(screen.contains("February 2026"));
    assert!(screen.contains("Mo Tu We Th Fr Sa Su"));
    assert_eq!(ui::mini_cal_cells(&app).len(), 42);
    // Feb 2026 starts on a Sunday: six leading blanks.
    assert!(
        ui::mini_cal_cells(&app)[..6]
            .iter()
            .all(|c| c.day.is_none())
    );
    assert_eq!(ui::mini_cal_cells(&app)[6].day, Some(day(2026, 2, 1)));
}

#[test]
fn today_highlighted() {
    let app = loaded_app();
    assert!(cell(&app, today()).today);
    assert!(!cell(&app, today() + Duration::days(1)).today);
}

#[test]
fn event_day_indicators() {
    let app = loaded_app();
    for d in [today(), d2()] {
        let c = cell(&app, d);
        assert!(c.has_event);
        assert!(ui::cal_cell_text(&c).contains('·'));
    }
    let empty = cell(&app, today() + Duration::days(10));
    assert!(!empty.has_event);
    assert!(!ui::cal_cell_text(&empty).contains('·'));
}

#[test]
fn selected_day_highlighting_is_distinct_from_today() {
    let mut app = loaded_app();
    app.select_day(d2());
    assert!(cell(&app, d2()).selected);
    let t = cell(&app, today());
    assert!(!t.selected);
    assert!(t.today);
}

#[test]
fn month_navigation_wraps() {
    let mut app = App::new(day(2026, 12, 15), Box::new(|| AuthState::Connected));
    app.handle_key(key(KeyCode::PageDown));
    assert_eq!((app.cal_year, app.cal_month), (2027, 1));
    app.handle_key(key(KeyCode::PageUp));
    assert_eq!((app.cal_year, app.cal_month), (2026, 12));
    // Paging the sidebar does not change the open day.
    assert_eq!(app.selected_day, day(2026, 12, 15));

    let mut app = App::new(day(2026, 1, 10), Box::new(|| AuthState::Connected));
    app.handle_key(key(KeyCode::PageUp));
    assert_eq!((app.cal_year, app.cal_month), (2025, 12));
    assert!(render(&app, 80, 24).contains("December 2025"));
}

// -- day view --------------------------------------------------------------------

#[test]
fn selected_day_filters_event_list() {
    let mut app = loaded_app();
    assert_eq!(summaries(&app), ["Standup"]);
    app.select_day(d2());
    assert_eq!(summaries(&app), ["Trip [2 > 1]", "Dentist"]);
    app.select_day(today() - Duration::days(1));
    assert!(app.view().is_empty());
    let (lines, _) = ui::event_list_lines(&app);
    assert_eq!(lines.last(), Some(&ListLine::Empty("No events.".into())));
    assert!(render(&app, 100, 30).contains("No events."));
}

#[test]
fn event_list_grouped_and_rendered() {
    let mut app = loaded_app();
    app.select_day(d2());
    let (lines, cursor) = ui::event_list_lines(&app);
    assert!(matches!(&lines[0], ListLine::DayTitle(t) if t.starts_with("Thursday, 2026-02-05")));
    assert_eq!(lines[1], ListLine::Section("ALL-DAY"));
    assert_eq!(lines[3], ListLine::Section("TIMED"));
    assert_eq!(cursor, Some(2));
    let screen = render(&app, 100, 30);
    assert!(screen.contains("15:30 – 16:00  Dentist"));
    assert!(
        screen.contains("ALL DAY  Trip [2 > 1]"),
        "brackets render literally"
    );
    assert!(
        !screen.contains("new1") && !screen.contains(" b "),
        "ids are never shown"
    );
}

#[test]
fn timed_events_sorted_by_start() {
    let mut app = new_app();
    app.populate(&[
        timed("x", "Late", today(), (17, 0), (18, 0)),
        timed("y", "Early", today(), (8, 0), (9, 0)),
        all_day("z", "Holiday", today()),
    ]);
    assert_eq!(summaries(&app), ["Holiday", "Early", "Late"]);
}

#[test]
fn event_navigation_clamps_and_mirrors_status() {
    let mut app = loaded_app();
    app.select_day(d2());
    assert_eq!(app.cursor, 0);
    press(&mut app, "j");
    assert_eq!(app.selected_row().unwrap().summary, "Dentist");
    press(&mut app, "j"); // clamps at the bottom
    assert_eq!(app.selected_row().unwrap().summary, "Dentist");
    assert_eq!(app.status, "Selected: Dentist · 15:30 – 16:00");
    app.handle_key(key(KeyCode::Up));
    assert_eq!(app.selected_row().unwrap().summary, "Trip [2 > 1]");
}

#[test]
fn revisiting_a_day_highlights_one_row() {
    // Regression: the Python version left the old row highlighted.
    let mut app = loaded_app();
    app.select_day(d2());
    press(&mut app, "j");
    app.select_day(today());
    app.select_day(d2());
    let (lines, _) = ui::event_list_lines(&app);
    let selected = lines
        .iter()
        .filter(|l| matches!(l, ListLine::Row { selected: true, .. }))
        .count();
    assert_eq!(selected, 1);
}

#[test]
fn day_week_and_today_keys() {
    let mut app = loaded_app();
    press(&mut app, "]]");
    assert_eq!(app.selected_day, d2());
    press(&mut app, "[");
    assert_eq!(app.selected_day, today() + Duration::days(1));
    press(&mut app, "l");
    assert_eq!(app.selected_day, today() + Duration::days(8));
    app.handle_key(key(KeyCode::Left));
    assert_eq!(app.selected_day, today() + Duration::days(1));
    press(&mut app, "hhhhh"); // crosses into January: the sidebar follows
    assert_eq!((app.cal_year, app.cal_month), (2025, 12));
    press(&mut app, "t");
    assert_eq!(app.selected_day, today());
    assert_eq!(app.cal_month, 2);
}

#[test]
fn week_strip_shows_the_selected_week() {
    let mut app = loaded_app();
    app.select_day(d2());
    let cells = ui::week_cells(&app);
    assert_eq!(cells[0].day, day(2026, 2, 2)); // Monday
    assert!(cells[1].today);
    assert!(cells[3].selected && cells[3].has_event);
    assert!(render(&app, 100, 30).contains("THU 5·"));
}

// -- keyboard focus: calendar grid and week strip ------------------------------

#[test]
fn tab_into_calendar_grid_and_open_a_day() {
    let mut app = loaded_app();
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.focus, Focus::Calendar);
    assert_eq!(app.cal_cursor, today());
    press(&mut app, "ll");
    assert!(cell(&app, d2()).focused);
    assert_eq!(
        app.selected_day,
        today(),
        "moving the grid cursor does not open the day"
    );
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.focus, Focus::Events);
    assert_eq!(app.selected_day, d2());

    app.handle_key(key(KeyCode::Tab));
    press(&mut app, "k"); // a week back: Jan 29 — the grid follows the cursor
    assert_eq!(app.cal_cursor, day(2026, 1, 29));
    assert_eq!(app.cal_month, 1);
    press(&mut app, "n");
    assert!(
        matches!(app.modal, Some(Modal::Form(_))),
        "non-grid keys still work"
    );
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Esc));
    assert_eq!(app.focus, Focus::Events);
    assert_eq!(
        app.cal_month, 2,
        "leaving the grid snaps back to the open day's month"
    );
}

#[test]
fn week_strip_focus() {
    let mut app = loaded_app();
    app.handle_key(key(KeyCode::Tab));
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(app.focus, Focus::Strip);
    press(&mut app, "ll");
    assert_eq!(app.selected_day, d2());
    assert_eq!(app.focus, Focus::Strip);
    app.handle_key(key(KeyCode::Enter));
    assert_eq!(app.focus, Focus::Events);
}
