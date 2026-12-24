//! Event data model and pure parse/format helpers (no I/O, fully testable).

use chrono::{DateTime, Datelike, Duration, FixedOffset, Local, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

/// `start` / `end` of a Google Calendar event: all-day events carry `date`,
/// timed events carry `dateTime` (RFC 3339, with offset).
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct EventTime {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, rename = "dateTime", skip_serializing_if = "Option::is_none")]
    pub date_time: Option<String>,
    #[serde(default, rename = "timeZone", skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
}

/// The subset of a Google Calendar v3 event resource that TCALI uses.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Event {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub start: EventTime,
    #[serde(default)]
    pub end: EventTime,
    /// Link to the event in the Google Calendar web UI.
    #[serde(default, rename = "htmlLink", skip_serializing_if = "Option::is_none")]
    pub html_link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// Legacy Google Meet link (still filled in for Meet calls).
    #[serde(
        default,
        rename = "hangoutLink",
        skip_serializing_if = "Option::is_none"
    )]
    pub hangout_link: Option<String>,
    /// Video/phone entry points of an attached call (Meet, or add-ons like Zoom).
    #[serde(
        default,
        rename = "conferenceData",
        skip_serializing_if = "Option::is_none"
    )]
    pub conference_data: Option<ConferenceData>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attendees: Vec<Attendee>,
    /// Event colour (`"1"`–`"11"`), overriding the calendar's colour.
    #[serde(default, rename = "colorId", skip_serializing_if = "Option::is_none")]
    pub color_id: Option<String>,
    /// Version tag, for safe read-modify-write (`If-Match`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    /// For one occurrence of a repeating event: the series' id.
    #[serde(
        default,
        rename = "recurringEventId",
        skip_serializing_if = "Option::is_none"
    )]
    pub recurring_event_id: Option<String>,
    /// For one occurrence: when it was scheduled by the series' rule (it may
    /// have been moved since).
    #[serde(
        default,
        rename = "originalStartTime",
        skip_serializing_if = "Option::is_none"
    )]
    pub original_start: Option<EventTime>,
    /// For a series itself: its `RRULE:` / `EXDATE:` lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recurrence: Vec<String>,
    /// `transparent`: shown as "Free" — doesn't block time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transparency: Option<String>,
    /// The event's own reminders (absent: the calendar's default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminders: Option<Reminders>,
    /// `default`, `outOfOffice`, `focusTime`, `workingLocation`, …
    #[serde(default, rename = "eventType", skip_serializing_if = "Option::is_none")]
    pub event_type: Option<String>,
    /// For a working-location event: `{type: homeOffice | officeLocation |
    /// customLocation, officeLocation: {label}, customLocation: {label}}`.
    #[serde(
        default,
        rename = "workingLocationProperties",
        skip_serializing_if = "Option::is_none"
    )]
    pub working_location: Option<serde_json::Value>,
}

/// What kind of event: an ordinary one, or one of Google's special ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Event,
    /// Out of office: declines new invitations that clash.
    OutOfOffice,
    /// Focus time: declines new invitations that clash.
    FocusTime,
    /// Working location: from home, an office (named in Location), or
    /// somewhere else (named in Location).
    Home,
    Office,
    Elsewhere,
}

impl Kind {
    /// The form's choices, in order.
    pub const CHOICES: [Kind; 6] = [
        Kind::Event,
        Kind::OutOfOffice,
        Kind::FocusTime,
        Kind::Home,
        Kind::Office,
        Kind::Elsewhere,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Event => "Event",
            Kind::OutOfOffice => "Out of office",
            Kind::FocusTime => "Focus time",
            Kind::Home => "Working from home",
            Kind::Office => "Working from the office",
            Kind::Elsewhere => "Working elsewhere",
        }
    }

    /// Short, for the event list's tag.
    pub fn tag(self) -> &'static str {
        match self {
            Kind::Event => "",
            Kind::OutOfOffice => "away",
            Kind::FocusTime => "focus",
            Kind::Home => "home",
            Kind::Office => "office",
            Kind::Elsewhere => "working elsewhere",
        }
    }

    /// A working-location kind.
    pub fn is_location(self) -> bool {
        matches!(self, Kind::Home | Kind::Office | Kind::Elsewhere)
    }

    /// Google's own kind of event: no guests, Meet or rooms.
    pub fn is_special(self) -> bool {
        self != Kind::Event
    }

    /// Google's `eventType` for it.
    pub fn event_type(self) -> &'static str {
        match self {
            Kind::Event => "default",
            Kind::OutOfOffice => "outOfOffice",
            Kind::FocusTime => "focusTime",
            Kind::Home | Kind::Office | Kind::Elsewhere => "workingLocation",
        }
    }
}

