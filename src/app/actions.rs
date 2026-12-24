//! Actions on events: edit, delete, answer, join, quick add, reminders, details.

use super::*;

impl App {
    /// The selected row, if its calendar can be changed; else says why.
    pub(super) fn writable_selection(&mut self) -> Option<Row> {
        let Some(r) = self.selected_row().cloned() else {
            self.set_status(NO_EVENT_SELECTED, false);
            return None;
        };
        match self.calendar(&r.calendar) {
            Some(c) if !c.writable() => {
                let msg = format!("{} is read-only — you can't change its events.", c.name());
                self.set_status(msg, false);
                None
            }
            _ => Some(r),
        }
    }

    pub fn edit_event(&mut self) {
        let Some(r) = self.writable_selection() else {
            return;
        };
        if r.event.is_recurring() {
            return self.ask_scope(ScopeAction::Edit, r);
        }
        self.submit(
            Job::LoadForEdit {
                cal: r.calendar,
                id: r.id,
                series: None,
            },
            "Loading event…",
        );
    }

    /// `D`: a new event filled in from the selected one (or the one in
    /// details): title, times, place, notes, guests, reminder and colour,
    /// with a new Meet link if it had one. Change the day or time, save.
    pub fn duplicate_event(&mut self) {
        let row = match &self.modal {
            Some(Modal::Details(d)) => Some(d.row.clone()),
            _ => self.selected_row().cloned(),
        };
        let Some(r) = row else {
            return self.set_status("Select an event to copy first.", false);
        };
        let ev = &r.event;
        let (start, end, all_day) = model::form_fields_for(ev);
        let mut f = FormState::new(
            ev.summary.as_deref().unwrap_or(""),
            &start,
            &end,
            ev.description.as_deref().unwrap_or(""),
            all_day,
            None,
            self.today,
            self.writable_choices(),
        );
        if let Some(i) = f.calendars.iter().position(|c| c.0 == r.calendar) {
            f.calendar = i;
        }
        f.location = TextInput::new(
            ev.location
                .clone()
                .or_else(|| ev.working_place())
                .as_deref()
                .unwrap_or(""),
        );
        f.kind = ev.kind();
        f.primary = self.primary_id();
        f.zone = self.zone.clone();
        f.reminder = ev.reminder().or(Some(model::Reminder::Default));
        f.color = ev.color_id.clone();
        // A copy gets its own call: never the original's link.
        f.meet = links::meeting_link(ev).is_some_and(|m| m.label == "Meet");
        f.guests = PeopleInput::from_emails(&ev.guest_emails());
        for o in ev.optional_emails() {
            f.guests.set_optional(&o, true);
        }
        // The same room, booked for the new time.
        f.room = crate::rooms::rooms_of(ev)
            .into_iter()
            .next()
            .map(|(e, _)| e);
        f.focus = FormField::Start;
        f.start.select_all();
        self.modal = Some(Modal::Form(f));
        self.ask_room_busy();
        self.set_status(
            format!(
                "Copy of \"{}\": change the day or time, then save.",
                r.summary
            ),
            false,
        );
    }

    pub fn delete_event(&mut self) {
        let Some(r) = self.writable_selection() else {
            return;
        };
        if r.event.is_recurring() {
            return self.ask_scope(ScopeAction::Delete, r);
        }
        let state = ConfirmState {
            cal: r.calendar.clone(),
            id: r.id.clone(),
            summary: r.summary.clone(),
            when: format!(
                "{}   {}",
                day_header_text(r.day, self.today),
                r.time_display
            ),
            delete_focused: false,
        };
        self.modal = Some(Modal::ConfirmDelete(state));
    }

    /// RSVP from the details panel: `accepted`, `tentative`, `declined`.
    pub(super) fn respond(&mut self, row: &Row, status: &str) {
        if let Some(msg) = self.cannot_answer(row, status) {
            return self.set_status(msg, false);
        }
        self.send_answer(row, status, None);
    }

    /// `x` in details: ask for a note for the organizer, then decline.
    pub(super) fn decline_with_note(&mut self, row: &Row) {
        if let Some(msg) = self.cannot_answer(row, "declined") {
            return self.set_status(msg, false);
        }
        self.modal = Some(Modal::DeclineNote(NoteState {
            row: row.clone(),
            input: TextInput::new(""),
        }));
    }

