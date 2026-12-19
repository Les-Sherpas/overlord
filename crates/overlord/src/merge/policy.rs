//! What a merge slot lands by: the workspace's `merge.auto-merge` option (`yes`, `no`, `ask`, `deploys-ask`), the `gh` account that reads
//! and merges each owner's repositories (`github.accounts`), the merge method and review gate, and the repositories
//! whose merge deploys (`merge.deploys`).

use overlord_core::Error;
use overlord_db::Db;
use serde::{Deserialize, Serialize};

use super::facts::list;
use crate::store::stored::{is_stored, stored_text};

/// `github.accounts`: `owner=account` pairs, comma separated. The `gh` account that reads and merges the repositories
/// of each owner (owners compared in any case); an owner not listed uses the active `gh` account.
pub const GITHUB_ACCOUNTS: &str = "github.accounts";
/// `github.user`: the GitHub login of the person who runs this Overlord. The only identity a land may merge a pull
/// request as past its base branch policy (`merge.admin`): never another person's account, never overlordd's App.
/// Only the user's own hand sets it (`config::user_decides`, the `github.` prefix).
pub const GITHUB_USER: &str = "github.user";
/// `merge.conventional-owners`: the GitHub owners whose pull request titles must be Conventional Commit headers,
/// comma separated; empty for none.
pub const CONVENTIONAL_OWNERS: &str = "merge.conventional-owners";
/// `merge.deploys`: `owner/repo` or `owner/*` patterns, comma separated, of the repositories whose merge deploys or
/// applies to machines; empty for none. A merge there never goes ahead of its review.
pub const DEPLOYS: &str = "merge.deploys";
/// `merge.auto-merge`: whether the orchestrator calls a ready merge slot (`yes`), never does (`no`), asks the user
/// before each call (`ask`), or asks only for a slot whose repository deploys (`deploys-ask`). Read live, so a change
/// applies to the next call.
pub const AUTO_MERGE: &str = "merge.auto-merge";
/// The row the move from merge lanes to `merge.auto-merge` left its one-line account under (migration 71).
pub const AUTO_MERGE_MIGRATED: &str = "merge.auto-merge.migrated";
/// What a fresh install does: no slot is called until the user chooses.
pub const AUTO_MERGE_DEFAULT: AutoMerge = AutoMerge::No;

/// A GitHub owner, repository or `gh` account name: one word, no `/`, `=` or `,`.
fn is_github_name(text: &str) -> bool {
    !text.is_empty() && !text.contains(|c: char| c.is_whitespace() || matches!(c, '/' | '=' | ','))
}

/// One `github.accounts` entry as `(owner, account)`; `None` for an entry that is no `owner=account`.
fn account_pair(entry: &str) -> Option<(String, String)> {
    let (owner, account) = entry.split_once('=')?;
    let (owner, account) = (owner.trim(), account.trim());
    (is_github_name(owner) && is_github_name(account))
        .then(|| (owner.to_owned(), account.to_owned()))
}

/// `github.accounts`' pairs, each `(owner, account)`, or the first entry that is no `owner=account`.
fn parse_accounts(text: &str) -> Result<Vec<(String, String)>, String> {
    list(text)
        .into_iter()
        .map(|entry| account_pair(&entry).ok_or(entry))
        .collect()
}

/// Refuses a `github.accounts` value that is not comma separated `owner=account` pairs.
pub fn check_accounts(text: &str) -> Result<(), Error> {
    parse_accounts(text).map(|_| ()).map_err(|entry| {
        Error::refused(format!(
            "{GITHUB_ACCOUNTS} takes owner=account pairs, comma separated (acme=octocat), not {}",
            overlord_core::json::repr(&entry)
        ))
    })
}

/// Refuses a `github.user` value that is not one GitHub login. Empty is allowed: it forgets the login.
pub fn check_github_user(text: &str) -> Result<(), Error> {
    let login = text.trim();
    if login.is_empty() || is_github_name(login) {
        Ok(())
    } else {
        Err(Error::refused(format!(
            "{GITHUB_USER} takes your own GitHub login (octocat), not {}",
            overlord_core::json::repr(text)
        )))
    }
}

