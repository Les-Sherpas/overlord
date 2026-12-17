# Schedules: critique Assessment B (detector and browser evidence) + audit

Method: Assessment B and `audit` run in one delegated, read-only context (no Assessment A here; it is `critique-a.md`). Snapshot persistence and `audit-storage write` were skipped (delegated run).

## Run notes: what was scanned, and how

- **Detector, source:** `impeccable detect --json` from `web/` on `src/features/schedules/SchedulesPage.tsx`, `columns.tsx`, `src/routes/_authed/schedules.tsx`, `src/features/settings/ScheduleRow.tsx`, `ScheduleEditor.tsx`, `ScheduleBuilder.tsx`: **exit 0, `[]`, no findings**. `packages/core/src/schedules/` (`.ts`, no markup): `[]`, nothing to scan. An empty scan is not a verdict on layout.
- **Detector, URLs:** `impeccable detect --json "http://localhost:6006/iframe.html?id=features-schedules-schedulespage--default&viewMode=story" --viewport 1440x900` **failed**: `Failed to launch the browser process … chrome: error while loading shared libraries: libglib-2.0.so.0`. No URL scan, and no overlay.
- **Browser:** omp's headless **WebKit**, at 1440×900 and 390×844. Stories: `features-schedules-schedulespage--default`, the same with `args=snapshot.crons:!null` (empty state), `features-settings-settingspage--schedules`, `settings-sectionpane--schedules`, `settings-sectionpane--schedule-editor-{builder,advanced,custom,weekly}`, plus `&globals=theme:dark` for the page and the Custom editor.
- **Not testable here:** WebKit refuses `isMobile`/`hasTouch` emulation (`tab.emulate … not supported on the WebKit browser backend`). `(pointer: coarse)` was therefore false at 390 px, and the 44 px touch sizes were checked in the class lists (`pointer-coarse:h-11`, `min-h-11`, …) rather than measured. No touch gesture was synthesised.
- **Fixture limit:** the page's fixture has one cron (`scout-scan:slack`, on, no `next_run`, no `last_status`), so the Next and Last run columns drop out ("empty in every row") and the failed-run row (`attention: "destructive"`) is never drawn. They were not checked in the browser.
- Contrast was computed from the computed `color` against the first ancestor background with opacity > 0.5 (WCAG 2.x relative luminance).

## Audit health score

| # | Dimension | Score | Key finding |
|---|-----------|-------|-------------|
| 1 | Accessibility | 3 | Focus halos of 2.18:1 on sort headers, group header and switches; selected chips differ from unselected by 1.21:1 |
| 2 | Performance | 3 | A clock and a next-runs computation per settings row; otherwise light |
| 3 | Theming | 3 | No hard-coded colours; titles fall to Geist sans through `--font-heading` |
| 4 | Responsive design | 3 | No overflow at 390; Custom editor puts Save 300 px below the fold on a phone |
| 5 | Implementation integrity | 2 | Read-only page with no route to the place that edits; two surfaces describe one thing differently |
| **Total** | | **14/20** | **Good (address the weak dimensions)** |

## Implementation integrity verdict

**Partial pass.** The code is coherent and on-system (tokens only, the shared `useDataTable`, `Callout`, `Badge` bracket tags, mono ids, tabular figures, every control with an accessible name). What fails is the product seam: the Schedules **page** lists what runs but offers nothing to do with it, while Settings → **Schedules** holds the switch and the editor, and neither surface points to the other. The detector found nothing to flag; all findings below come from the browser and the source.

## Executive summary

- Score **14/20 (Good)**. Findings: **P0 0 · P1 1 · P2 6 · P3 7**.
- Top issues:
  1. The Schedules page is a dead end: no row action, and no link to the controls in Settings (P1).
  2. Focus indicators below 3:1 on several controls (P2).
  3. The selected state of the Custom chips is nearly invisible (P2).
  4. In the phone editor, Save is out of view (P2).
  5. The page and Settings disagree on what a schedule shows (P2).
- Next: carry the actions (on/off, edit, run now) to where the list is, or link the two. Then fix the focus halos and the chip selected state in the shared components.

