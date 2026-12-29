//! Fixed, strict extension section. The existing authoritative outer journal
//! must also checksum/bind the entire record and enforce owner/disk CAS.
//! This checksum detects corruption, not a malicious writer/authentication.
use super::*;

const MAGIC: &[u8; 8] = b"LXAUTO01";
pub const MAX_BYTES: usize = 512;

struct Writer(Vec<u8>);
impl Writer {
    fn byte(&mut self, n: u8) {
        self.0.push(n);
    }
    fn n(&mut self, n: u64) {
        self.0.extend(n.to_le_bytes());
    }
    fn id(&mut self, n: OpaqueId) {
        self.0.extend(n.bytes());
    }
    fn owner(&mut self, n: Owner) {
        self.id(n.boot);
        self.id(n.nonce);
        self.n(n.serial);
    }
    fn scope(&mut self, n: Scope) {
        self.owner(n.owner);
        self.n(n.intent_revision);
        self.n(n.preference_revision);
        self.id(n.installation);
        self.byte(platform_tag(n.platform));
    }
}
struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let (first, rest) = self.0.split_at_checked(N).ok_or(Error::Corrupt)?;
        self.0 = rest;
        first.try_into().map_err(|_| Error::Corrupt)
    }
    fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }
    fn n(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn flag(&mut self) -> Result<bool, Error> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Corrupt),
        }
    }
    fn id(&mut self) -> Result<OpaqueId, Error> {
        OpaqueId::new(self.array()?).map_err(|_| Error::Corrupt)
    }
    fn digest(&mut self) -> Result<Digest, Error> {
        Digest::new(self.array()?).map_err(|_| Error::Corrupt)
    }
    fn owner(&mut self) -> Result<Owner, Error> {
        let o = Owner {
            boot: self.id()?,
            nonce: self.id()?,
            serial: self.n()?,
        };
        if o.serial == 0 {
            return Err(Error::Corrupt);
        }
        Ok(o)
    }
    fn platform(&mut self) -> Result<Platform, Error> {
        match self.byte()? {
            1 => Ok(Platform::LinuxUser),
            2 => Ok(Platform::LinuxSystemHeadless),
            3 => Ok(Platform::WindowsLogonTask),
            4 => Ok(Platform::WindowsService),
            5 => Ok(Platform::MacLaunchAgent),
            _ => Err(Error::Corrupt),
        }
    }
    fn scope(&mut self) -> Result<Scope, Error> {
        Ok(Scope {
            owner: self.owner()?,
            intent_revision: self.n()?,
            preference_revision: self.n()?,
            installation: self.id()?,
            platform: self.platform()?,
        })
    }
}

fn shape_tag(s: Shape) -> u8 {
    match s {
        Shape::Absent => 0,
        Shape::OwnedDisabled => 1,
        Shape::OwnedEnabled => 2,
    }
}
fn kind_tag(k: SettlementKind) -> u8 {
    match k {
        SettlementKind::Verified => 1,
        SettlementKind::RecoveredObservedTarget => 2,
        SettlementKind::RecoveredObservedPrior => 3,
    }
}

fn valid(e: &Extension) -> bool {
    if e.revision == 0
        || e.preference.revision() == 0
        || e.preference.revision() > e.revision
        || e.operation_serial >= e.revision
    {
        return false;
    }
    if let Some(p) = e.pending {
        // A pending attempt occupies the latest issued serial. A later
        // preference revision may only be a durable Off superseding Enable.
        if p.serial != e.operation_serial
            || operation_id(e.installation, p.serial, p.proposal_nonce) != Ok(p.operation)
            || p.scope.installation != e.installation
            || p.scope.platform != e.platform
            || p.scope.owner.serial == 0
            || p.scope.intent_revision < p.scope.owner.serial
            || p.scope.preference_revision == 0
            || p.scope.preference_revision > e.preference.revision()
            || p.before_sequence == 0
            || p.before_at_ms > p.admitted_at_ms
            || p.admitted_at_ms - p.before_at_ms > MAX_OBSERVATION_AGE_MS
        {
            return false;
        }
        if p.scope.preference_revision == e.preference.revision() {
            if (p.action == Action::Enable) != e.preference.enabled() {
                return false;
            }
        } else if e.preference.enabled()
            || p.action != Action::Enable
            || p.scope.preference_revision.checked_add(1) != Some(e.preference.revision())
        {
            return false;
        }
        if (p.action == Action::Enable && p.prior == Shape::OwnedEnabled)
            || (p.action == Action::Disable
                && (p.prior == Shape::Absent
                    || (p.prior == Shape::OwnedDisabled && e.platform != Platform::MacLaunchAgent)))
        {
            return false;
        }
    }
    let expected_last = e
        .operation_serial
        .saturating_sub(u64::from(e.pending.is_some()));
    match e.last {
        None => expected_last == 0,
        Some(r) => {
            r.serial == expected_last
                && r.serial > 0
                && r.observed_owner.serial > 0
                && r.observed_sequence > 0
                && operation_id(e.installation, r.serial, r.proposal_nonce) == Ok(r.operation)
                && e.pending.is_none_or(|p| {
                    p.proposal_nonce != r.proposal_nonce
                        && (p.scope.owner.serial > r.observed_owner.serial
                            && p.scope.owner.nonce != r.observed_owner.nonce
                            || p.scope.owner == r.observed_owner
                                && p.before_sequence > r.observed_sequence
                                && p.before_at_ms >= r.observed_at_ms)
                })
        }
    }
}

