//! Drawing. Reads the state and the cache; the only output is the frame.

use cord_core::cache::Cache;
use cord_core::model::ScheduledEventStatus;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, ListState, Paragraph, Wrap};

use crate::format;
use crate::help;
use crate::members::{self, Row};
use crate::sidebar::{self, Entry, Marker};
use crate::state::{EventsWindow, Focus, History, Mode, Status, Subject, UiState, Viewport};

const SIDEBAR_WIDTH: u16 = 28;
const ACCENT: Color = Color::Cyan;
const MAX_INPUT_LINES: usize = 8;
const MAX_COMPLETIONS: u16 = 10;
/// Size limits of the members window.
const MEMBERS_MIN_WIDTH: u16 = 20;
const MEMBERS_MAX_WIDTH: u16 = 36;
/// Rows kept free under the members window.
const MEMBERS_BOTTOM_MARGIN: u16 = 3;
/// Width of the message details window.
const INFO_WIDTH: u16 = 90;
const SELECTED_BG: Color = Color::Indexed(236);
/// Longest preview of the message being answered, in the input title.
const REPLY_PREVIEW: usize = 40;

/// Draws everything; returns the measures of the message view, for scrolling.
pub fn draw(frame: &mut Frame<'_>, state: &UiState, cache: &Cache) -> Viewport {
    let [side, main] = Layout::horizontal([Constraint::Length(SIDEBAR_WIDTH), Constraint::Min(0)])
        .areas(frame.area());
    let [header, messages, input, status] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(input_height(state)),
        Constraint::Length(1),
    ])
    .areas(main);

    let [side, presence] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(side);
    draw_sidebar(frame, side, state, cache);
    draw_presence(frame, presence, state);
    draw_header(frame, header, state, cache);
    let viewport = draw_messages(frame, messages, state, cache);
    draw_input(frame, input, state, cache);
    draw_status(frame, status, state);
    let anchor = if state.mode == Mode::Insert {
        input
    } else {
        status
    };
    draw_completions(frame, main, anchor, state);
    draw_search_results(frame, main, status, state, cache);
    if state.members_open {
        draw_members(frame, frame.area(), state, cache);
    }
    if let Some(window) = state.events {
        draw_events(frame, frame.area(), window, cache);
    }
    if state.info_open {
        // The last row stays free: it tells how a download went.
        let screen = frame.area();
        let above_status = Rect::new(
            screen.x,
            screen.y,
            screen.width,
            screen.height.saturating_sub(1),
        );
        draw_info(frame, above_status, state, cache);
    }
    if state.help_open {
        draw_help(frame, frame.area(), state);
    }
    viewport
}

fn panel<'a>(title: impl Into<Line<'a>>, active: bool) -> Block<'a> {
    let style = if active {
        Style::new().fg(ACCENT)
    } else {
        Style::new().fg(Color::DarkGray)
    };
    Block::bordered().title(title).border_style(style)
}

fn draw_sidebar(frame: &mut Frame<'_>, area: Rect, state: &UiState, cache: &Cache) {
    let entries = sidebar::entries(cache, &state.expanded, &state.starred);
    let items: Vec<_> = entries.iter().map(|e| sidebar_item(e, state)).collect();
    let active = state.focus == Focus::Sidebar && state.mode == Mode::Normal;
    let list = List::new(items)
        .block(panel("cord", active))
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    let mut list_state = ListState::default()
        .with_offset(state.sidebar_offset.get())
        .with_selected(sidebar::clamp(&entries, state.cursor));
    frame.render_stateful_widget(list, area, &mut list_state);
    state.sidebar_offset.set(list_state.offset());
}

/// Your status, in the bottom left corner: a colored dot and its name.
fn draw_presence(frame: &mut Frame<'_>, area: Rect, state: &UiState) {
    let Some(status) = state.presence else {
        return;
    };
    let line = Line::from(vec![
        Span::raw(" "),
        Span::styled("●", Style::new().fg(format::status_color(status))),
        Span::raw(format!(
            " {}",
            format::status_line(status, state.custom_status.as_deref())
        )),
    ]);
    frame.render_widget(line, area);
}

