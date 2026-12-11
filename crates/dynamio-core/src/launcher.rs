//! Small fuzzy matcher for the launcher: case-insensitive subsequence match with
//! bonuses for prefixes, word starts and consecutive runs.

/// Returns `None` if `needle` is not a subsequence of `hay`; higher scores are better.
pub fn fuzzy_score(hay: &str, needle: &str) -> Option<i32> {
    let needle: Vec<char> = needle.chars().flat_map(char::to_lowercase).filter(|c| !c.is_whitespace()).collect();
    if needle.is_empty() {
        return Some(0);
    }
    let hay: Vec<char> = hay.chars().collect();
    let lower: Vec<char> = hay.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();

    let mut score = 0;
    let mut ni = 0;
    let mut prev_match: Option<usize> = None;
    for (i, &c) in lower.iter().enumerate() {
        if ni < needle.len() && c == needle[ni] {
            score += 1;
            if i == 0 {
                score += 8;
            } else if !hay[i - 1].is_alphanumeric() || (hay[i].is_uppercase() && hay[i - 1].is_lowercase()) {
                score += 5; // word start / camelCase boundary
            }
            if prev_match == Some(i.wrapping_sub(1)) {
                score += 4;
            }
            prev_match = Some(i);
            ni += 1;
        }
    }
    if ni < needle.len() {
        return None;
    }
    // Prefer shorter names when scores tie.
    Some(score * 16 - hay.len() as i32)
}

/// Indices of `names` matching `query`, best first, at most `limit`.
pub fn rank<'a>(names: impl IntoIterator<Item = &'a str>, query: &str, limit: usize) -> Vec<usize> {
    let mut hits: Vec<(usize, i32)> =
        names.into_iter().enumerate().filter_map(|(i, n)| fuzzy_score(n, query).map(|s| (i, s))).collect();
    if !query.trim().is_empty() {
        hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    }
    hits.into_iter().take(limit).map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subsequence_required() {
        assert!(fuzzy_score("Visual Studio Code", "vsc").is_some());
        assert!(fuzzy_score("Notepad", "xyz").is_none());
    }

    #[test]
    fn word_starts_win() {
        let names = ["Microsoft Edge", "Visual Studio Code", "Discord"];
        assert_eq!(rank(names, "vsc", 3)[0], 1);
        assert_eq!(rank(names, "dis", 3)[0], 2);
    }

    #[test]
    fn empty_query_keeps_order() {
        assert_eq!(rank(["b", "a", "c"], "", 2), vec![0, 1]);
    }
}
