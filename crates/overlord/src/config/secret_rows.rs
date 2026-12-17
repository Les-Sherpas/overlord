//! `config get`'s Secrets section: the key row, then one row per stored or referenced
//! secret. A row says everything known about a value and never the value; its argv never hold one either.

use std::collections::BTreeSet;

use overlord_core::{Env, Error};
use overlord_db::Db;

use super::row::{Applies, Control, KeyInfo, NAME, SCOPE, Sealed, Section, Setting};
use crate::secrets::inventory::{KeyStanding, KeyState, SecretInfo, inventory};

/// The key row's note. Its path is the row's value, shown on its own: the note stays one sentence.
fn key_note(key: &KeyState) -> &'static str {
    match key.state {
        KeyStanding::Ok => "Opens the stored secrets.",
        KeyStanding::Mismatch => {
            "This key does not open the stored secrets, or the backup recipient is another key's: what is sealed to another key can't be read until the right key is back."
        }
        KeyStanding::Missing if key.recipient.is_empty() => {
            "No key file at this path and no backup recipient, so no secret can be stored or read: create the key pair here with `age-keygen -o`, or set backup.recipient."
        }
        KeyStanding::Missing => {
            "No key file at this path, so no secret can be read. New secrets can still be stored and wait for the key."
        }
        // `age-keygen -o` refuses an existing file, so the identity is appended.
        KeyStanding::Empty if key.recipient.is_empty() => {
            "This file holds no age identity and no backup recipient is set, so no secret can be stored or read: append a key pair to it with `age-keygen >>`, or set backup.recipient."
        }
        KeyStanding::Empty => {
            "This file holds no age identity, so no secret can be read: append the key the secrets were sealed to, or point backup.identity at the file that holds it."
        }
    }
}

/// A secret row's note: who reads it, or that it is not set.
fn note_of(s: &SecretInfo, refs: bool) -> String {
    if !s.stored {
        return "Not set.".to_owned();
    }
    let mut seen = BTreeSet::new();
    let users: Vec<&str> = s
        .used_by
        .iter()
        .map(|u| u.consumer.as_str())
        .filter(|c| seen.insert(*c))
        .collect();
    if !users.is_empty() {
        return format!("Read by {}.", users.join(", "));
    }
    if refs {
        "Nothing reads it.".to_owned()
    } else {
        "Which MCP servers read it is unknown.".to_owned()
    }
}

fn words(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|w| (*w).to_owned()).collect()
}

/// The key row and one row per secret. Where the key itself cannot be located (a malformed overlordd.json names it),
/// the section is one unreadable key row saying why, and every other section of `config get` still reads.
pub fn secret_rows(db: &Db, env: &Env) -> Result<Vec<Setting>, Error> {
    let inv = match inventory(db, env) {
        Ok(inv) => inv,
        Err(e @ Error::Refused { .. }) => {
            return Ok(vec![Setting {
                note: format!("The key's location can't be read: {}", e.message()),
                source: "unreadable".to_owned(),
                ..Setting::new(
                    "secret.key",
                    Section::Security,
                    "Key",
                    Applies::Live,
                    Control::text(),
                )
            }]);
        }
        Err(e) => return Err(e),
    };
    let key = &inv.key;
    let mut rows = vec![Setting {
        key: Some(KeyInfo {
            add: words(&["secret", "set", "--scope", SCOPE, NAME]),
            path: key.path.clone(),
            recipient: key.recipient.clone(),
            state: key.state,
        }),
        note: key_note(key).to_owned(),
        source: key.path.clone(),
        value: Some(key.path.clone()),
        ..Setting::new(
            "secret.key",
            Section::Security,
            "Key",
            Applies::Live,
            Control::Action {
                label: "Add a secret…".to_owned(),
            },
        )
    }];
    for s in &inv.secrets {
        let scope = s.scope.name();
        let scoped = ["--scope", scope, s.name.as_str()];
        let argv = |head: &[&str], tail: &[&str]| -> Vec<String> {
            words(&[head, &scoped[..], tail].concat())
        };
        let applies = if s.used_by.iter().any(|u| u.applies == Applies::Restart) {
            Applies::Restart
        } else {
            Applies::Live
        };
        rows.push(Setting {
            history: Some(argv(&["secret", "history"], &["--json"])),
            note: note_of(s, inv.refs),
            remove: s.stored.then(|| argv(&["secret", "rm"], &[])),
            sealed: Some(Sealed {
                hint: s.hint.clone(),
                last_read_ts: s.last_read_ts.map(epoch_seconds),
                refs: inv.refs,
                rotated_by: s.rotated_by.clone(),
                rotated_ts: s.rotated_ts.map(epoch_seconds),
                scope: s.scope,
                scope_wide: s.scope_wide.clone(),
                set_ts: s.set_ts.map(epoch_seconds),
                stored: s.stored,
                used_by: s.used_by.clone(),
            }),
            secret: true,
            source: if s.stored {
                "state.db secrets".to_owned()
            } else {
                "not stored".to_owned()
            },
            stdin_set: Some(argv(&["secret", "set"], &[])),
            value: None,
            ..Setting::new(
                &format!("secret.{scope}.{}", s.name),
                Section::Security,
                &s.name,
                applies,
                Control::Secret,
            )
        });
    }
    Ok(rows)
}

/// An epoch timestamp in seconds as the integer it is; Vigie's rows, which may carry fractions, keep theirs.
fn epoch_seconds(ts: i64) -> crate::usage::status::Num {
    crate::usage::status::Num(serde_json::Number::from(ts))
}
