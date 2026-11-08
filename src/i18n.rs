//! Interface locales.
//!
//! The language list comes from the `locales/` files compiled into the binary:
//! to add an interface language, put a `de.yml` next to the others and rebuild.

use rust_i18n::{available_locales, t};

use crate::bindings::Action;
use crate::tree::SortField;

/// Locale used if no system locale is suitable.
pub const FALLBACK_LOCALE: &str = "en";

/// All interface locales compiled into the binary.
pub fn available() -> Vec<String> {
    available_locales!()
        .into_iter()
        .map(|locale| locale.into_owned())
        .collect()
}

/// Interface locale: the first system locale that has a translation, otherwise the fallback.
///
/// The system reports locales in order of preference, so the first match wins.
pub fn detect(available: &[String], fallback: &str) -> String {
    sys_locale::get_locales()
        .find_map(|system| match_locale(available, &system))
        .unwrap_or_else(|| fallback.to_string())
}

/// Matches one system locale to an available one: an exact tag (`zh-Hant`)
/// or the main language (`ru_RU.UTF-8` → `ru`).
fn match_locale(available: &[String], system: &str) -> Option<String> {
    let tag = system.split(['.', '@']).next()?.replace('_', "-");
    if available.contains(&tag) {
        return Some(tag);
    }
    let language = tag.split('-').next()?;
    available
        .iter()
        .find(|locale| locale.as_str() == language)
        .cloned()
}

/// Translated interface hint of an action.
pub fn action_label(action: Action) -> String {
    let key = match action {
        Action::FocusNext | Action::FocusPrev => t!("action.panel"),
        Action::Navigate => t!("action.select"),
        Action::PagePrev | Action::PageNext => t!("action.page"),
        Action::Add => t!("action.add"),
        Action::Delete => t!("action.delete"),
        Action::Rename => t!("action.rename"),
        Action::Edit => t!("action.edit"),
        Action::Apply => t!("action.apply"),
        Action::ToggleGroup => t!("action.collapse"),
        Action::ToggleAllGroups => t!("action.collapse_all"),
        Action::OrderUp => t!("action.priority_up"),
        Action::OrderDown => t!("action.priority_down"),
        Action::ToggleOrder => t!("action.panel_order"),
        Action::Save => t!("action.save"),
        Action::Open => t!("action.open"),
        Action::Search => t!("action.search"),
        Action::SwitchLanguage => t!("action.language"),
        Action::NewEditor => t!("action.new_editor"),
        Action::Quit => t!("action.quit"),
        Action::Yes => t!("action.yes"),
        Action::No => t!("action.no"),
        Action::Cancel => t!("action.cancel"),
        Action::SortPanel => t!("action.sort_panel"),
        Action::Comment => t!("action.comment"),
        Action::ToggleComments => t!("action.comments"),
        Action::CommentApply => t!("action.apply"),
    };
    key.to_string()
}

/// Interface languages matching the query (case-insensitive).
pub fn filter_locales<'a>(locales: &'a [String], query: &str) -> Vec<&'a String> {
    let query = query.to_lowercase();
    locales
        .iter()
        .filter(|locale| locale.to_lowercase().contains(&query))
        .collect()
}

/// Translated name of a sort criterion.
pub fn sort_field(field: SortField) -> String {
    match field {
        SortField::Name => rust_i18n::t!("sort.field.name").to_string(),
        SortField::Length => rust_i18n::t!("sort.field.length").to_string(),
        SortField::Translation => rust_i18n::t!("sort.field.translation").to_string(),
    }
}

/// Locale in rust-i18n is global, so tests that change it take this lock.
#[cfg(test)]
pub static LOCALE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    fn locales() -> Vec<String> {
        ["en", "ru", "zh-Hant"]
            .iter()
            .map(|l| l.to_string())
            .collect()
    }

    #[test]
    fn exact_tag_wins() {
        assert_eq!(
            match_locale(&locales(), "zh-Hant"),
            Some("zh-Hant".to_string())
        );
    }

    #[test]
    fn main_language_is_used_for_regional_locales() {
        assert_eq!(
            match_locale(&locales(), "ru_RU.UTF-8"),
            Some("ru".to_string())
        );
        assert_eq!(
            match_locale(&locales(), "en-GB@euro"),
            Some("en".to_string())
        );
    }

    #[test]
    fn unknown_locale_is_not_matched() {
        assert_eq!(match_locale(&locales(), "de-DE"), None);
        assert_eq!(match_locale(&locales(), "C"), None);
    }

    #[test]
    fn detect_falls_back_when_nothing_is_available() {
        assert_eq!(detect(&[], FALLBACK_LOCALE), FALLBACK_LOCALE);
    }

    #[test]
    fn every_action_has_a_label() {
        use strum::IntoEnumIterator;
        let _guard = LOCALE_LOCK.lock().unwrap();
        rust_i18n::set_locale("en");
        for action in Action::iter() {
            let label = action_label(action);
            assert!(!label.is_empty(), "{action:?} has no label");
            assert!(
                !label.contains('.'),
                "{action:?} is not translated: {label}"
            );
        }
    }

    #[test]
    fn locales_are_filtered_case_insensitively() {
        let available = locales();
        let filtered: Vec<&str> = filter_locales(&available, "R")
            .into_iter()
            .map(String::as_str)
            .collect();
        assert_eq!(filtered, vec!["ru"]);
        assert_eq!(filter_locales(&available, "").len(), available.len());
    }
}
