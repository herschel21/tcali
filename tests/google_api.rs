//! The real `GoogleCalendar` client against a local mock of the Google
//! Calendar API: actual HTTP on 127.0.0.1, so URLs, headers, query strings,
//! bodies, paging, token refresh and error handling are all exercised.
//! Nothing here talks to Google.
//!
//! The mock is strict where Google is: it rejects a bodiless POST without
//! `Content-Length` (HTTP 411), a stale bearer token (401), and a PATCH whose
//! `If-Match` etag is out of date (412).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use chrono::{Duration, NaiveDate, TimeZone, Utc};
use serde_json::{Value, json};

use tcali::app::{App, execute};
use tcali::auth::{AuthState, Paths, load_token};
use tcali::calendar::{ApiError, CalendarBackend, GoogleCalendar};
use tcali::links;
use tcali::model::{EventPayload, EventTime};

// -- the mock server ---------------------------------------------------------------

#[derive(Debug, Clone)]
struct Req {
    method: String,
    /// Percent-decoded path segments.
    path: Vec<String>,
    raw_path: String,
    query: Vec<(String, String)>,
    headers: HashMap<String, String>,
    body: String,
}

impl Req {
    fn q(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

struct State {
    /// The access token the API accepts.
    valid_token: String,
    /// What the token endpoint hands out on refresh.
    refreshed_token: String,
    calendars: Vec<Value>,
    events: HashMap<String, Vec<Value>>,
    /// Items per page on list endpoints.
    page_size: usize,
    /// Change an event's etag right after it is read (a concurrent edit).
    bump_etag_after_get: bool,
    /// Busy times per person for `freeBusy`; anyone else is not found.
    busy: HashMap<String, Vec<Value>>,
    next_id: usize,
    log: Vec<Req>,
}

struct Mock {
    url: String,
    state: Arc<Mutex<State>>,
}

fn status_line(code: u16) -> &'static str {
    match code {
        200 => "200 OK",
        204 => "204 No Content",
        400 => "400 Bad Request",
        401 => "401 Unauthorized",
        404 => "404 Not Found",
        411 => "411 Length Required",
        412 => "412 Precondition Failed",
        _ => "500 Internal Server Error",
    }
}

fn google_error(code: u16, message: &str) -> (u16, String) {
    (
        code,
        json!({"error": {"code": code, "message": message}}).to_string(),
    )
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn read_request(stream: &mut TcpStream) -> Option<Req> {
    let mut reader = BufReader::new(stream.try_clone().ok()?);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; len];
    reader.read_exact(&mut body).ok()?;
    let (raw_path, query) = target.split_once('?').unwrap_or((&target, ""));
    Some(Req {
        method,
        path: raw_path
            .split('/')
            .filter(|s| !s.is_empty())
            .map(percent_decode)
            .collect(),
        raw_path: raw_path.to_string(),
        query: url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect(),
        headers,
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

/// One page of `items` for a list request.
fn page(items: &[Value], req: &Req, size: usize) -> Value {
    let start: usize = req.q("pageToken").and_then(|t| t.parse().ok()).unwrap_or(0);
    let end = (start + size).min(items.len());
    let mut v = json!({"items": items[start..end]});
    if end < items.len() {
        v["nextPageToken"] = json!(end.to_string());
    }
    v
}

fn route(st: &mut State, req: &Req) -> (u16, String) {
    let p: Vec<&str> = req.path.iter().map(String::as_str).collect();
    if p == ["token"] && req.method == "POST" {
        let form: HashMap<String, String> = url::form_urlencoded::parse(req.body.as_bytes())
            .into_owned()
            .collect();
        if form.get("grant_type").map(String::as_str) != Some("refresh_token")
            || form.get("refresh_token").map(String::as_str) != Some("rt")
        {
            return (400, json!({"error": "invalid_grant"}).to_string());
        }
        return (
            200,
            json!({"access_token": st.refreshed_token, "expires_in": 3600}).to_string(),
        );
    }
    let auth = req
        .headers
        .get("authorization")
        .cloned()
        .unwrap_or_default();
    if auth != format!("Bearer {}", st.valid_token) {
        return google_error(401, "Request had invalid authentication credentials.");
    }
    match (req.method.as_str(), &p[..]) {
        ("POST", ["calendar", "v3", "freeBusy"]) => {
            let body = req.json();
            let mut cals = serde_json::Map::new();
            for item in body["items"].as_array().cloned().unwrap_or_default() {
                let id = item["id"].as_str().unwrap_or("").to_string();
                let entry = match st.busy.get(&id) {
                    Some(b) => json!({ "busy": b }),
                    None => json!({"errors": [{"domain": "global", "reason": "notFound"}],
                                   "busy": []}),
                };
                cals.insert(id, entry);
            }
            (
                200,
                json!({"kind": "calendar#freeBusy", "timeMin": body["timeMin"],
                       "timeMax": body["timeMax"], "calendars": cals})
                .to_string(),
            )
        }
        ("GET", ["calendar", "v3", "users", "me", "calendarList"]) => {
            (200, page(&st.calendars, req, st.page_size).to_string())
        }
        ("GET", ["calendar", "v3", "calendars", cal, "events"]) => {
            let mut items = st.events.get(*cal).cloned().unwrap_or_default();
            // `q`: free-text search (titles, notes and places, here).
            if let Some(q) = req.q("q").map(str::to_lowercase) {
                items.retain(|e| {
                    ["summary", "description", "location"].iter().any(|k| {
                        e[*k]
                            .as_str()
                            .is_some_and(|t| t.to_lowercase().contains(&q))
                    })
                });
            }
            (200, page(&items, req, st.page_size).to_string())
        }
        ("POST", ["calendar", "v3", "calendars", cal, "events", "quickAdd"]) => {
            if !req.headers.contains_key("content-length") {
                // What Google's front end answers (an HTML page, not JSON).
                return (411, "<html>411. That's an error.</html>".into());
            }
            st.next_id += 1;
            let ev = json!({
                "id": format!("q{}", st.next_id),
                "etag": "\"1\"",
                "summary": req.q("text").unwrap_or(""),
                "start": {"dateTime": "2026-02-04T13:00:00Z"},
                "end": {"dateTime": "2026-02-04T14:00:00Z"},
            });
            st.events
                .entry(cal.to_string())
                .or_default()
                .push(ev.clone());
            (200, ev.to_string())
        }
        ("POST", ["calendar", "v3", "calendars", cal, "events"]) => {
            let mut ev = req.json();
            st.next_id += 1;
            ev["id"] = json!(format!("n{}", st.next_id));
            ev["etag"] = json!("\"1\"");
            let wants_meet = ev.get("conferenceData").is_some();
            if let Some(o) = ev.as_object_mut() {
                o.remove("conferenceData");
            }
            if wants_meet && req.q("conferenceDataVersion") == Some("1") {
                ev["hangoutLink"] = json!("https://meet.google.com/new-meet-link");
            }
            st.events
                .entry(cal.to_string())
                .or_default()
                .push(ev.clone());
            (200, ev.to_string())
        }
        (method, ["calendar", "v3", "calendars", cal, "events", id]) => {
            let bump = st.bump_etag_after_get;
            let list = st.events.entry(cal.to_string()).or_default();
            let Some(pos) = list.iter().position(|e| e["id"] == *id) else {
                return google_error(404, "Not Found");
            };
            match method {
                "GET" => {
                    let ev = list[pos].clone();
                    if bump {
                        list[pos]["etag"] = json!("\"concurrent\"");
                    }
                    (200, ev.to_string())
                }
                "DELETE" => {
                    list.remove(pos);
                    (204, String::new())
                }
                "PATCH" => {
                    if let Some(want) = req.headers.get("if-match")
                        && list[pos]["etag"].as_str() != Some(want.as_str())
                    {
                        return google_error(412, "Precondition Failed");
                    }
                    let ev = &mut list[pos];
                    if let Some(patch) = req.json().as_object() {
                        for (k, v) in patch {
                            ev[k] = v.clone();
                        }
                    }
                    let n = ev["etag"]
                        .as_str()
                        .unwrap_or("\"0\"")
                        .trim_matches('"')
                        .len()
                        + 1;
                    ev["etag"] = json!(format!("\"{n}\""));
                    (200, ev.to_string())
                }
                _ => google_error(400, "Bad Request"),
            }
        }
        _ => google_error(404, "Not Found"),
    }
}

impl Mock {
    fn start() -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(State {
            valid_token: "fresh-token".into(),
            refreshed_token: "fresh-token".into(),
            calendars: Vec::new(),
            events: HashMap::new(),
            page_size: 2,
            bump_etag_after_get: false,
            busy: HashMap::new(),
            next_id: 0,
            log: Vec::new(),
        }));
        let shared = Arc::clone(&state);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let Some(req) = read_request(&mut stream) else {
                    continue;
                };
                let (code, body) = {
                    let mut st = shared.lock().unwrap();
                    let r = route(&mut st, &req);
                    st.log.push(req);
                    r
                };
                let head = format!(
                    "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    status_line(code),
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            }
        });
        Mock { url, state }
    }

