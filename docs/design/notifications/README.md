# Notifications redesign: three proposals

Ticket `notifications-redesign-proposals`. **What the owner asked:** "make me a new notification design because the current one is weird and invasive and some notifications are WAY too big, also they all look alike, error/warning/info etc." **This is a proposal set, not an implementation.** Nothing under `web/src` changes on this branch. The owner picks one, and it becomes its own ticket.

| | Proposal | Mockup | In one line |
|---|---|---|---|
| **A** | **The strip** | [`a-strip.html`](a-strip.html) | One line under the header. It never covers anything, shows the most important item, counts the rest, and opens only when you ask. |
| **B** | **Where it happened** | [`b-anchored.html`](b-anchored.html) | The notification appears on the control that caused it, in that control's shape. Anything with no place on screen goes quietly to a tray behind the bell. |
| **C** | **The inbox** | [`c-centre.html`](c-centre.html) | Everything goes to a notification centre, grouped by session and ticket, that opens as a tab of the right dock. Only two things ever pop up: something that failed because of you, and a question that needs your decision. |

**Recommendation: C**, adding B's habit of answering at the control: a short "Copied" receipt on the button, a progress line where the work runs, and Undo next to the row you changed. C already does all three. The reasons are in [Recommendation](#6-recommendation).

Each mockup is one static HTML file: no build, and the fonts and tokens are stored locally. Open it straight from the folder. The bar at the top controls the **width (320, 768 or 1440)**, the **theme (light or dark)**, the **page (chat or settings)** and the **motion (normal or reduced)**. It also has one button per **scenario** (16 of them) and **All states**, which shows every scenario at the chosen width. These parts work in the browser:

- dismissing with × or Escape;
- pausing on hover or focus (the countdown bar stops);
- swiping (up on A's strip and C's pop-up, right on B's page notice and C's Undo bar);
- `Alt+N`, which focuses or opens the notifications;
- the page's own buttons (copy path, Done, the merge-guard switch, the account button in the footer), which fire the matching notification where that proposal puts it.

To freeze a state for a screenshot, add `?frozen=1&s=<scenario>`. Add `&open=1` to open the history, and `&bare=1` to hide the demo bar.

---

## 1. What exists today

`web/src/lib/toast.tsx` wraps **sonner 2.0.8** in six helpers:

| Helper | Stays | Notes |
|---|---|---|
| `toastSuccess` | 5 s (`TOAST_MS`) | |
| `toastInfo` | 5 s | |
| `toastWarning` | 8 s | |
| `toastError` | until dismissed | |
| `toastLoading` | until replaced by id | a message with a spinner icon |
| `toastProcess` | 5 s | one id, so it replaces itself; the command is cut to 48 characters |

Every toast has a close button. `web/src/components/ui/sonner.tsx` places the stack **bottom-right**, adds a **Clear all notifications** button once two are showing, **dismisses every toast on Escape** from anywhere in the page, and takes its colours from `--popover`.

_Screenshots for this document stay in the repository's private archive._

### The 27 calls, in 15 files

