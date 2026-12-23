//! Google's special events: out of office, focus time, working location.

use super::*;
use tcali::calendar::event_body;
use tcali::model::{EventPayload, Kind};

fn saved(app: &mut App) -> EventPayload {
    ctrl(app, 's');
    let jobs: Vec<Job> = user_jobs(app)
        .into_iter()
        .filter(|j| !matches!(j, Job::RoomBusy { .. }))
        .collect();
    match &jobs[..] {
        [Job::Save { payload, .. }] => payload.clone(),
        other => panic!("{other:?}"),
    }
}

fn to_kind(app: &mut App, kind: Kind) {
    for _ in 0..20 {
        if form(app).focus == FormField::Kind {
            break;
        }
        app.handle_key(key(KeyCode::Tab));
    }
    assert_eq!(form(app).focus, FormField::Kind);
    for _ in 0..Kind::CHOICES.len() {
        if form(app).kind == kind {
            return;
        }
        app.handle_key(key(KeyCode::Right));
    }
    panic!("no {kind:?}");
}

#[test]
fn out_of_office_for_a_day() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    press(&mut app, "nHoliday");
    to_kind(&mut app, Kind::OutOfOffice);
    assert!(ui::key_hints(&app).contains(&("←/→", "out of office, focus, working location")));
    let screen = render(&app, 100, 34);
    assert!(
        screen.contains("‹ Out of office ›  declines clashing invites"),
        "{screen}"
    );
    // Only the fields Google allows: Tab skips guests, Meet and the rest.
    let mut seen = vec![];
    for _ in 0..8 {
        app.handle_key(key(KeyCode::Tab));
        seen.push(form(&app).focus);
    }
    for gone in [
        FormField::Guests,
        FormField::Meet,
        FormField::Location,
        FormField::Reminder,
        FormField::Color,
    ] {
        assert!(!seen.contains(&gone), "{gone:?} in {seen:?}");
    }
    assert!(seen.contains(&FormField::Description));
    form_mut(&mut app).all_day = true;
    set_form(&mut app, "Holiday", "fri", "fri");
    let p = saved(&mut app);
    assert_eq!(p.kind, Kind::OutOfOffice);
    let fri = today() + Duration::days(3);
    assert!(!p.all_day, "Google needs times: midnight to midnight");
    assert_eq!(p.start, fri.and_hms_opt(0, 0, 0).unwrap());
    assert_eq!(
        p.end,
        (fri + Duration::days(1)).and_hms_opt(0, 0, 0).unwrap()
    );
    let body = event_body(&p, false).unwrap();
    assert_eq!(body["eventType"], "outOfOffice");
    assert_eq!(
        body["outOfOfficeProperties"]["autoDeclineMode"],
        "declineOnlyNewConflictingInvitations"
    );
    assert!(body.get("attendees").is_none() && body.get("conferenceData").is_none());
}

#[test]
fn focus_time_drops_guests_and_meet_and_says_so() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    press(&mut app, "nDeep work");
    form_mut(&mut app).meet = true;
    for _ in 0..20 {
        if form(&app).focus == FormField::Guests {
            break;
        }
        app.handle_key(key(KeyCode::Tab));
    }
    press(&mut app, "sam@example.com,");
    app.handle_key(key(KeyCode::BackTab));
    to_kind(&mut app, Kind::FocusTime);
    let screen = render(&app, 100, 34);
    assert!(
        screen.contains("Focus time: guests and Meet will be left off."),
        "{screen}"
    );
    let p = saved(&mut app);
    assert_eq!(p.kind, Kind::FocusTime);
    assert_eq!(p.guests, None);
    assert!(!p.add_meet);
    let body = event_body(&p, false).unwrap();
    assert_eq!(body["eventType"], "focusTime");
    assert_eq!(body["focusTimeProperties"]["chatStatus"], "doNotDisturb");
}

#[test]
fn working_locations() {
    for (kind, place, props) in [
        (
            Kind::Home,
            "",
            serde_json::json!({"type": "homeOffice", "homeOffice": {}}),
        ),
        (
            Kind::Office,
            "Building 4",
            serde_json::json!({"type": "officeLocation", "officeLocation": {"label": "Building 4"}}),
        ),
        (
            Kind::Elsewhere,
            "Café",
            serde_json::json!({"type": "customLocation", "customLocation": {"label": "Café"}}),
        ),
    ] {
        let mut fake = Fake::with_events();
        let mut app = started(&mut fake);
        press(&mut app, "nWhere");
        to_kind(&mut app, kind);
        app.handle_key(key(KeyCode::Tab));
        let mut steps = 0;
        while form(&app).focus != FormField::Location && steps < 10 {
            app.handle_key(key(KeyCode::Tab));
            steps += 1;
        }
        if kind == Kind::Home {
            assert_ne!(form(&app).focus, FormField::Location, "home needs no place");
        } else {
            assert_eq!(form(&app).focus, FormField::Location);
            press(&mut app, place);
        }
        let p = saved(&mut app);
        let body = event_body(&p, false).unwrap();
        assert_eq!(body["eventType"], "workingLocation", "{kind:?}");
        assert_eq!(body["workingLocationProperties"], props, "{kind:?}");
        assert_eq!(body["transparency"], "transparent");
        assert!(body.get("location").is_none());
    }
}

