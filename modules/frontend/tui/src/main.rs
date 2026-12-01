//! Full-screen terminal frontend: `DISCORD_TOKEN=… cargo run -p cord-tui`.
//!
//! Vim-style keys: `j`/`k` move, `l`/Enter open, `h`/Tab switch panel, `gg`/`G` top and
//! bottom (the top loads older messages), Ctrl-u/Ctrl-d half a page, `i` write, Esc back
//! to normal mode, `:q` quit.
//!
//! Logs go to `$XDG_STATE_HOME/cord/tui.log` (they would garble the screen), filtered
//! by `RUST_LOG` (default `warn`).
//!
//! GPG: a terminal pinentry (pinentry-curses or pinentry-tty) cannot share the screen
//! with the TUI. Use a graphical pinentry, or unlock the key in gpg-agent beforehand.
//!
//! This file is the composition root: it builds the core client (this is where
//! behavioral modules get registered) and hands it to the [`app::App`] loop.

mod action;
mod app;
mod clipboard;
mod commands;
mod complete;
mod download;
mod events;
mod format;
mod gpg;
mod help;
mod keymap;
mod logging;
mod login;
mod markdown;
mod members;
mod mentions;
mod search;
mod sidebar;
mod snippets;
mod state;
mod tasks;
#[cfg(test)]
mod test_support;
mod ui;

use std::process::ExitCode;
use std::sync::Arc;

use cord_captcha_browser::BrowserSolver;
use cord_core::ClientBuilder;
use cord_notify::DesktopNotifier;
use cord_snippets::{SnippetSet, SnippetsBehavior};

use crate::app::{App, CaptchaPages};
use crate::gpg::Gpg;

/// Kept in memory per channel: how far back the history can be scrolled.
const MESSAGE_CAPACITY: usize = 1000;

/// The user's snippets: none without a file, and an error that names the file and line
/// when it cannot be used.
fn load_snippets() -> Result<SnippetSet, String> {
    let Some(path) = SnippetSet::default_path() else {
        return Ok(SnippetSet::default());
    };
    SnippetSet::load(&path).map_err(|error| format!("{}: {error}", path.display()))
}

#[tokio::main]
async fn main() -> ExitCode {
    logging::init();

    // Without the link database, linked users would silently get clear text: refuse to start.
    let gpg = match Gpg::open_default() {
        Ok(gpg) => gpg,
        Err(error) => {
            eprintln!("error: gpg: {error}");
            return ExitCode::FAILURE;
        }
    };

    let state = match cord_core::open_state_db() {
        Ok(state) => state,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    // No token yet: log in by scanning a QR code or by pasting a token (this happens
    // before the screen is taken, so a captcha's page is announced there too).
    let login_captcha = BrowserSolver::new().on_url(login::show_captcha);
    if let Err(error) = cord_core::ensure_token_or_paste(
        &state,
        Some(Arc::new(login_captcha)),
        |step| login::show(&step),
        login::paste_token(),
    )
    .await
    {
        eprintln!("error: {error}");
        return ExitCode::FAILURE;
    }

    // A snippet file that cannot be read would leave `;name` unexpanded in what gets sent.
    let snippets = match load_snippets() {
        Ok(snippets) => snippets,
        Err(message) => {
            eprintln!("error: snippets: {message}");
            return ExitCode::FAILURE;
        }
    };

    // Behavioral modules are registered here. GPG is not one of them: it only acts when
    // asked (`:sign`, `:encrypt`, Enter on a message), see `tasks`.
    // Captchas open in the browser; the status line says where, in case it does not.
    let (captcha_urls, captcha_pages) = tokio::sync::mpsc::unbounded_channel();
    let captcha_solver = BrowserSolver::new().on_url(move |url| {
        let _ = captcha_urls.send(url.to_owned());
    });
    let captcha_pages = CaptchaPages {
        urls: captcha_pages,
        timeout: captcha_solver.timeout(),
    };
    let builder = ClientBuilder::new()
        .state_db(state)
        .message_capacity(MESSAGE_CAPACITY)
        .behavior(Arc::new(SnippetsBehavior::new(snippets.clone())))
        .captcha_solver(Arc::new(captcha_solver));

    let (client, events) = match builder.connect().await {
        Ok(connected) => connected,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    let mut app = App::new(client, events, gpg)
        .with_snippets(snippets)
        .with_notifier(Arc::new(DesktopNotifier::new("cord")))
        .with_captcha_pages(captcha_pages);
    let mut terminal = ratatui::init();
    // Pastes arrive as one event, not as typed keys: an empty one means an image.
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::EnableBracketedPaste);
    // Lets terminals that support it report Shift+Enter apart from Enter.
    let enhanced = crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false);
    if enhanced {
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::PushKeyboardEnhancementFlags(
                crossterm::event::KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
            )
        );
    }
    let exit = app.run(&mut terminal).await;
    if enhanced {
        let _ = crossterm::execute!(
            std::io::stdout(),
            crossterm::event::PopKeyboardEnhancementFlags
        );
    }
    let _ = crossterm::execute!(std::io::stdout(), crossterm::event::DisableBracketedPaste);
    ratatui::restore();

    if let Some(message) = &exit.message {
        if exit.code == ExitCode::SUCCESS {
            eprintln!("{message}");
        } else {
            eprintln!("error: {message}");
        }
    }
    match app.shutdown().await {
        Ok(()) => exit.code,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
