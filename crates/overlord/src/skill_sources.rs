//! Which skills a session of Overlord's omp loads, and which of them Settings turns off. Skills are omp's: its
//! marketplaces and plugins (`omp plugin marketplace`, `omp plugin install`) and the cross-agent folder
//! `~/.agents/skills` (where `npx skills add` installs), all listed by `omp skill list --json`. omp lists a name given
//! twice once. Overlord keeps only the on/off state: omp's own `disabledExtensions` of Overlord's agent dir (`skill:<name>`
//! turns one off), read and written through `omp config get|set` ([`set_enabled`]). A turned-off skill is listed from
//! a listing in an agent dir of its own that turns nothing off ([`Omp::catalog`]). No skill file is written or copied here.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use overlord_core::exec::{Call, Exec, Ran};
use overlord_core::{Env, Error};
use serde_json::Value;

use crate::omp::{contained, io_error, omp_dir, omp_program};

/// The agent dir's own `skills/`: skills written there by Overlord's earlier releases, and removed by
/// [`remove_legacy_shipped`].
pub fn skills_dir(env: &Env) -> PathBuf {
    overlord_core::version::agent_dir(env).join("skills")
}

/// The cross-agent skills folder `npx skills add` installs into.
pub fn agents_skills_dir(env: &Env) -> PathBuf {
    env.home().join(".agents/skills")
}

/// What a skill of the cross-agent folder is listed under, in place of a marketplace name.
pub const AGENTS_SOURCE: &str = "~/.agents/skills";

/// omp's provider id for [`agents_skills_dir`]; its `agents:project` twin depends on the directory omp runs in and is
/// left out.
const AGENTS_USER_PROVIDER: &str = "agents:user";

/// The agent dir [`Omp::catalog`] runs omp in: no settings, so nothing is turned off there.
fn catalog_dir(env: &Env) -> PathBuf {
    omp_dir(env).join("skill-catalog")
}

/// omp's setting listing what its loading leaves out; a skill's id in it is [`SKILL_ID`] then its name.
const DISABLED_SETTING: &str = "disabledExtensions";

const SKILL_ID: &str = "skill:";

/// Serialises every read-modify-write of omp's `disabledExtensions`: omp's `config get` then `config set` is not atomic,
/// so two toggles at once would each write their own change over the setting both read, and one would be lost.
static DISABLED_WRITE: Mutex<()> = Mutex::new(());

/// Read omp's `disabledExtensions`, apply `change` and write the result when it differs, with no other change between.
fn update_disabled(
    omp: &Omp<'_>,
    change: impl FnOnce(&[String]) -> Option<Vec<String>>,
) -> Result<(), Error> {
    let _held = DISABLED_WRITE
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(next) = change(&omp.disabled()?) {
        omp.set_disabled(&next)?;
    }
    Ok(())
}

/// One skill omp loads for a session, or one turned off in `disabledExtensions`, and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedSkill {
    pub name: String,
    pub description: String,
    /// The marketplace it came from, [`AGENTS_SOURCE`], or omp's provider name; `None` for omp's built-in skills.
    pub source: Option<String>,
    /// Sessions load it; false: turned off in omp's `disabledExtensions`.
    pub enabled: bool,
}

/// Runs omp's `skill` and `config` commands in Overlord's agent dir.
#[derive(Debug)]
pub struct Omp<'a> {
    env: &'a Env,
    exec: &'a dyn Exec,
}

