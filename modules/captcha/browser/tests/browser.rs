//! BrowserSolver over a real local socket, with a test standing in for the browser.

use std::time::Duration;

use cord_captcha_browser::BrowserSolver;
use cord_http::{Captcha, CaptchaSolver};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

fn challenge() -> Captcha {
    Captcha {
        captcha_key: vec!["captcha-required".to_owned()],
        captcha_sitekey: Some("site-key".to_owned()),
        captcha_service: Some("hcaptcha".to_owned()),
        captcha_rqdata: Some("rq-data".to_owned()),
        captcha_rqtoken: Some("rq-token".to_owned()),
        captcha_session_id: Some("session".to_owned()),
    }
}

/// A solver that opens nothing and hands the page's URL to the test.
fn solver() -> (BrowserSolver, mpsc::UnboundedReceiver<String>) {
    let (urls, received) = mpsc::unbounded_channel();
    let solver = BrowserSolver::new()
        .with_opener(None::<&str>)
        .with_timeout(Duration::from_secs(10))
        .on_url(move |url| {
            let _ = urls.send(url.to_owned());
        });
    (solver, received)
}

/// `http://127.0.0.1:PORT/PATH` → (`127.0.0.1:PORT`, `/PATH`).
fn split(url: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let slash = rest.find('/').unwrap();
    (rest[..slash].to_owned(), rest[slash..].to_owned())
}

async fn http(address: &str, method: &str, path: &str, body: &str) -> String {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).await.unwrap();
    response
}

#[tokio::test]
async fn page_shows_the_challenge_and_its_answer_is_the_solution() {
    let (solver, mut urls) = solver();
    let challenge = challenge();
    let solving = tokio::spawn(async move { solver.solve(&challenge).await });
    let (address, path) = split(&urls.recv().await.unwrap());

    let page = http(&address, "GET", &path, "").await;
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    assert!(page.contains(r#""sitekey":"site-key""#));
    assert!(page.contains(r#""rqdata":"rq-data""#));

    let elsewhere = http(&address, "POST", "/", "stolen").await;
    assert!(elsewhere.starts_with("HTTP/1.1 404"), "{elsewhere}");

    let answer = http(&address, "POST", &path, "P1_the-token").await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");

    let solution = solving.await.unwrap().unwrap();
    assert_eq!(solution.key, "P1_the-token");
    assert_eq!(solution.rqtoken.as_deref(), Some("rq-token"));
    assert_eq!(solution.session_id.as_deref(), Some("session"));
}

#[tokio::test]
async fn each_challenge_gets_its_own_path() {
    let (solver, mut urls) = solver();
    let solver = solver.with_timeout(Duration::from_millis(50));
    let _ = solver.solve(&challenge()).await;
    let _ = solver.solve(&challenge()).await;
    let first = urls.recv().await.unwrap();
    let second = urls.recv().await.unwrap();
    assert_ne!(split(&first).1, split(&second).1);
}

#[tokio::test]
async fn gives_up_after_the_timeout() {
    let (solver, _urls) = solver();
    let solver = solver.with_timeout(Duration::from_millis(50));
    let error = solver.solve(&challenge()).await.unwrap_err();
    assert!(error.0.contains("not solved"), "{error}");
}

#[tokio::test]
async fn custom_host_is_in_the_url() {
    let (solver, mut urls) = solver();
    let solver = solver
        .with_host("captcha.test")
        .with_timeout(Duration::from_millis(50));
    let _ = solver.solve(&challenge()).await;
    assert!(
        urls.recv()
            .await
            .unwrap()
            .starts_with("http://captcha.test:")
    );
}
