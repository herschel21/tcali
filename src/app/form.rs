//! The new / edit event form: its state, validation and keys.

use super::*;
use crate::model::{Kind, Reminder};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormField {
    Title,
    AllDay,
    Meet,
    Calendar,
    Repeat,
    Kind,
    Start,
    End,
    Guests,
    Notify,
    Location,
    Description,
    Reminder,
    Color,
    Cancel,
    Save,
}

impl FormField {
    const ORDER: [FormField; 16] = [
        FormField::Title,
        FormField::Start,
        FormField::End,
        FormField::AllDay,
        FormField::Meet,
        FormField::Calendar,
        FormField::Repeat,
        FormField::Kind,
        FormField::Guests,
        FormField::Notify,
        FormField::Location,
        FormField::Description,
        FormField::Reminder,
        FormField::Color,
        FormField::Cancel,
        FormField::Save,
    ];

    fn step(self, delta: isize) -> FormField {
        let i = Self::ORDER.iter().position(|f| *f == self).unwrap_or(0) as isize;
        let n = Self::ORDER.len() as isize;
        Self::ORDER[(i + delta).rem_euclid(n) as usize]
    }
}

/// A calendar the form can save into: `(id, name)`.
pub type CalendarChoice = (String, String);

#[derive(Debug, Clone, PartialEq)]
pub struct FormState {
    pub title: TextInput,
    pub start: TextInput,
    pub end: TextInput,
    pub description: TextInput,
    pub all_day: bool,
    /// Add a Google Meet link on save.
    pub meet: bool,
    /// The event already has a call (its provider): the Meet switch is
    /// replaced by "kept" and skipped.
    pub has_call: Option<String>,
    /// Calendars to choose from (one, fixed, when editing).
    pub calendars: Vec<CalendarChoice>,
    pub calendar: usize,
    pub focus: FormField,
    pub error: String,
    /// `Some(id)` when editing an existing event.
    pub editing: Option<String>,
    /// For `today` / `tomorrow`.
    pub today: NaiveDate,
    /// Day a bare time refers to (the event's or the open day).
    pub anchor: NaiveDate,
    /// Times kept when only a day is typed.
    keep_start: NaiveTime,
    keep_end: NaiveTime,
    /// Last start that parsed: when the start changes, the end moves with
    /// it so the length stays the same.
    last_start: Option<NaiveDateTime>,
    /// Guest emails, as typed (comma or space separated).
    pub guests: PeopleInput,
    /// The guest list as loaded (to tell whether it changed).
    pub orig_guests: Vec<String>,
    /// The optional ones among them, as loaded (lowercase).
    pub orig_optional: Vec<String>,
    /// Email the guests on save.
    pub notify: bool,
    /// The user set `notify` themselves: stop following the guest list.
    notify_touched: bool,
    pub repeat: Repeat,
    /// Repeat can't be changed here: why (e.g. "this occurrence only").
    pub repeat_note: Option<&'static str>,
    /// Editing every occurrence: the series id, and the occurrence's day
    /// (the series keeps its days; only the time can change).
    pub series: Option<(String, NaiveDate)>,
    pub location: TextInput,
    /// As loaded (sent only when changed).
    pub orig_location: String,
    /// `None`: the event has reminders the form can't show; kept.
    pub reminder: Option<Reminder>,
    /// As loaded (a new event: the calendar's default).
    pub orig_reminder: Option<Reminder>,
    /// Event colour (`colorId`); `None`: the calendar's colour.
    pub color: Option<String>,
    pub orig_color: Option<String>,
    /// The room to book (its address), picked in Location.
    pub room: Option<String>,
    /// The first room on the event as loaded.
    pub orig_room: Option<String>,
    /// More rooms on the loaded event (kept unless the room is changed).
    pub extra_rooms: usize,
    /// Highlighted room suggestion; Esc hides the list until you type.
    pub room_pick: usize,
    pub room_hidden: bool,
    /// The event's time as loaded: its own booking doesn't make its room
    /// look busy.
    pub orig_span: Option<(NaiveDateTime, NaiveDateTime)>,
    /// Event, out of office, focus time or a working location.
    pub kind: Kind,
    /// The main calendar's id: special kinds go only there.
    pub primary: String,
    /// The second time zone: a time typed with its label is read there.
    pub zone: Option<crate::zones::SecondZone>,
}

