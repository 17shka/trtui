use std::collections::HashSet;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use crossterm::event::{
    self, DisableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
};
use ratatui::DefaultTerminal;
use rust_i18n::{set_locale, t};

use crate::bindings::{self, Action};
use crate::i18n;
use crate::store::{Format, Store, StoreError};
use crate::tree::{KeyTree, SortOptions};
use crate::ui;

/// Панели редактора.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Panel {
    /// Список языков.
    Languages,
    /// Дерево ключей.
    Keys,
    /// Переводы выбранного ключа.
    Translations,
}

/// Порядок панелей — переключается клавишей Tab.
///
/// Порядок на экране всегда «языки → ключи → переводы», различается только
/// логика: в первом режиме акцент на языке, во втором — сразу видны все
/// переводы выбранного ключа.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PanelOrder {
    /// Акцент на языке: справа переводы ключей на выбранном языке.
    LanguagesFirst,
    /// Сразу всё видно: справа переводы выбранного ключа на всех языках.
    KeysFirst,
}

/// Что искать — только в выбранной панели.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    Focused,
}

/// Состояние поиска.
#[derive(Clone)]
pub struct Search {
    pub query: String,
    pub scope: SearchScope,
    /// Панель, в которой поиск начался.
    pub panel: Panel,
}

#[derive(Clone)]
pub enum InputKind {
    NewKey,
    RenameKey(String),
    NewLang,
    RenameLang(String),
    EditTranslation { key: String, lang: String },
}

/// Что делает системное окно выбора файла.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NativeAction {
    /// Открыть каталог или файл локализации.
    Open,
    /// Сохранить в выбранный файл.
    Save(Format),
}

#[derive(Clone)]
pub enum ConfirmKind {
    DeleteKey(String),
    DeleteLang(String),
    /// Выход с несохранёнными изменениями.
    Quit,
    /// Новый пустой редактор: сохранить / не сохранять / отмена.
    NewEditor,
}

pub enum Mode {
    Normal,
    Input(InputKind),
    Confirm(ConfirmKind),
    /// Поиск: ввод запроса.
    Search,
    /// Выбор формата файла перед сохранением.
    Format {
        format: Format,
        query: String,
    },
    /// Выбор языка интерфейса из списка.
    SelectLang {
        selected: usize,
        query: String,
    },
}

/// Строка списка языков.
pub struct LangRow {
    pub code: String,
    pub translated: usize,
    pub total: usize,
    /// Есть ли перевод выбранного ключа на этом языке.
    #[allow(dead_code)]
    pub has_key: bool,
}

/// Строка таблицы переводов.
pub struct TrRow {
    /// Что показано слева: имя ключа или язык.
    pub left: String,
    /// Полный путь ключа для поиска комментария.
    pub path: String,
    /// Текст перевода.
    pub right: String,
    /// Перевода нет.
    pub missing: bool,
    /// Строка — группа ключей, перевода у неё нет.
    pub is_group: bool,
    /// Плейсхолдеры перевода отличаются от исходного ключа.
    pub placeholders_differ: bool,
}

pub struct App {
    pub store: Store,
    pub tree: KeyTree,
    pub focus: Panel,
    /// Порядок панелей на экране.
    pub order: PanelOrder,
    /// Выбранный язык в списке языков.
    pub lang_idx: usize,
    /// Выбранная строка дерева ключей.
    pub key_row: usize,
    /// Выбранная строка таблицы переводов.
    pub tr_idx: usize,
    pub input: Vec<char>,
    pub cursor: usize,
    /// Начало выделения текста (если Some — есть активное выделение).
    pub selection_start: Option<usize>,
    pub mode: Mode,
    /// Есть ли несохранённые изменения (файл ещё не выбран).
    pub dirty: bool,
    pub message: Option<String>,
    pub quit: bool,
    /// Текущий язык интерфейса и список доступных языков интерфейса.
    pub ui_lang: String,
    pub ui_locales: Vec<String>,
    /// Свёрнутые группы ключей.
    pub collapsed: HashSet<String>,
    /// Сортировка ключей и языков — только для показа.
    pub key_sort: SortOptions,
    pub lang_sort: SortOptions,
    /// Активный поиск.
    pub search: Option<Search>,
    /// Курсор в строке поиска.
    pub search_cursor: usize,
    /// Просьба показать системное окно выбора файла.
    pub native: Option<NativeAction>,
    /// Выбранный формат в окне выбора формата.
    pub format_idx: usize,
    /// После сохранения сбросить редактор в пустое состояние.
    pub pending_reset: bool,
    /// Показывать комментарии к ключам.
    pub show_comments: bool,
}

/// Насколько переведены ключи пути на выбранный язык.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TranslationState {
    /// Все ключи переведены.
    Complete,
    /// Часть ключей переведена.
    Partial,
    /// Ни один ключ не переведён.
    Missing,
}

impl App {
    /// Состояние перевода ключа или группы на выбранном языке.
    #[allow(dead_code)]
    pub fn state_of(
        &self,
        path: &str,
        counts: &std::collections::HashMap<String, (usize, usize)>,
    ) -> TranslationState {
        let (translated, total) = counts.get(path).copied().unwrap_or((0, 0));
        if total == 0 {
            TranslationState::Complete
        } else if translated == 0 {
            TranslationState::Missing
        } else if translated == total {
            TranslationState::Complete
        } else {
            TranslationState::Partial
        }
    }

    /// Состояние перевода языка: сколько ключей на нём переведено.
    pub fn lang_state(&self, lang: &str) -> TranslationState {
        let total = self.store.keys.len();
        let translated = self.store.translated_count(lang);
        if total == 0 {
            TranslationState::Complete
        } else if translated == 0 {
            TranslationState::Missing
        } else if translated == total {
            TranslationState::Complete
        } else {
            TranslationState::Partial
        }
    }

    /// Состояние ключа по всем языкам: жёлтый, если перевода нет у 1+ языков,
    /// красный, если перевода нет у всех языков, иначе обычный цвет.
    pub fn key_state_all_langs(&self, path: &str) -> TranslationState {
        let total = self.store.langs.len();
        if total == 0 {
            return TranslationState::Complete;
        }
        let translated = self
            .store
            .langs
            .iter()
            .filter(|lang| self.store.translation(path, lang).is_some())
            .count();
        if translated == 0 {
            TranslationState::Missing
        } else if translated == total {
            TranslationState::Complete
        } else {
            TranslationState::Partial
        }
    }

    /// Состояние группы по всем языкам: жёлтый, если хотя бы один ключ жёлтый,
    /// красный, если все ключи красные, иначе обычный цвет.
    pub fn group_state_all_langs(&self, path: &str) -> TranslationState {
        let keys = self.keys_under(path);
        let leaf_keys: Vec<&String> = keys
            .iter()
            .filter(|k| {
                let prefix = format!("{k}.");
                !self
                    .store
                    .keys
                    .iter()
                    .any(|other| other != *k && other.starts_with(&prefix))
            })
            .collect();

        if leaf_keys.is_empty() {
            return TranslationState::Complete;
        }

        let mut has_yellow = false;
        let mut all_red = true;
        for key in leaf_keys {
            match self.key_state_all_langs(key) {
                TranslationState::Partial => {
                    has_yellow = true;
                    all_red = false;
                }
                TranslationState::Missing => {}
                TranslationState::Complete => {
                    all_red = false;
                }
            }
        }

        if has_yellow {
            TranslationState::Partial
        } else if all_red {
            TranslationState::Missing
        } else {
            TranslationState::Complete
        }
    }

    /// Состояние ключа для целевого языка: красный, если перевода нет,
    /// иначе обычный цвет.
    pub fn key_state_single_lang(&self, path: &str, lang: &str) -> TranslationState {
        if self.store.translation(path, lang).is_some() {
            TranslationState::Complete
        } else {
            TranslationState::Missing
        }
    }

    /// Состояние группы для целевого языка:
    /// красный, если перевода нет у всех ключей группы;
    /// жёлтый, если переведён 1 или больше ключей;
    /// обычный цвет, если все ключи переведены.
    pub fn group_state_single_lang(&self, path: &str, lang: &str) -> TranslationState {
        let keys = self.keys_under(path);
        let leaf_keys: Vec<&String> = keys
            .iter()
            .filter(|k| {
                let prefix = format!("{k}.");
                !self
                    .store
                    .keys
                    .iter()
                    .any(|other| other != *k && other.starts_with(&prefix))
            })
            .collect();

        if leaf_keys.is_empty() {
            return TranslationState::Complete;
        }

        let mut has_translation = false;
        let mut all_missing = true;
        for key in leaf_keys {
            if self.store.translation(key, lang).is_some() {
                has_translation = true;
                all_missing = false;
            }
        }

        if all_missing {
            TranslationState::Missing
        } else if has_translation {
            TranslationState::Partial
        } else {
            TranslationState::Complete
        }
    }
}