/// Google's `reminders` on an event.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Reminders {
    #[serde(default, rename = "useDefault")]
    pub use_default: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overrides: Vec<ReminderOverride>,
}

/// One reminder: `popup` or `email`, this many minutes before the start.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct ReminderOverride {
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub minutes: u32,
}

/// The reminder the form offers: the calendar's default, none, or one
/// notification some minutes before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reminder {
    #[default]
    Default,
    Off,
    Before(u32),
}

impl Reminder {
    /// The form's choices, in order.
    pub const CHOICES: [Reminder; 9] = [
        Reminder::Default,
        Reminder::Before(0),
        Reminder::Before(5),
        Reminder::Before(10),
        Reminder::Before(15),
        Reminder::Before(30),
        Reminder::Before(60),
        Reminder::Before(24 * 60),
        Reminder::Off,
    ];

    pub fn label(self) -> String {
        match self {
            Reminder::Default => "Calendar's default".into(),
            Reminder::Off => "None".into(),
            Reminder::Before(0) => "At the start".into(),
            Reminder::Before(m) if m % (24 * 60) == 0 => {
                let d = m / (24 * 60);
                format!("{d} day{} before", if d == 1 { "" } else { "s" })
            }
            Reminder::Before(m) if m % 60 == 0 => format!("{} h before", m / 60),
            Reminder::Before(m) => format!("{m} min before"),
        }
    }
}

/// Google's names for its event colours (`colorId` 1–11).
pub const EVENT_COLOR_NAMES: [&str; 11] = [
    "Lavender",
    "Sage",
    "Grape",
    "Flamingo",
    "Banana",
    "Tangerine",
    "Peacock",
    "Graphite",
    "Blueberry",
    "Basil",
    "Tomato",
];

/// The name of event colour `id` ("11" → "Tomato").
pub fn event_color_name(id: &str) -> Option<&'static str> {
    let i: usize = id.parse().ok()?;
    EVENT_COLOR_NAMES.get(i.checked_sub(1)?).copied()
}

/// One calendar from the user's calendar list.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct CalendarInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub summary: String,
    /// The user's own name for a calendar they subscribed to.
    #[serde(
        default,
        rename = "summaryOverride",
        skip_serializing_if = "Option::is_none"
    )]
    pub summary_override: Option<String>,
    /// `#rrggbb`.
    #[serde(
        default,
        rename = "backgroundColor",
        skip_serializing_if = "Option::is_none"
    )]
    pub background_color: Option<String>,
    /// `owner`, `writer`, `reader` or `freeBusyReader`.
    #[serde(default, rename = "accessRole")]
    pub access_role: String,
    #[serde(default)]
    pub primary: bool,
    /// Shown in the Google Calendar web UI (TCALI's default too).
    #[serde(default)]
    pub selected: bool,
}

impl CalendarInfo {
    pub fn name(&self) -> &str {
        self.summary_override
            .as_deref()
            .filter(|n| !n.is_empty())
            .unwrap_or(&self.summary)
    }

    pub fn writable(&self) -> bool {
        matches!(self.access_role.as_str(), "owner" | "writer")
    }

    pub fn color(&self) -> Option<(u8, u8, u8)> {
        self.background_color.as_deref().and_then(parse_hex_color)
    }
}

/// `#rrggbb` → RGB.
pub fn parse_hex_color(s: &str) -> Option<(u8, u8, u8)> {
    let h = s.strip_prefix('#')?;
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some((c(0)?, c(2)?, c(4)?))
}

