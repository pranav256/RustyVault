use chrono::{DateTime, Utc};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

pub const GITHUB_API_ORIGIN: &str = "https://api.github.com";
pub const GITHUB_ISSUE_CREATE_ACTION: &str = "issues.create";
pub const GITHUB_OUTCOME_UNKNOWN: &str =
    "The GitHub issue outcome is unknown. Check the repository before retrying.";
const GITHUB_OPERATION_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GithubIssueInput {
    pub repository: String,
    pub title: String,
    #[serde(default)]
    pub body: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct GithubIssueResult {
    pub number: u64,
    pub url: String,
}

#[derive(PartialEq, Eq)]
pub struct PreparedGithubIssue {
    pub(crate) endpoint: String,
    pub(crate) authorization: Zeroizing<String>,
    pub(crate) title: String,
    pub(crate) body: String,
}

impl std::fmt::Debug for PreparedGithubIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedGithubIssue")
            .finish_non_exhaustive()
    }
}

impl PreparedGithubIssue {
    pub fn execute(self) -> Result<GithubIssueResult, BrokerError> {
        execute_github_issue(self)
    }
}

#[derive(Deserialize)]
struct GithubIssueResponse {
    number: u64,
    html_url: String,
}

pub(crate) fn execute_github_issue(
    prepared: PreparedGithubIssue,
) -> Result<GithubIssueResult, BrokerError> {
    run_with_deadline(GITHUB_OPERATION_TIMEOUT, send_github_issue(prepared))
}

fn run_with_deadline(
    budget: Duration,
    operation: impl Future<Output = Result<GithubIssueResult, BrokerError>>,
) -> Result<GithubIssueResult, BrokerError> {
    static RUNTIME: OnceLock<std::io::Result<tokio::runtime::Runtime>> = OnceLock::new();
    let deadline = Instant::now() + budget;
    let runtime = RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .max_blocking_threads(2)
                .enable_all()
                .build()
        })
        .as_ref()
        .map_err(|_| BrokerError::Transport)?;
    runtime.block_on(async {
        tokio::time::timeout(
            deadline.saturating_duration_since(Instant::now()),
            operation,
        )
        .await
        .unwrap_or(Err(BrokerError::OutcomeUnknown))
    })
}

async fn send_github_issue(
    prepared: PreparedGithubIssue,
) -> Result<GithubIssueResult, BrokerError> {
    let repository = prepared
        .endpoint
        .strip_prefix("https://api.github.com/repos/")
        .and_then(|path| path.strip_suffix("/issues"))
        .filter(|repository| {
            repository.split('/').count() == 2
                && repository.split('/').all(|part| {
                    !part.is_empty()
                        && part != "."
                        && part != ".."
                        && part.bytes().all(|byte| {
                            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
                        })
                })
        })
        .ok_or(BrokerError::InvalidOperation)?;
    let address = tokio::net::lookup_host(("api.github.com", 443))
        .await
        .map_err(|_| BrokerError::Transport)?
        .find(|address| is_public_address(address.ip()))
        .ok_or(BrokerError::PrivateDestination)?;
    let client = reqwest::Client::builder()
        .use_rustls_tls()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(GITHUB_OPERATION_TIMEOUT)
        .resolve("api.github.com", SocketAddr::new(address.ip(), 443))
        .build()
        .map_err(|_| BrokerError::Transport)?;
    let mut response = client
        .post(&prepared.endpoint)
        .bearer_auth(&*prepared.authorization)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header(reqwest::header::USER_AGENT, "Razkeep")
        .json(&serde_json::json!({
            "title": prepared.title,
            "body": prepared.body,
        }))
        .send()
        .await
        .map_err(|_| BrokerError::OutcomeUnknown)?;
    if response.status().is_server_error() {
        return Err(BrokerError::OutcomeUnknown);
    }
    if !response.status().is_success() {
        return Err(BrokerError::UpstreamRejected);
    }
    if response
        .content_length()
        .is_some_and(|length| length > 65_536)
    {
        return Err(BrokerError::InvalidResponse);
    }
    let mut body = Zeroizing::new(Vec::new());
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| BrokerError::InvalidResponse)?
    {
        if body.len() + chunk.len() > 65_536 {
            return Err(BrokerError::InvalidResponse);
        }
        body.extend_from_slice(&chunk);
    }
    parse_github_issue_response(&body, repository)
}

fn parse_github_issue_response(
    body: &[u8],
    repository: &str,
) -> Result<GithubIssueResult, BrokerError> {
    let result: GithubIssueResponse =
        serde_json::from_slice(body).map_err(|_| BrokerError::InvalidResponse)?;
    let url = format!("https://github.com/{repository}/issues/{}", result.number);
    if result.number == 0 || !result.html_url.eq_ignore_ascii_case(&url) {
        return Err(BrokerError::InvalidResponse);
    }
    Ok(GithubIssueResult {
        number: result.number,
        url,
    })
}

