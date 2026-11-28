//! The inline level: marks, code spans and backslashes inside a run of text.
//!
//! A mark is only a mark if it is closed, so each opening delimiter looks ahead for its
//! closing one and, failing to find it, stays text. Code spans are looked for first and
//! hide their content from the marks around them.

use crate::ast::Inline;

/// Deepest nesting of marks honoured; beyond it delimiters are plain text. Bounds the
/// recursion, and the work, on hostile input.
const MAX_DEPTH: usize = 8;

pub(crate) fn parse(src: &str) -> Vec<Inline> {
    let chars: Vec<char> = src.chars().collect();
    parse_chars(&chars, 0)
}

fn parse_chars(chars: &[char], depth: usize) -> Vec<Inline> {
    let mut out = Vec::new();
    let mut text = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            // A backslash is text and stays visible. It only keeps the punctuation after it
            // from starting or ending a mark, which is what makes `¯\_(ツ)_/¯` come out whole.
            '\\' if chars.get(i + 1).is_some_and(char::is_ascii_punctuation) => {
                text.push(c);
                text.push(chars[i + 1]);
                i += 2;
            }
            '\n' => {
                flush(&mut out, &mut text);
                out.push(Inline::LineBreak);
                i += 1;
            }
            '`' => {
                let ticks = run(chars, i);
                if let Some(end) = code_end(chars, i + ticks, ticks) {
                    flush(&mut out, &mut text);
                    out.push(Inline::Code(chars[i + ticks..end].iter().collect()));
                    i = end + ticks;
                } else {
                    text.extend(std::iter::repeat_n(c, ticks));
                    i += ticks;
                }
            }
            '*' | '_' | '~' | '|' => {
                let delimiters = run(chars, i);
                let found = if depth < MAX_DEPTH {
                    mark(chars, i, depth)
                } else {
                    None
                };
                if let Some(found) = found {
                    text.extend(std::iter::repeat_n(c, found.literal));
                    flush(&mut out, &mut text);
                    out.push(found.node);
                    i = found.end;
                } else {
                    text.extend(std::iter::repeat_n(c, delimiters));
                    i += delimiters;
                }
            }
            _ => {
                text.push(c);
                i += 1;
            }
        }
    }
    flush(&mut out, &mut text);
    out
}

fn flush(out: &mut Vec<Inline>, text: &mut String) {
    if !text.is_empty() {
        out.push(Inline::Text(std::mem::take(text)));
    }
}

/// How many times `chars[at]` is repeated from `at` on.
fn run(chars: &[char], at: usize) -> usize {
    chars[at..].iter().take_while(|c| **c == chars[at]).count()
}

/// Where the code span whose content starts at `from` ends: the next run of exactly
/// `ticks` backticks.
fn code_end(chars: &[char], from: usize, ticks: usize) -> Option<usize> {
    let mut j = from;
    while j < chars.len() {
        if chars[j] == '`' {
            let n = run(chars, j);
            if n == ticks {
                return Some(j);
            }
            j += n;
        } else {
            j += 1;
        }
    }
    None
}

/// A mark found: `literal` delimiters of the run it was in stay text before it, and
/// the text goes on at `end`.
struct Found {
    literal: usize,
    node: Inline,
    end: usize,
}

/// The mark that opens in the run of delimiters at `at`, if any. The longest one that
/// is closed wins (`***` is bold italic, `**` bold, `*` italic), and it opens at the
/// *end* of the run, so that in `***a**` the extra star is the text and `a` is bold.
fn mark(chars: &[char], at: usize, depth: usize) -> Option<Found> {
    let c = chars[at];
    let n = run(chars, at);
    let (shortest, longest) = match c {
        '*' | '_' => (1, 3),
        _ => (2, 2),
    };
    let start = at + n;
    for len in (shortest..=n.min(longest)).rev() {
        if len == 1 && !can_open(chars, c, start - len, start) {
            continue;
        }
        let Some(close) = find_close(chars, start, c, len) else {
            continue;
        };
        return Some(Found {
            literal: n - len,
            node: node(c, len, parse_chars(&chars[start..close], depth + 1)),
            end: close + len,
        });
    }
    None
}

/// An italic opens before something that is not blank, and `_` not inside a word.
fn can_open(chars: &[char], c: char, open: usize, start: usize) -> bool {
    chars.get(start).is_some_and(|next| !next.is_whitespace())
        && (c != '_' || open == 0 || !chars[open - 1].is_alphanumeric())
}

