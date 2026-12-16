# Rust coverage counts the product code: the test-only crate and the two `main.rs` entry points (a 10-line wrapper over
# overlord::client::main, and Overlord.app's exec of its launcher script) stay out. Test code is not counted: llvm-cov
# leaves out `src/tests/`, and scripts/coverage-table.ts drops the inline `#[cfg(test)] mod tests` functions.
cov_ignore := 'crates/overlord-testkit/|crates/[^/]+/src/main\.rs$'
# The floor, in percent of lines, of each side (Rust workspace, web/src, extension/) and of all three together. The
# target is about 90%; AGENTS.md "Tests" holds the policy.
cov_floor := "85"

[private]
default:
    @just --list --justfile "{{justfile()}}"

[doc("The unit tests: the Rust workspace under nextest and llvm-cov, the omp extensions' and scripts/' bun tests; fails under the coverage floor of the Rust workspace or of extension/")]
test:
    #!/usr/bin/env bash
    set -euo pipefail
    # A test reads only the environment it builds: an agent session's own OVERLORD_* and NTFY_* never reach the suite.
    while read -r name; do unset "$name"; done < <(compgen -e | grep -E '^(OVERLORD|NTFY)_' || true)
    status=0
    cargo llvm-cov nextest --locked --workspace --no-fail-fast --no-report || status=$?
    just --justfile "{{justfile()}}" coverage-extension || status=$?
    bun test "{{justfile_directory()}}/scripts" || status=$?
    bun test "{{justfile_directory()}}/plugin-sdk" || status=$?
    python3 -m unittest discover -s "{{justfile_directory()}}/scripts/release" -p 'test_*.py' || status=$?
    if [ "$status" -ne 0 ]; then exit "$status"; fi
    just --justfile "{{justfile()}}" coverage-rust-report

[doc("Print the Rust coverage table of the last `just test` or `just coverage` run (product code, test modules left out), save its total in target/coverage/rust.json and fail under the floor; writes the HTML report to target/llvm-cov/html")]
coverage-rust-report:
    mkdir -p target/llvm-cov target/coverage
    # -v logs the llvm-cov command, whose -object arguments are the objects this report reads: CI checks each was built by this run.
    cargo llvm-cov report -v --lcov --output-path target/llvm-cov/lcov.info --ignore-filename-regex '{{cov_ignore}}' 2> target/llvm-cov/report.log || { cat target/llvm-cov/report.log >&2; exit 1; }
    cargo llvm-cov report --json --output-path target/llvm-cov/export.json --ignore-filename-regex '{{cov_ignore}}'
    cargo llvm-cov report --html --ignore-filename-regex '{{cov_ignore}}'
    bun scripts/coverage-table.ts rust target/llvm-cov/lcov.info target/llvm-cov/export.json {{cov_floor}} --save target/coverage/rust.json

[doc("The omp extensions' bun tests with coverage: their table, the total saved in target/coverage/extension.json, a non-zero exit under the floor")]
coverage-extension:
    mkdir -p target/coverage
    cd extension && bun test --coverage --coverage-reporter=lcov --coverage-reporter=text --coverage-dir=coverage
    bun scripts/coverage-table.ts extension extension/coverage/lcov.info {{cov_floor}} --save target/coverage/extension.json

[doc("The coverage of every unit suite: the Rust workspace's (HTML in target/llvm-cov/html), web's (HTML in web/coverage) and extension/'s, a table per side, then the three together; a non-zero exit when any of them is under the floor")]
coverage:
    #!/usr/bin/env bash
    set -uo pipefail
    # A test reads only the environment it builds: an agent session's own OVERLORD_* and NTFY_* never reach the suite.
    while read -r name; do unset "$name"; done < <(compgen -e | grep -E '^(OVERLORD|NTFY)_' || true)
    mkdir -p target/coverage
    status=0
    cargo llvm-cov nextest --locked --workspace --no-fail-fast --no-report || exit $?
    just --justfile "{{justfile()}}" coverage-rust-report || status=1
    (cd web && bun install --frozen-lockfile >/dev/null && bun run coverage) || status=1
    bun scripts/coverage-table.ts web web/coverage/coverage-summary.json {{cov_floor}} --save target/coverage/web.json || status=1
    just --justfile "{{justfile()}}" coverage-extension || status=1
    echo
    bun scripts/coverage-table.ts combined {{cov_floor}} target/coverage/rust.json target/coverage/web.json target/coverage/extension.json || status=1
    exit "$status"

