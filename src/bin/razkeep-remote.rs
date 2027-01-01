use axum::{
    body::Bytes,
    extract::{Json, State},
    http::{
        header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
        HeaderMap, StatusCode,
    },
    response::{IntoResponse, Response},
};
use razkeep::agent;
use serde_json::Value;
use std::{net::SocketAddr, sync::Arc};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

#[derive(Clone)]
struct RemoteState {
    remote_token: Arc<Zeroizing<String>>,
    client_token: Arc<Zeroizing<String>>,
}

#[tokio::main]
async fn main() {
    let bind = required_env("RAZKEEP_REMOTE_BIND");
    let cert = required_env("RAZKEEP_REMOTE_CERT");
    let key = required_env("RAZKEEP_REMOTE_KEY");
    let remote_token = required_env("RAZKEEP_REMOTE_TOKEN");
    let client_token = required_env("RAZKEEP_CLIENT_TOKEN");
    let address: SocketAddr = bind.parse().expect("RAZKEEP_REMOTE_BIND must be host:port");
    assert!(
        remote_token.len() >= 32,
        "RAZKEEP_REMOTE_TOKEN must contain at least 32 bytes"
    );
    let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
        .await
        .expect("remote TLS certificate or key could not be loaded");
    let state = RemoteState {
        remote_token: Arc::new(Zeroizing::new(remote_token)),
        client_token: Arc::new(Zeroizing::new(client_token)),
    };
    axum_server::bind_rustls(address, config)
        .serve(app(state).into_make_service())
        .await
        .expect("remote MCP server stopped");
}

fn app(state: RemoteState) -> axum::Router {
    axum::Router::new()
        .route("/mcp", axum::routing::post(mcp))
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024))
        .with_state(state)
}

async fn mcp(State(state): State<RemoteState>, headers: HeaderMap, body: Bytes) -> Response {
    if !authorized(&headers, &state.remote_token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error":"Unauthorized"})),
        )
            .into_response();
    }
    if !supports_mcp_json(&headers) {
        return (
            StatusCode::NOT_ACCEPTABLE,
            Json(serde_json::json!({"error":"Unsupported MCP content negotiation"})),
        )
            .into_response();
    }
    let request: Value = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(_) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({"error":"Invalid JSON-RPC request"})),
            )
                .into_response()
        }
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let client_token = state.client_token.clone();
    let result = tokio::task::spawn_blocking(move || agent::handle(request, &client_token)).await;
    match result {
        Ok(Ok(Some(reply))) => (StatusCode::OK, Json(reply)).into_response(),
        Ok(Ok(None)) => StatusCode::ACCEPTED.into_response(),
        Ok(Err(error)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "jsonrpc":"2.0",
                "id":id,
                "error":{"code":-32600,"message":error}
            })),
        )
            .into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":"Remote operation failed"})),
        )
            .into_response(),
    }
}

fn authorized(headers: &HeaderMap, expected: &str) -> bool {
    let Some(value) = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let Some(token) = value.strip_prefix("Bearer ") else {
        return false;
    };
    token.len() == expected.len() && bool::from(token.as_bytes().ct_eq(expected.as_bytes()))
}

fn supports_mcp_json(headers: &HeaderMap) -> bool {
    headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/json"))
        && headers
            .get(ACCEPT)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| {
                value.contains("application/json") && value.contains("text/event-stream")
            })
}