/// Google Calendar's event colours (`colorId` 1–11), as the web UI shows them.
pub fn event_color(color_id: &str) -> Option<(u8, u8, u8)> {
    Some(match color_id {
        "1" => (0x79, 0x86, 0xcb),  // Lavender
        "2" => (0x33, 0xb6, 0x79),  // Sage
        "3" => (0x8e, 0x24, 0xaa),  // Grape
        "4" => (0xe6, 0x7c, 0x73),  // Flamingo
        "5" => (0xf6, 0xbf, 0x26),  // Banana
        "6" => (0xf4, 0x51, 0x1e),  // Tangerine
        "7" => (0x03, 0x9b, 0xe5),  // Peacock
        "8" => (0x61, 0x61, 0x61),  // Graphite
        "9" => (0x3f, 0x51, 0xb5),  // Blueberry
        "10" => (0x0b, 0x80, 0x43), // Basil
        "11" => (0xd5, 0x00, 0x00), // Tomato
        _ => return None,
    })
}

/// An invitee. `response_status`: `accepted`, `tentative`, `declined` or
/// `needsAction`. `is_self` marks the signed-in user.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct Attendee {
    #[serde(default)]
    pub email: String,
    #[serde(default, rename = "displayName")]
    pub display_name: Option<String>,
    #[serde(default, rename = "responseStatus")]
    pub response_status: String,
    #[serde(default, rename = "self")]
    pub is_self: bool,
    #[serde(default)]
    pub organizer: bool,
    #[serde(default)]
    pub resource: bool,
    /// An optional guest.
    #[serde(default)]
    pub optional: bool,
    /// The note this guest added to their answer ("Out sick, sorry").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

impl Attendee {
    pub fn name(&self) -> &str {
        self.display_name
            .as_deref()
            .filter(|n| !n.is_empty())
            .unwrap_or(&self.email)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct ConferenceData {
    #[serde(default, rename = "entryPoints")]
    pub entry_points: Vec<EntryPoint>,
    #[serde(
        default,
        rename = "conferenceSolution",
        skip_serializing_if = "Option::is_none"
    )]
    pub solution: Option<ConferenceSolution>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct ConferenceSolution {
    #[serde(default)]
    pub name: Option<String>,
}

/// One way to join: `entryPointType` is `video`, `phone`, `sip` or `more`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
pub struct EntryPoint {
    #[serde(default, rename = "entryPointType")]
    pub kind: String,
    #[serde(default)]
    pub uri: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub pin: Option<String>,
    #[serde(default)]
    pub passcode: Option<String>,
}

impl Event {
    pub fn is_all_day(&self) -> bool {
        self.start.date_time.is_none()
    }

    /// Your RSVP (`accepted`, `declined`, …), if you are an attendee.
    pub fn my_response(&self) -> Option<&str> {
        self.attendees
            .iter()
            .find(|a| a.is_self)
            .map(|a| a.response_status.as_str())
    }

    /// Marked "Free" in Google Calendar: doesn't block the time.
    /// Its kind (special kinds TCALI doesn't know count as events).
    pub fn kind(&self) -> Kind {
        match self.event_type.as_deref() {
            Some("outOfOffice") => Kind::OutOfOffice,
            Some("focusTime") => Kind::FocusTime,
            Some("workingLocation") => {
                match self
                    .working_location
                    .as_ref()
                    .and_then(|w| w.get("type"))
                    .and_then(|t| t.as_str())
                {
                    Some("homeOffice") => Kind::Home,
                    Some("officeLocation") => Kind::Office,
                    _ => Kind::Elsewhere,
                }
            }
            _ => Kind::Event,
        }
    }

    /// A working location's place ("Building 4", "Café"), if named.
    pub fn working_place(&self) -> Option<String> {
        let w = self.working_location.as_ref()?;
        ["officeLocation", "customLocation"]
            .iter()
            .find_map(|k| w.get(k)?.get("label")?.as_str())
            .filter(|l| !l.trim().is_empty())
            .map(str::to_string)
    }

