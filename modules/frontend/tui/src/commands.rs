//! The `:` commands: one table drives execution, `:help` and completion.

use std::path::PathBuf;

use cord_core::cache::Cache;
use cord_core::model::{ChannelType, Snowflake, Status as Availability};
use cord_gpg::Fingerprint;

use crate::action::Effect;
use crate::members;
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
    Join,
    Create,
    Gpg,
    Sign,
    Encrypt,
    Disconnect,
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
        kind: Kind::Join,
        name: "join",
        aliases: &[],
        args: "<invite>",
        summary: "join a server from an invite code or link",
    },
    Command {
        kind: Kind::Create,
        name: "create",
        aliases: &[],
        args: "<name>",
        summary: "create a server of your own called <name>",
    },
    Command {
        kind: Kind::Gpg,
        name: "gpg",
        aliases: &[],
        args: "link [me|<name>] <fingerprint>",
        summary: "link a key to a member of the open channel (M lists them), to yourself with `me`, or to the selected DM's user",
    },
    Command {
        kind: Kind::Sign,
        name: "sign",
        aliases: &[],
        args: "",
        summary: "sign the next message with your key (again to undo)",
    },
    Command {
        kind: Kind::Encrypt,
        name: "encrypt",
        aliases: &["enc"],
        args: "",
        summary: "encrypt the next message for this DM or group's members and you (again to undo)",
    },
    Command {
        kind: Kind::Disconnect,
        name: "disconnect",
        aliases: &["logout"],
        args: "",
        summary: "forget the saved token and leave cord (the next start logs in again)",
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
        Kind::Disconnect => return Some(Effect::Disconnect),
        Kind::Help => help(state, argument),
        Kind::Attach => attach(state, argument),
        Kind::Detach => detach(state, argument),
        Kind::Status => return status(state, argument),
        Kind::Custom => return custom(state, argument),
        Kind::Star => return star(state, argument, cache),
        Kind::Join => return join(state, argument),
        Kind::Create => return create(state, argument),
        Kind::Gpg => return gpg(state, argument, cache),
        Kind::Sign => protect(state, argument, Protect::Sign),
        Kind::Encrypt => protect(state, argument, Protect::Encrypt),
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

/// `:join <invite>` joins the server an invite code or link leads to.
fn join(state: &mut UiState, argument: &str) -> Option<Effect> {
    if argument.is_empty() || argument.contains(char::is_whitespace) {
        state.error("usage: :join <invite code or link>");
        return None;
    }
    Some(Effect::JoinGuild(argument.to_owned()))
}

/// `:create <name>` creates a server owned by the account; the name may hold spaces.
fn create(state: &mut UiState, argument: &str) -> Option<Effect> {
    if argument.is_empty() {
        state.error("usage: :create <name>");
        return None;
    }
    Some(Effect::CreateGuild(argument.to_owned()))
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

enum Protect {
    Sign,
    Encrypt,
}

/// `:sign` and `:encrypt` switch the protection of the next message on or off. The keys
/// are only looked up when the message is sent, and a problem then gives the text back.
fn protect(state: &mut UiState, argument: &str, what: Protect) {
    if !argument.is_empty() {
        state.error("usage: :sign or :encrypt, without argument");
        return;
    }
    let (flag, verb) = match what {
        Protect::Sign => (&mut state.protection.sign, "signed"),
        Protect::Encrypt => (&mut state.protection.encrypt, "encrypted"),
    };
    *flag = !*flag;
    let message = if *flag {
        format!("the next message will be {verb}")
    } else {
        format!("the next message will no longer be {verb}")
    };
    state.info(message);
}

/// `:gpg link [me|<name>] <fingerprint>` links a key of the local keyring to a user:
/// yourself with `me` (so that sent messages stay readable), a member of the open channel
/// by `<name>` (`M` lists them), or, with neither, the user of the DM under the sidebar
/// cursor. The fingerprint may be spaced, as `gpg --fingerprint` prints it.
fn gpg(state: &mut UiState, argument: &str, cache: &Cache) -> Option<Effect> {
    const USAGE: &str = "usage: :gpg link [me|<name>] <fingerprint>";
    let (subcommand, rest) = split(argument);
    if subcommand != "link" || rest.is_empty() {
        state.error(USAGE);
        return None;
    }
    let (first, after) = split(rest);
    // What is left of the line is the fingerprint, once the name (if any) is taken off.
    let (who, raw) = if first.eq_ignore_ascii_case("me") {
        (Who::Me, after.to_owned())
    } else if rest.parse::<Fingerprint>().is_ok() {
        (Who::SelectedDm, rest.to_owned())
    } else {
        // The name may hold spaces: the first split whose rest is a fingerprint wins.
        let words: Vec<_> = rest.split_whitespace().collect();
        let named = (1..words.len())
            .map(|i| (words[..i].join(" "), words[i..].join(" ")))
            .find(|(_, raw)| raw.parse::<Fingerprint>().is_ok());
        match named {
            Some((name, raw)) => (Who::Named(name), raw),
            None => (Who::SelectedDm, rest.to_owned()),
        }
    };
    let own = state.presence.unwrap_or(Availability::Online);
    let target = match &who {
        Who::Me => cache
            .users()
            .current_user()
            .map(|me| (me.id, "yourself".to_owned()))
            .ok_or_else(|| "not connected yet".to_owned()),
        Who::Named(name) => members::find(cache, state.current, own, name),
        Who::SelectedDm => selected_dm_user(state, cache),
    };
    let (user_id, name) = match target {
        Ok(target) => target,
        Err(message) => {
            state.error(message);
            return None;
        }
    };
    match raw.parse::<Fingerprint>() {
        Ok(fingerprint) => Some(Effect::GpgLink {
            user_id,
            name,
            fingerprint,
        }),
        Err(error) => {
            state.error(error.to_string());
            None
        }
    }
}

/// Whom `:gpg link` is about.
enum Who {
    Me,
    Named(String),
    SelectedDm,
}

/// The user and display name of the 1:1 DM under the sidebar cursor; the error says what
/// the cursor is on instead.
fn selected_dm_user(state: &UiState, cache: &Cache) -> Result<(Snowflake, String), String> {
    let entries = sidebar::entries(cache, &state.expanded, &state.starred);
    let index = sidebar::clamp(&entries, state.cursor).ok_or("nothing selected")?;
    let Entry::Dm { id, name, .. } = &entries[index] else {
        return Err("not a user: move onto a DM, or use `me`".to_owned());
    };
    let channel = cache.channels().get(*id).ok_or("unknown conversation")?;
    match (channel.kind, channel.recipient_ids().as_slice()) {
        (ChannelType::Dm, [user]) => Ok((*user, name.clone())),
        _ => Err("not a user: group DMs cannot be linked to a key".to_owned()),
    }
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
    attach_files(state, vec![expand_home(argument)]);
}

/// Attaches the files that exist, and says which ones could not be.
pub fn attach_files(state: &mut UiState, paths: Vec<PathBuf>) {
    let mut errors = Vec::new();
    let mut added = 0;
    let mut last = String::new();
    for path in paths {
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() => {
                last = path
                    .file_name()
                    .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy())
                    .into_owned();
                state.attachments.push(path);
                added += 1;
            }
            Ok(_) => errors.push(format!("not a file: {}", path.display())),
            Err(error) => errors.push(format!("cannot attach {}: {error}", path.display())),
        }
    }
    if !errors.is_empty() {
        state.error(errors.join("; "));
    } else if added == 1 {
        state.info(format!("attached {last} (:detach to remove)"));
    } else if added > 1 {
        state.info(format!("attached {added} files (:detach all to remove)"));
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

    const FPR: &str = "5F2A00001111222233334444555566667777ABCD";

    fn on_dm(state: &mut UiState, cache: &Cache) {
        use crate::test_support::DM;
        let entries = sidebar::entries(cache, &state.expanded, &state.starred);
        state.cursor = entries
            .iter()
            .position(|e| matches!(e, Entry::Dm { id, .. } if *id == DM))
            .unwrap();
    }

    #[test]
    fn gpg_link_targets_the_user_of_the_selected_dm() {
        use crate::test_support::cache;
        let cache = cache();
        let mut state = UiState::default();
        on_dm(&mut state, &cache);

        // The spaced, lowercase form is normalized.
        let spaced = "0x 5f2a 0000 1111 2222 3333  4444 5555 6666 7777 abcd";
        let effect = run(&format!("gpg link {spaced}"), &mut state, &cache);
        assert_eq!(
            effect,
            Some(Effect::GpgLink {
                user_id: Snowflake(2),
                name: "Friend".to_owned(),
                fingerprint: FPR.parse().unwrap(),
            })
        );
    }

    #[test]
    fn gpg_link_me_targets_the_current_user() {
        use crate::test_support::{ME, cache};
        let cache = cache();
        let mut state = UiState::default();
        let effect = run(&format!("gpg link me {FPR}"), &mut state, &cache);
        assert!(matches!(effect, Some(Effect::GpgLink { user_id, .. }) if user_id == ME));
        assert_eq!(
            run(&format!("gpg link me {FPR}"), &mut state, &Cache::default()),
            None
        );
        assert!(
            matches!(&state.status, Some(crate::state::Status::Error(t)) if t.contains("not connected"))
        );
    }

    #[test]
    fn gpg_link_by_name_targets_a_member_of_the_open_channel() {
        use crate::test_support::{DM, cache};
        let cache = cache();
        let mut state = UiState::default();
        state.open(DM);

        let spaced = "5F2A 0000 1111 2222 3333  4444 5555 6666 7777 ABCD";
        for line in [
            format!("gpg link friend {FPR}"),
            format!("gpg link @Friend {spaced}"),
        ] {
            assert_eq!(
                run(&line, &mut state, &cache),
                Some(Effect::GpgLink {
                    user_id: Snowflake(2),
                    name: "Friend".to_owned(),
                    fingerprint: FPR.parse().unwrap(),
                }),
                "{line}"
            );
        }

        assert_eq!(
            run(&format!("gpg link nobody {FPR}"), &mut state, &cache),
            None
        );
        assert!(
            matches!(&state.status, Some(crate::state::Status::Error(t)) if t.contains("nobody"))
        );

        // No channel open: nowhere to look the name up.
        let mut closed = UiState::default();
        assert_eq!(
            run(&format!("gpg link friend {FPR}"), &mut closed, &cache),
            None
        );
        assert!(
            matches!(&closed.status, Some(crate::state::Status::Error(t)) if t.contains("open the channel"))
        );
    }

    #[test]
    fn gpg_link_refuses_what_is_not_a_user() {
        use crate::test_support::{GUILD, cache};
        let cache = cache();
        let mut state = UiState::default();
        // On a server.
        state.expanded.insert(GUILD);
        let entries = sidebar::entries(&cache, &state.expanded, &state.starred);
        state.cursor = entries
            .iter()
            .position(|e| matches!(e, Entry::Guild { id, .. } if *id == GUILD))
            .unwrap();
        assert_eq!(run(&format!("gpg link {FPR}"), &mut state, &cache), None);
        assert!(
            matches!(&state.status, Some(crate::state::Status::Error(t)) if t.contains("not a user"))
        );
    }

    #[test]
    fn gpg_link_refuses_a_bad_fingerprint_and_bad_usage() {
        use crate::test_support::cache;
        let cache = cache();
        let mut state = UiState::default();
        on_dm(&mut state, &cache);
        for line in [
            "gpg",
            "gpg unlink",
            "gpg link",
            "gpg link me",
            "gpg link DEADBEEF",
        ] {
            assert_eq!(run(line, &mut state, &cache), None, "{line}");
            assert!(
                matches!(state.status, Some(crate::state::Status::Error(_))),
                "{line}"
            );
            state.status = None;
        }
    }

    #[test]
    fn finds_commands_by_name_or_alias() {
        assert_eq!(find("quit").map(|c| c.kind), Some(Kind::Quit));
        assert_eq!(find("q!").map(|c| c.kind), Some(Kind::Quit));
        assert_eq!(find("a").map(|c| c.kind), Some(Kind::Attach));
        assert_eq!(find("logout").map(|c| c.kind), Some(Kind::Disconnect));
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

    #[test]
    fn sign_and_encrypt_switch_the_next_message_on_and_off() {
        use crate::test_support::cache;
        let cache = cache();
        let mut state = UiState::default();
        assert_eq!(run("sign", &mut state, &cache), None);
        assert!(state.protection.sign && !state.protection.encrypt);
        assert_eq!(run("enc", &mut state, &cache), None);
        assert!(state.protection.sign && state.protection.encrypt);
        run("sign", &mut state, &cache);
        run("encrypt", &mut state, &cache);
        assert!(state.protection.is_none());

        run("sign now", &mut state, &cache);
        assert!(state.protection.is_none(), "no argument is taken");
        assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
    }

    #[test]
    fn join_and_create_ask_for_the_server() {
        let cache = Cache::default();
        let mut state = UiState::default();
        assert_eq!(
            run("join https://discord.gg/abc", &mut state, &cache),
            Some(Effect::JoinGuild("https://discord.gg/abc".to_owned()))
        );
        assert_eq!(
            run("create  My server ", &mut state, &cache),
            Some(Effect::CreateGuild("My server".to_owned()))
        );
        for line in ["join", "join a b", "create"] {
            state.status = None;
            assert_eq!(run(line, &mut state, &cache), None, "{line}");
            assert!(matches!(state.status, Some(crate::state::Status::Error(_))));
        }
    }
}
