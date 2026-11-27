//! The `:` commands: one table drives execution, `:help` and completion.

use std::path::PathBuf;

use cord_core::cache::Cache;
use cord_core::model::Status as Availability;

use crate::action::Effect;
use crate::sidebar::{self, Entry};
use crate::state::UiState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Quit,
    Help,
    Attach,
    Detach,
    Status,
    Custom,
    Star,
}

#[derive(Debug)]
pub struct Command {
    pub kind: Kind,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    /// Arguments, as shown in the usage; empty when there are none.
    pub args: &'static str,
    pub summary: &'static str,
}

impl Command {
    /// `name args`, as typed.
    pub fn usage(&self) -> String {
        if self.args.is_empty() {
            self.name.to_owned()
        } else {
            format!("{} {}", self.name, self.args)
        }
    }
}

pub const ALL: &[Command] = &[
    Command {
        kind: Kind::Help,
        name: "help",
        aliases: &["h"],
        args: "[command]",
        summary: "show the help, or the usage of a command",
    },
    Command {
        kind: Kind::Attach,
        name: "attach",
        aliases: &["a"],
        args: "<path>",
        summary: "send a file with the next message",
    },
    Command {
        kind: Kind::Detach,
        name: "detach",
        aliases: &["d"],
        args: "[n|all]",
        summary: "drop the last attached file, the nth one, or all of them",
    },
    Command {
        kind: Kind::Status,
        name: "status",
        aliases: &["st"],
        args: "[online|idle|dnd|invisible] [text]",
        summary: "set your status (and the text behind it), or show it",
    },
    Command {
        kind: Kind::Custom,
        name: "custom",
        aliases: &["cs"],
        args: "[text|clear]",
        summary: "set the text behind your status, clear it, or show it",
    },
    Command {
        kind: Kind::Star,
        name: "star",
        aliases: &[],
        args: "",
        summary: "pin the selected server or DM at the top of the sidebar, or unpin it",
    },
    Command {
        kind: Kind::Quit,
        name: "quit",
        aliases: &["q", "q!", "qa"],
        args: "",
        summary: "leave cord",
    },
];

/// The command called `name`, or one of its aliases.
pub fn find(name: &str) -> Option<&'static Command> {
    ALL.iter()
        .find(|c| c.name == name || c.aliases.contains(&name))
}

/// A command line as (name, argument), both trimmed.
pub fn split(line: &str) -> (&str, &str) {
    let line = line.trim();
    line.split_once(char::is_whitespace)
        .map_or((line, ""), |(name, rest)| (name, rest.trim()))
}

/// Runs a command line.
pub fn run(line: &str, state: &mut UiState, cache: &Cache) -> Option<Effect> {
    let (name, argument) = split(line);
    if name.is_empty() {
        return None;
    }
    let Some(command) = find(name) else {
        state.error(format!("unknown command: {name} (:help lists them)"));
        return None;
    };
    match command.kind {
        Kind::Quit => return Some(Effect::Quit),
        Kind::Help => help(state, argument),
        Kind::Attach => attach(state, argument),
        Kind::Detach => detach(state, argument),
        Kind::Status => return status(state, argument),
        Kind::Custom => return custom(state, argument),
        Kind::Star => return star(state, argument, cache),
    }
    None
}

/// The statuses that can be chosen, by the name typed.
pub const STATUSES: &[(&str, Availability)] = &[
    ("online", Availability::Online),
    ("idle", Availability::Idle),
    ("dnd", Availability::Dnd),
    ("invisible", Availability::Invisible),
];

/// A status by its name, or a common synonym.
pub fn parse_status(word: &str) -> Option<Availability> {
    let word = word.to_ascii_lowercase();
    let name = match word.as_str() {
        "away" => "idle",
        "busy" | "donotdisturb" | "do-not-disturb" => "dnd",
        "offline" => "invisible",
        other => other,
    };
    STATUSES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, status)| *status)
}

/// `:status` shows the current status, `:status <name> [text]` changes it.
fn status(state: &mut UiState, argument: &str) -> Option<Effect> {
    if argument.is_empty() {
        match state.presence {
            Some(current) => state.info(format!(
                "status: {}",
                crate::format::status_line(current, state.custom_status.as_deref())
            )),
            None => state.error("not connected yet"),
        }
        return None;
    }
    let (word, text) = split(argument);
    match parse_status(word) {
        // The text is written again when it is known, so that the session keeps showing it.
        Some(status) => Some(Effect::SetStatus {
            status,
            text: if text.is_empty() {
                state.custom_status.clone()
            } else {
                Some(text.to_owned())
            },
        }),
        None => {
            state.error(format!(
                "unknown status: {word} (online, idle, dnd, invisible)"
            ));
            None
        }
    }
}