[doc("Regenerate plugin-sdk's types and schema copies from contract/plugin/v1; `just test` fails on drift")]
plugin-sdk-gen:
    bun plugin-sdk/scripts/gen-types.ts --write

[doc("check-light, then clippy -D warnings over the whole Rust workspace")]
check: check-light
    cargo clippy --locked --workspace --all-targets -- -D warnings

# CI lints the workspace inside its test build instead (RUSTC_WORKSPACE_WRAPPER=clippy-driver, .github/workflows/pr.yml),
# so the big crate compiles once: it runs this, not `check`.
[doc("check without the workspace clippy: clippy on overlord-core and overlord-db alone, cargo fmt --check, overlord-db's test-only `unsynced` kept out of the shipped binary's graph, then biome over scripts/ and extension/, tsc over scripts/ and extension/")]
check-light:
    # overlord-core and overlord-db alone, without the `rt` feature the overlord crate turns on: they must build, and
    # lint clean, with no async runtime (overlord-guard runs on them).
    cargo clippy --locked -p overlord-core -p overlord-db --all-targets -- -D warnings
    cargo fmt --all --check
    # overlord-db's `unsynced` (test dbs without fsync) reaches test builds only: never the graph of a shipped
    # `cargo build -p overlord --bin overlord`.
    tree="$(cargo tree --locked -p overlord -e normal,features -i overlord-db)" && ! printf '%s' "$tree" | grep unsynced
    bun run check

# No pull request runs on macOS (`release / macos` is the only macOS job), so this is what catches a `#[cfg(target_os =
# "linux")]` item reached from code built on macOS before a release does.
[doc("cargo check of every workspace target for aarch64-apple-darwin on Linux: the C deps' build scripts get scripts/ci/macos-check-stub-cc.sh, since nothing links")]
check-macos:
    rustup target add aarch64-apple-darwin
    CC_aarch64_apple_darwin="$PWD/scripts/ci/macos-check-stub-cc.sh" CXX_aarch64_apple_darwin="$PWD/scripts/ci/macos-check-stub-cc.sh" AR_aarch64_apple_darwin=ar cargo check --locked --workspace --all-targets --target aarch64-apple-darwin

[doc("The leak gate CI runs on a pull request (.github/workflows/pr.yml), against the merge base of HEAD and BASE: gitleaks over the commits when it is on PATH, then scripts/synthetic-data.ts over the changed files")]
leaks base="origin/main":
    #!/usr/bin/env bash
    set -euo pipefail
    merge_base="$(git merge-base HEAD {{ quote(base) }})"
    if command -v gitleaks >/dev/null; then
      gitleaks git --no-banner --redact --config .gitleaks.toml --log-opts="$merge_base..HEAD" .
    else
      echo "leaks: gitleaks is not on PATH, only the synthetic-data check runs (CI runs both)" >&2
    fi
    git diff --name-status --no-renames -z "$merge_base" HEAD | bun scripts/synthetic-data.ts -

[doc("Write the root openapi.json the routes generate (utoipa, crates/overlord/src/api/openapi.rs); `just test` fails on drift")]
openapi:
    OVERLORD_OPENAPI_BLESS=1 cargo test --locked -p overlord --lib tests::api_openapi::committed_openapi_is_the_generated_document

[doc("Write the plugin contract's JSON Schemas (contract/plugin/v1/) the manifest and bridge types generate; `just test` fails on drift")]
plugin-schemas:
    OVERLORD_PLUGIN_SCHEMA_BLESS=1 cargo test --locked -p overlord --lib tests::plugins::the_committed

