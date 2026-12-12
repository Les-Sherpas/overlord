# Overlord and omp: where Overlord re-implements omp

Audit of every feature Overlord builds that omp (v19.4.5, its session engine) already provides, against the owner's rule of
2026-12-08: "if OMP can do it instead of overlord, overlord MUST delegate it to OMP". A row is **keep** only where omp
cannot do the thing, and says what omp lacks. **Delegate** means Overlord calls omp's feature instead of its own;
**remove** means the Overlord code is dead. Rows that need an omp change name it.

Evidence: Overlord paths are relative to the repository root. omp's documentation is cited as `omp://<doc>`. omp's
bundled source is cited as `omp 19.4.5 <module>`: the compiled `omp` binary embeds its JavaScript, read with
`strings`.

## Fixed in this ticket

| Item | Overlord before | omp | Verdict | Change |
|---|---|---|---|---|
| Browser relay | `crates/overlord/src/omp.rs` set `PI_CONFIG_DIR=<overlord root>/omp/root`. omp keeps the relay registry (`browser-relay/installs.json`) and endpoints (`browser-relay/endpoints/<pid>-<port>`) under that root (omp 19.4.5 `tools/browser/relay/discovery.ts`: `dirname(installs.json)/endpoints`). Chrome starts its native host (`sh.omp.browser`, one manifest per Chrome) without that variable, so the host wrote endpoints to `~/.omp`. Sessions looked under Overlord's root and found nothing. Each omp start also runs `browser-relay sync` in startup mode, which rewrote Chrome's single manifest to Overlord's launcher and extension ID (the ID hashes the extension directory's path). That is the different extension ID seen on 2026-12-08, and the reason a symlink plus an extra allowed origin were added by hand. | One relay per user and Chrome: the registry, native host and endpoints live under omp's per-user root (`omp://tools/browser.md`). | delegate | Overlord no longer sets `PI_CONFIG_DIR`. Sessions use the user's omp root, where Chrome's native host registers and writes its endpoints. |
| Native addons | `PI_NATIVES_DIR=<overlord root>/omp/natives` gave a second 130 MB extraction of the addon of each omp version, and a second Gatekeeper prompt. | omp extracts the embedded addon once per version under its root's `natives/` and removes older versions itself (`omp://natives-addon-loader-runtime.md`, `omp://environment-variables.md` `PI_NATIVES_DIR`). | delegate | `PI_NATIVES_DIR` is no longer set. One addon per omp version serves every omp of the user. |
| omp binary and its upgrades | `packaging/pins.lock` pinned omp 19.4.5 as a `binary` row. `overlord doctor --host --fix` downloaded it to `<root>/tools/omp-<v>/` and linked `<root>/bin/omp`, first on `PATH`. The Mac also had Homebrew's omp 19.4.9: two omps of two versions sharing one Chrome. In startup mode, each one's relay sync rewrites the extension files and native host to its own version (omp 19.4.5 `browser-relay` sync `TX`/`F`; only `relay` mode skips a newer install). Each version also extracts its own addon. | `omp update` installs and upgrades omp (`omp://cli-reference.md`). | delegate | The omp row is `managed=user`. The doctor checks omp against `min=` only, never installs it, and names omp's own install and `omp update` as the fix (`crate::omp::OMP_INSTALL`). overlordd removes a `<root>/bin/omp` link into `<root>/tools/omp-*` at start, once another omp is on `PATH` (`crate::omp::unlink_downloaded_omp`). |
| Containment of the agent mesh | `PI_CONFIG_DIR` also put omp's daemon, and with it the mesh, under Overlord's root. Overlord unset `OMP_DAEMON_DIR`. | `OMP_DAEMON_DIR` names the daemon's directory (omp 19.4.5 `daemon/paths.ts`: `process.env.OMP_DAEMON_DIR \|\| <root>/run/daemon`). | delegate | Overlord sets `OMP_DAEMON_DIR` to the daemon directory it already used (`crate::omp::daemon_dir`), so the mesh stays Overlord's and live sessions keep meeting. `OMP_DAEMON_TCP` stays unset. |
| `XDG_*_HOME` unsetting | Overlord unset each `XDG_*_HOME` holding an `omp/` directory. | omp resolves its root from the XDG bases itself. With `PI_CODING_AGENT_DIR` overridden, it applies them only to the per-user root (omp 19.4.5 `dirs.ts`). | remove | No longer unset: Overlord's omp resolves the per-user root as the user's omp does. |
| Repository rule | none | — | — | `AGENTS.md` and the worker brief (`crates/overlord/templates/worker.md`, rule `delegate-to-omp`) carry the owner's rule. |

