# Lavish runtime, artifacts store, API, proxy and publish command Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** overlordd runs a pinned, lockfile-installed lavish-axi as a hidden backend on demand, stores the artifacts agents publish, serves their content to the user's web session through a capability-guarded proxy, and `overlord lavish <file>` / `overlord lavish end <file>` publish and end them.

**Architecture:** `doctor --host --fix` installs lavish-axi 0.1.100 from a committed npm lockfile into `<root>/tools/lavish-axi-<version>/` (`Kind::Npm`). A new module `crates/overlord/src/lavish/` holds one `Lavish` object in `ApiDeps` (start on demand, ready check, exit accounting, shutdown), an adapter that is the only code knowing lavish's routes and tags, the artifacts store, the capability store and the `/lavish/v/{cap}/…` reverse proxy mounted on the root router. API routes `POST/GET /api/artifacts`, `POST /api/artifacts/{id}/frame|end` front the service; the `overlord lavish` command is a plain CLI command (not a verb of the tree) that talks to those routes with the session's bearer token.

**Tech Stack:** Rust (axum 0.8, utoipa routes, rusqlite, reqwest 0.13 with the new `stream` feature, tokio), npm lockfile v3, bash + jq for the fixture recorder.

**Spec:** `docs/specs/2026-12-06-lavish-native.md` (§1, §2 store/publish/view/end, §3, §7, the server half of §8; PR 2 of §10). Later PRs consume this plan's interfaces by exactly the names given in each task's **Interfaces** block.

## Global Constraints

- Nothing runs `npx -y`; lavish-axi is installed from a committed lockfile (`npm ci --omit=dev --ignore-scripts --no-audit --no-fund`) into `<root>/tools/lavish-axi-<version>/`, kept and never overwritten; `<root>/bin/lavish-axi` links to `../tools/lavish-axi-<version>/node_modules/lavish-axi/dist/cli.mjs`.
- The pin row is `npm lavish-axi 0.1.100 <sha256 of packaging/lavish/package-lock.json> lavish-axi need=design bin=node_modules/lavish-axi/dist/cli.mjs …`; `managed=skills` goes from it.
- Lavish's server listens on loopback only, never exposed: `server --port <free port>` with a cleared environment plus exactly `LAVISH_AXI_HOST=127.0.0.1`, `LAVISH_AXI_STATE_DIR=<state>/lavish`, `LAVISH_AXI_NO_OPEN=1`, `LAVISH_AXI_TELEMETRY=0`, `HOME`, `PATH`.
- Ready = `GET /health` answers `ok: true`, `app: "lavish-axi"`, `version` equal to the pin, `hosts` containing only `127.0.0.1`, within 10 s, else the child is killed. Three exits within 60 s of their starts make `ensure` refuse for 5 minutes; an exit counts when the start failed or the server crashed (a non-zero code or a signal overlordd did not send), never a clean exit (code 0: lavish's idle timer, or the end of its last session). Shutdown: `POST /shutdown {reason: "stop"}`, SIGTERM after 2 s, SIGKILL after 5 s.
- The browser never reaches lavish. The proxy path `/lavish/v/{cap}/…` is authorized by a capability (32 random bytes, base64url) minted by an authenticated call from the user's web session, bound to the lavish key and to that web session, valid 12 hours or until that session ends; capabilities live in memory.
- Proxy: GET and HEAD only, unknown capability or path → 404 with no body; lavish requests carry `Host: 127.0.0.1:<port>` and the query string, nothing else (no cookie, `Authorization`, `Origin`, `Referer`); `Set-Cookie` dropped; responses stream; headers set by overlordd: lavish's `content-security-policy` plus `; frame-ancestors 'self'`, `referrer-policy: no-referrer`, `cache-control: no-store`, `x-content-type-options: nosniff`, and `access-control-allow-origin: *` on `_overlord/` files.
- `index.html` is rewritten once (lavish's `<script src="/sdk.js?` → `<script src="/lavish/v/<cap>/sdk.js?`, then the theme `<link>` and the bridge `<script>` right after that tag); a 200 page without lavish's tag is a 502 with a log line.
- Every line that knows a lavish route, header, environment variable, injected tag or message type lives in `crates/overlord/src/lavish/adapter.rs`.
- An artifact is a row owned by its authoring session and ticket: `art-` plus 8 base32 characters, unique in the workspace; one `open` row per `(workspace, file)`; states `open`, `ended`, `archived`.
- Publish takes the session and ticket from the bearer (a session's client token); the user's web session and client tokens are refused. The file must end in `.html`/`.htm`, exist, and lie inside the session's ticket worktree or, for a session without a ticket, its working directory.
- `overlord lavish` is not a verb of the verb tree (not an MCP tool, not in `cli/tools.rs`'s table, not in `access_of`); the guard does not refuse it.
- Brief pin: one per artifact, pins-table `source` key `artifact:<id>`, titled with the artifact's title; ending the artifact closes it.
- Commits: one per task, conventional-commit subjects. Every task ends green on its own tests; the whole PR is green on `just check`, `RS_TEST_BUDGET=180 just test` and `just web-gate`.
- No change to `skills/lavish/SKILL.md` (PR 5 owns the packaging substitution). Nothing is sent upstream. The user's `~/.lavish-axi` and port 4387 are never touched.

## File map

| File | Responsibility |
|---|---|
| `packaging/lavish/package.json`, `packaging/lavish/package-lock.json` | the npm project that depends on exactly `lavish-axi@0.1.100`, and its lockfile (v3, integrity on every package); embedded in the binary |
| `packaging/pins.lock` | the `npm lavish-axi` row (checksum = the lockfile's sha256), header text |
| `crates/overlord/src/tool_pins.rs` | the two embedded files, `Pin::link_target`, the Npm checksum rule, the lockfile tests |
| `crates/overlord/src/doctor/host.rs` | `find_program` (the one lookup of a tool on this host), the `{path}` fill, the Npm row in the report |
| `crates/overlord/src/doctor/fix.rs` | `install_npm` |
| `crates/overlord/src/session_files/pipelines.rs` | `Lack::Lavish { pin }` replaces `Lack::Npx` |
| `justfile`, `packaging/macos/install`, `README.md` | the install recipe loses its lavish step; wording |
| `crates/overlord-db/src/migrations.rs`, `crates/overlord-db/tests/schema.rs` | migration 39: the `artifacts` table |
| `crates/overlord/src/lavish/mod.rs` | module root, docs |
| `crates/overlord/src/lavish/store.rs` | `Artifact`, `ArtifactState`, rows in and out |
| `crates/overlord/src/lavish/adapter.rs` | the one place that knows lavish (routes, env, tags, message types), pure helpers and the async calls |
| `crates/overlord/src/lavish/tools.rs` | `Tools`: node, the lavish cli, the child environment |
| `crates/overlord/src/lavish/runtime.rs` | `Lavish`: `ensure`, `running`, `shutdown`, `Spawner`, exit accounting |
| `crates/overlord/src/lavish/status.rs` | `<state>/lavish/runtime.json` and the doctor's `lavish:` line |
| `crates/overlord/src/lavish/capability.rs` | `Capabilities` |
| `crates/overlord/src/lavish/service.rs` | publish, frame, end, the Brief pin |
| `crates/overlord/src/lavish/proxy.rs` | `/lavish/v/{cap}/{*rest}` |
| `crates/overlord/src/api/routes/artifacts.rs` | the four routes and their OpenAPI |
| `crates/overlord/src/api/{mod,gate}.rs`, `crates/overlord/src/daemon/mod.rs` | `ApiDeps.lavish`, the proxy mount, the session-token allowance, shutdown |
| `crates/overlord/src/client.rs`, `crates/overlord/src/cli/lavish.rs`, `crates/overlord/src/cli/mod.rs` | `api_request`, the command |
| `scripts/lavish-record.sh`, `crates/overlord/tests/fixtures/lavish/0.1.100/*` | the recorder and what it recorded |
| `crates/overlord/tests/it/lavish_*.rs`, `crates/overlord/tests/it/lavish_support/mod.rs` | the integration tests and the fake lavish |

## Facts read from the code and from lavish-axi 0.1.100 that the tasks rely on

- `Kind::Npm` exists in `tool_pins.rs:15-23` but `doctor::fix::install` refuses it (`doctor/fix.rs:69`) and `doctor::host::checked` skips it (`doctor/host.rs:97-105`).
- `pins.lock`'s header says a check command's `{path}` is filled; no code does it (`tool_pins.rs` fills `{version}` only, `Pin::filled`). Task 2 implements it.
- `doctor --host` finds a tool in `<root>/bin`, then on `PATH` (`SystemHost::which`, `doctor/host.rs:331-340`). On the user's Mac node and npm 26.13.1 are Homebrew's (`/opt/homebrew/bin`) and `<root>/bin` holds no node: everything here resolves node and npm through the one `find_program` (Task 2), never `<root>/bin/node`.
- A session's client token is `Principal::Child` (`api/http.rs`), and the gate lets it only `POST /api/verb`, `/api/mcp` and the allowlisted GETs (`api/gate.rs:87-116`); Task 11 adds the artifact routes to that allowance.
- The CLI never opens overlordd's state for a remote verb (`StateDir::forbid`, `client.rs:122`); `overlord lavish <file>` and `end` are HTTP only.
- Lavish (all read and run against the installed 0.1.100): `GET /health` → `{"ok":true,"app":"lavish-axi","version":"0.1.100","state_id","process_id","state_dir","hosts":["127.0.0.1"],"requested_hosts":["127.0.0.1"],"listeners":[]}`; `POST /api/sessions {file, reopen}` → `{key, file, url, status:"opened"}` (the file is `realpath`ed, `/tmp` → `/private/tmp`; a non-HTML file is 400 `{status:"error", code, error}`, a missing file 500); `POST /api/<key>/chrome-loads/begin` needs an `Origin` equal to `http://127.0.0.1:<port>` (403 otherwise) → `{chrome_load_token, artifact_revision, artifact_load_token, artifact_load_sequence}`; `POST /api/<key>/artifact-loads/begin {request_id, request_sequence, chrome_load_token}` → `{artifact_revision, artifact_load_token}`, 409 `{status:"out-of-order"}` when `request_sequence` is lower than the last load's, and a repeated `request_id` returns the previous load; every successful begin bumps `artifact_revision`; `GET /artifact/<key>/index.html?artifact_load_token&artifact_revision` carries `content-security-policy: sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads` and the page with `<script src="/sdk.js?key=…&artifact_revision=…&artifact_load_token=…"></script>` inserted before `</body>`; `GET /sdk.js?key&artifact_revision&artifact_load_token` has no CSP header; `POST /api/end {file}` → `{status:"ended"}` and the server exits by itself when its last session ended with nothing connected; `POST /shutdown {reason:"stop"}` → `{status:"shutting-down"}`; `lavish-axi export <file> --out <path>` and `design`/`playbook`/`libraries` need no server.

---

### Task 1: The lockfile, the pin row and their tests

**Files:**
- Create: `packaging/lavish/package.json`, `packaging/lavish/package-lock.json`
- Modify: `packaging/pins.lock` (the `npm lavish-axi` row, header lines for `npm`, `checksum`, `check=`)
- Modify: `crates/overlord/src/tool_pins.rs` (consts, `Pin::link_target`, Npm checksum rule, tests)

**Interfaces:**
- Consumes: `tool_pins::{Kind, Pin, read, get, EMBEDDED}` as they stand.
- Produces: `pub const LAVISH_PACKAGE: &str`, `pub const LAVISH_LOCK: &str` (the two embedded files); `Pin::link_target(&self) -> Option<String>` = `../tools/<name>-<version>/<first bin=>`; `read` refuses an `npm` row without a sha256.

- [x] **Step 1: Create `packaging/lavish/package.json`**

```json
{
  "name": "overlord-lavish",
  "version": "0.0.0",
  "private": true,
  "dependencies": {
    "lavish-axi": "0.1.100"
  }
}
```

- [x] **Step 2: Generate the lockfile with the pinned npm**

Build the binary, install the pinned node into a scratch root (it brings the pinned npm), and let that npm write the lockfile:

```bash
cargo build --locked -p overlord --bin overlord
export SCRATCH=$(mktemp -d)
# PATH without Homebrew: with a node 26.13.1 on PATH the doctor reads node as at its pin and installs nothing.
PATH=/usr/bin:/bin:/usr/sbin:/sbin OVERLORD_ROOT=$SCRATCH target/debug/overlord doctor --host --fix --tool node
test -x "$SCRATCH/bin/npm" && test -x "$SCRATCH/bin/node"
cd packaging/lavish
PATH="$SCRATCH/bin:/usr/bin:/bin" "$SCRATCH/bin/npm" install --package-lock-only --ignore-scripts --no-audit --no-fund
cd ../..
jq -e '.lockfileVersion == 3 and .packages["node_modules/lavish-axi"].version == "0.1.100"' packaging/lavish/package-lock.json
jq -r '[.packages | to_entries[] | select(.key != "" and (.value.link | not) and (.value.integrity | not)) | .key] | length' packaging/lavish/package-lock.json
shasum -a 256 packaging/lavish/package-lock.json
```

The doctor exits 1 there (the hard tools are not on that `PATH`); what matters is its `fixed: node 26.13.1 installed in …` line and the `test` passing. Expected after it: `true`, then `0` (every package carries its integrity), then the lockfile's sha256: note it as `<SUM>`. Do not hand-edit the lockfile.

- [x] **Step 3: Write the failing tests** — append to `mod tests` in `crates/overlord/src/tool_pins.rs`:

```rust
    #[test]
    fn the_lavish_lockfile_is_the_one_the_npm_row_checksums() {
        let row = get(Kind::Npm, "lavish-axi").unwrap();
        assert_eq!(
            row.checksum.as_deref(),
            Some(crate::digest::sha256_hex(LAVISH_LOCK.as_bytes()).as_str()),
            "packaging/lavish/package-lock.json changed: write its sha256 into the `npm lavish-axi` row"
        );
    }

    #[test]
    fn the_lockfile_pins_lavish_at_the_rows_version_and_every_package_has_its_integrity() {
        let row = get(Kind::Npm, "lavish-axi").unwrap();
        let lock: serde_json::Value = serde_json::from_str(LAVISH_LOCK).unwrap();
        assert_eq!(lock["lockfileVersion"], 3);
        assert_eq!(
            lock["packages"]["node_modules/lavish-axi"]["version"],
            row.version.as_str()
        );
        let manifest: serde_json::Value = serde_json::from_str(LAVISH_PACKAGE).unwrap();
        assert_eq!(
            manifest["dependencies"],
            serde_json::json!({ "lavish-axi": row.version })
        );
        for (path, package) in lock["packages"].as_object().unwrap() {
            if path.is_empty() || package["link"] == true {
                continue;
            }
            assert!(package["integrity"].is_string(), "{path} has no integrity");
        }
    }

    #[test]
    fn an_npm_row_links_its_bin_from_its_own_install_and_needs_its_lockfile_sum() {
        let row = get(Kind::Npm, "lavish-axi").unwrap();
        assert_eq!(
            row.link_target().as_deref(),
            Some("../tools/lavish-axi-0.1.100/node_modules/lavish-axi/dist/cli.mjs")
        );
        let err = read("npm lavish-axi 0.1.100 - lavish-axi bin=x").unwrap_err();
        assert!(err.to_string().contains("without the sha256 of its lockfile"), "{err}");
    }
```

Also add `"npm lavish-axi 0.1.100 - lavish-axi",` to the `for bad in [...]` list of `a_malformed_row_is_refused_with_its_text`.

- [x] **Step 4: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord tool_pins`
Expected: compile error `cannot find value LAVISH_LOCK`.

- [x] **Step 5: Implement**

In `crates/overlord/src/tool_pins.rs`, after `EMBEDDED`:

```rust
/// The npm project `doctor --host --fix` installs lavish-axi from, and its lockfile: the `npm lavish-axi` row's checksum
/// is the lockfile's sha256.
pub const LAVISH_PACKAGE: &str = include_str!("../../../packaging/lavish/package.json");
pub const LAVISH_LOCK: &str = include_str!("../../../packaging/lavish/package-lock.json");
```

In `impl Pin`, after `runtime_managed`:

```rust
    /// Where `<root>/bin/<name>` points for an `npm` row: the first `bin=` inside the install's folder, relative to `bin/`.
    pub fn link_target(&self) -> Option<String> {
        self.bins()
            .first()
            .map(|bin| format!("../tools/{}-{}/{bin}", self.name, self.version))
    }
```

In `read`, next to the `Binary | App` checksum rule:

```rust
        if kind == Kind::Npm && checksum.is_none() {
            return Err(bad("is an npm package without the sha256 of its lockfile"));
        }
```

In `packaging/pins.lock` replace the row and edit the header:

```
npm lavish-axi 0.1.100 <SUM> lavish-axi need=design bin=node_modules/lavish-axi/dist/cli.mjs probe=lavish-axi check=node {path} --version
```

Header: the `npm` line becomes `#           npm            an npm package: <source> at <version>, installed with `npm ci` from the lockfile in packaging/lavish/ (embedded in the binary) into <root>/tools/<name>-<version>/ and run by node; checksum: sha256 of that lockfile; bin= the file linked to <root>/bin/<name>`; the `checksum` line's `-` clause becomes `(gh-extension, toolchain)`; the `check=` line becomes `check=<command>      how the doctor reads the version; {version} is the pinned version, {path} the file probe= found (default: <name> --version)`.

- [x] **Step 6: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord tool_pins pinned_installs`
Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add packaging/lavish packaging/pins.lock crates/overlord/src/tool_pins.rs
git commit -m "feat(lavish): lockfile-pinned lavish-axi row in pins.lock"
```

---

### Task 2: One lookup of a tool on this host, and the npm row in `doctor --host`

**Files:**
- Modify: `crates/overlord/src/doctor/host.rs` (`find_program`, `SystemHost::which`, `checked`, `probe`, `fixable`)
- Test: `crates/overlord/tests/it/doctor_host.rs`

**Interfaces:**
- Consumes: `tool_pins::{Kind, Pin}`; `overlord_core::version::overlord_root`.
- Produces: `pub fn find_program(env: &Env, cmd: &str) -> Option<PathBuf>` in `doctor::host`: an absolute `cmd` as it is (if executable), else `<root>/bin/<cmd>`, else the first `PATH` entry holding it. Everything that needs node or npm (the installer, `lavish::tools`, the wrapper) calls it; none hard-codes `<root>/bin/node`. The `npm lavish-axi` row now appears in `check_tools` / `doctor_host` / `render_host` as a fixable row, its version read by `<node> <found cli.mjs> --version`.

- [x] **Step 1: Write the failing tests** — in `crates/overlord/tests/it/doctor_host.rs`:

Change the `checked()` helper's filter to include `Kind::Npm`:

```rust
            matches!(
                p.kind,
                Kind::Binary | Kind::App | Kind::Toolchain | Kind::System | Kind::Npm
            ) && p.attrs.get("managed").is_none_or(|m| m != "skills")
```

add `find_program` to the file's `use overlord::doctor::host::{…}` import (a `use` inside the test body trips clippy's `items_after_statements`), and make `Deps::pin_of` read `{path}` as a wildcard:

```rust
    fn pin_of(argv: &[String]) -> Option<&'static Pin> {
        let program = argv.first()?.rsplit('/').next()?;
        checked().into_iter().find(|p| {
            let check = p.check();
            p.program() == program
                && check.len() == argv.len()
                && check[1..]
                    .iter()
                    .zip(&argv[1..])
                    .all(|(want, got)| want == "{path}" || want == got)
        })
    }
```

Append:

```rust
#[test]
fn the_npm_row_is_found_by_its_link_and_read_by_node_running_that_file() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let pin = tool_pins::get(Kind::Npm, "lavish-axi").unwrap();
    for (name, body) in [
        // A node that runs the script it is given, and the file `<root>/bin/lavish-axi` stands for.
        ("node", "#!/bin/sh\nexec /bin/sh \"$@\"\n".to_owned()),
        ("lavish-axi", format!("#!/bin/sh\necho {}\n", pin.version)),
    ] {
        std::fs::write(bin.join(name), body).unwrap();
        std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let env = Env::empty()
        .with("OVERLORD_ROOT", root.path().to_string_lossy())
        .with("PATH", "/usr/bin:/bin");
    let host = SystemHost {
        env: env.clone(),
        exec: Arc::new(overlord_core::exec::RealExec::new(env)),
    };
    let rows = overlord::doctor::host::check_tools(&host, tool_pins::all());
    let lavish = rows.iter().find(|r| r.tool == "lavish-axi").unwrap();
    assert_eq!(
        (lavish.found, lavish.version.as_deref(), lavish.status),
        (true, Some(pin.version.as_str()), Status::Ok)
    );
    assert_eq!(
        row(
            &doctor_host(&Deps::new().missing(&["lavish-axi"])),
            "lavish-axi"
        )
        .fix
        .as_deref(),
        Some("overlord doctor --host --fix --tool lavish-axi")
    );
}

#[test]
fn find_program_looks_in_the_runtime_bin_then_on_path_and_takes_an_absolute_path_as_it_is() {
    use std::os::unix::fs::PermissionsExt as _;
    let root = tempfile::tempdir().unwrap();
    let path_dir = tempfile::tempdir().unwrap();
    for (dir, name) in [(root.path().join("bin"), "pinned"), (path_dir.path().to_owned(), "onpath")] {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(name), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(dir.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let env = Env::empty()
        .with("OVERLORD_ROOT", root.path().to_string_lossy())
        .with("PATH", path_dir.path().to_string_lossy());
    assert_eq!(find_program(&env, "pinned"), Some(root.path().join("bin/pinned")));
    assert_eq!(find_program(&env, "onpath"), Some(path_dir.path().join("onpath")));
    assert_eq!(find_program(&env, "nowhere"), None);
    let absolute = path_dir.path().join("onpath");
    assert_eq!(find_program(&env, &absolute.to_string_lossy()), Some(absolute));
}
```

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord --test it doctor_host`
Expected: FAIL (`find_program` is missing; the lavish row is not in the report).

- [x] **Step 3: Implement** in `crates/overlord/src/doctor/host.rs`:

Add `use std::path::PathBuf;` to the imports (`std::path::{Path, PathBuf}`). Replace `checked` and update its doc:

```rust
/// The rows the doctor checks: what is installed or provided as a program (binaries, apps, toolchains, the OS's own,
/// npm packages), in `pins.lock`'s order. The tools the shipped skills run (`managed=skills`) are installed and checked
/// with the skills.
fn checked(pins: &[Pin]) -> impl Iterator<Item = &Pin> {
    pins.iter().filter(|p| {
        matches!(
            p.kind,
            Kind::Binary | Kind::App | Kind::Toolchain | Kind::System | Kind::Npm
        ) && p.attrs.get("managed").is_none_or(|m| m != "skills")
    })
}
```

Replace the head of `probe`:

```rust
fn probe(deps: &dyn HostDeps, pin: &Pin) -> HostRow {
    let program = pin.program();
    let resolved = deps.which(program);
    let located = pin.probe().and_then(|p| deps.which(p));
    let found = if pin.probe().is_some() {
        located.is_some()
    } else {
        resolved.is_some()
    };
    let version = if found {
        let mut argv = pin.check();
        if let (Some(first), Some(path)) = (argv.first_mut(), &resolved) {
            first.clone_from(path);
        }
        if let Some(path) = &located {
            for word in &mut argv {
                if word == "{path}" {
                    word.clone_from(path);
                }
            }
        }
        deps.version(&argv).as_deref().and_then(version_in)
    } else {
        None
    };
```

(the rest of `probe` is unchanged). In the `HostRow` literal: `fixable: matches!(pin.kind, Kind::Binary | Kind::App | Kind::Toolchain | Kind::Npm) && !pin.runtime_managed(),`.

Add before `impl HostDeps for SystemHost`:

```rust
/// The program `cmd` names on this host: an absolute path as it is (when executable), else the runtime's `bin/` (the
/// pinned tools the installer links there), else the first `PATH` entry holding it. The one lookup the doctor, the
/// installer and the lavish runtime share: node and npm are the pinned ones wherever they are, `<root>/bin` or Homebrew's.
pub fn find_program(env: &Env, cmd: &str) -> Option<PathBuf> {
    if cmd.starts_with('/') {
        return is_executable(Path::new(cmd)).then(|| PathBuf::from(cmd));
    }
    let pinned = overlord_root(env).join("bin").join(cmd);
    if is_executable(&pinned) {
        return Some(pinned);
    }
    which_on_path(env, cmd).map(PathBuf::from)
}
```

and make `SystemHost::which` its caller:

```rust
    fn which(&self, cmd: &str) -> Option<String> {
        find_program(&self.env, cmd).map(|path| path.to_string_lossy().into_owned())
    }
```

(Keep the doc comment of `which`.)

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord --test it doctor_host` and `cargo nextest run --locked -p overlord doctor`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/overlord/src/doctor/host.rs crates/overlord/tests/it/doctor_host.rs
git commit -m "feat(doctor): report the npm row and share one program lookup"
```

---

### Task 3: `Kind::Npm` in `doctor::fix::install`

**Files:**
- Modify: `crates/overlord/src/doctor/fix.rs`
- Test: `crates/overlord/src/doctor/fix.rs` (its `mod tests`)

**Interfaces:**
- Consumes: `find_program` (Task 2), `Pin::link_target`, `tool_pins::{LAVISH_PACKAGE, LAVISH_LOCK}`, `swap_link`, `digest::sha256_hex`.
- Produces: `install(pin, env, exec)` handles `Kind::Npm`: writes the two files into a temporary folder under `<root>/tools/`, runs `<npm> ci --omit=dev --ignore-scripts --no-audit --no-fund` there (npm checks every tarball against the lockfile's integrity), checks `node_modules/lavish-axi/package.json`'s version, makes `cli.mjs` executable, moves the folder to `<root>/tools/lavish-axi-<version>/` (kept, never overwritten), and links `<root>/bin/lavish-axi`. Answers `"lavish-axi 0.1.100 installed in <dir>"` (`linked` when the folder already stood).

- [x] **Step 1: Write the failing tests** — append to `mod tests` in `fix.rs`:

```rust
    /// A root whose `bin/` holds a node and an npm that stand in for the real ones: the npm writes the install an
    /// `npm ci` of the lockfile leaves, and records its arguments and its `PATH`'s first entry.
    fn npm_world(root: &Path, version: &str) -> Env {
        std::fs::create_dir_all(root.join("bin")).unwrap();
        let npm = format!(
            "#!/bin/sh\nmkdir -p node_modules/lavish-axi/dist\nprintf '#!/usr/bin/env node\\n' > node_modules/lavish-axi/dist/cli.mjs\nprintf '{{\"name\":\"lavish-axi\",\"version\":\"{version}\"}}' > node_modules/lavish-axi/package.json\necho \"$@\" > npm-args.txt\necho \"${{PATH%%:*}}\" > npm-path.txt\n"
        );
        for (name, body) in [("node", "#!/bin/sh\n".to_owned()), ("npm", npm)] {
            let path = root.join("bin").join(name);
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        world(root)
    }

    #[test]
    fn an_npm_row_installs_its_lockfile_with_npm_ci_and_links_its_bin() {
        let root = tempfile::tempdir().unwrap();
        let pin = crate::tool_pins::get(Kind::Npm, "lavish-axi").unwrap();
        let env = npm_world(root.path(), &pin.version);
        let exec = RealExec::new(env.clone());
        let said = install(pin, &env, &exec).unwrap();
        assert!(said.contains("installed"), "{said}");
        let dir = root.path().join(format!("tools/lavish-axi-{}", pin.version));
        assert_eq!(
            std::fs::read_to_string(dir.join("package-lock.json")).unwrap(),
            crate::tool_pins::LAVISH_LOCK
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("package.json")).unwrap(),
            crate::tool_pins::LAVISH_PACKAGE
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("npm-args.txt")).unwrap().trim(),
            "ci --omit=dev --ignore-scripts --no-audit --no-fund"
        );
        // npm runs with node's folder first on PATH, whichever folder holds node.
        assert_eq!(
            std::fs::read_to_string(dir.join("npm-path.txt")).unwrap().trim(),
            root.path().join("bin").to_string_lossy()
        );
        let cli = dir.join("node_modules/lavish-axi/dist/cli.mjs");
        assert_ne!(std::fs::metadata(&cli).unwrap().permissions().mode() & 0o111, 0);
        assert_eq!(
            std::fs::read_link(root.path().join("bin/lavish-axi")).unwrap(),
            Path::new(&pin.link_target().unwrap())
        );
        assert!(root.path().join("bin/lavish-axi").is_file());
        let again = install(pin, &env, &exec).unwrap();
        assert!(again.contains("linked"), "{again}");
    }

    #[test]
    fn an_npm_row_whose_sum_is_not_its_lockfiles_installs_nothing() {
        let root = tempfile::tempdir().unwrap();
        let env = npm_world(root.path(), "0.1.100");
        let pin = read(&format!(
            "npm lavish-axi 0.1.100 {} lavish-axi need=design bin=node_modules/lavish-axi/dist/cli.mjs\n",
            "a".repeat(64)
        ))
        .unwrap()
        .remove(0);
        let err = install(&pin, &env, &RealExec::new(env.clone())).unwrap_err();
        assert!(err.starts_with("sha256: packaging/lavish/package-lock.json is "), "{err}");
        assert!(!root.path().join("tools/lavish-axi-0.1.100").exists());
        assert!(!root.path().join("bin/lavish-axi").exists());
    }

    #[test]
    fn an_npm_install_that_holds_another_version_or_has_no_npm_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let pin = crate::tool_pins::get(Kind::Npm, "lavish-axi").unwrap();
        let env = npm_world(root.path(), "9.9.9");
        let err = install(pin, &env, &RealExec::new(env.clone())).unwrap_err();
        assert!(err.contains("holds lavish-axi 9.9.9"), "{err}");
        assert!(!root.path().join(format!("tools/lavish-axi-{}", pin.version)).exists());
        // Node is looked up first, then npm; neither is on `world`'s PATH (/usr/bin:/bin).
        let bare = tempfile::tempdir().unwrap();
        let env = world(bare.path());
        let err = install(pin, &env, &RealExec::new(env.clone())).unwrap_err();
        assert!(err.starts_with("node: not found"), "{err}");
        std::fs::create_dir_all(bare.path().join("bin")).unwrap();
        std::fs::write(bare.path().join("bin/node"), "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(bare.path().join("bin/node"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let err = install(pin, &env, &RealExec::new(env.clone())).unwrap_err();
        assert!(err.starts_with("npm: not found"), "{err}");
    }
```

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord doctor::fix`
Expected: FAIL (`lavish-axi is not installed by overlord doctor`).

- [x] **Step 3: Implement** in `fix.rs`.

Add imports: `use crate::digest::sha256_hex;`, `use crate::doctor::host::find_program;`, `use crate::tool_pins::{LAVISH_LOCK, LAVISH_PACKAGE};`.

Let `step` build on a `Call` runner (so a step can carry a working directory and an environment):

```rust
/// One command; its stdout, or why it failed (the step's name and the command's last line).
fn step(exec: &dyn Exec, what: &str, argv: &[&str]) -> Result<String, String> {
    run(exec, what, &Call::new(argv.iter().copied()).timeout(STEP_TIMEOUT))
}

fn run(exec: &dyn Exec, what: &str, call: &Call) -> Result<String, String> {
    let ran = exec.run(call);
    if ran.code == 0 {
        return Ok(ran.out);
    }
    let said = [ran.err.trim(), ran.out.trim()]
        .into_iter()
        .find(|s| !s.is_empty())
        .and_then(|s| s.lines().last())
        .unwrap_or("");
    Err(format!("{what}: exit {} {said}", ran.code)
        .trim_end()
        .to_owned())
}
```

In `install`:

```rust
        Kind::Npm => install_npm(pin, &root, env, exec),
        Kind::Skill | Kind::GhExtension | Kind::System => {
            Err(format!("{} is not installed by overlord doctor", pin.name))
        }
```

Add:

```rust
/// The npm project of an `npm` row: its `package.json` and lockfile, embedded in the binary.
fn npm_project(pin: &Pin) -> Option<(&'static str, &'static str)> {
    (pin.name == "lavish-axi").then_some((LAVISH_PACKAGE, LAVISH_LOCK))
}

/// An `npm` row: its project's lockfile (whose sha256 is the row's) installed with `npm ci`, which checks every tarball
/// against the lockfile's integrity, into `tools/<name>-<version>/`; `bin/<name>` links to the row's `bin=`.
fn install_npm(pin: &Pin, root: &Path, env: &Env, exec: &dyn Exec) -> Result<String, String> {
    let (manifest, lock) = npm_project(pin)
        .ok_or_else(|| format!("{} has no npm project under packaging/", pin.name))?;
    let link = pin
        .link_target()
        .ok_or_else(|| format!("{} has no bin= in pins.lock", pin.name))?;
    let want = pin
        .checksum
        .as_deref()
        .ok_or_else(|| format!("{} has no sha256 in pins.lock", pin.name))?;
    let got = sha256_hex(lock.as_bytes());
    if got != want {
        return Err(format!(
            "sha256: packaging/lavish/package-lock.json is {got}, pins.lock says {want}"
        ));
    }
    let rel_dir = format!("{}-{}", pin.name, pin.version);
    let dir = root.join("tools").join(&rel_dir);
    let fresh = !dir.exists();
    if fresh {
        let node = find_program(env, "node").ok_or_else(|| {
            "node: not found in the runtime's bin/ or on PATH: `overlord doctor --host --fix --tool node`".to_owned()
        })?;
        let npm = find_program(env, "npm").ok_or_else(|| {
            "npm: not found in the runtime's bin/ or on PATH: `overlord doctor --host --fix --tool node`".to_owned()
        })?;
        let tools = root.join("tools");
        std::fs::create_dir_all(&tools).map_err(|e| io("tools", &e))?;
        let work = tempfile::Builder::new()
            .prefix("overlord-tool-")
            .tempdir_in(&tools)
            .map_err(|e| io("tempdir", &e))?;
        std::fs::write(work.path().join("package.json"), manifest).map_err(|e| io("package.json", &e))?;
        std::fs::write(work.path().join("package-lock.json"), lock)
            .map_err(|e| io("package-lock.json", &e))?;
        // npm's own shebang is `env node`: node's folder leads the PATH, wherever node is.
        let node_dir = node.parent().map_or_default(s);
        let path = format!("{node_dir}:{}", env.get("PATH").unwrap_or_default());
        run(
            exec,
            "npm ci",
            &Call::new([
                s(&npm).as_str(),
                "ci",
                "--omit=dev",
                "--ignore-scripts",
                "--no-audit",
                "--no-fund",
            ])
            .cwd(work.path())
            .env_add("PATH", path)
            .timeout(STEP_TIMEOUT),
        )?;
        let package = work.path().join("node_modules").join(&pin.name).join("package.json");
        let installed: serde_json::Value = std::fs::read_to_string(&package)
            .map_err(|e| io("installed package.json", &e))
            .and_then(|text| serde_json::from_str(&text).map_err(|e| format!("installed package.json: {e}")))?;
        let held = installed.get("version").and_then(serde_json::Value::as_str).unwrap_or("none");
        if held != pin.version {
            return Err(format!(
                "npm ci: the lockfile holds {} {held}, pins.lock says {}",
                pin.name, pin.version
            ));
        }
        let cli = work.path().join(pin.bins().first().map_or("", String::as_str));
        if !cli.is_file() {
            return Err(format!("npm ci: {} holds no {}", pin.name, cli.display()));
        }
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| io("chmod", &e))?;
        std::fs::rename(work.path(), &dir).map_err(|e| io("install", &e))?;
    }
    let bin_dir = root.join("bin");
    std::fs::create_dir_all(&bin_dir).map_err(|e| io("bin", &e))?;
    swap_link(&bin_dir.join(&pin.name), &link).map_err(|e| e.message().to_owned())?;
    Ok(format!(
        "{} {} {} in {}",
        pin.name,
        pin.version,
        if fresh { "installed" } else { "linked" },
        dir.display()
    ))
}
```

Note the test string for a wrong-version install expects `holds lavish-axi 9.9.9` — the message above reads `the lockfile holds lavish-axi 9.9.9`, which contains it.

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord doctor::fix` and `cargo clippy --locked -p overlord --all-targets -- -D warnings` (fix any lint the new code raises in this file).
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/overlord/src/doctor/fix.rs
git commit -m "feat(doctor): install npm rows from their lockfile with npm ci"
```

---

### Task 4: The skills' `Lack::Lavish`, the install recipe and the docs of the install

**Files:**
- Modify: `crates/overlord/src/session_files/pipelines.rs` (module doc, `Lack`, `missing`, `install_hint`, tests)
- Modify: `justfile` (`overlord-install-skills`), `packaging/macos/install:299-300` (comment), `crates/overlord/tests/it/config_settings.rs:940` (comment), `README.md` (Requirements and "Install the skills")

**Interfaces:**
- Consumes: `Pin::link_target`, `tool_pins::get`.
- Produces: `Lack::Lavish { pin: String }` (replaces `Lack::Npx { lavish }`); `missing()` reports it when `<root>/bin/lavish-axi` is not the link `doctor --host --fix` makes for the pin, or its target file is absent; `install_hint` says ``missing lavish-axi@<pin>: run `overlord doctor --host --fix` ``. It does not block `dispatch.do-skill`.

- [x] **Step 1: Write the failing tests** — in `pipelines.rs`'s `mod tests`:

Replace the `tools` helper's loop and tail (`npx` is gone, lavish-axi is a link under the runtime root):

```rust
    /// Every tool the skills need, at its pin, on `home`'s host.
    fn tools(home: &Path) {
        for cmd in ["git", "gh"] {
            exe(&home.join("bin"), cmd);
        }
        lavish_installed(home);
        let stack = home.join(".local/share/gh/extensions/gh-stack");
        std::fs::create_dir_all(&stack).unwrap();
        let tag = pinned(Kind::GhExtension, "gh-stack");
        std::fs::write(
            stack.join("manifest.yml"),
            format!("owner: github\nname: gh-stack\ntag: {tag}\n"),
        )
        .unwrap();
        let engine = impeccable_engine(
            &Env::empty().with("HOME", home.to_string_lossy()),
            &pinned(Kind::Binary, "impeccable-engine"),
        );
        std::fs::create_dir_all(engine.parent().unwrap()).unwrap();
        std::fs::write(engine, "engine").unwrap();
    }
```

and add

```rust
    /// The install `doctor --host --fix` leaves for lavish-axi at its pin, under the runtime root of `home`'s host.
    fn lavish_installed(home: &Path) {
        let pin = crate::tool_pins::get(Kind::Npm, "lavish-axi").unwrap();
        let root = home.join(".local/share/overlord");
        let target = pin.link_target().unwrap();
        let cli = root.join("bin").join(&target);
        std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
        std::fs::write(&cli, "#!/usr/bin/env node\n").unwrap();
        std::os::unix::fs::symlink(&target, root.join("bin/lavish-axi")).unwrap();
    }
```

In `an_empty_host_lacks_every_skill_and_tool` replace the `Lack::Npx { … }` element with `Lack::Lavish { pin: pinned(Kind::Npm, "lavish-axi") }`. The two other tests that name `Lack::Npx` change too, or the module does not compile:

- `only_the_skills_git_gh_and_gh_stack_block_dispatch_do_skill`: `assert!(!Lack::Npx { lavish: "1".into() }.blocks_do_skill());` becomes `assert!(!Lack::Lavish { pin: "1".into() }.blocks_do_skill());`.
- `the_hint_names_each_lack_and_the_exact_command_that_brings_it`: the `Lack::Npx { lavish: "0.1.100".into() }` element becomes `Lack::Lavish { pin: "0.1.100".into() }`, and in the expected hint the npx clause (the line starting `missing npx, which runs the lavish skill's`) becomes this line, in the same place between the gh stack clause and the impeccable one:

```
             missing lavish-axi@0.1.100: run `overlord doctor --host --fix`; \
```

Add:

```rust
    #[test]
    fn lavish_is_lacking_until_its_link_names_the_pins_install_and_the_file_is_there() {
        let (home, env) = host();
        tools(home.path());
        ensure(&env).unwrap();
        assert_eq!(missing(&env), Vec::<Lack>::new());
        let link = home.path().join(".local/share/overlord/bin/lavish-axi");
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("../tools/lavish-axi-0.0.1/node_modules/lavish-axi/dist/cli.mjs", &link).unwrap();
        let lacks = missing(&env);
        assert_eq!(lacks, [Lack::Lavish { pin: pinned(Kind::Npm, "lavish-axi") }]);
        assert!(lacks.iter().all(|lack| !lack.blocks_do_skill()));
        assert_eq!(
            install_hint(&lacks),
            format!(
                "missing lavish-axi@{}: run `overlord doctor --host --fix`",
                pinned(Kind::Npm, "lavish-axi")
            )
        );
    }
```

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord session_files::pipelines`
Expected: compile error (`Lack::Lavish`).

- [x] **Step 3: Implement.** In `pipelines.rs`:

Module doc line 2-3: replace "then `npx` (lavish-axi) and impeccable's engine" with "then lavish-axi and impeccable's engine".

```rust
    /// lavish-axi at its pin: `<root>/bin/lavish-axi` is not the link `overlord doctor --host --fix` makes to that
    /// version's install, or the file it names is gone.
    Lavish { pin: String },
```

replacing `Npx { lavish: String }`; in `missing`:

```rust
    let pin = pinned(Kind::Npm, "lavish-axi");
    if !lavish_linked(env, &pin) {
        lacks.push(Lack::Lavish { pin });
    }
```

(replacing the `which_on_path(env, "npx")` block), with

```rust
/// `<root>/bin/lavish-axi` is the link the installer makes for `pin`, and what it names is a file.
fn lavish_linked(env: &Env, pin: &str) -> bool {
    let Some(row) = crate::tool_pins::get(Kind::Npm, "lavish-axi").filter(|row| row.version == pin) else {
        return false;
    };
    let Some(target) = row.link_target() else {
        return false;
    };
    let bin = overlord_core::version::overlord_root(env).join("bin");
    std::fs::read_link(bin.join("lavish-axi")).is_ok_and(|held| held == Path::new(&target))
        && bin.join(&target).is_file()
}
```

and in `install_hint`, replace the `Lack::Npx` arm:

```rust
            Lack::Lavish { pin } => {
                format!("missing lavish-axi@{pin}: run `overlord doctor --host --fix`")
            }
```

`which_on_path` is still used for git and gh. Update the comments named in **Files** ("no npx" → "no lavish-axi" in `config_settings.rs:940`; `packaging/macos/install:299-300` → "(gh stack, impeccable's engine; Overlord writes the skills; lavish-axi comes with `doctor --host --fix` above)").

`justfile`: replace the comment block above `overlord-install-skills` and the recipe's lavish part:

```
# The tools the shipped skills run, each at its packaging/pins.lock pin: the gh stack extension (`--pin <tag>`) and the
# impeccable engine (its launcher's own download, checked against the skill's engine-checksums.txt). lavish-axi is
# installed from its lockfile by `overlord doctor --host --fix`, not here. Each failure warns and the recipe exits 1
# once all have run. Overlord writes the skills themselves at each session's launch.
[doc("Install the pinned tools the shipped skills run: gh stack, impeccable's engine")]
```

and delete the lines from `lavish=$(pin npm lavish-axi)` through the closing `fi` (the `command -v npx` / `npx -y` branch).

`README.md`: in "Requirements" the per-feature bullet's `node` (the design skills' `npx`) becomes `node` (the lavish runtime and its install); in "Install the skills", change "The skills run three pinned tools, which the installer and each upgrade install (`just overlord-install-skills`, …)" to "two pinned tools, … (`just overlord-install-skills` …)" and the bullet `- lavish-axi, run as `npx -y lavish-axi@<version>` (`npm` row; npx needs node).` to:

```
- lavish-axi, which `overlord doctor --host --fix` (the installer and each upgrade run it) installs with `npm ci` from the
  lockfile in `packaging/lavish/` into `<root>/tools/lavish-axi-<version>/` and links as `<root>/bin/lavish-axi`
  (`npm` row; its checksum is the lockfile's). It runs under the pinned node, never through `npx`.
```

(The bump procedure and the packaging-patch paragraph are rewritten by the wrapper and archive PRs; leave them.)

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord session_files::pipelines pinned_installs config_settings` and `just --justfile justfile --dry-run overlord-install-skills` (parses).
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/overlord/src/session_files/pipelines.rs justfile packaging/macos/install crates/overlord/tests/it/config_settings.rs README.md
git commit -m "feat(lavish): report lavish-axi by its install link; drop its npx step"
```

---

### Task 5: The `artifacts` table and its store

**Files:**
- Modify: `crates/overlord-db/src/migrations.rs` (consts, step 39), `crates/overlord-db/tests/schema.rs` (two `DEVIATIONS` rows)
- Create: `crates/overlord/src/lavish/mod.rs`, `crates/overlord/src/lavish/store.rs`
- Modify: `crates/overlord/src/lib.rs` (`pub mod lavish;` after `pub mod jobs;`)

**Interfaces:**
- Consumes: `overlord_db::Db` (`conn()`, `tx`), `crate::digest::random_bytes`.
- Produces (module `crate::lavish::store`):
  - `pub enum ArtifactState { Open, Ended, Archived }` with `as_str() -> &'static str`, `parse(&str) -> Option<ArtifactState>`.
  - `pub struct Artifact { pub workspace: String, pub id: String, pub session: String, pub slug: Option<String>, pub file: PathBuf, pub title: String, pub lavish_key: String, pub state: ArtifactState, pub created_ts: f64, pub updated_ts: f64, pub ended_ts: Option<f64> }`
  - `pub fn get(db: &Db, workspace: &str, id: &str) -> Result<Option<Artifact>, Error>`
  - `pub fn live_by_file(db: &Db, workspace: &str, file: &Path) -> Result<Option<Artifact>, Error>` (the `open` or `ended` row of a file)
  - `pub fn list(db: &Db, workspace: &str, session: Option<&str>, slug: Option<&str>) -> Result<Vec<Artifact>, Error>` (newest first)
  - `pub struct NewArtifact<'a> { pub session: &'a str, pub slug: Option<&'a str>, pub file: &'a Path, pub title: &'a str, pub lavish_key: &'a str }`, `pub enum Published { Created, Unchanged, Reopened }`, `pub fn publish(db: &Db, workspace: &str, new: &NewArtifact<'_>, now: f64) -> Result<(Artifact, Published), Error>`
  - `pub fn set_title(db, workspace, id, title, now) -> Result<(), Error>`, `pub fn set_key(db, workspace, id, key, now) -> Result<(), Error>`, `pub fn set_ended(db, workspace, id, now) -> Result<bool, Error>` (true when it was `open`)
  - `pub fn new_id() -> Result<String, Error>` (`art-` + 8 base32), `pub fn base32(bytes: &[u8]) -> String`
- The table: columns exactly spec §2 (`workspace, id, session, slug, file, title, lavish_key, state, created_ts, updated_ts, ended_ts`), primary key `(workspace, id)`, a partial unique index `artifacts_open_file` on `(workspace, file) WHERE state = 'open'`.

- [x] **Step 1: Write the failing tests** — create `crates/overlord/src/lavish/store.rs` with only the header and the tests first (the module compiles once Step 3 adds the code; write the tests now):

```rust
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use std::path::Path;

    use overlord_db::{Db, testdb};

    use super::*;

    const WS: &str = "/test/w";

    fn db() -> Db {
        let db = testdb();
        db.conn()
            .execute(
                "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?, 1, 1)",
                [WS],
            )
            .unwrap();
        db
    }

    fn new<'a>(session: &'a str, file: &'a str, title: &'a str) -> NewArtifact<'a> {
        NewArtifact {
            session,
            slug: Some("t1"),
            file: Path::new(file),
            title,
            lavish_key: "k1",
        }
    }

    #[test]
    fn base32_writes_five_bytes_as_eight_lowercase_characters() {
        assert_eq!(base32(&[0; 5]), "aaaaaaaa");
        assert_eq!(base32(&[0xff; 5]), "77777777");
        assert_eq!(base32(&[0x00, 0x44, 0x32, 0x14, 0xc7]), "abcdefgh");
        let id = new_id().unwrap();
        assert!(id.starts_with("art-") && id.len() == 12, "{id}");
        assert!(id[4..].bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b)));
    }

    #[test]
    fn a_publish_creates_a_row_that_get_and_list_read_back_newest_first() {
        let db = db();
        let (first, how) = publish(&db, WS, &new("Ann", "/w/a/index.html", "A"), 10.0).unwrap();
        assert_eq!(how, Published::Created);
        let (second, _) = publish(&db, WS, &new("Bob", "/w/b/index.html", "B"), 20.0).unwrap();
        let got = get(&db, WS, &first.id).unwrap().unwrap();
        assert_eq!(
            (got.session.as_str(), got.slug.as_deref(), got.state, got.ended_ts),
            ("Ann", Some("t1"), ArtifactState::Open, None)
        );
        assert_eq!(got.file, Path::new("/w/a/index.html"));
        let ids: Vec<String> = list(&db, WS, None, None).unwrap().into_iter().map(|a| a.id).collect();
        assert_eq!(ids, [second.id.clone(), first.id.clone()]);
        let ann: Vec<String> = list(&db, WS, Some("Ann"), None).unwrap().into_iter().map(|a| a.id).collect();
        assert_eq!(ann, std::slice::from_ref(&first.id));
        assert_eq!(list(&db, WS, None, Some("nope")).unwrap(), Vec::<Artifact>::new());
        assert_eq!(get(&db, WS, "art-zzzzzzzz").unwrap(), None);
        assert_eq!(get(&db, "/other", &first.id).unwrap(), None);
    }

    #[test]
    fn the_same_file_published_again_is_the_same_artifact_and_an_ended_one_reopens() {
        let db = db();
        let (a, _) = publish(&db, WS, &new("Ann", "/w/a/index.html", "Old"), 10.0).unwrap();
        let (again, how) = publish(&db, WS, &new("Bob", "/w/a/index.html", "New"), 20.0).unwrap();
        assert_eq!((again.id.as_str(), how), (a.id.as_str(), Published::Unchanged));
        // The author of the open artifact stays; its title follows the file.
        assert_eq!((again.session.as_str(), again.title.as_str()), ("Ann", "New"));
        assert!(set_ended(&db, WS, &a.id, 30.0).unwrap());
        assert!(!set_ended(&db, WS, &a.id, 31.0).unwrap());
        let ended = get(&db, WS, &a.id).unwrap().unwrap();
        assert_eq!((ended.state, ended.ended_ts), (ArtifactState::Ended, Some(30.0)));
        let (back, how) = publish(&db, WS, &new("Cid", "/w/a/index.html", "Back"), 40.0).unwrap();
        assert_eq!((back.id.as_str(), how), (a.id.as_str(), Published::Reopened));
        assert_eq!(
            (back.state, back.ended_ts, back.session.as_str()),
            (ArtifactState::Open, None, "Cid")
        );
        assert_eq!(list(&db, WS, None, None).unwrap().len(), 1);
    }

    #[test]
    fn one_open_row_per_file_is_the_databases_rule_too() {
        let db = db();
        publish(&db, WS, &new("Ann", "/w/a/index.html", "A"), 10.0).unwrap();
        let second = db.conn().execute(
            "INSERT INTO artifacts (workspace, id, session, slug, file, title, lavish_key, state, created_ts, updated_ts)
             VALUES (?, 'art-aaaaaaaa', 'Bob', NULL, '/w/a/index.html', 'x', 'k', 'open', 1, 1)",
            [WS],
        );
        assert!(second.is_err());
        db.conn()
            .execute(
                "INSERT INTO artifacts (workspace, id, session, slug, file, title, lavish_key, state, created_ts, updated_ts)
                 VALUES (?, 'art-bbbbbbbb', 'Bob', NULL, '/w/a/index.html', 'x', 'k', 'archived', 1, 1)",
                [WS],
            )
            .unwrap();
    }

    #[test]
    fn set_title_and_set_key_rewrite_one_row_and_touch_its_time() {
        let db = db();
        let (a, _) = publish(&db, WS, &new("Ann", "/w/a/index.html", "A"), 10.0).unwrap();
        set_title(&db, WS, &a.id, "Renamed", 50.0).unwrap();
        set_key(&db, WS, &a.id, "k2", 60.0).unwrap();
        let got = get(&db, WS, &a.id).unwrap().unwrap();
        assert_eq!((got.title.as_str(), got.lavish_key.as_str(), got.updated_ts), ("Renamed", "k2", 60.0));
    }
}
```

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord lavish::store`
Expected: compile errors (nothing defined yet; `crate::lavish` is not declared).

- [x] **Step 3: Implement.**

`crates/overlord-db/src/migrations.rs`, beside the other table constants:

```rust
/// The `artifacts` table (step 39): one row per HTML file an agent published with `overlord lavish`, owned by its
/// authoring session and ticket (`slug`, none for a main session), live while the ticket is open and archived as one
/// file when it closes. `file` is the absolute, canonical path lavish serves (after archiving, the archive's).
pub const ARTIFACTS_TABLE: &str = "CREATE TABLE artifacts (
        workspace TEXT NOT NULL REFERENCES \"workspaces\"(key) ON DELETE CASCADE,
        id TEXT NOT NULL,
        session TEXT NOT NULL,
        slug TEXT,
        file TEXT NOT NULL,
        title TEXT NOT NULL,
        lavish_key TEXT NOT NULL,
        state TEXT NOT NULL CHECK (state IN ('open','ended','archived')),
        created_ts REAL NOT NULL,
        updated_ts REAL NOT NULL,
        ended_ts REAL,
        PRIMARY KEY (workspace, id)
    ) WITHOUT ROWID";

/// One open artifact per file of a workspace.
pub const ARTIFACTS_OPEN_FILE: &str =
    "CREATE UNIQUE INDEX artifacts_open_file ON artifacts (workspace, file) WHERE state = 'open'";
```

and at the end of `MIGRATIONS` (after step 38's closure):

```rust
    // 39: the artifacts agents publish with `overlord lavish` (`lavish::store`): one row per HTML file, owned by its
    // authoring session and ticket, `open` while the ticket lives, `archived` as one file after it closes.
    &|c: &Connection| c.execute_batch(&format!("{ARTIFACTS_TABLE};\n{ARTIFACTS_OPEN_FILE};")),
```

`crates/overlord-db/tests/schema.rs`, add to `DEVIATIONS` (next to the other migration rows):

```rust
    Deviation {
        layer: "migration 39",
        kind: Change::Added,
        row: ["table", "artifacts", "artifacts"],
        sql: Some(overlord_db::migrations::ARTIFACTS_TABLE),
        why: "the HTML artifacts agents publish with `overlord lavish`, owned by their session and ticket",
    },
    Deviation {
        layer: "migration 39",
        kind: Change::Added,
        row: ["index", "artifacts_open_file", "artifacts"],
        sql: Some(overlord_db::migrations::ARTIFACTS_OPEN_FILE),
        why: "one open artifact per file of a workspace",
    },
```

(If `cargo nextest run -p overlord-db` then reports an extra `sqlite_autoindex_artifacts_1` row, add the same kind of `sql: None` row as `merge_ticket`'s; `WITHOUT ROWID` normally leaves none.)

`crates/overlord/src/lavish/mod.rs`:

```rust
//! Lavish as Overlord's hidden backend: the artifacts agents publish (`store`), the pinned lavish-axi that serves them on
//! demand (`runtime`, started through `tools`, its status in `status`), the one place that knows lavish's routes, tags and
//! messages (`adapter`), the capabilities that let the user's web session read an artifact's content (`capability`, `proxy`)
//! and what publishing, framing and ending do (`service`).

pub mod store;
```

(each later task appends its `pub mod`.)

`crates/overlord/src/lavish/store.rs` (above the tests):

```rust
//! The artifacts table: one row per HTML file an agent published, owned by its session and ticket. States: `open` (its
//! ticket lives), `ended` (the author or the user ended it; it still opens, read-only), `archived` (its ticket closed and
//! `file` is now the one-file export). One `open` row per `(workspace, file)`.

use std::path::{Path, PathBuf};

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, Row, params};

use crate::digest::random_bytes;

/// Where an artifact stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtifactState {
    Open,
    Ended,
    Archived,
}

impl ArtifactState {
    pub fn as_str(self) -> &'static str {
        match self {
            ArtifactState::Open => "open",
            ArtifactState::Ended => "ended",
            ArtifactState::Archived => "archived",
        }
    }

    pub fn parse(text: &str) -> Option<ArtifactState> {
        match text {
            "open" => Some(ArtifactState::Open),
            "ended" => Some(ArtifactState::Ended),
            "archived" => Some(ArtifactState::Archived),
            _ => None,
        }
    }
}

/// One artifact, as its row says.
#[derive(Debug, Clone, PartialEq)]
pub struct Artifact {
    pub workspace: String,
    pub id: String,
    /// The authoring session's name.
    pub session: String,
    /// Its ticket at publish; none for a main session.
    pub slug: Option<String>,
    /// The HTML file lavish serves: absolute and canonical.
    pub file: PathBuf,
    pub title: String,
    pub lavish_key: String,
    pub state: ArtifactState,
    pub created_ts: f64,
    pub updated_ts: f64,
    pub ended_ts: Option<f64>,
}

const COLUMNS: &str =
    "workspace, id, session, slug, file, title, lavish_key, state, created_ts, updated_ts, ended_ts";

fn read(r: &Row<'_>) -> rusqlite::Result<Artifact> {
    let state: String = r.get(7)?;
    let file: String = r.get(4)?;
    Ok(Artifact {
        workspace: r.get(0)?,
        id: r.get(1)?,
        session: r.get(2)?,
        slug: r.get(3)?,
        file: PathBuf::from(file),
        title: r.get(5)?,
        lavish_key: r.get(6)?,
        state: ArtifactState::parse(&state).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(
                7,
                rusqlite::types::Type::Text,
                format!("an artifact state: {state}").into(),
            )
        })?,
        created_ts: r.get(8)?,
        updated_ts: r.get(9)?,
        ended_ts: r.get(10)?,
    })
}

