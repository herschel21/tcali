//! Headless tests for the TCALI TUI: no terminal, no network, no credentials.
//! The app is driven through `handle_key` / `execute` / `apply` against a
//! fake backend, with a fixed "today" so results never depend on the date
//! or the machine's timezone.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration as StdDuration;

use chrono::{Duration, Local, NaiveDate, TimeZone};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use tcali::app::{App, Focus, FormField, Job, JobResult, Modal, Phase, execute};
use tcali::auth::AuthState;
use tcali::calendar::{ApiError, CalendarBackend};
use tcali::model::{Attendee, CalendarInfo, Event, EventPayload, EventTime};
use tcali::ui::{self, ListLine};
use tcali::worker;

mod agenda_free;
mod calendar_view;
mod calendars;
mod everyday;
mod follow_up;
mod form;
mod main_screen;
mod meetings;
mod move_notes;
mod people_settings_cache;
mod pick_people;
mod quick_add;
mod rooms;
mod screens;
mod search_series;
mod special;
mod status;
mod ux;
mod week;
mod zones;

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

/// Tuesday.
fn today() -> NaiveDate {
    day(2026, 2, 3)
}

fn local_rfc(d: NaiveDate, h: u32, m: u32) -> String {
    Local
        .from_local_datetime(&d.and_hms_opt(h, m, 0).unwrap())
        .earliest()
        .unwrap()
        .to_rfc3339()
}

