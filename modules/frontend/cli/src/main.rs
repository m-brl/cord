//! Command-line frontend: `cord-cli <command>`.
//!
//! Each invocation connects, runs one command and exits.
//!
//! - `count`: loads the new messages into the cache (on disk, like the TUI) and prints
//!   how many unread messages there are.
//! - `search [-n <count>] <word>...`: prints the cached messages that contain the words.
//! - `join <invite>`: joins the server an invite code or link leads to.
//! - `create <name>...`: creates a server owned by the account.
//!
//! Logging is controlled by `RUST_LOG` (default `warn`).

mod commands;
mod error;
mod logging;
mod session;

use std::process::ExitCode;
use std::sync::Arc;

use crate::commands::Command;

const USAGE: &str = "usage: cord-cli <command>\n\ncommands:\n  count                          load new messages and print the number of unread ones\n  search [-n <count>] <word>...  print the cached messages containing the words, newest first\n  join <invite>                  join the server an invite code or link leads to\n  create <name>...               create a server of your own";

#[tokio::main]
async fn main() -> ExitCode {
    logging::init();

    let command = match Command::parse(std::env::args().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("error: {error}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };

    let state = match cord_core::open_state_db() {
        Ok(state) => state,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    // No token yet: log in by scanning a QR code.
    if let Err(error) =
        cord_core::ensure_token(&state, Some(Arc::new(session::captcha_solver())), |step| {
            eprintln!("{}\n", step.describe());
        })
        .await
    {
        eprintln!("error: {error}");
        return ExitCode::FAILURE;
    }

    match session::run(command, state).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
