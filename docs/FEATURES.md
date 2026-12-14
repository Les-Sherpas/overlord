# Overlord features

This file lists the Overlord features a builder sees and uses, for builder tutorials. It covers the web app and the CLI of the `Les-Sherpas/overlord` repository.

## Critical constraints

- **Paths.** Every path in this file is relative to the root of the `Les-Sherpas/overlord` repository unless it starts with `/` or `~`.
- **Main session's name.** The fake daemon names its main session "Lead" (`web/e2e/fake/kit.ts:16`). The screen reads "Message Lead…", "Lead waits on 3 answers" and "Lead's model".
- **Words on screen.** Every agent is a "session", the lead is the "main session", and a work item is a "task". Details are in "Overlord vocabulary: session, main session, task".

## Contents

- Critical constraints
- Overlord vocabulary: session, main session, task
- Main session chat and composer (/)
- Main session asks and the Brief panel
- Tasks page (/tasks)
- Alerts and stopped sessions
- Inbox page (/inbox)
- Processes page (/processes) and usage bar
- Settings page (/settings)
- Upgrades, offline banner, notifications, PWA
- Roles, schedules and the sessions CLI
- Agent runtime, models and MCP logins
- Fake daemon limits
- Critical constraints (repeat)

## Overlord vocabulary: session, main session, task

- **Session.** Every agent is a session. Its profile is `lead`, `worker`, `documentalist` (reports, documents and artifacts: no worktree, branch or pull request), `reviewer`, `orchestrator`, `sweeper`, or none for a bare session (`crates/overlord/src/profile.rs:15-20`).
- **Main session.** The main session has the `lead` profile. The rail's head carries a "Chat" button, named "Chat with the main session (<name>)" (`web/src/features/shell/MainHome.tsx`).
- **Task.** A work item is a "task" (`crates/overlord/src/vocab.rs:55`). A new todo's state reads "not started" (`crates/overlord/src/vocab.rs:73`).
- **Routes.** `/tasks` lists the tasks in one flat table, no session in it. `/sessions` redirects to `/tasks` (`web/src/routes/_authed/sessions.index.tsx:13`). A session's chat is at `/sessions/<name>`.

## Main session chat and composer (/)

| Feature | Labels on screen | Setting (default) | Fake scenario | Source |
|---|---|---|---|---|
| Chat with the main session | "Chat" in the rail's head, named "Chat with the main session (<name>)"; Idle/Working badge + "Main session" | — | busy, streaming | `web/src/features/chat/SessionChat.tsx`, `web/src/features/shell/MainHome.tsx` |
| Composer: `/` commands, `@` files, `$` tasks | hint "Enter sends · ⇧Enter new line · / commands · @ files · $ tasks" | — | busy | `web/src/features/chat/Composer.tsx:99`, `packages/core/src/chat/useCompletions.ts` |
| Chips for skills, commands, tasks and files, in the composer and the transcript | chip `<title> #<id>` | — | streaming | `packages/core/src/chat/tasks.ts:13`, `web/src/features/chat/TaskText.tsx` |
| Attached images: up to 4, 960 KiB | "Attach an image" | — | all | `packages/core/src/chat/images.ts:8,13` |
| Model (⌥P) and thinking level | dialog `<session>'s model` ("Lead's model"); Thinking sits in the "…" menu unless it is off its default | — | all | `web/src/features/chat/ModelPicker.tsx:243`, `web/src/features/chat/Composer.tsx` |
| Steer during a turn | Enter steers; ⌥Enter also steers | — | streaming (code only) | `web/src/features/chat/Composer.tsx` |
| Queue a message for after this turn | **⌃Enter** (or Ctrl+Q); button "Queue for after this turn" | — | none (code only) | `web/src/features/chat/Composer.tsx:760-765` |
| Queued messages: "Stop and send", remove (✕) | "Queued · sent once this turn ends", "Stop and send", "Remove from the queue" | — | none (code only) | `web/src/features/chat/Queued.tsx:169` |
| Stop the turn: press twice within 2 s | "Press Esc again to stop the turn" / "Press again to stop the turn" | — | streaming | `web/src/features/chat/Composer.tsx:721` |
| Folded thinking and tool calls, Details, jump to the latest message | "Working for…", "Details", pill "Start of reply" | Details: per browser, off | streaming | `web/src/features/chat/Group.tsx`, `web/src/features/chat/Transcript.tsx` |
| Cite a message or a passage | "Cite", comment, "Save" | — | streaming | `web/src/features/chat/CiteSelection.tsx` |
| Rewind / Summarise | "Rewind to an earlier message…", "Summarise…" | — | all | `web/src/features/chat/TreeDialog.tsx`, `web/src/features/chat/CompactDialog.tsx` |
| Conversation navigator: outline or minimap | panel beside the chat | per browser, **off** | none (turn it on first) | `web/src/features/chat/navigator/` |
| Reading column, "Reading" setting | Settings › Reading | per browser | none | `web/src/features/reading/` |