#[test]
fn kind_only_for_new_events_on_the_main_calendar() {
    let mut fake = multi_fake();
    let mut app = started(&mut fake);
    press(&mut app, "nX");
    assert!(form(&app).kind_choosable());
    to_kind(&mut app, Kind::FocusTime);
    // Another calendar: Google keeps special events on the main one.
    app.handle_key(key(KeyCode::BackTab));
    app.handle_key(key(KeyCode::BackTab));
    assert_eq!(form(&app).focus, FormField::Calendar);
    app.handle_key(key(KeyCode::Right));
    assert!(!form(&app).kind_choosable());
    ctrl(&mut app, 's');
    assert_eq!(
        form(&app).error,
        "Focus time goes in your main calendar: choose it under Calendar."
    );
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Esc));

    // Editing an ordinary event: no Kind line.
    app.select_day(today());
    while app.selected_row().is_some_and(|r| r.summary != "Standup") {
        press(&mut app, "j");
    }
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    assert!(!form(&app).kind_choosable());
    assert!(!render(&app, 100, 34).contains(" Kind "));
}

fn special(id: &str, title: &str, kind: &str, props: serde_json::Value) -> Event {
    let mut ev = timed(id, title, today(), (14, 0), (16, 0));
    ev.event_type = Some(kind.into());
    if kind == "workingLocation" {
        ev = all_day(id, title, today());
        ev.event_type = Some(kind.into());
        ev.working_location = Some(props);
        ev.transparency = Some("transparent".into());
    }
    ev
}

#[test]
fn special_events_in_the_list_details_and_edits() {
    let mut fake = Fake::with_events();
    fake.events.push(special(
        "ooo",
        "Away",
        "outOfOffice",
        serde_json::Value::Null,
    ));
    fake.events.push(special(
        "wl",
        "Office",
        "workingLocation",
        serde_json::json!({"type": "officeLocation", "officeLocation": {"label": "Building 4"}}),
    ));
    let mut app = started(&mut fake);
    app.select_day(today());
    let screen = render(&app, 120, 40);
    let line = |t: &str| {
        screen
            .lines()
            .find(|l| l.contains(t))
            .unwrap_or_else(|| panic!("{t}\n{screen}"))
            .to_string()
    };
    assert!(line("Away").contains("away"), "{}", line("Away"));
    assert!(line("Office").contains("office"), "{}", line("Office"));

    while app.selected_row().is_some_and(|r| r.summary != "Office") {
        press(&mut app, "j");
    }
    enter(&mut app);
    let screen = render(&app, 100, 40);
    assert!(
        screen.contains("Working from the office: Building 4"),
        "{screen}"
    );
    app.handle_key(key(KeyCode::Esc));

    // Edit: the kind stays, the place goes in its own field.
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    let f = form(&app);
    assert_eq!(f.kind, Kind::Office);
    assert!(!f.kind_choosable());
    assert_eq!(f.location.value, "Building 4");
    assert!(render(&app, 100, 34).contains("Kind      Working from the office"));
    for _ in 0..20 {
        if form(&app).focus == FormField::Location {
            break;
        }
        app.handle_key(key(KeyCode::Tab));
    }
    ctrl(&mut app, 'u');
    press(&mut app, "Building 7");
    let p = saved(&mut app);
    let body = event_body(&p, true).unwrap();
    assert!(body.get("eventType").is_none(), "Google can't change it");
    assert_eq!(
        body["workingLocationProperties"],
        serde_json::json!({"type": "officeLocation", "officeLocation": {"label": "Building 7"}})
    );
    assert!(body.get("location").is_none());
}

#[test]
fn free_time_and_clashes_ignore_working_locations() {
    let mut fake = Fake::with_events();
    fake.events.push(special(
        "wl",
        "Home",
        "workingLocation",
        serde_json::json!({"type": "homeOffice", "homeOffice": {}}),
    ));
    let app = started(&mut fake);
    let row = app.rows().iter().find(|r| r.summary == "Home").unwrap();
    assert!(!app.row_clashes(row));
}

#[test]
fn kinds_read_back_from_google() {
    let wl = |props: serde_json::Value| special("x", "x", "workingLocation", props);
    let cases = [
        (
            special("x", "x", "outOfOffice", serde_json::Value::Null),
            Kind::OutOfOffice,
            None,
        ),
        (
            special("x", "x", "focusTime", serde_json::Value::Null),
            Kind::FocusTime,
            None,
        ),
        (
            wl(serde_json::json!({"type": "homeOffice", "homeOffice": {}})),
            Kind::Home,
            None,
        ),
        (
            wl(serde_json::json!({"type": "officeLocation", "officeLocation": {"label": "B4"}})),
            Kind::Office,
            Some("B4"),
        ),
        (
            wl(serde_json::json!({"type": "customLocation", "customLocation": {"label": "Café"}})),
            Kind::Elsewhere,
            Some("Café"),
        ),
        (timed("x", "x", today(), (9, 0), (10, 0)), Kind::Event, None),
    ];
    for (ev, kind, place) in cases {
        assert_eq!(ev.kind(), kind);
        assert_eq!(ev.working_place().as_deref(), place, "{kind:?}");
    }
    assert_eq!(Kind::Home.tag(), "home");
}
