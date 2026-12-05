use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use ratatui::widgets::ListState;
use rust_i18n::{set_locale, t};
use strum::IntoEnumIterator;

use crate::bindings::{self, Action};
use crate::components::TextAreaState;
use crate::i18n;
use crate::input::{KeyCode, KeyEvent, KeyModifiers};
use crate::store::{Format, Store, StoreError};
use crate::tree::{KeyTree, SortConfig, SortField};

/// Editor panels.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, strum::EnumIter)]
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

impl PanelOrder {
    /// Panels in screen order.
    ///
    /// In «languages → keys» the keys and their translations of the selected
    /// language share one table, so there are only two panels.
    fn panels(self) -> &'static [Panel] {
        match self {
            PanelOrder::LanguagesFirst => &[Panel::Languages, Panel::Keys],
            PanelOrder::KeysFirst => &[Panel::Keys, Panel::Languages, Panel::Translations],
        }
    }
}

/// Search state.
#[derive(Clone)]
pub struct Search {
    /// Current active search panel (cursor and input are here).
    pub panel: Panel,
    /// Search query of every panel.
    inputs: HashMap<Panel, TextAreaState>,
    /// Search is fixed: characters are not typed, only navigation.
    pub fixed: bool,
}

impl Search {
    /// Search starting on the given panel.
    pub fn new(panel: Panel) -> Self {
        let inputs = Panel::iter().map(|p| (p, TextAreaState::empty())).collect();
        Self {
            panel,
            inputs,
            fixed: false,
        }
    }

    /// Query of a panel.
    pub fn query(&self, panel: Panel) -> &str {
        self.inputs
            .get(&panel)
            .and_then(|input| input.lines.first())
            .map_or("", String::as_str)
    }

    /// Input field of a panel: text and cursor.
    pub fn input(&self, panel: Panel) -> Option<&TextAreaState> {
        self.inputs.get(&panel)
    }

    /// Editable query of a panel.
    pub fn query_mut(&mut self, panel: Panel) -> &mut TextAreaState {
        self.inputs
            .entry(panel)
            .or_insert_with(TextAreaState::empty)
    }
}

#[derive(Clone)]
pub enum InputKind {
    NewKey,
    RenameKey(String),
    NewLang,
    RenameLang(String),
    EditTranslation { key: String, lang: String },
}

/// Item whose comment is edited.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CommentTarget {
    /// Comment at the beginning of a language file or section.
    Language(String),
    /// Comment above a key in a language file.
    Key { key: String, lang: String },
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

/// Action performed after the catalog was saved.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AfterSave {
    /// Exit the editor.
    Quit,
    /// Start a new empty editor.
    Reset,
    /// Open another localization after saving.
    Open,
}

/// The desktop owns its files; the browser only downloads on an explicit save.
const HAS_FILE_SYSTEM: bool = !cfg!(target_arch = "wasm32");

/// Rendering backends of the page, the preferred one first.
///
/// The desktop is drawn by the terminal itself: there is nothing to choose there.
const WEB_BACKENDS: &[&str] = &["webgl2", "canvas", "dom"];

/// Backends the user can switch between; empty outside the browser.
fn available_backends() -> Vec<String> {
    if cfg!(target_arch = "wasm32") {
        WEB_BACKENDS.iter().map(|id| (*id).to_string()).collect()
    } else {
        Vec::new()
    }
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
    /// Open another localization: save / don't save / cancel.
    Open,
}

pub enum Mode {
    Normal,
    Input(InputKind),
    Confirm(ConfirmKind),
    /// Search: entering a query.
    Search,
    /// Choosing file format before saving.
    Format(Picker),
    /// Choosing interface language from a list.
    SelectLang(Picker),
    /// Choosing the rendering backend that draws the page.
    SelectBackend(Picker),
    /// Choosing open source: file, folder or the built-in interface strings.
    OpenChoice(ListState),
    /// Sort settings panel; `field` is the row under the cursor.
    SortPanel {
        field: SortField,
    },
    /// Comment editing window.
    Comment(CommentTarget),
}

/// Open source choices: a new empty editor, a file, a folder or the built-in
/// interface strings.
const OPEN_CHOICES: usize = 4;

/// What a picker should do after a key press.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PickerOutcome {
    /// The highlighted item is chosen.
    Apply,
    /// The dialog is dismissed.
    Cancel,
}

/// Search field plus a scrollable list of choices.
///
/// The list itself is derived from the query, so the dialog only keeps
/// the query text and the highlighted index. The list is clamped when it is
/// rendered, so the index may point past the last item while the query changes.
pub struct Picker {
    pub query: TextAreaState,
    pub state: ListState,
}

impl Picker {
    /// Picker with the initially highlighted item.
    pub fn new(selected: usize) -> Self {
        Self {
            query: TextAreaState::empty(),
            state: ListState::default().with_selected(Some(selected)),
        }
    }

    /// Highlighted item among `len` items.
    pub fn selected(&self, len: usize) -> usize {
        self.state
            .selected()
            .unwrap_or(0)
            .min(len.saturating_sub(1))
    }

    /// Handles a key press. `None` means the key was consumed without closing.
    ///
    /// `len` is the number of visible items: ratatui's `select_next`/`select_previous`
    /// cannot clamp without it, so the selection is clamped here — otherwise it
    /// could move past the last item and the next `previous` press would stay put.
    pub fn handle_key(&mut self, key: &KeyEvent, len: usize) -> Option<PickerOutcome> {
        if bindings::matches(Action::Cancel, key) {
            return Some(PickerOutcome::Cancel);
        }
        if bindings::matches(Action::Apply, key) {
            return Some(PickerOutcome::Apply);
        }
        match bindings::nav_delta(key) {
            Some(delta) if delta < 0 => self.state.select_previous(),
            Some(_) => self.state.select_next(),
            None => handle_query_input(&mut self.query, key),
        }
        self.state.select(Some(self.selected(len)));
        None
    }
}

/// Language list row.
pub struct LangRow {
    pub code: String,
    pub translated: usize,
    pub total: usize,
}

/// Translations table row.
pub struct TrRow {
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

/// Scroll positions of the scrolling panels, kept between frames.
///
/// Rendering only borrows the app immutably, so the offsets are updated through
/// `Cell`. An offset is the first visible line, so a multi-line comment scrolls a
/// line at a time instead of jumping in as a block; a panel keeps its position and
/// moves only when the cursor's key line reaches the top or bottom edge.
#[derive(Default)]
pub struct ScrollOffsets {
    languages: Cell<usize>,
    keys: Cell<usize>,
}

impl ScrollOffsets {
    /// First visible line of the language list (and the translations paired with it).
    pub fn languages(&self) -> &Cell<usize> {
        &self.languages
    }