fn is_public_address(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            let [a, b, c, _] = address.octets();
            !(a == 0
                || a == 10
                || (a == 100 && (64..=127).contains(&b))
                || a == 127
                || (a == 169 && b == 254)
                || (a == 172 && (16..=31).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 192 && b == 0 && c == 2)
                || (a == 192 && b == 88 && c == 99)
                || (a == 192 && b == 168)
                || (a == 198 && (b == 18 || b == 19))
                || (a == 198 && b == 51 && c == 100)
                || (a == 203 && b == 0 && c == 113)
                || a >= 224)
        }
        IpAddr::V6(address) => {
            let segments = address.segments();
            let mapped = segments[..5] == [0, 0, 0, 0, 0] && segments[5] == 0xffff;
            let mapped_public = !mapped
                || is_public_address(IpAddr::V4(std::net::Ipv4Addr::new(
                    (segments[6] >> 8) as u8,
                    segments[6] as u8,
                    (segments[7] >> 8) as u8,
                    segments[7] as u8,
                )));
            mapped_public
                && !address.is_loopback()
                && !address.is_unspecified()
                && !address.is_multicast()
                && !address.is_unique_local()
                && !address.is_unicast_link_local()
                && !(segments[0] == 0x2001 && segments[1] == 0x0db8)
                && !(segments[0] == 0x2001 && segments[1] <= 0x01ff)
                && segments[0] != 0x2002
        }
    }
}

#[cfg(test)]
mod connector_validation_tests {
    use super::*;

    #[test]
    fn connector_only_accepts_canonical_github_issue_urls() {
        for url in [
            "https://github.com/acme/widget/issues/42",
            "https://github.com/acme/widget/issues/42?token=secret",
            "http://github.com/acme/widget/issues/42",
            "https://attacker.test/acme/widget/issues/42",
            "https://github.com/acme/widget/issues/not-a-number",
            "https://github.com/acme/widget/issues/43",
            "https://github.com/canary-key/widget/issues/42",
            "https://github.com/acme/canary-key/issues/42",
            "https://github.com:444/acme/widget/issues/42",
        ] {
            let body = serde_json::to_vec(&serde_json::json!({
                "number": 42, "html_url": url, "token": "canary-key"
            }))
            .unwrap();
            let result = parse_github_issue_response(&body, "acme/widget");
            assert_eq!(
                result.is_ok(),
                url == "https://github.com/acme/widget/issues/42",
                "{url}"
            );
            let output = match result {
                Ok(result) => serde_json::to_string(&result).unwrap(),
                Err(error) => error.to_string(),
            };
            assert!(!output.contains("canary-key"));
        }
    }

    #[test]
    fn prepared_issue_debug_does_not_expose_secret_or_request_data() {
        let prepared = PreparedGithubIssue {
            endpoint: "canary-endpoint".into(),
            authorization: Zeroizing::new("canary-key".into()),
            title: "canary-title".into(),
            body: "canary-body".into(),
        };
        assert!(!format!("{prepared:?}").contains("canary"));
    }

    #[test]
    fn total_deadline_cancels_pending_transport_without_later_dispatch() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let dispatched = AtomicBool::new(false);
        let started = Instant::now();
        let result = run_with_deadline(Duration::from_millis(20), async {
            tokio::time::sleep(Duration::from_millis(60)).await;
            dispatched.store(true, Ordering::SeqCst);
            Err(BrokerError::Transport)
        });
        assert_eq!(result, Err(BrokerError::OutcomeUnknown));
        assert!(started.elapsed() < Duration::from_secs(2));
        let _ = run_with_deadline(Duration::from_secs(1), async {
            tokio::time::sleep(Duration::from_millis(80)).await;
            Err(BrokerError::Transport)
        });
        assert!(!dispatched.load(Ordering::SeqCst));
        assert_eq!(
            BrokerError::OutcomeUnknown.to_string(),
            GITHUB_OUTCOME_UNKNOWN
        );
    }

    #[test]
    fn connector_rejects_private_and_non_routable_addresses() {
        for address in [
            "127.0.0.1",
            "10.0.0.8",
            "172.16.0.1",
            "100.64.0.1",
            "192.168.1.2",
            "192.0.2.8",
            "198.18.0.1",
            "203.0.113.8",
            "169.254.169.254",
            "240.0.0.1",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:192.168.1.2",
            "2001:db8::1",
        ] {
            assert!(!is_public_address(address.parse().unwrap()), "{address}");
        }
        assert!(is_public_address("8.8.8.8".parse().unwrap()));
        assert!(is_public_address("2606:4700:4700::1111".parse().unwrap()));
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct AgentClient {
    pub id: String,
    pub name: String,
    pub token_salt: [u8; 16],
    pub token_verifier: [u8; 32],
    pub revoked: bool,
}

impl std::fmt::Debug for AgentClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AgentClient")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("revoked", &self.revoked)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthenticatedClient {
    pub(crate) id: String,
}

