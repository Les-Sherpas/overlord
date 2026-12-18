//! A slot's life through the verbs: ordered, attached, ready, called, merged, expired and requeued, cancelled; and what a
//! call refuses.

use super::*;

use crate::merge::facts::{HeadFacts, save_head_facts};
use crate::merge::slots::{PrNow, Settled, count_events, settle, settlement};
use overlord_core::github::PrState;

const LOW_RISK_REPO: &str = "Les-Sherpas/overlord";

impl Suite {
    /// What `head` of `REPO#pr` changes, as overlordd would have read it off GitHub.
    fn touches(&self, repo: &str, pr: i64, head: &str, files: &[&str]) {
        let facts = HeadFacts {
            patch_id: format!("patch-{pr}-{head}"),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            changed_lines: 10,
        };
        save_head_facts(&self.db(), KEY, repo, pr, head, &facts, &[], T0).unwrap();
    }

    /// `REPO#pr` ready on `head`, its files known, and approved: a slot the orchestrator may call.
    fn callable(&self, slug: &str, pr: i64, head: &str, files: &[&str], order: &[&str]) -> i64 {
        self.touches(REPO, pr, head, files);
        let slot = self.ready(slug, pr, head, order);
        assert_eq!(self.approve_pr(MAIN, pr, head).code, 0);
        slot
    }
}

#[test]
fn a_pull_request_whose_title_is_no_conventional_commit_is_neither_attached_nor_called() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    s.retitle(REPO, 10, "Merge slots: order early");
    let slot = s.order("fix-one", &[]).slot();
    let refused = s.attach(slot, 10);
    assert_eq!(refused.code, 1, "{}", refused.out);
    let error = refused.error();
    assert!(
        error.starts_with(&format!(
            "{STORED}#10's title \"Merge slots: order early\" is no Conventional Commit subject"
        )) && error.contains(&format!("`gh pr edit 10 --repo {STORED} --title")),
        "{error}"
    );
    assert_eq!(s.slot(slot).state.as_str(), "ordered");

    s.retitle(REPO, 10, "feat(merge): order early");
    assert_eq!(s.attach(slot, 10).code, 0);
    assert_eq!(s.update(slot, &["--ready"]).code, 0);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    // Retitled after the attach: the call reads the title again and calls nothing.
    s.retitle(REPO, 10, "Order early");
    let refused = s.call(slot);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().starts_with(&format!(
            "slot #1: {STORED}#10's title \"Order early\" is no Conventional Commit subject"
        )),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "ready");

    s.retitle(REPO, 10, "feat(merge)!: order early");
    let called = s.call(slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
    assert_eq!(called.json()["state"], "called");
}

#[test]
fn conventional_owners_unset_refuses_and_empty_means_none() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    s.retitle(REPO, 10, "Merge slots: order early");
    let slot = s.order("fix-one", &[]).slot();
    crate::store::stored::forget_value(&s.db(), KEY, "merge.conventional-owners").unwrap();
    let refused = s.attach(slot, 10);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .starts_with("set merge.conventional-owners: "),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "ordered");

    // Stored empty: no owner needs a Conventional Commit title.
    crate::store::stored::store_value(&s.db(), KEY, "merge.conventional-owners", "", T0).unwrap();
    assert_eq!(s.attach(slot, 10).code, 0);
    assert_eq!(s.update(slot, &["--ready"]).code, 0);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    crate::store::stored::forget_value(&s.db(), KEY, "merge.conventional-owners").unwrap();
    let refused = s.call(slot);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .starts_with("set merge.conventional-owners: "),
        "{}",
        refused.error()
    );
    crate::store::stored::store_value(&s.db(), KEY, "merge.conventional-owners", "", T0).unwrap();
    assert_eq!(s.call(slot).code, 0);
}

#[test]
fn a_slot_of_a_repository_ecluse_lands_is_never_called() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let slot = s.order("fix-one", &[]).slot();
    assert_eq!(s.attach(slot, 10).code, 0);
    assert_eq!(s.update(slot, &["--ready"]).code, 0);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    crate::store::stored::store_value(&s.db(), KEY, crate::merge::ecluse::REPOS, REPO, T0).unwrap();
    let refused = s.call(slot);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().contains("which écluse lands"),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "ready");
}

/// A slot ready and approved, its repository's lane read from `.github/ecluse.toml` on `main` as `answer` says.
fn ready_slot_with_lane_file(s: &Suite, answer: Result<&str, &str>) -> i64 {
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let slot = s.order("fix-one", &[]).slot();
    assert_eq!(s.attach(slot, 10).code, 0);
    assert_eq!(s.update(slot, &["--ready"]).code, 0);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    s.gh.set_file(REPO, crate::merge::ecluse::LANE_FILE, "main", answer);
    slot
}

#[test]
fn a_slot_of_a_repository_with_an_ecluse_file_on_its_default_branch_is_never_called() {
    let s = Suite::new();
    let slot = ready_slot_with_lane_file(&s, Ok("label = \"queue\"\n"));
    let refused = s.call(slot);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().contains("which écluse lands")
            && refused.error().contains(".github/ecluse.toml"),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "ready");
}

#[test]
fn a_slot_whose_ecluse_file_cannot_be_read_is_not_called() {
    let s = Suite::new();
    let slot = ready_slot_with_lane_file(&s, Err("gh: Server Error (HTTP 502)"));
    let refused = s.call(slot);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().contains("could not be read") && refused.error().contains("HTTP 502"),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "ready");
}

#[test]
fn a_slot_on_an_owner_without_a_gh_account_is_refused_naming_github_accounts() {
    let s = Suite::new();
    let refused = s.merge(
        Some(ANN),
        "order",
        &[
            "--slug",
            "fix-one",
            "--repo",
            "widgets/api",
            "--base",
            "main",
        ],
    );
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert_eq!(
        refused.error(),
        "no gh account for owner widgets: set github.accounts (owner=account, e.g. widgets=octocat)"
    );
    // An attached slot whose owner's entry is removed is refused at its call.
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let slot = s.order("fix-one", &[]).slot();
    assert_eq!(s.attach(slot, 10).code, 0);
    assert_eq!(s.update(slot, &["--ready"]).code, 0);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    crate::store::stored::forget_value(&s.db(), KEY, "github.accounts").unwrap();
    let refused = s.call(slot);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused.error().starts_with("no gh account for owner "),
        "{}",
        refused.error()
    );
    assert_eq!(s.slot(slot).state.as_str(), "ready");
}

