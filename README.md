# wasmlet

The Rust workspace is in `rust/`.

| Package | Purpose |
| --- | --- |
| `vm` | Java bytecode interpreter library |
| `testrun` | Command-line runner for the original `MasaoConstruction` applet |
| `rsmasao` | Browser-facing `cdylib` that exposes VM creation and class loading through `wasm-bindgen` |

From the repository root, enter the workspace to run the Rust tests and launch the applet.

```sh
cd rust
cargo test --workspace --locked
cargo run --locked -p testrun
```

The runner logs AWT calls to the terminal. It uses a 512×320 dummy display and blank images, and the applet waits at the title screen without input. The runner exits automatically five seconds after the applet's `start()` callback returns. To run the `Hello` sample, use `cargo run --locked -p testrun -- --hello one two`.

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