## Main session asks and the Brief panel

| Feature | Labels on screen | Setting (default) | Fake scenario | Source |
|---|---|---|---|---|
| Main session's question as a form card in the chat | "Send ⌘↵", "Dismiss", "Your answer reaches Lead as a message.", "Answered", "Superseded" (a newer ask replaced it) | — | attention | `web/src/features/chat/AskCard.tsx:65,198,210,213,257` |
| Questions band at the top of the Brief | "Lead waits on 3 answers", one-tap "Now" / "Tonight, after 22:00", "Answer", "Open" | — | attention | `web/src/features/brief/QuestionBand.tsx`, `web/e2e/fake/scenarios/attention.ts:10` |
| Header counter "3 asks waiting on you", linking to `/tasks` | — | — | attention | `web/src/features/chat/SessionChat.tsx:181-192` |
| Brief's Keep in mind: what is left to do, notes and documents in one list | "Keep in mind", a note collapsed to its title and level ("Note: …"), opening to its body, command and links, "Clears when …", "Document · pinned 2h ago", filter "All / Notes / Documents" while both are pinned; only pins still to do are listed: one whose end already holds (expired, its ticket closed, its pull request merged or closed by its merge slot or its ticket's read, its document gone) leaves at once, before the pins pass marks it done; a pin pinned with no `until` takes the one it names (the one open pull request it links or cites as `owner/repo#n`, else the one open ticket it links through an artifact or a task, or cites by slug; a document, the open ticket whose worktree holds it); an artifact's pin leaves once the user sends its author feedback citing it, and comes back when it is published again; what ended in the last 7 days (30 at most, job pins left out) sits folded under the list as "Done N", each with why it ended (the sweeper's evidence, "Ticket … closed", "#… merged or closed", "To-do … closed", "Expired", "File gone", "Answered or ended", "Pinned again", "Marked done", recorded as it ended), when, and an Undo (`pin undone`) for one marked done, swept or answered before its expiry | `panel.section.pins` on | busy | `web/src/features/brief/Pinned.tsx`, `web/src/features/brief/Done.tsx`, `crates/overlord/src/pins.rs` |
| The sweeper: a standing session per workspace that, on the `sweeper-pass` schedule (every 5 minutes), goes through the open Keep in mind notes and closes a `user-only` note whose end condition it verified (`pin resolve`, evidence recorded on the note); it never acts on or closes an `irreversible` note, a decision, or a note titled "waiting on you"; an unchanged note is not handed to it again within `sweeper.recheck-minutes`; one run at a time, aborted past `sweeper.turn-minutes`; what it resolved is told once, in one short message, to the main session and to each working session the note concerns (never an idle spare); each pass is recorded (`status` › `jobs.sweeper.runs`); the notes it closed show under Keep in mind's folded "Done" with their evidence, each with an Undo (`pin undone`, which clears the evidence); while it is in a turn the Keep in mind cards light up in turn and its face sits at the right of the title | Keep in mind: a face at the end of the heading (resting or awake), cards lighting up one after the other while it sweeps; Settings › Roles: "Sweeper: go through Keep in mind", "minutes before a note is checked again", "minutes a run may last"; Settings › Roles › Sweeper: Model, and Access (MCP servers and skills); Settings › Schedules: `sweeper-pass` | `sweeper.enabled` (on), `sweeper.model` (Claude Haiku 5.5), `sweeper.recheck-minutes` (60), `sweeper.turn-minutes` (10), cron `sweeper-pass` (`*/5 * * * *`) | none | `crates/overlord/src/sweeper/`, `crates/overlord/templates/sweeper.toml`, `web/src/features/brief/SweeperFace.tsx`, `web/src/features/brief/Done.tsx` |
| Brief folded into the chat head's button, or a sheet where the pane is narrow | "Hide Brief", "Brief", "Brief · N asks", "Brief" sheet | `chat.brief` per browser, open | none (code only) | `web/src/features/brief/Brief.tsx` (`BriefButton`, `BriefSheet`) |
| Quiet main session: speaks only for a question or a critical alert | (behaviour, no screen) | — | none | `crates/overlord/templates/lead-system.toml` (rule `quiet`) |
| Home "Needs you" strip: shown only when the workspace has no main session | "Needs you": Stopped row (asks the main session to restart), Ask row, Stalled row | — | none (every scenario starts a main session) | `web/src/features/home/NeedsYou.tsx:161,171-175`, `web/src/routes/_authed/index.tsx:132` |

