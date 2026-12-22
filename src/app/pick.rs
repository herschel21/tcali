//! Picking people by name in the guest list and in free time's "With".

use super::*;
use crate::people::{People, Suggestion};

/// What a key did in a people field.
pub(super) enum PickKey {
    /// Moved in or closed the list.
    Used,
    /// Changed who is in the field.
    Changed,
    /// Not a key for the field (Tab, Enter… with no list open).
    NotMine,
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

    /// Rebuild who can be picked by name (after events load, or settings).
    pub(super) fn rebuild_people(&mut self) {
        let mut seen = HashSet::new();
        let events = self
            .rows
            .iter()
            .filter(|r| seen.insert(r.id.as_str()))
            .map(|r| &r.event);
        self.people = People::build(events, self.my_email(), self.groups.clone(), self.today);
    }

    /// What to offer under a people field (nothing once Esc hid it).
    pub fn suggestions(&self, input: &PeopleInput) -> Vec<Suggestion> {
        if input.hidden {
            return Vec::new();
        }
        self.people.suggest(input.query(), &input.emails())
    }

    /// A person's name, or their address if TCALI has no name for them.
    pub fn person_label(&self, email: &str) -> String {
        self.people.label(email)
    }
}

/// A key in a people field: with suggestions showing, ↑/↓ move, Tab or
/// Enter add the highlighted one and Esc hides them; other keys edit.
pub(super) fn pick_key(people: &People, input: &mut PeopleInput, key: KeyEvent) -> PickKey {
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
