//! The free-time finder (`f`), with other people's busy times.

use super::*;

/// `9-18` → (9, 18): whole hours, start before end, within the day.
pub fn parse_work_hours(text: &str) -> Option<(u32, u32)> {
    let (a, b) = text.trim().split_once('-')?;
    let (a, b): (u32, u32) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (a < b && b <= 24).then_some((a, b))
}

/// A gap in your day, long enough for the chosen length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
}

/// `t` rounded up to the next quarter hour.
fn next_quarter(t: NaiveDateTime) -> NaiveDateTime {
    let t = t
        .with_second(0)
        .and_then(|t| t.with_nanosecond(0))
        .unwrap_or(t);
    let past = t.minute() % 15;
    if past == 0 {
        t
    } else {
        t + Duration::minutes((15 - past) as i64)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct FreeState {
    /// Index into [`FREE_LENGTHS`].
    pub length: usize,
    pub cursor: usize,
    /// "With": people whose busy times count too.
    pub with: PeopleInput,
    /// Typing in the "With" field (else the keys move in the list).
    pub typing: bool,
    /// The people last looked up, their busy times (local), and those
    /// whose times Google wouldn't give, with why.
    pub looked_up: Vec<String>,
    pub others_busy: Vec<(NaiveDateTime, NaiveDateTime)>,
    pub unknown: Vec<(String, String)>,
    pub pending: bool,
    pub error: Option<String>,
}

impl FreeState {
    pub fn minutes(&self) -> i64 {
        FREE_LENGTHS[self.length.min(FREE_LENGTHS.len() - 1)]
    }
}

impl App {
    /// Where the free-time finder starts: now, or the open day if later.
    pub fn free_from(&self) -> NaiveDateTime {
        if self.selected_day > self.today {
            self.selected_day.and_hms_opt(0, 0, 0).expect("midnight")
        } else {
            self.now
        }
    }

    /// Events that take up your time: timed, on your own calendars, not
    /// declined and not marked "Free" (free time and clashes use these).
    fn busy_rows(&self) -> Vec<&Row> {
        self.my_rows()
            .into_iter()
            .filter(|r| Self::blocks(r))
            .collect()
    }

    fn blocks(r: &Row) -> bool {
        !r.declined && !r.is_all_day() && !r.event.shows_as_free() && r.start.is_some()
    }

    /// Your busy events overlapping `[start, end)`, apart from `except`
    /// (the event itself), each once.
    pub fn clashes(
        &self,
        start: NaiveDateTime,
        end: NaiveDateTime,
        except: Option<&str>,
    ) -> Vec<&Row> {
        let mut seen = HashSet::new();
        self.busy_rows()
            .into_iter()
            .filter(|r| Some(r.id.as_str()) != except)
            .filter(|r| match (r.start, r.end) {
                (Some(s), Some(e)) => s.naive_local() < end && start < e.naive_local(),
                _ => false,
            })
            .filter(|r| seen.insert(r.id.as_str()))
            .collect()
    }

    /// Does this event of yours overlap another (`⚠` in the list)?
    pub fn row_clashes(&self, r: &Row) -> bool {
        if !self.is_mine(&r.calendar) || !Self::blocks(r) {
            return false;
        }
        match (r.start, r.end) {
            (Some(s), Some(e)) => !self
                .clashes(s.naive_local(), e.naive_local(), Some(&r.id))
                .is_empty(),
            _ => false,
        }
    }

    /// The form's times overlap your other events: a warning to show.
    pub fn form_clash(&self, f: &FormState) -> Option<String> {
        if f.all_day {
            return None;
        }
        let start = f.parsed_start()?;
        let end = f.parsed_end().filter(|e| *e > start)?;
        let found = self.clashes(start, end, f.editing.as_deref());
        let first = found.first()?;
        let what = format!("{} ({})", first.summary, first.time_display);
        Some(match found.len() {
            1 => format!("⚠ Clashes with {what}"),
            n => format!("⚠ Clashes with {what} and {} more", n - 1),
        })
    }

    /// Gaps of at least `mins` minutes in your working hours on weekdays,
    /// over [`FREE_DAYS`] days from [`App::free_from`]. Busy = timed events
    /// on your own calendars that you haven't declined and that aren't
    /// marked "Free" (all-day events, like Google, don't block).
    pub fn free_slots(&self, mins: i64) -> Vec<Slot> {
        self.free_slots_with(mins, &[])
    }

    /// [`App::free_slots`], with other people's busy times too.
    pub fn free_slots_with(
        &self,
        mins: i64,
        others: &[(NaiveDateTime, NaiveDateTime)],
    ) -> Vec<Slot> {
        let len = Duration::minutes(mins);
        let mut busy: Vec<(NaiveDateTime, NaiveDateTime)> = self
            .busy_rows()
            .into_iter()
            .filter_map(|r| Some((r.start?.naive_local(), r.end?.naive_local())))
            .chain(others.iter().copied())
            .collect();
        busy.sort();
        let from = self.free_from();
        let (ws, we) = self.work_hours;
        let mut out = Vec::new();
        for i in 0..FREE_DAYS {
            let d = from.date() + Duration::days(i);
            if matches!(d.weekday(), Weekday::Sat | Weekday::Sun) {
                continue;
            }
            let midnight = d.and_hms_opt(0, 0, 0).expect("midnight");
            let day_end = midnight + Duration::hours(we as i64);
            let mut cur = midnight + Duration::hours(ws as i64);
            if d == from.date() {
                cur = cur.max(next_quarter(from));
            }
            for &(bs, be) in &busy {
                if be <= cur || bs >= day_end {
                    continue;
                }
                if bs - cur >= len {
                    out.push(Slot {
                        start: cur,
                        end: bs,
                    });
                }
                cur = cur.max(be);
            }
            if day_end - cur >= len {
                out.push(Slot {
                    start: cur,
                    end: day_end,
                });
            }
        }
        out
    }

    /// `f`: open the free-time finder.
    pub fn open_free(&mut self) {
        self.modal = Some(Modal::Free(FreeState {
            length: 1,
            ..Default::default()
        }));
        self.ensure_window();
    }

    /// Enter in the "With" field: ask Google when those people are busy.
    pub(super) fn look_up_others(&mut self, st: &mut FreeState) {
        let ids = st.with.emails();
        if let Some(bad) = ids.iter().find(|g| !looks_like_email(g)) {
            st.error = Some(format!("\"{bad}\" isn't an email address."));
            return;
        }
        if ids == st.looked_up && st.error.is_none() {
            return; // already asked (or asking)
        }
        st.error = None;
        st.looked_up = ids.clone();
        st.others_busy.clear();
        st.unknown.clear();
        st.cursor = 0;
        st.pending = !ids.is_empty();
        if st.pending {
            let from = self.free_from().date();
            self.submit_quiet(Job::FreeBusy {
                ids,
                from,
                to: from + Duration::days(FREE_DAYS),
            });
        }
    }

    pub(super) fn free_key(&mut self, key: KeyEvent) {
        let Some(Modal::Free(st)) = &self.modal else {
            return;
        };
        let mut st = st.clone();
        if st.typing {
            let picked = pick::pick_key(&self.people, &mut st.with, key);
            if let pick::PickKey::SaveGroup(name, emails) = picked {
                self.save_group(name, emails);
            } else if let pick::PickKey::NotMine = picked {
                match key.code {
                    KeyCode::Tab | KeyCode::Esc | KeyCode::Down | KeyCode::BackTab => {
                        st.typing = false
                    }
                    KeyCode::Enter => {
                        st.typing = false;
                        self.look_up_others(&mut st);
                    }
                    _ => {}
                }
            }
            self.modal = Some(Modal::Free(st));
            return;
        }
        let n = self.free_slots_with(st.minutes(), &st.others_busy).len();
        match key.code {
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Char('w') => st.typing = true,
            KeyCode::Char('j') | KeyCode::Down => {
                st.cursor = (st.cursor + 1).min(n.saturating_sub(1))
            }
            KeyCode::Char('k') | KeyCode::Up => st.cursor = st.cursor.saturating_sub(1),
            KeyCode::Char('h') | KeyCode::Left | KeyCode::Char('-') => {
                st.length = st.length.saturating_sub(1);
                st.cursor = 0;
            }
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Char('+') | KeyCode::Char('=') => {
                st.length = (st.length + 1).min(FREE_LENGTHS.len() - 1);
                st.cursor = 0;
            }
            KeyCode::Enter | KeyCode::Char('n') => {
                let slots = self.free_slots_with(st.minutes(), &st.others_busy);
                let Some(slot) = slots.get(st.cursor.min(n.saturating_sub(1))).copied() else {
                    return self.set_status("No free time to book in these two weeks.", false);
                };
                let end = slot.start + Duration::minutes(st.minutes());
                let fmt = |t: NaiveDateTime| t.format("%Y-%m-%d %H:%M").to_string();
                let mut f = self.blank_form(&fmt(slot.start), &fmt(end));
                if !st.looked_up.is_empty() {
                    f.guests = PeopleInput::from_emails(&st.looked_up);
                }
                self.modal = Some(Modal::Form(f));
                return;
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('f') => {
                self.modal = None;
                return;
            }
            _ => {}
        }
        self.modal = Some(Modal::Free(st));
        self.ensure_window();
    }
}