    pub(super) fn decline_note_key(&mut self, key: KeyEvent) {
        let Some(Modal::DeclineNote(st)) = &mut self.modal else {
            return;
        };
        match key.code {
            KeyCode::Esc => {
                let row = st.row.clone();
                self.modal = Some(Modal::Details(DetailsState { row, scroll: 0 }));
                self.set_status("Not declined.", false);
            }
            KeyCode::Enter => {
                let row = st.row.clone();
                let note = Some(st.input.value.trim().to_string()).filter(|n| !n.is_empty());
                self.modal = Some(Modal::Details(DetailsState {
                    row: row.clone(),
                    scroll: 0,
                }));
                self.send_answer(&row, "declined", note);
            }
            _ => {
                if st.input.value.chars().count() < crate::calendar::MAX_NOTE_CHARS
                    || !matches!(key.code, KeyCode::Char(_))
                {
                    st.input.handle(key);
                }
            }
        }
    }

    /// Why this invitation can't be answered that way, if it can't.
    fn cannot_answer(&self, row: &Row, status: &str) -> Option<String> {
        let ev = &row.event;
        if row.calendar != self.primary_id() {
            Some("Answer invitations from your own calendar's copy of the event.".to_string())
        } else if ev.my_response().is_none() {
            Some("Not an invitation — there is nothing to answer.".into())
        } else if ev.organized_by_me() {
            Some("You organize this event — there is nothing to answer.".into())
        } else if ev.my_response() == Some(status) && !ev.is_recurring() && status != "declined" {
            // Declining again is how you change your note.
            Some(format!("Already {}.", response_word(status).to_lowercase()))
        } else {
            None
        }
    }

    fn send_answer(&mut self, row: &Row, status: &str, note: Option<String>) {
        if row.event.is_recurring() {
            return self.ask_scope(ScopeAction::Respond(status.into(), note), row.clone());
        }
        self.submit(
            Job::Respond {
                cal: row.calendar.clone(),
                id: row.id.clone(),
                status: status.into(),
                note,
            },
            "Sending your answer…",
        );
    }

    /// `m`: move the selected event (or the one in details) with the
    /// arrow keys. Only its organizer can move a meeting.
    pub fn move_event(&mut self) {
        let row = match &self.modal {
            Some(Modal::Details(d)) => Some(d.row.clone()),
            _ => self.writable_selection(),
        };
        let Some(row) = row else {
            return;
        };
        if let Some(c) = self.calendar(&row.calendar)
            && !c.writable()
        {
            let msg = format!("{} is read-only — you can't change its events.", c.name());
            return self.set_status(msg, false);
        }
        if row.event.invited_by_someone_else() {
            let who = row.event.organizer_name().unwrap_or("the organizer");
            let msg = format!(
                "Only {who} can move this meeting. To say you can't come, decline it with a note (x in details)."
            );
            return self.set_status(msg, false);
        }
        if !row.is_all_day() && row.start.is_none() {
            return self.set_status("This event has no time to move.", false);
        }
        self.modal = Some(Modal::Move(MoveState { row, by: 0 }));
    }

    /// Where the move dialog would put the event: new local start and end
    /// (timed), or new first and last day (all-day, in `day_span`).
    pub fn moved_times(st: &MoveState) -> Option<(NaiveDateTime, NaiveDateTime)> {
        let by = Duration::minutes(st.by);
        let (s, e) = (st.row.start?.naive_local(), st.row.end?.naive_local());
        Some((s + by, e + by))
    }

    /// The days an all-day event would cover after the move.
    pub fn moved_days(st: &MoveState) -> (NaiveDate, NaiveDate) {
        let by = Duration::days(st.by / (24 * 60));
        (st.row.day + by, st.row.last_day + by)
    }

