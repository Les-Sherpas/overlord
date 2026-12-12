//! What a command costs the host while it runs. Each segment costs the repository's rank (the
//! footprint analysis, `process-footprint`) of the script or recipe it invokes, never a word that merely names one,
//! raised to its launcher's known class when that is heavier; with no rank, the launcher's class. Grown from the old
//! overlord's `load_of`, which took a rank wherever its name appeared.

use overlord_core::processes::load::segments;
use serde::{Deserialize, Serialize};

/// How much a command takes to run; the order is the rank.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Load {
    None,
    Light,
    Medium,
    Heavy,
}

impl Load {
    /// The load a stored rank names (`footprint_commands.load`); `None` for a word that is no load.
    pub fn parse(text: &str) -> Option<Load> {
        match text {
            "none" => Some(Load::None),
            "light" => Some(Load::Light),
            "medium" => Some(Load::Medium),
            "heavy" => Some(Load::Heavy),
            _ => None,
        }
    }

    /// Its word, as JSON and the db spell it.
    pub fn as_str(self) -> &'static str {
        match self {
            Load::None => "none",
            Load::Light => "light",
            Load::Medium => "medium",
            Load::Heavy => "heavy",
        }
    }
}

/// One command a repository defines, ranked by the footprint analysis.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ranked {
    /// The command as invoked: a justfile recipe, a package.json script (`test`, `check`, `e2e`).
    pub name: String,
    pub load: Load,
    /// The model's reason, 80 characters at most.
    pub why: String,
    /// The defining file, relative to the repository root (`package.json`, `web/package.json`).
    pub file: String,
}

/// A command's price, and the rank that set it; `None` when its launcher's class did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Priced {
    pub load: Load,
    pub by: Option<Ranked>,
}

/// The class of a launcher this table knows.
fn class_of(name: &str) -> Option<Load> {
    Some(match name {
        "biome" | "cargo-fmt" | "eslint" | "gofmt" | "prettier" | "rustfmt" | "tsc" => Load::Light,
        "cargo" | "cmake" | "docker" | "gradle" | "gradlew" | "mvn" | "mvnw" | "playwright"
        | "podman" | "rustc" | "swift" | "terraform" | "xcodebuild" => Load::Heavy,
        _ => return None,
    })
}

/// Launchers that run a package named by their next word: `bunx playwright`, `npx tsc`.
const RUNNERS: [&str; 3] = ["bunx", "npx", "pnpx"];

fn base(word: &str) -> &str {
    word.rsplit_once('/').map_or(word, |(_, last)| last)
}

/// The class of a known launcher, from a segment's first words; `None` for one this table does not know.
fn known_class(words: &[&str]) -> Option<Load> {
    let first = base(words.first().copied().unwrap_or(""));
    if first == "bun" && words.get(1) == Some(&"test") {
        return Some(Load::Heavy);
    }
    // `bunx --bun playwright`: the package is the first word that is not a flag.
    let name = if RUNNERS.contains(&first) {
        base(
            words
                .iter()
                .skip(1)
                .copied()
                .find(|w| !w.starts_with('-'))
                .unwrap_or(""),
        )
    } else {
        first
    };
    class_of(name)
}

/// Which file defines what a runner invokes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Package,
    Just,
    Make,
}

#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "TS's `endsWith(\".mk\")`: make reads `.mk` includes by their exact name"
)]
fn kind_of(file: &str) -> Option<Kind> {
    let name = base(file);
    if name == "package.json" {
        return Some(Kind::Package);
    }
    if matches!(name, "justfile" | "Justfile" | ".justfile") {
        return Some(Kind::Just);
    }
    let make = matches!(name, "Makefile" | "makefile" | "GNUmakefile");
    (make || name.ends_with(".mk")).then_some(Kind::Make)
}

/// A runner's own subcommands: `bun install` installs, it never runs a script named `install`.
fn own(runner: &str) -> Option<&'static str> {
    match runner {
        "bun" => Some(
            "test x repl exec install i add a remove rm update outdated link unlink publish patch pm init create c upgrade build audit info why",
        ),
        "pnpm" => Some(
            "add install i update up remove rm link unlink import rebuild prune fetch patch exec dlx create publish pack outdated list ls why audit store env setup init deploy licenses config",
        ),
        "yarn" => Some(
            "add install remove up upgrade dlx exec why info init npm pack workspace workspaces set config node plugin version cache constraints dedupe explain link unlink patch rebuild search stage unplug publish",
        ),
        _ => None,
    }
}

