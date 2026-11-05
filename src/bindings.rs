//! Application keys.
//!
//! Keys are collected in a table: interface hints are built from it, so
//! translations don't contain key names and key rebinding doesn't require
//! text changes.
//!
//! Letters are compared case-insensitively — enabled Caps Lock shouldn't
//! break control.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Application actions.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Next panel.
    FocusNext,
    /// Previous panel.
    FocusPrev,
    /// List navigation.
    Navigate,
    /// Add key or language — depending on the selected panel.
    Add,
    /// Delete key or language — depending on the selected panel.
    Delete,
    /// Rename key or language — depending on the selected panel.
    Rename,
    /// Edit translation.
    Edit,
    /// Confirm input.
    Apply,
    /// Collapse/expand key group.
    ToggleGroup,
    /// Collapse/expand all groups.
    ToggleAllGroups,
    /// Change panel order.
    ToggleOrder,
    /// Copy of built-in localization catalog.
    Duplicate,
    /// Save: choose path and format.
    Save,
    /// Open localization catalog or file.
    Open,
    /// Search in the selected panel.
    Search,
    /// Change file format in save dialog.
    CycleFormat,
    /// Interface language.
    SwitchLanguage,
    /// New empty editor.
    NewEditor,
    /// Exit.
    Quit,
    /// Confirmation: yes.
    Yes,
    /// Confirmation: no.
    No,
    /// Cancel.
    Cancel,
    /// Sort settings panel.
    SortPanel,
}

/// Key combination.
#[derive(Clone, Copy)]
pub struct Chord {
    pub code: KeyCode,
    /// Required modifiers: bitmask `SHIFT | CONTROL`.
    pub modifiers: u8,
}

const SHIFT: u8 = 0b0000_0001;
const CONTROL: u8 = 0b0000_0010;
const ALT: u8 = 0b0000_0100;

const fn plain(code: KeyCode) -> Chord {
    Chord { code, modifiers: 0 }
}

const fn ctrl(code: KeyCode) -> Chord {
    Chord {
        code,
        modifiers: CONTROL,
    }
}

#[allow(dead_code)]
const fn shift(code: KeyCode) -> Chord {
    Chord {
        code,
        modifiers: SHIFT,
    }
}

#[allow(dead_code)]
const fn alt(code: KeyCode) -> Chord {
    Chord {
        code,
        modifiers: ALT,
    }
}

impl Chord {
    fn matches(self, event: &KeyEvent) -> bool {
        let has_ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
        let has_shift = event.modifiers.contains(KeyModifiers::SHIFT);
        let has_alt = event.modifiers.contains(KeyModifiers::ALT);
        let want_ctrl = self.modifiers & CONTROL != 0;
        let want_shift = self.modifiers & SHIFT != 0;
        let want_alt = self.modifiers & ALT != 0;
        if has_ctrl != want_ctrl {
            return false;
        }
        if has_alt != want_alt {
            return false;
        }
        // Shift in combinations with Ctrl is part of the combination, for regular letters it's absent
        // (Caps Lock changes case but not modifier).
        if want_ctrl && has_shift != want_shift {
            return false;
        }
        match (self.code, event.code) {
            (KeyCode::Char(a), KeyCode::Char(b)) => a.to_lowercase().eq(b.to_lowercase()),
            (a, b) => a == b,
        }
    }
}

/// Action, its keys and key symbols for hints.
pub struct Binding {
    pub action: Action,
    pub keys: &'static [Chord],
    /// Key symbols for the hint. This is part of the interface, not a translation:
    /// hint text is in a separate translation string.
    pub hint: &'static str,
}

const NAV_UP: &[Chord] = &[plain(KeyCode::Up)];

const NAV_DOWN: &[Chord] = &[plain(KeyCode::Down)];

