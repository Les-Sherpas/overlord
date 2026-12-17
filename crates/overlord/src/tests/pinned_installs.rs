//! Nothing Overlord installs is unpinned: no install command in the installer, the justfile or the Rust install paths
//! names a tool without its version, and `packaging/pins.lock` agrees with the files that repeat a version.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use crate::tool_pins::{self, Kind};
use regex::Regex;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// The files that install or tell how to install: the installer and the other packaging scripts, the justfile, and
/// every non-test source of the crates (a file's `#[cfg(test)]` module and everything after it is test code).
fn scanned() -> Vec<(String, String)> {
    let root = repo();
    let mut files: Vec<PathBuf> = vec![root.join("justfile")];
    for entry in std::fs::read_dir(root.join("packaging/linux"))
        .unwrap()
        .flatten()
    {
        let path = entry.path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_file() && !name.contains(".test.") {
            files.push(path);
        }
    }
    for krate in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        rust_sources(&krate.path().join("src"), &mut files);
    }
    files
        .into_iter()
        .filter_map(|path| {
            let text = std::fs::read_to_string(&path).ok()?;
            let text = match text.find("#[cfg(test)]") {
                Some(at) if path.extension().is_some_and(|e| e == "rs") => text[..at].to_owned(),
                _ => text,
            };
            Some((
                path.strip_prefix(&root).unwrap().display().to_string(),
                text,
            ))
        })
        .collect()
}

/// The install commands that need a version in the same line: pattern, name, what a version looks like after it.
const NEED_A_VERSION: [(&str, &str, &str); 8] = [
    (r"npx\s+(-y|--yes)\s+\S+", "npx -y", r"@(\d|\$|\{)"),
    (
        r"gh\s+extension\s+install\s+\S+",
        "gh extension install",
        r"--pin\s+\S",
    ),
    (r"cargo\s+install\s+\S+", "cargo install", r"--version\s+\S"),
    (
        r"npm\s+(i|install)\s+(-g|--global)\s+\S+",
        "npm install -g",
        r"@(\d|\$|\{)",
    ),
    (
        r"bun\s+(add|install)\s+(-g|--global)\s+\S+",
        "bun add -g",
        r"@(\d|\$|\{)",
    ),
    (
        r"uv\s+tool\s+install\s+\S+",
        "uv tool install",
        r"==(\d|\$|\{)",
    ),
    (r"pip3?\s+install\s+\S+", "pip install", r"==(\d|\$|\{)"),
    (
        r"rustup\s+toolchain\s+install\s+\S+",
        "rustup toolchain install",
        r"install\s+(\d|\$|\{)",
    ),
];

struct Patterns {
    brew: Regex,
    commands: Vec<(Regex, &'static str, Regex)>,
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| Patterns {
    brew: Regex::new(r"brew\s+(install|upgrade|reinstall)\b").unwrap(),
    commands: NEED_A_VERSION
        .iter()
        .map(|(pattern, name, version)| {
            (
                Regex::new(pattern).unwrap(),
                *name,
                Regex::new(version).unwrap(),
            )
        })
        .collect(),
});

/// Why `line` installs a tool without its version; none when it does not, or is a comment.
fn unversioned(line: &str) -> Option<&'static str> {
    let code = line.trim_start();
    if code.starts_with("//") || code.starts_with('#') {
        return None;
    }
    if PATTERNS.brew.is_match(line) {
        return Some("brew cannot pin a formula");
    }
    for (command, name, version) in &PATTERNS.commands {
        if let Some(found) = command.find(line)
            && !version.is_match(&line[found.start()..])
        {
            return Some(name);
        }
    }
    None
}

