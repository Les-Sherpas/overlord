//! A role's model and effort: what a new session of the role starts on (`role_models`, one row per role a workspace
//! set). The model is a `provider/id`, and effort is an exact OMP picker value. A role inherits the main session's
//! effort only when the target model supports it. A live session keeps its own recorded model.

use std::collections::BTreeMap;

use overlord_core::json::js_trim;
use overlord_core::{Env, Error, json::repr};
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

use crate::catalog::{self, resolve_key};
use crate::model::thinking::ThinkingLevel;
use crate::profile::Profile;
use crate::session_files::session::SessionModel;
use crate::store::sessions::main_model;

/// A role's setting: a model ID and an exact OMP effort, saved independently.
/// Unset values follow the main session, but only a compatible effort is inherited.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RoleModel {
    pub model: Option<String>,
    pub effort: Option<String>,
}

impl RoleModel {
    /// Normalize the model field without changing the exact effort spelling.
    pub(crate) fn from_fields(
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<Self, Error> {
        let model = model.map(|model| {
            let trimmed = js_trim(&model);
            if trimmed.len() == model.len() {
                model
            } else {
                trimmed.to_owned()
            }
        });
        if let Some(model) = &model
            && (model.contains(char::is_whitespace)
                || !model
                    .split_once('/')
                    .is_some_and(|(provider, id)| !provider.is_empty() && !id.is_empty()))
        {
            return Err(Error::refused(format!(
                "model {} is not a provider/id, e.g. mimic/claude-opus-5-5",
                repr(model)
            )));
        }
        if effort.as_deref() == Some("inherit") {
            return Err(Error::refused(
                "effort inherit is no level: leave the effort unset to follow the main session's",
            ));
        }
        Ok(Self { model, effort })
    }
}

/// A possible effort suffix: a colon in the provider or in a nonfinal segment belongs to the id.
fn suffix(selector: &str) -> Option<(&str, &str)> {
    selector
        .rsplit_once(':')
        .filter(|(base, effort)| !base.is_empty() && !effort.is_empty() && !effort.contains('/'))
}

/// A display selector: `p/m:high`, or `p/m` with no effort. Never used to launch an exact choice.
fn selector(model: &str, effort: Option<&str>) -> String {
    match effort {
        Some(level) => format!("{model}:{level}"),
        None => model.to_owned(),
    }
}

#[derive(Debug, Default)]
struct StoredRoleModel {
    setting: RoleModel,
    exact: bool,
}

impl StoredRoleModel {
    fn read(db: &Db, key: &str, role: Profile) -> Result<Self, Error> {
        Ok(db
            .conn()
            .query_row(
                "SELECT model, effort, model_exact FROM role_models WHERE workspace=? AND role=?",
                [key, role.name()],
                |r| {
                    Ok(Self {
                        setting: RoleModel {
                            model: r.get(0)?,
                            effort: r.get(1)?,
                        },
                        exact: r.get(2)?,
                    })
                },
            )
            .optional()?
            .unwrap_or_default())
    }

    fn selection(&self) -> Selection<'_> {
        Selection {
            model: self.setting.model.as_deref(),
            effort: self.setting.effort.as_deref(),
            exact: self.exact,
        }
    }
}

/// `role`'s setting in `key`: its row, else the main session's (`RoleModel::default`).
pub fn read_role_model(db: &Db, key: &str, role: Profile) -> Result<RoleModel, Error> {
    Ok(StoredRoleModel::read(db, key, role)?.setting)
}

/// Store the parts of a legacy selector without claiming that the catalog validated its ID.
pub(crate) fn write_role_model(
    db: &Db,
    key: &str,
    role: Profile,
    setting: &RoleModel,
    now: f64,
) -> Result<(), Error> {
    write_selection(
        db,
        key,
        role,
        Selection {
            model: setting.model.as_deref(),
            effort: setting.effort.as_deref(),
            exact: false,
        },
        now,
    )
}

