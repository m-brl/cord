//! Discord-flavoured markdown, parsed into an AST.
//!
//! [`parse`] turns the content of a message into [`Block`]s of [`Inline`]s and never
//! fails: whatever is not valid markdown stays text, as it does on Discord. The AST says
//! *what* the text is (bold, a quote, a spoiler…) and nothing of how it looks, so each
//! frontend renders it its own way. The crate is pure: no IO, no dependencies.
//!
//! This is Discord's dialect, not CommonMark: `__` underlines, `||` hides a spoiler, a
//! `>>> ` quote runs to the end of the message, and a `_` inside a word (`snake_case`)
//! starts nothing.
//!
//! Handled: `**bold**`, `*italic*` / `_italic_`, `__underline__`, `~~strikethrough~~`,
//! `||spoiler||`, `` `code` ``, fenced code blocks and `> quotes`, with the marks
//! nesting freely. A `\` is text and stays visible; it only shields the punctuation after
//! it from being a mark, so `¯\_(ツ)_/¯` is shown as typed. Links, mentions and emoji are
//! left as text.

mod ast;
mod block;
mod inline;

pub use ast::{Block, Inline};

/// Parses the content of a message.
pub fn parse(content: &str) -> Vec<Block> {
    block::parse(content)
}
