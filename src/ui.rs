//! Rendering with ratatui. Pure: reads `App`, writes a frame.
//!
//! ```text
//! ┌ TCALI ───────────────────────────────────────────────────────────────┐
//! │ Google: Connected                                                    │
//! ├╭───────────────────────╮─────────────────────────────────────────────┤
//! ││     February 2026     │ TODAY · Tue, 2026-02-03                     │
//! ││ Mo Tu We Th Fr Sa Su  │ ALL-DAY                                     │
//! ││                    1  │   ALL DAY  Holiday                          │
//! ││  2  3· 4  5  6  7  8  │ TIMED                                       │
//! ││  …                    │   09:00 – 10:00  Team Meeting               │
//! │╰───────────────────────╯                                             │
//! │  MON 2   TUE 3   WED 4   …               (7-day week strip)          │
//! │ Selected: Team Meeting · 09:00 – 10:00   (status bar)                │
//! └ [ ] day · h/l week · t today · n new · … (key hints) ────────────────┘
//! ```

use chrono::{Datelike, Duration, NaiveDate, Timelike};
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph, Wrap};

use crate::app::{
    App, ConfirmState, DetailsState, FREE_DAYS, Focus, FormField, FormState, FreeState, Modal,
    MoveState, NoteState, PeopleInput, Phase, RoomFree, Scope, ScopeAction, ScopeState,
    SearchState, TextInput,
};
use crate::auth::AuthState;
use crate::links;
use crate::model::{self, day_header_text, month_name};
use crate::people::Suggestion;

// -- theme ("tcali") -----------------------------------------------------------

pub const PRIMARY: Color = Color::Rgb(0x4f, 0x7c, 0xff);
pub const ACCENT: Color = Color::Rgb(0x7f, 0xd1, 0xff);
pub const SUCCESS: Color = Color::Rgb(0x3f, 0xbf, 0x6f);
pub const ERROR: Color = Color::Rgb(0xff, 0x5c, 0x5c);
pub const WARNING: Color = Color::Rgb(0xe8, 0xb9, 0x3e);
pub const FG: Color = Color::Rgb(0xdb, 0xe2, 0xf0);
pub const BG: Color = Color::Rgb(0x0d, 0x12, 0x20);
pub const SURFACE: Color = Color::Rgb(0x13, 0x1a, 0x2e);
pub const PANEL: Color = Color::Rgb(0x1a, 0x23, 0x40);
/// `$primary 35%` over the surface.
pub const TODAY_BG: Color = Color::Rgb(0x28, 0x3c, 0x77);
pub const INPUT_BG: Color = Color::Rgb(0x0f, 0x15, 0x28);
pub const INPUT_FOCUS_BG: Color = Color::Rgb(0x22, 0x30, 0x5a);
/// Call tag on a selected (primary-blue) row.
pub const BG_ON_PRIMARY: Color = Color::Rgb(0xd6, 0xff, 0xe4);
pub const DIM: Color = Color::Rgb(0x8a, 0x93, 0xa8);
pub const FAINT: Color = Color::Rgb(0x4a, 0x52, 0x68);

const CAL_WIDTH: u16 = 25;
const WEEK_CELL_WIDTH: u16 = 10;

fn bold() -> Style {
    Style::new().add_modifier(Modifier::BOLD)
}

// -- pure view models (also used by the tests) ---------------------------------

#[derive(Debug, Clone, PartialEq)]
pub struct CalCell {
    pub day: Option<NaiveDate>,
    pub today: bool,
    pub selected: bool,
    pub has_event: bool,
    pub focused: bool,
}

/// The 6×7 mini-calendar grid (Monday first) for the month the app shows.
pub fn mini_cal_cells(app: &App) -> Vec<CalCell> {
    let first = NaiveDate::from_ymd_opt(app.cal_year, app.cal_month, 1).expect("valid month");
    let offset = first.weekday().num_days_from_monday() as i64;
    let days = model::days_in_month(app.cal_year, app.cal_month) as i64;
    let events = app.event_days();
    (0..42)
        .map(|i| {
            let n = i - offset;
            if (0..days).contains(&n) {
                let d = first + Duration::days(n);
                CalCell {
                    day: Some(d),
                    today: d == app.today,
                    selected: d == app.selected_day,
                    has_event: events.contains(&d),
                    focused: app.focus == Focus::Calendar && d == app.cal_cursor,
                }
            } else {
                CalCell {
                    day: None,
                    today: false,
                    selected: false,
                    has_event: false,
                    focused: false,
                }
            }
        })
        .collect()
}

