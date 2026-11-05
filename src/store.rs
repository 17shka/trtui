use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_yaml::{Mapping, Number, Value};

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

/// Формат файла локализации.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// Каталог с файлом на язык: `en.yml`, `ru.yml` — формат rust-i18n по умолчанию.
    YmlV1,
    /// Один файл YAML со всеми языками (`_version: 2`).
    YmlV2,
    /// Каталог с файлом на язык: `en.toml`, `ru.toml`.
    TomlV1,
    /// Один файл TOML со всеми языками (`_version: 2`).
    TomlV2,
    /// Каталог с файлом на язык: `en.json`, `ru.json`.
    JsonV1,
    /// Один файл JSON со всеми языками (`_version: 2`).
    JsonV2,
    /// Каталог с файлом на язык: `en.ftl`, `ru.ftl` — Fluent формат.
    FtlV1,
    /// Один CSV файл со всеми языками (ключ, язык1, язык2, …).
    CsvV1,
}

impl Format {
    /// Все форматы — в порядке показа в диалоге.
    pub const ALL: &'static [Format] = &[
        Format::YmlV1,
        Format::YmlV2,
        Format::TomlV1,
        Format::TomlV2,
        Format::JsonV1,
        Format::JsonV2,
        Format::FtlV1,
        Format::CsvV1,
    ];

    /// Расширение файла для формата.
    pub fn extension(self) -> &'static str {
        match self {
            Format::YmlV1 | Format::YmlV2 => "yml",
            Format::TomlV1 | Format::TomlV2 => "toml",
            Format::JsonV1 | Format::JsonV2 => "json",
            Format::FtlV1 => "ftl",
            Format::CsvV1 => "csv",
        }
    }

    /// Короткое имя для отображения в первом столбце таблицы форматов.
    pub fn short_name(self) -> &'static str {
        match self {
            Format::YmlV1 => "YML v1",
            Format::YmlV2 => "YML v2",
            Format::TomlV1 => "TOML v1",
            Format::TomlV2 => "TOML v2",
            Format::JsonV1 => "JSON v1",
            Format::JsonV2 => "JSON v2",
            Format::FtlV1 => "Fluent .ftl",
            Format::CsvV1 => "CSV",
        }
    }

    /// Один файл со всеми языками или каталог с файлом на язык.
    pub fn is_combined(self) -> bool {
        matches!(
            self,
            Format::YmlV2 | Format::TomlV2 | Format::JsonV2 | Format::CsvV1
        )
    }

    /// Формат по расширению пути и наличию `_version`.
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
            ("ftl", _) => Format::FtlV1,
            ("csv", _) => Format::CsvV1,
            (_, true) => Format::YmlV2,
            (_, false) => Format::YmlV1,
        }
    }
}

/// Куда и в каком виде сохранять переводы.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Каталог с файлом на язык.
    Dir(PathBuf),
    /// Один файл со всеми языками.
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
    /// Куда сохранять. `None` — файл ещё не выбран.
    pub target: Option<Target>,
    /// Формат записи.
    pub format: Format,
    pub langs: Vec<String>,
    pub keys: Vec<String>,
    /// ключ -> (язык -> перевод)
    pub trs: BTreeMap<String, BTreeMap<String, String>>,
    /// ключ -> (язык -> комментарий)
    pub comments: BTreeMap<String, BTreeMap<String, String>>,
    /// Исходное дерево YAML каждого языка. Оно переживает сохранение: вложенность
    /// и порядок ключей в чужих файлах не ломаются.
    trees: BTreeMap<String, Mapping>,
    /// Файлы, из которых загружены данные. При сохранении файлы языков,
    /// которых больше нет (удалён или переименован), удаляются.
    loaded: Vec<PathBuf>,
    /// Каталог создан с нуля: ключи и языки записываются в отсортированном виде.
    pub is_new: bool,
}

impl Store {
    /// Путь — каталог с файлами `en.yml`, `ru.yml`, … либо одиночный файл.
    pub fn load(path: PathBuf, default_langs: &[String]) -> Result<Store, StoreError> {
        if path.is_dir() {
            Self::load_dir(path, default_langs)
        } else if path.is_file() {
            Self::load_file(path, default_langs)
        } else {
            Ok(Self::fresh(path, default_langs))
        }
    }

