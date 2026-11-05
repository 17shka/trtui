//! Клавиши приложения.
//!
//! Клавиши собраны в таблице: подсказки интерфейса строятся из неё, поэтому
//! в переводах нет названий клавиш и переназначение клавиш не требует
//! правки текстов.
//!
//! Буквы сравниваются без учёта регистра — включённый Caps Lock не должен
//! ломать управление.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Действия приложения.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Следующая панель.
    FocusNext,
    /// Предыдущая панель.
    FocusPrev,
    /// Перемещение по списку.
    Navigate,
    /// Добавить ключ или язык — по выбранной панели.
    Add,
    /// Удалить ключ или язык — по выбранной панели.
    Delete,
    /// Переименовать ключ или язык — по выбранной панели.
    Rename,
    /// Править перевод.
    Edit,
    /// Подтвердить ввод.
    Apply,
    /// Свернуть/развернуть группу ключей.
    ToggleGroup,
    /// Свернуть/развернуть все группы.
    ToggleAllGroups,
    /// Поменять порядок панелей.
    ToggleOrder,
    /// Копия встроенного каталога локализации.
    Duplicate,
    /// Сортировка по алфавиту.
    SortAlpha,
    /// Сортировка по длине.
    SortLength,
    /// Обратный порядок сортировки.
    SortReverse,
    /// Сначала не переведённые.
    SortMissing,
    /// Сохранить: выбор пути и формата.
    Save,
    /// Открыть каталог или файл локализации.
    Open,
    /// Поиск в выбранной панели.
    Search,
    /// Сменить формат файла в диалоге сохранения.
    CycleFormat,
    /// Язык интерфейса.
    SwitchLanguage,
    /// Новый пустой редактор.
    NewEditor,
    /// Выход.
    Quit,
    /// Подтверждение: да.
    Yes,
    /// Подтверждение: нет.
    No,
    /// Отмена.
    Cancel,
    /// Показать/скрыть комментарии.
    ToggleComments,
}

/// Сочетание клавиш.
#[derive(Clone, Copy)]
pub struct Chord {
    pub code: KeyCode,
    /// Требуемые модификаторы: битовая маска `SHIFT | CONTROL`.
    pub modifiers: u8,
}

const SHIFT: u8 = 0b0000_0001;
const CONTROL: u8 = 0b0000_0010;

const fn plain(code: KeyCode) -> Chord {
    Chord { code, modifiers: 0 }
}

const fn ctrl(code: KeyCode) -> Chord {
    Chord {
        code,
        modifiers: CONTROL,
    }
}

impl Chord {
    fn matches(self, event: &KeyEvent) -> bool {
        let has_ctrl = event.modifiers.contains(KeyModifiers::CONTROL);
        let has_shift = event.modifiers.contains(KeyModifiers::SHIFT);
        let want_ctrl = self.modifiers & CONTROL != 0;
        let want_shift = self.modifiers & SHIFT != 0;
        if has_ctrl != want_ctrl {
            return false;
        }
        // Shift у сочетаний с Ctrl — часть сочетания, у обычных букв его нет
        // (Caps Lock сдвигает регистр, но не модификатор).
        if want_ctrl && has_shift != want_shift {
            return false;
        }
        match (self.code, event.code) {
            (KeyCode::Char(a), KeyCode::Char(b)) => a.to_lowercase().eq(b.to_lowercase()),
            (a, b) => a == b,
        }
    }
}

/// Действие, его клавиши и символы клавиш для подсказок.
pub struct Binding {
    pub action: Action,
    pub keys: &'static [Chord],
    /// Символы клавиш для подсказки. Это часть интерфейса, а не перевод:
    /// текст подсказки лежит в отдельной строке перевода.
    pub hint: &'static str,
}

const NAV_UP: &[Chord] = &[plain(KeyCode::Up), plain(KeyCode::Char('k'))];

const NAV_DOWN: &[Chord] = &[plain(KeyCode::Down), plain(KeyCode::Char('j'))];

pub const BINDINGS: &[Binding] = &[
    Binding {
        action: Action::FocusNext,
        keys: &[plain(KeyCode::Right)],
        hint: "→",
    },
    Binding {
        action: Action::FocusPrev,
        keys: &[plain(KeyCode::Left)],
        hint: "←",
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
        keys: &[plain(KeyCode::Tab)],
        hint: "Tab",
    },
    Binding {
        action: Action::Duplicate,
        keys: &[ctrl(KeyCode::Char('d'))],
        hint: "Ctrl+D",
    },
    Binding {
        action: Action::SortAlpha,
        keys: &[plain(KeyCode::Char('1'))],
        hint: "1",
    },
    Binding {
        action: Action::SortLength,
        keys: &[plain(KeyCode::Char('2'))],
        hint: "2",
    },
    Binding {
        action: Action::SortReverse,
        keys: &[plain(KeyCode::Char('3'))],
        hint: "3",
    },
    Binding {
        action: Action::SortMissing,
        keys: &[plain(KeyCode::Char('4'))],
        hint: "4",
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
        keys: &[ctrl(KeyCode::Char('f'))],
        hint: "Ctrl+F",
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
    Binding {
        action: Action::ToggleComments,
        keys: &[plain(KeyCode::Char('c'))],
        hint: "c",
    },
];

/// Символы клавиш действия для подсказок.
pub fn hint(action: Action) -> &'static str {
    BINDINGS
        .iter()
        .find(|b| b.action == action)
        .map(|b| b.hint)
        .unwrap_or("")
}

/// Нажата ли клавиша действия.
pub fn matches(action: Action, event: &KeyEvent) -> bool {
    BINDINGS
        .iter()
        .find(|b| b.action == action)
        .is_some_and(|b| b.keys.iter().any(|k| k.matches(event)))
}

/// Направление перемещения по списку.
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
