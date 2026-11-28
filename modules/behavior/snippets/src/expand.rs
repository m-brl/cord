//! Finding the triggers in a message and putting expansions in their place. Pure.

use crate::set::{SnippetSet, is_name_char};

const TRIGGER: char = ';';

/// `text` with each `;name` replaced by what the snippet stands for. `now` is the time,
/// in seconds since the Unix epoch.
pub(crate) fn expand(set: &SnippetSet, text: &str, now: i64) -> String {
    if !text.contains(TRIGGER) {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut in_code = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '`' {
            in_code = !in_code;
        }
        let starts_word = i == 0 || chars[i - 1].is_whitespace();
        if c == TRIGGER && starts_word && !in_code {
            if let Some((used, expansion)) = expansion(set, &chars[i + 1..], now) {
                out.push_str(&expansion);
                i += 1 + used;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// The expansion of the trigger whose name starts `rest`, and how many chars of `rest`
/// it used up: the name, and the arguments when the snippet takes some and they follow
/// in parentheses.
fn expansion(set: &SnippetSet, rest: &[char], now: i64) -> Option<(usize, String)> {
    let name_len = rest.iter().take_while(|c| is_name_char(**c)).count();
    let name: String = rest[..name_len].iter().collect();
    let snippet = set.get(&name)?;
    let mut used = name_len;
    let mut args = Vec::new();
    if snippet.arity() > 0 && rest.get(name_len) == Some(&'(') {
        let close = rest[name_len..]
            .iter()
            .position(|c| matches!(c, ')' | '\n'))
            .filter(|at| rest[name_len + at] == ')');
        if let Some(close) = close {
            let inside: String = rest[name_len + 1..name_len + close].iter().collect();
            args = inside.split(',').map(|arg| arg.trim().to_owned()).collect();
            used = name_len + close + 1;
        }
    }
    Some((used, snippet.render(&args, now)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_700_000_000;

    fn set() -> SnippetSet {
        SnippetSet::parse(
            "shrug = ¯\\_(ツ)_/¯\n\
             sig = Best,\\nMe\n\
             hello = Hello {1}, welcome to {2}!\n\
             today = it is {date}\n\
             loop = ;shrug\n",
        )
        .unwrap()
    }

    fn run(text: &str) -> String {
        expand(&set(), text, NOW)
    }

    #[test]
    fn a_snippet_replaces_its_trigger() {
        assert_eq!(run(";shrug"), "¯\\_(ツ)_/¯");
        assert_eq!(run("well ;shrug ok"), "well ¯\\_(ツ)_/¯ ok");
        assert_eq!(run("a\n;sig"), "a\nBest,\nMe");
    }

    #[test]
    fn several_triggers() {
        assert_eq!(run(";today ;today"), "it is 2023-11-14 it is 2023-11-14");
    }

    #[test]
    fn text_without_a_trigger_is_unchanged() {
        for text in ["", "hello", "a; b", "end;", "naïve ;) :;"] {
            assert_eq!(run(text), text);
        }
    }

    #[test]
    fn the_name_ignores_case_and_ends_at_punctuation() {
        assert_eq!(run(";SHRUG"), "¯\\_(ツ)_/¯");
        assert_eq!(run(";shrug."), "¯\\_(ツ)_/¯.");
        assert_eq!(run("(;shrug)"), "(;shrug)", "a trigger starts a word");
    }

    #[test]
    fn unknown_names_are_left_alone() {
        assert_eq!(run(";nope"), ";nope");
        assert_eq!(run(";shrugging"), ";shrugging");
        assert_eq!(run(";"), ";");
    }

    #[test]
    fn a_trigger_must_start_a_word() {
        assert_eq!(run("a;shrug"), "a;shrug");
        assert_eq!(run("http://x;shrug"), "http://x;shrug");
    }

    #[test]
    fn an_escaped_trigger_is_left_alone() {
        assert_eq!(run(r"\;shrug"), r"\;shrug");
    }

    #[test]
    fn code_is_left_alone() {
        assert_eq!(run("`;shrug`"), "`;shrug`");
        assert_eq!(run("```\n;shrug\n```"), "```\n;shrug\n```");
        assert_eq!(run("`a` ;shrug"), "`a` ¯\\_(ツ)_/¯");
    }

    #[test]
    fn arguments_follow_in_parentheses() {
        assert_eq!(run(";hello(Bob, cord)"), "Hello Bob, welcome to cord!");
        assert_eq!(run(";hello(Bob)"), "Hello Bob, welcome to !");
        assert_eq!(run("x ;hello(Bob) y"), "x Hello Bob, welcome to ! y");
    }

    #[test]
    fn parentheses_are_text_when_the_snippet_takes_no_argument() {
        assert_eq!(run(";shrug(sigh)"), "¯\\_(ツ)_/¯(sigh)");
    }

    #[test]
    fn an_unclosed_or_broken_argument_list_is_text() {
        assert_eq!(run(";hello(Bob"), "Hello , welcome to !(Bob");
        assert_eq!(run(";hello(Bob\n)"), "Hello , welcome to !(Bob\n)");
        assert_eq!(run(";hello"), "Hello , welcome to !");
    }

    #[test]
    fn an_expansion_is_not_expanded_again() {
        assert_eq!(run(";loop"), ";shrug");
    }

    #[test]
    fn non_ascii_text_survives() {
        assert_eq!(run("héllo 🎉 ;shrug ñ"), "héllo 🎉 ¯\\_(ツ)_/¯ ñ");
    }
}
