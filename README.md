# TCALI

A keyboard-driven terminal UI for Google Calendar, written in Rust
([ratatui](https://ratatui.rs)). It shows one day at a time, like Google
Calendar's day view, with a mini month calendar and a 7-day week strip.

```
╭───────────────────────╮ TODAY · Tue, 2026-02-03
│     February 2026     │ ALL-DAY
│                       │   ALL DAY  Holiday
│ Mo Tu We Th Fr Sa Su  │ TIMED
│                    1  │   09:00 – 10:00  Team Meeting
│  2  3· 4  5  6  7  8  │   14:00 – 15:00  Project Review
╰───────────────────────╯
   MON 2    TUE 3·   WED 4  …
```

The **user guide** for people using TCALI, from creating the Google sign-in
key to every feature, is
[docs/manual/tcali-manual.pdf](docs/manual/tcali-manual.pdf) (source:
`tcali-manual.tex`; rebuild with `latexmk -lualatex tcali-manual.tex` in
that folder).

## Setup

1. In Google Cloud Console, create an **OAuth client ID** of type *Desktop
   app* with the Google Calendar API enabled, and download it as
   `credentials.json` into this folder (the project root).
2. Build and run:

   ```sh
   cargo run --release
   ```

   On first launch a browser opens for Google sign-in; the token is saved as
   `token.json` (owner-readable only). Both files are gitignored. A
   `token.json` written by the old Python TCALI is reused as-is.

To keep the two files elsewhere, set `TCALI_DIR=/path/to/dir`.

## Keys

| Key | Action |
|---|---|
| `j` / `k` (`↓` / `↑`) | next / previous event on the day |
| `Enter` (or `v`) | event details: time, call link, dial-in, location, description, links |
| `o` | join the selected event's call (Meet, Zoom, Teams, Webex…) in the browser |
| `J` | join the call that's on now or starts within 10 minutes, from any day |
| `[` / `]` | previous / next day |
| `h` / `l` (`←` / `→`) | previous / next week |
| `PgUp` / `PgDn` | previous / next month in the mini calendar |
| `t` (or `g`) | today |
| `A` | agenda: the next two weeks in one list (`A` again: back to one day) |
| `f` | free time: open gaps in your working hours; `Enter` books one |
| `Tab` | mini calendar grid (`hjkl` move, `Enter` opens the day) → week strip (`h`/`l`) → back |
| `Esc` / `Shift-Tab` | back to the event list |
| `n` / `e` / `d` | new / edit / delete event |
| `a` | quick add in plain English: `Lunch with Sam tomorrow 1pm` (parsed by Google) |
| `/` | search titles, places, notes and guests, a year back and ahead |
| `c` | calendars: show / hide each of your calendars |
| `r` | refresh |
| `?` | full key reference |
| `q` (or `Ctrl-C`) | quit |

Events with a call show a `▶ Meet` / `▶ Zoom` / … tag. The call link comes
from the event's Google Meet / conferencing data, or a known meeting URL
pasted into the location or description. In the details panel: `o` joins,
`y` copies the link (clipboard tool, or the terminal via OSC 52), `w` opens
the event in Google Calendar, `e` / `d` edit / delete, `j` / `k` scroll,
`Esc` closes. On an invitation, `a` / `m` / `x` answer it: accept, maybe or
decline (only your own answer changes; for a recurring event, just that
occurrence).

Event form: a new event starts at the next half hour when it's for today
(at 15:20 → 15:30–16:30), or at the start of your working hours on any
other day; it's an hour long. The fields go title, start, end, then the
switches. Tabbing into Start or End selects the time, so typing `3pm` or
`+30m` replaces it (`←` / `→` edit it in place instead; `[` / `]` move it by
15 minutes). `Tab` / `Shift-Tab` between fields, `Space` or `a` toggles all-day
(on the switch), `m` adds a Google Meet link (an existing call is kept),
`←` / `→` picks the calendar for a new event and, on the Repeat line, how
it repeats (daily, every weekday, weekly, monthly, annually). Guests are
picked by name: type part of one (`pri`) and a list shows matching people
from your events, most-met first, plus any `[groups]` from the settings and
a guess on your own domain (`ravi` → `ravi@yourcompany.com`, never for
gmail.com and the like). `↑` / `↓` choose, `Tab` or `Enter` adds, `Esc`
hides the list; `Backspace` at the start removes the last person. A full
email address works too (a comma or space after it adds it). "Email guests" (on by default for a new
event, and for an edit once the guest list changes) sends Google's
invitations / updates. `Enter` or `Ctrl-S` saves, `Esc` cancels. Delete
confirm: `y` deletes, `n` / `Esc` cancels.

Times can be typed loosely; the line above each field shows how it was read
(`→ Thu 05 Feb 2026, 14:30`):

| Field | Examples |
|---|---|
| Start | `14:30` · `2pm` · `2:30pm` · `noon` · `tomorrow 9am` · `fri 3pm` · `5 feb 10:00` · `2026-02-05 14:30` |
| End | any of those, or a length: `+30m` · `+1h` · `+1h30m` · `+1.5h` · `+90`; a time before the start means the next day |
| All-day | `fri` · `5 feb` · `2026-02-05`; end `+3d` = three days long |

Changing the start moves the end with it (the length stays the same), and
`[` / `]` move the focused time by 15 minutes (all-day: a day).

## Calendars

TCALI shows all your calendars that are ticked in Google Calendar's own
list (your main one, other calendars you own, shared and subscribed ones),
each row with its calendar's colour (or the event's colour, if it has one).
`c` opens the list: `Space` shows or hides a calendar. The choice is saved in
`calendars.json` next to `token.json` (gitignored) and does not change
Google Calendar itself.

- An event on several of your calendars is listed once.
- Read-only calendars (holidays, a colleague's shared calendar) can't be
  edited or deleted from.
- Reminders, `J` and the now/next line only use calendars you own, so a
  colleague's calendar you are watching never pings you.

Today's list marks the current time (`── now 10:30 ──`), dims events that
are over and flags the one in progress with `●`. When no message is showing,
the status bar says what's on now and next (`Now: Review until 11:00 · Next:
Client at 11:00 (in 30 min) — J joins Meet`).

About 5 minutes before each timed event you get a desktop notification
(`notify-send` on Linux, Notification Center on macOS). Set
`TCALI_REMIND_MINS=10` to change the lead time, or `0` to turn reminders off.
Events you declined are struck through and skipped by `J`, reminders and the
now/next line. Multi-day events appear on every day they cover.

Events load a month at a time around the day you're viewing (plus the
current month), fetching more as you move, and refresh quietly every 5
minutes.

## Search

`/` opens search: type a word and press `Enter`. Google matches titles,
places, notes and guests across your shown calendars, from a year ago to a
year ahead. Results are in date order, starting on the first upcoming one
(past ones are dimmed above a `today` line); a repeating event is listed
once, as its next occurrence. `↑` / `↓` choose and `Enter` opens the event's
day with it selected; `/` again brings the last search back.

## Agenda and free time

`A` switches the right pane to an agenda: every event of the two weeks from
the open day, under a heading per day (empty days are skipped). `j` / `k`
move across days, `[` / `]` and `h` / `l` move the window, and `A` again
opens the selected event's day.

`f` lists the gaps in your working hours (Mon–Fri, 09:00–18:00) over the
next two weeks — from now, or from the open day if it is later. `←` / `→`
set the length you need (15 min to 3 h); `Enter` opens the new-event form
on that gap. Only your own calendars count; events you declined, events
marked "Free" and all-day events don't block time. Set
`TCALI_WORK_HOURS=8-17` (or `work_hours` in settings) for other hours.

To find a time **with other people**, press `Tab` in the finder, add them
by name (as for guests) or email, and `Enter`: Google's free/busy check adds
their busy times, so only gaps that suit everyone are left. People whose
calendars you can't see (outside your organization, or not shared) are
named, and don't count. Booking a gap puts them in the new event's guests.

## Offline copy

After each complete refresh TCALI saves the calendars and events it loaded
to `cache.json` (owner-only, next to `token.json`, gitignored). The next
start shows them at once while it refreshes, and if the network or sign-in
fails they stay on screen, with "saved copy from …" at the top right. Delete
the file any time; it is rebuilt.

## Settings

Optional: create `settings.toml` next to `token.json` (gitignored). Every
line is optional:

```toml
work_hours = "9-18"      # the free-time finder's working hours
remind_minutes = 5       # desktop reminder lead time (0 = off)
agenda_days = 14         # days the agenda (A) lists, 1–62
start_in_agenda = false  # open in the agenda instead of the day view
meet_by_default = false  # new events start with Google Meet ticked

# Groups you can add by name, as guests or in free time ("design" adds both)
[groups]
design = "priya@example.com, sam@example.com"
```

A line TCALI can't use is named at the top of the screen at start
(it stays until you press a key); the rest still apply. The environment
variables `TCALI_REMIND_MINS` and `TCALI_WORK_HOURS` win over the file.

## Repeating events

Repeating events are marked `↻`. `e`, `d` and the RSVP keys ask which
occurrences you mean, like Google Calendar:

- **Edit:** *This event* or *All events*. Editing all events changes the
  series' title, notes, guests and time of day; the series keeps its days
  (to move it to another weekday, use Google Calendar — `w` in details).
- **Delete:** *This event*, *This and following events* (the series ends
  before this one) or *All events*.
- **Answer an invitation:** *This event* or *All events*.

New events (and one-off events you edit) can be made to repeat from the
form's Repeat line.

## Legacy CLI

`cargo run --bin tcali-cli` is the original menu-driven CLI (list, create,
delete), sharing the same credentials.

## Development

```sh
cargo test            # offline, no Google access (see below)
cargo clippy --all-targets
```

- `tests/app/`: the whole app against a fake backend, with a fixed
  "today" so results never depend on the date or timezone.
- `tests/google_api.rs`: the real API client against a local mock of the
  Google Calendar API (real HTTP on 127.0.0.1): URLs and escaping, headers,
  bodies, paging, token refresh, and errors. The mock is strict where Google
  is: a stale token gets 401, a bodiless POST without `Content-Length` gets
  411, an out-of-date `If-Match` gets 412.

Testing against a real calendar is done by hand: see
[docs/google-calendar-manual-test.md](docs/google-calendar-manual-test.md).
