//! What the running tree is: the install writes `version.json` into each runtime version (`<root>/versions/<v>`,
//! [`install_dir`] once `current` names it) from the release that built it: `{"version", "tag", "commit"}`. The
//! installed version and commit are read from that file alone; nothing reads a source checkout.

use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::Env;

/// The repository whose GitHub Releases overlord installs and upgrades from.
pub const RELEASE_REPO: &str = "Les-Sherpas/overlord";

/// What the installed tree's `version.json` says. `version` is `None` on a tree from before releases (a pin that
/// recorded only its commit); `why` says what is missing when the file names neither.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub version: Option<String>,
    /// `vX.Y.Z` for a release build; `None` for a dev build or an older tree.
    pub tag: Option<String>,
    pub commit: Option<String>,
    pub file: PathBuf,
    pub why: Option<String>,
}

/// A dotted version of three numbers, compared numerically (`0.10.0` is newer than `0.9.0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl SemVer {
    /// `X.Y.Z`, digits only; anything else (a prerelease, a `v`, a missing field) is `None`.
    pub fn parse(text: &str) -> Option<SemVer> {
        let mut fields = text.split('.');
        let mut next = || {
            fields
                .next()
                .filter(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|f| f.parse().ok())
        };
        let (major, minor, patch) = (next()?, next()?, next()?);
        fields.next().is_none().then_some(SemVer {
            major,
            minor,
            patch,
        })
    }

    /// A release tag, `vX.Y.Z`.
    pub fn of_tag(tag: &str) -> Option<SemVer> {
        SemVer::parse(tag.strip_prefix('v')?)
    }

    /// The tag a release of this version carries.
    pub fn tag(self) -> String {
        format!("v{self}")
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The runtime's root (`OVERLORD_ROOT`, which the `LaunchAgents` carry; a scratch install has its own): `versions/`,
/// `current`, `bin/`.
pub fn overlord_root(env: &Env) -> PathBuf {
    env.get("OVERLORD_ROOT")
        .map_or_else(|| env.home().join(".local/share/overlord"), PathBuf::from)
}

/// Where Overlord's runtime state lives: `$OVERLORD_AGENT_DIR`, else `<overlord root>/agent`
/// (`~/.local/share/overlord/agent`). Sessions, blobs, `models.yml`, `mcp.json`, `AGENTS.md`, `skills/`.
pub fn agent_dir(env: &Env) -> PathBuf {
    env.get("OVERLORD_AGENT_DIR")
        .map_or_else(|| overlord_root(env).join("agent"), PathBuf::from)
}

/// The native install: the `current` link to `versions/<version>`, which the CLI and the `LaunchAgents` run from.
pub fn install_dir(env: &Env) -> PathBuf {
    env.get("OVERLORD_INSTALL_DIR")
        .map_or_else(|| overlord_root(env).join("current"), PathBuf::from)
}

pub fn version_file(env: &Env) -> PathBuf {
    env.get("OVERLORD_VERSION_FILE")
        .map_or_else(|| install_dir(env).join("version.json"), PathBuf::from)
}

/// The file in `OverlordCore.app/Contents/Resources` naming the release binary (`<root>/versions/<v>/bin/overlord`) the
/// bundle's copy was made from (packaging/macos/core-app).
pub const BUNDLE_SOURCE_FILE: &str = "source-exe";

/// The release binary `exe` stands for: `exe` itself, or, when `exe` is the executable of the signed bundle the core job
/// runs (`<bundle>/Contents/MacOS/overlord`), the `versions/<v>/bin/overlord` its marker names. The install and the
/// tree are found from that path, never from the bundle's copy.
pub fn installed_exe(exe: &Path) -> PathBuf {
    let marker = exe
        .parent()
        .and_then(Path::parent)
        .map(|contents| contents.join("Resources").join(BUNDLE_SOURCE_FILE));
    marker
        .and_then(|file| std::fs::read_to_string(file).ok())
        .map(|text| PathBuf::from(text.trim()))
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| exe.to_path_buf())
}

