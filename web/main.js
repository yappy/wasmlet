const status = document.querySelector("#status");

try {
  const { default: init, Vm, setLogLevel } = await import("./pkg/rsmasao.js");
  await init();
  const logLevel = new URLSearchParams(window.location.search).get("log");
  if (logLevel !== null) {
    setLogLevel(logLevel);
  }

  const classUrl = new URL("./pkg/MasaoConstruction.class", import.meta.url);
  const response = await fetch(classUrl);
  if (!response.ok) {
    throw new Error(`MasaoConstruction.class returned HTTP ${response.status}`);
  }
  const bytes = new Uint8Array(await response.arrayBuffer());
  const vm = new Vm();
  try {
    vm.loadClass(bytes);
  } finally {
    vm.free();
  }

  status.textContent = "The Java VM loaded MasaoConstruction.class.";
} catch (error) {
  status.textContent = `Startup failed. Check the build and reload the page. ${error.message}`;
  console.error(error);
}