fn sidebar_item<'a>(entry: &'a Entry, state: &UiState) -> ListItem<'a> {
    let line = match entry {
        Entry::Header(title) => Line::styled(
            *title,
            Style::new()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        ),
        Entry::Category(name) => {
            Line::styled(format!("  {name}"), Style::new().fg(Color::DarkGray))
        }
        Entry::Forum(name) => {
            Line::styled(format!("   ▤ {name}"), Style::new().fg(Color::DarkGray))
        }
        Entry::Voice { name, stage } => Line::styled(
            format!("   {} {name}", if *stage { "◈" } else { "♪" }),
            Style::new().fg(Color::DarkGray),
        ),
        Entry::VoiceUser {
            name,
            muted,
            deafened,
            live,
        } => voice_user(name, *muted, *deafened, *live),
        Entry::Events { count, live, .. } => events_row(*count, *live),
        Entry::Thread { id, name, marker } => {
            named("     ↳ ", name, *marker, state.current == Some(*id))
        }
        Entry::Dm { id, name, marker } => named(" ", name, *marker, state.current == Some(*id)),
        Entry::Channel { id, name, marker } => {
            named("   #", name, *marker, state.current == Some(*id))
        }
        Entry::Guild {
            name,
            expanded,
            marker,
            ..
        } => named(if *expanded { "▾ " } else { "▸ " }, name, *marker, false),
    };
    ListItem::new(line)
}

/// How many events the guild announces: greyed out when there is none, green while one is
/// going on.
fn events_row(count: usize, live: bool) -> Line<'static> {
    let label = match count {
        0 => "   ◷ no events".to_owned(),
        1 => "   ◷ 1 event".to_owned(),
        n => format!("   ◷ {n} events"),
    };
    let colour = if live { Color::Green } else { Color::DarkGray };
    let style = if count == 0 || live {
        Style::new().fg(colour)
    } else {
        Style::new()
    };
    Line::styled(label, style)
}

/// Someone connected to a voice channel, with what is off: `deaf` says more than `muted`.
fn voice_user(name: &str, muted: bool, deafened: bool, live: bool) -> Line<'_> {
    let dim = Style::new().fg(Color::DarkGray);
    let mut spans = vec![Span::raw(format!("     └ {name}"))];
    let tags = [
        (deafened, "deaf"),
        (muted && !deafened, "muted"),
        (live, "live"),
    ];
    for (on, tag) in tags {
        if on {
            spans.push(Span::styled(format!(" [{tag}]"), dim));
        }
    }
    Line::from(spans)
}

/// `prefix name` with its unread marker; the open channel is highlighted.
fn named<'a>(prefix: &'a str, name: &'a str, marker: Marker, current: bool) -> Line<'a> {
    let mut style = Style::new();
    if current {
        style = style.fg(ACCENT);
    }
    if marker != Marker::None {
        style = style.add_modifier(Modifier::BOLD);
    }
    let mut spans = vec![Span::styled(prefix, style), Span::styled(name, style)];
    match marker {
        Marker::Mentions(count) => spans.push(Span::styled(
            format!(" @{count}"),
            Style::new().fg(Color::Red).add_modifier(Modifier::BOLD),
        )),
        Marker::Unread => spans.push(Span::raw(" •")),
        Marker::None => {}
    }
    Line::from(spans)
}

fn draw_header(frame: &mut Frame<'_>, area: Rect, state: &UiState, cache: &Cache) {
    let Some(channel_id) = state.current else {
        return;
    };
    let mut spans = vec![Span::styled(
        format::channel_label(cache, channel_id),
        Style::new().add_modifier(Modifier::BOLD),
    )];
    let topic = cache
        .channels()
        .get(channel_id)
        .and_then(|c| c.topic.as_deref())
        .filter(|t| !t.is_empty());
    if let Some(topic) = topic {
        let first_line = topic.lines().next().unwrap_or_default();
        spans.push(Span::styled(
            format!(" — {first_line}"),
            Style::new().fg(Color::DarkGray),
        ));
    }
    frame.render_widget(Line::from(spans), area);
}

