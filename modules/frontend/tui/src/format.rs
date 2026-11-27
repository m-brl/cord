//! Text and styled lines from cache data. Pure: never draws.

use cord_core::cache::Cache;
use cord_core::model::{Channel, Message, Snowflake, Status};
use cord_gpg::{Armor, Authorship, armor};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::state::Reveal;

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

/// What a PGP message shows: never its armor. The text only once it was opened, with a
/// badge for its signature; or, if that is not good, a warning in place of the text.
///
/// Returns the badge/placeholder spans put before the text, and the lines of the text
/// (empty for a warning, whose words are in the spans).
fn pgp_body(
    kind: Armor,
    reveal: Option<&Reveal>,
    author: &str,
) -> (Vec<Span<'static>>, Vec<String>) {
    let dim = Style::new().fg(Color::DarkGray);
    let good = Style::new().fg(Color::Green).add_modifier(Modifier::BOLD);
    let warn = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
    let bad = Style::new().fg(Color::Red).add_modifier(Modifier::BOLD);
    let badge = |style, text: String| vec![Span::styled(text, style), Span::raw(" ")];
    match reveal {
        None => {
            let what = match kind {
                Armor::Encrypted => "🔒 encrypted message — select it (s), then Enter to read",
                Armor::Signed => "✍ signed message — select it (s), then Enter to verify",
            };
            (vec![Span::styled(what, dim)], Vec::new())
        }
        Some(Reveal::Pending) => (vec![Span::styled("… opening", dim)], Vec::new()),
        Some(Reveal::Failed(why)) => (
            vec![Span::styled(format!("✘ cannot open: {why}"), bad)],
            Vec::new(),
        ),
        Some(Reveal::BadSignature(why)) => (
            vec![Span::styled(
                format!("✘ BAD SIGNATURE — message not shown ({why})"),
                bad,
            )],
            Vec::new(),
        ),
        Some(Reveal::Shown(revealed)) => {
            let spans = match &revealed.authorship {
                Authorship::Verified { signer } => badge(good, format!("✔ signed by {signer}")),
                Authorship::NotLinked {
                    signer,
                    fingerprint,
                } => {
                    let fingerprint = fingerprint.to_string();
                    let short = &fingerprint[fingerprint.len().saturating_sub(16)..];
                    badge(
                        warn,
                        format!("⚠ signed by {signer} ({short}), a key not linked to {author}"),
                    )
                }
                Authorship::UnknownKey { key_id } => badge(
                    warn,
                    format!("? signed with key {key_id}, which is not in your keyring"),
                ),
                Authorship::Unsigned => vec![Span::styled("(not signed) ", dim)],
            };
            let text = revealed
                .text
                .trim_end()
                .lines()
                .map(str::to_owned)
                .collect();
            (spans, text)
        }
    }
}

/// `HH:MM Author: content [file: a.png] (edited)`; each extra line of the content
/// is a [`Line`] of its own, indented under the time. A PGP message shows as what
/// `reveal` says about it, see [`pgp_body`].
pub fn message_lines(
    cache: &Cache,
    message: &Message,
    reveal: Option<&Reveal>,
) -> Vec<Line<'static>> {
    let author = author_name(cache, message);
    let color = AUTHOR_COLORS[(message.author.id.0 % AUTHOR_COLORS.len() as u64) as usize];
    let dim = Style::new().fg(Color::DarkGray);

    let (lead, text): (Vec<Span<'static>>, Vec<String>) = match armor(&message.content) {
        Some(kind) => pgp_body(kind, reveal, &author),
        None => (
            Vec::new(),
            message.content.lines().map(str::to_owned).collect(),
        ),
    };
    let mut text = text.into_iter();
    let mut first = vec![
        Span::styled(format!("{} ", time(&message.timestamp)), dim),
        Span::styled(author, Style::new().fg(color).add_modifier(Modifier::BOLD)),
        Span::raw(": "),
    ];
    first.extend(lead);
    first.push(Span::raw(text.next().unwrap_or_default()));
    let mut lines: Vec<Vec<Span<'static>>> = Vec::new();
    for rest in text {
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
    let content = match armor(&message.content) {
        Some(Armor::Encrypted) => "🔒 encrypted message",
        Some(Armor::Signed) => "✍ signed message",
        None => message.content.lines().next().unwrap_or_default(),
    };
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
        let lines = message_lines(&cache, &message(GENERAL, Some(GUILD), 1, "hi"), None);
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
        let lines = message_lines(&cache, &msg, None);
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

    const ARMOR: &str = "-----BEGIN PGP MESSAGE-----\n\nhQEMA...";

    fn shown(authorship: cord_gpg::Authorship) -> Reveal {
        Reveal::Shown(cord_gpg::Revealed {
            text: "line one\nline two".to_owned(),
            authorship,
        })
    }

    fn rendered(reveal: Option<&Reveal>) -> Vec<String> {
        let msg = message(DM, None, 2, ARMOR);
        message_lines(&cache(), &msg, reveal)
            .iter()
            .map(text)
            .collect()
    }

    #[test]
    fn a_pgp_message_is_not_shown_until_opened() {
        let lines = rendered(None);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("encrypted message"), "{lines:?}");
        assert!(!lines[0].contains("BEGIN PGP"), "{lines:?}");
        assert!(rendered(Some(&Reveal::Pending))[0].contains("opening"));
        assert!(
            message_preview(&cache(), &message(DM, None, 2, ARMOR)).contains("🔒"),
            "no armor in previews either"
        );
    }

    #[test]
    fn a_verified_message_shows_the_text_and_who_signed() {
        let lines = rendered(Some(&shown(cord_gpg::Authorship::Verified {
            signer: "Friend <f@example.com>".to_owned(),
        })));
        assert_eq!(
            lines,
            [
                "12:34 Friend: ✔ signed by Friend <f@example.com> line one",
                "      line two"
            ]
        );
    }

    #[test]
    fn a_signature_by_an_unlinked_key_is_flagged() {
        let fingerprint = "C9CACF35EC318DA248F0E616E8FDA67D1BDD55F8".parse().unwrap();
        let lines = rendered(Some(&shown(cord_gpg::Authorship::NotLinked {
            signer: "Mallory".to_owned(),
            fingerprint,
        })));
        assert!(
            lines[0].contains("⚠ signed by Mallory (E8FDA67D1BDD55F8)"),
            "{lines:?}"
        );
        assert!(lines[0].contains("not linked to Friend"), "{lines:?}");
        assert!(lines[0].ends_with("line one"));
    }

    #[test]
    fn a_bad_signature_replaces_the_text() {
        let lines = rendered(Some(&Reveal::BadSignature("altered".to_owned())));
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("BAD SIGNATURE"), "{lines:?}");
        assert!(!lines[0].contains("line one"));
    }
}
