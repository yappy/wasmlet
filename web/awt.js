export async function decodeMasaoImages(names, getImage) {
  const images = await Promise.all(names.map(async (name) => {
    try {
      const gif = new Blob([getImage(name)], { type: "image/gif" });
      return [name, await createImageBitmap(gif)];
    } catch (error) {
      throw new Error(`Could not decode ${name}. ${error.message}`, { cause: error });
    }
  }));
  return new Map(images);
}

const awtFontFamilies = new Map([
  ["dialog", "sans-serif"],
  ["dialoginput", "monospace"],
  ["monospaced", "monospace"],
  ["sansserif", "sans-serif"],
  ["serif", "serif"],
]);

function createCanvas(width, height) {
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  return canvas;
}

export function createAwtHost(display, decodedImages, requestRepaint) {
  const images = new Map();
  const graphics = new Map();
  let keyListeners = [];
  let mouseListeners = [];
  const readback = createCanvas(0, 0);
  const readbackContext = readback.getContext("2d", { willReadFrequently: true });

  function setGraphics(id, canvas) {
    graphics.set(id, { context: canvas.getContext("2d"), color: "#000" });
  }

  const callbacks = {
    getWidth: () => display.width,
    getHeight: () => display.height,
    getDocumentBase: () => document.baseURI,
    showDocument(url) {
      window.alert(url ? `Legacy applet link\n\n${url}` : "Legacy applet link");
    },
    loadImage(id, _base, filename) {
      const image = decodedImages.get(filename);
      if (image === undefined) {
        throw new Error(`No embedded image named ${filename}.`);
      }
      images.set(id, image);
    },
    createImage(id, width, height) {
      images.set(id, createCanvas(width, height));
    },
    createArgbImage(id, width, height, pixels) {
      const canvas = createCanvas(width, height);
      if (width > 0 && height > 0) {
        const context = canvas.getContext("2d");
        const imageData = context.createImageData(width, height);
        const rgba = imageData.data;
        for (let i = 0; i < pixels.length; i++) {
          const argb = pixels[i];
          rgba[i * 4] = (argb >>> 16) & 0xff;
          rgba[i * 4 + 1] = (argb >>> 8) & 0xff;
          rgba[i * 4 + 2] = argb & 0xff;
          rgba[i * 4 + 3] = argb >>> 24;
        }
        context.putImageData(imageData, 0, 0);
      }
      images.set(id, canvas);
    },
    getGraphics(id, image) {
      setGraphics(id, images.get(image));
    },
    releaseObjects(ids) {
      const released = new Set(ids);
      for (const id of released) {
        images.delete(id);
        graphics.delete(id);
      }
      keyListeners = keyListeners.filter(({ component }) => !released.has(component));
      mouseListeners = mouseListeners.filter(({ component }) => !released.has(component));
    },
    drawImage(id, image, x, y) {
      const source = images.get(image);
      if (source === undefined) {
        return false;
      }
      if (source.width > 0 && source.height > 0) {
        graphics.get(id).context.drawImage(source, x, y);
      }
      return true;
    },
    setColor(id, r, g, b) {
      graphics.get(id).color = `rgb(${r}, ${g}, ${b})`;
    },
    fillRect(id, x, y, width, height) {
      const { context, color } = graphics.get(id);
      context.fillStyle = color;
      context.fillRect(x, y, width, height);
    },
    fillOval(id, x, y, width, height) {
      if (width <= 0 || height <= 0) {
        return;
      }
      const { context, color } = graphics.get(id);
      context.fillStyle = color;
      context.beginPath();
      context.ellipse(x + width / 2, y + height / 2, width / 2, height / 2, 0, 0, 2 * Math.PI);
      context.fill();
    },
    polygon(id, points, fill) {
      const { context, color } = graphics.get(id);
      if (points.length < 4) {
        return;
      }
      context.beginPath();
      context.moveTo(points[0], points[1]);
      for (let index = 2; index + 1 < points.length; index += 2) {
        context.lineTo(points[index], points[index + 1]);
      }
      if (fill) {
        context.closePath();
      }
      context.strokeStyle = color;
      context.fillStyle = color;
      if (fill) {
        context.fill();
      } else {
        context.stroke();
      }
    },
    copyArea(id, x, y, width, height, dx, dy) {
      const { context } = graphics.get(id);
      const { canvas } = context;
      // Clip in source coordinates so both the source and destination are on the canvas.
      const left = Math.max(x, 0, -dx);
      const top = Math.max(y, 0, -dy);
      const copyWidth = Math.min(x + width, canvas.width, canvas.width - dx) - left;
      const copyHeight = Math.min(y + height, canvas.height, canvas.height - dy) - top;
      if (copyWidth <= 0 || copyHeight <= 0) {
        return;
      }

      const targetX = left + dx;
      const targetY = top + dy;
      const target = new Path2D();
      target.rect(targetX, targetY, copyWidth, copyHeight);
      // A self-draw snapshots the overlapping source. Replace pixels only in the target.
      context.save();
      try {
        context.clip(target);
        context.globalCompositeOperation = "copy";
        context.drawImage(
          canvas, left, top, copyWidth, copyHeight, targetX, targetY, copyWidth, copyHeight,
        );
      } finally {
        context.restore();
      }
    },
    drawString(id, text, x, y, fontName, style, size) {
      if (size <= 0) {
        return;
      }
      const { context, color } = graphics.get(id);
      const family = awtFontFamilies.get(fontName.toLowerCase())
        ?? (fontName ? `${CSS.escape(fontName)}, sans-serif` : "sans-serif");
      const slant = style & 2 ? "italic" : "normal";
      const weight = style & 1 ? "bold" : "normal";
      context.font = `${slant} ${weight} ${size}px ${family}`;
      context.fillStyle = color;
      context.fillText(text, x, y);
    },
    addKeyListener(component, listener) {
      keyListeners.push({ component, listener });
    },
    addMouseListener(component, listener) {
      mouseListeners.push({ component, listener });
    },
    // loadImage only registers images that have already been decoded.
    trackImage() {},
    waitForImages() {},
    repaint: requestRepaint,
    grabPixels(id, x, y, width, height) {
      const source = images.get(id);
      if (source === undefined) {
        return undefined;
      }
      const pixels = new Uint32Array(width * height);
      if (pixels.length > 0 && source.width > 0 && source.height > 0) {
        readback.width = width;
        readback.height = height;
        readbackContext.drawImage(source, -x, -y);
        const { data } = readbackContext.getImageData(0, 0, width, height);
        for (let i = 0; i < pixels.length; i++) {
          const offset = i * 4;
          pixels[i] = (data[offset + 3] << 24) | (data[offset] << 16)
            | (data[offset + 1] << 8) | data[offset + 2];
        }
      }
      return pixels;
    },
  };

  return {
    callbacks,
    get keyListeners() { return keyListeners.map(({ listener }) => listener); },
    get mouseListeners() { return mouseListeners.map(({ listener }) => listener); },
    setScreenGraphics: (id) => setGraphics(id, display),
  };
}
