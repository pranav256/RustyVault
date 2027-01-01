use crate::vault::{Vault, VaultEntry};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use zeroize::{Zeroize, Zeroizing};

pub const EXTENSION_ORIGIN: &str = "chrome-extension://mbogmhfmgcaindpokcpgimbaefjoppgb/";
pub const FIREFOX_EXTENSION_ID: &str = "rustyvault@pranav256.com";
const MAX_MESSAGE: usize = 64 * 1024;
const REQUEST_FRAME_TIMEOUT: Duration = Duration::from_secs(2);
const AGENT_REPLY_TIMEOUT: Duration = Duration::from_secs(20);
const AGENT_RESPONSE_TIMEOUT: Duration = Duration::from_secs(25);
const MAX_CONNECTIONS: usize = 4;
pub use crate::broker::GITHUB_OUTCOME_UNKNOWN as AGENT_OUTCOME_UNKNOWN;
pub const REQUEST_EXPIRED: &str = "The request expired before execution. No request was sent.";

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Status,
    List {
        origin: String,
    },
    Fill {
        origin: String,
        id: String,
    },
    Save {
        origin: String,
        username: String,
        password: String,
    },
    GithubIssue {
        client_token: String,
        credential_id: String,
        repository: String,
        title: String,
        body: String,
    },
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Status => f.debug_struct("Status").finish(),
            Self::List { origin } => f.debug_struct("List").field("origin", origin).finish(),
            Self::Fill { origin, id } => f
                .debug_struct("Fill")
                .field("origin", origin)
                .field("id", id)
                .finish(),
            Self::Save {
                origin, username, ..
            } => f
                .debug_struct("Save")
                .field("origin", origin)
                .field("username", username)
                .field("password", &"[redacted]")
                .finish(),
            Self::GithubIssue {
                credential_id,
                repository,
                ..
            } => f
                .debug_struct("GithubIssue")
                .field("credential_id", credential_id)
                .field("repository", repository)
                .field("client_token", &"[redacted]")
                .field("title", &"[redacted]")
                .field("body", &"[redacted]")
                .finish(),
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        if let Self::Save {
            username, password, ..
        } = self
        {
            username.zeroize();
            password.zeroize();
        }
        if let Self::GithubIssue {
            client_token,
            title,
            body,
            ..
        } = self
        {
            client_token.zeroize();
            title.zeroize();
            body.zeroize();
        }
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Login {
    pub id: String,
    pub title: String,
    pub username: String,
}

#[derive(Serialize, Deserialize, Debug, Default)]
pub struct Response {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub logins: Vec<Login>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_number: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_url: Option<String>,
}

impl Response {
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            logins: Vec::new(),
            username: None,
            password: None,
            issue_number: None,
            issue_url: None,
        }
    }
    pub fn success() -> Self {
        Self {
            ok: true,
            error: None,
            logins: Vec::new(),
            username: None,
            password: None,
            issue_number: None,
            issue_url: None,
        }
    }
}

impl Drop for Response {
    fn drop(&mut self) {
        if let Some(value) = &mut self.password {
            value.zeroize();
        }
        if let Some(value) = &mut self.username {
            value.zeroize();
        }
        for login in &mut self.logins {
            login.username.zeroize();
        }
    }
}

pub fn origin(value: &str) -> Result<String, &'static str> {
    let url = url::Url::parse(value).map_err(|_| "Choose a valid HTTPS website")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Browser integration requires an HTTPS website without embedded credentials");
    }
    Ok(url.origin().ascii_serialization())
}

fn matches(entry: &VaultEntry, site: &str) -> bool {
    entry.deleted_at.is_none()
        && entry.is_login()
        && !entry.password.is_empty()
        && origin(&entry.url).is_ok_and(|candidate| candidate == site)
}