pub const BINDINGS: &[Binding] = &[
    Binding {
        action: Action::FocusNext,
        keys: &[plain(KeyCode::Tab), plain(KeyCode::Right)],
        hint: "-> Tab",
    },
    Binding {
        action: Action::FocusPrev,
        keys: &[plain(KeyCode::BackTab), plain(KeyCode::Left)],
        hint: "<- Shift+Tab",
    },
    Binding {
        action: Action::Navigate,
        keys: &[plain(KeyCode::Up), plain(KeyCode::Down)],
        hint: "↑↓",
    },
    Binding {
        action: Action::Add,
        keys: &[plain(KeyCode::Char('e'))],
        hint: "e",
    },
    Binding {
        action: Action::Delete,
        keys: &[plain(KeyCode::Char('r'))],
        hint: "r",
    },
    Binding {
        action: Action::Rename,
        keys: &[plain(KeyCode::F(2))],
        hint: "F2",
    },
    Binding {
        action: Action::Edit,
        keys: &[plain(KeyCode::Enter)],
        hint: "Enter",
    },
    Binding {
        action: Action::Apply,
        keys: &[plain(KeyCode::Enter)],
        hint: "Enter",
    },
    Binding {
        action: Action::ToggleGroup,
        keys: &[plain(KeyCode::Char('g'))],
        hint: "g",
    },
    Binding {
        action: Action::ToggleAllGroups,
        keys: &[ctrl(KeyCode::Char('g'))],
        hint: "Ctrl+G",
    },
    Binding {
        action: Action::ToggleOrder,
        keys: &[plain(KeyCode::Char('v'))],
        hint: "v",
    },
    Binding {
        action: Action::Duplicate,
        keys: &[ctrl(KeyCode::Char('d'))],
        hint: "Ctrl+D",
    },
    Binding {
        action: Action::SortPanel,
        keys: &[plain(KeyCode::Char('1'))],
        hint: "1",
    },
    Binding {
        action: Action::Save,
        keys: &[plain(KeyCode::Char('s'))],
        hint: "s",
    },
    Binding {
        action: Action::Open,
        keys: &[plain(KeyCode::Char('o'))],
        hint: "o",
    },
    Binding {
        action: Action::Search,
        keys: &[plain(KeyCode::Char('f'))],
        hint: "f",
    },
    Binding {
        action: Action::CycleFormat,
        keys: &[plain(KeyCode::Tab)],
        hint: "Tab",
    },
    Binding {
        action: Action::SwitchLanguage,
        keys: &[plain(KeyCode::Char('l'))],
        hint: "l",
    },
    Binding {
        action: Action::NewEditor,
        keys: &[plain(KeyCode::Char('n'))],
        hint: "n",
    },
    Binding {
        action: Action::Quit,
        keys: &[plain(KeyCode::Char('q'))],
        hint: "q",
    },
    Binding {
        action: Action::Yes,
        keys: &[plain(KeyCode::Char('y'))],
        hint: "y",
    },
    Binding {
        action: Action::No,
        keys: &[plain(KeyCode::Char('n'))],
        hint: "n",
    },
    Binding {
        action: Action::Cancel,
        keys: &[plain(KeyCode::Esc)],
        hint: "Esc",
    },
];

/// Action key symbols for hints.
pub fn hint(action: Action) -> &'static str {
    BINDINGS
        .iter()
        .find(|b| b.action == action)
        .map(|b| b.hint)
        .unwrap_or("")
}

/// Is the action key pressed.
pub fn matches(action: Action, event: &KeyEvent) -> bool {
    BINDINGS
        .iter()
        .find(|b| b.action == action)
        .is_some_and(|b| b.keys.iter().any(|k| k.matches(event)))
}

/// List movement direction.
pub fn nav_delta(event: &KeyEvent) -> Option<i32> {
    if NAV_UP.iter().any(|k| k.matches(event)) {
        Some(-1)
    } else if NAV_DOWN.iter().any(|k| k.matches(event)) {
        Some(1)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEventKind;
    use crossterm::event::KeyEventState;

    fn event(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    #[test]
    fn letters_do_not_depend_on_caps_lock() {
        let caps = event(KeyCode::Char('E'), KeyModifiers::NONE);
        assert!(matches(Action::Add, &caps));

        let lower = event(KeyCode::Char('e'), KeyModifiers::NONE);
        assert!(matches(Action::Add, &lower));
    }

    #[test]
    fn ctrl_shift_is_distinct_from_ctrl() {
        let ctrl_f = event(KeyCode::Char('f'), KeyModifiers::CONTROL);
        let ctrl_shift_f = event(
            KeyCode::Char('F'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert!(matches(Action::Search, &ctrl_f));
        assert!(!matches(Action::Search, &ctrl_shift_f));
    }

    #[test]
    fn function_key_is_used_for_rename() {
        let ev = event(KeyCode::F(2), KeyModifiers::NONE);
        assert!(matches(Action::Rename, &ev));
    }
}
