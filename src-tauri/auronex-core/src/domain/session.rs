//! SSH connection lifecycle (PRD §6 / RT-06-07, RT-06-10).
//!
//! The state machine makes the "never reconnect automatically" and
//! "never replay input" rules structural rather than a convention:
//! - `Disconnected` and `Failed` are terminal for a session id; moving
//!   back to `Connecting` requires a *new* session (a user action).
//! - Input may only be queued while `Connected`; after a drop the state
//!   refuses it, so nothing can be silently replayed.
//! - Each terminal session owns its own `ConnectionSession`, so one
//!   session's failure cannot affect another (RT-06-10).

use std::collections::VecDeque;

/// Reason a connection ended. Short, user-facing, no sensitive content.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisconnectReason {
    /// The user closed the session.
    UserInitiated,
    /// The network or peer closed the connection.
    ConnectionLost,
    /// Authentication was rejected by the server.
    AuthenticationFailed,
    /// The host key changed or was not accepted.
    HostKeyRejected,
    /// No acceptable shared algorithm (RT-06-01).
    AlgorithmUnavailable,
    /// The connect timeout elapsed.
    Timeout,
    /// The server rejected the connection.
    ServerRejected,
}

impl DisconnectReason {
    /// Whether terminal content should be kept on screen. Every
    /// non-user-initiated drop keeps it (RT-06-07).
    pub fn keeps_terminal_content(self) -> bool {
        !matches!(self, DisconnectReason::UserInitiated)
    }

    /// Short reason text for the status line.
    pub fn user_message(self) -> &'static str {
        match self {
            DisconnectReason::UserInitiated => "disconnected",
            DisconnectReason::ConnectionLost => "connection lost",
            DisconnectReason::AuthenticationFailed => "authentication failed",
            DisconnectReason::HostKeyRejected => "host key not trusted",
            DisconnectReason::AlgorithmUnavailable => "no secure algorithm in common",
            DisconnectReason::Timeout => "connection timed out",
            DisconnectReason::ServerRejected => "server rejected the connection",
        }
    }
}

/// Observable state of one SSH connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    /// No connection has been attempted for this session yet.
    Idle,
    /// TCP/SSH handshake in progress.
    Connecting,
    /// Host key verified; credentials being offered.
    Authenticating,
    /// Session is usable; input may be queued.
    Connected,
    /// The connection ended; terminal content is kept for display.
    Disconnected { reason: DisconnectReason },
    /// The attempt failed before becoming usable.
    Failed { reason: DisconnectReason },
}

impl ConnectionState {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            ConnectionState::Disconnected { .. } | ConnectionState::Failed { .. }
        )
    }

    pub fn accepts_input(&self) -> bool {
        matches!(self, ConnectionState::Connected)
    }
}

/// Why a transition was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionError {
    /// The session already ended; the user must open a new session
    /// (RT-06-07: no automatic reconnect).
    SessionEnded,
    /// The requested step does not follow from the current state.
    InvalidTransition,
    /// Input arrived after the connection ended; it is dropped rather than
    /// replayed.
    InputAfterDisconnect,
    /// The bounded input queue is full; the caller must report this to the
    /// user instead of dropping input silently (RT-07-17).
    InputQueueFull,
}

impl std::fmt::Display for TransitionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TransitionError::SessionEnded => {
                write!(f, "this session has ended; open a new session to reconnect")
            }
            TransitionError::InvalidTransition => {
                write!(f, "the requested step is not allowed in this state")
            }
            TransitionError::InputAfterDisconnect => {
                write!(
                    f,
                    "input was discarded because the session is not connected"
                )
            }
            TransitionError::InputQueueFull => {
                write!(f, "input queue is full; the input was not sent")
            }
        }
    }
}

impl std::error::Error for TransitionError {}

/// Bounded, ordered input queue for one connection (RT-07-17).
///
/// Order is preserved (FIFO) and capacity is fixed at construction; a full
/// queue reports `InputQueueFull` rather than dropping bytes.
///
/// **候选值待确认** (OPEN_QUESTIONS Q-10): the requirement only demands a
/// bound, not a specific number; 1,024 pending writes is a candidate.
pub const CANDIDATE_INPUT_QUEUE_CAPACITY: usize = 1_024;

/// One independent SSH connection with its own state and input queue.
///
/// Deliberately does **not** derive `Debug`: the queue holds raw terminal
/// input, which may contain passwords or tokens typed by the user and
/// must never be formatted into a log line. The manual impl below prints
/// only the state, the queue length and the capacity.
pub struct ConnectionSession {
    state: ConnectionState,
    input: VecDeque<Vec<u8>>,
    capacity: usize,
}

