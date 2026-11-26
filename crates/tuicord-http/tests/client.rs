//! HttpClient against a wiremock server: headers, 429 handling, error mapping.

use std::sync::Arc;

use serde_json::json;
use tuicord_http::{
    CreateMessage, DefaultHeaders, GetMessages, HttpClient, HttpError, ReqwestTransport,
};
use tuicord_identity::{ClientProperties, UserAgent, super_properties};
use tuicord_model::Snowflake;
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
