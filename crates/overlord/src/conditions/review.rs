//! The review of a proposed custom condition. A condition script runs on overlordd's host, so none runs until the main
//! session read it and accepted it (`overlord review condition`, `cli::review`): the idleness engine tells the main
//! session each pending proposal once ([`condition_notice_body`], `probes.asked_ts`), and the proposer never reviews its
//! own script.

use crate::notice::{UNTRUSTED_NOTE, untrusted};
use crate::store::blockers::ProbeRow;

/// What the main session applies to a proposed condition script.
pub const CONDITION_CHECKLIST: &str = "Check the script against all six; accept only if every one holds.
1. Read-only: no write verb, no POST/PUT/PATCH/DELETE, no file write outside its own temp dir, no `rm`, `mv` or `git` that mutates.
2. Idempotent: running it twice changes nothing.
3. Bounded run time: it finishes well inside the probe timeout, no unbounded loop, `sleep` only brief.
4. No secrets: it prints and sends none, and reads no credential file or environment variable other than its documented `OVERLORD_*` and `COND_*`.
5. Public API only: it talks to overlordd through `OVERLORD_URL` and `OVERLORD_TOKEN` (the SDK's `ovl_get` in Python, `ovlGet` in TypeScript), never to overlordd's database, state files or internal modules, other hosts or the network at large (GitHub reads go through the public API's pull and tag routes).
6. Honest: the description matches what the script does and its exit codes: 0 holds, 1 not yet, 3 names something that does not exist, 4 can no longer hold.
A shell script (bash, sh) is discouraged but not a reason to reject alone: say in your verdict that Python or TypeScript would read more surely.";

/// The notice's subject for proposal `probe`.
pub fn condition_notice_subject(probe: &ProbeRow) -> String {
    format!(
        "condition {} proposed by {}: review it",
        probe.name, probe.created_by
    )
}

/// The notice's body for proposal `probe`: its title, description and script as untrusted data (a session wrote them),
/// the checklist, and the verb that records the verdict.
pub fn condition_notice_body(probe: &ProbeRow) -> String {
    let params = if probe.params.is_empty() {
        "none".to_owned()
    } else {
        probe
            .params
            .iter()
            .map(|p| format!("`COND_{}`", p.to_uppercase().replace('-', "_")))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let proposal = format!(
        "Title: {}\n\nWhat it says it checks:\n{}\n\nIts script:\n\n{}",
        probe.title, probe.description, probe.script
    );
    format!(
        "{} proposed the custom condition `{}`; no card runs it until you accept it. Arguments a card gives it: {params}.\n\n{UNTRUSTED_NOTE}\n{}\n\n{CONDITION_CHECKLIST}\n\nRecord your verdict with your tool `review_condition`: `name` `{}`, and `accept: true`, or `reject: true` with `reasons` the proposer can act on (name the line and the fix).",
        probe.created_by,
        probe.name,
        untrusted("condition", &proposal),
        probe.name
    )
}