fn timed(
    id: &str,
    summary: &str,
    d: NaiveDate,
    (sh, sm): (u32, u32),
    (eh, em): (u32, u32),
) -> Event {
    Event {
        id: id.into(),
        summary: Some(summary.into()),
        start: EventTime {
            date_time: Some(local_rfc(d, sh, sm)),
            ..Default::default()
        },
        end: EventTime {
            date_time: Some(local_rfc(d, eh, em)),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn all_day(id: &str, summary: &str, d: NaiveDate) -> Event {
    Event {
        id: id.into(),
        summary: Some(summary.into()),
        start: EventTime {
            date: Some(d.to_string()),
            ..Default::default()
        },
        end: EventTime {
            date: Some((d + Duration::days(1)).to_string()),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn d2() -> NaiveDate {
    today() + Duration::days(2)
}

fn fake_events() -> Vec<Event> {
    vec![
        timed("a", "Standup", today(), (9, 0), (9, 30)),
        all_day("b", "Trip [2 > 1]", d2()),
        timed("c", "Dentist", d2(), (15, 30), (16, 0)),
    ]
}

// -- fake backend ------------------------------------------------------------

#[derive(Default)]
struct Fake {
    /// Events of the primary calendar.
    events: Vec<Event>,
    /// Other calendars: their list entries and events.
    others: Vec<(CalendarInfo, Vec<Event>)>,
    fail_calendars: Option<ApiError>,
    /// `(calendar, error)`: that calendar's search fails.
    fail_search: Option<(String, ApiError)>,
    /// Other people's busy times (local), for free/busy; anyone else is
    /// "not shared with you".
    people: Vec<(String, Vec<(chrono::NaiveDateTime, chrono::NaiveDateTime)>)>,
    responses: Vec<(String, String)>,
    log: Vec<String>,
    fail_list: Option<ApiError>,
    fail_list_after_save: bool,
    panics_left: usize,
    updated: Vec<(String, EventPayload)>,
    next_id: usize,
}

impl Fake {
    fn with_events() -> Self {
        Fake {
            events: fake_events(),
            ..Default::default()
        }
    }

    fn to_event(id: String, p: &EventPayload) -> Event {
        if p.all_day {
            let mut e = all_day(&id, &p.title, p.start.date());
            e.end.date = Some((p.end.date() + Duration::days(1)).to_string());
            e
        } else {
            let mut e = timed(&id, &p.title, p.start.date(), (0, 0), (0, 0));
            e.start.date_time = Some(
                Local
                    .from_local_datetime(&p.start)
                    .earliest()
                    .unwrap()
                    .to_rfc3339(),
            );
            e.end.date_time = Some(
                Local
                    .from_local_datetime(&p.end)
                    .earliest()
                    .unwrap()
                    .to_rfc3339(),
            );
            e
        }
    }
}

fn primary_cal() -> CalendarInfo {
    CalendarInfo {
        id: "primary".into(),
        summary: "me@example.com".into(),
        access_role: "owner".into(),
        primary: true,
        selected: true,
        background_color: Some("#4f7cff".into()),
        ..Default::default()
    }
}

fn other_cal(id: &str, name: &str, role: &str, selected: bool) -> CalendarInfo {
    CalendarInfo {
        id: id.into(),
        summary: name.into(),
        access_role: role.into(),
        selected,
        background_color: Some("#33b679".into()),
        ..Default::default()
    }
}

impl Fake {
    fn cal_events(&mut self, cal: &str) -> &mut Vec<Event> {
        if cal == "primary" {
            return &mut self.events;
        }
        &mut self
            .others
            .iter_mut()
            .find(|(c, _)| c.id == cal)
            .expect("known calendar")
            .1
    }
}

impl CalendarBackend for Fake {
    fn list_calendars(&mut self) -> Result<Vec<CalendarInfo>, ApiError> {
        if let Some(e) = &self.fail_calendars {
            return Err(e.clone());
        }
        let mut v = vec![primary_cal()];
        v.extend(self.others.iter().map(|(c, _)| c.clone()));
        Ok(v)
    }

    fn list_guests(
        &mut self,
        cal: &str,
        from: chrono::DateTime<chrono::Utc>,
        to: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<Event>, ApiError> {
        let (from, to) = (
            from.with_timezone(&Local).date_naive(),
            to.with_timezone(&Local).date_naive(),
        );
        if let Some(e) = &self.fail_list {
            return Err(e.clone());
        }
        Ok(self
            .cal_events(cal)
            .iter()
            .filter(|e| e.recurrence.is_empty())
            .filter(|e| {
                let d = tcali::model::event_day(e, from);
                d >= from && d < to
            })
            .cloned()
            .collect())
    }

    fn list_range(
        &mut self,
        cal: &str,
        from: chrono::DateTime<chrono::Utc>,
        to: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<Event>, ApiError> {
        let (from, to) = (
            from.with_timezone(&Local).date_naive(),
            to.with_timezone(&Local).date_naive(),
        );
        if cal == "primary" {
            self.log.push(format!("list {from}..{to}"));
        } else {
            self.log.push(format!("list {cal} {from}..{to}"));
        }
        if self.panics_left > 0 {
            self.panics_left -= 1;
            panic!("widget exploded");
        }
        if let Some(e) = &self.fail_list {
            return Err(e.clone());
        }
        Ok(self
            .cal_events(cal)
            .iter()
            // Like singleEvents=true: occurrences, never the series itself.
            .filter(|e| e.recurrence.is_empty())
            .filter(|e| {
                let d = tcali::model::event_day(e, today());
                d >= from && d < to
            })
            .cloned()
            .collect())
    }

    /// Stand-in for Google's `q`: a case-insensitive match on the title,
    /// notes, place or a guest.
    fn search(
        &mut self,
        cal: &str,
        query: &str,
        from: chrono::DateTime<chrono::Utc>,
        to: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<Event>, ApiError> {
        let (from, to) = (
            from.with_timezone(&Local).date_naive(),
            to.with_timezone(&Local).date_naive(),
        );
        self.log.push(format!("search {cal} {query} {from}..{to}"));
        if let Some((c, e)) = &self.fail_search
            && c == cal
        {
            return Err(e.clone());
        }
        let q = query.to_lowercase();
        let has = |t: &Option<String>| t.as_deref().unwrap_or("").to_lowercase().contains(&q);
        let mut v: Vec<Event> = self
            .cal_events(cal)
            .iter()
            .filter(|e| e.recurrence.is_empty())
            .filter(|e| {
                has(&e.summary)
                    || has(&e.description)
                    || has(&e.location)
                    || e.attendees
                        .iter()
                        .any(|a| a.email.to_lowercase().contains(&q))
            })
            .filter(|e| {
                let d = tcali::model::event_day(e, today());
                d >= from && d < to
            })
            .cloned()
            .collect();
        v.sort_by_key(|e| tcali::model::event_day(e, today()));
        Ok(v)
    }

    fn free_busy(
        &mut self,
        ids: &[String],
        from: chrono::DateTime<chrono::Utc>,
        to: chrono::DateTime<chrono::Utc>,
    ) -> Result<Vec<tcali::calendar::Availability>, ApiError> {
        let (f, t) = (
            from.with_timezone(&Local).date_naive(),
            to.with_timezone(&Local).date_naive(),
        );
        self.log
            .push(format!("freebusy {} {f}..{t}", ids.join(",")));
        let utc = |n: chrono::NaiveDateTime| {
            Local
                .from_local_datetime(&n)
                .earliest()
                .unwrap()
                .with_timezone(&chrono::Utc)
        };
        Ok(ids
            .iter()
            .map(|id| match self.people.iter().find(|(p, _)| p == id) {
                Some((_, busy)) => tcali::calendar::Availability {
                    id: id.clone(),
                    busy: busy.iter().map(|(s, e)| (utc(*s), utc(*e))).collect(),
                    error: None,
                },
                None => tcali::calendar::Availability {
                    id: id.clone(),
                    busy: vec![],
                    error: Some("not shared with you".into()),
                },
            })
            .collect())
    }

    fn end_series(&mut self, cal: &str, series_id: &str, from: &EventTime) -> Result<(), ApiError> {
        let from = from
            .date_time
            .clone()
            .or(from.date.clone())
            .unwrap_or_default();
        self.log.push(format!("end {series_id} from {from}"));
        let cut = Event {
            start: EventTime {
                date_time: Some(from.clone()).filter(|f| f.contains('T')),
                date: Some(from).filter(|f| !f.contains('T')),
                ..Default::default()
            },
            ..Default::default()
        };
        let cut_day = tcali::model::event_day(&cut, today());
        self.cal_events(cal).retain(|e| {
            e.recurring_event_id.as_deref() != Some(series_id)
                || tcali::model::event_day(e, today()) < cut_day
        });
        Ok(())
    }

    fn get_event(&mut self, cal: &str, id: &str) -> Result<Event, ApiError> {
        self.log.push(format!("get {id}"));
        self.cal_events(cal)
            .iter()
            .find(|e| e.id == id)
            .cloned()
            .ok_or(ApiError::Api("HTTP 404: Not Found".into()))
    }

    fn create_event(&mut self, p: &EventPayload) -> Result<Event, ApiError> {
        self.log.push(format!(
            "create {}{}",
            p.title,
            if p.add_meet { " +meet" } else { "" }
        ));
        self.next_id += 1;
        let ev = Self::to_event(format!("new{}", self.next_id), p);
        self.cal_events(&p.calendar).push(ev.clone());
        if self.fail_list_after_save {
            self.fail_list = Some(ApiError::Api("network down".into()));
        }
        Ok(ev)
    }

    fn update_event(&mut self, cal: &str, id: &str, p: &EventPayload) -> Result<Event, ApiError> {
        assert_eq!(cal, p.calendar, "updates stay in the event's calendar");
        self.log.push(format!("update {id}"));
        self.updated.push((id.to_string(), p.clone()));
        let mut ev = Self::to_event(id.to_string(), p);
        if let Some(slot) = self.cal_events(cal).iter_mut().find(|e| e.id == id) {
            // Like Google: guests stay unless a new list is sent, and the
            // series fields are kept.
            ev.attendees = slot.attendees.clone();
            ev.recurrence = slot.recurrence.clone();
            ev.recurring_event_id = slot.recurring_event_id.clone();
            ev.original_start = slot.original_start.clone();
            if let Some(guests) = &p.guests {
                ev.attendees
                    .retain(|a| a.is_self || a.organizer || guests.contains(&a.email));
                for g in guests {
                    if !ev.attendees.iter().any(|a| &a.email == g) {
                        ev.attendees.push(Attendee {
                            email: g.clone(),
                            response_status: "needsAction".into(),
                            ..Default::default()
                        });
                    }
                }
            }
            *slot = ev.clone();
        }
        Ok(ev)
    }

    /// Stand-in for Google's parser: "<title> at HH:MM" → today, 1 hour.
    fn quick_add(&mut self, cal: &str, text: &str) -> Result<Event, ApiError> {
        self.log.push(format!("quick {text}"));
        let (title, hm) = text
            .rsplit_once(" at ")
            .ok_or(ApiError::Api("HTTP 400: Bad Request".into()))?;
        let (h, m) = hm
            .split_once(':')
            .ok_or(ApiError::Api("HTTP 400: Bad Request".into()))?;
        let (h, m): (u32, u32) = (h.parse().unwrap(), m.parse().unwrap());
        self.next_id += 1;
        let ev = timed(
            &format!("q{}", self.next_id),
            title,
            today(),
            (h, m),
            (h + 1, m),
        );
        self.cal_events(cal).push(ev.clone());
        Ok(ev)
    }

    fn delete_event(&mut self, cal: &str, id: &str) -> Result<(), ApiError> {
        self.log.push(format!("delete {id}"));
        self.cal_events(cal).retain(|e| e.id != id);
        Ok(())
    }

    fn respond(
        &mut self,
        cal: &str,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<Event, ApiError> {
        match note {
            Some(n) => self.log.push(format!("respond {id} {status} note={n}")),
            None => self.log.push(format!("respond {id} {status}")),
        }
        self.responses.push((id.to_string(), status.to_string()));
        let ev = self
            .cal_events(cal)
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or(ApiError::Api("HTTP 404: Not Found".into()))?;
        for a in ev.attendees.iter_mut().filter(|a| a.is_self) {
            a.response_status = status.to_string();
            a.comment = note.map(str::to_string);
        }
        Ok(ev.clone())
    }

    fn move_event(
        &mut self,
        cal: &str,
        id: &str,
        start: &EventTime,
        end: &EventTime,
        notify: bool,
    ) -> Result<Event, ApiError> {
        let when = |t: &EventTime| t.date_time.clone().or(t.date.clone()).unwrap_or_default();
        self.log.push(format!(
            "move {id} {}..{} notify={notify}",
            when(start),
            when(end)
        ));
        let ev = self
            .cal_events(cal)
            .iter_mut()
            .find(|e| e.id == id)
            .ok_or(ApiError::Api("HTTP 404: Not Found".into()))?;
        ev.start = start.clone();
        ev.end = end.clone();
        Ok(ev.clone())
    }
}

// -- helpers -------------------------------------------------------------------

fn new_app() -> App {
    App::new(today(), Box::new(|| AuthState::Connected))
}

/// App with the fake events loaded (as after the startup refresh).
fn loaded_app() -> App {
    let mut app = new_app();
    app.populate(&fake_events());
    app
}

/// Run every queued job (and any it causes) against the fake.
fn drive(app: &mut App, fake: &mut Fake) {
    loop {
        let jobs = app.take_jobs();
        if jobs.is_empty() {
            break;
        }
        for job in jobs {
            let r = execute(fake, job);
            app.apply(r);
        }
    }
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn press(app: &mut App, keys: &str) {
    for c in keys.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

fn ctrl(app: &mut App, c: char) {
    app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
}

fn render(app: &App, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| ui::draw(f, app)).unwrap();
    let buf = term.backend().buffer();
    let mut out = String::new();
    for y in 0..h {
        for x in 0..w {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn cell(app: &App, d: NaiveDate) -> ui::CalCell {
    ui::mini_cal_cells(app)
        .into_iter()
        .find(|c| c.day == Some(d))
        .expect("day in shown month")
}

/// Queued jobs other than background month loads.
fn user_jobs(app: &mut App) -> Vec<Job> {
    app.take_jobs()
        .into_iter()
        .filter(|j| !matches!(j, Job::LoadRange { .. } | Job::LoadPeople { .. }))
        .collect()
}

fn summaries(app: &App) -> Vec<String> {
    app.view().iter().map(|r| r.summary.clone()).collect()
}

fn form(app: &App) -> &tcali::app::FormState {
    match &app.modal {
        Some(Modal::Form(f)) => f,
        other => panic!("expected the event form, got {other:?}"),
    }
}

fn set_form(app: &mut App, title: &str, start: &str, end: &str) {
    let Some(Modal::Form(f)) = &mut app.modal else {
        panic!("no form")
    };
    f.title = tcali::app::TextInput::new(title);
    f.start = tcali::app::TextInput::new(start);
    f.end = tcali::app::TextInput::new(end);
}

/// Primary + a team calendar (shown) + holidays (read-only, shown) + a
/// colleague's calendar (hidden in Google's list).
fn multi_fake() -> Fake {
    let mut fake = Fake::with_events();
    let team = other_cal("team@group.calendar.google.com", "Team", "owner", true);
    let hol = other_cal(
        "en.indian#holiday@group.v.calendar.google.com",
        "Holidays",
        "reader",
        true,
    );
    let sam = other_cal("sam@example.com", "Sam", "writer", false);
    let mut shared = timed("a", "Standup", today(), (9, 0), (9, 30)); // also on yours
    shared.summary = Some("Standup (team copy)".into());
    fake.others = vec![
        (
            team,
            vec![shared, timed("t1", "Team lunch", today(), (12, 0), (13, 0))],
        ),
        (hol, vec![all_day("h1", "Holiday", today())]),
        (
            sam,
            vec![timed("s1", "Sam's 1:1", today(), (10, 0), (10, 30))],
        ),
    ];
    fake
}

fn invite(id: &str, summary: &str, mine: &str) -> Event {
    let mut ev = timed(id, summary, today(), (14, 0), (15, 0));
    ev.attendees = vec![
        Attendee {
            email: "boss@example.com".into(),
            organizer: true,
            response_status: "accepted".into(),
            ..Default::default()
        },
        Attendee {
            email: "me@example.com".into(),
            is_self: true,
            response_status: mine.into(),
            ..Default::default()
        },
    ];
    ev
}

fn enter(app: &mut App) {
    app.handle_key(key(KeyCode::Enter));
}

fn run(app: &mut App, fake: &mut Fake, jobs: Vec<Job>) {
    for j in jobs {
        let r = execute(fake, j);
        app.apply(r);
    }
}

fn at(h: u32, m: u32) -> chrono::NaiveDateTime {
    today().and_hms_opt(h, m, 0).unwrap()
}

/// App after the startup refresh against `fake`.
fn started(fake: &mut Fake) -> App {
    let mut app = new_app();
    app.refresh();
    drive(&mut app, fake);
    app
}

fn day_with_calls() -> Vec<Event> {
    let mut standup = timed("s", "Standup", today(), (9, 0), (9, 15));
    standup.hangout_link = Some("https://meet.google.com/aaa-aaaa-aaa".into());
    let mut review = timed("r", "Review", today(), (10, 0), (11, 0));
    review.hangout_link = Some("https://meet.google.com/bbb-bbbb-bbb".into());
    let mut client = timed("c", "Client", today(), (11, 0), (12, 0));
    client.location = Some("https://zoom.us/j/123".into());
    vec![
        standup,
        review,
        client,
        timed("l", "Lunch", today(), (13, 0), (14, 0)),
    ]
}

fn form_mut(app: &mut App) -> &mut tcali::app::FormState {
    match &mut app.modal {
        Some(Modal::Form(f)) => f,
        other => panic!("no form: {other:?}"),
    }
}
