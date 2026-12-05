//! Desktop entry point: the editor in the terminal, driven by crossterm.

use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
};
use ratatui::crossterm::execute;

use crate::app::{self, App};
use crate::dialog;
use crate::i18n;
use crate::input::{KeyCode, KeyEvent, KeyModifiers};
use crate::ui;

/// Starts the editor in the terminal.
pub fn run() -> io::Result<()> {
    install_panic_log();

    // Interface language: the first system locale with a translation, otherwise en.
    let (locales, ui_lang) = i18n::init();

    let path = std::env::args_os().nth(1).map(PathBuf::from);
    // The language switch menu (key l) always lists the interface languages.
    // New catalogs get them as languages only when a file path is given;
    // without a path the editor starts empty.
    let default_langs = if path.is_some() {
        locales.clone()
    } else {
        Vec::new()
    };

    let mut terminal = init_terminal()?;
    let mut app = App::new(path, &default_langs, locales, ui_lang);
    let result = run_loop(&mut terminal, &mut app);
    result.and(restore_terminal())
}

/// Initializes the terminal and turns on mouse capture, so the wheel reaches us
/// as scroll events instead of being translated into several arrow keys.
fn init_terminal() -> io::Result<DefaultTerminal> {
    let terminal = ratatui::init();
    execute!(io::stdout(), EnableMouseCapture)?;
    Ok(terminal)
}

/// Restores the terminal. Mouse capture is turned off first because
/// `ratatui::restore` does not know about it and would leak the escape codes.
fn restore_terminal() -> io::Result<()> {
    execute!(io::stdout(), DisableMouseCapture)?;
    ratatui::restore();
    Ok(())
}

fn run_loop(terminal: &mut DefaultTerminal, app: &mut App) -> io::Result<()> {
    let mut redraw = true;
    while !app.quit {
        if redraw {
            terminal.draw(|frame| ui::draw(frame, app))?;
        }

        // The system dialog is modal and blocking: the terminal is released for
        // its lifetime and re-initialized afterwards.
        if let Some(action) = app.native.take() {
            restore_terminal()?;
            let path = dialog::pick(action);
            *terminal = init_terminal()?;
            app::apply_dialog_result(app, action, path);
            redraw = true;
            continue;
        }

        redraw = apply_events(app)?;
    }
    Ok(())
}

/// Blocks for the next event, then applies it together with everything already
/// waiting, and reports whether the frame must be redrawn.
///
/// A wheel notch reaches us as several scroll events queued at once. Their whole
/// batch is merged into a single selection step, so one notch always moves by
/// one row — no timing threshold is involved. Motion, clicks and key releases
/// change nothing.
fn apply_events(app: &mut App) -> io::Result<bool> {
    let mut redraw = false;
    let mut wheel = 0i32;
    loop {
        match event::read()? {
            Event::Mouse(mouse) => {
                if let Some(key) = KeyEvent::from_mouse(mouse) {
                    wheel += if key.code == KeyCode::Up { 1 } else { -1 };
                }
            }
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                if let Some(key) = KeyEvent::from_desktop(key) {
                    app.handle_key(key);
                    redraw = true;
                }
            }
            Event::Key(_) => {}
            // Resize, focus or paste: repaint to keep the frame in sync.
            _ => redraw = true,
        }
        // Everything the terminal has already queued belongs to the same batch.
        if !event::poll(Duration::ZERO)? {
            break;
        }
    }

    if wheel != 0 {
        let code = if wheel > 0 {
            KeyCode::Up
        } else {
            KeyCode::Down
        };
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
        redraw = true;
    }
    Ok(redraw)
}

/// Appends every Rust panic with a backtrace to `trtui-panic.log` in the temp directory.
///
/// When the process dies inside a Windows dialog the console may show nothing
/// useful, so the file is the place to look. The previous hook still runs, so
/// the message is printed as before.
fn install_panic_log() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let path = std::env::temp_dir().join("trtui-panic.log");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let backtrace = std::backtrace::Backtrace::force_capture();
            let _ = writeln!(file, "{info}\n{backtrace}\n");
        }
        previous(info);
        // A crash must not leave the terminal reporting mouse events.
        let _ = execute!(io::stdout(), DisableMouseCapture);
    }));
}