fn draw_messages(frame: &mut Frame<'_>, area: Rect, state: &UiState, cache: &Cache) -> Viewport {
    let active =
        state.focus == Focus::Messages && matches!(state.mode, Mode::Normal | Mode::Select);
    let title = match state.history {
        History::Loading => "messages (loading older…)",
        History::Exhausted if state.scroll > 0 => "messages (start)",
        _ => "messages",
    };
    let block = panel(title, active);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let Some(channel_id) = state.current else {
        let hint = if state.ready {
            "select a channel: j/k to move, l to open"
        } else {
            "connecting…"
        };
        frame.render_widget(
            Paragraph::new(hint).style(Style::new().fg(Color::DarkGray)),
            inner,
        );
        return Viewport {
            height: inner.height,
            max_scroll: 0,
            scroll: 0,
        };
    };

    let mut lines = Vec::new();
    // Screen rows above the current message, and those of the selected one.
    let mut row = 0;
    let mut selected = None;
    let today = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| format::day_from_unix(since.as_secs()))
        .unwrap_or_default();
    let mut last_day = None;
    for message in cache.messages().in_channel(channel_id) {
        // A line of its own opens each new day.
        let day = format::day(&message.timestamp);
        if day.is_some() && day != last_day {
            let separator = format::day_separator(day.unwrap_or_default(), &today);
            row += Paragraph::new(separator.clone())
                .wrap(Wrap { trim: false })
                .line_count(inner.width);
            lines.push(separator);
            last_day = day;
        }
        let mut message_lines =
            format::message_lines(cache, message, state.reveals.get(&message.id));
        let rows = Paragraph::new(message_lines.clone())
            .wrap(Wrap { trim: false })
            .line_count(inner.width);
        if state.mode == Mode::Select && state.selected == Some(message.id) {
            message_lines = message_lines
                .into_iter()
                .map(|line| line.patch_style(Style::new().bg(SELECTED_BG)))
                .collect();
            selected = Some((row, row + rows));
        }
        row += rows;
        lines.extend(message_lines);
    }
    let paragraph = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total = u16::try_from(row).unwrap_or(u16::MAX);
    let max_scroll = total.saturating_sub(inner.height);
    // Bottom-anchored: `scroll` counts lines up from the newest message.
    let mut offset = max_scroll - state.scroll.min(max_scroll);
    if let Some((top, bottom)) = selected {
        // Scrolls just enough to bring the selected message into view.
        let top = u16::try_from(top).unwrap_or(u16::MAX);
        let bottom = u16::try_from(bottom).unwrap_or(u16::MAX);
        if top < offset {
            offset = top;
        } else if bottom > offset.saturating_add(inner.height) {
            offset = (bottom - inner.height).min(top);
        }
    }
    frame.render_widget(paragraph.scroll((offset, 0)), inner);
    Viewport {
        height: inner.height,
        max_scroll,
        scroll: max_scroll - offset,
    }
}

/// The message box grows with its lines, up to `MAX_INPUT_LINES`.
fn input_height(state: &UiState) -> u16 {
    let lines = state.input.line_count().clamp(1, MAX_INPUT_LINES);
    lines as u16 + 2
}

/// "message", the message it answers, and the files that go with it.
fn input_title(state: &UiState, cache: &Cache) -> String {
    let mut title = "message".to_owned();
    if state.editing.is_some() {
        title = "modify message".to_owned();
    }
    let replied = state
        .current
        .zip(state.reply_to)
        .and_then(|(channel_id, id)| cache.messages().get(channel_id, id));
    if let Some(message) = replied {
        let preview: String = format::message_preview(cache, message)
            .chars()
            .take(REPLY_PREVIEW)
            .collect();
        title = format!("reply to {preview}");
    } else if state.reply_to.is_some() {
        title = "reply".to_owned();
    }
    let mut marks = Vec::new();
    if state.protection.sign {
        marks.push("signed");
    }
    if state.protection.encrypt {
        marks.push("encrypted");
    }
    if !marks.is_empty() {
        title = format!("{title} [{}]", marks.join(", "));
    }
    if state.attachments.is_empty() {
        return title;
    }
    let names: Vec<_> = state
        .attachments
        .iter()
        .map(|p| {
            p.file_name()
                .map_or_else(|| p.to_string_lossy(), |n| n.to_string_lossy())
        })
        .collect();
    format!("{title} + {}", names.join(", "))
}

