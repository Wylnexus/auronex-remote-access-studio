//! SSH connection orchestration (PRD §6 / RT-06-01/02/05/06/07/08/10).
//!
//! One `SshManager` owns every live connection. Each `connect` call:
//! 1. checks the bounded authentication-attempt budget;
//! 2. performs the handshake under the connect timeout with the policy
//!    algorithm lists and the host-key gate (`handler.rs`);
//! 3. authenticates with the requested method (password, key reference,
//!    agent, or keyboard-interactive/MFA);
//! 4. opens a session channel, requests a PTY (`xterm-256color` only when
//!    the client capability matches) and a shell;
//! 5. streams output through the event sink and accepts input/resize/close
//!    commands through a bounded queue.
//!
//! Failure rules are structural: an unknown or changed host key yields an
//! error *before* any authentication is attempted; a failed attempt is
//! reported with a short reason and counted against the retry budget; a
//! closed session is terminal (the frontend must start a new one).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use russh::client;
use russh::keys::agent::client::AgentClient;
use russh::keys::PrivateKeyWithHashAlg;
use russh::ChannelMsg;
use tokio::sync::{mpsc, oneshot, Mutex as TokioMutex};
use tokio::time::timeout;

use super::config::{build_client_config, connect_timeout, terminal_name, TerminalCapabilities};
use super::handler::{HostKeyObservation, HostKeyProbe, SshClientHandler, SshProbeHandler};
use crate::domain::auth_policy::{AuthAttemptError, AuthAttemptPolicy, AuthAttemptTracker};
use crate::domain::host_config::DEFAULT_TIMEOUT_SECS;
use crate::domain::keepalive::KeepaliveSchedule;
use crate::domain::session::{
    ConnectionSession, ConnectionState, DisconnectReason, CANDIDATE_INPUT_QUEUE_CAPACITY,
};
use crate::security::host_key::{HostKeyFingerprint, HostKeyRepository};
use crate::storage::{Database, Host, HostRepository};

const MAX_TERMINAL_COLS: u32 = 1_000;
const MAX_TERMINAL_ROWS: u32 = 1_000;
const AUTH_PROMPT_TIMEOUT: Duration = Duration::from_secs(120);

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

/// Authentication material supplied by the user for one connect attempt.
///
/// Secrets are held only for the duration of the handshake and are never
/// logged or persisted here (RT-06-03/04).
#[derive(Clone, serde::Deserialize)]
#[serde(
    tag = "method",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ConnectAuth {
    Password {
        password: String,
    },
    KeyReference {
        key_path: String,
        passphrase: Option<String>,
    },
    Agent,
    KeyboardInteractive,
}

impl std::fmt::Debug for ConnectAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print password/passphrase/key path in logs.
        match self {
            ConnectAuth::Password { .. } => write!(f, "ConnectAuth::Password(<redacted>)"),
            ConnectAuth::KeyReference { .. } => {
                write!(f, "ConnectAuth::KeyReference(<redacted>)")
            }
            ConnectAuth::Agent => write!(f, "ConnectAuth::Agent"),
            ConnectAuth::KeyboardInteractive => write!(f, "ConnectAuth::KeyboardInteractive"),
        }
    }
}

/// One prompt from a keyboard-interactive server challenge.
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AuthPromptItem {
    pub prompt: String,
    pub echo: bool,
}

/// Events emitted to the UI (never contain secrets).
#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SshEvent {
    State {
        session_id: String,
        state: String,
        reason: Option<String>,
        message: Option<String>,
    },
    Output {
        session_id: String,
        data_base64: String,
    },
    AuthPrompt {
        session_id: String,
        name: String,
        instructions: String,
        prompts: Vec<AuthPromptItem>,
    },
    HostKeyUnknown {
        address: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
    },
    HostKeyChanged {
        address: String,
        port: u16,
        stored_algorithm: String,
        stored_fingerprint: String,
        presented_algorithm: String,
        presented_fingerprint: String,
    },
    Disconnected {
        session_id: String,
        reason: String,
        message: String,
        keeps_terminal_content: bool,
    },
}

/// Destination for connection events. Tauri wires this to `emit`; tests
/// record events in memory.
pub trait SessionEventSink: Send + Sync {
    fn emit(&self, event: SshEvent);
}

/// An event sink that discards events (useful for headless checks).
pub struct NullEventSink;

impl SessionEventSink for NullEventSink {
    fn emit(&self, _event: SshEvent) {}
}

/// Why a connect or session operation failed. Messages are short and
/// never contain passwords, key contents or remote banner text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SshError {
    HostNotFound,
    SessionNotFound,
    HostKeyUnknown {
        algorithm: String,
        fingerprint: String,
    },
    HostKeyChanged {
        stored_algorithm: String,
        stored_fingerprint: String,
        presented_algorithm: String,
        presented_fingerprint: String,
    },
    HostKeyRejected(String),
    ConnectFailed,
    Timeout,
    AuthenticationFailed {
        remaining_attempts: u32,
    },
    AuthBlocked {
        message: String,
    },
    KeyLoadFailed,
    AgentUnavailable,
    InputQueueFull,
    SessionEnded,
    Protocol,
}

impl SshError {
    pub fn code(&self) -> &'static str {
        match self {
            SshError::HostNotFound => "host_not_found",
            SshError::SessionNotFound => "session_not_found",
            SshError::HostKeyUnknown { .. } => "host_key_unknown",
            SshError::HostKeyChanged { .. } => "host_key_changed",
            SshError::HostKeyRejected(_) => "host_key_rejected",
            SshError::ConnectFailed => "connect_failed",
            SshError::Timeout => "timeout",
            SshError::AuthenticationFailed { .. } => "authentication_failed",
            SshError::AuthBlocked { .. } => "auth_blocked",
            SshError::KeyLoadFailed => "key_load_failed",
            SshError::AgentUnavailable => "agent_unavailable",
            SshError::InputQueueFull => "input_queue_full",
            SshError::SessionEnded => "session_ended",
            SshError::Protocol => "protocol_error",
        }
    }

    pub fn message(&self) -> String {
        match self {
            SshError::HostNotFound => "host not found".to_string(),
            SshError::SessionNotFound => "session not found or already closed".to_string(),
            SshError::HostKeyUnknown { fingerprint, .. } => {
                format!("unknown host key {fingerprint}; confirm it before connecting")
            }
            SshError::HostKeyChanged {
                stored_fingerprint,
                presented_fingerprint,
                ..
            } => format!(
                "host key changed (stored {stored_fingerprint}, presented {presented_fingerprint}); connection blocked"
            ),
            SshError::HostKeyRejected(reason) => {
                format!("host key rejected: {reason}")
            }
            SshError::ConnectFailed => "could not connect to the host".to_string(),
            SshError::Timeout => "connection timed out".to_string(),
            SshError::AuthenticationFailed {
                remaining_attempts,
            } => format!(
                "authentication failed; {remaining_attempts} attempt(s) remaining"
            ),
            SshError::AuthBlocked { message } => message.clone(),
            SshError::KeyLoadFailed => {
                "could not load the key file (check the path or unlock the key)".to_string()
            }
            SshError::AgentUnavailable => "SSH agent is not available or has no usable key".to_string(),
            SshError::InputQueueFull => "input queue is full; the input was not sent".to_string(),
            SshError::SessionEnded => {
                "this session has ended; open a new session to reconnect".to_string()
            }
            SshError::Protocol => "connection protocol error".to_string(),
        }
    }
}

impl std::fmt::Display for SshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message())
    }
}

impl std::error::Error for SshError {}

/// 远端资源指标原始采样（字段为 None 表示远端不支持该指标）。
#[derive(Clone, Debug, Default, serde::Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HostMetricsSample {
    pub cpu_total: Option<u64>,
    pub cpu_idle: Option<u64>,
    pub mem_total_kb: Option<u64>,
    pub mem_available_kb: Option<u64>,
    pub disk_total_kb: Option<u64>,
    pub disk_used_kb: Option<u64>,
    pub net_rx_bytes: Option<u64>,
    pub net_tx_bytes: Option<u64>,
    pub load1: Option<f64>,
    /// 交互式 shell 的当前工作目录（无法确定时为 None）。
    pub cwd: Option<String>,
    /// 本次只读 exec 往返耗时（毫秒）。
    pub latency_ms: u64,
}