What omp lacks, so Overlord still sets it: an agent dir apart from the user's (`PI_CODING_AGENT_DIR`, holding Overlord's
`mcp.json`, skills, sessions and `models.yml`) and a daemon apart from the user's (`OMP_DAEMON_DIR`). Both are omp's
own variables. The one Overlord-side difference that remains: user-installed omp plugins (`~/.omp/plugins`) now load
in Overlord's sessions, as in any omp of the user.

## Covered by another ticket

| Item | Overlord | Ticket |
|---|---|---|
| MCP OAuth | The token store `mcp-auth.json`, the header helper `overlord mcp-auth token <server>` and Overlord's own login flow. | `mcp-login-state-truthful`: #1009 asks omp whether a server needs a login, and #1057 (merged) makes the logins omp's own, in its `agent.db`, and strips the legacy token headers. |

## Needs an omp change before Overlord can delegate

| Item | Overlord | What omp lacks | Proposed omp change |
|---|---|---|---|
| Model of a resumed session | `crates/overlord/src/session_files/session.rs` (`record_model`) writes `model_change`/`thinking_level_change` entries into omp's session file before a relaunch. | omp runs a `--model` given on a resumed session without recording it. The next resume without `--model` goes back to the old model (`omp://rpc.md`, resume restores the saved model). | `--model`/`--thinking` on `--resume`/`--restore` record a `model_change`/`thinking_level_change` placed after the last settled entry, as `record_model` does. Then delete `record_model` and its parser. |
| Transcript reads | `crates/overlord/src/session_files/{entry,cursor}.rs`, `crates/overlord/src/api/transcript.rs` and `api/session_tree.rs` read omp's session JSONL directly. | `get_messages_page` refuses while a session streams or compacts (`session_busy`). `get_tree` must fit one 1 MiB RPC frame. No reader exists for a session with no live process (`omp://rpc.md`). | A paged read that works while the session streams, with an `after_entry_id` cursor, and a paged `get_tree`. Then the panel reads through RPC, and the file parse stays only for sessions with no child. |
| Memory | `crates/overlord/src/memory/` (BM25 plus bge-small embeddings fused by RRF, ONNX Runtime, tables `memory_docs`/`memory_fts`), `crates/overlord/src/hindsight/` (REST client, bank `overlord-<key>`), `memory_recall`/`memory_retain` verbs | omp's `memory.backend` (`mnemopi` local SQLite with embeddings, `hindsight`) with `recall`/`retain`/`reflect` tools and a retain outbox (`omp://memory.md`, `omp://mnemosyne-memory-backend.md`). The bank derives from the cwd, so each git worktree gets its own. Overlord's rule is one bank per workspace. | A host-supplied bank id (`memory.bankId` setting or env) for both backends. Then the overlay sets the backend and bank, agents use omp's tools, and the engine and tables are deleted. Only the daemon's ticket-close retain (`hindsight/hooks.rs`) stays, since omp has no ticket event. |
| Non-blocking `ask` for the main session | `extension/overlord-ask.ts` shadows `ask`: it posts the form to overlordd and returns at once. | omp's `ask` blocks its tool call until answered (`omp://tools/ask.md`). A main session waiting hours on a form handles no message. | An `ask` mode that returns immediately and delivers the answer as the next user message. Then delete the extension. |
| Brief rules | `crates/overlord/src/swarm/{rules,rule_store,rules_pass,rebrief,brief_notice}.rs`: `<rule id>` spans inside one appended prompt, amendments, re-read notices | omp rules (`omp://rulebook-matching-pipeline.md`: `RULES.md`, `rule://`, `alwaysApply`). An appended system prompt cannot be refreshed mid-session, so Overlord tells sessions to re-read. | Reload of `--append-system-prompt` files (or `alwaysApply` rules) when they change on disk, so a rule change reaches a running session. Then serve each rule as an omp rule and delete the re-read notice machinery. |
| Secrets read by MCP servers | `crates/overlord/src/secrets/` (age store) feeds MCP `env`/`headers` through `!command` | `omp secrets` has `list/add/rm/rename` but no read-back, and `mcp.json` has no `${secret:NAME}` (`omp://secrets.md`, `omp://mcp-config.md`) | `${secret:NAME}` expansion in `mcp.json` (or `omp secrets get`). The store stays for Overlord's non-omp consumers: OTLP headers, ntfy, backups. |
| Writing `mcp.json` | `ensure_mcp_json`/`edit_mcp_json` in `crates/overlord/src/omp.rs`, `crates/overlord/src/mcp_servers.rs` (Settings › MCP) | omp writes `mcp.json` only from the TUI's `/mcp add\|enable\|disable` (`omp://mcp-config.md`). There is no headless command. | `omp mcp add\|rm\|enable\|disable` as a CLI. Then the Settings page calls it, and the generic file writer goes. |