    /// Пустой каталог без выбранного файла.
    pub fn untitled(langs: &[String]) -> Store {
        Store {
            target: None,
            format: Format::YmlV1,
            langs: langs.to_vec(),
            keys: Vec::new(),
            trs: BTreeMap::new(),
            comments: BTreeMap::new(),
            trees: BTreeMap::new(),
            loaded: Vec::new(),
            is_new: true,
        }
    }

    /// Новый каталог по указанному пути.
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
            format: Format::YmlV1,
            langs: langs.to_vec(),
            keys: Vec::new(),
            trs: BTreeMap::new(),
            comments: BTreeMap::new(),
            trees: BTreeMap::new(),
            loaded: Vec::new(),
            is_new: true,
        }
    }

    /// Путь к каталогу или файлу с переводами.
    pub fn path(&self) -> Option<&Path> {
        self.target.as_ref().map(|target| target.path())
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
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            let file_comments = extract_comments(&text, ext);
            if text.trim().is_empty() {
                continue;
            }
            let mapping = parse_value(&path, &text)?;
            if mapping_has_version(&mapping) {
                // Комбинированный файл (_version: 2) внутри каталога — поглощаем
                // и при сохранении перезаписываем файлами по языкам.
                merge_combined(&mut store, &mapping);
            } else {
                let lang = file_lang(&path);
                merge_per_locale(&mut store, &lang, &mapping, &file_comments);
            }
            store.loaded.push(path);
        }

        // Языки каталога определяются по его файлам; запасные — только для
        // пустого каталога.
        if store.langs.is_empty() {
            store.langs = default_langs.to_vec();
        }
        store.format = Format::YmlV1;
        Ok(store)
    }

    fn load_file(path: PathBuf, default_langs: &[String]) -> Result<Store, StoreError> {
        let text = fs::read_to_string(&path).map_err(|source| StoreError::Read {
            path: path.clone(),
            source,
        })?;
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let file_comments = extract_comments(&text, ext);
        if text.trim().is_empty() {
            return Ok(Self::fresh(path, default_langs));
        }
        let mapping = parse_value(&path, &text)?;

        let mut store = Self::fresh(path.clone(), &[]);
        if mapping_has_version(&mapping) {
            merge_combined(&mut store, &mapping);
        } else {
            // Одиночный файл без _version — файл одного языка (en.yml).
            let lang = file_lang(&path);
            merge_per_locale(&mut store, &lang, &mapping, &file_comments);
        }
        if store.langs.is_empty() {
            store.langs = default_langs.to_vec();
        }
        store.format = Format::detect(&path, mapping_has_version(&mapping));
        Ok(store)
    }

    /// Сохраняет в другой файл или в другом формате.
    pub fn save_as(&mut self, path: PathBuf, format: Format) -> Result<(), StoreError> {
        self.target = Some(if format.is_combined() {
            Target::File(path)
        } else {
            Target::Dir(path)
        });
        self.format = format;
        // Файлы прежнего каталога больше не имеют отношения к новому.
        self.loaded.clear();
        self.save()
    }

    /// Сохраняет переводы в выбранный формат.
    pub fn save(&self) -> Result<(), StoreError> {
        let Some(target) = &self.target else {
            return Err(StoreError::NoTarget);
        };
        match target {
            Target::File(path) => {
                let mut root = Mapping::new();
                root.insert(Value::from("_version"), Value::Number(Number::from(2)));
                for lang in &self.langs {
                    root.insert(
                        Value::from(lang.as_str()),
                        Value::from(self.lang_tree(lang)),
                    );
                }
                write_value(path, &Value::Mapping(root), self.format)
            }
            Target::Dir(dir) => {
                fs::create_dir_all(dir).map_err(|source| StoreError::CreateDir {
                    path: dir.clone(),
                    source,
                })?;
                let ext = self.format.extension();
                for lang in &self.langs {
                    let path = dir.join(format!("{lang}.{ext}"));
                    write_value(&path, &Value::Mapping(self.lang_tree(lang)), self.format)?;
                }
                // Файлы языков, которых больше нет, удаляются.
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

    /// Дерево языка: исходная структура файла с актуальными переводами.
    fn lang_tree(&self, lang: &str) -> Mapping {
        let mut tree = self.trees.get(lang).cloned().unwrap_or_default();

        // Листья, которых больше нет в модели, убираем.
        let mut leaves = Vec::new();
        collect_strings(&tree, "", &mut leaves);
        for (path, _) in leaves {
            if !self.keys.iter().any(|k| k == &path) {
                remove_path(&mut tree, &path);
            }
        }

        // Переводы записываем на свои места.
        for key in &self.keys {
            match self.trs.get(key).and_then(|trs| trs.get(lang)) {
                Some(text) => set_path(&mut tree, key, text),
                None => remove_path(&mut tree, key),
            }
        }
        tree
    }

    pub fn translation(&self, key: &str, lang: &str) -> Option<&str> {
        self.trs.get(key)?.get(lang).map(|s| s.as_str())
    }

    /// Комментарий к ключу на языке.
    pub fn comment(&self, key: &str, lang: &str) -> Option<&str> {
        self.comments.get(key)?.get(lang).map(|s| s.as_str())
    }

    /// Установить комментарий к ключу на языке.
    pub fn set_comment(&mut self, key: &str, lang: &str, value: &str) {
        self.comments
            .entry(key.to_string())
            .or_default()
            .insert(lang.to_string(), value.to_string());
    }

    /// Сколько ключей переведено на этот язык.
    pub fn translated_count(&self, lang: &str) -> usize {
        self.keys
            .iter()
            .filter(|key| self.translation(key, lang).is_some())
            .count()
    }

    /// Код языка годится для имени файла `{lang}.yml`.
    pub fn valid_lang(&self, lang: &str) -> bool {
        !lang.is_empty()
            && lang != "_version"
            && lang != "."
            && lang != ".."
            && !lang.contains(['/', '\\'])
    }

    /// Добавляет ключ; переводом по умолчанию становится текст ключа
    /// (для ключей с точками — последний сегмент пути).
    pub fn add_key(&mut self, text: &str) -> bool {
        if self.keys.iter().any(|k| k == text) {
            return false;
        }
        let entry = self.trs.entry(text.to_string()).or_default();
        for lang in &self.langs {
            entry.entry(lang.clone()).or_insert_with(String::new);
        }
        if self.is_new {
            // Каталог с нуля сразу упорядочен: ключи идут по алфавиту и длине.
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
        let entry = self.trs.entry(new.to_string()).or_default();
        for (lang, text) in old_trs {
            entry.insert(lang, text);
        }
        for lang in &self.langs {
            let default = default_translation(new).to_string();
            entry.entry(lang.clone()).or_insert_with(|| default.clone());
        }
    }

    pub fn remove_key(&mut self, key: &str) {
        self.keys.retain(|k| k != key);
        self.trs.remove(key);
    }

    /// Добавляет язык; переводами по умолчанию становятся тексты ключей.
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
            // Перевод несуществующего ключа добавляет и сам ключ.
            self.add_key(key);
        }
        if value.is_empty() {
            if let Some(t) = self.trs.get_mut(key) {
                t.remove(lang);
            }
        } else {
            self.trs
                .entry(key.to_string())
                .or_default()
                .insert(lang.to_string(), value.to_string());
        }
    }
}
/// Извлекает комментарии из текста файла локализации.
/// Комментарии — строки, начинающиеся с `#`, которые идут непосредственно перед ключом.
/// Символ комментария для формата файла.
fn comment_char(ext: &str) -> Option<&'static str> {
    match ext {
        "yml" | "yaml" | "toml" | "ftl" => Some("#"),
        "json" => Some("//"),
        _ => None,
    }
}

