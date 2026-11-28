//! Text and styled lines from cache data. Pure: never draws.

use cord_core::cache::Cache;
use cord_core::model::{Channel, ChannelType, Message, ScheduledEvent, Snowflake, Status};
use cord_gpg::{Armor, Authorship, armor};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::members::Row;
use crate::state::{Reveal, Subject};

/// Width of the `HH:MM ` prefix, used to indent continuation lines.
const TIME_WIDTH: usize = 6;

const ACCENT: Color = Color::Cyan;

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
fn pgp_body(kind: Armor, reveal: Option<&Reveal>, author: &str) -> (Vec<Span<'static>>, String) {
    let dim = Style::new().fg(Color::DarkGray);
    let good = Style::new().fg(Color::Green).add_modifier(Modifier::BOLD);
    let warn = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
    let bad = Style::new().fg(Color::Red).add_modifier(Modifier::BOLD);
    let badge = |style, text: String| vec![Span::styled(text, style), Span::raw(" ")];
    match reveal {
        None => {
            let what = match kind {
                Armor::Encrypted => "🔒 encrypted message — select it (s), then Enter to read",
                Armor::Signed => "🔏 signed message — select it (s), then Enter to verify",
            };
            (vec![Span::styled(what, dim)], String::new())
        }
        Some(Reveal::Pending) => (vec![Span::styled("… opening", dim)], String::new()),
        Some(Reveal::Failed(why)) => (
            vec![Span::styled(format!("✘ cannot open: {why}"), bad)],
            String::new(),
        ),
        Some(Reveal::BadSignature(why)) => (
            vec![Span::styled(
                format!("✘ BAD SIGNATURE — message not shown ({why})"),
                bad,
            )],
            String::new(),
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
            (spans, revealed.text.trim_end().to_owned())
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

    let (lead, text) = match armor(&message.content) {
        Some(kind) => pgp_body(kind, reveal, &author),
        None => (
            Vec::new(),
            crate::mentions::incoming(cache, message, &message.content),
        ),
    };
    let mut body = crate::markdown::lines(&cord_markdown::parse(&text)).into_iter();
    let mut first = vec![
        Span::styled(format!("{} ", time(&message.timestamp)), dim),
        Span::styled(author, Style::new().fg(color).add_modifier(Modifier::BOLD)),
        Span::raw(": "),
    ];
    first.extend(lead);
    first.extend(body.next().unwrap_or_default());
    let mut lines: Vec<Vec<Span<'static>>> = body
        .map(|line| {
            let mut indented = vec![Span::raw(" ".repeat(TIME_WIDTH))];
            indented.extend(line);
            indented
        })
        .collect();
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

/// Everything known of a message, for the details window: one line per fact, a label
/// then its value. The signature is what `reveal` found, since it takes opening the
/// message to know it.
pub fn message_details(
    cache: &Cache,
    message: &Message,
    reveal: Option<&Reveal>,
    width: usize,
) -> Vec<Line<'static>> {
    let dim = Style::new().fg(Color::DarkGray);
    let label = Style::new().fg(Color::Yellow);
    let good = Style::new().fg(Color::Green).add_modifier(Modifier::BOLD);
    let warn = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
    let bad = Style::new().fg(Color::Red).add_modifier(Modifier::BOLD);
    // A value that does not fit goes on under itself, not under its label.
    let row = |name: &str, value: String, style: Style| -> Vec<Line<'static>> {
        let room = width.saturating_sub(LABEL_WIDTH).max(MIN_VALUE_WIDTH);
        wrap(&value, room)
            .into_iter()
            .enumerate()
            .map(|(i, part)| {
                let name = if i == 0 { name } else { "" };
                Line::from(vec![
                    Span::styled(format!("{name:<LABEL_WIDTH$}"), label),
                    Span::styled(part, style),
                ])
            })
            .collect()
    };
    let plain = |name: &str, value: String| row(name, value, Style::new());
    let heading = |title: &str| {
        Line::styled(
            title.to_owned(),
            Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
        )
    };

    let mut lines = vec![heading("Message")];
    lines.extend(plain("id", message.id.to_string()));
    lines.extend(plain("channel", channel_label(cache, message.channel_id)));
    lines.extend(plain("sent", full_time(&message.timestamp)));
    if let Some(edited) = &message.edited_timestamp {
        lines.extend(plain("edited", full_time(edited)));
    }
    if message.pinned {
        lines.extend(plain("pinned", "yes".to_owned()));
    }

    lines.push(Line::raw(""));
    lines.push(heading("Author"));
    lines.extend(plain("name", author_name(cache, message)));
    lines.extend(plain("username", message.author.username.clone()));
    lines.extend(plain("id", message.author.id.to_string()));

    lines.push(Line::raw(""));
    lines.push(heading("Signature"));
    let pgp = |text: String, style: Style| row("pgp", text, style);
    let signature = match armor(&message.content) {
        None => pgp("none: not a PGP message".to_string(), dim),
        Some(_) => match reveal {
            None => pgp(
                "PGP message, not opened yet: Enter verifies it".to_string(),
                dim,
            ),
            Some(Reveal::Pending) => pgp("… opening".to_string(), dim),
            Some(Reveal::Failed(why)) => pgp(format!("✘ cannot open: {why}"), bad),
            Some(Reveal::BadSignature(why)) => pgp(format!("✘ BAD SIGNATURE ({why})"), bad),
            Some(Reveal::Shown(revealed)) => match &revealed.authorship {
                Authorship::Unsigned => pgp("not signed".to_string(), dim),
                Authorship::Verified { signer } => pgp(format!("✔ signed by {signer}"), good),
                Authorship::NotLinked {
                    signer,
                    fingerprint,
                } => {
                    let mut lines = pgp(
                        format!(
                            "⚠ signed by {signer}, a key not linked to {}",
                            author_name(cache, message)
                        ),
                        warn,
                    );
                    lines.extend(plain("key", fingerprint.to_string()));
                    lines
                }
                Authorship::UnknownKey { key_id } => pgp(
                    format!("? signed with key {key_id}, which is not in your keyring"),
                    warn,
                ),
            },
        },
    };
    lines.extend(signature);

    lines.push(Line::raw(""));
    lines.push(heading(&format!(
        "Attachments ({})",
        message.attachments.len()
    )));
    if message.attachments.is_empty() {
        lines.push(Line::styled("none", dim));
    }
    for attachment in &message.attachments {
        let mut facts = vec![human_size(attachment.size)];
        facts.extend(attachment.content_type.clone());
        if let Some((w, h)) = attachment.width.zip(attachment.height) {
            // ASCII on purpose: `×` is ambiguous-width, and some terminals draw it on two
            // columns, which shifts the rest of the line.
            facts.push(format!("{w}x{h}"));
        }
        let name = Style::new().add_modifier(Modifier::BOLD);
        let mut named = wrap(&attachment.filename, width.max(MIN_VALUE_WIDTH));
        // The facts follow the name on its last line, or go on one of their own.
        let facts = format!("  {}", facts.join(", "));
        let last = named.pop().unwrap_or_default();
        lines.extend(named.into_iter().map(|part| Line::styled(part, name)));
        if last.chars().count() + facts.chars().count() <= width {
            lines.push(Line::from(vec![
                Span::styled(last, name),
                Span::styled(facts, dim),
            ]));
        } else {
            lines.push(Line::styled(last, name));
            lines.push(Line::styled(facts.trim_start().to_owned(), dim));
        }
        let room = width.saturating_sub(2).max(MIN_VALUE_WIDTH);
        lines.extend(
            wrap(&attachment.url, room)
                .into_iter()
                .map(|part| Line::styled(format!("  {part}"), Style::new().fg(Color::Blue))),
        );
    }
    lines
}

/// A `label  value` row of the details window; a value that does not fit goes on under
/// itself.
fn detail_rows(width: usize, name: &str, value: String) -> Vec<Line<'static>> {
    let room = width.saturating_sub(LABEL_WIDTH).max(MIN_VALUE_WIDTH);
    wrap(&value, room)
        .into_iter()
        .enumerate()
        .map(|(i, part)| {
            let name = if i == 0 { name } else { "" };
            Line::from(vec![
                Span::styled(
                    format!("{name:<LABEL_WIDTH$}"),
                    Style::new().fg(Color::Yellow),
                ),
                Span::raw(part),
            ])
        })
        .collect()
}

