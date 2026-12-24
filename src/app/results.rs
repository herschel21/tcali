//! Applying job results to the app.

use super::*;

impl App {
    pub fn apply(&mut self, result: JobResult) {
        if !matches!(result, JobResult::Progress(_) | JobResult::PeopleLoaded(_)) {
            self.in_flight = self.in_flight.saturating_sub(1);
        }
        match result {
            JobResult::Progress(msg) => self.set_status(msg, false),
            JobResult::PeopleLoaded(result) => self.people_loaded(result),
            JobResult::RoomBusy { day, ids, result } => self.room_busy_loaded(day, ids, result),
            JobResult::Crashed(msg) => {
                // A crashed load must not leave anything stuck as "loading".
                self.loading.clear();
                self.calendars_loading = false;
                self.announce_refresh = false;
                self.api_failed("operation", &msg);
            }
            JobResult::CalendarsLoaded(result) => {
                self.calendars_loading = false;
                match result {
                    Ok(list) if !list.is_empty() => self.set_calendars(list),
                    Ok(_) => {
                        if self.calendars.is_empty() {
                            self.set_calendars(vec![fallback_primary()]);
                        }
                    }
                    Err(ApiError::Auth(m)) => {
                        self.announce_refresh = false;
                        self.load_failed = true;
                        return self.auth_failed(&m);
                    }
                    Err(ApiError::Api(m)) => {
                        self.load_failed = true;
                        // Still show the main calendar.
                        if self.calendars.is_empty() {
                            self.set_calendars(vec![fallback_primary()]);
                        }
                        self.announce_refresh = false;
                        self.set_status(
                            format!(
                                "Could not load your calendar list ({}) — showing your main calendar.",
                                Self::first_line(&m)
                            ),
                            true,
                        );
                    }
                }
                self.reload();
            }
            JobResult::RangeLoaded {
                cal,
                from,
                to,
                result,
            } => {
                let mut m = month_of(from);
                while month_start(m) < to {
                    let key = (cal.clone(), m);
                    self.loading.remove(&key);
                    if result.is_ok() {
                        self.loaded.insert(key);
                    }
                    m = shift_month(m, 1);
                }
                match result {
                    Ok(events) => self.merge(&cal, from, to, &events),
                    Err(e) => {
                        self.announce_refresh = false;
                        self.reselect_after_load = None;
                        let e = match (e, self.calendar(&cal)) {
                            (ApiError::Api(m), Some(c)) if !c.primary => {
                                ApiError::Api(format!("{}: {m}", c.name()))
                            }
                            (e, _) => e,
                        };
                        self.load_failed = true;
                        self.failed("refresh", &e);
                    }
                }
                if self.loading.is_empty() {
                    self.loads_finished();
                }
            }
            JobResult::Loaded {
                cal,
                id,
                series,
                result: Ok(ev),
            } => {
                if self.modal.is_some() {
                    self.set_status(
                        "Event loaded, but another dialog is open — press e again.",
                        false,
                    );
                    return;
                }
                let (start, end, all_day) = model::form_fields_for(&ev);
                let name = self
                    .calendar(&cal)
                    .map_or_else(|| "Calendar".to_string(), |c| c.name().to_string());
                let mut f = FormState::new(
                    ev.summary.as_deref().unwrap_or(""),
                    &start,
                    &end,
                    ev.description.as_deref().unwrap_or(""),
                    all_day,
                    Some(id),
                    self.today,
                    vec![(cal, name)],
                );
                f.has_call = links::meeting_link(&ev).map(|m| m.label);
                f.set_guests(ev.guest_emails(), &ev.optional_emails());
                f.location = TextInput::new(
                    ev.location
                        .clone()
                        .or_else(|| ev.working_place())
                        .as_deref()
                        .unwrap_or(""),
                );
                f.orig_location = f.location.value.clone();
                f.reminder = ev.reminder();
                f.orig_reminder = f.reminder;
                f.color = ev.color_id.clone();
                f.orig_color = f.color.clone();
                f.kind = ev.kind();
                f.primary = self.primary_id();
                f.zone = self.zone.clone();
                let rooms = self.event_rooms(&ev);
                f.set_rooms(&rooms);
                f.orig_span = f.parsed_start().zip(f.parsed_end());
                let status = match series {
                    Some(series_id) => {
                        let day = f.parsed_start().map_or(f.anchor, |s| s.date());
                        f.series = Some((series_id, day));
                        f.repeat_note = Some("Every occurrence (the whole series)");
                        "Editing all events — times apply to every occurrence."
                    }
                    None if ev.is_recurring() => {
                        f.repeat_note = Some("This occurrence only");
                        "Editing this event only."
                    }
                    None => "Editing event.",
                };
                self.modal = Some(Modal::Form(f));
                self.set_status(status, false);
                self.ask_room_busy();
            }
            JobResult::Loaded { result: Err(e), .. } => self.failed("load event", &e),
            JobResult::Saved { result: Err(e), .. } => self.failed("save", &e),
            JobResult::Saved {
                edit,
                series,
                payload,
                result: Ok(ev),
            } => {
                let mut msg = match (edit, payload.add_meet) {
                    _ if series => "All events updated.".to_string(),
                    (true, false) => "Event updated.".to_string(),
                    (false, false) => "Event created.".to_string(),
                    (true, true) => "Event updated — Meet link added.".to_string(),
                    (false, true) => "Event created with a Meet link.".to_string(),
                };
                if payload.notify {
                    msg.push_str(" Guests emailed.");
                }
                // Saved into a hidden calendar: show it, or the event
                // would seem to vanish.
                let hidden = self
                    .calendar(&payload.calendar)
                    .filter(|c| !self.is_shown(c))
                    .map(|c| c.name().to_string());
                match hidden {
                    Some(name) => {
                        self.cal_prefs.insert(payload.calendar.clone(), true);
                        self.effects
                            .push(Effect::SaveCalendarPrefs(self.cal_prefs.clone()));
                        self.set_status(format!("{msg} Now showing {name}."), false);
                    }
                    None => self.set_status(msg, false),
                }
                self.open_saved(payload.start.date(), ev.id);
            }
            JobResult::QuickAdded { result: Err(e), .. } => self.failed("quick add", &e),
            JobResult::QuickAdded {
                cal,
                result: Ok(ev),
            } => {
                let row = self.make_row(&ev, &cal);
                self.set_status(
                    format!(
                        "Added: {} · {} {}",
                        row.summary,
                        day_word(row.day, self.today),
                        row.time_display
                    ),
                    false,
                );
                self.open_saved(row.day, ev.id);
            }
            JobResult::Responded { result: Err(e), .. } => self.failed("RSVP", &e),
            JobResult::Responded {
                cal,
                status,
                note,
                result: Ok(ev),
            } => {
                let row = self.make_row(&ev, &cal);
                let mut msg = format!("{}: {}", response_word(&status), row.summary);
                if !ev.recurrence.is_empty() {
                    msg.push_str(" (every occurrence)");
                }
                if note.is_some() {
                    let who = ev.organizer_name().unwrap_or("the organizer");
                    msg.push_str(&format!(", with your note for {who}"));
                }
                if status == "declined" {
                    msg.push_str(" — J and reminders will skip it.");
                }
                self.set_status(msg, false);
                // Keep an open details panel current.
                if let Some(Modal::Details(d)) = &mut self.modal
                    && d.row.id == row.id
                    && d.row.calendar == row.calendar
                {
                    d.row = row;
                }
                self.reload();
            }
            JobResult::Moved { result: Err(e), .. } => self.failed("move", &e),
            JobResult::Moved {
                cal,
                result: Ok(ev),
            } => {
                let row = self.make_row(&ev, &cal);
                let told = if ev.guest_emails().is_empty() {
                    ""
                } else {
                    " Guests were told."
                };
                self.set_status(
                    format!(
                        "Moved \"{}\" to {}, {}.{told}",
                        row.summary,
                        day_word(row.day, self.today),
                        row.time_display
                    ),
                    false,
                );
                self.open_saved(row.day, ev.id);
            }
            JobResult::Deleted { result: Err(e), .. } => self.failed("delete", &e),
            JobResult::Deleted {
                scope,
                result: Ok(()),
            } => {
                let msg = match scope {
                    Scope::This => "Event deleted.",
                    Scope::Following => "This and following events deleted.",
                    Scope::All => "All events in the series deleted.",
                };
                self.set_status(msg, false);
                self.reload();
            }
            JobResult::FreeBusy { ids, result } => {
                let mut auth = None;
                if let Some(Modal::Free(st)) = &mut self.modal
                    && st.looked_up == ids
                {
                    st.pending = false;
                    match result {
                        Ok(list) => {
                            for a in list {
                                match a.error {
                                    Some(why) => st.unknown.push((a.id, why)),
                                    None => st.others_busy.extend(a.busy.iter().map(|(s, e)| {
                                        (
                                            s.with_timezone(&Local).naive_local(),
                                            e.with_timezone(&Local).naive_local(),
                                        )
                                    })),
                                }
                            }
                        }
                        Err(e) => {
                            st.error = Some(format!(
                                "Couldn't check their calendars: {}",
                                Self::first_line(&e.to_string())
                            ));
                            if let ApiError::Auth(m) = e {
                                auth = Some(m);
                            }
                        }
                    }
                }
                if let Some(m) = auth {
                    self.auth_failed(&m);
                }
            }
            JobResult::Searched {
                query,
                hits,
                errors,
            } => {
                let rows = self.search_rows(&hits);
                let names: Vec<String> = errors
                    .iter()
                    .map(|(c, _)| self.calendar(c).map_or(c.clone(), |c| c.name().to_string()))
                    .collect();
                let today = self.today;
                // The search was closed or replaced meanwhile: drop it.
                let Some(Modal::Search(s)) = &mut self.modal else {
                    return;
                };
                if s.searched.as_deref() != Some(query.as_str()) {
                    return;
                }
                s.pending = false;
                s.cursor = rows
                    .iter()
                    .position(|r| r.last_day >= today)
                    .unwrap_or(rows.len().saturating_sub(1));
                s.note = match rows.len() {
                    0 => format!("Nothing found for “{query}”."),
                    1 => "1 event — Enter opens it.".into(),
                    n => format!("{n} events — ↑/↓ choose, Enter opens."),
                };
                s.results = rows;
                if let Some((_, e)) = errors.first() {
                    if s.results.is_empty() {
                        s.note = format!("Search failed: {}", Self::first_line(&e.to_string()));
                        if let ApiError::Auth(m) = e {
                            self.auth_failed(m);
                        }
                    } else {
                        s.note
                            .push_str(&format!(" (Couldn't search {}.)", names.join(", ")));
                    }
                }
            }
        }
    }
}