impl std::fmt::Debug for ConnectionSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionSession")
            .field("state", &self.state)
            .field("queued_input_len", &self.input.len())
            .field("capacity", &self.capacity)
            .finish()
    }
}

impl ConnectionSession {
    pub fn new(capacity: usize) -> Self {
        ConnectionSession {
            state: ConnectionState::Idle,
            input: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    pub fn with_default_capacity() -> Self {
        Self::new(CANDIDATE_INPUT_QUEUE_CAPACITY)
    }

    pub fn state(&self) -> &ConnectionState {
        &self.state
    }

    /// Begins a connection attempt. Only valid from `Idle`; a session that
    /// already ended cannot restart (RT-06-07), the user opens a new one.
    pub fn begin_connecting(&mut self) -> Result<(), TransitionError> {
        if self.state.is_terminal() {
            return Err(TransitionError::SessionEnded);
        }
        if self.state != ConnectionState::Idle {
            return Err(TransitionError::InvalidTransition);
        }
        self.state = ConnectionState::Connecting;
        Ok(())
    }

    /// Called once the host key has been verified.
    pub fn begin_authenticating(&mut self) -> Result<(), TransitionError> {
        if self.state != ConnectionState::Connecting {
            return Err(TransitionError::InvalidTransition);
        }
        self.state = ConnectionState::Authenticating;
        Ok(())
    }

    /// Called once authentication succeeded and the shell/PTY is ready.
    pub fn mark_connected(&mut self) -> Result<(), TransitionError> {
        if self.state != ConnectionState::Authenticating {
            return Err(TransitionError::InvalidTransition);
        }
        self.state = ConnectionState::Connected;
        Ok(())
    }

    /// Ends the session. Queued input is discarded, never replayed.
    pub fn disconnect(&mut self, reason: DisconnectReason) -> Result<(), TransitionError> {
        if self.state.is_terminal() {
            return Err(TransitionError::SessionEnded);
        }
        self.input.clear();
        self.state = if matches!(self.state, ConnectionState::Connected) {
            ConnectionState::Disconnected { reason }
        } else {
            ConnectionState::Failed { reason }
        };
        Ok(())
    }

    /// Queues user input in order. Refused unless `Connected`.
    pub fn queue_input(&mut self, bytes: Vec<u8>) -> Result<(), TransitionError> {
        if self.state.is_terminal() {
            return Err(TransitionError::InputAfterDisconnect);
        }
        if !self.state.accepts_input() {
            return Err(TransitionError::InvalidTransition);
        }
        if self.input.len() >= self.capacity {
            return Err(TransitionError::InputQueueFull);
        }
        self.input.push_back(bytes);
        Ok(())
    }

    /// Removes the next queued input in FIFO order.
    pub fn take_input(&mut self) -> Option<Vec<u8>> {
        self.input.pop_front()
    }

    pub fn queued_input_len(&self) -> usize {
        self.input.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected_session() -> ConnectionSession {
        let mut s = ConnectionSession::with_default_capacity();
        s.begin_connecting().expect("connect");
        s.begin_authenticating().expect("authenticate");
        s.mark_connected().expect("connected");
        s
    }

    #[test]
    fn happy_path_reaches_connected() {
        let mut s = ConnectionSession::with_default_capacity();
        assert_eq!(*s.state(), ConnectionState::Idle);
        s.begin_connecting().expect("connect");
        assert_eq!(*s.state(), ConnectionState::Connecting);
        s.begin_authenticating().expect("authenticate");
        assert_eq!(*s.state(), ConnectionState::Authenticating);
        s.mark_connected().expect("connected");
        assert_eq!(*s.state(), ConnectionState::Connected);
        assert!(s.state().accepts_input());
        assert!(!s.state().is_terminal());
    }

    #[test]
    fn steps_must_follow_in_order() {
        let mut s = ConnectionSession::with_default_capacity();
        // Cannot authenticate or mark connected straight from Idle.
        assert_eq!(
            s.begin_authenticating(),
            Err(TransitionError::InvalidTransition)
        );
        assert_eq!(s.mark_connected(), Err(TransitionError::InvalidTransition));
        s.begin_connecting().expect("connect");
        // Cannot skip authentication.
        assert_eq!(s.mark_connected(), Err(TransitionError::InvalidTransition));
        // Cannot start connecting twice.
        assert_eq!(
            s.begin_connecting(),
            Err(TransitionError::InvalidTransition)
        );
    }

    #[test]
    fn ended_session_cannot_reconnect_automatically() {
        let mut s = connected_session();
        s.disconnect(DisconnectReason::ConnectionLost)
            .expect("disconnect");
        assert_eq!(
            s.begin_connecting(),
            Err(TransitionError::SessionEnded),
            "a dropped session must not restart on its own (RT-06-07)"
        );

        let mut f = ConnectionSession::with_default_capacity();
        f.begin_connecting().expect("connect");
        f.disconnect(DisconnectReason::Timeout).expect("fail");
        assert_eq!(f.begin_connecting(), Err(TransitionError::SessionEnded));
    }

    #[test]
    fn input_after_disconnect_is_discarded_not_replayed() {
        let mut s = connected_session();
        s.queue_input(b"echo hi\n".to_vec()).expect("queue");
        s.disconnect(DisconnectReason::ConnectionLost)
            .expect("disconnect");
        assert_eq!(s.queued_input_len(), 0, "queued input is discarded");
        assert_eq!(
            s.queue_input(b"late\n".to_vec()),
            Err(TransitionError::InputAfterDisconnect)
        );
        assert_eq!(s.queued_input_len(), 0);
        assert_eq!(s.take_input(), None, "nothing is replayed on reconnect");
    }

    #[test]
    fn input_before_connected_is_refused() {
        let mut s = ConnectionSession::with_default_capacity();
        assert_eq!(
            s.queue_input(b"x".to_vec()),
            Err(TransitionError::InvalidTransition)
        );
        s.begin_connecting().expect("connect");
        assert_eq!(
            s.queue_input(b"x".to_vec()),
            Err(TransitionError::InvalidTransition)
        );
        s.begin_authenticating().expect("authenticate");
        assert_eq!(
            s.queue_input(b"x".to_vec()),
            Err(TransitionError::InvalidTransition)
        );
        assert_eq!(s.queued_input_len(), 0);
    }

    #[test]
    fn input_queue_preserves_fifo_order() {
        let mut s = connected_session();
        s.queue_input(b"first".to_vec()).expect("queue 1");
        s.queue_input(b"second".to_vec()).expect("queue 2");
        s.queue_input(b"third".to_vec()).expect("queue 3");
        assert_eq!(s.queued_input_len(), 3);
        assert_eq!(s.take_input(), Some(b"first".to_vec()));
        assert_eq!(s.take_input(), Some(b"second".to_vec()));
        assert_eq!(s.take_input(), Some(b"third".to_vec()));
        assert_eq!(s.take_input(), None);
        assert_eq!(s.queued_input_len(), 0);
    }

    #[test]
    fn full_input_queue_reports_instead_of_dropping() {
        let mut s = ConnectionSession::new(2);
        s.begin_connecting().expect("connect");
        s.begin_authenticating().expect("authenticate");
        s.mark_connected().expect("connected");
        s.queue_input(b"a".to_vec()).expect("queue a");
        s.queue_input(b"b".to_vec()).expect("queue b");
        assert_eq!(
            s.queue_input(b"c".to_vec()),
            Err(TransitionError::InputQueueFull),
            "a full queue must report, not silently drop (RT-07-17)"
        );
        // Refused input did not displace anything already queued.
        assert_eq!(s.queued_input_len(), 2);
        assert_eq!(s.take_input(), Some(b"a".to_vec()));
        assert_eq!(s.take_input(), Some(b"b".to_vec()));
    }

    #[test]
    fn zero_capacity_is_clamped_to_one() {
        let mut s = ConnectionSession::new(0);
        s.begin_connecting().expect("connect");
        s.begin_authenticating().expect("authenticate");
        s.mark_connected().expect("connected");
        s.queue_input(b"a".to_vec()).expect("queue a");
        assert_eq!(
            s.queue_input(b"b".to_vec()),
            Err(TransitionError::InputQueueFull)
        );
    }

    #[test]
    fn failure_before_connect_is_reported_as_failed_state() {
        let mut s = ConnectionSession::with_default_capacity();
        s.begin_connecting().expect("connect");
        s.disconnect(DisconnectReason::HostKeyRejected)
            .expect("fail");
        assert_eq!(
            *s.state(),
            ConnectionState::Failed {
                reason: DisconnectReason::HostKeyRejected
            },
            "a failure before the session was usable is not a disconnect"
        );
        assert!(s.state().is_terminal());
        assert!(!s.state().accepts_input());
    }

    #[test]
    fn drop_after_connect_keeps_content_and_reports_reason() {
        let mut s = connected_session();
        s.disconnect(DisconnectReason::ConnectionLost)
            .expect("disconnect");
        assert_eq!(
            *s.state(),
            ConnectionState::Disconnected {
                reason: DisconnectReason::ConnectionLost
            }
        );
        assert!(
            DisconnectReason::ConnectionLost.keeps_terminal_content(),
            "an unexpected drop keeps terminal content on screen (RT-06-07)"
        );
        assert!(s.state().is_terminal());
    }

    #[test]
    fn user_initiated_close_does_not_need_content_kept() {
        let mut s = connected_session();
        s.disconnect(DisconnectReason::UserInitiated)
            .expect("disconnect");
        assert_eq!(
            *s.state(),
            ConnectionState::Disconnected {
                reason: DisconnectReason::UserInitiated
            }
        );
        assert!(!DisconnectReason::UserInitiated.keeps_terminal_content());
    }

    #[test]
    fn disconnect_is_not_repeatable() {
        let mut s = connected_session();
        s.disconnect(DisconnectReason::UserInitiated)
            .expect("disconnect");
        assert_eq!(
            s.disconnect(DisconnectReason::ConnectionLost),
            Err(TransitionError::SessionEnded)
        );
        assert_eq!(
            *s.state(),
            ConnectionState::Disconnected {
                reason: DisconnectReason::UserInitiated
            },
            "the first reason is preserved"
        );
    }

    #[test]
    fn sessions_are_isolated_from_each_other() {
        let mut a = connected_session();
        let mut b = connected_session();
        a.disconnect(DisconnectReason::ConnectionLost)
            .expect("disconnect a");
        assert!(a.state().is_terminal());
        assert_eq!(*b.state(), ConnectionState::Connected);
        b.queue_input(b"still works".to_vec())
            .expect("b is unaffected");
        assert_eq!(b.take_input(), Some(b"still works".to_vec()));
    }

    #[test]
    fn every_reason_has_a_short_message() {
        let reasons = [
            DisconnectReason::UserInitiated,
            DisconnectReason::ConnectionLost,
            DisconnectReason::AuthenticationFailed,
            DisconnectReason::HostKeyRejected,
            DisconnectReason::AlgorithmUnavailable,
            DisconnectReason::Timeout,
            DisconnectReason::ServerRejected,
        ];
        for reason in reasons {
            let message = reason.user_message();
            assert!(!message.is_empty(), "{reason:?} needs a message");
            assert!(
                message.len() <= 40,
                "{reason:?} message is too long for a status line"
            );
            assert_eq!(
                message,
                message.to_lowercase(),
                "{reason:?} message should be a short status phrase"
            );
        }
        assert_ne!(
            DisconnectReason::ConnectionLost.user_message(),
            DisconnectReason::Timeout.user_message(),
            "distinct reasons need distinct text"
        );
    }

    #[test]
    fn transition_errors_explain_themselves() {
        let errors = [
            TransitionError::SessionEnded,
            TransitionError::InvalidTransition,
            TransitionError::InputAfterDisconnect,
            TransitionError::InputQueueFull,
        ];
        for error in errors {
            let text = error.to_string();
            assert!(!text.is_empty(), "{error:?} needs text");
            assert!(
                !text.contains("password") && !text.contains("secret"),
                "error text must not mention credentials"
            );
        }
    }

    #[test]
    fn debug_output_never_contains_queued_input_bytes() {
        let mut s = connected_session();
        let secret = b"hunter2-SECRET-token-xyz".to_vec();
        s.queue_input(secret.clone()).expect("queue");
        let rendered = format!("{s:?}");
        assert!(
            !rendered.contains("SECRET"),
            "queued terminal input must never appear in Debug output: {rendered}"
        );
        assert!(
            !rendered.contains("hunter2"),
            "queued terminal input must never appear in Debug output: {rendered}"
        );
        assert!(
            rendered.contains("queued_input_len: 1"),
            "Debug should still report the queue length: {rendered}"
        );
        assert!(rendered.contains("Connected"), "{rendered}");
    }

    #[test]
    fn candidate_input_queue_capacity_is_bounded_and_documented() {
        const {
            assert!(
                CANDIDATE_INPUT_QUEUE_CAPACITY >= 1,
                "the queue must accept at least one write"
            );
            assert!(
                CANDIDATE_INPUT_QUEUE_CAPACITY <= 65_536,
                "the queue bound must stay small enough to bound memory"
            );
        }
        let s = ConnectionSession::with_default_capacity();
        assert!(
            format!("{s:?}").contains(&format!("capacity: {CANDIDATE_INPUT_QUEUE_CAPACITY}")),
            "default capacity comes from the candidate constant"
        );
    }
}
