// The kit (`_overlord/plugin-bridge.js`) runs before this deferred script and defines `window.overlordPlugin`.
const plugin = window.overlordPlugin;
const text = (id, value) => {
  document.getElementById(id).textContent = value;
};
const primary = () => getComputedStyle(document.documentElement).getPropertyValue("--primary").trim();

plugin.ready.then((init) => {
  text("workspace", init.plugin.workspace.name);
  text("scheme", init.theme.scheme);
  text("primary", primary());
  plugin.setBadge(3, "reference notes");
});
plugin.onTheme((theme) => {
  text("scheme", theme.scheme);
  text("primary", primary());
});

// The checks of the sandbox, run by hand in a browser (design decision D22): each says what the page saw.
const checks = {
  "fetch to /api/plugins": () =>
    fetch("/api/plugins").then(
      () => "reached (not expected)",
      (error) => `refused (${error.name})`,
    ),
  "document.cookie": () => {
    try {
      return document.cookie === "" ? "empty" : "not empty (not expected)";
    } catch (error) {
      return `threw (${error.name})`;
    }
  },
  "window.open": () => {
    const opened = window.open("about:blank");
    if (opened === null) {
      return "inert (returned null)";
    }
    opened.close();
    return "opened (not expected)";
  },
  "parent.document": () => {
    try {
      return parent.document === undefined ? "undefined" : "reachable (not expected)";
    } catch (error) {
      return `threw (${error.name})`;
    }
  },
};

async function run() {
  const list = document.getElementById("probes");
  list.replaceChildren();
  for (const [name, check] of Object.entries(checks)) {
    const item = document.createElement("li");
    const label = document.createElement("span");
    const result = document.createElement("span");
    label.textContent = name;
    result.textContent = await check();
    item.append(label, result);
    list.append(item);
  }
}

document.getElementById("again").addEventListener("click", run);
run();
