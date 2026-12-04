//! System file dialogs.
//!
//! Both builds offer the same three choices — open a file, open a folder, save —
//! and hand the answer to the editor in the same way; only the crate that fronts
//! the platform differs.
//!
//! Desktop: the blocking `rfd::FileDialog`, shown while the terminal is
//! released — the dialog is modal anyway, and no worker thread touches the
//! console or COM state alongside the event loop.
//!
//! Web: the page pickers driven through `web-sys` — the browser file input, the
//! same input with `webkitdirectory` for a whole folder, and a download link for
//! saving. The answer cannot be awaited inline there, so it arrives in a
//! `spawn_local` task while the page keeps running; the picked files are put
//! into the session store and the editor opens them by path.

#[cfg(not(target_arch = "wasm32"))]
mod platform {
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
}

#[cfg(target_arch = "wasm32")]
mod platform {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    use js_sys::{Array, Reflect};
    use ratzilla::web_sys as web;
    use ratzilla::web_sys::wasm_bindgen::closure::Closure;
    use ratzilla::web_sys::wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::{JsFuture, spawn_local};

    use crate::app::{self, App, NativeAction};
    use crate::fs;
    use crate::store::Format;

    /// Folder the picked files go into when the browser hides their path.
    const FALLBACK_DIR: &str = "locales";
    /// Name of the downloaded catalog, before the extension of a combined format.
    const SAVE_NAME: &str = "locales";
    /// How long the download URL is kept alive, in milliseconds: the download
    /// starts asynchronously, and a URL released too early cancels it.
    const RELEASE_DELAY_MS: i32 = 2_000;

    /// Asks the browser for the file or folder and passes the answer to the editor.
    pub fn pick(action: NativeAction, app: Rc<RefCell<App>>) {
        match action {
            NativeAction::OpenFile => open(false, app),
            NativeAction::OpenFolder => open(true, app),
            NativeAction::Save(format) => save(format, app),
        }
    }

    /// Opens the browser picker for a file or for a whole folder.
    fn open(folder: bool, app: Rc<RefCell<App>>) {
        let action = if folder {
            NativeAction::OpenFolder
        } else {
            NativeAction::OpenFile
        };
        let input = match file_input(folder) {
            Ok(input) => input,
            Err(err) => return report(&err),
        };

        let picked = input.clone();
        let target = Rc::clone(&app);
        let on_change = Closure::once_into_js(move |_: web::Event| {
            let input = picked.clone();
            let app = Rc::clone(&target);
            // Reading the files is asynchronous: the page keeps running meanwhile.
            spawn_local(async move {
                let path = read_picked(folder, &input).await;
                element(&input).remove();
                apply(&app, action, path);
            });
        });

        let closed = input.clone();
        let target = Rc::clone(&app);
        let on_cancel = Closure::once_into_js(move |_: web::Event| {
            element(&closed).remove();
            apply(&target, action, None);
        });

        let listeners = target_of(&input)
            .add_event_listener_with_callback("change", on_change.unchecked_ref())
            .and_then(|()| {
                target_of(&input)
                    .add_event_listener_with_callback("cancel", on_cancel.unchecked_ref())
            });
        if let Err(err) = listeners {
            element(&input).remove();
            report(&err);
            return;
        }
        html(&input).click();
    }

    /// A hidden file input: the picker it opens is the browser's own.
    fn file_input(folder: bool) -> Result<web::HtmlInputElement, JsValue> {
        let document = document()?;
        let input: web::HtmlInputElement = document.create_element("input")?.dyn_into()?;
        input.set_type("file");
        let accept: Vec<String> = Format::all_extensions()
            .iter()
            .map(|extension| format!(".{extension}"))
            .collect();
        input.set_accept(&accept.join(","));
        if folder {
            // Not standard, but the only way to pick a whole folder in any browser.
            input.set_webkitdirectory(true);
            input.set_multiple(true);
        }
        element(&input).set_attribute("style", "display: none")?;
        // The picker opens only for an input that is part of the page.
        let body = document
            .body()
            .ok_or_else(|| JsValue::from_str("the page has no body"))?;
        body.append_child(&input)?;
        Ok(input)
    }

