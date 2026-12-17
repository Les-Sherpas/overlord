//! `packaging/pins.lock`: every tool Overlord requires, at one exact version. The file is the one place a version is
//! written; `overlord doctor --host`, overlordd's start-up warning, omp's gate and lavish all read it through here. Its
//! header documents the row format: `<kind> <name> <version> [key=value ...]`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use overlord_core::Error;

/// The lock the binary was built with; an installed tree's own file is read with [`read`].
pub const EMBEDDED: &str = include_str!("../../../packaging/pins.lock");

/// What a row pins, and so how it is checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Binary,
    Toolchain,
    Npm,
    System,
}

impl Kind {
    fn parse(word: &str) -> Option<Kind> {
        Some(match word {
            "binary" => Kind::Binary,
            "toolchain" => Kind::Toolchain,
            "npm" => Kind::Npm,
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

    /// The npm row's file inside its install (`<root>/tools/<name>-<version>/`) that lavish runs, `{version}` filled;
    /// none for a row without `bin=`.
    pub fn bin(&self) -> Option<String> {
        self.attr("bin").map(|bin| self.filled(bin))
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

    /// The file the doctor looks for when the program is not on `PATH` (an npm package's link).
    pub fn probe(&self) -> Option<&str> {
        self.attr("probe")
    }

    /// Provided with the tree that pins it (bun).
    pub fn runtime_managed(&self) -> bool {
        self.attr("managed") == Some("runtime")
    }

    /// Installed and upgraded by the user (omp: the Les Sherpas fork, whose `omp update` names its upgrade command): the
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
        let pin = read_row(line).map_err(bad)?;
        if pins
            .iter()
            .any(|p| p.kind == pin.kind && p.name == pin.name)
        {
            return Err(bad("repeats a pinned name"));
        }
        pins.push(pin);
    }
    Ok(pins)
}

/// One row of the lock, or why it is refused.
fn read_row(line: &str) -> Result<Pin, &'static str> {
    let mut words = line.split_whitespace();
    let (Some(kind), Some(name), Some(version)) = (words.next(), words.next(), words.next()) else {
        return Err("is not \"kind name version [key=value ...]\"");
    };
    let kind = Kind::parse(kind).ok_or("has an unknown kind")?;
    if !is_version(version) && semver::Version::parse(version).is_err() {
        return Err("has a version that is neither x.y.z nor a semver x.y.z-pre (19.7.0-spare.2)");
    }
    let attrs = read_attrs(words)?;
    check_attrs(&attrs)?;
    Ok(Pin {
        kind,
        name: name.to_owned(),
        version: version.to_owned(),
        attrs,
    })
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

/// The rules across a row's attributes.
fn check_attrs(attrs: &BTreeMap<String, String>) -> Result<(), &'static str> {
    if attrs
        .get("plugins")
        .is_some_and(|v| semver::Version::parse(v).is_err())
    {
        return Err("has a plugins= that is no semver x.y.z[-pre] (19.4.9-spare.5)");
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

    const LAVISH_PACKAGE: &str = include_str!("../../../packaging/lavish/package.json");
    const LAVISH_LOCK: &str = include_str!("../../../packaging/lavish/package-lock.json");

    #[test]
    fn a_row_reads_its_fields_and_attrs_and_fills_the_version() {
        let pins = read(
            "# c\n\nbinary gh 2.1.0 min=2.0.0 need=secrets\nnpm x 1.0.0 bin=m/{version}/x.mjs\n",
        )
        .unwrap();
        let [gh, x] = pins.as_slice() else {
            panic!("two rows")
        };
        assert_eq!(gh.kind, Kind::Binary);
        assert_eq!(
            (gh.min(), gh.need(), gh.is_hard()),
            ("2.0.0", "secrets", false)
        );
        assert_eq!(gh.check(), ["gh", "--version"]);
        assert_eq!(gh.bin(), None);
        assert_eq!(x.bin().as_deref(), Some("m/1.0.0/x.mjs"));
    }

    #[test]
    fn a_check_command_may_hold_spaces_and_a_row_is_hard_without_need() {
        let pins =
            read("toolchain cargo 1.100.1 check=rustup run {version} cargo --version\n").unwrap();
        assert_eq!(
            pins[0].check(),
            ["rustup", "run", "1.100.1", "cargo", "--version"]
        );
        assert_eq!(pins[0].program(), "rustup");
        assert!(pins[0].is_hard());
    }

    #[test]
    fn a_malformed_row_is_refused_with_its_text() {
        for bad in [
            "binary gh",
            "tarball gh 2.1.0",
            "gh-extension aw 1.0.0",
            "binary gh latest",
            "binary gh 2.1.0 stray",
            "binary omp 19.4.5 plugins=19.4",
            "binary omp 19.7-spare.2",
        ] {
            let err = read(bad).unwrap_err().to_string();
            assert!(err.contains(bad), "{bad}: {err}");
        }
        let twice = "binary gh 2.1.0\nbinary gh 2.2.0\n";
        assert!(read(twice).unwrap_err().to_string().contains("repeats"));
    }

    #[test]
    fn a_row_pins_a_fork_build_by_its_semver_pre_release() {
        let pins = read("binary omp 19.7.0-spare.2 min=19.4.0").unwrap();
        assert_eq!(pins[0].version, "19.7.0-spare.2");
    }

    #[test]
    fn the_embedded_lock_parses_and_omp_carries_its_gate() {
        read(EMBEDDED).unwrap();
        assert!(get(Kind::Binary, "bun").is_some());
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
    fn the_lockfile_pins_lavish_at_the_rows_version_and_every_package_has_its_integrity() {
        let row = get(Kind::Npm, "lavish-axi").unwrap();
        assert_eq!(
            row.bin().as_deref(),
            Some("node_modules/lavish-axi/dist/cli.mjs")
        );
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
}