pub fn read_login(vault: &Vault, request: &Request) -> Response {
    if !vault.settings.browser_enabled {
        return Response::error("Browser connection is disabled");
    }
    let site = match request {
        Request::Status => return Response::success(),
        Request::List { origin } | Request::Fill { origin, .. } => match self::origin(origin) {
            Ok(site) if site == *origin => site,
            _ => return Response::error("A canonical HTTPS origin is required"),
        },
        _ => return Response::error("Unsupported request"),
    };
    let mut response = Response::success();
    match request {
        Request::List { .. } => {
            response.logins = vault
                .entries
                .iter()
                .filter(|e| matches(e, &site))
                .take(50)
                .map(|e| Login {
                    id: e.id.clone(),
                    title: e.service.chars().take(128).collect(),
                    username: e.username_or_email().chars().take(128).collect(),
                })
                .collect();
        }
        Request::Fill { id, .. } => {
            let Some(entry) = vault
                .entries
                .iter()
                .find(|e| e.id == *id && matches(e, &site))
            else {
                return Response::error("That login does not match this website");
            };
            response.username = Some(entry.username_or_email().into());
            response.password = Some(entry.password.clone());
        }
        _ => {}
    }
    response
}

pub fn saved_entry(vault: &Vault, request: &Request) -> Result<VaultEntry, &'static str> {
    if !vault.settings.browser_enabled {
        return Err("Browser connection is disabled");
    }
    let Request::Save {
        origin: site,
        username,
        password,
    } = request
    else {
        return Err("Unsupported request");
    };
    let canonical = origin(site)?;
    if canonical != *site || username.len() > 2048 || password.is_empty() || password.len() > 16384
    {
        return Err("A valid website and a password of at most 16384 bytes are required");
    }
    let mut entry = vault
        .entries
        .iter()
        .find(|e| matches(e, site) && e.username_or_email() == username)
        .cloned()
        .unwrap_or_else(|| {
            VaultEntry::new(
                url::Url::parse(site).unwrap().host_str().unwrap(),
                username,
                "",
                password,
            )
        });
    entry.password.clone_from(password);
    if entry.url.is_empty() {
        entry.url = site.clone();
    }
    entry
        .validate()
        .map_err(|_| "The browser login is invalid")?;
    Ok(entry)
}

pub fn read_frame(reader: &mut impl Read) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    let mut length = [0; 4];
    match reader.read(&mut length[..1])? {
        0 => return Ok(None),
        _ => reader.read_exact(&mut length[1..])?,
    }
    let length = u32::from_le_bytes(length) as usize;
    if length == 0 || length > MAX_MESSAGE {
        return Err(io::Error::other("Invalid message size"));
    }
    let mut bytes = Zeroizing::new(vec![0; length]);
    reader.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

fn read_socket_frame(
    stream: &mut TcpStream,
    timeout: Duration,
) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    struct DeadlineReader<'a> {
        stream: &'a mut TcpStream,
        deadline: Instant,
    }
    impl Read for DeadlineReader<'_> {
        fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
            let remaining = self
                .deadline
                .checked_duration_since(Instant::now())
                .filter(|remaining| !remaining.is_zero())
                .ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "Frame deadline elapsed"))?;
            self.stream.set_read_timeout(Some(remaining))?;
            self.stream.read(bytes)
        }
    }
    read_frame(&mut DeadlineReader {
        stream,
        deadline: Instant::now() + timeout,
    })
}

fn await_response(
    answer: mpsc::Receiver<Response>,
    github_issue: bool,
    timeout: Duration,
) -> Response {
    answer.recv_timeout(timeout).unwrap_or_else(|_| {
        Response::error(if github_issue {
            AGENT_OUTCOME_UNKNOWN
        } else {
            "Vault did not respond"
        })
    })
}

pub fn write_frame(writer: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    if bytes.is_empty() || bytes.len() > MAX_MESSAGE {
        return Err(io::Error::other("Invalid message size"));
    }
    writer.write_all(&(bytes.len() as u32).to_le_bytes())?;
    writer.write_all(bytes)?;
    writer.flush()
}

pub fn session_path() -> io::Result<PathBuf> {
    directories::ProjectDirs::from("com", "pranav256", "rusty-vault")
        .map(|d| d.config_dir().join("browser-session.json"))
        .ok_or_else(|| io::Error::other("No private configuration directory is available"))
}

