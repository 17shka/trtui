use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;

#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

use rust_i18n::{set_locale, t};

use crate::bindings::{self, Action};
use crate::i18n;
use crate::platform::{self, DefaultTerminal, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crate::store::{Format, Store, StoreError};
use crate::tree::{KeyTree, SortCriterion, SortOptions, SortType};
use crate::ui;

/// Editor panels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Panel {
    /// List of languages.
    Languages,
    /// Key tree.
    Keys,
    /// Translations of the selected key.
    Translations,
}

/// Panel order — switched with Tab.
///
/// The screen order is always «languages → keys → translations», only the
/// logic differs: in the first mode the focus is on the language, in the
/// second all translations of the selected key are immediately visible.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PanelOrder {
    /// Focus on language: key translations on the selected language are shown on the right.
    LanguagesFirst,
    /// Everything visible at once: translations of the selected key on all languages are shown on the right.
    KeysFirst,
}

/// What to search — only in the selected panel.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SearchScope {
    Focused,
}

/// Search state.
#[derive(Clone)]
pub struct Search {
    /// Search scope — kept for future use.
    #[allow(dead_code)]
    pub scope: SearchScope,
    /// Current active search panel (cursor and input are here).
    pub panel: Panel,
    /// Search queries for each panel.
    pub queries: HashMap<Panel, String>,
    /// Cursor in the search line for each panel.
    pub cursors: HashMap<Panel, usize>,
    /// Search is fixed: characters are not typed, only navigation.
    pub fixed: bool,
}

#[derive(Clone)]
pub enum InputKind {
    NewKey,
    RenameKey(String),
    NewLang,
    RenameLang(String),
    EditTranslation { key: String, lang: String },
}

/// What the system file dialog does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NativeAction {
    /// Open a localization file.
    OpenFile,
    /// Open a localization folder.
    OpenFolder,
    /// Save to the selected file.
    Save(Format),
}

#[derive(Clone)]
pub enum ConfirmKind {
    DeleteKey(String),
    DeleteLang(String),
    DeleteGroup(String),
    /// Quit with unsaved changes.
    Quit,
    /// New empty editor: save / don't save / cancel.
    NewEditor,
}

pub enum Mode {
    Normal,
    Input(InputKind),
    Confirm(ConfirmKind),
    /// Search: entering a query.
    Search,
    /// Choosing file format before saving.
    Format {
        format: Format,
        query: String,
    },
    /// Choosing interface language from a list.
    SelectLang {
        selected: usize,
        query: String,
    },
    /// Choosing open source: file or folder.
    OpenChoice,
    /// Sort settings panel.
    SortPanel {
        tab: usize,
        selected: usize,
    },
}

/// Language list row.
pub struct LangRow {
    pub code: String,
    pub translated: usize,
    pub total: usize,
}

/// Translations table row.
pub struct TrRow {
    /// What is shown on the left: key name or language.
    pub left: String,
    /// Full key path for comment lookup.
    pub path: String,
    /// Translation text.
    pub right: String,
    /// No translation.
    pub missing: bool,
    /// Row is a key group, no translation of its own.
    pub is_group: bool,
    /// Translation placeholders differ from the source key.
    pub placeholders_differ: bool,
    /// Group translation state (Complete for non-groups).
    pub state: TranslationState,
}

pub struct App {
    pub store: Store,
    pub tree: KeyTree,
    pub focus: Panel,
    /// Panel order on screen.
    pub order: PanelOrder,
    /// Selected language in the language list.
    pub lang_idx: usize,
    /// Selected row of the key tree.
    pub key_row: usize,

    /// Selected row of the translations table.
    pub tr_idx: usize,
    pub input: Vec<char>,
    pub cursor: usize,
    /// Start of text selection (Some means active selection).
    pub selection_start: Option<usize>,
    pub mode: Mode,
    /// Whether there are unsaved changes (file not yet chosen).
    pub dirty: bool,
    pub message: Option<String>,
    pub quit: bool,
    /// Current interface language and list of available interface languages.
    pub ui_lang: String,
    pub ui_locales: Vec<String>,
    /// Collapsed key groups.
    pub collapsed: HashSet<String>,
    /// State of collapsed groups before search started (restored on search exit).
    search_saved_collapsed: Option<HashSet<String>>,
    /// Key and language sorting — for display only.
    pub key_sort: SortOptions,
    pub lang_sort: SortOptions,
    /// Active search.
    pub search: Option<Search>,
    /// Request to show the system file dialog.
    pub native: Option<NativeAction>,
    /// Selected format in the format picker dialog.
    pub format_idx: usize,
    /// After saving, reset editor to empty state.
    pub pending_reset: bool,
    /// Return to Search mode after leaving Input/Confirm mode.
    pub return_to_search: bool,
}

/// How many keys of a path are translated for the selected language.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TranslationState {
    /// All keys translated.
    Complete,
    /// Some keys translated.
    Partial,
    /// No key translated.
    Missing,
}

impl App {
    /// Translation state of a language: how many keys are translated on it.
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

    /// Key state across all languages: yellow if translation missing for 1+
    /// languages, red if missing for all languages, default color otherwise.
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

    /// Group state across all languages: yellow if at least one key is yellow,
    /// red if all keys are red, default color otherwise.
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

    /// Key state for a target language: red if no translation, default color otherwise.
    pub fn key_state_single_lang(&self, path: &str, lang: &str) -> TranslationState {
        if self.store.translation(path, lang).is_some() {
            TranslationState::Complete
        } else {
            TranslationState::Missing
        }
    }

    /// Group state for a target language:
    /// red if no keys have a translation;
    /// yellow if 1 or more keys are missing a translation;
    /// default color if all keys are translated.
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
        let mut any_missing = false;
        for key in leaf_keys {
            if self.store.translation(key, lang).is_some() {
                has_translation = true;
            } else {
                any_missing = true;
            }
        }

        if !has_translation {
            TranslationState::Missing
        } else if any_missing {
            TranslationState::Partial
        } else {
            TranslationState::Complete
        }
    }
}

