//! Optional guests, and following up a meeting with the same people (`F`).

use super::*;
use tcali::model::{Attendee, EventPayload};

const CONF: &str = "c_conf@resource.calendar.google.com";

fn guest(email: &str, optional: bool) -> Attendee {
    Attendee {
        email: email.into(),
        optional,
        ..Default::default()
    }
}

/// Today 11:00–12:00 "Design review": Sam, Priya (optional), room Conf,
/// with Meet. Sam is busy 14:00–16:00.
fn review_fake() -> Fake {
    let mut fake = Fake::with_events();
    let mut ev = timed("r", "Design review", today(), (11, 0), (12, 0));
    ev.hangout_link = Some("https://meet.google.com/abc-defg-hij".into());
    ev.attendees = vec![
        Attendee {
            email: "me@example.com".into(),
            is_self: true,
            ..Default::default()
        },
        guest("sam@example.com", false),
        guest("priya@example.com", true),
        Attendee {
            email: CONF.into(),
            display_name: Some("Conf (8)".into()),
            resource: true,
            ..Default::default()
        },
    ];
    fake.events.push(ev);
    let at = |h| today().and_hms_opt(h, 0, 0).unwrap();
    fake.people
        .push(("sam@example.com".into(), vec![(at(14), at(16))]));
    fake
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

fn tab_to(app: &mut App, field: FormField) {
    for _ in 0..20 {
        if form(app).focus == field {
            return;
        }
        app.handle_key(key(KeyCode::Tab));
    }
    panic!("never reached {field:?}");
}

#[test]
fn mark_a_guest_optional() {
    let mut fake = Fake::with_events();
    let mut app = started(&mut fake);
    press(&mut app, "nSync");
    tab_to(&mut app, FormField::Guests);
    press(&mut app, "sam@example.com,ana@example.com,");
    app.handle_key(key(KeyCode::Left)); // Ana
    assert!(ui::key_hints(&app).contains(&("o", "optional")));
    press(&mut app, "o");
    assert!(render(&app, 100, 34).contains("ana@example.com (optional)"));
    press(&mut app, "o");
    assert!(
        !render(&app, 100, 34).contains("ana@example.com (optional)"),
        "o again: required"
    );
    press(&mut app, "o");
    let (_, p) = saved(&mut app, &mut fake);
    assert_eq!(
        p.guests,
        Some(vec!["sam@example.com".into(), "ana@example.com".into()])
    );
    assert_eq!(p.optional, ["ana@example.com"]);
    let body = tcali::calendar::event_body(&p, false).unwrap();
    assert_eq!(
        body["attendees"],
        serde_json::json!([
            {"email": "sam@example.com"},
            {"email": "ana@example.com", "optional": true}
        ])
    );
}

#[test]
fn optional_guests_in_edits_and_details() {
    let mut fake = review_fake();
    let mut app = started(&mut fake);
    select(&mut app, "Design review");
    enter(&mut app);
    let screen = render(&app, 100, 40);
    let priya = screen
        .lines()
        .find(|l| l.contains("priya@example.com"))
        .unwrap_or_else(|| panic!("{screen}"));
    assert!(priya.contains("optional"), "{priya}");
    app.handle_key(key(KeyCode::Esc));

    press(&mut app, "e");
    drive(&mut app, &mut fake);
    assert!(form(&app).guests.is_optional("priya@example.com"));
    let (_, p) = saved(&mut app, &mut fake);
    assert_eq!(p.guests, None, "nothing changed: guests left alone");

    // Priya becomes required: the guest list is sent, nobody optional.
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    tab_to(&mut app, FormField::Guests);
    app.handle_key(key(KeyCode::Left));
    assert_eq!(
        form(&app).guests.chosen[form(&app).guests.sel.unwrap()],
        "priya@example.com"
    );
    press(&mut app, "o");
    let (_, p) = saved(&mut app, &mut fake);
    assert!(p.guests.is_some());
    assert!(p.optional.is_empty());
}

#[test]
fn follow_up_finds_a_time_and_books_it() {
    let mut fake = review_fake();
    let mut app = started(&mut fake);
    select(&mut app, "Design review");
    press(&mut app, "F");
    assert!(
        app.status
            .starts_with("Follow-up to \"Design review\": times that suit you and 1 person"),
        "{}",
        app.status
    );
    // Only Sam is checked: Priya is optional.
    let asked: Vec<Job> = user_jobs(&mut app);
    assert!(
        matches!(&asked[..], [Job::FreeBusy { ids, .. }] if ids == &["sam@example.com".to_string()]),
        "{asked:?}"
    );
    for j in asked {
        let r = execute(&mut fake, j);
        app.apply(r);
    }
    let Some(Modal::Free(st)) = &app.modal else {
        panic!("no free time")
    };
    assert_eq!(st.minutes(), 60, "as long as the meeting");
    let at = |h| today().and_hms_opt(h, 0, 0).unwrap();
    let slots = app.free_slots_for(st);
    assert_eq!(slots[0].start, at(12), "after the meeting");
    assert_eq!(slots[0].end, at(14), "until Sam is busy");
    assert_eq!(slots[1].start, at(16));
    assert!(render(&app, 100, 34).contains(" Follow-up: Design review "));

    // Book the first: a follow-up with the same people, room and Meet.
    enter(&mut app);
    let f = form(&app);
    assert_eq!(f.title.value, "Follow-up: Design review");
    assert_eq!(f.parsed_start(), Some(at(12)));
    assert_eq!(f.parsed_end(), Some(at(13)));
    assert_eq!(f.room.as_deref(), Some(CONF));
    assert!(f.meet);
    let (id, p) = saved(&mut app, &mut fake);
    assert_eq!(id, None);
    assert_eq!(
        p.guests,
        Some(vec!["sam@example.com".into(), "priya@example.com".into()])
    );
    assert_eq!(p.optional, ["priya@example.com"]);
    assert_eq!(p.room, Some(Some(CONF.to_string())));
    assert!(p.add_meet);
}

#[test]
fn follow_up_from_details_and_with_nothing_selected() {
    let mut fake = review_fake();
    let mut app = started(&mut fake);
    select(&mut app, "Design review");
    enter(&mut app);
    assert!(ui::key_hints(&app).contains(&("F", "follow-up")));
    press(&mut app, "F");
    assert!(matches!(&app.modal, Some(Modal::Free(st)) if st.follow_up.is_some()));
    app.handle_key(key(KeyCode::Esc));
    app.select_day(today() - Duration::days(3));
    press(&mut app, "F");
    assert!(app.modal.is_none());
    assert_eq!(app.status, "Select a meeting to follow up first.");
}

#[test]
fn removing_someone_forgets_they_were_optional() {
    let mut input = tcali::app::PeopleInput::from_emails(&["ana@example.com".to_string()]);
    input.handle(key(KeyCode::Left));
    input.handle(key(KeyCode::Char('o')));
    assert!(input.is_optional("ana@example.com"));
    input.handle(key(KeyCode::Backspace));
    assert!(input.chosen.is_empty());
    input.choose(vec!["ana@example.com".into()]);
    assert!(
        !input.is_optional("ana@example.com"),
        "added again: required"
    );
}

#[test]
fn you_go_on_your_own_events_guest_list() {
    // On your main calendar, you organize: your address goes with the save.
    // (The review lists you, so TCALI knows your address.)
    let mut fake = review_fake();
    fake.others = multi_fake().others;
    let mut app = started(&mut fake);
    assert_eq!(app.my_email().as_deref(), Some("me@example.com"));
    press(&mut app, "nSync");
    tab_to(&mut app, FormField::Guests);
    press(&mut app, "b@example.com,");
    let (_, p) = saved(&mut app, &mut fake);
    assert_eq!(p.me.as_deref(), Some("me@example.com"));

    // On a team calendar, the calendar organizes it.
    press(&mut app, "nSync");
    tab_to(&mut app, FormField::Calendar);
    app.handle_key(key(KeyCode::Right));
    assert_ne!(form(&app).calendar_id(), "primary");
    let (_, p) = saved(&mut app, &mut fake);
    assert_eq!(p.me, None);
}