    /// Reads the chosen files into the session store and returns the path to open.
    ///
    /// A folder is read the way the desktop reads it: only its own files with a
    /// catalog extension take part in the catalog, nested folders are left alone.
    async fn read_picked(folder: bool, input: &web::HtmlInputElement) -> Option<PathBuf> {
        let list = input.files()?;
        if !folder {
            // Without `webkitdirectory` the relative path is empty: the name of
            // the file itself is the path to open.
            let file = list.get(0)?;
            let path = PathBuf::from(file.name());
            let text = read_text(&file).await?;
            fs::write(&path, &text).ok()?;
            return Some(path);
        }

        let mut picked = Vec::new();
        for index in 0..list.length() {
            let Some(file) = list.get(index) else {
                continue;
            };
            // The folder picker ignores `accept` and hands over every file it
            // meets, so the filter of `Store::load_dir` is repeated here.
            let relative = relative_path(&file);
            let own = top_level_file(&relative)
                .is_some_and(|name| Format::from_path(Path::new(name)).is_some());
            if !own {
                continue;
            }
            let Some(text) = read_text(&file).await else {
                continue;
            };
            picked.push((relative, text));
        }

        let dir = PathBuf::from(
            picked
                .first()
                .map_or(FALLBACK_DIR, |(relative, _)| top_folder(relative)),
        );
        fs::create_dir_all(&dir).ok()?;
        for (relative, text) in &picked {
            fs::write(&dir.join(last_segment(relative)), text).ok()?;
        }
        Some(dir)
    }

    /// Text of a picked file.
    async fn read_text(file: &web::File) -> Option<String> {
        // A file is read through its `Blob` half, which owns `text()`.
        let blob: &web::Blob = file.unchecked_ref();
        JsFuture::from(blob.text()).await.ok()?.as_string()
    }

    /// Path of a picked file inside the picked folder.
    ///
    /// The browser keeps it in the non-standard `webkitRelativePath` field, which
    /// web-sys does not bind.
    fn relative_path(file: &web::File) -> String {
        Reflect::get(file.as_ref(), &JsValue::from_str("webkitRelativePath"))
            .ok()
            .and_then(|value| value.as_string())
            .unwrap_or_default()
    }

    /// Folder a picked file belongs to, `FALLBACK_DIR` when the path is hidden.
    fn top_folder(relative: &str) -> &str {
        relative
            .split_once('/')
            .map_or(FALLBACK_DIR, |(dir, _)| dir)
    }

    /// Name of the file inside the picked folder, `None` for a nested one.
    fn top_level_file(relative: &str) -> Option<&str> {
        match relative.split_once('/') {
            Some((_, name)) if !name.contains('/') => Some(name),
            Some(_) => None,
            None => Some(relative),
        }
    }

    /// Name of the file itself, without the folders around it.
    fn last_segment(relative: &str) -> &str {
        relative.rsplit_once('/').map_or(relative, |(_, name)| name)
    }

    /// Saves the catalog into the session store, as the desktop does, and hands
    /// every written file to the browser.
    fn save(format: Format, app: Rc<RefCell<App>>) {
        // A combined format is one file; the others are a folder of language files.
        let path = PathBuf::from(if format.is_combined() {
            format!("{SAVE_NAME}.{}", format.extension())
        } else {
            SAVE_NAME.to_string()
        });
        // An earlier save may have left languages that are gone by now: only the
        // files of this save are downloaded.
        clear(&path);
        apply(&app, NativeAction::Save(format), Some(path.clone()));
        // The store wrote exactly what a desktop save writes: that is what the
        // browser gets, wherever it puts the download.
        for (name, text) in written_files(&path) {
            if let Err(err) = download(&name, &text) {
                report(&err);
            }
        }
    }

