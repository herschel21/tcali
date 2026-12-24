//! Google Calendar v3 access behind the [`CalendarBackend`] trait.
//!
//! Every method is blocking (network I/O): the TUI calls them only from its
//! worker thread. Tests substitute a fake backend; nothing in the test suite
//! talks to Google.

use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use serde_json::{Value, json};

use crate::auth::{self, AuthError, Paths};
use crate::model::{CalendarInfo, Event, EventPayload, EventTime, Kind, Reminder};

/// Google Calendar API v3 root.
pub const API_BASE: &str = "https://www.googleapis.com/calendar/v3";

/// Largest API answer read (a page of 2500 events with long descriptions
/// is a few MB). Others' calendars are what makes answers big: one stuffed
/// with huge events can't run TCALI out of memory.
pub const MAX_REPLY_BYTES: u64 = 32 * 1024 * 1024;

/// Most events loaded from one calendar in one go (a range, a year of guest
/// lists, a search): far past any real calendar (a year at this limit is
/// ~68 events a day). Past it that calendar fails to load, the others don't.
pub const MAX_LIST_ITEMS: usize = 25_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// Credentials missing or sign-in/refresh failed.
    Auth(String),
    /// Any other API/network failure.
    Api(String),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::Auth(m) | ApiError::Api(m) => f.write_str(m),
        }
    }
}

impl From<AuthError> for ApiError {
    fn from(e: AuthError) -> Self {
        ApiError::Auth(e.0)
    }
}