/// Human-readable storage error message in the interface language.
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
            search_saved_collapsed: None,
            key_sort: SortOptions::all(),
            lang_sort: SortOptions::all(),
            search: None,
            native: None,
            format_idx: 0,
            pending_reset: false,
            return_to_search: false,
        }
    }

    /// Selected catalog language.
    pub fn selected_lang(&self) -> Option<&String> {
        self.store.langs.get(self.lang_idx)
    }

    /// Selected key tree node.
    pub fn selected_key(&self) -> Option<&crate::tree::Row> {
        self.tree.row(self.key_row)
    }

    /// Middle panel: selects what is shown on the right.
    fn middle_panel(&self) -> Panel {
        match self.order {
            PanelOrder::LanguagesFirst => Panel::Keys,
            PanelOrder::KeysFirst => Panel::Languages,
        }
    }

    /// Selected row of the translations panel.
    pub fn tr_selected(&self) -> usize {
        match self.order {
            PanelOrder::LanguagesFirst => self.key_row,
            PanelOrder::KeysFirst => self.lang_idx,
        }
    }

    /// Language list rows — in sort order and accounting for search.
    pub fn lang_rows(&self) -> Vec<LangRow> {
        let mut langs: Vec<&String> = self.store.langs.iter().collect();
        langs.sort_by(|a, b| self.lang_sort.compare(a, b));
        langs
            .into_iter()
            .map(|lang| LangRow {
                code: lang.clone(),
                translated: self.store.translated_count(lang),
                total: self.store.keys.len(),
            })
            .filter(|row| self.matches_search(Panel::Languages, &[row.code.as_str()]))
            .collect()
    }

    /// Translations panel rows.
    ///
    /// In «languages → keys» order, the right side shows translations of tree keys on the
    /// selected language; in «keys → languages» order — translations of the selected key
    /// on all languages. In both cases, rows match the middle panel.
    pub fn tr_rows(&self) -> Vec<TrRow> {
        match self.order {
            PanelOrder::LanguagesFirst => self.tr_rows_by_key(),
            PanelOrder::KeysFirst => self.tr_rows_by_lang(),
        }
    }

    /// Translations of tree keys on the selected language.
    fn tr_rows_by_key(&self) -> Vec<TrRow> {
        let lang = self.selected_lang().cloned().unwrap_or_default();
        let source = self.source_lang();
        self.tree
            .rows
            .iter()
            .map(|row| {
                if !row.leaf {
                    // Group: show how many of its keys are translated.
                    let (translated, total) = self.group_counts(&row.path, &lang);
                    let state = if total == 0 {
                        TranslationState::Complete
                    } else if translated == 0 {
                        TranslationState::Missing
                    } else if translated == total {
                        TranslationState::Complete
                    } else {
                        TranslationState::Partial
                    };
                    return TrRow {
                        left: row.name.clone(),
                        path: row.path.clone(),
                        right: format!("{translated}/{total}"),
                        missing: false,
                        is_group: true,
                        placeholders_differ: false,
                        state,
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
                    state: TranslationState::Complete,
                }
            })
            .filter(|row| {
                // Groups are not filtered — the tree is already filtered, and without groups
                // it is unclear which branch the key belongs to.
                if row.is_group {
                    return true;
                }
                self.matches_search(Panel::Translations, &[&row.path, &row.left, &row.right])
            })
            .collect()
    }

    /// Translations of the selected key on all languages.
    fn tr_rows_by_lang(&self) -> Vec<TrRow> {
        let key = self.selected_key().map(|row| row.path.clone());
        let source = self.source_lang();
        let is_group = self.selected_key().map(|row| !row.leaf).unwrap_or(false);
        self.lang_rows()
            .iter()
            .map(|row| {
                if is_group {
                    // Group: how many of its keys are translated on this language.
                    let path = key.clone().unwrap_or_default();
                    let (translated, total) = self.group_counts(&path, &row.code);
                    let state = if total == 0 {
                        TranslationState::Complete
                    } else if translated == 0 {
                        TranslationState::Missing
                    } else if translated == total {
                        TranslationState::Complete
                    } else {
                        TranslationState::Partial
                    };
                    return TrRow {
                        left: row.code.clone(),
                        path: path.clone(),
                        right: format!("{translated}/{total}"),
                        missing: false,
                        is_group: true,
                        placeholders_differ: false,
                        state,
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
                    state: TranslationState::Complete,
                }
            })
            .filter(|row| {
                // Groups are not filtered — without them it is unclear which branch the key belongs to.
                if row.is_group {
                    return true;
                }
                self.matches_search(Panel::Translations, &[&row.path, &row.left, &row.right])
            })
            .collect()
    }

    /// How many group keys are translated on a language.
    ///
    /// Counts all catalog keys, not just visible ones: a collapsed group's descendants
    /// are hidden, but the number of translated keys is still needed.
    fn group_counts(&self, path: &str, lang: &str) -> (usize, usize) {
        let keys = self.keys_under(path);
        // Only group leaves: the group path itself is not counted as a key.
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
        let total = leaf_keys.len();
        let translated = leaf_keys
            .iter()
            .filter(|key| self.store.translation(key, lang).is_some())
            .count();
        (translated, total)
    }

    /// All catalog keys at and below the path.
    fn keys_under(&self, path: &str) -> Vec<String> {
        let prefix = format!("{path}.");
        self.store
            .keys
            .iter()
            .filter(|key| *key == path || key.starts_with(&prefix))
            .cloned()
            .collect()
    }

    /// Source language: other translations look at it.
    fn source_lang(&self) -> Option<&String> {
        self.store
            .langs
            .iter()
            .find(|lang| lang.as_str() == "en")
            .or_else(|| self.store.langs.first())
    }

    /// Whether a line matches the combined search across all panels.
    ///
    /// All non-empty queries must match (AND logic).
    /// For the languages panel, only the language query is checked;
    /// for the keys and translations panels — key and translation queries.
    fn matches_search(&self, panel: Panel, parts: &[&str]) -> bool {
        let Some(search) = &self.search else {
            return true;
        };
        let relevant: Vec<&Panel> = match panel {
            Panel::Languages => vec![&Panel::Languages],
            Panel::Keys | Panel::Translations => {
                vec![&Panel::Keys, &Panel::Translations]
            }
        };
        for p in relevant {
            let Some(query) = search.queries.get(p) else {
                continue;
            };
            if query.is_empty() {
                continue;
            }
            let q = query.to_lowercase();
            if !parts.iter().any(|part| part.to_lowercase().contains(&q)) {
                return false;
            }
        }
        true
    }

    /// Key and language edited by the selected translation row.
    pub fn edit_target(&self) -> Option<(String, String)> {
        let row = self.selected_key()?;
        if !row.leaf {
            return None;
        }
        let lang = self.selected_lang()?.clone();
        Some((row.path.clone(), lang))
    }

    /// The keys panel shows only matches, but parent groups remain: the tree
    /// itself adds missing levels.
    pub fn rebuild_tree(&mut self) {
        let keys = self.filtered_keys();
        self.tree = KeyTree::build(&keys, &self.key_sort, &self.collapsed);
        self.key_row = self.key_row.min(self.tree.rows.len().saturating_sub(1));
        self.tr_idx = 0;
    }

    /// Keys matching the combined search.
    ///
    /// The key query filters by key name, the translation query — by translation content.
    /// Both are applied together (AND logic).
    fn filtered_keys(&self) -> Vec<String> {
        let Some(search) = &self.search else {
            return self.store.keys.clone();
        };
        let mut keys: Vec<String> = self.store.keys.clone();
        // Filter by key.
        if let Some(query) = search.queries.get(&Panel::Keys) {
            let q = query.to_lowercase();
            if !q.is_empty() {
                keys.retain(|key| key.to_lowercase().contains(&q));
            }
        }
        // Filter by translation.
        if let Some(query) = search.queries.get(&Panel::Translations) {
            let q = query.to_lowercase();
            if !q.is_empty() {
                keys.retain(|key| {
                    self.store.langs.iter().any(|lang| {
                        self.store
                            .translation(key, lang)
                            .map(|t| t.to_lowercase().contains(&q))
                            .unwrap_or(false)
                    })
                });
            }
        }
        keys
    }

    /// A catalog created from scratch is written in order — as it looks in the editor.
    /// For an existing catalog, the file order is not changed: sorting only affects display.
    fn resort_new_catalog(&mut self) {
        if !self.store.is_new {
            return;
        }
        let key_sort = &self.key_sort;
        let lang_sort = &self.lang_sort;
        self.store.keys.sort_by(|a, b| key_sort.compare(a, b));
        self.store.langs.sort_by(|a, b| lang_sort.compare(a, b));
    }

    /// Saves changes: immediately if a file is chosen, otherwise waits for the save button.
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

/// rust-i18n placeholders: `%{name}`.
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

/// rust-i18n placeholders: `%{name}`.
/// Run the application event loop (desktop — synchronous).
#[cfg(not(target_arch = "wasm32"))]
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
        // System file dialog: terminal is temporarily disabled.
        if let Some(action) = app.native.take() {
            terminal = native_dialog(terminal, action, &mut app)?;
            continue;
        }
        if platform::poll(Duration::from_millis(250))? {
            let platform::Event::Key(key) = platform::read()?;
            if key.kind == KeyEventKind::Press {
                app.handle_key(key);
            }
        }
    }
    Ok(())
}

