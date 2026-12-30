//! Pure, non-authorizing IPv4/IPv6 destination policy and exact numeric peer
//! continuity checks for a *future* real AIGX host. No sockets, DNS resolution,
//! keychain, user approval, TLS handshake, transport proof or external actions.
//! Never use a successful geometry check as VerifiedHttps evidence.
use lxseek_rust_aigx_connector::{
    DisclosureApprovalId, GatewayProfile, HttpsOrigin, ReviewId, VaultBinding, MAX_REVIEW_MS,
};
use lxseek_rust_control::Counter;
use std::{
    collections::BTreeSet,
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
};

pub const MAX_DNS_ANSWERS: usize = 8;
pub const MAX_DNS_ALIASES: usize = 8;
pub const MAX_DNS_FRESHNESS_MS: u64 = 30_000;
pub const MAX_PLATFORM_DENIES: usize = 32;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicyError {
    InvalidConfiguration,
    Blocked,
    Limit,
    Expired,
    Stale,
    PeerMismatch,
    VaultMismatch,
}
impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for PolicyError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddressCategory {
    PublicCandidate,
    PrivateSelfHostedCandidate,
    BlockedSpecial,
}
fn mask4(bits: u8) -> u32 {
    if bits == 0 {
        0
    } else {
        u32::MAX << (32 - bits)
    }
}
fn mask6(bits: u8) -> u128 {
    if bits == 0 {
        0
    } else {
        u128::MAX << (128 - bits)
    }
}
fn in4(addr: Ipv4Addr, net: Ipv4Addr, bits: u8) -> bool {
    u32::from(addr) & mask4(bits) == u32::from(net) & mask4(bits)
}
fn in6(addr: Ipv6Addr, net: Ipv6Addr, bits: u8) -> bool {
    u128::from(addr) & mask6(bits) == u128::from(net) & mask6(bits)
}