/// Every event call names its calendar (`primary` or a calendar id from
/// [`CalendarBackend::list_calendars`]).
pub trait CalendarBackend {
    /// The user's calendar list (own, shared and subscribed).
    fn list_calendars(&mut self) -> Result<Vec<CalendarInfo>, ApiError>;
    /// All events overlapping `[from, to)`, in start order (recurring events
    /// expanded into their instances).
    fn list_range(
        &mut self,
        cal: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Event>, ApiError>;
    fn get_event(&mut self, cal: &str, id: &str) -> Result<Event, ApiError>;
    /// Creates in `payload.calendar`.
    fn create_event(&mut self, payload: &EventPayload) -> Result<Event, ApiError>;
    fn update_event(
        &mut self,
        cal: &str,
        id: &str,
        payload: &EventPayload,
    ) -> Result<Event, ApiError>;
    fn delete_event(&mut self, cal: &str, id: &str) -> Result<(), ApiError>;
    /// Create an event from a sentence ("Lunch with Sam tomorrow 1pm"),
    /// parsed by Google.
    fn quick_add(&mut self, cal: &str, text: &str) -> Result<Event, ApiError>;
    /// Set your own RSVP (`accepted`, `tentative`, `declined`) on one event
    /// (one occurrence, for a recurring event), with `note` for the
    /// organizer (none: any earlier note is taken off).
    fn respond(
        &mut self,
        cal: &str,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<Event, ApiError>;
    /// Give an event (or one occurrence) new start and end times, nothing
    /// else; `notify`: email the guests about it.
    fn move_event(
        &mut self,
        cal: &str,
        id: &str,
        start: &EventTime,
        end: &EventTime,
        notify: bool,
    ) -> Result<Event, ApiError>;
    /// Events in `[from, to)` matching `query` (Google searches titles,
    /// descriptions, locations and guests), in start order.
    fn search(
        &mut self,
        cal: &str,
        query: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Event>, ApiError>;
    /// "Delete this and following": end series `series_id` just before the
    /// occurrence originally at `from` (or delete it all, from its first).
    fn end_series(&mut self, cal: &str, series_id: &str, from: &EventTime) -> Result<(), ApiError>;
    /// Events in `[from, to)` with only what [`crate::people`] needs: id,
    /// time and guests (a year of them, so as little as possible).
    fn list_guests(
        &mut self,
        cal: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Event>, ApiError> {
        self.list_range(cal, from, to)
    }
    /// When are these people (emails) or calendars busy in `[from, to)`?
    fn free_busy(
        &mut self,
        ids: &[String],
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Availability>, ApiError>;
}

/// One person's (or calendar's) busy times, from Google's free/busy check.
#[derive(Debug, Clone, PartialEq)]
pub struct Availability {
    pub id: String,
    pub busy: Vec<(DateTime<Utc>, DateTime<Utc>)>,
    /// Why their times are unknown ("not shared with you", …).
    pub error: Option<String>,
}

/// Read a `freeBusy` answer, one entry per asked id, in the order asked.
pub fn parse_free_busy(v: &Value, ids: &[String]) -> Vec<Availability> {
    let instant = |b: &Value, k: &str| {
        b.get(k)
            .and_then(Value::as_str)
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|t| t.with_timezone(&Utc))
    };
    ids.iter()
        .map(|id| {
            let Some(entry) = v.get("calendars").and_then(|c| c.get(id)) else {
                return Availability {
                    id: id.clone(),
                    busy: Vec::new(),
                    error: Some("no answer from Google".into()),
                };
            };
            let error = entry
                .get("errors")
                .and_then(Value::as_array)
                .and_then(|e| e.first())
                .map(|e| match e.get("reason").and_then(Value::as_str) {
                    Some("notFound") => "not shared with you".to_string(),
                    Some(r) => r.to_string(),
                    None => "unknown error".to_string(),
                });
            let busy = entry
                .get("busy")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|b| Some((instant(b, "start")?, instant(b, "end")?)))
                        .collect()
                })
                .unwrap_or_default();
            Availability {
                id: id.clone(),
                busy,
                error,
            }
        })
        .collect()
}

/// Search results per calendar are capped (a daily meeting over two years
/// is ~500 hits on its own).
pub const SEARCH_MAX_PAGES: usize = 2;

/// The guest list to send when it changes: Google replaces the whole array,
/// so guests who stay are sent back exactly as read (answers, `optional`,
/// comments…), new ones are added, and removed ones dropped. You, the
/// organizer and rooms are always kept.
pub fn merge_attendees(raw_event: &Value, emails: &[String], optional: &[String]) -> Value {
    let is_optional = |e: &str| optional.iter().any(|o| o.eq_ignore_ascii_case(e));
    let current: Vec<Value> = raw_event
        .get("attendees")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let email_of = |a: &Value| {
        a.get("email")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    let flag = |a: &Value, k: &str| a.get(k).and_then(Value::as_bool) == Some(true);
    let wanted: Vec<String> = emails.iter().map(|e| e.to_ascii_lowercase()).collect();
    let mut out: Vec<Value> = current
        .iter()
        .filter(|a| {
            flag(a, "self")
                || flag(a, "organizer")
                || flag(a, "resource")
                || wanted.contains(&email_of(a))
        })
        .cloned()
        .map(|mut a| {
            // Guests in the list get the optional mark the form gave them.
            let email = email_of(&a);
            if wanted.contains(&email)
                && !flag(&a, "resource")
                && let Some(o) = a.as_object_mut()
            {
                if is_optional(&email) {
                    o.insert("optional".into(), json!(true));
                } else {
                    o.remove("optional");
                }
            }
            a
        })
        .collect();
    for e in emails {
        if !current
            .iter()
            .any(|a| email_of(a) == e.to_ascii_lowercase())
        {
            out.push(if is_optional(e) {
                json!({ "email": e, "optional": true })
            } else {
                json!({ "email": e })
            });
        }
    }
    Value::Array(out)
}

/// When you (`me`) organize the event: `list` with you on it, accepted, if
/// it has anyone else (guests or a room), as Google's own page does, and
/// empty if only you would be left. Without `me`, `list` as it is.
pub fn with_me(list: Value, me: Option<&str>) -> Value {
    let Some(me) = me else {
        return list;
    };
    let Value::Array(mut list) = list else {
        return json!([]);
    };
    let is_me = |a: &Value| {
        a.get("self").and_then(Value::as_bool) == Some(true)
            || a.get("email")
                .and_then(Value::as_str)
                .is_some_and(|e| e.eq_ignore_ascii_case(me))
    };
    if list.iter().all(is_me) {
        return json!([]);
    }
    if !list.iter().any(is_me) {
        list.insert(0, json!({ "email": me, "responseStatus": "accepted" }));
    }
    Value::Array(list)
}

/// A guest list with its rooms replaced by `room` (none when `None`).
pub fn set_room(attendees: Value, room: Option<&str>) -> Value {
    let is_room = |a: &Value| {
        a.get("resource").and_then(Value::as_bool) == Some(true)
            || a.get("email")
                .and_then(Value::as_str)
                .is_some_and(crate::rooms::is_room)
    };
    let mut list: Vec<Value> = match attendees {
        Value::Array(v) => v.into_iter().filter(|a| !is_room(a)).collect(),
        _ => Vec::new(),
    };
    if let Some(room) = room {
        list.push(json!({ "email": room, "resource": true }));
    }
    Value::Array(list)
}

/// A series' rules, cut to end just before the occurrence originally
/// starting at `from`: each `RRULE` loses its `COUNT` / `UNTIL` and gets
/// an `UNTIL` one second (timed) or one day (all-day) earlier, in the form
/// RFC 5545 requires (UTC for timed events). Other lines are kept.
pub fn cut_recurrence(recurrence: &[String], from: &EventTime) -> Option<Vec<String>> {
    let until = if let Some(dt) = from.date_time.as_deref() {
        let t = DateTime::parse_from_rfc3339(dt).ok()?.with_timezone(&Utc) - Duration::seconds(1);
        t.format("%Y%m%dT%H%M%SZ").to_string()
    } else {
        let d = NaiveDate::parse_from_str(from.date.as_deref()?, "%Y-%m-%d").ok()?;
        (d - Duration::days(1)).format("%Y%m%d").to_string()
    };
    Some(
        recurrence
            .iter()
            .map(|line| match line.strip_prefix("RRULE:") {
                Some(rule) => {
                    let mut parts: Vec<&str> = rule
                        .split(';')
                        .filter(|p| {
                            let key = p.split('=').next().unwrap_or("").to_ascii_uppercase();
                            key != "COUNT" && key != "UNTIL" && !p.is_empty()
                        })
                        .collect();
                    let until = format!("UNTIL={until}");
                    parts.push(&until);
                    format!("RRULE:{}", parts.join(";"))
                }
                None => line.clone(),
            })
            .collect(),
    )
}

/// Does the occurrence at `from` start the series (nothing would be left
/// before it)? Compares instants (timed) or dates (all-day).
fn is_first_occurrence(series_start: &Value, from: &EventTime) -> bool {
    let instant = |v: Option<&str>| v.and_then(|s| DateTime::parse_from_rfc3339(s).ok());
    match (
        instant(series_start.get("dateTime").and_then(Value::as_str)),
        instant(from.date_time.as_deref()),
    ) {
        (Some(a), Some(b)) => b <= a,
        _ => match (
            series_start.get("date").and_then(Value::as_str),
            from.date.as_deref(),
        ) {
            (Some(a), Some(b)) => b <= a,
            _ => false,
        },
    }
}

/// The PATCH body that changes only your own response, built from the
/// event's raw JSON: Google replaces the whole guest list, so every guest is
/// sent back exactly as read (fields TCALI does not model, like `optional`
/// or `comment`, included) with just your `responseStatus` changed. `None`
/// if you are not a guest.
pub fn rsvp_body(raw_event: &Value, status: &str, note: Option<&str>) -> Option<Value> {
    let mut attendees = raw_event.get("attendees")?.as_array()?.clone();
    let me = attendees
        .iter_mut()
        .find(|a| a.get("self").and_then(Value::as_bool) == Some(true))?;
    // A note goes with the answer. A different answer without one drops
    // the old note: "Out sick" must not stay on a later "yes".
    let changed = me.get("responseStatus").and_then(Value::as_str) != Some(status);
    match note.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => me["comment"] = json!(n.chars().take(MAX_NOTE_CHARS).collect::<String>()),
        None if changed => {
            if let Some(o) = me.as_object_mut() {
                o.remove("comment");
            }
        }
        None => {}
    }
    me["responseStatus"] = json!(status);
    Some(json!({ "attendees": attendees }))
}

/// The longest note sent with an answer.
pub const MAX_NOTE_CHARS: usize = 500;

/// The body that moves an event: its new `start` and `end`, nothing else.
pub fn move_body(start: &EventTime, end: &EventTime) -> Value {
    json!({ "start": start, "end": end })
}

/// IANA name of the system timezone (e.g. `Asia/Kolkata`), if known.
pub fn local_tz_name() -> Option<String> {
    iana_time_zone::get_timezone().ok()
}

fn local_rfc3339(naive: NaiveDateTime) -> Result<String, ApiError> {
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| dt.to_rfc3339())
        .ok_or_else(|| ApiError::Api(format!("{naive} does not exist in the local timezone")))
}