fn write_selection(
    db: &Db,
    key: &str,
    role: Profile,
    selected: Selection<'_>,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO role_models (workspace, role, model, effort, model_exact, set_ts) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(workspace, role) DO UPDATE SET model=excluded.model, effort=excluded.effort,
            model_exact=excluded.model_exact, set_ts=excluded.set_ts",
        rusqlite::params![key, role.name(), selected.model, selected.effort, selected.exact, now],
    )?;
    Ok(())
}

/// Store the Lead's separately validated OMP picker choice, including an ID with no chosen effort.
pub(crate) fn write_lead_choice(
    db: &Db,
    key: &str,
    choice: &SessionModel,
    now: f64,
) -> Result<(), Error> {
    write_selection(db, key, Profile::Lead, Selection::exact(choice), now)
}

/// Store a legacy workspace initializer's selector. Real launches with a resolved choice store the pair directly.
pub fn write_lead_selector(db: &Db, key: &str, model: &str, now: f64) -> Result<(), Error> {
    let setting = RoleCatalog::default().legacy_setting(model);
    if setting.model.is_some() {
        write_role_model(db, key, Profile::Lead, &setting, now)?;
    }
    Ok(())
}

/// The main session's own setting as a selector: none when it names no model.
pub fn lead_selector(db: &Db, key: &str) -> Result<Option<String>, Error> {
    let lead = read_role_model(db, key, Profile::Lead)?;
    Ok(lead.model.map(|m| selector(&m, lead.effort.as_deref())))
}

#[derive(Clone, Copy, Default)]
struct Selection<'a> {
    model: Option<&'a str>,
    effort: Option<&'a str>,
    exact: bool,
}

impl<'a> Selection<'a> {
    fn exact(choice: &'a SessionModel) -> Self {
        Self {
            model: Some(&choice.model),
            effort: choice.thinking.as_deref(),
            exact: true,
        }
    }

    fn follow(self, source: Self, catalog: &RoleCatalog) -> Self {
        let Some(model) = self.model else {
            // Inheriting the model also inherits its configured effort. Validate the pair as a
            // unit rather than silently dropping the effort of an ambiguous or stale model.
            return Self {
                effort: self.effort.or(source.effort),
                ..source
            };
        };
        let effort = self.effort.or_else(|| {
            let level = source.effort?;
            match catalog.efforts_for(model) {
                Some(efforts) => efforts.iter().any(|e| e == level).then_some(level),
                // Keep the effort on the same legacy selector, but never transfer it to another
                // without affirmative support.
                None if !catalog.loaded || !model.contains('/') => {
                    (Some(model) == source.model).then_some(level)
                }
                None => None,
            }
        });
        Self { effort, ..self }
    }

    fn into_choice(self) -> Option<SessionModel> {
        self.model.map(|model| SessionModel {
            model: model.to_owned(),
            thinking: self.effort.map(str::to_owned),
        })
    }
}

/// The database inputs to a role launch. Read under the DB lock; discover OMP capabilities after releasing it.
#[derive(Debug)]
pub(crate) struct RoleLaunch {
    role: Profile,
    setting: StoredRoleModel,
    lead: StoredRoleModel,
    recorded: Option<(SessionModel, bool)>,
}

impl RoleLaunch {
    pub(crate) fn read(db: &Db, key: &str, role: Profile) -> Result<Self, Error> {
        Ok(Self {
            role,
            setting: StoredRoleModel::read(db, key, role)?,
            lead: if role == Profile::Lead {
                StoredRoleModel::default()
            } else {
                StoredRoleModel::read(db, key, Profile::Lead)?
            },
            recorded: main_model(db, key)?.filter(|(choice, _)| !choice.model.is_empty()),
        })
    }

    pub(crate) fn with_exact_setting(mut self, setting: RoleModel) -> Self {
        self.setting = StoredRoleModel {
            exact: setting.model.is_some(),
            setting,
        };
        self
    }

    /// Recheck against the current inherited model before saving, since OMP discovery runs outside the DB lock.
    pub(crate) fn save(
        self,
        db: &Db,
        key: &str,
        catalog: &RoleCatalog,
        now: f64,
    ) -> Result<Self, Error> {
        let mut launch = Self::read(db, key, self.role)?;
        launch.setting = self.setting;
        launch.check(catalog)?;
        write_selection(db, key, launch.role, launch.setting.selection(), now)?;
        Ok(launch)
    }