/// 通过 ps/readlink 找到与本次 exec 同父进程（sshd-session）的交互式 shell，
/// 读取其 cwd；Linux 用 /proc，macOS/BSD 回退 lsof。只读、不改动会话。
const SHELL_CWD_SNIPPET: &str = r#"p=$PPID; me=$$; pid=$(ps -eo pid=,ppid=,comm= 2>/dev/null | awk -v p="$p" -v me="$me" '$2 == p && $1 != me && $3 ~ /^(bash|zsh|sh|dash|fish|ksh)$/ {print $1; exit}'); if [ -n "$pid" ]; then if [ -r /proc/$pid/cwd ]; then readlink /proc/$pid/cwd 2>/dev/null; else lsof -a -p "$pid" -d cwd -Fn 2>/dev/null | sed -n 's/^n//p' | head -n 1; fi; fi"#;

fn metrics_script() -> String {
    format!(
        "echo @@stat; head -n 1 /proc/stat 2>/dev/null; echo @@mem; grep -E '^(MemTotal|MemAvailable):' /proc/meminfo 2>/dev/null; echo @@disk; df -Pk / 2>/dev/null | tail -n 1; echo @@net; cat /proc/net/dev 2>/dev/null; echo @@load; cat /proc/loadavg 2>/dev/null; echo @@cwd; {SHELL_CWD_SNIPPET}; echo @@end"
    )
}

/// 解析 `metrics_script` 的输出；缺项保留 None（不猜测、不填假数据）。
pub fn parse_metrics_output(raw: &str) -> HostMetricsSample {
    let mut sample = HostMetricsSample::default();
    let mut section = "";
    for line in raw.lines() {
        let line = line.trim_end_matches(['\r', '\n']);
        if let Some(name) = line.strip_prefix("@@") {
            section = name.trim();
            continue;
        }
        match section {
            "stat" => {
                let fields: Vec<&str> = line.split_whitespace().collect();
                if fields.first() == Some(&"cpu") && fields.len() >= 5 {
                    let values: Vec<u64> = fields[1..]
                        .iter()
                        .take(8)
                        .filter_map(|value| value.parse::<u64>().ok())
                        .collect();
                    if values.len() >= 4 {
                        let total: u64 = values.iter().sum();
                        let idle = values[3] + values.get(4).copied().unwrap_or(0);
                        sample.cpu_total = Some(total);
                        sample.cpu_idle = Some(idle);
                    }
                }
            }
            "mem" => {
                let fields: Vec<&str> = line.split_whitespace().collect();
                if fields.len() >= 2 {
                    if let Ok(kb) = fields[1].parse::<u64>() {
                        match fields[0] {
                            "MemTotal:" => sample.mem_total_kb = Some(kb),
                            "MemAvailable:" => sample.mem_available_kb = Some(kb),
                            _ => {}
                        }
                    }
                }
            }
            "disk" => {
                let fields: Vec<&str> = line.split_whitespace().collect();
                if fields.len() >= 3 {
                    if let (Ok(total), Ok(used)) =
                        (fields[1].parse::<u64>(), fields[2].parse::<u64>())
                    {
                        sample.disk_total_kb = Some(total);
                        sample.disk_used_kb = Some(used);
                    }
                }
            }
            "net" => {
                if let Some((iface, rest)) = line.split_once(':') {
                    let iface = iface.trim();
                    if iface.is_empty() || iface == "lo" {
                        continue;
                    }
                    let fields: Vec<&str> = rest.split_whitespace().collect();
                    let rx = fields.first().and_then(|v| v.parse::<u64>().ok());
                    let tx = fields.get(8).and_then(|v| v.parse::<u64>().ok());
                    if let Some(rx) = rx {
                        sample.net_rx_bytes = Some(sample.net_rx_bytes.unwrap_or(0) + rx);
                    }
                    if let Some(tx) = tx {
                        sample.net_tx_bytes = Some(sample.net_tx_bytes.unwrap_or(0) + tx);
                    }
                }
            }
            "load" => {
                if let Some(first) = line.split_whitespace().next() {
                    if let Ok(load) = first.parse::<f64>() {
                        sample.load1 = Some(load);
                    }
                }
            }
            "cwd" => {
                if let Some(cwd) = normalize_cwd(line) {
                    sample.cwd = Some(cwd);
                }
            }
            _ => {}
        }
    }
    sample
}

fn normalize_cwd(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let cleaned = trimmed.strip_suffix(" (deleted)").unwrap_or(trimmed);
    if cleaned.starts_with('/') && !cleaned.contains('\0') {
        Some(cleaned.to_string())
    } else {
        None
    }
}

enum SessionCommand {
    Input(Vec<u8>),
    Resize { cols: u32, rows: u32 },
    Close,
}

struct ActiveSession {
    session: ConnectionSession,
    commands: mpsc::Sender<SessionCommand>,
    /// 连接句柄：用于在同一 SSH 连接上打开只读 exec 通道（查询终端 cwd、
    /// 采样远端资源指标），不影响交互式 PTY 会话的输入/输出。
    handle: Arc<TokioMutex<client::Handle<SshClientHandler>>>,
}

enum PendingHostKey {
    Unknown {
        presented: HostKeyFingerprint,
    },
    /// A change was detected: the user must explicitly forget the pin
    /// (after out-of-band verification) before a new key can be confirmed.
    Changed,
}

/// Owns all SSH sessions and the trust/attempt state around them.
pub struct SshManager {
    db: Arc<Database>,
    events: Arc<dyn SessionEventSink>,
    keepalive: KeepaliveSchedule,
    auth_policy: AuthAttemptPolicy,
    sessions: Mutex<HashMap<String, ActiveSession>>,
    auth_trackers: Mutex<HashMap<String, AuthAttemptTracker>>,
    pending_prompts: Mutex<HashMap<String, oneshot::Sender<Vec<String>>>>,
    pending_host_keys: Mutex<HashMap<(String, u16), PendingHostKey>>,
    next_id: AtomicU64,
}

impl SshManager {
    pub fn new(db: Arc<Database>, events: Arc<dyn SessionEventSink>) -> Self {
        SshManager {
            db,
            events,
            keepalive: KeepaliveSchedule::candidate_default(),
            auth_policy: AuthAttemptPolicy::candidate_default(),
            sessions: Mutex::new(HashMap::new()),
            auth_trackers: Mutex::new(HashMap::new()),
            pending_prompts: Mutex::new(HashMap::new()),
            pending_host_keys: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        }
    }

    /// Constructor with explicit keepalive/auth policies. Used by tests and
    /// available so confirmed Q-11/Q-12 values can be injected without
    /// editing the candidate constants.
    pub fn with_policies(
        db: Arc<Database>,
        events: Arc<dyn SessionEventSink>,
        keepalive: KeepaliveSchedule,
        auth_policy: AuthAttemptPolicy,
    ) -> Self {
        let mut manager = Self::new(db, events);
        manager.keepalive = keepalive;
        manager.auth_policy = auth_policy;
        manager
    }

