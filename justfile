# Rust coverage counts the product code: the test-only crate and the `main.rs` entry point (a 10-line wrapper over
# overlord::client::main) stay out. Test code is not counted: llvm-cov
# leaves out `src/tests/`, and scripts/coverage-table.ts drops the inline `#[cfg(test)] mod tests` functions.
cov_ignore := 'crates/overlord-testkit/|crates/[^/]+/src/main\.rs$'
# The floor, in percent of lines, of each side (Rust workspace, web/src, extension/) and of all three together. The
# target is about 90%; AGENTS.md "Tests" holds the policy.
cov_floor := "85"

[private]
default:
    @just --list --justfile "{{justfile()}}"

# CI runs the same parts in parallel jobs (.github/workflows/rust.yml): the nextest run partitioned, `test-scripts`, then
# `coverage-rust-table` over the partitions' merged profiles.
[doc("The unit tests: the Rust workspace under nextest and llvm-cov, then `test-scripts`; fails under the coverage floor of the Rust workspace or of extension/")]
test:
    #!/usr/bin/env bash
    set -euo pipefail
    # A test reads only the environment it builds: the isolated-env wrapper (also .config/nextest.toml's) gives each test
    # process a throwaway home and drops the caller's OVERLORD_*, NTFY_*, OMP_* and PI_*.
    status=0
    scripts/ci/isolated-env.sh cargo llvm-cov nextest --locked --workspace --no-fail-fast --no-report || status=$?
    just --justfile "{{justfile()}}" test-scripts || status=$?
    if [ "$status" -ne 0 ]; then exit "$status"; fi
    just --justfile "{{justfile()}}" coverage-rust-report

[doc("The bun tests outside web/: extension/'s with its coverage floor (`coverage-extension`), scripts/' and plugin-sdk/'s; every suite runs, a non-zero exit when any failed")]
test-scripts:
    #!/usr/bin/env bash
    set -uo pipefail
    status=0
    just --justfile "{{justfile()}}" coverage-extension || status=$?
    bun test "{{justfile_directory()}}/scripts" || status=$?
    bun test "{{justfile_directory()}}/plugin-sdk" || status=$?
    exit "$status"

[doc("Print the Rust coverage table of the last `just test` or `just coverage` run (product code, test modules left out), save its total in target/coverage/rust.json and fail under the floor; ARGS go to each `cargo llvm-cov report`")]
coverage-rust-table *args:
    mkdir -p target/llvm-cov target/coverage
    # -v logs the llvm-cov command, whose -object arguments are the objects this report reads.
    cargo llvm-cov report {{args}} -v --lcov --output-path target/llvm-cov/lcov.info --ignore-filename-regex '{{cov_ignore}}' 2> target/llvm-cov/report.log || { cat target/llvm-cov/report.log >&2; exit 1; }
    cargo llvm-cov report {{args}} --json --output-path target/llvm-cov/export.json --ignore-filename-regex '{{cov_ignore}}'
    bun scripts/coverage-table.ts rust target/llvm-cov/lcov.info target/llvm-cov/export.json {{cov_floor}} --save target/coverage/rust.json

[doc("`coverage-rust-table`, then the HTML report in target/llvm-cov/html")]
coverage-rust-report: coverage-rust-table
    cargo llvm-cov report --html --ignore-filename-regex '{{cov_ignore}}'

[doc("The omp extensions' bun tests with coverage: their table, the total saved in target/coverage/extension.json, a non-zero exit under the floor")]
coverage-extension:
    mkdir -p target/coverage
    cd extension && bun test --coverage --coverage-reporter=lcov --coverage-reporter=text --coverage-dir=coverage
    bun scripts/coverage-table.ts extension extension/coverage/lcov.info {{cov_floor}} --save target/coverage/extension.json

