//! Keyboard input.
//!
//! The editor works with its own key types: the desktop build converts
//! `crossterm` events, the web build converts `ratzilla` events. Nothing else
//! in the code has to know which platform it runs on.

/// Modifier keys held during a press.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct KeyModifiers(u8);

impl KeyModifiers {
    pub const NONE: KeyModifiers = KeyModifiers(0);
    pub const SHIFT: KeyModifiers = KeyModifiers(1 << 0);
    pub const CONTROL: KeyModifiers = KeyModifiers(1 << 1);
    pub const ALT: KeyModifiers = KeyModifiers(1 << 2);

    /// All modifiers of `other` are held.
    pub const fn contains(self, other: KeyModifiers) -> bool {
        self.0 & other.0 == other.0
    }

    /// At least one modifier of `other` is held.
    pub const fn intersects(self, other: KeyModifiers) -> bool {
        self.0 & other.0 != 0
    }

    /// No modifier is held.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Modifiers held in one event or the other.
    pub const fn union(self, other: KeyModifiers) -> KeyModifiers {
        KeyModifiers(self.0 | other.0)
    }
}

/// Pressed key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyCode {
    Char(char),
    F(u8),
    Backspace,
    Enter,
    Left,
    Right,
    Up,
    Down,
    Tab,
    /// Tab with Shift: the previous panel.
    BackTab,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Esc,
}

/// Key press with the modifiers that were held.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct KeyEvent {
    pub code: KeyCode,
    pub modifiers: KeyModifiers,
}

impl KeyEvent {
    pub const fn new(code: KeyCode, modifiers: KeyModifiers) -> Self {
        Self { code, modifiers }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl KeyEvent {
    /// Desktop key press: `None` for keys the editor does not handle.
    pub fn from_desktop(event: ratatui::crossterm::event::KeyEvent) -> Option<Self> {
        use ratatui::crossterm::event::{KeyCode as CrosstermCode, KeyModifiers as CrosstermMods};

        let code = match event.code {
            CrosstermCode::Char(ch) => KeyCode::Char(ch),
            CrosstermCode::F(n) => KeyCode::F(n),
            CrosstermCode::Backspace => KeyCode::Backspace,
            CrosstermCode::Enter => KeyCode::Enter,
            CrosstermCode::Left => KeyCode::Left,
            CrosstermCode::Right => KeyCode::Right,
            CrosstermCode::Up => KeyCode::Up,
            CrosstermCode::Down => KeyCode::Down,
            CrosstermCode::Tab => KeyCode::Tab,
            CrosstermCode::BackTab => KeyCode::BackTab,
            CrosstermCode::Delete => KeyCode::Delete,
            CrosstermCode::Home => KeyCode::Home,
            CrosstermCode::End => KeyCode::End,
            CrosstermCode::PageUp => KeyCode::PageUp,
            CrosstermCode::PageDown => KeyCode::PageDown,
            CrosstermCode::Esc => KeyCode::Esc,
            // Media keys, caps lock, modifier-only presses: nothing to do for the editor.
            _ => return None,
        };
        let mut modifiers = KeyModifiers::NONE;
        for (crossterm, ours) in [
            (CrosstermMods::SHIFT, KeyModifiers::SHIFT),
            (CrosstermMods::CONTROL, KeyModifiers::CONTROL),
            (CrosstermMods::ALT, KeyModifiers::ALT),
        ] {
            if event.modifiers.contains(crossterm) {
                modifiers = modifiers.union(ours);
            }
        }
        Some(Self::new(code, modifiers))
    }

    /// Desktop mouse wheel as one navigation step: each notch moves the selection
    /// by a single row. Other mouse events (motion, clicks) mean nothing here.
    ///
    /// The terminal would otherwise translate a notch into several arrow keys,
    /// which skips rows.
    pub fn from_mouse(event: ratatui::crossterm::event::MouseEvent) -> Option<Self> {
        use ratatui::crossterm::event::MouseEventKind;

        let code = match event.kind {
            MouseEventKind::ScrollUp => KeyCode::Up,
            MouseEventKind::ScrollDown => KeyCode::Down,
            _ => return None,
        };
        Some(Self::new(code, KeyModifiers::NONE))
    }
}

#[cfg(target_arch = "wasm32")]
impl KeyEvent {
    /// Web key press: `None` for keys the editor does not handle.
    ///
    /// The browser reports Shift+Tab as `Tab`, so it becomes [`KeyCode::BackTab`].
    pub fn from_web(event: ratzilla::event::KeyEvent) -> Option<Self> {
        use ratzilla::event::KeyCode as WebCode;

        let mut modifiers = KeyModifiers::NONE;
        if event.ctrl {
            modifiers = modifiers.union(KeyModifiers::CONTROL);
        }
        if event.alt {
            modifiers = modifiers.union(KeyModifiers::ALT);
        }
        if event.shift {
            modifiers = modifiers.union(KeyModifiers::SHIFT);
        }
        let code = match event.code {
            WebCode::Char(ch) => KeyCode::Char(ch),
            WebCode::F(n) => KeyCode::F(n),
            WebCode::Backspace => KeyCode::Backspace,
            WebCode::Enter => KeyCode::Enter,
            WebCode::Left => KeyCode::Left,
            WebCode::Right => KeyCode::Right,
            WebCode::Up => KeyCode::Up,
            WebCode::Down => KeyCode::Down,
            WebCode::Tab if event.shift => KeyCode::BackTab,
            WebCode::Tab => KeyCode::Tab,
            WebCode::Delete => KeyCode::Delete,
            WebCode::Home => KeyCode::Home,
            WebCode::End => KeyCode::End,
            WebCode::PageUp => KeyCode::PageUp,
            WebCode::PageDown => KeyCode::PageDown,
            WebCode::Esc => KeyCode::Esc,
            WebCode::Unidentified => return None,
        };
        Some(Self::new(code, modifiers))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn wheel_scrolls_exactly_one_row() {
        use ratatui::crossterm::event::{MouseEvent, MouseEventKind};

        let mouse = |kind| MouseEvent {
            kind,
            column: 0,
            row: 0,
            modifiers: ratatui::crossterm::event::KeyModifiers::NONE,
        };
        for kind in [
            MouseEventKind::Moved,
            MouseEventKind::Down(ratatui::crossterm::event::MouseButton::Left),
        ] {
            assert_eq!(KeyEvent::from_mouse(mouse(kind)), None);
        }
        assert_eq!(
            KeyEvent::from_mouse(mouse(MouseEventKind::ScrollUp)),
            Some(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE))
        );
        assert_eq!(
            KeyEvent::from_mouse(mouse(MouseEventKind::ScrollDown)),
            Some(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))
        );
    }
}