#[test]
fn no_install_command_in_the_installer_the_justfile_or_the_rust_install_paths_names_an_unversioned_tool()
 {
    let mut found = Vec::new();
    for (file, text) in scanned() {
        for (n, line) in text.lines().enumerate() {
            if let Some(what) = unversioned(line) {
                found.push(format!("{file}:{}: {what}: {}", n + 1, line.trim()));
            }
        }
    }
    assert!(
        found.is_empty(),
        "unversioned installs:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_scan_flags_each_unversioned_form_and_passes_the_versioned_one() {
    for bad in [
        "brew install gh",
        "  echo \"run brew upgrade can1357/tap/omp\"",
        "npx -y lavish-axi --version",
        "gh extension install github/gh-stack",
        "cargo install ripgrep --locked",
        "uv tool install ruff",
        "rustup toolchain install stable",
    ] {
        assert!(unversioned(bad).is_some(), "{bad}");
    }
    for good in [
        "npx -y \"lavish-axi@$lavish\" --version",
        "npx -y lavish-axi@0.1.100 --version",
        "gh extension install github/gh-stack --pin \"$tag\"",
        "cargo install ripgrep --locked --version 15.1.0",
        "uv tool install ruff==0.9.0",
        "rustup toolchain install {version}",
        "/// a `cargo install` has no tree",
        "# brew install is never used",
    ] {
        assert!(unversioned(good).is_none(), "{good}");
    }
}

#[test]
fn the_cargo_pin_is_the_toolchain_file_and_omps_minimum_is_not_above_its_pin() {
    let toolchain = std::fs::read_to_string(repo().join("rust-toolchain.toml")).unwrap();
    let channel = Regex::new(r#"channel\s*=\s*"([^"]+)""#)
        .unwrap()
        .captures(&toolchain)
        .unwrap()[1]
        .to_owned();
    let cargo = tool_pins::get(Kind::Toolchain, "cargo").unwrap();
    assert_eq!(
        cargo.version, channel,
        "pins.lock and rust-toolchain.toml name one rust"
    );
    let omp = tool_pins::get(Kind::Binary, "omp").unwrap();
    assert!(crate::doctor::host::at_least(&omp.version, omp.min()));
}

/// The doctor's pin (`packaging/pins.lock`), the release server image's (`docker/server/Dockerfile`: the deb
/// `fetch-vendor` takes from Les-Sherpas/homebrew-tap) and the compose image's (the root `Dockerfile`, which installs that
/// same deb) are one build of the Les Sherpas omp fork: a `-spare.N` pre-release.
#[test]
fn every_omp_pin_names_one_build_of_the_les_sherpas_fork() {
    let omp = tool_pins::get(Kind::Binary, "omp").unwrap();
    assert!(
        semver::Version::parse(&omp.version).is_ok_and(|v| v.pre.as_str().starts_with("spare.")),
        "packaging/pins.lock's omp {} is no build of the Les Sherpas fork (x.y.z-spare.N)",
        omp.version
    );
    let arg = Regex::new(r"(?m)^ARG OMP_VERSION=(\S+)$").unwrap();
    for file in ["Dockerfile", "docker/server/Dockerfile"] {
        let text = std::fs::read_to_string(repo().join(file)).unwrap();
        let pinned = arg
            .captures(&text)
            .unwrap_or_else(|| panic!("{file} has no `ARG OMP_VERSION=`"))[1]
            .to_owned();
        assert_eq!(
            pinned, omp.version,
            "{file}'s OMP_VERSION and packaging/pins.lock's omp row name different omp builds"
        );
    }
}

/// Every apt package list of a Dockerfile's `apt-get install -y --no-install-recommends` lines, in the file's order:
/// the tools stage's, the build stage's and the runtime stage's.
fn docker_apt_lists(dockerfile: &str) -> Vec<Vec<String>> {
    let mut lists = Vec::new();
    let mut current: Option<Vec<String>> = None;
    for line in dockerfile.lines() {
        let line = line.trim().trim_end_matches('\\').trim();
        if line.contains("apt-get install") {
            current = Some(Vec::new());
            continue;
        }
        let Some(packages) = current.as_mut() else {
            continue;
        };
        if line.starts_with("&&") || line.is_empty() {
            lists.push(current.take().unwrap_or_default());
            continue;
        }
        packages.extend(line.split_whitespace().map(str::to_owned));
    }
    lists.extend(current);
    lists
}

/// The runtime programs and libraries the runtime stage's `apt` list does not provide, as one line each.
fn unprovided(programs: &[crate::doctor::host::RuntimeProgram], apt: &[String]) -> Vec<String> {
    use crate::doctor::host::Provided;

    programs
        .iter()
        .filter_map(|program| match program.provided {
            Provided::Base => None,
            Provided::Apt(package) if apt.iter().any(|p| p == package) => None,
            Provided::Apt(package) => Some(format!(
                "{} ({}): the runtime stage's apt list has no {package}",
                program.program, program.need
            )),
        })
        .chain(
            crate::doctor::host::RUNTIME_LIBRARIES
                .iter()
                .filter(|lib| !apt.iter().any(|p| p == lib.package))
                .map(|lib| {
                    format!(
                        "{} (linked by {}): the runtime stage's apt list has no {}",
                        lib.library, lib.needed_by, lib.package
                    )
                }),
        )
        .collect()
}

#[test]
fn the_docker_runtime_stage_installs_every_package_the_runtime_programs_need() {
    use crate::doctor::host::RUNTIME_PROGRAMS;

    let dockerfile = std::fs::read_to_string(repo().join("Dockerfile")).unwrap();
    // The runtime stage is the file's last `apt-get install`: the stages above it build, they never run.
    let apt = docker_apt_lists(&dockerfile).pop().unwrap_or_default();
    assert!(
        !apt.is_empty(),
        "the runtime stage's apt list was not found in a Dockerfile of {} lines",
        dockerfile.lines().count()
    );
    let missing = unprovided(&RUNTIME_PROGRAMS, &apt);
    assert!(
        missing.is_empty(),
        "programs the runtime execs that the image does not install:\n{}",
        missing.join("\n")
    );
}

#[test]
fn a_runtime_program_the_image_lacks_is_reported_with_its_package() {
    use crate::doctor::host::{Provided, RuntimeProgram};

    // The image this ticket fixes: the runtime stage had no rsync, and every off-host backup died at exec with 127.
    let programs = [
        RuntimeProgram {
            program: "rsync",
            need: "backup",
            provided: Provided::Apt("rsync"),
        },
        RuntimeProgram {
            program: "sh",
            need: "processes",
            provided: Provided::Base,
        },
    ];
    // `libatomic1` is missing from that list too: the image's node links it, and the test says so.
    assert_eq!(
        unprovided(&programs, &["git".to_owned()]),
        [
            "rsync (backup): the runtime stage's apt list has no rsync",
            "libatomic.so.1 (linked by node): the runtime stage's apt list has no libatomic1"
        ]
    );
    assert_eq!(
        unprovided(&programs, &["rsync".to_owned(), "libatomic1".to_owned()]),
        Vec::<String>::new()
    );
}
