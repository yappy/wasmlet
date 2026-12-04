import { createAwtHost, decodeMasaoImages } from "./awt.js";

const status = document.querySelector("#status");
const display = document.querySelector("#display");

function logAwt(callbacks) {
  return Object.fromEntries(
    Object.entries(callbacks).map(([name, callback]) => [
      name,
      (...args) => {
        console.debug(`[AWT] ${name}`, ...args);
        return callback(...args);
      },
    ]),
  );
}

try {
  const { default: init, Vm, setLogLevel, masaoImageNames, getMasaoImage } =
    await import("./pkg/rsmasao.js");
  await init();
  const logLevel = new URLSearchParams(window.location.search).get("log");
  if (logLevel !== null) {
    setLogLevel(logLevel);
  }
  status.textContent = "Decoding the Masao Construction images…";
  const images = await decodeMasaoImages(masaoImageNames(), getMasaoImage);

  let applet;
  let timer;

  function stopApplet() {
    clearTimeout(timer);
    if (applet === undefined) {
      return;
    }
    const { vm } = applet;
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
      const { vm, graphics } = applet;
      const delay = vm.tick(performance.now());
      if (applet.repaintRequested) {
        applet.repaintRequested = false;
        vm.paintApplet(graphics, performance.now());
      }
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
    const running = { vm, graphics: undefined, repaintRequested: false };
    try {
      const host = createAwtHost(display, images, () => {
        running.repaintRequested = true;
      });
      vm.setAwtHost(logAwt(host.callbacks));
      vm.loadMasaoClasses();
      running.graphics = vm.createGraphics();
      host.setScreenGraphics(running.graphics);
      vm.initApplet(performance.now());
      applet = running;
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
