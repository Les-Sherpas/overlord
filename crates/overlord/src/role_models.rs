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
    Ok(row.map(|(model, effort)| RoleModel { model, effort }))
}

/// `role`'s setting in `key`: its row, else the main session's (`RoleModel::default`).
pub fn read_role_model(db: &Db, key: &str, role: Profile) -> Result<RoleModel, Error> {
    Ok(stored(db, key, role)?.unwrap_or_default())
}

/// Store a setting whose model and effort have been checked before the write.
pub(crate) fn write_role_model(
    db: &Db,
    key: &str,
    role: Profile,
    setting: &RoleModel,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO role_models (workspace, role, model, effort, set_ts) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(workspace, role) DO UPDATE SET model=excluded.model, effort=excluded.effort, set_ts=excluded.set_ts",
        rusqlite::params![key, role.name(), setting.model, setting.effort, now],
    )?;
    Ok(())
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
}

impl<'a> From<&'a RoleModel> for Selection<'a> {
    fn from(setting: &'a RoleModel) -> Self {
        Self {
            model: setting.model.as_deref(),
            effort: setting.effort.as_deref(),
        }
    }
}

impl Selection<'_> {
    fn follow(self, source: Self, catalog: &RoleCatalog) -> Self {
        let model = self.model.or(source.model);
        let effort = self.effort.or_else(|| {
            let level = source.effort?;
            let model = model?;
            match catalog.efforts_for(model) {
                Some(efforts) => efforts.iter().any(|e| e == level).then_some(level),
                // A legacy selector still runs on its original model without catalog discovery. Never transfer its
                // effort to a different model without affirmative support.
                None if catalog.efforts.is_empty() => {
                    (Some(model) == source.model).then_some(level)
                }
                None => None,
            }
        });
        Self { model, effort }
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
    setting: RoleModel,
    lead: RoleModel,
    recorded: Option<(SessionModel, bool)>,
}

impl RoleLaunch {
    pub(crate) fn read(db: &Db, key: &str, role: Profile) -> Result<Self, Error> {
        Ok(Self {
            role,
            setting: read_role_model(db, key, role)?,
            lead: if role == Profile::Lead {
                RoleModel::default()
            } else {
                read_role_model(db, key, Profile::Lead)?
            },
            recorded: main_model(db, key)?.filter(|(choice, _)| !choice.model.is_empty()),
        })
    }

    pub(crate) fn with_setting(mut self, setting: RoleModel) -> Self {
        self.setting = setting;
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
        let launch = Self::read(db, key, self.role)?.with_setting(self.setting);
        launch.check(catalog)?;
        write_role_model(db, key, launch.role, &launch.setting, now)?;
        Ok(launch)
    }