## Tasks page (/tasks)

| Feature | Labels on screen | Setting (default) | Fake scenario | Source |
|---|---|---|---|---|
| The tasks, one flat table: open ones first, closed ones folded | page "Tasks"; columns "Task", "Status", "State", "ID", "PR", "For" (and "Progress" while `panel.section.progress` is on); bands "Open tasks", "Closed tasks"; "12 tasks" | — | busy | `web/src/features/sessions/SessionsPage.tsx`, `web/src/features/sessions/columns.tsx` |
| Task statuses (6) and session statuses (5) | tasks: Working, Waiting, Stalled, Stopped, Open, Done; sessions: the same plus Idle | — | busy | `packages/core/src/sessions/status.ts:17,24` |
| Closed tasks per session | "Show N closed" on the session row | — | busy (Hal) | `web/src/features/sessions/columns.tsx:468-471` |
| Search, Status/Model filters, Group by Sessions/Model/None | "/ search sessions and tasks", "+ Filter", "Group: Sessions" | — | busy | `web/src/features/sessions/SessionsPage.tsx:154-172` |
| Resizable columns, remembered | "Columns" menu, "Reset column widths" | per browser | all | `web/src/features/table/DataTable.tsx:629,757` |
| Task panel docked beside the table | "Open Ann's chat", "No session holds it yet." | — | busy | `web/src/features/sessions/TicketPanel.tsx:91`, `web/src/features/sessions/SessionsPage.tsx:162` |
| Overlords: a watcher on the task each session is on (every 30 s by default), its state in the panel; a queued or parked task shows none | "Progress" column and the panel's Progress row | `panel.section.progress` (Experimental, off until the feature is ready); "Watch open tickets" | none (column gone) | `crates/overlord/src/watcher/`, `crates/overlord/src/config/stored.rs` |
| Task "…" menu | "Open a terminal here", "Steer Ann directly", "Abort its turn…", "Take off Ann…", "Ask the main session to…", "Delete now…" (a held task is stopped, then released) | — | busy | `web/src/features/sessions/TaskMenu.tsx:116,162,187,195,258,267` |
| Terminal tab: the user's own login shell in a dock tab, in the task's worktree, the session's, or the workspace's home for the main session; `OVERLORD_TICKET`, `OVERLORD_BRANCH`, `OVERLORD_SESSION`, `OVERLORD_WORKSPACE` set; a reload or a dropped connection reattaches within two minutes; closing the tab ends the shell; a shell a killed or crashed overlordd left is ended at the next start (only a process still matching its recorded pid and start time); the shell gets only `HOME`, `USER`, `LOGNAME`, `PATH`, `SHELL`, `LANG`, `LC_ALL`, `LC_CTYPE`, `TMPDIR`, `TZ`: `SSH_AUTH_SOCK` is not passed (no setting adds variables), so git over ssh needs the agent started by the shell's login profile; a window is 1 to 1000 cells each way | task menu "Open a terminal here"; chat header "Terminal"; "The shell ended.", "This terminal is open in another tab.", "Use it here" | — | none | `web/src/features/terminal/`, `crates/overlord/src/terminal/`, `crates/overlord/src/api/routes/terminals.rs` |
| "Asks" section, key A | "ASKS 3" | one-key shortcuts on | attention | `web/src/features/workspace/Asks.tsx` |
| Red counter on the rail's "Tasks" item | tooltip "N sessions need attention" | — | attention | `web/src/features/shell/Shell.tsx:102-147` |

