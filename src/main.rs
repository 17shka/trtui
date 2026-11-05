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
    // Язык интерфейса: системный, если для него есть перевод, иначе en.
    let available = i18n::available();
    let ui_lang = i18n::detect(&available, i18n::FALLBACK_LOCALE);
    rust_i18n::set_locale(&ui_lang);

    // Языки интерфейса всегда доступны для меню смены языка (клавиша l),
    // независимо от того, открыт файл или нет.
    let path = std::env::args().nth(1).map(PathBuf::from);
    let langs = available.clone();
    // default_langs используется только при создании нового файла/каталога;
    // без пути редактор начинается пустым (без языков).
    let default_langs: Vec<String> = if path.is_some() {
        langs.clone()
    } else {
        Vec::new()
    };

    let terminal = ratatui::init();
    // Мышь нужна для прокрутки колёсом: без захвата терминал шлёт стрелки
    // дважды, и список перепрыгивает через строку.
    #[cfg(not(target_arch = "wasm32"))]
    let _ = crossterm::execute!(io::stdout(), crossterm::event::EnableMouseCapture);
    let result = app::run(terminal, path, default_langs, langs, ui_lang);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = crossterm::execute!(io::stdout(), crossterm::event::DisableMouseCapture);
    ratatui::restore();
    result
}