    fn st(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Requests seen so far, then forget them.
    fn take_log(&self) -> Vec<Req> {
        std::mem::take(&mut self.st().log)
    }
}

// -- client setup ------------------------------------------------------------------

const HOLIDAYS: &str = "en.indian#holiday@group.v.calendar.google.com";

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tcali-mock-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A client whose saved access token the mock no longer accepts (so the
/// first call refreshes). No credentials.json: a browser sign-in can never
/// start from a test.
fn client(mock: &Mock, name: &str) -> (GoogleCalendar, Paths) {
    let dir = temp_dir(name);
    let token = json!({
        "token": "stale-token",
        "refresh_token": "rt",
        "token_uri": format!("{}/token", mock.url),
        "client_id": "cid",
        "client_secret": "secret",
        "scopes": ["https://www.googleapis.com/auth/calendar"],
        "expiry": "2999-01-01T00:00:00Z",
    });
    std::fs::write(dir.join("token.json"), token.to_string()).unwrap();
    let paths = Paths::in_dir(&dir);
    let cal = GoogleCalendar::new(paths.clone(), Box::new(|_| {}))
        .with_base_url(&format!("{}/calendar/v3", mock.url))
        .with_token_server(&format!("{}/token", mock.url));
    (cal, paths)
}

fn seed(mock: &Mock) {
    let mut st = mock.st();
    st.calendars = vec![
        json!({"id": "me@example.com", "summary": "me@example.com", "primary": true,
               "accessRole": "owner", "selected": true, "backgroundColor": "#4f7cff"}),
        json!({"id": "team@group.calendar.google.com", "summary": "Team",
               "accessRole": "owner", "selected": true}),
        json!({"id": HOLIDAYS, "summary": "Holidays in India",
               "accessRole": "reader", "selected": true}),
    ];
    st.events.insert(
        HOLIDAYS.into(),
        vec![
            json!({"id": "h1", "summary": "Republic Day", "start": {"date": "2026-01-26"}, "end": {"date": "2026-01-27"}}),
            json!({"id": "h2", "summary": "Holi", "start": {"date": "2026-03-04"}, "end": {"date": "2026-03-05"}}),
            json!({"id": "h3", "summary": "Good Friday", "start": {"date": "2026-04-03"}, "end": {"date": "2026-04-04"}}),
        ],
    );
    st.events.insert(
        "me@example.com".into(),
        vec![json!({
            "id": "inv", "etag": "\"1\"", "summary": "Planning",
            "start": {"dateTime": "2026-02-03T09:00:00Z"}, "end": {"dateTime": "2026-02-03T10:00:00Z"},
            "attendees": [
                {"email": "boss@example.com", "organizer": true, "responseStatus": "accepted"},
                {"email": "me@example.com", "self": true, "responseStatus": "needsAction",
                 "optional": true, "comment": "may be late"},
                {"email": "sam@example.com", "responseStatus": "tentative", "additionalGuests": 1},
            ],
        })],
    );
}

fn payload(title: &str, add_meet: bool) -> EventPayload {
    let d = NaiveDate::from_ymd_opt(2026, 2, 5).unwrap();
    EventPayload {
        title: title.into(),
        start: d.and_hms_opt(9, 0, 0).unwrap(),
        end: d.and_hms_opt(10, 0, 0).unwrap(),
        description: String::new(),
        all_day: false,
        add_meet,
        calendar: "me@example.com".into(),
        ..Default::default()
    }
}

// -- tests -------------------------------------------------------------------------

#[test]
fn stale_token_is_refreshed_saved_and_retried() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, paths) = client(&mock, "refresh");
    let cals = g.list_calendars().unwrap();
    assert_eq!(cals.len(), 3, "both pages");
    let log = mock.take_log();
    let seen: Vec<String> = log
        .iter()
        .map(|r| format!("{} {}", r.method, r.raw_path))
        .collect();
    assert_eq!(
        seen,
        [
            "GET /calendar/v3/users/me/calendarList",
            "POST /token",
            "GET /calendar/v3/users/me/calendarList",
            "GET /calendar/v3/users/me/calendarList",
        ]
    );
    assert_eq!(log[0].headers["authorization"], "Bearer stale-token");
    assert_eq!(log[2].headers["authorization"], "Bearer fresh-token");
    assert_eq!(log[3].q("pageToken"), Some("2"));
    let saved = load_token(&paths.token).unwrap();
    assert_eq!(
        saved.token.as_deref(),
        Some("fresh-token"),
        "refreshed token saved"
    );
    assert_eq!(saved.refresh_token.as_deref(), Some("rt"));

