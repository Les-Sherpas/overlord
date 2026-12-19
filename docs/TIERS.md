# Overlord tiers: Newcomer, Regular, Veteran

This file specifies three tiers of the features listed in `docs/FEATURES.md`, by how long the builder has used Overlord: Newcomer, Regular, Veteran. The code holds neither the workspace `tier` value nor any `feature.*` switch described here; this file specifies them.

## Contents

- Critical constraints
- Tier names in English and French
- Features by tier
- Tier switches: storage and overrides
- `feature.*` switch table
- Features with no tier switch
- Existing settings are not tier gates
- Closed-loop rules per tier
- French on-screen labels
- Critical constraints (repeat)

## Critical constraints

- **Nesting.** Each tier includes the one before it: every `feature.*` switch on for Newcomer is on for Regular, and every switch on for Regular is on for Veteran. Keep that rule on every tier change.
- **Closed loop.** Every alert, ask or stalled state a tier shows has a fix inside that same tier.
- **Requires.** A switch whose "Requires" switch is off is forced off; Settings shows it disabled with the reason.
- **Daemon switches.** A switch of kind `daemon` is enforced by the daemon: its lane, watcher, scout scan, role session or schedule does not run while it is off, whatever the web app shows.
- **Gate with `feature.*` switches only.** `upgrade.auto`, `processes.enabled`, `chat.brief`, `panel.section.*` and the one-key shortcut preference keep their meaning in every tier; a tier only picks their defaults.
- **Core features stay in every tier.** The features listed under "Features with no tier switch" have no switch.

## Tier names in English and French

| Tier | French | You run | Vous pilotez |
|---|---|---|---|
| **Newcomer** | **Nouveau venu** | One conversation. The main session delegates the work and asks you when it needs you. | Une seule conversation. La session principale délègue le travail et vous sollicite quand elle a besoin de vous. |
| **Regular** | **Habitué** | The sessions themselves: you steer them, pick models, sort tasks and run the merge queue. | Les sessions elles-mêmes : vous les orientez, choisissez leurs modèles, triez les tâches et gérez la file de fusion. |
| **Veteran** | **Vétéran** | Automation and resources: roles, schedules, watchers, the process budget, the Inbox and its sources, the CLI and auto-merge. | L'automatisation et les ressources : rôles, planifications, surveillants, budget de processus, Inbox et ses sources, CLI et fusion automatique. |

The three names read as steps in one journey. French feminine forms: "Nouvelle venue", "Habituée"; "Vétéran" does not change. On screen, label with the masculine form: "Niveau : Habitué".

## Features by tier

Each cell lists the features a tier adds; they stay in every tier above.

| Area | Newcomer | Regular | Veteran |
|---|---|---|---|
| Main session chat | Chat; composer with `/` commands, `@` files, `$` tasks; chips; images; stop the turn (press twice); folded thinking and tool calls; jump to the latest message | Steer during a turn; queue for after this turn; "Stop and send"; Cite; Rewind and Summarise; Details toggle; model (⌥P) and thinking level | — |
| Reading | — | Reading column; conversation navigator (outline or minimap) | — |
| Asks and Brief | Ask cards; Questions band ("Now" / "Tonight"); "N asks waiting on you" counter; Brief's Keep in mind (notes and documents in one list); quiet main session | Brief folded into the chat head's Brief button | Home "Needs you" strip (it shows only in a workspace with no main session) |
| Tasks page | Sessions with their tasks; statuses; "PR" column; Asks section; task panel with "Open <name>'s chat"; red counter on the "Tasks" rail item; task menu item "Ask the main session to…" only | Search, filters, Group by; resizable columns; "Show N closed"; full task menu (Steer directly, Abort, Take off, Delete); key A jumps to Asks | Watchers: "Progress" column, "Watch open tickets" |
| Session chats | `/sessions/<name>` read-only: transcript, stopped banner with "Restart"; no composer | Composer in every session chat: you steer the session yourself | — |
| Alerts | Alerts band; each remedy asks the main session, after a confirm | — | — |
| Merge | No lanes: sessions open PRs, the "PR" column links them, you merge on GitHub | `/merge` page; lanes set to "Waiting for you"; overlord lane waits for CI | Lanes that merge by themselves ("Merging by itself") |
| Processes and usage | Budget on, page hidden; the "running · queued" counter shows in the status bar only while a job is queued, and opens "Run it now?" | Usage bar; counter always shown | `/processes`: Cancel, Services, "Stop tracking" |
| Messages | — | — | `/messages` in full: filters, pages, cell editing, ⋯ menu (Hand off…), commitments, follow-ups, bulk selection; Scouts and their icons (Settings › Integrations) |
| Roles and automation | — | Settings › Sessions: Models, Roles | `/roles` (Roles & jobs), `/schedules` |
| Settings | Tier picker ("Niveau"); auto-upgrade toggle | Sessions tab: Models, Roles; Merge: how long a land may go without progress, each repository's account and method | Scout, Processes, watchers; per-switch overrides |
| System | Upgrades; offline banner; dismissible notifications | — | Taught, not gated: CLI `overlord session …`; `$OVERLORD_AGENT_DIR`; PWA |