#[derive(Serialize, Deserialize)]
struct Session {
    port: u16,
    token: String,
}
impl Drop for Session {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

#[derive(Serialize, Deserialize)]
struct Authenticated {
    token: String,
    request: Request,
}
impl Drop for Authenticated {
    fn drop(&mut self) {
        self.token.zeroize();
    }
}

pub struct Incoming {
    pub request: Request,
    pub reply: mpsc::SyncSender<Response>,
    pub deadline: Instant,
}

pub struct Server {
    receiver: mpsc::Receiver<Incoming>,
    stop: Arc<AtomicBool>,
    path: PathBuf,
    token: Zeroizing<String>,
    _lock: File,
}

struct ConnectionSlot(Arc<AtomicUsize>);

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Server {
    pub fn start(wake: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        Self::start_at(session_path()?, wake)
    }

    fn start_at(path: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> io::Result<Self> {
        fs::create_dir_all(path.parent().unwrap())?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock()
            .map_err(|_| io::Error::other("Another vault already has a browser connection"))?;
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let token = Zeroizing::new(format!(
            "{:032x}{:032x}",
            rand::random::<u128>(),
            rand::random::<u128>()
        ));
        let session = Session {
            port: listener.local_addr()?.port(),
            token: token.to_string(),
        };
        let bytes = Zeroizing::new(serde_json::to_vec(&session)?);
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(&bytes)?;
        file.persist(&path).map_err(|e| e.error)?;
        let (sender, receiver) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let active = Arc::new(AtomicUsize::new(0));
        let wake = Arc::new(wake);
        let session = Arc::new(session);
        std::thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if active
                            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                                (count < MAX_CONNECTIONS).then_some(count + 1)
                            })
                            .is_err()
                        {
                            continue;
                        }
                        let slot = ConnectionSlot(active.clone());
                        let sender = sender.clone();
                        let session = session.clone();
                        let stopped = stopped.clone();
                        let wake = wake.clone();
                        let _ = std::thread::Builder::new()
                            .name("razkeep-connection".into())
                            .spawn(move || {
                                let _slot = slot;
                                let result = (|| -> io::Result<()> {
                                    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
                                    let bytes = read_socket_frame(&mut stream, REQUEST_FRAME_TIMEOUT)?
                                        .ok_or_else(|| io::Error::other("Missing request"))?;
                                    let mut message: Authenticated = serde_json::from_slice(&bytes)?;
                                    let equal = message.token.len() == session.token.len()
                                        && message
                                            .token
                                            .bytes()
                                            .zip(session.token.bytes())
                                            .fold(0, |diff, (a, b)| diff | (a ^ b))
                                            == 0;
                                    if !equal || stopped.load(Ordering::Acquire) {
                                        return Err(io::Error::other("Invalid connection token"));
                                    }
                                    let (reply, answer) = mpsc::sync_channel(1);
                                    let request =
                                        std::mem::replace(&mut message.request, Request::Status);
                                    let github_issue = matches!(&request, Request::GithubIssue { .. });
                                    let timeout = if github_issue {
                                        AGENT_REPLY_TIMEOUT
                                    } else {
                                        Duration::from_secs(10)
                                    };
                                    sender
                                        .try_send(Incoming {
                                            request,
                                            reply,
                                            deadline: Instant::now() + timeout,
                                        })
                                        .map_err(|_| io::Error::other("Vault is busy"))?;
                                    wake();
                                    let response = await_response(
                                        answer,
                                        github_issue,
                                        timeout,
                                    );
                                    let bytes = Zeroizing::new(serde_json::to_vec(&response)?);
                                    write_frame(&mut stream, &bytes)
                                })();
                                if result.is_err() {
                                    let response = Response::error(
                                        "Browser connection unavailable; unlock the vault and try again",
                                    );
                                    if let Ok(bytes) = serde_json::to_vec(&response) {
                                        let _ = write_frame(&mut stream, &bytes);
                                    }
                                }
                            });
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50))
                    }
                    Err(_) => break,
                }
            }
        });
        Ok(Self {
            receiver,
            stop,
            path,
            token,
            _lock: lock,
        })
    }
    pub fn try_recv(&self) -> Option<Incoming> {
        while let Ok(incoming) = self.receiver.try_recv() {
            if Instant::now() < incoming.deadline {
                return Some(incoming);
            }
            let _ = incoming.reply.send(Response::error(REQUEST_EXPIRED));
        }
        None
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Session>(&bytes).ok())
            .is_some_and(|s| s.token == *self.token)
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