/// RFC 4648 base32 in lowercase, five bytes to eight characters (a trailing partial group is zero-padded, no `=`).
pub fn base32(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    for group in bytes.chunks(5) {
        let mut word = 0_u64;
        for i in 0..5 {
            word = (word << 8) | u64::from(group.get(i).copied().unwrap_or(0));
        }
        let chars = (group.len() * 8).div_ceil(5);
        for i in 0..chars {
            let index = usize::try_from((word >> (35 - 5 * i)) & 31).unwrap_or(0);
            out.push(char::from(ALPHABET.get(index).copied().unwrap_or(b'a')));
        }
    }
    out
}

/// `art-` and 8 base32 characters (40 random bits).
pub fn new_id() -> Result<String, Error> {
    Ok(format!("art-{}", base32(&random_bytes(5)?)))
}

pub fn get(db: &Db, workspace: &str, id: &str) -> Result<Option<Artifact>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM artifacts WHERE workspace=? AND id=?"),
            [workspace, id],
            read,
        )
        .optional()?)
}

/// The `open` or `ended` row of `file` (an archived one points at its archive, never at the file it came from).
pub fn live_by_file(db: &Db, workspace: &str, file: &Path) -> Result<Option<Artifact>, Error> {
    Ok(db
        .conn()
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM artifacts WHERE workspace=? AND file=? AND state IN ('open','ended')"
            ),
            [workspace, &file.to_string_lossy()],
            read,
        )
        .optional()?)
}

/// A workspace's artifacts, newest first, narrowed to one session and/or one ticket.
pub fn list(
    db: &Db,
    workspace: &str,
    session: Option<&str>,
    slug: Option<&str>,
) -> Result<Vec<Artifact>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM artifacts
          WHERE workspace=?1 AND (?2 IS NULL OR session=?2) AND (?3 IS NULL OR slug=?3)
          ORDER BY created_ts DESC, id"
    ))?;
    let rows = stmt
        .query_map(params![workspace, session, slug], read)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// What a publish records.
#[derive(Debug, Clone, Copy)]
pub struct NewArtifact<'a> {
    pub session: &'a str,
    pub slug: Option<&'a str>,
    pub file: &'a Path,
    pub title: &'a str,
    pub lavish_key: &'a str,
}

/// What a publish did to the file's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Published {
    Created,
    /// The file was already `open`: the same artifact, its title and key refreshed, its author kept.
    Unchanged,
    /// The file's artifact had ended: it is `open` again, owned by the republisher.
    Reopened,
}

/// Publish `new.file`: the file's open artifact again, its ended one reopened, else a new row.
pub fn publish(
    db: &Db,
    workspace: &str,
    new: &NewArtifact<'_>,
    now: f64,
) -> Result<(Artifact, Published), Error> {
    db.tx(|_| -> Result<(Artifact, Published), Error> {
        let file = new.file.to_string_lossy().into_owned();
        let how = match live_by_file(db, workspace, new.file)? {
            Some(held) if held.state == ArtifactState::Open => {
                db.conn().execute(
                    "UPDATE artifacts SET title=?, lavish_key=?, updated_ts=? WHERE workspace=? AND id=?",
                    params![new.title, new.lavish_key, now, workspace, held.id],
                )?;
                (held.id, Published::Unchanged)
            }
            Some(held) => {
                db.conn().execute(
                    "UPDATE artifacts SET state='open', ended_ts=NULL, session=?, slug=?, title=?, lavish_key=?, updated_ts=?
                      WHERE workspace=? AND id=?",
                    params![new.session, new.slug, new.title, new.lavish_key, now, workspace, held.id],
                )?;
                (held.id, Published::Reopened)
            }
            None => {
                let id = loop {
                    let id = new_id()?;
                    if get(db, workspace, &id)?.is_none() {
                        break id;
                    }
                };
                db.conn().execute(
                    "INSERT INTO artifacts (workspace, id, session, slug, file, title, lavish_key, state, created_ts, updated_ts)
                     VALUES (?, ?, ?, ?, ?, ?, ?, 'open', ?, ?)",
                    params![workspace, id, new.session, new.slug, file, new.title, new.lavish_key, now, now],
                )?;
                (id, Published::Created)
            }
        };
        let artifact = get(db, workspace, &how.0)?
            .ok_or_else(|| Error::internal(format!("artifact {} disappeared", how.0)))?;
        Ok((artifact, how.1))
    })
}

/// Rewrite an artifact's title (`updated_ts` moves).
pub fn set_title(db: &Db, workspace: &str, id: &str, title: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE artifacts SET title=?, updated_ts=? WHERE workspace=? AND id=?",
        params![title, now, workspace, id],
    )?;
    Ok(())
}

/// Rewrite the key lavish knows the artifact's file by (`updated_ts` moves).
pub fn set_key(db: &Db, workspace: &str, id: &str, key: &str, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE artifacts SET lavish_key=?, updated_ts=? WHERE workspace=? AND id=?",
        params![key, now, workspace, id],
    )?;
    Ok(())
}

/// `open` → `ended`; false when the artifact was not open.
pub fn set_ended(db: &Db, workspace: &str, id: &str, now: f64) -> Result<bool, Error> {
    let changed = db.conn().execute(
        "UPDATE artifacts SET state='ended', ended_ts=?, updated_ts=? WHERE workspace=? AND id=? AND state='open'",
        params![now, now, workspace, id],
    )?;
    Ok(changed > 0)
}
```

Check the `abcdefgh` vector: bytes `00 44 32 14 C7` = bits `00000 00010 00100 00110 01000 01010 00110 00111`... compute: 0x0044 3214 C7: binary 0000 0000 0100 0100 0011 0010 0001 0100 1100 0111 → 5-bit groups: 00000 00001 00010 00011 00100 00101 00110 00111 = 0..7 = a b c d e f g h ✓ — wait, regroup: `00000000 01000100 00110010 00010100 11000111` → `00000 00001 00010 00011 00100 00101 00110 00111`. ✓ so bytes are `[0x00, 0x44, 0x32, 0x14, 0xc7]` ✓.

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord lavish::store` and `cargo nextest run --locked -p overlord-db`
Expected: PASS (the schema test sees the two new rows).

