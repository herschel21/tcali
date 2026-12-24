//! Entry point: run the TCALI TUI.

use std::sync::mpsc::Sender;
use std::time::Duration;

use chrono::Local;
use ratatui::crossterm::event::{self, Event, KeyEventKind};

use tcali::app::{App, Effect, Job, JobResult};
use tcali::auth::{Paths, auth_state, load_calendar_prefs, save_calendar_prefs};
use tcali::calendar::GoogleCalendar;
use tcali::{cache, settings, system, ui, worker};

fn main() -> std::io::Result<()> {
    if std::env::args().any(|a| a == "--version" || a == "-V") {
        println!("tcali {}", tcali::VERSION);
        return Ok(());
    }
    let Some((paths, left_behind)) = Paths::locate() else {
        eprintln!("No home folder: set TCALI_DIR to the folder for TCALI's files.");
        std::process::exit(1);
    };
    if std::env::args().any(|a| a == "--dir") {
        println!("{}", paths.dir.display());
        return Ok(());
    }
    if let Err(e) = paths.create_dir() {
        eprintln!(
            "Could not create the app folder {}: {e}",
            paths.dir.display()
        );
    }
    let permissions = paths.tighten();
    let app_dir = paths.dir.clone();

    let worker_paths = paths.clone();
    let (jobs, results) = worker::spawn(move |progress: Sender<JobResult>| {
        GoogleCalendar::new(
            worker_paths,
            Box::new(move |msg: &str| {
                let _ = progress.send(JobResult::Progress(msg.to_string()));
            }),
        )
    });

    let mut terminal = ratatui::init();
    // ratatui::init's hook restores the terminal on a panic; stay silent for
    // worker panics, which the worker reports in the status bar instead.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().name() != Some(worker::WORKER_THREAD) {
            default_hook(info);
        }
    }));

    let prefs_path = paths.calendar_prefs.clone();
    let cache_path = paths.cache.clone();
    let settings_path = paths.settings.clone();
    let mut app = App::new(
        Local::now().date_naive(),
        Box::new(move || auth_state(&paths)),
    );
    app.cal_prefs = load_calendar_prefs(&prefs_path);
    app.app_dir = match std::env::var_os("HOME") {
        Some(home) if !home.is_empty() => match app_dir.strip_prefix(&home) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => app_dir.display().to_string(),
        },
        _ => app_dir.display().to_string(),
    };
    let (user_settings, problems) = settings::load(&settings_path);
    app.apply_settings(&user_settings);
    let mut env_problem = None;
    if let Ok(v) = std::env::var("TCALI_REMIND_MINS") {
        match settings::parse_remind_minutes(&v) {
            Some(mins) => app.remind_mins = mins,
            None => {
                env_problem = Some(format!(
                    "TCALI_REMIND_MINS should be minutes, 0 to {} (ignored)",
                    settings::MAX_REMIND_MINUTES
                ))
            }
        }
    }
    if let Some(hours) = std::env::var("TCALI_WORK_HOURS")
        .ok()
        .and_then(|v| tcali::app::parse_work_hours(&v))
    {
        app.work_hours = hours;
    }
    app.tick(Local::now().naive_local());
    if let Some(saved) = cache::load(&cache_path) {
        app.load_cache(saved);
    }
    app.refresh();
    if let Some(first) = problems.first() {
        let more = match problems.len() {
            1 => String::new(),
            n => format!(" (and {} more)", n - 1),
        };
        app.notice = Some(format!("settings.toml {first}{more}"));
    } else if let Some(problem) = env_problem {
        app.notice = Some(problem);
    } else if let Some(warning) = permissions {
        app.notice = Some(format!("Private files: {warning}"));
    } else if let Some(old) = left_behind {
        app.notice = Some(tcali::auth::left_behind_notice(&old, &app_dir));
    }
    let notes_dir = app_dir.join("notes");
    app.notes = tcali::notes::scan(&notes_dir);
    let result = run(
        &mut terminal,
        &mut app,
        &jobs,
        &results,
        &Files {
            prefs: &prefs_path,
            cache: &cache_path,
            settings: &settings_path,
            notes: &notes_dir,
        },
    );
    ratatui::restore();
    result
}

