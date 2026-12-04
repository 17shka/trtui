//! Desktop entry point: the editor in the terminal, driven by crossterm.

use std::io::{self, Write};
use std::path::PathBuf;
use std::time::Duration;

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyEventKind};

use crate::app::{self, App};
use crate::dialog;
use crate::i18n;
use crate::input::KeyEvent;
use crate::ui;

/// How long the loop waits for a key before redrawing, in milliseconds.
const POLL_INTERVAL: Duration = Duration::from_millis(250);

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

    let mut terminal = ratatui::init();
    let mut app = App::new(path, &default_langs, locales, ui_lang);
    let result = run_loop(&mut terminal, &mut app);
    ratatui::restore();
    result
}

fn run_loop(terminal: &mut DefaultTerminal, app: &mut App) -> io::Result<()> {
    while !app.quit {
        terminal.draw(|frame| ui::draw(frame, app))?;

        // The system dialog is modal and blocking: the terminal is released for
        // its lifetime and re-initialized afterwards.
        if let Some(action) = app.native.take() {
            ratatui::restore();
            let path = dialog::pick(action);
            *terminal = ratatui::init();
            app::apply_dialog_result(app, action, path);
            continue;
        }

        if event::poll(POLL_INTERVAL)?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
            && let Some(key) = KeyEvent::from_desktop(key)
        {
            app.handle_key(key);
        }
    }
    Ok(())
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
    }));
}