fn draw_input(frame: &mut Frame<'_>, area: Rect, state: &UiState, cache: &Cache) {
    let insert = state.mode == Mode::Insert;
    let block = panel(input_title(state, cache), insert);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if state.input.is_empty() && !insert {
        let hint = if state.current.is_some() {
            "i to write · M members · ? help"
        } else {
            ""
        };
        frame.render_widget(
            Paragraph::new(hint).style(Style::new().fg(Color::DarkGray)),
            inner,
        );
        return;
    }
    let (line, col) = state.input.line_col();
    let line = u16::try_from(line).unwrap_or(u16::MAX);
    let col = u16::try_from(col).unwrap_or(u16::MAX);
    // Keeps the cursor in view on long or numerous lines.
    let top = line.saturating_sub(inner.height.saturating_sub(1));
    let left = col.saturating_sub(inner.width.saturating_sub(1));
    frame.render_widget(
        Paragraph::new(state.input.text()).scroll((top, left)),
        inner,
    );
    if insert {
        frame.set_cursor_position(Position::new(inner.x + col - left, inner.y + line - top));
    }
}

/// The candidates of the Tab completion, listed above the command line.
fn draw_completions(frame: &mut Frame<'_>, main: Rect, status: Rect, state: &UiState) {
    // `status` is the row the list sits right above: the input box while writing.
    let Some(completion) = state.completion.as_ref().filter(|c| c.candidates.len() > 1) else {
        return;
    };
    let height = u16::try_from(completion.candidates.len())
        .unwrap_or(u16::MAX)
        .min(MAX_COMPLETIONS)
        .min(status.y.saturating_sub(main.y));
    let area = Rect::new(main.x, status.y - height, main.width, height);
    let items: Vec<_> = completion
        .candidates
        .iter()
        .map(|c| ListItem::new(c.label.as_str()))
        .collect();
    let list = List::new(items)
        .style(Style::new().bg(Color::Black))
        .highlight_style(Style::new().fg(Color::Black).bg(ACCENT));
    let mut list_state = ListState::default().with_selected(completion.selected);
    frame.render_widget(Clear, area);
    frame.render_stateful_widget(list, area, &mut list_state);
}

/// The results of the `/` search, listed above the status line.
fn draw_search_results(
    frame: &mut Frame<'_>,
    main: Rect,
    status: Rect,
    state: &UiState,
    cache: &Cache,
) {
    if state.mode != Mode::Search {
        return;
    }
    let hits = crate::search::results(cache, state.search.text());
    if hits.is_empty() {
        return;
    }
    let height = u16::try_from(hits.len())
        .unwrap_or(u16::MAX)
        .min(MAX_COMPLETIONS)
        .min(status.y.saturating_sub(main.y));
    let area = Rect::new(main.x, status.y - height, main.width, height);
    let items: Vec<_> = hits
        .iter()
        .map(|h| ListItem::new(h.label.as_str()))
        .collect();
    let list = List::new(items)
        .style(Style::new().bg(Color::Black))
        .highlight_style(Style::new().fg(Color::Black).bg(ACCENT));
    let mut list_state = ListState::default().with_selected(Some(state.search_selected));
    frame.render_widget(Clear, area);
    frame.render_stateful_widget(list, area, &mut list_state);
}

/// The help panel, centered over the whole screen.
/// The members of the open channel, in a small window over the top right corner.
fn draw_members(frame: &mut Frame<'_>, screen: Rect, state: &UiState, cache: &Cache) {
    let Some(channel_id) = state.current else {
        return;
    };
    let own = state.presence.unwrap_or(cord_core::model::Status::Online);
    let rows = members::rows(cache, channel_id, own);
    let focused = state.focus == Focus::Members;
    // The line of the member under the cursor, to highlight and keep in view.
    let mut cursor_line = None;
    let mut members_seen = 0;
    let lines: Vec<Line<'_>> = match &rows {
        None => vec![Line::styled(
            " no list yet",
            Style::new().fg(Color::DarkGray),
        )],
        Some(rows) => {
            let last = members::selectable(rows).len().saturating_sub(1);
            let cursor = state.members_cursor.min(last);
            rows.iter()
                .enumerate()
                .map(|(at, row)| match row {
                    Row::Heading(title) => Line::styled(
                        title.as_str(),
                        Style::new()
                            .fg(Color::DarkGray)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Row::Member {
                        user_id,
                        name,
                        status,
                        ..
                    } => {
                        let selectable = user_id.is_some();
                        let here = selectable && members_seen == cursor;
                        members_seen += usize::from(selectable);
                        let line = Line::from(vec![
                            Span::styled("● ", Style::new().fg(format::status_color(*status))),
                            Span::raw(name.as_str()),
                        ]);
                        if here && focused {
                            cursor_line = Some(at);
                            line.style(Style::new().fg(Color::Black).bg(ACCENT))
                        } else {
                            line
                        }
                    }
                })
                .collect()
        }
    };
    let widest = lines.iter().map(Line::width).max().unwrap_or(0);
    let width = u16::try_from(widest + 4)
        .unwrap_or(u16::MAX)
        .clamp(MEMBERS_MIN_WIDTH, MEMBERS_MAX_WIDTH)
        .min(screen.width);
    let height = u16::try_from(lines.len() + 2)
        .unwrap_or(u16::MAX)
        .min(screen.height.saturating_sub(MEMBERS_BOTTOM_MARGIN).max(3));
    let area = Rect::new(screen.right() - width, screen.y, width, height);
    // Scrolls just enough for the cursor to stay in the window.
    let inner = usize::from(height.saturating_sub(2));
    let offset = cursor_line.map_or(0, |at| (at + 1).saturating_sub(inner));
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((u16::try_from(offset).unwrap_or(u16::MAX), 0))
            .block(panel("members", focused)),
        area,
    );
}

