//! Headless smoke test: `DISCORD_TOKEN=… cargo run -p tuicord-cli`.
//!
//! Connects, prints a READY summary, then every incoming message until Ctrl-C.
//! Logging is controlled by `RUST_LOG` (default `info`).

use std::process::ExitCode;

use tokio::sync::broadcast::error::RecvError;
use tracing_subscriber::EnvFilter;
use tuicord_core::cache::Cache;
use tuicord_core::gateway::CloseAction;
use tuicord_core::model::{Event, Message};
use tuicord_core::{ClientBuilder, ClientEvent};

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let (client, mut events) = match ClientBuilder::new().connect().await {
        Ok(connected) => connected,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::FAILURE;
        }
    };

    let mut code = ExitCode::SUCCESS;
    loop {
        let event = tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            event = events.recv() => event,
        };
        match event {
            Ok(ClientEvent::Dispatch(event)) => match &*event {
                Event::Ready(_) => print_summary(&client.cache().read()),
                Event::MessageCreate(message) => print_message(&client.cache().read(), message),
                _ => {}
            },
            Ok(ClientEvent::Disconnected {
                action: CloseAction::Fatal,
                code: close,
            }) => {
                eprintln!("session refused by Discord (close code {close:?}); check the token");
                code = ExitCode::FAILURE;
                break;
            }
            Ok(ClientEvent::Reconnecting { attempt, delay }) => {
                eprintln!("reconnecting (attempt {attempt}) in {delay:?}");
            }
            Ok(_) => {}
            Err(RecvError::Lagged(missed)) => eprintln!("display lagging, skipped {missed} events"),
            Err(RecvError::Closed) => break,
        }
    }

    if let Err(error) = client.shutdown().await {
        eprintln!("error: {error}");
        code = ExitCode::FAILURE;
    }
    code
}

fn print_summary(cache: &Cache) {
    let me = cache
        .users()
        .current_user()
        .map_or("?", |u| u.username.as_str());
    let dms = cache.channels().private().len();
    println!(
        "logged in as {me}: {} guilds, {dms} private channels",
        cache.guilds().len()
    );
    for guild in cache.guilds().iter() {
        let channels = cache.channels().in_guild(guild.id).len();
        let unread = cache
            .channels()
            .in_guild(guild.id)
            .iter()
            .filter(|c| cache.is_unread(c.id))
            .count();
        println!("  {} ({channels} channels, {unread} unread)", guild.name);
    }
}

fn print_message(cache: &Cache, message: &Message) {
    let channel = cache.channels().get(message.channel_id);
    let location = match (
        message.guild_id.and_then(|g| cache.guilds().get(g)),
        channel,
    ) {
        (Some(guild), Some(channel)) => {
            format!("{} #{}", guild.name, channel.name.as_deref().unwrap_or("?"))
        }
        (None, _) => "DM".to_owned(),
        (Some(guild), None) => format!("{} #{}", guild.name, message.channel_id),
    };
    let author = cache
        .display_name(message.guild_id, message.author.id)
        .unwrap_or(&message.author.username);
    println!("[{location}] {author}: {}", message.content);
}
