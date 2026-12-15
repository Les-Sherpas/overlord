//! `Overlord.app`'s main executable, `Contents/MacOS/Overlord`. macOS 26 refuses to launch a bundle whose executable
//! is a script (error -10669), so this Mach-O execs `/bin/bash Contents/Resources/launcher.sh`. The bundle is found
//! from this executable's own path at run time, so the app survives being moved. `exec` replaces the process: the
//! script's exit status is the app's, and its environment is the app's, untouched.
//!
//! `Overlord verify-release <SHA256SUMS> <SHA256SUMS.sig>` instead checks a downloaded release's signature against
//! the pinned release key and exits 0 only when it verifies: the installer (`Contents/Resources/install`) runs it
//! before any code of a release it downloads, the app being the one signed binary a new Mac has before that release.

use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use overlord_release_signature::{ReleaseKey, SignatureError};

/// The argument that selects the signature check over the launcher.
const VERIFY_RELEASE: &str = "verify-release";

/// `verify-release`'s verdict on `args` (what follows it): the line to print on success, else its exit code and why.
fn verify_release(args: &[OsString]) -> Result<String, (u8, String)> {
    let [sums, signature] = args else {
        return Err((
            2,
            format!("usage: Overlord {VERIFY_RELEASE} <SHA256SUMS> <SHA256SUMS.sig>"),
        ));
    };
    let key = ReleaseKey::pinned();
    match key.verify_files(Path::new(sums), Path::new(signature)) {
        Ok(()) => Ok(format!(
            "{} is signed by the release key {}",
            Path::new(sums).display(),
            key.to_base64url()
        )),
        Err(SignatureError::Refused(why)) => Err((1, why)),
        Err(SignatureError::Unreadable(why)) => {
            Err((1, format!("cannot check the signature: {why}")))
        }
    }
}

/// `<bundle>/Contents/Resources/launcher.sh`, from `<bundle>/Contents/MacOS/Overlord` with symlinks resolved.
fn launcher() -> io::Result<PathBuf> {
    launcher_for(&std::env::current_exe()?.canonicalize()?)
}

/// `<bundle>/Contents/Resources/launcher.sh`, from the bundle's executable `exe` (`<bundle>/Contents/MacOS/Overlord`).
fn launcher_for(exe: &Path) -> io::Result<PathBuf> {
    let contents = exe.parent().and_then(Path::parent).ok_or_else(|| {
        io::Error::other(format!("{} is not inside an app bundle", exe.display()))
    })?;
    Ok(contents.join("Resources/launcher.sh"))
}

/// The shell's "command not found" exit code: what the app answers when it cannot run its launcher.
const COMMAND_NOT_FOUND: u8 = 127;

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some((first, rest)) = args.split_first()
        && first == VERIFY_RELEASE
    {
        return match verify_release(rest) {
            Ok(line) => {
                println!("{line}");
                ExitCode::SUCCESS
            }
            Err((code, why)) => {
                eprintln!("Overlord {VERIFY_RELEASE}: {why}");
                ExitCode::from(code)
            }
        };
    }
    let script = match launcher() {
        Ok(script) => script,
        Err(err) => {
            eprintln!("Overlord: cannot find the launcher: {err}");
            return ExitCode::FAILURE;
        }
    };
    // Only returns on failure. std's exec restores SIGPIPE's default disposition, which the Rust runtime ignores.
    let err = Command::new("/bin/bash").arg(&script).exec();
    eprintln!("Overlord: cannot run /bin/bash {}: {err}", script.display());
    ExitCode::from(COMMAND_NOT_FOUND)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_launcher_is_in_the_bundles_resources() {
        let script = launcher_for(Path::new("/A/Overlord.app/Contents/MacOS/Overlord")).ok();
        assert_eq!(
            script,
            Some(PathBuf::from(
                "/A/Overlord.app/Contents/Resources/launcher.sh"
            ))
        );
    }

    #[test]
    fn verify_release_takes_exactly_the_sums_and_the_signature() {
        let one = [OsString::from("SHA256SUMS")];
        assert_eq!(verify_release(&one).map_err(|(code, _)| code), Err(2));
        let three = [
            OsString::from("a"),
            OsString::from("b"),
            OsString::from("c"),
        ];
        assert_eq!(verify_release(&three).map_err(|(code, _)| code), Err(2));
    }

    #[test]
    fn verify_release_accepts_a_published_release_and_refuses_an_unsigned_one() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../overlord-release-signature/testdata/v10.21.0");
        let sums = fixture.join("SHA256SUMS").into_os_string();
        let line = verify_release(&[
            sums.clone(),
            fixture.join("SHA256SUMS.sig").into_os_string(),
        ]);
        assert!(
            line.as_ref().is_ok_and(|l| l.ends_with(
                "is signed by the release key naK2m7xropqMIJB4eNynsBUWJgQ1OBiMeXxtwbFZrgI"
            )),
            "{line:?}"
        );
        let missing = fixture.join("absent.sig").into_os_string();
        let refused = verify_release(&[sums, missing]);
        assert!(
            refused
                .as_ref()
                .is_err_and(|(code, why)| *code == 1 && why.contains("unsigned")),
            "{refused:?}"
        );
    }

    #[test]
    fn an_executable_outside_a_bundle_is_refused_by_path() {
        let err = launcher_for(Path::new("/Overlord"))
            .err()
            .map(|e| e.to_string());
        assert_eq!(
            err.as_deref(),
            Some("/Overlord is not inside an app bundle")
        );
    }
}