[doc("The coverage of every unit suite: the Rust workspace's (HTML in target/llvm-cov/html), web's (HTML in web/coverage) and extension/'s, a table per side, then the three together; a non-zero exit when any of them is under the floor")]
coverage:
    #!/usr/bin/env bash
    set -uo pipefail
    # A test reads only the environment it builds: the isolated-env wrapper (also .config/nextest.toml's) gives each test
    # process a throwaway home and drops the caller's OVERLORD_*, NTFY_*, OMP_* and PI_*.
    mkdir -p target/coverage
    status=0
    scripts/ci/isolated-env.sh cargo llvm-cov nextest --locked --workspace --no-fail-fast --no-report || exit $?
    just --justfile "{{justfile()}}" coverage-rust-report || status=1
    (cd web && bun install --frozen-lockfile >/dev/null && bun run coverage) || status=1
    bun scripts/coverage-table.ts web web/coverage/coverage-summary.json {{cov_floor}} --save target/coverage/web.json || status=1
    just --justfile "{{justfile()}}" coverage-extension || status=1
    echo
    bun scripts/coverage-table.ts combined {{cov_floor}} target/coverage/rust.json target/coverage/web.json target/coverage/extension.json || status=1
    exit "$status"

[doc("Mutation testing of the Rust workspace with cargo-mutants (.cargo/mutants.toml), every mutant's tests in a throwaway home; extra cargo-mutants arguments go through, e.g. `just mutants --file crates/overlord-core/src/env.rs`")]
mutants *args:
    scripts/ci/isolated-env.sh cargo mutants {{args}}

[doc("Regenerate plugin-sdk's types and schema copies from contract/plugin/v1; `just test` fails on drift")]
plugin-sdk-gen:
    bun plugin-sdk/scripts/gen-types.ts --write

[doc("check-light, then clippy -D warnings over the whole Rust workspace")]
check: check-light
    cargo clippy --locked --workspace --all-targets -- -D warnings

[doc("check without the workspace clippy: `synthetic-data` (off on GitHub Actions, where `pr / leaks` runs it), clippy on overlord-core and overlord-db alone, cargo fmt --check, overlord-db's test-only `unsynced` kept out of the shipped binary's graph, then biome over scripts/ and extension/, tsc over scripts/ and extension/")]
check-light:
    # First, so a missing `.synthetic` marker fails in seconds, before the push that would cost a CI round.
    if [ -z "${GITHUB_ACTIONS:-}" ]; then just --justfile "{{justfile()}}" synthetic-data; fi
    # overlord-core and overlord-db alone, without the `rt` feature the overlord crate turns on: they must build, and
    # lint clean, with no async runtime (overlord-guard runs on them).
    cargo clippy --locked -p overlord-core -p overlord-db --all-targets -- -D warnings
    cargo fmt --all --check
    # overlord-db's `unsynced` (test dbs without fsync) reaches test builds only: never the graph of a shipped
    # `cargo build -p overlord --bin overlord`.
    tree="$(cargo tree --locked -p overlord -e normal,features -i overlord-db)" && ! printf '%s' "$tree" | grep unsynced
    bun run check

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

[doc("`pr / leaks`' synthetic-data check (scripts/synthetic-data.ts) before you push: the files changed since the merge base of HEAD and BASE, committed or not (the working tree, untracked files included), each image or fixture needing its `<file>.synthetic` marker")]
synthetic-data base="origin/main":
    #!/usr/bin/env bash
    set -euo pipefail
    merge_base="$(git merge-base HEAD {{ quote(base) }})"
    # The working tree against the merge base, then every untracked file as an added one: the same
    # `--name-status -z` pairs the CI diff gives, so the same parser and verdicts apply.
    { git diff --name-status --no-renames -z "$merge_base"
      git ls-files --others --exclude-standard -z | while IFS= read -r -d '' path; do printf 'A\0%s\0' "$path"; done
    } | bun scripts/synthetic-data.ts -

[doc("Write the root openapi.json the routes generate (utoipa, crates/overlord/src/api/openapi.rs); `just test` fails on drift")]
openapi:
    scripts/ci/isolated-env.sh env OVERLORD_OPENAPI_BLESS=1 cargo test --locked -p overlord --lib tests::api_openapi::committed_openapi_is_the_generated_document

