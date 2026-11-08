use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use hashlink::linked_hash_map::LinkedHashMap;
use strum::VariantArray;
use yaml_rust2::Yaml;

use crate::yaml;

/// A YAML mapping is a vector of key-value pairs.
type YamlMap = LinkedHashMap<Yaml, Yaml>;

fn yaml_map_get<'a>(map: &'a YamlMap, key: &Yaml) -> Option<&'a Yaml> {
    map.get(key)
}

fn yaml_map_get_mut<'a>(map: &'a mut YamlMap, key: &Yaml) -> Option<&'a mut Yaml> {
    map.get_mut(key)
}

fn yaml_map_insert(map: &mut YamlMap, key: Yaml, value: Yaml) {
    map.insert(key, value);
}

fn yaml_map_remove(map: &mut YamlMap, key: &Yaml) {
    map.remove(key);
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("write {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("remove {path}: {source}")]
    Remove {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("create dir {path}: {source}")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("parse {path}: {reason}")]
    Parse { path: PathBuf, reason: String },
    #[error("{path}: expected a mapping")]
    NotAMapping { path: PathBuf },
    #[error("no file selected")]
    NoTarget,
}

/// Localization file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, VariantArray)]
pub enum Format {
    /// Directory with per-language file: `en.yml`, `ru.yml` — default rust-i18n format.
    YamlV1,
    /// Single YAML file with all languages (`_version: 2`).
    YamlV2,
    /// Directory with per-language file: `en.toml`, `ru.toml`.
    TomlV1,
    /// Single TOML file with all languages (`_version: 2`).
    TomlV2,
    /// Directory with per-language file: `en.json`, `ru.json`.
    JsonV1,
    /// Single JSON file with all languages (`_version: 2`).
    JsonV2,
    /// Directory with per-language file: `en.ftl`, `ru.ftl` — Fluent format.
    Fluent,
    /// Single CSV file with all languages (key, lang1, lang2, …).
    Csv,
}

impl Format {
    /// File extensions the format is recognised by and written to.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Format::YamlV1 | Format::YamlV2 => &["yml", "yaml"],
            Format::TomlV1 | Format::TomlV2 => &["toml"],
            Format::JsonV1 | Format::JsonV2 => &["json"],
            Format::Fluent => &["ftl"],
            Format::Csv => &["csv"],
        }
    }

    /// Extension used when the format writes a new file.
    pub fn extension(self) -> &'static str {
        self.extensions()[0]
    }

    /// Extensions of every format without duplicates, for file dialog filters.
    pub fn all_extensions() -> Vec<&'static str> {
        let mut extensions = Vec::new();
        for format in Format::VARIANTS {
            for extension in format.extensions() {
                if !extensions.contains(extension) {
                    extensions.push(*extension);
                }
            }
        }
        extensions
    }

    /// Format by file extension; `combined` selects the single-file variant.
    /// Formats without a combined form ignore it.
    pub fn from_extension(ext: &str, combined: bool) -> Option<Format> {
        let mut fallback = None;
        for format in Format::VARIANTS {
            if !format
                .extensions()
                .iter()
                .any(|known| known.eq_ignore_ascii_case(ext))
            {
                continue;
            }
            if format.is_combined() == combined {
                return Some(*format);
            }
            fallback.get_or_insert(*format);
        }
        fallback
    }

    /// Format by file extension alone, without opening the file.
    pub fn from_path(path: &Path) -> Option<Format> {
        path.extension()
            .and_then(|ext| ext.to_str())
            .and_then(|ext| Format::from_extension(ext, false))
    }

    /// Short name for display in the first column of the formats table.
    pub fn short_name(self) -> &'static str {
        match self {
            Format::YamlV1 => "YML v1",
            Format::YamlV2 => "YML v2",
            Format::TomlV1 => "TOML v1",
            Format::TomlV2 => "TOML v2",
            Format::JsonV1 => "JSON v1",
            Format::JsonV2 => "JSON v2",
            Format::Fluent => "FLUENT",
            Format::Csv => "CSV",
        }
    }

    /// Single file with all languages or directory with per-language files.
    pub fn is_combined(self) -> bool {
        match self {
            Format::YamlV2 | Format::TomlV2 | Format::JsonV2 | Format::Csv => true,
            Format::YamlV1 | Format::TomlV1 | Format::JsonV1 | Format::Fluent => false,
        }
    }

    /// The format can store comments in the file itself.
    pub fn supports_comments(self) -> bool {
        match self {
            Format::YamlV1 | Format::YamlV2 | Format::TomlV1 | Format::TomlV2 | Format::Fluent => {
                true
            }
            Format::JsonV1 | Format::JsonV2 | Format::Csv => false,
        }
    }

    /// Formats whose short name contains the query (case-insensitive).
    pub fn matching(query: &str) -> Vec<Format> {
        let query = query.to_lowercase();
        Format::VARIANTS
            .iter()
            .copied()
            .filter(|format| format.short_name().to_lowercase().contains(&query))
            .collect()
    }

    /// Format from path extension and presence of `_version`.
    pub fn detect(path: &Path, combined: bool) -> Format {
        path.extension()
            .and_then(|ext| ext.to_str())
            .and_then(|ext| Format::from_extension(ext, combined))
            .unwrap_or(if combined {
                Format::YamlV2
            } else {
                Format::YamlV1
            })
    }
}

/// Where and in what form to save translations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Directory with per-language file.
    Dir(PathBuf),
    /// Single file with all languages.
    File(PathBuf),
}

impl Target {
    pub fn path(&self) -> &Path {
        match self {
            Target::Dir(path) | Target::File(path) => path.as_path(),
        }
    }
}

pub struct Store {
    /// Where to save. `None` — file not yet chosen.
    pub target: Option<Target>,
    /// Write format.
    pub format: Format,
    pub langs: Vec<String>,
    pub keys: Vec<String>,
    /// key -> (language -> translation)
    pub trs: BTreeMap<String, BTreeMap<String, String>>,
    /// language -> file (or section) comment.
    lang_comments: BTreeMap<String, String>,
    /// key -> (language -> comment above the key).
    comments: BTreeMap<String, BTreeMap<String, String>>,
    /// Original YAML tree for each language. Survives saving: nesting and key order in other files are not broken.
    trees: BTreeMap<String, Yaml>,
    /// Files data was loaded from. When saving, language files that no longer exist (deleted or renamed) are removed.
    loaded: Vec<PathBuf>,
    /// Catalog created from scratch: keys and languages are written in sorted order.
    pub is_new: bool,
}

impl Store {
    /// Path — directory with `en.yml`, `ru.yml`, … files or a single file.
    pub fn load(path: PathBuf, default_langs: &[String]) -> Result<Store, StoreError> {
        if path.is_dir() {
            Self::load_dir(path, default_langs)
        } else if path.is_file() {
            Self::load_file(path, default_langs)
        } else {
            Ok(Self::fresh(path, default_langs))
        }
    }

    /// Empty directory without a chosen file.
    pub fn untitled(langs: &[String]) -> Store {
        Store {
            target: None,
            format: Format::YamlV1,
            langs: langs.to_vec(),
            keys: Vec::new(),
            trs: BTreeMap::new(),
            lang_comments: BTreeMap::new(),
            comments: BTreeMap::new(),
            trees: BTreeMap::new(),
            loaded: Vec::new(),
            is_new: true,
        }
    }

    /// New catalog at the specified path.
    pub fn fresh(path: PathBuf, langs: &[String]) -> Store {
        let detected = Format::from_path(&path);
        Store {
            target: Some(if detected.is_some() {
                Target::File(path)
            } else {
                Target::Dir(path)
            }),
            format: detected.unwrap_or(Format::YamlV1),
            langs: langs.to_vec(),
            keys: Vec::new(),
            trs: BTreeMap::new(),
            lang_comments: BTreeMap::new(),
            comments: BTreeMap::new(),
            trees: BTreeMap::new(),
            loaded: Vec::new(),
            is_new: true,
        }
    }

    /// Path to directory or file with translations.
    pub fn path(&self) -> Option<&Path> {
        self.target.as_ref().map(|target| target.path())
    }

    /// There is something to save: at least one key and one language.
    pub fn has_content(&self) -> bool {
        !self.keys.is_empty() && !self.langs.is_empty()
    }

