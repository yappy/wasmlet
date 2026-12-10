use anyhow::{Result, anyhow};
use vm::jvm::{AwtEvent, AwtHost, AwtImageSource, AwtListener, AwtObject, AwtRect, AwtSize};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const AWT_CALLBACKS: &str = r#"
/** Synchronous callbacks with per-VM object IDs. Queue repaint work until the VM yields. */
export interface AwtCallbacks {
    getWidth(component: number): number;
    getHeight(component: number): number;
    getDocumentBase(applet: number): string | undefined;
    showDocument?(url: string | undefined): void;
    loadImage(image: number, base: string | undefined, filename: string | undefined): void;
    createImage(image: number, width: number, height: number): void;
    /** A copy of the image pixels, packed as 0xAARRGGBB. */
    createArgbImage(image: number, width: number, height: number, pixels: Uint32Array): void;
    getGraphics(graphics: number, image: number): void;
    /** Release resources keyed by these IDs before the VM reuses them. */
    releaseObjects?(objects: Uint32Array): void;
    drawImage(graphics: number, image: number | undefined, x: number, y: number): boolean;
    setColor(graphics: number, r: number, g: number, b: number): void;
    fillRect(graphics: number, x: number, y: number, width: number, height: number): void;
    fillOval(graphics: number, x: number, y: number, width: number, height: number): void;
    polygon(graphics: number, points: Int32Array, fill: boolean): void;
    copyArea?(graphics: number, x: number, y: number, width: number, height: number, dx: number, dy: number): void;
    drawString?(graphics: number, text: string, x: number, y: number, fontName: string, style: number, size: number): void;
    addKeyListener(component: number, listener: number): void;
    addMouseListener(component: number, listener: number): void;
    trackImage(tracker: number, image: number | undefined, id: number): void;
    waitForImages(tracker: number, id: number): void;
    repaint(component: number): void;
    /** Return a packed ARGB rectangle when the image data is ready. */
    grabPixels(image: number, x: number, y: number, width: number, height: number): Uint32Array | undefined;
}
"#;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "AwtCallbacks")]
    pub type AwtCallbacks;

    #[wasm_bindgen(method, structural, catch, js_name = getWidth)]
    fn width(this: &AwtCallbacks, component: u32) -> Result<i32, JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = getHeight)]
    fn height(this: &AwtCallbacks, component: u32) -> Result<i32, JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = getDocumentBase)]
    fn document_base(this: &AwtCallbacks, applet: u32) -> Result<Option<String>, JsValue>;
    #[wasm_bindgen(method, getter, structural, js_name = showDocument)]
    fn show_document_callback(this: &AwtCallbacks) -> JsValue;
    #[wasm_bindgen(method, structural, catch, js_name = showDocument)]
    fn show_document(this: &AwtCallbacks, url: Option<String>) -> Result<(), JsValue>;
    #[wasm_bindgen(method, getter, structural, js_name = releaseObjects)]
    fn release_objects_callback(this: &AwtCallbacks) -> JsValue;
    #[wasm_bindgen(method, structural, catch, js_name = releaseObjects)]
    fn release_objects(this: &AwtCallbacks, objects: Vec<u32>) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = loadImage)]
    fn load_image(
        this: &AwtCallbacks,
        image: u32,
        base: Option<String>,
        filename: Option<String>,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = createImage)]
    fn create_image(
        this: &AwtCallbacks,
        image: u32,
        width: i32,
        height: i32,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = createArgbImage)]
    fn create_argb_image(
        this: &AwtCallbacks,
        image: u32,
        width: i32,
        height: i32,
        pixels: Vec<u32>,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = getGraphics)]
    fn graphics(this: &AwtCallbacks, graphics: u32, image: u32) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = drawImage)]
    fn draw_image(
        this: &AwtCallbacks,
        graphics: u32,
        image: Option<u32>,
        x: i32,
        y: i32,
    ) -> Result<bool, JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = setColor)]
    fn set_color(this: &AwtCallbacks, graphics: u32, r: u8, g: u8, b: u8) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = fillRect)]
    fn fill_rect(
        this: &AwtCallbacks,
        graphics: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = fillOval)]
    fn fill_oval(
        this: &AwtCallbacks,
        graphics: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch)]
    fn polygon(
        this: &AwtCallbacks,
        graphics: u32,
        points: Vec<i32>,
        fill: bool,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, getter, structural, js_name = copyArea)]
    fn copy_area_callback(this: &AwtCallbacks) -> JsValue;
    #[wasm_bindgen(method, structural, catch, js_name = copyArea)]
    fn copy_area(
        this: &AwtCallbacks,
        graphics: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        dx: i32,
        dy: i32,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, getter, structural, js_name = drawString)]
    fn draw_string_callback(this: &AwtCallbacks) -> JsValue;
    #[wasm_bindgen(method, structural, catch, js_name = drawString)]
    fn draw_string(
        this: &AwtCallbacks,
        graphics: u32,
        text: &str,
        x: i32,
        y: i32,
        font_name: &str,
        style: i32,
        size: i32,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = addKeyListener)]
    fn add_key_listener(this: &AwtCallbacks, component: u32, listener: u32) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = addMouseListener)]
    fn add_mouse_listener(
        this: &AwtCallbacks,
        component: u32,
        listener: u32,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = trackImage)]
    fn track_image(
        this: &AwtCallbacks,
        tracker: u32,
        image: Option<u32>,
        id: i32,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = waitForImages)]
    fn wait_for_images(this: &AwtCallbacks, tracker: u32, id: i32) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch)]
    fn repaint(this: &AwtCallbacks, component: u32) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch, js_name = grabPixels)]
    fn grab_pixels(
        this: &AwtCallbacks,
        image: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> Result<Option<Vec<u32>>, JsValue>;
}