pub fn cal_cell_text(c: &CalCell) -> String {
    match c.day {
        Some(d) => format!("{:>2}{}", d.day(), if c.has_event { "·" } else { " " }),
        None => "   ".into(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ListLine {
    DayTitle(String),
    /// A day's heading inside the agenda.
    DayHeader(String),
    Section(&'static str),
    Row {
        time: String,
        summary: String,
        selected: bool,
        /// Call provider ("Meet", "Zoom", …) when the event has a call link.
        call: Option<String>,
        phase: Phase,
        /// You declined: struck through and dimmed.
        declined: bool,
        /// Event / calendar colour (the bar at the left).
        color: Option<(u8, u8, u8)>,
        /// One occurrence of a repeating event (`↻`).
        recurring: bool,
        /// It overlaps another of your events (`⚠`).
        clash: bool,
        /// A special kind's tag (`away`, `focus`, `home`…); empty if none.
        kind: &'static str,
        /// The room, or the place (its first part), if any.
        place: Option<String>,
        /// Guests besides you (rooms not counted).
        people: usize,
        /// Your answer to someone else's invitation: `✓`, `maybe`,
        /// `not answered` (declined is `declined`).
        answer: Option<&'static str>,
        /// `in 25 min` (starting within 12 hours) or `ends in 10 min`.
        when: Option<String>,
        /// You have notes on it (`✎`).
        notes: bool,
    },
    /// The current-time marker (today only), e.g. `now 10:42`.
    Now(String),
    Empty(String),
}

fn list_row(app: &App, r: &crate::app::Row, d: NaiveDate, selected: bool) -> ListLine {
    ListLine::Row {
        time: r.time_on(d),
        summary: r.title_on(d),
        selected,
        call: links::meeting_link(&r.event).map(|m| m.label),
        phase: r.phase(app.now),
        declined: r.declined,
        color: app.row_color(r),
        recurring: r.event.is_recurring(),
        clash: app.row_clashes(r),
        kind: r.event.kind().tag(),
        place: row_place(app, &r.event),
        people: r.event.guest_emails().len(),
        answer: row_answer(&r.event),
        when: row_when(r, app.now),
        notes: app.has_notes(r),
    }
}

/// The room's name, else the place up to its first comma (not a link).
fn row_place(app: &App, ev: &model::Event) -> Option<String> {
    if let Some((email, name)) = crate::rooms::rooms_of(ev).into_iter().next() {
        return Some(match app.rooms.get(&email) {
            Some(r) => r.name.clone(),
            None => name.unwrap_or(email),
        });
    }
    let loc = ev.location.as_deref()?.trim();
    if loc.is_empty() || loc.contains("://") {
        return None;
    }
    Some(loc.split(',').next().unwrap_or(loc).trim().to_string())
}

/// Your answer, when someone else invited you (declined shows elsewhere).
fn row_answer(ev: &model::Event) -> Option<&'static str> {
    if ev.organized_by_me() {
        return None;
    }
    match ev.my_response()? {
        "accepted" => Some("✓ going"),
        "tentative" => Some("maybe"),
        "needsAction" => Some("not answered"),
        _ => None,
    }
}

/// `in 25 min` for an event starting within 12 hours, `ends in 10 min`
/// for one on now (timed events only).
fn row_when(r: &crate::app::Row, now: chrono::NaiveDateTime) -> Option<String> {
    let (s, e) = (r.start?.naive_local(), r.end?.naive_local());
    if r.is_all_day() || r.declined || e <= now {
        return None;
    }
    // Whole minutes, rounded up: at 9:59:30 the 10:00 event is "in 1 min".
    let mins = |t: chrono::NaiveDateTime| ((t - now).num_seconds() + 59) / 60;
    let text = |m: i64| crate::when::length_text(now, now + Duration::minutes(m), false);
    if s <= now {
        Some(format!("ends in {}", text(mins(e))))
    } else if s - now <= Duration::hours(12) {
        Some(format!("in {}", text(mins(s))))
    } else {
        None
    }
}

/// The agenda: `app.agenda_days` days from the open day, a heading per day
/// with events (empty days are skipped), and the now line in today's.
fn agenda_lines(app: &App) -> (Vec<ListLine>, Option<usize>) {
    let first = app.selected_day;
    let days = app.agenda_days;
    let last = first + Duration::days(days - 1);
    let mut lines = vec![ListLine::DayTitle(format!(
        "AGENDA · {} – {}",
        first.format("%a %d %b"),
        last.format("%a %d %b %Y")
    ))];
    let entries = app.view_days();
    if entries.is_empty() {
        lines.push(ListLine::Empty(if app.range_loading(first, days) {
            "Loading…".into()
        } else if days == 14 {
            "Nothing in these two weeks.".into()
        } else {
            format!("Nothing in these {days} days.")
        }));
        return (lines, None);
    }
    let now_line = || ListLine::Now(now_text(app));
    let mut now_shown = false;
    let mut today_timed = false;
    let mut cursor_line = None;
    let mut day = None;
    for (i, (d, r)) in entries.iter().enumerate() {
        if day != Some(*d) {
            if day == Some(app.today) && today_timed && !now_shown {
                lines.push(now_line());
                now_shown = true;
            }
            lines.push(ListLine::DayHeader(day_header_text(*d, app.today)));
            day = Some(*d);
        }
        if *d == app.today && !r.all_day_on(*d) {
            today_timed = true;
            if !now_shown && r.phase(app.now) == Phase::Upcoming {
                lines.push(now_line());
                now_shown = true;
            }
        }
        if i == app.cursor {
            cursor_line = Some(lines.len());
        }
        lines.push(list_row(app, r, *d, i == app.cursor));
    }
    if day == Some(app.today) && today_timed && !now_shown {
        lines.push(now_line());
    }
    (lines, cursor_line)
}

/// The right pane's lines, and which line holds the cursor.
pub fn event_list_lines(app: &App) -> (Vec<ListLine>, Option<usize>) {
    if app.agenda {
        return agenda_lines(app);
    }
    let mut lines = vec![ListLine::DayTitle(day_header_text(
        app.selected_day,
        app.today,
    ))];
    let view = app.view();
    if view.is_empty() {
        lines.push(ListLine::Empty(if app.day_loading(app.selected_day) {
            "Loading…".into()
        } else {
            "No events.".into()
        }));
        return (lines, None);
    }
    let is_today = app.selected_day == app.today;
    let now_line = || ListLine::Now(now_text(app));
    let mut now_shown = false;
    let mut cursor_line = None;
    let mut in_timed = false;
    let d = app.selected_day;
    for (i, r) in view.iter().enumerate() {
        if i == 0 && r.all_day_on(d) {
            lines.push(ListLine::Section("ALL-DAY"));
        }
        if !r.all_day_on(d) && !in_timed {
            lines.push(ListLine::Section("TIMED"));
            in_timed = true;
        }
        let phase = r.phase(app.now);
        if is_today && !r.all_day_on(d) && !now_shown && phase == Phase::Upcoming {
            lines.push(now_line());
            now_shown = true;
        }
        if i == app.cursor {
            cursor_line = Some(lines.len());
        }
        lines.push(list_row(app, r, d, i == app.cursor));
    }
    if is_today && in_timed && !now_shown {
        lines.push(now_line()); // every timed event today has started
    }
    (lines, cursor_line)
}

#[derive(Debug, Clone, PartialEq)]
pub struct WeekCell {
    pub day: NaiveDate,
    pub today: bool,
    pub has_event: bool,
    pub selected: bool,
}

pub fn week_cells(app: &App) -> Vec<WeekCell> {
    let start = model::week_start(app.selected_day);
    let events = app.event_days();
    (0..7)
        .map(|i| {
            let d = start + Duration::days(i);
            WeekCell {
                day: d,
                today: d == app.today,
                has_event: events.contains(&d),
                selected: d == app.selected_day,
            }
        })
        .collect()
}

pub fn google_status_text(state: AuthState, app_dir: &str) -> String {
    match state {
        AuthState::Connected => "  Google: Connected".into(),
        AuthState::Disconnected if app_dir.is_empty() => {
            "  Google: not connected — put credentials.json in the app folder, then press r to sign in.".into()
        }
        AuthState::Disconnected => format!(
            "  Google: not connected — put credentials.json in {app_dir}, then press r to sign in."
        ),
    }
}

/// (key, description) pairs for the bottom line, by context.
pub fn key_hints(app: &App) -> Vec<(&'static str, &'static str)> {
    match (&app.modal, app.focus) {
        (Some(Modal::QuickAdd(_)), _) => vec![("Enter", "add"), ("Esc", "cancel")],
        (Some(Modal::DeclineNote(_)), _) => vec![("Enter", "decline"), ("Esc", "cancel")],
        (Some(Modal::Move(m)), _) if m.row.is_all_day() => vec![
            ("←/→", "a day"),
            ("0", "back"),
            ("Enter", "move it"),
            ("Esc", "cancel"),
        ],
        (Some(Modal::Move(_)), _) => vec![
            ("↑/↓", "15 min"),
            ("←/→", "a day"),
            ("0", "back"),
            ("Enter", "move it"),
            ("Esc", "cancel"),
        ],
        (Some(Modal::Search(_)), _) => vec![
            ("Enter", "search / open"),
            ("↑/↓", "choose"),
            ("Ctrl-U", "clear"),
            ("Esc", "close"),
        ],
        (Some(Modal::Free(st)), _) if st.typing && st.with.naming.is_some() => {
            vec![("Enter", "save the group"), ("Esc", "cancel")]
        }
        (Some(Modal::Free(st)), _) if st.typing && st.with.sel.is_some() => vec![
            ("Backspace", "remove"),
            ("o", "optional: not checked"),
            ("←/→", "choose"),
            ("type", "add more"),
        ],
        (Some(Modal::Free(st)), _) if st.typing && !app.suggestions(&st.with).is_empty() => {
            vec![
                ("↑/↓", "choose"),
                ("Tab/Enter", "add"),
                ("Esc", "close list"),
            ]
        }
        (Some(Modal::Free(st)), _) if st.typing && !st.with.chosen.is_empty() => vec![
            ("Enter", "check their calendars"),
            ("←", "pick one to remove"),
            ("Ctrl-G", "save as group"),
        ],
        (Some(Modal::Free(st)), _) if st.typing => vec![
            ("Enter", "check their calendars"),
            ("Tab", "back to the list"),
            ("type", "names or emails"),
        ],
        (Some(Modal::Free(_)), _) => vec![
            ("j/k", "choose"),
            ("←/→", "length"),
            ("Enter", "book it"),
            ("Tab", "with people"),
            ("Esc", "close"),
        ],
        (Some(Modal::Scope(_)), _) => {
            vec![("j/k", "choose"), ("Enter", "go"), ("Esc", "cancel")]
        }
        (Some(Modal::Calendars(_)), _) => {
            vec![("j/k", "move"), ("Space", "show / hide"), ("Esc", "close")]
        }
        (Some(Modal::Form(f)), _) if f.focus == FormField::Guests && f.guests.naming.is_some() => {
            vec![("Enter", "save the group"), ("Esc", "cancel")]
        }
        (Some(Modal::Form(f)), _) if f.focus == FormField::Guests && f.guests.sel.is_some() => {
            vec![
                ("Backspace", "remove"),
                ("o", "optional"),
                ("←/→", "choose"),
                ("type", "add more"),
                ("Ctrl-G", "save as group"),
            ]
        }
        (Some(Modal::Form(f)), _)
            if f.focus == FormField::Guests && !app.suggestions(&f.guests).is_empty() =>
        {
            vec![
                ("↑/↓", "choose"),
                ("Tab/Enter", "add"),
                ("Esc", "close list"),
                ("Ctrl-S", "save"),
            ]
        }
        (Some(Modal::Form(f)), _)
            if f.focus == FormField::Location && !app.room_suggestions(f).is_empty() =>
        {
            vec![
                ("↑/↓", "choose a room"),
                ("Tab/Enter", "book it"),
                ("Esc", "close list"),
                ("Ctrl-S", "save"),
            ]
        }
        (Some(Modal::Form(f)), _) => {
            let mut v = vec![("Tab", "next field")];
            if matches!(f.focus, FormField::Start | FormField::End) {
                v.push(if f.all_day {
                    ("[ ]", "∓1 day")
                } else {
                    ("[ ]", "∓15 min")
                });
            }
            match f.focus {
                FormField::Calendar => v.push(("←/→", "calendar")),
                FormField::Repeat => v.push(("←/→", "repeat")),
                FormField::Kind => v.push(("←/→", "out of office, focus, working location")),
                FormField::Reminder => v.push(("←/→", "reminder")),
                FormField::Color => v.push(("←/→", "colour")),
                FormField::Notify => v.push(("Space", "email guests")),
                FormField::Location if !app.rooms.is_empty() => {
                    v.push(("type", "a room's name to book it"))
                }
                FormField::Guests if f.guests.chosen.is_empty() => {
                    v.push(("type", "a name or email"))
                }
                FormField::Guests => {
                    v.push(("←", "pick one to remove"));
                    v.push(("Ctrl-G", "save as group"));
                }
                _ => {}
            }
            v.extend([
                ("a/Space", "all-day"),
                ("m", "Meet"),
                ("Enter/Ctrl-S", "save"),
                ("Esc", "cancel"),
            ]);
            v
        }
        (Some(Modal::Details(d)), _)
            if d.row.event.my_response().is_some() && !d.row.event.organized_by_me() =>
        {
            vec![
                ("o", "join call"),
                ("a", "accept"),
                ("m", "maybe"),
                ("x", "decline"),
                ("y", "copy link"),
                ("N", "notes"),
                ("w", "open in Google Calendar"),
                ("e", "edit"),
                ("d", "delete"),
                ("D", "duplicate"),
                ("F", "follow-up"),
                ("j/k", "scroll"),
                ("Esc", "close"),
            ]
        }
        (Some(Modal::Details(_)), _) => vec![
            ("o", "join call"),
            ("y", "copy link"),
            ("M", "move"),
            ("N", "notes"),
            ("w", "open in Google Calendar"),
            ("e", "edit"),
            ("d", "delete"),
            ("D", "duplicate"),
            ("F", "follow-up"),
            ("j/k", "scroll"),
            ("Esc", "close"),
        ],
        (Some(Modal::ConfirmDelete(_)), _) => {
            vec![
                ("y", "delete"),
                ("n/Esc", "cancel"),
                ("Tab", "switch button"),
            ]
        }
        (None, Focus::Calendar) => vec![
            ("h/j/k/l", "move"),
            ("PgUp/PgDn", "month"),
            ("Enter", "open day"),
            ("Tab", "week strip"),
            ("Esc", "back"),
        ],
        (None, Focus::Strip) => vec![
            ("h/l", "day"),
            ("Shift-Tab", "calendar"),
            ("Esc/Enter", "back"),
        ],
        (Some(Modal::Help(_)), _) => vec![("j/k", "scroll"), ("any key", "close")],
        // Most useful first: the footer shows as many as fit.
        (None, Focus::Events) => vec![
            ("n", "new"),
            ("a", "quick add"),
            ("/", "search"),
            ("e", "edit"),
            ("d", "delete"),
            ("Enter", "details"),
            ("o", "join"),
            ("m", "move"),
            ("N", "notes"),
            ("J", "join next"),
            ("[ ]", "day"),
            ("h/l", "week"),
            ("t", "today"),
            ("A", if app.agenda { "day view" } else { "agenda" }),
            ("w", if app.week { "day view" } else { "week" }),
            ("f", "free time"),
            ("c", "calendars"),
            ("Tab", "calendar"),
            ("r", "refresh"),
            ("q", "quit"),
        ],
    }
}

// -- drawing -------------------------------------------------------------------

/// Whether the terminal shows only 256 colours: macOS's own Terminal, unless
/// `COLORTERM` says it can do more. Other terminals get true colour.
pub fn only_256_colours(term_program: Option<&str>, colorterm: Option<&str>) -> bool {
    term_program == Some("Apple_Terminal") && !matches!(colorterm, Some("truecolor" | "24bit"))
}

/// Swap every true colour in the frame for the nearest of the terminal's
/// 256 (the 6×6×6 cube or the grey ramp), for terminals that have no more.
pub fn to_256_colours(buf: &mut Buffer) {
    for cell in buf.content.iter_mut() {
        cell.fg = nearest_256(cell.fg);
        cell.bg = nearest_256(cell.bg);
    }
}

/// The nearest of the 256 colours to a true colour; other colours stay.
pub fn nearest_256(c: Color) -> Color {
    let Color::Rgb(r, g, b) = c else {
        return c;
    };
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let near = |v: u8| -> usize {
        (0..6)
            .min_by_key(|&i| (STEPS[i] as i32 - v as i32).abs())
            .unwrap_or(0)
    };
    let dist = |(x, y, z): (u8, u8, u8)| -> i32 {
        let d = |a: u8, b: u8| (a as i32 - b as i32).pow(2);
        d(x, r) + d(y, g) + d(z, b)
    };
    let (ri, gi, bi) = (near(r), near(g), near(b));
    let cube = (STEPS[ri], STEPS[gi], STEPS[bi]);
    let cube_index = 16 + 36 * ri + 6 * gi + bi;
    // The grey ramp: 24 greys from 8 to 238.
    let avg = (r as i32 + g as i32 + b as i32) / 3;
    let gi_ = ((avg - 8 + 5) / 10).clamp(0, 23);
    let grey = (8 + 10 * gi_) as u8;
    let index = if dist((grey, grey, grey)) < dist(cube) {
        232 + gi_ as usize
    } else {
        cube_index
    };
    Color::Indexed(index as u8)
}

pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    frame.render_widget(Block::new().style(Style::new().bg(BG).fg(FG)), area);
    let [header, google, body, strip, status, footer] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);

    draw_header(frame, app, header);
    draw_google_status(frame, app, google);
    if app.week && app.focus == Focus::Events {
        // The week takes the whole width, and the strip's lines too.
        let area = Rect {
            height: strip.bottom() - body.y,
            ..body
        };
        draw_week(frame, app, area);
    } else {
        let [cal, list] =
            Layout::horizontal([Constraint::Length(CAL_WIDTH), Constraint::Min(10)]).areas(body);
        draw_mini_cal(frame, app, cal);
        let [_, below_cal] =
            Layout::vertical([Constraint::Length(MINI_CAL_HEIGHT), Constraint::Min(0)]).areas(cal);
        draw_up_next(frame, app, below_cal);
        draw_event_list(frame, app, list);
        draw_week_strip(frame, app, strip);
    }
    draw_status(frame, app, status);
    draw_footer(frame, app, footer);

    match &app.modal {
        Some(Modal::Form(f)) => draw_form(frame, f, app, area),
        Some(Modal::ConfirmDelete(c)) => draw_confirm(frame, c, area),
        Some(Modal::Details(d)) => draw_details(frame, d, app, area),
        Some(Modal::Calendars(i)) => draw_calendars(frame, app, *i, area),
        Some(Modal::Help(scroll)) => draw_help(frame, *scroll, area),
        Some(Modal::QuickAdd(input)) => draw_quick_add(frame, input, area),
        Some(Modal::Scope(sc)) => draw_scope(frame, sc, area),
        Some(Modal::Search(se)) => draw_search(frame, se, app, area),
        Some(Modal::Free(st)) => draw_free(frame, st, app, area),
        Some(Modal::Move(st)) => draw_move(frame, st, app, area),
        Some(Modal::DeclineNote(st)) => draw_decline_note(frame, st, area),
        None => {}
    }
    scrub(frame.buffer_mut());
}

/// Take invisible Unicode format characters (direction overrides, zero-width
/// spaces, line separators: [`links::is_invisible_control`]) out of what
/// reaches the terminal. Event text comes from other people's invites, and
/// a title like `report\u{202E}fdp.exe` shows as "reportexe.pdf" in a
/// terminal that does bidi. ratatui already drops control characters, but
/// keeps these inside the cells. Only the screen changes: the events keep
/// their text, so real right-to-left writing goes back to Google untouched.
pub fn scrub(buf: &mut Buffer) {
    for cell in buf.content.iter_mut() {
        if cell.symbol().chars().any(links::is_invisible_control) {
            let clean: String = cell
                .symbol()
                .chars()
                .filter(|c| !links::is_invisible_control(*c))
                .collect();
            cell.set_symbol(if clean.is_empty() { " " } else { &clean });
        }
    }
}

/// `now 14:20` (and `· 00:50 LA` with a second zone).
fn now_text(app: &App) -> String {
    match &app.zone {
        Some(z) => format!("now {} · {}", app.now.format("%H:%M"), z.time(app.now)),
        None => format!("now {}", app.now.format("%H:%M")),
    }
}

fn draw_header(frame: &mut Frame, app: &App, area: Rect) {
    let style = Style::new().bg(PRIMARY).fg(FG).add_modifier(Modifier::BOLD);
    frame.render_widget(
        Paragraph::new("TCALI")
            .alignment(Alignment::Center)
            .style(style),
        area,
    );
    if app.busy() {
        frame.render_widget(
            Paragraph::new("working… ")
                .alignment(Alignment::Right)
                .style(style),
            area,
        );
    }
}

fn draw_google_status(frame: &mut Frame, app: &App, area: Rect) {
    let color = match app.google {
        AuthState::Connected => SUCCESS,
        AuthState::Disconnected => WARNING,
    };
    frame.render_widget(
        Paragraph::new(google_status_text(app.google, &app.app_dir))
            .style(bold().bg(SURFACE).fg(color)),
        area,
    );
    let note = match (&app.notice, offline_note(app)) {
        (Some(n), _) => Some((n.clone(), bold().fg(ERROR))),
        (None, Some(n)) => Some((n, Style::new().fg(WARNING))),
        _ => None,
    };
    if let Some((note, style)) = note {
        frame.render_widget(
            Paragraph::new(format!("{note} "))
                .alignment(Alignment::Right)
                .style(style.bg(SURFACE)),
            area,
        );
    }
}

/// While the saved copy is on screen: say from when.
pub fn offline_note(app: &App) -> Option<String> {
    let at = app.cached_at?;
    let when = if at.date() == app.today {
        at.format("%H:%M").to_string()
    } else {
        at.format("%a %d %b %H:%M").to_string()
    };
    Some(if app.busy() {
        format!("saved copy from {when} · refreshing…")
    } else {
        format!("saved copy from {when} · r refreshes")
    })
}

fn draw_mini_cal(frame: &mut Frame, app: &App, area: Rect) {
    let border = if app.focus == Focus::Calendar {
        ACCENT
    } else {
        PANEL
    };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(border))
        .style(Style::new().bg(SURFACE));
    let [area, _] =
        Layout::vertical([Constraint::Length(MINI_CAL_HEIGHT), Constraint::Min(0)]).areas(area);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines = vec![
        Line::styled(
            format!("{} {}", month_name(app.cal_month), app.cal_year),
            bold(),
        )
        .alignment(Alignment::Center),
        Line::raw(""),
        Line::styled(" Mo Tu We Th Fr Sa Su", Style::new().fg(DIM)),
        Line::raw(""),
    ];
    for week in mini_cal_cells(app).chunks(7) {
        let mut spans = vec![Span::raw(" ")];
        for c in week {
            let mut style = Style::new().fg(if c.day.is_some() { FG } else { FAINT });
            if c.has_event {
                style = style.add_modifier(Modifier::BOLD);
            }
            if c.today {
                style = style.bg(TODAY_BG).add_modifier(Modifier::BOLD);
            }
            if c.selected {
                style = style.bg(PRIMARY).fg(FG).add_modifier(Modifier::BOLD);
            }
            if c.focused {
                style = style.bg(ACCENT).fg(BG).add_modifier(Modifier::BOLD);
            }
            spans.push(Span::styled(cal_cell_text(c), style));
        }
        lines.push(Line::from(spans));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// The mini calendar's lines: title, blank, weekday row, blank, 6 weeks,
/// plus the border.
const MINI_CAL_HEIGHT: u16 = 12;

/// Under the mini calendar: the event on now, or the next one.
fn draw_up_next(frame: &mut Frame, app: &App, area: Rect) {
    if area.height < 6 {
        return;
    }
    let Some(r) = app.up_next() else {
        return;
    };
    let now = r.phase(app.now) == Phase::Ongoing;
    let width = area.width.saturating_sub(4) as usize;
    let day = r.start.map(|s| s.date_naive()).unwrap_or(app.today);
    let mut head = if now {
        "NOW".to_string()
    } else {
        "UP NEXT".to_string()
    };
    if day != app.today {
        head = format!("{head} · {}", crate::app::day_word(day, app.today));
    }
    let color = if now { SUCCESS } else { ACCENT };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(PANEL))
        .padding(Padding::horizontal(1))
        .style(Style::new().bg(SURFACE))
        .title(Line::styled(format!(" {head} "), bold().fg(color)));
    let mut lines = vec![
        Line::styled(ellipsize(&r.summary, width), bold().fg(FG)),
        Line::styled(r.time_on(day), Style::new().fg(DIM)),
    ];
    if let Some(w) = row_when(r, app.now) {
        lines.push(Line::styled(w, bold().fg(color)));
    }
    if let Some(m) = links::meeting_link(&r.event) {
        let joinable = app.next_call().is_some_and(|c| c.id == r.id);
        let text = if joinable {
            format!("▶ {} · J joins", m.label)
        } else {
            format!("▶ {}", m.label)
        };
        lines.push(Line::styled(
            ellipsize(&text, width),
            Style::new().fg(SUCCESS),
        ));
    }
    if let Some(p) = row_place(app, &r.event) {
        lines.push(Line::styled(ellipsize(&p, width), Style::new().fg(DIM)));
    }
    let area = Rect {
        height: area.height.min(lines.len() as u16 + 2),
        ..area
    };
    let inner = block.inner(area);
    frame.render_widget(block, area);
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Cut `s` to `width` chars, ending in `…` if it was longer.
fn ellipsize(s: &str, width: usize) -> String {
    if s.chars().count() <= width {
        return s.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut out: String = s.chars().take(width - 1).collect();
    out.push('…');
    out
}

fn pad(s: String, width: usize) -> String {
    let n = s.chars().count();
    if n >= width {
        s
    } else {
        s + &" ".repeat(width - n)
    }
}

/// How a row's extra detail is coloured.
enum Extra {
    Dim,
    Warn,
}

fn draw_event_list(frame: &mut Frame, app: &App, area: Rect) {
    let width = area.width as usize;
    let (items, cursor_line) = event_list_lines(app);
    let header_style = bold().bg(PANEL).fg(ACCENT);
    let lines: Vec<Line> = items
        .into_iter()
        .flat_map(|item| match item {
            ListLine::DayTitle(t) => vec![Line::styled(pad(format!(" {t}"), width), header_style)],
            ListLine::Section(t) => vec![Line::styled(pad(format!(" {t}"), width), header_style)],
            ListLine::DayHeader(t) => vec![Line::styled(format!(" {t}"), bold().fg(ACCENT))],
            ListLine::Now(t) => {
                let label = format!(" {t} ");
                let rule = "─".repeat(width.saturating_sub(label.chars().count() + 2));
                vec![Line::from(vec![
                    Span::styled("──", Style::new().fg(ERROR)),
                    Span::styled(label, bold().fg(ERROR)),
                    Span::styled(rule, Style::new().fg(ERROR)),
                ])]
            }
            ListLine::Empty(t) => vec![
                Line::raw(""),
                Line::styled(
                    format!("    {t}"),
                    Style::new().fg(DIM).add_modifier(Modifier::ITALIC),
                ),
            ],
            ListLine::Row {
                time,
                summary,
                selected,
                call,
                phase,
                declined,
                color,
                recurring,
                clash,
                kind,
                place,
                people,
                answer,
                when,
                notes,
            } => {
                let marker = if phase == Phase::Ongoing && !declined {
                    "● "
                } else {
                    "  "
                };
                let bar = Span::styled(
                    if color.is_some() { "▌" } else { " " },
                    Style::new().fg(color.map_or(DIM, |(r, g, b)| Color::Rgb(r, g, b))),
                );
                let lead = format!("{marker}{time}  ");
                let mut tag = match call {
                    _ if declined => "declined".to_string(),
                    Some(c) => format!("▶ {c}"),
                    None => String::new(),
                };
                if recurring {
                    tag = if tag.is_empty() {
                        "↻".into()
                    } else {
                        format!("↻ {tag}")
                    };
                }
                if !kind.is_empty() {
                    tag = if tag.is_empty() {
                        kind.to_string()
                    } else {
                        format!("{kind} {tag}")
                    };
                }
                if notes {
                    tag = if tag.is_empty() {
                        "✎".into()
                    } else {
                        format!("{tag} ✎")
                    };
                }
                let warn = if clash && !declined { "⚠ " } else { "" };
                // What else there is to say, most important first:
                // (priority, text, kind of style). Lowest priority goes
                // first when the line is too narrow.
                let mut extra: Vec<(u8, String, Extra)> = Vec::new();
                if let Some(a) = answer.filter(|_| !declined) {
                    let k = if a == "not answered" {
                        Extra::Warn
                    } else {
                        Extra::Dim
                    };
                    extra.push((2, a.to_string(), k));
                }
                if let Some(p) = place {
                    extra.push((5, p, Extra::Dim));
                }
                if people > 0 {
                    let s = if people == 1 { "" } else { "s" };
                    extra.push((4, format!("{people} guest{s}"), Extra::Dim));
                }
                let when = when.filter(|_| !declined);
                // One column goes to the colour bar.
                let width = width.saturating_sub(1);
                let lead_w = lead.chars().count();
                let title_w = summary.chars().count().min(24);
                // Parts after the tag are joined by " · " (the first one
                // too, if there is a tag before it).
                let has_tag = !tag.is_empty();
                let sep = |i: usize| if i == 0 && !has_tag { "" } else { " · " };
                let extras_w = |extra: &[(u8, String, Extra)]| {
                    extra
                        .iter()
                        .enumerate()
                        .map(|(i, (_, t, _))| t.chars().count() + sep(i).chars().count())
                        .sum::<usize>()
                };
                let fixed = |when: &Option<String>| {
                    lead_w
                        + 1
                        + warn.chars().count()
                        + tag.chars().count()
                        + when.as_ref().map_or(0, |w| w.chars().count() + 4)
                };
                let mut when = when;
                while title_w + fixed(&when) + extras_w(&extra) > width {
                    let lowest = extra
                        .iter()
                        .enumerate()
                        .max_by_key(|(_, e)| e.0)
                        .map(|(i, _)| i);
                    match lowest {
                        Some(i) => {
                            extra.remove(i);
                        }
                        None if when.is_some() => when = None,
                        None => break,
                    }
                }
                let tag_w = tag.chars().count() + warn.chars().count() + extras_w(&extra);
                // Two spaces before it at least, two after.
                let when_w = when.as_ref().map_or(0, |w| w.chars().count() + 4);
                let room = width.saturating_sub(lead_w + tag_w + 1 + when_w);
                let title = ellipsize(&summary, room);
                let fill = " ".repeat(
                    width.saturating_sub(lead_w + title.chars().count() + 1 + tag_w + when_w),
                );
                let (time_style, text_style, tag_style) = if declined {
                    let base = if selected {
                        Style::new().bg(PRIMARY)
                    } else {
                        Style::new()
                    };
                    (
                        base.fg(DIM),
                        base.fg(DIM).add_modifier(Modifier::CROSSED_OUT),
                        base.fg(DIM).add_modifier(Modifier::ITALIC),
                    )
                } else if selected {
                    let s = bold().bg(PRIMARY).fg(FG);
                    (s, s, bold().bg(PRIMARY).fg(BG_ON_PRIMARY))
                } else {
                    match phase {
                        Phase::Past => (
                            Style::new().fg(FAINT),
                            Style::new().fg(DIM),
                            Style::new().fg(DIM),
                        ),
                        Phase::Ongoing => (bold().fg(SUCCESS), bold().fg(FG), bold().fg(SUCCESS)),
                        Phase::Upcoming => (
                            bold().fg(ACCENT),
                            Style::new().fg(FG),
                            Style::new().fg(SUCCESS),
                        ),
                    }
                };
                let mut spans = vec![
                    bar,
                    Span::styled(lead, time_style),
                    Span::styled(title, text_style),
                    Span::styled(" ", text_style),
                    Span::styled(
                        warn,
                        if selected {
                            bold().bg(PRIMARY).fg(WARNING)
                        } else {
                            bold().fg(WARNING)
                        },
                    ),
                ];
                spans.push(Span::styled(tag, tag_style));
                for (i, (_, text, kind)) in extra.into_iter().enumerate() {
                    let style = match kind {
                        _ if declined => tag_style,
                        _ if selected => bold().bg(PRIMARY).fg(BG_ON_PRIMARY),
                        Extra::Warn => bold().fg(WARNING),
                        Extra::Dim => Style::new().fg(DIM),
                    };
                    spans.push(Span::styled(sep(i), text_style));
                    spans.push(Span::styled(text, style));
                }
                spans.push(Span::styled(fill, text_style));
                if let Some(w) = when {
                    let style = if selected {
                        bold().bg(PRIMARY).fg(BG_ON_PRIMARY)
                    } else if phase == Phase::Ongoing {
                        bold().fg(SUCCESS)
                    } else {
                        Style::new().fg(ACCENT)
                    };
                    spans.push(Span::styled(format!("  {w}  "), style));
                }
                vec![Line::from(spans)]
            }
        })
        .collect();
    // Keep the cursor visible, centred when possible.
    let height = area.height as usize;
    let offset = match cursor_line {
        Some(c) if lines.len() > height => c.saturating_sub(height / 2).min(lines.len() - height),
        _ => 0,
    };
    frame.render_widget(Paragraph::new(lines).scroll((offset as u16, 0)), area);
}

/// Width of the week view's time column ("09:00 ").
const WEEK_GUTTER: u16 = 6;

/// An event's part of day `d`, local, as minutes from midnight.
fn day_span(r: &crate::app::Row, d: NaiveDate) -> Option<(i64, i64)> {
    let midnight = d.and_hms_opt(0, 0, 0)?;
    let s = r.start?.naive_local().max(midnight);
    let e = r.end?.naive_local().min(midnight + Duration::days(1));
    (e > s).then(|| ((s - midnight).num_minutes(), (e - midnight).num_minutes()))
}

/// The week view: a column per day (Monday first), time down the side,
/// all-day events on top. The open day's column and selected event are
/// highlighted; overlapping events show `⚠`; today shows the time.
fn draw_week(frame: &mut Frame, app: &App, area: Rect) {
    let days = app.week_days();
    let width = area.width as usize;
    // With a second zone, its time too: `09:00 20:30`.
    let gutter_w = if app.zone.is_some() {
        WEEK_GUTTER * 2
    } else {
        WEEK_GUTTER
    };
    let col = ((area.width.saturating_sub(gutter_w)) / 7).max(4) as usize;
    let gutter = gutter_w as usize;
    let there = |mins: i64| match &app.zone {
        Some(z) => {
            let t =
                app.selected_day.and_hms_opt(0, 0, 0).expect("midnight") + Duration::minutes(mins);
            format!(" {}", z.there(t).format("%H:%M"))
        }
        None => String::new(),
    };
    let selected = app.selected_row().map(|r| r.id.clone());
    let header_style = bold().bg(PANEL).fg(ACCENT);
    let first = days[0].0;
    let mut head = vec![Line::styled(
        pad(
            format!(
                " WEEK · {} – {}",
                first.format("%a %d %b"),
                (first + Duration::days(6)).format("%a %d %b %Y")
            ),
            width,
        ),
        header_style,
    )];
    // Day names.
    let zone_head = app
        .zone
        .as_ref()
        .map_or(String::new(), |z| format!("      {}", z.label));
    let mut spans = vec![Span::styled(
        pad(ellipsize(&zone_head, gutter), gutter),
        Style::new().fg(DIM),
    )];
    for (d, _) in &days {
        let text = pad(format!(" {} {}", d.format("%a"), d.day()), col);
        let style = if *d == app.selected_day {
            bold().bg(PRIMARY).fg(FG)
        } else if *d == app.today {
            bold().fg(ACCENT)
        } else {
            Style::new().fg(DIM)
        };
        spans.push(Span::styled(ellipsize(&text, col), style));
    }
    head.push(Line::from(spans));
    // All-day events: the first one per day, and how many more.
    let all_day: Vec<Vec<&crate::app::Row>> = days
        .iter()
        .map(|(d, rows)| rows.iter().copied().filter(|r| r.all_day_on(*d)).collect())
        .collect();
    if all_day.iter().any(|v| !v.is_empty()) {
        let mut spans = vec![Span::styled(
            pad(" all".into(), gutter),
            Style::new().fg(DIM),
        )];
        for (i, list) in all_day.iter().enumerate() {
            let text = match list.first() {
                None => String::new(),
                Some(r) if list.len() == 1 => r.summary.clone(),
                Some(r) => format!("{} +{}", r.summary, list.len() - 1),
            };
            let style = match list.first() {
                Some(r) if Some(&r.id) == selected.as_ref() && days[i].0 == app.selected_day => {
                    bold().bg(PRIMARY).fg(FG)
                }
                Some(r) => Style::new().fg(app
                    .row_color(r)
                    .map_or(ACCENT, |(r, g, b)| Color::Rgb(r, g, b))),
                None => Style::new(),
            };
            spans.push(Span::styled(pad(ellipsize(&text, col - 1), col - 1), style));
            spans.push(Span::raw(" "));
        }
        head.push(Line::from(spans));
    }
    // Timed parts of each day.
    let timed: Vec<Vec<(&crate::app::Row, i64, i64)>> = days
        .iter()
        .map(|(d, rows)| {
            rows.iter()
                .copied()
                .filter(|r| !r.all_day_on(*d))
                .filter_map(|r| day_span(r, *d).map(|(s, e)| (r, s, e)))
                .collect()
        })
        .collect();
    let (ws, we) = app.work_hours;
    let mut h0 = timed
        .iter()
        .flatten()
        .map(|(_, s, _)| s / 60)
        .min()
        .map_or(ws as i64, |h| h.min(ws as i64));
    let mut h1 = timed
        .iter()
        .flatten()
        .map(|(_, _, e)| (e + 59) / 60)
        .max()
        .map_or(we as i64, |h| h.max(we as i64))
        .min(24);
    let grid_h = area.height.saturating_sub(head.len() as u16) as i64;
    // Lines per hour: as many as fit (up to 4: quarter hours).
    let per_hour = (grid_h / (h1 - h0).max(1)).clamp(1, 4);
    // Room to spare: show more of the evening, then the morning.
    for (limit, later) in [(22, true), (7, false), (24, true), (0, false)] {
        while (h1 - h0 + 1) * per_hour <= grid_h {
            if later && h1 < limit {
                h1 += 1;
            } else if !later && h0 > limit {
                h0 -= 1;
            } else {
                break;
            }
        }
    }
    let hours = (h1 - h0).max(1);
    let step = 60 / per_hour;
    let slots = hours * per_hour;
    let now_min = (app.now - app.today.and_hms_opt(0, 0, 0).expect("midnight")).num_minutes();
    let mut grid = Vec::new();
    // Per column: events whose title is already on a line.
    let mut labelled: Vec<std::collections::HashSet<String>> =
        vec![std::collections::HashSet::new(); 7];
    for i in 0..slots {
        let t0 = h0 * 60 + i * step;
        let t1 = t0 + step;
        let now_here = days.iter().any(|(d, _)| *d == app.today) && (t0..t1).contains(&now_min);
        let gutter_text = if now_here {
            Span::styled(
                pad(
                    format!(
                        "{:02}:{:02}{}",
                        now_min / 60,
                        now_min % 60,
                        app.zone.as_ref().map_or(String::new(), |z| format!(
                            " {}",
                            z.there(app.now).format("%H:%M")
                        ))
                    ),
                    gutter,
                ),
                bold().fg(ERROR),
            )
        } else if i % per_hour == 0 {
            Span::styled(
                pad(format!("{:02}:00{}", t0 / 60, there(t0)), gutter),
                Style::new().fg(DIM),
            )
        } else {
            Span::raw(" ".repeat(gutter))
        };
        let mut spans = vec![gutter_text];
        for (c, (d, _)) in days.iter().enumerate() {
            let here: Vec<&(&crate::app::Row, i64, i64)> = timed[c]
                .iter()
                .filter(|(_, s, e)| *s < t1 && t0 < *e)
                .collect();
            let cell_w = col - 1;
            // An event starting on this line wins (the earliest, "+n" for
            // more); else the one that started last.
            let starting: Vec<_> = here
                .iter()
                .filter(|(_, s, _)| *s >= t0 || (i == 0 && *s < t0))
                .collect();
            let shown = starting
                .first()
                .map(|x| **x)
                .or_else(|| here.iter().max_by_key(|(_, s, _)| *s).copied());
            let Some((r, _, _)) = shown else {
                let fill = if now_here && *d == app.today {
                    Span::styled("─".repeat(cell_w), Style::new().fg(ERROR))
                } else if *d == app.selected_day {
                    Span::styled(" ".repeat(cell_w), Style::new().bg(SURFACE))
                } else {
                    Span::raw(" ".repeat(cell_w))
                };
                spans.push(fill);
                spans.push(Span::raw(" "));
                continue;
            };
            // The event's first line in this column carries its title.
            let mark = if here.len() > 1 { "⚠" } else { "▌" };
            // An event hidden behind another one gets its title on its
            // first line of its own.
            let text = if labelled[c].contains(&r.id) {
                String::new()
            } else {
                labelled[c].insert(r.id.clone());
                let more = match starting.len() {
                    0 | 1 => String::new(),
                    n => format!(" +{}", n - 1),
                };
                if cell_w >= 14 {
                    let time = r.time_on(*d);
                    format!(
                        "{} {}{more}",
                        time.split(' ').next().unwrap_or(""),
                        r.summary
                    )
                } else {
                    format!("{}{more}", r.summary)
                }
            };
            let color = app
                .row_color(r)
                .map_or(ACCENT, |(r, g, b)| Color::Rgb(r, g, b));
            let is_sel = Some(&r.id) == selected.as_ref() && *d == app.selected_day;
            let text_style = if is_sel {
                bold().bg(PRIMARY).fg(FG)
            } else if r.declined {
                Style::new().fg(DIM).add_modifier(Modifier::CROSSED_OUT)
            } else if r.phase(app.now) == Phase::Past {
                Style::new().fg(DIM)
            } else {
                Style::new().fg(FG)
            };
            let mark_style = if here.len() > 1 {
                bold().fg(WARNING)
            } else {
                Style::new().fg(color)
            };
            let body = pad(ellipsize(&text, cell_w - 1), cell_w - 1);
            spans.push(Span::styled(
                mark,
                if is_sel {
                    mark_style.bg(PRIMARY)
                } else {
                    mark_style
                },
            ));
            spans.push(Span::styled(body, text_style));
            spans.push(Span::raw(" "));
        }
        grid.push(Line::from(spans));
    }
    // Scroll to the selected event, else now, else the start of the day.
    let sel_slot = selected.as_ref().and_then(|id| {
        let c = days.iter().position(|(d, _)| *d == app.selected_day)?;
        let (_, s, _) = timed[c].iter().find(|(r, _, _)| &r.id == id)?;
        Some((s - h0 * 60) / step)
    });
    let now_slot = days
        .iter()
        .any(|(d, _)| *d == app.today)
        .then(|| (now_min - h0 * 60) / step);
    let focus = sel_slot
        .or(now_slot)
        .unwrap_or((ws as i64 - h0) * per_hour)
        .clamp(0, slots);
    let offset = if slots > grid_h {
        (focus - grid_h / 3).clamp(0, slots - grid_h)
    } else {
        0
    };
    let head_h = head.len() as u16;
    frame.render_widget(
        Paragraph::new(head),
        Rect {
            height: head_h.min(area.height),
            ..area
        },
    );
    if area.height > head_h {
        frame.render_widget(
            Paragraph::new(grid).scroll((offset as u16, 0)),
            Rect {
                y: area.y + head_h,
                height: area.height - head_h,
                ..area
            },
        );
    }
}

fn draw_week_strip(frame: &mut Frame, app: &App, area: Rect) {
    frame.render_widget(Block::new().style(Style::new().bg(SURFACE)), area);
    let x0 = area.x + 1;
    for (i, c) in week_cells(app).iter().enumerate() {
        let x = x0 + i as u16 * WEEK_CELL_WIDTH;
        if x + WEEK_CELL_WIDTH > area.right() {
            break;
        }
        let mut style = Style::new().fg(if c.today { ACCENT } else { FG });
        if c.has_event {
            style = style.add_modifier(Modifier::BOLD);
        }
        if c.selected {
            style = if app.focus == Focus::Strip {
                bold().bg(ACCENT).fg(BG)
            } else {
                bold().bg(PRIMARY).fg(FG)
            };
        }
        let text = format!(
            "{} {}{}",
            c.day.format("%a").to_string().to_uppercase(),
            c.day.day(),
            if c.has_event { "·" } else { "" }
        );
        let rect = Rect {
            x,
            y: area.y,
            width: WEEK_CELL_WIDTH,
            height: area.height.min(3),
        };
        let mut lines = vec![Line::raw(""), Line::raw(text)];
        if let Some(bar) = busy_bar(app, c.day) {
            lines.push(Line::styled(
                bar,
                Style::new().fg(if c.today { ACCENT } else { DIM }),
            ));
        }
        frame.render_widget(
            Paragraph::new(lines)
                .alignment(Alignment::Center)
                .style(style),
            rect,
        );
    }
}

/// How busy a day is, for the week strip: `███░ 3h` (four blocks for a
/// working day, hours rounded; nothing on a free day).
pub fn busy_bar(app: &App, d: NaiveDate) -> Option<String> {
    let mins = app.busy_minutes(d);
    if mins == 0 {
        return None;
    }
    let (start, end) = app.work_hours;
    let day = (i64::from(end) - i64::from(start)).max(1) * 60;
    let full = ((mins * 4 + day / 2) / day).clamp(1, 4) as usize;
    let hours = if mins < 60 {
        format!("{mins}m")
    } else {
        format!("{}h", (mins + 30) / 60)
    };
    Some(format!(
        "{}{} {hours}",
        "█".repeat(full),
        "░".repeat(4 - full)
    ))
}

fn draw_status(frame: &mut Frame, app: &App, area: Rect) {
    // A message if there is one, else the "now / next" line (dimmed).
    let (text, style) = if !app.status.is_empty() {
        let style = if app.status_error {
            bold().fg(ERROR)
        } else {
            Style::new().fg(FG)
        };
        (app.status.clone(), style)
    } else {
        (app.ambient(), Style::new().fg(DIM))
    };
    let width = area.width.saturating_sub(1) as usize;
    frame.render_widget(
        Paragraph::new(format!(" {}", ellipsize(&text, width))).style(style.bg(SURFACE)),
        area,
    );
}

fn hint_width(key: &str, desc: &str) -> usize {
    key.chars().count() + 2 + desc.chars().count() + 3
}

/// The hints that fit in `width`, in priority order. Outside forms and
/// dialogs, room is always kept for `? all keys` at the end.
pub fn fit_hints(app: &App, width: usize) -> Vec<(&'static str, &'static str)> {
    let with_help = matches!(app.modal, None | Some(Modal::Details(_)));
    let help = ("?", "all keys");
    let mut budget = width.saturating_sub(if with_help {
        hint_width(help.0, help.1)
    } else {
        0
    });
    let mut out = Vec::new();
    for (k, d) in key_hints(app) {
        let w = hint_width(k, d);
        if w > budget {
            break;
        }
        budget -= w;
        out.push((k, d));
    }
    if with_help {
        out.push(help);
    }
    out
}

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    let mut spans = Vec::new();
    for (key, desc) in fit_hints(app, area.width as usize) {
        spans.push(Span::styled(format!(" {key} "), bold().fg(BG).bg(ACCENT)));
        spans.push(Span::styled(format!(" {desc}  "), Style::new().fg(DIM)));
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::new().bg(PANEL)),
        area,
    );
}

// -- modals ------------------------------------------------------------------

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    Rect {
        x: area.x + (area.width - w) / 2,
        y: area.y + (area.height - h) / 2,
        width: w,
        height: h,
    }
}