    /// Connects to `host_id` and opens an interactive shell.
    pub async fn connect(
        self: &Arc<Self>,
        host_id: &str,
        auth: &ConnectAuth,
        cols: u32,
        rows: u32,
        capabilities: TerminalCapabilities,
    ) -> Result<String, SshError> {
        let host = HostRepository::new(&self.db)
            .get(host_id)
            .map_err(|_| SshError::ConnectFailed)?
            .ok_or(SshError::HostNotFound)?;

        let cols = cols.clamp(1, MAX_TERMINAL_COLS);
        let rows = rows.clamp(1, MAX_TERMINAL_ROWS);

        // Authentication retry budget: checked before any network I/O.
        let now = Instant::now();
        {
            let mut trackers = self.lock_trackers();
            let tracker = trackers
                .entry(host.id.clone())
                .or_insert_with(|| AuthAttemptTracker::new(self.auth_policy));
            match tracker.check_retry_allowed(now) {
                Ok(()) => {}
                Err(AuthAttemptError::AttemptsExhausted) => {
                    // A new explicit connect after the budget was used up
                    // reports the block once and starts a fresh budget so
                    // the user is not locked out of a host forever.
                    tracker.reset();
                    return Err(SshError::AuthBlocked {
                        message: "too many failed attempts; start a new connection to try again"
                            .to_string(),
                    });
                }
                Err(AuthAttemptError::WaitNotElapsed { remaining_ms }) => {
                    return Err(SshError::AuthBlocked {
                        message: format!("please wait {remaining_ms} ms before trying again"),
                    });
                }
            }
        }

        let session_id = format!(
            "ssh-{}-{}",
            now_secs(),
            self.next_id.fetch_add(1, Ordering::Relaxed)
        );
        self.emit(SshEvent::State {
            session_id: session_id.clone(),
            state: "connecting".to_string(),
            reason: None,
            message: None,
        });

        let probe = HostKeyProbe::new();
        let handler = SshClientHandler::new(
            host.address.clone(),
            host.port,
            self.db.clone(),
            probe.clone(),
        );
        let config = Arc::new(build_client_config(self.keepalive));
        let target = (host.address.clone(), host.port);
        // Per-host connection profiles are not linked to hosts yet; use the
        // documented default timeout (candidate, OPEN_QUESTIONS Q-11).
        let connect_result = timeout(
            connect_timeout(DEFAULT_TIMEOUT_SECS),
            client::connect(config, target, handler),
        )
        .await;

        let mut handle = match connect_result {
            Err(_elapsed) => {
                return Err(self.fail_attempt(&session_id, host.id.as_str(), SshError::Timeout))
            }
            Ok(Ok(handle)) => handle,
            Ok(Err(_error)) => {
                let error = self.host_key_error(&session_id, &host, &probe);
                return Err(self.fail_attempt(&session_id, host.id.as_str(), error));
            }
        };

        // Host key was accepted by the handler; the probe MUST record a
        // Trusted observation. A missing observation means the trust gate
        // never ran, which is itself a rejection (no silent pass-through).
        if !matches!(probe.take(), Some(HostKeyObservation::Trusted(_))) {
            let error =
                SshError::HostKeyRejected("host key gate did not report a trusted key".to_string());
            return Err(self.fail_attempt(&session_id, host.id.as_str(), error));
        }

        self.emit(SshEvent::State {
            session_id: session_id.clone(),
            state: "authenticating".to_string(),
            reason: None,
            message: None,
        });

        if let Err(error) = self
            .authenticate(&mut handle, &host, auth, &session_id)
            .await
        {
            let error = self.record_auth_failure(&host.id, error);
            return Err(self.fail_attempt(&session_id, host.id.as_str(), error));
        }
        self.reset_auth_tracker(&host.id);

        let channel = match handle.channel_open_session().await {
            Ok(channel) => channel,
            Err(_) => {
                return Err(self.fail_attempt(&session_id, host.id.as_str(), SshError::Protocol))
            }
        };
        let term = terminal_name(capabilities);
        if channel
            .request_pty(false, term, cols, rows, 0, 0, &[])
            .await
            .is_err()
            || channel.request_shell(true).await.is_err()
        {
            return Err(self.fail_attempt(&session_id, host.id.as_str(), SshError::Protocol));
        }

        let (read_half, writer) = channel.split();
        let (commands, mut command_rx) =
            mpsc::channel::<SessionCommand>(CANDIDATE_INPUT_QUEUE_CAPACITY.max(1));
        let mut session = ConnectionSession::with_default_capacity();
        let _ = session.begin_connecting();
        let _ = session.begin_authenticating();
        let _ = session.mark_connected();
        let handle = Arc::new(TokioMutex::new(handle));
        self.lock_sessions().insert(
            session_id.clone(),
            ActiveSession {
                session,
                commands: commands.clone(),
                handle,
            },
        );
        self.emit(SshEvent::State {
            session_id: session_id.clone(),
            state: "connected".to_string(),
            reason: None,
            message: None,
        });

        let manager = Arc::clone(self);
        let task_session_id = session_id.clone();
        tokio::spawn(async move {
            let mut read_half = read_half;
            let writer = writer;
            loop {
                tokio::select! {
                    message = read_half.wait() => {
                        match message {
                            Some(ChannelMsg::Data { data }) => {
                                manager.emit_output(&task_session_id, &data);
                            }
                            Some(ChannelMsg::ExtendedData { data, .. }) => {
                                manager.emit_output(&task_session_id, &data);
                            }
                            Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                                manager.finish_session(&task_session_id, DisconnectReason::ConnectionLost);
                                break;
                            }
                            _ => {}
                        }
                    }
                    command = command_rx.recv() => {
                        match command {
                            Some(SessionCommand::Input(bytes)) => {
                                if writer.data_bytes(bytes).await.is_err() {
                                    manager.finish_session(&task_session_id, DisconnectReason::ConnectionLost);
                                    break;
                                }
                            }
                            Some(SessionCommand::Resize { cols, rows }) => {
                                if writer.window_change(cols, rows, 0, 0).await.is_err() {
                                    manager.finish_session(&task_session_id, DisconnectReason::ConnectionLost);
                                    break;
                                }
                            }
                            Some(SessionCommand::Close) => {
                                let _ = writer.close().await;
                                manager.finish_session(&task_session_id, DisconnectReason::UserInitiated);
                                break;
                            }
                            None => {
                                manager.finish_session(&task_session_id, DisconnectReason::ConnectionLost);
                                break;
                            }
                        }
                    }
                }
            }
        });

