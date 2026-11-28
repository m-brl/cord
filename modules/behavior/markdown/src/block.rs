//! The block level: fenced code, quotes, and the text between them.
//!
//! The content is first cut at its code fences, which can open anywhere, even in the
//! middle of a line. What lies between them is then read line by line for quotes, and
//! handed to the inline parser.

use crate::ast::Block;
use crate::inline;

const FENCE: &str = "```";
const QUOTE: &str = "> ";
const QUOTE_REST: &str = ">>> ";

/// A piece of the content, before quotes.
#[derive(Debug, Clone, Copy)]
enum Segment<'a> {
    Text {
        text: &'a str,
        /// Whether `text` starts a line of the message, where a quote may begin.
        line_start: bool,
    },
    Code {
        lang: Option<&'a str>,
        code: &'a str,
    },
}

pub(crate) fn parse(content: &str) -> Vec<Block> {
    blocks(&segments(content), true)
}

/// The content cut at its code fences. The line feed that sets a fence apart from the
/// text around it is not part of that text.
fn segments(content: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut rest = content;
    let mut line_start = true;
    while let Some(fence) = find_fence(rest) {
        let before = &rest[..fence.open];
        push_text(
            &mut out,
            before.strip_suffix('\n').unwrap_or(before),
            line_start,
        );
        out.push(code(&rest[fence.body.clone()]));
        rest = &rest[fence.after..];
        line_start = rest.starts_with('\n');
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    push_text(&mut out, rest, line_start);
    out
}

fn push_text<'a>(out: &mut Vec<Segment<'a>>, text: &'a str, line_start: bool) {
    if !text.is_empty() {
        out.push(Segment::Text { text, line_start });
    }
}

/// A code fence: where it opens, what is between the fences, where the text resumes.
struct Fence {
    open: usize,
    body: std::ops::Range<usize>,
    after: usize,
}

/// The first closed fence of `s`. An escaped one, or one with nothing in it, is text.
fn find_fence(s: &str) -> Option<Fence> {
    let mut from = 0;
    while let Some(found) = s[from..].find(FENCE) {
        let open = from + found;
        if s[..open].ends_with('\\') {
            from = open + 1;
            continue;
        }
        let start = open + FENCE.len();
        let len = s[start..].find(FENCE)?;
        if len == 0 {
            from = start + FENCE.len();
            continue;
        }
        return Some(Fence {
            open,
            body: start..start + len,
            after: start + len + FENCE.len(),
        });
    }
    None
}

/// What is between two fences: an optional language on the first line, then the code.
fn code(body: &str) -> Segment<'_> {
    let (lang, code) = match body.split_once('\n') {
        Some((first, rest)) if is_lang(first.trim()) && !rest.is_empty() => {
            let lang = first.trim();
            ((!lang.is_empty()).then_some(lang), rest)
        }
        _ => (None, body),
    };
    Segment::Code {
        lang,
        code: code.strip_suffix('\n').unwrap_or(code),
    }
}

fn is_lang(s: &str) -> bool {
    s.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '#' | '-' | '.'))
}

/// `quotes` is false inside a quote: Discord does not nest them.
fn blocks(segments: &[Segment<'_>], quotes: bool) -> Vec<Block> {
    let mut out = Vec::new();
    for (i, segment) in segments.iter().enumerate() {
        match *segment {
            Segment::Code { lang, code } => out.push(Block::CodeBlock {
                lang: lang.map(str::to_owned),
                code: code.to_owned(),
            }),
            Segment::Text { text, line_start } => {
                if let Some(rest) = text_blocks(&mut out, text, line_start, quotes) {
                    // `>>> ` quotes all that follows, code blocks included.
                    let mut quoted = vec![Segment::Text {
                        text: rest,
                        line_start: true,
                    }];
                    quoted.extend_from_slice(&segments[i + 1..]);
                    let quoted = blocks(&quoted, false);
                    if !quoted.is_empty() {
                        out.push(Block::Quote(quoted));
                    }
                    return out;
                }
            }
        }
    }
    out
}

/// Appends the blocks of `text`: runs of `> ` lines are quotes, the other lines are text.
/// Returns what follows a `>>> `, if the text has one, for the caller to quote.
fn text_blocks<'a>(
    out: &mut Vec<Block>,
    text: &'a str,
    line_start: bool,
    quotes: bool,
) -> Option<&'a str> {
    let mut plain: Vec<&str> = Vec::new();
    let mut quoted: Vec<&str> = Vec::new();
    let mut offset = 0;
    for (n, raw) in text.split_inclusive('\n').enumerate() {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        if quotes && (n > 0 || line_start) {
            if line.starts_with(QUOTE_REST) {
                flush_text(out, &mut plain);
                flush_quote(out, &mut quoted);
                return Some(&text[offset + QUOTE_REST.len()..]);
            }
            if let Some(line) = line.strip_prefix(QUOTE) {
                flush_text(out, &mut plain);
                quoted.push(line);
                offset += raw.len();
                continue;
            }
        }
        flush_quote(out, &mut quoted);
        plain.push(line);
        offset += raw.len();
    }
    flush_text(out, &mut plain);
    flush_quote(out, &mut quoted);
    None
}

