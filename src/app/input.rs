//! A one-line text field.

use super::*;

/// Single-line text field. `cursor` counts chars, not bytes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextInput {
    pub value: String,
    pub cursor: usize,
    /// The whole value is selected (as when tabbing into a browser field):
    /// the next character typed replaces it, Backspace / Delete clear it,
    /// and moving the cursor just deselects.
    pub selected: bool,
}

impl TextInput {
    pub fn new(value: &str) -> Self {
        TextInput {
            value: value.to_string(),
            cursor: value.chars().count(),
            selected: false,
        }
    }

    fn byte_at(&self, char_idx: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_idx)
            .map_or(self.value.len(), |(i, _)| i)
    }

    pub fn insert(&mut self, c: char) {
        let at = self.byte_at(self.cursor);
        self.value.insert(at, c);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            let at = self.byte_at(self.cursor);
            self.value.remove(at);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.value.chars().count() {
            let at = self.byte_at(self.cursor);
            self.value.remove(at);
        }
    }

    /// Select the whole value (nothing to select when it is empty).
    pub fn select_all(&mut self) {
        self.selected = !self.value.is_empty();
        self.cursor = self.value.chars().count();
    }

    /// Returns false for keys a text field does not handle.
    pub fn handle(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if std::mem::take(&mut self.selected) {
            match key.code {
                KeyCode::Char(c) if !ctrl => {
                    *self = TextInput::new(&c.to_string());
                    return true;
                }
                KeyCode::Backspace | KeyCode::Delete => {
                    *self = TextInput::default();
                    return true;
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Char('u') if ctrl => *self = TextInput::default(),
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.value.chars().count(),
            KeyCode::Char(c) if !ctrl => self.insert(c),
            KeyCode::Backspace => self.backspace(),
            KeyCode::Delete => self.delete(),
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.value.chars().count()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.value.chars().count(),
            _ => return false,
        }
        true
    }
}

/// A list of people: those already chosen (addresses, shown by name), then
/// what is being typed. The app shows matching people under it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PeopleInput {
    /// Chosen addresses, in order.
    pub chosen: Vec<String>,
    /// What is being typed: part of a name, or addresses.
    pub text: TextInput,
    /// The highlighted suggestion.
    pub pick: usize,
    /// Esc hid the suggestions; typing shows them again.
    pub hidden: bool,
    /// A chosen person highlighted with ←, to remove with Backspace.
    pub sel: Option<usize>,
    /// Ctrl-G: the name to save everyone in the field under, as a group.
    pub naming: Option<TextInput>,
    /// Optional people (lowercase addresses), marked with `o`.
    pub optional: Vec<String>,
}

/// Can `c` be part of a group's name (a settings.toml key)?
pub fn group_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '_'
}

impl PeopleInput {
    pub fn from_emails(emails: &[String]) -> Self {
        PeopleInput {
            chosen: emails.to_vec(),
            ..Default::default()
        }
    }

    /// Everyone in the field: those chosen, then any addresses typed, each
    /// once.
    pub fn emails(&self) -> Vec<String> {
        let mut out = self.chosen.clone();
        for e in split_guests(&self.text.value) {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(&e)) {
                out.push(e);
            }
        }
        out
    }

    /// What to suggest people for: the text after the last comma.
    pub fn query(&self) -> &str {
        self.text
            .value
            .rsplit([',', ';'])
            .next()
            .unwrap_or("")
            .trim()
    }

    /// Choose `emails` in place of the query (text typed before it stays).
    pub fn choose(&mut self, emails: Vec<String>) {
        let before = match self.text.value.rfind([',', ';']) {
            Some(i) => format!("{}, ", self.text.value[..i].trim_end()),
            None => String::new(),
        };
        self.text = TextInput::new(&before);
        for e in emails {
            if !self.chosen.iter().any(|c| c.eq_ignore_ascii_case(&e)) {
                self.chosen.push(e);
            }
        }
        self.pick = 0;
        self.hidden = false;
    }

    pub fn is_optional(&self, email: &str) -> bool {
        self.optional.contains(&email.to_ascii_lowercase())
    }

    /// Mark (or unmark) someone optional.
    pub fn set_optional(&mut self, email: &str, on: bool) {
        let e = email.to_ascii_lowercase();
        self.optional.retain(|o| *o != e);
        if on {
            self.optional.push(e);
        }
    }

    /// The optional people in the field, as written.
    pub fn optional_emails(&self) -> Vec<String> {
        self.emails()
            .into_iter()
            .filter(|e| self.is_optional(e))
            .collect()
    }

    /// Everyone in the field who isn't optional.
    pub fn required_emails(&self) -> Vec<String> {
        self.emails()
            .into_iter()
            .filter(|e| !self.is_optional(e))
            .collect()
    }

    /// The addresses in the field (what typed text isn't one is left out).
    pub fn valid_emails(&self) -> Vec<String> {
        self.emails()
            .into_iter()
            .filter(|e| looks_like_email(e))
            .collect()
    }

    /// ←/→ over the chosen people, and Backspace / Delete on the one
    /// highlighted. `None`: not such a key, or nobody highlighted.
    fn handle_sel(&mut self, key: KeyEvent) -> Option<()> {
        let n = self.chosen.len();
        match (key.code, self.sel) {
            (KeyCode::Left, None) if n > 0 && self.text.cursor == 0 => self.sel = Some(n - 1),
            (KeyCode::Left, Some(i)) => self.sel = Some(i.saturating_sub(1)),
            (KeyCode::Right, Some(i)) => self.sel = (i + 1 < n).then_some(i + 1),
            (KeyCode::Backspace, Some(i)) => {
                self.chosen.remove(i);
                self.sel = (!self.chosen.is_empty()).then(|| i.saturating_sub(1));
            }
            (KeyCode::Delete, Some(i)) => {
                self.chosen.remove(i);
                self.sel = (i < self.chosen.len()).then_some(i);
            }
            (KeyCode::Esc, Some(_)) => self.sel = None,
            (KeyCode::Char('o'), Some(i)) => {
                let email = self.chosen[i].clone();
                let on = !self.is_optional(&email);
                self.set_optional(&email, on);
            }
            _ => return None,
        }
        Some(())
    }

    /// A key typed in the field; false for keys it doesn't use (Tab, Enter,
    /// arrows up and down…).
    pub fn handle(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.handle_sel(key).is_some() {
            self.prune_optional();
            return true;
        }
        // Any other key goes back to typing.
        if self.sel.take().is_some() && matches!(key.code, KeyCode::Left | KeyCode::Right) {
            return true;
        }
        match key.code {
            // Backspace at the start removes the last person, whole.
            KeyCode::Backspace if self.text.value.is_empty() && !self.chosen.is_empty() => {
                self.chosen.pop();
            }
            KeyCode::Char('u') if ctrl && self.text.value.is_empty() => self.chosen.clear(),
            // A comma or space after a full address makes it a person.
            KeyCode::Char(',' | ';' | ' ') if !ctrl && looks_like_email(self.query()) => {
                let email = self.query().to_string();
                self.choose(vec![email]);
            }
            KeyCode::Char(' ') if self.text.value.trim().is_empty() => {}
            _ => {
                if !self.text.handle(key) {
                    return false;
                }
            }
        }
        self.prune_optional();
        self.pick = 0;
        self.hidden = false;
        true
    }

    /// Forget optional marks of people no longer chosen.
    fn prune_optional(&mut self) {
        let chosen: Vec<String> = self.chosen.iter().map(|c| c.to_ascii_lowercase()).collect();
        self.optional.retain(|o| chosen.contains(o));
    }
}