- [x] **Step 5: Commit**

```bash
git add crates/overlord-db crates/overlord/src/lib.rs crates/overlord/src/lavish
git commit -m "feat(lavish): the artifacts table and its store"
```

---

### Task 6: The recorded contract of lavish's server half, and the adapter

**Files:**
- Create: `scripts/lavish-record.sh`, `crates/overlord/tests/fixtures/lavish/0.1.100/{health.json,sessions.json,chrome-loads-begin.json,artifact-loads-begin.json,artifact-page.html,artifact-page.csp,sdk-message-types.json}`
- Create: `crates/overlord/src/lavish/adapter.rs`; Modify: `crates/overlord/src/lavish/mod.rs`

**Interfaces:**
- Consumes: nothing of earlier tasks.
- Produces (module `crate::lavish::adapter`, the only code that knows lavish):
  - constants `APP`, `LOOPBACK`, `ARTIFACT_CSP`, `SDK_TAG`, `SDK_MESSAGES_USED: [&str; 6]`
  - `parse_health(body: &str, pin: &str) -> Result<Health, String>`, `pub struct Health { pub version: String, pub state_dir: String }`
  - `server_args(cli: &Path, port: u16) -> Vec<String>`, `child_env(state: &Path, home: &str, path: &str) -> Vec<(String, String)>`, `server_env(state, home, path)` (adds `LAVISH_AXI_HOST`)
  - `origin_of(port: u16) -> String`
  - `parse_opened(status: u16, body: &str) -> Result<String, Error>` (the lavish key), `parse_handoff(body) -> Result<Handoff, Error>`, `parse_load(status: u16, body) -> Result<Load, Error>`
  - `pub struct Handoff { pub chrome_load_token: String, pub artifact_load_sequence: u64 }`, `pub struct Load { pub artifact_load_token: String, pub artifact_revision: u64 }`
  - `async fn health(client, port, pin: &str) -> Result<Health, String>`, `async fn open(client, port, file: &Path) -> Result<String, Error>`, `async fn handshake(client, port, key: &str) -> Result<Load, Error>`, `async fn end(client, port, file: &Path) -> Result<(), Error>`, `async fn shutdown(client, port)`; a call refused at connect (nothing listens) fails with `Error::Unavailable` starting `GONE` (`pub const GONE: &str = "lavish is not listening"`), which `pub fn gone(e: &Error) -> bool` recognises
  - `enum Route<'a> { Page, Asset(&'a str), Sdk, Kit(&'a str) }`, `route_of(rest: &str, key: &str) -> Option<Route<'_>>`, `query_key(query: Option<&str>) -> Option<String>`
  - `artifact_src(cap: &str, key: &str, load: &Load, scheme: &str) -> String`
  - `rewrite_index(html: &str, cap: &str) -> Result<String, String>`
  - `security_headers(lavish_csp: Option<&str>, kit: bool) -> Vec<(&'static str, String)>`
  - `html_title(html: &str) -> Option<String>`

- [x] **Step 1: Write the recorder** — `scripts/lavish-record.sh` (executable):

```bash
#!/usr/bin/env bash
# Records what the installed lavish-axi answers to the calls the adapter makes (crates/overlord/src/lavish/adapter.rs),
# normalised so a re-record shows only what lavish changed, into crates/overlord/tests/fixtures/lavish/<version>/.
#   scripts/lavish-record.sh [<path to lavish's cli.mjs>]
# The default is the file `<root>/bin/lavish-axi` links to. Runs a throwaway server on a free loopback port with a
# temporary state dir, the way overlordd starts one, and stops it.
set -euo pipefail

repo=$(cd "$(dirname "$0")/.." && pwd)
root="${OVERLORD_ROOT:-$HOME/.local/share/overlord}"
cli="${1:-$root/bin/lavish-axi}"
cli=$(cd "$(dirname "$cli")" && pwd -P)/$(basename "$cli")
if [ -x "$root/bin/node" ]; then node="$root/bin/node"; else node=$(command -v node); fi
version=$("$node" "$cli" --version)
out="$repo/crates/overlord/tests/fixtures/lavish/$version"
mkdir -p "$out"

tmp=$(mktemp -d)
pid=""
trap '[ -n "$pid" ] && kill "$pid" 2>/dev/null; rm -rf "$tmp"' EXIT
mkdir -p "$tmp/state" "$tmp/art/.lavish/demo"
cat > "$tmp/art/.lavish/demo/index.html" <<'HTML'
<!doctype html>
<html data-theme="overlord"><head><meta charset="utf-8"><title>Billing options</title></head>
<body><h1>Billing options</h1><p>Hello <b>world</b></p>
<form data-lavish-question><button type="button" onclick="window.lavish && window.lavish.queuePrompt && window.lavish.queuePrompt({prompt:'x',text:'y'})">go</button></form>
<img src="pic.svg"></body></html>
HTML
echo '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>' > "$tmp/art/.lavish/demo/pic.svg"

port=$("$node" -e 'const s=require("net").createServer().listen(0,"127.0.0.1",()=>{console.log(s.address().port);s.close()})')
base="http://127.0.0.1:$port"
env -i HOME="$HOME" PATH="$PATH" LAVISH_AXI_HOST=127.0.0.1 LAVISH_AXI_STATE_DIR="$tmp/state" \
  LAVISH_AXI_NO_OPEN=1 LAVISH_AXI_TELEMETRY=0 "$node" "$cli" server --port "$port" > "$tmp/server.log" 2>&1 &
pid=$!
for _ in $(seq 1 100); do curl -fsS "$base/health" > /dev/null 2>&1 && break; sleep 0.1; done

curl -fsS "$base/health" | jq -S '.state_id="<state_id>" | .process_id="<process_id>" | .state_dir="<state_dir>"' > "$out/health.json"
file="$(cd "$tmp/art/.lavish/demo" && pwd -P)/index.html"
sessions=$(curl -fsS -X POST -H 'content-type: application/json' -d "{\"file\":\"$file\",\"reopen\":true}" "$base/api/sessions")
key=$(jq -r .key <<<"$sessions")
jq -S '.key="<key>" | .file="<file>" | .url="<url>"' <<<"$sessions" > "$out/sessions.json"
handoff=$(curl -fsS -X POST -H "Origin: $base" "$base/api/$key/chrome-loads/begin")
jq -S '.chrome_load_token="<token>"' <<<"$handoff" > "$out/chrome-loads-begin.json"
chrome=$(jq -r .chrome_load_token <<<"$handoff")
load=$(curl -fsS -X POST -H 'content-type: application/json' \
  -d "{\"request_id\":\"r1\",\"request_sequence\":1,\"chrome_load_token\":\"$chrome\"}" "$base/api/$key/artifact-loads/begin")
jq -S '.artifact_load_token="<token>"' <<<"$load" > "$out/artifact-loads-begin.json"
token=$(jq -r .artifact_load_token <<<"$load")
revision=$(jq -r .artifact_revision <<<"$load")
curl -fsS -D "$tmp/page.headers" "$base/artifact/$key/index.html?artifact_load_token=$token&artifact_revision=$revision" \
  | sed -e "s/key=$key/key=<key>/" -e "s/artifact_load_token=$token/artifact_load_token=<token>/" > "$out/artifact-page.html"
grep -i '^content-security-policy:' "$tmp/page.headers" | tr -d '\r' | sed 's/^[^:]*: //' > "$out/artifact-page.csp"
curl -fsS "$base/sdk.js?key=$key&artifact_revision=$revision&artifact_load_token=$token" \
  | grep -o 'lavish:[A-Za-z]*' | sort -u | jq -R . | jq -s . > "$out/sdk-message-types.json"
echo "recorded lavish-axi $version into $out"
```

- [x] **Step 2: Record**

```bash
chmod +x scripts/lavish-record.sh
scripts/lavish-record.sh
git status --short crates/overlord/tests/fixtures/lavish
```

Expected output: `recorded lavish-axi 0.1.100 into …/fixtures/lavish/0.1.100` and seven new files (the recorder ran under the pinned install from Task 3's `doctor --host --fix`; with no install yet, pass the cli path: `scripts/lavish-record.sh /Users/dev/.npm/_npx/973e8f3b22cc7859/node_modules/lavish-axi/dist/cli.mjs`). The files must read exactly:

`health.json`:
```json
{
  "app": "lavish-axi",
  "hosts": [
    "127.0.0.1"
  ],
  "listeners": [],
  "ok": true,
  "process_id": "<process_id>",
  "requested_hosts": [
    "127.0.0.1"
  ],
  "state_dir": "<state_dir>",
  "state_id": "<state_id>",
  "version": "0.1.100"
}
```
`sessions.json`: `{"file": "<file>", "key": "<key>", "status": "opened", "url": "<url>"}` (jq-formatted over four lines). `chrome-loads-begin.json`: `artifact_load_sequence: 0`, `artifact_load_token: ""`, `artifact_revision: 0`, `chrome_load_token: "<token>"`. `artifact-loads-begin.json`: `artifact_load_token: "<token>"`, `artifact_revision: 1`. `artifact-page.csp`: `sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads`. `sdk-message-types.json`: a sorted JSON array of 27 `lavish:<Name>` strings including `lavish:documentMeta`, `lavish:queuePrompt`, `lavish:restoreScroll`, `lavish:revealElement`, `lavish:sendQueuedPrompts`, `lavish:setAnnotationMode`. `artifact-page.html` ends with `<img src="pic.svg"><script src="/sdk.js?key=<key>&artifact_revision=1&artifact_load_token=<token>"></script></body></html>`. A different result is a finding: stop and report it before going on.

- [x] **Step 3: Write the failing tests** — the unit tests of `adapter.rs` (the file starts with just this module; Step 5 adds the code above it):

```rust
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use std::path::Path;

    use super::*;

    macro_rules! fixture {
        ($file:literal) => {
            include_str!(concat!("../../tests/fixtures/lavish/0.1.100/", $file))
        };
    }

    fn pin() -> String {
        crate::tool_pins::get(crate::tool_pins::Kind::Npm, "lavish-axi").unwrap().version.clone()
    }

    #[test]
    fn the_fixtures_are_the_pins_version() {
        assert_eq!(pin(), "0.1.100", "re-record with scripts/lavish-record.sh and move the fixtures to the new version's folder");
    }

    #[test]
    fn the_recorded_health_is_ready_and_a_wrong_version_or_host_is_refused() {
        let health = parse_health(fixture!("health.json"), "0.1.100").unwrap();
        assert_eq!(health.version, "0.1.100");
        let wrong = parse_health(fixture!("health.json"), "0.1.101").unwrap_err();
        assert!(wrong.contains("0.1.100") && wrong.contains("0.1.101"), "{wrong}");
        let beyond = fixture!("health.json").replace("\"hosts\": [\n    \"127.0.0.1\"\n  ]", "\"hosts\": [\n    \"127.0.0.1\",\n    \"100.64.0.1\"\n  ]");
        assert!(parse_health(&beyond, "0.1.100").unwrap_err().contains("127.0.0.1 alone"));
        assert!(parse_health("{\"ok\":false,\"app\":\"lavish-axi\"}", "0.1.100").is_err());
        assert!(parse_health("{\"ok\":true,\"app\":\"other\"}", "0.1.100").is_err());
        assert!(parse_health("nope", "0.1.100").is_err());
    }

    #[test]
    fn the_recorded_session_and_handshakes_parse() {
        assert_eq!(parse_opened(200, fixture!("sessions.json")).unwrap(), "<key>");
        let user_ended = r#"{"key":"k","status":"user-ended"}"#;
        assert!(parse_opened(200, user_ended).is_err());
        let refused = parse_opened(400, r#"{"status":"error","code":"VALIDATION_ERROR","error":"Lavish Editor expects an HTML file"}"#).unwrap_err();
        assert_eq!(refused.to_string(), "Lavish Editor expects an HTML file");
        let handoff = parse_handoff(fixture!("chrome-loads-begin.json")).unwrap();
        assert_eq!((handoff.chrome_load_token.as_str(), handoff.artifact_load_sequence), ("<token>", 0));
        let load = parse_load(200, fixture!("artifact-loads-begin.json")).unwrap();
        assert_eq!((load.artifact_load_token.as_str(), load.artifact_revision), ("<token>", 1));
        let stale = parse_load(409, r#"{"status":"out-of-order"}"#).unwrap_err();
        assert!(stale.to_string().contains("out-of-order"), "{stale}");
    }

    #[test]
    fn the_server_starts_with_exactly_the_four_variables_and_home_and_path() {
        let env = server_env(Path::new("/s/lavish"), "/h", "/n:/r/bin");
        let names: Vec<&str> = env.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            names,
            ["LAVISH_AXI_STATE_DIR", "LAVISH_AXI_NO_OPEN", "LAVISH_AXI_TELEMETRY", "HOME", "PATH", "LAVISH_AXI_HOST"]
        );
        let value = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str());
        assert_eq!(value("LAVISH_AXI_HOST"), Some("127.0.0.1"));
        assert_eq!(value("LAVISH_AXI_STATE_DIR"), Some("/s/lavish"));
        assert_eq!(value("LAVISH_AXI_NO_OPEN"), Some("1"));
        assert_eq!(value("LAVISH_AXI_TELEMETRY"), Some("0"));
        assert_eq!(child_env(Path::new("/s/lavish"), "/h", "/p").len(), 5);
        assert_eq!(
            server_args(Path::new("/c/cli.mjs"), 4410),
            ["/c/cli.mjs", "server", "--port", "4410"]
        );
        assert_eq!(origin_of(4410), "http://127.0.0.1:4410");
    }

    #[test]
    fn the_recorded_page_is_rewritten_once_and_a_page_without_lavishs_tag_is_refused() {
        let page = fixture!("artifact-page.html");
        let rewritten = rewrite_index(page, "CAP").unwrap();
        assert!(rewritten.contains(
            "<script src=\"/lavish/v/CAP/sdk.js?key=<key>&artifact_revision=1&artifact_load_token=<token>\"></script><link rel=\"stylesheet\" href=\"/lavish/v/CAP/_overlord/theme.css\"><script src=\"/lavish/v/CAP/_overlord/bridge.js\"></script></body>"
        ), "{rewritten}");
        assert_eq!(rewritten.matches("sdk.js").count(), 1);
        assert!(!rewritten.contains("src=\"/sdk.js"));
        // The author's own markup is untouched.
        assert!(rewritten.starts_with("<!doctype html>\n<html data-theme=\"overlord\">"));
        assert!(rewritten.contains("<img src=\"pic.svg\">"));
        let refused = rewrite_index("<html><body>x</body></html>", "CAP").unwrap_err();
        assert!(refused.contains(SDK_TAG), "{refused}");
        assert!(rewrite_index("<script src=\"/sdk.js?key=1\"", "CAP").is_err());
    }

    #[test]
    fn the_sdk_still_speaks_every_message_the_viewer_relies_on() {
        let recorded: Vec<String> = serde_json::from_str(fixture!("sdk-message-types.json")).unwrap();
        for used in SDK_MESSAGES_USED {
            assert!(recorded.iter().any(|m| m == used), "lavish's sdk.js no longer mentions {used}");
        }
    }

    #[test]
    fn the_proxy_serves_only_the_capabilitys_key_and_never_a_path_that_climbs() {
        assert_eq!(route_of("artifact/k1/index.html", "k1"), Some(Route::Page));
        assert_eq!(route_of("artifact/k1/img/pic.svg", "k1"), Some(Route::Asset("img/pic.svg")));
        assert_eq!(route_of("artifact/k2/index.html", "k1"), None);
        assert_eq!(route_of("artifact/k1/", "k1"), None);
        assert_eq!(route_of("artifact/k1/../k2/index.html", "k1"), None);
        assert_eq!(route_of("artifact/k1/a/../../x", "k1"), None);
        assert_eq!(route_of("sdk.js", "k1"), Some(Route::Sdk));
        assert_eq!(route_of("_overlord/theme.css", "k1"), Some(Route::Kit("theme.css")));
        assert_eq!(route_of("_overlord/fonts/a.woff2", "k1"), None);
        assert_eq!(route_of("_overlord/..", "k1"), None);
        assert_eq!(route_of("whiteboard-frame", "k1"), None);
        assert_eq!(route_of("api/sessions", "k1"), None);
        assert_eq!(query_key(Some("key=k1&artifact_revision=2")).as_deref(), Some("k1"));
        assert_eq!(query_key(Some("artifact_revision=2")), None);
        assert_eq!(query_key(None), None);
    }

    #[test]
    fn the_frame_src_carries_the_load_and_the_scheme() {
        let load = Load { artifact_load_token: "t o/k".to_owned(), artifact_revision: 7 };
        assert_eq!(
            artifact_src("CAP", "k1", &load, "dark"),
            "/lavish/v/CAP/artifact/k1/index.html?artifact_load_token=t%20o%2Fk&artifact_revision=7&overlord_scheme=dark"
        );
    }

    #[test]
    fn the_headers_keep_lavishs_sandbox_and_add_ours() {
        let headers = security_headers(Some(fixture!("artifact-page.csp").trim()), false);
        let get = |name: &str| headers.iter().find(|(k, _)| *k == name).map(|(_, v)| v.as_str());
        assert_eq!(
            get("content-security-policy"),
            Some("sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads; frame-ancestors 'self'")
        );
        assert_eq!(get("referrer-policy"), Some("no-referrer"));
        assert_eq!(get("cache-control"), Some("no-store"));
        assert_eq!(get("x-content-type-options"), Some("nosniff"));
        assert_eq!(get("access-control-allow-origin"), None);
        // sdk.js carries no CSP of lavish's: the sandbox is ours.
        let sdk = security_headers(None, false);
        assert!(sdk.iter().any(|(k, v)| *k == "content-security-policy" && v == &format!("{ARTIFACT_CSP}; frame-ancestors 'self'")));
        let kit = security_headers(None, true);
        assert!(kit.iter().any(|(k, v)| *k == "access-control-allow-origin" && v == "*"));
    }

    #[test]
    fn a_title_is_the_pages_first_one_decoded_and_squeezed() {
        assert_eq!(html_title(fixture!("artifact-page.html")).as_deref(), Some("Billing options"));
        assert_eq!(
            html_title("<HEAD><TITLE>\n  A &amp; B &lt;c&gt;\n  d </TITLE></HEAD>").as_deref(),
            Some("A & B <c> d")
        );
        assert_eq!(html_title("<p>none</p>"), None);
        assert_eq!(html_title("<title>   </title>"), None);
    }

    #[tokio::test]
    async fn a_call_to_a_port_nothing_listens_on_is_gone_and_other_failures_are_not() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let err = open(&client, port, Path::new("/x/index.html")).await.unwrap_err();
        assert!(gone(&err), "{}", err.message());
        assert!(!gone(&Error::Unavailable("lavish did not answer: timed out".to_owned())));
        assert!(!gone(&Error::refused("lavish is not listening")));
    }
}
```

- [x] **Step 4: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord lavish::adapter`
Expected: compile errors (`parse_health` and the rest are missing).

- [x] **Step 5: Implement** `crates/overlord/src/lavish/adapter.rs` (add `pub mod adapter;` to `mod.rs`):

```rust
//! The one place that knows lavish-axi's server: its start (arguments and environment), its `/health`, the calls that
//! open a session, hand an artifact load to a viewer and end a session, the paths its content is served under, the tag it
//! injects into a page and the messages its SDK speaks. Everything here was read from, and is pinned by the recorded
//! answers of, lavish-axi 0.1.100 (`tests/fixtures/lavish/<version>/`, `scripts/lavish-record.sh`); a pin bump that
//! changes any of it fails a test in this file first.

use std::path::Path;
use std::time::Duration;

use overlord_core::Error;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use serde_json::{Value, json};

/// What `/health` names itself.
pub const APP: &str = "lavish-axi";
/// The one address lavish is started on and asked at.
pub const LOOPBACK: &str = "127.0.0.1";
/// The `content-security-policy` lavish sends with an artifact's page and assets: every capability but the page's own
/// origin. A document under it, framed without `allow-same-origin`, has an opaque origin.
pub const ARTIFACT_CSP: &str = "sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads";
/// The tag lavish injects into every artifact page, before its closing `</body>`.
pub const SDK_TAG: &str = "<script src=\"/sdk.js?";
/// The `lavish:` messages the viewer sends to or hears from the frame (`web/src/features/artifacts/lavishProtocol.ts`);
/// the recorded `sdk.js` must still mention each.
pub const SDK_MESSAGES_USED: [&str; 6] = [
    "lavish:queuePrompt",
    "lavish:sendQueuedPrompts",
    "lavish:documentMeta",
    "lavish:setAnnotationMode",
    "lavish:restoreScroll",
    "lavish:revealElement",
];

const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// The arguments after `node`: lavish's cli, then `server --port <port>`.
pub fn server_args(cli: &Path, port: u16) -> Vec<String> {
    vec![
        cli.to_string_lossy().into_owned(),
        "server".to_owned(),
        "--port".to_owned(),
        port.to_string(),
    ]
}

/// The environment of every lavish process Overlord runs: lavish's own state apart from the user's `~/.lavish-axi`, no
/// browser, no telemetry (lavish reports usage to a third party unless `LAVISH_AXI_TELEMETRY` is `0`), and `HOME` and
/// `PATH` (whose first entry is the folder of the node that runs it).
pub fn child_env(state: &Path, home: &str, path: &str) -> Vec<(String, String)> {
    vec![
        ("LAVISH_AXI_STATE_DIR".to_owned(), state.to_string_lossy().into_owned()),
        ("LAVISH_AXI_NO_OPEN".to_owned(), "1".to_owned()),
        ("LAVISH_AXI_TELEMETRY".to_owned(), "0".to_owned()),
        ("HOME".to_owned(), home.to_owned()),
        ("PATH".to_owned(), path.to_owned()),
    ]
}

/// [`child_env`] plus the explicit loopback host, which turns off lavish's automatic Tailscale binding.
pub fn server_env(state: &Path, home: &str, path: &str) -> Vec<(String, String)> {
    let mut env = child_env(state, home, path);
    env.push(("LAVISH_AXI_HOST".to_owned(), LOOPBACK.to_owned()));
    env
}

/// The origin lavish compares a handoff's `Origin` header with.
pub fn origin_of(port: u16) -> String {
    format!("http://{LOOPBACK}:{port}")
}

/// What `/health` says of a server that is ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub version: String,
    pub state_dir: String,
}

/// A text field of a lavish answer (the workspace denies `indexing_slicing`, `Value`'s `[]` included).
fn text<'a>(said: &'a Value, name: &str) -> Option<&'a str> {
    said.get(name).and_then(Value::as_str)
}

/// A ready lavish at `pin` listening on loopback alone; else what is wrong.
pub fn parse_health(body: &str, pin: &str) -> Result<Health, String> {
    let said: Value = serde_json::from_str(body).map_err(|e| format!("/health is not JSON: {e}"))?;
    if said.get("ok") != Some(&Value::Bool(true)) || text(&said, "app") != Some(APP) {
        return Err(format!("/health does not say ok from {APP}: {body}"));
    }
    let version = text(&said, "version").unwrap_or_default();
    if version != pin {
        return Err(format!("lavish-axi {version} answered, pins.lock says {pin}"));
    }
    let hosts: Vec<&str> = said
        .get("hosts")
        .and_then(Value::as_array)
        .map_or_else(Vec::new, |hosts| hosts.iter().filter_map(Value::as_str).collect());
    if hosts.is_empty() || hosts.iter().any(|host| *host != LOOPBACK) {
        return Err(format!("lavish listens on {hosts:?}, not on {LOOPBACK} alone"));
    }
    Ok(Health {
        version: version.to_owned(),
        state_dir: text(&said, "state_dir").unwrap_or_default().to_owned(),
    })
}

/// The key lavish gave the file: `POST /api/sessions {file, reopen: true}`'s answer.
pub fn parse_opened(status: u16, body: &str) -> Result<String, Error> {
    let said: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    match (status, text(&said, "status"), text(&said, "key")) {
        (200, Some("opened"), Some(key)) => Ok(key.to_owned()),
        (400, _, _) => Err(Error::refused(
            text(&said, "error").unwrap_or("lavish refused the file").to_owned(),
        )),
        _ => Err(Error::Unavailable(format!("lavish did not open the file ({status}): {body}"))),
    }
}

/// `POST /api/<key>/chrome-loads/begin`'s answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handoff {
    pub chrome_load_token: String,
    /// The sequence of the load that is current now: the next one asks for one more.
    pub artifact_load_sequence: u64,
}

pub fn parse_handoff(body: &str) -> Result<Handoff, Error> {
    let said: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    match text(&said, "chrome_load_token") {
        Some(token) => Ok(Handoff {
            chrome_load_token: token.to_owned(),
            artifact_load_sequence: said.get("artifact_load_sequence").and_then(Value::as_u64).unwrap_or(0),
        }),
        None => Err(Error::Unavailable(format!("lavish's handoff has no token: {body}"))),
    }
}

/// `POST /api/<key>/artifact-loads/begin`'s answer: what the page and the SDK are fetched with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Load {
    pub artifact_load_token: String,
    pub artifact_revision: u64,
}

pub fn parse_load(status: u16, body: &str) -> Result<Load, Error> {
    let said: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    match (status, text(&said, "artifact_load_token"), said.get("artifact_revision").and_then(Value::as_u64)) {
        (200, Some(token), Some(revision)) => Ok(Load {
            artifact_load_token: token.to_owned(),
            artifact_revision: revision,
        }),
        _ => Err(Error::Unavailable(format!(
            "lavish refused the artifact load ({status}): {}",
            text(&said, "status").unwrap_or(body)
        ))),
    }
}

/// What a call answers when nothing listens on lavish's port any more: the server exited and its exit is not seen yet.
pub const GONE: &str = "lavish is not listening";

/// The call failed because lavish was gone ([`GONE`]): the caller may start it again (`Lavish::lost`, `ensure`) and retry
/// once.
pub fn gone(e: &Error) -> bool {
    matches!(e, Error::Unavailable(message) if message.starts_with(GONE))
}

async fn send(request: reqwest::RequestBuilder) -> Result<(u16, String), Error> {
    let reply = request
        .timeout(CALL_TIMEOUT)
        .send()
        .await
        .map_err(|e| {
            if e.is_connect() {
                Error::Unavailable(format!("{GONE}: {e}"))
            } else {
                Error::Unavailable(format!("lavish did not answer: {e}"))
            }
        })?;
    let status = reply.status().as_u16();
    let body = reply
        .text()
        .await
        .map_err(|e| Error::Unavailable(format!("lavish's answer was cut: {e}")))?;
    Ok((status, body))
}

/// `GET /health` of the server on `port`.
pub async fn health(client: &reqwest::Client, port: u16, pin: &str) -> Result<Health, String> {
    let url = format!("{}/health", origin_of(port));
    let reply = client
        .get(url)
        .timeout(Duration::from_secs(1))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = reply.status();
    let body = reply.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!("/health answered {status}"));
    }
    parse_health(&body, pin)
}

/// Open (or resume) a session on `file`, `reopen` set so an artifact its viewer ended once still opens: lavish's key for it.
pub async fn open(client: &reqwest::Client, port: u16, file: &Path) -> Result<String, Error> {
    let (status, body) = send(
        client
            .post(format!("{}/api/sessions", origin_of(port)))
            .json(&json!({ "file": file, "reopen": true })),
    )
    .await?;
    parse_opened(status, &body)
}

/// The load a viewer fetches the page with: lavish requires the handoff's `Origin` to be its own, and the load sequence
/// to be at least the last one's (one more than the handoff says is current), with a request id of its own.
pub async fn handshake(client: &reqwest::Client, port: u16, key: &str) -> Result<Load, Error> {
    let origin = origin_of(port);
    let (_, body) = send(
        client
            .post(format!("{origin}/api/{key}/chrome-loads/begin"))
            .header("origin", &origin),
    )
    .await?;
    let handoff = parse_handoff(&body)?;
    let request_id = crate::digest::hex(&crate::digest::random_bytes(8)?);
    let (status, body) = send(
        client
            .post(format!("{origin}/api/{key}/artifact-loads/begin"))
            .json(&json!({
                "request_id": request_id,
                "request_sequence": handoff.artifact_load_sequence + 1,
                "chrome_load_token": handoff.chrome_load_token,
            })),
    )
    .await?;
    parse_load(status, &body)
}

/// End the session on `file`, as its author does (it reopens with a plain publish).
pub async fn end(client: &reqwest::Client, port: u16, file: &Path) -> Result<(), Error> {
    let (status, body) = send(
        client
            .post(format!("{}/api/end", origin_of(port)))
            .json(&json!({ "file": file })),
    )
    .await?;
    if status == 200 {
        Ok(())
    } else {
        Err(Error::Unavailable(format!("lavish did not end the session ({status}): {body}")))
    }
}

/// Ask the server to stop (`reason: "stop"`); an answer is all that is waited for.
pub async fn shutdown(client: &reqwest::Client, port: u16) {
    let _ = send(
        client
            .post(format!("{}/shutdown", origin_of(port)))
            .json(&json!({ "reason": "stop" })),
    )
    .await;
}

/// What a request path under a capability may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route<'a> {
    /// `artifact/<key>/index.html`
    Page,
    /// `artifact/<key>/<asset path>`
    Asset(&'a str),
    /// `sdk.js`
    Sdk,
    /// `_overlord/<file>`: the Overlord kit, served from the web build.
    Kit(&'a str),
}

/// The route `rest` (the path after `/lavish/v/<cap>/`) names for a capability on `key`; none for anything else.
pub fn route_of<'a>(rest: &'a str, key: &str) -> Option<Route<'a>> {
    if rest == "sdk.js" {
        return Some(Route::Sdk);
    }
    if let Some(file) = rest.strip_prefix("_overlord/") {
        let plain = !file.is_empty() && !file.contains('/') && !file.starts_with('.');
        return plain.then_some(Route::Kit(file));
    }
    let tail = rest
        .strip_prefix("artifact/")?
        .strip_prefix(key)?
        .strip_prefix('/')?;
    if tail == "index.html" {
        return Some(Route::Page);
    }
    let climbs = tail.split('/').any(|part| part == ".." || part == ".");
    (!tail.is_empty() && !climbs).then_some(Route::Asset(tail))
}

/// The `key` of an `sdk.js` request's query.
pub fn query_key(query: Option<&str>) -> Option<String> {
    url::form_urlencoded::parse(query?.as_bytes())
        .find(|(name, _)| name == "key")
        .map(|(_, value)| value.into_owned())
}

/// What a query value is encoded with: everything but unreserved characters.
const QUERY_VALUE: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'&')
    .add(b'+')
    .add(b'/')
    .add(b':')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'?')
    .add(b'@')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// The `src` a viewer's iframe loads: the page under its capability, with the load lavish checks and the scheme the
/// Overlord bridge themes the page by.
pub fn artifact_src(cap: &str, key: &str, load: &Load, scheme: &str) -> String {
    format!(
        "/lavish/v/{cap}/artifact/{key}/index.html?artifact_load_token={}&artifact_revision={}&overlord_scheme={scheme}",
        utf8_percent_encode(&load.artifact_load_token, QUERY_VALUE),
        load.artifact_revision
    )
}

/// The page with lavish's SDK tag moved under the capability's path, then the Overlord theme and bridge after it. A
/// page without the tag means lavish changed its injection: refused, naming what was looked for.
pub fn rewrite_index(html: &str, cap: &str) -> Result<String, String> {
    let at = html.find(SDK_TAG).ok_or_else(|| {
        format!("adapter check failed: index.html carries no `{SDK_TAG}` tag (lavish no longer injects its SDK as pinned)")
    })?;
    let (head, rest) = html.split_at(at);
    let close = rest
        .find("</script>")
        .ok_or_else(|| "adapter check failed: lavish's SDK tag is not closed".to_owned())?
        + "</script>".len();
    let (tag, tail) = rest.split_at(close);
    let moved = tag.replacen(SDK_TAG, &format!("<script src=\"/lavish/v/{cap}/sdk.js?"), 1);
    Ok(format!(
        "{head}{moved}<link rel=\"stylesheet\" href=\"/lavish/v/{cap}/_overlord/theme.css\"><script src=\"/lavish/v/{cap}/_overlord/bridge.js\"></script>{tail}"
    ))
}

