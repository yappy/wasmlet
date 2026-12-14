mod awt;

use anyhow::Context;
use awt::{AwtCallbacks, BrowserAwt};
use std::collections::HashMap;
use std::time::Duration;
use vm::jvm::{JVM, RunStatus, ThreadId, stdlib_load_core};
use wasm_bindgen::prelude::*;

#[path = "../../fixtures/applet_parameters.rs"]
mod applet_parameters;

#[allow(dead_code)]
#[path = "../../fixtures/class_files.rs"]
mod class_files;

#[path = "../../fixtures/images.rs"]
mod images;

const TICK_BUDGET: usize = 10_000;

/// Return the version and build details embedded at build time.
#[wasm_bindgen(js_name = getBuildVersion)]
pub fn get_build_version() -> String {
    let mut details = Vec::new();
    if let Some(date) = vm::GIT_COMMIT_DATE {
        details.push(format!("commit: {date}"));
    }
    if let Some(version) = option_env!("WASM_PACK_VERSION").filter(|version| !version.is_empty()) {
        details.push(version.to_owned());
    }
    if details.is_empty() {
        return vm::GIT_VERSION.to_owned();
    }
    format!("{} ({})", vm::GIT_VERSION, details.join(", "))
}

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

/// List the filenames available to the applet's AWT host.
#[wasm_bindgen(js_name = masaoImageNames)]
pub fn masao_image_names() -> Vec<String> {
    images::MC2_IMAGES
        .iter()
        .map(|(name, _)| (*name).into())
        .collect()
}

/// Copy the encoded image bytes to JavaScript for browser decoding.
#[wasm_bindgen(js_name = getMasaoImage)]
pub fn get_masao_image(name: &str) -> Option<Vec<u8>> {
    images::MC2_IMAGES
        .iter()
        .find(|(filename, _)| *filename == name)
        .map(|(_, bytes)| bytes.to_vec())
}

/// Number of embedded Masao parameter sets, numbered from 1.
#[wasm_bindgen(js_name = masaoGameCount)]
pub fn masao_game_count() -> usize {
    applet_parameters::MC2_GAME_COUNT
}

/// Return the original TOML for one embedded Masao game.
#[wasm_bindgen(js_name = getMasaoParameters)]
pub fn get_masao_parameters(game: usize) -> Result<String, JsError> {
    applet_parameters::mc2_source(game)
        .map(str::to_owned)
        .map_err(js_error)
}

#[wasm_bindgen]
pub struct Vm {
    jvm: JVM,
    applet: Option<u32>,
}

impl Default for Vm {
    fn default() -> Self {
        let mut jvm = JVM::new();
        stdlib_load_core(&mut jvm);
        Self { jvm, applet: None }
    }
}

#[wasm_bindgen]
impl Vm {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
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

    /// Construct the Masao applet with the default game and run its init callback.
    #[wasm_bindgen(js_name = initApplet)]
    pub fn init_applet(&mut self, now_ms: f64) -> Result<(), JsError> {
        let parameters = applet_parameters::load_mc2(1).map_err(js_error)?;
        self.initialize_applet(now_ms, parameters).map_err(js_error)
    }

    /// Construct the Masao applet with a TOML table of string-valued parameters.
    #[wasm_bindgen(js_name = initAppletWithParameters)]
    pub fn init_applet_with_parameters(
        &mut self,
        now_ms: f64,
        source: &str,
    ) -> Result<(), JsError> {
        let parameters = toml::from_str(source)
            .context("Invalid stage parameter TOML")
            .map_err(js_error)?;
        self.initialize_applet(now_ms, parameters).map_err(js_error)
    }

    #[wasm_bindgen(js_name = startApplet)]
    pub fn start_applet(&mut self, now_ms: f64) -> Result<(), JsError> {
        self.applet_callback("start()V", &[], now_ms)
    }

    #[wasm_bindgen(js_name = stopApplet)]
    pub fn stop_applet(&mut self, now_ms: f64) -> Result<(), JsError> {
        self.applet_callback("stop()V", &[], now_ms)
    }

    #[wasm_bindgen(js_name = destroyApplet)]
    pub fn destroy_applet(&mut self, now_ms: f64) -> Result<(), JsError> {
        self.applet_callback("destroy()V", &[], now_ms)?;
        if let Some(applet) = self.applet.take() {
            self.jvm.release_reference(applet);
        }
        Ok(())
    }

    /// Allocate a Graphics object that the host can associate with its display.
    #[wasm_bindgen(js_name = createGraphics)]
    pub fn create_graphics(&mut self) -> Result<u32, JsError> {
        self.jvm
            .new_awt_graphics()
            .map(|graphics| graphics.id())
            .map_err(js_error)
    }

    /// Release the host's Graphics handle allocated by createGraphics.
    #[wasm_bindgen(js_name = releaseGraphics)]
    pub fn release_graphics(&mut self, graphics: u32) {
        self.jvm.release_reference(graphics);
    }

