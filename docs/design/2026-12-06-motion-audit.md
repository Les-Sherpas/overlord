# Motion audit: where fluid motion would make overlord feel finished

overlord is an Operate surface (PRODUCT.md, `impeccable` mode Operate). Its motion serves orientation, feedback and continuity, never decoration. This audit lists the moments where a state change is hard to follow today, ranks them, and fixes one motion language for all of them. It builds nothing: each pick becomes its own ticket.

The reviewed live prototype (today beside proposed, all twelve moments, reduced-motion toggle) is `2026-12-06-motion-audit/prototype.html`; open it in a browser.

Method: `impeccable` (`animate`, `polish`, `delight`, `critique`, mode Operate), run on the web app over `just web-fake` (scenarios `busy`, `attention`, `streaming`, `steered`, `long-text`, `readability`), at 1440 px and 390 px, in light and dark. Each moment was driven in Chromium. A MutationObserver logged what mounted and unmounted and whether any animation ran on it; scroll and width were sampled every 50–60 ms. The audit ran on `main` at 6.4.0, after the P1 layout (#933, #935, #937, #938, #940) and the shared EventLine (#939). It uses no screenshots of real conversations.

## The finding

Entrances are mostly handled already: dialogs fade in, the Brief slides in, a group body opened by a click fades in, and a cited jump scrolls smoothly and then flashes its row. What is missing is exits and in-place changes. A row removed by Done unmounts in one frame and the rows below jump up. The ask dialog unmounts and remounts between two asks. A status chip swaps between two frames. The Brief, the bulk bar and the floating chat buttons all vanish instantly. Every proposal below gives one of these moments a beginning and an end.

## Motion language

This extends the pair `motion-install` ships (`--motion-duration` / `MOTION_DURATION_S`, `--ease-out` / `MOTION_EASE` in `web/src/lib/motion.ts`); it does not replace it.

| Token | Value | For |
|---|---|---|
| `--motion-fast` | 100 ms | exits, a control leaving, press feedback |
| `--motion-duration` (exists) | 150 ms | routine change: a fold, a chip swap, a panel or bar coming in, a count rolling |
| `--motion-slow` | 240 ms | layout travel: rows closing up, the rail folding, a side panel sliding in |
| `--ease-out` (exists) | `cubic-bezier(0.16, 1, 0.3, 1)` | fades and shifts under 24 px that arrive |
| `--ease-move` | `cubic-bezier(0.4, 0, 0.2, 1)` | anything that travels or resizes (width, height, a panel, a list closing up), and every exit |
| spring | `{ type: "spring", visualDuration: 0.24, bounce: 0 }` | Motion `layout` only: critically damped, no overshoot, keeps its velocity when interrupted |

Rules:

- An exit runs faster than its entrance.
- A width or height that moves uses `--ease-move`, not `--ease-out`. `--ease-out` covers 90% of its distance in the first third of the time; on a 250 px panel that is a 130 px first frame, which read as bumpy in review (M2, M7, M10). `--ease-move` starts gently: the first frame is under 50 px.
- A column and its neighbour move on one clock (M7 the Brief and the chat, M10 the panel and the table), never one after the other.
- No bounce, elastic or linear curves.
- Movement stays under 24 px. Motion explains where something went; it does not travel the screen.
- Reduced motion: `index.css` already keeps colour and opacity transitions and drops movement, and Motion's `reducedMotion="user"` does the same for its components. Every proposal falls back to a fade; none to nothing.

## Ranked sweet spots

Value is clarity plus feel for the owner's jobs in PRODUCT.md's order. Cost is performance in long lists and transcripts first, then build effort and risk.

| # | ID | Moment | Proposed motion | Tool | Value | Cost |
|---|---|---|---|---|---|---|
| 1 | M1 | Rows leave after Done, Cancelled or a bulk action, and come back on Undo (Inbox, any DataTable action that removes rows) | the row fades out (100 ms, `--ease-move`) and the rows below close up (240 ms spring); on Undo a gap opens, the row fades in, then a 1.2 s accent tint | Motion `AnimatePresence` + `layout` on rows; needs `domMax` | high | medium |
| 2 | M2 | The ask dialog steps to the next ask after Send or Decline | the overlay stays; the old ask slides 12 px left and fades (100 ms) while the next arrives from 12 px right (240 ms, from 60 ms) and the box height follows (240 ms, `--ease-move`) | keep the `Dialog` mounted and key its body; `AnimatePresence mode="popLayout"` + `layout` on the box | high | medium |
| 3 | M3 | An ask answered from the Brief or the Tasks asks band; a pin marked done | as M1, plus the asks count rolls down (M9) | as M1, on plain lists | high | low |
| 4 | M4 | A task's state changes under a live update (Tasks rows, ticket panel head) | the chip crossfades with a 4 px rise (150 ms); the row holds its new tone's soft fill for 1.4 s. Live updates only, never on first render, and skipped when more than about 20 rows change at once | CSS keyframes on a `data-changed` row, with the previous state kept per row | high | medium |
| 5 | M5 | The bulk selection bar appears and leaves (Inbox, Tasks) | rises 6 px and fades in (150 ms); leaves in 100 ms | Base UI starting and ending styles, or `AnimatePresence` | medium | low |
| 6 | M6 | The rail folds and unfolds | width 240 ms `--ease-move` instead of `duration-200 ease-linear`; labels fade out first (100 ms) and back in after (150 ms) | classes in `sidebar.tsx` | medium | low |
| 7 | M7 | The Brief hides | the column and the chat move on one clock (width, 240 ms, `--ease-move`); the column's content fades 100 ms out and 150 ms in; the chat head's "Brief · N asks" button fades in (150 ms) | `AnimatePresence` around the `m.aside` from motion-install | medium | low |
| 8 | M8 | Jump to latest and Start of reply float over the chat | fade, scale 0.96 → 1 and a 4 px rise (150 ms); leave in 100 ms | CSS or `AnimatePresence` | medium | low |
| 9 | M9 | Discrete counts change: rail counts, the asks count in the Brief and chat head, "N selected", the Tasks total | digits roll up when a count grows and down when it shrinks (150 ms) | NumberFlow (`@number-flow/react`) | medium | medium |
| 10 | M10 | The ticket side panel opens and closes (Tasks, Inbox todo panel) | the panel and the table move on one clock (width, 240 ms, `--ease-move`; 150 ms on close); the panel's content shifts 12 px and fades. If the table's reflow shows on a long list, overlay the panel instead | `SidePanel`: Motion, or starting styles on the panel only | medium | medium |
| 11 | M11 | Messages queued behind a running turn (`Queued`) | the box grows from 0 with a fade (150 ms); a message leaves as in M1 | motion-install's `CollapsibleContent` + M1 | medium | low |
| 12 | M12 | The chat navigator opens | the column fades in from 8 px left (150 ms); closes in 100 ms | CSS or `AnimatePresence` | low | low |
| 13 | M13 | Overlay timings on tokens: the dialog runs 100 ms, the sheet 200 ms ease-in-out, the phone sheet 150 ms, menus 100 ms | dialogs and menus in 150 ms, out 100 ms; sheets in 240 ms `--ease-move`, out 150 ms | classes in `components/ui` | low | low |
| 14 | M14 | An ask card in the chat goes from Sending… to Answered | the card body crossfades (150 ms), no height move | CSS | low | low |
| 15 | M15 | A Tasks group folds (Open tasks, Closed tasks) | rows fade in on expand (150 ms), no stagger, capped at 20 rows | CSS | low | low |
| 16 | M16 | Skeleton to content on first load | the content fades in over the skeleton (150 ms) | CSS | low | low |
| 17 | M17 | Route changes | 120 ms root crossfade | View Transitions through TanStack Router | low | high |

## Where motion would hurt

- **The streaming reply.** No fade per token or word, and no caret pulse. A turn streams more than 30 updates a second. Any entrance there repaints the live tail on every token and reads as shimmer.
- **Layout animation in the transcript.** No Motion `layout` on turns or rows. `MessageScroller` keeps the view on the end as rows arrive; FLIP transforms fight that follow and break scroll anchoring. The `readability` transcript is 5,400 px tall.
- **Details and tool-group folds.** Details opens every group at once: the same log grew from 5,400 to 10,300 px, and one bash group's body measured 3,825 px. A height transition there is slow and janky. Keep EventLine's click-only fade on open and the instant close. Adopting motion-install's `CollapsibleContent` in the transcript needs an opt-out, or a height cap that keeps only the fade.
- **Whole tables and long pages.** No stagger on a full render of Inbox or Tasks, and no layout animation on sort, filter or page change. Animate only the rows whose state changed.
- **Ticking numbers.** "Working for 12s", ages and context meters change every second or minute; a rolling counter there would never sit still. NumberFlow is for discrete counts only.
- **Route changes.** A crossfade would touch every page, chat scroll restoration and the streaming pane, and routes on an Operate surface should feel instant. Listed last (M17), not recommended.

## Already right

- The cited and navigator jump: native smooth scroll (2,700 px in about 600 ms in the `readability` scenario; instant under reduced motion), then a 700 ms `primary/10` flash on the row it lands on. This is the model for "where did I land".
- The global reduced-motion rule in `index.css`.
- The Brief and dialog entrances. M7 and M13 only add the missing exits and put the timings on tokens.

## Implementation notes for the follow-up tickets

- `main.tsx` (motion-install) loads `LazyMotion features={domAnimation} strict`. `layout` and `layoutId` need `domMax`, so the first ticket that uses `layout` (M1, M2, M3) loads `domMax` asynchronously.
- One list primitive should carry M1, M3 and M11 (an animated list whose removed items fade and whose siblings close up), so DataTable rows, Brief rows and queued messages share it.
- M4 needs the previous state of each row to tell a live change from a first render; a key per row is not enough.
- Every motion runs only on a user action or a live update, never on mount of a whole page.

## Picks

The owner reviewed the live prototype in lavish on 2026-12-06 and asked for rework of M2, M7, M8 and M10 (bumpy or broken); the table above and the language are the reworked versions. Their final picks:

- **Build:** M1, M2, M3, M4, M5, M6, M7, M8, M9, M10, M11, M12.
- **Skip:** M13, M14, M15, M16, M17.
- **Motion language:** approved as above and written into DESIGN.md (Motion).

Follow-up tickets, one per coherent group:

| Ticket | Picks | Why together |
|---|---|---|
| `motion-lists` | M1, M3, M11 (+ the count roll M9 where it lands on those lists) | one animated-list primitive: items that fade out and siblings that close up; loads `domMax` in `motionFeatures.ts`; first user of `layout` |
| `motion-asks` | M2 | the ask dialog stays mounted and steps through the asks; touches `AskDialog.tsx` alone |
| `motion-live-state` | M4, M9 | what changes under a live update: task chips and rows, discrete counts (NumberFlow) |
| `motion-panels` | M5, M7, M10, M12 | things that open, close and push: the bulk bar, the Brief, the ticket panel, the navigator; shares the one-clock rule |
| `motion-chat-floats` | M8 | two floating buttons in `Transcript.tsx`; kept apart because the transcript is the one place with scroll-follow constraints |
| `motion-rail` | M6 | a class change in `sidebar.tsx` |

M9's counts live in several places (rail, Brief, selection bar), so the roll ships once, in `motion-live-state`, and `motion-lists` and `motion-panels` call it where they touch a count.
