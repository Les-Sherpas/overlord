# Delegate to omp

Overlord runs its sessions on omp. Anything omp already does (skills, MCP servers and their OAuth/tokens, credentials, sessions and resume, browser relay, natives, models, memory, jobs, settings, upgrades of omp itself, and anything else) Overlord delegates to omp instead of re-implementing it: no parallel store, copy, helper or second code path. Overlord keeps a layer only where omp cannot do the thing (multi-session orchestration, per-role allowances, the panel UI), and states in the PR what omp lacks. A missing small capability in omp is proposed to the main session as an omp-side change, not worked around in Overlord. The owner, 2026-12-08: "if OMP can do it instead of overlord, overlord MUST delegate it to OMP".

No feature is added to Overlord before checking that omp does not already implement it and that it cannot be delegated to omp; the PR says what was checked.

# Typed communication between tools

No communication between any tools (omp <-> Overlord, vigie <-> Overlord, and any other pair) is unchecked, untyped or relies on any kind of brittle free-text parsing: no regex over human-readable output, no scraping of a command's text reply, a log line or a rendered message. Communication between tools MUST be deterministic, reliable and reproducible: a typed protocol both sides check (RPC, a schema, generated types), whose failures are typed errors. A tool that offers no typed channel for what Overlord needs gets one proposed on its side, as for omp above, instead of Overlord parsing its text.

# Augment forked tools, never modify them

omp, lavish and every other forked tool integrated into Overlord are augmented, not modified (open-closed principle), so updates from the original tools stay easy to take. A feature that an extension, plugin, hook, setting, RPC or any other augmentation point can carry is built there, never by editing the tool's code. The fork's own code is touched only when no such point can carry the feature, with the smallest additive change, and the PR says why no augmentation point sufficed.

# Web layering

`web/` is the React SPA; the data and logic layers live in `packages/` so a native client can reuse them.

- `packages/api` (`@overlord/api`): everything that talks to overlordd. Generated hey-api client (`bun run gen`, git-ignored), zod schemas, query/mutation hooks and keys, event-stream transport and cache sync. The platform (base URL, CSRF cookie, event streams, visibility, passkeys) arrives through `configureApi(platform, queryClient)`; `web/src/platform.ts` is the web implementation.
- `packages/core` (`@overlord/core`): everything that decides: reducers, selectors, formatting, sorting/filtering, stream folds, design tokens as data, headless hooks (state + actions returning view-model data, no JSX). May import `@overlord/api`, never the reverse.
- `web/src`: views only: JSX, Tailwind class names, router, DOM, browser APIs (storage, focus, scroll, toasts, motion). A view calls a hook and renders; logic a second client would need moves down.
- `packages/*` never import `react-dom`, the router, Tailwind or UI libraries, `web/`, or use DOM/Node globals (`window`, `document`, `localStorage`, `EventSource`, `process`...). `packages/biome.jsonc` (`noRestrictedImports`, `noRestrictedGlobals`) and the DOM-free `packages/tsconfig.base.json` enforce it: `bun run check` (root), `bun run lint` and `bun run typecheck` (`web/`) fail on a violation.
- Settings: no yellow or red text, icon or dot to inform. Information is neutral text, obvious text is deleted, and a tone appears only in `web/src/features/settings/Callout.tsx`, for something really important: data loss, an irreversible change, a feature stopped, a fault to fix now (DESIGN.md, "Rules for every screen", which names the owner's two exceptions: an MCP server's status dot, Remove as a red trash icon).
- Side panels: every right-side panel, drawer or detail view (a todo, a ticket, a file, an artifact, anything opened beside a list) is a tab of the right dock (`web/src/features/dock`): a list page hands its open row to `ItemSlot` and the dock draws one tab per item. Never a column, drawer or close button of its own; a modal dialog for a confirmation or a short form is not a side panel. `web/src/features/dock/sidePanelGuard.test.ts` fails the gate on a violation: fix the panel, never the guard's allowlist.
- Destination of a feature module: `packages/{api,core}/src/<feature>/<name>.ts`, imported as `@overlord/{api,core}/<feature>/<name>` (no barrels). Tests are unit tests next to the module; packages run under Node, counted in web's coverage.

# Tests

Unit tests are the only tests allowed, for now. Do not add an integration, end-to-end, golden, snapshot-against-a-file,
benchmark or browser test, and do not add a test that runs the built `overlord`.

A unit test exercises one function or module in-process:

- no spawned process: no `overlord` binary, no `git`, `sh`, `npm`, browser or stub script run as a program. Code that
  runs a program takes an `Exec` (`overlord_core::exec`); the test passes a scripted one.
- no network and no server, loopback included: no `TcpListener`, Unix socket, `Bun.serve` or real `fetch`. An HTTP peer
  is an in-process route on the test's network: `env.http_routes().serve(origin, HttpRoute::from_fn(…))`
  (`overlord_core::http`), `overlord_testkit::fake_vigie::FakeVigie::start(&env)`, or an axum router through
  `crate::tests::in_process::InProcessServer`. A test `World`'s network is sealed: a request to an origin it does not
  route fails with `a test must not <METHOD> to <origin>`, never reaching a socket.