## Findings by severity

### [P1] The Schedules page has no action and no way to reach one

- **Location:** `web/src/features/schedules/SchedulesPage.tsx:44-72`, `columns.tsx` (whole file).
- **Category:** Implementation integrity / Accessibility (keyboard).
- **Evidence:**
  - The row `tr[data-row="scout-scan:slack"]` has `tabindex="-1"`, `cursor: auto` and no handler. A click on its Runs cell opened nothing (`[role=dialog]` count stayed 0, URL unchanged).
  - The tab order at 1440 is Search → Filter → View → Name sort → Resize Name → Runs sort → State sort → Filter State → Resize State → group "ON 1" → (body). It never reaches a schedule.
  - The page has no element linking to Settings → Schedules, where `ScheduleRow.tsx` holds the switch and Edit.
- **Impact:** Someone who comes to pause or change a job finds it here but cannot act on it, and is not told where to go. The empty state (below) has the same gap.
- **Recommendation:** Give each row its actions (switch, Edit, Run now) or a row link to its Settings line. A row that opens its detail should follow the dock rule (a right-dock tab, never an overlay over the chat).
- **Suggested command:** /impeccable shape, then /impeccable harden.

### [P2] Focus halos under 3:1 on sort headers, the group header and switches

- **Location:** the table header buttons (`-ml-1 inline-flex … focus-visible:ring-3 focus-visible:ring-ring/50`), the group toggle "ON 1", and `Switch` (`focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50`) in `ScheduleRow.tsx:79`.
- **Category:** Accessibility.
- **Evidence:** `ring/50` composited on the card is rgb(130 180 188), **2.18:1** against `card` rgb(249 250 251). Buttons in the same views draw a solid 2 px `ring` outline at **5.68:1** (Filter, View, Edit, Cancel), so the page carries two focus languages. A checked switch already has `border-primary`, so its `focus-visible:border-ring` changes nothing: its only focus cue is the 2.18:1 halo.
- **WCAG:** 1.4.11 Non-text Contrast, and 2.4.13 Focus Appearance (AAA).
- **Recommendation:** Use one focus treatment: a solid `ring` outline with a 2 px offset, as on the buttons.
- **Suggested command:** /impeccable polish.

### [P2] Selected chips are indistinguishable from unselected ones

- **Location:** `ScheduleBuilder.tsx` `Chips` (`ToggleGroupItem variant="button" size="row"`). It is used by Weekly and by every Custom field's "Only at…".
- **Category:** Accessibility.
- **Evidence (light):**
  - Selected: background rgb(214 232 236), border rgb(160 200 208), text rgb(8 88 102), weight 500.
  - Unselected: background rgb(249 250 251), border rgb(200 205 213), text rgb(70 78 90), weight 500.
  - Fill contrast between the two states is **1.21:1**; selected border vs card **1.72:1**; same weight. Only the hue changes. `aria-pressed` is correct.
- **Evidence (dark):** selected background rgb(22 50 58) vs unselected rgb(26 29 36).
- **Impact:** On a grid of 60 minute chips, which minutes are on cannot be read at a glance (e.g. 0 and 30 in `editor-custom`).
- **WCAG:** 1.4.11, and 1.4.1 Use of Color.
- **Recommendation:** Give the selected state a fill with ≥ 3:1 against the card (primary fill), or a check mark or a weight change.
- **Suggested command:** /impeccable polish.

### [P2] Phone: the Custom editor's Save is far below the fold

- **Location:** `ScheduleEditor.tsx:166` (`DialogContent max-h-[calc(100dvh-2rem)] overflow-y-auto`) with `CustomFields`.
- **Category:** Responsive.
- **Evidence:** At 390×844 the dialog box is 358×812 with `scrollHeight` 1183, and the Save button sits at y = 1116 inside it. The footer is not sticky. At 1440×900 the same dialog is 868 px tall in a 900 px viewport.
- **Impact:** You must scroll past up to 60 + 24 + 31 chips to save, and from the fields you cannot see whether Save is enabled.
- **Recommendation:** Make the footer sticky, or collapse a chip field that is not being edited to a summary.
- **Suggested command:** /impeccable adapt.

