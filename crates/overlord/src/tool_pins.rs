//! `packaging/pins.lock`: every tool Overlord requires or installs, at one exact version. The file is the one place a
//! version is written; the installer, `overlord doctor --host` and overlordd's start-up warning all read it through
//! here. Its header documents the row format: `<kind> <name> <version> <checksum> <source> [key=value ...]`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use overlord_core::Error;

/// The lock the binary was built with; an installed tree's own file is read with [`read`].
pub const EMBEDDED: &str = include_str!("../../../packaging/pins.lock");

/// The npm project `doctor --host --fix` installs lavish-axi from, and its lockfile: the `npm lavish-axi` row's checksum
/// is the lockfile's sha256.
pub const LAVISH_PACKAGE: &str = include_str!("../../../packaging/lavish/package.json");
pub const LAVISH_LOCK: &str = include_str!("../../../packaging/lavish/package-lock.json");

/// What a row pins, and so how it is installed and checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Binary,
    App,
    Toolchain,
    Npm,
    GhExtension,
    System,
}

impl Kind {
    fn parse(word: &str) -> Option<Kind> {
        Some(match word {
            "binary" => Kind::Binary,
            "app" => Kind::App,
            "toolchain" => Kind::Toolchain,
            "npm" => Kind::Npm,
            "gh-extension" => Kind::GhExtension,
            "system" => Kind::System,
            _ => return None,
        })
    }
}

/// One row of the lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub kind: Kind,
    pub name: String,
    pub version: String,
    /// The sha256 of what is downloaded; none when the row's installer verifies by version alone (`-`).
    pub checksum: Option<String>,
    /// An URL template, a `gh:` asset, a package, a repository, … by kind.
    pub source: String,
    pub attrs: BTreeMap<String, String>,
}

/// The `need=` of a row without one: required by every feature.
pub const HARD: &str = "hard";

impl Pin {
    fn attr(&self, key: &str) -> Option<&str> {
        self.attrs.get(key).map(String::as_str)
    }

    fn filled(&self, text: &str) -> String {
        text.replace("{version}", &self.version)
    }

    /// `hard`, or the one feature that needs this tool.
    pub fn need(&self) -> &str {
        self.attr("need").unwrap_or(HARD)
    }

    pub fn is_hard(&self) -> bool {
        self.need() == HARD
    }

    /// The oldest version accepted: `min=`, else the pinned version.
    pub fn min(&self) -> &str {
        self.attr("min").unwrap_or(&self.version)
    }

    /// `accept=<range>`: the versions besides the pinned one that pass, `^x.y.z` (any later minor and patch of
    /// that major) or `~x.y.z` (any later patch of that minor). The pinned version and its sha256 stay what
    /// `doctor --host --fix` installs.
    pub fn accept(&self) -> Option<&str> {
        self.attr("accept")
    }

    /// Whether an installed `version` satisfies the row: the pinned one, or any version in its `accept=` range.
    pub fn accepts(&self, version: &str) -> bool {
        match self.accept() {
            Some(range) => in_range(version, range),
            None => version == self.version,
        }
    }

    /// The source with `{version}` filled in.
    pub fn url(&self) -> String {
        self.filled(&self.source)
    }

    /// The paths inside the download that are linked into `<root>/bin`, `{version}` filled; none when the download is
    /// the program itself.
    pub fn bins(&self) -> Vec<String> {
        self.attr("bin").map_or_else(Vec::new, |list| {
            list.split(',').map(|b| self.filled(b)).collect()
        })
    }

    /// The command that prints the version, `{version}` filled; `<name> --version` when the row has none.
    pub fn check(&self) -> Vec<String> {
        match self.attr("check") {
            Some(cmd) => self
                .filled(cmd)
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            None => vec![self.name.clone(), "--version".to_owned()],
        }
    }

    /// The program the doctor looks for: the first word of `check=`, else the tool's name.
    pub fn program(&self) -> &str {
        match self.attr("check") {
            Some(cmd) => cmd.split_whitespace().next().unwrap_or(&self.name),
            None => &self.name,
        }
    }

    /// The file the doctor looks for when the program is not on `PATH` (an app's executable).
    pub fn probe(&self) -> Option<&str> {
        self.attr("probe")
    }

    pub fn dest(&self) -> Option<&str> {
        self.attr("dest")
    }

    /// A part of macOS itself (`system <name> … macos`, e.g. `launchctl`): no other OS has it, nor needs it. A system row
    /// whose source names a macOS installer (git's `xcode-command-line-tools`) is the tool every OS needs.
    pub fn macos_only(&self) -> bool {
        self.kind == Kind::System && self.source == "macos"
    }

    /// Installed by the runtime with the tree that pins it, not by `doctor --host --fix`.
    pub fn runtime_managed(&self) -> bool {
        self.attr("managed") == Some("runtime")
    }