fn modal_block(border: Color) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(border))
        .style(Style::new().bg(SURFACE).fg(FG))
        .padding(Padding::new(2, 2, 1, 1))
}

fn button(label: &str, focused: bool, base: Color) -> Span<'static> {
    let style = if focused {
        bold().bg(ACCENT).fg(BG)
    } else {
        bold().bg(base).fg(FG)
    };
    Span::styled(format!(" {label} "), style)
}

/// Draw a one-line text input; returns the cursor cell if focused.
fn draw_input(
    frame: &mut Frame,
    input: &TextInput,
    placeholder: &str,
    focused: bool,
    area: Rect,
) -> Option<(u16, u16)> {
    let width = area.width.saturating_sub(2) as usize; // 1 col padding each side
    let start = input.cursor.saturating_sub(width.saturating_sub(1));
    let visible: String = input.value.chars().skip(start).take(width).collect();
    let bg = if focused { INPUT_FOCUS_BG } else { INPUT_BG };
    let line = if input.value.is_empty() {
        Line::styled(format!(" {placeholder}"), Style::new().fg(FAINT).bg(bg))
    } else if input.selected && focused {
        Line::from(vec![
            Span::raw(" "),
            Span::styled(visible, Style::new().fg(BG).bg(ACCENT)),
        ])
    } else {
        Line::styled(format!(" {visible}"), Style::new().fg(FG).bg(bg))
    };
    frame.render_widget(Paragraph::new(line).style(Style::new().bg(bg)), area);
    focused.then(|| (area.x + 1 + (input.cursor - start) as u16, area.y))
}

