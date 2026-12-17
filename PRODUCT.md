# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Owners who run overlord on their own server or on a Mac, through a Linux container, and run their own workspace: one owner per workspace, signed in to the web app with a passkey. Skill is mixed: some run coding agents from the CLI every day, others never touch the CLI and rely on the web app alone. They use it at a desk in the browser and from a phone.

## Product Purpose

overlord runs a main session and the sessions it delegates to. The overlord daemon (`overlord daemon`) schedules and supervises them on the owner's server; the sessions message each other over omp's IRC, and the daemon tells them by notice what they must act on. The web app lets the owner watch and steer that workspace without a terminal. Success is the owner knowing at a glance whether work is moving or stuck, and acting on it in a few taps.

The owner opens the app for these jobs, in this order:

1. Take a quick look: is everything moving, is anything stuck or stalled (the Tasks page).
2. Answer asks and steer: reply to a session, approve or decline.
3. Hold longer conversations with the main session or another session (the session chat).
4. Triage todos.
5. Change settings (every row of `crates/overlord/src/config/settings.rs` is editable from `/settings`).

The merge queue (`/merge`) is a destination, but not a reason the owner opens the app.

## Positioning

The owner talks to one main session, which plans, delegates to sessions, routes reviews to a reviewer pool and merges, while the daemon keeps every session alive on the owner's server. The web app is a supervisor's console for that hierarchy, not a chat client for a single session.

## Operating Context

- **Processes:** overlord runs on Linux: from the apt package, as a compose stack, or in the container a Mac runs as a node. Docker or the package manager supervises the daemon.
- **Messaging:** each session is an omp agent named after its session; `agent://peers?all` lists them and a `write` to `agent://<pid>` messages one. What the daemon, a verb or the panel tells a session is a notice, a prompt delivered into its omp.
- **Serving:** the daemon serves the web app on `127.0.0.1:7380`. Its contract is `openapi.json`, generated from the Rust API (`just openapi`). The web app has one passkey subject, set by `OVERLORD_WEB_SUBJECT`.
- **Data flow:** panel data comes from `GET /api/snapshot`, refetched every `panel.interval`. Session chats stream agent events over SSE.
- **Destinations:**
  - `/`: the main session's chat, with the Dashboard beside it and the Questions button in its head.
  - `/tasks`: a flat table of the tasks, no session in it; `/tasks?task=<slug>` opens a task beside it.
  - `/sessions/<name>`: a chat with any session.
  - `/notes` (the notes and documents the main session pins), `/messages` (the user's todos, the inbound Slack, Gmail, WhatsApp and iMessage messages the scouts found among them; the Needs reply filter shows those waiting on a reply; `/inbox` redirects here), `/actions` (everything waiting on the user, most critical first: open pins, the sessions' questions, the pull requests waiting on their review or assigned to them, and the legacy list `a-toi.md` read-only, its lines whose pull request or issue is merged or closed folded as probably done), `/merge` (the merge queue), `/processes`, `/roles`, `/schedules` and `/settings`.
  - `/setup`: the setup, one form: choose an AI model, name the workspace.
- **No workspace:** a project with no workspace shows "No workspace exists for <project> yet.", a link to `/setup`, and the workspaces recorded on the host.

## Capabilities and Constraints

- **Vocabulary:** every word a person reads comes from `crates/overlord/src/vocab.rs` (one set of default words plus per-term overrides). UI copy names roles, tickets and the workspace through it and never hardcodes them. CLI verbs, API fields, ids and routes use the same words as the UI.
- **Language:** the UI is in English.
- **Layout:** pages are fluid between fixed margins, never a centred fixed-width content column (`web/src/layout.test.ts` enforces it).
- **Density:** the owner prefers seeing more at once over airy spacing; the panel is a dense, glanceable surface.
- **Undecided:** how a non-CLI owner installs overlord (today `just install` from a checkout installs the newest GitHub release), and whether a workspace will ever have more than one signed-in person.

## Brand Commitments

- Name: `overlord`, lowercase.
- Voice: calm and neutral. The default words are plain (main session, session, task, supervisor); no royal, castle or fantasy theming.

## Evidence on Hand

- `packages/api/src/testing/fixtures/snapshot.json`: a realistic snapshot with placeholder names, used by the tests.
- No testimonials, users, metrics or screenshots exist; future work must not invent them.

## Product Principles

1. State before action: the owner sees what is moving, stuck or waiting on them before anything else.
2. The web app is enough: nothing an owner needs to run their workspace depends on the CLI.
3. Words come from the vocabulary, so a workspace reads the same in every surface.
4. Glanceable on a phone, complete at the desk.
5. Public by default: examples, fixtures and docs carry no private names, paths or data.

## Accessibility & Inclusion

WCAG 2.2 AA.