        Ok(session_id)
    }

    /// 一次性 SSH 连接测试（表单“测试连接”按钮）：直接向主机地址/端口发起
    /// SSH 握手与凭据认证，认证成功即断开。
    ///
    /// 与 [`Self::connect`] 的区别：使用临时探测处理器接受服务端公钥，**不
    /// 读取也不写入 `known_hosts`、不要求用户先信任指纹、不创建活动会话、
    /// 不发送会话事件**；仅用于验证网络可达与凭据有效。正常连接的主机密钥
    /// 门禁完全不受影响。
    pub async fn test_connection(
        self: &Arc<Self>,
        host_id: &str,
        auth: &ConnectAuth,
    ) -> Result<(), SshError> {
        let host = HostRepository::new(&self.db)
            .get(host_id)
            .map_err(|_| SshError::ConnectFailed)?
            .ok_or(SshError::HostNotFound)?;

        let config = Arc::new(build_client_config(self.keepalive));
        let connect_result = timeout(
            connect_timeout(DEFAULT_TIMEOUT_SECS),
            client::connect(config, (host.address.clone(), host.port), SshProbeHandler),
        )
        .await;
        let mut handle = match connect_result {
            Err(_) => return Err(SshError::Timeout),
            Ok(Err(_)) => return Err(SshError::ConnectFailed),
            Ok(Ok(handle)) => handle,
        };

        if let Err(error) = self
            .authenticate(&mut handle, &host, auth, "ssh-probe")
            .await
        {
            return Err(self.record_auth_failure(&host.id, error));
        }
        self.reset_auth_tracker(&host.id);
        Ok(())
    }

    /// 在同一 SSH 连接上打开一个只读 exec 通道并采集 stdout（不占用交互式
    /// PTY 会话，不污染终端输出）。仅用于查询终端当前目录与采样资源指标。
    async fn exec_capture(
        &self,
        session_id: &str,
        command: &str,
        max_bytes: usize,
        timeout_secs: u64,
    ) -> Result<String, SshError> {
        let handle = {
            let sessions = self.lock_sessions();
            let active = sessions.get(session_id).ok_or(SshError::SessionNotFound)?;
            Arc::clone(&active.handle)
        };
        let mut channel = {
            let guard = handle.lock().await;
            guard
                .channel_open_session()
                .await
                .map_err(|_| SshError::SessionEnded)?
        };
        if channel.exec(true, command).await.is_err() {
            return Err(SshError::SessionEnded);
        }
        let mut output: Vec<u8> = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(timeout_secs.max(1));
        loop {
            match tokio::time::timeout_at(deadline, channel.wait()).await {
                Err(_) => {
                    let _ = channel.close().await;
                    return Err(SshError::Timeout);
                }
                Ok(None) => break,
                Ok(Some(ChannelMsg::Data { data })) => {
                    if output.len() < max_bytes {
                        let take = (max_bytes - output.len()).min(data.len());
                        output.extend_from_slice(&data[..take]);
                    }
                }
                Ok(Some(ChannelMsg::Eof)) | Ok(Some(ChannelMsg::Close)) => break,
                Ok(Some(_)) => {}
            }
        }
        let _ = channel.close().await;
        Ok(String::from_utf8_lossy(&output).to_string())
    }

    /// 查询交互式 shell 的当前工作目录（只读 exec；无法确定时返回 None）。
    pub async fn current_dir(&self, session_id: &str) -> Result<Option<String>, SshError> {
        let raw = self
            .exec_capture(session_id, SHELL_CWD_SNIPPET, 4096, 4)
            .await?;
        Ok(normalize_cwd(&raw))
    }

    /// 采样远端主机资源指标（CPU/内存/磁盘/网络/负载/终端 cwd/延迟）。
    /// 远端不支持某项（如非 Linux 无 /proc）时对应字段为 None；延迟始终返回。
    pub async fn sample_metrics(&self, session_id: &str) -> Result<HostMetricsSample, SshError> {
        let started = Instant::now();
        let raw = self
            .exec_capture(session_id, &metrics_script(), 256 * 1024, 4)
            .await?;
        let mut sample = parse_metrics_output(&raw);
        sample.latency_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        Ok(sample)
    }

    /// Sends user input to a connected session through the bounded queue.
    pub fn send_input(&self, session_id: &str, data: Vec<u8>) -> Result<(), SshError> {
        if data.is_empty() {
            return Ok(());
        }
        let sessions = self.lock_sessions();
        let active = sessions.get(session_id).ok_or(SshError::SessionNotFound)?;
        if active.session.state().is_terminal() {
            return Err(SshError::SessionEnded);
        }
        if !active.session.state().accepts_input() {
            return Err(SshError::SessionEnded);
        }
        active
            .commands
            .try_send(SessionCommand::Input(data))
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => SshError::InputQueueFull,
                mpsc::error::TrySendError::Closed(_) => SshError::SessionEnded,
            })
    }

    /// Resizes the remote PTY (RT-07-24 transport side).
    pub fn resize(&self, session_id: &str, cols: u32, rows: u32) -> Result<(), SshError> {
        let cols = cols.clamp(1, MAX_TERMINAL_COLS);
        let rows = rows.clamp(1, MAX_TERMINAL_ROWS);
        let sessions = self.lock_sessions();
        let active = sessions.get(session_id).ok_or(SshError::SessionNotFound)?;
        if !active.session.state().accepts_input() {
            return Err(SshError::SessionEnded);
        }
        active
            .commands
            .try_send(SessionCommand::Resize { cols, rows })
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => SshError::InputQueueFull,
                mpsc::error::TrySendError::Closed(_) => SshError::SessionEnded,
            })
    }

    /// Closes a session at the user's request. Idempotent: closing an
    /// already-ended session is reported as `SessionEnded`.
    pub fn disconnect(&self, session_id: &str) -> Result<(), SshError> {
        let mut sessions = self.lock_sessions();
        // Take the session out of the map so it can be mutated and marked
        // terminal even when the command queue is full.
        let mut active = sessions
            .remove(session_id)
            .ok_or(SshError::SessionNotFound)?;
        if active.session.state().is_terminal() {
            // Already ended: put nothing back; report as ended.
            return Err(SshError::SessionEnded);
        }
        // A full command queue must not swallow the user's close request:
        // mark the session terminal immediately, then still try to deliver
        // Close so the transport loop exits cleanly.
        let _ = active.session.disconnect(DisconnectReason::UserInitiated);
        drop(sessions);
        let sent = active.commands.try_send(SessionCommand::Close).is_ok();
        // Re-insert as terminal only when Close could not be delivered;
        // otherwise the transport loop's Close handler will finish it.
        if !sent {
            self.finish_session(session_id, DisconnectReason::UserInitiated);
        } else {
            self.lock_sessions().insert(
                session_id.to_string(),
                ActiveSession {
                    session: active.session,
                    commands: active.commands,
                    handle: active.handle,
                },
            );
        }
        Ok(())
    }

    /// Delivers responses to the pending keyboard-interactive prompt.
    pub fn respond_auth_prompt(
        &self,
        session_id: &str,
        responses: Vec<String>,
    ) -> Result<(), SshError> {
        let sender = {
            let mut prompts = self
                .pending_prompts
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            prompts.remove(session_id)
        };
        match sender {
            Some(sender) => sender.send(responses).map_err(|_| SshError::SessionEnded),
            None => Err(SshError::SessionNotFound),
        }
    }

    /// Stores a host key the user explicitly confirmed after an
    /// `Unknown` decision. The fingerprint must match the one that was
    /// actually presented to the UI for this address/port (RT-06-05).
    pub fn trust_host_key(
        &self,
        address: &str,
        port: u16,
        algorithm: &str,
        fingerprint: &str,
    ) -> Result<(), SshError> {
        let pending = {
            let mut pending = self
                .pending_host_keys
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            pending.remove(&(address.to_string(), port))
        };
        let Some(PendingHostKey::Unknown { presented }) = pending else {
            return Err(SshError::HostKeyRejected(
                "no pending host key confirmation".to_string(),
            ));
        };
        if presented.algorithm != algorithm || presented.sha256 != fingerprint {
            return Err(SshError::HostKeyRejected(
                "fingerprint does not match the key that was presented".to_string(),
            ));
        }
        HostKeyRepository::new(&self.db)
            .trust_new(address, port, &presented, now_secs())
            .map_err(|error| SshError::HostKeyRejected(error.to_string()))
    }

    /// Forgets a pinned host key (explicit user action after a change).
    pub fn forget_host_key(&self, address: &str, port: u16) -> Result<(), SshError> {
        HostKeyRepository::new(&self.db)
            .forget(address, port)
            .map_err(|error| SshError::HostKeyRejected(error.to_string()))?;
        self.pending_host_keys
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&(address.to_string(), port));
        Ok(())
    }

    /// Current state label of a session (for diagnostics/tests).
    pub fn session_state(&self, session_id: &str) -> Option<String> {
        self.lock_sessions()
            .get(session_id)
            .map(|active| state_label(active.session.state()).to_string())
    }

    /// Number of live sessions (for tests).
    pub fn active_session_count(&self) -> usize {
        self.lock_sessions().len()
    }

    async fn authenticate<H: client::Handler<Error = russh::Error> + Send>(
        &self,
        handle: &mut client::Handle<H>,
        host: &Host,
        auth: &ConnectAuth,
        session_id: &str,
    ) -> Result<(), SshError> {
        let user = host.username.clone();
        match auth {
            ConnectAuth::Password { password } => {
                let result = handle
                    .authenticate_password(user, password.clone())
                    .await
                    .map_err(|_| SshError::Protocol)?;
                if result.success() {
                    Ok(())
                } else {
                    Err(SshError::AuthenticationFailed {
                        remaining_attempts: 0,
                    })
                }
            }
            ConnectAuth::KeyReference {
                key_path,
                passphrase,
            } => {
                let key_pair = russh::keys::load_secret_key(key_path, passphrase.as_deref())
                    .map_err(|_| SshError::KeyLoadFailed)?;
                let hash = handle
                    .best_supported_rsa_hash()
                    .await
                    .map_err(|_| SshError::Protocol)?
                    .flatten();
                let key = PrivateKeyWithHashAlg::new(Arc::new(key_pair), hash);
                let result = handle
                    .authenticate_publickey(user, key)
                    .await
                    .map_err(|_| SshError::Protocol)?;
                if result.success() {
                    Ok(())
                } else {
                    Err(SshError::AuthenticationFailed {
                        remaining_attempts: 0,
                    })
                }
            }
            ConnectAuth::Agent => authenticate_with_agent(handle, &user).await,
            ConnectAuth::KeyboardInteractive => {
                let mut response = handle
                    .authenticate_keyboard_interactive_start(user, None)
                    .await
                    .map_err(|_| SshError::Protocol)?;
                loop {
                    match response {
                        russh::client::KeyboardInteractiveAuthResponse::Success => return Ok(()),
                        russh::client::KeyboardInteractiveAuthResponse::Failure { .. } => {
                            return Err(SshError::AuthenticationFailed {
                                remaining_attempts: 0,
                            })
                        }
                        russh::client::KeyboardInteractiveAuthResponse::InfoRequest {
                            name,
                            instructions,
                            prompts,
                        } => {
                            let items: Vec<AuthPromptItem> = prompts
                                .iter()
                                .map(|prompt| AuthPromptItem {
                                    prompt: prompt.prompt.clone(),
                                    echo: prompt.echo,
                                })
                                .collect();
                            let (sender, receiver) = oneshot::channel();
                            self.pending_prompts
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                                .insert(session_id.to_string(), sender);
                            self.emit(SshEvent::AuthPrompt {
                                session_id: session_id.to_string(),
                                name,
                                instructions,
                                prompts: items,
                            });
                            let responses = match timeout(AUTH_PROMPT_TIMEOUT, receiver).await {
                                Ok(Ok(responses)) => responses,
                                _ => {
                                    self.pending_prompts
                                        .lock()
                                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                                        .remove(session_id);
                                    return Err(SshError::AuthenticationFailed {
                                        remaining_attempts: 0,
                                    });
                                }
                            };
                            response = handle
                                .authenticate_keyboard_interactive_respond(responses)
                                .await
                                .map_err(|_| SshError::Protocol)?;
                        }
                    }
                }
            }
        }
    }

    fn host_key_error(&self, session_id: &str, host: &Host, probe: &HostKeyProbe) -> SshError {
        match probe.take() {
            Some(HostKeyObservation::Unknown(presented)) => {
                self.pending_host_keys
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(
                        (host.address.clone(), host.port),
                        PendingHostKey::Unknown {
                            presented: presented.clone(),
                        },
                    );
                self.emit(SshEvent::HostKeyUnknown {
                    address: host.address.clone(),
                    port: host.port,
                    algorithm: presented.algorithm.clone(),
                    fingerprint: presented.sha256.clone(),
                });
                self.emit(SshEvent::State {
                    session_id: session_id.to_string(),
                    state: "failed".to_string(),
                    reason: Some(reason_code(DisconnectReason::HostKeyRejected).to_string()),
                    message: Some("host key not yet trusted".to_string()),
                });
                SshError::HostKeyUnknown {
                    algorithm: presented.algorithm,
                    fingerprint: presented.sha256,
                }
            }
            Some(HostKeyObservation::Changed { stored, presented }) => {
                self.pending_host_keys
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert((host.address.clone(), host.port), PendingHostKey::Changed);
                self.emit(SshEvent::HostKeyChanged {
                    address: host.address.clone(),
                    port: host.port,
                    stored_algorithm: stored.algorithm.clone(),
                    stored_fingerprint: stored.sha256.clone(),
                    presented_algorithm: presented.algorithm.clone(),
                    presented_fingerprint: presented.sha256.clone(),
                });
                self.emit(SshEvent::State {
                    session_id: session_id.to_string(),
                    state: "failed".to_string(),
                    reason: Some(reason_code(DisconnectReason::HostKeyRejected).to_string()),
                    message: Some("host key changed; connection blocked".to_string()),
                });
                SshError::HostKeyChanged {
                    stored_algorithm: stored.algorithm,
                    stored_fingerprint: stored.sha256,
                    presented_algorithm: presented.algorithm,
                    presented_fingerprint: presented.sha256,
                }
            }
            Some(HostKeyObservation::Rejected(reason)) => {
                self.emit(SshEvent::State {
                    session_id: session_id.to_string(),
                    state: "failed".to_string(),
                    reason: Some(reason_code(DisconnectReason::HostKeyRejected).to_string()),
                    message: Some("host key rejected".to_string()),
                });
                SshError::HostKeyRejected(reason)
            }
            Some(HostKeyObservation::Trusted(_)) | None => SshError::ConnectFailed,
        }
    }

    fn fail_attempt(&self, session_id: &str, _host_id: &str, error: SshError) -> SshError {
        let reason = match &error {
            SshError::Timeout => DisconnectReason::Timeout,
            SshError::AuthenticationFailed { .. } | SshError::AuthBlocked { .. } => {
                DisconnectReason::AuthenticationFailed
            }
            SshError::HostKeyUnknown { .. }
            | SshError::HostKeyChanged { .. }
            | SshError::HostKeyRejected(_) => DisconnectReason::HostKeyRejected,
            SshError::AgentUnavailable | SshError::KeyLoadFailed => {
                DisconnectReason::AuthenticationFailed
            }
            _ => DisconnectReason::ServerRejected,
        };
        self.emit(SshEvent::State {
            session_id: session_id.to_string(),
            state: "failed".to_string(),
            reason: Some(reason_code(reason).to_string()),
            message: Some(error.message()),
        });
        error
    }

    fn record_auth_failure(&self, host_id: &str, error: SshError) -> SshError {
        let now = Instant::now();
        let mut trackers = self.lock_trackers();
        let tracker = trackers
            .entry(host_id.to_string())
            .or_insert_with(|| AuthAttemptTracker::new(self.auth_policy));
        let _ = tracker.register_failure(now);
        let remaining = tracker.remaining_attempts();
        match error {
            SshError::AuthenticationFailed { .. } => {
                if tracker.is_exhausted() {
                    SshError::AuthBlocked {
                        message: "too many failed attempts; start a new connection to try again"
                            .to_string(),
                    }
                } else {
                    SshError::AuthenticationFailed {
                        remaining_attempts: remaining,
                    }
                }
            }
            other => other,
        }
    }

    fn reset_auth_tracker(&self, host_id: &str) {
        self.lock_trackers()
            .entry(host_id.to_string())
            .and_modify(|tracker| tracker.reset());
    }

    fn finish_session(&self, session_id: &str, reason: DisconnectReason) {
        let removed = self.lock_sessions().remove(session_id);
        let Some(mut active) = removed else {
            return;
        };
        let _ = active.session.disconnect(reason);
        self.pending_prompts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(session_id);
        let keeps = reason.keeps_terminal_content();
        self.emit(SshEvent::Disconnected {
            session_id: session_id.to_string(),
            reason: reason_code(reason).to_string(),
            message: reason.user_message().to_string(),
            keeps_terminal_content: keeps,
        });
    }

    fn emit_output(&self, session_id: &str, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        self.emit(SshEvent::Output {
            session_id: session_id.to_string(),
            data_base64: BASE64.encode(data),
        });
    }

    fn emit(&self, event: SshEvent) {
        self.events.emit(event);
    }

    fn lock_sessions(&self) -> std::sync::MutexGuard<'_, HashMap<String, ActiveSession>> {
        self.sessions
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_trackers(&self) -> std::sync::MutexGuard<'_, HashMap<String, AuthAttemptTracker>> {
        self.auth_trackers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Connects to the local SSH agent for the current platform and tries each
