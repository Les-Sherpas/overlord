//! Which items a search returns (spec section 4): an exact title match, case-insensitive, returns only that item (all
//! of them when several share the title); otherwise up to [`SEARCH_ITEMS_MAX`] items, best match first.

use overlord_node_proto::vault::SEARCH_ITEMS_MAX;

/// How well `title` matches `query`, lower better: 0 the same title, 1 it starts with the query, 2 it holds it, 3 it
/// holds each of its words; none when it matches none of these.
pub fn score(title: &str, query: &str) -> Option<u8> {
    let (title, query) = (title.to_lowercase(), query.trim().to_lowercase());
    if query.is_empty() {
        None
    } else if title == query {
        Some(0)
    } else if title.starts_with(&query) {
        Some(1)
    } else if title.contains(&query) {
        Some(2)
    } else if query.split_whitespace().all(|word| title.contains(word)) {
        Some(3)
    } else {
        None
    }
}

/// The positions in `titles` a search for `query` returns, in their order of answer.
pub fn pick(titles: &[&str], query: &str) -> Vec<usize> {
    let mut scored: Vec<(u8, usize, &str, usize)> = titles
        .iter()
        .enumerate()
        .filter_map(|(at, title)| score(title, query).map(|s| (s, title.len(), *title, at)))
        .collect();
    scored.sort_unstable();
    if scored.first().is_some_and(|(s, ..)| *s == 0) {
        scored.retain(|(s, ..)| *s == 0);
    }
    scored.truncate(SEARCH_ITEMS_MAX);
    scored.into_iter().map(|(.., at)| at).collect()
}