### [P2] A refused expression is not tied to its field

- **Location:** `ScheduleEditor.tsx:80-98` and `Summary`.
- **Category:** Accessibility (forms).
- **Evidence:** After typing `61 * * * *` in Advanced:
  - `input.font-mono` has `aria-invalid="true"` and `aria-describedby="_r_t_-hint"`, which points to the hint only.
  - The reason, "Invalid value for minute: 61", is in a separate `[role=status]` box in foreground colour rgb(22 26 33), not linked to the field.
  - Save is `disabled` with no reason next to it.
- **Impact:** The live region announces the reason once. Returning to the field later reads "invalid" with no reason.
- **WCAG:** 3.3.1 is met by the visible text; 1.3.1 and 4.1.2 association is missing.
- **Recommendation:** Add the summary's id to the input's `aria-describedby` while the expression is refused.
- **Suggested command:** /impeccable harden.

### [P2] Two surfaces describe a schedule differently

- **Location:** `columns.tsx` vs `ScheduleRow.tsx`.
- **Category:** Implementation integrity.
- **Evidence:**
  - The page shows the words only ("Every hour"). It shows the raw expression only when there are no words, plus on/off, next as an "ago" and the last run.
  - Settings shows the words and the expression, the next **two** runs as clock times, a switch and Edit. It shows no last run.
  - The fixtures disagree: the page lists `scout-scan:slack`, and Settings lists seven `cron.*` rows, none of them `scout-scan:slack`. That the live data differs in the same way is [INFERENCE]: the page reads `snapshot.crons` and Settings reads the `cron.<name>` settings rows.
- **Impact:** Seeing whether a job failed and changing it needs two places with two vocabularies ("Runs"/"Next" vs "Next … then …").
- **Recommendation:** Settle one model of a schedule and show the same facts in the same words in both places.
- **Suggested command:** /impeccable shape.

### [P2] The empty state offers no way forward

- **Location:** `SchedulesPage.tsx:50-54`.
- **Category:** Implementation integrity.
- **Evidence:** `args=snapshot.crons:!null` renders the icon, "No schedules" and three lines of copy. `#storybook-root` holds no `a` or `button` below the header. The toolbar is hidden (`toolbar={rows.length === 0 ? undefined : …}`).
- **Impact:** The copy says jobs "appear here" but not how one comes to exist or where they are set.
- **Recommendation:** Name and link the place that adds or enables a schedule.
- **Suggested command:** /impeccable onboard.

### [P3] A blank State column when grouped by state; a 1078 px Runs column

- **Location:** `columns.tsx:40-56`, `SCHEDULES_VIEW.group = "state"`.
- **Evidence:** At 1440 the row's cells measure 224 / 1078 / 104 px. The State `td` is empty, because the group head "ON 1" carries the state, yet the State header stays. "Every hour" uses 10 characters of the 1078 px Runs column.
- **Category:** Implementation integrity / Responsive.
- **Suggested command:** /impeccable layout.

### [P3] Undersized targets with a fine pointer (pass by spacing)

- **Evidence:** at 1440:
  - Sort buttons Name 60×22, Runs 60×22, State 69×22.
  - Group toggle "ON 1" 66×18.
  - Resize separators 8×32.
  - Filter State funnel 24×24.
  - Advanced/Guided tabs 68×25 and 86×25.
  - Edit button 71×28; switch 32×18, extended by `after:-inset-x-3 -inset-y-2` to about 56×34.

  None of them has a 24 px circle overlapping another target, so they pass SC 2.5.8 by its spacing exception. The code has `pointer-coarse:min-h-11`/`h-11` on all of them (not measured; see Run notes).
- **Category:** Responsive.

### [P3] Titles set in Geist sans instead of the mono