[doc("Write the plugin contract's JSON Schemas (contract/plugin/v1/) the manifest and bridge types generate; `just test` fails on drift")]
plugin-schemas:
    scripts/ci/isolated-env.sh env OVERLORD_PLUGIN_SCHEMA_BLESS=1 cargo test --locked -p overlord --lib tests::plugins::the_committed

[doc("Write the node protocol's JSON Schemas (contract/node/v1/) the overlord-node-proto types generate, then its TypeScript types (packages/api/src/node/frame.gen.ts); `just test` fails on drift")]
node-schemas:
    scripts/ci/isolated-env.sh env OVERLORD_NODE_SCHEMA_BLESS=1 cargo test --locked -p overlord-node-proto --lib tests::the_committed_schemas
    bun scripts/gen-node-types.ts --write

[doc("Write the task-link notice's JSON Schema (contract/task-link/v2/notice.schema.json) TaskLinkNotice generates; `just test` fails on drift")]
task-link-schema:
    scripts/ci/isolated-env.sh env OVERLORD_TASK_LINK_SCHEMA_BLESS=1 cargo test --locked -p overlord --lib merge::link_notice::tests::the_committed_schema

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
[doc("Pin lavish-axi at <version>: rewrite packaging/lavish/package.json, regenerate its lockfile with the found npm, write the version into the `npm lavish-axi` row of packaging/pins.lock")]
lavish-pin version:
    bun scripts/lavish-pin.ts {{ quote(version) }}

# lavish-axi <version> (default: the pin) into <root>, through scripts/lavish-install.ts, from a lockfile npm generates
# now, with nothing under packaging/ touched.
[private]
_lavish-install root version="":
    #!/usr/bin/env bash
    set -euo pipefail
    root={{ quote(root) }} version={{ quote(version) }}
    pin=$(awk '$1 == "npm" && $2 == "lavish-axi" { print $3 }' packaging/pins.lock)
    bun scripts/lavish-install.ts "${version:-$pin}" "$root"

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

[doc("The ticket title eval: a model writes the title of each request of scripts/ticket-title-eval/cases.json (`omp -p`, the `title` help as its only guidance), wrapped at the Task column's width; fails on a title that breaks a rule of the help (over 60 characters or 3 lines, parentheses, menu path, rationale, slug, PR number, filler, a key term missing) or more than 4 titles over 40 characters. Model-judged: gate on 2 passing runs of 3. `--prompt` defaults to the shipped help; pass scripts/ticket-title-eval/baseline-prompt.txt for the old one")]
ticket-title-eval *args:
    bun scripts/ticket-title-eval/run.ts {{ args }}

[doc("The concise-reply eval: a model writes the main session's chat reply to each scenario of scripts/concise-reply-eval/fixtures.json (`omp -p`, the rendered Lead prompt as its only guidance; silent scenarios are notices that want no text), scored on length, shape, first-sentence verdict and kept facts; fails on one reply over the hard limit, a mean over the target, too many ordinary replies over rule `quiet`'s 45 words, or too few acceptable or complete replies. Model-judged: gate on 2 passing runs of 3. Pass `--templates scripts/concise-reply-eval/baseline` for the prompt before the eval, `--model <name>`, `--repeat <n>`")]
concise-reply-eval *args:
    bun scripts/concise-reply-eval/run.ts {{ args }}

[doc("The ask-tools eval: for each case of scripts/ask-tools-eval/cases.json a model plays one main-session turn (`omp -p`, the rendered Lead prompt, stub tool schemas) and answers its tool calls as JSON, scored deterministically on rule `ask-tools` (question templates, approval verbs, watchers, no question in prose or in a lens); fails when more than `--allow-fail` (default 2) cases fail. Pass `--templates <dir>`, `--model <name>`, `--repeat <n>`")]
ask-tools-eval *args:
    bun scripts/ask-tools-eval/run.ts {{ args }}