    fn load_dir(dir: PathBuf, default_langs: &[String]) -> Result<Store, StoreError> {
        let mut store = Self::fresh(dir.clone(), &[]);
        let mut format: Option<Format> = None;
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)
            .map_err(|source| StoreError::Read {
                path: dir.clone(),
                source,
            })?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| p.is_file() && Format::from_path(p).is_some())
            .collect();
        files.sort();

        for path in files {
            let text = fs::read_to_string(&path).map_err(|source| StoreError::Read {
                path: path.clone(),
                source,
            })?;
            let file_format = Format::from_path(&path).unwrap_or(Format::YamlV1);
            format.get_or_insert_with(|| Format::detect(&path, false));
            if text.trim().is_empty() || is_comment_only(&text) {
                // An empty language file still names a language of the catalog.
                let lang = file_lang(&path);
                if !store.langs.iter().any(|l| l == &lang) {
                    store.langs.push(lang.clone());
                }
                store.apply_comments(extract_comments(&text, file_format, false, &lang));
                store.loaded.push(path);
                continue;
            }
            let mapping = parse_value(&path, &text)?;
            if mapping_has_version(&mapping) {
                // Combined file (_version: 2) inside a directory — absorb it and overwrite with per-language files on save.
                merge_combined(&mut store, &mapping);
                store.apply_comments(extract_comments(&text, file_format, true, ""));
            } else {
                let lang = file_lang(&path);
                if let Yaml::Hash(mapping) = &mapping {
                    merge_per_locale(&mut store, &lang, mapping);
                }
                store.apply_comments(extract_comments(&text, file_format, false, &lang));
            }
            store.loaded.push(path);
        }

        // Catalog languages are determined by its files; fallback languages only for empty catalog.
        if store.langs.is_empty() {
            store.langs = default_langs.to_vec();
        }
        store.format = format.unwrap_or(Format::YamlV1);
        Ok(store)
    }

    fn load_file(path: PathBuf, default_langs: &[String]) -> Result<Store, StoreError> {
        let text = fs::read_to_string(&path).map_err(|source| StoreError::Read {
            path: path.clone(),
            source,
        })?;
        let file_format = Format::from_path(&path).unwrap_or(Format::YamlV1);
        if text.trim().is_empty() || is_comment_only(&text) {
            let mut store = Self::fresh(path.clone(), default_langs);
            let lang = file_lang(&path);
            store.apply_comments(extract_comments(&text, file_format, false, &lang));
            store.format = Format::detect(&path, false);
            return Ok(store);
        }
        let mapping = parse_value(&path, &text)?;

        let mut store = Self::fresh(path.clone(), &[]);
        if mapping_has_version(&mapping) {
            merge_combined(&mut store, &mapping);
            store.apply_comments(extract_comments(&text, file_format, true, ""));
        } else {
            // Single file without _version — single-language file (en.yml).
            let lang = file_lang(&path);
            if let Yaml::Hash(mapping) = &mapping {
                merge_per_locale(&mut store, &lang, mapping);
            }
            store.apply_comments(extract_comments(&text, file_format, false, &lang));
        }
        if store.langs.is_empty() {
            store.langs = default_langs.to_vec();
        }
        store.format = Format::detect(&path, mapping_has_version(&mapping));
        Ok(store)
    }

    /// Saves to another file or in another format.
    pub fn save_as(&mut self, path: PathBuf, format: Format) -> Result<(), StoreError> {
        self.target = Some(if format.is_combined() {
            Target::File(path)
        } else {
            Target::Dir(path)
        });
        self.format = format;
        // Files from the old directory are no longer related to the new one.
        self.loaded.clear();
        self.save()
    }

    /// Saves translations in the selected format.
    pub fn save(&self) -> Result<(), StoreError> {
        let Some(target) = &self.target else {
            return Err(StoreError::NoTarget);
        };
        match target {
            Target::File(path) => {
                // Fluent has no combined form: a single file holds one language.
                if self.format == Format::Fluent
                    && let Some(lang) = self.langs.first()
                {
                    return write_value(
                        path,
                        &self.lang_tree(lang),
                        self.format,
                        &WriteComments {
                            langs: &self.lang_comments,
                            keys: &self.comments,
                        },
                        Some(lang),
                    );
                }
                let mut root = LinkedHashMap::new();
                root.insert(Yaml::String("_version".to_string()), Yaml::Integer(2));
                for lang in &self.langs {
                    root.insert(Yaml::String(lang.clone()), self.lang_tree(lang));
                }
                write_value(
                    path,
                    &Yaml::Hash(root),
                    self.format,
                    &WriteComments {
                        langs: &self.lang_comments,
                        keys: &self.comments,
                    },
                    None,
                )
            }
            Target::Dir(dir) => {
                fs::create_dir_all(dir).map_err(|source| StoreError::CreateDir {
                    path: dir.clone(),
                    source,
                })?;
                for lang in &self.langs {
                    let path = dir.join(format!("{lang}.{}", self.lang_extension(lang)));
                    write_value(
                        &path,
                        &self.lang_tree(lang),
                        self.format,
                        &WriteComments {
                            langs: &self.lang_comments,
                            keys: &self.comments,
                        },
                        Some(lang),
                    )?;
                }
                // Language files that no longer exist are removed.
                for path in &self.loaded {
                    let gone = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .is_some_and(|lang| !self.langs.iter().any(|l| l == lang));
                    if gone {
                        fs::remove_file(path).map_err(|source| StoreError::Remove {
                            path: path.clone(),
                            source,
                        })?;
                    }
                }
                Ok(())
            }
        }
    }

    /// Extension of a language file: the one already on disk, otherwise the format default.
    /// Keeps `en.yaml` catalogs from growing an extra `en.yml` file.
    fn lang_extension(&self, lang: &str) -> &str {
        self.loaded
            .iter()
            .find(|path| file_lang(path) == lang)
            .and_then(|path| path.extension())
            .and_then(|ext| ext.to_str())
            .unwrap_or_else(|| self.format.extension())
    }

    /// Language tree: original file structure with current translations.
    fn lang_tree(&self, lang: &str) -> Yaml {
        let mut tree = self
            .trees
            .get(lang)
            .cloned()
            .unwrap_or(Yaml::Hash(LinkedHashMap::new()));
        let Yaml::Hash(tree_map) = &mut tree else {
            return tree;
        };

        // Remove leaves no longer in the model.
        let mut leaves = Vec::new();
        collect_strings(tree_map, "", &mut leaves);
        for (path, _) in leaves {
            if !self.keys.iter().any(|k| k == &path) {
                remove_path(tree_map, &path);
            }
        }

        // Write translations to their places.
        for key in &self.keys {
            match self.trs.get(key).and_then(|trs| trs.get(lang)) {
                Some(text) => set_path(tree_map, key, text),
                // A comment keeps its key in the file even without a translation,
                // otherwise the comment would have nothing to attach to.
                None if self.comment(key, lang).is_some() => set_path(tree_map, key, ""),
                None => remove_path(tree_map, key),
            }
        }
        tree
    }

    pub fn translation(&self, key: &str, lang: &str) -> Option<&str> {
        self.trs
            .get(key)?
            .get(lang)
            .map(String::as_str)
            .filter(|text| !text.is_empty())
    }

    /// Comment above a key in a language file.
    pub fn comment(&self, key: &str, lang: &str) -> Option<&str> {
        self.comments
            .get(key)?
            .get(lang)
            .map(String::as_str)
            .filter(|text| !text.is_empty())
    }

    /// Replaces the comment of a key; an empty text removes it.
    pub fn set_comment(&mut self, key: &str, lang: &str, text: &str) {
        if text.is_empty() {
            if let Some(by_lang) = self.comments.get_mut(key) {
                by_lang.remove(lang);
                if by_lang.is_empty() {
                    self.comments.remove(key);
                }
            }
        } else {
            self.comments
                .entry(key.to_string())
                .or_default()
                .insert(lang.to_string(), text.to_string());
        }
    }

    /// Comment at the beginning of a language file or section.
    pub fn lang_comment(&self, lang: &str) -> Option<&str> {
        self.lang_comments
            .get(lang)
            .map(String::as_str)
            .filter(|text| !text.is_empty())
    }

    /// Replaces the language comment; an empty text removes it.
    pub fn set_lang_comment(&mut self, lang: &str, text: &str) {
        if text.is_empty() {
            self.lang_comments.remove(lang);
        } else {
            self.lang_comments
                .insert(lang.to_string(), text.to_string());
        }
    }

    /// Adds comments read from a file to the catalog.
    fn apply_comments(&mut self, comments: FileComments) {
        for (lang, text) in comments.headers {
            if !text.is_empty() {
                self.lang_comments.entry(lang).or_insert(text);
            }
        }
        for (key, by_lang) in comments.entries {
            for (lang, text) in by_lang {
                if !text.is_empty() {
                    self.comments
                        .entry(key.clone())
                        .or_default()
                        .insert(lang, text);
                }
            }
        }
    }

    /// How many keys are translated into this language.
    pub fn translated_count(&self, lang: &str) -> usize {
        self.keys
            .iter()
            .filter(|key| self.translation(key, lang).is_some())
            .count()
    }

    /// Language code is suitable for file name `{lang}.yml`.
    pub fn valid_lang(&self, lang: &str) -> bool {
        !lang.is_empty()
            && lang != "_version"
            && lang != "."
            && lang != ".."
            && !lang.contains(['/', '\\'])
    }

    /// Adds a key; default translation is the key text (for dotted keys — last path segment).
    pub fn add_key(&mut self, text: &str) -> bool {
        if self.keys.iter().any(|k| k == text) {
            return false;
        }
        let entry = self.trs.entry(text.to_string()).or_default();
        for lang in &self.langs {
            entry.entry(lang.clone()).or_default();
        }
        if self.is_new {
            // Catalog from scratch is immediately ordered: keys go alphabetically and by length.
            let pos = self
                .keys
                .iter()
                .position(|k| sort_keys(k, text) == std::cmp::Ordering::Greater)
                .unwrap_or(self.keys.len());
            self.keys.insert(pos, text.to_string());
        } else {
            self.keys.push(text.to_string());
        }
        true
    }

    pub fn rename_key(&mut self, old: &str, new: &str) {
        if let Some(pos) = self.keys.iter().position(|k| k == old) {
            self.keys[pos] = new.to_string();
        }
        let old_trs = self.trs.remove(old).unwrap_or_default();
        self.trs.insert(new.to_string(), old_trs);
        if let Some(comment) = self.comments.remove(old) {
            self.comments.insert(new.to_string(), comment);
        }
    }

    pub fn remove_key(&mut self, key: &str) {
        self.keys.retain(|k| k != key);
        self.trs.remove(key);
        self.comments.remove(key);
    }

    /// Remove all keys under a group path and their translations.
    pub fn remove_group(&mut self, path: &str) {
        let prefix = format!("{path}.");
        self.keys.retain(|k| !k.starts_with(&prefix));
        self.trs.retain(|k, _| !k.starts_with(&prefix));
        let keep_own = self.keys.iter().any(|k| k == path);
        self.comments
            .retain(|k, _| (keep_own || k != path) && !k.starts_with(&prefix));
    }

    /// Adds a language; default translations are key texts.
    pub fn add_lang(&mut self, lang: &str) -> bool {
        if self.langs.iter().any(|l| l == lang) {
            return false;
        }
        if self.is_new {
            let pos = self
                .langs
                .iter()
                .position(|l| sort_keys(l, lang) == std::cmp::Ordering::Greater)
                .unwrap_or(self.langs.len());
            self.langs.insert(pos, lang.to_string());
        } else {
            self.langs.push(lang.to_string());
        }
        true
    }

    pub fn rename_lang(&mut self, old: &str, new: &str) {
        if let Some(pos) = self.langs.iter().position(|l| l == old) {
            self.langs[pos] = new.to_string();
        }
        for translations in self.trs.values_mut() {
            if let Some(text) = translations.remove(old) {
                translations.insert(new.to_string(), text);
            }
        }
        for comments in self.comments.values_mut() {
            if let Some(text) = comments.remove(old) {
                comments.insert(new.to_string(), text);
            }
        }
        if let Some(comment) = self.lang_comments.remove(old) {
            self.lang_comments.insert(new.to_string(), comment);
        }
        if let Some(tree) = self.trees.remove(old) {
            self.trees.insert(new.to_string(), tree);
        }
    }

    pub fn remove_lang(&mut self, lang: &str) {
        self.langs.retain(|l| l != lang);
        for translations in self.trs.values_mut() {
            translations.remove(lang);
        }
        self.comments.retain(|_, by_lang| {
            by_lang.remove(lang);
            !by_lang.is_empty()
        });
        self.lang_comments.remove(lang);
        self.trees.remove(lang);
    }

    pub fn set_translation(&mut self, key: &str, lang: &str, value: &str) {
        if !self.keys.iter().any(|k| k == key) {
            // Translation for a non-existent key also adds the key itself.
            self.add_key(key);
        }
        // An empty value keeps the key in the language file but counts as missing.
        self.trs
            .entry(key.to_string())
            .or_default()
            .insert(lang.to_string(), value.to_string());
    }
}
/// Comments of the whole catalog used by the writers.
struct WriteComments<'a> {
    /// language -> file or section comment.
    langs: &'a BTreeMap<String, String>,
    /// key -> language -> comment.
    keys: &'a BTreeMap<String, BTreeMap<String, String>>,
}

