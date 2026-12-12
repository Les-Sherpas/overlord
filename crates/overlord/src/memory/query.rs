//! The local memory's pure arithmetic: the FTS5 query a recall's words become ([`match_expr`]), Reciprocal Rank
//! Fusion of the keyword and vector rankings ([`rrf`]), and the vectors' storage and similarity.

use std::collections::HashMap;

/// RRF's constant: a hit at rank `r` of a list scores `1 / (RRF_K + r)`, as Cormack et al. and most hybrid search
/// engines set it.
pub const RRF_K: f64 = 60.0;

/// Words too common to tell two records apart: an `OR` query on them would match nearly everything.
const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "did", "do", "does", "for", "from",
    "had", "has", "have", "how", "if", "in", "into", "is", "it", "its", "of", "on", "or", "our",
    "so", "that", "the", "their", "then", "there", "these", "this", "to", "was", "we", "were",
    "what", "when", "where", "which", "who", "why", "will", "with", "you",
];

/// The shortest word searched as a prefix: a shorter one (`"go"*`) would match half the vocabulary.
const PREFIX_MIN: usize = 3;
/// The most words one query searches: the first ones, a pasted brief would otherwise build a query of hundreds.
const TERMS_MAX: usize = 32;

/// A recall's words as one FTS5 query: each word of letters and digits, lowercased, deduplicated, stopwords and
/// one-letter words left out, quoted (so no word is read as FTS5 syntax), a prefix match from [`PREFIX_MIN`] letters,
/// joined by `OR` so BM25 ranks records by how many and how rare the words they hold. `None` when no word is left.
pub fn match_expr(query: &str) -> Option<String> {
    let mut terms: Vec<String> = Vec::new();
    for word in query.split(|c: char| !c.is_alphanumeric()) {
        let word = word.to_lowercase();
        if word.chars().count() < 2 || STOPWORDS.contains(&word.as_str()) {
            continue;
        }
        let term = if word.chars().count() >= PREFIX_MIN {
            format!("\"{word}\"*")
        } else {
            format!("\"{word}\"")
        };
        if !terms.contains(&term) {
            terms.push(term);
        }
        if terms.len() == TERMS_MAX {
            break;
        }
    }
    (!terms.is_empty()).then(|| terms.join(" OR "))
}

/// Reciprocal Rank Fusion of two rankings of doc ids, best first: each id scores the sum over the lists holding it of
/// `1 / (RRF_K + rank)`, rank counted from 1. Best fused score first; equal scores by the keyword rank, then the id.
pub fn rrf(lexical: &[i64], vector: &[i64]) -> Vec<(i64, f64)> {
    let mut scores: HashMap<i64, f64> = HashMap::new();
    for list in [lexical, vector] {
        for (rank, id) in (1_u32..).zip(list) {
            *scores.entry(*id).or_insert(0.0) += 1.0 / (RRF_K + f64::from(rank));
        }
    }
    let lexical_rank = |id: i64| lexical.iter().position(|x| *x == id).unwrap_or(usize::MAX);
    let mut fused: Vec<(i64, f64)> = scores.into_iter().collect();
    fused.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| lexical_rank(a.0).cmp(&lexical_rank(b.0)))
            .then_with(|| a.0.cmp(&b.0))
    });
    fused
}

/// `v` scaled to length 1 (a zero vector stays zero), so a dot product is the cosine.
pub fn normalize(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }
    v
}

/// The dot product of two vectors of one length; the cosine when both are unit vectors.
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// A vector as `memory_docs.embedding` stores it: little-endian f32s.
pub fn encode(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// [`encode`] read back; `None` for a blob whose length is not a whole number of f32s.
pub fn decode(blob: &[u8]) -> Option<Vec<f32>> {
    let (words, rest) = blob.as_chunks::<4>();
    rest.is_empty()
        .then(|| words.iter().map(|word| f32::from_le_bytes(*word)).collect())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp)]
    use super::*;

    #[test]
    fn a_query_becomes_quoted_prefix_terms_joined_by_or() {
        assert_eq!(
            match_expr("Why did the merge-guard refuse my push?").as_deref(),
            Some(r#""merge"* OR "guard"* OR "refuse"* OR "my" OR "push"*"#)
        );
    }

    #[test]
    fn fts_syntax_and_repeats_never_reach_the_query() {
        assert_eq!(
            match_expr(r#"NEAR("x" y) AND guard* guard -guard"#).as_deref(),
            Some(r#""near"* OR "guard"*"#)
        );
        assert_eq!(
            match_expr("Éclair déjà").as_deref(),
            Some(r#""éclair"* OR "déjà"*"#)
        );
    }

    #[test]
    fn a_long_query_searches_only_its_first_words() {
        let words: Vec<String> = (0..100).map(|n| format!("word{n}")).collect();
        let expr = match_expr(&words.join(" ")).unwrap();
        assert_eq!(expr.matches(" OR ").count() + 1, 32);
        assert!(expr.starts_with(r#""word0"* OR "word1"*"#));
    }

    #[test]
    fn a_query_of_stopwords_or_punctuation_is_none() {
        assert_eq!(match_expr("what is the ?"), None);
        assert_eq!(match_expr("  ...  "), None);
        assert_eq!(match_expr(""), None);
    }

    #[test]
    fn rrf_rewards_ids_both_lists_rank_and_keeps_ids_only_one_holds() {
        // 7 is second on both lists, so it beats 1 and 9, each first on one list only.
        let fused = rrf(&[1, 7, 3], &[9, 7, 4]);
        let ids: Vec<i64> = fused.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, vec![7, 1, 9, 3, 4]);
        let score = |id| fused.iter().find(|(x, _)| *x == id).unwrap().1;
        assert!((score(7) - 2.0 / 62.0).abs() < 1e-12);
        assert!((score(1) - 1.0 / 61.0).abs() < 1e-12);
        // 1 and 9 tie: the keyword rank breaks it.
        assert_eq!(score(1), score(9));
    }

    #[test]
    fn rrf_of_one_empty_list_is_the_other_in_order() {
        let fused = rrf(&[], &[5, 2]);
        assert_eq!(fused.iter().map(|x| x.0).collect::<Vec<_>>(), vec![5, 2]);
        assert_eq!(rrf(&[], &[]).len(), 0);
    }

    #[test]
    fn a_vector_round_trips_through_its_blob_and_a_ragged_blob_is_refused() {
        let v = normalize(vec![3.0, 4.0]);
        assert_eq!(v, vec![0.6, 0.8]);
        assert_eq!(decode(&encode(&v)).unwrap(), v);
        assert_eq!(decode(&[0, 1, 2]), None);
        assert!((dot(&v, &v) - 1.0).abs() < 1e-6);
        assert_eq!(normalize(vec![0.0, 0.0]), vec![0.0, 0.0]);
    }
}