fn draw_form(frame: &mut Frame, f: &FormState, app: &App, area: Rect) {
    let rect = centered(area, FORM_WIDTH, FORM_ROWS + 4);
    frame.render_widget(Clear, rect);
    let title = match (&f.editing, &f.series) {
        (_, Some(_)) => " Edit all events ",
        (Some(_), None) => " Edit event ",
        (None, None) => " New event ",
    };
    let mut block = modal_block(PRIMARY).title(Line::styled(title, bold().fg(ACCENT)));
    let layout = form_layout(block.inner(rect), f.focus);
    if layout.above {
        block = block.title(Line::styled(" ▲ more ", Style::new().fg(DIM)).right_aligned());
    }
    if layout.below {
        block = block.title_bottom(Line::styled(" ▼ more ", Style::new().fg(DIM)).right_aligned());
    }
    frame.render_widget(block, rect);
    let rows = layout.rows;
    let label = |frame: &mut Frame, text: &str, r: Rect| {
        frame.render_widget(
            Paragraph::new(text.to_string()).style(Style::new().fg(DIM)),
            r,
        );
    };
    // Right-aligned on the label line: what the field means, or "?".
    let preview = |frame: &mut Frame, p: Option<String>, empty: bool, r: Rect| {
        let line = match p {
            Some(p) => Line::styled(format!("→ {p}"), Style::new().fg(SUCCESS)),
            None if empty => Line::raw(""),
            None => Line::styled("? not understood", Style::new().fg(WARNING)),
        };
        frame.render_widget(Paragraph::new(line).alignment(Alignment::Right), r);
    };
    let mut cursor = None;

    label(frame, "Event title:", rows[0]);
    cursor = cursor.or(draw_input(
        frame,
        &f.title,
        "e.g. Team sync",
        f.focus == FormField::Title,
        rows[1],
    ));

    let switch = |on: bool| {
        if on {
            bold().bg(ACCENT).fg(BG)
        } else {
            bold().fg(ACCENT)
        }
    };
    let meet = match &f.has_call {
        Some(label) => Span::styled(format!(" ▶ {label} (kept) "), Style::new().fg(SUCCESS)),
        None => Span::styled(
            format!(" [{}] Google Meet ", if f.meet { "x" } else { " " }),
            switch(f.focus == FormField::Meet),
        ),
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                format!(" [{}] All-day ", if f.all_day { "x" } else { " " }),
                switch(f.focus == FormField::AllDay),
            ),
            Span::raw("   "),
            meet,
        ])),
        rows[8],
    );
    let swatch = app
        .calendar(&f.calendar_id())
        .and_then(|c| c.color())
        .map_or(DIM, |(r, g, b)| Color::Rgb(r, g, b));
    let cal_line = if f.calendar_choosable() {
        vec![
            Span::styled(" Calendar  ", Style::new().fg(DIM)),
            Span::styled("● ", Style::new().fg(swatch)),
            Span::styled(
                format!("‹ {} ›", f.calendar_name()),
                switch(f.focus == FormField::Calendar),
            ),
        ]
    } else {
        vec![
            Span::styled(" Calendar  ", Style::new().fg(DIM)),
            Span::styled("● ", Style::new().fg(swatch)),
            Span::raw(f.calendar_name().to_string()),
        ]
    };
    frame.render_widget(Paragraph::new(Line::from(cal_line)), rows[9]);
    let repeat_line = if f.repeat_choosable() {
        vec![
            Span::styled(" Repeat    ", Style::new().fg(DIM)),
            Span::styled(
                format!("‹ {} ›", f.repeat_label()),
                switch(f.focus == FormField::Repeat),
            ),
        ]
    } else {
        vec![
            Span::styled(" Repeat    ", Style::new().fg(DIM)),
            Span::raw(format!("↻ {}", f.repeat_label())),
        ]
    };
    frame.render_widget(Paragraph::new(Line::from(repeat_line)), rows[10]);
    let mut kind_line = vec![];
    if !f.kind_shown() {
    } else if f.kind_choosable() {
        kind_line.push(Span::styled(" Kind      ", Style::new().fg(DIM)));
        kind_line.push(Span::styled(
            format!("‹ {} ›", f.kind.label()),
            switch(f.focus == FormField::Kind),
        ));
    } else {
        kind_line.push(Span::styled(" Kind      ", Style::new().fg(DIM)));
        kind_line.push(Span::raw(f.kind.label()));
    }
    if f.kind_shown() && !f.kind_note().is_empty() {
        kind_line.push(Span::styled(
            format!("  {}", f.kind_note()),
            Style::new().fg(DIM),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(kind_line)), rows[11]);

    let (start_hint, end_hint) = time_hints(f.all_day);
    // On the focused time field, to the right of its value: what to type.
    // (Styled as a span: a style on the whole paragraph would recolour the
    // selected value on the same row.)
    let typing_hint = |frame: &mut Frame, hint: &str, r: Rect| {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!("type {hint} "),
                Style::new().fg(DIM),
            )))
            .alignment(Alignment::Right),
            r,
        );
    };
    label(frame, "Start:", rows[3]);
    preview(
        frame,
        f.start_preview(),
        f.start.value.trim().is_empty(),
        rows[3],
    );
    cursor = cursor.or(draw_input(
        frame,
        &f.start,
        start_hint,
        f.focus == FormField::Start,
        rows[4],
    ));
    if f.focus == FormField::Start && !f.start.value.is_empty() {
        typing_hint(frame, start_hint, rows[4]);
    }
    label(frame, "End:", rows[5]);
    preview(
        frame,
        f.end_preview(),
        f.end.value.trim().is_empty(),
        rows[5],
    );
    cursor = cursor.or(draw_input(
        frame,
        &f.end,
        end_hint,
        f.focus == FormField::End,
        rows[6],
    ));
    if f.focus == FormField::End && !f.end.value.is_empty() {
        typing_hint(frame, end_hint, rows[6]);
    }
    label(frame, "Guests (optional):", rows[12]);
    if f.notify_shown() {
        frame.render_widget(
            Paragraph::new(Line::styled(
                format!(" [{}] Email guests ", if f.notify { "x" } else { " " }),
                switch(f.focus == FormField::Notify),
            ))
            .alignment(Alignment::Right),
            rows[12],
        );
    }
    cursor = cursor.or(draw_people_input(
        frame,
        app,
        &f.guests,
        "type a name or an email",
        f.focus == FormField::Guests,
        rows[13],
    ));
    label(frame, "Location (optional):", rows[14]);
    if let Some(room) = f.room.as_deref() {
        let name = app.rooms.label(room);
        let more = match f.extra_rooms {
            0 => String::new(),
            n if !f.room_changed() => format!(" +{n}"),
            _ => String::new(),
        };
        let (text, style) = match app.room_free(f, room) {
            RoomFree::Busy => (format!("⚠ room {name} is booked then"), bold().fg(WARNING)),
            RoomFree::Free => (
                format!("room {name}{more} ✓ free"),
                Style::new().fg(SUCCESS),
            ),
            RoomFree::Unknown => (format!("room {name}{more}"), Style::new().fg(SUCCESS)),
        };
        frame.render_widget(
            Paragraph::new(Line::styled(text, style)).alignment(Alignment::Right),
            rows[14],
        );
    }
    cursor = cursor.or(draw_input(
        frame,
        &f.location,
        "a room, an address or a link",
        f.focus == FormField::Location,
        rows[15],
    ));
    label(frame, "Description (optional):", rows[16]);
    cursor = cursor.or(draw_input(
        frame,
        &f.description,
        "notes…",
        f.focus == FormField::Description,
        rows[17],
    ));
    let color_swatch = match f.color.as_deref().and_then(model::event_color) {
        Some((r, g, b)) => Color::Rgb(r, g, b),
        None => swatch,
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Reminder  ", Style::new().fg(DIM)),
            Span::styled(
                format!("‹ {} ›", f.reminder_label()),
                switch(f.focus == FormField::Reminder),
            ),
            Span::styled("   Colour ", Style::new().fg(DIM)),
            Span::styled("● ", Style::new().fg(color_swatch)),
            Span::styled(
                format!("‹ {} ›", f.color_name()),
                switch(f.focus == FormField::Color),
            ),
        ])),
        rows[18],
    );

    // The error line; when there is none, a clash warning.
    let warning = f
        .kind_warning()
        .or_else(|| app.form_room_warning(f))
        .or_else(|| app.form_clash(f));
    let (msg, style) = match warning {
        Some(w) if f.error.is_empty() => (w, bold().fg(WARNING)),
        _ => (f.error.clone(), bold().fg(ERROR)),
    };
    frame.render_widget(
        Paragraph::new(ellipsize(&msg, rows[19].width as usize)).style(style),
        rows[19],
    );
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            button("Cancel", f.focus == FormField::Cancel, PANEL),
            Span::raw("  "),
            button("Save", f.focus == FormField::Save, PRIMARY),
        ]))
        .alignment(Alignment::Right),
        rows[21],
    );
    if f.focus == FormField::Guests && rows[13].height > 0 {
        draw_suggestions(frame, app, &f.guests, rows[13], area);
    }
    if f.focus == FormField::Location && rows[15].height > 0 {
        draw_room_suggestions(frame, app, f, rows[15], area);
    }
    if let Some(pos) = cursor {
        frame.set_cursor_position(pos);
    }
}