/// Where the `len` delimiters closing a mark whose content starts at `start` begin.
/// They are the last of a run, which leaves the first ones to a mark nested inside:
/// `**a *b***` is bold around `a *b*`. Code spans and escapes are skipped.
fn find_close(chars: &[char], start: usize, c: char, len: usize) -> Option<usize> {
    let mut j = start;
    while j < chars.len() {
        match chars[j] {
            '\\' => j += 2,
            '`' => {
                let ticks = run(chars, j);
                j = code_end(chars, j + ticks, ticks).map_or(j + ticks, |end| end + ticks);
            }
            ch if ch == c => {
                let n = run(chars, j);
                let end = j + n;
                // An even run of single delimiters is a nested bold opening or closing.
                let closes = if len == 1 { n % 2 == 1 } else { n >= len };
                if closes {
                    let close = end - len;
                    if close > start && can_close(chars, c, len, close, end) {
                        return Some(close);
                    }
                }
                j = end;
            }
            _ => j += 1,
        }
    }
    None
}

/// An italic closes after something that is not blank, and `_` not inside a word.
fn can_close(chars: &[char], c: char, len: usize, close: usize, end: usize) -> bool {
    len > 1
        || (!chars[close - 1].is_whitespace()
            && (c != '_' || !chars.get(end).is_some_and(|next| next.is_alphanumeric())))
}