    /// First visible line of the key tree (and the merged keys/translations table).
    pub fn keys(&self) -> &Cell<usize> {
        &self.keys
    }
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
    pub input: TextAreaState,
    pub mode: Mode,
    /// Whether comments are shown in the panels.
    pub show_comments: bool,
    /// Multi-line editor of the comment dialog.
    pub comment_input: TextAreaState,
    /// Whether there are unsaved changes (file not yet chosen).
    pub dirty: bool,
    pub message: Option<String>,
    pub quit: bool,
    /// Current interface language and list of available interface languages.
    pub ui_lang: String,
    pub ui_locales: Vec<String>,
    /// Rendering backends the user can switch between; empty outside the browser.
    pub backends: Vec<String>,
    /// The backend that draws the page right now.
    pub backend: String,
    /// Backend chosen in the menu; the page switches to it on its next frame.
    pub backend_request: Option<String>,
    /// Collapsed key groups.
    pub collapsed: HashSet<String>,
    /// State of collapsed groups before search started (restored on search exit).
    search_saved_collapsed: Option<HashSet<String>>,
    /// Key and language sorting.
    pub key_sort: SortConfig,
    pub lang_sort: SortConfig,
    /// Scroll positions of the panels.
    pub scroll: ScrollOffsets,
    /// Active search.
    pub search: Option<Search>,
    /// Request to show the system file dialog.
    pub native: Option<NativeAction>,
    /// Action to perform once the catalog is saved.
    pending_after_save: Option<AfterSave>,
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

impl TranslationState {
    /// State from the number of translated and total keys.
    fn from_counts(translated: usize, total: usize) -> Self {
        if total == 0 || translated == total {
            TranslationState::Complete
        } else if translated == 0 {
            TranslationState::Missing
        } else {
            TranslationState::Partial
        }
    }
}

impl App {
    /// Translation state of a language: how many keys are translated on it.
    pub fn lang_state(&self, lang: &str) -> TranslationState {
        TranslationState::from_counts(self.store.translated_count(lang), self.store.keys.len())
    }

    /// Key state across all languages: yellow if translation missing for 1+
    /// languages, red if missing for all languages, default color otherwise.
    pub fn key_state_all_langs(&self, path: &str) -> TranslationState {
        let total = self.store.langs.len();
        let translated = self
            .store
            .langs
            .iter()
            .filter(|lang| self.store.translation(path, lang).is_some())
            .count();
        TranslationState::from_counts(translated, total)
    }

    /// Group state across all languages: yellow if at least one key is yellow,
    /// red if all keys are red, default color otherwise.
    pub fn group_state_all_langs(&self, path: &str) -> TranslationState {
        let keys = self.leaf_keys(path);
        if keys.is_empty() {
            return TranslationState::Complete;
        }
        let mut has_partial = false;
        let mut all_missing = true;
        for key in &keys {
            match self.key_state_all_langs(key) {
                TranslationState::Partial => {
                    has_partial = true;
                    all_missing = false;
                }
                TranslationState::Missing => {}
                TranslationState::Complete => all_missing = false,
            }
        }
        if has_partial {
            TranslationState::Partial
        } else if all_missing {
            TranslationState::Missing
        } else {
            TranslationState::Complete
        }
    }

    /// Key state for a target language: red if no translation, default color otherwise.
    pub fn key_state_single_lang(&self, path: &str, lang: &str) -> TranslationState {
        TranslationState::from_counts(usize::from(self.store.translation(path, lang).is_some()), 1)
    }

