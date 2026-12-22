//! Loading events by calendar and month, and merging what comes back.

use super::*;

impl App {
    /// Are the events of every shown calendar loaded for `[from, from + days)`?
    pub fn range_loaded(&self, from: NaiveDate, days: i64) -> bool {
        let ids = self.shown_ids();
        !ids.is_empty()
            && (0..days).all(|i| {
                let m = month_of(from + Duration::days(i));
                ids.iter().all(|c| self.loaded.contains(&(c.clone(), m)))
            })
    }

    /// Is any day of `[from, from + days)` still being fetched?
    pub fn range_loading(&self, from: NaiveDate, days: i64) -> bool {
        (0..days).any(|i| self.day_loading(from + Duration::days(i)))
    }

    /// `r`: reload the calendar list and everything around the open day and
    /// today, and say so.
    pub fn refresh(&mut self) {
        self.load_failed = false;
        self.announce_refresh = true;
        self.set_busy("Refreshing Google Calendar…");
        self.calendars_loading = true;
        self.submit_quiet(Job::LoadCalendars);
    }

    /// Months the UI needs: the open day's month and its neighbours (for
    /// quick day/week stepping), the month the mini calendar shows, and the
    /// current month (for "next meeting").
    pub(super) fn needed_months(&self) -> Vec<Month> {
        let sel = month_of(self.selected_day);
        let mut v = vec![
            shift_month(sel, -1),
            sel,
            shift_month(sel, 1),
            (self.cal_year, self.cal_month),
            month_of(self.today),
        ];
        // The agenda's two weeks always fall in the open day's month or the
        // next; free time starts at today when the open day is in the past.
        if matches!(self.modal, Some(Modal::Free(_))) {
            let from = self.free_from().date();
            v.push(month_of(from));
            v.push(month_of(from + Duration::days(FREE_DAYS - 1)));
        }
        // A long agenda (settings) can reach past the next month.
        if self.agenda {
            let mut m = shift_month(sel, 1);
            let last = month_of(self.selected_day + Duration::days(self.agenda_days - 1));
            while m < last {
                m = shift_month(m, 1);
                v.push(m);
            }
        }
        v.sort();
        v.dedup();
        v
    }

    /// Fetch needed months of shown calendars that are neither loaded nor
    /// being loaded: one job per calendar and contiguous run of months.
    pub fn ensure_window(&mut self) {
        let months = self.needed_months();
        for cal in self.shown_ids() {
            let missing: Vec<Month> = months
                .iter()
                .copied()
                .filter(|m| {
                    let key = (cal.clone(), *m);
                    !self.loaded.contains(&key) && !self.loading.contains(&key)
                })
                .collect();
            let mut runs: Vec<(Month, Month)> = Vec::new();
            for m in missing {
                match runs.last_mut() {
                    Some((_, last)) if shift_month(*last, 1) == m => *last = m,
                    _ => runs.push((m, m)),
                }
            }
            for (first, last) in runs {
                let mut m = first;
                loop {
                    self.loading.insert((cal.clone(), m));
                    if m == last {
                        break;
                    }
                    m = shift_month(m, 1);
                }
                self.submit_quiet(Job::LoadRange {
                    cal: cal.clone(),
                    from: month_start(first),
                    to: month_start(shift_month(last, 1)),
                });
            }
        }
    }

    /// Re-fetch the needed months (after a change, or periodically).
    /// Rows stay on screen until their fresh copy arrives; months that are
    /// no longer needed are dropped and fetched again when revisited.
    pub(super) fn reload(&mut self) {
        let needed = self.needed_months();
        self.rows.retain(|r| needed.contains(&month_of(r.day)));
        self.loaded.clear();
        self.last_sync = Some(self.now);
        self.ensure_window();
        if self.in_flight == 0 {
            self.loads_finished();
        }
    }

    /// Is day `d` still being fetched (or the calendar list)?
    pub fn day_loading(&self, d: NaiveDate) -> bool {
        if self.calendars.is_empty() {
            return self.calendars_loading;
        }
        let m = month_of(d);
        self.shown_ids().into_iter().any(|c| {
            let key = (c, m);
            self.loading.contains(&key) && !self.loaded.contains(&key)
        })
    }

    /// Has today's month been loaded (for "Nothing more today.")?
    pub(super) fn today_loaded(&self) -> bool {
        let m = month_of(self.today);
        self.loaded.iter().any(|(_, lm)| *lm == m)
    }

    /// Replace all rows with events of the primary calendar (tests and
    /// tools); the needed months count as loaded.
    pub fn populate(&mut self, events: &[Event]) {
        let cal = self.primary_id();
        self.populate_calendars(&[(cal, events.to_vec())]);
    }

    /// Replace all rows with `(calendar id, events)` pairs. Without a
    /// calendar list, a primary calendar is assumed.
    pub fn populate_calendars(&mut self, sets: &[(String, Vec<Event>)]) {
        if self.calendars.is_empty() {
            self.set_calendars(vec![fallback_primary()]);
        }
        self.rows = sets
            .iter()
            .flat_map(|(cal, evs)| evs.iter().map(move |e| (cal, e)))
            .map(|(cal, e)| self.make_row(e, cal))
            .collect();
        self.rebuild_people();
        let months = self.needed_months();
        self.loaded = self
            .calendars
            .iter()
            .flat_map(|c| months.iter().map(move |m| (c.id.clone(), *m)))
            .collect();
        self.cursor = 0;
    }

    pub(super) fn make_row(&self, ev: &Event, cal: &str) -> Row {
        let mut row = Row::from_event(ev, cal, self.today);
        let busy_only = self
            .calendar(cal)
            .is_some_and(|c| c.access_role == "freeBusyReader");
        if busy_only && ev.summary.as_deref().unwrap_or("").is_empty() {
            row.summary = "Busy".into();
        }
        row
    }

    /// Merge one calendar's freshly loaded events for `[from, to)`, keeping
    /// the cursor on the same event if it is still there.
    pub(super) fn merge(&mut self, cal: &str, from: NaiveDate, to: NaiveDate, events: &[Event]) {
        let keep = self.selected_row().map(|r| r.id.clone());
        let fresh: HashSet<&str> = events.iter().map(|e| e.id.as_str()).collect();
        self.rows.retain(|r| {
            r.calendar != cal || ((r.day < from || r.day >= to) && !fresh.contains(r.id.as_str()))
        });
        let new: Vec<Row> = events.iter().map(|e| self.make_row(e, cal)).collect();
        self.rows.extend(new);
        self.rebuild_people();
        let view = self.view();
        self.cursor = keep
            .and_then(|id| view.iter().position(|r| r.id == id))
            .unwrap_or_else(|| self.cursor.min(view.len().saturating_sub(1)));
    }

    /// All pending loads are done.
    pub(super) fn loads_finished(&mut self) {
        if !self.load_failed && !self.calendars.is_empty() && !self.loaded.is_empty() {
            self.cached_at = None;
            self.cache_dirty = true;
        }
        if let Some((id, missing)) = self.reselect_after_load.take() {
            self.reselect(&id, &missing);
        } else if self.announce_refresh {
            self.set_status("Calendar refreshed.", false);
        }
        self.announce_refresh = false;
        self.google = (self.auth_check)();
        self.load_people_history();
    }
}
