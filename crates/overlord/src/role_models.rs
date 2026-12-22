//! A role's model and effort: what a new session of the role starts on (`role_models`, one row per role a workspace
//! set). The model is a `provider/id`, the effort one of omp's thinking levels; either one unset follows the main
//! session's. Model and effort reach OMP as separate arguments. A row changes what new sessions of its role
//! start on; a live session keeps its own (`sessions.model`) until `session set-model` moves it.

use overlord_core::json::js_trim;
use overlord_core::{Error, json::repr};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use crate::model::thinking::ThinkingLevel;
use crate::profile::Profile;
use crate::session_files::session::SessionModel;
use crate::store::sessions::main_model;

/// A role's setting: its `provider/id` and its effort, each `None` for the main session's (the main session's own
/// `None`s: the main session's recorded model, else the agent's default).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RoleModel {
    pub model: Option<String>,
    pub effort: Option<ThinkingLevel>,
}

impl RoleModel {
    /// Refused unless the model is a spaceless `provider/id` with no `:level` suffix (the effort is its own field) and
    /// the effort is a level omp runs (`inherit` is no level of its own).
    pub fn check(&self) -> Result<(), Error> {
        if let Some(model) = &self.model {
            if model.is_empty() || model.contains(char::is_whitespace) || !model.contains('/') {
                return Err(Error::refused(format!(
                    "model {} is not a provider/id, e.g. mimic/claude-opus-5-5",
                    repr(model)
                )));
            }
            if let (_, Some(level)) = split_selector(model) {
                return Err(Error::refused(format!(
                    "model {} carries the effort {level}: give the model alone and the effort apart",
                    repr(model)
                )));
            }
        }
        if self.effort == Some(ThinkingLevel::Inherit) {
            return Err(Error::refused(
                "effort inherit is no level: leave the effort unset to follow the main session's",
            ));
        }
        Ok(())
    }
}

/// A model selector split into its `provider/id` and the level its `:level` suffix names (`ThinkingLevel::parse`):
/// `p/m:high` is (`p/m`, high), `p/m:inherit` (`p/m`, none), and a suffix naming no level stays in the id.
pub fn split_selector(selector: &str) -> (String, Option<ThinkingLevel>) {
    let slash = selector.rfind('/');
    let split = selector
        .rfind(':')
        .filter(|colon| slash.is_none_or(|s| *colon > s))
        .and_then(|colon| {
            let level = ThinkingLevel::parse(selector.get(colon + 1..)?)?;
            Some((selector.get(..colon)?, level))
        });
    match split {
        Some((id, level)) => (
            id.to_owned(),
            (level != ThinkingLevel::Inherit).then_some(level),
        ),
        None => (selector.to_owned(), None),
    }
}

/// The selector omp's `--model` takes for `model` at `effort`: `p/m:high`, or `p/m` with no effort.
pub fn selector(model: &str, effort: Option<ThinkingLevel>) -> String {
    match effort {
        Some(level) => format!("{model}:{level}"),
        None => model.to_owned(),
    }
}

