# wasmlet

[![CI](https://github.com/yappy/wasmlet/actions/workflows/ci.yml/badge.svg)](https://github.com/yappy/wasmlet/actions/workflows/ci.yml)

The Rust workspace is in `rust/`.

| Package | Purpose |
| --- | --- |
| `vm` | Java bytecode interpreter library |
| `testrun` | Command-line runner for the original `MasaoConstruction` applet |
| `rsmasao` | Browser-facing `cdylib` that exposes VM creation, class loading, applet lifecycle, and AWT host registration through `wasm-bindgen` |

From the repository root, enter the workspace to run the Rust tests and launch the applet.

```sh
cd rust
cargo test --workspace --locked
cargo run --locked -p testrun
```

The runner logs applet lifecycle events, AWT calls, and the `Hello` sample's messages to stderr at the `info` level by default. Set `RUST_LOG=debug` to include VM class parsing diagnostics.

The applet uses a 512×320 dummy display and blank images, and waits at the title screen without input. The runner exits automatically five seconds after the applet's `start()` callback returns. To run the `Hello` sample, use `cargo run --locked -p testrun -- --hello one two`.

The runner uses the original applet parameters from `res/param/mc2/1.toml` by default. To select another game from 1 through 15, use `cargo run --locked -p testrun -- --game 10`, for example.

Rust hosts install an `AwtHost` with `vm::jvm::load_awt` after loading the core classes. Browser hosts pass an `AwtCallbacks` object to `Vm.setAwtHost` once per VM. The callbacks are synchronous, so load browser assets in advance and queue repaint work for after the VM yields. Browser hosts pass a monotonic timestamp in milliseconds to the lifecycle methods and `Vm.tick`. The tick returns the delay before the next call or `undefined` when the VM is idle.

## Browser

With Rust installed via `rustup`, install `wasm-pack` once with `cargo install wasm-pack --locked`. Build and serve the browser page from the repository root.

```sh
./build-web.sh debug
./serve-web.sh debug
```

Use `release` in both commands for a release build. Each build copies `web/` into `dist/<profile>/` and generates the JavaScript bindings and Wasm in its `pkg/` subdirectory. The Wasm binary embeds the `res/jclass/mc2/` classes and the five GIFs from `original/mc2/` that the applet can request.

Run `./clean-web.sh` to clean the Rust workspace and remove `dist/` for both profiles.

Open `http://127.0.0.1:8000/`. The page decodes the embedded GIFs before calling the applet's `init()` and `start()` with the game 1 parameters. The AWT host logs calls to the console, supplies image pixels to the VM, and renders to a 512×320 canvas. When the page is hidden by navigation, it calls `stop()` and `destroy()`. Returning through the browser's back-forward cache starts a fresh instance.

The display starts at its original size. Toggle **Enlarge display (up to 2×)** to scale the display to the available width, up to 1024×640, with sharp pixel edges. The applet continues running at 512×320 while you switch modes.

Click the game display or focus it with Tab to use the keyboard. The browser forwards presses and releases for the arrow keys, Space, letters A–Z, digits, and the primary mouse button. Mouse coordinates use the applet's 512×320 pixel grid at either display size.

For a custom JavaScript host, pass the listener ID from `addKeyListener` to `vm.dispatchKeyEvent(listener, pressed, keyCode, keyChar, nowMs)`. Use AWT key codes and a UTF-16 code unit for `keyChar`, with `0xffff` for keys without a character. Pass the ID from `addMouseListener` to `vm.dispatchMouseEvent(listener, pressed, x, y, nowMs)`. Dispatch outside the synchronous AWT callbacks and use the same monotonic clock as `vm.tick`.

The `log` URL parameter sets the level for both VM and JavaScript console logs. Supported levels are `off`, `error`, `warn`, `info`, `debug`, and `trace`. The browser logs AWT callbacks at `debug` or `trace`, and keeps error messages visible on the page at every level. Without the parameter, the browser logs AWT callbacks and the VM defaults to `debug` for debug builds and `info` for release builds. Custom JavaScript hosts can call `setLogLevel("debug")` to set the VM level after initializing the Wasm module.

## Wasm library

Build the Wasm library from the same workspace.

```sh
rustup target add wasm32-unknown-unknown
cargo build --locked -p rsmasao --target wasm32-unknown-unknown
```

The Wasm build writes `rust/target/wasm32-unknown-unknown/debug/rsmasao.wasm`.
To generate browser-ready JavaScript and Wasm in `rust/rsmasao/pkg/`, run this from `rust/`.

```sh
wasm-pack build rsmasao --target web --dev -- --locked
```
