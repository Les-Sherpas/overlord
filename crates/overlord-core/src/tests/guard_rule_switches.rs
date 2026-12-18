//! A rule switched off is skipped as if it did not exist: the command it refused runs (or meets another rule), and is
//! refused again once the rule is back on. Every other rule still applies.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::guard_support::{World, ann, check, main_session};
use crate::guard::{Rule, Standing, Who};

/// A command each rule refuses for a worker in a fresh world, and what the guard answers once that rule is off:
/// `None` when nothing else refuses it.
const CASES: &[(Rule, &str, Option<&str>)] = &[
    (Rule::GhPrMerge, "gh pr merge 5", Some("gh-admin")),
    (Rule::HubMerge, "hub merge feature", None),
    (
        Rule::GhApiMerge,
        "gh api -X PUT repos/o/r/pulls/5/merge",
        Some("gh-admin"),
    ),
    (
        Rule::HttpMerge,
        "curl -X PUT https://api.github.com/repos/o/r/pulls/5/merge",
        Some("gh-admin"),
    ),
    (Rule::GitPushAll, "git push --all origin", None),
    (Rule::KillPattern, "pkill node", None),
    (Rule::IdentityForge, "export OVERLORD_SESSION=Bob", None),
    (Rule::VaultHabit, "op read op://vault/item/field", None),
    (
        Rule::OverlordSettings,
        "overlord config set --id guard.push --value off",
        None,
    ),
    (Rule::GhAdmin, "gh repo delete o/r --yes", None),
    (
        Rule::GitControlWrite,
        "echo x > .git/hooks/pre-commit",
        None,
    ),
    (Rule::ParseLimit, "echo 'never closed", None),
];

fn world() -> World {
    World::with(&[("large", "/w/run.sh", "")])
}

#[test]
fn a_rule_switched_off_lets_its_command_through_and_on_again_refuses_it() {
    for (rule, command, when_off) in CASES {
        let w = world();
        assert_eq!(
            check(command, &w, &ann()),
            Some(rule.as_str()),
            "{command} on"
        );
        w.off.borrow_mut().insert(*rule);
        assert_eq!(
            check(command, &w, &ann()),
            *when_off,
            "{command} with {} off",
            rule.as_str()
        );
        w.off.borrow_mut().remove(rule);
        assert_eq!(
            check(command, &w, &ann()),
            Some(rule.as_str()),
            "{command} on again"
        );
    }
}

#[test]
fn an_opaque_script_runs_once_its_rule_is_off() {
    let w = world();
    assert_eq!(check("./run.sh", &w, &ann()), Some("opaque-script"));
    w.off.borrow_mut().insert(Rule::OpaqueScript);
    assert_eq!(check("./run.sh", &w, &ann()), None);
}

#[test]
fn a_rule_switched_off_leaves_every_other_rule_on() {
    let w = world();
    w.off.borrow_mut().insert(Rule::OpaqueScript);
    for (rule, command, _) in CASES {
        assert_eq!(check(command, &w, &ann()), Some(rule.as_str()), "{command}");
    }
    assert_eq!(
        check("./run.sh && pkill node", &w, &ann()),
        Some("kill-pattern")
    );
}

#[test]
fn a_rule_switched_off_is_off_for_the_main_session_too() {
    let w = world();
    assert_eq!(
        check("gh pr merge 5", &w, &main_session()),
        Some("gh-pr-merge")
    );
    w.off.borrow_mut().insert(Rule::GhPrMerge);
    assert_eq!(check("gh pr merge 5", &w, &main_session()), None);
}

#[test]
fn a_documentalist_delivery_switched_off_meets_the_worker_rules_only() {
    let w = world();
    let doc = Who::new(
        Some("Doc"),
        Some(Standing::new(Some("documentalist"), false)),
    );
    assert_eq!(
        check("gh pr create --fill", &w, &doc),
        Some("documentalist-delivery")
    );
    w.off.borrow_mut().insert(Rule::DocumentalistDelivery);
    assert_eq!(check("gh pr create --fill", &w, &doc), None);
}
