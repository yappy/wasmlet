const status = document.querySelector("#status");

try {
  const { default: init, Vm, setLogLevel } = await import("./pkg/rsmasao.js");
  await init();
  const logLevel = new URLSearchParams(window.location.search).get("log");
  if (logLevel !== null) {
    setLogLevel(logLevel);
  }

  const vm = new Vm();
  try {
    vm.loadMasaoClasses();
  } finally {
    vm.free();
  }

  status.textContent = "The Java VM loaded the Masao Construction classes.";
} catch (error) {
  status.textContent = `Startup failed. Check the build and reload the page. ${error.message}`;
  console.error(error);
}
