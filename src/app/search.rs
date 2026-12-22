//! Search (`/`).

use super::*;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SearchState {
    pub input: TextInput,
    /// The query the results (or the pending search) are for.
    pub searched: Option<String>,
    pub pending: bool,
    /// One row per event (a repeating event once: its next occurrence).
    pub results: Vec<Row>,
    pub cursor: usize,
    /// "3 found", "Nothing found", errors…
    pub note: String,
}

impl App {
    /// `/`: search (reopens the last search, results and all).
    pub fn open_search(&mut self) {
        let s = self.last_search.take().unwrap_or_default();
        self.modal = Some(Modal::Search(s));
    }

    /// Calendars to search: the shown ones that have titles to search.
    pub(super) fn search_calendars(&self) -> Vec<String> {
        let v: Vec<String> = self
            .calendars
            .iter()
            .filter(|c| self.is_shown(c) && c.access_role != "freeBusyReader")
            .map(|c| c.id.clone())
            .collect();
        if v.is_empty() {
            vec![self.primary_id()]
        } else {
            v
        }
    }

    pub(super) fn search_key(&mut self, key: KeyEvent) {
        let Some(Modal::Search(s)) = &mut self.modal else {
            return;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let n = s.results.len();
        match key.code {
            KeyCode::Esc => {
                if let Some(Modal::Search(s)) = self.modal.take() {
                    self.last_search = Some(s);
                }
            }
            KeyCode::Down | KeyCode::Tab => s.cursor = (s.cursor + 1).min(n.saturating_sub(1)),
            KeyCode::Char('n') if ctrl => s.cursor = (s.cursor + 1).min(n.saturating_sub(1)),
            KeyCode::Up | KeyCode::BackTab => s.cursor = s.cursor.saturating_sub(1),
            KeyCode::Char('p') if ctrl => s.cursor = s.cursor.saturating_sub(1),
            KeyCode::PageDown => s.cursor = (s.cursor + 10).min(n.saturating_sub(1)),
            KeyCode::PageUp => s.cursor = s.cursor.saturating_sub(10),
            KeyCode::Enter => {
                let query = s.input.value.trim().to_string();
                if query.is_empty() {
                    s.note = "Type a word from the title, place, notes or a guest.".into();
                } else if s.searched.as_deref() == Some(query.as_str()) && n > 0 {
                    self.open_search_result();
                } else if !s.pending || s.searched.as_deref() != Some(query.as_str()) {
                    s.searched = Some(query.clone());
                    s.pending = true;
                    s.note = "Searching…".into();
                    let cals = self.search_calendars();
                    let job = Job::Search {
                        cals,
                        query,
                        from: self.today - Duration::days(SEARCH_DAYS),
                        to: self.today + Duration::days(SEARCH_DAYS + 1),
                    };
                    self.submit_quiet(job);
                }
            }
            _ => {
                s.input.handle(key);
            }
        }
    }

    /// Search hits → one row per event, in date order. Copies on several
    /// calendars count once (yours first); a repeating event shows once,
    /// as its next occurrence (or its last, if all are past).
    pub(super) fn search_rows(&self, hits: &[(String, Event)]) -> Vec<Row> {
        let rank: HashMap<&str, usize> = self
            .calendars
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.as_str(), i))
            .collect();
        let rank_of = |c: &str| rank.get(c).copied().unwrap_or(usize::MAX);
        let mut by_id: HashMap<&str, &(String, Event)> = HashMap::new();
        for h in hits {
            match by_id.get(h.1.id.as_str()) {
                Some(b) if rank_of(&b.0) <= rank_of(&h.0) => {}
                _ => {
                    by_id.insert(h.1.id.as_str(), h);
                }
            }
        }
        let mut rows: Vec<Row> = by_id
            .into_values()
            .map(|(cal, ev)| self.make_row(ev, cal))
            .collect();
        rows.sort_by(|a, b| (a.day, a.start, &a.id).cmp(&(b.day, b.start, &b.id)));
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut out: Vec<Row> = Vec::new();
        for r in rows {
            let Some(series) = r.event.recurring_event_id.clone() else {
                out.push(r);
                continue;
            };
            match seen.get(&series) {
                None => {
                    seen.insert(series, out.len());
                    out.push(r);
                }
                // Move on from a past occurrence to a later one, up to the
                // first that hasn't ended.
                Some(&i) if out[i].last_day < self.today => out[i] = r,
                Some(_) => {}
            }
        }
        out.sort_by(|a, b| (a.day, a.start, &a.id).cmp(&(b.day, b.start, &b.id)));
        out
    }

    /// Enter on a result: open its day with the event selected.
    pub(super) fn open_search_result(&mut self) {
        let Some(Modal::Search(s)) = self.modal.take() else {
            return;
        };
        let Some(row) = s.results.get(s.cursor).cloned() else {
            self.modal = Some(Modal::Search(s));
            return;
        };
        self.last_search = Some(s);
        self.focus = Focus::Events;
        self.select_day(row.day);
        let missing = "Opened its day, but the event isn't there any more.";
        if self.view().iter().any(|r| r.id == row.id) || !self.day_loading(row.day) {
            self.reselect(&row.id, missing);
        } else {
            self.reselect_after_load = Some((row.id, missing.into()));
        }
    }
}