    /// Group state for a target language:
    /// red if no keys have a translation;
    /// yellow if 1 or more keys are missing a translation;
    /// default color if all keys are translated.
    pub fn group_state_single_lang(&self, path: &str, lang: &str) -> TranslationState {
        let keys = self.leaf_keys(path);
        let translated = keys
            .iter()
            .filter(|key| self.store.translation(key, lang).is_some())
            .count();
        TranslationState::from_counts(translated, keys.len())
    }
}

/// Human-readable storage error message in the interface language.
fn error_message(err: &StoreError) -> String {
    match err {
        StoreError::Read { path, source }
        | StoreError::Write { path, source }
        | StoreError::Remove { path, source }
        | StoreError::CreateDir { path, source } => t!(
            "error.io",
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
            Some(path) => match Store::load(path.clone(), default_langs) {
                Ok(store) => (store, None),
                Err(e) => (Store::fresh(path, default_langs), Some(error_message(&e))),
            },
            None => (Store::untitled(default_langs), None),
        };
        let mut app = App {
            store,
            tree: KeyTree { rows: Vec::new() },
            focus: Panel::Languages,
            order: PanelOrder::LanguagesFirst,
            lang_idx: 0,
            key_row: 0,
            input: TextAreaState::empty(),
            mode: Mode::Normal,
            show_comments: true,
            comment_input: TextAreaState::empty(),
            dirty: false,
            message,
            quit: false,
            ui_lang,
            ui_locales,
            backends: available_backends(),
            backend: String::new(),
            backend_request: None,
            collapsed: HashSet::new(),
            search_saved_collapsed: None,
            key_sort: SortConfig::by_name(),
            lang_sort: SortConfig::by_name(),
            scroll: ScrollOffsets::default(),
            search: None,
            native: None,
            pending_after_save: None,
        };
        app.rebuild_tree();
        app
    }

    /// Selected catalog language in the visible list.
    pub fn selected_lang(&self) -> Option<String> {
        self.lang_rows()
            .get(self.lang_idx)
            .map(|row| row.code.clone())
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
        let lang = self.selected_lang();
        let source = self.source_lang();
        self.tree
            .rows
            .iter()
            .map(|row| match &lang {
                Some(lang) if row.leaf => self.translation_row(row.path.clone(), lang, source),
                Some(lang) => self.group_row(row.path.clone(), lang),
                None => TrRow {
                    path: row.path.clone(),
                    right: String::new(),
                    missing: true,
                    is_group: !row.leaf,
                    placeholders_differ: false,
                    state: TranslationState::Complete,
                },
            })
            .collect()
    }

    /// Translations of the selected key on all languages.
    fn tr_rows_by_lang(&self) -> Vec<TrRow> {
        let selected = self.selected_key().map(|row| (row.path.clone(), row.leaf));
        let source = self.source_lang();
        self.lang_rows()
            .iter()
            .map(|row| match &selected {
                Some((path, false)) => self.group_row(path.clone(), &row.code),
                Some((path, true)) => self.translation_row(path.clone(), &row.code, source),
                None => TrRow {
                    path: String::new(),
                    right: String::new(),
                    missing: true,
                    is_group: false,
                    placeholders_differ: false,
                    state: TranslationState::Complete,
                },
            })
            .collect()
    }

    /// Row of a key group: how many of its keys are translated on a language.
    ///
    /// Counts all catalog keys, not just visible ones: a collapsed group's descendants
    /// are hidden, but the number of translated keys is still needed.
    fn group_row(&self, path: String, lang: &str) -> TrRow {
        let (translated, total) = self.group_counts(&path, lang);
        TrRow {
            path,
            right: format!("{translated}/{total}"),
            missing: false,
            is_group: true,
            placeholders_differ: false,
            state: TranslationState::from_counts(translated, total),
        }
    }

    /// Row of a key translation.
    fn translation_row(&self, path: String, lang: &str, source: Option<&String>) -> TrRow {
        let text = self.store.translation(&path, lang);
        let placeholders_differ = match (text, source) {
            (Some(text), Some(source)) if source.as_str() != lang => {
                let expected = self.store.translation(&path, source).unwrap_or_default();
                placeholders(text) != placeholders(expected)
            }
            _ => false,
        };
        TrRow {
            path,
            right: text.unwrap_or_default().to_string(),
            missing: text.is_none(),
            is_group: false,
            placeholders_differ,
            state: TranslationState::Complete,
        }
    }

    /// How many group keys are translated on a language.
    fn group_counts(&self, path: &str, lang: &str) -> (usize, usize) {
        let keys = self.leaf_keys(path);
        let translated = keys
            .iter()
            .filter(|key| self.store.translation(key, lang).is_some())
            .count();
        (translated, keys.len())
    }

    /// Catalog keys at and below the path that are not group prefixes.
    fn leaf_keys(&self, path: &str) -> Vec<&String> {
        let prefix = format!("{path}.");
        self.store
            .keys
            .iter()
            .filter(|key| {
                let under = key.as_str() == path || key.starts_with(&prefix);
                if !under {
                    return false;
                }
                let children = format!("{key}.");
                !self
                    .store
                    .keys
                    .iter()
                    .any(|other| other.as_str() != key.as_str() && other.starts_with(&children))
            })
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
        let relevant: &[Panel] = match panel {
            Panel::Languages => &[Panel::Languages],
            Panel::Keys | Panel::Translations => &[Panel::Keys, Panel::Translations],
        };
        relevant.iter().all(|p| {
            let query = search.query(*p).to_lowercase();
            query.is_empty()
                || parts
                    .iter()
                    .any(|part| part.to_lowercase().contains(&query))
        })
    }

    /// Key and language edited by the selected translation row.
    pub fn edit_target(&self) -> Option<(String, String)> {
        let row = self.selected_key()?;
        if !row.leaf {
            return None;
        }
        let lang = self.selected_lang()?;
        Some((row.path.clone(), lang))
    }

    /// The keys panel shows only matches, but parent groups remain: the tree
    /// itself adds missing levels.
    pub fn rebuild_tree(&mut self) {
        self.refresh_sort_data();
        let keys = self.filtered_keys();
        self.tree = KeyTree::build(&keys, &self.key_sort, &self.collapsed);
        self.clamp_selections();
    }

    /// Recomputes what the sort rules look at: translated keys and languages.
    fn refresh_sort_data(&mut self) {
        let translated: HashSet<String> = self
            .store
            .keys
            .iter()
            .filter(|key| {
                self.store
                    .langs
                    .iter()
                    .any(|lang| self.store.translation(key, lang).is_some())
            })
            .cloned()
            .collect();
        let complete: HashSet<String> = self
            .store
            .langs
            .iter()
            .filter(|lang| {
                !self.store.keys.is_empty()
                    && self.store.translated_count(lang) == self.store.keys.len()
            })
            .cloned()
            .collect();
        self.key_sort.set_translated(translated);
        self.lang_sort.set_translated(complete);
    }

    /// Keys matching the combined search.
    ///
    /// The key query filters by key name, the translation query — by translation content.
    /// Both are applied together (AND logic).
    fn filtered_keys(&self) -> Vec<String> {
        let Some(search) = &self.search else {
            return self.store.keys.clone();
        };
        let key_query = search.query(Panel::Keys).to_lowercase();
        let translation_query = search.query(Panel::Translations).to_lowercase();
        self.store
            .keys
            .iter()
            .filter(|key| {
                let by_key = key_query.is_empty() || key.to_lowercase().contains(&key_query);
                let by_translation = translation_query.is_empty()
                    || self.store.langs.iter().any(|lang| {
                        self.store
                            .translation(key, lang)
                            .is_some_and(|text| text.to_lowercase().contains(&translation_query))
                    });
                by_key && by_translation
            })
            .cloned()
            .collect()
    }

    /// A catalog created from scratch is written in order — as it looks in the editor.
    /// For an existing catalog, the file order is not changed: sorting only affects display.
    fn resort_new_catalog(&mut self) {
        if !self.store.is_new {
            return;
        }
        self.refresh_sort_data();
        let key_sort = &self.key_sort;
        let lang_sort = &self.lang_sort;
        self.store.keys.sort_by(|a, b| key_sort.compare(a, b));
        self.store.langs.sort_by(|a, b| lang_sort.compare(a, b));
    }

    /// Saves changes: immediately if a file is chosen, otherwise waits for the save dialog.
    fn autosave(&mut self) {
        if !HAS_FILE_SYSTEM || self.store.path().is_none() {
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

    /// Mode to return to after a dialog closes: search stays active behind dialogs.
    fn base_mode(&self) -> Mode {
        if self.search.is_some() {
            Mode::Search
        } else {
            Mode::Normal
        }
    }

    /// Panel whose entries the sort panel configures.
    pub fn sort_target(&self) -> Panel {
        match self.focus {
            Panel::Languages => Panel::Languages,
            _ => Panel::Keys,
        }
    }

    /// Sort rules of the panel configured by the sort panel.
    pub fn sort_config(&self) -> &SortConfig {
        match self.sort_target() {
            Panel::Languages => &self.lang_sort,
            _ => &self.key_sort,
        }
    }

    fn sort_config_mut(&mut self) -> &mut SortConfig {
        match self.sort_target() {
            Panel::Languages => &mut self.lang_sort,
            _ => &mut self.key_sort,
        }
    }

    /// Applies a changed sort configuration to the catalog and the tree.
    fn apply_sort(&mut self) {
        self.resort_new_catalog();
        self.rebuild_tree();
    }

    /// The key is pressed in the file dialog: the deferred action is dropped.
    pub fn cancel_save(&mut self) {
        self.pending_after_save = None;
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

/// Values matching the query (case-insensitive), the way the pickers filter.
pub(crate) fn filter_by_query<'a>(values: &'a [String], query: &str) -> Vec<&'a String> {
    let query = query.to_lowercase();
    values
        .iter()
        .filter(|value| value.to_lowercase().contains(&query))
        .collect()
}

/// Editing keys shared by every text field: search fields and dialog queries.
fn handle_query_input(query: &mut TextAreaState, key: &KeyEvent) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Backspace if ctrl => query.delete_word_backward(),
        KeyCode::Delete if ctrl => query.delete_word_forward(),
        KeyCode::Backspace => query.delete_char_backward(),
        KeyCode::Delete => query.delete_char_forward(),
        KeyCode::Left if ctrl => query.move_word_left(),
        KeyCode::Right if ctrl => query.move_word_right(),
        KeyCode::Left => query.move_left(),
        KeyCode::Right => query.move_right(),
        KeyCode::Home => query.move_line_start(),
        KeyCode::End => query.move_line_end(),
        KeyCode::Char(ch) if !ctrl => query.insert_char(ch),
        _ => {}
    }
    query.focused = true;
}

/// Applies the path chosen in a system dialog.
///
/// Cancelling an open dialog leaves the open-source menu untouched so the user
/// can pick another source; a cancelled save drops the deferred action.
pub(crate) fn apply_dialog_result(app: &mut App, action: NativeAction, path: Option<PathBuf>) {
    match (path, action) {
        (Some(path), NativeAction::OpenFile | NativeAction::OpenFolder) => app.open_path(path),
        (Some(path), NativeAction::Save(format)) => app.save_to(path, format),
        (None, NativeAction::Save(_)) => app.cancel_save(),
        (None, NativeAction::OpenFile | NativeAction::OpenFolder) => {}
    }
}

/// Handler of an application command.
type ActionHandler = fn(&mut App);

impl App {
    pub(crate) fn handle_key(&mut self, key: KeyEvent) {
        // After quitting nothing changes: the desktop loop is gone, the web page stays.
        if self.quit {
            return;
        }
        // Messages are a status flash: they live until the next key press.
        self.message = None;
        match self.mode {
            Mode::Normal => self.handle_normal(key),
            Mode::Input(_) => self.handle_input(key),
            Mode::Confirm(_) => self.handle_confirm(key),
            Mode::Search => self.handle_search(key),
            Mode::Format(_) => self.handle_format(key),
            Mode::SelectLang(_) => self.handle_select_lang(key),
            Mode::SelectBackend(_) => self.handle_select_backend(key),
            Mode::OpenChoice(_) => self.handle_open_choice(key),
            Mode::SortPanel { .. } => self.handle_sort_panel(key),
            Mode::Comment(_) => self.handle_comment(key),
        }
    }

