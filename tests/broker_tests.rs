use chrono::{Duration, Utc};
use rusty_vault::{
    broker::{AgentGrantRequest, BrokerError},
    vault::Vault,
};

#[test]
fn agent_enrollment_uses_one_time_token_and_rejects_invalid_credentials() {
    let mut vault = Vault::new();
    let (client, token) = vault.enroll_agent_client("Local agent").unwrap();
    assert!(vault.authenticate_agent_client(&token).is_ok());
    assert_eq!(
        vault.authenticate_agent_client("razkeep_bad.invalid"),
        Err(BrokerError::Unauthenticated)
    );
    assert_eq!(
        vault.authenticate_agent_client(&format!("razkeep_{}.{}", client.id, "0".repeat(64))),
        Err(BrokerError::Unauthenticated)
    );
    assert!(!format!("{client:?}").contains(token.as_str()));
    assert!(vault.revoke_agent_client(&client.id));
    assert_eq!(
        vault.authenticate_agent_client(&token),
        Err(BrokerError::Unauthenticated)
    );
}

#[test]
fn grants_are_disabled_until_enabled_and_are_scoped() {
    let mut vault = Vault::new();
    let mut key = rusty_vault::vault::VaultEntry::new("Example", "", "", "test-key");
    key.kind = "API key".into();
    let credential_id = key.id.clone();
    vault.add_entry(key);
    let (registered, token) = vault.enroll_agent_client("test client").unwrap();
    let client = vault.authenticate_agent_client(&token).unwrap();
    let grant = vault
        .create_agent_grant(AgentGrantRequest {
            client: client.clone(),
            credential_id: credential_id.clone(),
            destination: "https://api.example.com".into(),
            repository: "acme/widget".into(),
            actions: vec!["issues.create".into()],
            expires_at: Some(Utc::now() + Duration::hours(1)),
            max_uses: Some(2),
        })
        .unwrap();

    assert_eq!(
        vault.authorize_agent_use(
            &client,
            &credential_id,
            "https://api.example.com",
            "acme/widget",
            "issues.create",
            Utc::now()
        ),
        Err(BrokerError::Disabled)
    );

    vault.settings.agent_use_enabled = true;
    let (_, other_token) = vault.enroll_agent_client("other client").unwrap();
    let other_client = vault.authenticate_agent_client(&other_token).unwrap();
    assert!(vault
        .authorize_agent_use(
            &client,
            &credential_id,
            "https://api.example.com",
            "acme/widget",
            "issues.create",
            Utc::now()
        )
        .is_ok());
    assert_eq!(
        vault.authorize_agent_use(
            &other_client,
            &credential_id,
            "https://api.example.com",
            "other/repo",
            "issues.create",
            Utc::now()
        ),
        Err(BrokerError::GrantNotFound)
    );
    assert_eq!(
        vault.authorize_agent_use(
            &client,
            &credential_id,
            "https://api.example.com",
            "other/repo",
            "issues.create",
            Utc::now()
        ),
        Err(BrokerError::GrantNotFound)
    );
    assert_eq!(
        vault.authorize_agent_use(
            &client,
            &credential_id,
            "https://other.example.com",
            "acme/widget",
            "issues.create",
            Utc::now()
        ),
        Err(BrokerError::GrantNotFound)
    );
    assert!(vault.revoke_agent_grant(&grant.id));
    assert_eq!(
        vault.authorize_agent_use(
            &client,
            &credential_id,
            "https://api.example.com",
            "acme/widget",
            "issues.create",
            Utc::now()
        ),
        Err(BrokerError::Revoked)
    );
    assert!(vault.revoke_agent_client(&registered.id));
    assert_eq!(
        vault.authorize_agent_use(
            &client,
            &credential_id,
            "https://api.example.com",
            "acme/widget",
            "issues.create",
            Utc::now()
        ),
        Err(BrokerError::Unauthenticated)
    );
    assert_eq!(
        vault.authenticate_agent_client(&token),
        Err(BrokerError::Unauthenticated)
    );
}

#[test]
fn grants_reject_expiry_exhaustion_and_non_public_destinations() {
    let mut vault = Vault::new();
    let mut key = rusty_vault::vault::VaultEntry::new("Example", "", "", "test-key");
    key.kind = "API key".into();
    let credential_id = key.id.clone();
    vault.add_entry(key);
    let (_, token) = vault.enroll_agent_client("test client").unwrap();
    let client = vault.authenticate_agent_client(&token).unwrap();
    vault.settings.agent_use_enabled = true;
    let now = Utc::now();
    let expired = vault
        .create_agent_grant(AgentGrantRequest {
            client: client.clone(),
            credential_id: credential_id.clone(),
            destination: "https://api.example.com".into(),
            repository: "acme/widget".into(),
            actions: vec!["issues.create".into()],
            expires_at: Some(now + Duration::seconds(1)),
            max_uses: None,
        })
        .unwrap();
    assert_eq!(
        vault.authorize_agent_use(
            &client,
            &credential_id,
            "https://api.example.com",
            "acme/widget",
            "issues.create",
            now + Duration::seconds(2)
        ),
        Err(BrokerError::Expired)
    );
    vault.revoke_agent_grant(&expired.id);

    let limited = vault
        .create_agent_grant(AgentGrantRequest {
            client: client.clone(),
            credential_id: credential_id.clone(),
            destination: "https://api.example.com".into(),
            repository: "acme/widget".into(),
            actions: vec!["issues.create".into()],
            expires_at: None,
            max_uses: Some(1),
        })
        .unwrap();
    assert!(vault
        .authorize_agent_use(
            &client,
            &credential_id,
            "https://api.example.com",
            "acme/widget",
            "issues.create",
            now
        )
        .is_ok());
    assert_eq!(
        vault.authorize_agent_use(
            &client,
            &credential_id,
            "https://api.example.com",
            "acme/widget",
            "issues.create",
            now
        ),
        Err(BrokerError::LimitReached)
    );
    assert!(vault.revoke_agent_grant(&limited.id));

    for destination in [
        "http://api.example.com",
        "https://localhost",
        "https://127.0.0.1",
        "https://api.example.com/private",
        "https://user:pass@api.example.com",
    ] {
        assert_eq!(
            vault.create_agent_grant(AgentGrantRequest {
                client: client.clone(),
                credential_id: credential_id.clone(),
                destination: destination.into(),
                repository: "acme/widget".into(),
                actions: vec!["issues.create".into()],
                expires_at: None,
                max_uses: None,
            }),
            Err(BrokerError::InvalidDestination),
            "accepted {destination}"
        );
    }
}
