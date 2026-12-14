import { createAwtHost, decodeMasaoImages } from "./awt.js";
import { bindAppletInput } from "./input.js";

const status = document.querySelector("#status");
const display = document.querySelector("#display");
const displayArea = document.querySelector("#display-area");
const displayScale = document.querySelector("#display-scale");
const displayScaleValue = document.querySelector("#display-scale-value");
const displayFullscreen = document.querySelector("#display-fullscreen");
const stageEditor = document.querySelector("#stage-editor");
const stageSample = document.querySelector("#stage-sample");
const stageParameters = document.querySelector("#stage-parameters");
const stageStatus = document.querySelector("#stage-status");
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
  const {
    default: init, Vm, setLogLevel, masaoImageNames, getMasaoImage, getBuildVersion,
    masaoGameCount, getMasaoParameters,
  } = await import("./pkg/rsmasao.js");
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
  let activeParameters = getMasaoParameters(1);

  function disposeApplet({ vm, input }) {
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

  function stopApplet() {
    clearTimeout(timer);
    if (applet !== undefined) {
      const running = applet;
      applet = undefined;
      disposeApplet(running);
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

  function startApplet(parameters, errorStatus = status) {
    // Keep the current applet running until the replacement has started.
    const input = new AbortController();
    let vm;
    let running;
    let initialized = false;
    try {
      vm = new Vm();
      running = { vm, input, mouseEvents: [], repaintRequested: false };
      const host = createAwtHost(display, images, () => {
        running.repaintRequested = true;
      });
      running.host = host;
      vm.setAwtHost(logAwt(host.callbacks));
      vm.loadMasaoClasses();
      running.graphics = vm.createGraphics();
      host.setScreenGraphics(running.graphics);
      vm.initAppletWithParameters(performance.now(), parameters);
      initialized = true;
      vm.startApplet(performance.now());
      const dispatchKey = vm.dispatchKeyEvent.bind(vm);
      bindAppletInput(
        display,
        (...args) => forwardInput(host.keyListeners, dispatchKey, ...args),
        (...args) => running.mouseEvents.push(args),
        input.signal,
      );
    } catch (error) {
      if (initialized) {
        disposeApplet(running);
      } else {
        vm?.free();
      }
      errorStatus.textContent = `Could not start the game. ${error.message}`;
      logError(error);
      return false;
    }
    stopApplet();
    display.getContext("2d").clearRect(0, 0, display.width, display.height);
    applet = running;
    activeParameters = parameters;
    timer = setTimeout(tick, 0);
    status.textContent = "Click the game display or Tab to it to use the keyboard.";
    return true;
  }

  const gameCount = masaoGameCount();
  for (let game = 1; game <= gameCount; game++) {
    stageSample.add(new Option(`Game ${game}`, String(game)));
  }
  stageParameters.value = activeParameters;
  document.querySelector("#stage-load").addEventListener("click", () => {
    stageParameters.value = getMasaoParameters(Number(stageSample.value));
    stageParameters.scrollTop = 0;
    stageParameters.scrollLeft = 0;
    stageStatus.textContent = "";
  });
  stageEditor.addEventListener("submit", (event) => {
    event.preventDefault();
    stageStatus.textContent = "";
    if (startApplet(stageParameters.value, stageStatus)) {
      display.focus();
    }
  });
  stageEditor.querySelector("fieldset").disabled = false;

  window.addEventListener("pagehide", stopApplet);
  window.addEventListener("pageshow", (event) => {
    if (event.persisted) {
      startApplet(activeParameters);
    }
  });
  startApplet(activeParameters);
} catch (error) {
  status.textContent = `Startup failed. Check the build and reload the page. ${error.message}`;
  logError(error);
}
