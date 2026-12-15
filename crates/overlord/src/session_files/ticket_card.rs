//! The one rule for a ticket card, as the transcript mapping (`session_files::transcript`) reads it: a `ticket_card`
//! call is drawn as a card only when the rule accepts its arguments. The tool and the web client hold their own copies,
//! kept in step by `overlord-core/tests/fixtures/lead-rules.json`.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};
use utoipa::ToSchema;

use overlord_core::json::stringify;

pub const TICKET_CARD: &str = "ticket_card";

/// What the main session reports: a pull request ready, merged or live, or merged tickets waiting for an upgrade.
const CARD_KINDS: [&str; 4] = ["ready", "merged", "live", "upgrade"];

/// What a card reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum CardKind {
    Ready,
    Merged,
    Live,
    Upgrade,
}

impl CardKind {
    pub const ALL: [CardKind; 4] = [
        CardKind::Ready,
        CardKind::Merged,
        CardKind::Live,
        CardKind::Upgrade,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            CardKind::Ready => "ready",
            CardKind::Merged => "merged",
            CardKind::Live => "live",
            CardKind::Upgrade => "upgrade",
        }
    }
}

/// A ticket card: what it reports, and the tickets it names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Card {
    pub kind: CardKind,
    pub slugs: Vec<String>,
}

/// Tickets one upgrade card lists.
const MAX: usize = 12;

static SLUG: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9-]*$").ok());

fn is_slug(text: &str) -> bool {
    SLUG.as_ref().is_some_and(|re| re.is_match(text))
}

fn kind_of(kind: &Value) -> Option<CardKind> {
    CardKind::ALL
        .into_iter()
        .find(|k| kind.as_str() == Some(k.as_str()))
}

/// Why `{kind, slugs}` is not shown as a card, or `None` when it is.
pub fn card_problem(kind: &Value, slugs: &Value) -> Option<String> {
    let Some(kind) = kind_of(kind) else {
        return Some(format!("the kind is one of {}", CARD_KINDS.join(", ")));
    };
    let list = match slugs.as_array() {
        Some(list) if !list.is_empty() => list,
        _ => return Some("name at least one slug".to_owned()),
    };
    if let Some(bad) = list.iter().find(|s| !s.as_str().is_some_and(is_slug)) {
        return Some(format!("{} is not a slug", stringify(bad)));
    }
    let distinct: BTreeSet<&str> = list.iter().filter_map(Value::as_str).collect();
    if distinct.len() != list.len() {
        return Some("a slug is named twice".to_owned());
    }
    if kind != CardKind::Upgrade && list.len() > 1 {
        return Some(format!(
            "a {} card names one slug: one call per slug",
            kind.as_str()
        ));
    }
    if list.len() > MAX {
        return Some(format!("an upgrade card lists at most {MAX} slugs"));
    }
    None
}

/// The card a call's arguments show; `None` when the rule refuses them.
pub fn card_of(args: Option<&Map<String, Value>>) -> Option<Card> {
    let args = args?;
    let kind = args.get("kind")?;
    let slugs = args.get("slugs")?;
    let kind = kind_of(kind)?;
    if card_problem(&Value::String(kind.as_str().to_owned()), slugs).is_some() {
        return None;
    }
    Some(Card {
        kind,
        slugs: slugs
            .as_array()?
            .iter()
            .filter_map(|s| s.as_str().map(str::to_owned))
            .collect(),
    })
}

/// The card in words, for the tool's result and anything that cannot draw it: `ready: process-footprint`.
pub fn card_line(card: &Card) -> String {
    format!("{}: {}", card.kind.as_str(), card.slugs.join(", "))
}