| # | File | Call | What it says | Cause |
|---|---|---|---|---|
| 1 | `components/ImageViewer.tsx` | `toastError` | "Couldn't read the image" | you |
| 2–4 | `components/panel/actions.ts` | `toastLoading` → `toastSuccess` (Undo, until dismissed or `undoFor`) / `toastError` | `pendingText`, `doneOf(a).label` ("Marked done: <the whole todo>"), `refusalText` ("Couldn't pause merge-guard: <overlordd's reason>") | you |
| 5 | `features/artifacts/ArtifactPanel.tsx` | `toastError` | "The review couldn't be ended: <reason>" | you |
| 6–7 | `features/brief/Pinned.tsx` | `toastSuccess` / `toastError` | "Command copied" / "The command couldn't be copied" | you |
| 8–9 | `features/chat/Composer.tsx` | `toastSuccess` ×2 | "<session>'s conversation is summarised", "<session> started a new conversation" | you |
| 10 | `features/chat/Queued.tsx` | `toastError` | "<failed>: <reason>" | you |
| 11–12 | `features/files/FilePanel.tsx` | `toastSuccess` / `toastError` | "Path copied" / "The path couldn't be copied" | you |
| 13–16 | `features/inbox/followups.tsx` | `toastSuccess` ×3, `toastWarning` | the sent line, "copied" / "couldn't copy", the calendar change | you |
| 17–18 | `features/processes/verbs.ts` | `toastProcess` / `toastError` | "Running sh -c 'cargo test…" / "Couldn't run it: <reason>" | you |
| 19 | `features/shell/Footer.tsx` | `toastError` | "Couldn't sign out: <reason>" | you |
| 20 | `features/shell/RestartDialog.tsx` | `toastSuccess` | "overlord restarted" | you |
| 21–22 | `features/usage/ContextMeter.tsx` | `toastError` / `toastSuccess` | refusal / "<session>'s conversation is summarised" | you |
| 23 | `lib/copy.ts` | `toastError` | `failed` (every copy button in the app) | you |
| 24 | `pwa.ts` | `toastInfo` (Reload, until dismissed) | "Update available" | the system |
| 25–26 | `routes/enroll.tsx` | `toastSuccess` ×2 | "Passkey added…", "Passkey saved and signed in." | you |
| 27 | `lib/toast.tsx` | `dismissToast` | used by `panel/actions.ts` for inline refusals | — |

Only one of the 27 comes from the system (the update). None comes from an agent. Today the toast is used only to **answer the owner's own clicks**. That is why most of them repeat what the owner has just watched happen.

### 2a. Critique of the current toasts (impeccable, Assessment A)

> ⚠️ DEGRADED: single context. The design review was done by this session from the Storybook renders and the source, not by an isolated sub-agent. Assessment B (the detector) ran separately and is reported below.

Mode: **Operate**. The owner is in the middle of a task, and a notification must not compete with it.

- **[P0] Every kind looks the same.** Measured on the render: every toast is a white `--popover` card with a 1px `--border`, a 16px outline icon, 14px text and a close button. Success, info, warning, error and loading differ **only in a 16px outline glyph**, and that glyph has no colour (`icons={…}` sets no class). In the "five kinds" shot, the error ("Couldn't sign out") has the same weight as the spinner beside it. The kind can only be told apart by reading the words. That fails "instantly distinguishable", and for a colour-blind reader nothing at all distinguishes them.
- **[P0] They cover the working area.** The stack sits bottom-right with `offset` 24px. At 1440 that is directly over the right half of the composer's column and the footer strip. At 768 and 390 it covers the composer outright (shot "A burst on a phone": the three cards hide the send area). This is the "invasive" the owner names.
- **[P0] No size cap.** `toastSuccess(done.label)` gets the whole todo text, "Marked done: Ask Clément whether…", which wraps to **six lines** at 356px. `refusalText` passes overlordd's raw reason through unchanged. Only `toastProcess` cuts its text, at 48 characters, and the whole command is available only on hover (`title`), so a touch screen cannot reach it.
- **[P1] They ask for attention they don't need.** 19 of the 27 calls confirm something the owner just saw happen ("Path copied" while the copy button already turns into a check through `useCopy`, "overlord restarted" after the restart dialog). Each one still slides in, takes up the corner for 5 seconds and has a close button.
- **[P1] Escape clears everything.** `sonner.tsx` calls `toast.dismiss()` with no id. So a single Escape, pressed to close a popover the owner thinks is open, also removes a failure that was meant to stay "until dismissed".
- **[P1] A burst becomes a pile.** Five calls in a second show as a three-card stack with the other two hidden behind it. The cards spread out on hover, and "Clear all notifications" appears beneath them. A repeat of the same message (copy, copy, copy) makes three cards, because nothing removes duplicates.
- **[P1] Screen readers.** Every kind goes through sonner's single `aria-live="polite"` region (`aria-atomic="false"`, in `sonner/dist/index.mjs`), so an error is announced exactly like a success, never as an alert, and waits behind whatever is being read.
- **[P2] Dark contrast.** The Storybook a11y parameter records it: "The toast's text on its popover background measures under 4.5:1 in the dark theme". The test is set to `todo`.
- **[P2] Nothing is kept.** Once a toast times out, the information is gone. An error dismissed by mistake (Escape) cannot be found again.

