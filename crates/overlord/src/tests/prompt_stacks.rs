//! Every role's prompt as the stack renderer builds it reads byte for byte the plain assembly of its shipped stack: the
//! fixed section, each shared part of the stack, then the role's brief. The reference is that assembly written out
//! here as the specification: each prompt the override's text or the shipped one, the worker's amendments applied over
//! it, rendered and joined one line apart. It runs on a fresh workspace and on one migrated (steps 87 and 89) from
//! overrides and amendments of every kind the old tables could hold; step 89 took the peers line out of an override's
//! text, since the shared part Peers places it.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use overlord_core::prompt_doc::{PromptDoc, Rule};
use overlord_core::template::{Values, render};
use overlord_db::{Db, MIGRATIONS, testdb};

use crate::profile::{LEAD_PERSONALITY_PROMPT_ID, Profile};
use crate::prompts::def;
use crate::store::workspaces::{WorkspaceFields, init_workspace, workspace_label};
use crate::swarm::brief::{FixedSection, PromptFields, fixed_section, prompt_values};
use crate::swarm::brief_notice::brief_version;
use crate::swarm::launch::{render_brief, render_session_prompt};
use crate::swarm::parts::{load_layer, revisions, save_layer};
use crate::vocab::{USER_UNNAMED, vocabulary};

const KEY: &str = "/test/stacks";
const MAIN: &str = "Ada";

/// One row of the amendments table the parts replaced.
struct OldAmendment {
    id: &'static str,
    text: &'static str,
    added: bool,
}

/// What a workspace held before parts: host-wide overrides by prompt id, and its amendments.
struct Before {
    overrides: BTreeMap<&'static str, String>,
    amendments: Vec<OldAmendment>,
}

impl Before {
    fn nothing() -> Before {
        Before {
            overrides: BTreeMap::new(),
            amendments: Vec::new(),
        }
    }

    fn text(&self, id: &str) -> String {
        self.overrides
            .get(id)
            .cloned()
            .unwrap_or_else(|| def(id).unwrap().default.to_owned())
    }
}

/// A workspace whose db holds `before` in the tables step 87 reads, then runs step 87 and step 89 on it.
fn migrated(before: &Before) -> Db {
    let db = migrated_to_87(before);
    (MIGRATIONS[88])(db.conn()).unwrap();
    db
}

/// A workspace whose db holds `before` in the tables step 87 reads, then runs step 87 on it.
fn migrated_to_87(before: &Before) -> Db {
    let db = testdb();
    init_workspace(&db, KEY, MAIN, 0.0, &WorkspaceFields::default()).unwrap();
    let c = db.conn();
    c.execute_batch(
        "DROP TABLE parts; DROP TABLE part_blocks; DROP TABLE part_rules; DROP TABLE role_stacks;
         DROP TABLE part_revisions;
         CREATE TABLE rule_amendments (
             workspace TEXT NOT NULL REFERENCES workspaces(key), id TEXT NOT NULL, text TEXT NOT NULL,
             added INTEGER NOT NULL DEFAULT 0, base_hash TEXT, told_hash TEXT, set_ts REAL NOT NULL,
             PRIMARY KEY (workspace, id));",
    )
    .unwrap();
    for (id, text) in &before.overrides {
        c.execute(
            "INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES (?, ?, 's', 1)",
            [id, text.as_str()],
        )
        .unwrap();
    }
    for a in &before.amendments {
        c.execute(
            "INSERT INTO rule_amendments (workspace, id, text, added, set_ts) VALUES (?, ?, ?, ?, 2)",
            rusqlite::params![KEY, a.id, a.text, i64::from(a.added)],
        )
        .unwrap();
    }
    (MIGRATIONS[86])(c).unwrap();
    db
}

/// The prompt ids a session's prompt reads, in order: the shared ones, then its role's own.
fn old_parts(role: Profile) -> Vec<&'static str> {
    match role {
        Profile::Lead => vec![
            "common",
            "delegate-to-omp",
            "lead-system",
            LEAD_PERSONALITY_PROMPT_ID,
        ],
        Profile::Worker => vec![
            "common",
            "merge",
            "peers",
            "delivery-basics",
            "delegate-to-omp",
            "worker",
        ],
        Profile::Documentalist => vec!["common", "peers", "documentalist"],
        Profile::Reviewer | Profile::Orchestrator => vec![
            "common",
            "merge",
            "peers",
            "delivery-basics",
            role.prompt_id(),
        ],
        Profile::Sweeper => vec!["common", "merge", "peers", "sweeper"],
    }
}