- **Location:** `components/ui/dialog.tsx:117` (`font-heading`) and the Empty title, with `src/tokens.css:4-5` (`--font-heading: var(--font-sans)`; `--font-sans: "Geist Variable", ui-sans-serif`).
- **Evidence:** the dialog title "Edit schedule …" is `Geist Variable` at 18.4 px; the empty state's "No schedules" is `Geist Variable`. Everything else measured is `Geist Mono Variable`.
- **DESIGN.md:**
  - "Geist Mono Variable sets the whole interface (`font-sans` and `font-mono` both resolve to it)".
  - Typography table: Title is 600, 14 px for card and dialog titles.
- **Category:** Theming (systemic, in shared components).
- **Suggested command:** /impeccable typeset.

### [P3] Order and stops inside the editor dialog

- **Evidence:**
  - Focus opens on the "Guided" tab.
  - The tab panel `DIV[role=tabpanel]` is a tab stop of its own.
  - The × Close (32×32) comes last, after Cancel, because it is later in the DOM.
  - Save is skipped while it is disabled.
  - Escape and a backdrop click both close the dialog (dialog count 0).
  - Focus then landed on "Edit schedule artifacts-clean". The story opens the editor without a click, so return-to-trigger is unverified.
- **Category:** Accessibility.
- **Suggested command:** /impeccable polish.

### [P3] A ticking clock per row

- **Location:** `ScheduleRow.tsx:56` (`useNowEvery(AGE_STEP_MS)` in each `ScheduleLine`), plus `nextText` → `nextRuns` per row per tick, and a separate `useNowEvery` in `ScheduleEditor`'s `Summary` and `EditorBody`. Each row also mounts its own `ScheduleEditor`.
- **Impact:** negligible at 7 rows; it scales with the number of schedules.
- **Category:** Performance.
- **Suggested command:** /impeccable optimize.

### [P3] Dark-mode header labels at the threshold

- **Evidence:** the column headers Name, Runs and State are rgb(125 134 148) on rgb(26 29 36) = **4.59:1** at 12.65 px. This passes AA by 0.09. Every other measured text: light minimum 5.11:1 (Settings nav group labels), dark minimum 5.75:1.
- **Category:** Accessibility / Theming.

### [P3] No `main` landmark in the page story

- **Evidence:** `#storybook-root` holds `HEADER`, `H1 "Schedules"` (tabindex −1) and `TABLE[aria-label=Schedules]`, with no `main`. The page's `main` presumably comes from the shell (`WorkspacePage`), which the story does not draw. [INFERENCE] It is not a defect of the page itself. On the Settings page the headings go H1 Settings → H2 Schedules, with `nav "Settings sections"` and `section[aria-label=Schedules]`, which is sound.
- **Category:** Accessibility.

## What measured clean

- **Contrast:** every text measured in light passes AA (minimum 5.11:1), and so does dark (minimum 4.59:1). The off switch track is 1.21:1 against the card, but its thumb carries the state at 4.54:1.
- **Overflow:** none at 390 (`documentElement.scrollWidth` = 390 for the page, Settings and the editor). No visible text is truncated. Long expressions wrap (`break-all`), and the Settings controls wrap under the text on a phone.
- **Names:** every control has an accessible name.
  - The switch: `"<name> schedule on"`, with a hidden "On/Off" label.
  - Edit: "Edit schedule <name>", which contains the visible "Edit".
  - Chip groups: `"Minute: only at"`.
  - Number fields: "Minute of the hour", for example.
  - The chip groups use one tab stop with arrow keys (tabindex 0 / −1).
- **Dialog behaviour:** while the dialog is open, everything behind it is `aria-hidden`, and the dialog closes in one tap or click, as Rule one allows. It is a centred dialog, not a right-side panel.
- **Theming:** no hard-coded colour or palette class in the six files (grep for `#hex`, `rgb(` and `text|bg|border-<palette>-N`).

## Patterns and systemic issues

- Focus has two visuals: a solid outline on `Button`, and a 50 % halo on the table header, switch and tabs. The fix belongs in the shared primitives, not in Schedules.
- Selected toggles use the accent triplet, whose fill is too close to the card to carry a state alone.
- `font-heading` routes titles to the sans although DESIGN.md says the whole interface is mono.

Questions skipped: delegated run
