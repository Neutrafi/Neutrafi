//! Text folding and ranking. Matching ignores case and accents.

/// Lower case, with common accented Latin letters folded to plain ones.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars().flat_map(char::to_lowercase) {
        match ch {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => out.push('a'),
            'æ' => out.push_str("ae"),
            'ç' | 'ć' | 'č' => out.push('c'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' | 'ī' => out.push('i'),
            'ñ' | 'ń' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => out.push('o'),
            'ß' => out.push_str("ss"),
            'ù' | 'ú' | 'û' | 'ü' | 'ū' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            other => out.push(other),
        }
    }
    out
}

/// Lower case letters and digits only, with accents folded.
pub fn fold_alnum(text: &str) -> String {
    fold(text)
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .collect()
}

/// Positions of the names that hold every word of `query`, best first. Spaces
/// and hyphens do not count, so "hd650" finds "HD 650". Ties keep the shorter
/// name first, then the name's order.
pub fn rank(names: &[String], query: &str, limit: usize) -> Vec<usize> {
    let words: Vec<String> = query
        .split_whitespace()
        .map(fold_alnum)
        .filter(|word| !word.is_empty())
        .collect();
    if words.is_empty() {
        return Vec::new();
    }
    let whole = words.concat();
    let mut scored: Vec<((u8, usize, usize), &String, usize)> = names
        .iter()
        .enumerate()
        .filter_map(|(index, original)| {
            let mut name = String::new();
            let mut starts = Vec::new();
            for part in fold(original).split(|ch: char| !ch.is_alphanumeric()) {
                starts.push(name.len());
                name.push_str(part);
            }
            if !words.iter().all(|word| name.contains(word)) {
                return None;
            }
            let starts_a_word =
                |word: &String| starts.iter().any(|&start| name[start..].starts_with(word));
            let tier = if name.starts_with(&whole) {
                0
            } else if words.iter().all(starts_a_word) {
                1
            } else {
                2
            };
            let position = name.find(&words[0]).unwrap_or(0);
            Some(((tier, position, name.len()), original, index))
        })
        .collect();
    scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, index)| index)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::rank;

    #[test]
    fn spaces_and_hyphens_do_not_count_and_the_best_match_is_first() {
        let names = [
            "Acme Studio HD 6500",
            "Acme HD 650",
            "Sony WH-1000XM4",
            "Häfner X650",
        ]
        .map(String::from);
        assert_eq!(rank(&names, "hd650", 9), [1, 0]);
        assert_eq!(rank(&names, "HD-650 acme", 9), [1, 0]);
        assert_eq!(rank(&names, "wh1000 xm4", 9), [2]);
        assert_eq!(rank(&names, "650", 9), [1, 0, 3]);
        assert_eq!(rank(&names, "hafner", 9), [3]);
        assert!(rank(&names, " - ", 9).is_empty());
    }
}