## Tier switches: storage and overrides

A tier is a preset of `feature.*` switches. Each switch gates one feature, so a feature moves to another tier by changing one cell of the `feature.*` switch table. Nesting, Requires and daemon enforcement are in "Critical constraints".

- **Storage.** The daemon's stored config holds one `tier` value per workspace (`newcomer`, `regular`, `veteran`) plus optional per-switch overrides. The daemon serves the resolved switches to the web app.
- **Overrides.** A Veteran can set any switch by hand. The tier label then reads "Regular (custom)" / "Habitué (personnalisé)".

## `feature.*` switch table

| Switch | Gates | Kind | Newcomer | Regular | Veteran | Requires |
|---|---|---|---|---|---|---|
| `feature.chat.steer` | Ctrl+Enter / ⌘Enter steers a turn in progress. Off: the composer reads "Wait for the reply, or press Esc twice to stop the turn" and Enter does nothing during a turn | web | off | on | on | — |
| `feature.chat.queue` | Enter / Ctrl+Q queues a message for after the turn in progress, the Queued list ("Stop and send", ✕) | web | off | on | on | — |
| `feature.chat.cite` | "Cite" on a message or a passage | web | off | on | on | — |
| `feature.chat.rewind` | "Rewind to an earlier message…" | web | off | on | on | — |
| `feature.chat.summarise` | "Summarise…" | web | off | on | on | — |
| `feature.chat.details` | The "Details" toggle on folded turns | web | off | on | on | — |
| `feature.chat.model` | Model dialog (⌥P), "<session>'s model" | web | off | on | on | — |
| `feature.chat.thinking` | Thinking level in the "…" menu | web | off | on | on | — |
| `feature.reading.column` | Settings › Reading, the reading column | web | off | on | on | — |
| `feature.reading.navigator` | Conversation navigator: outline or minimap | web | off | on | on | — |
| `feature.brief.fold` | "Hide Brief" and the chat head's Brief button. Off: the Brief stays open | web | off | on | on | — |
| `feature.sessions.composer` | Composer in `/sessions/<name>` for any session other than the main one. Off: transcript and stopped banner only | web | off | on | on | — |
| `feature.tasks.find` | Search, "+ Filter", "Group:" | web | off | on | on | — |
| `feature.tasks.columns` | "Columns" menu, resizing, "Reset column widths" | web | off | on | on | — |
| `feature.tasks.closed` | "Show N closed" on a session row | web | off | on | on | — |
| `feature.tasks.menu.steer` | "Steer <name> directly" | web | off | on | on | `feature.sessions.composer` |
| `feature.tasks.menu.abort` | "Abort its turn…" | web | off | on | on | — |
| `feature.tasks.menu.takeOff` | "Take off <name>…" | web | off | on | on | — |
| `feature.tasks.menu.delete` | "Delete now…" | web | off | on | on | — |
| `feature.keys.single` | One-key shortcuts (`/`, A) and their footer toggle. Off: no single-key shortcut, the toggle is hidden | web | off | on | on | — |
| `feature.merge.page` | `/merge` and its rail item | web | off | on | on | — |
| `feature.merge.lanes` | Merge lanes run; Settings › Sessions lists them. Off: no PR enters a lane | daemon | off | on | on | `feature.merge.page` |
| `feature.merge.auto` | A lane may be set to "Merging by itself". Off: every lane is "Waiting for you" | daemon | off | off | on | `feature.merge.lanes` |
| `feature.processes.counter` | The "running · queued" counter: `queued` shows it only while a job is queued, `always` shows it always | web | `queued` | `always` | `always` | — |
| `feature.processes.forceRun` | "Run it now?" from the counter | web | on | on | on | `feature.processes.counter` |
| `feature.processes.page` | `/processes`: Cancel, Services, "Stop tracking" | web | off | off | on | — |
| `feature.usage.bar` | Usage bar and its Details | web | off | on | on | — |
| `feature.settings.models` | Settings › Sessions › Models | web | off | on | on | — |
| `feature.settings.capacity` | Settings › Sessions: "Suggest retiring an idle session for (minutes)" | web | off | on | on | — |
| `feature.settings.roles` | Settings › Sessions › Roles: workspace name, watcher and chat-navigator-title settings (`crates/overlord/src/config/stored.rs`, `crates/overlord/src/config/settings.rs`). It does not configure `/roles` | web | off | on | on | — |
| `feature.roles` | `/roles` (Roles & jobs) and the "Roles & jobs" band on `/tasks`. Off: role sessions do not start | daemon | off | off | on | — |
| `feature.schedules` | `/schedules`. Off: no schedule fires | daemon | off | off | on | `feature.roles` |
| `feature.tasks.watchers` | Watchers run, the "Progress" column, "Watch open tickets" | daemon | off | off | on | — |
| `feature.scout` | Scout scans, Settings › Scout and its source icons | daemon | off | off | on | — |
| `feature.inbox` | `/messages`: pages, filters, cell editing, ⋯ menu | web | off | off | on | `feature.scout` |
| `feature.inbox.commitments` | "Committed", deadlines | web | off | off | on | `feature.inbox` |
| `feature.inbox.followups` | Suggested follow-ups: Accept, Refuse, Create event | web | off | off | on | `feature.inbox` |
| `feature.inbox.bulk` | "Select all N todos" | web | off | off | on | `feature.inbox` |
| `feature.workspace.withoutMain` | A workspace may run without a main session; the Home "Needs you" strip shows then | daemon | off | off | on | — |

