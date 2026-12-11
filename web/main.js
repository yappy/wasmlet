import { createAwtHost, decodeMasaoImages } from "./awt.js";
import { bindAppletInput } from "./input.js";

const status = document.querySelector("#status");
const display = document.querySelector("#display");
const displayArea = document.querySelector("#display-area");
const displayScale = document.querySelector("#display-scale");
const displayScaleValue = document.querySelector("#display-scale-value");
const displayFullscreen = document.querySelector("#display-fullscreen");
const logLevel = new URLSearchParams(window.location.search).get("log")?.toLowerCase();

function updateDisplayScale() {
    const scale = displayScale.valueAsNumber;
    display.style.setProperty("--display-width", `${display.width * scale}px`);
    displayScaleValue.value = `${scale.toFixed(1)}×`;
}

displayScale.addEventListener("input", updateDisplayScale);
updateDisplayScale();

if (document.fullscreenEnabled && displayArea.requestFullscreen) {
    displayFullscreen.hidden = false;
    displayFullscreen.addEventListener("click", async () => {
        try {
            await displayArea.requestFullscreen();
            display.focus({ preventScroll: true });
        } catch (error) {
            status.textContent = "Could not enter fullscreen.";
            logError(error);
        }
    });
}

function logAwt(callbacks) {
  if (logLevel !== undefined && logLevel !== "debug" && logLevel !== "trace") {
    return callbacks;
  }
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

function logError(error) {
  if (logLevel !== "off") {
    console.error(error);
  }
}

try {
  const { default: init, Vm, setLogLevel, masaoImageNames, getMasaoImage, getBuildVersion } =
    await import("./pkg/rsmasao.js");
  await init();
  const version = `Version: ${getBuildVersion()}`;
  document.querySelector("#build-version").textContent = version;
  console.log(version);
  if (logLevel !== undefined) {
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
    const { vm, input } = applet;
    applet = undefined;
    input.abort();
    try {
      vm.stopApplet(performance.now());
    } catch (error) {
      logError(error);
    }
    try {
      vm.destroyApplet(performance.now());
    } catch (error) {
      logError(error);
    } finally {
      vm.free();
    }
  }

  function failApplet(error) {
    stopApplet();
    status.textContent = `The applet failed. ${error.message}`;
    logError(error);
  }

  function forwardInput(listeners, dispatch, ...args) {
    if (listeners.length === 0) {
      return;
    }
    try {
      const now = performance.now();
      listeners.forEach((listener) => dispatch(listener, ...args, now));
      clearTimeout(timer);
      timer = setTimeout(tick, 0);
    } catch (error) {
      failApplet(error);
    }
  }

  function tick() {
    try {
      const { vm, host, graphics, mouseEvents } = applet;
      const now = performance.now();
      const delay = vm.tick(now);
      if (applet.repaintRequested) {
        applet.repaintRequested = false;
        vm.paintApplet(graphics, now);
        // The applet polls the button once per game update. Give it one update
        // between mouse transitions, even when both arrive in the same frame.
        const mouseEvent = mouseEvents.shift();
        if (mouseEvent !== undefined) {
          for (const listener of host.mouseListeners) {
            vm.dispatchMouseEvent(listener, ...mouseEvent, now);
          }
        }
      }
      if (delay !== undefined) {
        timer = setTimeout(tick, delay);
      }
    } catch (error) {
      failApplet(error);
    }
  }

  function startApplet() {
    const vm = new Vm();
    const input = new AbortController();
    const running = {
      vm, input, host: undefined, graphics: undefined, mouseEvents: [], repaintRequested: false,
    };
    try {
      const host = createAwtHost(display, images, () => {
        running.repaintRequested = true;
      });
      running.host = host;
      vm.setAwtHost(logAwt(host.callbacks));
      vm.loadMasaoClasses();
      running.graphics = vm.createGraphics();
      host.setScreenGraphics(running.graphics);
      vm.initApplet(performance.now());
      applet = running;
      vm.startApplet(performance.now());
      const dispatchKey = vm.dispatchKeyEvent.bind(vm);
      bindAppletInput(
        display,
        (...args) => forwardInput(host.keyListeners, dispatchKey, ...args),
        (...args) => running.mouseEvents.push(args),
        input.signal,
      );
      timer = setTimeout(tick, 0);
      status.textContent = "Click the game display or Tab to it to use the keyboard.";
    } catch (error) {
      if (applet === undefined) {
        vm.free();
      } else {
        stopApplet();
      }
      status.textContent = `Startup failed. Check the build and reload the page. ${error.message}`;
      logError(error);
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
  logError(error);
}
