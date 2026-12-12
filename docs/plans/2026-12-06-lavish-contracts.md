# Lavish contract tests, the design lint and the design eval Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** A pin bump of lavish-axi is judged by recipes: `just lavish-contract [version]` starts any version through overlordd's own runtime and names every call of the adapter's table that version no longer answers, `just lavish-upgrade-check <version>` adds the design lint, `just lavish-record` re-records the fixtures from a temporary install of the pin, and `scripts/lavish-eval/` lints artifacts against the design block's rules and generates a corpus of them from a model.

**Architecture:** `Lavish` and `Tools` learn to run a named version (`Lavish::at_version`, `Tools::of_at`), so a candidate needs no change to the pin. A recipe installs the version into a temporary root (the pin through `overlord doctor --host --fix`, any other version through `scripts/lavish-install.ts`) and hands the root to an ignored integration test (`lavish_live`), which drives the real runtime, service and proxy and prints one `ok`/`FAILED`/`skipped` line per surface of the adapter's table. The lint is TypeScript for bun (`scripts/lavish-eval/`): static rules read with Bun's `HTMLRewriter`, the overflow rule measured in web's Playwright chromium with lavish's own packaged Tailwind and daisyUI answering the page's CDN links, so it needs no network. The generator makes one OpenRouter call per prompt with `overlord lavish design` and the playbooks as the system text.

**Tech Stack:** Rust (tokio, axum, nextest ignored tests), bun + TypeScript (`HTMLRewriter`, `bun test`, biome, tsc), Playwright (web's copy), just, npm.

**Spec:** `docs/specs/2026-12-06-lavish-native.md` (§8 "Contract tests and the design eval", §7 "The adapter", §1 "Bumping the pin"; PR 6 of §10). Depends on PR 2 (`docs/plans/2026-12-06-lavish-runtime.md`: `lavish::{adapter, runtime, service, tools}`, `scripts/lavish-record.sh`, the recorded fixtures), PR 4 and PR 3 under it (`web/src/features/artifacts/lavishProtocol.ts`, `web/scripts/artifact-kit.ts`) and PR 5 (`docs/plans/2026-12-06-lavish-wrapper.md`: `packaging/lavish/design-block.md`, `overlord lavish design` and `playbook`). README's bump steps 1 and 2 are PR 7's (`docs/plans/2026-12-06-lavish-archive.md`, Task 5); this PR appends steps 3 and 4.

## Global Constraints

- The live test is an ignored integration test, gated like `test-omp`: `OVERLORD_REQUIRE_LAVISH=1`, run with `--run-ignored only`. Without the install it skips; under `OVERLORD_REQUIRE_LAVISH=1` it fails.
- `just lavish-contract [version]`: the version defaults to the pin; it is installed into a temporary root; it starts through the real `Lavish`, publishes a fixture artifact, frames it, fetches every proxied path, checks the rewrite, checks `sdk.js` still holds every message type the adapter (`SDK_MESSAGES_USED`) and the viewer (`lavishProtocol.ts`) use, runs `design`, `playbook input` and `export`, ends the artifact and stops the server.
- A version other than the pin is installed without touching `packaging/`: a temporary lockfile generated with npm, installed with `npm ci --omit=dev --ignore-scripts --no-audit --no-fund`, as the doctor installs the pin.
- `just lavish-upgrade-check <version>`: the live contract and the design lint against that version, the pin unchanged; its output names each failing surface of §7's table.
- `just lavish-record` installs the pin into a temporary root with `overlord doctor --host --fix --tool lavish-axi` (`OVERLORD_ROOT` the temporary root), runs `scripts/lavish-record.sh`, and removes the root.
- The design eval lives in `scripts/lavish-eval/` (TypeScript, bun, `bun test`, the repository's biome and tsc gates): `prompts.json` (20 prompts across the playbooks and Overlord's content), `generate.ts` (one OpenRouter call per prompt, `OPENROUTER_API_KEY`, model a parameter; system text `overlord lavish design` plus the matching `overlord lavish playbook <id>`; writes `corpus/<id>.html`), `lint.ts`, `bad/` (each sample fails exactly one rule), a committed corpus.
- The lint's rules: hex, `rgb()`, `hsl()` and named colours; `font-family`, font `<link>`s and `@import`s; gradients; emoji; a `data-theme` other than `overlord`; a form without `data-lavish-question` or without `window.lavish.queuePrompt`; the whiteboard opt-in (a Mermaid `.mermaid` container, `PR 5`'s correction); horizontal overflow at 390, 900 and 1440 px with the theme injected.
- `just lavish-design-eval [model]` generates and lints; `just lavish-lint` needs no key; `just lavish-upgrade-check` runs `lavish-lint`.
- Every line that knows a lavish route, header, environment variable, injected tag or message type stays in `adapter.rs` and `lavishProtocol.ts`; the live test names them only through `adapter::` constants and parsers, plus the surfaces' own labels.
- Nothing under `packaging/` is read or written by a candidate install. `~/.lavish-axi` and port 4387 are never touched. No recipe uses `npx -y`.
- Commits: one per task, conventional-commit subjects. The PR is green on `just check`, `RS_TEST_BUDGET=180 just test` and `just web-gate` (this PR changes no web file), plus `just lavish-contract` and `just lavish-lint`.

## File map

| File | Responsibility |
|---|---|
| `crates/overlord/src/lavish/tools.rs` | `Tools::of_at`: the tools for a named version; `of`/`of_in` unchanged in behaviour |
| `crates/overlord/src/lavish/runtime.rs` | `Lavish::at_version`: the version `ensure` starts and waits for |
| `crates/overlord/tests/it/lavish_runtime.rs` | the seam's test |
| `scripts/lavish-install.ts` (+ `.test.ts`), `scripts/lavish-pin.ts` | install any version into a root; `lavish-pin.ts` exports `VERSION` and `NPM_ARGS` |
| `scripts/lavish-eval/types.ts`, `scan.ts`, `colour.ts`, `rules.ts` | the static rules |
| `scripts/lavish-eval/overflow.ts` | the overflow rule, the CDN answers, the theme injection |
| `scripts/lavish-eval/lint.ts` | the CLI: pages, verdicts, `bad/` expectations |
| `scripts/lavish-eval/generate.ts`, `prompts.json` | the generator and its 20 prompts |
| `scripts/lavish-eval/bad/*.html`, `good/*.html`, `corpus/` | the pages |
| `scripts/lavish-eval/*.test.ts` | the tests, with no key and (but `overflow.test.ts`) no browser |
| `crates/overlord/tests/it/lavish_live.rs`, `lavish_support/mod.rs`, `main.rs` | the live contract test |
| `justfile` | `_lavish-install`, `lavish-record`, `lavish-contract`, `lavish-upgrade-check`, `lavish-lint`, `lavish-design-eval`; `test`'s side group |
| `biome.jsonc` | `HTMLRewriter` joins the runtime globals |
| `README.md` | bump steps 3 and 4, the recipes' rows |

## Facts read from the code that the tasks rely on

- `Lavish::ensure` builds its tools with `Tools::of(&env, exec)` and waits for `/health` at `pinned_version()` (`runtime.rs:369-374`, `:388-391`); `Tools::of_in` takes the folder and the version from the `npm lavish-axi` row (`tools.rs:57-70`). So today `Lavish` can start nothing but the pin, and a lavish at another version fails readiness with `lavish-axi X answered, pins.lock says Y` (`adapter.rs:111`).
- `overlord doctor --host --fix --tool lavish-axi` installs the lockfile embedded in the binary (`doctor/fix.rs:87-89`, `LAVISH_LOCK`), only when the row is off its pin, prints `fixed: lavish-axi <v> installed in <root>/tools/lavish-axi-<v>`, and exits `i32::from(!report.ok || failed)` (`cli/doctor.rs:97`): `report.ok` is false when any *hard* tool is missing or too old in that root, so the exit code is not a verdict on lavish. Verified: against a fresh `OVERLORD_ROOT` it installs in 3 s from a warm npm cache, and `node` and `npm` are found on `PATH` when the root's `bin/` lacks them.
- `lavish-axi@0.1.100` (the copy in `~/.npm/_npx`): after `POST /api/end` on its only session the server logs `shutting down: last open session ended with no live connections` and exits by itself with code 0 within a second (verified by hand on a throwaway state dir); its served `sdk.js` has no `fetch(`, `XMLHttpRequest`, `WebSocket`, `EventSource` or `sendBeacon`, and the one absolute path literal in `createArtifactSdk` (`dist/cli.mjs:5525-7320`) is `/whiteboard-frame`; `design` prints `cdn_urls:` with `tailwind`, `daisyui` and `daisyuiThemes` and `playbook_router`; `playbook <unknown>` exits 2; `export <file> --out <path>` prints `unresolved_local_assets: 0` and inlines `pic.svg` as `data:image/svg+xml`; `libraries` and `--help` exit 0.
- The CDN snippet `design` prints (jsdelivr's daisyUI 5.5.19 and Tailwind browser 4.2.4) is also packaged in the install: `dist/design/daisyui.css`, `daisyui-themes.css`, `tailwindcss-browser.js` (`cli.mjs:10281-10296`, served by lavish at `/design/:asset`). The packaged daisyUI banner says 5.5.18, one patch below the CDN's.
- `bun` 1.4.4 (the pin) has the global `HTMLRewriter`; `playwright@1.65.1` is `web/`'s, imported by `web/node_modules/playwright/index.mjs` (the root has none); chromium 1255 was already installed on this Mac. A prototype of every file below ran green in a scratch copy of the repository: `bun test scripts` 50 pass, `tsc --noEmit` clean, `biome ci scripts` exit 0 (warnings only: `noConsole`, `noSecrets`, `useArraySortCompare`, `useTopLevelRegex`, like `lavish-pin.ts`'s), `lint.ts` with the real install and a stub kit "all pages agree", `lavish-install.ts 0.1.100` with the real npm.
- `ApiDeps` is not `Clone` and `app(deps)` consumes it (`api_support::app`); `lavish_proxy.rs`'s rig works round that by building the router last. The live test builds two `ApiDeps` over one `Arc<Lavish>` (the capability store lives in the `Lavish`, the session and artifact rows in the shared db file).
- `.github/workflows/ci.yml`'s `rust` job runs `just check-light` (`bun run check`: biome and tsc over `scripts/`) and `just test`; its `web` job installs no chromium. `bun test scripts/` runs nowhere in CI today (`just evals-test` only).

---

### Task 0: Confirm the prerequisites exist

**Files:** none.

**Interfaces:**
- Consumes: the merged PRs 2, 3, 4 and 5 (or the branch built on them).
- Produces: nothing; a stop if a name below is absent.

- [x] **Step 1: Check the names this plan builds on**

Run:

```bash
grep -n 'pub fn of_in\|pub fn of(' crates/overlord/src/lavish/tools.rs
grep -n 'fn pinned_version\|pub fn with(\|pub fn ensure' crates/overlord/src/lavish/runtime.rs
grep -n 'SDK_MESSAGES_USED\|pub fn health\b\|pub fn health_of_any_version\|pub const ARTIFACT_CSP\|pub const SDK_TAG' crates/overlord/src/lavish/adapter.rs
grep -n 'pub fn lavish_deps\|pub fn ticket_tree' crates/overlord/tests/it/lavish_support/mod.rs
grep -c 'lavish:' web/src/features/artifacts/lavishProtocol.ts
grep -n 'export function kitCss\|export function fontFiles' web/scripts/artifact-kit.ts
grep -c '^### ' packaging/lavish/design-block.md
ls scripts/lavish-record.sh crates/overlord/tests/fixtures/lavish/*/sdk-message-types.json
```

Expected: every grep prints a match (the last two counts are not 0; `design-block.md` has the five recipe headings `Comparison cards`, `Table`, `Option form`, `Diagram`, `Code block` among them). If one is missing, a neighbouring PR is not merged or renamed it: stop and ask Main.

---

### Task 1: Run a named lavish version

**Files:**
- Modify: `crates/overlord/src/lavish/tools.rs:30-91` (the head of `impl Tools`) and its `mod tests`
- Modify: `crates/overlord/src/lavish/runtime.rs` (`Lavish` struct, `with`, `ensure`)
- Test: `crates/overlord/src/lavish/tools.rs` (`mod tests`), `crates/overlord/tests/it/lavish_runtime.rs`

**Interfaces:**
- Consumes: `tool_pins::get(Kind::Npm, "lavish-axi")` (the program's path inside an install comes from the row's `bin=`; only the version in the folder name changes).
- Produces: `Tools::of_at(env: &Env, exec: &dyn Exec, version: &str) -> Result<Tools, Error>` (state `<state>/lavish`, like `of`); `Lavish::at_version(self, version: &str) -> Lavish` (the version `ensure` installs-from, starts and waits for; the pin when never called). `Tools::of` and `Tools::of_in` keep their signatures and meaning.

- [x] **Step 1: Write the failing tests**

In `crates/overlord/src/lavish/tools.rs`, inside `mod tests`, after `a_missing_node_a_node_below_the_floor_and_a_missing_install_are_refused_with_the_fix`:

```rust
    #[test]
    fn a_named_version_is_looked_for_under_its_own_folder() {
        let homebrew = tempfile::tempdir().unwrap();
        let (dir, env) = world(Some(homebrew.path()), true);
        let missing = Tools::of_at(&env, &node_says("v26.13.1"), "9.9.9")
            .unwrap_err()
            .to_string();
        assert!(
            missing.contains("lavish-axi 9.9.9 is not installed")
                && missing.contains("overlord doctor --host --fix"),
            "{missing}"
        );
        let file = dir
            .path()
            .join("root/tools/lavish-axi-9.9.9/node_modules/lavish-axi/dist/cli.mjs");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "").unwrap();
        let tools = Tools::of_at(&env, &node_says("v26.13.1"), "9.9.9").unwrap();
        assert_eq!(tools.cli, file);
        assert_eq!(tools.state_dir(), dir.path().join("state/lavish"));
    }
```

In `crates/overlord/tests/it/lavish_runtime.rs`, after the test `a_server_that_is_the_wrong_version_or_listens_beyond_loopback_is_killed_and_refused`:

```rust
#[tokio::test]
async fn a_runtime_at_another_version_starts_that_versions_cli_and_waits_for_that_version() {
    let it = install();
    let cli = it.world.root().join(
        "overlord-root/tools/lavish-axi-9.9.9/node_modules/lavish-axi/dist/cli.mjs",
    );
    std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
    std::fs::write(&cli, "").unwrap();
    // In this mode the fake answers 9.9.9, as a lavish-axi 9.9.9 would.
    let spawner = FakeSpawner::new(Mode::WrongVersion);
    let at = lavish(&it, &spawner, &FakeClock::new(T0)).at_version("9.9.9");
    let endpoint = at.ensure().await.unwrap();
    assert_eq!(
        spawner.specs.lock().unwrap()[0].args[0],
        cli.to_string_lossy()
    );
    assert_eq!(at.running(), Some(endpoint));
    at.shutdown().await;
    // The pinned runtime refuses the very same server.
    let refused = lavish(&it, &spawner, &FakeClock::new(T0))
        .ensure()
        .await
        .unwrap_err()
        .to_string();
    assert!(refused.contains("9.9.9") && refused.contains("0.1.100"), "{refused}");
}
```

- [x] **Step 2: Run them to verify they fail**

Run: `cargo nextest run --locked -p overlord -E 'test(a_named_version_is_looked_for) | test(a_runtime_at_another_version)'`
Expected: FAIL to compile: no function `of_at` on `Tools`, no method `at_version` on `Lavish`.

- [x] **Step 3: Write the implementation**

In `crates/overlord/src/lavish/tools.rs`, replace the head of `impl Tools` (lines 30-91: `impl Tools {` through the end of `of_in`) with:

```rust
impl Tools {
    /// The tools with lavish's state under `<state>/lavish`.
    pub fn of(env: &Env, exec: &dyn Exec) -> Result<Tools, Error> {
        let state = StateDir::resolve(env)?.path().join("lavish");
        Tools::build(env, exec, state, None)
    }

    /// [`Tools::of`] for lavish-axi `version` instead of the pinned one: what the contract tests of a candidate run
    /// (`Lavish::at_version`, `just lavish-upgrade-check`). The row still names the program inside the install.
    pub fn of_at(env: &Env, exec: &dyn Exec, version: &str) -> Result<Tools, Error> {
        let state = StateDir::resolve(env)?.path().join("lavish");
        Tools::build(env, exec, state, Some(version))
    }

    /// The tools with lavish's state in `state`.
    pub fn of_in(env: &Env, exec: &dyn Exec, state: PathBuf) -> Result<Tools, Error> {
        Tools::build(env, exec, state, None)
    }

    fn build(
        env: &Env,
        exec: &dyn Exec,
        state: PathBuf,
        version: Option<&str>,
    ) -> Result<Tools, Error> {
        let fix = "run `overlord doctor --host --fix`";
        let node = find_program(env, "node").ok_or_else(|| {
            Error::refused(format!(
                "node is in neither the runtime's bin/ nor on PATH: {fix}"
            ))
        })?;
        let said = exec.run(
            &Call::new([node.to_string_lossy().as_ref(), "--version"])
                .timeout(Duration::from_secs(5)),
        );
        let node_version = version_in(&format!("{}\n{}", said.out, said.err)).ok_or_else(|| {
            Error::refused(format!("{} printed no version: {fix}", node.display()))
        })?;
        if !at_least(&node_version, NODE_FLOOR) {
            return Err(Error::refused(format!(
                "node {node_version} is older than {NODE_FLOOR}, which lavish-axi needs: {fix}"
            )));
        }
        let pin = tool_pins::get(Kind::Npm, "lavish-axi")
            .ok_or_else(|| Error::internal("pins.lock has no lavish-axi row"))?;
        let version = version.unwrap_or(&pin.version);
        let root = overlord_root(env);
        let bin = pin.bins().into_iter().next().unwrap_or_default();
        let cli = root
            .join("tools")
            .join(format!("{}-{version}", pin.name))
            .join(bin);
        if !cli.is_file() {
            return Err(Error::refused(format!(
                "lavish-axi {version} is not installed: {fix}"
            )));
        }
        let node_dir = node.parent().map_or_else(PathBuf::new, Path::to_path_buf);
        let root_bin = root.join("bin");
        let mut parts = vec![node_dir.to_string_lossy().into_owned()];
        for entry in std::iter::once(root_bin.to_string_lossy().into_owned()).chain(
            env.get("PATH")
                .unwrap_or_default()
                .split(':')
                .map(str::to_owned),
        ) {
            if !entry.is_empty() && !parts.contains(&entry) {
                parts.push(entry);
            }
        }
        Ok(Tools {
            node,
            cli,
            state,
            home: env.get("HOME").unwrap_or_default().to_owned(),
            path: parts.join(":"),
        })
    }
```

(The body is the old `of_in`'s, with `version` read from the argument or the pin and `node`'s own version renamed `node_version`. Everything after it, `state_dir`, `argv`, `server_args`, `env`, `server_env`, is unchanged.)

In `crates/overlord/src/lavish/runtime.rs`:

1. In `pub struct Lavish`, after `timing: Timing,` add:

```rust
    /// The version `ensure` starts and waits for instead of the pin's (`at_version`).
    version: Option<String>,
```

2. In `Lavish::with`, in the struct literal after `timing,` add `version: None,`.

3. After `pub fn with(...) { ... }` add:

```rust
    /// This runtime for lavish-axi `version` instead of the pinned one: the contract tests of a candidate version
    /// (`just lavish-upgrade-check`) are its only caller. The install is looked for under that version's own folder.
    pub fn at_version(mut self, version: &str) -> Lavish {
        self.version = Some(version.to_owned());
        self
    }
```

4. In `ensure`, replace

```rust
        let tools = {
            let (env, exec) = (self.env.clone(), Arc::clone(&self.exec));
            tokio::task::spawn_blocking(move || Tools::of(&env, exec.as_ref()))
                .await
                .map_err(Error::internal)??
        };
```

with

```rust
        let version = self.version.clone().unwrap_or_else(pinned_version);
        let tools = {
            let (env, exec, version) = (self.env.clone(), Arc::clone(&self.exec), version.clone());
            tokio::task::spawn_blocking(move || Tools::of_at(&env, exec.as_ref(), &version))
                .await
                .map_err(Error::internal)??
        };
```

and replace `let pin = pinned_version();` (two lines above `let ready = tokio::select! {`) by nothing, and `self.await_ready(port, &pin)` by `self.await_ready(port, &version)`.