/// `:custom` shows the text behind the status, `:custom <text>` sets it and
/// `:custom clear` removes it. The status itself stays as it is.
fn custom(state: &mut UiState, argument: &str) -> Option<Effect> {
    let Some(status) = state.presence else {
        state.error("not connected yet");
        return None;
    };
    let text = match argument {
        "" => {
            match state.custom_status.as_deref() {
                Some(text) => state.info(format!("custom status: {text}")),
                None => state.info("no custom status"),
            }
            return None;
        }
        "clear" => String::new(),
        text => text.to_owned(),
    };
    Some(Effect::SetStatus {
        status,
        text: Some(text),
    })
}

/// `:star` pins the server or DM under the sidebar cursor at the top of the sidebar, or
/// unpins it if it already is.
fn star(state: &mut UiState, argument: &str, cache: &Cache) -> Option<Effect> {
    if !argument.is_empty() {
        state.error("usage: :star");
        return None;
    }
    let entries = sidebar::entries(cache, &state.expanded, &state.starred);
    let index = sidebar::clamp(&entries, state.cursor)?;
    let (id, name) = match &entries[index] {
        Entry::Guild { id, name, .. } | Entry::Dm { id, name, .. } => (*id, name.clone()),
        _ => {
            state.error("only servers and DMs can be starred: move onto one");
            return None;
        }
    };
    let starred = !state.starred.contains(&id);
    if starred {
        state.starred.push(id);
    } else {
        state.starred.retain(|&s| s != id);
    }
    // The entry moves: the cursor follows it.
    let moved = sidebar::entries(cache, &state.expanded, &state.starred);
    if let Some(at) = moved
        .iter()
        .position(|e| matches!(e, Entry::Guild { id: i, .. } | Entry::Dm { id: i, .. } if *i == id))
    {
        state.cursor = at;
    }
    state.info(if starred {
        format!("starred {name}")
    } else {
        format!("unstarred {name}")
    });
    Some(Effect::SetStar { id, starred })
}

/// `:help` opens the help, `:help <command>` shows one usage.
fn help(state: &mut UiState, argument: &str) {
    if argument.is_empty() {
        state.open_help();
        return;
    }
    match find(argument) {
        Some(command) => state.info(format!(":{} - {}", command.usage(), command.summary)),
        None => state.error(format!("unknown command: {argument}")),
    }
}

/// `:attach <path>`: the file goes with the next message.
fn attach(state: &mut UiState, argument: &str) {
    if argument.is_empty() {
        state.error("usage: :attach <path>");
        return;
    }
    let path = expand_home(argument);
    match std::fs::metadata(&path) {
        Ok(meta) if meta.is_file() => {
            state.info(format!("attached {}", path.display()));
            state.attachments.push(path);
        }
        Ok(_) => state.error(format!("not a file: {}", path.display())),
        Err(error) => state.error(format!("cannot attach {}: {error}", path.display())),
    }
}

/// `:detach` drops the last file, `:detach <n>` the nth (from 1), `:detach all` every one.
fn detach(state: &mut UiState, argument: &str) {
    if state.attachments.is_empty() {
        state.error("nothing attached");
        return;
    }
    match argument {
        "" => drop(state.attachments.pop()),
        "all" => state.attachments.clear(),
        n => match n.parse::<usize>() {
            Ok(n) if (1..=state.attachments.len()).contains(&n) => {
                state.attachments.remove(n - 1);
            }
            _ => state.error(format!("no such attachment: {n}")),
        },
    }
}

