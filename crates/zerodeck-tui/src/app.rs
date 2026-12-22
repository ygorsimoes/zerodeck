//! Dashboard state machine: tabs, selection, help, confirmation modal and pending requests.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::model::{Action, DoctorReport, Load, QamStatus, Status};
use crate::theme::Theme;

const LOG_PAGE: usize = 10;

/// Dashboard tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    /// Overview panels.
    Dashboard,
    /// Doctor checks.
    Diagnostic,
    /// Native QAM mode and probe state.
    Qam,
    /// Service logs.
    Logs,
    /// Selectable controller actions.
    Actions,
}

impl Tab {
    /// Every tab, in display order.
    pub const ALL: [Self; 5] = [
        Self::Dashboard,
        Self::Diagnostic,
        Self::Qam,
        Self::Logs,
        Self::Actions,
    ];

    /// Tab title.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Dashboard => "Dashboard",
            Self::Diagnostic => "Diagnóstico",
            Self::Qam => "QAM",
            Self::Logs => "Logs",
            Self::Actions => "Ações",
        }
    }

    /// Position in the tab bar.
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Dashboard => 0,
            Self::Diagnostic => 1,
            Self::Qam => 2,
            Self::Logs => 3,
            Self::Actions => 4,
        }
    }

    /// Next tab, wrapping around.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Dashboard => Self::Diagnostic,
            Self::Diagnostic => Self::Qam,
            Self::Qam => Self::Logs,
            Self::Logs => Self::Actions,
            Self::Actions => Self::Dashboard,
        }
    }

    /// Previous tab, wrapping around.
    #[must_use]
    pub const fn previous(self) -> Self {
        match self {
            Self::Dashboard => Self::Actions,
            Self::Diagnostic => Self::Dashboard,
            Self::Qam => Self::Diagnostic,
            Self::Logs => Self::Qam,
            Self::Actions => Self::Logs,
        }
    }
}

/// Interactive dashboard application state.
#[derive(Debug, Clone)]
pub struct App {
    theme: Theme,
    tab: Tab,
    status: Load<Status>,
    doctor: Load<DoctorReport>,
    qam: Load<QamStatus>,
    logs: Load<String>,
    logs_scroll: usize,
    action_selected: usize,
    confirm: Option<Action>,
    help_open: bool,
    message: Option<String>,
    error: Option<String>,
    probe: Option<String>,
    pending_action: Option<Action>,
    refresh_requested: bool,
    should_quit: bool,
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

impl App {
    /// Builds an app with every resource loading and the brand theme resolved from `NO_COLOR`.
    #[must_use]
    pub fn new() -> Self {
        Self::with_theme(Theme::from_env())
    }

    /// Builds an app with an explicit theme.
    #[must_use]
    pub fn with_theme(theme: Theme) -> Self {
        Self {
            theme,
            tab: Tab::Dashboard,
            status: Load::Loading,
            doctor: Load::Loading,
            qam: Load::Loading,
            logs: Load::Loading,
            logs_scroll: 0,
            action_selected: 0,
            confirm: None,
            help_open: false,
            message: None,
            error: None,
            probe: None,
            pending_action: None,
            refresh_requested: false,
            should_quit: false,
        }
    }

    /// Active theme.
    #[must_use]
    pub const fn theme(&self) -> Theme {
        self.theme
    }

    /// Current tab.
    #[must_use]
    pub const fn tab(&self) -> Tab {
        self.tab
    }

    /// Status load state.
    #[must_use]
    pub const fn status(&self) -> &Load<Status> {
        &self.status
    }

    /// Doctor load state.
    #[must_use]
    pub const fn doctor(&self) -> &Load<DoctorReport> {
        &self.doctor
    }

    /// QAM load state.
    #[must_use]
    pub const fn qam(&self) -> &Load<QamStatus> {
        &self.qam
    }

    /// Logs load state.
    #[must_use]
    pub const fn logs(&self) -> &Load<String> {
        &self.logs
    }

    /// Log scroll offset (lines from the top).
    #[must_use]
    pub const fn logs_scroll(&self) -> usize {
        self.logs_scroll
    }

    /// Selected action index.
    #[must_use]
    pub const fn action_selected(&self) -> usize {
        self.action_selected
    }

    /// Selected action.
    #[must_use]
    pub fn selected_action(&self) -> Option<Action> {
        Action::ALL.get(self.action_selected).copied()
    }

    /// Action awaiting confirmation, if the modal is open.
    #[must_use]
    pub const fn confirm_action(&self) -> Option<Action> {
        self.confirm
    }

    /// Whether the help overlay is open.
    #[must_use]
    pub const fn help_open(&self) -> bool {
        self.help_open
    }

