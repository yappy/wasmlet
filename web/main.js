const status = document.querySelector("#status");

const awtCallbacks = {
  getWidth: () => 512,
  getHeight: () => 320,
  getDocumentBase: () => document.baseURI,
  loadImage() {},
  createImage() {},
  createArgbImage() {},
  getGraphics() {},
  drawImage: (_graphics, image) => image !== undefined,
  setColor() {},
  fillRect() {},
  addKeyListener() {},
  addMouseListener() {},
  trackImage() {},
  waitForImages() {},
  repaint() {},
  grabPixels: (_image, _x, _y, width, height) => new Uint32Array(width * height),
};

const loggingAwt = Object.fromEntries(
  Object.entries(awtCallbacks).map(([name, callback]) => [
    name,
    (...args) => {
      console.debug(`[AWT] ${name}`, ...args);
      return callback(...args);
    },
  ]),
);

try {
  const { default: init, Vm, setLogLevel } = await import("./pkg/rsmasao.js");
  await init();
  const logLevel = new URLSearchParams(window.location.search).get("log");
  if (logLevel !== null) {
    setLogLevel(logLevel);
  }

  let applet;
  let timer;

  function stopApplet() {
    clearTimeout(timer);
    if (applet === undefined) {
      return;
    }
    const vm = applet;
    applet = undefined;
    try {
      vm.stopApplet(performance.now());
    } catch (error) {
      console.error(error);
    }
    try {
      vm.destroyApplet(performance.now());
    } catch (error) {
      console.error(error);
    } finally {
      vm.free();
    }
  }

  function tick() {
    try {
      const delay = applet.tick(performance.now());
      if (delay !== undefined) {
        timer = setTimeout(tick, delay);
      }
    } catch (error) {
      stopApplet();
      status.textContent = `The applet failed. ${error.message}`;
      console.error(error);
    }
  }

  function startApplet() {
    const vm = new Vm();
    try {
      vm.setAwtHost(loggingAwt);
      vm.loadMasaoClasses();
      vm.initApplet(performance.now());
      applet = vm;
      vm.startApplet(performance.now());
      timer = setTimeout(tick, 0);
      status.textContent = "The Masao Construction applet started.";
    } catch (error) {
      if (applet === undefined) {
        vm.free();
      } else {
        stopApplet();
      }
      status.textContent = `Startup failed. Check the build and reload the page. ${error.message}`;
      console.error(error);
    }
  }

  window.addEventListener("pagehide", stopApplet);
  window.addEventListener("pageshow", (event) => {
    if (event.persisted) {
      startApplet();
    }
  });
  startApplet();
} catch (error) {
  status.textContent = `Startup failed. Check the build and reload the page. ${error.message}`;
  console.error(error);
}