## Features with no tier switch

- **Core of every tier.** Main session chat with the basic composer (`/`, `@`, `$`, chips, images, stop the turn, folded turns), ask cards, the Questions band, the asks counter, the Brief tabs, the Tasks table with statuses, "PR" column, Asks section and task panel, the "Ask the main session to…" task menu item, the rail counter, the Alerts band, the stopped banner with "Restart", upgrades, the offline banner and notifications. Together they are Newcomer's closed loop: move one up only together with a replacement.
- **Taught, not gated.** Sessions call `overlord session …` as MCP tools in every tier, so the CLI stays on. The CLI, `$OVERLORD_AGENT_DIR` and the PWA belong to Veteran only in the tutorial order.

## Existing settings are not tier gates

Each setting keeps its meaning in every tier; a tier only picks its default.

| Setting | What it is | Newcomer default | Regular default | Veteran default |
|---|---|---|---|---|
| `upgrade.auto` | Preference | on | off | off |
| `processes.enabled` | Runtime: the process budget | off | off | off |
| "Watch open tickets" | Preference, shown when `feature.tasks.watchers` is on | — | — | on |
| One-key shortcuts (footer, per browser) | Preference, shown when `feature.keys.single` is on | — | on | on |
| `chat.brief` (per browser) | Preference, read when `feature.brief.fold` is on | — | open | open |
| `panel.section.roles`, `panel.section.pins/todos` | Preferences | on | on | on |
| `panel.section.progress` | Experimental, off until the feature is ready; shown on the settings page's Experimental tab | off | off | off |
| `panel.section.graph` | Experimental, off until the Tasks page's Graph view is ready; shown on the settings page's Experimental tab | off | off | off |
| `panel.section.agentation` | Experimental, off until Agentation annotations are ready: on mounts the annotation toolbar and opens the `/agentation/{project}/…` proxy to the local agentation-mcp server; shown on the settings page's Experimental tab | off | off | off |
## Closed-loop rules per tier

