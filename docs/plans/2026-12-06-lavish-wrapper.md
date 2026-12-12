# Lavish wrapper: design block, the rest of `overlord lavish`, the skill's packaging patch and the `design` rule Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** `overlord lavish` becomes the one command agents use for lavish: it prints Overlord's design block before lavish's guidance, passes `export` and `libraries` through, shows lavish's help under a short note on what Overlord replaces, refuses what Overlord replaces, the vendored `lavish` skill says `overlord lavish` instead of `npx -y lavish-axi@…`, and the worker brief's `design` rule publishes to Overlord.

**Architecture:** `packaging/lavish/design-block.md` is embedded in the binary (`lavish::wrapper`). `cli::lavish::parse` (PR 2) gains the subcommand words; `run_with` runs `<node> <cli.mjs> <args>` through the `Exec` seam with `lavish::tools::Tools` (PR 2) and prints the block or the preamble around its output. The skill file is patched by one substitution and re-pinned with `just skill-pin`; the worker template's rule text changes and the two goldens that quote it are re-blessed.

**Tech Stack:** Rust (`overlord` crate), Markdown, `just`.

**Spec:** `docs/specs/2026-12-06-lavish-native.md` (§5 "The design block", §6 "`overlord lavish`", "The skill", "The `design` rule"; PR 5 of §10). Depends on `docs/plans/2026-12-06-lavish-runtime.md` (PR 2), whose interfaces this plan names exactly.

## Global Constraints

- The design block says, in this order: (1) "This supersedes lavish's design guidance below wherever they disagree. The artifact opens inside Overlord, so design it from Overlord's DESIGN.md."; (2) put `data-theme="overlord"` on `<html>` and keep lavish's CDN snippet (Tailwind browser runtime and daisyUI) as `lavish-axi design` gives it, never switch daisyUI themes; (3) colours: only daisyUI semantic classes (`bg-base-100`, `text-base-content`, `btn-primary`, `badge-success`…) or `var(--color-…)` daisyUI variables, no hex, `rgb()`, `hsl()` or named colours, no gradients; (4) type: no `<link>` or `@import` of fonts, no `font-family` (the theme sets Geist and Geist Mono), Tailwind's `text-xs` to `text-2xl` only; (5) spacing on Tailwind's 4px scale, corners from the theme (`rounded-box`, `rounded-field`); (6) no emoji, no whiteboard opt-in (`data-lavish-whiteboard`, a `.mermaid` container): the viewer does not serve it; (7) recipes, each a short snippet using only the above: comparison cards, a table, an option form, a diagram (hand-authored inline SVG, no Mermaid: spec correction 5), a code block; (8) "Keep lavish's functional rules": the `input` playbook for choices (`data-lavish-question`, `window.lavish.queuePrompt`), and no horizontal overflow at 390 px; (9) "Publish with `overlord lavish <file>`; feedback arrives in your chat."
- The block is printed by `overlord lavish design` and `overlord lavish playbook [id]` before lavish's own output, under a rule line.
- Pass-through runs `<node> <cli.mjs> <args>` in a cleared environment, as the server is: exactly `Tools::env()` (PR 2's `adapter::child_env`: `LAVISH_AXI_STATE_DIR`, `LAVISH_AXI_NO_OPEN=1`, `LAVISH_AXI_TELEMETRY=0`, `HOME`, and `PATH` with node's folder first) and nothing of the client's own environment (no `OVERLORD_TOKEN`, no `OVERLORD_URL`, no `LAVISH_AXI_*` the caller set). It prints lavish's output unchanged; a missing install says to run `overlord doctor --host --fix`.
- `overlord lavish --help` and `<command> --help`: three lines on what Overlord replaces, then lavish's help. `poll`, `reply`: refused, exit 2, "Overlord delivers the user's feedback as messages in your chat; answer there." `share`: refused, exit 2, it publishes to a third-party host. `stop`, `setup …`: refused, exit 2, overlordd runs the server and hooks are not used. `overlord lavish <html-file> [--no-open] [--no-gate] [--reopen]` and `end` are PR 2's and unchanged.
- `skills/lavish/SKILL.md` keeps upstream's text: the only change is `npx -y lavish-axi@0.1.100` → `overlord lavish` (line 26's sentence keeps its shape: "invoke it with `overlord lavish <html-file>`"). `pipelines.rs`'s test asserts `overlord lavish` and no `npx`. `just skill-pin lavish 0.1.100` refreshes the checksum. README's packaging-patch paragraph says the new substitution.
- `crates/overlord/templates/worker.md`'s rule `design`, step (2): "then 3 to 4 alternatives in one `lavish` artifact published to Overlord (`overlord lavish <file>`; the `lavish` skill and `overlord lavish design` give the rest), and end your turn: the user's choice and comments arrive as messages in your chat." The rule keeps its `ask` exception, worded "The artifact's feedback is the user's own review surface". The goldens that quote the rule (`config-get`, `render/brief.json`) are re-blessed.
- `overlord lavish` stays a plain CLI command: not a verb of the tree, not an MCP tool, nothing in the guard's table (PR 2).
- Nothing is sent upstream; no fork or patch of lavish; the user's `~/.lavish-axi` is never touched.
- Commits: one per task, conventional-commit subjects. The PR is green on `just check`, `RS_TEST_BUDGET=180 just test` and `just web-gate`.

## File map

| File | Responsibility |
|---|---|
| `packaging/lavish/design-block.md` | the design block, as an agent reads it |
| `crates/overlord/src/lavish/wrapper.rs` | `DESIGN_BLOCK`, `HELP_PREAMBLE`, `RULE`, `Refusal`, the block's own tests |
| `crates/overlord/src/cli/lavish.rs` | `Invocation` gains `Guidance`, `Pass`, `Help`, `Refused`; `parse` reads them; `run_with` runs them |
| `crates/overlord/tests/it/lavish_wrapper.rs` | the wrapper's behaviour through a fake `Exec` |
| `skills/lavish/SKILL.md`, `packaging/pins.lock` | the packaging substitution and the re-pinned checksum |
| `crates/overlord/src/session_files/pipelines.rs` | the skill/pin agreement test |
| `README.md` | the packaging-patch paragraph |
| `crates/overlord/templates/worker.md`, `docs/FEATURES.md`, `crates/overlord-testkit/goldens/{cli/config-get/stdout,render/brief.json}` | the `design` rule and what quotes it |

## Interfaces consumed from the runtime plan (PR 2), by name

- `crate::cli::lavish::{Invocation, parse, run, FEEDBACK_NOTE}` and its private `publish`, `end`, `checked`, `absolute`; `client::main` already dispatches `lavish` before the verb registry.
- `crate::lavish::tools::Tools::{of, of_in, argv, env}` (`of_in(env, exec, state_dir)`, `argv(&[String]) -> Vec<String>` = `[node, cli, args…]`, `env() -> Vec<(String, String)>` = state dir, no-open, telemetry off, `HOME`, `PATH`) and `NODE_FLOOR`.
- `overlord_core::exec::{Exec, Call, Ran, RealExec, FakeExec}`.
- Test helpers in `crates/overlord/tests/it/lavish_support/mod.rs`: `lavish_root(world: &World) -> Env`, `node_exec() -> Arc<FakeExec>`.

