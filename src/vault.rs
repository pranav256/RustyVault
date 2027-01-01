use crate::broker::{
    authenticate_client, enroll_client, normalized_origin, AgentClient, AgentGrant,
    AgentGrantRequest, AuthenticatedClient, BrokerError, GithubIssueInput, PreparedGithubIssue,
    GITHUB_API_ORIGIN, GITHUB_ISSUE_CREATE_ACTION,
};
use crate::crypto::{self, CryptoError, DerivedKey, EncryptedEnvelope, SALT_LEN};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::io::Write;
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};

const VAULT_VERSION: u32 = 4;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Attachment {
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ApiKeyDetails {
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub account: String,
    #[serde(default)]
    pub api_origin: String,
    #[serde(default)]
    pub source_url: String,
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct EntryRevision {
    pub saved_at: DateTime<Utc>,
    pub service: String,
    pub username: String,
    pub email: String,
    pub password: String,
    pub url: String,
    pub notes: String,
    // Keep legacy OTP data when loading and saving existing vaults.
    #[serde(default)]
    pub totp_secret: String,
    #[serde(default)]
    pub fields: Vec<(String, String)>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub api_key: ApiKeyDetails,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

impl std::fmt::Debug for EntryRevision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EntryRevision")
            .field("saved_at", &self.saved_at)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl Drop for EntryRevision {
    fn drop(&mut self) {
        self.password.zeroize();
        self.notes.zeroize();
        self.totp_secret.zeroize();
        self.username.zeroize();
        self.email.zeroize();
        for (_, value) in &mut self.fields {
            value.zeroize();
        }
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct VaultEntry {
    pub id: String,
    pub service: String,
    pub username: String,
    pub email: String,
    pub password: String,
    pub url: String,
    pub notes: String,
    pub category: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub api_key: ApiKeyDetails,
    // Keep legacy OTP data when loading and saving existing vaults.
    #[serde(default)]
    pub totp_secret: String,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub deleted_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub history: Vec<EntryRevision>,
    #[serde(default)]
    pub fields: Vec<(String, String)>,
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

impl std::fmt::Debug for VaultEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultEntry")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl VaultEntry {
    pub fn new(
        service: impl Into<String>,
        username: impl Into<String>,
        email: impl Into<String>,
        password: impl Into<String>,
    ) -> Self {
        let now = Utc::now();
        let id = format!("{:x}", rand::random::<u128>());
        Self {
            id,
            service: service.into(),
            username: username.into(),
            email: email.into(),
            password: password.into(),
            url: String::new(),
            notes: String::new(),
            category: "General".to_string(),
            created_at: now,
            updated_at: now,
            favorite: false,
            tags: Vec::new(),
            kind: "Login".into(),
            api_key: ApiKeyDetails::default(),
            totp_secret: String::new(),
            expires_at: None,
            deleted_at: None,
            history: Vec::new(),
            fields: Vec::new(),
            attachments: Vec::new(),
        }
    }
}

impl VaultEntry {
    pub fn is_login(&self) -> bool {
        self.kind.is_empty() || self.kind == "Login"
    }

    pub fn is_api_key(&self) -> bool {
        self.kind == "API key"
    }

    pub fn username_or_email(&self) -> &str {
        if self.username.is_empty() {
            &self.email
        } else {
            &self.username
        }
    }

    pub fn is_weak(&self) -> bool {
        self.is_login()
            && !self.password.is_empty()
            && u8::from(zxcvbn::zxcvbn(&self.password, &[&self.service, &self.username]).score())
                < 3
    }

    pub fn is_expired(&self) -> bool {
        self.expires_at.is_some_and(|date| date < Utc::now())
    }

    pub fn validate(&self) -> Result<(), VaultError> {
        if self.service.trim().is_empty() {
            return Err(VaultError::InvalidData("Enter a title".into()));
        }
        if !self.is_login() && !self.is_api_key() && self.kind != "Secure note" {
            return Err(VaultError::InvalidData(
                "Choose Password, API key or Secure note".into(),
            ));
        }
        if (self.is_login() || self.is_api_key()) && self.password.is_empty() {
            return Err(VaultError::InvalidData(if self.is_api_key() {
                "Enter an API key".into()
            } else {
                "Enter a password or choose Secure note".into()
            }));
        }
        if self.is_api_key() {
            if !self.api_key.api_origin.is_empty()
                && !url::Url::parse(&self.api_key.api_origin).is_ok_and(|url| {
                    url.scheme() == "https"
                        && url.host_str().is_some()
                        && url.username().is_empty()
                        && url.password().is_none()
                        && url.origin().ascii_serialization() == self.api_key.api_origin
                })
            {
                return Err(VaultError::InvalidData(
                    "API origin must be an HTTPS origin such as https://api.example.com, without a path, query or embedded credentials".into(),
                ));
            }
            for value in [&self.url, &self.api_key.source_url] {
                if !value.is_empty()
                    && !url::Url::parse(value).is_ok_and(|url| {
                        matches!(url.scheme(), "https" | "http")
                            && url.host_str().is_some()
                            && url.username().is_empty()
                            && url.password().is_none()
                    })
                {
                    return Err(VaultError::InvalidData(
                        "Dashboard and source pages must be HTTP or HTTPS URLs without embedded credentials".into(),
                    ));
                }
            }
        }
        if self
            .attachments
            .iter()
            .any(|a| a.bytes.len() > 5 * 1024 * 1024)
        {
            return Err(VaultError::InvalidData(
                "Attachments must be 5 MB or smaller".into(),
            ));
        }
        if !self.url.is_empty()
            && !self.url.starts_with("https://")
            && !self.url.starts_with("http://")
            && !valid_android_facet_uri(&self.url)
        {
            return Err(VaultError::InvalidData(
                "Website must use https:// or http://, or be a valid Android app identifier".into(),
            ));
        }
        Ok(())
    }
}

// Android facets are stored metadata, never website-opening or browser-fill targets.
fn valid_android_facet_uri(value: &str) -> bool {
    let Some(facet) = value.strip_prefix("android://") else {
        return false;
    };
    let facet = facet.strip_suffix('/').unwrap_or(facet);
    let Some((hash, package)) = facet.split_once('@') else {
        return false;
    };

    // Chromium uses URL-safe base64, optionally padded, for the certificate hash.
    let data = hash.trim_end_matches('=');
    let padding = hash.len() - data.len();
    if data.is_empty()
        || padding > 2
        || (padding != 0 && hash.len() % 4 != 0)
        || !data
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return false;
    }
    let last = data.as_bytes().last().unwrap();
    let valid_padding_bits = match data.len() % 4 {
        0 => true,
        2 => b"AQgw".contains(last),
        3 => b"AEIMQUYcgkosw048".contains(last),
        _ => false,
    };
    valid_padding_bits
        && package.contains('.')
        && package.split('.').all(|segment| {
            let mut bytes = segment.bytes();
            bytes.next().is_some_and(|byte| byte.is_ascii_alphabetic())
                && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

impl Drop for VaultEntry {
    fn drop(&mut self) {
        self.password.zeroize();
        self.totp_secret.zeroize();
        self.notes.zeroize();
        self.username.zeroize();
        self.email.zeroize();
        for (_, value) in &mut self.fields {
            value.zeroize();
        }
        for attachment in &mut self.attachments {
            attachment.bytes.zeroize();
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct VaultSettings {
    pub lock_seconds: u64,
    pub clipboard_seconds: u64,
    pub lock_on_focus_loss: bool,
    #[serde(default)]
    pub browser_enabled: bool,
    #[serde(default)]
    pub agent_service_enabled: bool,
    #[serde(default)]
    pub agent_use_enabled: bool,
}

impl Default for VaultSettings {
    fn default() -> Self {
        Self {
            lock_seconds: 300,
            clipboard_seconds: 30,
            lock_on_focus_loss: false,
            browser_enabled: false,
            agent_service_enabled: false,
            agent_use_enabled: false,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct VaultData {
    pub version: u32,
    pub entries: Vec<VaultEntry>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub settings: VaultSettings,
    #[serde(default)]
    pub agent_grants: Vec<AgentGrant>,
    #[serde(default)]
    pub agent_clients: Vec<AgentClient>,
}

#[derive(Clone)]
pub struct Vault {
    pub salt: [u8; SALT_LEN],
    pub entries: Vec<VaultEntry>,
    pub groups: Vec<String>,
    pub settings: VaultSettings,
    pub agent_grants: Vec<AgentGrant>,
    pub agent_clients: Vec<AgentClient>,
}

#[derive(Debug)]
pub enum VaultError {
    Crypto(CryptoError),
    Io(io::Error),
    Serialization(serde_json::Error),
    InvalidSalt,
    InvalidData(String),
    Csv(csv::Error),
}

impl From<CryptoError> for VaultError {
    fn from(e: CryptoError) -> Self {
        VaultError::Crypto(e)
    }
}

impl From<io::Error> for VaultError {
    fn from(e: io::Error) -> Self {
        VaultError::Io(e)
    }
}

impl From<serde_json::Error> for VaultError {
    fn from(e: serde_json::Error) -> Self {
        VaultError::Serialization(e)
    }
}

impl From<csv::Error> for VaultError {
    fn from(e: csv::Error) -> Self {
        Self::Csv(e)
    }
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::Crypto(e) => write!(f, "Crypto error: {}", e),
            VaultError::Io(e) => write!(f, "I/O error: {}", e),
            VaultError::Serialization(e) => write!(f, "Serialization error: {}", e),
            VaultError::InvalidSalt => write!(f, "Corrupted salt in vault file"),
            VaultError::InvalidData(message) => write!(f, "{}", message),
            VaultError::Csv(e) => write!(f, "CSV error: {}", e),
        }
    }
}

impl std::error::Error for VaultError {}

impl Vault {
    /// Create a new empty vault with a fresh random salt
    pub fn new() -> Self {
        Self {
            salt: crypto::generate_salt(),
            entries: Vec::new(),
            groups: vec!["Personal".into(), "Work".into()],
            settings: VaultSettings::default(),
            agent_grants: Vec::new(),
            agent_clients: Vec::new(),
        }
    }

    /// Add a new entry to the vault
    pub fn add_entry(&mut self, entry: VaultEntry) {
        self.entries.push(entry);
    }

    pub fn create_agent_grant(
        &mut self,
        request: AgentGrantRequest,
    ) -> Result<AgentGrant, BrokerError> {
        let destination = normalized_origin(&request.destination)?;
        let repository = request.repository.trim();
        let actions = request.actions;
        if !self
            .agent_clients
            .iter()
            .any(|registered| registered.id == request.client.id && !registered.revoked)
            || !self.entries.iter().any(|entry| {
                entry.id == request.credential_id
                    && entry.is_api_key()
                    && entry.deleted_at.is_none()
            })
            || repository.is_empty()
            || repository.len() > 256
            || repository.split('/').count() != 2
            || repository.split('/').any(|part| {
                part.is_empty()
                    || part == "."
                    || part == ".."
                    || !part.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
                    })
            })
            || actions.is_empty()
            || actions.len() > 32
            || actions.iter().any(|action| {
                action.is_empty()
                    || action.len() > 128
                    || !action.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
                    })
            })
            || actions
                .iter()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != actions.len()
            || request
                .expires_at
                .is_some_and(|expiry| expiry <= Utc::now())
            || request.max_uses == Some(0)
        {
            return Err(BrokerError::InvalidGrant);
        }
        let grant = AgentGrant {
            id: format!("{:x}", rand::random::<u128>()),
            client_id: request.client.id,
            credential_id: request.credential_id,
            destination,
            repository: repository.to_owned(),
            actions,
            expires_at: request.expires_at,
            remaining_uses: request.max_uses,
            revoked: false,
        };
        self.agent_grants.push(grant.clone());
        Ok(grant)
    }

    pub fn enroll_agent_client(
        &mut self,
        name: &str,
    ) -> Result<(AgentClient, zeroize::Zeroizing<String>), BrokerError> {
        let (client, token) = enroll_client(name)?;
        self.agent_clients.push(client.clone());
        Ok((client, token))
    }

    pub fn authenticate_agent_client(
        &self,
        token: &str,
    ) -> Result<AuthenticatedClient, BrokerError> {
        authenticate_client(&self.agent_clients, token)
    }

    pub fn select_agent_client_for_owner(
        &self,
        client_id: &str,
    ) -> Result<AuthenticatedClient, BrokerError> {
        if self
            .agent_clients
            .iter()
            .any(|client| client.id == client_id && !client.revoked)
        {
            Ok(AuthenticatedClient {
                id: client_id.to_owned(),
            })
        } else {
            Err(BrokerError::Unauthenticated)
        }
    }

    pub fn revoke_agent_client(&mut self, client_id: &str) -> bool {
        let Some(client) = self
            .agent_clients
            .iter_mut()
            .find(|client| client.id == client_id && !client.revoked)
        else {
            return false;
        };
        client.revoked = true;
        for grant in self
            .agent_grants
            .iter_mut()
            .filter(|grant| grant.client_id == client_id)
        {
            grant.revoked = true;
        }
        true
    }

    pub fn revoke_agent_grant(&mut self, grant_id: &str) -> bool {
        if let Some(grant) = self
            .agent_grants
            .iter_mut()
            .find(|grant| grant.id == grant_id)
        {
            grant.revoked = true;
            true
        } else {
            false
        }
    }

    pub fn suspend_agent_use(&mut self) {
        self.settings.agent_use_enabled = false;
    }

    pub fn authorize_agent_use(
        &mut self,
        client: &AuthenticatedClient,
        credential_id: &str,
        destination: &str,
        repository: &str,
        action: &str,
        now: DateTime<Utc>,
    ) -> Result<(), BrokerError> {
        if !self.settings.agent_use_enabled {
            return Err(BrokerError::Disabled);
        }
        let destination = normalized_origin(destination)?;
        if !self
            .agent_clients
            .iter()
            .any(|registered| registered.id == client.id && !registered.revoked)
        {
            return Err(BrokerError::Unauthenticated);
        }
        let grant = self
            .agent_grants
            .iter_mut()
            .rev()
            .find(|grant| {
                grant.client_id == client.id
                    && grant.credential_id == credential_id
                    && grant.destination == destination
                    && grant.repository == repository
                    && grant.actions.iter().any(|allowed| allowed == action)
            })
            .ok_or(BrokerError::GrantNotFound)?;
        if grant.revoked {
            return Err(BrokerError::Revoked);
        }
        if grant.expires_at.is_some_and(|expiry| expiry <= now) {
            return Err(BrokerError::Expired);
        }
        if grant.remaining_uses == Some(0) {
            return Err(BrokerError::LimitReached);
        }
        if !self.entries.iter().any(|entry| {
            entry.id == credential_id && entry.is_api_key() && entry.deleted_at.is_none()
        }) {
            return Err(BrokerError::CredentialNotFound);
        }
        if let Some(remaining) = &mut grant.remaining_uses {
            *remaining -= 1;
        }
        Ok(())
    }

    fn prepare_github_issue(
        &mut self,
        client: &AuthenticatedClient,
        credential_id: &str,
        input: GithubIssueInput,
        now: DateTime<Utc>,
    ) -> Result<PreparedGithubIssue, BrokerError> {
        if input.repository.trim() != input.repository
            || input.repository.split('/').count() != 2
            || input.title.is_empty()
            || input.title.len() > 256
            || input.body.len() > 65_536
            || input
                .title
                .chars()
                .chain(input.body.chars())
                .any(|character| character == '\0')
        {
            return Err(BrokerError::InvalidOperation);
        }
        self.authorize_agent_use(
            client,
            credential_id,
            GITHUB_API_ORIGIN,
            &input.repository,
            GITHUB_ISSUE_CREATE_ACTION,
            now,
        )?;
        let credential = self
            .entries
            .iter()
            .find(|entry| {
                entry.id == credential_id && entry.is_api_key() && entry.deleted_at.is_none()
            })
            .ok_or(BrokerError::CredentialNotFound)?;
        if credential.password.is_empty() {
            return Err(BrokerError::CredentialNotFound);
        }
        Ok(PreparedGithubIssue {
            endpoint: format!("{GITHUB_API_ORIGIN}/repos/{}/issues", input.repository),
            authorization: Zeroizing::new(credential.password.clone()),
            title: input.title,
            body: input.body,
        })
    }

    /// Persist the updated vault before executing the returned operation.
    pub fn prepare_github_issue_for_client(
        &mut self,
        client_token: &str,
        credential_id: &str,
        input: GithubIssueInput,
        now: DateTime<Utc>,
    ) -> Result<PreparedGithubIssue, BrokerError> {
        let client = self.authenticate_agent_client(client_token)?;
        self.prepare_github_issue(&client, credential_id, input, now)
    }

    /// Remove an entry by ID
    pub fn remove_entry(&mut self, id: &str) -> bool {
        let initial_len = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() < initial_len
    }

    /// Update an existing entry
    // shortcut: history excludes attachments and organization, add full snapshots if versioning them becomes necessary.
    pub fn update_entry(&mut self, updated: VaultEntry) -> bool {
        if let Some(existing) = self.entries.iter_mut().find(|e| e.id == updated.id) {
            let revision = EntryRevision {
                saved_at: existing.updated_at,
                service: existing.service.clone(),
                username: existing.username.clone(),
                email: existing.email.clone(),
                password: existing.password.clone(),
                url: existing.url.clone(),
                notes: existing.notes.clone(),
                totp_secret: existing.totp_secret.clone(),
                fields: existing.fields.clone(),
                kind: Some(existing.kind.clone()),
                api_key: existing.api_key.clone(),
                expires_at: existing.expires_at,
            };
            let mut updated = updated;
            updated.history = existing.history.clone();
            updated.history.push(revision);
            if updated.history.len() > 20 {
                updated.history.remove(0);
            }
            *existing = updated;
            existing.updated_at = Utc::now();
            true
        } else {
            false
        }
    }

    /// Search entries case-insensitively by service, username, email, or notes
    pub fn search(&self, query: &str) -> Vec<&VaultEntry> {
        if query.trim().is_empty() {
            return self.entries.iter().collect();
        }

        let q = query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|e| {
                e.service.to_lowercase().contains(&q)
                    || e.username.to_lowercase().contains(&q)
                    || e.email.to_lowercase().contains(&q)
                    || e.notes.to_lowercase().contains(&q)
                    || e.url.to_lowercase().contains(&q)
                    || e.category.to_lowercase().contains(&q)
                    || e.tags.iter().any(|tag| tag.to_lowercase().contains(&q))
                    || e.kind.to_lowercase().contains(&q)
                    || (e.is_api_key()
                        && [
                            &e.api_key.provider,
                            &e.api_key.account,
                            &e.api_key.api_origin,
                            &e.api_key.source_url,
                        ]
                        .iter()
                        .any(|value| value.to_lowercase().contains(&q)))
            })
            .collect()
    }

    /// Save the vault to an encrypted file using atomic write (tempfile -> rename)
    pub fn save_to_file(&self, path: &Path, key: &DerivedKey) -> Result<(), VaultError> {
        let vault_data = VaultData {
            version: VAULT_VERSION,
            entries: self.entries.clone(),
            groups: self.groups.clone(),
            settings: self.settings.clone(),
            agent_grants: self.agent_grants.clone(),
            agent_clients: self.agent_clients.clone(),
        };

        let json_bytes = Zeroizing::new(serde_json::to_vec(&vault_data)?);
        let mut envelope = crypto::encrypt(key, &json_bytes)?;
        envelope.salt = self.salt.to_vec();

        let encoded = serde_json::to_vec_pretty(&envelope)?;
        if encoded.len() > 64 * 1024 * 1024 {
            return Err(VaultError::InvalidData(
                "Vault would exceed the 64 MB limit. Remove attachments before saving.".into(),
            ));
        }

        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(&encoded)?;
        temp.as_file().sync_all()?;
        if path.exists() {
            fs::copy(path, path.with_extension("enc.bak"))?;
        }
        temp.persist(path).map_err(|e| VaultError::Io(e.error))?;

        Ok(())
    }

    /// Load and decrypt the vault from disk
    pub fn load_from_file(path: &Path, password: &str) -> Result<(Self, DerivedKey), VaultError> {
        if fs::metadata(path)?.len() > 64 * 1024 * 1024 {
            return Err(VaultError::InvalidData(
                "Vault is larger than the 64 MB limit".into(),
            ));
        }
        let raw_bytes = fs::read(path)?;
        let envelope: EncryptedEnvelope = serde_json::from_slice(&raw_bytes)?;
        if envelope.version != 1 {
            return Err(VaultError::InvalidData(
                "Unsupported encryption format".into(),
            ));
        }

        if envelope.salt.len() != SALT_LEN {
            return Err(VaultError::InvalidSalt);
        }

        let mut salt = [0u8; SALT_LEN];
        salt.copy_from_slice(&envelope.salt);

        let key = crypto::derive_key(password, &salt)?;
        let decrypted_bytes = Zeroizing::new(crypto::decrypt(&key, &envelope)?);
        let vault_data: VaultData = serde_json::from_slice(&decrypted_bytes)?;
        if !(1..=VAULT_VERSION).contains(&vault_data.version) {
            return Err(VaultError::InvalidData("Unsupported vault version".into()));
        }

        Ok((
            Self {
                salt,
                entries: vault_data.entries,
                groups: vault_data.groups,
                settings: vault_data.settings,
                agent_grants: vault_data.agent_grants,
                agent_clients: vault_data.agent_clients,
            },
            key,
        ))
    }

    /// Legacy importer: reads old Python emails.txt format (chr(ord(c) - 5))
    pub fn import_legacy_txt(&mut self, path: &Path) -> Result<usize, io::Error> {
        use std::io::Read;
        let mut raw = Zeroizing::new(Vec::new());
        fs::File::open(path)?
            .take(16 * 1024 * 1024 + 1)
            .read_to_end(&mut raw)?;
        if raw.len() > 16 * 1024 * 1024 {
            return Err(io::Error::other("Import exceeds the 16 MB limit"));
        }
        let content = std::str::from_utf8(&raw)
            .map_err(|_| io::Error::other("Legacy import must be UTF-8 text"))?;
        let mut count = 0;

        for line in content.lines() {
            let parts: Vec<&str> = line.split(',').collect();
            if parts.len() >= 3 {
                let decrypt_str = |s: &str| -> String {
                    s.chars()
                        .map(|c| {
                            if c == ' ' {
                                ' '
                            } else {
                                ((c as u32).saturating_sub(5)) as u8 as char
                            }
                        })
                        .collect()
                };

                let user = decrypt_str(parts[0].trim());
                let email = decrypt_str(parts[1].trim());
                let pass = decrypt_str(parts[2].trim());

                if !user.is_empty() || !email.is_empty() || !pass.is_empty() {
                    let service = if !user.is_empty() {
                        format!("Account ({})", user)
                    } else {
                        "Imported Account".to_string()
                    };
                    self.add_entry(VaultEntry::new(service, user, email, pass));
                    count += 1;
                }
            }
        }

        Ok(count)
    }
}

impl Default for Vault {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(PartialEq, Eq, Hash)]
struct ImportContent<'a> {
    service: &'a str,
    username: &'a str,
    email: &'a str,
    password: &'a str,
    url: &'a str,
    notes: &'a str,
    category: &'a str,
    favorite: bool,
    tags: &'a [String],
    kind: &'a str,
    api_key: &'a ApiKeyDetails,
    totp_secret: &'a str,
    expires_at: Option<DateTime<Utc>>,
    fields: &'a [(String, String)],
    attachments: &'a [Attachment],
}

impl<'a> From<&'a VaultEntry> for ImportContent<'a> {
    fn from(entry: &'a VaultEntry) -> Self {
        Self {
            service: &entry.service,
            username: &entry.username,
            email: &entry.email,
            password: &entry.password,
            url: &entry.url,
            notes: &entry.notes,
            category: &entry.category,
            favorite: entry.favorite,
            tags: &entry.tags,
            kind: &entry.kind,
            api_key: &entry.api_key,
            totp_secret: &entry.totp_secret,
            expires_at: entry.expires_at,
            fields: &entry.fields,
            attachments: &entry.attachments,
        }
    }
}

/// Returns incoming indices in order, skipping exact content already active or in this batch.
/// Bookkeeping is ignored; credential whitespace and all user metadata remain significant.
pub fn new_import_indices(existing: &[VaultEntry], incoming: &[VaultEntry]) -> Vec<usize> {
    let mut seen: HashSet<_> = existing
        .iter()
        .filter(|entry| entry.deleted_at.is_none())
        .map(ImportContent::from)
        .collect();
    incoming
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| seen.insert(ImportContent::from(entry)).then_some(index))
        .collect()
}

pub fn read_csv(bytes: &[u8]) -> Result<Vec<VaultEntry>, VaultError> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::Headers)
        .from_reader(bytes);
    let headers = reader.headers()?.clone();
    let column = |names: &[&str]| {
        headers
            .iter()
            .position(|h| names.iter().any(|n| h.eq_ignore_ascii_case(n)))
    };
    let user = column(&["username", "login_username", "user name"]);
    let password = column(&["password", "login_password"]);
    let api_secret = column(&["api_key"]);
    if password.is_some() && api_secret.is_some() {
        return Err(VaultError::InvalidData(
            "Use one secret column: password or api_key".into(),
        ));
    }
    let secret = password.or(api_secret);
    let url = column(&["url", "login_uri"]);
    let title = column(&["title", "name", "service"]).or_else(|| {
        if user.is_some() && password.is_some() {
            url
        } else {
            None
        }
    });
    if title.is_none() {
        return Err(VaultError::InvalidData(
            "CSV needs a title, name or service column, or browser URL, username and password columns".into(),
        ));
    }
    let email = column(&["email"]);
    let notes = column(&["notes", "note"]);
    let group = column(&["group", "folder", "category"]);
    let tags = column(&["tags"]);
    let kind = column(&["type", "kind"]);
    let provider = column(&["provider"]);
    let account = column(&["account"]);
    let api_origin = column(&["api_origin"]);
    let source_url = column(&["source_url"]);
    let expires_at = column(&["expires_at"]);
    let known = [
        title, user, email, secret, url, notes, group, tags, kind, provider, account, api_origin,
        source_url, expires_at,
    ];
    let mut entries = Vec::new();
    for row in reader.records() {
        let row = row?;
        let number = entries.len() + 2;
        let get = |index: Option<usize>| index.and_then(|i| row.get(i)).unwrap_or("");
        if get(title).trim().is_empty() {
            return Err(VaultError::InvalidData(format!(
                "CSV row {number} has no title"
            )));
        }
        let mut entry = VaultEntry::new(get(title), get(user), get(email), get(secret));
        entry.url = get(url).into();
        entry.notes = get(notes).into();
        if !get(group).is_empty() {
            entry.category = get(group).into();
        }
        entry.tags = get(tags)
            .split(';')
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().into())
            .collect();
        entry.kind = match get(kind).trim().to_ascii_lowercase().as_str() {
            "api key" | "api_key" | "api-key" => "API key",
            "note" | "secure note" => "Secure note",
            "login" | "password" => "Login",
            "" if api_secret.is_some() => "API key",
            "" if entry.password.is_empty() => "Secure note",
            "" => "Login",
            _ => {
                return Err(VaultError::InvalidData(format!(
                    "CSV row {number} has an unsupported type; use Login, API key or Secure note"
                )))
            }
        }
        .into();
        entry.api_key = ApiKeyDetails {
            provider: get(provider).into(),
            account: get(account).into(),
            api_origin: get(api_origin).into(),
            source_url: get(source_url).into(),
        };
        if !get(expires_at).trim().is_empty() {
            entry.expires_at = Some(DateTime::parse_from_rfc3339(get(expires_at).trim())
                .map_err(|_| VaultError::InvalidData(format!("CSV row {number} needs an RFC 3339 expiry such as 2027-01-31T23:59:59Z")))?
                .with_timezone(&Utc));
        }
        entry
            .validate()
            .map_err(|error| VaultError::InvalidData(format!("CSV row {number}: {error}")))?;
        for (i, header) in headers.iter().enumerate() {
            if !known.contains(&Some(i)) && !row[i].is_empty() {
                entry.fields.push((header.into(), row[i].into()));
            }
        }
        entries.push(entry);
        if entries.len() > 10_000 {
            return Err(VaultError::InvalidData(
                "Import is limited to 10,000 entries".into(),
            ));
        }
    }
    Ok(entries)
}