    fn lead(&self) -> Selection<'_> {
        let stored = if self.role == Profile::Lead {
            &self.setting
        } else {
            &self.lead
        };
        stored.selection()
    }

    fn recorded<'a>(&'a self, catalog: &'a RoleCatalog) -> Selection<'a> {
        match self.recorded.as_ref() {
            Some((choice, true)) => Selection::exact(choice),
            Some((legacy, false)) => catalog.decode(&legacy.model),
            None => Selection::default(),
        }
    }

    pub(crate) fn setting(&self) -> &RoleModel {
        &self.setting.setting
    }

    fn configured_model(&self) -> Selection<'_> {
        if self.setting().model.is_some() {
            self.setting.selection()
        } else {
            self.lead()
        }
    }

    fn requires_exact_catalog(&self) -> bool {
        let configured = self.configured_model();
        configured.exact
            || (configured.model.is_none()
                && self.recorded.as_ref().is_some_and(|(_, exact)| *exact))
    }

    fn needs_catalog(&self) -> bool {
        let lead = self.lead();
        self.requires_exact_catalog()
            || self.setting().effort.is_some()
            || self.setting().model.as_deref().and_then(suffix).is_some()
            || lead.effort.is_some()
            || lead.model.and_then(suffix).is_some()
            || ((lead.model.is_none() || lead.effort.is_none())
                && self.recorded.as_ref().is_some_and(|(choice, _)| {
                    choice.thinking.is_some() || suffix(&choice.model).is_some()
                }))
    }

    /// Check the submitted exact pair, including a model followed from the main session. No stored values are changed.
    fn check(&self, catalog: &RoleCatalog) -> Result<(), Error> {
        let explicit = self.setting().model.as_deref();
        if let Some(model) = explicit
            && !catalog.efforts.contains_key(model)
        {
            if suffix(model).is_some()
                && let Some((_, Some(effort))) = catalog.resolve(model)
            {
                return Err(Error::refused(format!(
                    "model {} carries the effort {effort}: give the model alone and the effort apart",
                    repr(model)
                )));
            }
            return Err(Error::refused(format!(
                "unknown model {}: no exact provider/id in OMP's picker",
                repr(model)
            )));
        }
        if self.setting().effort.is_some() {
            self.checked_launch(catalog)?;
        }
        Ok(())
    }

    fn effective<'a>(&'a self, catalog: &'a RoleCatalog) -> Selection<'a> {
        let lead = self.lead();
        let lead = if lead.model.is_none() || lead.effort.is_none() {
            lead.follow(self.recorded(catalog), catalog)
        } else {
            lead
        };
        if self.role == Profile::Lead {
            lead
        } else {
            self.setting.selection().follow(lead, catalog)
        }
    }

    /// Resolve a preview without claiming a stale configured pair will launch.
    pub(crate) fn choice(&self, catalog: &RoleCatalog) -> Result<Option<SessionModel>, Error> {
        Ok(self.checked_launch(catalog)?.into_choice())
    }

    async fn launch_catalog(&self, env: &Env) -> Result<RoleCatalog, Error> {
        if self.setting().effort.is_some() || self.requires_exact_catalog() {
            RoleCatalog::load(env).await
        } else if self.needs_catalog()
            || self
                .configured_model()
                .model
                .is_some_and(|model| model.contains('/'))
        {
            Ok(RoleCatalog::for_legacy_launch(env).await)
        } else {
            Ok(RoleCatalog::default())
        }
    }

    /// Prove the launch's final pair when possible; a legacy selector without a catalog match stays legacy.
    pub(crate) async fn launch_with_provenance(
        &self,
        env: &Env,
    ) -> Result<(Option<SessionModel>, bool), Error> {
        let catalog = self.launch_catalog(env).await?;
        let current = self.checked_launch(&catalog)?;
        let exact = current
            .model
            .is_some_and(|model| model.contains('/') && catalog.efforts_for(model).is_some());
        let mut choice = current.into_choice();
        // Keep a legacy effort suffix in the selector; a persisted separate effort signifies an exact pair.
        if !exact
            && let Some(choice) = &mut choice
            && let Some(effort) = choice.thinking.take()
        {
            choice.model.push(':');
            choice.model.push_str(&effort);
        }
        Ok((choice, exact))
    }

    fn checked_launch<'a>(&'a self, catalog: &'a RoleCatalog) -> Result<Selection<'a>, Error> {
        let mut current = self.effective(catalog);
        let Some(model) = current.model else {
            return if let Some(effort) = current.effort {
                Err(Error::refused(format!(
                    "{} has effort {} but no model to use it on",
                    self.role,
                    repr(effort)
                )))
            } else {
                Ok(current)
            };
        };
        if current.exact {
            catalog.check_saved_id(model)?;
        } else if suffix(model).is_some()
            && catalog.efforts_for(model).is_none()
            && let Some((_, Some(_))) = catalog.resolve(model)
        {
            return Err(Error::refused(format!(
                "saved model {} is no longer a literal catalog id",
                repr(model)
            )));
        }
        if let Some(effort) = current.effort {
            let model = if current.exact || catalog.efforts_for(model).is_some() {
                model
            } else if model.contains('/') {
                catalog
                    .resolve(model)
                    .and_then(|(key, level)| level.is_none().then_some(key))
                    .unwrap_or(model)
            } else {
                catalog.unique_bare(model)?.ok_or_else(|| {
                    Error::refused(format!(
                        "cannot resolve legacy model {} in OMP's picker to check effort {}",
                        repr(model),
                        repr(effort)
                    ))
                })?
            };
            if catalog.loaded || self.setting().effort.is_some() {
                catalog.check_effort(model, effort)?;
            }
            current.model = Some(model);
        }
        Ok(current)
    }
}