impl WriteComments<'_> {
    /// Comments of one language keyed by dot path.
    fn for_lang(&self, lang: &str) -> BTreeMap<String, String> {
        self.keys
            .iter()
            .filter_map(|(key, by_lang)| {
                by_lang
                    .get(lang)
                    .filter(|text| !text.is_empty())
                    .map(|text| (key.clone(), text.clone()))
            })
            .collect()
    }
}

/// Comments read from one file.
#[derive(Default)]
struct FileComments {
    /// language -> file or section header comment.
    headers: BTreeMap<String, String>,
    /// key -> language -> comment.
    entries: BTreeMap<String, BTreeMap<String, String>>,
}

/// Comment block and the node it precedes.
struct CommentEntry {
    path: Vec<String>,
    text: String,
}

/// Collects comment blocks and attaches them to the following node.
#[derive(Default)]
struct CommentCollector {
    entries: Vec<CommentEntry>,
    pending: Vec<String>,
    /// The first block of the file: it describes the file or its first section.
    first_block: Option<String>,
    /// A block separated from the following node by a blank line.
    detached: Option<String>,
    content_seen: bool,
}

impl CommentCollector {
    /// Adds a comment line.
    fn line(&mut self, text: &str) {
        let text = text.trim();
        if !text.is_empty() {
            self.pending.push(text.to_string());
        }
    }

    /// A blank line ends the current comment block.
    fn blank(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let text = self.pending.join("\n");
        self.pending.clear();
        if !self.content_seen && self.first_block.is_none() {
            self.first_block = Some(text);
        } else if self.detached.is_none() {
            self.detached = Some(text);
        }
    }

    /// Attaches the collected comments to the node at `path`.
    fn node(&mut self, path: &[String], combined: bool) {
        if !self.content_seen {
            if let Some(text) = self.first_block.take() {
                // In a combined file the first comment belongs to the first
                // language section; in a per-language file — to the file.
                let path = if combined { path.to_vec() } else { Vec::new() };
                self.entries.push(CommentEntry { path, text });
            }
            self.content_seen = true;
        }
        let mut blocks = Vec::new();
        if let Some(text) = self.detached.take() {
            blocks.push(text);
        }
        if !self.pending.is_empty() {
            blocks.push(self.pending.join("\n"));
            self.pending.clear();
        }
        if !blocks.is_empty() {
            self.entries.push(CommentEntry {
                path: path.to_vec(),
                text: blocks.join("\n"),
            });
        }
    }

    /// Finishes parsing: a file with only comments keeps them as its header.
    fn finish(mut self) -> Vec<CommentEntry> {
        if !self.content_seen {
            if self.first_block.is_none() && !self.pending.is_empty() {
                self.first_block = Some(self.pending.join("\n"));
                self.pending.clear();
            }
            if let Some(text) = self.first_block.take() {
                self.entries.push(CommentEntry {
                    path: Vec::new(),
                    text,
                });
            }
        }
        self.entries
    }
}