---

### Task 1: The design block

**Files:**
- Create: `packaging/lavish/design-block.md`, `crates/overlord/src/lavish/wrapper.rs`
- Modify: `crates/overlord/src/lavish/mod.rs` (`pub mod wrapper;`)

**Interfaces:**
- Consumes: nothing.
- Produces: `lavish::wrapper::DESIGN_BLOCK: &str` (the file, embedded), `lavish::wrapper::RULE: &str = "---"`, `lavish::wrapper::with_block(lavish_output: &str) -> String` = block, blank line, rule line, blank line, lavish's output.

- [x] **Step 1: Write the failing tests** — `crates/overlord/src/lavish/wrapper.rs` starts with its tests (Step 3 adds the code above them):

```rust
#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

    use regex::Regex;

    use super::*;

    /// The fenced HTML snippets of the block's recipes.
    fn snippets() -> Vec<&'static str> {
        DESIGN_BLOCK
            .split("```html\n")
            .skip(1)
            .filter_map(|rest| rest.split("```").next())
            .collect()
    }

    #[test]
    fn the_block_says_what_the_spec_lists_in_that_order() {
        let mut from = 0;
        for marker in [
            "This supersedes lavish's design guidance below wherever they disagree. The artifact opens inside Overlord, so design it from Overlord's DESIGN.md.",
            "`data-theme=\"overlord\"`",
            "daisyUI semantic classes",
            "`font-family`",
            "`text-xs` to `text-2xl`",
            "4px scale",
            "No emoji",
            "`data-lavish-whiteboard`",
            "## Recipes",
            "### Comparison cards",
            "### Table",
            "### Option form",
            "### Diagram",
            "### Code block",
            "## Keep lavish's functional rules",
            "`overlord lavish playbook input`",
            "`data-lavish-question`",
            "`window.lavish.queuePrompt`",
            "390 px",
            "Publish with `overlord lavish <file>`; feedback arrives in your chat.",
        ] {
            let at = DESIGN_BLOCK[from..]
                .find(marker)
                .unwrap_or_else(|| panic!("the block lacks, or has out of order: {marker}"));
            from += at + marker.len();
        }
    }

    #[test]
    fn every_recipe_obeys_the_rules_it_states() {
        let snippets = snippets();
        assert_eq!(snippets.len(), 5, "one snippet per recipe");
        let forbidden = [
            ("a hex colour", Regex::new(r"#[0-9a-fA-F]{3,8}\b").unwrap()),
            ("rgb()", Regex::new(r"rgba?\(").unwrap()),
            ("hsl()", Regex::new(r"hsla?\(").unwrap()),
            ("a gradient", Regex::new(r"gradient").unwrap()),
            ("a font-family", Regex::new(r"font-family").unwrap()),
            ("a font link or import", Regex::new(r"<link|@import").unwrap()),
            ("an arbitrary size", Regex::new(r"text-\[|rounded-\[|p-\[").unwrap()),
            ("a text size beyond text-2xl", Regex::new(r"text-(3|4|5|6|7|8|9)xl").unwrap()),
            ("the whiteboard", Regex::new(r"whiteboard|mermaid").unwrap()),
        ];
        for snippet in snippets {
            for (what, pattern) in &forbidden {
                assert!(!pattern.is_match(snippet), "a recipe has {what}:\n{snippet}");
            }
        }
    }

    #[test]
    fn the_block_holds_no_emoji() {
        let emoji = |c: char| {
            matches!(u32::from(c), 0x1F300..=0x1FAFF | 0x2600..=0x27BF | 0x2B50 | 0x2B55 | 0xFE0F)
        };
        assert_eq!(DESIGN_BLOCK.chars().find(|c| emoji(*c)), None);
    }

    #[test]
    fn the_block_goes_before_lavishs_output_under_a_rule_line() {
        let out = with_block("design:\n  summary: x\n");
        assert!(out.starts_with("# Overlord's look for lavish artifacts"));
        assert!(out.ends_with("\n\n---\n\ndesign:\n  summary: x\n"), "{out}");
        assert_eq!(out.matches("\n---\n").count(), 1);
    }
}
```

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord lavish::wrapper`
Expected: compile error (`DESIGN_BLOCK` is missing).

- [x] **Step 3: Write the block and the code.**

`packaging/lavish/design-block.md`:

````markdown
# Overlord's look for lavish artifacts

This supersedes lavish's design guidance below wherever they disagree. The artifact opens inside Overlord, so design it from Overlord's DESIGN.md.

1. Put `data-theme="overlord"` on `<html>` and keep lavish's CDN snippet (the Tailwind browser runtime and daisyUI) exactly as `overlord lavish design` gives it below. Never switch daisyUI themes: Overlord injects its own `overlord` theme, light and dark, following the app.
2. Colours: only daisyUI semantic classes (`bg-base-100`, `text-base-content`, `btn-primary`, `badge-success`, …) or `var(--color-…)` daisyUI variables. No hex, `rgb()`, `hsl()` or named colours, no gradients.
3. Type: no `<link>` or `@import` of fonts, no `font-family`: the theme sets Geist and Geist Mono. Sizes are Tailwind's `text-xs` to `text-2xl` only.
4. Spacing on Tailwind's 4px scale (`p-4`, `gap-3`). Corners from the theme (`rounded-box`, `rounded-field`).
5. No emoji.
6. No whiteboard opt-in (`data-lavish-whiteboard`, a `.mermaid` container): Overlord's viewer does not serve it. Draw diagrams as inline SVG.

## Recipes

Each uses only the rules above.

### Comparison cards

```html
<div class="grid gap-4 md:grid-cols-3">
  <div class="card card-border bg-base-100">
    <div class="card-body">
      <h2 class="card-title">Option A</h2>
      <span class="badge badge-soft badge-success">Recommended</span>
      <p class="text-sm text-base-content/70">What it is, and what it costs, in one sentence.</p>
    </div>
  </div>
  <div class="card card-border bg-base-100">
    <div class="card-body">
      <h2 class="card-title">Option B</h2>
      <span class="badge badge-soft badge-warning">Riskier</span>
      <p class="text-sm text-base-content/70">What it is, and what it costs, in one sentence.</p>
    </div>
  </div>
</div>
```

### Table

```html
<div class="overflow-x-auto rounded-box border border-base-content/10 bg-base-100">
  <table class="table table-zebra">
    <thead><tr><th>Name</th><th>State</th><th>Owner</th></tr></thead>
    <tbody>
      <tr><td>Billing page</td><td><span class="badge badge-soft badge-success">Done</span></td><td>Ann</td></tr>
      <tr><td>Invoice export</td><td><span class="badge badge-soft badge-warning">Open</span></td><td>Bob</td></tr>
    </tbody>
  </table>
</div>
```

### Option form

