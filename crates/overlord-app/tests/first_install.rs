//! `packaging/macos/install` on a new Mac (no `current`): the release it downloads runs only once its SHA256SUMS
//! verifies against the release key `Overlord verify-release` pins. Each test serves a release through a fake `gh`
//! whose tarball's `bin/overlord` would leave a marker file if the installer ever ran it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use aws_lc_rs::signature::Ed25519KeyPair;
use base64::Engine as _;

const VERSION: &str = "10.21.0";
const TARBALL: &str = "overlord-10.21.0-darwin-arm64.tar.gz";
/// Release v10.21.0's published SHA256SUMS and its signature by the release key.
const RELEASE_SUMS: &str =
    include_str!("../../overlord-release-signature/testdata/v10.21.0/SHA256SUMS");
const RELEASE_SIG: &str =
    include_str!("../../overlord-release-signature/testdata/v10.21.0/SHA256SUMS.sig");

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn write_executable(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A new Mac: an empty runtime root, the pinned gh already in place (a fake answering as GitHub would), and a release
/// directory the fake serves `gh release download` from.
struct NewMac {
    dir: tempfile::TempDir,
}

impl NewMac {
    fn new() -> NewMac {
        let mac = NewMac {
            dir: tempfile::tempdir().unwrap(),
        };
        fs::create_dir_all(mac.release()).unwrap();
        fs::create_dir_all(mac.path("home")).unwrap();
        // Where bootstrap_gh looks before downloading gh: <root>/tools/gh-<version>/<bin=…>, from pins.lock's gh row.
        let pins = fs::read_to_string(repo().join("packaging/pins.lock")).unwrap();
        let row: Vec<&str> = pins
            .lines()
            .find(|l| l.starts_with("binary gh "))
            .unwrap()
            .split_whitespace()
            .collect();
        let version = row[2];
        let rel = row
            .iter()
            .find_map(|f| f.strip_prefix("bin="))
            .unwrap()
            .replace("{version}", version);
        write_executable(
            &mac.path("root/tools")
                .join(format!("gh-{version}"))
                .join(rel),
            &format!(
                r#"#!/bin/bash
case "$1 $2" in
  "auth status") echo tester ;;
  "auth token") echo token ;;
  "api "*) echo {VERSION} ;;
  "release download")
    while [ $# -gt 0 ]; do
      if [ "$1" = --dir ]; then dir=$2; fi
      shift
    done
    cp "$FAKE_RELEASE"/* "$dir"/ ;;
  *) echo "fake gh: $*" >&2; exit 1 ;;
esac
"#
            ),
        );
        // The release's code: run, it leaves the marker.
        write_executable(
            &mac.path(&format!("build/overlord-{VERSION}/bin/overlord")),
            "#!/bin/sh\ntouch \"$MARKER\"\n",
        );
        let status = Command::new("tar")
            .arg("-czf")
            .arg(mac.release().join(TARBALL))
            .arg("-C")
            .arg(mac.path("build"))
            .arg(format!("overlord-{VERSION}"))
            .status()
            .unwrap();
        assert!(status.success());
        mac
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn release(&self) -> PathBuf {
        self.path("release")
    }

    /// The SHA256SUMS line of the release's tarball, as the release workflow writes it.
    fn tarball_line(&self) -> String {
        let out = Command::new("shasum")
            .args(["-a", "256"])
            .arg(self.release().join(TARBALL))
            .output()
            .unwrap();
        let digest = String::from_utf8(out.stdout).unwrap();
        format!("{}  {TARBALL}\n", digest.split_whitespace().next().unwrap())
    }

    fn publish(&self, sums: &str, signature: Option<&str>) {
        fs::write(self.release().join("SHA256SUMS"), sums).unwrap();
        if let Some(signature) = signature {
            fs::write(self.release().join("SHA256SUMS.sig"), signature).unwrap();
        }
    }

    /// `packaging/macos/install` with this Mac's root, `verifier` as `OVERLORD_RELEASE_VERIFIER` when given.
    fn install(&self, verifier: Option<&str>) -> Output {
        let mut command = Command::new("/bin/bash");
        command
            .arg(repo().join("packaging/macos/install"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.path("home"))
            .env("TMPDIR", self.dir.path())
            .env("OVERLORD_LOGIN_PATH", "/usr/bin:/bin")
            .env("OVERLORD_ROOT", self.path("root"))
            .env("OVERLORD_STATE_DIR", self.path("state"))
            .env("FAKE_RELEASE", self.release())
            .env("MARKER", self.path("ran"));
        if let Some(verifier) = verifier {
            command.env("OVERLORD_RELEASE_VERIFIER", verifier);
        }
        command.output().unwrap()
    }

    fn release_code_ran(&self) -> bool {
        self.path("ran").exists()
    }
}

const VERIFIER: &str = env!("CARGO_BIN_EXE_overlord-app");

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Refused on the signature, before the tarball was checked, unpacked or run.
fn assert_refused_on_signature(mac: &NewMac, out: &Output, why: &str) {
    let err = stderr(out);
    assert!(!out.status.success(), "{err}");
    assert!(err.contains(why), "{err}");
    assert!(
        err.contains("is not signed by the release key Overlord.app pins"),
        "{err}"
    );
    assert!(!mac.release_code_ran(), "the release's code ran: {err}");
    assert!(!mac.path("root/current").exists(), "{err}");
}

#[test]
fn an_unsigned_release_is_refused_before_its_code_runs() {
    let mac = NewMac::new();
    mac.publish(&mac.tarball_line(), None);
    let out = mac.install(Some(VERIFIER));
    assert_refused_on_signature(&mac, &out, "unsigned release");
}

#[test]
fn a_release_signed_by_another_key_is_refused_before_its_code_runs() {
    let mac = NewMac::new();
    let sums = mac.tarball_line();
    let stranger = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    let mut message = b"overlord release SHA256SUMS v1\n".to_vec();
    message.extend_from_slice(sums.as_bytes());
    let signature = base64::engine::general_purpose::STANDARD.encode(stranger.sign(&message));
    mac.publish(&sums, Some(&format!("{signature}\n")));
    let out = mac.install(Some(VERIFIER));
    assert_refused_on_signature(&mac, &out, "does not verify");
}

#[test]
fn a_forged_sha256sums_under_a_real_signature_is_refused_before_its_code_runs() {
    let mac = NewMac::new();
    let forged: String = RELEASE_SUMS
        .lines()
        .map(|line| {
            if line.ends_with(TARBALL) {
                mac.tarball_line()
            } else {
                format!("{line}\n")
            }
        })
        .collect();
    assert_ne!(forged, RELEASE_SUMS);
    mac.publish(&forged, Some(RELEASE_SIG));
    let out = mac.install(Some(VERIFIER));
    assert_refused_on_signature(&mac, &out, "does not verify");
}

#[test]
fn a_genuine_signature_passes_and_the_tarball_must_still_match_it() {
    let mac = NewMac::new();
    mac.publish(RELEASE_SUMS, Some(RELEASE_SIG));
    let out = mac.install(Some(VERIFIER));
    let err = stderr(&out);
    assert!(!out.status.success(), "{err}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("is signed by the release key"),
        "{err}"
    );
    assert!(
        err.contains("does not match the signed SHA256SUMS"),
        "{err}"
    );
    assert!(!mac.release_code_ran(), "the release's code ran: {err}");
}

#[test]
fn without_a_verifier_no_release_is_downloaded() {
    let mac = NewMac::new();
    mac.publish(&mac.tarball_line(), None);
    let out = mac.install(None);
    let err = stderr(&out);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains("to verify the release's signature with"),
        "{err}"
    );
    assert!(!mac.path("root/bin/gh").exists(), "{err}");
    assert!(!mac.release_code_ran(), "{err}");
}