/// Request body for insert (`for_patch = false`) or patch (`true`).
///
/// Patch bodies explicitly null the unused `date`/`dateTime` key so switching
/// an event between all-day and timed works, and always send `description`
/// so clearing it in the form actually clears it.
pub fn event_body(p: &EventPayload, for_patch: bool) -> Result<Value, ApiError> {
    let (start, end) = if p.all_day {
        // Google: all-day end date is exclusive — day after the last day.
        let s = p.start.date().format("%Y-%m-%d").to_string();
        let e = (p.end.date() + Duration::days(1))
            .format("%Y-%m-%d")
            .to_string();
        if for_patch {
            (
                json!({"date": s, "dateTime": null, "timeZone": null}),
                json!({"date": e, "dateTime": null, "timeZone": null}),
            )
        } else {
            (json!({"date": s}), json!({"date": e}))
        }
    } else {
        let tz = local_tz_name();
        let mk = |t: NaiveDateTime| -> Result<Value, ApiError> {
            let mut v = json!({"dateTime": local_rfc3339(t)?});
            if let Some(tz) = &tz {
                v["timeZone"] = json!(tz);
            }
            if for_patch {
                v["date"] = Value::Null;
            }
            Ok(v)
        };
        (mk(p.start)?, mk(p.end)?)
    };
    let mut body = json!({"summary": p.title, "start": start, "end": end});
    if for_patch || !p.description.is_empty() {
        body["description"] = json!(p.description);
    }
    if let Some(rule) = &p.repeat {
        body["recurrence"] = json!([rule]);
    }
    if let Some(place) = &p.location
        && (for_patch || !place.is_empty())
    {
        body["location"] = json!(place);
    }
    match p.reminder {
        None => {}
        // An update drops the old overrides (null clears a field).
        Some(Reminder::Default) if for_patch => {
            body["reminders"] = json!({"useDefault": true, "overrides": null})
        }
        Some(Reminder::Default) => body["reminders"] = json!({"useDefault": true}),
        Some(Reminder::Off) => body["reminders"] = json!({"useDefault": false, "overrides": []}),
        Some(Reminder::Before(m)) => {
            body["reminders"] = json!({
                "useDefault": false,
                "overrides": [{"method": "popup", "minutes": m}],
            })
        }
    }
    match &p.color {
        Some(Some(id)) => body["colorId"] = json!(id),
        Some(None) if for_patch => body["colorId"] = Value::Null,
        _ => {}
    }
    // New events list their guests (and room) here; an update merges them
    // with the current list (see `merge_attendees` and `set_room`).
    if !for_patch {
        let mut list: Vec<Value> = p
            .guests
            .iter()
            .flatten()
            .map(|e| {
                if p.optional.iter().any(|o| o.eq_ignore_ascii_case(e)) {
                    json!({ "email": e, "optional": true })
                } else {
                    json!({ "email": e })
                }
            })
            .collect();
        if let Some(Some(room)) = &p.room {
            list.push(json!({ "email": room, "resource": true }));
        }
        if let Value::Array(list) = with_me(Value::Array(list), p.me.as_deref())
            && !list.is_empty()
        {
            body["attendees"] = Value::Array(list);
        }
    }
    if p.add_meet {
        // Google creates the Meet link asynchronously from this request
        // (needs `conferenceDataVersion=1` on the call).
        body["conferenceData"] = json!({
            "createRequest": {
                "requestId": request_id(),
                "conferenceSolutionKey": {"type": "hangoutsMeet"},
            }
        });
    }
    if p.kind.is_special() {
        special_kind(&mut body, p, for_patch);
    }
    Ok(body)
}

/// An out-of-office, focus-time or working-location event: its type and
/// properties (Google can't change the type, so an edit only sends a
/// working location's place). They take no guests, call, room or colour.
fn special_kind(body: &mut Value, p: &EventPayload, for_patch: bool) {
    if let Some(o) = body.as_object_mut() {
        for k in [
            "attendees",
            "conferenceData",
            "location",
            "reminders",
            "colorId",
        ] {
            o.remove(k);
        }
    }
    let place = p.location.clone().unwrap_or_default();
    if for_patch {
        if p.kind.is_location() {
            body["workingLocationProperties"] = working_location(p.kind, &place);
        }
        return;
    }
    body["eventType"] = json!(p.kind.event_type());
    match p.kind {
        Kind::OutOfOffice => {
            body["outOfOfficeProperties"] = json!({
                "autoDeclineMode": "declineOnlyNewConflictingInvitations",
                "declineMessage": "Declined because I am out of office",
            })
        }
        Kind::FocusTime => {
            body["focusTimeProperties"] = json!({
                "autoDeclineMode": "declineOnlyNewConflictingInvitations",
                "chatStatus": "doNotDisturb",
            })
        }
        Kind::Home | Kind::Office | Kind::Elsewhere => {
            body["workingLocationProperties"] = working_location(p.kind, &place);
            // Google needs these two for working locations.
            body["transparency"] = json!("transparent");
            body["visibility"] = json!("public");
        }
        Kind::Event => {}
    }
}

fn working_location(kind: Kind, place: &str) -> Value {
    match kind {
        Kind::Home => json!({"type": "homeOffice", "homeOffice": {}}),
        Kind::Office => json!({"type": "officeLocation", "officeLocation": {"label": place}}),
        _ => json!({"type": "customLocation", "customLocation": {"label": place}}),
    }
}

