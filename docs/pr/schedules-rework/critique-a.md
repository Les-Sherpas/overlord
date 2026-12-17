Method: Assessment A only (design review, sub-agent CritiqueA); Assessment B (detector) runs in a separate sub-agent and is not seen here.

# Critique A: Schedules page and Settings → Schedules (Operate mode)

Targets:
- `/schedules`: `web/src/features/schedules/SchedulesPage.tsx`, `columns.tsx`, `web/src/routes/_authed/schedules.tsx`, `packages/core/src/schedules/rows.ts`
- Settings → Schedules: `web/src/features/settings/ScheduleRow.tsx`, `ScheduleEditor.tsx`, `ScheduleBuilder.tsx`, `packages/core/src/schedules/{cron,cronFields,useCronEditor}.ts`

Evidence: source read in full, and the Storybook stories rendered in headless WebKit at 1440x900 (desk) and 390x844 (phone): `features-schedules-schedulespage--default`, `features-settings-settingspage--schedules`, `settings-sectionpane--schedules`, `settings-sectionpane--schedule-editor-{builder,advanced,custom,weekly}`. Screenshots: `/tmp/critA/{desk,phone}-<story-id>.png`.

## Design Health Score

| # | Heuristic | Score | Key Issue |
|---|-----------|-------|-----------|
| 1 | Visibility of System Status | 2 | A failed run says only `error 3h ago`; times are Europe/Paris but say so only inside the editor; phone drops Next. F2, F3, F5, F17 -> 3 |
| 2 | Match System / Real World | 2 | Names and actions are raw ids (`scout-scan:slack`, "Queues artifacts.clean."); raw crontab printed on every line. F9, F10 -> 3 |
| 3 | User Control and Freedom | 2 | `/schedules` is read-only with no way to the editor; no add, delete, run now; the switch writes with no undo. F1, F4, F13 -> 3 |
| 4 | Consistency and Standards | 2 | Two surfaces for one object, each with different facts and different on/off controls; centred modal editor where the rest of the app docks. F8, F14, F19 -> 3 |
| 5 | Error Prevention | 3 | Strong: live validation with the daemon's own library, Save disabled until valid and changed, "Never" and day > 28 warnings. Gaps: silent last-chip lock, number fields commit mid-typing. F12, F20 -> 4 |
| 6 | Recognition Rather Than Recall | 2 | The owner must remember that a schedule seen on `/schedules` is edited in Settings, under another name list. F1, F8 -> 3 |
| 7 | Flexibility and Efficiency | 2 | `/` search, view in the URL, Advanced text and Enter-to-save exist; no bulk on/off, no run now, no keyboard path from a row to its editor. F15, F4 -> 3 |
| 8 | Aesthetic and Minimalist Design | 2 | `/schedules`: an empty 104px State column, a 1078px Runs column holding "Every hour", a group row repeating the state. Custom minute: a wall of 60 chips. F6, F7, F11 -> 3 |
| 9 | Error Recovery | 2 | Save refusal shows the daemon's message in a "Not saved" callout (good); a failed run has no reason, no log, no retry. F2 -> 3 |
| 10 | Help and Documentation | 2 | One hint line under the cron field; no examples, nothing says what an action (`backup.run`) does. F16, F9 -> 3 |
| **Total** | | **21/40** | **Acceptable** (52%) |

## Design Specificity Verdict

Category-interchangeable in structure, product-specific in skin. `/schedules` is the shared list-page shell (toolbar in the header, one table, group rows) filled with four generic cron columns; the editor is a generic crontab builder (preset select, Guided/Advanced tabs, 60-chip pickers) that any SaaS admin could ship. What makes it overlord is only the terminal grid (Geist Mono, `## Schedules`, bracket tags `[on]`) and the plain voice. Missed product character: nothing ties a schedule to what it does in the workspace: which session or task its last run started, whether that task is stuck, what `scout.scan` or `report.build` actually produce. For a supervisor's console ("state before action"), the schedule's outcome is the story, and the page tells only its timing.

- Deterministic scan: not run in this assessment (Assessment B owns `impeccable detect`).
- Visual overlays: not applicable to Assessment A.

## Overall Impression

The Settings editor is the best part: one text as the source of truth, a live sentence and the next five fire times computed by the same library the daemon runs. The `/schedules` page is the weakest: a read-only table that can't act, doesn't lead with failures, wastes most of its width at 1440, and on a phone shows a name and "Every hour" and nothing else. The single biggest opportunity is to merge the two surfaces into one: the Schedules page as the home of every schedule (state, next, last outcome, act), with the editor opening beside the table, and Settings keeping at most a link.

## What's Working

