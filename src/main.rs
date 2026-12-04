mod app;
mod bindings;
mod components;
#[cfg(not(target_arch = "wasm32"))]
mod desktop;
mod dialog;
mod fs;
mod i18n;
mod input;
mod store;
mod tree;
mod ui;
#[cfg(target_arch = "wasm32")]
mod web;
mod yaml;

use std::io;

use rust_i18n::i18n;

i18n!("locales", fallback = "en");

/// Native build: the editor runs in the terminal.
#[cfg(not(target_arch = "wasm32"))]
fn main() -> io::Result<()> {
    desktop::run()
}

/// Web build: the editor runs in the browser through a ratzilla backend.
#[cfg(target_arch = "wasm32")]
fn main() -> io::Result<()> {
    web::run()
}
