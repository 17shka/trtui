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

    #[test]
    fn modifiers_are_compared_as_sets() {
        let both = KeyModifiers::CONTROL.union(KeyModifiers::SHIFT);
        assert!(both.contains(KeyModifiers::CONTROL));
        assert!(both.contains(KeyModifiers::SHIFT));
        assert!(!both.contains(KeyModifiers::ALT));
        assert!(both.intersects(KeyModifiers::SHIFT));
        assert!(!KeyModifiers::NONE.intersects(KeyModifiers::SHIFT));
        assert!(KeyModifiers::NONE.is_empty());
        assert!(!both.is_empty());
    }

    #[test]
    fn chords_are_built_from_key_events() {
        let key = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL);
        assert_eq!(key.code, KeyCode::Char('a'));
        assert!(key.modifiers.contains(KeyModifiers::CONTROL));
    }
}
