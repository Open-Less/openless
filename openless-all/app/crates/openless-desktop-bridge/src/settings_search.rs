//! Scored keyword search ranking for settings sections & subpages.

pub fn score_match(title: &str, parent: &str, description: &str, keywords: &str, query: &str) -> Option<u32> {
    let query = query.trim().to_lowercase();
    let terms = query.split_whitespace().collect::<Vec<_>>();
    let title_lower = title.to_lowercase();
    let haystack = format!("{title_lower} {parent} {description} {keywords}").to_lowercase();
    if !terms.iter().all(|term| haystack.contains(term)) {
        return None;
    }
    let score = if title_lower == query {
        100
    } else if title_lower.starts_with(&query) {
        60
    } else if terms.iter().all(|term| title_lower.contains(term)) {
        40
    } else {
        0
    };
    Some(score + if parent.is_empty() { 0 } else { 5 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_exact_prefix_and_keyword_matches() {
        assert_eq!(score_match("Shortcuts", "", "desc", "key", "shortcuts"), Some(100));
        assert_eq!(score_match("Shortcuts", "General", "desc", "key", "short"), Some(65));
        assert_eq!(score_match("Shortcuts", "", "desc", "hotkey", "hotkey"), Some(0));
        assert_eq!(score_match("Shortcuts", "", "desc", "hotkey", "missing"), None);
    }
}