/// Run the application event loop (Web/WASM — callback-based).
#[allow(clippy::type_complexity)]
#[cfg(target_arch = "wasm32")]
pub fn run(
    mut terminal: DefaultTerminal,
    path: Option<PathBuf>,
    default_langs: Vec<String>,
    ui_locales: Vec<String>,
    ui_lang: String,
) -> io::Result<()> {
    use std::cell::RefCell;
    use std::rc::Rc;
    use wasm_bindgen::JsCast;
    use wasm_bindgen::prelude::Closure;
    use web_sys::window;

    use ratzilla::WebRenderer;

    let app = Rc::new(RefCell::new(App::new(
        path,
        &default_langs,
        ui_locales,
        ui_lang,
    )));
    let app_for_key = app.clone();

    // Register key event callback.
    terminal
        .on_key_event(move |key_event| {
            let mut app = app_for_key.borrow_mut();
            let key = crate::platform::convert_key(key_event);
            if key.kind == KeyEventKind::Press {
                app.handle_key(key);
            }

            // Handle file dialogs triggered by key press.
            if let Some(action) = app.native.take() {
                let app_clone = app_for_key.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    let path = match action {
                        NativeAction::OpenFile => {
                            platform::open_file_dialog_async(
                                &t!("dialog.open"),
                                &[
                                    (
                                        &t!("dialog.filter_locale"),
                                        &["yml", "yaml", "toml", "json"] as &[&str],
                                    ),
                                    (&t!("dialog.filter_all"), &["*"] as &[&str]),
                                ],
                            )
                            .await
                        }
                        NativeAction::OpenFolder => {
                            platform::open_folder_dialog_async(&t!("dialog.open_folder")).await
                        }
                        NativeAction::Save(format) => {
                            platform::save_file_dialog_async(
                                &t!("dialog.save_as"),
                                default_file_name(format),
                                &[],
                            )
                            .await
                        }
                    };
                    if let Some(path) = path {
                        match action {
                            NativeAction::OpenFile | NativeAction::OpenFolder => {
                                app_clone.borrow_mut().open_path(path);
                            }
                            NativeAction::Save(format) => {
                                app_clone.borrow_mut().save_to(path, format);
                            }
                        }
                    }
                });
            }
        })
        .map_err(|e| io::Error::other(e.to_string()))?;

    // Set up animation frame render loop.
    let app_for_draw = app.clone();
    let f: Rc<RefCell<Option<Closure<dyn FnMut()>>>> = Rc::new(RefCell::new(None));
    let g = f.clone();

    *g.borrow_mut() = Some(Closure::wrap(Box::new(move || {
        let app = app_for_draw.borrow();
        if app.quit {
            return;
        }
        terminal
            .draw(|frame| {
                ui::draw(frame, &app);
            })
            .unwrap();

        // Request next frame.
        if let Some(win) = window() {
            let _ =
                win.request_animation_frame(f.borrow().as_ref().unwrap().as_ref().unchecked_ref());
        }
    }) as Box<dyn FnMut()>));

    if let Some(win) = window() {
        let _ = win.request_animation_frame(g.borrow().as_ref().unwrap().as_ref().unchecked_ref());
    }

    Ok(())
}