/// The events of a guild, soonest first, with the details of the one under the cursor.
fn draw_events(frame: &mut Frame<'_>, screen: Rect, window: EventsWindow, cache: &Cache) {
    let store = cache.scheduled_events();
    let events = store.in_guild(window.guild_id);
    let cursor = window.cursor.min(events.len().saturating_sub(1));
    let mut lines: Vec<Line<'_>> = Vec::new();
    let mut cursor_line = 0;
    for (at, event) in events.iter().enumerate() {
        let live = event.status == ScheduledEventStatus::Active;
        let when = if live {
            "now".to_owned()
        } else {
            format::event_time(&event.scheduled_start_time)
        };
        let here = at == cursor;
        let mut spans = vec![Span::raw(format!(" {when:<11} {}", event.name))];
        if store.is_interested(event.id) {
            // Green like the badge of a verified signature; inverted on the cursor row,
            // where green on the highlight would barely show.
            let badge = if here {
                Style::new().fg(Color::Black).bg(Color::Green)
            } else {
                Style::new().fg(Color::Green)
            };
            spans.push(Span::raw(" "));
            spans.push(Span::styled(
                "✔ interested",
                badge.add_modifier(Modifier::BOLD),
            ));
        }
        let line = Line::from(spans);
        if here {
            cursor_line = lines.len();
            lines.push(line.style(Style::new().fg(Color::Black).bg(ACCENT)));
        } else if live {
            lines.push(line.style(Style::new().fg(Color::Green)));
        } else {
            lines.push(line);
        }
    }
    if events.is_empty() {
        lines.push(Line::styled(" no events", Style::new().fg(Color::DarkGray)));
    }
    let list_len = lines.len();
    if let Some(event) = events.get(cursor) {
        lines.push(Line::raw(""));
        lines.extend(
            format::event_details(cache, event)
                .into_iter()
                .map(|text| Line::styled(format!(" {text}"), Style::new().fg(Color::Gray))),
        );
    }
    let width = INFO_WIDTH.min(screen.width);
    let height = u16::try_from(lines.len() + 2)
        .unwrap_or(u16::MAX)
        .min(screen.height);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    // Scrolls just enough for the event under the cursor to stay in view.
    let inner = usize::from(height.saturating_sub(2));
    let offset = if list_len > inner {
        (cursor_line + 1).saturating_sub(inner)
    } else {
        0
    };
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((u16::try_from(offset).unwrap_or(u16::MAX), 0))
            .block(panel("events - j k move, l interested, Esc closes", true)),
        area,
    );
}

