//! Rooms in the app: learning them, picking one in the form's Location,
//! and whether it is free (see [`crate::rooms`]).

use super::*;
use crate::rooms::{Room, is_room, rooms_of};

/// Room suggestions shown under Location.
pub const ROOM_SUGGESTIONS: usize = 6;
/// Google's free/busy check takes at most this many calendars at once.
const FREE_BUSY_BATCH: usize = 50;
/// Ask again for a day's room times after this long.
const ROOM_BUSY_FRESH_MINS: i64 = 5;

/// Busy times of rooms on one day, local; `None`: unknown for that room.
#[derive(Debug, Clone, Default)]
pub struct RoomDay {
    pub asked: Option<NaiveDateTime>,
    pub busy: HashMap<String, Option<Vec<(NaiveDateTime, NaiveDateTime)>>>,
}

/// Is a room free at the form's time?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomFree {
    Free,
    Busy,
    Unknown,
}

impl App {
    /// Learn the rooms on these events and among the calendars (loaded
    /// events are learned in `rebuild_people`).
    pub(super) fn learn_rooms<'a>(&mut self, events: impl IntoIterator<Item = &'a Event>) {
        self.rooms.learn_from(events);
        for c in &self.calendars {
            if is_room(&c.id) {
                self.rooms.learn(&c.id, Some(&c.summary));
            }
        }
    }

    /// Rooms matching the form's Location text (none once one is picked
    /// with that name, or after Esc).
    pub fn room_suggestions(&self, f: &FormState) -> Vec<&Room> {
        let text = f.location.value.trim();
        if f.room_hidden
            || f.room
                .as_deref()
                .is_some_and(|r| self.rooms.label(r) == text)
        {
            return Vec::new();
        }
        self.rooms.suggest(text, ROOM_SUGGESTIONS)
    }

    /// A key in Location: the room list's keys. True when it used the key.
    pub(super) fn room_key(&mut self, key: KeyEvent) -> bool {
        let Some(Modal::Form(f)) = &self.modal else {
            return false;
        };
        let found: Vec<Room> = self.room_suggestions(f).into_iter().cloned().collect();
        let Some(Modal::Form(f)) = &mut self.modal else {
            return false;
        };
        if !found.is_empty() {
            let last = found.len() - 1;
            match key.code {
                KeyCode::Down => {
                    f.room_pick = (f.room_pick + 1).min(last);
                    return true;
                }
                KeyCode::Up => {
                    f.room_pick = f.room_pick.saturating_sub(1);
                    return true;
                }
                KeyCode::Tab | KeyCode::Enter => {
                    let room = &found[f.room_pick.min(last)];
                    f.room = Some(room.email.clone());
                    f.location = TextInput::new(&room.name);
                    f.room_pick = 0;
                    return true;
                }
                KeyCode::Esc => {
                    f.room_hidden = true;
                    return true;
                }
                _ => {}
            }
        }
        // Typing: the field's own keys, then a fresh list; an emptied
        // Location takes the room with it.
        let before = f.location.value.clone();
        let used = f.location.handle(key);
        if f.location.value != before {
            f.room_hidden = false;
            f.room_pick = 0;
            if f.location.value.trim().is_empty() {
                f.room = None;
            }
        }
        if used {
            self.ask_room_busy();
        }
        used
    }

    /// The day the form's event starts on (timed events only).
    fn form_day(f: &FormState) -> Option<NaiveDate> {
        (!f.all_day).then(|| f.parsed_start().map(|s| s.date()))?
    }

    /// While rooms are offered (or one is picked): ask Google when the
    /// known rooms are busy on the form's day, unless asked lately.
    pub(super) fn ask_room_busy(&mut self) {
        let Some(Modal::Form(f)) = &self.modal else {
            return;
        };
        if self.rooms.is_empty() || (self.room_suggestions(f).is_empty() && f.room.is_none()) {
            return;
        }
        let Some(day) = Self::form_day(f) else {
            return;
        };
        let fresh = self
            .room_busy
            .get(&day)
            .and_then(|d| d.asked)
            .is_some_and(|t| self.now - t < Duration::minutes(ROOM_BUSY_FRESH_MINS));
        if fresh {
            return;
        }
        self.room_busy.entry(day).or_default().asked = Some(self.now);
        let ids: Vec<String> = self.rooms.0.iter().map(|r| r.email.clone()).collect();
        for chunk in ids.chunks(FREE_BUSY_BATCH) {
            self.submit_quiet(Job::RoomBusy {
                ids: chunk.to_vec(),
                day,
            });
        }
    }

    /// Room times arrived (a failure leaves them unknown).
    pub(super) fn room_busy_loaded(
        &mut self,
        day: NaiveDate,
        ids: Vec<String>,
        result: Result<Vec<Availability>, ApiError>,
    ) {
        let entry = self.room_busy.entry(day).or_default();
        match result {
            Ok(list) => {
                for a in list {
                    let busy = a.error.is_none().then(|| {
                        a.busy
                            .iter()
                            .map(|(s, e)| {
                                (
                                    s.with_timezone(&Local).naive_local(),
                                    e.with_timezone(&Local).naive_local(),
                                )
                            })
                            .collect()
                    });
                    entry.busy.insert(a.id.to_ascii_lowercase(), busy);
                }
            }
            Err(_) => {
                for id in ids {
                    entry.busy.insert(id.to_ascii_lowercase(), None);
                }
            }
        }
    }

    /// Is `room` free for the form's time? (Its own booking, when editing,
    /// doesn't count.)
    pub fn room_free(&self, f: &FormState, room: &str) -> RoomFree {
        let (Some(day), Some(start)) = (Self::form_day(f), f.parsed_start()) else {
            return RoomFree::Unknown;
        };
        let Some(end) = f.parsed_end().filter(|e| *e > start) else {
            return RoomFree::Unknown;
        };
        let Some(Some(busy)) = self
            .room_busy
            .get(&day)
            .and_then(|d| d.busy.get(&room.to_ascii_lowercase()))
        else {
            return RoomFree::Unknown;
        };
        let own = |b: &(NaiveDateTime, NaiveDateTime)| {
            f.orig_room
                .as_deref()
                .is_some_and(|r| r.eq_ignore_ascii_case(room))
                && Some(*b) == f.orig_span
        };
        if busy.iter().any(|b| !own(b) && b.0 < end && start < b.1) {
            RoomFree::Busy
        } else {
            RoomFree::Free
        }
    }

    /// The form's warning about its room, if it is taken then.
    pub fn form_room_warning(&self, f: &FormState) -> Option<String> {
        let room = f.room.as_deref()?;
        (self.room_free(f, room) == RoomFree::Busy)
            .then(|| format!("⚠ {} is booked then", self.rooms.label(room)))
    }

    /// The rooms on an event (learning them), for the form.
    pub(super) fn event_rooms(&mut self, ev: &Event) -> Vec<String> {
        self.rooms.learn_from([ev]);
        rooms_of(ev).into_iter().map(|(e, _)| e).collect()
    }
}