1. **Alert remedies.** Every remedy is a message to the main session ("Switch <name> to a model that works…", `web/src/features/workspace/Alerts.tsx:89`), so no tier needs the model picker to act on one.
2. **Process queue for Newcomers.** `feature.processes.counter` = `queued` and `feature.processes.forceRun` on: the counter (`web/src/features/processes/ProcessCount.tsx`) shows only while a job is queued and opens "Run it now?" (`web/src/features/processes/ForceRun.tsx`). The main session cannot run a queued job: the daemon has no alert kind for a queued process (`AlertKind`, `crates/overlord/src/swarm/alerts.rs:198`), and the CLI's only process verb, `overlord job untrack`, stops counting a process without running it.
3. **Merge for Newcomers.** `feature.merge.lanes` off: sessions open PRs, the "PR" column links them, the Newcomer merges on GitHub. `feature.merge.lanes` requires `feature.merge.page`, so a lane never waits on a page nobody sees.
4. **Session chats and the task menu for Newcomers.** `feature.sessions.composer` off: session chats are read-only, with the stopped banner and "Restart". `feature.tasks.menu.steer` requires it, so "Steer <name> directly" goes with it. The task menu keeps "Ask the main session to…".
5. **Inbox.** `feature.inbox` requires `feature.scout`; both are Veteran. Newcomers and Regulars keep their todos in the Brief's Todos tab.
6. **The "Needs you" strip.** It shows only on the home of a workspace with no main session (`web/src/routes/_authed/index.tsx:120-133`). `feature.workspace.withoutMain` gates that state, so the strip follows the switch.
7. **Asks section.** The "N asks waiting on you" counter links to the Asks section on `/tasks`, so the section is core. `feature.keys.single` gates only the A key.
8. **Steering the main session.** With `feature.chat.steer` off, a Newcomer waits for the reply or stops the turn. Enter does nothing during a turn, so no message is lost or queued without the Queued list to undo it.

## French on-screen labels

Overlord has no French locale (no `fr` or i18n file under `web/src/`). These labels serve the tutorial subtitles and a French locale. French typography puts a non-breaking space before `:`, `?` and `!`. `<name>` is the session's name ("Lead" in the fake daemon). "Inbox" and "Brief" stay in English, as product names. A work item is a "task" on screen, so "ticket" in "Watch open tickets" becomes "tâche".

| English | French |
|---|---|
| Newcomer / Regular / Veteran | Nouveau venu / Habitué / Vétéran |
| Level: Regular | Niveau : Habitué |
| Main session | Session principale |
| Chat | Discuter |
| Chat with the main session (<name>) | Discuter avec la session principale (<name>) |
| Session / Task | Session / Tâche |
| Tasks | Tâches |
| Open <name>'s chat | Ouvrir la discussion de <name> |
| Ask the main session to… | Demander à la session principale de… |
| Steer directly | Orienter directement |
| Abort its turn… | Interrompre son tour… |
| Take off <name>… | Retirer à <name>… |
| Delete now… | Supprimer maintenant… |
| N asks waiting on you | N demandes vous attendent |
| Asks | Demandes |
| Alerts | Alertes |
| Restart <name> | Redémarrer <name> |
| Ask the main session to restart <name>? | Demander à la session principale de redémarrer <name> ? |
| Switch <name>'s model | Changer le modèle de <name> |
| <name> stopped | <name> s'est arrêté |
| 2 running · 1 queued | 2 en cours · 1 en attente |
| Run it now? | Le lancer maintenant ? |
| Usage | Consommation |
| Merge queue | File de fusion |
| Waiting for you | En attente de vous |
| Merging by itself | Fusion automatique |
| Upgrade automatically | Mettre à jour automatiquement |
| Keep in mind / Note / Document | À garder en tête / Note / Document |
| Hide Brief / Show Brief | Masquer le Brief / Afficher le Brief |
| Needs you | Vous attend |
| Watch open tickets | Surveiller les tâches ouvertes |
| Progress | Avancement |
| Stop tracking | Ne plus suivre |
| Roles & jobs / Schedules | Rôles et travaux / Planifications |
| Messages | Inbox |

## Critical constraints (repeat)

- **Nesting.** Each tier includes the one before it: every `feature.*` switch on for Newcomer is on for Regular, and every switch on for Regular is on for Veteran. Keep that rule on every tier change.
- **Closed loop.** Every alert, ask or stalled state a tier shows has a fix inside that same tier.
- **Requires.** A switch whose "Requires" switch is off is forced off; Settings shows it disabled with the reason.
- **Daemon switches.** A switch of kind `daemon` is enforced by the daemon: its lane, watcher, scout scan, role session or schedule does not run while it is off, whatever the web app shows.
- **Gate with `feature.*` switches only.** `upgrade.auto`, `processes.enabled`, `chat.brief`, `panel.section.*` and the one-key shortcut preference keep their meaning in every tier; a tier only picks their defaults.
- **Core features stay in every tier.** The features listed under "Features with no tier switch" have no switch.
