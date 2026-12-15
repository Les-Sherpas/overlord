//! Session names. Every contained omp shares one IRC mesh across workspaces, so a session's name is its only
//! workspace-independent address: names are unique across every workspace and never reused. `session_names` holds
//! each name ever picked or given, compared case-insensitively; whether a name is free to take is for the caller to
//! check against `sessions` (a reservation alone never makes a name usable by a second session).

use std::collections::HashSet;
use std::hash::{BuildHasher, Hasher, RandomState};

use overlord_core::Error;
use overlord_db::Db;

pub const NOUNS: [&str; 50] = [
    "Curie",
    "Noether",
    "Lovelace",
    "Hopper",
    "Franklin",
    "Meitner",
    "Goodall",
    "Carson",
    "Hypatia",
    "Hodgkin",
    "Lamarr",
    "Mirzakhani",
    "Germain",
    "Yalow",
    "Leavitt",
    "Wu",
    "Elion",
    "Somerville",
    "Agnesi",
    "Tharp",
    "Margulis",
    "Kovalevskaya",
    "Newton",
    "Darwin",
    "Tesla",
    "Feynman",
    "Galileo",
    "Turing",
    "Einstein",
    "Bohr",
    "Faraday",
    "Maxwell",
    "Kepler",
    "Pasteur",
    "Mendel",
    "Planck",
    "Euler",
    "Gauss",
    "Fermi",
    "Dirac",
    "Heisenberg",
    "Schrodinger",
    "Archimedes",
    "Copernicus",
    "Volta",
    "Ampere",
    "Hubble",
    "Sagan",
    "Hawking",
    "Lavoisier",
];

pub const ADJECTIVES: [&str; 50] = [
    "Wobbly",
    "Soggy",
    "Grumpy",
    "Flimsy",
    "Snoozy",
    "Crunchy",
    "Dizzy",
    "Lumpy",
    "Tangled",
    "Squishy",
    "Fizzy",
    "Bouncy",
    "Wiggly",
    "Wibbly",
    "Crumbly",
    "Fluffy",
    "Squeaky",
    "Rumpled",
    "Giggly",
    "Bumpy",
    "Sleepy",
    "Zany",
    "Wonky",
    "Goofy",
    "Puzzled",
    "Muddled",
    "Sticky",
    "Frothy",
    "Breezy",
    "Sparkly",
    "Toasty",
    "Rubbery",
    "Jumbled",
    "Rattled",
    "Floppy",
    "Sneezy",
    "Tumbling",
    "Dappled",
    "Frazzled",
    "Whimsical",
    "Spongy",
    "Bubbly",
    "Zippy",
    "Quirky",
    "Jolly",
    "Woolly",
    "Bashful",
    "Peppy",
    "Fuzzy",
    "Noodly",
];

/// What a session may be named, as a refusal quotes it: [`is_session_name`] checks it.
pub const SESSION_NAME_PATTERN: &str = "^[A-Za-z][A-Za-z0-9_-]{0,63}$";

/// The name matches [`SESSION_NAME_PATTERN`].
pub fn is_session_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && name.len() <= 64
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A draw in `[0, 1)` from a fresh `RandomState` (every `new` is keyed apart): `Math.random` with no dependency.
pub fn hashed_random() -> f64 {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(0);
    let bits = u32::try_from(hasher.finish() >> 32).unwrap_or(0);
    f64::from(bits) / 4_294_967_296.0
}

/// `bytes` random bytes (at most 8) as `2 * bytes` hex characters, from a fresh `RandomState` draw: TS's
/// `randomBytes(bytes).toString("hex")` with no random dependency.
pub(crate) fn random_hex(bytes: u32) -> String {
    let bytes = bytes.min(8);
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u8(0);
    let draw = hasher.finish().checked_shr(64 - 8 * bytes).unwrap_or(0);
    format!(
        "{draw:0width$x}",
        width = usize::try_from(2 * bytes).unwrap_or(16)
    )
}

/// Hex characters in a fresh name's short id.
const ID_WIDTH: usize = 4;
/// Draws of one id width before the id grows by a character.
const TRIES_PER_WIDTH: usize = 8;

/// A fresh `<Adjective><Noun>-<id>` (`WobblyCurie-3f9a`): a random adjective and scientist with a random hex id
/// (`random` in `[0, 1)`, as `Math.random`), redrawn while the name is taken, case-blind, in `session_names` or
/// `sessions`, and reserved in the same transaction. The id grows a character every [`TRIES_PER_WIDTH`] taken draws,
/// so a name is always found.
pub fn pick_name(db: &Db, random: &dyn Fn() -> f64) -> Result<String, Error> {
    let pick = |conn: &rusqlite::Connection| -> Result<String, Error> {
        let used = used_names(conn)?;
        let adjective = ADJECTIVES
            .get(index(random(), ADJECTIVES.len()))
            .unwrap_or(&ADJECTIVES[0]);
        let noun = NOUNS.get(index(random(), NOUNS.len())).unwrap_or(&NOUNS[0]);
        let mut tries = 0;
        let picked = loop {
            let id = short_id(ID_WIDTH + tries / TRIES_PER_WIDTH, random);
            let name = format!("{adjective}{noun}-{id}");
            if !used.contains(&name.to_lowercase()) {
                break name;
            }
            tries += 1;
        };
        conn.execute("INSERT INTO session_names (name) VALUES (?)", [&picked])?;
        Ok(picked)
    };
    if db.in_transaction() {
        pick(db.conn())
    } else {
        db.tx(pick)
    }
}

