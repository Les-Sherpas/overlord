//! `Overlord.app`'s main executable, `Contents/MacOS/Overlord`. macOS 26 refuses to launch a bundle whose executable
//! is a script (error -10669), so this Mach-O execs `/bin/bash Contents/Resources/launcher.sh`. The bundle is found
//! from this executable's own path at run time, so the app survives being moved. `exec` replaces the process: the
//! script's exit status is the app's, and its environment is the app's, untouched.

use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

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
