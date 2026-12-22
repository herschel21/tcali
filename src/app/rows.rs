//! A loaded event as the list shows it.

use super::*;

/// One loaded event, as the list shows it. The id is kept for API calls but
/// never displayed.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: String,
    /// Calendar the event was read from.
    pub calendar: String,
    pub summary: String,
    pub time_display: String,
    /// First and last (inclusive) local day the event covers.
    pub day: NaiveDate,
    pub last_day: NaiveDate,
    pub start: Option<DateTime<Local>>,
    pub end: Option<DateTime<Local>>,
    /// You declined the invitation.
    pub declined: bool,
    /// The full API event (location, call links, description…).
    pub event: Event,
}

/// Where a timed event sits relative to now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Past,
    Ongoing,
    Upcoming,
}

impl Row {
    pub fn from_event(ev: &Event, calendar: &str, today: NaiveDate) -> Row {
        Row {
            id: ev.id.clone(),
            calendar: calendar.to_string(),
            summary: ev
                .summary
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "(untitled)".into()),
            time_display: event_time_display(ev),
            day: event_day(ev, today),
            last_day: ev.last_day(event_day(ev, today)),
            declined: ev.declined_by_me(),
            start: ev.start_local(),
            end: ev
                .end
                .date_time
                .as_deref()
                .and_then(model::parse_rfc3339)
                .map(|d| d.with_timezone(&Local)),
            event: ev.clone(),
        }
    }

    pub fn is_all_day(&self) -> bool {
        self.time_display == ALL_DAY
    }

    pub fn covers(&self, d: NaiveDate) -> bool {
        self.day <= d && d <= self.last_day
    }

    /// Time text on day `d`: multi-day timed events read `22:00 →` on the
    /// first day, `→ 02:00` on the last and `ALL DAY` in between.
    pub fn time_on(&self, d: NaiveDate) -> String {
        if self.is_all_day() || self.day == self.last_day {
            return self.time_display.clone();
        }
        let hm = |t: Option<DateTime<Local>>| {
            t.map(|t| t.format("%H:%M").to_string()).unwrap_or_default()
        };
        if d == self.day {
            format!("{} →", hm(self.start))
        } else if d == self.last_day {
            format!("→ {}", hm(self.end))
        } else {
            ALL_DAY.to_string()
        }
    }

    /// Listed in the ALL-DAY section on day `d`.
    pub fn all_day_on(&self, d: NaiveDate) -> bool {
        self.time_on(d) == ALL_DAY
    }

    /// Title on day `d`, with `(day 2/3)` for multi-day all-day events and
    /// timed events of 3+ days (an overnight event's arrows say enough).
    pub fn title_on(&self, d: NaiveDate) -> String {
        let total = (self.last_day - self.day).num_days() + 1;
        if total > 2 || (total == 2 && self.is_all_day()) {
            format!(
                "{} (day {}/{})",
                self.summary,
                (d - self.day).num_days() + 1,
                total
            )
        } else {
            self.summary.clone()
        }
    }

    /// All-day events are always `Upcoming` (never dimmed).
    pub fn phase(&self, now: NaiveDateTime) -> Phase {
        let (Some(s), Some(e)) = (self.start, self.end) else {
            return Phase::Upcoming;
        };
        if e.naive_local() <= now {
            Phase::Past
        } else if s.naive_local() <= now {
            Phase::Ongoing
        } else {
            Phase::Upcoming
        }
    }
}