    /// Files the store holds at the path: the file itself or a folder of them.
    fn store_files(path: &Path) -> Vec<PathBuf> {
        let paths = if fs::is_dir(path) {
            fs::read_dir(path).unwrap_or_default()
        } else {
            vec![path.to_path_buf()]
        };
        paths.into_iter().filter(|path| fs::is_file(path)).collect()
    }

    /// Empties the path of the session store before it is written again.
    fn clear(path: &Path) {
        for file in store_files(path) {
            let _ = fs::remove_file(&file);
        }
    }

    /// Files the last save put into the session store.
    fn written_files(path: &Path) -> Vec<(String, String)> {
        store_files(path)
            .into_iter()
            .filter_map(|path| {
                let name = path.file_name()?.to_str()?.to_string();
                let text = fs::read_to_string(&path).ok()?;
                Some((name, text))
            })
            .collect()
    }

    /// Hands the text to the browser as a file download.
    fn download(name: &str, text: &str) -> Result<(), JsValue> {
        let parts = Array::new();
        parts.push(&JsValue::from_str(text));
        let options = web::BlobPropertyBag::new();
        options.set_type("text/plain;charset=utf-8");
        let blob = web::Blob::new_with_str_sequence_and_options(&parts, &options)?;
        let url = web::Url::create_object_url_with_blob(&blob)?;

        let document = document()?;
        let anchor: web::HtmlAnchorElement = document.create_element("a")?.dyn_into()?;
        element(&anchor).set_attribute("href", &url)?;
        element(&anchor).set_attribute("download", name)?;
        // A link outside the document starts no download in some browsers.
        document
            .body()
            .ok_or_else(|| JsValue::from_str("the page has no body"))?
            .append_child(&anchor)?;
        html(&anchor).click();
        element(&anchor).remove();

        // The text stays in memory until the URL is released, after the download
        // had the time to start.
        let released = url;
        let callback = Closure::once_into_js(move || {
            let _ = web::Url::revoke_object_url(&released);
        });
        window()?.set_timeout_with_callback_and_timeout_and_arguments_0(
            callback.unchecked_ref(),
            RELEASE_DELAY_MS,
        )?;
        Ok(())
    }

    /// Applies the chosen path to the editor.
    ///
    /// Applying a result may request the next dialog (e.g. save before open),
    /// which is started right away.
    fn apply(app: &Rc<RefCell<App>>, action: NativeAction, path: Option<PathBuf>) {
        let next = {
            let Ok(mut app) = app.try_borrow_mut() else {
                return;
            };
            app::apply_dialog_result(&mut app, action, path);
            app.native.take()
        };
        if let Some(action) = next {
            pick(action, Rc::clone(app));
        }
    }

    /// The DOM element behind a castable browser object.
    fn element<T: JsCast>(node: &T) -> &web::Element {
        node.unchecked_ref()
    }

    /// The event target behind a castable browser object.
    fn target_of<T: JsCast>(node: &T) -> &web::EventTarget {
        node.unchecked_ref()
    }

    /// The HTML element behind a castable browser object.
    fn html<T: JsCast>(node: &T) -> &web::HtmlElement {
        node.unchecked_ref()
    }

    fn document() -> Result<web::Document, JsValue> {
        window()?
            .document()
            .ok_or_else(|| JsValue::from_str("the page has no document"))
    }

    fn window() -> Result<web::Window, JsValue> {
        web::window().ok_or_else(|| JsValue::from_str("the page has no window"))
    }

    /// Reports a failure without stopping the page: the console keeps the details.
    fn report(err: &JsValue) {
        web::console::error_1(&JsValue::from_str(&format!("trtui: dialog: {err:?}")));
    }
}

pub use platform::pick;