    pub fn shows_as_free(&self) -> bool {
        self.transparency.as_deref() == Some("transparent")
    }

    /// One occurrence of a repeating event.
    pub fn is_recurring(&self) -> bool {
        self.recurring_event_id.is_some()
    }

    /// Guests' email addresses, without you and without rooms.
    /// The event's reminder as the form shows it; `None` when it has
    /// reminders the form can't show (several, or by email only).
    pub fn reminder(&self) -> Option<Reminder> {
        match &self.reminders {
            None => Some(Reminder::Default),
            Some(r) if r.use_default => Some(Reminder::Default),
            Some(r) => match &r.overrides[..] {
                [] => Some(Reminder::Off),
                [one] if one.method == "popup" => Some(Reminder::Before(one.minutes)),
                _ => None,
            },
        }
    }

    /// The optional guests' addresses.
    pub fn optional_emails(&self) -> Vec<String> {
        self.attendees
            .iter()
            .filter(|a| a.optional && !a.is_self && !a.resource && !a.email.is_empty())
            .map(|a| a.email.clone())
            .collect()
    }

    pub fn guest_emails(&self) -> Vec<String> {
        self.attendees
            .iter()
            .filter(|a| !a.is_self && !a.resource && !a.email.is_empty())
            .map(|a| a.email.clone())
            .collect()
    }

    pub fn declined_by_me(&self) -> bool {
        self.my_response() == Some("declined")
    }

    /// You organize this event (or it has no guests: it is just yours).
    pub fn organized_by_me(&self) -> bool {
        self.attendees.iter().any(|a| a.is_self && a.organizer)
    }

    /// The organizer's name (or email), when they are on the guest list.
    pub fn organizer_name(&self) -> Option<&str> {
        self.attendees
            .iter()
            .find(|a| a.organizer)
            .map(|a| a.name())
    }

    /// Someone else's invitation to you: only its organizer can move it.
    pub fn invited_by_someone_else(&self) -> bool {
        self.my_response().is_some() && !self.organized_by_me()
    }

    /// Last local day the event covers (inclusive). All-day end dates are
    /// exclusive; a timed event ending exactly at midnight ends the day before.
    pub fn last_day(&self, first: NaiveDate) -> NaiveDate {
        let last = if let Some(end) = self.end.date_time.as_deref().and_then(parse_rfc3339) {
            let end = end.with_timezone(&Local).naive_local();
            if end.time() == chrono::NaiveTime::MIN {
                end.date() - Duration::days(1)
            } else {
                end.date()
            }
        } else {
            self.end
                .date
                .as_deref()
                .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
                .map(|d| d - Duration::days(1))
                .unwrap_or(first)
        };
        last.max(first)
    }

    /// Start time in local time, for timed events.
    pub fn start_local(&self) -> Option<DateTime<Local>> {
        self.start
            .date_time
            .as_deref()
            .and_then(parse_rfc3339)
            .map(|d| d.with_timezone(&Local))
    }
}

/// What the event form produces: the user's input, validated.
/// Times are naive *local* wall-clock times.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventPayload {
    pub title: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub description: String,
    pub all_day: bool,
    /// Ask Google to attach a new Meet link.
    pub add_meet: bool,
    /// Target calendar id (`primary` when unsure).
    pub calendar: String,
    /// The guest list, when it is set or changed (`None`: leave it alone).
    /// On an update, guests already invited keep their answers.
    pub guests: Option<Vec<String>>,
    /// Email the guests about it (Google's `sendUpdates=all`).
    pub notify: bool,
    /// Make it repeat: an `RRULE:` line (`None`: leave it alone).
    pub repeat: Option<String>,
    /// Set the location: a room, an address or a link (`None`: leave it
    /// alone, so an edit can't lose a call link kept there).
    pub location: Option<String>,
    /// Set the reminder (`None`: leave it alone).
    pub reminder: Option<Reminder>,
    /// Set the colour: `Some(None)` = the calendar's (`None`: leave it).
    pub color: Option<Option<String>>,
    /// Which of `guests` are optional (sent with them).
    pub optional: Vec<String>,
    /// A special kind (only when creating: Google can't change it).
    pub kind: Kind,
    /// Your own address when you organize a new event (it is on your main
    /// calendar): listed as a guest, accepted, whenever the event has guests
    /// or a room, as Google's own page does for the organizer.
    pub me: Option<String>,
    /// Book this room (its address), replacing any rooms on the event;
    /// `Some(None)`: remove the rooms (`None`: leave them alone).
    pub room: Option<Option<String>>,
}