/// Every model in OMP's picker and its exact, ordered effort choices.
#[derive(Debug, Default)]
pub(crate) struct RoleCatalog {
    efforts: BTreeMap<String, Vec<String>>,
    // Even an empty picker can confirm that a saved model is no longer listed.
    loaded: bool,
}

impl RoleCatalog {
    fn unique_bare(&self, model: &str) -> Result<Option<&str>, Error> {
        let mut keys = self
            .efforts
            .keys()
            .filter(|key| key.split_once('/').is_some_and(|(_, id)| id == model));
        let key = keys.next();
        if keys.next().is_some() {
            return Err(Error::refused(format!(
                "legacy model {} is ambiguous in OMP's picker; choose an exact provider/id",
                repr(model)
            )));
        }
        Ok(key.map(String::as_str))
    }

    fn resolve<'a, 's>(&'a self, model: &'s str) -> Option<(&'a str, Option<&'s str>)> {
        if self.efforts.is_empty() {
            return None;
        }
        if !model.contains('/') {
            return self
                .unique_bare(model)
                .ok()
                .flatten()
                .map(|key| (key, None));
        }
        resolve_key(
            self.efforts
                .iter()
                .map(|(key, levels)| (key.as_str(), levels.as_slice())),
            model,
        )
        .ok()
    }

    fn check_saved_id(&self, model: &str) -> Result<(), Error> {
        if !self.loaded {
            return Err(Error::refused(format!(
                "cannot verify saved model {}: OMP's picker is unavailable",
                repr(model)
            )));
        }
        if self.efforts_for(model).is_none() {
            return Err(Error::refused(format!(
                "saved model {} is no longer in OMP's picker",
                repr(model)
            )));
        }
        Ok(())
    }

    fn check_effort(&self, model: &str, effort: &str) -> Result<(), Error> {
        if !self
            .efforts_for(model)
            .is_some_and(|levels| levels.iter().any(|level| level == effort))
        {
            return Err(Error::refused(format!(
                "model {} does not support effort {}",
                repr(model),
                repr(effort)
            )));
        }
        Ok(())
    }

