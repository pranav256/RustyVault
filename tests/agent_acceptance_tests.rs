use chrono::{Duration, Utc};
use razkeep::{
    broker::{
        AgentGrantRequest, BrokerError, GithubIssueInput, GITHUB_API_ORIGIN,
        GITHUB_ISSUE_CREATE_ACTION,
    },
    vault::{Vault, VaultEntry},
};
use serde_json::Value;
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn stdio_adapter_handles_a_client_transcript_without_echoing_secrets() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_razkeep-agent"))
        .env_clear()
        .env("RAZKEEP_CLIENT_TOKEN", "synthetic-client-token-canary")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let transcript = concat!(
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"synthetic-client\",\"version\":\"1\"}}}\n",
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"vault.get_secret\",\"arguments\":{\"key\":\"synthetic-api-key-canary\"}}}\n",
        "{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"razkeep.github.create_issue\",\"arguments\":{}}}\n",
        "{invalid-synthetic-api-key-canary\n",
    );
    child
        .stdin
        .take()
        .unwrap()
        .write_all(transcript.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains("synthetic-client-token-canary"));
    assert!(!stdout.contains("synthetic-api-key-canary"));
    let replies: Vec<Value> = stdout
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), 5);
    assert_eq!(replies[0]["id"], 1);
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "razkeep-agent");
    assert_eq!(replies[1]["id"], 2);
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "razkeep.github.create_issue");
    assert_eq!(replies[2]["id"], 3);
    assert!(replies[2].get("error").is_some());
    assert_eq!(replies[3]["id"], 4);
    assert!(replies[3].get("error").is_some());
    assert!(replies[4]["id"].is_null());
    assert_eq!(replies[4]["error"]["code"], -32700);
}

#[test]
fn saved_permissions_enforce_client_credential_action_and_lifecycle_boundaries() {
    let mut vault = Vault::new();
    let mut github = VaultEntry::new("GitHub", "", "", "synthetic-api-key-canary");
    github.kind = "API key".into();
    let github_id = github.id.clone();
    vault.add_entry(github);
    let google = VaultEntry::new("Google", "", "", "synthetic-password-canary");
    let google_id = google.id.clone();
    vault.add_entry(google);
    let (registered, token) = vault.enroll_agent_client("local client").unwrap();
    let client = vault.authenticate_agent_client(&token).unwrap();
    let (_, remote_token) = vault.enroll_agent_client("remote client").unwrap();
    let now = Utc::now();
    vault
        .create_agent_grant(AgentGrantRequest {
            client: client.clone(),
            credential_id: github_id.clone(),
            destination: GITHUB_API_ORIGIN.into(),
            repository: "acme/widget".into(),
            actions: vec![GITHUB_ISSUE_CREATE_ACTION.into()],
            expires_at: Some(now + Duration::minutes(1)),
            max_uses: Some(2),
        })
        .unwrap();
    let issue = || GithubIssueInput {
        repository: "acme/widget".into(),
        title: "Synthetic issue".into(),
        body: String::new(),
    };
    assert_eq!(
        vault.prepare_github_issue_for_client(&token, &github_id, issue(), now),
        Err(BrokerError::Disabled)
    );
    vault.settings.agent_use_enabled = true;
    for (token, credential, input) in [
        (remote_token.as_str(), github_id.as_str(), issue()),
        (token.as_str(), google_id.as_str(), issue()),
        (
            token.as_str(),
            github_id.as_str(),
            GithubIssueInput {
                repository: "acme/private".into(),
                ..issue()
            },
        ),
    ] {
        let error = vault
            .prepare_github_issue_for_client(token, credential, input, now)
            .unwrap_err();
        assert_eq!(error, BrokerError::GrantNotFound);
        assert!(!error.to_string().contains("canary"));
    }
    assert_eq!(
        vault.authorize_agent_use(
            &client,
            &github_id,
            GITHUB_API_ORIGIN,
            "acme/widget",
            "issues.delete",
            now,
        ),
        Err(BrokerError::GrantNotFound)
    );
    for _ in 0..2 {
        vault
            .authorize_agent_use(
                &client,
                &github_id,
                GITHUB_API_ORIGIN,
                "acme/widget",
                GITHUB_ISSUE_CREATE_ACTION,
                now,
            )
            .unwrap();
        vault.suspend_agent_use();
        assert_eq!(
            vault.prepare_github_issue_for_client(&token, &github_id, issue(), now),
            Err(BrokerError::Disabled)
        );
        vault.settings.agent_use_enabled = true;
    }
    assert_eq!(
        vault.prepare_github_issue_for_client(&token, &github_id, issue(), now),
        Err(BrokerError::LimitReached)
    );
    assert_eq!(
        vault.prepare_github_issue_for_client(
            &token,
            &github_id,
            issue(),
            now + Duration::minutes(2)
        ),
        Err(BrokerError::Expired)
    );
    let grant_id = vault.agent_grants.last().unwrap().id.clone();
    assert!(vault.revoke_agent_grant(&grant_id));
    assert_eq!(
        vault.prepare_github_issue_for_client(&token, &github_id, issue(), now),
        Err(BrokerError::Revoked)
    );
    assert!(vault.revoke_agent_client(&registered.id));
    assert_eq!(
        vault.prepare_github_issue_for_client(&token, &github_id, issue(), now),
        Err(BrokerError::Unauthenticated)
    );
}
