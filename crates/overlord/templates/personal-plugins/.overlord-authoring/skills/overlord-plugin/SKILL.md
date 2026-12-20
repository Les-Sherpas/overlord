---
name: overlord-plugin
description: Writes, checks, screenshots and revises an Overlord plugin (a dock panel) in the user's personal plugin workspace, then shows the result with the card tool. Use when the user asks for a plugin, a panel, a dock tab or a screen in Overlord, or to change one you built. One simple Dashboard card (a title and HTML, optionally refreshed) is `lens_set`, not a plugin.
---

# Writing an Overlord plugin

An Overlord plugin is an omp plugin folder whose `plugin.json` carries an Overlord block. Each of its screens is a tab
in the right dock, drawn from static files in a sandboxed iframe. The contract is
`docs/design/plugin-system/README.md` (sections 2 to 5) in the Overlord repository; its `plugin-sdk/template/` is the
smallest working plugin.

## A plugin or a lens

One card on the Dashboard (a title and HTML, optionally refreshed by a reviewed script) needs no plugin:
`lens_set` makes it, as your prompt says. Write a plugin only for more: several screens, its own storage,
settings, actions that change something, or files.

## Where

Write it in the personal plugin workspace, `{{personal_root}}`, a git repository Overlord made: read its `AGENTS.md`
first. Each folder there holding a `plugin.json` loads by itself as the plugin `<name>@dev`. No setting to change, no
install command. `<name>` is kebab-case and equals the folder name. Never write in `.overlord-authoring/`: Overlord
rewrites it at every start.

## Layout

```
<name>/
  plugin.json
  web/index.html
  web/main.js
  web/style.css      (optional)
```

No build step and no dependencies: plain HTML, CSS and JavaScript, loaded as they are.

## plugin.json

```json
{
  "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
  "name": "hello-panel",
  "version": "1.0.0",
  "description": "Says hello to the workspace.",
  "extensions": {
    "com.les-sherpas.overlord": {
      "contract": { "major": 1, "minor": 8 },
      "screens": [
        { "id": "hello", "title": "Hello", "icon": "sparkles", "entry": "web/index.html", "placement": "launcher" }
      ],
      "permissions": [],
      "settings": []
    }
  }
}
```

