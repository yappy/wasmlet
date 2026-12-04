mod awt;

use awt::{AwtCallbacks, BrowserAwt};
use vm::jvm::{JVM, stdlib_load_core};
use wasm_bindgen::prelude::*;

#[allow(dead_code)]
#[path = "../../fixtures/class_files.rs"]
mod class_files;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
fn init_logging() -> Result<(), JsError> {
    let level = if cfg!(debug_assertions) {
        log::Level::Debug
    } else {
        log::Level::Info
    };
    console_log::init_with_level(level).map_err(|error| JsError::new(&error.to_string()))
}

/// Set the maximum level for logs sent to the JavaScript console.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = setLogLevel)]
pub fn set_log_level(level: &str) -> Result<(), JsError> {
    let level = level.parse().map_err(|_| {
        JsError::new("Expected a log level of off, error, warn, info, debug, or trace")
    })?;
    log::set_max_level(level);
    Ok(())
}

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

    #[wasm_bindgen(js_name = loadMasaoClasses)]
    pub fn load_masao_classes(&mut self) -> Result<(), JsError> {
        for bytes in class_files::MC_CLASS_FILES {
            self.load_class(bytes)?;
        }
        Ok(())
    }
}
