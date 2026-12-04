# Project Context

Cross-platform TUI localization editor targeting Desktop and Web/WASM.

## General & Code Style

- Write clean, idiomatic Rust code.
- Keep `Cargo.toml` dependencies minimal and avoid enabling unused crate features.
- Before implementing new functions or logic, verify that the functionality does not already exist in imported crates.
- Avoid code duplication: extract shared logic into helpers, functions, or macros; never duplicate identical computations across `if`/`else` branches.
- Extract magic numbers and constants (thresholds, timings, tolerances) into `const` declarations with a brief comment specifying units.
- Remove commented-out code instead of keeping it "for later" (rely on git history).
- Write comments strictly in English, keeping them concise and focused on the "why" rather than the "what". Do not comment self-explanatory code.

## Formatting & Imports

Use default `rustfmt` settings exclusively (do not add a custom `rustfmt.toml` or align code manually):

```sh
cargo fmt --all                 # apply formatting
cargo fmt --all -- --check      # verify formatting (must produce no output)

```

Code organization rules:

* Group `use` imports in the following order, separated by blank lines: `std` -> external crates -> `crate::` / `super::`.
* Expose public APIs via a module's `pub mod prelude` and keep internal helpers private.
* Extract complex type signatures into `type` aliases rather than suppressing `clippy::type_complexity`.
* Functions with many parameters are allowed where justified, but apply `#[allow(clippy::too_many_arguments)]` strictly on those specific functions.

## Linting

`clippy` is enforced with all warnings treated as errors (`-D warnings`). Suppressing lints without justification is forbidden; if `#[allow(...)]` is strictly necessary, add a brief comment explaining why.

```sh
cargo clippy --all-targets -- -D warnings

```

Target state: zero warnings across `--all-targets`. Common requirements:

* Eliminate `useless_conversion`, `clone_on_copy`, `needless_borrow`, `unnecessary_lazy_evaluations` (prefer `then_some`), and `manual_is_multiple_of`.
* Collapse nested `if` statements using let-chains (`if let .. && let ..`).
* Remove all unused imports, fields, and dead code.

## Error Handling

* Avoid `unwrap()` and `expect()`; always propagate errors using `?`.
* Never panic or unwrap in TUI mode. Display errors in a UI popup instead of crashing the terminal.

## TUI Architecture

* Separate UI rendering logic from application state and state mutations.
* Split large `view` and `update` functions into smaller, widget-specific components for readability.
* Map raw keyboard events to a logical `Action` enum before processing.
* Avoid unnecessary `.clone()` calls; pass references for read-only state during rendering.

## WASM & Cross-Platform Rules

* Use `#[cfg(target_arch = "wasm32")]` attributes to isolate platform-specific code.
* Use the `crossterm` backend for desktop builds and the `ratzilla` backend for web/WASM builds.
* Do not use `std::thread` or blocking `std::time` operations, as they break WASM builds.
* **File Dialogs:**
* Web/WASM: Use `rfd::AsyncFileDialog` and execute it via `wasm_bindgen_futures::spawn_local` without blocking the main thread.
* Desktop: Use the synchronous `rfd::FileDialog`.

## Verification & Testing

```sh
cargo test                     # run all unit tests
cargo check --all-targets      # fast compilation check
```

Before completing any task, run the following checks in order and ensure they succeed:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

If a check cannot be executed (e.g., due to missing network access or dependencies), report this explicitly rather than claiming it passed.

### Test rules

- Add a test only for behaviour that can break silently: parsing, round-trips, algorithms, state transitions, and fixed bugs.
- Do not test the behaviour of a crate: scrolling, selection clamping and widget rendering are covered by `ratatui`.
- Do not assert build-time constants — colours, labels, hints and exact interface strings are design and change with the locale files.
- Do not keep two tests for the same rule: merge the cases into one test with a loop.
- Keep one test per fixed bug; delete a test together with the code it guards.

## Documentation (`README.md`)

- Keep `README.md` strictly synchronized with the codebase: update it whenever CLI flags, keybindings, supported file formats, build commands, or major features change.
- Verify that all usage examples, commands, and configuration snippets in `README.md` remain accurate and runnable.
- Keep documentation concise, well-structured, and written strictly in English.
- Remove outdated feature descriptions or obsolete setup steps immediately.
