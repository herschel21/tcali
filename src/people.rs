//! Who you can add to an event by name: the people on your events (those
//! loaded, and a year of guest lists fetched in the background), groups
//! from `settings.toml`, and a guess at a colleague's address on your own
//! domain. Pure: the fetching is a job like any other.

use std::collections::HashMap;

use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::model::{Event, event_day, looks_like_email};

/// Most suggestions shown under a field.
pub const MAX_SUGGESTIONS: usize = 6;

/// Free mail providers: a bare name is never guessed onto these.
const PUBLIC_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "yahoo.com",
    "icloud.com",
    "me.com",
    "aol.com",
    "proton.me",
    "protonmail.com",
    "gmx.com",
    "yandex.com",
    "zoho.com",
];

/// How far back, and ahead, the guest history reaches.
pub const HISTORY_DAYS_BACK: i64 = 365;
pub const HISTORY_DAYS_AHEAD: i64 = 90;

/// The dates `[from, to)` to fetch guest history for.
pub fn history_window(today: NaiveDate) -> (NaiveDate, NaiveDate) {
    (
        today - Duration::days(HISTORY_DAYS_BACK),
        today + Duration::days(HISTORY_DAYS_AHEAD),
    )
}

/// A guest on one of your events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Guest {
    pub email: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// One of your events, as far as people go: when, and who else was there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meeting {
    pub id: String,
    pub day: NaiveDate,
    pub guests: Vec<Guest>,
}

impl Meeting {
    /// The other people on `ev` (not you, rooms or calendars); `None` if
    /// there are none.
    pub fn of(ev: &Event, today: NaiveDate) -> Option<Meeting> {
        let guests: Vec<Guest> = ev
            .attendees
            .iter()
            .filter(|a| !a.is_self && !a.resource && is_person(&a.email))
            .map(|a| Guest {
                email: a.email.clone(),
                name: a
                    .display_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty() && !n.contains('@'))
                    .map(str::to_string),
            })
            .collect();
        (!guests.is_empty()).then(|| Meeting {
            id: ev.id.clone(),
            day: event_day(ev, today),
            guests,
        })
    }
}

/// The guest lists of a year of your events, kept in the saved copy.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    /// The day it was last fetched.
    pub fetched: Option<NaiveDate>,
    pub meetings: Vec<Meeting>,
}

/// Someone from your events.
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub email: String,
    pub name: Option<String>,
    /// Events you share with them (loaded or saved).
    pub meetings: u32,
    /// The shared event closest to today.
    pub nearest: NaiveDate,
}

/// One line in the list under a people field.
#[derive(Debug, Clone, PartialEq)]
pub enum Suggestion {
    Person(Person),
    /// A group from `settings.toml`: everyone in it.
    Group {
        name: String,
        emails: Vec<String>,
    },
    /// `ravi` → `ravi@yourcompany.com`, someone you haven't met yet.
    Guess {
        email: String,
    },
}

impl Suggestion {
    /// The addresses choosing this adds.
    pub fn emails(&self) -> Vec<String> {
        match self {
            Suggestion::Person(p) => vec![p.email.clone()],
            Suggestion::Group { emails, .. } => emails.clone(),
            Suggestion::Guess { email } => vec![email.clone()],
        }
    }
}

/// Everyone you can pick by name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct People {
    /// Best first (see [`People::build`]).
    pub people: Vec<Person>,
    pub groups: Vec<(String, Vec<String>)>,
    /// Your own address and the domain bare names are guessed onto.
    pub me: Option<String>,
    pub domain: Option<String>,
}

/// Not a person: rooms, resources, group and holiday calendars.
fn is_person(email: &str) -> bool {
    let e = email.to_ascii_lowercase();
    looks_like_email(&e)
        && !e.ends_with("calendar.google.com")
        && !e.ends_with(".calendar.google.com")
}

/// The domain to guess colleagues' addresses on: yours, unless it is a
/// public mail provider.
pub fn work_domain(me: &str) -> Option<String> {
    let domain = me.rsplit_once('@')?.1.to_ascii_lowercase();
    (looks_like_email(me) && !PUBLIC_DOMAINS.contains(&domain.as_str())).then_some(domain)
}