pub fn native_host(origin: &str, input: &mut impl Read, output: &mut impl Write) -> io::Result<()> {
    if origin != EXTENSION_ORIGIN && origin != FIREFOX_EXTENSION_ID {
        return Err(io::Error::other("Untrusted extension"));
    }
    let Some(bytes) = read_frame(input)? else {
        return Ok(());
    };
    let request: Request = serde_json::from_slice(&bytes)?;
    match local_agent_request(request) {
        Ok(response) => {
            let bytes = Zeroizing::new(serde_json::to_vec(&response)?);
            write_frame(output, &bytes)
        }
        Err(_) => write_frame(output, br#"{"ok":false,"error":"Open Razkeep, unlock your vault and enable the browser connection in Settings"}"#),
    }
}

pub fn local_agent_request(request: Request) -> io::Result<Response> {
    let path = session_path()?;
    let session: Session = serde_json::from_slice(&fs::read(path)?)?;
    request_session(request, session)
}

fn request_session(request: Request, session: Session) -> io::Result<Response> {
    let github_issue = matches!(&request, Request::GithubIssue { .. });
    let mut stream = TcpStream::connect_timeout(
        &SocketAddrV4::new(Ipv4Addr::LOCALHOST, session.port).into(),
        Duration::from_secs(2),
    )?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let message = Authenticated {
        token: session.token.clone(),
        request,
    };
    let bytes = Zeroizing::new(serde_json::to_vec(&message)?);
    let result = (|| {
        write_frame(&mut stream, &bytes)?;
        let response = read_socket_frame(
            &mut stream,
            if github_issue {
                AGENT_RESPONSE_TIMEOUT
            } else {
                Duration::from_secs(12)
            },
        )?
        .ok_or_else(|| io::Error::other("Vault disconnected"))?;
        serde_json::from_slice(&response).map_err(io::Error::other)
    })();
    match result {
        Err(_) if github_issue => Ok(Response::error(AGENT_OUTCOME_UNKNOWN)),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_requests_expire_before_the_gui_can_execute_them() {
        let directory = tempfile::tempdir().unwrap();
        let (sender, receiver) = mpsc::sync_channel(1);
        let server = Server {
            receiver,
            stop: Arc::new(AtomicBool::new(false)),
            path: directory.path().join("session.json"),
            token: Zeroizing::new(String::new()),
            _lock: tempfile::tempfile().unwrap(),
        };
        let (reply, response) = mpsc::sync_channel(1);
        sender
            .send(Incoming {
                request: Request::GithubIssue {
                    client_token: "synthetic-client".into(),
                    credential_id: "synthetic-credential".into(),
                    repository: "acme/widget".into(),
                    title: "Expired queued request".into(),
                    body: String::new(),
                },
                reply,
                deadline: Instant::now() - Duration::from_secs(1),
            })
            .unwrap();
        assert!(server.try_recv().is_none());
        assert_eq!(
            response
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .error
                .as_deref(),
            Some(REQUEST_EXPIRED)
        );
        let (reply, response) = mpsc::sync_channel(1);
        sender
            .send(Incoming {
                request: Request::Status,
                reply,
                deadline: Instant::now() + Duration::from_secs(2),
            })
            .unwrap();
        let current = server.try_recv().unwrap();
        current.reply.send(Response::success()).unwrap();
        assert!(response.recv_timeout(Duration::from_secs(1)).unwrap().ok);
    }

    #[test]
    fn browser_permissions_are_independent_of_agent_service_settings() {
        for browser_enabled in [false, true] {
            for agent_service_enabled in [false, true] {
                let mut vault = Vault::new();
                vault.settings.browser_enabled = browser_enabled;
                vault.settings.agent_service_enabled = agent_service_enabled;
                let mut entry = VaultEntry::new("Example", "alex", "", "password-canary");
                entry.url = "https://example.com".into();
                let id = entry.id.clone();
                vault.add_entry(entry);
                let list = read_login(
                    &vault,
                    &Request::List {
                        origin: "https://example.com".into(),
                    },
                );
                let fill = read_login(
                    &vault,
                    &Request::Fill {
                        origin: "https://example.com".into(),
                        id,
                    },
                );
                let save = saved_entry(
                    &vault,
                    &Request::Save {
                        origin: "https://example.com".into(),
                        username: "alex".into(),
                        password: "replacement-canary".into(),
                    },
                );
                assert_eq!(read_login(&vault, &Request::Status).ok, browser_enabled);
                assert_eq!(list.ok, browser_enabled);
                assert_eq!(list.logins.len(), usize::from(browser_enabled));
                assert_eq!(fill.ok, browser_enabled);
                assert_eq!(fill.password.is_some(), browser_enabled);
                assert_eq!(save.is_ok(), browser_enabled);
                if !browser_enabled {
                    assert!(!serde_json::to_string(&list).unwrap().contains("canary"));
                    assert!(!serde_json::to_string(&fill).unwrap().contains("canary"));
                }
                assert_eq!(vault.entries[0].password, "password-canary");
            }
        }
    }

    #[test]
    fn socket_frame_deadline_bounds_a_trickling_peer() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut peer = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        let trickle = std::thread::spawn(move || {
            peer.write_all(&32u32.to_le_bytes()).unwrap();
            for _ in 0..32 {
                std::thread::sleep(Duration::from_millis(20));
                if peer.write_all(b"x").is_err() {
                    break;
                }
            }
        });
        let started = Instant::now();
        let error = read_socket_frame(&mut stream, Duration::from_millis(80)).unwrap_err();
        assert!(matches!(
            error.kind(),
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
        ));
        assert!(started.elapsed() < Duration::from_millis(500));
        drop(stream);
        trickle.join().unwrap();
    }

    #[test]
    fn agent_reply_wait_allows_completion_and_reports_unknown_on_timeout() {
        assert!(AGENT_REPLY_TIMEOUT > Duration::from_secs(15));
        assert!(AGENT_RESPONSE_TIMEOUT > AGENT_REPLY_TIMEOUT);
        let (reply, answer) = mpsc::sync_channel(1);
        let completed = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            reply.send(Response::success()).unwrap();
        });
        assert!(await_response(answer, true, Duration::from_millis(200)).ok);
        completed.join().unwrap();
        let (_pending, answer) = mpsc::sync_channel(1);
        let response = await_response(answer, true, Duration::from_millis(5));
        assert!(!response.ok);
        assert_eq!(response.error.as_deref(), Some(AGENT_OUTCOME_UNKNOWN));
    }

    #[test]
    fn lost_reply_after_an_agent_request_reports_an_unknown_outcome() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let session = Session {
            port: listener.local_addr().unwrap().port(),
            token: "connection-canary".into(),
        };
        let received = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let bytes = read_socket_frame(&mut stream, Duration::from_secs(1))
                .unwrap()
                .unwrap();
            let request: Authenticated = serde_json::from_slice(&bytes).unwrap();
            assert!(matches!(&request.request, Request::GithubIssue { .. }));
        });
        let response = request_session(
            Request::GithubIssue {
                client_token: "client-canary".into(),
                credential_id: "credential".into(),
                repository: "acme/widget".into(),
                title: "Private title".into(),
                body: "Private body".into(),
            },
            session,
        )
        .unwrap();
        assert!(!response.ok);
        assert_eq!(response.error.as_deref(), Some(AGENT_OUTCOME_UNKNOWN));
        assert!(!serde_json::to_string(&response).unwrap().contains("canary"));
        received.join().unwrap();
    }

    #[test]
    fn slow_and_pending_connections_do_not_block_another_request_or_server_drop() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("session.json");
        let (wake, ready) = mpsc::channel();
        let server = Server::start_at(path.clone(), move || {
            let _ = wake.send(());
        })
        .unwrap();
        let session: Session = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let mut slow = TcpStream::connect((Ipv4Addr::LOCALHOST, session.port)).unwrap();
        slow.write_all(&100u32.to_le_bytes()).unwrap();
        slow.write_all(b"{").unwrap();
        let mut pending = TcpStream::connect((Ipv4Addr::LOCALHOST, session.port)).unwrap();
        let bytes = serde_json::to_vec(&Authenticated {
            token: session.token.clone(),
            request: Request::GithubIssue {
                client_token: "client-canary".into(),
                credential_id: "credential".into(),
                repository: "acme/widget".into(),
                title: "Private title".into(),
                body: String::new(),
            },
        })
        .unwrap();
        write_frame(&mut pending, &bytes).unwrap();
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        let held = server.try_recv().unwrap();
        let mut valid = TcpStream::connect((Ipv4Addr::LOCALHOST, session.port)).unwrap();
        let bytes = serde_json::to_vec(&Authenticated {
            token: session.token.clone(),
            request: Request::Status,
        })
        .unwrap();
        write_frame(&mut valid, &bytes).unwrap();
        ready.recv_timeout(Duration::from_secs(1)).unwrap();
        server
            .try_recv()
            .unwrap()
            .reply
            .send(Response::success())
            .unwrap();
        let response = read_socket_frame(&mut valid, Duration::from_secs(1))
            .unwrap()
            .unwrap();
        assert!(serde_json::from_slice::<Response>(&response).unwrap().ok);
        drop(server);
        assert!(!path.exists());
        let replacement = Server::start_at(path, || {}).unwrap();
        drop(held);
        let response = read_socket_frame(&mut pending, Duration::from_secs(1))
            .unwrap()
            .unwrap();
        let response: Response = serde_json::from_slice(&response).unwrap();
        assert_eq!(response.error.as_deref(), Some(AGENT_OUTCOME_UNKNOWN));
        drop(slow);
        drop(replacement);
    }

    #[test]
    fn framing_rejects_truncation_and_oversized_messages() {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, b"{} ").unwrap();
        assert_eq!(
            read_frame(&mut bytes.as_slice())
                .unwrap()
                .unwrap()
                .as_slice(),
            b"{} "
        );
        assert!(read_frame(&mut &bytes[..5]).is_err());
        assert!(read_frame(&mut &[1u8, 0, 0][..]).is_err());
        assert!(read_frame(&mut &u32::MAX.to_le_bytes()[..]).is_err());
        assert!(native_host("chrome-extension://evil/", &mut &bytes[..], &mut Vec::new()).is_err());
        let mut status = Vec::new();
        write_frame(&mut status, br#"{"action":"status"}"#).unwrap();
        assert!(native_host(
            FIREFOX_EXTENSION_ID,
            &mut status.as_slice(),
            &mut Vec::new()
        )
        .is_ok());
    }
    #[test]
    fn browser_access_requires_an_exact_https_origin() {
        let mut vault = Vault::new();
        vault.settings.browser_enabled = true;
        let mut entry = VaultEntry::new("Example", "alex", "", "original");
        entry.url = "https://example.com/login".into();
        vault.add_entry(entry.clone());
        for site in [
            "http://example.com",
            "https://sub.example.com",
            "https://example.com.evil.test",
            "https://example.com:444",
            "https://example.com/path",
            "https://user@example.com",
        ] {
            let reply = read_login(
                &vault,
                &Request::Fill {
                    origin: site.into(),
                    id: entry.id.clone(),
                },
            );
            assert!(!reply.ok && reply.password.is_none(), "Accepted {site}");
        }
        let request = Request::Fill {
            origin: "https://example.com".into(),
            id: entry.id.clone(),
        };
        assert_eq!(
            read_login(&vault, &request).password.as_deref(),
            Some("original")
        );
        vault.entries[0].deleted_at = Some(chrono::Utc::now());
        assert!(!read_login(&vault, &request).ok);
    }
    #[test]
    fn browser_save_updates_history_and_keeps_metadata() {
        let mut vault = Vault::new();
        vault.settings.browser_enabled = true;
        let save = |password: &str| Request::Save {
            origin: "https://example.com".into(),
            username: "alex".into(),
            password: password.into(),
        };
        let mut entry = saved_entry(&vault, &save("original")).unwrap();
        entry.notes = "keep me".into();
        assert_eq!(entry.url, "https://example.com");
        vault.add_entry(entry);
        let updated = saved_entry(&vault, &save("replacement")).unwrap();
        assert_eq!(updated.notes, "keep me");
        assert!(vault.update_entry(updated));
        assert_eq!(vault.entries.len(), 1);
        assert_eq!(vault.entries[0].history[0].password, "original");
        assert!(!read_login(
            &vault,
            &Request::List {
                origin: "https://example.com".into()
            }
        )
        .logins
        .is_empty());
        assert!(saved_entry(&vault, &save("")).is_err());
    }

    #[test]
    fn browser_never_lists_fills_or_overwrites_non_login_credentials() {
        for kind in ["API key", "Secure note", "Unknown type"] {
            let mut vault = Vault::new();
            vault.settings.browser_enabled = true;
            let mut entry = VaultEntry::new("Example", "alex", "", "synthetic-key");
            entry.kind = kind.into();
            entry.url = "https://example.com".into();
            vault.add_entry(entry.clone());
            let listed = read_login(
                &vault,
                &Request::List {
                    origin: entry.url.clone(),
                },
            );
            assert!(listed.logins.is_empty(), "Listed {kind}");
            let filled = read_login(
                &vault,
                &Request::Fill {
                    origin: entry.url.clone(),
                    id: entry.id.clone(),
                },
            );
            assert!(!filled.ok && filled.password.is_none(), "Filled {kind}");
            let saved = saved_entry(
                &vault,
                &Request::Save {
                    origin: entry.url.clone(),
                    username: "alex".into(),
                    password: "new-login".into(),
                },
            )
            .unwrap();
            assert_ne!(saved.id, entry.id, "Overwrote {kind}");
            assert_eq!(vault.entries[0].password, "synthetic-key");
        }
        let mut legacy = VaultEntry::new("Legacy", "alex", "", "old-login");
        legacy.kind.clear();
        legacy.url = "https://example.com".into();
        let mut vault = Vault::new();
        vault.settings.browser_enabled = true;
        vault.add_entry(legacy.clone());
        assert!(
            read_login(
                &vault,
                &Request::Fill {
                    origin: legacy.url.clone(),
                    id: legacy.id.clone()
                }
            )
            .ok
        );
    }

    #[test]
    fn agent_request_debug_output_redacts_client_and_issue_secrets() {
        let request = Request::GithubIssue {
            client_token: "client-token-canary".into(),
            credential_id: "credential-id".into(),
            repository: "acme/widget".into(),
            title: "private title".into(),
            body: "private body".into(),
        };
        let debug = format!("{request:?}");
        assert!(!debug.contains("client-token-canary"));
        assert!(!debug.contains("private title"));
        assert!(!debug.contains("private body"));
        assert!(debug.contains("credential-id"));
    }

    #[test]
    fn socket_requires_token_and_disconnects_when_stopped() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("session.json");
        let (wake, ready) = mpsc::channel();
        let server = Server::start_at(path.clone(), move || {
            let _ = wake.send(());
        })
        .unwrap();
        assert!(Server::start_at(path.clone(), || {}).is_err());
        let session: Session = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let connect = || {
            let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, session.port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
        };
        let mut rejected = connect();
        write_frame(
            &mut rejected,
            br#"{"token":"wrong","request":{"action":"status"}}"#,
        )
        .unwrap();
        let bytes = read_frame(&mut rejected).unwrap().unwrap();
        let response: Response = serde_json::from_slice(&bytes).unwrap();
        assert!(!response.ok);
        assert!(server.try_recv().is_none());
        let mut accepted = connect();
        let message = Authenticated {
            token: session.token.clone(),
            request: Request::Status,
        };
        let bytes = Zeroizing::new(serde_json::to_vec(&message).unwrap());
        write_frame(&mut accepted, &bytes).unwrap();
        ready.recv_timeout(Duration::from_secs(3)).unwrap();
        let incoming = server.try_recv().unwrap();
        assert!(matches!(incoming.request, Request::Status));
        incoming.reply.send(Response::success()).unwrap();
        let bytes = read_frame(&mut accepted).unwrap().unwrap();
        assert!(serde_json::from_slice::<Response>(&bytes).unwrap().ok);
        drop(server);
        assert!(!path.exists());
    }
}
