//! The swarm's start marks and the seams the lifecycle verbs stop through.

use crate::swarm::start::{clear_starting, mark_starting, starting};
use overlord_db::testdb;

mod set_model_edges;

const KEY: &str = "/test/swarm";
const T0: f64 = 1_800_000_000.0;

#[test]
fn a_session_is_starting_from_its_mark_until_its_clear_or_five_minutes() {
    let db = testdb();
    assert!(!starting(&db, KEY, "Ann", T0).unwrap());
    mark_starting(&db, KEY, "Ann", "s1", T0).unwrap();
    assert!(starting(&db, KEY, "Ann", T0).unwrap());
    assert!(starting(&db, KEY, "Ann", T0 + 299.0).unwrap());
    assert!(!starting(&db, KEY, "Ann", T0 + 301.0).unwrap());
    assert!(!starting(&db, KEY, "Bob", T0).unwrap());
    clear_starting(&db, KEY, "Ann", "s1").unwrap();
    assert!(!starting(&db, KEY, "Ann", T0).unwrap());
}