/// Человекочитаемое сообщение об ошибке хранилища на языке интерфейса.
fn error_message(err: &StoreError) -> String {
    match err {
        StoreError::Read { path, source } => t!(
            "error.read",
            path = path.display().to_string(),
            error = source.to_string()
        )
        .to_string(),
        StoreError::Write { path, source } => t!(
            "error.write",
            path = path.display().to_string(),
            error = source.to_string()
        )
        .to_string(),
        StoreError::Remove { path, source } => t!(
            "error.remove",
            path = path.display().to_string(),
            error = source.to_string()
        )
        .to_string(),
        StoreError::CreateDir { path, source } => t!(
            "error.create_dir",
            path = path.display().to_string(),
            error = source.to_string()
        )
        .to_string(),
        StoreError::Parse { path, reason } => t!(
            "error.parse",
            path = path.display().to_string(),
            error = reason.to_string()
        )
        .to_string(),
        StoreError::NotAMapping { path } => {
            t!("error.not_mapping", path = path.display().to_string()).to_string()
        }
        StoreError::NoTarget => t!("error.no_target").to_string(),
    }
}

impl App {
    pub fn new(
        path: Option<PathBuf>,
        default_langs: &[String],
        ui_locales: Vec<String>,
        ui_lang: String,
    ) -> App {
        let (store, message) = match path {
            Some(path) => {
                let existed = path.exists();
                match Store::load(path.clone(), default_langs) {
                    Ok(store) => {
                        let message = if existed {
                            Some(t!("msg.opened", path = path.display().to_string()).to_string())
                        } else {
                            Some(
                                t!("msg.file_missing", path = path.display().to_string())
                                    .to_string(),
                            )
                        };
                        (store, message)
                    }
                    Err(e) => (
                        Store::fresh(path.clone(), default_langs),
                        Some(error_message(&e)),
                    ),
                }
            }
            None => (Store::untitled(default_langs), None),
        };
        let tree = KeyTree::build(&store.keys, &SortOptions::all(), &HashSet::new());
        App {
            store,
            tree,
            focus: Panel::Languages,
            order: PanelOrder::LanguagesFirst,
            lang_idx: 0,
            key_row: 0,
            tr_idx: 0,
            input: Vec::new(),
            cursor: 0,
            selection_start: None,
            mode: Mode::Normal,
            dirty: false,
            message,
            quit: false,
            ui_lang,
            ui_locales,
            collapsed: HashSet::new(),
            key_sort: SortOptions::all(),
            lang_sort: SortOptions::all(),
            search: None,
            search_cursor: 0,
            native: None,
            format_idx: 0,
            pending_reset: false,
            show_comments: true,
        }
    }

    /// Выбранный язык каталога.
    pub fn selected_lang(&self) -> Option<&String> {
        self.store.langs.get(self.lang_idx)
    }

    /// Выбранный узел дерева ключей.
    pub fn selected_key(&self) -> Option<&crate::tree::Row> {
        self.tree.row(self.key_row)
    }

    /// Средняя панель: в ней выбирается то, что показано справа.
    fn middle_panel(&self) -> Panel {
        match self.order {
            PanelOrder::LanguagesFirst => Panel::Keys,
            PanelOrder::KeysFirst => Panel::Languages,
        }
    }

    /// Выделенная строка панели переводов.
    pub fn tr_selected(&self) -> usize {
        match self.order {
            PanelOrder::LanguagesFirst => self.key_row,
            PanelOrder::KeysFirst => self.lang_idx,
        }
    }

    /// Строки списка языков — в порядке сортировки и с учётом поиска.
    pub fn lang_rows(&self) -> Vec<LangRow> {
        let mut langs: Vec<&String> = self.store.langs.iter().collect();
        langs.sort_by(|a, b| self.lang_sort.compare(a, b));
        let key = self.selected_key().map(|row| row.path.clone());
        langs
            .into_iter()
            .map(|lang| LangRow {
                code: lang.clone(),
                translated: self.store.translated_count(lang),
                total: self.store.keys.len(),
                has_key: key
                    .as_ref()
                    .map(|key| {
                        // У группы перевода нет — это не пропуск.
                        self.tree
                            .row(self.key_row)
                            .map(|row| !row.leaf || self.store.translation(key, lang).is_some())
                            .unwrap_or(true)
                    })
                    .unwrap_or(true),
            })
            .filter(|row| self.matches_search(Panel::Languages, &[row.code.as_str()]))
            .collect()
    }

    /// Строки панели переводов.
    ///
    /// В порядке «языки → ключи» справа показаны переводы ключей дерева на
    /// выбранном языке, в порядке «ключи → языки» — переводы выбранного ключа
    /// на всех языках. В обоих случаях строки совпадают со средней панелью.
    pub fn tr_rows(&self) -> Vec<TrRow> {
        match self.order {
            PanelOrder::LanguagesFirst => self.tr_rows_by_key(),
            PanelOrder::KeysFirst => self.tr_rows_by_lang(),
        }
    }

    /// Переводы ключей дерева на выбранном языке.
    fn tr_rows_by_key(&self) -> Vec<TrRow> {
        let lang = self.selected_lang().cloned().unwrap_or_default();
        let source = self.source_lang();
        self.tree
            .rows
            .iter()
            .map(|row| {
                if !row.leaf {
                    // Группа: показываем, сколько её ключей переведено.
                    let (translated, total) = self.group_counts(&row.path, &lang);
                    return TrRow {
                        left: row.name.clone(),
                        path: row.path.clone(),
                        right: format!("{translated}/{total}"),
                        missing: false,
                        is_group: true,
                        placeholders_differ: false,
                    };
                }
                let text = self.store.translation(&row.path, &lang);
                let placeholders_differ = match (text, source) {
                    (Some(text), Some(source)) if source != &lang => {
                        let expected = self
                            .store
                            .translation(&row.path, source)
                            .unwrap_or_default();
                        placeholders(text) != placeholders(expected)
                    }
                    _ => false,
                };
                TrRow {
                    left: row.name.clone(),
                    path: row.path.clone(),
                    right: text.unwrap_or_default().to_string(),
                    missing: text.is_none(),
                    is_group: false,
                    placeholders_differ,
                }
            })
            .filter(|row| {
                self.matches_search(Panel::Translations, &[&row.path, &row.left, &row.right])
            })
            .collect()
    }

    /// Переводы выбранного ключа на всех языках.
    fn tr_rows_by_lang(&self) -> Vec<TrRow> {
        let key = self.selected_key().map(|row| row.path.clone());
        let source = self.source_lang();
        let is_group = self.selected_key().map(|row| !row.leaf).unwrap_or(false);
        self.lang_rows()
            .iter()
            .map(|row| {
                if is_group {
                    // Группа: сколько её ключей переведено на этот язык.
                    let path = key.clone().unwrap_or_default();
                    let (translated, total) = self.group_counts(&path, &row.code);
                    return TrRow {
                        left: row.code.clone(),
                        path: path.clone(),
                        right: format!("{translated}/{total}"),
                        missing: false,
                        is_group: true,
                        placeholders_differ: false,
                    };
                }
                let text = key
                    .as_ref()
                    .and_then(|key| self.store.translation(key, &row.code));
                let placeholders_differ = match (text, source, key.as_ref()) {
                    (Some(text), Some(source), Some(key)) => {
                        let expected = self.store.translation(key, source).unwrap_or_default();
                        placeholders(text) != placeholders(expected)
                    }
                    _ => false,
                };
                TrRow {
                    left: row.code.clone(),
                    path: key.clone().unwrap_or_default(),
                    right: text.unwrap_or_default().to_string(),
                    missing: text.is_none(),
                    is_group: false,
                    placeholders_differ,
                }
            })
            .filter(|row| {
                self.matches_search(Panel::Translations, &[&row.path, &row.left, &row.right])
            })
            .collect()
    }

    /// Сколько ключей группы переведено на язык.
    ///
    /// Считаются все ключи каталога, а не только видимые: у свёрнутой группы
    /// потомки скрыты, но количество переведённых всё равно нужно знать.
    fn group_counts(&self, path: &str, lang: &str) -> (usize, usize) {
        let keys = self.keys_under(path);
        let total = keys.len();
        let translated = keys
            .iter()
            .filter(|key| self.store.translation(key, lang).is_some())
            .count();
        (translated, total)
    }

