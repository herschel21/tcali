//! Application state and key handling — no terminal I/O, no network.
//!
//! The app never calls the API itself. User actions push [`Job`]s into an
//! outbox; the runtime hands them to a single worker thread (which runs them
//! strictly in order, so nothing is ever dropped) and feeds each
//! [`JobResult`] back through [`App::apply`]. Tests drive the same loop
//! synchronously against a fake backend via [`execute`].

mod actions;
mod form;
mod free;
mod input;
mod jobs;
mod keys;
mod loading;
mod persist;
mod pick;
mod results;
mod rooms;
mod rows;
mod search;
mod series;

pub use form::{CalendarChoice, FormField, FormState, NUDGE_MINS};
pub use free::{FollowUp, FreeState, Slot, parse_work_hours};
pub use input::{PeopleInput, TextInput};
pub use jobs::{Job, JobResult, execute, series_payload};
pub use rooms::{ROOM_SUGGESTIONS, RoomDay, RoomFree};
pub use rows::{Phase, Row};
pub use search::SearchState;
pub use series::{Scope, ScopeAction, ScopeState};

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{
    DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike,
    Utc, Weekday,
};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::auth::AuthState;
use crate::cache::{CACHE_VERSION, Cache};
use crate::calendar::{ApiError, Availability, CalendarBackend};
use crate::links;
use crate::model::{
    self, ALL_DAY, CalendarInfo, Event, EventPayload, EventTime, Repeat, day_header_text,
    event_day, event_time_display, looks_like_email, split_guests,
};
use crate::settings::Settings;
use crate::when::{self, Ctx};

/// Refresh quietly this often while idle.
pub const AUTO_REFRESH_SECS: i64 = 5 * 60;
/// How long an info / error status message stays before it fades.
pub const INFO_STATUS_SECS: i64 = 5;
pub const ERROR_STATUS_SECS: i64 = 20;
/// Default lead time for desktop reminders (`TCALI_REMIND_MINS` overrides).
pub const REMIND_MINS: i64 = 5;
/// `J` joins a call that is ongoing or starts within this many minutes.
pub const JOIN_SOON_MINS: i64 = 10;
/// Search covers this many days back and ahead of today.
pub const SEARCH_DAYS: i64 = 365;
/// The agenda lists this many days from the open day.
pub const AGENDA_DAYS: i64 = 14;
/// Free time is looked for over this many days.
pub const FREE_DAYS: i64 = 14;
/// Meeting lengths the free-time finder offers, in minutes.
pub const FREE_LENGTHS: [i64; 7] = [15, 30, 45, 60, 90, 120, 180];
/// Default working hours (`TCALI_WORK_HOURS=8-17` overrides).
pub const WORK_HOURS: (u32, u32) = (9, 18);

/// A calendar month, `(year, month)`.
pub type Month = (i32, u32);

pub fn month_of(d: NaiveDate) -> Month {
    (d.year(), d.month())
}

pub fn month_start((y, m): Month) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, 1).expect("valid month")
}

fn shift_month((y, m): Month, delta: i32) -> Month {
    model::add_months(y, m, delta)
}

/// Local midnight at the start of `d`, as UTC (for API time bounds).
pub fn local_midnight_utc(d: NaiveDate) -> DateTime<Utc> {
    let naive = d.and_hms_opt(0, 0, 0).expect("midnight");
    match Local.from_local_datetime(&naive).earliest() {
        Some(t) => t.with_timezone(&Utc),
        None => Utc.from_utc_datetime(&naive),
    }
}
pub const NO_MEETING_LINK: &str = "No meeting link on this event.";
pub const NO_EVENT_SELECTED: &str =
    "No events on this day — select one (j/k) or press n to create.";

#[derive(Debug, Clone, PartialEq)]
pub struct ConfirmState {
    pub cal: String,
    pub id: String,
    pub summary: String,
    pub when: String,
    /// Focus starts on Cancel.
    pub delete_focused: bool,
}