```html
<form data-lavish-question="plan" class="flex flex-col gap-3"
  onsubmit="event.preventDefault(); const choice = new FormData(event.currentTarget).get('plan'); if (choice) window.lavish.queuePrompt('Use the ' + choice + ' plan', { tag: 'choice', text: 'Plan: ' + choice, element: event.currentTarget, data: { question: 'plan', answer: choice } });">
  <label class="label cursor-pointer justify-start gap-3"><input type="radio" name="plan" value="Starter" class="radio radio-primary"> Starter</label>
  <label class="label cursor-pointer justify-start gap-3"><input type="radio" name="plan" value="Pro" class="radio radio-primary"> Pro</label>
  <button type="submit" class="btn btn-primary w-fit">Queue this answer</button>
</form>
```

### Diagram

Mermaid stays out: hand-author inline SVG, its colours from daisyUI variables.

```html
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
```

### Code block

```html
<div class="mockup-code w-full overflow-x-auto">
  <pre data-prefix="1"><code>const total = items.reduce((sum, item) =&gt; sum + item.price, 0);</code></pre>
  <pre data-prefix="2"><code>console.log(total);</code></pre>
</div>
```

## Keep lavish's functional rules

- A choice the reader makes is a form: read `overlord lavish playbook input` first, then use `data-lavish-question` on the form and send the final answer once with `window.lavish.queuePrompt`, never one prompt per click.
- No horizontal overflow at 390 px: grid and flex children get `min-w-0`, tables sit in `overflow-x-auto`.

## Publish

Publish with `overlord lavish <file>`; feedback arrives in your chat.
````

`crates/overlord/src/lavish/wrapper.rs` (above the tests):

```rust
//! What `overlord lavish` prints of its own around lavish-axi's output: the design block that puts Overlord's look
//! before lavish's guidance, and (next to it) the help preamble and the refusals.

/// Overlord's design guidance for an artifact, printed before lavish's own by `overlord lavish design` and `playbook`.
pub const DESIGN_BLOCK: &str = include_str!("../../../../packaging/lavish/design-block.md");

/// The line between the block and lavish's guidance.
pub const RULE: &str = "---";

/// The block, a rule line, then lavish's output.
pub fn with_block(lavish_output: &str) -> String {
    format!("{}\n\n{RULE}\n\n{lavish_output}", DESIGN_BLOCK.trim_end())
}
```

Add `pub mod wrapper;` to `lavish/mod.rs`.

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord lavish::wrapper`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add packaging/lavish/design-block.md crates/overlord/src/lavish
git commit -m "feat(lavish): the design block that puts Overlord's look before lavish's guidance"
```

---

### Task 2: The words of `overlord lavish`: parse, preamble, refusals

**Files:**
- Modify: `crates/overlord/src/lavish/wrapper.rs` (`HELP_PREAMBLE`, `Refusal`, `COMMANDS`), `crates/overlord/src/cli/lavish.rs` (`Invocation`, `parse`)
- Test: the unit tests of `cli/lavish.rs` and `wrapper.rs`