## Delegate, too large for this ticket

| Item | Overlord | omp | Next step |
|---|---|---|---|
| Mimic's model list | `crates/overlord/src/mimic/{models_yml,sync}.rs` render every model of Mimic's `GET /v1/models` into `models.yml`. `crates/overlord/src/models_file.rs` parses it back. | `discovery: { type: openai-models-list }` lists a provider's models and caches them in `models.db` (`omp://models.md`). | Check that omp's discovery reads Mimic's list (context window, max tokens) with `api: anthropic-messages`. Then write a fixed provider block and delete the sync. |
| Model catalog scoping | `crates/overlord/src/catalog.rs` (`scoped`) filters `omp models --json` to `models.yml`'s providers | `enabledModels` / `disabledProviders` settings (`omp://models.md`) | Put the filter in the overlay and drop `scoped`, once verified that `omp models --json` honours them. |
| `run_process` services | `run_process {service: true}` (`crates/overlord/src/processes/`, `extension/overlord-processes.ts`): detached, reaped when the ticket closes | omp's bash services (named, readiness, `proc://`, reaped with the session) (`omp://tools/bash.md`) | Let the processes guard pass a named bash service and drop the service branch of `run_process`. The queue itself stays (see below). |

## Removed in the follow-up pass

| Item | Overlord | omp | Verdict |
|---|---|---|---|
| Overlord's MCP client | `crates/overlord/src/mcp.rs` `Mcp`, `McpSession`, `McpOpener`, `HttpMcpOpener` (`initialize`, `tools/call`). No caller outside its tests: the scout and Gmail replies go through `omp -p` with MCP servers (`crates/overlord/src/model/mod.rs` `OmpMcp`). | omp is the MCP client (`omp://mcp-runtime-lifecycle.md`). | removed (`Mcp`, the traits, `HttpMcpOpener`, `McpFailure`, their tests). The config reader `mcp_server` stays for the Hindsight bank. |

## Keep: what omp lacks