impl People {
    /// Build the list from your meetings (each event once). People you meet
    /// often and recently come first: each shared event counts, less the
    /// further it is from `today` (half as much a month away).
    pub fn build<'a>(
        meetings: impl IntoIterator<Item = &'a Meeting>,
        me: Option<String>,
        groups: Vec<(String, Vec<String>)>,
        today: NaiveDate,
    ) -> People {
        let me_lc = me.as_deref().map(str::to_ascii_lowercase);
        struct Acc {
            email: String,
            name: Option<String>,
            meetings: u32,
            nearest: NaiveDate,
            score: f64,
        }
        let mut by_email: HashMap<String, Acc> = HashMap::new();
        for m in meetings {
            let day = m.day;
            let away = (day - today).num_days().unsigned_abs() as f64;
            let weight = 1.0 / (1.0 + away / 30.0);
            for g in &m.guests {
                let key = g.email.to_ascii_lowercase();
                if me_lc.as_ref() == Some(&key) {
                    continue;
                }
                let name = g.name.clone();
                let acc = by_email.entry(key).or_insert_with(|| Acc {
                    email: g.email.clone(),
                    name: None,
                    meetings: 0,
                    nearest: day,
                    score: 0.0,
                });
                acc.meetings += 1;
                acc.score += weight;
                if (day - today).abs() < (acc.nearest - today).abs() {
                    acc.nearest = day;
                }
                if acc.name.is_none() {
                    acc.name = name;
                }
            }
        }
        let mut accs: Vec<Acc> = by_email.into_values().collect();
        accs.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| a.email.cmp(&b.email))
        });
        People {
            people: accs
                .into_iter()
                .map(|a| Person {
                    email: a.email,
                    name: a.name,
                    meetings: a.meetings,
                    nearest: a.nearest,
                })
                .collect(),
            groups,
            domain: me.as_deref().and_then(work_domain),
            me,
        }
    }

    /// The name to show for an address: the person's, else the address.
    pub fn label(&self, email: &str) -> String {
        self.people
            .iter()
            .find(|p| p.email.eq_ignore_ascii_case(email))
            .and_then(|p| p.name.clone())
            .unwrap_or_else(|| email.to_string())
    }

    /// What matches `query`, best first, leaving out `chosen` addresses:
    /// groups by name, then people whose name or address has a word
    /// starting with it, then a guess on your domain.
    pub fn suggest(&self, query: &str, chosen: &[String]) -> Vec<Suggestion> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Vec::new();
        }
        let taken = |e: &str| chosen.iter().any(|c| c.eq_ignore_ascii_case(e));
        let mut out = Vec::new();
        for (name, emails) in &self.groups {
            let left: Vec<String> = emails.iter().filter(|e| !taken(e)).cloned().collect();
            if name.to_lowercase().starts_with(&q) && !left.is_empty() {
                out.push(Suggestion::Group {
                    name: name.clone(),
                    emails: left,
                });
            }
        }
        for p in &self.people {
            if out.len() >= MAX_SUGGESTIONS {
                break;
            }
            if !taken(&p.email) && matches(p, &q) {
                out.push(Suggestion::Person(p.clone()));
            }
        }
        if let Some(domain) = &self.domain
            && out.len() < MAX_SUGGESTIONS
            && q.len() >= 2
            && q.chars()
                .all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c))
        {
            let email = format!("{q}@{domain}");
            let known = self
                .people
                .iter()
                .any(|p| p.email.eq_ignore_ascii_case(&email));
            if !known && !taken(&email) {
                out.push(Suggestion::Guess { email });
            }
        }
        out.truncate(MAX_SUGGESTIONS);
        out
    }
}