/// Reads comments from localization file text.
///
/// `combined` tells whether top-level keys are languages. Comment support is
/// format-specific: JSON and CSV return nothing, since they cannot hold comments.
fn extract_comments(text: &str, format: Format, combined: bool, lang: &str) -> FileComments {
    let entries = match format {
        Format::TomlV1 | Format::TomlV2 => toml_comments(text, combined),
        Format::Fluent => flat_comments(text, combined),
        Format::YamlV1 | Format::YamlV2 => yaml_comments(text, combined),
        Format::JsonV1 | Format::JsonV2 | Format::Csv => return FileComments::default(),
    };
    let mut comments = FileComments::default();
    for entry in entries {
        if entry.path.is_empty() {
            if !combined {
                comments.headers.insert(lang.to_string(), entry.text);
            }
            continue;
        }
        let (code, path) = if combined {
            let mut parts = entry.path;
            let code = parts.remove(0);
            (code, parts)
        } else {
            (lang.to_string(), entry.path)
        };
        if combined && code == "_version" {
            continue;
        }
        if path.is_empty() {
            comments.headers.insert(code, entry.text);
        } else {
            comments
                .entries
                .entry(path.join("."))
                .or_default()
                .insert(code, entry.text);
        }
    }
    comments
}

/// Comments of YAML text, following the indentation of keys.
fn yaml_comments(text: &str, combined: bool) -> Vec<CommentEntry> {
    let mut collector = CommentCollector::default();
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut block_indent: Option<usize> = None;

    for raw in text.lines() {
        if let Some(base) = block_indent {
            let indent = raw.len() - raw.trim_start().len();
            if raw.trim().is_empty() || indent > base {
                continue;
            }
            block_indent = None;
        }
        let line = raw.trim_start();
        let indent = raw.len() - line.len();
        if line.is_empty() {
            collector.blank();
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            collector.line(comment);
            continue;
        }
        if line == "---" || line == "..." || line.starts_with('-') {
            collector.blank();
            continue;
        }
        let Some((raw_key, rest)) = yaml_key(line) else {
            collector.blank();
            continue;
        };
        let key = unquote_key(raw_key);
        if key.is_empty() {
            collector.blank();
            continue;
        }
        while stack.last().is_some_and(|(level, _)| *level >= indent) {
            stack.pop();
        }
        let mut path: Vec<String> = stack.iter().map(|(_, key)| key.clone()).collect();
        path.push(key.clone());
        collector.node(&path, combined);
        stack.push((indent, key));
        if rest.trim_start().starts_with(['|', '>']) {
            block_indent = Some(indent);
        }
    }
    collector.finish()
}

/// Comments of TOML text: sections and `key = value` lines.
fn toml_comments(text: &str, combined: bool) -> Vec<CommentEntry> {
    let mut collector = CommentCollector::default();
    let mut section: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            collector.blank();
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            collector.line(comment);
            continue;
        }
        if let Some(path) = toml_header(line) {
            collector.node(&path, combined);
            section = path;
            continue;
        }
        if let Some(eq) = find_unquoted(line, '=') {
            let key = unquote_key(&line[..eq]);
            if key.is_empty() {
                collector.blank();
            } else {
                let mut path = section.clone();
                path.push(key);
                collector.node(&path, combined);
            }
            continue;
        }
        collector.blank();
    }
    collector.finish()
}

/// Comments of flat `key = value` text (Fluent).
fn flat_comments(text: &str, combined: bool) -> Vec<CommentEntry> {
    let mut collector = CommentCollector::default();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            collector.blank();
        } else if let Some(comment) = line.strip_prefix('#') {
            collector.line(comment);
        } else if let Some(eq) = find_unquoted(line, '=') {
            let key = unquote_key(&line[..eq]);
            if key.is_empty() {
                collector.blank();
            } else {
                collector.node(&[key], combined);
            }
        } else {
            collector.blank();
        }
    }
    collector.finish()
}

/// TOML section header path.
fn toml_header(line: &str) -> Option<Vec<String>> {
    let inner = if let Some(rest) = line.strip_prefix("[[") {
        rest.strip_suffix("]]")?
    } else {
        let rest = line.strip_prefix('[')?;
        rest.strip_suffix(']')?
    };
    let parts = split_dotted(inner.trim());
    (!parts.is_empty()).then_some(parts)
}

/// Position of a character outside quotes.
fn find_unquoted(text: &str, needle: char) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, ch) in text.char_indices() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch == needle => return Some(i),
            None => {}
        }
    }
    None
}

/// Splits a dotted path into segments, keeping quoted dots intact.
fn split_dotted(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in text.chars() {
        match quote {
            Some(q) => {
                current.push(ch);
                if ch == q {
                    quote = None;
                }
            }
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                current.push(ch);
            }
            None if ch == '.' => {
                parts.push(unquote_key(&current));
                current.clear();
            }
            None => current.push(ch),
        }
    }
    parts.push(unquote_key(&current));
    parts.retain(|part| !part.is_empty());
    parts
}

/// Removes matching single or double quotes around a key.
fn unquote_key(text: &str) -> String {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return text[1..text.len() - 1].to_string();
        }
    }
    text.to_string()
}

/// A YAML line split into a key and the rest after the colon.
fn yaml_key(line: &str) -> Option<(&str, &str)> {
    let mut quote: Option<char> = None;
    for (i, ch) in line.char_indices() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => {}
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch == ':' => return Some((&line[..i], &line[i + 1..])),
            None => {}
        }
    }
    None
}

/// The file contains no data lines, only comments.
fn is_comment_only(text: &str) -> bool {
    text.lines().all(|line| {
        let line = line.trim();
        line.is_empty()
            || line == "---"
            || line == "..."
            || line.starts_with('#')
            || line.starts_with("//")
            || line.starts_with("/*")
    })
}

