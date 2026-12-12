//! The mass-deletion gate through the verbs (`merge::mass_deletion`): a head whose tree deletes the repository is not
//! marked ready, not called and not merged (`guard merge-head`), until the main session allows its slot.

use super::*;

/// What a commit made with an empty index lists: nothing.
fn empty_tree() -> Value {
    tree_of(&[])
}

/// `guard merge-head` for `REPO#10` on `head`, as `session` proves itself: overlordd's refusal, `None` when it may
/// merge.
fn merge_head(s: &Suite, session: &str, head: &str) -> Option<String> {
    let argv = [
        "guard",
        "merge-head",
        "--project",
        KEY,
        "--repo",
        REPO,
        "--pr",
        "10",
        "--head",
        head,
    ];
    let ran = s.post_verb(session, &argv, "/work/checkout", None);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    ran.json()["refusal"].as_str().map(str::to_owned)
}

#[test]
fn an_empty_head_tree_is_refused_at_ready_and_at_call() {
    let s = Suite::new();
    s.gh.set_tree(HEAD2, empty_tree());
    s.pr_body(REPO, 10, "OPEN", "main", HEAD2, "Ticket: fix-one\n");
    let slot = s.order("fix-one", &[]).slot();
    assert_eq!(s.attach(slot, 10).code, 0);
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    let error = refused.error();
    assert!(
        error.starts_with(
            "slot #1 cannot be marked ready: head 2222222 deletes the repository: its tree holds no file, where main \
             holds 3 (the pull request: +12 −3 over 2 files)."
        ) && error.contains("`git ls-tree -r --name-only 2222222 | wc -l`")
            && error.contains("`merge_allow_mass_deletion`"),
        "{error}"
    );
    assert_eq!(s.slot(slot).state.as_str(), "preparing");

    // A slot already ready whose head GitHub now lists empty: the call reads the tree again and calls nothing.
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    s.gh.set_tree(SHA, empty_tree());
    let refused = s.call(slot);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().starts_with(
            "slot #1 is not called: head 1111111 deletes the repository: its tree holds no file, where main holds 3"
        ),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "ready");
}

#[test]
fn a_normal_pull_request_and_an_images_only_cleanup_are_marked_ready_called_and_merged() {
    let s = Suite::new();
    // The base holds five images the head deletes: most of its files, none of its code.
    s.gh.set_tree(
        BASE_TIP,
        tree_of(&[
            "Cargo.toml",
            "README.md",
            "crates/app/src/lib.rs",
            "docs/shots/a.png",
            "docs/shots/b.png",
            "docs/shots/c.jpg",
            "docs/shots/d.webp",
            "docs/shots/e.svg",
        ]),
    );
    let slot = s.ready("fix-one", 10, SHA, &[]);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    let called = s.call(slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
    assert_eq!(s.slot(slot).state.as_str(), "called");
    assert_eq!(merge_head(&s, ANN, SHA), None);
}

#[test]
fn the_merge_guard_refuses_a_called_merge_of_an_emptied_head_and_anyone_but_the_holder() {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    assert_eq!(s.call(slot).code, 0);
    // The call's rebase pushed a head made with an empty index: the head the merge pins is read, not the slot's.
    s.gh.set_tree(HEAD3, empty_tree());
    let refusal = merge_head(&s, ANN, HEAD3).expect("an empty head is refused");
    assert!(
        refusal.starts_with(
            "slot #1 cannot merge: head 3333333 deletes the repository: its tree holds no file, where main holds 3. A \
             commit made with an empty index"
        ),
        "{refusal}"
    );
    assert_eq!(
        merge_head(&s, REV, SHA).as_deref(),
        Some(
            "no live merge slot of yours holds Alice-Dev/minutier#10: a merge runs under the slot its session holds \
             called"
        )
    );
}

#[test]
fn a_mass_deletion_the_main_session_allows_is_marked_ready_called_and_merged() {
    let s = Suite::new();
    s.gh.set_tree(HEAD2, empty_tree());
    s.pr_body(REPO, 10, "OPEN", "main", HEAD2, "Ticket: fix-one\n");
    let slot = s.order("fix-one", &[]).slot();
    assert_eq!(s.attach(slot, 10).code, 0);
    assert_eq!(s.update(slot, &["--ready"]).code, 1);
    let reason = [
        "--slot",
        "1",
        "--reason",
        "the user: this repository moves elsewhere",
    ];

    let by_holder = s.merge(Some(ANN), "allow-mass-deletion", &reason);
    assert_eq!(by_holder.code, 1, "{}", by_holder.out);
    assert_eq!(
        s.merge(
            Some(MAIN),
            "allow-mass-deletion",
            &["--slot", "1", "--reason", " "]
        )
        .code,
        1
    );

    let allowed = s.merge(Some(MAIN), "allow-mass-deletion", &reason);
    assert_eq!(allowed.code, 0, "{}{}", allowed.out, allowed.err);
    assert!(
        s.told_to(ANN).iter().any(|t| t.contains(
            "Lead allowed slot #1 (Alice-Dev/minutier#10) to land a mass deletion, on the user's word: the user: this \
             repository moves elsewhere."
        )),
        "{:?}",
        s.told_to(ANN)
    );
    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
    assert_eq!(s.approve(MAIN, HEAD2).code, 0);
    let called = s.call(slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
    assert_eq!(merge_head(&s, ANN, HEAD2), None);
}

#[test]
fn the_merge_guard_refuses_a_head_that_is_no_commit_sha_before_reading_github() {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    assert_eq!(s.call(slot).code, 0);
    let long = "a".repeat(41);
    for head in ["../../contents", "abc12", long.as_str(), "1234567g"] {
        let argv = [
            "guard",
            "merge-head",
            "--project",
            KEY,
            "--repo",
            REPO,
            "--pr",
            "10",
            "--head",
            head,
        ];
        let ran = s.post_verb(ANN, &argv, "/work/checkout", None);
        assert_eq!(ran.code, 1, "{head}: {}{}", ran.out, ran.err);
        assert_eq!(
            ran.error(),
            format!(
                "guard merge-head: --head {head:?} is no commit sha: give 7 to 40 hex digits, as \
                 --match-head-commit pins"
            )
        );
    }
}
