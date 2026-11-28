//! Behavioral module: text snippets expanded in outgoing messages.
//!
//! Typing `;shrug` sends whatever the snippet `shrug` stands for. Snippets live in a
//! plain text file ([`SnippetSet::default_path`]), one per line:
//!
//! ```text
//! # name = expansion
//! shrug = ¯\_(ツ)_/¯
//! sig   = Best regards,\nMathieu
//! hello = Hello {1}, it is {time} UTC!
//! ```
//!
//! In an expansion, `\n` is a line feed and `\\` a backslash. `{1}` to `{9}` are the
//! arguments given as `;hello(Bob)`, and `{date}`, `{time}`, `{datetime}` (UTC) and
//! `{now}` (a Discord timestamp, shown in each reader's own time zone) are filled in
//! when the message is sent. `{{` and `}}` are literal braces; any other `{…}` stays as
//! it is.
//!
//! A trigger is a `;` that starts a word, followed by the snippet's name (letters,
//! digits, `_` and `-`, in any case). Unknown names, code spans and code blocks, and
//! `\;` (which Discord shows as `;`) are left alone, and an expansion is never expanded
//! again.

mod behavior;
mod clock;
mod error;
mod expand;
mod set;
mod template;

pub use behavior::{NAME, SnippetsBehavior};
pub use clock::{Clock, SystemClock};
pub use error::SnippetError;
pub use set::SnippetSet;