    /// Все ключи каталога по пути и ниже.
    fn keys_under(&self, path: &str) -> Vec<String> {
        let prefix = format!("{path}.");
        self.store
            .keys
            .iter()
            .filter(|key| *key == path || key.starts_with(&prefix))
            .cloned()
            .collect()
    }

    /// Сколько ключей переведено на выбранный язык — по каждому пути.
    ///
    /// Считается один раз за кадр: сначала считаются ключи, потом их
    /// предки, чтобы у группы тоже был свой счётчик.
    #[allow(dead_code)]
    pub fn counts_by_path(&self) -> std::collections::HashMap<String, (usize, usize)> {
        let mut counts: std::collections::HashMap<String, (usize, usize)> =
            std::collections::HashMap::new();
        let lang = self.selected_lang();
        for key in &self.store.keys {
            let translated = lang
                .map(|lang| self.store.translation(key, lang).is_some())
                .unwrap_or(false);
            let parts: Vec<&str> = key.split('.').collect();
            for len in 1..=parts.len() {
                let path = parts[..len].join(".");
                let entry = counts.entry(path).or_insert((0, 0));
                entry.1 += 1;
                if translated {
                    entry.0 += 1;
                }
            }
        }
        counts
    }

    /// Язык-источник: на него смотрят остальные переводы.
    fn source_lang(&self) -> Option<&String> {
        self.store
            .langs
            .iter()
            .find(|lang| lang.as_str() == "en")
            .or_else(|| self.store.langs.first())
    }

    /// Подходит ли строка под запрос поиска.
    ///
    /// В режиме «везде» фильтр работает для всех панелей, иначе — только
    /// для выбранной.
    fn matches_search(&self, panel: Panel, parts: &[&str]) -> bool {
        let Some(search) = &self.search else {
            return true;
        };
        if search.query.is_empty() {
            return true;
        }
        if search.scope == SearchScope::Focused && search.panel != panel {
            return true;
        }
        let query = search.query.to_lowercase();
        parts
            .iter()
            .any(|part| part.to_lowercase().contains(&query))
    }

    /// Панель ключей показывает только совпадения, но группы-родители
    /// Ключ и язык, которые правит выбранная строка переводов.
    pub fn edit_target(&self) -> Option<(String, String)> {
        let row = self.selected_key()?;
        if !row.leaf {
            return None;
        }
        let lang = self.selected_lang()?.clone();
        Some((row.path.clone(), lang))
    }

    /// Панель ключей показывает только совпадения, но группы-родители
    /// остаются: дерево само достраивает недостающие уровни.
    pub fn rebuild_tree(&mut self) {
        let keys = self.filtered_keys();
        self.tree = KeyTree::build(&keys, &self.key_sort, &self.collapsed);
        self.key_row = self.key_row.min(self.tree.rows.len().saturating_sub(1));
        self.tr_idx = 0;
    }

    /// Ключи, попадающие под поиск.
    fn filtered_keys(&self) -> Vec<String> {
        let Some(search) = &self.search else {
            return self.store.keys.clone();
        };
        if search.query.is_empty() {
            return self.store.keys.clone();
        }
        if search.scope == SearchScope::Focused && search.panel != Panel::Keys {
            return self.store.keys.clone();
        }
        let query = search.query.to_lowercase();
        self.store
            .keys
            .iter()
            .filter(|key| key.to_lowercase().contains(&query))
            .cloned()
            .collect()
    }

    /// Каталог, созданный с нуля, записывается упорядоченным — так же, как он
    /// выглядит в редакторе. У уже существующего каталога порядок файла
    /// не меняется: сортировка действует только на показ.
    fn resort_new_catalog(&mut self) {
        if !self.store.is_new {
            return;
        }
        let key_sort = self.key_sort;
        let lang_sort = self.lang_sort;
        self.store.keys.sort_by(|a, b| key_sort.compare(a, b));
        self.store.langs.sort_by(|a, b| lang_sort.compare(a, b));
    }

    /// Сохраняет изменения: если файл выбран — сразу, иначе ждят кнопки
    /// сохранения.
    fn autosave(&mut self) {
        if self.store.path().is_none() {
            self.dirty = true;
            return;
        }
        match self.store.save() {
            Ok(()) => {
                self.dirty = false;
                self.store.is_new = false;
            }
            Err(e) => {
                self.dirty = true;
                self.message = Some(error_message(&e));
            }
        }
    }
}

