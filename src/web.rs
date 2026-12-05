//! The page owns the editor in a `Rc<RefCell<App>>`: the key callbacks mutate
//! it, the animation-frame callback renders it. The loop is written here
//! instead of using ratzilla's `draw_web`, so a failing frame is reported and
//! retried rather than aborting the page, and the rendering backend can be
//! switched from the editor itself without losing the document.

use std::cell::{Cell, RefCell};
use std::io;
use std::rc::Rc;

use ratzilla::backend::canvas::CanvasBackendOptions;
use ratzilla::backend::webgl2::{FontAtlasConfig, WebGl2BackendOptions};
use ratzilla::ratatui::Frame;
use ratzilla::ratatui::Terminal;
use ratzilla::ratatui::backend::Backend;
use ratzilla::ratatui::layout::{Alignment, Constraint};
use ratzilla::ratatui::style::{Color, Style};
use ratzilla::ratatui::widgets::Paragraph;
use ratzilla::web_sys as web;
use ratzilla::web_sys::wasm_bindgen::closure::Closure;
use ratzilla::web_sys::wasm_bindgen::{JsCast, JsValue};
use ratzilla::{CanvasBackend, DomBackend, WebEventHandler, WebGl2Backend};
use rust_i18n::t;
use wasm_bindgen_futures::{JsFuture, spawn_local};

use crate::app::App;
use crate::dialog;
use crate::i18n;
use crate::input::{KeyCode, KeyEvent, KeyModifiers};
use crate::ui;

/// The element the terminal is rendered into.
const ROOT_ID: &str = "app";
/// Font of the terminal grid; must match the CSS of the page.
const FONT_FAMILY: &str = "Fira Code";
/// Font size of the terminal grid in CSS pixels; must match the CSS of the page.
const FONT_SIZE_PX: f32 = 16.0;

/// Handle of the callback the browser calls on every animation frame.
type FrameCallback = Rc<RefCell<Option<Closure<dyn FnMut()>>>>;

/// Starts the editor on the page.
pub fn run() -> io::Result<()> {
    spawn_local(async move {
        wait_for_font().await;
        if let Err(err) = start() {
            show_failure(&err);
        }
    });
    Ok(())
}

/// Builds the editor and starts the render loop.
fn start() -> io::Result<()> {
    let (locales, ui_lang) = i18n::init();
    // Like the desktop build without a path argument, the page starts empty:
    // the interface languages only appear in the language switch menu.
    let app = Rc::new(RefCell::new(App::new(None, &[], locales, ui_lang)));

    let mut session = Session::new(app)?;
    session.focus();
    run_loop(session);
    Ok(())
}

/// Waits until the page font is loaded.
///
/// A cell is measured with the page font: waiting for it keeps the grid from
/// changing width the moment the webfont arrives, which would overflow the page.
async fn wait_for_font() {
    let Ok(document) = document() else {
        return;
    };
    let fonts = document.fonts();
    let spec = format!("{FONT_SIZE_PX}px \"{FONT_FAMILY}\"");
    let _ = JsFuture::from(fonts.load(&spec)).await;
    if let Ok(ready) = fonts.ready() {
        let _ = JsFuture::from(ready).await;
    }
}

/// Renders frames until the page goes away.
fn run_loop(mut session: Session) {
    let callback: FrameCallback = Rc::new(RefCell::new(None));
    let next = Rc::clone(&callback);
    *callback.borrow_mut() = Some(Closure::wrap(Box::new(move || {
        session.tick();
        request_frame(&next);
    }) as Box<dyn FnMut()>));
    request_frame(&callback);
}

/// Schedules the next animation frame; the loop stops if the page refuses.
fn request_frame(callback: &FrameCallback) {
    let Some(window) = web::window() else {
        return;
    };
    let callback = callback.borrow();
    let Some(callback) = callback.as_ref() else {
        return;
    };
    if let Err(err) = window.request_animation_frame(callback.as_ref().unchecked_ref()) {
        report_js("animation frame", &err);
    }
}