/// The headers overlordd sets on every proxied answer: lavish's own CSP (or the pinned one, when lavish sent none) plus
/// `frame-ancestors 'self'`, no referrer (so an artifact's CDN request never carries the capability), no cache and no
/// sniffing; the Overlord kit's files also open to the opaque origin's CORS-mode font loads.
pub fn security_headers(lavish_csp: Option<&str>, kit: bool) -> Vec<(&'static str, String)> {
    let mut headers = vec![
        (
            "content-security-policy",
            format!("{}; frame-ancestors 'self'", lavish_csp.unwrap_or(ARTIFACT_CSP)),
        ),
        ("referrer-policy", "no-referrer".to_owned()),
        ("cache-control", "no-store".to_owned()),
        ("x-content-type-options", "nosniff".to_owned()),
    ];
    if kit {
        headers.push(("access-control-allow-origin", "*".to_owned()));
    }
    headers
}

/// The page's first `<title>`: entities decoded, whitespace squeezed; none when it is absent or blank.
pub fn html_title(html: &str) -> Option<String> {
    // ASCII lowercasing keeps every byte offset, so the match positions index `html` itself.
    let lower = html.to_ascii_lowercase();
    let open = lower.find("<title")?;
    let start = open + lower.get(open..)?.find('>')? + 1;
    let end = start + lower.get(start..)?.find("</title>")?;
    let raw = html.get(start..end)?;
    let decoded = raw
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let squeezed = decoded.split_whitespace().collect::<Vec<_>>().join(" ");
    (!squeezed.is_empty()).then_some(squeezed)
}
```

- [x] **Step 6: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord lavish::adapter`
Expected: PASS. Run `cargo clippy --locked -p overlord --all-targets -- -D warnings` and fix lints in the new files.

- [x] **Step 7: Commit**

```bash
git add scripts/lavish-record.sh crates/overlord/tests/fixtures/lavish crates/overlord/src/lavish
git commit -m "feat(lavish): the adapter and the recorded contract of lavish's server half"
```

---

### Task 7: `Tools`: node, lavish's cli and the child environment

**Files:**
- Create: `crates/overlord/src/lavish/tools.rs`; Modify: `crates/overlord/src/lavish/mod.rs` (`pub mod tools;`)

**Interfaces:**
- Consumes: `doctor::host::find_program`, `adapter::{child_env, server_env, server_args}`, `tool_pins`, `doctor::host::{at_least, version_in}`.
- Produces: `pub const NODE_FLOOR: &str = "22.0.0"` (lavish-axi declares `engines.node >=22`); `pub struct Tools { pub node: PathBuf, pub cli: PathBuf, … }` with
  - `Tools::of(env: &Env, exec: &dyn Exec) -> Result<Tools, Error>` (state dir `<state>/lavish`),
  - `Tools::of_in(env, exec, state: PathBuf) -> Result<Tools, Error>` (any state dir: the wrapper uses a temporary one),
  - `argv(&self, args: &[String]) -> Vec<String>` = `[node, cli, args…]`,
  - `server_args(&self, port: u16) -> Vec<String>` = what follows `node`,
  - `env(&self) -> Vec<(String, String)>` (`child_env`), `server_env(&self) -> Vec<(String, String)>`,
  - `state_dir(&self) -> &Path`.
  Node is `find_program(env, "node")`: `<root>/bin`, then `PATH`, never a hard-coded path; it must be at least `NODE_FLOOR`. The cli is `<root>/tools/lavish-axi-<pin>/node_modules/lavish-axi/dist/cli.mjs`. `PATH` for the child is `<node's folder>:<root>/bin:<the caller's PATH>`.

- [x] **Step 1: Write the failing tests** (`tools.rs`'s `mod tests`):

```rust
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    use overlord_core::exec::{FakeExec, Ran};
    use overlord_core::Env;

    use super::*;

    fn exe(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// A root with the pinned lavish install; node is wherever `node_dir` says (None: nowhere).
    fn world(node_dir: Option<&Path>, cli: bool) -> (tempfile::TempDir, Env) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        if let Some(node_dir) = node_dir {
            exe(&node_dir.join("node"));
        }
        if cli {
            let pin = crate::tool_pins::get(crate::tool_pins::Kind::Npm, "lavish-axi").unwrap();
            let file = root.join("tools").join(format!("{}-{}", pin.name, pin.version)).join(&pin.bins()[0]);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "").unwrap();
        }
        let path = node_dir.map_or("/usr/bin".to_owned(), |d| format!("{}:/usr/bin", d.display()));
        let env = Env::empty()
            .with("OVERLORD_ROOT", root.to_string_lossy())
            .with("OVERLORD_STATE_DIR", dir.path().join("state").to_string_lossy())
            .with("HOME", dir.path().join("home").to_string_lossy())
            .with("PATH", path);
        (dir, env)
    }

    fn node_says(version: &str) -> FakeExec {
        FakeExec::new().on("--version", Ran::ok(format!("{version}\n")))
    }

    #[test]
    fn node_on_path_outside_the_runtime_is_the_one_used_and_leads_the_childs_path() {
        let homebrew = tempfile::tempdir().unwrap();
        let (dir, env) = world(Some(homebrew.path()), true);
        let tools = Tools::of(&env, &node_says("v26.13.1")).unwrap();
        assert_eq!(tools.node, homebrew.path().join("node"));
        assert!(tools.cli.ends_with("tools/lavish-axi-0.1.100/node_modules/lavish-axi/dist/cli.mjs"));
        assert_eq!(tools.state_dir(), dir.path().join("state/lavish"));
        let value = |env: &[(String, String)], name: &str| {
            env.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone())
        };
        let path = value(&tools.env(), "PATH").unwrap();
        let root_bin = dir.path().join("root/bin");
        assert_eq!(
            path,
            format!("{}:{}:/usr/bin", homebrew.path().display(), root_bin.display())
        );
        assert_eq!(value(&tools.server_env(), "LAVISH_AXI_HOST").as_deref(), Some("127.0.0.1"));
        assert_eq!(value(&tools.env(), "LAVISH_AXI_HOST"), None);
        assert_eq!(
            tools.argv(&["design".to_owned()]),
            [tools.node.to_string_lossy().into_owned(), tools.cli.to_string_lossy().into_owned(), "design".to_owned()]
        );
        assert_eq!(tools.server_args(4410)[1..], ["server", "--port", "4410"]);
    }

    #[test]
    fn a_missing_node_a_node_below_the_floor_and_a_missing_install_are_refused_with_the_fix() {
        let (_dir, env) = world(None, true);
        let refused = Tools::of(&env, &node_says("v26.13.1")).unwrap_err().to_string();
        assert!(refused.contains("node") && refused.contains("overlord doctor --host --fix"), "{refused}");
        let homebrew = tempfile::tempdir().unwrap();
        let (_dir, env) = world(Some(homebrew.path()), true);
        let old = Tools::of(&env, &node_says("v20.11.0")).unwrap_err().to_string();
        assert!(old.contains("20.11.0") && old.contains(NODE_FLOOR), "{old}");
        let (_dir, env) = world(Some(homebrew.path()), false);
        let bare = Tools::of(&env, &node_says("v26.13.1")).unwrap_err().to_string();
        assert!(bare.contains("lavish-axi 0.1.100 is not installed") && bare.contains("overlord doctor --host --fix"), "{bare}");
    }
}
```

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord lavish::tools`
Expected: compile error.

- [x] **Step 3: Implement** `tools.rs`:

```rust
//! What runs lavish-axi on this host: the node `doctor --host` finds (the runtime's `bin/`, else `PATH`: Homebrew's counts),
//! lavish's own `cli.mjs` from the install `doctor --host --fix` made, and the environment every lavish process gets. The
//! supervisor (`runtime`), the wrapper command and the archive all start from here.

use std::path::{Path, PathBuf};
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::state::StateDir;
use overlord_core::version::overlord_root;
use overlord_core::{Env, Error};

use super::adapter;
use crate::doctor::host::{at_least, find_program, version_in};
use crate::tool_pins::{self, Kind};

/// The oldest node lavish-axi runs on (`engines.node` of its package).
pub const NODE_FLOOR: &str = "22.0.0";

/// A node, lavish's cli and the state dir a lavish process of this host uses.
#[derive(Debug, Clone)]
pub struct Tools {
    pub node: PathBuf,
    pub cli: PathBuf,
    state: PathBuf,
    home: String,
    path: String,
}

impl Tools {
    /// The tools with lavish's state under `<state>/lavish`.
    pub fn of(env: &Env, exec: &dyn Exec) -> Result<Tools, Error> {
        let state = StateDir::resolve(env)?.path().join("lavish");
        Tools::of_in(env, exec, state)
    }

    /// The tools with lavish's state in `state`.
    pub fn of_in(env: &Env, exec: &dyn Exec, state: PathBuf) -> Result<Tools, Error> {
        let fix = "run `overlord doctor --host --fix`";
        let node = find_program(env, "node").ok_or_else(|| {
            Error::refused(format!(
                "node is in neither the runtime's bin/ nor on PATH: {fix}"
            ))
        })?;
        let said = exec.run(
            &Call::new([node.to_string_lossy().as_ref(), "--version"]).timeout(Duration::from_secs(5)),
        );
        let version = version_in(&format!("{}\n{}", said.out, said.err)).ok_or_else(|| {
            Error::refused(format!("{} printed no version: {fix}", node.display()))
        })?;
        if !at_least(&version, NODE_FLOOR) {
            return Err(Error::refused(format!(
                "node {version} is older than {NODE_FLOOR}, which lavish-axi needs: {fix}"
            )));
        }
        let pin = tool_pins::get(Kind::Npm, "lavish-axi")
            .ok_or_else(|| Error::internal("pins.lock has no lavish-axi row"))?;
        let root = overlord_root(env);
        let bin = pin.bins().into_iter().next().unwrap_or_default();
        let cli = root
            .join("tools")
            .join(format!("{}-{}", pin.name, pin.version))
            .join(bin);
        if !cli.is_file() {
            return Err(Error::refused(format!(
                "lavish-axi {} is not installed: {fix}",
                pin.version
            )));
        }
        let node_dir = node.parent().map_or_else(PathBuf::new, Path::to_path_buf);
        let root_bin = root.join("bin");
        let mut parts = vec![node_dir.to_string_lossy().into_owned()];
        for entry in std::iter::once(root_bin.to_string_lossy().into_owned())
            .chain(env.get("PATH").unwrap_or_default().split(':').map(str::to_owned))
        {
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

    pub fn state_dir(&self) -> &Path {
        &self.state
    }

    /// `node cli.mjs <args>`, as an argv.
    pub fn argv(&self, args: &[String]) -> Vec<String> {
        let mut line = vec![
            self.node.to_string_lossy().into_owned(),
            self.cli.to_string_lossy().into_owned(),
        ];
        line.extend(args.iter().cloned());
        line
    }

    /// What follows `node` to run the server on `port`.
    pub fn server_args(&self, port: u16) -> Vec<String> {
        adapter::server_args(&self.cli, port)
    }

    /// The environment of any lavish command.
    pub fn env(&self) -> Vec<(String, String)> {
        adapter::child_env(&self.state, &self.home, &self.path)
    }

    /// The environment of the server.
    pub fn server_env(&self) -> Vec<(String, String)> {
        adapter::server_env(&self.state, &self.home, &self.path)
    }
}
```

(`Call::new` takes any iterator of `AsRef<str>`-like items; if its bound differs, pass `[String]`s as the neighbouring code does.)

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord lavish::tools`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/overlord/src/lavish
git commit -m "feat(lavish): resolve node and lavish's cli the way doctor finds them"
```

---

### Task 8: The runtime: `Lavish` starts, watches and stops the server

**Files:**
- Create: `crates/overlord/src/lavish/runtime.rs`, `crates/overlord/src/lavish/status.rs`, `crates/overlord/tests/it/lavish_support/mod.rs`, `crates/overlord/tests/it/lavish_runtime.rs`
- Modify: `crates/overlord/src/lavish/mod.rs` (`pub mod runtime; pub mod status;`), `crates/overlord/tests/it/main.rs` (`mod lavish_support;` beside the other `*_support` modules, `mod lavish_runtime;` among the tests)

**Interfaces:**
- Consumes: `Tools` (Task 7), `adapter::{health, shutdown}` (Task 6), `processes::host::alive`.
- Produces (`crate::lavish::runtime`):
  - `pub struct Lavish` with `Lavish::new(env: &Env, clock: Arc<dyn Clock>) -> Lavish` (production: `RealExec`, `ProcessSpawner`, `Timing::default()`), `Lavish::with(env: &Env, clock: Arc<dyn Clock>, exec: Arc<dyn Exec>, spawner: Arc<dyn Spawner>, timing: Timing) -> Lavish`
  - `pub async fn ensure(&self) -> Result<Endpoint, Error>` (single flight; starts when none runs), `pub fn running(&self) -> Option<Endpoint>` (never starts), `pub async fn shutdown(&self)`, `pub fn http(&self) -> &reqwest::Client` (no proxy, no redirects, 5 s connect timeout), `pub async fn handoff(&self, key: &str) -> tokio::sync::OwnedMutexGuard<()>` (one handshake per lavish key at a time), `pub async fn lost(&self, endpoint: &Endpoint)` (a call found nothing listening: wait up to 2 s for the exit to be seen, else kill the server as stopped on purpose, so the next `ensure` starts another)
  - `pub struct Endpoint { pub port: u16 }` with `origin(&self) -> String` (`http://127.0.0.1:<port>`)
  - `pub trait Spawner: Send + Sync { fn spawn(&self, spec: &SpawnSpec) -> Result<Spawned, Error>; }`, `pub struct SpawnSpec { pub program: PathBuf, pub args: Vec<String>, pub env: Vec<(String, String)> }`, `pub struct Spawned { pub pid: u32, pub exited: oneshot::Receiver<Option<i32>>, pub signal: Arc<dyn Fn(Sig) + Send + Sync>, pub tail: Tail }`, `pub enum Sig { Term, Kill }`, `pub type Tail = Arc<Mutex<VecDeque<String>>>`, `pub struct ProcessSpawner`
  - `pub struct Timing { pub ready_within: Duration, pub ready_poll: Duration, pub term_after: Duration, pub kill_after: Duration }` (default 10 s, 100 ms, 2 s, 5 s)
  - `pub struct Accounting` with `exited(&mut self, started: f64, ended: f64) -> Option<f64>` (the time refusing ends, when this was the third quick exit) and `refused(&self, now: f64) -> Option<f64>`; constants `QUICK_EXIT = 60.0`, `QUICK_EXITS = 3`, `REFUSE_FOR = 300.0`
  - (`crate::lavish::status`) `pub enum Status { Running { version, port, pid, started_ts }, Failing { why, until } }`, `write(env, &Status)`, `read(env) -> Option<Status>`, `clear(env)`, `line(env, now) -> String`

- [x] **Step 1: Write the failing tests.**

`crates/overlord/tests/it/lavish_support/mod.rs` — a fake lavish that `Lavish` starts through the `Spawner` seam (no node, no network):

```rust
//! A stand-in for the lavish server: a `Spawner` whose "process" is an in-process axum server on the port the real
//! start would have been given, answering what the adapter reads (`/health`, `/shutdown`), plus the root a `Tools`
//! resolves against.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::State;
use axum::routing::{get, post};
use overlord::lavish::runtime::{Sig, SpawnSpec, Spawned, Spawner};
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::{Env, Error};
use overlord_testkit::World;
use serde_json::json;
use tokio::sync::{Notify, oneshot};

/// How the fake behaves at its next start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Ready, at the pinned version, on loopback alone.
    Healthy,
    /// Ready, but another version.
    WrongVersion,
    /// Ready, but also listening beyond loopback.
    BeyondLoopback,
    /// Exits (code 1) before it answers.
    ExitsAtOnce,
    /// Never answers, never exits.
    Silent,
    /// Healthy, but `/shutdown` does nothing.
    IgnoresShutdown,
    /// Healthy, but ignores `/shutdown` and SIGTERM (only SIGKILL stops it).
    Stubborn,
}

#[derive(Debug)]
pub struct FakeSpawner {
    pub mode: Mutex<Mode>,
    /// Every start, in order.
    pub specs: Mutex<Vec<SpawnSpec>>,
    /// `/shutdown` requests answered, and the signals sent.
    pub shutdowns: Arc<AtomicUsize>,
    pub signals: Arc<Mutex<Vec<Sig>>>,
    /// What each running server stops with.
    stops: Mutex<Vec<Arc<Notify>>>,
}

impl FakeSpawner {
    pub fn new(mode: Mode) -> Arc<FakeSpawner> {
        Arc::new(FakeSpawner {
            mode: Mutex::new(mode),
            specs: Mutex::default(),
            shutdowns: Arc::default(),
            signals: Arc::default(),
            stops: Mutex::default(),
        })
    }

    pub fn set(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }

    pub fn starts(&self) -> usize {
        self.specs.lock().unwrap().len()
    }

    /// Every running fake exits now (as lavish does when it idles out).
    pub fn stop_all(&self) {
        for stop in self.stops.lock().unwrap().iter() {
            stop.notify_one();
        }
    }
}

#[derive(Clone)]
struct Served {
    version: String,
    hosts: Vec<&'static str>,
    state_dir: String,
    stop: Arc<Notify>,
    shutdowns: Arc<AtomicUsize>,
    obeys_shutdown: bool,
}

async fn health(State(s): State<Served>) -> axum::Json<serde_json::Value> {
    axum::Json(json!({
        "ok": true, "app": "lavish-axi", "version": s.version, "state_dir": s.state_dir,
        "hosts": s.hosts, "requested_hosts": s.hosts, "listeners": [],
    }))
}

async fn shutdown(State(s): State<Served>) -> axum::Json<serde_json::Value> {
    s.shutdowns.fetch_add(1, Ordering::SeqCst);
    if s.obeys_shutdown {
        s.stop.notify_one();
    }
    axum::Json(json!({ "status": "shutting-down" }))
}

impl Spawner for FakeSpawner {
    fn spawn(&self, spec: &SpawnSpec) -> Result<Spawned, Error> {
        self.specs.lock().unwrap().push(spec.clone());
        let mode = *self.mode.lock().unwrap();
        let (exit_tx, exit_rx) = oneshot::channel();
        let tail = Arc::new(Mutex::new(VecDeque::from(["boom".to_owned()])));
        let stop = Arc::new(Notify::new());
        let signals = Arc::clone(&self.signals);
        let stubborn = mode == Mode::Stubborn;
        let stop_for_signal = Arc::clone(&stop);
        let signal: Arc<dyn Fn(Sig) + Send + Sync> = Arc::new(move |sig| {
            signals.lock().unwrap().push(sig);
            if sig == Sig::Kill || !stubborn {
                stop_for_signal.notify_one();
            }
        });
        let spawned = |exited| Spawned { pid: 4242, exited, signal: Arc::clone(&signal), tail: Arc::clone(&tail) };
        match mode {
            Mode::ExitsAtOnce => {
                let _ = exit_tx.send(Some(1));
                return Ok(spawned(exit_rx));
            }
            Mode::Silent => {
                // The sender lives as long as the test's process: no exit is ever reported.
                std::mem::forget(exit_tx);
                return Ok(spawned(exit_rx));
            }
            _ => {}
        }
        let port: u16 = spec
            .args
            .iter()
            .skip_while(|a| *a != "--port")
            .nth(1)
            .and_then(|p| p.parse().ok())
            .ok_or_else(|| Error::internal("the start names no --port"))?;
        let listener = std::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))
            .map_err(|e| Error::internal(format!("fake lavish: {e}")))?;
        listener.set_nonblocking(true).map_err(Error::internal)?;
        let listener = tokio::net::TcpListener::from_std(listener).map_err(Error::internal)?;
        let state_dir = spec
            .env
            .iter()
            .find(|(k, _)| k == "LAVISH_AXI_STATE_DIR")
            .map_or_else(String::new, |(_, v)| v.clone());
        let served = Served {
            version: if mode == Mode::WrongVersion { "9.9.9".to_owned() } else { "0.1.100".to_owned() },
            hosts: if mode == Mode::BeyondLoopback { vec!["127.0.0.1", "100.64.0.1"] } else { vec!["127.0.0.1"] },
            state_dir,
            stop: Arc::clone(&stop),
            shutdowns: Arc::clone(&self.shutdowns),
            obeys_shutdown: !matches!(mode, Mode::IgnoresShutdown | Mode::Stubborn),
        };
        let app = Router::new()
            .route("/health", get(health))
            .route("/shutdown", post(shutdown))
            .with_state(served);
        self.stops.lock().unwrap().push(Arc::clone(&stop));
        tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move { stop.notified().await })
                .await;
            let _ = exit_tx.send(Some(0));
        });
        Ok(spawned(exit_rx))
    }
}

/// A world with the pinned lavish install under `OVERLORD_ROOT` and a node in its `bin/`, and an `Exec` that answers
/// node's `--version`.
pub struct Install {
    pub world: World,
    pub env: Env,
    pub exec: Arc<FakeExec>,
}

pub fn install() -> Install {
    let world = World::new();
    let root: PathBuf = world.root().join("overlord-root");
    let pin = overlord::tool_pins::get(overlord::tool_pins::Kind::Npm, "lavish-axi").unwrap();
    let cli = root
        .join("tools")
        .join(format!("{}-{}", pin.name, pin.version))
        .join(&pin.bins()[0]);
    std::fs::create_dir_all(cli.parent().unwrap()).unwrap();
    std::fs::write(&cli, "").unwrap();
    exe(&root.join("bin/node"));
    let env = world.env.clone().with("OVERLORD_ROOT", root.to_string_lossy());
    Install {
        world,
        env,
        exec: Arc::new(FakeExec::new().on("--version", Ran::ok("v26.13.1\n"))),
    }
}

pub fn exe(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}
```

`crates/overlord/tests/it/lavish_runtime.rs`:

```rust
//! The lavish runtime: start on demand, one start at a time, the ready check, the exit accounting and the shutdown
//! ladder, against a fake lavish and (for the real spawner) a shell.

use crate::lavish_support;

use std::sync::Arc;
use std::time::Duration;

use lavish_support::{FakeSpawner, Install, Mode, install};
use overlord::lavish::runtime::{Accounting, Lavish, ProcessSpawner, Sig, SpawnSpec, Spawner, Timing};
use overlord::lavish::status::{self, Status};
use overlord_core::FakeClock;

const T0: f64 = 1_800_000_000.0;

fn quick() -> Timing {
    Timing {
        ready_within: Duration::from_millis(600),
        ready_poll: Duration::from_millis(20),
        term_after: Duration::from_millis(150),
        kill_after: Duration::from_millis(400),
    }
}

fn lavish(it: &Install, spawner: &Arc<FakeSpawner>, clock: &FakeClock) -> Lavish {
    Lavish::with(
        &it.env,
        Arc::new(clock.clone()),
        it.exec.clone(),
        spawner.clone(),
        quick(),
    )
}

#[tokio::test]
async fn the_first_need_starts_one_server_with_the_pinned_environment_and_the_next_reuses_it() {
    let it = install();
    let spawner = FakeSpawner::new(Mode::Healthy);
    let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
    assert_eq!(lavish.running(), None);
    let (a, b) = tokio::join!(lavish.ensure(), lavish.ensure());
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a, b);
    assert_eq!(spawner.starts(), 1, "two callers, one start");
    assert_eq!(lavish.ensure().await.unwrap(), a);
    assert_eq!(spawner.starts(), 1);
    assert_eq!(lavish.running(), Some(a.clone()));
    let spec = spawner.specs.lock().unwrap()[0].clone();
    // The node `doctor --host` finds, here the runtime's own, and exactly the server's variables.
    assert_eq!(spec.program, it.world.root().join("overlord-root/bin/node"));
    assert_eq!(spec.args[1..], ["server", "--port", &a.port.to_string()]);
    let names: Vec<&str> = spec.env.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        names,
        ["LAVISH_AXI_STATE_DIR", "LAVISH_AXI_NO_OPEN", "LAVISH_AXI_TELEMETRY", "HOME", "PATH", "LAVISH_AXI_HOST"]
    );
    let host = spec.env.iter().find(|(k, _)| k == "LAVISH_AXI_HOST").unwrap();
    assert_eq!(host.1, "127.0.0.1");
    lavish.shutdown().await;
}

#[tokio::test]
async fn a_server_that_is_the_wrong_version_or_listens_beyond_loopback_is_killed_and_refused() {
    for (mode, says) in [(Mode::WrongVersion, "9.9.9"), (Mode::BeyondLoopback, "127.0.0.1 alone")] {
        let it = install();
        let spawner = FakeSpawner::new(mode);
        let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
        let refused = lavish.ensure().await.unwrap_err().to_string();
        assert!(refused.contains(says), "{refused}");
        assert_eq!(*spawner.signals.lock().unwrap(), [Sig::Kill]);
        assert_eq!(lavish.running(), None);
    }
}

#[tokio::test]
async fn a_server_that_exits_before_it_is_ready_or_never_answers_fails_the_start_with_what_it_said() {
    let it = install();
    let spawner = FakeSpawner::new(Mode::ExitsAtOnce);
    let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
    let refused = lavish.ensure().await.unwrap_err().to_string();
    assert!(refused.contains("exited") && refused.contains("boom"), "{refused}");
    spawner.set(Mode::Silent);
    let started = std::time::Instant::now();
    let refused = lavish.ensure().await.unwrap_err().to_string();
    assert!(refused.contains("not ready"), "{refused}");
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(*spawner.signals.lock().unwrap(), [Sig::Kill]);
}

#[tokio::test]
async fn three_exits_within_a_minute_of_their_starts_refuse_the_next_start_for_five_minutes() {
    let it = install();
    let spawner = FakeSpawner::new(Mode::ExitsAtOnce);
    let clock = FakeClock::new(T0);
    let lavish = lavish(&it, &spawner, &clock);
    for _ in 0..3 {
        lavish.ensure().await.unwrap_err();
        clock.advance(Duration::from_secs(5));
    }
    assert_eq!(spawner.starts(), 3);
    assert!(
        status::line(&it.env, T0 + 15.0).starts_with("failing: exited 3 times within 60 s of starting"),
        "{}",
        status::line(&it.env, T0 + 15.0)
    );
    let refused = lavish.ensure().await.unwrap_err().to_string();
    assert!(refused.contains("keeps exiting") && refused.contains("boom"), "{refused}");
    assert_eq!(spawner.starts(), 3, "refused without a start");
    clock.advance(Duration::from_secs(301));
    spawner.set(Mode::Healthy);
    lavish.ensure().await.unwrap();
    assert_eq!(spawner.starts(), 4);
    lavish.shutdown().await;
}

#[test]
fn accounting_counts_only_exits_within_a_minute_and_a_long_run_forgives_the_earlier_ones() {
    let mut a = Accounting::default();
    assert_eq!(a.exited(0.0, 10.0), None);
    assert_eq!(a.exited(20.0, 30.0), None);
    assert_eq!(a.exited(100.0, 200.0), None, "a long run is no failure and clears the count");
    assert_eq!(a.exited(300.0, 310.0), None);
    assert_eq!(a.exited(320.0, 330.0), None);
    assert_eq!(a.exited(340.0, 350.0), Some(650.0));
    assert_eq!(a.refused(400.0), Some(650.0));
    assert_eq!(a.refused(651.0), None);
}

#[tokio::test]
async fn clean_exits_soon_after_their_starts_are_lavishs_own_and_never_refuse_a_start() {
    // Lavish exits with code 0 a second after its last session ended: a publish, an end and so on, three times in a
    // minute, is no failure.
    let it = install();
    let spawner = FakeSpawner::new(Mode::Healthy);
    let clock = FakeClock::new(T0);
    let lavish = lavish(&it, &spawner, &clock);
    for _ in 0..3 {
        lavish.ensure().await.unwrap();
        clock.advance(Duration::from_secs(5));
        spawner.stop_all();
        for _ in 0..100 {
            if lavish.running().is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(lavish.running(), None);
    }
    lavish.ensure().await.unwrap();
    assert_eq!(spawner.starts(), 4);
    assert!(matches!(status::read(&it.env), Some(Status::Running { .. })), "no failing status was written");
    lavish.shutdown().await;
}

#[tokio::test]
async fn an_idle_exit_is_not_a_failure_the_next_need_starts_a_new_server() {
    let it = install();
    let spawner = FakeSpawner::new(Mode::Healthy);
    let clock = FakeClock::new(T0);
    let lavish = lavish(&it, &spawner, &clock);
    let first = lavish.ensure().await.unwrap();
    clock.advance(Duration::from_mins(30));
    spawner.stop_all();
    for _ in 0..100 {
        if lavish.running().is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(lavish.running(), None);
    let second = lavish.ensure().await.unwrap();
    assert_eq!(spawner.starts(), 2);
    assert_ne!(first.port, 0);
    assert_ne!(second.port, 0);
    lavish.shutdown().await;
}

#[tokio::test]
async fn shutdown_asks_then_terms_then_kills() {
    let it = install();
    for (mode, want) in [
        (Mode::Healthy, vec![]),
        (Mode::IgnoresShutdown, vec![Sig::Term]),
        (Mode::Stubborn, vec![Sig::Term, Sig::Kill]),
    ] {
        let spawner = FakeSpawner::new(mode);
        let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
        lavish.ensure().await.unwrap();
        lavish.shutdown().await;
        assert_eq!(spawner.shutdowns.load(std::sync::atomic::Ordering::SeqCst), 1, "{mode:?}");
        assert_eq!(*spawner.signals.lock().unwrap(), want, "{mode:?}");
        assert_eq!(lavish.running(), None, "{mode:?}");
        // A server that was stopped on purpose is not a failed one.
        assert_eq!(status::read(&it.env), None);
    }
}

#[tokio::test]
async fn the_status_file_names_the_running_server_and_goes_when_it_does() {
    let it = install();
    let spawner = FakeSpawner::new(Mode::Healthy);
    let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
    assert_eq!(status::line(&it.env, T0), "stopped (starts on demand)");
    let endpoint = lavish.ensure().await.unwrap();
    match status::read(&it.env) {
        Some(Status::Running { version, port, pid, .. }) => {
            assert_eq!((version.as_str(), port, pid), ("0.1.100", endpoint.port, 4242));
        }
        other => panic!("{other:?}"),
    }
    lavish.shutdown().await;
    assert_eq!(status::line(&it.env, T0), "stopped (starts on demand)");
}

#[tokio::test]
async fn an_orphan_a_dead_overlordd_left_on_the_state_dir_is_stopped_before_a_new_server_starts() {
    let it = install();
    let spawner = FakeSpawner::new(Mode::Healthy);
    let lavish = lavish(&it, &spawner, &FakeClock::new(T0));
    // The orphan: a server on the same state dir that a status file still names.
    let tools = overlord::lavish::tools::Tools::of(&it.env, it.exec.as_ref()).unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    spawner
        .spawn(&SpawnSpec {
            program: tools.node.clone(),
            args: tools.server_args(port),
            env: tools.server_env(),
        })
        .unwrap();
    status::write(
        &it.env,
        &Status::Running { version: "0.1.100".into(), port, pid: 1, started_ts: T0 },
    )
    .unwrap();
    let endpoint = lavish.ensure().await.unwrap();
    assert_eq!(spawner.shutdowns.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_ne!(endpoint.port, port);
    lavish.shutdown().await;
}

#[tokio::test]
async fn the_real_spawner_runs_the_program_logs_its_lines_and_signals_it() {
    let spec = SpawnSpec {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "echo out; echo err >&2; sleep 30".into()],
        env: vec![("LAVISH_TEST".into(), "1".into())],
    };
    let spawned = ProcessSpawner.spawn(&spec).unwrap();
    assert!(spawned.pid > 0);
    for _ in 0..100 {
        if spawned.tail.lock().unwrap().len() >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let mut lines: Vec<String> = spawned.tail.lock().unwrap().iter().cloned().collect();
    lines.sort();
    assert_eq!(lines, ["err", "out"]);
    (spawned.signal)(Sig::Term);
    let code = tokio::time::timeout(Duration::from_secs(5), spawned.exited).await.unwrap().unwrap();
    assert_eq!(code, None, "a signalled process has no exit code");
    let missing = ProcessSpawner.spawn(&SpawnSpec { program: "/nonexistent/node".into(), args: vec![], env: vec![] });
    assert!(missing.is_err());
}
```


- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord --test it lavish_runtime`
Expected: compile errors (`overlord::lavish::runtime` is missing).

- [x] **Step 3: Implement.**

`crates/overlord/src/lavish/status.rs`:

```rust
//! `<state>/lavish/runtime.json`: what `overlord doctor --host` (a command that runs outside overlordd) knows of overlordd's
//! lavish server. `runtime` writes it at a ready start and when the server keeps failing, and clears it at an exit.

use std::path::PathBuf;

use overlord_core::state::StateDir;
use overlord_core::{Env, Error};
use serde::{Deserialize, Serialize};

use crate::processes::host::alive;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Status {
    Running {
        version: String,
        port: u16,
        pid: u32,
        started_ts: f64,
    },
    /// Three starts in a row ended within a minute: `ensure` refuses until `until`.
    Failing { why: String, until: f64 },
}

fn file(env: &Env) -> Result<PathBuf, Error> {
    Ok(StateDir::resolve(env)?.path().join("lavish/runtime.json"))
}

pub fn write(env: &Env, status: &Status) -> Result<(), Error> {
    let path = file(env)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string(status).map_err(Error::internal)?;
    std::fs::write(&path, text)?;
    Ok(())
}

pub fn read(env: &Env) -> Option<Status> {
    let text = std::fs::read_to_string(file(env).ok()?).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn clear(env: &Env) {
    if let Ok(path) = file(env) {
        let _ = std::fs::remove_file(path);
    }
}

/// The doctor's `lavish:` line: `stopped (starts on demand)`, `running <version> on 127.0.0.1:<port>, pid <pid>`, or
/// `failing: <why>`. A file whose process is gone, or whose refusal has lapsed, reads as stopped.
pub fn line(env: &Env, now: f64) -> String {
    match read(env) {
        Some(Status::Running { version, port, pid, .. }) if alive(pid) => {
            format!("running {version} on 127.0.0.1:{port}, pid {pid}")
        }
        Some(Status::Failing { why, until }) if until > now => format!("failing: {why}"),
        _ => "stopped (starts on demand)".to_owned(),
    }
}
```

`crates/overlord/src/lavish/runtime.rs` — write in full:

```rust
//! The lavish server overlordd runs for itself: on demand (the first publish or view, and again after it stopped),
//! on 127.0.0.1 and a free port, with its own state dir. `Lavish::ensure` answers a running server's port or starts one,
//! one start at a time; the child is watched, its exits accounted (a clean exit, idle or after the last session ended, is
//! normal; three failed starts or crashes within a minute of their starts are a failure `ensure` then refuses for five
//! minutes), and `shutdown` stops it on overlordd's own stop.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::exec::{Exec, RealExec};
use overlord_core::{Clock, Env, Error};
use rustix::process::{Pid, Signal, kill_process};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, BufReader};
use tokio::sync::{oneshot, watch};

use super::adapter;
use super::status::{self, Status};
use super::tools::Tools;
use crate::tool_pins::{self, Kind};

/// An exit within this many seconds of its start is a quick one.
pub const QUICK_EXIT: f64 = 60.0;
/// This many quick exits in a row make the server failing.
pub const QUICK_EXITS: usize = 3;
/// How long `ensure` refuses once the server is failing.
pub const REFUSE_FOR: f64 = 300.0;
/// How many of the child's last lines are kept for an error message.
const TAIL_LINES: usize = 20;

/// Where the server listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub port: u16,
}

impl Endpoint {
    /// `http://127.0.0.1:<port>`.
    pub fn origin(&self) -> String {
        adapter::origin_of(self.port)
    }
}

/// How long each wait of a start and a stop lasts.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub ready_within: Duration,
    pub ready_poll: Duration,
    /// After `/shutdown`, the wait before SIGTERM.
    pub term_after: Duration,
    /// After `/shutdown`, the wait before SIGKILL.
    pub kill_after: Duration,
}

impl Default for Timing {
    fn default() -> Timing {
        Timing {
            ready_within: Duration::from_secs(10),
            ready_poll: Duration::from_millis(100),
            term_after: Duration::from_secs(2),
            kill_after: Duration::from_secs(5),
        }
    }
}

/// What one start runs.
#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The whole environment: nothing of overlordd's is inherited.
    pub env: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sig {
    Term,
    Kill,
}

/// The last lines the child wrote, newest last.
pub type Tail = Arc<Mutex<VecDeque<String>>>;

/// A started child: its pid, its exit (the code; none when a signal ended it), how to signal it and what it said last.
pub struct Spawned {
    pub pid: u32,
    pub exited: oneshot::Receiver<Option<i32>>,
    pub signal: Arc<dyn Fn(Sig) + Send + Sync>,
    pub tail: Tail,
}

impl std::fmt::Debug for Spawned {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Spawned").field("pid", &self.pid).finish_non_exhaustive()
    }
}