1. **The editor's Summary panel** (`ScheduleEditor.tsx` `Summary`): the sentence ("At 0 and 30 minutes past the hour, between 08:00 and 18:59, Monday through Friday") plus the next runs, `aria-live`, recomputed per minute. It is the reassurance moment the whole flow needs, and it covers multi-expression schedules the builder can't draw.
2. **Validation equals the daemon's** (`cron.ts` uses croner, the library overlordd's Rust port mirrors): a schedule the UI accepts is one the daemon accepts; Save stays disabled until the text is valid and changed; "Never: no date matches" catches the subtle impossible schedule.
3. **The Settings line** (`ScheduleRow.tsx`): name, what it queues, words, next two fire times, switch and Edit on one line, with complete accessible names (`aria-label="Edit schedule backup"`, `"backup schedule on"`). Dense and glanceable, as PRODUCT.md asks.

## Priority Issues

- **[F1 · P1] What:** `/schedules` is a dead end. Rows are not links (`useDataTable` gets no `open`/href per row), there is no switch, no Edit, and no route to Settings → Schedules where the same schedule is edited.
  **Why it matters:** The owner who sees a failing or wrong schedule must know to go to Settings, find the Schedules section, and find the row again (working memory, H3, H6). "Acting on it in a few taps" fails.
  **Fix:** Make `/schedules` the one home: a row opens a docked row panel (the merge queue's side-peek pattern, `?schedule=<name>`) with switch, the editor, next runs, last outcome. Settings → Schedules becomes a link to the page, or a mirror of the same row component.
  **Suggested command:** /impeccable layout

- **[F2 · P1] What:** A failed run reads `error 3h ago` in red (`columns.tsx` Last run) with no reason, no link to the task or log it produced, and no Run now / Retry. Settings doesn't show the last run at all.
  **Why it matters:** The row is marked as an attention row (destructive) but gives the owner nothing to act on: they would contact support (P1 by the rule of thumb).
  **Fix:** Carry the daemon's error text (API field) to the row and panel; link the run to the task/session it queued; add Run now.
  **Suggested command:** /impeccable harden

- **[F3 · P1] What:** Every time is on `SCHEDULE_ZONE = "Europe/Paris"` (`cron.ts:13`), but only the editor's description says "Times are Europe/Paris". The Settings line ("Next tomorrow 04:17") and the editor builder's time field don't.
  **Why it matters:** An owner outside Paris (or on a travelling phone) sets "09:00" meaning local time and gets a run at 09:00 Paris. Silent, wrong, high-stakes for a backup.
  **Fix:** Label the zone where times appear (section head and page head: "Times: Europe/Paris"), and when the browser zone differs, add the local equivalent ("09:00 Paris · 08:00 your time").
  **Suggested command:** /impeccable clarify

- **[F4 · P1] What:** No add, delete or run-now in the web app; the CLI has `cron add` and `cron rm` (`crates/overlord/src/cli/access.rs`).
  **Why it matters:** Breaks Product Principle 2 ("nothing an owner needs depends on the CLI"); the web-only owner can't create the schedule they need.
  **Fix:** "New schedule" in the page toolbar (name, action, schedule via the same editor), Delete with confirmation in the row panel, Run now.
  **Suggested command:** /impeccable shape

- **[F5 · P1] What:** `/schedules` groups by on/off (`SCHEDULES_VIEW.group: "state"`), so a failing job sits inside "ON" in name order, not at the top.
  **Why it matters:** Principle 1, "state before action": the page should answer "is any schedule failing?" first. Today the answer depends on scrolling a red word.
  **Fix:** Default grouping by health (Failing · On · Off) or sort attention rows first; give the count of failing schedules to the rail item (`alarm`).
  **Suggested command:** /impeccable layout

## Persona Red Flags

Selected: Alex and Sam (dashboard/admin, the page), Jordan and Casey (form-heavy, the editor), plus two project personas from PRODUCT.md `## Users`.

**Alex (impatient power user)** — goal: turn off a noisy schedule and change another to every 15 min.
- On `/schedules`, presses a row: nothing happens. Has to go to Settings. No bulk on/off (F15).
- The editor opens Guided; Alex wants the text. One extra click to Advanced every time; nothing remembers the last tab.
- Upside: `/` focuses search, Enter saves, Escape cancels.

**Sam (screen reader, keyboard)** — goal: find which schedule failed and why.
- The failure is carried by colour (`text-destructive`) plus the word "error" (good, not colour alone), but the reason is absent (F2).
- In Custom, each "Only at…" field is a toggle group of up to 60 buttons; tabbing through minute chips is ~60 stops (F11).
- Switch has `aria-label` but its visible "On/Off" is `aria-hidden`; fine. The editor's Summary is a `role="status"` live region: every chip toggle announces a new sentence, which may be chatty in Custom.
- The silent last-chip lock (F12) gives a pressed button that doesn't change state with no announcement.

**Jordan (confused first-timer)** — goal: make the digest send at 8:00 instead of 9:00.
- Sees `digest Queues digest.send. Every weekday at 09:00 0 9 * * 1-5`: the cron text and the action id are noise (F9, F10).
- In the editor, "Repeat: Weekly" with chips and a time field is clear. But "Times are Europe/Paris" is the only clue the time isn't theirs (F3).
- After Save, the dialog closes; confirmation is only the line changing and a screen-reader announcement, no visible toast.

**Casey (distracted mobile user)** — goal: check on a phone whether the nightly backup ran.
- `/schedules` on 390px shows name and "Every hour" only; Next is `from: "sm"` (hidden), Last run folds only if present (F17). The answer to "did it run?" needs the desk.
- In the Custom editor the dialog is ~1300px tall; Save and Cancel sit at the very bottom after 60 minute chips and 24 hour chips (F11).

**Web-only owner (project persona, from PRODUCT.md `## Users`: "never touch the CLI and rely on the web app alone")**
- Can't create or delete a schedule (F4); reads `scout.scan`, `report.build` with no meaning (F9); can't tell why a run failed (F2).

**CLI owner (project persona, "run coding agents from the CLI every day")**
- Served by Advanced and the raw expression on the line. Red flags: the page uses names like `scout-scan:slack` while Settings uses its labels; no copyable `overlord cron …` equivalent; no link from a run to its session's log.

## Cognitive Load

Checklist (8 items), failures: **4 → high**.
- [x] Single focus: each surface has one job.
- [ ] **Chunking:** Custom "Only at…" shows 60 minute chips, 24 hour chips, 31 day chips in one undivided grid (F11).
- [x] Grouping: Settings line groups words, expression, next run tightly; table groups rows.
- [ ] **Visual hierarchy:** on `/schedules` nothing says which schedule needs attention first; the widest column holds the least information (F5, F7).
- [x] One thing at a time: the editor works one schedule at a time.
- [ ] **Minimal choices:** Repeat offers 6 presets; Custom stacks 5 fields × 3 modes; minute "Only at…" is a 60-way choice (decision points with more than four visible options: Repeat select, each Custom field's chips, the weekday chips at 7).
- [ ] **Working memory:** the owner carries a schedule's name from `/schedules` to Settings, and the zone in their head (F1, F3).
- [x] Progressive disclosure: Guided/Advanced split and preset → Custom do disclose gradually (partly undone by the raw expression always shown on the line, F10).

## Emotional Journey

- **Peak:** the editor's Summary, where the sentence and next runs confirm intent. Good reassurance at the high-stakes moment.
- **Valley:** the red `error 3h ago` on `/schedules` with nowhere to go (F2). Second valley: the Custom wall of chips on a phone (F11).
- **End:** Save closes the dialog silently; the visible proof is the line re-rendering. A short "Saved, next run tomorrow 08:00" toast would end on a high.
- Toggling a schedule off is instant and unconfirmed; there is no "Undo" to soften a slip on `backup` (F13).

## Minor Observations

- Group row reads `ON 1` uppercase while the bracket tag and the Settings switch say `[on]` / `On` (F18).
- Multi-expression sentences capitalise after the semicolon: "…October; At 17:30, …" (F21).
- `NumberField` commits on every keystroke: typing `15` in "Every N minutes" briefly writes `*/1` and the Summary flashes "Every minute" (F20).
- The Storybook fixture has one cron, never run, never failed, no off row: the page's error row, Off group, Next and Last columns are never reviewed visually (F19).

## Questions to Consider

1. If the schedule's outcome (the task it started, done or stuck) were the row's main fact, would the timing columns still deserve most of the width?
2. Does Settings need a Schedules section at all once `/schedules` can act, or is it a second place to drift out of sync?
3. Could the owner write "every weekday at 8" and have the editor propose the expression, instead of picking among 6 presets and 60 chips?
4. Should a schedule show in the owner's time and let the daemon's zone be the detail, instead of the reverse?
5. What does a first-time owner see on `/schedules` before any schedule exists: an empty table, or the built-in jobs overlord could run for them (backup, digest) with a switch each?

## All Findings

| ID | P | H | Where | What | Fix |
|----|---|---|-------|------|-----|
| F1 | P1 | 3, 6 | `/schedules` (`SchedulesPage.tsx`) | Read-only table: rows not links, no switch, no Edit, no route to the Settings editor. | Row opens a docked panel (`?schedule=`) with switch, editor, runs; Settings links to it. |
| F2 | P1 | 1, 9 | `columns.tsx` Last run; Settings line | Failed run shows `error <age>` only: no reason, no linked task/log, no retry; Settings omits last run entirely. | Carry the error text; link to the task/session; Run now / Retry; show last run on every surface. |
| F3 | P1 | 1, 2 | `cron.ts:13` `SCHEDULE_ZONE`; `ScheduleRow.tsx` next text; `ScheduleBuilder.tsx` `TimeField` | Times are Europe/Paris but labelled only in the editor description. | Label zone at page/section head and next to time inputs; show local equivalent when zones differ. |
| F4 | P1 | 3, 7 | `/schedules`, Settings → Schedules | No create, delete or run-now in the web app (CLI has `cron add`/`cron rm`). Breaks Principle 2. | "New schedule", Delete (confirm), Run now. |
| F5 | P1 | 1, 8 | `SCHEDULES_VIEW.group: "state"` | Failing schedules hide inside the ON group in name order. | Group by health (Failing · On · Off) or attention-first sort; rail alarm count. |
| F6 | P2 | 8 | `/schedules` desk | Grouped State column keeps a 104px header over blank cells; group row repeats its value. | Drop the grouped column from the grid, or stop grouping by state. |
| F7 | P2 | 8 | `/schedules` desk 1440 | Runs column ~1078px wide for "Every hour"; Next/Last pushed to the far edge (when present). | Size Runs to content; keep Next and Last adjacent to the name; let a meaningful column (outcome) flex. |
| F8 | P2 | 4, 6 | Page vs Settings | Same object, different facts: page has last run but not the action; Settings has the action and next two runs but not last run; names differ (`scout-scan:slack` vs labels). | One row model shared by both surfaces. |
| F9 | P2 | 2, 10 | Names, "Queues artifacts.clean." | Raw ids and action ids with no plain-language description. | Vocabulary-driven label and a one-line description per action; id as secondary mono text. |
| F10 | P2 | 8, 2 | `ScheduleRow.tsx` expression `<code>` | Raw crontab always beside the words; long multi-expression schedules wrap to 4 lines. | Show the expression only when words are null, or as secondary on hover/focus and in the panel. |
| F11 | P2 | 8, 6 | `ScheduleBuilder.tsx` `Chips` with `CHIPS.minute` (60), `hour` (24), `day` (31) | Wall of chips; phone dialog ~1300px tall with Save at the bottom; ~60 tab stops. | Compact list input for minutes ("0, 30") with validation; chips for weekday/month/hour only; sticky dialog footer. |
| F12 | P2 | 5, 9 | `Chips` + `withValues` | The last ticked chip silently refuses to untick. | Inline hint "At least one day" on the attempt, announced. |
| F13 | P2 | 3 | `ScheduleRow.tsx` Switch | Writes at once with no undo or confirmation (e.g. turning off `backup`). | Toast with Undo, as the Dashboard's chantiers do. |
| F14 | P2 | 4 | `ScheduleEditor.tsx` `Dialog` | Centred modal editor covers the list; the app's row-detail pattern is a docked side panel (merge queue, right dock). Not a rule-one breach (Settings is not the chat), but out of family for the redesign. | Editor in the docked row panel; list stays live beside it. |
| F15 | P2 | 7 | `/schedules`, Settings | No bulk enable/disable; no keyboard path from a row to its editor. | Row selection + bulk on/off; Enter on a focused row opens it. |
| F16 | P2 | 10 | Advanced tab hint | One line of syntax help, no examples; croner refusal text passed through near-raw. | 3–4 example expressions as insertable chips; reword refusals per field. |
| F17 | P2 | 1 | `columns.tsx` Next `from: "sm"` | On a phone the next run is hidden; the row shows name and words only. Principle 4 (glanceable on a phone). | Fold Next into the row's second line on phone like Last run (`foldLabel`). |
| F18 | P3 | 4 | Group row | `ON 1` uppercase vs `[on]` tag vs `On` switch label. | One casing for the state word. |
| F19 | P3 | 4 | `SchedulesPage.stories.tsx` / fixture | One never-run cron: error row, Off group, Next and Last columns never rendered in Storybook. | Stories with on/off/error/never-run rows. |
| F20 | P3 | 5 | `NumberField` | Commits mid-typing, flashing wrong sentences and previews. | Commit on blur/Enter or debounce. |
| F21 | P3 | 2 | `describeSchedule` multi-expression | Capital letter after ";" in joined sentences. | Lowercase continuation or one sentence per line. |

Total: 21 findings (P0 0, P1 5, P2 12, P3 4).

## Run Notes

- Browser inspection done in headless WebKit (Chrome unavailable). Storybook `pointer-coarse` touch sizes (44px chips) are not triggered by WebKit emulation, so phone screenshots show desktop-sized chips; F11 holds either way (taller with 44px chips).
- `impeccable detect` not run, per assignment (Assessment B's scope). Snapshot persistence skipped (delegated read-only run).
- No `.impeccable/critique/ignore.md` found.

Questions skipped: delegated run
