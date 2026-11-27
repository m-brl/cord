//! The commands: one per invocation of the program.

mod count;

use cord_core::Client;

use crate::error::CliError;

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Count,
}

impl Command {
    pub fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, CliError> {
        let name = args
            .next()
            .ok_or_else(|| CliError::Usage("missing command".to_owned()))?;
        let command = match name.as_str() {
            "count" => Self::Count,
            other => return Err(CliError::Usage(format!("unknown command `{other}`"))),
        };
        match args.next() {
            None => Ok(command),
            Some(extra) => Err(CliError::Usage(format!("unexpected argument `{extra}`"))),
        }
    }
}

pub async fn execute(command: Command, client: &Client) -> Result<(), CliError> {
    match command {
        Command::Count => count::run(client).await,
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
}