/// How a server process is started: the real one runs node, a test's runs a fake.
pub trait Spawner: Send + Sync {
    fn spawn(&self, spec: &SpawnSpec) -> Result<Spawned, Error>;
}

/// Starts `spec.program` as a child of overlordd: its environment cleared to `spec.env`, no stdin, stdout and stderr
/// logged line by line as `lavish: …`.
#[derive(Debug)]
pub struct ProcessSpawner;

impl Spawner for ProcessSpawner {
    fn spawn(&self, spec: &SpawnSpec) -> Result<Spawned, Error> {
        let mut child = tokio::process::Command::new(&spec.program)
            .args(&spec.args)
            .env_clear()
            .envs(spec.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Error::Unavailable(format!("{}: {e}", spec.program.display())))?;
        let pid = child
            .id()
            .ok_or_else(|| Error::Unavailable("lavish ended before it could be watched".to_owned()))?;
        let tail: Tail = Arc::default();
        if let Some(out) = child.stdout.take() {
            pump(out, Arc::clone(&tail));
        }
        if let Some(err) = child.stderr.take() {
            pump(err, Arc::clone(&tail));
        }
        let (tx, rx) = oneshot::channel();
        tokio::spawn(async move {
            let code = child.wait().await.ok().and_then(|status| status.code());
            let _ = tx.send(code);
        });
        let signal: Arc<dyn Fn(Sig) + Send + Sync> = Arc::new(move |sig| {
            if let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) {
                let _ = kill_process(
                    pid,
                    match sig {
                        Sig::Term => Signal::TERM,
                        Sig::Kill => Signal::KILL,
                    },
                );
            }
        });
        Ok(Spawned { pid, exited: rx, signal, tail })
    }
}

fn pump(stream: impl AsyncRead + Unpin + Send + 'static, tail: Tail) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::info!("lavish: {line}");
            let mut held = tail.lock().unwrap_or_else(PoisonError::into_inner);
            if held.len() == TAIL_LINES {
                held.pop_front();
            }
            held.push_back(line);
        }
    });
}

/// Which exits count against the server.
#[derive(Debug, Default)]
pub struct Accounting {
    quick: usize,
    refused_until: Option<f64>,
}

impl Accounting {
    /// Record an exit of a server started at `started`. A quick one counts; a longer run clears the count. The time
    /// refusing ends, when this was the [`QUICK_EXITS`]th in a row.
    pub fn exited(&mut self, started: f64, ended: f64) -> Option<f64> {
        if ended - started >= QUICK_EXIT {
            self.quick = 0;
            return None;
        }
        self.quick += 1;
        if self.quick < QUICK_EXITS {
            return None;
        }
        self.quick = 0;
        let until = ended + REFUSE_FOR;
        self.refused_until = Some(until);
        Some(until)
    }

    /// When refusing ends, if it is on at `now`.
    pub fn refused(&self, now: f64) -> Option<f64> {
        self.refused_until.filter(|until| *until > now)
    }
}

struct Server {
    port: u16,
    signal: Arc<dyn Fn(Sig) + Send + Sync>,
    gone: watch::Receiver<bool>,
}

#[derive(Default)]
struct Live {
    server: Option<Server>,
    accounting: Accounting,
    /// `shutdown` has begun: the exit that follows is no failure.
    stopping: bool,
    reaped: bool,
    last_tail: Vec<String>,
}

/// overlordd's lavish: one per daemon, held in `ApiDeps`.
pub struct Lavish {
    env: Env,
    clock: Arc<dyn Clock>,
    exec: Arc<dyn Exec>,
    spawner: Arc<dyn Spawner>,
    timing: Timing,
    http: reqwest::Client,
    start: tokio::sync::Mutex<()>,
    live: Arc<Mutex<Live>>,
    /// One lock per lavish key: a handoff and its load are one step lavish must see uninterrupted.
    handoffs: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl std::fmt::Debug for Lavish {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lavish").finish_non_exhaustive()
    }
}

fn lock(live: &Mutex<Live>) -> MutexGuard<'_, Live> {
    live.lock().unwrap_or_else(PoisonError::into_inner)
}

fn pinned_version() -> String {
    tool_pins::get(Kind::Npm, "lavish-axi").map_or_else(String::new, |p| p.version.clone())
}

fn tail_of(tail: &Tail) -> Vec<String> {
    tail.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .cloned()
        .collect()
}

fn free_port() -> Result<u16, Error> {
    let listener = std::net::TcpListener::bind((adapter::LOOPBACK, 0))
        .map_err(|e| Error::Unavailable(format!("no free loopback port: {e}")))?;
    Ok(listener.local_addr().map_err(Error::internal)?.port())
}

/// How a child ended: its code, else a signal (or a watcher that lost it).
fn code_text(code: Option<i32>) -> String {
    code.map_or_else(|| "a signal".to_owned(), |code| format!("code {code}"))
}

impl Lavish {
    /// The production runtime: node through `RealExec`, the server as a real child.
    pub fn new(env: &Env, clock: Arc<dyn Clock>) -> Lavish {
        Lavish::with(
            env,
            clock,
            Arc::new(RealExec::new(env.clone())),
            Arc::new(ProcessSpawner),
            Timing::default(),
        )
    }

    pub fn with(
        env: &Env,
        clock: Arc<dyn Clock>,
        exec: Arc<dyn Exec>,
        spawner: Arc<dyn Spawner>,
        timing: Timing,
    ) -> Lavish {
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        Lavish {
            env: env.clone(),
            clock,
            exec,
            spawner,
            timing,
            http,
            start: tokio::sync::Mutex::new(()),
            live: Arc::default(),
            handoffs: Mutex::default(),
        }
    }

    /// The client every call to lavish goes through: loopback only, no proxy, no redirect.
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// The server's address when one runs; never starts one.
    pub fn running(&self) -> Option<Endpoint> {
        lock(&self.live).server.as_ref().map(|s| Endpoint { port: s.port })
    }

    /// A running server's address, or a new server's: one start at a time, the callers behind it wait and share it.
    pub async fn ensure(&self) -> Result<Endpoint, Error> {
        let _one_start = self.start.lock().await;
        if let Some(endpoint) = self.running() {
            return Ok(endpoint);
        }
        let now = self.clock.now();
        {
            let live = lock(&self.live);
            if let Some(until) = live.accounting.refused(now) {
                return Err(Error::Unavailable(format!(
                    "lavish keeps exiting right after it starts; not started again for {} s: {}",
                    (until - now).ceil(),
                    live.last_tail.join(" | ")
                )));
            }
        }
        let tools = Tools::of(&self.env, self.exec.as_ref())?;
        self.reap_stale(&tools).await;
        let port = free_port()?;
        let Spawned { pid, mut exited, signal, tail } = self.spawner.spawn(&SpawnSpec {
            program: tools.node.clone(),
            args: tools.server_args(port),
            env: tools.server_env(),
        })?;
        let started = self.clock.now();
        let pin = pinned_version();
        // The flag: whether the child still runs (a refused or silent start is killed; one that exited is not signalled).
        let ready = tokio::select! {
            ready = self.await_ready(port, &pin) => ready.map_err(|why| (why, true)),
            code = &mut exited => Err((format!("lavish exited ({}) before it was ready", code_text(code.ok().flatten())), false)),
        };
        let version = match ready {
            Ok(version) => version,
            Err((why, alive)) => {
                if alive {
                    signal(Sig::Kill);
                }
                let lines = tail_of(&tail);
                let refused = {
                    let mut live = lock(&self.live);
                    live.last_tail.clone_from(&lines);
                    live.accounting.exited(started, self.clock.now())
                };
                let said = if lines.is_empty() { String::new() } else { format!(": {}", lines.join(" | ")) };
                // The third failed start in a row: the doctor's `lavish:` line says so until the refusal lapses.
                if let Some(until) = refused {
                    let failing = format!("exited {QUICK_EXITS} times within {QUICK_EXIT} s of starting: {why}{said}");
                    if let Err(e) = status::write(&self.env, &Status::Failing { why: failing, until }) {
                        tracing::info!("lavish: status not written: {}", e.message());
                    }
                }
                return Err(Error::Unavailable(format!("lavish was not ready: {why}{said}")));
            }
        };
        let (gone_tx, gone_rx) = watch::channel(false);
        {
            let mut live = lock(&self.live);
            live.stopping = false;
            live.server = Some(Server { port, signal: Arc::clone(&signal), gone: gone_rx });
        }
        if let Err(e) = status::write(&self.env, &Status::Running { version, port, pid, started_ts: started }) {
            tracing::info!("lavish: status not written: {}", e.message());
        }
        tokio::spawn(watch_exit(
            Arc::clone(&self.live),
            Arc::clone(&self.clock),
            self.env.clone(),
            exited,
            gone_tx,
            started,
            tail,
        ));
        Ok(Endpoint { port })
    }

    /// Polls `/health` until it is ready at the pin on loopback alone; the last thing it saw otherwise.
    async fn await_ready(&self, port: u16, pin: &str) -> Result<String, String> {
        let deadline = tokio::time::Instant::now() + self.timing.ready_within;
        loop {
            let seen = match adapter::health(&self.http, port, pin).await {
                Ok(health) => return Ok(health.version),
                // A wrong version or a listener beyond loopback will not mend: refuse at once.
                Err(why) if why.contains("pins.lock says") || why.contains("alone") => return Err(why),
                Err(why) => why,
            };
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("not ready within {} s: {seen}", self.timing.ready_within.as_secs_f64()));
            }
            tokio::time::sleep(self.timing.ready_poll).await;
        }
    }

    /// A server a dead overlordd left on this state dir (its status file still names it) holds lavish's state: asked to
    /// stop, once, before this overlordd starts its own.
    async fn reap_stale(&self, tools: &Tools) {
        {
            let mut live = lock(&self.live);
            if live.reaped {
                return;
            }
            live.reaped = true;
        }
        let Some(Status::Running { port, .. }) = status::read(&self.env) else {
            return;
        };
        let ours = std::fs::canonicalize(tools.state_dir()).ok();
        let held = adapter::health(&self.http, port, &pinned_version()).await;
        if let Ok(health) = held
            && ours.is_some()
            && ours == std::fs::canonicalize(&health.state_dir).ok()
        {
            adapter::shutdown(&self.http, port).await;
            for _ in 0..40 {
                if adapter::health(&self.http, port, &pinned_version()).await.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            tracing::info!("lavish: stopped a server left on port {port}");
        }
        status::clear(&self.env);
    }

    /// The turn of `key`'s handshake: held from `chrome-loads/begin` to `artifact-loads/begin`, since a second handoff
    /// between them supersedes the first (409 `superseded`). Two frames of one artifact take turns; other artifacts do not
    /// wait.
    pub async fn handoff(&self, key: &str) -> tokio::sync::OwnedMutexGuard<()> {
        let turn = {
            let mut held = self.handoffs.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(held.entry(key.to_owned()).or_default())
        };
        turn.lock_owned().await
    }

    /// A call to the server on `endpoint` found nothing listening ([`adapter::gone`]): it exited and its exit is not seen
    /// yet. Waits up to 2 s for that exit (counted as `watch_exit` counts any), else kills it as stopped on purpose; the
    /// next `ensure` then starts another. Nothing when another server already runs.
    pub async fn lost(&self, endpoint: &Endpoint) {
        let (signal, mut gone) = {
            let live = lock(&self.live);
            let Some(server) = live.server.as_ref().filter(|s| s.port == endpoint.port) else {
                return;
            };
            (Arc::clone(&server.signal), server.gone.clone())
        };
        if tokio::time::timeout(Duration::from_secs(2), gone.wait_for(|gone| *gone)).await.is_ok() {
            return;
        }
        lock(&self.live).stopping = true;
        signal(Sig::Kill);
        let _ = tokio::time::timeout(Duration::from_secs(1), gone.wait_for(|gone| *gone)).await;
    }

    /// overlordd's stop: `POST /shutdown {reason: "stop"}`, SIGTERM after `term_after`, SIGKILL after `kill_after`.
    pub async fn shutdown(&self) {
        let (port, signal, mut gone) = {
            let mut live = lock(&self.live);
            let Some(server) = &live.server else {
                return;
            };
            let held = (server.port, Arc::clone(&server.signal), server.gone.clone());
            live.stopping = true;
            held
        };
        let asked = tokio::time::timeout(self.timing.term_after, async {
            adapter::shutdown(&self.http, port).await;
            let _ = gone.wait_for(|gone| *gone).await;
        })
        .await;
        if asked.is_ok() {
            return;
        }
        signal(Sig::Term);
        let more = self.timing.kill_after.saturating_sub(self.timing.term_after);
        if tokio::time::timeout(more, gone.wait_for(|gone| *gone)).await.is_ok() {
            return;
        }
        signal(Sig::Kill);
        let _ = tokio::time::timeout(Duration::from_secs(1), gone.wait_for(|gone| *gone)).await;
    }
}

async fn watch_exit(
    live: Arc<Mutex<Live>>,
    clock: Arc<dyn Clock>,
    env: Env,
    exited: oneshot::Receiver<Option<i32>>,
    gone: watch::Sender<bool>,
    started: f64,
    tail: Tail,
) {
    let code = exited.await.ok().flatten();
    let ended = clock.now();
    let lines = tail_of(&tail);
    let refused = {
        let mut live = lock(&live);
        live.server = None;
        live.last_tail.clone_from(&lines);
        // A clean exit (code 0) is lavish's own decision: its idle timer (30 minutes after it started, whatever was
        // served meanwhile) or the end of its last session (`POST /api/end`, which `service::end` sends). Only a crash
        // (another code, or a signal overlordd did not send) counts against the server.
        if live.stopping || code == Some(0) {
            None
        } else {
            live.accounting.exited(started, ended)
        }
    };
    match refused {
        Some(until) => {
            let why = format!(
                "exited {QUICK_EXITS} times within {QUICK_EXIT} s of starting: {}",
                lines.join(" | ")
            );
            let _ = status::write(&env, &Status::Failing { why, until });
        }
        None => status::clear(&env),
    }
    tracing::info!("lavish: exited ({})", code_text(code));
    let _ = gone.send(true);
}
```


`mod.rs`: add `pub mod runtime; pub mod status;` plus `pub mod tools;` (Task 7).

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord --test it lavish_runtime` and `cargo nextest run --locked -p overlord lavish::`
Expected: PASS (each test under a few seconds; the Silent case waits `ready_within` = 600 ms).

- [x] **Step 5: Commit**

```bash
git add crates/overlord/src/lavish crates/overlord/tests/it
git commit -m "feat(lavish): the runtime starts, watches and stops the server on demand"
```

---

### Task 9: `Lavish` in `ApiDeps`, in the daemon's stop and in the doctor

**Files:**
- Modify: `crates/overlord/src/api/mod.rs` (`ApiDeps.lavish`, `ApiDeps::new`, `daemon_app`), `crates/overlord/src/daemon/mod.rs` (`api_router`, `serve`), `crates/overlord/src/cli/doctor.rs` (the `lavish:` line)
- Test: `crates/overlord/tests/it/doctor.rs` or `lavish_runtime.rs` (the line), `crates/overlord/tests/it/api_support/mod.rs` unchanged

**Interfaces:**
- Consumes: `Lavish::{new, shutdown}`, `status::line`.
- Produces: `ApiDeps { pub lavish: Arc<Lavish>, … }`: `ApiDeps::new` builds `Arc::new(Lavish::new(&swarm.env, Arc::clone(&swarm.clock)))` (nothing started); `daemon_app(swarm, rpc, commit, footprint_running, lavish: Arc<Lavish>)` takes the daemon's own so its stop can reach it; `overlord doctor --host` ends with a `lavish: <line>` line after `skills:`.

- [x] **Step 1: Write the failing test** — in `lavish_runtime.rs`:

```rust
#[test]
fn the_doctors_line_reads_stopped_failing_or_running_from_the_status_file() {
    let it = install();
    assert_eq!(status::line(&it.env, T0), "stopped (starts on demand)");
    status::write(&it.env, &Status::Failing { why: "exited 3 times within 60 s of starting: boom".into(), until: T0 + 100.0 }).unwrap();
    assert_eq!(status::line(&it.env, T0), "failing: exited 3 times within 60 s of starting: boom");
    assert_eq!(status::line(&it.env, T0 + 101.0), "stopped (starts on demand)");
    let me = std::process::id();
    status::write(&it.env, &Status::Running { version: "0.1.100".into(), port: 4410, pid: me, started_ts: T0 }).unwrap();
    assert_eq!(status::line(&it.env, T0), format!("running 0.1.100 on 127.0.0.1:4410, pid {me}"));
    status::write(&it.env, &Status::Running { version: "0.1.100".into(), port: 4410, pid: 999_999_999, started_ts: T0 }).unwrap();
    assert_eq!(status::line(&it.env, T0), "stopped (starts on demand)");
}
```

and in `crates/overlord/tests/it/api_openapi.rs`' neighbour `api_server.rs`'s style, a one-line check that a daemon-shaped `ApiDeps` has a lavish that is not running:

```rust
#[test]
fn an_api_deps_holds_a_lavish_that_has_started_nothing() {
    let fixture = api_support::Fixture::new();
    assert_eq!(fixture.deps().lavish.running(), None);
}
```
(put it in `lavish_runtime.rs` with `use crate::api_support;`).

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord --test it lavish_runtime`
Expected: compile error (`ApiDeps` has no `lavish`).

- [x] **Step 3: Implement.**

`api/mod.rs`: add `use crate::lavish::Lavish;`, the field after `verbs`:

```rust
    /// The lavish server artifacts are served by, started on demand (`lavish`).
    pub lavish: Arc<Lavish>,
```

`ApiDeps::new`: build it before `swarm` moves:

```rust
        let lavish = Arc::new(Lavish::new(&swarm.env, Arc::clone(&swarm.clock)));
        let verbs: Arc<dyn Verbs> = …;
        ApiDeps { …, verbs, lavish, seams: Seams::default() }
