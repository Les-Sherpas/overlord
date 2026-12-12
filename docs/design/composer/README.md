# Composer redesign: three proposals, from what the mainstream composers get right

Ticket `composer-redesign-proposals`. **The owner's question:** how should Overlord's chat composer (the box at the bottom of a session pane) be rebuilt for a super nice, sleek UX, taking in popups, buttons, texts. **This is a proposal set, not an implementation.** Pick one and it becomes its own ticket. Nothing under `web/src` is touched by this branch.

| | Proposal | Mockup | One line |
|---|---|---|---|
| **A** | **The editor** | [`a-editor.html`](a-editor.html) | One quiet line until you type; the running turn is a chip that flips; everything else waits behind its door. |
| **B** | **The command bar** | [`b-command-bar.html`](b-command-bar.html) | A target line, a destination you can see and flip, and one action whose label is what Enter does. |
| **C** | **The stack** | [`c-stack.html`](c-stack.html) | The card is the conversation's short-term memory: this turn, then the queue, then what Enter will do to them. |

Open any file directly in a browser (static HTML, no build, fonts and tokens local). The bar at the top of each switches **width (320 / 768 / 1440)**, **theme (light / dark)**, the **state** (15 of them), and **All states**, which stacks every state at the chosen width. Add `?bare=1` for the composer without the demo chrome.

