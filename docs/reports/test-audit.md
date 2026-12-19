# Test audit: tests removed without losing coverage or mutant kills

What this audit removes, and the evidence that each removal costs neither coverage nor a killed mutant. The web side
(vitest in `web/` and `packages/`, the bun suites in `extension/` and `plugin-sdk/`) ships first. The Rust side follows
in its own pull request, which adds its section here.

## Rule

A test goes only when both of these hold:

- **Coverage:** every product line, statement, branch and function it covers stays covered by a kept test. This is
  checked per file, not as a total.
- **Mutants:** every mutant it kills is still killed by a kept test. Mutants are Stryker's for TypeScript and
  cargo-mutants' for Rust.

Tests that guard something no mutant reaches are kept whole: policy gates, packaging and asset checks, wire-format and
schema contracts, the `scripts/` gate tests, and concurrency behaviour (calls run one at a time, deduplicated or
single-flight). Neither Stryker nor cargo-mutants mutates a serialization or a `??=` into a form that only concurrent
calls expose. The rule also left these areas alone:

- `web/src/features/chat/`, which another task is changing;
- `crates/ecluse`, which is moving to its own repository;
- `crates/overlord/src/merge`;
- the reviewer pool, which is being deleted.

## Web

### Method

1. **Per-test coverage.** A Stryker 10.1.1 dry run with `perTest` coverage recorded, for each of the 3273 vitest tests
   at the baseline, which mutants it covers. The bun suites got the same from a scripted per-test runner.
2. **Candidates.** Candidates were picked least-coverage-first.
3. **Kill check.** Stryker then ran on every mutant the candidates cover, before and after removal. Any removed test
   that was a killer of a mutant the removal lost was restored.
   - A first cut of 300 tests lost 1008 kills.
   - Restoring those killers left 117 tests with 0 kills lost.
4. **Coverage check.** Nine files whose removals still dropped a branch or statement in `vitest --coverage` were
   restored whole. The font-files existence check in `web/scripts/artifact-kit.test.ts` was also kept, because it
   guards an asset that no mutant reaches.
5. **Rebase onto main.** The removals were rebased onto `main` at `82c3e3379`. Only tests that still exist there
   unchanged are removed. Removals in files main changed are dropped:
   - `packages/core/src/settings/access.test.ts`;
   - `web/src/features/artifacts/ArtifactCite.test.ts` and `web/src/features/sessions/activity.test.tsx` (moved);
   - the files #341 (lenses replace the card tool) touched: `extension/overlord-card.test.ts` (deleted),
     `packages/core/src/chat/answers.test.ts`, `packages/core/src/chat/cardFrame.test.ts` (now `lenses/frame.test.ts`)
     and `packages/core/src/chat/fold.test.ts`.

### Results

| Suite | Tests before | Tests after | Mutants checked | Killed before | Killed after | Survived (after) |
|---|---|---|---|---|---|---|
| vitest (`web/`, `packages/`) | 3357 | 3269 | 2217 (covered by the candidates) | 1978 | 2010 | 155 |
| `extension/` (bun) | 105 | 86 | 1310 | 1106 | 1106 | 204 |
| `plugin-sdk/` (bun) | 38 | 34 | 407 | 322 | 322 | 85 |

- **Killed counts.** "Killed" includes Stryker's timeouts. The mutant columns were measured at the audit's base, with
  the removals before the rebase dropped some; dropping a removal can only keep a kill.
- **Vitest kills.** The vitest kill count rose by 32 because Stryker's results vary from run to run. No mutant went
  from killed to survived or uncovered.
- **Runtime.** `bun run test` in `web/` took 51.1 s on main and 48.1 s after, with a host load average of about 33.
  That difference is within run-to-run noise. The bun suites run in under a second either way.