    /// Current informational message.
    #[must_use]
    pub fn message(&self) -> Option<&str> {
        self.message.as_deref()
    }

    /// Current error message.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Last QAM probe state.
    #[must_use]
    pub fn probe(&self) -> Option<&str> {
        self.probe.as_deref()
    }

    /// Whether the user asked to quit.
    #[must_use]
    pub const fn should_quit(&self) -> bool {
        self.should_quit
    }

    /// Replaces the status load state.
    pub fn set_status(&mut self, status: Load<Status>) {
        self.status = status;
    }

    /// Replaces the doctor load state.
    pub fn set_doctor(&mut self, doctor: Load<DoctorReport>) {
        self.doctor = doctor;
    }

    /// Replaces the QAM load state.
    pub fn set_qam(&mut self, qam: Load<QamStatus>) {
        self.qam = qam;
    }

    /// Replaces the logs load state and resets the scroll offset.
    pub fn set_logs(&mut self, logs: Load<String>) {
        self.logs = logs;
        self.logs_scroll = 0;
    }

    /// Records the last QAM probe state.
    pub fn set_probe(&mut self, probe: Option<String>) {
        self.probe = probe;
    }

    /// Shows an informational message and clears any error.
    pub fn set_message(&mut self, message: impl Into<String>) {
        self.message = Some(message.into());
        self.error = None;
    }

    /// Shows an error message and clears any informational message.
    pub fn set_error(&mut self, error: impl Into<String>) {
        self.error = Some(error.into());
        self.message = None;
    }

    /// Clears the transient notice line.
    pub fn clear_notice(&mut self) {
        self.message = None;
        self.error = None;
    }

    /// Takes the pending refresh request, if any.
    pub fn take_refresh_request(&mut self) -> bool {
        std::mem::take(&mut self.refresh_requested)
    }

    /// Takes the pending action request, if any.
    pub fn take_action_request(&mut self) -> Option<Action> {
        self.pending_action.take()
    }

    /// Handles one terminal key event.
    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c' | 'C'))
        {
            self.should_quit = true;
            return;
        }
        if self.help_open {
            match key.code {
                KeyCode::Esc | KeyCode::Char('?') => self.help_open = false,
                KeyCode::Char('q') => self.should_quit = true,
                _ => {}
            }
            return;
        }
        if let Some(action) = self.confirm {
            match key.code {
                KeyCode::Enter | KeyCode::Char('y' | 'Y') => {
                    self.confirm = None;
                    self.pending_action = Some(action);
                }
                KeyCode::Esc | KeyCode::Char('n' | 'N') => {
                    self.confirm = None;
                    self.set_message(format!("Ação cancelada: {}", action.label()));
                }
                _ => {}
            }
            return;
        }
        match key.code {
            KeyCode::Char('q') => {
                self.should_quit = true;
                return;
            }
            KeyCode::Char('?') => {
                self.help_open = true;
                return;
            }
            KeyCode::Char('r') => {
                self.refresh_requested = true;
                self.set_message("Recarregando dados...");
                return;
            }
            KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.tab = self.tab.previous();
                return;
            }
            KeyCode::Tab | KeyCode::Right => {
                self.tab = self.tab.next();
                return;
            }
            KeyCode::BackTab | KeyCode::Left => {
                self.tab = self.tab.previous();
                return;
            }
            KeyCode::Esc => {
                self.clear_notice();
                return;
            }
            _ => {}
        }
        match self.tab {
            Tab::Actions => self.handle_actions_key(key),
            Tab::Logs => self.handle_logs_key(key),
            Tab::Dashboard | Tab::Diagnostic | Tab::Qam => {}
        }
    }

    fn handle_actions_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.action_selected = self.action_selected.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.action_selected =
                    (self.action_selected + 1).min(Action::ALL.len().saturating_sub(1));
            }
            KeyCode::Home => self.action_selected = 0,
            KeyCode::End => self.action_selected = Action::ALL.len().saturating_sub(1),
            KeyCode::Enter => self.activate_selected(),
            _ => {}
        }
    }

    fn activate_selected(&mut self) {
        let Some(action) = self.selected_action() else {
            return;
        };
        self.clear_notice();
        if action.destructive() {
            self.confirm = Some(action);
        } else {
            self.pending_action = Some(action);
        }
    }

    fn handle_logs_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.scroll_logs_up(1),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_logs_down(1),
            KeyCode::PageUp => self.scroll_logs_up(LOG_PAGE),
            KeyCode::PageDown => self.scroll_logs_down(LOG_PAGE),
            KeyCode::Home => self.logs_scroll = 0,
            KeyCode::End => self.logs_scroll = self.logs_line_count().saturating_sub(1),
            _ => {}
        }
    }

    fn logs_line_count(&self) -> usize {
        match &self.logs {
            Load::Ready(text) => text.lines().count(),
            Load::Loading | Load::Failed(_) => 0,
        }
    }

    fn scroll_logs_up(&mut self, amount: usize) {
        self.logs_scroll = self.logs_scroll.saturating_sub(amount);
    }

    fn scroll_logs_down(&mut self, amount: usize) {
        let max = self.logs_line_count().saturating_sub(1);
        self.logs_scroll = self.logs_scroll.saturating_add(amount).min(max);
    }
}