    // A token the API keeps rejecting is an auth error, not a loop.
    mock.st().valid_token = "something-else".into();
    let err = g.list_calendars().unwrap_err();
    assert!(
        matches!(&err, ApiError::Auth(m) if m.starts_with("HTTP 401")),
        "{err:?}"
    );
    assert_eq!(mock.take_log().len(), 3, "one try, one refresh, one retry");
}

#[test]
fn token_json_cannot_send_the_refresh_token_elsewhere() {
    // token.json names the mock as its token server, as a tampered file
    // would name an attacker's; without the tests' override the client
    // refuses to send the refresh token there.
    let mock = Mock::start();
    seed(&mock);
    let (_, paths) = client(&mock, "foreign-token-server");
    let mut g = GoogleCalendar::new(paths.clone(), Box::new(|_| {}))
        .with_base_url(&format!("{}/calendar/v3", mock.url));
    let err = g.list_calendars().unwrap_err();
    assert!(
        matches!(&err, ApiError::Auth(m) if m.contains("isn't Google's")),
        "{err:?}"
    );
    let seen: Vec<String> = mock
        .take_log()
        .iter()
        .map(|r| format!("{} {}", r.method, r.raw_path))
        .collect();
    assert_eq!(
        seen,
        ["GET /calendar/v3/users/me/calendarList"],
        "no POST /token"
    );
    assert_eq!(
        load_token(&paths.token).unwrap().refresh_token.as_deref(),
        Some("rt"),
        "token.json kept"
    );
}

