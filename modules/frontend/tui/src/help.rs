//! What the help panel says: the commands come from their table, the keys from here.

use crate::commands;

pub struct Section {
    pub title: &'static str,
    /// (what to type, what it does)
    pub rows: Vec<(String, String)>,
}

fn rows(table: &[(&str, &str)]) -> Vec<(String, String)> {
    table
        .iter()
        .map(|(keys, what)| ((*keys).to_owned(), (*what).to_owned()))
        .collect()
}

pub fn sections() -> Vec<Section> {
    let commands = commands::ALL
        .iter()
        .map(|c| {
            let aliases = if c.aliases.is_empty() {
                String::new()
            } else {
                format!(" ({})", c.aliases.join(", "))
            };
            (format!(":{}", c.usage()), format!("{}{aliases}", c.summary))
        })
        .collect();
    vec![
        Section {
            title: "Normal mode",
            rows: rows(&[
                ("j k / ↓ ↑", "move, or scroll the messages"),
                ("gg G / Home End", "first / last"),
                ("Ctrl-d Ctrl-u / PgDn PgUp", "half a page"),
                ("h l / ← →", "focus the sidebar / open the entry"),
                ("Tab", "switch between sidebar and messages"),
                ("i a", "write a message (insert mode)"),
                (
                    "i",
                    "on the sidebar or members: details of what is under the cursor",
                ),
                ("s", "select a message, to act on it"),
                ("M", "members of the channel: go there (again hides)"),
                ("  in the members", "j k move, Enter opens the DM"),
                (
                    "  on N events",
                    "Enter opens the events of the server: j k move, l interested, Esc closes",
                ),
                (
                    "Esc",
                    "close the members, then drop the reply being prepared",
                ),
                (":", "type a command"),
                (
                    "/",
                    "search: @ people, # text channels, * servers, \" messages",
                ),
                ("?", "this help"),
                ("Ctrl-c", "quit"),
            ]),
        },
        Section {
            title: "Select mode (s)",
            rows: rows(&[
                ("j k / ↓ ↑", "older / newer message"),
                ("gg G / Home End", "oldest / newest message"),
                ("r", "reply to it (then write, insert mode)"),
                (
                    "m",
                    "modify it, if it is yours (Enter saves, Esc drops the change)",
                ),
                ("x", "delete it, if it is yours (press x twice)"),
                ("i", "details: author id, time, signature, attachments"),
                ("d", "download the attachments (also in the details)"),
                ("Enter", "decrypt / verify a PGP message, or hide it again"),
                ("Esc q", "leave"),
            ]),
        },
        Section {
            title: "Insert mode",
            rows: rows(&[
                ("Enter", "send the message"),
                ("Shift-Enter Alt-Enter Ctrl-j", "new line"),
                ("← →  Home End", "move in the line"),
                ("Ctrl-Delete", "delete the next word"),
                (
                    "@name Tab",
                    "complete a mention (pings them); Tab again cycles",
                ),
                (
                    ";name Tab",
                    "complete a snippet (expanded when sent); Tab again cycles",
                ),
                ("Ctrl-v", "paste; copied files or an image are attached"),
                ("Esc", "back to normal mode"),
            ]),
        },
        Section {
            title: "Search mode",
            rows: rows(&[
                ("Enter", "open the selected result"),
                ("Tab Down / Shift-Tab Up", "next / previous result"),
                ("Esc", "back to normal mode"),
            ]),
        },
        Section {
            title: "Commands (Tab completes them)",
            rows: commands,
        },
    ]
}

/// Lines of the panel: a title, its rows, and a blank line, for each section.
pub fn line_count() -> usize {
    sections().iter().map(|s| s.rows.len() + 2).sum()
}

/// Scrolling further would leave nothing to read.
pub fn max_scroll() -> u16 {
    u16::try_from(line_count().saturating_sub(1)).unwrap_or(u16::MAX)
}