/// System file dialog: terminal is temporarily disabled (desktop — synchronous).
#[cfg(not(target_arch = "wasm32"))]
fn native_dialog(
    _terminal: DefaultTerminal,
    action: NativeAction,
    app: &mut App,
) -> io::Result<DefaultTerminal> {
    platform::restore();
    let path = match action {
        NativeAction::OpenFile => open_file_dialog(),
        NativeAction::OpenFolder => open_folder_dialog(),
        NativeAction::Save(format) => {
            platform::save_file_dialog(&t!("dialog.save_as"), default_file_name(format), &[])
        }
    };
    let terminal = platform::init()?;
    if let Some(path) = path {
        match action {
            NativeAction::OpenFile | NativeAction::OpenFolder => app.open_path(path),
            NativeAction::Save(format) => app.save_to(path, format),
        }
    }
    Ok(terminal)
}

/// System file dialog: terminal is temporarily disabled (Web/WASM — asynchronous).
#[allow(dead_code)]
#[cfg(target_arch = "wasm32")]
async fn native_dialog_wasm(action: NativeAction, app: &mut App) -> io::Result<()> {
    let path = match action {
        NativeAction::OpenFile => {
            platform::open_file_dialog_async(
                &t!("dialog.open"),
                &[
                    (
                        &t!("dialog.filter_locale"),
                        &["yml", "yaml", "toml", "json"] as &[&str],
                    ),
                    (&t!("dialog.filter_all"), &["*"] as &[&str]),
                ],
            )
            .await
        }
        NativeAction::OpenFolder => {
            platform::open_folder_dialog_async(&t!("dialog.open_folder")).await
        }
        NativeAction::Save(format) => {
            platform::save_file_dialog_async(&t!("dialog.save_as"), default_file_name(format), &[])
                .await
        }
    };
    if let Some(path) = path {
        match action {
            NativeAction::OpenFile | NativeAction::OpenFolder => app.open_path(path),
            NativeAction::Save(format) => app.save_to(path, format),
        }
    }
    Ok(())
}

/// Open file dialog for localization files (desktop).
#[cfg(not(target_arch = "wasm32"))]
fn open_file_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(t!("dialog.open"))
        .add_filter(t!("dialog.filter_locale"), &["yml", "yaml", "toml", "json"])
        .add_filter(t!("dialog.filter_all"), &["*"])
        .pick_file()
}

/// Open folder dialog for localization folder (desktop).
#[cfg(not(target_arch = "wasm32"))]
fn open_folder_dialog() -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(t!("dialog.open_folder"))
        .pick_folder()
}