- **Coverage.** `bun run coverage` was compared per file between main and this branch.
  - Covered lines are the same in total: 26314.
  - On the rebased head, one file reads lower in the full run: statements and branches of
    `web/src/routes/_authed/schedules.tsx`. Its tests (`src/routes`, `src/features/shell`, `src/features/schedules`)
    give the same 31 statements and 19 branches on main and on this branch, three runs each; only the full run differs.
  - Before the rebase, two other files read lower the same way: branches in `web/src/components/molecules/Banner.tsx`,
    and statements and branches in `web/src/features/chat/StateChip.tsx`.
  - Neither is covered by any changed test file. Run on their own, the test directories that render them give the same
    numbers on main and on this branch.
  - `Banner.tsx` also moves between two runs of main (23 then 19 branches).
  - I added a temporary trace to the `idle` branch of `StateChip`. A full unit run of main never reached it, even
    though another full main coverage run had counted it covered.
  - Both files depend on timing (a session that is slow to answer) and are not attributable to a removal.
- **Bun suites.** `bun test --coverage` (lcov) shows no file worse:
  - `extension/`: 706 of 717 lines and 80 functions, the same before and after;
  - `plugin-sdk/`: 454 of 544 lines and 80 functions, the same before and after.

### Why each test went

Every removed test duplicated coverage and kills that kept tests already provide. In most cases it is a narrower case
of a sibling test in the same file: the same function with an input the sibling also exercises, a wire-shape echo the
contract test already pins, or a second assertion on a branch an integration test drives.

The removed tests, by file:

