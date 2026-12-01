//! The smallest HTTP server the page needs: `GET /<secret>` serves it, `POST /<secret>`
//! takes the token. One request per connection; everything else is a 404.

use std::sync::Arc;
use std::time::Duration;

use cord_http::CaptchaError;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

/// Request line and headers past this size are refused.
const MAX_HEAD: usize = 16 * 1024;
/// Bodies past this size are refused (a token is a few kilobytes).
const MAX_BODY: usize = 64 * 1024;
/// How long a connection has to send its request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Serves the page until it posts a token, and returns that token.
pub(crate) async fn serve(
    listener: TcpListener,
    secret: &str,
    page: String,
) -> Result<String, CaptchaError> {
    let path: Arc<str> = format!("/{secret}").into();
    let page: Arc<str> = page.into();
    let (tokens, mut received) = mpsc::channel(1);
    // Dropped on return, which stops the connections still open.
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let (stream, _) = accepted
                    .map_err(|error| CaptchaError(format!("captcha page server failed: {error}")))?;
                connections.spawn(handle(stream, path.clone(), page.clone(), tokens.clone()));
            }
            Some(token) = received.recv() => return Ok(token),
        }
        while connections.try_join_next().is_some() {}
    }
}

async fn handle(
    mut stream: TcpStream,
    path: Arc<str>,
    page: Arc<str>,
    tokens: mpsc::Sender<String>,
) {
    let Ok(Ok(request)) = tokio::time::timeout(REQUEST_TIMEOUT, read_request(&mut stream)).await
    else {
        return;
    };
    let (response, token) = respond(&request, &path, &page);
    // The answer goes out before the token: the server stops once it has the token.
    if stream.write_all(&response.to_bytes()).await.is_err() {
        return;
    }
    let _ = stream.shutdown().await;
    if let Some(token) = token {
        let _ = tokens.send(token).await;
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Request {
    pub method: String,
    pub target: String,
    pub body: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: String,
}

impl Response {
    fn text(status: u16, body: &str) -> Self {
        Self {
            status,
            content_type: "text/plain; charset=utf-8",
            body: body.to_owned(),
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            400 => "Bad Request",
            404 => "Not Found",
            _ => "",
        };
        format!(
            "HTTP/1.1 {} {reason}\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{}",
            self.status,
            self.content_type,
            self.body.len(),
            self.body,
        )
        .into_bytes()
    }
}

/// What to answer, and the token if the request brought a valid one.
pub(crate) fn respond(request: &Request, path: &str, page: &str) -> (Response, Option<String>) {
    if request.target != path {
        return (Response::text(404, "not found"), None);
    }
    match request.method.as_str() {
        "GET" => (
            Response {
                status: 200,
                content_type: "text/html; charset=utf-8",
                body: page.to_owned(),
            },
            None,
        ),
        "POST" => match token(&request.body) {
            Some(token) => (Response::text(200, "ok"), Some(token)),
            None => (Response::text(400, "not a captcha token"), None),
        },
        _ => (Response::text(404, "not found"), None),
    }
}

/// The token goes into a request header: it has to be one non-empty run of visible
/// ASCII characters.
fn token(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?.trim();
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic())).then(|| text.to_owned())
}

async fn read_request(stream: &mut TcpStream) -> std::io::Result<Request> {
    let invalid =
        |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, what.to_owned());
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(position) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break position;
        }
        if buffer.len() > MAX_HEAD {
            return Err(invalid("request head too large"));
        }
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Err(invalid("connection closed mid-request"));
        }
        buffer.extend_from_slice(&chunk[..read]);
    };

    let head = std::str::from_utf8(&buffer[..head_end]).map_err(|_| invalid("head not UTF-8"))?;
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next().unwrap_or_default().split(' ');
    let method = request_line.next().unwrap_or_default().to_owned();
    let target = request_line.next().unwrap_or_default().to_owned();
    let content_length = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("content-length"))
        .map(|(_, value)| value.trim().parse::<usize>())
        .transpose()
        .map_err(|_| invalid("bad content-length"))?
        .unwrap_or(0);
    if content_length > MAX_BODY {
        return Err(invalid("body too large"));
    }

    let mut body = buffer.split_off(head_end + 4);
    while body.len() < content_length {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Err(invalid("connection closed mid-body"));
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(content_length);
    Ok(Request {
        method,
        target,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(method: &str, target: &str, body: &str) -> Request {
        Request {
            method: method.to_owned(),
            target: target.to_owned(),
            body: body.as_bytes().to_vec(),
        }
    }

    #[test]
    fn serves_the_page_at_its_path_only() {
        let (response, token) = respond(&request("GET", "/s", ""), "/s", "<page>");
        assert_eq!(
            (response.status, response.body.as_str(), token),
            (200, "<page>", None)
        );
        assert_eq!(respond(&request("GET", "/", ""), "/s", "p").0.status, 404);
        assert_eq!(
            respond(&request("GET", "/s/x", ""), "/s", "p").0.status,
            404
        );
        assert_eq!(respond(&request("POST", "/x", "tok"), "/s", "p").1, None);
    }

    #[test]
    fn takes_a_posted_token() {
        let (response, token) = respond(&request("POST", "/s", " P1_abc.def \n"), "/s", "p");
        assert_eq!(response.status, 200);
        assert_eq!(token.as_deref(), Some("P1_abc.def"));
    }

    #[test]
    fn refuses_what_cannot_be_a_header() {
        for body in ["", "  ", "a b", "a\r\nX-Evil: 1", "é"] {
            let (response, token) = respond(&request("POST", "/s", body), "/s", "p");
            assert_eq!((response.status, token), (400, None), "{body:?}");
        }
    }
}