/// A leading `~/` is the home directory.
pub fn expand_home(path: &str) -> PathBuf {
    match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn star_toggles_the_selected_dm_and_the_cursor_follows() {
        use crate::test_support::{DM, cache};
        let cache = cache();
        let mut state = UiState::default();
        let entries = sidebar::entries(&cache, &state.expanded, &state.starred);
        state.cursor = entries
            .iter()
            .position(|e| matches!(e, Entry::Dm { id, .. } if *id == DM))
            .unwrap();

        let effect = run("star", &mut state, &cache);
        assert_eq!(
            effect,
            Some(Effect::SetStar {
                id: DM,
                starred: true
            })
        );
        assert_eq!(state.starred, [DM]);
        // Starred entries come right after the "Starred" header.
        assert_eq!(state.cursor, 1);

        let effect = run("star", &mut state, &cache);
        assert_eq!(
            effect,
            Some(Effect::SetStar {
                id: DM,
                starred: false
            })
        );
        assert!(state.starred.is_empty());
    }

    #[test]
    fn star_refuses_a_channel() {
        use crate::test_support::{GENERAL, GUILD, cache};
        let cache = cache();
        let mut state = UiState::default();
        state.expanded.insert(GUILD);
        let entries = sidebar::entries(&cache, &state.expanded, &state.starred);
        state.cursor = entries
            .iter()
            .position(|e| matches!(e, Entry::Channel { id, .. } if *id == GENERAL))
            .unwrap();
        assert_eq!(run("star", &mut state, &cache), None);
        assert!(state.starred.is_empty());
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
    }

    #[test]
    fn finds_commands_by_name_or_alias() {
        assert_eq!(find("quit").map(|c| c.kind), Some(Kind::Quit));
        assert_eq!(find("q!").map(|c| c.kind), Some(Kind::Quit));
        assert_eq!(find("a").map(|c| c.kind), Some(Kind::Attach));
        assert!(find("nope").is_none());
    }

    #[test]
    fn names_and_aliases_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for command in ALL {
            for name in std::iter::once(&command.name).chain(command.aliases) {
                assert!(seen.insert(*name), "{name} is used twice");
            }
        }
    }

    #[test]
    fn splits_the_name_from_the_argument() {
        assert_eq!(split("  attach  my file.txt "), ("attach", "my file.txt"));
        assert_eq!(split("quit"), ("quit", ""));
        assert_eq!(split(""), ("", ""));
    }

    #[test]
    fn status_asks_for_the_change_or_reports_the_current_one() {
        let mut state = UiState::default();
        let cache = Cache::default();
        assert_eq!(
            run("status dnd", &mut state, &cache),
            Some(Effect::SetStatus {
                status: Availability::Dnd,
                text: None
            })
        );
        assert_eq!(
            run("st Away", &mut state, &cache),
            Some(Effect::SetStatus {
                status: Availability::Idle,
                text: None
            })
        );
        assert_eq!(
            run("status dnd in a meeting", &mut state, &cache),
            Some(Effect::SetStatus {
                status: Availability::Dnd,
                text: Some("in a meeting".to_owned())
            })
        );
        assert_eq!(run("status nope", &mut state, &cache), None);
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));

        state.presence = Some(Availability::Dnd);
        assert_eq!(run("status", &mut state, &cache), None);
        assert!(
            matches!(&state.status, Some(crate::state::Status::Info(t)) if t.contains("Do Not Disturb"))
        );
    }

    #[test]
    fn status_keeps_the_known_text_and_custom_changes_only_the_text() {
        let mut state = UiState::default();
        assert_eq!(
            run("custom hi", &mut state, &Cache::default()),
            None,
            "not connected yet"
        );

        state.presence = Some(Availability::Idle);
        state.custom_status = Some("brb".to_owned());
        assert_eq!(
            run("status dnd", &mut state, &Cache::default()),
            Some(Effect::SetStatus {
                status: Availability::Dnd,
                text: Some("brb".to_owned())
            })
        );
        assert_eq!(
            run("custom lunch time", &mut state, &Cache::default()),
            Some(Effect::SetStatus {
                status: Availability::Idle,
                text: Some("lunch time".to_owned())
            })
        );
        assert_eq!(
            run("custom clear", &mut state, &Cache::default()),
            Some(Effect::SetStatus {
                status: Availability::Idle,
                text: Some(String::new())
            })
        );
        assert_eq!(run("custom", &mut state, &Cache::default()), None);
        assert!(matches!(&state.status, Some(crate::state::Status::Info(t)) if t.contains("brb")));
    }

    #[test]
    fn help_shows_a_usage_or_opens_the_panel() {
        let mut state = UiState::default();
        run("help attach", &mut state, &Cache::default());
        assert!(
            matches!(&state.status, Some(crate::state::Status::Info(t)) if t.contains("attach <path>"))
        );
        assert!(!state.help_open);
        run("help", &mut state, &Cache::default());
        assert!(state.help_open);
        run("help nope", &mut state, &Cache::default());
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
    }
}
