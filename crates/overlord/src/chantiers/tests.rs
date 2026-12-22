#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The chantiers markdown: what the card lists, that a tick changes one line and nothing else, where the line lands in
//! the done file, and that a file changed under the card is refused rather than overwritten.

use std::cell::RefCell;
use std::path::Path;
use std::sync::{Mutex, TryLockError, mpsc};
use std::time::Duration;

use super::markdown::{
    done_chantiers, open_chantiers, ticket_ref, titles, with_added_step, with_done_step,
    with_step_restored, without_done_step,
};
use super::{Files, add_step, check_path, check_section, finish_step, restore_step};

const DAY: jiff::civil::Date = jiff::civil::date(2026, 12, 17);

const FILE: &str = "# Chantiers\n# a comment\n\n## SEO\n- [~] Réoptimiser les pages · 40%\n- [ ] Corriger le gabarit\n- [x] Déjà fait\ntexte libre\n\n## Vide\n- [x] Tout est fait\n\n## PBN\n  - [ ] Étape indentée\n";

thread_local! {
    static FILE_LOCK_CONTENDED: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    static DONE_READ: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

pub(super) fn signal_file_lock_contention(mutex: &Mutex<()>) {
    FILE_LOCK_CONTENDED.with(|hook| {
        if hook.borrow().is_some()
            && matches!(mutex.try_lock(), Err(TryLockError::WouldBlock))
            && let Some(run) = hook.take()
        {
            run();
        }
    });
}

pub(super) fn after_finish_reads_done() {
    if let Some(run) = DONE_READ.with(RefCell::take) {
        run();
    }
}

fn files_in(dir: &Path) -> Files {
    Files {
        chantiers: dir.join("chantiers.md"),
        done: dir.join("done").join("faits.md"),
    }
}

#[test]
fn a_missing_title_is_added_at_the_end_of_the_done_file() {
    assert_eq!(
        with_done_step("# Faites\n\n## SEO\n- [x] a\n", "PBN", "b"),
        "# Faites\n\n## SEO\n- [x] a\n\n## PBN\n- [x] b\n"
    );
    assert_eq!(with_done_step("", "PBN", "b"), "## PBN\n- [x] b\n");
    assert_eq!(
        with_done_step("## SEO\n- [x] a", "PBN", "b"),
        "## SEO\n- [x] a\n\n## PBN\n- [x] b\n"
    );
    assert_eq!(with_done_step("## PBN", "PBN", "b"), "## PBN\n- [x] b\n");
}

#[test]
fn finishing_a_step_moves_it_between_the_files_and_creates_the_done_file() {
    let dir = tempfile::tempdir().unwrap();
    let files = files_in(dir.path());
    std::fs::write(&files.chantiers, FILE).unwrap();
    finish_step(&files, "SEO", "Réoptimiser les pages", DAY).unwrap();
    assert_eq!(
        std::fs::read_to_string(&files.chantiers).unwrap(),
        FILE.replace("- [~] Réoptimiser les pages · 40%\n", "")
    );
    assert_eq!(
        std::fs::read_to_string(&files.done).unwrap(),
        "## SEO\n- [x] Réoptimiser les pages · fait 17/12\n"
    );
}

#[test]
fn moving_and_restoring_a_step_preserves_distinct_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("real.md");
    let done_target = dir.path().join("real-done.md");
    let original = "## A\n- [ ] un\n- [ ] deux\n";
    std::fs::write(&target, original).unwrap();
    std::fs::write(&done_target, "## A\n").unwrap();
    let files = Files {
        chantiers: dir.path().join("link.md"),
        done: dir.path().join("done.md"),
    };
    std::os::unix::fs::symlink(&target, &files.chantiers).unwrap();
    std::os::unix::fs::symlink(&done_target, &files.done).unwrap();
    finish_step(&files, "A", "un", DAY).unwrap();
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "## A\n- [ ] deux\n"
    );
    assert_eq!(
        std::fs::read_to_string(&done_target).unwrap(),
        "## A\n- [x] un · fait 17/12\n"
    );
    restore_step(&files, "A", "un", "- [ ] un", 0).unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), original);
    assert_eq!(std::fs::read_to_string(&done_target).unwrap(), "## A\n");
    for link in [&files.chantiers, &files.done] {
        assert!(std::fs::symlink_metadata(link).unwrap().is_symlink());
    }
}