    fn efforts_for(&self, model: &str) -> Option<&[String]> {
        self.efforts.get(model).map(Vec::as_slice)
    }

    fn decode<'a>(&'a self, model: &'a str) -> Selection<'a> {
        let Some((base, suffix)) = suffix(model) else {
            return Selection {
                model: Some(model),
                ..Selection::default()
            };
        };
        let (id, effort) = match self.resolve(model) {
            Some((key, level)) => (key, level),
            // Bare and fuzzy legacy selectors predate the catalog-facing settings UI.
            None => ThinkingLevel::parse(suffix)
                .map_or((model, None), |level| (base, Some(level.name()))),
        };
        Selection {
            model: Some(id),
            effort: effort.filter(|level| *level != "inherit"),
            exact: false,
        }
    }

    /// Decode a legacy selector once, before persisting its model and effort independently.
    fn legacy_setting(&self, raw: &str) -> RoleModel {
        let raw = js_trim(raw);
        if raw.is_empty() {
            return RoleModel::default();
        }
        let selected = self.decode(raw);
        RoleModel {
            model: selected.model.map(str::to_owned),
            effort: selected.effort.map(str::to_owned),
        }
    }

    async fn load(env: &Env) -> Result<Self, Error> {
        catalog::load_picker_catalog(env)
            .await
            .map(|efforts| Self {
                efforts,
                loaded: true,
            })
            .map_err(|e| Error::refused(e.to_string()))
    }