**Recommendation: B**, with two habits taken from C (the queue's per-row verbs) and one from A (the send button's one-word label as a fallback when the routing control is hidden on a phone). Why is in [Comparison](#comparison-cost-fixes-risks) at the end.

---

## 1. What the mainstream composers do (December 2026)

Twelve products, read from their own docs and, where the docs were silent, their source. Each entry: what the box does **while the agent is running**, how mode/model shows, attachments, slash/skills, approvals relative to the box, keys, and what to copy or avoid. Full detail with quotes and links in the subsection per product.

### The one decision every product has to make

Every composer in this survey answers the same question: **while a turn is running, what does Enter do?** There are three camps, and the camp a product is in explains almost all of its other UI.

| Camp | Products | Enter while running |
|---|---|---|
| **Queue by default**, steer is the exception | Claude Code (terminal), Claude.ai/Desktop, Cursor, Amp (queue as deliberate modifier), Copilot default (docs disagree), Zed (per-message steer toggle) | message waits for the turn to end |
| **Steer by default**, queue is the exception | Codex (CLI: Enter injects, Tab queues), Amp (Enter steers by default), Devin Desktop/CLI, Warp (default "Interrupt response") | message reaches the running turn at its next step |
| **Neither: stop or refuse** | ChatGPT (Stop generating; desktop refuses mid-stream messages, web accepts them, undocumented) | nothing happens or the turn is cancelled |

Overlord is in the **third** camp today, by accident: Enter steers, `⌃Enter` queues, `Esc Esc` stops, and the only place that says so is a hint line under the box that truncates to `Esc twic…` at 560px of box width. The three proposals are three different answers to "make the camp deliberate and visible".

### Claude Code — terminal, web and mobile

- **Queue**: "Type a message and press `Enter` while Claude is working. Claude Code queues the message instead of interrupting the turn, and lists the queued entries in the conversation until it sends them." Queued messages render grey until read; `↑` from the first input row takes the whole queue back into the box, one per line. `Ctrl+Enter` / `Ctrl+X Ctrl+S` sends queued messages right away. ([interactive-mode](https://code.claude.com/docs/en/interactive-mode), [keybindings](https://code.claude.com/docs/en/keybindings))
- **Stop**: `Esc` stops the turn and keeps the work done; on a permission dialog `Esc` declines; `Esc Esc` on an empty box clears the draft or opens rewind. `Ctrl+C` interrupts, clears, or exits on a double press. Three meanings on two keys.
- **Model/mode**: `⌥P` switches model without clearing the prompt; `/model`; `Shift+Tab` cycles permission modes shown "at the bottom of the prompt box". On the web, pickers are gone and only `/model sonnet`-style arguments work.
- **Images**: `Ctrl+V` inserts an `[Image #N]` **chip** at the caret "so you can reference it positionally in your prompt". `@` gives file completion; the VS Code surface adds `@file.ts#5-10` ranges.
- **Slash**: `/` lists built-ins, skills and plugin commands; **insertion is text, not a chip**, matching works mid-prompt, and a command executes only when it starts the message. Skills stack: `/skill-a /skill-b do XYZ`.
- **Approvals**: a dialog above the prompt, `Yes` / `Yes, and don't ask again` / `No`, footer "Tab to amend · Esc to cancel".
- **Empty state**: a greyed-out example command from git history; after a response, a grey italic next-prompt suggestion that `Tab` accepts.
- **Verdict** — copy: the queue is **visible, grey until read**, and `↑` is the whole queue's return-to-box gesture. Avoid: `Esc`/`Ctrl+C` overloaded three ways each, and a `Ctrl+Enter` that degrades to `Enter` in some terminals, silently changing semantics.

### Claude.ai / Claude Desktop (the consumer box)

- **Queue as sent bubbles, not a tray**: a message sent mid-reply "waits in the conversation looking like sent messages", the first waiting message offers **Send now**, and `⌘/Ctrl+Enter` interrupts and sends at once. Per-row actions on the queue: **Edit in composer, Send now, Remove**, right-click, drag-to-reorder. ([Desktop changelog](https://claude.com/docs/cowork/changelog.md), v1.52386.0 2026-09-10 and later entries)
- **Stop is durable**: a message stopped before it was read shows "**Stopped, with Retry**" rather than vanishing (v6.28899.2).
- **Model chip** next to send ("The model menu next to the send button controls … model, effort, thinking"), moved to **a row under the box** in the Dec 2026 redesign (v18.57950.1). Mobile: "Tap the model name in the message box."
- **Attachments**: `+` → Add photos & files, drag and drop, paste; 500 MB per file, 20 files per chat; Send is held while "a file was still attaching" (a fixed bug).
- **Approvals**: cards in the transcript, answerable from an empty box: `⌘Enter` allows, `Esc` denies; a timing fix so a send keystroke "cannot approve" a prompt that appears under it.
- **Verdict** — copy: **`Stopped, with Retry`** as a first-class message state, and `⌘Enter` = "stop and send this now" as the steer key. Avoid: moving the model chip between releases.

### ChatGPT (web, desktop, mobile)

- **No queue, no steer**: the documented affordance is Stop generating → Regenerate; on desktop a message cannot be submitted until generation finishes while on web it can, and nothing documents what web does with it. ([release notes](https://help.openai.com/en/articles/6825453-chatgpt-release-notes), [codex#37579](https://github.com/openai/codex/issues/37579))
- **Model is in the composer** ("Model selection now appears in the composer", Apr 2026), tiered Instant/Thinking/Pro; **long-press send** picks a model for one message on mobile.
- **Large-paste-becomes-an-attachment** (>5k or >10k chars by plan) with a reversible "Show in text field".
- **Approvals** above the composer as cards, with a dedicated keyboard mode: `⏎` approve, `Esc` decline ([commands](https://learn.chatgpt.com/docs/reference/commands)).
- **Prompt prediction**: after a reply "a suggested next message … press `Tab` on desktop or web, or `Space` on mobile".
- **Verdict** — copy: the **approval chord pair** `⏎`/`Esc` scoped to "when a request is open", and reversible large-paste-as-attachment. Avoid: web/desktop divergence nobody documents; no keyboard path to Stop at all.

### Codex (CLI + web/cloud + mobile)

- **Two explicit keys**: "Press `Tab` while Codex is working to queue … Press `Enter` while Codex is working to inject new instructions into the current turn." App/web: Steer vs Queue is a **setting**, and queued messages "appear above the composer, where you can edit, reorder, send, or delete them". ([developer-commands](https://learn.chatgpt.com/docs/developer-commands?surface=cli), [prompting](https://learn.chatgpt.com/docs/prompting), [keymap.rs](https://raw.githubusercontent.com/openai/codex/main/codex-rs/tui/src/keymap.rs))
- **Queue editing has its own binding**: `Shift+Left`/`Alt+Up` = "edit the most recently queued message"; `Shift+Right` = step back through the stack.
- **Mode/model on a strip below the composer** in the app: model, reasoning, and permissions ("Ask for approval / Approve for me / Full access").
- **Approvals overlay the composer area**: `y` approve, `a` approve-for-session, `p` approve-for-prefix, `d` deny; on the app `⏎`/`Esc`. Cross-thread approvals name their source thread and `o` opens it.
- **Verdict** — copy: **one binding to edit the last queued message** and a **permission control living under the box**. Avoid: `Ctrl+C` exits the session while `Esc` is the only interrupt.

### Cursor (now shipping as Grok Build)

- **Both directions, by gesture**: `Enter` queues (default), `Cmd/Ctrl+Enter` "force send", `/`-menu; a follow-up can be steered with "Send now" or **Enter twice**, and `Tab` re-routes it "to queue the message for after the turn instead". Queue rows show in order and are **drag-reorderable**. ([overview](https://docs.grok.com/build/agents-window/agent/overview), [keyboard](https://docs.grok.com/build/agents-window/reference/keyboard-shortcuts))
- **Modes**: `Shift+Tab` rotates Agent/Plan/Debug with a mode picker dropdown; **model picker sits at the top of the chat input**; `Cmd+/` cycles models.
- **Paste as context vs paste as text**: `Cmd+V` with code = "Add clipboard as context", `Cmd+Shift+V` = "Add clipboard to input box".
- **Verdict** — copy: **paste-as-context vs paste-as-text** as two chords; the queue as one ordered list under the turn. Avoid: three overlapping "send now" concepts documented without reconciliation; skills hidden as modes behind `⌥Enter`.

### Copilot Chat (VS Code)

- **The send button is a dropdown naming all three outcomes**: "Add to Queue", "Steer with Message", "Stop and Send". Pending messages are visible in the input and **drag-reorderable**, with a drag handle that appears only when a second message of the same type exists. ([chat-overview](https://code.visualstudio.com/docs/chat/chat-overview), [approvals](https://code.visualstudio.com/docs/agents/run/approvals))
- **Four labelled pickers in the input toolbar**: Session Target, Agent, Language model, Permissions (Manual / Assisted / Allow all).
- **Attachments as inline pills** inside the prompt text; `#` references for files/symbols/context; **Screenshot Window** and **Mark Up** on an attached image.
- **Approvals** in the input: Allow Once / In this Session / Always Allow / Skip, with the command shown.
- **Blocked composer**: "This chat is open in another app" — transcript, draft and attachments remain visible, sending/queueing blocked, **Retry** when free.
- **Verdict** — copy: **one control that names all three destinations**, and a real blocked-draft state. Avoid: three primary docs disagreeing on the steer/queue default.

### Zed

- **Queue by default, steer as a per-message toggle**: "toggle 'Steer' on that message … interrupting it at its next step". **Queued messages can be edited or removed**, and every queue verb has a chord (`send immediately`, `send next queued`, `toggle steer first queued`, `edit first queued`, `remove first queued`, `clear queue`). ([agent-panel](https://zed.dev/docs/ai/agent-panel.md), [all-actions](https://zed.dev/docs/all-actions.md))
- **Model in the message editor**, provider logo left of the name; **thread-only overrides** change the model with a **dot** next to the selectors and a "Reset to Defaults".
- **Profiles** (Write / Ask / Minimal) cycled with `Shift+Tab`.
- **Approvals**: in-thread tool card, Allow once / Always for tool / Always for pattern, with `⌘Y` / `⌥⌘Y` / `⌥⌘Z` chords.
- **Verdict** — copy: the **per-message Steer toggle** and the **dot for a thread-only override**. Avoid: stop as a mouse-only button while six queue verbs have chords.

### Warp

- **The richest queue**: an editable, reorderable queue panel above the input ("2 queued", drag, **send now**, **edit inline**, delete, deleted row returns to the input if empty); `⏎ to send` hint appears **only when Enter on an empty input would flush the queue**; on error/`Ctrl+C` the queue **pauses and the first queued prompt returns to the input** for review. Shell commands are never queued. ([prompt-queueing](https://docs.warp.dev/agents/local-agents/interacting-with-agents/prompt-queueing))
- **Placeholder carries state**, verbatim: "Steer the running agent" while streaming, "Ask a follow up" after, "Warp anything" before.
- **Model chip in the input toolbelt**; slash commands insert **text** (`/skill-name` plus arguments); approvals as "a card in place of the input".
- **Verdict** — copy: the **`⏎ to send` hint only when it would fire**, and **pause-and-return-to-input on error**. Avoid: the same keystroke meaning "cancel" or "flush the queue" depending on invisible state.

### Amp

- **Steer is the default**; queue via `Ctrl+O` → `prompt: queue message` or `⌘Enter`; a queued message carries a **`Queued` badge — click it to steer, edit, reorder or delete**. On iOS, long-press send queues. ([keybindings](https://ampcode.com/docs/cli/keybindings), [prompting](https://ampcode.com/docs/prompting))
- **No slash commands at all**: a command palette (`Ctrl+O`) replaced them; skills are invoked in prose.
- **Model selector** with cost spelled out on switch ("the first message after a switch costs more than usual"); the transcript records "Switched to GPT-6.1 Sol · High".
- **Verdict** — copy: the **badge on the message itself** as the queue's control surface. Avoid: `@`-file mentions dropped on web/mobile with no cue, so one composer behaves differently per surface.

### Devin

- **Queue above the box with a count and hints**: "N queued" + `↑ edit` / `↵ send now`; queued messages editable, reorderable, deletable "after Devin stops or the session goes to sleep" too. **Enter on an empty box while busy sends the next queued message immediately.** Desktop/CLI: Enter steers, `Cmd/Ctrl+Enter` queues. (docs.devin.ai release notes, 2026)
- **Agent picker next to the box** ("takes effect with your next message"), an **Agent ⇄ Ask dropdown inside the composer**, and bang keywords (`!lite`) in Slack.
- **Paste >10k characters becomes a file attachment**; a dropped folder is zipped in-browser.
- **Approvals are cards in the worklog**, mergeable by kind, editable before approval; a failed send "returns your text to the composer".
- **Placeholder is context-aware**: asks for help when idle, suggests steering while it works, indicates how to send queued messages.
- **Verdict** — copy: **Enter-on-empty flushes the queue**, the queue's `↵ send now` hint, and a send-failure that gives the text back. Avoid: queue-by-default on web vs steer-by-default on desktop, with the switch buried in Settings.

### Linear (agents)

- No documented steer/queue split; a running agent takes a **new message as a continuation**, sessions expose a state machine (`pending`, `active`, `awaitingInput`, `error`, `complete`, `stale`), and **stop is a protocol signal** ("Send stop request"). ([agent-signals](https://linear.app/developers/agent-signals), [agent-interaction](https://linear.app/developers/agent-interaction))
- Skills are saved from a good conversation and "invoked directly with a slash command in the agent input"; the slash menu shows name + description + creator.
- No user-facing model picker: the model is workspace-level.
- **Verdict** — copy: **session states driving the strip under the box** (`awaitingInput` is a first-class state). Avoid: a composer with no model/mode affordance at all.

### Raycast AI

- **The send button doubles as the mode label**: "The send button shows `Steer Message` or `Queue Message` for the active mode", default Queue, with `⌘↵` doing the opposite **once**. "Promote a queued message: click Steer on it. With no active run, it sends." ([ai-chat](https://manual.raycast.com/ai/ai-chat))
- **`/` is chat state** (model, agent, image), **`@` is context pills** (files, notes, clipboard history, browser tabs, selected text, screenshots) — a clean split of "how this chat is configured" vs "what I'm attaching".
- **Oversize spills instead of failing**: "Raycast saves the full content to a file and gives the model the start of it plus the path."
- **Empty-composer `↑` walks back through your own messages** to edit and re-run; `Esc` gives the draft back. Empty-composer `↵` cancels a run — an invisible, destructive binding.
- **Verdict** — copy: the **self-labelling send button**, `@` for context pills, and oversize-spills-to-file. Avoid: Enter-on-empty cancelling the run, and Esc spent on dictation so there is no muscle-memory stop.

### What this survey settles, and what it leaves to us

**Settled by evidence** (do it, every proposal here does):

1. The running state's Enter semantics must be **visible at the point of action**, not only in a hint line (Warp's changing placeholder, Raycast's labelled send button, Copilot's named send menu, Cursor's on-screen follow-up hints are four independent solutions to one problem).
2. The queue must be **a visible, manipulable list** with per-item **send now / edit / remove**, ordered (Claude, Warp, Devin, Codex, Zed, Cursor all ship it; ChatGPT does not and that is its weakest documented point).
3. **Stop must be reachable** without hunting: beside the box on every product except Zed; `Esc` (often twice) is the shared muscle memory.
4. **A failed send returns the text**, it does not swallow it (Devin; Claude's `Stopped, with Retry`).
5. **The model is a chip near the box**, not buried in a menu (13 of 14 products; Amp, Claude, ChatGPT, Copilot, Cursor, Zed, Warp, Devin all show it inline; Only Overlord and Linear hide it).

**Left to us** (and each proposal answers differently):

- Which destination Enter defaults to when a turn runs. Overlord's agent binds steer on Enter and follow-up on `⌃Enter` (`packages/core`, `app.message.followUp`), so **steer stays the default** and the design's job is to show it and make the alternative one gesture away.
- Whether the queue lives **above the box** (Claude, Warp, Devin, Codex) or **in the box's own top rows** (proposal C). Overlord already renders `Queued.tsx` above the composer, so above-the-box is the smaller change.
- How much of the keyboard model becomes visible. The agent's own keys are fixed; Overlord's hint can only **name them once each**.

---

### 2a. Critique of the current composer (impeccable, Assessment A)

Run against the live component (Storybook, light and dark, 320/1440, plus measurements at 560px) and its source. The findings that shaped the proposals:

- **[P0] At rest, the only full-strength control is destructive.** Measured: Stop is the danger triplet, *enabled*, while Queue and Send are `disabled:opacity-50` because the box is empty. The composer's loudest control is the one that cancels work.
- **[P0] The hint is announced twice to a screen reader.** The textarea's computed description is the two spans concatenated with no separator: `"…Esc twice stops itSteer changes the running turn now…"` (`ComposerHint.tsx`).
- **[P0] Between 768 and 1280px there are no words.** `max-xl:sr-only` hides the desktop hint across the common laptop range; at 560px the toolbar is five unlabelled icons.
- **[P1] Where shown, the hint truncates at the surprise**: "…· Esc twic…" — `line-clamp-1` cuts the two-press stop, the one rule nobody can guess.
- **[P1] The queue is silent**: a labelled section with no live region; a steered message and a queued one leave no distinguishable trace in the composer.
- **[P1] Four names for two actions** (steer/steering, queue/follow-up/queued, "for after it"/"at next step", Stop turn/Stop now?) — the copy is where the intent model leaks.
- **[P1] Conversation surgery is a plain menu row**: "Start a new conversation" and "Rewind…" sit beside the model row in `⋯` with no destructive treatment.
- **[P1] Four radii in one surface** (16px box, full Send, 12px queue panel, 8px controls) and a `shadow-xs` that is not a named elevation.
- **[P1] Chip dismiss buttons miss the touch rule**: 24px → 32px on touch (`pointer-coarse:size-8`), where the codebase uses 44px.
- **[P2]** Placeholder wraps at 320px; placeholder and hint both instruct Enter while busy; the chip tooltip inverts the palette (`bg-foreground`); the toolbar reflows as model/thinking move between the menu and the row.

**Kept by every proposal:** three-part busy row *idea* (stop, queue, send), two-press stop with a live "Press Esc again" line, Enter/`⌃Enter` bound to the agent's own keys, Steering-vs-Queued split with per-item stop-and-send, attachment chips with spinners, caret-anchored completions, the phone context gauge, the footer strip.

**Cut by every proposal:** the duplicated hint spans; `max-xl:sr-only` on the only explanation of the keys; the 16px radius and `shadow-xs`; the circular Send (now a pill or a route-labelled action); value-dependent toolbar items; `role="combobox"` on a multiline textarea (the proposals keep the ARIA 1.2 combobox only in the popover, not on the box).

## 2. Overlord's composer today: every behaviour the redesign must keep

Source: `web/src/features/chat/Composer.tsx` (371 lines) and its neighbours; `Composer.test.tsx` (1,089 lines, 80 tests), `Composer.stories.tsx`, `Queued.tsx`, `ModelPicker.tsx`, `ComposerTools.tsx`, `ComposerHint.tsx`, `ComposerButtons.tsx`, `AttachmentChips.tsx`, `useAttachments.ts`, `useChipEditor.ts`, `composerKeys.ts`, `composerFocus.ts`.

_Screenshots for this document stay in the repository's private archive._

The table is the acceptance list for any proposal. **Every row is accounted for in every proposal** (column per proposal), or dropped with a reason.

| # | Behaviour (source) | A | B | C |
|---|---|---|---|---|
| 1 | **Draft per session**: each session keeps its own box; the page keys `Composer` by session | ✔ | ✔ | ✔ |
| 2 | **Placeholder carries state**: draft when stopped, "Steer <agent>'s running turn…" when busy, "Message <agent>…" otherwise | ✔ | ✔ | ✔ |
| 3 | **Enter sends when idle**, steering when busy (`useSend`, `composerKeys`) | ✔ | ✔ | ✔ |
| 4 | **Ctrl/Cmd+Enter and Ctrl+Q queue a follow-up** while busy (the agent's `app.message.followUp`); as a plain send when idle | ✔ | ✔ | ✔ |
| 5 | **Esc twice stops** the turn (`useArmedStop`); a single Esc over the suggestion menu only closes it | ✔ | ✔ | ✔ |
| 6 | **Stop button arms on first press, stops on second** (`StopButton`, ring + "Stop now?") | ✔ | ✔ (inside the Stop & send segment, armed on first click) | ✔ (running row's stop) |
| 7 | **Send button**: icon-only, disabled when empty or while an image/file is still preparing, with `holding` reason in title | ✔ | ✔ | ✔ |
| 8 | **Queue button** beside Send while busy (`ListEndIcon`) | ✔ as the flip chip | ✔ as the segment | ✔ as the segment |
| 9 | **Queued list** above the box: steering vs queued groups, per-item Stop and send / Remove, "Sending…" and "Not sent … Retry/Dismiss" rows (`Queued.tsx`) | ✔ | ✔ (numbered list with send-now/up/remove) | ✔ (rows in the card) |
| 10 | **Empty state never greys the surface** (`has-disabled:bg-card has-disabled:opacity-100`); a disabled Send is the resting state | ✔ | ✔ | ✔ |
| 11 | **Attachments**: paste, drop anywhere on the composer, attach button; images as thumbnails with spinner, retry on failure, remove; files as chips with name + size, "uploading …" | ✔ | ✔ | ✔ |
| 12 | **100 MB cap** and "over 960 KiB" body cap, each with its reason in plain words | ✔ | ✔ | ✔ |
| 13 | **Slash menu** after `/`: built-ins run locally (`/new`, `/compact`, `/model`, `/tree`) or go to the agent as the prompt; `Tab`/Enter chooses | ✔ | ✔ | ✔ |
| 14 | **Skill chips** (`/skill:name` typed in full becomes a chip, with a warning chip for a missing skill) | ✔ | ✔ | ✔ |
| 15 | **`@` file/folder completion** as chips, with "no match" and "could not list" notices | ✔ | ✔ (popover in the bar's grammar) | ✔ |
| 16 | **`$` task reference** as a card, sent as the reference the session reads | ✔ | ✔ | ✔ |
| 17 | **Chip hint** tooltip on hover, and while the caret sits against a chip | ✔ | ✔ | ✔ |
| 18 | **Cited excerpts** above the box (`CitedList`, from the transcript or an artifact), each editable/removable; "cites N excerpts" | ✔ | ✔ | ✔ |
| 19 | **Model picker**: `⌥P` (not while another field has focus), search with provider prefix and `@role`, current badge, recent group; in the `⋯` menu until the session differs from the workspace default | ✔ | ✔ | ✔ |
| 20 | **Thinking level** picker, inline once non-default, in the menu otherwise; refusals shown | ✔ | ✔ | ✔ |
| 21 | **Conversation actions**: new conversation, rewind (`/tree` with confirmation and draft restore), compact (`/compact` with instructions dialog) | ✔ | ✔ | ✔ |
| 22 | **Sending / failure states**: the message is drawn at once and its failure/retry lives on the message; a refusal shows a role=alert line under the box | ✔ | ✔ | ✔ |
| 23 | **Not-ready states** with reasons: status reading, starting, stopped (draft allowed), overlordd refusing | ✔ | ✔ | ✔ |
| 24 | **Body cap refusal** under the box with the fix ("take an image out or shorten the text") | ✔ | ✔ | ✔ |
| 25 | **Touch**: 44px controls, Enter is a newline and the buttons send, Steer/Queue named in words | ✔ (buttons stay words) | ✔ (segments keep labels until 470px, then icons) | ✔ (segments keep labels until 470px, then icons) |
| 26 | **A11y**: `role=combobox` textarea with `aria-activedescendant`/`aria-controls`/`aria-expanded`, `aria-describedby` to the hint and chip list, `aria-live` status for sending/compacting, `role=alert` for errors, labelled controls | ✔ | ✔ | ✔ |
| 27 | **Phone context gauge** in the composer row, since the strip is hidden below 768px (`ContextGauge`) | ✔ | ✔ | ✔ |
| 28 | **Rewound draft** comes back through the browser's own editing (Ctrl+Z gives it back) | ✔ | ✔ | ✔ |
| 29 | **Cats strip** above the composer (`CatFloor`) | ✔ | ✔ | ✔ |
| 30 | **Focus API**: `focusSend`, `focusComposer` for Lavish's send-queued-prompts | ✔ | ✔ | ✔ |
| 31 | **IME safe**: composition never sends | ✔ | ✔ | ✔ |
| 32 | **Hint line**: keys while idle, agent keys while busy, the disabled reason, the armed-stop line | ✔ | ✔ | ✔ |

**Deliberately dropped, with reason**, in all three proposals:

- The separate **Queue icon button** (B and C keep it only as a segment/destination, A as the flip chip): five controls in one 32px row (stop, queue, send, plus attach and `⋯`) is the current clutter; the queue becomes a destination inside the routing control instead of a third button beside Send. No behaviour is lost: `⌃Enter` still queues and the queue button's click still queues.
- The **`⋯` menu holding model + thinking** (all three promote model to a chip in the bar; the menu keeps conversation actions only). Reason: every surveyed product shows the model; hiding it in a menu was the one unanimous miss in Overlord.
- The **`line-clamp-1` hint** (all three rewrite the hint so it never needs truncation: one sentence for the live key, the rest only where there is room).

---

## 3. The three proposals

Each is a complete mockup, static, self-contained, with the app's real copy and tokens (`tokens.css` copied from `web/src/tokens.css`, Geist subset under `fonts/`). The shared chrome (`base.css`, `mock.js`) draws the rail, the chat header, a transcript stub, the composer area and the footer strip, so each proposal is evaluated in place.

### A · The editor — [`a-editor.html`](a-editor.html)

*One quiet line until you type. The running turn is a chip that flips; everything else waits behind its door.*

**What changes in hierarchy.** The box is the only strong surface; the queue above it is hairlines on a faint fill, each row led by a small word ("at next step" / "after this turn") rather than a label group. Inside the box, the bar holds two doors (attach, `⋯`) and the model chip on the left, then a single **intent chip** (`⟳ Steer 1 ⌄` / `⏱ Queue 1 ⌄`) and the round Send on the right. Nothing in the resting state names a key.

**Motion (≤150ms, reduced motion respected).** The intent chip flips its fill between accent (steer) and muted (queue) with a 150ms background/border transition and no width change (the count is inside a fixed pill); a queue row enters with 100ms opacity + 4px rise; popovers fade+4px in 150ms `--ease-out`; Send's disabled→enabled is a 100ms colour fade. No layout animation on the queue's height (rows animate themselves).

**Typography.** Chat text: `--composer-text` (16px, reading-face, 1.6). Bar words: 12px medium. Queue rows: 13px with an 11px lead. Hint: 12px, the live key in foreground 500, the rest muted. Model chip: 12px with the mono ref only in the popover. Two lines of copy per state, never a paragraph in the box.

**Colour.** Only the intent chip carries a tone: accent triplet while steering (it is the live state), muted while queueing. Stop is the only danger triplet, and only while a turn runs. Errors use `destructive` text on the box's border (`danger-border`) with no fill inside the box; the failed-send row uses `danger-soft`.

**Focus and keyboard.** `Tab` order: queue row actions → attach → `⋯` → model → intent chip → Stop → Send (the DOM order of the mockup; the real one will put Send last and Stop before it). Arrow keys never leave the box; the intent chip flips on `⌥`/`Alt` + click and on `⌘Enter`/`⌃Enter` **for one message** (Raycast's one-shot inversion). `Esc` closes any popover before disarming stop.

**Accessibility.** The intent chip is an `aria-pressed` toggle named in full ("Steering the running turn (1 waiting). Switch to queueing after it"). The queue list is `aria-live="polite"`; failures are `role="alert"` in the hint line and on the row. The popovers are `role="menu"` with a heading; every door is `aria-haspopup` + `aria-expanded`.

**React structure it implies.** `Composer.tsx` keeps its state hooks; the new pieces are `IntentChip.tsx` (props: `busy`, `dest`, `counts`, `onFlip`), `QueueStack.tsx` (reuses `Queued.tsx`'s rows, one line each), and a `DeliverPopover.tsx` shared by attach `⋯` and model (one `Popover` primitive with `role=menu`). `ComposerButtons.tsx` splits into `StopButton` + round `SendButton`. The model chip moves out of `ComposerTools` into the bar (`ModelChip.tsx`), keeping `ModelPicker`'s dialog untouched.

**Cost.** ~7 files touched, ~450 lines changed; `Composer.test.tsx` needs its button-name queries updated (Steer/Queue/Send names stay, so one pass).

### B · The command bar — [`b-command-bar.html`](b-command-bar.html)

*A target line, a destination you can see and flip, and one action whose label is what Enter does.*

**What changes in hierarchy.** Three lines, each with one job. Above the bar, a **target line** names whom you are talking to and what that agent is doing ("To FizzyMeitner · working · Reading Composer.test.tsx · 2m 14s"). Inside the bar, a `⟩` sigil turns the box into a command line. Under the input, **one control row**: attach and `⋯`, the model chip (`Default ⌄`) and the thinking chip (`Low ⌄`), then the routing switch (three glyphs: steer, queue, stop & send) and the primary action, which is the only word on the row and names the chosen destination (`Steer`, `Queue`, `Stop & send`, `Send`). Under the bar, one sentence says what Enter will do in words: **"Enter steers the running turn at its next step."** The queue is a numbered panel above the target line, each row marked "next step" or "after", with per-row send-now / move-up / remove and a footer line "1 of these reaches the turn at its next step". The queue panel is the one place that counts waiting messages; the switch does not repeat them.

**Iterations after the owner's review** (choice: B):

- **Model and effort visible**: both are chips in the control row, glyph + value, no "Model"/"Thinking" label; the label and the shortcut are in the tooltip and the accessible name ("Model: Default · change with ⌥P"). The `⋯` menu no longer holds them. Under 360px of bar each chip is its glyph alone, the value in the tooltip.
- **One row, not two**: the chips sit in the same row as the switch and the action; an earlier iteration stacked them, which read as two toolbars.
- **Glyph-only switch**: the switch carries no words and no counts. The action button already names the mode, and the queue panel right above counts what waits; the switch's job is only to pick. Each glyph's full sentence is its tooltip and accessible name ("Queue: queues after this turn").
- **A compact control size (28px)** is this proposal's one documented exception to DESIGN.md's 32px rule: a command bar carries seven controls on one line, and at 32px each one reads as a button competing with the message. The main action stays 28px too, so the row is one height. The exception is real but narrow, so it is proposed as a **button variant** (`size="compact"`, 28px, 6px radius, 14px icon) in `packages/ui` rather than a one-off class: DESIGN.md gains a line under Buttons, and the same variant serves the queue rows and the chips. The 44px touch rule is kept on `pointer: coarse`.
- **Narrowing order**: words go before controls. Under 640px the target's activity goes, under 520px the action's keycap, under 430px the chips' carets, under 400px the action's word, under 360px the chips' values. No control is ever hidden.

**Motion.** The route segment's checked state moves with a 150ms background+elevation change (no sliding thumb, so it works without measuring). The action's label crossfades over 100ms when the destination changes. Queue rows animate in (100ms) and out (100ms, `--ease-move`). The under-line changes text without animation (it must be readable the instant the key is pressed).

**Typography.** Sigil and queue indices in Geist Mono 12px; the target line in 12px with the agent's name 12px semibold; chip values 12px medium; the action label 12.5px semibold with a 10.5px keycap; the under-line 12px with the destination bold. The switch has no type at all.

**Colour.** The route's checked segment is the card surface on muted (neutral), except **Stop & send**, which checked becomes the danger triplet — the only place red is allowed to be a choice rather than a warning. The action always renders the chosen destination: primary for Steer and Queue, the danger triplet for **Stop & send**.

**Focus and keyboard.** `Tab`: target line (no focus) → queue rows → sigil (not focusable, text) → attach → `⋯` → model → route segments (one radio group, arrow keys within it) → action. `⌘`/`⌃Enter` flips the destination for one message; `⌥1/2/3` (or `Alt`) picks a destination for the next message. `Esc` closes popovers; `Esc Esc` on Stop & send arms then stops.

**Accessibility.** The switch is a `radiogroup`; each glyph is a `radio` whose accessible name is the destination and its sentence ("Queue: queues after this turn"), matching its tooltip. Every destination change announces through the `aria-live` under-line ("Enter will queue after this turn"). The action's accessible name is its label (`Steer` / `Queue` / `Stop & send` / `Send`). The queue panel is the one live count: its header ("Queue 3") is announced as rows join and leave.

**React structure.** `Composer.tsx` gains a `Delivery` state (`"steer" | "queue" | "stop"`) defaulted from `busy` and flipped by keys; new files `TargetLine.tsx` (session name, `StatusBadge` word, the running tool's label from `chat.state`), `RouteControl.tsx` (the radiogroup; pure, testable), `CommandBar` as the renamed layout of the input group, `Underline.tsx` (the sentence; takes `Delivery` and the disabled/error reason). `Queued.tsx` becomes `QueuePanel.tsx` with a numbered list and move-up. `ComposerButtons.tsx` keeps Stop as one destination instead of a button.

**Cost.** ~9 files touched, ~600 lines; the biggest test churn (the send/queue button names become route labels, so `Composer.test.tsx` needs its `getByRole("button", {name:"Steer"})` queries re-pointed at the route radios; the same 80 behaviours stay testable).

### C · The stack — [`c-stack.html`](c-stack.html)

*The card is the conversation's short-term memory: this turn, then the queue, then what Enter will do to them.*

**What changes in hierarchy.** One card contains, top to bottom: the **running row** (a live dot, what the agent is doing now, its elapsed time, and the stop square at its end), then **queue rows** (each led by `steers` or `queued`, with its place: "next step", "after this turn", "#3"), then the editor, then the bar. The order on screen is the order of delivery. The bar keeps icon-only attach/`⋯`/model and gains a two-segment **`Steer | Queue`** control immediately before Send; the sentence under the card states Enter's meaning. The queue is no longer a separate panel above the box — it is the card's second section, which is what makes the card "the short-term memory".

**Motion.** A new queue row inserts at the top of its section with a 150ms reveal (opacity + 3px) and everything under it moves on `--ease-move` (use `motion`'s layout, spring `visualDuration 0.24`); a delivered row fades for 100ms before its text updates to `sent` with a check. The running row's dot pulses (still under reduced motion); its elapsed time does **not** animate. The card's border turns ring-coloured on focus-within in 150ms.

**Typography.** Row leads: 11px, lowercase, semibold, letterspaced (the only "label" voice). Row text 13px. The running row's activity is 13px foreground with its time 11px tabular. The editor and bar are as in A.

**Colour.** The running row sits on an accent tint (40% of accent over card) — the card's only tinted band, which is also where Stop lives. Sent/sending rows are neutral. A failed row is the danger triplet with Retry/Dismiss. The segments use the same checked style as B.

**Focus and keyboard.** `Tab` order: running row's stop → queue rows' verbs → editor → attach → `⋯` → model → Steer/Queue → Send. Queue rows respond to `⌥↑`/`⌥↓` when focus is on one (move), `⌫` removes, `Enter` sends now. `⌃Enter` flips the segment for one message. `Esc Esc` stops from anywhere in the card.

**Accessibility.** The card is a `role="group"` labelled "The turn, its queue and your message"; the rows are a `role="list"` with `aria-live="polite"` and each row's accessible name carries its position ("Queued, 2nd, after this turn: And make sure…"). Stop's name is "Stop the running turn"; its pressed aria-state changes to "Stop now?" on arm. The running row's word is `role="status"` so a screen reader hears "running" and, on end, "sent".

**React structure.** The largest restructure: `SessionChat.tsx` moves `Queued` **inside** the composer's card (or `Composer` accepts `queue`/`unsent`/`state` props and draws them above its editor), new `TurnRow.tsx` (from `chat.state.status`, the running tool from the transcript's last open call, elapsed from `state.since`), `QueueRow.tsx` replacing `Group` from `Queued.tsx`, and `DeliverySeg.tsx` shared with B. `useSend`/`useArmedStop` unchanged.

**Cost.** ~11 files, ~750 lines; the 80 existing tests survive with renames, but `SessionChat.test.tsx` also changes because the queue's DOM moves inside the composer.

---

### Sizes, states and what each proposes for the extra states

All three mockups carry the same 15 states (`Idle, Typing, Long text, Running, Running + 2 queued, Queue selected, Sending, Failed send, Images + file, Over the body cap, Model picker, Slash menu, Attach menu, Not ready, Stopped (draft), Chips in the text`). The state picker in the demo bar switches between them; **All states** stacks them.

| State | A | B | C |
|---|---|---|---|
| **Failed send** | Bad-tinted hint line under the box, Retry/Dismiss on the queue row | Danger notice inside the bar + a danger under-line | Danger row inside the card, Retry/Dismiss |
| **Image uploading / failed** | Thumbnail with a spinner veil; a failed one shows **Retry** over the image | Same, in the bar's attachment strip | Same, inside the card |
| **Over the body cap** | `destructive` hint with the fix; Send stays enabled (so the attempt is explained, not blocked) | Same, under the bar | Same, under the card |
| **Not ready / stopped** | Doors and model hidden; placeholder asks for a draft; the reason in the hint | Target line says "between turns"; bar shows a single "New turn" route and the reason under it | Rows absent; the sentence explains and the bar still drafts |
| **Model picker** | Popover over the bar, search + thinking + recent | Popover anchored above the model chip | Popover anchored above the model chip |
| **Mobile 320** | Model collapses to an icon; hint drops to the live key only; queue actions always visible | Target's activity hidden; chips drop to glyphs, the action to its icon; the switch is glyphs at every width; the under-line names the destination verb | Segment labels hidden, icons kept; position column hidden |

---

## 4. Comparison: cost, fixes, risks

| | A · editor | B · command bar | C · stack |
|---|---|---|---|
| **Idea** | keep the box quiet; make the intent one chip | show target, destination and key at once | fold turn + queue + box into one card |
| **Files touched** | ~7 (`Composer`, `ComposerButtons`, `ComposerTools`, `ComposerHint`, `Queued`, + 2 new) | ~9 (`Composer`, + `TargetLine`, `RouteControl`, `Underline`, `QueuePanel`, + 1) | ~11 (`Composer`, `SessionChat`, `Queued`, `Transcript` reuse, + `TurnRow`, `QueueRow`, `DeliverySeg`) |
| **Rough diff** | ~450 lines | ~600 lines | ~750 lines |
| **Test churn** | low (button names kept) | medium (send/queue become route radios) | high (the queue's DOM moves) |
| **Fixes** | truncating hint (one sentence); invisible queue semantics (the chip names steer/queue and counts); model hidden in `⋯`; five-button row | all of A's, plus: the running turn is visible above the box; the destination is always on screen; the under-line teaches the two keys; the queue is numbered and reorderable | all of B's, plus: the queue reads as part of the turn, not a separate alert; stop is on the running row where the eye is |
| **Leaves unfixed** | the *reason* Enter steers is only in a chip; a first-time user still reads the hint | the bar is denser than today (three segments + action); a 320px phone shows icons for the route | the card is tall with a queue; a busy session's transcript loses vertical room |
| **Risks** | the flip chip is a **toggle of a destructive-ish meaning** (steer vs queue) — must announce the change (`aria-live`) or a misfire sends into the running turn | the route is a **third control row's worth of attention**; on first sight it can read as a mode switch for the agent rather than for Enter | moving `Queued` inside the composer couples two components and their tests; the running row needs a "current activity" fact the transcript already has but the chat state does not expose directly |
| **Best for** | The owner's stated taste (calm, dense, quiet until called) and the smallest safe step | The owner's real pain (Enter's meaning is hidden) with the least copy | the "short-term memory" mental model, and screens where the queue is the job |
| **Against DESIGN.md** | none | the danger triplet used as a **choice** (Stop & send) is a stretch of "a status tone on the row whose state it names" — acceptable only because the choice *is* destructive | the accent tint on the running row is the first tinted band inside a card — allowed as "a state that needs the owner" but should be reviewed |

---

## Recommendation

**The owner picked B** (lavish artifact `art-tos55bng`), and asked for model/effort to be more visible with smaller buttons; the mockup now shows that iteration. **Build B, with A's self-labelling fallback and C's queue verbs.**

Reasoning, in order of weight:

1. **It fixes the actual defect.** The composer's own hint says what Enter does, and it truncates. Every product surveyed spent real design on making the running-state destination visible at the point of action (Raycast's labelled Send, Copilot's named send menu, Warp's placeholder, Cursor's "Send now" affordance). B is the only proposal where the destination is **a control, not a caption**: it can be clicked, and the action repeats its word. A only names it inside a chip; C only names it in a sentence.
2. **It is honest about the camp Overlord is in.** The agent binds steer on Enter; B shows "Enter steers the running turn at its next step" while teaching `⌃Enter` in the same line. It does not flip the default (which would need an agent change) and it does not hide it (which is today's bug).
3. **Its extra surface is justified.** The target line is the one fact the header shows today ("working", the profile) but never next to the box; and "Stop & send" is the action nobody ships cleanly (Copilot names it, everyone else scatters it). B gives it a first-class segment.
4. **The build is medium, and the churn is mechanical.** The route control is pure and testable; the under-line is one component driven by one state; the queue panel is a rename of what exists. A is cheaper but leaves the main defect half-fixed; C is the most coherent but moves the queue's DOM and pays for it in tests.
5. **Take from A** the Send button's one-word fallback on phones (when the route labels collapse to icons, the action still says `Steer`/`Queue`), and **from C** the numbered queue rows with send-now/move-up/remove and the running row's stop.

**If the owner wants the smallest visible change**: A, and the follow-up ticket adds B's under-line only. **If the owner wants the biggest idea**: C, and the queue-in-card move is its own ticket before the rest.

---

## Artifacts, mockup hygiene, and what was checked

- Each mockup is **one self-contained directory**: `tokens.css` (copied from `web/src/tokens.css`), `base.css`, `mock.js`, the three HTML files and a 52 KB Geist subset under `fonts/`. No network requests; opens from `file://`.
- **Checked in a browser, not reasoned about**: every proposal was rendered with headless Chromium at **320 / 768 / 1440** in **light and dark**, in the 15 states.
- **Real copy**: the session name, model names, ticket slug, command list, sizes (960 KiB body cap, 100 MB file cap), the hint strings and the failure strings are taken from `Composer.tsx` / `packages/core` sources; nothing is invented marketing copy.
- **Reduced motion**: each mockup's animations are declared so `prefers-reduced-motion: reduce` drops them (the keyframes are listed at the end of each `<style>`).
- The chat surface (`--reading` paper, the measure, 16px chat text, the footer strip and the mobile hiding of the strip) is drawn as the app draws it, so the composer is judged in its real neighbourhood.
