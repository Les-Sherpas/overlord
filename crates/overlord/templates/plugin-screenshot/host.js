// A stand-in for the dock's host (web/src/features/plugins/PluginFrame.tsx): it frames one screen the way the dock
// does, answers `ready` with `init`, and answers every `call` with the value `--answers` gives its operation, else an
// empty value, or permission_denied. With `--live`, `config.switch` is a `theme` frame posted a second after `init`,
// as the dock posts one when the user switches theme: the screen redraws in it without a reload.
(async () => {
  const base = location.pathname.replace(/[^/]*$/, "");
  const report = (kind, message) =>
    fetch(`${base}report`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ kind, message }),
    }).catch(() => {});
  const config = await (await fetch(`${base}config.json`)).json();
  const frame = document.getElementById("frame");
  document.documentElement.style.background = config.init.theme.colours.card;

  const reply = (message) => frame.contentWindow.postMessage(message, "*");
  const result = (id, outcome) => reply({ v: 1, kind: "result", id, ...outcome });
  const emptyValue = (op) => (op.endsWith(".list") ? [] : null);

  window.addEventListener("message", (event) => {
    const message = event.data;
    if (event.source !== frame.contentWindow || typeof message !== "object" || message === null) {
      return;
    }
    if (message.kind === "screenshot-error") {
      report("frame", String(message.message));
      return;
    }
    if (message.token !== config.loadToken) {
      return;
    }
    if (message.kind === "ready") {
      report("ready", "");
      reply(config.init);
      if (config.switch !== null) {
        setTimeout(() => {
          document.documentElement.style.background = config.switch.theme.colours.card;
          reply(config.switch);
        }, 1000);
      }
    } else if (message.kind === "call") {
      const needed = config.operations[message.op];
      if (needed === undefined) {
        result(message.id, {
          ok: false,
          error: { code: "invalid_params", message: `${message.op} is not an operation of contract 1` },
        });
      } else if (needed !== null && !config.init.grants.includes(needed)) {
        result(message.id, {
          ok: false,
          error: {
            code: "permission_denied",
            message: `${message.op} needs the ${needed} permission, which was not allowed.`,
          },
        });
      } else {
        const given = config.answers[message.op];
        result(message.id, { ok: true, value: given === undefined ? emptyValue(message.op) : given });
      }
    } else if (message.kind === "action" || message.kind === "subscribe" || message.kind === "follow") {
      result(message.id, { ok: true, value: null });
    }
  });

  frame.src = config.frame;
})();