**Kept by every proposal:** errors stay until dismissed; Undo stays as long as its window lasts; the loading → outcome replacement keeps the same id (the outcome replaces the pending notice in place); a close is always available; the command is cut to one line with the whole of it available on demand.

**Cut by every proposal:** the bottom-right corner; Escape clearing everything; the 5-second success toast for something the owner just saw; an unlimited body length; one shared polite live region for every kind.

### 2b. Detector evidence (impeccable, Assessment B)

`impeccable detect --json` on `web/src/components/ui/sonner.tsx` and `web/src/lib/toast.tsx`: **0 findings**. The detector reads markup and classes, and both files hand their look to sonner, so there was nothing for it to judge. The problems above come from the rendered screenshots.

On the three mockups, the first pass found **4 marquee warnings** (an infinite sliding bar for indeterminate work), **3 side-stripe warnings** (a 3px coloured edge marking errors in B and C), and **16 advisory off-scale radii and font sizes**. All of them were fixed:

- indeterminate work now pulses in place instead of sliding;
- errors are marked by their fill, their octagon and the weight of their title;
- radii were moved to the 4/6/8/12/full scale and type to the 11/12/14 ramp.

Second pass: **0 findings**.

---

## 2. The rules all three proposals share

A proposal decides *where* a notification goes. These rules decide *what* it may be. The owner asked for them explicitly, and they do not change from one proposal to another.

### Size