#[test]
fn events_are_listed_from_any_calendar_with_paging() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "list");
    let from = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let evs = g
        .list_range(HOLIDAYS, from, from + Duration::days(120))
        .unwrap();
    let names: Vec<_> = evs.iter().filter_map(|e| e.summary.clone()).collect();
    assert_eq!(names, ["Republic Day", "Holi", "Good Friday"]);
    let log = mock.take_log();
    let list: Vec<&Req> = log.iter().filter(|r| r.method == "GET").collect();
    assert_eq!(list.len(), 3, "stale try + two pages");
    let r = list[1];
    // `#` in a calendar id must be escaped, or it would end the URL path.
    assert_eq!(
        r.raw_path,
        "/calendar/v3/calendars/en.indian%23holiday@group.v.calendar.google.com/events"
    );
    assert_eq!(r.path[3], HOLIDAYS);
    assert_eq!(r.q("singleEvents"), Some("true"));
    assert_eq!(r.q("orderBy"), Some("startTime"));
    assert_eq!(r.q("timeMin"), Some("2026-01-01T00:00:00+00:00"));
    assert_eq!(r.q("timeMax"), Some("2026-05-01T00:00:00+00:00"));
}

#[test]
fn a_calendar_too_big_to_load_fails_alone() {
    let mock = Mock::start();
    seed(&mock);
    let from = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let to = from + Duration::days(120);

    // More events than the limit (3 holidays, in pages of 2): refused once
    // past it, not loaded whole; a smaller calendar still loads.
    let (g, _) = client(&mock, "too-many");
    let mut g = g.with_limits(tcali::calendar::MAX_REPLY_BYTES, 2);
    let err = g.list_range(HOLIDAYS, from, to).unwrap_err();
    assert_eq!(
        err,
        ApiError::Api("too many events to load (over 2)".into())
    );
    assert_eq!(g.list_range("me@example.com", from, to).unwrap().len(), 1);
    let mut g = g.with_limits(tcali::calendar::MAX_REPLY_BYTES, 3);
    assert_eq!(g.list_range(HOLIDAYS, from, to).unwrap().len(), 3);

    // A reply over the size limit (someone's calendar stuffed with a huge
    // description) is refused, never read into memory whole.
    mock.st().events.get_mut(HOLIDAYS).unwrap().push(json!({
        "id": "huge", "summary": "Huge", "description": "x".repeat(20_000),
        "start": {"date": "2026-02-10"}, "end": {"date": "2026-02-11"},
    }));
    let (g, _) = client(&mock, "too-large");
    let mut g = g.with_limits(8 * 1024, tcali::calendar::MAX_LIST_ITEMS);
    let err = g.list_range(HOLIDAYS, from, to).unwrap_err();
    assert!(
        matches!(&err, ApiError::Api(m) if m.contains("answer was too large")),
        "{err:?}"
    );
    assert_eq!(g.list_range("me@example.com", from, to).unwrap().len(), 1);
}

#[test]
fn create_update_quick_add_and_delete() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "crud");
    g.list_calendars().unwrap(); // get the token refresh out of the way
    mock.take_log();

    // Create with Meet: version 1 + a createRequest; the link comes back.
    let ev = g.create_event(&payload("Standup", true)).unwrap();
    assert_eq!(
        links::meeting_link(&ev).map(|m| m.url),
        Some("https://meet.google.com/new-meet-link".to_string())
    );
    // Create without: version 0, no conferenceData.
    let plain = g.create_event(&payload("Lunch", false)).unwrap();
    let log = mock.take_log();
    assert_eq!(
        log[0].raw_path,
        "/calendar/v3/calendars/me@example.com/events"
    );
    assert_eq!(log[0].q("conferenceDataVersion"), Some("1"));
    let body = log[0].json();
    assert_eq!(body["summary"], "Standup");
    assert_eq!(
        body["conferenceData"]["createRequest"]["conferenceSolutionKey"]["type"],
        "hangoutsMeet"
    );
    assert_eq!(log[0].headers["content-type"], "application/json");
    assert_eq!(log[1].q("conferenceDataVersion"), Some("0"));
    assert!(log[1].json().get("conferenceData").is_none());

    // Update: PATCH, version 0 (an existing call is never touched).
    let mut p = payload("Lunch (moved)", false);
    p.all_day = true;
    let updated = g.update_event("me@example.com", &plain.id, &p).unwrap();
    assert_eq!(updated.summary.as_deref(), Some("Lunch (moved)"));
    let log = mock.take_log();
    assert_eq!(log[0].method, "PATCH");
    assert_eq!(log[0].q("conferenceDataVersion"), Some("0"));
    assert_eq!(
        log[0].json()["start"],
        json!({"date": "2026-02-05", "dateTime": null, "timeZone": null})
    );

    // Quick add: the regression the mock would have caught (HTTP 411).
    let q = g
        .quick_add("me@example.com", "Coffee tomorrow 1pm")
        .unwrap();
    assert_eq!(q.summary.as_deref(), Some("Coffee tomorrow 1pm"));
    let log = mock.take_log();
    assert_eq!(
        log[0].raw_path,
        "/calendar/v3/calendars/me@example.com/events/quickAdd"
    );
    assert_eq!(
        log[0].headers.get("content-length").map(String::as_str),
        Some("0")
    );

    // Delete: 204 with an empty body is success.
    g.delete_event("me@example.com", &q.id).unwrap();
    assert_eq!(mock.take_log()[0].method, "DELETE");
    // Errors carry Google's message.
    let err = g.get_event("me@example.com", &q.id).unwrap_err();
    assert_eq!(err, ApiError::Api("HTTP 404: Not Found".into()));
}