fn detail_heading(title: &str) -> Line<'static> {
    Line::styled(
        title.to_owned(),
        Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
    )
}

/// What the details window shows of a user, a server or a channel, from what the cache
/// knows. `rows` is the member list of the open channel.
pub fn subject_details(
    cache: &Cache,
    subject: Subject,
    rows: &[Row],
    width: usize,
) -> Vec<Line<'static>> {
    match subject {
        Subject::User(id) => profile_details(cache, id, rows, width),
        Subject::Guild(id) => guild_details(cache, id, width),
        Subject::Channel(id) => channel_details(cache, id, width),
    }
}

fn profile_details(
    cache: &Cache,
    user_id: Snowflake,
    rows: &[Row],
    width: usize,
) -> Vec<Line<'static>> {
    let row = |name: &str, value: String| detail_rows(width, name, value);
    let member = rows.iter().find_map(|r| match r {
        Row::Member {
            user_id: Some(id),
            name,
            username,
            status,
        } if *id == user_id => Some((name.clone(), username.clone(), *status)),
        _ => None,
    });
    let user = cache.users().get(user_id);
    let (name, username, status) = member.unwrap_or_else(|| {
        (
            user.map_or_else(|| user_id.to_string(), |u| u.display_name().to_owned()),
            user.map(|u| u.username.clone()).unwrap_or_default(),
            cache.presences().status(user_id),
        )
    });
    let mut lines = vec![detail_heading("Profile")];
    lines.extend(row("name", name));
    if !username.is_empty() {
        lines.extend(row("username", username));
    }
    lines.push(Line::from(vec![
        Span::styled(
            format!("{:<LABEL_WIDTH$}", "status"),
            Style::new().fg(Color::Yellow),
        ),
        Span::styled("● ", Style::new().fg(status_color(status))),
        Span::raw(status_label(status)),
    ]));
    if let Some(global) = user.and_then(|u| u.global_name.clone()) {
        lines.extend(row("global name", global));
    }
    if user.is_some_and(|u| u.bot) {
        lines.extend(row("bot", "yes".to_owned()));
    }
    lines.extend(row("id", user_id.to_string()));
    lines.extend(row("created", date_of(user_id.timestamp_ms())));
    lines
}

