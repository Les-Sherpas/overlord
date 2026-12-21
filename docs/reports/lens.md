# Lens: live HTML on the Dashboard and in chat

A lens is a title and sandboxed HTML that an agent shows the user with `lens_set`. Its body is either raw HTML or a
template with its fields. An optional refresh script keeps it current. A lens is drawn on the Dashboard (`placement`
dashboard, a card that moves and resizes like any other) or in one session's chat (`placement` chat). The chat host is
built on this engine by ticket chat-inline-html-pins.

![A dashboard with two lenses, light theme](lens/lens-light.png)
![The same lenses, dark theme](lens/lens-dark.png)

## Contract
- Verbs: `lens_set`, `lens_remove` and `lens_list`. `lens_list` also names the templates (`stat`, `list`, `card`, `decision`, `status`) and their fields.
- Controls: `lens_set` takes `actions`, a JSON array of `button` (1 to 4), `radio`, `select`, `checkbox` and `slider`, on either placement, drawn by the host under the frame. A press goes to `POST /api/lenses/{id}/act` and reaches the lens's session as `[lens <id>] the user pressed …` with each input's value. They are for visual interaction; a question for the user is `question`, shown in the Questions panel only. The guide on choosing a visual and building controls is `crates/overlord/templates/lens-guide.md`, appended to `lens_set`'s description.
- Who may set a lens:
  - The main session and the user can set any lens.
  - Any session can set a lens in its own chat.
  - A worker or documentalist can set a dashboard lens only while Settings → Roles `sessions.lenses.<role>` is on.
- Refresh script:
  - It is written in Python or Bun. A shell script is nudged once, then kept with `shell`.
  - It is stored as the probe `lens:<id>` and reviewed by the main session (`review_condition`) before it ever runs.
  - It runs every `every` (30s to 24h) on the condition runner, with a per-run condition token. That token allows only GETs on the public API of the lens's workspace; anything else is a 403.
  - Its stdout is the HTML, or the template's fields as JSON. A failed run keeps the last good output and shows the error.
- Frame: the `card` tool's sandbox (scripts only, no network, the panel's theme). A bridge gives it `overlord.get(path)`, which overlordd serves on a one-call read-only token through `/api/lenses/{id}/read`. It also gives `overlord.call(method, path, body)`, which waits for the user's Allow click and then runs as the user's own web session. And `overlord.fetch(url, {method, headers, body, secret})` calls any public HTTPS API through overlordd's egress proxy (`/api/lenses/{id}/fetch`, also the refresh script's `ovl_fetch`): 60 calls a minute and 2 MiB answers per lens, each call counted by host. A secret is named by ref (`secret:perso/NAME`, `op://…`, `bw://…`) with its header or query placement; the first use for a host raises an approval card, and overlordd injects the value, which never reaches the frame. The lens's Network list shows its hosts and secrets, each revocable.
- Plugins are for anything bigger: several screens, storage, settings, actions or files.

omp has no headless script entry, so the runner execs the interpreter itself. A future `omp exec` could replace it.
