---
name: overlord
description: A calm, dense terminal-style console for watching and steering a workspace of agent sessions.
colors:
  background: "rgb(233 235 239)"
  foreground: "rgb(22 26 33)"
  card: "rgb(249 250 251)"
  sidebar: "rgb(240 242 245)"
  primary: "rgb(10 110 125)"
  primary-foreground: "rgb(255 255 255)"
  muted: "rgb(226 229 234)"
  muted-foreground: "rgb(70 78 90)"
  subtle-foreground: "rgb(94 103 115)"
  surface-3: "rgb(216 220 227)"
  accent: "rgb(214 232 236)"
  accent-foreground: "rgb(8 88 102)"
  accent-border: "rgb(160 200 208)"
  border: "rgb(200 205 213)"
  border-faint: "rgb(222 226 231)"
  border-strong: "rgb(165 172 183)"
  field: "rgb(120 130 144)"
  ring: "rgb(10 110 125)"
  reading: "rgb(251 251 252)"
  reading-code: "rgb(236 238 242)"
  reading-link: "rgb(8 88 102)"
  destructive: "rgb(168 40 52)"
  danger-soft: "rgb(250 228 230)"
  danger-border: "rgb(232 176 182)"
  danger-core: "rgb(205 70 82)"
  ok: "rgb(30 110 50)"
  ok-soft: "rgb(222 241 226)"
  ok-border: "rgb(160 208 170)"
  ok-core: "rgb(52 160 80)"
  warn: "rgb(133 85 0)"
  warn-soft: "rgb(250 238 210)"
  warn-border: "rgb(228 202 140)"
  warn-core: "rgb(206 140 20)"
  info: "rgb(30 90 170)"
  info-soft: "rgb(222 235 252)"
  info-border: "rgb(170 198 238)"
  purple: "rgb(110 64 170)"
  purple-soft: "rgb(238 230 250)"
  purple-border: "rgb(210 192 238)"
  background-dark: "rgb(14 16 20)"
  foreground-dark: "rgb(212 217 225)"
  card-dark: "rgb(26 29 36)"
  sidebar-dark: "rgb(18 20 25)"
  primary-dark: "rgb(94 202 216)"
  primary-foreground-dark: "rgb(8 20 24)"
  muted-dark: "rgb(34 38 46)"
  muted-foreground-dark: "rgb(152 160 173)"
  subtle-foreground-dark: "rgb(125 134 148)"
  border-dark: "rgb(44 49 58)"
  field-dark: "rgb(110 120 135)"
  destructive-dark: "rgb(244 135 140)"
typography:
  headline:
    fontFamily: "Geist Mono Variable, ui-monospace, SF Mono, Menlo, monospace"
    fontSize: "1.25rem"
    fontWeight: 600
    lineHeight: 1.4
  headline-entity:
    fontFamily: "Geist Mono Variable, ui-monospace, SF Mono, Menlo, monospace"
    fontSize: "1.125rem"
    fontWeight: 600
    lineHeight: 1.556
  title:
    fontFamily: "Geist Mono Variable, ui-monospace, SF Mono, Menlo, monospace"
    fontSize: "0.875rem"
    fontWeight: 600
    lineHeight: 1.375
    letterSpacing: "-0.005em"
  body:
    fontFamily: "Geist Mono Variable, ui-monospace, SF Mono, Menlo, monospace"
    fontSize: "0.875rem"
    fontWeight: 400
    lineHeight: 1.43
  section-label:
    fontFamily: "Geist Mono Variable, ui-monospace, SF Mono, Menlo, monospace"
    fontSize: "0.75rem"
    fontWeight: 600
    lineHeight: 1.33
    letterSpacing: "0.025em"
  meta:
    fontFamily: "Geist Mono Variable, ui-monospace, SF Mono, Menlo, monospace"
    fontSize: "0.6875rem"
    fontWeight: 500
    lineHeight: 1.4
    letterSpacing: "0.01em"
  mono:
    fontFamily: "Geist Mono Variable, ui-monospace, SF Mono, Menlo, monospace"
    fontSize: "0.75rem"
    fontWeight: 400
    lineHeight: 1.33
rounded:
  sm: "2px"
  md: "3px"
  lg: "4px"
  xl: "6px"
  full: "9999px"
spacing:
  "0.5": "2px"
  "1": "4px"
  "1.5": "6px"
  "2": "8px"
  "3": "12px"
  "4": "16px"
  "6": "24px"
components:
  button-primary:
    backgroundColor: "{colors.primary}"
    textColor: "{colors.primary-foreground}"
    rounded: "{rounded.lg}"
    padding: "0 10px"
    height: "32px"
  button-outline:
    backgroundColor: "{colors.card}"
    textColor: "{colors.foreground}"
    rounded: "{rounded.lg}"
    padding: "0 10px"
    height: "32px"
  button-outline-hover:
    backgroundColor: "{colors.muted}"
  button-ghost:
    backgroundColor: "{colors.card}"
    textColor: "{colors.muted-foreground}"
    rounded: "{rounded.lg}"
    height: "32px"
  button-destructive:
    backgroundColor: "{colors.danger-soft}"
    textColor: "{colors.destructive}"
    rounded: "{rounded.lg}"
    padding: "0 10px"
    height: "32px"
  button-destructive-hover:
    backgroundColor: "{colors.danger-border}"
  button-sm:
    rounded: "{rounded.md}"
    padding: "0 8px"
    height: "28px"
  input:
    backgroundColor: "{colors.card}"
    textColor: "{colors.foreground}"
    rounded: "{rounded.lg}"
    padding: "4px 12px"
    height: "32px"
  badge:
    backgroundColor: "{colors.muted}"
    textColor: "{colors.muted-foreground}"
    typography: "{typography.meta}"
    rounded: "{rounded.full}"
    padding: "0 8px"
    height: "20px"
  badge-ok:
    backgroundColor: "{colors.ok-soft}"
    textColor: "{colors.ok}"
  badge-warn:
    backgroundColor: "{colors.warn-soft}"
    textColor: "{colors.warn}"
  badge-danger:
    backgroundColor: "{colors.danger-soft}"
    textColor: "{colors.destructive}"
  card:
    backgroundColor: "{colors.card}"
    textColor: "{colors.foreground}"
    rounded: "{rounded.xl}"
    padding: "16px"
  sidebar-item:
    textColor: "{colors.muted-foreground}"
    rounded: "{rounded.md}"
    padding: "8px"
    height: "32px"
  sidebar-item-active:
    backgroundColor: "{colors.accent}"
    textColor: "{colors.accent-foreground}"
---

# Design System: overlord

overlord's interface is a calm, dense console for watching and steering a workspace of agent sessions, as a terminal given a browser's finish: one monospaced grid, ruled panes, one teal cursor colour. Colours, shadows and radii are spelled in one place, the semantic layer of `web/src/index.css`; the front matter above mirrors its tokens.

## Rules for every screen

