//! Локали интерфейса.
//!
//! Список языков берётся из скомпилированных файлов `locales/`, поэтому чтобы
//! добавить язык интерфейса, достаточно положить рядом с остальными файл
//! `de.yml` и пересобрать проект — код менять не нужно.

use rust_i18n::available_locales;

/// Локаль, которая используется, если системная недоступна.
pub const FALLBACK_LOCALE: &str = "en";

/// Все локали интерфейса: файлы `locales/*.yml`, попавшие в сборку.
pub fn available() -> Vec<String> {
    available_locales!()
        .into_iter()
        .map(|l| l.into_owned())
        .collect()
}

/// Выбор локали интерфейса: системная → подходящая из доступных → запасная.
pub fn detect(available: &[String], fallback: &str) -> String {
    let system = sys_locale::get_locale().unwrap_or_default();
    let system = system.replace('_', "-");

    // Точное совпадение: `zh-Hant`.
    if available.iter().any(|l| l == &system) {
        return system;
    }

    // Основной подъязык: `ru-RU` → `ru`.
    if let Some(base) = system.split('-').next().filter(|s| !s.is_empty())
        && available.iter().any(|l| l == base)
    {
        return base.to_string();
    }

    fallback.to_string()
}

/// Подпись языка интерфейса — сырой код локали.
pub fn lang_label(locale: &str) -> String {
    locale.to_string()
}

/// Встроенный каталог локализации: язык, ключ и текст.
/// Используется, чтобы скопировать его в редактор (Ctrl+D).
pub fn builtin_catalog() -> Vec<(String, String, String)> {
    let backend = crate::_rust_i18n_backend();
    let mut out = Vec::new();
    for locale in backend.available_locales() {
        let Some(messages) = backend.messages_for_locale(&locale) else {
            continue;
        };
        for (key, value) in messages {
            out.push((locale.to_string(), key.to_string(), value.to_string()));
        }
    }
    out
}

#[cfg(test)]
/// Локаль в rust-i18n глобальная, поэтому тесты, меняющие её, берут lock.
pub static LOCALE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_picks_available_locale() {
        let available = vec!["en".to_string(), "ru".to_string()];
        let detected = detect(&available, FALLBACK_LOCALE);
        assert!(available.contains(&detected));
    }

    #[test]
    fn lang_label_is_raw_code() {
        assert_eq!(lang_label("xx"), "xx");
        assert_eq!(lang_label("ru"), "ru");
    }

    #[test]
    fn builtin_catalog_is_not_empty() {
        let catalog = builtin_catalog();
        assert!(!catalog.is_empty());
        assert!(catalog.iter().any(|(_, key, _)| key == "panel.keys"));
    }
}
