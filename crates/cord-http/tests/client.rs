//! HttpClient against a wiremock server: headers, 429 handling, error mapping.

use std::sync::Arc;

use cord_http::{
    CreateMessage, DefaultHeaders, GetMessages, HttpClient, HttpError, ReqwestTransport,
    StatusChange, Upload,
};
use cord_identity::{ClientProperties, UserAgent, super_properties};
use cord_model::{InviteCode, Snowflake, Status};
use serde_json::json;
use wiremock::matchers::{body_partial_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn client(server: &MockServer) -> (HttpClient, ClientProperties) {
    let ua = UserAgent::chrome_linux(142);
    let props = ClientProperties::web_linux(681_625, "en-US", &ua);
    let headers = DefaultHeaders::new(
        "tok".to_owned().into(),
        &props,
        "Europe/Paris",
        "https://discord.com",
    );
    let transport = Arc::new(ReqwestTransport::with_defaults().unwrap());
    (
        HttpClient::new(format!("{}/api/v9", server.uri()), headers, transport),
        props,
    )
}

fn message_json(id: &str, content: &str) -> serde_json::Value {
    json!({
        "id": id, "channel_id": "5", "content": content, "timestamp": "2026-01-01T00:00:00Z",
        "author": {"id": "1", "username": "me", "discriminator": "0"}
    })
}

#[tokio::test]
async fn sends_web_client_headers_and_body() {
    let server = MockServer::start().await;
    let (client, props) = client(&server);

    Mock::given(method("POST"))
        .and(path("/api/v9/channels/5/messages"))
        .and(header("authorization", "tok"))
        .and(header(
            "x-super-properties",
            super_properties::encode(&props).as_str(),
        ))
        .and(header("x-discord-locale", "en-US"))
        .and(header("x-discord-timezone", "Europe/Paris"))
        .and(header("content-type", "application/json"))
        .and(body_partial_json(json!({"content": "hello", "tts": false})))
        .respond_with(ResponseTemplate::new(200).set_body_json(message_json("9", "hello")))
        .expect(1)
        .mount(&server)
        .await;

    let sent = client
        .create_message(Snowflake(5), &CreateMessage::text("hello"))
        .await
        .unwrap();
    assert_eq!(sent.id, Snowflake(9));
}

#[tokio::test]
async fn sends_files_as_multipart() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);

    Mock::given(method("POST"))
        .and(path("/api/v9/channels/5/messages"))
        .and(wiremock::matchers::header_regex(
            "content-type",
            "^multipart/form-data; boundary=",
        ))
        .and(wiremock::matchers::body_string_contains(
            "name=\"files[0]\"; filename=\"a.txt\"",
        ))
        .and(wiremock::matchers::body_string_contains(
            "\"attachments\":[{\"id\":0,\"filename\":\"a.txt\"}]",
        ))
        .and(wiremock::matchers::body_string_contains("file-bytes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(message_json("9", "hi")))
        .expect(1)
        .mount(&server)
        .await;

    let files = [Upload {
        filename: "a.txt".to_owned(),
        data: b"file-bytes".to_vec(),
    }];
    let sent = client
        .create_message_with_files(Snowflake(5), &CreateMessage::text("hi"), &files)
        .await
        .unwrap();
    assert_eq!(sent.id, Snowflake(9));
}

#[tokio::test]
async fn retries_after_429() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);

    Mock::given(method("GET"))
        .and(path("/api/v9/channels/5/messages"))
        .and(query_param("limit", "2"))
        .respond_with(ResponseTemplate::new(429).set_body_json(
            json!({"message": "You are being rate limited.", "retry_after": 0.05, "global": false}),
        ))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v9/channels/5/messages"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([message_json("2", "b"), message_json("1", "a")])),
        )
        .mount(&server)
        .await;

    let started = std::time::Instant::now();
    let page = GetMessages {
        limit: Some(2),
        ..Default::default()
    };
    let messages = client.get_messages(Snowflake(5), &page).await.unwrap();
    assert_eq!(messages.len(), 2);
    assert!(
        started.elapsed() >= std::time::Duration::from_millis(50),
        "retry_after honoured"
    );
}

#[tokio::test]
async fn gives_up_after_max_retries() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);
    let client = client.with_max_retries(1);

    Mock::given(method("GET"))
        .respond_with(
            ResponseTemplate::new(429).set_body_json(json!({"retry_after": 0.01, "global": true})),
        )
        .expect(2)
        .mount(&server)
        .await;

    let err = client.current_user().await.unwrap_err();
    assert!(
        matches!(err, HttpError::RateLimited { attempts: 2, .. }),
        "{err:?}"
    );
}

