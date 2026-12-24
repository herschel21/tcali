//! Meeting notes (`N`): one Markdown file per meeting, in the `notes`
//! folder inside TCALI's folder, opened in your own editor. Notes stay on
//! your computer; nothing goes to Google.
//!
//! A file is named after the meeting's day and title, ending with a key
//! made from the event's id (`2026-02-03-design-review-1a2b3c4d5e.md`), so
//! it is found again by the key even if the title changes.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::NaiveDate;
use sha2::{Digest, Sha256};

/// Characters of the key at the end of a file name.
const KEY_LEN: usize = 10;

/// The key of an event's notes: from its id, so each occurrence of a
/// repeating meeting has its own notes.
pub fn key(event_id: &str) -> String {
    let hash = Sha256::digest(event_id.as_bytes());
    hash.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        .chars()
        .take(KEY_LEN)
        .collect()
}

/// `2026-02-03-design-review-1a2b3c4d5e.md`: only letters, digits and
/// dashes from the title, so no title can reach outside the folder.
pub fn file_name(day: NaiveDate, title: &str, key: &str) -> String {
    let mut slug = String::new();
    for c in title.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.chars().count() >= 40 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    let slug = if slug.is_empty() { "meeting" } else { slug };
    format!("{}-{slug}-{key}.md", day.format("%Y-%m-%d"))
}

/// The key a notes file name ends with, if it is one of ours.
fn key_of(name: &str) -> Option<&str> {
    let stem = name.strip_suffix(".md")?;
    let key = stem.rsplit('-').next()?;
    (key.len() == KEY_LEN && key.chars().all(|c| c.is_ascii_hexdigit())).then_some(key)
}

/// The keys of every meeting with notes in `dir`.
pub fn scan(dir: &Path) -> HashSet<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return HashSet::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| key_of(&e.file_name().to_string_lossy()).map(str::to_string))
        .collect()
}

/// The notes file for `key` in `dir`, if there is one.
pub fn find(dir: &Path, key: &str) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| key_of(&e.file_name().to_string_lossy()) == Some(key))
        .map(|e| e.path())
        .collect();
    found.sort();
    found.into_iter().next()
}

/// The file to edit for `key`: the one there is, else a new `file_name`
/// holding `template` (private to you, like the folder). `true` if new.
pub fn prepare(
    dir: &Path,
    key: &str,
    file_name: &str,
    template: &str,
) -> std::io::Result<(PathBuf, bool)> {
    if let Some(path) = find(dir, key) {
        return Ok((path, false));
    }
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(dir)?;
    let path = dir.join(file_name);
    crate::auth::write_private(&path, template.as_bytes())?;
    Ok((path, true))
}

/// After editing: a new file you left as it was is removed again, so
/// opening notes by mistake leaves nothing behind. `true` if it was kept.
pub fn keep_if_written(path: &Path, created: bool, template: &str) -> bool {
    if created && std::fs::read_to_string(path).is_ok_and(|t| t == template) {
        let _ = std::fs::remove_file(path);
        return false;
    }
    path.exists()
}

/// What a new notes file starts with. Event text is someone else's, so
/// control characters are taken out (`links::printable`).
pub fn template(title: &str, when: &str, people: &[String], call: Option<&str>) -> String {
    let clean = crate::links::printable;
    let mut t = format!("# {}\n\n{}\n", clean(title), clean(when));
    if !people.is_empty() {
        let names: Vec<String> = people.iter().map(|p| clean(p)).collect();
        t.push_str(&format!("With: {}\n", names.join(", ")));
    }
    if let Some(c) = call {
        t.push_str(&format!("Call: {}\n", clean(c)));
    }
    t.push_str("\n## Notes\n\n\n## Action items\n\n- [ ] \n");
    t
}

