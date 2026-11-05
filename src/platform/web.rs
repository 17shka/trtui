//! Web/WASM platform implementation using ratzilla.
//! Ratzilla uses a callback-based event model (on_key_event) rather than polling.

use std::io;
use std::path::PathBuf;
use std::time::Duration;

use ratatui::Terminal;
use ratzilla::CanvasBackend;
use ratzilla::event::{KeyCode as RzKeyCode, KeyEvent as RzKeyEvent};

pub type Backend = CanvasBackend;
pub type DefaultTerminal = Terminal<Backend>;

use super::{Event, KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};

pub fn init() -> io::Result<DefaultTerminal> {
    console_error_panic_hook::set_once();
    let backend = CanvasBackend::new()?;
    Terminal::new(backend).map_err(|e| io::Error::other(e.to_string()))
}

pub fn restore() {
    // Ratzilla handles cleanup automatically.
}

#[allow(dead_code)]
pub fn poll(_timeout: Duration) -> io::Result<bool> {
    // Event-driven model — no polling.
    Ok(false)
}

#[allow(dead_code)]
pub fn read() -> io::Result<Event> {
    // Event-driven model — no polling.
    Err(io::Error::new(
        io::ErrorKind::WouldBlock,
        "use on_key_event callback instead",
    ))
}

/// Convert a ratzilla key event to the platform key event.
pub fn convert_key(event: RzKeyEvent) -> KeyEvent {
    let mut modifiers = KeyModifiers::NONE;
    if event.shift {
        modifiers.0 |= KeyModifiers::SHIFT.0;
    }
    if event.ctrl {
        modifiers.0 |= KeyModifiers::CONTROL.0;
    }
    if event.alt {
        modifiers.0 |= KeyModifiers::ALT.0;
    }

    // Map Shift+Tab to BackTab.
    let code = if matches!(event.code, RzKeyCode::Tab) && event.shift {
        KeyCode::BackTab
    } else {
        convert_key_code(event.code)
    };

    KeyEvent {
        code,
        modifiers,
        kind: KeyEventKind::Press,
        state: KeyEventState::NONE,
    }
}

fn convert_key_code(code: RzKeyCode) -> KeyCode {
    match code {
        RzKeyCode::Backspace => KeyCode::Backspace,
        RzKeyCode::Enter => KeyCode::Enter,
        RzKeyCode::Left => KeyCode::Left,
        RzKeyCode::Right => KeyCode::Right,
        RzKeyCode::Up => KeyCode::Up,
        RzKeyCode::Down => KeyCode::Down,
        RzKeyCode::Home => KeyCode::Home,
        RzKeyCode::End => KeyCode::End,
        RzKeyCode::PageUp => KeyCode::PageUp,
        RzKeyCode::PageDown => KeyCode::PageDown,
        RzKeyCode::Tab => KeyCode::Tab,
        RzKeyCode::Delete => KeyCode::Delete,
        RzKeyCode::F(n) => KeyCode::F(n),
        RzKeyCode::Char(c) => KeyCode::Char(c),
        RzKeyCode::Esc => KeyCode::Esc,
        RzKeyCode::Unidentified => KeyCode::Null,
    }
}

#[allow(dead_code)]
pub fn open_file_dialog() -> Option<PathBuf> {
    None
}

#[allow(dead_code)]
pub fn open_folder_dialog() -> Option<PathBuf> {
    None
}

#[allow(dead_code)]
pub fn save_file_dialog(
    _title: &str,
    _file_name: &str,
    _filters: &[(&str, &[&str])],
) -> Option<PathBuf> {
    None
}

/// Async file dialogs for WASM.
/// On WASM, FileHandle::path() is unavailable — path-based dialogs are not yet supported.
pub async fn open_file_dialog_async(_title: &str, _filters: &[(&str, &[&str])]) -> Option<PathBuf> {
    None
}

pub async fn open_folder_dialog_async(_title: &str) -> Option<PathBuf> {
    None
}

pub async fn save_file_dialog_async(
    _title: &str,
    _file_name: &str,
    _filters: &[(&str, &[&str])],
) -> Option<PathBuf> {
    None
}
