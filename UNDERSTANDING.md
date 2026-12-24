# TCALI — Understanding Document

Internal working reference for the agent. NOT user-facing.
Current as of the Rust port (2026-12-22). The Python/Textual version this
replaced is in git history (last Python commit: `0154fe9`).

## What it is

Keyboard-only TUI for Google Calendar in Rust: `ratatui 0.30` (crossterm
backend, used via the `ratatui::crossterm` re-export — do not add a separate
`crossterm` dependency, the versions must match), `reqwest 0.13` blocking +
rustls, `chrono`, `serde_json`. OAuth is implemented by hand in `auth.rs`
(loopback redirect + PKCE), not by a crate.

- Build/run: `cargo run --release` (TUI), `cargo run --bin tcali-cli` (legacy CLI).
- Tests: `cargo test` (~0.3 s, fully offline). `cargo clippy --all-targets` is clean.
- CI (`.github/workflows/ci.yml`, GitHub only, i.e. the `public` mirror):
  lint (fmt + clippy `-D warnings`), tests on ubuntu and on macos-latest
  (Apple silicon; clippy there too, for the macOS-only code) with
  TZ ∈ {UTC, Asia/Kolkata, America/Los_Angeles, Pacific/Kiritimati}, and
  MSRV 1.88 (`rust-version` in Cargo.toml; keep the two in step). Status:
  `https://api.github.com/repos/herschel21/tcali/actions/runs` (public).