fn node(c: char, len: usize, inner: Vec<Inline>) -> Inline {
    match (c, len) {
        ('*' | '_', 1) => Inline::Italic(inner),
        ('*', 2) => Inline::Bold(inner),
        ('_', 2) => Inline::Underline(inner),
        ('*', _) => Inline::Bold(vec![Inline::Italic(inner)]),
        ('_', _) => Inline::Underline(vec![Inline::Italic(inner)]),
        ('~', _) => Inline::Strikethrough(inner),
        _ => Inline::Spoiler(inner),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Inline::*;

    fn t(text: &str) -> Inline {
        Text(text.to_owned())
    }

    fn code(text: &str) -> Inline {
        Code(text.to_owned())
    }

    #[test]
    fn the_shrug_comes_out_whole_with_no_special_case() {
        assert_eq!(parse(r"¯\_(ツ)_/¯"), [t(r"¯\_(ツ)_/¯")]);
        assert_eq!(
            parse(r"a ¯\_(ツ)_/¯ **b**"),
            [t(r"a ¯\_(ツ)_/¯ "), Inline::Bold(vec![t("b")])]
        );
    }

    #[test]
    fn plain_text_is_one_run() {
        assert_eq!(parse("hello world"), [t("hello world")]);
        assert_eq!(parse(""), []);
        assert_eq!(parse("héllo 🎉 wörld"), [t("héllo 🎉 wörld")]);
    }

    #[test]
    fn each_mark() {
        assert_eq!(parse("**a**"), [Bold(vec![t("a")])]);
        assert_eq!(parse("*a*"), [Italic(vec![t("a")])]);
        assert_eq!(parse("_a_"), [Italic(vec![t("a")])]);
        assert_eq!(parse("__a__"), [Underline(vec![t("a")])]);
        assert_eq!(parse("~~a~~"), [Strikethrough(vec![t("a")])]);
        assert_eq!(parse("||a||"), [Spoiler(vec![t("a")])]);
        assert_eq!(parse("`a`"), [code("a")]);
    }

    #[test]
    fn marks_sit_inside_text() {
        assert_eq!(parse("a **b** c"), [t("a "), Bold(vec![t("b")]), t(" c")]);
    }

    #[test]
    fn three_delimiters_are_two_marks() {
        assert_eq!(parse("***a***"), [Bold(vec![Italic(vec![t("a")])])]);
        assert_eq!(parse("___a___"), [Underline(vec![Italic(vec![t("a")])])]);
    }

    #[test]
    fn marks_nest() {
        assert_eq!(
            parse("**a *b* c**"),
            [Bold(vec![t("a "), Italic(vec![t("b")]), t(" c")])]
        );
        assert_eq!(
            parse("*a **b***"),
            [Italic(vec![t("a "), Bold(vec![t("b")])])]
        );
        assert_eq!(
            parse("**a *b***"),
            [Bold(vec![t("a "), Italic(vec![t("b")])])]
        );
        assert_eq!(parse("__**a**__"), [Underline(vec![Bold(vec![t("a")])])]);
        assert_eq!(
            parse("||~~a~~||"),
            [Spoiler(vec![Strikethrough(vec![t("a")])])]
        );
    }

    #[test]
    fn an_unclosed_mark_is_text() {
        for src in [
            "**a", "*a", "_a", "__a", "~~a", "||a", "`a", "a**", "**", "****",
        ] {
            assert_eq!(parse(src), [t(src)], "{src:?}");
        }
    }

    #[test]
    fn a_single_tilde_or_bar_is_text() {
        assert_eq!(parse("~a~"), [t("~a~")]);
        assert_eq!(parse("|a|"), [t("|a|")]);
        assert_eq!(parse("a | b ~ c"), [t("a | b ~ c")]);
    }

    #[test]
    fn extra_delimiters_stay_text() {
        assert_eq!(parse("***a**"), [t("*"), Bold(vec![t("a")])]);
        assert_eq!(parse("**a*"), [t("*"), Italic(vec![t("a")])]);
    }

    #[test]
    fn an_italic_does_not_touch_blanks() {
        assert_eq!(parse("2 * 3 * 4"), [t("2 * 3 * 4")]);
        assert_eq!(parse("* a*"), [t("* a*")]);
        assert_eq!(parse("*a *"), [t("*a *")]);
    }

    #[test]
    fn an_underscore_inside_a_word_is_text() {
        assert_eq!(parse("snake_case_name"), [t("snake_case_name")]);
        assert_eq!(parse("_a_b"), [t("_a_b")]);
        assert_eq!(parse("a_b_"), [t("a_b_")]);
        assert_eq!(parse("(_a_)"), [t("("), Italic(vec![t("a")]), t(")")]);
    }

    #[test]
    fn a_star_inside_a_word_is_a_mark() {
        assert_eq!(parse("a*b*c"), [t("a"), Italic(vec![t("b")]), t("c")]);
    }

    #[test]
    fn a_backslash_is_text_that_shields_the_punctuation_after_it() {
        assert_eq!(parse(r"\*a\*"), [t(r"\*a\*")]);
        assert_eq!(parse(r"\**a*"), [t(r"\*"), Italic(vec![t("a")])]);
        assert_eq!(parse(r"\\*a*"), [t(r"\\"), Italic(vec![t("a")])]);
        assert_eq!(parse(r"\`a\`"), [t(r"\`a\`")]);
        assert_eq!(parse(r"a\b"), [t(r"a\b")]);
        assert_eq!(parse(r"end\"), [t(r"end\")]);
    }

    #[test]
    fn a_shielded_closer_does_not_close() {
        assert_eq!(parse(r"*a\*"), [t(r"*a\*")]);
        assert_eq!(parse(r"**a\**"), [t("*"), Italic(vec![t(r"a\*")])]);
    }

    #[test]
    fn code_hides_its_content_from_marks() {
        assert_eq!(parse("`**a**`"), [code("**a**")]);
        assert_eq!(
            parse("**a `b**` c**"),
            [Bold(vec![t("a "), code("b**"), t(" c")])]
        );
        assert_eq!(parse(r"`a\*`"), [code(r"a\*")]);
    }

    #[test]
    fn a_code_span_closes_on_the_same_number_of_backticks() {
        assert_eq!(parse("``a ` b``"), [code("a ` b")]);
        assert_eq!(parse("`a``b`"), [code("a``b")]);
        assert_eq!(parse("``a`"), [t("``a`")]);
    }

    #[test]
    fn line_breaks_are_kept_and_marks_span_them() {
        assert_eq!(parse("a\nb"), [t("a"), LineBreak, t("b")]);
        assert_eq!(parse("\n"), [LineBreak]);
        assert_eq!(parse("**a\nb**"), [Bold(vec![t("a"), LineBreak, t("b")])]);
        assert_eq!(parse("`a\nb`"), [code("a\nb")]);
    }

    #[test]
    fn unrelated_marks_in_a_row() {
        assert_eq!(
            parse("**a** and *b*"),
            [Bold(vec![t("a")]), t(" and "), Italic(vec![t("b")])]
        );
    }

    #[test]
    fn links_mentions_and_emoji_are_left_alone() {
        for src in [
            "https://example.com/a_b_c?x=1",
            "<@123> <#456> <@&789>",
            "<:my_emoji:123> <a:dance_:456>",
        ] {
            assert_eq!(parse(src), [t(src)], "{src:?}");
        }
    }

    #[test]
    fn nesting_is_bounded() {
        let deep = format!("{}a{}", "*_".repeat(500), "_*".repeat(500));
        // Must terminate without exhausting the stack; the shape does not matter.
        let _ = parse(&deep);
        let unclosed = "*a ".repeat(2000);
        let _ = parse(&unclosed);
    }
}
