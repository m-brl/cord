//! What a snippet expands to: text with holes for arguments and for the time.

/// A value filled in when the message is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variable {
    Date,
    Time,
    DateTime,
    /// A Discord timestamp, which each reader sees in their own time zone.
    Now,
}

impl Variable {
    fn named(name: &str) -> Option<Self> {
        match name {
            "date" => Some(Self::Date),
            "time" => Some(Self::Time),
            "datetime" => Some(Self::DateTime),
            "now" => Some(Self::Now),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Text(String),
    Variable(Variable),
    /// `{1}` is `Argument(1)`.
    Argument(usize),
}

/// The expansion of a snippet, parsed once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    source: String,
    parts: Vec<Part>,
    /// The highest argument used: 0 when the snippet takes none.
    arity: usize,
}

impl Snippet {
    /// Reads `{…}` placeholders out of `body`. What is not a known placeholder is text.
    pub(crate) fn parse(body: &str) -> Self {
        let chars: Vec<char> = body.chars().collect();
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut i = 0;
        while i < chars.len() {
            match (chars[i], chars.get(i + 1)) {
                ('{', Some('{')) => {
                    text.push('{');
                    i += 2;
                }
                ('}', Some('}')) => {
                    text.push('}');
                    i += 2;
                }
                ('{', _) => match placeholder(&chars[i + 1..]) {
                    Some((part, len)) => {
                        if !text.is_empty() {
                            parts.push(Part::Text(std::mem::take(&mut text)));
                        }
                        parts.push(part);
                        i += len + 2;
                    }
                    None => {
                        text.push('{');
                        i += 1;
                    }
                },
                (c, _) => {
                    text.push(c);
                    i += 1;
                }
            }
        }
        if !text.is_empty() {
            parts.push(Part::Text(text));
        }
        let arity = parts
            .iter()
            .filter_map(|part| match part {
                Part::Argument(n) => Some(*n),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        Self {
            source: body.to_owned(),
            parts,
            arity,
        }
    }

    /// The expansion as written in the snippet file, placeholders included.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// How many arguments the snippet reads.
    pub fn arity(&self) -> usize {
        self.arity
    }

    /// The expansion, with `args` for `{1}`… (a missing one is empty) and `now` for the
    /// time, in seconds since the Unix epoch.
    pub(crate) fn render(&self, args: &[String], now: i64) -> String {
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Text(text) => out.push_str(text),
                Part::Argument(n) => {
                    if let Some(arg) = args.get(n - 1) {
                        out.push_str(arg);
                    }
                }
                Part::Variable(Variable::Date) => out.push_str(&crate::clock::date(now)),
                Part::Variable(Variable::Time) => out.push_str(&crate::clock::time(now)),
                Part::Variable(Variable::DateTime) => {
                    out.push_str(&crate::clock::date(now));
                    out.push(' ');
                    out.push_str(&crate::clock::time(now));
                }
                Part::Variable(Variable::Now) => out.push_str(&format!("<t:{now}:f>")),
            }
        }
        out
    }
}

/// The placeholder whose name starts `after` an opening brace, and the length of that
/// name (the closing brace is not counted).
fn placeholder(after: &[char]) -> Option<(Part, usize)> {
    let len = after.iter().position(|c| *c == '}')?;
    let name: String = after[..len].iter().collect();
    let part = match name.parse::<usize>() {
        Ok(n @ 1..=9) if name.len() == 1 => Part::Argument(n),
        Ok(_) => return None,
        Err(_) => Part::Variable(Variable::named(&name)?),
    };
    Some((part, len))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_700_000_000;

    fn render(body: &str, args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        Snippet::parse(body).render(&args, NOW)
    }

    #[test]
    fn plain_text_is_unchanged() {
        assert_eq!(render("¯\\_(ツ)_/¯", &[]), "¯\\_(ツ)_/¯");
        assert_eq!(Snippet::parse("a").arity(), 0);
    }

    #[test]
    fn variables() {
        assert_eq!(render("{date}", &[]), "2023-11-14");
        assert_eq!(render("{time}", &[]), "22:13");
        assert_eq!(render("{datetime}", &[]), "2023-11-14 22:13");
        assert_eq!(render("{now}", &[]), "<t:1700000000:f>");
        assert_eq!(render("on {date} at {time}", &[]), "on 2023-11-14 at 22:13");
    }

    #[test]
    fn arguments() {
        assert_eq!(render("hi {1}, {2}!", &["Bob", "you"]), "hi Bob, you!");
        assert_eq!(render("{2}{1}", &["a", "b"]), "ba");
        assert_eq!(render("{1}{1}", &["a"]), "aa");
        assert_eq!(Snippet::parse("{1} {3}").arity(), 3);
    }

    #[test]
    fn a_missing_argument_is_empty() {
        assert_eq!(render("[{1}]", &[]), "[]");
    }

    #[test]
    fn doubled_braces_are_literal() {
        assert_eq!(render("{{date}}", &[]), "{date}");
        assert_eq!(render("a {{ b }} c", &[]), "a { b } c");
    }

    #[test]
    fn anything_else_between_braces_is_text() {
        for body in [
            "{unknown}",
            "{0}",
            "{10}",
            "{}",
            "{a b}",
            "{\"k\": 1}",
            "{",
            "}",
            "{1",
        ] {
            assert_eq!(render(body, &["x"]), body, "{body:?}");
        }
    }
}
