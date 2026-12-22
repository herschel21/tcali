//! Picking guests and free-time people by name.

use super::*;
use tcali::app::{Effect, PeopleInput, TextInput};
use tcali::model::Attendee;

fn guest(email: &str, name: Option<&str>) -> Attendee {
    Attendee {
        email: email.into(),
        display_name: name.map(str::to_string),
        response_status: "accepted".into(),
        ..Default::default()
    }
}

/// Today: a meeting with Priya and Sam (and you); tomorrow, Priya again.
fn people_fake() -> Fake {
    let mut fake = Fake::with_events();
    let mut review = timed("r", "Review", today(), (14, 0), (15, 0));
    review.attendees = vec![
        Attendee {
            email: "me@example.com".into(),
            is_self: true,
            ..Default::default()
        },
        guest("priya@example.com", Some("Priya Sharma")),
        guest("sam.patel@example.com", Some("Sam Patel")),
        Attendee {
            resource: true,
            ..guest("room-4@resource.calendar.google.com", Some("Room 4"))
        },
    ];
    let mut sync = timed("y", "Sync", today() + Duration::days(1), (10, 0), (10, 30));
    sync.attendees = vec![guest("priya@example.com", None)];
    fake.events.extend([review, sync]);
    fake
}

#[test]
fn guests_are_picked_by_name() {
    let mut fake = people_fake();
    let mut app = started(&mut fake);
    press(&mut app, "nPlanning");
    while form(&app).focus != FormField::Guests {
        app.handle_key(key(KeyCode::Tab));
    }
    assert!(render(&app, 100, 30).contains("type a name or an email"));

    press(&mut app, "pri");
    let screen = render(&app, 100, 30);
    assert!(
        screen.contains("▸ Priya Sharma  priya@example.com  · 2 events"),
        "{screen}"
    );
    assert!(!screen.contains("Room 4"), "rooms aren't people");
    assert!(ui::key_hints(&app).contains(&("Tab/Enter", "add")));
    enter(&mut app); // adds Priya; doesn't save
    assert!(matches!(app.modal, Some(Modal::Form(_))));
    assert_eq!(form(&app).guests.emails(), ["priya@example.com"]);
    assert!(form(&app).notify, "a new event emails its guests");
    assert!(render(&app, 100, 30).contains("Priya Sharma, "));

    // A word of the name, ↓ to the next match, Tab adds it.
    press(&mut app, "pa");
    let found = app.suggestions(&form(&app).guests);
    assert_eq!(
        found.iter().flat_map(|s| s.emails()).collect::<Vec<_>>(),
        ["sam.patel@example.com", "pa@example.com"],
        "Sam, then a guess on your domain"
    );
    app.handle_key(key(KeyCode::Down));
    assert!(render(&app, 100, 30).contains("▸ pa@example.com  not met yet · your domain"));
    // The highlight fills the row, up to the box's right edge.
    let mut term = Terminal::new(TestBackend::new(100, 30)).unwrap();
    term.draw(|f| ui::draw(f, &app)).unwrap();
    let buf = term.backend().buffer();
    let (x, y) = (0..30u16)
        .flat_map(|y| (0..99u16).map(move |x| (x, y)))
        .find(|&(x, y)| buf[(x, y)].symbol() == "▸")
        .expect("the highlighted row");
    let edge = (x..100)
        .find(|&e| buf[(e, y)].symbol() == "│")
        .expect("the box's edge");
    assert!(
        (x..edge).all(|c| buf[(c, y)].bg == ui::ACCENT),
        "highlighted to the edge"
    );
    app.handle_key(key(KeyCode::Up));
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(
        form(&app).guests.emails(),
        ["priya@example.com", "sam.patel@example.com"]
    );
    assert_eq!(
        form(&app).focus,
        FormField::Guests,
        "Tab added, didn't move on"
    );

    // Backspace at the start takes the last person off, whole.
    app.handle_key(key(KeyCode::Backspace));
    assert_eq!(form(&app).guests.emails(), ["priya@example.com"]);

    // Esc hides the list (the form stays); a full address still works.
    press(&mut app, "s");
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(app.modal, Some(Modal::Form(_))));
    assert!(app.suggestions(&form(&app).guests).is_empty());
    app.handle_key(key(KeyCode::Backspace));
    press(&mut app, "lee@other.org, ");
    assert_eq!(
        form(&app).guests.emails(),
        ["priya@example.com", "lee@other.org"]
    );
    ctrl(&mut app, 's');
    let jobs = user_jobs(&mut app);
    let [Job::Save { payload, .. }] = &jobs[..] else {
        panic!("{jobs:?}")
    };
    assert_eq!(
        payload.guests,
        Some(vec!["priya@example.com".into(), "lee@other.org".into()])
    );
    assert!(payload.notify);
}