/// Everything about the selected message, in a window over the screen.
fn draw_info(frame: &mut Frame<'_>, screen: Rect, state: &UiState, cache: &Cache) {
    let message = state
        .current
        .zip(state.selected)
        .and_then(|(channel_id, id)| cache.messages().get(channel_id, id));
    let width = INFO_WIDTH.min(screen.width);
    let inner_width = width.saturating_sub(2);
    let subject = state.subject.map(|subject| {
        let own = state.presence.unwrap_or(cord_core::model::Status::Online);
        let rows = state
            .current
            .and_then(|channel_id| members::rows(cache, channel_id, own))
            .unwrap_or_default();
        format::subject_details(cache, subject, &rows, usize::from(inner_width))
    });
    let lines = match message {
        _ if subject.is_some() => subject.unwrap_or_default(),
        Some(message) => format::message_details(
            cache,
            message,
            state.reveals.get(&message.id),
            usize::from(inner_width),
        ),
        None => vec![Line::styled(
            "this message is no longer available",
            Style::new().fg(Color::DarkGray),
        )],
    };
    // The lines are already cut to the window, with their own indentation.
    let wrapped = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let height = wrapped.saturating_add(2).min(screen.height);
    let max_scroll = wrapped.saturating_sub(height.saturating_sub(2));
    state.info_max_scroll.set(max_scroll);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    let title = match state.subject {
        Some(Subject::User(_)) => "profile - Esc closes, j k scroll",
        Some(Subject::Guild(_)) => "server - Esc closes, j k scroll",
        Some(Subject::Channel(_)) => "channel - Esc closes, j k scroll",
        None => "message - d downloads, Esc closes, j k scroll",
    };
    let block = panel(title, true);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .scroll((state.info_scroll.min(max_scroll), 0)),
        area,
    );
}

fn draw_help(frame: &mut Frame<'_>, screen: Rect, state: &UiState) {
    let sections = help::sections();
    let key_width = sections
        .iter()
        .flat_map(|s| s.rows.iter().map(|(keys, _)| keys.chars().count()))
        .max()
        .unwrap_or(0);
    let mut lines = Vec::new();
    for section in &sections {
        lines.push(Line::styled(
            section.title,
            Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
        ));
        for (keys, what) in &section.rows {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {keys:<key_width$}  "),
                    Style::new().fg(Color::Yellow),
                ),
                Span::raw(what.as_str()),
            ]));
        }
        lines.push(Line::raw(""));
    }
    let width = u16::try_from(key_width + 60)
        .unwrap_or(u16::MAX)
        .min(screen.width);
    let height = u16::try_from(lines.len() + 2)
        .unwrap_or(u16::MAX)
        .min(screen.height);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    let block = panel("help - Esc closes, j k scroll", true);
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .scroll((state.help_scroll, 0)),
        area,
    );
}

