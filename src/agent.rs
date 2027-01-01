use crate::browser::{local_agent_request, Request as BrokerRequest};
use serde_json::{json, Value};

pub const TOOL_NAME: &str = "razkeep.github.create_issue";

pub fn handle_line(line: &str, client_token: &str) -> Option<Value> {
    if line.trim().is_empty() {
        return None;
    }
    let request = match serde_json::from_str::<Value>(line) {
        Ok(request) => request,
        Err(_) => {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": "Invalid JSON" }
            }))
        }
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    match handle(request, client_token) {
        Ok(Some(reply)) => Some(reply),
        Ok(None) => None,
        Err(error) => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32600, "message": error }
        })),
    }
}

pub fn handle(request: Value, client_token: &str) -> Result<Option<Value>, &'static str> {
    let id = request.get("id").cloned();
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .ok_or("Missing method")?;
    if id.is_none() {
        return Ok(None);
    }
    let id = id.unwrap();
    let result = match method {
        "initialize" => json!({
            "protocolVersion": "2025-06-18",
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "razkeep-agent", "version": env!("CARGO_PKG_VERSION") }
        }),
        "tools/list" => tools_list(),
        "tools/call" => call_tool(request.get("params").ok_or("Missing params")?, client_token)?,
        _ => return Err("Unsupported method"),
    };
    Ok(Some(
        json!({ "jsonrpc": "2.0", "id": id, "result": result }),
    ))
}

fn tools_list() -> Value {
    json!({
        "tools": [{
            "name": TOOL_NAME,
            "description": "Create one GitHub issue using a saved Razkeep grant.",
            "inputSchema": {
                "type": "object",
                "required": ["credential_id", "repository", "title"],
                "properties": {
                    "credential_id": { "type": "string" },
                    "repository": { "type": "string" },
                    "title": { "type": "string" },
                    "body": { "type": "string" }
                }
            }
        }]
    })
}

fn call_tool(params: &Value, client_token: &str) -> Result<Value, &'static str> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or("Missing tool name")?;
    if name != TOOL_NAME {
        return Err("Unsupported tool");
    }
    let arguments = params
        .get("arguments")
        .and_then(Value::as_object)
        .ok_or("Missing tool arguments")?;
    let text = |name: &str| {
        arguments
            .get(name)
            .and_then(Value::as_str)
            .ok_or("Missing tool argument")
    };
    let response = local_agent_request(BrokerRequest::GithubIssue {
        client_token: client_token.to_owned(),
        credential_id: text("credential_id")?.to_owned(),
        repository: text("repository")?.to_owned(),
        title: text("title")?.to_owned(),
        body: arguments
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    })
    .map_err(|_| "Razkeep is unavailable")?;
    if !response.ok {
        return Ok(json!({
            "isError": true,
            "content": [{ "type": "text", "text": response.error.clone().unwrap_or_else(|| "Operation failed".into()) }]
        }));
    }
    Ok(json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string(&json!({
                "number": response.issue_number,
                "url": response.issue_url
            })).map_err(|_| "Response encoding failed")?
        }]
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_list_does_not_expose_client_token() {
        let response = handle_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}"#,
            "client-token-canary",
        )
        .unwrap();
        assert!(!response.to_string().contains("client-token-canary"));
        assert!(response.to_string().contains(TOOL_NAME));
    }

    #[test]
    fn malformed_json_returns_json_rpc_error_without_input() {
        let response = handle_line("{bad", "client-token-canary").unwrap();
        assert_eq!(response["error"]["code"], -32700);
        assert!(!response.to_string().contains("client-token-canary"));
    }
}