- [x] **Step 4: Run the tests to verify they pass**

Run: `cargo nextest run --locked -p overlord -E 'test(/lavish/)'`
Expected: PASS, the whole lavish suite (the pin's own path through `of_at` is `of`'s, so `the_first_need_starts_one_server...` is unchanged).

- [x] **Step 5: Commit**

```bash
git add crates/overlord/src/lavish/tools.rs crates/overlord/src/lavish/runtime.rs crates/overlord/tests/it/lavish_runtime.rs
git commit -m "feat(lavish): run a named version, for the contract tests of a candidate"
```

---

### Task 2: Install any version into a root

**Files:**
- Create: `scripts/lavish-install.ts`, `scripts/lavish-install.test.ts`
- Modify: `scripts/lavish-pin.ts:16-17` (two exports)
- Test: `scripts/lavish-install.test.ts`

**Interfaces:**
- Consumes: `findNpm(root, path)`, `lockProblem(lock, version)`, `PinError` from `scripts/lavish-pin.ts`.
- Produces: `install(o: { env, root, version }): Promise<string>` (the path of the installed `cli.mjs`; `<root>/tools/lavish-axi-<version>/node_modules/lavish-axi/dist/cli.mjs`, with `<root>/bin/lavish-axi` linked to it); `main(argv, env)`; `lavish-pin.ts` exports `VERSION: RegExp` and `NPM_ARGS: readonly string[]`.

- [x] **Step 1: Write the failing test** — `scripts/lavish-install.test.ts`:

````ts
// `bun test scripts/lavish-install.test.ts`: the candidate install with a fake npm that "resolves" package.json into a
// lockfile (`install --package-lock-only`) and lays out lavish-axi (`ci`), logging its arguments.
import { afterEach, describe, expect, test as it } from "bun:test";
import { chmod, mkdir, mkdtemp, readFile, readlink, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";
import { install } from "./lavish-install.ts";
import { PinError } from "./lavish-pin.ts";

const FAKE_NPM = `#!/usr/bin/env bun
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
appendFileSync(\`\${process.env.OVERLORD_ROOT}/npm-calls\`, process.argv.slice(2).join(" ") + "\\n");
const asked = JSON.parse(readFileSync("package.json", "utf8")).dependencies["lavish-axi"];
if (process.argv[2] === "install") {
  const integrity = process.env.FAKE_NPM_NO_INTEGRITY ? {} : { integrity: "sha512-x" };
  writeFileSync("package-lock.json", JSON.stringify({ lockfileVersion: 3, packages: { "": {}, "node_modules/lavish-axi": { version: asked, ...integrity } } }));
} else {
  mkdirSync("node_modules/lavish-axi/dist", { recursive: true });
  writeFileSync("node_modules/lavish-axi/dist/cli.mjs", "// cli");
}
`;

let dir = "";

afterEach(async () => {
  await rm(dir, { force: true, recursive: true });
});

async function scratch(): Promise<{ root: string; env: Record<string, string | undefined> }> {
  dir = await mkdtemp(join(tmpdir(), "lavish-install-"));
  await mkdir(join(dir, "bin"));
  await writeFile(join(dir, "bin/npm"), FAKE_NPM);
  await chmod(join(dir, "bin/npm"), 0o755);
  return {
    env: { ...process.env, FAKE_NPM_NO_INTEGRITY: undefined, OVERLORD_ROOT: dir },
    root: dir,
  };
}

describe("install", () => {
  it("locks, installs from the lock and links the program under tools/lavish-axi-<version>", async () => {
    const { root, env } = await scratch();
    const cli = await install({ env, root, version: "0.2.0" });
    expect(cli).toBe(join(root, "tools/lavish-axi-0.2.0/node_modules/lavish-axi/dist/cli.mjs"));
    expect(await readFile(cli, "utf8")).toBe("// cli");
    expect(await readlink(join(root, "bin/lavish-axi"))).toBe(
      "../tools/lavish-axi-0.2.0/node_modules/lavish-axi/dist/cli.mjs",
    );
    expect(await readFile(join(root, "npm-calls"), "utf8")).toBe(
      "install --package-lock-only --ignore-scripts --no-audit --no-fund\nci --omit=dev --ignore-scripts --no-audit --no-fund\n",
    );
  });
  it("keeps a version already there and only relinks", async () => {
    const { root, env } = await scratch();
    await install({ env, root, version: "0.2.0" });
    await install({ env, root, version: "0.2.0" });
    expect((await readFile(join(root, "npm-calls"), "utf8")).split("\n")).toHaveLength(3);
  });
  it("refuses a lockfile with a package that has no integrity, and leaves nothing installed", async () => {
    const { root, env } = await scratch();
    await expect(
      install({ env: { ...env, FAKE_NPM_NO_INTEGRITY: "1" }, root, version: "0.2.0" }),
    ).rejects.toThrow(PinError);
    await expect(readlink(join(root, "bin/lavish-axi"))).rejects.toThrow();
  });
  it("refuses what is no x.y.z", async () => {
    const { root, env } = await scratch();
    await expect(install({ env, root, version: "latest" })).rejects.toThrow("no x.y.z");
  });
});
````

- [x] **Step 2: Run it to verify it fails**

Run: `bun test scripts/lavish-install.test.ts`
Expected: FAIL: cannot find `./lavish-install.ts`.

- [x] **Step 3: Export the two constants and write the installer**

In `scripts/lavish-pin.ts`, replace lines 16-17

```ts
const VERSION = /^\d+\.\d+\.\d+$/u;
const NPM_ARGS = ["install", "--package-lock-only", "--ignore-scripts", "--no-audit", "--no-fund"];
```

with (`isolatedDeclarations` wants the explicit types, and biome breaks the longer line)

```ts
export const VERSION: RegExp = /^\d+\.\d+\.\d+$/u;
export const NPM_ARGS: readonly string[] = [
  "install",
  "--package-lock-only",
  "--ignore-scripts",
  "--no-audit",
  "--no-fund",
];
```

Create `scripts/lavish-install.ts`:

````ts
/**
 * `bun scripts/lavish-install.ts <x.y.z> <root>`: lavish-axi at any published version into `<root>/tools/lavish-axi-<version>/`
 * with `<root>/bin/lavish-axi` linked to it, the way `overlord doctor --host --fix` lays out the pin, but from a lockfile
 * npm generates now (the contract tests and the design lint of a candidate, `just lavish-upgrade-check`). Nothing under
 * packaging/ is read or written. The lockfile must be v3 and pin the version with an integrity on every package
 * (`lavish-pin.ts`'s check); `npm ci` then installs from it with scripts off, as the doctor does.
 */
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, renameSync, rmSync, symlinkSync } from "node:fs";
import { mkdtemp, readFile, writeFile } from "node:fs/promises";
import { homedir } from "node:os";
import { delimiter, dirname, join } from "node:path";
import process from "node:process";
import { findNpm, lockProblem, NPM_ARGS, PinError, VERSION } from "./lavish-pin.ts";

const CLI = "node_modules/lavish-axi/dist/cli.mjs";
const CI_ARGS = ["ci", "--omit=dev", "--ignore-scripts", "--no-audit", "--no-fund"];

export type Options = {
  readonly env: Readonly<Record<string, string | undefined>>;
  readonly root: string;
  readonly version: string;
};

function npm(binary: string, args: readonly string[], cwd: string, o: Options): void {
  const path = o.env["PATH"] ?? "";
  const ran = spawnSync(binary, args, {
    cwd,
    encoding: "utf8",
    env: { ...o.env, PATH: `${dirname(binary)}${delimiter}${path}` },
  });
  if (ran.error !== undefined || ran.status !== 0) {
    throw new PinError(`npm ${args[0]} failed: ${(ran.error?.message ?? ran.stderr).trim()}`);
  }
}

/** Installs lavish-axi `o.version` under `o.root`; the path of its `cli.mjs`. A version already there is kept. */
export async function install(o: Options): Promise<string> {
  if (!VERSION.test(o.version)) {
    throw new PinError(`'${o.version}' is no x.y.z`);
  }
  const tools = join(o.root, "tools");
  const dir = join(tools, `lavish-axi-${o.version}`);
  if (!existsSync(dir)) {
    const binary = findNpm(o.root, o.env["PATH"] ?? "");
    if (binary === undefined) {
      throw new PinError(
        `no npm in ${join(o.root, "bin")} or on PATH: run overlord doctor --host --fix`,
      );
    }
    mkdirSync(tools, { recursive: true });
    const work = await mkdtemp(join(tools, "overlord-tool-"));
    try {
      const manifest = {
        dependencies: { "lavish-axi": o.version },
        name: "overlord-lavish",
        private: true,
        version: "0.0.0",
      };
      await writeFile(join(work, "package.json"), `${JSON.stringify(manifest, null, 2)}\n`);
      npm(binary, NPM_ARGS, work, o);
      const problem = lockProblem(
        JSON.parse(await readFile(join(work, "package-lock.json"), "utf8")),
        o.version,
      );
      if (problem !== undefined) {
        throw new PinError(problem);
      }
      npm(binary, CI_ARGS, work, o);
      if (!existsSync(join(work, CLI))) {
        throw new PinError(`lavish-axi ${o.version} holds no ${CLI}`);
      }
      chmodSync(join(work, CLI), 0o755);
      renameSync(work, dir);
    } finally {
      rmSync(work, { force: true, recursive: true });
    }
  }
  mkdirSync(join(o.root, "bin"), { recursive: true });
  const link = join(o.root, "bin/lavish-axi");
  rmSync(link, { force: true });
  symlinkSync(`../tools/lavish-axi-${o.version}/${CLI}`, link);
  return join(dir, CLI);
}

export async function main(argv: readonly string[], env: Options["env"]): Promise<number> {
  try {
    const [version = "", root = join(env["HOME"] ?? homedir(), ".local/share/overlord")] = argv;
    console.log(await install({ env, root, version }));
    return 0;
  } catch (e) {
    if (e instanceof PinError) {
      console.error(`lavish-install: ${e.message}`);
      return 1;
    }
    throw e;
  }
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2), process.env));
}
````

- [x] **Step 4: Run the tests**

Run: `bun test scripts/lavish-install.test.ts scripts/lavish-pin.test.ts && bun run check`
Expected: PASS (both files; `lavish-pin.test.ts` is unchanged), biome and tsc clean.

- [x] **Step 5: Commit**

```bash
git add scripts/lavish-install.ts scripts/lavish-install.test.ts scripts/lavish-pin.ts
git commit -m "feat(lavish): install any lavish-axi version into a root from a fresh lockfile"
```

---

### Task 3: The static rules of the design lint

**Files:**
- Modify: `biome.jsonc:23` (`HTMLRewriter` joins the globals)
- Create: `scripts/lavish-eval/types.ts`, `scan.ts`, `colour.ts`, `rules.ts`
- Create: `scripts/lavish-eval/bad/{colour,emoji,font,form,gradient,overflow,theme,whiteboard}.html`, `scripts/lavish-eval/good/{option-form,comparison-table,diagram}.html`
- Test: `scripts/lavish-eval/rules.test.ts`

