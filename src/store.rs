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
    /// File extension for the format.
    pub fn extension(self) -> &'static str {
        match self {
            Format::YamlV1 | Format::YamlV2 => "yml",
            Format::TomlV1 | Format::TomlV2 => "toml",
            Format::JsonV1 | Format::JsonV2 => "json",
            Format::Fluent => "ftl",
            Format::Csv => "csv",
        }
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
        matches!(
            self,
            Format::YamlV2 | Format::TomlV2 | Format::JsonV2 | Format::Csv
        )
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
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("yml")
            .to_ascii_lowercase();
        match (ext.as_str(), combined) {
            ("toml", false) => Format::TomlV1,
            ("toml", true) => Format::TomlV2,
            ("json", false) => Format::JsonV1,
            ("json", true) => Format::JsonV2,
            ("ftl", _) => Format::Fluent,
            ("csv", _) => Format::Csv,
            (_, true) => Format::YamlV2,
            (_, false) => Format::YamlV1,
        }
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
            trees: BTreeMap::new(),
            loaded: Vec::new(),
            is_new: true,
        }
    }

    /// New catalog at the specified path.
    pub fn fresh(path: PathBuf, langs: &[String]) -> Store {
        let is_file = path.extension().is_some_and(|e| {
            e == "yml" || e == "yaml" || e == "toml" || e == "json" || e == "ftl" || e == "csv"
        });
        Store {
            target: Some(if is_file {
                Target::File(path)
            } else {
                Target::Dir(path)
            }),
            format: Format::YamlV1,
            langs: langs.to_vec(),
            keys: Vec::new(),
            trs: BTreeMap::new(),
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
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)
            .map_err(|source| StoreError::Read {
                path: dir.clone(),
                source,
            })?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| p.is_file() && is_locale_file(p))
            .collect();
        files.sort();

        for path in files {
            let text = fs::read_to_string(&path).map_err(|source| StoreError::Read {
                path: path.clone(),
                source,
            })?;
            let _ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if text.trim().is_empty() {
                // An empty language file still names a language of the catalog.
                let lang = file_lang(&path);
                if !store.langs.iter().any(|l| l == &lang) {
                    store.langs.push(lang);
                }
                store.loaded.push(path);
                continue;
            }
            let mapping = parse_value(&path, &text)?;
            if mapping_has_version(&mapping) {
                // Combined file (_version: 2) inside a directory — absorb it and overwrite with per-language files on save.
                merge_combined(&mut store, &mapping);
            } else {
                let lang = file_lang(&path);
                if let Yaml::Hash(mapping) = &mapping {
                    merge_per_locale(&mut store, &lang, mapping);
                }
            }
            store.loaded.push(path);
        }

        // Catalog languages are determined by its files; fallback languages only for empty catalog.
        if store.langs.is_empty() {
            store.langs = default_langs.to_vec();
        }
        store.format = Format::YamlV1;
        Ok(store)
    }

    fn load_file(path: PathBuf, default_langs: &[String]) -> Result<Store, StoreError> {
        let text = fs::read_to_string(&path).map_err(|source| StoreError::Read {
            path: path.clone(),
            source,
        })?;
        let _ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if text.trim().is_empty() {
            return Ok(Self::fresh(path, default_langs));
        }
        let mapping = parse_value(&path, &text)?;

        let mut store = Self::fresh(path.clone(), &[]);
        if mapping_has_version(&mapping) {
            merge_combined(&mut store, &mapping);
        } else {
            // Single file without _version — single-language file (en.yml).
            let lang = file_lang(&path);
            if let Yaml::Hash(mapping) = &mapping {
                merge_per_locale(&mut store, &lang, mapping);
            }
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
                let mut root = LinkedHashMap::new();
                root.insert(Yaml::String("_version".to_string()), Yaml::Integer(2));
                for lang in &self.langs {
                    root.insert(Yaml::String(lang.clone()), self.lang_tree(lang));
                }
                write_value(path, &Yaml::Hash(root), self.format)
            }
            Target::Dir(dir) => {
                fs::create_dir_all(dir).map_err(|source| StoreError::CreateDir {
                    path: dir.clone(),
                    source,
                })?;
                for lang in &self.langs {
                    let path = dir.join(format!("{lang}.{}", self.lang_extension(lang)));
                    write_value(&path, &self.lang_tree(lang), self.format)?;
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
    }

    pub fn remove_key(&mut self, key: &str) {
        self.keys.retain(|k| k != key);
        self.trs.remove(key);
    }

    /// Remove all keys under a group path and their translations.
    pub fn remove_group(&mut self, path: &str) {
        let prefix = format!("{path}.");
        self.keys.retain(|k| !k.starts_with(&prefix));
        self.trs.retain(|k, _| !k.starts_with(&prefix));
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
        if let Some(tree) = self.trees.remove(old) {
            self.trees.insert(new.to_string(), tree);
        }
    }

    pub fn remove_lang(&mut self, lang: &str) {
        self.langs.retain(|l| l != lang);
        for translations in self.trs.values_mut() {
            translations.remove(lang);
        }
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
/// Extracts comments from localization file text.
/// Comments are lines starting with `#` that immediately precede a key.
/// Comment symbol for the file format.
/// Supports `#` (YAML/TOML/FTL), `//` (JSON) and block `/* */` (JSON/FTL).
/// Reads localization file into YAML tree.
fn parse_value(path: &Path, text: &str) -> Result<Yaml, StoreError> {
    let value = match path.extension().and_then(|e| e.to_str()) {
        Some("json") => serde_json::from_str::<serde_json::Value>(text)
            .map(|value| json_to_yaml(&value))
            .map_err(|e| StoreError::Parse {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?,
        Some("toml") => toml::from_str::<toml::Value>(text)
            .map(|value| toml_to_yaml(&value))
            .map_err(|e| StoreError::Parse {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?,
        Some("ftl") => parse_ftl(text)?,
        Some("csv") => parse_csv(text)?,
        _ => {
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
fn write_value(path: &Path, value: &Yaml, format: Format) -> Result<(), StoreError> {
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
            toml::to_string_pretty(&toml).map_err(|e| StoreError::Parse {
                path: path.to_path_buf(),
                reason: e.to_string(),
            })?
        }
        Format::Fluent => {
            // value — Mapping {key: translation} for one language.
            match value {
                Yaml::Hash(map) => {
                    let mut flat = Vec::new();
                    collect_strings(map, "", &mut flat);
                    flat.iter()
                        .map(|(k, v)| format!("{} = {}", k, v))
                        .collect::<Vec<_>>()
                        .join("\n")
                }
                _ => String::new(),
            }
        }
        Format::Csv => {
            // value — Mapping {language: {key: translation}} for all languages.
            write_csv(value)
        }
        _ => yaml::to_string(value).map_err(|reason| StoreError::Parse {
            path: path.to_path_buf(),
            reason,
        })?,
    };
    fs::write(path, text).map_err(|source| StoreError::Write {
        path: path.to_path_buf(),
        source,
    })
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

fn is_locale_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("yml") | Some("yaml") | Some("toml") | Some("json") | Some("ftl") | Some("csv")
    )
}

/// Language code from file name: `en.yml` → `en`.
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
}