/// The editor and its terminal.
struct Session {
    app: Rc<RefCell<App>>,
    terminal: Box<dyn WebTerminal>,
    /// Raised by the resize listener, consumed by the next frame.
    resized: Rc<Cell<bool>>,
    /// Wheel delta collected by the listener, consumed once per frame.
    wheel: Rc<Cell<f64>>,
    /// Keeps the resize listener alive for the whole session.
    _resize_listener: ResizeListener,
    /// Keeps the wheel listener alive for the whole session.
    _wheel_listener: WheelListener,
}

impl Session {
    /// Builds the terminal of the preferred backend.
    fn new(app: Rc<RefCell<App>>) -> io::Result<Self> {
        let (kind, terminal) = create_terminal(BackendKind::WebGl2, &app)?;
        set_backend(&app, kind);

        let resized = Rc::new(Cell::new(false));
        let listener = ResizeListener::new(Rc::clone(&resized))?;
        let wheel = Rc::new(Cell::new(0.0));
        let wheel_listener = WheelListener::new(Rc::clone(&wheel))?;
        Ok(Self {
            app,
            terminal,
            resized,
            wheel,
            _resize_listener: listener,
            _wheel_listener: wheel_listener,
        })
    }

    /// Draws one frame, switching the backend when the editor asks for it.
    fn tick(&mut self) {
        let request = match self.app.try_borrow_mut() {
            Ok(mut app) => app.backend_request.take(),
            // The editor is busy in a callback: the next frame takes the request.
            Err(_) => None,
        };
        if let Some(kind) = request.as_deref().and_then(BackendKind::from_id) {
            self.switch(kind);
        }
        // The browser can drop the focus to the page body (a closed file dialog,
        // the address bar or fullscreen): without it the terminal hears no keys.
        if focus_dropped() {
            self.focus();
        }
        self.scroll_with_wheel();
        let resized = self.resized.replace(false);
        if let Err(err) = self.terminal.draw_frame(&self.app, resized) {
            report(&err);
        }
    }

    /// Moves the selection one row for wheel activity collected since the last
    /// frame.
    ///
    /// The desktop loop merges a whole batch of scroll events into a single step;
    /// doing the same here keeps one notch at one row, whatever the browser
    /// reports for it.
    fn scroll_with_wheel(&mut self) {
        let delta = self.wheel.replace(0.0);
        if delta == 0.0 {
            return;
        }
        // A positive delta scrolls down.
        let code = if delta > 0.0 {
            KeyCode::Down
        } else {
            KeyCode::Up
        };
        send_key(&self.app, KeyEvent::new(code, KeyModifiers::NONE));
    }

    /// Moves the keyboard focus to the terminal.
    fn focus(&mut self) {
        if let Err(err) = self.terminal.focus() {
            report(&err);
        }
    }

    /// Replaces the terminal with the requested backend.
    ///
    /// The page area is emptied while the new backend is built, so the previous
    /// one is rebuilt if the requested backends cannot start: the page never
    /// stays blank.
    fn switch(&mut self, kind: BackendKind) {
        match create_terminal(kind, &self.app) {
            Ok((kind, terminal)) => self.install(kind, terminal),
            Err(err) => {
                report(&err);
                let previous = self.current_backend();
                if let Ok(mut app) = self.app.try_borrow_mut() {
                    app.message = Some(t!("msg.backend_failed", name = kind.id()).to_string());
                }
                match create_terminal(previous, &self.app) {
                    Ok((kind, terminal)) => self.install(kind, terminal),
                    Err(err) => report(&err),
                }
            }
        }
    }

    /// Makes the built backend the one that draws the page.
    fn install(&mut self, kind: BackendKind, terminal: Box<dyn WebTerminal>) {
        self.terminal = terminal;
        set_backend(&self.app, kind);
        self.focus();
    }

    /// Backend that drew the page until the switch.
    fn current_backend(&self) -> BackendKind {
        self.app
            .try_borrow()
            .ok()
            .and_then(|app| BackendKind::from_id(&app.backend))
            .unwrap_or(BackendKind::WebGl2)
    }
}