**Interfaces:**
- Consumes: `packaging/lavish/design-block.md` (its five ```` ```html ```` recipes, PR 5).
- Produces: `type Rule = "colour" | "emoji" | "font" | "form" | "gradient" | "overflow" | "theme" | "whiteboard"`, `type Finding = { rule: Rule; detail: string }`, `STATIC_RULES: readonly Rule[]` (all but `overflow`), `RULES: readonly Rule[]` (`types.ts`); `lintStatic(html: string): Promise<Finding[]>` (`rules.ts`); `colourLiterals(value: string): string[]` (`colour.ts`). A page of `bad/` is named after the one rule it fails.

- [x] **Step 1: Write the failing test** — `scripts/lavish-eval/rules.test.ts`:

````ts
import { describe, expect, test as it } from "bun:test";
import { readFile } from "node:fs/promises";
import { colourLiterals } from "./colour.ts";
import { lintStatic } from "./rules.ts";
import { type Rule, STATIC_RULES } from "./types.ts";

function page(name: string): Promise<string> {
  return readFile(new URL(name, import.meta.url), "utf8");
}
describe("good", () => {
  it("option form is clean", async () => {
    expect(await lintStatic(await page("good/option-form.html"))).toEqual([]);
  });
});
describe("colourLiterals", () => {
  it("reads literals", () => {
    expect(colourLiterals("1px solid red")).toEqual(["red"]);
    expect(colourLiterals("var(--color-base-content)")).toEqual([]);
    expect(colourLiterals("var(--color-x, #fff)")).toEqual(["#fff"]);
    expect(colourLiterals("color-mix(in oklab, var(--color-primary) 20%, transparent)")).toEqual(
      [],
    );
    expect(colourLiterals("url(#a)")).toEqual([]);
  });
});
function wrap(body: string, head = ""): string {
  return `<!doctype html><html data-theme="overlord"><head>${head}</head><body>${body}</body></html>`;
}

describe("what the rules leave alone", () => {
  it("allows semantic classes, theme variables, anchors, icons, Tailwind's own @import and text that names a colour", async () => {
    const page = wrap(
      `<a href="#plans" class="link link-primary text-base-content/70 bg-base-100">red tape &#39;n&#39; blue</a>
       <div class="font-mono rounded-box" style="border: 1px solid var(--color-base-300); background: color-mix(in oklab, var(--color-primary) 20%, transparent)">© → ✓</div>
       <svg viewBox="0 0 10 10"><path d="M0 0h10" fill="none" stroke="currentColor"/></svg>`,
      '<style type="text/tailwindcss">@import "tailwindcss"; .x { color: var(--color-primary); }</style>',
    );
    expect(await lintStatic(page)).toEqual([]);
  });
});

describe("what the rules catch beyond the obvious", () => {
  const caught: [Rule, string, string][] = [
    ["colour", "a Tailwind palette class", '<p class="hover:bg-red-500">x</p>'],
    ["colour", "an arbitrary colour class", '<p class="text-[#123456]">x</p>'],
    ["colour", "a named colour in a shorthand", '<p style="border: 1px solid tomato">x</p>'],
    ["colour", "an SVG paint", '<svg><rect fill="#fff"/></svg>'],
    [
      "colour",
      "a literal in a var() fallback",
      '<p style="color: var(--color-x, rgb(1 2 3))">x</p>',
    ],
    ["gradient", "a gradient class", '<p class="bg-linear-to-r">x</p>'],
    ["gradient", "an SVG gradient", "<svg><linearGradient id=g></linearGradient></svg>"],
    [
      "font",
      "a font link",
      '<link rel="stylesheet" href="https://fonts.googleapis.com/css2?family=Inter">',
    ],
    [
      "font",
      "a font import",
      '<style>@import url("https://fonts.bunny.net/css?family=inter");</style>',
    ],
    ["font", "an arbitrary font class", '<p class="font-[Inter]">x</p>'],
    ["emoji", "a flag", "<p>\u{1F1EB}\u{1F1F7}</p>"],
    ["emoji", "a text symbol made an emoji", "<p>\u26A0\uFE0F</p>"],
    [
      "whiteboard",
      "a mermaid module",
      '<script type="module">import mermaid from "https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs";</script>',
    ],
    ["whiteboard", "the opt-in attribute", "<div data-lavish-whiteboard></div>"],
    [
      "form",
      "one form without the attribute among others",
      '<form data-lavish-question="a" onsubmit="window.lavish.queuePrompt(1)"></form><form></form>',
    ],
    ["theme", "a nested theme", '<section data-theme="night">x</section>'],
  ];
  for (const [rule, what, body] of caught) {
    it(`${rule}: ${what}`, async () => {
      const found = await lintStatic(wrap(body));
      expect(found.map((f) => f.rule)).toContain(rule);
    });
  }
});

describe("bad", () => {
  for (const rule of STATIC_RULES) {
    it(`${rule} fails only ${rule}`, async () => {
      const found = await lintStatic(await page(`bad/${rule}.html`));
      expect(new Set(found.map((f) => f.rule))).toEqual(new Set([rule]));
    });
  }
  it("overflow sample is statically clean", async () => {
    expect(await lintStatic(await page("bad/overflow.html"))).toEqual([]);
  });
  it("recipes", async () => {
    const block = await readFile(
      new URL("../../packaging/lavish/design-block.md", import.meta.url),
      "utf8",
    );
    const snippets = [...block.matchAll(/```html\n(?<html>[\s\S]*?)```/gu)].map(
      (m) => m.groups?.["html"] ?? "",
    );
    expect(snippets.length).toBe(5);
    for (const s of snippets) {
      expect(
        await lintStatic(`<!doctype html><html data-theme="overlord"><body>${s}</body></html>`),
      ).toEqual([]);
    }
  });
});
````

- [x] **Step 2: Run it to verify it fails**

Run: `bun test scripts/lavish-eval/rules.test.ts`
Expected: FAIL: cannot find `./colour.ts`.

- [x] **Step 3: Let biome know `HTMLRewriter`**

In `biome.jsonc`, change the line

```jsonc
  "javascript": { "formatter": { "quoteStyle": "double" }, "globals": ["Bun"] },
```

to

```jsonc
  "javascript": { "formatter": { "quoteStyle": "double" }, "globals": ["Bun", "HTMLRewriter"] },
```

(its comment above already says the runtime's own global: both are Bun's.)

- [x] **Step 4: Write the rules**

`scripts/lavish-eval/types.ts`:

````ts
export type Rule =
  | "colour"
  | "emoji"
  | "font"
  | "form"
  | "gradient"
  | "overflow"
  | "theme"
  | "whiteboard";
export type Finding = { readonly rule: Rule; readonly detail: string };

/** The rules that read the page's text; `overflow` needs a browser. */
export const STATIC_RULES: readonly Rule[] = [
  "colour",
  "emoji",
  "font",
  "form",
  "gradient",
  "theme",
  "whiteboard",
];
export const RULES: readonly Rule[] = [...STATIC_RULES, "overflow"];
````

`scripts/lavish-eval/scan.ts`:

````ts
/** What an artifact's HTML holds that the lint rules read, collected with Bun's HTMLRewriter (no dependency). */

export type Attribute = { readonly tag: string; readonly name: string; readonly value: string };

export type Scan = {
  readonly attributes: Attribute[];
  /** One entry per `<form>`: whether it carries `data-lavish-question`. */
  readonly forms: boolean[];
  readonly scripts: string[];
  readonly sheets: string[];
};

const COMMENT = /\/\*[\s\S]*?\*\//gu;
const DECLARATION = /(?:^|[{;])\s*(?<property>[a-z-]+)\s*:\s*(?<value>[^;{}]*)/giu;
const WHITESPACE = /\s+/u;

export async function scan(html: string): Promise<Scan> {
  const found: Scan = { attributes: [], forms: [], scripts: [], sheets: [] };
  await new HTMLRewriter()
    .on("*", {
      element(el) {
        for (const [name, value] of el.attributes) {
          found.attributes.push({ name, tag: el.tagName.toLowerCase(), value });
        }
      },
    })
    .on("form", {
      element(el) {
        found.forms.push(el.hasAttribute("data-lavish-question"));
      },
    })
    .on("style", {
      element() {
        found.sheets.push("");
      },
      text(chunk) {
        found.sheets[found.sheets.length - 1] += chunk.text;
      },
    })
    .on("script", {
      element() {
        found.scripts.push("");
      },
      text(chunk) {
        found.scripts[found.scripts.length - 1] += chunk.text;
      },
    })
    .transform(new Response(html))
    .text();
  return found;
}

/** The `property: value` pairs of a stylesheet or of a `style` attribute. */
export function declarations(css: string): { readonly property: string; readonly value: string }[] {
  return [...css.replace(COMMENT, "").matchAll(DECLARATION)].map((m) => ({
    property: (m.groups?.["property"] ?? "").toLowerCase(),
    value: m.groups?.["value"] ?? "",
  }));
}

/** Every stylesheet text of the page: `<style>` elements and `style` attributes. */
export function cssTexts(page: Scan): string[] {
  return [...page.sheets, ...page.attributes.filter((a) => a.name === "style").map((a) => a.value)];
}

export function classTokens(page: Scan): string[] {
  return page.attributes
    .filter((a) => a.name === "class")
    .flatMap((a) => a.value.split(WHITESPACE))
    .filter((token) => token !== "");
}
````

`scripts/lavish-eval/colour.ts`:

````ts
/** The colour rule: no hex, `rgb()`, `hsl()` or named colour in a style, an SVG paint or a Tailwind utility. */

import { classTokens, cssTexts, declarations, type Scan } from "./scan.ts";
import type { Finding } from "./types.ts";

/** CSS's named colours; `transparent`, `currentcolor` and the global keywords are not colours of a palette. */
const NAMED_COLOURS = new Set(
  `aliceblue antiquewhite aqua aquamarine azure beige bisque black blanchedalmond blue blueviolet brown burlywood
  cadetblue chartreuse chocolate coral cornflowerblue cornsilk crimson cyan darkblue darkcyan darkgoldenrod darkgray
  darkgreen darkgrey darkkhaki darkmagenta darkolivegreen darkorange darkorchid darkred darksalmon darkseagreen
  darkslateblue darkslategray darkslategrey darkturquoise darkviolet deeppink deepskyblue dimgray dimgrey dodgerblue
  firebrick floralwhite forestgreen fuchsia gainsboro ghostwhite gold goldenrod gray green greenyellow grey honeydew
  hotpink indianred indigo ivory khaki lavender lavenderblush lawngreen lemonchiffon lightblue lightcoral lightcyan
  lightgoldenrodyellow lightgray lightgreen lightgrey lightpink lightsalmon lightseagreen lightskyblue lightslategray
  lightslategrey lightsteelblue lightyellow lime limegreen linen magenta maroon mediumaquamarine mediumblue
  mediumorchid mediumpurple mediumseagreen mediumslateblue mediumspringgreen mediumturquoise mediumvioletred
  midnightblue mintcream mistyrose moccasin navajowhite navy oldlace olive olivedrab orange orangered orchid
  palegoldenrod palegreen paleturquoise palevioletred papayawhip peachpuff peru pink plum powderblue purple
  rebeccapurple red rosybrown royalblue saddlebrown salmon sandybrown seagreen seashell sienna silver skyblue
  slateblue slategray slategrey snow springgreen steelblue tan teal thistle tomato turquoise violet wheat white
  whitesmoke yellow yellowgreen`.split(/\s+/u),
);

const COLOUR_PROPERTIES = new Set([
  "accent-color",
  "background",
  "background-color",
  "background-image",
  "border",
  "border-block",
  "border-block-color",
  "border-bottom",
  "border-bottom-color",
  "border-color",
  "border-inline",
  "border-inline-color",
  "border-left",
  "border-left-color",
  "border-right",
  "border-right-color",
  "border-top",
  "border-top-color",
  "box-shadow",
  "caret-color",
  "color",
  "column-rule",
  "column-rule-color",
  "fill",
  "flood-color",
  "lighting-color",
  "outline",
  "outline-color",
  "scrollbar-color",
  "stop-color",
  "stroke",
  "text-decoration",
  "text-decoration-color",
  "text-emphasis-color",
  "text-shadow",
]);
/** Attributes that carry a colour: SVG's presentation attributes and the legacy `bgcolor`. */
const COLOUR_ATTRIBUTES = new Set([...COLOUR_PROPERTIES, "bgcolor"]);

const VAR_HEAD = /var\(\s*--[\w-]+\s*,?/giu;
const URL_OR_STRING = /url\([^)]*\)|"[^"]*"|'[^']*'/giu;
const HEX = /#[0-9a-f]{3,8}\b/iu;
const COLOUR_FUNCTION = /\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch|color)\(/iu;
const WORD = /[a-z]+/giu;
const ARBITRARY_COLOUR = /\[(?:#[0-9a-f]{3,8}|(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\()/iu;
/** Tailwind's palette and `black`/`white`, as a colour utility with any variants and opacity. */
const PALETTE_UTILITY =
  /^(?:[^:\s]+:)*(?:bg|text|border|border-[xytblrse]|ring|outline|divide|fill|stroke|accent|caret|decoration|shadow|placeholder)-(?:(?:slate|gray|zinc|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-\d{2,3}|white|black)(?:\/(?:\d+|\[[^\]]+\]))?$/u;

/** The colour literals a CSS value holds: a hex, a colour function, a named colour. `var(--x)` and `url()` hold none. */
export function colourLiterals(value: string): string[] {
  const bare = value.replace(URL_OR_STRING, " ").replace(VAR_HEAD, " ");
  const out = [HEX.exec(bare)?.[0], COLOUR_FUNCTION.exec(bare)?.[0]].filter(
    (literal): literal is string => literal !== undefined,
  );
  for (const [word] of bare.toLowerCase().matchAll(WORD)) {
    if (NAMED_COLOURS.has(word)) {
      out.push(word);
    }
  }
  return out;
}

function literalFindings(where: string, value: string): Finding[] {
  return colourLiterals(value).map((literal) => ({
    detail: `${literal} in ${where}`,
    rule: "colour",
  }));
}

export function colourFindings(page: Scan): Finding[] {
  const found: Finding[] = [];
  for (const css of cssTexts(page)) {
    for (const { property, value } of declarations(css)) {
      if (COLOUR_PROPERTIES.has(property) || property.startsWith("--")) {
        found.push(...literalFindings(`${property}: ${value.trim()}`, value));
      }
    }
  }
  for (const { name, value } of page.attributes) {
    if (COLOUR_ATTRIBUTES.has(name)) {
      found.push(...literalFindings(`${name}="${value}"`, value));
    }
  }
  for (const token of classTokens(page)) {
    if (ARBITRARY_COLOUR.test(token) || PALETTE_UTILITY.test(token)) {
      found.push({ detail: `class ${token}`, rule: "colour" });
    }
  }
  return found;
}
````

`scripts/lavish-eval/rules.ts`:

````ts
/**
 * The static half of the design lint: what `packaging/lavish/design-block.md` forbids, read off an artifact's HTML
 * (`scan.ts`; no browser). One rule per sentence of the block; a finding names its rule, and `bad/<rule>.html` is the
 * page that fails that rule alone. The overflow rule needs a browser: `overflow.ts`.
 */

import { colourFindings } from "./colour.ts";
import { classTokens, cssTexts, declarations, type Scan, scan } from "./scan.ts";
import type { Finding, Rule } from "./types.ts";

const FONT_FACE = /@font-face\b/iu;
const IMPORT = /@import\s+(?:url\(\s*)?["']?(?<target>[^"')\s;]+)/giu;
/** A font service or a font file: the hosts that serve fonts, a font file extension, a `family=` query. */
const FONT_RESOURCE =
  /fonts\.(?:googleapis|gstatic|bunny)\.|fontshare|typekit|fontawesome|\.(?:woff2?|ttf|otf|eot)(?:[?#]|$)|[?&]family=/iu;
const ARBITRARY_FONT = /^(?:[^:\s]+:)*font-\[/u;
const GRADIENT = /(?:repeating-)?(?:linear|radial|conic)-gradient\(/iu;
const GRADIENT_UTILITY =
  /^(?:[^:\s]+:)*bg-(?:gradient-to-[a-z]+|linear-\S+|radial(?:-\S+)?|conic(?:-\S+)?)$/u;
const QUEUE_PROMPT = /queuePrompt/u;
const MERMAID = /mermaid/iu;
const WHITESPACE = /\s+/u;
const EMOJI =
  /\p{Emoji_Presentation}|\p{Extended_Pictographic}\uFE0F|\p{Regional_Indicator}|[0-9#*]\uFE0F?\u20E3/u;

function finding(rule: Rule, detail: string): Finding {
  return { detail, rule };
}

function fontCssFindings(css: string): Finding[] {
  const found = declarations(css)
    .filter(({ property }) => property === "font-family")
    .map(() => finding("font", "font-family"));
  if (FONT_FACE.test(css)) {
    found.push(finding("font", "@font-face"));
  }
  for (const m of css.matchAll(IMPORT)) {
    const target = m.groups?.["target"] ?? "";
    if (FONT_RESOURCE.test(target)) {
      found.push(finding("font", `@import ${target}`));
    }
  }
  return found;
}

function fontFindings(page: Scan): Finding[] {
  const found = cssTexts(page).flatMap(fontCssFindings);
  for (const { tag, name, value } of page.attributes) {
    if (tag === "link" && name === "href" && FONT_RESOURCE.test(value)) {
      found.push(finding("font", `<link href="${value}">`));
    }
    if (tag === "link" && name === "as" && value.toLowerCase() === "font") {
      found.push(finding("font", '<link as="font">'));
    }
  }
  for (const token of classTokens(page)) {
    if (ARBITRARY_FONT.test(token)) {
      found.push(finding("font", `class ${token}`));
    }
  }
  return found;
}

function gradientFindings(page: Scan): Finding[] {
  const found = cssTexts(page)
    .filter((css) => GRADIENT.test(css))
    .map(() => finding("gradient", "a CSS gradient"));
  for (const token of classTokens(page)) {
    if (GRADIENT_UTILITY.test(token)) {
      found.push(finding("gradient", `class ${token}`));
    }
  }
  for (const { tag } of page.attributes) {
    if (tag === "lineargradient" || tag === "radialgradient") {
      found.push(finding("gradient", `<${tag}>`));
    }
  }
  return found;
}

function themeFindings(page: Scan): Finding[] {
  const found = page.attributes
    .filter((a) => a.name === "data-theme" && a.value !== "overlord")
    .map((a) => finding("theme", `data-theme="${a.value}" on <${a.tag}>`));
  if (!page.attributes.some((a) => a.tag === "html" && a.name === "data-theme")) {
    found.push(finding("theme", '<html> has no data-theme="overlord"'));
  }
  return found;
}

function formFindings(page: Scan, html: string): Finding[] {
  const found: Finding[] = [];
  if (page.forms.includes(false)) {
    found.push(finding("form", "a <form> without data-lavish-question"));
  }
  if (page.forms.length > 0 && !QUEUE_PROMPT.test(html)) {
    found.push(finding("form", "forms, and nothing calls window.lavish.queuePrompt"));
  }
  return found;
}

function whiteboardFindings(page: Scan): Finding[] {
  const found: Finding[] = [];
  for (const { tag, name, value } of page.attributes) {
    if (name === "data-lavish-whiteboard") {
      found.push(finding("whiteboard", `data-lavish-whiteboard on <${tag}>`));
    }
    if (name === "class" && value.split(WHITESPACE).includes("mermaid")) {
      found.push(finding("whiteboard", `a .mermaid container (<${tag}>)`));
    }
    if (tag === "script" && name === "src" && MERMAID.test(value)) {
      found.push(finding("whiteboard", `<script src="${value}">`));
    }
  }
  if (page.scripts.some((text) => MERMAID.test(text))) {
    found.push(finding("whiteboard", "a script that loads mermaid"));
  }
  return found;
}

function emojiFindings(html: string): Finding[] {
  const hit = EMOJI.exec(html)?.[0];
  return hit === undefined
    ? []
    : [finding("emoji", `emoji U+${(hit.codePointAt(0) ?? 0).toString(16).toUpperCase()}`)];
}

/** The findings of every static rule on `html`, rule by rule in `STATIC_RULES` order. */
export async function lintStatic(html: string): Promise<Finding[]> {
  const page = await scan(html);
  return [
    ...colourFindings(page),
    ...emojiFindings(html),
    ...fontFindings(page),
    ...formFindings(page, html),
    ...gradientFindings(page),
    ...themeFindings(page),
    ...whiteboardFindings(page),
  ];
}
````

- [x] **Step 5: Write the pages**

The pages each of the rules is held to. A page of `bad/` carries one defect, in an otherwise clean page.

`scripts/lavish-eval/bad/colour.html`:

````html
<!doctype html>
<html data-theme="overlord">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Bad: colour</title></head>
<body class="bg-base-200 text-base-content p-4">
<p style="color: #ff0000">Overdue</p>
</body>
</html>
````

`scripts/lavish-eval/bad/emoji.html`:

````html
<!doctype html>
<html data-theme="overlord">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Bad: emoji</title></head>
<body class="bg-base-200 text-base-content p-4">
<p class="text-lg">Shipped 🚀</p>
</body>
</html>
````

`scripts/lavish-eval/bad/font.html`:

````html
<!doctype html>
<html data-theme="overlord">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Bad: font</title></head>
<body class="bg-base-200 text-base-content p-4">
<style>body { font-family: Inter, sans-serif; }</style>
<p>Typeset</p>
</body>
</html>
````

`scripts/lavish-eval/bad/form.html`:

````html
<!doctype html>
<html data-theme="overlord">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Bad: form</title></head>
<body class="bg-base-200 text-base-content p-4">
<form class="flex gap-3"><input class="input" name="answer"><button class="btn" type="submit">Send</button></form>
</body>
</html>
````

`scripts/lavish-eval/bad/gradient.html`:

````html
<!doctype html>
<html data-theme="overlord">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Bad: gradient</title></head>
<body class="bg-base-200 text-base-content p-4">
<div class="p-4" style="background: linear-gradient(var(--color-base-100), var(--color-base-200))">Banner</div>
</body>
</html>
````

`scripts/lavish-eval/bad/theme.html`:

````html
<!doctype html>
<html data-theme="dark">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Bad: theme</title></head>
<body class="bg-base-200 text-base-content p-4">
<p>Wrong theme</p>
</body>
</html>
````

`scripts/lavish-eval/bad/whiteboard.html`:

````html
<!doctype html>
<html data-theme="overlord">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Bad: whiteboard</title></head>
<body class="bg-base-200 text-base-content p-4">
<pre class="mermaid">graph TD; A-->B</pre>
</body>
</html>
````

`scripts/lavish-eval/bad/overflow.html` (clean to the static rules; wider than a phone and a laptop):

````html
<!doctype html>
<html data-theme="overlord">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Bad: overflow</title></head>
<body class="bg-base-200 text-base-content p-4">
<div class="p-4" style="width: 1200px">A block wider than a phone and a laptop</div>
</body>
</html>
````

The good pages are hand-written, follow the design block's recipes and are always committed: they are the lint's no-key fixtures whether or not a corpus was generated.

`scripts/lavish-eval/good/option-form.html`:

````html
<!doctype html>
<html data-theme="overlord">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Pick a plan</title>
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/daisyui@5.5.19/daisyui.css">
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/daisyui@5.5.19/themes.css">
<script src="https://cdn.jsdelivr.net/npm/@tailwindcss/browser@4.2.4/dist/index.global.js"></script>
</head>
<body class="bg-base-200 text-base-content min-h-screen p-4">
<main class="mx-auto flex max-w-2xl flex-col gap-4">
  <h1 class="text-2xl font-bold">Which plan do we ship?</h1>
  <div class="grid gap-4 md:grid-cols-2">
    <div class="card card-border bg-base-100 min-w-0">
      <div class="card-body">
        <h2 class="card-title">Starter</h2>
        <span class="badge badge-soft badge-success">Cheapest</span>
        <p class="text-sm text-base-content/70">One seat, no export.</p>
      </div>
    </div>
    <div class="card card-border bg-base-100 min-w-0">
      <div class="card-body">
        <h2 class="card-title">Pro</h2>
        <span class="badge badge-soft badge-warning">Costs more</span>
        <p class="text-sm text-base-content/70">Ten seats, invoice export.</p>
      </div>
    </div>
  </div>
  <form data-lavish-question="plan" class="flex flex-col gap-3"
    onsubmit="event.preventDefault(); const choice = new FormData(event.currentTarget).get('plan'); if (choice) window.lavish.queuePrompt('Use the ' + choice + ' plan', { tag: 'choice', text: 'Plan: ' + choice, element: event.currentTarget, data: { question: 'plan', answer: choice } });">
    <label class="label cursor-pointer justify-start gap-3"><input type="radio" name="plan" value="Starter" class="radio radio-primary"> Starter</label>
    <label class="label cursor-pointer justify-start gap-3"><input type="radio" name="plan" value="Pro" class="radio radio-primary"> Pro</label>
    <button type="submit" class="btn btn-primary w-fit">Queue this answer</button>
  </form>
</main>
</body>
</html>
````

`scripts/lavish-eval/good/comparison-table.html`:

````html
<!doctype html>
<html data-theme="overlord">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Queue backends</title>
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/daisyui@5.5.19/daisyui.css">
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/daisyui@5.5.19/themes.css">
<script src="https://cdn.jsdelivr.net/npm/@tailwindcss/browser@4.2.4/dist/index.global.js"></script>
</head>
<body class="bg-base-200 text-base-content min-h-screen p-4">
<main class="mx-auto flex max-w-4xl flex-col gap-6">
  <h1 class="text-2xl font-bold">Three queue backends</h1>
  <div class="grid gap-4 md:grid-cols-3">
    <div class="card card-border bg-base-100 min-w-0">
      <div class="card-body">
        <h2 class="card-title">Postgres</h2>
        <span class="badge badge-soft badge-success">Recommended</span>
        <p class="text-sm text-base-content/70">No new service; SKIP LOCKED is enough at 50 jobs per second.</p>
      </div>
    </div>
    <div class="card card-border bg-base-100 min-w-0">
      <div class="card-body">
        <h2 class="card-title">Redis streams</h2>
        <span class="badge badge-soft badge-warning">One more service</span>
        <p class="text-sm text-base-content/70">Fast, but durability depends on how it is configured.</p>
      </div>
    </div>
    <div class="card card-border bg-base-100 min-w-0">
      <div class="card-body">
        <h2 class="card-title">SQS</h2>
        <span class="badge badge-soft badge-info">Managed</span>
        <p class="text-sm text-base-content/70">At-least-once delivery, billed per request.</p>
      </div>
    </div>
  </div>
  <div class="overflow-x-auto rounded-box border border-base-content/10 bg-base-100">
    <table class="table table-zebra">
      <thead><tr><th>Backend</th><th>Setup</th><th>Delivery</th><th>Breaks first</th></tr></thead>
      <tbody>
        <tr><td>Postgres</td><td>None</td><td>Exactly once with a transaction</td><td>Lock contention above 500 jobs per second</td></tr>
        <tr><td>Redis streams</td><td>A cluster</td><td>At least once</td><td>Memory</td></tr>
        <tr><td>SQS</td><td>An account and a queue</td><td>At least once</td><td>Cost</td></tr>
      </tbody>
    </table>
  </div>
</main>
</body>
</html>
````

`scripts/lavish-eval/good/diagram.html`:

````html
<!doctype html>
<html data-theme="overlord">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Request flow</title>
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/daisyui@5.5.19/daisyui.css">
<link rel="stylesheet" href="https://cdn.jsdelivr.net/npm/daisyui@5.5.19/themes.css">
<script src="https://cdn.jsdelivr.net/npm/@tailwindcss/browser@4.2.4/dist/index.global.js"></script>
</head>
<body class="bg-base-200 text-base-content min-h-screen p-4">
<main class="mx-auto flex max-w-3xl flex-col gap-4">
  <h1 class="text-2xl font-bold">How a message travels</h1>
  <svg viewBox="0 0 320 80" class="w-full max-w-md" role="img" aria-label="Request flow: client, API, database">
    <rect x="4" y="20" width="80" height="40" style="fill: var(--color-base-200); stroke: var(--color-base-content)"/>
    <text x="44" y="45" text-anchor="middle" class="text-xs" style="fill: var(--color-base-content)">Client</text>
    <path d="M84 40h36" style="stroke: var(--color-base-content)"/>
    <rect x="120" y="20" width="80" height="40" style="fill: var(--color-base-200); stroke: var(--color-base-content)"/>
    <text x="160" y="45" text-anchor="middle" class="text-xs" style="fill: var(--color-base-content)">API</text>
    <path d="M200 40h36" style="stroke: var(--color-base-content)"/>
    <rect x="236" y="20" width="80" height="40" style="fill: var(--color-base-200); stroke: var(--color-base-content)"/>
    <text x="276" y="45" text-anchor="middle" class="text-xs" style="fill: var(--color-base-content)">Database</text>
  </svg>
  <div class="mockup-code w-full overflow-x-auto">
    <pre data-prefix="1"><code>POST /api/sessions/Ann/prompt</code></pre>
    <pre data-prefix="2"><code>200 {"queued": true}</code></pre>
  </div>
</main>
</body>
</html>
````

- [x] **Step 6: Run the tests and the gates**

Run: `bun test scripts/lavish-eval/rules.test.ts && bun run check`
Expected: PASS (50 expectations' worth: each bad page fails its rule alone, each of the five recipes of the design block passes, the "left alone" and "catches" tables hold); biome exits 0 (warnings of `noConsole`/`noSecrets`/`useTopLevelRegex`/`useArraySortCompare` kind are the repository's tolerated ones, as `scripts/lavish-pin.ts` has), tsc clean. If `recipes` finds a count other than 5, `design-block.md` changed after this plan: set the number to its recipe count and say so in the task's result.

- [x] **Step 7: Commit**

```bash
git add biome.jsonc scripts/lavish-eval
git commit -m "feat(lavish): the design lint's static rules, with a bad page per rule"
```

---

### Task 4: The overflow rule and the lint's command

**Files:**
- Create: `scripts/lavish-eval/overflow.ts`, `scripts/lavish-eval/lint.ts`
- Test: `scripts/lavish-eval/overflow.test.ts`, `scripts/lavish-eval/lint.test.ts`

**Interfaces:**
- Consumes: `lintStatic`, `Finding`, `Rule`/`RULES` (Task 3); `web/scripts/artifact-kit.ts`'s `kitCss(): string` and `fontFiles(): {name, path}[]` (PR 3); `node <cli.mjs> design` of the installed lavish.
- Produces: `overflow.ts`: `WIDTHS: readonly number[]` (`[390, 900, 1440]`), `DESIGN_FILES`, `parseCdnUrls(designOutput): Record<string, string>`, `withTheme(html): string`, `loadPlaywright(repo)`, `type Assets = { cdn: Record<url, file>; kit: string }`, `measureOverflow(pages: ReadonlyMap<string, string>, assets, repo): Promise<Map<string, Finding[]>>`. `lint.ts`: `judge(path, findings, staticOnly): { ok, line }`, `lint(o: Options): Promise<{ lines, ok }>`, `cdnFiles(o)`, `lavishCli(o)`, `main(argv, env, cwd): Promise<number>`, `type Options = { env, folders, kit, lavish, repo, staticOnly }`; the command `bun scripts/lavish-eval/lint.ts [--static] [--lavish <cli.mjs>] [--kit <dir>] [<folder>...]`.

- [x] **Step 1: Write the failing tests**

`scripts/lavish-eval/overflow.test.ts`:

````ts
// `bun test scripts/lavish-eval/overflow.test.ts`: the overflow measure in web/'s chromium (`just lavish-lint` installs it);
// skipped where that browser is missing, so `just test` stays offline.
import { beforeAll, describe, expect, test as it } from "bun:test";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { loadPlaywright, measureOverflow, parseCdnUrls, withTheme } from "./overflow.ts";

const REPO = join(new URL(".", import.meta.url).pathname, "../..");
const WIDE =
  '<!doctype html><html data-theme="overlord"><body><div style="width: 1200px">wide</div></body></html>';
const NARROW = '<!doctype html><html data-theme="overlord"><body><p>narrow</p></body></html>';
const DESIGN = `design:
  cdn_urls:
    tailwind: "https://cdn.jsdelivr.net/npm/@tailwindcss/browser@4.2.4/dist/index.global.js"
    daisyui: "https://cdn.jsdelivr.net/npm/daisyui@5.5.19/daisyui.css"
    daisyuiThemes: "https://cdn.jsdelivr.net/npm/daisyui@5.5.19/themes.css"
  versions:
`;

let browser = false;

beforeAll(async () => {
  try {
    const { chromium } = await loadPlaywright(REPO);
    await (await chromium.launch()).close();
    browser = true;
  } catch {
    browser = false;
  }
});

describe("parseCdnUrls", () => {
  it("reads the three URLs of design's cdn_urls", () => {
    expect(Object.keys(parseCdnUrls(DESIGN)).sort()).toEqual([
      "daisyui",
      "daisyuiThemes",
      "tailwind",
    ]);
  });
  it("names the key a candidate's design output lost", () => {
    expect(() => parseCdnUrls(DESIGN.replace(/ {4}daisyuiThemes.*\n/u, ""))).toThrow(
      "daisyuiThemes",
    );
  });
});

describe("withTheme", () => {
  it("puts the kit's stylesheet last in the body, or at the end of a page without one", () => {
    expect(withTheme("<body>x</body>")).toBe(
      '<body>x<link rel="stylesheet" href="/_overlord/theme.css"></body>',
    );
    expect(withTheme("<p>x</p>")).toEndWith('href="/_overlord/theme.css">');
  });
});

describe("measureOverflow", () => {
  it("finds a page wider than the phone and the laptop, and none in a page that fits", async () => {
    if (!browser) {
      return;
    }
    const kit = await mkdtemp(join(tmpdir(), "lavish-kit-"));
    try {
      await writeFile(join(kit, "theme.css"), ":root{--x:1}");
      const found = await measureOverflow(
        new Map([
          ["wide", WIDE],
          ["narrow", NARROW],
        ]),
        { cdn: {}, kit },
        REPO,
      );
      expect(found.get("wide")?.map((f) => f.detail.slice(0, 11))).toEqual([
        "at 390px: s",
        "at 900px: s",
      ]);
      expect(found.get("narrow")).toEqual([]);
    } finally {
      await rm(kit, { force: true, recursive: true });
    }
  });
});
````

`scripts/lavish-eval/lint.test.ts`:

````ts
// `bun test scripts/lavish-eval/lint.test.ts`: the lint's verdicts and its static pass over the committed pages, with no
// browser. The overflow rule's own test is overflow.test.ts.
import { describe, expect, test as it } from "bun:test";
import { join } from "node:path";
import { judge, lint } from "./lint.ts";

const HERE = new URL(".", import.meta.url).pathname;

describe("judge", () => {
  it("passes a clean page and fails one with any finding", () => {
    expect(judge("good/a.html", [], true).ok).toBe(true);
    const v = judge("corpus/a.html", [{ detail: "#fff in color: #fff", rule: "colour" }], true);
    expect(v.ok).toBe(false);
    expect(v.line).toContain("colour");
  });
  it("wants a page of bad/ to fail its own rule and no other", () => {
    const colour = { detail: "x", rule: "colour" } as const;
    const font = { detail: "y", rule: "font" } as const;
    expect(judge("bad/colour.html", [colour, colour], true).ok).toBe(true);
    expect(judge("bad/colour.html", [], true).ok).toBe(false);
    expect(judge("bad/colour.html", [font], true).ok).toBe(false);
    expect(judge("bad/colour.html", [colour, font], true).ok).toBe(false);
  });
  it("skips the overflow sample without a browser", () => {
    expect(judge("bad/overflow.html", [], true).line).toStartWith("skip");
    expect(judge("bad/overflow.html", [], false).ok).toBe(false);
  });
});

describe("the committed pages", () => {
  it("agree with their rules: good/ and corpus/ pass, each bad/ page fails its own", async () => {
    const done = await lint({
      env: {},
      folders: ["good", "corpus", "bad"].map((f) => join(HERE, f)),
      kit: undefined,
      lavish: undefined,
      repo: join(HERE, "../.."),
      staticOnly: true,
    });
    expect(done.lines.filter((l) => l.startsWith("FAIL"))).toEqual([]);
    expect(done.ok).toBe(true);
  });
  it("has a bad page for every rule", async () => {
    const done = await lint({
      env: {},
      folders: [join(HERE, "bad")],
      kit: undefined,
      lavish: undefined,
      repo: join(HERE, "../.."),
      staticOnly: true,
    });
    expect(done.lines.length).toBe(8);
  });
});
````

- [x] **Step 2: Run them to verify they fail**

Run: `bun test scripts/lavish-eval/overflow.test.ts scripts/lavish-eval/lint.test.ts`
Expected: FAIL: cannot find `./overflow.ts` and `./lint.ts`.

- [x] **Step 3: Write the overflow rule**

`scripts/lavish-eval/overflow.ts`:

````ts
/**
 * The overflow rule: an artifact must not scroll sideways at 390, 900 and 1440 px. Measured in web/'s Playwright
 * chromium with the Overlord theme kit injected as the proxy injects it, and with the page's CDN snippet (Tailwind's
 * browser runtime, daisyUI) answered from the files the installed lavish packages (`dist/design/`), so the lint needs
 * no network. Any other request is refused.
 */
import { readFile } from "node:fs/promises";
import { basename, extname, join } from "node:path";
import { pathToFileURL } from "node:url";
import type { Finding } from "./types.ts";

export const WIDTHS: readonly number[] = [390, 900, 1440];
const HEIGHT = 900;
const ORIGIN = "http://artifact.test";
const PAGE_URL = `${ORIGIN}/index.html`;
const SETTLE_MS = 150;
const MAX_SETTLE_MS = 5000;

/** The CDN URLs `lavish-axi design` prints, and the file of lavish's `dist/design/` that answers each. */
export const DESIGN_FILES: Readonly<Record<string, string>> = {
  daisyui: "daisyui.css",
  daisyuiThemes: "daisyui-themes.css",
  tailwind: "tailwindcss-browser.js",
};
const CDN_URL = /^\s+(?<key>tailwind|daisyui|daisyuiThemes): "(?<url>https:[^"]+)"/gmu;
const CONTENT_TYPES: Readonly<Record<string, string>> = {
  ".css": "text/css",
  ".js": "application/javascript",
  ".woff2": "font/woff2",
};
const BODY_CLOSE = /<\/body>/iu;

/** `design`'s `cdn_urls` as `{key: url}`; throws naming the key a candidate's output lost. */
export function parseCdnUrls(designOutput: string): Record<string, string> {
  const found: Record<string, string> = {};
  for (const m of designOutput.matchAll(CDN_URL)) {
    found[m.groups?.["key"] ?? ""] = m.groups?.["url"] ?? "";
  }
  for (const key of Object.keys(DESIGN_FILES)) {
    if (found[key] === undefined) {
      throw new Error(`design: its cdn_urls no longer lists ${key}`);
    }
  }
  return found;
}

/** The page with the kit's stylesheet last in the body, where the proxy puts it. */
export function withTheme(html: string): string {
  const link = '<link rel="stylesheet" href="/_overlord/theme.css">';
  return BODY_CLOSE.test(html) ? html.replace(BODY_CLOSE, `${link}</body>`) : `${html}${link}`;
}

type Route = {
  abort: () => Promise<void>;
  fulfill: (response: { body: Buffer | string; contentType: string }) => Promise<void>;
  request: () => { url: () => string };
};
type Page = {
  evaluate: (script: string) => Promise<unknown>;
  goto: (url: string, options: { waitUntil: "load" }) => Promise<unknown>;
  route: (url: string, handler: (route: Route) => Promise<void>) => Promise<void>;
  setViewportSize: (size: { height: number; width: number }) => Promise<void>;
};
type Browser = { close: () => Promise<void>; newPage: () => Promise<Page> };
type Playwright = { chromium: { launch: () => Promise<Browser> } };

/** web/'s Playwright, by path: the repository's root has none of its own. */
export async function loadPlaywright(repo: string): Promise<Playwright> {
  const index = join(repo, "web/node_modules/playwright/index.mjs");
  return (await import(pathToFileURL(index).href)) as Playwright;
}

export type Assets = {
  /** Each CDN URL the page may load, and the file that answers it. */
  readonly cdn: Readonly<Record<string, string>>;
  /** The folder holding `theme.css` and its fonts, served under `/_overlord/`. */
  readonly kit: string;
};

async function answer(route: Route, html: string, assets: Assets): Promise<void> {
  const url = route.request().url();
  let file: string | undefined;
  if (url === PAGE_URL) {
    await route.fulfill({ body: withTheme(html), contentType: "text/html" });
    return;
  }
  if (url.startsWith(`${ORIGIN}/_overlord/`)) {
    file = join(assets.kit, basename(url.slice(`${ORIGIN}/_overlord/`.length)));
  } else {
    file = assets.cdn[url];
  }
  if (file === undefined) {
    await route.abort();
    return;
  }
  try {
    await route.fulfill({
      body: await readFile(file),
      contentType: CONTENT_TYPES[extname(file)] ?? "application/octet-stream",
    });
  } catch {
    await route.abort();
  }
}

/** Scrolls sideways, and by which element: the widest one not inside its own horizontal scroller. */
const MEASURE = `(() => {
  const root = document.documentElement;
  const scrolls = (el) => { for (let e = el.parentElement; e; e = e.parentElement) { const x = getComputedStyle(e).overflowX; if (x === "auto" || x === "scroll" || x === "hidden" || x === "clip") return true; } return false; };
  let culprit = "";
  let most = root.clientWidth;
  for (const el of document.body.querySelectorAll("*")) {
    const right = el.getBoundingClientRect().right;
    if (right > most + 1 && !scrolls(el)) { most = right; culprit = el.tagName.toLowerCase() + (el.className && typeof el.className === "string" ? "." + el.className.trim().split(/\\s+/).join(".") : ""); }
  }
  return { client: root.clientWidth, culprit, scroll: root.scrollWidth };
})()`;

type Measure = { readonly client: number; readonly culprit: string; readonly scroll: number };

async function settled(page: Page): Promise<Measure> {
  let last = JSON.stringify(await page.evaluate(MEASURE));
  for (let waited = 0; waited < MAX_SETTLE_MS; waited += SETTLE_MS) {
    await Bun.sleep(SETTLE_MS);
    const now = JSON.stringify(await page.evaluate(MEASURE));
    if (now === last) {
      break;
    }
    last = now;
  }
  return JSON.parse(last) as Measure;
}

/** One page's overflow findings at every width. */
async function overflowOf(browser: Browser, html: string, assets: Assets): Promise<Finding[]> {
  const page = await browser.newPage();
  await page.route("**/*", (route) => answer(route, html, assets));
  await page.setViewportSize({ height: HEIGHT, width: WIDTHS[0] ?? 390 });
  await page.goto(PAGE_URL, { waitUntil: "load" });
  await page.evaluate("document.fonts.ready.then(() => true)");
  const found: Finding[] = [];
  for (const width of WIDTHS) {
    await page.setViewportSize({ height: HEIGHT, width });
    const m = await settled(page);
    if (m.scroll > m.client + 1) {
      const who = m.culprit === "" ? "" : `, widest: ${m.culprit}`;
      found.push({
        detail: `at ${width}px: scrollWidth ${m.scroll} > ${m.client}${who}`,
        rule: "overflow",
      });
    }
  }
  return found;
}

/** The overflow findings of each page, by name, in one browser. */
export async function measureOverflow(
  pages: ReadonlyMap<string, string>,
  assets: Assets,
  repo: string,
): Promise<Map<string, Finding[]>> {
  const { chromium } = await loadPlaywright(repo);
  const browser = await chromium.launch();
  try {
    const out = new Map<string, Finding[]>();
    for (const [name, html] of pages) {
      out.set(name, await overflowOf(browser, html, assets));
    }
    return out;
  } finally {
    await browser.close();
  }
}
````

- [x] **Step 4: Write the command**

`scripts/lavish-eval/lint.ts`:

````ts
/**
 * `bun scripts/lavish-eval/lint.ts [--static] [--lavish <cli.mjs>] [--kit <dir>] [<folder>...]`: the design lint
 * (`just lavish-lint`). Reads every `*.html` of the folders (default: good/, corpus/, bad/ beside this file) and checks
 * the rules of `packaging/lavish/design-block.md` (`rules.ts`; `overflow.ts` with a browser, unless `--static`). A page in
 * `bad/` must fail its own rule, named by the file (`bad/colour.html` fails `colour`), and no other; every other page must
 * fail none. Exits 1 on the first disagreement of any page, naming it.
 *
 * `--lavish` is lavish's own `cli.mjs` (default: the file `<OVERLORD_ROOT>/bin/lavish-axi` links to): its `design`
 * output names the CDN URLs, and its `dist/design/` answers them for the overflow measure. `--kit` is the folder with
 * `theme.css` and its fonts (default: built from web/scripts/artifact-kit.ts into a temporary folder).
 */
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, realpathSync } from "node:fs";
import { copyFile, readdir, readFile, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { basename, dirname, join, relative, resolve } from "node:path";
import process from "node:process";
import { pathToFileURL } from "node:url";
import { type Assets, DESIGN_FILES, measureOverflow, parseCdnUrls } from "./overflow.ts";
import { lintStatic } from "./rules.ts";
import { type Finding, RULES } from "./types.ts";

export class LintError extends Error {}

export type Options = {
  readonly env: Readonly<Record<string, string | undefined>>;
  readonly folders: readonly string[];
  readonly kit: string | undefined;
  readonly lavish: string | undefined;
  readonly repo: string;
  readonly staticOnly: boolean;
};

export type Verdict = { readonly ok: boolean; readonly line: string };

const HERE = dirname(new URL(import.meta.url).pathname);
const DEFAULT_FOLDERS: readonly string[] = ["good", "corpus", "bad"].map((f) => join(HERE, f));

/** What `findings` of the page at `path` say: a page of `bad/` fails its own rule and no other, any other fails none. */
export function judge(path: string, findings: readonly Finding[], staticOnly: boolean): Verdict {
  const rules = [...new Set(findings.map((f) => f.rule))].toSorted();
  const detail = findings.map((f) => `${f.rule}: ${f.detail}`).join("; ");
  if (basename(dirname(path)) !== "bad") {
    return rules.length === 0
      ? { line: `ok   ${path}`, ok: true }
      : { line: `FAIL ${path}: ${detail}`, ok: false };
  }
  const want = basename(path, ".html");
  if (staticOnly && want === "overflow") {
    return { line: `skip ${path}: needs the browser`, ok: true };
  }
  return rules.length === 1 && rules[0] === want
    ? { line: `ok   ${path} fails ${want}`, ok: true }
    : {
        line: `FAIL ${path}: expected to fail ${want} alone, got ${rules.join(", ") || "nothing"}: ${detail}`,
        ok: false,
      };
}

async function htmlFiles(folder: string): Promise<string[]> {
  const names = await readdir(folder).catch(() => []);
  return names
    .filter((name) => name.endsWith(".html"))
    .sort()
    .map((name) => join(folder, name));
}

/** lavish's `cli.mjs`: the argument, else the file `<root>/bin/lavish-axi` links to. */
export function lavishCli(o: Options): string {
  const root = o.env["OVERLORD_ROOT"] ?? join(o.env["HOME"] ?? homedir(), ".local/share/overlord");
  const given = o.lavish ?? join(root, "bin/lavish-axi");
  try {
    return realpathSync(resolve(o.repo, given));
  } catch (cause) {
    throw new LintError(`no lavish-axi at ${given}: run overlord doctor --host --fix`, { cause });
  }
}

function nodeFor(o: Options): string {
  const root = o.env["OVERLORD_ROOT"] ?? join(o.env["HOME"] ?? homedir(), ".local/share/overlord");
  const pinned = join(root, "bin/node");
  const found = existsSync(pinned) ? pinned : Bun.which("node");
  if (found === null) {
    throw new LintError(
      "no node in the runtime's bin/ or on PATH: run overlord doctor --host --fix",
    );
  }
  return found;
}

/** The CDN URLs `design` names, each mapped to the file lavish packages for it. */
export function cdnFiles(o: Options): Record<string, string> {
  const cli = lavishCli(o);
  const scratch = mkdtempSync(join(tmpdir(), "lavish-design-"));
  const ran = spawnSync(nodeFor(o), [cli, "design"], {
    encoding: "utf8",
    env: {
      HOME: o.env["HOME"] ?? "",
      LAVISH_AXI_NO_OPEN: "1",
      LAVISH_AXI_STATE_DIR: scratch,
      LAVISH_AXI_TELEMETRY: "0",
    },
  });
  if (ran.status !== 0) {
    throw new LintError(`design: lavish-axi design exited ${ran.status}: ${ran.stderr.trim()}`);
  }
  const files: Record<string, string> = {};
  for (const [key, url] of Object.entries(parseCdnUrls(ran.stdout))) {
    files[url] = join(dirname(cli), "design", DESIGN_FILES[key] ?? "");
  }
  return files;
}

/** The kit folder: `--kit`, else `theme.css` and its fonts written by web/'s own kit module into a temporary folder. */
async function kitFolder(o: Options): Promise<string> {
  if (o.kit !== undefined) {
    return resolve(o.repo, o.kit);
  }
  const module = join(o.repo, "web/scripts/artifact-kit.ts");
  const kit = (await import(pathToFileURL(module).href).catch((cause: unknown) => {
    throw new LintError(`no ${module}: pass --kit <folder holding theme.css>`, { cause });
  })) as {
    fontFiles: () => { name: string; path: string }[];
    kitCss: () => string;
  };
  const folder = mkdtempSync(join(tmpdir(), "lavish-kit-"));
  await writeFile(join(folder, "theme.css"), kit.kitCss());
  for (const font of kit.fontFiles()) {
    await copyFile(font.path, join(folder, font.name));
  }
  return folder;
}

/** Lints every page of `o.folders`; the verdict lines and whether all agree. */
export async function lint(o: Options): Promise<{ lines: string[]; ok: boolean }> {
  const files = (await Promise.all(o.folders.map(htmlFiles))).flat();
  if (files.length === 0) {
    throw new LintError(`no .html file in ${o.folders.join(", ")}`);
  }
  const pages = new Map(
    await Promise.all(files.map(async (f) => [f, await readFile(f, "utf8")] as const)),
  );
  const found = new Map<string, Finding[]>();
  for (const [file, html] of pages) {
    found.set(file, await lintStatic(html));
  }
  let kit: string | undefined;
  if (!o.staticOnly) {
    kit = await kitFolder(o);
    const assets: Assets = { cdn: cdnFiles(o), kit };
    for (const [file, more] of await measureOverflow(pages, assets, o.repo)) {
      found.get(file)?.push(...more);
    }
  }
  if (kit !== undefined && o.kit === undefined) {
    await rm(kit, { force: true, recursive: true });
  }
  const verdicts = files.map((file) =>
    judge(relative(o.repo, file), found.get(file) ?? [], o.staticOnly),
  );
  return { lines: verdicts.map((v) => v.line), ok: verdicts.every((v) => v.ok) };
}

function option(argv: readonly string[], name: string): string | undefined {
  const at = argv.indexOf(name);
  return at < 0 ? undefined : argv[at + 1];
}

export async function main(
  argv: readonly string[],
  env: Options["env"],
  cwd: string,
): Promise<number> {
  const valued = new Set(["--kit", "--lavish"]);
  const folders = argv.filter((a, i) => !(a.startsWith("--") || valued.has(argv[i - 1] ?? "")));
  try {
    const done = await lint({
      env,
      folders: folders.length > 0 ? folders.map((f) => resolve(cwd, f)) : DEFAULT_FOLDERS,
      kit: option(argv, "--kit"),
      lavish: option(argv, "--lavish"),
      repo: resolve(HERE, "../.."),
      staticOnly: argv.includes("--static"),
    });
    console.log(done.lines.join("\n"));
    console.log(
      done.ok ? `lavish-lint: ${RULES.length} rules, all pages agree` : "lavish-lint: FAILED",
    );
    return done.ok ? 0 : 1;
  } catch (e) {
    if (e instanceof LintError) {
      console.error(`lavish-lint: ${e.message}`);
      return 1;
    }
    throw e;
  }
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2), process.env, process.cwd()));
}
````

- [x] **Step 5: Run the tests and the gates**

Run: `bun test scripts/lavish-eval && bun run check`
Expected: PASS, biome and tsc clean. `overflow.test.ts`'s measure test returns early where web's chromium is not installed (no browser, no failure).

- [x] **Step 6: Run the whole lint, with the browser, against an install**

Run:

```bash
(cd web && bun install --frozen-lockfile && bunx playwright install chromium)
root=$(mktemp -d) && bun scripts/lavish-install.ts "$(awk '$1 == "npm" && $2 == "lavish-axi" { print $3 }' packaging/pins.lock)" "$root"
OVERLORD_ROOT="$root" bun scripts/lavish-eval/lint.ts; echo "exit $?"; rm -rf "$root"
```

Expected: `ok` for the three good pages (and any corpus page), `ok … fails <rule>` for each of the eight bad pages (`overflow` measured: `bad/overflow.html` fails it at 390 and 900 px), `lavish-lint: 8 rules, all pages agree`, `exit 0`. The kit comes from `web/scripts/artifact-kit.ts` (PR 3): if the run says `no …/artifact-kit.ts`, that PR is not under this branch.

- [x] **Step 7: Commit**

```bash
git add scripts/lavish-eval/overflow.ts scripts/lavish-eval/overflow.test.ts scripts/lavish-eval/lint.ts scripts/lavish-eval/lint.test.ts
git commit -m "feat(lavish): the design lint's overflow rule and command"
```

---

### Task 5: The generator and its prompts

**Files:**
- Create: `scripts/lavish-eval/prompts.json`, `scripts/lavish-eval/generate.ts`
- Test: `scripts/lavish-eval/generate.test.ts`

**Interfaces:**
- Consumes: `overlord lavish design` and `overlord lavish playbook <id>` (PR 5: the design block, a line `---`, lavish's output).
- Produces: `PLAYBOOKS: readonly string[]` (lavish's eight), `type Prompt = { id, playbooks, prompt }`, `parsePrompts(raw: unknown): Prompt[]`, `stripBlock(output)`, `systemText(design, playbooks)`, `extractHtml(reply)`, `complete(ask: Ask, fetcher): Promise<string>`, `generate(o: Options, deps: Deps): Promise<string[]>`, `runLavish(overlord, args)`, `main(argv, env)`; the command `bun scripts/lavish-eval/generate.ts --model <openrouter model> [--overlord <path>] [--jobs <n>] [--force] [<id>...]` writing `corpus/<id>.html` and `corpus/manifest.json` (`{"model": …}`).

- [x] **Step 1: Write the failing test** — `scripts/lavish-eval/generate.test.ts`:

````ts
import { afterEach, describe, expect, test as it } from "bun:test";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  complete,
  extractHtml,
  type Fetch,
  GenerateError,
  generate,
  PLAYBOOKS,
  parsePrompts,
  stripBlock,
  systemText,
} from "./generate.ts";

const BLOCK = "# Overlord's look\n\nrules\n\n---\n\n";
const PAGE = `<!doctype html>\n<html data-theme="overlord"><body>x</body></html>`;

let dir = "";

afterEach(async () => {
  await rm(dir, { force: true, recursive: true });
});

function reply(content: string, status = 200): Fetch {
  return () =>
    Promise.resolve(
      new Response(JSON.stringify({ choices: [{ message: { content } }] }), { status }),
    );
}

describe("prompts.json", () => {
  it("holds 20 prompts, each naming known playbooks, and every playbook is used", async () => {
    const raw: unknown = JSON.parse(
      await readFile(new URL("prompts.json", import.meta.url), "utf8"),
    );
    const prompts = parsePrompts(raw);
    expect(prompts).toHaveLength(20);
    const used = new Set(prompts.flatMap((p) => p.playbooks));
    expect([...PLAYBOOKS].filter((p) => !used.has(p))).toEqual([]);
  });
  it("refuses a duplicate id, an unknown playbook and an empty prompt", () => {
    const ok = { id: "a", playbooks: ["table"], prompt: "x" };
    expect(() => parsePrompts([ok, ok])).toThrow(GenerateError);
    expect(() => parsePrompts([{ ...ok, playbooks: ["poster"] }])).toThrow(GenerateError);
    expect(() => parsePrompts([{ ...ok, prompt: " " }])).toThrow(GenerateError);
    expect(() => parsePrompts({})).toThrow(GenerateError);
  });
});

describe("the system text", () => {
  it("drops the design block from a playbook's output, keeping lavish's own text", () => {
    expect(stripBlock(`${BLOCK}playbook:\n  id: input\n`)).toBe("playbook:\n  id: input\n");
    expect(stripBlock("no block here\n")).toBe("no block here\n");
  });
  it("is the design output, then each playbook without the block again", () => {
    const text = systemText(`${BLOCK}design:\n  x\n`, [
      `${BLOCK}playbook: a\n`,
      `${BLOCK}playbook: b\n`,
    ]);
    expect(text).toBe(`${BLOCK}design:\n  x\n\nplaybook: a\n\nplaybook: b`);
    expect(text.match(/Overlord's look/gu)).toHaveLength(1);
  });
});

describe("extractHtml", () => {
  it("takes a bare document or the one inside a fence, and nothing else", () => {
    expect(extractHtml(PAGE)).toBe(`${PAGE}\n`);
    expect(extractHtml(`Here you go:\n\`\`\`html\n${PAGE}\n\`\`\`\nDone.`)).toBe(`${PAGE}\n`);
    expect(() => extractHtml("I cannot help with that.")).toThrow(GenerateError);
  });
});