- `extension/lib/overlord.test.ts`: "a reply of %s is no JSON object"; "sends no stdin when there is none"
- `extension/overlord-ask.test.ts`: "%s gets the shadowed `ask` too, and the status command"; "keeps the form through `overlord ask raise` and returns at once, naming the answer's marker"; "a form overlordd refuses is not shown, and says why"
- `extension/overlord-clean.test.ts`: "leaves a result alone when nothing in it was cleaned"; "leaves every result untouched and posts nothing while cleaning is inactive"; "lets a result pass untouched only when overlordd said cleaning is inactive"
- `extension/overlord-merge-guard.test.ts`: "a call already running when the refusal came does not clear it, and the turn's end does"
- `extension/overlord-peers.test.ts`: "is refused mid-turn, so overlordd's new_session never aborts a running turn"
- `extension/overlord-processes.test.ts`: "an answer without a trailing newline still counts"; "aborted, the runner still answers: its answer stands"
- `extension/overlord-ticket-card.test.ts`: "%s gets the status command and no tool"; "returns at once, saying what was shown"
- `packages/api/src/auth.test.ts`: "starts at the platform's overlordd, carrying the in-app redirect encoded"
- `packages/api/src/contract.test.ts`: "take a compaction as the agent answers it, its file details included"; "take an open answer carrying more than it names, whatever the type of the rest"; "takes an assembly's pieces, each source tagged by its kind, overlord's own marked generated"; "takes a role's stack, a missing part tagged as such, and its generated texts in reading order"; "takes a rule with its place, and a write whose rebrief failed, named"
- `packages/api/src/terminal/terminal.test.ts`: "opens the workspace's home when no place is named"
- `packages/api/src/todos.test.ts`: "names the page size a caller asks for, so a page is what the caller wants and no more"
- `packages/api/src/vault.test.ts`: "reads the nodes and the open grants"
- `packages/core/src/approvals/outcomes.test.ts`: "tells nothing on the first read, whatever was answered before the page loaded"
- `packages/core/src/artifacts/lavishProtocol.test.ts`: "reads a form's queued prompt, the send request and the bridge's reports"
- `packages/core/src/auth/hooks.test.ts`: "trusts a no-session answer on hand instead of asking again"
- `packages/core/src/chantiers/weekly.test.ts`: "runs from the Thursday after a Wednesday to the next Wednesday, that Wednesday included"; "steps a week back or forward per offset, across the new year"; "takes the latest year where the day is not in the future"
- `packages/core/src/chat/chips.test.ts`: "gives a file's path"
- `packages/core/src/chat/cite.test.ts`: "is the message alone without citations"; "tells the two kinds of source apart"
- `packages/core/src/chat/delivery.test.ts`: "keeps a chosen Stop & send while the turn runs, and lets it go once the turn does"; "names every destination in words, in the under-line and in its short form"
- `packages/core/src/chat/highlight.test.ts`: "steps down and up"; "stays on the one row of a list of one"
- `packages/core/src/chat/images.test.ts`: "refuses an image too large on its own"
- `packages/core/src/chat/navigator/entries.test.ts`: "opens a section at the user's every message, the session's first words before them under Start"; "waits for a streaming message to be persisted before asking for its title"
- `packages/core/src/chat/stickToBottom.test.ts`: "keeps following through any scroll away from the end the user did not make"; "keeps following when rows collapse and the browser clamps the view up to the new end"; "does not resume on a clamp or a nudge up while stopped"; "stays stopped on a scroll down that does not reach the end"; "keeps following on a scroll event that moved down without reaching the end"
- `packages/core/src/chat/tasks.test.ts`: "leaves a near miss as text"
- `packages/core/src/files/highlight/languages.test.ts`: "knows every language by its own id"; "is one empty line for an empty file"
- `packages/core/src/files/paths.test.ts`: "strips the punctuation prose wraps a path in, keeping its :line"
- `packages/core/src/imageViewer/gestures.test.ts`: "keeps the point under the finger where it is"
- `packages/core/src/inbox/glance.test.ts`: "counts what needs the owner, what asks them and what failed, from the server's counts"
- `packages/core/src/models.test.ts`: "keeps a level only in the id"
- `packages/core/src/notify/words.test.ts`: "splits a bulk label at its first clause"
- `packages/core/src/plugins/marketplaceToken.test.ts`: "name a secret by scope and name, and no secret as no token"
- `packages/core/src/processes/queue.test.ts`: "counts nothing in an empty queue"
- `packages/core/src/reading/reading.test.ts`: "keeps Geist for a stored choice that names no face, and Mono for a new reader"; "keeps a stored Tight spacing, Normal staying the default and an unknown spacing falling back to it"; "reads an older stored choice with no navigator as the navigator off"; "reads an older stored choice with no code field as scrolling code"; "keeps the XS text size and the Fluid width, and every older size and width"; "ignores the Prompt size an older version stored"; "keeps a stored interface text size apart from the chat's, M for an older choice or an unknown size"; "proposes the next message unless a stored choice turned it off"
- `packages/core/src/redirect.test.ts`: "keeps a path on the origin, its search and hash included"
- `packages/core/src/sessions/attention.test.ts`: "calls a stopped session destructive, whatever else the ticket says"; "keeps a down or stuck ticket louder than its pending ask"
- `packages/core/src/sessions/links.test.ts`: "is failed as soon as one check failed, whatever else passed or runs"; "is the part after the owner, the whole string without one"
- `packages/core/src/sessions/status.test.ts`: "is done once closed, whatever its session does"; "reads each session's current ticket as its oldest open one"
- `packages/core/src/sessions/summarySplit.test.ts`: "keeps the summary's floor in a panel too short to hold both"; "stops at either end instead of passing it"
- `packages/core/src/settings/marketplaces.test.ts`: "matches omp's marketplace name exactly, never the repository or another spelling of it"
- `packages/core/src/settings/plugins.test.ts`: "asks nothing of omp for a dev folder"
- `packages/core/src/settings/prose.test.ts`: "leaves a lone backtick as prose"
- `packages/core/src/settings/sections.test.ts`: "reads an old section id as the section it went to"
- `packages/core/src/shell/railWidth.test.ts`: "holds a drag past either bound at that bound"; "falls back to the default when nothing usable is stored"
- `packages/core/src/theme/themeTokens.test.ts`: "holds the value tokens.css declares for every token, light under :root and dark under .dark"
- `packages/core/src/theme/themeYaml.test.ts`: "ships blue, monochrome, soft-green, colors and warm, each resolvable by id"
- `packages/core/src/time.test.ts`: "writes a span in its largest unit, in English"; "the time units are the milliseconds every caller declared before"
- `packages/core/src/tokens/css.test.ts`: "derives the motion custom properties from the Motion units"; "scales the radii from the base radius"; "swaps the palette under .dark and keeps the touch override in a media query"
- `packages/core/src/update/reload.test.ts`: "reloads a manual upgrade at once, even on a busy page: its drafts are carried over"; "reloads again for a later build than the one the tab last reloaded onto"
- `packages/core/src/usage/forecast.test.ts`: "reads as the weekday, capitalised, and the time of the viewer's clock"
- `packages/core/src/usage/forecastReading.test.ts`: "lists the stops in order: the lockout's edges and the refills"
- `plugin-sdk/src/connect.test.ts`: "connect resolves the init frame and forwards requests to the kit"
- `plugin-sdk/src/grants.test.ts`: "lets the implicit workspace read through with no grant"; "lets a granted operation through and refuses an ungranted one with a typed error"; "accepts an https page of a granted origin, whatever the case of its host"
- `web/scripts/artifact-theme.test.ts`: "outranks any daisyUI theme the page picks: doubled :root, and the same under every [data-theme]"; "gives accent a fill of its own, not primary's"; "gives the page root the card colours, for a page that styles nothing"
- `web/src/env.test.ts`: "rejects a VITE_OVERLORD_API that is not a URL"; "takes a VITE_OVERLORD_API that is a URL"; "takes a build mode of its own, as `vite build --mode analyze` sets"
- `web/src/features/reading/osText.test.ts`: "is 1 with no CSS object at all"
- `web/src/features/sessions/sessions.test.tsx`: "builds a session link's href with its workspace, as a middle or modified click opens it"
- `web/src/features/sessions/ticketPanel.test.tsx`: "maps confidence to points: wider the lower it is"
- `web/src/features/settings/rasterize.test.ts`: "refuses a type it cannot redraw"; "is the blob's bytes as base64, without the data URL's head"
- `web/src/lib/clamp.test.ts`: "lets the upper bound win when the bounds cross"
- `web/src/lib/copy.test.ts`: "rejects, rather than throwing, on a page with no clipboard (not a secure context)"
- `web/src/lib/listeners.test.ts`: "keeps each store's listeners apart"

