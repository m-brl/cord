//! Connection lifecycle around one command.

use std::sync::Arc;
use std::time::Duration;

use cord_captcha_browser::BrowserSolver;
use cord_core::gateway::CloseAction;
use cord_core::model::Event;
use cord_core::state::StateDb;
use cord_core::{ClientBuilder, ClientEvent};
use tokio::sync::broadcast::{self, error::RecvError};

use crate::commands::{self, Command};
use crate::error::CliError;

/// How long to wait for READY before giving up.
const READY_TIMEOUT: Duration = Duration::from_secs(30);

/// Connects, waits for READY (the cache is then filled; and, for the commands that read
/// the messages kept on disk, until they are back in it), runs the command, shuts down.
pub async fn run(command: Command, state: Arc<StateDb>) -> Result<(), CliError> {
    let (client, mut events) = ClientBuilder::new()
        .state_db(state)
        .captcha_solver(Arc::new(captcha_solver()))
        .connect()
        .await?;
    let ready = wait_ready(&mut events, command.needs_stored_messages()).await;
    let result = match ready {
        Ok(()) => commands::execute(command, &client).await,
        Err(error) => Err(error),
    };
    let shutdown = client.shutdown().await;
    result?;
    Ok(shutdown?)
}

async fn wait_ready(
    events: &mut broadcast::Receiver<ClientEvent>,
    stored_messages: bool,
) -> Result<(), CliError> {
    let wait = async {
        let mut ready = false;
        loop {
            match events.recv().await {
                Ok(ClientEvent::Dispatch(event)) if matches!(*event, Event::Ready(_)) => {
                    ready = true;
                    if !stored_messages {
                        return Ok(());
                    }
                }
                Ok(ClientEvent::MessagesRestored) if ready => return Ok(()),
                Ok(ClientEvent::Disconnected {
                    action: CloseAction::Fatal,
                    code,
                }) => {
                    return Err(CliError::Session(format!(
                        "session refused by Discord (close code {code:?}); check the token"
                    )));
                }
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => {
                    return Err(CliError::Session("connection closed before READY".into()));
                }
            }
        }
    };
    tokio::time::timeout(READY_TIMEOUT, wait)
        .await
        .map_err(|_| CliError::Session("timed out waiting for Discord".into()))?
}

/// Captchas are solved in the browser; the URL is printed too, for when it does not open.
pub(crate) fn captcha_solver() -> BrowserSolver {
    BrowserSolver::new().on_url(|url| {
        eprintln!("Discord asks for a captcha: solve it in the browser page that opens ({url})");
    })
}