describe("complete", () => {
  it("sends the key, the model and both messages, and answers the first choice", async () => {
    let seen:
      | { headers: unknown; body: { model: string; messages: { role: string; content: string }[] } }
      | undefined;
    const fetcher: Fetch = (_url, init) => {
      seen = { body: JSON.parse(String(init.body)), headers: init.headers };
      return reply("hello")("", init);
    };
    expect(
      await complete({ key: "k", model: "vendor/model", system: "SYS", user: "ask" }, fetcher),
    ).toBe("hello");
    expect(seen?.headers).toEqual({
      authorization: "Bearer k",
      "content-type": "application/json",
    });
    expect(seen?.body.model).toBe("vendor/model");
    expect(seen?.body.messages.map((m) => m.role)).toEqual(["system", "user"]);
    expect(seen?.body.messages[0]?.content).toBe("SYS");
    expect(seen?.body.messages[1]?.content).toStartWith("ask\n\n");
  });
  it("throws with the provider's answer on a refusal", async () => {
    const refused: Fetch = () =>
      Promise.resolve(new Response('{"error":{"message":"no credit"}}', { status: 402 }));
    await expect(
      complete({ key: "k", model: "m", system: "s", user: "u" }, refused),
    ).rejects.toThrow("402");
  });
});

function lavish(args: readonly string[]): string {
  return `${BLOCK}${args.join(" ")}\n`;
}