```

`daemon_app` gains the parameter and sets it:

```rust
pub fn daemon_app(
    swarm: Swarm,
    rpc: Arc<dyn Backend>,
    commit: Option<&str>,
    footprint_running: Option<routes::panel::FootprintRunning>,
    lavish: Arc<Lavish>,
) -> Result<Router, Error> {
    …
    deps.lavish = lavish;
```

`lavish/mod.rs`: `pub use runtime::Lavish;`.

`daemon/mod.rs`: `api_router(rt, commit, footprint_running, lavish: Arc<Lavish>)` passes it to `daemon_app`; in `serve`, before `let router = api_router(…)`:

```rust
        let lavish = Arc::new(crate::lavish::Lavish::new(&env, Arc::clone(&clock)));
        let router = api_router(&rt, commit.as_deref(), parts.footprint_running.clone(), Arc::clone(&lavish))?;
```

and right after `let ran = daemon.run(Some(listener), router, stop).await;`:

```rust
        lavish.shutdown().await;
```

Update every other caller of `daemon_app` (`rg "daemon_app\("` — tests that build it pass `Arc::new(Lavish::new(&env, clock))`).

`cli/doctor.rs` — after the `skills` string:

```rust
    let lavish = format!("lavish: {}", crate::lavish::status::line(&ctx.env, ctx.now));
    Ok(Output::Raw {
        out: format!("{fixing}{}\n{skills}\n{lavish}\n", render_host(&report)),
```

(`doctor --host` is a local command: it reads overlordd's `<state>/lavish/runtime.json`; spec's "daemon part" line.) No test pins the `skills:` line today; add the new last line to `host_prints_the_tool_table_and_exits_by_its_verdict` in `crates/overlord/tests/it/doctor.rs` (the `World`'s own state dir holds no `runtime.json`): `assert!(stdout.ends_with("\nlavish: stopped (starts on demand)\n"), "{stdout}");`. Run it with `cargo nextest run --locked -p overlord --test it doctor::host_prints`.

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord lavish daemon doctor cli`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/overlord/src crates/overlord/tests
git commit -m "feat(lavish): hold the runtime in ApiDeps, stop it with overlordd, show it in doctor"
```

---

### Task 10: Capabilities, and what publishing, framing and ending do

**Files:**
- Create: `crates/overlord/src/lavish/capability.rs`, `crates/overlord/src/lavish/service.rs`, `crates/overlord/tests/it/lavish_service.rs`
- Modify: `crates/overlord/src/lavish/mod.rs` (`pub mod capability; pub mod service;`), `crates/overlord/src/lavish/runtime.rs` (`pub capabilities: Capabilities` on `Lavish`), `crates/overlord/tests/it/lavish_support/mod.rs` (the fake answers lavish's artifact routes), `crates/overlord/tests/it/main.rs` (`mod lavish_service;`)

**Interfaces:**
- Consumes: `store::*` (Task 5), `adapter::{open, handshake, end, html_title, artifact_src, gone}` (Task 6), `Lavish::{ensure, running, http, handoff, lost}` (Task 8), `pins::{Store, PinInput, KeptAction, TEXT_MAX}`, `store::tickets::open_of_session`, `api::auth::sessions::live_session`, `ApiDeps`.
- Produces:
  - `capability::Capabilities` (field `Lavish.capabilities`): `mint(&self, grant: Grant, web_session: &str, now: f64) -> Result<String, Error>` (32 random bytes, base64url), `lookup(&self, cap: &str, now: f64, db: &Db) -> Option<Grant>` (unexpired, and the web session it was minted for still lives: `live_session`); `pub struct Grant { pub workspace: String, pub id: String, pub key: String }`; `pub const TTL: f64 = 43_200.0`.
  - `service::Author { pub workspace: String, pub session: String }`; `service::Published { pub id: String, pub title: String, pub url: String }`; `service::publish(deps: &ApiDeps, author: &Author, file: &str) -> Result<Published, ApiError>`.
  - `service::Scheme { Light, Dark }` (`as_str`); `service::Framed { pub src: String, pub revision: u64, pub title: String, pub state: ArtifactState }`; `service::frame(deps: &ApiDeps, workspace: &str, id: &str, scheme: Scheme, web_session: &str) -> Result<Framed, ApiError>`.
  - `service::Ender<'a> { Author(&'a str), User }`; `service::end(deps: &ApiDeps, workspace: &str, id: &str, ender: Ender<'_>) -> Result<Artifact, ApiError>`.
  - Retry: `publish`, `frame` and `end` each retry their lavish calls once when one fails with `adapter::gone` (lavish exited and its exit was not seen yet): `Lavish::lost(&that endpoint)`, then `ensure()`, then the same calls on the new server. `end` only talks to a lavish that was running when it began, so its retry is the one case an end starts lavish. Any other failure, and a second `gone`, is answered as it is. The proxy never retries.
  - Concurrency: a frame's handoff and load (`chrome-loads/begin`, `artifact-loads/begin`) run in the artifact's lavish key's turn (`Lavish::handoff`): two concurrent frames of one artifact both succeed, one after the other.
  - `service::app_url(deps: &ApiDeps, session: &str, id: &str) -> String` = `<web origin>/sessions/<session>?artifact=<id>` (the web app's origin, else `bind::overlord_url`).
  - `service::keep_pin(deps: &ApiDeps, artifact: &Artifact, open: bool) -> Result<(), Error>`: the Brief pin `artifact:<id>`.
  - The fake lavish of `lavish_support` answers `POST /api/sessions`, `/api/{key}/chrome-loads/begin`, `/api/{key}/artifact-loads/begin`, `POST /api/end`, `GET /artifact/{key}/index.html`, `/artifact/{key}/{*asset}`, `/sdk.js`, `/whiteboard-frame`, and records each request in `FakeSpawner.seen`; its page is `FakeSpawner.page`.

- [x] **Step 1: Extend the fake lavish** (`crates/overlord/tests/it/lavish_support/mod.rs`). Add:

```rust
use axum::extract::{Path as AxPath, Request};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};

/// What the fake saw of one request.
#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// The page lavish serves: the recorded one, its key and token filled in per request.
pub const PAGE: &str = include_str!("../../fixtures/lavish/0.1.100/artifact-page.html");
/// The key the fake gives every file.
pub const KEY: &str = "fakekey";

#[derive(Default)]
struct Loads {
    revision: u64,
    sequence: u64,
    handoffs: u64,
}
```

In `FakeSpawner` add `pub seen: Arc<Mutex<Vec<Seen>>>` and `pub page: Arc<Mutex<String>>` (initialised `PAGE`), `pub slow_handoffs: Arc<AtomicBool>` (`chrome_begin` answers after 100 ms) and `pub quiet_exit: Arc<AtomicBool>` (a stopped server reports its exit only 500 ms after its port closed, as a real lavish that exited is seen a little after its socket is gone), `new` fills them (both flags false; import `AtomicBool` beside `AtomicUsize`); `Served` gets `port: u16`, `seen`, `page`, `loads: Arc<Mutex<Loads>>`, `slow_handoffs`. In `spawn`'s server task, between the graceful shutdown and `exit_tx.send(Some(0))`, sleep 500 ms when `quiet_exit` is set (clone the `Arc` into the task). Add

```rust
    /// Every running fake closes its port now and reports its exit 500 ms later: lavish gone, its exit not yet seen.
    pub fn vanish(&self) {
        self.quiet_exit.store(true, Ordering::SeqCst);
        self.stop_all();
    }
```

and the router becomes:

```rust
        let app = Router::new()
            .route("/health", get(health))
            .route("/shutdown", post(shutdown))
            .route("/api/sessions", post(sessions))
            .route("/api/end", post(end))
            .route("/api/{key}/chrome-loads/begin", post(chrome_begin))
            .route("/api/{key}/artifact-loads/begin", post(artifact_begin))
            .route("/artifact/{key}/index.html", get(page))
            .route("/artifact/{key}/{*asset}", get(asset))
            .route("/sdk.js", get(sdk))
            .route("/whiteboard-frame", get(|| async { "whiteboard" }))
            .layer(middleware::from_fn_with_state(served.clone(), record))
            .with_state(served);
```

with the handlers:

```rust
async fn record(State(s): State<Served>, req: Request, next: Next) -> Response {
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap_or_default();
    s.seen.lock().unwrap().push(Seen {
        method: parts.method.to_string(),
        path: parts.uri.path().to_owned(),
        query: parts.uri.query().unwrap_or_default().to_owned(),
        headers: parts
            .headers
            .iter()
            .map(|(k, v)| (k.as_str().to_owned(), v.to_str().unwrap_or_default().to_owned()))
            .collect(),
        body: String::from_utf8_lossy(&bytes).into_owned(),
    });
    next.run(Request::from_parts(parts, axum::body::Body::from(bytes))).await
}

async fn sessions(axum::Json(body): axum::Json<serde_json::Value>) -> Response {
    let file = body["file"].as_str().unwrap_or_default();
    if !(file.ends_with(".html") || file.ends_with(".htm")) {
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({ "status": "error", "code": "VALIDATION_ERROR", "error": "Lavish Editor expects an HTML file" })),
        )
            .into_response();
    }
    axum::Json(json!({ "key": KEY, "file": file, "url": "http://fake/session/fakekey", "status": "opened" })).into_response()
}

async fn end() -> axum::Json<serde_json::Value> {
    axum::Json(json!({ "status": "ended" }))
}

/// Lavish's own check: the handoff's `Origin` must be the server's.
async fn chrome_begin(State(s): State<Served>, headers: HeaderMap) -> Response {
    let origin = format!("http://127.0.0.1:{}", s.port);
    if headers.get("origin").and_then(|v| v.to_str().ok()) != Some(origin.as_str()) {
        return (StatusCode::FORBIDDEN, axum::Json(json!({ "error": "cross-origin chrome handoff rejected" }))).into_response();
    }
    let body = {
        let mut loads = s.loads.lock().unwrap();
        loads.handoffs += 1;
        json!({
            "chrome_load_token": format!("h{}", loads.handoffs),
            "artifact_revision": loads.revision,
            "artifact_load_token": "",
            "artifact_load_sequence": loads.sequence,
        })
    };
    // A slow answer opens the window in which a second handoff would supersede this one.
    if s.slow_handoffs.load(Ordering::SeqCst) {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    axum::Json(body).into_response()
}

async fn artifact_begin(State(s): State<Served>, axum::Json(body): axum::Json<serde_json::Value>) -> Response {
    let mut loads = s.loads.lock().unwrap();
    if body["chrome_load_token"] != json!(format!("h{}", loads.handoffs)) {
        return (StatusCode::CONFLICT, axum::Json(json!({ "status": "superseded" }))).into_response();
    }
    let sequence = body["request_sequence"].as_u64().unwrap_or(0);
    if sequence < loads.sequence {
        return (StatusCode::CONFLICT, axum::Json(json!({ "status": "out-of-order" }))).into_response();
    }
    loads.sequence = sequence;
    loads.revision += 1;
    axum::Json(json!({ "artifact_revision": loads.revision, "artifact_load_token": format!("tok{}", loads.revision) })).into_response()
}

async fn page(State(s): State<Served>, AxPath(key): AxPath<String>, req: Request) -> Response {
    let token = req
        .uri()
        .query()
        .and_then(|q| q.split('&').find_map(|p| p.strip_prefix("artifact_load_token=")))
        .unwrap_or("none")
        .to_owned();
    let html = s.page.lock().unwrap().replace("<key>", &key).replace("<token>", &token);
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_owned()),
            (header::CONTENT_SECURITY_POLICY, overlord::lavish::adapter::ARTIFACT_CSP.to_owned()),
            (header::SET_COOKIE, "lavish=1".to_owned()),
        ],
        html,
    )
        .into_response()
}

async fn asset(AxPath((_key, asset)): AxPath<(String, String)>) -> Response {
    if asset == "pic.svg" {
        return (
            [
                (header::CONTENT_TYPE, "image/svg+xml".to_owned()),
                (header::CONTENT_SECURITY_POLICY, overlord::lavish::adapter::ARTIFACT_CSP.to_owned()),
            ],
            "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
        )
            .into_response();
    }
    (StatusCode::FORBIDDEN, "Forbidden").into_response()
}

async fn sdk() -> Response {
    ([(header::CONTENT_TYPE, "application/javascript")], "// sdk").into_response()
}
```

Also make `install()` reusable over a world someone else owns: split it into

```rust
/// The pinned lavish install and a node under a runtime root inside `world`: the env that finds them.
pub fn lavish_root(world: &World) -> Env { … }   // the body of `install()` that writes the files, returning the Env
pub fn node_exec() -> Arc<FakeExec> { Arc::new(FakeExec::new().on("--version", Ran::ok("v26.13.1\n"))) }
pub fn install() -> Install { let world = World::new(); let env = lavish_root(&world); Install { world, env, exec: node_exec() } }
```

- [x] **Step 2: Write the failing tests.**

`crates/overlord/src/lavish/capability.rs`'s tests (the module starts with them; Step 4 adds the code above):

```rust
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use overlord_db::testdb;

    use super::*;
    use crate::api::auth::sessions::{create_session, revoke_all};

    fn grant() -> Grant {
        Grant { workspace: "/w".into(), id: "art-aaaaaaaa".into(), key: "k1".into() }
    }

    #[test]
    fn a_capability_is_32_random_bytes_in_base64url_and_two_differ() {
        let caps = Capabilities::default();
        let a = caps.mint(grant(), "s", 1.0).unwrap();
        let b = caps.mint(grant(), "s", 1.0).unwrap();
        assert_eq!(a.len(), 43);
        assert!(a.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'));
        assert_ne!(a, b);
    }

    #[test]
    fn it_opens_for_twelve_hours_while_its_web_session_lives_and_not_after() {
        let db = testdb();
        let (_cookie, session) = create_session(&db, "loup", 100.0).unwrap();
        let caps = Capabilities::default();
        let cap = caps.mint(grant(), &session.id, 100.0).unwrap();
        assert_eq!(caps.lookup(&cap, 101.0, &db), Some(grant()));
        assert_eq!(caps.lookup("nope", 101.0, &db), None);
        assert_eq!(caps.lookup(&cap, 100.0 + TTL + 1.0, &db), None);
        revoke_all(&db, "loup").unwrap();
        assert_eq!(caps.lookup(&cap, 101.0, &db), None);
    }

    #[test]
    fn minting_forgets_the_expired_ones_and_never_holds_more_than_the_cap() {
        let db = testdb();
        let (_cookie, session) = create_session(&db, "loup", 100.0).unwrap();
        let caps = Capabilities::default();
        let old = caps.mint(grant(), &session.id, 100.0).unwrap();
        for _ in 0..(MAX_HELD + 5) {
            caps.mint(grant(), &session.id, 100.0 + TTL + 1.0).unwrap();
        }
        assert!(caps.held() <= MAX_HELD);
        assert_eq!(caps.lookup(&old, 100.0 + TTL + 2.0, &db), None);
    }
}
```

`crates/overlord/tests/it/lavish_service.rs`:

```rust
//! What publishing, framing and ending an artifact do, against the fake lavish and a real db.

use crate::api_support;
use crate::lavish_support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use api_support::{Fixture, KEY, T0};
use lavish_support::{FakeSpawner, Mode, lavish_root, node_exec};
use overlord::api::ApiDeps;
use overlord::api::auth::sessions::create_session;
use overlord::lavish::runtime::{Lavish, Timing};
use overlord::lavish::service::{self, Author, Ender, Scheme};
use overlord::lavish::store::{self, ArtifactState};
use overlord::pins::Store as Pins;
use overlord::rpc::protocol::SessionStatus;
use overlord::store::tickets::{NewTicket, add};
use overlord_core::FixedClock;

struct Rig {
    fixture: Fixture,
    spawner: Arc<FakeSpawner>,
    deps: ApiDeps,
    /// Ann's ticket worktree.
    tree: tempfile::TempDir,
}

fn rig() -> Rig {
    let fixture = Fixture::new();
    let env = lavish_root(&fixture.world);
    let spawner = FakeSpawner::new(Mode::Healthy);
    let tree = tempfile::tempdir().unwrap();
    let tree_path = std::fs::canonicalize(tree.path()).unwrap();
    add(
        &fixture.open_db(),
        KEY,
        &NewTicket {
            slug: "t1",
            title: "Billing",
            session: Some("Ann"),
            worktree: Some(tree_path.to_str().unwrap()),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web(true));
    deps.lavish = Arc::new(Lavish::with(
        &env,
        Arc::new(FixedClock::new(T0)),
        node_exec(),
        spawner.clone(),
        Timing {
            ready_within: Duration::from_millis(600),
            ready_poll: Duration::from_millis(20),
            term_after: Duration::from_millis(150),
            kill_after: Duration::from_millis(400),
        },
    ));
    Rig { fixture, spawner, deps, tree }
}

fn author(session: &str) -> Author {
    Author { workspace: KEY.to_owned(), session: session.to_owned() }
}

fn write(dir: &Path, rel: &str, html: &str) -> PathBuf {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, html).unwrap();
    path
}

const PAGE: &str = "<html><head><title>Billing options</title></head><body>hi</body></html>";

fn lavish_calls(rig: &Rig, path: &str) -> Vec<lavish_support::Seen> {
    rig.spawner.seen.lock().unwrap().iter().filter(|s| s.path == path).cloned().collect()
}

#[tokio::test]
async fn publishing_inside_the_ticket_worktree_stores_the_row_opens_lavish_and_pins_the_brief() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap()).await.unwrap();
    assert!(published.id.starts_with("art-") && published.id.len() == 12);
    assert_eq!(published.title, "Billing options");
    assert_eq!(
        published.url,
        format!("http://workspace.test/sessions/Ann?artifact={}", published.id)
    );
    let db = rig.fixture.open_db();
    let row = store::get(&db, KEY, &published.id).unwrap().unwrap();
    assert_eq!(
        (row.session.as_str(), row.slug.as_deref(), row.state, row.lavish_key.as_str()),
        ("Ann", Some("t1"), ArtifactState::Open, "fakekey")
    );
    assert_eq!(row.file, std::fs::canonicalize(&file).unwrap());
    // Lavish was asked to open the canonical file, `reopen` set.
    let opened = lavish_calls(&rig, "/api/sessions");
    assert_eq!(opened.len(), 1);
    let body: serde_json::Value = serde_json::from_str(&opened[0].body).unwrap();
    assert_eq!(body, serde_json::json!({ "file": row.file, "reopen": true }));
    // One Brief pin, held by its source key, titled with the artifact's title, linking to the author's chat.
    let pins = Pins::new(&db, KEY).list(false).unwrap();
    let pin = pins.iter().find(|p| p.source.as_deref() == Some(format!("artifact:{}", published.id).as_str())).unwrap();
    assert_eq!((pin.text.as_str(), pin.links.clone()), ("Billing options", vec![published.url.clone()]));
    // The same file again is the same artifact and still one pin.
    let again = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap()).await.unwrap();
    assert_eq!(again.id, published.id);
    assert_eq!(Pins::new(&db, KEY).list(false).unwrap().len(), pins.len());
}

#[tokio::test]
async fn a_session_without_a_ticket_publishes_inside_its_working_directory() {
    let rig = rig();
    let cwd = tempfile::tempdir().unwrap();
    let status = SessionStatus { cwd: Some(std::fs::canonicalize(cwd.path()).unwrap().to_string_lossy().into_owned()), ..api_support::running("Bob") };
    rig.fixture.rpc.0.lock().unwrap().children.insert("Bob".to_owned(), Some(status));
    let file = write(cwd.path(), "page.html", PAGE);
    let published = service::publish(&rig.deps, &author("Bob"), file.to_str().unwrap()).await.unwrap();
    let row = store::get(&rig.fixture.open_db(), KEY, &published.id).unwrap().unwrap();
    assert_eq!(row.slug, None);
}

#[tokio::test]
async fn a_file_that_is_not_html_not_there_relative_or_outside_the_worktree_is_refused_before_lavish_hears() {
    let rig = rig();
    let outside = tempfile::tempdir().unwrap();
    let elsewhere = write(outside.path(), "x.html", PAGE);
    let text = write(rig.tree.path(), "notes.txt", "x");
    let inside = write(rig.tree.path(), "ok.html", PAGE);
    // A link out of the worktree to a file outside it is outside once resolved.
    let link = rig.tree.path().join("link.html");
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    for (file, says) in [
        (elsewhere.to_string_lossy().into_owned(), "outside"),
        (link.to_string_lossy().into_owned(), "outside"),
        (text.to_string_lossy().into_owned(), "not an HTML file"),
        (rig.tree.path().join("missing.html").to_string_lossy().into_owned(), "No such file"),
        ("ok.html".to_owned(), "absolute"),
    ] {
        let refused = service::publish(&rig.deps, &author("Ann"), &file).await.unwrap_err();
        assert!(refused.message().contains(says), "{file}: {}", refused.message());
    }
    assert!(lavish_calls(&rig, "/api/sessions").is_empty());
    assert!(rig.spawner.starts() == 0, "nothing started lavish");
    // A session that holds no ticket and has no working directory has no place to publish from.
    let none = service::publish(&rig.deps, &author("Bob"), inside.to_str().unwrap()).await.unwrap_err();
    assert!(none.message().contains("working directory"), "{}", none.message());
}

#[tokio::test]
async fn a_frame_hands_lavishs_load_to_a_capability_bound_to_the_web_session_and_counts_up() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap()).await.unwrap();
    let (_cookie, web) = create_session(&rig.fixture.open_db(), "loup", T0).unwrap();
    let first = service::frame(&rig.deps, KEY, &published.id, Scheme::Dark, &web.id).await.unwrap();
    assert_eq!((first.revision, first.title.as_str(), first.state), (1, "Billing options", ArtifactState::Open));
    let prefix = "/lavish/v/";
    assert!(first.src.starts_with(prefix), "{}", first.src);
    let (cap, rest) = first.src[prefix.len()..].split_once('/').unwrap();
    assert_eq!(
        rest,
        "artifact/fakekey/index.html?artifact_load_token=tok1&artifact_revision=1&overlord_scheme=dark"
    );
    let grant = rig.deps.lavish.capabilities.lookup(cap, T0, &rig.fixture.open_db()).unwrap();
    assert_eq!((grant.workspace.as_str(), grant.id.as_str(), grant.key.as_str()), (KEY, published.id.as_str(), "fakekey"));
    let second = service::frame(&rig.deps, KEY, &published.id, Scheme::Light, &web.id).await.unwrap();
    assert_eq!(second.revision, 2);
    assert!(second.src.ends_with("overlord_scheme=light"));
    // Every handoff carried lavish's own origin, and each load asked for one more than the last.
    let loads = lavish_calls(&rig, "/api/fakekey/artifact-loads/begin");
    let sequences: Vec<u64> = loads
        .iter()
        .map(|c| serde_json::from_str::<serde_json::Value>(&c.body).unwrap()["request_sequence"].as_u64().unwrap())
        .collect();
    assert_eq!(sequences, [1, 2]);
    let handoffs = lavish_calls(&rig, "/api/fakekey/chrome-loads/begin");
    let port = rig.deps.lavish.running().unwrap().port;
    assert!(handoffs.iter().all(|c| c.header("origin") == Some(format!("http://127.0.0.1:{port}").as_str())));
    // The page's title is read at each frame; a changed one reaches the row and the pin.
    write(rig.tree.path(), ".lavish/billing/index.html", &PAGE.replace("Billing options", "Billing, revised"));
    let third = service::frame(&rig.deps, KEY, &published.id, Scheme::Light, &web.id).await.unwrap();
    assert_eq!(third.title, "Billing, revised");
    let db = rig.fixture.open_db();
    assert_eq!(store::get(&db, KEY, &published.id).unwrap().unwrap().title, "Billing, revised");
    assert!(Pins::new(&db, KEY).list(false).unwrap().iter().any(|p| p.text == "Billing, revised"));
    // A file that has gone cannot be framed.
    std::fs::remove_file(&file).unwrap();
    let gone = service::frame(&rig.deps, KEY, &published.id, Scheme::Light, &web.id).await.unwrap_err();
    assert!(gone.message().contains("gone"), "{}", gone.message());
    let unknown = service::frame(&rig.deps, KEY, "art-zzzzzzzz", Scheme::Light, &web.id).await.unwrap_err();
    assert_eq!(unknown.status(), axum::http::StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ending_closes_the_pin_tells_a_running_lavish_and_only_the_author_or_loup_may() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap()).await.unwrap();
    let other = service::end(&rig.deps, KEY, &published.id, Ender::Author("Bob")).await.unwrap_err();
    assert_eq!(other.status(), axum::http::StatusCode::FORBIDDEN);
    let ended = service::end(&rig.deps, KEY, &published.id, Ender::Author("Ann")).await.unwrap();
    assert_eq!(ended.state, ArtifactState::Ended);
    assert!(ended.ended_ts.is_some());
    assert_eq!(lavish_calls(&rig, "/api/end").len(), 1);
    let db = rig.fixture.open_db();
    assert!(Pins::new(&db, KEY).list(false).unwrap().iter().all(|p| p.source.as_deref() != Some(format!("artifact:{}", published.id).as_str())));
    // Again, by the user: nothing changes and lavish is not asked twice.
    let again = service::end(&rig.deps, KEY, &published.id, Ender::User).await.unwrap();
    assert_eq!(again.ended_ts, ended.ended_ts);
    assert_eq!(lavish_calls(&rig, "/api/end").len(), 1);
    // Publishing the file again reopens the artifact and its pin comes back, though it was closed with this very title.
    let back = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap()).await.unwrap();
    assert_eq!(back.id, published.id);
    assert_eq!(store::get(&db, KEY, &back.id).unwrap().unwrap().state, ArtifactState::Open);
    assert!(Pins::new(&db, KEY).list(false).unwrap().iter().any(|p| p.source.as_deref() == Some(format!("artifact:{}", back.id).as_str())));
}

#[tokio::test]
async fn ending_with_lavish_stopped_starts_nothing() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap()).await.unwrap();
    rig.spawner.stop_all();
    for _ in 0..100 {
        if rig.deps.lavish.running().is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let starts = rig.spawner.starts();
    service::end(&rig.deps, KEY, &published.id, Ender::User).await.unwrap();
    assert_eq!(rig.spawner.starts(), starts);
}

/// Every running fake closes its port and reports its exit 500 ms later; back once nothing answers on the old port.
async fn vanished(rig: &Rig) -> u16 {
    let port = rig.deps.lavish.running().unwrap().port;
    rig.spawner.vanish();
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    port
}

#[tokio::test]
async fn a_publish_frame_or_end_that_finds_lavish_gone_starts_it_again_and_retries_once() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap()).await.unwrap();
    // Publish.
    let old = vanished(&rig).await;
    let again = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap()).await.unwrap();
    assert_eq!(again.id, published.id);
    assert_eq!(rig.spawner.starts(), 2);
    assert_ne!(rig.deps.lavish.running().unwrap().port, old);
    // Frame: the new server's first load.
    let (_cookie, web) = create_session(&rig.fixture.open_db(), "loup", T0).unwrap();
    vanished(&rig).await;
    let framed = service::frame(&rig.deps, KEY, &published.id, Scheme::Dark, &web.id).await.unwrap();
    assert_eq!((framed.revision, rig.spawner.starts()), (1, 3));
    // End: lavish is started again to hear it.
    vanished(&rig).await;
    let ended = service::end(&rig.deps, KEY, &published.id, Ender::User).await.unwrap();
    assert_eq!(ended.state, ArtifactState::Ended);
    assert_eq!(rig.spawner.starts(), 4);
    assert_eq!(lavish_calls(&rig, "/api/end").len(), 1);
    // Those exits were clean: nothing refuses the next start.
    rig.spawner.quiet_exit.store(false, std::sync::atomic::Ordering::SeqCst);
    rig.deps.lavish.ensure().await.unwrap();
}

#[tokio::test]
async fn two_frames_of_one_artifact_at_once_take_turns_instead_of_superseding_each_other() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap()).await.unwrap();
    let (_cookie, web) = create_session(&rig.fixture.open_db(), "loup", T0).unwrap();
    // Without the turn, both handoffs land before either load and the first load is refused (409 `superseded`).
    rig.spawner.slow_handoffs.store(true, std::sync::atomic::Ordering::SeqCst);
    let (a, b) = tokio::join!(
        service::frame(&rig.deps, KEY, &published.id, Scheme::Dark, &web.id),
        service::frame(&rig.deps, KEY, &published.id, Scheme::Light, &web.id),
    );
    let mut revisions = [a.unwrap().revision, b.unwrap().revision];
    revisions.sort_unstable();
    assert_eq!(revisions, [1, 2]);
    assert_eq!(lavish_calls(&rig, "/api/fakekey/chrome-loads/begin").len(), 2);
}
```

- [x] **Step 3: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord lavish::capability` and `cargo nextest run --locked -p overlord --test it lavish_service`
Expected: compile errors.

- [x] **Step 4: Implement.**

`capability.rs`:

```rust
//! The capabilities that let the user's web session read an artifact's content through the proxy (`proxy`): the browser's
//! sandboxed frame has an opaque origin and sends no cookie, so the path itself carries the authority. One is minted by an
//! authenticated call from the web session, bound to the lavish key and to that web session, and kept in memory (a restart
//! drops them; the viewer asks again).

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use overlord_core::Error;
use overlord_db::Db;

use crate::api::auth::base64url;
use crate::api::auth::sessions::live_session;
use crate::digest::random_bytes;

/// How long a capability opens: 12 hours.
pub const TTL: f64 = 43_200.0;
/// The most capabilities held at once; the oldest go first.
pub const MAX_HELD: usize = 1024;

/// What a capability opens: one artifact's lavish key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub workspace: String,
    pub id: String,
    pub key: String,
}

struct Entry {
    grant: Grant,
    web_session: String,
    minted: f64,
}

#[derive(Default)]
pub struct Capabilities {
    held: Mutex<HashMap<String, Entry>>,
}

impl Capabilities {
    /// A capability for `grant`, bound to `web_session` (the id of the user's passkey session): 32 random bytes, base64url.
    pub fn mint(&self, grant: Grant, web_session: &str, now: f64) -> Result<String, Error> {
        let cap = base64url(&random_bytes(32)?);
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|_, entry| entry.minted + TTL > now);
        while held.len() >= MAX_HELD {
            let oldest = held
                .iter()
                .min_by(|a, b| a.1.minted.total_cmp(&b.1.minted))
                .map(|(cap, _)| cap.clone());
            match oldest {
                Some(oldest) => held.remove(&oldest),
                None => break,
            };
        }
        held.insert(
            cap.clone(),
            Entry { grant, web_session: web_session.to_owned(), minted: now },
        );
        Ok(cap)
    }

    /// What `cap` opens at `now`: it is unexpired and its web session still lives (a logout or a revoke ends it).
    pub fn lookup(&self, cap: &str, now: f64, db: &Db) -> Option<Grant> {
        let (grant, session, minted) = {
            let held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            let entry = held.get(cap)?;
            (entry.grant.clone(), entry.web_session.clone(), entry.minted)
        };
        if minted + TTL <= now {
            return None;
        }
        live_session(db, &session, now).ok().flatten()?;
        Some(grant)
    }

    /// How many are held (a test's).
    pub fn held(&self) -> usize {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).len()
    }
}
```

Add to `Lavish` in `runtime.rs`: `pub capabilities: Capabilities,` (field, `Capabilities::default()` in `with`), and `use super::capability::Capabilities;`.

`service.rs`:

```rust
//! What publishing, framing and ending an artifact do. The routes (`api::routes::artifacts`) check who calls; this checks
//! the file, talks to lavish through the adapter, keeps the row and the Brief pin.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use axum::http::StatusCode;
use overlord_core::Error;
use overlord_core::http::encode_uri_component;
use overlord_core::levels::Level;

use super::adapter;
use super::capability::Grant;
use super::runtime::Endpoint;
use super::store::{self, Artifact, ArtifactState, NewArtifact};
use crate::api::{ApiDeps, ApiError};
use crate::pins::{KeptAction, PinInput, Store as Pins, TEXT_MAX};
use crate::store::tickets::open_of_session;

/// The session that publishes, in its workspace.
#[derive(Debug, Clone)]
pub struct Author {
    pub workspace: String,
    pub session: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub id: String,
    pub title: String,
    pub url: String,
}

/// The web app's link to the artifact: the author's chat with the panel open.
pub fn app_url(deps: &ApiDeps, session: &str, id: &str) -> String {
    let origin = deps
        .web
        .as_ref()
        .map_or_else(|| crate::bind::overlord_url(&deps.env), |web| web.origin.clone());
    format!(
        "{}/sessions/{}?artifact={id}",
        origin.trim_end_matches('/'),
        encode_uri_component(session)
    )
}