- in-memory SQLite (`testdb()`), temp files and a fake clock are fine.
- web/ tests run in jsdom, packages/ tests under Node, both against `packages/api/src/testing/fakeOverlordd.ts`;
  extension/ and scripts/ tests inject their `fetch`.

## Coverage

Line coverage stays about 90%, between 85% and 95%, at all times, on each side (Rust workspace, web (`web/src` and
`packages/*`), `extension/`) and all three together. 85% is the floor `just test` (Rust, extension) and `just web-gate` (web) enforce
in CI. A change that adds code adds the unit tests that cover it; a test pins behaviour a caller sees, never wiring or a
tautology. Above 95% is no reason to delete tests: say so in the pull request.

- `just coverage`: every side's table (Rust per crate and per `overlord` module, web per directory, extension per file),
  then the three sides together; non-zero under the floor. HTML in `target/llvm-cov/html` and `web/coverage`.
- `just test`: the Rust unit tests under nextest and llvm-cov, the extension and scripts bun tests; the Rust and
  extension floors.
- `just web-gate`: web's lint, typecheck and unit tests with coverage; the web floor.

Counted: product code only. Left out: test modules (`src/tests/`, inline `#[cfg(test)] mod tests`), `overlord-testkit`,
the two `main.rs` entry points, web's generated client, stories and `main.tsx`.

# Test data, screenshots and fixtures are synthetic

Every screenshot, recording, fixture, seed and session excerpt committed to the tree is made from invented data: the
fake overlordd (`packages/api/src/testing/fakeOverlordd.ts`), a seed or a generator, with invented names, ids, hosts and
messages. Never a capture of a live panel, a real session, a real inbox or calendar, a real contact, a real host name, a
Slack or WhatsApp id: "anonymised" real data is real data.

Each image, video, audio file or PDF, each file under a `fixtures`/`testdata`/`seeds` directory, each `*fixture*` file
and each `.jsonl`/`.har`/`.eml` a change adds or edits carries a marker beside it, `<file>.synthetic`, whose text says
how it was made ("Captured from the fake overlordd seeded by web/e2e/fake/seeds/volume.ts; every name is invented").
Hand-drawn product assets under `web/public/`, `web/src/assets/` and `packaging/macos/app/` need none. A marker is a
statement a reviewer checks: never add one to a file you did not generate.

The `leaks` job of `.github/workflows/pr.yml` fails a pull request on an unmarked file (`scripts/synthetic-data.ts`) and
on a secret in any of its commits (gitleaks, `.gitleaks.toml`, whose allowlist names exact fake values, never paths).
`just leaks` runs both locally.

# CI

CI runs on GitHub Actions (`.github/workflows/`): `pr.yml` gates every pull request (`pr / rust`, `pr / web`,
`pr / leaks`, `pr / macos`), `main.yml` gates main (`main / rust`, `main / web`, `main / macos`), and `release.yml`
cuts a release from main and ships it (`release / please`, then `release / macos`, `release / deb` -> `release / apt`,
`release / tap`). A pull request whose every changed file matches one gate's paths skips that gate (the `changes` job
computes them from the diff); `pr / macos`, the release packaging's dry run, is informational (`merge.ignored-checks`
ignores it by default).

A step that runs repository or third-party code (install, build, test, release-please) never holds the GitHub App's key
(`gh_app_id`, `gh_app_pem`). Only a mint step holds it: it runs nothing but a copy of `scripts/gh-app-token.ts` checked
against the sha256 the step pins, in an `env -i` environment, and writes a 1 h token naming its repositories and its
permissions (`--repo`, `--permission contents=read`, the least the consumer needs) to `$GITHUB_WORKSPACE/.ci-tokens/`;
the consumer takes it with `scripts/ci/ci-token.sh`, which deletes the file. The script refuses a token without
repositories or permissions, and any write permission on a `pull_request` event. `scripts/gh-app-token.test.ts` fails
the gate when a step holds the key otherwise or pins a stale hash: after editing the script, update every pin it names.

GitHub withholds secrets from a fork pull request's own runs, so the workflow-side boundary is narrower than a
self-hosted one's, and `scripts/gha-trust.ts` holds every workflow to it (`scripts/gha-trust.test.ts` fails the gate on
a break): no job a pull request can run (its `if` does not name `github.event_name`) references a secret or an App
token; every third-party `uses:` is pinned to a full commit SHA and every container image to a digest; a step that
mints a token runs the checked copy of the minter, sha256-checked, under `env -i`. A step that takes a write token
after a build ran third-party code in its workspace runs only checked copies, never a workspace file: the deb's upload
runs `scripts/gh-release-asset.ts` the way a mint step runs the minter, and `scripts/gh-release-asset.test.ts` checks
its pin.

Never approve a fork PR whose diff touches `.github/workflows/`: read it, push it to an internal branch and close the
fork PR. (GitHub withholds secrets from the fork's own runs, but an approved fork's workflow edits run on the merge
commit with the repository's secrets.)