#[test]
fn finishing_two_steps_at_once_keeps_both_in_the_done_file() {
    const WAIT: Duration = Duration::from_secs(5);
    let dir = tempfile::tempdir().unwrap();
    let files = files_in(dir.path());
    std::fs::write(&files.chantiers, "## A\n- [ ] one\n- [ ] two\n").unwrap();

    std::thread::scope(|s| {
        let (first_read, first_read_rx) = mpsc::channel();
        let (finish_first, finish_first_rx) = mpsc::channel();
        let first = s.spawn(|| {
            DONE_READ.set(Some(Box::new(move || {
                first_read.send(()).unwrap();
                finish_first_rx.recv_timeout(WAIT).unwrap();
            })));
            finish_step(&files, "A", "one", DAY)
        });
        first_read_rx.recv_timeout(WAIT).unwrap();

        let (second_reached, second_reached_rx) = mpsc::channel();
        let (finish_second, finish_second_rx) = mpsc::channel();
        let second = s.spawn(|| {
            let contended = second_reached.clone();
            FILE_LOCK_CONTENDED.set(Some(Box::new(move || contended.send(()).unwrap())));
            DONE_READ.set(Some(Box::new(move || {
                // In the broken implementation the second writer gets a stale snapshot instead
                // of waiting for the lock. Either way let the first writer finish before it writes.
                second_reached.send(()).unwrap();
                finish_second_rx.recv_timeout(WAIT).unwrap();
            })));
            finish_step(&files, "A", "two", DAY)
        });
        second_reached_rx.recv_timeout(WAIT).unwrap();
        finish_first.send(()).unwrap();
        first.join().unwrap().unwrap();
        finish_second.send(()).unwrap();
        second.join().unwrap().unwrap();
    });

    assert_eq!(std::fs::read_to_string(&files.chantiers).unwrap(), "## A\n");
    assert_eq!(
        std::fs::read_to_string(&files.done).unwrap(),
        "## A\n- [x] two · fait 17/12\n- [x] one · fait 17/12\n"
    );
}

#[test]
fn aliased_files_are_refused_without_changing_either_step() {
    let dir = tempfile::tempdir().unwrap();
    let chantiers = dir.path().join("chantiers.md");
    let symlink = dir.path().join("symlink.md");
    let hardlink = dir.path().join("hardlink.md");
    let original = "## A\n- [ ] open\n- [x] done\n";
    std::fs::write(&chantiers, original).unwrap();
    std::os::unix::fs::symlink(&chantiers, &symlink).unwrap();
    std::fs::hard_link(&chantiers, &hardlink).unwrap();

    for done in [chantiers.clone(), symlink, hardlink] {
        let files = Files {
            chantiers: chantiers.clone(),
            done,
        };
        for error in [
            finish_step(&files, "A", "open", DAY).unwrap_err(),
            restore_step(&files, "A", "done", "- [ ] done", 0).unwrap_err(),
            add_step(&files, "A", "new", DAY).unwrap_err(),
        ] {
            assert!(error.message().contains("must not point to the same file"));
        }
        assert_eq!(std::fs::read_to_string(&files.chantiers).unwrap(), original);
        assert_eq!(std::fs::read_to_string(&files.done).unwrap(), original);
    }
}

#[test]
fn finishing_refuses_a_done_path_that_becomes_an_alias_when_its_parent_is_created() {
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        chantiers: dir.path().join("chantiers.md"),
        done: dir.path().join("new/../chantiers.md"),
    };
    let original = "## A\n- [ ] open\n";
    std::fs::write(&files.chantiers, original).unwrap();

    let error = finish_step(&files, "A", "open", DAY).unwrap_err();
    assert!(error.message().contains("must not point to the same file"));
    assert_eq!(std::fs::read_to_string(&files.chantiers).unwrap(), original);
}