#[test]
fn a_slot_goes_from_ordered_to_merged_through_attach_ready_and_a_call() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let slot = s.order("fix-one", &[]).slot();
    assert_eq!(s.slot(slot).state.as_str(), "ordered");

    let attached = s.attach(slot, 10);
    assert_eq!(attached.code, 0, "{}", attached.err);
    assert_eq!(s.slot(slot).state.as_str(), "preparing");
    // The gate is the session's to run: a slot that is not marked ready is not called.
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    let early = s.call(slot);
    assert_eq!(early.code, 1, "{}", early.err);
    assert_eq!(
        early.error(),
        "slot #1 is preparing: only a ready slot is called"
    );

    let ready = s.update(slot, &["--ready"]);
    assert_eq!(ready.code, 0, "{}", ready.err);
    assert_eq!(ready.json()["state"], "ready");
    let called = s.call(slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
    assert_eq!(called.json()["state"], "called");

    // GitHub shows the attached pull request merged: the slot settles `merged` and leaves the board.
    let db = s.db();
    let live = slot_of_no(&db, KEY, slot).unwrap().unwrap();
    let merged = PrNow {
        state: PrState::Merged,
        head: Some(SHA),
        ci: None,
    };
    let settled = settlement(&live, Some(merged), T0 + 600.0).unwrap();
    assert_eq!(settled, Settled::Merged { called: true });
    assert!(settle(&db, KEY, &live, &settled, T0 + 600.0).unwrap());
    assert_eq!(s.slot(slot).state.as_str(), "merged");
    assert_eq!(count_events(&db, KEY, slot, "merged").unwrap(), 1);
    assert_eq!(
        s.run_as(None, &["merge", "status", "--project", KEY])
            .out
            .trim(),
        "no merge slot is live"
    );
    let after = s.update(slot, &["--ready"]);
    assert_eq!(after.error(), "slot #1 is merged: no live slot to change");
    let kinds: Vec<String> = {
        let mut stmt = db
            .conn()
            .prepare("SELECT kind FROM merge_event WHERE workspace=?1 AND slot_no=?2 ORDER BY id")
            .unwrap();
        stmt.query_map(rusqlite::params![KEY, slot], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(kinds, ["ordered", "attached", "ready", "called", "merged"]);
}

#[test]
fn a_cancelled_slot_leaves_the_board_whatever_it_held_and_its_ticket_keeps_its_other_slots() {
    let s = Suite::new();
    let ordered = s.order("fix-one", &[]).slot();
    let ready = s.ready("fix-one", 10, SHA, &[]);
    assert_eq!(
        s.states(),
        [(1, "ordered".to_owned()), (2, "ready".to_owned())]
    );

    let foreign = s.merge(Some(REV), "cancel", &["--slot", "1"]);
    assert!(
        foreign.error().contains("belongs to Ann"),
        "{}",
        foreign.out
    );
    let cancelled = s.merge(
        Some(ANN),
        "cancel",
        &[
            "--slot",
            &ordered.to_string(),
            "--note",
            "no pull request after all",
        ],
    );
    assert_eq!(cancelled.code, 0, "{}", cancelled.err);
    assert_eq!(
        (&cancelled.json()["state"], &cancelled.json()["note"]),
        (&json!("cancelled"), &json!("no pull request after all"))
    );
    assert_eq!(s.states(), [(ready, "ready".to_owned())]);
    let told = s.told(&format!("prompt {ORCH} [merge] #1 {STORED} (ordered)"));
    assert!(
        told.iter().any(|t| t.contains("Ann cancelled slot #1")),
        "{told:?}"
    );
    // The main session cancels a ready one for its session, and a cancelled slot is never cancelled twice.
    assert_eq!(
        s.merge(Some(MAIN), "cancel", &["--slot", "2"]).json()["state"],
        "cancelled"
    );
    assert_eq!(
        s.cancel(2).error(),
        "slot #2 is cancelled: no live slot to change"
    );
    assert_eq!(s.board(), Vec::<Value>::new());
}

#[test]
fn slot_numbers_are_per_workspace_monotonic_and_never_reused() {
    let s = Suite::new();
    let db = s.db();
    init_workspace(
        &db,
        "/test/elsewhere",
        "Boss",
        T0,
        &WorkspaceFields::default(),
    )
    .unwrap();
    // A slot is a ticket's work: `Suite::new` holds `KEY`'s `fix-one`, and the other workspace needs its own.
    add(
        &db,
        "/test/elsewhere",
        &NewTicket {
            slug: "fix-one",
            title: "Fix one",
            body: "",
            session: None,
            repo: None,
            worktree: None,
            branch: None,
            opened_by: None,
        },
        T0,
    )
    .unwrap();
    let new = |key: &str| {
        crate::merge::slots::order(
            &db,
            key,
            &crate::merge::slots::NewOrder {
                repo: REPO,
                base: "main",
                default_base: "main",
                slug: "fix-one",
                session: ANN,
                branch: "feat/x",
                areas: &[],
                size: crate::merge::slots::Size::Medium,
                eta_minutes: None,
                depends: &[],
                note: None,
            },
            T0,
        )
        .unwrap()
        .slot_no
    };
    assert_eq!([new(KEY), new(KEY), new(KEY)], [1, 2, 3]);
    assert_eq!(new("/test/elsewhere"), 1);
    // The highest number cancelled is still taken: the next order is #4, so a number the board showed is one slot's.
    crate::merge::slots::cancel(&db, KEY, 3, None, T0 + 1.0).unwrap();
    assert_eq!(new(KEY), 4);
    assert_eq!(new("/test/elsewhere"), 2);
}

#[test]
fn only_the_orchestrator_calls_a_ready_slot_on_an_approved_current_head_once() {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    let at = ["--slot", "1"];

    for who in [ANN, MAIN, REV] {
        let refused = s.merge(Some(who), "call", &at);
        assert_eq!(refused.code, 1, "{who}: {}", refused.err);
        assert!(
            refused
                .error()
                .starts_with("only the orchestrator calls a merge slot"),
            "{who}: {}",
            refused.out
        );
    }
    let unreviewed = s.call(slot);
    assert!(
        unreviewed.error().contains("no approving verdict"),
        "{}",
        unreviewed.out
    );

    let approved = s.approve(MAIN, SHA);
    assert_eq!(approved.code, 0, "{}", approved.err);
    // GitHub's head moved since the slot was marked ready: the call waits for the session to refresh it.
    s.pr(REPO, 10, "OPEN", "main", HEAD2);
    let stale = s.call(slot);
    assert!(
        stale.error().contains("its head is now 2222222"),
        "{}",
        stale.out
    );
    s.pr(REPO, 10, "OPEN", "main", SHA);

    let called = s.merge(
        Some(ORCH),
        "call",
        &[&at[..], &["--ttl-minutes", "30"]].concat(),
    );
    assert_eq!(called.code, 0, "{} {}", called.out, called.err);
    assert_eq!(
        s.told(&format!("prompt {ANN} [fix-one] merge slot: ")),
        Vec::<String>::new(),
        "a call hands its session nothing to do: overlord lands it"
    );
    let t = called.json();
    assert_eq!(t["state"], "called");
    assert_eq!(
        t["expires_ts"].as_f64().unwrap() - t["called_ts"].as_f64().unwrap(),
        1800.0
    );
    let stored_ttl = || {
        crate::merge::slots::slot_of_no(&s.db(), KEY, slot)
            .unwrap()
            .unwrap()
            .call_ttl_minutes
    };
    assert_eq!(
        stored_ttl(),
        Some(30),
        "the land restarts the call for the TTL it named"
    );
    let twice = s.call(slot);
    assert!(twice.error().contains("is already called"), "{}", twice.out);
    for ttl in ["1", "1441"] {
        let extend = s.merge(
            Some(ORCH),
            "extend",
            &[&at[..], &["--ttl-minutes", ttl]].concat(),
        );
        assert_eq!(extend.code, 1, "{ttl}: {}", extend.out);
        assert!(
            extend.error().contains("--ttl-minutes takes 5 to 1440"),
            "{}",
            extend.out
        );
    }
    let extended = s.merge(Some(ORCH), "extend", &at);
    assert_eq!(extended.code, 0, "{}", extended.err);
    assert_eq!(extended.json()["state"], "called");
    assert_eq!(
        stored_ttl(),
        Some(20),
        "an extension with no --ttl-minutes names the workspace's, which the land then keeps"
    );
}

#[test]
fn an_ordered_slot_is_not_called_and_neither_is_one_whose_pull_request_is_not_ready() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let slot = s.order("fix-one", &[]).slot();
    let ordered = s.call(slot);
    assert_eq!(ordered.code, 1, "{}", ordered.err);
    assert!(
        ordered
            .error()
            .starts_with("slot #1 holds no pull request yet"),
        "{}",
        ordered.out
    );
    assert_eq!(s.attach(slot, 10).code, 0);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    assert_eq!(
        s.call(slot).error(),
        "slot #1 is preparing: only a ready slot is called"
    );
    assert_eq!(s.states(), [(1, "preparing".to_owned())]);
}

/// The base point `HEAD2` was rebased onto.
const ONTO: &str = "0000000000000000000000000000000000000001";

fn diff_of(file: &str, hunk: &str, body: &str) -> String {
    format!("diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n{hunk}\n{body}")
}

impl Suite {
    /// `#10` ready on `SHA`, what it changes read, approved by the main session; then pushed as `HEAD2`, the same
    /// patch rebased onto `ONTO`, whose base changed `base_change` since `SHA`'s base point. The push's
    /// `merge update --head`.
    fn rebase_pushed(&self, new_patch: &str, base_change: &str) -> (i64, Ran) {
        let patch = diff_of("src/a.rs", "@@ -1,3 +1,3 @@", " a\n-b\n+B\n c\n");
        self.gh.set_diff("main", SHA, &patch);
        let slot = self.ready("fix-one", 10, SHA, &[]);
        assert_eq!(self.approve(MAIN, SHA).code, 0);
        self.gh.set_diff("main", HEAD2, new_patch);
        self.gh.set_merge_base("main", HEAD2, ONTO);
        self.gh.set_diff(ONTO, SHA, &patch);
        self.gh.set_diff(SHA, ONTO, base_change);
        self.pr(REPO, 10, "OPEN", "main", HEAD2);
        let pushed = self.update(slot, &["--head", HEAD2]);
        assert_eq!(pushed.code, 0, "{}", pushed.err);
        (slot, pushed)
    }

    fn asks_on(&self, sha: &str) -> i64 {
        self.db()
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM review_requests WHERE pr=10 AND sha=?1",
                [sha],
                |r| r.get(0),
            )
            .unwrap()
    }
}

