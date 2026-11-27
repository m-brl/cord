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
mod members;
mod mentions;
mod search;
mod sidebar;
mod state;
mod tasks;
#[cfg(test)]
mod test_support;
mod ui;

use std::process::ExitCode;

use cord_core::ClientBuilder;

use crate::app::App;
use crate::gpg::Gpg;

/// Kept in memory per channel: how far back the history can be scrolled.
const MESSAGE_CAPACITY: usize = 1000;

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

    // No token yet: log in by scanning a QR code (this prints before the screen is taken).
    if let Err(error) =
        cord_core::ensure_token(&state, |step| eprintln!("{}\n", step.describe())).await
    {
        eprintln!("error: {error}");
        return ExitCode::FAILURE;
    }

    // Behavioral modules are registered here. GPG is not one of them: it only acts when
    // asked (`:sign`, `:encrypt`, Enter on a message), see `tasks`.
    let builder = ClientBuilder::new()
        .state_db(state)
        .message_capacity(MESSAGE_CAPACITY);

    let (client, events) = match builder.connect().await {
        Ok(connected) => connected,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    let mut app = App::new(client, events, gpg);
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
        eprintln!("error: {message}");
    }
    match app.shutdown().await {
        Ok(()) => exit.code,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
