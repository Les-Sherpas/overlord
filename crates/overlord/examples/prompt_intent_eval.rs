//! Export the real shipped role stack and MCP catalogue to the prompt-intent eval. No daemon or production state.

use std::process::ExitCode;

use overlord::cli::tools::{for_role, tools};
use overlord::profile::{Profile, Role};
use overlord::store::stored::store_value;
use overlord::store::workspaces::{WorkspaceFields, init_workspace};
use overlord::swarm::brief::PromptFields;
use overlord::swarm::launch::{render_brief, render_session_prompt};
use overlord::vocab::{USER_NAME_SETTING, vocabulary};
use overlord_core::{Env, Error};
use serde_json::{Map, Value, json};

fn surface() -> Result<Value, Error> {
    const KEY: &str = "/work/field-notes";
    const MAIN: &str = "Quill";
    const LABEL: &str = "field-notes";
    let db = overlord_db::testdb();
    init_workspace(&db, KEY, MAIN, 0.0, &WorkspaceFields::default())?;
    store_value(&db, KEY, USER_NAME_SETTING, "Morgan", 0.0)?;
    let vocab = vocabulary(&db, KEY)?;
    let catalogue = tools(&Env::default())?;
    let mut surfaces = Map::new();
    for (profile, name) in [
        (Profile::Lead, MAIN),
        (Profile::Worker, "Reed"),
        (Profile::Orchestrator, "Lark"),
    ] {
        let main = profile == Profile::Lead;
        let role = Role::of(Some((profile, main)));
        let fields = PromptFields {
            key: KEY,
            name,
            main: MAIN,
            workspace_label: Some(LABEL),
            vocab: &vocab,
            profile,
        };
        let brief = render_brief(&db, KEY, profile, &fields)?;
        let prompt = render_session_prompt(&db, KEY, name, main, Some(profile), Some(&brief))?;
        surfaces.insert(
            profile.name().to_owned(),
            json!({
                "prompt": prompt,
                "instructions": role.instructions(),
                "tools": for_role(catalogue, role, false).map(overlord::cli::tools::Tool::listed).collect::<Vec<_>>(),
            }),
        );
    }
    Ok(Value::Object(surfaces))
}

fn main() -> ExitCode {
    match surface() {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("prompt_intent_eval: {error}");
            ExitCode::FAILURE
        }
    }
}
