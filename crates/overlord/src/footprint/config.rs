//! The model that ranks commands: the workspace setting `footprint.model`, else a cheap
//! built-in one, called once per batch ([`crate::model::OneShot`]).

use overlord_core::Error;
use overlord_core::json::js_trim;
use overlord_db::Db;

pub use crate::config::stored::{FOOTPRINT_DEFAULT, FOOTPRINT_MODEL};
use crate::store::stored::{ModelValue, model_value_of};

/// The model the analyses of the workspace at `key` run on.
pub(super) fn footprint_model(db: &Db, key: &str) -> Result<ModelValue, Error> {
    if let Some(mut stored) = model_value_of(db, key, FOOTPRINT_MODEL)? {
        let model = js_trim(&stored.value);
        if !model.is_empty() {
            if model.len() != stored.value.len() {
                stored.value = model.to_owned();
            }
            return Ok(stored);
        }
    }
    Ok(ModelValue {
        value: FOOTPRINT_DEFAULT.to_owned(),
        choice: None,
    })
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_db::testdb;
    use overlord_testkit::World;

    use super::{FOOTPRINT_DEFAULT, FOOTPRINT_MODEL, footprint_model};
    use crate::config::row::Control;
    use crate::config::settings::{Writer, set_setting, settings};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/test/workspace";
    const T0: f64 = 1_800_000_000.0;

    fn workspace() -> overlord_db::Db {
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                pane: Some("p0"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        // The workspace's own model is not the ranking model's default.
        db.conn()
            .execute(
                "INSERT INTO role_models (workspace, role, model, set_ts) VALUES (?, 'lead', 'mimic/claude-opus-5-5', 0)",
                [KEY],
            )
            .unwrap();
        db
    }

    #[test]
    fn is_the_built_in_default_until_set_and_the_set_model_after() {
        let (world, db) = (World::new(), workspace());
        let set = |value: &str| {
            set_setting(
                &db,
                &world.env,
                KEY,
                FOOTPRINT_MODEL,
                value,
                T0,
                &Writer::default(),
            )
        };
        assert_eq!(footprint_model(&db, KEY).unwrap().value, FOOTPRINT_DEFAULT);
        set("openrouter/google/gemini-flash").unwrap();
        assert_eq!(
            footprint_model(&db, KEY).unwrap().value,
            "openrouter/google/gemini-flash"
        );
        // A custom provider from the agent's models.yml is a model like any other.
        set("mimic/auto").unwrap();
        assert_eq!(footprint_model(&db, KEY).unwrap().value, "mimic/auto");
        set("").unwrap();
        assert_eq!(footprint_model(&db, KEY).unwrap().value, FOOTPRINT_DEFAULT);
    }

    #[test]
    fn is_a_model_row_the_main_s_page_writes_directly() {
        let (world, db) = (World::new(), workspace());
        let rows = settings(&db, &world.env, KEY).unwrap();
        let row = rows.iter().find(|s| s.id == FOOTPRINT_MODEL).unwrap();
        assert_eq!(
            row.control,
            Control::Model {
                off: None,
                enforce: None,
            }
        );
        assert!(row.direct);
        assert_eq!(row.value.as_deref(), Some(FOOTPRINT_DEFAULT));
    }
}
