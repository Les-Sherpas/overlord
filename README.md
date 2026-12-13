# overlord

overlord runs a main session and its agent sessions on one Mac; the sessions message each other over omp's IRC and
overlord tells them what they must act on. It is one Rust binary, `overlord` (the Cargo workspace under `crates/`), run
by two LaunchAgents built from `packaging/macos`, behind a web app that `Overlord.app` opens. Each session is a child
of the daemon: the Mac's own omp (`omp --mode rpc-ui`), with overlord's agent dir and daemon ([omp](#omp)).

## Before you start

- **Install from a release only.** The runtime comes from the GitHub Releases of `Les-Sherpas/overlord`; nothing
  installed reads a checkout ([Install and run overlord on the Mac](#install-and-run-overlord-on-the-mac)).
- **Give overlord Mimic:** its address and key, in the web setup or with `overlord config set --id mimic.url --value
  http://localhost:8787` and `overlord config set --id mimic.key --stdin`. Every model call goes through Mimic; overlordd
  writes `<agent dir>/models.yml` from what Mimic lists ([Configure the agent](#configure-the-agent)), and `overlord doctor
  --host` asks Mimic with the key.
- **Enroll the first passkey** with the token in `$OVERLORD_STATE_DIR/web-enroll-token`: the web app signs in with
  passkeys only ([Sign-in](#sign-in-passkeys-only)).
- **Know the three directories:** state in `$OVERLORD_STATE_DIR` (default `~/.local/state/overlord`), the agent's files
  in `$OVERLORD_AGENT_DIR` (default `~/.local/share/overlord/agent`), the runtime in `OVERLORD_ROOT` (default
  `~/.local/share/overlord`).
- **`just remove` uninstalls** the LaunchAgents, the runtime and `~/.local/bin/overlord`; the state stays.

In code paths below, `src/` means `crates/overlord/src/`.

## Contents

- [Requirements](#requirements)
- [Install and run overlord on the Mac](#install-and-run-overlord-on-the-mac)
- [Configure the agent](#configure-the-agent)
- [How the pieces talk](#how-the-pieces-talk)
- [The web app](#the-web-app)
- [Sessions, tickets and reviews](#sessions-tickets-and-reviews)
- [State, jobs and settings](#state-jobs-and-settings)
- [Anthropic 429s](#anthropic-429s)
- [OpenTelemetry](#opentelemetry)
- [Develop and test](#develop-and-test)

## Requirements

Every tool overlord needs is pinned to one exact version in `packaging/pins.lock` (its header documents the row format),
and every install of one is that version, from a download checked against the row's sha256: the installer, an upgrade and
`overlord doctor --host --fix` all read that file, nothing is installed with `brew install`, `npx -y x` or
`gh extension install x` without a version. A tool lands in `<root>/tools/<name>-<version>/` and is linked from
`<root>/bin`, which comes first on the `PATH` of the jobs and of every session.

- **Hard requirements** (`need=hard`): `bun`, `gh`, `just`, `omp` (any version from its `min=`, 19.4.0), `git` and
  `launchctl` (macOS's own: git comes with the Xcode command line tools, launchctl has no version). Without one the
  doctor fails, the installer stops and an upgrade does not start. omp is the one tool overlord never installs
  (`managed=user`): the user installs it and omp upgrades itself (`omp update`), and its row's version is the one it was
  tested with.
- **Per feature** (`need=<feature>`): `sops` and `age` (secrets), `uv` (evals), `ocr` (reviews), `node` (the lavish
  runtime and its install), `yq`, `jq`, `rg` and `fd` (the tools agents shell out to), `rustup` and `cargo` (building overlord:
  the toolchain of `rust-toolchain.toml`), Mimic (the gateway app, `mimic`) and Vigie (`vigie`, `vigied`: the to-do
  manager, a private release downloaded with gh). Missing, they are
  reported and never fail the doctor; overlordd never refuses to start for them.

`overlord doctor --host` prints each tool's version against its pin and `min`, as `ok`, `MISSING`, `TOO OLD` or
`mismatch` (another version that still passes `min`), with the exact command that fixes each; `--fix` runs them
(`--tool <name>` for one). overlordd logs a warning at start for every tool off its pin. Mimic is a menu bar app: it is
pinned by version (the control API it serves, `control.json` and `/status`, carries no protocol number of its own), and
`--fix` replaces `/Applications/Mimic.app` only while Mimic is not running.

A row whose tool ships on another release cadence may also carry `accept=^x.y.z` (or `~x.y.z`): every version in that
range passes as `ok` instead of `mismatch`, while the row's own version and sha256 stay what `--fix` installs, so a range
never installs an unverified asset. The `mimic` row does — Mimic ships with every proxyd release — and its pin is bumped
with `accept=` left to widen the accepted window.

**Bump a pin** by editing its row in `packaging/pins.lock` and nothing else: the version, then the sha256 of the new
asset (`curl -fsSL <url> | shasum -a 256`). Test it with `overlord doctor --host --fix --tool <name>` in a scratch root
(`OVERLORD_ROOT=$(mktemp -d)`), then the gate that uses the tool (`just check` and `just test` for `just`, `bun` and the
toolchain). The `cargo` row and `rust-toolchain.toml` name one rust: change both.

**Bump the lavish pin** (`npm lavish-axi`). Its row's checksum is the sha256 of `packaging/lavish/package-lock.json`, so the
row is not edited by hand:

1. `just lavish-pin <version>` (a `bun` script, `scripts/lavish-pin.ts`) rewrites `packaging/lavish/package.json`,
   regenerates the lockfile with the npm `overlord doctor --host` finds (`<root>/bin`, then `PATH`), and writes the new
   version and the lockfile's sha256 into the row. It changes nothing when npm fails or the lockfile does not pin that
   version.
2. Re-vendor `skills/lavish` in `Les-Sherpas/overlord-skills` at the matching upstream commit, re-applying its
   packaging patch (every `npx -y lavish-axi` becomes `overlord lavish`).
3. `just lavish-upgrade-check <version>` installs that version into a temporary root (nothing under `packaging/` changes, so
   it may run before step 1) and runs the design lint against that version's own packaged Tailwind and daisyUI. It needs
   node, npm and the network.
4. `just lavish-record` records the pin's answers into `crates/overlord/tests/fixtures/lavish/<version>/` (it installs
   the pin into a temporary root). Move the old version's folder: `grep -rn 'fixtures/lavish/' crates/` names the two
   paths that spell the version (`adapter.rs`'s `fixture!` and `lavish_support`'s `PAGE`), and the web test reads the
   folder of the `npm lavish-axi` row. Review the diff: a changed route, message or injected tag shows there first.

## Install and run overlord on the Mac

`just install` installs the newest release when none is installed (`--latest`: even when one is), then loads two
LaunchAgents:

| Job | Runs |
|---|---|
| `core` | `overlord daemon`, which runs every session's child, under `packaging/macos/supervise.sh` |
| `upgrade` | `overlord upgrade --apply`, on the release `just upgrade [version]` or the daemon hands it |

**macOS privacy grants (Desktop, Documents, Downloads, Photos, Full Disk Access).** macOS asks about protected folders
on behalf of the program a LaunchAgent runs, by its path and signature. The core job therefore runs the daemon from
`~/.local/share/overlord/OverlordCore.app` (`packaging/macos/core-app`: a copy of the release's `overlord`, refreshed at
each start), signed with the identifier `io.spare-cycles.overlord.core` and a certificate made once on this Mac in
`~/.local/share/overlord/signing/` (the login keychain is untouched). Grant `OverlordCore` once, in System Settings >
Privacy & Security > Full Disk Access (add it with `+`, from that path); upgrades of overlord, omp and the app keep the grant.
Trade-off: the signing key sits in a keychain with an empty password (off the keychain search list, mode 0600), so any
process running as your user can sign a program as `io.spare-cycles.overlord.core` and inherit that grant; a grant pinned to
one build's hash did not allow that. `packaging/macos/uninstall` removes the bundle, `signing/` and the keychain.

`Overlord.app` opens the overlordd named by `url` in `~/.config/overlord/client.json` (`overlord client enroll --url`,
the file the CLI reads). With no file, or a loopback URL, it runs the installer when the core job is missing, waits for
the daemon's `/healthz`, then opens the web app on `localhost` at that port (its enrollment page while a token waits);
any other URL, a remote overlordd's, it opens as is. `just mac-app <out>` assembles it (`packaging/macos/app/`; its
executable, which execs the launcher script, is `crates/overlord-app`).

Each release is one `versions/X.Y.Z` directory under the runtime: its binary, the web bundle and `version.json` (its
version, tag and commit). `current` points at the live one. Logs are in
`$OVERLORD_STATE_DIR/logs`. Every session runs on the Mac's omp, 19.4.0 or later ([Requirements](#requirements)). `overlord doctor --host` checks the Mac's tools, omp among them, and that the agent
dir's provider answers; only a hard tool missing or too old fails it, and a fresh install with no provider yet still
installs. While omp
is missing or too old, overlordd's `/healthz` answers `"ok": false` with no commit, so an upgrade onto it rolls back.

`just scratch <dir>` builds this checkout's HEAD and loads it as `.scratch` copies on other ports and state, the only
place a build that is no release runs; `just uninstall-scratch <dir>` boots them out.

Code: `packaging/macos/`, `packaging/release/`, `src/upgrade/release.rs`, `src/upgrade/runtime.rs`.

### Cut a release

Everything runs on Woodpecker (see "Woodpecker CI" below). `.woodpecker/linux-release-please.yaml` runs release-please
(`release-please-config.json`) on each push to `main`: it opens the release pull request, and merging that tags
`vX.Y.Z` and creates the GitHub Release; the version is `Cargo.toml`'s `[workspace.package]`, the notes `CHANGELOG.md`.
The tag's push webhook then starts one pipeline: `.woodpecker/macos-release.yaml` in a Mac VM builds
`overlord-X.Y.Z-darwin-arm64.tar.gz` and `SHA256SUMS` (`packaging/release/build.sh`; `just release-build <out>`
locally) and `Overlord-X.Y.Z.zip` (`packaging/macos/build-app.sh`) and attaches them to the release; once it succeeded,
`.woodpecker/linux-homebrew-tap.yaml` (it `depends_on` it) ships the zip, the tarball and the checksums to the Homebrew tap (`Les-Sherpas/homebrew-tap`), so the tap never runs before the zip is attached. A release that already carries its tarball keeps it: a re-run
adds only the app. To re-run a failed release or add the app to an older one, Run pipeline on `main` in Woodpecker
with the variable `TAG=vX.Y.Z` (`DRY_RUN=1` beside it builds and checks without uploading, and prints the tap's cask
without touching the tap); a manual run without `TAG`, or on another branch, starts none of the build and publish
workflows. That keeps a manual run started on a feature branch from picking the release steps by accident; it does not
keep the release secrets from someone with push access. Woodpecker reads a manual run's configuration from the
selected branch and gives repository secrets by event and image only, so a branch whose `.woodpecker/` is edited (or a
new workflow that reads the secrets on `manual`), and any pushed `v*.*.*` tag, still get them: push access to this
repository is the trust boundary, which a tag ruleset or a protected-branch approval would narrow. `DRY_RUN=1` on a
manual run of `linux-release-please` from `main` prepares the release and takes no action; a manual run on another
branch does not start it.

### Upgrade overlord

The daemon's `upgrade-advise` job (`*/5`) keeps the workspace's one `upgrade` pin on the newest release. It asks GitHub
at its first pass after a start, then every `upgrade.release-poll-seconds` (15 min): with `gh` as each github.com account it is logged in to (the
active one first), then with the token in the Keychain item `io.spare-cycles.overlord.github`, which overlord reads
itself (the item's access list must allow `overlord`, not only `security`). Each call carries its own `GH_TOKEN`;
`gh`'s state never changes.

**Update channel.** `upgrade.channel` on the host workspace (Settings → Upgrade, or `overlord config set --id
upgrade.channel --value <channel>`; main session only) picks where releases are read and downloaded, as Mimic's Software
Update source does: `repository` (the default; the `vX.Y.Z` releases of `Les-Sherpas/overlord`, as above; a stored
`spare-cycles`, the name before the move, reads as it) or
`homebrew-tap` ("Les-Sherpas Homebrew Tap"). The tap channel reads `Casks/overlord.rb` of `Les-Sherpas/homebrew-tap`
through the same `gh` and Keychain tokens: the cask's `version` is the release on offer, and its runtime tarball and
`SHA256SUMS` come from the tap's own `overlord-vX.Y.Z` release (`.woodpecker/linux-homebrew-tap.yaml` copies them there),
so it needs read access to the tap only. Both repositories are private: either channel needs a `gh` account or Keychain
token that is a member of the Les-Sherpas organisation (an account that read only the old `spare-cycles` repository
fails with `gh could not read …`). `overlord upgrade`, `overlord version`, the advise pass and the web status all
follow the channel; `latest.json` records which channel it answered, and a check of the other channel is ignored, so
switching is picked up at the next 5-minute pass or on Check now. Only a version past the installed one is ever
offered: a channel that is behind the installed version reads as current until it passes it, and a switch never
downgrades. `overlord upgrade --ref X.Y.Z` still installs any version of the chosen channel. A Mac's first install
(`packaging/macos/install`) and the `live:` waits still read `Les-Sherpas/overlord`.

The answer is kept in `$OVERLORD_STATE_DIR/upgrade/latest.json`, which the web app and `overlord version --no-fetch`
read; `overlord version` and `overlord upgrade` ask on demand. A release newer than the installed version is pinned.
With `upgrade.auto` on (off by default; the user opts in from the web app's Upgrade dialog or the settings page), the pin
arms a 10-minute countdown (`overlord upgrade --cancel` stops it), then hands the version to the upgrade LaunchAgent
`io.spare-cycles.overlord.upgrade`, which `packaging/macos/install` loads.

The upgrade job runs `overlord upgrade --apply <X.Y.Z>` outside the core job. It downloads the release, checks it
against its `SHA256SUMS`, installs `versions/X.Y.Z`, asks the daemon to stop its sessions at their quiet point
([Sessions run under the daemon](#sessions-run-under-the-daemon)), flips `current` and restarts the core job; it keeps
the version only once `/healthz` reports its commit, else it flips back. A release that changes only the core job's
LaunchAgent template is applied by the upgrade itself: it renders the plist from the job's own environment, reloads the
core job on it and puts the old plist back on a flip back. Any other template change (the upgrade job's, one added or
removed, or a core template that environment cannot fill) stops it before the flip (exit 3: run the installer). A failed
run fails its row at once, so a retry is accepted.
`overlord upgrade --rollback` hands the job a return to the previous version.

**On a Debian server** (the `overlord` package from `apt.sherpas.com`), unattended-upgrades installs each new release
overnight, and the Upgrade dialog's Upgrade now (or `overlord upgrade --ref`) installs it at once. overlordd, which runs
with `NoNewPrivileges`, only renames the version into `/var/lib/overlord-upgrade/queue/request`, the one directory
there it may write; `overlord-upgrade.path` starts the root oneshot `overlord-upgrade.service`
(`packaging/linux/overlord-upgrade.sh`), which takes the request and, with apt seeing the sources naming `apt.sherpas.com`
alone (so no other origin's package named overlord can be chosen), refreshes them and runs `apt-get install
overlord=X.Y.Z` (whose postinst restarts `overlord.service` on it), then writes
`/var/lib/overlord-upgrade/last`. Its output is `/var/lib/overlord-upgrade/upgrade.log`; the dialog shows its end while the
upgrade runs and once it failed, and a failed install leaves the running version in place. No countdown is armed and no
rollback is offered there: `upgrade.auto` stays off. The package's postinst makes the directory and enables the path unit.

The first pass on a new installed version rewrites every workspace's briefs. A `live:<sha>` wait asks GitHub whether the
installed release's commit contains the sha (`GET /compare`). Code: `src/upgrade/`.

### Skills

Overlord ships no skill and keeps none. Skills are omp's: it loads `~/.agents/skills` (where `npx skills add` installs),
its marketplaces' plugins (`Les-Sherpas/agent-skills` is one, installed through `omp plugin marketplace add`) and the
agent dir's `skills/`; a name two of them give is listed once, as omp lists it. Every skill is optional: no prompt
requires one, and a prompt that names a skill says what to do without it (`a_prompt_names_a_skill_only_as_something_the_session_may_lack`).

Settings → Skills lists every skill omp loads (its marketplaces' plugins, `~/.agents/skills`, and its built-in skills)
and turns each on or off through omp's `disabledExtensions` (`skill:<name>`); it adds nothing. Add a skill with
`npx skills add` (into `~/.agents/skills`), a marketplace (Settings → Marketplaces) or `omp skill install`; a new session lists it.
A marketplace's plugins are installed by omp per user (`~/.omp/plugins`), not per agent dir. A plugin's catalog `version`
is what lets `omp plugin upgrade` see a change, so a marketplace bumps it with each change.

A role keeps skills from its sessions in Settings → Roles, the role's Access tab: a skill name or a glob (`git-*`), each denied with a leading `-`.
The earlier releases' shipped copies (a `.overlord-pin` stamp in a skill's directory under the agent dir's `skills/`) are
removed at each launch, since they would shadow the same skills of omp.
A role whose skill list is empty or only denies names starts with every skill omp loads, `~/.agents/skills` included. A
`@<source>` entry stored by an earlier release is read as nothing when allowed and as `-*` when denied, and logged.

`overlord lavish <html-file>` publishes a lavish artifact to the web app; `overlord lavish design` prints Overlord's
design block. They run the pinned `lavish-axi` (`npm` row of `packaging/pins.lock`, installed by `overlord doctor --host
--fix`), whether or not the `lavish` skill is installed.

How to speak for the user is the `voice` verb (the `voice` tool of every session): fixed rules for acting on someone's
behalf, then the user's own voice text, Settings → Voice (a neutral default until they write one).

## Configure the agent

The agent keeps everything under `$OVERLORD_AGENT_DIR` (the agent dir): the sessions and their blobs, `models.yml`,
`mcp.json`, `AGENTS.md` and `skills/` (the person's own skills), and omp's own `config.yml`, `agent.db` and `models.db`. `<overlord root>/omp/`
holds the overlay of the settings overlord forces on omp (`config.yml`: compaction on, MCP tools as commands rather than
schemas, MCP servers inside each session), overlord's extensions, omp's daemon (`OMP_DAEMON_DIR`: the agent mesh the
sessions share, which no other omp joins), and `credential.key`, the key omp encrypts `agent.db`'s logins with
(`OMP_CREDENTIAL_KEY_FILE`, created owner-only by omp on first use) instead of the Keychain, whose key opens only to the
omp build that stored it: every omp overlord starts reads and writes logins with this one key, whatever its build, and
backups of the agent dir do not carry it. The key is a plaintext file next to the data it protects, a weaker boundary than
the Keychain: any process of your user can read it, so keep it out of what copies the agent dir. **One re-login after the
switch:** logins sealed earlier under the Keychain key stay unreadable by the key file (Settings → MCP servers shows them
as Login needed); log in to each once, and the new login is sealed under `credential.key` for every omp build. Needs an
omp that reads `OMP_CREDENTIAL_KEY_FILE` (the fork from 19.4.9-spare.2): rolling back to an omp without it strands the
logins again (it cannot open what the key file sealed), and needs the same re-login.
omp's per-user root (`~/.omp`: the browser relay's native-host registration
and endpoints, the native addons, caches, logs) is the user's, shared with every omp of the Mac: the Chrome extension
registers one native host per Chrome and writes its endpoints there, and one addon per omp version serves every omp.
Code: `crates/overlord-core/src/version.rs` (`agent_dir`), `src/omp.rs`.

- **`models.yml` is overlordd's.** It holds one provider, `mimic`: `baseUrl` is `mimic.url`, `api: anthropic-messages`,
  `auth: apiKey`, `apiKey: "!cat '<state>/mimic-key'"`, and `models` is every model Mimic's `GET /v1/models` lists (`id`,
  `name`, `reasoning: true`, `input: [text, image]`, and `contextWindow`/`maxTokens` when Mimic gives them). overlordd writes
  it at its start, within a minute of `mimic.url` or the key changing (at once through the setup) and every five minutes
  after; edits are overwritten. When Mimic cannot be asked, the last file stays. A file overlordd did not write is kept once
  as `models.yml.pre-mimic`. Model refs are `mimic/<id>[:level]`; the model catalog (`omp models --json`, `src/catalog.rs`),
  the settings' model pickers and `overlord config models` list exactly Mimic's models. Code: `src/mimic/`,
  `src/models_file.rs` (the reader the catalog uses).
- **Mimic** is two settings, both host-wide and main-session-only: `mimic.url` (`OVERLORD_MIMIC_URL` in `overlordd.json`, e.g.
  `http://localhost:8787` on this Mac or `https://<server>`) and `mimic.key` (the file `<state>/mimic-key`, 0600, never shown).
  overlordd's own calls carry `Authorization: Bearer <key>`: `/v1/messages`, `/v1/models`, `/status` (and `/requests` for the
  429 watch). Upgrading from a `models.yml` with a `mimic` provider takes its `baseUrl` and key once.
- **Vigie** is the service that holds the to-dos (`src/vigie/`); Overlord has no to-do store of its own. Its settings are
  host-wide and main-session-only, on Settings → Integrations (section Vigie): `vigie.enabled` (`OVERLORD_VIGIE_ENABLED`,
  `on` or `off`, default `off`), `vigie.url` (`OVERLORD_VIGIE_URL`), `vigie.home` (`OVERLORD_VIGIE_HOME`: the workspace whose main session Vigie's notices go to), `vigie.token` and `vigie.webhook-key` (the
  files `<state>/vigie-token` and `<state>/vigie-webhook-key`, 0600, never shown). **Off, no to-do surface exists:** the
  Inbox, the Brief's to-do pins, the `todo`, `scout` and `notify` verbs, the `todo_*`/`scout_*` MCP tools, `dispatch
  --todo`, the forwarded routes (`/api/todos*`, `/api/followups/*`, `/api/sources/*`) and a
  `todo:<id>` pin condition are hidden or refused (`to-dos are off: …`), and the snapshot's `sections.todos` is false.
  On, every one of them forwards to Vigie (`/v1/...`, `Vigie-Caller` naming who acted: the user, `main@<workspace>`,
  `session:<name>@<workspace>` or `service`); Vigie does the listing, filtering, sorting, paging, search and counts, and
  the Settings → Integrations → Scouts section shows Vigie's own rows (sources, limits, ntfy), Vigie's
  models and its three prompts (`reply-draft`, `scout-scan`, `calendar-order`) sit among the model
  and prompt rows. Vigie's delivery of what it announces (`todo.closed`, `todos.changed`,
  `scan.report`) is a signed webhook to `POST /api/vigie/events` (HMAC-SHA256 `v1=` over `<ts>.<id>.` and the raw body,
  ±300 s; 2xx takes the event, a 4xx other than 401/408/429 fails it at once, anything else retries): set Vigie's
  `delivery.webhook.url` to `<overlordd>/api/vigie/events` and give it the same webhook key. Overlord tells Vigie of
  its tickets (`ticket.opened` at a `dispatch --todo`, `ticket.closed`, `scouts.paused`) through an outbox
  (`vigie_outbox`, signed `POST /v1/events`, retried with backoff); a to-do follows its linked tickets in Vigie. A
  hand-off to the main session (`todo hand-off`, the panel's menu) is Overlord's own: the notice, then Vigie's state
  `in_progress`. Overlord's scheduler runs none of Vigie's jobs.
- **`mcp.json`** lists the sessions' other MCP servers. Overlord keeps its own `overlord` entry there, the sessions'
  tools ([MCP tools](#mcp-tools-for-sessions)): `{"type": "http", "url": "${OVERLORD_URL}/api/mcp", "headers":
  {"Authorization": "Bearer ${OVERLORD_TOKEN}"}}`, overlordd's own `POST /api/mcp`, both variables filled by omp from
  the session's environment. Settings → MCP logins does not list it: it takes the session's token, never a login.
  Overlord writes that entry at each omp start, and moves a `servers` list to `mcpServers`, the only key omp reads.
  An `http` server that needs an OAuth login gets it from omp, which owns the login: its credential store
  (`agent.db`), its refresh when it connects, its login flow. `mcp.json` carries no token for it. overlordd speaks to
  omp only through omp's typed RPC (`mcp_test`, `mcp_reauth` and its `mcp_reauth_result` frame), which needs omp
  19.4.9-spare.2 or later (the Les-Sherpas fork); an omp without them leaves every row in error with omp's refusal.
  Settings → MCP servers (or `overlord mcp-auth login <server>`) has omp start its login for the server and returns
  its authorization URL at once; the login goes on in overlordd, and the row shows it (waiting, or failed with omp's
  words) until it completes. omp waits for the browser's redirect on its listener (the entry's `oauth.callbackPort`,
  omp's default port without one) on the machine overlordd runs on: a browser on that machine comes back to it by
  itself; a browser on another machine (overlordd on a server) ends on a `http://localhost:<port>/callback?code=…`
  page that does not load, whose address is pasted into the row (or `overlord mcp-auth finish <server> <address>`).
  overlordd checks it carries the login's `state` and hands its query to omp's listener at the redirect URI omp's
  authorization URL names; omp exchanges the code and stores the tokens. Every running session is told `/mcp reload`
  once the login completed. A row says **Mounted** only where omp connected the server (renewing an expiring token
  first); a server omp was refused at with an authentication challenge (never logged in, expired, revoked) shows its
  **Log in** button and no state word, as a disabled one shows its switch off. Every 15
  minutes overlordd asks omp about each server, so a token never lapses unnoticed, and the servers that need a login
  and that some role starts with (Settings → Roles, a role's Access tab) share one medium Keep in mind note ("Apify, Slack logins expired: Log in again"),
  rewritten as the set changes. Overlord removes, at each omp start, the `Authorization`
  header its earlier token store wrote (a command, `mcp-auth token <server>`, that no longer exists); `mcp-auth.json` is
  no longer read, so each server is logged in again once. An `Authorization` you wrote yourself is never touched, and its
  server needs no login. Code: `src/mcp_auth/`.

**One-shot model runs** (a title, a footprint ranking; `src/model/mod.rs`) send
one prompt for one text answer through `omp -p`, contained, with no tool and no session, on Mimic's models like every
turn. A calendar order is the one run with tools: `omp -p` restricted to the order's Google Calendar MCP server
(`model::OmpMcp`). A Mimic that does not answer fails them with `Mimic unreachable at <url>`; titles and scans degrade
as they do on any model failure. The ticket watcher calls Mimic's `/v1/messages` directly with a strict tool
(`src/watcher/call.rs`); its default model is `mimic/claude-sonnet-5-5:low`.

### omp

Every session runs on the Mac's omp, 19.4.0 or later: overlordd removes a `<root>/bin/omp` link to a copy an earlier
`overlord doctor --host --fix` downloaded once another omp is on `PATH`. A session whose omp is not installed or cannot be set up (a `mcp.json` that
is not a JSON object, an unwritable directory) fails to start: the daemon's log says why, and it retries after a
back-off.

`overlord omp` opens omp's terminal UI on overlord's agent dir, for what only it does: `/login`, and `/mcp` (its `/mcp reauth`
and `/mcp unauth` for an OAuth server's login; omp offers `unauth` in its terminal UI only, so Settings has no Logout).
Settings → MCP servers and this terminal share one login store, omp's `agent.db`. It gives omp
`OVERLORD_URL` and `OVERLORD_TOKEN` for the `overlord` entry of `mcp.json`: the shell's own when it holds both, else
overlordd's URL with the API token in `$OVERLORD_STATE_DIR/api-token` (neither when no overlordd ever ran on the host:
omp then reports that one server as failed). That omp is no session, so `/api/mcp` lists it no tool: its `overlord`
server is empty. Code: `src/omp.rs`, `src/cli/omp.rs`, `src/mcp_auth/`.

## How the pieces talk

Every session, the main session included, calls overlord through its profile's MCP tools. The agent's hooks, the
daemon's jobs and scripts use the HTTP API. The user uses the CLI.

The daemon runs every session's agent itself and talks to it over the child's stdin and stdout (omp's `rpc-ui` mode).

### The `overlord` CLI

The verbs are a thin client of the daemon (overlordd): the user's shell and scripts run them, and sessions call them as
MCP tools. Code: `src/main.rs`, `src/cli/`; `src/cli/tree.rs` holds every verb and its help.

### The daemon and its HTTP API

`overlord daemon` runs the scheduler, the job queue consumers and the HTTP API on `127.0.0.1:7380`
(`OVERLORD_API_PORT`; `OVERLORD_API_HOST` for another address). Its routes are under `/api/`, its contract the
committed `openapi.json` (`just openapi` rewrites it).

Every route needs the bearer token in `$OVERLORD_STATE_DIR/api-token` or a passkey session. A session's client token,
minted at its spawn, runs its verbs through `POST /api/verb` and `POST /api/mcp` and opens only the live-check reads
(`src/api/session_reads.rs`), each audited as the session. Browsers may call the API from the web origin and
`OVERLORD_WEB_ORIGINS` (CORS, credentials). Code: `src/daemon/`, `src/api/`.

### Host alerts

Anything that can make an HTTP request can put an alert on the panel: a watcher in the container, a host script, a
webhook relay. It shows in every workspace's Alerts band with a Dismiss button and tells no session.

```sh
curl -fsS -X PUT -H "Authorization: Bearer $(cat "$OVERLORD_STATE_DIR/api-token")" -H 'Content-Type: application/json' \
  -d '{"what":"disk almost full","why":"87% of /var/lib/docker","ttl_seconds":600}' \
  http://127.0.0.1:7380/api/host-alerts/disk-full
curl -fsS -X DELETE -H "Authorization: Bearer $(cat "$OVERLORD_STATE_DIR/api-token")" http://127.0.0.1:7380/api/host-alerts/disk-full
```

`key` is yours (letters, digits, `.`, `_`, `-`, up to 64): the same key renews one alert. `ttl_seconds` (1 to 86400) lets
the alert lapse if you stop renewing it; without it the alert stays until you `DELETE` it. A dismissed alert stays
hidden until its episode ends (cleared or lapsed) and the key is raised again. `docker/mem-guard` is one such caller: it
pauses cargo builds before the container runs out of memory and raises `memory-pressure` while they are paused.

### Sessions run under the daemon

`overlord daemon` runs every session's agent, the main session's included, as its own child: omp
(`omp --mode rpc-ui`). It keeps them in `$OVERLORD_STATE_DIR/session-host.json` (0600): each session's start
spec, the session file it runs and its last child's pid. One daemon hosts a state dir at a time
(`session-host.json.lock`); a second one refuses to start.

Each child gets its own temp directory as `TMPDIR`, `TMP` and `TEMP`: `$OVERLORD_STATE_DIR/session-tmp/<session>.<random>`,
mode 0700 under a root of mode 0700, so sessions never overwrite each other's scratch files. It outlives a crash, a
daemon restart and any relaunch on the same session file (`main restart`, a model change); the end of the session (its
close, its retirement, its ticket's close, a restart on a fresh session) deletes it, and the daemon's start deletes
those no kept session owns once they are an hour old.

At its start the daemon reads that file, stops any child a previous daemon left running, drops the forms those children
raised, and, once its API listens, starts each session again on its session file (`--resume`): a turn the stop cut
continues. A daemon stop (launchd, `launchctl kickstart -k`, SIGTERM) stops the children at once, keeping them in the
file. An upgrade first asks the daemon to stop them at a quiet point (`POST /api/upgrade/quiesce`, its bearer token
alone): once no session runs a tool call, at most 15 minutes, after which the calls still running are cut. A daemon
that no restart reaches within 2 minutes of that stop exits by itself, so its supervisor starts it and the sessions
resume.

The web app's menu has Restart overlord (a confirmation first; the user's session alone, audited as `overlord.restart`):
`POST /api/restart` answers 202, and the daemon stops every child at once as on SIGTERM and exits, so the supervisor
below starts it again and the sessions resume. A restart is refused while an upgrade runs (the upgrade restarts overlord
itself). `GET /api/restart` answers this run's `started_ts`, which the web app polls until a later run answers.

The core LaunchAgent's supervisor restarts `overlord daemon` on each exit (1 s, doubling to 30 s, back to 1 s after a
minute up).

Code: `src/rpc/hosting.rs`, `src/rpc/supervisor/`, `packaging/macos/supervise.sh`.

### MCP tools for sessions

Each session's tools are named `mcp__overlord_<verb>`. `POST /api/mcp` (Streamable HTTP: JSON answers, no session id;
`GET` and `DELETE` answer 405, which a session's token may send, unaudited) serves a session token its profile's
curated catalogue: `tools/list`, and `tools/call` through `POST /api/verb`'s dispatcher, the tool's text being the
verb's stdout. omp reaches it through its `overlord` entry in `mcp.json`, with `OVERLORD_URL` and the session's
`OVERLORD_TOKEN`; any other token (the API token, the user's client token) gets an empty server, not a refusal. omp
presents the tools as bash commands, not as request schemas. The merge guard refuses those verbs in a session's shell
(rule `overlord-tool`).

Code: `src/cli/tools.rs`, `src/api/routes/mcp.rs`.

### The agent's hooks

The hooks are overlord's TypeScript extensions (`extension/`), embedded in the binary and written to
`<overlord root>/omp/extensions/` at each omp start. Code: `extension/`.

- **overlord-peers** names each session's omp after its session, so `agent://peers?all` lists sessions by name, and
  refuses a session switch while a turn runs ([Messages between sessions](#messages-between-sessions)).
- **overlord-merge-guard**, in subagents too, refuses before it runs any merge or push to a protected branch the user's ladders
  (`merge.admin`, `guard.push`) do not allow, from every session overlord started, the main session included.
  A refusal is one line telling the session what to do instead; nothing is counted or reported. What the guard cannot
  see is in its header. Code:
  `crates/overlord-core/src/guard/`, `src/guard/`.
- **The processing queue's hook** refuses a build, test or linter launched in a session's root bash (the main session's
  excepted) and runs it through the `run_process` tool instead ([The processing queue](#the-processing-queue)).

The main session's `ask` (a form kept for the user, whose answer is her next message) and `ticket_card` are the agent's
own tools, from the extensions.

### Messages between sessions

Sessions reach each other over omp's IRC. Every session's omp shares one mesh, held by the daemon overlord points
`OMP_DAEMON_DIR` at (`<overlord root>/omp/root/run/daemon`), and overlord unsets `OMP_DAEMON_TCP`, so no omp outside
overlord joins it. `overlord-peers` names each omp after its session, so `read agent://peers?all` lists them, one line
`agent://<pid> (<status>): <name>` each; a session messages another with `write` to its `agent://<pid>`, and the
message starts that session's turn. Who may message whom is the briefs' rule `peers` (`src/swarm/peers.rs`); nothing
enforces it.

What overlordd and the verbs tell a session is a notice, reading `[<tag>] <subject>`, then `from <who>` (`overlord`, the
calling session, or the user for the panel), then the body. overlordd joins the same mesh as a peer titled `overlord`
and sends the notice as an IRC message to the session's omp, so the session reads it as `Incoming IRC message from
agent <pid>` and the web chat draws it as a message from overlord, never as the user's: an idle session wakes on it, a busy
one takes it at its next step. When the mesh cannot carry it (no daemon, a refusal, overlordd's own budget of 20
notices per session's omp in 10 minutes, which the receiving omp enforces too), the notice is a follow-up prompt
instead, and overlordd logs why. A message a session writes to overlord is refused. A session whose child is not
running refuses a notice; a caller that must not repeat a notice keeps its own mark. The main session gets only the
notices it must act on (a question for her, an alert, a provider incident, a merge that needs her,
anything from the user); overlordd logs the others. A ticket's start stays a prompt. Code: `src/notice.rs`, `src/mesh.rs`,
`extension/overlord-peers.ts`.

### The processing queue

The queue admits one Mac's builds, tests and linters, every workspace's, by CPU and RAM. Capacity is the host's less a
reserve for macOS and a baseline per session in a turn (idle sessions cost nothing); each process is priced by its
command's load. Order is strict FIFO.

The daemon runs one admission pass a second over `$OVERLORD_STATE_DIR/processes/`: one request file per process, and
the files are the whole state. `processes.enabled` is off by default: a command then runs at once, as it does with no
daemon. The panel's Processes page, shown only while the queue runs, shows and cancels runs. Code: `src/processes/`,
`extension/overlord-processes.ts`, `web/src/features/processes/`.

### Prompts

overlord's system prompts are embedded in the binary as shipped defaults:

- `common`: what is true of every session (its identity, its workspace, the main session's name and how to reach it,
  and that it reads `overlord voice` before it speaks for the user);
- `merge`: the merge procedure, read by every session but the main one and a documentalist;
- the profiles' prompts: `lead-system` and `lead-personality` (the main session's mechanics, then its voice), `worker`, `documentalist`, `reviewer`, `orchestrator` and `sweeper`;
- `voice`: the user's own voice text, which `overlord voice` prints after its fixed rules; an install that kept its
  Voice in Vigie's old `voice` prompt has it carried once into this one at overlordd's start;
- the footprint-rank, watcher-state and chat-titles prompts. The reply-draft, scout-scan and
  calendar-order prompts are Vigie's (`overlord prompt` reads and writes them through Vigie while it is on).

The prompts of a session's stack but the Lead Personality are ruled: TOML (`templates/*.toml`, read by serde in
`src/swarm/prompt_doc.rs`) with an optional `[header]`, `[[rule]]` entries (`id`, `text`, an optional `when =
"user_unnamed"`, optional `[[rule.example]]` with `kind = "pass"|"fail"`) and an optional `[footer]`. Each text is a
template; every role renders it with one value set (`KEY`, `WORKSPACE`, `W` and its alias `S`, `w`, `MAIN`,
`PEERS_START`, `SOURCE`, the workspace's words). `overlord prompt list` gives each ruled prompt's rule count (`rules`: `total`, `withExamplePair`).

The user edits the prompts a role reads in Settings → Roles: each part of the role's stack in reading order, its
header, rules (with their pass and fail examples) and footer, as the workspace's layer over the shipped part; a part
several roles read asks to confirm the roles and sessions a save reaches. The prompts no session reads are overridden
whole beside it: Settings → Task prompts (the watcher state, the command footprint, the chat titles and, while Vigie
answers, Vigie's reply draft, scout scan and calendar order) and Settings → Voice, each row saying what reads it and
when. They are stored in `prompt_overrides`, never in the installed tree. `overlord prompt set|unset` writes either
kind; a ruled prompt's text must read as its TOML. An override runs until reverted; one written against an older
default is flagged.

A session's prompt is one file under `$OVERLORD_STATE_DIR/briefs/<key>/sessions/`: a fixed section overlord writes (how
to read the prompt, which rule wins, the brief's version; no setting edits it), the common prompt, the merge procedure
when it reads it, then its brief (its profile's prompt), passed as the agent's one `--append-system-prompt`, which the
agent reads once, at its start; `overlord brief` prints it. Saving any prompt a session's file holds (or a rule, or an
upgrade that changes one) rewrites every such file and bumps the workspace's brief version; each running session whose
rules changed gets a `[brief] Re-read your brief` notice naming them: at once, or an idle worker or documentalist at its
next dispatch. Settings names each prompt's readers. Code: `crates/overlord/templates/`, `src/prompts/`,
`src/swarm/prompt_doc.rs`, `src/swarm/rebrief.rs`.

## The web app

The SPA in `web/` (React, TanStack Router and Query, shadcn/ui) uses a client generated from `openapi.json`. Its pages:

| Route | Page |
|---|---|
| `/` | the main session's chat |
| `/sessions` | one row per session: the main session first, then the worker sessions with their open tickets nested under each, then the reviewers and the orchestrator; `?ticket=<slug>` opens a ticket beside it |
| `/sessions/<name>` | a chat with any session, the agent's commands and models in its composer |
| `/settings` | every setting ([Settings](#settings)) |
| `/setup` | checks the host, then creates and configures a workspace for a project that has none (`POST /api/workspaces`) |

The daemon serves the build at `/` from `OVERLORD_WEB_DIST`, else the install's `web/dist`, when it holds an
`index.html`. `just web-dev` runs Vite on `:5173`, proxying `/api` and `/lavish` to the daemon.

Every page holds one change stream, `GET /api/stream?project=<workspace>` (SSE; the passkey cookie, or a bearer). While
one is open, overlordd takes each topic's read on a 1 s tick, for the host and for each workspace a stream watches, and
sends `changed` with the topics whose answer moved; the page reads those queries again. No page polls.

| Topic | Follows | Taken every |
|---|---|---|
| `snapshot` | `GET /api/snapshot` | the workspace's `panel.interval`, in whole seconds |
| `sessions` | `GET /api/sessions` | 1 s |
| `todos` | `GET /api/todos?limit=0` (the Inbox's counts) | 1 s |
| `processes` | `GET /api/processes` | 2 s |
| `status:<session>` | `GET /api/sessions/<session>/status`, for every session of the workspace | 1 s |
| `titles:<session>` | the session's model-written titles: a batch ended | 1 s |
| `artifact:<id>` | the artifact's file (mtime and size), for each open artifact a viewer framed in the last 2 minutes | 1 s |
| `upgrade` | `GET /api/upgrade` | 1 s |
| `mcp-auth` | the agent dir's `mcp.json`, and a counter a completed MCP login moves | 1 s |
| `preflight` | `models.yml`, `overlordd.json`, Mimic's key file and the session homes' count (the preflight itself runs only when the page reads it); `mimic` moving also re-reads it | 5 s |
| `usage` | `GET /api/usage/status` | 15 s |
| `mimic` | `GET /api/mimic` | 15 s |

A `ping` event every 15 s keeps the stream open; one silent for 35 s is dropped and opened again, and a reopen reads
every query again. While the stream stays down 30 s, the page says "Overlord isn't answering" and the rail's footer "Not
answering". A chat's own stream, `GET /api/sessions/<name>/events`, is apart. Code: `src/api/stream.rs`,
`src/api/topics.rs`, `src/api/routes/stream.rs`, `web/src/features/shell/useChangeStream.ts`.

### Sign-in: passkeys only

`/api/auth/*` accepts passkeys only, verified by webauthn-rs; the browser must speak the platform's
`PublicKeyCredential` JSON (Safari 18.4, Chrome 129, Firefox 119 or later). There is one subject
(`OVERLORD_WEB_SUBJECT`), one passkey domain (`OVERLORD_WEB_RP_ID`), and one origin, the first of
`OVERLORD_WEB_ORIGINS` (`localhost` and `http://localhost:<port>` by default). Both are settable in `overlordd.json`,
so a tailnet name such as `tailscale serve`'s survives a reinstall.

`OVERLORD_ADMIN_CONTACT` (env or `overlordd.json`) is a link (`slack://user?team=T…&id=U…`, `mailto:…`, `https://…`) to
whoever hands out Mimic's address and key: the web setup offers it as "Ask your administrator" while Mimic is not set up.

The sign-in page offers enrollment with the token (see [Before you start](#before-you-start)) while no passkey exists
(`GET /api/auth/enrollment`). Sessions last 12 h, in SQLite. A session's mutations need its
Origin and `x-overlord-csrf`; each action writes a row in `web_audit`; a store that cannot be read answers 503.

Code: `src/api/routes/auth.rs`, `src/api/session_auth.rs`, `src/api/auth/`, `src/api/static_files.rs`.

### The chat's file panel

A path a session writes (absolute, `~/…`, or relative to its working directory, with `:line`) becomes a link once
`POST /api/files/resolve` says it may be read. It opens beside the chat: resizable, full screen, downloadable.

`GET /api/files/read` serves the user's session only, and only files under the state dir, the worktrees, the workspaces'
directories and the temp dirs (links resolved). It never serves a credential, key, `.env`, sops file, or the state
dir's tokens and db. Text goes out as plain text, nosniff and sandboxed; views are cut at 2 MB, downloads go up to
200 MB. Code: `src/api/files.rs`, `src/api/routes/files.rs`, `web/src/features/files/`.

### The installed app (PWA)

The web app installs as Overlord on a phone or a Mac (Settings → Install app: the browser's install dialog on Chromium,
Share → Add to Home Screen on iOS Safari, File → Add to Dock on macOS Safari) and opens standalone on the last
workspace.

A production build's service worker (`sw.js`, never the dev server's) caches the app shell only:
`index.html`, the entry chunks and stylesheets, the manifest, icons and theme script, and each hashed `/assets/` file
once fetched. It never caches `/api/*` (reads, the SSE streams, auth), `/healthz` or itself. A page load goes to
overlordd first and falls back to the cached shell only when the Mac does not answer within 4 s; the shell then says
"Overlord can't reach your Mac" and retries.

Each build hashes its shell into the worker's version. The page asks for a new worker when it comes back into view and
every 30 min; the new worker takes over at once, and a page drawn by the old build shows "Update available — Reload"
(the old build's cache stays one version for its lazy chunks). **Kill switch:** open `/sw-reset` to unregister the
worker and drop its caches.

overlordd serves `sw.js` `no-store` with `Service-Worker-Allowed: /`, and the manifest as `application/manifest+json`.
`bun run icons` draws the icons from `web/public/icon.svg`. Code: `web/src/sw/`, `web/src/pwa.ts`,
`web/vite-plugin-pwa.ts`, `web/public/manifest.webmanifest`, `web/scripts/icons.ts`.

### The usage bar

Every page shows Mimic's status line (`parts()`, vendored in `web/src/features/usage/mimic-status.ts`), read from
`GET /api/usage/status` each time the change stream's `usage` topic moves (overlordd reads Mimic every 15 s while a page
is open). That route relays Mimic's own `GET /status` cut to its `Status` fields: on its control API when Mimic runs on
this host (`http://127.0.0.1:<port>` with the token, both from Mimic's
`~/Library/Application Support/SherpasProxy/control.json`), else on its gateway at `mimic.url` with the gateway key
(Mimic 1.7.0 and later serve `/status` and `/requests` there), so an overlordd on another host or in a container shows
it too. The token, the key, account ids and routing never leave the daemon. When Mimic does not
answer, or does not serve `/status`, there is no status: Mimic is the only source of usage figures. Settings → Models
shows Mimic's card (address, whether it answers, the models it lists; `GET /api/mimic`). Code: `src/usage/status.rs`,
`src/mimic/reads.rs`, `src/mimic/control.rs`, `src/mimic/state.rs`, `web/src/features/usage/`.

## Sessions, tickets and reviews

### The main session stays quiet

The main session writes to the user only to answer what they asked, briefly, or to tell them something critical: production,
security, data loss, a harmful merge or deploy. What is theirs to do or decide becomes a Keep in mind note. It sends no
report of a ticket started, finished, merged or dispatched, no recap and no offer (its Lead System,
`crates/overlord/templates/lead-system.toml`, rule `quiet`).
When it does write, a reply is the result first, 2-3 sentences and about 50 words, with no heading, label, list or
closing line, unless the user asked for detail; `just concise-reply-eval` scores that on a fixed set of scenarios
(`scripts/concise-reply-eval/`).

overlord sends it no notice of a close or a note and no digest. Sessions message it only a `QUESTION:`, `BLOCKED:` or
a deliverable line (the brief's `ticket` and `reply-lines` rules).

### Sub-agents

The main session does quick work itself, gives bounded research or checks that read more than a few files (a diagnosis,
a code or log survey, a draft, a second opinion) to omp sub-agents (its `task` tool, read-only by default) and keeps
only their conclusion, and sends work that needs a pull request, a build, tests or a branch of its own to a worker
session (its Lead System, rule `delegate`). A worker session may use sub-agents for the parallel parts of its own ticket,
inside its own worktree and branch; it stays responsible for the ticket's gate, push and merge (the brief's rule
`splitting`). A sub-agent never opens a pull request, requests a merge, creates a worktree or a branch, or merges or
pushes (the merge guard refuses it as it refuses the main session), and it finishes inside its parent's turn.
Separate tickets still go to the main session as a `QUESTION:` line.

### Tickets

A ticket is open until its session or the main session closes it (`overlord subject close`): a merged pull request
never closes it, since a ticket may carry several pull requests, in several repositories, and steps after a merge (a
release, a check, a follow-up run). The `prs` pass records its pull requests as links (`task_links`) by head branch,
`Ticket: <slug>` body line or stack. An idle session on a ticket whose pull requests all merged is nudged toward its
next step or `subject close`, then the main session is told (`src/supervisor/tickets.rs`); only a documentalist's
ticket, which has no pull request, closes itself once its session was idle `tickets.documentalist_close_after_idle`
minutes (default 60; `src/swarm/self_close.rs`). A ticket carries no profile, pipeline or step. A worker session lives
as long as its ticket: `overlord dispatch` with no `--to` spawns a session for it, `--to` names only a session holding
no open ticket, and the close retires the session (`src/swarm/retire_on_close.rs`); the main session, the orchestrator
and the reviewers are never retired by it. A ticket has one of two session profiles, picked at dispatch (`overlord dispatch --profile worker|documentalist`, `worker` by default). The `worker` delivers: a worktree and branch, commits, a pull request, a merge slot, a review, a merge. The `documentalist` produces reports, documents, lavish artifacts, research and audits and iterates on them with the user: it runs in a scratch directory under the session's state, reads repositories in place, and its ticket has no worktree, branch or pull request. Its tool set holds no merge verb, its prompt (`documentalist`) puts finding the truth before pleasing the user and tells it to use the `research` and `cite-or-refuse` skills (the Lead and the documentalist load them by default; `sessions.skills.<profile>` denies them to the worker, reviewer, orchestrator and sweeper, and `refine-document`'s pass 2 runs without `cite-or-refuse` for a worker), and the guard refuses `git commit`, `git push`, `git add` outside a scratch area, `gh pr` writes and `gh api` writes with the reason and what to do instead. It is not nudged toward a pull request, and its ticket closes by `subject close` or once its session was idle `tickets.documentalist_close_after_idle` minutes (default 240; `src/swarm/self_close.rs`). To turn its work into a change, the main session dispatches a `worker` ticket with `--follows` naming it. A ticket is never queued behind another, and a follow-up is a new ticket:
`--follows <slug>` puts the earlier ticket's last watcher summary, notes, pull request and session file path in the
new session's first prompt (`src/swarm/handoff.rs`). A session's notes (`overlord subject note`) are the ticket's
record (`overlord subject show`), sent to nobody. Each role (main session, worker, documentalist, reviewer,
orchestrator, sweeper) has a model and an effort level (Settings → Roles → Model, `PUT /api/roles/{role}/model`, the
`role_models` table; either unset follows the main session's): a new session of the role starts on them, passed to omp
as `--model provider/id:effort`, and a live session keeps its own (`src/role_models.rs`). `overlord session
set-model` relaunches any session, the reviewers and the orchestrator included, on another model in place.

**Ticket alerts:** the daemon never writes a ticket. Each minute it reads the ticket branch's pull request from GitHub
(`src/swarm/pr_facts.rs`); reconcile (`src/swarm/reconcile.rs`) then keeps one `subject_alerts` row per fact that needs
the main session: a stall, a released wait its session never moved on, a session that never started its ticket. The
same pass clears the row once the fact is gone, naming why, and the alert pass tells the main session both.

**Artifacts.** An agent publishes an HTML artifact with `overlord lavish <file>`; the file lies in its ticket's worktree
(a session without a ticket: its working directory). Lavish serves the file's whole directory tree, dotfiles included, so
keep each artifact in its own folder, `.lavish/<name>/index.html` (lavish's own habit), never at the root of the
worktree. An artifact is live while its ticket is open. When the ticket closes, its close hook archives the ticket's
artifacts (`src/lavish/archive.rs`): one still open ends, then `lavish-axi export` writes one self-contained file to
`$OVERLORD_STATE_DIR/artifacts/<workspace slug>/<id>/index.html`, a folder of its own, and the artifact points there. An
export that fails leaves the artifact `ended` and logs `close <slug>: archive artifacts: …`; the viewer then says the
file is gone. The daily `artifacts-clean` cron row (job `artifacts.clean`, `src/lavish/clean.rs`) deletes an artifact,
and its archive folder, 30 days after it ended.

### Scouts and the to-dos

Vigie runs the scouts (a source switched on: `slack`, `gmail-work`, `gmail-perso`, `whatsapp`, `imessage`), the follow-ups, the reply drafts and every to-do list; Overlord only forwards to it while `vigie.enabled` is on.
`overlord scout enable|disable|sources|add|remove|show|prefilter-report`, `overlord todo …` and `overlord notify` run on
Vigie (`POST /v1/verb`, after Overlord's gates: the main session creates and sets levels, the user alone answers a follow-up),
its schedules (`scout-scan:<source>`, `notify-sync`) are listed and switched with `overlord cron`, and `overlord stop`
and the `panel.section.todos` flag pause its scouts (`scouts.paused`, for the home workspace). A to-do's ticket links
live in Vigie: `overlord dispatch --todo <id>` queues `ticket.opened`, `overlord todo link|unlink` call its link routes.

### The reviewer pool

Every review goes to overlord's reviewers, sessions with profile `reviewer` that only review, so a worker session is
never interrupted. The daemon keeps `reviewers.pool_size` of them running (default 3, slots `1..N`, on the reviewer
role's model): it spawns a missing slot, respawns one whose session is gone two ticks in
a row, and retires idle extras.

A merge slot's attached head is a request in `review_requests`, handed in FIFO order to the reviewer idle longest. A
request pinned to a reviewer (the one that read the PR's earlier head) goes to that reviewer at once, even while it holds
another review; a pin on the author or on a dead reviewer is ignored. With none idle an unpinned request waits, and goes
out the moment one is (on its verdict or the minute's tick). A request waiting past `reviewers.queue-minutes` (default 5)
is told once to the main session, and the pool retries a failed spawn after a minute instead of ten. A newer head of the
same PR closes the older request ("superseded by request N"). A reviewer that dies or hangs mid-review has its requests
taken back to the head of the queue, their wait counted again from there. `overlord merge attach --reviewer` names a pool
reviewer; the main session is no default reviewer. `overlord reviewer show` lists the pool and what waits, with the
minutes each request has waited; the web panel draws one row per reviewer. Code: `src/reviewer/`.

A reviewer that holds a review and says nothing is watched, not waited on. One whose turn has ended (idle, its child
running) with no verdict on a request's head for `reviewers.idle-held-minutes` (default 3) is told once to record it in
its own session; still idle the same time after that, the request goes back to the head of the queue, that reviewer is
passed over for it while another live one exists, and the main session is told once. A verdict at any point settles it.
The nudge is spent once: a reviewer that works afterwards and goes idle again is taken back after one more idle window,
with no second warning. A reviewer still *working* on its first-held review (a re-review pinned to it queues behind its current one, and is
weighed only once the reviewer reaches it) past `reviewers.working-held-minutes` (default 30) is reported to the main
session like a stalled ticket (`supervisor::stagnation`), escalated once and never nudged mid-turn. `reviewer show` and
the panel's pool row say how long each held review has gone without a verdict, and a waiting slot's plan line names the
reviewer and the minutes (both settings under Settings → Sessions).

### Merge slots

Overlordd merges nothing. A session that knows it will open a pull request orders a **merge slot** at once
(`overlord merge order`, the tool `merge_order`) and gets its number, `#452`, as at a counter; the standing
**orchestrator** session keeps the queue and calls slots in order (`merge call`). Only a session whose slot is
`called` and unexpired may run `gh pr merge`, and only for that slot's pull request: the guard opens the command for it
alone. The session rebases, waits for its local gate on the rebased head, and merges with `--match-head-commit`; the
shared prompt `templates/merge.toml`, which every session but the main one and a documentalist reads, says how.

On the owners listed in `merge.conventional-owners` (a per-workspace setting: until it is set, even to empty for none, a squash merge is refused naming it) every squash merge lands a Conventional Commit subject, the
line release-please writes the changelog from (`overlord_core::conventional`). `merge attach` and `merge call` refuse a
pull request whose title is not `<type>(<scope>): <description>`; the call notice's command carries
`--subject '<title> (#n)'` and a `--body` of release-please footers: the body's `BREAKING CHANGE:` lines, one nested
commit per `Changelog: <type>(<scope>): …` body line, and on a merge train one per carried pull request. The guard
refuses a called squash whose `--subject` is missing or not conventional (rule `gh-pr-merge-subject`).

`gh pr merge --admin` skips the code-owner review a merge waits for, so it follows the user's ladder (`merge.admin`, Settings
→ Merge; main only, never a session's). `on` refuses it always. `ask-every-time` refuses it until a yes on that pull
request, which its merge spends. `ask-until-revoked` and `ask-once` take one yes for the repository, the first lapsing
after `merge.admin.window-minutes` (24 h) and either ending on `merge admin revoke`. `off` lets any pull request through
with `--admin`. A session asks with `merge admin ask` (`overlord merge admin ask --repo … --pr …`); whatever the level,
the pull request still needs its called slot, `--auto` stays refused, and every merge let through is recorded on its
ticket (`pr_merged`, "the code-owner review was skipped").

A plain `git push` to a protected branch (main, master, the remote's default) follows the same ladder on the setting
`guard.push` (Settings → Merge; main only; default `on`: refused, as it always was), with `guard.push.window-minutes`
for `ask-until-revoked`. A yes names a repository (`owner/name`, a github.com remote), a branch and the session that
pushes: under `ask-every-time` it is spent by the push it lets through, under the other two it covers that branch until
it lapses or is revoked, and `off` lets every plain push through. A session asks with `merge push request`; the main
session gives the yes (`merge push ask`) on the user's word. A force push (`-f`, `--force*`, `+refspec`, `--prune`), a
branch deletion, a refspec pattern, `--all` and a remote the guard cannot read as a github.com repository are refused at
every level. Each request, yes, end and push is on the session's ticket and in `protected_push_event`. Rules stay in the
Rust guard (`overlord_core::guard::rules::git`); the omp extension only calls `overlord guard check`.

GitHub calls for a repository use the `gh` account the per-workspace setting `github.accounts` (`owner=account,…`) names for its owner; a merge slot on an owner it does not list is refused, naming the setting, never run on the active account. Reads fall back to the signed-in accounts. The merge method is read from GitHub at each use (squash when the repository allows it, else a merge commit, else a rebase) and never stored. `merge.deploys` (`owner/repo` or `owner/*`, empty by default) lists the repositories whose merge deploys: such a merge never goes ahead of its review, and the question under `ask` says it deploys.

**`merge.auto-merge`** (`yes`, `no` or `ask`; Settings → Merge, main only; default `no`, read at each call) is the one switch that decides whether the orchestrator calls a ready slot, for any repository and base. `yes`: it calls as below. `no`: no slot is called, each waits for the user, and the plan and the board say so. `ask`: overlord raises a HIGH note for the user as a slot becomes callable (its pull request, its base, and whether a merge there deploys, with the command that approves it), the orchestrator waits, and `merge call` is refused until `merge approve --slot` (the main session on the user's word, or the user) approved that head; the approval is spent by the call, so a call that ran out is asked again. A pull request whose base is not its repository's default branch is a slot like any other: the board shows its base and the default branch, and it is merged only when `merge.auto-merge` lets it be called. The earlier per-repo, per-base lane switches (`merge.enabled.<repo>#<base>`), the lane facts and the per-repo `merge.repo.*` account and method rows are gone: migration 71 turned a workspace whose lanes were on into `ask` (else `no`), moved a stored account to its owner's `github.accounts` entry (an owner already listed keeps its account), dropped a stored method, renamed `merge.default-off` to `merge.deploys`, and left one line on the board saying so until the user sets the option.

| Verb | Who | Does |
|---|---|---|
| `merge order --repo --base --branch --areas --size --eta-minutes --depends --note` (`--id` or `--slug` names the ticket) | the ticket's session, the main session | Reserves a slot `ordered`, before any pull request exists, and links the ticket to that repository by a pending link on `--branch` (default: the worktree's branch when it is a checkout of the repository, else `feat/<slug>`); prints its `#n`. The slots pass attaches the open pull request of that branch itself, within a minute, and tells the session (or why it cannot: not the ticket's, a title that is no Conventional Commit header). |
| `merge attach --slot --pr [--reviewer]` | the slot's session, the main session | For a pull request on another branch than the slot's (the slot's own attaches itself): reads it off GitHub, records its head, asks the pool for its review; the slot is `preparing`. |
| `merge update --slot [--ready [--ci-override <reason>]] [--head] [--areas] [--size] [--eta-minutes] [--depends] [--note]` | the slot's session, the main session | `--ready` once the gate is green on the attached head (it requeues an `expired` slot too); it is refused while a check on that head is red or still running, naming each check and its link. `--ci-override` is the logged exception (a CI outage, a check the pull request cannot affect): refused while a check still runs, it covers the checks red then and no other, and is told to the main session and the orchestrator. A ready slot whose head turns red goes back to `preparing` (`ci-red` event) and a review is not dispatched for a red head. `--head` after a push; the rest change what the plan reads (an empty `--depends=` or `--areas=` clears them). |
| `merge cancel --slot [--note]` | the slot's session, the main session | The merge is no longer needed; the slot leaves the queue. |
| `merge status [--json] [--repo]`, `merge plan [--json]` | everyone | The board (every live slot by repository and base in calling order), and the order the orchestrator calls in with why each waiting slot waits. |
| `merge call --slot [--ttl-minutes]`, `merge extend --slot [--ttl-minutes]` | the orchestrator only | Calls a `ready` slot (under `merge.auto-merge` `ask`, once approved); renews a live call. |
| `merge approve --slot` | the main session, the user | On the user's word, approves the call of a ready slot's head under `merge.auto-merge` `ask`; refused under `yes` and `no`. |
| `merge allow-mass-deletion --slot --reason` | the main session, the user | On the user's word, lets a slot land a head whose tree deletes the repository (see below); logged and told to its session and the orchestrator. |
| `merge revoke --slot --reason` | the orchestrator, the main session, the user | Takes a call back, telling its session why. |
| `merge waive --slot [--dependency] --reason` | the orchestrator, the main session, the user | Drops a dependency a slot waits on (a cycle, a stalled holder, one set by mistake); the reason is logged in the slot's history and told to its session. |
| `merge admin ask --repo --pr --session` | the main session, the user | On the user's word, gives a session a `--admin` yes: the pull request's under `ask-every-time`, its repository's under the two lasting levels. |
| `merge admin request --repo --pr` | the session that holds the slot | Asks the main session for a `--admin` yes; gives nothing. |
| `merge admin revoke --repo [--session]` | a session (its own), the main session, the user | Ends a yes; `--session` names whose, for the main session and the user. |
| `merge admin status [--json]` | anyone | The level, its window, and every live yes. |
| `merge push ask --repo --branch --session` | the main session, the user | On the user's word, gives a session a yes to `git push` to a protected branch of a repository. |
| `merge push request --repo --branch` | a session | Asks the main session for that yes; gives nothing. |
| `merge push revoke --repo [--branch] [--session]` | a session (its own), the main session, the user | Ends a push yes. |
| `merge push status [--json]` | anyone | The push level, its window, and every live yes. |
| `merge train declare\|end\|add\|drop` | see below | Trains of slots. |

A slot is a row of `merge_slot`, `ordered`, then `preparing` once its pull request is attached, `ready` once its gate is
green, `called` while the orchestrator's call lasts, then `merged`; an `expired` call (its deadline passed) is `ready`
again when its session runs `merge update --ready`, and `cancelled` ends a slot nobody needs. `merge_event` is its log.
Slot numbers are per workspace, increasing, never reused. A call is refused unless the slot is `ready` with a pull
request attached, its head is the PR's current head, `merge.auto-merge` lets it be called (`yes`; `ask` once approved; never `no`), its review gate passes, its `depends` slots
merged, no other slot of its base is called whose files this one changes (and its body names no `Depends on` pull
request while another is called), it rides no merge train (the train's own slot is the one called), and its session is
not the orchestrator itself. The review gate passes
on an approving verdict on that head or on an earlier head of the PR with the same patch: each head's three-dot diff is
read once into `merge_head_facts` (patch id, files, changed lines; `src/merge/facts.rs`), so a rebase that changes
nothing the reviewer saw keeps its verdict. It also passes, with the verdict still pending, on a low-risk head of a repository
that deploys nothing and that `merge.async_review.repos` names (empty by default: no repository merges before its review until it is set): one that touches no
`merge.async_review.protected` path (auth, guard, merge, review, access control, API, RPC, Mimic, secrets, tokens, migrations, skills, packaging; a pattern without `/` matches a file name anywhere) and either changes only
`merge.async_review.allow` paths (docs, tests, styling) or at most `merge.async_review.max_lines` lines (default 100).
Such a slot is called `async_review`; its review follows the merge, and a `changes` verdict on it opens a follow-up
ticket for its session (unassigned, and the main session told, when that session is gone), plus a revert pull request
when the reviewer marks it `--severe` (`src/merge/followup.rs`). A call lasts
`merge.ticket-ttl-minutes` (default 20); only the orchestrator calls or extends, and the main session never does.

**Mass deletions.** A head whose tree deletes the repository is refused at `merge update --ready`, at `merge call` and
at the called session's `gh pr merge` (the guard asks overlordd, `overlord guard merge-head`, for the head its
`--match-head-commit` pins): against its base's tip, its tree holds no file, keeps less than half of the base's files
that are not images, or loses every root entry of a protected pattern the base has (`Cargo.toml`, `crates`,
`packaging`, `.git*`): deleting every `.git*` entry at the root (`.github`, `.gitignore`, `.gitleaks.toml`…) is
refused, keeping one passes. Trees are read from GitHub (`git/trees/<sha>?recursive=1`), three reads per check and
never in a pass; a tree that cannot be read refuses, and `--head` must be 7 to 40 hex digits. The refusal names the
counts and the pull request's `+/−` and how to rebuild the head. Deleting images, or less than half of the rest,
passes: a cleanup is not a wipe. `merge
allow-mass-deletion --slot --reason` (the main session on the user's word, or the user) lets every head of one slot
through, logged as a `mass-deletion-allowed` event (`src/merge/mass_deletion.rs`).

**The plan.** `merge plan` is the order the orchestrator calls in: called slots first, then ready ones, small before
large, then oldest; a ready slot whose `areas` meet an earlier ready or called slot of its base waits behind it. A slot
whose pull request is not attached yet never defers a ready one: overlap orders only slots whose pull requests exist.
Preparing and ordered slots follow, so the board shows where work in flight will land. Out of the order, each with its
reason: `merge.auto-merge` being `no`, one whose `depends` are not all merged or cancelled (a cycle is said so, and
`merge waive --slot [--dependency] --reason` drops one, logging the reason in the slot's history), and one riding a
merge train. Which
slot is called when is the orchestrator's policy, not the daemon's: the daemon refuses only what the call rules above
refuse.

The daemon's `slots` pass runs every round and settles each live slot on what GitHub says: merged (`merged`; a merge
outside a call is logged `merged-outside`; the merged pull request's reports pin themselves in the user's Documents),
closed (`cancelled`), a call past its time (`expired`, told to the session and the orchestrator), or an attached head
that moved (`head-moved`: the slot is `preparing` again and its review asked again unless the new head keeps the
patch). Each check that fails on a live slot's pull request head (less `merge.ignored-checks` and a `ci_override`'s
checks) tells the orchestrator once per head and check, `[merge] #<n> CI red <owner/repo>#<pr> head <sha>: <check>
<link>`, with the failed step and its log from the first line that says it failed (else its end) read from Woodpecker (`ci-main.woodpecker` and the
`WOODPECKER_TOKEN` secret, when the link is on that server) and the same facts as JSON (`"notice": "ci-red"`,
`"version": 1`); the orchestrator chases the holder. The guard cannot see a rebase: "rebase only once called" is a rule
of the prompt, not a wall; GitHub's branch protection is the wall. Code: `src/merge/` (`slots.rs`, `pass.rs`,
`ci_red.rs`), `src/cli/merge.rs`.

**Merge trains.** Several ready slots of one base merge as one: the orchestrator picks them in order and declares a
train from their slots (`merge train declare --repo --base --driver --slots`, the tool `merge_train_declare`), before
any pull request exists, and tells the driver. The driver builds a branch from the base with each carried pull request
merged on, opens one pull request whose body has a line `Carries #a, #b, #c` (slot numbers), runs the full local gate
and adds fix commits until green, then orders and attaches its own slot for that pull request and marks it ready. That
attach adopts the declared train (`merge_train`, `assembling`, then `live`; `merge_train_member`, keyed by slot number;
`src/merge/train.rs`): each carried slot keeps its own state, is never called, has its review request closed, and the
train's review (one request, naming the carried slots) covers them all; a carried slot's earlier verdict stays on
record. The train's slot is called and squash-merged like any slot. `merge train drop --carried --note` (the train's
driver, the orchestrator or the main session; `--slot` names the train's slot, `--id` a declared train) takes one off: it
is callable again on its own head with its verdict, and a re-attach of the train does not carry it again; `merge train
add --carried` puts a late one on, or records the new head of one the branch now holds. A train ended or closed
unmerged leaves everything it carried `ready` on its own head.

A declared train is on the panel and in `merge status` from the moment it is declared: its driver session, its base and
what it carries, each carried slot reading "in merge train (assembling)", and it waits for its driver's slot. A declared
train nothing will finish ends one of two ways: `merge train end --note` (its driver, the orchestrator or the main
session) or, once its driver's session retired, the slots pass (`end_abandoned`). Either way the carried slots are
callable again on their own heads, which they kept the whole time, and the panel flags a train whose driver is gone as
stale. When the train merges, the pass (`src/merge/train_pass.rs`) marks each
carried slot `merged` (event `merged-in-train`, so its task closes as a merged one does and its watcher reads
"merged in #<train>"), closes the carried pull request on GitHub with "Merged in #<train>" (tried again each round
until GitHub shows it closed) and counts it as merged for whoever waits on it. Only a carried pull request whose
changes the merged train holds is merged and closed: its head is in the train's head (GitHub's `compare`), or, when a
squash or rebase rewrote the history so that `compare` says `diverged`, the merged commit changes every line the pull
request changes (a `git cherry` equivalent, `gh::holds_changes`); the commit that landed it is recorded on its member
row (`landed_sha`), so a carried pull request whose own pull request stays open reads as landed and is never ordered
again. One the merge does not hold stays open and its slot stays `ready` on its own head, and a carried pull request that gained commits is told to the driver and the
orchestrator while its train is open. A train whose call ended (`expired`, `revoked`) still settles what it carried
when its pull request merges or closes, and `merge cancel` on the train's slot returns what it carried.

### Restart

The daemon runs `overlord restore` at every start, one pass at a time (`restore.lock`). Each session with no running
child in the daemon is started on the session the daemon recorded for it (`snapshot`, every minute), else on its
brief. Worker and standing sessions go first; the main session goes last, on its recorded session, else a fresh one. A
running session is left alone: one the daemon resumed from `session-host.json` at its start is not started twice. Code:
`src/swarm/restore.rs`, `src/swarm/snapshot.rs`.

## State, jobs and settings

### State

The db and filled briefs live in `$OVERLORD_STATE_DIR`. The queues are tables of that db: the job queue
(`jobs`, `jobs_dead`), Vigie's inbox and outbox (`vigie_inbox`, `vigie_outbox`) and the
scheduler's fire times (`cron_schedule`, `cron_changes`). A claim is
one SQLite statement; a waiting reader polls it every 250 ms. Schema: `crates/overlord-db/schema.sql`; migrations:
`crates/overlord-db/src/migrations.rs`.

### Jobs and schedules

`src/jobs/handlers.rs` gathers every domain's job table (type → handler); a cron row's `action` names one.
`overlord cron …` writes the `crons` table and appends the change to `cron_changes`; the daemon applies it within a
second and reconciles the whole table every 5 minutes.

### Settings

`src/config/settings.rs` is the one inventory of settings, and the web app's settings page (`/settings`) edits every
row: one tab per area (`TAB_META` in `src/config/row.rs`), typed controls (each row's `control`), fuzzy search over
every tab, a dot and a reset button on a row changed from its `default`, rows hidden by their `when`.
`crates/overlord/tests/it/config_settings.rs` fails on a row with no control its editor can drive.

The page writes through `PUT|DELETE /api/settings/{id}` (a secret through `/api/secrets/{scope}/{name}`), the same
writers `overlord config set|unset` runs; each row also names its `overlord` argv. A row whose argv is another verb (a
scout's or a schedule's switch, a session's model, the workspace name) is written for a session by running that verb
as a child `overlord` (`src/config/own_verb.rs`); the bearer token is refused it, naming the verb. The model rows pick
from `GET /api/models` (the enabled catalog).

**Main-session-only rows** (`MAIN_ONLY` in `crates/overlord-core/src/main_only.rs`: `todos.`, `merge.`, `upgrade.`,
`panel.section.`, `backup.`, `reviewers.`, `footprint.`, `otel.`, `worktree.`, `dispatch.`, `mimic.`, `vigie.`) are `direct`
for a passkey session, which writes as the user: the page asks in an Apply/Cancel dialog before it writes one.

**Host-wide settings** (the daemon's job consumers, the backup target, recipient and identity, the OpenTelemetry rows,
Mimic's address) live in `~/.config/overlord/overlordd.json`, which beats their environment variables. Fix a malformed
file by hand. Mimic's key lives in `<state>/mimic-key`.

**Timeouts.** The waits, polls, retentions and lifetimes a user may need to tune are the 44 rows below; every other
timeout is fixed in code. The settings page shows each row with its default and the reason for it. A row read by a workspace pass is stored per
workspace; a row read where no workspace is at hand (the node daemon, the bare CLI, `doctor`, the guard's
`run_process` runner, the secrets self-service, the Vigie inbox, the backup pruner, lavish capabilities, the RPC
compaction, the upgrade job, the MCP-login pass) is host-wide, in `overlordd.json`. Each takes a whole number of 1 or
more in the unit its id names (`-seconds`, `-minutes`, `-days`, `-ms`; `backup.keep` is seconds: it keeps at most 48
hourly archives and one daily archive per day it covers). Unset, a row reads its code default. A changed row takes effect
at its next read, except four a daemon reads once when it starts: `nodes.approval-request-ttl-seconds`,
`nodes.approval-run-seconds`, `rpc.compact-timeout-seconds` and `lavish.capability-ttl-seconds`. Restart the daemon that
reads one: the page marks it `restart` rather than `live`, and the row's description names the daemon.

| Setting | Stored | Default |
| --- | --- | --- |
| `supervisor.wait-stall-seconds` | workspace | 2 h |
| `supervisor.stall.held-ticket-seconds` | workspace | 15 min |
| `supervisor.ticket-nudge-seconds` | workspace | 3 min |
| `supervisor.no-turn-seconds` | workspace | 10 min |
| `supervisor.no-turn-red-seconds` | workspace | 15 min |
| `supervisor.idle-nudge-minutes` | workspace | 10 min |
| `supervisor.nudge-window-minutes` | workspace | 15 min |
| `supervisor.main-wait-remind-minutes` | workspace | 15 min |
| `supervisor.incident-window-seconds` | workspace | 15 min |
| `supervisor.stall.hung-session-seconds` | workspace | 15 min |
| `supervisor.tool-call-grace-seconds` | workspace | 5 min |
| `supervisor.resume-settle-seconds` | workspace | 10 min |
| `supervisor.resume-settle-poll-ms` | workspace | 250 ms |
| `merge.callable-nudge-seconds` | workspace | 10 min |
| `merge.callable-pin-seconds` | workspace | 15 min |
| `sweeper.failure-pin-seconds` | workspace | 15 min |
| `ci-main.stale-after-seconds` | workspace | 15 min |
| `mcp-auth.check-every-seconds` | `overlordd.json` | 15 min |
| `mcp-auth.reload-limit-seconds` | `overlordd.json` | 15 min |
| `reviewers.spawn-backoff-seconds` | workspace | 10 min |
| `reviewers.starved-backoff-seconds` | workspace | 1 min |
| `pins.note-ttl-days` | workspace | 1 d |
| `pins.doc-ttl-days` | workspace | 7 d |
| `pins.pr-ttl-days` | workspace | 30 d |
| `watchers.history-days` | workspace | 30 d |
| `lavish.keep-seconds` | workspace | 30 d |
| `client.verb-timeout-seconds` | `overlordd.json` | 10 min |
| `nodes.approval-request-ttl-seconds` | `overlordd.json` | 1 h |
| `nodes.approval-run-seconds` | `overlordd.json` | 1 h |
| `doctor.step-timeout-seconds` | `overlordd.json` | 15 min |
| `upgrade.step-timeout-seconds` | `overlordd.json` | 30 min |
| `upgrade.download-timeout-seconds` | `overlordd.json` | 15 min |
| `upgrade.release-poll-seconds` | `overlordd.json` | 15 min |
| `upgrade.countdown-seconds` | `overlordd.json` | 10 min |
| `upgrade.no-result-seconds` | `overlordd.json` | 90 min |
| `processes.queue-wait-seconds` | `overlordd.json` | 15 min |
| `processes.run-seconds` | `overlordd.json` | 30 min |
| `processes.run-max-seconds` | `overlordd.json` | 2 h |
| `secrets.cooldown-seconds` | `overlordd.json` | 15 min |
| `secrets.authorization-ttl-seconds` | `overlordd.json` | 30 min |
| `vigie.inbox-keep-days` | `overlordd.json` | 30 d |
| `backup.keep` | `overlordd.json` | 30 d |
| `lavish.capability-ttl-seconds` | `overlordd.json` | 12 h |
| `rpc.compact-timeout-seconds` | `overlordd.json` | 10 min |

**Panel section flags** `panel.section.{roles,pins,todos}` are on by default; the user flips them on the settings page
(tab Panel), as their own hand, and on the CLI only the main session may (`overlord config set`). Off hides that section
on the web panel; TICKETS has no flag. The `todos` section also needs Vigie on, and `todos` off pauses Vigie's scouts
(`scouts.paused`; `src/config/panel.rs`). **Experimental flags** are `panel.section.*` rows too, drawn on the
settings page's Experimental tab (last), off by default until the feature is ready. `panel.section.progress` hides the
watcher's progress — the Tasks table's Progress column and a task's panel Progress row — and nothing else.

### Vocabulary

Every word a person or a session reads is a term of `src/vocab.rs`, one set of default words;
`overlord config set --id vocab.<term>` overrides one term for a workspace. The web panel reads the terms from its
snapshot (`GET /api/snapshot`), briefs fill their `{t_…}` / `{a_…}` placeholders when written, and notices take them
when sent. CLI verbs and output, the API's fields, the db, slugs, cron ids and notice tags never follow them.

### Ids

Every id overlord shows (ticket, pin; a to-do's is Vigie's) is base64url from one counter per workspace
(`crates/overlord-core/src/ids.rs`): case-sensitive, never starting with `-` or `_`. `overlord id --id <x>` says what
an id names.

## Anthropic 429s

The policy is that Anthropic limits are never reached, so the daemon investigates each 429
(`src/watch429/`).

- **Sources:** each minute the daemon reads live sessions' session tails ending in an Anthropic 429. Every five minutes,
  while `anthropic429.mimic` is on (the default), it also reads Mimic's `/status` (an account's usage poll refused with
  429) and `/requests` (a request answered 429), on its control API with its token when `control.json` is on this host,
  else on its gateway with the gateway key, GETs only; no Mimic to read, or a Mimic that does not serve those routes
  (404), is no failure. A cooldown or a failed poll states
  no reason, so neither is a sighting. Mimic names the account of what it saw;
  a session's 429 names none, unless it is Mimic's own pool refusal.
- **Episodes:** sightings group per kind (usage endpoint or request) and account. One with no sighting for
  `anthropic429.cooldown_minutes` (default 15) opens a new episode.
- **Tickets:** each new episode becomes a ticket for a worker session on `mimic/auto`, pinned in code (`MODEL` in
  `src/watch429/ticket.rs`); each one is dispatched to a session spawned for it. Its brief
  (`src/watch429/ticket.md`) checks credential refusals before thresholds, gathers the evidence and ends on a ticket
  note naming which it is.
- **One at a time:** at most one 429 ticket is open. A later episode is a notice to that ticket's session, and three
  failed Mimic reads in a row are named in the next ticket's body.
- **Who hears:** the ticket's session; the main session's notice is only logged, and nothing reaches the user.

## OpenTelemetry

Telemetry is off by default. `overlord config set --id otel.enabled --value on` (main session only, like every `otel.`
row) and a daemon restart make the daemon export traces and metrics over OTLP (`src/telemetry/`). A setting the daemon
can't read leaves telemetry off and logs why.

The rows live in `overlordd.json` and are named after the SDK's environment variables, which still work:

| Row | Variable | Default |
|---|---|---|
| `otel.endpoint` | `OTEL_EXPORTER_OTLP_ENDPOINT` | `http://localhost:4318`, or `:4317` for gRPC |
| `otel.protocol` | | `http/protobuf` (also `http/json`, `grpc`) |
| `otel.service.name` | | `overlord` |
| `otel.sample_ratio` | | `1`, parent-based |
| `otel.logs` | | off |

The collector's headers are the secret `perso/OTEL_EXPORTER_OTLP_HEADERS` (`k=v,k=v`); `OTEL_RESOURCE_ATTRIBUTES`
adds resource attributes such as `deployment.environment.name`.

**Spans:**

- one per job run, named after its type (`scout.scan`, `supervisor.pass`, …); a failed run has the error
  status and an `exception` event, both naming the error's class only;
- from overlord's own records (`src/telemetry/pass.rs`): `merge.slot`, from its order to merged, cancelled or expired,
  with its reviews, calls and head moves as events.

**Metrics:** `overlord.subjects`, `overlord.jobs.queued` and `overlord.sessions` (gauges); `overlord.job.duration` and
`overlord.merge.slot.duration` (histograms, in seconds); `overlord.provider.errors` (a counter by HTTP status, model and
profile).

**Logs:** inside a span, a log line on stderr ends with `trace_id=… span_id=…`. With `otel.logs` on, every log line is
also an OTLP log record, verbatim, in its span's trace. Log lines are free text (error messages, provider answers), so
that export is a separate opt-in.

**Privacy:** attributes are ids, names, states, counts and sizes, from one allowlist (`src/telemetry/attributes.rs`,
enforced by `crates/overlord/tests/it/telemetry.rs`). They never carry a notice's body or subject, a prompt, a
completion, a job payload, a key, a token, or an error's message or stack; errors go out as their class name. Only
`otel.logs` sends free text, and its row says so.

**Not attributable:**

- a session's turns and model calls: they happen inside the agent, and the rpc host turns its turn events off;
- the account behind a session's 429, which a session's own files do not name;
- a change made while the daemon is down: the record spans start from where the tables stood at the daemon's start.

A stock collector prints all three signals (logs once `otel.logs` is on) with this `otel.yaml`, run as
`otelcol --config otel.yaml`:

```yaml
receivers: { otlp: { protocols: { http: { endpoint: 0.0.0.0:4318 }, grpc: { endpoint: 0.0.0.0:4317 } } } }
exporters: { debug: { verbosity: detailed } }
service:
  pipelines:
    traces: { receivers: [otlp], exporters: [debug] }
    metrics: { receivers: [otlp], exporters: [debug] }
    logs: { receivers: [otlp], exporters: [debug] }
```

## Develop and test

Only unit tests exist (AGENTS.md "Tests"): each runs in-process, on a throwaway database with a fake clock and a fake
exec, an HTTP peer an in-process route on the test's sealed network (`overlord_core::http::HttpRoutes`): no spawned
process, no socket, no real sleep. Line coverage stays about 90%, never under 85% per side.

| Command | Runs |
|---|---|
| `just test` | the Rust workspace's unit tests under nextest and llvm-cov (`.config/nextest.toml` kills a test at 60 s), the omp extensions' bun tests with coverage, and `scripts/`' bun tests; fails under 85% of lines for the Rust workspace or `extension/` |
| `just check` | `just check-light`, then clippy over the whole workspace |
| `just check-light` | clippy `-D warnings` over `overlord-core` and `overlord-db` alone (they build with no async runtime), `cargo fmt --check`, then biome over `scripts/` and `extension/`, and tsc over `scripts/` |
| `just web-gate` | `web/`'s lint, typecheck and unit tests with v8 coverage, failing under 85% of lines |
| `just coverage` | every suite's coverage: per-crate and per-module Rust tables (HTML in `target/llvm-cov/html`), the per-directory web table (HTML in `web/coverage`), the per-file extension table, then the three sides' lines together; exits non-zero under 85% for any side or the total |
| `just web-storybook` | Storybook over `web/src/components/ui` |
| `just lavish-lint [--static]` | the design lint: `scripts/lavish-eval/`'s `good/`, `corpus/` and `bad/` pages against the rules of `packaging/lavish/design-block.md` (colours, fonts, gradients, emoji, theme, forms, the whiteboard opt-in, and sideways overflow at 390, 900 and 1440 px in web's chromium, with the Overlord theme injected and lavish's packaged Tailwind and daisyUI answering the CDN links: no key, no network at lint time; the runtime's install answers them, else the pin installed first into a temporary root); a page of `bad/` must fail its own rule and no other |
| `just lavish-design-eval [model]` | one OpenRouter call per prompt of `scripts/lavish-eval/prompts.json` (`OPENROUTER_API_KEY` exported), the system text what `overlord lavish design` and the matching playbooks print; the pages land in `scripts/lavish-eval/corpus/`, then `lavish-lint` |
| `just lavish-upgrade-check <version>` | `lavish-lint` against a candidate version, the pin unchanged |
| `just lavish-record` | re-records the recorded fixtures from the pin |

`openapi.json` is the Rust API's document: `just test` fails on its drift and `just openapi` rewrites it.

A unit test answers the daemon's requests with `serve()` from `packages/api/src/testing/fakeOverlordd.ts`; a request no
route names fails the test. Its `EventSource` is `web/src/test/fakeEventSource.ts`'s, which the test opens, feeds and
fails; a package test opens a stream through `fakeEventStreams()` (`packages/api/src/testing/fakeEventStream.ts`).

Woodpecker CI (`.woodpecker/`, server ci.sherpas.com, the `Les-Sherpas` forge: this repository's entry and its secrets live there) names every workflow after the OS it runs on, and that name is
the GitHub commit status context (`ci/woodpecker/<event>/<workflow>`). `linux-*` workflows carry no labels and run on
the Linux agents; `macos-*` ones carry `backend: local`, `platform: darwin/arm64` and `pool: vm`, which is the
only way onto the Mac VM pool (each workflow runs in its own macOS VM cloned from a golden image with Xcode and
deleted after it, as the unprivileged user `ci`; `size: large` takes the bigger slot, `size: small` the smaller one).
Scripts under `.woodpecker/scripts/` carry the same prefix.

Every pull request runs on Linux: `linux-rust.yaml` runs `just check-light`, the test build with clippy's lints riding
it (`RUSTC_WORKSPACE_WRAPPER=clippy-driver`, so it checks what `just check`'s workspace clippy does), `just test` and
`oasdiff breaking` against the `openapi.json` of the merge base with the target branch (only the pull request's own
changes count); `linux-web.yaml` runs `just web-gate` beside it. A pull request that changes only `web/` and `packages/`
skips `linux-rust`, one that changes only `crates/` skips `linux-web`, unless it touches a `package.json` or `bun.lock`
both sides share. Each side's coverage floor fails its gate. `linux-leaks.yaml` runs on every pull request whatever it
touches: gitleaks over its commits and `scripts/synthetic-data.ts` over its files (AGENTS.md "Test data, screenshots and
fixtures are synthetic"; `just leaks` locally). Each gate is one GitHub commit status (`ci/woodpecker/pr/linux-rust`,
`ci/woodpecker/pr/linux-web`, `ci/woodpecker/pr/linux-leaks`; on `main`,
`ci/woodpecker/push/…`). The toolchain, the tools, cargo's registry and a pool of warm `target/` dirs stay on the agent
in the `overlord-ci-cache` volume. Runs build at the same time: each claims its own `target/` from the pool, touches its
checkout's sources so no workspace crate built from another branch counts as fresh, and gives it back at the end
(`.woodpecker/scripts/linux-target-rust.sh`). The Rust steps run as a non-root uid: the suite has tests a root user
would pass by accident. GitHub branch protection is not available on this private repository's plan, so GitHub requires
no check; the merge path reads the statuses on the head. A session merges on its own local gate after the grant's
rebase and does not wait for these checks; overlord runs none itself.

Two more Linux workflows are not part of the pull-request gate: `linux-release-please.yaml` (push to `main`, manual) and
`linux-homebrew-tap.yaml` (release tag, manual); "Cut a release" above describes both.

The Mac runs two workflows, kept off the per-pull-request path because it has two VM slots. `macos-rust.yaml`
(`size: small`) builds
(`CARGO_BUILD_WARNINGS=deny`) and tests the workspace on macOS on each push to `main`. `macos-release.yaml` is the
release build (`size: large`): on a `vX.Y.Z` tag, a manual run with `TAG`, and a pull request that touches what it reads (`packaging/release/`,
`packaging/macos/`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `crates/overlord-app/`, itself), where it builds and
checks without uploading. The VM image has no Homebrew, and its rustup under `/opt/rust` is not the workflows':
`macos-tools.sh` installs a sha256-pinned rustup, the toolchain `rust-toolchain.toml` pins, cargo-nextest and `gh`
itself. These workflows keep nothing between runs: the toolchain, the tools, cargo's registry and `target/` live under
the workflow's own fresh `$HOME` (`macos-env.sh`), in a VM deleted after the workflow. A workflow's steps cannot read
the slot's agent token, and the repository requires approval for pull requests from forks.

Five workflows write to GitHub or publish, and their credentials come from the credential broker through one Woodpecker
repository secret that no build step receives, `sesame_client` (events `push`, `tag` and `manual`). Only a mint step
holds it (AGENTS.md "CI"): `linux-release-please`, `linux-release-deb`, `linux-apt`, `macos-release` and
`linux-homebrew-tap` each mint with sesame 1 h installation tokens of the GitHub App `les-sherpas-woodpecker-ci`, one per
repository with the least permission its step needs (reading this repository, writing its release, writing
`Les-Sherpas/homebrew-tap`; Contents, Pull requests and Issues read-write for release-please), and `linux-apt` also the
role apt-publisher's AWS credentials and the apt signing key; the mint step hands them to the steps that use them as
files those steps delete. No personal access token is involved. Woodpecker refuses to compile a pipeline in which a
step the event reaches names a secret it cannot read: a tag or manual pipeline without `sesame_client` does not compile
(`secret "…" not found`), so nothing is built; and a step that names it runs on `push`/`tag`/`manual` events only, never
on a pull request. `linux-release-please` runs on each push to `main` (and by
hand) as the release-please CLI at the version of the action it replaced, from the lockfile in
`.woodpecker/release-please/`, so the pull request and the tag it creates start Woodpecker's own pipelines.

`just lavish-lint` (the overflow measure needs web's chromium and the pinned lavish install from npm) runs by hand and
inside `just lavish-upgrade-check`: before a pin bump, and after a change to the design block, the lint or the corpus.

Woodpecker runs the gates again on each push to `main`, and posts `ci/woodpecker/push/linux-rust`,
`ci/woodpecker/push/linux-web` and `ci/woodpecker/push/macos-rust` on main's head; main's head is green when every
status on it is, and running while the Mac's is pending (the Mac agent offline keeps it running, and no alarm: the
fifteen-minute silence below needs no status at all). overlordd reads those statuses once a round, with main's last 50 commits, in one
`gh api graphql` call as the repository's `gh` account (`crates/overlord/src/ci_main`, on the `ci-main.repo` setting, an `owner/name`; only statuses linking to the
`ci-main.woodpecker` setting, the Woodpecker server URL, count; both are empty by default, which leaves the watch off, and
tickets go to the workspace that holds them). Only main's head counts: a red pipeline is restarted once; green on
the restart is flaky, opens no ticket and is listed in the next ticket's body; red again opens a fix ticket
`ci-main-<sha>`, working in the clone of `ci-main.repo`, carrying the failing workflows with the end of each failed
step's log, the merges since the last green pipeline and the flaky commits. A head red only in `linux-release-please`,
on a release commit (`chore(main): release X.Y.Z`) whose GitHub Release `vX.Y.Z` already exists, is a release cut
before its pipeline ran: no restart, no ticket. While a fix ticket is open, a later failure is told to its session
instead of a second ticket; when no ticket can be dispatched, the main session is told. A head that still has no
Woodpecker status fifteen minutes after its push (no pipeline ran: a missed webhook, a server down) is told to the
main session once, instead of being waited on forever. What was done about each commit is kept in
`<state>/ci-main.json`. A red head acted on, and a failed tag pipeline, also tell the orchestrator `[merge] CI red
<owner/repo>#main push <sha>: …` (or `<owner/repo> tag <sha>: …`) once, while `ci-main.repo` has a live merge slot: a
red base holds its calls.

The restart and the logs need a Woodpecker personal token (Woodpecker's user settings → CLI & API), stored as the perso
secret `WOODPECKER_TOKEN`: Settings → Security, or `overlord config set --id secret.perso.WOODPECKER_TOKEN
--stdin`. Reading the logs needs read access to the repository (and to the merge slots' repositories, whose red checks
overlordd reads the same way), the one restart push access. A personal token acts as its whole user on every repository
that user sees, so the clean choice is a dedicated Woodpecker user (a bot account of the forge) given access to these
repositories only. The token is read only when main's head or a slot's head is red and sent only to that server.
Without it a red head opens its ticket at once, unrestarted, with links instead of log excerpts, and the ticket says how
to set it.

`linux-release-please` is idempotent: when the merged release pull request's tag already has its GitHub Release (cut
by hand), its release step logs `release vX.Y.Z already exists, nothing to do` and succeeds.