/// The row `key` stores for `role`, none when it stores none.
fn stored(db: &Db, key: &str, role: Profile) -> Result<Option<RoleModel>, Error> {
    let row: Option<(Option<String>, Option<String>)> = db
        .conn()
        .query_row(
            "SELECT model, effort FROM role_models WHERE workspace=? AND role=?",
            [key, role.name()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    row.map(|(model, effort)| {
        let effort = effort
            .map(|name| {
                ThinkingLevel::parse(&name).ok_or_else(|| {
                    Error::internal(format!(
                        "role_models {key} {role}: effort {name:?} is no level"
                    ))
                })
            })
            .transpose()?;
        Ok(RoleModel { model, effort })
    })
    .transpose()
}

/// `role`'s setting in `key`: its row, else the main session's (`RoleModel::default`).
pub fn read_role_model(db: &Db, key: &str, role: Profile) -> Result<RoleModel, Error> {
    Ok(stored(db, key, role)?.unwrap_or_default())
}

/// Store `role`'s setting in `key`, checked ([`RoleModel::check`]), the model trimmed. New sessions of the role start
/// on it; live ones keep theirs.
pub fn write_role_model(
    db: &Db,
    key: &str,
    role: Profile,
    setting: &RoleModel,
    now: f64,
) -> Result<RoleModel, Error> {
    let setting = RoleModel {
        model: setting.model.as_deref().map(|m| js_trim(m).to_owned()),
        effort: setting.effort,
    };
    setting.check()?;
    store(db, key, role, &setting, now)?;
    Ok(setting)
}

fn store(db: &Db, key: &str, role: Profile, setting: &RoleModel, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO role_models (workspace, role, model, effort, set_ts) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(workspace, role) DO UPDATE SET model=excluded.model, effort=excluded.effort, set_ts=excluded.set_ts",
        rusqlite::params![
            key,
            role.name(),
            setting.model,
            setting.effort.map(ThinkingLevel::name),
            now
        ],
    )?;
    Ok(())
}

/// Store the main session's model from a selector (`init_workspace`'s `--model`): its `provider/id` and its effort,
/// taken as the agent would take it, with no shape check (the agent resolves a bare or fuzzy id itself).
pub fn write_lead_selector(db: &Db, key: &str, model: &str, now: f64) -> Result<(), Error> {
    let (model, effort) = split_selector(js_trim(model));
    store(
        db,
        key,
        Profile::Lead,
        &RoleModel {
            model: (!model.is_empty()).then_some(model),
            effort,
        },
        now,
    )
}

/// Store a Lead default that was already resolved against OMP's catalog, without splitting literal model IDs.
pub(crate) fn write_lead_model(
    db: &Db,
    key: &str,
    model: &RoleModel,
    now: f64,
) -> Result<(), Error> {
    store(db, key, Profile::Lead, model, now)
}

/// The main session's own setting as a selector: none when it names no model.
pub fn lead_selector(db: &Db, key: &str) -> Result<Option<String>, Error> {
    let lead = read_role_model(db, key, Profile::Lead)?;
    Ok(lead.model.map(|m| selector(&m, lead.effort)))
}

/// The selector a new session of `role` starts on in `key`. The main session's: its setting, its unset parts taken
/// from the model its own row records. Every other role's: its setting, each unset part the main session's. None when
/// no model results (the agent's default runs, its effort with it).
pub fn launch_model(db: &Db, key: &str, role: Profile) -> Result<Option<String>, Error> {
    Ok(launch_choice(db, key, role)?
        .as_ref()
        .map(SessionModel::label))
}

pub(crate) fn launch_choice(
    db: &Db,
    key: &str,
    role: Profile,
) -> Result<Option<SessionModel>, Error> {
    let lead = read_role_model(db, key, Profile::Lead)?;
    let recorded = if lead.model.is_none() || lead.effort.is_none() {
        main_model(db, key)?.map(|(m, exact)| {
            if exact {
                (
                    m.model,
                    m.thinking.as_deref().and_then(ThinkingLevel::parse),
                )
            } else {
                split_selector(&m.model)
            }
        })
    } else {
        None
    };
    let (recorded_model, recorded_effort) = recorded.map_or((None, None), |(m, e)| (Some(m), e));
    let lead_model = lead.model.or(recorded_model);
    let lead_effort = lead.effort.or(recorded_effort);
    let (model, effort) = if role == Profile::Lead {
        (lead_model, lead_effort)
    } else {
        let own = read_role_model(db, key, role)?;
        (own.model.or(lead_model), own.effort.or(lead_effort))
    };
    Ok(model.filter(|m| !m.is_empty()).map(|model| SessionModel {
        model,
        thinking: effort.map(|effort| effort.name().to_owned()),
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_db::testdb;

    const KEY: &str = "/w";

    fn workspace(model: Option<&str>) -> Db {
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            1.0,
            &WorkspaceFields {
                model,
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        db
    }

    fn set(db: &Db, role: Profile, model: Option<&str>, effort: Option<ThinkingLevel>) {
        write_role_model(
            db,
            KEY,
            role,
            &RoleModel {
                model: model.map(str::to_owned),
                effort,
            },
            2.0,
        )
        .unwrap();
    }

    #[test]
    fn a_spawn_starts_on_its_role_s_model_and_effort() {
        let db = workspace(Some("mimic/claude-opus-5-5:medium"));
        set(
            &db,
            Profile::Worker,
            Some("mimic/claude-sonnet-5-5"),
            Some(ThinkingLevel::High),
        );
        assert_eq!(
            launch_model(&db, KEY, Profile::Worker).unwrap().as_deref(),
            Some("mimic/claude-sonnet-5-5:high")
        );
    }

    #[test]
    fn a_worker_can_inherit_a_literal_lead_model_and_set_its_own_effort() {
        let db = testdb();
        let model = "openrouter/z-ai/glm-4.7:max";
        crate::store::workspaces::init_workspace_with_model(
            &db,
            KEY,
            "Lead",
            1.0,
            &WorkspaceFields::default(),
            Some(&RoleModel {
                model: Some(model.to_owned()),
                effort: None,
            }),
        )
        .unwrap();
        set(&db, Profile::Worker, None, Some(ThinkingLevel::High));
        let launch = launch_choice(&db, KEY, Profile::Worker).unwrap().unwrap();
        assert_eq!(launch.model, model);
        assert_eq!(launch.thinking.as_deref(), Some("high"));
    }

    #[test]
    fn same_as_main_follows_the_main_session_s_model_and_effort_each_apart() {
        let db = workspace(Some("mimic/claude-opus-5-5:medium"));
        assert_eq!(
            launch_model(&db, KEY, Profile::Worker).unwrap().as_deref(),
            Some("mimic/claude-opus-5-5:medium")
        );
        set(&db, Profile::Worker, None, Some(ThinkingLevel::Auto));
        set(&db, Profile::Documentalist, Some("mimic/gpt-6"), None);
        assert_eq!(
            launch_model(&db, KEY, Profile::Worker).unwrap().as_deref(),
            Some("mimic/claude-opus-5-5:auto")
        );
        assert_eq!(
            launch_model(&db, KEY, Profile::Documentalist)
                .unwrap()
                .as_deref(),
            Some("mimic/gpt-6:medium")
        );
        set(
            &db,
            Profile::Lead,
            Some("mimic/claude-fable-5-2"),
            Some(ThinkingLevel::Xhigh),
        );
        assert_eq!(
            launch_model(&db, KEY, Profile::Worker).unwrap().as_deref(),
            Some("mimic/claude-fable-5-2:auto"),
            "a change of the main session's model reaches the roles that follow it"
        );
    }

    #[test]
    fn the_main_session_s_unset_parts_come_from_its_recorded_model() {
        let db = workspace(None);
        db.conn()
            .execute(
                "UPDATE sessions SET model='mimic/claude-opus-5-5:low' WHERE workspace=? AND main=1",
                [KEY],
            )
            .unwrap();
        assert_eq!(
            launch_model(&db, KEY, Profile::Orchestrator)
                .unwrap()
                .as_deref(),
            Some("mimic/claude-opus-5-5:low")
        );
        set(&db, Profile::Lead, None, Some(ThinkingLevel::Max));
        assert_eq!(
            launch_model(&db, KEY, Profile::Lead).unwrap().as_deref(),
            Some("mimic/claude-opus-5-5:max")
        );
    }

    #[test]
    fn a_live_exact_lead_id_with_no_effort_is_not_a_legacy_selector() {
        let db = workspace(None);
        let id = "openrouter/other/model:high";
        crate::store::sessions::write_model(&db, KEY, "Lead", Some(id), None).unwrap();
        let inherited = launch_choice(&db, KEY, Profile::Worker).unwrap().unwrap();
        assert_eq!(inherited.model, id);
        assert_eq!(inherited.thinking, None);

        crate::store::sessions::set_model(&db, KEY, "Lead", Some(id)).unwrap();
        let legacy = launch_choice(&db, KEY, Profile::Worker).unwrap().unwrap();
        assert_eq!(legacy.model, "openrouter/other/model");
        assert_eq!(legacy.thinking.as_deref(), Some("high"));
    }

    #[test]
    fn no_model_anywhere_runs_the_agent_s_default() {
        let db = workspace(None);
        set(&db, Profile::Worker, None, Some(ThinkingLevel::High));
        assert_eq!(launch_model(&db, KEY, Profile::Worker).unwrap(), None);
    }

    #[test]
    fn a_write_refuses_a_model_that_is_no_provider_id_or_carries_an_effort() {
        let db = workspace(Some("mimic/claude-opus-5-5"));
        let write = |model: &str, effort| {
            write_role_model(
                &db,
                KEY,
                Profile::Worker,
                &RoleModel {
                    model: Some(model.to_owned()),
                    effort,
                },
                2.0,
            )
        };
        assert!(
            write("opus", None)
                .unwrap_err()
                .message()
                .contains("provider/id")
        );
        assert!(
            write("mimic/x:high", None)
                .unwrap_err()
                .message()
                .contains("effort high")
        );
        assert!(
            write("mimic/x", Some(ThinkingLevel::Inherit))
                .unwrap_err()
                .message()
                .contains("inherit")
        );
        assert_eq!(
            write(" mimic/x ", Some(ThinkingLevel::Off)).unwrap(),
            RoleModel {
                model: Some("mimic/x".to_owned()),
                effort: Some(ThinkingLevel::Off)
            }
        );
        assert_eq!(
            read_role_model(&db, KEY, Profile::Worker)
                .unwrap()
                .model
                .as_deref(),
            Some("mimic/x")
        );
    }

    #[test]
    fn a_selector_splits_only_on_a_level_suffix() {
        assert_eq!(
            split_selector("p/m:high"),
            ("p/m".to_owned(), Some(ThinkingLevel::High))
        );
        assert_eq!(split_selector("p/m:inherit"), ("p/m".to_owned(), None));
        assert_eq!(split_selector("p/m:free"), ("p/m:free".to_owned(), None));
        assert_eq!(split_selector("a:b/m"), ("a:b/m".to_owned(), None));
    }
}
