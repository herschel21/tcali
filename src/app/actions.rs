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
        let ev = &row.event;
        let msg = if row.calendar != self.primary_id() {
            Some("Answer invitations from your own calendar's copy of the event.".to_string())
        } else if ev.my_response().is_none() {
            Some("Not an invitation — there is nothing to answer.".into())
        } else if ev.organized_by_me() {
            Some("You organize this event — there is nothing to answer.".into())
        } else if ev.my_response() == Some(status) && !ev.is_recurring() {
            Some(format!("Already {}.", response_word(status).to_lowercase()))
        } else {
            None
        };
        if let Some(msg) = msg {
            return self.set_status(msg, false);
        }
        if ev.is_recurring() {
            return self.ask_scope(ScopeAction::Respond(status.into()), row.clone());
        }
        self.submit(
            Job::Respond {
                cal: row.calendar.clone(),
                id: row.id.clone(),
                status: status.into(),
            },
            "Sending your answer…",
        );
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
            KeyCode::Char('x') => self.respond(&row, "declined"),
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
