//! The review of a proposed custom condition. A condition script runs on overlordd's host, so none runs until the main
//! session read it and accepted it (`overlord review condition`, `cli::review`): the idleness engine tells the main
//! session each pending proposal once ([`condition_notice_body`], `probes.asked_ts`), and the proposer never reviews its
//! own script. A lens's refresh script (a probe of purpose `lens`) is reviewed the same way, against its own checklist.

use crate::notice::{UNTRUSTED_NOTE, untrusted};
use crate::store::blockers::{ProbePurpose, ProbeRow};

/// What the main session applies to a proposed condition script.
pub const CONDITION_CHECKLIST: &str = "Check the script against all six; accept only if every one holds.
1. Read-only: no write verb, no POST/PUT/PATCH/DELETE, no file write outside its own temp dir, no `rm`, `mv` or `git` that mutates.
2. Idempotent: running it twice changes nothing.
3. Bounded run time: it finishes well inside the probe timeout, no unbounded loop, `sleep` only brief.
4. No secrets: it prints and sends none, and reads no credential file or environment variable other than its documented `OVERLORD_*` and `COND_*`.
5. Public API only: it talks to overlordd through `OVERLORD_URL` and `OVERLORD_TOKEN` (the SDK's `ovl_get` in Python, `ovlGet` in TypeScript), never to overlordd's database, state files or internal modules, other hosts or the network at large (GitHub reads go through the public API's pull and tag routes).
6. Honest: the description matches what the script does and its exit codes: 0 holds, 1 not yet, 3 names something that does not exist, 4 can no longer hold.
A shell script (bash, sh) is discouraged but not a reason to reject alone: say in your verdict that Python or TypeScript would read more surely.";

/// What the main session applies to a lens's refresh script: the condition checks, its output in place of exit codes.
pub const LENS_CHECKLIST: &str = "Check the script against all six; accept only if every one holds.
1. Read-only toward Overlord: no write verb, no POST/PUT/PATCH/DELETE to overlordd but its own `ovl_fetch`, no file write outside its own temp dir, no `rm`, `mv` or `git` that mutates. A call to an external API through `ovl_fetch` may use any method the API's read needs.
2. Idempotent: running it twice changes nothing it does not mean to show.
3. Bounded run time: it finishes well inside the probe timeout, no unbounded loop, `sleep` only brief.
4. No secrets in the script: it prints and holds none, and reads no credential file or environment variable other than its documented `OVERLORD_*`. A secret an external API needs is named by reference in `ovl_fetch`'s `secret` (`secret:perso/NAME`, `op://…`, `bw://…`): overlordd adds the value once the user allows it, and the script never sees it.
5. Through overlordd only: it talks to overlordd through `OVERLORD_URL` and `OVERLORD_TOKEN` (the SDK's `ovl_get`), and to external HTTPS APIs only through `ovl_fetch` (`ovlFetch` in Bun), never directly (`urllib`, `fetch`, `curl` to another host), never to overlordd's database, state files or internal modules.
6. Honest: it exits 0 and its stdout is the lens's HTML (at most 64 KiB, drawn in its sandboxed frame) or, for a lens with a template, a JSON object of the template's fields, and the description matches what it shows and which hosts it calls.
A shell script (bash, sh) is discouraged: note in your verdict that Python or Bun is preferred, but never reject it for that alone.";

/// The notice's subject for proposal `probe`.
pub fn condition_notice_subject(probe: &ProbeRow) -> String {
    if probe.purpose == ProbePurpose::Lens {
        return format!(
            "lens script {} set by {}: review it",
            probe.name, probe.created_by
        );
    }
    format!(
        "condition {} proposed by {}: review it",
        probe.name, probe.created_by
    )
}

/// The notice's body for proposal `probe`: its title, description and script as untrusted data (a session wrote them),
/// the checklist, and the verb that records the verdict.
pub fn condition_notice_body(probe: &ProbeRow) -> String {
    if probe.purpose == ProbePurpose::Lens {
        return lens_notice_body(probe);
    }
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

/// The notice's body for a lens's refresh script `probe`: what it says it shows and its script as untrusted data, the
/// lens checklist, and the verb that records the verdict.
fn lens_notice_body(probe: &ProbeRow) -> String {
    let proposal = format!(
        "Title: {}\n\nWhat it says it shows:\n{}\n\nIts script:\n\n{}",
        probe.title, probe.description, probe.script
    );
    format!(
        "{} set a lens with the refresh script `{}`; overlordd runs it on a schedule with a read-only token (plus the lens's egress fetch to external APIs) and draws its stdout as the lens, once you accept it.\n\n{UNTRUSTED_NOTE}\n{}\n\n{LENS_CHECKLIST}\n\nRecord your verdict with your tool `review_condition`: `name` `{}`, and `accept: true`, or `reject: true` with `reasons` the author can act on (name the line and the fix).",
        probe.created_by,
        probe.name,
        untrusted("lens-script", &proposal),
        probe.name
    )
}