/// The GitHub login of the person who runs this Overlord: this workspace's `github.user`, else the one stored last in
/// any workspace (one person runs the host), else none.
pub fn github_user(db: &Db, key: &str) -> Result<Option<String>, Error> {
    use rusqlite::OptionalExtension as _;
    Ok(db
        .conn()
        .query_row(
            "SELECT value FROM settings WHERE id=? AND trim(value)<>''
             ORDER BY workspace=? DESC, updated_ts DESC LIMIT 1",
            [GITHUB_USER, key],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(|login| login.trim().to_owned()))
}

/// Refuses a `merge.conventional-owners` value that is not comma separated GitHub owners.
pub fn check_owners(text: &str) -> Result<(), Error> {
    match list(text).into_iter().find(|owner| !is_github_name(owner)) {
        Some(bad) => Err(Error::refused(format!(
            "{CONVENTIONAL_OWNERS} takes GitHub owners, comma separated (acme,widgets), not {}",
            overlord_core::json::repr(&bad)
        ))),
        None => Ok(()),
    }
}

/// `owner/repo` or `owner/*`.
fn is_pattern(text: &str) -> bool {
    text.split_once('/')
        .is_some_and(|(owner, name)| is_github_name(owner) && (name == "*" || is_github_name(name)))
}

/// Refuses a `merge.deploys` value that is not comma separated `owner/repo` or `owner/*` patterns.
pub fn check_patterns(text: &str) -> Result<(), Error> {
    match list(text).into_iter().find(|p| !is_pattern(p)) {
        Some(bad) => Err(Error::refused(format!(
            "{DEPLOYS} takes owner/repo or owner/* patterns, comma separated, not {}",
            overlord_core::json::repr(&bad)
        ))),
        None => Ok(()),
    }
}

/// The workspace's `github.accounts` pairs; an entry that is no pair (a value `check_accounts` would have refused) is
/// skipped.
pub fn github_accounts(db: &Db, key: &str) -> Result<Vec<(String, String)>, Error> {
    let text = stored_text(db, key, GITHUB_ACCOUNTS, "")?;
    Ok(list(&text)
        .into_iter()
        .filter_map(|entry| account_pair(&entry))
        .collect())
}

/// The `gh` account that reads and merges `owner`'s repositories (`github.accounts`, the owner in any case); `None`
/// for an owner it does not list: the active `gh` account applies.
pub fn account_for_owner(db: &Db, key: &str, owner: &str) -> Result<Option<String>, Error> {
    Ok(github_accounts(db, key)?
        .into_iter()
        .find(|(listed, _)| listed.eq_ignore_ascii_case(owner))
        .map(|(_, account)| account))
}

/// The workspace's `merge.conventional-owners`: `None` while it has never been set (a stored empty value is `Some` of
/// none).
pub fn conventional_owners(db: &Db, key: &str) -> Result<Option<Vec<String>>, Error> {
    if !is_stored(db, key, CONVENTIONAL_OWNERS)? {
        return Ok(None);
    }
    Ok(Some(list(&stored_text(db, key, CONVENTIONAL_OWNERS, "")?)))
}

/// `merge.auto-merge`: who decides that a ready merge slot is called.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum AutoMerge {
    /// The orchestrator calls a ready slot, for any repository and base.
    Yes,
    /// No slot is called: each waits for the user.
    No,
    /// The orchestrator asks the user before calling each slot, and calls it only once the user approved it.
    Ask,
    /// `ask` for a slot whose repository `merge.deploys` lists, `yes` for any other: decided per slot by
    /// [`AutoMerge::for_repo`].
    #[serde(rename = "deploys-ask")]
    DeploysAsk,
}

impl AutoMerge {
    pub const ALL: [AutoMerge; 4] = [
        AutoMerge::Yes,
        AutoMerge::No,
        AutoMerge::Ask,
        AutoMerge::DeploysAsk,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            AutoMerge::Yes => "yes",
            AutoMerge::No => "no",
            AutoMerge::Ask => "ask",
            AutoMerge::DeploysAsk => "deploys-ask",
        }
    }

    /// The option named `text` exactly; `None` for anything else.
    pub fn parse(text: &str) -> Option<AutoMerge> {
        AutoMerge::ALL.into_iter().find(|a| a.as_str() == text)
    }

    /// The option that decides a call of a slot of `repo`: `deploys-ask` is `ask` where `merge.deploys` lists `repo`,
    /// `yes` elsewhere; never `deploys-ask` itself. Every other option applies as it is.
    pub fn for_repo(self, db: &Db, key: &str, repo: &str) -> Result<AutoMerge, Error> {
        Ok(match self {
            AutoMerge::DeploysAsk if deploys(db, key, repo)? => AutoMerge::Ask,
            AutoMerge::DeploysAsk => AutoMerge::Yes,
            mode => mode,
        })
    }

    /// How a message names this workspace option when it holds a slot's call for the user's approval. Only `ask` and
    /// `deploys-ask` ever hold one (`yes` and `no` never ask), so those two are the only callers' cases.
    pub const fn asks_because(self) -> &'static str {
        match self {
            AutoMerge::DeploysAsk => {
                "merge.auto-merge is deploys-ask and merge.deploys lists its repository"
            }
            AutoMerge::Yes | AutoMerge::No | AutoMerge::Ask => "merge.auto-merge is ask",
        }
    }
}