1. **Rule one: the main session's chat is never covered.** Nothing ever takes place over the main session chat or prevents the user from reading it or writing to it: no alert, question, approval, banner, toast, sheet or panel, on any screen size. Between the thread and the composer sit only the queue and the steering messages, at every size: nothing else is ever put there. What waits on the owner (questions and approvals) is behind the page head's Questions button (`features/questions`), a tab of the right dock the owner opens on demand. At the desk it is a column beside the chat and covers nothing: the chat only narrows, and keeps its 40% and 320px (below the dock's `DOCK_FITS_PX` the sidebar folds to its icon rail first, so the dock stays a column). On a phone the dock's own full-screen sheet is the one thing that opens over the page, and it closes back to the full chat in one tap (its Close, or the button again); stopped or stalled sessions show in the Dashboard's Tasks card and on the Tasks page. Anything opened (the dock, a dialog) closes back to the full chat in one tap. Nothing pops up over it (`NoPopUpOverChat`), a banner is one line on a phone, and the queue scrolls inside a third of the window. With a phone's keyboard up, the shell is fixed to the visual viewport (`lib/visualViewport`), so the composer and its Send sit right above the keyboard; the tab bar is hidden meanwhile, and a tap on Send keeps the box's focus, so one tap sends. `web/scripts/chat-room.ts` (`just web-chat-room`, part of `just web-gate`) enforces it in Chromium at 390×844, 360×740, 1024×768 and 1440×900, with every pending item, banner and pop-up at once, and on a phone with an iOS-style keyboard up. The check also opens the Questions tab at the desk sizes and measures again with it open, opens an approval's reader to find Approve, and closes the tab with Escape (on a phone, with the sheet's Close). The thread must keep at least 40% of the window's height and 320px of width, nothing else may sit on its centre, nothing but the queue may sit between it and the message box, and the message box must stay inside the window and take the focus.

- **Stay quiet until called.** A screen at rest shows neutrals and primary only; a status tone appears only on a row whose state it names. If everything is tinted, nothing is.
- **Draw a status as its full triplet** (soft fill, border, text), never as a saturated fill behind white text. Destructive buttons too.
- **Name tokens, never colours.** Components write `bg-ok-soft` or `text-destructive`, never an `rgb()` or a Tailwind palette colour. A new colour goes into the semantic layer, in both `:root` and `.dark`, before use.
- **Keep controls at 32px and body text at 14px.** The chat's 16px text is the exception (see Typography). For a secondary fact use 11px meta, not a lighter grey on 14px.
- **Use tabular numerals** for every count, duration and "ago", so refreshing columns don't jitter; mono for ids, commands and model names.
- **Uppercase only section labels and step codes** (`BLD`, `RVW`). Nothing else shouts.
- **Give elevation 2 or 3 only to what floats** (menu, popover, dialog, sheet, toast). In-flow surfaces stay at 1 or none.
- **Keep pages fluid**: never centre a page's content in a fixed-width column (see Layout).
- **Check both themes.** Dark mode has its own values; it is not an inversion.
- **Settings never tint text to inform.** No yellow or red (text, icon, dot) on a settings row, pane or tab: information is neutral text, and text that states the obvious is left out. A tone appears only inside `components/molecules/Callout`, a bordered box with a title, and only for something really important: a change that loses data, cannot be undone or stops a feature the field does not make obvious (the neutral `note` callout), or a fault to fix now (the `fault` callout: a refused write, a service that does not answer). `Row`'s `warning` is that first kind; the daemon never sends one for what a bad value obviously breaks. Two exceptions, the owner's (2026-12-11): an MCP server's status dot after its name (green mounted, red not mounted for a fault, grey switched off, a hollow ring while omp has not answered; its words on hover and to a screen reader), and Remove as a red trash icon button.
- **No gradients, hero metrics or glossy cards; no fantasy, medieval or royal** motifs, icons or ornament.
- **Read words from the workspace's vocabulary**; never hardcode one it owns.


**The spin-off floats over the thread, never the composer.** A selection in the chat offers Cite (the quote goes into the composer, focused: the user writes the comment there) and, on the desktop app only (hidden below the phone breakpoint), Spin-off: a movable, resizable floating window (`SpinoffWindow`, at `z-pane-popover`, clipped to the thread's frame, which ends above the composer) holding a small chat with a disposable fork of the session, its first message quoting the selection. The main chat, its scrolling and its composer stay usable behind it; it opens at the frame's right edge under 40% of its width, so the thread's centre stays uncovered, and never reaches the composer. The fork is a copy of the session's transcript (`omp --fork`) with read-only tools (read, grep, glob) and the overlord guard; what is said in it never reaches the session, and Close, a closed tab or 90 s without the browser destroys it with its transcript. One at a time. `web/scripts/chat-room.ts` opens one at both desk sizes and measures rule one with it.

## Contents

- [The Watch Room: calm at rest, loud on a state that needs the owner](#the-watch-room-calm-at-rest-loud-on-a-state-that-needs-the-owner)
- [Colors](#colors) · [Typography](#typography) · [Layout](#layout) · [Elevation & Depth](#elevation--depth) · [Shapes](#shapes)
- [Layers](#layers) · [Motion](#motion)
- [Components](#components): controls, navigation, page header, list page, Tasks page, right dock, Dashboard, Questions, Blockers, Artifacts, merge queue
- [Code rules](#code-rules): no `unsafe`

## The Watch Room: a terminal's grid, a browser's finish

"The Watch Room" is still the north star: a quiet room where one person keeps an eye on many sessions at work. It is now drawn as a terminal: **the UI is set in Geist Mono on one grid**, panes are ruled with 1px lines, corners are 2 to 6px, nothing floats at rest, and one teal "cursor" colour marks where you are (the block before a page's title, the cursor line down the current row, the `❯` before the owner's own words). What the browser adds stays: real focus rings, tooltips and menus, a dock, smooth live updates, touch targets, both themes.

At rest everything is neutral and still. Colour is held back so that when a task is down, stuck or asking, its row is the loudest line on the screen: a tinted row with a 2px cursor line down its left edge in the state's tone, and a **pulse line** over the table counting down, stuck, asking you and working before a row is read.

Dark is the default scene (an owner at a desk beside their terminals, the lights low): graphite, not black. Light is a paper terminal: cool grey ground, ink text, the same teal.

The console is neither a SaaS dashboard nor a consumer chat app (no bubbles everywhere, no emoji, no gradients), and carries no fantasy theming, whatever the vocabulary preset. The chat's reading column and prose that a person reads at length (`--reading-font`) are mono too by default (JetBrains Mono, ligatures on, Nerd Font symbols behind it); Settings → Reading offers Geist, Atkinson and Literata for those who want a proportional face.

## Colors

The palette is cool and neutral: graphite and paper greys, one teal accent and five ANSI-like status tones (green, amber, red, blue, violet).

### Primary and accent

- **Primary** (`primary`; dark `primary-dark`): the one accent. It fills primary buttons and colours links, focus rings (`ring`), the brand mark and the active sidebar item's text. Deep teal in light, bright cyan in dark.
- **Accent** (`accent`, `accent-foreground`, `accent-border`): the primary's quiet fill, for the active sidebar item and selected states.

### Neutrals

- **Background** (`background`): the page itself, a cool light grey in light, near-black graphite in dark, never pure white or pure black.
- **Card** (`card`): working surfaces (cards, inputs, outline buttons), near white in light, one step above the canvas in dark.
- **Sidebar** (`sidebar`): the chrome: the rail, the right dock and the footer strip.
- **Foreground** (`foreground`): body text, slate ink.
- **Muted foreground** (`muted-foreground`): secondary text, section labels, counts.
- **Subtle foreground** (`subtle-foreground`): placeholders, disabled text, icons in titles.
- **Muted and surface 3** (`muted`, `surface-3`): hover fills, code blocks, secondary buttons; `surface-3` is the secondary button's hover.
- **Borders** (`border`, `border-faint`, `border-strong`): three weights of rule. Faint separates header from body inside a card; default outlines controls and cards; strong is the hover border of outline controls.
- **Field** (`field`): a text field's own edge, 3:1 against the card it sits on (WCAG 1.4.11), where `input` is decoration.
- **Reading** (`reading`, `reading-code`, `reading-link`): the chat's paper, its code inset and its links. The paper is near white with a cool cast (the page background in dark). Links are a deep teal in light and a pale cyan in dark, both at body contrast. Prose outside the chat names `prose-link` and `prose-code`, which are `primary` and `muted` there.

### Status tones

| Tone | Tokens | Means |
|---|---|---|
| Ok | `ok`, `ok-soft`, `ok-border`, `ok-core` | done, healthy, merged |
| Warn | `warn`, `warn-soft`, `warn-border`, `warn-core` | stalled, waiting, needs a look soon |
| Info | `info`, `info-soft`, `info-border`, `info-core` | a neutral informational state, in a teal of its own so an info badge never reads as a primary control |
| Purple | `purple`, `purple-soft`, `purple-border` | a distinct category tag, neither good nor bad |
| Danger | `destructive`, `danger-soft`, `danger-border`, `danger-core` | failures, stuck sessions, destructive actions |

Each tone is a triplet: a soft fill, a border one step darker, and a text colour dark enough for AA on the soft fill. `-core` is the saturated swatch for dots, bars and charts, never for text.

### Planes

Three surfaces, each a clear step from the next: the canvas (`background`, the deepest), the chrome (`sidebar`, the rail), and the working cards (`card`: the lightest in light, the raised one in dark) that carry tables, the page header and panels. In a table, the header row sits on the card under a full `border`, a group row is solid `muted` between full rules so a section reads at a glance, and row hairlines are `border-faint`.

## Typography

Geist Mono Variable sets the whole interface (`font-sans` and `font-mono` both resolve to it), with ligatures off and tabular figures on, so columns, ids and counts sit on one grid. The chat's reading column and long prose (`--reading-font`, Settings → Reading) default to JetBrains Mono Variable with contextual ligatures (only that face; the rest of the UI keeps them off) and a Symbols Nerd Font Mono subset for powerline and devicon glyphs; Geist stays a choice there. Body is 13px, not 14: a mono runs a third wider than the same sans. **A reader's prose is `font-sans`**: the Questions and Blockers readers set their title (18px) and sentences in Geist, at no more than 68ch, keeping mono for code, paths, ids and logs.

**Every type size renders at 1.15× its design size.** The px figures in this document are design sizes; the app multiplies every font size by 1.15 (`TYPE_SCALE` in `packages/core/src/tokens/typography.ts`). The interface reads it as `--type-scale`: the `text-*` scale and the few literal sizes in components (written `text-(length:--text-sm)` or `calc(<size>*var(--type-scale))`, never a bare px). The chat's sizes, floors and Reading steps read it as `--chat-type-scale`. Body 13px draws at 14.95px, meta 11px at 12.65px. Spacing, icons and control heights stay on the root rem and do not scale.

**Interface text scales with its own Reading setting.** Settings → Reading → Interface text size (XS S M L XL, default M) multiplies `--type-scale` by 0.875, 0.9375, 1, 1.125 or 1.25 (`--ui-text-scale`, `UI_TEXT_SCALES`): body text draws at 13.1, 14, 14.95, 16.8 or 18.7px. `--chat-type-scale` does not read it, so the chat's text follows Chat text size alone. Fixed-geometry drawings keep their design size: table column widths, the usage chart's labels and the terminal.

### Type scale

| Style | Weight, size, line height, tracking | Used for |
|---|---|---|
| Headline | 600, 20px, 1.4 | the title of a destination page (Merge queue, Settings, the no-workspace empty state) |
| Headline entity | 600, 18px | a page whose title is the thing itself: a workspace's name on its panel, a session's name on its chat |
| Title | 600, 14px, -0.005em | card and dialog titles |
| Body | 400, 13px, 1.5 | everything else, rows included |
| Chat | 400, `--chat-text`, 1.6 | what sessions and the owner say in a chat, the composer (the same token, at every Reading size and on every screen), an inline question |
| Section label | 600, 11px, 0.08em, uppercase | panel section headings, table column heads and group rows, muted, followed by a tabular count |
| Meta | 500, 11px, 0.01em | badges, timestamps, the product's name under the workspace's in the rail's head, card descriptions |
| Mono | 400, 12px | ids, commands, tool calls, model names; badges switch to mono with -0.01em tracking |

**Chat text scales with the Reading setting.** Chat sizes are set in `em` of `--chat-text`, which Settings → Reading moves to 13.4, 14.4, 15.3, 17.3 or 19.2px (rendered, type scale included), in JetBrains Mono (the default), Geist, Atkinson Hyperlegible Next or Literata. At the default size, code is 13.4px/1.6, tables 14.4px/1.5, headings 19.2px and 16.3px, names 13.4px, event lines (below) 11.5px, the prose of an opened one 13.4px and times 12.65px (the meta floor); all of them scale with the setting.

**The composer is set at the chat's size.** Its text reads `--chat-text` itself, the token the replies read, so at every Reading size, at the desk and on a phone, a typed line is exactly as large as the chat's: in the UI mono, like a shell's prompt, drawn at the reading face's x-height (`font-size-adjust: var(--reading-adjust)`). It has no 16px floor on a touch screen: on iOS the viewport's `maximum-scale=1` stops Safari's zoom on focus instead (a pinch still zooms). `bun scripts/composer-type.ts` (in `just web-chat-room`) measures it.

## Layout

**Pages are fluid**: content fills the space between fixed margins. `web/src/layout.test.ts` fails on `max-w-*` with `mx-auto` on a page. Width caps are allowed only on controls (dialogs, menus, inputs, chat bubbles, the login card) and on the chat's reading column.

**The frame** is a collapsible left sidebar (16rem wide, 3rem as an icon rail; the fold control in its head and ⌘/Ctrl+B toggle it) beside an inset whose scrolling body has 16px padding. There is no top bar: every page heads itself (see Page header). Below 768px the sidebar becomes an 18rem sheet that closes on navigation.

**Spacing runs on a 4px grid**, mostly 4, 8 and 16px: gaps of 2–6px inside rows, 16px between blocks. A list page is a header with its toolbar inside, then one table (see List page).

### Chat reading column

The chat is the one reading surface. Its turns, queue and composer fill the page beside the navigator and the right pane (Settings → Reading → Width: Fluid, the default); Narrow, Normal or Wide centre them at a measure (`--measure`: 32, 36 or 44em of the chat size, 64–67 characters a line at 36), on the near-white `reading` paper (the page background in dark).

- **Turns have no header**, since the page's header already names the session. A turn's rows start at the column's left edge, and its start time ends its first line: the muted "Worked for…" event line, or, when a reply opens the turn, on hover (always on touch).
- **Event lines** (`EventLine`) draw everything that happens behind the conversation: a turn's work summary ("Worked for 54s · Thought · 5 tool calls · 1 failed"), its thinking and tool calls, IRC messages in and out (overlord's notices included), notices (compaction, a stop, a provider error) and the messages queued for the session. One grammar, 12px, muted, no fill and no border: a 14px icon in a 16px column, the lead (who or what, medium weight), the detail (cut with an ellipsis), a status in the danger tone only for a failure, a chevron when the line opens, and the time (11px, in one right-aligned column; lines nested in a group carry none). The whole line is the toggle, with one hover and one focus ring, 44px tall on touch. An opened line shows its words once, under one rail, at 14px. A failed call opens by itself; the Details switch opens every level; what the user opened or closed themselves stays so. Notices and IRC messages stay in the page while closed, so the browser's find opens them.
- **Code blocks** stop at the measure when there is one, and scroll inside themselves, or wrap (Settings → Reading → Code blocks); **tables** may grow right of a measure to 56em, never past the pane, then scroll inside themselves.
- **A side panel** narrows the margins first with a capped width, and the lines only once the pane is narrower than the column; in Fluid the lines follow the pane.
- **The thread follows its end** (`useStickToBottom`): while the view is at the bottom it stays there as content streams, grows or resizes; scrolling up stops it and shows the "Latest" button, which jumps back and follows again; sending a message and opening a thread land on the end.
- **Spacing:** turns sit 32px apart, rows inside a turn 12px, paragraphs and lists 1em (0.5em tight, 2em relaxed). Event lines sit closer: 4px from one another, 12px from prose; the user's messages keep the 32px.

The tokens and their reasons are in `docs/research/chat-readability.md`.

## Elevation & Depth

Surfaces are flat: structure comes from 1px rules and the step between `background`, `sidebar` and `card`. Nothing in the flow casts a shadow (`elevation-1` is none).

- **Elevation 2**: popovers, menus, comboboxes: a soft drop plus a hairline ring.
- **Elevation 3**: dialogs and sheets.

**Tooltips** are one component, `Tip` (`web/src/components/atoms/Tooltip.tsx`): a popover-coloured bubble (`--popover`, `--popover-foreground`, a `--border` hairline, `--radius-md`, elevation 2), 12px UI text wrapping inside 20rem, with an arrow, portaled at `z-overlay` over the docks and the right zone. It follows both schemes and every colour theme because it reads only tokens. `Button`, `Badge`, `StatusDot` and `Age` take `title` as their tooltip; any other element is wrapped in `<Tip text=…>`; `TooltipAt` draws one at a point of its frame (a chip in the composer). `tooltipGuard.test.ts` refuses a native `title` on a DOM element (an iframe's `title` is its name, not a tooltip), a hand-made `role="tooltip"` box and a direct Base UI tooltip import.

## Layers

One scale, named in `web/src/index.css`; no raw `z-10` to `z-50` in a component.

| Utility | Step | For |
|---|---|---|
| `z-overlay` | 50 | portaled overlays: dialog, sheet, popover, menu, select, tooltip |
| `z-chrome` | 30 | the shell's own floats: the selection bar, the sidebar's edge strip, an overlaid banner |
| `z-pane-popover` | 20 | a popover anchored in a pane and clipped to it (cite, comment, a completion list, a chip hint) |
| `z-float` | 10 | in-pane floats and sticky heads: header bars, a table's sticky header, the cats' strip |

A component's own inner layers stay local (`z-[1]`, `z-[2]`) inside its own stacking context. Toasts keep their own.

## Motion

overlord is an Operate surface: motion explains where something came from or went and confirms an action, and is never decoration. It runs on user actions and live updates, never on a whole page mounting. The audit and the moments it covers are in `docs/design/2026-12-06-motion-audit.md`.

| Token | Value | For |
|---|---|---|
| `--motion-fast` | 100ms | exits, a control leaving, press feedback |
| `--motion-duration` | 150ms | routine change: a fold, a chip swap, a panel or bar coming in, a count rolling |
| `--motion-slow` | 240ms | layout travel: rows closing up, a rail or column resizing, a side panel |
| `--ease-out` | `cubic-bezier(0.16, 1, 0.3, 1)` | fades and shifts under 24px that arrive |
| `--ease-move` | `cubic-bezier(0.4, 0, 0.2, 1)` | anything that travels or resizes, and every exit |
| spring | `{ type: "spring", visualDuration: 0.24, bounce: 0 }` | Motion `layout` only |
| recede distance | 16px | the dock reader's departing list or detail |
| nudge distance | 8px | a swap between siblings: a dock tab's body, the departing item in a reader |

- **Exits run faster than entrances.** No bounce, no elastic, no linear.
- **A width or height that moves uses `--ease-move`.** `--ease-out` jumps a 250px panel 130px in its first frame.
- **A column and its neighbour move on one clock**, never one after the other.
- **Two surfaces in one place fade through, never cross-fade**: the one going fades out on `--motion-fast`, the one coming fades in after it on `--motion-duration`, so two texts never show over each other. The one going is out of the flow, inert and hidden from assistive tech; focus lands on the one coming at once. Reader controls fade in at their final position so they cannot move out from under a click.
- **Reduced motion keeps the change and drops the movement**: fades and colour stay, slides and layout go (the rule in `index.css`; Motion's `reducedMotion="user"` does the same).
- **Stay still where it would hurt**: the streaming reply (no per-token motion), layout animation inside the transcript, a fold that opens a group taller than a screen, whole tables on a refetch, and anything that ticks (ages, "Working for 12s"). Rolling digits are for discrete counts only.

## Shapes

Corners are nearly square: 4px (`lg`) on buttons and inputs; 3px (`md`) on small buttons and sidebar items; 6px (`xl`) on cards and tables; 2px on badges, which are square tags, never pills (a pill is opt-in, `shape="pill"`). Borders are 1px everywhere, and focus never thickens them (see Buttons and Inputs / Fields).

## Components

Every control is 1px-bordered, 32px tall by default, and moves only 1px when pressed.

### Buttons

**One component draws every button of the app: `Button` (`web/src/components/atoms/Button.tsx`).** No feature writes a native `<button>` or imports Base UI's button; `components/atoms/buttonGuard.test.ts` fails on both. The named ones (`CopyButton`, `HeaderIconButton`, `HeaderToolButton`, `ActionButton`, `QuestionsButton`…) are domain wrappers around it that fix a variant, a size and a behaviour, never a second look. A look no variant has is a new variant on `Button` with its story, never a local class list. A link that must stay an `<a>` takes the look from `buttonVariants({ variant, size })`; a `Button` drawn as another element takes `render` with `nativeButton={false}`.

| Variant | Look | Hover |
|---|---|---|
| `default` | filled teal, white text: the one main action of a view | 90% opacity |
| `outline` | white card fill, default border | strong border, muted fill |
| `secondary` | muted fill, default border | `surface-3` fill |
| `ghost` | like outline, with muted text; bordered here, not transparent | muted fill, text darkens |
| `destructive` | danger triplet: soft fill, danger border, danger text | fills with the border colour |
| `quiet` | no box, muted text: a tab's ×, a filter pill, "Jump to start"; `aria-pressed` fills it with the accent | muted fill |
| `subtle` | no box, muted text inside a line of muted text (Show all, Reset, More) | text darkens, underline |
| `link` | accent text, no box, for an action that reads as a link | underline |
| `row` | a whole list row (a nav item, a revision, a message): left-aligned, full width, the row lays out its own content | muted fill |
| `bare` | no look: a focusable trigger whose look another component draws (a chip, a meter, a strip cell, a drag handle) | none |

- **Sizes, by where the button sits:** `inline` 24px (an action in a table row, a chip, a line of facts); `dense` 28px, 12px text, 14px icon (a dock row, a card, a panel, the composer's bar); `control` 32px, the default (forms, dialogs, toolbars and every header bar: `--header-control-h`); `hero` 36px (a gate's one call to action); `flush` has no box and takes the text's own size, weight and line (a button inside a sentence or a caption). `iconOnly` makes any of them the square of its height; it takes its accessible name from `aria-label` or `title`. Every size is 44px on a touch screen. `row` and `bare` take no size.
- **Focus, press, disabled:** focus draws a 2px ring-coloured outline offset by 2px; pressing translates the button down 1px; disabled is 50% opacity.
- **Header controls share one height.** Every control in a header bar (page header, side-panel header, dialog and sheet close, file and image toolbars: search, buttons of every variant, toggles, segmented controls, chips, counts) is one outer height, border included: `--header-control-h`, 32px, or 44px on a touch screen. Use `size="control"` (Button, its icon-only square is `iconOnly`), `size="header"` (Input, Toggle, TabsList) or `h-header-control`. `features/shell/HeaderControls.stories.tsx` asserts it.

### Terminal grammar

- **Cursor:** the page's title is preceded by a 6×14px primary block (static, never blinking); the current sidebar item and the current table row carry a 2px primary line on their left edge; the text caret is a primary block.
- **Prompt:** the owner's messages in the chat are a bordered line led by `❯` in primary; the sessions' replies stay unboxed prose.
- **Statusline:** the footer strip is a row of cells ruled apart, its first cell (overlordd) on the accent fill like a terminal's mode indicator.
- **Attention rows:** a table row for something stopped (danger), stuck (warn) or asking the owner (info) draws a 40% tint of the tone's soft fill and a 2px left line in its core colour (`rowAttention`). The Tasks page derives it in `@overlord/core/sessions/attention` and counts the classes in the pulse line over the table (`features/sessions/Pulse.tsx`).
- **Tinted rows:** on an attention, selected or current row, faint text (`subtle-foreground`) rises to `muted-foreground`, so every row stays at 4.5:1 or better. A stuck ticket's activity dot takes the warn rim, so its tint, line and dot say one thing.
- **Live dot:** the working activity dot pulses (still under reduced motion); it is the one pulsing element and always means a session in a turn.
- **Keycaps:** 11px, `muted-foreground` glyphs; never smaller than the meta size.
- **Tasks ID column:** off by default (`defaultHidden` on `useDataTable`); the ticket panel carries the id, and the columns menu turns the column on, after which the reader's choice is remembered.
- **Table view menu:** Group by and the columns share one "View" menu (a sliders icon) on the right of the toolbar, so a phone header carries one labelled control for both.
- **Tab bar signals:** one per tab: the main session's state dot and its asks count; a count on Tasks and Messages, in the danger tone while a session needs attention (the item's name says so). No second dot.
- **Composer:** idle, the line under the box says what Enter does and the route control is absent; the route control appears only while a turn runs. Touch targets are 44px under a coarse pointer, `inline` included. On touch, where Enter is a new line and the button sends, no key caps show, the idle line is not drawn, and while a turn runs the line says what sending does; the route is one chooser naming the destination in a word ("Steer ▾", a sheet of the three), and a press on Send keeps the focus in the box. On a phone the page head carries the state alone: Navigator, Terminal and Details are rows of the composer's "…" sheet, and the line over the box shows only while a turn runs, as its activity and clock.
- **Task ages** read "updated 40s ago" (when the summary was written; the Age column is the ticket's own age), right-aligned on the title line, and at the head of the summary line on a phone.
- **Messages filters:** a filter that is not set is a ghost button; one that is set is outline with the accent fill. The Needs reply chip (reply icon, first on the bar) is one of them: on, it narrows the page to the inbound messages waiting on a reply.
- **Brand mark:** `›_` on a primary square.
- **Markdown headings in settings:** a pane's title leads with a primary `##`, a part's heading with `#` (both drawn by CSS, never read), set in 11px uppercase for parts. Descriptions stay in the sans (`font-sans`), since they are sentences; labels, keys and controls are mono. A setting's key path is led by a primary `$`.
- **State tags:** a row's state is a bracketed word, `[in progress]`, in the state's tone (`BRACKET_TAG` in `components/atoms/Badge.tsx`: Messages todos, Processes place and load, Schedules on/off, Roles and merge-queue states). An Inbox row that waits on the owner (`ask`) or failed (`error`) is an attention row, as on Tasks.
- **Composer:** the box is a 6px bordered pane whose focus is a 1px primary border; the prompt `❯` leads it, the text is mono (the replies above stay in the reading face), keys are drawn as keycaps with a thicker bottom edge, the queue is a bordered pane with an uppercase head.
- **Phone:** the tab bar is a ruled row of cells on the `sidebar` surface; the current tab carries a 2px primary line on its top edge instead of a pill, and its badges are square. Every switch, meter and badge is square (1–2px radius) on a phone as on a desk.

### Chips (Badges)

Chips are 20px square tags (2px radius) with 11px medium text and a 1px border in the tone's border colour. Variants: neutral (secondary, outline, ghost), primary, accent and the five status triplets. The `square` shape and the `mono` font serve phase and step tags, such as the merge queue's gate badges.

### Cards / Containers

Cards sit on `card` at elevation 1, with a 1px default border and 16px internal padding (12px for the small size). A header separated from the body uses the faint border.

### Inputs / Fields

- **Style:** 32px tall, card fill, 1px `field` border, 12px horizontal padding, placeholder in subtle foreground. Hover strengthens the border.
- **Focus:** the border turns ring-coloured and a 3px ring of the ring colour at 50% surrounds it; chips focus the same way.
- **Error and disabled:** `aria-invalid` turns border and ring destructive; disabled fills muted with subtle text.
- **Touch:** on touch devices fields render at 16px, so iOS doesn't zoom; the composer alone keeps the chat's size (see Typography).

### Navigation

**The sidebar** sits on the `sidebar` surface. Its items are 32px (44px on a coarse pointer), 14px medium, 6px radius, in muted text, and every item is 4px from the next, across group boundaries; the first item is the same 4px under the head and the last the same 4px over the rail's foot; a group's label is a 24px separator in the flow, absent when folded. Hover fills muted, and the current page fills accent with accent-foreground text and a bolder icon stroke.

- **Child rows:** a page under an item (a session's chat under Sessions) shows as an indented child row holding the fill, its item keeping the accent text.
- **Counts:** an item may carry a muted tabular count on its right (Messages' new todos, the merge queue's rows).
- **Head:** on the header line (48px with its rule, 56px in the phone's sheet, the 16px inset): the brand mark (a 24px primary square, 8px radius, white initial), the workspace's name (14px semibold; its key when it has none) with the product's name, `overlord`, under it in meta size, and at the head's outer edge a ghost fold control (⌘B). It is identity, not a link.
- **Home:** the rail's first item, one gap under the head and above the workspace's pages: the chat with the main session, named by the vocabulary's word for it. A quiet item like the others, with the accent fill while current (on `/` and on the main session's own chat). The main session's state is a dot on its chat icon (idle in subtle, working in ok, down in danger) and a word in its name and tooltip; the asks waiting on the user show as a warn count at its end.
- **Icon rail:** folded, the head keeps only the brand mark, which unfolds the rail; each item is its icon's square, with no number on it: an item's counts are in its tooltip (and its accessible name). The home's state dot stays on the icon's lower right: it is a state, not a count.

**The main-session-offline banner** runs the danger triplet across the whole window, above the rail and the page, only while no process holds the main session. It names the main session and since when, and links to its chat. The not-answering banner runs the same way in the warn triplet. A banner sits in the flow, so the header line moves down as one piece.

**The tab bar (phone only)** appears below 768px: a card-surface bar under a 1px rule at the foot, above the home indicator's safe area. Its tabs are the main session's chat (under the vocabulary's word for it, with its state dot), the tickets and the inbox (under the workspace's words), and More, which opens the rail's sheet with the other pages: an icon over an 11px word, the current one on an accent pill, the rail's counts as small badges (the asks waiting on the user in the warn triplet on the home, the tickets running in neutral, the sessions needing attention as a danger dot). A state is never a tab, except that More carries a warn dot while overlordd is not answering; the sheet it opens says it in words (overlordd's row at its foot), and so does the not-answering banner. Each page's heading opens the rail's sheet too.

### Footer strip

One 28px strip (its 1px top rule included) across the whole window, under the rail and the page, on the sidebar surface, always drawn from 768px up so the floor never moves. Its cells are 12px muted text, each one line ending in an ellipsis, the first one's words on the heads' 16px inset. At the left, overlordd's cell: the health dot, `overlord` and the version, and the upgrade's state in its tone; it opens the actions menu (upgrade, settings, theme, one-key shortcuts, sign out). At the right: Usage (Mimic's usage line, opening the per-account details), the open session's context (the share in its tone and Summarise), and the process count linking to Processes. A cell with nothing to say draws nothing.

A phone has no strip. overlordd's row, Usage and the process count sit at the foot of the rail's sheet, and the chat's context shows in the composer's row. Usage keeps the state, the share left (with a shorter gauge) and any warning part (a lockout, stale figures); the details hold the rest.

### Page header

Every page heads itself the same way, on one line, on the card surface under a 1px rule: the title (14px semibold, ellipsed when long), then, on a list page, its toolbar filling the rest of the line. Nothing else rides in the bar but, at its outer edge, the Questions button, the Blockers button and, while the right dock is not on screen, the dock's button, and on a phone the notifications' bell: no facts, no actions, no meters. A phone reaches the rail from the tab bar's More, so no menu button takes the title's room. It is 48px tall on desktop and 56px on a phone, its rule included (`HEADER_BAR`), with a 16px inset (`HEADER_INSET`) so the title meets the content's edge. It is the one header line: the rail's head, the right dock's tab strip and a side panel's head sit on the same line, on the same rule (`border`), so every rule along the top of the window falls on one pixel row.

The content starts right under the rule. A warning the page owes and no row carries (base CI red, on Tasks) is one line at the top of the body.

### List page

Tasks, Messages, Processes, Roles & jobs, Schedules and the merge queue share one shape: a toolbar in the page header, one table, and optional sections below it.

**Toolbar.** In the page header's line: search (`/`), one accent chip per active column filter, "+ Filter" (every filterable column, chosen values checked, Clear filters), the row count, then the View menu (Group by, columns) on the right. What a page hides by default (the Messages's closed band) is a filter of its default view, never a Show toggle; the Tasks page's closed tasks are the one exception (see Tasks page).

**Narrow toolbar.** Under 768px of toolbar it stays one row of borderless icons: search and Filter beside the title, the rest on the right.
- Search is a magnifier until tapped. Then the field takes the whole line (the title steps aside) with a close ×, and stays open while it holds a query; the chips and the count step out.
- Filter tints and carries a dot while filters hold.
- A page's own tools fold to icons too (Messages: Mark seen ✓✓). The one a phone must still reach — the Messages page's New todo, whose
  page has three icons, the bell and the dock's button on the line already — takes the View menu's first row instead,
  keeping the primary tone on its plus, and the header line is the title's alone.

**Menus on a phone.** Under 768px of viewport, every menu and select in the app, the toolbar's included, opens as a sheet from the bottom edge instead of hanging off its trigger: full width, 44px rows with body-size words that wrap rather than truncate, the page dimmed behind; a tap outside or Escape closes it. Since the sheet covers the button that opened it, every menu leads with its name ("Postpone", "Mark as", "Group by"), and a submenu, a sheet in turn over its parent, repeats its row's words as that heading. Keyboard shortcuts are left off on touch. Comboboxes, driven by typing, stay under their field with the same 44px rows.

**Table.** One full-width card (see Cards / Containers) with a muted header row of 12px medium labels.
- Each label sorts on click, and a funnel opens its filter. On touch the funnel gives way to the toolbar's + Filter, and sort labels grow to 44px.
- Rows are 14px with faint hairlines. A group row spans the table on a muted fill with a chevron, its label in semibold and a count, and folds on click.
- Columns below a width drop out, and the title cell carries what they said on a second muted line. A column empty in every row drops out too, listed disabled as "empty" in the columns menu.
- A row has one control in the tab order; a cell naming where the row leads (a ticket's session) is that link again for the pointer, in primary. Nothing interactive sits inside the link: a primary cell that carries controls of its own draws them on lines beside the link (`primaryAbove`, `primaryBelow`), never inside it.
- Below 640px the table reads as a list: the columns marked aside (the Tasks page's PR and age) leave their columns for a line under the title.

**Status badge.** A session's or a task's live status, on the pages that show it with no tag beside it (Messages, Home's Needs you, Roles, a chat's header), is a badge with its icon, readable without reading the word: stopped (danger), stalled and blocked (warn), working (ok, with a pulsing dot), merging and shipping (purple), between turns (neutral), paused, queued and done (outline).

**Source marks.** Each todo source is a 24px round mark on the card fill with a hairline border, drawn everywhere by `components/SourceMark.tsx`. It shows the icon the user uploaded for the source filling the circle, else the service's own logo inset, else a neutral symbol (a pencil for typed by the user, an inbox for a source the build does not know). Two sources of one service share its logo and carry a corner letter (Gmail work `W`, Gmail personal `P`) in foreground-on-background, which reads in monochrome. Several marks overlap. Settings → Integrations → Scouts draws the same mark at 32px as the button that changes it.

**Selection bar.** Checking rows raises a floating bar (elevation 3) at the foot with the count, the bulk actions and Clear.

### Sections under a list table

A section is a block below a list page's table (usage): a small uppercase label, a tabular count and right-aligned actions over a 1px rule, then its rows directly underneath, with no card. The workspace's machinery folds.

### Tasks page

The Tasks page (`/tasks`) is a list page with one flat table of the tasks. "Task" is the vocabulary's word for a ticket, "task" by default. Chats stay at `/sessions/<name>`. No row is a session and no cell names one: which session runs a task, the main session's own work, idle sessions, scale-in and blocked commands, and how sessions are reused stay in the logs, never on this page.

- **Order:** the open tasks first, what needs the eye first (stopped, working, waiting, then the ones nobody works yet), each status in queue order; then the closed tasks, newest first, in a "Closed tasks" group folded by default.
- **Rows (Direction B, `TaskCell`):** the task is one wide cell of four lines, top-aligned, one rhythm: the state line (24px: the ask chip, the status chip, why it does not progress clipped to what fits, the whole on hover, then at its end the watcher's mark and the progress meter, its percentage fixed-width so meters align), the title line (20px: the activity dot, the title, a stalled or project badge, the node badge), the summary (two 16px lines at most, kept as a blank line when empty so titles align), then the checks line (20px, only when there is one: each running or failed CI, then what the merge slot waits behind, clipped). Only the title and the summary are the row's link; the state and checks lines sit beside it, so their chips and links are their own controls. Beside the cell: PR and age (aside), and the row's menu. No Status or Progress column: status is a filter and a sort, progress a sort, both drawn in the cell.
- **Pull request and merge slot:** a pull request's number is a primary link (`#1077`); its merge slot's is an outline mono tag reading `slot #88` (`MergeSlotTag`), inline in the PR cell beside the pull request (copied on click) and in the ticket panel (with the slot's state after it). The cell is one wrapping cluster: the link whose checks failed leads, the open ones keep a chip, and the merged ones collapse to a single “+N merged”. No token is ever cut: a chip wraps between its tokens (a long repository name after a `-`), and a PR cell under 10rem drops the repository's name (`#928 slot #1131`; the name stays on hover and to a screen reader). Both numbers are tabular; a screen reader hears "pull request #1077" and "merge slot #88".
- **Activity dot:** an 8px circle before the title, on its first line: what the omp session on the task does now, as the session host reports it. Told apart by shape as well as colour: working `ok-core` with a soft halo (pulsing, still under reduced motion), asking `info-core` with a halo (its session holds a form for the user), provider incident `warn-core` with a `warn` rim, stopped `danger-core`, idle `subtle-foreground`, starting a half-filled ring, no session (unassigned or queued) a hollow ring. Named to a screen reader after the title and on hover. A closed task has none; its slot stays so titles align. The Activity filter offers each in words; it has no column.
- **Status:** the watcher's tag as a square chip (`implementing`, `testing`, `waiting`), first on the task cell's state line; why it does not progress follows it on that line (clipped, the whole sentence on hover), so the chip and the reason never stack and the row stays one height. A blocked one with no reason says "no reason recorded". An open task with neither reads "no state yet", muted. The panel links the task it waits behind. A wait on a Keep in mind note (a pin whose question the ticket ends) names it in one line with the note's Markdown stripped (bold, code, list markers and emoji kept, lines joined by " · "), and the panel draws the note itself as a block under it, Markdown, the whole note once its toggle is pressed. The ticket panel's head shows the dot and its word; its Status fact comes before Waiting on. A task row opens it in the right dock's Ticket tab (`?task=<slug>`), with a link to the chat working on it; the task banners head the body.
- **Words:** every label (task, main session) comes from the vocabulary.

### Right dock

One dock on the right of every page of a workspace, on the `sidebar` surface behind a 1px left rule, running from the header line to the footer strip. It holds the windows that open on the right as tabs: **Dashboard** (resident, always first, never closed), **Files** (one file, replaced by the next one opened), **Ticket** (the Tasks page's selected task; in the strip on Tasks only) **Artifacts** (one Lavish artifact), and the two reader tabs, **Questions** and **Blockers** (below). Files and Artifacts are in the strip once something was opened in them; Questions and Blockers are there while their head button has opened them, and close with their × (or the button, or Esc on the list); Ticket is there on the Tasks page, empty ("No task selected") until a row is.

**Head.** The tab strip, on the header line (`HEADER_BAR`, `HEADER_INSET`): 14px medium labels, the current one semibold with a 2px primary line on the head's rule; the strip scrolls sideways when the tabs outgrow it. The tab strip carries no counts of what waits on the owner: that is the Questions button's; Files and Artifacts carry a small × on the shown or hovered tab (Delete or Backspace closes the focused one). At the head's outer edge a ghost Hide panel (⌥⌘B, Ctrl+Alt+B off a Mac); in a sheet, Close.

**Second row.** Each tab draws one 36px row under the strip (`DockRow`; 48px on a phone, so its 44px buttons keep a margin), 12px muted text on a faint rule: its facts on the left (the main session; a file's back and forward arrows, name, folder and facts; a task's status and when its watcher wrote; an artifact's title and state), its actions on the right, icon buttons with their names in tooltips (Copy path, Full screen, Download) and worded ones (Open chat, Cite element, End review).

**Citing from an artifact.** Cite element is a toggle in the Artifacts row, drawn like the row's ghost buttons (border, `card` fill, 12px) and selected in the accent triplet; its label stays down to a 320px row and the state badge goes first. While it is on, the page shows a crosshair, outlines the hovered element, and a muted line over the page's top edge says "Click an element of the page to cite it". A selection in the page (mouse, long press or Shift+Arrows) or a clicked element opens a popover over the frame, clipped to it and at `z-pane-popover`: a Cite button under a selection or a clicked element; pressing it puts the quote in the chat's composer and focuses it, where the comment is typed (there is no comment field over the frame). It stands under the cited part, else above it, else inside the frame's bottom edge for a part taller than the frame; it follows the page's scroll, and a draft is never replaced by a new pick. While the session's chat is not mounted the button, or the field, is the offer instead: "Ann's chat isn't open. Open it to cite this part." with a primary "Open Ann's chat". What was cited, or a form's answer, is said in a line over the page's top edge (a status region always in the panel, on `popover` with `shadow-md`; it wraps on a phone): "Added to Ann's next message.", with Show where the composer is out of sight (a sheet, Full screen), gone by itself after 6 seconds; a form's answer that finds no chat is held, "Waiting for Ann's chat to open to add your answer." with Open and Discard, and goes when the chat mounts.

**Size.** One width for the whole dock, 384px until dragged, 320px at least and never leaving the page under 400px; its left edge resizes it (drag, ←/→, Home/End), remembered per workspace with the open tabs and the active one. The two reader tabs share a reading width of their own, 600px until dragged (`READING_WIDTH_PX`), remembered next to the dock's width and never leaving the page under 400px; leaving them puts the other tabs' width back. Opening a reader tab remembers what the dock showed (tab, width, folded or sheet, the sidebar) and closing it restores that; when the open would leave the frame under 960px only because the sidebar is open, the sidebar folds to its icon rail in the same at-rest reflow and unfolds on close. Full screen (Files, Artifacts) covers the page column, the rail staying; Esc anywhere in the dock leaves it.

**Narrow.** Below 960px of frame (the page and the dock together), and on a phone, the dock is a sheet from the right whose head is the tab strip; the page head's button opens it.

**Folded.** The page head's outer edge holds the dock's button: the icon alone. A new question moves nothing in the dock: it counts on the Questions button.

**Motion.** Unfolding, the dock slides in over the page's edge (240ms, `--ease-move`; 150ms out) and docks, the page narrowing once at rest. For Questions and Blockers, the dock opens at its final position: any automatic sidebar fold is immediate, and their phone sheet fades in place. A tab switch fades the body through: the one left fades out 8px away from the tab picked, then the one picked fades in (from 8px on its side of the strip except for readers); the underline travels to the tab picked (the spring). A tab that opens fades into the strip; one that closes fades out of the flow and the tabs after it close up. Inside a reader tab the departing list or reader recedes 16px on X; on ↑ or ↓ the departing item nudges 8px on Y and the "N of M" digits roll. The incoming list, reader or item fades in at rest; key repeat swaps at once. On back, the row just read takes a 1.2s accent tint, the list at its scroll. A row that resolves fades out and the rows below close up; one that arrives opens its gap and fades in; the last one leaving fades the list out and the empty state in. Dashboard cards that come or go fade, and the others glide to their new cells (`layout="position"`, the spring), only while the Dashboard is the tab shown. Reduced motion keeps the fades, the tint and the rolling count as a fade, and drops every shift and glide.

### Dashboard

The Dashboard is the right dock's resident tab: a column of cards that say how the workspace is doing, scrolling in the tab on the `sidebar` surface. It starts with Overlord's own cards, each drawn only while it has something to say: **Chantiers** (only once Settings → Panel names a chantiers file and a done file: the owner's markdown steps still to do under their `## ` titles, a step in progress with `doing · 40%`; the circle before a step ticks it, its line moves to the done file, the row closes up and the toast offers Undo; the text is cut at three lines and a click opens it; a step carrying `[ticket:<slug>]` is ticked by overlordd once that ticket closes; a field under the steps adds one, Enter, under the chantier picked or the default section `chantiers.default-section`; a step added from the card ends `(créé 17/12)` and a ticked one `· fait 17/12`, and overlordd dates the same way a done line someone else wrote without a date), **Tasks** (open tasks as one segmented bar and a legend of down, stuck, asking you, working and waiting, in the Tasks page's tones; the down and stuck ones named under it, each a link to its panel), **This week** (tasks done per day over seven days as bars, today last and in primary, with the week's done and opened counts), **Weekly** (with the Chantiers card: the steps in progress, then the done file's steps dated in the week, both under their chantier; a week ends on `chantiers.week-start`, Wednesday by default, and starts the day after the one before; ◀ and ▶ in the head go a week back and forward, never past the current week, and a past week shows only what was done; Copy writes the same as Markdown, a `##` per block and a `###` per chantier) and **Merge queue** (pull requests merging, ready and preparing, merged, and reviews waiting). Then come the **plugin cards**: a plugin screen that declares `card: { size: "s" | "m" }` in its manifest (contract 1.5; 96 or 176px of frame) is drawn here as well as in its own tab, in the same sandboxed frame, told `surface: "card"` in `init` so one page can draw both. With no card at all, the tab says in three lines what it is, that the main session can build a card for anything the owner wants to watch, and gives one sentence to ask it; with cards, one quiet last line says the same.

**A card** is the card surface of Cards / Containers at 12px padding, 8px from the next. Its head is one line: the title (14px 600, ellipsed), its `%` handle as a bordered 11px mono chip, a plugin card's Open-as-tab icon, and **Cite**. Numbers are 14px 600 tabular beside their word, never a hero figure; a bar is 8px tall with the `-core` tones, a bar chart at most 64px; colour names a state only where a state exists (a count of zero draws nothing). A plugin card's head is the host's (icon, title, the plugin's badge as its metric): the frame draws only under it and cannot draw outside it.

**`%` cites the dashboard.** Typing `%` where a word starts (not in a word like `50%`, not in code) opens the completion list titled "Dashboard", grouped Questions, Approvals and Cards, each row its `%ref`, title and first fact. Choosing a row, like a card's Cite, puts the item in the composer's cited list (a block above the box, never a chip in the text), sent as `[cite · %<ref> · <question|approval|card>]` with the facts the owner saw. Cite never disables; with the chat off screen it keeps the citation and goes to the main session's chat.

### Questions

The Questions button sits at the page head's outer edge on every page, before the dock's button and after the chat's Terminal icon: a question mark and a count. At rest it is quiet and carries no count; while anything waits on the owner (every session's open asks and the user and node approvals still waiting) it takes the warn triplet and the count. It is a toggle for the dock's **Questions** tab (pressed while that tab shows): it opens the tab at the list, and pressed again, or on Esc in the list or the tab's ×, closes it and puts the dock back as it was (see Right dock, Size). A phone gets the same push in the dock's full-screen sheet.

**Push.** The tab shows either the list or the reader of one item, never both at rest (the one leaving is drawn only while it fades), at the dock's full reading width (600px); only one surface is in the accessibility tree. The tab panel is named "Questions".

**List.** A 36px head row (`DockRow`): the counts ("5 asks · 1 approvals", adding up to the button's) and "↑↓ move · ↵ open". Sticky group heads ASKS and APPROVALS (section labels with their counts), the main session's first, each group oldest first. Above 12 items a filter field matches who, ticket and title (`/` focuses it). A row: who asks and the ticket, its age (tabular; warn and semibold past a day), the question on up to two lines, the kind of answer ("Go · Not now", "Choice · 3 options", "Multi · 4 decisions", "Value", "Draft · Send · Hold", "Done", "Form · 4 questions", "Triage · 3 of 7 answered", `urgent` in the destructive tone) and a chevron; 44px on a coarse pointer. A question's go or choice of up to three options, or a plain form choice of two or three short options, that is neither urgent nor stale is answered in its row, its buttons carrying its own labels; every other ask, and every approval, opens its reader. A row's left edge carries a 4px bar when the question needs a second look: red (`destructive-core`) and the reason under the question when the asker marked it urgent, amber (`warn-core`) once it is past a day; red wins. The asker reads "session · ticket" for a worker's question. Empty, it says "Nothing waits on you." (`role="status"`) with a "Back to the Dashboard" button; the tab stays open until the owner leaves it.

**Reader.** A head row: "‹ Questions", "Esc or ‹ back", "3 of 6" (counted within the filter, "3 of 12 · filtered") and ↑ ↓ buttons. The body is a region named by the item's title, which takes the focus on open and is announced "Question 3 of 6": the title 18px 600 in `font-sans`, prose in `font-sans` at no more than 68ch, mono only for code, paths, ids and logs. An urgent question shows its reason in a danger-triplet box first; the ask's form is drawn at full width (fieldsets split by faint rules, options with their description line, tables whole, wrapping on a phone); a question (the `question` tool: `go`, `choice`, `multi`, `value`, `draft` or `done`) is the native `QuestionCard`, the one the chat draws at its call: plain text with inline Markdown, never HTML or a lens frame; its title, facts, labelled recommendation, the template's controls (Go / Not now, radio rows with the recommended one preselected and marked, one group per decision, one typed input, an editable draft with its target and attachments, a copyable command with Done), an optional note and Dismiss, all inside the card, so the action bar holds only Cite; answered it keeps its controls disabled and says what was sent, dismissed or withdrawn it says so; a triage of yes/no cards keeps neutral cards with only the chosen button tinted and the progress line "3 of 7 answered · 2 Yes · 1 No" (← No, → Yes, ↓ next). An approval shows what is asked and why, with Approve and Deny. A stale question (past a day) opens with a warn box ("Asked 1 day 3 hours ago. Ann may have moved on since; answering still reaches it as a message.") and its action bar has no primary button, on purpose. The **action bar** is pinned at the foot: Send (⌘↵ / Ctrl+↵), Decline (which asks first) and Cite, or Approve and Deny; its key hints hide below 1100px. A question is declined unanswered only from the reader's Decline.

**After an answer.** The reader moves to the next unanswered item, or back to the list (empty) after the last. The answer is held for 5 seconds behind a "Sent" toast with Undo (overlordd has no un-answer), the row closing up (`AnimatedList`, 240ms) meanwhile; a failed send keeps the answer and shows the existing `Alert`. **Answered elsewhere while open:** a `role="status"` banner ("Answered elsewhere … Nothing you entered here was sent."), the form readable but locked, the actions "Next question ↓" and "Copy my draft"; the draft is kept until the owner moves on, and the row closes up only once the reader has.

**Keys.** ↑↓ or J/K move (in the list the cursor, in the reader the item), ↵ opens, Esc or ← goes back (Esc on the list closes the tab), ⌘↵ presses the primary button, `/` filters. None acts while focus is in a field or a booldeck card (where ← and → answer); in a field Esc first leaves the field. Focus returns to the row on back. The notification centre, the home's Needs you strip, the Tasks page and a task's chip and menu only say "Open" and open the tab at that ask's reader; none has an Answer button of its own.

### Blockers

The Blockers button sits right after Questions at the page head's outer edge and is drawn only while something holds a task: an octagon-alert icon and a count in the tone of the worst open entry (red, then amber, then blue), the Questions button's triplet. Its accessible name is "N blockers" (never ending in "waiting on you", which is Questions'). It toggles the dock's **Blockers** tab, with the same push, width, keys, motion and phone sheet as Questions, every entry oldest first.

**List.** The head row says "4 open". A row: the kind chip before the holder ("session · ticket"), the age, the summary, then the ID and "clears when" on one line, cut. Kinds: blue (`info`) for a task waiting on another task, a wait and a park; amber (`warn`) for a refusing rule; red (`destructive`) for a broken agent or broken infrastructure, which also draws the red bar; a probe that does not run reads in the warn tone with the amber bar.

**Reader.** The meta line: the kind chip, the task the card holds, the session, the age and the always-visible, copyable ID chip. The title is the card's summary sentence. "Clears when" shows the whole condition in a box of its own, turning warn when the probe cannot run and then saying what to do. The details are sections under small labels: the reviewer's verdict as prose with inline code and Copy; the provider's output as mono, the last lines, with "All 41" to expand; the probe (its name, what it is for, "checked N×") with its Script disclosure folded; the rule and its pass, with Revoke. A broken-agent card the ladder has taken to the user says "Told the user". The pinned action bar: Clear (which ends the entry as the user), Allow once ▾, the ask-main remedy, Open chat and Cite. Clear offers Undo for 5 seconds; closing the dock does not cancel it. A refused Clear restores the card with the reason and how to retry. An entry cleared elsewhere shows the same `role="status"` banner as an answered question.

### Artifacts

Everything an agent files for the user is the page `/artifacts`, after Messages in the rail: one reading column, newest first, a kind chip (report, document, lavish, diagram, images) before the title, then the ticket, the project and the age on one muted line. A decision or a step the user must take is never an artifact: it is a Question card.

### Chat head

The chat head's toolbar carries the queued count and a lost stream's notice; its edge group carries one button family, 4px apart at every size: the **Terminal**, the Questions button and the dock's. Each is an outline `control` `iconOnly` square (a question mark in a circle for Questions; the Questions button widens to a `control` button only while it shows a count, then takes the warn triplet, kept on hover and while its tab is open). The Navigator, the system prompt and Details are rows of the composer's "…" door at every size. On a phone the head carries the state, the Questions button and the dock's button; Terminal is a row of that door too, the head having no room for a fourth control.

### Merge queue

The merge queue is a list page: every pull request of every lane in one table, grouped by default by where it stands (Needs you, Merging, Testing, In line, Rebasing, each reason it waits, and Merged, folded), the chain's rows in place order.

- **State cell:** the gate badge, or what the row waits on. There is no place column: the order is the sort, and the row's panel says the place.
- **Row panel:** a row is a link (`?pr=repo#pr`) opening its panel docked beside the table, like a side peek: no overlay, the table stays live, another row swaps the panel, and the open row is drawn current. The panel says the row's place, why it stands there, its gate runs and the user's order actions. Back or Escape closes it. On a phone the panel is the page, with a back arrow.
- **Lanes down:** a lane whose gates are down says so in the danger triplet above the table.

# Code rules

## No `unsafe`

Our Rust code has no `unsafe`: the workspace lint `unsafe_code` is `forbid` (root `Cargo.toml`, `[workspace.lints.rust]`), and OS calls go through crates with safe APIs (rustix, sysinfo, security-framework).