#[cfg(test)]
mod tests {
    use super::{App, Tab};
    use crate::model::{Action, Load};
    use crate::theme::Theme;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn app() -> App {
        App::with_theme(Theme::color())
    }

    #[test]
    fn tabs_cycle_with_tab_arrows_and_shift_tab() {
        let mut app = app();
        assert_eq!(app.tab(), Tab::Dashboard);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.tab(), Tab::Diagnostic);
        app.handle_key(key(KeyCode::Right));
        assert_eq!(app.tab(), Tab::Qam);
        app.handle_key(key(KeyCode::Left));
        assert_eq!(app.tab(), Tab::Diagnostic);
        app.handle_key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE));
        assert_eq!(app.tab(), Tab::Dashboard);
        app.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::SHIFT));
        assert_eq!(app.tab(), Tab::Actions);
    }

    #[test]
    fn actions_require_confirmation_only_when_destructive() {
        let mut app = app();
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.tab(), Tab::Actions);
        assert_eq!(app.selected_action(), Some(Action::UpdateCheck));

        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.confirm_action(), None);
        assert_eq!(app.take_action_request(), Some(Action::UpdateCheck));
        assert_eq!(app.take_action_request(), None);

        app.handle_key(key(KeyCode::Char('j')));
        assert_eq!(app.selected_action(), Some(Action::Upgrade));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.confirm_action(), Some(Action::Upgrade));
        assert_eq!(app.take_action_request(), None);
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.confirm_action(), None);
        assert_eq!(app.take_action_request(), None);
        assert!(app.message().unwrap_or_default().contains("cancelada"));

        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.confirm_action(), Some(Action::Upgrade));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.confirm_action(), None);
        assert_eq!(app.take_action_request(), Some(Action::Upgrade));

        app.handle_key(key(KeyCode::End));
        assert_eq!(app.selected_action(), Some(Action::QamProbe));
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.confirm_action(), None);
        assert_eq!(app.take_action_request(), Some(Action::QamProbe));

        app.handle_key(key(KeyCode::Home));
        assert_eq!(app.selected_action(), Some(Action::UpdateCheck));
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.selected_action(), Some(Action::UpdateCheck));
    }

    #[test]
    fn help_refresh_quit_and_notices() {
        let mut app = app();
        app.handle_key(key(KeyCode::Char('?')));
        assert!(app.help_open());
        app.handle_key(key(KeyCode::Char('r')));
        assert!(!app.take_refresh_request());
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.help_open());
        app.handle_key(key(KeyCode::Char('r')));
        assert!(app.take_refresh_request());
        assert!(!app.take_refresh_request());
        assert!(app.message().unwrap_or_default().contains("Recarregando"));
        app.set_error("falhou");
        assert_eq!(app.error(), Some("falhou"));
        assert_eq!(app.message(), None);
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.error(), None);
        app.handle_key(key(KeyCode::Char('?')));
        assert!(app.help_open());
        app.handle_key(key(KeyCode::Char('?')));
        assert!(!app.help_open());
        app.handle_key(key(KeyCode::Char('q')));
        assert!(app.should_quit());
    }

    #[test]
    fn logs_scroll_with_pages_and_end() {
        let mut app = app();
        let lines = (0..25)
            .map(|index| format!("linha {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        app.set_logs(Load::Ready(lines));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.tab(), Tab::Logs);
        assert_eq!(app.logs_scroll(), 0);
        app.handle_key(key(KeyCode::PageDown));
        assert_eq!(app.logs_scroll(), 10);
        app.handle_key(key(KeyCode::PageUp));
        assert_eq!(app.logs_scroll(), 0);
        app.handle_key(key(KeyCode::Char('j')));
        assert_eq!(app.logs_scroll(), 1);
        app.handle_key(key(KeyCode::End));
        assert_eq!(app.logs_scroll(), 24);
        app.handle_key(key(KeyCode::Home));
        assert_eq!(app.logs_scroll(), 0);
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.logs_scroll(), 0);
    }

    #[test]
    fn ctrl_c_quits_even_with_help_open() {
        let mut app = app();
        app.handle_key(key(KeyCode::Char('?')));
        assert!(app.help_open());
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(app.should_quit());
    }
}