    /// Installed and upgraded by the user and by the tool itself (`omp update`), never by `doctor --host --fix`: the
    /// doctor checks it against `min=` only, the row's version being the one it was tested with.
    pub fn user_managed(&self) -> bool {
        self.attr("managed") == Some("user")
    }

    /// `plugins=` (omp's row): the first Les-Sherpas omp whose `omp plugin … --json` answers
    /// `plugin-marketplace.schema.json` v1, named when Settings → Marketplaces or Settings → Plugins refuses an omp without
    /// it. A semver with its pre-release (`19.4.9-spare.5`).
    pub fn plugins(&self) -> Option<&str> {
        self.attr("plugins")
    }

    /// Where `<root>/bin/<name>` points for an `npm` row: the first `bin=` inside the install's folder, relative to `bin/`.
    pub fn link_target(&self) -> Option<String> {
        self.bins()
            .first()
            .map(|bin| format!("../tools/{}-{}/{bin}", self.name, self.version))
    }
}

/// The rows of `text`; blank lines and `#` comments skipped. A value of `key=value` runs to the next `key=`, so a
/// `check=` command may hold spaces.
pub fn read(text: &str) -> Result<Vec<Pin>, Error> {
    let mut pins: Vec<Pin> = Vec::new();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let bad = |why: &str| Error::refused(format!("pins.lock: \"{line}\" {why}"));
        let mut words = line.split_whitespace();
        let (Some(kind), Some(name), Some(version), Some(checksum), Some(source)) = (
            words.next(),
            words.next(),
            words.next(),
            words.next(),
            words.next(),
        ) else {
            return Err(bad(
                "is not \"kind name version checksum source [key=value ...]\"",
            ));
        };
        let kind = Kind::parse(kind).ok_or_else(|| bad("has an unknown kind"))?;
        if !is_version(version) {
            return Err(bad("has a version that is no x.y.z"));
        }
        pins.push(pin);
    }
    Ok(pins)
}

/// One row of the lock, or why it is refused.
fn read_row(line: &str) -> Result<Pin, &'static str> {
    let mut words = line.split_whitespace();
    let (Some(kind), Some(name), Some(version), Some(checksum), Some(source)) = (
        words.next(),
        words.next(),
        words.next(),
        words.next(),
        words.next(),
    ) else {
        return Err("is not \"kind name version checksum source [key=value ...]\"");
    };
    let kind = Kind::parse(kind).ok_or("has an unknown kind")?;
    if !is_version(version) {
        return Err("has a version that is no x.y.z");
    }
    let checksum = read_checksum(checksum)?;
    let attrs = read_attrs(words)?;
    check_attrs(kind, checksum.as_deref(), &attrs)?;
    Ok(Pin {
        kind,
        name: name.to_owned(),
        version: version.to_owned(),
        checksum,
        source: source.to_owned(),
        attrs,
    })
}

/// A checksum word: `-` is none, a sha256 is itself lowercased; anything else is refused.
fn read_checksum(word: &str) -> Result<Option<String>, &'static str> {
    match word {
        "-" => Ok(None),
        sum if sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()) => {
            Ok(Some(sum.to_ascii_lowercase()))
        }
        _ => Err("has a checksum that is neither a sha256 nor -"),
    }
}

/// The `key=value` words of a row; a word that is no `key=value` continues the value before it, with a space.
fn read_attrs<'a>(
    words: impl Iterator<Item = &'a str>,
) -> Result<BTreeMap<String, String>, &'static str> {
    let mut attrs: BTreeMap<String, String> = BTreeMap::new();
    let mut last: Option<String> = None;
    for word in words {
        match word.split_once('=') {
            Some((key, value)) if !key.is_empty() && !key.contains('/') => {
                attrs.insert(key.to_owned(), value.to_owned());
                last = Some(key.to_owned());
            }
            _ => {
                let Some(value) = last.as_ref().and_then(|k| attrs.get_mut(k)) else {
                    return Err("has a word that is no key=value");
                };
                value.push(' ');
                value.push_str(word);
            }
        }
    }
    Ok(attrs)
}

/// The rules across a row's fields, in the order they are checked.
fn check_attrs(
    kind: Kind,
    checksum: Option<&str>,
    attrs: &BTreeMap<String, String>,
) -> Result<(), &'static str> {
    if attrs
        .get("accept")
        .is_some_and(|range| range_floor(range).is_none())
    {
        return Err("has an accept= that is neither ^x.y.z nor ~x.y.z");
    }
    if attrs
        .get("plugins")
        .is_some_and(|v| semver::Version::parse(v).is_err())
    {
        return Err("has a plugins= that is no semver x.y.z[-pre] (19.4.9-spare.5)");
    }
    if matches!(kind, Kind::Binary | Kind::App)
        && checksum.is_none()
        && !attrs.contains_key("checksums")
    {
        return Err("is a download without a sha256 (or a checksums= file)");
    }
    if kind == Kind::Npm && checksum.is_none() {
        return Err("is an npm package without the sha256 of its lockfile");
    }
    Ok(())
}

