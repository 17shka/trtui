mod app;
mod bindings;
mod i18n;
mod platform;
mod store;
mod tree;
mod ui;

use std::path::PathBuf;

use rust_i18n::i18n;

i18n!("locales", fallback = "en");

/// Desktop entry point.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::io::Result<()> {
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

    let terminal = platform::init()?;
    let result = app::run(terminal, path, default_langs, langs, ui_lang);
    platform::restore();
    result
}

/// Web/WASM entry point.
#[cfg(target_arch = "wasm32")]
fn main() {
    console_error_panic_hook::set_once();

    let available = i18n::available();
    let ui_lang = i18n::detect(&available, i18n::FALLBACK_LOCALE);
    rust_i18n::set_locale(&ui_lang);

    let path: Option<PathBuf> = None;
    let langs = available.clone();
    let default_langs: Vec<String> = Vec::new();

    wasm_bindgen_futures::spawn_local(async {
        let terminal = match platform::init() {
            Ok(t) => t,
            Err(e) => {
                eprintln!("Failed to initialize terminal: {}", e);
                return;
            }
        };
        let result = app::run(terminal, path, default_langs, langs, ui_lang);
        platform::restore();
        if let Err(e) = result {
            eprintln!("Application error: {}", e);
        }
    });
}