### Surviving mutants that show real gaps

These mutants survived before the audit and still survive after it. No test was added for them. The files with the
most:

- **`extension/overlord-processes.ts` (46), `extension/overlord-clean.ts` (36):**
  - Error-message strings and early returns that no test asserts.
  - In `overlord-processes.ts`, the queue-wait text and the timeout branches.
- **`plugin-sdk/src/grants.ts` (51) and `plugin-sdk/src/errors.ts` (19):**
  - The grant-expiry arithmetic and the refusal messages are never checked word for word.
- **`packages/core/src/usage/forecastReading.ts` (14):**
  - The refill-ordering and empty-forecast branches.
- **`packages/core/src/settings/mcpServers.ts` (9) and `sections.ts` (8):**
  - The command-line join of a server's arguments.
  - The section sort.

### Not measured

- **Global mutation baseline.** Stryker over all 58725 web mutants for every test was not run; each run takes hours.
  Only the mutants the removed tests cover were measured. Removing a test can only change those.
- **Mutation base.** The mutation runs used the pre-rebase base `79305a5a6`. The rebase dropped every removal whose
  test changed on main.
- **Concurrency guards.** No mutant of either tool reaches them, so a scoped mutation run cannot show their tests are
  needed. Review found three such tests in the first cut, and they are restored:
  - "two gates fired together run one after the other" in `extension/overlord-merge-guard.test.ts`;
  - the same test in `extension/overlord-processes.test.ts`;
  - "asks overlordd once for results that arrive together" in `extension/overlord-clean.test.ts`.

  Each now fails under the mutation that removes its guard:
  - `return gate(event, ctx)` in place of the `chain` in both gates;
  - `checking = ` in place of `checking ??= ` in `overlord-clean.ts`.

  No other removed test runs calls concurrently.
