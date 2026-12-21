# Overlord features

This file lists the Overlord features a builder sees and uses, for builder tutorials. It covers the web app and the CLI of the `Les-Sherpas/overlord` repository.

## Critical constraints

- **Paths.** Every path in this file is relative to the root of the `Les-Sherpas/overlord` repository unless it starts with `/` or `~`.
- **Main session's name.** This file writes the main session's name as "Lead". The screen carries the workspace's own name: "Message Lead…", "Lead waits on 3 answers".
- **Words on screen.** Every agent is a "session", the lead is the "main session", and a work item is a "task". Details are in "Overlord vocabulary: session, main session, task".

## Contents

- Critical constraints
- Overlord vocabulary: session, main session, task
- Main session chat and composer (/)
- Main session asks and the Brief panel
- Tasks page (/tasks)
- Alerts and stopped sessions
- Messages page (/messages)
- Processes page (/processes) and usage bar
- Settings page (/settings)
- Upgrades, offline banner, notifications, PWA
- Roles, schedules and the sessions CLI
- Agent runtime, models and MCP logins
- Critical constraints (repeat)

## Overlord vocabulary: session, main session, task

- **Session.** Every agent is a session. Its profile is `lead`, `worker`, `documentalist` (reports, documents and artifacts: no worktree, branch or pull request), `orchestrator`, or none for a bare session (`crates/overlord/src/profile.rs`).
- **Custom roles.** The main session makes a workspace's ticket roles at runtime with `role set` / `role remove` (each on the user's approval in the panel; `role list`, `role show` read them), with no release: a placement (`scratch`, a documentalist's standing: no repository, worktree, slot or review, and the guard refuses every commit, push and merge; or `worktree`, a worker's delivery cycle), tool groups (`memory`, `lens`), vault on or off, a model and its own prompt. `dispatch --profile` and schedules name one like a built-in; the built-ins' shape is fixed, and the guard's hard limits hold for every role. `generic` (scratch, operational work: maintenance, cleanup, one-off commands, a skill) is the first (`crates/overlord/src/roles.rs`).
- **Main session.** The main session has the `lead` profile. The rail's first item is the main session's word; it opens the main session's chat at `/` (`web/src/features/shell/MainHome.tsx`).
- **Task.** A work item is a "task" (`crates/overlord/src/vocab.rs:56`). A new todo's state reads "not started" (`crates/overlord/src/vocab.rs:76`).
- **Routes.** `/tasks` lists the tasks in one flat table, no session in it. `/sessions` redirects to `/tasks` (`web/src/routes/_authed/sessions.index.tsx:13`). A session's chat is at `/sessions/<name>`.

## Main session chat and composer (/)