/// Your editor: `$VISUAL`, else `$EDITOR`, else the first of nano, vim and
/// vi that is installed. The program and its own arguments.
pub fn editor() -> Option<(String, Vec<String>)> {
    let chosen = ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.trim().is_empty());
    if let Some(cmd) = chosen {
        let mut parts = cmd.split_whitespace().map(str::to_string);
        let program = parts.next()?;
        return Some((program, parts.collect()));
    }
    let path = std::env::var_os("PATH")?;
    ["nano", "vim", "vi"]
        .iter()
        .find(|p| std::env::split_paths(&path).any(|d| d.join(p).is_file()))
        .map(|p| (p.to_string(), Vec::new()))
}

/// Open `path` in the editor and wait for it to close. The terminal must
/// be handed back to the editor first (TCALI leaves its screen).
pub fn edit(path: &Path) -> Result<(), String> {
    let (program, args) = editor().ok_or("no editor found: set $EDITOR (e.g. nano)")?;
    let status = Command::new(&program)
        .args(&args)
        .arg(path)
        .status()
        .map_err(|e| format!("could not start {program}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{program} stopped with an error"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 2, 3).unwrap()
    }

    #[test]
    fn names_stay_inside_the_folder() {
        let k = key("abc123_20260203T053000Z");
        assert_eq!(k.len(), KEY_LEN);
        assert_eq!(
            file_name(d(), "Design review: Q1 / onboarding", &k),
            format!("2026-02-03-design-review-q1-onboarding-{k}.md")
        );
        assert_eq!(
            file_name(d(), "../../.ssh/authorized_keys", &k),
            format!("2026-02-03-ssh-authorized-keys-{k}.md")
        );
        assert_eq!(
            file_name(d(), "!!!", &k),
            format!("2026-02-03-meeting-{k}.md")
        );
        assert_eq!(
            file_name(d(), "Café Ölçü", &k),
            format!("2026-02-03-café-ölçü-{k}.md")
        );
        let long = file_name(d(), &"word ".repeat(30), &k);
        assert!(long.len() < 80, "{long}");
        // Each occurrence of a series has its own notes.
        assert_ne!(key("s_20260203T053000Z"), key("s_20260210T053000Z"));
    }

    #[test]
    fn notes_are_found_by_key_even_after_a_rename() {
        let dir = std::env::temp_dir().join(format!("tcali-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let k = key("ev1");
        let t = template("Design review", "Tue 03 Feb 2026, 11:00 – 12:00", &[], None);
        let (path, created) = prepare(&dir, &k, &file_name(d(), "Design review", &k), &t).unwrap();
        assert!(created);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(&dir), 0o700);
        }
        // The meeting was renamed: the same file is found.
        let (again, created) = prepare(&dir, &k, &file_name(d(), "Renamed", &k), &t).unwrap();
        assert_eq!((again.clone(), created), (path.clone(), false));
        assert_eq!(scan(&dir), HashSet::from([k.clone()]));
        // Left as it was: removed again.
        assert!(!keep_if_written(&path, true, &t));
        assert!(scan(&dir).is_empty());
        // Written in: kept.
        let (path, _) = prepare(&dir, &k, &file_name(d(), "Design review", &k), &t).unwrap();
        std::fs::write(&path, format!("{t}Ship on Friday.\n")).unwrap();
        assert!(keep_if_written(&path, true, &t));
        // Other files in the folder are not notes.
        std::fs::write(dir.join("todo.md"), "x").unwrap();
        assert_eq!(scan(&dir), HashSet::from([k]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_template_is_plain_text() {
        let t = template(
            "Sync\x1b[2J",
            "Tue 03 Feb 2026, 11:00 – 12:00",
            &["Priya Sharma".into(), "Sam\x07 Patel".into()],
            Some("https://meet.google.com/abc-defg-hij"),
        );
        assert!(!t.chars().any(|c| c.is_control() && c != '\n'), "{t:?}");
        assert!(t.starts_with("# Sync[2J\n\nTue 03 Feb 2026, 11:00 – 12:00\n"));
        assert!(t.contains("With: Priya Sharma, Sam Patel\n"));
        assert!(t.contains("Call: https://meet.google.com/abc-defg-hij\n"));
        assert!(t.contains("## Notes"));
    }
}
