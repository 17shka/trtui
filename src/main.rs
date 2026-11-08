mod app;
mod bindings;
mod dialog;
mod i18n;
mod store;
mod tree;
mod ui;
mod yaml;

use std::io::{self, Write};
use std::path::PathBuf;

use rust_i18n::i18n;

i18n!("locales", fallback = "en");

fn main() -> io::Result<()> {
    install_panic_log();

    // Interface language: the first system locale with a translation, otherwise en.
    let locales = i18n::available();
    let ui_lang = i18n::detect(&locales, i18n::FALLBACK_LOCALE);
    rust_i18n::set_locale(&ui_lang);

    let path = std::env::args_os().nth(1).map(PathBuf::from);
    // The language switch menu (key l) always lists the interface languages.
    // New catalogs get them as languages only when a file path is given;
    // without a path the editor starts empty.
    let default_langs = if path.is_some() {
        locales.clone()
    } else {
        Vec::new()
    };

    let terminal = ratatui::init();
    let result = app::run(terminal, path, default_langs, locales, ui_lang);
    ratatui::restore();
    result
}

/// Appends every Rust panic with a backtrace to `trtui-panic.log` in the temp directory.
///
/// When the process dies inside a Windows dialog the console may show nothing
/// useful, so the file is the place to look. The previous hook still runs, so
/// the message is printed as before.
fn install_panic_log() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let path = std::env::temp_dir().join("trtui-panic.log");
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            let backtrace = std::backtrace::Backtrace::force_capture();
            let _ = writeln!(file, "{info}\n{backtrace}\n");
        }
        previous(info);
    }));
}