/// Reads localization file into YAML tree.
fn parse_value(path: &Path, text: &str) -> Result<Yaml, StoreError> {
    let format = Format::from_path(path).unwrap_or(Format::YamlV1);
    let value = match format {
        Format::JsonV1 | Format::JsonV2 => serde_json::from_str::<serde_json::Value>(text)
            .map(|value| json_to_yaml(&value))
            .map_err(|e| StoreError::Parse {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?,
        Format::TomlV1 | Format::TomlV2 => toml::from_str::<toml::Value>(text)
            .map(|value| toml_to_yaml(&value))
            .map_err(|e| StoreError::Parse {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?,
        Format::Fluent => parse_ftl(text)?,
        Format::Csv => parse_csv(text)?,
        Format::YamlV1 | Format::YamlV2 => {
            let docs =
                yaml_rust2::YamlLoader::load_from_str(text).map_err(|e| StoreError::Parse {
                    path: path.to_path_buf(),
                    reason: e.to_string(),
                })?;
            match docs.into_iter().next() {
                Some(value) => value,
                None => {
                    return Err(StoreError::Parse {
                        path: path.to_path_buf(),
                        reason: "empty YAML document".to_string(),
                    });
                }
            }
        }
    };
    match value {
        Yaml::Hash(_) => Ok(value),
        _ => Err(StoreError::NotAMapping {
            path: path.to_path_buf(),
        }),
    }
}

/// Writes tree in the required format.
///
/// `lang` is set for a per-language file and omitted for a combined file.
fn write_value(
    path: &Path,
    value: &Yaml,
    format: Format,
    comments: &WriteComments,
    lang: Option<&str>,
) -> Result<(), StoreError> {
    let text = match format {
        Format::JsonV1 | Format::JsonV2 => {
            let json = yaml_to_json(value);
            serde_json::to_string_pretty(&json).map_err(|e| StoreError::Parse {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?
        }
        Format::TomlV1 | Format::TomlV2 => {
            let json = yaml_to_json(value);
            let toml = json_to_toml(&json);
            let text = toml::to_string_pretty(&toml).map_err(|e| StoreError::Parse {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?;
            toml_with_comments(&text, comments, lang)
        }
        Format::Fluent => fluent_text(value, comments, lang),
        Format::Csv => {
            // value — Mapping {language: {key: translation}} for all languages.
            write_csv(value)
        }
        _ => match lang {
            Some(lang) => {
                let keys = comments.for_lang(lang);
                let header = comments.langs.get(lang).map(String::as_str);
                yaml::to_string_commented(value, header, &keys).map_err(|reason| {
                    StoreError::Parse {
                        path: path.to_path_buf(),
                        reason,
                    }
                })?
            }
            None => yaml_combined(value, comments, path)?,
        },
    };
    fs::write(path, text).map_err(|source| StoreError::Write {
        path: path.to_path_buf(),
        source,
    })
}

/// Combined YAML file: a language per top-level key.
fn yaml_combined(
    value: &Yaml,
    comments: &WriteComments,
    path: &Path,
) -> Result<String, StoreError> {
    let Yaml::Hash(root) = value else {
        return yaml::to_string(value).map_err(|reason| StoreError::Parse {
            path: path.to_path_buf(),
            reason,
        });
    };
    let mut text = String::from("_version: 2\n");
    for (key, tree) in root {
        let Some(code) = key.as_str() else {
            continue;
        };
        if code == "_version" {
            continue;
        }
        let keys = comments.for_lang(code);
        let header = comments.langs.get(code).map(String::as_str);
        let section = yaml::to_string_section(code, tree, header, &keys).map_err(|reason| {
            StoreError::Parse {
                path: path.to_path_buf(),
                reason,
            }
        })?;
        text.push_str(&section);
    }
    Ok(text)
}

/// Fluent file: flat `key = value` lines with comments.
fn fluent_text(value: &Yaml, comments: &WriteComments, lang: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(header) = lang.and_then(|lang| comments.langs.get(lang)) {
        push_comment(&mut out, header, 0);
        out.push('\n');
    }
    let keys = lang.map(|lang| comments.for_lang(lang)).unwrap_or_default();
    if let Yaml::Hash(map) = value {
        let mut flat = Vec::new();
        collect_strings(map, "", &mut flat);
        for (key, text) in flat {
            if let Some(comment) = keys.get(&key) {
                push_comment(&mut out, comment, 0);
            }
            out.push_str(&format!("{key} = {text}\n"));
        }
    }
    out
}

/// Inserts comments into TOML text produced by the serializer.
fn toml_with_comments(text: &str, comments: &WriteComments, lang: Option<&str>) -> String {
    let mut out = String::new();
    if let Some(header) = lang.and_then(|lang| comments.langs.get(lang)) {
        push_comment(&mut out, header, 0);
        out.push('\n');
    }
    let mut section: Vec<String> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let parsed = if let Some(path) = toml_header(trimmed) {
            let scope = comment_scope(&path, lang);
            section = path;
            scope
        } else if !trimmed.is_empty() && !trimmed.starts_with('#') {
            find_unquoted(trimmed, '=').and_then(|eq| {
                let key = unquote_key(&trimmed[..eq]);
                let mut path = section.clone();
                path.push(key);
                comment_scope(&path, lang)
            })
        } else {
            None
        };
        if let Some((code, key)) = parsed {
            let comment = if key.is_empty() {
                comments.langs.get(&code)
            } else {
                comments
                    .keys
                    .get(&key)
                    .and_then(|by_lang| by_lang.get(&code))
            };
            if let Some(comment) = comment {
                push_comment(&mut out, comment, 0);
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Language and key path of a TOML node.
///
/// For a combined file the first segment of the path is the language. An empty
/// key means a language/section header comment.
fn comment_scope(path: &[String], lang: Option<&str>) -> Option<(String, String)> {
    let mut parts = path.to_vec();
    if let Some(lang) = lang {
        return Some((lang.to_string(), parts.join(".")));
    }
    let code = parts.first()?.clone();
    if code == "_version" {
        return None;
    }
    parts.remove(0);
    Some((code, parts.join(".")))
}

/// Writes comment lines with the given indentation.
fn push_comment(out: &mut String, comment: &str, indent: usize) {
    let pad = " ".repeat(indent);
    for line in comment.lines() {
        out.push_str(&pad);
        if line.trim().is_empty() {
            out.push_str("#\n");
        } else {
            out.push_str("# ");
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }
}

/// Writes Mapping {language: {key: translation}} to CSV:
/// first row — key and languages, then a row per key.
fn write_csv(root: &Yaml) -> String {
    let Yaml::Hash(langs) = root else {
        return String::new();
    };
    let mut lang_names: Vec<String> = Vec::new();
    let mut lang_data: std::collections::BTreeMap<
        String,
        std::collections::BTreeMap<String, String>,
    > = std::collections::BTreeMap::new();
    let mut all_keys: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    for (lang_key, lang_value) in langs {
        let Some(lang) = lang_key.as_str() else {
            continue;
        };
        if lang == "_version" {
            continue;
        }
        let Yaml::Hash(entries) = lang_value else {
            continue;
        };
        let mut flat = Vec::new();
        collect_strings(entries, "", &mut flat);
        let mut map = std::collections::BTreeMap::new();
        for (key, text) in flat {
            all_keys.insert(key.clone());
            map.insert(key, text);
        }
        lang_names.push(lang.to_string());
        lang_data.insert(lang.to_string(), map);
    }
    lang_names.sort();

    let mut lines = Vec::new();
    lines.push(format!("key,{}", lang_names.join(",")));
    for key in all_keys {
        let mut row = vec![key.clone()];
        for lang in &lang_names {
            let val = lang_data
                .get(lang)
                .and_then(|m| m.get(&key))
                .cloned()
                .unwrap_or_default();
            row.push(escape_csv(val));
        }
        lines.push(row.join(","));
    }
    lines.join("\n")
}

/// Escapes value for CSV: wraps in quotes if it contains comma, quote, or newline.
fn escape_csv(value: String) -> String {
    if value.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

/// Reads Fluent (.ftl) text: lines `key = value`.
fn parse_ftl(text: &str) -> Result<Yaml, StoreError> {
    let mut mapping = YamlMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('/') {
            continue;
        }
        if let Some(pos) = line.find(" = ") {
            let key = line[..pos].trim().to_string();
            let val = line[pos + 3..].trim().to_string();
            yaml_map_insert(&mut mapping, Yaml::String(key), Yaml::String(val));
        }
    }
    Ok(Yaml::Hash(mapping))
}

/// Reads CSV: first row — header `key,lang1,lang2,…`.
fn parse_csv(text: &str) -> Result<Yaml, StoreError> {
    let mut lines = text.lines();
    let header = lines.next().unwrap_or("");
    let langs: Vec<String> = header
        .split(',')
        .skip(1)
        .map(|s| s.trim().to_string())
        .collect();

    let mut root = YamlMap::new();
    for lang in &langs {
        yaml_map_insert(
            &mut root,
            Yaml::String(lang.clone()),
            Yaml::Hash(LinkedHashMap::new()),
        );
    }
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let mut parts = line.splitn(2, ',');
        let key = parts.next().unwrap_or("").trim();
        let rest = parts.next().unwrap_or("");
        if key.is_empty() {
            continue;
        }
        let values: Vec<&str> = rest.split(',').collect();
        for (i, lang) in langs.iter().enumerate() {
            let val = values.get(i).copied().unwrap_or("").trim();
            let lang_key = Yaml::String(lang.clone());
            if let Some(Yaml::Hash(lang_map)) = yaml_map_get_mut(&mut root, &lang_key) {
                yaml_map_insert(
                    lang_map,
                    Yaml::String(key.to_string()),
                    Yaml::String(val.to_string()),
                );
            }
        }
    }
    Ok(Yaml::Hash(root))
}

/// YAML tree -> JSON.
fn yaml_to_json(value: &Yaml) -> serde_json::Value {
    match value {
        Yaml::Null => serde_json::Value::Null,
        Yaml::Boolean(b) => serde_json::Value::Bool(*b),
        Yaml::Integer(i) => serde_json::Value::Number((*i).into()),
        Yaml::Real(s) => serde_json::Value::Number(
            serde_json::Number::from_f64(s.parse::<f64>().unwrap_or(0.0))
                .unwrap_or(serde_json::Number::from(0)),
        ),
        Yaml::String(s) => serde_json::Value::String(s.clone()),
        Yaml::Array(items) => serde_json::Value::Array(items.iter().map(yaml_to_json).collect()),
        Yaml::Hash(map) => serde_json::Value::Object(
            map.iter()
                .filter_map(|(k, v)| {
                    let key = k.as_str()?;
                    Some((key.to_string(), yaml_to_json(v)))
                })
                .collect(),
        ),
        Yaml::Alias(_) | Yaml::BadValue => serde_json::Value::Null,
    }
}

/// JSON -> YAML tree.
fn json_to_yaml(value: &serde_json::Value) -> Yaml {
    match value {
        serde_json::Value::Null => Yaml::Null,
        serde_json::Value::Bool(b) => Yaml::Boolean(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Yaml::Integer(i)
            } else if let Some(f) = n.as_f64() {
                Yaml::Real(f.to_string())
            } else {
                Yaml::Null
            }
        }
        serde_json::Value::String(s) => Yaml::String(s.clone()),
        serde_json::Value::Array(items) => Yaml::Array(items.iter().map(json_to_yaml).collect()),
        serde_json::Value::Object(map) => {
            let mut mapping = LinkedHashMap::new();
            for (k, v) in map {
                mapping.insert(Yaml::String(k.clone()), json_to_yaml(v));
            }
            Yaml::Hash(mapping)
        }
    }
}

/// JSON -> TOML.
fn json_to_toml(value: &serde_json::Value) -> toml::Value {
    match value {
        serde_json::Value::Null => toml::Value::String(String::new()),
        serde_json::Value::Bool(b) => toml::Value::Boolean(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                toml::Value::Integer(i)
            } else if let Some(f) = n.as_f64() {
                toml::Value::Float(f)
            } else {
                toml::Value::String(n.to_string())
            }
        }
        serde_json::Value::String(s) => toml::Value::String(s.clone()),
        serde_json::Value::Array(items) => {
            toml::Value::Array(items.iter().map(json_to_toml).collect())
        }
        serde_json::Value::Object(map) => toml::Value::Table(
            map.iter()
                .map(|(k, v)| (k.clone(), json_to_toml(v)))
                .collect(),
        ),
    }
}

/// TOML -> YAML tree.
fn toml_to_yaml(value: &toml::Value) -> Yaml {
    match value {
        toml::Value::String(s) => Yaml::String(s.clone()),
        toml::Value::Integer(i) => Yaml::Integer(*i),
        toml::Value::Float(f) => Yaml::Real(f.to_string()),
        toml::Value::Boolean(b) => Yaml::Boolean(*b),
        toml::Value::Datetime(d) => Yaml::String(d.to_string()),
        toml::Value::Array(items) => Yaml::Array(items.iter().map(toml_to_yaml).collect()),
        toml::Value::Table(table) => {
            let mut mapping = LinkedHashMap::new();
            for (k, v) in table {
                mapping.insert(Yaml::String(k.clone()), toml_to_yaml(v));
            }
            Yaml::Hash(mapping)
        }
    }
}

fn file_lang(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string()
}

fn mapping_has_version(yaml: &Yaml) -> bool {
    match yaml {
        Yaml::Hash(map) => map.iter().any(|(k, _)| k.as_str() == Some("_version")),
        _ => false,
    }
}

/// Merges one language (file `en.yml`) into storage, flattening nesting by dot — like rust-i18n does.
fn merge_per_locale(store: &mut Store, lang: &str, root: &YamlMap) {
    if !store.langs.iter().any(|l| l == lang) {
        store.langs.push(lang.to_string());
    }
    match store.trees.get_mut(lang) {
        Some(Yaml::Hash(tree_map)) => merge_tree(tree_map, root),
        Some(_) => {}
        None => {
            store
                .trees
                .insert(lang.to_string(), Yaml::Hash(root.clone()));
        }
    }
    let mut flat = Vec::new();
    collect_strings(root, "", &mut flat);
    for (key, text) in flat {
        if !store.keys.contains(&key) {
            store.keys.push(key.clone());
        }
        if !text.is_empty() {
            store
                .trs
                .entry(key.clone())
                .or_default()
                .insert(lang.to_string(), text);
        }
    }
}

/// Merges combined file (`_version: 2`): top-level keys are languages.
fn merge_combined(store: &mut Store, root: &Yaml) {
    let Yaml::Hash(langs) = root else {
        return;
    };
    for (lang_key, lang_value) in langs {
        let Some(lang) = lang_key.as_str() else {
            continue;
        };
        if lang == "_version" {
            continue;
        }
        let Yaml::Hash(entries) = lang_value else {
            continue;
        };
        merge_per_locale(store, lang, entries);
    }
}

/// Leaves with string values: dot-path and text.
fn collect_strings(mapping: &YamlMap, prefix: &str, out: &mut Vec<(String, String)>) {
    for (k, v) in mapping {
        let Some(k) = k.as_str() else { continue };
        let key = if prefix.is_empty() {
            k.to_string()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            Yaml::Hash(nested) => collect_strings(nested, &key, out),
            Yaml::String(text) => out.push((key, text.clone())),
            _ => {}
        }
    }
}

/// Merges two trees: values of the second tree overwrite values of the first.
fn merge_tree(dst: &mut YamlMap, src: &YamlMap) {
    for (k, v) in src {
        let both_maps =
            matches!(yaml_map_get(dst, k), Some(Yaml::Hash(_))) && matches!(v, Yaml::Hash(_));
        if both_maps {
            if let (Some(Yaml::Hash(dst_child)), Yaml::Hash(src_child)) =
                (yaml_map_get_mut(dst, k), v)
            {
                merge_tree(dst_child, src_child);
            }
            continue;
        }
        yaml_map_insert(dst, k.clone(), v.clone());
    }
}

/// Writes value at path `a.b.c`, creating missing nested maps.
fn set_path(tree: &mut YamlMap, path: &str, value: &str) {
    let parts: Vec<&str> = path.split('.').collect();
    set_parts(tree, &parts, value);
}

fn set_parts(node: &mut YamlMap, parts: &[&str], value: &str) {
    let key = parts[0];
    let key_yaml = Yaml::String(key.to_string());
    if parts.len() == 1 {
        yaml_map_insert(node, key_yaml, Yaml::String(value.to_string()));
        return;
    }
    if !matches!(yaml_map_get(node, &key_yaml), Some(Yaml::Hash(_))) {
        yaml_map_insert(node, key_yaml.clone(), Yaml::Hash(LinkedHashMap::new()));
    }
    if let Some(Yaml::Hash(child)) = yaml_map_get_mut(node, &key_yaml) {
        set_parts(child, &parts[1..], value);
    }
}

/// Removes leaf at path `a.b.c`; empty maps above are removed too.
fn remove_path(tree: &mut YamlMap, path: &str) {
    let parts: Vec<&str> = path.split('.').collect();
    remove_parts(tree, &parts);
}

fn remove_parts(node: &mut YamlMap, parts: &[&str]) {
    let key = parts[0];
    let key_yaml = Yaml::String(key.to_string());
    if parts.len() == 1 {
        if matches!(yaml_map_get(node, &key_yaml), Some(Yaml::String(_))) {
            yaml_map_remove(node, &key_yaml);
        }
        return;
    }
    let mut empty = false;
    if let Some(Yaml::Hash(child)) = yaml_map_get_mut(node, &key_yaml) {
        remove_parts(child, &parts[1..]);
        empty = child.is_empty();
    }
    if empty {
        yaml_map_remove(node, &key_yaml);
    }
}

/// Key and language order in new catalog: alphabetically, then by length.
fn sort_keys(a: &str, b: &str) -> std::cmp::Ordering {
    a.cmp(b)
        .then_with(|| a.chars().count().cmp(&b.chars().count()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn sample_store(dir: PathBuf) -> Store {
        let langs = vec!["en".to_string(), "ru".to_string()];
        let mut store = Store::fresh(dir, &langs);
        store.add_key("Hello world");
        store.set_translation("Hello world", "ru", "Привет мир");
        store.add_key("Goodbye");
        store.set_translation("Goodbye", "ru", "");
        store
    }

    #[test]
    fn sample_store_is_usable() {
        let dir = temp_dir("trtui_test_locales_sample");
        let store = sample_store(dir);
        assert_eq!(store.keys.len(), 2);
        assert_eq!(store.translation("Hello world", "ru"), Some("Привет мир"));
    }

    #[test]
    fn dir_roundtrip() {
        let dir = temp_dir("trtui_test_locales_dir");
        let langs = vec!["en".to_string(), "ru".to_string()];

        let mut store = Store::fresh(dir.clone(), &langs);
        assert_eq!(store.target, Some(Target::Dir(dir.clone())));
        store.add_key("Hello world");
        store.set_translation("Hello world", "ru", "Привет мир");
        store.add_key("Goodbye");
        store.set_translation("Goodbye", "ru", "");
        store.save().unwrap();

        assert!(dir.join("en.yml").exists());
        assert!(dir.join("ru.yml").exists());

        let loaded = Store::load(dir.clone(), &langs).unwrap();
        assert_eq!(loaded.langs, langs);
        // New catalog is immediately ordered: keys go alphabetically.
        assert_eq!(loaded.keys, vec!["Goodbye", "Hello world"]);
        assert_eq!(loaded.translation("Hello world", "en"), None);
        assert_eq!(loaded.translation("Hello world", "ru"), Some("Привет мир"));
        // Goodbye key has no Russian translation.
        assert_eq!(loaded.translation("Goodbye", "ru"), None);
    }

    #[test]
    fn lang_rename_moves_file() {
        let dir = temp_dir("trtui_test_locales_rename");
        let langs = vec!["en".to_string()];

        let mut store = Store::fresh(dir.clone(), &langs);
        store.add_key("Hello world");
        store.save().unwrap();
        assert!(dir.join("en.yml").exists());

        let mut loaded = Store::load(dir.clone(), &langs).unwrap();
        loaded.rename_lang("en", "en-US");
        loaded.save().unwrap();

        assert!(!dir.join("en.yml").exists());
        assert!(dir.join("en-US.yml").exists());
        assert_eq!(loaded.translation("Hello world", "en-US"), None);
    }

    #[test]
    fn language_without_translations_is_saved_as_empty_file() {
        let dir = temp_dir("trtui_test_locales_empty_lang");
        let mut store = sample_store(dir.clone());
        store.save().unwrap();

        store.add_lang("de");
        store.save().unwrap();

        let text = fs::read_to_string(dir.join("de.yml")).unwrap();
        assert!(text.is_empty(), "de.yml must stay empty, got {text:?}");
    }

    #[test]
    fn loaded_extension_is_reused() {
        let dir = temp_dir("trtui_test_locales_extension");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("en.yaml"), "hello: Hello\n").unwrap();

        let mut store = Store::load(dir.clone(), &[]).unwrap();
        store.set_translation("hello", "en", "Hi");
        store.save().unwrap();

        assert!(dir.join("en.yaml").exists());
        assert!(!dir.join("en.yml").exists());
    }

    #[test]
    fn empty_file_still_names_a_language() {
        let dir = temp_dir("trtui_test_locales_empty_file");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("en.yml"), "hello: Hello\n").unwrap();
        fs::write(dir.join("de.yml"), "").unwrap();

        let store = Store::load(dir, &[]).unwrap();
        assert_eq!(store.langs, vec!["de".to_string(), "en".to_string()]);
    }

    #[test]
    fn store_without_keys_has_no_content() {
        let dir = temp_dir("trtui_test_locales_content");
        let mut store = Store::fresh(dir, &["en".to_string()]);
        assert!(!store.has_content());
        store.add_key("hello");
        assert!(store.has_content());
        store.remove_key("hello");
        assert!(!store.has_content());
    }

    #[test]
    fn combined_file_roundtrip() {
        let dir = temp_dir("trtui_test_locales_file");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.yml");
        let langs = vec!["en".to_string(), "ru".to_string()];

        let mut store = Store::fresh(path.clone(), &langs);
        assert_eq!(store.target, Some(Target::File(path.clone())));
        store.add_key("Hello world");
        store.set_translation("Hello world", "ru", "Привет мир");
        store.save().unwrap();

        let yaml = fs::read_to_string(&path).unwrap();
        assert!(yaml.contains("_version: 2"));

        let loaded = Store::load(path, &langs).unwrap();
        assert_eq!(loaded.langs, langs);
        assert_eq!(loaded.translation("Hello world", "ru"), Some("Привет мир"));
    }

    #[test]
    fn json_format_roundtrip() {
        let dir = temp_dir("trtui_test_locales_json");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("locales.json");

        let mut store = Store::untitled(&["en".to_string(), "ru".to_string()]);
        store.add_key("Hello world");
        store.set_translation("Hello world", "ru", "Привет мир");
        store.save_as(path.clone(), Format::JsonV2).unwrap();

        let json = fs::read_to_string(&path).unwrap();
        assert!(json.contains("_version"));
        assert!(json.contains("Привет мир"));

        let loaded = Store::load(path, &[]).unwrap();
        assert_eq!(loaded.format, Format::JsonV2);
        assert_eq!(loaded.translation("Hello world", "ru"), Some("Привет мир"));
    }

    #[test]
    fn toml_format_roundtrip() {
        let dir = temp_dir("trtui_test_locales_toml");
        fs::create_dir_all(&dir).unwrap();

        let mut store = Store::untitled(&["en".to_string(), "ru".to_string()]);
        store.add_key("Hello world");
        store.set_translation("Hello world", "ru", "Привет мир");
        store.save_as(dir.clone(), Format::TomlV1).unwrap();

        assert!(dir.join("en.toml").exists());
        assert!(dir.join("ru.toml").exists());

        let loaded = Store::load(dir, &[]).unwrap();
        assert_eq!(loaded.translation("Hello world", "ru"), Some("Привет мир"));
    }

    #[test]
    fn nested_keys_are_flattened() {
        let dir = temp_dir("trtui_test_locales_nested");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("en.yml"), "greeting:\n  formal: Good evening\n").unwrap();

        let store = Store::load(dir, &["en".to_string()]).unwrap();
        assert_eq!(store.keys, vec!["greeting.formal"]);
        assert_eq!(
            store.translation("greeting.formal", "en"),
            Some("Good evening")
        );
    }

    #[test]
    fn nested_structure_is_preserved() {
        let dir = temp_dir("trtui_test_locales_structure");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("en.yml"),
            "app:\n  name: trtui\n  dirty: unsaved\nplain: text\n",
        )
        .unwrap();

        let mut store = Store::load(dir.clone(), &["en".to_string()]).unwrap();
        store.set_translation("app.dirty", "en", "changed");
        store.save().unwrap();

        let yaml = fs::read_to_string(dir.join("en.yml")).unwrap();
        assert!(yaml.contains("app:"));
        assert!(yaml.contains("  dirty: changed"));
        assert!(yaml.contains("plain: text"));
    }

    #[test]
    fn removed_key_disappears_from_file() {
        let dir = temp_dir("trtui_test_locales_remove");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("en.yml"),
            "app:\n  name: trtui\n  dirty: unsaved\n",
        )
        .unwrap();

        let mut store = Store::load(dir.clone(), &["en".to_string()]).unwrap();
        store.remove_key("app.dirty");
        store.save().unwrap();

        let yaml = fs::read_to_string(dir.join("en.yml")).unwrap();
        assert!(!yaml.contains("dirty"));
        assert!(yaml.contains("name: trtui"));
    }

    #[test]
    fn languages_come_from_files() {
        let dir = temp_dir("trtui_test_locales_detect");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("de.yml"), "hello: Hallo\n").unwrap();

        let store = Store::load(dir, &["en".to_string(), "ru".to_string()]).unwrap();
        assert_eq!(store.langs, vec!["de".to_string()]);
    }

    #[test]
    fn empty_dir_uses_default_langs() {
        let dir = temp_dir("trtui_test_locales_empty");
        fs::create_dir_all(&dir).unwrap();

        let store = Store::load(dir, &["en".to_string(), "ru".to_string()]).unwrap();
        assert_eq!(store.langs, vec!["en".to_string(), "ru".to_string()]);
    }

    #[test]
    fn lang_name_is_not_used_for_display() {
        let dir = temp_dir("trtui_test_locales_label");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("ru.yml"),
            "languageDisplayName: Русский\nhello: Привет\n",
        )
        .unwrap();

        let store = Store::load(dir, &[]).unwrap();
        assert_eq!(store.langs, vec!["ru".to_string()]);
        assert_eq!(store.translation("hello", "ru"), Some("Привет"));
    }

    #[test]
    fn per_language_comments_roundtrip() {
        let dir = temp_dir("trtui_test_comments_dir");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("en.yml"),
            "# English\n\napp:\n  # Title of the app\n  title: Hello\n",
        )
        .unwrap();
        fs::write(
            dir.join("ru.yml"),
            "# Русский\n\napp:\n  # Заголовок\n  title: Привет\n",
        )
        .unwrap();

        let mut store = Store::load(dir.clone(), &[]).unwrap();
        assert_eq!(store.lang_comment("en"), Some("English"));
        assert_eq!(store.comment("app.title", "en"), Some("Title of the app"));
        assert_eq!(store.comment("app.title", "ru"), Some("Заголовок"));

        store.set_lang_comment("en", "English header");
        store.set_comment("app.title", "en", "Changed\nsecond line");
        store.save().unwrap();

        let en = fs::read_to_string(dir.join("en.yml")).unwrap();
        assert!(en.starts_with("# English header\n"), "{en}");
        assert!(en.contains("  # Changed\n  # second line\n"), "{en}");

        let mut loaded = Store::load(dir.clone(), &[]).unwrap();
        assert_eq!(loaded.lang_comment("en"), Some("English header"));
        assert_eq!(
            loaded.comment("app.title", "en"),
            Some("Changed\nsecond line")
        );
        assert_eq!(loaded.comment("app.title", "ru"), Some("Заголовок"));

        loaded.set_comment("app.title", "en", "");
        loaded.save().unwrap();
        let en = fs::read_to_string(dir.join("en.yml")).unwrap();
        assert!(!en.contains("Changed"), "{en}");
    }

    #[test]
    fn combined_comments_roundtrip() {
        let dir = temp_dir("trtui_test_comments_combined");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.yml");
        fs::write(
            &path,
            "_version: 2\n# English\nen:\n  # Greeting\n  hello: Hello\n# Русский\nru:\n  hello: Привет\n",
        )
        .unwrap();

        let mut store = Store::load(path.clone(), &[]).unwrap();
        assert_eq!(store.lang_comment("en"), Some("English"));
        assert_eq!(store.lang_comment("ru"), Some("Русский"));
        assert_eq!(store.comment("hello", "en"), Some("Greeting"));

        store.set_comment("hello", "ru", "Приветствие");
        store.save().unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# Приветствие"), "{text}");
        let loaded = Store::load(path, &[]).unwrap();
        assert_eq!(loaded.comment("hello", "ru"), Some("Приветствие"));
    }

    #[test]
    fn toml_comments_roundtrip() {
        let dir = temp_dir("trtui_test_comments_toml");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("en.toml"),
            "# English\n\n[app]\n# Title\ntitle = \"Hello\"\n",
        )
        .unwrap();

        let mut store = Store::load(dir.clone(), &[]).unwrap();
        assert_eq!(store.format, Format::TomlV1);
        assert_eq!(store.lang_comment("en"), Some("English"));
        assert_eq!(store.comment("app.title", "en"), Some("Title"));

        store.set_comment("app.title", "en", "New title");
        store.save().unwrap();

        let text = fs::read_to_string(dir.join("en.toml")).unwrap();
        assert!(text.contains("# New title"), "{text}");
        let loaded = Store::load(dir, &[]).unwrap();
        assert_eq!(loaded.comment("app.title", "en"), Some("New title"));
    }

    #[test]
    fn json_format_has_no_comments() {
        let dir = temp_dir("trtui_test_comments_json");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("en.json"), "{\n  \"hello\": \"Hello\"\n}\n").unwrap();

        let store = Store::load(dir, &[]).unwrap();
        assert_eq!(store.format, Format::JsonV1);
        assert!(!store.format.supports_comments());
        assert!(store.comment("hello", "en").is_none());
    }

    #[test]
    fn format_extension_table_is_the_single_source_of_truth() {
        assert_eq!(Format::from_extension("yaml", false), Some(Format::YamlV1));
        assert_eq!(Format::from_extension("YML", true), Some(Format::YamlV2));
        assert_eq!(Format::from_extension("toml", true), Some(Format::TomlV2));
        assert_eq!(Format::from_extension("csv", false), Some(Format::Csv));
        assert_eq!(Format::from_extension("ftl", true), Some(Format::Fluent));
        assert_eq!(Format::from_extension("ini", false), None);

        assert_eq!(
            Format::all_extensions(),
            vec!["yml", "yaml", "toml", "json", "ftl", "csv"]
        );
    }

    #[test]
    fn new_file_format_follows_its_extension() {
        let dir = temp_dir("trtui_test_comments_new_file");
        let store = Store::fresh(dir.join("locales.json"), &["en".to_string()]);
        assert_eq!(store.format, Format::JsonV1);
        assert!(!store.format.supports_comments());
    }

    #[test]
    fn comment_keeps_key_without_translation() {
        let dir = temp_dir("trtui_test_comments_untranslated");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("en.yml"), "hello: Hello\n").unwrap();
        fs::write(dir.join("ru.yml"), "").unwrap();

        let mut store = Store::load(dir.clone(), &[]).unwrap();
        assert_eq!(store.translation("hello", "ru"), None);
        store.set_comment("hello", "ru", "Приветствие");
        store.save().unwrap();

        let ru = fs::read_to_string(dir.join("ru.yml")).unwrap();
        assert!(ru.contains("hello:"), "{ru}");
        assert!(ru.contains("# Приветствие"), "{ru}");

        let loaded = Store::load(dir, &[]).unwrap();
        assert_eq!(loaded.translation("hello", "ru"), None);
        assert_eq!(loaded.comment("hello", "ru"), Some("Приветствие"));
    }

    #[test]
    fn combined_toml_comments_roundtrip() {
        let dir = temp_dir("trtui_test_comments_toml_combined");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.toml");
        fs::write(
            &path,
            "_version = 2\n# English\n[en]\n# Greeting\nhello = \"Hello\"\n",
        )
        .unwrap();

        let mut store = Store::load(path.clone(), &[]).unwrap();
        assert_eq!(store.format, Format::TomlV2);
        assert_eq!(store.lang_comment("en"), Some("English"));
        assert_eq!(store.comment("hello", "en"), Some("Greeting"));

        store.set_lang_comment("en", "English header");
        store.set_comment("hello", "en", "Hello text");
        store.save().unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# English header"), "{text}");
        assert!(text.contains("# Hello text"), "{text}");

        let loaded = Store::load(path, &[]).unwrap();
        assert_eq!(loaded.lang_comment("en"), Some("English header"));
        assert_eq!(loaded.comment("hello", "en"), Some("Hello text"));
    }

    #[test]
    fn comment_only_file_keeps_its_language() {
        let dir = temp_dir("trtui_test_comments_only");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("en.yml"), "# English translations\n").unwrap();

        let mut store = Store::load(dir.clone(), &[]).unwrap();
        assert_eq!(store.langs, vec!["en".to_string()]);
        assert_eq!(store.lang_comment("en"), Some("English translations"));

        store.set_lang_comment("en", "Changed header");
        store.save().unwrap();
        let loaded = Store::load(dir, &[]).unwrap();
        assert_eq!(loaded.lang_comment("en"), Some("Changed header"));
    }

    #[test]
    fn fluent_comments_roundtrip() {
        let dir = temp_dir("trtui_test_comments_ftl");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("en.ftl"),
            "# English\n\nhello = Hello\n# Greeting\ngreet = Hi\n",
        )
        .unwrap();

        let mut store = Store::load(dir.clone(), &[]).unwrap();
        assert_eq!(store.format, Format::Fluent);
        assert_eq!(store.lang_comment("en"), Some("English"));
        assert_eq!(store.comment("greet", "en"), Some("Greeting"));

        store.set_comment("greet", "en", "Changed greeting");
        store.save().unwrap();

        let text = fs::read_to_string(dir.join("en.ftl")).unwrap();
        assert!(text.contains("# Changed greeting"), "{text}");
        let loaded = Store::load(dir, &[]).unwrap();
        assert_eq!(loaded.comment("greet", "en"), Some("Changed greeting"));
    }

    #[test]
    fn single_fluent_file_is_saved_as_one_language() {
        let dir = temp_dir("trtui_test_comments_ftl_single");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("en.ftl");
        fs::write(&path, "# English\nhello = Hello\n").unwrap();

        let mut store = Store::load(path.clone(), &[]).unwrap();
        assert_eq!(store.langs, vec!["en".to_string()]);
        store.set_comment("hello", "en", "Greeting");
        store.save().unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(!text.contains("_version"), "{text}");
        assert!(!text.contains("en."), "{text}");
        assert!(text.contains("# Greeting"), "{text}");
        let loaded = Store::load(path, &[]).unwrap();
        assert_eq!(loaded.comment("hello", "en"), Some("Greeting"));
    }
}