// Few instances exist at once; boxing the big variant buys nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Modal {
    Form(FormState),
    ConfirmDelete(ConfirmState),
    Details(DetailsState),
    /// The full key reference (`?`); the value is the scroll offset.
    Help(u16),
    /// One-line natural-language create (`a`).
    QuickAdd(TextInput),
    /// The calendar picker (`c`); the value is the highlighted line.
    Calendars(usize),
    /// Which occurrences of a repeating event to change.
    Scope(ScopeState),
    /// Search (`/`).
    Search(SearchState),
    /// The free-time finder (`f`).
    Free(FreeState),
    /// Move an event to a new time (`m`).
    Move(MoveState),
    /// Decline, with a note for the organizer (`x` in details).
    DeclineNote(NoteState),
}

/// The move dialog: the event and how far it moves.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveState {
    pub row: Row,
    /// Minutes later (negative: earlier); whole days for an all-day event.
    pub by: i64,
}

/// The decline dialog: the invitation and the note typed so far.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteState {
    pub row: Row,
    pub input: TextInput,
}

/// The event details panel (opened with Enter).
#[derive(Debug, Clone, PartialEq)]
pub struct DetailsState {
    pub row: Row,
    /// First visible line of the (possibly long) panel content.
    pub scroll: u16,
}