    pub(crate) async fn for_previews<'a>(
        env: &Env,
        mut launches: impl Iterator<Item = &'a RoleLaunch>,
    ) -> Self {
        if !launches.any(RoleLaunch::needs_catalog) {
            return Self::default();
        }
        Self::for_legacy_launch(env).await
    }

    async fn for_legacy_launch(env: &Env) -> Self {
        match Self::load(env).await {
            Ok(catalog) => catalog,
            Err(e) => {
                tracing::debug!(error = %e, "could not read role model catalog");
                Self::default()
            }
        }
    }

    pub(crate) async fn for_write(env: &Env, launch: &RoleLaunch) -> Result<Self, Error> {
        if launch.setting().model.is_none() && launch.setting().effort.is_none() {
            return Ok(Self::for_previews(env, std::iter::once(launch)).await);
        }
        Self::load(env).await
    }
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

    fn catalog() -> RoleCatalog {
        RoleCatalog {
            efforts: [
                ("p/main", &["medium", "super-fast", "high"][..]),
                ("p/light", &["medium"][..]),
                ("p/none", &[][..]),
                ("p/main:high", &["super-fast"][..]),
            ]
            .into_iter()
            .map(|(key, levels)| {
                (
                    key.to_owned(),
                    levels.iter().copied().map(str::to_owned).collect(),
                )
            })
            .collect(),
            loaded: true,
        }
    }

    fn set(db: &Db, role: Profile, model: Option<&str>, effort: Option<&str>) {
        let setting =
            RoleModel::from_fields(model.map(str::to_owned), effort.map(str::to_owned)).unwrap();
        write_role_model(db, KEY, role, &setting, 2.0).unwrap();
    }

    fn starts_on(db: &Db, role: Profile, catalog: &RoleCatalog) -> Option<String> {
        RoleLaunch::read(db, KEY, role)
            .unwrap()
            .choice(catalog)
            .unwrap()
            .map(|choice| choice.label())
    }

    #[test]
    fn a_saved_effort_round_trips_and_launches_exactly_on_a_literal_colon_model() {
        let db = workspace(Some("p/main:medium"));
        let catalog = catalog();
        let launch = RoleLaunch::read(&db, KEY, Profile::Worker)
            .unwrap()
            .with_exact_setting(
                RoleModel::from_fields(Some(" p/main:high ".into()), Some("super-fast".into()))
                    .unwrap(),
            );
        launch.save(&db, KEY, &catalog, 2.0).unwrap();

        let stored = read_role_model(&db, KEY, Profile::Worker).unwrap();
        assert_eq!(stored.model.as_deref(), Some("p/main:high"));
        assert_eq!(stored.effort.as_deref(), Some("super-fast"));
        let choice = RoleLaunch::read(&db, KEY, Profile::Worker)
            .unwrap()
            .choice(&catalog)
            .unwrap()
            .unwrap();
        assert_eq!(choice.model, "p/main:high");
        assert_eq!(choice.thinking.as_deref(), Some("super-fast"));
    }

    #[test]
    fn a_role_only_inherits_compatible_effort_without_rewriting_an_explicit_old_one() {
        let db = workspace(Some("p/main:medium"));
        let catalog = catalog();
        assert_eq!(
            starts_on(&db, Profile::Worker, &catalog).as_deref(),
            Some("p/main:medium")
        );
        set(&db, Profile::Documentalist, Some("p/light"), None);
        set(&db, Profile::Orchestrator, Some("p/none"), None);
        assert_eq!(
            starts_on(&db, Profile::Documentalist, &catalog).as_deref(),
            Some("p/light:medium")
        );
        assert_eq!(
            starts_on(&db, Profile::Orchestrator, &catalog).as_deref(),
            Some("p/none")
        );

        set(&db, Profile::Worker, None, Some("super-fast"));
        set(&db, Profile::Lead, Some("p/light"), Some("medium"));
        let launch = RoleLaunch::read(&db, KEY, Profile::Worker).unwrap();
        assert!(launch.choice(&catalog).unwrap_err().is_refusal());
        assert_eq!(launch.setting().effort.as_deref(), Some("super-fast"));
    }

    #[test]
    fn a_write_rejects_an_unsupported_effort_even_when_its_model_is_inherited() {
        let db = workspace(Some("p/light"));
        let catalog = catalog();
        let validate = |model: Option<&str>, effort: Option<&str>| {
            let setting =
                RoleModel::from_fields(model.map(str::to_owned), effort.map(str::to_owned))?;
            RoleLaunch::read(&db, KEY, Profile::Worker)?
                .with_exact_setting(setting)
                .check(&catalog)
        };
        for model in [None, Some("p/light"), Some("p/none")] {
            assert!(
                validate(model, Some("super-fast"))
                    .unwrap_err()
                    .is_refusal()
            );
        }
        assert!(validate(None, Some("medium")).is_ok());
        assert!(
            validate(Some("p/main:medium"), None)
                .unwrap_err()
                .is_refusal()
        );
        assert!(validate(Some("p/stale"), None).unwrap_err().is_refusal());
        assert!(validate(Some("p/main"), Some("high")).is_ok());
    }

    #[test]
    fn a_legacy_main_selector_resolves_literal_first_then_uses_recorded_parts() {
        let mut catalog = catalog();
        let db = workspace(None);
        let literal = catalog.legacy_setting("p/main:high");
        write_role_model(&db, KEY, Profile::Lead, &literal, 2.0).unwrap();
        assert_eq!(
            starts_on(&db, Profile::Orchestrator, &catalog).as_deref(),
            Some("p/main:high")
        );
        set(&db, Profile::Worker, None, Some("super-fast"));
        assert_eq!(
            starts_on(&db, Profile::Worker, &catalog).as_deref(),
            Some("p/main:high:super-fast")
        );
        catalog.efforts.remove("p/main:high");
        let launch = RoleLaunch::read(&db, KEY, Profile::Worker).unwrap();
        assert!(launch.choice(&catalog).unwrap_err().is_refusal());
        assert_eq!(
            read_role_model(&db, KEY, Profile::Lead)
                .unwrap()
                .model
                .as_deref(),
            Some("p/main:high")
        );

        let db = workspace(None);
        db.conn()
            .execute(
                "UPDATE sessions SET model='p/main:super-fast' WHERE workspace=? AND main=1",
                [KEY],
            )
            .unwrap();
        assert_eq!(
            starts_on(&db, Profile::Lead, &catalog).as_deref(),
            Some("p/main:super-fast")
        );
        set(&db, Profile::Lead, None, Some("medium"));
        assert_eq!(
            starts_on(&db, Profile::Lead, &catalog).as_deref(),
            Some("p/main:medium")
        );
    }

    #[tokio::test]
    async fn a_launch_checks_the_saved_effort_without_rewriting_its_model_or_effort() {
        let db = workspace(Some("p/main"));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("catalog.json");
        std::fs::write(
            &path,
            serde_json::json!({ "efforts": { "p/main": ["high"], "p/main:high": [] } }).to_string(),
        )
        .unwrap();
        let env = Env::empty().with(catalog::CATALOG_ENV, path.to_str().unwrap());

        set(&db, Profile::Worker, None, Some("slow"));
        let launch = RoleLaunch::read(&db, KEY, Profile::Worker).unwrap();
        let refused = launch.launch_with_provenance(&env).await.unwrap_err();
        assert!(refused.message().contains("does not support"), "{refused}");
        assert_eq!(
            read_role_model(&db, KEY, Profile::Worker)
                .unwrap()
                .effort
                .as_deref(),
            Some("slow")
        );

        set(&db, Profile::Worker, None, Some("high"));
        let launch = RoleLaunch::read(&db, KEY, Profile::Worker).unwrap();
        let (choice, exact) = launch.launch_with_provenance(&env).await.unwrap();
        let choice = choice.unwrap();
        assert!(exact);
        assert_eq!(choice.model, "p/main", "not the literal p/main:high");
        assert_eq!(choice.thinking.as_deref(), Some("high"));
    }

    #[tokio::test]
    async fn inherited_bare_models_keep_legacy_selection_but_exact_literals_require_a_match() {
        let db = workspace(None);
        let fixture = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(fixture.path(), r#"{"efforts":{"p/main":["high"]}}"#).unwrap();
        let env = Env::empty().with(catalog::CATALOG_ENV, fixture.path().to_str().unwrap());
        crate::store::sessions::set_model(&db, KEY, "Lead", Some("main")).unwrap();
        let launch = RoleLaunch::read(&db, KEY, Profile::Worker).unwrap();
        let (choice, exact) = launch.launch_with_provenance(&env).await.unwrap();
        assert!(!exact);
        assert_eq!(choice.unwrap().model, "main");

        crate::store::sessions::write_model(&db, KEY, "Lead", Some("p/main:high"), None).unwrap();
        let launch = RoleLaunch::read(&db, KEY, Profile::Worker).unwrap();
        let refusal = launch.launch_with_provenance(&env).await.unwrap_err();
        assert!(refusal.message().contains("p/main:high"), "{refusal}");
    }

    #[test]
    fn a_live_exact_lead_id_with_no_effort_is_not_a_legacy_selector() {
        let db = workspace(None);
        let id = "openrouter/other/model:high";
        crate::store::sessions::write_model(&db, KEY, "Lead", Some(id), None).unwrap();
        let mut available = catalog();
        available
            .efforts
            .insert(id.to_owned(), vec!["super-fast".to_owned()]);
        let choice = |catalog: &RoleCatalog| {
            RoleLaunch::read(&db, KEY, Profile::Worker)
                .unwrap()
                .choice(catalog)
                .unwrap()
                .unwrap()
        };
        let inherited = choice(&available);
        assert_eq!(inherited.model, id);
        assert_eq!(inherited.thinking, None);

        crate::store::sessions::write_model(&db, KEY, "Lead", Some(id), Some("super-fast"))
            .unwrap();
        assert_eq!(choice(&available).thinking.as_deref(), Some("super-fast"));

        let no_catalog = RoleCatalog::default();
        let unavailable = RoleLaunch::read(&db, KEY, Profile::Worker)
            .unwrap()
            .choice(&no_catalog)
            .unwrap_err();
        assert!(unavailable.is_refusal(), "{unavailable}");

        crate::store::sessions::set_model(&db, KEY, "Lead", Some(id)).unwrap();
        let legacy = choice(&no_catalog);
        assert_eq!(legacy.model, "openrouter/other/model");
        assert_eq!(legacy.thinking.as_deref(), Some("high"));
    }

    #[tokio::test]
    async fn migrated_bare_effort_is_resolved_for_lead_and_inheriting_workers_or_refused() {
        // The pre-split `main:high` in a workspace or role becomes these two columns.
        let db = workspace(None);
        db.conn()
            .execute(
                "INSERT INTO role_models (workspace, role, model, effort, set_ts)
                 VALUES (?, 'lead', 'main', 'high', 2.0)",
                [KEY],
            )
            .unwrap();
        let fixture = tempfile::NamedTempFile::new().unwrap();
        let env = Env::empty().with(catalog::CATALOG_ENV, fixture.path().to_str().unwrap());
        std::fs::write(fixture.path(), r#"{"efforts":{"p/main":["high"]}}"#).unwrap();
        for role in [Profile::Lead, Profile::Worker] {
            let launch = RoleLaunch::read(&db, KEY, role).unwrap();
            let (choice, exact) = launch.launch_with_provenance(&env).await.unwrap();
            let choice = choice.unwrap();
            assert!(exact);
            assert_eq!(choice.model, "p/main");
            assert_eq!(choice.thinking.as_deref(), Some("high"));
        }

        // Even when only one provider supports the requested effort, the bare ID is ambiguous.
        std::fs::write(
            fixture.path(),
            r#"{"efforts":{"p/main":["high"],"q/main":[]}}"#,
        )
        .unwrap();
        let lead = RoleLaunch::read(&db, KEY, Profile::Lead).unwrap();
        let preview = RoleCatalog::for_previews(&env, std::iter::once(&lead)).await;
        for role in [Profile::Lead, Profile::Worker] {
            let launch = RoleLaunch::read(&db, KEY, role).unwrap();
            let error = launch.launch_with_provenance(&env).await.unwrap_err();
            assert!(error.message().contains("ambiguous"), "{error}");
            let error = launch.choice(&preview).unwrap_err();
            assert!(error.message().contains("ambiguous"), "{error}");
        }

        let legacy = workspace(Some("not-in-catalog"));
        let launch = RoleLaunch::read(&legacy, KEY, Profile::Worker).unwrap();
        let (choice, exact) = launch.launch_with_provenance(&env).await.unwrap();
        assert!(!exact);
        assert_eq!(choice.unwrap().model, "not-in-catalog");
    }

    #[tokio::test]
    async fn a_picked_role_model_without_effort_must_remain_exact_on_every_launch() {
        let db = workspace(None);
        let fixture = tempfile::NamedTempFile::new().unwrap();
        let env = Env::empty().with(catalog::CATALOG_ENV, fixture.path().to_str().unwrap());
        std::fs::write(
            fixture.path(),
            r#"{"efforts":{"p/main":[],"p/main:high":[]}}"#,
        )
        .unwrap();
        let picked = RoleLaunch::read(&db, KEY, Profile::Worker)
            .unwrap()
            .with_exact_setting(RoleModel::from_fields(Some("p/main:high".into()), None).unwrap());
        let available = RoleCatalog::for_write(&env, &picked).await.unwrap();
        picked.save(&db, KEY, &available, 2.0).unwrap();
        let worker = RoleLaunch::read(&db, KEY, Profile::Worker).unwrap();
        let (choice, exact) = worker.launch_with_provenance(&env).await.unwrap();
        let choice = choice.unwrap();
        assert!(exact);
        assert_eq!(choice.model, "p/main:high");
        assert_eq!(choice.thinking, None);

        for contents in [r#"{"efforts":{"p/main":["high"]}}"#, "malformed"] {
            std::fs::write(fixture.path(), contents).unwrap();
            assert!(
                worker
                    .launch_with_provenance(&env)
                    .await
                    .unwrap_err()
                    .is_refusal()
            );
            let preview = RoleCatalog::for_previews(&env, std::iter::once(&worker)).await;
            let refusal = worker.choice(&preview).unwrap_err();
            assert!(refusal.message().contains("p/main:high"), "{refusal}");
        }
    }

    #[test]
    fn no_model_anywhere_runs_the_agent_s_default() {
        let db = workspace(None);
        assert_eq!(starts_on(&db, Profile::Worker, &catalog()), None);
    }
}