[doc("The role eval: for each case of scripts/role-eval/cases.json a model plays one worker or orchestrator turn (`omp -p`, the role's rendered stack, stub tool schemas) and answers its tool calls as JSON, scored deterministically on that role's rules; fails when more than `--allow-fail` (default 1) cases of a role fail. Pass `--role worker|orchestrator`, `--templates <dir>`, `--model <name>`, `--repeat <n>`")]
role-eval *args:
    bun scripts/role-eval/run.ts {{ args }}

# ── the progress calibration (docs/reports/progress-calibration/) ───────────────────────────────────────────────

# Both extractors may migrate the snapshot; only SQLite's read-only backup opens the live db.
[doc("Extract the progress calibration's table and charts from a snapshot of the live state.db into docs/reports/progress-calibration/, and its real fixtures, scrubbed, into target/progress-calibration/fixtures.json (read-only on the live db)")]
progress-extract workspace="/perso/overlord":
    #!/usr/bin/env bash
    set -euo pipefail
    mkdir -p target/progress-calibration
    live_db={{ quote(env('OVERLORD_STATE_DIR', env('HOME') / '.local/state/overlord') / 'state.db') }}
    case $live_db in /*) ;; *) live_db=$PWD/$live_db ;; esac
    snapshot=$(mktemp -d "$PWD/target/progress-calibration/.snapshot.XXXXXX")
    trap 'rm -rf "$snapshot"' EXIT
    (cd "$snapshot" && sqlite3 -batch -bail -init /dev/null -readonly "$live_db" '.backup state.db')
    cargo build --locked -q --example progress_extract --example progress_fixtures
    ./target/debug/examples/progress_extract "$snapshot/state.db" {{ quote(workspace) }} > target/progress-calibration/extraction.json
    ./target/debug/examples/progress_fixtures "$snapshot/state.db" {{ quote(workspace) }} target/progress-calibration/raw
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

# The declaration eval: each fixture is a worker's stop (transcript tail plus the facts Overlord holds) and the one tool
# it should call (docs/reports/declare-eval/README.md). `--offline` scores the answers recorded in the set's baseline, no
# model (what CI runs); without it each fixture is one model call through Mimic.
declare_fixtures := env('DECLARE_FIXTURES', 'docs/reports/declare-eval/fixtures.json')

[doc("Score the worker brief and the declaration tools against the declare-eval fixtures (DECLARE_FIXTURES): `just declare-eval [--offline] [--max-drop D] [--model mimic/…] [--sample N] [--json]`")]
declare-eval *args:
    cargo build --locked -q --example declare_eval
    ./target/debug/examples/declare_eval {{ quote(declare_fixtures) }} {{ args }}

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
[doc("DESIGN.md's rule one, measured: the static Storybook's home with everything pending, at 390×844, 360×740, 1024×768 and 1440×900 in Chromium (web/scripts/chat-room.ts); then the composer's type equals the chat's at every Reading size and face, phone and desk (web/scripts/composer-type.ts); then a long artifact, open or ended, scrolls in the dock by wheel, PageDown and swipe (web/scripts/artifact-scroll.ts); then the chat scrolls with the pointer over a lens, a wide table still scrolling sideways (web/scripts/lens-scroll.ts)")]
web-chat-room:
    bunx playwright install chromium
    bun run build-storybook --quiet -o storybook-static
    bun scripts/chat-room.ts storybook-static
    bun scripts/composer-type.ts storybook-static
    bun scripts/artifact-scroll.ts storybook-static
    bun scripts/lens-scroll.ts storybook-static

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
[doc('Storybook on :6006: every component of web/src/components, by atomic tier, plus the feature stories')]
web-storybook:
    bun run storybook

[group('web')]
[working-directory('web')]
[doc('Build the static Storybook into web/storybook-static')]
web-storybook-build:
    bun run build-storybook