#[tokio::test]
async fn maps_unauthorized_and_api_errors() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);

    Mock::given(path("/api/v9/users/@me"))
        .respond_with(
            ResponseTemplate::new(401)
                .set_body_json(json!({"message": "401: Unauthorized", "code": 0})),
        )
        .mount(&server)
        .await;
    Mock::given(path("/api/v9/channels/7"))
        .respond_with(
            ResponseTemplate::new(403)
                .set_body_json(json!({"message": "Missing Access", "code": 50001})),
        )
        .mount(&server)
        .await;

    assert!(matches!(
        client.current_user().await,
        Err(HttpError::Unauthorized)
    ));
    assert!(matches!(
        client.get_channel(Snowflake(7)).await,
        Err(HttpError::Api {
            status: 403,
            code: 50001,
            ..
        })
    ));
}

#[tokio::test]
async fn ack_posts_null_token() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);

    Mock::given(method("POST"))
        .and(path("/api/v9/channels/5/messages/9/ack"))
        .and(body_partial_json(json!({"token": null})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"token": null})))
        .expect(1)
        .mount(&server)
        .await;

    client
        .ack_message(Snowflake(5), Snowflake(9))
        .await
        .unwrap();
}

#[tokio::test]
async fn event_interest_is_put_then_deleted() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);

    for verb in ["PUT", "DELETE"] {
        Mock::given(method(verb))
            .and(path("/api/v9/guilds/10/scheduled-events/5/users/@me"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
    }

    client
        .set_event_interest(Snowflake(10), Snowflake(5), true)
        .await
        .unwrap();
    client
        .set_event_interest(Snowflake(10), Snowflake(5), false)
        .await
        .unwrap();
}

#[tokio::test]
async fn set_status_patches_the_settings_proto() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);

    // `PreloadedUserSettings { status: { status: "dnd", created_at_ms: 1 } }`, base64.
    Mock::given(method("PATCH"))
        .and(path("/api/v9/users/@me/settings-proto/1"))
        .and(body_partial_json(
            json!({"settings": "WgsKBQoDZG5kKgIIAQ=="}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"settings": ""})))
        .expect(1)
        .mount(&server)
        .await;

    client
        .set_status_setting(&StatusChange {
            status: Some(Status::Dnd),
            text: None,
            at_ms: 1,
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn downloads_a_file_without_the_api_headers() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);
    Mock::given(method("GET"))
        .and(path("/attachments/1/a.png"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![1, 2, 3]))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/attachments/1/gone.png"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let bytes = client
        .download(&format!("{}/attachments/1/a.png", server.uri()))
        .await
        .unwrap();
    assert_eq!(bytes, [1, 2, 3]);

    let requests = server.received_requests().await.unwrap();
    let headers = &requests[0].headers;
    assert!(
        headers.get("authorization").is_none(),
        "the token must not leak"
    );
    assert!(headers.get("x-super-properties").is_none());
    assert!(headers.get("user-agent").is_some());

    let missing = client
        .download(&format!("{}/attachments/1/gone.png", server.uri()))
        .await;
    assert!(
        matches!(missing, Err(HttpError::Status { status: 404, .. })),
        "{missing:?}"
    );
    let other = client.download("file:///etc/passwd").await;
    assert!(matches!(other, Err(HttpError::Transport(_))), "{other:?}");
}

#[tokio::test]
async fn lists_the_users_interested_in_an_event() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);
    Mock::given(method("GET"))
        .and(path("/api/v9/guilds/10/scheduled-events/5/users"))
        .and(query_param("limit", "100"))
        .and(query_param("after", "3"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"guild_scheduled_event_id": "5", "user_id": "4", "user": {"id": "4", "username": "a"}},
            {"guild_scheduled_event_id": "5", "user": {"id": "8", "username": "b"}},
        ])))
        .mount(&server)
        .await;

    let users = client
        .event_interested_users(Snowflake(10), Snowflake(5), Some(Snowflake(3)), 100)
        .await
        .unwrap();
    assert_eq!(users, [Snowflake(4), Snowflake(8)]);
}

