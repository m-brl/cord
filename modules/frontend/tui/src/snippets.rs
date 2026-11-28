//! Tab completion of snippets while writing. Pure.
//!
//! The expansion itself is done by `cord-snippets` when the message is sent; this only
//! helps typing the `;name` that triggers it.

use cord_snippets::SnippetSet;

use crate::complete::Candidate;

/// Most candidates offered at once.
const MAX_CANDIDATES: usize = 50;

/// Completion of the `;word` that ends `line` (the text before the cursor): the char
/// index where it starts, and the snippets whose name starts with it. The label shows
/// what the snippet expands to, one line of it. Nothing when the cursor is not at the
/// end of a `;word` that starts a word, outside code.
pub fn candidates(set: &SnippetSet, line: &str) -> (usize, Vec<Candidate>) {
    let chars: Vec<char> = line.chars().collect();
    let word = chars.iter().rev().take_while(|c| is_name_char(**c)).count();
    let at = chars.len() - word;
    let is_trigger = at > 0
        && chars[at - 1] == ';'
        && (at == 1 || chars[at - 2].is_whitespace())
        && chars[..at].iter().filter(|c| **c == '`').count() % 2 == 0;
    if !is_trigger {
        return (0, Vec::new());
    }
    let typed: String = chars[at..].iter().collect::<String>().to_lowercase();
    let mut matching: Vec<_> = set
        .iter()
        .filter(|(name, _)| name.starts_with(&typed))
        .collect();
    matching.sort_by_key(|(name, _)| *name);
    matching.truncate(MAX_CANDIDATES);
    let found = matching
        .into_iter()
        .map(|(name, snippet)| {
            // A snippet with arguments is completed up to its parenthesis, a plain one
            // like a mention: followed by the space that ends the word.
            let end = if snippet.arity() > 0 { "(" } else { " " };
            Candidate {
                text: format!(";{name}{end}"),
                label: format!(";{name}  {}", one_line(snippet.source())),
            }
        })
        .collect();
    (at - 1, found)
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-')
}

/// `text` on one line, a line feed shown as `↵`.
fn one_line(text: &str) -> String {
    text.replace('\n', "↵")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> SnippetSet {
        SnippetSet::parse(
            "shrug = ¯\\_(ツ)_/¯\n\
             sig = Best,\\nMe\n\
             Hello = Hello {1}!\n",
        )
        .unwrap()
    }

    fn texts(candidates: &[Candidate]) -> Vec<&str> {
        candidates.iter().map(|c| c.text.as_str()).collect()
    }

    #[test]
    fn a_semicolon_lists_every_snippet_in_order() {
        let (start, found) = candidates(&set(), "hi ;");
        assert_eq!(start, 3);
        assert_eq!(texts(&found), [";hello(", ";shrug ", ";sig "]);
    }

    #[test]
    fn the_typed_start_narrows_the_list_in_any_case() {
        let (start, found) = candidates(&set(), ";SH");
        assert_eq!((start, texts(&found)), (0, vec![";shrug "]));
        assert!(candidates(&set(), ";zz").1.is_empty());
    }

    #[test]
    fn the_label_shows_the_expansion_on_one_line() {
        let (_, found) = candidates(&set(), ";si");
        assert_eq!(found[0].label, ";sig  Best,↵Me");
        let (_, found) = candidates(&set(), ";he");
        assert_eq!(found[0].label, ";hello  Hello {1}!");
    }

    #[test]
    fn a_semicolon_that_starts_nothing_completes_nothing() {
        for line in ["a;sh", "http://x;sh", "`;sh", "```\n;sh", "hi", "", "sh"] {
            assert!(candidates(&set(), line).1.is_empty(), "{line:?}");
        }
    }

    #[test]
    fn a_trigger_after_code_or_a_line_feed_completes() {
        assert_eq!(candidates(&set(), "`a` ;sh").0, 4);
        assert_eq!(candidates(&set(), "a\n;sh").0, 2);
    }

    #[test]
    fn no_snippets_no_candidates() {
        assert!(candidates(&SnippetSet::default(), ";").1.is_empty());
    }
}
