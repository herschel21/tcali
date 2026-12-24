//! Repeating events: which occurrences an edit, delete or answer is for.

use super::*;

/// Which occurrences of a repeating event an action applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    This,
    Following,
    All,
}

impl Scope {
    pub fn label(self) -> &'static str {
        match self {
            Scope::This => "This event",
            Scope::Following => "This and following events",
            Scope::All => "All events",
        }
    }
}

/// What to do once the user picks occurrences.
#[derive(Debug, Clone, PartialEq)]
pub enum ScopeAction {
    Edit,
    Delete,
    /// RSVP: `accepted`, `tentative` or `declined`, and a note.
    Respond(String, Option<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScopeState {
    pub action: ScopeAction,
    pub row: Row,
    pub choices: Vec<Scope>,
    pub cursor: usize,
}

impl App {
    /// Ask which occurrences of a repeating event an action is for.
    pub(super) fn ask_scope(&mut self, action: ScopeAction, row: Row) {
        let choices = match action {
            ScopeAction::Delete => vec![Scope::This, Scope::Following, Scope::All],
            _ => vec![Scope::This, Scope::All],
        };
        self.modal = Some(Modal::Scope(ScopeState {
            action,
            row,
            choices,
            cursor: 0,
        }));
    }

    pub(super) fn scope_key(&mut self, key: KeyEvent) {
        let Some(Modal::Scope(s)) = &mut self.modal else {
            return;
        };
        let n = s.choices.len();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Tab => s.cursor = (s.cursor + 1) % n,
            KeyCode::Char('k') | KeyCode::Up | KeyCode::BackTab => {
                s.cursor = (s.cursor + n - 1) % n
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                let s = s.clone();
                self.modal = None;
                self.run_scoped(s.action, &s.row, s.choices[s.cursor]);
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('n') => self.modal = None,
            _ => {}
        }
    }

    pub(super) fn run_scoped(&mut self, action: ScopeAction, row: &Row, scope: Scope) {
        let cal = row.calendar.clone();
        let series = row
            .event
            .recurring_event_id
            .clone()
            .unwrap_or_else(|| row.id.clone());
        let target = if scope == Scope::All {
            series.clone()
        } else {
            row.id.clone()
        };
        match (action, scope) {
            (ScopeAction::Edit, _) => self.submit(
                Job::LoadForEdit {
                    cal,
                    id: row.id.clone(),
                    series: (scope == Scope::All).then_some(series),
                },
                "Loading event…",
            ),
            (ScopeAction::Delete, Scope::Following) => {
                let from = row
                    .event
                    .original_start
                    .clone()
                    .unwrap_or_else(|| row.event.start.clone());
                self.submit(
                    Job::EndSeries {
                        cal,
                        series_id: series,
                        from,
                    },
                    "Deleting this and following events…",
                );
            }
            (ScopeAction::Delete, _) => self.submit(
                Job::Delete {
                    cal,
                    id: target,
                    scope,
                },
                "Deleting…",
            ),
            (ScopeAction::Respond(status, note), _) => self.submit(
                Job::Respond {
                    cal,
                    id: target,
                    status,
                    note,
                },
                "Sending your answer…",
            ),
        }
    }
}
