//! Picking people by name in the guest list and in free time's "With".

use super::input::group_name_char;
use super::*;
use crate::people::{History, Meeting, People, Suggestion, history_window};

/// What a key did in a people field.
pub(super) enum PickKey {
    /// Moved in or closed the list.
    Used,
    /// Changed who is in the field.
    Changed,
    /// Not a key for the field (Tab, Enter… with no list open).
    NotMine,
    /// Ctrl-G, then a name and Enter: save these people as a group.
    SaveGroup(String, Vec<String>),
}

impl App {
    /// Your own address: the main calendar's id, or how you appear on
    /// your events.
    pub fn my_email(&self) -> Option<String> {
        let primary = self.primary_id();
        if looks_like_email(&primary) {
            return Some(primary);
        }
        self.rows
            .iter()
            .flat_map(|r| &r.event.attendees)
            .find(|a| a.is_self && looks_like_email(&a.email))
            .map(|a| a.email.clone())
    }

    /// Rebuild who can be picked by name (after events load, or settings):
    /// the loaded events, then the guest history (each event once).
    pub(super) fn rebuild_people(&mut self) {
        let mut seen = HashSet::new();
        let loaded: Vec<Meeting> = self
            .rows
            .iter()
            .filter(|r| seen.insert(r.id.as_str()))
            .filter_map(|r| Meeting::of(&r.event, self.today))
            .collect();
        let past = self
            .history
            .meetings
            .iter()
            .filter(|m| !seen.contains(m.id.as_str()));
        self.rooms.learn_from(self.rows.iter().map(|r| &r.event));
        self.people = People::build(
            loaded.iter().chain(past),
            self.my_email(),
            self.groups.clone(),
            self.today,
        );
    }

    /// Once a day, after a good refresh: fetch a year of guest lists from
    /// your own calendars, in the background.
    pub(super) fn load_people_history(&mut self) {
        if self.load_failed
            || self.history.fetched == Some(self.today)
            || self.history_asked == Some(self.today)
        {
            return;
        }
        let cals: Vec<String> = self
            .calendars
            .iter()
            .filter(|c| self.is_mine(&c.id))
            .map(|c| c.id.clone())
            .collect();
        if cals.is_empty() {
            return;
        }
        self.history_asked = Some(self.today);
        let (from, to) = history_window(self.today);
        // Not counted in flight: nothing waits on it.
        self.outbox.push(Job::LoadPeople { cals, from, to });
    }

    /// The guest history arrived (a failure just waits for tomorrow).
    pub(super) fn people_loaded(&mut self, result: Result<Vec<Event>, ApiError>) {
        let Ok(events) = result else { return };
        self.learn_rooms(&events);
        let mut seen = HashSet::new();
        let meetings = events
            .iter()
            .filter(|e| seen.insert(e.id.clone()))
            .filter_map(|e| Meeting::of(e, self.today))
            .collect();
        self.history = History {
            fetched: Some(self.today),
            meetings,
        };
        self.rebuild_people();
        self.cache_dirty = true;
    }

    /// What to offer under a people field (nothing once Esc hid it).
    pub fn suggestions(&self, input: &PeopleInput) -> Vec<Suggestion> {
        if input.hidden {
            return Vec::new();
        }
        self.people.suggest(input.query(), &input.emails())
    }

    /// Save `emails` as group `name` (replacing one of that name), here and
    /// in settings.toml.
    pub(super) fn save_group(&mut self, name: String, emails: Vec<String>) {
        let n = emails.len();
        let existed = match self.groups.iter_mut().find(|(g, _)| *g == name) {
            Some((_, list)) => {
                *list = emails.clone();
                true
            }
            None => {
                self.groups.push((name.clone(), emails.clone()));
                false
            }
        };
        self.rebuild_people();
        self.effects.push(Effect::SaveGroup {
            name: name.clone(),
            emails,
        });
        let people = if n == 1 { "1 person" } else { "people" };
        let what = if existed { "Updated" } else { "Saved" };
        let count = if n == 1 {
            String::new()
        } else {
            format!("{n} ")
        };
        self.set_status(
            format!("{what} group \"{name}\" ({count}{people}): type its name to add them all."),
            false,
        );
    }

    /// A person's name, or their address if TCALI has no name for them.
    pub fn person_label(&self, email: &str) -> String {
        self.people.label(email)
    }
}

/// A key in a people field: with suggestions showing, ↑/↓ move, Tab or
/// Enter add the highlighted one and Esc hides them; other keys edit.
pub(super) fn pick_key(people: &People, input: &mut PeopleInput, key: KeyEvent) -> PickKey {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    // Naming a group: only its name's keys, Enter and Esc.
    if let Some(name) = &mut input.naming {
        match key.code {
            KeyCode::Enter => {
                let name = name.value.trim().to_string();
                if name.is_empty() {
                    return PickKey::Used;
                }
                input.naming = None;
                return PickKey::SaveGroup(name, input.valid_emails());
            }
            KeyCode::Esc => input.naming = None,
            KeyCode::Char(c) if !ctrl && !group_name_char(c) => {}
            _ => {
                name.handle(key);
            }
        }
        return PickKey::Used;
    }
    if ctrl && key.code == KeyCode::Char('g') {
        if !input.valid_emails().is_empty() {
            input.sel = None;
            input.naming = Some(TextInput::default());
        }
        return PickKey::Used;
    }
    let found = if input.hidden {
        Vec::new()
    } else {
        people.suggest(input.query(), &input.emails())
    };
    if !found.is_empty() {
        let last = found.len() - 1;
        match key.code {
            KeyCode::Down => {
                input.pick = (input.pick + 1).min(last);
                return PickKey::Used;
            }
            KeyCode::Up => {
                input.pick = input.pick.saturating_sub(1);
                return PickKey::Used;
            }
            KeyCode::Tab | KeyCode::Enter => {
                input.choose(found[input.pick.min(last)].emails());
                return PickKey::Changed;
            }
            KeyCode::Esc => {
                input.hidden = true;
                return PickKey::Used;
            }
            _ => {}
        }
    }
    if input.handle(key) {
        PickKey::Changed
    } else {
        PickKey::NotMine
    }
}