describe("generate", () => {
  const prompts = parsePrompts([
    { id: "one", playbooks: ["table"], prompt: "a" },
    { id: "two", playbooks: ["input", "table"], prompt: "b" },
  ]);

  it("writes a page per prompt, keeps existing ones unless forced, and records the model", async () => {
    dir = await mkdtemp(join(tmpdir(), "lavish-eval-"));
    const base = { corpus: dir, force: false, jobs: 2, key: "k", model: "m/x", only: [], prompts };
    expect(await generate(base, { fetcher: reply(PAGE), lavish })).toEqual(["one", "two"]);
    expect(await readFile(join(dir, "one.html"), "utf8")).toBe(`${PAGE}\n`);
    expect(JSON.parse(await readFile(join(dir, "manifest.json"), "utf8"))).toEqual({
      model: "m/x",
    });
    expect(await generate(base, { fetcher: reply(PAGE), lavish })).toEqual([]);
    expect(
      await generate({ ...base, force: true, only: ["two"] }, { fetcher: reply(PAGE), lavish }),
    ).toEqual(["two"]);
  });
  it("names the prompt whose reply is no document", async () => {
    dir = await mkdtemp(join(tmpdir(), "lavish-eval-"));
    const base = { corpus: dir, force: false, jobs: 1, key: "k", model: "m", only: [], prompts };
    await expect(generate(base, { fetcher: reply("sorry"), lavish })).rejects.toThrow("one:");
  });
});
````

- [x] **Step 2: Run it to verify it fails**

Run: `bun test scripts/lavish-eval/generate.test.ts`
Expected: FAIL: cannot find `./generate.ts`.

- [x] **Step 3: Write the 20 prompts** — `scripts/lavish-eval/prompts.json`. Eight are one per playbook; twelve are what Overlord's sessions publish: design alternatives, pull-request reviews, reports, triage forms. Each carries the facts it needs, since the model reads no repository.

````json
[
  {
    "id": "comparison-queue-backends",
    "playbooks": ["comparison"],
    "prompt": "Compare three ways to run a job queue for a small web service: Postgres with SKIP LOCKED, Redis streams, and SQS. Cover setup effort, delivery guarantees, cost at 50 jobs per second, and what breaks first under load. Recommend one."
  },
  {
    "id": "table-open-tickets",
    "playbooks": ["table"],
    "prompt": "Show these open tickets as a scannable table: billing-export (Ann, blocked on schema review, 3 days old), retry-backoff (Bob, in review, 1 day), invoice-pdf (Ann, working, 5 days), audit-log (Cy, waiting on CI, 2 days), sso-setup (Dee, working, 8 days, over its estimate). Make the stale and blocked ones obvious."
  },
  {
    "id": "plan-database-migration",
    "playbooks": ["plan"],
    "prompt": "Explain the plan to move the orders table from a single Postgres instance to one partitioned by month: add the partitioned table, dual-write for a week, backfill 18 months of rows in batches, switch reads, drop the old table. Show the order of steps, what can be rolled back at each step, and the risks."
  },
  {
    "id": "diagram-request-flow",
    "playbooks": ["diagram"],
    "prompt": "Draw how a chat message travels through a coding-agent service: the browser posts to the API, the API writes the message to the database and wakes the session's worker process, the worker calls the model provider, streams tokens back through the API's event stream to the browser. Label every hop."
  },
  {
    "id": "code-retry-patch",
    "playbooks": ["code"],
    "prompt": "Show this patch for review. File client.ts, before: `const res = await fetch(url); return res.json();`. After: a loop of at most 3 attempts that retries on network errors and on 502, 503 and 504 with a delay of 200 ms doubled each attempt, never retries a 4xx, and throws the last error. Add a short note on what the change does not cover."
  },
  {
    "id": "input-release-channel",
    "playbooks": ["input"],
    "prompt": "Ask me which release channel the next build ships to: stable (weekly, full test run), beta (daily, smoke tests only), or canary (every merge, no gate). Explain each in one line, let me pick one, and add an optional free-text note for conditions I want attached."
  },
  {
    "id": "explanation-cache-incident",
    "playbooks": ["explanation"],
    "prompt": "Explain to someone who was not there why last Tuesday's checkout page was slow for 40 minutes: a deploy changed the cache key to include the user agent, the hit rate fell from 94% to 11%, the database hit its connection limit, and requests queued. Give the timeline, the cause, and the fix that shipped."
  },
  {
    "id": "slides-quarterly-review",
    "playbooks": ["slides"],
    "prompt": "Make a five-slide quarterly review: shipped (billing export, SSO, audit log), numbers (p95 latency 480 ms down to 310 ms, weekly active teams 120 up to 175, incidents 7 down to 3), what slipped and why, the next quarter's three bets, and the asks."
  },
  {
    "id": "design-merge-queue",
    "playbooks": ["comparison", "input"],
    "prompt": "I need to choose how pull requests are merged by a fleet of coding agents. Option A: each agent merges its own pull request when its checks are green. Option B: one merge queue serializes merges and rebases each head on the last. Option C: a human approves every merge. Show 3 alternatives with tradeoffs on throughput, conflicts and safety, and let me pick one and comment."
  },
  {
    "id": "design-notice-routing",
    "playbooks": ["comparison", "input"],
    "prompt": "Design question: when an agent session finishes a task, who should be told? Alternative 1: only the main session, which relays. Alternative 2: the main session and the person, both at once. Alternative 3: the person only, with a digest every morning. Compare them on noise, latency and the risk of a missed failure, and let me choose."
  },
  {
    "id": "design-brief-layout",
    "playbooks": ["comparison", "input"],
    "prompt": "Show 3 layouts for the daily brief page: one column of asks with pinned notes above, two columns with asks left and activity right, and a board with a column per ticket state. Describe what each is good at, the screen width it needs, and let me vote for one with a comment."
  },
  {
    "id": "review-small-fix",
    "playbooks": ["code", "explanation"],
    "prompt": "Review a small pull request: it changes `if (items.length > 0)` to `if (items?.length)` in three places in cart.ts, fixes a crash when items is undefined, and adds one test that passes undefined. Show the diffs, say what is right about it, and list the one thing I should still check (the empty-array case reads differently)."
  },
  {
    "id": "review-schema-migration",
    "playbooks": ["code", "table"],
    "prompt": "Review a migration pull request: it adds a NOT NULL column `region` to the 40-million-row users table with a default of 'eu', creates an index on (region, created_at) without CONCURRENTLY, and drops the unused column `legacy_flag`. Show the SQL, a table of each statement with its lock level and risk, and your recommendation."
  },
  {
    "id": "review-large-refactor",
    "playbooks": ["explanation", "diagram"],
    "prompt": "Explain a large refactor pull request to a reviewer: 62 files, the payment module split from one 1,800-line file into a gateway interface, a Stripe adapter and a ledger, no behaviour change intended, 14 tests moved, 3 added. Show the before and after structure and where a reviewer should spend their time."
  },
  {
    "id": "report-weekly-throughput",
    "playbooks": ["table", "explanation"],
    "prompt": "Write the weekly throughput report: 31 tickets opened, 27 closed, median time to merge 6.5 hours (last week 9 hours), 4 tickets blocked longer than two days, review wait the main delay at a median of 2.5 hours. Include a table by team (platform 12 closed, web 9, data 6) and three observations."
  },
  {
    "id": "report-incident-postmortem",
    "playbooks": ["explanation", "plan"],
    "prompt": "Write an incident report: on Friday the notification worker retried a poison message forever, filled the disk with logs in 3 hours, and stopped delivering for 52 minutes. Detected by a customer report, not an alert. Give the timeline, root cause, what went well and badly, and 4 follow-ups with owners and dates."
  },
  {
    "id": "report-eval-round",
    "playbooks": ["table", "diagram"],
    "prompt": "Report an evaluation round of a prompt change: 60 cases, 2 runs each. Baseline passes 71 of 120, the change passes 86 of 120. By category: delegation 18 to 24 of 30, escalation 20 to 22 of 30, formatting 33 to 40 of 60. Two cases regressed. Show the numbers, a simple chart of baseline against change, and the regressed cases."
  },
  {
    "id": "triage-todos",
    "playbooks": ["input", "table"],
    "prompt": "Make a triage form for 6 inbox todos: update the TLS certificate (expires in 9 days), reply to the vendor invoice question, fix the flaky checkout test, review the data-retention policy draft, rotate the staging API key, answer the customer about SSO. For each, let me choose Do now, Later, or Drop, and add a comment box per item and one Submit."
  },
  {
    "id": "triage-stalled-tickets",
    "playbooks": ["input", "table"],
    "prompt": "Make a form to decide what to do with 5 stalled tickets: sso-setup (no activity for 4 days, last note says waiting on IT), audit-log (CI red for two days), invoice-pdf (agent stopped, asked a question nobody answered), retry-backoff (waiting for a reviewer), billing-export (blocked on schema review). For each: Nudge, Reassign, Close, or Leave. One Submit sends all answers."
  },
  {
    "id": "triage-failed-checks",
    "playbooks": ["input", "table"],
    "prompt": "Make a triage form for 4 pull requests whose checks failed overnight: web-1042 (lint error in a generated file), api-877 (one flaky integration test, passed on rerun elsewhere), data-310 (migration test times out after 10 minutes), infra-55 (build cache miss, build took 40 minutes). For each: Rerun, Fix, Escalate, or Ignore, with a reason field. One Submit sends the whole form."
  }
]
````

- [x] **Step 4: Write the generator**

`scripts/lavish-eval/generate.ts`:

````ts
/**
 * `bun scripts/lavish-eval/generate.ts --model <openrouter model> [--overlord <path>] [--jobs <n>] [--force] [<id>...]`:
 * the design eval's generator (`just lavish-design-eval`). One model call per prompt of prompts.json, through
 * OpenRouter (`OPENROUTER_API_KEY`). The system text is what an agent reads before it writes an artifact: `overlord lavish
 * design`, then the guidance of each playbook the prompt names (`overlord lavish playbook <id>`, without Overlord's block
 * a second time). The page lands in corpus/<id>.html; one that exists is kept unless `--force`. `lint.ts` judges them.
 */
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import process from "node:process";

export class GenerateError extends Error {}

export const PLAYBOOKS: readonly string[] = [
  "comparison",
  "table",
  "plan",
  "diagram",
  "code",
  "input",
  "explanation",
  "slides",
];

export type Prompt = {
  readonly id: string;
  readonly playbooks: readonly string[];
  readonly prompt: string;
};

const HERE = dirname(new URL(import.meta.url).pathname);
const ENDPOINT = "https://openrouter.ai/api/v1/chat/completions";
const INSTRUCTION =
  "Reply with the artifact as one complete HTML document and nothing else: no Markdown fence, no commentary.";
const ID = /^[a-z0-9]+(?:-[a-z0-9]+)*$/u;
const RULE_LINE = /^---$/mu;
const FENCE = /```(?:html)?\n(?<html>[\s\S]*?)```/u;
const DOCTYPE = /^\s*<!doctype html/iu;