| Feature | Labels on screen | Setting (default) | Source |
|---|---|---|---|
| Chat with the main session | the rail's first item (the main session's word, a state dot, its ask count); Idle/Working badge + "Main session" in the chat head | — | `web/src/features/chat/SessionChat.tsx`, `web/src/features/shell/MainHome.tsx` |
| Composer: `/` commands, `@` files, `$` tasks | under-line "Enter starts a new turn", keys "⇧Enter new line · / commands · @ files · $ tasks" | — | `web/src/features/chat/Composer.tsx`, `web/src/features/chat/ComposerHint.tsx`, `packages/core/src/chat/useCompletions.ts` |
| Chips for skills, commands, tasks and files, in the composer and the transcript | chip `<title> #<id>` | — | `packages/core/src/chat/tasks.ts:17`, `web/src/features/chat/TaskChip.tsx` |
| Attached images: up to 4, a prompt body of at most 960 KiB | "Attach an image, a video or any file up to 100 MB (or paste or drop one)" | — | `packages/core/src/chat/images.ts:8,13`, `web/src/features/chat/ComposerMenus.tsx` |
| Model (⌥P) and thinking level | the chip under the box opens the popover "Model and thinking": "Search models", "Thinking level" | — | `web/src/features/chat/ModelPicker.tsx:243` |
| Steer, queue or stop while a turn runs | Enter goes where the route control points: "Queue" (default), "Steer" or "Stop & send"; "Where this message goes" | — | `web/src/features/chat/RouteControl.tsx`, `packages/core/src/chat/delivery.ts` |
| Steer the running turn at its next step | **Ctrl+Enter** (**⌘Enter** on a Mac) takes the other destination: Steer, or Queue while Steer or Stop & send is checked; Ctrl+Q always queues | — | `web/src/features/chat/composerKeys.ts:37`, `packages/core/src/chat/delivery.ts:44` |
| Queued messages: "Stop and send", remove (✕) | box "Queue N"; rows "after this turn" / "next step"; "Stop and send" (press twice), "Remove from the queue" | — | `web/src/features/chat/Queued.tsx` |
| Stop the turn: press twice within 2 s | "Press Esc again to stop the turn" / "Press again to stop the turn" | — | `web/src/features/chat/useComposerRoute.ts:81` |
| Folded thinking and tool calls, Details, jump to the latest message | "Working for…", "Details" (chat head), pill "Start of reply" | Details: per browser, off | `web/src/features/chat/Group.tsx`, `web/src/features/chat/ChatHead.tsx:114`, `web/src/features/chat/Transcript.tsx` |
| Cite a message or a passage: the quote goes into the composer, focused | "Cite" | — | `web/src/features/chat/CiteSelection.tsx` |
| Spin-off: a disposable fork of the session to discuss a passage in a floating window (desktop only) | "Spin-off", "Close the spin-off and discard it" | — | `web/src/features/chat/SpinoffWindow.tsx`, `crates/overlord/src/spinoff.rs` |
| Rewind / Summarise | "Rewind to an earlier message…", "Summarise to make room for more conversation…" | — | `web/src/features/chat/ComposerMenus.tsx`, `web/src/features/chat/TreeDialog.tsx`, `web/src/features/usage/CompactDialog.tsx` |
| Conversation navigator: outline or minimap | panel beside the chat | per browser, **off** | `web/src/features/chat/navigator/` |
| Reading column, "Reading" setting | Settings › Reading | per browser | `web/src/features/reading/` |

## Main session asks and the Brief panel

