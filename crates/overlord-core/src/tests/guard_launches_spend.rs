//! `guard::builds::launches` only classifies a command: it runs the checker but lets nothing through, so a protected
//! push it reads must stay unrecorded. The processing queue calls it before the guard's own check on every bash call;
//! recording there spent an `ask-every-time` yes before the real check, which then refused the push.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::guard_support::{World, ann, check};
use crate::guard::Defs;
use crate::guard::builds::launches;

/// The ladder lets a plain push to `main` of `o/r` through.
fn pusher() -> World {
    World::with(&[
        ("config", "remote.origin.url", "git@github.com:o/r.git"),
        ("push", "o/r@main", ""),
    ])
}

#[test]
fn launches_on_a_protected_push_records_nothing_and_the_check_records_it_once() {
    let world = pusher();
    for command in ["git push origin main", "git push origin main && ls"] {
        assert!(
            !launches(command, "/w", &world, &mut Defs::empty(), &ann()),
            "{command} is no build"
        );
    }
    assert!(
        world.pushed.borrow().is_empty(),
        "launches recorded {:?}: it must leave the yes for the guard's check",
        world.pushed.borrow()
    );
    assert_eq!(check("git push origin main", &world, &ann()), None);
    assert_eq!(world.pushed.borrow().as_slice(), ["o/r@main"]);
}