/// Conservative public-web candidate list, not a reachability claim: exclude
/// every special-use registry range (even globally reachable special anycast),
/// translation/tunnelling, multicast/reserved and known cloud service IPs.
/// Real host must also capture actual platform route/egress policy, never
/// assume an unlisted address is a safe public Internet destination.
pub fn address_category(ip: IpAddr) -> AddressCategory {
    use AddressCategory::*;
    match ip {
        IpAddr::V4(a) => {
            let v = Ipv4Addr::new;
            if a == v(168, 63, 129, 16) {
                return BlockedSpecial;
            } // Azure platform virtual address
            if [
                (v(10, 0, 0, 0), 8),
                (v(172, 16, 0, 0), 12),
                (v(192, 168, 0, 0), 16),
            ]
            .iter()
            .any(|(n, b)| in4(a, *n, *b))
            {
                return PrivateSelfHostedCandidate;
            }
            if [
                (v(0, 0, 0, 0), 8),
                (v(100, 64, 0, 0), 10),
                (v(127, 0, 0, 0), 8),
                (v(169, 254, 0, 0), 16),
                (v(192, 0, 0, 0), 24),
                (v(192, 0, 2, 0), 24),
                (v(192, 31, 196, 0), 24),
                (v(192, 52, 193, 0), 24),
                (v(192, 88, 99, 0), 24),
                (v(192, 175, 48, 0), 24),
                (v(198, 18, 0, 0), 15),
                (v(198, 51, 100, 0), 24),
                (v(203, 0, 113, 0), 24),
                (v(224, 0, 0, 0), 3),
            ]
            .iter()
            .any(|(n, b)| in4(a, *n, *b))
            {
                BlockedSpecial
            } else {
                PublicCandidate
            }
        }
        IpAddr::V6(a) => {
            let v = Ipv6Addr::new;
            if a == v(0xfd00, 0xec2, 0, 0, 0, 0, 0, 0x254) {
                return BlockedSpecial;
            } // AWS IMDS IPv6
              // RFC4193 locally-assigned FD/8 only. FC/8 remains unavailable.
            if in6(a, v(0xfd00, 0, 0, 0, 0, 0, 0, 0), 8) {
                return PrivateSelfHostedCandidate;
            }
            if !in6(a, v(0x2000, 0, 0, 0, 0, 0, 0, 0), 3) {
                return BlockedSpecial;
            }
            if [
                (v(0x2001, 0, 0, 0, 0, 0, 0, 0), 23),
                (v(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32),
                (v(0x2002, 0, 0, 0, 0, 0, 0, 0), 16),
                (v(0x2620, 0x4f, 0x8000, 0, 0, 0, 0, 0), 48),
                (v(0x3fff, 0, 0, 0, 0, 0, 0, 0), 20),
            ]
            .iter()
            .any(|(n, b)| in6(a, *n, *b))
            {
                BlockedSpecial
            } else {
                PublicCandidate
            }
        }
    }
}

/// Additional exact platform-owned blocked CIDR, not a user exception that
/// weakens special-address restrictions. Supports deny-all /0 deliberately.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BlockedPrefix {
    network: IpAddr,
    bits: u8,
}
impl fmt::Debug for BlockedPrefix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BlockedPrefix(redacted)")
    }
}
impl BlockedPrefix {
    pub fn from_host_cidr(network: IpAddr, bits: u8) -> Result<Self, PolicyError> {
        let valid = match network {
            IpAddr::V4(n) => bits <= 32 && (u32::from(n) & mask4(bits)) == u32::from(n),
            IpAddr::V6(n) => bits <= 128 && (u128::from(n) & mask6(bits)) == u128::from(n),
        };
        if !valid {
            return Err(PolicyError::InvalidConfiguration);
        }
        Ok(Self { network, bits })
    }
    fn contains(self, ip: IpAddr) -> bool {
        match (self.network, ip) {
            (IpAddr::V4(n), IpAddr::V4(a)) => in4(a, n, self.bits),
            (IpAddr::V6(n), IpAddr::V6(a)) => in6(a, n, self.bits),
            _ => false,
        }
    }
}
/// Shape of actual platform/network-policy deny readback. Not proof the
/// operating system was queried. Future real host must fail closed if that
/// authority cannot supply a current revision and complete deny policy.
#[derive(Clone, PartialEq, Eq)]
pub struct PlatformDeny {
    revision: Counter,
    prefixes: BTreeSet<BlockedPrefix>,
}
impl fmt::Debug for PlatformDeny {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PlatformDeny(revision bound)")
    }
}
impl PlatformDeny {
    pub fn from_host_snapshot(
        revision: Counter,
        prefixes: &[BlockedPrefix],
    ) -> Result<Self, PolicyError> {
        if revision.0 == 0 {
            return Err(PolicyError::InvalidConfiguration);
        }
        if prefixes.len() > MAX_PLATFORM_DENIES {
            return Err(PolicyError::Limit);
        }
        let set: BTreeSet<_> = prefixes.iter().copied().collect();
        if set.len() != prefixes.len() {
            return Err(PolicyError::InvalidConfiguration);
        }
        Ok(Self {
            revision,
            prefixes: set,
        })
    }
    fn denies(&self, ip: IpAddr) -> bool {
        self.prefixes.iter().any(|n| n.contains(ip))
    }
}
macro_rules! opaque {
    ($name:ident) => {
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub struct $name([u8; 16]);
        impl $name {
            pub fn from_host(nonce: [u8; 16]) -> Result<Self, PolicyError> {
                if nonce == [0; 16] {
                    Err(PolicyError::InvalidConfiguration)
                } else {
                    Ok(Self(nonce))
                }
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(opaque)"))
            }
        }
    };
}
opaque!(PrivateReviewId);
opaque!(ResolverEpoch);

