//! Desktop platform implementation using crossterm.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use crossterm::event::{
    self as crossterm_event, Event as CrosstermEvent, KeyCode as CrosstermKeyCode,
    KeyEvent as CrosstermKeyEvent, KeyEventKind as CrosstermKeyEventKind,
    KeyModifiers as CrosstermKeyModifiers,
};

pub type DefaultTerminal = ratatui::DefaultTerminal;

use super::{Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

pub fn init() -> io::Result<DefaultTerminal> {
    Ok(ratatui::init())
}

pub fn restore() {
    ratatui::restore();
}

pub fn poll(timeout: Duration) -> io::Result<bool> {
    crossterm_event::poll(timeout)
}

pub fn read() -> io::Result<Event> {
    match crossterm_event::read()? {
        CrosstermEvent::Key(key) => Ok(Event::Key(convert_key(key))),
        _ => Ok(Event::Key(KeyEvent {
            code: KeyCode::Null,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        })),
    }
}

fn convert_key(key: CrosstermKeyEvent) -> KeyEvent {
    KeyEvent {
        code: convert_key_code(key.code),
        modifiers: convert_modifiers(key.modifiers),
        kind: match key.kind {
            CrosstermKeyEventKind::Press => KeyEventKind::Press,
            CrosstermKeyEventKind::Release => KeyEventKind::Release,
            CrosstermKeyEventKind::Repeat => KeyEventKind::Press,
        },
        state: KeyEventState::NONE,
    }
}

fn convert_key_code(code: CrosstermKeyCode) -> KeyCode {
    match code {
        CrosstermKeyCode::Backspace => KeyCode::Backspace,
        CrosstermKeyCode::Enter => KeyCode::Enter,
        CrosstermKeyCode::Left => KeyCode::Left,
        CrosstermKeyCode::Right => KeyCode::Right,
        CrosstermKeyCode::Up => KeyCode::Up,
        CrosstermKeyCode::Down => KeyCode::Down,
        CrosstermKeyCode::Home => KeyCode::Home,
        CrosstermKeyCode::End => KeyCode::End,
        CrosstermKeyCode::PageUp => KeyCode::PageUp,
        CrosstermKeyCode::PageDown => KeyCode::PageDown,
        CrosstermKeyCode::BackTab => KeyCode::BackTab,
        CrosstermKeyCode::Tab => KeyCode::Tab,
        CrosstermKeyCode::Delete => KeyCode::Delete,
        CrosstermKeyCode::Insert => KeyCode::Insert,
        CrosstermKeyCode::F(n) => KeyCode::F(n),
        CrosstermKeyCode::Char(c) => KeyCode::Char(c),
        CrosstermKeyCode::Null => KeyCode::Null,
        CrosstermKeyCode::Esc => KeyCode::Esc,
        CrosstermKeyCode::CapsLock => KeyCode::CapsLock,
        CrosstermKeyCode::ScrollLock => KeyCode::ScrollLock,
        CrosstermKeyCode::NumLock => KeyCode::NumLock,
        CrosstermKeyCode::PrintScreen => KeyCode::PrintScreen,
        CrosstermKeyCode::Pause => KeyCode::Pause,
        CrosstermKeyCode::Menu => KeyCode::Menu,
        CrosstermKeyCode::KeypadBegin => KeyCode::KeypadBegin,
        _ => KeyCode::Null,
    }
}

fn convert_modifiers(mods: CrosstermKeyModifiers) -> KeyModifiers {
    let mut m = KeyModifiers::NONE;
    if mods.contains(CrosstermKeyModifiers::SHIFT) {
        m.0 |= KeyModifiers::SHIFT.0;
    }
    if mods.contains(CrosstermKeyModifiers::CONTROL) {
        m.0 |= KeyModifiers::CONTROL.0;
    }
    if mods.contains(CrosstermKeyModifiers::ALT) {
        m.0 |= KeyModifiers::ALT.0;
    }
    m
}

#[allow(dead_code)]
pub fn open_file_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new().pick_file()
}

#[allow(dead_code)]
pub fn open_folder_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new().pick_folder()
}

pub fn save_file_dialog(
    title: &str,
    file_name: &str,
    filters: &[(&str, &[&str])],
) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title(title)
        .set_file_name(file_name);
    for (name, patterns) in filters {
        dialog = dialog.add_filter(*name, patterns);
    }
    dialog.save_file()
}
