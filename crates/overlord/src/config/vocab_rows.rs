//! The settings page's Vocabulary section and the `config set` writers of its terms.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_core::json::{js_trim, repr};
use overlord_db::Db;

use super::panel::PanelLanguage;
use super::row::{Applies, Control, Section, Setting, config_set, config_unset};
use crate::store::stored::{forget_value, store_value};
use crate::store::workspaces::assert_workspace;
use crate::vocab::{TermId, VOCAB_PREFIX, Vocabulary, vocab_overrides};

/// A term is a word or a short phrase: room for `bogged down on`, not for a sentence.
const TERM_MAX: usize = 40;

/// The Vocabulary section: one row per term, its effective words in the panel's `language` and their source.
pub fn vocab_rows(db: &Db, key: &str, language: PanelLanguage) -> Result<Vec<Setting>, Error> {
    let own = vocab_overrides(db, key)?;
    let v = Vocabulary::in_language(&own, language);
    let base = Vocabulary::in_language(&BTreeMap::new(), language);
    Ok(TermId::ALL
        .iter()
        .map(|&term| {
            let id = format!("{VOCAB_PREFIX}{}", term.id());
            Setting {
                default: Some(base.term(term).text()),
                note: "one, or one|many; empty goes back to the default".to_owned(),
                set: Some(config_set(key, &id)),
                source: if own.contains_key(&term) {
                    "settings table".to_owned()
                } else {
                    "default".to_owned()
                },
                unset: Some(config_unset(key, &id)),
                value: Some(v.term(term).text()),
                ..Setting::new(
                    &id,
                    Section::Vocabulary,
                    term.id(),
                    Applies::Live,
                    Control::text(),
                )
            }
        })
        .collect())
}

/// `vocab.<id>` as typed, refused when it is no term: empty, too long, more than one `|`, a blank plural, or a brace
/// or backtick, which a brief template would read as its own syntax.
fn check_term(id: &str, value: &str) -> Result<String, Error> {
    let text = js_trim(value);
    let parts: Vec<&str> = text.split('|').map(js_trim).collect();
    if text.contains(['\n', '\r', '\t', '{', '}', '`'])
        || text.encode_utf16().count() > TERM_MAX
        || parts.len() > 2
        || parts.iter().any(|p| p.is_empty())
    {
        return Err(Error::refused(format!(
            "{id} takes one or one|many, at most {TERM_MAX} characters on one line, no braces or backticks; not {}",
            repr(value)
        )));
    }
    Ok(parts.join("|"))
}

/// The term a `vocab.<id>` setting id names; none for any other id, a dropped term's included.
pub fn vocab_term(id: &str) -> Option<TermId> {
    TermId::parse(id.strip_prefix(VOCAB_PREFIX)?)
}

/// `config set` on `vocab.<term>`: the checked words, or empty to drop the stored row.
pub fn write_vocab(db: &Db, key: &str, id: &str, value: &str, now: f64) -> Result<(), Error> {
    assert_workspace(db, key)?;
    if js_trim(value).is_empty() {
        return forget_value(db, key, id);
    }
    store_value(db, key, id, &check_term(id, value)?, now)
}