/// Извлекает комментарии из текста файла локализации.
/// Поддерживает `#` (YAML/TOML/FTL), `//` (JSON) и блочные `/* */` (JSON/FTL).
fn extract_comments(text: &str, ext: &str) -> BTreeMap<String, String> {
    let mut comments = BTreeMap::new();
    let mut current_comment = String::new();
    let comment_prefix = comment_char(ext);

    let mut in_block_comment = false;

    for line in text.lines() {
        let trimmed = line.trim();

        // Блочные комментарии /* ... */
        if in_block_comment {
            if let Some(end) = trimmed.find("*/") {
                let before = &trimmed[..end];
                if !before.is_empty() {
                    if !current_comment.is_empty() {
                        current_comment.push('\n');
                    }
                    current_comment.push_str(before.trim());
                }
                in_block_comment = false;
                continue;
            } else {
                if !trimmed.is_empty() {
                    if !current_comment.is_empty() {
                        current_comment.push('\n');
                    }
                    current_comment.push_str(trimmed);
                }
                continue;
            }
        }

        // Поиск начала блочного комментария
        if let Some(block_start) = trimmed.find("/*") {
            let before = &trimmed[..block_start];
            let after = &trimmed[block_start + 2..];
            if let Some(block_end) = after.find("*/") {
                // Блочный комментарий полностью в одной строке
                let comment_text = after[..block_end].trim();
                if !comment_text.is_empty() {
                    if !current_comment.is_empty() {
                        current_comment.push('\n');
                    }
                    current_comment.push_str(comment_text);
                }
                continue;
            } else {
                // Блочный комментарий продолжается на следующих строках
                if !before.is_empty() {
                    if !current_comment.is_empty() {
                        current_comment.push('\n');
                    }
                    current_comment.push_str(before.trim());
                }
                in_block_comment = true;
                continue;
            }
        }

        // Однострочные комментарии (# или //)
        if let Some(prefix) = comment_prefix {
            if trimmed.starts_with(prefix) && !trimmed.starts_with("#[") {
                let comment_text = trimmed[prefix.len()..].trim();
                if !comment_text.is_empty() {
                    if !current_comment.is_empty() {
                        current_comment.push('\n');
                    }
                    current_comment.push_str(comment_text);
                }
                continue;
            }
        }

        if !trimmed.is_empty() {
            // Пропускаем структурные символы
            if matches!(trimmed.chars().next(), Some('{' | '}' | '[' | ']' | ',')) {
                current_comment.clear();
                continue;
            }

            let key = match ext {
                "yml" | "yaml" => trimmed.split(':').next().map(|s| s.trim().to_string()),
                "toml" | "ftl" | "csv" => trimmed.split('=').next().map(|s| s.trim().to_string()),
                "json" => {
                    // JSON: "ключ": значение или "ключ" : значение
                    trimmed
                        .split(':')
                        .next()
                        .map(|s| s.trim().trim_matches('"').trim().to_string())
                }
                _ => None,
            };

            if let Some(key) = key {
                if !key.is_empty() && !current_comment.is_empty() {
                    comments.insert(key, current_comment.clone());
                }
                current_comment.clear();
            } else {
                current_comment.clear();
            }
        }
    }

    comments
}