/// Whether part `id` is `role`'s own: its brief holds it.
fn own_of(role: Profile, id: &str) -> bool {
    match role {
        Profile::Lead => id == "lead-system" || id == LEAD_PERSONALITY_PROMPT_ID,
        _ => id == role.prompt_id(),
    }
}

/// A role prompt's override as step 89 left it: a line that is only the peers placeholder taken out.
fn without_peers_line(text: &str) -> String {
    text.split('\n')
        .filter(|l| {
            let l = l.trim_end();
            let rest = l.split_once(". ").map_or(l, |(n, rest)| {
                if n.bytes().all(|b| b.is_ascii_digit()) && !n.is_empty() {
                    rest
                } else {
                    l
                }
            });
            rest != "{{ PEERS_START }}"
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A ruled prompt rendered as before: its doc's template filled.
fn old_ruled(doc: &PromptDoc, values: &Values) -> String {
    render(&doc.template(values).unwrap(), values, "the prompt").unwrap()
}

/// The worker's brief as before: its prompt with each amendment applied (a rule it reads gets its text, an added one
/// it lacks is read after its rules by id, any other is not read).
fn old_worker_doc(before: &Before) -> PromptDoc {
    let mut doc = PromptDoc::parse(&before.text("worker")).unwrap();
    let mut list: Vec<&OldAmendment> = before.amendments.iter().collect();
    list.sort_by_key(|a| a.id);
    for a in list {
        if let Some(rule) = doc.rules.iter_mut().find(|r| r.id == a.id) {
            rule.body = a.text.to_owned();
        } else if a.added {
            doc.rules.push(Rule {
                id: a.id.to_owned(),
                when: None,
                body: a.text.to_owned(),
                examples: Vec::new(),
            });
        }
    }
    doc
}

/// What `role`'s session named `name` read before parts: its prompt file, and its brief.
fn old_prompt(
    db: &Db,
    before: &Before,
    role: Profile,
    name: &str,
    instance: Option<&str>,
) -> (String, String) {
    let vocab = vocabulary(db, KEY).unwrap();
    let label = workspace_label(KEY, None);
    let fields = |instance| PromptFields {
        key: KEY,
        name,
        main: MAIN,
        workspace_label: Some(&label),
        vocab: &vocab,
        profile: role,
        instance,
    };
    let head = prompt_values(&fields(None));
    let own = prompt_values(&fields(instance));
    let brief = match role {
        Profile::Lead => {
            let system = old_ruled(
                &PromptDoc::parse(&before.text("lead-system")).unwrap(),
                &own,
            );
            let personality = render(&before.text(LEAD_PERSONALITY_PROMPT_ID), &own, "p").unwrap();
            format!("{}\n\n{}", system.trim_end(), personality.trim_start())
        }
        Profile::Worker => old_ruled(&old_worker_doc(before), &own),
        _ => old_ruled(
            &PromptDoc::parse(&without_peers_line(&before.text(role.prompt_id()))).unwrap(),
            &own,
        ),
    };
    let parts = old_parts(role);
    let layers: Vec<&str> = parts.iter().map(|id| def(id).unwrap().title).collect();
    let fixed = fixed_section(&FixedSection {
        layers: &layers,
        conflict_to: if role == Profile::Lead {
            vocab.user().unwrap_or(USER_UNNAMED)
        } else {
            MAIN
        },
        version: brief_version(db, KEY).unwrap(),
    });
    let mut text = fixed;
    for id in parts.iter().filter(|id| !own_of(role, id)) {
        text.push('\n');
        text.push_str(&old_ruled(
            &PromptDoc::parse(&before.text(id)).unwrap(),
            &head,
        ));
    }
    text.push('\n');
    text.push_str(&brief);
    (text, brief)
}

/// What `role`'s session named `name` reads now: its prompt file, and its brief.
fn new_prompt(db: &Db, role: Profile, name: &str, instance: Option<&str>) -> (String, String) {
    let vocab = vocabulary(db, KEY).unwrap();
    let label = workspace_label(KEY, None);
    let brief = render_brief(
        db,
        KEY,
        role,
        &PromptFields {
            key: KEY,
            name,
            main: MAIN,
            workspace_label: Some(&label),
            vocab: &vocab,
            profile: role,
            instance,
        },
    )
    .unwrap();
    let text = render_session_prompt(
        db,
        KEY,
        name,
        role == Profile::Lead,
        Some(role),
        Some(&brief),
    )
    .unwrap();
    (text, brief)
}

/// Each role's session: the main session is the workspace's, a reviewer holds a pool slot.
fn sessions() -> [(Profile, &'static str, Option<&'static str>); 6] {
    [
        (Profile::Lead, MAIN, None),
        (Profile::Worker, "QuietWolf", None),
        (Profile::Documentalist, "TidyOtter", None),
        (Profile::Reviewer, "Rev", Some("2")),
        (Profile::Orchestrator, "Orca", None),
        (Profile::Sweeper, "Broom", None),
    ]
}

fn assert_same_for_every_role(db: &Db, before: &Before) {
    for (role, name, instance) in sessions() {
        let (old_text, old_brief) = old_prompt(db, before, role, name, instance);
        let (new_text, new_brief) = new_prompt(db, role, name, instance);
        assert_eq!(new_brief, old_brief, "{role}: the brief");
        assert_eq!(new_text, old_text, "{role}: the prompt file");
    }
}

#[test]
fn every_roles_shipped_stack_reads_what_its_prompt_read_before_parts() {
    let before = Before::nothing();
    assert_same_for_every_role(&migrated(&before), &before);
}

/// An edit of one shipped TOML prompt: `edit` changes its parsed doc, the result written back as TOML.
fn edited(id: &str, edit: impl FnOnce(&mut PromptDoc)) -> String {
    let mut doc = PromptDoc::parse(def(id).unwrap().default).unwrap();
    edit(&mut doc);
    doc.to_toml().unwrap()
}

fn rule(id: &str, body: &str) -> Rule {
    Rule {
        id: id.to_owned(),
        when: None,
        body: body.to_owned(),
        examples: Vec::new(),
    }
}

/// Overrides of every shape the old table held (header only, rules edited, switched off, moved, added in the middle,
/// a `when` dropped, a footer emptied, a prose text) and amendments over repo rules and added ones: after step 87 each
/// role reads exactly what it read.
#[test]
fn every_role_reads_what_it_read_before_parts_after_its_overrides_and_amendments_migrate() {
    let mut before = Before::nothing();
    before.overrides.insert(
        "orchestrator",
        "[header]\ntext = \"\"\"\nYou are {{ S }}, keeper of the queue in {{ KEY }}; {{ MAIN }} decides.\n\n1. {{ PEERS_START }}\n2. Call slots in order.\n\"\"\"\n"
            .to_owned(),
    );
    before.overrides.insert(
        "merge",
        edited("merge", |doc| {
            doc.header = "Merging, as this workspace runs it.".into();
            doc.rules[0].body =
                "Only the session that opens a pull request orders its slot.".into();
            doc.rules.remove(2);
            doc.rules.swap(3, 5);
            doc.rules.insert(
                1,
                rule("local-freeze", "Nothing merges on Fridays, {{ W }}."),
            );
            doc.footer = String::new();
        }),
    );
    before.overrides.insert(
        "lead-system",
        edited("lead-system", |doc| {
            doc.rules[1].when = None;
            doc.rules[1].body = "Ask for the user's name once.".into();
            doc.rules.push(rule("tea", "Offer {{ USER }} tea."));
        }),
    );
    before.overrides.insert(
        "reviewer",
        edited("reviewer", |doc| {
            doc.rules.retain(|r| r.id != "workspace-dir");
            doc.rules[0].examples.clear();
        }),
    );
    before.overrides.insert(
        LEAD_PERSONALITY_PROMPT_ID,
        "\n\nCalm and brief, {{ MAIN }}. Never fussy.\n".to_owned(),
    );
    before.amendments = vec![
        OldAmendment {
            id: "zz-ci",
            text: "Red CI is yours to chase, {{ W }}.",
            added: true,
        },
        OldAmendment {
            id: "aa-docs",
            text: "Docs go under docs/.",
            added: true,
        },
        OldAmendment {
            id: "memory",
            text: "Recall before you start, {{ MAIN }}.",
            added: false,
        },
        OldAmendment {
            id: "ticket",
            text: "A ticket rule of {{ KEY }}.",
            added: true,
        },
    ];
    let db = migrated(&before);
    assert_same_for_every_role(&db, &before);
    let orchestrator = revisions(&db, KEY, "orchestrator").unwrap();
    assert_eq!(
        orchestrator
            .iter()
            .map(|r| r.by.as_str())
            .collect::<Vec<_>>(),
        ["migration", "migration"],
        "step 87 wrote the override, step 89 took its peers line out"
    );
    assert!(
        !orchestrator[1]
            .layer
            .header
            .as_ref()
            .unwrap()
            .text
            .contains("PEERS_START")
    );
    assert!(
        orchestrator[0]
            .layer
            .header
            .as_ref()
            .unwrap()
            .text
            .contains("1. {{ PEERS_START }}")
    );
    for part in [
        "merge",
        "lead-system",
        "reviewer",
        LEAD_PERSONALITY_PROMPT_ID,
        "worker",
    ] {
        let revs = revisions(&db, KEY, part).unwrap();
        assert_eq!(revs.len(), 1, "{part}");
        assert_eq!(revs[0].by, "migration");
    }
    let left: Vec<String> = db
        .conn()
        .prepare("SELECT id FROM prompt_overrides")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert!(left.is_empty(), "{left:?}");
}

/// An amendment of a rule the repo no longer ships, which no session read before, is kept and from now on read as the
/// workspace's own rule, last (the stranded-rule case of the study's hardening log).
#[test]
fn an_amendment_of_a_rule_the_repo_dropped_stays_and_is_read_last() {
    let before = Before {
        overrides: BTreeMap::new(),
        amendments: vec![OldAmendment {
            id: "retired-rule",
            text: "Keep the changelog short, {{ MAIN }}.",
            added: false,
        }],
    };
    let db = migrated(&before);
    let (_, brief) = new_prompt(&db, Profile::Worker, "QuietWolf", None);
    let (_, old) = old_prompt(&db, &before, Profile::Worker, "QuietWolf", None);
    assert!(!old.contains("retired-rule"));
    let doc = PromptDoc::parse(def("worker").unwrap().default).unwrap();
    let last = doc.rules.last().unwrap();
    let at = brief.find(&format!("<rule id=\"{}\">", last.id)).unwrap();
    let stranded = brief
        .find("<rule id=\"retired-rule\">\nKeep the changelog short, Ada.\n</rule>")
        .unwrap();
    assert!(at < stranded, "{brief}");
}

/// Step 89 keeps the revision before it: that revision holds, byte for byte, the layer step 87 wrote, the peers line in
/// it. Restoring it is refused since the peers text is overlord's and read-only (#19): the guard names the header.
#[test]
fn the_revision_before_step_89_holds_its_layer_byte_for_byte_and_its_peers_line_is_not_restored() {
    let mut before = Before::nothing();
    before.overrides.insert(
        "orchestrator",
        "[header]\ntext = \"\"\"\nKeeper of {{ KEY }}; {{ MAIN }} decides.\n\n1. {{ PEERS_START }}\n2. Call slots in order.\n\"\"\"\n"
            .to_owned(),
    );
    let db = migrated_to_87(&before);
    let at_87 = load_layer(&db, KEY, "orchestrator").unwrap();
    assert!(
        at_87
            .header
            .as_ref()
            .unwrap()
            .text
            .contains("\n1. {{ PEERS_START }}\n")
    );
    (MIGRATIONS[88])(db.conn()).unwrap();
    let revs = revisions(&db, KEY, "orchestrator").unwrap();
    assert_eq!(revs.len(), 2);
    assert_eq!(
        serde_json::to_string(&revs[0].layer).unwrap(),
        serde_json::to_string(&at_87).unwrap()
    );
    let now = load_layer(&db, KEY, "orchestrator").unwrap();
    assert_eq!(now, revs[1].layer);
    let refused = save_layer(
        &db,
        KEY,
        "orchestrator",
        &revs[0].layer,
        "user",
        Some("restore 1"),
        3.0,
    )
    .unwrap_err();
    assert!(
        refused
            .message()
            .contains("the header of part `orchestrator` would place {{ PEERS_START }}"),
        "{}",
        refused.message()
    );
    assert_eq!(load_layer(&db, KEY, "orchestrator").unwrap(), now);
}

/// A stack from before step 89 with a fork of the merge procedure and a part holding a promoted `peers` rule holds every
/// invariant after it: the shared parts the step adds go before the fork, which is the role's own, so its own parts stay
/// together; the promoted `peers` goes, so no rule id is read twice.
#[test]
fn a_workspace_stack_holds_its_invariants_after_step_89() {
    use crate::swarm::stack::{check_stack, role_stack};
    let db = testdb();
    init_workspace(&db, KEY, MAIN, 0.0, &WorkspaceFields::default()).unwrap();
    db.conn()
        .execute_batch(&format!(
            "INSERT INTO parts (workspace, id, title, scope, role, kind, forked_from, forked_rev, created_ts)
               VALUES ('{KEY}', 'merge-worker', 'Merge for worker', 'local', 'worker', 'ruled', 'merge', 0, 1),
                      ('{KEY}', 'my-peers', 'My peers', 'shared', NULL, 'ruled', NULL, NULL, 1);
             INSERT INTO part_rules (workspace, part, id, origin, text, active, set_ts)
               VALUES ('{KEY}', 'my-peers', 'peers', 'workspace', '{{{{ PEERS_START }}}}', 1, 1),
                      ('{KEY}', 'my-peers', 'mine', 'workspace', 'Mine.', 1, 1);
             INSERT INTO role_stacks (workspace, role, includes, base_hash, set_ts)
               VALUES ('{KEY}', 'worker', '[{{\"part\":\"common\"}},{{\"part\":\"my-peers\"}},{{\"part\":\"merge-worker\"}},{{\"part\":\"worker\"}}]', 's', 1);"
        ))
        .unwrap();
    (MIGRATIONS[88])(db.conn()).unwrap();
    let stack = role_stack(&db, KEY, Profile::Worker).unwrap();
    assert_eq!(
        stack.iter().map(|i| i.part.as_str()).collect::<Vec<_>>(),
        [
            "common",
            "my-peers",
            "peers",
            "delivery-basics",
            "delegate-to-omp",
            "merge-worker",
            "worker"
        ]
    );
    check_stack(&db, KEY, Profile::Worker, &stack).unwrap();
    let (text, _) = new_prompt(&db, Profile::Worker, "QuietWolf", None);
    assert_eq!(
        text.matches("You are QuietWolf. Never take another name.")
            .count(),
        1
    );
}

/// A role layer that switched its repo `peers` rule off before step 89 reads the shipped Peers after it: the row goes,
/// since Peers is Overlord's part, read once by every role but the main session. A layer that carried the peers line in
/// its own text (the full-text overrides step 87 turned into a header with every repo rule off) read it there before and
/// reads it from Peers now: once either way.
#[test]
fn a_peers_rule_switched_off_before_step_89_is_read_from_peers_once() {
    let mut before = Before::nothing();
    before.overrides.insert(
        "orchestrator",
        "[header]\ntext = \"\"\"\nKeeper of {{ KEY }}; {{ MAIN }} decides.\n\n1. {{ PEERS_START }}\n2. Call slots in order.\n\"\"\"\n"
            .to_owned(),
    );
    let db = testdb();
    init_workspace(&db, KEY, MAIN, 0.0, &WorkspaceFields::default()).unwrap();
    db.conn()
        .execute(
            "INSERT INTO part_rules (workspace, part, id, origin, text, active, set_ts)
             VALUES (?, 'reviewer', 'peers', 'repo', NULL, 0, 1)",
            [KEY],
        )
        .unwrap();
    (MIGRATIONS[88])(db.conn()).unwrap();
    let (reviewer, _) = new_prompt(&db, Profile::Reviewer, "Rev", Some("2"));
    assert_eq!(
        reviewer
            .matches("You are Rev. Never take another name.")
            .count(),
        1
    );
    let db = migrated(&before);
    let (orchestrator, _) = new_prompt(&db, Profile::Orchestrator, "Orca", None);
    assert_eq!(
        orchestrator
            .matches("You are Orca. Never take another name.")
            .count(),
        1
    );
    assert!(
        !orchestrator.contains("1. Your overlord verbs"),
        "{orchestrator}"
    );
}