fn is_html(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

/// The ticket the author works (its head) and the folder its artifacts live in: that ticket's worktree, else the
/// session's working directory.
async fn home_of(deps: &ApiDeps, author: &Author) -> Result<(Option<String>, PathBuf), ApiError> {
    let tickets = open_of_session(&deps.db(), &author.workspace, &author.session)?;
    let slug = tickets.first().map(|t| t.slug.clone());
    if let Some(worktree) = tickets.first().and_then(|t| t.worktree.clone()) {
        return Ok((slug, PathBuf::from(worktree)));
    }
    let cwd = deps.rpc.status(&author.session).await?.status.and_then(|s| s.cwd);
    match cwd {
        Some(cwd) => Ok((slug, PathBuf::from(cwd))),
        None => Err(Error::refused(format!(
            "{} has no worktree or working directory to publish from: an artifact lives inside one",
            author.session
        ))
        .into()),
    }
}

/// `file` canonical, when it is an existing HTML file inside `home` once links are resolved.
fn checked(file: &str, home: &Path) -> Result<PathBuf, Error> {
    let path = Path::new(file);
    if !path.is_absolute() {
        return Err(Error::refused(format!("{file} is not an absolute path")));
    }
    if !is_html(path) {
        return Err(Error::refused(format!(
            "{file} is not an HTML file: lavish serves .html and .htm files"
        )));
    }
    let canonical = std::fs::canonicalize(path).map_err(|e| {
        Error::refused(format!(
            "{file}: {}",
            if e.kind() == std::io::ErrorKind::NotFound { "No such file".to_owned() } else { e.to_string() }
        ))
    })?;
    let inside = std::fs::canonicalize(home).map_err(|e| Error::refused(format!("{}: {e}", home.display())))?;
    if !canonical.starts_with(&inside) || !canonical.is_file() || !is_html(&canonical) {
        return Err(Error::refused(format!(
            "{} is outside {}, or not an HTML file: keep the artifact in its own folder inside your worktree (.lavish/<name>/index.html), since lavish serves the file's whole directory tree",
            canonical.display(),
            inside.display()
        )));
    }
    Ok(canonical)
}

/// The first 64 KiB of the file as text, enough for its `<title>`.
fn head_of(file: &Path) -> String {
    let mut bytes = Vec::new();
    if let Ok(opened) = std::fs::File::open(file) {
        let _ = opened.take(64 * 1024).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

fn title_of(file: &Path) -> String {
    adapter::html_title(&head_of(file)).unwrap_or_else(|| {
        file.file_name().map_or_else(|| "artifact".to_owned(), |n| n.to_string_lossy().into_owned())
    })
}

fn clip(text: &str, units: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        used += c.len_utf16();
        if used > units {
            break;
        }
        out.push(c);
    }
    out
}

fn pin_source(id: &str) -> String {
    format!("artifact:{id}")
}

/// The artifact's pin in the Brief, under "Keep in mind": held open while the artifact is `open` (titled with its title,
/// linking to its panel), closed otherwise. A pin the user dismissed comes back when the artifact is published again.
pub fn keep_pin(deps: &ApiDeps, artifact: &Artifact, open: bool) -> Result<(), Error> {
    let db = deps.db();
    let pins = Pins::new(&db, &artifact.workspace);
    let source = pin_source(&artifact.id);
    let now = deps.now();
    if !open {
        pins.keep_source_pin(&source, now, None)?;
        return Ok(());
    }
    let want = PinInput {
        text: clip(&artifact.title, TEXT_MAX),
        links: vec![app_url(deps, &artifact.session, &artifact.id)],
        cmd: None,
        level: Level::None,
        until: None,
        expires_in: None,
        doc: None,
    };
    let kept = pins.keep_source_pin(&source, now, Some(&want))?;
    if kept.action == KeptAction::Dismissed
        && let Some(id) = kept.id
    {
        pins.undone(&id, now)?;
    }
    Ok(())
}

/// Publish `file` as `author`: the same artifact when the file is open already, a reopened one when it had ended.
pub async fn publish(deps: &ApiDeps, author: &Author, file: &str) -> Result<Published, ApiError> {
    let (slug, home) = home_of(deps, author).await?;
    let file = {
        let file = file.to_owned();
        tokio::task::spawn_blocking(move || checked(&file, &home))
            .await
            .map_err(Error::internal)??
    };
    let title = title_of(&file);
    let endpoint = deps.lavish.ensure().await?;
    let key = match adapter::open(deps.lavish.http(), endpoint.port, &file).await {
        Err(e) if adapter::gone(&e) => {
            let again = relaunched(deps, &endpoint, e).await?;
            adapter::open(deps.lavish.http(), again.port, &file).await?
        }
        opened => opened?,
    };
    let (artifact, _how) = store::publish(
        &deps.db(),
        &author.workspace,
        &NewArtifact {
            session: &author.session,
            slug: slug.as_deref(),
            file: &file,
            title: &title,
            lavish_key: &key,
        },
        deps.now(),
    )?;
    keep_pin(deps, &artifact, true)?;
    Ok(Published {
        url: app_url(deps, &artifact.session, &artifact.id),
        title: artifact.title,
        id: artifact.id,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Light,
    Dark,
}

impl Scheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Scheme::Light => "light",
            Scheme::Dark => "dark",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Framed {
    pub src: String,
    pub revision: u64,
    pub title: String,
    pub state: ArtifactState,
}

/// A frame of `id` for the user's web session `web_session`: lavish is started when it is not running, told of the file again
/// (so a reset state costs nothing), a load handed over, and a capability minted for its path.
pub async fn frame(
    deps: &ApiDeps,
    workspace: &str,
    id: &str,
    scheme: Scheme,
    web_session: &str,
) -> Result<Framed, ApiError> {
    let artifact = store::get(&deps.db(), workspace, id)?
        .ok_or_else(|| Error::NotFound(format!("no artifact {id}")))?;
    if !artifact.file.is_file() {
        return Err(Error::refused(format!("the artifact's file is gone: {}", artifact.file.display())).into());
    }
    let endpoint = deps.lavish.ensure().await?;
    let (key, load) = match frame_load(deps, endpoint.clone(), &artifact.file).await {
        Err(e) if adapter::gone(&e) => {
            let again = relaunched(deps, &endpoint, e).await?;
            frame_load(deps, again, &artifact.file).await?
        }
        loaded => loaded?,
    };
    let title = title_of(&artifact.file);
    let now = deps.now();
    {
        let db = deps.db();
        if key != artifact.lavish_key {
            store::set_key(&db, workspace, id, &key, now)?;
        }
        if title != artifact.title {
            store::set_title(&db, workspace, id, &title, now)?;
        }
    }
    if title != artifact.title && artifact.state == ArtifactState::Open {
        keep_pin(deps, &Artifact { title: title.clone(), ..artifact.clone() }, true)?;
    }
    let cap = deps.lavish.capabilities.mint(
        Grant { workspace: workspace.to_owned(), id: id.to_owned(), key: key.clone() },
        web_session,
        now,
    )?;
    Ok(Framed {
        src: adapter::artifact_src(&cap, &key, &load, scheme.as_str()),
        revision: load.artifact_revision,
        title,
        state: artifact.state,
    })
}

/// Who ends an artifact.
#[derive(Debug, Clone, Copy)]
pub enum Ender<'a> {
    /// The session that published it.
    Author(&'a str),
    /// the user, from the viewer.
    The user,
}

/// End `id`: lavish is told when it runs (never started for this, but for the one retry when it exited in the gap), the row is `ended`, the Brief pin closes. Ending an
/// artifact that is not open changes nothing.
pub async fn end(
    deps: &ApiDeps,
    workspace: &str,
    id: &str,
    ender: Ender<'_>,
) -> Result<Artifact, ApiError> {
    let artifact = store::get(&deps.db(), workspace, id)?
        .ok_or_else(|| Error::NotFound(format!("no artifact {id}")))?;
    if let Ender::Author(session) = ender
        && artifact.session != session
    {
        return Err(ApiError::http(
            StatusCode::FORBIDDEN,
            "only its author or the user ends an artifact",
        ));
    }
    if artifact.state != ArtifactState::Open {
        return Ok(artifact);
    }
    if let Some(endpoint) = deps.lavish.running() {
        let http = deps.lavish.http();
        let told = match adapter::end(http, endpoint.port, &artifact.file).await {
            // Lavish exited in the gap: started again to hear the end, which it acts on (and exits a second later when
            // that was its last session).
            Err(e) if adapter::gone(&e) => match relaunched(deps, &endpoint, e).await {
                Ok(again) => adapter::end(http, again.port, &artifact.file).await,
                Err(e) => Err(e),
            },
            told => told,
        };
        if let Err(e) = told {
            tracing::info!("lavish: the end of {id} was not passed on: {}", e.message());
        }
    }
    store::set_ended(&deps.db(), workspace, id, deps.now())?;
    keep_pin(deps, &artifact, false)?;
    Ok(store::get(&deps.db(), workspace, id)?.unwrap_or(artifact))
}

/// The lavish part of a frame: the file registered again (its key), then the handoff and its load, in `key`'s turn
/// ([`Lavish::handoff`](super::runtime::Lavish::handoff)) so a concurrent frame of the same artifact waits instead of
/// superseding this one mid-handshake.
async fn frame_load(deps: &ApiDeps, endpoint: Endpoint, file: &Path) -> Result<(String, adapter::Load), Error> {
    let http = deps.lavish.http();
    let key = adapter::open(http, endpoint.port, file).await?;
    let _turn = deps.lavish.handoff(&key).await;
    let load = adapter::handshake(http, endpoint.port, &key).await?;
    Ok((key, load))
}

/// A call to `endpoint` found lavish gone ([`adapter::gone`]): that server is let go (`Lavish::lost`, which leaves alone
/// a newer one another caller started meanwhile) and the one `ensure` gives now is answered, for the one retry
/// `publish`, `frame` and `end` make. The proxy never retries: the viewer frames again.
async fn relaunched(deps: &ApiDeps, endpoint: &Endpoint, gone: Error) -> Result<Endpoint, Error> {
    tracing::info!("lavish: {}; starting it again", gone.message());
    deps.lavish.lost(endpoint).await;
    deps.lavish.ensure().await
}
```

(`api::ApiError` is re-exported at `crate::api::ApiError` ✓ (`pub use self::http::{ApiError, …}`). `Error::NotFound(String)` converts with `?`/`.into()`: `ok_or_else(|| Error::NotFound(..))?` inside a fn returning `ApiError` works via `From<Error>`.)

Add to `mod.rs`: `pub mod capability; pub mod service;`.

- [x] **Step 5: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord lavish::capability` and `cargo nextest run --locked -p overlord --test it lavish_service lavish_runtime`
Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/overlord/src/lavish crates/overlord/tests/it
git commit -m "feat(lavish): publish, frame and end an artifact, with its capability and Brief pin"
```

---

### Task 11: The artifact routes

**Files:**
- Create: `crates/overlord/src/api/routes/artifacts.rs`, `crates/overlord/tests/it/api_artifacts.rs`
- Modify: `crates/overlord/src/api/routes/mod.rs` (`pub mod artifacts;`, `.merge(artifacts::router())`), `crates/overlord/src/api/gate.rs` (the session token's allowance), `openapi.json` (regenerated), `crates/overlord/tests/it/main.rs` (`mod api_artifacts;`)

**Interfaces:**
- Consumes: `service::{publish, frame, end, Author, Ender, Scheme, Published, Framed}`, `store::{list, Artifact}`.
- Produces (OpenAPI tag `artifacts`, paths under `/api`; the generated web client names are `postApiArtifacts`, `getApiArtifacts`, `postApiArtifactsByIdFrame`, `postApiArtifactsByIdEnd`):
  - `POST /artifacts` body `{file}` → `{id, title, url}`. A session's token only (its workspace and session from the token); everyone else 409 "only a session publishes". Audited `artifact.publish`.
  - `GET /artifacts?project=&session=&slug=` → array of `ArtifactView {id, session, slug|null, title, state: "open"|"ended"|"archived", file, createdTs, updatedTs, endedTs|null}` (camelCase), newest first. A session's token sees its own session's artifacts (its workspace); the user's web session, a client token and the bearer name `project`.
  - `POST /artifacts/{id}/frame?project=` body `{scheme: "light"|"dark"}` → `ArtifactFrame {src, revision, title, state}`. The user's web session only (409 otherwise; a session's token is refused by the gate, 403).
  - `POST /artifacts/{id}/end?project=` → `ArtifactView`. The author's token (a non-author 403) or the user's web session; 409 otherwise.
  - `artifacts::child_may(method: &Method, path: &str) -> bool`: the requests a session's token may make besides verbs (`POST /api/artifacts`, `GET /api/artifacts`, `POST /api/artifacts/{id}/end`); the gate lets them through, the handlers check ownership.

- [x] **Step 1: Write the failing tests** — `crates/overlord/tests/it/api_artifacts.rs`:

```rust
//! The artifact routes: who may publish, list, frame and end, over the real router, the fake lavish and the document's
//! own schema (`api_support::send` checks each 2xx JSON answer against it).

use crate::api_support;
use crate::lavish_support;

use std::sync::Arc;
use std::time::Duration;

use api_support::{As, Fixture, KEY, T0, app, send, sign_in};
use axum::http::{Method, StatusCode};
use lavish_support::{FakeSpawner, Mode, lavish_root, node_exec};
use overlord::lavish::runtime::{Lavish, Timing};
use overlord::store::tickets::{NewTicket, add};
use overlord::store::tokens::mint_session_token;
use overlord_core::FixedClock;
use serde_json::{Value, json};

struct Rig {
    fixture: Fixture,
    app: axum::Router,
    tree: tempfile::TempDir,
    ann: String,
    bob: String,
}

fn rig() -> Rig {
    let fixture = Fixture::new();
    let env = lavish_root(&fixture.world);
    let tree = tempfile::tempdir().unwrap();
    let tree_path = std::fs::canonicalize(tree.path()).unwrap();
    let db = fixture.open_db();
    add(
        &db,
        KEY,
        &NewTicket {
            slug: "t1",
            title: "Billing",
            session: Some("Ann"),
            worktree: Some(tree_path.to_str().unwrap()),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let (ann, bob) = (
        mint_session_token(&db, KEY, "Ann", T0).unwrap(),
        mint_session_token(&db, KEY, "Bob", T0).unwrap(),
    );
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web(true));
    deps.lavish = Arc::new(Lavish::with(
        &env,
        Arc::new(FixedClock::new(T0)),
        node_exec(),
        FakeSpawner::new(Mode::Healthy),
        Timing {
            ready_within: Duration::from_millis(600),
            ready_poll: Duration::from_millis(20),
            term_after: Duration::from_millis(150),
            kill_after: Duration::from_millis(400),
        },
    ));
    Rig { fixture, app: app(deps), tree, ann, bob }
}

fn bearer(token: &str) -> As {
    As::Header(format!("Bearer {token}"))
}

fn page(rig: &Rig) -> String {
    let path = rig.tree.path().join(".lavish/billing/index.html");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "<html><head><title>Billing options</title></head><body>x</body></html>").unwrap();
    path.to_string_lossy().into_owned()
}

async fn publish(rig: &Rig, token: &str) -> Value {
    let body = json!({ "file": page(rig) }).to_string();
    send(&rig.app, Method::POST, "/api/artifacts", &bearer(token), Some(&body)).await.json()
}

#[tokio::test]
async fn a_sessions_token_publishes_and_the_answer_names_the_id_the_title_and_the_link() {
    let rig = rig();
    let answer = publish(&rig, &rig.ann).await;
    let id = answer["id"].as_str().unwrap();
    assert!(id.starts_with("art-"));
    assert_eq!(answer["title"], "Billing options");
    assert_eq!(answer["url"], format!("http://workspace.test/sessions/Ann?artifact={id}"));
    let audit = api_support::audit_rows(&rig.fixture.open_db());
    assert!(audit.iter().any(|(subject, verb, _, outcome, _)| {
        subject.as_deref() == Some("session:Ann") && verb == "artifact.publish" && outcome == "ok"
    }), "{audit:?}");
}

#[tokio::test]
async fn nobody_but_a_session_publishes() {
    let rig = rig();
    let body = json!({ "file": page(&rig) }).to_string();
    for who in [As::Bearer, As::Session(sign_in(&rig.fixture.open_db(), T0))] {
        let path = "/api/artifacts?project=%2Ftest%2Fworkspace";
        let answer = send(&rig.app, Method::POST, path, &who, Some(&body)).await;
        assert_eq!(answer.status, StatusCode::CONFLICT, "{who:?}");
        assert!(answer.error().contains("only a session publishes"), "{}", answer.error());
    }
    let anonymous = send(&rig.app, Method::POST, "/api/artifacts", &As::Nobody, Some(&body)).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    // A file outside the worktree is the handler's refusal, not the gate's.
    let elsewhere = tempfile::tempdir().unwrap();
    let file = elsewhere.path().join("x.html");
    std::fs::write(&file, "<title>x</title>").unwrap();
    let outside = send(&rig.app, Method::POST, "/api/artifacts", &bearer(&rig.ann), Some(&json!({ "file": file }).to_string())).await;
    assert_eq!(outside.status, StatusCode::CONFLICT);
    assert!(outside.error().contains("outside"));
    let missing = send(&rig.app, Method::POST, "/api/artifacts", &bearer(&rig.ann), Some("{}")).await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_session_lists_its_own_artifacts_and_loups_session_lists_the_workspaces() {
    let rig = rig();
    let published = publish(&rig, &rig.ann).await;
    let mine = send(&rig.app, Method::GET, "/api/artifacts", &bearer(&rig.ann), None).await.json();
    assert_eq!(mine.as_array().unwrap().len(), 1);
    let first = &mine[0];
    assert_eq!(first["id"], published["id"]);
    assert_eq!(first["session"], "Ann");
    assert_eq!(first["slug"], "t1");
    assert_eq!(first["state"], "open");
    assert_eq!(first["endedTs"], Value::Null);
    assert!(first["createdTs"].is_number() && first["file"].as_str().unwrap().ends_with("index.html"));
    // Bob sees none of Ann's, whatever `session` he names.
    let bobs = send(&rig.app, Method::GET, "/api/artifacts?session=Ann", &bearer(&rig.bob), None).await.json();
    assert_eq!(bobs, json!([]));
    let web = As::Session(sign_in(&rig.fixture.open_db(), T0));
    let all = send(&rig.app, Method::GET, "/api/artifacts?project=%2Ftest%2Fworkspace", &web, None).await.json();
    assert_eq!(all.as_array().unwrap().len(), 1);
    let by_slug = send(&rig.app, Method::GET, "/api/artifacts?project=%2Ftest%2Fworkspace&slug=nope", &web, None).await.json();
    assert_eq!(by_slug, json!([]));
    let no_project = send(&rig.app, Method::GET, "/api/artifacts", &web, None).await;
    assert_eq!(no_project.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn only_loups_web_session_frames_an_artifact() {
    let rig = rig();
    let id = publish(&rig, &rig.ann).await["id"].as_str().unwrap().to_owned();
    let path = format!("/api/artifacts/{id}/frame?project=%2Ftest%2Fworkspace");
    let body = json!({ "scheme": "dark" }).to_string();
    let web = As::Session(sign_in(&rig.fixture.open_db(), T0));
    let framed = send(&rig.app, Method::POST, &path, &web, Some(&body)).await;
    assert_eq!(framed.status, StatusCode::OK, "{}", framed.text);
    let framed = framed.json();
    assert!(framed["src"].as_str().unwrap().starts_with("/lavish/v/"));
    assert_eq!((framed["revision"].as_u64(), framed["title"].as_str(), framed["state"].as_str()), (Some(1), Some("Billing options"), Some("open")));
    // A session's token is refused by the gate, the bearer by the route.
    let child = send(&rig.app, Method::POST, &path, &bearer(&rig.ann), Some(&body)).await;
    assert_eq!(child.status, StatusCode::FORBIDDEN);
    let api = send(&rig.app, Method::POST, &path, &As::Bearer, Some(&body)).await;
    assert_eq!(api.status, StatusCode::CONFLICT);
    let bad = send(&rig.app, Method::POST, &path, &web, Some(&json!({ "scheme": "sepia" }).to_string())).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let none = send(&rig.app, Method::POST, "/api/artifacts/art-zzzzzzzz/frame?project=%2Ftest%2Fworkspace", &web, Some(&body)).await;
    assert_eq!(none.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_author_or_loups_session_ends_an_artifact_and_nobody_else() {
    let rig = rig();
    let id = publish(&rig, &rig.ann).await["id"].as_str().unwrap().to_owned();
    let path = format!("/api/artifacts/{id}/end");
    let other = send(&rig.app, Method::POST, &path, &bearer(&rig.bob), None).await;
    assert_eq!(other.status, StatusCode::FORBIDDEN);
    let api = send(&rig.app, Method::POST, &format!("{path}?project=%2Ftest%2Fworkspace"), &As::Bearer, None).await;
    assert_eq!(api.status, StatusCode::CONFLICT);
    let ended = send(&rig.app, Method::POST, &path, &bearer(&rig.ann), None).await;
    assert_eq!(ended.status, StatusCode::OK, "{}", ended.text);
    assert_eq!(ended.json()["state"], "ended");
    let again = send(
        &rig.app,
        Method::POST,
        &format!("{path}?project=%2Ftest%2Fworkspace"),
        &As::Session(sign_in(&rig.fixture.open_db(), T0)),
        None,
    )
    .await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json()["state"], "ended");
}
```

and in `artifacts.rs` unit tests:

```rust
#[cfg(test)]
mod tests {
    use axum::http::Method;

    use super::child_may;

    #[test]
    fn a_sessions_token_may_publish_list_and_end_and_nothing_else_of_artifacts() {
        assert!(child_may(&Method::POST, "/api/artifacts"));
        assert!(child_may(&Method::GET, "/api/artifacts"));
        assert!(child_may(&Method::POST, "/api/artifacts/art-k3j9x2qd/end"));
        assert!(!child_may(&Method::POST, "/api/artifacts/art-k3j9x2qd/frame"));
        assert!(!child_may(&Method::DELETE, "/api/artifacts"));
        assert!(!child_may(&Method::POST, "/api/artifacts//end"));
        assert!(!child_may(&Method::POST, "/api/artifacts/a/b/end"));
        assert!(!child_may(&Method::GET, "/api/artifacts/art-k3j9x2qd"));
    }
}
```

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord --test it api_artifacts`
Expected: compile errors / 404s.

- [x] **Step 3: Implement** `crates/overlord/src/api/routes/artifacts.rs`:

```rust
//! `POST /artifacts`, `GET /artifacts`, `POST /artifacts/{id}/frame` and `POST /artifacts/{id}/end`: the HTML artifacts
//! agents publish with `overlord lavish` and the user views in the web app. Who may do what is decided here (a session's token
//! publishes, lists its own and ends its own; the user's web session frames, lists and ends); what each does is
//! [`crate::lavish::service`]'s.

use axum::http::{Method, StatusCode};
use overlord_core::Error;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, Json, Path, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Principal, Reply, Shared, Target, ok};
use crate::api::schema::{self, MaybeProject};
use crate::lavish::service::{self, Author, Ender, Scheme};
use crate::lavish::store::{self, Artifact, ArtifactState};

/// What a session's token may do to artifacts besides run verbs: publish, list its own, end its own (the handlers check
/// ownership). Paths as sent, `/api` included.
pub fn child_may(method: &Method, path: &str) -> bool {
    match *method {
        Method::POST if path == "/api/artifacts" => true,
        Method::GET if path == "/api/artifacts" => true,
        Method::POST => path
            .strip_prefix("/api/artifacts/")
            .and_then(|rest| rest.strip_suffix("/end"))
            .is_some_and(|id| !id.is_empty() && !id.contains('/')),
        _ => false,
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PublishBody {
    /// The HTML file: absolute, inside the session's worktree (or working directory), `.html` or `.htm`.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub file: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublishedView {
    pub id: String,
    pub title: String,
    /// The web app's link to the author's chat with the artifact's panel open.
    pub url: String,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum StateView {
    Open,
    Ended,
    Archived,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactView {
    pub id: String,
    pub session: String,
    pub slug: Option<String>,
    pub title: String,
    pub state: StateView,
    pub file: String,
    pub created_ts: f64,
    pub updated_ts: f64,
    pub ended_ts: Option<f64>,
}

fn state_view(state: ArtifactState) -> StateView {
    match state {
        ArtifactState::Open => StateView::Open,
        ArtifactState::Ended => StateView::Ended,
        ArtifactState::Archived => StateView::Archived,
    }
}

fn view(a: Artifact) -> ArtifactView {
    ArtifactView {
        id: a.id,
        session: a.session,
        slug: a.slug,
        title: a.title,
        state: state_view(a.state),
        file: a.file.to_string_lossy().into_owned(),
        created_ts: a.created_ts,
        updated_ts: a.updated_ts,
        ended_ts: a.ended_ts,
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SchemeBody {
    Light,
    Dark,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct FrameBody {
    pub scheme: SchemeBody,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ArtifactFrame {
    /// The iframe's `src`, under a capability: `/lavish/v/<cap>/artifact/<key>/index.html?…`.
    pub src: String,
    pub revision: u64,
    pub title: String,
    pub state: StateView,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct ListQuery {
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    project: Option<String>,
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    session: Option<String>,
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[param(min_length = 1, nullable = false)]
    slug: Option<String>,
}

/// The workspace the call acts in: a session's token its own (naming another is refused), anyone else's the `project`
/// they name.
fn workspace_of(call: &Call, project: Option<&str>) -> Result<String, ApiError> {
    match &call.principal {
        Some(Principal::Child { workspace, .. }) => {
            if project.is_some_and(|p| p != workspace) {
                return Err(ApiError::http(
                    StatusCode::FORBIDDEN,
                    "a session acts in its own workspace",
                ));
            }
            Ok(workspace.clone())
        }
        _ => project
            .map(str::to_owned)
            .ok_or_else(|| ApiError::Invalid("project is required".to_owned())),
    }
}

#[utoipa::path(
    post,
    path = "/artifacts",
    tag = "artifacts",
    params(MaybeProject),
    request_body(content = PublishBody),
    responses(
        (status = 200, description = "Published: the artifact's id, title and the web app's link to it", body = PublishedView),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "The query names another workspace than the session's", body = schema::Error),
        (status = 409, description = "The caller is not a session, or the file is not an HTML file inside its worktree or working directory", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 503, description = "Lavish could not be started: its install is missing or it keeps failing", body = schema::Error)
    )
)]
async fn publish(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Json(body): Json<PublishBody>,
) -> Result<Reply, ApiError> {
    let Some(Principal::Child { session, workspace }) = call.principal.clone() else {
        return Err(Error::refused("only a session publishes: an artifact has an authoring session").into());
    };
    workspace_of(&call, project.as_deref())?;
    let published = service::publish(&call.deps, &Author { workspace, session }, &body.file).await?;
    Ok(ok(PublishedView {
        id: published.id.clone(),
        title: published.title,
        url: published.url,
    })?
    .detail(published.id))
}

#[utoipa::path(
    get,
    path = "/artifacts",
    tag = "artifacts",
    params(ListQuery),
    responses(
        (status = 200, description = "The workspace's artifacts, newest first, narrowed to a session and/or a ticket; a session's token sees its own session's alone", body = Vec<ArtifactView>),
        (status = 400, description = "The query does not fit, or names no project", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "The query names another workspace than the session's", body = schema::Error)
    )
)]
async fn list(call: Call, Query(q): Query<ListQuery>) -> Result<Reply, ApiError> {
    let workspace = workspace_of(&call, q.project.as_deref())?;
    let session = match &call.principal {
        Some(Principal::Child { session, .. }) => Some(session.clone()),
        _ => q.session,
    };
    let rows = store::list(&call.deps.db(), &workspace, session.as_deref(), q.slug.as_deref())?;
    ok(rows.into_iter().map(view).collect::<Vec<_>>())
}

#[utoipa::path(
    post,
    path = "/artifacts/{id}/frame",
    tag = "artifacts",
    params(("id" = String, Path), schema::Project),
    request_body(content = FrameBody),
    responses(
        (status = 200, description = "A frame of the artifact: lavish started if it was not running, the load handed over, the iframe's `src` under a fresh capability", body = ArtifactFrame),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf, or a session's token", body = schema::Error),
        (status = 404, description = "No such artifact", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or the artifact's file is gone", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Lavish could not be started or did not answer", body = schema::Error)
    )
)]
async fn frame(
    call: Call,
    Query(schema::Project { project }): Query<schema::Project>,
    Path(id): Path<String>,
    Json(body): Json<FrameBody>,
) -> Result<Reply, ApiError> {
    call.loup_only("only the user's web session views an artifact")?;
    let Some(Principal::Session { session_id, .. }) = &call.principal else {
        return Err(Error::refused("only the user's web session views an artifact").into());
    };
    let scheme = match body.scheme {
        SchemeBody::Light => Scheme::Light,
        SchemeBody::Dark => Scheme::Dark,
    };
    let framed = service::frame(&call.deps, &project, &id, scheme, session_id).await?;
    ok(ArtifactFrame {
        src: framed.src,
        revision: framed.revision,
        title: framed.title,
        state: state_view(framed.state),
    })
}

#[utoipa::path(
    post,
    path = "/artifacts/{id}/end",
    tag = "artifacts",
    params(("id" = String, Path), MaybeProject),
    responses(
        (status = 200, description = "The artifact, ended (an artifact that was not open is answered as it is)", body = ArtifactView),
        (status = 400, description = "The query names no project", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "Not its author, or a session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such artifact", body = schema::Error),
        (status = 409, description = "The caller is neither its author's token nor the user's web session", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn end(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(id): Path<String>,
) -> Result<Reply, ApiError> {
    let workspace = workspace_of(&call, project.as_deref())?;
    let ended = match &call.principal {
        Some(Principal::Child { session, .. }) => {
            service::end(&call.deps, &workspace, &id, Ender::Author(session)).await?
        }
        _ if call.from_web_session() => {
            service::end(&call.deps, &workspace, &id, Ender::User).await?
        }
        _ => {
            return Err(Error::refused("only its author or the user's web session ends an artifact").into());
        }
    };
    Ok(ok(view(ended))?.detail(id))
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(audited("artifact.publish", Target::Fixed("artifact")).on(routes!(publish)))
        .routes(read().on(routes!(list)))
        .routes(read().on(routes!(frame)))
        .routes(audited("artifact.end", Target::Param("id")).on(routes!(end)))
}
```

Note: `routes!(publish)` and `routes!(list)` share the path `/artifacts` with different methods; utoipa-axum merges them (`.routes()` calls with the same path and different methods merge into one path item, as `/settings/{id}` put and delete do). `Principal` here is the API's (`crate::api::http`).

`crates/overlord/src/api/routes/mod.rs`: add `pub mod artifacts;` (alphabetical, after `actions`) and `.merge(artifacts::router())`.

`crates/overlord/src/api/gate.rs`, the Child arm:

```rust
        Principal::Child { .. }
            if (path == "/api/verb" && parts.method == Method::POST)
                || (path == "/api/mcp"
                    && matches!(parts.method, Method::POST | Method::GET | Method::DELETE))
                || super::routes::artifacts::child_may(&parts.method, &path) =>
```

and extend the comment above it: "…`/api/artifacts` is open to publishing, listing its own and ending its own (the routes check ownership)."

- [x] **Step 4: Regenerate the contract and run**

```bash
just openapi
```

Run: `cargo nextest run --locked -p overlord --test it api_artifacts api_openapi api_auth` and `cargo nextest run --locked -p overlord api::`
Expected: PASS; `git diff openapi.json` adds the four operations and the schemas `PublishBody`, `PublishedView`, `StateView`, `ArtifactView`, `SchemeBody`, `FrameBody`, `ArtifactFrame` only.

Then `just web-gen` and `cd web && bun run typecheck` to see the client still builds (the generated client is not committed).

- [x] **Step 5: Commit**

```bash
git add crates/overlord/src/api crates/overlord/tests/it openapi.json
git commit -m "feat(api): publish, list, frame and end artifacts"
```

---

### Task 12: The proxy

**Files:**
- Modify: `Cargo.toml` (reqwest gains `stream`), `Cargo.lock`, `crates/overlord/src/api/mod.rs` (`serve_app` merges the proxy), `crates/overlord/src/lavish/mod.rs` (`pub mod proxy;`), `crates/overlord/tests/it/lavish_support/mod.rs` (two helpers)
- Create: `crates/overlord/src/lavish/proxy.rs`, `crates/overlord/tests/it/lavish_proxy.rs`
- Modify: `crates/overlord/tests/it/main.rs` (`mod lavish_proxy;`)

**Interfaces:**
- Consumes: `Capabilities::lookup`, `adapter::{route_of, Route, query_key, rewrite_index, security_headers}`, `Lavish::{ensure, http}`, `ApiDeps.web_dist`.
- Produces: `lavish::proxy::router(deps: Shared) -> Router` (state applied) serving `GET|HEAD /lavish/v/{cap}/{*rest}`: unknown or expired capability, a path `route_of` refuses, another method → 404 with no body; lavish not startable → 503, a lavish call that fails → 502, never retried (the viewer frames again; only `publish`, `frame` and `end` retry once on `adapter::gone`); a 200 `index.html` without lavish's tag → 502 and a `tracing::warn!` naming the failed adapter check. `serve_app` mounts it beside `/healthz` and before the SPA fallback, outside `/api` and its gate.
- Test helpers in `lavish_support`: `lavish_deps(fixture: &Fixture, spawner: Arc<FakeSpawner>) -> ApiDeps` (web app at `ORIGIN`, a lavish over the fake with quick timing) and `ticket_tree(fixture: &Fixture) -> tempfile::TempDir` (Ann's open ticket `t1` with that worktree).

- [x] **Step 1: Write the helpers and the failing tests.**

Add to `lavish_support/mod.rs`:

```rust
use crate::api_support::{Fixture, KEY as WORKSPACE, T0};
use overlord::api::ApiDeps;
use overlord::lavish::runtime::{Lavish, Timing};
use overlord::store::tickets::{NewTicket, add};
use overlord_core::FixedClock;

pub fn quick() -> Timing {
    Timing {
        ready_within: std::time::Duration::from_millis(600),
        ready_poll: std::time::Duration::from_millis(20),
        term_after: std::time::Duration::from_millis(150),
        kill_after: std::time::Duration::from_millis(400),
    }
}

/// The API's deps over `fixture` with the web app at its origin and a lavish started through `spawner`.
pub fn lavish_deps(fixture: &Fixture, spawner: Arc<FakeSpawner>) -> ApiDeps {
    let env = lavish_root(&fixture.world);
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web(true));
    deps.lavish = Arc::new(Lavish::with(&env, Arc::new(FixedClock::new(T0)), node_exec(), spawner, quick()));
    deps
}

/// A worktree (canonical) that Ann's open ticket `t1` holds.
pub fn ticket_tree(fixture: &Fixture) -> tempfile::TempDir {
    let tree = tempfile::tempdir().unwrap();
    let path = std::fs::canonicalize(tree.path()).unwrap();
    add(
        &fixture.open_db(),
        WORKSPACE,
        &NewTicket { slug: "t1", title: "Billing", session: Some("Ann"), worktree: Some(path.to_str().unwrap()), ..NewTicket::default() },
        T0,
    )
    .unwrap();
    tree
}
```

`crates/overlord/tests/it/lavish_proxy.rs`:

```rust
//! The proxy: what a sandboxed frame may fetch under its capability, what lavish is sent, what comes back.

use crate::api_support;
use crate::lavish_support;

use std::net::SocketAddr;
use std::sync::Arc;

use api_support::{Fixture, KEY, ORIGIN, T0, app};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use lavish_support::{FakeSpawner, Mode, lavish_deps, ticket_tree};
use overlord::api::ApiDeps;
use overlord::api::auth::sessions::{create_session, revoke_all};
use overlord::lavish::runtime::Lavish;
use overlord::lavish::service::{self, Author, Scheme};
use tower::ServiceExt as _;

struct Rig {
    fixture: Fixture,
    spawner: Arc<FakeSpawner>,
    lavish: Arc<Lavish>,
    app: Router,
    /// The frame's path, and the capability and key inside it.
    src: String,
    cap: String,
    dist: tempfile::TempDir,
    _tree: tempfile::TempDir,
}

async fn rig(with_dist: bool) -> Rig {
    let fixture = Fixture::new();
    let spawner = FakeSpawner::new(Mode::Healthy);
    let tree = ticket_tree(&fixture);
    let dist = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dist.path().join("artifact-kit")).unwrap();
    std::fs::write(dist.path().join("artifact-kit/theme.css"), ":root{--x:1}").unwrap();
    std::fs::write(dist.path().join("artifact-kit/bridge.js"), "// bridge").unwrap();
    let mut deps = lavish_deps(&fixture, spawner.clone());
    if with_dist {
        deps.web_dist = Some(dist.path().to_owned());
    }
    let lavish = deps.lavish.clone();
    let file = tree.path().join(".lavish/billing/index.html");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "<html><head><title>Billing options</title></head><body>x</body></html>").unwrap();
    let published = service::publish(&deps, &Author { workspace: KEY.into(), session: "Ann".into() }, file.to_str().unwrap()).await.unwrap();
    let (_cookie, web) = create_session(&fixture.open_db(), "loup", T0).unwrap();
    let framed = service::frame(&deps, KEY, &published.id, Scheme::Dark, &web.id).await.unwrap();
    let cap = framed.src["/lavish/v/".len()..].split('/').next().unwrap().to_owned();
    Rig { fixture, spawner, lavish, app: app(deps), src: framed.src, cap, dist, _tree: tree }
}

async fn get(app: &Router, path: &str, extra: &[(&str, &str)]) -> (StatusCode, HeaderMap, String) {
    let mut req = Request::builder().method(Method::GET).uri(path);
    for (name, value) in extra {
        req = req.header(*name, *value);
    }
    let mut req = req.body(Body::empty()).unwrap();
    req.extensions_mut().insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 50_000))));
    let res = app.clone().oneshot(req).await.unwrap();
    let (status, headers) = (res.status(), res.headers().clone());
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX).await.unwrap();
    (status, headers, String::from_utf8_lossy(&bytes).into_owned())
}

#[tokio::test]
async fn the_page_loads_through_the_proxy_rewritten_and_lavish_is_sent_nothing_of_the_browsers() {
    let rig = rig(true).await;
    let browser = [
        ("cookie", "overlord_sid=secret"),
        ("authorization", "Bearer t0k"),
        ("origin", ORIGIN),
        ("referer", "http://workspace.test/sessions/Ann"),
    ];
    let (status, headers, body) = get(&rig.app, &rig.src, &browser).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let cap = &rig.cap;
    assert!(body.contains(&format!("<script src=\"/lavish/v/{cap}/sdk.js?key=fakekey&artifact_revision=1&artifact_load_token=tok1\"></script>")), "{body}");
    assert!(body.contains(&format!("<link rel=\"stylesheet\" href=\"/lavish/v/{cap}/_overlord/theme.css\"><script src=\"/lavish/v/{cap}/_overlord/bridge.js\"></script>")));
    assert!(!body.contains("src=\"/sdk.js"));
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
    assert_eq!(
        header("content-security-policy").as_deref(),
        Some("sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads; frame-ancestors 'self'")
    );
    assert_eq!(header("referrer-policy").as_deref(), Some("no-referrer"));
    assert_eq!(header("cache-control").as_deref(), Some("no-store"));
    assert_eq!(header("x-content-type-options").as_deref(), Some("nosniff"));
    assert_eq!(header("set-cookie"), None, "lavish's cookie is dropped");
    assert_eq!(header("content-type").as_deref(), Some("text/html; charset=utf-8"));
    let seen = rig.spawner.seen.lock().unwrap();
    let asked = seen.iter().rev().find(|s| s.path == "/artifact/fakekey/index.html").unwrap();
    let port = rig.lavish.running().unwrap().port;
    assert_eq!(asked.header("host"), Some(format!("127.0.0.1:{port}").as_str()));
    assert_eq!(asked.query, "artifact_load_token=tok1&artifact_revision=1&overlord_scheme=dark");
    for name in ["cookie", "authorization", "origin", "referer"] {
        assert_eq!(asked.header(name), None, "{name} reached lavish");
    }
}

#[tokio::test]
async fn assets_and_the_sdk_stream_through_and_nothing_else_of_lavish_is_reachable() {
    let rig = rig(true).await;
    let cap = &rig.cap;
    let (status, headers, body) = get(&rig.app, &format!("/lavish/v/{cap}/artifact/fakekey/pic.svg"), &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers.get("content-type").unwrap(), "image/svg+xml");
    assert!(body.starts_with("<svg"));
    assert!(headers.get("content-security-policy").unwrap().to_str().unwrap().ends_with("; frame-ancestors 'self'"));
    let (status, headers, body) = get(&rig.app, &format!("/lavish/v/{cap}/sdk.js?key=fakekey&artifact_revision=1&artifact_load_token=tok1"), &[]).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "// sdk"));
    assert!(headers.get("content-security-policy").unwrap().to_str().unwrap().starts_with("sandbox "));
    for path in [
        format!("/lavish/v/{cap}/sdk.js?key=otherkey"),
        format!("/lavish/v/{cap}/sdk.js"),
        format!("/lavish/v/{cap}/artifact/otherkey/index.html"),
        format!("/lavish/v/{cap}/artifact/fakekey/%2e%2e/%2e%2e/etc/passwd"),
        format!("/lavish/v/{cap}/whiteboard-frame"),
        format!("/lavish/v/{cap}/api/sessions"),
        format!("/lavish/v/{cap}/_overlord/fonts/a.woff2"),
        "/lavish/v/not-a-capability/artifact/fakekey/index.html".to_owned(),
    ] {
        let (status, _, body) = get(&rig.app, &path, &[]).await;
        assert_eq!((status, body.as_str()), (StatusCode::NOT_FOUND, ""), "{path}");
    }
    let seen = rig.spawner.seen.lock().unwrap();
    assert!(seen.iter().all(|s| s.path != "/whiteboard-frame" && !s.path.contains("passwd")));
    drop(seen);
    let post = rig
        .app
        .clone()
        .oneshot(Request::builder().method(Method::POST).uri(format!("/lavish/v/{cap}/sdk.js?key=fakekey")).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(post.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_capability_ends_after_twelve_hours_and_with_the_web_session_it_was_minted_for() {
    let rig = rig(true).await;
    let (status, ..) = get(&rig.app, &rig.src, &[]).await;
    assert_eq!(status, StatusCode::OK);
    // The same lavish, a clock thirteen hours on.
    let mut late: ApiDeps = rig.fixture.deps_at(T0 + 13.0 * 3600.0);
    late.lavish = rig.lavish.clone();
    let (status, _, body) = get(&app(late), &rig.src, &[]).await;
    assert_eq!((status, body.as_str()), (StatusCode::NOT_FOUND, ""));
    revoke_all(&rig.fixture.open_db(), "loup").unwrap();
    let (status, ..) = get(&rig.app, &rig.src, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_overlord_kit_comes_from_the_web_build_with_cors_for_the_fonts() {
    let rig = rig(true).await;
    let cap = &rig.cap;
    let (status, headers, body) = get(&rig.app, &format!("/lavish/v/{cap}/_overlord/theme.css"), &[]).await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, ":root{--x:1}"));
    assert_eq!(headers.get("access-control-allow-origin").unwrap(), "*");
    assert!(headers.get("content-type").unwrap().to_str().unwrap().starts_with("text/css"));
    assert_eq!(headers.get("cache-control").unwrap(), "no-store");
    let (status, ..) = get(&rig.app, &format!("/lavish/v/{cap}/_overlord/missing.css"), &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(rig.dist.path().join("artifact-kit/bridge.js").exists());
    let bare = rig_without_dist().await;
    let (status, ..) = get(&bare.app, &format!("/lavish/v/{}/_overlord/theme.css", bare.cap), &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no web bundle, no kit");
}

async fn rig_without_dist() -> Rig {
    rig(false).await
}

#[tokio::test]
async fn a_page_without_lavishs_tag_is_a_502_and_a_stopped_lavish_starts_again_for_the_browser() {
    let rig = rig(true).await;
    *rig.spawner.page.lock().unwrap() = "<html><body>plain</body></html>".to_owned();
    let (status, ..) = get(&rig.app, &rig.src, &[]).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    rig.spawner.stop_all();
    for _ in 0..100 {
        if rig.lavish.running().is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let starts = rig.spawner.starts();
    let (status, ..) = get(&rig.app, &format!("/lavish/v/{}/artifact/fakekey/pic.svg", rig.cap), &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(rig.spawner.starts(), starts + 1);
}
```

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord --test it lavish_proxy`
Expected: compile errors / 404s (nothing is mounted).

- [x] **Step 3: Implement.**

`Cargo.toml` (workspace): `reqwest = { version = "0.13", default-features = false, features = ["json", "rustls", "stream"] }`. Run `cargo build --locked -p overlord`; if cargo asks to update the lock, run `cargo build -p overlord` once and commit the `Cargo.lock` diff, which must only add dependency edges of crates already locked (reqwest's `stream` pulls `tokio-util` and `futures-util`).

`crates/overlord/src/lavish/proxy.rs`:

```rust
//! `GET /lavish/v/{cap}/{*rest}`: the artifact's content for a sandboxed frame. The frame's document has an opaque origin
//! and sends no cookie, so a capability in the path is its authority (`capability`); the route sits on the root router,
//! outside `/api` and its gate. What is forwarded to lavish is the path the adapter allows and the query, from this
//! process alone: nothing of the browser's request, and none of lavish's `Set-Cookie`.

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, Uri, header};
use axum::response::Response;
use axum::routing::get;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use tower_http::services::ServeDir;

use super::adapter::{self, Route};
use crate::api::Shared;

/// The largest page held whole to rewrite its SDK tag.
const MAX_PAGE: usize = 32 * 1024 * 1024;

const SEGMENT: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}');

pub fn router(deps: Shared) -> Router {
    Router::new()
        .route("/lavish/v/{cap}/{*rest}", get(serve))
        .method_not_allowed_fallback(|| async { gone() })
        .with_state(deps)
}

fn gone() -> Response {
    status(StatusCode::NOT_FOUND)
}

fn status(code: StatusCode) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = code;
    response
}

fn apply(response: &mut Response, headers: Vec<(&'static str, String)>) {
    for (name, value) in headers {
        if let Ok(value) = HeaderValue::from_str(&value) {
            response.headers_mut().insert(HeaderName::from_static(name), value);
        }
    }
}

async fn serve(
    State(deps): State<Shared>,
    Path((cap, rest)): Path<(String, String)>,
    uri: Uri,
) -> Response {
    let grant = {
        let db = deps.db();
        deps.lavish.capabilities.lookup(&cap, deps.now(), &db)
    };
    let Some(grant) = grant else {
        return gone();
    };
    let target = match adapter::route_of(&rest, &grant.key) {
        Some(Route::Kit(file)) => return kit(&deps, file).await,
        Some(Route::Sdk) if adapter::query_key(uri.query()).as_deref() == Some(grant.key.as_str()) => {
            "sdk.js".to_owned()
        }
        Some(Route::Page) => format!("artifact/{}/index.html", grant.key),
        Some(Route::Asset(tail)) => {
            let tail: Vec<String> = tail
                .split('/')
                .map(|part| utf8_percent_encode(part, SEGMENT).to_string())
                .collect();
            format!("artifact/{}/{}", grant.key, tail.join("/"))
        }
        Some(Route::Sdk) | None => return gone(),
    };
    let page = matches!(adapter::route_of(&rest, &grant.key), Some(Route::Page));
    forward(&deps, &cap, &target, uri.query(), page).await
}

async fn forward(deps: &Shared, cap: &str, target: &str, query: Option<&str>, page: bool) -> Response {
    let endpoint = match deps.lavish.ensure().await {
        Ok(endpoint) => endpoint,
        Err(e) => {
            tracing::info!("lavish: proxy: {}", e.message());
            return status(StatusCode::SERVICE_UNAVAILABLE);
        }
    };
    let url = match query {
        Some(query) => format!("{}/{target}?{query}", endpoint.origin()),
        None => format!("{}/{target}", endpoint.origin()),
    };
    let reply = match deps.lavish.http().get(&url).send().await {
        Ok(reply) => reply,
        Err(e) => {
            tracing::info!("lavish: proxy: {e}");
            return status(StatusCode::BAD_GATEWAY);
        }
    };
    let code = reply.status();
    let header_of = |name: &str| {
        reply
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let csp = header_of("content-security-policy");
    let (content_type, disposition, length) = (
        header_of("content-type"),
        header_of("content-disposition"),
        header_of("content-length"),
    );
    let rewrite = page && code == StatusCode::OK;
    let body = if rewrite {
        let bytes = match reply.bytes().await {
            Ok(bytes) if bytes.len() <= MAX_PAGE => bytes,
            _ => return status(StatusCode::BAD_GATEWAY),
        };
        let Ok(html) = String::from_utf8(bytes.to_vec()) else {
            tracing::warn!("lavish: proxy: adapter check failed: the page is not UTF-8");
            return status(StatusCode::BAD_GATEWAY);
        };
        match adapter::rewrite_index(&html, cap) {
            Ok(page) => Body::from(page),
            Err(why) => {
                tracing::warn!("lavish: proxy: {why}");
                return status(StatusCode::BAD_GATEWAY);
            }
        }
    } else {
        Body::from_stream(reply.bytes_stream())
    };
    let mut response = Response::new(body);
    *response.status_mut() = code;
    let carried = [
        (header::CONTENT_TYPE, content_type),
        (header::CONTENT_DISPOSITION, disposition),
        // A rewritten page has its own length; a streamed answer keeps lavish's.
        (header::CONTENT_LENGTH, if rewrite { None } else { length }),
    ];
    for (name, value) in carried {
        if let Some(value) = value.and_then(|v| HeaderValue::from_str(&v).ok()) {
            response.headers_mut().insert(name, value);
        }
    }
    apply(&mut response, adapter::security_headers(csp.as_deref(), false));
    response
}

/// `_overlord/<file>`: the Overlord kit (theme, bridge, fonts) from the web build's `artifact-kit/`.
async fn kit(deps: &Shared, file: &str) -> Response {
    let Some(dist) = deps.web_dist.as_deref() else {
        return gone();
    };
    let Ok(request) = axum::http::Request::builder()
        .uri(format!("/{file}"))
        .body(Body::empty())
    else {
        return gone();
    };
    let Ok(served) = ServeDir::new(dist.join("artifact-kit")).try_call(request).await else {
        return gone();
    };
    if served.status() != StatusCode::OK {
        return gone();
    }
    let mut response = served.map(Body::new);
    apply(&mut response, adapter::security_headers(None, true));
    response
}
```

`crates/overlord/src/api/mod.rs`, in `serve_app`:

```rust
    Router::new()
        .route("/healthz", health)
        .merge(router(Arc::clone(&deps)))
        .merge(crate::lavish::proxy::router(Arc::clone(&deps)))
        .fallback(move |req: Request| async move { static_files::serve(&deps, req).await })
```

and the module doc's first paragraph gains "…plus what lives outside `/api`: `/healthz`, the lavish proxy (`/lavish/v/`) and the SPA bundle".

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord --test it lavish_proxy api_static api_server` and `cargo clippy --locked -p overlord --all-targets -- -D warnings`
Expected: PASS. (`api_static` still serves the SPA for any other path.)

- [x] **Step 5: Commit**

```bash
git add Cargo.toml Cargo.lock crates/overlord
git commit -m "feat(lavish): the capability-guarded content proxy"
```

---

### Task 13: `overlord lavish <file>` and `overlord lavish end <file>`

**Files:**
- Modify: `crates/overlord/src/client.rs` (`api_request`, the `lavish` dispatch in `main`), `crates/overlord/src/cli/mod.rs` (`pub mod lavish;`)
- Create: `crates/overlord/src/cli/lavish.rs`, `crates/overlord/tests/it/lavish_cli.rs`
- Modify: `crates/overlord/tests/it/main.rs` (`mod lavish_cli;`)

**Interfaces:**
- Consumes: `service`/routes of Tasks 10-11 over HTTP, `client::endpoint`.
- Produces: `client::api_request(env: &Env, method: &str, path: &str, body: Option<&Value>, timeout: Duration) -> Result<(u16, Value), Error>` (one request to overlordd's API as the client's own token proves it; its status and JSON body, `Value::Null` when the body is none); `cli::lavish::{Invocation, parse, run, FEEDBACK_NOTE}`:
  - `pub enum Invocation { Publish { file: String }, End { file: String } }`
  - `pub fn parse(args: &[String]) -> Result<Invocation, String>` over the words after `lavish` (`--no-open`, `--no-gate`, `--reopen` accepted and ignored; the wrapper PR extends this function with the other subcommands)
  - `pub fn run(env: &Env, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32` (0 done, 1 refused, 2 usage)
  - `pub const FEEDBACK_NOTE: &str`, with `{id}` for the artifact's id.
- `overlord lavish …` is dispatched by `client::main` before the verb registry resolves anything: it is not a leaf of the tree, so it has no access class, no MCP tool and nothing in the guard's table.

- [x] **Step 1: Write the failing tests** — `crates/overlord/tests/it/lavish_cli.rs`:

```rust
//! `overlord lavish`: its words, its output, and that it is nothing the verb tree, the MCP tools or the guard know.

use crate::api_support;
use crate::lavish_support;

use api_support::{Fixture, KEY, T0, app, serve_loopback};
use lavish_support::{FakeSpawner, Mode, lavish_deps, ticket_tree};
use overlord::cli::access::access_of;
use overlord::cli::lavish::{Invocation, parse, run};
use overlord::cli::tools::{Role, tool_for};
use overlord::store::tokens::{mint_loup_token, mint_session_token};
use overlord_core::Env;

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

#[test]
fn the_words_are_a_file_with_ignored_flags_or_end_and_a_file() {
    assert_eq!(parse(&words(&["a.html"])), Ok(Invocation::Publish { file: "a.html".into() }));
    assert_eq!(
        parse(&words(&["--no-open", "a.html", "--no-gate", "--reopen"])),
        Ok(Invocation::Publish { file: "a.html".into() })
    );
    assert_eq!(parse(&words(&["end", "a.html"])), Ok(Invocation::End { file: "a.html".into() }));
    for bad in [&[][..], &["--bogus", "a.html"], &["end"], &["end", "a.html", "b.html"], &["a.html", "b.html"], &["--no-open"]] {
        assert!(parse(&words(bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn it_is_no_verb_no_tool_and_nothing_the_guard_refuses() {
    assert_eq!(access_of("lavish"), None);
    assert_eq!(access_of("lavish end"), None);
    for role in Role::ALL {
        assert_eq!(tool_for(role, &words(&["lavish"])), None);
        assert_eq!(tool_for(role, &words(&["lavish", "end"])), None);
    }
}

struct Rig {
    env: Env,
    tree: tempfile::TempDir,
    _fixture: Fixture,
}

async fn rig(token_of: &str) -> Rig {
    let fixture = Fixture::new();
    let tree = ticket_tree(&fixture);
    let deps = lavish_deps(&fixture, FakeSpawner::new(Mode::Healthy));
    let url = serve_loopback(app(deps)).await;
    let db = fixture.open_db();
    let token = if token_of == "loup" {
        mint_loup_token(&db, "laptop", T0).unwrap()
    } else {
        mint_session_token(&db, KEY, token_of, T0).unwrap()
    };
    let env = fixture.env.clone().with("OVERLORD_URL", url).with("OVERLORD_TOKEN", token.clone());
    Rig { env, tree, _fixture: fixture }
}

async fn lavish(env: &Env, args: &[&str]) -> (i32, String, String) {
    let (env, args) = (env.clone(), words(args));
    tokio::task::spawn_blocking(move || {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&env, &args, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    })
    .await
    .unwrap()
}

fn page(rig: &Rig) -> String {
    let path = rig.tree.path().join(".lavish/billing/index.html");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "<html><head><title>Billing options</title></head><body>x</body></html>").unwrap();
    path.to_string_lossy().into_owned()
}

#[tokio::test(flavor = "multi_thread")]
async fn publishing_prints_the_id_the_link_and_where_the_feedback_arrives_then_end_ends_it() {
    let rig = rig("Ann").await;
    let file = page(&rig);
    let (code, out, err) = lavish(&rig.env, &[&file, "--no-open"]).await;
    assert_eq!((code, err.as_str()), (0, ""), "{out}");
    let id = out.lines().next().unwrap().strip_prefix("artifact ").unwrap().split(':').next().unwrap().to_owned();
    assert!(id.starts_with("art-"), "{out}");
    // The link is the web app's (`lavish_deps` puts it at `ORIGIN`), never the API's loopback address.
    assert!(
        out.starts_with(&format!(
            "artifact {id}: Billing options\nlink: http://workspace.test/sessions/Ann?artifact={id}\n\n"
        )),
        "{out}"
    );
    assert!(out.contains(&format!("each part headed `[cite · artifact {id} · …]`")), "{out}");
    assert!(out.contains("Do not run `lavish-axi poll` or `reply`"), "{out}");
    let (code, out, _) = lavish(&rig.env, &["end", &file]).await;
    assert_eq!(code, 0, "{out}");
    assert_eq!(out, format!("ended {id}: Billing options\n"));
    // Nothing open for the file now.
    let (code, _, err) = lavish(&rig.env, &["end", &file]).await;
    assert_eq!(code, 1);
    assert!(err.contains("no open artifact"), "{err}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refusal_is_one_line_on_stderr_exit_1_and_a_usage_error_exit_2() {
    let rig = rig("loup").await;
    let file = page(&rig);
    let (code, out, err) = lavish(&rig.env, &[&file]).await;
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.starts_with("overlord lavish: only a session publishes"), "{err}");
    let (code, _, err) = lavish(&rig.env, &["missing.html"]).await;
    assert_eq!(code, 1);
    assert!(err.contains("missing.html"), "{err}");
    for args in [&[][..], &["--bogus"], &["end"]] {
        let (code, out, err) = lavish(&rig.env, args).await;
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}");
        assert!(err.contains("usage: overlord lavish <html-file>"), "{err}");
    }
}

#[test]
fn the_binary_runs_it_before_the_verb_registry_and_a_usage_error_needs_no_overlordd() {
    let ran = std::process::Command::new(env!("CARGO_BIN_EXE_overlord"))
        .arg("lavish")
        .env_clear()
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&ran.stderr).contains("usage: overlord lavish"));
}
```


- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord --test it lavish_cli`
Expected: compile errors (`overlord::cli::lavish`).

- [x] **Step 3: Implement.**

`crates/overlord/src/client.rs`, after `run_remote`:

```rust
/// One request to overlordd's API as the client's own token proves it (`OVERLORD_URL`, `OVERLORD_TOKEN`, else the client
/// file): its status and JSON body (`Value::Null` when the body is not JSON). For commands that are not verbs. Its
/// runtime runs on a thread of its own, as [`call`]'s does.
pub fn api_request(
    env: &Env,
    method: &str,
    path: &str,
    body: Option<&Value>,
    timeout: Duration,
) -> Result<(u16, Value), Error> {
    let endpoint = endpoint(env)?;
    let url = format!("{}{path}", endpoint.url.trim_end_matches('/'));
    let auth = format!("Bearer {}", endpoint.token);
    let headers = [
        ("authorization", auth.as_str()),
        ("content-type", "application/json"),
    ];
    let client = overlord_core::http::HttpClient::new(env)?;
    let text = body.map(Value::to_string);
    let reply = std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?
                    .block_on(client.raw(method, &url, &headers, text.clone(), Some(timeout)))
                    .map_err(|e| {
                        Error::refused(format!("overlordd unreachable at {}: {e}", endpoint.url))
                    })
            })
            .join()
            .unwrap_or_else(|_| Err(Error::internal("the request thread panicked")))
    })?;
    Ok((reply.status, serde_json::from_str(&reply.body).unwrap_or(Value::Null)))
}
```

In `client::main`, right after `let width = …;`:

```rust
    // `overlord lavish` is a plain command, not a leaf of the verb tree: it has no access class, no MCP tool and
    // nothing in the guard's table, and runs here with the client's own token.
    if argv.first().map(String::as_str) == Some("lavish") {
        return crate::cli::lavish::run(env, argv.get(1..).unwrap_or_default(), &mut out, &mut err);
    }
```

`crates/overlord/src/cli/lavish.rs`:

```rust
//! `overlord lavish <html-file>` and `overlord lavish end <html-file>`: publish an HTML artifact to Overlord, and end it.
//! A plain command (`client::main` runs it before the verb registry looks at argv), not a verb of the tree: it is no MCP
//! tool, and the guard, which refuses in the shell the verbs a session has as tools, does not know it. It speaks to
//! overlordd's `/api/artifacts` as the client's own token proves it, and opens no state of its own.

use std::io::Write;
use std::time::Duration;

use overlord_core::{Env, Error};
use serde_json::{Value, json};

use crate::client::api_request;

/// What publishing prints after the id and the link, in place of lavish's polling instructions. `{id}` is the artifact's.
pub const FEEDBACK_NOTE: &str = "The user's feedback arrives as messages in your chat, each part headed `[cite · artifact {id} · …]`. Do not run `lavish-axi poll` or `reply`: answer in your chat, and edit the file to change the artifact; the viewer reloads by itself.";

const USAGE: &str = "usage: overlord lavish <html-file> [--no-open] [--no-gate] [--reopen]\n       overlord lavish end <html-file>";

/// A publish may start lavish up: a generous bound.
const TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    Publish { file: String },
    End { file: String },
}

/// The words after `lavish`. `--no-open`, `--no-gate` and `--reopen` are lavish's own flags: accepted, and nothing here
/// opens a browser, gates or refuses a reopen.
pub fn parse(args: &[String]) -> Result<Invocation, String> {
    if args.first().map(String::as_str) == Some("end") {
        return match args {
            [_, file] if !file.starts_with('-') => Ok(Invocation::End { file: file.clone() }),
            _ => Err("end takes one HTML file".to_owned()),
        };
    }
    let mut file: Option<&String> = None;
    for arg in args {
        match arg.as_str() {
            "--no-open" | "--no-gate" | "--reopen" => {}
            flag if flag.starts_with('-') => return Err(format!("unknown option {flag}")),
            _ => {
                if file.replace(arg).is_some() {
                    return Err("one HTML file at a time".to_owned());
                }
            }
        }
    }
    file.map(|file| Invocation::Publish { file: file.clone() })
        .ok_or_else(|| "no HTML file".to_owned())
}

/// `overlord lavish <args>`: its exit code (0 done, 1 refused, 2 usage).
pub fn run(env: &Env, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let invocation = match parse(args) {
        Ok(invocation) => invocation,
        Err(why) => {
            let _ = writeln!(err, "overlord lavish: {why}\n{USAGE}");
            return 2;
        }
    };
    let ran = match invocation {
        Invocation::Publish { file } => publish(env, &file),
        Invocation::End { file } => end(env, &file),
    };
    match ran {
        Ok(text) => {
            let _ = out.write_all(text.as_bytes());
            let _ = out.flush();
            0
        }
        Err(e) => {
            let _ = writeln!(err, "overlord lavish: {}", e.message());
            1
        }
    }
}

fn absolute(file: &str) -> Result<String, Error> {
    std::fs::canonicalize(file)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|e| Error::refused(format!("{file}: {e}")))
}

fn checked(status: u16, body: &Value) -> Result<(), Error> {
    if (200..300).contains(&status) {
        return Ok(());
    }
    Err(Error::refused(
        body["error"]
            .as_str()
            .map_or_else(|| format!("overlordd answered {status}"), str::to_owned),
    ))
}

fn publish(env: &Env, file: &str) -> Result<String, Error> {
    let file = absolute(file)?;
    let (status, body) = api_request(env, "POST", "/api/artifacts", Some(&json!({ "file": file })), TIMEOUT)?;
    checked(status, &body)?;
    let (id, title, url) = (
        body["id"].as_str().unwrap_or_default(),
        body["title"].as_str().unwrap_or_default(),
        body["url"].as_str().unwrap_or_default(),
    );
    Ok(format!(
        "artifact {id}: {title}\nlink: {url}\n\n{}\n",
        FEEDBACK_NOTE.replace("{id}", id)
    ))
}

fn end(env: &Env, file: &str) -> Result<String, Error> {
    let file = absolute(file)?;
    let (status, body) = api_request(env, "GET", "/api/artifacts", None, TIMEOUT)?;
    checked(status, &body)?;
    let found = body
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["file"] == file.as_str() && a["state"] == "open")
        .ok_or_else(|| Error::refused(format!("no open artifact for {file}")))?;
    let id = found["id"].as_str().unwrap_or_default();
    let (status, ended) = api_request(env, "POST", &format!("/api/artifacts/{id}/end"), None, TIMEOUT)?;
    checked(status, &ended)?;
    Ok(format!("ended {id}: {}\n", ended["title"].as_str().unwrap_or_default()))
}
```

`cli/mod.rs`: `pub mod lavish;` (after `jobs`).

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord --test it lavish_cli remote_client guard_check` and `cargo nextest run --locked -p overlord cli::`
Expected: PASS (`remote_client`'s "every leaf builds and sends its request without opening any state" is unaffected: `lavish` is no leaf).

- [x] **Step 5: Commit**

```bash
git add crates/overlord
git commit -m "feat(cli): overlord lavish publishes and ends artifacts"
```

---

### Task 14: The whole PR green, and the docs that moved

**Files:**
- Modify: `README.md` ("Requirements" only if Task 4 left a stale sentence), nothing else.

**Interfaces:** none new.

- [ ] **Step 1: Run the gates**

```bash
just check
RS_TEST_BUDGET=180 just test
just web-gate
```

Expected: all green. `just web-gate` proves the regenerated client still type-checks against the new operations (`just web-gen` ran in Task 11).

- [ ] **Step 2: A real smoke of the install and the contract** (not part of the gate; run once by hand, report what it printed):

```bash
export SCRATCH=$(mktemp -d)
OVERLORD_ROOT=$SCRATCH target/debug/overlord doctor --host --fix --tool node
OVERLORD_ROOT=$SCRATCH target/debug/overlord doctor --host --fix --tool lavish-axi
OVERLORD_ROOT=$SCRATCH target/debug/overlord doctor --host | grep -E "lavish-axi|^lavish:"
scripts/lavish-record.sh "$SCRATCH/bin/lavish-axi" && git status --short crates/overlord/tests/fixtures
```

Expected: `fixed: lavish-axi 0.1.100 installed in …/tools/lavish-axi-0.1.100`, a `lavish-axi … ok` row, `lavish: stopped (starts on demand)`, and a recorder run that leaves the fixtures byte-identical (no `git status` output).

- [ ] **Step 3: Commit anything the smoke changed** (it should change nothing); otherwise no commit.

---

## Spec corrections

Each is where the code or lavish needed something the spec did not say; the plan follows the code.

1. **§1/§2 "new table in `schema.sql`, with a migration".** `schema.sql` is the frozen TS baseline (step 1, compared with `crates/overlord-testkit/goldens/schema-v103.json` by `crates/overlord-db/tests/schema.rs`); every later table is a numbered migration plus a `DEVIATIONS` row (`crates/overlord-db/src/migrations.rs:2-16`). The table is migration 39.
2. **§1 "`<root>/bin/npm ci`" and "every lavish process runs as `<root>/bin/node …`".** On the user's Mac node and npm 26.13.1 are Homebrew's (`which node` → `/opt/homebrew/bin/node`) and `~/.local/share/overlord/bin` holds `bun fd jq overlord rg` only. Node and npm are found by `doctor::host::find_program` (the runtime's `bin/`, then `PATH`, as `doctor --host` finds a pinned binary), and the child's `PATH` starts with node's folder.
3. **§1 row.** `doctor --host` can only read the row's version with `probe=lavish-axi check=node {path} --version` added; `pins.lock`'s header documents a `{path}` fill that no code implemented (`tool_pins.rs`, `Pin::filled` replaces `{version}` only): Task 2 implements it. The doctor's `checked` filter excluded `Kind::Npm` (`doctor/host.rs:97-105`).
4. **§2 Publish "takes the session and ticket from the bearer".** A session's client token is `Principal::Child`, which the gate lets run only `POST /api/verb`, `/api/mcp` and the allowlisted GETs (`api/gate.rs:87-116`, `api/session_reads.rs`). The gate gets an explicit allowance for publish, list-own and end-own (`artifacts::child_may`, Task 11); the handlers check ownership.
5. **§1 "`overlord doctor` (daemon part) gains a `lavish:` line".** `doctor --host` is `Access::Local` and runs outside overlordd (`cli/access.rs`), so it cannot ask the daemon. `Lavish` keeps `<state>/lavish/runtime.json`; the line reads it (`status::line`), after the `skills:` line.
6. **§2 View step 2 (the handshake).** Verified against 0.1.100: `chrome-loads/begin` needs `Origin` = lavish's own origin (403 otherwise); `artifact-loads/begin` takes a strictly non-decreasing `request_sequence` (409 `out-of-order`), a repeated `request_id` returns the previous load, and every successful begin bumps `artifact_revision` and replaces the previous `artifact_load_token`. The adapter sends the handoff's `artifact_load_sequence` + 1 and a fresh random request id; two viewers of one artifact supersede each other's page and `sdk.js` loads (assets are not token-checked); their handshakes never interleave, since each frame takes the artifact key's turn (`Lavish::handoff`) from its handoff to its load.
7. **§2 View step 1 "if lavish no longer knows the key, POST /api/sessions again".** `frame` registers the file on every call (`POST /api/sessions {file, reopen: true}` is idempotent and answers the key), so there is nothing to probe and the stored key is refreshed.
8. **§3 "a page without lavish's tag is refused with 502".** Only a 200 `index.html`: lavish's 409 "Artifact load expired" page has no tag by design and passes through.
9. **§2 End "overlordd calls lavish's `POST /api/end`".** Only when lavish is running; ending never starts it. Also verified: lavish exits about a second after the end of its last session (`shutting down: last open session ended with no live connections`) and still hands loads for an ended session after a restart (its state file keeps it). That exit is the normal one `ensure` recovers from.
10. **§2 `slug` "null for a main session".** It is the head open ticket's slug of the author's session, whatever its profile (a main session holds none), and the worktree root is that ticket's `worktree`, else the session's working directory.
11. **§6 "a plain CLI command".** `client::main` dispatches `lavish` before the registry resolves argv, so it is not a leaf and `overlord --help` does not list it (like the hidden `omp` and `daemon`).
12. **§3 note on the `_overlord/` kit.** `web/dist/artifact-kit/` is built in PR 3; this PR serves what is there and answers 404 while it is not.
13. **§1 "Three exits within 60 s of their starts are [a failure]".** Read literally, a publish then an end within a minute, three times, would lock lavish out for five minutes: lavish exits by itself (code 0) a second after its last session ends, and its idle timer runs from its start whatever it serves (`refreshIdleTimer` is only re-armed by live clients and polls, which Overlord never opens), so a server can also exit cleanly mid-review at minute 30. Only failed starts and crashes count (a non-zero code or a signal overlordd did not send); a code-0 exit never does (Task 8, `watch_exit`). A third failed start in a row also writes the `failing` status the doctor shows, as a third crash does.

## Self-review

- **Spec coverage.** §1 lockfile, row, `Kind::Npm`, host report, `Lack::Lavish`, justfile (Tasks 1-4); the module with `ensure`, ready, exit accounting, shutdown, `ApiDeps` (Tasks 7-9); the doctor `lavish:` line (Task 9); §2 store (Task 5), publish/frame/end/list (Tasks 10-11), the Brief pin (Task 10), `overlord lavish <file>` and `end` (Task 13); §3 proxy, rewrites, headers, `reqwest` `stream` (Task 12); §7 adapter (Task 6); §8 recorded contract tests of the server half (Task 6). Not here by design: the viewer, the `artifacts` change-stream topic and the mtime watch (PR 3), the other `overlord lavish` subcommands, the design block and the skill's packaging patch (PR 5), archiving and the daily clean (PR 7), `just lavish-record`/`lavish-contract` (PR 6; it wraps `scripts/lavish-record.sh`), the README bump procedure (PR 7).
- **Placeholder scan.** No TBDs; the one value filled by a command (`<SUM>`, Task 1 step 2) is produced by that step.
- **Type consistency.** `Lavish::{new, with, ensure, running, shutdown, http, capabilities, handoff, lost}`, `Endpoint::{port, origin}`, `Tools::{of, of_in, argv, server_args, env, server_env, state_dir}`, `service::{publish, frame, end, keep_pin, app_url}` with `Author`, `Published`, `Scheme`, `Framed`, `Ender`, `store::{get, live_by_file, list, publish, set_title, set_key, set_ended}` and `adapter::{open, handshake, end, shutdown, health, gone, GONE}` are spelled the same in every task that uses them.