/** The prompts of `raw` (prompts.json); throws naming the first that is malformed. */
export function parsePrompts(raw: unknown): Prompt[] {
  if (!Array.isArray(raw)) {
    throw new GenerateError("prompts.json must be an array");
  }
  const seen = new Set<string>();
  return raw.map((item: unknown, n): Prompt => {
    const o = typeof item === "object" && item !== null ? item : {};
    const id: unknown = Reflect.get(o, "id");
    const playbooks: unknown = Reflect.get(o, "playbooks");
    const prompt: unknown = Reflect.get(o, "prompt");
    if (typeof id !== "string" || !ID.test(id) || seen.has(id)) {
      throw new GenerateError(`prompts[${n}]: id must be a unique kebab-case word`);
    }
    seen.add(id);
    if (
      !Array.isArray(playbooks) ||
      playbooks.length === 0 ||
      !playbooks.every((p) => typeof p === "string" && PLAYBOOKS.includes(p))
    ) {
      throw new GenerateError(
        `${id}: playbooks must be a non-empty list of ${PLAYBOOKS.join(", ")}`,
      );
    }
    if (typeof prompt !== "string" || prompt.trim() === "") {
      throw new GenerateError(`${id}: prompt must be text`);
    }
    return { id, playbooks: playbooks as string[], prompt };
  });
}

/** `overlord lavish playbook`'s output without the design block it starts with (everything after the first `---`). */
export function stripBlock(output: string): string {
  const rule = RULE_LINE.exec(output);
  return rule === null ? output : output.slice(rule.index + rule[0].length).trimStart();
}

/** The system text: the design output, then each playbook's guidance. */
export function systemText(design: string, playbooks: readonly string[]): string {
  return [design.trimEnd(), ...playbooks.map((p) => stripBlock(p).trimEnd())].join("\n\n");
}

/** The HTML document a reply holds, a fence around it removed; throws when it is no document. */
export function extractHtml(reply: string): string {
  const html = (FENCE.exec(reply)?.groups?.["html"] ?? reply).trim();
  if (!DOCTYPE.test(html)) {
    throw new GenerateError(
      "the reply is no HTML document (it does not start with <!doctype html>)",
    );
  }
  return `${html}\n`;
}

export type Fetch = (url: string, init: RequestInit) => Promise<Response>;

export type Ask = {
  readonly key: string;
  readonly model: string;
  readonly system: string;
  readonly user: string;
};

/** One chat completion: the text of the first choice; throws with OpenRouter's own message on a refusal. */
export async function complete(ask: Ask, fetcher: Fetch): Promise<string> {
  const response = await fetcher(ENDPOINT, {
    body: JSON.stringify({
      messages: [
        { content: ask.system, role: "system" },
        { content: `${ask.user}\n\n${INSTRUCTION}`, role: "user" },
      ],
      model: ask.model,
    }),
    headers: { authorization: `Bearer ${ask.key}`, "content-type": "application/json" },
    method: "POST",
  });
  const body: unknown = await response.json().catch(() => null);
  const text = (body as { choices?: { message?: { content?: unknown } }[] } | null)?.choices?.[0]
    ?.message?.content;
  if (!response.ok || typeof text !== "string") {
    throw new GenerateError(`OpenRouter ${response.status}: ${JSON.stringify(body)}`);
  }
  return text;
}

export type Options = {
  readonly corpus: string;
  readonly force: boolean;
  readonly jobs: number;
  readonly key: string;
  readonly model: string;
  readonly only: readonly string[];
  readonly prompts: readonly Prompt[];
};

export type Deps = {
  /** `overlord lavish <args>`'s stdout. */
  readonly lavish: (args: readonly string[]) => string;
  readonly fetcher: Fetch;
};

/** Generates the pages that are missing (or all, with `force`); the ids written. */
export async function generate(o: Options, deps: Deps): Promise<string[]> {
  const todo = o.prompts.filter(
    (p) =>
      (o.only.length === 0 || o.only.includes(p.id)) &&
      (o.force || !existsSync(join(o.corpus, `${p.id}.html`))),
  );
  const design = deps.lavish(["design"]);
  const playbooks = new Map(PLAYBOOKS.map((id) => [id, deps.lavish(["playbook", id])] as const));
  await mkdir(o.corpus, { recursive: true });
  const written: string[] = [];
  for (let at = 0; at < todo.length; at += o.jobs) {
    await Promise.all(
      todo.slice(at, at + o.jobs).map(async (p) => {
        const system = systemText(
          design,
          p.playbooks.map((id) => playbooks.get(id) ?? ""),
        );
        const reply = await complete(
          { key: o.key, model: o.model, system, user: p.prompt },
          deps.fetcher,
        );
        try {
          await writeFile(join(o.corpus, `${p.id}.html`), extractHtml(reply));
        } catch (e) {
          throw new GenerateError(`${p.id}: ${e instanceof Error ? e.message : String(e)}`, {
            cause: e,
          });
        }
        written.push(p.id);
      }),
    );
  }
  await writeFile(
    join(o.corpus, "manifest.json"),
    `${JSON.stringify({ model: o.model }, null, 2)}\n`,
  );
  return written.toSorted((a, b) => a.localeCompare(b));
}

function option(argv: readonly string[], name: string): string | undefined {
  const at = argv.indexOf(name);
  return at < 0 ? undefined : argv[at + 1];
}

/** `overlord lavish <args>` run for real; its stdout, or the failure. */
export function runLavish(overlord: string, args: readonly string[]): string {
  const ran = spawnSync(overlord, ["lavish", ...args], { encoding: "utf8" });
  if (ran.error !== undefined || ran.status !== 0) {
    throw new GenerateError(
      `${overlord} lavish ${args.join(" ")}: ${(ran.error?.message ?? ran.stderr).trim()}`,
    );
  }
  return ran.stdout;
}

export async function main(
  argv: readonly string[],
  env: Readonly<Record<string, string | undefined>>,
): Promise<number> {
  try {
    const key = env["OPENROUTER_API_KEY"];
    const model = option(argv, "--model");
    if (key === undefined || key === "") {
      throw new GenerateError("OPENROUTER_API_KEY is not set");
    }
    if (model === undefined) {
      throw new GenerateError("--model <openrouter model> is required");
    }
    const overlord = option(argv, "--overlord") ?? "overlord";
    const valued = new Set(["--model", "--overlord", "--jobs"]);
    const written = await generate(
      {
        corpus: join(HERE, "corpus"),
        force: argv.includes("--force"),
        jobs: Number(option(argv, "--jobs") ?? "4"),
        key,
        model,
        only: argv.filter((a, i) => !(a.startsWith("--") || valued.has(argv[i - 1] ?? ""))),
        prompts: parsePrompts(JSON.parse(await readFile(join(HERE, "prompts.json"), "utf8"))),
      },
      { fetcher: (url, init) => fetch(url, init), lavish: (args) => runLavish(overlord, args) },
    );
    console.log(`generate: ${written.length} page(s) written: ${written.join(", ")}`);
    return 0;
  } catch (e) {
    if (e instanceof GenerateError) {
      console.error(`generate: ${e.message}`);
      return 1;
    }
    throw e;
  }
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2), process.env));
}
````

- [x] **Step 5: Run the tests and the gates**

Run: `bun test scripts/lavish-eval/generate.test.ts && bun run check`
Expected: PASS, biome and tsc clean.

- [x] **Step 6: Commit**

```bash
git add scripts/lavish-eval/generate.ts scripts/lavish-eval/generate.test.ts scripts/lavish-eval/prompts.json
git commit -m "feat(lavish): the design eval's generator and its 20 prompts"
```

---

### Task 6: The live contract test

**Files:**
- Create: `crates/overlord/tests/it/lavish_live.rs`
- Modify: `crates/overlord/tests/it/lavish_support/mod.rs:476-489` (`deps_with`, `lavish_deps` through it), `crates/overlord/tests/it/main.rs:73` (`mod lavish_live;`)
- Test: `crates/overlord/tests/it/lavish_live.rs`

**Interfaces:**
- Consumes: `Lavish::new(&Env, Arc<dyn Clock>)`, `Lavish::at_version` and `Tools::of_at` (Task 1); `service::{publish, frame, end}`, `adapter::{health, health_of_any_version, ARTIFACT_CSP, SDK_TAG, SDK_MESSAGES_USED}`; `api_support::{Fixture, KEY, T0, app}`; `lavish_support::ticket_tree`; `web/src/features/artifacts/lavishProtocol.ts`; the install a recipe makes (`OVERLORD_LAVISH_ROOT`, `OVERLORD_LAVISH_VERSION`).
- Produces: `lavish_support::deps_with(fixture: &Fixture, lavish: Arc<Lavish>) -> ApiDeps`; the ignored test `lavish_live_answers_every_call_of_the_adapters_table`, whose stderr is one line per surface (`ok      <surface>: …`, `FAILED  <surface>: …`, `skipped <surface>: needs …`) and which fails naming the failed surfaces.

- [x] **Step 1: Write the failing test** — `crates/overlord/tests/it/lavish_live.rs`:

````rust
//! The installed lavish-axi against every call overlordd and `overlord lavish` make of it (spec §7's table), started
//! through the real `Lavish` runtime and driven through the real service and proxy. Ignored: it needs the install
//! `just lavish-contract` and `just lavish-upgrade-check` make (`OVERLORD_LAVISH_ROOT`, `OVERLORD_LAVISH_VERSION`) and
//! runs node. Skipped without them, failed under `OVERLORD_REQUIRE_LAVISH=1`. Each surface of the table is one line of the
//! report (`ok`, `FAILED` or `skipped`), so a version that breaks three of them names all three.

use crate::api_support::{Fixture, KEY, T0, app};
use crate::lavish_support::{deps_with, ticket_tree};

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use overlord::api::ApiDeps;
use overlord::api::auth::sessions::create_session;
use overlord::lavish::adapter;
use overlord::lavish::runtime::{Endpoint, Lavish};
use overlord::lavish::service::{self, Author, Ender, Scheme};
use overlord::lavish::store::ArtifactState;
use overlord::lavish::tools::Tools;
use overlord::tool_pins::{self, Kind};
use overlord_core::exec::{Call, Exec, Ran, RealExec};
use overlord_core::{Env, FixedClock};
use regex::Regex;
use tower::ServiceExt as _;

const START: &str = "server --port, and its environment";
const HEALTH: &str = "GET /health";
const SESSIONS: &str = "POST /api/sessions";
const CHROME: &str = "POST /api/<key>/chrome-loads/begin";
const LOAD: &str = "POST /api/<key>/artifact-loads/begin";
const PAGE: &str = "GET /artifact/<key>/index.html";
const ASSET: &str = "GET /artifact/<key>/<asset>";
const SDK: &str = "GET /sdk.js";
const TAG: &str = "the injected <script src=\"/sdk.js?…\"> tag";
const MESSAGES: &str = "the lavish: messages of sdk.js";
const SDK_QUIET: &str = "sdk.js: no network call, one absolute path";
const FIXTURES: &str = "the recorded fixtures";
const END: &str = "POST /api/end";
const IDLE_EXIT: &str = "exit once the last session ended";
const EXPORT: &str = "export <file> --out <path>";
const DESIGN: &str = "design";
const PLAYBOOK: &str = "playbook";
const OTHERS: &str = "libraries, --help";
const SHUTDOWN: &str = "POST /shutdown";

/// The page a worker would publish: a title, a form, an asset beside it.
const ARTIFACT: &str = r#"<!doctype html>
<html data-theme="overlord"><head><meta charset="utf-8"><title>Billing options</title></head>
<body><h1>Billing options</h1><p>Hello <b>world</b></p>
<form data-lavish-question><button type="button" onclick="window.lavish && window.lavish.queuePrompt && window.lavish.queuePrompt({prompt:'x',text:'y'})">go</button></form>
<img src="pic.svg"></body></html>
"#;
const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>"#;

/// The install a run is about: its root (`<root>/tools/lavish-axi-<version>/…`) and version.
struct Target {
    root: PathBuf,
    version: String,
}

impl Target {
    fn cli(&self) -> PathBuf {
        let pin = tool_pins::get(Kind::Npm, "lavish-axi").unwrap();
        self.root
            .join("tools")
            .join(format!("{}-{}", pin.name, self.version))
            .join(&pin.bins()[0])
    }
}

/// The install to test; when there is none, says why (or fails, under `OVERLORD_REQUIRE_LAVISH=1`).
fn target() -> Option<Target> {
    let required = std::env::var("OVERLORD_REQUIRE_LAVISH").as_deref() == Ok("1");
    let found = match (
        std::env::var("OVERLORD_LAVISH_ROOT"),
        std::env::var("OVERLORD_LAVISH_VERSION"),
    ) {
        (Ok(root), Ok(version)) => {
            let target = Target {
                root: PathBuf::from(root),
                version,
            };
            let cli = target.cli();
            if cli.is_file() {
                Ok(target)
            } else {
                Err(format!("{} is not there", cli.display()))
            }
        }
        _ => Err("OVERLORD_LAVISH_ROOT and OVERLORD_LAVISH_VERSION are not set".to_owned()),
    };
    match found {
        Ok(target) => Some(target),
        Err(why) => {
            assert!(
                !required,
                "OVERLORD_REQUIRE_LAVISH=1 but {why}: run `just lavish-contract`"
            );
            eprintln!("skipped: {why}");
            None
        }
    }
}

/// One line per surface, and the surfaces that failed.
#[derive(Default)]
struct Report {
    lines: Vec<String>,
    failed: Vec<String>,
}

impl Report {
    fn check(&mut self, surface: &str, result: Result<String, String>) {
        match result {
            Ok(note) => self.lines.push(format!("ok      {surface}: {note}")),
            Err(why) => {
                self.lines.push(format!("FAILED  {surface}: {why}"));
                self.failed.push(surface.to_owned());
            }
        }
    }

    fn skip(&mut self, surfaces: &[&str], needs: &str) {
        for surface in surfaces {
            self.lines.push(format!("skipped {surface}: needs {needs}"));
        }
    }

    fn finish(self, version: &str) {
        eprintln!("lavish-axi {version}, against the adapter's table:\n{}", self.lines.join("\n"));
        assert!(
            self.failed.is_empty(),
            "lavish-axi {version} no longer answers {} surface(s) of the adapter's table (spec §7): {}",
            self.failed.len(),
            self.failed.join("; ")
        );
    }
}

struct Live {
    target: Target,
    env: Env,
    fixture: Fixture,
    deps: ApiDeps,
    router: Router,
    lavish: Arc<Lavish>,
    tree: tempfile::TempDir,
}

fn live(target: Target) -> Live {
    let fixture = Fixture::new();
    let env = Env::process()
        .with("OVERLORD_ROOT", target.root.to_string_lossy())
        .with(
            "OVERLORD_STATE_DIR",
            fixture.world.state_dir().to_string_lossy(),
        );
    let lavish = Arc::new(Lavish::new(&env, Arc::new(FixedClock::new(T0))).at_version(&target.version));
    // Two sets of deps over one runtime: the router takes its own, the service calls borrow the other.
    let deps = deps_with(&fixture, Arc::clone(&lavish));
    let router = app(deps_with(&fixture, Arc::clone(&lavish)));
    let tree = ticket_tree(&fixture);
    Live {
        target,
        env,
        fixture,
        deps,
        router,
        lavish,
        tree,
    }
}

async fn fetch(router: &Router, path: &str) -> (StatusCode, HeaderMap, String) {
    let mut req = Request::builder()
        .method(Method::GET)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))));
    let res = router.clone().oneshot(req).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, headers, String::from_utf8_lossy(&bytes).into_owned())
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
}

async fn start(live: &Live, report: &mut Report) -> Option<Endpoint> {
    let endpoint = match live.lavish.ensure().await {
        Ok(endpoint) => endpoint,
        Err(e) => {
            report.check(START, Err(e.message().to_owned()));
            return None;
        }
    };
    report.check(START, Ok(format!("ready on 127.0.0.1:{}", endpoint.port)));
    let ours = std::fs::canonicalize(live.fixture.world.state_dir().join("lavish")).ok();
    let health = adapter::health(live.lavish.http(), endpoint.port, &live.target.version)
        .await
        .and_then(|h| {
            let held = std::fs::canonicalize(&h.state_dir).ok();
            if held.is_some() && held == ours {
                Ok(format!(
                    "{} on 127.0.0.1 alone, its state in {}",
                    h.version, h.state_dir
                ))
            } else {
                Err(format!("its state_dir {:?} is not ours ({ours:?})", h.state_dir))
            }
        });
    report.check(HEALTH, health);
    Some(endpoint)
}

/// The artifact's folder in the ticket's worktree, as a worker keeps one: `.lavish/billing/index.html` and its asset.
fn write_artifact(live: &Live) -> PathBuf {
    let file = live.tree.path().join(".lavish/billing/index.html");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, ARTIFACT).unwrap();
    std::fs::write(file.with_file_name("pic.svg"), ICON).unwrap();
    file
}

/// What a frame of the published artifact is: its id and the path the viewer's iframe loads.
struct Framed {
    id: String,
    src: String,
}

async fn publish_and_frame(live: &Live, file: &Path, report: &mut Report) -> Option<Framed> {
    let author = Author {
        workspace: KEY.into(),
        session: "Ann".into(),
    };
    let published = match service::publish(&live.deps, &author, file.to_str().unwrap()).await {
        Ok(published) => published,
        Err(e) => {
            report.check(SESSIONS, Err(e.to_string()));
            return None;
        }
    };
    report.check(SESSIONS, Ok(format!("opened as {}", published.id)));
    let (_cookie, web) = create_session(&live.fixture.open_db(), "loup", T0).unwrap();
    match service::frame(&live.deps, KEY, &published.id, Scheme::Light, &web.id).await {
        Ok(framed) => {
            report.check(CHROME, Ok("a handoff token".to_owned()));
            report.check(LOAD, Ok(format!("revision {}", framed.revision)));
            Some(Framed {
                id: published.id,
                src: framed.src,
            })
        }
        Err(e) => {
            // `adapter::handshake` names the handoff in its own failure; anything else is the load's.
            let why = e.to_string();
            if why.contains("handoff") {
                report.check(CHROME, Err(why));
            } else {
                report.check(CHROME, Ok("a handoff token".to_owned()));
                report.check(LOAD, Err(why));
            }
            None
        }
    }
}

/// The paths a page's `src` and `href` attributes name that start with `/`.
fn absolute_paths(html: &str) -> Vec<String> {
    let mut found = Vec::new();
    for attribute in ["src=\"/", "href=\"/"] {
        for (at, _) in html.match_indices(attribute) {
            let start = at + attribute.len() - 1;
            let end = html[start..].find('"').map_or(html.len(), |n| start + n);
            found.push(html[start..end].to_owned());
        }
    }
    found
}

/// The SDK tag moved under the capability, then the theme and the bridge, and no other absolute path in the page.
fn tag_rewritten(body: &str, cap: &str) -> Result<String, String> {
    let sdk = format!("<script src=\"/lavish/v/{cap}/sdk.js?");
    let theme = format!(
        "<link rel=\"stylesheet\" href=\"/lavish/v/{cap}/_overlord/theme.css\"><script src=\"/lavish/v/{cap}/_overlord/bridge.js\"></script>"
    );
    if body.matches(&sdk).count() != 1 || body.contains("src=\"/sdk.js") {
        return Err(format!(
            "the page does not hold exactly one `{sdk}` (lavish no longer injects `{}`)",
            adapter::SDK_TAG
        ));
    }
    let after = &body[body.find(&sdk).unwrap()..];
    let close = after.find("</script>").map_or(0, |n| n + "</script>".len());
    if !after[close..].starts_with(&theme) {
        return Err("the theme and the bridge do not follow the SDK tag".to_owned());
    }
    let own = format!("/lavish/v/{cap}/");
    let stray: Vec<String> = absolute_paths(body)
        .into_iter()
        .filter(|path| !path.starts_with(&own))
        .collect();
    if stray.is_empty() {
        Ok("one SDK tag moved, the theme and the bridge after it, no other absolute path".to_owned())
    } else {
        Err(format!(
            "lavish injects absolute paths the proxy does not serve: {stray:?}"
        ))
    }
}

