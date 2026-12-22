//! TCALI — a terminal UI for Google Calendar.
//!
//! * [`model`]    – event data + pure parse/format helpers
//! * [`links`]    – meeting/web links inside an event
//! * [`auth`]     – token.json / credentials.json, OAuth sign-in
//! * [`calendar`] – Google Calendar v3 client behind [`calendar::CalendarBackend`]
//! * [`app`]      – state machine: keys in, jobs out, results in
//! * [`worker`]   – the single background thread that runs API jobs
//! * [`ui`]       – ratatui rendering
//! * [`system`]   – open a URL, copy to the clipboard
//! * [`settings`] – settings.toml
//! * [`cache`]    – the saved copy of the last-loaded events

pub mod app;
pub mod auth;
pub mod cache;
pub mod calendar;
pub mod links;
pub mod model;
pub mod settings;
pub mod system;
pub mod ui;
pub mod when;
pub mod worker;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
