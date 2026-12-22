//! Crossterm event loop and terminal lifecycle for the dashboard.

use std::io::{IsTerminal as _, Write as _};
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
use crate::model::Action;
use crate::ui::render_app;

/// Error returned when the dashboard is started without an interactive terminal.
pub const NOT_A_TERMINAL_MESSAGE: &str =
    "dashboard requer um terminal interativo; use `zerodeck status --json`";

static PANIC_HOOK_INSTALLED: AtomicBool = AtomicBool::new(false);

/// Data and command bridge implemented by the binary that owns the controller.
pub trait Backend {
    /// Reloads status, diagnostics, QAM and logs into `app`.
    fn load(&mut self, app: &mut App);
    /// Executes one confirmed action with inherited stdio.
    fn execute(&mut self, action: Action) -> Result<(), String>;
    /// Human-readable command line shown before executing an action.
    fn command_line(&self, action: Action) -> String;
}

struct Screen {
    terminal: Terminal<CrosstermBackend<std::io::Stdout>>,
}

impl Screen {
    fn enter() -> Result<Self, String> {
        install_panic_hook();
        enable_raw_mode()
            .map_err(|error| format!("não foi possível ativar o modo raw: {error}"))?;
        let mut stdout = std::io::stdout();
        if let Err(error) = execute!(stdout, EnterAlternateScreen, Hide) {
            let _ = disable_raw_mode();
            return Err(format!(
                "não foi possível abrir a tela alternativa: {error}"
            ));
        }
        let backend = CrosstermBackend::new(stdout);
        match Terminal::new(backend) {
            Ok(terminal) => Ok(Self { terminal }),
            Err(error) => {
                restore_terminal();
                Err(format!("não foi possível inicializar o terminal: {error}"))
            }
        }
    }

    fn draw(&mut self, app: &App) -> Result<(), String> {
        self.terminal
            .draw(|frame| render_app(app, frame.area(), frame.buffer_mut()))
            .map(|_| ())
            .map_err(|error| format!("falha ao desenhar o dashboard: {error}"))
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        restore_terminal();
    }
}

fn restore_terminal() {
    let _ = disable_raw_mode();
    let _ = execute!(std::io::stdout(), LeaveAlternateScreen, Show);
}

fn install_panic_hook() {
    if PANIC_HOOK_INSTALLED.swap(true, Ordering::SeqCst) {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous(info);
    }));
}

/// Runs the interactive dashboard until the user quits.
pub fn run<B: Backend>(app: &mut App, backend: &mut B) -> Result<(), String> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return Err(NOT_A_TERMINAL_MESSAGE.to_owned());
    }
    install_panic_hook();
    backend.load(app);
    let mut screen = Some(Screen::enter()?);
    loop {
        if app.take_refresh_request() {
            backend.load(app);
        }
        let current = screen
            .as_mut()
            .ok_or_else(|| "terminal não inicializado".to_owned())?;
        current.draw(app)?;
        if app.should_quit() {
            break;
        }
        if event::poll(Duration::from_millis(250))
            .map_err(|error| format!("falha ao consultar eventos do terminal: {error}"))?
        {
            match event::read()
                .map_err(|error| format!("falha ao ler eventos do terminal: {error}"))?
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
            println!("Executando: {command}");
            let _ = std::io::stdout().flush();
            let result = backend.execute(action);
            match &result {
                Ok(()) => {
                    app.set_message("Ação concluída.");
                    if action == Action::QamProbe {
                        app.set_probe(Some("concluído".to_owned()));
                    }
                }
                Err(error) => {
                    app.set_error(format!("Ação falhou: {error}"));
                    if action == Action::QamProbe {
                        app.set_probe(Some(format!("falhou: {error}")));
                    }
                }
            }
            println!();
            println!("Enter para continuar");
            let _ = std::io::stdout().flush();
            wait_for_enter()?;
            screen = Some(Screen::enter()?);
            backend.load(app);
        }
    }
    drop(screen);
    Ok(())
}

fn wait_for_enter() -> Result<(), String> {
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|error| format!("falha ao aguardar Enter: {error}"))?;
    Ok(())
}