fn guild_details(cache: &Cache, guild_id: Snowflake, width: usize) -> Vec<Line<'static>> {
    let row = |name: &str, value: String| detail_rows(width, name, value);
    let mut lines = vec![detail_heading("Server")];
    let Some(guild) = cache.guilds().get(guild_id) else {
        lines.extend(row("id", guild_id.to_string()));
        return lines;
    };
    lines.extend(row("name", guild.name.clone()));
    if let Some(owner) = guild.owner_id {
        let name = cache
            .display_name(Some(guild_id), owner)
            .map_or_else(|| owner.to_string(), str::to_owned);
        lines.extend(row("owner", name));
    }
    if let Some(count) = guild.member_count {
        lines.extend(row("members", count.to_string()));
    }
    let channels = cache.channels().in_guild(guild_id);
    let threads = channels.iter().filter(|c| c.kind.is_thread()).count();
    lines.extend(row(
        "channels",
        format!("{} ({threads} threads)", channels.len() - threads),
    ));
    lines.extend(row("roles", guild.roles.len().to_string()));
    lines.extend(row("id", guild_id.to_string()));
    lines.extend(row("created", date_of(guild_id.timestamp_ms())));
    lines
}

fn channel_details(cache: &Cache, channel_id: Snowflake, width: usize) -> Vec<Line<'static>> {
    let row = |name: &str, value: String| detail_rows(width, name, value);
    let mut lines = vec![detail_heading("Channel")];
    let Some(channel) = cache.channels().get(channel_id) else {
        lines.extend(row("id", channel_id.to_string()));
        return lines;
    };
    let name = match channel.guild_id {
        Some(_) => format!("#{}", channel.name.as_deref().unwrap_or("?")),
        None => dm_name(cache, channel),
    };
    lines.extend(row("name", name));
    lines.extend(row("kind", channel_kind(channel.kind).to_owned()));
    if let Some(guild) = channel.guild_id.and_then(|id| cache.guilds().get(id)) {
        lines.extend(row("server", guild.name.clone()));
    }
    if let Some(parent) = channel.parent_id.and_then(|id| cache.channels().get(id)) {
        let label = if channel.kind.is_thread() {
            "in"
        } else {
            "category"
        };
        lines.extend(row(label, parent.name.clone().unwrap_or_default()));
    }
    if let Some(topic) = channel.topic.as_deref().filter(|t| !t.is_empty()) {
        lines.extend(row("topic", topic.to_owned()));
    }
    if channel.nsfw {
        lines.extend(row("nsfw", "yes".to_owned()));
    }
    if channel.kind.is_private() {
        let me = cache.users().current_user_id();
        let names: Vec<_> = channel
            .recipient_ids()
            .into_iter()
            .chain(me)
            .map(|id| {
                cache
                    .display_name(None, id)
                    .map_or_else(|| id.to_string(), str::to_owned)
            })
            .collect();
        lines.extend(row("members", names.join(", ")));
    }
    lines.extend(row("id", channel_id.to_string()));
    lines.extend(row("created", date_of(channel_id.timestamp_ms())));
    lines
}

