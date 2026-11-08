//! System file dialogs.
//!
//! On desktop the standard blocking `rfd::FileDialog` is used. It runs on the
//! main thread while the terminal is temporarily restored: the dialog is modal
//! anyway, and no worker thread touches the console or COM state alongside the
//! event loop.

use std::path::PathBuf;

use rfd::FileDialog;
use rust_i18n::t;

use crate::app::NativeAction;
use crate::store::Format;

/// Shows the system dialog for the action and returns the chosen path.
pub fn pick(action: NativeAction) -> Option<PathBuf> {
    match action {
        NativeAction::OpenFile => pick_file(),
        NativeAction::OpenFolder => pick_folder(),
        NativeAction::Save(_) => save_file(),
    }
}

/// Open file dialog for localization files.
fn pick_file() -> Option<PathBuf> {
    FileDialog::new()
        .set_title(t!("dialog.open"))
        .add_filter(t!("dialog.filter_locale"), &Format::all_extensions())
        .add_filter(t!("dialog.filter_all"), &["*"])
        .pick_file()
}

/// Open folder dialog for localization folder.
fn pick_folder() -> Option<PathBuf> {
    FileDialog::new()
        .set_title(t!("dialog.open_folder"))
        .pick_folder()
}

/// Save dialog for the localization catalog.
fn save_file() -> Option<PathBuf> {
    FileDialog::new()
        .set_title(t!("dialog.save_as"))
        .set_file_name("locales")
        .save_file()
}
