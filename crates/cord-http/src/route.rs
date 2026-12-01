//! What a request targets, and which rate-limit bucket it falls in.

use std::fmt::{self, Write};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Path segments whose following ID is a "major parameter": it splits rate-limit buckets.
const MAJOR_PARAMS: [&str; 3] = ["channels", "guilds", "webhooks"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub method: Method,
    /// Path relative to the versioned API root, starting with `/`.
    pub path: String,
    pub query: Vec<(&'static str, String)>,
    /// Headers this request carries on top of [`crate::DefaultHeaders`].
    pub headers: Vec<(&'static str, String)>,
}

impl Route {
    pub fn new(method: Method, path: impl Into<String>) -> Self {
        Self {
            method,
            path: path.into(),
            query: Vec::new(),
            headers: Vec::new(),
        }
    }

    pub fn get(path: impl Into<String>) -> Self {
        Self::new(Method::Get, path)
    }

    pub fn post(path: impl Into<String>) -> Self {
        Self::new(Method::Post, path)
    }

    pub fn put(path: impl Into<String>) -> Self {
        Self::new(Method::Put, path)
    }

    pub fn patch(path: impl Into<String>) -> Self {
        Self::new(Method::Patch, path)
    }

    pub fn delete(path: impl Into<String>) -> Self {
        Self::new(Method::Delete, path)
    }

    /// Adds a query parameter when `value` is `Some`.
    pub fn with_query(mut self, key: &'static str, value: Option<impl ToString>) -> Self {
        if let Some(v) = value {
            self.query.push((key, v.to_string()));
        }
        self
    }

    /// Adds a header when `value` is `Some`.
    pub fn with_header(mut self, name: &'static str, value: Option<impl Into<String>>) -> Self {
        if let Some(v) = value {
            self.headers.push((name, v.into()));
        }
        self
    }

    /// Rate-limit key: method + path where only major-parameter IDs are kept
    /// (`DELETE /channels/1/messages/2` → `DELETE /channels/1/messages/:id`).
    pub fn bucket_key(&self) -> String {
        let mut key = format!("{} ", self.method);
        let mut previous = "";
        for segment in self.path.trim_start_matches('/').split('/') {
            key.push('/');
            let is_id = !segment.is_empty() && segment.bytes().all(|b| b.is_ascii_digit());
            if is_id && !MAJOR_PARAMS.contains(&previous) {
                key.push_str(":id");
            } else {
                key.push_str(segment);
            }
            previous = segment;
        }
        key
    }

    /// Path plus encoded query string.
    pub fn path_and_query(&self) -> String {
        let mut out = self.path.clone();
        for (i, (k, v)) in self.query.iter().enumerate() {
            out.push(if i == 0 { '?' } else { '&' });
            out.push_str(k);
            out.push('=');
            encode_component(v, &mut out);
        }
        out
    }
}

fn encode_component(value: &str, out: &mut String) {
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket_keeps_major_params_only() {
        let r = Route::delete("/channels/1/messages/2");
        assert_eq!(r.bucket_key(), "DELETE /channels/1/messages/:id");
        let r = Route::post("/channels/1/messages/2/ack");
        assert_eq!(r.bucket_key(), "POST /channels/1/messages/:id/ack");
        let r = Route::get("/users/@me/channels");
        assert_eq!(r.bucket_key(), "GET /users/@me/channels");
        let r = Route::get("/guilds/9/members/7");
        assert_eq!(r.bucket_key(), "GET /guilds/9/members/:id");
    }

    #[test]
    fn query_is_optional_and_encoded() {
        let r = Route::get("/x")
            .with_query("limit", Some(50))
            .with_query("before", None::<u64>)
            .with_query("q", Some("a b&c"));
        assert_eq!(r.path_and_query(), "/x?limit=50&q=a%20b%26c");
        assert_eq!(r.bucket_key(), "GET /x");
    }
}