| Part | Cap | How the cap is enforced |
|---|---|---|
| Title | **one line**, about 48 characters at 320 | `white-space: nowrap; text-overflow: ellipsis`; the full text is in the history and in the accessible name |
| Body | **at most 2 lines** of plain words | `-webkit-line-clamp: 2` |
| Command | **one line**, monospace | clamp 1; the whole command is under Details |
| Technical text (overlordd's raw reason, a stack, a command, an id) | **never in the body** | a **Details** disclosure (`<details>`), monospace, at most 130px tall and scrolling, with a **Copy** button |
| Buttons | at most **two**, plus × | a third choice belongs in a dialog, not a notification |

So `refusalText` becomes **two** strings: the title "Couldn't pause merge-guard", a body that says what it means in words ("A merge slot is called on it. Revoke the call first, or wait for it to lapse."), and the raw `409 Conflict …` behind Details. `doneOf` becomes the title "Marked done" with the todo text as the body (2 lines) instead of being folded into the title.

### The kinds, told apart by more than colour

| Kind | Mark (shape) | Tone (AA text token) | Weight | Motion | Role | Stays |
|---|---|---|---|---|---|---|
| **Success** | solid disc with a check | `--ok` (6.3:1 light, 7.7:1 dark, on the card) | lightest: no fill, or a pill | fades in 100–150ms, no travel | `status` (polite) | 2–3 s, or a 1.2 s receipt on the control (C) |
| **Info** | ring with an "i" | `--info` (6.4 / 7.8) | light | fade | `status` | 6 s, or quiet in the history (B, C) |
| **Warning** | triangle | `--warn` (6.1 / 8.3) | tinted | fade | `status`, or `alert` if you caused it | 10 s |
| **Error** | octagon with an × | `--destructive` (6.0 / 6.0) | heaviest: tinted fill, title in the tone, 650 weight, taller | arrives with a small drop (A, C) | **`alert`** (assertive) | **until dismissed** |
| **Needs you** (decision) | rounded square with "?" | `--purple` (5.7 / 6.5) | heaviest, with the words "Needs you" | drop | **`alertdialog`** (C) / `alert` | **until answered** |
| **Loading / progress** | open arc that turns (pulses under reduced motion) | `--primary` | neutral, with a 2px progress bar | the bar fills; indeterminate work pulses in place | `status`, announced at start and at the outcome only | until the outcome replaces it |

The `-core` tones (2.3–3.5:1 in light) are never used for text or for a mark, only for decoration. Contrast was measured from `tokens.css` and every text pair is ≥ 4.6:1 in both themes (script in the ticket notes). Each mark has a different **shape**, so the kind can be read in greyscale and by people who can't tell the tones apart (WCAG 1.4.1). A screen reader hears the kind as a word: "Failed:", "Needs you:", "Done:".

### When a notification may interrupt

A notification may **appear on its own**, unasked, only when one of these is true:

1. **Something failed because of what you just did** (sign out, pause merge-guard, send). You are waiting for the result, and silence would mean "it worked".
2. **Something needs your decision** and will wait for you (an ask from a session).
3. **What you just did can be undone** for a short time (Marked done, Delete). The Undo is the reason to show it, and it stays exactly as long as the Undo window.

**Everything else is quiet:** a success you watched happen, an FYI from an agent ("FlimsyFranklin opened PR #1204"), an update, a background warning. How quiet depends on the proposal: in A it shows on the strip for a moment and then goes to the history; in B and C it goes straight to the tray or centre with a count on the bell.

### Repeats and bursts

- **The same notification again** (same `key` within 60 s) is **one row with ×N**. Its timer restarts and it twitches once (B, C) or its count pops (A). It never becomes a second card. Exception: loading is never merged, because each operation has its own id.
- **A burst** (several notifications in a second) **never stacks.** A shows one line and "+N". B puts each notification on its own anchor, so there is nothing to stack. C shows one pop-up and "+N more", while the rest go to the centre.
- **Ranking** when only one thing can be shown: Needs you > Error > anything with Undo > Warning > Loading > Info > Success, and the newest first within a rank (`kit.priority`).
- **Staleness** (A): a quiet item that waits behind a louder one for more than 30 s goes to the history instead of appearing late.

### How long each kind stays

| | A · strip | B · anchored | C · inbox |
|---|---|---|---|
| Success you caused | 3 s | 2.5 s in a block, 1.8 s as a bubble on the button | 1.2 s receipt on the control, not kept |
| Info / FYI | 6 s (15 s with a button) | not shown, goes to the tray | not shown, goes to the centre |
| Warning | 10 s | 10 s | goes to the centre |
| Error | until dismissed | until dismissed | until dismissed (the pop-up), then kept in the centre |
| Undo | its window (10 s here; `undoFor` in the app) | its window | its window |
| Needs you | until answered | until answered (header chip) | until answered |
| Loading | until the outcome | until the outcome | until the outcome (a line where the work is) |

Every countdown **pauses** while the pointer is over the notification, while focus is inside it, and while the tab is hidden (WCAG 2.2.1, `kit.autoDismiss`). The remaining time is a 2px bar that drains and visibly stops while paused.

### Keys and focus

- **Escape** never dismisses everything. A: closes the open panel, or else dismisses the one item on the strip. B: dismisses only the notice that has focus. C: closes the pop-up, which stays in the centre. Escape is ignored while a dialog is open, as today.
- **`Alt+N`** is the one shortcut: it focuses the strip (A) or opens and closes the tray or centre (B, C). **Nothing ever moves focus without being asked.** Appearing is announced through the live region, not by taking focus.
- Every × is labelled "Dismiss <title>". Buttons grow to 44px on a coarse pointer.

---

## 3. The three proposals

The shared parts:

- `kit.js`: the frame, the scenarios, the store with deduplication, pausable auto-dismiss, swipe, live regions and Escape.
- `base.css`: the chrome and the kind language.
- `tokens.css`: a copy of `web/src/tokens.css`.

Each proposal is one HTML file that draws only its own notification surface, so all three are compared on the same page with the same copy.

### A · The strip — [`a-strip.html`](a-strip.html)

*One line under the header, never over content. It shows the most important thing, counts the rest, and opens only when you ask.*

**Hierarchy.** A strip 32px tall appears between the header and the page, and the page moves down to make room. The chat log is anchored to the bottom, so the composer does not move. It shows **one** item: the highest-ranked one, with its mark, title, ×N, a body cut to the rest of the line, "+N", and at most one action. Weight follows the kind:

- success and info: 32px on the card colour;
- warning: tinted;
- error: 40px, tinted, title in the tone;
- needs you: 44px, tinted, led by the words **NEEDS YOU**.

Clicking the line opens a panel (a popover under the strip, not a side panel) with the full item: the 2-line body, **Details**, the buttons, and the other items. The bell in the header opens the same panel, and a dot on the bell means something went by unseen.

**Motion.** The strip's height eases in (`grid-template-rows` 0fr → 1fr, 240ms `--ease-move`). A new mark fades with 4px of travel. The ×N count pops (scale 1.18, 150ms). Undo drains a 2px bar along the bottom edge, and progress fills that same bar. Under reduced motion, nothing travels.

**Strengths.** It is the least invasive: nothing ever floats. It is the cheapest to build, and it holds every kind in one place.

**Weaknesses.** It shows one thing at a time, so a second error waits behind "+1". The page moves down 32–44px when the strip appears (the log is anchored to the bottom, so the composer stays put, but a page that reads from the top shifts). It is far from where you clicked: copy a path in the middle of the transcript and the answer appears at the top.

**Build.** **Replaces sonner.** A slot that pushes the layout is not something sonner can draw (`toast.custom` still floats in sonner's own list). The parts:

- the store, ranking and dedupe in `packages/core/src/notify/` (pure, about 200 lines with tests);
- `web/src/features/notify/Strip.tsx` and `NotifyPanel.tsx` (about 250 lines);
- the slot in the shell under the header (`features/shell`);
- the 27 calls move to the new API (§5).

**About 9 files and 700 lines; the least of the three.**

### B · Where it happened — [`b-anchored.html`](b-anchored.html)

*The notification appears on the control that caused it, in that control's shape. Anything with no place on screen goes quietly to a tray behind the bell.*

**Hierarchy.** There is no notification area. Each anchor has a shape:

| Anchor | Shape |
|---|---|
| copy button | a pill on the row ("Path copied", ×3 on repeat) |
| todo row | the row turns into its own outcome ("Marked done · Undo") for the Undo window |
| settings row | a block under the row, with title, body, Details and buttons |
| composer | a block above the target line |
| footer control (Sign out) | a popover pointing at it |
| processes count | a pill above it |

A failure you caused whose anchor **isn't on screen** becomes a page notice at the top of the pane. Anything **not** caused by you, and every success once it fades, goes to the **tray** under the bell, which has a numbered badge. A decision lights a **"Needs you · 1" chip** in the header that opens the tray at its section.

**Motion.** Each shape fades in place with 5px of travel (150ms). Nothing crosses the screen. A repeat replays the entry animation once.

**Strengths.** It gives the clearest cause and effect (Nielsen #1, visibility of system status, at the point of action), and the most local feedback. A burst is not a problem, because every notice has its own place.

**Weaknesses.** Every call site must name its anchor, and the anchor must exist and be visible. A notice placed in a list row disappears when the row scrolls away or the page changes, so the mockup moves them to the tray on a page change. There are six shapes to keep consistent. An error on a control that is off screen has to fall back to the page notice anyway. This is the hardest proposal to test.

**Build.** **Replaces sonner.** The parts:

- the same `packages/core/src/notify/` store, plus an anchor registry: `useNotifyAnchor(id)` returns a ref and the notices for that id;
- one `<Notice>` with six shape variants in `web/src/features/notify/`;
- `Tray.tsx`;
- every one of the 27 calls gains an anchor, and its component renders the slot.

**About 20 files and 1,100 lines; the most of the three.** The tests change the most: each feature test now looks for the notice inside its own row.

### C · The inbox — [`c-centre.html`](c-centre.html)

*Everything goes to a notification centre, grouped by session and ticket, that opens as a tab of the right dock. Only two things ever pop up: what failed because of you, and what needs your decision.*

**Hierarchy.** There are three surfaces, each with one job.

1. **The pop-up**, top centre under the header, far from the composer. One at a time: an error you caused (`role=alert`), or a decision (`role=alertdialog`, focus does not move). It has a kind line ("FAILED · ACCOUNT", "NEEDS YOU · PUZZLEDCARSON"), the title, 2 lines of body, up to 2 buttons, and "+N more". Dismissing it keeps it in the centre as read.
2. **The centre**, a tab of the right dock. The repo rule (`sidePanelGuard.test.ts`) says every side panel is a dock tab, so this is not a drawer. It has filters (All, Unread, Needs you) and **Mark all read**. "Needs you" is listed first, then rows grouped by **session · ticket** with a count, each row showing its Details and actions. On a phone the dock tab takes the full screen.
3. **Things in place.** A success you caused shows a 1.2 s **receipt** on the control and is not stored. Progress is a line where the work is (the settings row, above the composer). Undo is a dark bar above the composer for its window. None of these goes in a toast.

The **bell** sits in the rail on desktop and in the header on a phone. It shows an exact count, its badge turns purple when something needs you, and it tilts once when something new arrives quietly.

**Motion.** The pop-up drops 12px (240ms `--ease-out`). A repeat of the same pop-up nudges it once. The bell tilts once (240ms). The receipt fades. Under reduced motion only the fades remain, and the spinner pulses.

**Strengths.** It interrupts least: two kinds ever pop up, and a burst of 5 produces one pop-up and a count. It also brings a **history** the app doesn't have: a mistaken dismiss can be recovered, and agents' FYIs have somewhere to go without a toast. Grouping by session and ticket matches how the owner thinks about the workspace (PRODUCT.md: "knowing at a glance whether work is moving or stuck").

**Weaknesses.** A third place to check, after Tasks and Needs You. The centre must **reuse** the existing asks (`features/home/NeedsYou`) for its "Needs you" section rather than keep a parallel list, or the two will disagree. Quiet successes rely on the control's own receipt, so a control with no visible state change needs one added (most already have it: `useCopy`'s check).

**Build.** **Removes sonner.** The parts:

- the store, ranking, dedupe and grouping in `packages/core/src/notify/`;
- the history kept in memory for the tab's life (in `sessionStorage` to survive a reload; overlordd does not store notifications, and nothing here needs it to);
- `web/src/features/notify/` with `PopUp.tsx`, `Centre.tsx` (registered as a dock tab kind next to files and Brief, through `ItemSlot`), `Receipt.tsx` and `UndoBar.tsx`;
- the bell in the rail and the phone header;
- the 27 calls move to the new API.

**About 14 files and 900 lines.**

### All states

Every proposal has all 16 scenarios, in light and dark, at 320, 768 and 1440: success, info, warning, error, loading → done, progress, a notification with a button, a command, a long message, a burst of 5, the same notification ×3, a destructive Undo, needs your decision, and FYI. The scenarios run on the **chat** page or the **settings** page, so anchors and in-place lines can be seen.

| Scenario | A · strip | B · anchored | C · inbox |
|---|---|---|---|
| Success | thin line, 3 s | pill on the button, 1.8 s | 1.2 s receipt on the button |
| Info (Update available) | line + Reload, 15 s | tray | centre (bell counts) |
| Warning | tinted line, 10 s | block above the composer, 10 s | centre |
| Error | 40px tinted line, until dismissed | popover on Sign out | pop-up, top centre |
| Loading → done | the edge bar sweeps, then becomes the outcome + Undo | line under the settings row, then the outcome + Undo | line under the row, then the Undo bar |
| Command | mono body, Details in the panel | pill on "2 processes" | centre, with Details |
| Long message | title + body cut to one line; Details in the panel | block under the row, with Details | pop-up with a Details button that opens the centre |
| Burst of 5 | one line (the error) + "+4" | five anchors, one each; FYI to the tray | one pop-up (the error), 4 counted |
| Same ×3 | one line, ×3 | one pill, ×3 | one receipt, ×3 |
| Destructive Undo | line + Undo, drain bar | the todo row becomes "Marked done · Undo" | dark Undo bar above the composer |
| Needs you vs FYI | 44px "NEEDS YOU" line vs a 6 s info line | header chip vs tray only | `alertdialog` pop-up vs bell count |

---

## 4. Comparison

| | A · strip | B · anchored | C · inbox |
|---|---|---|---|
| **Covers content** | never (pushes the page down 32–44px) | never (takes room inside its own block or row) | the pop-up covers the top of the transcript, never the composer; only for errors and decisions |
| **Interrupts for** | every kind, briefly | what you did, where you did it | only failures you caused and decisions |
| **Kinds at a glance** | shape + tint + height + word | shape + tint + where it appears | shape + tint, plus where it appears: in place, pop-up or centre |
| **Burst of 5** | 1 line + "+4" | 5 small local notices | 1 pop-up + bell count |
| **History** | a short list in the panel | tray | full centre, grouped, filters |
| **Sonner** | replaced | replaced | removed |
| **Size of build** | ~9 files, ~700 lines | ~20 files, ~1,100 lines | ~14 files, ~900 lines |
| **Test churn** | low (one slot) | high (each feature asserts its own notice) | medium (pop-up + centre; features assert receipts) |
| **Risk** | a second urgent item waits behind the first | anchors that scroll away; six shapes to keep aligned | a third place to check; must share asks with Needs You |
| **Against DESIGN.md** | none | the in-row overlay is a new pattern for list rows | none: the centre is a dock tab, as the rule requires |

---

## 5. Migration plan for the 27 calls

The API is the same for all three proposals, so the migration doesn't depend on the choice. Only the view changes.

```ts
// packages/core/src/notify/notify.ts: pure, no DOM
type Notice = {
  kind: "success" | "info" | "warning" | "error" | "loading" | "decision";
  title: string;            // one line
  body?: string;            // ≤ 2 lines, words
  details?: string;         // raw reason, command, stack: behind Details
  action?: { label: string; run: () => void };
  undo?: { label?: string; run: () => void; ms: number };
  anchor?: string;          // B and C: where it happened
  key?: string;             // dedupe
  cause: "you" | "system" | "agent";
};
notify(n): Id;  update(id, patch): void;  dismiss(id): void;
```

Steps, each a commit on the implementation ticket:

1. **Core.** `packages/core/src/notify/` holds the store, `priority`, the dedupe window and the policy table for the chosen proposal, with unit tests next to them (Node, no DOM).
2. **View.** The chosen proposal's components go in `web/src/features/notify/` and are mounted in the shell, replacing `<Toaster>`. `sonner` is removed from `web/package.json`.
3. **`lib/toast.tsx` becomes a thin adapter for one commit.** Its six helpers call `notify(…)`, so all 27 calls keep working unchanged while the view is checked.
4. **Then each call site moves, by group:**
   - **The copy group** (`lib/copy.ts`, `Pinned.tsx`, `FilePanel.tsx`; calls 6, 7, 11, 12, 23): successes become the receipt (`useCopy` already flips the button to a check, so the success call is **deleted**); failures become `{ kind: "error", title: "Couldn't copy the path", cause: "you", anchor }`.
   - **Panel actions** (`panel/actions.ts`; 2–4): `pendingText` becomes the loading title, `doneOf` gives the title "Marked done" and **moves the todo into `body`**, and `undo` carries its `undoFor`. `refusalText` **splits** into a title (`Couldn't ${a.failed}`) and `details` (overlordd's reason). A `bodyOf(error)` in `@overlord/api/errors` turns known statuses (409 slot called, 503 restarting) into words.
   - **Processes** (`verbs.ts`; 17, 18): `toastProcess` is **deleted**. "Running <command>" becomes `{ title: "Running", body: command, mono: true, details: command, key: "process" }`. The fixed id becomes the dedupe key.
   - **Chat** (`Composer.tsx`, `ContextMeter.tsx`, `Queued.tsx`; 8–10, 21, 22): "is summarised" and "started a new conversation" become quiet successes (the transcript already shows the event line); failures become errors anchored to the composer.
   - **Follow-ups** (`followups.tsx`; 13–16): "sent" becomes a quiet success; "copied, not sent" becomes a **warning** with the reason in the body.
   - **Shell** (`Footer.tsx`, `RestartDialog.tsx`, `pwa.ts`, `enroll.tsx`, `ImageViewer.tsx`, `ArtifactPanel.tsx`; 1, 5, 19, 20, 24–26): "Update available" becomes `{ kind: "info", cause: "system", action: Reload }` and goes quiet in B and C; the sign-out error is anchored to the account button; "overlord restarted" is deleted (the dialog's own state shows it).
5. **Remove** `lib/toast.tsx`, `components/ui/sonner.tsx`, `sonner.stories.tsx`, `sonner.test.tsx`, and `toast.test.tsx`'s duration tests, which move into the core policy tests.
6. **Stories** for the new view, one per scenario from `kit.js` (the same 16), and the a11y check turned back on (the `todo` in `sonner.stories.tsx` goes away with it).

**Deleted outright:** 3 success calls that repeat what the control already shows: 6 "Command copied", 11 "Path copied" and 20 "overlord restarted". **Made quiet** (moved to the history or a receipt, no longer a toast): 8, 9, 13–15, 22, 24–26. **Rewritten text, with the raw reason moved under Details:** 2–4, 5, 10, 17–19, 21. **Same meaning, new API:** 1, 7, 12, 16, 23.

`AGENTS.md` asks whether omp already does this. It doesn't: in-app notifications in the panel are Overlord's own UI layer, not an omp capability. There is nothing to delegate.

---

## 6. Recommendation

**C, the inbox**, keeping B's best habit (answer at the control), which C already uses for receipts, progress and Undo.

In order of weight:

1. **It answers all three complaints directly.**
   - *Invasive*: only two cases ever pop up, top centre, away from the composer, one at a time.
   - *Too big*: the pop-up and the rows enforce the shared caps, with raw text behind Details.
   - *They all look alike*: the kind now changes **where** something appears (in place, pop-up or centre) as well as its shape, tint and weight. That is the strongest signal of the five.
2. **It interrupts least, measured on the burst.** Five calls in a second give **one** pop-up and a count, against today's three-card pile. A shows one line, but it shows it for every kind. B shows five small notices in five places.
3. **It adds what's missing instead of polishing what's there.** A history grouped by session and ticket means an error dismissed by Escape can be found again, and agent FYIs ("opened PR", "merged") get a home. The app has neither today, and A and B only partly provide them.
4. **It follows the repo's own rules.** The centre is a dock tab (`sidePanelGuard`). The store lives in `packages/core` (layering). No yellow or red text is used to inform: colour marks only failures and decisions.
5. **The build is in the middle (~900 lines) and sonner goes.** A is cheaper but keeps a notice on screen for every kind and has nowhere to put agent FYIs. B gives the best local feedback but needs an anchor at every call site and has the highest test churn.

**If the owner wants the smallest change:** A, and later add C's centre as the strip's panel. **If the owner wants the most direct feedback:** B, building its tray as C's centre so that work isn't lost.

---

## Files and checks

- `a-strip.html`, `b-anchored.html`, `c-centre.html`: the proposals. `kit.js`, `base.css`: shared. `tokens.css`: a copy of `web/src/tokens.css`. `fonts/`: Geist and Geist Mono subsets. No network requests; everything opens from `file://`.
- **Rendered, not just reasoned about:** every proposal × 16 scenarios × light/dark × 320/768/1440 was rendered with headless Chrome, with no page errors. The current toasts were rendered with the real `Toaster` and `lib/toast.tsx` from Storybook.
- **Contrast:** every text and mark pair was computed from `tokens.css` (WCAG relative luminance). The AA tones on the card and on their soft tint measure 4.6–8.3:1 in both themes. The `-core` tones are only decoration.
- **Interactions, driven in Chrome (Playwright), 28 checks, all passing:**
  - A: hover pauses the countdown and leaving resumes it; Escape dismisses the item shown; ×3 dedupe; `Alt+N` focuses the strip; a burst shows the error first with +4; swiping up dismisses; loading resolves to its outcome with Undo.
  - B: the copy pill appears on the row; Done turns the row into Undo, and Undo answers in place; the sign-out popover has `role=alert`; Escape dismisses the focused notice; an FYI only badges the bell; a decision lights the header chip; `Alt+N` opens the tray.
  - C: a burst gives one pop-up and a bell count; Escape and swiping up close the pop-up; a decision is an `alertdialog`; Undo sits above the composer and pauses on hover; `Alt+N` opens the centre as a dock tab with Needs you first.
  - Reduced motion: the spinner pulses instead of turning.
- **Detector:** `impeccable detect --json` on the three mockups gives 0 findings after the fixes in §2b.
- **Not checked:** screen-reader output with a real reader (the roles and live regions are in place, but VoiceOver was not run), and touch swipe on a real device (checked with pointer events in Chrome only).