    fn handle_normal(&mut self, key: KeyEvent) {
        if self.handle_global(&key) || self.handle_edit_actions(&key) {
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
        if bindings::matches(Action::Edit, &key) || bindings::matches(Action::Apply, &key) {
            self.start_edit();
        }
    }

    /// Application-wide commands available in the normal mode and during search.
    fn handle_global(&mut self, key: &KeyEvent) -> bool {
        const ACTIONS: &[(Action, ActionHandler)] = &[
            (Action::Save, App::start_format_picker),
            (Action::Search, App::start_search),
            (Action::SwitchLanguage, App::start_select_lang),
            (Action::SwitchBackend, App::start_select_backend),
            (Action::ToggleAllGroups, App::toggle_all_groups),
            (Action::ToggleOrder, App::toggle_order),
            (Action::SortPanel, App::start_sort_panel),
            (Action::ToggleComments, App::toggle_comments),
        ];
        if let Some((_, handler)) = ACTIONS
            .iter()
            .find(|(action, _)| bindings::matches(*action, key))
        {
            handler(self);
            return true;
        }
        if bindings::matches(Action::Open, key) {
            if self.dirty {
                self.mode = Mode::Confirm(ConfirmKind::Open);
            } else {
                self.start_open_choice();
            }
            return true;
        }
        if bindings::matches(Action::Quit, key) {
            self.request_quit();
            return true;
        }
        false
    }

    /// Commands that change the selected item.
    fn handle_edit_actions(&mut self, key: &KeyEvent) -> bool {
        const ACTIONS: &[(Action, ActionHandler)] = &[
            (Action::Add, App::start_add),
            (Action::Delete, App::start_delete),
            (Action::Rename, App::start_rename),
            (Action::ToggleGroup, App::toggle_single_group),
            (Action::Comment, App::start_comment),
        ];
        if let Some((_, handler)) = ACTIONS
            .iter()
            .find(|(action, _)| bindings::matches(*action, key))
        {
            handler(self);
            return true;
        }
        false
    }

    /// Exits, asking to save unsaved changes first.
    fn request_quit(&mut self) {
        if self.dirty {
            self.mode = Mode::Confirm(ConfirmKind::Quit);
        } else {
            self.quit = true;
        }
    }

    /// Panels on screen in the current order.
    pub fn panels(&self) -> &'static [Panel] {
        self.order.panels()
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
        // Keep the focus on a panel that exists in the new order; the merged
        // keys/translations panel has no separate translations panel to focus.
        if !self.panels().contains(&self.focus) {
            self.focus = Panel::Keys;
        }
    }

    /// Switches the interface language to the specified one.
    fn switch_ui_lang(&mut self, lang: &str) {
        self.ui_lang = lang.to_string();
        set_locale(lang);
    }

    /// Opens the interface language selection menu.
    fn start_select_lang(&mut self) {
        if self.ui_locales.is_empty() {
            return;
        }
        let locales = filter_by_query(&self.ui_locales, "");
        let selected = locales
            .iter()
            .position(|lang| lang.as_str() == self.ui_lang)
            .unwrap_or(0);
        self.mode = Mode::SelectLang(Picker::new(selected));
    }

    /// Text typed into the search field of the open menu.
    fn picker_query(&self) -> Option<String> {
        match &self.mode {
            Mode::SelectLang(picker) | Mode::SelectBackend(picker) => Some(picker.query.text()),
            _ => None,
        }
    }

    /// Feeds the key to the picker of the open menu: the outcome and the value
    /// under the cursor, if any.
    fn pick_value<'a>(
        &mut self,
        key: &KeyEvent,
        values: &'a [String],
    ) -> (Option<PickerOutcome>, Option<&'a String>) {
        let picker = match &mut self.mode {
            Mode::SelectLang(picker) | Mode::SelectBackend(picker) => picker,
            _ => return (None, None),
        };
        let outcome = picker.handle_key(key, values.len());
        (outcome, values.get(picker.selected(values.len())))
    }

    /// Handles key presses in the language selection menu.
    fn handle_select_lang(&mut self, key: KeyEvent) {
        let Some(query) = self.picker_query() else {
            return;
        };
        let locales = filter_by_query(&self.ui_locales, &query);
        let locales: Vec<String> = locales.into_iter().cloned().collect();
        match self.pick_value(&key, &locales) {
            (Some(PickerOutcome::Apply), Some(lang)) => {
                let lang = lang.clone();
                self.switch_ui_lang(&lang);
                // The picker stays open: Esc closes it.
            }
            (Some(PickerOutcome::Cancel), _) => self.mode = self.base_mode(),
            _ => {}
        }
    }

    /// Opens the rendering backend selection menu.
    fn start_select_backend(&mut self) {
        if self.backends.is_empty() {
            return;
        }
        let selected = self
            .backends
            .iter()
            .position(|id| *id == self.backend)
            .unwrap_or(0);
        self.mode = Mode::SelectBackend(Picker::new(selected));
    }

    /// Handles key presses in the rendering backend menu.
    fn handle_select_backend(&mut self, key: KeyEvent) {
        let Some(query) = self.picker_query() else {
            return;
        };
        let backends = filter_by_query(&self.backends, &query);
        let backends: Vec<String> = backends.into_iter().cloned().collect();
        match self.pick_value(&key, &backends) {
            (Some(PickerOutcome::Apply), Some(id)) => {
                // The page switches on its next frame; the running backend needs no request.
                if *id != self.backend {
                    self.backend_request = Some(id.clone());
                }
                // The picker stays open: Esc closes it.
            }
            (Some(PickerOutcome::Cancel), _) => self.mode = self.base_mode(),
            _ => {}
        }
    }

    /// Opens the open-source menu.
    fn start_open_choice(&mut self) {
        self.mode = Mode::OpenChoice(ListState::default().with_selected(Some(0)));
    }

    /// Handle open source choice: file, folder or the built-in interface strings.
    fn handle_open_choice(&mut self, key: KeyEvent) {
        let (outcome, index) = {
            let Mode::OpenChoice(state) = &mut self.mode else {
                return;
            };
            let outcome = if bindings::matches(Action::Cancel, &key) {
                Some(PickerOutcome::Cancel)
            } else if bindings::matches(Action::Apply, &key) {
                Some(PickerOutcome::Apply)
            } else {
                match bindings::nav_delta(&key) {
                    Some(delta) if delta < 0 => state.select_previous(),
                    Some(_) => state.select_next(),
                    None => {}
                }
                // ratatui cannot clamp the selection without the item count.
                let selected = state.selected().unwrap_or(0).min(OPEN_CHOICES - 1);
                state.select(Some(selected));
                None
            };
            (outcome, state.selected().unwrap_or(0).min(OPEN_CHOICES - 1))
        };
        match outcome {
            Some(PickerOutcome::Apply) => match index {
                0 => self.start_new_editor(),
                // The menu stays open while the system dialog runs, so cancelling
                // the dialog returns to it instead of closing everything.
                1 => self.native = Some(NativeAction::OpenFile),
                2 => self.native = Some(NativeAction::OpenFolder),
                _ => {
                    self.mode = self.base_mode();
                    self.open_builtin();
                }
            },
            Some(PickerOutcome::Cancel) => self.mode = self.base_mode(),
            None => {}
        }
    }

    /// Opens the interface strings compiled into the binary.
    ///
    /// The catalog has no path, so saving it asks for a new file instead of
    /// overwriting the strings the editor was built from.
    fn open_builtin(&mut self) {
        let mut store = Store::untitled(&i18n::available());
        for (key, values) in i18n::catalog() {
            for (lang, value) in values {
                store.set_translation(&key, &lang, &value);
            }
        }
        self.adopt_store(store);
    }

