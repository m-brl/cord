use std::collections::{HashMap, VecDeque};

use cord_model::{Event, Message, PartialMessage, Snowflake};

use crate::ApplyEvent;
use crate::store::message_index::{MessageIndex, MessageKey};

/// Recent messages per channel, oldest first, at most `capacity` per channel.
///
/// Their text is indexed (see [`MessageStore::search`]); every way of changing the
/// messages goes through this type, which keeps the index in step.
#[derive(Debug)]
pub struct MessageStore {
    channels: HashMap<Snowflake, VecDeque<Message>>,
    capacity: usize,
    index: MessageIndex,
}

impl Default for MessageStore {
    fn default() -> Self {
        Self::with_capacity(200)
    }
}

impl MessageStore {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            channels: HashMap::new(),
            capacity: capacity.max(1),
            index: MessageIndex::default(),
        }
    }

    /// Cached messages of a channel, oldest first.
    pub fn in_channel(&self, channel_id: Snowflake) -> impl Iterator<Item = &Message> {
        self.channels.get(&channel_id).into_iter().flatten()
    }

    pub fn get(&self, channel_id: Snowflake, message_id: Snowflake) -> Option<&Message> {
        let messages = self.channels.get(&channel_id)?;
        let index = messages.binary_search_by_key(&message_id, |m| m.id).ok()?;
        messages.get(index)
    }

    /// The cached messages that contain every word of `query` (each word as the start of
    /// one of the message's words, ignoring case), newest first. Only `channel_id`'s
    /// messages when given, otherwise every channel. Nothing for a query without a word.
    pub fn search(&self, query: &str, channel_id: Option<Snowflake>) -> Vec<&Message> {
        let mut found: Vec<&Message> = self
            .index
            .find(query)
            .into_iter()
            .filter(|(channel, _)| channel_id.is_none_or(|wanted| wanted == *channel))
            .filter_map(|(channel, id)| self.get(channel, id))
            .collect();
        // Snowflakes order by creation time, across channels too.
        found.sort_by_key(|m| std::cmp::Reverse((m.id, m.channel_id)));
        found
    }

    /// Adds messages fetched over REST (any order; duplicates replace cached copies).
    pub fn insert_many(&mut self, messages: impl IntoIterator<Item = Message>) {
        for message in messages {
            self.insert(message);
        }
    }

    /// Adds the page that ends at the newest message of a channel (any order): cached
    /// messages in its range that it lacks were deleted meanwhile and are dropped. An
    /// empty page empties the channel.
    pub fn replace_latest(&mut self, channel_id: Snowflake, messages: Vec<Message>) {
        let messages: Vec<_> = messages
            .into_iter()
            .filter(|m| m.channel_id == channel_id)
            .collect();
        match messages.iter().map(|m| m.id).min() {
            None => self.clear_channel(channel_id),
            Some(oldest) => {
                if let Some(cached) = self.channels.get_mut(&channel_id) {
                    let (kept, dropped): (VecDeque<_>, VecDeque<_>) = std::mem::take(cached)
                        .into_iter()
                        .partition(|m| m.id < oldest);
                    *cached = kept;
                    for message in &dropped {
                        self.index.remove(key(message), &message.content);
                    }
                }
                self.insert_many(messages);
            }
        }
    }

    pub fn clear_channel(&mut self, channel_id: Snowflake) {
        for message in self.channels.remove(&channel_id).into_iter().flatten() {
            self.index.remove(key(&message), &message.content);
        }
    }

    fn insert(&mut self, message: Message) {
        let messages = self.channels.entry(message.channel_id).or_default();
        self.index.add(key(&message), &message.content);
        match messages.binary_search_by_key(&message.id, |m| m.id) {
            Ok(index) => {
                let replaced = std::mem::replace(&mut messages[index], message);
                self.index.remove(key(&replaced), &replaced.content);
            }
            Err(index) => {
                messages.insert(index, message);
                while messages.len() > self.capacity {
                    if let Some(evicted) = messages.pop_front() {
                        self.index.remove(key(&evicted), &evicted.content);
                    }
                }
            }
        }
    }

    fn update(&mut self, update: &PartialMessage) {
        let Some(messages) = self.channels.get_mut(&update.channel_id) else {
            return;
        };
        let Ok(index) = messages.binary_search_by_key(&update.id, |m| m.id) else {
            return;
        };
        let message = &mut messages[index];
        self.index.remove(key(message), &message.content);
        message.apply_update(update);
        self.index.add(key(message), &message.content);
    }

    fn remove(&mut self, channel_id: Snowflake, message_id: Snowflake) {
        if let Some(messages) = self.channels.get_mut(&channel_id)
            && let Ok(index) = messages.binary_search_by_key(&message_id, |m| m.id)
            && let Some(message) = messages.remove(index)
        {
            self.index.remove(key(&message), &message.content);
        }
    }
}

fn key(message: &Message) -> MessageKey {
    (message.channel_id, message.id)
}

impl ApplyEvent for MessageStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(_) => {
                self.channels.clear();
                self.index.clear();
            }
            Event::MessageCreate(m) => self.insert(m.as_ref().clone()),
            Event::MessageUpdate(update) => self.update(update),
            Event::MessageDelete(d) => self.remove(d.channel_id, d.id),
            Event::MessageDeleteBulk(d) => {
                d.ids.iter().for_each(|id| self.remove(d.channel_id, *id))
            }
            Event::ChannelDelete(c) | Event::ThreadDelete(c) => self.clear_channel(c.id),
            _ => {}
        }
    }
}
