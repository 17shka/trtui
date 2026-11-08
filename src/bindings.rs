//! Application keys.
//!
//! Every action has its chords in one table, so rebinding a key never touches
//! the rest of the code. Interface hints are generated from the same table:
//! they can't drift away from the real keys, and translations never contain
//! key names.
//!
//! Letters are compared case-insensitively: enabled Caps Lock must not break
//! commands.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use strum::EnumIter;

/// Application actions.
#[derive(Clone, Copy, PartialEq, Eq, Debug, EnumIter)]
pub enum Action {
    /// Next panel.
    FocusNext,
    /// Previous panel.
    FocusPrev,
    /// List navigation: the first chord moves up, the second down.
    Navigate,
    /// Page up in a list.
    PagePrev,
    /// Page down in a list.
    PageNext,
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
    /// Move the selected option up (sort priority).
    OrderUp,
    /// Move the selected option down (sort priority).
    OrderDown,
    /// Change panel order.
    ToggleOrder,
    /// Save: choose path and format.
    Save,
    /// Open localization catalog or file.
    Open,
    /// Search in the selected panel.
    Search,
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
    /// Edit the comment of the selected item.
    Comment,
    /// Show or hide comments.
    ToggleComments,
    /// Confirm comment editing.
    CommentApply,
}

/// Key combination: a key code with the modifiers that must be held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chord {
    code: KeyCode,
    mods: KeyModifiers,
}

const fn plain(code: KeyCode) -> Chord {
    Chord {
        code,
        mods: KeyModifiers::NONE,
    }
}

const fn ctrl(code: KeyCode) -> Chord {
    Chord {
        code,
        mods: KeyModifiers::CONTROL,
    }
}

/// Chords of every action. A missing action has no keys, which the tests catch.
const BINDINGS: &[(Action, &[Chord])] = &[
    (
        Action::FocusNext,
        &[plain(KeyCode::Tab), plain(KeyCode::Right)],
    ),
    (
        Action::FocusPrev,
        &[plain(KeyCode::BackTab), plain(KeyCode::Left)],
    ),
    (
        Action::Navigate,
        &[plain(KeyCode::Up), plain(KeyCode::Down)],
    ),
    (Action::PagePrev, &[plain(KeyCode::PageUp)]),
    (Action::PageNext, &[plain(KeyCode::PageDown)]),
    (Action::Add, &[plain(KeyCode::Char('a'))]),
    (Action::Delete, &[plain(KeyCode::Char('d'))]),
    (Action::Rename, &[plain(KeyCode::F(2))]),
    (Action::Edit, &[plain(KeyCode::Enter)]),
    (Action::Apply, &[plain(KeyCode::Enter)]),
    (Action::ToggleGroup, &[plain(KeyCode::Char('g'))]),
    (Action::ToggleAllGroups, &[ctrl(KeyCode::Char('g'))]),
    (Action::OrderUp, &[plain(KeyCode::Left)]),
    (Action::OrderDown, &[plain(KeyCode::Right)]),
    (Action::ToggleOrder, &[plain(KeyCode::Char('v'))]),
    (Action::SortPanel, &[plain(KeyCode::Char('t'))]),
    (Action::Comment, &[plain(KeyCode::Char('c'))]),
    (Action::ToggleComments, &[ctrl(KeyCode::Char('c'))]),
    (Action::CommentApply, &[plain(KeyCode::Enter)]),
    (Action::Save, &[plain(KeyCode::Char('s'))]),
    (Action::Open, &[plain(KeyCode::Char('o'))]),
    (Action::Search, &[plain(KeyCode::Char('f'))]),
    (Action::SwitchLanguage, &[plain(KeyCode::Char('l'))]),
    (Action::NewEditor, &[plain(KeyCode::Char('n'))]),
    (Action::Quit, &[plain(KeyCode::Char('q'))]),
    (Action::Yes, &[plain(KeyCode::Char('y'))]),
    (Action::No, &[plain(KeyCode::Char('n'))]),
    (Action::Cancel, &[plain(KeyCode::Esc)]),
];

impl Chord {
    /// Key symbols for hints: `e`, `Ctrl+G`, `Shift+Tab`, `↑`.
    fn label(self) -> String {
        let name = match self.code {
            KeyCode::Char(c) if self.mods.is_empty() => c.to_string(),
            KeyCode::Char(c) => c.to_ascii_uppercase().to_string(),
            KeyCode::BackTab => "Shift+Tab".to_string(),
            KeyCode::Tab => "Tab".to_string(),
            KeyCode::Enter => "Enter".to_string(),
            KeyCode::Esc => "Esc".to_string(),
            KeyCode::Up => "↑".to_string(),
            KeyCode::Down => "↓".to_string(),
            KeyCode::Left => "←".to_string(),
            KeyCode::Right => "→".to_string(),
            KeyCode::F(n) => format!("F{n}"),
            other => format!("{other:?}"),
        };
        if self.mods.contains(KeyModifiers::CONTROL) {
            format!("Ctrl+{name}")
        } else {
            name
        }
    }