    /// Paint into the host's Graphics object after a repaint request.
    #[wasm_bindgen(js_name = paintApplet)]
    pub fn paint_applet(&mut self, graphics: u32, now_ms: f64) -> Result<(), JsError> {
        self.applet_callback("paint(Ljava/awt/Graphics;)V", &[graphics], now_ms)
    }

    /// Deliver a key press or release to an ID received by addKeyListener.
    /// key_char is a UTF-16 code unit, or 0xffff for keys without a character.
    #[wasm_bindgen(js_name = dispatchKeyEvent)]
    pub fn dispatch_key_event(
        &mut self,
        listener: u32,
        pressed: bool,
        key_code: i32,
        key_char: u16,
        now_ms: f64,
    ) -> Result<(), JsError> {
        (|| {
            let now = browser_time(now_ms)?;
            let callback = self
                .jvm
                .queue_awt_key_event(listener, pressed, key_code, key_char)?;
            self.run_callback(callback, now)
        })()
        .context("dispatching AWT key event")
        .map_err(js_error)
    }

    /// Deliver a mouse press or release to an ID received by addMouseListener.
    #[wasm_bindgen(js_name = dispatchMouseEvent)]
    pub fn dispatch_mouse_event(
        &mut self,
        listener: u32,
        pressed: bool,
        x: i32,
        y: i32,
        now_ms: f64,
    ) -> Result<(), JsError> {
        (|| {
            let now = browser_time(now_ms)?;
            let callback = self.jvm.queue_awt_mouse_event(listener, pressed, x, y)?;
            self.run_callback(callback, now)
        })()
        .context("dispatching AWT mouse event")
        .map_err(js_error)
    }

    /// Advance one Java thread. Return the delay in milliseconds before the next tick.
    pub fn tick(&mut self, now_ms: f64) -> Result<Option<f64>, JsError> {
        let now = browser_time(now_ms).map_err(js_error)?;
        match self.jvm.tick(|| now, TICK_BUDGET) {
            RunStatus::Ready => Ok(Some(0.0)),
            RunStatus::WaitingUntil(deadline) => {
                Ok(Some(deadline.saturating_sub(now).as_secs_f64() * 1_000.0))
            }
            RunStatus::Finished(_, result) => result.map(|_| Some(0.0)).map_err(js_error),
            RunStatus::Idle => Ok(None),
            RunStatus::Blocked => Err(JsError::new("all Java threads are blocked")),
        }
    }
}

impl Vm {
    fn initialize_applet(
        &mut self,
        now_ms: f64,
        parameters: HashMap<String, String>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(self.applet.is_none(), "the applet is already initialized");
        let now = browser_time(now_ms)?;
        for (name, value) in parameters {
            self.jvm.set_applet_parameter(&name, &value);
        }
        let (applet, constructor) = self.jvm.construct("MasaoConstruction", "()V", &[])?;
        self.jvm.retain_reference(applet)?;
        let initialized = self
            .run_callback(constructor, now)
            .context("MasaoConstruction.<init>")
            .and_then(|()| self.call_applet(applet, "init()V", &[], now));
        if let Err(error) = initialized {
            self.jvm.release_reference(applet);
            return Err(error);
        }
        self.applet = Some(applet);
        Ok(())
    }

    fn applet_callback(
        &mut self,
        signature: &str,
        args: &[u32],
        now_ms: f64,
    ) -> Result<(), JsError> {
        let applet = self
            .applet
            .ok_or_else(|| JsError::new("the applet is not initialized"))?;
        let now = browser_time(now_ms).map_err(js_error)?;
        self.call_applet(applet, signature, args, now)
            .map_err(js_error)
    }

    fn call_applet(
        &mut self,
        applet: u32,
        signature: &str,
        args: &[u32],
        now: Duration,
    ) -> anyhow::Result<()> {
        (|| {
            let callback = self.jvm.invoke_instance(applet, signature, args, true)?;
            self.run_callback(callback, now)
        })()
        .with_context(|| format!("MasaoConstruction.{signature}"))
    }

    // The embedded applet's lifecycle, paint, and input callbacks complete without waiting.
    fn run_callback(&mut self, callback: ThreadId, now: Duration) -> anyhow::Result<()> {
        loop {
            match self.jvm.tick(|| now, TICK_BUDGET) {
                RunStatus::Ready => {}
                RunStatus::Finished(thread, result) if thread == callback => {
                    return result.map(drop);
                }
                RunStatus::Finished(_, result) => {
                    result?;
                }
                status => anyhow::bail!("Java callback did not finish: {status:?}"),
            }
        }
    }
}

fn browser_time(now_ms: f64) -> anyhow::Result<Duration> {
    Duration::try_from_secs_f64(now_ms / 1_000.0).context("invalid browser timestamp")
}

fn js_error(error: anyhow::Error) -> JsError {
    JsError::new(&format!("{error:#}"))
}
