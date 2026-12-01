//! Discord REST API client.
//!
//! [`HttpClient`] composes [`headers`], [`ratelimit`] and a [`transport`]; typed
//! endpoints live in [`endpoints`] as thin `impl HttpClient` blocks, one file per area.

pub mod captcha;
pub mod client;
pub mod endpoints;
pub mod error;
pub mod headers;
pub mod multipart;
pub mod ratelimit;
pub mod route;
pub mod transport;

pub use captcha::{CaptchaError, CaptchaSolution, CaptchaSolver};
pub use client::{Body, HttpClient};
pub use endpoints::messages::{CreateMessage, GetMessages};
pub use endpoints::settings::StatusChange;
pub use error::{Captcha, HttpError};
pub use headers::DefaultHeaders;
pub use multipart::Upload;
pub use route::{Method, Route};
pub use transport::{HttpRequest, HttpResponse, HttpTransport, ReqwestTransport};
