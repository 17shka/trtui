**Project Context**
Project: Cross-platform TUI localization editor (Desktop & Web/WASM)

**Code Style & General Rules**

* Write clean idiomatic Rust code
* Concise comments that clearly convey the essence, included only where necessary and strictly in English
* Keep Cargo.toml dependencies minimal and do not enable unused crate features
* Before adding a function or implementing logic, ensure it is not already implemented in the imported crates
* Ensure all code passes cargo clippy without warnings

**Error Handling**

* Avoid unwrap and expect, always propagate errors using ?
* Do not panic or unwrap in TUI mode, display errors in a UI popup instead of crashing the terminal

**TUI Architecture**

* Separate UI rendering logic from application state and state mutations
* Split large view and update functions into smaller widget-specific components for readability
* Map raw keyboard events to a logical Action enum before processing
* Avoid unnecessary clone() calls, use references for read-only state during rendering

**WASM & Cross-Platform Rules**

* Use cfg(target_arch="wasm32") macros to isolate platform-specific code
* Use crossterm backend for desktop builds and ratzilla backend for web WASM builds
* Do not use std::thread or blocking std::time operations as they will break the WASM build
* In web builds use AsyncFileDialog from rfd and process it using wasm_bindgen_futures::spawn_local without blocking the main thread
* In desktop builds use the standard synchronous rfd FileDialog