/// offered identity (RT-06-02: SSH Agent authentication).
///
/// Unix: `SSH_AUTH_SOCK`. Windows: OpenSSH agent named pipe (Windows 10+),
/// falling back to Pageant.
async fn authenticate_with_agent<H: client::Handler<Error = russh::Error> + Send>(
    handle: &mut client::Handle<H>,
    user: &str,
) -> Result<(), SshError> {
    #[cfg(unix)]
    {
        let mut agent = AgentClient::connect_env()
            .await
            .map_err(|_| SshError::AgentUnavailable)?;
        return authenticate_with_agent_client(handle, user, &mut agent).await;
    }
    #[cfg(windows)]
    {
        if let Ok(mut agent) = AgentClient::connect_named_pipe(r"\\.\pipe\openssh-ssh-agent").await
        {
            return authenticate_with_agent_client(handle, user, &mut agent).await;
        }
        let mut agent = AgentClient::connect_pageant()
            .await
            .map_err(|_| SshError::AgentUnavailable)?;
        return authenticate_with_agent_client(handle, user, &mut agent).await;
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (handle, user);
        Err(SshError::AgentUnavailable)
    }
}

/// Tries the identities exposed by an agent client until one authenticates.
async fn authenticate_with_agent_client<S, H>(
    handle: &mut client::Handle<H>,
    user: &str,
    agent: &mut AgentClient<S>,
) -> Result<(), SshError>
where
    S: russh::keys::agent::client::AgentStream + Send + Unpin,
    H: client::Handler<Error = russh::Error> + Send,
{
    let identities = agent
        .request_identities()
        .await
        .map_err(|_| SshError::AgentUnavailable)?;
    if identities.is_empty() {
        return Err(SshError::AgentUnavailable);
    }
    let rsa_hash = handle
        .best_supported_rsa_hash()
        .await
        .map_err(|_| SshError::Protocol)?
        .flatten();
    let mut last_error = SshError::AgentUnavailable;
    for identity in &identities {
        // Certificates are not accepted as host identity; skip agent-held
        // certificates rather than guessing.
        if !matches!(
            identity,
            russh::keys::agent::AgentIdentity::PublicKey { .. }
        ) {
            continue;
        }
        let public = identity.public_key().into_owned();
        let hash = if matches!(public.algorithm(), russh::keys::Algorithm::Rsa { .. }) {
            rsa_hash
        } else {
            None
        };
        match handle
            .authenticate_publickey_with(user.to_string(), public, hash, agent)
            .await
        {
            Ok(result) if result.success() => return Ok(()),
            Ok(_) => {
                last_error = SshError::AuthenticationFailed {
                    remaining_attempts: 0,
                };
            }
            Err(_) => {
                last_error = SshError::AgentUnavailable;
            }
        }
    }
    Err(last_error)
}