    fn lead(&self) -> Selection<'_> {
        Selection::from(if self.role == Profile::Lead {
            &self.setting
        } else {
            &self.lead
        })
    }

    fn recorded<'a>(&'a self, catalog: &'a RoleCatalog) -> Selection<'a> {
        match self.recorded.as_ref() {
            Some((choice, true)) => Selection {
                model: Some(&choice.model),
                effort: choice.thinking.as_deref(),
            },
            Some((legacy, false)) => catalog.decode(&legacy.model),
            None => Selection::default(),
        }
    }

    pub(crate) fn setting(&self) -> &RoleModel {
        &self.setting
    }

    fn needs_catalog(&self) -> bool {
        let lead = self.lead();
        self.setting.effort.is_some()
            || self.setting.model.as_deref().and_then(suffix).is_some()
            || lead.effort.is_some()
            || lead.model.and_then(suffix).is_some()
            || ((lead.model.is_none() || lead.effort.is_none())
                && self.recorded.as_ref().is_some_and(|(choice, _)| {
                    choice.thinking.is_some() || suffix(&choice.model).is_some()
                }))
    }

    /// Check the submitted exact pair, including a model followed from the main session. No stored values are changed.
    fn check(&self, catalog: &RoleCatalog) -> Result<(), Error> {
        let explicit = self.setting.model.as_deref();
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
        if let Some(effort) = self.setting.effort.as_deref() {
            let model = explicit
                .or_else(|| self.lead().model)
                .or_else(|| self.recorded(catalog).model)
                .ok_or_else(|| {
                    Error::refused(
                        "choose a model before setting its effort; the main session has no recorded model",
                    )
                })?;
            catalog.check_effort(model, effort)?;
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
            Selection::from(&self.setting).follow(lead, catalog)
        }
    }

    fn configured_model(&self) -> Option<&str> {
        self.setting.model.as_deref().or(self.lead().model)
    }

    /// Resolve a preview without claiming a stale configured pair will launch.
    pub(crate) fn choice(&self, catalog: &RoleCatalog) -> Result<Option<SessionModel>, Error> {
        let current = self.checked_launch(catalog)?;
        if let Some(model) = self.configured_model()
            && model.contains('/')
            && catalog.loaded
            && catalog.efforts_for(model).is_none()
        {
            return Err(Error::refused(format!(
                "saved model {} is no longer in OMP's picker",
                repr(model)
            )));
        }
        Ok(current.into_choice())
    }

    async fn launch_catalog(&self, env: &Env, prove_choice: bool) -> Result<RoleCatalog, Error> {
        if self.setting.effort.is_some() || (prove_choice && self.inherited_exact().is_some()) {
            RoleCatalog::load(env).await
        } else if self.needs_catalog()
            || (prove_choice
                && self
                    .configured_model()
                    .is_some_and(|model| model.contains('/')))
        {
            Ok(RoleCatalog::for_legacy_launch(env).await)
        } else {
            Ok(RoleCatalog::default())
        }
    }

    fn inherited_exact(&self) -> Option<&SessionModel> {
        match (self.configured_model(), self.recorded.as_ref()) {
            (None, Some((choice, true))) => Some(choice),
            _ => None,
        }
    }

    /// Resolve a fresh launch's model and effort separately. None leaves the model to OMP.
    pub(crate) async fn launch(&self, env: &Env) -> Result<Option<SessionModel>, Error> {
        let catalog = self.launch_catalog(env, false).await?;
        Ok(self.checked_launch(&catalog)?.into_choice())
    }

    /// Prove the launch's final pair when possible; a legacy selector without a catalog match stays legacy.
    pub(crate) async fn launch_with_provenance(
        &self,
        env: &Env,
    ) -> Result<(Option<SessionModel>, bool), Error> {
        let catalog = self.launch_catalog(env, true).await?;
        if let Some(recorded) = self.inherited_exact() {
            if catalog.efforts_for(&recorded.model).is_none() {
                return Err(Error::refused(format!(
                    "saved model {} is no longer in OMP's picker",
                    repr(&recorded.model)
                )));
            }
            if self.setting.effort.is_none()
                && self.lead().effort.is_none()
                && let Some(effort) = &recorded.thinking
            {
                catalog.check_effort(&recorded.model, effort)?;
            }
        }
        let current = self.checked_launch(&catalog)?;
        let exact = current.model.is_some_and(|model| {
            model.contains('/')
                && catalog.efforts_for(model).is_some_and(|levels| {
                    current
                        .effort
                        .is_none_or(|effort| levels.iter().any(|e| e == effort))
                })
        });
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
        let current = self.effective(catalog);
        if let Some(model) = current.model
            && suffix(model).is_some()
            && !catalog.efforts.contains_key(model)
            && let Some((_, Some(_))) = catalog.resolve(model)
        {
            return Err(Error::refused(format!(
                "saved model {} is no longer a literal catalog id",
                repr(model)
            )));
        }
        if let Some(effort) = self.setting.effort.as_deref() {
            let model = current.model.ok_or_else(|| {
                Error::refused(format!(
                    "{} has effort {} but no model to use it on",
                    self.role,
                    repr(effort)
                ))
            })?;
            catalog.check_effort(model, effort)?;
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
    fn resolve<'a, 's>(&'a self, model: &'s str) -> Option<(&'a str, Option<&'s str>)> {
        if self.efforts.is_empty() {
            return None;
        }
        if !model.contains('/') {
            let mut keys = self
                .efforts
                .keys()
                .filter(|key| key.split_once('/').is_some_and(|(_, id)| id == model));
            let key = keys.next()?;
            return keys.next().is_none().then_some((key.as_str(), None));
        }
        resolve_key(
            self.efforts
                .iter()
                .map(|(key, levels)| (key.as_str(), levels.as_slice())),
            model,
        )
        .ok()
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
                effort: None,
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
        }
    }

    /// Decode a legacy selector once, before persisting its model and effort independently. A later catalog removal
    /// must never reinterpret a selected literal id as an effort suffix.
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
        if !launches.any(|launch| {
            launch.needs_catalog()
                || launch
                    .configured_model()
                    .is_some_and(|model| model.contains('/'))
        }) {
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
        if launch.setting.model.is_none() && launch.setting.effort.is_none() {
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
            .with_setting(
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
                .with_setting(setting)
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
        let refused = launch.launch(&env).await.unwrap_err();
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
        let no_catalog = RoleCatalog::default();
        let choice = |catalog: &RoleCatalog| {
            RoleLaunch::read(&db, KEY, Profile::Worker)
                .unwrap()
                .choice(catalog)
                .unwrap()
                .unwrap()
        };
        let inherited = choice(&no_catalog);
        assert_eq!(inherited.model, id);
        assert_eq!(inherited.thinking, None);

        crate::store::sessions::write_model(&db, KEY, "Lead", Some(id), Some("super-fast"))
            .unwrap();
        assert_eq!(choice(&no_catalog).thinking.as_deref(), Some("super-fast"));

        crate::store::sessions::set_model(&db, KEY, "Lead", Some(id)).unwrap();
        let legacy = choice(&no_catalog);
        assert_eq!(legacy.model, "openrouter/other/model");
        assert_eq!(legacy.thinking.as_deref(), Some("high"));
    }

    #[test]
    fn no_model_anywhere_runs_the_agent_s_default() {
        let db = workspace(None);
        assert_eq!(starts_on(&db, Profile::Worker, &catalog()), None);
    }
}