#[test]
fn moving_patches_only_the_times() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "move");
    g.list_calendars().unwrap();
    let ev = g.create_event(&payload("Standup", false)).unwrap();
    mock.take_log();
    let at = |t: &str| EventTime {
        date_time: Some(t.into()),
        ..Default::default()
    };
    let moved = g
        .move_event(
            "me@example.com",
            &ev.id,
            &at("2026-02-05T09:30:00+00:00"),
            &at("2026-02-05T10:30:00+00:00"),
            true,
        )
        .unwrap();
    assert_eq!(
        moved.start.date_time.as_deref(),
        Some("2026-02-05T09:30:00+00:00")
    );
    assert_eq!(
        moved.summary.as_deref(),
        Some("Standup"),
        "nothing else changes"
    );
    let log = mock.take_log();
    assert_eq!(log.len(), 1, "one request");
    assert_eq!(log[0].method, "PATCH");
    assert_eq!(log[0].q("sendUpdates"), Some("all"));
    assert_eq!(
        log[0].json(),
        json!({
            "start": {"dateTime": "2026-02-05T09:30:00+00:00"},
            "end": {"dateTime": "2026-02-05T10:30:00+00:00"},
        })
    );
    // Without guests to tell, nobody is emailed.
    g.move_event(
        "me@example.com",
        &ev.id,
        &at("2026-02-05T09:00:00+00:00"),
        &at("2026-02-05T10:00:00+00:00"),
        false,
    )
    .unwrap();
    assert_eq!(mock.take_log()[0].q("sendUpdates"), Some("none"));
}

#[test]
fn rsvp_sends_only_your_answer_guarded_by_etag() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "rsvp");
    g.list_calendars().unwrap();
    mock.take_log();

    let ev = g
        .respond("me@example.com", "inv", "declined", None)
        .unwrap();
    assert!(ev.declined_by_me());
    let log = mock.take_log();
    let methods: Vec<&str> = log.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(methods, ["GET", "PATCH"], "fresh read, then the change");
    assert_eq!(log[1].headers["if-match"], "\"1\"");
    assert_eq!(
        log[1].json(),
        json!({"attendees": [
            {"email": "boss@example.com", "organizer": true, "responseStatus": "accepted"},
            {"email": "me@example.com", "self": true, "responseStatus": "declined",
             "optional": true},
            {"email": "sam@example.com", "responseStatus": "tentative", "additionalGuests": 1},
        ]}),
        "only attendees, every other field as read (a new answer drops the old note)"
    );
    // Declining with a note for the organizer.
    g.respond("me@example.com", "inv", "declined", Some("Out sick, sorry"))
        .unwrap();
    let log = mock.take_log();
    assert_eq!(
        log[1].json()["attendees"][1]["comment"],
        json!("Out sick, sorry")
    );

    // Someone changes the event between our read and write: refused.
    mock.st().bump_etag_after_get = true;
    let err = g
        .respond("me@example.com", "inv", "accepted", None)
        .unwrap_err();
    assert_eq!(
        err,
        ApiError::Api("the event changed meanwhile — try again".into())
    );
    mock.st().bump_etag_after_get = false;
    // Not a guest: nothing is sent.
    let solo = g.create_event(&payload("Focus", false)).unwrap();
    mock.take_log();
    let err = g
        .respond("me@example.com", &solo.id, "accepted", None)
        .unwrap_err();
    assert_eq!(
        err,
        ApiError::Api("you are not a guest of this event".into())
    );
    assert!(mock.take_log().iter().all(|r| r.method == "GET"));
}

#[test]
fn the_app_end_to_end_against_the_mock() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "app");
    let today = NaiveDate::from_ymd_opt(2026, 3, 4).unwrap();
    let mut app = App::new(today, Box::new(|| AuthState::Connected));
    app.refresh();
    loop {
        let jobs = app.take_jobs();
        if jobs.is_empty() {
            break;
        }
        for job in jobs {
            let r = execute(&mut g, job);
            app.apply(r);
        }
    }
    assert_eq!(app.status, "Calendar refreshed.");
    assert_eq!(app.calendars().len(), 3);
    let names: Vec<_> = app.view().iter().map(|r| r.summary.clone()).collect();
    assert_eq!(names, ["Holi"], "the holiday calendar's event, on its day");
}