#[test]
fn groups_from_settings_add_everyone() {
    let mut fake = people_fake();
    let mut app = started(&mut fake);
    let (s, problems) =
        tcali::settings::parse("[groups]\ndesign = \"priya@example.com, alex@example.com\"\n");
    assert!(problems.is_empty());
    app.apply_settings(&s);
    press(&mut app, "n");
    while form(&app).focus != FormField::Guests {
        app.handle_key(key(KeyCode::Tab));
    }
    press(&mut app, "des");
    let screen = render(&app, 120, 30);
    assert!(
        screen.contains("▸ design  group · 2 people: Priya Sharma, alex@"),
        "{screen}"
    );
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(
        form(&app).guests.emails(),
        ["priya@example.com", "alex@example.com"]
    );
}

#[test]
fn editing_shows_guests_by_name() {
    let mut fake = people_fake();
    let mut app = started(&mut fake);
    app.select_day(today());
    while app.selected_row().is_some_and(|r| r.summary != "Review") {
        press(&mut app, "j");
    }
    press(&mut app, "e");
    drive(&mut app, &mut fake);
    assert_eq!(
        form(&app).guests.emails(),
        ["priya@example.com", "sam.patel@example.com"]
    );
    let screen = render(&app, 100, 30);
    assert!(
        screen.contains("Priya Sharma, Sam Patel  "),
        "no comma after the last name: {screen}"
    );
    while form(&app).focus != FormField::Guests {
        app.handle_key(key(KeyCode::Tab));
    }
    assert!(
        render(&app, 100, 30).contains("Priya Sharma, Sam Patel, "),
        "one to add more after"
    );
}

#[test]
fn free_time_with_people_by_name() {
    let mut fake = people_fake();
    let mut app = started(&mut fake);
    press(&mut app, "f");
    app.handle_key(key(KeyCode::Tab));
    press(&mut app, "sam");
    assert!(render(&app, 100, 30).contains("Sam Patel  sam.patel@example.com"));
    enter(&mut app); // adds Sam; doesn't look up yet
    assert!(user_jobs(&mut app).is_empty());
    enter(&mut app); // now: check their calendar
    let jobs = user_jobs(&mut app);
    assert!(
        matches!(&jobs[..], [Job::FreeBusy { ids, .. }] if ids == &["sam.patel@example.com".to_string()]),
        "{jobs:?}"
    );
}

/// Run jobs to the end, keeping them (to see what was asked).
fn drive_log(app: &mut App, fake: &mut Fake) -> Vec<Job> {
    let mut all = Vec::new();
    loop {
        let jobs = app.take_jobs();
        if jobs.is_empty() {
            return all;
        }
        for job in jobs {
            all.push(job.clone());
            let r = execute(fake, job);
            app.apply(r);
        }
    }
}

fn asked_history(jobs: &[Job]) -> usize {
    jobs.iter()
        .filter(|j| matches!(j, Job::LoadPeople { .. }))
        .count()
}

#[test]
fn people_from_a_year_back_are_learned_once_a_day_and_kept() {
    let mut fake = people_fake();
    let mut old = timed(
        "o",
        "Offsite",
        today() - Duration::days(200),
        (10, 0),
        (11, 0),
    );
    old.attendees = vec![guest("olga@example.com", Some("Olga Ivanova"))];
    fake.events.push(old);

    let mut app = new_app();
    app.refresh();
    let jobs = drive_log(&mut app, &mut fake);
    let [Job::LoadPeople { cals, from, to }] = &jobs
        .iter()
        .filter(|j| matches!(j, Job::LoadPeople { .. }))
        .cloned()
        .collect::<Vec<_>>()[..]
    else {
        panic!("{jobs:?}")
    };
    assert_eq!(cals, &["primary".to_string()], "your own calendars");
    assert_eq!((*from, *to), tcali::people::history_window(today()));
    assert!(!app.busy(), "in the background");
    let found = app.suggestions(&PeopleInput {
        text: TextInput::new("olg"),
        ..Default::default()
    });
    assert_eq!(
        found.iter().flat_map(|s| s.emails()).next().as_deref(),
        Some("olga@example.com")
    );

    // Not again today…
    app.refresh();
    assert_eq!(asked_history(&drive_log(&mut app, &mut fake)), 0);
    // …and kept in the saved copy: a new start knows Olga at once.
    let saved = app.take_cache().expect("saved");
    let mut next = new_app();
    next.load_cache(saved.clone());
    assert_eq!(next.person_label("olga@example.com"), "Olga Ivanova");
    next.refresh();
    assert_eq!(
        asked_history(&drive_log(&mut next, &mut fake)),
        0,
        "fetched today"
    );
    // The next day, it is fetched again.
    let mut tomorrow = new_app();
    tomorrow.load_cache(saved);
    tomorrow.tick(today().succ_opt().unwrap().and_hms_opt(9, 0, 0).unwrap());
    tomorrow.refresh();
    assert_eq!(asked_history(&drive_log(&mut tomorrow, &mut fake)), 1);
}