fn state_label(state: &ConnectionState) -> &'static str {
    match state {
        ConnectionState::Idle => "idle",
        ConnectionState::Connecting => "connecting",
        ConnectionState::Authenticating => "authenticating",
        ConnectionState::Connected => "connected",
        ConnectionState::Disconnected { .. } => "disconnected",
        ConnectionState::Failed { .. } => "failed",
    }
}

fn reason_code(reason: DisconnectReason) -> &'static str {
    match reason {
        DisconnectReason::UserInitiated => "user_initiated",
        DisconnectReason::ConnectionLost => "connection_lost",
        DisconnectReason::AuthenticationFailed => "authentication_failed",
        DisconnectReason::HostKeyRejected => "host_key_rejected",
        DisconnectReason::AlgorithmUnavailable => "algorithm_unavailable",
        DisconnectReason::Timeout => "timeout",
        DisconnectReason::ServerRejected => "server_rejected",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::keepalive::KeepaliveSchedule;
    use crate::security::host_key::{HostKeyFingerprint, TrustDecision};
    use crate::storage::HostRepository;
    use russh::keys::{Algorithm, PrivateKey};
    use russh::server::{
        self, Auth, ChannelOpenHandle, Msg as ServerMsg, Server as _, Session as ServerSession,
        VerifiedPublicKey,
    };
    use russh::{Channel, ChannelId, Pty};
    use std::net::SocketAddr;
    use std::sync::Mutex as StdMutex;

    #[derive(Default)]
    struct RecordingSink {
        events: StdMutex<Vec<SshEvent>>,
    }

    impl RecordingSink {
        fn snapshot(&self) -> Vec<SshEvent> {
            self.events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }
    }

    impl SessionEventSink for RecordingSink {
        fn emit(&self, event: SshEvent) {
            self.events
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(event);
        }
    }

    async fn wait_until<F: Fn(&[SshEvent]) -> bool>(
        sink: &RecordingSink,
        predicate: F,
        label: &str,
    ) -> Vec<SshEvent> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let snapshot = sink.snapshot();
            if predicate(&snapshot) {
                return snapshot;
            }
            if Instant::now() >= deadline {
                panic!("timed out waiting for {label}; events={snapshot:?}");
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    #[derive(Clone)]
    struct TestSshServer {
        password: &'static str,
        received: Arc<StdMutex<Vec<u8>>>,
    }

    impl server::Server for TestSshServer {
        type Handler = TestSshServer;
        fn new_client(&mut self, _peer: Option<SocketAddr>) -> Self {
            self.clone()
        }
        fn handle_session_error(&mut self, _error: <Self::Handler as server::Handler>::Error) {}
    }

    impl server::Handler for TestSshServer {
        type Error = russh::Error;

        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            if user == "deploy" && password == self.password {
                Ok(Auth::Accept)
            } else {
                Ok(Auth::reject())
            }
        }

        async fn auth_publickey(
            &mut self,
            _user: &str,
            _key: VerifiedPublicKey<'_>,
        ) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }

        async fn channel_open_session(
            &mut self,
            _channel: Channel<ServerMsg>,
            reply: ChannelOpenHandle,
            _session: &mut ServerSession,
        ) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn pty_request(
            &mut self,
            channel: ChannelId,
            _term: &str,
            _cols: u32,
            _rows: u32,
            _pw: u32,
            _ph: u32,
            _modes: &[(Pty, u32)],
            session: &mut ServerSession,
        ) -> Result<(), Self::Error> {
            let _ = session.channel_success(channel);
            Ok(())
        }

        async fn shell_request(
            &mut self,
            channel: ChannelId,
            session: &mut ServerSession,
        ) -> Result<(), Self::Error> {
            let _ = session.channel_success(channel);
            Ok(())
        }

        async fn data(
            &mut self,
            channel: ChannelId,
            data: &[u8],
            session: &mut ServerSession,
        ) -> Result<(), Self::Error> {
            self.received
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend_from_slice(data);
            let reply = format!("echo:{}", String::from_utf8_lossy(data)).into_bytes();
            session.data(channel, reply)?;
            Ok(())
        }
    }

    struct TestServer {
        addr: SocketAddr,
        host_key: PrivateKey,
        received: Arc<StdMutex<Vec<u8>>>,
    }

    async fn start_server(password: &'static str) -> TestServer {
        let host_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("host key");
        let received = Arc::new(StdMutex::new(Vec::new()));
        let config = Arc::new(russh::server::Config {
            inactivity_timeout: Some(Duration::from_secs(60)),
            auth_rejection_time: Duration::from_millis(5),
            auth_rejection_time_initial: Some(Duration::from_millis(0)),
            keys: vec![host_key.clone()],
            ..Default::default()
        });
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let mut server = TestSshServer {
            password,
            received: Arc::clone(&received),
        };
        tokio::spawn(async move {
            let _ = server.run_on_socket(config, &listener).await;
        });
        TestServer {
            addr,
            host_key,
            received,
        }
    }

    fn fingerprint_for(host_key: &PrivateKey) -> HostKeyFingerprint {
        let bytes = host_key.public_key().to_bytes().expect("key bytes");
        HostKeyFingerprint::from_key_blob("ssh-ed25519", &bytes).expect("fingerprint")
    }

    fn insert_host(db: &Database, port: u16) -> Host {
        let host = Host {
            id: "h-1".to_string(),
            name: "test".to_string(),
            group_id: None,
            address: "127.0.0.1".to_string(),
            port,
            username: "deploy".to_string(),
            tags_json: "[]".to_string(),
            credential_ref: None,
            favorite: false,
            last_connected_at: None,
            updated_at: 1,
        };
        HostRepository::new(db).insert(&host).expect("insert host");
        host
    }

    fn manager_for(db: Arc<Database>, sink: Arc<RecordingSink>) -> Arc<SshManager> {
        Arc::new(SshManager::with_policies(
            db,
            sink,
            KeepaliveSchedule::candidate_default(),
            AuthAttemptPolicy::new(3, Duration::from_millis(1), Duration::from_millis(5))
                .expect("test policy"),
        ))
    }

    fn password_auth() -> ConnectAuth {
        ConnectAuth::Password {
            password: "correct horse".to_string(),
        }
    }

    fn caps() -> TerminalCapabilities {
        TerminalCapabilities { colors_256: true }
    }

    #[tokio::test]
    async fn unknown_host_key_is_blocked_then_confirmed_then_connects() {
        let server = start_server("correct horse").await;
        let db = Arc::new(Database::open_in_memory().expect("db"));
        insert_host(&db, server.addr.port());
        let sink = Arc::new(RecordingSink::default());
        let manager = manager_for(db.clone(), sink.clone());

        // 1) First contact: handshake is rejected before authentication.
        let error = manager
            .connect("h-1", &password_auth(), 80, 24, caps())
            .await
            .expect_err("unknown key must block");
        let fingerprint = match error {
            SshError::HostKeyUnknown {
                algorithm,
                fingerprint,
            } => {
                assert_eq!(algorithm, "ssh-ed25519");
                assert!(fingerprint.starts_with("SHA256:"));
                fingerprint
            }
            other => panic!("expected HostKeyUnknown, got {other:?}"),
        };
        assert_eq!(manager.active_session_count(), 0);
        let events = sink.snapshot();
        assert!(
            events.iter().any(|event| matches!(
                event,
                SshEvent::HostKeyUnknown { address, port, .. }
                    if address == "127.0.0.1" && *port == server.addr.port()
            )),
            "UI must receive the presented fingerprint: {events:?}"
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, SshEvent::AuthPrompt { .. })),
            "no authentication prompt before host key trust"
        );
        assert_eq!(
            server
                .received
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .len(),
            0,
            "no data received before trust"
        );

        // 2) A confirmation with a different fingerprint is refused.
        let wrong = manager
            .trust_host_key(
                "127.0.0.1",
                server.addr.port(),
                "ssh-ed25519",
                "SHA256:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            )
            .expect_err("mismatched confirmation must be refused");
        assert!(matches!(wrong, SshError::HostKeyRejected(_)), "{wrong:?}");

        // 3) Confirming the exact presented key pins it, and the next
        //    attempt succeeds (password is now sent).
        //    NOTE: the mismatch above consumed the pending confirmation, so
        //    re-trigger the unknown decision first.
        let _ = manager
            .connect("h-1", &password_auth(), 80, 24, caps())
            .await
            .expect_err("still untrusted");
        manager
            .trust_host_key("127.0.0.1", server.addr.port(), "ssh-ed25519", &fingerprint)
            .expect("confirming the presented key succeeds");
        let session_id = manager
            .connect("h-1", &password_auth(), 80, 24, caps())
            .await
            .expect("trusted host connects");
        wait_until(
            &sink,
            |events| events.iter().any(|event| matches!(
                event,
                SshEvent::State { session_id: s, state, .. } if s == &session_id && state == "connected"
            )),
            "connected state",
        )
        .await;
        assert_eq!(
            manager.session_state(&session_id).as_deref(),
            Some("connected")
        );
        manager.disconnect(&session_id).expect("disconnect");
        drop(manager);
    }

    #[tokio::test]
    async fn trusted_host_streams_data_echoes_input_and_disconnect_is_terminal() {
        let server = start_server("correct horse").await;
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let host = insert_host(&db, server.addr.port());
        HostKeyRepository::new(&db)
            .trust_new(
                "127.0.0.1",
                host.port,
                &fingerprint_for(&server.host_key),
                1,
            )
            .expect("trust");
        let sink = Arc::new(RecordingSink::default());
        let manager = manager_for(db.clone(), sink.clone());

        let session_id = manager
            .connect("h-1", &password_auth(), 100, 30, caps())
            .await
            .expect("connect");
        wait_until(
            &sink,
            |events| {
                events.iter().any(|event| {
                    matches!(
                        event,
                        SshEvent::State { state, .. } if state == "connected"
                    )
                })
            },
            "connected",
        )
        .await;

        manager
            .send_input(&session_id, b"hello\n".to_vec())
            .expect("input queued");
        let events = wait_until(
            &sink,
            |events| {
                events
                    .iter()
                    .any(|event| matches!(event, SshEvent::Output { .. }))
            },
            "echo output",
        )
        .await;
        let output: Vec<u8> = events
            .iter()
            .filter_map(|event| match event {
                SshEvent::Output {
                    session_id: s,
                    data_base64,
                } if s == &session_id => Some(BASE64.decode(data_base64).expect("valid base64")),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(
            String::from_utf8_lossy(&output),
            "echo:hello\n",
            "server echo streamed back as base64 output"
        );
        assert_eq!(
            server
                .received
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .as_slice(),
            b"hello\n",
            "server received exactly what the user typed"
        );

        // User-initiated close: terminal state, content not kept, input
        // afterwards is refused (never replayed).
        manager.disconnect(&session_id).expect("disconnect");
        let events = wait_until(
            &sink,
            |events| {
                events.iter().any(|event| {
                    matches!(
                        event,
                        SshEvent::Disconnected { session_id: s, .. } if s == &session_id
                    )
                })
            },
            "disconnected",
        )
        .await;
        let disconnected = events
            .iter()
            .find_map(|event| match event {
                SshEvent::Disconnected {
                    session_id: s,
                    reason,
                    keeps_terminal_content,
                    ..
                } if s == &session_id => Some((reason.clone(), *keeps_terminal_content)),
                _ => None,
            })
            .expect("disconnect event");
        assert_eq!(disconnected.0, "user_initiated");
        assert!(!disconnected.1);
        assert_eq!(manager.active_session_count(), 0);
        let late = manager
            .send_input(&session_id, b"late\n".to_vec())
            .expect_err("input after close is refused");
        assert!(
            matches!(late, SshError::SessionNotFound | SshError::SessionEnded),
            "{late:?}"
        );
        // Reconnect requires a brand new session (no auto-reconnect).
        assert_eq!(
            manager.session_state(&session_id).as_deref(),
            None,
            "the ended session id is gone, not silently revived"
        );
    }

    #[tokio::test]
    async fn wrong_password_is_reported_and_budget_is_bounded() {
        let server = start_server("correct horse").await;
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let host = insert_host(&db, server.addr.port());
        HostKeyRepository::new(&db)
            .trust_new(
                "127.0.0.1",
                host.port,
                &fingerprint_for(&server.host_key),
                1,
            )
            .expect("trust");
        let sink = Arc::new(RecordingSink::default());
        let manager = manager_for(db.clone(), sink.clone());
        let wrong = ConnectAuth::Password {
            password: "wrong password".to_string(),
        };

        // Attempt 1 fails: 2 attempts remain (budget is 3 in this test).
        let first = manager
            .connect("h-1", &wrong, 80, 24, caps())
            .await
            .expect_err("wrong password");
        match first {
            SshError::AuthenticationFailed { remaining_attempts } => {
                assert_eq!(remaining_attempts, 2);
                assert!(first.message().contains("authentication failed"));
                assert!(!first.message().contains("wrong password"));
            }
            other => panic!("expected AuthenticationFailed, got {other:?}"),
        }
        // Immediate retry is refused by the wait policy.
        let too_soon = manager
            .connect("h-1", &wrong, 80, 24, caps())
            .await
            .expect_err("must wait");
        assert!(
            matches!(too_soon, SshError::AuthBlocked { .. }),
            "{too_soon:?}"
        );
        assert!(too_soon.message().contains("wait"));

        tokio::time::sleep(Duration::from_millis(10)).await;
        // Attempt 2 fails: 1 remains.
        match manager
            .connect("h-1", &wrong, 80, 24, caps())
            .await
            .expect_err("second failure")
        {
            SshError::AuthenticationFailed { remaining_attempts } => {
                assert_eq!(remaining_attempts, 1)
            }
            other => panic!("expected AuthenticationFailed, got {other:?}"),
        }

        tokio::time::sleep(Duration::from_millis(10)).await;
        // Attempt 3 uses up the budget.
        let exhausted = manager
            .connect("h-1", &wrong, 80, 24, caps())
            .await
            .expect_err("third failure exhausts");
        assert!(
            matches!(exhausted, SshError::AuthBlocked { .. }),
            "{exhausted:?}"
        );
        assert!(exhausted.message().contains("too many failed attempts"));

        // The next explicit attempt is refused once and resets the budget.
        let blocked = manager
            .connect("h-1", &wrong, 80, 24, caps())
            .await
            .expect_err("blocked after exhaustion");
        assert!(
            matches!(blocked, SshError::AuthBlocked { .. }),
            "{blocked:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
        // ...after which a fresh round starts with a full budget.
        match manager
            .connect("h-1", &wrong, 80, 24, caps())
            .await
            .expect_err("fresh round first failure")
        {
            SshError::AuthenticationFailed { remaining_attempts } => {
                assert_eq!(remaining_attempts, 2)
            }
            other => panic!("expected AuthenticationFailed, got {other:?}"),
        }
        assert_eq!(manager.active_session_count(), 0);

        // With the right password the counter resets and the session works.
        tokio::time::sleep(Duration::from_millis(10)).await;
        let session_id = manager
            .connect("h-1", &password_auth(), 80, 24, caps())
            .await
            .expect("correct password connects");
        wait_until(
            &sink,
            |events| {
                events.iter().any(|event| {
                    matches!(
                        event,
                        SshEvent::State { state, .. } if state == "connected"
                    )
                })
            },
            "connected after correct password",
        )
        .await;
        assert_eq!(
            manager.session_state(&session_id).as_deref(),
            Some("connected")
        );
        manager.disconnect(&session_id).expect("disconnect");
    }

    #[tokio::test]
    async fn changed_host_key_blocks_connection_and_forget_allows_reconfirmation() {
        let server = start_server("correct horse").await;
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let host = insert_host(&db, server.addr.port());
        // Pin a *different* key for this address/port, as if the server had
        // been trusted before its key changed.
        let other_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("key");
        let pinned = fingerprint_for(&other_key);
        HostKeyRepository::new(&db)
            .trust_new("127.0.0.1", host.port, &pinned, 1)
            .expect("pin old key");
        let sink = Arc::new(RecordingSink::default());
        let manager = manager_for(db.clone(), sink.clone());

        let error = manager
            .connect("h-1", &password_auth(), 80, 24, caps())
            .await
            .expect_err("changed key must block");
        match &error {
            SshError::HostKeyChanged {
                stored_fingerprint,
                presented_fingerprint,
                ..
            } => {
                assert_eq!(stored_fingerprint, &pinned.sha256);
                assert_ne!(presented_fingerprint, &pinned.sha256);
            }
            other => panic!("expected HostKeyChanged, got {other:?}"),
        }
        let events = sink.snapshot();
        assert!(
            events.iter().any(|event| matches!(
                event,
                SshEvent::HostKeyChanged { stored_fingerprint, presented_fingerprint, .. }
                    if stored_fingerprint == &pinned.sha256
                        && presented_fingerprint != &pinned.sha256
            )),
            "UI must see both fingerprints: {events:?}"
        );
        assert_eq!(manager.active_session_count(), 0);
        // The old pinned value is untouched.
        assert_eq!(
            HostKeyRepository::new(&db)
                .verify("127.0.0.1", host.port, &pinned)
                .expect("verify"),
            TrustDecision::Trusted,
            "a changed key must never overwrite the pinned value automatically"
        );

        // Explicit user action: forget the old key, then the next attempt
        // reports Unknown and can be confirmed.
        manager
            .forget_host_key("127.0.0.1", host.port)
            .expect("forget");
        let unknown = manager
            .connect("h-1", &password_auth(), 80, 24, caps())
            .await
            .expect_err("now unknown");
        assert!(
            matches!(unknown, SshError::HostKeyUnknown { .. }),
            "{unknown:?}"
        );
    }

    #[tokio::test]
    async fn key_reference_authentication_loads_the_key_only_from_its_path() {
        let server = start_server("correct horse").await;
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let host = insert_host(&db, server.addr.port());
        HostKeyRepository::new(&db)
            .trust_new(
                "127.0.0.1",
                host.port,
                &fingerprint_for(&server.host_key),
                1,
            )
            .expect("trust");
        let sink = Arc::new(RecordingSink::default());
        let manager = manager_for(db.clone(), sink.clone());

        let client_key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("key");
        let open_ssh = client_key
            .to_openssh(russh::keys::ssh_key::LineEnding::LF)
            .expect("encode openssh key");
        let key_path = std::env::temp_dir().join(format!(
            "auronex-test-key-{}-{}.ed25519",
            std::process::id(),
            server.addr.port()
        ));
        std::fs::write(&key_path, open_ssh.as_bytes()).expect("write test key");

        let session_id = manager
            .connect(
                "h-1",
                &ConnectAuth::KeyReference {
                    key_path: key_path.display().to_string(),
                    passphrase: None,
                },
                80,
                24,
                caps(),
            )
            .await
            .expect("public key auth connects");
        wait_until(
            &sink,
            |events| {
                events.iter().any(|event| {
                    matches!(
                        event,
                        SshEvent::State { state, .. } if state == "connected"
                    )
                })
            },
            "connected with key",
        )
        .await;
        assert_eq!(
            manager.session_state(&session_id).as_deref(),
            Some("connected")
        );
        manager.disconnect(&session_id).expect("disconnect");

        // A wrong path fails with a short reason and no key content leaks.
        let missing = manager
            .connect(
                "h-1",
                &ConnectAuth::KeyReference {
                    key_path: "/nonexistent/auronex/id_ed25519".to_string(),
                    passphrase: None,
                },
                80,
                24,
                caps(),
            )
            .await
            .expect_err("missing key path");
        assert!(matches!(missing, SshError::KeyLoadFailed), "{missing:?}");

        let _ = std::fs::remove_file(&key_path);
    }

    #[tokio::test]
    async fn connection_refused_is_reported_as_connect_failed() {
        // Bind then drop a listener to obtain a port with no server.
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        drop(listener);
        let db = Arc::new(Database::open_in_memory().expect("db"));
        let host = insert_host(&db, port);
        // Need a key to be pinned so the failure is the TCP connect, not
        // the host-key prompt. Any valid fingerprint works.
        let key = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).expect("key");
        HostKeyRepository::new(&db)
            .trust_new("127.0.0.1", host.port, &fingerprint_for(&key), 1)
            .expect("pin");
        let sink = Arc::new(RecordingSink::default());
        let manager = manager_for(db.clone(), sink.clone());
        let error = manager
            .connect("h-1", &password_auth(), 80, 24, caps())
            .await
            .expect_err("no server");
        assert!(matches!(error, SshError::ConnectFailed), "{error:?}");
        assert_eq!(manager.active_session_count(), 0);
    }

    #[test]
    fn parse_metrics_output_extracts_linux_proc_fields() {
        let raw = "@@stat\ncpu  100 0 50 800 50 0 0 0 0 0\n@@mem\nMemTotal:       16384000 kB\nMemAvailable:    8192000 kB\n@@disk\n/dev/sda1 102400 35840 66560 35% /\n@@net\nInter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo: 1000 1 0 0 0 0 0 0 1000 1 0 0 0 0 0 0\n  eth0: 2048 10 0 0 0 0 0 0 4096 20 0 0 0 0 0 0\n@@load\n0.34 0.28 0.25 1/123 4567\n@@cwd\n/data\n@@end\n";
        let sample = parse_metrics_output(raw);
        assert_eq!(sample.cpu_total, Some(1000));
        assert_eq!(sample.cpu_idle, Some(850));
        assert_eq!(sample.mem_total_kb, Some(16384000));
        assert_eq!(sample.mem_available_kb, Some(8192000));
        assert_eq!(sample.disk_total_kb, Some(102400));
        assert_eq!(sample.disk_used_kb, Some(35840));
        assert_eq!(sample.net_rx_bytes, Some(2048));
        assert_eq!(sample.net_tx_bytes, Some(4096));
        assert_eq!(sample.load1, Some(0.34));
        assert_eq!(sample.cwd.as_deref(), Some("/data"));
        assert_eq!(sample.latency_ms, 0);
    }

    #[test]
    fn parse_metrics_output_tolerates_missing_sections_and_bad_values() {
        let raw = "@@stat\n@@mem\n@@disk\nnot a df row\n@@net\n@@load\n@@cwd\n@@end\n";
        let sample = parse_metrics_output(raw);
        assert_eq!(sample.cpu_total, None);
        assert_eq!(sample.mem_total_kb, None);
        assert_eq!(sample.disk_total_kb, None);
        assert_eq!(sample.net_rx_bytes, None);
        assert_eq!(sample.load1, None);
        assert_eq!(sample.cwd, None);
    }

    #[test]
    fn normalize_cwd_accepts_absolute_paths_only() {
        assert_eq!(normalize_cwd("/data\n"), Some("/data".to_string()));
        assert_eq!(
            normalize_cwd("  /home/user  "),
            Some("/home/user".to_string())
        );
        assert_eq!(normalize_cwd("/data (deleted)"), Some("/data".to_string()));
        assert_eq!(normalize_cwd("relative/path"), None);
        assert_eq!(normalize_cwd(""), None);
    }

    #[test]
    fn metrics_script_reads_expected_proc_sources() {
        let script = metrics_script();
        for marker in [
            "@@stat",
            "/proc/stat",
            "@@mem",
            "/proc/meminfo",
            "@@disk",
            "df -Pk /",
            "@@net",
            "/proc/net/dev",
            "@@load",
            "/proc/loadavg",
            "@@cwd",
            "@@end",
        ] {
            assert!(script.contains(marker), "missing {marker}");
        }
    }
}
