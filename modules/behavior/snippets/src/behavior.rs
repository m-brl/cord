use std::sync::Arc;

use async_trait::async_trait;
use cord_behavior::{Behavior, BehaviorError, OutgoingText};

use crate::expand::expand;
use crate::{Clock, SnippetSet, SystemClock};

/// Name used in logs and errors.
pub const NAME: &str = "snippets";

/// Expands the snippets of a message before it is sent. Incoming text is left alone.
#[derive(Debug)]
pub struct SnippetsBehavior {
    set: SnippetSet,
    clock: Arc<dyn Clock>,
}

impl SnippetsBehavior {
    pub fn new(set: SnippetSet) -> Self {
        Self::with_clock(set, Arc::new(SystemClock))
    }

    /// For a time other than the system's, such as a fixed one in tests.
    pub fn with_clock(set: SnippetSet, clock: Arc<dyn Clock>) -> Self {
        Self { set, clock }
    }
}

#[async_trait]
impl Behavior for SnippetsBehavior {
    fn name(&self) -> &str {
        NAME
    }

    async fn outgoing(&self, text: OutgoingText<'_>) -> Result<(), BehaviorError> {
        if !self.set.is_empty() {
            *text.content = expand(&self.set, text.content, self.clock.unix_seconds());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use cord_behavior::{BehaviorChain, SendTarget};
    use cord_model::Snowflake;

    use super::*;

    #[derive(Debug)]
    struct Fixed(i64);

    impl Clock for Fixed {
        fn unix_seconds(&self) -> i64 {
            self.0
        }
    }

    fn chain(source: &str) -> BehaviorChain {
        let set = SnippetSet::parse(source).unwrap();
        BehaviorChain::new(vec![Arc::new(SnippetsBehavior::with_clock(
            set,
            Arc::new(Fixed(1_700_000_000)),
        ))])
    }

    async fn send(chain: &BehaviorChain, text: &str) -> String {
        let mut content = text.to_owned();
        chain
            .on_send(&SendTarget::new(Snowflake(1)), &mut content)
            .await
            .unwrap();
        content
    }

    #[tokio::test]
    async fn expands_outgoing_text_with_the_clock() {
        let chain = chain("today = it is {date} {time}");
        assert_eq!(
            send(&chain, "hey, ;today").await,
            "hey, it is 2023-11-14 22:13"
        );
    }

    #[tokio::test]
    async fn an_empty_set_changes_nothing() {
        let chain = chain("");
        assert_eq!(send(&chain, ";shrug").await, ";shrug");
    }

    #[test]
    fn it_has_a_name() {
        assert_eq!(SnippetsBehavior::new(SnippetSet::default()).name(), NAME);
    }
}
