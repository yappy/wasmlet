# wasmlet

The Rust workspace is in `rust/`.

| Package | Purpose |
| --- | --- |
| `vm` | Java bytecode interpreter library |
| `testrun` | Command-line executable that runs the `Hello` sample |
| `rsmasao` | Browser-facing `cdylib` that exposes VM creation and class loading through `wasm-bindgen` |

From the repository root, enter the workspace to run the Rust tests, run the sample, or build the Wasm library.

```sh
cd rust
cargo test --workspace --locked
cargo run --locked -p testrun -- one two
rustup target add wasm32-unknown-unknown
cargo build --locked -p rsmasao --target wasm32-unknown-unknown
```

The Wasm build writes `rust/target/wasm32-unknown-unknown/debug/rsmasao.wasm`.
To generate browser-ready JavaScript and Wasm in `rust/rsmasao/pkg/`, run this from `rust/`.

```sh
wasm-pack build rsmasao --target web --dev -- --locked
```