/// Records the backend that draws the page, so the editor can show it in its menu.
fn set_backend(app: &Rc<RefCell<App>>, kind: BackendKind) {
    if let Ok(mut app) = app.try_borrow_mut() {
        app.backend = kind.id().to_string();
    }
}

/// Rendering backends offered by the editor.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BackendKind {
    WebGl2,
    Canvas,
    Dom,
}

impl BackendKind {
    /// All backends, in the order the editor menu lists them.
    const ALL: [Self; 3] = [Self::WebGl2, Self::Canvas, Self::Dom];

    /// Identifier the editor uses to name the backend.
    fn id(self) -> &'static str {
        match self {
            Self::WebGl2 => "webgl2",
            Self::Canvas => "canvas",
            Self::Dom => "dom",
        }
    }

    /// Backend of an identifier chosen in the editor menu.
    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// Backends to try, the preferred one first.
    fn chain(self) -> impl Iterator<Item = Self> {
        let fallbacks: &'static [Self] = match self {
            Self::WebGl2 => &[Self::Canvas, Self::Dom],
            Self::Canvas => &[Self::Dom],
            Self::Dom => &[],
        };
        std::iter::once(self).chain(fallbacks.iter().copied())
    }
}

/// A terminal that can draw the editor frame by frame.
trait WebTerminal {
    /// Draws the editor and returns what the backend reported.
    ///
    /// `resized` tells that the page has changed size since the last frame:
    /// backends that cannot follow the page have to be rebuilt.
    fn draw_frame(&mut self, app: &Rc<RefCell<App>>, resized: bool) -> io::Result<()>;

    /// Moves the keyboard focus to the element the backend listens on.
    fn focus(&self) -> io::Result<()>;
}

/// Builds the preferred backend, falling back to the simpler ones.
fn create_terminal(
    requested: BackendKind,
    app: &Rc<RefCell<App>>,
) -> io::Result<(BackendKind, Box<dyn WebTerminal>)> {
    let mut failure = None;
    for kind in requested.chain() {
        // A backend that failed to build may have left its element behind.
        clear_root();
        match build_terminal(kind, app) {
            Ok(terminal) => return Ok((kind, terminal)),
            Err(err) => failure = Some(err),
        }
    }
    Err(failure.unwrap_or_else(|| io::Error::other("no rendering backend")))
}

/// Builds one backend together with its terminal.
fn build_terminal(kind: BackendKind, app: &Rc<RefCell<App>>) -> io::Result<Box<dyn WebTerminal>> {
    match kind {
        BackendKind::WebGl2 => {
            let options = WebGl2BackendOptions::new()
                .grid_id(ROOT_ID)
                // The page CSS sizes the canvas, the atlas is built from the page font.
                .disable_auto_css_resize()
                .font_atlas_config(FontAtlasConfig::dynamic(
                    &[FONT_FAMILY, "monospace"],
                    FONT_SIZE_PX,
                ));
            let backend = WebGl2Backend::new_with_options(options).map_err(io::Error::from)?;
            Ok(Box::new(Screen::new(backend, app)?))
        }
        BackendKind::Canvas => Ok(Box::new(CanvasScreen::new(app)?)),
        BackendKind::Dom => {
            let backend = DomBackend::new_by_id(ROOT_ID).map_err(io::Error::from)?;
            Ok(Box::new(Screen::new(backend, app)?))
        }
    }
}

/// A ratatui terminal over a ratzilla backend with its key handler attached.
struct Screen<B: Backend> {
    terminal: Terminal<B>,
}

impl<B> Screen<B>
where
    B: Backend<Error = io::Error> + WebEventHandler,
{
    /// Wraps the backend and forwards the browser key presses to the editor.
    fn new(mut backend: B, app: &Rc<RefCell<App>>) -> io::Result<Self> {
        let target = Rc::clone(app);
        backend
            .on_key_event(move |event| on_key(&target, event))
            .map_err(io::Error::from)?;
        let terminal = Terminal::new(backend)?;
        Ok(Self { terminal })
    }
}

