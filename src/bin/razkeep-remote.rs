use axum::{
    body::Bytes,
    extract::{Json, State},
    http::{
        header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
        HeaderMap, StatusCode,
    },
    response::{IntoResponse, Response},
};
use rusty_vault::agent;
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
    let app = axum::Router::new()
        .route("/mcp", axum::routing::post(mcp))
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024))
        .with_state(state);
    axum_server::bind_rustls(address, config)
        .serve(app.into_make_service())
        .await
        .expect("remote MCP server stopped");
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
    let client_token = state.client_token.clone();
    let result = tokio::task::spawn_blocking(move || agent::handle(request, &client_token)).await;
    match result {
        Ok(Ok(Some(reply))) => (StatusCode::OK, Json(reply)).into_response(),
        Ok(Ok(None)) => StatusCode::ACCEPTED.into_response(),
        Ok(Err(error)) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "jsonrpc":"2.0",
                "id":null,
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
