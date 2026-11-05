mod app;
mod bindings;
mod i18n;
mod store;
mod tree;
mod ui;

use std::io;
use std::path::PathBuf;

use rust_i18n::i18n;

i18n!("locales", fallback = "en");

fn main() -> io::Result<()> {
    // Interface language: system if it has a translation, otherwise en.
    let available = i18n::available();
    let ui_lang = i18n::detect(&available, i18n::FALLBACK_LOCALE);
    rust_i18n::set_locale(&ui_lang);

    // Interface languages are always available for the language switch menu (key l),
    // regardless of whether a file is open or not.
    let path = std::env::args().nth(1).map(PathBuf::from);
    let langs = available.clone();
    // default_langs is used only when creating a new file/catalog;
    // without a path, the editor starts empty (without languages).
    let default_langs: Vec<String> = if path.is_some() {
        langs.clone()
    } else {
        Vec::new()
    };

    let terminal = ratatui::init();
    let result = app::run(terminal, path, default_langs, langs, ui_lang);
    ratatui::restore();
    result
}
