//! Meeting links and the details panel.

use super::*;

// -- meeting links + details panel ---------------------------------------------------

/// A Meet call as the API returns it (fields as in a real events.list item).
fn meet_event() -> Event {
    let json = format!(
        r#"{{
        "id": "m", "summary": "Sprint review", "htmlLink": "https://www.google.com/calendar/event?eid=abc",
        "location": "Room 4",
        "description": "<p>Agenda: <a href=\"https://docs.google.com/d/agenda\">doc</a></p>",
        "hangoutLink": "https://meet.google.com/abc-defg-hij",
        "conferenceData": {{
            "conferenceSolution": {{"name": "Google Meet", "key": {{"type": "hangoutsMeet"}}}},
            "entryPoints": [
                {{"entryPointType": "video", "uri": "https://meet.google.com/abc-defg-hij", "label": "meet.google.com/abc-defg-hij"}},
                {{"entryPointType": "phone", "uri": "tel:+1-555-0100", "label": "+1 555-0100", "pin": "123456789"}},
                {{"entryPointType": "more", "uri": "https://tel.meet/abc-defg-hij?pin=1"}}
            ]
        }},
        "start": {{"dateTime": "{}"}}, "end": {{"dateTime": "{}"}}
    }}"#,
        local_rfc(today(), 11, 0),
        local_rfc(today(), 12, 0)
    );
    serde_json::from_str(&json).unwrap()
}

fn meeting_app() -> App {
    let mut app = new_app();
    let mut zoom = timed("z", "Client call", today(), (14, 0), (15, 0));
    zoom.description =
        Some("Join Zoom Meeting\nhttps://us02web.zoom.us/j/8812345678?pwd=abc".into());
    app.populate(&[
        timed("p", "Focus time", today(), (9, 0), (10, 0)),
        meet_event(),
        zoom,
    ]);
    app
}

#[test]
fn rows_show_the_call_provider() {
    let app = meeting_app();
    let (lines, _) = ui::event_list_lines(&app);
    let calls: Vec<Option<String>> = lines
        .iter()
        .filter_map(|l| match l {
            ListLine::Row { call, .. } => Some(call.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(calls, [None, Some("Meet".into()), Some("Zoom".into())]);
    let screen = render(&app, 100, 30);
    assert!(screen.contains("11:00 – 12:00  Sprint review ▶ Meet"));
    assert!(screen.contains("Client call ▶ Zoom"));
}

#[test]
fn o_joins_the_selected_call() {
    let mut app = meeting_app();
    press(&mut app, "o"); // Focus time: no call
    assert_eq!(app.status, "No meeting link on this event.");
    assert!(app.take_effects().is_empty());
    press(&mut app, "jo");
    assert_eq!(
        app.take_effects(),
        [tcali::app::Effect::OpenUrl(
            "https://meet.google.com/abc-defg-hij".into()
        )]
    );
    assert!(app.status.starts_with("Opening Meet link"));
    press(&mut app, "jo"); // Zoom link found in the description
    assert_eq!(
        app.take_effects(),
        [tcali::app::Effect::OpenUrl(
            "https://us02web.zoom.us/j/8812345678?pwd=abc".into()
        )]
    );
    assert!(
        app.take_jobs().is_empty(),
        "joining never waits on the API worker"
    );
}

#[test]
fn details_panel_shows_everything() {
    let mut app = meeting_app();
    press(&mut app, "j");
    app.handle_key(key(KeyCode::Enter));
    assert!(matches!(app.modal, Some(Modal::Details(_))));
    let screen = render(&app, 110, 34);
    for needle in [
        "Event details",
        "Sprint review",
        "TODAY · Tue, 2026-02-03   11:00 – 12:00",
        "Join      Meet https://meet.google.com/abc-defg-hij",
        "Dial-in   +1 555-0100 · PIN 123456789#",
        "Where     Room 4",
        "Links     https://docs.google.com/d/agenda",
        "Agenda: doc",
    ] {
        assert!(screen.contains(needle), "missing {needle:?} in\n{screen}");
    }
}

#[test]
fn details_panel_keys() {
    use tcali::app::Effect;
    let mut app = meeting_app();
    press(&mut app, "j");
    press(&mut app, "v");
    press(&mut app, "y");
    assert_eq!(
        app.take_effects(),
        [Effect::Copy("https://meet.google.com/abc-defg-hij".into())]
    );
    press(&mut app, "w");
    assert_eq!(
        app.take_effects(),
        [Effect::OpenUrl(
            "https://www.google.com/calendar/event?eid=abc".into()
        )]
    );
    press(&mut app, "o");
    assert_eq!(
        app.take_effects(),
        [Effect::OpenUrl(
            "https://meet.google.com/abc-defg-hij".into()
        )]
    );
    press(&mut app, "jjk"); // scrolling stays inside the panel
    assert!(matches!(app.modal, Some(Modal::Details(_))));
    assert_eq!(app.selected_row().unwrap().summary, "Sprint review");
    press(&mut app, "q");
    assert!(app.modal.is_none());
    assert!(!app.quit, "q closes the panel, it does not quit");

    // e / d from the panel act on that event.
    press(&mut app, "ve");
    assert!(app.modal.is_none());
    assert_eq!(
        app.take_jobs(),
        [Job::LoadForEdit {
            cal: "primary".into(),
            id: "m".into(),
            series: None,
        }]
    );
    press(&mut app, "vd");
    assert!(matches!(&app.modal, Some(Modal::ConfirmDelete(c)) if c.id == "m"));
}

#[test]
fn details_for_a_plain_event() {
    let mut app = meeting_app();
    app.handle_key(key(KeyCode::Enter));
    press(&mut app, "y");
    assert!(app.take_effects().is_empty());
    assert_eq!(app.status, "No meeting link on this event.");
    assert!(render(&app, 100, 30).contains("No meeting link or location."));
    app.handle_key(key(KeyCode::Esc));
    app.select_day(today() - Duration::days(3));
    app.handle_key(key(KeyCode::Enter));
    assert!(app.modal.is_none());
    assert!(app.status.starts_with("No events on this day"));
}

#[test]
fn editing_keeps_the_call() {
    // PATCH bodies never touch conferenceData/hangoutLink, nor location
    // unless it was changed, so an edit made in TCALI cannot drop a call
    // link.
    let mut app = new_app();
    app.new_event();
    set_form(&mut app, "X", "2026-03-01 09:00", "2026-03-01 10:00");
    let p = form(&app).validate().unwrap();
    let body = tcali::calendar::event_body(&p, true).unwrap();
    for k in ["conferenceData", "hangoutLink", "location"] {
        assert!(body.get(k).is_none(), "{k} must not be in a PATCH");
    }
}