/// The colours to choose from: the calendar's, then Google's 11.
fn color_choices() -> Vec<Option<String>> {
    std::iter::once(None)
        .chain((1..=11).map(|i| Some(i.to_string())))
        .collect()
}

/// Minutes `[` / `]` move a time by (all-day: one day).
pub const NUDGE_MINS: i64 = 15;

impl FormState {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        title: &str,
        start: &str,
        end: &str,
        desc: &str,
        all_day: bool,
        editing: Option<String>,
        today: NaiveDate,
        calendars: Vec<CalendarChoice>,
    ) -> Self {
        let mut f = FormState {
            title: TextInput::new(title),
            start: TextInput::new(start),
            end: TextInput::new(end),
            description: TextInput::new(desc),
            all_day,
            meet: false,
            has_call: None,
            calendars,
            calendar: 0,
            focus: FormField::Title,
            error: String::new(),
            editing,
            today,
            anchor: today,
            keep_start: NaiveTime::from_hms_opt(9, 0, 0).expect("time"),
            keep_end: NaiveTime::from_hms_opt(10, 0, 0).expect("time"),
            last_start: None,
            guests: PeopleInput::default(),
            orig_guests: Vec::new(),
            orig_optional: Vec::new(),
            notify: true,
            notify_touched: false,
            repeat: Repeat::Never,
            repeat_note: None,
            series: None,
            location: TextInput::default(),
            orig_location: String::new(),
            reminder: Some(Reminder::Default),
            orig_reminder: Some(Reminder::Default),
            color: None,
            orig_color: None,
            room: None,
            orig_room: None,
            extra_rooms: 0,
            room_pick: 0,
            room_hidden: false,
            orig_span: None,
            kind: Kind::Event,
            primary: "primary".into(),
            zone: None,
        };
        // Read the initial values against themselves.
        let canon = |t: &str| model::parse_event_time(t, all_day);
        if let Some(s) = canon(start) {
            f.anchor = s.date();
            if !all_day {
                f.keep_start = s.time();
            }
        }
        if let Some(e) = canon(end).filter(|_| !all_day) {
            f.keep_end = e.time();
        }
        f.last_start = f.parsed_start();
        f
    }

    pub fn input(&self, field: FormField) -> Option<&TextInput> {
        match field {
            FormField::Title => Some(&self.title),
            FormField::Start => Some(&self.start),
            FormField::End => Some(&self.end),
            FormField::Guests => Some(&self.guests.text),
            FormField::Location => Some(&self.location),
            FormField::Description => Some(&self.description),
            _ => None,
        }
    }

    fn focused_input_mut(&mut self) -> Option<&mut TextInput> {
        match self.focus {
            FormField::Title => Some(&mut self.title),
            FormField::Start => Some(&mut self.start),
            FormField::End => Some(&mut self.end),
            FormField::Location => Some(&mut self.location),
            FormField::Description => Some(&mut self.description),
            _ => None,
        }
    }

    /// Fill in the rooms of a loaded event (the first is shown).
    pub fn set_rooms(&mut self, rooms: &[String]) {
        self.room = rooms.first().cloned();
        self.orig_room = self.room.clone();
        self.extra_rooms = rooms.len().saturating_sub(1);
    }

    /// The room was changed (or removed) in the form.
    pub fn room_changed(&self) -> bool {
        let low = |r: &Option<String>| r.as_ref().map(|e| e.to_ascii_lowercase());
        low(&self.room) != low(&self.orig_room)
    }

    /// Fill in an existing event's guests (an edit emails nobody unless
    /// the guest list changes, or the user asks).
    pub fn set_guests(&mut self, emails: Vec<String>, optional: &[String]) {
        self.guests = PeopleInput::from_emails(&emails);
        for o in optional {
            self.guests.set_optional(o, true);
        }
        self.orig_optional = self.guests.optional.clone();
        self.orig_guests = emails;
        self.notify = false;
    }

    /// The guest list differs from the loaded one (ignoring case and order).
    pub fn guests_changed(&self) -> bool {
        let norm = |v: &[String]| {
            let mut v: Vec<String> = v.iter().map(|e| e.to_ascii_lowercase()).collect();
            v.sort();
            v
        };
        norm(&self.guests.emails()) != norm(&self.orig_guests)
            || norm(&self.guests.optional_emails()) != norm(&self.orig_optional)
    }

    /// The "Email guests" switch applies (there are or were guests).
    pub fn notify_shown(&self) -> bool {
        !self.guests.emails().is_empty() || !self.orig_guests.is_empty()
    }

    /// After the guest list changed: new events email guests; an edit
    /// emails them once the list changes — unless the user decided.
    fn guests_edited(&mut self) {
        if !self.notify_touched {
            self.notify = self.editing.is_none() || self.guests_changed();
        }
    }

    fn toggle_notify(&mut self) {
        if self.notify_shown() {
            self.notify = !self.notify;
            self.notify_touched = true;
        }
    }

    /// Can the repeat rule be chosen (new event, or a one-off event)?
    pub fn repeat_choosable(&self) -> bool {
        self.repeat_note.is_none()
    }

    /// `Weekly on Tuesday`, … for the current start.
    pub fn repeat_label(&self) -> String {
        if let Some(note) = self.repeat_note {
            return note.to_string();
        }
        let day = self.parsed_start().map_or(self.anchor, |s| s.date());
        self.repeat.label(day)
    }

    fn cycle_repeat(&mut self, delta: isize) {
        if self.repeat_choosable() {
            self.repeat = self.repeat.step(delta);
        }
    }

    /// `10 min before`, … (or that Google's own reminders are kept).
    pub fn reminder_label(&self) -> String {
        match self.reminder {
            Some(r) => r.label(),
            None => "As set in Google".into(),
        }
    }

    fn cycle_reminder(&mut self, delta: isize) {
        let mut choices = Reminder::CHOICES.to_vec();
        // A time the event already had stays a choice.
        if let Some(r @ Reminder::Before(m)) = self.orig_reminder
            && !choices.contains(&r)
        {
            let at = choices
                .iter()
                .position(|c| matches!(c, Reminder::Before(n) if *n > m) || *c == Reminder::Off)
                .unwrap_or(choices.len());
            choices.insert(at, r);
        }
        let i = match self
            .reminder
            .and_then(|r| choices.iter().position(|c| *c == r))
        {
            Some(i) => (i as isize + delta).rem_euclid(choices.len() as isize) as usize,
            None => 0,
        };
        self.reminder = Some(choices[i]);
    }

    /// The colour's name and swatch (`None`: the calendar's colour).
    pub fn color_name(&self) -> &'static str {
        self.color
            .as_deref()
            .and_then(model::event_color_name)
            .unwrap_or("Calendar's")
    }

    fn cycle_color(&mut self, delta: isize) {
        let choices = color_choices();
        let i = choices.iter().position(|c| *c == self.color).unwrap_or(0) as isize;
        let n = choices.len() as isize;
        self.color = choices[(i + delta).rem_euclid(n) as usize].clone();
    }

    fn ctx(&self) -> Ctx {
        Ctx {
            today: self.today,
            anchor: self.anchor,
            time: self.keep_start,
        }
    }

    /// The start as typed, understood (`None` if not).
    pub fn parsed_start(&self) -> Option<NaiveDateTime> {
        if let Some((z, text)) = self.in_zone(&self.start.value) {
            return z.here(when::parse_start(text, false, self.ctx())?);
        }
        when::parse_start(&self.start.value, self.all_day, self.ctx())
    }

    /// The second zone and `text` without its label, when `text` ends with
    /// it (and the event has times).
    fn in_zone<'a>(&'a self, text: &'a str) -> Option<(&'a crate::zones::SecondZone, &'a str)> {
        let z = self.zone.as_ref().filter(|_| !self.all_day)?;
        Some((z, z.strip(text).filter(|t| !t.is_empty())?))
    }

    /// `· 05:30 LA` after a time, with a second zone (timed events only).
    fn zone_note(&self, t: NaiveDateTime) -> String {
        match self.zone.as_ref().filter(|_| !self.all_day) {
            Some(z) => format!(" · {}", z.time(t)),
            None => String::new(),
        }
    }

    /// The end as typed, read against the current start.
    pub fn parsed_end(&self) -> Option<NaiveDateTime> {
        self.end_against(self.parsed_start()?)
    }

    fn end_against(&self, start: NaiveDateTime) -> Option<NaiveDateTime> {
        if let Some((z, text)) = self.in_zone(&self.end.value) {
            // Read against the start as it is there.
            let end = when::parse_end(text, false, z.there(start), self.keep_end, self.today)?;
            return z.here(end);
        }
        when::parse_end(
            &self.end.value,
            self.all_day,
            start,
            self.keep_end,
            self.today,
        )
    }

    /// What the start field means, e.g. `Thu 05 Feb 2026, 14:30`.
    pub fn start_preview(&self) -> Option<String> {
        self.parsed_start()
            .map(|s| format!("{}{}", when::describe(s, self.all_day), self.zone_note(s)))
    }

    /// What the end field means, with the length: `…, 15:30 · 1 h`.
    pub fn end_preview(&self) -> Option<String> {
        let s = self.parsed_start()?;
        let e = self.end_against(s)?;
        if self.all_day && e.date() < s.date() || !self.all_day && e <= s {
            return None;
        }
        Some(format!(
            "{}{} · {}",
            when::describe(e, self.all_day),
            self.zone_note(e),
            when::length_text(s, e, self.all_day)
        ))
    }

    /// After the start text changed: move a fixed end by the same amount
    /// (a `+1h` end follows by itself).
    fn follow_start(&mut self) {
        let Some(new) = self.parsed_start() else {
            return;
        };
        if let Some(old) = self.last_start
            && old != new
            && !self.end.value.trim_start().starts_with('+')
            && let Some(old_end) = self.end_against(old)
        {
            let moved = new + (old_end - old);
            self.end = TextInput::new(&when::canonical(moved, self.all_day));
            self.keep_end = moved.time();
        }
        self.keep_start = new.time();
        self.last_start = Some(new);
    }

    /// `[` / `]` on the start or end field.
    fn nudge(&mut self, steps: i64) {
        let delta = if self.all_day {
            Duration::days(steps)
        } else {
            Duration::minutes(steps * NUDGE_MINS)
        };
        match self.focus {
            FormField::Start => match self.parsed_start() {
                Some(s) => {
                    let selected = self.start.selected;
                    self.start = TextInput::new(&when::canonical(s + delta, self.all_day));
                    self.start.selected = selected;
                    self.follow_start();
                }
                None => self.error = "Start: fix the time first, then nudge it.".into(),
            },
            FormField::End => match self.parsed_end() {
                Some(e) => {
                    let selected = self.end.selected;
                    self.end = TextInput::new(&when::canonical(e + delta, self.all_day));
                    self.end.selected = selected;
                    self.keep_end = (e + delta).time();
                }
                None => self.error = "End: fix the time first, then nudge it.".into(),
            },
            _ => {}
        }
    }

    pub fn calendar_id(&self) -> String {
        self.calendars
            .get(self.calendar)
            .map(|c| c.0.clone())
            .unwrap_or_else(|| "primary".into())
    }

    pub fn calendar_name(&self) -> &str {
        self.calendars
            .get(self.calendar)
            .map_or("Calendar", |c| c.1.as_str())
    }

    /// Can the calendar be changed (new event, more than one writable)?
    /// The kind can be chosen: a new event on the main calendar (Google
    /// can't change an event's kind later).
    pub fn kind_choosable(&self) -> bool {
        self.editing.is_none() && self.series.is_none() && self.calendar_id() == self.primary
    }

    fn cycle_kind(&mut self, delta: isize) {
        if !self.kind_choosable() {
            return;
        }
        let n = Kind::CHOICES.len() as isize;
        let i = Kind::CHOICES
            .iter()
            .position(|k| *k == self.kind)
            .unwrap_or(0) as isize;
        self.kind = Kind::CHOICES[(i + delta).rem_euclid(n) as usize];
    }

    /// What the kind does, for the form.
    pub fn kind_note(&self) -> &'static str {
        match self.kind {
            Kind::Event => "",
            Kind::OutOfOffice | Kind::FocusTime => "declines clashing invites",
            Kind::Home => "shows as free",
            Kind::Office | Kind::Elsewhere => "name it in Location",
        }
    }

    /// Whether the Kind line is shown: it can be chosen, or isn't an event.
    pub fn kind_shown(&self) -> bool {
        self.kind_choosable() || self.kind.is_special()
    }

    /// What a special kind leaves off, when the form has some of it.
    pub fn kind_warning(&self) -> Option<String> {
        if !self.kind.is_special() {
            return None;
        }
        let mut off = Vec::new();
        if !self.guests.chosen.is_empty() {
            off.push("guests");
        }
        if self.meet && self.has_call.is_none() {
            off.push("Meet");
        }
        if self.room.is_some() {
            off.push("the room");
        }
        let last = off.pop()?;
        let list = if off.is_empty() {
            last.to_string()
        } else {
            format!("{} and {last}", off.join(", "))
        };
        Some(format!("{}: {list} will be left off.", self.kind.label()))
    }

    pub fn calendar_choosable(&self) -> bool {
        self.editing.is_none() && self.calendars.len() > 1
    }

    fn cycle_calendar(&mut self, delta: isize) {
        if self.calendar_choosable() {
            let n = self.calendars.len() as isize;
            self.calendar = (self.calendar as isize + delta).rem_euclid(n) as usize;
        }
    }

    pub fn validate(&self) -> Result<EventPayload, String> {
        let title = self.title.value.trim();
        if title.is_empty() {
            return Err("Title is required.".into());
        }
        let start = self.parsed_start().ok_or_else(|| {
            if self.start.value.trim().is_empty() {
                "Start is empty.".to_string()
            } else if self.all_day {
                format!(
                    "Start: can't read \"{}\" — try 2026-02-05, fri or tomorrow.",
                    self.start.value.trim()
                )
            } else {
                format!(
                    "Start: can't read \"{}\" — try 14:30, 2pm or tomorrow 9am.",
                    self.start.value.trim()
                )
            }
        })?;
        let end = self.end_against(start).ok_or_else(|| {
            if self.end.value.trim().is_empty() {
                "End is empty.".to_string()
            } else if self.all_day {
                format!(
                    "End: can't read \"{}\" — try a date or +3d.",
                    self.end.value.trim()
                )
            } else {
                format!(
                    "End: can't read \"{}\" — try 15:00 or +1h.",
                    self.end.value.trim()
                )
            }
        })?;
        if self.all_day {
            // The form's all-day end is the inclusive last day, so equal is fine.
            if end.date() < start.date() {
                return Err("End date must not be before start.".into());
            }
        } else if end <= start {
            return Err("End must be after start.".into());
        }
        if let Some((_, day)) = &self.series
            && start.date() != *day
        {
            return Err(
                "All events keep their days here — change the time, or move the series in Google Calendar."
                    .into(),
            );
        }
        let guests = self.guests.emails();
        if let Some(bad) = guests.iter().find(|g| !looks_like_email(g)) {
            return Err(format!("Guests: \"{bad}\" isn't an email address."));
        }
        let had_guests = !guests.is_empty() || !self.orig_guests.is_empty();
        let mut p = EventPayload {
            title: title.to_string(),
            start,
            end,
            description: self.description.value.trim().to_string(),
            all_day: self.all_day,
            add_meet: self.meet && self.has_call.is_none(),
            calendar: self.calendar_id(),
            notify: self.notify && had_guests,
            optional: self.guests.optional_emails(),
            guests: self.guests_changed().then_some(guests),
            repeat: self
                .repeat_choosable()
                .then(|| self.repeat.rrule().map(str::to_string))
                .flatten(),
            location: Some(self.location.value.trim().to_string())
                .filter(|l| *l != self.orig_location.trim()),
            reminder: self.reminder.filter(|r| Some(*r) != self.orig_reminder),
            color: (self.color != self.orig_color).then(|| self.color.clone()),
            room: self.room_changed().then(|| self.room.clone()),
            kind: self.kind,
            me: None,
        };
        if self.kind.is_special() {
            if !self.kind_choosable() && self.editing.is_none() {
                return Err(format!(
                    "{} goes in your main calendar: choose it under Calendar.",
                    self.kind.label()
                ));
            }
            // Google allows no guests, call, room, reminder or colour.
            p.add_meet = false;
            p.guests = None;
            p.optional.clear();
            p.room = None;
            p.reminder = None;
            p.color = None;
            p.notify = false;
            p.location = match self.kind {
                Kind::Office | Kind::Elsewhere => Some(self.location.value.trim().to_string()),
                _ => None,
            };
            // Out of office and focus time need times: whole days run
            // from midnight to midnight.
            if p.all_day && matches!(self.kind, Kind::OutOfOffice | Kind::FocusTime) {
                p.all_day = false;
                p.start = p.start.date().and_hms_opt(0, 0, 0).expect("midnight");
                p.end = (p.end.date() + Duration::days(1))
                    .and_hms_opt(0, 0, 0)
                    .expect("midnight");
            }
        }
        Ok(p)
    }

    /// Move focus, skipping switches that do not apply. Tabbing into a
    /// time selects it, so typing `3pm` replaces it.
    fn step_focus(&mut self, delta: isize) {
        for input in [&mut self.start, &mut self.end] {
            input.selected = false;
        }
        loop {
            self.focus = self.focus.step(delta);
            let special = self.kind.is_special();
            let skip = match self.focus {
                FormField::Kind => !self.kind_choosable(),
                FormField::Meet | FormField::Guests | FormField::Notify if special => true,
                FormField::Reminder | FormField::Color if special => true,
                FormField::Location
                    if special && !matches!(self.kind, Kind::Office | Kind::Elsewhere) =>
                {
                    true
                }
                FormField::Meet => self.has_call.is_some(),
                FormField::Calendar => !self.calendar_choosable(),
                FormField::Repeat => !self.repeat_choosable(),
                FormField::Notify => !self.notify_shown(),
                _ => false,
            };
            if !skip {
                break;
            }
        }
        match self.focus {
            FormField::Start => self.start.select_all(),
            FormField::End => self.end.select_all(),
            _ => {}
        }
    }

    fn toggle_meet(&mut self) {
        if self.has_call.is_none() {
            self.meet = !self.meet;
        }
    }
}

