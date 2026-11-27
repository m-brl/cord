//! Tab completion of the command line: command names, then the argument of the command.

use std::path::Path;

use crate::commands::{self, Kind};
use crate::state::LineInput;

/// What the user may pick for the word being typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Replaces the word.
    pub text: String,
    /// What the list shows.
    pub label: String,
}

/// Completion in progress: the word starts at char `start` and is replaced as
/// Tab cycles through `candidates`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    pub start: usize,
    pub candidates: Vec<Candidate>,
    pub selected: Option<usize>,
}

/// Most candidates listed for a directory.
const MAX_CANDIDATES: usize = 200;

/// Tab on the command line. The first press completes as far as the candidates agree
/// (or fully when there is just one) and lists them; the next ones cycle through them.
pub fn complete(input: &mut LineInput, state: &mut Option<Completion>) {
    complete_with(input, state, candidates);
}

/// [`complete`] for any kind of word: `find` gets the text before the cursor and gives
/// back the char index where the word starts, and what it may be replaced with.
pub fn complete_with(
    input: &mut LineInput,
    state: &mut Option<Completion>,
    find: impl FnOnce(&str) -> (usize, Vec<Candidate>),
) {
    if let Some(completion) = state.as_mut().filter(|c| c.candidates.len() > 1) {
        let next = completion
            .selected
            .map_or(0, |i| (i + 1) % completion.candidates.len());
        completion.selected = Some(next);
        input.replace_range(completion.start, &completion.candidates[next].text);
        return;
    }
    let (start, candidates) = find(input.before_cursor());
    match candidates.as_slice() {
        [] => *state = None,
        [only] => {
            input.replace_range(start, &only.text);
            *state = None;
        }
        _ => {
            let common = common_prefix(&candidates);
            let typed = input.cursor() - start;
            let selected = if common.chars().count() > typed {
                input.replace_range(start, &common);
                None
            } else {
                input.replace_range(start, &candidates[0].text);
                Some(0)
            };
            *state = Some(Completion {
                start,
                candidates,
                selected,
            });
        }
    }
}

/// The candidates for the end of `line` (the text before the cursor), and the char
/// index where the word they replace starts.
pub fn candidates(line: &str) -> (usize, Vec<Candidate>) {
    let Some((name, rest)) = line.split_once(char::is_whitespace) else {
        return (0, command_names(line));
    };
    let after_name = name.chars().count() + 1;
    let blanks = rest.chars().take_while(|c| c.is_whitespace()).count();
    let argument = &rest[rest.len() - rest.trim_start().len()..];
    let start = after_name + blanks;
    let found = match commands::find(name).map(|c| c.kind) {
        Some(Kind::Attach) => paths(argument),
        Some(Kind::Help) => command_names(argument),
        // Only the first word is a status; what follows is free text.
        Some(Kind::Status) if argument.contains(char::is_whitespace) => Vec::new(),
        Some(Kind::Status) => commands::STATUSES
            .iter()
            .map(|(name, _)| *name)
            .filter(|word| word.starts_with(argument))
            .map(|word| candidate(word.to_owned(), word.to_owned()))
            .collect(),
        Some(Kind::Custom) => ["clear"]
            .into_iter()
            .filter(|word| word.starts_with(argument))
            .map(|word| candidate(word.to_owned(), word.to_owned()))
            .collect(),
        // Only the subcommand is completed; the key is typed or pasted.
        Some(Kind::Gpg) if argument.contains(char::is_whitespace) => Vec::new(),
        Some(Kind::Gpg) => ["link"]
            .into_iter()
            .filter(|word| word.starts_with(argument))
            .map(|word| candidate(word.to_owned(), word.to_owned()))
            .collect(),
        Some(Kind::Detach) => ["all"]
            .into_iter()
            .filter(|word| word.starts_with(argument))
            .map(|word| candidate(word.to_owned(), word.to_owned()))
            .collect(),
        _ => Vec::new(),
    };
    (start, found)
}

fn candidate(text: String, label: String) -> Candidate {
    Candidate { text, label }
}

/// Commands starting with `prefix`; a space follows the ones that take arguments.
fn command_names(prefix: &str) -> Vec<Candidate> {
    commands::ALL
        .iter()
        .filter(|c| c.name.starts_with(prefix))
        .map(|c| {
            let space = if c.args.is_empty() { "" } else { " " };
            candidate(format!("{}{space}", c.name), c.usage())
        })
        .collect()
}