/// Плейсхолдеры rust-i18n: `%{name}`.
fn placeholders(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("%{") {
        let after = &rest[start + 2..];
        match after.find('}') {
            Some(end) => {
                out.push(after[..end].to_string());
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    out.sort();
    out
}

/// Плейсхолдеры rust-i18n: `%{name}`.
pub fn run(
    mut terminal: DefaultTerminal,
    path: Option<PathBuf>,
    default_langs: Vec<String>,
    ui_locales: Vec<String>,
    ui_lang: String,
) -> io::Result<()> {
    let mut app = App::new(path, &default_langs, ui_locales, ui_lang);
    while !app.quit {
        terminal.draw(|frame| ui::draw(frame, &app))?;
        // Системное окно выбора файла: терминал на время отключается.
        if let Some(action) = app.native.take() {
            terminal = native_dialog(terminal, action, &mut app)?;
            continue;
        }
        if event::poll(Duration::from_millis(250))?
            && let event = event::read()?
        {
            if let Event::Key(key) = event {
                if key.kind == KeyEventKind::Press {
                    app.handle_key(key);
                }
            }
        }
    }
    Ok(())
}

/// Системное окно выбора файла: терминал на время отключается.
fn native_dialog(
    _terminal: DefaultTerminal,
    action: NativeAction,
    app: &mut App,
) -> io::Result<DefaultTerminal> {
    ratatui::restore();
    let _ = crossterm::execute!(std::io::stdout(), DisableMouseCapture);
    let path = match action {
        NativeAction::Open => open_dialog(),
        NativeAction::Save(format) => rfd::FileDialog::new()
            .set_title(t!("dialog.save_as"))
            .set_file_name(default_file_name(format))
            .save_file(),
    };
    let terminal = ratatui::init();
    if let Some(path) = path {
        match action {
            NativeAction::Open => app.open_path(path),
            NativeAction::Save(format) => app.save_to(path, format),
        }
    }
    Ok(terminal)
}

/// Окно открытия: принимает файлы поддерживаемых форматов и папки с ними.
///
/// Системный диалог Windows умеет выбирать либо файлы, либо папки, поэтому
/// сначала предлагаются файлы локализации, а если выбор отменён — папка.
fn open_dialog() -> Option<PathBuf> {
    let file = rfd::FileDialog::new()
        .set_title(t!("dialog.open"))
        .add_filter(t!("dialog.filter_locale"), &["yml", "yaml", "toml", "json"])
        .add_filter(t!("dialog.filter_all"), &["*"])
        .pick_file();
    if file.is_some() {
        return file;
    }
    rfd::FileDialog::new()
        .set_title(t!("dialog.open_folder"))
        .pick_folder()
}

/// Имя файла по умолчанию для формата.
fn default_file_name(format: Format) -> &'static str {
    match format {
        Format::YmlV1 | Format::YmlV2 => "locales.yml",
        Format::TomlV1 | Format::TomlV2 => "locales.toml",
        Format::JsonV1 | Format::JsonV2 => "locales.json",
        Format::FtlV1 => "locales.ftl",
        Format::CsvV1 => "locales.csv",
    }
}

impl App {
    fn handle_key(&mut self, key: KeyEvent) {
        match self.mode {
            Mode::Normal => self.handle_normal(key),
            Mode::Input(_) => self.handle_input(key),
            Mode::Confirm(_) => self.handle_confirm(key),
            Mode::Search => self.handle_search(key),
            Mode::Format { .. } => self.handle_format(key),
            Mode::SelectLang { .. } => self.handle_select_lang(key),
        }
    }

    /// Прокрутка колёсом мыши.
    #[allow(dead_code)]
    fn scroll(&mut self, delta: i32) {
        if matches!(self.mode, Mode::Normal) {
            self.move_selection(delta);
        }
    }

    fn handle_normal(&mut self, key: KeyEvent) {
        if bindings::matches(Action::Save, &key) {
            self.start_format_picker();
            return;
        }
        if bindings::matches(Action::Open, &key) {
            self.native = Some(NativeAction::Open);
            return;
        }
        if bindings::matches(Action::Search, &key) {
            self.start_search(SearchScope::Focused);
            return;
        }
        if bindings::matches(Action::Quit, &key) {
            if self.dirty {
                self.mode = Mode::Confirm(ConfirmKind::Quit);
                self.message = None;
            } else {
                self.quit = true;
            }
            return;
        }
        if bindings::matches(Action::SwitchLanguage, &key) {
            self.start_select_lang();
            return;
        }
        if bindings::matches(Action::NewEditor, &key) {
            self.start_new_editor();
            return;
        }
        if bindings::matches(Action::ToggleComments, &key) {
            self.show_comments = !self.show_comments;
            return;
        }
        if bindings::matches(Action::Duplicate, &key) {
            self.duplicate_builtin();
            return;
        }
        if bindings::matches(Action::ToggleAllGroups, &key) {
            self.toggle_all_groups();
            return;
        }
        if bindings::matches(Action::ToggleOrder, &key) {
            self.toggle_order();
            return;
        }
        if bindings::matches(Action::SortAlpha, &key) {
            self.toggle_sort(Action::SortAlpha);
            return;
        }
        if bindings::matches(Action::SortLength, &key) {
            self.toggle_sort(Action::SortLength);
            return;
        }
        if bindings::matches(Action::SortReverse, &key) {
            self.toggle_sort(Action::SortReverse);
            return;
        }
        if bindings::matches(Action::SortMissing, &key) {
            self.toggle_sort(Action::SortMissing);
            return;
        }
        if bindings::matches(Action::FocusNext, &key) {
            self.focus = self.next_panel(1);
            return;
        }
        if bindings::matches(Action::FocusPrev, &key) {
            self.focus = self.next_panel(-1);
            return;
        }
        if let Some(delta) = bindings::nav_delta(&key) {
            self.move_selection(delta);
            return;
        }
        if bindings::matches(Action::Add, &key) {
            self.start_add();
            return;
        }
        if bindings::matches(Action::Delete, &key) {
            self.start_delete();
            return;
        }
        if bindings::matches(Action::Rename, &key) {
            self.start_rename();
            return;
        }
        if bindings::matches(Action::ToggleGroup, &key) {
            self.toggle_single_group();
            return;
        }
        if bindings::matches(Action::Edit, &key) || bindings::matches(Action::Apply, &key) {
            self.start_edit();
        }
    }

    /// Панели на экране.
    ///
    /// В первом режиме — языки, ключи и переводы; во втором — ключи и
    /// переводы: языки видны в самой таблице переводов.
    fn panels(&self) -> &[Panel] {
        match self.order {
            PanelOrder::LanguagesFirst => &[Panel::Languages, Panel::Keys, Panel::Translations],
            PanelOrder::KeysFirst => &[Panel::Keys, Panel::Translations],
        }
    }

    fn next_panel(&self, delta: i32) -> Panel {
        let panels = self.panels();
        let idx = panels.iter().position(|p| *p == self.focus).unwrap_or(0) as i32;
        let next = (idx + delta).rem_euclid(panels.len() as i32) as usize;
        panels[next]
    }

    /// Меняет порядок панелей: языки-ключи или ключи-языки.
    fn toggle_order(&mut self) {
        self.order = match self.order {
            PanelOrder::LanguagesFirst => PanelOrder::KeysFirst,
            PanelOrder::KeysFirst => PanelOrder::LanguagesFirst,
        };
        // Если панели языков в новом режиме нет — фокус на ключах.
        if self.focus == Panel::Languages && !self.panels().contains(&Panel::Languages) {
            self.focus = Panel::Keys;
        }
    }

    /// Переключает язык интерфейса на указанный.
    fn switch_ui_lang(&mut self, lang: &str) {
        self.ui_lang = lang.to_string();
        set_locale(lang);
        self.message = Some(t!("msg.lang_switched", lang = i18n::lang_label(lang)).to_string());
    }

    /// Открывает меню выбора языка интерфейса.
    fn start_select_lang(&mut self) {
        if self.ui_locales.is_empty() {
            return;
        }
        self.mode = Mode::SelectLang {
            selected: 0,
            query: String::new(),
        };
    }

    /// Обработка нажатий в меню выбора языка.
    fn handle_select_lang(&mut self, key: KeyEvent) {
        let (mut selected, mut query) = match self.mode {
            Mode::SelectLang {
                selected,
                ref query,
            } => (selected, query.clone()),
            _ => return,
        };

        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                return;
            }
            KeyCode::Up => {
                selected = selected.saturating_sub(1);
            }
            KeyCode::Down => {
                let max = self.ui_locales.len().saturating_sub(1);
                selected = (selected + 1).min(max);
            }
            KeyCode::Enter => {
                let filtered: Vec<String> = self
                    .ui_locales
                    .iter()
                    .filter(|lang| lang.to_lowercase().contains(&query.to_lowercase()))
                    .cloned()
                    .collect();
                if let Some(lang) = filtered.get(selected) {
                    self.switch_ui_lang(lang);
                }
                self.mode = Mode::Normal;
                return;
            }
            KeyCode::Backspace => {
                query.pop();
            }
            KeyCode::Char(ch) => {
                query.push(ch);
            }
            _ => {}
        }

        // Clamp selected to the filtered list length.
        let filtered_count = self
            .ui_locales
            .iter()
            .filter(|lang| lang.to_lowercase().contains(&query.to_lowercase()))
            .count();
        selected = selected.min(filtered_count.saturating_sub(1));

        self.mode = Mode::SelectLang { selected, query };
    }

    /// `n` — новый пустой редактор.
    fn start_new_editor(&mut self) {
        if self.dirty {
            self.mode = Mode::Confirm(ConfirmKind::NewEditor);
        } else {
            self.reset_to_empty();
        }
    }

    /// Сбрасывает редактор в пустое состояние.
    fn reset_to_empty(&mut self) {
        self.store = Store::untitled(&[]);
        self.rebuild_tree();
        self.lang_idx = 0;
        self.key_row = 0;
        self.tr_idx = 0;
        self.dirty = false;
        self.message = None;
        self.collapsed.clear();
        self.mode = Mode::Normal;
    }

    /// Копирует встроенный каталог локализации в редактор: вместе с ключами
    /// приходят языки и их переводы.
    fn duplicate_builtin(&mut self) {
        let catalog = i18n::builtin_catalog();
        let mut added = 0;
        // Сначала языки — чтобы переводы попали в готовые языки.
        let mut langs: Vec<&String> = Vec::new();
        for (lang, _, _) in &catalog {
            if !langs.contains(&lang) {
                langs.push(lang);
            }
        }
        for lang in langs {
            if !self.store.langs.contains(lang) {
                self.store.add_lang(lang);
            }
        }
        for (lang, key, value) in catalog {
            if !self.store.keys.contains(&key) {
                self.store.add_key(&key);
                added += 1;
            }
            self.store.set_translation(&key, &lang, &value);
        }
        if added == 0 {
            self.message = Some(t!("msg.key_exists", key = "").to_string());
            return;
        }
        self.resort_new_catalog();
        self.rebuild_tree();
        self.autosave();
        self.message = Some(t!("msg.duplicated").to_string());
    }

    /// Сворачивает или разворачивает все группы ключей.
    fn toggle_all_groups(&mut self) {
        let groups = crate::tree::groups(&self.store.keys);
        if groups.iter().all(|path| self.collapsed.contains(path)) {
            for path in groups {
                self.collapsed.remove(&path);
            }
        } else {
            for path in groups {
                self.collapsed.insert(path.clone());
            }
        }
        self.rebuild_tree();
    }

    /// Сворачивает или разворачивает одну группу: выбранную группу,
    /// или группу, которой принадлежит выбранный ключ.
    fn toggle_single_group(&mut self) {
        let Some(row) = self.selected_key() else {
            return;
        };

        let path = if row.leaf {
            let parts: Vec<&str> = row.path.split('.').collect();
            if parts.len() <= 1 {
                return;
            }
            parts[..parts.len() - 1].join(".")
        } else {
            row.path.clone()
        };

        let will_collapse = !self.collapsed.contains(&path);

        if self.collapsed.contains(&path) {
            self.collapsed.remove(&path);
        } else {
            self.collapsed.insert(path.clone());
        }
        self.rebuild_tree();

        // Если свернули группу, а курсор был внутри неё — перемещаем выбор на саму группу.
        if will_collapse {
            if let Some(group_idx) = self.tree.rows.iter().position(|r| r.path == path) {
                self.key_row = group_idx;
            }
        }
    }

    /// Включает или выключает один из режимов сортировки.
    fn toggle_sort(&mut self, action: Action) {
        let missing_first = {
            let sort = match self.focus {
                Panel::Languages => &mut self.lang_sort,
                _ => &mut self.key_sort,
            };
            match action {
                Action::SortAlpha => sort.alpha = !sort.alpha,
                Action::SortLength => sort.length = !sort.length,
                Action::SortReverse => sort.reverse = !sort.reverse,
                Action::SortMissing => sort.missing_first = !sort.missing_first,
                _ => {}
            }
            sort.missing_first
        };
        if self.focus == Panel::Languages {
            self.lang_idx = self.lang_idx.min(self.store.langs.len().saturating_sub(1));
        } else {
            self.rebuild_tree();
            if missing_first {
                self.sort_missing_first();
            }
        }
        let labels = self.sort_labels();
        self.message = Some(t!("msg.sorted", sort = labels.join(", ")).to_string());
    }

    /// Текущие режимы сортировки выбранной панели.
    pub fn sort_labels(&self) -> Vec<String> {
        let sort = match self.focus {
            Panel::Languages => self.lang_sort,
            _ => self.key_sort,
        };
        let mut labels = Vec::new();
        if sort.alpha {
            labels.push(t!("sort.alpha").to_string());
        }
        if sort.length {
            labels.push(t!("sort.length").to_string());
        }
        if sort.reverse {
            labels.push(t!("sort.reverse").to_string());
        }
        if sort.missing_first {
            labels.push(t!("sort.missing").to_string());
        }
        labels
    }
    /// Перестраивает строки дерева так, чтобы сначала шли ключи без перевода
    /// на выбранном языке.
    fn sort_missing_first(&mut self) {
        let lang = match self.selected_lang() {
            Some(lang) => lang.to_string(),
            None => return,
        };
        let mut rows = std::mem::take(&mut self.tree.rows);
        rows.sort_by(|a, b| {
            let a_missing = self.store.translation(&a.path, &lang).is_none();
            let b_missing = self.store.translation(&b.path, &lang).is_none();
            b_missing.cmp(&a_missing) // missing first
        });
        self.tree.rows = rows;
    }

    fn move_selection(&mut self, delta: i32) {
        // В панели переводов выделение совпадает со средней панелью.
        let panel = match self.focus {
            Panel::Translations => self.middle_panel(),
            other => other,
        };
        let len = match panel {
            Panel::Languages => self.lang_rows().len(),
            Panel::Keys => self.tree.rows.len(),
            Panel::Translations => 0,
        };
        if len == 0 {
            return;
        }
        let idx = match panel {
            Panel::Languages => &mut self.lang_idx,
            Panel::Keys => &mut self.key_row,
            Panel::Translations => &mut self.key_row,
        };
        *idx = (*idx as i32 + delta).clamp(0, len as i32 - 1) as usize;
    }

    fn start_input(&mut self, kind: InputKind, initial: &str) {
        self.input = initial.chars().collect();
        self.cursor = self.input.len();
        self.selection_start = None;
        self.mode = Mode::Input(kind);
    }

    /// `e` — добавить ключ или язык, в зависимости от выбранной панели.
    fn start_add(&mut self) {
        match self.focus {
            Panel::Languages => self.start_input(InputKind::NewLang, ""),
            _ => {
                let initial = self
                    .selected_key()
                    .map(|row| {
                        if row.leaf {
                            let parts: Vec<&str> = row.path.split('.').collect();
                            if parts.len() <= 1 {
                                String::new()
                            } else {
                                format!("{}.", parts[..parts.len() - 1].join("."))
                            }
                        } else {
                            format!("{}.", row.path)
                        }
                    })
                    .unwrap_or_default();
                self.start_input(InputKind::NewKey, &initial);
            }
        }
    }

    /// `r` — удалить ключ или язык, в зависимости от выбранной панели.
    fn start_delete(&mut self) {
        match self.focus {
            Panel::Languages => {
                if let Some(lang) = self.selected_lang().cloned() {
                    self.mode = Mode::Confirm(ConfirmKind::DeleteLang(lang));
                }
            }
            _ => {
                if let Some(row) = self.selected_key()
                    && row.leaf
                {
                    self.mode = Mode::Confirm(ConfirmKind::DeleteKey(row.path.clone()));
                }
            }
        }
    }

    /// `R` — переименовать ключ или язык.
    fn start_rename(&mut self) {
        match self.focus {
            Panel::Languages => {
                if let Some(lang) = self.selected_lang().cloned() {
                    self.start_input(InputKind::RenameLang(lang.clone()), &lang);
                }
            }
            _ => {
                if let Some(row) = self.selected_key()
                    && row.leaf
                {
                    let key = row.path.clone();
                    self.start_input(InputKind::RenameKey(key.clone()), &key);
                }
            }
        }
    }

    /// Окно выбора формата перед сохранением.
    fn start_format_picker(&mut self) {
        self.format_idx = Format::ALL
            .iter()
            .position(|f| *f == self.store.format)
            .unwrap_or(0);
        self.mode = Mode::Format {
            format: self.store.format,
            query: String::new(),
        };
    }

    /// Обработка окна выбора формата.
    fn handle_format(&mut self, key: KeyEvent) {
        let (mut format, mut query) = match self.mode {
            Mode::Format { format, ref query } => (format, query.clone()),
            _ => return,
        };

        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                return;
            }
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                // Формат выбран — дальше системное окно: куда сохранить.
                self.native = Some(NativeAction::Save(format));
                return;
            }
            KeyCode::Up | KeyCode::Down => {
                let filtered: Vec<Format> = Format::ALL
                    .iter()
                    .filter(|f| {
                        let short = f.short_name().to_lowercase();
                        let q = query.to_lowercase();
                        short.contains(&q)
                    })
                    .copied()
                    .collect();
                if !filtered.is_empty() {
                    match key.code {
                        KeyCode::Up => {
                            self.format_idx =
                                self.format_idx.saturating_sub(1).min(filtered.len() - 1);
                        }
                        KeyCode::Down => {
                            self.format_idx = (self.format_idx + 1).min(filtered.len() - 1);
                        }
                        _ => {}
                    }
                    format = filtered[self.format_idx];
                    self.set_format(format);
                }
            }
            KeyCode::Backspace => {
                query.pop();
            }
            KeyCode::Char(ch) => {
                query.push(ch);
            }
            _ => {}
        }

        // Пересчитать отфильтрованный список и ограничить индекс.
        let filtered: Vec<Format> = Format::ALL
            .iter()
            .filter(|f| {
                let short = f.short_name().to_lowercase();
                let q = query.to_lowercase();
                short.contains(&q)
            })
            .copied()
            .collect();
        self.format_idx = self.format_idx.min(filtered.len().saturating_sub(1));

        // Синхронизировать выбранный формат с текущим индексом в отфильтрованном списке.
        if !filtered.is_empty() {
            format = filtered[self.format_idx];
            self.set_format(format);
        }

        self.mode = Mode::Format { format, query };
    }

    fn set_format(&mut self, format: Format) {
        self.store.format = format;
        if let Mode::Format {
            format: current, ..
        } = &mut self.mode
        {
            *current = format;
        }
    }

    /// Открывает каталог или файл локализации.
    fn open_path(&mut self, path: PathBuf) {
        match Store::load(path.clone(), &[]) {
            Ok(store) => {
                self.store = store;
                self.rebuild_tree();
                self.lang_idx = 0;
                self.mode = Mode::Normal;
                self.message =
                    Some(t!("msg.opened", path = path.display().to_string()).to_string());
            }
            Err(e) => self.message = Some(error_message(&e)),
        }
    }

    /// Сохраняет переводы в выбранный путь и формат.
    fn save_to(&mut self, path: PathBuf, format: Format) {
        match self.store.save_as(path.clone(), format) {
            Ok(()) => {
                self.dirty = false;
                self.store.is_new = false;
                self.mode = Mode::Normal;
                if self.pending_reset {
                    self.pending_reset = false;
                    self.reset_to_empty();
                } else {
                    self.message =
                        Some(t!("msg.saved", path = path.display().to_string()).to_string());
                }
            }
            Err(e) => self.message = Some(error_message(&e)),
        }
    }

    fn start_edit(&mut self) {
        match self.focus {
            // В дереве ключей группа сворачивается, а ключ — правится.
            Panel::Keys => {
                let Some(row) = self.selected_key() else {
                    return;
                };
                if !row.leaf {
                    let path = row.path.clone();
                    if self.collapsed.contains(&path) {
                        self.collapsed.remove(&path);
                    } else {
                        self.collapsed.insert(path.clone());
                    }
                    self.rebuild_tree();
                    return;
                }
                let key = row.path.clone();
                let Some(lang) = self.selected_lang().cloned() else {
                    return;
                };
                self.start_translation_edit(key, lang);
            }
            // В таблице правим выбранную строку.
            Panel::Translations => {
                if let Some((key, lang)) = self.edit_target() {
                    self.start_translation_edit(key, lang);
                }
            }
            // В списке языков правим название языка.
            Panel::Languages => {
                if let Some(lang) = self.selected_lang().cloned() {
                    self.start_input(InputKind::RenameLang(lang.clone()), &lang);
                }
            }
        }
    }

    fn start_translation_edit(&mut self, key: String, lang: String) {
        let initial = self
            .store
            .translation(&key, &lang)
            .unwrap_or_default()
            .to_string();
        self.start_input(
            InputKind::EditTranslation {
                key: key.clone(),
                lang,
            },
            &initial,
        );
    }

    /// Поиск: Ctrl+F — в выбранной панели, Ctrl+Shift+F — везде.
    fn start_search(&mut self, scope: SearchScope) {
        self.search = Some(Search {
            query: String::new(),
            scope,
            panel: self.focus,
        });
        self.search_cursor = 0;
        self.mode = Mode::Search;
    }

    fn handle_search(&mut self, key: KeyEvent) {
        let Some(search) = &mut self.search else {
            self.mode = Mode::Normal;
            return;
        };
        match key.code {
            KeyCode::Esc => {
                // Esc — снять фильтр.
                self.search = None;
                self.mode = Mode::Normal;
            }
            KeyCode::Enter => {
                // Enter — применить фильтр, выйти из режима поиска,
                // чтобы можно было навигацией выбирать строки в панели.
                self.mode = Mode::Normal;
            }
            KeyCode::Backspace => {
                if self.search_cursor > 0 {
                    self.search_cursor -= 1;
                    let mut chars: Vec<char> = search.query.chars().collect();
                    chars.remove(self.search_cursor);
                    search.query = chars.into_iter().collect();
                }
            }
            KeyCode::Delete => {
                let mut chars: Vec<char> = search.query.chars().collect();
                if self.search_cursor < chars.len() {
                    chars.remove(self.search_cursor);
                    search.query = chars.into_iter().collect();
                }
            }
            KeyCode::Left => self.search_cursor = self.search_cursor.saturating_sub(1),
            KeyCode::Right => {
                let len = search.query.chars().count();
                self.search_cursor = (self.search_cursor + 1).min(len);
            }
            KeyCode::Home => self.search_cursor = 0,
            KeyCode::End => self.search_cursor = search.query.chars().count(),
            KeyCode::Char(ch) => {
                let mut chars: Vec<char> = search.query.chars().collect();
                chars.insert(self.search_cursor, ch);
                search.query = chars.into_iter().collect();
                self.search_cursor += 1;
            }
            _ => {}
        }
        // Фильтр применяется сразу, список перерисовывается на ходу.
        self.rebuild_tree();
        self.clamp_selections();
    }

    /// Обработка ввода в текстовом поле с выделением и навигацией по словам.
    fn handle_input(&mut self, key: KeyEvent) {
        let has_shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let has_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // Ctrl+A — выделить весь текст.
        if has_ctrl && key.code == KeyCode::Char('a') {
            self.selection_start = Some(0);
            self.cursor = self.input.len();
            return;
        }

        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                self.selection_start = None;
            }
            KeyCode::Enter => self.confirm_input(),
            KeyCode::Left => {
                if has_ctrl {
                    self.cursor = self.prev_word_boundary();
                } else {
                    self.cursor = self.cursor.saturating_sub(1);
                }
                if !has_shift {
                    self.selection_start = None;
                } else if self.selection_start.is_none() {
                    self.selection_start = Some(self.cursor);
                }
            }
            KeyCode::Right => {
                if has_ctrl {
                    self.cursor = self.next_word_boundary();
                } else {
                    self.cursor = (self.cursor + 1).min(self.input.len());
                }
                if !has_shift {
                    self.selection_start = None;
                } else if self.selection_start.is_none() {
                    self.selection_start = Some(self.cursor);
                }
            }
            KeyCode::Home => {
                if !has_shift {
                    self.selection_start = None;
                } else if self.selection_start.is_none() {
                    self.selection_start = Some(self.cursor);
                }
                self.cursor = 0;
            }
            KeyCode::End => {
                if !has_shift {
                    self.selection_start = None;
                } else if self.selection_start.is_none() {
                    self.selection_start = Some(self.cursor);
                }
                self.cursor = self.input.len();
            }
            KeyCode::Backspace => {
                if let Some(start) = self.selection_start {
                    let end = self.cursor;
                    let (min, max) = (start.min(end), start.max(end));
                    self.input.drain(min..max);
                    self.cursor = min;
                    self.selection_start = None;
                } else if self.cursor > 0 {
                    self.cursor -= 1;
                    self.input.remove(self.cursor);
                }
            }
            KeyCode::Delete => {
                if let Some(start) = self.selection_start {
                    let end = self.cursor;
                    let (min, max) = (start.min(end), start.max(end));
                    self.input.drain(min..max);
                    self.cursor = min;
                    self.selection_start = None;
                } else if self.cursor < self.input.len() {
                    self.input.remove(self.cursor);
                }
            }
            KeyCode::Char(ch) => {
                if let Some(start) = self.selection_start {
                    let end = self.cursor;
                    let (min, max) = (start.min(end), start.max(end));
                    self.input.drain(min..max);
                    self.cursor = min;
                    self.selection_start = None;
                }
                self.input.insert(self.cursor, ch);
                self.cursor += 1;
            }
            _ => {}
        }
    }

    /// Предыдущее начало слова от курсора.
    fn prev_word_boundary(&self) -> usize {
        let chars: Vec<char> = self.input.iter().cloned().collect();
        let mut pos = self.cursor;
        while pos > 0 && chars[pos - 1].is_whitespace() {
            pos -= 1;
        }
        while pos > 0 && !chars[pos - 1].is_whitespace() {
            pos -= 1;
        }
        pos
    }

    /// Следующий конец слова от курсора.
    fn next_word_boundary(&self) -> usize {
        let chars: Vec<char> = self.input.iter().cloned().collect();
        let mut pos = self.cursor;
        while pos < chars.len() && chars[pos].is_whitespace() {
            pos += 1;
        }
        while pos < chars.len() && !chars[pos].is_whitespace() {
            pos += 1;
        }
        pos
    }

    fn confirm_input(&mut self) {
        let kind = match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Input(kind) => kind,
            _ => return,
        };
        let text: String = self.input.iter().collect();
        let text = text.trim().to_string();
        match kind {
            InputKind::NewKey => {
                if text.is_empty() {
                    self.message = Some(t!("msg.empty_input").to_string());
                    return;
                }
                if self.store.add_key(&text) {
                    self.resort_new_catalog();
                    self.rebuild_tree();
                    self.key_row = self
                        .tree
                        .rows
                        .iter()
                        .position(|row| row.path == text)
                        .unwrap_or(0);
                    self.tr_idx = 0;
                    self.focus = Panel::Keys;
                    self.autosave();
                    self.message = Some(t!("msg.key_added", key = text).to_string());
                } else {
                    self.message = Some(t!("msg.key_exists", key = text).to_string());
                }
            }
            InputKind::RenameKey(old) => {
                if text.is_empty() {
                    self.message = Some(t!("msg.empty_input").to_string());
                    return;
                }
                if text == old {
                    return;
                }
                if self.store.keys.contains(&text) {
                    self.message = Some(t!("msg.key_exists", key = text).to_string());
                    return;
                }
                self.store.rename_key(&old, &text);
                self.rebuild_tree();
                self.key_row = self
                    .tree
                    .rows
                    .iter()
                    .position(|row| row.path == text)
                    .unwrap_or(self.key_row);
                self.autosave();
                self.message = Some(t!("msg.key_renamed", old = old, new = text).to_string());
            }
            InputKind::NewLang => {
                if text.is_empty() {
                    self.message = Some(t!("msg.empty_input").to_string());
                    return;
                }
                if !self.store.valid_lang(&text) {
                    self.message = Some(t!("msg.lang_invalid").to_string());
                    return;
                }
                if self.store.add_lang(&text) {
                    self.resort_new_catalog();
                    self.lang_idx = self
                        .store
                        .langs
                        .iter()
                        .position(|l| *l == text)
                        .unwrap_or(self.lang_idx);
                    self.tr_idx = 0;
                    self.autosave();
                    self.message = Some(t!("msg.lang_added", lang = text).to_string());
                } else {
                    self.message = Some(t!("msg.lang_exists", lang = text).to_string());
                }
            }
            InputKind::RenameLang(old) => {
                if text.is_empty() {
                    self.message = Some(t!("msg.empty_input").to_string());
                    return;
                }
                if !self.store.valid_lang(&text) {
                    self.message = Some(t!("msg.lang_invalid").to_string());
                    return;
                }
                if text == old {
                    return;
                }
                if self.store.langs.contains(&text) {
                    self.message = Some(t!("msg.lang_exists", lang = text).to_string());
                    return;
                }
                self.store.rename_lang(&old, &text);
                self.lang_idx = self
                    .store
                    .langs
                    .iter()
                    .position(|l| *l == text)
                    .unwrap_or(0);
                self.tr_idx = 0;
                self.autosave();
                self.message = Some(t!("msg.renamed", old = old, new = text).to_string());
            }
            InputKind::EditTranslation { key, lang } => {
                self.store.set_translation(&key, &lang, &text);
                self.autosave();
                let value = if text.is_empty() {
                    t!("value.none").to_string()
                } else {
                    text
                };
                self.message = Some(
                    t!("msg.translation_set", lang = lang, key = key, value = value).to_string(),
                );
            }
        }
    }

    fn handle_confirm(&mut self, key: KeyEvent) {
        let kind = match self.mode {
            Mode::Confirm(ref kind) => kind.clone(),
            _ => return,
        };
        let yes = bindings::matches(Action::Yes, &key) || bindings::matches(Action::Apply, &key);
        let no = bindings::matches(Action::No, &key);
        let cancel = bindings::matches(Action::Cancel, &key);

        if let ConfirmKind::Quit = kind {
            if yes {
                // Сохранить и выйти: без файла открываем диалог сохранения.
                self.mode = Mode::Normal;
                if self.store.path().is_none() {
                    self.start_format_picker();
                    return;
                }
                self.autosave();
                if !self.dirty {
                    self.quit = true;
                }
            } else if no {
                self.mode = Mode::Normal;
                self.quit = true;
            } else if cancel {
                self.mode = Mode::Normal;
            }
            return;
        }

        if let ConfirmKind::NewEditor = kind {
            if yes {
                // Сохранить текущие изменения и открыть новый пустой редактор.
                if self.store.path().is_none() {
                    self.pending_reset = true;
                    self.start_format_picker();
                    return;
                }
                self.autosave();
                self.reset_to_empty();
                return;
            } else if no {
                // Не сохранять изменения, открыть новый редактор.
                self.reset_to_empty();
                return;
            } else if cancel {
                // Отмена: вернуться к работе без изменений.
                self.mode = Mode::Normal;
                return;
            }
        }

        if !yes && !no && !cancel {
            return;
        }
        self.mode = Mode::Normal;
        if !yes {
            return;
        }
        match kind {
            ConfirmKind::DeleteKey(key) => {
                self.store.remove_key(&key);
                self.rebuild_tree();
                self.autosave();
                self.message = Some(t!("msg.key_deleted", key = key).to_string());
            }
            ConfirmKind::DeleteLang(lang) => {
                self.store.remove_lang(&lang);
                self.autosave();
                self.message = Some(t!("msg.lang_deleted", lang = lang).to_string());
            }
            ConfirmKind::Quit => unreachable!(),
            ConfirmKind::NewEditor => unreachable!(),
        }
        self.clamp_selections();
    }

    fn clamp_selections(&mut self) {
        self.lang_idx = self.lang_idx.min(self.store.langs.len().saturating_sub(1));
        self.key_row = self.key_row.min(self.tree.rows.len().saturating_sub(1));
        self.tr_idx = self.tr_idx.min(self.tr_rows().len().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyEventState;
    use crossterm::event::KeyModifiers;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    fn ctrl(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::CONTROL,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    fn ctrl_shift(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::CONTROL | KeyModifiers::SHIFT,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    /// Редактор без файла и без языков — как при запуске без аргументов.
    fn empty_app() -> App {
        App::new(None, &[], Vec::new(), "en".to_string())
    }

    /// Редактор с файлом: языки ru и en.
    fn app(dir: PathBuf) -> App {
        let langs = vec!["en".to_string(), "ru".to_string()];
        App::new(Some(dir), &langs.clone(), langs, "en".to_string())
    }

    fn type_text(app: &mut App, text: &str) {
        for ch in text.chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
    }

    #[test]
    fn editor_starts_empty_without_languages() {
        let app = empty_app();
        assert!(app.store.keys.is_empty());
        assert!(app.store.langs.is_empty());
        assert!(app.store.path().is_none());
    }

    #[test]
    fn add_key_and_language_depend_on_selected_panel() {
        let mut app = empty_app();

        // На панели языков `e` добавляет язык.
        app.focus = Panel::Languages;
        app.handle_key(key(KeyCode::Char('e')));
        type_text(&mut app, "en");
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.store.langs, vec!["en".to_string()]);

        // На панели ключей `e` добавляет ключ.
        app.focus = Panel::Keys;
        app.handle_key(key(KeyCode::Char('e')));
        type_text(&mut app, "Hello world");
        app.handle_key(key(KeyCode::Enter));
        assert!(app.store.keys.contains(&"Hello world".to_string()));
    }

    #[test]
    fn delete_depends_on_selected_panel() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_key("Hello world");
        app.rebuild_tree();

        // На панели языков `r` удаляет язык.
        app.focus = Panel::Languages;
        app.handle_key(key(KeyCode::Char('r')));
        assert!(matches!(
            app.mode,
            Mode::Confirm(ConfirmKind::DeleteLang(_))
        ));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.store.langs.is_empty());

        // На панели ключей `r` удаляет ключ.
        app.focus = Panel::Keys;
        app.handle_key(key(KeyCode::Char('r')));
        assert!(matches!(app.mode, Mode::Confirm(ConfirmKind::DeleteKey(_))));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.store.keys.is_empty());
    }

    #[test]
    fn rename_key_with_f2() {
        let mut app = empty_app();
        app.store.add_key("Hello world");
        app.rebuild_tree();
        app.focus = Panel::Keys;

        app.handle_key(key(KeyCode::F(2)));
        assert!(matches!(app.mode, Mode::Input(InputKind::RenameKey(_))));
        for _ in 0.."Hello world".chars().count() {
            app.handle_key(key(KeyCode::Backspace));
        }
        type_text(&mut app, "Hi");
        app.handle_key(key(KeyCode::Enter));

        assert!(app.store.keys.contains(&"Hi".to_string()));
    }

    #[test]
    fn new_key_becomes_default_translation() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_lang("ru");
        app.focus = Panel::Keys;
        app.handle_key(key(KeyCode::Char('e')));
        type_text(&mut app, "Hello world");
        app.handle_key(key(KeyCode::Enter));

        assert_eq!(app.store.translation("Hello world", "en"), Some(""));
        assert_eq!(app.store.translation("Hello world", "ru"), Some(""));
    }

    #[test]
    fn new_key_appears_in_tree_as_hierarchy() {
        let mut app = empty_app();
        app.focus = Panel::Keys;
        app.handle_key(key(KeyCode::Char('e')));
        type_text(&mut app, "settings.menu.title");
        app.handle_key(key(KeyCode::Enter));

        let rows: Vec<String> = app
            .tree
            .rows
            .iter()
            .map(|row| format!("{}{}", row.prefix, row.name))
            .collect();
        assert_eq!(rows, vec!["settings", "└── menu", "    └── title"]);
    }

    #[test]
    fn translation_is_edited_for_selected_language() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_lang("ru");
        app.store.add_key("Hello world");
        app.rebuild_tree();
        app.lang_idx = 1;
        app.focus = Panel::Keys;
        app.handle_key(key(KeyCode::Enter));

        assert!(matches!(
            app.mode,
            Mode::Input(InputKind::EditTranslation { .. })
        ));
        for _ in 0.."Hello world".chars().count() {
            app.handle_key(key(KeyCode::Backspace));
        }
        type_text(&mut app, "Привет");
        app.handle_key(key(KeyCode::Enter));

        assert_eq!(app.store.translation("Hello world", "ru"), Some("Привет"));
        assert_eq!(app.store.translation("Hello world", "en"), Some(""));
    }

    #[test]
    fn changes_are_saved_automatically() {
        let dir = temp_dir("trtui_test_app_autosave");
        let mut app = app(dir.clone());
        app.store.add_key("Hello world");
        app.autosave();

        let yaml = std::fs::read_to_string(dir.join("en.yml")).unwrap();
        assert!(yaml.contains("Hello world"));
        assert!(!app.dirty);
    }

    #[test]
    fn save_dialog_picks_format() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_key("Hello world");
        app.handle_key(key(KeyCode::Char('s')));

        // Сначала выбирается формат из списка.
        assert!(matches!(app.mode, Mode::Format { .. }));
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.format_idx, 2);

        // После выбора формата запрашивается системное окно сохранения.
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.mode, Mode::Normal));
        assert!(matches!(app.native, Some(NativeAction::Save(_))));
    }

    #[test]
    fn open_requests_native_dialog() {
        let mut app = empty_app();
        app.handle_key(key(KeyCode::Char('o')));
        assert!(matches!(app.native, Some(NativeAction::Open)));
    }

    #[test]
    fn open_path_loads_catalog() {
        let dir = temp_dir("trtui_test_app_open");
        std::fs::write(dir.join("en.yml"), "hello: Hello\n").unwrap();

        let mut app = empty_app();
        app.open_path(dir.clone());

        assert_eq!(app.store.keys, vec!["hello".to_string()]);
        assert_eq!(app.store.translation("hello", "en"), Some("Hello"));
    }

    #[test]
    fn group_is_folded_and_unfolded_with_enter() {
        let mut app = empty_app();
        app.store.add_key("settings.menu.title");
        app.rebuild_tree();
        app.focus = Panel::Keys;

        app.handle_key(key(KeyCode::Enter));
        assert!(app.collapsed.contains("settings"));
        assert_eq!(app.tree.rows.len(), 1);

        app.handle_key(key(KeyCode::Enter));
        assert!(app.collapsed.is_empty());
        assert_eq!(app.tree.rows.len(), 3);
    }

    #[test]
    fn all_groups_are_folded_with_ctrl_g() {
        let mut app = empty_app();
        app.store.add_key("settings.menu.title");
        app.store.add_key("about");
        app.rebuild_tree();

        app.handle_key(ctrl(KeyCode::Char('g')));
        assert!(app.collapsed.contains("settings"));
        assert!(app.collapsed.contains("settings.menu"));

        app.handle_key(ctrl(KeyCode::Char('g')));
        assert!(app.collapsed.is_empty());
    }

    #[test]
    fn single_group_toggled_with_g() {
        let mut app = empty_app();
        app.store.add_key("settings.menu.title");
        app.store.add_key("settings.menu.subtitle");
        app.rebuild_tree();
        app.focus = Panel::Keys;

        // Находим строку группы "settings.menu" и выделяем её.
        let group_idx = app
            .tree
            .rows
            .iter()
            .position(|row| row.path == "settings.menu")
            .expect("группа settings.menu должна быть в дереве");
        app.key_row = group_idx;

        // Нажимаем `g` — группа должна свернуться.
        app.handle_key(key(KeyCode::Char('g')));
        assert!(app.collapsed.contains("settings.menu"));

        // Снова нажимаем `g` — группа должна развернуться.
        app.handle_key(key(KeyCode::Char('g')));
        assert!(!app.collapsed.contains("settings.menu"));
    }

    #[test]
    fn tab_switches_panel_order() {
        let mut app = empty_app();
        assert_eq!(app.order, PanelOrder::LanguagesFirst);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.order, PanelOrder::KeysFirst);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.order, PanelOrder::LanguagesFirst);
    }

    #[test]
    fn switching_to_mode_without_languages_moves_focus_to_keys() {
        let mut app = empty_app();
        app.focus = Panel::Languages;
        app.handle_key(key(KeyCode::Tab));
        // Во втором режиме панели языков нет — фокус на ключах.
        assert_eq!(app.focus, Panel::Keys);
    }

    #[test]
    fn collapsed_group_still_shows_translated_count() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_key("settings.menu.title");
        app.store.add_key("settings.menu.appearance.theme");
        // Перевод только у одного ключа группы.
        app.store
            .set_translation("settings.menu.title", "en", "Title");
        app.store
            .set_translation("settings.menu.appearance.theme", "en", "");
        app.rebuild_tree();

        // Сворачиваем группу — потомки скрыты, но счётчик остаётся верным.
        app.focus = Panel::Keys;
        app.handle_key(key(KeyCode::Enter));
        assert!(app.collapsed.contains("settings"));

        let rows = app.tr_rows();
        let group = rows
            .iter()
            .find(|row| row.is_group && row.left == "settings")
            .expect("группа settings");
        assert_eq!(group.right, "1/2");
    }

    #[test]
    fn translation_states_are_counted_per_language() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_lang("ru");
        app.store.add_key("a");
        app.store.add_key("b");
        // На английском переведён один ключ из двух, на русском — ни одного.
        app.store.set_translation("a", "en", "A");
        app.store.set_translation("b", "en", "");
        app.store.set_translation("a", "ru", "");
        app.store.set_translation("b", "ru", "");

        assert_eq!(app.lang_state("en"), TranslationState::Partial);
        assert_eq!(app.lang_state("ru"), TranslationState::Missing);
    }

    #[test]
    fn sorting_can_be_switched_off() {
        let mut app = empty_app();
        app.store.add_key("bb");
        app.store.add_key("a");
        app.rebuild_tree();
        assert_eq!(app.tree.rows[0].name, "a");

        app.focus = Panel::Keys;
        app.handle_key(key(KeyCode::Char('1')));
        assert!(!app.key_sort.alpha);
        app.handle_key(key(KeyCode::Char('2')));
        assert!(!app.key_sort.length);

        let names: Vec<&str> = app.tree.rows.iter().map(|row| row.name.as_str()).collect();
        let keys: Vec<&str> = app.store.keys.iter().map(|key| key.as_str()).collect();
        assert_eq!(names, keys);
    }

    #[test]
    fn builtin_catalog_is_copied_into_editor() {
        let mut app = empty_app();
        app.handle_key(ctrl(KeyCode::Char('d')));

        assert!(app.store.keys.contains(&"panel.keys".to_string()));
        assert_eq!(app.store.translation("panel.keys", "ru"), Some("Ключи"));
    }

    #[test]
    fn search_filters_keys() {
        let mut app = empty_app();
        app.store.add_key("settings.menu.title");
        app.store.add_key("about");
        app.rebuild_tree();
        app.focus = Panel::Keys;

        app.handle_key(ctrl(KeyCode::Char('f')));
        assert!(matches!(app.mode, Mode::Search));
        type_text(&mut app, "menu");
        app.handle_key(key(KeyCode::Enter));

        let names: Vec<&str> = app.tree.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, vec!["settings", "menu", "title"]);
    }

    #[test]
    fn search_everywhere_filters_languages_too() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_lang("ru");
        app.focus = Panel::Languages;

        app.handle_key(ctrl_shift(KeyCode::Char('f')));
        type_text(&mut app, "ru");
        app.handle_key(key(KeyCode::Enter));

        let codes: Vec<String> = app.lang_rows().iter().map(|row| row.code.clone()).collect();
        assert_eq!(codes, vec!["ru".to_string()]);
    }

    #[test]
    fn quit_with_changes_asks_for_confirmation() {
        let mut app = empty_app();
        app.store.add_key("Hello world");
        app.dirty = true;
        app.handle_key(key(KeyCode::Char('q')));

        assert!(matches!(app.mode, Mode::Confirm(ConfirmKind::Quit)));
        assert!(!app.quit);
    }

    #[test]
    fn quit_without_changes_exits_immediately() {
        let mut app = empty_app();
        app.handle_key(key(KeyCode::Char('q')));
        assert!(app.quit);
    }

    #[test]
    fn interface_language_switches_between_available_locales() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        let langs = vec!["en".to_string(), "ru".to_string()];
        let mut app = App::new(None, &[], langs.clone(), "en".to_string());
        app.ui_locales = langs;
        app.handle_key(key(KeyCode::Char('l'))); // РѕС‚РєСЂС‹С‚СЊ РјРµРЅСЋ СЏР·С‹РєРѕРІ
        app.handle_key(key(KeyCode::Down)); // РІС‹Р±СЂР°С‚СЊ "ru"
        app.handle_key(key(KeyCode::Enter)); // РїРѕРґС‚РІРµСЂРґРёС‚СЊ РїРµСЂРµРєР»СЋС‡РµРЅРёРµ

        assert_eq!(app.ui_lang, "ru");
        assert_eq!(&*rust_i18n::locale(), "ru");
    }

    #[test]
    fn placeholders_are_compared_with_source_language() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_lang("ru");
        app.store.add_key("greet");
        app.store.set_translation("greet", "en", "Hello %{name}");
        app.store.set_translation("greet", "ru", "Привет");
        app.rebuild_tree();
        // Смотрим на русский перевод, исходный — английский.
        app.lang_idx = 1;

        let rows = app.tr_rows();
        assert!(rows.iter().any(|row| row.placeholders_differ));
    }
}