#[test]
fn search_asks_google_with_q_and_caps_the_pages() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "search");
    g.list_calendars().unwrap();
    mock.take_log();
    let from = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let to = from + Duration::days(365);
    let hits = g.search(HOLIDAYS, "HOLI", from, to).unwrap();
    let names: Vec<_> = hits.iter().filter_map(|e| e.summary.clone()).collect();
    assert_eq!(names, ["Holi"]);
    let log = mock.take_log();
    assert_eq!(log[0].q("q"), Some("HOLI"));
    assert_eq!(log[0].q("singleEvents"), Some("true"));
    assert_eq!(log[0].q("maxResults"), Some("250"));

    // A word in every event: the pages stop at the cap.
    let many: Vec<Value> = (0..9)
        .map(|i| {
            json!({"id": format!("x{i}"), "summary": "Sync",
                        "start": {"date": "2026-02-02"}, "end": {"date": "2026-02-03"}})
        })
        .collect();
    mock.st().events.insert("me@example.com".into(), many);
    let hits = g.search("me@example.com", "sync", from, to).unwrap();
    assert_eq!(hits.len(), 2 * tcali::calendar::SEARCH_MAX_PAGES);
    assert_eq!(mock.take_log().len(), tcali::calendar::SEARCH_MAX_PAGES);
}

#[test]
fn guests_are_invited_and_merged_without_losing_answers() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "guests");
    g.list_calendars().unwrap();
    mock.take_log();

    let mut p = payload("Review", false);
    p.guests = Some(vec!["sam@example.com".into()]);
    p.notify = true;
    p.repeat = Some("RRULE:FREQ=WEEKLY".into());
    let ev = g.create_event(&p).unwrap();
    let log = mock.take_log();
    assert_eq!(log[0].q("sendUpdates"), Some("all"));
    assert_eq!(
        log[0].json()["attendees"],
        json!([{"email": "sam@example.com"}])
    );
    assert_eq!(log[0].json()["recurrence"], json!(["RRULE:FREQ=WEEKLY"]));

    // Sam says yes; then Ana is added, quietly.
    {
        let mut st = mock.st();
        let list = st.events.get_mut("me@example.com").unwrap();
        let e = list.iter_mut().find(|e| e["id"] == ev.id.as_str()).unwrap();
        e["attendees"][0]["responseStatus"] = json!("accepted");
        e["etag"] = json!("\"7\"");
    }
    let mut p = payload("Review", false);
    p.guests = Some(vec!["sam@example.com".into(), "ana@example.com".into()]);
    let updated = g.update_event("me@example.com", &ev.id, &p).unwrap();
    assert_eq!(updated.attendees[0].response_status, "accepted");
    let log = mock.take_log();
    let methods: Vec<&str> = log.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(methods, ["GET", "PATCH"], "fresh read, then the change");
    assert_eq!(log[1].headers["if-match"], "\"7\"");
    assert_eq!(log[1].q("sendUpdates"), Some("none"));
    assert_eq!(
        log[1].json()["attendees"],
        json!([
            {"email": "sam@example.com", "responseStatus": "accepted"},
            {"email": "ana@example.com"},
        ])
    );

    // Guests untouched: no read, no attendees, no etag guard needed.
    g.update_event("me@example.com", &ev.id, &payload("Review!", false))
        .unwrap();
    let log = mock.take_log();
    assert_eq!(log.len(), 1);
    assert!(log[0].json().get("attendees").is_none());
    assert!(!log[0].headers.contains_key("if-match"));

    // A concurrent change between read and write is refused.
    mock.st().bump_etag_after_get = true;
    let err = g.update_event("me@example.com", &ev.id, &p).unwrap_err();
    assert_eq!(
        err,
        ApiError::Api("the event changed meanwhile — try again".into())
    );
}

#[test]
fn special_events_are_created_and_their_place_edited() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "special");
    g.list_calendars().unwrap();
    mock.take_log();
    let mut p = payload("Focus", false);
    p.kind = tcali::model::Kind::FocusTime;
    g.create_event(&p).unwrap();
    let log = mock.take_log();
    let body = log[0].json();
    assert_eq!(body["eventType"], "focusTime");
    assert!(body.get("attendees").is_none());

    let mut p = payload("Office", false);
    p.kind = tcali::model::Kind::Office;
    p.location = Some("Building 4".into());
    let ev = g.create_event(&p).unwrap();
    let body = mock.take_log()[0].json();
    assert_eq!(body["eventType"], "workingLocation");
    assert_eq!(
        body["workingLocationProperties"]["officeLocation"]["label"],
        "Building 4"
    );
    assert!(body.get("location").is_none());

    p.location = Some("Building 7".into());
    g.update_event("me@example.com", &ev.id, &p).unwrap();
    let log = mock.take_log();
    let patch = log.last().unwrap().json();
    assert!(patch.get("eventType").is_none());
    assert_eq!(
        patch["workingLocationProperties"]["officeLocation"]["label"],
        "Building 7"
    );
}

