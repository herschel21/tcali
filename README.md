<h1 align="center">TCALI</h1>

<p align="center">
  <b>Your Google Calendar, in the terminal.</b><br>
  See your day at a glance, join calls with one key, find a time that suits everyone,
  and never leave the keyboard.
</p>

<p align="center">
  <a href="https://github.com/herschel21/tcali/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/herschel21/tcali/actions/workflows/ci.yml/badge.svg"></a>
  <img alt="Linux and macOS" src="https://img.shields.io/badge/runs%20on-Linux%20%7C%20macOS-4F7CFF">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-E8B93E">
  <img alt="Google Calendar" src="https://img.shields.io/badge/works%20with-Google%20Calendar-3FBF6F">
</p>

<p align="center">
  <img src="docs/screenshots/day.png" alt="TCALI's day view: a month calendar with an Up next card on the left, today's events on the right with their call, your answer and a countdown, a red 'now' line, and a week strip with busy bars below" width="860">
</p>

## Why you might like it

- ⚡ **Fast and quiet.** It opens instantly, even offline, and stays out of your way.
- 📞 **One key to join a call.** `J` joins whatever meeting is on now or about to start: Meet, Zoom, Teams, Webex and more.
- 🗓️ **Your whole day in one view.** All your calendars in their own colours, with a "now" line, an "Up next" card with a countdown, and at a glance on each meeting: its call, room, guests and your answer.
- 👥 **Add people by name.** Type `pri` and pick *Priya Sharma*. No more copying email addresses.
- 🔍 **Find a free slot with colleagues.** TCALI checks everyone's calendars and lists only the times that suit all of you. `F` on a meeting finds the next time for a follow-up with the same people.
- 📅 **See your week.** `w` shows the whole week as a grid, time down the side.
- ✍️ **Type times like you'd say them.** `tomorrow 3pm`, `fri 10:30`, `+45m`.
- ⚠️ **Spot double bookings.** Overlapping meetings are marked, and the form warns you before you book over something.
- 🚪 **Book a meeting room.** Type `conf` in Location, see which rooms are free then, pick one.
- 🏝️ **Out of office, focus time, working location.** Pick the kind in the new-event form. Out of office and focus time decline clashing invitations for you.
- 🌍 **A second time zone.** Set where your colleagues are, see their time beside yours, and type `9am LA` to book in theirs.
- ↕️ **Move a meeting in two keys.** `m`, then `↓` for 15 minutes later or `→` for tomorrow. TCALI shows whether you're free then before you save, and tells the guests.
- 🙅 **Decline with a note.** Tell the organizer why ("Out sick today") as you decline.
- 📝 **Meeting notes.** `N` opens notes for a meeting in your own editor, already filled in with its time and guests. They stay on your computer, and a ✎ shows which meetings have them.
- 📋 **Copy a meeting to another day.** `D`, type `fri 3pm`, save. Same guests, place and notes, with its own Meet link.
- 🔔 **Desktop reminders** a few minutes before each meeting.
- 🔒 **Private.** It talks only to Google. There is no server in between and no account to make.

## A quick tour

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/details.png" alt="Event details: time, Meet link, dial-in, room, guests and their answers">
      <p align="center"><b>Event details.</b> The call link, dial-in, room and who's coming. <code>o</code> joins, <code>a</code>/<code>m</code>/<code>x</code> answers the invite.</p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/guests.png" alt="The new-event form, with a list of matching people under the Guests field">
      <p align="center"><b>Guests by name.</b> People you meet most come first. Groups and new colleagues work too.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/screenshots/free_people.png" alt="Free time: open gaps over the next two weeks that suit you and Sam">
      <p align="center"><b>Free time.</b> Gaps that suit you <i>and</i> the people you add. <code>Enter</code> books one.</p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/screenshots/agenda.png" alt="The agenda: the next two weeks of events in one list">
      <p align="center"><b>Agenda.</b> The next two weeks in one list. <code>A</code> switches between it and the day view.</p>
    </td>
  </tr>
  <tr>
    <td colspan="2" valign="top">
      <img src="docs/screenshots/week.png" alt="The week view: a column per day, time down the side, events in their colours">
      <p align="center"><b>Week view.</b> The whole week as a grid. <code>w</code> switches between it and the day view.</p>
    </td>
  </tr>
</table>

## Getting started

Setup takes about ten minutes, once. You need **Linux** or **macOS**, and a **Google account**.

### 1. Install TCALI

**Download it.** This puts the `tcali` command in `~/.local/bin`.

On Linux (any distribution, on a normal x86_64 PC):

```sh
mkdir -p ~/.local/bin && curl -fsSL https://github.com/herschel21/tcali/releases/latest/download/tcali-linux-x86_64.tar.gz | tar xz -C ~/.local/bin tcali
```

