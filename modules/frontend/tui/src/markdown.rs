//! Markdown AST to styled lines. Pure: never draws.

use cord_markdown::{Block, Inline};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

/// Drawn before each line of a quote.
const QUOTE_BAR: &str = "▎ ";

/// Stands for each hidden character of a spoiler.
const HIDDEN: char = '█';

const CODE: Color = Color::Yellow;

/// The lines of `blocks`, each a run of spans. Spoilers are drawn hidden: the raw text of
/// a message is in its details.
pub fn lines(blocks: &[Block]) -> Vec<Vec<Span<'static>>> {
    let mut out = Vec::new();
    for block in blocks {
        match block {
            Block::Text(inlines) => {
                let mut writer = Writer::default();
                writer.inlines(inlines, Style::new(), false);
                out.extend(writer.finish());
            }
            Block::Quote(inner) => {
                let bar = Style::new().fg(Color::DarkGray);
                for mut line in lines(inner) {
                    line.insert(0, Span::styled(QUOTE_BAR, bar));
                    out.push(line);
                }
            }
            Block::CodeBlock { code, .. } => {
                let style = Style::new().fg(CODE);
                out.extend(
                    code.split('\n')
                        .map(|line| vec![Span::styled(line.to_owned(), style)]),
                );
            }
        }
    }
    out
}

/// Lays inlines out on lines, a line feed starting a new one.
#[derive(Default)]
struct Writer {
    lines: Vec<Vec<Span<'static>>>,
    current: Vec<Span<'static>>,
}

impl Writer {
    fn inlines(&mut self, inlines: &[Inline], style: Style, hidden: bool) {
        for inline in inlines {
            match inline {
                Inline::Text(text) => self.text(text, style, hidden),
                Inline::LineBreak => self.line_break(),
                Inline::Code(code) => self.text(code, style.fg(CODE), hidden),
                Inline::Bold(inner) => {
                    self.inlines(inner, style.add_modifier(Modifier::BOLD), hidden);
                }
                Inline::Italic(inner) => {
                    self.inlines(inner, style.add_modifier(Modifier::ITALIC), hidden);
                }
                Inline::Underline(inner) => {
                    self.inlines(inner, style.add_modifier(Modifier::UNDERLINED), hidden);
                }
                Inline::Strikethrough(inner) => {
                    self.inlines(inner, style.add_modifier(Modifier::CROSSED_OUT), hidden);
                }
                Inline::Spoiler(inner) => self.inlines(inner, style.fg(Color::DarkGray), true),
            }
        }
    }

    /// `text` may hold line feeds (code spans do).
    fn text(&mut self, text: &str, style: Style, hidden: bool) {
        for (n, part) in text.split('\n').enumerate() {
            if n > 0 {
                self.line_break();
            }
            if part.is_empty() {
                continue;
            }
            let shown = if hidden {
                part.chars()
                    .map(|c| if c.is_whitespace() { c } else { HIDDEN })
                    .collect()
            } else {
                part.to_owned()
            };
            self.current.push(Span::styled(shown, style));
        }
    }

    fn line_break(&mut self) {
        self.lines.push(std::mem::take(&mut self.current));
    }

    fn finish(mut self) -> Vec<Vec<Span<'static>>> {
        self.lines.push(self.current);
        self.lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(lines: &[Vec<Span<'_>>]) -> Vec<String> {
        lines
            .iter()
            .map(|line| line.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    fn render(src: &str) -> Vec<Vec<Span<'static>>> {
        lines(&cord_markdown::parse(src))
    }

    /// The style of the span showing `text`.
    fn style_of(lines: &[Vec<Span<'static>>], text: &str) -> Style {
        lines
            .iter()
            .flatten()
            .find(|s| s.content == text)
            .unwrap_or_else(|| panic!("no span {text:?} in {lines:?}"))
            .style
    }

    #[test]
    fn marks_become_modifiers_and_markers_disappear() {
        let out = render("a **b** *c* __d__ ~~e~~");
        assert_eq!(plain(&out), ["a b c d e"]);
        assert!(style_of(&out, "b").add_modifier.contains(Modifier::BOLD));
        assert!(style_of(&out, "c").add_modifier.contains(Modifier::ITALIC));
        assert!(
            style_of(&out, "d")
                .add_modifier
                .contains(Modifier::UNDERLINED)
        );
        assert!(
            style_of(&out, "e")
                .add_modifier
                .contains(Modifier::CROSSED_OUT)
        );
    }

    #[test]
    fn nested_marks_add_up() {
        let out = render("***a***");
        let modifier = style_of(&out, "a").add_modifier;
        assert!(modifier.contains(Modifier::BOLD | Modifier::ITALIC));
    }

    #[test]
    fn a_spoiler_is_hidden_but_keeps_its_shape() {
        assert_eq!(plain(&render("a ||b c|| d")), ["a █ █ d"]);
        assert_eq!(plain(&render("||**b**||")), ["█"]);
    }

    #[test]
    fn code_keeps_its_markers_and_its_lines() {
        assert_eq!(plain(&render("`**a**`")), ["**a**"]);
        assert_eq!(plain(&render("```\none\n\ntwo\n```")), ["one", "", "two"]);
        assert_eq!(style_of(&render("`a`"), "a").fg, Some(CODE));
    }

    #[test]
    fn the_shrug_is_shown_whole() {
        assert_eq!(plain(&render(r"¯\_(ツ)_/¯")), [r"¯\_(ツ)_/¯"]);
    }

    #[test]
    fn a_quote_has_a_bar_on_each_line() {
        assert_eq!(plain(&render("> a\n> b")), ["▎ a", "▎ b"]);
        assert_eq!(plain(&render(">>> a\nb")), ["▎ a", "▎ b"]);
    }

    #[test]
    fn line_feeds_make_lines() {
        assert_eq!(plain(&render("a\n\nb")), ["a", "", "b"]);
        assert_eq!(plain(&render("**a\nb**")), ["a", "b"]);
        assert_eq!(plain(&render("")), Vec::<String>::new());
    }
}
