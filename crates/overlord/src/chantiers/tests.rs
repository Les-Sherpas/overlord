#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The chantiers markdown: what the card lists, that a tick changes one line and nothing else, where the line lands in
//! the done file, and that a file changed under the card is refused rather than overwritten.

use std::path::Path;

use super::markdown::{
    done_chantiers, open_chantiers, ticket_ref, titles, undated_done_steps, with_added_step,
    with_done_step, with_new_done_steps_dated, with_step_restored, without_done_step, without_step,
};
use super::{
    ChantierStepState, Files, add_step, check_path, check_section, finish_step, restore_step,
};

const DAY: jiff::civil::Date = jiff::civil::date(2026, 12, 17);

const FILE: &str = "# Chantiers\n# a comment\n\n## SEO\n- [~] Réoptimiser les pages · 40%\n- [ ] Corriger le gabarit\n- [x] Déjà fait\ntexte libre\n\n## Vide\n- [x] Tout est fait\n\n## PBN\n  - [ ] Étape indentée\n";

fn files_in(dir: &Path) -> Files {
    Files {
        chantiers: dir.join("chantiers.md"),
        done: dir.join("done").join("faits.md"),
    }
}

#[test]
fn lists_the_open_steps_grouped_by_title_with_state_and_percent() {
    let chantiers = open_chantiers(FILE);
    let titles: Vec<_> = chantiers.iter().map(|c| c.title.as_str()).collect();
    assert_eq!(
        titles,
        ["SEO", "PBN"],
        "a chantier with every step done is not listed"
    );
    let seo = &chantiers[0].steps;
    assert_eq!(seo.len(), 2);
    assert_eq!(seo[0].text, "Réoptimiser les pages");
    assert_eq!(seo[0].state, ChantierStepState::Doing);
    assert_eq!(seo[0].percent, Some(40));
    assert_eq!(seo[1].state, ChantierStepState::Todo);
    assert_eq!(seo[1].percent, None);
    assert_eq!(chantiers[1].steps[0].text, "Étape indentée");
}

#[test]
fn a_percent_is_read_only_at_the_end_of_a_doing_step() {
    let md = "## A\n- [ ] garder 50% du budget · 20%\n- [~] sans pourcentage\n- [~] trop · 250%\n- [~] 12% au milieu · pas fini\n";
    let steps = &open_chantiers(md)[0].steps;
    assert_eq!(steps[0].percent, None, "a step to do has no percent");
    assert_eq!(steps[0].text, "garder 50% du budget");
    assert_eq!(steps[1].percent, None);
    assert_eq!(steps[2].percent, Some(100));
    assert_eq!(steps[3].text, "12% au milieu · pas fini");
}

#[test]
fn ticking_removes_one_line_and_keeps_every_other_byte() {
    let crlf = "## A\r\n- [ ] un\r\n- [~] deux · 10%\r\n\r\n## B\r\n- [ ] un\r\n";
    let out = without_step(crlf, "A", "deux").unwrap();
    assert_eq!(out, "## A\r\n- [ ] un\r\n\r\n## B\r\n- [ ] un\r\n");
    let out = without_step(FILE, "SEO", "Corriger le gabarit").unwrap();
    assert_eq!(out, FILE.replace("- [ ] Corriger le gabarit\n", ""));
}

#[test]
fn a_step_is_found_under_its_own_title_only() {
    let md = "## A\n- [ ] même texte\n\n## B\n- [ ] même texte\n";
    let out = without_step(md, "B", "même texte").unwrap();
    assert_eq!(out, "## A\n- [ ] même texte\n\n## B\n");
    assert_eq!(without_step(md, "C", "même texte"), None);
    assert_eq!(without_step(md, "A", "autre"), None);
    assert_eq!(
        without_step("## A\n- [x] fait\n", "A", "fait"),
        None,
        "a done step is not ticked again"
    );
}

#[test]
fn the_last_line_without_a_newline_is_ticked_too() {
    assert_eq!(
        without_step("## A\n- [ ] un\n- [ ] deux", "A", "deux").unwrap(),
        "## A\n- [ ] un\n"
    );
}

#[test]
fn the_done_file_gets_the_step_under_its_title_newest_first() {
    let done = "# Faites\n\n## SEO\n- [x] ancienne\n\n## PBN\n- [x] autre\n";
    assert_eq!(
        with_done_step(done, "SEO", "Corriger"),
        "# Faites\n\n## SEO\n- [x] Corriger\n- [x] ancienne\n\n## PBN\n- [x] autre\n"
    );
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
fn a_step_that_left_the_file_meanwhile_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let files = files_in(dir.path());
    std::fs::write(&files.chantiers, "## SEO\n- [ ] autre\n").unwrap();
    let err = finish_step(&files, "SEO", "Corriger", DAY).unwrap_err();
    assert!(
        err.message().contains("no longer under ## SEO"),
        "{}",
        err.message()
    );
    assert!(
        !files.done.exists(),
        "the done file is not created for a step that is gone"
    );
    assert_eq!(
        std::fs::read_to_string(&files.chantiers).unwrap(),
        "## SEO\n- [ ] autre\n"
    );
}

#[test]
fn a_symlinked_chantiers_file_stays_a_link_and_its_target_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("real.md");
    std::fs::write(&target, "## A\n- [ ] un\n- [ ] deux\n").unwrap();
    let files = Files {
        chantiers: dir.path().join("link.md"),
        done: dir.path().join("done.md"),
    };
    std::os::unix::fs::symlink(&target, &files.chantiers).unwrap();
    finish_step(&files, "A", "un", DAY).unwrap();
    assert!(
        std::fs::symlink_metadata(&files.chantiers)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        "## A\n- [ ] deux\n"
    );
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

#[test]
fn only_the_undated_done_lines_written_since_the_last_round_get_todays_date() {
    let old = "## A\r\n- [x] ancien\r\n- [x] daté · fait 01/12\r\n";
    let known = undated_done_steps(old);
    assert_eq!(known.len(), 1, "a dated line is never one to date");
    assert_eq!(with_new_done_steps_dated(old, &known, DAY), None);
    let new = "## A\r\n- [x] nouveau  \r\n- [x] ancien\r\n- [x] daté · fait 01/12\r\n## B\r\n- [x] ancien";
    assert_eq!(
        with_new_done_steps_dated(new, &known, DAY).unwrap(),
        "## A\r\n- [x] nouveau · fait 17/12\r\n- [x] ancien\r\n- [x] daté · fait 01/12\r\n## B\r\n- [x] ancien · fait 17/12",
        "the same text under another title is another step; line endings are kept"
    );
}
