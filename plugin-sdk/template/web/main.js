// @ts-check
/** @typedef {import("@overlord/plugin-sdk").PluginHost} PluginHost */
/** @typedef {import("@overlord/plugin-sdk").KitWindow} KitWindow */

// A sandboxed page has only the kit's script, so this module imports nothing at runtime.
/**
 * Renders the workspace name and sets the tab's badge and subtitle.
 * @param {PluginHost} host
 * @param {{ querySelector(selector: string): { textContent: string | null } | null }} page
 */
export async function start(host, page) {
  const workspace = page.querySelector("#workspace");
  if (workspace === null) {
    throw new Error("index.html has no #workspace element");
  }
  workspace.textContent = host.plugin.workspace.name;
  await host.setBadge(1, "greeting");
  await host.setSubtitle(host.plugin.workspace.name);
}

const kit = /** @type {KitWindow} */ (/** @type {unknown} */ (globalThis)).overlordPlugin;
if (kit !== undefined) {
  kit.ready.then((init) =>
    start(
      {
        host: init.host,
        onTheme: kit.onTheme,
        plugin: init.plugin,
        setBadge: kit.setBadge,
        setSubtitle: kit.setSubtitle,
        theme: init.theme,
      },
      document,
    ),
  );
}
