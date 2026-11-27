//! Text and styled lines from cache data. Pure: never draws.

use cord_core::cache::Cache;
use cord_core::model::{Channel, Message, Snowflake, Status};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// Width of the `HH:MM ` prefix, used to indent continuation lines.
const TIME_WIDTH: usize = 6;

const AUTHOR_COLORS: [Color; 6] = [
    Color::Cyan,
    Color::Green,
    Color::Yellow,
    Color::Magenta,
    Color::Blue,
    Color::LightRed,
];

/// How a status is written.
pub fn status_label(status: Status) -> &'static str {
    match status {
        Status::Online => "Online",
        Status::Idle => "Idle",
        Status::Dnd => "Do Not Disturb",
        Status::Invisible => "Invisible",
        Status::Offline | Status::Unknown => "Offline",
    }
}

/// A status with the text behind it: `Do Not Disturb — in a meeting`.
pub fn status_line(status: Status, text: Option<&str>) -> String {
    match text {
        Some(text) => format!("{} — {text}", status_label(status)),
        None => status_label(status).to_owned(),
    }
}

/// The color of a status, as Discord's dots.
pub fn status_color(status: Status) -> Color {
    match status {
        Status::Online => Color::Green,
        Status::Idle => Color::Yellow,
        Status::Dnd => Color::Red,
        Status::Invisible | Status::Offline | Status::Unknown => Color::DarkGray,
    }
}

/// `HH:MM Author: content [file: a.png] (edited)`; each extra line of the content
/// is a [`Line`] of its own, indented under the time.
pub fn message_lines(cache: &Cache, message: &Message) -> Vec<Line<'static>> {
    let author = author_name(cache, message);
    let color = AUTHOR_COLORS[(message.author.id.0 % AUTHOR_COLORS.len() as u64) as usize];
    let dim = Style::new().fg(Color::DarkGray);

    let mut content = message.content.lines();
    let mut first = vec![
        Span::styled(format!("{} ", time(&message.timestamp)), dim),
        Span::styled(author, Style::new().fg(color).add_modifier(Modifier::BOLD)),
        Span::raw(": "),
        Span::raw(content.next().unwrap_or_default().to_owned()),
    ];
    let mut lines: Vec<Vec<Span<'static>>> = Vec::new();
    for rest in content {
        lines.push(vec![Span::raw(format!("{:TIME_WIDTH$}{rest}", ""))]);
    }
    let last = lines.last_mut().unwrap_or(&mut first);
    for attachment in &message.attachments {
        last.push(Span::styled(
            format!(" [file: {}]", attachment.filename),
            Style::new().fg(Color::Blue),
        ));
    }
    if message.edited_timestamp.is_some() {
        last.push(Span::styled(" (edited)", dim));
    }
    std::iter::once(first)
        .chain(lines)
        .map(Line::from)
        .collect()
}

/// `Author: content` on one line, for notifications.
pub fn message_preview(cache: &Cache, message: &Message) -> String {
    let content = message.content.lines().next().unwrap_or_default();
    format!("{}: {content}", author_name(cache, message))
}

fn author_name(cache: &Cache, message: &Message) -> String {
    cache
        .display_name(message.guild_id, message.author.id)
        .unwrap_or(&message.author.username)
        .to_owned()
}

/// `My Guild #general`, `@Friend`, or the bare id if the channel is unknown.
pub fn channel_label(cache: &Cache, channel_id: Snowflake) -> String {
    let Some(channel) = cache.channels().get(channel_id) else {
        return channel_id.to_string();
    };
    match channel.guild_id {
        Some(guild_id) => {
            let guild = cache
                .guilds()
                .get(guild_id)
                .map_or_else(|| guild_id.to_string(), |g| g.name.clone());
            format!("{guild} #{}", channel.name.as_deref().unwrap_or("?"))
        }
        None => format!("@{}", dm_name(cache, channel)),
    }
}

/// Names of the DM recipients, or the group name.
pub fn dm_name(cache: &Cache, channel: &Channel) -> String {
    if let Some(name) = channel.name.as_deref().filter(|n| !n.is_empty()) {
        return name.to_owned();
    }
    let names: Vec<_> = channel
        .recipient_ids()
        .into_iter()
        .map(|id| {
            cache
                .users()
                .get(id)
                .map_or_else(|| id.to_string(), |u| u.display_name().to_owned())
        })
        .collect();
    if names.is_empty() {
        channel.id.to_string()
    } else {
        names.join(", ")
    }
}

/// `HH:MM` from an ISO-8601 timestamp (UTC, as sent by Discord).
fn time(timestamp: &str) -> &str {
    timestamp.get(11..16).unwrap_or("--:--")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{DM, GENERAL, GUILD, cache, message};

    fn text(line: &Line<'_>) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn formats_messages_with_display_names() {
        let cache = cache();
        let lines = message_lines(&cache, &message(GENERAL, Some(GUILD), 1, "hi"));
        assert_eq!(
            lines.iter().map(text).collect::<Vec<_>>(),
            ["12:34 MeNick: hi"]
        );
    }

    #[test]
    fn multiline_content_is_indented_and_suffixes_go_last() {
        let cache = cache();
        let mut msg = message(DM, None, 2, "one\ntwo");
        msg.edited_timestamp = Some("2026-01-01T12:35:00+00:00".to_owned());
        let lines = message_lines(&cache, &msg);
        assert_eq!(
            lines.iter().map(text).collect::<Vec<_>>(),
            ["12:34 Friend: one", "      two (edited)"]
        );
    }

    #[test]
    fn labels_channels() {
        let cache = cache();
        assert_eq!(channel_label(&cache, GENERAL), "My Guild #general");
        assert_eq!(channel_label(&cache, DM), "@Friend");
        assert_eq!(channel_label(&cache, Snowflake(999)), "999");
        assert_eq!(
            message_preview(&cache, &message(DM, None, 2, "a\nb")),
            "Friend: a"
        );
    }
}