[doc("Write the node protocol's JSON Schemas (contract/node/v1/) the overlord-node-proto types generate, then its TypeScript types (packages/api/src/node/frame.gen.ts); `just test` fails on drift")]
node-schemas:
    OVERLORD_NODE_SCHEMA_BLESS=1 cargo test --locked -p overlord-node-proto --lib tests::the_committed_schemas
    bun scripts/gen-node-types.ts --write

[doc("Write the task-link notice's JSON Schema (contract/task-link/v2/notice.schema.json) TaskLinkNotice generates; `just test` fails on drift")]
task-link-schema:
    OVERLORD_TASK_LINK_SCHEMA_BLESS=1 cargo test --locked -p overlord --lib merge::link_notice::tests::the_committed_schema

[doc("Pin Vigie's OpenAPI document as crates/overlord/tests/fixtures/vigie-openapi.json, from SOURCE (a file, a URL, or by default the openapi.json of the Les-Sherpas/vigie release packaging/pins.lock pins), then hold the forwarded routes to it; refresh vigie-answers.json beside it when a route's answer changed")]
vigie-contract source="":
    #!/usr/bin/env bash
    set -euo pipefail
    dest="{{justfile_directory()}}/crates/overlord/tests/fixtures/vigie-openapi.json"
    tmp="$(mktemp)"
    trap 'rm -f "$tmp"' EXIT
    source={{ quote(source) }}
    case "$source" in
      "")
        version="$(awk '$1 == "binary" && $2 == "vigie" { print $3 }' "{{justfile_directory()}}/packaging/pins.lock")"
        [ -n "$version" ] || { echo "vigie-contract: no vigie row in packaging/pins.lock" >&2; exit 1; }
        gh release download "v$version" --repo Les-Sherpas/vigie --pattern openapi.json --output "$tmp" --clobber ;;
      http://*|https://*) curl -fsSL "$source" --output "$tmp" ;;
      *) cp "$source" "$tmp" ;;
    esac
    jq -e '.openapi and .paths and .components' "$tmp" >/dev/null || { echo "vigie-contract: $source is no OpenAPI document" >&2; exit 1; }
    jq . "$tmp" > "$dest"
    cargo nextest run --locked -p overlord --lib -E 'test(/^tests::vigie_(contract|forward|settings)::/)'

[doc("Build the release overlord binary into target/release")]
build:
    cargo build --locked --release -p overlord --bin overlord

# The mechanical half of a lavish-axi pin bump; README "Requirements" lists the other steps.
[doc("Pin lavish-axi at <version>: rewrite packaging/lavish/package.json, regenerate its lockfile with the found npm, write the version and the lockfile's sha256 into the `npm lavish-axi` row of packaging/pins.lock")]
lavish-pin version:
    bun scripts/lavish-pin.ts {{ quote(version) }}

# lavish-axi <version> (default: the pin) into <root>. The pin goes through `overlord doctor --host --fix --tool lavish-axi`,
# the installer every Overlord host runs; any other version through scripts/lavish-install.ts, from a lockfile npm
# generates now, with nothing under packaging/ touched. The doctor's exit code also reports tools that have nothing to do
# with lavish (a missing hard tool in the temporary root), so what is checked is the install itself; its report is shown
# only when that fails.
[private]
_lavish-install root version="":
    #!/usr/bin/env bash
    set -euo pipefail
    root={{ quote(root) }} version={{ quote(version) }}
    pin=$(awk '$1 == "npm" && $2 == "lavish-axi" { print $3 }' packaging/pins.lock)
    if [ -z "$version" ] || [ "$version" = "$pin" ]; then
      said=$(OVERLORD_ROOT="$root" cargo run --locked -q -p overlord --bin overlord -- doctor --host --fix --tool lavish-axi 2>&1 || true)
      [ -f "$root/tools/lavish-axi-$pin/node_modules/lavish-axi/dist/cli.mjs" ] || { echo "$said" >&2; echo "_lavish-install: lavish-axi $pin was not installed" >&2; exit 1; }
      echo "$said" | grep '^fixed: lavish-axi' || true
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

