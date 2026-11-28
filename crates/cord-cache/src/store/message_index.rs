//! Inverted index over the text of the cached messages.
//!
//! The index lives next to the messages it covers and is updated by the same calls, so it
//! never outlives them: what is searchable is exactly what is cached, as the frontends
//! see it (after behaviors). Text a frontend only reveals on demand, such as an armored
//! OpenPGP message, is indexed as it is stored: frontends leave those out of results.
//!
//! Text is cut into *words*: maximal runs of alphanumeric characters, lowercased. A
//! query is cut the same way; a message matches when every query word is the start of
//! one of its words, so a search can be typed incrementally.

use std::collections::{BTreeMap, BTreeSet};

use cord_model::Snowflake;

/// A message: its channel, then its id.
pub type MessageKey = (Snowflake, Snowflake);

/// Words of a text, lowercased, in order of appearance (duplicates kept).
pub fn words(text: &str) -> impl Iterator<Item = String> + '_ {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

#[derive(Debug, Default)]
pub struct MessageIndex {
    /// Each word, with the messages that contain it. Sorted, to find a word by prefix.
    words: BTreeMap<String, BTreeSet<MessageKey>>,
}

impl MessageIndex {
    pub fn clear(&mut self) {
        self.words.clear();
    }

    pub fn add(&mut self, key: MessageKey, content: &str) {
        for word in words(content) {
            self.words.entry(word).or_default().insert(key);
        }
    }

    pub fn remove(&mut self, key: MessageKey, content: &str) {
        for word in words(content) {
            if let Some(keys) = self.words.get_mut(&word) {
                keys.remove(&key);
                if keys.is_empty() {
                    self.words.remove(&word);
                }
            }
        }
    }

    /// The messages that contain every word of `query` (each as a prefix), unordered.
    /// Nothing when the query has no word.
    pub fn find(&self, query: &str) -> BTreeSet<MessageKey> {
        let mut matches: Option<BTreeSet<MessageKey>> = None;
        for word in words(query) {
            let with_prefix: BTreeSet<MessageKey> = self
                .words
                .range(word.clone()..)
                .take_while(|(candidate, _)| candidate.starts_with(&word))
                .flat_map(|(_, keys)| keys.iter().copied())
                .collect();
            matches = Some(match matches {
                None => with_prefix,
                Some(previous) => previous.intersection(&with_prefix).copied().collect(),
            });
            if matches.as_ref().is_some_and(BTreeSet::is_empty) {
                break;
            }
        }
        matches.unwrap_or_default()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn key(channel: u64, id: u64) -> MessageKey {
        (Snowflake(channel), Snowflake(id))
    }

    #[test]
    fn words_are_lowercase_alphanumeric_runs() {
        let w: Vec<_> = words("Hello, wörld! it's 42\\now").collect();
        assert_eq!(w, ["hello", "wörld", "it", "s", "42", "now"]);
        assert_eq!(words("  ... ").count(), 0);
    }

    #[test]
    fn every_query_word_must_match_as_a_prefix() {
        let mut index = MessageIndex::default();
        index.add(key(1, 1), "deploy the server tonight");
        index.add(key(1, 2), "the serverless deploy");
        index.add(key(2, 3), "lunch tonight?");

        assert_eq!(index.find("serv"), [key(1, 1), key(1, 2)].into());
        assert_eq!(index.find("SERVER tonig"), [key(1, 1)].into());
        assert_eq!(index.find("tonight"), [key(1, 1), key(2, 3)].into());
        assert!(index.find("server lunch").is_empty());
        assert!(index.find("erver").is_empty(), "prefix, not substring");
        assert!(index.find("").is_empty());
        assert!(index.find(" ?! ").is_empty());
    }

    #[test]
    fn removing_a_message_forgets_its_words() {
        let mut index = MessageIndex::default();
        index.add(key(1, 1), "hello hello world");
        index.add(key(1, 2), "hello");
        index.remove(key(1, 1), "hello hello world");

        assert_eq!(index.find("hello"), [key(1, 2)].into());
        assert!(index.find("world").is_empty());
        index.remove(key(1, 2), "hello");
        assert!(index.is_empty());
    }
}