| Feature | Labels on screen | Setting (default) | Source |
|---|---|---|---|
| Main session's question as a form card in the chat | "Send" (⌘↵), "Dismiss", "Your answer reaches Lead as a message.", "Answered", "Superseded" (a newer ask replaced it) | — | `web/src/features/chat/AskCard.tsx` |
| Questions band at the top of the Brief | "Lead waits on 3 answers", one-tap answers, "Answer", "Dismiss" | — | `web/src/features/brief/QuestionBand.tsx` |
| Artifacts page (`/artifacts`, also the dock's Artifacts tab): everything an agent filed for the user in one list, newest first: reports, research and plans overlord files once their pull request merges (`docs/reports/`, `docs/research/`, `docs/plans/`), Markdown documents, SVG diagrams, image sets and lavish pages, each with its kind, ticket, project and age; filtered by project, ticket and kind. A request for the user's decision, or a step only they can do, is a `question` card, never a note | "Artifacts", "Report", "Document", "Diagram", "Images", "Lavish" | — | `crates/overlord/src/lavish/store.rs`, `crates/overlord/src/api/routes/artifacts.rs`, `crates/overlord/src/merge/report_artifacts.rs` |
| Brief as a dock tab beside Artifacts, Files and Notifications; the tab's badge counts the open asks | "Brief", badge read as "3 asks waiting on you" | open by default | `web/src/features/dock/tabs/builtin.tsx`, `web/src/features/brief/Brief.tsx` (`BriefTab`) |
| Quiet main session: speaks only for a question or a critical alert | (behaviour, no screen) | — | `crates/overlord/templates/lead-system.toml` (rule `quiet`) |
| Home "Needs you" strip: shown when the workspace has no main session, and on a phone, folded to its first row, over the chat's composer | "Needs you": Stopped row (asks the main session to restart), Ask row, Stalled row | — | `web/src/features/home/NeedsYou.tsx`, `web/src/routes/_authed/index.tsx:57,78` |

## Tasks page (/tasks)

| Feature | Labels on screen | Setting (default) | Source |
|---|---|---|---|
| The tasks, one flat table: open ones first, closed ones folded | page "Tasks"; columns "Task", "Status", "PR", "Merge train", "Age", "ID" (off until turned on) and "Progress" (only while `panel.section.progress` is on); bands "Open tasks", "Closed tasks"; "12 tasks" | — | `web/src/features/sessions/TicketsPage.tsx`, `web/src/features/sessions/columns.tsx` |
| Task statuses (6) and session statuses (5) | tasks: Working, Waiting, Stalled, Stopped, Open, Done; sessions: Working, Waiting, Stalled, Stopped, Idle. The table's "Status" column shows the watcher's state tag; its session's activity is a dot before the title | — | `packages/core/src/sessions/status.ts:13,20`, `packages/core/src/sessions/activity.ts` |
| Search, filters Activity, Status and Merge train, grouping Open or closed | "/ search tasks", "Activity", "Status", "Merge train", "Open or closed" | — | `web/src/features/sessions/TicketsPage.tsx:111-129`, `web/src/features/sessions/columns.tsx` |
| Resizable columns, remembered | "Columns" menu, "Reset column widths" | per browser | `web/src/features/table/toolbarMenus.tsx`, `web/src/features/table/columnWidths.ts` |
| Task panel docked beside the table | "Open chat" (named "Open chat with Ann"), "Not started yet" | — | `web/src/features/sessions/TicketPanel.tsx:284-296`, `web/src/features/sessions/TicketsPage.tsx` |
| Overlords: a watcher on the task each session is on (every 30 s by default), its state in the panel; a queued or parked task shows none | "Progress" column and the panel's Progress row | `panel.section.progress` (Experimental, off until the feature is ready); "Watch open tickets" | `crates/overlord/src/watcher/`, `crates/overlord/src/config/stored.rs` |
| Task "…" menu | "Open a terminal here", "Ann's system prompt", group "Act now": "Steer Ann directly" › "Send a message…" / "Abort its turn…", "Take off Ann…"; "Ask the main session to…", "Delete now…" (a held task is stopped, then released) | — | `web/src/features/sessions/TaskMenu.tsx` |
| Terminal tab: the user's own login shell in a dock tab, in the task's worktree, the session's, or the workspace's home for the main session; `OVERLORD_TICKET`, `OVERLORD_BRANCH`, `OVERLORD_SESSION`, `OVERLORD_WORKSPACE` set; a reload or a dropped connection reattaches within two minutes; closing the tab ends the shell; a shell a killed or crashed overlordd left is ended at the next start (only a process still matching its recorded pid and start time); the shell gets only `HOME`, `USER`, `LOGNAME`, `PATH`, `SHELL`, `LANG`, `LC_ALL`, `LC_CTYPE`, `TMPDIR`, `TZ`: `SSH_AUTH_SOCK` is not passed (no setting adds variables), so git over ssh needs the agent started by the shell's login profile; a window is 1 to 1000 cells each way | task menu "Open a terminal here"; chat header "Terminal"; "The shell ended.", "This terminal is open in another tab.", "Use it here" | — | `web/src/features/terminal/`, `crates/overlord/src/terminal/`, `crates/overlord/src/api/routes/terminals.rs` |
| A task's open asks show as its row's chip and in the summary bar's count; every ask, the main session's included, is answered in the Questions dock | "Asks you", "2 asking you" | — | `web/src/features/sessions/AskChip.tsx`, `web/src/features/sessions/Pulse.tsx` |
| Red counter on the rail's "Tasks" item | tooltip "N sessions need attention" | — | `packages/core/src/shell/useShell.ts:47`, `web/src/features/shell/railIndicators.tsx` |

## Alerts and stopped sessions

| Feature | Labels on screen | Setting (default) | Source |
|---|---|---|---|
| "Alerts" band; each remedy asks the main session, after a confirm | "Switch Bob's model", "Restart Dov" → "Ask the main session to restart Dov?" | — | `web/src/features/workspace/Alerts.tsx`, `packages/core/src/workspace/alerts.ts:100-130` |
| Host alerts: a process outside overlordd raises one over the API; Dismiss, no remedy | "builds paused: container memory at 82%" | — | `crates/overlord/src/api/routes/host_alerts.rs`, `packages/core/src/workspace/alerts.ts` |
| Session chat with the "stopped" banner | `/sessions/Dov`: "Dov stopped", "Restart Dov" | — | `web/src/features/chat/Stopped.tsx` |
| A call the guard refused leaves a "blocked by rule" card in Blockers; the user lets the session past that rule from it (the click is the approval, the session is told to retry): once for that exact call, for 30 minutes, until the session ends, or forever (the rule's switch off). Each pass shows on the card with Revoke; the card links to the rule's switch | "Allow once", "Allow for 30 min", "Allow for this session", "Allow forever", "Revoke", "…: its switch in Settings" | — | `web/src/features/blockers/BlockerRow.tsx`, `crates/overlord/src/guard/rule_grants.rs` |
| One on/off switch per guard rule: off, no session's guard checks it (the main session's included), live; a session's change waits for the user's approval | Settings › Security › Guard rules | `guard.rule.<id>` (on) | `crates/overlord/src/config/guard_rule_rows.rs`, `crates/overlord-core/src/guard/mod.rs` |

## Messages page (/messages)

The todos and the scouted inbound messages on one page; `/inbox` and the old Messages page links redirect here. A "Needs reply" chip filters to the messages waiting on a reply (open bands of the Slack, Gmail, WhatsApp and iMessage sources), grouped To answer / Answered / Ignored.

| Feature | Labels on screen | Setting (default) | Source |
|---|---|---|---|
| Numbered pages | "1–50 of 397 todos", "50 per page", keys `[` `]` | URL | `web/src/features/table/Pager.tsx` |
| 6 filters; the count says how many the default view hides | "Attention", "Priority", "State", "Age", "Committed", "Source"; "397 todos · 117 closed hidden" | URL | `web/src/features/inbox/filters.tsx`, `packages/core/src/inbox/filters.ts` |
| Two-line rows with the source's mark | "Gmail (work)", "Gmail (personal)", "Slack", "WhatsApp", "iMessage", "Typed by you" | — | `web/src/components/SourceMark.tsx` |
| Priority and state editable in the cell, with Undo | Not started, In progress, Done, Cancelled, Stale, Noise | — | `web/src/features/inbox/pickers.tsx` |
| Todo ⋯ menu: Follow up, Hand off, Postpone, Mark as | "Hand off" → toast "Sent to the Main session: …"; state "Noise" | — | `web/src/features/inbox/actionGroups.tsx`, `packages/core/src/inbox/marks.ts:52` |
| Commitments (Committed, deadline) | "Committed", "due today", "overdue Nd" | — | `web/src/features/inbox/columns.tsx` (`CommittedBadge`), `packages/core/src/inbox/todoAge.ts` |
| Suggested follow-ups (Yes/No answers, Accept, calendar events) | "Accept", "Refuse…", "Create event"… | — | `web/src/features/inbox/followups.tsx` |
| Bulk selection of the whole filtered view | "Select all 397 todos" | — | `packages/core/src/inbox/bulk.ts` |

## Processes page (/processes) and usage bar

| Feature | Labels on screen | Setting (default) | Source |
|---|---|---|---|
| Services outside the budget, "Stop counting" | places "Service", "Uncounted"; "Stop counting it?" (frees its slot without killing it) | — | `web/src/features/processes/columns.tsx`, `web/src/features/processes/RowActions.tsx` |
| Process queue, Force run, Cancel, counters | "Force run", "Run it now?", "2 running · 1 queued" on the page and in the status bar | `processes.enabled` off | `web/src/features/processes/RowActions.tsx`, `web/src/features/processes/ProcessCount.tsx`, `crates/overlord/src/config/daemon.rs:446` |
| Usage bar and Details: what each account has left | `mimic · 66% left · …` | — | `web/src/features/usage/UsageLine.tsx`, `packages/core/src/usage/mimic-status.ts` |

## Settings page (/settings)

| Feature | Labels on screen | Setting (default) | Source |
|---|---|---|---|
| "Sessions" tab: the sections Roles (each role's prompt stack; its access: its MCP servers and skills as autocomplete multi-selects, each followed by what the role is allowed, not allowed, turned off for every role or not installed, name by name, then its overlord verbs, fixed by role; its model and effort, each a picker or "Same as the main session", written at once and applying to new sessions of the role only; a stack entry naming a part the workspace no longer has is listed missing, with a Remove that saves the stack without it), Task prompts, Voice, Models and Sessions. "Merge" tab: the Merge section, with "Auto-merge", "GitHub accounts" (the `gh` account per repository owner, as `owner=account`; a repository's merge method is read from GitHub, not set here) and "Repositories whose merge deploys" | "Suggest retiring a session idle for (minutes)" | — | `crates/overlord/src/config/row.rs`, `crates/overlord/src/config/stored.rs`, `crates/overlord/src/merge/policy.rs`, `web/src/features/settings/SectionPane.tsx`, `web/src/features/settings/roles/RolesPane.tsx`, `web/src/features/settings/roles/RoleAccess.tsx`, `crates/overlord/src/api/routes/role_access.rs` |
| The Lead's two prompts: the Lead System then the Lead Personality, each editable and resettable apart | Settings › Roles › Main session: its stack's "Lead System" and "Lead Personality" parts | `soul` migrated into the Lead Personality (`lead-personality`); the Lead System is `lead-system` | `crates/overlord/src/prompts/mod.rs`, `crates/overlord/templates/lead-system.toml`, `crates/overlord/templates/lead-personality.md` |
| Task prompts and Voice beside Roles: the one-shot prompts no session reads (Overlord's and Vigie's) and the Voice, each overridden whole, each row opening with what reads it and when; an old `?section=prompts` link lands on Task prompts | Settings › Sessions › "Task prompts", "Voice": "Shipped default · N lines", "Edit" | `prompt_overrides`, shipped defaults | `crates/overlord/src/config/prompt_rows.rs`, `crates/overlord/src/vigie/merge.rs`, `packages/core/src/settings/sections.ts` |
| Scout source icons: official logo, custom upload | Settings › Integrations › Scouts: "Change Slack icon", "Reset" | per workspace | `web/src/features/settings/SourceIconButton.tsx` |
| Colour themes: five built in (`blue`, the default, `monochrome`, `soft-green`, `colors`, `warm`), imported from and exported to YAML; no colour editor | Settings › Appearance: select, "Import YAML", "Export YAML", "Remove"; a rejected file lists each problem with its line | per browser, `blue` | `web/src/features/theme/`, `packages/core/src/theme/`, `docs/colour-themes.md` |

## Upgrades, offline banner, notifications, PWA

| Feature | Labels on screen | Setting (default) | Source |
|---|---|---|---|
| Upgrades: footer, dialog; GitHub is asked every `upgrade.release-poll-seconds` (15 minutes); with automatic upgrades on, an upgrade is announced `upgrade.countdown-seconds` (10 minutes) before it starts | "Upgrade…", "Check now", "Upgrade automatically" | `upgrade.auto` off | `web/src/features/shell/Footer.tsx:161,214`, `web/src/features/upgrade/UpgradeDialog.tsx:64,79`, `crates/overlord/src/config/daemon.rs:143-146`, `crates/overlord/src/upgrade/store.rs:47` |
| Offline banner after 30 s, with a close button | "Overlord isn't answering" + X | — | `web/src/features/shell/NotAnswering.tsx`, `packages/core/src/shell/notAnswering.ts:6` |
| Every notification can be dismissed | X on toasts and banners | — | — |
| Overlord installs as an app (PWA) | Settings › Install app, the browser's install prompt | — | `web/src/features/settings/InstallApp.tsx`, `web/vite-plugin-pwa.ts` |

## Roles, schedules and the sessions CLI

| Feature | Labels on screen | Setting (default) | Source |
|---|---|---|---|
| Roles & jobs, Schedules | `/roles`, `/schedules` | — | `web/src/features/roles/`, `web/src/features/schedules/` |
| Sessions call Overlord's verbs as MCP tools; CLI `overlord session …` | (terminal) | — | `crates/overlord/src/cli/tree.rs` |
| Run one command on a node: the main session's `node_exec` (CLI `overlord node exec <node> --cmd …` or `--argv …`) runs it as the node daemon's user, never root, and returns its exit code and the start of its output; it goes through the same guard as a session's own shell commands, on the central before anything is sent (a refused command never runs: `not_run` holds the guard's text), and is audited without its output | (agent chat) | `guard.push` (on) | `crates/overlord/src/cli/node.rs`, `crates/overlord/src/guard/node_exec.rs` |
| Run one command on a Mac itself: the main session's `node_host_exec` (CLI `overlord node host-exec <vault node> --argv …`) runs it on macOS as the Mac's user with their login environment (Homebrew, their SSH agent), outside every container, through the Mac's vault node and helper; any other session is refused; the Mac confirms per `nodes.host-exec` (`ask`: the exact argv then Touch ID each time; `grant-30m`: one Touch ID for 30 minutes, `node_host_exec_lock` ends it; `never-ask`; `off`), never looser than its own `OVERLORD_MAC_HOST_EXEC`; audited without its output | (agent chat), Settings › Security › Commands on your Mac (host-exec) | `nodes.host-exec` (ask) | `crates/overlord/src/cli/host_exec.rs`, `crates/overlord/src/node/node_vault/host_exec.rs`, `docker/server/mac-node/overlord-mac-host-exec` |
| Commands on a node without a prompt there: each node has a row, set by the user alone (a session's `config set` waits for the user's approval in the panel). `approve` runs read-only commands (`uname`, `whoami`, …) at once and asks for Touch ID on the node for every other `node_exec` and every approved machine change; `unattended` runs them all with no prompt on the node; `off` runs none. Switching to `unattended` (or out of `off`) asks for Touch ID on the node once, and the row warns until the node's user approves it; switching back to `approve` or to `off` applies at once. The node keeps the mode in its own `overlordd.json` (`nodes.exec`), so its user can also set it there. 1Password and Bitwarden grants always ask for Touch ID on the node, whatever the mode | Settings › Sessions › Capacity: "Commands on <node>" (approve, unattended, off); CLI `overlord config set --id nodes.exec.<node> --value unattended` | `nodes.exec.<node>` (approve) | `crates/overlord/src/node/exec_setting.rs`, `crates/overlord/src/node/node_exec.rs` |
| The to-dos exist only while Vigie is on; Vigie runs the scouts, the triage gate, the follow-ups and every list (filters, sort, pages, search, counts) | Settings › Integrations: Vigie (switch, address, token, webhook key, home), Scouts | `vigie.enabled` (off) | `crates/overlord/src/vigie/`, `crates/overlord/src/cli/vigie.rs` |
| Sub-agents: the main session gives bounded research or checks to read-only omp sub-agents; a worker may split its own ticket among sub-agents in its worktree and branch, never opening a pull request, a merge, a worktree or a branch through them | (agent chat) | — | `crates/overlord/templates/lead-system.toml` (rule `delegate`), `crates/overlord/templates/worker.toml` (rule `splitting`) |
| Review before merge: overlord reviews every new head of an attached merge slot itself (omp's reviewer, read-only, on that exact sha, about 90 s after it first sees the head, red heads included) and records it as `overlord`; the holding session need not review or record anything. Findings are sent to the holder (the orchestrator when the holder cannot be told), who fixes and pushes (the new head is reviewed again) or dismisses what is wrong with `merge_review` (`findings: 0`, `summary` why) on that head; the newest review on a head wins. `merge_review` (`slot`, `tool` `omp-review` or `ocr`, `head`, `findings` still open, `summary`) is also the fallback when overlord's review was skipped (a head over 16 000 changed lines) or failed. Overlord marks the slot ready once the newest review on its exact head left no finding open and every check is green; `merge_update` with `ready` is refused while that review is under way, left findings open, failed or was skipped with none recorded by hand, with a red, running or missing check, or with a conflict; the orchestrator calls ready slots and never waits on a review | (agent chat); a slot's `self_review` in `merge_status` | — | `crates/overlord/templates/merge.toml` (rule `slot-ready`), `crates/overlord/src/merge/head_review/mod.rs`, `crates/overlord/src/merge/slots/self_review.rs` |
| Design rework: a worker asked to change, revise or rework an interface runs `impeccable` critique, fixes what it finds, then, when the user left the shape open, publishes 3 to 4 alternatives as a `lavish` artifact to Overlord and builds only the one the user chooses in its panel (when the user specified the shape it builds exactly that and critiques its result); backend-only work skips it | (agent chat) | — | `crates/overlord/templates/worker.toml` (rule `design`) |
| Lavish artifacts: `artifact_publish` (`overlord artifact publish <file>…`, `title`) files one HTML page, one Markdown file, one SVG or up to 20 images in the Artifacts space (the files are copied under `<state>/artifacts/`), `artifact_end` ends a lavish page and `artifact_list` lists them; the user's feedback on a lavish page arrives as messages in the session's chat. `overlord lavish design` and `playbook [id]` print Overlord's design block before lavish's guidance, `export` and `libraries` run lavish's own, `--help` shows lavish's help under a note on what Overlord replaces, and `poll`, `reply`, `share`, `stop`, `setup` and `server` are refused | (terminal) | — | `crates/overlord/src/cli/artifact.rs`, `crates/overlord/src/cli/lavish.rs`, `crates/overlord/src/lavish/wrapper.rs`, `packaging/lavish/design-block.md` |

## Agent runtime, models and MCP logins

- **Agent processes.** Every agent runs on omp 19.4.0 or later (`omp --mode rpc-ui`: the Mac's own omp, the Les Sherpas fork the user installs and upgrades, tested at the build `packaging/pins.lock` pins, which the server images install too; with Overlord's agent dir and daemon and the user's per-user omp root for the browser relay and native addons; `crates/overlord/src/omp.rs`): the main session, sessions and the orchestrator, each with its subagents. A tool or MCP server a session mounts mid-turn (`o2ctl mcp mount`) reaches its model at once, at the cost of one prompt cache break (`context.applyToolChangesImmediately` in the overlay). A session whose omp is missing or cannot be set up fails to start, and the daemon retries it after a back-off.
- **One-shot model calls.** Titles and footprint each send one prompt through `omp -p` and read one text answer (`crates/overlord/src/model/mod.rs`). Each task's watcher calls its model directly over HTTP (`crates/overlord/src/watcher/call.rs`).
- **Models.** Every model is Mimic's: overlordd writes `<agent dir>/models.yml` from Mimic's `/v1/models` (`crates/overlord/src/mimic/models_yml.rs`) and omp reads it. `mimic.url` and the key file `<state>/mimic-key` are the only model settings; a fresh install sets them in the setup screen. The model catalog is `omp models --json` scoped to the providers `models.yml` names (`crates/overlord/src/catalog.rs`).
- **Agent dir.** The agent dir is `~/.local/share/overlord/agent/`, or `$OVERLORD_AGENT_DIR` when it is set (`crates/overlord-core/src/version.rs`).
- **MCP logins.** omp owns them: its credential store (`agent.db`), its refresh when it connects a server, its login flow; Overlord holds no token (`crates/overlord/src/mcp_auth/`) and drives omp only through its typed RPC (`mcp_test`, `mcp_reauth`, `mcp_reauth_result`; omp ≥ 19.4.9-spare.2, `mcp_auth/omp_mcp.rs`). Settings › MCP servers lists the servers of `<agent dir>/mcp.json`. Each HTTP row is omp's own `mcp_test` answer (one contained `omp --mode rpc`): **Mounted**, a login needed (the row's **Log in** button, no state word) or an error. Log in has omp start its login in overlordd's background (`mcp_logins`, `mcp_auth/login.rs`) and opens its authorization URL at once; the row shows the login waiting, then failed with omp's words or Mounted, live through the `mcp-auth` topic. A browser on overlordd's machine comes back to omp's listener by itself; one on another machine ends on a `localhost:<port>/callback` page that does not load, whose address is pasted into the row and relayed to omp's listener (`POST /mcp-auth/redirect`, after a `state` check). Once a login completed every running session is told `/mcp reload`; the CLI twin is `overlord mcp-auth status|login|finish`. Every 15 minutes a pass asks omp about each server and keeps one medium Keep in mind note per workspace ("Apify, Slack logins expired: Log in again") naming the servers that need a login and that some role starts with (`mcp_auth/pass.rs`). A server whose entry sends an `Authorization` of its own needs no login. The header Overlord's earlier token store wrote is taken out of `mcp.json` at each omp start; `mcp-auth.json` is not read any more. Logout lives in omp's terminal UI only (`overlord omp` → `/mcp unauth`).
- **Usage.** Usage, limits and 429s come from Mimic's `/status` and `/requests`: on its control API when Mimic runs on the same host (port and token in Mimic's `control.json`), else on its gateway at `mimic.url` with the gateway key, which Mimic 1.7.0 and later serve them on; an Overlord in a container or on another host shows the usage bar too (`crates/overlord/src/mimic/reads.rs`, `crates/overlord/src/usage/status.rs`).

## Critical constraints (repeat)

- **Paths.** Every path in this file is relative to the root of the `Les-Sherpas/overlord` repository unless it starts with `/` or `~`.
- **Main session's name.** This file writes the main session's name as "Lead". The screen carries the workspace's own name: "Message Lead…", "Lead waits on 3 answers".
- **Words on screen.** Every agent is a "session", the lead is the "main session", and a work item is a "task". Details are in "Overlord vocabulary: session, main session, task".
