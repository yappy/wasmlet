# wasmlet

The Rust workspace is in `rust/`.

| Package | Purpose |
| --- | --- |
| `vm` | Java bytecode interpreter library |
| `testrun` | Command-line runner for the original `MasaoConstruction` applet |
| `rsmasao` | Browser-facing `cdylib` that exposes VM creation, class loading, and AWT host registration through `wasm-bindgen` |

From the repository root, enter the workspace to run the Rust tests and launch the applet.

```sh
cd rust
cargo test --workspace --locked
cargo run --locked -p testrun
```

The runner logs AWT calls to the terminal. It uses a 512×320 dummy display and blank images, and the applet waits at the title screen without input. The runner exits automatically five seconds after the applet's `start()` callback returns. To run the `Hello` sample, use `cargo run --locked -p testrun -- --hello one two`.

The runner uses the original applet parameters from `res/param/mc2/1.toml` by default. To select another game from 1 through 15, use `cargo run --locked -p testrun -- --game 10`, for example.

Rust hosts install an `AwtHost` with `vm::jvm::load_awt` after loading the core classes. Browser hosts pass an `AwtCallbacks` object to `Vm.setAwtHost` once per VM. The callbacks are synchronous, so load browser assets in advance and queue repaint work for after the VM yields. The browser API currently exposes VM creation, class loading, and callback registration.

## Browser

With Rust installed via `rustup`, install `wasm-pack` once with `cargo install wasm-pack --locked`. Build and serve the browser page from the repository root.

```sh
./build-web.sh
./serve-web.sh
```

Open `http://127.0.0.1:8000/`. The page verifies that the browser can initialize the Wasm VM and load `MasaoConstruction.class`. The script puts the generated JavaScript, Wasm and class file in `web/pkg/`, so the HTTP server only needs to serve `web/`.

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
