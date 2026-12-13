//! Fuzzy matching for the palette and help filter (TU-17).
//!
//! A thin seam over `nucleo-matcher` (Phase 0 spike: adopted — tiny,
//! ratatui-free, MPL-2.0). Empty queries match everything with score 0
//! so an unfiltered list keeps its registration order.

/// Score `candidate` against `query`; `None` means no fuzzy match.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<u16> {
    let query = query.trim();
    if query.is_empty() {
        return Some(0);
    }
    let mut matcher = nucleo_matcher::Matcher::default();
    let mut hay_buf = Vec::new();
    let mut needle_buf = Vec::new();
    let haystack = nucleo_matcher::Utf32Str::new(candidate, &mut hay_buf);
    let needle = nucleo_matcher::Utf32Str::new(query, &mut needle_buf);
    matcher.fuzzy_match(haystack, needle)
}

/// Keep candidates matching `query`, best score first (stable for ties).
pub fn fuzzy_filter<'a>(query: &str, candidates: &[&'a str]) -> Vec<&'a str> {
    let mut scored: Vec<(u16, usize, &'a str)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            fuzzy_score(query, candidate).map(|s| (s, index, *candidate))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    scored
        .into_iter()
        .map(|(_, _, candidate)| candidate)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_matches_all_in_order() {
        assert_eq!(fuzzy_filter("", &["b", "a"]), vec!["b", "a"]);
        assert_eq!(fuzzy_score("", "anything"), Some(0));
    }

    #[test]
    fn subsequence_query_matches_and_nonmatch_drops() {
        assert!(fuzzy_score("qa", "Quit application").is_some());
        assert_eq!(fuzzy_score("zzq", "Quit application"), None);
    }

    #[test]
    fn better_matches_rank_first() {
        let ranked = fuzzy_filter("run", &["trunk", "run test"]);
        assert_eq!(ranked.first(), Some(&"run test"));
    }
}
