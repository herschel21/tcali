//! The original menu-driven CLI (port of the legacy `calendar_cli.py`),
//! sharing TCALI's auth and API code.

use std::io::{self, BufRead, Write};

use tcali::auth::Paths;
use tcali::calendar::{CalendarBackend, GoogleCalendar};
use tcali::model::{EventPayload, parse_event_time};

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
        Err(e) => println!("Failed to list events: {e}"),
        Ok(events) if events.is_empty() => println!("\nNo upcoming events.\n"),
        Ok(events) => {
            println!("\nUpcoming events:");
            println!("{}", "-".repeat(60));
            for ev in events {
                let call = tcali::links::meeting_link(&ev);
                let start = ev.start.date_time.or(ev.start.date).unwrap_or_default();
                println!("{}", ev.id);
                println!("  {}", ev.summary.unwrap_or_else(|| "(No title)".into()));
                println!("  {start}");
                if let Some(m) = call {
                    println!("  {}: {}", m.label, m.url);
                }
                println!();
            }
        }
    }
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
            println!("ID:  {}", created.id);
            println!("Link: {}", created.html_link.unwrap_or_default());
        }
        Err(e) => println!("Failed to create event: {e}"),
    }
    Ok(())
}

fn delete_event(cal: &mut GoogleCalendar) -> io::Result<()> {
    let id = prompt("Event ID: ")?;
    match cal.delete_event("primary", id.trim()) {
        Ok(()) => println!("Event deleted successfully."),
        Err(e) => println!("Failed to delete event: {e}"),
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let (paths, move_to) = Paths::locate();
    if let Some(to) = move_to {
        println!(
            "Note: your TCALI files are in the old folder {}. Move them to {}.",
            paths.dir.display(),
            to.display()
        );
    }
    if let Err(e) = paths.create_dir() {
        println!(
            "Could not create the app folder {}: {e}",
            paths.dir.display()
        );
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