#[test]
fn you_are_listed_as_organizer_with_your_guests() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "organizer");
    g.list_calendars().unwrap();
    mock.take_log();
    let mut p = payload("Sync", false);
    p.guests = Some(vec!["b@example.com".into()]);
    p.me = Some("me@example.com".into());
    let ev = g.create_event(&p).unwrap();
    assert_eq!(
        mock.take_log()[0].json()["attendees"],
        json!([
            {"email": "me@example.com", "responseStatus": "accepted"},
            {"email": "b@example.com"},
        ])
    );

    // An event you organize that has no guests yet: adding one adds you.
    {
        let mut st = mock.st();
        let list = st.events.get_mut("me@example.com").unwrap();
        let e = list.iter_mut().find(|e| e["id"] == ev.id.as_str()).unwrap();
        e["attendees"] = json!([]);
        e["organizer"] = json!({"email": "me@example.com", "self": true});
    }
    p.me = None; // edits go by Google's organizer
    p.guests = Some(vec!["c@example.com".into()]);
    g.update_event("me@example.com", &ev.id, &p).unwrap();
    let log = mock.take_log();
    assert_eq!(
        log.last().unwrap().json()["attendees"],
        json!([
            {"email": "me@example.com", "responseStatus": "accepted"},
            {"email": "c@example.com"},
        ])
    );
    // Every guest removed: you go too, as on Google's page.
    {
        let mut st = mock.st();
        let list = st.events.get_mut("me@example.com").unwrap();
        let e = list.iter_mut().find(|e| e["id"] == ev.id.as_str()).unwrap();
        e["attendees"] = json!([
            {"email": "me@example.com", "self": true, "organizer": true, "responseStatus": "accepted"},
            {"email": "c@example.com"},
        ]);
    }
    p.guests = Some(vec![]);
    g.update_event("me@example.com", &ev.id, &p).unwrap();
    let log = mock.take_log();
    assert_eq!(log.last().unwrap().json()["attendees"], json!([]));

    // Someone else's event: adding a guest doesn't add you.
    {
        let mut st = mock.st();
        let list = st.events.get_mut("me@example.com").unwrap();
        let e = list.iter_mut().find(|e| e["id"] == ev.id.as_str()).unwrap();
        e["attendees"] = json!([]);
        e["organizer"] = json!({"email": "boss@example.com"});
    }
    p.guests = Some(vec!["c@example.com".into()]);
    g.update_event("me@example.com", &ev.id, &p).unwrap();
    let log = mock.take_log();
    assert_eq!(
        log.last().unwrap().json()["attendees"],
        json!([{"email": "c@example.com"}])
    );
}

#[test]
fn optional_guests_are_marked_and_unmarked() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "optional");
    g.list_calendars().unwrap();
    mock.take_log();
    let mut p = payload("Review", false);
    p.guests = Some(vec!["sam@example.com".into(), "ana@example.com".into()]);
    p.optional = vec!["ana@example.com".into()];
    let ev = g.create_event(&p).unwrap();
    let log = mock.take_log();
    assert_eq!(
        log[0].json()["attendees"],
        json!([{"email": "sam@example.com"}, {"email": "ana@example.com", "optional": true}])
    );
    // Sam optional, Ana required: answers kept, marks swapped.
    {
        let mut st = mock.st();
        let list = st.events.get_mut("me@example.com").unwrap();
        let e = list.iter_mut().find(|e| e["id"] == ev.id.as_str()).unwrap();
        e["attendees"][1]["responseStatus"] = json!("accepted");
    }
    p.optional = vec!["sam@example.com".into()];
    g.update_event("me@example.com", &ev.id, &p).unwrap();
    let log = mock.take_log();
    assert_eq!(
        log[1].json()["attendees"],
        json!([
            {"email": "sam@example.com", "optional": true},
            {"email": "ana@example.com", "responseStatus": "accepted"},
        ])
    );
}