impl<B> WebTerminal for Screen<B>
where
    B: Backend<Error = io::Error> + WebEventHandler + 'static,
{
    fn draw_frame(&mut self, app: &Rc<RefCell<App>>, _resized: bool) -> io::Result<()> {
        self.terminal.draw(|frame| render(frame, app))?;
        Ok(())
    }

    fn focus(&self) -> io::Result<()> {
        focus_terminal()
    }
}

/// The canvas backend, which keeps the size the canvas was created with.
///
/// It has no resize handling of its own, so the canvas is recreated for the new
/// page size; the editor state is untouched by the swap.
struct CanvasScreen {
    screen: Screen<CanvasBackend>,
    /// Size in CSS pixels the canvas was created for.
    size: (u32, u32),
}

impl CanvasScreen {
    /// Creates a canvas that fills the page area.
    fn new(app: &Rc<RefCell<App>>) -> io::Result<Self> {
        let size = root_size()?;
        let screen = Screen::new(canvas_backend(size)?, app)?;
        Ok(Self { screen, size })
    }

    /// Replaces the canvas with one sized for the current page area.
    fn rebuild(&mut self, app: &Rc<RefCell<App>>) -> io::Result<()> {
        let size = root_size()?;
        // The new canvas lands next to the old one, which goes away only once
        // the new one is ready: a failed rebuild keeps the page drawn.
        let screen = Screen::new(canvas_backend(size)?, app)?;
        if let Ok(root) = root()
            && let Some(old) = root.first_element_child()
        {
            let _ = root.remove_child(&old);
        }
        self.screen = screen;
        self.size = size;
        if let Err(err) = self.screen.focus() {
            report(&err);
        }
        Ok(())
    }
}

impl WebTerminal for CanvasScreen {
    fn draw_frame(&mut self, app: &Rc<RefCell<App>>, resized: bool) -> io::Result<()> {
        if resized && root_size()? != self.size {
            self.rebuild(app)?;
        }
        self.screen.draw_frame(app, false)
    }

    fn focus(&self) -> io::Result<()> {
        self.screen.focus()
    }
}

/// The canvas backend for a page area of `size` CSS pixels.
fn canvas_backend(size: (u32, u32)) -> io::Result<CanvasBackend> {
    let options = CanvasBackendOptions::new().grid_id(ROOT_ID).size(size);
    CanvasBackend::new_with_options(options).map_err(io::Error::from)
}

/// Raises a flag on every page resize.
struct ResizeListener {
    /// Dropping the closure unregisters the listener.
    _callback: Closure<dyn FnMut(web::Event)>,
}

impl ResizeListener {
    /// Listens for page resizes and raises `flag`.
    fn new(flag: Rc<Cell<bool>>) -> io::Result<Self> {
        let window = web::window().ok_or_else(|| io::Error::other("the page has no window"))?;
        let callback = Closure::<dyn FnMut(web::Event)>::new(move |_: web::Event| flag.set(true));
        window
            .add_event_listener_with_callback("resize", callback.as_ref().unchecked_ref())
            .map_err(js_error)?;
        Ok(Self {
            _callback: callback,
        })
    }
}

/// Turns page wheel events into selection steps.
///
/// Ratzilla delivers only key presses, so the wheel is listened to on the page
/// area itself; the delta is collected here and applied once per frame.
struct WheelListener {
    /// Dropping the closure unregisters the listener.
    _callback: Closure<dyn FnMut(web::Event)>,
}

impl WheelListener {
    /// Accumulates the wheel delta of the page area into `pending`.
    fn new(pending: Rc<Cell<f64>>) -> io::Result<Self> {
        let root = root()?;
        let callback = Closure::<dyn FnMut(web::Event)>::new(move |event: web::Event| {
            let Ok(wheel) = event.dyn_into::<web::WheelEvent>() else {
                return;
            };
            wheel.prevent_default();
            // Only the sign matters: one row per frame, like a desktop batch.
            pending.set(pending.get() + wheel.delta_y());
        });
        root.add_event_listener_with_callback("wheel", callback.as_ref().unchecked_ref())
            .map_err(js_error)?;
        Ok(Self {
            _callback: callback,
        })
    }
}

