//! The UI loop: waits for keys, client events or finished tasks, applies them, redraws.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cord_core::{Client, ClientEvent};
use cord_snippets::SnippetSet;
use crossterm::event::{Event as TermEvent, EventStream, KeyEventKind};
use futures_util::StreamExt;
use ratatui::DefaultTerminal;
use tokio::sync::broadcast::{self, error::RecvError, error::TryRecvError};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use crate::action::{self, Effect};
use crate::events::{self, Exit};
use crate::gpg::Gpg;
use crate::state::{Mode, UiState};
use crate::tasks::{self, Outcome};
use crate::{keymap, ui};

#[derive(Debug)]
pub struct App {
    client: Arc<Client>,
    events: broadcast::Receiver<ClientEvent>,
    gpg: Gpg,
    state: UiState,
    tasks: JoinSet<Outcome>,
    captcha: Option<CaptchaPages>,
}

/// Where the captcha pages are announced, and how long each one waits.
#[derive(Debug)]
pub struct CaptchaPages {
    pub urls: mpsc::UnboundedReceiver<String>,
    pub timeout: Duration,
}

impl App {
    pub fn new(client: Client, events: broadcast::Receiver<ClientEvent>, gpg: Gpg) -> Self {
        let mut state = UiState::default();
        match client.state().starred() {
            Ok(starred) => state.starred = starred,
            Err(error) => tracing::warn!(%error, "cannot load the starred conversations"),
        }
        Self {
            client: Arc::new(client),
            events,
            gpg,
            state,
            tasks: JoinSet::new(),
            captcha: None,
        }
    }

    /// Shows in the status line where the captcha to solve is.
    pub fn with_captcha_pages(mut self, pages: CaptchaPages) -> Self {
        self.captcha = Some(pages);
        self
    }

    /// Sends a desktop notification for the messages the policy lets through.
    pub fn with_notifier(mut self, notifier: Arc<dyn cord_notify::Notifier>) -> Self {
        self.state.notifier = Some(notifier);
        self
    }

    /// Gives the snippets Tab completes while writing.
    pub fn with_snippets(mut self, snippets: SnippetSet) -> Self {
        self.state.snippets = snippets;
        self
    }

    /// Runs until the user quits or the session ends.
    pub async fn run(&mut self, terminal: &mut DefaultTerminal) -> Exit {
        let mut keys = EventStream::new();
        loop {
            let status_deadline = self
                .state
                .status_deadline()
                .map(tokio::time::Instant::from_std);
            if let Err(error) = self.draw(terminal) {
                return Exit::failure(format!("cannot draw: {error}"));
            }
            let exit = tokio::select! {
                key = keys.next() => self.on_terminal(key),
                event = self.events.recv() => self.on_client_events(event),
                Some(done) = self.tasks.join_next(), if !self.tasks.is_empty() => {
                    match done {
                        Ok(outcome) => {
                            tasks::apply(outcome, &mut self.state, &self.client.cache().read());
                        }
                        Err(error) => tracing::error!(%error, "task failed"),
                    }
                    None
                }
                url = next_captcha_url(&mut self.captcha) => {
                    let timeout = self.captcha.as_ref().map_or(Duration::ZERO, |c| c.timeout);
                    self.state.info_for(
                        format!("Discord asks for a captcha: solve it in the browser ({url})"),
                        timeout,
                    );
                    None
                }
                // Nothing else wakes the loop when the status line has to be cleared.
                () = async {
                    match status_deadline {
                        Some(deadline) => tokio::time::sleep_until(deadline).await,
                        None => std::future::pending().await,
                    }
                } => {
                    self.state.expire_status(Instant::now());
                    None
                }
            };
            if let Some(exit) = exit {
                return exit;
            }
        }
    }

    /// Stops pending tasks, then closes the session.
    pub async fn shutdown(mut self) -> Result<(), String> {
        self.tasks.shutdown().await;
        crate::clipboard::cleanup();
        let client =
            Arc::try_unwrap(self.client).map_err(|_| "the client is still in use".to_owned())?;
        client.shutdown().await.map_err(|error| error.to_string())
    }

    fn draw(&mut self, terminal: &mut DefaultTerminal) -> io::Result<()> {
        let cache = self.client.cache().read();
        let mut viewport = self.state.viewport;
        terminal.draw(|frame| viewport = ui::draw(frame, &self.state, &cache))?;
        self.state.viewport = viewport;
        if self.state.mode == Mode::Select {
            // The frame scrolled to keep the selected message in view.
            self.state.scroll = viewport.scroll;
        }
        Ok(())
    }

    fn on_terminal(&mut self, event: Option<io::Result<TermEvent>>) -> Option<Exit> {
        let key = match event {
            None => return Some(Exit::success()),
            Some(Err(error)) => return Some(Exit::failure(format!("cannot read keys: {error}"))),
            Some(Ok(TermEvent::Key(key))) if key.kind != KeyEventKind::Release => key,
            Some(Ok(TermEvent::Paste(text))) => {
                let effect = action::paste(&text, &mut self.state);
                return self.run_effect(effect);
            }
            // Resizes and the rest only need a redraw.
            Some(Ok(_)) => return None,
        };
        let effect = {
            let cache = self.client.cache().read();
            match keymap::map(&self.state, key) {
                Some(action) => action::apply(action, &mut self.state, &cache),
                None => {
                    self.state.pending_g = false;
                    self.state.pending_delete = None;
                    None
                }
            }
        };
        self.run_effect(effect)
    }

    /// Forgets the saved token; the caller leaves, which closes the session.
    fn disconnect(&self) -> Exit {
        match self.client.state().clear_token() {
            Err(error) => Exit::failure(format!("cannot forget the token: {error}")),
            // `$DISCORD_TOKEN` comes first when the token is looked up: it is not ours to unset.
            Ok(_) if std::env::var_os(cord_core::TOKEN_ENV_VAR).is_some() => Exit::notice(format!(
                "token forgotten, but ${} is set and will be used at the next start",
                cord_core::TOKEN_ENV_VAR
            )),
            Ok(true) => Exit::notice("disconnected: the token was forgotten"),
            Ok(false) => Exit::notice("disconnected: there was no saved token"),
        }
    }

    fn run_effect(&mut self, effect: Option<Effect>) -> Option<Exit> {
        match effect {
            Some(Effect::Quit) => Some(Exit::success()),
            Some(Effect::Disconnect) => Some(self.disconnect()),
            Some(effect) => {
                self.tasks
                    .spawn(tasks::run(self.client.clone(), self.gpg.clone(), effect));
                None
            }
            None => None,
        }
    }

    /// Handles `first`, then whatever else is already queued, before the next redraw.
    fn on_client_events(&mut self, first: Result<ClientEvent, RecvError>) -> Option<Exit> {
        let cache = self.client.cache().read();
        let mut event = first;
        loop {
            if let Some(exit) = events::handle(event, &mut self.state, &cache) {
                return Some(exit);
            }
            event = match self.events.try_recv() {
                Ok(next) => Ok(next),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Lagged(missed)) => Err(RecvError::Lagged(missed)),
                Err(TryRecvError::Closed) => Err(RecvError::Closed),
            };
        }
    }
}

/// The next captcha page to announce; never resolves without any.
async fn next_captcha_url(captcha: &mut Option<CaptchaPages>) -> String {
    if let Some(captcha) = captcha
        && let Some(url) = captcha.urls.recv().await
    {
        return url;
    }
    std::future::pending().await
}
