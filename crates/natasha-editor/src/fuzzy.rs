//! Fuzzy matching, as fuzzy finders do it: a query matches a candidate when
//! its characters appear in it in order, and matches score higher where they
//! are together, start words or start the candidate.

/// A candidate matched by a query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub text: String,
    /// The characters of `text` (indices of chars) the query matched.
    pub positions: Vec<usize>,
    /// What is shown after the text, matched as well (a document's title).
    pub detail: Option<String>,
    /// The characters of `detail` the query matched (when it matched
    /// better than `text`).
    pub detail_positions: Vec<usize>,
}

const MATCH: i32 = 16;
const CONSECUTIVE: i32 = 12;
const START: i32 = 12;
const WORD: i32 = 10;
const CAMEL: i32 = 8;
/// At most this much is lost for what comes before the first match.
const LEADING: usize = 8;

fn bonus(chars: &[char], j: usize) -> i32 {
    match j.checked_sub(1).map(|p| chars[p]) {
        None => START,
        Some(p) if matches!(p, '/' | '-' | '_' | ' ' | '.' | '#' | '@') => WORD,
        Some(p) if p.is_lowercase() && chars[j].is_uppercase() => CAMEL,
        _ => 0,
    }
}

/// The score of `query` against `candidate` and the characters matched, or
/// `None` when it does not match. Case is ignored unless the query has an
/// uppercase letter.
pub fn score(query: &str, candidate: &str) -> Option<(i32, Vec<usize>)> {
    let q: Vec<char> = query.chars().collect();
    let c: Vec<char> = candidate.chars().collect();
    if q.is_empty() {
        return Some((0, vec![]));
    }
    if q.len() > c.len() {
        return None;
    }
    let exact = q.iter().any(|ch| ch.is_uppercase());
    let eq = |a: char, b: char| if exact { a == b } else { a.to_lowercase().eq(b.to_lowercase()) };
    let (n, m) = (q.len(), c.len());
    // best[i][j]: the best score of q[..=i] with q[i] matched at c[j];
    // from[i][j]: where q[i - 1] was matched then.
    let mut best = vec![vec![None::<i32>; m]; n];
    let mut from = vec![vec![0usize; m]; n];
    for j in 0..m {
        if eq(q[0], c[j]) {
            best[0][j] = Some(MATCH + bonus(&c, j) - j.min(LEADING) as i32);
        }
    }
    for i in 1..n {
        // The best of best[i - 1][k] + k for k < j - 1, and its k.
        let mut gapped: Option<(i32, usize)> = None;
        for j in i..m {
            if j >= 2
                && let Some(s) = best[i - 1][j - 2]
                && gapped.is_none_or(|(g, _)| s + (j - 2) as i32 > g)
            {
                gapped = Some((s + (j - 2) as i32, j - 2));
            }
            if !eq(q[i], c[j]) {
                continue;
            }
            let mut pick = gapped.map(|(g, k)| (g - (j as i32 - 1), k));
            if let Some(s) = best[i - 1][j - 1]
                && pick.is_none_or(|(p, _)| s + CONSECUTIVE >= p)
            {
                pick = Some((s + CONSECUTIVE, j - 1));
            }
            if let Some((p, k)) = pick {
                best[i][j] = Some(p + MATCH + bonus(&c, j));
                from[i][j] = k;
            }
        }
    }
    let (mut j, total) = (0..m).filter_map(|j| best[n - 1][j].map(|s| (j, s))).max_by_key(|&(j, s)| (s, std::cmp::Reverse(j)))?;
    let mut positions = vec![j; n];
    for i in (1..n).rev() {
        j = from[i][j];
        positions[i - 1] = j;
    }
    Some((total, positions))
}

/// The candidates `query` matches, each with what is shown after it (a
/// document's title), matched as well: best first (shorter ones first among
/// equals, then in their order). A candidate scores as the best of its text
/// and its detail.
pub fn rank<'a>(query: &str, candidates: impl IntoIterator<Item = (&'a String, Option<&'a String>)>) -> Vec<Match> {
    let mut scored: Vec<(i32, usize, Match)> = candidates
        .into_iter()
        .filter_map(|(c, detail)| {
            let on_text = score(query, c);
            let on_detail = detail.and_then(|d| score(query, d));
            let (s, len, positions, detail_positions) = match (on_text, on_detail) {
                (Some((s, _)), Some((t, q))) if t > s => (t, detail?.chars().count(), vec![], q),
                (Some((s, p)), _) => (s, c.chars().count(), p, vec![]),
                (None, Some((t, q))) => (t, detail?.chars().count(), vec![], q),
                (None, None) => return None,
            };
            Some((s, len, Match { text: c.clone(), positions, detail: detail.cloned(), detail_positions }))
        })
        .collect();
    if !query.is_empty() {
        scored.sort_by_key(|(s, len, _)| (std::cmp::Reverse(*s), *len));
    }
    scored.into_iter().map(|(_, _, m)| m).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ranked(query: &str, candidates: &[&str]) -> Vec<String> {
        let c: Vec<String> = candidates.iter().map(|s| s.to_string()).collect();
        rank(query, c.iter().map(|c| (c, None))).into_iter().map(|m| m.text).collect()
    }

    #[test]
    fn matches_in_order() {
        assert_eq!(score("nts", "notes").map(|(_, p)| p), Some(vec![0, 2, 4]));
        assert!(score("stn", "notes").is_none());
        assert!(score("NOTES", "notes").is_none());
        assert!(score("notes", "NOTES").is_some());
        assert_eq!(score("", "x"), Some((0, vec![])));
    }

    #[test]
    fn ranks_the_closest_first() {
        assert_eq!(ranked("note", &["some-other-thing", "a-note", "notebook", "note"]), ["note", "notebook", "a-note"]);
        assert_eq!(ranked("pt", &["input", "projects/today"]), ["projects/today", "input"]);
        assert_eq!(ranked("ide", &["slide", "ideas"]), ["ideas", "slide"]);
        // Without a query, every candidate, in order.
        assert_eq!(ranked("", &["b", "a"]), ["b", "a"]);
    }

    #[test]
    fn details_match_too() {
        let c: Vec<(String, Option<String>)> =
            vec![("calendar".into(), None), ("~/src/x/index.nat".into(), Some("Calculator".into())), ("calc".into(), Some("Old".into()))];
        let m = rank("calcu", c.iter().map(|(t, d)| (t, d.as_ref())));
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].text.as_str(), m[0].positions.clone(), m[0].detail_positions.clone()), ("~/src/x/index.nat", vec![], vec![0, 1, 2, 3, 4]));
        // The text, when it matches as well as the detail.
        let m = rank("calc", c.iter().map(|(t, d)| (t, d.as_ref())));
        assert_eq!(m[0].text, "calc");
        assert_eq!((m[0].positions.clone(), m[0].detail.as_deref()), (vec![0, 1, 2, 3], Some("Old")));
        assert!(m.iter().any(|m| m.text == "~/src/x/index.nat" && m.detail_positions == [0, 1, 2, 3]));
    }

    #[test]
    fn prefers_consecutive_matches() {
        let (_, p) = score("abc", "xaxbxc abc").unwrap();
        assert_eq!(p, vec![7, 8, 9]);
    }
}