fn acceptable_dns_name(origin: &HttpsOrigin) -> bool {
    // Existing canonical origin rejects literal IPs/localhost/internal names.
    // Keep reserved-use suffixes and known fixture-only DNS names out of the
    // future production policy, no resolver search/fallback to such names.
    let host = origin.host();
    ![
        "localhost",
        "local",
        "internal",
        "lan",
        "invalid",
        "test",
        "example",
        "onion",
        "arpa",
        "example.com",
        "example.net",
        "example.org",
    ]
    .iter()
    .any(|suffix| {
        host == *suffix
            || host
                .strip_suffix(suffix)
                .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

/// Dedicated *shape* of a separately recorded local explicit private-host
/// approval, distinct from ordinary AIGX disclosure approval. Must be minted
/// only by actual trusted UI/host after showing precise origin, private pins,
/// gateway/vault revisions, risk and expiry. Shape validation alone is NOT
/// user approval and there is no approval persistence or wire parser here.
#[derive(Clone, PartialEq, Eq)]
pub struct PrivateReviewShape {
    gateway: GatewayProfile,
    policy_revision: Counter,
    platform: PlatformDeny,
    id: PrivateReviewId,
    expires: Counter,
    pins: BTreeSet<IpAddr>,
}
impl fmt::Debug for PrivateReviewShape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PrivateReviewShape(precise host-only pins)")
    }
}
impl PrivateReviewShape {
    pub fn from_host_review(
        gateway: GatewayProfile,
        policy_revision: Counter,
        platform: &PlatformDeny,
        id: PrivateReviewId,
        expires: Counter,
        pins: &[IpAddr],
    ) -> Result<Self, PolicyError> {
        if policy_revision.0 == 0 || expires.0 == 0 || !acceptable_dns_name(gateway.origin()) {
            return Err(PolicyError::InvalidConfiguration);
        }
        if pins.is_empty() || pins.len() > MAX_DNS_ANSWERS {
            return Err(PolicyError::Limit);
        }
        if pins.iter().any(|p| {
            address_category(*p) != AddressCategory::PrivateSelfHostedCandidate
                || platform.denies(*p)
        }) {
            return Err(PolicyError::Blocked);
        }
        let approved: BTreeSet<_> = pins.iter().copied().collect();
        if approved.len() != pins.len() {
            return Err(PolicyError::InvalidConfiguration);
        }
        Ok(Self {
            gateway,
            policy_revision,
            platform: platform.clone(),
            id,
            expires,
            pins: approved,
        })
    }
}
#[derive(Clone, PartialEq, Eq)]
enum Mode {
    PublicDefault,
    PrivateSelfHosted(Arc<PrivateReviewShape>),
}
/// Configuration snapshot, not network admission or proof of permissions.
/// It must be read from the single trusted native policy/config authorities.
/// Never constructed using guest network fields or untrusted DNS claims.
#[derive(Clone, PartialEq, Eq)]
pub struct DestinationPolicy {
    gateway: GatewayProfile,
    revision: Counter,
    platform: PlatformDeny,
    mode: Mode,
}
impl fmt::Debug for DestinationPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DestinationPolicy(host-owned exact shape)")
    }
}
impl DestinationPolicy {
    pub fn public_default(
        gateway: GatewayProfile,
        revision: Counter,
        platform: PlatformDeny,
    ) -> Result<Self, PolicyError> {
        if revision.0 == 0 || !acceptable_dns_name(gateway.origin()) {
            return Err(PolicyError::InvalidConfiguration);
        }
        Ok(Self {
            gateway,
            revision,
            platform,
            mode: Mode::PublicDefault,
        })
    }
    pub fn explicit_private(
        gateway: GatewayProfile,
        revision: Counter,
        platform: PlatformDeny,
        review: PrivateReviewShape,
    ) -> Result<Self, PolicyError> {
        if revision.0 == 0
            || !acceptable_dns_name(gateway.origin())
            || review.gateway != gateway
            || review.policy_revision != revision
            || review.platform != platform
        {
            return Err(PolicyError::Stale);
        }
        if review.pins.iter().any(|p| platform.denies(*p)) {
            return Err(PolicyError::Blocked);
        }
        Ok(Self {
            gateway,
            revision,
            platform,
            mode: Mode::PrivateSelfHosted(Arc::new(review)),
        })
    }
    fn deadline(&self, now: Counter, other: Counter) -> Result<Counter, PolicyError> {
        let expiry = match &self.mode {
            Mode::PublicDefault => other,
            Mode::PrivateSelfHosted(r) => other.min(r.expires),
        };
        if now >= expiry {
            Err(PolicyError::Expired)
        } else {
            Ok(expiry)
        }
    }
    fn permits(&self, ip: IpAddr) -> bool {
        if self.platform.denies(ip) {
            return false;
        }
        match &self.mode {
            Mode::PublicDefault => address_category(ip) == AddressCategory::PublicCandidate,
            Mode::PrivateSelfHosted(r) => {
                address_category(ip) == AddressCategory::PrivateSelfHostedCandidate
                    && r.pins.contains(&ip)
            }
        }
    }
}

