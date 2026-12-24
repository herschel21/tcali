//! Quick reschedule (`m`), declining with a note (`x`) and meeting notes (`N`).

use super::*;
use tcali::app::{Effect, Modal};

fn me_organizing() -> Attendee {
    Attendee {
        email: "me@example.com".into(),
        is_self: true,
        organizer: true,
        response_status: "accepted".into(),
        ..Default::default()
    }
}

fn sam() -> Attendee {
    Attendee {
        email: "sam@example.com".into(),
        display_name: Some("Sam Patel".into()),
        response_status: "accepted".into(),
        ..Default::default()
    }
}

/// Today: Standup 09:00–09:15 (yours, with Sam), Lunch 13:00–14:00 (no
/// guests), Planning 14:00–15:00 (someone else's invitation), and an
/// all-day Offsite.
fn day() -> Fake {
    let mut standup = timed("standup", "Standup", today(), (9, 0), (9, 15));
    standup.attendees = vec![me_organizing(), sam()];
    let lunch = timed("lunch", "Lunch", today(), (13, 0), (14, 0));
    let planning = invite("planning", "Planning", "needsAction");
    let offsite = all_day("offsite", "Offsite", today());
    Fake {
        events: vec![standup, lunch, planning, offsite],
        ..Default::default()
    }
}

fn select(app: &mut App, title: &str) {
    for _ in 0..10 {
        if app.selected_row().is_some_and(|r| r.summary == title) {
            return;
        }
        press(app, "j");
    }
    panic!("{title} not found");
}

#[test]
fn move_a_meeting_with_the_arrow_keys() {
    let mut fake = day();
    let mut app = started(&mut fake);
    select(&mut app, "Standup");
    press(&mut app, "m");
    assert!(matches!(app.modal, Some(Modal::Move(_))));
    let screen = render(&app, 100, 30);
    assert!(
        screen.contains("From  Tue 03 Feb   09:00 – 09:15"),
        "{screen}"
    );
    assert!(screen.contains("Guests get an email about the new time."));
    press(&mut app, "jj");
    let screen = render(&app, 100, 30);
    assert!(
        screen.contains("To    Tue 03 Feb   09:30 – 09:45"),
        "{screen}"
    );
    assert!(screen.contains("30 min later"));
    assert!(screen.contains("✓ You're free then"));
    enter(&mut app);
    assert_eq!(
        user_jobs(&mut app),
        [Job::Move {
            cal: "primary".into(),
            id: "standup".into(),
            start: EventTime {
                date_time: Some(local_rfc(today(), 9, 30)),
                ..Default::default()
            },
            end: EventTime {
                date_time: Some(local_rfc(today(), 9, 45)),
                ..Default::default()
            },
            notify: true,
        }]
    );
}

#[test]
fn moving_saves_and_selects_it_again() {
    let mut fake = day();
    let mut app = started(&mut fake);
    select(&mut app, "Standup");
    press(&mut app, "mll"); // two days later
    let screen = render(&app, 100, 30);
    assert!(
        screen.contains("To    Thu 05 Feb   09:00 – 09:15"),
        "{screen}"
    );
    assert!(screen.contains("2 days later"));
    enter(&mut app);
    // What Google answers, then the reload selects it on its new day.
    let jobs = user_jobs(&mut app);
    let result = execute(&mut fake, jobs[0].clone());
    app.apply(result);
    assert_eq!(
        app.status,
        "Moved \"Standup\" to Thu 05 Feb, 09:00 – 09:15. Guests were told."
    );
    drive(&mut app, &mut fake);
    assert!(
        fake.log
            .iter()
            .any(|l| l.starts_with("move standup ") && l.ends_with("notify=true")),
        "{:?}",
        fake.log
    );
    assert_eq!(app.status, "Selected: Standup · 09:00 – 09:15");
    assert_eq!(app.selected_day, today() + Duration::days(2));
    assert_eq!(app.selected_row().map(|r| r.id.as_str()), Some("standup"));
}

#[test]
fn the_move_box_warns_before_you_save() {
    let mut fake = day();
    let mut app = started(&mut fake);
    select(&mut app, "Lunch");
    press(&mut app, "m");
    let screen = render(&app, 100, 30);
    assert!(
        !screen.contains("Guests get an email"),
        "no guests to tell: {screen}"
    );
    press(&mut app, "jjjj"); // 14:00: Planning is then
    let screen = render(&app, 100, 30);
    assert!(
        screen.contains("⚠ Clashes with Planning (14:00 – 15:00)"),
        "{screen}"
    );
    press(&mut app, "0"); // back where it was
    for _ in 0..21 {
        press(&mut app, "k"); // 07:45
    }
    let screen = render(&app, 100, 30);
    assert!(screen.contains("5 h 15 min earlier"), "{screen}");
    assert!(
        screen.contains("⚠ Outside your working hours (09:00–18:00)"),
        "{screen}"
    );
    // Esc: nothing changes.
    app.handle_key(key(KeyCode::Esc));
    assert_eq!(app.status, "Not moved.");
    assert!(user_jobs(&mut app).is_empty());
    // Enter without moving it: nothing to save.
    press(&mut app, "m");
    enter(&mut app);
    assert_eq!(app.status, "Not moved: it is still at the same time.");
    assert!(user_jobs(&mut app).is_empty());
}