/// How a new event repeats (the form's choices, like Google's).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Repeat {
    #[default]
    Never,
    Daily,
    Weekdays,
    Weekly,
    Monthly,
    Yearly,
}

impl Repeat {
    pub const ALL: [Repeat; 6] = [
        Repeat::Never,
        Repeat::Daily,
        Repeat::Weekdays,
        Repeat::Weekly,
        Repeat::Monthly,
        Repeat::Yearly,
    ];

    /// The RFC 5545 rule; weekly / monthly / yearly follow the start date.
    pub fn rrule(self) -> Option<&'static str> {
        Some(match self {
            Repeat::Never => return None,
            Repeat::Daily => "RRULE:FREQ=DAILY",
            Repeat::Weekdays => "RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
            Repeat::Weekly => "RRULE:FREQ=WEEKLY",
            Repeat::Monthly => "RRULE:FREQ=MONTHLY",
            Repeat::Yearly => "RRULE:FREQ=YEARLY",
        })
    }

    /// `Weekly on Tuesday`, … for an event starting on `start`.
    pub fn label(self, start: NaiveDate) -> String {
        match self {
            Repeat::Never => "Does not repeat".into(),
            Repeat::Daily => "Daily".into(),
            Repeat::Weekdays => "Every weekday (Mon–Fri)".into(),
            Repeat::Weekly => format!("Weekly on {}", start.format("%A")),
            Repeat::Monthly => format!("Monthly on day {}", start.day()),
            Repeat::Yearly => format!("Annually on {}", start.format("%-d %b")),
        }
    }

    pub fn step(self, delta: isize) -> Repeat {
        let i = Self::ALL.iter().position(|r| *r == self).unwrap_or(0) as isize;
        let n = Self::ALL.len() as isize;
        Self::ALL[(i + delta).rem_euclid(n) as usize]
    }
}

/// A rough email check for the guest list: `name@domain.tld`, no spaces.
pub fn looks_like_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && !s.chars().any(|c| c.is_whitespace() || c == ',' || c == ';')
        && domain
            .split_once('.')
            .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty() && !domain.ends_with('.'))
}

/// Split a typed guest list (commas, semicolons or spaces) into addresses,
/// each once (case-insensitively), in the order typed.
pub fn split_guests(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for g in text.split([',', ';', ' ', '\t']).map(str::trim) {
        // "Sam <sam@example.com>" → the address.
        let g = g.trim_start_matches('<').trim_end_matches('>');
        if !g.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(g)) {
            out.push(g.to_string());
        }
    }
    out
}

pub const ALL_DAY: &str = "ALL DAY";

pub fn parse_rfc3339(s: &str) -> Option<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(s).ok()
}

/// Parse a user-supplied start/end field. `None` if invalid.
pub fn parse_event_time(text: &str, all_day: bool) -> Option<NaiveDateTime> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if all_day {
        if let Ok(d) = NaiveDate::parse_from_str(text, "%Y-%m-%d") {
            return d.and_hms_opt(0, 0, 0);
        }
        for fmt in ["%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S"] {
            if let Ok(dt) = NaiveDateTime::parse_from_str(text, fmt) {
                return Some(dt);
            }
        }
        return None;
    }
    for fmt in ["%Y-%m-%d %H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H.%M"] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(text, fmt) {
            return Some(dt);
        }
    }
    None
}

/// Local date of an event's start (all-day or timed). Falls back to `today`
/// for a malformed event so it is still visible somewhere.
pub fn event_day(event: &Event, today: NaiveDate) -> NaiveDate {
    if let Some(local) = event.start_local() {
        return local.date_naive();
    }
    event
        .start
        .date
        .as_deref()
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .unwrap_or(today)
}

