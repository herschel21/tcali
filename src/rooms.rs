//! Meeting rooms. Google books a room by inviting it to the event as a
//! "resource" guest (an address ending in `resource.calendar.google.com`).
//!
//! Listing an organisation's rooms needs admin rights, so TCALI learns them
//! instead: from the rooms on events it loads (the year of guest history
//! included) and from room calendars added to your calendar list ("Browse
//! resources" in Google Calendar). The list only grows, and is kept in the
//! saved copy, so a room stays known after the event it came from is gone.

use serde::{Deserialize, Serialize};

use crate::model::Event;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    pub email: String,
    /// As Google names it ("BLR-3F-Conf A (8)"); the address when unknown.
    pub name: String,
}

/// Is this address a room's (or another bookable resource's)?
pub fn is_room(email: &str) -> bool {
    email
        .to_ascii_lowercase()
        .ends_with("@resource.calendar.google.com")
}

/// The rooms on an event, as `(address, name)`, in the event's order.
pub fn rooms_of(ev: &Event) -> Vec<(String, Option<String>)> {
    ev.attendees
        .iter()
        .filter(|a| (a.resource || is_room(&a.email)) && !a.email.is_empty())
        .map(|a| (a.email.clone(), a.display_name.clone()))
        .collect()
}

/// The rooms TCALI knows, sorted by name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rooms(pub Vec<Room>);

impl Rooms {
    /// Add a room, or give a known one its name. True when something changed.
    pub fn learn(&mut self, email: &str, name: Option<&str>) -> bool {
        if email.is_empty() {
            return false;
        }
        let name = name.map(str::trim).filter(|n| !n.is_empty());
        if let Some(r) = self
            .0
            .iter_mut()
            .find(|r| r.email.eq_ignore_ascii_case(email))
        {
            return match name {
                Some(n) if r.name != n => {
                    r.name = n.to_string();
                    self.sort();
                    true
                }
                _ => false,
            };
        }
        self.0.push(Room {
            email: email.to_string(),
            name: name.unwrap_or(email).to_string(),
        });
        self.sort();
        true
    }

    /// Learn the rooms on these events. True when something changed.
    pub fn learn_from<'a>(&mut self, events: impl IntoIterator<Item = &'a Event>) -> bool {
        let mut changed = false;
        for ev in events {
            for (email, name) in rooms_of(ev) {
                changed |= self.learn(&email, name.as_deref());
            }
        }
        changed
    }

    fn sort(&mut self) {
        self.0.sort_by_key(|r| r.name.to_lowercase());
    }

    pub fn get(&self, email: &str) -> Option<&Room> {
        self.0.iter().find(|r| r.email.eq_ignore_ascii_case(email))
    }

    /// A room's name, or its address when TCALI doesn't know it.
    pub fn label(&self, email: &str) -> String {
        self.get(email)
            .map_or_else(|| email.to_string(), |r| r.name.clone())
    }

    /// Rooms whose name or address has every word of `query` (any case),
    /// at most `max`.
    pub fn suggest(&self, query: &str, max: usize) -> Vec<&Room> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        if words.is_empty() {
            return Vec::new();
        }
        self.0
            .iter()
            .filter(|r| {
                let hay = format!("{} {}", r.name, r.email).to_lowercase();
                words.iter().all(|w| hay.contains(w.as_str()))
            })
            .take(max)
            .collect()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Attendee;

    const A: &str = "c_1a@resource.calendar.google.com";
    const B: &str = "c_2b@resource.calendar.google.com";

    #[test]
    fn learns_names_and_only_grows() {
        let mut rooms = Rooms::default();
        assert!(rooms.learn(B, None));
        assert_eq!(rooms.label(B), B, "no name yet: the address");
        assert!(rooms.learn(A, Some("Zen Room (4)")));
        assert!(rooms.learn(B, Some("Board Room (12)")));
        assert!(!rooms.learn(B, Some("Board Room (12)")), "nothing new");
        assert!(
            !rooms.learn(&B.to_uppercase(), None),
            "a name is never lost"
        );
        let names: Vec<&str> = rooms.0.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Board Room (12)", "Zen Room (4)"]);
    }

    #[test]
    fn rooms_on_events_and_suggestions() {
        let ev = Event {
            attendees: vec![
                Attendee {
                    email: "sam@example.com".into(),
                    ..Default::default()
                },
                Attendee {
                    email: A.into(),
                    display_name: Some("BLR-3F-Conf A (8)".into()),
                    resource: true,
                    ..Default::default()
                },
                // Marked by its address only.
                Attendee {
                    email: B.into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut rooms = Rooms::default();
        assert!(rooms.learn_from([&ev]));
        assert_eq!(rooms.len(), 2);
        let found = |q: &str| -> Vec<String> {
            rooms
                .suggest(q, 5)
                .iter()
                .map(|r| r.email.clone())
                .collect()
        };
        assert_eq!(found("conf"), [A]);
        assert_eq!(found("3f CONF"), [A], "every word, any case");
        assert_eq!(found("c_2b"), [B], "by address too");
        assert!(found("").is_empty());
        assert!(found("kitchen").is_empty());
        assert!(is_room(A) && !is_room("sam@example.com"));
    }
}