impl<'a> Omp<'a> {
    pub fn new(env: &'a Env, exec: &'a dyn Exec) -> Omp<'a> {
        Omp { env, exec }
    }

    fn spawn(&self, words: &[&str], agent_dir: Option<&Path>, extra: &[(String, String)]) -> Ran {
        let mut argv = vec![omp_program(self.env)];
        argv.extend(words.iter().map(|w| (*w).to_owned()));
        let c = contained(self.env);
        let mut call = Call::new(argv);
        for (name, value) in c.env {
            call = call.env_add(&name, value);
        }
        if let Some(dir) = agent_dir {
            call = call.env_add("PI_CODING_AGENT_DIR", dir.to_string_lossy());
        }
        for name in c.unset {
            call = call.env_remove(name);
        }
        for (name, value) in extra {
            call = call.env_add(name, value);
        }
        self.exec.run(&call)
    }

    /// omp's run of `args` as it ended, for a caller that reads only its exit code and its JSON: a program that is not
    /// there is the error. `extra` adds variables to omp's environment (a marketplace's git credential).
    pub(crate) fn run(&self, args: &[&str], extra: &[(String, String)]) -> Result<Ran, Error> {
        let ran = self.spawn(args, None, extra);
        if ran.program_missing() {
            return Err(Error::refused(crate::omp::omp_not_found(&omp_program(
                self.env,
            ))));
        }
        Ok(ran)
    }

    /// omp's output, or why there is none: a program that did not run, or a failure omp marks with `✘`.
    pub(crate) fn ok(&self, args: &[&str]) -> Result<String, Error> {
        self.ok_in(args, None)
    }

    /// [`Omp::ok`] with `agent_dir` in place of Overlord's agent dir.
    fn ok_in(&self, args: &[&str], agent_dir: Option<&Path>) -> Result<String, Error> {
        let ran = self.spawn(args, agent_dir, &[]);
        if ran.program_missing() {
            return Err(Error::refused(crate::omp::omp_not_found(&omp_program(
                self.env,
            ))));
        }
        let said = format!("{}{}", ran.out, ran.err);
        if ran.timed_out || ran.code != 0 || said.contains('✘') {
            let line = said
                .lines()
                .find(|l| l.contains('✘'))
                .unwrap_or_else(|| said.trim());
            return Err(Error::refused(format!(
                "omp {}: {}",
                args.join(" "),
                line.trim_start_matches('✘').trim()
            )));
        }
        Ok(ran.out)
    }

    /// The skills a session of Overlord's omp loads: everything omp lists.
    pub fn skills(&self) -> Result<Vec<LoadedSkill>, Error> {
        parse_skills(&self.ok(&["skill", "list", "--json"])?, false)
    }

    /// The marketplace skills and the cross-agent folder's, the ones Overlord's agent dir turns off included: omp's
    /// listing in [`catalog_dir`].
    pub fn catalog(&self) -> Result<Vec<LoadedSkill>, Error> {
        let dir = catalog_dir(self.env);
        std::fs::create_dir_all(&dir).map_err(|e| io_error(&dir, &e))?;
        parse_skills(&self.ok_in(&["skill", "list", "--json"], Some(&dir))?, true)
    }

    /// omp's `disabledExtensions` of Overlord's agent dir: every id it turns off, skills and others.
    pub fn disabled(&self) -> Result<Vec<String>, Error> {
        let out = self.ok(&["config", "get", DISABLED_SETTING, "--json"])?;
        let json: Value = serde_json::from_str(&out).map_err(|e| {
            Error::refused(format!("omp config get {DISABLED_SETTING} --json: {e}"))
        })?;
        Ok(json
            .get("value")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|id| id.as_str().map(str::to_owned))
            .collect())
    }

    /// Write omp's `disabledExtensions` of Overlord's agent dir.
    pub fn set_disabled(&self, ids: &[String]) -> Result<(), Error> {
        let value = serde_json::to_string(ids).map_err(Error::internal)?;
        self.ok(&["config", "set", DISABLED_SETTING, &value])
            .map(|_| ())
    }
}

