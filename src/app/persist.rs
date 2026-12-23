//! Settings and the saved copy of the last-loaded events.

use super::*;

impl App {
    /// Apply `settings.toml` (environment variables are applied after).
    pub fn apply_settings(&mut self, s: &Settings) {
        if let Some(h) = s.work_hours {
            self.work_hours = h;
        }
        if let Some(m) = s.remind_minutes {
            self.remind_mins = m;
        }
        if let Some(d) = s.agenda_days {
            self.agenda_days = d;
        }
        if let Some(a) = s.start_in_agenda {
            self.agenda = a;
        }
        self.zone = s.second_zone.clone();
        if let Some(m) = s.meet_by_default {
            self.meet_by_default = m;
        }
        self.groups = s.groups.clone();
        self.rebuild_people();
    }

    /// Show the saved copy until the refresh brings fresh events.
    pub fn load_cache(&mut self, c: Cache) {
        if c.calendars.is_empty() {
            return;
        }
        self.set_calendars(c.calendars);
        let rows: Vec<Row> = c
            .events
            .iter()
            .filter(|(cal, _)| self.calendar(cal).is_some())
            .map(|(cal, e)| self.make_row(e, cal))
            .collect();
        self.rows = rows;
        self.history = c.people;
        self.rooms = c.rooms;
        self.rebuild_people();
        self.cursor = 0;
        self.cached_at = Some(c.saved);
    }

    /// After a complete, successful refresh: what to save (once).
    pub fn take_cache(&mut self) -> Option<Cache> {
        if !std::mem::take(&mut self.cache_dirty) {
            return None;
        }
        Some(Cache {
            version: CACHE_VERSION,
            saved: self.now,
            calendars: self.calendars.clone(),
            events: self
                .rows
                .iter()
                .map(|r| (r.calendar.clone(), r.event.clone()))
                .collect(),
            people: self.history.clone(),
            rooms: self.rooms.clone(),
        })
    }
}