- `screens[]`: `id` (`^[a-z][a-z0-9-]{0,31}$`, unique), `title` (1 to 24 characters), `icon` (one of the contract's
  closed list of lucide names: `activity`, `archive`, `bell`, `book-open`, `bookmark`, `bot`, `calendar`, `chart-bar`,
  `circle-check`, `clipboard-list`, `clock`, `code`, `compass`, `database`, `file-text`, `flag`, `folder`,
  `git-branch`, `git-pull-request`, `globe`, `hash`, `inbox`, `kanban`, `layers`, `layout-dashboard`, `lightbulb`,
  `list-checks`, `list-todo`, `message-square`, `newspaper`, `package`, `puzzle`, `search`, `settings`, `shield`,
  `sparkles`, `square-terminal`, `star`, `tag`, `target`, `timer`, `users`, `workflow`, `zap`), `entry` (a file inside
  `web/`), `placement` (`resident`: always in the strip; `launcher`: opened from the strip's **+** menu, closable),
  optional `order` (integer, default 0), `fill` (boolean: the screen may take the dock's full screen) and `card`
  (`{ "size": "s" | "m" | "l" }`, contract 1.6 for `l`: the screen also shows as a dashboard card whose frame is 96, 176
  or 352 px tall; pick `l` for a list of rows that wrap, and let the page scroll inside it with `overflow-y: auto`).
- `permissions[]`: one entry per kind, only those the screen calls. Kinds: `sessions.read`, `transcript.read`
  (`sessions`: `"main"` or `"any"`), `tickets.read`, `asks.read`, `todos.read`,
  `artifacts.read`, `ecluse.read` (contract 1.7), `github.read` (`owners`: a list, or `"any"`), `files.read` (`paths`:
  absolute or `~/`), `network`
  (`origins`: https), `links` (`origins`), `chat.cite`. `workspace.get`, `storage.*` and `settings.get` need none.
- `settings[]`: each `{ "type", "key", "title", ... }`: `text` (optional `default`, `pattern`, `max`), `number`
  (`min`, `max`, `step` required), `switch`, `choice` (`options`: `[{ "value", "label" }]`). Overlord's Settings draws
  them; the page reads them with `settings.get`. Never a secret.

## The page

The frame loads the screen's `entry`; Overlord injects the kit before it runs: `plugin.css` (a reset, the fonts, the
design tokens and the kit's `ov-*` classes; the page is `--card` on `--card-foreground`, in `--font-mono`, on the
browser's 16px root) and `window.overlordPlugin`, which sets every theme colour as a `--<token>` CSS variable. The
theme's `text_scale` (contract 1.8) is the user's interface text size: the kit sets it as `--ui-text-scale`, which every
`--text-<step>` reads, so sizes in tokens follow it. The frame's CSP is `default-src 'none'; script-src 'self';
style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src 'none'`, in a sandbox that
allows scripts and forms only. So:

- Script only from files under `web/`: `<script type="module" src="main.js">`. No inline `<script>`, no `onclick=`
  attributes, no `eval`, no `window.open`.
- No direct network: no CDN, external font, image URL, global `fetch`, `XMLHttpRequest`, WebSocket. Data comes through
  `overlordPlugin.call`, and any HTTPS API through `overlordPlugin.fetch(url, init?)` (contract 1.10, no permission):
  overlordd makes the request (logged per plugin, 60 calls a minute, answers up to 2 MiB) and resolves
  `{status, headers, body}`. Name a secret by reference, never its value: `init.secret = {ref, header | query,
  prefix?}` with `ref` as `op://Vault/Item/field`, `bw://<item id>/<field>` or `secret:perso/NAME`; overlordd injects
  it, and the first use of a secret for a host asks the user once. The `network` permission stays for loading content
  (images) from an origin directly.
- Inline `<style>` and `style.css` are fine. Images: files under `web/`, or `data:` URIs.
- Strictly the design system. Every colour, face, size, space and radius is a token or a kit class, so light, dark,
  custom themes and the user's text size all work. The kit sets every token on the page's root from the host's `init`,
  and again on each `theme` frame the host posts when the user switches scheme or colour theme: a page styled with
  `var(--…)` redraws live, with no reload and no code of its own. It also sets `data-overlord-scheme="light|dark"` and
  `color-scheme` on the root (native controls and scrollbars follow); `onTheme(callback)` is only for what CSS cannot
  redraw (a canvas, a chart's colours read in JavaScript). `overlord plugin lint` flags anything else as a warning
  (advice, never a refusal), naming the token:
  - Colours: `--background`, `--card`, `--card-foreground`, `--foreground`, `--muted`, `--muted-foreground`,
    `--subtle-foreground`, `--border`, `--border-faint`, `--border-strong`, `--primary`, `--primary-foreground`,
    `--accent`, `--accent-foreground`, `--ring`, `--destructive`, `--danger-soft`, `--danger-border`, `--danger-core`,
    and the tones `--ok`, `--warn`, `--info`, `--purple` with `-soft`, `-border` and `-core` variants. Blend with
    `color-mix(in oklab, var(--primary) 20%, transparent)`. No hex, `rgb()`, `hsl()`, `oklch()` or named colour
    (`transparent`, `currentcolor` are fine), no emoji (`raw-colour`). A script sets a colour with a token too:
    `el.style.color = "var(--warn-core)"`, never a literal, which a theme switch cannot redraw.
  - Faces: `font-family` is only `var(--font-mono)` (the page's), `var(--font-sans)` or `inherit` (`font-family`).
  - Sizes: `font-size` is `var(--text-2xs|xs|sm|base|lg|xl|2xl|...)` with `line-height: var(--text-<step>--line-height)`
    or a unitless number, or `inherit` (`font-size`).
  - Spacing: `calc(var(--spacing) * N)` (`--spacing` is 0.25rem; N may be a half), for margin, padding, gap, inset,
    width, height and every other length; a radius is `var(--radius-sm|md|lg|xl|2xl|3xl|4xl)`; motion is
    `var(--motion-fast|duration|slow)` and `var(--ease-out|ease-move)`. No px, rem or em literal except `0`, and `1px`
    or `2px` in a border, outline or column rule. Percentages, `fr`, `vw`/`vh`, `deg`, `s`, `ms` and unitless numbers
    are fine (`raw-length`).
  - No `--*` property of your own: a copy of a token drifts (`custom-property`).
- Draw with the kit's classes rather than your own CSS; layout-only rules (`display: grid`, `flex: 1`, `width: 100%`)
  are fine beside them. Bar parts and swatches take `data-tone="ok|warn|info|destructive|primary|subtle"`; a badge takes
  `data-tone="default|secondary|outline|ghost|link|accent|ok|warn|info|destructive|purple"`, `data-shape="pill"` and
  `data-font="mono"`; `ov-badge ov-tag` is a bracketed word such as `[running]`. Classes: `ov-card`, `ov-card-head`,
  `ov-card-title`, `ov-card-body`, `ov-section`, `ov-heading`, `ov-label`, `ov-label-count`, `ov-stat`,
  `ov-stat-count`, `ov-stat-value`, `ov-bar`, `ov-bar-part`, `ov-legend`, `ov-legend-item`, `ov-legend-count`,
  `ov-swatch`, `ov-list`, `ov-row`, `ov-row-title` (add `ov-row-prose` for a title that wraps), `ov-row-meta`, `ov-link`, `ov-badge`, `ov-tag`, `overlord-cite`.

```html
<main class="ov-card-body">
  <section class="ov-section">
    <h2 class="ov-label">Pull requests <span class="ov-label-count">12</span></h2>
    <p class="ov-stat"><span class="ov-stat-count">7</span> open, <span class="ov-stat-value">3</span> waiting</p>
    <div class="ov-bar">
      <span class="ov-bar-part" data-tone="ok" style="flex-grow: 7"></span>
      <span class="ov-bar-part" data-tone="warn" style="flex-grow: 3"></span>
    </div>
    <div class="ov-legend">
      <span class="ov-legend-item"><span class="ov-swatch" data-tone="ok"></span><span class="ov-legend-count">7</span> merged</span>
      <span class="ov-legend-item"><span class="ov-swatch" data-tone="warn"></span><span class="ov-legend-count">3</span> waiting</span>
    </div>
  </section>
  <ul class="ov-list">
    <li class="ov-row">
      <span class="ov-badge ov-tag" data-tone="ok">running</span>
      <span class="ov-row-title">Fix the login redirect</span>
      <span class="ov-row-meta">2h</span>
    </li>
  </ul>
  <a class="ov-link" href="#">Open the board</a>
  <p class="ov-stat">Nothing queued.</p>
</main>
```

`window.overlordPlugin` (the SDK's `OverlordPlugin` type, `plugin-sdk/src/kit.ts`):

- `ready`: resolves with `init` once the host answers: `init.plugin.workspace.name`, `init.theme`, `init.host`,
  `init.grants` (the allowed kinds).
- `call(op, params)`: an `/api/plugin/v1` operation: `workspace.get`, `sessions.list`, `tickets.list`, `tickets.get`,
  `asks.list`, `todos.list`, `artifacts.list`, `storage.get`, `storage.set`,
  `storage.delete`, `storage.list`, `settings.get`, `sessions.transcript`, `github.graphql`, `files.read`,
  `net.fetch` (what `overlordPlugin.fetch` calls, no permission), `ecluse.queues` (the merge queue écluse's queues, `ecluse.read`, contract 1.7; each queue's `mode` is `stack`,
  `batch` or `unknown`, `batch` is null outside batch mode; an entry's `state` keeps contract 1.0's five values and its
  `ecluse_state` says écluse's own, `batched` and `red` included, `unknown` for one overlordd does not know).
  Rejects with `{ code, message }`:
  `permission_denied` when the plugin lacks the permission, `not_found` for a storage key never set.
- `subscribe(topics)` + `onChanged(callback)`: read again when a subscribed topic moves. The topics are `snapshot`
  (tickets and asks), `sessions`, `session-status`,
  `todos`, `artifacts`, `plugin` (this plugin's storage and settings) and `plugin-files`; any other name fails the
  screen.
- `follow(session, after)` + `onSessionEvent(callback)`: a session's conversation, live (`transcript.read`).
- `citeButton({ ref, title, facts })` (needs `chat.cite`, contract 1.6): returns a ready-made Cite button element for one
  row, drawn like the host's own (class `overlord-cite`, styled by the kit's `plugin.css` with the theme tokens). Append
  it in the row's head: it sits at the right end of a flex head by itself (`margin-left: auto`). `ref` is the row's
  handle (letters, digits, `.` `_` `:` `-`, at most 64), `title` one line, `facts` the lines the user sees under it. A
  click puts the citation `%<plugin>/<screen>#<ref>` in the main session's composer, never sends it. Always use it for a
  per-row Cite; never draw your own button. `cite({ ref, title, facts })` is the call underneath, for a trigger that is
  not a button. Both reject with `permission_denied` without the `chat.cite` permission, and `plugin_lint` flags a
  `.cite(` call without it.
- `setBadge(count, label)`, `setSubtitle(text)`, `onTheme(callback)`, `openUrl(url)` (a `links` origin),
  `openArtifact(id)` (`artifacts.read`).

## Worked example

`web/index.html`:

```html
<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>Hello</title>
  </head>
  <body>
    <main class="ov-card-body">
      <h1 class="ov-heading">Hello from <span id="workspace">…</span></h1>
      <p class="ov-stat" id="count"></p>
    </main>
    <script type="module" src="main.js"></script>
  </body>
</html>
```

`web/main.js`:

```js
const kit = globalThis.overlordPlugin;

async function draw() {
  // A key never stored rejects with `not_found`.
  const stored = await kit.call("storage.get", { key: "visits" }).catch(() => ({ value: 0 }));
  const visits = stored.value + 1;
  await kit.call("storage.set", { key: "visits", value: visits });
  document.querySelector("#count").textContent = `Opened ${visits} times.`;
  await kit.setBadge(visits, "visits");
}

kit.ready.then((init) => {
  document.querySelector("#workspace").textContent = init.plugin.workspace.name;
  return draw();
});
```

This plugin asks no permission, so its tab loads at once.

## The check loop

Run all three with the plugin's absolute folder (the tools `plugin_check`, `plugin_lint` and `plugin_screenshot` take
the same `{dir}`), fix what they report, and run them again until they pass. Never report a plugin done before.

1. `overlord plugin check <dir>`: `plugin.json` against the Agent Plugins 1.0.0 schema, the Overlord block against
   the manifest schema, each `entry` a file inside `web/`. Its errors are JSON pointers into `plugin.json`.
2. `overlord plugin lint <dir>`: the check, then the page against the sandbox and the design system. Errors (external URLs,
   inline script or `on*` handlers, network calls without a `network` permission, `window.open`, emoji, files outside
   `web/`, a `call` needing an undeclared permission, a `subscribe` to a topic outside the list above) fail it; fix the
   warnings too: every style rule above (`raw-colour`, `font-family`, `font-size`, `raw-length`, `custom-property`, each
   naming the token to use) and a missing viewport meta or `lang`.
3. `overlord plugin screenshot <dir>`: renders each screen as the dock would (`--screen <id>`,
   `--scheme light|dark|both`, `--width`, `--height`; `--live` opens each shot in the other scheme and switches to
   `--scheme` the way the dock does on a theme switch, to see the screen follow without a reload) and prints the PNG
   paths with the frame's console errors. Every
   `call` answers empty unless `--answers <file.json>` gives its operation a value (`{"tickets.list": [...]}`): use it
   to see the screen with data. Read the PNGs, light and dark; fix what looks wrong.

## Install and consent

There is no install step: the folder is the plugin `<name>@dev` as soon as it holds a `plugin.json`. A plugin that asks
no permission and has no skill or MCP server shows its tab directly. Otherwise its tab says **Needs your review**
until the user presses **Review** in the dock and allows exactly what it lists; until then its screens do not load and
omp's sessions do not load its skills or MCP servers. You never approve a plugin, never call the allow route, never
edit grants: the user does, in the web app. Ask only for what the screen uses; a changed permission, skill or MCP
server makes the user review it again.

## Show the user

Screenshot first and `read` the PNG, so the user sees it in the chat. Then raise a `card`: a `title`, an HTML `body`
(at most 65,536 characters, drawn in a sandboxed frame with no network: inline style, at most a small `data:` JPEG or
WebP thumbnail) saying in a sentence what the plugin does and which permissions it asks, and, from the main session
only, `actions`: 2 or 3 buttons, exactly one `default`, such as "Keep" and "Change something". The user's click comes
back to you as your next message, `[ask <call>] Card "<title>": the user chose "<label>" (<action id>).`, followed by
`Their note: …` when they wrote one. A worker session's cards are display-only: no actions, no answer. Raise a card
again with the same `id` to revise it in place.

## Revise

Edit the files in place: saving reloads the open tab. Run the check loop again, then commit the revision from the
workspace root: `git add -A && git commit -m "<name>: <what changed>"`.

Deprecated, never build on them: `pins.read`, `pins.write`, `pins.list`, `pins.done`, `pins.undone`. The Brief has no
pins any more; `pins.list` answers `[]` and the writes a 404 until contract major 2 removes them. Documents are
`artifacts.list` (`artifacts.read`).