On a Mac with Apple silicon (M1 or later):

```sh
mkdir -p ~/.local/bin && curl -fsSL https://github.com/herschel21/tcali/releases/latest/download/tcali-macos-arm64.tar.gz | tar xz -C ~/.local/bin tcali
```

On a Mac, use this command rather than downloading the file in your browser: macOS blocks programs downloaded by a browser unless they are signed by an Apple developer account, and TCALI isn't.

Check it with `tcali --version`. If the terminal says *command not found*, add `~/.local/bin` to your PATH: run `echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc` (or `~/.bashrc`) and open a new terminal.

<details>
<summary><b>Linux on ARM, an Intel Mac, or the very latest code: build it with Rust</b></summary>

<br>

Install Rust (and open a new terminal afterwards), then TCALI:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
cargo install --git https://github.com/herschel21/tcali.git
```

</details>

### 2. Create your Google sign-in key

Google only lets an app read your calendar if it has a sign-in key (an "OAuth client"). You make your own for free in the Google Cloud Console. If someone in your organization already made one, they can give you their `credentials.json`, and you can skip to step 3.

<details>
<summary><b>Show me how</b> (about 5 minutes)</summary>

<br>

At [console.cloud.google.com](https://console.cloud.google.com), signed in with the account whose calendar you want:

1. **Create a project.** In the project picker at the top, choose *New project*, call it `TCALI` and select it.
2. **Turn on the Calendar API.** Go to *APIs & Services → Library*, search for **Google Calendar API** and press *Enable*.
3. **Describe the app.** Open *Google Auth Platform* (in older consoles, *OAuth consent screen*) and press *Get started*. Enter a name (`TCALI`) and your email address. For *Audience*:
   - choose **Internal** if you have a work (Google Workspace) account;
   - otherwise choose **External**, then add your own Google account under *Audience → Test users*.
4. **Create the client.** Open *Clients → Create client*, choose **Desktop app**, and press *Create*.
5. **Download it.** Press *Download JSON* and rename the file to **`credentials.json`**.

> **Tip:** an *External* app that is still in testing makes you sign in again every 7 days. To avoid that, publish it under *Audience → Publish app*.

</details>

### 3. Put the key in TCALI's folder

TCALI keeps its few files in one folder. To see where it is, run:

```sh
tcali --dir
```

It is `~/.config/tcali` (or `$XDG_CONFIG_HOME/tcali` if you set that). Move `credentials.json` there:

```sh
mkdir -p "$(tcali --dir)" && mv ~/Downloads/credentials.json "$(tcali --dir)/"
```

### 4. Run it

```sh
tcali
```

Your browser opens on Google's sign-in page:
1. Choose your account.
2. If Google says it *hasn't verified this app*, that's expected, because it's the app you just made: choose *Continue*.
3. Allow access to your calendar.

Back in the terminal, your calendar loads. That's it 🎉 Press `?` at any time to see every key.

## Everyday keys

| Key | What it does |
|---|---|
| `j` `k` &nbsp;or&nbsp; `↓` `↑` | move between events |
| `Enter` | event details |
| `J` | **join the call** that's on now or starting soon |
| `o` | join the selected event's call |
| `[` `]` | previous / next day |
| `h` `l` &nbsp;or&nbsp; `←` `→` | previous / next week |
| `t` | back to today |
| `n` | new event |
| `a` | quick add in plain English: `Lunch with Sam tomorrow 1pm` |
| `e` `d` | edit / delete |
| `m` | move: `↑` `↓` 15 minutes, `←` `→` a day, `Enter` saves |
| `N` | meeting notes in your editor |
| `D` | duplicate: a new event like the selected one |
| `w` | week view: the whole week as a grid |
| `A` | agenda: the next two weeks |
| `f` | find free time (`Tab` to add people) |
| `F` | follow-up: book the next meeting with the same people |
| `/` | search |
| `c` | choose which calendars to show |
| `?` | all keys |
| `q` | quit |

<details>
<summary><b>Typing dates and times</b></summary>

<br>

In the event form, type times loosely. TCALI shows how it read each one (`→ Thu 05 Feb 2026, 14:30`), so you can check before saving.

| Field | You can type |
|---|---|
| Start | `14:30` · `2pm` · `noon` · `tomorrow 9am` · `fri 3pm` · `5 feb 10:00` |
| End | any of those, or a length: `+30m` · `+1h` · `+1h30m` · `+90` |
| All-day | `fri` · `5 feb` · `2026-02-05`; end `+3d` for three days |

A new event for today starts at the next half hour. `[` and `]` move a time by 15 minutes.

</details>

<details>
<summary><b>Adding guests by name</b></summary>

<br>

In *Guests* (or in free time, after `Tab`), start typing a name. A list of matching people opens:

- **People from your events** over the past year, most-met first.
- **Your groups**: `design` adds everyone in it.
- **A guess for a colleague you haven't met yet:** `ravi` offers `ravi@yourcompany.com`. TCALI never guesses on public addresses like gmail.com.

`↑`/`↓` choose, `Tab` or `Enter` adds, `Esc` closes the list. A full email address works too.

To take someone off, press `←` to highlight them (again to go further back) and `Backspace`; press `o` instead to make them an optional guest. To make the people in the field a group, press `Ctrl-G` and type a name. Next time, typing that name adds them all.

</details>

## Settings

All optional. Create `settings.toml` in TCALI's folder (`tcali --dir`):

```toml
work_hours = "9-18"      # your working hours, for free time and new events
remind_minutes = 5       # reminder before each meeting (0 = off, up to 1440)
agenda_days = 14         # how many days the agenda shows
start_in_agenda = false  # open in the agenda instead of the day view
meet_by_default = false  # tick "Google Meet" on new events
second_zone = "America/Los_Angeles"  # show times there too
second_zone_label = "LA"             # its short name: type "9am LA"

