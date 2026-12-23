//! Interface plein écran : mise en place du terminal, boucle d'affichage et arrêt propre.

pub mod app;
pub mod explore;
pub mod run;
pub mod text;
pub mod theme;
pub mod value_fmt;
pub mod widgets;

use std::io::{self, Stdout};
use std::panic;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, SetTitle, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use self::app::App;

const FAST_TICK: Duration = Duration::from_millis(50);
const SLOW_TICK: Duration = Duration::from_millis(250);

/// Lance l'interface et rend le terminal dans son état d'origine, même en cas de plantage.
pub fn run_tui() -> Result<()> {
    let ui_thread = thread::current().id();
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        // Un plantage du moteur est affiché par l'écran de bilan, pas par-dessus l'interface.
        if thread::current().id() == ui_thread {
            restore_terminal();
            default_hook(info);
        }
    }));

    enable_raw_mode()?;
    execute!(
        io::stdout(),
        EnterAlternateScreen,
        EnableMouseCapture,
        SetTitle("WebFerry")
    )?;
    let mut app = App::new();
    let result = Terminal::new(CrosstermBackend::new(io::stdout()))
        .map_err(Into::into)
        .and_then(|mut terminal| run_loop(&mut terminal, &mut app));
    restore_terminal();

    if let Some(run) = app.run.as_mut().filter(|r| r.is_working()) {
        println!("Arrêt en cours, quelques secondes…");
        run.wait();
    }
    result
}

fn restore_terminal() {
    let _ = execute!(
        io::stdout(),
        DisableMouseCapture,
        LeaveAlternateScreen,
        crossterm::cursor::Show
    );
    let _ = disable_raw_mode();
}

fn run_loop(terminal: &mut Terminal<CrosstermBackend<Stdout>>, app: &mut App) -> Result<()> {
    let mut last_tick = Instant::now();
    while !app.should_quit {
        terminal.draw(|f| app.view = widgets::draw(f, app))?;

        let tick = if app.is_animated() {
            FAST_TICK
        } else {
            SLOW_TICK
        };
        if event::poll(tick.saturating_sub(last_tick.elapsed()))? {
            // Traite d'un coup tout ce qui attend : un collage arrive touche par touche.
            loop {
                match event::read()? {
                    Event::Key(key) if key.kind != KeyEventKind::Release => app.handle_key(key),
                    Event::Mouse(mouse) => app.handle_mouse(mouse),
                    _ => {}
                }
                if app.should_quit || !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        if last_tick.elapsed() >= tick {
            app.on_tick();
            last_tick = Instant::now();
        }
    }
    Ok(())
}