| Item | Overlord | Why omp cannot do it |
|---|---|---|
| Shipped skills | `crates/overlord/src/session_files/skills.rs` writes the skills embedded in the binary into `<agent dir>/skills/`, each at its pin, and reports a modified or outdated one to the doctor | omp loads skills from directories (`omp://skills.md`) and installs marketplace plugins from Git or registries (`omp://marketplace.md`). It cannot pin a skill to Overlord's build or flag a locally modified copy. Loading is omp's already. |
| Per-role allowances | `crates/overlord/src/session_access.rs` turns the stored `sessions.mcp.<role>` and `sessions.skills.<role>` into `mcp.allowedServers`, `skills.includeSkills` and `skills.ignoredSkills` in a per-session `--config` overlay | omp enforces the filter (`omp://settings.md`). It has no notion of an Overlord role. |
| Settings overlay | `OVERLAY` in `crates/overlord/src/omp.rs` (`--config`) | `--config` is omp's own injection mechanism (`omp://config-usage.md`). This is delegation already. |
| Session prompts | `crates/overlord/templates/`, `crates/overlord/src/prompts/`, passed as `--append-system-prompt` | omp's flag places them (`omp://system-prompt-customization.md`). The role prompts, placeholders and Settings › Prompts overrides are Overlord's content and panel. |
| Extensions | `extension/overlord-*.ts`, loaded with `-e` | Built on omp's extension API (`omp://extensions.md`): ticket cards, session naming from Overlord's session ids, the merge guard. |
| Merge and shell guard | `crates/overlord-core/src/guard/` through the `tool_call` hook | omp's `bashInterceptor`/`toolInterceptor` match regexes or ask a judge (`omp://settings.md`). They cannot parse real shell or read live daemon state such as merge tickets, roles and strikes. Blocking itself is omp's hook. |
| Processing queue | `run_process` admission by host CPU and memory across every session (`crates/overlord/src/processes/`, `footprint/`) | omp's jobs are per session and ignore host load (`omp://tools/bash.md`). |
| Session host | `crates/overlord/src/session_host.rs`, `crates/overlord/src/rpc/`: one `omp --mode rpc-ui` child per session | Overlord is a client of omp RPC (`omp://rpc.md`). omp has no host addressing many sessions by name across worktrees, roles and tickets. |
| Notices | `crates/overlord/src/notice.rs` over omp IRC, falling back to `follow_up` | omp's transport. The routing to a session, role or main session is Overlord's. |
| Per-message titles | `crates/overlord/src/titles.rs` | omp titles a session, not each message (`omp://rpc.md`: `PI_NO_TITLE`). |
| One-shot model calls | `crates/overlord/src/model/mod.rs` runs `omp -p` | Delegation already. |
| Overlord's MCP server | `/api/mcp` and its `overlord` entry in `mcp.json` (`managed_entry`) | Overlord's own tools. omp mounts the server. |
| Hindsight bank reader | `crates/overlord/src/hindsight/bank.rs` reads the `hindsight` entry of `mcp.json` | The daemon calls Hindsight outside any session. omp has no daemon-side client. |
| Usage bar, 429 watch | `crates/overlord/src/usage/`, `watch429/` | They read Mimic's pooled accounts. `omp usage` sees one gateway key. |
| Thinking levels | `crates/overlord/src/model/thinking.rs` | Mirrors omp's vocabulary so a role stores a level before any omp child exists. |
| Secret store, API and enroll tokens | `crates/overlord/src/secrets/`, `crates/overlord/src/api/token.rs` | Overlord's own API and non-omp consumers. omp's secrets are placeholders for redaction (`omp://secrets.md`). |
| Provider credentials | none: Overlord holds no provider key and never calls `omp login` or `omp auth` | Already omp's (`agent.db`). |
| Daemon job queue, cron, backup, lavish, doctor, settings rows, telemetry | `crates/overlord/src/{jobs,cron,backup,lavish,doctor,config,telemetry}/` | Daemon-level features with no omp counterpart. omp's `/schedule` is per interactive session and in memory. omp's OTLP export covers the agent, not overlordd. |
| Todos | `crates/overlord/src/pins.rs`: Vigie todos | External findings, not omp's per-session `todo` list. |
| `ask` forms in the panel | `crates/overlord/src/api/transcript.rs` draws omp's `ask` | omp's tool, drawn in Overlord's panel. |
