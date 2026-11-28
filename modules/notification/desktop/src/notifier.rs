use std::ffi::OsString;
use std::fmt::Debug;
use std::process::Stdio;

use async_trait::async_trait;
use tokio::process::Command;

use crate::NotifyError;

/// The program run by [`DesktopNotifier::new`].
pub const DEFAULT_PROGRAM: &str = "notify-send";

/// What the user is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub body: String,
}

/// Where notifications go. [`DesktopNotifier`] is the real one; tests use fakes.
#[async_trait]
pub trait Notifier: Send + Sync + Debug {
    async fn notify(&self, notification: &Notification) -> Result<(), NotifyError>;
}

/// Runs a `notify-send`-compatible program, so the user's own notification daemon is used.
#[derive(Debug, Clone)]
pub struct DesktopNotifier {
    program: OsString,
    app_name: String,
}

impl DesktopNotifier {
    pub fn new(app_name: impl Into<String>) -> Self {
        Self::with_program(DEFAULT_PROGRAM, app_name)
    }

    /// Any program taking `notify-send`'s arguments (`--app-name NAME -- TITLE BODY`).
    pub fn with_program(program: impl Into<OsString>, app_name: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            app_name: app_name.into(),
        }
    }

    fn args(&self, notification: &Notification) -> Vec<OsString> {
        vec![
            "--app-name".into(),
            (&self.app_name).into(),
            // A title or body starting with `-` is text, not an option.
            "--".into(),
            escape_markup(&notification.title).into(),
            escape_markup(&notification.body).into(),
        ]
    }
}

#[async_trait]
impl Notifier for DesktopNotifier {
    async fn notify(&self, notification: &Notification) -> Result<(), NotifyError> {
        let program = self.program.to_string_lossy().into_owned();
        let status = Command::new(&self.program)
            .args(self.args(notification))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status()
            .await
            .map_err(|source| NotifyError::Spawn {
                program: program.clone(),
                source,
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(NotifyError::Failed {
                program,
                status: status.to_string(),
            })
        }
    }
}

/// Notification daemons render a subset of HTML: a message must show as typed, not as
/// markup (`<b>` would turn bold, `&amp;` would turn into `&`).
pub fn escape_markup(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            c => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(title: &str, body: &str) -> Notification {
        Notification {
            title: title.into(),
            body: body.into(),
        }
    }

    #[test]
    fn markup_is_escaped_and_everything_else_kept() {
        assert_eq!(escape_markup("a<b>&amp; \\ é"), "a&lt;b&gt;&amp;amp; \\ é");
    }

    #[test]
    fn arguments_cannot_be_taken_for_options() {
        let notifier = DesktopNotifier::new("cord");
        let args = notifier.args(&note("--urgency=critical", "-h"));
        let args: Vec<_> = args.iter().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(
            args,
            ["--app-name", "cord", "--", "--urgency=critical", "-h"]
        );
    }

    #[tokio::test]
    async fn a_missing_program_is_an_error() {
        let notifier = DesktopNotifier::with_program("cord-no-such-program", "cord");
        let error = notifier.notify(&note("t", "b")).await.unwrap_err();
        assert!(matches!(error, NotifyError::Spawn { .. }), "{error}");
    }

    #[tokio::test]
    async fn a_failing_program_is_an_error() {
        let notifier = DesktopNotifier::with_program("false", "cord");
        let error = notifier.notify(&note("t", "b")).await.unwrap_err();
        assert!(matches!(error, NotifyError::Failed { .. }), "{error}");
        assert!(
            DesktopNotifier::with_program("true", "cord")
                .notify(&note("t", "b"))
                .await
                .is_ok()
        );
    }
}