/// Files and directories matching the path typed so far.
fn paths(typed: &str) -> Vec<Candidate> {
    if typed == "~" {
        return vec![candidate("~/".to_owned(), "~/".to_owned())];
    }
    let (dir, prefix) = typed.rsplit_once('/').map_or(("", typed), |(dir, prefix)| {
        // Keeps the slash: "/" alone is the root, "" is the current directory.
        (&typed[..=dir.len()], prefix)
    });
    let listed = if dir.is_empty() {
        Path::new(".").to_path_buf()
    } else {
        commands::expand_home(dir)
    };
    let Ok(entries) = std::fs::read_dir(listed) else {
        return Vec::new();
    };
    let mut found: Vec<(bool, String)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let hidden = name.starts_with('.') && !prefix.starts_with('.');
            if hidden || !name.starts_with(prefix) {
                return None;
            }
            // Follows symlinks, so that a link to a directory can be entered.
            let is_dir = entry.path().is_dir();
            Some((is_dir, name))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    found.truncate(MAX_CANDIDATES);
    found
        .into_iter()
        .map(|(is_dir, name)| {
            let slash = if is_dir { "/" } else { "" };
            candidate(format!("{dir}{name}{slash}"), format!("{name}{slash}"))
        })
        .collect()
}

/// The longest start shared by all the candidates.
fn common_prefix(candidates: &[Candidate]) -> String {
    let mut common: Vec<char> = candidates[0].text.chars().collect();
    for other in &candidates[1..] {
        let shared = common
            .iter()
            .zip(other.text.chars())
            .take_while(|(a, b)| **a == *b)
            .count();
        common.truncate(shared);
    }
    common.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(text: &str) -> LineInput {
        let mut input = LineInput::default();
        input.set(text.to_owned());
        input
    }

    fn texts(candidates: &[Candidate]) -> Vec<&str> {
        candidates.iter().map(|c| c.text.as_str()).collect()
    }

    #[test]
    fn completes_command_names() {
        let (start, found) = candidates("");
        assert_eq!(start, 0);
        assert_eq!(found.len(), commands::ALL.len());
        let (_, found) = candidates("att");
        assert_eq!(
            texts(&found),
            ["attach "],
            "arguments follow: a space is added"
        );
        let (_, found) = candidates("qu");
        assert_eq!(
            texts(&found),
            ["quit"],
            "no space after a command without arguments"
        );
        assert!(candidates("zzz").1.is_empty());
    }

    #[test]
    fn single_candidate_is_completed_at_once() {
        let mut line = input("att");
        let mut state = None;
        complete(&mut line, &mut state);
        assert_eq!(line.text(), "attach ");
        assert_eq!(line.cursor(), 7);
        assert_eq!(state, None);
    }

    #[test]
    fn several_candidates_extend_then_cycle() {
        // The empty word starts every command, which agree on nothing.
        let mut line = input("");
        let mut state = None;
        complete(&mut line, &mut state);
        assert_eq!(
            line.text(),
            "help ",
            "no common start: the first one is picked"
        );
        assert_eq!(state.as_ref().unwrap().selected, Some(0));
        complete(&mut line, &mut state);
        assert_eq!(line.text(), "attach ");
        for _ in 0..commands::ALL.len() - 1 {
            complete(&mut line, &mut state);
        }
        assert_eq!(line.text(), "help ", "wraps around");
    }

    #[test]
    fn arguments_are_completed_after_the_command() {
        let (start, found) = candidates("detach a");
        assert_eq!((start, texts(&found)), (7, vec!["all"]));
        let (start, found) = candidates("help  qu");
        assert_eq!((start, texts(&found)), (6, vec!["quit"]));
        assert!(candidates("quit x").1.is_empty());
    }

    #[test]
    fn completes_paths_with_directories_first() {
        let dir = std::env::temp_dir().join(format!("cord-complete-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("photos")).unwrap();
        std::fs::write(dir.join("photo.png"), "").unwrap();
        std::fs::write(dir.join("notes.txt"), "").unwrap();
        std::fs::write(dir.join(".hidden"), "").unwrap();
        let base = dir.display();

        let (start, found) = candidates(&format!("attach {base}/pho"));
        assert_eq!(start, 7);
        assert_eq!(
            texts(&found),
            [format!("{base}/photos/"), format!("{base}/photo.png")]
        );
        assert_eq!(found[0].label, "photos/");

        let (_, found) = candidates(&format!("attach {base}/"));
        assert_eq!(found.len(), 3, "hidden files stay out");
        let (_, found) = candidates(&format!("attach {base}/."));
        assert_eq!(texts(&found), [format!("{base}/.hidden")]);

        let mut line = input(&format!("attach {base}/pho"));
        let mut state = None;
        complete(&mut line, &mut state);
        assert_eq!(line.text(), format!("attach {base}/photo"), "common start");
        assert_eq!(state.as_ref().unwrap().selected, None);
        complete(&mut line, &mut state);
        assert_eq!(line.text(), format!("attach {base}/photos/"));
        complete(&mut line, &mut state);
        assert_eq!(line.text(), format!("attach {base}/photo.png"));

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn tilde_becomes_the_home_directory_marker() {
        assert_eq!(texts(&candidates("attach ~").1), ["~/"]);
    }
}