fn required_env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not configured"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const REMOTE_TOKEN: &str = "synthetic-remote-canary-token-32-bytes";
    const CLIENT_TOKEN: &str = "synthetic-client-canary-token";
    // Synthetic localhost-only fixture, valid from 2020 through 2039.
    const TEST_CERT: &str = "-----BEGIN CERTIFICATE-----\nMIIB6zCCAZGgAwIBAgIUSvY6H3thO/h+iqk9y5GXApcxkX0wCgYIKoZIzj0EAwIw\nKzEpMCcGA1UEAwwgUmF6a2VlcCBzeW50aGV0aWMgbG9jYWxob3N0IHRlc3QwHhcN\nMjAwMTAxMDAwMDAwWhcNNDAwMTAxMDAwMDAwWjArMSkwJwYDVQQDDCBSYXprZWVw\nIHN5bnRoZXRpYyBsb2NhbGhvc3QgdGVzdDBZMBMGByqGSM49AgEGCCqGSM49AwEH\nA0IABGlWaZg1+K+w1i5yE28fFOIyFxkimqoe5VHpffkpMnFn5OnSju7R0k7ZplRA\ncVgYwUAQqLwp8R7V7fXg1fSH2/2jgZIwgY8wHQYDVR0OBBYEFBnpv4ZByQ0ggJVK\nhCPwETQ81Ji4MB8GA1UdIwQYMBaAFBnpv4ZByQ0ggJVKhCPwETQ81Ji4MBoGA1Ud\nEQQTMBGHBH8AAAGCCWxvY2FsaG9zdDAMBgNVHRMBAf8EAjAAMA4GA1UdDwEB/wQE\nAwIHgDATBgNVHSUEDDAKBggrBgEFBQcDATAKBggqhkjOPQQDAgNIADBFAiAydmw9\nIsQUfaa7xsWJo0uIqjBhIp27fCV4ux+5i+KbAgIhAPP2YgKbLZlvmwtWcc1vYmI2\n9iA153LqrnYTV2K3LC36\n-----END CERTIFICATE-----\n";
    const TEST_KEY: &str = "-----BEGIN PRIVATE KEY-----\nMIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgXl2+yLVKP6w057ed\nSLsFJfo5j4T5e/lmMOWtyjZjlHKhRANCAARpVmmYNfivsNYuchNvHxTiMhcZIpqq\nHuVR6X35KTJxZ+Tp0o7u0dJO2aZUQHFYGMFAEKi8KfEe1e314NX0h9v9\n-----END PRIVATE KEY-----\n";

    async fn assert_reply(response: reqwest::Response, expected: StatusCode) -> String {
        assert_eq!(response.status(), expected);
        let body = response.text().await.unwrap();
        assert!(!body.contains(REMOTE_TOKEN));
        assert!(!body.contains(CLIENT_TOKEN));
        body
    }

    #[tokio::test]
    async fn tls_relay_enforces_authentication_protocol_limits_and_secret_free_errors() {
        let config = axum_server::tls_rustls::RustlsConfig::from_pem(
            TEST_CERT.as_bytes().to_vec(),
            TEST_KEY.as_bytes().to_vec(),
        )
        .await
        .unwrap();
        let handle = axum_server::Handle::new();
        let server = axum_server::bind_rustls(SocketAddr::from(([127, 0, 0, 1], 0)), config)
            .handle(handle.clone());
        let task = tokio::spawn(async move {
            server
                .serve(
                    app(RemoteState {
                        remote_token: Arc::new(Zeroizing::new(REMOTE_TOKEN.into())),
                        client_token: Arc::new(Zeroizing::new(CLIENT_TOKEN.into())),
                    })
                    .into_make_service(),
                )
                .await
        });
        let address = tokio::time::timeout(Duration::from_secs(5), handle.listening())
            .await
            .unwrap()
            .unwrap();
        let base = format!("https://{address}");
        let untrusted = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        assert!(untrusted.get(format!("{base}/mcp")).send().await.is_err());
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .add_root_certificate(reqwest::Certificate::from_pem(TEST_CERT.as_bytes()).unwrap())
            .build()
            .unwrap();
        let post = || {
            client
                .post(format!("{base}/mcp"))
                .header(CONTENT_TYPE, "application/json")
                .header(ACCEPT, "application/json, text/event-stream")
        };
        for authorization in [None, Some("wrong-remote-token"), Some(CLIENT_TOKEN)] {
            let request = post().body("{}");
            let request = if let Some(token) = authorization {
                request.bearer_auth(token)
            } else {
                request
            };
            assert_reply(request.send().await.unwrap(), StatusCode::UNAUTHORIZED).await;
        }
        let initialize = post()
            .bearer_auth(REMOTE_TOKEN)
            .json(&serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize"}))
            .send()
            .await
            .unwrap();
        let reply: Value =
            serde_json::from_str(&assert_reply(initialize, StatusCode::OK).await).unwrap();
        assert_eq!(reply["id"], 1);
        assert_eq!(reply["result"]["serverInfo"]["name"], "razkeep-agent");
        assert_reply(
            post()
                .bearer_auth(REMOTE_TOKEN)
                .json(&serde_json::json!({
                    "jsonrpc":"2.0","method":"notifications/initialized"
                }))
                .send()
                .await
                .unwrap(),
            StatusCode::ACCEPTED,
        )
        .await;
        let listed = post()
            .bearer_auth(REMOTE_TOKEN)
            .json(&serde_json::json!({
                "jsonrpc":"2.0","id":2,"method":"tools/list"
            }))
            .send()
            .await
            .unwrap();
        let reply: Value =
            serde_json::from_str(&assert_reply(listed, StatusCode::OK).await).unwrap();
        assert_eq!(reply["result"]["tools"].as_array().unwrap().len(), 1);
        assert_eq!(reply["result"]["tools"][0]["name"], agent::TOOL_NAME);
        for params in [
            serde_json::json!({"name":"razkeep.secret.get","arguments":{"canary":CLIENT_TOKEN}}),
            serde_json::json!({"name":agent::TOOL_NAME,"arguments":{}}),
        ] {
            let response = post()
                .bearer_auth(REMOTE_TOKEN)
                .json(&serde_json::json!({
                    "jsonrpc":"2.0","id":"denied-call","method":"tools/call","params":params
                }))
                .send()
                .await
                .unwrap();
            let reply: Value =
                serde_json::from_str(&assert_reply(response, StatusCode::BAD_REQUEST).await)
                    .unwrap();
            assert_eq!(reply["id"], "denied-call");
            assert!(reply.get("error").is_some());
        }
        assert_reply(
            post()
                .bearer_auth(REMOTE_TOKEN)
                .body(format!("{{invalid-{CLIENT_TOKEN}"))
                .send()
                .await
                .unwrap(),
            StatusCode::BAD_REQUEST,
        )
        .await;
        assert_reply(
            client
                .post(format!("{base}/mcp"))
                .bearer_auth(REMOTE_TOKEN)
                .header(CONTENT_TYPE, "application/json")
                .header(ACCEPT, "application/json")
                .body("{}")
                .send()
                .await
                .unwrap(),
            StatusCode::NOT_ACCEPTABLE,
        )
        .await;
        assert_reply(
            client
                .post(format!("{base}/mcp"))
                .bearer_auth(REMOTE_TOKEN)
                .header(CONTENT_TYPE, "text/plain")
                .header(ACCEPT, "application/json, text/event-stream")
                .body("{}")
                .send()
                .await
                .unwrap(),
            StatusCode::NOT_ACCEPTABLE,
        )
        .await;
        assert_reply(
            post()
                .bearer_auth(REMOTE_TOKEN)
                .body("x".repeat(64 * 1024 + 1))
                .send()
                .await
                .unwrap(),
            StatusCode::PAYLOAD_TOO_LARGE,
        )
        .await;
        assert_reply(
            client.get(format!("{base}/missing")).send().await.unwrap(),
            StatusCode::NOT_FOUND,
        )
        .await;
        assert_reply(
            client.get(format!("{base}/mcp")).send().await.unwrap(),
            StatusCode::METHOD_NOT_ALLOWED,
        )
        .await;
        handle.shutdown();
        task.await.unwrap().unwrap();
    }

    #[test]
    fn remote_bearer_auth_is_exact_and_rejects_missing_or_wrong_values() {
        let mut headers = HeaderMap::new();
        assert!(!authorized(&headers, "remote-token"));
        headers.insert(AUTHORIZATION, "Bearer wrong".parse().unwrap());
        assert!(!authorized(&headers, "remote-token"));
        headers.insert(AUTHORIZATION, "Bearer remote-token".parse().unwrap());
        assert!(authorized(&headers, "remote-token"));
        headers.insert(AUTHORIZATION, "Bearer remote-token-extra".parse().unwrap());
        assert!(!authorized(&headers, "remote-token"));
    }

    #[test]
    fn remote_transport_requires_streamable_http_json_headers() {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, "application/json".parse().unwrap());
        headers.insert(
            ACCEPT,
            "application/json, text/event-stream".parse().unwrap(),
        );
        assert!(supports_mcp_json(&headers));
        headers.insert(ACCEPT, "application/json".parse().unwrap());
        assert!(!supports_mcp_json(&headers));
        headers.insert(
            ACCEPT,
            "application/json, text/event-stream".parse().unwrap(),
        );
        headers.insert(CONTENT_TYPE, "text/plain".parse().unwrap());
        assert!(!supports_mcp_json(&headers));
    }
}
