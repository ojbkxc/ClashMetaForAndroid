//! In-process test-owned vault seam. NO OS vault, real credential input,
//! production authorization, arbitrary header, persistence or network client.
use super::{ensure, map_io, synthetic_gateway, FixtureClock, FixtureError};
use lxseek_rust_aigx_connector::{
    ApprovedRequest, CancelHandle, Cancellation, ExecutionClass, GatewayProfile, ReviewId,
    ReviewPreview, MAX_ATTEMPTS_PER_OWNER, MAX_REVIEW_MS,
};
use lxseek_rust_control::Counter;
use rustls::{ClientConnection, ProtocolVersion};
use std::{
    collections::BTreeSet,
    fmt,
    io::{self, Write},
    net::{SocketAddr, TcpStream},
    sync::{Arc, Mutex},
    time::Instant,
};

const MAX_HEADER: usize = 8192;
// Public fictitious fixture bytes, deliberately impossible to configure. There
// is no actual OS vault or real value admission in this module.
const FIXTURE_KEY: &str = "synthetic-fixture-only-not-a-real-key";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Pending,
    Claimed,
}
struct Active {
    review: ReviewId,
    expires: Counter,
    phase: Phase,
}
#[derive(Default)]
struct State {
    closed: bool,
    used: BTreeSet<ReviewId>,
    active: Option<Active>,
}
struct Inner {
    gateway: GatewayProfile,
    peer: SocketAddr,
    clock: FixtureClock,
    state: Mutex<State>,
}

/// Explicit fixture-only owner for a single reserved synthetic gateway,
/// account and key revision. No actual secret can be loaded or read. Revoking
/// is serialized with private nonblocking TLS writes. Dropping the owner
/// closes authority even if an outstanding grant still holds its Arc.
pub struct FixtureCredentialVault(Arc<Inner>);
impl fmt::Debug for FixtureCredentialVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FixtureCredentialVault(redacted; synthetic only)")
    }
}
impl FixtureCredentialVault {
    pub fn new(
        peer: SocketAddr,
        account_revision: Counter,
        credential_revision: Counter,
        clock: FixtureClock,
    ) -> Result<Self, FixtureError> {
        let gateway = synthetic_gateway(peer, account_revision, credential_revision)?;
        Ok(Self(Arc::new(Inner {
            gateway,
            peer,
            clock,
            state: Mutex::new(State::default()),
        })))
    }

    /// Separate explicit local *fixture* consent. Real disclosure still
    /// requires Connector.confirm and the actual private ApprovedRequest at
    /// dispatch. Preview/gateway mismatch, expired slot or repeated review
    /// fails closed. No production permission is minted here.
    pub fn approve_fixture_once(
        &self,
        preview: &ReviewPreview,
        expires: Counter,
    ) -> Result<FixtureCredentialGrant, FixtureError> {
        let now = self.0.clock.now();
        let cancel = preview.cancel_handle();
        if preview.class() != ExecutionClass::SyntheticFixture
            || preview.origin() != self.0.gateway.origin()
            || preview.model() != self.0.gateway.model()
            || preview.account() != self.0.gateway.vault_binding().account()
            || preview.account_revision() != self.0.gateway.vault_binding().account_revision()
            || cancel.is_cancelled()
            || expires > preview.expires_at_ms()
        {
            return Err(FixtureError::Unauthorized);
        }
        if expires <= now || expires.0 - now.0 > MAX_REVIEW_MS {
            return Err(FixtureError::Timeout);
        }
        let mut s = self
            .0
            .state
            .lock()
            .map_err(|_| FixtureError::Unauthorized)?;
        if s.closed || s.used.contains(&preview.id()) || s.used.len() >= MAX_ATTEMPTS_PER_OWNER {
            return Err(FixtureError::Unauthorized);
        }
        // An ordinarily expired lease cannot exhaust the active slot, but
        // cannot resurrect its old ID. Grant drop/retirement is exact.
        if s.active.as_ref().is_some_and(|a| now < a.expires) {
            return Err(FixtureError::Unauthorized);
        }
        s.used.insert(preview.id());
        s.active = Some(Active {
            review: preview.id(),
            expires,
            phase: Phase::Pending,
        });
        Ok(FixtureCredentialGrant {
            inner: Arc::clone(&self.0),
            review: preview.id(),
            cancel,
        })
    }

    /// Revoke current local fixture lease; a separate newly confirmed review
    /// is required for any later lease. Bytes already accepted by the socket
    /// or peer cannot be recalled. This is not remote credential revocation.
    pub fn revoke(&self) -> Result<(), FixtureError> {
        self.0
            .state
            .lock()
            .map_err(|_| FixtureError::Unauthorized)?
            .active = None;
        Ok(())
    }
}
impl Drop for FixtureCredentialVault {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.state.lock() {
            state.closed = true;
            state.active = None;
        }
    }
}