pub(super) struct BrowserAwt(pub AwtCallbacks);

impl AwtHost for BrowserAwt {
    #[cfg(target_arch = "wasm32")]
    fn release_objects(&mut self, objects: &[u32]) {
        if self.0.release_objects_callback().is_function()
            && let Err(error) = self.0.release_objects(objects.to_vec())
        {
            log::warn!("AWT resource cleanup failed: {}", callback_error(error));
        }
    }

    fn component_size(&mut self, component: AwtObject) -> Result<AwtSize> {
        Ok(AwtSize {
            width: self.0.width(component.id()).map_err(callback_error)?,
            height: self.0.height(component.id()).map_err(callback_error)?,
        })
    }

    fn document_base(&mut self, applet: AwtObject) -> Result<Option<String>> {
        self.0.document_base(applet.id()).map_err(callback_error)
    }

    fn event(&mut self, event: AwtEvent<'_>) -> Result<()> {
        let callbacks = &self.0;
        match event {
            AwtEvent::ShowDocument { url } => {
                let callback = callbacks.show_document_callback();
                if callback.is_null() || callback.is_undefined() {
                    Ok(())
                } else {
                    callbacks.show_document(url.map(str::to_owned))
                }
            }
            AwtEvent::CreateImage { image, source } => match source {
                AwtImageSource::File { base, filename } => callbacks.load_image(
                    image.id(),
                    base.map(str::to_owned),
                    filename.map(str::to_owned),
                ),
                AwtImageSource::Blank(size) => {
                    callbacks.create_image(image.id(), size.width, size.height)
                }
                AwtImageSource::Argb { size, pixels } => callbacks.create_argb_image(
                    image.id(),
                    size.width,
                    size.height,
                    pixels.to_vec(),
                ),
            },
            AwtEvent::GetGraphics { graphics, image } => {
                callbacks.graphics(graphics.id(), image.id())
            }
            AwtEvent::SetColor {
                graphics,
                rgb: [r, g, b],
            } => callbacks.set_color(graphics.id(), r, g, b),
            AwtEvent::FillRect { graphics, rect } => callbacks.fill_rect(
                graphics.id(),
                rect.x,
                rect.y,
                rect.size.width,
                rect.size.height,
            ),
            AwtEvent::FillOval { graphics, rect } => callbacks.fill_oval(
                graphics.id(),
                rect.x,
                rect.y,
                rect.size.width,
                rect.size.height,
            ),
            AwtEvent::Polygon {
                graphics,
                points,
                fill,
            } => callbacks.polygon(graphics.id(), points, fill),
            AwtEvent::CopyArea {
                graphics,
                source,
                dx,
                dy,
            } => {
                let callback = callbacks.copy_area_callback();
                if callback.is_null() || callback.is_undefined() {
                    Ok(())
                } else {
                    callbacks.copy_area(
                        graphics.id(),
                        source.x,
                        source.y,
                        source.size.width,
                        source.size.height,
                        dx,
                        dy,
                    )
                }
            }
            AwtEvent::DrawString {
                graphics,
                text,
                x,
                y,
                font_name,
                style,
                size,
            } => {
                let callback = callbacks.draw_string_callback();
                if callback.is_null() || callback.is_undefined() {
                    Ok(())
                } else {
                    callbacks.draw_string(graphics.id(), text, x, y, font_name, style, size)
                }
            }
            AwtEvent::AddListener {
                component,
                kind,
                listener,
            } => match kind {
                AwtListener::Key => callbacks.add_key_listener(component.id(), listener.id()),
                AwtListener::Mouse => callbacks.add_mouse_listener(component.id(), listener.id()),
            },
            AwtEvent::TrackImage { tracker, image, id } => {
                callbacks.track_image(tracker.id(), image.map(AwtObject::id), id)
            }
            AwtEvent::WaitForImages { tracker, id } => callbacks.wait_for_images(tracker.id(), id),
            AwtEvent::Repaint { component } => callbacks.repaint(component.id()),
        }
        .map_err(callback_error)
    }

    fn draw_image(
        &mut self,
        graphics: AwtObject,
        image: Option<AwtObject>,
        x: i32,
        y: i32,
    ) -> Result<bool> {
        self.0
            .draw_image(graphics.id(), image.map(AwtObject::id), x, y)
            .map_err(callback_error)
    }

    fn grab_pixels(&mut self, image: AwtObject, rect: AwtRect) -> Result<Option<Vec<u32>>> {
        self.0
            .grab_pixels(
                image.id(),
                rect.x,
                rect.y,
                rect.size.width,
                rect.size.height,
            )
            .map_err(callback_error)
    }
}

fn callback_error(error: JsValue) -> anyhow::Error {
    anyhow!("AWT callback failed: {error:?}")
}