/// Draw a people field: the people chosen, by name, then what is being
/// typed. Returns the cursor cell if focused.
fn draw_people_input(
    frame: &mut Frame,
    app: &App,
    input: &PeopleInput,
    placeholder: &str,
    focused: bool,
    area: Rect,
) -> Option<(u16, u16)> {
    let bg = if focused { INPUT_FOCUS_BG } else { INPUT_BG };
    if let Some(name) = &input.naming {
        // Ctrl-G: "Save 3 people as group: name▏"
        let n = input.valid_emails().len();
        let who = if n == 1 {
            "1 person".to_string()
        } else {
            format!("{n} people")
        };
        let prompt = format!(" Save {who} as group: ");
        let at = prompt.chars().count() + name.cursor;
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(prompt, bold().fg(ACCENT)),
                Span::styled(name.value.clone(), Style::new().fg(FG)),
            ]))
            .style(Style::new().bg(bg)),
            area,
        );
        return focused.then(|| {
            (
                area.x + (at as u16).min(area.width.saturating_sub(1)),
                area.y,
            )
        });
    }
    if input.chosen.is_empty() {
        return draw_input(frame, &input.text, placeholder, focused, area);
    }
    // Every char with its style; people in the accent colour, the one
    // highlighted with ← (to remove) reversed.
    let mut cells: Vec<(char, Style)> = Vec::new();
    let mut sel_at = None;
    for (i, email) in input.chosen.iter().enumerate() {
        let name = app.person_label(email);
        let style = if input.sel == Some(i) && focused {
            sel_at = Some(cells.len());
            bold().fg(BG).bg(ACCENT)
        } else {
            bold().fg(ACCENT)
        };
        cells.extend(name.chars().map(|c| (c, style)));
        if input.is_optional(email) {
            let mark = style
                .remove_modifier(Modifier::BOLD)
                .add_modifier(Modifier::ITALIC);
            let mark = if input.sel == Some(i) && focused {
                mark
            } else {
                mark.fg(DIM)
            };
            cells.extend(" (optional)".chars().map(|c| (c, mark)));
        }
        // A comma after the last name only while adding more.
        let last = i + 1 == input.chosen.len();
        if !last || focused || !input.text.value.is_empty() {
            cells.extend(", ".chars().map(|c| (c, Style::new().fg(DIM))));
        }
    }
    let typed_at = cells.len();
    cells.extend(input.text.value.chars().map(|c| (c, Style::new().fg(FG))));
    let cursor = sel_at.unwrap_or(typed_at + input.text.cursor);
    // Scroll so the cursor stays in view.
    let width = area.width.saturating_sub(2) as usize;
    let start = cursor.saturating_sub(width.saturating_sub(1));
    let mut spans = vec![Span::raw(" ")];
    for (c, style) in cells.iter().skip(start).take(width) {
        match spans.last_mut() {
            Some(last) if last.style == *style => last.content.to_mut().push(*c),
            _ => spans.push(Span::styled(c.to_string(), *style)),
        }
    }
    frame.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::new().bg(bg)),
        area,
    );
    focused.then(|| (area.x + 1 + (cursor - start) as u16, area.y))
}