# Groups you can add by name, as guests or in free time
[groups]
design = "priya@example.com, sam@example.com, alex@example.com"
```

If a line has a mistake, TCALI tells you at the top of the screen and uses the rest. Groups you save with `Ctrl-G` are added to this file for you.

## Your privacy

TCALI connects only to Google, and everything it keeps stays in its folder on your computer:

| File | What it is |
|---|---|
| `credentials.json` | the sign-in key you made. It identifies the app, not you. |
| `token.json` | your sign-in. **Never share this file.** |
| `cache.json` | a saved copy of your events (plus the past year's guest lists and the meeting rooms it has seen, for picking them by name), so TCALI opens instantly and works offline |
| `calendars.json`, `settings.toml` | your choices |
| `notes/` | your meeting notes (`N`), one Markdown file per meeting. They never go to Google. |

TCALI asks Google only for what it uses: your events, the list of your calendars, and when people and rooms are free. It can't change who your calendars are shared with or delete whole calendars.

Only your user account can read your sign-in and saved events. To withdraw access at any time, remove TCALI at [myaccount.google.com/permissions](https://myaccount.google.com/permissions) and delete `token.json`.

## Something not working?

- **"Google: not connected — put credentials.json in …"**: the file isn't in the folder the message names. Browsers often save it as `client_secret_….json`, so rename it.
- **"Access blocked" when signing in**: your app is *External*, and your account isn't one of its test users. Add it (step 2.3).
- **Asked to sign in again after a week**: see the tip in step 2.
- **On a Mac, colours look slightly off**: the Mac's own Terminal app shows only 256 colours, so TCALI uses the nearest ones. For the exact calendar colours, use a terminal such as iTerm2, Ghostty, WezTerm or Kitty.
- **On a Mac, no reminders appear**: macOS shows them as coming from *Script Editor*. Allow its notifications in System Settings → Notifications → Script Editor.
- **Updating:** run the download command from step 1 again (or `cargo install --force --git https://github.com/herschel21/tcali.git` if you built it). You stay signed in. New versions are listed on the [releases page](https://github.com/herschel21/tcali/releases).

## The full guide

Everything else (repeating events, answering invitations, reminders, every key and more troubleshooting) is in the **[user guide (PDF)](docs/manual/tcali-manual.pdf)**.

---

<details>
<summary><b>For developers</b></summary>

<br>

```sh
git clone https://github.com/herschel21/tcali.git && cd tcali
cargo run --release   # the app
cargo test            # offline: no Google access needed
cargo clippy --all-targets
```

- Every push to GitHub runs [CI](.github/workflows/ci.yml): formatting, clippy (warnings fail), the tests on Linux and macOS in four timezones, and the oldest supported Rust (1.88, `rust-version` in `Cargo.toml`).
- `tests/app/` runs the whole app against a fake Google, with a fixed "today", so results never depend on the date or timezone.
- `tests/google_api.rs` runs the real API client against a local mock of the Google Calendar API.
- Testing against a real calendar is done by hand: see [docs/google-calendar-manual-test.md](docs/google-calendar-manual-test.md).
- How the code fits together: [UNDERSTANDING.md](UNDERSTANDING.md).
- The user guide is LaTeX: run `latexmk -lualatex tcali-manual.tex` in `docs/manual`.
- `scripts/screenshots.sh` redraws the screenshots (the README's PNGs and the guide's screens) from the real UI with demo data. It needs Chrome or Chromium and Python with Pillow.
- `TCALI_DIR=/some/folder` uses another app folder, which is handy for testing with an empty one.
- `tcali-cli` is the original menu-driven tool (list, create, delete).

</details>