/// One complete, bounded A/AAAA result from the actual host resolver for the
/// exact supplied origin, including all alias-chain/final results assessed by
/// that resolver. No DNS lookup or DNSSEC/trust claim here. New lookups must
/// have fresh epochs; never silently truncate or replace a result set.
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedObservation {
    origin: HttpsOrigin,
    epoch: ResolverEpoch,
    resolved_at: Counter,
    expires: Counter,
    aliases: Vec<HttpsOrigin>,
    addresses: BTreeSet<SocketAddr>,
}
impl fmt::Debug for ResolvedObservation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResolvedObservation(exact set, redacted)")
    }
}
impl ResolvedObservation {
    pub fn from_host_resolver(
        origin: HttpsOrigin,
        epoch: ResolverEpoch,
        resolved_at: Counter,
        min_ttl_ms: u64,
        aliases: &[&str],
        answers: &[SocketAddr],
    ) -> Result<Self, PolicyError> {
        if !acceptable_dns_name(&origin) {
            return Err(PolicyError::Blocked);
        }
        if answers.is_empty() || answers.len() > MAX_DNS_ANSWERS || aliases.len() > MAX_DNS_ALIASES
        {
            return Err(PolicyError::Limit);
        }
        let mut chain = Vec::with_capacity(aliases.len());
        for name in aliases {
            let alias = HttpsOrigin::from_host_config(name, origin.port())
                .map_err(|_| PolicyError::InvalidConfiguration)?;
            if !acceptable_dns_name(&alias) {
                return Err(PolicyError::Blocked);
            }
            if alias == origin || chain.contains(&alias) {
                return Err(PolicyError::InvalidConfiguration);
            }
            chain.push(alias);
        }
        if min_ttl_ms == 0 {
            return Err(PolicyError::Expired);
        }
        let expires = Counter(
            resolved_at
                .0
                .checked_add(min_ttl_ms.min(MAX_DNS_FRESHNESS_MS))
                .ok_or(PolicyError::Expired)?,
        );
        if answers.iter().any(|a| {
            a.port() != origin.port()
                || matches!(a,SocketAddr::V6(v) if v.flowinfo()!=0||v.scope_id()!=0)
        }) {
            return Err(PolicyError::InvalidConfiguration);
        }
        let addresses: BTreeSet<_> = answers.iter().copied().collect();
        if addresses.len() != answers.len() {
            return Err(PolicyError::InvalidConfiguration);
        }
        Ok(Self {
            origin,
            epoch,
            resolved_at,
            expires,
            aliases: chain,
            addresses,
        })
    }
    fn fresh(&self, now: Counter) -> bool {
        self.resolved_at <= now && now < self.expires
    }
}