#[test]
fn all_day_events_move_by_days() {
    let mut fake = day();
    let mut app = started(&mut fake);
    select(&mut app, "Offsite");
    press(&mut app, "mj"); // ↓ is a day for an all-day event
    let screen = render(&app, 100, 30);
    assert!(screen.contains("To    Wed 04 Feb   all day"), "{screen}");
    enter(&mut app);
    let date = |d: &str| EventTime {
        date: Some(d.into()),
        ..Default::default()
    };
    assert_eq!(
        user_jobs(&mut app),
        [Job::Move {
            cal: "primary".into(),
            id: "offsite".into(),
            start: date("2026-02-04"),
            end: date("2026-02-05"),
            notify: false,
        }]
    );
}

#[test]
fn only_the_organizer_moves_a_meeting() {
    let mut fake = day();
    let mut app = started(&mut fake);
    select(&mut app, "Planning");
    press(&mut app, "m");
    assert!(app.modal.is_none());
    assert_eq!(
        app.status,
        "Only boss@example.com can move this meeting. To say you can't come, decline it with a note (x in details)."
    );
    // Read-only calendars can't be changed either.
    let mut fake = Fake {
        others: vec![(
            other_cal("hol", "Holidays", "reader", true),
            vec![all_day("h", "Holiday", today())],
        )],
        ..Default::default()
    };
    let mut app = started(&mut fake);
    select(&mut app, "Holiday");
    press(&mut app, "m");
    assert!(app.modal.is_none());
    assert_eq!(
        app.status,
        "Holidays is read-only — you can't change its events."
    );
}

#[test]
fn a_repeating_meeting_moves_one_occurrence() {
    let mut fake = day();
    fake.events[0].recurring_event_id = Some("standup-series".into());
    let mut app = started(&mut fake);
    select(&mut app, "Standup");
    enter(&mut app); // from the details panel: M
    press(&mut app, "M");
    assert!(render(&app, 100, 30).contains("Only this occurrence moves."));
}

#[test]
fn decline_with_a_note_for_the_organizer() {
    let mut fake = day();
    let mut app = started(&mut fake);
    select(&mut app, "Planning");
    enter(&mut app);
    press(&mut app, "x");
    let screen = render(&app, 100, 30);
    assert!(screen.contains("Decline"), "{screen}");
    assert!(screen.contains("Planning"));
    press(&mut app, "Out sick today, sorry");
    enter(&mut app);
    assert_eq!(
        user_jobs(&mut app),
        [Job::Respond {
            cal: "primary".into(),
            id: "planning".into(),
            status: "declined".into(),
            note: Some("Out sick today, sorry".into()),
        }]
    );
    // Through the fake: the note is on your answer, and shown.
    let mut fake = day();
    let mut app = started(&mut fake);
    select(&mut app, "Planning");
    enter(&mut app);
    press(&mut app, "x");
    press(&mut app, "  Out sick  ");
    enter(&mut app);
    drive(&mut app, &mut fake);
    assert!(
        fake.log
            .contains(&"respond planning declined note=Out sick".to_string()),
        "trimmed: {:?}",
        fake.log
    );
    assert_eq!(
        app.status,
        "Declined: Planning, with your note for boss@example.com — J and reminders will skip it."
    );
    let screen = render(&app, 100, 30);
    assert!(screen.contains("\"Out sick\""), "{screen}");
}

#[test]
fn notes_open_in_your_editor() {
    let mut fake = day();
    let mut app = started(&mut fake);
    select(&mut app, "Standup");
    press(&mut app, "N");
    let effects = app.take_effects();
    let key = tcali::notes::key("standup");
    let Some(Effect::EditNotes {
        key: k,
        file_name,
        template,
    }) = effects.last()
    else {
        panic!("{effects:?}");
    };
    assert_eq!(k, &key);
    assert_eq!(file_name, &format!("2026-02-03-standup-{key}.md"));
    assert!(
        template.starts_with("# Standup\n\nTue 03 Feb 2026, 09:00 – 09:15\nWith: Sam Patel\n"),
        "{template}"
    );
    // Once it has notes, the row and the details say so.
    assert!(!render(&app, 100, 30).contains('✎'));
    app.notes.insert(key);
    let screen = render(&app, 100, 30);
    let row = screen.lines().find(|l| l.contains("Standup")).unwrap();
    assert!(row.contains('✎'), "{row}");
    enter(&mut app);
    let screen = render(&app, 100, 30);
    assert!(screen.contains("✎ your notes   N opens them"), "{screen}");
    // N from the details panel too.
    press(&mut app, "N");
    assert!(matches!(
        app.take_effects().last(),
        Some(Effect::EditNotes { .. })
    ));
}

#[test]
fn the_keys_are_listed() {
    let mut fake = day();
    let mut app = started(&mut fake);
    press(&mut app, "?");
    let help = render(&app, 100, 60);
    assert!(
        help.contains("move: ↑/↓ 15 minutes, ←/→ a day, Enter saves"),
        "{help}"
    );
    assert!(help.contains("notes: the meeting's notes in your editor (✎)"));
    assert!(help.contains("decline asks for a note for the organizer"));
}
