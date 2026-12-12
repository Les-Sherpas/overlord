# Global layout: One ruler (build plan)

The owner chose **P1 One ruler** on 2026-12-06 from four proposals (`global-layout-redesign`). This plan splits the build into five pull requests.

## The layout

- **One header line.** Every region keeps its own head, and every head sits on the same line: 48px including its 1px rule (56px on a phone), with a 16px inset so a title meets its content's edge. The regions are the rail, the page header, the Brief and the side panels. Header controls stay at `--header-control-h`.
- **One footer strip.** A 28px strip across the whole window, always drawn, on the `sidebar` surface under a 1px rule. From left to right it holds overlordd's state and version (opening today's footer menu), Usage, the open session's context, and the processes count. It replaces the rail footer and the status bar (`UsageBar`). There is no strip on a phone; the More tab carries a dot while overlordd is down.
- **One collapse rule.** A region's fold control sits at the outer edge of its own head: the rail's at its head's left, the Brief's at its head's right, a panel's × at its right. ⌘B still toggles the rail. The navigator toggle moves into the chat head beside Details.
- **One home.** The rail's first item, named by the vocabulary (the main session's name), with its state dot and the asks count in the warn triplet. When current it gets the accent fill, like any other item. The brand mark and workspace name are identity, not a link. The product name is written `overlord`, once.
- **Brief.** The column is titled "Brief" with the asks count. Below the title comes the asks section, then "Keep in mind" with its own count. Whether it opens as a column depends on the chat pane's width, not the viewport. When the pane is too narrow, or the Brief is folded, a "Brief · N asks" button in the chat head opens it as a sheet with one head.
- **Settings is a page** in the shell, with a sticky section nav. ⌘, opens it, and `?settings=` links redirect to it.
- **Banners** (overlordd not answering, main session offline) span the whole frame above the rail, so the header line moves as one piece.

### Layer scale

| Token | Step | For |
|---|---|---|
| `--z-overlay` | 50 | portaled overlays: dialog, sheet, popover, menu, select, tooltip |
| `--z-chrome` | 30 | shell floats: the selection bar, an overlaid banner |
| `--z-pane-popover` | 20 | popovers anchored in a pane and clipped to it (cite, comment) |
| `--z-float` | 10 | in-pane floats and sticky heads: header bars, the navigator, a table's sticky header |
| local | 1–2 | only inside a component's own stacking context |

Sonner keeps its own layer.

## Pull requests

| # | Slug | Changes | Main files | After |
|---|---|---|---|---|
| 1 | `global-layout-redesign` | Tokens and the line: named z utilities and one sweep of raw `z-*`; `HEADER_BAR` 48px including the rule (it measures 49 today); 16px head inset; side panel rule `border` (F10); Brief rail top cell on `sidebar` (F8); DESIGN.md Page header and Layers; this plan. The 84px Settings dialog head (F20) is not fixed: PR 5 deletes the dialog | `index.css`, `PageHeader.tsx`, `SidePanel.tsx`, `Brief.tsx`, `DESIGN.md` | — |
| 2 | `layout-rail-head` | The rail head on the line: mark + workspace + fold control; folded head 48px, its mark expands the rail; home as the first item (quiet, vocabulary name, dot, asks count); brand not a link; lowercase name; phone rail sheet head 56px; tab bar named from the vocabulary, plus More | `Shell.tsx`, `BrandZone.tsx`, `MainHome.tsx`, `sidebar.tsx`, tab bar | 1 |
| 3 | `layout-footer-strip` | The frame becomes a column (banners, rail + inset, strip). One 28px strip always drawn; rail footer and `UsageBar` removed; status bar's "Details" becomes "Usage" (F18); banners span the frame (F22); phone dot on More | `Shell.tsx`, `Footer.tsx`, `UsageBar.tsx`, `UsageLine.tsx`, `ContextMeter.tsx`, `NotAnswering.tsx`, `MainOffline.tsx` | 2 |
| 4 | `layout-brief-ruler` | Brief title and sections (F7); container query on the chat pane instead of `WIDE_QUERY` (F16); "Brief · N asks" in the chat head instead of the 48px Brief rail; a sheet with one head (F17); navigator toggle in the chat head; phone asks pill | `Brief.tsx`, `QuestionBand.tsx`, `SessionChat.tsx`, `routes/_authed/index.tsx`, chat navigator | 1, and `minimap-wider-tighter` merged |
| 5 | `settings-page` | Settings as a page with a sticky nav; ⌘, navigates to it; `?settings=` and `/settings` links redirect to it; the dialog goes | `routes/_authed/settings.tsx`, `SettingsDialog.tsx` → page, `SettingsNav.tsx`, `settingsUrl.ts`, `Shell.tsx` | 3 |

PR 2, PR 3 and PR 5 all edit `Shell.tsx`, so they run one after another. PR 4 runs alongside them once PR 1 has merged.

## Checks for every pull request

`just check`, `just test` and `just web-gate`. Also the Storybook header-controls story and `layout.test.ts`. A visual pass on `just web-fake` (`busy` and `attention`) at 1440, 900 and 390, in light and dark, with the rail open and folded and the Brief open and folded. Measured from the DOM: every head's rule at y = 48 (56 on a phone), and the strip's rule at the same y under the rail and the page.

## Not in this plan

The transcript's interior: meta rows are `chat-action-events`, the minimap is `minimap-wider-tighter`, and the cite popover is #931. The Tasks state chip is `task-state-waiting-on`.
