//! References to the existing owner snapshot's CI progress, not a second reader or a verdict on a wait.

use std::collections::HashMap;

use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::graph::{BuildError, Projection};
use super::model::{
    AtlasCase, AtlasCiPhase, AtlasCiRef, AtlasProvenance, AtlasReadRef, readable_number,
};

pub(super) fn attach(db: &Db, workspace: &str, p: &mut Projection<'_>) -> Result<(), BuildError> {
    let mut reads = HashMap::<(&str, &str), Vec<AtlasCiRef>>::new();
    for binding in p.bindings_mut() {
        if !binding.condition.as_ref().is_some_and(|c| {
            matches!(
                c.case,
                AtlasCase::CatalogPrMerged | AtlasCase::PrMerged | AtlasCase::OutsidePrMerged
            )
        }) {
            continue;
        }
        let Some(AtlasProvenance {
            owner: AtlasReadRef::Task { id: slug, .. },
            url,
        }) = binding.provenance.as_ref()
        else {
            continue;
        };
        binding.ci_refs = match reads.entry((slug, url)) {
            std::collections::hash_map::Entry::Occupied(e) => e.get().clone(),
            std::collections::hash_map::Entry::Vacant(e) => {
                e.insert(exact_link(db, workspace, slug, url)?).clone()
            }
        };
    }
    Ok(())
}

/// Branch CI must match the current slot head; Main must match the recorded merge commit and its proved owner sample.
/// Écluse candidates do not attest the local slot that caused admission, so Atlas does not return Queue refs.
/// Nothing here opens or serializes a provider response or log.
fn exact_link(
    db: &Db,
    workspace: &str,
    slug: &str,
    url: &str,
) -> Result<Vec<AtlasCiRef>, BuildError> {
    let Some((repo, number)) = url
        .strip_prefix("https://github.com/")
        .and_then(|u| u.rsplit_once("/pull/"))
    else {
        return Ok(Vec::new());
    };
    let Ok(number) = number.parse::<i64>() else {
        return Ok(Vec::new());
    };
    let mut stmt = db.conn().prepare_cached(concat!(
        "SELECT s.id,p.link_id,
             CASE WHEN p.state='open' AND NOT ",
        crate::merge::slots::link_settled_by_slot_sql!(),
        " AND (p.slot_no IS NULL OR (q.state<>'cancelled' AND q.head_sha=p.checks_head))
                  AND EXISTS (SELECT 1 FROM task_link_checks c WHERE c.workspace=p.workspace
                     AND c.link_id=p.link_id GROUP BY c.link_id
                     HAVING min(c.head)=p.checks_head AND max(c.head)=p.checks_head)
                  THEN p.checks_head END,
             CASE WHEN o.sample_key IS NOT NULL AND EXISTS (SELECT 1 FROM task_link_trunk_checks c
                     WHERE c.workspace=p.workspace AND c.link_id=p.link_id AND c.kind='main'
                     GROUP BY c.link_id HAVING min(c.sha)=o.merge_sha AND max(c.sha)=o.merge_sha)
                  THEN o.merge_sha END,
             o.sample_key
           FROM task_links p JOIN subjects s ON s.workspace=p.workspace AND s.slug=p.slug
           LEFT JOIN merge_slot q ON q.workspace=p.workspace AND q.slot_no=p.slot_no
                 AND q.slug=p.slug AND lower(q.repo)=p.repo AND q.pr=p.pr
           LEFT JOIN task_link_main_observations o ON ",
        crate::store::task_link_checks::main_observation_match_sql!(),
        " WHERE p.workspace=?1 AND p.repo=lower(?2) AND p.pr=?3 AND p.slug=?4
            AND s.closed_ts IS NULL AND s.id IS NOT NULL",
    ))?;
    Ok(stmt
        .query_row(params![workspace, repo, number, slug], |row| {
            let owner_display_id: String = row.get(0)?;
            let link_id = row.get(1)?;
            if !readable_number(link_id) {
                return Ok(Vec::new());
            }
            let mut refs = Vec::new();
            for (index, phase) in [(2, AtlasCiPhase::Branch), (3, AtlasCiPhase::Main)] {
                if let Some(sha) = row.get::<_, Option<String>>(index)?
                    && sha.len() == 40
                    && sha.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    refs.push(AtlasCiRef {
                        owner_display_id: owner_display_id.clone(),
                        link_id,
                        phase,
                        sha,
                        sample_key: match phase {
                            AtlasCiPhase::Branch => None,
                            AtlasCiPhase::Main => row.get(4)?,
                        },
                    });
                }
            }
            Ok(refs)
        })
        .optional()?
        .unwrap_or_default())
}