/// The workspace's `merge.auto-merge`, read now: a stored value that names no option counts as unset.
pub fn auto_merge(db: &Db, key: &str) -> Result<AutoMerge, Error> {
    let text = stored_text(db, key, AUTO_MERGE, AUTO_MERGE_DEFAULT.as_str())?;
    Ok(AutoMerge::parse(&text).unwrap_or(AUTO_MERGE_DEFAULT))
}

/// The workspace's `merge.auto-merge` as it decides a call of a slot of `repo` ([`AutoMerge::for_repo`]): `yes`, `no`
/// or `ask`.
pub fn auto_merge_for(db: &Db, key: &str, repo: &str) -> Result<AutoMerge, Error> {
    auto_merge(db, key)?.for_repo(db, key, repo)
}

/// How a pull request lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum MergeMethod {
    Merge,
    Rebase,
    Squash,
}

impl MergeMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            MergeMethod::Merge => "merge",
            MergeMethod::Rebase => "rebase",
            MergeMethod::Squash => "squash",
        }
    }
}

/// `required`: a call waits for an `approved` verdict on the slot's head. The only gate: no setting turns review off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ReviewGate {
    Required,
}

/// Whether a merge into `repo` deploys or applies to machines: `merge.deploys` lists it (GitHub names ignore case).
/// GitHub cannot say so itself. `deploys-ask` reads it to decide whether a slot's call asks the user
/// ([`AutoMerge::for_repo`]).
pub fn deploys(db: &Db, key: &str, repo: &str) -> Result<bool, Error> {
    let name = repo.to_lowercase();
    Ok(list(&stored_text(db, key, DEPLOYS, "")?)
        .into_iter()
        .any(|pattern| {
            let m = pattern.to_lowercase();
            match m.strip_suffix('*') {
                Some(prefix) if prefix.ends_with('/') => name.starts_with(prefix),
                _ => name == m,
            }
        }))
}

/// The `gh` account that can see `repo` (`owner/name`): `github.accounts`' for its owner; `None` when none is named:
/// the active account then applies.
pub fn gh_account(db: &Db, key: &str, repo: &str) -> Result<Option<String>, Error> {
    account_for_owner(db, key, repo.split('/').next().unwrap_or(""))
}

