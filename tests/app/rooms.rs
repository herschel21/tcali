//! Meeting rooms: learned from events and room calendars, booked from the
//! form's Location, checked for being free.

use super::*;
use tcali::model::{Attendee, EventPayload};

const CONF_A: &str = "c_conf-a@resource.calendar.google.com";
const ZEN: &str = "c_zen@resource.calendar.google.com";
const BOARD: &str = "c_board@resource.calendar.google.com";

fn room(email: &str, name: &str, status: &str) -> Attendee {
    Attendee {
        email: email.into(),
        display_name: Some(name.into()),
        resource: true,
        response_status: status.into(),
        ..Default::default()
    }
}

/// Today: "Design review" 11:00–12:00 in Conf A (booked).
fn room_fake() -> Fake {
    let mut fake = Fake::with_events();
    let mut ev = timed("r", "Design review", today(), (11, 0), (12, 0));
    ev.location = Some("BLR-3F-Conf A (8)".into());
    ev.attendees = vec![
        Attendee {
            email: "sam@example.com".into(),
            ..Default::default()
        },
        room(CONF_A, "BLR-3F-Conf A (8)", "accepted"),
    ];
    fake.events.push(ev);
    // Zen Room was on a meeting last year (the history).
    let mut old = timed(
        "o",
        "Offsite",
        today() - Duration::days(200),
        (10, 0),
        (11, 0),
    );
    old.attendees = vec![room(ZEN, "BLR-2F-Zen Room (4)", "accepted")];
    fake.events.push(old);
    // Board Room added in Google Calendar ("Browse resources").
    fake.others.push((
        CalendarInfo {
            id: BOARD.into(),
            summary: "BLR-5F-Board Room (12)".into(),
            access_role: "freeBusyReader".into(),
            ..Default::default()
        },
        vec![],
    ));
    fake
}

fn tab_to(app: &mut App, field: FormField) {
    for _ in 0..20 {
        if form(app).focus == field {
            return;
        }
        app.handle_key(key(KeyCode::Tab));
    }
    panic!("never reached {field:?}");
}

/// Save; the payload (room checks are run first).
fn saved(app: &mut App, fake: &mut Fake) -> (Option<String>, EventPayload) {
    drive(app, fake);
    ctrl(app, 's');
    let jobs: Vec<Job> = user_jobs(app)
        .into_iter()
        .filter(|j| !matches!(j, Job::RoomBusy { .. }))
        .collect();
    match &jobs[..] {
        [Job::Save { id, payload }] => (id.clone(), payload.clone()),
        other => panic!("{other:?}"),
    }
}

fn select(app: &mut App, title: &str) {
    app.select_day(today());
    for _ in 0..20 {
        if app.selected_row().is_some_and(|r| r.summary == title) {
            return;
        }
        press(app, "j");
    }
    panic!("no {title}");
}

fn day_at(h: u32, m: u32) -> chrono::NaiveDateTime {
    today().and_hms_opt(h, m, 0).unwrap()
}

#[test]
fn rooms_are_learned_and_kept() {
    let mut fake = room_fake();
    let mut app = started(&mut fake);
    let names: Vec<&str> = app.rooms.0.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "BLR-2F-Zen Room (4)",
            "BLR-3F-Conf A (8)",
            "BLR-5F-Board Room (12)"
        ],
        "from the history, today's event and the calendar list"
    );
    // The event that taught Conf A is deleted: the room stays, also in
    // the saved copy.
    fake.events.retain(|e| e.id != "r");
    app.refresh();
    drive(&mut app, &mut fake);
    assert!(app.rooms.get(CONF_A).is_some());
    let saved = app.take_cache().expect("saved after the refresh");
    assert_eq!(saved.rooms.len(), 3);
    let mut fresh = new_app();
    fresh.load_cache(saved);
    assert_eq!(fresh.rooms, app.rooms);
}

#[test]
fn room_calendars_are_rooms() {
    let mut app = new_app();
    app.set_calendars(vec![
        primary_cal(),
        CalendarInfo {
            id: BOARD.into(),
            summary: "BLR-5F-Board Room (12)".into(),
            access_role: "freeBusyReader".into(),
            ..Default::default()
        },
    ]);
    assert_eq!(app.rooms.label(BOARD), "BLR-5F-Board Room (12)");
    assert_eq!(app.rooms.len(), 1, "not the main calendar");
}