/// Default file name for the format.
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
            Mode::OpenChoice => self.handle_open_choice(key),
            Mode::SortPanel { .. } => self.handle_sort_panel(key),
        }
    }

    fn handle_normal(&mut self, key: KeyEvent) {
        if bindings::matches(Action::Save, &key) {
            self.start_format_picker();
            return;
        }
        if bindings::matches(Action::Open, &key) {
            self.mode = Mode::OpenChoice;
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
        if bindings::matches(Action::SortPanel, &key) {
            self.start_sort_panel();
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

    /// Panels on screen.
    ///
    /// In the first mode — languages, keys, translations; in the second — keys and
    /// Lists panels in the current order.
    fn panels(&self) -> &[Panel] {
        match self.order {
            PanelOrder::LanguagesFirst => &[Panel::Languages, Panel::Keys, Panel::Translations],
            PanelOrder::KeysFirst => &[Panel::Keys, Panel::Languages, Panel::Translations],
        }
    }

    fn next_panel(&self, delta: i32) -> Panel {
        let panels = self.panels();
        let idx = panels.iter().position(|p| *p == self.focus).unwrap_or(0) as i32;
        let next = (idx + delta).rem_euclid(panels.len() as i32) as usize;
        panels[next]
    }

    /// Changes panel order: languages-keys or keys-languages.
    fn toggle_order(&mut self) {
        self.order = match self.order {
            PanelOrder::LanguagesFirst => PanelOrder::KeysFirst,
            PanelOrder::KeysFirst => PanelOrder::LanguagesFirst,
        };
        // If the languages panel is not in the new mode — focus on keys.
        if self.focus == Panel::Languages && !self.panels().contains(&Panel::Languages) {
            self.focus = Panel::Keys;
        }
    }

    /// Switches the interface language to the specified one.
    fn switch_ui_lang(&mut self, lang: &str) {
        self.ui_lang = lang.to_string();
        set_locale(lang);
        self.message = Some(t!("msg.lang_switched", lang = i18n::lang_label(lang)).to_string());
    }

    /// Opens the interface language selection menu.
    fn start_select_lang(&mut self) {
        if self.ui_locales.is_empty() {
            return;
        }
        self.mode = Mode::SelectLang {
            selected: 0,
            query: String::new(),
        };
    }

    /// Handles key presses in the language selection menu.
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

    /// Handle open source choice: file or folder.
    fn handle_open_choice(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
            }
            KeyCode::Char('f') | KeyCode::Char('F') => {
                self.mode = Mode::Normal;
                self.native = Some(NativeAction::OpenFile);
            }
            KeyCode::Char('d') | KeyCode::Char('D') => {
                self.mode = Mode::Normal;
                self.native = Some(NativeAction::OpenFolder);
            }
            _ => {}
        }
    }

    /// `n` — new empty editor.
    fn start_new_editor(&mut self) {
        if self.dirty {
            self.mode = Mode::Confirm(ConfirmKind::NewEditor);
        } else {
            self.reset_to_empty();
        }
    }

    /// Resets the editor to empty state.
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

    /// Opens the locales directory and makes a copy so the original is not edited.
    /// Works only in debug builds (cargo run, not release).
    fn duplicate_builtin(&mut self) {
        if !cfg!(debug_assertions) {
            self.message = Some("Ctrl+D is only available in debug builds".to_string());
            return;
        }
        let locales_dir = PathBuf::from("locales");
        if !locales_dir.exists() {
            self.message = Some("locales directory not found".to_string());
            return;
        }
        let copy_dir = std::env::temp_dir().join(".trtui_locales_editor");
        let _ = std::fs::remove_dir_all(&copy_dir);
        let _ = std::fs::create_dir_all(&copy_dir);
        if let Ok(entries) = std::fs::read_dir(&locales_dir) {
            for entry in entries.filter_map(Result::ok) {
                let file_name = entry.file_name();
                let dest = copy_dir.join(file_name);
                let _ = std::fs::copy(entry.path(), dest);
            }
        }
        self.open_path(copy_dir);
    }

    /// Collapses or expands all key groups.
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

    /// Collapses or expands one group: the selected group,
    /// or the group to which the selected key belongs.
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

        // If the group was collapsed and the cursor was inside it — move selection to the group itself.
        if will_collapse && let Some(group_idx) = self.tree.rows.iter().position(|r| r.path == path)
        {
            self.key_row = group_idx;
        }
    }
    /// Current sort modes of the selected panel.
    pub fn sort_labels(&self) -> Vec<String> {
        let sort = match self.focus {
            Panel::Languages => &self.lang_sort,
            _ => &self.key_sort,
        };
        let mut labels = Vec::new();
        if sort.enabled {
            for criterion in &sort.criteria {
                let type_label = match criterion.sort_type {
                    crate::tree::SortType::ByName => t!("sort.type.by_name"),
                    crate::tree::SortType::ByLength => t!("sort.type.by_length"),
                };
                let inv = if criterion.inverse {
                    t!("sort.inverse").to_string()
                } else {
                    String::new()
                };
                let label = if inv.is_empty() {
                    type_label.to_string()
                } else {
                    format!("{} ({})", type_label, inv)
                };
                labels.push(label);
            }
        }
        if sort.missing_first {
            labels.push(t!("sort.missing_first").to_string());
        }
        labels
    }

    /// Opens the sort settings panel.
    fn start_sort_panel(&mut self) {
        self.mode = Mode::SortPanel {
            tab: 0,
            selected: 0,
        };
    }

    /// Handles key presses in the sort panel.
    fn handle_sort_panel(&mut self, key: KeyEvent) {
        let (tab, selected) = match self.mode {
            Mode::SortPanel { tab, selected } => (tab, selected),
            _ => return,
        };

        match key.code {
            KeyCode::Esc | KeyCode::Char('1') => {
                self.mode = Mode::Normal;
            }
            KeyCode::Up => {
                let new_selected = selected.saturating_sub(1);
                self.mode = Mode::SortPanel {
                    tab,
                    selected: new_selected,
                };
            }
            KeyCode::Down => {
                let max = match tab {
                    0 => 3,
                    _ => 1,
                };
                let new_selected = (selected + 1).min(max);
                self.mode = Mode::SortPanel {
                    tab,
                    selected: new_selected,
                };
            }
            KeyCode::Tab => {
                let new_tab = if tab == 0 { 1 } else { 0 };
                self.mode = Mode::SortPanel {
                    tab: new_tab,
                    selected: 0,
                };
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                let active_sort = match self.focus {
                    Panel::Languages => &mut self.lang_sort,
                    _ => &mut self.key_sort,
                };
                match tab {
                    0 => match selected {
                        0 => active_sort.enabled = !active_sort.enabled,
                        1 => {
                            let has_alpha = active_sort
                                .criteria
                                .iter()
                                .any(|c| c.sort_type == SortType::ByName);
                            if has_alpha {
                                active_sort
                                    .criteria
                                    .retain(|c| c.sort_type != SortType::ByName);
                            } else {
                                active_sort.criteria.push(SortCriterion {
                                    sort_type: SortType::ByName,
                                    inverse: false,
                                });
                            }
                        }
                        2 => {
                            let has_length = active_sort
                                .criteria
                                .iter()
                                .any(|c| c.sort_type == SortType::ByLength);
                            if has_length {
                                active_sort
                                    .criteria
                                    .retain(|c| c.sort_type != SortType::ByLength);
                            } else {
                                active_sort.criteria.push(SortCriterion {
                                    sort_type: SortType::ByLength,
                                    inverse: false,
                                });
                            }
                        }
                        3 => active_sort.missing_first = !active_sort.missing_first,
                        _ => {}
                    },
                    1 => match selected {
                        0 => {
                            if let Some(c) = active_sort
                                .criteria
                                .iter_mut()
                                .find(|c| c.sort_type == SortType::ByName)
                            {
                                c.inverse = !c.inverse;
                            }
                        }
                        1 => {
                            if let Some(c) = active_sort
                                .criteria
                                .iter_mut()
                                .find(|c| c.sort_type == SortType::ByLength)
                            {
                                c.inverse = !c.inverse;
                            }
                        }
                        _ => {}
                    },
                    _ => {}
                }
                if self.focus != Panel::Languages {
                    self.rebuild_tree();
                }
                let labels = self.sort_labels();
                self.message = Some(t!("msg.sorted", sort = labels.join(", ")).to_string());
            }
            _ => {}
        }
    }

    fn move_selection(&mut self, delta: i32) {
        // In the translations panel selection matches the middle panel.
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

    /// `e` — add key or language depending on the selected panel.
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

    /// `r` — delete key, language, or group depending on the selected panel.
    fn start_delete(&mut self) {
        match self.focus {
            Panel::Languages => {
                if let Some(lang) = self.selected_lang().cloned() {
                    self.mode = Mode::Confirm(ConfirmKind::DeleteLang(lang));
                }
            }
            _ => {
                if let Some(row) = self.selected_key() {
                    if row.leaf {
                        self.mode = Mode::Confirm(ConfirmKind::DeleteKey(row.path.clone()));
                    } else {
                        self.mode = Mode::Confirm(ConfirmKind::DeleteGroup(row.path.clone()));
                    }
                }
            }
        }
    }

    /// `R` — rename key or language.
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

    /// Format selection dialog before saving.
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

    /// Handles the format selection dialog.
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
                // Format chosen — system dialog next: where to save.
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

        // Recalculate the filtered list and clamp the index.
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

        // Sync the selected format with the current index in the filtered list.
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

    /// Opens the localization catalog or file.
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

    /// Saves translations to the selected path and format.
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
            // In the key tree, a group collapses, a key is renamed.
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
                self.start_rename();
            }
            // In the translations table, a group collapses, a key is edited.
            Panel::Translations => {
                let rows = self.tr_rows();
                if let Some(row) = rows.get(self.tr_selected())
                    && row.is_group
                {
                    let path = row.path.clone();
                    if self.collapsed.contains(&path) {
                        self.collapsed.remove(&path);
                    } else {
                        self.collapsed.insert(path.clone());
                    }
                    self.rebuild_tree();
                    return;
                }
                if let Some((key, lang)) = self.edit_target() {
                    self.start_translation_edit(key, lang);
                }
            }
            // In the language list, we edit the language name.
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

    /// Search: Ctrl+F — in the selected panel, Ctrl+Shift+F — everywhere.
    fn start_search(&mut self, scope: SearchScope) {
        // Remember collapsed groups and expand all — so the whole hierarchy is visible during search.
        self.search_saved_collapsed = Some(self.collapsed.clone());
        self.collapsed.clear();
        let mut queries = HashMap::new();
        let mut cursors = HashMap::new();
        queries.insert(self.focus, String::new());
        cursors.insert(self.focus, 0);
        self.search = Some(Search {
            scope,
            panel: self.focus,
            queries,
            cursors,
            fixed: false,
        });
        self.mode = Mode::Search;
        // Rebuild the tree with expanded groups.
        self.rebuild_tree();
    }

    fn handle_search(&mut self, key: KeyEvent) {
        // Get the panel list before borrowing self.search to avoid
        // borrow conflict.
        let panels = self.panels().to_vec();
        let Some(search) = &mut self.search else {
            self.mode = Mode::Normal;
            return;
        };
        let panel = search.panel;

        // Allow key actions even during search: when search is fixed, character
        // keys are not used for input, so they can trigger actions. Non-character
        // keys (F2, Ctrl+G, etc.) always work.
        let is_char = matches!(key.code, KeyCode::Char(_));
        if search.fixed || !is_char {
            if bindings::matches(Action::Search, &key) {
                // Unfix search to allow re-editing the existing query.
                search.fixed = false;
                return;
            }
            if bindings::matches(Action::Delete, &key) {
                self.start_delete();
                if !matches!(self.mode, Mode::Search) {
                    self.return_to_search = true;
                }
                return;
            }
            if bindings::matches(Action::Rename, &key) {
                self.start_rename();
                if !matches!(self.mode, Mode::Search) {
                    self.return_to_search = true;
                }
                return;
            }
            if bindings::matches(Action::Add, &key) {
                self.start_add();
                if !matches!(self.mode, Mode::Search) {
                    self.return_to_search = true;
                }
                return;
            }
            if bindings::matches(Action::ToggleGroup, &key) {
                self.toggle_single_group();
                return;
            }
            if bindings::matches(Action::ToggleAllGroups, &key) {
                self.toggle_all_groups();
                return;
            }
            if bindings::matches(Action::Save, &key) {
                self.start_format_picker();
                if !matches!(self.mode, Mode::Search) {
                    self.return_to_search = true;
                }
                return;
            }
            if bindings::matches(Action::Open, &key) {
                self.mode = Mode::OpenChoice;
                self.return_to_search = true;
                return;
            }
            if bindings::matches(Action::SwitchLanguage, &key) {
                self.start_select_lang();
                self.return_to_search = true;
                return;
            }
            if bindings::matches(Action::NewEditor, &key) {
                self.start_new_editor();
                self.return_to_search = true;
                return;
            }
            if bindings::matches(Action::Quit, &key) {
                if self.dirty {
                    self.mode = Mode::Confirm(ConfirmKind::Quit);
                    self.message = None;
                } else {
                    self.quit = true;
                }
                self.return_to_search = true;
                return;
            }
            if bindings::matches(Action::ToggleOrder, &key) {
                self.toggle_order();
                return;
            }
            if bindings::matches(Action::Duplicate, &key) {
                self.duplicate_builtin();
                self.return_to_search = true;
                return;
            }
            if bindings::matches(Action::SortPanel, &key) {
                self.start_sort_panel();
                self.return_to_search = true;
                return;
            }
        }

        match key.code {
            KeyCode::Esc => {
                // Esc не убирает зафиксированный поиск.
                // Чтобы убрать поиск: нажмите 'f' (снять фиксацию), потом Esc.
                if search.fixed {
                    return;
                }
                // Esc — remove filter and restore collapsed groups to their original state.
                if let Some(saved) = self.search_saved_collapsed.take() {
                    self.collapsed = saved;
                }
                self.rebuild_tree();
                self.search = None;
                self.mode = Mode::Normal;
            }
            KeyCode::Enter => {
                if search.fixed {
                    // Search fixed — open the selected element for editing,
                    // then return to search mode.
                    self.start_edit();
                    if !matches!(self.mode, Mode::Search) {
                        self.return_to_search = true;
                    }
                } else {
                    // Fix the search: the query is frozen, navigation only.
                    search.fixed = true;
                }
            }
            KeyCode::Up => {
                self.move_selection(-1);
            }
            KeyCode::Down => {
                self.move_selection(1);
            }
            KeyCode::PageUp => {
                self.move_selection(-(self.tree.rows.len() as i32));
            }
            KeyCode::PageDown => {
                self.move_selection(self.tree.rows.len() as i32);
            }
            // Switch between search panels and focus.
            KeyCode::Tab => {
                let idx = panels.iter().position(|p| *p == search.panel).unwrap_or(0);
                let next = (idx + 1).rem_euclid(panels.len());
                self.focus = panels[next];
                search.panel = panels[next];
                search.queries.entry(search.panel).or_default();
                search.cursors.entry(search.panel).or_insert(0);
            }
            KeyCode::BackTab => {
                let idx = panels.iter().position(|p| *p == search.panel).unwrap_or(0);
                let prev = (idx + panels.len() - 1).rem_euclid(panels.len());
                self.focus = panels[prev];
                search.panel = panels[prev];
                search.queries.entry(search.panel).or_default();
                search.cursors.entry(search.panel).or_insert(0);
            }
            KeyCode::Backspace => {
                let cursor = search.cursors.get_mut(&panel).unwrap();
                if *cursor > 0 {
                    *cursor -= 1;
                    let query = search.queries.get_mut(&panel).unwrap();
                    let mut chars: Vec<char> = query.chars().collect();
                    chars.remove(*cursor);
                    *query = chars.into_iter().collect();
                }
            }
            KeyCode::Delete => {
                let query = search.queries.get_mut(&panel).unwrap();
                let cursor = search.cursors.get(&panel).unwrap();
                let mut chars: Vec<char> = query.chars().collect();
                if *cursor < chars.len() {
                    chars.remove(*cursor);
                    *query = chars.into_iter().collect();
                }
            }
            KeyCode::Left => {
                if search.fixed {
                    // With fixed search, left/right arrows switch panels.
                    let idx = panels.iter().position(|p| *p == search.panel).unwrap_or(0);
                    let prev = (idx + panels.len() - 1).rem_euclid(panels.len());
                    self.focus = panels[prev];
                    search.panel = panels[prev];
                    search.queries.entry(search.panel).or_default();
                    search.cursors.entry(search.panel).or_insert(0);
                } else {
                    let cursor = search.cursors.get_mut(&panel).unwrap();
                    *cursor = cursor.saturating_sub(1);
                }
            }
            KeyCode::Right => {
                if search.fixed {
                    let idx = panels.iter().position(|p| *p == search.panel).unwrap_or(0);
                    let next = (idx + 1).rem_euclid(panels.len());
                    self.focus = panels[next];
                    search.panel = panels[next];
                    search.queries.entry(search.panel).or_default();
                    search.cursors.entry(search.panel).or_insert(0);
                } else {
                    let query = search.queries.get(&panel).unwrap();
                    let len = query.chars().count();
                    let cursor = search.cursors.get_mut(&panel).unwrap();
                    *cursor = (*cursor + 1).min(len);
                }
            }
            KeyCode::Char('<') | KeyCode::Char('>') => {
                // Switch search panel between keys and translations.
                search.panel = match search.panel {
                    Panel::Keys => Panel::Translations,
                    Panel::Translations => Panel::Keys,
                    _ => search.panel,
                };
                search.queries.entry(search.panel).or_default();
                search.cursors.entry(search.panel).or_insert(0);
            }
            KeyCode::Home => {
                let cursor = search.cursors.get_mut(&panel).unwrap();
                *cursor = 0;
            }
            KeyCode::End => {
                let query = search.queries.get(&panel).unwrap();
                let cursor = search.cursors.get_mut(&panel).unwrap();
                *cursor = query.chars().count();
            }
            KeyCode::Char(ch) if !search.fixed => {
                let query = search.queries.get_mut(&panel).unwrap();
                let cursor = search.cursors.get_mut(&panel).unwrap();
                let mut chars: Vec<char> = query.chars().collect();
                chars.insert(*cursor, ch);
                *query = chars.into_iter().collect();
                *cursor += 1;
            }
            _ => {}
        }
        // Filter is applied immediately, the list is redrawn on the fly.
        self.rebuild_tree();
        self.clamp_selections();
    }

    /// Handles text input with selection and word navigation.
    fn handle_input(&mut self, key: KeyEvent) {
        let has_shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let has_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // Ctrl+A — select all text.
        if has_ctrl && key.code == KeyCode::Char('a') {
            self.selection_start = Some(0);
            self.cursor = self.input.len();
            return;
        }

        match key.code {
            KeyCode::Esc => {
                self.selection_start = None;
                if self.return_to_search {
                    self.return_to_search = false;
                    self.mode = Mode::Search;
                } else {
                    self.mode = Mode::Normal;
                }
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

    /// Previous word start from cursor.
    fn prev_word_boundary(&self) -> usize {
        let chars: Vec<char> = self.input.to_vec();
        let mut pos = self.cursor;
        while pos > 0 && chars[pos - 1].is_whitespace() {
            pos -= 1;
        }
        while pos > 0 && !chars[pos - 1].is_whitespace() {
            pos -= 1;
        }
        pos
    }

    /// Next word end from cursor.
    fn next_word_boundary(&self) -> usize {
        let chars: Vec<char> = self.input.to_vec();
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
        let should_return_to_search = self.return_to_search;
        self.return_to_search = false;
        let kind = match std::mem::replace(&mut self.mode, Mode::Normal) {
            Mode::Input(kind) => kind,
            _ => return,
        };
        if should_return_to_search {
            self.mode = Mode::Search;
        }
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
        let should_return_to_search = self.return_to_search;
        self.return_to_search = false;
        let kind = match self.mode {
            Mode::Confirm(ref kind) => kind.clone(),
            _ => {
                if should_return_to_search {
                    self.mode = Mode::Search;
                }
                return;
            }
        };
        let yes = bindings::matches(Action::Yes, &key) || bindings::matches(Action::Apply, &key);
        let no = bindings::matches(Action::No, &key);
        let cancel = bindings::matches(Action::Cancel, &key);

        if let ConfirmKind::Quit = kind {
            if yes {
                // Save and quit: without a file, open the save dialog.
                self.mode = if should_return_to_search {
                    Mode::Search
                } else {
                    Mode::Normal
                };
                if self.store.path().is_none() {
                    self.start_format_picker();
                    return;
                }
                self.autosave();
                if !self.dirty {
                    self.quit = true;
                }
            } else if no {
                self.mode = if should_return_to_search {
                    Mode::Search
                } else {
                    Mode::Normal
                };
                self.quit = true;
            } else if cancel {
                self.mode = if should_return_to_search {
                    Mode::Search
                } else {
                    Mode::Normal
                };
            }
            return;
        }

        if let ConfirmKind::NewEditor = kind {
            if yes {
                // Save current changes and open a new empty editor.
                if self.store.path().is_none() {
                    self.pending_reset = true;
                    if should_return_to_search {
                        self.mode = Mode::Search;
                    }
                    self.start_format_picker();
                    return;
                }
                self.autosave();
                self.reset_to_empty();
                if should_return_to_search {
                    self.mode = Mode::Search;
                }
                return;
            } else if no {
                // Do not save changes, open a new editor.
                self.reset_to_empty();
                if should_return_to_search {
                    self.mode = Mode::Search;
                }
                return;
            } else if cancel {
                // Cancel: return to work without changes.
                self.mode = if should_return_to_search {
                    Mode::Search
                } else {
                    Mode::Normal
                };
                return;
            }
        }

        if !yes && !no && !cancel {
            if should_return_to_search {
                self.mode = Mode::Search;
            }
            return;
        }
        self.mode = if should_return_to_search {
            Mode::Search
        } else {
            Mode::Normal
        };
        if !yes {
            if should_return_to_search {
                self.mode = Mode::Search;
            }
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
            ConfirmKind::DeleteGroup(path) => {
                self.store.remove_group(&path);
                self.rebuild_tree();
                self.autosave();
                self.message = Some(t!("msg.group_deleted", path = path).to_string());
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
    use crate::platform::KeyEventState;
    use crate::platform::KeyModifiers;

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

    /// Editor without a file and without languages — like on startup without arguments.
    fn empty_app() -> App {
        App::new(None, &[], Vec::new(), "en".to_string())
    }

    /// Editor with a file: ru and en languages.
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

        // On the languages panel `e` adds a language.
        app.focus = Panel::Languages;
        app.handle_key(key(KeyCode::Char('e')));
        type_text(&mut app, "en");
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.store.langs, vec!["en".to_string()]);

        // On the keys panel `e` adds a key.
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

        // On the languages panel `r` deletes a language.
        app.focus = Panel::Languages;
        app.handle_key(key(KeyCode::Char('r')));
        assert!(matches!(
            app.mode,
            Mode::Confirm(ConfirmKind::DeleteLang(_))
        ));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.store.langs.is_empty());

        // On the keys panel `r` deletes a key.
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

        // Enter on a key in the keys panel now opens renaming.
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.mode, Mode::Input(InputKind::RenameKey(_))));
        app.handle_key(key(KeyCode::Esc));

        // Enter in the translations panel opens translation editing.
        app.focus = Panel::Translations;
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

        // First, the format is selected from the list.
        assert!(matches!(app.mode, Mode::Format { .. }));
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.format_idx, 2);

        // After format selection, the system save dialog is requested.
        app.handle_key(key(KeyCode::Enter));
        assert!(matches!(app.mode, Mode::Normal));
        assert!(matches!(app.native, Some(NativeAction::Save(_))));
    }

    #[test]
    fn open_requests_native_dialog() {
        let mut app = empty_app();
        app.handle_key(key(KeyCode::Char('o')));
        assert!(matches!(app.mode, Mode::OpenChoice));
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

        // Find the "settings.menu" group row and select it.
        let group_idx = app
            .tree
            .rows
            .iter()
            .position(|row| row.path == "settings.menu")
            .expect("group settings.menu must be in the tree");
        app.key_row = group_idx;

        // Press `g` — the group should collapse.
        app.handle_key(key(KeyCode::Char('g')));
        assert!(app.collapsed.contains("settings.menu"));

        // Press `g` again — the group should expand.
        app.handle_key(key(KeyCode::Char('g')));
        assert!(!app.collapsed.contains("settings.menu"));
    }

    #[test]
    fn alt_tab_switches_panel_order() {
        let mut app = empty_app();
        assert_eq!(app.order, PanelOrder::LanguagesFirst);
        app.handle_key(KeyEvent {
            code: KeyCode::Tab,
            modifiers: KeyModifiers::ALT,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        });
        assert_eq!(app.order, PanelOrder::KeysFirst);
        app.handle_key(KeyEvent {
            code: KeyCode::Tab,
            modifiers: KeyModifiers::ALT,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        });
        assert_eq!(app.order, PanelOrder::LanguagesFirst);
    }

    #[test]
    fn tab_switches_focus_between_panels() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_key("hello");
        app.rebuild_tree();
        assert_eq!(app.focus, Panel::Languages);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.focus, Panel::Keys);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.focus, Panel::Translations);
        app.handle_key(key(KeyCode::BackTab));
        assert_eq!(app.focus, Panel::Keys);
    }

    #[test]
    fn switching_to_mode_without_languages_moves_focus_to_keys() {
        let mut app = empty_app();
        app.focus = Panel::Languages;
        app.handle_key(key(KeyCode::Tab));
        // In the second mode there is no languages panel — focus on keys.
        assert_eq!(app.focus, Panel::Keys);
    }

    #[test]
    fn collapsed_group_still_shows_translated_count() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_key("settings.menu.title");
        app.store.add_key("settings.menu.appearance.theme");
        // Only one key of the group has a translation.
        app.store
            .set_translation("settings.menu.title", "en", "Title");
        app.store
            .set_translation("settings.menu.appearance.theme", "en", "");
        app.rebuild_tree();

        // Collapse the group — descendants hidden but counter remains correct.
        app.focus = Panel::Keys;
        app.handle_key(key(KeyCode::Enter));
        assert!(app.collapsed.contains("settings"));

        let rows = app.tr_rows();
        let group = rows
            .iter()
            .find(|row| row.is_group && row.left == "settings")
            .expect("group settings");
        assert_eq!(group.right, "1/2");
    }

    #[test]
    fn translation_states_are_counted_per_language() {
        let mut app = empty_app();
        app.store.add_lang("en");
        app.store.add_lang("ru");
        app.store.add_key("a");
        app.store.add_key("b");
        // On English one of two keys is translated, on Russian — none.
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

        app.key_sort.enabled = false;
        app.rebuild_tree();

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
        app.handle_key(key(KeyCode::Char('l'))); // Select a language from the list
        app.handle_key(key(KeyCode::Down)); // Select "ru"
        app.handle_key(key(KeyCode::Enter)); // Press Enter to switch language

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
        // Look at the Russian translation, source — English.
        app.lang_idx = 1;

        let rows = app.tr_rows();
        assert!(rows.iter().any(|row| row.placeholders_differ));
    }
}