/// The files the main loop writes to.
struct Files<'a> {
    prefs: &'a std::path::Path,
    cache: &'a std::path::Path,
    settings: &'a std::path::Path,
    notes: &'a std::path::Path,
}

fn run(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    jobs: &Sender<Job>,
    results: &std::sync::mpsc::Receiver<JobResult>,
    files: &Files,
) -> std::io::Result<()> {
    let (prefs_path, cache_path, settings_path, notes_dir) =
        (files.prefs, files.cache, files.settings, files.notes);
    let env = |k| std::env::var(k).ok();
    let only_256 =
        ui::only_256_colours(env("TERM_PROGRAM").as_deref(), env("COLORTERM").as_deref());
    while !app.quit {
        app.tick(Local::now().naive_local());
        for job in app.take_jobs() {
            if jobs.send(job).is_err() {
                app.set_status("The API worker stopped; restart TCALI.", true);
            }
        }
        for effect in app.take_effects() {
            match effect {
                Effect::OpenUrl(url) => {
                    if !system::open_url(&url) {
                        app.set_status(format!("Could not open a browser. Link: {url}"), true);
                    }
                }
                Effect::Notify { title, body } => {
                    system::notify(&title, &body);
                }
                Effect::SaveCalendarPrefs(prefs) => {
                    if let Err(e) = save_calendar_prefs(prefs_path, &prefs) {
                        app.set_status(format!("Could not save calendar choices: {e}"), true);
                    }
                }
                Effect::EditNotes {
                    key,
                    file_name,
                    template,
                } => {
                    use tcali::notes;
                    match notes::prepare(notes_dir, &key, &file_name, &template) {
                        Err(e) => {
                            app.set_status(format!("Could not create the notes file: {e}"), true)
                        }
                        Ok((path, created)) => {
                            // The editor gets the terminal, then TCALI takes it back.
                            ratatui::restore();
                            let edited = notes::edit(&path);
                            *terminal = ratatui::init();
                            // Wipe what the editor left. Not terminal.clear(): it
                            // asks the terminal for its cursor, and an
                            // unanswered question would end TCALI here.
                            let _ = ratatui::crossterm::execute!(
                                std::io::stdout(),
                                ratatui::crossterm::terminal::Clear(
                                    ratatui::crossterm::terminal::ClearType::All
                                )
                            );
                            let kept = notes::keep_if_written(&path, created, &template);
                            app.notes = notes::scan(notes_dir);
                            let shown = format!(
                                "{}/notes/{}",
                                app.app_dir,
                                path.file_name().unwrap_or_default().to_string_lossy()
                            );
                            match edited {
                                Err(e) => app.set_status(format!("Notes: {e}"), true),
                                Ok(()) if kept => {
                                    app.set_status(format!("Notes saved: {shown}"), false)
                                }
                                Ok(()) => {
                                    app.set_status("No notes written, so none were kept.", false)
                                }
                            }
                        }
                    }
                }
                Effect::SaveGroup { name, emails } => {
                    if let Err(e) = settings::save_group(settings_path, &name, &emails) {
                        app.set_status(
                            format!("Could not save the group in settings.toml: {e}"),
                            true,
                        );
                    }
                }
                Effect::Copy(text) => {
                    let how = system::copy_to_clipboard(&text);
                    app.set_status(format!("Link copied to the {how}."), false);
                }
            }
        }
        while let Ok(r) = results.try_recv() {
            app.apply(r);
        }
        if let Some(saved) = app.take_cache()
            && let Err(e) = cache::save(cache_path, &saved)
        {
            app.set_status(format!("Could not save the offline copy: {e}"), true);
        }
        terminal.draw(|f| {
            ui::draw(f, app);
            if only_256 {
                ui::to_256_colours(f.buffer_mut());
            }
        })?;
        if event::poll(Duration::from_millis(100))?
            && let Event::Key(key) = event::read()?
            && key.kind != KeyEventKind::Release
        {
            app.handle_key(key);
        }
    }
    Ok(())
}