/// Compact `HH:MM – HH:MM` (local time) or `ALL DAY` for a row.
pub fn event_time_display(event: &Event) -> String {
    let Some(raw) = event.start.date_time.as_deref() else {
        return ALL_DAY.to_string();
    };
    let Some(s) = parse_rfc3339(raw).map(|d| d.with_timezone(&Local)) else {
        return raw.to_string();
    };
    match event
        .end
        .date_time
        .as_deref()
        .and_then(parse_rfc3339)
        .map(|d| d.with_timezone(&Local))
    {
        Some(e) => format!("{} – {}", s.format("%H:%M"), e.format("%H:%M")),
        None => s.format("%H:%M").to_string(),
    }
}

pub fn day_header_text(d: NaiveDate, today: NaiveDate) -> String {
    if d == today {
        format!("TODAY · {}", d.format("%a, %Y-%m-%d"))
    } else if d == today + Duration::days(1) {
        format!("TOMORROW · {}", d.format("%a, %Y-%m-%d"))
    } else {
        d.format("%A, %Y-%m-%d").to_string()
    }
}

pub fn month_name(month: u32) -> &'static str {
    const NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    NAMES[(month.clamp(1, 12) - 1) as usize]
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let first_next = NaiveDate::from_ymd_opt(ny, nm, 1).expect("valid month");
    first_next.pred_opt().expect("valid date").day()
}

/// Shift a (year, month) pair by `delta` months, wrapping Dec↔Jan.
pub fn add_months(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let idx = year * 12 + (month as i32 - 1) + delta;
    (idx.div_euclid(12), (idx.rem_euclid(12) + 1) as u32)
}

/// Monday of the week containing `d`.
pub fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_monday() as i64)
}

