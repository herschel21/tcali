//! The few OS side effects the UI needs: open a URL, copy to the clipboard,
//! show a notification. All stay silent on the terminal, which the TUI owns.
//! Linux, macOS and (where it is simple) Windows.

use std::io::Write;
use std::process::{Command, Stdio};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

use crate::links::is_web_url;

/// Open an http(s) URL in the default browser. Other schemes are refused.
pub fn open_url(url: &str) -> bool {
    if !is_web_url(url) {
        return false;
    }
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = Command::new("rundll32");
        c.args(["url.dll,FileProtocolHandler", url]);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        c.arg(url);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

/// Copy text to the system clipboard. Tries the platform clipboard tools,
/// then falls back to the OSC 52 terminal escape (works over SSH and in
/// most modern terminals; in tmux it needs `set -g set-clipboard on`).
/// Returns how it was copied.
pub fn copy_to_clipboard(text: &str) -> &'static str {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let tools: &[(&str, &[&str])] = if cfg!(target_os = "windows") {
        &[("clip", &[])]
    } else if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else if wayland {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    } else {
        &[
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    };
    for (tool, args) in tools {
        if pipe_to(tool, args, text) {
            return "clipboard";
        }
    }
    let mut out = std::io::stdout();
    let _ = write!(out, "\x1b]52;c;{}\x07", STANDARD.encode(text));
    let _ = out.flush();
    "terminal clipboard (OSC 52)"
}

fn pipe_to(tool: &str, args: &[&str], text: &str) -> bool {
    let Ok(mut child) = Command::new(tool)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let wrote = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(text.as_bytes()).is_ok());
    // wl-copy/xclip fork to keep serving the selection; the parent exits.
    wrote && child.wait().is_ok_and(|s| s.success())
}

/// Desktop notification: `notify-send` on Linux, `osascript` on macOS.
pub fn notify(title: &str, body: &str) -> bool {
    let mut cmd = if cfg!(target_os = "linux") {
        let mut c = Command::new("notify-send");
        c.args(notify_args(title, body));
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("osascript");
        c.args(mac_notify_args(title, body));
        c
    } else {
        return false;
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

/// `notify-send` arguments. Event text comes from other people's invites,
/// and most notification daemons read the body as markup (links, images,
/// hidden text), so the body is escaped; the title is shown as plain text.
/// Control characters go from both; the body keeps its line breaks.
fn notify_args(title: &str, body: &str) -> Vec<String> {
    let clean = |s: &str| -> String {
        s.chars()
            .filter(|c| *c == '\n' || !c.is_control())
            .collect()
    };
    let body = clean(body)
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    vec![
        "--app-name=TCALI".into(),
        "--icon=x-office-calendar".into(),
        "--".into(),
        crate::links::printable(title),
        body,
    ]
}

/// `osascript` arguments. The script is fixed; the event text goes in as
/// its arguments, never into the script, so an invite can't inject
/// AppleScript. osascript reads options only up to the first plain
/// argument, so the fixed `TCALI` before them keeps a title or body that
/// starts with `-` from being read as an option. macOS shows notifications
/// as plain text; control characters are dropped, line breaks kept.
fn mac_notify_args(title: &str, body: &str) -> Vec<String> {
    let body: String = body
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    vec![
        "-e".into(),
        "on run argv".into(),
        "-e".into(),
        "display notification (item 3 of argv) with title (item 2 of argv)".into(),
        "-e".into(),
        "end run".into(),
        "TCALI".into(),
        crate::links::printable(title),
        body,
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn refuses_non_web_urls() {
        assert!(!super::open_url("file:///etc/passwd"));
        assert!(!super::open_url("not a url"));
    }

    #[test]
    fn notification_text_is_never_markup() {
        let args = super::notify_args(
            "Sync\x1b[2J",
            "10:00 – 11:00\n<a href=\"https://evil.example\">Join</a> & <img src=\"/x\"/>\x07",
        );
        assert_eq!(args[2], "--", "event text is never an option");
        assert_eq!(args[3], "Sync[2J");
        assert_eq!(
            args[4],
            "10:00 – 11:00\n&lt;a href=\"https://evil.example\"&gt;Join&lt;/a&gt; &amp; &lt;img src=\"/x\"/&gt;"
        );
    }

    #[test]
    fn mac_notification_text_is_never_script() {
        let args = super::mac_notify_args(
            "-e\x1b[2J",
            "\" & (do shell script \"touch /tmp/x\") & \"\n10:00\x07",
        );
        // The script is fixed; nothing from the event is in it.
        let script: Vec<&str> = args.chunks(2).take(3).map(|p| p[1].as_str()).collect();
        assert_eq!(
            script,
            [
                "on run argv",
                "display notification (item 3 of argv) with title (item 2 of argv)",
                "end run"
            ]
        );
        assert!(args.chunks(2).take(3).all(|p| p[0] == "-e"));
        // A plain argument first, so the title can't be read as an option.
        assert_eq!(args[6], "TCALI");
        assert_eq!(args[7], "-e[2J");
        assert_eq!(
            args[8],
            "\" & (do shell script \"touch /tmp/x\") & \"\n10:00"
        );
        assert_eq!(args.len(), 9);
    }
}
