use anyhow::Result;
use vm::jvm::{AwtEvent, AwtHost, AwtImageSource, AwtListener, AwtObject, AwtRect, AwtSize};

pub struct ConsoleAwt;

impl AwtHost for ConsoleAwt {
    fn component_size(&mut self, _: AwtObject) -> Result<AwtSize> {
        let size = AwtSize {
            width: 512,
            height: 320,
        };
        log::info!(
            "[AWT] java/awt/Component.getSize() -> {}x{}",
            size.width,
            size.height
        );
        Ok(size)
    }

    fn document_base(&mut self, _: AwtObject) -> Result<Option<String>> {
        log::info!("[AWT] java/applet/Applet.getDocumentBase()");
        Ok(Some("file:///".into()))
    }

    fn event(&mut self, event: AwtEvent<'_>) -> Result<()> {
        match event {
            AwtEvent::ShowDocument { url } => {
                log::info!("[AWT] java/applet/AppletContext.showDocument({url:?})");
            }
            AwtEvent::CreateImage {
                source: AwtImageSource::File { filename, .. },
                ..
            } => {
                log::info!(
                    "[AWT] java/applet/Applet.getImage({})",
                    filename.unwrap_or("<null>")
                );
            }
            AwtEvent::CreateImage {
                source: AwtImageSource::Blank(size),
                ..
            } => {
                log::info!(
                    "[AWT] java/awt/Component.createImage({}x{})",
                    size.width,
                    size.height
                );
            }
            AwtEvent::CreateImage {
                source: AwtImageSource::Argb { size, .. },
                ..
            } => {
                log::info!(
                    "[AWT] java/awt/Component.createImage({}x{} ARGB)",
                    size.width,
                    size.height
                );
            }
            AwtEvent::GetGraphics { .. } => log::info!("[AWT] java/awt/Image.getGraphics()"),
            AwtEvent::SetColor { rgb: [r, g, b], .. } => {
                log::info!("[AWT] java/awt/Graphics.setColor({r}, {g}, {b})");
            }
            AwtEvent::FillRect { rect, .. } => log::info!(
                "[AWT] java/awt/Graphics.fillRect({}, {}, {}, {})",
                rect.x,
                rect.y,
                rect.size.width,
                rect.size.height,
            ),
            AwtEvent::FillOval { rect, .. } => log::info!(
                "[AWT] java/awt/Graphics.fillOval({}, {}, {}, {})",
                rect.x,
                rect.y,
                rect.size.width,
                rect.size.height,
            ),
            AwtEvent::Polygon { points, fill, .. } => log::info!(
                "[AWT] java/awt/Graphics.{}Polygon({} points)",
                if fill { "fill" } else { "draw" },
                points.len() / 2,
            ),
            AwtEvent::CopyArea { source, dx, dy, .. } => log::info!(
                "[AWT] java/awt/Graphics.copyArea({}, {}, {}, {}, {dx}, {dy})",
                source.x,
                source.y,
                source.size.width,
                source.size.height
            ),
            AwtEvent::DrawString { text, x, y, .. } => {
                log::info!("[AWT] java/awt/Graphics.drawString({text:?}, {x}, {y})");
            }
            AwtEvent::AddListener { kind, .. } => {
                let method = match kind {
                    AwtListener::Key => "addKeyListener",
                    AwtListener::Mouse => "addMouseListener",
                };
                log::info!("[AWT] java/awt/Component.{method}()");
            }
            AwtEvent::TrackImage { id, .. } => {
                log::info!("[AWT] java/awt/MediaTracker.addImage(id={id})")
            }
            AwtEvent::WaitForImages { id, .. } => {
                log::info!("[AWT] java/awt/MediaTracker.waitForID({id})")
            }
            AwtEvent::Repaint { .. } => log::info!("[AWT] java/awt/Component.repaint()V"),
        }
        Ok(())
    }

    fn draw_image(
        &mut self,
        _: AwtObject,
        image: Option<AwtObject>,
        x: i32,
        y: i32,
    ) -> Result<bool> {
        log::info!("[AWT] java/awt/Graphics.drawImage(x={x}, y={y})");
        Ok(image.is_some())
    }

    fn grab_pixels(&mut self, _: AwtObject, rect: AwtRect) -> Result<Option<Vec<u32>>> {
        log::info!("[AWT] java/awt/image/PixelGrabber.grabPixels() -> blank image");
        Ok(Some(vec![0; rect.size.pixel_count()?]))
    }
}
