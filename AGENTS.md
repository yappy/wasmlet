# Repository Guidelines

## Project Structure & Module Organization

- `rust/vm/` implements the Java bytecode interpreter and AWT host interface. `rust/testrun/` is the native command-line runner, and `rust/rsmasao/` exposes the VM and applet lifecycle to the browser through `wasm-bindgen`.
- `web/` contains the HTML, JavaScript entry point, and canvas-backed AWT host. The browser build generates its JavaScript bindings and Wasm in `web/pkg/`.
- `res/jclass/` holds Java class files, `res/param/` holds applet parameters as TOML, and `original/` holds the original applet pages and assets. Shared Rust fixtures live in `rust/fixtures/`.

## Build, Test, and Development Commands

From `rust/`:

- `cargo test --workspace --locked` runs the workspace tests using the checked-in lockfile.
- `cargo run --locked -p testrun -- --game 10` runs game 10 with a dummy display. Omit `--game 10` to use game 1.
- `cargo fmt --all -- --check` checks Rust formatting.

From the repository root:

- `cargo install wasm-pack --locked` installs the browser build tool. The build script uses `rustup` to install the Wasm target.
- `./build-web.sh` builds the debug browser package. Use `WEB_PROFILE=release ./build-web.sh` for a release build.
- `./serve-web.sh` serves the browser demo at `http://127.0.0.1:8000/` using Python 3.

## Coding Style & Naming Conventions

Follow `.editorconfig`. Use four spaces for code and two for Markdown indentation, UTF-8, LF line endings, and a final newline. Use `snake_case` for Rust functions and modules, and `UpperCamelCase` for types. Preserve Java-facing class and method names and the existing JavaScript API casing.

## Testing Guidelines

Use Rust's built-in `#[test]` framework. Keep focused unit tests near the code they cover and add interpreter execution cases to `rust/vm/src/jvm/jvm_impl/runtime_tests.rs`. Use descriptive test names that identify the behavior under test. For browser changes, build and serve the demo, then verify the affected behavior in a browser.

## Commit & Pull Request Guidelines

Recent commits use short, imperative subjects such as “Load and draw images.” In pull requests, summarize the behavior change, list verification steps, and link a related issue when available. Include a screenshot for visible browser changes.