#[test]
fn a_clean_rebase_pushed_keeps_the_approval_and_asks_the_pool_nothing() {
    let s = Suite::new();
    // The base gained lines at the top of the file, one unchanged line above the PR's: the patch replays, its hunk
    // merely moved down.
    let moved = diff_of("src/a.rs", "@@ -7,3 +7,3 @@", " a\n-b\n+B\n c\n");
    let above = diff_of("src/a.rs", "@@ -0,0 +1,6 @@", "+1\n+2\n+3\n+4\n+5\n+6\n");
    let (slot, pushed) = s.rebase_pushed(&moved, &above);
    assert_eq!(
        pushed.json()["review"],
        json!(format!("approved ({}, as {})", &HEAD2[..7], &SHA[..7]))
    );
    assert_eq!(s.asks_on(HEAD2), 0, "no review is asked of the pool");
    assert_eq!(s.update(slot, &["--ready"]).json()["state"], "ready");
    assert_eq!(
        s.call(slot).code,
        0,
        "the approval carried over is the call's"
    );
}

#[test]
fn a_push_whose_patch_changed_asks_the_pool_again() {
    let s = Suite::new();
    let edited = diff_of("src/a.rs", "@@ -1,3 +1,3 @@", " a\n-b\n+B2\n c\n");
    let below = diff_of("src/a.rs", "@@ -20 +20,2 @@", " z\n+1\n");
    let (slot, pushed) = s.rebase_pushed(&edited, &below);
    assert_eq!(pushed.json()["review"], json!("waiting for a reviewer"));
    assert_eq!(s.asks_on(HEAD2), 1);
    assert_eq!(s.update(slot, &["--ready"]).json()["state"], "ready");
    assert!(
        s.call(slot)
            .error()
            .contains("no approving verdict on 2222222")
    );
}