/// Every name ever reserved or carried by a session, lowercased: a session row whose name was never reserved (a
/// legacy row) still counts as taken.
fn used_names(conn: &rusqlite::Connection) -> Result<HashSet<String>, Error> {
    let mut st = conn.prepare("SELECT name FROM session_names UNION SELECT name FROM sessions")?;
    let used = st
        .query_map([], |r| r.get::<_, String>(0))?
        .map(|name| name.map(|n| n.to_lowercase()))
        .collect::<rusqlite::Result<HashSet<String>>>()?;
    Ok(used)
}

/// `Math.floor(random * len)`, clamped to the last index; an out-of-range or non-numeric draw is index 0.
fn index(random: f64, len: usize) -> usize {
    let len_f = f64::from(u32::try_from(len).unwrap_or(u32::MAX));
    let scaled = (random * len_f).floor();
    format!("{scaled:.0}")
        .parse::<usize>()
        .map_or(0, |i| i.min(len.saturating_sub(1)))
}

/// `width` lowercase hex characters, one draw each.
fn short_id(width: usize, random: &dyn Fn() -> f64) -> String {
    (0..width)
        .map(|_| {
            let digit = u32::try_from(index(random(), 16)).unwrap_or(0);
            char::from_digit(digit, 16).unwrap_or('0')
        })
        .collect()
}

/// Reserve a name a caller gives (`restart --main`, `session add`, a restored session): it is never picked later.
pub fn reserve(db: &Db, name: &str) -> Result<(), Error> {
    db.conn().execute(
        "INSERT OR IGNORE INTO session_names (name) VALUES (?)",
        [name],
    )?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    #[test]
    fn random_hex_draws_two_hex_characters_per_byte_and_a_fresh_value_each_time() {
        for bytes in [6, 8] {
            let drawn = random_hex(bytes);
            assert_eq!(drawn.len(), usize::try_from(2 * bytes).unwrap(), "{drawn}");
            assert!(
                drawn.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')),
                "{drawn}"
            );
        }
        assert_ne!(random_hex(8), random_hex(8));
    }

    /// A `random` that returns `values` in order, then 0.
    fn draws(values: &[f64]) -> impl Fn() -> f64 + '_ {
        let at = std::cell::Cell::new(0);
        move || {
            let value = values.get(at.get()).copied().unwrap_or(0.0);
            at.set(at.get() + 1);
            value
        }
    }

    fn session_row(db: &Db, name: &str) {
        init_workspace(db, "/test/names", "Lead", 1.0, &WorkspaceFields::default()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES ('/test/names', ?1, 'worker', 1.0)",
                [name],
            )
            .unwrap();
    }

    #[test]
    fn a_name_is_the_drawn_adjective_and_scientist_with_a_drawn_short_id() {
        let db = overlord_db::testdb();
        assert_eq!(pick_name(&db, &|| 0.0).unwrap(), "WobblyCurie-0000");
        let last = draws(&[0.999_999, 0.999_999, 0.0, 0.5, 0.99, 0.07]);
        assert_eq!(pick_name(&db, &last).unwrap(), "NoodlyLavoisier-08f1");
    }

    #[test]
    fn a_name_is_picked_even_with_every_bare_and_short_id_name_taken() {
        let db = overlord_db::testdb();
        for a in ADJECTIVES {
            for n in NOUNS {
                reserve(&db, &format!("{a}{n}")).unwrap();
                reserve(&db, &format!("{a}{n}-0000")).unwrap();
            }
        }
        assert_eq!(pick_name(&db, &|| 0.0).unwrap(), "WobblyCurie-00000");
        assert_eq!(pick_name(&db, &|| 0.0).unwrap(), "WobblyCurie-000000");
    }

    #[test]
    fn a_name_taken_case_blind_in_session_names_or_sessions_is_never_returned() {
        let db = overlord_db::testdb();
        reserve(&db, "WOBBLYCURIE-0000").unwrap();
        session_row(&db, "wobblycurie-00000");
        assert_eq!(pick_name(&db, &|| 0.0).unwrap(), "WobblyCurie-000000");
    }

    #[test]
    fn picks_are_valid_and_never_repeat() {
        let db = overlord_db::testdb();
        let mut seen = HashSet::new();
        for _ in 0..500 {
            let name = pick_name(&db, &hashed_random).unwrap();
            assert!(is_session_name(&name), "{name}");
            assert!(seen.insert(name.to_lowercase()), "{name} picked twice");
        }
        let reserved: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM session_names", [], |r| r.get(0))
            .unwrap();
        assert_eq!(reserved, 500);
    }

    #[test]
    fn a_pick_inside_a_transaction_joins_it() {
        let db = overlord_db::testdb();
        let rolled = db.tx(|_| -> Result<(), Error> {
            assert_eq!(pick_name(&db, &|| 0.0)?, "WobblyCurie-0000");
            Err(Error::refused("no"))
        });
        assert!(rolled.is_err());
        assert_eq!(pick_name(&db, &|| 0.0).unwrap(), "WobblyCurie-0000");
    }

    #[test]
    fn is_session_name_takes_a_letter_then_letters_digits_dashes_and_underscores_up_to_64() {
        assert!(is_session_name("Ann"));
        assert!(is_session_name("a-b_c9"));
        assert!(is_session_name(&"a".repeat(64)));
        assert!(!is_session_name(""));
        assert!(!is_session_name("9a"));
        assert!(!is_session_name("a b"));
        assert!(!is_session_name("a.b"));
        assert!(!is_session_name(&"a".repeat(65)));
        assert!(!is_session_name("é"));
    }
}