pub(super) fn encode(e: &Extension) -> Result<Vec<u8>, Error> {
    if !valid(e) {
        return Err(Error::Invalid);
    }
    let mut w = Writer(MAGIC.to_vec());
    w.n(e.revision);
    w.id(e.installation);
    w.byte(platform_tag(e.platform));
    w.n(e.preference.revision());
    w.byte(u8::from(e.preference.enabled()));
    w.n(e.operation_serial);
    w.byte(u8::from(e.pending.is_some()));
    if let Some(p) = e.pending {
        w.n(p.serial);
        w.id(p.proposal_nonce);
        w.id(p.operation);
        w.scope(p.scope);
        w.byte(if p.action == Action::Enable { 1 } else { 2 });
        w.0.extend(p.target_descriptor.bytes());
        w.byte(shape_tag(p.prior));
        w.n(p.before_sequence);
        w.n(p.before_at_ms);
        w.n(p.admitted_at_ms);
    }
    w.byte(u8::from(e.last.is_some()));
    if let Some(r) = e.last {
        w.n(r.serial);
        w.id(r.proposal_nonce);
        w.id(r.operation);
        w.byte(kind_tag(r.kind));
        w.owner(r.observed_owner);
        w.n(r.observed_sequence);
        w.n(r.observed_at_ms);
    }
    let checksum = Sha256::digest(&w.0);
    w.0.extend(checksum);
    if w.0.len() > MAX_BYTES {
        return Err(Error::Exhausted);
    }
    Ok(w.0)
}

pub(super) fn decode(bytes: &[u8]) -> Result<Extension, Error> {
    if bytes.len() < MAGIC.len() + 32 || bytes.len() > MAX_BYTES {
        return Err(Error::Corrupt);
    }
    let (body, checksum) = bytes.split_at(bytes.len() - 32);
    if Sha256::digest(body).as_slice() != checksum {
        return Err(Error::Corrupt);
    }
    let mut r = Reader(body);
    if &r.array::<8>()? != MAGIC {
        return Err(Error::Corrupt);
    }
    let revision = r.n()?;
    let installation = r.id()?;
    let platform = r.platform()?;
    let preference = Preference::from_persisted(r.n()?, r.flag()?).map_err(|_| Error::Corrupt)?;
    let operation_serial = r.n()?;
    let pending = if r.flag()? {
        let serial = r.n()?;
        let proposal_nonce = r.id()?;
        let operation = r.id()?;
        let scope = r.scope()?;
        let action = match r.byte()? {
            1 => Action::Enable,
            2 => Action::Disable,
            _ => return Err(Error::Corrupt),
        };
        let target_descriptor = r.digest()?;
        let prior = match r.byte()? {
            0 => Shape::Absent,
            1 => Shape::OwnedDisabled,
            2 => Shape::OwnedEnabled,
            _ => return Err(Error::Corrupt),
        };
        Some(Pending {
            serial,
            proposal_nonce,
            operation,
            scope,
            action,
            target_descriptor,
            prior,
            before_sequence: r.n()?,
            before_at_ms: r.n()?,
            admitted_at_ms: r.n()?,
        })
    } else {
        None
    };
    let last = if r.flag()? {
        let serial = r.n()?;
        let proposal_nonce = r.id()?;
        let operation = r.id()?;
        let kind = match r.byte()? {
            1 => SettlementKind::Verified,
            2 => SettlementKind::RecoveredObservedTarget,
            3 => SettlementKind::RecoveredObservedPrior,
            _ => return Err(Error::Corrupt),
        };
        Some(Receipt {
            serial,
            proposal_nonce,
            operation,
            kind,
            observed_owner: r.owner()?,
            observed_sequence: r.n()?,
            observed_at_ms: r.n()?,
        })
    } else {
        None
    };
    let e = Extension {
        revision,
        installation,
        platform,
        preference,
        operation_serial,
        pending,
        last,
    };
    if !r.0.is_empty() || !valid(&e) {
        return Err(Error::Corrupt);
    }
    Ok(e)
}