fn draw_status(frame: &mut Frame<'_>, area: Rect, state: &UiState) {
    let (label, color) = match state.mode {
        Mode::Normal => (" NORMAL ", Color::Blue),
        Mode::Insert => (" INSERT ", Color::Green),
        Mode::Command => (" COMMAND ", Color::Magenta),
        Mode::Search => (" SEARCH ", Color::Yellow),
        Mode::Select => (" SELECT ", Color::LightBlue),
    };
    let mut spans = vec![
        Span::styled(
            label,
            Style::new()
                .fg(Color::Black)
                .bg(color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ];
    let typed = match state.mode {
        Mode::Command => Some((':', &state.command)),
        Mode::Search => Some(('/', &state.search)),
        _ => None,
    };
    if let Some((sigil, field)) = typed {
        spans.push(Span::raw(format!("{sigil}{}", field.text())));
        let column = area.x + label.len() as u16 + 2 + field.cursor() as u16;
        frame.set_cursor_position(Position::new(
            column.min(area.right().saturating_sub(1)),
            area.y,
        ));
    } else {
        match &state.status {
            Some(Status::Info(text)) => spans.push(Span::raw(text.as_str())),
            Some(Status::Error(text)) => {
                spans.push(Span::styled(text.as_str(), Style::new().fg(Color::Red)));
            }
            None => {}
        }
    }
    frame.render_widget(Line::from(spans), area);
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::test_support::{GENERAL, GUILD, cache, message};

    fn render(state: &UiState, cache: &Cache) -> (String, Viewport) {
        render_sized(state, cache, 80, 12)
    }

    fn render_sized(state: &UiState, cache: &Cache, width: u16, height: u16) -> (String, Viewport) {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut viewport = Viewport::default();
        terminal
            .draw(|frame| viewport = draw(frame, state, cache))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let text = buffer
            .content()
            .chunks(usize::from(buffer.area.width))
            .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        (text, viewport)
    }

    #[test]
    fn draws_sidebar_messages_and_mode() {
        let mut cache = cache();
        cache
            .messages_mut()
            .insert_many([message(GENERAL, Some(GUILD), 1, "hi")]);
        let mut state = UiState {
            ready: true,
            ..UiState::default()
        };
        state.expanded.insert(GUILD);
        state.open(GENERAL);

        let (screen, viewport) = render(&state, &cache);
        for expected in [
            "Direct messages",
            "Friend •",
            "▾ My Guild @2",
            "#general",
            "#random @2",
            "My Guild #general",
            "12:34 MeNick: hi",
            "NORMAL",
            "i to write · M members",
        ] {
            assert!(
                screen.contains(expected),
                "{expected:?} missing in:\n{screen}"
            );
        }
        assert_eq!(viewport.height, 5);
        assert_eq!(viewport.max_scroll, 0);
    }

    #[test]
    fn your_status_is_in_the_bottom_left_corner() {
        let mut state = UiState {
            presence: Some(cord_core::model::Status::Dnd),
            ..UiState::default()
        };
        let (screen, _) = render(&state, &cache());
        let last = screen.lines().last().unwrap();
        assert!(last.starts_with(" ● Do Not Disturb"), "{last:?}");
        state.presence = None;
        let (screen, _) = render(&state, &cache());
        assert!(!screen.contains("Do Not Disturb"));
    }

    #[test]
    fn long_history_scrolls_from_the_bottom() {
        let mut cache = cache();
        cache.messages_mut().insert_many((0..20).map(|i| {
            let mut m = message(GENERAL, Some(GUILD), 1, &format!("line {i}"));
            m.id = cord_core::model::Snowflake(100 + i);
            m
        }));
        let mut state = UiState::default();
        state.open(GENERAL);

        let (screen, viewport) = render(&state, &cache);
        // 20 messages plus the line that opens their day.
        assert_eq!(viewport.max_scroll, 16);
        assert!(screen.contains("line 19") && !screen.contains("line 13"));

        state.scroll = 16;
        let (screen, _) = render(&state, &cache);
        assert!(screen.contains("line 0") && !screen.contains("line 19"));
    }

    #[test]
    fn selecting_scrolls_to_the_message_and_replying_shows_it_in_the_title() {
        let mut cache = cache();
        cache.messages_mut().insert_many((0..20).map(|i| {
            let mut m = message(GENERAL, Some(GUILD), 1, &format!("line {i}"));
            m.id = cord_core::model::Snowflake(100 + i);
            m
        }));
        let mut state = UiState::default();
        state.open(GENERAL);
        state.mode = Mode::Select;
        state.selected = Some(cord_core::model::Snowflake(101));

        let (screen, viewport) = render(&state, &cache);
        assert!(
            screen.contains("line 1") && !screen.contains("line 19"),
            "{screen}"
        );
        assert_eq!(
            viewport.scroll, 14,
            "one line above the oldest, 14 from the bottom"
        );
        assert!(screen.contains(" SELECT "));

        state.mode = Mode::Insert;
        state.selected = None;
        state.reply_to = Some(cord_core::model::Snowflake(101));
        let (screen, _) = render(&state, &cache);
        assert!(screen.contains("reply to MeNick: line 1"), "{screen}");
    }

    #[test]
    fn members_panel_lists_the_participants_of_the_open_dm() {
        use crate::test_support::DM;
        let mut state = UiState::default();
        state.open(DM);
        let (screen, _) = render_sized(&state, &cache(), 100, 20);
        assert!(!screen.contains("┌members"), "{screen}");

        state.members_open = true;
        let (screen, _) = render_sized(&state, &cache(), 100, 20);
        for expected in ["┌members", "Members — 2", "● Friend", "● me"] {
            assert!(
                screen.contains(expected),
                "missing {expected:?} in\n{screen}"
            );
        }
    }

    fn with_events(cache: &mut Cache) {
        use cord_core::cache::ApplyEvent;
        for (id, start, status) in [
            (1, "2026-12-05T21:30:00+00:00", 1),
            (2, "2026-12-03T20:00:00+00:00", 2),
        ] {
            let event = serde_json::json!({
                "id": id.to_string(), "guild_id": "10", "name": format!("event {id}"),
                "scheduled_start_time": start, "status": status, "description": "bring snacks",
            });
            cache.apply(&cord_core::model::Event::ScheduledEventCreate(Box::new(
                serde_json::from_value(event).unwrap(),
            )));
        }
    }

    #[test]
    fn the_sidebar_counts_the_events_of_an_expanded_guild() {
        let mut cache = cache();
        let state = UiState {
            expanded: [GUILD].into(),
            ..UiState::default()
        };
        let (screen, _) = render_sized(&state, &cache, 100, 30);
        assert!(screen.contains("no events"), "{screen}");
        with_events(&mut cache);
        let (screen, _) = render_sized(&state, &cache, 100, 30);
        assert!(screen.contains("2 events"), "{screen}");
    }

    #[test]
    fn the_events_window_lists_them_with_the_details_of_the_one_under_the_cursor() {
        let mut cache = cache();
        with_events(&mut cache);
        let state = UiState {
            events: Some(crate::state::EventsWindow {
                guild_id: GUILD,
                cursor: 1,
            }),
            ..UiState::default()
        };
        let (screen, _) = render_sized(&state, &cache, 100, 30);
        for expected in [
            "events - j k move, l interested",
            "now",
            "12-05 21:30",
            "event 1",
            "bring snacks",
        ] {
            assert!(
                screen.contains(expected),
                "missing {expected:?} in\n{screen}"
            );
        }
    }

    #[test]
    fn a_green_check_marks_the_events_we_are_interested_in() {
        use cord_core::cache::ApplyEvent;
        let mut cache = cache();
        with_events(&mut cache);
        cache.apply(&cord_core::model::Event::ScheduledEventUserAdd(
            serde_json::from_value(serde_json::json!({
                "guild_scheduled_event_id": "1", "user_id": "1", "guild_id": "10",
            }))
            .unwrap(),
        ));
        let state = UiState {
            events: Some(crate::state::EventsWindow {
                guild_id: GUILD,
                cursor: 0,
            }),
            ..UiState::default()
        };
        let (screen, _) = render_sized(&state, &cache, 100, 30);
        let marked: Vec<_> = screen.lines().filter(|l| l.contains('✔')).collect();
        assert_eq!(marked.len(), 1, "{screen}");
        assert!(marked[0].contains("event 1"), "{screen}");
        assert!(marked[0].contains("✔ interested"), "{screen}");
        assert!(!screen.contains("you too"));
    }

    #[test]
    fn help_panel_lists_keys_and_commands() {
        let state = UiState {
            help_open: true,
            ..UiState::default()
        };
        let (screen, _) = render_sized(&state, &cache(), 100, 50);
        for expected in [
            "help - Esc closes",
            "Normal mode",
            "Shift-Enter",
            ":attach <path>",
        ] {
            assert!(
                screen.contains(expected),
                "missing {expected:?} in\n{screen}"
            );
        }
    }

    #[test]
    fn info_window_shows_the_selected_message() {
        let mut cache = cache();
        cache
            .messages_mut()
            .insert_many([message(GENERAL, Some(GUILD), 1, "hi")]);
        let mut state = UiState {
            mode: Mode::Select,
            info_open: true,
            ..UiState::default()
        };
        state.open(GENERAL);
        state.selected = Some(cord_core::model::Snowflake(500));
        let (screen, _) = render_sized(&state, &cache, 100, 30);
        for expected in [
            "message - d downloads, Esc closes",
            "Author",
            "MeNick",
            "Signature",
            "Attachments (0)",
        ] {
            assert!(
                screen.contains(expected),
                "missing {expected:?} in\n{screen}"
            );
        }
    }

    #[test]
    fn completion_candidates_are_listed_above_the_command_line() {
        use crate::complete;
        let mut state = UiState {
            mode: Mode::Command,
            ..UiState::default()
        };
        complete::complete(&mut state.command, &mut state.completion);
        // One row per command, up to the cap, plus the borders and the command line.
        let rows = u16::try_from(crate::commands::ALL.len())
            .unwrap()
            .min(MAX_COMPLETIONS);
        let (screen, _) = render_sized(&state, &cache(), 100, rows + 5);
        for command in crate::commands::ALL.iter().take(usize::from(rows)) {
            assert!(
                screen.contains(&command.usage()),
                "missing {} in\n{screen}",
                command.name
            );
        }
    }
}
