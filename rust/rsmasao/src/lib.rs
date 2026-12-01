mod awt;

use awt::{AwtCallbacks, BrowserAwt};
use vm::jvm::{JVM, stdlib_load_core};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct Vm {
    jvm: JVM,
}

#[wasm_bindgen]
impl Vm {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        let mut jvm = JVM::new();
        stdlib_load_core(&mut jvm);
        Self { jvm }
    }

    /// Install the browser callbacks before running the applet.
    #[wasm_bindgen(js_name = setAwtHost)]
    pub fn set_awt_host(&mut self, callbacks: AwtCallbacks) -> Result<(), JsError> {
        vm::jvm::load_awt(&mut self.jvm, BrowserAwt(callbacks))
            .map_err(|error| JsError::new(&format!("{error:#}")))
    }

    #[wasm_bindgen(js_name = loadClass)]
    pub fn load_class(&mut self, bytes: &[u8]) -> Result<(), JsError> {
        self.jvm
            .load_class(bytes)
            .map_err(|error| JsError::new(&format!("{error:#}")))
    }
}
