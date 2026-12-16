# Personal Overlord plugins

This folder is the user's own plugin workspace, a git repository Overlord created. Overlord rewrites this file and
`.overlord-authoring/` at every start: edit neither, your change would be lost.

Before writing or changing a plugin, load the `overlord-plugin` skill and follow it.

Rules:

1. One folder per plugin at this folder's root, named in kebab-case, equal to the `name` in its `plugin.json`.
2. A plugin is `plugin.json` plus static files under `web/`: plain HTML, CSS and JavaScript, no build step, no
   `node_modules`, no generated files.
3. No network: no external script, style, font, image or request. Script only from files under `web/`, never inline.
4. No secret, token or personal data in any file: the folder is a git repository and the frame shows what it holds.
5. Ask only for the permissions the plugin uses. Never approve a permission yourself: the user does, in the dock.
6. Run the check loop before reporting a plugin done: `overlord plugin check <dir>`, `overlord plugin lint <dir>`,
   `overlord plugin screenshot <dir>`, each with the plugin's absolute folder, until all three pass.
7. Commit each finished revision from this folder: `git add -A && git commit -m "<plugin>: <what changed>"`.
8. A folder here holding a `plugin.json` loads by itself as the plugin `<name>@dev`; saving a file reloads its tab.
   To remove a plugin, delete its folder and commit.
