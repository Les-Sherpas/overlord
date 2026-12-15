//! A release whose only changed `LaunchAgent` template is the core job's: `upgrade --apply` renders the new core
//! plist itself and reloads the core job on it, where the installer (`packaging/macos/install`) would. launchd reads a
//! plist when the job is bootstrapped, so a restart (`kickstart`) alone never picks a new key up.
//!
//! The upgrade job runs under the environment its own plist was rendered with (`HOME`, `PATH`, `OVERLORD_STATE_DIR`,
//! `OVERLORD_API_PORT`, `OVERLORD_LABEL_SUFFIX`, `TZ`) and under `OVERLORD_ROOT`, which are the installer's placeholder
//! values, so the render needs no installer. The upgrade job's own template stays the installer's: reloading the job
//! this runs in would kill the upgrade.

use std::path::{Path, PathBuf};
use std::time::Duration;

use overlord_core::{Clock, Env, Exec};

use super::queue::{job_label, launchd_domain};
use super::run::tail;
use super::runtime::{step, step_timeout};

/// The core job's template, in `packaging/macos/launchagents`.
pub(super) const TEMPLATE: &str = "io.spare-cycles.overlord.core.plist.in";

/// How long a booted-out job gets to go before its bootstrap: `launchd` returns from a bootout before the job is gone.
const GONE_TRIES: u32 = 50;
const GONE_INTERVAL: Duration = Duration::from_millis(100);

/// The core job's plist before and after the flip.
#[derive(Debug, Clone)]
pub(super) struct CorePlist {
    path: PathBuf,
    /// The text on disk now: what a rollback puts back.
    before: String,
    /// The new tree's template, rendered.
    after: String,
}

/// The new core plist: `template` filled from `env` and `root` as the installer fills it, checked to parse, with the
/// plist on disk beside it. `Err` says what is missing, for an upgrade that then needs the installer.
pub(super) fn plan(env: &Env, root: &Path, template: &str) -> Result<CorePlist, String> {
    let path = env
        .home()
        .join("Library/LaunchAgents")
        .join(format!("{}.plist", job_label(env, "core")));
    let before = std::fs::read_to_string(&path)
        .map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
    let after = render(env, root, template)?;
    plist::Value::from_reader_xml(after.as_bytes())
        .map_err(|e| format!("the new core template does not render to a plist ({e})"))?;
    Ok(CorePlist {
        path,
        before,
        after,
    })
}

/// Every `@NAME@` of `template` replaced; one the installer does not know, or whose value is not set, is an `Err`.
fn render(env: &Env, root: &Path, template: &str) -> Result<String, String> {
    let mut out = template.to_owned();
    // Between two `@` the odd segments are the names: `a@B@c@D@e`.
    let names: Vec<&str> = template
        .split('@')
        .skip(1)
        .step_by(2)
        .filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_uppercase() || c == '_'))
        .collect();
    for name in names {
        let value = match name {
            "ROOT" => root.to_string_lossy().into_owned(),
            "HOME" => var(env, "HOME")?,
            "STATE" => var(env, "OVERLORD_STATE_DIR")?,
            "API_PORT" => var(env, "OVERLORD_API_PORT")?,
            "TZ" => var(env, "TZ")?,
            "PATH" => var(env, "PATH")?,
            "SUFFIX" => env.raw("OVERLORD_LABEL_SUFFIX").unwrap_or("").to_owned(),
            other => {
                return Err(format!(
                    "the core template has a placeholder @{other}@ only the installer fills"
                ));
            }
        };
        out = out.replace(&format!("@{name}@"), &value);
    }
    Ok(out)
}

fn var(env: &Env, name: &str) -> Result<String, String> {
    env.get(name)
        .map(str::to_owned)
        .ok_or_else(|| format!("{name} is not set in the upgrade job's environment"))
}

/// Put `plist.after` (`forward`) or `plist.before` in place and reload the core job on it: bootout, the job gone,
/// enable, bootstrap; the failure's words, or `None`.
pub(super) async fn reload(
    launchctl: &dyn Exec,
    clock: &dyn Clock,
    env: &Env,
    plist: &CorePlist,
    forward: bool,
) -> Option<String> {
    let text = if forward { &plist.after } else { &plist.before };
    let mut tmp = plist.path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    if let Err(e) = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &plist.path)) {
        return Some(format!(
            "{} could not be written ({e})",
            plist.path.display()
        ));
    }
    reload_job(launchctl, clock, env, &job_label(env, "core"), &plist.path).await
}

/// Reload the launchd job `label` of this user's domain on `plist`: bootout, the job gone, enable, bootstrap; the
/// failure's words, or `None`. launchd reads a plist when the job is bootstrapped, so a changed program (or a job
/// disabled or booted out) never takes effect through `kickstart` alone.
pub(super) async fn reload_job(
    launchctl: &dyn Exec,
    clock: &dyn Clock,
    env: &Env,
    label: &str,
    plist: &Path,
) -> Option<String> {
    let domain = launchd_domain();
    let target = format!("{domain}/{label}");
    let _ = step(
        launchctl,
        &["launchctl", "bootout", &target],
        None,
        &[],
        step_timeout(env),
    )
    .await;
    for _ in 0..GONE_TRIES {
        if step(
            launchctl,
            &["launchctl", "print", &target],
            None,
            &[],
            step_timeout(env),
        )
        .await
        .code
            != 0
        {
            break;
        }
        clock.sleep(GONE_INTERVAL).await;
    }
    let _ = step(
        launchctl,
        &["launchctl", "enable", &target],
        None,
        &[],
        step_timeout(env),
    )
    .await;
    let path = plist.to_string_lossy();
    let ran = step(
        launchctl,
        &["launchctl", "bootstrap", &domain, &path],
        None,
        &[],
        step_timeout(env),
    )
    .await;
    if ran.code == 0 {
        return None;
    }
    let said = tail(&ran.out);
    Some(if said.is_empty() {
        format!("launchctl bootstrap exited {}", ran.code)
    } else {
        said
    })
}
