//! Browser user agent, in the same format as Vesktop's `BrowserUserAgent`.

use std::fmt;

/// Chrome major version advertised by default. Bump alongside real Chrome releases.
pub const DEFAULT_CHROME_MAJOR: u16 = 142;

/// A Chrome-on-Linux user agent with a reduced (`N.0.0.0`) version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserAgent {
    chrome_major: u16,
}

impl Default for UserAgent {
    fn default() -> Self {
        Self::chrome_linux(DEFAULT_CHROME_MAJOR)
    }
}

impl UserAgent {
    pub fn chrome_linux(chrome_major: u16) -> Self {
        Self { chrome_major }
    }

    /// Value of `browser_version` in the client properties.
    pub fn browser_version(&self) -> String {
        format!("{}.0.0.0", self.chrome_major)
    }
}

impl fmt::Display for UserAgent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{}.0.0.0 Safari/537.36",
            self.chrome_major
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_like_vesktop() {
        let ua = UserAgent::chrome_linux(138);
        assert_eq!(
            ua.to_string(),
            "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36"
        );
        assert_eq!(ua.browser_version(), "138.0.0.0");
    }
}