[doc("Judge a candidate lavish-axi <version> with the pin unchanged: the design lint against its packaged Tailwind and daisyUI")]
lavish-upgrade-check version:
    #!/usr/bin/env bash
    set -uo pipefail
    just={{ quote(just_executable()) }} file={{ quote(justfile()) }} version={{ quote(version) }}
    root=$(mktemp -d)
    trap 'rm -rf "$root"' EXIT
    "$just" --justfile "$file" _lavish-install "$root" "$version" || exit 1
    status=0
    echo "== lavish-upgrade-check: the design lint, against lavish-axi $version =="
    OVERLORD_ROOT="$root" "$just" --justfile "$file" lavish-lint || status=1
    if [ "$status" -eq 0 ]; then echo "lavish-upgrade-check: lavish-axi $version: ok"; else echo "lavish-upgrade-check: lavish-axi $version: FAILED (the lint's FAILED lines above)"; fi
    exit "$status"

# OVERLORD_ROOT names the install whose Tailwind and daisyUI answer the page's CDN links (default: the runtime's, else the pin
# installed into a temporary root).
[doc("The design lint: scripts/lavish-eval's good/, corpus/ and bad/ pages against the design block's rules (colours, fonts, gradients, emoji, theme, forms, whiteboard, overflow at 390, 900 and 1440 px in web's chromium); no key, no network at lint time; `--static` skips the browser")]
lavish-lint *args: web-install
    #!/usr/bin/env bash
    set -euo pipefail
    just={{ quote(just_executable()) }} file={{ quote(justfile()) }}
    (cd web && bunx playwright install chromium)
    # Without a runtime install to answer the CDN links (and none named by --lavish), the pin goes into a temporary root.
    root="${OVERLORD_ROOT:-$HOME/.local/share/overlord}"
    case " {{ args }} " in
      *" --static "* | *" --lavish "*) ;;
      *)
        if [ ! -e "$root/bin/lavish-axi" ]; then
          tmp=$(mktemp -d)
          trap 'rm -rf "$tmp"' EXIT
          "$just" --justfile "$file" _lavish-install "$tmp"
          export OVERLORD_ROOT="$tmp"
        fi
        ;;
    esac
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

[doc("The ticket title eval: a model writes the title of each request of scripts/ticket-title-eval/cases.json (`omp -p`, the `title` help as its only guidance), wrapped at the Task column's width; fails above an average of 2 lines or with a title over 3. `prompt` defaults to the shipped help; pass scripts/ticket-title-eval/baseline-prompt.txt for the old one")]
ticket-title-eval *args:
    bun scripts/ticket-title-eval/run.ts {{ args }}

[doc("The concise-reply eval: a model writes the main session's chat reply to each scenario of scripts/concise-reply-eval/fixtures.json (`omp -p`, the rendered Lead prompt as its only guidance), scored on length, shape and kept facts; fails on one reply over 110 words, a mean over 50 or under 90% acceptable. Pass `--templates scripts/concise-reply-eval/baseline` for the prompt before the eval, `--model <name>`, `--repeat <n>`")]
concise-reply-eval *args:
    bun scripts/concise-reply-eval/run.ts {{ args }}

# ── the progress calibration (docs/reports/progress-calibration/) ───────────────────────────────────────────────

# The live db is read through a copy: `cargo run --example` opens it read-write to migrate the copy, never the original.
cal_db := "target/progress-calibration/state.db"

[doc("Extract the progress calibration's table and charts from a COPY of the live state.db into docs/reports/progress-calibration/, and its real fixtures, scrubbed, into target/progress-calibration/fixtures.json (read-only on the live db)")]
progress-extract workspace="/perso/overlord":
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p target/progress-calibration
    cp "{{ env('OVERLORD_STATE_DIR', env('HOME') / '.local/state/overlord') }}/state.db" {{ quote(cal_db) }}
    cargo build --locked -q --example progress_extract --example progress_fixtures
    ./target/debug/examples/progress_extract {{ quote(cal_db) }} {{ quote(workspace) }} > target/progress-calibration/extraction.json
    ./target/debug/examples/progress_fixtures {{ quote(cal_db) }} {{ quote(workspace) }} target/progress-calibration/raw
    cp target/progress-calibration/raw/fixtures.json target/progress-calibration/fixtures.json
    bun scripts/eval-scrub.ts target/progress-calibration/fixtures.json
    bun scripts/progress-charts.ts target/progress-calibration/extraction.json docs/reports/progress-calibration target/progress-calibration/eval-before.json target/progress-calibration/eval-after.json