#[test]
fn a_path_setting_is_absolute_or_under_home() {
    assert!(check_path("/tmp/x.md").is_ok());
    assert!(check_path("~/Documents/x.md").is_ok());
    let err = check_path("chantiers.md").unwrap_err();
    assert!(
        err.message().contains("\"chantiers.md\""),
        "{}",
        err.message()
    );
}

#[test]
fn an_undone_step_returns_to_its_place_among_the_open_steps_and_leaves_the_done_file() {
    let dir = tempfile::tempdir().unwrap();
    let files = files_in(dir.path());
    std::fs::write(&files.chantiers, FILE).unwrap();
    let seo = &open_chantiers(FILE)[0].steps;
    let (step, position) = (&seo[0], seo[0].position);
    assert_eq!(step.line, "- [~] Réoptimiser les pages · 40%");
    finish_step(&files, "SEO", &step.text, DAY).unwrap();
    restore_step(&files, "SEO", &step.text, &step.line, position).unwrap();
    assert_eq!(std::fs::read_to_string(&files.chantiers).unwrap(), FILE);
    assert_eq!(std::fs::read_to_string(&files.done).unwrap(), "## SEO\n");
}

#[test]
fn restoring_goes_right_after_the_open_step_before_it_or_after_the_last_open_one() {
    let md = "## A\n- [ ] un\n- [x] fait\n- [ ] trois\n\n## B\n- [ ] b\n";
    assert_eq!(
        with_step_restored(md, "A", "- [ ] deux", 1),
        "## A\n- [ ] un\n- [ ] deux\n- [x] fait\n- [ ] trois\n\n## B\n- [ ] b\n"
    );
    assert_eq!(
        with_step_restored(md, "A", "- [ ] fin", 9),
        "## A\n- [ ] un\n- [x] fait\n- [ ] trois\n- [ ] fin\n\n## B\n- [ ] b\n"
    );
    assert_eq!(
        with_step_restored("## A\n- [x] fait\n", "A", "- [ ] nouveau", 0),
        "## A\n- [ ] nouveau\n- [x] fait\n"
    );
    assert_eq!(
        with_step_restored("## A\n- [ ] un", "B", "- [ ] b", 0),
        "## A\n- [ ] un\n\n## B\n- [ ] b\n"
    );
}

#[test]
fn an_undo_refuses_a_line_that_is_not_the_open_step_and_a_step_missing_from_the_done_file() {
    let dir = tempfile::tempdir().unwrap();
    let files = files_in(dir.path());
    std::fs::write(&files.chantiers, "## A\n- [ ] un\n").unwrap();
    std::fs::create_dir_all(files.done.parent().unwrap()).unwrap();
    std::fs::write(&files.done, "## A\n- [x] un\n").unwrap();
    assert!(restore_step(&files, "A", "un", "- [x] un", 0).is_err());
    assert!(restore_step(&files, "A", "un", "- [ ] autre\n## B", 0).is_err());
    let err = restore_step(&files, "A", "absent", "- [ ] absent", 0).unwrap_err();
    assert!(
        err.message()
            .contains("no longer under ## A in the done file"),
        "{}",
        err.message()
    );
    assert_eq!(
        std::fs::read_to_string(&files.chantiers).unwrap(),
        "## A\n- [ ] un\n"
    );
    assert_eq!(
        without_done_step("## A\n- [x] un\n- [x] un\n", "A", "un").unwrap(),
        "## A\n- [x] un\n"
    );
}

