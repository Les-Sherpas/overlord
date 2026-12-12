# Right dock: Brief, Files, Ticket and Artifacts as tabs (spec)

Ticket `right-dock`. The user's brief, from an annotated screenshot of the file panel: "This section does not feel integrated into the new layout system. Let's use a right panel docking windows strategy like VS Code is doing. Resident are the Brief but also any right opening window. They are separated by tabs. It MUST fit into the new layout system perfectly." The structure below was approved through two question rounds; the details the user left open are decided under "Decisions".

## Today

Three separate things open on the right edge, each with its own mount, width, head and fold rule:

| Panel | Mount | Width | Head |
|---|---|---|---|
| Brief | `routes/_authed/index.tsx` composes `Brief`, `BriefButton`, `BriefSheet` around `SessionChat` | 352px, fixed | `HEADER_BAR` title row with Hide Brief |
| File panel | `SessionChat` wraps its chat in `WithFilePanel` (`/` and `/sessions/$name` only) | `overlord-file-panel-width`, default 46% | its own 2-row toolbar: name, Copy path, Full screen, Download, × |
| Ticket panel | `SessionsPage` puts `TicketPanel` in `PanelDock` (Tasks only) | `min(30rem, 42cqw)` | `SidePanel`'s sticky head |

They do not share a width, a fold control, a narrow-case rule or a place. The file panel replaces the Brief column when it opens, so a followed link loses the Brief, and the Brief's own pins open files into a panel that then evicts it.

## The dock

One dock in the app shell, on every page of a workspace, to the right of the page. It replaces the three mounts. It holds tabs; each tab is a window that used to open on its own.

### Tabs

The strip is the dock's head. Tab order is fixed: Brief, Files, Ticket, Artifacts. A tab that is not open is not in the strip.

| Tab | In the strip | Holds | Closable |
|---|---|---|---|
| **Brief** | always, first | The Brief as it is today: the asks band and Keep in mind (pins, notes, documents). Not a line of its content changes | no |
| **Files** | once a file was opened | One file: a document or code opened from the chat, a pin or a link. Opening another file **replaces** it | yes (×, Delete) |
| **Ticket** | on the Tasks page only | The currently selected task, today's `TicketPanel`; "Select a task" with nothing selected | no (Esc or the table deselects) |
| **Artifacts** | once an artifact was opened | One Lavish report or design review (`lavish-native` mounts its viewer here) | yes |

Opening something reveals its tab: a file click makes Files active, selecting a task makes Ticket active, an artifact link makes Artifacts active, unfolding the dock if needed. A new ask never does: it puts a count badge on the Brief tab and moves nothing.

Brief and Files stay mounted while another tab is active (hidden), so a file's scroll, an ask dialog's context and an artifact's iframe survive a tab switch.

### Head and second row

The dock's head is the tab strip, on the layout's header line: `HEADER_BAR` (48px with its 1px rule; 56px on a phone), `HEADER_INSET` (16px), the tab labels at 14px, controls at `--header-control-h`. At the outer edge, one control: **Fold** (ghost, `PanelRightClose`) in the column, **Close** in a sheet. It sits where the page head's dock button will sit, so the control does not move when the dock opens or folds.

Under the strip, **each tab draws its own second row**, about 36px, 16px inset, on a `border-border-faint` rule, 12px muted text. Like VS Code's breadcrumb row: facts on the left, actions on the right. The tab's body renders it, as the first child, with the dock's `DockRow` component, so the row's height, inset and rule are the dock's and its content is the tab's:

```tsx
<DockRow facts={<>…</>} actions={<>…</>} />
```