/// `q` (lower case) starts the person's name, a word of it, their address,
/// or a part of the address before the `@` (`sam.patel` → `patel`).
fn matches(p: &Person, q: &str) -> bool {
    let email = p.email.to_lowercase();
    if email.starts_with(q) {
        return true;
    }
    let local = email.split('@').next().unwrap_or("");
    if local.split(['.', '_', '-', '+']).any(|w| w.starts_with(q)) {
        return true;
    }
    match &p.name {
        Some(name) => {
            let name = name.to_lowercase();
            name.starts_with(q) || name.split_whitespace().any(|w| w.starts_with(q))
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Attendee, EventTime};

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 2, d).unwrap()
    }

    fn meeting(d: u32, guests: &[(&str, Option<&str>)]) -> Event {
        Event {
            id: format!("e{d}"),
            start: EventTime {
                date: Some(day(d).to_string()),
                ..Default::default()
            },
            attendees: guests
                .iter()
                .map(|(email, name)| Attendee {
                    email: email.to_string(),
                    display_name: name.map(str::to_string),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        }
    }

    fn build(
        events: &[Event],
        me: Option<String>,
        groups: Vec<(String, Vec<String>)>,
        today: NaiveDate,
    ) -> People {
        let meetings: Vec<Meeting> = events
            .iter()
            .filter_map(|e| Meeting::of(e, today))
            .collect();
        People::build(&meetings, me, groups, today)
    }

    fn emails(s: &[Suggestion]) -> Vec<String> {
        s.iter().flat_map(|s| s.emails()).collect()
    }

    #[test]
    fn people_you_meet_often_and_soon_come_first() {
        let mut events = vec![
            meeting(
                1,
                &[("sam@co.com", Some("Sam Patel")), ("sarah@co.com", None)],
            ),
            meeting(2, &[("sam@co.com", None), ("me@co.com", Some("Me"))]),
            meeting(3, &[("room-4@resource.calendar.google.com", None)]),
        ];
        // Sarah: one meeting, long ago; Sally: one, today.
        events.push(meeting(28, &[("sally@co.com", None)]));
        let mut me_self = meeting(3, &[("me@co.com", None)]);
        me_self.attendees[0].is_self = true;
        events.push(me_self);
        let p = build(&events, Some("me@co.com".into()), vec![], day(3));
        let order: Vec<&str> = p.people.iter().map(|p| p.email.as_str()).collect();
        assert_eq!(order, ["sam@co.com", "sarah@co.com", "sally@co.com"]);
        assert_eq!(p.people[0].meetings, 2);
        assert_eq!(p.people[0].name.as_deref(), Some("Sam Patel"));
        assert_eq!(p.label("SAM@co.com"), "Sam Patel");
        assert_eq!(p.label("sarah@co.com"), "sarah@co.com");
        assert_eq!(p.domain.as_deref(), Some("co.com"));
    }

    #[test]
    fn matching_by_name_address_group_and_guess() {
        let events = [meeting(
            3,
            &[
                ("sam.patel@co.com", Some("Sam Patel")),
                ("priya@co.com", Some("Priya Sharma")),
                ("x9@co.com", None),
            ],
        )];
        let groups = vec![(
            "Design".to_string(),
            vec!["priya@co.com".to_string(), "alex@co.com".to_string()],
        )];
        let p = build(&events, Some("me@co.com".into()), groups, day(3));
        // A word of the name, of the address, or the start of the address.
        assert_eq!(
            emails(&p.suggest("pat", &[])),
            ["sam.patel@co.com", "pat@co.com"]
        );
        assert_eq!(emails(&p.suggest("SHAR", &[]))[0], "priya@co.com");
        assert_eq!(emails(&p.suggest("sam p", &[])), ["sam.patel@co.com"]);
        assert_eq!(
            emails(&p.suggest("x9", &[])),
            ["x9@co.com"],
            "known: no guess"
        );
        // A group adds everyone in it, minus those already chosen.
        let s = p.suggest("des", &["priya@co.com".into()]);
        assert_eq!(
            s[0],
            Suggestion::Group {
                name: "Design".into(),
                emails: vec!["alex@co.com".into()]
            }
        );
        // Chosen people aren't offered again; one letter guesses nothing.
        assert!(
            p.suggest("priya", &["Priya@co.com".into()])
                .iter()
                .all(|s| matches!(s, Suggestion::Guess { .. }))
        );
        assert!(
            p.suggest("r", &[])
                .iter()
                .all(|s| !matches!(s, Suggestion::Guess { .. }))
        );
        assert!(p.suggest("  ", &[]).is_empty());
        assert!(
            p.suggest("ravi kumar", &[]).is_empty(),
            "no guess with a space"
        );
    }

    #[test]
    fn no_guess_on_public_mail_or_without_your_address() {
        assert_eq!(work_domain("me@gmail.com"), None);
        assert_eq!(work_domain("me@Company.io").as_deref(), Some("company.io"));
        assert_eq!(work_domain("primary"), None);
        let p = People::build(&[], Some("me@gmail.com".into()), vec![], day(3));
        assert!(p.suggest("ravi", &[]).is_empty());
        let p = People::build(&[], None, vec![], day(3));
        assert!(p.suggest("ravi", &[]).is_empty());
    }
}