/// `omp skill list --json`, sorted by name; with `catalog_only`, only the skills of an installed marketplace plugin or
/// of [`agents_skills_dir`].
fn parse_skills(out: &str, catalog_only: bool) -> Result<Vec<LoadedSkill>, Error> {
    let json: Value = serde_json::from_str(out)
        .map_err(|e| Error::refused(format!("omp skill list --json: {e}")))?;
    let mut skills: Vec<LoadedSkill> = json
        .get("skills")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|s| {
            let name = s.get("name")?.as_str()?.to_owned();
            let provider = s.get("source").and_then(Value::as_str).unwrap_or_default();
            let cross_agent = provider == AGENTS_USER_PROVIDER;
            if provider.starts_with("agents:") && !cross_agent {
                return None;
            }
            let dir = s.get("baseDir").and_then(Value::as_str).unwrap_or_default();
            let marketplace = marketplace_of(dir);
            if catalog_only && marketplace.is_none() && !cross_agent {
                return None;
            }
            let source = if cross_agent {
                Some(AGENTS_SOURCE.to_owned())
            } else {
                marketplace
                    .or_else(|| (!provider.starts_with("native:")).then(|| provider.to_owned()))
            };
            Some(LoadedSkill {
                description: s
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                source,
                name,
                enabled: true,
            })
        })
        .collect();
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(skills)
}

/// `disabled` with the skills `names` turned on (their ids taken out) or off (put in at the end), every other id kept
/// in place; `None` when nothing changes.
fn with_skills(disabled: &[String], names: &[String], enabled: bool) -> Option<Vec<String>> {
    let ids: Vec<String> = names.iter().map(|n| format!("{SKILL_ID}{n}")).collect();
    let mut next: Vec<String> = disabled
        .iter()
        .filter(|id| !enabled || !ids.contains(id))
        .cloned()
        .collect();
    if !enabled {
        for id in ids {
            if !next.contains(&id) {
                next.push(id);
            }
        }
    }
    (next != disabled).then_some(next)
}

/// The marketplace a skill directory of an installed plugin belongs to: omp caches `<plugin>___<marketplace>___<version>`.
fn marketplace_of(base_dir: &str) -> Option<String> {
    base_dir.split('/').find_map(|part| {
        let mut parts = part.split("___");
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(_), Some(marketplace), Some(_), None) => Some(marketplace.to_owned()),
            _ => None,
        }
    })
}

/// Every skill omp loads, and the ones of the marketplaces and the cross-agent folder that are turned off, with
/// `enabled: false`.
pub fn states(env: &Env, exec: &dyn Exec) -> Result<Vec<LoadedSkill>, Error> {
    let omp = Omp::new(env, exec);
    let mut skills = omp.skills()?;
    let off: Vec<LoadedSkill> = omp
        .catalog()?
        .into_iter()
        .filter(|s| !skills.iter().any(|loaded| loaded.name == s.name))
        .map(|s| LoadedSkill {
            enabled: false,
            ..s
        })
        .collect();
    skills.extend(off);
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(skills)
}

