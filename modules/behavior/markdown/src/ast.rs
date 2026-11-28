/// A part of a message that is laid out on lines of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    /// Running text. Its lines are separated by [`Inline::LineBreak`]s, and a mark may
    /// span several of them.
    Text(Vec<Inline>),
    /// `> a quote` (one per run of lines) or `>>> a quote` up to the end of the message.
    Quote(Vec<Block>),
    /// A fenced code block. Its content is taken as it is, marks included.
    CodeBlock {
        /// The language named after the opening fence, if any.
        lang: Option<String>,
        code: String,
    },
}

/// A piece of text inside a [`Block::Text`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    Text(String),
    Bold(Vec<Inline>),
    Italic(Vec<Inline>),
    Underline(Vec<Inline>),
    Strikethrough(Vec<Inline>),
    /// Hidden until revealed. Frontends decide what hiding means.
    Spoiler(Vec<Inline>),
    /// Inline code: its content is not parsed, and may contain line feeds.
    Code(String),
    LineBreak,
}
