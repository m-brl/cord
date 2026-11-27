use std::collections::{HashMap, VecDeque};

use cord_model::{Event, Message, Snowflake};

use crate::ApplyEvent;

/// Recent messages per channel, oldest first, at most `capacity` per channel.
#[derive(Debug)]
pub struct MessageStore {
    channels: HashMap<Snowflake, VecDeque<Message>>,
    capacity: usize,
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
                    cached.retain(|m| m.id < oldest);
                }
                self.insert_many(messages);
            }
        }
    }

    pub fn clear_channel(&mut self, channel_id: Snowflake) {
        self.channels.remove(&channel_id);
    }

    fn insert(&mut self, message: Message) {
        let messages = self.channels.entry(message.channel_id).or_default();
        match messages.binary_search_by_key(&message.id, |m| m.id) {
            Ok(index) => messages[index] = message,
            Err(index) => {
                messages.insert(index, message);
                while messages.len() > self.capacity {
                    messages.pop_front();
                }
            }
        }
    }

    fn get_mut(&mut self, channel_id: Snowflake, message_id: Snowflake) -> Option<&mut Message> {
        let messages = self.channels.get_mut(&channel_id)?;
        let index = messages.binary_search_by_key(&message_id, |m| m.id).ok()?;
        messages.get_mut(index)
    }

    fn remove(&mut self, channel_id: Snowflake, message_id: Snowflake) {
        if let Some(messages) = self.channels.get_mut(&channel_id)
            && let Ok(index) = messages.binary_search_by_key(&message_id, |m| m.id)
        {
            messages.remove(index);
        }
    }
}

impl ApplyEvent for MessageStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(_) => self.channels.clear(),
            Event::MessageCreate(m) => self.insert(m.as_ref().clone()),
            Event::MessageUpdate(update) => {
                if let Some(message) = self.get_mut(update.channel_id, update.id) {
                    message.apply_update(update);
                }
            }
            Event::MessageDelete(d) => self.remove(d.channel_id, d.id),
            Event::MessageDeleteBulk(d) => {
                d.ids.iter().for_each(|id| self.remove(d.channel_id, *id))
            }
            Event::ChannelDelete(c) | Event::ThreadDelete(c) => self.clear_channel(c.id),
            _ => {}
        }
    }
}