#[test]
fn a_room_is_booked_changed_and_removed() {
    const A: &str = "c_a@resource.calendar.google.com";
    const B: &str = "c_b@resource.calendar.google.com";
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "rooms");
    g.list_calendars().unwrap();
    mock.take_log();

    // A new event with a guest and room A.
    let mut p = payload("Review", false);
    p.guests = Some(vec!["sam@example.com".into()]);
    p.room = Some(Some(A.into()));
    let ev = g.create_event(&p).unwrap();
    let log = mock.take_log();
    assert_eq!(
        log[0].json()["attendees"],
        json!([{"email": "sam@example.com"}, {"email": A, "resource": true}])
    );

    // Room A accepts and Sam says yes; then room B instead: Sam and his
    // answer stay, guests untouched.
    {
        let mut st = mock.st();
        let list = st.events.get_mut("me@example.com").unwrap();
        let e = list.iter_mut().find(|e| e["id"] == ev.id.as_str()).unwrap();
        e["attendees"][0]["responseStatus"] = json!("accepted");
        e["attendees"][1]["responseStatus"] = json!("accepted");
    }
    let mut p = payload("Review", false);
    p.room = Some(Some(B.into()));
    g.update_event("me@example.com", &ev.id, &p).unwrap();
    let log = mock.take_log();
    let methods: Vec<&str> = log.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(methods, ["GET", "PATCH"]);
    assert_eq!(
        log[1].json()["attendees"],
        json!([
            {"email": "sam@example.com", "responseStatus": "accepted"},
            {"email": B, "resource": true},
        ])
    );

    // No room any more.
    let mut p = payload("Review", false);
    p.room = Some(None);
    g.update_event("me@example.com", &ev.id, &p).unwrap();
    let log = mock.take_log();
    assert_eq!(
        log[1].json()["attendees"],
        json!([{"email": "sam@example.com", "responseStatus": "accepted"}])
    );
}

#[test]
fn ending_a_series_cuts_its_rule_or_deletes_it() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "series");
    g.list_calendars().unwrap();
    mock.st().events.insert(
        "me@example.com".into(),
        vec![json!({
            "id": "ser", "etag": "\"5\"", "summary": "Weekly sync",
            "start": {"dateTime": "2026-02-02T09:00:00+05:30", "timeZone": "Asia/Kolkata"},
            "end": {"dateTime": "2026-02-02T09:30:00+05:30", "timeZone": "Asia/Kolkata"},
            "recurrence": ["RRULE:FREQ=WEEKLY;COUNT=10"],
        })],
    );
    mock.take_log();
    let at = |t: &str| EventTime {
        date_time: Some(t.into()),
        ..Default::default()
    };
    g.end_series("me@example.com", "ser", &at("2026-02-16T09:00:00+05:30"))
        .unwrap();
    let log = mock.take_log();
    let methods: Vec<&str> = log.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(methods, ["GET", "PATCH"]);
    assert_eq!(log[1].headers["if-match"], "\"5\"");
    assert_eq!(
        log[1].json(),
        json!({"recurrence": ["RRULE:FREQ=WEEKLY;UNTIL=20260216T032959Z"]}),
        "only the rule changes"
    );

    // From the first occurrence: nothing would be left, so it all goes.
    g.end_series("me@example.com", "ser", &at("2026-02-02T03:30:00Z"))
        .unwrap();
    let log = mock.take_log();
    let methods: Vec<&str> = log.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(methods, ["GET", "DELETE"]);
    assert!(mock.st().events["me@example.com"].is_empty());
}

#[test]
fn free_busy_asks_for_everyone_at_once() {
    let mock = Mock::start();
    seed(&mock);
    mock.st().busy.insert(
        "sam@example.com".into(),
        vec![json!({"start": "2026-02-03T09:00:00Z", "end": "2026-02-03T10:30:00Z"})],
    );
    let (mut g, _) = client(&mock, "freebusy");
    g.list_calendars().unwrap();
    mock.take_log();
    let from = Utc.with_ymd_and_hms(2026, 2, 3, 0, 0, 0).unwrap();
    let ids = vec!["sam@example.com".to_string(), "x@other.org".to_string()];
    let a = g.free_busy(&ids, from, from + Duration::days(14)).unwrap();
    assert_eq!(a.len(), 2);
    assert_eq!(a[0].busy.len(), 1);
    assert_eq!(a[0].busy[0].1.to_rfc3339(), "2026-02-03T10:30:00+00:00");
    assert_eq!(a[1].error.as_deref(), Some("not shared with you"));
    let log = mock.take_log();
    assert_eq!(log.len(), 1, "one call for both");
    assert_eq!(
        (log[0].method.as_str(), log[0].raw_path.as_str()),
        ("POST", "/calendar/v3/freeBusy")
    );
    assert_eq!(
        log[0].json(),
        json!({
            "timeMin": "2026-02-03T00:00:00+00:00",
            "timeMax": "2026-02-17T00:00:00+00:00",
            "items": [{"id": "sam@example.com"}, {"id": "x@other.org"}],
        })
    );
}

#[test]
fn guest_history_asks_only_for_guests_and_pages() {
    let mock = Mock::start();
    seed(&mock);
    let (mut g, _) = client(&mock, "guest-history");
    g.list_calendars().unwrap(); // get the token refresh out of the way
    mock.take_log();
    let from = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let evs = g
        .list_guests(HOLIDAYS, from, from + Duration::days(120))
        .unwrap();
    assert_eq!(evs.len(), 3, "both pages");
    let log = mock.take_log();
    assert_eq!(log.len(), 2);
    let r = &log[0];
    assert_eq!(r.path[3], HOLIDAYS);
    assert_eq!(r.q("singleEvents"), Some("true"));
    assert_eq!(
        r.q("fields"),
        Some("nextPageToken,items(id,start,end,attendees(email,displayName,self,resource))")
    );
    assert!(log[1].q("pageToken").is_some(), "the second page");
}
