//! A close condition as a card holds it: a catalog tool or a custom probe the reviewer accepted, its arguments, and
//! the answer that refuses a card at park time. One lookup ([`lookup`]) hides which of the two a name is.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_db::Db;

use super::catalog;
use crate::idleness::probes::{ConditionCall, ProbeRun, run_condition};
use crate::store::blockers::{self, ProbePurpose, ProbeState};

/// Where a condition stands: a catalog tool ships reviewed; a custom one is as the main session left it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Review {
    Catalog,
    Pending,
    Accepted,
    Rejected,
}

impl Review {
    pub fn as_str(self) -> &'static str {
        match self {
            Review::Catalog => "catalog",
            Review::Pending => "pending",
            Review::Accepted => "accepted",
            Review::Rejected => "rejected",
        }
    }
}

/// A condition a card can watch.
#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    pub name: String,
    pub title: String,
    pub description: String,
    pub params: Vec<String>,
    pub script: String,
    pub review: Review,
    /// Why the reviewer rejected it.
    pub reasons: Option<String>,
}

impl Condition {
    /// Only a catalog tool and an accepted custom condition run: a pending one has not been read yet, a rejected one
    /// never will be.
    pub fn runnable(&self) -> bool {
        matches!(self.review, Review::Catalog | Review::Accepted)
    }
}

/// The condition called `name` in workspace `key`: the catalog's, else a stored custom one.
pub fn lookup(db: &Db, key: &str, name: &str) -> Result<Option<Condition>, Error> {
    if let Some(tool) = catalog::tool(name) {
        return Ok(Some(Condition {
            name: tool.name.to_owned(),
            title: tool.title.to_owned(),
            description: tool.description.to_owned(),
            params: tool.params.iter().map(|p| (*p).to_owned()).collect(),
            script: tool.script.to_owned(),
            review: Review::Catalog,
            reasons: None,
        }));
    }
    let custom = blockers::probe(db, key, name)?.filter(|p| p.purpose == ProbePurpose::Condition);
    Ok(custom.map(|p| Condition {
        review: match p.state {
            ProbeState::Pending => Review::Pending,
            ProbeState::Accepted => Review::Accepted,
            ProbeState::Rejected => Review::Rejected,
        },
        name: p.name,
        title: p.title,
        description: p.description,
        params: p.params,
        script: p.script,
        reasons: p.reasons,
    }))
}

/// The arguments of `--arg key=value` words.
pub fn parse_args(raw: &[String]) -> Result<BTreeMap<String, String>, Error> {
    let mut args = BTreeMap::new();
    for word in raw {
        let Some((param, value)) = word.split_once('=') else {
            return Err(Error::refused(format!(
                "--arg `{word}` is no `name=value`: give each argument as `--arg <param>=<value>`"
            )));
        };
        let (param, value) = (param.trim(), value.trim());
        if param.is_empty() || value.is_empty() {
            return Err(Error::refused(format!(
                "--arg `{word}` needs both a param and a value: `--arg <param>=<value>`"
            )));
        }
        if args.insert(param.to_owned(), value.to_owned()).is_some() {
            return Err(Error::refused(format!("--arg `{param}` is given twice")));
        }
    }
    Ok(args)
}

/// `args` are exactly the params of `condition`: a missing or an unknown one is refused naming the params.
pub fn check_params(condition: &Condition, args: &BTreeMap<String, String>) -> Result<(), Error> {
    let wanted = condition.params.join(", ");
    if let Some(missing) = condition.params.iter().find(|p| !args.contains_key(*p)) {
        return Err(Error::refused(format!(
            "condition {} needs `--arg {missing}=<value>` (its params: {})",
            condition.name,
            if wanted.is_empty() { "none" } else { &wanted }
        )));
    }
    if let Some(extra) = args.keys().find(|k| !condition.params.contains(*k)) {
        return Err(Error::refused(format!(
            "condition {} takes no `{extra}` (its params: {})",
            condition.name,
            if wanted.is_empty() { "none" } else { &wanted }
        )));
    }
    Ok(())
}

/// The card's `target`: the arguments as one JSON object, keys sorted; none for a condition with no argument.
pub fn target_of(args: &BTreeMap<String, String>) -> Option<String> {
    if args.is_empty() {
        None
    } else {
        serde_json::to_string(args).ok()
    }
}

/// The arguments a card's `target` holds.
pub fn args_of(target: Option<&str>) -> BTreeMap<String, String> {
    target
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default()
}

/// The persisted card name of the catalog condition (catalog lookup wins over a custom definition).
pub(crate) const TICKET_CLOSED_CARD: &str = "probe:ticket-closed";

/// Extract the exact ticket argument of a card already identified as [`TICKET_CLOSED_CARD`].
pub(crate) fn ticket_closed_target(target: Option<&str>) -> Option<String> {
    let mut args = args_of(target);
    if args.len() != 1 {
        return None;
    }
    args.remove("ticket")
        .filter(|ticket| !ticket.is_empty() && ticket.trim() == ticket)
}

/// Run `condition` once with `token` (minted by the caller, revoked by it after): `since` is the card's raise time.
pub async fn run_with_token(
    env: &overlord_core::Env,
    key: &str,
    token: &str,
    condition: &Condition,
    args: &BTreeMap<String, String>,
    since: f64,
    timeout_s: u32,
) -> ProbeRun {
    run_condition(
        env,
        &condition.script,
        &ConditionCall {
            key,
            token,
            args,
            since,
            timeout_s,
        },
    )
    .await
}

/// How a first run refuses a card: `Ok(())` when it is not yet true (the card is worth raising), else the words and
/// the outcome a card that had been raised would have ended with.
pub fn park_refusal(run: &ProbeRun) -> Option<(&'static str, String)> {
    match run {
        ProbeRun::NotYet(_) => None,
        ProbeRun::Held(out) => Some((
            "refused-holds",
            format!("it already holds ({out}): there is nothing to wait for"),
        )),
        ProbeRun::Missing(out) => Some((
            "refused-missing",
            format!("it names something that does not exist ({out}): fix the arguments"),
        )),
        ProbeRun::Failed(out) => Some((
            "refused-failed",
            format!("it can no longer hold ({out}): act on that instead of waiting"),
        )),
        ProbeRun::Broken(out) => Some((
            "refused-broken",
            format!("its check does not run ({out}): fix the arguments or the script"),
        )),
    }
}