fn channel_kind(kind: ChannelType) -> &'static str {
    match kind {
        ChannelType::GuildText => "text",
        ChannelType::Dm => "direct message",
        ChannelType::GuildVoice => "voice",
        ChannelType::GroupDm => "group DM",
        ChannelType::GuildCategory => "category",
        ChannelType::GuildAnnouncement => "announcements",
        ChannelType::AnnouncementThread | ChannelType::PublicThread => "thread",
        ChannelType::PrivateThread => "private thread",
        ChannelType::GuildStageVoice => "stage",
        ChannelType::GuildDirectory => "directory",
        ChannelType::GuildForum => "forum",
        ChannelType::GuildMedia => "media",
        ChannelType::Unknown(_) => "unknown",
    }
}

/// `2026-01-01` (UTC) from a Unix time in milliseconds.
fn date_of(unix_ms: u64) -> String {
    // Days since 1970-01-01 to a calendar date (Howard Hinnant's civil_from_days).
    let days = i64::try_from(unix_ms / 86_400_000).unwrap_or(0) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Width of the label column of the details window.
const LABEL_WIDTH: usize = 11;
/// Narrowest a value is wrapped to, however small the window.
const MIN_VALUE_WIDTH: usize = 10;

/// Cuts `text` into lines of at most `width` chars: at spaces when it can, in the middle
/// of a word (a url, a fingerprint) when it must. Never empty.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split(' ') {
        let mut word: Vec<char> = word.chars().collect();
        let used = current.chars().count();
        if used > 0 && used + 1 + word.len() <= width {
            current.push(' ');
        } else if used > 0 {
            lines.push(std::mem::take(&mut current));
        }
        while word.len() > width {
            let rest = word.split_off(width);
            lines.push(word.into_iter().collect());
            word = rest;
        }
        current.extend(word);
    }
    lines.push(current);
    lines
}

