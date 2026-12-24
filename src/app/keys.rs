//! Key handling outside the dialogs (each dialog has its own handler).

use super::*;

impl App {
    pub fn handle_key(&mut self, key: KeyEvent) {
        self.notice = None;
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.quit = true;
            return;
        }
        match self.modal {
            Some(Modal::Form(_)) => {
                self.form_key(key);
                // A room picked or offered: is it free then?
                return self.ask_room_busy();
            }
            Some(Modal::ConfirmDelete(_)) => return self.confirm_key(key),
            Some(Modal::Details(_)) => return self.details_key(key),
            Some(Modal::Help(_)) => return self.help_key(key),
            Some(Modal::QuickAdd(_)) => return self.quick_add_key(key),
            Some(Modal::Calendars(_)) => return self.calendars_key(key),
            Some(Modal::Scope(_)) => return self.scope_key(key),
            Some(Modal::Search(_)) => return self.search_key(key),
            Some(Modal::Free(_)) => return self.free_key(key),
            Some(Modal::Move(_)) => return self.move_key(key),
            Some(Modal::DeclineNote(_)) => return self.decline_note_key(key),
            None => {}
        }
        let handled = match self.focus {
            Focus::Calendar => self.calendar_key(key),
            Focus::Strip => self.strip_key(key),
            Focus::Events => false,
        };
        if !handled {
            self.global_key(key);
        }
        self.ensure_window();
    }

    pub(super) fn help_key(&mut self, key: KeyEvent) {
        let Some(Modal::Help(scroll)) = &mut self.modal else {
            return;
        };
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => *scroll = scroll.saturating_add(1),
            KeyCode::Char('k') | KeyCode::Up => *scroll = scroll.saturating_sub(1),
            _ => self.modal = None,
        }
    }

    pub(super) fn calendar_key(&mut self, key: KeyEvent) -> bool {
        let c = self.cal_cursor;
        match key.code {
            KeyCode::Char('h') | KeyCode::Left => self.move_cal_cursor(c - Duration::days(1)),
            KeyCode::Char('l') | KeyCode::Right => self.move_cal_cursor(c + Duration::days(1)),
            KeyCode::Char('k') | KeyCode::Up => self.move_cal_cursor(c - Duration::days(7)),
            KeyCode::Char('j') | KeyCode::Down => self.move_cal_cursor(c + Duration::days(7)),
            KeyCode::PageUp | KeyCode::PageDown => {
                let delta = if key.code == KeyCode::PageUp { -1 } else { 1 };
                let (y, m) = model::add_months(c.year(), c.month(), delta);
                let day = c.day().min(model::days_in_month(y, m));
                self.move_cal_cursor(NaiveDate::from_ymd_opt(y, m, day).expect("clamped day"));
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.select_day(c);
                self.focus = Focus::Events;
            }
            KeyCode::Esc | KeyCode::BackTab => {
                self.focus = Focus::Events;
                self.show_month_of(self.selected_day);
            }
            KeyCode::Tab => {
                self.focus = Focus::Strip;
                self.show_month_of(self.selected_day);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn strip_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Char('h') | KeyCode::Left => self.step_day(-1),
            KeyCode::Char('l') | KeyCode::Right => self.step_day(1),
            KeyCode::Enter | KeyCode::Esc | KeyCode::Tab => self.focus = Focus::Events,
            KeyCode::BackTab => self.enter_calendar(),
            _ => return false,
        }
        true
    }

    pub(super) fn global_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                if self.cursor > 0 {
                    self.set_cursor(self.cursor - 1);
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.cursor + 1 < self.view().len() {
                    self.set_cursor(self.cursor + 1);
                }
            }
            KeyCode::Char('[') => self.step_day(-1),
            KeyCode::Char(']') => self.step_day(1),
            KeyCode::Left | KeyCode::Char('h') => self.step_day(-7),
            KeyCode::Right | KeyCode::Char('l') => self.step_day(7),
            KeyCode::PageUp => self.navigate_month(-1),
            KeyCode::PageDown => self.navigate_month(1),
            KeyCode::Char('t') | KeyCode::Char('g') => self.select_day(self.today),
            KeyCode::Tab => self.enter_calendar(),
            KeyCode::BackTab | KeyCode::Esc => self.focus = Focus::Events,
            KeyCode::Enter | KeyCode::Char('v') => self.show_details(),
            KeyCode::Char('o') => self.join_selected(),
            KeyCode::Char('J') => self.join_next(),
            KeyCode::Char('n') => self.new_event(),
            KeyCode::Char('a') => self.quick_add(),
            KeyCode::Char('c') => self.open_calendars(),
            KeyCode::Char('/') => self.open_search(),
            KeyCode::Char('A') => self.toggle_agenda(),
            KeyCode::Char('w') => self.toggle_week(),
            KeyCode::Char('f') => self.open_free(),
            KeyCode::Char('e') => self.edit_event(),
            KeyCode::Char('d') => self.delete_event(),
            KeyCode::Char('D') => self.duplicate_event(),
            KeyCode::Char('F') => self.follow_up(),
            KeyCode::Char('m') | KeyCode::Char('M') => self.move_event(),
            KeyCode::Char('N') => self.open_notes(),
            KeyCode::Char('r') => self.refresh(),
            KeyCode::Char('?') => self.modal = Some(Modal::Help(0)),
            KeyCode::Char('q') => self.quit = true,
            _ => {}
        }
    }
}
