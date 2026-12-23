//! Crossterm event loop and terminal lifecycle for the dashboard.

use std::io::{IsTerminal as _, Write as _};
use std::panic::PanicHookInfo;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::cursor::{Hide, Show};
use ratatui::crossterm::event::{self, Event};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};

use crate::app::{App, Tab};
use crate::model::{Action, DoctorReport, Load, QamStatus, Status};
use crate::ui::render_app;

/// Error returned when the dashboard is started without an interactive terminal.
pub const NOT_A_TERMINAL_MESSAGE: &str =
    "dashboard requires an interactive terminal; use `zerodeck status --json`";

static ALTERNATE_SCREEN_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Resources requested from a background load.
#[derive(Debug, Clone, Copy, Default)]
pub struct LoadTargets {
    /// Reload the status snapshot.
    pub status: bool,
    /// Reload the doctor report.
    pub doctor: bool,
    /// Reload the service logs.
    pub logs: bool,
}

/// One background load result tagged with the request generation that produced it.
#[derive(Debug)]
pub enum LoadUpdate {
    /// Status snapshot result.
    Status {
        /// Generation of the load request.
        generation: u64,
        /// Parsed status load state.
        load: Box<Load<Status>>,
    },
    /// Doctor report result.
    Doctor {
        /// Generation of the load request.
        generation: u64,
        /// Parsed doctor load state.
        load: Load<DoctorReport>,
    },
    /// Logs result.
    Logs {
        /// Generation of the load request.
        generation: u64,
        /// Parsed logs load state.
        load: Load<String>,
    },
}

/// Sender used by [`Backend::start_load`] to publish background results.
pub type LoadSender = Sender<LoadUpdate>;

/// Data and command bridge implemented by the binary that owns the controller.
pub trait Backend {
    /// Reloads status, diagnostics and logs into `app` synchronously.
    ///
    /// This path is unprivileged and must never run `sudo`; QAM status is loaded separately
    /// through [`Backend::load_qam`] only after an explicit authorized request.
    fn load(&mut self, app: &mut App);

    /// Starts loading `targets` without blocking the terminal loop.
    ///
    /// Returns `true` when results will be delivered through `updates`; returning `false` asks the
    /// loop to fall back to [`Backend::load`]. Results from an older `generation` must be ignored
    /// by the caller.
    fn start_load(
        &mut self,
        _generation: u64,
        _targets: LoadTargets,
        _updates: LoadSender,
    ) -> bool {
        false
    }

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

    /// Re-enters the dashboard after an external command so its output does not overlay the TUI.
    fn resume_external(&mut self) -> Result<(), String> {
        enable_raw_mode().map_err(|error| format!("failed to enable raw mode: {error}"))?;
        let mut stdout = std::io::stdout();
        execute!(stdout, EnterAlternateScreen, Hide)
            .map_err(|error| format!("failed to re-enter alternate screen: {error}"))?;
        ALTERNATE_SCREEN_ACTIVE.store(true, Ordering::SeqCst);
        self.terminal
            .clear()
            .map_err(|error| format!("failed to clear dashboard: {error}"))
    }
}

/// Leaves the dashboard screen for an interactive command, then returns to a clean dashboard.
fn suspend_external() -> Result<(), String> {
    disable_raw_mode().map_err(|error| format!("failed to disable raw mode: {error}"))?;
    // Leave the alternate screen so external command output is not overlaid on the dashboard.
    execute!(std::io::stdout(), Show, LeaveAlternateScreen)
        .map_err(|error| format!("failed to leave alternate screen: {error}"))?;
    ALTERNATE_SCREEN_ACTIVE.store(false, Ordering::SeqCst);
    Ok(())
}

fn restore_terminal() {
    let _ = disable_raw_mode();
    if ALTERNATE_SCREEN_ACTIVE.swap(false, Ordering::SeqCst) {
        let _ = execute!(std::io::stdout(), LeaveAlternateScreen, Show);
    }
}

fn draw_current<B: Backend>(
    screen: &mut Option<Screen>,
    app: &App,
    backend: &B,
) -> Result<(), String> {
    let current = screen
        .as_mut()
        .ok_or_else(|| "terminal not initialized".to_owned())?;
    current.draw(app, backend)
}

fn start_status_doctor<B: Backend>(
    generation: &mut u64,
    app: &mut App,
    backend: &mut B,
    updates: &LoadSender,
) {
    *generation = generation.wrapping_add(1);
    let targets = LoadTargets {
        status: true,
        doctor: true,
        logs: false,
    };
    if !backend.start_load(*generation, targets, updates.clone()) {
        backend.load(app);
    }
}

fn start_logs<B: Backend>(
    generation: &mut u64,
    app: &mut App,
    backend: &mut B,
    updates: &LoadSender,
) {
    *generation = generation.wrapping_add(1);
    let targets = LoadTargets {
        status: false,
        doctor: false,
        logs: true,
    };
    if !backend.start_load(*generation, targets, updates.clone()) {
        backend.load(app);
    }
}