/// Every skill name a role may list: omp's listing, the turned-off ones included.
pub fn known_skill_names(env: &Env, exec: &dyn Exec) -> Result<Vec<String>, Error> {
    let omp = Omp::new(env, exec);
    let mut names: Vec<String> = omp
        .skills()?
        .into_iter()
        .chain(omp.catalog()?)
        .map(|s| s.name)
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

/// Turn the skills `names` on or off for the sessions started from now on, in omp's `disabledExtensions` of Overlord's
/// agent dir; a name omp does not list is refused.
pub fn set_enabled(
    env: &Env,
    exec: &dyn Exec,
    names: &[String],
    enabled: bool,
) -> Result<(), Error> {
    if names.is_empty() {
        return Err(Error::refused("name at least one skill"));
    }
    let known = known_skill_names(env, exec)?;
    if let Some(unknown) = names.iter().find(|n| !known.contains(n)) {
        return Err(Error::NotFound(format!("no skill {unknown:?}")));
    }
    update_disabled(&Omp::new(env, exec), |disabled| {
        with_skills(disabled, names, enabled)
    })
}

/// The names of the skill folders (a `SKILL.md` inside, a symlinked folder included) directly under `dir`.
pub fn skill_folder_names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("SKILL.md").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Removes the skills Overlord's earlier releases wrote into the agent dir's `skills/` (each carries a
/// `.overlord-pin` stamp): they would shadow the same skills of a source, and nothing rewrites them any more.
pub fn remove_legacy_shipped(env: &Env) -> Result<(), Error> {
    let root = skills_dir(env);
    let read = match std::fs::read_dir(&root) {
        Ok(read) => read,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(io_error(&root, &e)),
    };
    for entry in read.flatten() {
        let path = entry.path();
        let stamped = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir())
            && path.join(".overlord-pin").is_file();
        if stamped {
            std::fs::remove_dir_all(&path).map_err(|e| io_error(&path, &e))?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use overlord_core::exec::CallEnv;
    use std::future::Future;
    use std::sync::Condvar;
    use std::time::Duration;

    fn env_in(dir: &Path) -> Env {
        Env::empty()
            .with("HOME", dir.join("home").to_string_lossy())
            .with("OVERLORD_AGENT_DIR", dir.join("agent").to_string_lossy())
            .with("OVERLORD_ROOT", dir.join("root").to_string_lossy())
            .with("OVERLORD_OMP", "omp")
    }

    fn listed(name: &str, base_dir: &str, provider: &str) -> Value {
        serde_json::json!({"name": name, "description": provider, "baseDir": base_dir, "source": provider})
    }

    fn plugin_skill(name: &str) -> Value {
        listed(
            name,
            &format!(
                "/h/.omp/plugins/cache/plugins/agent-skills___agent-skills___1.0.0/skills/{name}"
            ),
            "claude-plugins:user",
        )
    }

    /// omp in tests: `skill list` answers `loaded` from Overlord's agent dir and `catalog` from its own, and
    /// `disabledExtensions` lives in memory. Each `config get` waits up to 200 ms for a second reader, so two toggles
    /// that are not serialised both read the setting before either writes it.
    #[derive(Debug)]
    struct Fake {
        loaded: Value,
        catalog: Value,
        value: Mutex<Vec<String>>,
        readers: Mutex<usize>,
        arrived: Condvar,
    }

    impl Fake {
        fn new(loaded: Value, catalog: Value) -> Fake {
            Fake {
                loaded,
                catalog,
                value: Mutex::new(Vec::new()),
                readers: Mutex::new(0),
                arrived: Condvar::new(),
            }
        }
    }

    impl Exec for Fake {
        fn run(&self, call: &Call) -> Ran {
            let args = &call.argv[1..];
            match args.first().map(String::as_str) {
                Some("skill") => {
                    let CallEnv::Add(vars) = &call.env;
                    let in_catalog = vars
                        .get("PI_CODING_AGENT_DIR")
                        .is_some_and(|dir| dir.ends_with("skill-catalog"));
                    let listing = if in_catalog {
                        &self.catalog
                    } else {
                        &self.loaded
                    };
                    Ran::ok(serde_json::json!({ "skills": listing }).to_string())
                }
                Some("config") if args.get(1).map(String::as_str) == Some("get") => {
                    let read = self.value.lock().unwrap().clone();
                    let mut readers = self.readers.lock().unwrap();
                    *readers += 1;
                    self.arrived.notify_all();
                    drop(
                        self.arrived
                            .wait_timeout_while(readers, Duration::from_millis(200), |n| *n < 2)
                            .unwrap(),
                    );
                    Ran::ok(serde_json::json!({ "value": read }).to_string())
                }
                Some("config") if args.get(1).map(String::as_str) == Some("set") => {
                    *self.value.lock().unwrap() = serde_json::from_str(&args[3]).unwrap();
                    Ran::ok("✓ Set")
                }
                _ => Ran::code(1).with_err(format!("unexpected omp call {args:?}")),
            }
        }

        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    #[test]
    fn omp_lists_the_cross_agent_folder_under_its_own_label_and_leaves_project_skills_out() {
        let out = serde_json::json!({"skills": [
            listed("npx-only", "/h/.agents/skills/npx-only", "agents:user"),
            listed("per-project", "/repo/.agents/skills/per-project", "agents:project"),
            listed("mine", "/a/skills/mine", "native:user"),
            plugin_skill("research"),
        ]})
        .to_string();
        let skills = parse_skills(&out, false).unwrap();
        let seen: Vec<(&str, Option<&str>)> = skills
            .iter()
            .map(|s| (s.name.as_str(), s.source.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                ("mine", None),
                ("npx-only", Some(AGENTS_SOURCE)),
                ("research", Some("agent-skills")),
            ]
        );
    }

    #[test]
    fn the_catalog_keeps_marketplace_and_cross_agent_skills_only() {
        let out = serde_json::json!({"skills": [
            listed("mine", "/a/skills/mine", "native:user"),
            listed("npx-only", "/h/.agents/skills/npx-only", "agents:user"),
            plugin_skill("research"),
        ]})
        .to_string();
        let names: Vec<String> = parse_skills(&out, true)
            .unwrap()
            .into_iter()
            .map(|s| s.name)
            .collect();
        assert_eq!(names, ["npx-only", "research"]);
    }

    #[test]
    fn a_turned_off_skill_is_listed_off_and_known_to_roles() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let exec = Fake::new(
            serde_json::json!([plugin_skill("research")]),
            serde_json::json!([plugin_skill("research"), plugin_skill("lavish")]),
        );
        set_enabled(&env, &exec, &["lavish".to_owned()], false).unwrap();
        let skills = states(&env, &exec).unwrap();
        let lavish = skills.iter().find(|s| s.name == "lavish").unwrap();
        assert!(!lavish.enabled);
        assert!(
            skills
                .iter()
                .find(|s| s.name == "research")
                .unwrap()
                .enabled
        );
        assert_eq!(
            known_skill_names(&env, &exec).unwrap(),
            ["lavish", "research"]
        );
    }

    #[test]
    fn set_enabled_writes_disabled_extensions_and_refuses_an_unknown_or_no_name() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let exec = Fake::new(
            serde_json::json!([plugin_skill("research")]),
            serde_json::json!([plugin_skill("research")]),
        );
        set_enabled(&env, &exec, &["research".to_owned()], false).unwrap();
        assert_eq!(*exec.value.lock().unwrap(), ["skill:research"]);
        set_enabled(&env, &exec, &["research".to_owned()], true).unwrap();
        assert!(exec.value.lock().unwrap().is_empty());
        assert!(matches!(
            set_enabled(&env, &exec, &["nope".to_owned()], false),
            Err(Error::NotFound(_))
        ));
        assert!(set_enabled(&env, &exec, &[], false).is_err());
    }

    #[test]
    fn two_concurrent_toggles_of_different_skills_both_land_in_disabled_extensions() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let exec = Fake::new(
            serde_json::json!([plugin_skill("a"), plugin_skill("b")]),
            serde_json::json!([plugin_skill("a"), plugin_skill("b")]),
        );
        std::thread::scope(|s| {
            s.spawn(|| set_enabled(&env, &exec, &["a".to_owned()], false).unwrap());
            s.spawn(|| set_enabled(&env, &exec, &["b".to_owned()], false).unwrap());
        });
        let mut value = exec.value.lock().unwrap().clone();
        value.sort();
        assert_eq!(value, ["skill:a", "skill:b"]);
    }

    #[test]
    fn with_skills_turns_skill_ids_on_and_off_and_keeps_every_other_id_in_place() {
        let disabled = vec!["extension:x".to_owned(), "skill:a".to_owned()];
        assert_eq!(
            with_skills(&disabled, &["b".to_owned()], false),
            Some(vec![
                "extension:x".to_owned(),
                "skill:a".to_owned(),
                "skill:b".to_owned()
            ])
        );
        assert_eq!(
            with_skills(&disabled, &["a".to_owned()], true),
            Some(vec!["extension:x".to_owned()])
        );
        assert_eq!(with_skills(&disabled, &["a".to_owned()], false), None);
    }

    #[test]
    fn remove_legacy_shipped_removes_only_stamped_folders() {
        let dir = tempfile::tempdir().unwrap();
        let env = env_in(dir.path());
        let root = skills_dir(&env);
        let shipped = root.join("old");
        std::fs::create_dir_all(&shipped).unwrap();
        std::fs::write(shipped.join(".overlord-pin"), "").unwrap();
        let own = root.join("mine");
        std::fs::create_dir_all(&own).unwrap();
        remove_legacy_shipped(&env).unwrap();
        assert!(!shipped.exists());
        assert!(own.exists());
    }
}