/// Shape of the actual separately confirmed disclosure and exact policy shown
/// to the operator. This is not approval evidence or an API to create approval.
/// Trusted host must source both distinct IDs and expiry from its existing
/// confirmed review; a revoked/retired/missing approval must not be supplied.
#[derive(Clone, PartialEq, Eq)]
pub struct ConfirmedDisclosureShape {
    policy: DestinationPolicy,
    review: ReviewId,
    approval: DisclosureApprovalId,
    expires: Counter,
}
impl fmt::Debug for ConfirmedDisclosureShape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ConfirmedDisclosureShape(non-authorizing)")
    }
}
impl ConfirmedDisclosureShape {
    pub fn from_host_confirmed_shape(
        policy: &DestinationPolicy,
        review: ReviewId,
        approval: DisclosureApprovalId,
        expires: Counter,
    ) -> Result<Self, PolicyError> {
        if expires.0 == 0 {
            return Err(PolicyError::InvalidConfiguration);
        }
        Ok(Self {
            policy: policy.clone(),
            review,
            approval,
            expires,
        })
    }
}

/// One-use *geometry plan* bound to an actual future host consent reference,
/// not a consent/permission/connection proof itself. The production connector
/// has no constructor for VerifiedHttps. This is only pure reusable checking.
pub struct PeerPlan {
    policy: DestinationPolicy,
    resolution: ResolvedObservation,
    approval: ConfirmedDisclosureShape,
    deadline: Counter,
    prepared_at: Counter,
}
impl fmt::Debug for PeerPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PeerPlan(non-authorizing, redacted)")
    }
}
pub fn prepare_peer_plan(
    policy: &DestinationPolicy,
    resolution: &ResolvedObservation,
    approval: &ConfirmedDisclosureShape,
    now: Counter,
) -> Result<PeerPlan, PolicyError> {
    if policy.gateway.origin() != &resolution.origin || &approval.policy != policy {
        return Err(PolicyError::Stale);
    }
    if !resolution.fresh(now)
        || approval.expires.0
            > now
                .0
                .checked_add(MAX_REVIEW_MS)
                .ok_or(PolicyError::Expired)?
    {
        return Err(PolicyError::Expired);
    }
    // A single unsafe result poisons the whole set; don't pick only the safe
    // subset, retry another address, or fall back to a fresh DNS resolution.
    if resolution.addresses.iter().any(|a| !policy.permits(a.ip())) {
        return Err(PolicyError::Blocked);
    }
    let deadline = policy.deadline(now, resolution.expires.min(approval.expires))?;
    Ok(PeerPlan {
        policy: policy.clone(),
        resolution: resolution.clone(),
        approval: approval.clone(),
        deadline,
        prepared_at: now,
    })
}
impl PeerPlan {
    fn matches(
        &self,
        policy: &DestinationPolicy,
        resolution: &ResolvedObservation,
        approval: &ConfirmedDisclosureShape,
        now: Counter,
    ) -> Result<(), PolicyError> {
        if &self.policy != policy || &self.resolution != resolution || &self.approval != approval {
            return Err(PolicyError::Stale);
        }
        if now < self.prepared_at || now >= self.deadline || !resolution.fresh(now) {
            return Err(PolicyError::Expired);
        }
        Ok(())
    }
    /// Consumes this plan, selects exactly one numeric address. Real adapter
    /// must connect only to this value, validate TLS for original DNS name,
    /// no second hostname resolution, no alternate address or hidden retry.
    /// ```compile_fail
    /// use lxseek_rust_aigx_https::{PeerPlan,DestinationPolicy,ResolvedObservation,ConfirmedDisclosureShape};
    /// use lxseek_rust_control::Counter;
    /// use std::net::SocketAddr;
    /// fn no_reconnect(plan:PeerPlan,policy:&DestinationPolicy,resolution:&ResolvedObservation,approval:&ConfirmedDisclosureShape,peer:SocketAddr) {
    ///     let _=plan.choose_once(policy,resolution,approval,peer,Counter(1));
    ///     let _=plan.choose_once(policy,resolution,approval,peer,Counter(1)); // consumed even on rejection
    /// }
    /// ```
    pub fn choose_once(
        self,
        policy: &DestinationPolicy,
        resolution: &ResolvedObservation,
        approval: &ConfirmedDisclosureShape,
        selected: SocketAddr,
        now: Counter,
    ) -> Result<PeerAttempt, PolicyError> {
        self.matches(policy, resolution, approval, now)?;
        if !self.resolution.addresses.contains(&selected) {
            return Err(PolicyError::PeerMismatch);
        }
        Ok(PeerAttempt {
            plan: self,
            selected,
            selected_at: now,
        })
    }
}