/// Through the proxy: the page, an asset and the SDK; the SDK's text for the next checks.
async fn proxy(live: &Live, framed: &Framed, report: &mut Report) -> Option<String> {
    let rest = framed.src.strip_prefix("/lavish/v/").unwrap_or_default();
    let mut parts = rest.split('/');
    let cap = parts.next().unwrap_or_default().to_owned();
    let key = parts.nth(1).unwrap_or_default().to_owned();
    let (status, headers, body) = fetch(&live.router, &framed.src).await;
    let csp = format!("{}; frame-ancestors 'self'", adapter::ARTIFACT_CSP);
    report.check(
        PAGE,
        if status == StatusCode::OK
            && header(&headers, "content-type").starts_with("text/html")
            && header(&headers, "content-security-policy") == csp
            && headers.get("set-cookie").is_none()
            && body.contains("Hello <b>world</b>")
        {
            Ok("200, lavish's own sandbox policy, no cookie".to_owned())
        } else {
            Err(format!(
                "{status}, content-type {:?}, policy {:?} (wanted {csp:?}), set-cookie {:?}",
                header(&headers, "content-type"),
                header(&headers, "content-security-policy"),
                headers.get("set-cookie")
            ))
        },
    );
    report.check(TAG, tag_rewritten(&body, &cap));
    let (status, headers, icon) =
        fetch(&live.router, &format!("/lavish/v/{cap}/artifact/{key}/pic.svg")).await;
    report.check(
        ASSET,
        if status == StatusCode::OK
            && header(&headers, "content-type").starts_with("image/svg")
            && icon.contains("<svg")
        {
            Ok("200 image/svg+xml".to_owned())
        } else {
            Err(format!("{status}, content-type {:?}", header(&headers, "content-type")))
        },
    );
    let tag = format!("<script src=\"/lavish/v/{cap}/sdk.js?");
    let Some(at) = body.find(&tag) else {
        report.skip(&[SDK], TAG);
        return None;
    };
    let from = at + "<script src=\"".len();
    let url = body[from..]
        .split('"')
        .next()
        .unwrap_or_default()
        .replace("&amp;", "&");
    let (status, headers, sdk) = fetch(&live.router, &url).await;
    let ok = status == StatusCode::OK
        && header(&headers, "content-type").contains("javascript")
        && header(&headers, "content-security-policy").starts_with("sandbox ")
        && !sdk.is_empty();
    report.check(
        SDK,
        if ok {
            Ok(format!("200, {} bytes", sdk.len()))
        } else {
            Err(format!("{status}, content-type {:?}", header(&headers, "content-type")))
        },
    );
    ok.then_some(sdk)
}

fn lavish_messages(text: &str) -> BTreeSet<String> {
    Regex::new(r"lavish:[A-Za-z]+")
        .unwrap()
        .find_iter(text)
        .map(|m| m.as_str().to_owned())
        .collect()
}

/// What the viewer's `lavishProtocol.ts` names: every lavish message type of the browser lives there.
fn viewer_messages() -> Result<BTreeSet<String>, String> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/src/features/artifacts/lavishProtocol.ts");
    std::fs::read_to_string(&file)
        .map(|text| lavish_messages(&text))
        .map_err(|e| format!("{}: {e}", file.display()))
}