/// The people matching what is typed in a people field, in a box under it
/// (above it when there is no room below).
fn draw_suggestions(frame: &mut Frame, app: &App, input: &PeopleInput, field: Rect, screen: Rect) {
    let found = app.suggestions(input);
    if found.is_empty() {
        return;
    }
    let height = found.len() as u16 + 2;
    let below = field.y + 1;
    let y = if below + height <= screen.y + screen.height {
        below
    } else {
        field.y.saturating_sub(height)
    };
    let rect = Rect {
        x: field.x,
        y,
        width: field.width,
        height,
    };
    frame.render_widget(Clear, rect);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(ACCENT))
        .style(Style::new().bg(PANEL).fg(FG));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let pick = input.pick.min(found.len() - 1);
    let lines: Vec<Line> = found
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (main, detail) = match s {
                Suggestion::Person(p) => {
                    let times = if p.meetings == 1 {
                        "1 event".to_string()
                    } else {
                        format!("{} events", p.meetings)
                    };
                    match &p.name {
                        Some(name) => (name.clone(), format!("{}  · {times}", p.email)),
                        None => (p.email.clone(), format!("· {times}")),
                    }
                }
                Suggestion::Group { name, emails } => {
                    let who: Vec<String> = emails.iter().map(|e| app.person_label(e)).collect();
                    (
                        name.clone(),
                        format!("group · {} people: {}", emails.len(), who.join(", ")),
                    )
                }
                Suggestion::Guess { email } => (email.clone(), "not met yet · your domain".into()),
            };
            let (marker, main_style, detail_style) = if i == pick {
                (
                    "▸ ",
                    bold().fg(BG).bg(ACCENT),
                    Style::new().fg(BG).bg(ACCENT),
                )
            } else {
                ("  ", bold().fg(FG), Style::new().fg(DIM))
            };
            // Pad to the box's width, so the highlight fills the row.
            let detail = pad(format!("  {detail}"), inner.width as usize);
            Line::from(vec![
                Span::styled(marker, main_style),
                Span::styled(main, main_style),
                Span::styled(detail, detail_style),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Matching rooms under Location: name, and whether it is free then.
fn draw_room_suggestions(frame: &mut Frame, app: &App, f: &FormState, field: Rect, screen: Rect) {
    let found = app.room_suggestions(f);
    if found.is_empty() {
        return;
    }
    let height = found.len() as u16 + 2;
    let below = field.y + 1;
    let y = if below + height <= screen.y + screen.height {
        below
    } else {
        field.y.saturating_sub(height)
    };
    let rect = Rect {
        x: field.x,
        y,
        width: field.width,
        height,
    };
    frame.render_widget(Clear, rect);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(ACCENT))
        .style(Style::new().bg(PANEL).fg(FG));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let pick = f.room_pick.min(found.len() - 1);
    let lines: Vec<Line> = found
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let (state, state_fg) = match app.room_free(f, &r.email) {
                RoomFree::Free => ("free", SUCCESS),
                RoomFree::Busy => ("⚠ booked", WARNING),
                RoomFree::Unknown => ("", DIM),
            };
            let (marker, main_style, state_style) = if i == pick {
                ("▸ ", bold().fg(BG).bg(ACCENT), bold().fg(BG).bg(ACCENT))
            } else {
                ("  ", bold().fg(FG), Style::new().fg(state_fg))
            };
            let width = inner.width as usize;
            let room = width.saturating_sub(2 + state.chars().count() + 1);
            let name = ellipsize(&r.name, room);
            let fill =
                " ".repeat(width.saturating_sub(2 + name.chars().count() + state.chars().count()));
            Line::from(vec![
                Span::styled(marker, main_style),
                Span::styled(name, main_style),
                Span::styled(fill, main_style),
                Span::styled(state, state_style),
            ])
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}

/// Examples of what the start and end fields accept.
pub fn time_hints(all_day: bool) -> (&'static str, &'static str) {
    if all_day {
        ("2026-02-05, fri, tomorrow", "a date, or +3d")
    } else {
        ("3pm, 14:30, tomorrow 10am", "16:00, +30m, +1h")
    }
}

/// The form's width: room for the longest Reminder and Colour choices on
/// one line ("‹ Calendar's default ›   Colour ● ‹ Calendar's ›").
const FORM_WIDTH: u16 = 70;

/// The form's lines: 19 field rows, then the error line, a gap, buttons.
const FORM_ROWS: u16 = 22;
const FORM_FIELD_ROWS: u16 = 19;

struct FormLayout {
    /// One rect per form row; rows scrolled out of view have no height.
    rows: Vec<Rect>,
    above: bool,
    below: bool,
}

/// First and last row of each field (label and input).
fn focus_rows(focus: FormField) -> (u16, u16) {
    match focus {
        FormField::Title => (0, 1),
        FormField::Start => (3, 4),
        FormField::End => (5, 6),
        FormField::AllDay | FormField::Meet => (8, 8),
        FormField::Calendar => (9, 9),
        FormField::Repeat => (10, 10),
        FormField::Kind => (11, 11),
        FormField::Guests | FormField::Notify => (12, 13),
        FormField::Location => (14, 15),
        FormField::Description => (16, 17),
        FormField::Reminder | FormField::Color | FormField::Cancel | FormField::Save => (18, 18),
    }
}

/// Lay the form out in `inner`. When it is too short, the error line and
/// the buttons stay at the bottom and the fields scroll to keep the focused
/// one in view.
fn form_layout(inner: Rect, focus: FormField) -> FormLayout {
    let line = |y: u16, height: u16| Rect {
        x: inner.x,
        y,
        width: inner.width,
        height,
    };
    if inner.height >= FORM_ROWS {
        return FormLayout {
            rows: (0..FORM_ROWS).map(|i| line(inner.y + i, 1)).collect(),
            above: false,
            below: false,
        };
    }
    let field_h = inner.height.saturating_sub(2);
    let (top, bottom) = focus_rows(focus);
    let offset = (bottom + 1).saturating_sub(field_h).min(top);
    let mut rows: Vec<Rect> = (0..FORM_FIELD_ROWS)
        .map(|i| {
            if i >= offset && i - offset < field_h {
                line(inner.y + i - offset, 1)
            } else {
                line(inner.y, 0)
            }
        })
        .collect();
    let bottom_y = inner.y + inner.height;
    rows.push(line(bottom_y.saturating_sub(2), 1)); // error
    rows.push(line(inner.y, 0)); // gap
    rows.push(line(bottom_y.saturating_sub(1), 1)); // buttons
    FormLayout {
        rows,
        above: offset > 0,
        below: offset + field_h < FORM_FIELD_ROWS,
    }
}

/// The free-time finder: a length, then the open gaps.
fn draw_free(frame: &mut Frame, st: &FreeState, app: &App, area: Rect) {
    // Wider with a second zone: its times go on each line too.
    let widest = if app.zone.is_some() { 82 } else { 64 };
    let rect = centered(
        area,
        area.width.saturating_sub(4).min(widest),
        area.height.saturating_sub(2),
    );
    frame.render_widget(Clear, rect);
    let title = match &st.follow_up {
        Some(fu) => format!(" Follow-up: {} ", ellipsize(&fu.of, 40)),
        None => " Free time ".to_string(),
    };
    let block = modal_block(PRIMARY).title(Line::styled(title, bold().fg(ACCENT)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let [length, with, about, note, _, list] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(inner);
    let [with_label, with_input] =
        Layout::horizontal([Constraint::Length(8), Constraint::Min(1)]).areas(with);
    frame.render_widget(
        Paragraph::new("With").style(Style::new().fg(DIM)),
        with_label,
    );
    let hint = if st.typing {
        "names or emails, then Enter"
    } else {
        "Tab: add people to find a time with"
    };
    if let Some(pos) = draw_people_input(frame, app, &st.with, hint, st.typing, with_input) {
        frame.set_cursor_position(pos);
    }
    let mins = st.minutes();
    let len_text = |m: i64| {
        let t = chrono::NaiveDateTime::default();
        crate::when::length_text(t, t + Duration::minutes(m), false)
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Length  ", Style::new().fg(DIM)),
            Span::styled(format!("‹ {} ›", len_text(mins)), bold().bg(ACCENT).fg(BG)),
        ])),
        length,
    );
    let (ws, we) = app.work_hours;
    let from = app.free_start(st);
    frame.render_widget(
        Paragraph::new(ellipsize(
            &format!(
                "Mon–Fri {ws:02}:00–{we:02}:00 · {} · {}",
                match st.looked_up.len() - st.unknown.len().min(st.looked_up.len()) {
                    0 => "your own calendars".to_string(),
                    1 => "you + 1 person".to_string(),
                    n => format!("you + {n} people"),
                },
                if from.date() == app.today {
                    format!("next {} days", FREE_DAYS)
                } else {
                    format!("{} days from {}", FREE_DAYS, from.format("%a %d %b"))
                }
            ),
            inner.width as usize,
        ))
        .style(Style::new().fg(DIM)),
        about,
    );
    let slots = app.free_slots_for(st);
    let loading = app.range_loading(from.date(), FREE_DAYS);
    let mut msg = match (slots.is_empty(), loading) {
        _ if st.error.is_some() => st.error.clone().unwrap_or_default(),
        _ if st.pending => "Checking their calendars…".to_string(),
        (_, true) => "Still loading some days — the list may change.".to_string(),
        _ if !app.range_loaded(from.date(), FREE_DAYS) => {
            "Your events for these days aren't loaded — press r, then try again.".to_string()
        }
        (true, false) => format!(
            "No {} gap in your working hours in these two weeks.",
            len_text(mins)
        ),
        (false, false) => format!("{} gaps — Enter books the start of one.", slots.len()),
    };
    if !st.unknown.is_empty() && st.error.is_none() && !st.pending {
        let who: Vec<String> = st
            .unknown
            .iter()
            .map(|(id, why)| format!("{} ({why})", app.person_label(id)))
            .collect();
        msg = format!("Can't see: {}. {msg}", who.join(", "));
    }
    frame.render_widget(
        Paragraph::new(ellipsize(&msg, inner.width as usize)).style(Style::new().fg(DIM)),
        note,
    );
    let width = list.width as usize;
    let cursor = st.cursor.min(slots.len().saturating_sub(1));
    let mut lines: Vec<Line> = Vec::new();
    let mut last_day = None;
    for (i, s) in slots.iter().enumerate() {
        let day = if last_day == Some(s.start.date()) {
            String::new()
        } else {
            crate::app::day_word(s.start.date(), app.today)
        };
        last_day = Some(s.start.date());
        let style = if i == cursor {
            bold().bg(PRIMARY).fg(FG)
        } else {
            Style::new().fg(FG)
        };
        let there = app
            .zone
            .as_ref()
            .map_or(String::new(), |z| format!("   {}", z.span(s.start, s.end)));
        let text = format!(
            " {day:<11} {} – {}   {}{there}",
            s.start.format("%H:%M"),
            s.end.format("%H:%M"),
            crate::when::length_text(s.start, s.end, false)
        );
        lines.push(Line::styled(pad(ellipsize(&text, width), width), style));
    }
    let height = list.height as usize;
    let offset = if lines.len() > height {
        cursor.saturating_sub(height / 2).min(lines.len() - height)
    } else {
        0
    };
    frame.render_widget(Paragraph::new(lines).scroll((offset as u16, 0)), list);
    if st.typing {
        draw_suggestions(frame, app, &st.with, with_input, area);
    }
}

