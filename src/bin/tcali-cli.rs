//! The original menu-driven CLI (port of the legacy `calendar_cli.py`),
//! sharing TCALI's auth and API code.

use std::io::{self, BufRead, Write};

use tcali::auth::Paths;
use tcali::calendar::{CalendarBackend, GoogleCalendar};
use tcali::links::printable;
use tcali::model::{Event, EventPayload, parse_event_time};

fn prompt(text: &str) -> io::Result<String> {
    print!("{text}");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line)? == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "end of input"));
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn list_events(cal: &mut GoogleCalendar) {
    let now = chrono::Utc::now();
    let next_year = now + chrono::Duration::days(365);
    match cal
        .list_range("primary", now, next_year)
        .map(|evs| evs.into_iter().take(10).collect::<Vec<_>>())
    {
        Err(e) => println!("Failed to list events: {}", printable(&e.to_string())),
        Ok(events) if events.is_empty() => println!("\nNo upcoming events.\n"),
        Ok(events) => {
            println!("\nUpcoming events:");
            println!("{}", "-".repeat(60));
            for ev in &events {
                println!("{}", describe(ev));
            }
        }
    }
}

/// One event for the list. Everything in it comes from the invite (anyone
/// can send you one), so each piece goes through [`printable`]: no escape
/// sequences reach the terminal.
fn describe(ev: &Event) -> String {
    let start = ev.start.date_time.as_ref().or(ev.start.date.as_ref());
    let mut out = format!(
        "{}\n  {}\n  {}\n",
        printable(&ev.id),
        printable(ev.summary.as_deref().unwrap_or("(No title)")),
        printable(start.map_or("", String::as_str)),
    );
    if let Some(m) = tcali::links::meeting_link(ev) {
        out.push_str(&format!(
            "  {}: {}\n",
            printable(&m.label),
            printable(&m.url)
        ));
    }
    out
}

fn create_event(cal: &mut GoogleCalendar) -> io::Result<()> {
    let title = prompt("Event title: ")?;
    let start = prompt("Start time (YYYY-MM-DD HH:MM): ")?;
    let end = prompt("End time   (YYYY-MM-DD HH:MM): ")?;
    let (Some(start), Some(end)) = (
        parse_event_time(&start, false),
        parse_event_time(&end, false),
    ) else {
        println!("Invalid time — use YYYY-MM-DD HH:MM.");
        return Ok(());
    };
    let payload = EventPayload {
        title,
        start,
        end,
        description: String::new(),
        all_day: false,
        add_meet: false,
        calendar: "primary".into(),
        ..Default::default()
    };
    match cal.create_event(&payload) {
        Ok(created) => {
            println!("\nEvent created successfully!");
            println!("ID:  {}", printable(&created.id));
            println!(
                "Link: {}",
                printable(&created.html_link.unwrap_or_default())
            );
        }
        Err(e) => println!("Failed to create event: {}", printable(&e.to_string())),
    }
    Ok(())
}

fn delete_event(cal: &mut GoogleCalendar) -> io::Result<()> {
    let id = prompt("Event ID: ")?;
    match cal.delete_event("primary", id.trim()) {
        Ok(()) => println!("Event deleted successfully."),
        Err(e) => println!("Failed to delete event: {}", printable(&e.to_string())),
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let Some((paths, left_behind)) = Paths::locate() else {
        eprintln!("No home folder: set TCALI_DIR to the folder for TCALI's files.");
        std::process::exit(1);
    };
    if let Some(old) = left_behind {
        println!(
            "Note: {}",
            tcali::auth::left_behind_notice(&old, &paths.dir)
        );
    }
    if let Err(e) = paths.create_dir() {
        println!(
            "Could not create the app folder {}: {e}",
            paths.dir.display()
        );
    }
    if let Some(warning) = paths.tighten() {
        println!("Note: {warning}");
    }
    let mut cal = GoogleCalendar::new(paths, Box::new(|m: &str| println!("{m}")));
    loop {
        println!(
            "
==============================
      Google Calendar CLI
==============================

1. List upcoming events
2. Create event
3. Delete event
4. Exit
"
        );
        let choice = match prompt("Select: ") {
            Ok(c) => c,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        };
        match choice.trim() {
            "1" => list_events(&mut cal),
            "2" => create_event(&mut cal)?,
            "3" => delete_event(&mut cal)?,
            "4" => {
                println!("Bye!");
                break;
            }
            _ => println!("Invalid option."),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tcali::model::{ConferenceData, EntryPoint, EventTime};

    #[test]
    fn invite_text_cannot_drive_the_terminal() {
        let ev = Event {
            id: "abc\x1b[2J".into(),
            summary: Some("\x1b]52;c;ZXZpbA==\x07Standup\x1b]0;pwned\x07".into()),
            start: EventTime {
                date_time: Some("2026-03-01T09:00:00+05:30\x1b[8m".into()),
                ..Default::default()
            },
            conference_data: Some(ConferenceData {
                entry_points: vec![EntryPoint {
                    kind: "video".into(),
                    uri: "https://meet.google.com/abc\x1b[8m".into(),
                    ..Default::default()
                }],
                solution: None,
            }),
            ..Default::default()
        };
        let out = describe(&ev);
        assert!(!out.chars().any(|c| c.is_control() && c != '\n'), "{out:?}");
        assert!(out.contains("Standup") && out.contains("Meet: https://meet.google.com/abc"));
    }
}
