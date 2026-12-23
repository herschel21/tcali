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
    let result = run(
        &mut terminal,
        &mut app,
        &jobs,
        &results,
        &prefs_path,
        &cache_path,
        &settings_path,
    );
    ratatui::restore();
    result
}

fn run(
    terminal: &mut ratatui::DefaultTerminal,
    app: &mut App,
    jobs: &Sender<Job>,
    results: &std::sync::mpsc::Receiver<JobResult>,
    prefs_path: &std::path::Path,
    cache_path: &std::path::Path,
    settings_path: &std::path::Path,
) -> std::io::Result<()> {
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