/// A side effect for the runtime to perform on the UI thread (not an API
/// job, so it never waits behind a slow request).
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Open an http(s) URL in the browser.
    OpenUrl(String),
    /// Copy text to the clipboard.
    Copy(String),
    /// Desktop notification.
    Notify { title: String, body: String },
    /// Persist which calendars are shown (id → shown), overriding Google's
    /// own "show in list" setting.
    SaveCalendarPrefs(BTreeMap<String, bool>),
    /// Add (or replace) a group in settings.toml.
    SaveGroup { name: String, emails: Vec<String> },
    /// Open the meeting's notes in your editor: the file for `key` in the
    /// notes folder, else a new `file_name` holding `template`.
    EditNotes {
        key: String,
        file_name: String,
        template: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusKind {
    /// Fades after a few seconds.
    Info,
    /// Stays longer.
    Error,
    /// "Refreshing…" etc.: stays until the work is done.
    Busy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The day's event list (default).
    Events,
    /// The mini month calendar grid (`cal_cursor` is the focused cell).
    Calendar,
    /// The 7-day week strip (its focused cell is the selected day).
    Strip,
}

/// Stand-in when the calendar list cannot be read: just the main calendar.
fn fallback_primary() -> CalendarInfo {
    CalendarInfo {
        id: "primary".into(),
        summary: "Calendar".into(),
        access_role: "owner".into(),
        primary: true,
        selected: true,
        ..Default::default()
    }
}

pub struct App {
    pub today: NaiveDate,
    /// Always exactly one day is shown — Google-Calendar-style day view.
    pub selected_day: NaiveDate,
    /// Index into [`App::view`].
    pub cursor: usize,
    /// Month shown in the mini calendar.
    pub cal_year: i32,
    pub cal_month: u32,
    pub cal_cursor: NaiveDate,
    pub focus: Focus,
    pub modal: Option<Modal>,
    pub status: String,
    pub status_error: bool,
    pub google: AuthState,
    pub quit: bool,
    /// Local wall-clock time, advanced by [`App::tick`].
    pub now: NaiveDateTime,
    status_kind: StatusKind,
    status_at: NaiveDateTime,
    rows: Vec<Row>,
    /// Who can be picked by name in people fields.
    pub people: crate::people::People,
    /// Groups from settings.toml.
    groups: Vec<(String, Vec<String>)>,
    /// A year of guest lists (fetched once a day, kept in the saved copy).
    history: crate::people::History,
    /// The day the guest history was last asked for.
    history_asked: Option<NaiveDate>,
    /// Meeting rooms TCALI has seen (kept in the saved copy).
    pub rooms: crate::rooms::Rooms,
    /// Rooms' busy times by day, for the form.
    room_busy: HashMap<NaiveDate, RoomDay>,
    /// The user's calendars: primary first, then own, then the rest.
    /// Empty until the calendar list loads.
    calendars: Vec<CalendarInfo>,
    calendars_loading: bool,
    /// Shown / hidden choices made in TCALI (id → shown); calendars not
    /// listed follow Google's "show in list" setting.
    pub cal_prefs: BTreeMap<String, bool>,
    /// The app folder, to say where credentials.json goes.
    pub app_dir: String,
    /// Notes keys ([`crate::notes::key`]) of the meetings that have notes.
    pub notes: HashSet<String>,
    /// (calendar, month) pairs whose events are in `rows`, and being fetched.
    loaded: HashSet<(String, Month)>,
    loading: HashSet<(String, Month)>,
    /// Report "Calendar refreshed." when the current loads finish (an `r`).
    announce_refresh: bool,
    /// After a save or a search: select this event id once the reload
    /// lands (or say the message if it isn't there).
    reselect_after_load: Option<(String, String)>,
    /// The last search, reopened by `/`.
    last_search: Option<SearchState>,
    /// The list shows [`AGENDA_DAYS`] days from the open day, not one.
    pub agenda: bool,
    /// The week view: the open day's week as a time grid (`w`).
    pub week: bool,
    /// Working hours for the free-time finder: (start, end), whole hours.
    pub work_hours: (u32, u32),
    /// Days the agenda lists.
    pub agenda_days: i64,
    /// New events start with the Google Meet switch on.
    pub meet_by_default: bool,
    /// Another time zone to show times in (settings: `second_zone`).
    pub zone: Option<crate::zones::SecondZone>,
    /// Showing the saved copy from this time (not refreshed yet).
    pub cached_at: Option<NaiveDateTime>,
    /// A problem to point out until the next key press (e.g. a bad line in
    /// settings.toml), shown on the Google line so status messages can't
    /// hide it.
    pub notice: Option<String>,
    /// A load failed since the last refresh began (keep the saved copy).
    load_failed: bool,
    /// Fresh data to write to the saved copy.
    cache_dirty: bool,
    /// Minutes before a timed event to send a desktop reminder (0 = off).
    pub remind_mins: i64,
    reminded: HashSet<(String, NaiveDateTime)>,
    last_sync: Option<NaiveDateTime>,
    outbox: Vec<Job>,
    effects: Vec<Effect>,
    in_flight: usize,
    auth_check: Box<dyn Fn() -> AuthState>,
}

impl App {
    /// `auth_check` is the (cheap, offline) Google status probe.
    pub fn new(today: NaiveDate, auth_check: Box<dyn Fn() -> AuthState>) -> Self {
        App {
            today,
            selected_day: today,
            cursor: 0,
            cal_year: today.year(),
            cal_month: today.month(),
            cal_cursor: today,
            focus: Focus::Events,
            modal: None,
            status: String::new(),
            status_error: false,
            google: auth_check(),
            quit: false,
            now: today.and_hms_opt(0, 0, 0).expect("midnight"),
            status_kind: StatusKind::Info,
            status_at: today.and_hms_opt(0, 0, 0).expect("midnight"),
            rows: Vec::new(),
            people: Default::default(),
            groups: Vec::new(),
            notes: HashSet::new(),
            history: Default::default(),
            history_asked: None,
            rooms: Default::default(),
            room_busy: HashMap::new(),
            calendars: Vec::new(),
            calendars_loading: false,
            cal_prefs: BTreeMap::new(),
            app_dir: String::new(),
            loaded: HashSet::new(),
            loading: HashSet::new(),
            announce_refresh: false,
            reselect_after_load: None,
            last_search: None,
            agenda: false,
            week: false,
            work_hours: WORK_HOURS,
            agenda_days: AGENDA_DAYS,
            meet_by_default: false,
            zone: None,
            cached_at: None,
            notice: None,
            load_failed: false,
            cache_dirty: false,
            remind_mins: REMIND_MINS,
            reminded: HashSet::new(),
            last_sync: None,
            outbox: Vec::new(),
            effects: Vec::new(),
            in_flight: 0,
            auth_check,
        }
    }

    // -- calendars -------------------------------------------------------------

    pub fn calendars(&self) -> &[CalendarInfo] {
        &self.calendars
    }

    pub fn calendar(&self, id: &str) -> Option<&CalendarInfo> {
        self.calendars.iter().find(|c| c.id == id)
    }

    /// The primary calendar's id (`primary` until the list loads).
    pub fn primary_id(&self) -> String {
        self.calendars
            .iter()
            .find(|c| c.primary)
            .map_or_else(|| "primary".into(), |c| c.id.clone())
    }

    pub fn is_shown(&self, c: &CalendarInfo) -> bool {
        self.cal_prefs
            .get(&c.id)
            .copied()
            .unwrap_or(c.selected || c.primary)
    }

    fn shown_ids(&self) -> Vec<String> {
        self.calendars
            .iter()
            .filter(|c| self.is_shown(c))
            .map(|c| c.id.clone())
            .collect()
    }

    /// Calendars you own: their events drive reminders, `J` and the
    /// now/next line (a colleague's shared calendar does not).
    fn is_mine(&self, cal: &str) -> bool {
        self.calendar(cal).is_some_and(|c| c.access_role == "owner")
    }

    /// Calendars new events can go into (primary first).
    fn writable_choices(&self) -> Vec<CalendarChoice> {
        let mut v: Vec<CalendarChoice> = self
            .calendars
            .iter()
            .filter(|c| c.writable())
            .map(|c| (c.id.clone(), c.name().to_string()))
            .collect();
        if v.is_empty() {
            v.push(("primary".into(), "Calendar".into()));
        }
        v
    }

    /// Install a calendar list (sorted: primary, own, then by name).
    pub fn set_calendars(&mut self, mut list: Vec<CalendarInfo>) {
        let rank = |c: &CalendarInfo| match (c.primary, c.access_role.as_str()) {
            (true, _) => 0,
            (_, "owner") => 1,
            (_, "writer") => 2,
            _ => 3,
        };
        list.sort_by(|a, b| {
            (rank(a), a.name().to_lowercase()).cmp(&(rank(b), b.name().to_lowercase()))
        });
        let ids: HashSet<String> = list.iter().map(|c| c.id.clone()).collect();
        self.calendars = list;
        self.learn_rooms([]);
        self.rows.retain(|r| ids.contains(&r.calendar));
        self.loaded.retain(|(c, _)| ids.contains(c));
    }

    /// Colour of a row: the event's own colour, else its calendar's.
    pub fn row_color(&self, r: &Row) -> Option<(u8, u8, u8)> {
        r.event
            .color_id
            .as_deref()
            .and_then(model::event_color)
            .or_else(|| self.calendar(&r.calendar).and_then(CalendarInfo::color))
    }

    /// `c`: open the calendar picker.
    pub fn open_calendars(&mut self) {
        if self.calendars.is_empty() {
            let msg = if self.calendars_loading {
                "Still loading your calendar list…"
            } else {
                "Calendar list not loaded — press r to retry."
            };
            self.set_status(msg, false);
            return;
        }
        self.modal = Some(Modal::Calendars(0));
    }

    fn calendars_key(&mut self, key: KeyEvent) {
        let Some(Modal::Calendars(i)) = &mut self.modal else {
            return;
        };
        let n = self.calendars.len();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => *i = (*i + 1).min(n.saturating_sub(1)),
            KeyCode::Char('k') | KeyCode::Up => *i = i.saturating_sub(1),
            KeyCode::Char(' ') | KeyCode::Enter => {
                let i = *i;
                self.toggle_calendar(i);
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('c') => self.modal = None,
            _ => {}
        }
    }

    fn toggle_calendar(&mut self, index: usize) {
        let Some(c) = self.calendars.get(index) else {
            return;
        };
        let (id, name, shown) = (c.id.clone(), c.name().to_string(), !self.is_shown(c));
        self.cal_prefs.insert(id, shown);
        self.effects
            .push(Effect::SaveCalendarPrefs(self.cal_prefs.clone()));
        let n = self.view().len();
        self.cursor = self.cursor.min(n.saturating_sub(1));
        self.set_status(
            format!("{name}: {}", if shown { "shown" } else { "hidden" }),
            false,
        );
        self.ensure_window(); // fetch it if it was never loaded
    }

    // -- data views ----------------------------------------------------------

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Rows of shown calendars, each event once: an event that is on several
    /// calendars (a meeting on yours and on a shared team calendar) is kept
    /// from the first calendar in list order — yours.
    pub fn visible(&self) -> Vec<&Row> {
        let shown: HashMap<&str, usize> = self
            .calendars
            .iter()
            .enumerate()
            .filter(|(_, c)| self.is_shown(c))
            .map(|(i, c)| (c.id.as_str(), i))
            .collect();
        let mut best: HashMap<&str, &Row> = HashMap::new();
        for r in &self.rows {
            let Some(&rank) = shown.get(r.calendar.as_str()) else {
                continue;
            };
            match best.get(r.id.as_str()) {
                Some(b) if shown[b.calendar.as_str()] <= rank => {}
                _ => {
                    best.insert(r.id.as_str(), r);
                }
            }
        }
        let mut v: Vec<&Row> = best.into_values().collect();
        v.sort_by(|a, b| (a.start, &a.id).cmp(&(b.start, &b.id)));
        v
    }

    /// One day's events among `rows`: all-day first, then timed by start.
    fn day_rows<'a>(rows: &[&'a Row], d: NaiveDate) -> Vec<&'a Row> {
        let mut v: Vec<&Row> = rows.iter().copied().filter(|r| r.covers(d)).collect();
        // On a continuation day a timed event sorts as starting at midnight.
        v.sort_by_key(|r| {
            let start = if r.day == d {
                r.start.map(|s| s.naive_local())
            } else {
                d.and_hms_opt(0, 0, 0)
            };
            (!r.all_day_on(d), start, r.summary.to_lowercase())
        });
        v
    }

    /// The list's entries with the day each is listed on: the open day's
    /// events, or in the agenda every day's for [`AGENDA_DAYS`] days (an
    /// event spanning days is listed on each).
    pub fn view_days(&self) -> Vec<(NaiveDate, &Row)> {
        let visible = self.visible();
        let days = if self.agenda { self.agenda_days } else { 1 };
        (0..days)
            .map(|i| self.selected_day + Duration::days(i))
            .flat_map(|d| Self::day_rows(&visible, d).into_iter().map(move |r| (d, r)))
            .collect()
    }

    /// The list's events, in order (the cursor indexes this).
    pub fn view(&self) -> Vec<&Row> {
        self.view_days().into_iter().map(|(_, r)| r).collect()
    }

    pub fn selected_row(&self) -> Option<&Row> {
        self.view().get(self.cursor).copied()
    }

    /// The day the selected entry is listed on.
    pub fn selected_entry_day(&self) -> NaiveDate {
        self.view_days()
            .get(self.cursor)
            .map_or(self.selected_day, |(d, _)| *d)
    }

    /// `A`: switch between the day view and the agenda.
    pub fn toggle_agenda(&mut self) {
        // Stay on the same event where possible; back in the day view,
        // that event's day opens.
        let keep = self.selected_row().map(|r| r.id.clone());
        if self.agenda {
            let d = self.selected_entry_day();
            self.selected_day = d;
            self.show_month_of(d);
        }
        self.agenda = !self.agenda;
        self.week = false;
        self.cursor = keep
            .and_then(|id| self.view().iter().position(|r| r.id == id))
            .unwrap_or(0);
        if self.agenda {
            let last = self.selected_day + Duration::days(self.agenda_days - 1);
            self.set_status(
                format!(
                    "Agenda: {} – {}. A goes back to one day.",
                    self.selected_day.format("%a %d %b"),
                    last.format("%a %d %b")
                ),
                false,
            );
        } else {
            self.set_status("Day view.", false);
        }
    }

    /// `w`: switch between the day view and the week view (the cursor
    /// still moves over the open day's events).
    pub fn toggle_week(&mut self) {
        if self.agenda {
            self.toggle_agenda();
        }
        self.week = !self.week;
        if self.week {
            let first = self.week_start();
            self.set_status(
                format!(
                    "Week of {}: [ ] change day, j/k its events. w goes back to one day.",
                    first.format("%a %d %b")
                ),
                false,
            );
        } else {
            self.set_status("Day view.", false);
        }
    }

    /// Monday of the open day's week.
    pub fn week_start(&self) -> NaiveDate {
        self.selected_day
            - Duration::days(self.selected_day.weekday().num_days_from_monday() as i64)
    }

    /// The open week's days, Monday first, each with its events (all-day
    /// first, then timed by start).
    pub fn week_days(&self) -> Vec<(NaiveDate, Vec<&Row>)> {
        let visible = self.visible();
        let first = self.week_start();
        (0..7)
            .map(|i| {
                let d = first + Duration::days(i);
                (d, Self::day_rows(&visible, d))
            })
            .collect()
    }

    // -- day markers ------------------------------------------------------------

    /// Every day with an event (multi-day events mark each day, up to a year).
    pub fn event_days(&self) -> HashSet<NaiveDate> {
        let mut days = HashSet::new();
        for r in self.visible() {
            let mut d = r.day;
            while d <= r.last_day && (d - r.day).num_days() < 366 {
                days.insert(d);
                d += Duration::days(1);
            }
        }
        days
    }

    /// Visible rows from your own calendars.
    fn my_rows(&self) -> Vec<&Row> {
        self.visible()
            .into_iter()
            .filter(|r| self.is_mine(&r.calendar))
            .collect()
    }

    pub fn busy(&self) -> bool {
        self.in_flight > 0
    }

    // -- jobs and the clock ----------------------------------------------------

    /// Jobs to hand to the worker (drains the outbox).
    pub fn take_jobs(&mut self) -> Vec<Job> {
        std::mem::take(&mut self.outbox)
    }

    /// Side effects to perform (drains them).
    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    fn submit(&mut self, job: Job, busy_message: &str) {
        if self.in_flight > 0 {
            self.set_busy("Queued — waiting for the current operation to finish…");
        } else {
            self.set_busy(busy_message);
        }
        self.submit_quiet(job);
    }

    /// Queue a job without touching the status bar (background loads).
    fn submit_quiet(&mut self, job: Job) {
        self.in_flight += 1;
        self.outbox.push(job);
    }

    /// Advance the clock: fade status messages, roll over at midnight,
    /// and refresh quietly every few minutes while idle.
    pub fn tick(&mut self, now: NaiveDateTime) {
        self.now = now;
        if now.date() != self.today {
            let follow = self.selected_day == self.today;
            self.today = now.date();
            if follow {
                self.select_day(self.today);
            }
        }
        let age = (now - self.status_at).num_seconds();
        let expired = match self.status_kind {
            StatusKind::Info => age >= INFO_STATUS_SECS,
            StatusKind::Error => age >= ERROR_STATUS_SECS,
            StatusKind::Busy => self.in_flight == 0,
        };
        if expired && !self.status.is_empty() {
            self.status.clear();
            self.status_error = false;
        }
        self.send_reminders();
        let due = self
            .last_sync
            .is_some_and(|t| (now - t).num_seconds() >= AUTO_REFRESH_SECS);
        if due && self.in_flight == 0 && self.modal.is_none() {
            self.load_failed = false;
            self.reload();
        }
    }

    // -- status ----------------------------------------------------------------

    pub fn set_status(&mut self, msg: impl Into<String>, error: bool) {
        self.status = msg.into();
        self.status_error = error;
        self.status_kind = if error {
            StatusKind::Error
        } else {
            StatusKind::Info
        };
        self.status_at = self.now;
    }

    fn set_busy(&mut self, msg: &str) {
        self.set_status(msg, false);
        self.status_kind = StatusKind::Busy;
    }

    fn first_line(msg: &str) -> String {
        msg.lines().next().unwrap_or("").trim().to_string()
    }

    fn auth_failed(&mut self, msg: &str) {
        self.google = (self.auth_check)();
        let mut reason = Self::first_line(msg);
        if reason.starts_with("credentials.json not found") {
            reason = "credentials.json is missing or invalid".into();
        }
        self.set_status(format!("Authentication failed: {reason}"), true);
    }

    fn api_failed(&mut self, action: &str, msg: &str) {
        let mut action = action.to_string();
        if let Some(first) = action.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        self.set_status(format!("{action} failed: {}", Self::first_line(msg)), true);
    }

    fn failed(&mut self, action: &str, err: &ApiError) {
        match err {
            ApiError::Auth(m) => self.auth_failed(m),
            ApiError::Api(m) => self.api_failed(action, m),
        }
    }

    // -- cursor ----------------------------------------------------------------

    fn set_cursor(&mut self, index: usize) {
        let n = self.view().len();
        if n == 0 {
            return;
        }
        self.cursor = index.min(n - 1);
        let d = self.selected_entry_day();
        if let Some(r) = self.selected_row() {
            let msg = if self.agenda {
                format!(
                    "Selected: {} · {} {}",
                    r.title_on(d),
                    day_word(d, self.today),
                    r.time_on(d)
                )
            } else {
                format!("Selected: {} · {}", r.title_on(d), r.time_on(d))
            };
            self.set_status(msg, false);
        }
    }

    /// Select event `id` (or an occurrence of series `id`) on the open day.
    fn reselect(&mut self, id: &str, missing: &str) {
        let found = self
            .view()
            .iter()
            .position(|r| r.id == id || r.event.recurring_event_id.as_deref() == Some(id));
        match found {
            Some(i) => self.set_cursor(i),
            None => self.set_status(missing, false),
        }
    }

    /// Open `day` and select event `id` once the reload lands.
    fn open_saved(&mut self, day: NaiveDate, id: String) {
        self.selected_day = day;
        self.cursor = 0;
        self.show_month_of(day);
        self.reselect_after_load = Some((
            id,
            "Saved — but it isn't on this day; check its date.".into(),
        ));
        self.reload();
    }

    // -- day / week / month navigation ----------------------------------------

    fn show_month_of(&mut self, d: NaiveDate) {
        self.cal_year = d.year();
        self.cal_month = d.month();
    }

    /// Open day `d`: the list shows only that day.
    pub fn select_day(&mut self, d: NaiveDate) {
        self.selected_day = d;
        self.cursor = 0;
        self.show_month_of(d);
        self.ensure_window();
    }

    fn step_day(&mut self, days: i64) {
        self.select_day(self.selected_day + Duration::days(days));
    }

    /// Change the month the mini calendar shows (does not change the day).
    pub fn navigate_month(&mut self, delta: i32) {
        let (y, m) = model::add_months(self.cal_year, self.cal_month, delta);
        self.cal_year = y;
        self.cal_month = m;
    }

    fn move_cal_cursor(&mut self, d: NaiveDate) {
        self.cal_cursor = d;
        self.show_month_of(d);
    }

    fn enter_calendar(&mut self) {
        self.focus = Focus::Calendar;
        self.move_cal_cursor(self.selected_day);
    }
}

/// `Accepted` / `Maybe` / `Declined`.
pub fn response_word(status: &str) -> &'static str {
    match status {
        "accepted" => "Accepted",
        "tentative" => "Maybe",
        "declined" => "Declined",
        _ => "Not answered",
    }
}

/// `today`, `tomorrow`, or the weekday and date.
pub fn day_word(d: NaiveDate, today: NaiveDate) -> String {
    if d == today {
        "today".into()
    } else if d == today + Duration::days(1) {
        "tomorrow".into()
    } else {
        d.format("%a %d %b").to_string()
    }
}

/// `in 5 min`, `in 2 h 05 min`, `in 3 days`, or `now`.
pub fn countdown(d: Duration) -> String {
    let mins = (d.num_seconds() + 59) / 60;
    if mins <= 0 {
        "now".into()
    } else if mins < 60 {
        format!("in {mins} min")
    } else if mins < 24 * 60 {
        format!("in {} h {:02} min", mins / 60, mins % 60)
    } else {
        let days = mins / (24 * 60);
        format!("in {days} day{}", if days == 1 { "" } else { "s" })
    }
}