/// npm's shorthands for `npm run <script>`.
fn npm_short(word: &str) -> Option<&str> {
    match word {
        "test" | "t" | "tst" => Some("test"),
        "start" | "stop" | "restart" => Some(word),
        _ => None,
    }
}

const NPM_RUN: [&str; 4] = ["run", "run-script", "rum", "urn"];

/// A file a runner executes (`bun scripts/x.ts`), never a script name.
fn is_file(name: &str) -> bool {
    name.contains('/')
        || [".js", ".ts", ".cjs", ".mjs", ".cts", ".mts"]
            .iter()
            .any(|ext| name.ends_with(ext))
}

/// Flags whose value is the next word, per runner: `pnpm --filter web e2e` runs `e2e`, not `web`.
fn valued(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Package => &["--filter", "-F", "-C", "--dir", "--cwd", "--prefix"],
        Kind::Just => &["-f", "--justfile", "-d", "--working-directory"],
        Kind::Make => &["-C", "-f", "-I", "-o", "-W", "--directory", "--file"],
    }
}

/// The words of `words` that are not flags or a flag's value; just's `--set` takes two.
fn operands<'a>(words: &[&'a str], valued: &[&str]) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(&word) = words.get(at) {
        if word == "--set" {
            at += 3;
        } else if valued.contains(&word) {
            at += 2;
        } else {
            if !word.starts_with('-') {
                out.push(word);
            }
            at += 1;
        }
    }
    out
}

/// The scripts or recipes a segment invokes, and the kind of file that defines them; `None` when it runs none.
fn invoked<'a>(words: &[&'a str]) -> Option<(Kind, Vec<&'a str>)> {
    let runner = base(words.first().copied().unwrap_or(""));
    let rest = words.get(1..).unwrap_or(&[]);
    if runner == "just" {
        // Several parameterless recipes run in one call (`just fmt test`); a parameter matches only a recipe of its name.
        return Some((Kind::Just, operands(rest, valued(Kind::Just))));
    }
    if runner == "make" {
        let targets = operands(rest, valued(Kind::Make))
            .into_iter()
            .filter(|w| !w.contains('='))
            .collect();
        return Some((Kind::Make, targets));
    }
    let args = operands(rest, valued(Kind::Package));
    let first = args.first().copied();
    let second = args.get(1).copied();
    if runner == "npm" {
        let first = first.unwrap_or("");
        let name = if NPM_RUN.contains(&first) {
            second
        } else {
            npm_short(first)
        };
        return Some((Kind::Package, name.into_iter().collect()));
    }
    let own = own(runner)?;
    let first = first?;
    let name = if first == "run" { second } else { Some(first) };
    let runs = name.filter(|n| !is_file(n) && (first == "run" || !own.split(' ').any(|o| o == *n)));
    Some((Kind::Package, runs.into_iter().collect()))
}

/// A segment's price: its rank raised to its launcher's known class (a tie names the rank), else that class.
pub fn price_segment(hit: Option<&Ranked>, cls: Option<Load>) -> Priced {
    let Some(hit) = hit else {
        return Priced {
            by: None,
            load: cls.unwrap_or(Load::Medium),
        };
    };
    match cls {
        Some(cls) if hit.load < cls => Priced {
            by: None,
            load: cls,
        },
        _ => Priced {
            by: Some(hit.clone()),
            load: hit.load,
        },
    }
}