/// `2026-01-01 12:34:56 +00:00` from an ISO-8601 timestamp, or the text as it came.
fn full_time(timestamp: &str) -> String {
    match (timestamp.get(..10), timestamp.get(11..19)) {
        (Some(date), Some(clock)) => {
            let zone = timestamp.get(19..).map(|rest| {
                // Drops the fraction of a second, keeps `Z` or `+hh:mm`.
                let at = rest.find(['Z', '+', '-']).unwrap_or(rest.len());
                match &rest[at..] {
                    "Z" | "" => "UTC",
                    zone => zone,
                }
            });
            format!("{date} {clock} {}", zone.unwrap_or("UTC"))
        }
        _ => timestamp.to_owned(),
    }
}

/// `1.5 MB`, `812 B`.
fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// `Author: content` on one line, for notifications.
pub fn message_preview(cache: &Cache, message: &Message) -> String {
    let content = match armor(&message.content) {
        Some(Armor::Encrypted) => "🔒 encrypted message".to_owned(),
        Some(Armor::Signed) => "🔏 signed message".to_owned(),
        None => crate::mentions::incoming(cache, message, &message.content)
            .lines()
            .next()
            .unwrap_or_default()
            .to_owned(),
    };
    format!("{}: {content}", author_name(cache, message))
}