impl AuthenticatedClient {
    pub fn id(&self) -> &str {
        &self.id
    }
}

pub(crate) fn enroll_client(name: &str) -> Result<(AgentClient, Zeroizing<String>), BrokerError> {
    let name = name.trim();
    if name.is_empty() || name.len() > 128 {
        return Err(BrokerError::InvalidGrant);
    }
    let mut id_bytes = [0u8; 16];
    let mut token_bytes = Zeroizing::new([0u8; 32]);
    let mut token_salt = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut id_bytes);
    rand::rngs::OsRng.fill_bytes(&mut *token_bytes);
    rand::rngs::OsRng.fill_bytes(&mut token_salt);
    let id = encode_hex(&id_bytes);
    let token_secret = Zeroizing::new(encode_hex(&*token_bytes));
    let token = Zeroizing::new(format!("razkeep_{id}.{}", token_secret.as_str()));
    let token_verifier = crate::crypto::derive_key(&token_secret, &token_salt)
        .map_err(|_| BrokerError::InvalidGrant)?
        .as_bytes()
        .to_owned();
    Ok((
        AgentClient {
            id,
            name: name.to_owned(),
            token_salt,
            token_verifier,
            revoked: false,
        },
        token,
    ))
}

pub(crate) fn authenticate_client(
    clients: &[AgentClient],
    token: &str,
) -> Result<AuthenticatedClient, BrokerError> {
    let (id, secret) = token
        .strip_prefix("razkeep_")
        .and_then(|value| value.split_once('.'))
        .ok_or(BrokerError::Unauthenticated)?;
    let client = clients
        .iter()
        .find(|client| client.id == id && !client.revoked)
        .ok_or(BrokerError::Unauthenticated)?;
    let verifier = crate::crypto::derive_key(secret, &client.token_salt)
        .map_err(|_| BrokerError::Unauthenticated)?;
    if !bool::from(verifier.as_bytes().ct_eq(&client.token_verifier)) {
        return Err(BrokerError::Unauthenticated);
    }
    Ok(AuthenticatedClient { id: id.to_owned() })
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct AgentGrant {
    pub id: String,
    pub client_id: String,
    pub credential_id: String,
    pub destination: String,
    #[serde(default)]
    pub repository: String,
    pub actions: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub remaining_uses: Option<u64>,
    pub revoked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentGrantRequest {
    pub client: AuthenticatedClient,
    pub credential_id: String,
    pub destination: String,
    pub repository: String,
    pub actions: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub max_uses: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrokerError {
    Unauthenticated,
    Disabled,
    GrantNotFound,
    Revoked,
    Expired,
    LimitReached,
    InvalidGrant,
    InvalidDestination,
    CredentialNotFound,
    InvalidOperation,
    PrivateDestination,
    Transport,
    OutcomeUnknown,
    UpstreamRejected,
    InvalidResponse,
}

impl std::fmt::Display for BrokerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unauthenticated => "Agent client authentication failed",
            Self::Disabled => "Agent credential use is disabled",
            Self::GrantNotFound => "No matching credential grant exists",
            Self::Revoked => "Credential grant was revoked",
            Self::Expired => "Credential grant has expired",
            Self::LimitReached => "Credential grant use limit reached",
            Self::InvalidGrant => "Credential grant is invalid",
            Self::InvalidDestination => "Destination must be an exact public HTTPS origin",
            Self::CredentialNotFound => "Credential is unavailable",
            Self::InvalidOperation => "Operation input is invalid",
            Self::PrivateDestination => "The service resolved to a private destination",
            Self::Transport => "The service could not be reached",
            Self::OutcomeUnknown => GITHUB_OUTCOME_UNKNOWN,
            Self::UpstreamRejected => "The service rejected the operation",
            Self::InvalidResponse => "The service returned an unsupported response. The GitHub issue outcome is unknown. Check the repository before retrying.",
        })
    }
}

impl std::error::Error for BrokerError {}

pub(crate) fn normalized_origin(input: &str) -> Result<String, BrokerError> {
    let url = url::Url::parse(input).map_err(|_| BrokerError::InvalidDestination)?;
    let host = url.host_str().ok_or(BrokerError::InvalidDestination)?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port().is_some_and(|port| port != 443)
        || host.eq_ignore_ascii_case("localhost")
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.parse::<std::net::IpAddr>().is_ok()
        || !host.contains('.')
    {
        return Err(BrokerError::InvalidDestination);
    }
    Ok(format!("https://{}", host.to_ascii_lowercase()))
}