- Workflow rules: every action is pinned to a commit SHA with the release
  in a comment (to update: `git ls-remote --tags <action repo>`, take the
  tag's commit, `^{}` for annotated tags); `dtolnay/rust-toolchain` is
  pinned to a master commit and always given `toolchain:`; checkouts set
  `persist-credentials: false`. `audit.yml` runs `cargo audit` on push,
  PRs and every Monday (warnings don't fail it; on 2026-12-23 the only ones
  were chrono and chrono-tz "unmaintained"). No Dependabot: its PRs would
  land on GitHub only and break the origin-first mirror flow.
- Releases (`.github/workflows/release.yml`): pushing tag `vX.Y.Z` to
  GitHub checks the tag against `version` in Cargo.toml and that
  `docs/releases/vX.Y.Z.md` exists, then tests on ubuntu, builds
  `tcali-linux-x86_64.tar.gz` (static musl: needs `musl-tools`, with
  `CC_x86_64_unknown_linux_musl=musl-gcc` for aws-lc-sys) and, on
  macos-latest, `tcali-macos-arm64.tar.gz` (Apple silicon; unsigned, so
  it runs when fetched with curl, but a browser download is quarantined by
  Gatekeeper); each holds `tcali` and `tcali-cli`. Then it runs
  `gh release create` with SHA256SUMS.txt and the notes file. The release
  jobs use no cache, run `cargo audit` before testing, and attest build
  provenance for the archives (`gh attestation verify FILE -R
  herschel21/tcali`). Started by
  hand (workflow_dispatch), it's a dry run: everything but publishing; the
  archives are artifacts of the run. To release: on a branch
  `release/X.Y.Z`, bump the version in Cargo.toml and `\tcaliversion` in
  the manual, write `docs/releases/vX.Y.Z.md`, open a PR and merge it,
  sync `public` and main, run the dry run, then push the tag: GitHub gets
  `git push github <public sha>:refs/tags/vX.Y.Z` (a lightweight tag, so no
  tagger name or email); origin gets the same name on main's commit.
- The app folder (`credentials.json`, `token.json`, `calendars.json`,
  `settings.toml`, `cache.json`) is `auth::choose_dir`: `$TCALI_DIR`, else
  `standard_dir()` (`$XDG_CONFIG_HOME|~/.config/tcali`; Windows
  `%APPDATA%\tcali`); no home and no `TCALI_DIR` → exit with a message.
  The crate root (`env!("CARGO_MANIFEST_DIR")`, where versions ≤ 0.3 kept
  the files) is **never read** (secrets don't belong in a source tree); if
  the files are still there and not in the standard folder, a notice says
  where to move them. `Paths::create_dir` makes the folder 0700 at start;
  `Paths::tighten` makes the private files 0600 and warns if the folder is
  open to others. `tcali --dir` prints it. The maintainer's real token lives
  in `~/.config/tcali`, so **never** run the binary without `TCALI_DIR`
  (it would use the real token).
- Scopes (`auth::SCOPES`): `calendar.events`, `calendar.calendarlist.readonly`,
  `calendar.freebusy`, `calendar.events.freebusy`, checked against each
  method's scope list in Google's reference (calendarList.list, events.*,
  freeBusy.query). Not `…/calendar` (ACLs, deleting calendars). Old tokens
  with `…/calendar` keep working; the scopes Google grants are saved in
  `token.json`. A new API call needs its scope checked first.
- Security rules: OAuth endpoints are pinned to
  Google's (`GOOGLE_AUTH_URIS` / `GOOGLE_TOKEN_URIS`; whatever
  `credentials.json` / `token.json` say; tests override the token server
  with `GoogleCalendar::with_token_server`); the OAuth callback ignores any
  request without our `state`; every file TCALI writes goes through
  `auth::write_private` (0600, random `O_EXCL` temp, rename); event text
  printed outside ratatui goes through `links::printable`; notification
  bodies are markup-escaped in `system::notify_args`, and on macOS
  (`system::mac_notify_args`) the AppleScript is fixed and the event text
  goes in only as its arguments, behind a plain `TCALI` argument so it is
  never read as an option; every frame ends
  with `ui::scrub`, which takes `links::is_invisible_control` characters
  (bidi overrides, zero-width, separators) out of the screen cells only
  (ratatui drops control characters but keeps these; event data is not
  changed, so RTL text round-trips to Google).
- Size limits (`calendar::MAX_REPLY_BYTES` 32 MB per API answer,
  `MAX_LIST_ITEMS` 25,000 events per calendar per load, 1 MB per token
  answer): read with `auth::read_body` (refused by `Content-Length` or as
  soon as the read passes the limit). Past a limit only that calendar's
  load fails. Tests shrink them with `GoogleCalendar::with_limits`.

## File map

```
Cargo.toml          # bins: tcali (default), tcali-cli
src/
├── lib.rs          # module list
├── main.rs         # terminal setup, worker spawn, event loop (100 ms poll)
├── model.rs        # Event/EventTime/ConferenceData/CalendarInfo (serde),
│                   #   EventPayload, Repeat, guests parsing, event_color
├── when.rs         # forgiving date/time entry for the form (pure)
├── settings.rs     # settings.toml (key = value subset of TOML) → Settings
├── cache.rs        # cache.json: last-loaded calendars + events (0600)
├── people.rs       # People index: attendees ranked, groups, domain guess
├── links.rs        # meeting_link (call URL + provider), phone_entries,
│                   #   other_links, extract_urls, plain_text (HTML descriptions)
├── system.rs       # open_url (http/https only), copy_to_clipboard, notify:
│                   #   Linux xdg-open/wl-copy|xclip|xsel/notify-send,
│                   #   macOS open/pbcopy/osascript
├── notes.rs        # meeting notes: key, file_name, scan/find, prepare,
│                   #   template, editor, edit (see "Meeting notes")
├── auth.rs         # Paths, Token (google-auth token.json format), auth_state,
│                   #   get_access_token (refresh / browser flow), save 0600,
│                   #   calendars.json (shown/hidden choices)
├── calendar.rs     # CalendarBackend trait, GoogleCalendar (base URL
│                   #   overridable for tests), event_body, rsvp_body,
│                   #   merge_attendees, cut_recurrence
├── app/            # App state machine (pure: no terminal, no network)
│   ├── mod.rs      #   App struct, Modal/Effect/Focus, calendars, views,
│   │               #   job queue + tick, status, cursor, navigation
│   ├── jobs.rs     #   Job / JobResult / execute, series_payload
│   ├── results.rs  #   App::apply (job results → state)
│   ├── loading.rs  #   refresh, month windows, merge, loads_finished
│   ├── keys.rs     #   handle_key + keys outside dialogs
│   ├── actions.rs  #   edit/delete/RSVP/join/quick add/reminders/details
│   ├── form.rs     #   FormState, FormField, validate, form keys, save
│   ├── series.rs   #   Scope chooser for repeating events
│   ├── search.rs   #   `/` search
│   ├── free.rs     #   `f` free time, with people (freeBusy)
│   ├── persist.rs  #   apply_settings, load_cache / take_cache
│   ├── pick.rs     #   people fields: suggestions, pick_key, my_email
│   ├── rows.rs     #   Row (an event as the list shows it), Phase
│   └── input.rs    #   TextInput, PeopleInput (chosen emails + typed text)
├── worker.rs       # single worker thread, catch_unwind → JobResult::Crashed
├── ui.rs           # ratatui drawing + pure view models (mini_cal_cells, …)
└── bin/tcali-cli.rs
tests/app/          # app-level tests against a fake backend
│   main.rs         #   the Fake backend + shared helpers (started, at, …)
│   *.rs            #   one file per area (form, calendars, search_series, …)
tests/google_api.rs # real client vs a local mock Google API (HTTP)
docs/google-calendar-manual-test.md   # USER-run live checklist
```

## Architecture

- **App is pure.** `App::handle_key(KeyEvent)` mutates state and pushes `Job`s
  into an outbox; it never does I/O. `main.rs` drains `take_jobs()` to the
  worker channel and feeds `JobResult`s back through `App::apply`.
- **One worker thread runs jobs strictly in order** → actions taken while a
  request is in flight are queued (status "Queued — …"), never dropped. This
  is the fix for the Python-era "save during list load was lost" bug: never
  add busy-drops. `in_flight` counts submitted-but-unanswered jobs;
  `JobResult::Progress` does not decrement it.
- **Calendars first.** `refresh()` (startup, `r`) submits
  `Job::LoadCalendars`; nothing else loads until the list is in
  (`ensure_window` iterates `shown_ids()`, empty before). List failure: Auth
  → stop; Api → fall back to `primary` only. `set_calendars` sorts primary,
  owner, writer, rest. Shown = `cal_prefs[id]` (TCALI's choice, saved via
  `Effect::SaveCalendarPrefs` to `calendars.json`) else Google's
  `selected`. Hiding is client-side only (`visible()` filters); showing
  triggers a fetch through `ensure_window`.
- **`visible()`** = rows of shown calendars, deduped by event id (the same
  meeting on yours and a team calendar) keeping the first calendar in list
  order. `view()`, `event_days()` use it; `my_rows()` = visible rows from
  `owner` calendars → `next_call`, `later_call`, `ambient`, reminders. A row
  is keyed by `(calendar, id)`; `attendees[].self` means *that calendar's*
  owner, so RSVP is only offered on the primary calendar's copy.
- **Loading is by calendar × month.** `needed_months()` = the open day's
  month ±1, the month the mini calendar shows, and the current month (for
  `J` / the ambient line). `ensure_window()` (after every key and
  `select_day`) fetches needed `(calendar, month)` pairs that are neither
  `loaded` nor `loading`, one `LoadRange{cal,from,to}` job per calendar and
  contiguous run. Results are merged per calendar (`merge`: replace that
  calendar's rows starting in the range + same ids), keeping the cursor on
  the same event id.
  `reload()` (on `r`, after save/delete, every `AUTO_REFRESH_SECS` while
  idle with no dialog open) forgets `loaded`, drops rows of months no longer
  needed, and re-fetches; rows stay on screen until replaced (no flicker).
  After a save, `reselect_after_load` selects the saved event once the
  loads land. A failed load leaves its months unloaded → retried on the
  next navigation.
- **Time:** `App::tick(now)` (each loop) advances `now`, rolls `today` at
  midnight, fades status (Info 5 s, Error 20 s, Busy until idle) and runs
  the auto-refresh. With no message the status bar shows `App::ambient()`.
  `Row::phase(now)` → Past / Ongoing / Upcoming (dimming, `●`, now line).
- **Multi-day:** `Row::day..=last_day` (`Event::last_day`: all-day end is
  exclusive; a timed end at exactly midnight belongs to the previous day).
  `view()` uses `covers(d)`; `time_on(d)` gives `22:00 →` / `→ 02:00` /
  `ALL DAY` (middle days → ALL-DAY section); `title_on(d)` adds `(day i/n)`
  for all-day spans and timed spans of 3+ days. `event_days()` marks every
  covered day (cap 366).
- **Reminders:** `tick` → `send_reminders()`: timed, not declined, start in
  `(now, now + remind_mins]`, once per `(id, start)` (survives reloads) →
  `Effect::Notify` + a status line. `remind_mins` from `remind_minutes` /
  `TCALI_REMIND_MINS` (default 5, 0 = off), both through
  `settings::parse_remind_minutes` (0–1440; a bad env value is ignored with
  a notice), and clamped to 1440 again in `send_reminders` (a huge value
  overflowed chrono and crashed the UI).
- **Declined** (`attendees[self].responseStatus == "declined"` →
  `Row::declined`): struck through; excluded from `next_call`,
  `later_call`, `ambient`, reminders.
- **Quick add** (`a` → `Modal::QuickAdd` → `Job::QuickAdd` →
  `events/quickAdd?text=`). After any create/update/quick-add the app opens
  the event's day and reselects **by id** (`reselect_after_load`).
- **RSVP** (details `a`/`m`/`x` → `Job::Respond` → `respond()`): GET the raw
  event, `rsvp_body` sets only `self`'s `responseStatus` in the raw
  attendees array (Google replaces arrays; unknown fields like `optional`
  round-trip), PATCH with `If-Match: etag` (412 → "changed meanwhile").
  Guards in `App::respond`: primary calendar, you're a guest, not organizer,
  not already that answer. No `sendUpdates` (Google's default).
- **Form dates** (`when.rs`): `parse_start`/`parse_end` with a `Ctx` (today,
  anchor day for bare times, time kept for bare days). Canonical
  `YYYY-MM-DD HH:MM` first, then words. `FormState::follow_start` moves a
  fixed end by the start's change (a `+1h` end follows by itself);
  `nudge` = `[`/`]` ±15 min (all-day ±1 day). Previews: `start_preview`,
  `end_preview` (with `length_text`).
- **Read-only calendars** (`reader`/`freeBusyReader`): `writable_selection`
  blocks edit/delete; free/busy-only events read "Busy". New events go to
  `FormState.calendars[calendar]` (writable only; fixed when editing —
  moving between calendars would need `events.move`). Saving into a hidden
  calendar shows it.
- **Agenda** (`A` → `App.agenda`): `view_days()` = `(day, row)` pairs for
  `AGENDA_DAYS` from `selected_day` (one day when off), built with
  `day_rows`; `view()` is its rows, so the cursor, `selected_row` and every
  action work unchanged. An event spanning days appears once per day
  (`selected_entry_day` says which). Leaving the agenda opens the selected
  entry's day. Rendering: `ui::agenda_lines` (`ListLine::DayHeader`).
- **Free time** (`f` → `Modal::Free(FreeState)`): `free_slots(mins)` is
  pure, computed from loaded rows at draw time: busy = `my_rows()` timed,
  not declined, not `transparency: transparent`; gaps within
  `work_hours` (`TCALI_WORK_HOURS`, `parse_work_hours`) on weekdays over
  `FREE_DAYS` from `free_from()` (now rounded up to the quarter hour, or
  the open day if later). While it is open `needed_months` adds the
  window's months. `Enter` → `FormState::new` prefilled with the gap.
- **Free time with people:** `FreeState.with` (Tab toggles `typing`) →
  `Job::FreeBusy{ids}` → `free_busy` (`POST /freeBusy`, ≤ 50 ids a call,
  `parse_free_busy`: `notFound` → "not shared with you") →
  `FreeState.others_busy` (local) / `unknown`, applied only if `looked_up`
  still matches. `free_slots_with(mins, others)` merges them into the busy
  list. Booking pre-fills the form's guests.
- **Settings:** `settings::load` → `App::apply_settings`, then env vars.
  Problems → `App.notice`, drawn on the Google line until the next key (a
  status message would be overwritten by the sign-in result at once).
- **Offline copy:** `main` loads `cache.json` → `App::load_cache` (calendars
  + rows, `cached_at` set, nothing marked loaded, so the refresh fetches all
  and `merge` replaces). `loads_finished` without `load_failed` clears
  `cached_at` and sets `cache_dirty`; `main` polls `take_cache()` and writes
  it with `auth::write_private` (0600, atomic). `load_failed` is reset by
  `refresh()` and the auto-refresh.
- **New event / time fields:** `App::new_event_start` (today → next :00/:30
  after `now`, other days → `work_hours.0`). Tab order is `FormField::ORDER`
  (Title, Start, End, switches, …); `step_focus` calls
  `TextInput::select_all` on Start/End, and a selected `TextInput` is
  replaced by the next char (cleared by Backspace/Delete; any other key just
  deselects). `nudge` keeps the selection.
- **People by name:** `FormState.guests` and `FreeState.with` are
  `PeopleInput { chosen, text, pick, hidden, sel, naming }`; `emails()` =
  chosen + any addresses typed in `text` (so pasting a list still works).
  `App.people` (`people::People`) is rebuilt by `rebuild_people` after
  `merge`, `populate_calendars`, `load_cache`, `apply_settings`, a saved
  group and the history arriving. It is built from `people::Meeting`s
  (id, day, guests: not self, resources or `*calendar.google.com`): the
  loaded rows, then `App.history` (each event id once); score =
  Σ 1/(1 + |days from today|/30); plus `[groups]` and a guess on
  `work_domain(my_email)` (none for public mail domains).
- **Guest history:** `load_people_history` (end of `loads_finished`, once a
  day, not after a failed load) queues `Job::LoadPeople` for your own
  calendars over `history_window(today)` (−365 d … +90 d). It goes straight
  into the outbox, **not** counted in `in_flight` (so `busy()` and the
  status line ignore it; `apply` doesn't decrement for `PeopleLoaded`).
  The backend's `list_guests` asks Google with
  `fields=nextPageToken,items(id,start,end,attendees(…))`. The result is
  `people::History { fetched, meetings }`, stored in `cache.json`
  (`Cache.people`, `#[serde(default)]`, so old caches still load). A
  failure is silent and retried the next day.
- **People field keys:** `pick::pick_key` runs first for a focused people
  field. Naming a group (`naming`) takes only name characters, Enter and
  Esc. `Ctrl-G` starts naming. With suggestions showing, ↑/↓/Tab/Enter/Esc
  belong to the list. Otherwise `PeopleInput::handle`: ←/→ move `sel` over
  the chosen people, Backspace/Delete remove it, Esc clears it.
  `PickKey::SaveGroup` → `App::save_group` (updates `groups`, pushes
  `Effect::SaveGroup`; main calls `settings::save_group`, which uses
  `with_group` to replace or append one line under `[groups]`, keeping the
  rest of the file). `NotMine` falls through to the form / free-time keys.
  UI: `draw_people_input` (names in accent, `sel` reversed; the naming
  prompt) and `draw_suggestions`. Details and free time's "Can't see" use
  `person_label` when Google gives no name.
- **Form layout:** `ui::form_layout` — 22 rows; when the terminal is short
  the error line and buttons stay pinned at the bottom and the 19 field
  rows scroll to keep `focus_rows(focus)` visible (`▲ more` / `▼ more` in
  the border).
- **Search** (`/` → `Modal::Search(SearchState)` → `Job::Search` over the
  shown, non-free/busy calendars → `events.list?q=` with `singleEvents`,
  ±`SEARCH_DAYS`, at most `SEARCH_MAX_PAGES` pages each).
  `search_rows` dedupes by id (first calendar wins) and folds each series to
  one row (next occurrence not over, else the last). A result for a query
  that is no longer the current one, or after closing, is dropped. Opening a
  result → `select_day` + reselect (now or via `reselect_after_load`, which
  carries the not-found message). Closing keeps it in `last_search`.
- **Repeating events:** instances carry `recurringEventId` and
  `originalStartTime` (`Event::is_recurring`). `e`/`d`/RSVP on one →
  `Modal::Scope` → `run_scoped`:
  - edit *this* = the instance (repeat fixed: "This occurrence only");
    *all* = `LoadForEdit{series}` → `FormState.series = (id, day)` →
    `Job::SaveSeries` → GET series → `series_payload` (series' first day +
    the form's time and length) → PATCH. Changing the day is refused
    in the form (shifting a `BYDAY` rule's start is ambiguous).
  - delete *this* / *all* = `Job::Delete{scope}` on the instance / series id;
    *following* = `Job::EndSeries` → `end_series`: GET the series; from its
    first occurrence → DELETE it; else PATCH only `recurrence` with
    `cut_recurrence` (drop `COUNT`/`UNTIL`, add `UNTIL` 1 s before the
    occurrence in UTC, or the day before for all-day) under `If-Match`.
  - RSVP *all* = `Respond` on the series id.
  No "this and following" for edits: that needs splitting a series into
  two (copying guests, calls…) — left to Google Calendar.
- **Guests:** `FormState.guests` (typed list) vs `orig_guests`;
  `EventPayload.guests` is `Some` only when the list changed. Create → plain
  `attendees`; update → `update_event` GETs the event and sends
  `merge_attendees` (kept guests exactly as read, new ones added, self /
  organizer / rooms always kept) under `If-Match`. `notify` →
  `sendUpdates=all|none` (always sent). Notify defaults: new event on; edit
  off until the guest list changes; a manual toggle sticks.
- **Repeat on create:** `Repeat` → `EventPayload.repeat` (`RRULE:` line) →
  `recurrence: [rule]`; only for new or one-off events.
- **Meet on save:** `EventPayload::add_meet` → `conferenceData.createRequest`
  (`hangoutsMeet`, random `requestId`) and `conferenceDataVersion=1` on that
  call only (0 otherwise, so PATCHes never touch an existing call). The form
  shows "▶ Meet (kept)" and skips the switch when the event already has a call.
- `J` = `next_call()`: rows with a call link, not ended, starting within
  `JOIN_SOON_MINS`; closest start to now wins (back-to-back → the next one).
- Worker panics are caught (`catch_unwind`) → "Operation failed: …". The
  panic hook in `main.rs` stays silent for the thread named `tcali-worker` so
  the message doesn't garble the alternate screen.
- **Selection is derived, not stored on widgets:** `App::view()` filters
  `rows` to `selected_day` and sorts (all-day first, then by start time);
  `cursor` indexes it. (Python kept a CSS class on reused widgets and could
  show two highlighted rows.)
- **Effects vs jobs:** opening a URL / copying is an `Effect`
  (`take_effects()`), run by `main.rs` on the UI thread — never queued behind
  a slow API job. Jobs are only for API calls.
- **Meeting links** (`links::meeting_link`) priority: `conferenceData` video
  entry point → `hangoutLink` → known provider URL in `location` →
  in `description`. `events.list` already returns these fields; no extra
  request. URLs from events are untrusted (other people's invites):
  `system::open_url` refuses anything but http/https. PATCH bodies never
  include conferenceData/hangoutLink, and location only when the user
  changed it, so edits keep the call.
- **Location, reminder, colour** (form fields `Location`, `Reminder`,
  `Color`). The form keeps what was loaded (`orig_location`,
  `orig_reminder`, `orig_color`); `validate` puts a field in the
  `EventPayload` only when it changed (`location: Option<String>`,
  `reminder: Option<Reminder>`, `color: Option<Option<String>>`, where
  `Some(None)` = back to the calendar's colour), so an edit never rewrites
  what it didn't touch. `model::Reminder` = `Default | Off | Before(min)`;
  `Event::reminder()` reads Google's `reminders` and gives `None` for what
  the form can't show (several overrides, or email only): the form shows
  "As set in Google" and keeps them. The event's own time (e.g. 20 min)
  stays a choice while cycling. Colours: `colorId` 1–11,
  `model::EVENT_COLOR_NAMES` / `event_color`.
- **Clashes** (`app/free.rs`): `busy_rows` = the rows free time counts as
  busy (yours, timed, not declined, not "Free"). `clashes(start, end,
  except)` = those overlapping, deduped by id; `row_clashes` gives the `⚠`
  in the list; `form_clash` the warning on the form's error line (only when
  there is no error; saving is never blocked; an edited event is excluded).
- **Optional guests:** `Attendee.optional`; `PeopleInput.optional`
  (lowercase addresses, toggled with `o` on a highlighted person, pruned
  when someone is removed). `FormState.orig_optional`; a change of marks
  counts as a guest change. Payload `optional` (the optional ones among
  `guests`): create writes `optional: true`; `merge_attendees(raw, emails,
  optional)` sets or removes the mark on listed guests and keeps their
  answers. Free time checks `required_emails()` only.
- **Follow-up** (`F`, list or details → `App::follow_up`, `app/free.rs`): a
  `FreeState` with the meeting's guests (optional marked), the length
  rounded up to a `FREE_LENGTHS` entry, `after` = the meeting's end
  (`free_start` = max(`free_from`, after)) and `follow_up: FollowUp { of,
  room, meet }`. It asks free/busy at once. Booking a slot (as in free
  time) adds the checked people plus the optional ones, and from
  `FollowUp` the title "Follow-up: …", the room and Meet.
- **Week view** (`w` → `App::week`, exclusive with `agenda`; `ui::draw_week`
  when focus is on the events, taking the list, mini calendar and strip
  space). `App::week_days()` = Monday..Sunday with `day_rows`. Navigation
  is the day view's (cursor over the open day's events). Grid: hours from
  min(work start, earliest event) to max(work end, latest), 1–4 lines per
  hour to fit, then spare lines add evening (to 22), morning (to 7), then
  the rest. Per line and column, an event starting on the line wins ("+n"
  for more), else the latest started; an event's title goes on its first
  line where it is shown (`labelled`); overlaps are `⚠`. Scrolls to the
  selected event, else now, else work start.
- **Special kinds** (`model::Kind`: Event, OutOfOffice, FocusTime, Home,
  Office, Elsewhere; `Event.event_type`, `Event.working_location`,
  `Event::kind()`, `working_place()`). `FormField::Kind`, after Repeat:
  choosable only for a new event on the main calendar (`FormState.primary`,
  `kind_choosable`); a special kind skips Meet, Guests, Notify, Reminder,
  Colour (and Location except office/elsewhere). `validate` drops those,
  turns an all-day out-of-office or focus time into midnight to midnight,
  and errors if the calendar isn't the main one. `kind_warning` names what
  will be left off. `calendar::special_kind` writes `eventType` and the
  properties on create; on patch only `workingLocationProperties` (Google
  can't change the type). Working locations are transparent and public.
- **Second time zone** (`src/zones.rs`, `SecondZone { tz: chrono_tz::Tz,
  label }`, settings `second_zone` + `second_zone_label`, default label the
  city; `App.zone`, `FormState.zone`). `there`/`here` convert wall-clock
  times; `strip` takes the label off the end of a typed time; the form reads
  such a start there, and such an end against the start as it is there.
  Shown in the now line, details, form previews, free time (wider box) and
  the week view's time column (gutter doubled).
- **256 colours** (`ui.rs`): the UI draws in true colour only. On macOS's
  Terminal (`TERM_PROGRAM=Apple_Terminal`, unless `COLORTERM` is
  `truecolor`/`24bit`; `ui::only_256_colours`, decided once in `main::run`),
  each frame then goes through `ui::to_256_colours`, which swaps every
  `Color::Rgb` for the nearest xterm-256 index (`nearest_256`: the 6×6×6
  cube or the grey ramp).
- **Move** (`m` list / `M` details → `Modal::Move(MoveState { row, by })`,
  `app/actions.rs`): `by` minutes (all-day: whole days); `moved_times` /
  `moved_days`; the box (`ui::draw_move`) shows clashes (`App::clashes`,
  except itself) and working hours. Enter → `Job::Move` →
  `CalendarBackend::move_event` = PATCH `{start, end}` only
  (`calendar::move_body`; times keep their `timeZone`), `sendUpdates=all`
  when it has guests. An instance id moves that occurrence only. Refused
  on read-only calendars and on invitations you don't organize
  (`Event::invited_by_someone_else`). Result → `open_saved` on the new day.
- **Decline with a note** (`x` in details → `Modal::DeclineNote(NoteState)`
  → `send_answer` → `Job::Respond { note }`, also through
  `ScopeAction::Respond(status, note)` for series). `rsvp_body(raw, status,
  note)` sets your attendee's `comment` (trimmed, ≤ `MAX_NOTE_CHARS` 500);
  without a note, a *different* answer drops the old comment, the same
  answer keeps it. Declining again is allowed (to change the note).
  `Attendee.comment` is shown under each guest in details.
- **Meeting notes** (`N` → `App::open_notes` → `Effect::EditNotes { key,
  file_name, template }`; `src/notes.rs`). Files in `<app dir>/notes/`
  (0700), named `YYYY-MM-DD-<slug>-<key>.md`: slug = letters/digits/dashes
  of the title (≤ 40), `key` = first 10 hex of sha256(event id), so each
  occurrence has its own and a renamed meeting finds its file
  (`notes::find`). New files via `auth::write_private` (0600); the template
  goes through `links::printable`. `main.rs` hands the terminal over
  (`ratatui::restore` → `notes::edit` → `ratatui::init` + a plain clear:
  never `terminal.clear()`, which queries the cursor and errors if the
  terminal doesn't answer), removes a new file left unchanged
  (`keep_if_written`), and rescans into `App.notes` (keys; `✎` on rows,
  a Notes line in details). Editor: `$VISUAL`, `$EDITOR` (split on
  spaces, no shell), else nano/vim/vi on PATH. Never sent to Google.
- **Main screen extras** (`ui.rs`). List rows (`ListLine::Row`) also
  carry `place` (`row_place`: the room's name, else the location up to its
  first comma, never a link), `people` (`guest_emails().len()`), `answer`
  (`row_answer`: only on others' invitations) and `when` (`row_when`: "in
  …" within 12 h, "ends in …" when on now; minutes rounded up). The row
  drops extras when narrow by priority (place 5, guests 4, answer 2), then
  `when`, keeping 24 title characters. `draw_up_next` under the mini
  calendar (`App::up_next`: the earliest-started undeclined timed event
  not yet over, your calendars). `busy_bar` in the week strip from `App::busy_minutes` (busy rows clipped
  to the day, overlaps once) against the work hours. The form is
  `FORM_WIDTH` (70) wide.
- **Rooms** (`src/rooms.rs`, `app/rooms.rs`). Google books a room by
  inviting it as a `resource` attendee (`…@resource.calendar.google.com`).
  The org's room list (Admin SDK Directory API) needs admin rights, so
  TCALI *learns* rooms into `Rooms` (only grows, sorted by name, in
  `Cache.rooms`): from loaded events (`rebuild_people`), the guest history
  (`people_loaded`), loaded-for-edit events (`event_rooms`), and room
  calendars in the calendar list (`set_calendars` → `learn_rooms`). Form:
  `FormState.room` (+ `orig_room`, `extra_rooms`, `room_pick`,
  `room_hidden`, `orig_span`); in Location, `room_key` runs before the form
  keys: typing matches rooms (`room_suggestions`), ↑/↓/Tab/Enter/Esc work
  the list, picking sets `room` and the location text, emptying Location
  drops the room. Payload `room: Option<Option<String>>` (sent only when
  changed): create adds `{email, resource: true}` to `attendees`; update
  re-reads the event and `calendar::set_room` replaces only its rooms
  (guests kept; with `If-Match`). Busy: `ask_room_busy` (after each form
  key, and when an edit/copy form opens) sends `Job::RoomBusy` per 50 rooms
  for the form's day, at most every 5 min per day → `room_busy[day]`;
  `room_free` ignores the event's own booking (a busy block equal to
  `orig_span` for `orig_room`). Warnings: `form_room_warning` before
  `form_clash`. Details list rooms with their answer.
- **Duplicate** (`D`, list or details → `App::duplicate_event`): a *new*
  form (`editing: None`) from the row's event: title, times, description,
  location, guests, reminder, colour, same calendar when writable. A Meet
  call becomes `meet = true` (a new link on save), never the old link; the
  start is selected so typing a day/time moves it and keeps the length.
- Rows keep the whole API `Event` (`Row::event`) for the details panel.
- Focus: `Focus::{Events, Calendar, Strip}`. Calendar/Strip handle their own
  keys first and fall through to the global keymap for the rest (so n/e/d/r/q
  work everywhere). Modals swallow **all** keys except Ctrl-C.
- `today` is injected (`App::new(today, auth_check)`) and refreshed each
  tick in `main.rs`; tests use a fixed date (2026-02-03) and local-time event
  fixtures, so the suite passes on any date and in any timezone (verified in
  UTC, America/Los_Angeles, Pacific/Kiritimati).
- `auth_check` is a boxed closure (`auth::auth_state`) — file-only, no
  network; re-run after auth failures and successful refreshes.

## Google Calendar API notes (learned live, 2026)

- **All-day `end` is exclusive.** Store `last_day + 1`; the edit form shows
  the inclusive last day (`model::form_fields_for`).
- Timed events are sent as RFC 3339 **with the local offset** plus the IANA
  zone (`iana-time-zone`). Python sent `tzname()` (e.g. "IST"), not IANA.
- Edit uses PATCH. `event_body(.., for_patch=true)` nulls the unused
  `date`/`dateTime` key (all-day ↔ timed switch) and always sends
  `description` (so clearing it works).
- HTTP 401 → token invalidated and request retried once; refresh
  `invalid_grant` → falls back to the browser sign-in.
- List: `list_range(from, to)` with `timeMin`/`timeMax` (local midnights),
  `singleEvents=true` (recurring events are expanded into instances —
  that is where the ~1400 birthday events come from), `orderBy=startTime`,
  paged (cap 20 pages). `timeMin` filters by *end*, so an event that started
  before the range but overlaps it is returned (deduped by id in `merge`).
- `maxResults` is a hard cap, not a hint.
- Calendar ids hold `@` and `#` (`en.indian#holiday@group.v.calendar.google.com`):
  path segments are escaped with `url`'s `path_segments_mut` (`#` → `%23`).
- `calendarList` `selected` = ticked in the web UI's list; `accessRole`:
  `owner`, `writer`, `reader`, `freeBusyReader` (events have no title).
- `events.quickAdd` is a bodiless POST: send `Content-Length: 0` (`.body("")`)
  or Google answers HTTP 411.
- `q` searches summary, description, location and attendees. With
  `singleEvents=true` every occurrence of a series is a hit (hence the
  page cap and the folding).
- `attendees` is replaced wholesale on PATCH: always merge with a fresh copy.
- `reminders`: `{useDefault: true}` = the calendar's default;
  `{useDefault: false, overrides: []}` = none; overrides are
  `{method: popup|email, minutes}`. PATCHing back to the default sends
  `overrides: null`, since Google refuses `useDefault` with overrides.
  (Checked live, 2026-12.)
- `colorId: null` in a PATCH goes back to the calendar's colour (checked
  live, 2026-12).
- Rooms: `attendees[].resource: true`, address
  `…@resource.calendar.google.com`, `displayName` = the room's name. The
  room answers by itself (`responseStatus`). freeBusy works on room
  addresses for normal users; listing rooms (`admin/directory/v1/customer/
  my_customer/resources/calendars`) needs an admin. (Booking, free/busy
  marks and the room's answer checked live, 2026-12.)
- A series' `UNTIL` must be UTC (`…Z`) for timed events (RFC 5545, when
  `DTSTART` has a zone), a date for all-day ones; `COUNT` and `UNTIL` can't
  both be set.

## Constraints / open items

- **Live Google testing is the USER's job.** Agents must not authenticate,
  open browsers for OAuth, or touch the real calendar. When running the
  binary for a smoke test, use `TCALI_DIR=<empty dir>` so it has no token and
  makes no network calls.
- Not done: editing "this and following" occurrences, moving a series to
  another day, changing a series' repeat rule, moving an event to another
  calendar (`events.move`), guest permissions (`guestsCanModify`…).
- Your own free time uses loaded events of shown calendars you own (not
  freeBusy); other people go through freeBusy.

## Later: pick people from the organization directory

Picking people by name (calendar attendees, groups, domain guess) is done
(see Architecture). Not done, opt-in if people ask: Google's People API
(`searchDirectoryPeople`, contacts / "other contacts"), to find colleagues
you have never met. It needs the People API enabled, an extra scope
(`directory.readonly` / `contacts.readonly`) and a fresh sign-in for
everyone.

## Planned: names in quick add (parked 2026-12-22)

Today `a` sends the sentence unchanged to Google's `events/quickAdd`, which
works out only the time and the title. Names stay in the title, and guests
are never added. The plan:

- **Match.** While you type, match the words after "with" ("with Sam,
  Priya and Ravi") against `App.people`: whole first names, full names or
  group names, never a word's prefix (so "Budget" never matches "Bud").
  On a tie, the person you meet most wins.
- **Preview.** Show a line under the box: "Guests: Sam Patel
  (sam.patel@…), …".
- **Save.** On Enter, `quickAdd` exactly as today, then `update_event`
  (patch) the created event with the matched guests. If that second step
  fails, the event stays without guests and the status says so (`e` adds
  them).

Open questions for the user:

- Should guests get an invitation email at once (the new-event form's
  default), or should quick add stay quiet?
- Should unknown names be guessed onto your domain (a wrong guess emails a
  stranger), or left in the title?

## Conventions

- UI code never calls the API; new API calls → method on `CalendarBackend`
  + `Job` variant + `execute` arm + `apply` arm + fake in `tests/app/main.rs`.
- `AuthError` → `ApiError::Auth` (status row re-checked), everything else →
  `ApiError::Api`. Status shows the first line of the message only.
- Tests stay offline (fake backend, or the local mock in
  `tests/google_api.rs`, which never creates a `credentials.json`, so a
  browser sign-in can't start).
- Status texts are asserted in tests; change both together.
- Screenshots: `scripts/screenshots.sh` runs the ignored test
  `screens::make_screenshots` (`tests/app/screens.rs`: demo data, the real
  `ui::draw` into a `TestBackend` buffer), which writes the guide's
  `docs/manual/screens/*.tex` and `target/screens/*.html`; headless Chrome
  photographs the pages and Pillow trims them into `docs/screenshots/*.png`.
  Redo them when the screen changes.