/// Selected numeric peer, no connection/authentication/transport capability.
/// No Clone/Deserialize/public constructor; handles only continuity checks.
pub struct PeerAttempt {
    plan: PeerPlan,
    selected: SocketAddr,
    selected_at: Counter,
}
impl fmt::Debug for PeerAttempt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PeerAttempt(single geometric candidate)")
    }
}
impl PeerAttempt {
    pub fn numeric_peer(&self) -> SocketAddr {
        self.selected
    }
    pub fn original_origin(&self) -> &HttpsOrigin {
        &self.plan.resolution.origin
    }
    /// Call only in the future trusted transport after actual TLS and directly
    /// before private vault key use; observed peer must come from the real
    /// socket, live vault from actual platform vault and policy/resolver from
    /// current host readback under owned admission fence. This function knows
    /// none of those are authenticated; its return is NEVER a TLS/user/vault
    /// credential proof. Real adapter remains unavailable until separately
    /// implements sealed actual proof and user consent. Consumes on all paths.
    /// ```compile_fail
    /// use lxseek_rust_aigx_https::{PeerAttempt,DestinationPolicy,ResolvedObservation,ConfirmedDisclosureShape};
    /// use lxseek_rust_aigx_connector::VaultBinding;
    /// use lxseek_rust_control::Counter;
    /// use std::net::SocketAddr;
    /// fn no_reuse(attempt:PeerAttempt,policy:&DestinationPolicy,resolution:&ResolvedObservation,approval:&ConfirmedDisclosureShape,peer:SocketAddr,vault:&VaultBinding) {
    ///     let _=attempt.consume_peer_continuity(policy,resolution,approval,peer,vault,Counter(1));
    ///     let _=attempt.consume_peer_continuity(policy,resolution,approval,peer,vault,Counter(1)); // consumed even on rejection
    /// }
    /// ```
    pub fn consume_peer_continuity(
        self,
        policy: &DestinationPolicy,
        resolution: &ResolvedObservation,
        approval: &ConfirmedDisclosureShape,
        observed_peer: SocketAddr,
        live_vault: &VaultBinding,
        now: Counter,
    ) -> Result<PeerContinuity, PolicyError> {
        self.plan.matches(policy, resolution, approval, now)?;
        if now < self.selected_at {
            return Err(PolicyError::Expired);
        }
        if observed_peer != self.selected {
            return Err(PolicyError::PeerMismatch);
        }
        if live_vault != policy.gateway.vault_binding() {
            return Err(PolicyError::VaultMismatch);
        }
        Ok(PeerContinuity {
            peer: self.selected,
            expires: self.plan.deadline,
        })
    }
}
/// Geometric continuity only. Not authenticated peer evidence, credential
/// lease, body-send authorization, real HTTPS receipt or native draft.
pub struct PeerContinuity {
    peer: SocketAddr,
    expires: Counter,
}
impl fmt::Debug for PeerContinuity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PeerContinuity(geometry only, not proof)")
    }
}
impl PeerContinuity {
    pub fn numeric_peer(&self) -> SocketAddr {
        self.peer
    }
    pub fn expiry(&self) -> Counter {
        self.expires
    }
}