# The committed fixtures are a synthetic sample; `PROGRESS_FIXTURES=target/progress-calibration/fixtures.json` scores the
# real ones `progress-extract` wrote. `--offline` scores the answers recorded in the set's baseline (no model, with
# `--max-calibration <x>` as the guard); without it each fixture is one model call through Mimic (`--model mimic/…`,
# `--sample N`, `--json`).
progress_fixtures := env('PROGRESS_FIXTURES', 'docs/reports/progress-calibration/fixtures.json')

[doc("Score a progress instruction against a fixture set (PROGRESS_FIXTURES, default the committed synthetic one): `just progress-eval <template|--shipped> [--offline [--max-calibration 0.15]] [--model mimic/…] [--sample N] [--json]`")]
progress-eval *args:
    cargo build --locked -q --example progress_eval
    ./target/debug/examples/progress_eval {{ quote(progress_fixtures) }} {{ args }}

# ── the web app (web/), a static SPA generated from openapi.json ────────────────────────────────────────────────

[group('web')]
[working-directory('web')]
[doc("Install web/'s dependencies from its lockfile")]
web-install:
    bun install --frozen-lockfile

[group('web')]
[working-directory('web')]
[doc('Generate packages/api/src/client from openapi.json (dev, build, typecheck and test run it first)')]
web-gen:
    bun run gen

[group('web')]
[working-directory('web')]
[doc("web/'s and packages/'s lint, typecheck and unit tests after an install from web/'s lockfile (the workspace root), then DESIGN.md's rule one in Chromium (`web-chat-room`): what CI runs of web/ and packages/")]
web-gate: && web-chat-room
    bun install --frozen-lockfile
    bun run lint
    bun run typecheck
    bun run coverage
    bun run vigie-client-check

[group('web')]
[working-directory('web')]
[doc("DESIGN.md's rule one, measured: the static Storybook's home with everything pending, at 390×844, 360×740, 1024×768 and 1440×900 in Chromium (web/scripts/chat-room.ts); then the composer's type equals the chat's at every Reading size and face, phone and desk (web/scripts/composer-type.ts)")]
web-chat-room:
    bunx playwright install chromium
    bunx storybook build --quiet -o storybook-static
    bun scripts/chat-room.ts storybook-static
    bun scripts/composer-type.ts storybook-static

[group('web')]
[working-directory('web')]
[doc('Vite dev server on :5173, proxying /api and /lavish to `overlord daemon` on OVERLORD_API_PORT (default 7380)')]
web-dev:
    bun run dev

[group('web')]
[working-directory('web')]
[doc('Build the SPA into web/dist')]
web-build:
    bun run build

[group('web')]
[working-directory('web')]
[doc('Storybook on :6006: every component of web/src/components/ui')]
web-storybook:
    bun run storybook

[group('web')]
[working-directory('web')]
[doc('Build the static Storybook into web/storybook-static')]
web-storybook-build:
    bun run build-storybook

# ── overlord native on this Mac (packaging/macos) ───────────────────────────────────────────────────────────────────
# The runtime under ~/.local/share/overlord (OVERLORD_ROOT): GitHub Releases of Les-Sherpas/overlord only, two
# LaunchAgents in gui/$(id -u), and Overlord.app. Nothing installed reads this checkout.

[group('mac')]
[doc("Install the newest release when none is installed (--latest: even when one is), then load the LaunchAgents")]
install *args:
    #!/usr/bin/env bash
    set -euo pipefail
    # The release's signature is checked by Overlord.app's executable (`Overlord verify-release`), built here.
    cargo build --locked --release -p overlord-app
    OVERLORD_RELEASE_VERIFIER="$(cd "${CARGO_TARGET_DIR:-target}" && pwd)/release/overlord-app" \
      packaging/macos/install {{ args }}

