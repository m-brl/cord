use std::collections::HashMap;

use tuicord_model::{Event, ReadStateEntry, Snowflake};

use crate::ApplyEvent;

/// Channel read states type (other types track guild events, notification center…).
const CHANNEL_READ_STATE: u8 = 0;

/// Per-channel read position and mention count.
#[derive(Debug, Default)]
pub struct ReadStateStore {
    entries: HashMap<Snowflake, ReadStateEntry>,
    me: Option<Snowflake>,
}

impl ReadStateStore {
    pub fn get(&self, channel_id: Snowflake) -> Option<&ReadStateEntry> {
        self.entries.get(&channel_id)
    }

    /// Last message the user has read in the channel.
    pub fn last_read(&self, channel_id: Snowflake) -> Option<Snowflake> {
        self.entries
            .get(&channel_id)
            .and_then(|e| e.last_message_id)
    }

    pub fn mention_count(&self, channel_id: Snowflake) -> u32 {
        self.entries.get(&channel_id).map_or(0, |e| e.mention_count)
    }

    fn entry(&mut self, channel_id: Snowflake) -> &mut ReadStateEntry {
        self.entries
            .entry(channel_id)
            .or_insert_with(|| ReadStateEntry {
                id: channel_id,
                last_message_id: None,
                mention_count: 0,
                last_pin_timestamp: None,
                read_state_type: CHANNEL_READ_STATE,
            })
    }
}

impl ApplyEvent for ReadStateStore {
    fn apply(&mut self, event: &Event) {
        match event {
            Event::Ready(ready) => {
                self.me = Some(ready.user.id);
                self.entries = ready
                    .read_state
                    .iter()
                    .filter(|e| e.read_state_type == CHANNEL_READ_STATE)
                    .map(|e| (e.id, e.clone()))
                    .collect();
            }
            Event::MessageAck(ack) => {
                let entry = self.entry(ack.channel_id);
                entry.last_message_id = Some(ack.message_id);
                entry.mention_count = ack.mention_count.unwrap_or(0);
            }
            Event::MessageCreate(m) => {
                let Some(me) = self.me else { return };
                if m.author.id == me {
                    // Sending a message marks the channel as read.
                    let entry = self.entry(m.channel_id);
                    entry.last_message_id = Some(m.id);
                    entry.mention_count = 0;
                } else if m.mention_everyone || m.mentions.iter().any(|u| u.id == me) {
                    self.entry(m.channel_id).mention_count += 1;
                }
            }
            _ => {}
        }
    }
}