## Alerts and stopped sessions

| Feature | Labels on screen | Setting (default) | Fake scenario | Source |
|---|---|---|---|---|
| "Alerts" band; each remedy asks the main session, after a confirm | "Switch Bob's model", "Reconnect Eve", "Restart Dov" → "Ask the main session to restart Dov?" | — | attention (only Eve's alert shows) | `web/src/features/workspace/Alerts.tsx:80-185` |
| Host alerts: a process outside overlordd raises one over the API; Dismiss, no remedy | "builds paused: container memory at 82%" | — | — | `crates/overlord/src/api/routes/host_alerts.rs`, `packages/core/src/workspace/alerts.ts` |
| Session chat with the "stopped" banner | `/sessions/Dov`: "Dov stopped", "Restart Dov" | — | busy | `web/src/features/chat/Stopped.tsx` |

## Inbox page (/inbox)

| Feature | Labels on screen | Setting (default) | Fake scenario | Source |
|---|---|---|---|---|
| Numbered pages | "1–50 of 397 todos", "50 per page", keys `[` `]` | URL | inbox | `web/src/features/table/Pager.tsx` |
| 6 filters; the count says how many the default view hides | "Attention", "Priority", "State", "Age", "Committed", "Source"; "397 todos · 117 closed hidden" | URL | inbox | `web/src/features/inbox/filters.tsx` |
| Two-line rows with the source's mark | "Gmail (work)", "Gmail (personal)", "Slack", "WhatsApp", "iMessage", "Typed by you" | — | inbox, busy | `web/src/components/SourceMark.tsx` |
| Priority and state editable in the cell, with Undo | Not started, In progress, Done, Cancelled, Stale, Noise | — | inbox | `web/src/features/inbox/pickers.tsx` |
| Todo ⋯ menu: Follow up, Hand off, Postpone, Mark as | "Hand off" → toast "Sent to the Main session: …"; state "Noise" | — | inbox | `web/src/features/inbox/actionGroups.tsx`, `packages/core/src/inbox/marks.ts:52` |
| Commitments (Committed, deadline) | "Committed", "due today", "overdue Nd" | — | none (code only) | `web/src/features/inbox/columns.tsx:120-175` |
| Suggested follow-ups (Yes/No answers, Accept, calendar events) | "Accept", "Refuse…", "Create event"… | — | none (code only) | `web/src/features/inbox/followups.tsx` |
| Bulk selection of the whole filtered view | "Select all 397 todos" | — | none (code only) | `packages/core/src/inbox/bulk.ts` |

## Processes page (/processes) and usage bar

| Feature | Labels on screen | Setting (default) | Fake scenario | Source |
|---|---|---|---|---|
| Services outside the budget, "Stop tracking" | groups "Services", "Untracked"; "Stop tracking: free its slot without killing it" | — | processes (icon) | `web/src/features/processes/columns.tsx:79-80,279` |
| Process queue, Force run, Cancel, counters | "Run it now?", "2 running · 1 queued" in the status bar | `processes.enabled` on | processes (see "Fake daemon limits") | `web/src/features/processes/ForceRun.tsx`, `web/src/features/processes/ProcessCount.tsx:27` |
| Usage bar and Details: what each account has left | `mimic · 66% left · …` | — | usage | `web/src/features/usage/UsageBar.tsx` |

## Settings page (/settings)

| Feature | Labels on screen | Setting (default) | Fake scenario | Source |
|---|---|---|---|---|
| "Sessions" tab with Roles (each role's prompt stack; its access: its MCP servers and skills as autocomplete multi-selects, each followed by what the role is allowed, not allowed, turned off for every role or not installed, name by name, then its overlord verbs, fixed by role; its model and effort, each a picker or "Same as the main session", written at once and applying to new sessions of the role only; a stack entry naming a part the workspace no longer has is listed missing, with a Remove that saves the stack without it), Models and Sessions; the Merge section: the call lifetime, then each repository's account and method folded under its name | "Suggest retiring an idle session for (minutes)", "Minutes a merge call lasts" | — | busy | `crates/overlord/src/config/row.rs`, `crates/overlord/src/config/stored.rs`, `crates/overlord/src/merge/settings.rs`, `web/src/features/settings/SectionPane.tsx`, `web/src/features/settings/roles/RolesPane.tsx`, `web/src/features/settings/roles/RoleAccess.tsx`, `crates/overlord/src/api/routes/role_access.rs` |
| The Lead's two prompts: the Lead System then the Lead Personality, each editable and resettable apart | Settings › Roles › Main session: its stack's "Lead System" and "Lead Personality" parts | `soul` migrated into the Lead Personality (`lead-personality`); the Lead System is `lead-system` | none (code only) | `crates/overlord/src/prompts/mod.rs`, `crates/overlord/templates/lead-system.toml`, `crates/overlord/templates/lead-personality.md` |
| Task prompts and Voice beside Roles: the one-shot prompts no session reads (Overlord's and Vigie's) and the Voice, each overridden whole, each row opening with what reads it and when; an old `?section=prompts` link lands on Task prompts | Settings › Sessions › "Task prompts", "Voice": "Shipped default · N lines", "Edit" | `prompt_overrides`, shipped defaults | none (code only) | `crates/overlord/src/config/prompt_rows.rs`, `crates/overlord/src/vigie/merge.rs`, `packages/core/src/settings/sections.ts` |
| Scout source icons: official logo, custom upload | Settings › Integrations › Scouts: "Change Slack icon", "Reset" | per workspace | none (code only) | `web/src/features/settings/SourceIconButton.tsx` |
| Colour themes: five built in (`blue`, the default, `monochrome`, `soft-green`, `colors`, `warm`), imported from and exported to YAML; no colour editor | Settings › Appearance: select, "Import YAML", "Export YAML", "Remove"; a rejected file lists each problem with its line | per browser, `blue` | none (code only) | `web/src/features/theme/`, `packages/core/src/theme/`, `docs/colour-themes.md` |

## Upgrades, offline banner, notifications, PWA

| Feature | Labels on screen | Setting (default) | Fake scenario | Source |
|---|---|---|---|---|
| Upgrades: footer, dialog; GitHub is asked every `upgrade.release-poll-seconds` (15 minutes); with automatic upgrades on, an upgrade is announced `upgrade.countdown-seconds` (10 minutes) before it starts | "Upgrade…", "Check now", "Upgrade automatically" | `upgrade.auto` off | upgrade, upgrade-running, upgrade-failed | `web/src/features/shell/Footer.tsx:161,214`, `web/src/features/upgrade/UpgradeDialog.tsx:105,108`, `crates/overlord/src/upgrade/release.rs:30`, `crates/overlord/src/upgrade/store.rs:47` |
| Offline banner after 30 s, with a close button | "Overlord isn't answering" + X | — | offline | `web/src/features/shell/NotAnswering.tsx:11,96-103` |
| Every notification can be dismissed | X on toasts and banners | — | all | — |
| Overlord installs as an app (PWA) | the browser's install prompt | — | none (the fake daemon offers no install) | `web/vite-plugin-pwa.ts` |

## Roles, schedules and the sessions CLI

| Feature | Labels on screen | Setting (default) | Fake scenario | Source |
|---|---|---|---|---|
| Roles & jobs, Schedules | `/roles`, `/schedules` | — | busy | `web/src/features/roles/`, `web/src/features/schedules/` |
| Sessions call Overlord's verbs as MCP tools; CLI `overlord session …` | (terminal) | — | none | `crates/overlord/src/cli/tree.rs` |
| Run one command on a node: the main session's `node_exec` (CLI `overlord node exec <node> --cmd …` or `--argv …`) runs it as the node daemon's user, never root, and returns its exit code and the start of its output; it goes through the same guard as a session's own shell commands, on the central before anything is sent (a refused command never runs: `not_run` holds the guard's text), and is audited without its output | (agent chat) | `guard.push` (on) | none | `crates/overlord/src/cli/node.rs`, `crates/overlord/src/guard/node_exec.rs` |
| The to-dos exist only while Vigie is on; Vigie runs the scouts, the triage gate, the follow-ups and every list (filters, sort, pages, search, counts) | Settings › Integrations: Vigie (switch, address, token, webhook key, home), Scouts | `vigie.enabled` (off) | none | `crates/overlord/src/vigie/`, `crates/overlord/src/cli/vigie.rs` |
| Sub-agents: the main session gives bounded research or checks to read-only omp sub-agents; a worker may split its own ticket among sub-agents in its worktree and branch, never opening a pull request, a merge, a worktree or a branch through them | (agent chat) | — | none | `crates/overlord/templates/lead-system.toml` (rule `delegate`), `crates/overlord/templates/worker.toml` (rule `splitting`) |
| Design rework: a worker asked to change, revise or rework an interface runs `impeccable` critique, fixes what it finds, then, when the user left the shape open, publishes 3 to 4 alternatives as a `lavish` artifact to Overlord and builds only the one the user chooses in its panel (when the user specified the shape it builds exactly that and critiques its result); backend-only work skips it | (agent chat) | — | none | `crates/overlord/templates/worker.toml` (rule `design`) |
| Lavish artifacts: CLI `overlord lavish <html-file>` publishes an HTML artifact to the web app and `overlord lavish end <html-file>` ends it; The user's feedback arrives as messages in the session's chat. `overlord lavish design` and `playbook [id]` print Overlord's design block before lavish's guidance, `export` and `libraries` run lavish's own, `--help` shows lavish's help under a note on what Overlord replaces, and `poll`, `reply`, `share`, `stop`, `setup` and `server` are refused | (terminal) | — | none | `crates/overlord/src/cli/lavish.rs`, `crates/overlord/src/lavish/wrapper.rs`, `packaging/lavish/design-block.md` |

## Agent runtime, models and MCP logins

- **Agent processes.** Every agent runs on omp 19.4.0 or later (`omp --mode rpc-ui`: the Mac's own omp, installed and upgraded by omp itself, with Overlord's agent dir and daemon and the user's per-user omp root for the browser relay and native addons; `crates/overlord/src/omp.rs`): the main session, sessions, reviewers and the orchestrator, each with its subagents. A session whose omp is missing or cannot be set up fails to start, and the daemon retries it after a back-off.
- **One-shot model calls.** Titles and footprint each send one prompt through `omp -p` and read one text answer (`crates/overlord/src/model/mod.rs`). Each task's watcher calls its model directly over HTTP (`crates/overlord/src/watcher/call.rs`).
- **Models.** Every model is Mimic's: overlordd writes `<agent dir>/models.yml` from Mimic's `/v1/models` (`crates/overlord/src/mimic/models_yml.rs`) and omp reads it. `mimic.url` and the key file `<state>/mimic-key` are the only model settings; a fresh install sets them in the setup screen. The model catalog is `omp models --json` scoped to the providers `models.yml` names (`crates/overlord/src/catalog.rs`).
- **Agent dir.** The agent dir is `~/.local/share/overlord/agent/`, or `$OVERLORD_AGENT_DIR` when it is set (`crates/overlord-core/src/version.rs`).
- **MCP logins.** omp owns them: its credential store (`agent.db`), its refresh when it connects a server, its login flow; Overlord holds no token (`crates/overlord/src/mcp_auth/`) and drives omp only through its typed RPC (`mcp_test`, `mcp_reauth`, `mcp_reauth_result`; omp ≥ 19.4.9-spare.2, `mcp_auth/omp_mcp.rs`). Settings › MCP servers lists the servers of `<agent dir>/mcp.json`. Each HTTP row is omp's own `mcp_test` answer (one contained `omp --mode rpc`): **Mounted**, a login needed (the row's **Log in** button, no state word) or an error. Log in has omp start its login in overlordd's background (`mcp_logins`, `mcp_auth/login.rs`) and opens its authorization URL at once; the row shows the login waiting, then failed with omp's words or Mounted, live through the `mcp-auth` topic. A browser on overlordd's machine comes back to omp's listener by itself; one on another machine ends on a `localhost:<port>/callback` page that does not load, whose address is pasted into the row and relayed to omp's listener (`POST /mcp-auth/redirect`, after a `state` check). Once a login completed every running session is told `/mcp reload`; the CLI twin is `overlord mcp-auth status|login|finish`. Every 15 minutes a pass asks omp about each server and keeps one medium Keep in mind note per workspace ("Apify, Slack logins expired: Log in again") naming the servers that need a login and that some role starts with (`mcp_auth/pass.rs`). A server whose entry sends an `Authorization` of its own needs no login. The header Overlord's earlier token store wrote is taken out of `mcp.json` at each omp start; `mcp-auth.json` is not read any more. Logout lives in omp's terminal UI only (`overlord omp` → `/mcp unauth`).
- **Usage.** Usage, limits and 429s come from Mimic's `/status` and `/requests`: on its control API when Mimic runs on the same host (port and token in Mimic's `control.json`), else on its gateway at `mimic.url` with the gateway key, which Mimic 1.7.0 and later serve them on; an Overlord in a container or on another host shows the usage bar too (`crates/overlord/src/mimic/reads.rs`, `crates/overlord/src/usage/status.rs`).

## Fake daemon limits

- **Processes (`processes` scenario).** "Asked by" reads "Unknown" on every row, and the page says "0 sessions working". The fake writes `session` (`web/e2e/fake/seeds/pool.ts:66`), while the daemon reads `agent` (`crates/overlord/src/processes/files.rs:42`).
- **Alerts (`attention` scenario).** The Alerts band shows only Eve's alert. Dov reads Waiting, not Stopped.
- **No scenario shows:** the navigator or minimap, Reading, the folded Brief, queued messages, commitments, follow-ups, services, the PWA, or the watcher.

## Critical constraints (repeat)

- **Paths.** Every path in this file is relative to the root of the `Les-Sherpas/overlord` repository unless it starts with `/` or `~`.
- **Main session's name.** The fake daemon names its main session "Lead" (`web/e2e/fake/kit.ts:16`). The screen reads "Message Lead…", "Lead waits on 3 answers" and "Lead's model".
- **Words on screen.** Every agent is a "session", the lead is the "main session", and a work item is a "task". Details are in "Overlord vocabulary: session, main session, task".