[group('mac')]
[doc("Hand release <version> (default latest) to the upgrade job: it downloads, restarts, and rolls back on failure")]
upgrade version="latest":
    "$HOME/.local/bin/overlord" upgrade --ref {{ version }}

[group('mac')]
[doc("Uninstall: the LaunchAgents, the runtime and ~/.local/bin/overlord; state stays")]
remove:
    packaging/macos/uninstall
    rm -rf "${OVERLORD_ROOT:-$HOME/.local/share/overlord}"
    rm -f "$HOME/.local/bin/overlord"

[group('release')]
[doc("The release tarball and SHA256SUMS of this checkout's HEAD into <out>, as CI builds them (version: Cargo.toml's)")]
release-build out *args:
    scripts/cut-release.py build {{ args }} "{{ out }}"

# Cut a release from this Mac in place of release-please, release-build and homebrew-tap: bump + CHANGELOG + Cargo
# versions + release commit and vX.Y.Z tag, the GitHub release, the runtime tarball and SHA256SUMS, Overlord-X.Y.Z.zip,
# then the Les Sherpas tap. Every step checks the remote first, so an interrupted cut resumes where it stopped; each is
# also a recipe of its own. The release PR is merged through a merge slot, never from here (--self-merge, for a human, merges it
# from the script); `release-cut <version>` again then finds the release commit on main and only tags it. Identities: OVERLORD_RELEASE_GH_ACCOUNT writes Les-Sherpas/overlord,
# OVERLORD_TAP_GH_ACCOUNT pushes Les-Sherpas/homebrew-tap. Every release-* recipe takes --agent in *args: no live
# display, one JSON report at the end.
release-cut version="auto" *args:
    scripts/cut-release.py all --version "{{version}}" {{args}}

# Version, CHANGELOG, Cargo.toml and Cargo.lock, the release commit and tag, pushed. Prints the version it cut.
release-bump version="auto" *args:
    scripts/cut-release.py bump --version "{{version}}" {{args}}

# The GitHub release, its notes the changelog entry.
release-publish version="auto" *args:
    scripts/cut-release.py publish --version "{{version}}" {{args}}

# overlord-X.Y.Z-darwin-arm64.tar.gz and SHA256SUMS at the tag, checked, attached.
release-runtime version="auto" *args:
    scripts/cut-release.py runtime --version "{{version}}" {{args}}

# Overlord-X.Y.Z.zip: the app built at the version, signed, checked, attached with its SHA256SUMS line.
release-app version="auto" *args:
    scripts/cut-release.py app --version "{{version}}" {{args}}

# The zip, the runtime tarball and SHA256SUMS to the tap's overlord-vX.Y.Z release, and Casks/overlord.rb pointed at it.
release-tap version="auto" *args:
    scripts/cut-release.py tap --version "{{version}}" {{args}}

# A scratch install never touches the live one: its runtime is <dir>/root, its state <dir>/state, its jobs are labelled
# .scratch. It installs a dev build of this checkout's HEAD (committed: the build exports the commit, not the working
# tree), the only place a build that is no release ever runs.
[group('mac')]
[doc('The same jobs as .scratch labels from a dev build of HEAD, with <dir>/root, <dir>/state and port 17380')]
scratch dir *args:
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p "{{ dir }}/dist"
    root=$(cd "{{ dir }}" && pwd -P)
    packaging/release/build.sh {{ args }} "$root/dist"
    packaging/macos/install --scratch "$root" --tarball "$(ls "$root"/dist/overlord-*-darwin-arm64.tar.gz | tail -n 1)" --sums "$root/dist/SHA256SUMS"

[group('mac')]
[doc('Boot out and remove the LaunchAgents; state and runtime stay')]
mac-uninstall:
    packaging/macos/uninstall

[group('mac')]
[doc('Boot out and remove the .scratch LaunchAgents; <dir> stays')]
uninstall-scratch dir:
    packaging/macos/uninstall --scratch "{{ dir }}"

[group('mac')]
[doc('Assemble Overlord.app into <out>, signed ad hoc')]
mac-app out:
    packaging/macos/build-app.sh "{{ out }}"