/// "Which occurrences?" for a repeating event.
fn draw_scope(frame: &mut Frame, sc: &ScopeState, area: Rect) {
    let deleting = sc.action == ScopeAction::Delete;
    let (title, border) = match &sc.action {
        ScopeAction::Edit => (" Edit repeating event ", PRIMARY),
        ScopeAction::Delete => (" Delete repeating event ", ERROR),
        ScopeAction::Respond(..) => (" Answer repeating event ", ACCENT),
    };
    let height = sc.choices.len() as u16 + if deleting { 9 } else { 7 };
    let rect = centered(area, 54, height);
    frame.render_widget(Clear, rect);
    let block = modal_block(border).title(Line::styled(title, bold().fg(border)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let width = inner.width as usize;
    let mut lines = vec![
        Line::styled(ellipsize(&sc.row.summary, width), bold()),
        Line::raw(""),
    ];
    for (i, c) in sc.choices.iter().enumerate() {
        let on = i == sc.cursor;
        let style = if on {
            bold().bg(ACCENT).fg(BG)
        } else {
            Style::new().fg(FG)
        };
        let text = format!(" ({}) {} ", if on { "•" } else { " " }, c.label());
        lines.push(Line::styled(text, style));
    }
    if deleting {
        lines.push(Line::raw(""));
        let what = match sc.choices.get(sc.cursor) {
            Some(Scope::All) => "Every occurrence goes. This cannot be undone.",
            Some(Scope::Following) => "Earlier ones stay. This cannot be undone.",
            _ => "Only this one goes. This cannot be undone.",
        };
        lines.push(Line::styled(what, Style::new().fg(DIM)));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

/// The search panel: the query, a note, then one line per result.
fn draw_search(frame: &mut Frame, se: &SearchState, app: &App, area: Rect) {
    let rect = centered(
        area,
        area.width.saturating_sub(4).min(90),
        area.height.saturating_sub(2),
    );
    frame.render_widget(Clear, rect);
    let block = modal_block(PRIMARY).title(Line::styled(" Search ", bold().fg(ACCENT)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let [input, note_area, _, list] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(inner);
    if let Some(pos) = draw_input(
        frame,
        &se.input,
        "title, place, notes or a guest",
        true,
        input,
    ) {
        frame.set_cursor_position(pos);
    }
    let note = if se.note.is_empty() {
        "Searches your shown calendars, a year back and a year ahead."
    } else {
        se.note.as_str()
    };
    frame.render_widget(
        Paragraph::new(ellipsize(note, inner.width as usize)).style(Style::new().fg(DIM)),
        note_area,
    );
    let width = list.width as usize;
    let mut lines: Vec<Line> = Vec::new();
    let mut cursor_line = 0;
    let mut marked_today = false;
    for (i, r) in se.results.iter().enumerate() {
        let past = r.last_day < app.today;
        if !past && !marked_today && i > 0 {
            let label = " today ";
            lines.push(Line::from(vec![
                Span::styled("──", Style::new().fg(ERROR)),
                Span::styled(label, bold().fg(ERROR)),
                Span::styled(
                    "─".repeat(width.saturating_sub(label.len() + 2)),
                    Style::new().fg(ERROR),
                ),
            ]));
        }
        marked_today |= !past;
        let selected = i == se.cursor;
        if selected {
            cursor_line = lines.len();
        }
        let base = if selected {
            bold().bg(PRIMARY).fg(FG)
        } else if past {
            Style::new().fg(DIM)
        } else {
            Style::new().fg(FG)
        };
        let color = app
            .row_color(r)
            .map_or(DIM, |(cr, cg, cb)| Color::Rgb(cr, cg, cb));
        let lead = format!("{}  {:<13}  ", r.day.format("%a %d %b %Y"), r.time_display);
        let tag = if r.event.is_recurring() { " ↻" } else { "" };
        let room = width.saturating_sub(1 + lead.chars().count() + tag.chars().count());
        let title = ellipsize(&r.summary, room);
        let fill = room.saturating_sub(title.chars().count());
        lines.push(Line::from(vec![
            Span::styled("▌", Style::new().fg(color)),
            Span::styled(lead, base),
            Span::styled(title, base),
            Span::styled(tag, base),
            Span::styled(" ".repeat(fill), base),
        ]));
    }
    let height = list.height as usize;
    let offset = if lines.len() > height {
        cursor_line
            .saturating_sub(height / 2)
            .min(lines.len() - height)
    } else {
        0
    };
    frame.render_widget(Paragraph::new(lines).scroll((offset as u16, 0)), list);
}

/// The calendar picker: every calendar with its colour and whether it is shown.
fn draw_calendars(frame: &mut Frame, app: &App, highlight: usize, area: Rect) {
    let cals = app.calendars();
    let height = (cals.len() as u16 + 6).min(area.height.saturating_sub(2));
    let rect = centered(area, area.width.saturating_sub(4).min(64), height);
    frame.render_widget(Clear, rect);
    let block = modal_block(ACCENT).title(Line::styled(" Calendars ", bold().fg(ACCENT)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let width = inner.width as usize;
    let mut lines = vec![
        Line::styled("Space shows or hides a calendar.", Style::new().fg(DIM)),
        Line::raw(""),
    ];
    for (i, c) in cals.iter().enumerate() {
        let shown = app.is_shown(c);
        let note = if c.primary {
            "  main"
        } else if !c.writable() {
            "  read-only"
        } else {
            ""
        };
        let swatch = c.color().map_or(DIM, |(r, g, b)| Color::Rgb(r, g, b));
        let selected = i == highlight;
        let base = if selected {
            Style::new().bg(PRIMARY).fg(FG)
        } else {
            Style::new().fg(if shown { FG } else { DIM })
        };
        let name = ellipsize(c.name(), width.saturating_sub(8 + note.chars().count()));
        let used = 6 + name.chars().count() + note.chars().count();
        lines.push(Line::from(vec![
            Span::styled(
                format!(" [{}] ", if shown { "x" } else { " " }),
                base.add_modifier(Modifier::BOLD),
            ),
            Span::styled("●", base.fg(swatch)),
            Span::styled(format!(" {name}"), base),
            Span::styled(note.to_string(), base.fg(if selected { FG } else { DIM })),
            Span::styled(" ".repeat(width.saturating_sub(used)), base),
        ]));
    }
    let offset = (highlight as u16 + 3).saturating_sub(inner.height);
    frame.render_widget(Paragraph::new(lines).scroll((offset, 0)), inner);
}

fn draw_confirm(frame: &mut Frame, c: &ConfirmState, area: Rect) {
    let rect = centered(area, 54, 9);
    frame.render_widget(Clear, rect);
    let block = modal_block(ERROR).title(Line::styled(" Delete event ", bold().fg(ERROR)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let width = inner.width as usize;
    let lines = vec![
        Line::raw(ellipsize(&format!("Delete event: {}", c.summary), width)),
        Line::styled(c.when.clone(), Style::new().fg(DIM)),
        Line::raw("This cannot be undone."),
        Line::raw(""),
        Line::from(vec![
            button("Cancel", !c.delete_focused, PANEL),
            Span::raw("  "),
            button("Delete", c.delete_focused, ERROR),
        ])
        .alignment(Alignment::Right),
    ];
    frame.render_widget(Paragraph::new(lines), inner);
}

/// The details panel's lines (pure; also used by the tests).
pub fn details_lines(d: &DetailsState, app: &App) -> Vec<Line<'static>> {
    let today = app.today;
    let ev = &d.row.event;
    let label = |name: &str| Span::styled(format!("{name:<10}"), Style::new().fg(DIM));
    let mut lines = vec![
        Line::styled(d.row.summary.clone(), bold().fg(ACCENT)),
        Line::styled(
            format!(
                "{}   {}",
                day_header_text(d.row.day, today),
                d.row.time_display
            ),
            Style::new().fg(FG),
        ),
    ];
    if let (Some(z), Some(s), Some(e)) = (&app.zone, d.row.start, d.row.end) {
        lines.push(Line::styled(
            z.span(s.naive_local(), e.naive_local()),
            Style::new().fg(DIM),
        ));
    }
    lines.push(Line::raw(""));
    if let Some(c) = app
        .calendar(&d.row.calendar)
        .filter(|_| app.calendars().len() > 1)
    {
        let swatch = app
            .row_color(&d.row)
            .map_or(DIM, |(r, g, b)| Color::Rgb(r, g, b));
        let mut spans = vec![
            label("Calendar"),
            Span::styled("● ", Style::new().fg(swatch)),
            Span::raw(c.name().to_string()),
        ];
        if !c.writable() {
            spans.push(Span::styled("  read-only", Style::new().fg(DIM)));
        }
        lines.push(Line::from(spans));
    }
    if ev.is_recurring() {
        lines.push(Line::from(vec![
            label("Repeats"),
            Span::raw("↻ part of a repeating series"),
        ]));
    }
    if let Some(m) = links::meeting_link(ev) {
        lines.push(Line::from(vec![
            label("Join"),
            Span::styled(format!("{} ", m.label), bold().fg(SUCCESS)),
            Span::styled(
                m.url,
                Style::new().fg(ACCENT).add_modifier(Modifier::UNDERLINED),
            ),
        ]));
    }
    for phone in links::phone_entries(ev) {
        lines.push(Line::from(vec![label("Dial-in"), Span::raw(phone)]));
    }
    let kind = ev.kind();
    if kind.is_special() {
        let mut text = kind.label().to_string();
        if let Some(place) = ev.working_place() {
            text = format!("{text}: {place}");
        }
        let note = match kind {
            model::Kind::OutOfOffice | model::Kind::FocusTime => "  declines clashing invitations",
            _ => "",
        };
        lines.push(Line::from(vec![
            label("Kind"),
            Span::styled(text, bold().fg(ACCENT)),
            Span::styled(note, Style::new().fg(DIM)),
        ]));
    }
    if let Some(loc) = ev.location.as_deref().filter(|l| !l.trim().is_empty()) {
        lines.push(Line::from(vec![
            label("Where"),
            Span::raw(loc.trim().to_string()),
        ]));
    }
    let rooms: Vec<_> = ev
        .attendees
        .iter()
        .filter(|a| a.resource || crate::rooms::is_room(&a.email))
        .collect();
    for (i, a) in rooms.iter().enumerate() {
        let name = a
            .display_name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| app.rooms.label(&a.email));
        let (state, color) = match a.response_status.as_str() {
            "accepted" => ("✓ booked", SUCCESS),
            "declined" => ("✗ declined: taken, or not allowed", ERROR),
            "tentative" => ("? tentative", WARNING),
            _ => ("… waiting for the room", DIM),
        };
        lines.push(Line::from(vec![
            label(if i == 0 { "Room" } else { "" }),
            Span::raw(format!("{name}  ")),
            Span::styled(state, Style::new().fg(color)),
        ]));
    }
    let others = links::other_links(ev);
    for (i, url) in others.iter().enumerate() {
        lines.push(Line::from(vec![
            label(if i == 0 { "Links" } else { "" }),
            Span::styled(url.clone(), Style::new().fg(ACCENT)),
        ]));
    }
    if let Some(resp) = ev.my_response() {
        let (text, color) = match resp {
            "accepted" => ("accepted", SUCCESS),
            "declined" => ("declined", ERROR),
            "tentative" => ("maybe", WARNING),
            _ => ("not answered yet", WARNING),
        };
        let mut spans = vec![label("You"), Span::styled(text, bold().fg(color))];
        if !ev.organized_by_me() && d.row.calendar == app.primary_id() {
            spans.push(Span::styled(
                "   a accept · m maybe · x decline (with a note)",
                Style::new().fg(DIM),
            ));
        }
        lines.push(Line::from(spans));
    }
    let guests: Vec<_> = ev.attendees.iter().filter(|a| !a.resource).collect();
    if !guests.is_empty() {
        let yes = guests
            .iter()
            .filter(|a| a.response_status == "accepted")
            .count();
        lines.push(Line::from(vec![
            label("Guests"),
            Span::raw(format!("{} · {yes} yes", guests.len())),
        ]));
        const SHOWN: usize = 12;
        for a in guests.iter().take(SHOWN) {
            let (mark, color) = match a.response_status.as_str() {
                "accepted" => ("✓", SUCCESS),
                "declined" => ("✗", ERROR),
                "tentative" => ("?", WARNING),
                _ => ("·", DIM),
            };
            let mut spans = vec![
                label(""),
                Span::styled(format!("{mark} "), bold().fg(color)),
                Span::raw(match &a.display_name {
                    Some(n) if !n.trim().is_empty() => n.clone(),
                    _ => app.person_label(&a.email),
                }),
            ];
            if a.organizer {
                spans.push(Span::styled("  organizer", Style::new().fg(DIM)));
            }
            if a.optional {
                spans.push(Span::styled(
                    "  optional",
                    Style::new().fg(DIM).add_modifier(Modifier::ITALIC),
                ));
            }
            lines.push(Line::from(spans));
            if let Some(c) = a.comment.as_deref().map(links::printable)
                && !c.trim().is_empty()
            {
                lines.push(Line::from(vec![
                    label(""),
                    Span::styled(
                        format!("  \"{}\"", c.trim()),
                        Style::new().fg(DIM).add_modifier(Modifier::ITALIC),
                    ),
                ]));
            }
        }
        if guests.len() > SHOWN {
            lines.push(Line::from(vec![
                label(""),
                Span::styled(
                    format!("+{} more", guests.len() - SHOWN),
                    Style::new().fg(DIM),
                ),
            ]));
        }
    }
    if links::meeting_link(ev).is_none()
        && others.is_empty()
        && ev.location.is_none()
        && guests.is_empty()
    {
        lines.push(Line::styled(
            "No meeting link or location.",
            Style::new().fg(DIM),
        ));
    }
    if app.has_notes(&d.row) {
        lines.push(Line::from(vec![
            label("Notes"),
            Span::styled("✎ your notes", Style::new().fg(ACCENT)),
            Span::styled("   N opens them", Style::new().fg(DIM)),
        ]));
    }
    if let Some(desc) = ev
        .description
        .as_deref()
        .map(links::plain_text)
        .filter(|t| !t.is_empty())
    {
        lines.push(Line::raw(""));
        lines.push(Line::styled("Description", bold().fg(DIM)));
        lines.extend(desc.lines().map(|l| Line::raw(l.to_string())));
    }
    lines
}

fn draw_details(frame: &mut Frame, d: &DetailsState, app: &App, area: Rect) {
    let width = area.width.saturating_sub(4).min(84);
    let lines = details_lines(d, app);
    // Room for the content (+ wrapping slack), the padding and the border.
    let height = (lines.len() as u16 + 6)
        .min(area.height.saturating_sub(2))
        .max(8);
    let rect = centered(area, width, height);
    frame.render_widget(Clear, rect);
    let block = modal_block(ACCENT).title(Line::styled(" Event details ", bold().fg(ACCENT)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let max_scroll = (lines.len() as u16).saturating_sub(1);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((d.scroll.min(max_scroll), 0)),
        inner,
    );
}

/// The `?` key reference: (section, [(keys, what)]).
pub const HELP: &[(&str, &[(&str, &str)])] = &[
    (
        "Days",
        &[
            ("j / k   ↓ / ↑", "next / previous event on the day"),
            ("[ / ]", "previous / next day"),
            ("h / l   ← / →", "previous / next week"),
            ("PgUp / PgDn", "page the mini calendar by month"),
            ("t  (g)", "today"),
            ("A", "agenda: two weeks in one list (A again: one day)"),
            ("w", "week: a grid of the open week (w again: one day)"),
            ("Tab", "calendar grid (hjkl, Enter) → week strip → back"),
            ("Esc / Shift-Tab", "back to the event list"),
        ],
    ),
    (
        "Events",
        &[
            ("Enter  (v)", "details: call link, dial-in, location, notes"),
            ("o", "join the selected event's call"),
            ("J", "join the call on now or starting within 10 min"),
            ("n / e / d", "new / edit / delete"),
            ("m", "move: ↑/↓ 15 minutes, ←/→ a day, Enter saves"),
            ("N", "notes: the meeting's notes in your editor (✎)"),
            ("D", "duplicate: a new event like the selected one"),
            ("F", "follow-up: the next time its people are all free"),
            ("a", "quick add: \"Lunch with Sam tomorrow 1pm\""),
            ("/", "search titles, places, notes and guests"),
            ("f", "free time: gaps in your working hours to book"),
            ("f, Tab", "…with people: names or emails, Enter checks"),
            ("c", "calendars: show / hide each one"),
            ("r", "refresh now (also automatic every 5 minutes)"),
            ("q  Ctrl-C", "quit"),
        ],
    ),
    (
        "Details panel",
        &[
            ("o / y", "join the call / copy its link"),
            ("a / m / x", "accept / maybe / decline an invitation"),
            ("x", "decline asks for a note for the organizer"),
            ("M / N", "move / notes"),
            ("w", "open the event in Google Calendar"),
            ("e / d", "edit / delete"),
            ("D", "duplicate: a new event like this one"),
            ("F", "follow-up with the same people"),
            ("j / k", "scroll · Esc closes"),
        ],
    ),
    (
        "Repeating events",
        &[
            ("e / d", "asks: this event, (this and following,) all"),
            ("a / m / x", "answer this occurrence or all of them"),
        ],
    ),
    (
        "Event form",
        &[
            ("Tab / Shift-Tab", "next / previous field"),
            ("Space or a", "toggle all-day (on the switch)"),
            ("m", "add a Google Meet link (on a switch)"),
            ("← / →", "choose calendar, repeat, reminder, colour"),
            ("[ / ]", "move the time 15 min (all-day: 1 day)"),
            ("Start", "14:30 · 2pm · tomorrow 9am · fri · 5 feb"),
            ("End", "15:00 · +1h · +30m (all-day: +3d)"),
            ("Guests", "type a name: ↑/↓ choose, Tab adds"),
            ("Enter  Ctrl-S", "save · Esc cancels"),
            ("Ctrl-U", "clear the field"),
        ],
    ),
];

fn draw_help(frame: &mut Frame, scroll: u16, area: Rect) {
    let mut lines: Vec<Line> = Vec::new();
    for (i, (section, keys)) in HELP.iter().enumerate() {
        if i > 0 {
            lines.push(Line::raw(""));
        }
        lines.push(Line::styled(section.to_string(), bold().fg(ACCENT)));
        for (k, d) in keys.iter() {
            lines.push(Line::from(vec![
                Span::styled(format!("  {k:<17}"), bold().fg(FG)),
                Span::styled(d.to_string(), Style::new().fg(DIM)),
            ]));
        }
    }
    let height = (lines.len() as u16 + 4).min(area.height.saturating_sub(2));
    let rect = centered(area, area.width.saturating_sub(4).min(80), height);
    frame.render_widget(Clear, rect);
    let block = modal_block(ACCENT).title(Line::styled(" Keys ", bold().fg(ACCENT)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let max = (lines.len() as u16).saturating_sub(inner.height);
    frame.render_widget(Paragraph::new(lines).scroll((scroll.min(max), 0)), inner);
}

/// How far the move dialog moves it: "1 day and 30 min later".
pub fn move_offset_text(by: i64) -> String {
    if by == 0 {
        return "same time".into();
    }
    let (days, mins) = (by.abs() / (24 * 60), by.abs() % (24 * 60));
    let mut parts = Vec::new();
    if days > 0 {
        parts.push(format!("{days} day{}", if days == 1 { "" } else { "s" }));
    }
    if mins > 0 {
        parts.push(match (mins / 60, mins % 60) {
            (0, m) => format!("{m} min"),
            (h, 0) => format!("{h} h"),
            (h, m) => format!("{h} h {m} min"),
        });
    }
    let way = if by > 0 { "later" } else { "earlier" };
    format!("{} {way}", parts.join(" and "))
}

fn draw_move(frame: &mut Frame, st: &MoveState, app: &App, area: Rect) {
    let rect = centered(area, area.width.saturating_sub(4).min(72), 13);
    frame.render_widget(Clear, rect);
    let block = modal_block(PRIMARY).title(Line::styled(" Move ", bold().fg(ACCENT)));
    let inner = block.inner(rect).inner(ratatui::layout::Margin::new(1, 0));
    frame.render_widget(block, rect);
    let width = inner.width as usize;
    let label = |s: &str| Span::styled(format!("{s:<6}"), Style::new().fg(DIM));
    let day = |d: NaiveDate| d.format("%a %d %b").to_string();
    let row = &st.row;
    let mut lines = vec![
        Line::raw(""),
        Line::styled(ellipsize(&row.summary, width), bold()),
        Line::from(vec![
            label("From"),
            Span::raw(format!("{}   {}", day(row.day), row.time_display)),
        ]),
    ];
    let mut notes: Vec<Line> = Vec::new();
    if row.is_all_day() {
        let (first, last) = App::moved_days(st);
        let to = if first == last {
            day(first)
        } else {
            format!("{} – {}", day(first), day(last))
        };
        lines.push(Line::from(vec![
            label("To"),
            Span::styled(format!("{to}   all day"), bold().fg(ACCENT)),
        ]));
    } else if let Some((s, e)) = App::moved_times(st) {
        lines.push(Line::from(vec![
            label("To"),
            Span::styled(
                format!(
                    "{}   {} – {}",
                    day(s.date()),
                    s.format("%H:%M"),
                    e.format("%H:%M")
                ),
                bold().fg(ACCENT),
            ),
        ]));
        if st.by != 0 {
            let clashes = app.clashes(s, e, Some(&row.id));
            match clashes.first() {
                Some(c) => {
                    let more = match clashes.len() {
                        1 => String::new(),
                        n => format!(" and {} more", n - 1),
                    };
                    notes.push(Line::styled(
                        ellipsize(
                            &format!("⚠ Clashes with {} ({}){more}", c.summary, c.time_display),
                            width,
                        ),
                        Style::new().fg(WARNING),
                    ));
                }
                None => notes.push(Line::styled("✓ You're free then", Style::new().fg(SUCCESS))),
            }
            let (from, to) = app.work_hours;
            let day_end =
                s.date().and_hms_opt(0, 0, 0).expect("midnight") + Duration::hours(to as i64);
            if s.hour() < from || e > day_end {
                notes.push(Line::styled(
                    format!("⚠ Outside your working hours ({from:02}:00–{to:02}:00)"),
                    Style::new().fg(WARNING),
                ));
            }
        }
    }
    lines.push(Line::styled(
        format!("      {}", move_offset_text(st.by)),
        Style::new().fg(DIM),
    ));
    lines.push(Line::raw(""));
    lines.extend(notes);
    if row.event.is_recurring() {
        lines.push(Line::styled(
            "Only this occurrence moves.",
            Style::new().fg(DIM),
        ));
    }
    if !row.event.guest_emails().is_empty() {
        lines.push(Line::styled(
            "Guests get an email about the new time.",
            Style::new().fg(DIM),
        ));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn draw_decline_note(frame: &mut Frame, st: &NoteState, area: Rect) {
    let rect = centered(area, area.width.saturating_sub(4).min(72), 9);
    frame.render_widget(Clear, rect);
    let block = modal_block(ERROR).title(Line::styled(" Decline ", bold().fg(ERROR)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let rows = Layout::vertical([Constraint::Length(1); 5]).split(inner);
    frame.render_widget(
        Paragraph::new(ellipsize(&st.row.summary, inner.width as usize)).style(bold()),
        rows[0],
    );
    let who = st.row.event.organizer_name().unwrap_or("the organizer");
    frame.render_widget(
        Paragraph::new(ellipsize(
            &format!("A note for {who} (optional):"),
            inner.width as usize,
        ))
        .style(Style::new().fg(DIM)),
        rows[2],
    );
    if let Some(pos) = draw_input(frame, &st.input, "Out sick today, sorry", true, rows[3]) {
        frame.set_cursor_position(pos);
    }
    frame.render_widget(
        Paragraph::new("Enter declines · Esc keeps your answer").style(Style::new().fg(FAINT)),
        rows[4],
    );
}

fn draw_quick_add(frame: &mut Frame, input: &TextInput, area: Rect) {
    let rect = centered(area, area.width.saturating_sub(4).min(72), 8);
    frame.render_widget(Clear, rect);
    let block = modal_block(PRIMARY).title(Line::styled(" Quick add ", bold().fg(ACCENT)));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let rows = Layout::vertical([Constraint::Length(1); 4]).split(inner);
    frame.render_widget(
        Paragraph::new("Describe it — Google works out the date and time:")
            .style(Style::new().fg(DIM)),
        rows[0],
    );
    if let Some(pos) = draw_input(frame, input, "Lunch with Sam tomorrow 1pm", true, rows[1]) {
        frame.set_cursor_position(pos);
    }
    frame.render_widget(
        Paragraph::new("e.g. \"Dentist Fri 4:30pm-5pm\" · \"Sprint review 12 Jan 10am\"")
            .style(Style::new().fg(FAINT)),
        rows[3],
    );
}