/// Unique id for a conference create request (Google dedupes on it).
fn request_id() -> String {
    let mut buf = [0u8; 12];
    if getrandom::fill(&mut buf).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        return format!("tcali-{nanos}");
    }
    format!(
        "tcali-{}",
        buf.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

/// The real Google Calendar client.
pub struct GoogleCalendar {
    http: reqwest::blocking::Client,
    paths: Paths,
    notify: Box<dyn Fn(&str) + Send>,
    base: String,
    /// Token endpoint replacing Google's (tests only; see `with_token_server`).
    token_server: Option<String>,
    /// [`MAX_REPLY_BYTES`] and [`MAX_LIST_ITEMS`] (smaller in tests).
    max_reply_bytes: u64,
    max_list_items: usize,
}

impl GoogleCalendar {
    /// `notify` receives progress messages (e.g. "sign in in your browser").
    pub fn new(paths: Paths, notify: Box<dyn Fn(&str) + Send>) -> Self {
        let http = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .expect("HTTP client");
        GoogleCalendar {
            http,
            paths,
            notify,
            base: API_BASE.to_string(),
            token_server: None,
            max_reply_bytes: MAX_REPLY_BYTES,
            max_list_items: MAX_LIST_ITEMS,
        }
    }

    /// Smaller size limits (tests: the real ones need megabytes).
    pub fn with_limits(mut self, max_reply_bytes: u64, max_list_items: usize) -> Self {
        self.max_reply_bytes = max_reply_bytes;
        self.max_list_items = max_list_items;
        self
    }

    /// Talk to another API root (the tests' local mock server).
    pub fn with_base_url(mut self, base: &str) -> Self {
        self.base = base.trim_end_matches('/').to_string();
        self
    }

    /// Refresh tokens at this endpoint (the tests' local mock server). The
    /// app never calls this: there, only Google's token servers are used,
    /// whatever `token.json` says.
    pub fn with_token_server(mut self, url: &str) -> Self {
        self.token_server = Some(url.to_string());
        self
    }

    /// `{base}/{segments…}`, each segment path-escaped (calendar ids hold
    /// `@` and `#`; event ids are opaque).
    fn url(&self, segments: &[&str]) -> String {
        let mut url = url::Url::parse(&self.base).expect("valid API base URL");
        url.path_segments_mut()
            .expect("API base URL has a path")
            .extend(segments);
        url.into()
    }

    fn events_url(&self, cal: &str) -> String {
        self.url(&["calendars", cal, "events"])
    }

    fn event_url(&self, cal: &str, id: &str) -> String {
        self.url(&["calendars", cal, "events", id])
    }

    /// Send a request with a bearer token; on HTTP 401 refresh once and retry.
    fn send(
        &mut self,
        build: &dyn Fn(&reqwest::blocking::Client, &str) -> reqwest::blocking::RequestBuilder,
    ) -> Result<Option<Value>, ApiError> {
        for attempt in 0..2 {
            let notify = &self.notify;
            let token = auth::get_access_token(
                &self.paths,
                &self.http,
                &|m| notify(m),
                self.token_server.as_deref(),
            )?;
            let resp = build(&self.http, &token)
                .send()
                .map_err(|e| ApiError::Api(e.without_url().to_string()))?;
            let status = resp.status();
            if status.as_u16() == 401 && attempt == 0 {
                auth::invalidate_access_token(&self.paths);
                continue;
            }
            let text = match auth::read_body(resp, self.max_reply_bytes) {
                Ok(text) => text,
                Err(e) if status.is_success() => {
                    return Err(ApiError::Api(format!("Google's {e}")));
                }
                // An error answer we couldn't read: its status says enough.
                Err(_) => String::new(),
            };
            if !status.is_success() {
                let msg = serde_json::from_str::<Value>(&text)
                    .ok()
                    .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
                    .unwrap_or_else(|| status.canonical_reason().unwrap_or("error").to_string());
                let msg = format!("HTTP {}: {msg}", status.as_u16());
                return Err(if status.as_u16() == 401 {
                    ApiError::Auth(msg)
                } else {
                    ApiError::Api(msg)
                });
            }
            if text.trim().is_empty() {
                return Ok(None);
            }
            return serde_json::from_str(&text)
                .map(Some)
                .map_err(|e| ApiError::Api(format!("bad API response: {e}")));
        }
        unreachable!("loop returns on the second attempt")
    }

    fn send_event(
        &mut self,
        build: &dyn Fn(&reqwest::blocking::Client, &str) -> reqwest::blocking::RequestBuilder,
    ) -> Result<Event, ApiError> {
        let v = self.send(build)?.unwrap_or(Value::Null);
        serde_json::from_value(v).map_err(|e| ApiError::Api(format!("bad event in response: {e}")))
    }
}

impl GoogleCalendar {
    /// GET every page of a list endpoint, up to `max_pages`.
    fn list_all(
        &mut self,
        url: &str,
        query: &[(&str, &str)],
        max_pages: usize,
    ) -> Result<Vec<Value>, ApiError> {
        let mut items = Vec::new();
        let mut page_token: Option<String> = None;
        for _ in 0..max_pages {
            let pt = page_token.clone();
            let page = self
                .send(&|http, tok| {
                    let mut q = query.to_vec();
                    if let Some(pt) = &pt {
                        q.push(("pageToken", pt.as_str()));
                    }
                    http.get(url).bearer_auth(tok).query(&q)
                })?
                .unwrap_or(Value::Null);
            if let Some(list) = page.get("items").and_then(Value::as_array) {
                items.extend(list.iter().cloned());
            }
            if items.len() > self.max_list_items {
                return Err(ApiError::Api(format!(
                    "too many events to load (over {})",
                    self.max_list_items
                )));
            }
            page_token = page
                .get("nextPageToken")
                .and_then(Value::as_str)
                .map(str::to_string);
            if page_token.is_none() {
                break;
            }
        }
        Ok(items)
    }
}

impl CalendarBackend for GoogleCalendar {
    fn list_calendars(&mut self) -> Result<Vec<CalendarInfo>, ApiError> {
        let url = self.url(&["users", "me", "calendarList"]);
        let items = self.list_all(&url, &[("maxResults", "250")], 20)?;
        Ok(items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect())
    }

    fn list_range(
        &mut self,
        cal: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Event>, ApiError> {
        let (time_min, time_max) = (from.to_rfc3339(), to.to_rfc3339());
        let url = self.events_url(cal);
        let items = self.list_all(
            &url,
            &[
                ("timeMin", time_min.as_str()),
                ("timeMax", time_max.as_str()),
                ("maxResults", "2500"),
                ("singleEvents", "true"),
                ("orderBy", "startTime"),
            ],
            20,
        )?;
        Ok(items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect())
    }

    fn list_guests(
        &mut self,
        cal: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Event>, ApiError> {
        let (time_min, time_max) = (from.to_rfc3339(), to.to_rfc3339());
        let url = self.events_url(cal);
        let items = self.list_all(
            &url,
            &[
                ("timeMin", time_min.as_str()),
                ("timeMax", time_max.as_str()),
                ("maxResults", "2500"),
                ("singleEvents", "true"),
                (
                    "fields",
                    "nextPageToken,items(id,start,end,attendees(email,displayName,self,resource))",
                ),
            ],
            20,
        )?;
        Ok(items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect())
    }

    fn get_event(&mut self, cal: &str, id: &str) -> Result<Event, ApiError> {
        let url = self.event_url(cal, id);
        self.send_event(&|http, tok| http.get(&url).bearer_auth(tok))
    }

    fn create_event(&mut self, payload: &EventPayload) -> Result<Event, ApiError> {
        let body = event_body(payload, false)?;
        let url = self.events_url(&payload.calendar);
        let version = if payload.add_meet { "1" } else { "0" };
        let updates = send_updates(payload);
        self.send_event(&|http, tok| {
            http.post(&url)
                .bearer_auth(tok)
                .query(&[("conferenceDataVersion", version), ("sendUpdates", updates)])
                .json(&body)
        })
    }

    fn update_event(
        &mut self,
        cal: &str,
        id: &str,
        payload: &EventPayload,
    ) -> Result<Event, ApiError> {
        let mut body = event_body(payload, true)?;
        let url = self.event_url(cal, id);
        // A new guest list is merged with a fresh copy of the current one,
        // guarded by its etag, so nobody's answer is lost or overwritten.
        let mut etag = None;
        if payload.guests.is_some() || payload.room.is_some() {
            let raw = self
                .send(&|http, tok| http.get(&url).bearer_auth(tok))?
                .unwrap_or(Value::Null);
            let mut list = match &payload.guests {
                Some(guests) => merge_attendees(&raw, guests, &payload.optional),
                None => raw.get("attendees").cloned().unwrap_or(json!([])),
            };
            if let Some(room) = &payload.room {
                list = set_room(list, room.as_deref());
            }
            // You, when you organize it, as Google's page lists the organizer.
            let organizer = raw
                .get("organizer")
                .filter(|o| o.get("self").and_then(Value::as_bool) == Some(true))
                .and_then(|o| o.get("email"))
                .and_then(Value::as_str);
            body["attendees"] = with_me(list, organizer);
            etag = raw.get("etag").and_then(Value::as_str).map(str::to_string);
        }
        // Version 1 only when adding Meet: with 0 Google ignores
        // conferenceData, and with 1 a body without it leaves the call alone.
        let version = if payload.add_meet { "1" } else { "0" };
        let updates = send_updates(payload);
        self.send_event(&|http, tok| {
            let mut req = http
                .patch(&url)
                .bearer_auth(tok)
                .query(&[("conferenceDataVersion", version), ("sendUpdates", updates)])
                .json(&body);
            if let Some(etag) = &etag {
                req = req.header("If-Match", etag);
            }
            req
        })
        .map_err(changed_meanwhile)
    }

    fn delete_event(&mut self, cal: &str, id: &str) -> Result<(), ApiError> {
        let url = self.event_url(cal, id);
        self.send(&|http, tok| http.delete(&url).bearer_auth(tok))
            .map(|_| ())
    }

    fn quick_add(&mut self, cal: &str, text: &str) -> Result<Event, ApiError> {
        let url = self.events_url(cal);
        self.send_event(&|http, tok| quick_add_request(http, &url, tok, text))
    }

    fn move_event(
        &mut self,
        cal: &str,
        id: &str,
        start: &EventTime,
        end: &EventTime,
        notify: bool,
    ) -> Result<Event, ApiError> {
        let url = self.event_url(cal, id);
        let body = move_body(start, end);
        let updates = if notify { "all" } else { "none" };
        self.send_event(&|http, tok| {
            http.patch(&url)
                .bearer_auth(tok)
                .query(&[("sendUpdates", updates)])
                .json(&body)
        })
    }

    fn respond(
        &mut self,
        cal: &str,
        id: &str,
        status: &str,
        note: Option<&str>,
    ) -> Result<Event, ApiError> {
        // Read-modify-write on a fresh copy, guarded by its etag, so other
        // guests' answers are never overwritten with stale ones.
        let url = self.event_url(cal, id);
        let raw = self
            .send(&|http, tok| http.get(&url).bearer_auth(tok))?
            .unwrap_or(Value::Null);
        let body = rsvp_body(&raw, status, note)
            .ok_or_else(|| ApiError::Api("you are not a guest of this event".into()))?;
        let etag = raw.get("etag").and_then(Value::as_str).map(str::to_string);
        self.send_event(&|http, tok| {
            let mut req = http.patch(&url).bearer_auth(tok).json(&body);
            if let Some(etag) = &etag {
                req = req.header("If-Match", etag);
            }
            req
        })
        .map_err(changed_meanwhile)
    }

    fn search(
        &mut self,
        cal: &str,
        query: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Event>, ApiError> {
        let (time_min, time_max) = (from.to_rfc3339(), to.to_rfc3339());
        let url = self.events_url(cal);
        let items = self.list_all(
            &url,
            &[
                ("q", query),
                ("timeMin", time_min.as_str()),
                ("timeMax", time_max.as_str()),
                ("maxResults", "250"),
                ("singleEvents", "true"),
                ("orderBy", "startTime"),
            ],
            SEARCH_MAX_PAGES,
        )?;
        Ok(items
            .into_iter()
            .filter_map(|v| serde_json::from_value(v).ok())
            .collect())
    }

    fn free_busy(
        &mut self,
        ids: &[String],
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Availability>, ApiError> {
        self.free_busy_request(ids, from, to)
    }

    fn end_series(&mut self, cal: &str, series_id: &str, from: &EventTime) -> Result<(), ApiError> {
        let url = self.event_url(cal, series_id);
        let raw = self
            .send(&|http, tok| http.get(&url).bearer_auth(tok))?
            .unwrap_or(Value::Null);
        if is_first_occurrence(&raw["start"], from) {
            return self.delete_event(cal, series_id);
        }
        let rules: Vec<String> = raw
            .get("recurrence")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if rules.is_empty() {
            return Err(ApiError::Api("this event does not repeat".into()));
        }
        let cut = cut_recurrence(&rules, from)
            .ok_or_else(|| ApiError::Api("the occurrence has no start time".into()))?;
        let body = json!({ "recurrence": cut });
        let etag = raw.get("etag").and_then(Value::as_str).map(str::to_string);
        self.send(&|http, tok| {
            let mut req = http.patch(&url).bearer_auth(tok).json(&body);
            if let Some(etag) = &etag {
                req = req.header("If-Match", etag);
            }
            req
        })
        .map(|_| ())
        .map_err(changed_meanwhile)
    }
}

impl GoogleCalendar {
    /// `POST /freeBusy` (Google takes at most 50 ids per call).
    pub fn free_busy_request(
        &mut self,
        ids: &[String],
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Availability>, ApiError> {
        let url = self.url(&["freeBusy"]);
        let mut out = Vec::new();
        for chunk in ids.chunks(50) {
            let body = json!({
                "timeMin": from.to_rfc3339(),
                "timeMax": to.to_rfc3339(),
                "items": chunk.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>(),
            });
            let v = self
                .send(&|http, tok| http.post(&url).bearer_auth(tok).json(&body))?
                .unwrap_or(Value::Null);
            out.extend(parse_free_busy(&v, chunk));
        }
        Ok(out)
    }
}

/// Email the guests (`all`) or not (`none`, Google's default).
fn send_updates(p: &EventPayload) -> &'static str {
    if p.notify { "all" } else { "none" }
}

/// A refused `If-Match` (HTTP 412), in words.
fn changed_meanwhile(e: ApiError) -> ApiError {
    match e {
        ApiError::Api(m) if m.starts_with("HTTP 412") => {
            ApiError::Api("the event changed meanwhile — try again".into())
        }
        e => e,
    }
}

/// `POST …/events/quickAdd?text=…`. The text goes in the query, so there is
/// no body — but Google rejects a bodiless POST that has no `Content-Length`
/// (HTTP 411 Length Required), and reqwest only sends the header when a body
/// is set. An explicit empty body makes it send `Content-Length: 0`.
fn quick_add_request(
    http: &reqwest::blocking::Client,
    events_url: &str,
    token: &str,
    text: &str,
) -> reqwest::blocking::RequestBuilder {
    http.post(format!("{events_url}/quickAdd"))
        .bearer_auth(token)
        .query(&[("text", text)])
        .body("")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn payload(all_day: bool, desc: &str) -> EventPayload {
        let d = NaiveDate::from_ymd_opt(2026, 3, 1).unwrap();
        EventPayload {
            title: "T".into(),
            start: d.and_hms_opt(9, 0, 0).unwrap(),
            end: d.and_hms_opt(10, 0, 0).unwrap(),
            description: desc.into(),
            all_day,
            add_meet: false,
            calendar: "primary".into(),
            ..Default::default()
        }
    }

    #[test]
    fn place_reminder_and_colour_are_sent_only_when_set() {
        // Untouched: none of them, new or edited.
        for patch in [false, true] {
            let b = event_body(&payload(false, ""), patch).unwrap();
            for k in ["location", "reminders", "colorId"] {
                assert!(b.get(k).is_none(), "{k} (patch: {patch})");
            }
        }
        let p = EventPayload {
            location: Some("Room 4".into()),
            reminder: Some(Reminder::Before(10)),
            color: Some(Some("11".into())),
            ..payload(false, "")
        };
        let b = event_body(&p, false).unwrap();
        assert_eq!(b["location"], "Room 4");
        assert_eq!(
            b["reminders"],
            json!({"useDefault": false, "overrides": [{"method": "popup", "minutes": 10}]})
        );
        assert_eq!(b["colorId"], "11");
        // Clearing them in an edit.
        let p = EventPayload {
            location: Some(String::new()),
            reminder: Some(Reminder::Default),
            color: Some(None),
            ..payload(false, "")
        };
        let b = event_body(&p, true).unwrap();
        assert_eq!(b["location"], "");
        assert_eq!(
            b["reminders"],
            json!({"useDefault": true, "overrides": null})
        );
        assert_eq!(b["colorId"], Value::Null);
        assert!(b.as_object().unwrap().contains_key("colorId"));
        // A new event with no place says nothing about it; no reminder at
        // all is an empty list.
        let p = EventPayload {
            location: Some(String::new()),
            reminder: Some(Reminder::Off),
            ..payload(false, "")
        };
        let b = event_body(&p, false).unwrap();
        assert!(b.get("location").is_none());
        assert_eq!(
            b["reminders"],
            json!({"useDefault": false, "overrides": []})
        );
    }

    #[test]
    fn all_day_end_is_exclusive() {
        let b = event_body(&payload(true, ""), false).unwrap();
        assert_eq!(b["start"], json!({"date": "2026-03-01"}));
        assert_eq!(b["end"], json!({"date": "2026-03-02"}));
        assert!(b.get("description").is_none());
    }

    #[test]
    fn timed_body_carries_offset() {
        let b = event_body(&payload(false, "notes"), false).unwrap();
        let s = b["start"]["dateTime"].as_str().unwrap();
        let parsed = chrono::DateTime::parse_from_rfc3339(s).unwrap();
        assert_eq!(
            parsed.with_timezone(&Local).naive_local(),
            payload(false, "").start
        );
        assert_eq!(b["description"], "notes");
        assert!(b["start"].get("date").is_none());
    }

    #[test]
    fn patch_body_clears_other_kind_and_description() {
        let b = event_body(&payload(true, ""), true).unwrap();
        assert_eq!(b["start"]["dateTime"], Value::Null);
        assert_eq!(b["description"], "");
        let b = event_body(&payload(false, ""), true).unwrap();
        assert_eq!(b["start"]["date"], Value::Null);
    }

    #[test]
    fn meet_request_only_when_asked() {
        let mut p = payload(false, "");
        assert!(
            event_body(&p, false)
                .unwrap()
                .get("conferenceData")
                .is_none()
        );
        p.add_meet = true;
        let b = event_body(&p, true).unwrap();
        assert_eq!(
            b["conferenceData"]["createRequest"]["conferenceSolutionKey"]["type"],
            "hangoutsMeet"
        );
        let id1 = b["conferenceData"]["createRequest"]["requestId"].clone();
        let id2 =
            event_body(&p, true).unwrap()["conferenceData"]["createRequest"]["requestId"].clone();
        assert_ne!(id1, id2, "each request is unique");
    }

    /// Regression (HTTP 411 from Google): capture the real bytes on the wire.
    #[test]
    fn quick_add_sends_content_length() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/events", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).unwrap();
            sock.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
                .unwrap();
            String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase()
        });
        let http = reqwest::blocking::Client::new();
        quick_add_request(&http, &base, "tok", "Lunch at 1pm")
            .send()
            .unwrap();
        let req = server.join().unwrap();
        assert!(
            req.starts_with("post /events/quickadd?text=lunch+at+1pm "),
            "{req}"
        );
        assert!(req.contains("\r\ncontent-length: 0\r\n"), "{req}");
        assert!(req.contains("\r\nauthorization: bearer tok\r\n"), "{req}");
    }

    #[test]
    fn ids_are_path_escaped() {
        let g = GoogleCalendar::new(Paths::in_dir("/nonexistent"), Box::new(|_| {}));
        assert_eq!(
            g.event_url("en.indian#holiday@group.v.calendar.google.com", "a b/c"),
            "https://www.googleapis.com/calendar/v3/calendars/\
             en.indian%23holiday@group.v.calendar.google.com/events/a%20b%2Fc"
        );
    }

    #[test]
    fn new_guests_and_repeat_go_in_the_body() {
        let mut p = payload(false, "");
        p.guests = Some(vec!["sam@example.com".into()]);
        p.repeat = Some("RRULE:FREQ=WEEKLY".into());
        let b = event_body(&p, false).unwrap();
        assert_eq!(b["attendees"], json!([{"email": "sam@example.com"}]));
        assert_eq!(b["recurrence"], json!(["RRULE:FREQ=WEEKLY"]));
        // On a patch the guests are merged by update_event, not sent as is.
        assert!(event_body(&p, true).unwrap().get("attendees").is_none());
        assert!(
            event_body(&payload(false, ""), false)
                .unwrap()
                .get("recurrence")
                .is_none()
        );
    }

    #[test]
    fn the_organizer_is_listed_like_on_googles_page() {
        let me = Some("me@example.com");
        let b = json!({"email": "b@example.com"});
        let room = json!({"email": "r@resource.calendar.google.com", "resource": true});
        let accepted = json!({"email": "me@example.com", "responseStatus": "accepted"});
        // Guests or a room: you first, accepted.
        assert_eq!(with_me(json!([b]), me), json!([accepted, b]));
        assert_eq!(with_me(json!([room]), me), json!([accepted, room]));
        // Already there (as yourself, or by address, any case): kept as is.
        let mine = json!({"email": "me@example.com", "self": true, "responseStatus": "tentative"});
        assert_eq!(with_me(json!([mine, b]), me), json!([mine, b]));
        let typed = json!({"email": "ME@example.com"});
        assert_eq!(with_me(json!([b, typed]), me), json!([b, typed]));
        // Nobody else: nobody at all.
        assert_eq!(with_me(json!([mine]), me), json!([]));
        assert_eq!(with_me(json!([]), me), json!([]));
        // Not yours to organize: left alone.
        assert_eq!(with_me(json!([mine]), None), json!([mine]));
        assert_eq!(with_me(json!([b]), None), json!([b]));
    }

    #[test]
    fn guest_changes_keep_everyones_answers() {
        let ev = json!({"attendees": [
            {"email": "boss@example.com", "organizer": true, "responseStatus": "accepted"},
            {"email": "me@example.com", "self": true, "responseStatus": "accepted"},
            {"email": "Sam@Example.com", "responseStatus": "tentative", "optional": true},
            {"email": "lee@example.com", "responseStatus": "declined"},
            {"email": "room-1@resource.calendar.google.com", "resource": true},
        ]});
        // Sam is still optional (the form loads that), Ana is new.
        let merged = merge_attendees(
            &ev,
            &["sam@example.com".into(), "ana@example.com".into()],
            &["sam@example.com".into()],
        );
        assert_eq!(
            merged,
            json!([
                {"email": "boss@example.com", "organizer": true, "responseStatus": "accepted"},
                {"email": "me@example.com", "self": true, "responseStatus": "accepted"},
                {"email": "Sam@Example.com", "responseStatus": "tentative", "optional": true},
                {"email": "room-1@resource.calendar.google.com", "resource": true},
                {"email": "ana@example.com"},
            ]),
            "lee removed, ana added, the rest exactly as read"
        );
        assert_eq!(
            merge_attendees(&json!({}), &["a@b.co".into()], &[]),
            json!([{"email": "a@b.co"}])
        );
        // Sam no longer optional, Ana optional: only those marks change.
        let merged = merge_attendees(
            &ev,
            &["sam@example.com".into(), "ana@example.com".into()],
            &["ana@example.com".into()],
        );
        assert_eq!(
            merged[2],
            json!({"email": "Sam@Example.com", "responseStatus": "tentative"})
        );
        assert_eq!(
            merged[4],
            json!({"email": "ana@example.com", "optional": true})
        );
    }

    #[test]
    fn free_busy_answers() {
        let v = json!({"calendars": {
            "sam@example.com": {"busy": [
                {"start": "2026-02-03T09:00:00Z", "end": "2026-02-03T10:00:00Z"},
                {"start": "bad", "end": "2026-02-03T11:00:00Z"},
            ]},
            "x@other.org": {"errors": [{"domain": "global", "reason": "notFound"}], "busy": []},
        }});
        let ids = vec![
            "x@other.org".to_string(),
            "sam@example.com".to_string(),
            "gone@example.com".to_string(),
        ];
        let a = parse_free_busy(&v, &ids);
        assert_eq!(a[0].error.as_deref(), Some("not shared with you"));
        assert_eq!(a[1].error, None);
        assert_eq!(a[1].busy.len(), 1, "a broken entry is skipped");
        assert_eq!(a[1].busy[0].0.to_rfc3339(), "2026-02-03T09:00:00+00:00");
        assert_eq!(a[2].error.as_deref(), Some("no answer from Google"));
    }

    #[test]
    fn cutting_a_series() {
        let rules = vec![
            "RRULE:FREQ=WEEKLY;COUNT=10;BYDAY=MO".to_string(),
            "EXDATE;TZID=Asia/Kolkata:20260209T090000".to_string(),
        ];
        let timed = EventTime {
            date_time: Some("2026-02-16T09:00:00+05:30".into()),
            ..Default::default()
        };
        assert_eq!(
            cut_recurrence(&rules, &timed).unwrap(),
            [
                "RRULE:FREQ=WEEKLY;BYDAY=MO;UNTIL=20260216T032959Z",
                "EXDATE;TZID=Asia/Kolkata:20260209T090000",
            ]
        );
        let day = EventTime {
            date: Some("2026-03-01".into()),
            ..Default::default()
        };
        assert_eq!(
            cut_recurrence(&["RRULE:FREQ=DAILY;UNTIL=20270101".into()], &day).unwrap(),
            ["RRULE:FREQ=DAILY;UNTIL=20260228"]
        );
        assert_eq!(cut_recurrence(&rules, &EventTime::default()), None);
        let start = json!({"dateTime": "2026-02-02T09:00:00+05:30"});
        assert!(is_first_occurrence(
            &start,
            &EventTime {
                date_time: Some("2026-02-02T03:30:00Z".into()),
                ..Default::default()
            }
        ));
        assert!(!is_first_occurrence(&start, &timed));
    }

    #[test]
    fn rsvp_changes_only_your_answer() {
        let ev = json!({
            "id": "e1",
            "summary": "Review",
            "attendees": [
                {"email": "boss@example.com", "organizer": true, "responseStatus": "accepted"},
                {"email": "me@example.com", "self": true, "responseStatus": "needsAction",
                 "optional": true, "comment": "may be late"},
                {"email": "sam@example.com", "responseStatus": "tentative", "additionalGuests": 1},
            ]
        });
        let b = rsvp_body(&ev, "declined", None).unwrap();
        let mut want = ev["attendees"].clone();
        want[1]["responseStatus"] = json!("declined");
        // A new answer without a note drops the old one.
        want[1].as_object_mut().unwrap().remove("comment");
        assert_eq!(
            b,
            json!({ "attendees": want }),
            "everything else round-trips"
        );
        assert_eq!(
            rsvp_body(
                &json!({"attendees": [{"email": "x@example.com"}]}),
                "accepted",
                None
            ),
            None
        );
        assert_eq!(rsvp_body(&json!({"id": "solo"}), "accepted", None), None);
    }

    #[test]
    fn a_note_goes_with_the_answer() {
        let ev = |status: &str, comment: Option<&str>| {
            let mut me = json!({"email": "me@example.com", "self": true, "responseStatus": status});
            if let Some(c) = comment {
                me["comment"] = json!(c);
            }
            json!({"attendees": [me]})
        };
        let me = |b: Value| b["attendees"][0].clone();
        // Declined with a note (trimmed, at most MAX_NOTE_CHARS).
        let b = rsvp_body(
            &ev("needsAction", None),
            "declined",
            Some("  Out sick, sorry \n"),
        )
        .unwrap();
        assert_eq!(me(b)["comment"], json!("Out sick, sorry"));
        let long = "x".repeat(MAX_NOTE_CHARS + 50);
        let b = rsvp_body(&ev("needsAction", None), "declined", Some(&long)).unwrap();
        assert_eq!(me(b)["comment"].as_str().unwrap().len(), MAX_NOTE_CHARS);
        // A blank note is no note.
        let b = rsvp_body(&ev("needsAction", None), "declined", Some("   ")).unwrap();
        assert_eq!(me(b).get("comment"), None);
        // Changing your mind drops the old note…
        let b = rsvp_body(&ev("declined", Some("Out sick")), "accepted", None).unwrap();
        assert_eq!(me(b).get("comment"), None);
        // …the same answer again keeps it…
        let b = rsvp_body(&ev("declined", Some("Out sick")), "declined", None).unwrap();
        assert_eq!(me(b)["comment"], json!("Out sick"));
        // …and a new note replaces it.
        let b = rsvp_body(
            &ev("declined", Some("Out sick")),
            "declined",
            Some("On leave"),
        )
        .unwrap();
        assert_eq!(me(b)["comment"], json!("On leave"));
    }

    #[test]
    fn moving_sends_only_the_times() {
        let start = EventTime {
            date_time: Some("2026-02-03T11:30:00+05:30".into()),
            time_zone: Some("Asia/Kolkata".into()),
            ..Default::default()
        };
        let end = EventTime {
            date_time: Some("2026-02-03T12:30:00+05:30".into()),
            time_zone: Some("Asia/Kolkata".into()),
            ..Default::default()
        };
        assert_eq!(
            move_body(&start, &end),
            json!({
                "start": {"dateTime": "2026-02-03T11:30:00+05:30", "timeZone": "Asia/Kolkata"},
                "end": {"dateTime": "2026-02-03T12:30:00+05:30", "timeZone": "Asia/Kolkata"},
            })
        );
        let day = |d: &str| EventTime {
            date: Some(d.into()),
            ..Default::default()
        };
        assert_eq!(
            move_body(&day("2026-02-04"), &day("2026-02-05")),
            json!({"start": {"date": "2026-02-04"}, "end": {"date": "2026-02-05"}})
        );
    }
}
