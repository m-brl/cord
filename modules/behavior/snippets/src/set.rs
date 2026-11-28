use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use crate::SnippetError;
use crate::template::Snippet;

/// The snippets a user defined, by name (case does not matter).
#[derive(Debug, Default, Clone)]
pub struct SnippetSet {
    snippets: HashMap<String, Snippet>,
}

impl SnippetSet {
    /// `$XDG_CONFIG_HOME/cord/snippets` (or `~/.config/cord/snippets`).
    pub fn default_path() -> Option<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
        Some(config.join("cord").join("snippets"))
    }

    /// Reads the snippet file at `path`. A file that does not exist is an empty set:
    /// having no snippets is not a mistake.
    pub fn load(path: &Path) -> Result<Self, SnippetError> {
        match std::fs::read_to_string(path) {
            Ok(source) => Self::parse(&source),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(SnippetError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    /// Parses the content of a snippet file: `name = expansion` lines, blank lines, and
    /// `#` comments. A line that cannot be read is an error rather than a snippet that
    /// silently does nothing.
    pub fn parse(source: &str) -> Result<Self, SnippetError> {
        let mut set = Self::default();
        for (n, line) in source.lines().enumerate() {
            let syntax = |reason: &str| SnippetError::Syntax {
                line: n + 1,
                reason: reason.to_owned(),
            };
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (name, body) = line
                .split_once('=')
                .ok_or_else(|| syntax("expected `name = expansion`"))?;
            let name = name.trim();
            if !is_name(name) {
                return Err(syntax(
                    "the name must be made of letters, digits, `_` and `-`",
                ));
            }
            let body = unescape(body.trim());
            if body.is_empty() {
                return Err(syntax("the expansion is empty"));
            }
            if set
                .snippets
                .insert(name.to_lowercase(), Snippet::parse(&body))
                .is_some()
            {
                return Err(syntax(&format!("`{name}` is defined twice")));
            }
        }
        Ok(set)
    }

    pub fn is_empty(&self) -> bool {
        self.snippets.is_empty()
    }

    pub fn len(&self) -> usize {
        self.snippets.len()
    }

    /// Every snippet with its name, which is lowercase. In no particular order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Snippet)> {
        self.snippets
            .iter()
            .map(|(name, snippet)| (name.as_str(), snippet))
    }

    /// The snippet called `name`, in any case.
    pub fn get(&self, name: &str) -> Option<&Snippet> {
        self.snippets.get(&name.to_lowercase())
    }
}

/// Whether `c` can be part of a snippet's name.
pub(crate) fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-')
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(is_name_char)
}

/// `\n` is a line feed and `\\` a backslash; any other backslash stays.
fn unescape(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some('n')) => {
                out.push('\n');
                chars.next();
            }
            ('\\', Some('\\')) => {
                out.push('\\');
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_of(source: &str) -> usize {
        match SnippetSet::parse(source) {
            Err(SnippetError::Syntax { line, .. }) => line,
            other => panic!("{source:?} should not parse: {other:?}"),
        }
    }

    #[test]
    fn reads_snippets_comments_and_blank_lines() {
        let set =
            SnippetSet::parse("# my snippets\n\nshrug = ¯\\_(ツ)_/¯\n  sig=a\\nb  \n").unwrap();
        assert_eq!(set.len(), 2);
        assert!(set.get("shrug").is_some());
        assert!(set.get("sig").is_some());
        assert!(set.get("nope").is_none());
    }

    #[test]
    fn lists_snippets_with_their_source() {
        let set = SnippetSet::parse("b = {1} x\na = y").unwrap();
        let mut all: Vec<_> = set.iter().map(|(n, s)| (n, s.source())).collect();
        all.sort();
        assert_eq!(all, [("a", "y"), ("b", "{1} x")]);
    }

    #[test]
    fn names_ignore_case() {
        let set = SnippetSet::parse("Shrug = x").unwrap();
        assert!(set.get("shrug").is_some());
        assert!(set.get("SHRUG").is_some());
    }

    #[test]
    fn an_expansion_may_contain_an_equals_sign() {
        let set = SnippetSet::parse("eq = a = b").unwrap();
        assert_eq!(set.get("eq").unwrap().render(&[], 0), "a = b");
    }

    #[test]
    fn escapes() {
        let set = SnippetSet::parse(r"a = one\ntwo\\n \_ \x").unwrap();
        assert_eq!(set.get("a").unwrap().render(&[], 0), "one\ntwo\\n \\_ \\x");
    }

    #[test]
    fn bad_lines_are_errors_with_their_number() {
        assert_eq!(line_of("a = b\nnot a snippet"), 2);
        assert_eq!(line_of("= x"), 1);
        assert_eq!(line_of("a b = x"), 1);
        assert_eq!(line_of("# c\n\na ="), 3);
        assert_eq!(line_of("a = 1\nA = 2"), 2);
    }

    #[test]
    fn a_missing_file_is_an_empty_set() {
        let path = std::env::temp_dir().join("cord-snippets-test-no-such-file");
        assert!(SnippetSet::load(&path).unwrap().is_empty());
    }
}