/// Convert an API event into the strings the edit form shows: local
/// `YYYY-MM-DD HH:MM` for timed events; for all-day events the *inclusive*
/// last day (Google stores the end date exclusive).
pub fn form_fields_for(event: &Event) -> (String, String, bool) {
    if event.is_all_day() {
        let start = event.start.date.clone().unwrap_or_default();
        let end_raw = event.end.date.clone().unwrap_or_default();
        let end = NaiveDate::parse_from_str(&end_raw, "%Y-%m-%d")
            .map(|d| (d - Duration::days(1)).format("%Y-%m-%d").to_string())
            .unwrap_or(end_raw);
        return (start, end, true);
    }
    let fmt = |t: &EventTime| {
        let raw = t.date_time.clone().unwrap_or_default();
        parse_rfc3339(&raw)
            .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or(raw)
    };
    (fmt(&event.start), fmt(&event.end), false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn local_rfc(y: i32, m: u32, d: u32, h: u32, min: u32) -> String {
        Local
            .with_ymd_and_hms(y, m, d, h, min, 0)
            .single()
            .unwrap()
            .to_rfc3339()
    }

    fn timed(start: String, end: String) -> Event {
        Event {
            start: EventTime {
                date_time: Some(start),
                ..Default::default()
            },
            end: EventTime {
                date_time: Some(end),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn time_display_all_day() {
        let ev = Event {
            start: EventTime {
                date: Some("2026-02-03".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(event_time_display(&ev), "ALL DAY");
    }

    #[test]
    fn time_display_timed_is_local() {
        let ev = timed(local_rfc(2026, 2, 3, 9, 0), local_rfc(2026, 2, 3, 9, 30));
        assert_eq!(event_time_display(&ev), "09:00 – 09:30");
    }

    #[test]
    fn event_day_all_day_and_timed() {
        let today = day(2000, 1, 1);
        let ev = Event {
            start: EventTime {
                date: Some("2026-02-03".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(event_day(&ev, today), day(2026, 2, 3));
        let ev = timed(local_rfc(2026, 2, 3, 23, 30), local_rfc(2026, 2, 4, 0, 30));
        assert_eq!(event_day(&ev, today), day(2026, 2, 3));
        assert_eq!(event_day(&Event::default(), today), today);
    }

    #[test]
    fn header_today_tomorrow_other() {
        let t = day(2026, 2, 3);
        assert_eq!(day_header_text(t, t), "TODAY · Tue, 2026-02-03");
        assert!(day_header_text(day(2026, 2, 4), t).starts_with("TOMORROW"));
        assert_eq!(day_header_text(day(2026, 2, 8), t), "Sunday, 2026-02-08");
    }

    #[test]
    fn months() {
        assert_eq!(month_name(1), "January");
        assert_eq!(month_name(10), "October");
        assert_eq!(month_name(12), "December");
        assert_eq!(days_in_month(2028, 2), 29);
        assert_eq!(days_in_month(2026, 12), 31);
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
        assert_eq!(add_months(2026, 1, -1), (2025, 12));
        assert_eq!(add_months(2026, 5, -17), (2024, 12));
    }

    #[test]
    fn parse_times() {
        assert!(parse_event_time("2026-01-02 15:30", false).is_some());
        assert!(parse_event_time("2026-01-02 15.30", false).is_some());
        assert!(parse_event_time("2026-01-02", true).is_some());
        assert!(parse_event_time("2026-01-02 10:00", true).is_some());
        assert!(parse_event_time("2026-01-02", false).is_none());
        assert!(parse_event_time("garbage", false).is_none());
        assert!(parse_event_time("", false).is_none());
    }

    #[test]
    fn form_fields_all_day_end_is_inclusive() {
        let ev = Event {
            start: EventTime {
                date: Some("2026-03-01".into()),
                ..Default::default()
            },
            end: EventTime {
                date: Some("2026-03-02".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(
            form_fields_for(&ev),
            ("2026-03-01".into(), "2026-03-01".into(), true)
        );
    }

    #[test]
    fn form_fields_timed_converted_to_local() {
        // An event stored in UTC shows in local wall-clock time.
        let start = Local
            .with_ymd_and_hms(2026, 3, 1, 9, 0, 0)
            .single()
            .unwrap();
        let ev = timed(
            start.with_timezone(&chrono::Utc).to_rfc3339(),
            (start + Duration::hours(1))
                .with_timezone(&chrono::Utc)
                .to_rfc3339(),
        );
        let (s, e, all_day) = form_fields_for(&ev);
        assert_eq!(
            (s.as_str(), e.as_str(), all_day),
            ("2026-03-01 09:00", "2026-03-01 10:00", false)
        );
    }

    #[test]
    fn repeat_rules_and_labels() {
        let tue = day(2026, 2, 3);
        assert_eq!(Repeat::Never.rrule(), None);
        assert_eq!(Repeat::Weekly.label(tue), "Weekly on Tuesday");
        assert_eq!(Repeat::Monthly.label(tue), "Monthly on day 3");
        assert_eq!(Repeat::Yearly.label(tue), "Annually on 3 Feb");
        assert_eq!(
            Repeat::Weekdays.rrule(),
            Some("RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
        );
        assert_eq!(Repeat::Never.step(-1), Repeat::Yearly);
        assert_eq!(Repeat::Yearly.step(1), Repeat::Never);
    }

    #[test]
    fn guest_lists() {
        assert_eq!(
            split_guests("sam@example.com, Ana@Example.org;  ana@example.org <lee@x.io>"),
            ["sam@example.com", "Ana@Example.org", "lee@x.io"]
        );
        assert!(split_guests(" , ").is_empty());
        for ok in ["a@b.co", "first.last+tag@mail.example.com"] {
            assert!(looks_like_email(ok), "{ok}");
        }
        for bad in [
            "sam",
            "sam@",
            "@x.com",
            "sam@localhost",
            "a@b.",
            "a@@b.com",
            "a@.com",
        ] {
            assert!(!looks_like_email(bad), "{bad}");
        }
    }

    #[test]
    fn deserializes_api_event() {
        let ev: Event = serde_json::from_str(
            r#"{"id":"x","summary":"S","start":{"date":"2026-01-01"},"end":{"date":"2026-01-02"},"kind":"calendar#event"}"#,
        )
        .unwrap();
        assert_eq!(ev.id, "x");
        assert!(ev.is_all_day());
    }
}