**Interfaces:**
- Consumes: PR 2's `Invocation { Publish, End }`, `parse`.
- Produces:
  - `wrapper::HELP_PREAMBLE: &str` (three lines), `wrapper::COMMANDS: [&str; 12]` (lavish's command words: `open poll reply end stop playbook design setup server export share libraries`), `wrapper::Refusal { Feedback, Share, Server }` with `text(self) -> &'static str`.
  - `Invocation::{Guidance { args: Vec<String> }, Pass { args: Vec<String> }, Help { command: Option<String> }, Refused(Refusal)}` beside `Publish` and `End`.
  - `parse` reads `--help`/`-h` anywhere as `Help` (its command: the first word that is one of `COMMANDS`); `design`, `playbook [id]` as `Guidance` (args = the words as given); `export …`, `libraries …` as `Pass`; `poll`, `reply` as `Refused(Feedback)`; `share` as `Refused(Share)`; `stop`, `setup …`, `server …` as `Refused(Server)`; `open <file> …` as `Publish`; anything else as before.

- [x] **Step 1: Write the failing tests.**

In `cli/lavish.rs`'s tests (add a `mod tests` there; PR 2's table of words lives in `tests/it/lavish_cli.rs` and keeps passing):

```rust
#[cfg(test)]
mod tests {
    use crate::lavish::wrapper::Refusal;

    use super::{Invocation, parse};

    fn words(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn the_subcommands_are_read_before_a_file() {
        assert_eq!(parse(&words(&["design"])), Ok(Invocation::Guidance { args: words(&["design"]) }));
        assert_eq!(
            parse(&words(&["playbook", "input"])),
            Ok(Invocation::Guidance { args: words(&["playbook", "input"]) })
        );
        assert_eq!(parse(&words(&["playbook"])), Ok(Invocation::Guidance { args: words(&["playbook"]) }));
        assert_eq!(
            parse(&words(&["export", "a.html", "--out", "b.html"])),
            Ok(Invocation::Pass { args: words(&["export", "a.html", "--out", "b.html"]) })
        );
        assert_eq!(
            parse(&words(&["libraries", "--search", "aws"])),
            Ok(Invocation::Pass { args: words(&["libraries", "--search", "aws"]) })
        );
        assert_eq!(parse(&words(&["open", "a.html"])), Ok(Invocation::Publish { file: "a.html".into() }));
    }

    #[test]
    fn what_overlord_replaces_is_refused() {
        for word in ["poll", "reply"] {
            assert_eq!(parse(&words(&[word, "a.html"])), Ok(Invocation::Refused(Refusal::Feedback)));
        }
        assert_eq!(parse(&words(&["share", "a.html", "--private"])), Ok(Invocation::Refused(Refusal::Share)));
        for args in [&["stop"][..], &["setup", "hooks"], &["server", "--port", "4387"]] {
            assert_eq!(parse(&words(args)), Ok(Invocation::Refused(Refusal::Server)), "{args:?}");
        }
    }

    #[test]
    fn help_is_asked_of_the_command_before_it_or_of_lavish() {
        assert_eq!(parse(&words(&["--help"])), Ok(Invocation::Help { command: None }));
        assert_eq!(parse(&words(&["-h"])), Ok(Invocation::Help { command: None }));
        assert_eq!(
            parse(&words(&["poll", "--help"])),
            Ok(Invocation::Help { command: Some("poll".into()) })
        );
        assert_eq!(
            parse(&words(&["reply", "--help"])),
            Ok(Invocation::Help { command: Some("reply".into()) })
        );
        assert_eq!(parse(&words(&["a.html", "--help"])), Ok(Invocation::Help { command: None }));
        assert_eq!(
            parse(&words(&["end", "--help"])),
            Ok(Invocation::Help { command: Some("end".into()) })
        );
    }
}
```

In `wrapper.rs`'s tests:

```rust
    #[test]
    fn the_preamble_is_three_lines_naming_what_overlord_replaces() {
        assert_eq!(HELP_PREAMBLE.lines().count(), 3);
        assert!(HELP_PREAMBLE.contains("poll") && HELP_PREAMBLE.contains("messages in your chat"));
        assert!(HELP_PREAMBLE.ends_with('\n'));
    }

    #[test]
    fn every_refusal_says_what_to_do_instead() {
        assert_eq!(
            Refusal::Feedback.text(),
            "Overlord delivers the user's feedback as messages in your chat; answer there."
        );
        assert!(Refusal::Share.text().contains("third-party host"));
        assert!(Refusal::Server.text().contains("overlordd runs the server"));
        assert!(Refusal::Server.text().contains("hooks are not used"));
    }
```

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord cli::lavish lavish::wrapper`
Expected: compile errors.

- [x] **Step 3: Implement.** In `wrapper.rs`:

```rust
/// What `overlord lavish --help` and `<command> --help` print before lavish's own help.
pub const HELP_PREAMBLE: &str = "overlord lavish publishes HTML artifacts to Overlord's web app, and runs the pinned lavish-axi behind it.\nOverlord replaces `poll`, `reply`, `share`, `stop`, `setup` and `server`: `overlord lavish <html-file>` publishes, and the user's feedback arrives as messages in your chat.\nBelow is lavish-axi's own help: read `lavish-axi …` in it as `overlord lavish …`.\n";

/// lavish-axi's command words.
pub const COMMANDS: [&str; 12] = [
    "open", "poll", "reply", "end", "stop", "playbook", "design", "setup", "server", "export", "share", "libraries",
];

/// What `overlord lavish` will not run, and why: each exits 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// `poll`, `reply`: lavish's feedback loop.
    Feedback,
    /// `share`: publishes to ht-ml.app.
    Share,
    /// `stop`, `setup`, `server`: overlordd runs the server.
    Server,
}

impl Refusal {
    pub fn text(self) -> &'static str {
        match self {
            Refusal::Feedback => "Overlord delivers the user's feedback as messages in your chat; answer there.",
            Refusal::Share => "`share` publishes the artifact to a third-party host (ht-ml.app), which Overlord does not do.",
            Refusal::Server => "overlordd runs the server and hooks are not used: `overlord lavish <html-file>` is all there is to start.",
        }
    }
}
```

In `cli/lavish.rs`: `use crate::lavish::wrapper::{COMMANDS, Refusal};` and replace `Invocation` and `parse`:

```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    Publish { file: String },
    End { file: String },
    /// `design`, `playbook [id]`: Overlord's design block, then lavish's guidance.
    Guidance { args: Vec<String> },
    /// `export …`, `libraries …`: lavish's own output, unchanged.
    Pass { args: Vec<String> },
    /// `--help`, `<command> --help`.
    Help { command: Option<String> },
    /// What Overlord replaces.
    Refused(Refusal),
}

/// The words after `lavish`. `--no-open`, `--no-gate` and `--reopen` are lavish's own flags: accepted, and nothing here
/// opens a browser, gates or refuses a reopen.
pub fn parse(args: &[String]) -> Result<Invocation, String> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        let command = args
            .iter()
            .find(|a| COMMANDS.contains(&a.as_str()))
            .cloned();
        return Ok(Invocation::Help { command });
    }
    match args.first().map(String::as_str) {
        Some("end") => {
            return match args {
                [_, file] if !file.starts_with('-') => Ok(Invocation::End { file: file.clone() }),
                _ => Err("end takes one HTML file".to_owned()),
            };
        }
        Some("design" | "playbook") => return Ok(Invocation::Guidance { args: args.to_vec() }),
        Some("export" | "libraries") => return Ok(Invocation::Pass { args: args.to_vec() }),
        Some("poll" | "reply") => return Ok(Invocation::Refused(Refusal::Feedback)),
        Some("share") => return Ok(Invocation::Refused(Refusal::Share)),
        Some("stop" | "setup" | "server") => return Ok(Invocation::Refused(Refusal::Server)),
        _ => {}
    }
    let rest = if args.first().map(String::as_str) == Some("open") {
        args.get(1..).unwrap_or_default()
    } else {
        args
    };
    let mut file: Option<&String> = None;
    for arg in rest {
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
```

`run`'s `match invocation` must cover the four new variants for the crate to compile, and no arm may be a stub, so Tasks 2 and 3 land as one commit, in this order: this task's Steps 1-3 (its tests, then `wrapper.rs`'s constants and the new `Invocation`/`parse` above), Task 3's Steps 1-3 (its integration tests, then `run_with` and the three runners, which replace `run`), then Step 4 below (both tasks' tests) and one commit with the subject in Step 5. Between Step 3 here and Task 3's Step 3 the crate does not compile; that is expected.

- [x] **Step 4: Run to verify they pass** — after Task 3's Step 3 is in place:

Run: `cargo nextest run --locked -p overlord cli::lavish lavish::wrapper`

- [x] **Step 5: Commit** (together with Task 3):

```bash
git add crates/overlord/src
git commit -m "feat(lavish): design, playbook, export, libraries and help through overlord lavish, poll/reply/share/stop/setup refused"
```

---

### Task 3: Running them: guidance, pass-through, help

**Files:**
- Modify: `crates/overlord/src/cli/lavish.rs` (`run` → `run_with`, the three runners)
- Create: `crates/overlord/tests/it/lavish_wrapper.rs`; Modify: `crates/overlord/tests/it/main.rs` (`mod lavish_wrapper;`)

**Interfaces:**
- Consumes: `Tools::{of, of_in, argv, env}`, `wrapper::{with_block, HELP_PREAMBLE, Refusal}`, `Exec`.
- Produces: `cli::lavish::run_with(env: &Env, exec: &dyn Exec, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32`; `run(env, args, out, err)` = `run_with` over `RealExec::new(Env::empty())`. `RealExec` clears the child's environment and sets its base plus the call's `Add` (`exec.rs:224-250`, `env_clear().envs(environ(call))`), so with an empty base every lavish process (and node's `--version` probe) sees only what the call adds: `Tools::env()`. `env` stays the client's for resolving node, the install, `HOME` and `PATH`. Behaviour:
  - `design`, `playbook …` print the block, a rule line, then lavish's output; a lavish that fails (unknown playbook id) prints its own output alone and its code.
  - `export …`, `libraries …` print lavish's stdout and stderr unchanged, with its exit code. `libraries` keeps lavish's state under `<state>/lavish` (where its `excalidraw-libraries` folder is); `design`, `playbook`, `export` and `--help` use a throwaway state dir, so the command opens none of the client's state.
  - `--help`, `<command> --help`: `HELP_PREAMBLE`, then lavish's help.
  - refused words: `overlord lavish: <text>` on stderr, exit 2, no node run.
  - A missing node or install: `overlord lavish: …run `overlord doctor --host --fix``, exit 1.
  - Every lavish call's environment is exactly `Tools::env()`: `HOME`, `LAVISH_AXI_NO_OPEN`, `LAVISH_AXI_STATE_DIR`, `LAVISH_AXI_TELEMETRY`, `PATH`; `OVERLORD_TOKEN` and the rest of the client's environment never reach lavish.

- [x] **Step 1: Write the failing tests** — `crates/overlord/tests/it/lavish_wrapper.rs`:

```rust
//! `overlord lavish`'s wrapper: the design block around lavish's guidance, pass-through, help, refusals, against a fake
//! `Exec` standing in for node running lavish's cli; and once through `run` with a real process, to prove lavish gets a
//! cleared environment.

use crate::lavish_support;

use overlord::cli::lavish::run_with;
use overlord::lavish::wrapper::{DESIGN_BLOCK, HELP_PREAMBLE};
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::Env;
use overlord_testkit::World;

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

struct Host {
    world: World,
    env: Env,
}

fn host() -> Host {
    let world = World::new();
    let env = lavish_support::lavish_root(&world);
    Host { world, env }
}

fn go(host: &Host, exec: &FakeExec, args: &[&str]) -> (i32, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_with(&host.env, exec, &words(args), &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn node() -> FakeExec {
    FakeExec::new().on("--version", Ran::ok("v26.13.1\n"))
}

fn lavish_calls(exec: &FakeExec) -> Vec<overlord_core::exec::Call> {
    exec.calls().into_iter().filter(|c| c.argv.iter().any(|a| a.ends_with("cli.mjs"))).collect()
}

fn state_of(call: &overlord_core::exec::Call) -> String {
    let overlord_core::exec::CallEnv::Add(vars) = &call.env;
    vars["LAVISH_AXI_STATE_DIR"].clone()
}

#[test]
fn design_prints_the_block_a_rule_then_lavishs_own_guidance_unchanged() {
    let host = host();
    let exec = node().on("cli.mjs design", Ran::ok("design:\n  summary: lavish's\n"));
    let (code, out, err) = go(&host, &exec, &["design"]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.starts_with(DESIGN_BLOCK.trim_end()), "{out}");
    assert!(out.ends_with("\n\n---\n\ndesign:\n  summary: lavish's\n"), "{out}");
    let calls = lavish_calls(&exec);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].argv[2..], ["design"]);
    let overlord_core::exec::CallEnv::Add(vars) = &calls[0].env;
    assert_eq!(vars["LAVISH_AXI_NO_OPEN"], "1");
    assert_eq!(vars["LAVISH_AXI_TELEMETRY"], "0");
    // No state of the client's own: a throwaway directory, gone after the run.
    let state = state_of(&calls[0]);
    assert!(!state.ends_with("/lavish") && !std::path::Path::new(&state).exists(), "{state}");
}

#[test]
fn a_playbook_takes_its_id_and_a_failing_lavish_prints_alone_with_its_code() {
    let host = host();
    let exec = node()
        .on("cli.mjs playbook input", Ran::ok("playbook:\n  id: input\n"))
        .on("cli.mjs playbook nope", Ran { code: 1, out: String::new(), err: "error: unknown playbook\n".into(), ..Ran::code(1) });
    let (code, out, _) = go(&host, &exec, &["playbook", "input"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("# Overlord's look") && out.ends_with("playbook:\n  id: input\n"), "{out}");
    let (code, out, err) = go(&host, &exec, &["playbook", "nope"]);
    assert_eq!((code, out.as_str(), err.as_str()), (1, "", "error: unknown playbook\n"));
}

#[test]
fn export_and_libraries_pass_through_unchanged_and_libraries_keeps_the_state_dir() {
    let host = host();
    let exec = node()
        .on("cli.mjs export", Ran::ok("export:\n  output: /tmp/x.html\n"))
        .on("cli.mjs libraries", Ran::ok("libraries: []\n").with_err("note\n"));
    let (code, out, err) = go(&host, &exec, &["export", "a.html", "--out", "/tmp/x.html"]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "export:\n  output: /tmp/x.html\n", ""));
    let (code, out, err) = go(&host, &exec, &["libraries"]);
    assert_eq!((code, out.as_str(), err.as_str()), (0, "libraries: []\n", "note\n"));
    let calls = lavish_calls(&exec);
    assert_eq!(calls[0].argv[2..], ["export", "a.html", "--out", "/tmp/x.html"]);
    assert!(!state_of(&calls[0]).ends_with("/lavish"));
    assert!(state_of(&calls[1]).starts_with(&host.world.state_dir().to_string_lossy().into_owned()));
    assert!(state_of(&calls[1]).ends_with("/lavish"));
}

#[test]
fn help_is_the_preamble_then_lavishs_help_for_the_command() {
    let host = host();
    let exec = node()
        .on("cli.mjs --help", Ran::ok("bin: lavish-axi\n"))
        .on("cli.mjs poll --help", Ran::ok("Usage: lavish-axi poll\n"));
    let (code, out, _) = go(&host, &exec, &["--help"]);
    assert_eq!(code, 0);
    assert_eq!(out, format!("{HELP_PREAMBLE}bin: lavish-axi\n"));
    let (_, out, _) = go(&host, &exec, &["poll", "--help"]);
    assert_eq!(out, format!("{HELP_PREAMBLE}Usage: lavish-axi poll\n"));
}

#[test]
fn what_overlord_replaces_exits_2_without_running_node() {
    let host = host();
    for (args, says) in [
        (&["poll", "a.html"][..], "Overlord delivers the user's feedback as messages in your chat; answer there."),
        (&["reply", "a.html"], "Overlord delivers the user's feedback"),
        (&["share", "a.html"], "third-party host"),
        (&["stop"], "overlordd runs the server"),
        (&["setup", "hooks"], "hooks are not used"),
    ] {
        let exec = node();
        let (code, out, err) = go(&host, &exec, args);
        assert_eq!((code, out.as_str()), (2, ""), "{args:?}");
        assert!(err.starts_with("overlord lavish: ") && err.contains(says), "{err}");
        assert!(exec.calls().is_empty(), "{args:?} ran something");
    }
}

#[test]
fn a_missing_install_says_to_run_doctor() {
    let host = host();
    let (code, out, err) = go(&Host { env: Env::empty().with("OVERLORD_ROOT", host.world.root().join("nowhere").to_string_lossy()).with("OVERLORD_STATE_DIR", host.world.state_dir().to_string_lossy()).with("PATH", "/nonexistent"), world: World::new() }, &node(), &["design"]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.contains("overlord doctor --host --fix"), "{err}");
}

#[test]
fn the_childs_environment_is_toolss_alone_whatever_the_client_holds() {
    let host = host();
    let env = host
        .env
        .clone()
        .with("OVERLORD_TOKEN", "secret-token")
        .with("OVERLORD_URL", "http://127.0.0.1:1")
        .with("LAVISH_AXI_PORT", "4387");
    let exec = node().on("cli.mjs export", Ran::ok("export: {}\n"));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(run_with(&env, &exec, &words(&["export", "a.html"]), &mut out, &mut err), 0);
    let calls = lavish_calls(&exec);
    let overlord_core::exec::CallEnv::Add(vars) = &calls[0].env;
    assert_eq!(
        vars.keys().map(String::as_str).collect::<Vec<_>>(),
        ["HOME", "LAVISH_AXI_NO_OPEN", "LAVISH_AXI_STATE_DIR", "LAVISH_AXI_TELEMETRY", "PATH"]
    );
    assert!(!vars.contains_key("OVERLORD_TOKEN"));
    let node_dir = format!("{}/bin", host.env.get("OVERLORD_ROOT").unwrap());
    assert!(vars["PATH"].starts_with(&node_dir), "{}", vars["PATH"]);
}

/// Through `run` (production's `RealExec`), with a "node" that prints its environment: the client's `OVERLORD_TOKEN`
/// and test markers are absent, `Tools::env()`'s five are there.
#[test]
fn run_hands_lavish_nothing_of_the_clients_environment() {
    use std::os::unix::fs::PermissionsExt as _;
    let host = host();
    let node = std::path::Path::new(host.env.get("OVERLORD_ROOT").unwrap()).join("bin/node");
    std::fs::write(&node, "#!/bin/sh\nif [ \"$1\" = --version ]; then echo v26.13.1; else /usr/bin/env; fi\n").unwrap();
    std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
    let env = host.env.clone().with("OVERLORD_TOKEN", "secret-token").with("OVERLORD_CANARY", "1");
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = overlord::cli::lavish::run(&env, &words(&["export", "a.html"]), &mut out, &mut err);
    let (out, err) = (String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap());
    assert_eq!(code, 0, "{err}");
    let names: Vec<&str> = out.lines().filter_map(|l| l.split_once('=').map(|(k, _)| k)).collect();
    for absent in ["OVERLORD_TOKEN", "OVERLORD_CANARY", "OVERLORD_STATE_DIR", "OVERLORD_UNDER_TEST"] {
        assert!(!names.contains(&absent), "{absent} reached lavish:\n{out}");
    }
    for present in ["HOME", "PATH", "LAVISH_AXI_STATE_DIR", "LAVISH_AXI_NO_OPEN", "LAVISH_AXI_TELEMETRY"] {
        assert!(names.contains(&present), "{present} missing:\n{out}");
    }
}
```

(`Ran`'s fields are all public, `exec.rs:154-165`, so the struct literal compiles; `Ran::code(1).with_err("error: unknown playbook\n")` is the shorter spelling. The real-process test needs `/bin/sh` and `/usr/bin/env`, both on every macOS and Linux host CI uses; the shell may add `PWD`, `SHLVL` or `_` of its own, so it checks names present and absent, not the exact set, which the fake-`Exec` test pins.)

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord --test it lavish_wrapper`
Expected: compile errors (`run_with`).

- [x] **Step 3: Implement** in `cli/lavish.rs`:

```rust
use overlord_core::exec::{Call, Exec, RealExec};

use crate::lavish::tools::Tools;
use crate::lavish::wrapper::{HELP_PREAMBLE, with_block};

/// What a command printed and the code it exits with.
struct Done {
    out: String,
    err: String,
    code: i32,
}

impl Done {
    fn text(out: String) -> Done {
        Done { out, err: String::new(), code: 0 }
    }
}

/// lavish's own command (`node cli.mjs <args>`), its stdout, stderr and code as they came. `keep_state` says whether
/// lavish's state dir is Overlord's (`<state>/lavish`, where `libraries` keeps its folder) or a throwaway one: nothing
/// else of these commands is state, and the client never opens the server's. The call adds `Tools::env()` and nothing
/// else; `run`'s `RealExec` has an empty base, so that is the child's whole environment.
fn lavish(env: &Env, exec: &dyn Exec, args: &[String], keep_state: bool) -> Result<overlord_core::exec::Ran, Error> {
    let scratch = if keep_state {
        None
    } else {
        Some(tempfile::tempdir().map_err(|e| Error::internal(format!("a scratch state dir: {e}")))?)
    };
    let tools = match &scratch {
        Some(dir) => Tools::of_in(env, exec, dir.path().to_path_buf())?,
        None => Tools::of(env, exec)?,
    };
    let mut call = Call::new(tools.argv(args)).timeout(Duration::from_secs(120));
    for (name, value) in tools.env() {
        call = call.env_add(&name, value);
    }
    Ok(exec.run(&call))
}

fn guidance(env: &Env, exec: &dyn Exec, args: &[String]) -> Result<Done, Error> {
    let ran = lavish(env, exec, args, false)?;
    if ran.code != 0 {
        return Ok(Done { out: ran.out, err: ran.err, code: ran.code });
    }
    Ok(Done { out: with_block(&ran.out), err: ran.err, code: 0 })
}

fn pass(env: &Env, exec: &dyn Exec, args: &[String]) -> Result<Done, Error> {
    let keep = args.first().map(String::as_str) == Some("libraries");
    let ran = lavish(env, exec, args, keep)?;
    Ok(Done { out: ran.out, err: ran.err, code: ran.code })
}

fn help(env: &Env, exec: &dyn Exec, command: Option<&str>) -> Result<Done, Error> {
    let args: Vec<String> = command
        .into_iter()
        .map(str::to_owned)
        .chain(["--help".to_owned()])
        .collect();
    let ran = lavish(env, exec, &args, false)?;
    Ok(Done { out: format!("{HELP_PREAMBLE}{}", ran.out), err: ran.err, code: ran.code })
}

/// `overlord lavish <args>`: its exit code (0 done, 1 refused or failed, 2 usage or a word Overlord replaces).
pub fn run(env: &Env, args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    // An empty base: lavish's processes get `Tools::env()` alone, never the client's token or anything else it holds.
    run_with(env, &RealExec::new(Env::empty()), args, out, err)
}

/// [`run`] over `exec` (a test's fake node).
pub fn run_with(
    env: &Env,
    exec: &dyn Exec,
    args: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let invocation = match parse(args) {
        Ok(invocation) => invocation,
        Err(why) => {
            let _ = writeln!(err, "overlord lavish: {why}\n{USAGE}");
            return 2;
        }
    };
    let ran = match invocation {
        Invocation::Publish { file } => publish(env, &file).map(Done::text),
        Invocation::End { file } => end(env, &file).map(Done::text),
        Invocation::Guidance { args } => guidance(env, exec, &args),
        Invocation::Pass { args } => pass(env, exec, &args),
        Invocation::Help { command } => help(env, exec, command.as_deref()),
        Invocation::Refused(refusal) => {
            let _ = writeln!(err, "overlord lavish: {}", refusal.text());
            return 2;
        }
    };
    match ran {
        Ok(done) => {
            let _ = out.write_all(done.out.as_bytes());
            let _ = out.flush();
            let _ = err.write_all(done.err.as_bytes());
            let _ = err.flush();
            done.code
        }
        Err(e) => {
            let _ = writeln!(err, "overlord lavish: {}", e.message());
            1
        }
    }
}
```

Remove PR 2's `run` (this replaces it). `USAGE` gains the new lines:

```rust
const USAGE: &str = "usage: overlord lavish <html-file> [--no-open] [--no-gate] [--reopen]\n       overlord lavish end <html-file>\n       overlord lavish design | playbook [id] | export <html-file> [--out <path>] | libraries [--search <text>]\n       overlord lavish --help";
```

(`tempfile` is a regular dependency of the crate: `crates/overlord/Cargo.toml`.)

`tests/it/lavish_cli.rs` needs no change: its usage assertions look for `usage: overlord lavish <html-file>`, which the new `USAGE` still starts with.

- [x] **Step 4: Run to verify they pass** (this is Task 2's Step 4 as well):

Run: `cargo nextest run --locked -p overlord --test it lavish_wrapper lavish_cli` and `cargo nextest run --locked -p overlord cli::lavish lavish::wrapper`
Expected: PASS.

- [x] **Step 5: Commit** (once, for Tasks 2 and 3, with Task 2's subject).

---

### Task 4: The skill's packaging patch

**Files:**
- Modify: `skills/lavish/SKILL.md`, `packaging/pins.lock` (the `skill lavish` row's checksum, by the recipe), `crates/overlord/src/session_files/pipelines.rs` (the agreement test), `README.md` (the packaging-patch parenthetical)

**Interfaces:**
- Consumes: `just skill-pin`.
- Produces: `skills/lavish/SKILL.md` with `npx -y lavish-axi@0.1.100` replaced by `overlord lavish` everywhere (the one patch), re-pinned at 0.1.100.

- [x] **Step 1: Write the failing test.** In `pipelines.rs`, replace the tail of `the_design_tools_pins_agree_with_the_vendored_skills` (from `let lavish = …` to the end of the function):

```rust
        let lavish = std::fs::read_to_string(root.join("lavish/SKILL.md")).unwrap();
        assert!(lavish.contains("invoke it with `overlord lavish <html-file>`"));
        assert!(lavish.contains("`overlord lavish design`"));
        assert!(!lavish.contains("npx"), "the skill still names npx");
        assert!(!lavish.contains("lavish-axi@"), "the skill still names a lavish-axi version");
```

(the `Kind` import stays used by the engine assertions above it).

- [x] **Step 2: Run to verify it fails**

Run: `cargo nextest run --locked -p overlord session_files::pipelines::tests::the_design_tools_pins_agree_with_the_vendored_skills`
Expected: FAIL (the skill still says `npx -y lavish-axi@0.1.100`).

- [x] **Step 3: Apply the patch and re-pin.**

```bash
sed -i.bak 's/npx -y lavish-axi@0\.1\.100/overlord lavish/g' skills/lavish/SKILL.md && rm skills/lavish/SKILL.md.bak
git diff --stat skills/lavish
just skill-pin lavish 0.1.100
```

Expected: the diff touches lines 21-27 only; lines read, for example, `- \`overlord lavish --help\` for commands and the review-loop workflow` and `You do not need lavish-axi installed globally - invoke it with \`overlord lavish <html-file>\`.`; `just skill-pin` prints `skill lavish 0.1.100 <new sha256>` and rewrites that row of `packaging/pins.lock` (its source, `kunchenguid/lavish-axi@952b…:skills/lavish`, stays: the files are upstream's at that commit plus the one patch).

`README.md`, the "Bump a pin" bullet for `impeccable` or `lavish`: replace

```
(lavish: every `npx -y lavish-axi` becomes `npx -y lavish-axi@<npm row's version>`)
```

with

```
(lavish: every `npx -y lavish-axi` becomes `overlord lavish`)
```

(upstream's `skills/lavish/SKILL.md` says `npx -y lavish-axi` with no version, as the copy in the 0.1.100 npm package shows; today's patch is what adds `@<version>`, so the new patch replaces upstream's bare `npx -y lavish-axi`, and this repository's copy reaches the same text from `npx -y lavish-axi@0.1.100` by Step 3's `sed`).

Then add one paragraph to "Install the skills", right after the bullet list of pinned tools (whose last bullet, lavish-axi's, PR 2's Task 4 rewrote) and before the paragraph that starts "When an Overlord session and `~/.agents/skills` both hold a skill": "Agents run lavish as `overlord lavish <html-file>`, which publishes the artifact to the web app; `overlord lavish design` prints Overlord's design block before lavish's guidance." Touch nothing else of the README: the rest of the "Bump a pin" bullet is rewritten by the archive PR.

- [x] **Step 4: Run to verify it passes**

Run: `cargo nextest run --locked -p overlord session_files::pipelines pinned_installs`
Expected: PASS (`each_skills_files_match_its_pinned_checksum` proves the re-pin).

- [x] **Step 5: Commit**

```bash
git add skills/lavish/SKILL.md packaging/pins.lock crates/overlord/src/session_files/pipelines.rs README.md
git commit -m "feat(lavish): the skill runs overlord lavish instead of npx"
```

---

### Task 5: The `design` rule publishes to Overlord

> **Amended at execution:** the live `design` rule was amended by the workspace (rule override), so Step 1's text below is superseded: `worker.md` carries the amended text (critique first, then "The user left the shape open" / "The user specified the shape" branches) with only the lavish wording changed to publishing to Overlord. `docs/FEATURES.md`'s row follows that branching.

**Files:**
- Modify: `crates/overlord/templates/worker.md:175-185`, `docs/FEATURES.md:138` (and a new row after it), `crates/overlord-testkit/goldens/cli/config-get/stdout`, `crates/overlord-testkit/goldens/render/brief.json`

**Interfaces:**
- Consumes: `just golden-bless` (CLI goldens) and `OVERLORD_GOLDEN_BLESS=1` on `swarm::brief`'s unit test (`render/brief.json`).
- Produces: the rule `design` of the worker brief; the two goldens that quote it re-blessed.

- [x] **Step 1: Edit the rule.** Replace the whole `<rule id="design">` block of `crates/overlord/templates/worker.md` with:

```
<rule id="design">
   {{ A_ticket }} that asks to change, revise, refactor or rework an interface (a web page, an app screen, a document
   layout) runs these steps in this order, before any code: (1) `impeccable` `critique` on what exists, and fix every
   error and problem it finds; (2) `impeccable` `design` or `harden`, then 3 to 4 alternatives in one `lavish` artifact
   published to Overlord (`overlord lavish <file>`; the `lavish` skill and `overlord lavish design` give the rest), and
   end your turn: the user's choice and comments arrive as messages in your chat; (3) build only the chosen alternative.
   Read `skill://impeccable` and `skill://lavish` first; either skill missing: `BLOCKED:` to {{ MAIN }} and wait, never
   design without them. A backend-only refactor, or a defect with one obvious fix, is not a design change: skip all of
   this. The artifact's feedback is the user's own review surface, so it is the one exception to rule `ask`: the choice is
   made there and never relayed through {{ MAIN }}; every other decision still goes to {{ MAIN }}. The alternatives and
   the chosen one go on the {{ t_ticket }} as a note (rule `ticket`).
</rule>
```

`docs/FEATURES.md:138`: in the row's text replace "presents 3 to 4 alternatives in a `lavish` review and builds only the one chosen there" with "publishes 3 to 4 alternatives as a `lavish` artifact to Overlord and builds only the one the user chooses in its panel".

Then add, right after that row (the table of "Roles, schedules and the sessions CLI"), the row for the command itself:

```
| Lavish artifacts: CLI `overlord lavish <html-file>` publishes an HTML artifact to the web app and `overlord lavish end <html-file>` ends it; the user's feedback arrives as messages in the session's chat. `overlord lavish design` and `playbook [id]` print Overlord's design block before lavish's guidance, `export` and `libraries` run lavish's own, `--help` shows lavish's help under a note on what Overlord replaces, and `poll`, `reply`, `share`, `stop`, `setup` and `server` are refused | (terminal) | — | none | `crates/overlord/src/cli/lavish.rs`, `crates/overlord/src/lavish/wrapper.rs`, `packaging/lavish/design-block.md` |
```

- [x] **Step 2: Run to see the goldens fail**

Run: `cargo nextest run --locked -p overlord --test it goldens::` and `cargo nextest run --locked -p overlord swarm::brief::tests::render_brief_matches_its_golden`
Expected: the first fails on exactly the case `cli::config-get`, the second fails; both outputs quote the old rule. `render/brief.json` is not a case of `goldens::`: `goldens::renders` only runs the exports of `overlord_testkit::golden::renders::registry()`, which holds `src/core/template.ts#render` alone (`crates/overlord-testkit/src/golden/renders.rs:41-45`); the brief's golden is checked, and blessed, by `render_brief_matches_its_golden` (`crates/overlord/src/swarm/brief.rs:363-410`).

- [x] **Step 3: Re-bless and review the diff**

```bash
just golden-bless config-get
OVERLORD_GOLDEN_BLESS=1 cargo nextest run --locked -p overlord swarm::brief::tests::render_brief_matches_its_golden
git diff --stat crates/overlord-testkit/goldens
git diff crates/overlord-testkit/goldens | grep '^[-+]' | grep -v '^[-+][-+]' | cut -c1-200
```

Expected: only `cli/config-get/stdout` and `render/brief.json` change (`just golden-bless config-get` matches no other CLI case, and the exact test filter runs no other blessing test of `swarm::brief`); in `config-get/stdout` two lines change (the `default` and the `value` of the worker prompt, both carry the rule), in `brief.json` one (the bless rewrites `output` with `serde_json` in `preserve_order`, so the keys keep their order, as in #917's one-line diff). Each changed line differs from its old self only inside the `design` rule's text.

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord --test it goldens:: rule_cli prompts` and `cargo nextest run --locked -p overlord swarm::rules swarm::brief`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/overlord/templates/worker.md docs/FEATURES.md crates/overlord-testkit/goldens
git commit -m "feat(lavish): the design rule publishes its alternatives to Overlord"
```

---

## Spec corrections

1. **§6's table lists `poll`, `reply`, `share`, `stop`, `setup` and says nothing of `server` or `open`.** lavish's own `server` would start a second server on :4387 beside Overlord's (and answers to no capability); `parse` refuses it with the `stop`/`setup` text (`Refusal::Server`). `open <file>` is lavish's explicit spelling of what a bare file does: it is read as a publish. Evidence: lavish 0.1.100's `COMMANDS` set (`cli.mjs:12909-12922`) and the handler map `run()` passes to `runAxiCli` (`cli.mjs:13032-13045`): `open, poll, reply, end, stop, server, playbook, design, setup, export, share, libraries`.
2. **§6 pass-through "with `LAVISH_AXI_STATE_DIR=<state>/lavish`".** `design`, `playbook`, `export`, `--help` and `<command> --help` read no state and need no server (lavish 0.1.100: `run()` only `mkdir -p`s the state dir, `cli.mjs:13002-13008` and `:4614-4616`; top-level `--help` lists no sessions, `:13011` and `:13028`; command help is static text, `:14878-14880`), and the client otherwise opens none of overlordd's state (`client.rs:5`). They run with a throwaway state dir. `libraries` is the one exception, as the spec says: it lists the `excalidraw-libraries` folder inside lavish's state dir (`cli.mjs:13863-13873`), so it runs with `<state>/lavish`, which it only reads (beyond lavish's `mkdir -p` of a directory overlordd's server already uses).
3. **§6 "prints its output unchanged".** True of `export` and `libraries`. For `design` and `playbook` the block precedes lavish's output; when lavish itself fails (an unknown playbook id) its output and code are printed alone, since a design block above an error says nothing.
4. **§6 "`overlord lavish --help`, `<command> --help`: three lines on what Overlord replaces, then lavish's help".** `--help` is read anywhere in the words; the command whose help is asked is the first word that is one of lavish's commands, else lavish's top-level help.
5. **§5 point 6 "No whiteboard opt-in (`data-lavish-whiteboard`)" and point 7 "a diagram (Mermaid without the whiteboard)".** In lavish 0.1.100 the whiteboard opt-in is Mermaid itself: "Mermaid is the whiteboard opt-in, not the diagram default: only when the user asks for an editable whiteboard, author that diagram as Mermaid in a `.mermaid` container" (`cli.mjs:13108`, and the design output's `use_when`, `:599`: "Every other figure is hand-authored inline SVG per the diagram playbook"); no `data-lavish-whiteboard` attribute exists in its `dist/` (only `lavish-whiteboard-*` class names in `chrome-client.js` and `whiteboard/`). A Mermaid recipe would therefore turn on the whiteboard the viewer does not serve. The block names both opt-ins (`data-lavish-whiteboard`, kept as the spec words it, and a `.mermaid` container), and its diagram recipe is hand-authored inline SVG coloured from daisyUI variables.
6. **§6 "Pass-through runs … with `LAVISH_AXI_STATE_DIR=…`, `LAVISH_AXI_NO_OPEN=1` and `LAVISH_AXI_TELEMETRY=0`".** The spec names the variables added, not what else the child inherits. The child starts from a cleared environment, as the server does (`run` uses `RealExec::new(Env::empty())`; `RealExec` runs `env_clear()` then sets base plus the call's variables, `exec.rs:224-250`), and gets exactly `Tools::env()` (`adapter::child_env`: those three, `HOME`, and `PATH` with node's folder first). Nothing of the client's environment, `OVERLORD_TOKEN` first of all, reaches lavish's process.

## Self-review

- **Spec coverage.** §5's design block and its nine points, their order and the five recipes (Task 1, with a test that holds the recipes to the block's own rules); §6's `overlord lavish` table: `design`, `playbook [id]`, `export`, `libraries`, help with the preamble, the refusals and their exits, a missing install (Tasks 2-3); the skill's substitution, `pipelines.rs`'s test, `just skill-pin lavish 0.1.100`, README's packaging-patch paragraph (Task 4); the `design` rule and its two goldens (Task 5, `docs/FEATURES.md` follows its wording). Not here: the publish command and `end` (PR 2), the design lint and eval (PR 6), the bump recipe and README procedure (PR 7).
- **Placeholder scan.** None; the one filled-by-command value, the skill's new checksum, comes from `just skill-pin` in Task 4.
- **Type consistency.** `Invocation::{Publish, End, Guidance, Pass, Help, Refused}`, `Refusal::{Feedback, Share, Server}`, `wrapper::{DESIGN_BLOCK, RULE, with_block, HELP_PREAMBLE, COMMANDS}`, `run`/`run_with`, `Tools::{of, of_in, argv, env}` are spelled the same wherever used.