    /// Does the key event match this chord.
    fn matches(self, event: &KeyEvent) -> bool {
        let held = event.modifiers;
        // Alt and Ctrl must match exactly. Shift is compared only when it is
        // part of the chord: for plain keys it just means an upper-case letter.
        let exact = |flag: KeyModifiers| held.contains(flag) == self.mods.contains(flag);
        if !exact(KeyModifiers::ALT) || !exact(KeyModifiers::CONTROL) {
            return false;
        }
        if self.mods.contains(KeyModifiers::CONTROL) && !exact(KeyModifiers::SHIFT) {
            return false;
        }
        match (self.code, event.code) {
            (KeyCode::Char(a), KeyCode::Char(b)) => a.to_lowercase().eq(b.to_lowercase()),
            (a, b) => a == b,
        }
    }
}

/// Chords bound to the action.
pub fn keys(action: Action) -> &'static [Chord] {
    BINDINGS
        .iter()
        .find(|(a, _)| *a == action)
        .map(|(_, chords)| *chords)
        .unwrap_or(&[])
}

/// Key symbols of the action for hints, e.g. `Tab/→`.
pub fn hint(action: Action) -> String {
    keys(action)
        .iter()
        .map(|chord| chord.label())
        .collect::<Vec<_>>()
        .join("/")
}

/// Is the key event one of the action's chords.
pub fn matches(action: Action, event: &KeyEvent) -> bool {
    keys(action).iter().any(|chord| chord.matches(event))
}

/// List movement: -1 for up, 1 for down, `None` for any other key.
pub fn nav_delta(event: &KeyEvent) -> Option<i32> {
    delta(event, Action::Navigate)
}

/// Page movement: -1 for page up, 1 for page down, `None` for any other key.
pub fn page_delta(event: &KeyEvent) -> Option<i32> {
    let [up] = keys(Action::PagePrev) else {
        return None;
    };
    let [down] = keys(Action::PageNext) else {
        return None;
    };
    if up.matches(event) {
        Some(-1)
    } else if down.matches(event) {
        Some(1)
    } else {
        None
    }
}

/// First chord — -1, second — 1.
fn delta(event: &KeyEvent, action: Action) -> Option<i32> {
    let [first, second] = keys(action) else {
        return None;
    };
    if first.matches(event) {
        Some(-1)
    } else if second.matches(event) {
        Some(1)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use strum::IntoEnumIterator;

    use super::*;

    #[test]
    fn every_action_has_keys_and_hint() {
        for action in Action::iter() {
            assert!(!keys(action).is_empty(), "{action:?} has no keys");
            assert!(!hint(action).is_empty(), "{action:?} has no hint");
        }
    }

    #[test]
    fn hints_are_built_from_keys() {
        assert_eq!(hint(Action::Add), "a");
        assert_eq!(hint(Action::ToggleAllGroups), "Ctrl+G");
        assert_eq!(hint(Action::OrderUp), "←");
        assert_eq!(hint(Action::FocusPrev), "Shift+Tab/←");
        assert_eq!(hint(Action::Navigate), "↑/↓");
    }

    #[test]
    fn letters_do_not_depend_on_caps_lock() {
        let caps = KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE);
        let lower = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
        let shifted = KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT);
        assert!(matches(Action::Add, &caps));
        assert!(matches(Action::Add, &lower));
        assert!(matches(Action::Add, &shifted));
    }

    #[test]
    fn ctrl_is_part_of_the_chord() {
        let ctrl_g = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL);
        let plain_g = KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE);
        assert!(matches(Action::ToggleAllGroups, &ctrl_g));
        assert!(!matches(Action::ToggleGroup, &ctrl_g));
        assert!(matches(Action::ToggleGroup, &plain_g));
        assert!(!matches(Action::ToggleAllGroups, &plain_g));
    }

    #[test]
    fn ctrl_shift_is_distinct_from_ctrl() {
        let ctrl_shift_g = KeyEvent::new(
            KeyCode::Char('G'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert!(!matches(Action::ToggleAllGroups, &ctrl_shift_g));
    }

    #[test]
    fn alt_is_not_ignored() {
        let alt_tab = KeyEvent::new(KeyCode::Tab, KeyModifiers::ALT);
        assert!(!matches(Action::FocusNext, &alt_tab));
    }

    #[test]
    fn back_tab_is_previous_panel() {
        let back_tab = KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT);
        assert!(matches(Action::FocusPrev, &back_tab));
    }

    #[test]
    fn function_key_renames() {
        let f2 = KeyEvent::new(KeyCode::F(2), KeyModifiers::NONE);
        assert!(matches(Action::Rename, &f2));
    }

    #[test]
    fn arrows_move_the_list() {
        let up = KeyEvent::new(KeyCode::Up, KeyModifiers::NONE);
        let down = KeyEvent::new(KeyCode::Down, KeyModifiers::NONE);
        let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert_eq!(nav_delta(&up), Some(-1));
        assert_eq!(nav_delta(&down), Some(1));
        assert_eq!(nav_delta(&enter), None);
    }
}