/// The `gh` account a merge verb (order, attach, call) acts as for `repo`: [`gh_account`]'s, refused naming
/// `github.accounts` when the owner has none. A merge never runs as whichever account happens to be active.
pub fn merge_account(db: &Db, key: &str, repo: &str) -> Result<String, Error> {
    if let Some(account) = gh_account(db, key, repo)? {
        return Ok(account);
    }
    let owner = repo.split('/').next().unwrap_or("");
    Err(Error::refused(format!(
        "no gh account for owner {owner}: set {GITHUB_ACCOUNTS} (owner=account, e.g. {owner}=octocat)"
    )))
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

    use super::*;
    use crate::store::stored::store_value;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/test/policy";
    const T0: f64 = 1_800_000_000.0;

    fn fresh() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Q", T0, &WorkspaceFields::default()).unwrap();
        db
    }

    fn set(db: &Db, id: &str, value: &str) {
        store_value(db, KEY, id, value, T0).unwrap();
    }

    #[test]
    fn github_accounts_parse_owner_account_pairs_case_insensitively() {
        let db = fresh();
        assert_eq!(github_accounts(&db, KEY).unwrap(), vec![]);
        set(&db, GITHUB_ACCOUNTS, "Acme=octocat, widgets = hubot,bad,x=");
        assert_eq!(
            github_accounts(&db, KEY).unwrap(),
            vec![
                ("Acme".to_owned(), "octocat".to_owned()),
                ("widgets".to_owned(), "hubot".to_owned())
            ]
        );
        assert_eq!(
            account_for_owner(&db, KEY, "ACME").unwrap().as_deref(),
            Some("octocat")
        );
        assert_eq!(account_for_owner(&db, KEY, "someone").unwrap(), None);
    }

    #[test]
    fn the_settings_checks_refuse_malformed_values() {
        assert!(check_accounts("acme=octocat,widgets=hubot").is_ok());
        assert!(check_accounts("").is_ok());
        for bad in ["acme", "acme=", "=octocat", "acme/app=octocat", "a=b=c"] {
            assert!(check_accounts(bad).is_err(), "{bad}");
        }
        assert!(check_owners("acme, widgets").is_ok());
        assert!(check_owners("acme/app").is_err());
        assert!(check_patterns("acme/*,acme/app").is_ok());
        for bad in ["acme", "acme/", "/app", "*/app/x", "acme/a b"] {
            assert!(check_patterns(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn conventional_owners_are_unset_until_stored_and_a_stored_empty_value_means_none() {
        let db = fresh();
        assert_eq!(conventional_owners(&db, KEY).unwrap(), None);
        set(&db, CONVENTIONAL_OWNERS, "acme, widgets");
        assert_eq!(
            conventional_owners(&db, KEY).unwrap(),
            Some(vec!["acme".to_owned(), "widgets".to_owned()])
        );
        set(&db, CONVENTIONAL_OWNERS, "");
        assert_eq!(conventional_owners(&db, KEY).unwrap(), Some(Vec::new()));
    }

    #[test]
    fn a_repo_whose_owner_has_no_gh_account_is_refused_naming_github_accounts() {
        let db = fresh();
        let refused = merge_account(&db, KEY, "acme/app").unwrap_err();
        assert_eq!(
            refused.message(),
            "no gh account for owner acme: set github.accounts (owner=account, e.g. acme=octocat)"
        );
        assert_eq!(gh_account(&db, KEY, "acme/app").unwrap(), None);
        set(&db, GITHUB_ACCOUNTS, "widgets=hubot");
        assert!(merge_account(&db, KEY, "acme/app").is_err());
        assert_eq!(merge_account(&db, KEY, "Widgets/api").unwrap(), "hubot");
    }

    #[test]
    fn auto_merge_is_no_until_stored_and_a_stored_value_that_names_no_option_counts_as_unset() {
        let db = fresh();
        assert_eq!(auto_merge(&db, KEY).unwrap(), AutoMerge::No);
        for option in AutoMerge::ALL {
            set(&db, AUTO_MERGE, option.as_str());
            assert_eq!(auto_merge(&db, KEY).unwrap(), option);
        }
        set(&db, AUTO_MERGE, "maybe");
        assert_eq!(auto_merge(&db, KEY).unwrap(), AutoMerge::No);
    }

    #[test]
    fn a_repo_deploys_only_when_merge_deploys_lists_it() {
        let db = fresh();
        assert!(!deploys(&db, KEY, "Acme/app").unwrap());
        set(&db, DEPLOYS, "Widgets/*, acme/dotfiles");
        assert!(deploys(&db, KEY, "widgets/api").unwrap());
        assert!(deploys(&db, KEY, "ACME/DOTFILES").unwrap());
        // `acme/dotfiles` names one repo, not a prefix; an owner that merely starts like `widgets` is not it.
        assert!(!deploys(&db, KEY, "acme/dotfiles-other").unwrap());
        assert!(!deploys(&db, KEY, "widgets-fan/x").unwrap());
    }

    #[test]
    fn deploys_ask_asks_for_a_repo_merge_deploys_lists_by_owner_or_name_and_says_yes_elsewhere() {
        let db = fresh();
        set(&db, DEPLOYS, "Widgets/*, acme/dotfiles");
        set(&db, AUTO_MERGE, "deploys-ask");
        assert_eq!(auto_merge(&db, KEY).unwrap(), AutoMerge::DeploysAsk);
        assert_eq!(
            auto_merge_for(&db, KEY, "widgets/api").unwrap(),
            AutoMerge::Ask
        );
        assert_eq!(
            auto_merge_for(&db, KEY, "acme/dotfiles").unwrap(),
            AutoMerge::Ask
        );
        assert_eq!(
            auto_merge_for(&db, KEY, "acme/app").unwrap(),
            AutoMerge::Yes
        );
        // The other options apply alike to a repository that deploys and one that does not.
        for option in [AutoMerge::Yes, AutoMerge::No, AutoMerge::Ask] {
            set(&db, AUTO_MERGE, option.as_str());
            assert_eq!(auto_merge_for(&db, KEY, "widgets/api").unwrap(), option);
            assert_eq!(auto_merge_for(&db, KEY, "acme/app").unwrap(), option);
        }
    }

    #[test]
    fn the_wire_names_are_lowercase() {
        assert_eq!(
            serde_json::to_string(&MergeMethod::Squash).unwrap(),
            "\"squash\""
        );
        assert_eq!(serde_json::to_string(&AutoMerge::Ask).unwrap(), "\"ask\"");
        for option in AutoMerge::ALL {
            assert_eq!(
                serde_json::to_string(&option).unwrap(),
                format!("\"{}\"", option.as_str())
            );
        }
        assert_eq!(
            serde_json::to_string(&ReviewGate::Required).unwrap(),
            "\"required\""
        );
        assert_eq!(
            serde_json::from_str::<ReviewGate>("\"required\"").unwrap(),
            ReviewGate::Required
        );
    }
}
