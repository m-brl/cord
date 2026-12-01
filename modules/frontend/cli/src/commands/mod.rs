//! The commands: one per invocation of the program.

mod count;
mod guild;
mod search;

use cord_core::Client;

use crate::error::CliError;

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Count,
    /// The words to look for, and how many messages to print at most.
    Search {
        query: String,
        limit: usize,
    },
    /// An invite code or link.
    Join(String),
    /// The name of the server to create.
    Create(String),
}

impl Command {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, CliError> {
        let name = args
            .next()
            .ok_or_else(|| CliError::Usage("missing command".to_owned()))?;
        match name.as_str() {
            "count" => match args.next() {
                None => Ok(Self::Count),
                Some(extra) => Err(CliError::Usage(format!("unexpected argument `{extra}`"))),
            },
            "search" => Self::parse_search(args),
            "join" => match (args.next(), args.next()) {
                (Some(invite), None) => Ok(Self::Join(invite)),
                (None, _) => Err(CliError::Usage("join needs an invite".to_owned())),
                (Some(_), Some(extra)) => {
                    Err(CliError::Usage(format!("unexpected argument `{extra}`")))
                }
            },
            // Every word is part of the name, as with `search`.
            "create" => {
                let name = args.collect::<Vec<_>>().join(" ");
                if name.trim().is_empty() {
                    return Err(CliError::Usage("create needs a name".to_owned()));
                }
                Ok(Self::Create(name))
            }
            other => Err(CliError::Usage(format!("unknown command `{other}`"))),
        }
    }

    /// `search [-n <count>] <word>...`: every word after the options is part of the query.
    fn parse_search(mut args: impl Iterator<Item = String>) -> Result<Self, CliError> {
        let mut limit = search::DEFAULT_LIMIT;
        let mut words = Vec::new();
        while let Some(arg) = args.next() {
            if arg == "-n" || arg == "--limit" {
                let value = args
                    .next()
                    .ok_or_else(|| CliError::Usage(format!("`{arg}` needs a number")))?;
                limit = value
                    .parse()
                    .map_err(|_| CliError::Usage(format!("`{value}` is not a number")))?;
            } else {
                words.push(arg);
            }
        }
        let query = words.join(" ");
        if cord_core::cache::words(&query).next().is_none() {
            return Err(CliError::Usage("search needs at least one word".to_owned()));
        }
        Ok(Self::Search { query, limit })
    }

    /// Whether the command reads the messages kept on disk, which are put back in the
    /// cache after READY (that takes a while, so only when needed).
    pub fn needs_stored_messages(&self) -> bool {
        matches!(self, Self::Search { .. })
    }
}

pub async fn execute(command: Command, client: &Client) -> Result<(), CliError> {
    match command {
        Command::Count => count::run(client).await,
        Command::Search { query, limit } => search::run(client, &query, limit),
        Command::Join(invite) => guild::join(client, &invite).await,
        Command::Create(name) => guild::create(client, &name).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, CliError> {
        Command::parse(args.iter().map(|a| (*a).to_owned()))
    }

    #[test]
    fn parses_count_and_rejects_the_rest() {
        assert_eq!(parse(&["count"]).unwrap(), Command::Count);
        assert!(parse(&[]).is_err());
        assert!(parse(&["nope"]).is_err());
        assert!(parse(&["count", "extra"]).is_err());
    }

    #[test]
    fn parses_search_words_and_limit() {
        let search = |query: &str, limit| Command::Search {
            query: query.to_owned(),
            limit,
        };
        assert_eq!(
            parse(&["search", "deploy"]).unwrap(),
            search("deploy", search::DEFAULT_LIMIT)
        );
        assert_eq!(
            parse(&["search", "-n", "5", "deploy", "the", "server"]).unwrap(),
            search("deploy the server", 5)
        );
        assert_eq!(
            parse(&["search", "deploy", "--limit", "0"]).unwrap(),
            search("deploy", 0)
        );
        assert!(parse(&["search"]).is_err());
        assert!(parse(&["search", "?!"]).is_err(), "no word to look for");
        assert!(parse(&["search", "-n"]).is_err());
        assert!(parse(&["search", "-n", "many", "x"]).is_err());
    }

    #[test]
    fn parses_join_and_create() {
        assert_eq!(
            parse(&["join", "discord.gg/abc"]).unwrap(),
            Command::Join("discord.gg/abc".to_owned())
        );
        assert!(parse(&["join"]).is_err());
        assert!(parse(&["join", "a", "b"]).is_err());
        assert_eq!(
            parse(&["create", "My", "server"]).unwrap(),
            Command::Create("My server".to_owned())
        );
        assert!(parse(&["create"]).is_err());
        assert!(parse(&["create", " "]).is_err());
    }

    #[test]
    fn only_search_needs_the_stored_messages() {
        assert!(!Command::Count.needs_stored_messages());
        assert!(parse(&["search", "x"]).unwrap().needs_stored_messages());
    }
}