pub fn write_csv(entries: &[VaultEntry]) -> Result<Vec<u8>, VaultError> {
    let mut writer = csv::Writer::from_writer(Vec::new());
    writer.write_record([
        "title",
        "username",
        "email",
        "password",
        "url",
        "notes",
        "group",
        "tags",
        "type",
        "provider",
        "account",
        "api_origin",
        "source_url",
        "expires_at",
    ])?;
    for entry in entries.iter().filter(|e| e.deleted_at.is_none()) {
        writer.write_record([
            &entry.service,
            &entry.username,
            &entry.email,
            &entry.password,
            &entry.url,
            &entry.notes,
            &entry.category,
            &entry.tags.join(";"),
            &entry.kind,
            &entry.api_key.provider,
            &entry.api_key.account,
            &entry.api_key.api_origin,
            &entry.api_key.source_url,
            &entry
                .expires_at
                .map(|date| date.to_rfc3339())
                .unwrap_or_default(),
        ])?;
    }
    writer
        .into_inner()
        .map_err(|e| VaultError::Io(e.into_error()))
}

#[cfg(test)]
mod broker_operation_tests {
    use super::*;
    use crate::broker::{AgentGrantRequest, BrokerError, GithubIssueInput, GITHUB_API_ORIGIN};

    #[test]
    fn github_issue_preparation_repeats_saved_grant_and_stops_after_deletion() {
        let mut vault = Vault::new();
        let mut entry = VaultEntry::new("GitHub", "", "", "synthetic-canary");
        entry.kind = "API key".into();
        let credential_id = entry.id.clone();
        vault.add_entry(entry);
        let (_, token) = vault.enroll_agent_client("local test agent").unwrap();
        let client = vault.authenticate_agent_client(&token).unwrap();
        vault.settings.agent_use_enabled = true;
        vault
            .create_agent_grant(AgentGrantRequest {
                client: client.clone(),
                credential_id: credential_id.clone(),
                destination: GITHUB_API_ORIGIN.into(),
                repository: "acme/widget".into(),
                actions: vec!["issues.create".into()],
                expires_at: None,
                max_uses: None,
            })
            .unwrap();

        let issue = || GithubIssueInput {
            repository: "acme/widget".into(),
            title: "Synthetic issue".into(),
            body: "No real service call".into(),
        };
        for _ in 0..2 {
            let prepared = vault
                .prepare_github_issue(&client, &credential_id, issue(), Utc::now())
                .unwrap();
            assert_eq!(
                prepared.endpoint,
                "https://api.github.com/repos/acme/widget/issues"
            );
            assert_eq!(&*prepared.authorization, "synthetic-canary");
            assert_eq!(prepared.title, "Synthetic issue");
            assert_eq!(prepared.body, "No real service call");
        }
        assert!(vault.remove_entry(&credential_id));
        assert_eq!(
            vault.prepare_github_issue(&client, &credential_id, issue(), Utc::now()),
            Err(BrokerError::CredentialNotFound)
        );
    }

    #[test]
    fn github_issue_preparation_rejects_invalid_input_before_consuming_grant() {
        let mut vault = Vault::new();
        let mut entry = VaultEntry::new("GitHub", "", "", "synthetic-canary");
        entry.kind = "API key".into();
        let credential_id = entry.id.clone();
        vault.add_entry(entry);
        let (_, token) = vault.enroll_agent_client("local test agent").unwrap();
        let client = vault.authenticate_agent_client(&token).unwrap();
        vault.settings.agent_use_enabled = true;
        vault
            .create_agent_grant(AgentGrantRequest {
                client: client.clone(),
                credential_id: credential_id.clone(),
                destination: GITHUB_API_ORIGIN.into(),
                repository: "acme/widget".into(),
                actions: vec!["issues.create".into()],
                expires_at: None,
                max_uses: Some(1),
            })
            .unwrap();

        assert_eq!(
            vault.prepare_github_issue(
                &client,
                &credential_id,
                GithubIssueInput {
                    repository: "acme/widget/extra".into(),
                    title: "Synthetic issue".into(),
                    body: String::new(),
                },
                Utc::now(),
            ),
            Err(BrokerError::InvalidOperation)
        );
    }
}
