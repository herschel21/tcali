//! The Google status line and failures that must not crash.

use super::*;

// -- Google status + failures ----------------------------------------------------

#[test]
fn google_status_connected_and_disconnected() {
    let app = new_app();
    let screen = render(&app, 120, 30);
    assert!(screen.contains("Google: Connected"));
    assert!(!screen.contains("not connected"));
    let app = App::new(today(), Box::new(|| AuthState::Disconnected));
    assert!(render(&app, 120, 30).contains("Google: not connected"));
}

#[test]
fn auth_failure_does_not_crash() {
    let state = Rc::new(Cell::new(AuthState::Connected));
    let probe = state.clone();
    let mut app = App::new(today(), Box::new(move || probe.get()));
    let mut fake = Fake {
        fail_list: Some(ApiError::Auth(
            "credentials.json not found.\nExpected at: /x".into(),
        )),
        ..Default::default()
    };
    state.set(AuthState::Disconnected);
    app.refresh();
    drive(&mut app, &mut fake);
    assert_eq!(
        app.status,
        "Authentication failed: credentials.json is missing or invalid"
    );
    assert!(app.status_error);
    assert_eq!(app.google, AuthState::Disconnected, "status row re-checked");
    press(&mut app, "?");
    assert!(
        matches!(app.modal, Some(Modal::Help(_))),
        "? opens the key reference"
    );
}

#[test]
fn api_failure_does_not_crash() {
    let mut app = new_app();
    let mut fake = Fake {
        fail_list: Some(ApiError::Api("quota exceeded\ndetails".into())),
        ..Default::default()
    };
    app.refresh();
    drive(&mut app, &mut fake);
    assert_eq!(app.status, "Refresh failed: quota exceeded");
    assert!(!app.status.contains("Authentication"));
}

#[test]
fn refresh_success_status() {
    let mut app = new_app();
    let mut fake = Fake::with_events();
    press(&mut app, "r");
    assert_eq!(app.status, "Refreshing Google Calendar…");
    drive(&mut app, &mut fake);
    assert_eq!(app.status, "Calendar refreshed.");
    assert_eq!(
        fake.log,
        ["list 2026-01-01..2026-04-01"],
        "Jan–Mar in one request"
    );
}

#[test]
fn worker_crash_keeps_app_alive() {
    let mut app = new_app();
    let (jobs, results) = worker::spawn(|_| Fake {
        panics_left: 1,
        ..Fake::with_events()
    });
    // Hand queued jobs to the worker and apply results until idle.
    let pump = |app: &mut App| loop {
        for j in app.take_jobs() {
            jobs.send(j).unwrap();
        }
        if !app.busy() {
            break;
        }
        match results.recv_timeout(StdDuration::from_secs(5)) {
            Ok(r) => app.apply(r),
            Err(RecvTimeoutError::Timeout) => panic!("worker did not answer"),
            Err(e) => panic!("worker gone: {e}"),
        }
    };
    // Silence the expected panic message in the test output.
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    app.refresh();
    pump(&mut app);
    std::panic::set_hook(prev);
    assert_eq!(app.status, "Operation failed: widget exploded");
    // The worker survived and serves the next job.
    app.refresh();
    pump(&mut app);
    assert!(app.status.starts_with("Calendar refreshed"));
    assert!(!app.busy());
}