/// Draws the editor, or the final screen after a quit.
fn render(frame: &mut Frame, app: &Rc<RefCell<App>>) {
    match app.try_borrow() {
        Ok(state) if state.quit => draw_finished(frame),
        Ok(state) => ui::draw(frame, &state),
        // The state is busy in a callback: the next frame draws it.
        Err(_) => {}
    }
}

/// Handles a browser key press and asks for a dialog the editor requested.
fn on_key(app: &Rc<RefCell<App>>, event: ratzilla::event::KeyEvent) {
    if let Some(key) = KeyEvent::from_web(event) {
        send_key(app, key);
    }
}

/// Passes a key press to the editor and asks for a dialog it requested.
fn send_key(app: &Rc<RefCell<App>>, key: KeyEvent) {
    let action = {
        let Ok(mut state) = app.try_borrow_mut() else {
            return;
        };
        state.handle_key(key);
        state.native.take()
    };
    if let Some(action) = action {
        dialog::pick(action, Rc::clone(app));
    }
}

/// Final screen: nothing is drawn after a quit, the page has to be reloaded.
fn draw_finished(frame: &mut Frame) {
    let row = frame
        .area()
        .centered(Constraint::Fill(1), Constraint::Length(1));
    let message = Paragraph::new(t!("msg.finished").to_string())
        .style(Style::default().fg(Color::DarkGray))
        .alignment(Alignment::Center);
    frame.render_widget(message, row);
}

/// Whether nothing on the page holds the keyboard focus.
///
/// The browser leaves the focus on `<body>` when a dialog closes or the page
/// enters and leaves fullscreen, which leaves the terminal deaf to key presses.
fn focus_dropped() -> bool {
    let Ok(document) = document() else {
        return false;
    };
    let Some(active) = document.active_element() else {
        return true;
    };
    let tag = active.tag_name();
    tag.eq_ignore_ascii_case("body") || tag.eq_ignore_ascii_case("html")
}

/// Moves the keyboard focus to the element the backend listens on: the canvas
/// of the drawing backends, the grid of the DOM one.
fn focus_terminal() -> io::Result<()> {
    let element = root()?
        .query_selector("canvas, [tabindex]")
        .map_err(js_error)?;
    let Some(element) = element.and_then(|element| element.dyn_into::<web::HtmlElement>().ok())
    else {
        return Ok(());
    };
    element.focus().map_err(js_error)
}

/// Removes whatever backend rendered into the page area.
fn clear_root() {
    if let Ok(root) = root() {
        root.set_inner_html("");
    }
}

/// Size of the page area in CSS pixels.
fn root_size() -> io::Result<(u32, u32)> {
    let root = root()?;
    let size = (root.client_width(), root.client_height());
    match size {
        (width, height) if width > 0 && height > 0 => Ok((width as u32, height as u32)),
        _ => Err(io::Error::other("the page area has no size")),
    }
}

/// The element the terminal is rendered into.
fn root() -> io::Result<web::Element> {
    document()?
        .get_element_by_id(ROOT_ID)
        .ok_or_else(|| io::Error::other(format!("the page has no #{ROOT_ID}")))
}

/// The page document.
fn document() -> io::Result<web::Document> {
    web::window()
        .and_then(|window| window.document())
        .ok_or_else(|| io::Error::other("the page has no document"))
}

/// Reports a failure without stopping the page: the console keeps the details.
fn report(err: &io::Error) {
    web::console::error_1(&JsValue::from_str(&format!("trtui: {err}")));
}

/// Reports a browser failure without stopping the page.
fn report_js(context: &str, err: &JsValue) {
    web::console::error_1(&JsValue::from_str(&format!("trtui: {context}: {err:?}")));
}

/// A browser value as an I/O error.
fn js_error(value: JsValue) -> io::Error {
    io::Error::other(format!("{value:?}"))
}

/// Shows a startup failure where the editor would be drawn.
fn show_failure(err: &io::Error) {
    report(err);
    if let Ok(root) = root() {
        let message = format!("{}: {err}", t!("msg.web_failed"));
        root.set_text_content(Some(&message));
    }
}