/// One owned lease to the strict fixture transport; no Clone, Deserialize,
/// raw key access, generic callback or public read method.
pub struct FixtureCredentialGrant {
    inner: Arc<Inner>,
    review: ReviewId,
    cancel: CancelHandle,
}
impl fmt::Debug for FixtureCredentialGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FixtureCredentialGrant(redacted; one review)")
    }
}
impl FixtureCredentialGrant {
    pub(super) fn peer(&self) -> SocketAddr {
        self.inner.peer
    }
    pub(super) fn gateway(&self) -> &GatewayProfile {
        &self.inner.gateway
    }
    pub(super) fn clock(&self) -> FixtureClock {
        self.inner.clock
    }

    fn state_check(&self, state: &State, phase: Phase) -> Result<(), FixtureError> {
        let active = state
            .active
            .as_ref()
            .filter(|a| a.review == self.review && a.phase == phase)
            .ok_or(FixtureError::Unauthorized)?;
        if state.closed {
            return Err(FixtureError::Unauthorized);
        }
        if self.cancel.is_cancelled() {
            return Err(FixtureError::Cancelled);
        }
        if self.inner.clock.now() >= active.expires {
            return Err(FixtureError::Timeout);
        }
        Ok(())
    }
    pub(super) fn check_pending(
        &self,
        request: &ApprovedRequest,
        cancel: &Cancellation<'_>,
    ) -> Result<(), FixtureError> {
        if !cancel.belongs_to(&self.cancel)
            || !request.matches_gateway(&self.inner.gateway)
            || request.method() != "POST"
            || request.path() != "/v1/chat/completions"
        {
            return Err(FixtureError::Unauthorized);
        }
        self.state_check(
            &*self
                .inner
                .state
                .lock()
                .map_err(|_| FixtureError::Unauthorized)?,
            Phase::Pending,
        )
    }
    pub(super) fn check_claimed(&self) -> Result<(), FixtureError> {
        self.state_check(
            &*self
                .inner
                .state
                .lock()
                .map_err(|_| FixtureError::Unauthorized)?,
            Phase::Claimed,
        )
    }
    /// Only the exact fixture's already WebPKI-authenticated TLS1.3
    /// connection (constructed/checked by parent) can stage the fixed HTTP
    /// request. Consume before the private plaintext writer. Hold the lock
    /// just across the nonblocking in-memory staging; no arbitrary callbacks.
    pub(super) fn stage_once(
        &self,
        request: &ApprovedRequest,
        cancel: &Cancellation<'_>,
        connection: &mut ClientConnection,
        socket: &TcpStream,
        until: Instant,
    ) -> Result<(), FixtureError> {
        self.check_pending(request, cancel)?;
        let mut state = self
            .inner
            .state
            .lock()
            .map_err(|_| FixtureError::Unauthorized)?;
        self.state_check(&state, Phase::Pending)?;
        ensure(until, cancel)?;
        if connection.is_handshaking()
            || connection.protocol_version() != Some(ProtocolVersion::TLSv1_3)
            || connection.alpn_protocol() != Some(b"http/1.1")
            || connection.peer_certificates().is_none_or(|v| v.is_empty())
            || socket.peer_addr().map_err(map_io)? != self.inner.peer
        {
            return Err(FixtureError::Tls);
        }
        state
            .active
            .as_mut()
            .ok_or(FixtureError::Unauthorized)?
            .phase = Phase::Claimed;
        // Fixed authorized sender grammar and fictitious key only. No value
        // escapes the trusted sender, no secret is returned/logged or stored.
        let mut bytes = format!(
            "POST /v1/chat/completions HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nAccept: application/json\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            request.origin().host(),request.origin().port(),FIXTURE_KEY,request.body().len()
        ).into_bytes();
        bytes.extend_from_slice(request.body());
        if bytes.len() > MAX_HEADER {
            return Err(FixtureError::Limit);
        }
        connection.writer().write_all(&bytes).map_err(map_io)
    }
    /// Serialize revocation against each single nonblocking write syscall.
    /// Never hold the lock over waiting/polling or reading the peer response.
    pub(super) fn flush_step(
        &self,
        connection: &mut ClientConnection,
        socket: &mut TcpStream,
        until: Instant,
        cancel: &Cancellation<'_>,
    ) -> Result<io::Result<usize>, FixtureError> {
        let state = self
            .inner
            .state
            .lock()
            .map_err(|_| FixtureError::Unauthorized)?;
        self.state_check(&state, Phase::Claimed)?;
        ensure(until, cancel)?;
        Ok(connection.write_tls(socket))
    }
    /// Linearization point for accepting a complete bounded fixture response.
    /// Revocation before this fence wins; revocation after it cannot undo an
    /// already accepted response. No grant survives acceptance.
    pub(super) fn complete_once(
        &self,
        until: Instant,
        cancel: &Cancellation<'_>,
    ) -> Result<(), FixtureError> {
        let mut state = self
            .inner
            .state
            .lock()
            .map_err(|_| FixtureError::Unauthorized)?;
        self.state_check(&state, Phase::Claimed)?;
        ensure(until, cancel)?;
        state.active = None;
        Ok(())
    }
    pub(super) fn retire(&self) {
        if let Ok(mut state) = self.inner.state.lock() {
            if state
                .active
                .as_ref()
                .is_some_and(|a| a.review == self.review)
            {
                state.active = None;
            }
        }
    }
}
impl Drop for FixtureCredentialGrant {
    fn drop(&mut self) {
        self.retire();
    }
}