| Tab | Facts (left) | Actions (right) |
|---|---|---|
| Brief | the main session's name and state word | Open chat (off the home only) |
| Files | file name and folder, then size, lines, modified time (today's facts line); the **back and forward arrows** come first | Copy path, Full screen, Download |
| Ticket | the live pill, when the watcher last wrote | Open chat (the `chatLink`) |
| Artifacts | title, state chip | whatever the viewer adds (Cite element, End review) |

The Files arrows walk the tab's own history (up to 50 files). A link followed inside a Markdown file (`doc-relative-links`) opens a new Files entry, so back returns to the file being read. An empty tab (no file, no task) draws a `DockRow` with no facts and a quiet line under it.

### Size, fold and the narrow case

- **One width for the whole dock.** Default 384px, minimum 320px, at most what leaves the page 400px. Its left edge is a `role="separator"` handle: drag, or ←/→ in 16px steps. Remembered per workspace.
- **Fold.** The Fold control (and ⌥⌘B) folds the dock: the page takes the room back. Folded, the page head carries the **dock button**: an icon-only outline button at the head's outer edge (`PanelRightOpen`), named "Show panel", with the Brief's ask count as a badge on the warn triplet (and "Show panel: 2 asks waiting on you" as its name). It replaces the chat head's "Brief · N asks" button. The button is drawn by `PageHeader`, so every page has it without passing anything.
- **Narrow case.** The dock is a column only while the shell frame (the page column and the dock together, so folding does not change the measure) is at least `DOCK_FITS_PX` = 960px wide: the dock's default 384px and a page of 576px. Below it, and always on a phone (< 768px), the dock is a **sheet** from the right (30rem on a tablet, full width on a phone) whose head is the tab strip: one head, with Close at its edge. The page head's dock button opens it. The sheet starts closed and is never reopened unasked: widening closes it, narrowing never opens it. Opening a file from the Brief inside the sheet switches to Files in the same sheet.
- **Full screen** stays, for Files and Artifacts: the dock covers the page column (hidden, not unmounted, so the chat keeps its scroll, draft and live stream) and the rail stays. Switching to a tab without the action, folding, or Esc leaves it. A sheet has no Full screen: it already is the focus, and a phone's is full width.
- **Persistence.** Per workspace, in this browser: `localStorage["overlord-dock:<project>"]` = `{ v: 1, folded, width, active, files, artifact }`. Reloading reopens the same tabs on the same one. The old `overlord-file-panel-width` and `chat.brief` keys are dropped without migration.

### Where it sits

`Shell.tsx`: inside `SidebarInset`, the page column (page scroller, cat strip, tab bar) and the dock become one flex row, the dock last. The dock runs from the header line to the footer strip: its strip is on the same 48px line as the rail's head and every page head, so the rules fall on one pixel row. It no longer needs the negative margins the file panel, the Brief and `PanelDock` use to bleed over the page's padding.

Layers follow `DESIGN.md` Layers: the travelling dock is `z-float`, its sticky tab strip `z-float`, the sheet and its backdrop `z-overlay`.

### Motion

The tokens of `lib/motion.ts`; reduced motion keeps the fade and drops the slide.

- **Fold and unfold.** The dock slides in over the page's right edge as a transform (240ms, `--ease-move`; exit 150ms), and at rest it docks and the page narrows once. This is `PanelDock`'s `DockSlot` mechanism, taken on every page: the dock now sits next to 150-row tables and the transcript, and narrowing them frame by frame measured 50 to 80ms a frame.
- **Tab switch.** A 150ms cross-fade of the body, no slide. The second row switches with it.
- **Resize.** Follows the pointer, never animated.

### Keyboard and accessibility

- The strip is a `tablist` (`aria-label="Side panel"`), each tab a `tab` with `aria-selected` and `aria-controls`, each body a `tabpanel` named by its tab. Roving `tabindex`: one tab stop in the strip; ←/→ move between tabs and activate on focus, Home/End jump; Delete closes a closable tab (the × is a mouse affordance, `tabIndex={-1}`, named "Close Files").
- The dock is an `aside` named "Side panel". The ask badge is a polite status ("2 asks waiting"), not focus.
- **Focus.** Opening a file, a task or an artifact moves focus into the revealed tab's body (as the file panel does today). Folding by the Fold control returns it to the page head's dock button; unfolding by the button to the active tab. The sheet traps focus and returns it to the button on Close or Esc. A new ask never moves focus.
- **Escape.** In Full screen it leaves it. In the Ticket tab it deselects the task (today's `SidePanel` rule). In a sheet it closes it. Elsewhere it does nothing: a docked window is not dismissed by a stray key.
- **Shortcut.** ⌥⌘B folds and unfolds the dock (VS Code's secondary side bar). No number-key tab switching.
- The resize handle keeps `role="separator"`, `aria-orientation="vertical"` and `aria-valuenow` as a percentage of the frame.

## State and URL

`features/dock/store.ts`, one small store provided at the shell (`DockProvider project`), read with `useDock(selector)`:

```ts
type Tab = "brief" | "files" | "ticket" | "artifacts";
type DockState = {
  folded: boolean;                         // column only; persisted
  width: number | null;                    // px; null = default; persisted
  active: Tab;                             // persisted; "ticket" is restored as "brief"
  files: { entries: OpenParam[]; cursor: number } | null; // persisted; the back/forward history
  artifact: string | null;                 // persisted
  full: boolean;                           // not persisted
  sheetOpen: boolean;                      // not persisted
};
```

Actions: `openFile(open)`, `fileBack()`, `fileForward()`, `closeFiles()`, `openArtifact(id)`, `closeArtifacts()`, `activate(tab)`, `setFolded`, `setWidth`, `setFull`. `OpenParam` stays `{ file, line }`.

**The Ticket tab is a slot, not state.** The Tasks page registers it for as long as it is mounted (`useDockTicket(content)`), and `TicketPanel`'s content, with its live changes, `chatLink` and `from` crossfade, is portaled into the dock's Ticket body. Its data wiring does not move. Leaving Tasks unregisters the slot, and if Ticket was active the dock falls back to Brief and stays there. The selection stays Tasks' own `?task=<slug>`.

**URL.** `file`, `line` and `artifact` become search params of `/_authed` beside `project`, so every page can carry them and the two routes' own `fileSearch` goes. The store is the truth of what is open, and the URL both mirrors and feeds it:

- Opening from the UI (a chat link, a pin, a cite chip) updates the store and **pushes** the URL with `?file=&line=`; the Files arrows **replace** it.
- A URL that carries `file` or `artifact` and differs from the store (a pasted link, a share, browser Back or Forward) is taken in: the tab opens it, without pushing. If it equals the entry before or after the cursor in the tab's history, the cursor moves; otherwise it is a new entry.
- A URL with no `file` changes nothing: page navigation (the rail's links carry only `project`) leaves the Files tab as it is. Browser Back past the first file leaves the tab open. Closing the tab removes the params.

`FileOpener` (the context the chat's links, `Markdown`'s `DocFileLink` and `FileBody` read) is provided by `DockProvider`, above both the page and the dock, so a path opens from any page and a relative link inside a document (`doc-relative-links`) opens in the same Files tab.

**Asks.** The Brief tab and the page head's button read the count from the same `useBriefPanel(main, project)` the Brief's title row reads. With no main session the Brief tab says so in one muted line.

## Components

New, in `web/src/features/dock/`:

| File | Holds |
|---|---|
| `store.ts` | the state, its actions, localStorage, the URL intake |
| `DockProvider.tsx` | the provider, the `FileOpener`, the ⌥⌘B key, the frame measure |
| `Dock.tsx` | the aside: column, sheet and Full screen frames; the slide; the resize handle (from `WithFilePanel`) |
| `DockTabs.tsx` | the strip: tablist, tab, count badge, ×, Fold or Close |
| `DockRow.tsx` | the second row |
| `DockToggle.tsx` | the page head's button |
| `tabs/BriefTab.tsx`, `tabs/FilesTab.tsx`, `tabs/TicketSlot.tsx`, `tabs/ArtifactsTab.tsx` | the four bodies |

Changed: `Shell.tsx` (the row, the provider), `PageHeader.tsx` (the dock button), `SessionChat.tsx` (loses `aside`, `briefButton`, `file`, `onFile` and the `WithFilePanel` wrapper), `routes/_authed.tsx` (search), `routes/_authed/index.tsx` (loses the Brief composition), `routes/_authed/sessions.$name.tsx`, `Brief.tsx` (body only: the head, `BriefButton`, `BriefSheet`, `useBriefOpen`, `useBriefFits` go), `FilePanel.tsx` (becomes the Files tab body), `SessionsPage.tsx` and `TicketPanel.tsx` (no `SidePanel` or `PanelDock` for tickets). Deleted: `WithFilePanel.tsx`. Kept: `PanelDock` and `SidePanel`, still used by the Inbox's todo panel.

**The Artifacts contract** (for `lavish-native`, agreed with SneezyCopernicus). The dock renders `<ArtifactPanel artifactId={id} project={project} />` as the tab body and owns everything around it. The panel renders `DockRow` first and its sandboxed frame under it: no head of its own. `?artifact=<id>` on any page opens it, and `openArtifact(id)` from the store does the same in code. `useCiteSink(session)` returns the `cite` function of that session's mounted `SessionChat`, or null; null means offering "Open <session>'s chat". The dock ships a stub body and this contract; the viewer replaces the stub.

## Delivery

One pull request carries the whole dock (shell and Brief, Files, Ticket, Artifacts stub), gated on its head (`just check`, `just test`, `just web-gate`), with before and after screenshots, dark and light, at 1440, 900 and 390. The Brief mount, `BriefButton`, `BriefSheet`, `useBriefOpen` and `useBriefFits` go; `WithFilePanel`, `WIDTH_KEY` and the chat's `file` props go; `TicketPanel` loses `SidePanel` and Tasks returns to normal page flow; `PanelDock` and `SidePanel` stay for the Inbox.

## Test plan

- **Unit** (`dock/*.test.tsx`): the store (replace, history cursor, URL intake against the history, persistence per workspace, `ticket` restored as `brief`); tab roving focus and Delete; the narrow rule at 959 and 960px; the width clamp; the badge count; the ticket slot registering and falling back.
- **Existing tests moved with their subject:** `Brief.test.tsx`, `routes/-home-brief.test.tsx`, `files/panel.test.tsx`, `sessions/ticketPanel.test.tsx`, `sessions/sessions.test.tsx`, `shell/shell.test.tsx`.
- **Stories:** `Dock` wide, narrow and phone, light and dark, each tab; `DockRow`; the strip with a badge; `DockToggle`; the Artifacts stub; `Brief.stories`, `FilePanel.stories` and `SessionsPage.stories` follow their components.
- **E2E:** `brief.spec.ts` (folds into the page head's button, answers in one tap, marks a pin done, opens a document into Files; the sheet at 900 and 390); `files.spec.ts` (open, resize, Full screen and back, Download, back and forward arrows, a phone's sheet); `panel.spec.ts` (selecting a task fills the Ticket tab; leaving Tasks falls back to Brief); a reload keeps tabs, active tab and width; an ask arriving moves no focus; axe on each tab; the rules fall on y = 48 (56 on a phone).
- **Measured from the DOM:** the dock's strip rule and every head's rule share one y; the dock and the footer strip meet without a gap.

## Not in this spec

- What the Brief, a file or a ticket contains: the asks band, Keep in mind, the file rendering, the ticket's facts. They only move.
- The Inbox's todo panel stays on `PanelDock`. It is the same kind of window; moving it into the dock as a tab is a follow-up.
- Dragging tabs, splitting the dock, or two docks.

## Decisions

Details the user left open, decided here in the app's existing patterns:

- **Tab styling:** underlined text tabs, the current one semibold with a 2px accent line on the head's own rule.
- **Second row:** 36px, 12px text, a `border-faint` rule.
- Selecting a task activates the Ticket tab and unfolds the dock, because the click's only purpose is to see it.
- The slide-over-then-dock motion on every page, over the Brief's width travel, because of the table measurements.
- `DOCK_FITS_PX` 960 and a 384px default: the chat keeps 576px, its measure column.
- The page head's button is icon and badge only: it reopens the last active tab, so a "Brief" label would sometimes lie.
- Browser Back past the first file leaves the Files tab open, as a docked window outlives navigation.
