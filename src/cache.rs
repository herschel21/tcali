//! `cache.json`: the calendars and events TCALI last loaded, so the next
//! start shows them at once (and works without a network), then refreshes.
//!
//! It holds event details, so it is written like `token.json`: owner-only
//! (0600) and atomically. Delete it any time; it is rebuilt on the next run.

use std::path::Path;

use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};

use crate::model::{CalendarInfo, Event};

/// Bump when the layout changes: an old file is then ignored.
pub const CACHE_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cache {
    pub version: u32,
    /// When it was saved (local time).
    pub saved: NaiveDateTime,
    pub calendars: Vec<CalendarInfo>,
    /// `(calendar id, event)`.
    pub events: Vec<(String, Event)>,
    /// A year of guest lists, for picking people by name.
    #[serde(default)]
    pub people: crate::people::History,
    /// Meeting rooms seen so far (the list only grows).
    #[serde(default)]
    pub rooms: crate::rooms::Rooms,
}

/// The saved copy, if there is a readable one of this version.
pub fn load(path: &Path) -> Option<Cache> {
    let text = std::fs::read_to_string(path).ok()?;
    let cache: Cache = serde_json::from_str(&text).ok()?;
    (cache.version == CACHE_VERSION).then_some(cache)
}

pub fn save(path: &Path, cache: &Cache) -> std::io::Result<()> {
    let json = serde_json::to_vec(cache).map_err(std::io::Error::other)?;
    crate::auth::write_private(path, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_private() {
        let dir = std::env::temp_dir().join(format!("tcali-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cache.json");
        let cache = Cache {
            version: CACHE_VERSION,
            saved: chrono::NaiveDate::from_ymd_opt(2026, 2, 3)
                .unwrap()
                .and_hms_opt(10, 42, 0)
                .unwrap(),
            calendars: vec![CalendarInfo {
                id: "primary".into(),
                summary: "Me".into(),
                ..Default::default()
            }],
            people: Default::default(),
            rooms: Default::default(),
            events: vec![(
                "primary".into(),
                Event {
                    id: "a".into(),
                    summary: Some("Standup".into()),
                    ..Default::default()
                },
            )],
        };
        save(&path, &cache).unwrap();
        assert_eq!(load(&path), Some(cache.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Another version or a broken file: ignored.
        let old = Cache {
            version: CACHE_VERSION + 1,
            ..cache
        };
        save(&path, &old).unwrap();
        assert_eq!(load(&path), None);
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(load(&path), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