fn guests_field(app: &mut App) {
    while form(app).focus != FormField::Guests {
        app.handle_key(key(KeyCode::Tab));
    }
}

#[test]
fn any_person_can_be_taken_off_and_saved_as_a_group() {
    let mut fake = people_fake();
    let mut app = started(&mut fake);
    press(&mut app, "nSync");
    guests_field(&mut app);
    for name in ["pri", "sam"] {
        press(&mut app, name);
        enter(&mut app);
    }
    press(&mut app, "lee@other.org ");
    assert_eq!(
        form(&app).guests.emails(),
        [
            "priya@example.com",
            "sam.patel@example.com",
            "lee@other.org"
        ]
    );
    assert!(ui::key_hints(&app).contains(&("←", "pick one to remove")));

    // ← from the start of the typing highlights the last person, then
    // the one before; Backspace takes that one off.
    app.handle_key(key(KeyCode::Left));
    app.handle_key(key(KeyCode::Left));
    assert_eq!(form(&app).guests.sel, Some(1));
    assert!(ui::key_hints(&app).contains(&("Backspace", "remove")));
    app.handle_key(key(KeyCode::Backspace));
    assert_eq!(
        form(&app).guests.emails(),
        ["priya@example.com", "lee@other.org"]
    );
    assert_eq!(form(&app).guests.sel, Some(0), "Priya now");
    // Typing goes back to the end; Esc leaves the highlight, not the form.
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(app.modal, Some(Modal::Form(_))));
    assert_eq!(form(&app).guests.sel, None);
    press(&mut app, "sa");
    enter(&mut app);
    assert_eq!(form(&app).guests.emails().len(), 3);

    // Ctrl-G: save them as a group (only name characters are taken).
    ctrl(&mut app, 'g');
    assert!(render(&app, 100, 30).contains("Save 3 people as group:"));
    press(&mut app, "my team!");
    app.handle_key(key(KeyCode::Enter));
    assert!(
        matches!(app.modal, Some(Modal::Form(_))),
        "Enter saved the group, not the event"
    );
    assert_eq!(
        app.take_effects(),
        [Effect::SaveGroup {
            name: "myteam".into(),
            emails: vec![
                "priya@example.com".into(),
                "lee@other.org".into(),
                "sam.patel@example.com".into()
            ]
        }]
    );
    assert!(
        app.status.contains("Saved group \"myteam\" (3 people)"),
        "{}",
        app.status
    );
    // It can be picked at once, in a new event.
    app.handle_key(key(KeyCode::Esc));
    app.handle_key(key(KeyCode::Esc));
    press(&mut app, "n");
    guests_field(&mut app);
    press(&mut app, "myt");
    app.handle_key(key(KeyCode::Tab));
    assert_eq!(form(&app).guests.emails().len(), 3);
    // Esc while naming cancels just the naming.
    ctrl(&mut app, 'g');
    app.handle_key(key(KeyCode::Esc));
    assert!(matches!(app.modal, Some(Modal::Form(_))));
    assert!(form(&app).guests.naming.is_none());
    assert!(app.take_effects().is_empty());
}

#[test]
fn guests_show_by_name_wherever_tcali_knows_it() {
    let mut fake = people_fake();
    let mut app = started(&mut fake);
    // Tomorrow's Sync has Priya without a name; the Review today has it.
    app.select_day(today() + Duration::days(1));
    while app.selected_row().is_some_and(|r| r.summary != "Sync") {
        press(&mut app, "j");
    }
    enter(&mut app);
    let screen = render(&app, 100, 30);
    assert!(screen.contains("Priya Sharma"), "{screen}");
    assert!(!screen.contains("priya@example.com"));

    // Free time: people whose calendars can't be seen, by name.
    app.handle_key(key(KeyCode::Esc));
    press(&mut app, "f");
    app.handle_key(key(KeyCode::Tab));
    press(&mut app, "sam");
    enter(&mut app);
    enter(&mut app);
    drive(&mut app, &mut fake);
    assert!(render(&app, 120, 30).contains("Can't see: Sam Patel ("));
}