#[test]
fn a_rebase_that_conflicted_asks_the_pool_again_though_the_patch_is_the_same() {
    let s = Suite::new();
    // The base changed the line right after the PR's: git stopped there, and the resolution kept the PR's lines.
    let same = diff_of("src/a.rs", "@@ -1,3 +1,3 @@", " a\n-b\n+B\n c\n");
    let next_line = diff_of("src/a.rs", "@@ -3 +3 @@", "-c\n+c2\n");
    let (slot, pushed) = s.rebase_pushed(&same, &next_line);
    assert_eq!(pushed.json()["review"], json!("waiting for a reviewer"));
    assert_eq!(s.asks_on(HEAD2), 1);
    assert_eq!(s.update(slot, &["--ready"]).json()["state"], "ready");
    assert!(
        s.call(slot)
            .error()
            .contains("no approving verdict on 2222222")
    );
}

#[test]
fn a_push_sends_a_ready_slot_back_to_preparing_on_its_new_head() {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    s.pr(REPO, 10, "OPEN", "main", HEAD2);
    let pushed = s.update(slot, &["--head", HEAD2]);
    assert_eq!(pushed.code, 0, "{}", pushed.err);
    assert_eq!(
        (&pushed.json()["state"], &pushed.json()["head"]),
        (&json!("preparing"), &json!(HEAD2))
    );
    assert_eq!(
        s.call(slot).error(),
        "slot #1 is preparing: only a ready slot is called"
    );
    // Its gate green on the new head, the slot is ready; the review of that head is still to come.
    assert_eq!(s.update(slot, &["--ready"]).json()["state"], "ready");
    assert!(
        s.call(slot)
            .error()
            .contains("no approving verdict on 2222222"),
        "the old head's verdict is not the new head's"
    );
    let unattached = s.order("fix-two", &[]).slot();
    let early = s.update(unattached, &["--head", HEAD3]);
    assert!(
        early.error().contains("holds no pull request yet"),
        "{}",
        early.out
    );
}