impl App {
    /// An empty new-event form (Meet on if the settings say so).
    pub(super) fn blank_form(&self, start: &str, end: &str) -> FormState {
        let mut f = FormState::new(
            "",
            start,
            end,
            "",
            false,
            None,
            self.today,
            self.writable_choices(),
        );
        f.meet = self.meet_by_default;
        f.primary = self.primary_id();
        f.zone = self.zone.clone();
        f
    }

    /// A new event on the open day: today from the next half hour, other
    /// days from the start of working hours; an hour long.
    pub fn new_event(&mut self) {
        let start = self.new_event_start();
        let f = self.blank_form(
            &when::canonical(start, false),
            &when::canonical(start + Duration::hours(1), false),
        );
        self.modal = Some(Modal::Form(f));
    }

    pub fn new_event_start(&self) -> NaiveDateTime {
        let d = self.selected_day;
        if d == self.today && self.now.date() == d {
            next_half_hour(self.now)
        } else {
            let hour = NaiveTime::from_hms_opt(self.work_hours.0.min(23), 0, 0).expect("hour");
            d.and_time(hour)
        }
    }

    pub(super) fn form_key(&mut self, key: KeyEvent) {
        enum Act {
            None,
            Cancel,
            Save,
        }
        let Some(Modal::Form(f)) = &mut self.modal else {
            return;
        };
        if f.focus == FormField::Location && self.room_key(key) {
            return;
        }
        let Some(Modal::Form(f)) = &mut self.modal else {
            return;
        };
        if f.focus == FormField::Guests {
            match pick::pick_key(&self.people, &mut f.guests, key) {
                pick::PickKey::Used => return,
                pick::PickKey::Changed => return f.guests_edited(),
                pick::PickKey::SaveGroup(name, emails) => return self.save_group(name, emails),
                pick::PickKey::NotMine => {}
            }
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let act = match key.code {
            KeyCode::Esc => Act::Cancel,
            KeyCode::Char('s') if ctrl => Act::Save,
            KeyCode::Tab | KeyCode::Down => {
                f.step_focus(1);
                Act::None
            }
            KeyCode::BackTab | KeyCode::Up => {
                f.step_focus(-1);
                Act::None
            }
            KeyCode::Char('[') | KeyCode::Char(']')
                if matches!(f.focus, FormField::Start | FormField::End) =>
            {
                f.error.clear();
                f.nudge(if key.code == KeyCode::Char('[') {
                    -1
                } else {
                    1
                });
                Act::None
            }
            KeyCode::Enter => match f.focus {
                FormField::Cancel => Act::Cancel,
                FormField::AllDay => {
                    f.all_day = !f.all_day;
                    Act::None
                }
                FormField::Calendar => {
                    f.cycle_calendar(1);
                    Act::None
                }
                FormField::Repeat => {
                    f.cycle_repeat(1);
                    Act::None
                }
                FormField::Reminder => {
                    f.cycle_reminder(1);
                    Act::None
                }
                FormField::Kind => {
                    f.cycle_kind(1);
                    Act::None
                }
                FormField::Color => {
                    f.cycle_color(1);
                    Act::None
                }
                FormField::Notify => {
                    f.toggle_notify();
                    Act::None
                }
                FormField::Meet => {
                    f.toggle_meet();
                    Act::None
                }
                _ => Act::Save,
            },
            _ => {
                let focus = f.focus;
                if let Some(input) = f.focused_input_mut() {
                    input.handle(key);
                    if focus == FormField::Start {
                        f.follow_start();
                    }
                    Act::None
                } else if matches!(
                    f.focus,
                    FormField::Calendar
                        | FormField::Repeat
                        | FormField::Kind
                        | FormField::Reminder
                        | FormField::Color
                ) && matches!(
                    key.code,
                    KeyCode::Left
                        | KeyCode::Right
                        | KeyCode::Char('h')
                        | KeyCode::Char('l')
                        | KeyCode::Char(' ')
                ) {
                    let delta = if matches!(key.code, KeyCode::Left | KeyCode::Char('h')) {
                        -1
                    } else {
                        1
                    };
                    match f.focus {
                        FormField::Repeat => f.cycle_repeat(delta),
                        FormField::Reminder => f.cycle_reminder(delta),
                        FormField::Kind => f.cycle_kind(delta),
                        FormField::Color => f.cycle_color(delta),
                        _ => f.cycle_calendar(delta),
                    }
                    Act::None
                } else {
                    match key.code {
                        // `a` toggles all-day only off the text fields, so
                        // typing an 'a' into a field is never hijacked.
                        KeyCode::Char('a') => {
                            f.all_day = !f.all_day;
                            Act::None
                        }
                        KeyCode::Char('m') => {
                            f.toggle_meet();
                            Act::None
                        }
                        KeyCode::Char(' ') => match f.focus {
                            FormField::Cancel => Act::Cancel,
                            FormField::Save => Act::Save,
                            FormField::Meet => {
                                f.toggle_meet();
                                Act::None
                            }
                            FormField::Notify => {
                                f.toggle_notify();
                                Act::None
                            }
                            _ => {
                                f.all_day = !f.all_day;
                                Act::None
                            }
                        },
                        KeyCode::Left
                        | KeyCode::Right
                        | KeyCode::Char('h')
                        | KeyCode::Char('l')
                            if matches!(f.focus, FormField::Cancel | FormField::Save) =>
                        {
                            f.focus = if f.focus == FormField::Cancel {
                                FormField::Save
                            } else {
                                FormField::Cancel
                            };
                            Act::None
                        }
                        _ => Act::None,
                    }
                }
            }
        };
        match act {
            Act::Cancel => self.modal = None,
            Act::Save => self.save_form(),
            Act::None => {}
        }
    }

    pub(super) fn save_form(&mut self) {
        let (me, primary) = (self.my_email(), self.primary_id());
        let Some(Modal::Form(f)) = &mut self.modal else {
            return;
        };
        match f.validate() {
            Err(msg) => f.error = msg,
            Ok(mut payload) => {
                // On your main calendar you are the organizer (elsewhere,
                // that calendar is).
                if payload.calendar == primary {
                    payload.me = me;
                }
                let id = f.editing.clone();
                let series = f.series.clone();
                self.modal = None;
                match (id, series) {
                    (_, Some((series_id, _))) => self.submit(
                        Job::SaveSeries {
                            cal: payload.calendar.clone(),
                            series_id,
                            payload,
                        },
                        "Updating all events…",
                    ),
                    (id, None) => {
                        let msg = if id.is_some() {
                            "Updating event…"
                        } else {
                            "Creating event…"
                        };
                        self.submit(Job::Save { id, payload }, msg);
                    }
                }
            }
        }
    }
}

/// `t` rounded up to the next :00 or :30.
pub fn next_half_hour(t: NaiveDateTime) -> NaiveDateTime {
    let t = t
        .with_second(0)
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(t);
    match t.minute() % 30 {
        0 => t,
        past => t + Duration::minutes((30 - past) as i64),
    }
}