#[test]
fn book_a_room_from_location() {
    let mut fake = room_fake();
    // Board Room is taken 14:00–15:00; Conf A has a 15:00 meeting.
    fake.people
        .push((BOARD.into(), vec![(day_at(14, 0), day_at(15, 0))]));
    fake.people
        .push((CONF_A.into(), vec![(day_at(15, 0), day_at(16, 0))]));
    fake.people.push((ZEN.into(), vec![]));
    let mut app = started(&mut fake);
    press(&mut app, "nPlanning");
    let day = today().format("%Y-%m-%d");
    set_form(
        &mut app,
        "Planning",
        &format!("{day} 14:00"),
        &format!("{day} 15:00"),
    );
    tab_to(&mut app, FormField::Location);
    assert!(ui::key_hints(&app).contains(&("type", "a room's name to book it")));
    press(&mut app, "room");
    // Asked Google about the known rooms for that day, once.
    let asked: Vec<Job> = app.take_jobs();
    assert!(
        matches!(&asked[..], [Job::RoomBusy { ids, day: d }] if ids.len() == 3 && *d == today()),
        "{asked:?}"
    );
    for j in asked {
        let r = execute(&mut fake, j);
        app.apply(r);
    }
    let screen = render(&app, 100, 34);
    let line = |name: &str| {
        screen
            .lines()
            .find(|l| l.contains(name))
            .unwrap_or_else(|| panic!("{name} missing in\n{screen}"))
            .to_string()
    };
    assert!(line("Board Room").contains("⚠ booked"));
    assert!(line("Zen Room").contains("free"));
    assert!(
        !app.room_suggestions(form(&app))
            .iter()
            .any(|r| r.email == CONF_A),
        "no 'room' in its name"
    );
    assert!(ui::key_hints(&app).contains(&("Tab/Enter", "book it")));

    // Pick the Board Room (second, by name: BLR-2F-Zen, BLR-5F-Board).
    app.handle_key(key(KeyCode::Down));
    app.handle_key(key(KeyCode::Enter));
    let f = form(&app);
    assert_eq!(f.room.as_deref(), Some(BOARD));
    assert_eq!(f.location.value, "BLR-5F-Board Room (12)");
    assert!(app.room_suggestions(f).is_empty(), "list closed");
    let screen = render(&app, 100, 34);
    assert!(
        screen.contains("⚠ room BLR-5F-Board Room (12) is booked then"),
        "{screen}"
    );
    assert!(screen.contains("⚠ BLR-5F-Board Room (12) is booked then"));

    // Conf A instead: free at 14:00.
    for _ in 0.."BLR-5F-Board Room (12)".len() {
        app.handle_key(key(KeyCode::Backspace));
    }
    assert_eq!(form(&app).room, None, "emptied: no room");
    press(&mut app, "conf");
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(form(&app).room.as_deref(), Some(CONF_A));
    assert!(render(&app, 100, 34).contains("room BLR-3F-Conf A (8) ✓ free"));
    let (id, p) = saved(&mut app, &mut fake);
    assert_eq!(id, None);
    assert_eq!(p.room, Some(Some(CONF_A.to_string())));
    assert_eq!(p.location.as_deref(), Some("BLR-3F-Conf A (8)"));
    let body = tcali::calendar::event_body(&p, false).unwrap();
    assert_eq!(
        body["attendees"],
        serde_json::json!([{"email": CONF_A, "resource": true}])
    );
}

#[test]
fn editing_keeps_or_changes_the_room() {
    let mut fake = room_fake();
    // Conf A is busy exactly for the event itself.
    fake.people
        .push((CONF_A.into(), vec![(day_at(11, 0), day_at(12, 0))]));
    let mut app = started(&mut fake);
    select(&mut app, "Design review");
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    let f = form(&app);
    assert_eq!(f.room.as_deref(), Some(CONF_A));
    drive(&mut app, &mut fake); // the room check, asked on opening
    let screen = render(&app, 100, 34);
    assert!(
        !screen.contains("booked then"),
        "its own booking:\n{screen}"
    );
    assert!(screen.contains("room BLR-3F-Conf A (8) ✓ free"), "{screen}");
    let (id, p) = saved(&mut app, &mut fake);
    assert_eq!(id.as_deref(), Some("r"));
    assert_eq!(p.room, None, "unchanged: the rooms are left alone");

    // Clear Location: the room goes too.
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    tab_to(&mut app, FormField::Location);
    ctrl(&mut app, 'u');
    assert_eq!(form(&app).room, None);
    let (_, p) = saved(&mut app, &mut fake);
    assert_eq!(p.room, Some(None));
    assert_eq!(p.location.as_deref(), Some(""));
}

#[test]
fn details_show_the_room_and_its_answer() {
    let mut fake = room_fake();
    let mut ev = timed("d", "Sync", today(), (16, 0), (17, 0));
    ev.attendees = vec![room(ZEN, "BLR-2F-Zen Room (4)", "declined")];
    fake.events.push(ev);
    let mut app = started(&mut fake);
    select(&mut app, "Design review");
    enter(&mut app);
    let screen = render(&app, 100, 34);
    assert!(
        screen.contains("Room      BLR-3F-Conf A (8)  ✓ booked"),
        "{screen}"
    );
    app.handle_key(key(KeyCode::Esc));
    select(&mut app, "Sync");
    enter(&mut app);
    assert!(render(&app, 100, 34).contains("BLR-2F-Zen Room (4)  ✗ declined"));
}

#[test]
fn a_copy_books_the_same_room() {
    let mut fake = room_fake();
    let mut app = started(&mut fake);
    select(&mut app, "Design review");
    press(&mut app, "D");
    assert_eq!(form(&app).room.as_deref(), Some(CONF_A));
    assert!(
        app.take_jobs()
            .iter()
            .any(|j| matches!(j, Job::RoomBusy { day, .. } if *day == today())),
        "is the room free? asked on opening"
    );
    press(&mut app, "tomorrow 3pm");
    let (id, p) = saved(&mut app, &mut fake);
    assert_eq!(id, None);
    assert_eq!(p.room, Some(Some(CONF_A.to_string())));
    let body = tcali::calendar::event_body(&p, false).unwrap();
    assert_eq!(
        body["attendees"],
        serde_json::json!([
            {"email": "sam@example.com"},
            {"email": CONF_A, "resource": true}
        ])
    );
}

#[test]
fn no_rooms_no_list() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    assert!(app.rooms.is_empty());
    press(&mut app, "nTea");
    tab_to(&mut app, FormField::Location);
    press(&mut app, "Cafe");
    assert!(app.take_jobs().is_empty(), "no rooms: nothing to ask");
    assert!(!ui::key_hints(&app).contains(&("type", "a room's name to book it")));
    let (_, p) = saved(&mut app, &mut fake);
    assert_eq!(p.room, None);
    assert_eq!(p.location.as_deref(), Some("Cafe"));
}