    /// Starts a new empty editor, asking about unsaved changes first.
    ///
    /// Reached from the first entry of the open-source menu.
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
        self.collapsed.clear();
        self.search = None;
        self.search_saved_collapsed = None;
        self.lang_idx = 0;
        self.key_row = 0;
        self.dirty = false;
        self.message = None;
        self.mode = Mode::Normal;
        self.rebuild_tree();
    }

    /// Collapses or expands all key groups.
    fn toggle_all_groups(&mut self) {
        let groups = crate::tree::groups(&self.store.keys);
        if groups.iter().all(|path| self.collapsed.contains(path)) {
            for path in groups {
                self.collapsed.remove(&path);
            }
        } else {
            self.collapsed.extend(groups);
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
        self.toggle_group(&path);

        // If the group was collapsed and the cursor was inside it — move selection to the group itself.
        if will_collapse && let Some(group_idx) = self.tree.rows.iter().position(|r| r.path == path)
        {
            self.key_row = group_idx;
        }
    }

    /// Toggles the collapsed state of a group and rebuilds the tree.
    fn toggle_group(&mut self, path: &str) {
        if !self.collapsed.remove(path) {
            self.collapsed.insert(path.to_string());
        }
        self.rebuild_tree();
    }

    /// Opens the sort settings panel on the first enabled rule.
    fn start_sort_panel(&mut self) {
        let field = self
            .sort_config()
            .rules()
            .first()
            .map_or(SortField::Name, |rule| rule.field);
        self.mode = Mode::SortPanel { field };
    }

    /// Handles key presses in the sort panel.
    ///
    /// Up/Down move the cursor, Enter cycles the selected rule (off → on →
    /// inverted), Left/Right move it in the order, Esc closes.
    /// Changes are applied immediately.
    fn handle_sort_panel(&mut self, key: KeyEvent) {
        if bindings::matches(Action::Cancel, &key) || bindings::matches(Action::SortPanel, &key) {
            self.mode = self.base_mode();
            return;
        }

        // Sorting may move the selected entry; remember it to restore afterwards.
        let target = self.sort_target();
        let selected_key = match target {
            Panel::Keys => self.selected_key().map(|row| row.path.clone()),
            _ => None,
        };
        let selected_lang = match target {
            Panel::Languages => self.selected_lang(),
            _ => None,
        };

        let field = match &self.mode {
            Mode::SortPanel { field } => *field,
            _ => return,
        };
        if let Some(delta) = bindings::nav_delta(&key) {
            let fields = self.sort_config().ordered_fields().to_vec();
            let idx = fields.iter().position(|f| *f == field).unwrap_or(0) as i32;
            let next = (idx + delta).rem_euclid(fields.len() as i32) as usize;
            if let Mode::SortPanel { field: selected } = &mut self.mode {
                *selected = fields[next];
            }
            return;
        }

        let changed = if bindings::matches(Action::Apply, &key) {
            self.sort_config_mut().cycle(field);
            true
        } else if bindings::matches(Action::OrderUp, &key) {
            self.sort_config_mut().move_up(field)
        } else if bindings::matches(Action::OrderDown, &key) {
            self.sort_config_mut().move_down(field)
        } else {
            false
        };

        if changed {
            self.apply_sort();
            if let Some(path) = selected_key {
                self.key_row = self
                    .tree
                    .rows
                    .iter()
                    .position(|row| row.path == path)
                    .unwrap_or(self.key_row);
            }
            if let Some(code) = selected_lang {
                self.select_lang(&code);
            }
        }
    }

    /// Selects a language by code in the visible list.
    fn select_lang(&mut self, code: &str) {
        if let Some(idx) = self.lang_rows().iter().position(|row| row.code == code) {
            self.lang_idx = idx;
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
            Panel::Keys | Panel::Translations => &mut self.key_row,
        };
        *idx = (*idx as i32 + delta).clamp(0, len as i32 - 1) as usize;
    }

    /// Puts the cursor back on the same key and language after the lists change.
    ///
    /// Indices are only valid for the list they came from, so the items are
    /// looked up by value; missing items fall back to the first row.
    fn restore_selection(&mut self, key_path: Option<&str>, lang: Option<&str>) {
        self.key_row = key_path
            .and_then(|path| self.tree.rows.iter().position(|row| row.path == path))
            .unwrap_or(0);
        self.lang_idx = lang
            .and_then(|code| self.lang_rows().iter().position(|row| row.code == code))
            .unwrap_or(0);
        self.clamp_selections();
    }

    /// Clamps selection indices to valid ranges after the tree or language list changes.
    fn clamp_selections(&mut self) {
        let langs = self.lang_rows().len();
        self.lang_idx = self.lang_idx.min(langs.saturating_sub(1));
        self.key_row = self.key_row.min(self.tree.rows.len().saturating_sub(1));
    }

    fn start_input(&mut self, kind: InputKind, initial: &str) {
        self.input = TextAreaState::new(initial);
        self.input.focused = true;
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
                            match row.path.rfind('.') {
                                Some(dot) => format!("{}.", &row.path[..dot]),
                                None => String::new(),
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
                if let Some(lang) = self.selected_lang() {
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

    /// `F2` — rename key or language.
    fn start_rename(&mut self) {
        match self.focus {
            Panel::Languages => {
                if let Some(lang) = self.selected_lang() {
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
        // An empty editor has nothing to write: no file is created for it.
        if !self.store.has_content() {
            self.pending_after_save = None;
            return;
        }
        let formats = Format::matching("");
        let selected = formats
            .iter()
            .position(|format| *format == self.store.format)
            .unwrap_or(0);
        self.mode = Mode::Format(Picker::new(selected));
    }

    /// Handles the format selection dialog.
    fn handle_format(&mut self, key: KeyEvent) {
        let query = match &self.mode {
            Mode::Format(picker) => picker.query.text(),
            _ => return,
        };
        let formats = Format::matching(&query);
        let (outcome, chosen) = {
            let Mode::Format(picker) = &mut self.mode else {
                return;
            };
            let outcome = picker.handle_key(&key, formats.len());
            let chosen = formats.get(picker.selected(formats.len())).copied();
            (outcome, chosen)
        };
        match outcome {
            Some(PickerOutcome::Apply) => match chosen {
                Some(format) => {
                    self.mode = self.base_mode();
                    // Format chosen — system dialog next: where to save.
                    self.native = Some(NativeAction::Save(format));
                }
                None => self.mode = self.base_mode(),
            },
            Some(PickerOutcome::Cancel) => {
                self.mode = self.base_mode();
                self.pending_after_save = None;
            }
            None => {}
        }
    }

    /// Opens the localization catalog or file.
    fn open_path(&mut self, path: PathBuf) {
        match Store::load(path, &[]) {
            Ok(store) => self.adopt_store(store),
            Err(e) => self.message = Some(error_message(&e)),
        }
    }

    /// Replaces the current catalog and shows its first row.
    fn adopt_store(&mut self, store: Store) {
        self.store = store;
        self.dirty = false;
        self.collapsed.clear();
        self.search = None;
        self.search_saved_collapsed = None;
        self.lang_idx = 0;
        self.key_row = 0;
        self.mode = Mode::Normal;
        self.rebuild_tree();
    }

    /// Saves translations to the selected path and format.
    fn save_to(&mut self, path: PathBuf, format: Format) {
        match self.store.save_as(path.clone(), format) {
            Ok(()) => {
                self.dirty = false;
                self.store.is_new = false;
                match self.pending_after_save.take() {
                    Some(after) => self.finish(after),
                    None => self.mode = self.base_mode(),
                }
            }
            Err(e) => {
                self.pending_after_save = None;
                self.mode = self.base_mode();
                self.message = Some(error_message(&e));
            }
        }
    }

    fn start_edit(&mut self) {
        match self.focus {
            // «languages → keys»: the keys/translations table edits a translation,
            // a group collapses. «keys → languages»: the key tree renames.
            Panel::Keys if self.order == PanelOrder::LanguagesFirst => self.edit_translation_row(),
            Panel::Keys => {
                let Some(row) = self.selected_key() else {
                    return;
                };
                if row.leaf {
                    self.start_rename();
                } else {
                    let path = row.path.clone();
                    self.toggle_group(&path);
                }
            }
            // In the translations table, a group collapses, a key is edited.
            Panel::Translations => self.edit_translation_row(),
            // In the language list, we edit the language name.
            Panel::Languages => {
                if let Some(lang) = self.selected_lang() {
                    self.start_input(InputKind::RenameLang(lang.clone()), &lang);
                }
            }
        }
    }

    /// Enter on a translations row: a group collapses, a key is edited.
    fn edit_translation_row(&mut self) {
        let rows = self.tr_rows();
        if let Some(row) = rows.get(self.tr_selected()).filter(|row| row.is_group) {
            let path = row.path.clone();
            self.toggle_group(&path);
            return;
        }
        if let Some((key, lang)) = self.edit_target() {
            self.start_translation_edit(key, lang);
        }
    }

    fn start_translation_edit(&mut self, key: String, lang: String) {
        let initial = self
            .store
            .translation(&key, &lang)
            .unwrap_or_default()
            .to_string();
        self.start_input(InputKind::EditTranslation { key, lang }, &initial);
    }

    /// `Ctrl+C` — show or hide comments.
    fn toggle_comments(&mut self) {
        self.show_comments = !self.show_comments;
    }

    /// `c` — edit the comment of the selected language, key or translation.
    fn start_comment(&mut self) {
        if !self.store.format.supports_comments() {
            self.message = Some(t!("msg.comments_unsupported").to_string());
            return;
        }
        let Some(target) = self.comment_target() else {
            self.message = Some(t!("msg.select_item").to_string());
            return;
        };
        let initial = match &target {
            CommentTarget::Language(lang) => self
                .store
                .lang_comment(lang)
                .unwrap_or_default()
                .to_string(),
            CommentTarget::Key { key, lang } => self
                .store
                .comment(key, lang)
                .unwrap_or_default()
                .to_string(),
        };
        self.comment_input = TextAreaState::new(&initial);
        self.comment_input.move_to_end();
        self.comment_input.focused = true;
        self.mode = Mode::Comment(target);
    }

    /// Comment target of the focused panel.
    fn comment_target(&self) -> Option<CommentTarget> {
        match self.focus {
            Panel::Languages => self.selected_lang().map(CommentTarget::Language),
            Panel::Keys => {
                let row = self.selected_key()?;
                let lang = self.selected_lang()?;
                Some(CommentTarget::Key {
                    key: row.path.clone(),
                    lang,
                })
            }
            Panel::Translations => {
                let rows = self.tr_rows();
                let row = rows.get(self.tr_selected())?;
                if row.path.is_empty() {
                    return None;
                }
                let lang = match self.order {
                    PanelOrder::LanguagesFirst => self.selected_lang()?,
                    PanelOrder::KeysFirst => self.lang_rows().get(self.tr_selected())?.code.clone(),
                };
                Some(CommentTarget::Key {
                    key: row.path.clone(),
                    lang,
                })
            }
        }
    }

    /// Handles keys in the comment editor.
    fn handle_comment(&mut self, key: KeyEvent) {
        if bindings::matches(Action::Cancel, &key) {
            self.comment_input.focused = false;
            self.mode = self.base_mode();
            return;
        }
        // Enter applies, a modified Enter (Shift/Ctrl/Alt) starts a new line.
        if matches!(key.code, KeyCode::Char('\n') | KeyCode::Char('\r')) {
            self.comment_input.insert_newline();
            return;
        }
        let enter = key.code == KeyCode::Enter;
        let modified = key.modifiers.intersects(
            KeyModifiers::SHIFT
                .union(KeyModifiers::CONTROL)
                .union(KeyModifiers::ALT),
        );
        if enter && modified {
            self.comment_input.insert_newline();
            return;
        }
        if key.code == KeyCode::Char('j') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.comment_input.insert_newline();
            return;
        }
        if bindings::matches(Action::CommentApply, &key) {
            self.confirm_comment();
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Left if ctrl => self.comment_input.move_word_left(),
            KeyCode::Right if ctrl => self.comment_input.move_word_right(),
            KeyCode::Left => self.comment_input.move_left(),
            KeyCode::Right => self.comment_input.move_right(),
            KeyCode::Up => self.comment_input.move_up(),
            KeyCode::Down => self.comment_input.move_down(),
            KeyCode::Home => self.comment_input.move_line_start(),
            KeyCode::End => self.comment_input.move_line_end(),
            KeyCode::PageUp => self.comment_input.move_page_up(),
            KeyCode::PageDown => self.comment_input.move_page_down(),
            KeyCode::Backspace if ctrl => {
                self.comment_input.delete_word_backward();
            }
            KeyCode::Backspace => {
                self.comment_input.delete_char_backward();
            }
            KeyCode::Delete if ctrl => {
                self.comment_input.delete_word_forward();
            }
            KeyCode::Delete => {
                self.comment_input.delete_char_forward();
            }
            KeyCode::Tab => self.comment_input.insert_tab(),
            KeyCode::Char(ch) if !ctrl => self.comment_input.insert_char(ch),
            _ => {}
        }
    }

    /// Saves the comment; empty text removes it.
    fn confirm_comment(&mut self) {
        let base = self.base_mode();
        let target = match std::mem::replace(&mut self.mode, base) {
            Mode::Comment(target) => target,
            _ => return,
        };
        self.comment_input.focused = false;
        let text = self.comment_input.text().trim().to_string();
        match target {
            CommentTarget::Language(lang) => self.store.set_lang_comment(&lang, &text),
            CommentTarget::Key { key, lang } => self.store.set_comment(&key, &lang, &text),
        }
        self.autosave();
    }

    /// Search: `f` — in the selected panel, other panels can be switched with Tab.
    fn start_search(&mut self) {
        // Remember collapsed groups and expand all — so the whole hierarchy is visible during search.
        self.search_saved_collapsed = Some(self.collapsed.clone());
        self.collapsed.clear();
        self.search = Some(Search::new(self.focus));
        self.mode = Mode::Search;
        self.rebuild_tree();
    }

    fn handle_search(&mut self, key: KeyEvent) {
        let Some(search) = &self.search else {
            self.mode = Mode::Normal;
            return;
        };
        let panel = search.panel;
        let fixed = search.fixed;

        // A fixed query is frozen; `f` returns to editing.
        if fixed && bindings::matches(Action::Search, &key) {
            if let Some(search) = self.search.as_mut() {
                search.fixed = false;
            }
            return;
        }

        if bindings::matches(Action::Cancel, &key) {
            // Esc does not close a fixed search: unfix it with 'f' first.
            if fixed {
                return;
            }
            // The visible lists change, so the indices are meaningless on their
            // own: remember the selected key and language and find them again.
            let key_path = self.selected_key().map(|row| row.path.clone());
            let lang = self.selected_lang();
            // Esc removes the filter and restores collapsed groups.
            if let Some(saved) = self.search_saved_collapsed.take() {
                self.collapsed = saved;
            }
            // A key inside a group that was collapsed before the search stays
            // visible: its ancestors are expanded instead of losing the row.
            if let Some(path) = &key_path {
                self.collapsed
                    .retain(|group| !path.starts_with(&format!("{group}.")));
            }
            self.search = None;
            self.mode = Mode::Normal;
            self.rebuild_tree();
            self.restore_selection(key_path.as_deref(), lang.as_deref());
            return;
        }

        if bindings::matches(Action::Apply, &key) {
            if fixed {
                // Search fixed — open the selected element for editing.
                self.start_edit();
            } else if let Some(search) = self.search.as_mut() {
                // Fix the search: the query is frozen, navigation only.
                search.fixed = true;
            }
            return;
        }

        // Character keys edit the query; other keys run actions.
        let is_char =
            matches!(key.code, KeyCode::Char(_)) && !key.modifiers.contains(KeyModifiers::CONTROL);
        if fixed || !is_char {
            if self.handle_global(&key) || self.handle_edit_actions(&key) {
                return;
            }
            // Tab switches the active search field; while the query is fixed
            // the arrows do it too.
            if key.code == KeyCode::Tab {
                self.switch_search_panel(1);
                return;
            }
            if key.code == KeyCode::BackTab {
                self.switch_search_panel(-1);
                return;
            }
            if fixed && key.code == KeyCode::Left {
                self.switch_search_panel(-1);
                return;
            }
            if fixed && key.code == KeyCode::Right {
                self.switch_search_panel(1);
                return;
            }
            if let Some(delta) = bindings::nav_delta(&key) {
                self.move_selection(delta);
                return;
            }
            if let Some(delta) = bindings::page_delta(&key) {
                self.move_selection(delta * self.page_step(panel));
                return;
            }
        }

        if !fixed {
            let Some(input) = self.search_query_mut(panel) else {
                return;
            };
            handle_query_input(input, &key);
            // Filter is applied immediately, the list is redrawn on the fly.
            self.rebuild_tree();
        }
    }

    /// Editable query of the active search panel.
    fn search_query_mut(&mut self, panel: Panel) -> Option<&mut TextAreaState> {
        self.search.as_mut().map(|search| search.query_mut(panel))
    }

    /// Full page step in the selected panel.
    fn page_step(&self, panel: Panel) -> i32 {
        let len = match panel {
            Panel::Languages => self.lang_rows().len(),
            Panel::Keys | Panel::Translations => self.tree.rows.len(),
        };
        len.max(1) as i32
    }

    /// Switches the search field between panels.
    fn switch_search_panel(&mut self, delta: i32) {
        let panels = self.panels();
        let count = panels.len() as i32;
        let Some(search) = self.search.as_mut() else {
            return;
        };
        let idx = panels.iter().position(|p| *p == search.panel).unwrap_or(0) as i32;
        let next = (idx + delta).rem_euclid(count) as usize;
        search.panel = panels[next];
        self.focus = search.panel;
    }

    /// Handles text input with word navigation.
    fn handle_input(&mut self, key: KeyEvent) {
        if bindings::matches(Action::Cancel, &key) {
            self.input.focused = false;
            self.mode = self.base_mode();
            return;
        }
        if bindings::matches(Action::Apply, &key) {
            self.confirm_input();
            return;
        }
        handle_query_input(&mut self.input, &key);
    }

    fn confirm_input(&mut self) {
        let base = self.base_mode();
        let kind = match std::mem::replace(&mut self.mode, base) {
            Mode::Input(kind) => kind,
            _ => return,
        };
        self.input.focused = false;
        let text: String = self.input.text().trim().to_string();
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
                    self.focus = Panel::Keys;
                    self.autosave();
                } else {
                    self.message = Some(t!("msg.exists", name = text).to_string());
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
                    self.message = Some(t!("msg.exists", name = text).to_string());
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
                    self.rebuild_tree();
                    self.select_lang(&text);
                    self.autosave();
                } else {
                    self.message = Some(t!("msg.exists", name = text).to_string());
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
                    self.message = Some(t!("msg.exists", name = text).to_string());
                    return;
                }
                self.store.rename_lang(&old, &text);
                self.select_lang(&text);
                self.autosave();
            }
            InputKind::EditTranslation { key, lang } => {
                self.store.set_translation(&key, &lang, &text);
                self.autosave();
            }
        }
    }

    fn handle_confirm(&mut self, key: KeyEvent) {
        let kind = match &self.mode {
            Mode::Confirm(kind) => kind.clone(),
            _ => return,
        };
        let yes = bindings::matches(Action::Yes, &key) || bindings::matches(Action::Apply, &key);
        let no = bindings::matches(Action::No, &key);
        let cancel = bindings::matches(Action::Cancel, &key);
        if !yes && !no && !cancel {
            return;
        }
        self.mode = self.base_mode();

        match kind {
            ConfirmKind::Quit => {
                if cancel {
                    return;
                }
                if yes {
                    self.save_then(AfterSave::Quit);
                } else {
                    self.quit = true;
                }
            }
            ConfirmKind::NewEditor => {
                if cancel {
                    return;
                }
                if no {
                    self.reset_to_empty();
                } else {
                    self.save_then(AfterSave::Reset);
                }
            }
            ConfirmKind::Open => {
                if cancel {
                    return;
                }
                if yes {
                    self.save_then(AfterSave::Open);
                } else {
                    self.start_open_choice();
                }
            }
            ConfirmKind::DeleteKey(key) => {
                if yes {
                    self.store.remove_key(&key);
                    self.autosave();
                    self.rebuild_tree();
                }
            }
            ConfirmKind::DeleteLang(lang) => {
                if yes {
                    self.store.remove_lang(&lang);
                    self.autosave();
                    self.rebuild_tree();
                }
            }
            ConfirmKind::DeleteGroup(path) => {
                if yes {
                    self.store.remove_group(&path);
                    self.autosave();
                    self.rebuild_tree();
                }
            }
        }
    }

    /// Saves the catalog and then performs the deferred action.
    ///
    /// Without a chosen path the save dialog is opened; the action is executed
    /// after the file is written.
    fn save_then(&mut self, after: AfterSave) {
        if self.store.path().is_none() {
            if self.store.has_content() {
                self.pending_after_save = Some(after);
                self.start_format_picker();
            } else {
                self.finish(after);
            }
            return;
        }
        // The browser writes nothing behind the user's back: a save is a download.
        if !HAS_FILE_SYSTEM {
            if self.dirty {
                self.pending_after_save = Some(after);
                self.start_format_picker();
            } else {
                self.finish(after);
            }
            return;
        }
        self.autosave();
        if self.dirty {
            return;
        }
        self.finish(after);
    }

    /// Performs the action deferred until the catalog is saved.
    fn finish(&mut self, after: AfterSave) {
        match after {
            AfterSave::Quit => self.quit = true,
            AfterSave::Reset => self.reset_to_empty(),
            AfterSave::Open => self.start_open_choice(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::SortDirection;

    fn app(langs: &[String]) -> App {
        App::new(None, langs, vec!["en".to_string()], "en".to_string())
    }

    #[test]
    fn added_key_is_untranslated() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&["en".to_string()]);
        app.store.add_key("hello");

        assert_eq!(
            app.key_state_all_langs("hello"),
            TranslationState::Missing,
            "an empty translation is not a translation"
        );
    }

    #[test]
    fn leaving_search_keeps_the_selection() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let press = |code| KeyEvent::new(code, KeyModifiers::NONE);

        let mut key_app = app(&["en".to_string()]);
        for key in ["alpha", "beta", "gamma", "delta"] {
            key_app.store.add_key(key);
        }
        key_app.rebuild_tree();
        key_app.focus = Panel::Keys;
        key_app.handle_key(press(KeyCode::Char('f')));
        for ch in ['g', 'a', 'm'] {
            key_app.handle_key(press(KeyCode::Char(ch)));
        }
        key_app.handle_key(press(KeyCode::Enter));
        key_app.handle_key(press(KeyCode::Char('f')));
        key_app.handle_key(press(KeyCode::Esc));

        assert!(key_app.search.is_none(), "search is closed");
        assert_eq!(
            key_app.selected_key().map(|row| row.path.as_str()),
            Some("gamma"),
            "the selected key survives the search"
        );

        let mut langs_app = app(&["en".to_string(), "de".to_string()]);
        langs_app.focus = Panel::Languages;
        langs_app.handle_key(press(KeyCode::Char('f')));
        langs_app.handle_key(press(KeyCode::Char('d')));
        langs_app.handle_key(press(KeyCode::Enter));
        langs_app.handle_key(press(KeyCode::Char('f')));
        langs_app.handle_key(press(KeyCode::Esc));

        assert!(langs_app.search.is_none(), "search is closed");
        assert_eq!(
            langs_app.selected_lang().as_deref(),
            Some("de"),
            "the selected language survives the search"
        );
    }

    #[test]
    fn sort_panel_cycles_and_reorders_rules() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&[]);
        app.focus = Panel::Keys;
        app.start_sort_panel();

        let down = KeyEvent::new(KeyCode::Down, KeyModifiers::NONE);
        let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        let left = KeyEvent::new(KeyCode::Left, KeyModifiers::NONE);

        // Down moves the cursor from Name to Length; Enter turns the rule on.
        app.handle_key(down);
        app.handle_key(enter);
        assert_eq!(
            app.key_sort.direction(SortField::Length),
            Some(SortDirection::Ascending)
        );
        assert!(
            matches!(app.mode, Mode::SortPanel { .. }),
            "Enter does not close the panel"
        );

        app.handle_key(enter);
        assert_eq!(
            app.key_sort.direction(SortField::Length),
            Some(SortDirection::Descending)
        );

        app.handle_key(left);
        assert_eq!(app.key_sort.priority(SortField::Length), Some(1));
        assert_eq!(app.key_sort.priority(SortField::Name), Some(2));

        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Normal));
        assert!(
            app.key_sort.is_enabled(SortField::Length),
            "Esc keeps the changes"
        );
    }

    #[test]
    fn language_picker_applies_and_stays_open() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = App::new(
            None,
            &[],
            vec!["en".to_string(), "ru".to_string()],
            "en".to_string(),
        );

        app.handle_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::SelectLang(_)));

        // Down selects Russian; Enter applies it without closing the window.
        app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.ui_lang, "ru");
        assert!(
            matches!(app.mode, Mode::SelectLang(_)),
            "Enter does not close the picker"
        );

        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Normal));
    }

    #[test]
    fn backend_menu_requests_the_chosen_backend() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&[]);
        app.backends = ["webgl2", "canvas", "dom"]
            .iter()
            .map(|id| id.to_string())
            .collect();
        app.backend = "webgl2".to_string();

        app.handle_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::SelectBackend(_)));

        // The list opens on the running backend; Enter picks the next one only.
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(
            app.backend_request, None,
            "the running backend needs no switch"
        );
        app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.backend_request.as_deref(), Some("canvas"));
        assert!(
            matches!(app.mode, Mode::SelectBackend(_)),
            "Enter does not close the picker"
        );

        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Normal));
    }

    #[test]
    fn picker_filter_ignores_the_case() {
        let values: Vec<String> = ["en", "ru", "zh-Hant"]
            .iter()
            .map(|value| value.to_string())
            .collect();
        let filtered: Vec<&str> = filter_by_query(&values, "HA")
            .into_iter()
            .map(String::as_str)
            .collect();

        assert_eq!(filtered, vec!["zh-Hant"]);
        assert_eq!(filter_by_query(&values, "").len(), values.len());
    }

    #[test]
    fn enter_closes_the_format_picker() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&["en".to_string()]);
        app.store.add_key("hello");

        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Format(_)));

        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Normal), "Enter closes the picker");
        assert!(matches!(app.native, Some(NativeAction::Save(_))));
    }

    #[test]
    fn saving_starts_only_with_content() {
        let mut app = app(&["en".to_string()]);
        app.start_format_picker();
        assert!(
            matches!(app.mode, Mode::Normal),
            "an empty catalog is not saved"
        );
        assert!(app.native.is_none());

        app.store.add_key("hello");
        app.start_format_picker();
        assert!(matches!(app.mode, Mode::Format(_)));
    }

    #[test]
    fn builtin_catalog_opens_without_a_path() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&["en".to_string()]);
        app.mode = Mode::OpenChoice(ListState::default().with_selected(Some(3)));

        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        assert!(matches!(app.mode, Mode::Normal));
        assert!(
            app.store.path().is_none(),
            "the built-in strings have no file"
        );
        assert!(app.store.keys.iter().any(|key| key == "action.save"));
        assert!(app.store.langs.len() > 1, "every interface locale opens");
        assert!(!app.dirty);
    }

    #[test]
    fn comment_dialog_edits_and_removes_comments() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&["en".to_string()]);
        app.store.add_key("hello");
        app.rebuild_tree();
        app.focus = Panel::Keys;

        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Comment(CommentTarget::Key { .. })));

        for ch in "Greeting".chars() {
            app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.store.comment("hello", "en"), Some("Greeting"));

        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
        app.comment_input = TextAreaState::empty();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(app.store.comment("hello", "en"), None);
    }

    #[test]
    fn shift_enter_starts_a_new_comment_line() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&["en".to_string()]);
        app.store.add_key("hello");
        app.rebuild_tree();
        app.focus = Panel::Keys;

        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT));
        app.handle_key(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL));
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));

        assert_eq!(app.comment_input.text(), "a\nb\nc");
        assert!(matches!(app.mode, Mode::Comment(_)), "Enter did not apply");
    }

    #[test]
    fn cancelling_the_open_dialog_keeps_the_menu() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&["en".to_string()]);
        app.mode = Mode::OpenChoice(ListState::default().with_selected(Some(1)));

        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

        assert!(
            matches!(app.mode, Mode::OpenChoice(_)),
            "menu waits for the dialog"
        );
        assert!(matches!(app.native, Some(NativeAction::OpenFile)));

        app.native = None;
        apply_dialog_result(&mut app, NativeAction::OpenFile, None);
        assert!(
            matches!(app.mode, Mode::OpenChoice(_)),
            "a cancelled dialog returns to the menu"
        );
    }

    #[test]
    fn opening_another_catalog_asks_about_unsaved_changes() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&["en".to_string()]);
        app.dirty = true;

        app.handle_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Confirm(ConfirmKind::Open)));

        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::Normal));
        assert!(app.dirty);

        // "Don't save" continues to the open source choice.
        app.handle_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        assert!(matches!(app.mode, Mode::OpenChoice(_)));
    }

    #[test]
    fn ctrl_c_toggles_comment_visibility() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&["en".to_string()]);

        assert!(app.show_comments);
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(!app.show_comments);
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(app.show_comments);
    }

    #[test]
    fn json_format_does_not_open_the_comment_dialog() {
        let _guard = crate::i18n::LOCALE_LOCK.lock().unwrap();
        set_locale("en");
        let mut app = app(&["en".to_string()]);
        app.store.format = Format::JsonV1;
        app.store.add_key("hello");
        app.rebuild_tree();
        app.focus = Panel::Keys;

        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE));

        assert!(matches!(app.mode, Mode::Normal));
        assert!(app.message.is_some());
    }
}