fn drain_updates(
    receiver: &Receiver<LoadUpdate>,
    app: &mut App,
    status_generation: u64,
    logs_generation: u64,
) -> bool {
    let mut changed = false;
    while let Ok(update) = receiver.try_recv() {
        match update {
            LoadUpdate::Status { generation, load } if generation == status_generation => {
                app.set_status(*load);
                changed = true;
            }
            LoadUpdate::Doctor { generation, load } if generation == status_generation => {
                app.set_doctor(load);
                changed = true;
            }
            LoadUpdate::Logs { generation, load } if generation == logs_generation => {
                app.set_logs(load);
                changed = true;
            }
            // A result from a superseded load round is discarded.
            LoadUpdate::Status { .. } | LoadUpdate::Doctor { .. } | LoadUpdate::Logs { .. } => {}
        }
    }
    changed
}

fn reload_after_action<B: Backend>(
    app: &mut App,
    backend: &mut B,
    updates: &LoadSender,
    status_generation: &mut u64,
    logs_generation: &mut u64,
    logs_requested: &mut bool,
) {
    app.set_status(Load::Loading);
    app.set_doctor(Load::Loading);
    start_status_doctor(status_generation, app, backend, updates);
    if app.tab() == Tab::Logs {
        app.set_logs(Load::Loading);
        *logs_requested = true;
        start_logs(logs_generation, app, backend, updates);
    } else {
        // Action output may have changed the service logs; reload on next visit.
        *logs_requested = false;
        app.set_logs(Load::Loading);
    }
}

fn run_action<B: Backend>(
    app: &mut App,
    backend: &mut B,
    screen: &mut Option<Screen>,
    action: Action,
) -> Result<(), String> {
    suspend_external()?;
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
    if let Some(current) = screen.as_mut() {
        current.resume_external()?;
    }
    Ok(())
}

fn run_qam<B: Backend>(
    app: &mut App,
    backend: &mut B,
    screen: &mut Option<Screen>,
) -> Result<(), String> {
    suspend_external()?;
    let command = backend.qam_command_line();
    println!("Running: {command}");
    let _ = std::io::stdout().flush();
    let qam = backend.load_qam();
    app.set_qam(qam);
    println!();
    println!("Press Enter to continue");
    let _ = std::io::stdout().flush();
    wait_for_enter()?;
    if let Some(current) = screen.as_mut() {
        current.resume_external()?;
    }
    Ok(())
}

/// Runs the interactive dashboard until the user quits.
pub fn run<B: Backend>(app: &mut App, backend: &mut B) -> Result<(), String> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return Err(NOT_A_TERMINAL_MESSAGE.to_owned());
    }
    let _panic_hook = PanicHookGuard::install();
    let (updates, receiver) = mpsc::channel();
    let mut screen = Some(Screen::enter()?);
    let mut status_generation = 0_u64;
    let mut logs_generation = 0_u64;
    let mut logs_requested = false;

    // Paint the loading states before any controller query can block the first frame.
    draw_current(&mut screen, app, backend)?;
    start_status_doctor(&mut status_generation, app, backend, &updates);

    let mut pending_redraw = false;
    loop {
        let mut dirty = pending_redraw;
        pending_redraw = false;
        dirty |= drain_updates(&receiver, app, status_generation, logs_generation);
        if app.take_refresh_request() {
            app.set_status(Load::Loading);
            app.set_doctor(Load::Loading);
            start_status_doctor(&mut status_generation, app, backend, &updates);
            if app.tab() == Tab::Logs {
                app.set_logs(Load::Loading);
                logs_requested = true;
                start_logs(&mut logs_generation, app, backend, &updates);
            } else {
                // Force a reload on the next visit so logs are not stale after a refresh.
                logs_requested = false;
                app.set_logs(Load::Loading);
            }
            dirty = true;
        }
        if app.tab() == Tab::Logs && !logs_requested {
            app.set_logs(Load::Loading);
            logs_requested = true;
            start_logs(&mut logs_generation, app, backend, &updates);
            dirty = true;
        }
        if dirty {
            draw_current(&mut screen, app, backend)?;
        }
        if app.should_quit() {
            break;
        }
        if event::poll(Duration::from_millis(50))
            .map_err(|error| format!("failed to poll terminal events: {error}"))?
        {
            match event::read()
                .map_err(|error| format!("failed to read terminal events: {error}"))?
            {
                Event::Key(key) => {
                    if key.kind != event::KeyEventKind::Release {
                        app.handle_key(key);
                        pending_redraw = true;
                    }
                }
                Event::Resize(_, _) => {
                    pending_redraw = true;
                }
                Event::FocusGained | Event::FocusLost | Event::Mouse(_) | Event::Paste(_) => {}
            }
        }
        if let Some(action) = app.take_action_request() {
            run_action(app, backend, &mut screen, action)?;
            reload_after_action(
                app,
                backend,
                &updates,
                &mut status_generation,
                &mut logs_generation,
                &mut logs_requested,
            );
            draw_current(&mut screen, app, backend)?;
        }
        if app.take_qam_request() {
            run_qam(app, backend, &mut screen)?;
            draw_current(&mut screen, app, backend)?;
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
