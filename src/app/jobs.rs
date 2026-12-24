//! API jobs: what the worker runs ([`Job`]), what comes back ([`JobResult`]), and [`execute`].

use super::*;

#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// The user's calendar list.
    LoadCalendars,
    /// One calendar's events overlapping the local dates `[from, to)`.
    LoadRange {
        cal: String,
        from: NaiveDate,
        to: NaiveDate,
    },
    /// Load an event into the form; `series`: to edit all of its series.
    LoadForEdit {
        cal: String,
        id: String,
        series: Option<String>,
    },
    /// `id: None` creates (in `payload.calendar`), `Some` updates.
    Save {
        id: Option<String>,
        payload: EventPayload,
    },
    /// Edit every occurrence: the series keeps its first day; the form's
    /// time of day and length apply to it (see [`series_payload`]).
    SaveSeries {
        cal: String,
        series_id: String,
        payload: EventPayload,
    },
    /// Delete one event, one occurrence, or (`scope: All`) a whole series.
    Delete {
        cal: String,
        id: String,
        scope: Scope,
    },
    /// "Delete this and following": end the series before this occurrence.
    EndSeries {
        cal: String,
        series_id: String,
        from: EventTime,
    },
    /// Ask Google when these people are busy over local dates `[from, to)`.
    FreeBusy {
        ids: Vec<String>,
        from: NaiveDate,
        to: NaiveDate,
    },
    /// When are these rooms busy on local day `day`?
    RoomBusy { ids: Vec<String>, day: NaiveDate },
    /// Search these calendars over the local dates `[from, to)`.
    Search {
        cals: Vec<String>,
        query: String,
        from: NaiveDate,
        to: NaiveDate,
    },
    /// Natural-language create ("Lunch with Sam tomorrow 1pm").
    QuickAdd { cal: String, text: String },
    /// Guest lists of these calendars' events over `[from, to)`, for
    /// picking people by name. In the background: not counted as busy.
    LoadPeople {
        cals: Vec<String>,
        from: NaiveDate,
        to: NaiveDate,
    },
    /// Your RSVP: `accepted`, `tentative` or `declined`, with a note for
    /// the organizer.
    Respond {
        cal: String,
        id: String,
        status: String,
        note: Option<String>,
    },
    /// New times for one event or occurrence (`m`).
    Move {
        cal: String,
        id: String,
        start: EventTime,
        end: EventTime,
        notify: bool,
    },
}

// Few instances exist at once; boxing the big variant buys nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum JobResult {
    /// A progress line from the worker (e.g. browser sign-in). Not a completion.
    Progress(String),
    CalendarsLoaded(Result<Vec<CalendarInfo>, ApiError>),
    RangeLoaded {
        cal: String,
        from: NaiveDate,
        to: NaiveDate,
        result: Result<Vec<Event>, ApiError>,
    },
    Loaded {
        cal: String,
        id: String,
        series: Option<String>,
        result: Result<Event, ApiError>,
    },
    Saved {
        edit: bool,
        /// A whole series was changed.
        series: bool,
        payload: EventPayload,
        result: Result<Event, ApiError>,
    },
    Deleted {
        scope: Scope,
        result: Result<(), ApiError>,
    },
    FreeBusy {
        ids: Vec<String>,
        result: Result<Vec<Availability>, ApiError>,
    },
    /// Search hits as `(calendar, event)`; calendars that failed apart.
    Searched {
        query: String,
        hits: Vec<(String, Event)>,
        errors: Vec<(String, ApiError)>,
    },
    QuickAdded {
        cal: String,
        result: Result<Event, ApiError>,
    },
    Responded {
        cal: String,
        status: String,
        note: Option<String>,
        result: Result<Event, ApiError>,
    },
    Moved {
        cal: String,
        result: Result<Event, ApiError>,
    },
    /// Events with their guests (see [`Job::LoadPeople`]).
    PeopleLoaded(Result<Vec<Event>, ApiError>),
    RoomBusy {
        day: NaiveDate,
        ids: Vec<String>,
        result: Result<Vec<Availability>, ApiError>,
    },
    /// The job panicked; the worker survived.
    Crashed(String),
}