    pub(super) fn move_key(&mut self, key: KeyEvent) {
        let Some(Modal::Move(st)) = &mut self.modal else {
            return;
        };
        let day = 24 * 60;
        let step = if st.row.is_all_day() { day } else { 15 };
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => st.by += step,
            KeyCode::Char('k') | KeyCode::Up => st.by -= step,
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Char(']') => st.by += day,
            KeyCode::Char('h') | KeyCode::Left | KeyCode::Char('[') => st.by -= day,
            KeyCode::Char('0') => st.by = 0,
            KeyCode::Esc | KeyCode::Char('q') => {
                self.modal = None;
                self.set_status("Not moved.", false);
            }
            KeyCode::Enter => {
                let st = st.clone();
                self.modal = None;
                self.save_move(&st);
            }
            _ => {}
        }
    }

    fn save_move(&mut self, st: &MoveState) {
        if st.by == 0 {
            return self.set_status("Not moved: it is still at the same time.", false);
        }
        let ev = &st.row.event;
        let (start, end) = if st.row.is_all_day() {
            let (first, last) = Self::moved_days(st);
            let date = |d: NaiveDate| EventTime {
                date: Some(d.format("%Y-%m-%d").to_string()),
                ..Default::default()
            };
            // Google's all-day end is the day after the last.
            (date(first), date(last + Duration::days(1)))
        } else {
            let Some((s, e)) = Self::moved_times(st) else {
                return;
            };
            let at = |t: NaiveDateTime, tz: &Option<String>| -> Option<EventTime> {
                Some(EventTime {
                    date_time: Some(Local.from_local_datetime(&t).earliest()?.to_rfc3339()),
                    time_zone: tz.clone(),
                    ..Default::default()
                })
            };
            match (at(s, &ev.start.time_zone), at(e, &ev.end.time_zone)) {
                (Some(s), Some(e)) => (s, e),
                _ => {
                    return self.set_status("That time doesn't exist here (a clock change).", true);
                }
            }
        };
        let notify = !ev.guest_emails().is_empty();
        self.submit(
            Job::Move {
                cal: st.row.calendar.clone(),
                id: st.row.id.clone(),
                start,
                end,
                notify,
            },
            "Moving…",
        );
    }

    /// `N`: open the meeting's notes in your editor.
    pub fn open_notes(&mut self) {
        let row = match &self.modal {
            Some(Modal::Details(d)) => Some(d.row.clone()),
            _ => self.selected_row().cloned(),
        };
        let Some(r) = row else {
            return self.set_status(NO_EVENT_SELECTED, false);
        };
        let ev = &r.event;
        let key = crate::notes::key(&r.id);
        let when = format!(
            "{}, {}",
            r.day.format("%a %d %b %Y"),
            if r.is_all_day() {
                "all day".to_string()
            } else {
                r.time_display.clone()
            }
        );
        let people: Vec<String> = ev
            .attendees
            .iter()
            .filter(|a| !a.resource && !a.is_self)
            .map(|a| a.name().to_string())
            .collect();
        let call = links::meeting_link(ev).map(|m| m.url);
        let template = crate::notes::template(&r.summary, &when, &people, call.as_deref());
        let file_name = crate::notes::file_name(r.day, &r.summary, &key);
        self.effects.push(Effect::EditNotes {
            key,
            file_name,
            template,
        });
    }

    /// Does this event have notes?
    pub fn has_notes(&self, r: &Row) -> bool {
        !self.notes.is_empty() && self.notes.contains(&crate::notes::key(&r.id))
    }

    /// Open the details panel for the selected event.
    pub fn show_details(&mut self) {
        let Some(row) = self.selected_row().cloned() else {
            self.set_status(NO_EVENT_SELECTED, false);
            return;
        };
        self.modal = Some(Modal::Details(DetailsState { row, scroll: 0 }));
    }

    pub(super) fn join_call(&mut self, ev: &Event) {
        match links::meeting_link(ev) {
            Some(m) => {
                self.set_status(format!("Opening {} link: {}", m.label, m.url), false);
                self.effects.push(Effect::OpenUrl(m.url));
            }
            None => self.set_status(NO_MEETING_LINK, false),
        }
    }

    /// The call to join "now": among events with a call link that have not
    /// ended and start within [`JOIN_SOON_MINS`], the one starting closest to
    /// now (so at 10:58 the 11:00 call wins over the one ending at 11:00).
    pub fn next_call(&self) -> Option<&Row> {
        let soon = self.now + Duration::minutes(JOIN_SOON_MINS);
        self.my_rows()
            .into_iter()
            .filter(|r| !r.declined && links::meeting_link(&r.event).is_some())
            .filter(|r| match (r.start, r.end) {
                (Some(s), Some(e)) => e.naive_local() > self.now && s.naive_local() <= soon,
                _ => false,
            })
            .min_by_key(|r| {
                let s = r.start.expect("filtered").naive_local();
                (s - self.now).num_seconds().abs()
            })
    }

    /// The next call that is not joinable yet (for the "nothing now" hint).
    pub(super) fn later_call(&self) -> Option<&Row> {
        self.my_rows()
            .into_iter()
            .filter(|r| !r.declined && links::meeting_link(&r.event).is_some())
            .filter(|r| r.start.is_some_and(|s| s.naive_local() > self.now))
            .min_by_key(|r| r.start)
    }

    /// Desktop reminder for each timed event starting within `remind_mins`
    /// (once per event and start time; not for declined events).
    pub(super) fn send_reminders(&mut self) {
        // Kept within a day whatever set it (a huge lead time would
        // overflow the date arithmetic and crash the app).
        let mins = self.remind_mins.min(crate::settings::MAX_REMIND_MINUTES);
        if mins <= 0 {
            return;
        }
        let horizon = self.now + Duration::minutes(mins);
        let due: Vec<Row> = self
            .my_rows()
            .into_iter()
            .filter(|r| !r.declined && !r.is_all_day())
            .filter(|r| {
                r.start
                    .map(|s| s.naive_local())
                    .is_some_and(|s| s > self.now && s <= horizon)
            })
            .filter(|r| {
                !self
                    .reminded
                    .contains(&(r.id.clone(), r.start.expect("timed").naive_local()))
            })
            .cloned()
            .collect();
        for r in due {
            let start = r.start.expect("timed");
            self.reminded.insert((r.id.clone(), start.naive_local()));
            let mut body = format!(
                "{} ({})",
                r.time_display,
                countdown(start.naive_local() - self.now)
            );
            let call = links::meeting_link(&r.event);
            let call_url = call.as_ref().map(|m| m.url.as_str());
            if let Some(loc) = r
                .event
                .location
                .as_deref()
                .map(str::trim)
                .filter(|l| !l.is_empty() && Some(*l) != call_url)
            {
                body.push_str(&format!("\n{loc}"));
            }
            if let Some(m) = &call {
                body.push_str(&format!("\n▶ {} — press J in TCALI to join", m.label));
            }
            self.effects.push(Effect::Notify {
                title: r.summary.clone(),
                body,
            });
            let join = if call.is_some() { " — J to join" } else { "" };
            self.set_status(
                format!(
                    "Starting {}: {}{join}",
                    countdown(start.naive_local() - self.now),
                    r.summary
                ),
                false,
            );
        }
    }

    /// `a`: open the quick-add prompt.
    pub fn quick_add(&mut self) {
        self.modal = Some(Modal::QuickAdd(TextInput::default()));
    }

    pub(super) fn quick_add_key(&mut self, key: KeyEvent) {
        let Some(Modal::QuickAdd(input)) = &mut self.modal else {
            return;
        };
        match key.code {
            KeyCode::Esc => self.modal = None,
            KeyCode::Enter => {
                let text = input.value.trim().to_string();
                if text.is_empty() {
                    return;
                }
                self.modal = None;
                let cal = self.primary_id();
                self.submit(Job::QuickAdd { cal, text }, "Adding event…");
            }
            _ => {
                input.handle(key);
            }
        }
    }

    /// `J`: join the ongoing / imminent call, whatever day is open.
    pub fn join_next(&mut self) {
        if let Some(ev) = self.next_call().map(|r| r.event.clone()) {
            return self.join_call(&ev);
        }
        let msg = match self.later_call() {
            Some(r) => format!(
                "No call right now. Next call: {} {} at {} ({}).",
                r.summary,
                day_word(r.day, self.today),
                r.start.expect("has start").format("%H:%M"),
                countdown(r.start.expect("has start").naive_local() - self.now),
            ),
            None => "No call right now, and no upcoming calls loaded.".into(),
        };
        self.set_status(msg, false);
    }

    /// The status bar's idle line: what's on now / next today.
    pub fn ambient(&self) -> String {
        let mut today: Vec<&Row> = self
            .my_rows()
            .into_iter()
            .filter(|r| r.day == self.today && !r.is_all_day() && !r.declined)
            .collect();
        today.sort_by_key(|r| r.start);
        let ongoing = today
            .iter()
            .rev()
            .find(|r| r.phase(self.now) == Phase::Ongoing);
        let next = today.iter().find(|r| r.phase(self.now) == Phase::Upcoming);
        let mut parts = Vec::new();
        if let Some(o) = ongoing {
            parts.push(format!(
                "Now: {} until {}",
                o.summary,
                o.end.expect("timed").format("%H:%M")
            ));
        }
        if let Some(n) = next {
            let start = n.start.expect("timed");
            parts.push(format!(
                "Next: {} at {} ({})",
                n.summary,
                start.format("%H:%M"),
                countdown(start.naive_local() - self.now)
            ));
        }
        if parts.is_empty() {
            return if self.today_loaded() {
                "Nothing more today.".into()
            } else {
                String::new()
            };
        }
        let mut line = parts.join("  ·  ");
        if let Some(call) = self.next_call().and_then(|r| links::meeting_link(&r.event)) {
            line.push_str(&format!("  —  J joins {}", call.label));
        }
        line
    }

    /// `o`: join the selected event's call in the browser.
    pub fn join_selected(&mut self) {
        match self.selected_row().map(|r| r.event.clone()) {
            Some(ev) => self.join_call(&ev),
            None => self.set_status(NO_EVENT_SELECTED, false),
        }
    }

    pub(super) fn details_key(&mut self, key: KeyEvent) {
        let Some(Modal::Details(d)) = &mut self.modal else {
            return;
        };
        let row = d.row.clone();
        let ev = row.event.clone();
        match key.code {
            KeyCode::Char('a') => self.respond(&row, "accepted"),
            KeyCode::Char('m') => self.respond(&row, "tentative"),
            KeyCode::Char('x') => self.decline_with_note(&row),
            KeyCode::Char('M') => self.move_event(),
            KeyCode::Char('N') => self.open_notes(),
            KeyCode::Esc | KeyCode::Enter | KeyCode::Backspace | KeyCode::Char('q') => {
                self.modal = None
            }
            KeyCode::Char('j') | KeyCode::Down => d.scroll = d.scroll.saturating_add(1),
            KeyCode::Char('k') | KeyCode::Up => d.scroll = d.scroll.saturating_sub(1),
            KeyCode::Char('o') => self.join_call(&ev),
            KeyCode::Char('y') => match links::meeting_link(&ev) {
                Some(m) => {
                    self.set_status(format!("Copying {} link…", m.label), false);
                    self.effects.push(Effect::Copy(m.url));
                }
                None => self.set_status(NO_MEETING_LINK, false),
            },
            KeyCode::Char('w') => match ev.html_link.filter(|u| links::is_web_url(u)) {
                Some(url) => {
                    self.set_status("Opening the event in Google Calendar…", false);
                    self.effects.push(Effect::OpenUrl(url));
                }
                None => self.set_status("This event has no Google Calendar link.", false),
            },
            KeyCode::Char('e') => {
                self.modal = None;
                self.edit_event();
            }
            KeyCode::Char('d') => {
                self.modal = None;
                self.delete_event();
            }
            KeyCode::Char('D') => self.duplicate_event(),
            KeyCode::Char('F') => self.follow_up(),
            _ => {}
        }
    }

    pub(super) fn confirm_key(&mut self, key: KeyEvent) {
        let Some(Modal::ConfirmDelete(c)) = &mut self.modal else {
            return;
        };
        let confirm = match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => true,
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => false,
            KeyCode::Tab
            | KeyCode::BackTab
            | KeyCode::Left
            | KeyCode::Right
            | KeyCode::Char('h')
            | KeyCode::Char('l') => {
                c.delete_focused = !c.delete_focused;
                return;
            }
            KeyCode::Enter | KeyCode::Char(' ') => c.delete_focused,
            _ => return,
        };
        let (cal, id) = (c.cal.clone(), c.id.clone());
        self.modal = None;
        if confirm {
            self.submit(
                Job::Delete {
                    cal,
                    id,
                    scope: Scope::This,
                },
                "Deleting event…",
            );
        }
    }
}