pub fn author_name(cache: &Cache, message: &Message) -> String {
    cache
        .display_name(crate::mentions::guild_of(cache, message), message.author.id)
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

/// The `YYYY-MM-DD` day of an ISO-8601 timestamp (UTC, as sent by Discord), if it has one.
pub fn day(timestamp: &str) -> Option<&str> {
    let day = timestamp.get(..10)?;
    let bytes = day.as_bytes();
    let shaped = bytes.iter().enumerate().all(|(i, b)| {
        if matches!(i, 4 | 7) {
            *b == b'-'
        } else {
            b.is_ascii_digit()
        }
    });
    shaped.then_some(day)
}

/// The `YYYY-MM-DD` day (UTC) that `unix_secs` seconds after the epoch falls in.
pub fn day_from_unix(unix_secs: u64) -> String {
    // Civil-from-days, for the proleptic Gregorian calendar.
    let days = i64::try_from(unix_secs / 86_400).unwrap_or(i64::MAX / 2) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// The line that opens a new day in the messages: `── Today ──`, or the date.
pub fn day_separator(day: &str, today: &str) -> Line<'static> {
    let label = if day == today { "Today" } else { day };
    Line::styled(format!("── {label} ──"), Style::new().fg(Color::DarkGray))
}

/// `HH:MM` from an ISO-8601 timestamp (UTC, as sent by Discord).
fn time(timestamp: &str) -> &str {
    timestamp.get(11..16).unwrap_or("--:--")
}

/// `MM-DD HH:MM` from an ISO-8601 timestamp (UTC, as sent by Discord), `--` when there is
/// none, or the text as it came when it is not a timestamp.
pub fn event_time(timestamp: &str) -> String {
    match (timestamp.get(5..10), timestamp.get(11..16)) {
        (Some(date), Some(clock)) => format!("{date} {clock}"),
        _ if timestamp.is_empty() => "--".to_owned(),
        _ => timestamp.to_owned(),
    }
}

/// What the events window says about the event under its cursor: where it takes place, when
/// it ends, how many are interested, and its description.
pub fn event_details(cache: &Cache, event: &ScheduledEvent) -> Vec<String> {
    let place = match (event.location(), event.channel_id) {
        (Some(location), _) => Some(location.to_owned()),
        (None, Some(channel_id)) => Some(
            cache
                .channels()
                .get(channel_id)
                .and_then(|channel| channel.name.clone())
                .map_or_else(|| channel_id.to_string(), |name| format!("#{name}")),
        ),
        (None, None) => None,
    };
    let mut lines = Vec::new();
    lines.extend(place.map(|place| format!("where: {place}")));
    lines.extend(
        event
            .scheduled_end_time
            .as_deref()
            .filter(|end| !end.is_empty())
            .map(|end| format!("ends: {}", event_time(end))),
    );
    lines.extend(
        event
            .creator
            .as_ref()
            .map(|creator| format!("by: {}", creator.display_name())),
    );
    // No count in the payload means nobody has said so yet.
    lines.push(format!("{} interested", event.user_count.unwrap_or(0)));
    if let Some(description) = event.description.as_deref().filter(|d| !d.is_empty()) {
        lines.push(String::new());
        lines.extend(description.lines().map(str::to_owned));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{DM, GENERAL, GUILD, cache, message};

    fn text(line: &Line<'_>) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    fn event(value: serde_json::Value) -> ScheduledEvent {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn an_event_says_where_how_many_and_what() {
        let cache = cache();
        let voice = event(serde_json::json!({
            "id": "1", "channel_id": GENERAL.to_string(), "user_count": 3,
            "scheduled_end_time": "2026-12-03T22:00:00+00:00",
            "description": "bring snacks\nand friends",
        }));
        assert_eq!(
            event_details(&cache, &voice),
            [
                "where: #general",
                "ends: 12-03 22:00",
                "3 interested",
                "",
                "bring snacks",
                "and friends",
            ]
        );
    }

    #[test]
    fn an_external_event_shows_its_location_and_no_channel() {
        let external = event(serde_json::json!({
            "id": "1", "entity_type": 3, "entity_metadata": {"location": "Café du coin"},
        }));
        assert_eq!(
            event_details(&cache(), &external),
            ["where: Café du coin", "0 interested"]
        );
        assert_eq!(
            event_details(&cache(), &event(serde_json::json!({"id": "1"}))),
            ["0 interested"],
            "the count is always there"
        );
    }

    #[test]
    fn an_event_time_is_the_day_and_the_clock() {
        assert_eq!(event_time("2026-12-03T20:30:00+00:00"), "12-03 20:30");
        assert_eq!(event_time(""), "--");
        assert_eq!(event_time("soon"), "soon");
    }

    #[test]
    fn a_day_is_read_from_a_timestamp() {
        assert_eq!(day("2026-11-28T09:15:00.123000+00:00"), Some("2026-11-28"));
        assert_eq!(day("soon"), None);
        assert_eq!(day(""), None);
    }

    #[test]
    fn a_day_comes_from_unix_seconds() {
        assert_eq!(day_from_unix(0), "1970-01-01");
        assert_eq!(day_from_unix(951_782_400), "2000-02-29");
        assert_eq!(day_from_unix(1_798_415_999), "2026-12-27");
        assert_eq!(day_from_unix(1_798_416_000), "2026-12-28");
    }

    #[test]
    fn a_separator_says_today_or_the_date() {
        assert_eq!(
            text(&day_separator("2026-11-28", "2026-11-28")),
            "── Today ──"
        );
        assert_eq!(
            text(&day_separator("2026-11-27", "2026-11-28")),
            "── 2026-11-27 ──"
        );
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
    fn markdown_is_rendered_not_shown() {
        let msg = message(DM, None, 2, "**hi** ||secret||\n> quoted");
        let lines: Vec<_> = message_lines(&cache(), &msg, None)
            .iter()
            .map(text)
            .collect();
        assert_eq!(lines, ["12:34 Friend: hi ██████", "      ▎ quoted"]);
    }

    #[test]
    fn a_revealed_pgp_message_is_rendered_too() {
        let reveal = Reveal::Shown(cord_gpg::Revealed {
            text: "*one*\ntwo".to_owned(),
            authorship: cord_gpg::Authorship::Unsigned,
        });
        let lines = rendered(Some(&reveal));
        assert_eq!(lines, ["12:34 Friend: (not signed) one", "      two"]);
    }

    #[test]
    fn details_list_author_time_signature_and_attachments() {
        let mut msg = message(DM, None, 2, "hi");
        msg.attachments = serde_json::from_value(serde_json::json!([
            {"id": "7", "filename": "a.png", "size": 1536, "url": "https://cdn/a.png",
             "content_type": "image/png", "width": 10, "height": 20}
        ]))
        .unwrap();
        let lines: Vec<_> = message_details(&cache(), &msg, None, 80)
            .iter()
            .map(text)
            .collect();
        for expected in [
            "id         500",
            "sent       2026-01-01 12:34:56 +00:00",
            "name       Friend",
            "id         2",
            "none: not a PGP message",
            "Attachments (1)",
            "a.png  1.5 KB, image/png, 10x20",
            "  https://cdn/a.png",
        ] {
            assert!(
                lines.iter().any(|l| l == expected || l.contains(expected)),
                "{expected:?} missing in {lines:#?}"
            );
        }
    }

    #[test]
    fn a_long_value_goes_on_under_itself_not_under_its_label() {
        let fingerprint = "C9CACF35EC318DA248F0E616E8FDA67D1BDD55F8".parse().unwrap();
        let msg = message(DM, None, 2, ARMOR);
        let reveal = shown(cord_gpg::Authorship::NotLinked {
            signer: "Mallory <mallory@example.com>".to_owned(),
            fingerprint,
        });
        let lines: Vec<_> = message_details(&cache(), &msg, Some(&reveal), 40)
            .iter()
            .map(text)
            .collect();
        let at = lines.iter().position(|l| l.starts_with("pgp")).unwrap();
        assert_eq!(
            lines[at..at + 4],
            [
                "pgp        ⚠ signed by Mallory",
                "           <mallory@example.com>, a key",
                "           not linked to Friend",
                "key        C9CACF35EC318DA248F0E616E8FDA",
            ]
        );
        assert_eq!(lines[at + 4], "           67D1BDD55F8");
    }

    #[test]
    fn server_and_channel_details_name_what_they_are_about() {
        use crate::test_support::{GENERAL, GUILD};
        let cache = crate::test_support::cache();
        let text = |subject| {
            subject_details(&cache, subject, &[], 50)
                .iter()
                .map(|l| l.to_string())
                .collect::<Vec<_>>()
                .join("\n")
        };
        let guild = text(Subject::Guild(GUILD));
        assert!(
            guild.contains("Server") && guild.contains("created"),
            "{guild}"
        );
        let channel = text(Subject::Channel(GENERAL));
        for expected in ["Channel", "#general", "text", "server"] {
            assert!(channel.contains(expected), "{channel}");
        }
    }

    #[test]
    fn dates_come_from_unix_milliseconds() {
        assert_eq!(date_of(0), "1970-01-01");
        assert_eq!(date_of(951_782_400_000), "2000-02-29");
        assert_eq!(date_of(1_767_225_600_000), "2026-01-01");
    }

    #[test]
    fn the_profile_names_the_member_and_dates_the_account() {
        let cache = crate::test_support::cache();
        let rows = crate::members::rows(&cache, crate::test_support::DM, Status::Dnd).unwrap();
        let text: Vec<String> = subject_details(&cache, Subject::User(Snowflake(2)), &rows, 50)
            .iter()
            .map(|l| l.to_string())
            .collect();
        let text = text.join("\n");
        for expected in ["Profile", "Friend", "id", "created"] {
            assert!(text.contains(expected), "{text}");
        }
    }

    #[test]
    fn wrap_breaks_at_spaces_then_inside_long_words() {
        assert_eq!(wrap("ab cd ef", 5), ["ab cd", "ef"]);
        assert_eq!(wrap("abcdefgh", 3), ["abc", "def", "gh"]);
        assert_eq!(wrap("", 3), [""]);
    }

    #[test]
    fn details_tell_what_the_signature_is() {
        let msg = message(DM, None, 2, ARMOR);
        let details = |reveal: Option<&Reveal>| {
            message_details(&cache(), &msg, reveal, 80)
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert!(details(None).contains("not opened yet"));
        let verified = shown(cord_gpg::Authorship::Verified {
            signer: "Friend".to_owned(),
        });
        assert!(details(Some(&verified)).contains("✔ signed by Friend"));
        let unsigned = shown(cord_gpg::Authorship::Unsigned);
        assert!(details(Some(&unsigned)).contains("not signed"));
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