/// Run one job against a backend. Blocking.
pub fn execute(backend: &mut dyn CalendarBackend, job: Job) -> JobResult {
    match job {
        Job::LoadCalendars => JobResult::CalendarsLoaded(backend.list_calendars()),
        Job::LoadRange { cal, from, to } => {
            let result = backend.list_range(&cal, local_midnight_utc(from), local_midnight_utc(to));
            JobResult::RangeLoaded {
                cal,
                from,
                to,
                result,
            }
        }
        Job::LoadForEdit { cal, id, series } => {
            let result = backend.get_event(&cal, &id);
            JobResult::Loaded {
                cal,
                id,
                series,
                result,
            }
        }
        Job::Save { id, payload } => {
            let result = match &id {
                Some(id) => backend.update_event(&payload.calendar, id, &payload),
                None => backend.create_event(&payload),
            };
            JobResult::Saved {
                edit: id.is_some(),
                series: false,
                payload,
                result,
            }
        }
        Job::SaveSeries {
            cal,
            series_id,
            payload,
        } => {
            let result = backend.get_event(&cal, &series_id).and_then(|series| {
                let p = series_payload(&series, &payload)?;
                backend.update_event(&cal, &series_id, &p)
            });
            JobResult::Saved {
                edit: true,
                series: true,
                payload,
                result,
            }
        }
        Job::Delete { cal, id, scope } => JobResult::Deleted {
            scope,
            result: backend.delete_event(&cal, &id),
        },
        Job::EndSeries {
            cal,
            series_id,
            from,
        } => JobResult::Deleted {
            scope: Scope::Following,
            result: backend.end_series(&cal, &series_id, &from),
        },
        Job::LoadPeople { cals, from, to } => {
            let (from, to) = (local_midnight_utc(from), local_midnight_utc(to));
            let mut events = Vec::new();
            for cal in cals {
                match backend.list_guests(&cal, from, to) {
                    Ok(evs) => events.extend(evs),
                    Err(e) => return JobResult::PeopleLoaded(Err(e)),
                }
            }
            JobResult::PeopleLoaded(Ok(events))
        }
        Job::FreeBusy { ids, from, to } => {
            let result = backend.free_busy(&ids, local_midnight_utc(from), local_midnight_utc(to));
            JobResult::FreeBusy { ids, result }
        }
        Job::RoomBusy { ids, day } => {
            let next = day + Duration::days(1);
            let result = backend.free_busy(&ids, local_midnight_utc(day), local_midnight_utc(next));
            JobResult::RoomBusy { day, ids, result }
        }
        Job::Search {
            cals,
            query,
            from,
            to,
        } => {
            let (from, to) = (local_midnight_utc(from), local_midnight_utc(to));
            let mut hits = Vec::new();
            let mut errors = Vec::new();
            for cal in cals {
                match backend.search(&cal, &query, from, to) {
                    Ok(evs) => hits.extend(evs.into_iter().map(|e| (cal.clone(), e))),
                    Err(e) => errors.push((cal, e)),
                }
            }
            JobResult::Searched {
                query,
                hits,
                errors,
            }
        }
        Job::QuickAdd { cal, text } => {
            let result = backend.quick_add(&cal, &text);
            JobResult::QuickAdded { cal, result }
        }
        Job::Respond {
            cal,
            id,
            status,
            note,
        } => {
            let result = backend.respond(&cal, &id, &status, note.as_deref());
            JobResult::Responded {
                cal,
                status,
                note,
                result,
            }
        }
        Job::Move {
            cal,
            id,
            start,
            end,
            notify,
        } => {
            let result = backend.move_event(&cal, &id, &start, &end, notify);
            JobResult::Moved { cal, result }
        }
    }
}

/// The series' own start, as a local day.
fn series_first_day(series: &Event) -> Option<NaiveDate> {
    series.start_local().map(|d| d.date_naive()).or_else(|| {
        series
            .start
            .date
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
    })
}

/// What "edit all events" sends to the series: its first day stays, the
/// form's time of day and length apply (like Google Calendar, changing
/// 09:00 to 09:30 in any occurrence moves them all).
pub fn series_payload(series: &Event, p: &EventPayload) -> Result<EventPayload, ApiError> {
    let first = series_first_day(series)
        .ok_or_else(|| ApiError::Api("the series has no start date".into()))?;
    let start = first.and_time(p.start.time());
    Ok(EventPayload {
        start,
        end: start + (p.end - p.start),
        repeat: None,
        ..p.clone()
    })
}
