// Loaded first in the framed screen: the host cannot read a sandboxed frame's console, so what goes wrong in it is
// posted to the host, which reports it.
(() => {
  const send = (message) => parent.postMessage({ kind: "screenshot-error", message: String(message) }, "*");
  addEventListener(
    "error",
    (event) => {
      const target = event.target;
      if (target && target !== window && (target.src || target.href)) {
        send(`failed to load ${target.src || target.href}`);
      } else {
        send(`${event.message}${event.filename ? ` (${event.filename}:${event.lineno})` : ""}`);
      }
    },
    true,
  );
  addEventListener("unhandledrejection", (event) => {
    send(`unhandled rejection: ${event.reason && event.reason.message ? event.reason.message : event.reason}`);
  });
  const original = console.error;
  console.error = (...args) => {
    send(`console.error: ${args.join(" ")}`);
    original.apply(console, args);
  };
})();