/// Читает файл локализации в дерево YAML.
fn parse_value(path: &Path, text: &str) -> Result<Mapping, StoreError> {
    let value: Value = match path.extension().and_then(|e| e.to_str()) {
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
        _ => serde_yaml::from_str(text).map_err(|e| StoreError::Parse {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?,
    };
    match value {
        Value::Mapping(mapping) => Ok(mapping),
        _ => Err(StoreError::NotAMapping {
            path: path.to_path_buf(),
        }),
    }
}

/// Записывает дерево в нужном формате.
fn write_value(path: &Path, value: &Value, format: Format) -> Result<(), StoreError> {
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
        Format::FtlV1 => {
            // value — Mapping {ключ: перевод} для одного языка.
            match value {
                Value::Mapping(map) => {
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
        Format::CsvV1 => {
            // value — Mapping {язык: {ключ: перевод}} для всех языков.
            write_csv(value)
        }
        _ => serde_yaml::to_string(value).map_err(|e| StoreError::Parse {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?,
    };
    fs::write(path, text).map_err(|source| StoreError::Write {
        path: path.to_path_buf(),
        source,
    })
}

/// Записывает Mapping {язык: {ключ: перевод}} в CSV:
/// первая строка — ключ и языки, далее по строке на ключ.
fn write_csv(root: &Value) -> String {
    let Value::Mapping(langs) = root else {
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
        let Value::Mapping(entries) = lang_value else {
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

/// Экранирует значение для CSV: оборачивает в кавычки, если есть запятая,
/// кавычка или новая строка.
fn escape_csv(value: String) -> String {
    if value.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

/// Читает Fluent (.ftl) текст: строки `ключ = значение`.
fn parse_ftl(text: &str) -> Result<Value, StoreError> {
    let mut mapping = Mapping::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('/') {
            continue;
        }
        if let Some(pos) = line.find(" = ") {
            let key = line[..pos].trim().to_string();
            let val = line[pos + 3..].trim().to_string();
            mapping.insert(Value::from(key), Value::from(val));
        }
    }
    Ok(Value::Mapping(mapping))
}

/// Читает CSV: первая строка — заголовок `ключ,язык1,язык2,…`.
fn parse_csv(text: &str) -> Result<Value, StoreError> {
    let mut lines = text.lines();
    let header = lines.next().unwrap_or("");
    let langs: Vec<String> = header
        .split(',')
        .skip(1)
        .map(|s| s.trim().to_string())
        .collect();

    let mut root = Mapping::new();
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
            let lang_map = root
                .entry(Value::from(lang.as_str()))
                .or_insert_with(|| Value::Mapping(Mapping::new()));
            if let Value::Mapping(map) = lang_map {
                map.insert(Value::from(key), Value::from(val.to_string()));
            }
        }
    }
    Ok(Value::Mapping(root))
}

/// Дерево YAML -> JSON.
fn yaml_to_json(value: &Value) -> serde_json::Value {
    match value {
        Value::Null => serde_json::Value::Null,
        Value::Bool(b) => serde_json::Value::Bool(*b),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                serde_json::Value::Number(i.into())
            } else if let Some(f) = n.as_f64() {
                serde_json::Number::from_f64(f)
                    .map(serde_json::Value::Number)
                    .unwrap_or(serde_json::Value::Null)
            } else {
                serde_json::Value::Null
            }
        }
        Value::String(s) => serde_json::Value::String(s.clone()),
        Value::Sequence(items) => {
            serde_json::Value::Array(items.iter().map(yaml_to_json).collect())
        }
        Value::Mapping(map) => serde_json::Value::Object(
            map.iter()
                .filter_map(|(k, v)| {
                    let key = k.as_str()?;
                    Some((key.to_string(), yaml_to_json(v)))
                })
                .collect(),
        ),
        Value::Tagged(tagged) => yaml_to_json(&tagged.value),
    }
}

/// JSON -> дерево YAML.
fn json_to_yaml(value: &serde_json::Value) -> Value {
    match value {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::Number(Number::from(i))
            } else if let Some(f) = n.as_f64() {
                Value::Number(Number::from(f))
            } else {
                Value::Null
            }
        }
        serde_json::Value::String(s) => Value::String(s.clone()),
        serde_json::Value::Array(items) => {
            Value::Sequence(items.iter().map(json_to_yaml).collect())
        }
        serde_json::Value::Object(map) => {
            let mut mapping = Mapping::new();
            for (k, v) in map {
                mapping.insert(Value::from(k.as_str()), json_to_yaml(v));
            }
            Value::Mapping(mapping)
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

/// TOML -> дерево YAML.
fn toml_to_yaml(value: &toml::Value) -> Value {
    match value {
        toml::Value::String(s) => Value::String(s.clone()),
        toml::Value::Integer(i) => Value::Number(Number::from(*i)),
        toml::Value::Float(f) => Value::Number(Number::from(*f)),
        toml::Value::Boolean(b) => Value::Bool(*b),
        toml::Value::Datetime(d) => Value::String(d.to_string()),
        toml::Value::Array(items) => Value::Sequence(items.iter().map(toml_to_yaml).collect()),
        toml::Value::Table(table) => {
            let mut mapping = Mapping::new();
            for (k, v) in table {
                mapping.insert(Value::from(k.as_str()), toml_to_yaml(v));
            }
            Value::Mapping(mapping)
        }
    }
}

fn is_locale_file(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("yml") | Some("yaml") | Some("toml") | Some("json") | Some("ftl") | Some("csv")
    )
}

/// Код языка из имени файла: `en.yml` → `en`.
fn file_lang(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_string()
}

fn mapping_has_version(mapping: &Mapping) -> bool {
    mapping.keys().any(|k| k.as_str() == Some("_version"))
}

/// Вливает один язык (файл `en.yml`) во хранилище, сплющивая вложенность
/// через точку — как делает rust-i18n.
fn merge_per_locale(
    store: &mut Store,
    lang: &str,
    root: &Mapping,
    comments: &BTreeMap<String, String>,
) {
    if !store.langs.iter().any(|l| l == lang) {
        store.langs.push(lang.to_string());
    }
    match store.trees.get_mut(lang) {
        Some(tree) => merge_tree(tree, root),
        None => {
            store.trees.insert(lang.to_string(), root.clone());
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
        if let Some(comment) = comments.get(&key) {
            store.set_comment(&key, lang, comment);
        }
    }
}

/// Вливает комбинированный файл (`_version: 2`): ключи верхнего уровня — языки.
fn merge_combined(store: &mut Store, root: &Mapping) {
    for (lang_key, lang_value) in root {
        let Some(lang) = lang_key.as_str() else {
            continue;
        };
        if lang == "_version" {
            continue;
        }
        let Value::Mapping(entries) = lang_value else {
            continue;
        };
        merge_per_locale(store, lang, entries, &BTreeMap::new());
    }
}

/// Листья со строковыми значениями: путь через точку и текст.
fn collect_strings(mapping: &Mapping, prefix: &str, out: &mut Vec<(String, String)>) {
    for (k, v) in mapping {
        let Some(k) = k.as_str() else { continue };
        let key = if prefix.is_empty() {
            k.to_string()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            Value::Mapping(nested) => collect_strings(nested, &key, out),
            Value::String(text) => out.push((key, text.clone())),
            _ => {}
        }
    }
}

/// Сливает два дерева: значения второго дерева перекрывают значения первого.
fn merge_tree(dst: &mut Mapping, src: &Mapping) {
    for (k, v) in src {
        let both_maps =
            matches!(dst.get(k), Some(Value::Mapping(_))) && matches!(v, Value::Mapping(_));
        if both_maps {
            if let (Some(Value::Mapping(dst)), Value::Mapping(src)) = (dst.get_mut(k), v) {
                merge_tree(dst, src);
            }
            continue;
        }
        dst.insert(k.clone(), v.clone());
    }
}

/// Записывает значение по пути `a.b.c`, создавая недостающие вложенные карты.
fn set_path(tree: &mut Mapping, path: &str, value: &str) {
    let parts: Vec<&str> = path.split('.').collect();
    set_parts(tree, &parts, value);
}

fn set_parts(node: &mut Mapping, parts: &[&str], value: &str) {
    let key = parts[0];
    if parts.len() == 1 {
        node.insert(Value::from(key), Value::from(value));
        return;
    }
    if !matches!(node.get(key), Some(Value::Mapping(_))) {
        node.insert(Value::from(key), Value::Mapping(Mapping::new()));
    }
    if let Some(Value::Mapping(child)) = node.get_mut(key) {
        set_parts(child, &parts[1..], value);
    }
}

/// Убирает лист по пути `a.b.c`; пустые карты выше удаляются тоже.
fn remove_path(tree: &mut Mapping, path: &str) {
    let parts: Vec<&str> = path.split('.').collect();
    remove_parts(tree, &parts);
}

fn remove_parts(node: &mut Mapping, parts: &[&str]) {
    let key = parts[0];
    if parts.len() == 1 {
        if matches!(node.get(key), Some(Value::String(_))) {
            node.remove(key);
        }
        return;
    }
    let mut empty = false;
    if let Some(Value::Mapping(child)) = node.get_mut(key) {
        remove_parts(child, &parts[1..]);
        empty = child.is_empty();
    }
    if empty {
        node.remove(key);
    }
}

/// Перевод по умолчанию для ключа: последний сегмент пути.
fn default_translation(key: &str) -> &str {
    key.rsplit('.')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(key)
}

/// Порядок ключей и языков в новом каталоге: по алфавиту, затем по длине.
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
        // Новый каталог сразу упорядочен: ключи идут по алфавиту.
        assert_eq!(loaded.keys, vec!["Goodbye", "Hello world"]);
        assert_eq!(loaded.translation("Hello world", "en"), None);
        assert_eq!(loaded.translation("Hello world", "ru"), Some("Привет мир"));
        // У ключа Goodbye нет перевода на русский.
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
