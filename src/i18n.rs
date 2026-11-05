//! Interface locales.
//!
//! Language list is taken from compiled `locales/` files, so to add an interface language
//! just place a `de.yml` file next to the others and rebuild — no code changes needed.

use rust_i18n::available_locales;

/// Locale used if system one is unavailable.
pub const FALLBACK_LOCALE: &str = "en";

/// All interface locales: `locales/*.yml` files included in the build.
pub fn available() -> Vec<String> {
    available_locales!()
        .into_iter()
        .map(|l| l.into_owned())
        .collect()
}

/// Interface locale selection: system → suitable from available → fallback.
pub fn detect(available: &[String], fallback: &str) -> String {
    let system = sys_locale::get_locale().unwrap_or_default();
    let system = system.replace('_', "-");

    // Exact match: `zh-Hant`.
    if available.iter().any(|l| l == &system) {
        return system;
    }

    // Main sublanguage: `ru-RU` → `ru`.
    if let Some(base) = system.split('-').next().filter(|s| !s.is_empty())
        && available.iter().any(|l| l == base)
    {
        return base.to_string();
    }

    fallback.to_string()
}

/// Interface language label — raw locale code.
pub fn lang_label(locale: &str) -> String {
    locale.to_string()
}

/// Built-in localization catalog: language, key and text.
/// Used to copy it into the editor (Ctrl+D).
#[allow(dead_code)]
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
/// Locale in rust-i18n is global, so tests that change it take the lock.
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
