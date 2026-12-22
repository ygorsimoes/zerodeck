//! Crossterm event loop and terminal lifecycle for the dashboard.

use std::io::{IsTerminal as _, Write as _};
use std::panic::PanicHookInfo;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::cursor::{Hide, Show};
use ratatui::crossterm::event::{self, Event};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

use crate::app::App;
use crate::model::{Action, Load, QamStatus};
use crate::ui::render_app;

/// Error returned when the dashboard is started without an interactive terminal.
pub const NOT_A_TERMINAL_MESSAGE: &str =
    "dashboard requires an interactive terminal; use `zerodeck status --json`";

static ALTERNATE_SCREEN_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Data and command bridge implemented by the binary that owns the controller.
pub trait Backend {
    /// Reloads status, diagnostics and logs into `app`.
    ///
    /// This path is unprivileged and must never run `sudo`; QAM status is loaded separately
    /// through [`Backend::load_qam`] only after an explicit authorized request.
    fn load(&mut self, app: &mut App);
    /// Executes one confirmed action with inherited stdio.
    fn execute(&mut self, action: Action) -> Result<(), String>;
    /// Human-readable command line shown before executing an action.
    fn command_line(&self, action: Action) -> String;
    /// Loads QAM status through the privileged controller path.
    fn load_qam(&mut self) -> Load<QamStatus>;
    /// Human-readable command line for the privileged QAM status query.
    fn qam_command_line(&self) -> String;
}

type PanicHook = dyn Fn(&PanicHookInfo<'_>) + Send + Sync + 'static;

struct PanicHookGuard {
    previous: Option<Arc<PanicHook>>,
}

impl PanicHookGuard {
    fn install() -> Self {
        let previous = std::panic::take_hook();
        let previous: Arc<PanicHook> = Arc::from(previous);
        let chained = Arc::clone(&previous);
        std::panic::set_hook(Box::new(move |info| {
            if ALTERNATE_SCREEN_ACTIVE.load(Ordering::SeqCst) {
                restore_terminal();
            } else {
                let _ = disable_raw_mode();
            }
            chained(info);
        }));
        Self {
            previous: Some(previous),
        }
    }
}

impl Drop for PanicHookGuard {
    fn drop(&mut self) {
        if let Some(previous) = self.previous.take() {
            std::panic::set_hook(Box::new(move |info| previous(info)));
        }
    }
}

struct TerminalState;

impl TerminalState {
    fn enter() -> Result<Self, String> {
        enable_raw_mode().map_err(|error| format!("failed to enable raw mode: {error}"))?;
        let state = Self;
        let mut stdout = std::io::stdout();
        execute!(stdout, EnterAlternateScreen)
            .map_err(|error| format!("failed to enter alternate screen: {error}"))?;
        ALTERNATE_SCREEN_ACTIVE.store(true, Ordering::SeqCst);
        execute!(stdout, Hide).map_err(|error| format!("failed to hide cursor: {error}"))?;
        Ok(state)
    }
}

impl Drop for TerminalState {
    fn drop(&mut self) {
        restore_terminal();
    }
}

struct Screen {
    terminal: Terminal<CrosstermBackend<std::io::Stdout>>,
    _state: TerminalState,
}

impl Screen {
    fn enter() -> Result<Self, String> {
        let state = TerminalState::enter()?;
        let backend = CrosstermBackend::new(std::io::stdout());
        let terminal = Terminal::new(backend)
            .map_err(|error| format!("failed to initialize terminal: {error}"))?;
        Ok(Self {
            terminal,
            _state: state,
        })
    }

    fn draw(&mut self, app: &App, backend: &impl Backend) -> Result<(), String> {
        self.terminal
            .draw(|frame| {
                render_app(app, frame.area(), frame.buffer_mut(), &|action| {
                    backend.command_line(action)
                });
            })
            .map(|_| ())
            .map_err(|error| format!("failed to draw dashboard: {error}"))
    }
}

fn restore_terminal() {
    let _ = disable_raw_mode();
    if ALTERNATE_SCREEN_ACTIVE.swap(false, Ordering::SeqCst) {
        let _ = execute!(std::io::stdout(), LeaveAlternateScreen, Show);
    }
}

/// Runs the interactive dashboard until the user quits.
pub fn run<B: Backend>(app: &mut App, backend: &mut B) -> Result<(), String> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return Err(NOT_A_TERMINAL_MESSAGE.to_owned());
    }
    let _panic_hook = PanicHookGuard::install();
    backend.load(app);
    let mut screen = Some(Screen::enter()?);
    loop {
        if app.take_refresh_request() {
            backend.load(app);
        }
        let current = screen
            .as_mut()
            .ok_or_else(|| "terminal not initialized".to_owned())?;
        current.draw(app, backend)?;
        if app.should_quit() {
            break;
        }
        if event::poll(Duration::from_millis(250))
            .map_err(|error| format!("failed to poll terminal events: {error}"))?
        {
            match event::read()
                .map_err(|error| format!("failed to read terminal events: {error}"))?
            {
                Event::Key(key) => app.handle_key(key),
                Event::Resize(_, _)
                | Event::FocusGained
                | Event::FocusLost
                | Event::Mouse(_)
                | Event::Paste(_) => {}
            }
        }
        if let Some(action) = app.take_action_request() {
            drop(screen.take());
            let command = backend.command_line(action);
            println!("Running: {command}");
            let _ = std::io::stdout().flush();
            let result = backend.execute(action);
            match &result {
                Ok(()) => app.set_message("Action completed."),
                Err(error) => app.set_error(format!("Action failed: {error}")),
            }
            if matches!(action, Action::QamOff | Action::QamAuto | Action::QamOn) {
                app.set_qam(Load::NeedsAuthorization);
            }
            println!();
            println!("Press Enter to continue");
            let _ = std::io::stdout().flush();
            wait_for_enter()?;
            screen = Some(Screen::enter()?);
            backend.load(app);
        }
        if app.take_qam_request() {
            drop(screen.take());
            let command = backend.qam_command_line();
            println!("Running: {command}");
            let _ = std::io::stdout().flush();
            let qam = backend.load_qam();
            app.set_qam(qam);
            println!();
            println!("Press Enter to continue");
            let _ = std::io::stdout().flush();
            wait_for_enter()?;
            screen = Some(Screen::enter()?);
        }
    }
    drop(screen);
    Ok(())
}

fn wait_for_enter() -> Result<(), String> {
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|error| format!("failed to wait for Enter: {error}"))?;
    Ok(())
}