#[test]
fn a_new_step_goes_after_the_last_step_of_its_chantier_or_under_a_heading_added_at_the_end() {
    let md = "# t\n\n## A\n- [ ] un\n- [x] fait\nnote libre\n\n## B\n- [ ] b\n";
    assert_eq!(
        with_added_step(md, "A", "deux"),
        "# t\n\n## A\n- [ ] un\n- [x] fait\n- [ ] deux\nnote libre\n\n## B\n- [ ] b\n"
    );
    assert_eq!(
        with_added_step("## A\n\n## B\n- [ ] b", "A", "deux"),
        "## A\n- [ ] deux\n\n## B\n- [ ] b\n"
    );
    assert_eq!(
        with_added_step("## A\r\n- [ ] un\r\n", "Nouveau", "deux"),
        "## A\r\n- [ ] un\r\n\r\n## Nouveau\r\n- [ ] deux\r\n"
    );
    assert_eq!(with_added_step("", "À faire", "x"), "## À faire\n- [ ] x\n");
    assert_eq!(titles(md), ["A", "B"]);
}

#[test]
fn adding_a_step_writes_one_line_and_refuses_a_text_that_is_not_one() {
    let dir = tempfile::tempdir().unwrap();
    let files = files_in(dir.path());
    std::fs::write(&files.chantiers, FILE).unwrap();
    add_step(&files, "PBN", "  Écrire le classement  ", DAY).unwrap();
    assert_eq!(
        std::fs::read_to_string(&files.chantiers).unwrap(),
        FILE.replace(
            "  - [ ] Étape indentée\n",
            "  - [ ] Étape indentée\n- [ ] Écrire le classement (créé 17/12)\n"
        )
    );
    assert!(add_step(&files, "PBN", "deux\nlignes", DAY).is_err());
    assert!(add_step(&files, "PBN", "   ", DAY).is_err());
    assert!(add_step(&files, "## PBN", "x", DAY).is_err());
    assert!(check_section("À faire").is_ok());
    assert!(check_section("").is_err());
}

#[test]
fn a_ticket_ref_is_a_slug_in_brackets_anywhere_in_the_step() {
    assert_eq!(ticket_ref("Fix it [ticket:fix-login]"), Some("fix-login"));
    assert_eq!(ticket_ref("[ticket:a.b_c-1] fix"), Some("a.b_c-1"));
    assert_eq!(ticket_ref("[ticket:Bad Slug]"), None);
    assert_eq!(ticket_ref("[ticket:]"), None);
    assert_eq!(ticket_ref("[ticket:open"), None);
    let step = &open_chantiers("## A\n- [~] Fix it [ticket:fix-login] · 30%\n")[0].steps[0];
    assert_eq!(step.ticket.as_deref(), Some("fix-login"));
    assert_eq!(step.text, "Fix it [ticket:fix-login]");
}

#[test]
fn a_finished_step_is_dated_once_and_its_undo_finds_it_by_its_text() {
    let dir = tempfile::tempdir().unwrap();
    let files = files_in(dir.path());
    std::fs::write(
        &files.chantiers,
        "## A\n- [ ] un · fait 03/12\n- [ ] deux\n",
    )
    .unwrap();
    finish_step(&files, "A", "un · fait 03/12", DAY).unwrap();
    finish_step(&files, "A", "deux", DAY).unwrap();
    assert_eq!(
        std::fs::read_to_string(&files.done).unwrap(),
        "## A\n- [x] deux · fait 17/12\n- [x] un · fait 03/12\n",
        "a step that says when it was done keeps its own date"
    );
    restore_step(&files, "A", "deux", "- [ ] deux", 0).unwrap();
    assert_eq!(
        std::fs::read_to_string(&files.done).unwrap(),
        "## A\n- [x] un · fait 03/12\n"
    );
}

#[test]
fn the_done_file_lists_its_done_steps_by_title() {
    let done =
        "# Faits\n## A\n- [x] un · fait 03/12\nnote\n## Vide\n## B\n- [X] deux\n- [ ] pas fait\n";
    let chantiers = done_chantiers(done);
    assert_eq!(
        chantiers.len(),
        2,
        "a title without a done step is left out"
    );
    assert_eq!(chantiers[0].title, "A");
    assert_eq!(chantiers[0].steps, ["un · fait 03/12"]);
    assert_eq!(chantiers[1].steps, ["deux"]);
}