#[test]
fn a_short_head_of_the_same_commit_is_completed_and_keeps_the_slot_ready_and_its_review() {
    let s = Suite::new();
    let slot = s.callable("fix-one", 10, SHA, &["src/a.rs"], &[]);
    let short = s.update(slot, &["--head", &SHA[..7]]);
    assert_eq!(short.code, 0, "{}", short.err);
    assert_eq!(
        (&short.json()["state"], &short.json()["head"]),
        (&json!("ready"), &json!(SHA))
    );
    let upper = s.update(slot, &["--head", &SHA.to_uppercase()]);
    assert_eq!(upper.json()["state"], "ready", "{}", upper.err);
    let db = s.db();
    assert_eq!(count_events(&db, KEY, slot, "head-moved").unwrap(), 0);
    let live = slot_of_no(&db, KEY, slot).unwrap().unwrap();
    let open = PrNow {
        state: PrState::Open,
        head: Some(SHA),
        ci: None,
    };
    assert_eq!(settlement(&live, Some(open), T0 + 60.0), None);
    drop(db);
    let called = s.call(slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
}

#[test]
fn a_head_that_is_no_sha_or_not_the_pull_requests_is_refused() {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    let placeholder = s.update(slot, &["--head", "placeholder"]);
    assert_eq!(placeholder.code, 1, "{}", placeholder.out);
    assert!(
        placeholder.error().contains("not \"placeholder\""),
        "{}",
        placeholder.out
    );
    let elsewhere = s.update(slot, &["--head", &HEAD2[..7]]);
    assert_eq!(elsewhere.code, 1, "{}", elsewhere.out);
    assert!(
        elsewhere.error().contains(&format!(
            "{STORED}#10's head on GitHub is \"{SHA}\", not 2222222"
        )),
        "{}",
        elsewhere.out
    );
    assert_eq!(
        (s.slot(slot).head_sha, s.slot(slot).state.as_str()),
        (SHA.to_owned(), "ready")
    );
}

#[test]
fn a_stored_short_or_placeholder_head_is_completed_without_a_new_review() {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    let db = s.db();
    reassign_reviewer(&db, KEY, slot, Some(REV), T0).unwrap();
    let open = PrNow {
        state: PrState::Open,
        head: Some(SHA),
        ci: None,
    };
    for stored in [&SHA[..7], "placeholder", ""] {
        db.conn()
            .execute(
                "UPDATE merge_slot SET head_sha=?1 WHERE workspace=?2 AND slot_no=?3",
                (stored, KEY, slot),
            )
            .unwrap();
        let live = slot_of_no(&db, KEY, slot).unwrap().unwrap();
        let settled = settlement(&live, Some(open), T0 + 60.0).unwrap();
        assert_eq!(
            settled,
            Settled::HeadCompleted { to: SHA.to_owned() },
            "{stored:?}"
        );
        assert!(settle(&db, KEY, &live, &settled, T0 + 60.0).unwrap());
        let after = slot_of_no(&db, KEY, slot).unwrap().unwrap();
        assert_eq!(
            (
                after.head_sha.as_str(),
                after.state.as_str(),
                after.reviewer.as_deref()
            ),
            (SHA, "ready", Some(REV)),
            "{stored:?}"
        );
    }
    assert_eq!(count_events(&db, KEY, slot, "head-completed").unwrap(), 3);
    assert_eq!(count_events(&db, KEY, slot, "head-moved").unwrap(), 0);
}

#[test]
fn a_real_move_settles_head_moved_drops_the_reviewer_and_asks_the_review_again() {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    let db = s.db();
    reassign_reviewer(&db, KEY, slot, Some(REV), T0).unwrap();
    let live = slot_of_no(&db, KEY, slot).unwrap().unwrap();
    let moved = PrNow {
        state: PrState::Open,
        head: Some(HEAD2),
        ci: None,
    };
    let settled = settlement(&live, Some(moved), T0 + 60.0).unwrap();
    assert_eq!(
        settled,
        Settled::HeadMoved {
            from: SHA.to_owned(),
            to: HEAD2.to_owned()
        }
    );
    assert!(settle(&db, KEY, &live, &settled, T0 + 60.0).unwrap());
    let after = slot_of_no(&db, KEY, slot).unwrap().unwrap();
    assert_eq!(
        (
            after.head_sha.as_str(),
            after.state.as_str(),
            after.reviewer.as_deref()
        ),
        (HEAD2, "preparing", None)
    );
    let gate = crate::merge::slots::review_gate(&db, KEY, REPO).unwrap();
    assert!(crate::merge::slots::ask_review(&db, KEY, &after, gate, T0 + 61.0).unwrap());
    // GitHub showing no full sha settles nothing.
    let blank = PrNow {
        state: PrState::Open,
        head: Some(""),
        ci: None,
    };
    assert_eq!(settlement(&after, Some(blank), T0 + 62.0), None);
}

#[test]
fn a_settlement_writes_its_state_note_and_event_only_on_the_row_it_read() {
    use crate::merge::slots::SlotState;
    let s = Suite::new();
    let red = s.ready("fix-one", 10, SHA, &[]);
    let closed = s.ready("fix-two", 11, HEAD2, &[]);
    let db = s.db();
    let live = slot_of_no(&db, KEY, red).unwrap().unwrap();
    let checks = vec![overlord_core::github::CiCheck {
        name: "test".to_owned(),
        ..Default::default()
    }];
    let ci_red = Settled::CiRed {
        head: SHA.to_owned(),
        checks: checks.clone(),
    };
    assert!(settle(&db, KEY, &live, &ci_red, T0 + 60.0).unwrap());
    let after = slot_of_no(&db, KEY, red).unwrap().unwrap();
    let phase_ts: Option<f64> = db
        .conn()
        .query_row(
            "SELECT phase_ts FROM merge_slot WHERE workspace=?1 AND slot_no=?2",
            rusqlite::params![KEY, red],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        (after.state, after.note.clone(), phase_ts, after.updated_ts),
        (
            SlotState::Preparing,
            Some(format!(
                "CI red on {}: {}",
                crate::sha::short(SHA),
                crate::merge::ci::names(&checks)
            )),
            Some(T0 + 60.0),
            T0 + 60.0
        )
    );
    assert_eq!(count_events(&db, KEY, red, "ci-red").unwrap(), 1);
    // The row `live` read has changed since: a second settlement from it writes nothing.
    assert!(!settle(&db, KEY, &live, &Settled::Expired, T0 + 70.0).unwrap());
    assert_eq!(
        slot_of_no(&db, KEY, red).unwrap().unwrap().state,
        SlotState::Preparing
    );
    assert_eq!(count_events(&db, KEY, red, "expired").unwrap(), 0);

    let live = slot_of_no(&db, KEY, closed).unwrap().unwrap();
    assert!(settle(&db, KEY, &live, &Settled::Closed, T0 + 80.0).unwrap());
    let after = slot_of_no(&db, KEY, closed).unwrap().unwrap();
    assert_eq!(
        (after.state, after.note, after.head_sha.as_str()),
        (SlotState::Cancelled, None, HEAD2)
    );
    assert!(crate::merge::slots::event_logged(&db, KEY, closed, "closed-outside", HEAD2).unwrap());
}

#[test]
fn a_call_waits_for_the_slots_it_depends_on_to_merge() {
    let s = Suite::new();
    let first = s.callable("fix-one", 10, SHA, &["a.rs"], &[]);
    let second = s.callable(
        "fix-two",
        11,
        HEAD2,
        &["b.rs"],
        &["--depends", &first.to_string()],
    );
    let waiting = s.call(second);
    assert_eq!(waiting.code, 1, "{}", waiting.err);
    assert_eq!(
        waiting.error(),
        "slot #2 must land after slot #1 (ready): call it once that one merged, or `merge waive` the dependency"
    );
    assert_eq!(s.call(first).code, 0);
    assert!(
        s.call(second)
            .error()
            .contains("must land after slot #1 (called)"),
        "a call in flight is not a merge"
    );
    let db = s.db();
    let live = slot_of_no(&db, KEY, first).unwrap().unwrap();
    assert!(
        settle(
            &db,
            KEY,
            &live,
            &Settled::Merged { called: true },
            T0 + 60.0
        )
        .unwrap()
    );
    let released = s.call(second);
    assert_eq!(released.code, 0, "{}{}", released.out, released.err);
    // A pull request whose body says it depends on another is never called beside a slot of its lane.
    let third = s.callable("fix-one", 12, HEAD3, &["c.rs"], &[]);
    s.pr_body(REPO, 12, "OPEN", "main", HEAD3, "Depends on #11");
    let beside = s.call(third);
    assert!(
        beside
            .error()
            .contains("its pull request names one it depends on"),
        "{}",
        beside.out
    );
}

#[test]
fn the_orchestrator_never_calls_its_own_slot() {
    let s = Suite::new();
    ready_slot(
        &s.db(),
        KEY,
        &ReadySlot {
            repo: REPO,
            base: "main",
            pr: 10,
            slug: "fix-one",
            session: ORCH,
            head: SHA,
        },
        T0,
    );
    s.pr(REPO, 10, "OPEN", "main", SHA);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    let own = s.call(1);
    assert_eq!(own.code, 1, "{}", own.err);
    assert!(own.error().contains("orchestrator's own"), "{}", own.out);
}

#[test]
fn revoke_is_the_orchestrator_s_the_main_session_s_or_the_user_s_and_a_revoked_slot_is_ready_again_on_a_new_mark()
 {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    let not_called = s.merge(Some(ORCH), "revoke", &["--slot", "1", "--reason", "x"]);
    assert!(
        not_called.error().contains("only a called slot is revoked"),
        "{}",
        not_called.out
    );
    assert_eq!(s.call(slot).code, 0);
    let worker = s.merge(Some(ANN), "revoke", &["--slot", "1", "--reason", "x"]);
    assert_eq!(worker.code, 1, "{}", worker.err);
    assert!(
        worker
            .error()
            .starts_with("only the orchestrator revokes a call"),
        "{}",
        worker.out
    );
    let user = s.merge(None, "revoke", &["--slot", "1", "--reason", "base CI red"]);
    assert_eq!(user.code, 0, "{}", user.err);
    assert_eq!(
        (&user.json()["state"], &user.json()["note"]),
        (&json!("expired"), &json!("base CI red"))
    );
    let told = s.told(&format!("prompt {ANN} [fix-one] merge slot: "));
    assert!(
        told.last()
            .unwrap()
            .contains("slot #1's call is revoked by the user: base CI red"),
        "{told:?}"
    );
    assert_eq!(s.update(slot, &["--ready"]).json()["state"], "ready");
}

#[test]
fn two_slots_of_a_lane_are_called_together_only_when_they_change_disjoint_files() {
    let s = Suite::new();
    let first = s.callable("fix-one", 10, SHA, &["src/a.rs", "src/shared.rs"], &[]);
    let second = s.callable("fix-two", 11, HEAD2, &["src/b.rs"], &[]);
    let shares = s.callable("fix-one", 12, HEAD3, &["src/shared.rs"], &[]);
    // Its files were never read: overlord cannot tell it apart from the called one.
    s.pr_body(REPO, 13, "OPEN", "main", &head(13), "Ticket: fix-two\n");
    let unread = {
        let slot = s.order("fix-two", &[]).slot();
        assert_eq!(s.attach(slot, 13).code, 0);
        assert_eq!(s.update(slot, &["--ready"]).code, 0);
        assert_eq!(s.approve_pr(MAIN, 13, &head(13)).code, 0);
        slot
    };
    assert_eq!(
        s.db()
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM merge_head_facts WHERE pr=13",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );

    assert_eq!(s.call(first).code, 0);
    let beside = s.call(second);
    assert_eq!(beside.code, 0, "{}{}", beside.out, beside.err);
    let conflict = s.call(shares);
    assert_eq!(conflict.code, 1, "{}", conflict.err);
    assert_eq!(
        conflict.error(),
        "slot #3 cannot be called beside #1: both change src/shared.rs; call it once that slot merged or was revoked"
    );
    let blind = s.call(unread);
    assert!(
        blind.error().contains("changes are not read yet"),
        "{}",
        blind.out
    );
    assert_eq!(
        s.states(),
        [
            (first, "called".to_owned()),
            (second, "called".to_owned()),
            (shares, "ready".to_owned()),
            (unread, "ready".to_owned())
        ]
    );
}

#[test]
fn a_called_slot_s_areas_do_not_keep_apart_a_slot_whose_files_differ_but_shared_files_do() {
    let s = Suite::new();
    let first = s.callable(
        "fix-one",
        10,
        SHA,
        &["crates/overlord/src/merge/a.rs", "openapi.json"],
        &["--areas", "crates"],
    );
    let near = s.callable(
        "fix-two",
        11,
        HEAD2,
        &["crates/overlord/src/merge/slots.rs"],
        &["--areas", "crates/overlord/src/merge/slots.rs"],
    );
    let shares = s.callable(
        "fix-one",
        12,
        HEAD3,
        &["openapi.json"],
        &["--areas", "docs"],
    );
    assert_eq!(s.call(first).code, 0);
    let beside = s.call(near);
    assert_eq!(beside.code, 0, "{}{}", beside.out, beside.err);
    let refused = s.call(shares);
    assert_eq!(refused.code, 1, "{}", refused.err);
    assert_eq!(
        refused.error(),
        "slot #3 cannot be called beside #1: both change openapi.json; call it once that slot merged or was revoked"
    );
}

/// A ready slot of `acme/app` (open on `main` at `SHA`) and the suite it lives in, `merge.auto-merge` set to `mode`.
fn ready_under(mode: &str) -> (Suite, i64) {
    let s = Suite::new();
    let db = s.db();
    crate::store::stored::store_value(&db, KEY, "merge.auto-merge", mode, T0).unwrap();
    let slot = ready_slot(
        &db,
        KEY,
        &ReadySlot {
            repo: REPO,
            base: "main",
            pr: 5,
            slug: "fix-one",
            session: ANN,
            head: SHA,
        },
        T0,
    );
    s.pr(REPO, 5, "OPEN", "main", SHA);
    assert_eq!(s.approve_pr(MAIN, 5, SHA).code, 0);
    (s, slot.slot_no)
}

#[test]
fn auto_merge_no_calls_no_slot() {
    let (s, slot) = ready_under("no");
    let held = s.call(slot);
    assert_eq!(held.code, 1, "{}", held.err);
    assert_eq!(
        held.error(),
        "merge.auto-merge is no: slot #1 waits for the user, who sets it to yes or ask"
    );
    assert_eq!(s.slot(slot).state.as_str(), "ready");
}

#[test]
fn auto_merge_yes_calls_a_ready_slot_whatever_its_repo_and_base() {
    let (s, slot) = ready_under("yes");
    let called = s.call(slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
    assert_eq!(s.slot(slot).state.as_str(), "called");
}

#[test]
fn auto_merge_ask_calls_a_slot_only_once_the_user_approved_it_and_asks_again_after_each_call() {
    let (s, slot) = ready_under("ask");
    let asked = s.call(slot);
    assert_eq!(asked.code, 1, "{}", asked.err);
    assert!(
        asked.error().starts_with(&format!(
             "merge.auto-merge is ask: slot #1 is called once the user approved it; message the main session a \
             `QUESTION:` naming {STORED}#5, its base main and no deploy listed for it"

        )),
        "{}",
        asked.out
    );
    // Only the main session or the user approves: the orchestrator and the slot's own session cannot.
    for who in [ORCH, ANN] {
        let refused = s.merge(Some(who), "approve", &["--slot", &slot.to_string()]);
        assert_eq!(refused.code, 1, "{who}: {}{}", refused.out, refused.err);
        assert_eq!(s.slot(slot).state.as_str(), "ready");
    }
    let waiting = s.merge(Some(MAIN), "approve", &["--slot", &slot.to_string()]);
    assert_eq!(waiting.code, 2, "{}{}", waiting.out, waiting.err);
    assert!(waiting.json()["approval"].is_i64(), "{}", waiting.out);
    assert_eq!(
        s.call(slot).code,
        1,
        "no slot approval before the user approves the verb"
    );
    let approved = s.merge_approved(Some(MAIN), "approve", &["--slot", &slot.to_string()]);
    assert_eq!(approved.code, 0, "{}{}", approved.out, approved.err);
    let called = s.call(slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);

    // The approval was spent by the call: a call that ran out needs a new one.
    let db = s.db();
    crate::merge::slots::revoke(&db, KEY, slot, "stuck", T0 + 10.0).unwrap();
    crate::merge::slots::refresh(
        &db,
        KEY,
        slot,
        &crate::merge::slots::Update {
            ready: true,
            ..Default::default()
        },
        T0 + 11.0,
    )
    .unwrap();
    let again = s.call(slot);
    assert_eq!(again.code, 1, "{}", again.err);
    assert!(
        again.error().starts_with("merge.auto-merge is ask"),
        "{}",
        again.out
    );
}

/// `merge.deploys` set to `patterns`, after [`ready_under`] stored `deploys-ask`.
fn deploys_listing(s: &Suite, patterns: &str) {
    crate::store::stored::store_value(&s.db(), KEY, "merge.deploys", patterns, T0).unwrap();
}

#[test]
fn deploys_ask_calls_a_slot_of_a_repo_merge_deploys_does_not_list_without_an_approval() {
    let (s, slot) = ready_under("deploys-ask");
    deploys_listing(&s, "alice-dev/other, bob/*");
    let called = s.call(slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
    assert_eq!(s.slot(slot).state.as_str(), "called");
}

#[test]
fn deploys_ask_holds_a_slot_of_a_repo_merge_deploys_names_until_the_user_approved_it() {
    let (s, slot) = ready_under("deploys-ask");
    deploys_listing(&s, STORED);
    let asked = s.call(slot);
    assert_eq!(asked.code, 1, "{}", asked.err);
    assert!(
        asked.error().starts_with(&format!(
            "merge.auto-merge is deploys-ask and merge.deploys lists its repository: slot #1 is called once the user \
             approved it; message the main session a `QUESTION:` naming {STORED}#5, its base main and a merge there \
             deploys"
        )),
        "{}",
        asked.err
    );
    assert_eq!(s.slot(slot).state.as_str(), "ready");
    assert!(crate::merge::slots::ready_held_by_policy(&s.db(), KEY, slot).unwrap());
    let approved = s.merge_approved(Some(MAIN), "approve", &["--slot", &slot.to_string()]);
    assert_eq!(approved.code, 0, "{}{}", approved.out, approved.err);
    let called = s.call(slot);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
}

#[test]
fn deploys_ask_holds_every_repo_of_an_owner_merge_deploys_lists_with_a_star() {
    let (s, slot) = ready_under("deploys-ask");
    deploys_listing(&s, "Alice-Dev/*");
    let asked = s.call(slot);
    assert_eq!(asked.code, 1, "{}", asked.err);
    assert!(
        asked.error().starts_with("merge.auto-merge is deploys-ask"),
        "{}",
        asked.err
    );
    assert_eq!(s.slot(slot).state.as_str(), "ready");
}

#[test]
fn under_deploys_ask_an_approval_is_refused_for_a_repo_that_does_not_deploy() {
    let (s, slot) = ready_under("deploys-ask");
    let refused = s.merge_approved(Some(MAIN), "approve", &["--slot", &slot.to_string()]);
    assert_eq!(refused.code, 1, "{}", refused.err);
    assert_eq!(
        refused.error(),
        format!(
            "merge.auto-merge is deploys-ask and merge.deploys does not list {STORED}: its slots are called \
             without an approval"
        )
    );
    assert!(!crate::merge::slots::ready_held_by_policy(&s.db(), KEY, slot).unwrap());
}

#[test]
fn an_approval_is_refused_unless_auto_merge_is_ask_and_the_slot_is_ready() {
    let (s, slot) = ready_under("yes");
    let args = ["--slot", &slot.to_string()];
    let wrong_mode = s.merge_approved(Some(MAIN), "approve", &args);
    assert_eq!(wrong_mode.code, 1, "{}", wrong_mode.err);
    assert_eq!(
        wrong_mode.error(),
        "merge.auto-merge is yes: only `ask` waits for an approval"
    );
    crate::store::stored::store_value(&s.db(), KEY, "merge.auto-merge", "ask", T0).unwrap();
    crate::merge::slots::cancel(&s.db(), KEY, slot, None, T0 + 1.0).unwrap();
    let gone = s.merge_approved(Some(MAIN), "approve", &args);
    assert_eq!(gone.code, 1, "{}", gone.err);
}

#[test]
fn a_slot_whose_base_is_not_the_default_branch_is_called_by_the_same_rule() {
    let (s, slot) = ready_under("ask");
    s.pr(REPO, 5, "OPEN", "release", SHA);
    s.db()
        .conn()
        .execute(
            "UPDATE merge_slot SET base='release' WHERE slot_no=?1",
            [slot],
        )
        .unwrap();
    assert_eq!(s.call(slot).code, 1);
    assert_eq!(
        s.merge_approved(Some(MAIN), "approve", &["--slot", &slot.to_string()])
            .code,
        0
    );
    assert_eq!(s.call(slot).code, 0);
}

#[test]
fn a_call_past_its_deadline_expires_and_the_session_marking_it_ready_again_keeps_its_place() {
    let s = Suite::new();
    let early = s.ready("fix-one", 10, SHA, &[]);
    let later = s.ready("fix-two", 11, HEAD2, &[]);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    let called = s.merge(
        Some(ORCH),
        "call",
        &["--slot", &early.to_string(), "--ttl-minutes", "30"],
    );
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
    let ordered_ts = s.slot(early).ordered_ts;
    let expires = s.slot(early).expires_ts.unwrap();

    let db = s.db();
    let live = slot_of_no(&db, KEY, early).unwrap().unwrap();
    let open = |head| PrNow {
        state: PrState::Open,
        head: Some(head),
        ci: None,
    };
    assert_eq!(settlement(&live, Some(open(SHA)), expires - 1.0), None);
    let settled = settlement(&live, Some(open(SHA)), expires + 1.0).unwrap();
    assert_eq!(settled, Settled::Expired);
    assert!(settle(&db, KEY, &live, &settled, expires + 1.0).unwrap());
    assert_eq!(s.slot(early).state.as_str(), "expired");
    assert_eq!(count_events(&db, KEY, early, "expired").unwrap(), 1);
    let plan = s
        .run_as(None, &["merge", "plan", "--project", KEY, "--json"])
        .json();
    let place = plan["places"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["slot"] == early)
        .unwrap();
    assert_eq!(place["state"], "expired");
    assert!(
        place["waiting"]
            .as_str()
            .unwrap()
            .contains("marks it ready again"),
        "{place}"
    );
    assert!(
        !plan["callable"].as_array().unwrap().contains(&json!(early)),
        "an expired call is not callable until it is ready again"
    );
    let not_ready = s.call(early);
    assert_eq!(
        not_ready.error(),
        "slot #1 is expired: only a ready slot is called"
    );

    // Ready again on its head: the slot keeps its age, so it goes ahead of the slot ordered after it.
    let requeued = s.update(early, &["--ready"]);
    assert_eq!(requeued.code, 0, "{}{}", requeued.out, requeued.err);
    assert_eq!(requeued.json()["state"], "ready");
    assert_eq!(s.slot(early).ordered_ts, ordered_ts);
    let plan = s
        .run_as(None, &["merge", "plan", "--project", KEY, "--json"])
        .json();
    assert_eq!(plan["callable"], json!([early, later]));
    assert_eq!(s.call(early).code, 0);
}

#[test]
fn a_low_risk_head_is_called_before_its_review() {
    let s = Suite::new();
    crate::store::stored::store_value(&s.db(), KEY, "merge.async_review.repos", LOW_RISK_REPO, T0)
        .unwrap();
    let call = |s: &Suite, pr: i64, head: &str, files: &[&str]| {
        s.touches(LOW_RISK_REPO, pr, head, files);
        s.pr_body(LOW_RISK_REPO, pr, "OPEN", "main", head, "Ticket: fix-one\n");
        let ordered = s.merge(
            Some(ANN),
            "order",
            &["--slug", "fix-one", "--repo", LOW_RISK_REPO],
        );
        let slot = ordered.slot();
        let pr_arg = pr.to_string();
        let attached = s.merge(
            Some(ANN),
            "attach",
            &["--slot", &slot.to_string(), "--pr", &pr_arg],
        );
        assert_eq!(attached.code, 0, "{}{}", attached.out, attached.err);
        assert_eq!(s.update(slot, &["--ready"]).code, 0);
        s.call(slot)
    };
    let guarded = call(&s, 5, SHA, &["crates/overlord/src/merge/slots.rs"]);
    assert_eq!(guarded.code, 1, "{}", guarded.err);
    assert!(
        guarded.error().contains("no approving verdict"),
        "{}",
        guarded.out
    );
    let docs = call(&s, 6, HEAD2, &["docs/design/note.md"]);
    assert_eq!(docs.code, 0, "{}{}", docs.out, docs.err);
    assert_eq!(docs.json()["async_review"], json!(true));
    assert_eq!(docs.json()["state"], "called");
}

#[test]
fn a_call_is_not_held_back_by_an_overlapping_slot_that_holds_no_pull_request() {
    let s = Suite::new();
    let idle = s
        .order(
            "fix-one",
            &["--areas", "crates/overlord", "--size", "large"],
        )
        .slot();
    s.touches(REPO, 10, SHA, &["crates/overlord/src/prompts/mod.rs"]);
    let ready = s.ready(
        "fix-two",
        10,
        SHA,
        &["--areas", "crates/overlord/src/prompts", "--size", "small"],
    );
    assert_eq!(s.approve(MAIN, SHA).code, 0);

    let called = s.call(ready);
    assert_eq!(called.code, 0, "{}{}", called.out, called.err);
    assert_eq!(called.json()["state"], "called");
    assert_eq!(s.slot(idle).state.as_str(), "ordered");
}

#[test]
fn update_depends_with_no_value_clears_them_and_the_slot_is_called() {
    let s = Suite::new();
    let first = s.order("fix-one", &[]).slot();
    s.touches(REPO, 10, SHA, &["a.rs"]);
    let second = s.ready("fix-two", 10, SHA, &["--depends", &first.to_string()]);
    assert_eq!(s.approve(MAIN, SHA).code, 0);
    assert_eq!(s.slot(second).depends, [first]);
    assert!(
        s.call(second)
            .error()
            .contains("must land after slot #1 (ordered)")
    );

    // A bare number replaces them; `--depends=` and an empty `--depends ""` name the empty list.
    let kept = s.update(second, &["--depends", &first.to_string()]);
    assert_eq!(kept.json()["depends"], json!([first]));
    let cleared = s.update(second, &["--depends="]);
    assert_eq!(cleared.code, 0, "{}{}", cleared.out, cleared.err);
    assert_eq!(cleared.json()["depends"], json!([]));
    assert_eq!(s.slot(second).depends, Vec::<i64>::new());
    let again = s.update(second, &["--depends", &first.to_string()]);
    assert_eq!(again.json()["depends"], json!([first]));
    let blank = s.update(second, &["--depends", ""]);
    assert_eq!(blank.json()["depends"], json!([]));
    assert_eq!(s.call(second).code, 0);
}

#[test]
fn an_overlap_never_becomes_a_stored_dependency() {
    let s = Suite::new();
    let idle = s.order("fix-one", &["--areas", "crates/overlord"]).slot();
    let ready = s.ready(
        "fix-two",
        10,
        SHA,
        &["--areas", "crates/overlord/src/merge"],
    );
    assert_eq!(s.slot(idle).depends, Vec::<i64>::new());
    assert_eq!(s.slot(ready).depends, Vec::<i64>::new());
    assert_eq!(
        s.board()
            .iter()
            .map(|b| b["depends"].clone())
            .collect::<Vec<_>>(),
        [json!([]), json!([])]
    );
}

#[test]
fn the_orchestrator_waives_a_dependency_with_a_reason_that_is_logged_and_told_to_its_session() {
    let s = Suite::new();
    let holder = s.order("fix-one", &[]).slot();
    s.touches(REPO, 10, SHA, &["a.rs"]);
    let waiting = s.ready("fix-two", 10, SHA, &["--depends", &holder.to_string()]);
    assert_eq!(s.approve(MAIN, SHA).code, 0);

    let args = [
        "--slot",
        &waiting.to_string(),
        "--reason",
        "its holder stalled",
    ];
    // A builder session cannot waive: only the orchestrator, the main session and the user.
    let refused = s.merge(Some(ANN), "waive", &args);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert_eq!(s.slot(waiting).depends, [holder]);
    // `--reason` is required: clap refuses the call before the verb reads it.
    let no_reason = s.merge(Some(ORCH), "waive", &["--slot", &waiting.to_string()]);
    assert_ne!(no_reason.code, 0);
    assert!(no_reason.err.contains("--reason"), "{}", no_reason.err);

    let nothing = s.merge(
        Some(ORCH),
        "waive",
        &[
            "--slot",
            &waiting.to_string(),
            "--dependency",
            "9",
            "--reason",
            "x",
        ],
    );
    assert_eq!(
        nothing.error(),
        format!("slot #{waiting} does not depend on slot #9")
    );

    let waived = s.merge(Some(ORCH), "waive", &args);
    assert_eq!(waived.code, 0, "{}{}", waived.out, waived.err);
    assert_eq!(waived.json()["waived"], json!([holder]));
    assert_eq!(s.slot(waiting).depends, Vec::<i64>::new());
    let told = s.told(&format!("prompt {ANN} "));
    assert!(
        told.iter()
            .any(|t| t.contains("waived slot #2's dependency on #1: its holder stalled")),
        "{told:?}"
    );
    let logged: Vec<(String, String)> = {
        let db = s.db();
        let mut stmt = db
            .conn()
            .prepare("SELECT kind, detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind='dependency-waived'")
            .unwrap();
        stmt.query_map(rusqlite::params![KEY, waiting], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    };
    assert_eq!(
        logged,
        [(
            "dependency-waived".to_owned(),
            "#1: its holder stalled".to_owned()
        )]
    );
    assert_eq!(
        s.merge(Some(ORCH), "waive", &args).code,
        1,
        "nothing left to waive"
    );
    assert_eq!(s.call(waiting).code, 0);
}