/// The price of `command`: each segment costs [`price_segment`] of the first rank in `ranked` it invokes, and the
/// heaviest segment decides (the first of equals). So a ranked light segment never hides an unranked heavy one
/// (`bun run lint && cargo build` is heavy), and `bunx playwright test` is never priced by a `test` script.
pub fn load_of(command: &str, ranked: &[Ranked]) -> Priced {
    let mut price: Option<Priced> = None;
    for segment in segments(command) {
        let runs = invoked(&segment);
        let mut hit: Option<&Ranked> = None;
        if let Some((kind, names)) = &runs {
            for r in ranked {
                let named = kind_of(&r.file) == Some(*kind) && names.contains(&r.name.as_str());
                // The heaviest named rank, the first of equals: `just fmt test` costs its test recipe.
                if named && hit.is_none_or(|h| r.load > h.load) {
                    hit = Some(r);
                }
            }
        }
        let here = price_segment(hit, known_class(&segment));
        if price.as_ref().is_none_or(|p| here.load > p.load) {
            price = Some(here);
        }
    }
    price.unwrap_or(Priced {
        by: None,
        load: Load::Medium,
    })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::{Load, Priced, Ranked, load_of, price_segment};

    fn rank(name: &str, load: Load) -> Ranked {
        rank_in(name, load, "justfile")
    }
    fn rank_in(name: &str, load: Load, file: &str) -> Ranked {
        Ranked {
            file: file.into(),
            load,
            name: name.into(),
            why: String::new(),
        }
    }
    fn script(name: &str, load: Load) -> Ranked {
        rank_in(name, load, "package.json")
    }
    fn load(command: &str, ranked: &[Ranked]) -> Load {
        load_of(command, ranked).load
    }
    fn by(command: &str, ranked: &[Ranked]) -> Option<Ranked> {
        load_of(command, ranked).by
    }
    fn priced(load: Load, by: Option<&Ranked>) -> Priced {
        Priced {
            load,
            by: by.cloned(),
        }
    }

    #[test]
    fn a_ranked_recipe_name_wins_over_its_launcher() {
        assert_eq!(
            load("just build", &[rank("build", Load::Light)]),
            Load::Light
        );
        assert_eq!(load("just build", &[]), Load::Medium);
    }

    #[test]
    fn the_heaviest_segment_decides() {
        assert_eq!(load("cargo fmt && cargo build", &[]), Load::Heavy);
        assert_eq!(
            load("cd x && just build", &[rank("build", Load::Light)]),
            Load::Light
        );
        assert_eq!(
            load(
                "just fmt && just test",
                &[rank("fmt", Load::Light), rank("test", Load::Heavy)]
            ),
            Load::Heavy
        );
    }

    #[test]
    fn an_unlisted_launcher_is_medium_and_so_is_nothing() {
        assert_eq!(load("echo hi", &[]), Load::Medium);
        assert_eq!(load("", &[]), Load::Medium);
    }

    #[test]
    fn a_word_naming_an_object_member_is_no_launcher() {
        assert_eq!(load("toString x", &[]), Load::Medium);
        assert_eq!(load("npx constructor", &[]), Load::Medium);
    }

    #[test]
    fn a_relative_wrapper_matches_its_basename() {
        assert_eq!(load("./gradlew check", &[]), Load::Heavy);
    }

    #[test]
    fn npx_and_bunx_are_classed_by_the_package_they_run() {
        assert_eq!(load("NODE_ENV=test npx tsc --noEmit", &[]), Load::Light);
        assert_eq!(load("bunx biome ci", &[]), Load::Light);
        assert_eq!(load("cd web && bunx playwright test", &[]), Load::Heavy);
        assert_eq!(load("npx some-tool", &[]), Load::Medium);
    }

    #[test]
    fn bun_test_is_heavy_under_timeout_too() {
        assert_eq!(load("bun test ./test", &[]), Load::Heavy);
        assert_eq!(load("timeout 900 bun test ./test", &[]), Load::Heavy);
        assert_eq!(load("timeout -k 5 900 bun test", &[]), Load::Heavy);
    }

    #[test]
    fn bun_run_check_is_medium_biome_light() {
        assert_eq!(load("bun run check", &[]), Load::Medium);
        assert_eq!(load("biome check --write", &[]), Load::Light);
    }

    #[test]
    fn with_no_rank_the_heaviest_launcher_decides() {
        assert_eq!(
            load(
                "bun install --frozen-lockfile && bun run check && bun test ./test --timeout 60000",
                &[]
            ),
            Load::Heavy
        );
        assert_eq!(load("biome check && tsc --noEmit", &[]), Load::Light);
    }

    #[test]
    fn a_ranked_light_segment_never_hides_an_unranked_heavy_one() {
        let lint = rank("lint", Load::Light);
        assert_eq!(
            load("bun run lint && cargo build", std::slice::from_ref(&lint)),
            Load::Heavy
        );
        assert_eq!(
            load(
                "cd web && bun run lint && bunx playwright test",
                std::slice::from_ref(&lint)
            ),
            Load::Heavy
        );
        assert_eq!(
            load_of("bun run lint && bun run check", &[lint]),
            priced(Load::Medium, None)
        );
    }

    #[test]
    fn by_is_the_matching_rank_null_for_a_launcher_class() {
        let test = rank("test", Load::Heavy);
        assert_eq!(
            load_of("just test", std::slice::from_ref(&test)),
            priced(Load::Heavy, Some(&test))
        );
        assert_eq!(load_of("cargo build", &[test]), priced(Load::Heavy, None));
    }

    #[test]
    fn two_ranks_of_one_load_in_one_segment_the_first_in_the_list() {
        let a = rank("a", Load::Medium);
        let b = rank("b", Load::Medium);
        assert_eq!(by("just a b", &[b.clone(), a]), Some(b));
    }

    #[test]
    fn a_bare_word_matches_nothing() {
        assert_eq!(
            load_of("bunx playwright test", &[rank("test", Load::Light)]),
            priced(Load::Heavy, None)
        );
        assert_eq!(
            load_of("bun test ./test", &[script("test", Load::Medium)]),
            priced(Load::Heavy, None)
        );
        assert_eq!(
            load_of("echo build", &[rank("build", Load::Heavy)]),
            priced(Load::Medium, None)
        );
    }

    #[test]
    fn just_and_make_with_their_flags() {
        let build = rank("build", Load::Heavy);
        let target = rank_in("build", Load::Heavy, "web/Makefile");
        let builds = std::slice::from_ref(&build);
        assert_eq!(by("just build", builds), Some(build.clone()));
        assert_eq!(by("just -f x/justfile build", builds), Some(build.clone()));
        assert_eq!(
            by("just --set mode fast build", builds),
            Some(build.clone())
        );
        let fmt = rank("fmt", Load::Light);
        let test = rank("test", Load::Heavy);
        assert_eq!(
            load_of("just fmt test", &[fmt, test.clone()]),
            priced(Load::Heavy, Some(&test))
        );
        let targets = std::slice::from_ref(&target);
        assert_eq!(by("make -C web build", targets), Some(target.clone()));
        assert_eq!(by("make -j4 build CC=x", targets), Some(target.clone()));
        assert_eq!(by("make", targets), None);
    }

    #[test]
    fn package_scripts_through_every_runner_its_own_subcommands_aside() {
        let e2e = rank_in("e2e", Load::Heavy, "web/package.json");
        for command in [
            "bun run e2e",
            "cd web && bun run e2e",
            "bun e2e",
            "npm run e2e",
            "npm run-script e2e",
            "pnpm e2e",
            "pnpm --filter web e2e",
            "yarn run e2e",
            "timeout 900 bun run e2e",
            "NODE_ENV=ci bun --bun run e2e",
        ] {
            assert_eq!(
                (command, by(command, std::slice::from_ref(&e2e))),
                (command, Some(e2e.clone()))
            );
        }
        let test = script("test", Load::Heavy);
        assert_eq!(
            by("npm test", std::slice::from_ref(&test)),
            Some(test.clone())
        );
        assert_eq!(
            by("yarn test", std::slice::from_ref(&test)),
            Some(test.clone())
        );
        assert_eq!(by("bun install", &[script("install", Load::Heavy)]), None);
        assert_eq!(by("pnpm add x", &[script("add", Load::Heavy)]), None);
        assert_eq!(
            by(
                "bun scripts/e2e.ts",
                &[script("scripts/e2e.ts", Load::Heavy)]
            ),
            None
        );
    }

    #[test]
    fn a_runner_takes_only_the_ranks_of_the_file_it_reads() {
        let recipe = rank("check", Load::Heavy);
        let pkg = script("check", Load::Light);
        let both = [recipe.clone(), pkg.clone()];
        assert_eq!(
            load_of("bun run check", &both),
            priced(Load::Light, Some(&pkg))
        );
        assert_eq!(
            load_of("just check", &both),
            priced(Load::Heavy, Some(&recipe))
        );
        assert_eq!(
            by("bun run up", &[rank_in("up", Load::Heavy, "compose.yml")]),
            None
        );
    }

    #[test]
    fn a_rank_never_lowers_a_known_class_a_tie_or_heavier_names_the_rank() {
        let light = rank("x", Load::Light);
        let heavy = rank("x", Load::Heavy);
        let medium = rank("x", Load::Medium);
        assert_eq!(
            price_segment(Some(&light), Some(Load::Heavy)),
            priced(Load::Heavy, None)
        );
        assert_eq!(
            price_segment(Some(&heavy), Some(Load::Light)),
            priced(Load::Heavy, Some(&heavy))
        );
        assert_eq!(
            price_segment(Some(&medium), Some(Load::Medium)),
            priced(Load::Medium, Some(&medium))
        );
        assert_eq!(
            price_segment(Some(&medium), None),
            priced(Load::Medium, Some(&medium))
        );
        assert_eq!(price_segment(None, None), priced(Load::Medium, None));
    }
}