fn is_version(version: &str) -> bool {
    let parts: Vec<&str> = version
        .strip_prefix('v')
        .unwrap_or(version)
        .split('.')
        .collect();
    parts.len() <= 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The floor of an `accept=` range, `^x.y.z` or `~x.y.z`; none when it is neither.
fn range_floor(range: &str) -> Option<&str> {
    let floor = range
        .strip_prefix('^')
        .or_else(|| range.strip_prefix('~'))?;
    is_version(floor).then_some(floor)
}

/// Version parts as numbers, missing parts 0 and a leading `v` dropped.
fn numbers(version: &str) -> Vec<u64> {
    version
        .strip_prefix('v')
        .unwrap_or(version)
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

/// `have >= need`, part by part ([`numbers`]: a leading `v` dropped, a part that is no number 0).
fn at_least(have: &str, need: &str) -> bool {
    parts_at_least(&numbers(have), &numbers(need), 0)
}

/// `have >= need` over `need`'s parts, a part `have` lacks read as `zero`: the first pair that does not compare equal
/// decides. Each caller parses the parts its own way (`doctor::host::at_least` reads them as TS `Number`s, where a NaN
/// equals nothing); with parts never below `zero`, `have`'s parts past `need`'s cannot make it smaller.
pub(crate) fn parts_at_least<T: PartialOrd + Copy>(have: &[T], need: &[T], zero: T) -> bool {
    for (i, b) in need.iter().copied().enumerate() {
        let a = have.get(i).copied().unwrap_or(zero);
        if a.partial_cmp(&b) != Some(std::cmp::Ordering::Equal) {
            return a > b;
        }
    }
    true
}

/// The first version the range refuses: the next major for `^` (the next minor for `^0.x.y`, as semver reads it),
/// the next minor for `~`.
fn range_ceiling(range: &str) -> Option<String> {
    let floor = range_floor(range)?;
    let parts = numbers(floor);
    let major = parts.first().copied().unwrap_or(0);
    let minor = parts.get(1).copied().unwrap_or(0);
    Some(match range.chars().next() {
        Some('^') if major > 0 => format!("{}.0.0", major + 1),
        Some('^') => format!("0.{}.0", minor + 1),
        _ => format!("{major}.{}.0", minor + 1),
    })
}

/// Whether `version` is inside the `accept=` range.
fn in_range(version: &str, range: &str) -> bool {
    let (Some(floor), Some(ceiling)) = (range_floor(range), range_ceiling(range)) else {
        return false;
    };
    at_least(version, floor) && !at_least(version, &ceiling)
}

static ALL: LazyLock<Vec<Pin>> = LazyLock::new(|| read(EMBEDDED).unwrap_or_default());

/// Every row of the embedded lock.
pub fn all() -> &'static [Pin] {
    &ALL
}

/// The embedded lock's row of `kind` and `name`.
pub fn get(kind: Kind, name: &str) -> Option<&'static Pin> {
    all().iter().find(|p| p.kind == kind && p.name == name)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::*;

    const SUM: &str = "c240d7f0ccb90c263a849fcdb09b7ee62630d921348ed6aafda86b9d577bc510";

    #[test]
    fn a_row_reads_its_fields_and_attrs_and_fills_the_version() {
        let text = format!(
            "# c\n\nbinary gh 2.1.0 {SUM} https://x/v{{version}}/gh_{{version}}.zip bin=gh_{{version}}/bin/gh min=2.0.0 need=secrets\n"
        );
        let pins = read(&text).unwrap();
        let [gh] = pins.as_slice() else {
            panic!("one row")
        };
        assert_eq!(gh.kind, Kind::Binary);
        assert_eq!(gh.url(), "https://x/v2.1.0/gh_2.1.0.zip");
        assert_eq!(gh.bins(), ["gh_2.1.0/bin/gh"]);
        assert_eq!(
            (gh.min(), gh.need(), gh.is_hard()),
            ("2.0.0", "secrets", false)
        );
        assert_eq!(gh.check(), ["gh", "--version"]);
    }

    #[test]
    fn an_accept_range_holds_the_versions_of_its_major_or_minor() {
        let text = format!(
            "app mimic 1.12.0 {SUM} gh:x@v{{version}}/a.zip accept=^1.12.0 dest=/Applications\n"
        );
        let pins = read(&text).unwrap();
        let row = &pins[0];
        assert_eq!(row.accept(), Some("^1.12.0"));
        for v in ["1.12.0", "1.13.4", "1.99.0"] {
            assert!(row.accepts(v), "{v} is in ^1.12.0");
        }
        for v in ["1.11.9", "2.0.0"] {
            assert!(!row.accepts(v), "{v} is outside ^1.12.0");
        }
        let tilde = read(&format!("app x 1.12.0 {SUM} u accept=~1.12.0\n")).unwrap();
        for v in ["1.12.0", "1.12.9"] {
            assert!(tilde[0].accepts(v), "{v} is in ~1.12.0");
        }
        for v in ["1.11.0", "1.13.0"] {
            assert!(!tilde[0].accepts(v), "{v} is outside ~1.12.0");
        }
        // A 0.x caret bounds the minor, as semver reads it.
        let zero = read(&format!("app x 0.2.0 {SUM} u accept=^0.2.0\n")).unwrap();
        assert!(zero[0].accepts("0.2.9") && !zero[0].accepts("0.3.0"));
        // No range: the pinned version alone.
        let exact = read(&format!("app x 1.12.0 {SUM} u\n")).unwrap();
        assert!(exact[0].accepts("1.12.0") && !exact[0].accepts("1.13.0"));
        let err = read(&format!("app x 1.12.0 {SUM} u accept=latest\n")).unwrap_err();
        assert!(err.to_string().contains("accept="), "{err}");
    }

    /// The pins' comparator and the doctor's share their loop and differ only in how they read a part; each keeps its
    /// own reading.
    #[test]
    fn the_pins_and_the_doctor_compare_versions_each_their_own_way() {
        let host = crate::doctor::host::at_least;
        for (have, need, pins, doctor) in [
            ("1.2.0", "1.2.0", true, true),
            ("1.2.1", "1.2", true, true),
            ("1.2.0.0", "1.2", true, true),
            ("1.2", "1.2.1", false, false),
            ("1.10.0", "1.9.0", true, true),
            ("2", "1.x", true, true),
            // A leading `v`: dropped by the pins, a NaN first part for the doctor.
            ("v1.2.0", "1.2.0", true, false),
            ("1.2.0", "v1.2.0", true, false),
            // A part that is no number: 0 for the pins, a NaN (never equal, never greater) for the doctor.
            ("1.x", "1.0", true, false),
            ("1.0", "1.x", true, false),
            ("1", "1.x", true, false),
        ] {
            assert_eq!(at_least(have, need), pins, "pins: {have} >= {need}");
            assert_eq!(host(have, need), doctor, "doctor: {have} >= {need}");
        }
    }

    #[test]
    fn a_check_command_may_hold_spaces_and_a_row_is_hard_without_need() {
        let pins =
            read("toolchain cargo 1.100.1 - rustup check=rustup run {version} cargo --version\n")
                .unwrap();
        assert_eq!(
            pins[0].check(),
            ["rustup", "run", "1.100.1", "cargo", "--version"]
        );
        assert_eq!(pins[0].program(), "rustup");
        assert!(pins[0].is_hard());
        assert_eq!(pins[0].checksum, None);
    }

    #[test]
    fn a_malformed_row_is_refused_with_its_text() {
        for bad in [
            "binary gh 2.1.0",
            "tarball gh 2.1.0 - x",
            "binary gh latest - x",
            "binary gh 2.1.0 - https://x",
            "binary gh 2.1.0 abc https://x",
            "toolchain gh 2.1.0 - x stray",
            "npm lavish-axi 0.1.100 - lavish-axi",
        ] {
            let err = read(bad).unwrap_err().to_string();
            assert!(err.contains(bad), "{bad}: {err}");
        }
        let twice = format!("binary gh 2.1.0 {SUM} u\nbinary gh 2.2.0 {SUM} u\n");
        assert!(read(&twice).unwrap_err().to_string().contains("repeats"));
        let loose = format!("binary omp 19.4.5 {SUM} u plugins=19.4");
        assert!(read(&loose).unwrap_err().to_string().contains("plugins="));
    }

    #[test]
    fn the_embedded_lock_parses_and_every_download_carries_a_sha256() {
        read(EMBEDDED).unwrap();
        assert!(get(Kind::Binary, "bun").is_some_and(|b| b.checksum.is_some()));
        assert!(get(Kind::Binary, "omp").is_some_and(|o| {
            o.min() == "19.4.0"
                && o.plugins()
                    .is_some_and(|p| semver::Version::parse(p).is_ok())
        }));
    }

    #[test]
    fn omp_is_the_one_tool_the_user_installs_and_upgrades() {
        let user: Vec<&str> = all()
            .iter()
            .filter(|p| p.user_managed())
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(user, ["omp"]);
    }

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
        assert!(
            err.to_string()
                .contains("without the sha256 of its lockfile"),
            "{err}"
        );
    }
}