/// A full or abbreviated lowercase hex sha (`/^[0-9a-f]{7,40}$/`).
fn is_sha(text: &str) -> bool {
    (7..=40).contains(&text.len()) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The pin in `file`. A field that is not what it should be (a version that is not `X.Y.Z`, a tag that is not
/// `v<version>`, a commit that is not a sha) reads as absent; a missing file, one that cannot be read, a body that is
/// not JSON, or one naming neither a version nor a commit is a pin without either, and `why` says which.
pub fn read_pin(file: &Path) -> Pin {
    let shown = file.display();
    let empty = |why: String| Pin {
        version: None,
        tag: None,
        commit: None,
        file: file.to_path_buf(),
        why: Some(why),
    };
    let bytes = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return empty(format!(
                "no {shown}: the tree was installed without a version.json"
            ));
        }
        Err(e) => return empty(format!("{shown} could not be read: {e}")),
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&String::from_utf8_lossy(&bytes)) else {
        return empty(format!("{shown} is not JSON"));
    };
    let field = |name: &str| parsed.get(name).and_then(Value::as_str);
    let version = field("version").filter(|v| SemVer::parse(v).is_some());
    let tag = field("tag").filter(|t| version.is_some_and(|v| *t == format!("v{v}")));
    let commit = field("commit").filter(|c| is_sha(c));
    if version.is_none() && commit.is_none() {
        return empty(format!("{shown} names neither a version nor a commit"));
    }
    Pin {
        version: version.map(str::to_owned),
        tag: tag.map(str::to_owned),
        commit: commit.map(str::to_owned),
        file: file.to_path_buf(),
        why: None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::{SemVer, agent_dir, install_dir, installed_exe, read_pin, version_file};
    use crate::Env;
    use std::path::{Path, PathBuf};

    const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn a_bundle_executable_stands_for_the_release_binary_its_marker_names() {
        let dir = tempfile::tempdir().unwrap();
        let macos = dir.path().join("OverlordCore.app/Contents/MacOS");
        let resources = dir.path().join("OverlordCore.app/Contents/Resources");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::create_dir_all(&resources).unwrap();
        let exe = macos.join("overlord");
        assert_eq!(installed_exe(&exe), exe, "no marker: the executable itself");
        std::fs::write(
            resources.join("source-exe"),
            "/r/versions/9.2.0/bin/overlord\n",
        )
        .unwrap();
        assert_eq!(
            installed_exe(&exe),
            Path::new("/r/versions/9.2.0/bin/overlord")
        );
    }

    fn pin_of(body: &str) -> super::Pin {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("version.json");
        std::fs::write(&file, body).unwrap();
        read_pin(&file)
    }

    #[test]
    fn read_pin_reads_a_release_trees_version_tag_and_commit() {
        let pin = pin_of(&format!(
            r#"{{"version":"0.4.0","tag":"v0.4.0","commit":"{SHA}"}}"#
        ));
        assert_eq!(pin.version.as_deref(), Some("0.4.0"));
        assert_eq!(pin.tag.as_deref(), Some("v0.4.0"));
        assert_eq!(pin.commit.as_deref(), Some(SHA));
        assert_eq!(pin.why, None);
    }

    #[test]
    fn read_pin_keeps_a_dev_build_and_a_pre_release_tree() {
        let dev = pin_of(&format!(
            r#"{{"version":"0.4.0","tag":null,"commit":"{SHA}"}}"#
        ));
        assert_eq!((dev.version.as_deref(), dev.tag), (Some("0.4.0"), None));
        let legacy = pin_of(&format!(r#"{{"commit":"{SHA}"}}"#));
        assert_eq!(
            (legacy.version, legacy.commit.as_deref()),
            (None, Some(SHA))
        );
    }

    #[test]
    fn read_pin_drops_a_tag_that_is_not_its_versions() {
        let pin = pin_of(&format!(
            r#"{{"version":"0.4.0","tag":"v0.5.0","commit":"{SHA}"}}"#
        ));
        assert_eq!(pin.tag, None);
    }

    #[test]
    fn read_pin_says_which_file_is_missing_rather_than_guessing() {
        let pin = read_pin(Path::new("/overlord-install/absent.json"));
        assert_eq!((pin.version, pin.commit), (None, None));
        assert!(pin.why.unwrap().contains("/overlord-install/absent.json"));
    }

    #[test]
    fn read_pin_says_why_a_file_that_is_there_could_not_be_read() {
        let dir = tempfile::tempdir().unwrap();
        let why = read_pin(dir.path()).why.unwrap();
        assert!(!why.contains("installed without"), "{why}");
        assert!(
            why.starts_with(&format!("{} could not be read: ", dir.path().display())),
            "{why}"
        );
    }

    #[test]
    fn read_pin_takes_neither_a_branch_name_nor_a_prerelease() {
        for body in [
            "{}",
            r#"{"commit":"z"}"#,
            r#"{"version":"1.0.0-rc.1"}"#,
            "not json",
        ] {
            let pin = pin_of(body);
            assert_eq!((pin.version, pin.commit), (None, None), "{body}");
            assert!(pin.why.is_some(), "{body}");
        }
    }

    #[test]
    fn semver_compares_numerically_and_reads_v_tags_only() {
        assert!(SemVer::parse("0.10.0") > SemVer::parse("0.9.9"));
        assert_eq!(SemVer::of_tag("v1.2.3"), SemVer::parse("1.2.3"));
        assert_eq!(SemVer::of_tag("1.2.3"), None);
        for bad in ["1.2", "1.2.3.4", "1.x.3", "", "1..3", "v1.2.3"] {
            assert_eq!(SemVer::parse(bad), None, "{bad}");
        }
        assert_eq!(SemVer::parse("1.2.3").unwrap().tag(), "v1.2.3");
    }

    // ── versionFile ──

    #[test]
    fn version_file_follows_overlord_version_file() {
        let env = Env::empty().with("OVERLORD_VERSION_FILE", "/tmp/x/version.json");
        assert_eq!(version_file(&env), PathBuf::from("/tmp/x/version.json"));
        let env = Env::empty().with("OVERLORD_INSTALL_DIR", "/i");
        assert_eq!(version_file(&env), PathBuf::from("/i/version.json"));
    }

    // ── install_dir ──

    #[test]
    fn install_dir_defaults_under_home_local_share_overlord_current() {
        let env = Env::empty().with("HOME", "/tmp/overlord-home-x");
        assert_eq!(
            install_dir(&env),
            PathBuf::from("/tmp/overlord-home-x/.local/share/overlord/current")
        );
    }

    #[test]
    fn install_dir_under_overlord_root_when_the_job_names_one() {
        let env = Env::empty()
            .with("HOME", "/h")
            .with("OVERLORD_ROOT", "/scratch/root");
        assert_eq!(install_dir(&env), PathBuf::from("/scratch/root/current"));
    }

    #[test]
    fn install_dir_overlord_install_dir_wins() {
        let env = Env::empty()
            .with("OVERLORD_ROOT", "/scratch/root")
            .with("OVERLORD_INSTALL_DIR", "/somewhere/else");
        assert_eq!(install_dir(&env), PathBuf::from("/somewhere/else"));
    }

    #[test]
    fn the_agent_dir_is_the_variable_else_under_the_root() {
        let env = Env::empty().with("HOME", "/h");
        assert_eq!(
            agent_dir(&env),
            PathBuf::from("/h/.local/share/overlord/agent")
        );
        let env = env.with("OVERLORD_ROOT", "/r");
        assert_eq!(agent_dir(&env), PathBuf::from("/r/agent"));
        let env = env.with("OVERLORD_AGENT_DIR", "/a");
        assert_eq!(agent_dir(&env), PathBuf::from("/a"));
    }
}
