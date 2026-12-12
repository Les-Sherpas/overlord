//! overlordd's rules pass. A workspace whose rendered briefs drifted from the files its
//! sessions read (a new binary's templates, the vocabulary, an amendment) is re-rendered and its holders told, once.
//! A workspace whose lock another rebrief holds, an `overlord rule set` in the CLI, is skipped until the next pass.

use std::fs::TryLockError;

use overlord_core::Error;
use overlord_core::state::open_lock_file;

use crate::daemon::boot::Pass;
use crate::notice::{Notice, OVERLORD};
use crate::rpc::backend::BoxFuture;
use crate::store::workspaces::workspace_keys;
use crate::swarm::Swarm;
use crate::swarm::rebrief::{brief_drift, rebrief_held, rebrief_lock};
use crate::swarm::rule_store::{amendments, mark_told, repo_rules};
use crate::swarm::rules::rule_hash;

/// An upgrade that moves a rule's text in the repo, under an amendment the main session set: a quiet kind, logged once
/// (her turn is not started for it) and marked told; the amendment and the repo's text stay where `rule` shows them.
fn tell_moved_bases(s: &Swarm, key: &str) -> Result<(), Error> {
    let repo = repo_rules()?;
    let list = amendments(&s.db(), key)?;
    for a in list {
        let Some(base) = &a.base_hash else { continue };
        let Some(rule) = repo.get(&a.id) else {
            continue;
        };
        let cur = rule_hash(&rule.body);
        if &cur == base || Some(&cur) == a.told_hash.as_ref() {
            continue;
        }
        let subject = format!("{}: the repo's text changed under your amendment", a.id);
        let body = [
            format!("The repo's `{}` now says:", a.id),
            String::new(),
            "```".to_owned(),
            rule.body.clone(),
            "```".to_owned(),
            String::new(),
            format!(
                "Your amendment still applies; clear it with your tool `rule_clear` (`id` `{}`) if the repo now says what you meant.",
                a.id
            ),
        ]
        .join("\n");
        let notice = Notice {
            tag: "rule",
            subject: &subject,
            from: OVERLORD,
            body: &body,
        };
        tracing::info!("rules: {key} {}: not told (quiet): {}", a.id, notice.text());
        if let Err(e) = mark_told(&s.db(), key, &a.id, &cur) {
            tracing::info!(
                "rules: {key} {}: told_hash not recorded, logged again next pass: {}",
                a.id,
                e.message()
            );
        }
    }
    Ok(())
}

/// One workspace: told, then re-rendered when it drifted and its lock is free; whether it moved.
async fn pass_one(s: &Swarm, key: &str) -> Result<bool, Error> {
    tell_moved_bases(s, key)?;
    if !brief_drift(s, key)? {
        return Ok(false);
    }
    let fd = open_lock_file(&rebrief_lock(key, s.state_dir()?.path()))?;
    match fd.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(false),
        Err(TryLockError::Error(e)) => return Err(e.into()),
    }
    let out = rebrief_held(s, key, false).await;
    drop(fd);
    out.map(|_| true)
}

/// Every workspace whose rules moved: re-rendered, versioned once, and each holder told. A failing workspace is
/// logged and the next one runs.
pub async fn rules_pass(s: &Swarm) -> Result<Vec<String>, Error> {
    let keys = workspace_keys(&s.db())?;
    let mut moved = Vec::new();
    for key in keys {
        match pass_one(s, &key).await {
            Ok(true) => moved.push(key),
            Ok(false) => {}
            Err(e) => tracing::info!("rules: {key}: {}", e.message()),
        }
    }
    Ok(moved)
}

/// The daemon's `rules` pass: `overlordd: rules: <keys>` when any workspace moved.
#[derive(Debug, Default)]
pub struct RulesPass;

impl Pass for RulesPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let keys = rules_pass(s).await?;
            if !keys.is_empty() {
                tracing::info!("overlordd: rules: {}", keys.join(", "));
            }
            Ok(())
        })
    }
}
