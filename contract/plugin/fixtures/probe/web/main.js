// The kit (`_overlord/plugin-bridge.js`) runs before this deferred script and defines `window.overlordPlugin`.
const plugin = window.overlordPlugin;
const show = (id, text) => {
  document.getElementById(id).textContent = text;
};
const failed = (error) => `${error.code}: ${error.message}`;

async function probe(id, op) {
  try {
    const value = await plugin.call(op, {});
    show(id, `ok: ${JSON.stringify(value, null, 2)}`);
  } catch (error) {
    show(id, failed(error));
  }
}

async function readSettings() {
  try {
    const { values } = await plugin.call("settings.get", {});
    show("settings", JSON.stringify(values));
  } catch (error) {
    show("settings", failed(error));
  }
}

async function storage() {
  try {
    await plugin.call("storage.set", { key: "probe/opened", value: { at: Date.now() } });
    const { value } = await plugin.call("storage.get", { key: "probe/opened" });
    show("storage", `ok: ${JSON.stringify(value)}`);
  } catch (error) {
    show("storage", failed(error));
  }
}

let heard = 0;
plugin.onChanged((topics) => {
  heard += 1;
  show("heard", `change ${heard}: ${topics.join(", ")}`);
  if (topics.includes("plugin")) {
    readSettings();
  }
});

plugin.ready.then(async () => {
  probe("sessions", "sessions.list");
  probe("tickets", "tickets.list");
  try {
    await plugin.subscribe(["sessions", "plugin"]);
    show("subscribe-ok", "ok");
  } catch (error) {
    show("subscribe-ok", failed(error));
  }
  try {
    await plugin.subscribe(["sessions", "plugin", "artifacts"]);
    show("subscribe-denied", "ok (unexpected)");
  } catch (error) {
    show("subscribe-denied", failed(error));
  }
  await plugin.subscribe(["sessions", "plugin"]);
  await storage();
  await readSettings();
});