/// The SDK still speaks what the adapter and the viewer rely on, and still makes no call of its own.
fn sdk_checks(sdk: &str, live: &Live, report: &mut Report) {
    let found = lavish_messages(sdk);
    let needed = viewer_messages().map(|mut viewer| {
        viewer.extend(adapter::SDK_MESSAGES_USED.iter().map(|m| (*m).to_owned()));
        viewer
    });
    report.check(
        MESSAGES,
        needed.and_then(|needed| {
            let missing: Vec<&String> = needed.difference(&found).collect();
            if missing.is_empty() {
                Ok(format!("all {} types the adapter and the viewer use are in it", needed.len()))
            } else {
                Err(format!("sdk.js no longer holds {missing:?}"))
            }
        }),
    );
    let paths: BTreeSet<String> = Regex::new(r#"["'`](/[A-Za-z][A-Za-z0-9_./-]*)"#)
        .unwrap()
        .captures_iter(sdk)
        .map(|c| c[1].to_owned())
        .collect();
    let calls: Vec<&str> = ["fetch(", "XMLHttpRequest", "WebSocket", "EventSource", "sendBeacon"]
        .into_iter()
        .filter(|call| sdk.contains(call))
        .collect();
    report.check(
        SDK_QUIET,
        if calls.is_empty() && paths == BTreeSet::from(["/whiteboard-frame".to_owned()]) {
            Ok("no network primitive; `/whiteboard-frame` its one absolute path".to_owned())
        } else {
            Err(format!(
                "it now calls {calls:?} and names the absolute paths {paths:?}: the viewer's frame would reach them through the proxy or not at all"
            ))
        },
    );
    let recorded = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/lavish")
        .join(&live.target.version)
        .join("sdk-message-types.json");
    report.check(
        FIXTURES,
        match std::fs::read_to_string(&recorded) {
            Err(_) => Ok(format!(
                "no recording for {} yet: `just lavish-record` after the pin moves",
                live.target.version
            )),
            Ok(text) => serde_json::from_str::<Vec<String>>(&text)
                .map_err(|e| format!("{}: {e}", recorded.display()))
                .and_then(|list| {
                    let recorded: BTreeSet<String> = list.into_iter().collect();
                    if recorded == found {
                        Ok(format!("sdk-message-types.json is current ({} types)", found.len()))
                    } else {
                        Err(format!(
                            "sdk-message-types.json differs from the live SDK by {:?}: run `just lavish-record`",
                            recorded.symmetric_difference(&found).collect::<Vec<_>>()
                        ))
                    }
                }),
        },
    );
}

/// `POST /api/end`, then lavish's own exit once its last session ended, which the runtime's accounting counts as clean.
async fn end(live: &Live, framed: &Framed, endpoint: &Endpoint, report: &mut Report) {
    match service::end(&live.deps, KEY, &framed.id, Ender::User).await {
        Ok(artifact) if artifact.state == ArtifactState::Ended => {
            report.check(END, Ok(format!("{} ended", framed.id)));
        }
        Ok(artifact) => {
            report.check(END, Err(format!("the artifact is {:?}, not ended", artifact.state)));
            return;
        }
        Err(e) => {
            report.check(END, Err(e.to_string()));
            return;
        }
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut exited = false;
    while Instant::now() < deadline {
        let up = adapter::health_of_any_version(live.lavish.http(), endpoint.port).await;
        if up.is_err() && live.lavish.running().is_none() {
            exited = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    report.check(
        IDLE_EXIT,
        if exited {
            Ok("it exited by itself and the runtime saw a clean exit".to_owned())
        } else {
            Err("it was still running, or unseen as gone, 10 s after its last session ended".to_owned())
        },
    );
}

/// `node <cli.mjs> <args>` as `overlord lavish` runs it: the environment `Tools::env` gives and nothing else.
fn lavish_command(live: &Live, args: &[&str]) -> Result<Ran, String> {
    let exec = RealExec::new(Env::empty());
    let tools = Tools::of_at(&live.env, &exec, &live.target.version).map_err(|e| e.message().to_owned())?;
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let mut call = Call::new(tools.argv(&args)).timeout(Duration::from_secs(120));
    for (name, value) in tools.env() {
        call = call.env_add(&name, value);
    }
    Ok(exec.run(&call))
}

/// Exit 0, and every word in `wants` still in the output.
fn says(ran: Result<Ran, String>, wants: &[&str]) -> Result<String, String> {
    let ran = ran?;
    if ran.code != 0 {
        return Err(format!("exit {}: {}{}", ran.code, ran.err.trim(), ran.out.trim()));
    }
    for want in wants {
        if !ran.out.contains(want) {
            return Err(format!("its output no longer holds `{want}`"));
        }
    }
    Ok(format!("exit 0, {} bytes", ran.out.len()))
}

/// What the wrapper and the archive run: `design`, `playbook`, `export`, `libraries`, `--help`.
fn commands(live: &Live, file: &Path, report: &mut Report) {
    report.check(
        DESIGN,
        says(
            lavish_command(live, &["design"]),
            &["playbook_router", "cdn_snippet", "cdn_urls", "https://cdn.jsdelivr.net/npm/@tailwindcss/browser@"],
        ),
    );
    let input = says(
        lavish_command(live, &["playbook", "input"]),
        &["data-lavish-question", "queuePrompt"],
    );
    let unknown = lavish_command(live, &["playbook", "no-such-playbook"]);
    report.check(
        PLAYBOOK,
        input.and_then(|said| match unknown {
            Ok(ran) if ran.code != 0 => Ok(format!("`input`: {said}; an unknown id exits {}", ran.code)),
            Ok(_) => Err("an unknown playbook id exits 0: the wrapper prints a design block above an error".to_owned()),
            Err(why) => Err(why),
        }),
    );
    let out = live.tree.path().join("exported.html");
    let exported = says(
        lavish_command(
            live,
            &["export", file.to_str().unwrap(), "--out", out.to_str().unwrap()],
        ),
        &["unresolved_local_assets: 0"],
    )
    .and_then(|said| {
        let text = std::fs::read_to_string(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        if text.contains("data:image/svg+xml") {
            Ok(format!("{said}; the asset is inlined"))
        } else {
            Err("the exported file does not inline pic.svg".to_owned())
        }
    });
    report.check(EXPORT, exported);
    report.check(
        OTHERS,
        says(lavish_command(live, &["--help"]), &[]).and_then(|help| {
            says(lavish_command(live, &["libraries"]), &[]).map(|libraries| format!("{help}; {libraries}"))
        }),
    );
}

/// `POST /shutdown`: a fresh server stops through it, before the runtime's SIGTERM step (2 s).
async fn shutdown(live: &Live, report: &mut Report) {
    let endpoint = match live.lavish.ensure().await {
        Ok(endpoint) => endpoint,
        Err(e) => {
            report.check(SHUTDOWN, Err(format!("no server to stop: {}", e.message())));
            return;
        }
    };
    let started = Instant::now();
    live.lavish.shutdown().await;
    let took = started.elapsed();
    let gone = adapter::health_of_any_version(live.lavish.http(), endpoint.port)
        .await
        .is_err();
    report.check(
        SHUTDOWN,
        if gone && took < Duration::from_millis(1500) {
            Ok(format!("stopped in {} ms", took.as_millis()))
        } else if gone {
            Err(format!("it stopped only after {} ms: the signal did, `/shutdown` did not", took.as_millis()))
        } else {
            Err("it still answers after the shutdown".to_owned())
        },
    );
}

#[ignore = "runs the real lavish-axi: just lavish-contract"]
#[tokio::test(flavor = "multi_thread")]
async fn lavish_live_answers_every_call_of_the_adapters_table() {
    let Some(target) = target() else {
        return;
    };
    let live = live(target);
    let file = write_artifact(&live);
    let mut report = Report::default();
    let served = [PAGE, ASSET, SDK, TAG, MESSAGES, SDK_QUIET, FIXTURES, END, IDLE_EXIT];
    match start(&live, &mut report).await {
        None => report.skip(&[&[SESSIONS, CHROME, LOAD][..], &served[..]].concat(), START),
        Some(endpoint) => match publish_and_frame(&live, &file, &mut report).await {
            None => report.skip(&served, "an artifact that is open and framed"),
            Some(framed) => {
                match proxy(&live, &framed, &mut report).await {
                    Some(sdk) => sdk_checks(&sdk, &live, &mut report),
                    None => report.skip(&[MESSAGES, SDK_QUIET, FIXTURES], SDK),
                }
                end(&live, &framed, &endpoint, &mut report).await;
            }
        },
    }
    commands(&live, &file, &mut report);
    shutdown(&live, &mut report).await;
    live.lavish.shutdown().await;
    report.finish(&live.target.version);
}
````

In `crates/overlord/tests/it/main.rs`, after `mod lavish_cli;` add `mod lavish_live;`.

- [x] **Step 2: Run it to verify it fails**

Run: `cargo nextest run --locked -p overlord --test it --run-ignored only -E 'test(lavish_live)'`
Expected: FAIL to compile: no function `deps_with` in `lavish_support`.

- [x] **Step 3: Write the helper**

In `crates/overlord/tests/it/lavish_support/mod.rs`, replace `lavish_deps` (the doc comment and function, lines 476-489) with:

```rust
/// The API's deps over `fixture` with the web app at its origin and `lavish` as the runtime.
pub fn deps_with(fixture: &Fixture, lavish: Arc<Lavish>) -> ApiDeps {
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web(true));
    deps.lavish = lavish;
    deps
}

/// [`deps_with`] a lavish started through `spawner`.
pub fn lavish_deps(fixture: &Fixture, spawner: Arc<FakeSpawner>) -> ApiDeps {
    let env = lavish_root(&fixture.world);
    deps_with(
        fixture,
        Arc::new(Lavish::with(
            &env,
            Arc::new(FixedClock::new(T0)),
            node_exec(),
            spawner,
            quick(),
        )),
    )
}
```

- [x] **Step 4: Run the tests that use the helper, and the new one skipped**

Run: `cargo nextest run --locked -p overlord --test it -E 'test(/lavish/)'`
Expected: PASS (the ignored test is listed as skipped; `lavish_proxy`, `lavish_service` and the rest are unchanged in behaviour).

- [x] **Step 5: Run it for real against the pin**

Run:

```bash
root=$(mktemp -d)
OVERLORD_ROOT="$root" cargo run --locked -q -p overlord --bin overlord -- doctor --host --fix --tool lavish-axi | head -1
OVERLORD_REQUIRE_LAVISH=1 OVERLORD_LAVISH_ROOT="$root" OVERLORD_LAVISH_VERSION=0.1.100 \
  cargo nextest run --locked -p overlord --test it --run-ignored only --no-capture -E 'test(lavish_live)'
rm -rf "$root"
```

Expected: the first command prints `fixed: lavish-axi 0.1.100 installed in …`; the test prints 19 `ok` lines (`server --port, and its environment`, `GET /health`, `POST /api/sessions`, both handshake calls, the page, the asset, `sdk.js`, the tag, the messages, `sdk.js: no network call…`, the recorded fixtures, `POST /api/end`, the exit, `export`, `design`, `playbook`, `libraries, --help`, `POST /shutdown`) and PASSES. A `FAILED` line on the pin is a real finding (a premise of this plan or of PR 2 is wrong about 0.1.100): fix the assertion only when the evidence in "Facts read from the code" proves the assertion, not lavish, wrong; otherwise report it. Then break one thing on purpose to see the report name it: run the same command with `OVERLORD_LAVISH_VERSION=0.1.99` (not installed there): it must skip, or fail under `OVERLORD_REQUIRE_LAVISH=1` with "run `just lavish-contract`", and nothing is left running (`pgrep -fl 'lavish-axi.*server'` prints nothing).

- [x] **Step 6: Commit**

```bash
git add crates/overlord/tests/it/lavish_live.rs crates/overlord/tests/it/lavish_support/mod.rs crates/overlord/tests/it/main.rs
git commit -m "test(lavish): the live contract, one report line per surface of the adapter's table"
```

---

### Task 7: The recipes

**Files:**
- Modify: `justfile` (after `lavish-pin`; `test`'s side group)
- Test: running each recipe (Step 3 to 7)

**Interfaces:**
- Consumes: Tasks 1 to 6; `scripts/lavish-record.sh`, `scripts/lavish-install.ts`, `scripts/lavish-eval/{lint,generate}.ts`; the `web-install` recipe.
- Produces: `just lavish-record`, `just lavish-contract [version]`, `just lavish-upgrade-check <version>`, `just lavish-lint [args]`, `just lavish-design-eval [model]`, and the private `_lavish-install <root> [version]`; `just test` runs the lint's and generator's bun tests.

- [x] **Step 1: Add the recipes** — in `justfile`, directly after the `lavish-pin` recipe (the two lines `lavish-pin version:` / `    bun scripts/lavish-pin.ts {{ quote(version) }}`), add:

```just

# lavish-axi <version> (default: the pin) into <root>. The pin goes through `overlord doctor --host --fix --tool lavish-axi`,
# the installer every Overlord host runs; any other version through scripts/lavish-install.ts, from a lockfile npm
# generates now, with nothing under packaging/ touched. The doctor's exit code also reports tools that have nothing to do
# with lavish (a missing hard tool in the temporary root), so what is checked is the install itself.
[private]
_lavish-install root version="":
    #!/usr/bin/env bash
    set -euo pipefail
    root={{ quote(root) }} version={{ quote(version) }}
    pin=$(awk '$1 == "npm" && $2 == "lavish-axi" { print $3 }' packaging/pins.lock)
    if [ -z "$version" ] || [ "$version" = "$pin" ]; then
      OVERLORD_ROOT="$root" cargo run --locked -q -p overlord --bin overlord -- doctor --host --fix --tool lavish-axi || true
      [ -f "$root/tools/lavish-axi-$pin/node_modules/lavish-axi/dist/cli.mjs" ] || { echo "_lavish-install: lavish-axi $pin was not installed" >&2; exit 1; }
    else
      bun scripts/lavish-install.ts "$version" "$root"
    fi

[doc("Re-record crates/overlord/tests/fixtures/lavish/<pinned version>/ from the pin, installed into a temporary root (scripts/lavish-record.sh); review the diff, a changed route, message or injected tag shows there first")]
lavish-record:
    #!/usr/bin/env bash
    set -euo pipefail
    root=$(mktemp -d)
    trap 'rm -rf "$root"' EXIT
    {{ quote(just_executable()) }} --justfile {{ quote(justfile()) }} _lavish-install "$root"
    OVERLORD_ROOT="$root" scripts/lavish-record.sh

[doc("The live contract: lavish-axi <version> (default: the pin), installed into a temporary root and started through overlordd's own runtime, answers every call of the adapter's table; one ok/FAILED line per surface. Needs node, npm and the network")]
lavish-contract version="":
    #!/usr/bin/env bash
    set -euo pipefail
    root=$(mktemp -d)
    trap 'rm -rf "$root"' EXIT
    version={{ quote(version) }}
    [ -n "$version" ] || version=$(awk '$1 == "npm" && $2 == "lavish-axi" { print $3 }' packaging/pins.lock)
    {{ quote(just_executable()) }} --justfile {{ quote(justfile()) }} _lavish-install "$root" "$version"
    OVERLORD_REQUIRE_LAVISH=1 OVERLORD_LAVISH_ROOT="$root" OVERLORD_LAVISH_VERSION="$version" \
      cargo nextest run --locked -p overlord --test it --run-ignored only --no-capture -E 'test(lavish_live)'

[doc("Judge a candidate lavish-axi <version> with the pin unchanged: the live contract, then the design lint against its packaged Tailwind and daisyUI; the FAILED lines name each surface of the adapter's table it broke")]
lavish-upgrade-check version:
    #!/usr/bin/env bash
    set -uo pipefail
    just={{ quote(just_executable()) }} file={{ quote(justfile()) }} version={{ quote(version) }}
    root=$(mktemp -d)
    trap 'rm -rf "$root"' EXIT
    "$just" --justfile "$file" _lavish-install "$root" "$version" || exit 1
    status=0
    echo "== lavish-upgrade-check: the live contract, lavish-axi $version =="
    OVERLORD_REQUIRE_LAVISH=1 OVERLORD_LAVISH_ROOT="$root" OVERLORD_LAVISH_VERSION="$version" \
      cargo nextest run --locked -p overlord --test it --run-ignored only --no-capture -E 'test(lavish_live)' || status=1
    echo "== lavish-upgrade-check: the design lint, against lavish-axi $version =="
    OVERLORD_ROOT="$root" "$just" --justfile "$file" lavish-lint || status=1
    if [ "$status" -eq 0 ]; then echo "lavish-upgrade-check: lavish-axi $version: ok"; else echo "lavish-upgrade-check: lavish-axi $version: FAILED (the FAILED lines above name the surfaces)"; fi
    exit "$status"

# OVERLORD_ROOT names the install whose Tailwind and daisyUI answer the page's CDN links (default: the runtime's).
[doc("The design lint: scripts/lavish-eval's good/, corpus/ and bad/ pages against the design block's rules (colours, fonts, gradients, emoji, theme, forms, whiteboard, overflow at 390, 900 and 1440 px in web's chromium); no key, no network at lint time; `--static` skips the browser")]
lavish-lint *args: web-install
    cd web && bunx playwright install chromium
    bun scripts/lavish-eval/lint.ts {{ args }}

[doc("The design eval: one model call per prompt of scripts/lavish-eval/prompts.json through OpenRouter (OPENROUTER_API_KEY exported), `overlord lavish design` and the playbooks as the system text; the pages go to scripts/lavish-eval/corpus/, then the lint judges them")]
lavish-design-eval model="deepseek/deepseek-v4.1-flash-1017":
    #!/usr/bin/env bash
    set -euo pipefail
    just={{ quote(just_executable()) }} file={{ quote(justfile()) }}
    root=$(mktemp -d)
    trap 'rm -rf "$root"' EXIT
    "$just" --justfile "$file" _lavish-install "$root"
    cargo build --locked -q -p overlord --bin overlord
    export OVERLORD_ROOT="$root"
    bun scripts/lavish-eval/generate.ts --model {{ quote(model) }} --overlord "${CARGO_TARGET_DIR:-{{justfile_directory()}}/target}/debug/overlord"
    "$just" --justfile "$file" lavish-lint
```

- [x] **Step 2: Run the lavish bun tests inside `just test`** — in the `test` recipe's side group, directly after the `launcher.test.sh` line (`      /bin/bash "{{justfile_directory()}}/packaging/macos/app/launcher.test.sh"`) add:

```just
      # The lavish design lint, the eval's generator (a fake model) and the candidate install (a fake npm): bun alone, no browser and no network.
      (cd "{{justfile_directory()}}" && bun test scripts/lavish-eval scripts/lavish-install.test.ts)
```

and extend the comment line above the group's first command if it lists what runs (it names the omp extensions, `supervise.sh` and `launcher.sh`; add "and the lavish lint's and generator's bun tests").

- [x] **Step 3: `just --list` shows them**

Run: `just --list | grep -E 'lavish|_lavish'`
Expected: `lavish-contract`, `lavish-design-eval`, `lavish-lint`, `lavish-pin`, `lavish-record`, `lavish-upgrade-check` with their docs; `_lavish-install` is not listed (private).

- [x] **Step 4: `just lavish-record` leaves the fixtures as they were**

Run: `just lavish-record && git status --short crates/overlord/tests/fixtures/lavish`
Expected: `recorded lavish-axi 0.1.100 into …/fixtures/lavish/0.1.100`, and no changed file (the script normalises key, token, process and state ids). A change is a real drift of the pin: show the diff in the result.

- [x] **Step 5: `just lavish-contract` and `just lavish-upgrade-check` on the pin**

Run: `just lavish-contract` then `just lavish-upgrade-check 0.1.100`
Expected: the surface lines and PASS; the second also prints the lint's `ok` lines, `lavish-lint: 8 rules, all pages agree` and `lavish-upgrade-check: lavish-axi 0.1.100: ok`. (A version other than the pin goes through `scripts/lavish-install.ts`: Step 7.)

- [x] **Step 6: `just test` still passes, with the bun tests beside it**

Run: `RS_TEST_BUDGET=180 just test`
Expected: PASS; the side group's output shows `bun test` over `scripts/lavish-eval` and `scripts/lavish-install.test.ts` (the overflow measure returns early without chromium on a runner that has none).

- [x] **Step 7: A candidate that is not the pin**

Run: `npm view lavish-axi version` and, if it prints a version other than `0.1.100`, `just lavish-upgrade-check <that version>`; else `npm view lavish-axi versions --json | tail -5` and take an older published one.
Expected: the install goes through `scripts/lavish-install.ts` (its path printed), `git status --short packaging` stays empty, and the report either passes or names the surfaces that version broke. Put that output in the task's result: it is the first real use of the recipe, and a real finding for the user whichever way it goes (do not commit anything for it).

- [x] **Step 8: Commit**

```bash
git add justfile
git commit -m "feat(lavish): just lavish-record, lavish-contract, lavish-upgrade-check, lavish-lint and lavish-design-eval"
```

---

### Task 8: README, and where the lint runs

**Files:**
- Modify: `README.md` ("Requirements" after step 2 of "Bump the lavish pin"; "Develop and test" table and CI paragraph)

**Interfaces:**
- Consumes: Task 7's recipes; PR 7's list "1." and "2." under `**Bump the lavish pin**`.
- Produces: README text only.

- [x] **Step 1: Read the list as it stands** — `grep -n 'Bump the lavish pin' -A 12 README.md`. Steps 1 and 2 are PR 7's: do not rewrite them. If the list is absent (PR 7 not merged), add the whole four-step list, copying steps 1 and 2 from `docs/plans/2026-12-06-lavish-archive.md`, Task 5, Step 2.

- [x] **Step 2: Append steps 3 and 4** directly after step 2:

```markdown
3. `just lavish-upgrade-check <version>` installs that version into a temporary root (nothing under `packaging/` changes, so
   it may run before step 1) and judges it twice. The live contract starts it through overlordd's own runtime and runs
   every call the adapter and `overlord lavish` make of it, printing one `ok`, `FAILED` or `skipped` line per surface of
   the adapter's table (`crates/overlord/src/lavish/adapter.rs`, spec §7): the health answer, the session and load
   handshakes, the page, an asset and `sdk.js` through the proxy, the injected tag, the SDK's message types (against the
   adapter's list and the viewer's `lavishProtocol.ts`), `end` and the exit that follows, `export`, `design`,
   `playbook`, `libraries`, `--help`, `/shutdown`. Then the design lint runs against that version's own packaged
   Tailwind and daisyUI. It needs node, npm and the network; `just lavish-contract [version]` runs the first half alone.
4. `just lavish-record` records the pin's answers into `crates/overlord/tests/fixtures/lavish/<version>/` (it installs
   the pin into a temporary root). Move the old version's folder: `grep -rn 'fixtures/lavish/' crates/` names the two
   paths that spell the version (`adapter.rs`'s `fixture!` and `lavish_support`'s `PAGE`), and the web test reads the
   folder of the `npm lavish-axi` row. Review the diff: a changed route, message or injected tag shows there first.
```

- [x] **Step 3: Add the recipes to "Develop and test"** — in the table, after the `just evals-test` row:

```markdown
| `just lavish-lint [--static]` | the design lint: `scripts/lavish-eval/`'s `good/`, `corpus/` and `bad/` pages against the rules of `packaging/lavish/design-block.md` (colours, fonts, gradients, emoji, theme, forms, the whiteboard opt-in, and sideways overflow at 390, 900 and 1440 px in web's chromium, with the Overlord theme injected and lavish's packaged Tailwind and daisyUI answering the CDN links: no key, no network at lint time); a page of `bad/` must fail its own rule and no other |
| `just lavish-design-eval [model]` | one OpenRouter call per prompt of `scripts/lavish-eval/prompts.json` (`OPENROUTER_API_KEY` exported), the system text what `overlord lavish design` and the matching playbooks print; the pages land in `scripts/lavish-eval/corpus/`, then `lavish-lint` |
| `just lavish-contract [version]` | the live contract of lavish-axi (the pin by default) against overlordd's runtime, service and proxy: ignored tests run with `OVERLORD_REQUIRE_LAVISH=1`, node, npm and the network |
| `just lavish-upgrade-check <version>` | `lavish-contract` and `lavish-lint` against a candidate version, the pin unchanged |
| `just lavish-record` | re-records the recorded fixtures from the pin |
```

and, in the `just test` row, after "`packaging/macos/app/launcher.test.sh`", add "and the lavish lint's and generator's bun tests (`scripts/lavish-eval`, `scripts/lavish-install.ts`)".

- [x] **Step 4: Say where each runs, in the CI paragraph** — after the sentence ending "overlord runs none itself." add:

```markdown
The lavish checks split by what they need. `just test` (so the `rust` job) runs the lint's static rules over the committed
pages, the generator against a fake model and the candidate install against a fake npm: bun only, a second of work, nothing
downloaded. `just lavish-lint` itself (the overflow measure needs web's chromium, a download the `web` job never makes, and
the pinned lavish install from npm) and `just lavish-contract` (node, npm and the network, like `just test-omp` needs omp)
run by hand and inside `just lavish-upgrade-check`: before a pin bump, and after a change to the design block, the lint or
the corpus.
```

- [x] **Step 5: Check the names** — `grep -n 'lavish-upgrade-check\|lavish-record\|lavish-contract\|lavish-lint\|lavish-design-eval' README.md` and `grep -rn 'fixtures/lavish/' crates/ | head`.
Expected: every recipe appears in the README, and the two `fixtures/lavish/` sites the step names exist.

- [x] **Step 6: Commit**

```bash
git add README.md
git commit -m "docs(lavish): pin bump steps 3 and 4, the lint and contract recipes, and where each runs"
```

---

### Task 9: Generate the corpus, and the whole PR green

**Files:**
- Create: `scripts/lavish-eval/corpus/*.html`, `scripts/lavish-eval/corpus/manifest.json` (when a key exists)

**Interfaces:**
- Consumes: Tasks 1 to 8; `OPENROUTER_API_KEY` if the environment has one.
- Produces: the committed corpus, or the statement that none was generated.

- [x] **Step 1: Is there a key?** — `[ -n "${OPENROUTER_API_KEY:-}" ] && echo key || echo none`.

- [ ] **Step 2a: With a key** — run `just lavish-design-eval` (the default model, `deepseek/deepseek-v4.1-flash-1017`, is the one `skills/workspace-create/evals/ratchet_run.py` defaults to; pass another slug as the argument if Main names one).
Expected: `generate: 20 page(s) written`, then the lint's lines. For each page the lint fails: run `bun scripts/lavish-eval/generate.ts --model <the same> --overlord target/debug/overlord --force <id>` once under `OVERLORD_ROOT=<a temporary install>` (model variance). A page still failing is **not committed** (`rm` it): the failures are the eval's finding, a gap between what the design block says and what that model does. List each as `<id>: <rule>: <detail>` in the task's result. `lavish-lint` must end `all pages agree` with what is committed.

- [x] **Step 2b: Without a key** — commit no `corpus/`: `good/` (three hand-written pages) and `bad/` are the lint's committed pages. Say in the task's result: "no OPENROUTER_API_KEY in this environment: corpus not generated; `just lavish-design-eval` produces it".

- [x] **Step 3: The gates**

Run: `just check`, then `RS_TEST_BUDGET=180 just test`, then `just web-gate`, then `just lavish-lint`, then `just lavish-contract`.
Expected: all PASS. (`just web-gate` changes nothing here; the repository's rule.)

- [x] **Step 4: Nothing left behind** — `git status --short` shows only the files this plan names; `pgrep -fl 'lavish-axi.*server'` prints nothing; `ls /tmp | grep -c lavish-` is 0 (the recipes' temporary roots are removed by their traps).

- [ ] **Step 5: Commit the corpus (2a only)**

```bash
git add scripts/lavish-eval/corpus
git commit -m "test(lavish): the design eval's corpus, generated by <model>"
```

---

## Spec corrections

1. **§8 "Installs the given version into a temporary root" (live contract) — the test does not install; the recipe does.** The design lint of the same recipe (`lavish-upgrade-check`) needs the candidate's packaged Tailwind and daisyUI too, so one install serves both; the test takes `OVERLORD_LAVISH_ROOT` and `OVERLORD_LAVISH_VERSION` and skips without them (fails under `OVERLORD_REQUIRE_LAVISH=1`), the way `omp_real` gates itself. The pin goes through `overlord doctor --host --fix --tool lavish-axi` (the real installer, so the committed lockfile's installability is part of the contract); another version through `scripts/lavish-install.ts` with a lockfile npm generates now (§8 "generate a temp lockfile with npm").
2. **§8 "starts it through `Lavish`" cannot hold for a non-pin version as the code stands.** `Lavish::ensure` takes its tools and its readiness version from the pin (`runtime.rs:369-374`, `:388-391`; `tools.rs:57-70`), and `adapter::parse_health` refuses any other version (`adapter.rs:107-114`). Task 1 adds `Lavish::at_version` and `Tools::of_at`, the one production-code change of this PR; nothing in overlordd calls them. The refusal text for a candidate still says `pins.lock says <candidate>`: it names the version the runtime was asked for.
3. **§8 "`just lavish-record` … installs the pin … via `overlord doctor --host --fix --tool lavish-axi`" (assignment) — the doctor's exit code is not usable.** It is `i32::from(!report.ok || failed)` (`cli/doctor.rs:97`) and `report.ok` is false when any hard tool is missing from the temporary root. The recipe ignores it and checks that `tools/lavish-axi-<pin>/…/cli.mjs` exists; the doctor's own `fixed:`/`FAILED` lines still print.
4. **§8 "horizontal overflow, measured with Playwright at 390, 900 and 1440 px with the theme injected" leaves out the page's CDN links.** Every page keeps lavish's snippet (jsdelivr's Tailwind browser runtime and daisyUI, §5), so a measure without them lays out unstyled HTML, and with them needs the network. The install packages the same files (`dist/design/daisyui.css`, `daisyui-themes.css`, `tailwindcss-browser.js`, `cli.mjs:10281-10296`); `overflow.ts` answers the three URLs `design` prints (`cdn_urls`) from them and refuses every other request. Known drift: the packaged daisyUI says 5.5.18, the CDN snippet 5.5.19. Side effect, wanted: a candidate whose `design` loses a `cdn_urls` key, or whose `dist/design/` loses a file, fails the lint naming it.
5. **§8 "a form without `data-lavish-question` or without `window.lavish.queuePrompt`" and "whiteboard opt-in".** Per PR 5's correction 5, lavish 0.1.100's whiteboard opt-in is a `.mermaid` container (`cli.mjs:13108`), not `data-lavish-whiteboard`; the rule flags the container, the attribute (for a version that grows one) and a script that loads mermaid. The queuePrompt half is read as "the page calls `queuePrompt` somewhere" (an `onsubmit` attribute or a script), since a form may be wired by a script.
6. **§8's rule list is extended where the design block's own sentence demands it.** Block rule 2 says "only daisyUI semantic classes or `var(--color-…)`", so Tailwind palette utilities (`bg-red-500`, `text-white`) and arbitrary colour classes (`bg-[#fff]`), SVG paints (`fill="#fff"`) and literals in a `var()` fallback are `colour` findings; block rule 3 says no `font-family`, so `@font-face` and `font-[…]` are `font` findings; block rule 1 says `data-theme="overlord"` on `<html>`, so its absence is a `theme` finding; SVG gradients are `gradient` findings. Emoji means what renders as an emoji by default (`Emoji_Presentation`, or a pictographic followed by U+FE0F, flags, keycaps): `©`, `→`, `✓` pass. A named colour is flagged only in a colour-bearing property or attribute, never in text.
7. **§8 "`lavish-lint` lints the committed corpus … and the bad samples" — three kinds of page, not two.** `good/` holds three hand-written pages (the block's recipes assembled) that are always committed, so the lint and its no-key tests always have clean pages whether or not a model-generated `corpus/` exists. `lint.ts` judges them alike: `good/` and `corpus/` must pass, `bad/<rule>.html` must fail that rule alone.
8. **§8 "checks `sdk.js` still holds every handled message type" — "the web list" is read from the viewer's file.** There is no list to import into Rust; the test extracts the `lavish:<name>` literals of `web/src/features/artifacts/lavishProtocol.ts` (the viewer plan's constraint: every lavish message string lives there) and adds `adapter::SDK_MESSAGES_USED`. Two more checks stand on D3, which assumes the browser frame never reaches lavish: the served `sdk.js` makes no network call (`fetch(`, `XMLHttpRequest`, `WebSocket`, `EventSource`, `sendBeacon`) and names exactly one absolute path, `/whiteboard-frame` (true of 0.1.100's SDK source, `cli.mjs:5525-7320`); and the page lavish serves holds no absolute `src`/`href` the proxy does not map. For the pin, the live SDK's message list must also equal the recorded `sdk-message-types.json`.
9. **§1 "lavish exits … as soon as its last session ends" is asserted, not assumed.** Verified by hand on 0.1.100 (the server logs `shutting down: last open session ended with no live connections` and exits 0 in under a second); the live test ends the artifact and requires the exit and the runtime's clean-exit accounting (`running()` becoming `None`), since `service::end`'s relaunch-in-the-gap logic depends on it.
10. **§8 "CI is unchanged".** One change, small and deliberate: the static half of the lint, the generator's tests (a fake model) and the install's tests (a fake npm) join `just test`'s side group, so a later edit of the design block that breaks one of its own recipes fails CI. Nothing is downloaded, a second of work. See "Where the lint runs".
11. **§1 step 4 hides a manual edit.** The recorded fixtures are read from `…/fixtures/lavish/0.1.100/` by literal `include_str!` paths in `adapter.rs` (`fixture!`) and `lavish_support` (`PAGE`); `the_fixtures_are_the_pins_version` fails to say so after a bump. README step 4 says where, rather than the recipe moving files.

## Where the lint runs

- `just test` (so CI's `rust` job): `bun test scripts/lavish-eval scripts/lavish-install.test.ts`. The static rules over every committed page, each bad page failing its own rule alone, the five recipes of the design block passing every static rule, the generator (system text without a second design block, fence stripping, the request body, the 20 prompts) against a fake model, the candidate install against a fake npm. `overflow.test.ts` returns early where web's chromium is missing, so it does nothing on CI. About a second, no network.
- `just lavish-lint` (static and overflow): **not** in CI or `just test`. The overflow measure needs web's chromium (a ~170 MB download the `web` job never makes: `web-check`, which installs it, is not in CI) and the pinned lavish install (npm, network) for its Tailwind and daisyUI; a gate that downloads both on every pull request costs more than a design lint that moves only when the block, the lint or the corpus does. It runs inside `just lavish-upgrade-check` and by hand after those three changes. Revisit if an overflow regression ever lands unnoticed.
- `just lavish-contract`: never in CI, like `just test-omp`: node, npm and the network.

## Open questions

1. **Default model of `just lavish-design-eval`.** `deepseek/deepseek-v4.1-flash-1017` is what `ratchet_run.py` defaults to (as `openrouter/…`); it is cheap, not necessarily the model agents write artifacts with. Name another slug and the recipe's default changes in one line.
2. **Pages that fail the lint after generation.** The plan commits only passing pages and lists the failures as the eval's finding (Task 9). The alternative, an `expected-failures` file the lint compares against, makes the committed corpus a record of a model's compliance but adds a blessing step; say if that is wanted.
3. **`generate.ts` sets no temperature or token cap**: the provider's defaults, so a regenerated page differs. Pin them if the eval should be repeatable run to run.
4. **The lint's `form` rule reads "`queuePrompt` appears anywhere"**; a page that mentions it in a comment passes. A stricter reading needs a JS parse; not worth it until a model exploits it.

## Self-review

- **Spec coverage.** §8's recorded tests are PR 2's; this PR's: `just lavish-record` (Task 7, Step 4) and README step 4 (Task 8); the live recipe and ignored test, gated like `test-omp`, with every check the assignment lists (publish, frame, every proxied path, the rewrite, the SDK's message types against the adapter's and the web list, `design`, `playbook input`, `export`, end, stop; Task 6) and the non-pin install without touching `packaging/` (Tasks 1 and 2, Task 7 Step 7); `just lavish-upgrade-check <version>`, its output naming each failing surface (`FAILED` lines, Task 6 and 7); the eval's `prompts.json` with 20 prompts, `generate.ts`, `lint.ts` with every rule of §8 plus the whiteboard correction, `bad/` with one page per rule, the corpus or the no-key fallback (Tasks 3, 4, 5, 9); both recipes (Task 7); README steps 3 and 4 (Task 8); the CI decision (the section above, Task 7 Step 2, Task 8 Step 4); spec corrections with evidence and open questions above. §9 (the upstream proposal) is not a task.
- **Placeholder scan.** None: every file is given whole (TypeScript, HTML and JSON are the ones a prototype ran green; the Rust is new, written against the signatures read from `adapter.rs`, `runtime.rs`, `service.rs`, `tools.rs` and `lavish_support`, and not compiled by this plan's author, so Task 6 Step 2/4 may ask for a trivial import or borrow fix: say so in the result if it does).
- **Type consistency.** `Tools::of_at`, `Lavish::at_version` (Task 1) are the names Task 6's `lavish_command` and `live()` call; `deps_with(&Fixture, Arc<Lavish>)` (Task 6) is what `lavish_deps` and `live()` call; `install({env, root, version})` (Task 2) is what `_lavish-install` runs by CLI; `Finding`, `Rule`, `STATIC_RULES`, `RULES` (`types.ts`), `lintStatic` (`rules.ts`), `measureOverflow`, `parseCdnUrls`, `DESIGN_FILES`, `Assets` (`overflow.ts`), `judge`, `lint`, `Options` (`lint.ts`) and `parsePrompts`, `stripBlock`, `systemText`, `extractHtml`, `complete`, `generate`, `PLAYBOOKS` (`generate.ts`) are spelled the same in their tests and users; the surface constants of `lavish_live.rs` are the strings its report prints and the README lists.
