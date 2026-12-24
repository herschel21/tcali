# TCALI — Manual Google Calendar Test Checklist

> **Live Google Calendar testing is performed manually by the user.
> Automated agents must not access or modify the user's Google Calendar.**

The agent has NOT authenticated, NOT opened a browser for OAuth, and NOT
touched the real calendar. Use this checklist yourself.

Setup assumed:
- `credentials.json` (OAuth Desktop) is in the app folder (`tcali --dir`;
  older setups: the project root, still used while the files are there)
- Run: `cargo run --release`

When creating test events, use an unmistakable title like `TCALI MANUAL TEST`
and delete them afterwards.

---

## App folder

- [ ] With your files still in the project root (and not in
      `~/.config/tcali`) and no `TCALI_DIR`: TCALI starts Not connected, and
      the top line says your files are in the project root, which it no
      longer reads, and where to move them; `tcali --dir` prints
      `~/.config/tcali`
- [ ] `chmod 664 ~/.config/tcali/credentials.json` → restart: it is 0600
      again; `chmod 755 ~/.config/tcali` → restart: the top line says the
      folder is open to other users (and leaves it as it is)
- [ ] Move `credentials.json`, `token.json`, `calendars.json`,
      `settings.toml`, `cache.json` to `~/.config/tcali` → restart: no
      notice, still Connected (no sign-in), calendars and settings as before;
      `tcali --dir` prints `~/.config/tcali`; `ls -ld ~/.config/tcali` shows
      `drwx------` if TCALI created it
- [ ] `cargo install --path .` then `tcali` from another folder → same

## Authentication

- [ ] Existing `token.json` from the Python version → no browser prompt,
      top row shows **Google: Connected** (green)
- [ ] After the first run, `ls -l token.json` shows `-rw-------`
- [ ] Move `token.json` away, restart → browser opens, sign in → browser page
      says "TCALI is signed in…", app loads events, Connected