fn flush_text(out: &mut Vec<Block>, lines: &mut Vec<&str>) {
    let inlines = inline::parse(&lines.join("\n"));
    lines.clear();
    if !inlines.is_empty() {
        out.push(Block::Text(inlines));
    }
}

fn flush_quote(out: &mut Vec<Block>, lines: &mut Vec<&str>) {
    let inlines = inline::parse(&lines.join("\n"));
    lines.clear();
    if !inlines.is_empty() {
        out.push(Block::Quote(vec![Block::Text(inlines)]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::Inline;

    fn text(s: &str) -> Block {
        Block::Text(vec![Inline::Text(s.to_owned())])
    }

    fn quote(s: &str) -> Block {
        Block::Quote(vec![text(s)])
    }

    fn fenced(lang: Option<&str>, code: &str) -> Block {
        Block::CodeBlock {
            lang: lang.map(str::to_owned),
            code: code.to_owned(),
        }
    }

    #[test]
    fn plain_text_is_one_block() {
        assert_eq!(parse("hello"), [text("hello")]);
        assert_eq!(parse(""), []);
        assert_eq!(
            parse("a\nb"),
            [Block::Text(vec![
                Inline::Text("a".to_owned()),
                Inline::LineBreak,
                Inline::Text("b".to_owned()),
            ])]
        );
    }

    #[test]
    fn a_code_block() {
        assert_eq!(parse("```\nfoo\nbar\n```"), [fenced(None, "foo\nbar")]);
        assert_eq!(parse("```foo```"), [fenced(None, "foo")]);
        assert_eq!(parse("```\nfoo```"), [fenced(None, "foo")]);
    }

    #[test]
    fn a_code_block_names_its_language() {
        assert_eq!(
            parse("```rust\nfn main() {}\n```"),
            [fenced(Some("rust"), "fn main() {}")]
        );
        assert_eq!(parse("```c++\nx\n```"), [fenced(Some("c++"), "x")]);
    }

    #[test]
    fn a_first_line_that_is_not_a_language_is_code() {
        assert_eq!(
            parse("```hello world\nx\n```"),
            [fenced(None, "hello world\nx")]
        );
        assert_eq!(parse("```rust\n```"), [fenced(None, "rust")]);
    }

    #[test]
    fn code_is_not_parsed() {
        assert_eq!(parse("```\n**a** > b\n```"), [fenced(None, "**a** > b")]);
    }

    #[test]
    fn text_around_a_code_block() {
        assert_eq!(
            parse("before\n```\ncode\n```\nafter"),
            [text("before"), fenced(None, "code"), text("after")]
        );
        assert_eq!(
            parse("a ```b``` c"),
            [text("a "), fenced(None, "b"), text(" c")]
        );
    }

    #[test]
    fn several_code_blocks() {
        assert_eq!(
            parse("```a```\n```b```"),
            [fenced(None, "a"), fenced(None, "b")]
        );
    }

    #[test]
    fn an_unclosed_or_empty_or_escaped_fence_is_text() {
        for src in ["```rust\nfn", "``````", r"\```a```"] {
            let blocks = parse(src);
            assert!(
                blocks.iter().all(|b| matches!(b, Block::Text(_))),
                "{src:?}: {blocks:?}"
            );
        }
    }

    #[test]
    fn a_quote() {
        assert_eq!(parse("> hi"), [quote("hi")]);
        assert_eq!(
            parse("> a\n> b"),
            [Block::Quote(vec![Block::Text(vec![
                Inline::Text("a".to_owned()),
                Inline::LineBreak,
                Inline::Text("b".to_owned()),
            ])])]
        );
    }

    #[test]
    fn a_quote_needs_its_space_and_the_start_of_a_line() {
        assert_eq!(parse(">hi"), [text(">hi")]);
        assert_eq!(parse("a > b"), [text("a > b")]);
    }

    #[test]
    fn a_quote_ends_with_its_lines() {
        assert_eq!(parse("a\n> b\nc"), [text("a"), quote("b"), text("c")]);
    }

    #[test]
    fn a_quote_is_parsed_for_marks() {
        assert_eq!(
            parse("> **a**"),
            [Block::Quote(vec![Block::Text(vec![Inline::Bold(vec![
                Inline::Text("a".to_owned())
            ])])])]
        );
    }

    #[test]
    fn a_long_quote_takes_everything_after_it() {
        assert_eq!(
            parse("a\n>>> b\nc\n```\nd\n```"),
            [
                text("a"),
                Block::Quote(vec![
                    Block::Text(vec![
                        Inline::Text("b".to_owned()),
                        Inline::LineBreak,
                        Inline::Text("c".to_owned()),
                    ]),
                    fenced(None, "d"),
                ])
            ]
        );
    }

    #[test]
    fn a_long_quote_can_follow_a_code_block() {
        assert_eq!(
            parse("```x```\n>>> a"),
            [fenced(None, "x"), Block::Quote(vec![text("a")])]
        );
    }

    #[test]
    fn quotes_do_not_nest() {
        assert_eq!(parse(">>> > a"), [Block::Quote(vec![text("> a")])]);
        assert_eq!(parse(">>> >>> a"), [Block::Quote(vec![text(">>> a")])]);
    }

    #[test]
    fn an_empty_quote_is_dropped() {
        assert_eq!(parse(">>> "), []);
        assert_eq!(parse("> "), []);
    }
}