#[tokio::test]
async fn resolves_and_accepts_an_invite() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);
    let invite = json!({"code": "abc", "guild": {"id": "10", "name": "Rust"}});

    Mock::given(method("GET"))
        .and(path("/api/v9/invites/abc"))
        .and(query_param("with_counts", "true"))
        .and(query_param("with_expiration", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(&invite))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v9/invites/abc"))
        .and(header("x-context-properties", "ctx"))
        .and(body_partial_json(json!({"session_id": "sess"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(&invite))
        .expect(1)
        .mount(&server)
        .await;

    let code = InviteCode::parse("https://discord.gg/abc").unwrap();
    let resolved = client.get_invite(&code).await.unwrap();
    assert_eq!(resolved.target_name(), "Rust");
    let joined = client
        .accept_invite(&code, Some("sess"), Some("ctx".to_owned()))
        .await
        .unwrap();
    assert_eq!(joined.guild.unwrap().id, Snowflake(10));
}

#[tokio::test]
async fn creates_a_guild() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);

    Mock::given(method("POST"))
        .and(path("/api/v9/guilds"))
        .and(body_partial_json(
            json!({"name": "My server", "icon": null, "channels": []}),
        ))
        .respond_with(
            ResponseTemplate::new(201).set_body_json(json!({"id": "20", "name": "My server"})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let guild = client.create_guild("My server").await.unwrap();
    assert_eq!(
        (guild.id, guild.name.as_str()),
        (Snowflake(20), "My server")
    );
}

/// Answers every challenge with a fixed key, and remembers the challenges it saw.
#[derive(Debug, Default)]
struct FakeSolver {
    seen: std::sync::Mutex<Vec<cord_http::Captcha>>,
}

#[async_trait::async_trait]
impl cord_http::CaptchaSolver for FakeSolver {
    async fn solve(
        &self,
        challenge: &cord_http::Captcha,
    ) -> Result<cord_http::CaptchaSolution, cord_http::CaptchaError> {
        self.seen.lock().unwrap().push(challenge.clone());
        Ok(cord_http::CaptchaSolution::for_challenge(
            challenge,
            "solved-key",
        ))
    }
}

fn captcha_body() -> serde_json::Value {
    json!({
        "captcha_key": ["captcha-required"],
        "captcha_sitekey": "site",
        "captcha_service": "hcaptcha",
        "captcha_rqdata": "data",
        "captcha_rqtoken": "rq",
        "captcha_session_id": "sess"
    })
}

#[tokio::test]
async fn solved_captcha_retries_with_its_headers() {
    let server = MockServer::start().await;
    let solver = Arc::new(FakeSolver::default());
    let (client, _) = client(&server);
    let client = client.with_captcha_solver(solver.clone());

    Mock::given(method("POST"))
        .and(path("/api/v9/invites/abc"))
        .and(header("x-captcha-key", "solved-key"))
        .and(header("x-captcha-rqtoken", "rq"))
        .and(header("x-captcha-session-id", "sess"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"code": "abc"})))
        .expect(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v9/invites/abc"))
        .respond_with(ResponseTemplate::new(400).set_body_json(captcha_body()))
        .expect(1)
        .with_priority(2)
        .mount(&server)
        .await;

    let invite = client
        .accept_invite(&InviteCode::parse("abc").unwrap(), None, None)
        .await
        .unwrap();
    assert_eq!(invite.code, "abc");
    let seen = solver.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].captcha_rqdata.as_deref(), Some("data"));
}

#[tokio::test]
async fn captcha_without_solver_is_an_error() {
    let server = MockServer::start().await;
    let (client, _) = client(&server);
    Mock::given(method("POST"))
        .and(path("/api/v9/invites/abc"))
        .respond_with(ResponseTemplate::new(400).set_body_json(captcha_body()))
        .expect(1)
        .mount(&server)
        .await;

    let error = client
        .accept_invite(&InviteCode::parse("abc").unwrap(), None, None)
        .await
        .unwrap_err();
    assert!(
        matches!(error, HttpError::CaptchaRequired(c) if c.captcha_sitekey.as_deref() == Some("site"))
    );
}

#[tokio::test]
async fn second_captcha_is_not_solved_again() {
    let server = MockServer::start().await;
    let solver = Arc::new(FakeSolver::default());
    let (client, _) = client(&server);
    let client = client.with_captcha_solver(solver.clone());
    Mock::given(method("POST"))
        .and(path("/api/v9/invites/abc"))
        .respond_with(ResponseTemplate::new(400).set_body_json(captcha_body()))
        .expect(2)
        .mount(&server)
        .await;

    let error = client
        .accept_invite(&InviteCode::parse("abc").unwrap(), None, None)
        .await
        .unwrap_err();
    assert!(matches!(error, HttpError::CaptchaRequired(_)));
    assert_eq!(solver.seen.lock().unwrap().len(), 1);
}