- [ ] The consent page asks only to see and edit events, see your calendar
      list and see availability (not "see, edit, share and permanently
      delete all the calendars"); `token.json`'s `scopes` lists the four
      `calendar.*` scopes. With the new token: list, create, edit, RSVP,
      quick add, search, rooms, free time with people all work
- [ ] Restart TCALI → no browser prompt again (token reused)
- [ ] Wait > 1 hour (or edit `expiry` in token.json to a past time), press
      `r` → loads without a browser (token refreshed and saved)
- [ ] Authentication failure: move `credentials.json` and `token.json` away,
      restart → "Authentication failed: credentials.json is missing or
      invalid", top row "not connected", app stays usable
- [ ] Put both back, press `r` → Connected again
- [ ] Close the sign-in browser tab without signing in → after 5 minutes,
      "Authentication failed: Google sign-in timed out…" (app stays usable)

## Events (create / edit / delete — always clean up after)

### Timed event
- [ ] `n` → title, start, end (e.g. `2026-11-30 09:00`) → `Ctrl-S`
- [ ] The view jumps to that day; the new row is selected; status shows
      `Selected: <title> · 09:00 – 10:00`
- [ ] Mini-calendar cell and week-strip cell for that date show `·`
- [ ] `e` on it → form prefilled (title, dates, description) → change time →
      save → verify in the Google Calendar web UI
- [ ] `e` → clear the description → save → web UI shows no description
- [ ] `d` → confirm modal shows title and time → `y` → "Event deleted."
- [ ] Verify gone from the list and from the web UI

### All-day event
- [ ] `n` → Tab to the All-day switch → Space → start = end = same date → save
- [ ] Row shows `ALL DAY` under the ALL-DAY section
- [ ] `e` → switch on, start = end = the same date (not off by one)
- [ ] Web UI: the event spans exactly that one day
- [ ] `e` → switch off, give times → save → web UI shows a timed event
- [ ] Delete it, verify removal

### Timezone
- [ ] Web UI: a TCALI-created timed event shows your local timezone (e.g.
      Asia/Kolkata), not UTC or an abbreviation
- [ ] An event created in the web UI in another timezone shows local times in
      TCALI, and opening + saving it with `e` does not move it

### Location, reminder, colour, duplicate, clashes
- [ ] `n` → Location `Room 4`, Reminder `10 min before`, Colour `Tomato` →
      save → web UI: the place, a 10-minute notification, the red colour
- [ ] `e` on it → the form shows all three → change only the title → save →
      web UI: place, reminder and colour unchanged
- [ ] `e` → clear Location, Reminder back to `Calendar's default`, Colour back
      to `Calendar's` → save → web UI: no place, the default notification,
      the calendar's colour
- [ ] An event made in the web UI with two notifications → `e` shows
      `As set in Google` → save → both are still there
- [ ] An event with a Zoom link in its location → `e` → change the title →
      save → the link is still in the location, `o` still joins
- [ ] `D` on a meeting with guests and Meet → `fri 3pm` → save → a new event
      with the same guests, a *different* Meet link; the original unchanged
- [ ] Two overlapping events of yours → both show `⚠`; declining one removes
      the marks
- [ ] `n` at a time that overlaps → `⚠ Clashes with …` above the buttons;
      saving still works

### Meeting rooms
- [ ] Teach TCALI your rooms: make one event in the web UI with all the
      rooms (at a quiet time) → `r` → `n`, Tab to Location, type part of a
      room's name → the rooms are listed → delete that event → `r` → the
      rooms are still listed
- [ ] Or: web UI, Other calendars → + → Browse resources → add a room →
      `r` → it is listed in Location
- [ ] Book a free room: type its name, pick it (`free` shown) → save → web
      UI: the room is a guest and has accepted; `v` in TCALI shows
      `Room … ✓ booked`
- [ ] A room taken at that time shows `⚠ booked` in the list and
      `⚠ … is booked then` on the form; saving anyway → the room declines,
      `v` shows `✗ declined`
- [ ] `e` on the booked event → `room … ✓ free` (its own booking doesn't
      count) → change the title → save → the room is still booked
- [ ] `e` → change the room → save → web UI: the new room only, other guests
      and their answers unchanged
- [ ] `e` → empty Location → save → no room on the event
- [ ] `D` on it → `fri 3pm` → save → the copy books the same room

### Optional guests, follow-up, week view
- [ ] `n` → Guests: two people → `←` on one → `o` → shows `(optional)` →
      save → web UI: that guest is optional
- [ ] `e` on it → `←`, `o` (required again) → save → web UI: not optional,
      answers kept
- [ ] `F` on a meeting with guests → free time titled `Follow-up: …`,
      times after the meeting that suit the (required) guests → `Enter` →
      form `Follow-up: …` with the same guests, room and Meet → save → web
      UI matches; the follow-up has its own Meet link
- [ ] `w` → the week as a grid: events in the right columns and rows,
      all-day ones on top, overlaps marked `⚠`, today's time shown
- [ ] `[` `]` / `h` `l` move days and weeks; `j`/`k` select; `Enter` opens
      details; `w` back to the day; `A` goes to the agenda
- [ ] Small (80×24) and large terminals: the grid fits and stays readable

### Special events and a second time zone
- [ ] `n` → Kind `Out of office`, all-day, a day next week → save → web UI:
      out of office that day; an invite sent to you then is declined
- [ ] `n` → Kind `Focus time`, 1h → save → web UI: focus time, declines
      clashing invites; Chat status is Do not disturb during it
- [ ] `n` → Kind `Working from the office`, Location `Building 4`, all-day →
      save → web UI shows the office; `e` → change the place → web UI updated
- [ ] `Working from home` and `Working elsewhere` the same way
- [ ] Guests or Meet added, then Kind changed: the form says they'll be left
      off; saved event has none
- [ ] Out of office or focus time created in the web UI: tagged `away` /
      `focus` in the list; details show the kind
- [ ] Settings `second_zone = "America/Los_Angeles"`, label `LA`: the now
      line, details, free time and the week view show LA times
- [ ] `n` → Start `tomorrow 9am LA`, End `10:30 LA` → the previews show both
      times → save → web UI: right time (check in both zones)

### You on your own events
- [ ] `n` with one guest (B) on your main calendar → save → web UI: guests
      are you (organizer, going) and B, as when made on the web
- [ ] `e` on an event of yours with no guests → add B → save → web UI: you
      and B
- [ ] `e` → remove every guest → save → web UI: no guest list at all
- [ ] A team calendar event with a guest: you are not added as a guest

### Main screen
- [ ] Rows show the call, your answer on invitations, the room or place and
      the guest count; "in 25 min" / "ends in 10 min" at the right; narrow
      terminal drops place, then guests
- [ ] "Up next" card under the month calendar: now / next, countdown,
      "J joins" only within 10 minutes of a call
- [ ] Week strip bars match how busy each day is (declined and Free events
      don't count)
- [ ] New-event form: "Reminder … Colour ● ‹ … ›" fits on one line

### Move, decline with a note, meeting notes
- [ ] `m` on your test event with a guest (B) → `↓↓` → box says 30 min
      later, "You're free then" → Enter → web UI: new time, same length,
      guests and Meet link; B got an update email
- [ ] `m` → `→` → Enter → the event is on the next day and selected there
- [ ] `m` over another event → "⚠ Clashes with …"; before 09:00 → outside
      working hours warning; Esc → nothing changes in the web UI
- [ ] `m` on one occurrence of a repeating test event → only that one moves
- [ ] `m` on an all-day test event → moves by days
- [ ] `m` on someone else's invitation → refused ("Only … can move this")
- [ ] Decline a test invitation with `x`, note "Testing a note" → web UI
      (as the organizer): declined, with the note; details in TCALI show it
- [ ] `a` on it afterwards → accepted, note gone; `x` + Enter (no note) →
      declined without a note
- [ ] `N` on an event → editor opens with title, time, guests, call → write
      a line, save → back in TCALI, "Notes saved: …/notes/….md", ✎ on the
      row and "✎ your notes" in details; nothing changed in the web UI
- [ ] `N` → close the editor without writing → no file kept, no ✎
- [ ] With `EDITOR` unset and no nano/vim/vi: a clear "no editor found"

### Safety
- [ ] No duplicate events after create → edit → refresh cycles
- [ ] Existing personal events unchanged (spot-check a few in the web UI)

## Meeting links

- [ ] An event with Google Meet shows `▶ Meet` in the list
- [ ] `o` on it opens the Meet call in the browser
- [ ] `Enter` → details show time, Join link, Dial-in (+ PIN), location,
      description (no raw HTML tags), other links
- [ ] In details: `y` → "Link copied…"; paste somewhere to confirm
- [ ] In details: `w` opens the event in Google Calendar web
- [ ] A Zoom/Teams invite (link only in the description) shows `▶ Zoom` /
      `▶ Teams` and `o` opens it
- [ ] `o` on an event without a call → "No meeting link on this event."
- [ ] An add-on call whose link isn't a known provider shows its name with
      the host (e.g. `▶ Acme Rooms · acme.example`)
- [ ] Edit an event that has Meet with `e` → save → Meet link still there
      (list tag and web UI)

## Loading, refresh, now

- [ ] Days weeks or months ahead show their events (not "No events")
- [ ] Today's meetings that already ended are still listed, dimmed
- [ ] The ongoing meeting has `●`; a red `── now HH:MM ──` line sits
      between past and upcoming events (today only)
- [ ] Jump several months ahead (`l` repeatedly / PgDn): "Loading…" briefly,
      then events and calendar dots appear
- [ ] Add an event in the web UI, wait ~5 minutes without pressing keys →
      it appears in TCALI
- [ ] Status messages ("Event created.") disappear after a few seconds;
      errors stay ~20 s; then the bar shows "Now: … · Next: …"
- [ ] A few minutes before a call: status bar says "J joins Meet"; `J`
      opens it even while viewing another day
- [ ] `?` shows the full key list; any key closes it
- [ ] At 80 columns the footer shows n / e / d … and "? all keys"

## Calendars, RSVP, date entry

- [ ] Start TCALI: events of every calendar ticked in Google Calendar's web
      list appear, each with a coloured bar in its calendar's colour
- [ ] A meeting that is on your calendar *and* a shared one shows once
- [ ] `c` → the list matches the web UI's; `Space` on one hides its events
      at once; showing one fetches its events; restart TCALI → the choice is
      kept (`calendars.json`); the web UI's own ticks are unchanged
- [ ] On a holiday / read-only calendar event: `e` and `d` say it is
      read-only
- [ ] `n` → Tab to the Calendar line → `→` picks another of your calendars
      → save → the event is in that calendar (web UI); delete it after
- [ ] An invitation: `Enter` → `x` declines → the row is struck through; in
      the web UI your answer is "No", other guests' answers are unchanged;
      the organizer sees your answer. Then `a` (Yes) and `m` (Maybe)
- [ ] Form: Start `tomorrow 2pm` → preview line reads tomorrow 14:00 and the
      End moved to 15:00; End `+45m` → 14:45; `]` / `[` on Start move both
      by 15 min; save → the times in the web UI match
- [ ] Form: Start `22:00`, End `1am` → saved as overnight (ends the next day)
- [ ] `n` on today → the start is the next half hour from now (not 09:00);
      `n` on another day → 09:00 (or your `work_hours` start)
- [ ] `n` → title → `Tab` → the start is highlighted → type `3pm` → it
      replaces the whole value; `Tab` → `+30m` → save → 15:00–15:30 in the
      web UI

## Search, repeating events, guests

- [ ] `/` → a word from a meeting title → Enter → results in date order,
      starting on the next one; a weekly meeting is listed once with `↻`;
      Enter opens its day with it selected; `/` brings the list back
- [ ] `/` → a guest's email or a room name → their events are found
- [ ] `n` → title `TCALI MANUAL TEST series` → Repeat `→` to "Weekly on …"
      → save → the web UI shows a weekly series
- [ ] On one occurrence: `e` → *This event* → change the time → save → only
      that one moved (web UI)
- [ ] `e` → *All events* → change 09:00 to 09:30 → save → every occurrence
      is at 09:30; the one moved alone keeps its own time
- [ ] `d` on the third occurrence → *This and following* → the first two
      stay, the rest are gone (web UI: the series "ends" before it)
- [ ] `d` → *All events* → the series is gone
- [ ] An invitation to a repeating meeting: `Enter` → `x` → *All events* →
      the web UI shows "No" on every occurrence
- [ ] `n` → Guests `<a second account you own>` → Email guests on → save →
      that account gets an invitation email; it accepts
- [ ] `e` on it → add another address (Email guests turns on by itself) →
      save → the first guest's "Yes" is still there in the web UI; only the
      new guest got an email
- [ ] `e` → change only the title, Email guests left off → nobody gets an
      email. Delete the test events afterwards

## Agenda, free time, small terminals

- [ ] `A` → the next two weeks are listed by day and match the web UI's
      schedule view; `j` across days; `A` → that event's day opens
- [ ] `f` → today's gaps start after now and skip your meetings; a meeting
      you declined, one marked "Free" (web UI: "Show as Free") and an
      all-day event don't block time; `→` to 1 h → short gaps disappear
- [ ] `f` → `Enter` on a gap → the form starts there → save → it is in the
      web UI at that time (delete it afterwards)
- [ ] `TCALI_WORK_HOURS=8-12 cargo run --release` → `f` lists only
      mornings
- [ ] Shrink the terminal to ~18 lines → `n` → Tab through the form: the
      focused field and the Save button always stay visible

## Picking people by name

- [ ] `n` → Guests → type the first letters of a colleague you meet often
      → they are near the top with their name and "N events"; `Enter` adds
      them (the form stays open) and they show by name
- [ ] `↓` / `Tab` adds the next match; `Backspace` at the start removes the
      last person; `Esc` closes the list, a second `Esc` cancels the form
- [ ] Type the name of a colleague you never met (`firstname`) → the list
      offers `firstname@<your domain>` marked "not met yet"
- [ ] `settings.toml` with a `[groups]` line → typing the group's name adds
      everyone in it; save → the web UI shows all of them as guests
- [ ] `f` → `Tab` → a name → `Enter` adds them → `Enter` again checks their
      calendar
- [ ] A colleague you last met 3–11 months ago (not in the loaded months):
      a few seconds after start they are suggested, with their name and
      count; restart with the network off → still suggested (saved copy)
- [ ] `←` highlights the last person, `←` again the one before;
      `Backspace` removes the highlighted one; save → web UI matches
- [ ] Three guests → `Ctrl-G` → `myteam` → `Enter`: status "Saved group";
      `settings.toml` gains `myteam = "…"` under `[groups]` (other lines
      untouched); a new event → `myt` → `Tab` adds all three
- [ ] Details of an event where a guest has no name in Google but does on
      another event → the guest list shows the name

## Free time with people, offline copy, settings

- [ ] `f` → `Tab` → a colleague's email → `Enter` → "you + 1 person"; gaps
      where they have a meeting are gone (compare with "Find a time" in the
      web UI); an address outside your organization is listed under
      "Can't see"
- [ ] `Enter` on a gap → the form has them as guests, "Email guests" on →
      save → they get an invitation (delete it afterwards)
- [ ] Quit, turn off the network (or Wi-Fi), start TCALI → your events show
      at once with "saved copy from …" at the top right; the refresh fails
      but the events stay. Network on → `r` → the note goes away
- [ ] `ls -l cache.json` → `-rw-------` (only you can read it)
- [ ] `settings.toml` with `agenda_days = 7` and `start_in_agenda = true` →
      TCALI opens in a 7-day agenda; add a bad line → it is named at the
      top until a key is pressed; `meet_by_default = true` → `n` has Meet
      ticked

## Quick add, Meet, multi-day, reminders, declined

- [ ] `a` → `TCALI MANUAL TEST tomorrow 3pm` → Enter → view jumps to
      tomorrow, the event is selected at 15:00 (delete it afterwards)
- [ ] `a` → gibberish → Google still creates something (it guesses); check
      and delete it
- [ ] `n` → Tab, Tab to "Google Meet" → Space → save → after a moment the
      row shows `▶ Meet`, and `o` opens a working Meet room
- [ ] `e` on that event → the form shows "▶ Meet (kept)" → save → the Meet
      link is unchanged (web UI)
- [ ] A multi-day all-day event (e.g. a trip) appears on each day with
      `(day 2/3)`; every day has a calendar dot
- [ ] About 5 min before a meeting, a desktop notification appears (with
      "press J" for calls); only once, even after `r`
- [ ] `TCALI_REMIND_MINS=0 cargo run --release` → no notifications
- [ ] An invitation you declined is struck through with "declined"; `J`
      and reminders ignore it; details show "You declined" and the guest list

## Calendar UI

- [ ] Mini calendar: month name + year, `Mo Tu We Th Fr Sa Su`
- [ ] Today's cell has a soft highlight, distinct from the selected day (solid)
- [ ] `[` / `]` move one day; `h` / `l` one week; `t` back to today
- [ ] `PgUp` / `PgDn` page the mini calendar; December/January wrap correctly
- [ ] `Tab` → grid cursor on the open day; `hjkl` move (crossing months moves
      the grid); `Enter` opens that day; `Esc` returns
- [ ] `Tab` twice → week strip; `h` / `l` change the day; `Esc` returns
- [ ] Empty day → "No events."
- [ ] `j` / `k` move the selection; status mirrors it
- [ ] Titles containing `[` `]` render literally; very long titles end in `…`
- [ ] In the event form, typing `q`, `d`, `a` into fields types them (does
      not quit, delete or toggle)

## Recovery

- [ ] `r` while another operation is running → "Queued — …", then it runs
- [ ] Rapid sequence (create → immediately edit → delete) survives
- [ ] Offline (disable network), `r` → "Refresh failed: …", app usable
- [ ] No duplicate events left behind from any retry
