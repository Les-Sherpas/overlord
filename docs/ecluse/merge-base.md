# écluse: the merge base of a candidate

A candidate is built with a 3-way merge (`git merge-resolve`, `crates/ecluse/src/git.rs`), and the merge base it uses is
GitHub's: `git merge-base --all <base tip> <head>`. It is never computed from the commit the candidate is built on.

## Why

After a landing, the window's root is the candidate that landed, not the commit GitHub made (`engine.rs`,
`chain_root`): both have the same tree, and the builds already behind the landed entry were made on the candidate, so
they stay valid (depth > 1). But their histories differ. For overlord#250, the candidate `35cc149` and the landed squash
`ec2001f` hold the same tree, and both have the old tip `aa175eb` as parent. A pull request rebased onto `main`
descends from `ec2001f`, not from `35cc149`.

`git merge -s resolve` onto `35cc149` took `aa175eb` as the merge base, so the head's side carried #250's changes again.
Where the head appended lines to a file's tail after #250's own appended lines (`.github/oasdiff-err-ignore.txt`,
`openapi.json`), the merge refused: a conflict GitHub would not have, since GitHub merges onto `ec2001f` with
`ec2001f` as the base. écluse ejected the pull request, its session rebased it, and écluse ejected it again
(overlord#251, slot #736).

The drift is not limited to the first build after a landing. While écluse lands one entry after another, the root stays
the last landed candidate, each new candidate is parented on it, and the candidates' history never rejoins `main`'s
until someone else pushes to the base. Every head rebased onto `main` after the first landing was exposed.

## The rule

- The window's root and the chain of candidates are unchanged: entry *i* is built on entry *i−1*'s candidate, the first
  on the root.
- The merge base comes from the base tip (`origin/<base>`, which is écluse's last landing while the root is its
  candidate) and the head. A chain rooted on the base tip gives that same merge base, since a head never descends from
  a candidate; the rule only changes builds made on the landed candidate.
- A head that shares no history with the base tip is refused, as GitHub refuses it.

Regression test: `a_pull_request_rebased_onto_the_last_landing_builds_on_its_candidate_without_conflict`
(`crates/ecluse/src/engine/tests.rs`).

## A failed merge is not a conflict

A build ejects a pull request for a conflict only when git leaves unmerged paths, and names them; a head with no history
in common with the base tip is ejected as `shares no history with <tip>`. Any other merge failure is an error of the
pass, with git's own message: logged, shown as the queue's `last_error`, and retried on the next pass, never an
ejection. Before building, the head is fetched by its sha when `refs/pull/<n>/head` does not reach it yet: GitHub can
list a pull request's new head before that ref follows, and the merge then failed on a missing object, reported as
"does not merge onto <candidate>" with no paths (overlord#254). Regression tests:
`a_head_the_pull_ref_does_not_reach_yet_is_fetched_and_built_not_ejected` and
`a_head_missing_from_the_clone_is_an_error_not_a_conflict_until_fetched_by_sha`.
