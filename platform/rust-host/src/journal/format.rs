//! Fixed v1 binary format, strictly bounded and checksummed. No external
//! serialization or dynamic class names, arbitrary strings, paths or secrets.
use super::{
    disk::{LockIdentity, LIMIT},
    *,
};
use lxseek_rust_module_lifecycle::{Digest, OpaqueId, ValidatedLaunch};
use sha2::{Digest as _, Sha256};

const MAGIC: &[u8; 8] = b"LXJRNL01";
struct Writer(Vec<u8>);
impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn boolean(&mut self, v: bool) {
        self.u8(u8::from(v));
    }
    fn owner(&mut self, o: Owner) {
        self.0.extend_from_slice(&o.boot.bytes());
        self.0.extend_from_slice(&o.nonce.bytes());
        self.u64(o.serial);
    }
    fn ticket(&mut self, t: Ticket) {
        self.owner(t.owner);
        self.u64(t.sequence);
    }
    fn digest(&mut self, d: Digest) {
        self.0.extend_from_slice(&d.bytes());
    }
    fn child(&mut self, c: Child) {
        self.ticket(c.launch);
        self.u32(c.pid);
        self.u64(c.start_ticks);
        self.u32(c.uid);
        self.digest(c.executable);
    }
    fn spec(&mut self, s: ValidatedLaunch) {
        self.digest(s.config);
        self.digest(s.executable);
        self.u32(s.expected_uid);
        self.digest(s.requirements);
    }
    fn intent(&mut self, i: Intent) {
        self.u64(i.revision);
        self.boolean(i.owner.is_some());
        if let Some(o) = i.owner {
            self.owner(o);
        }
        self.u8(match i.manager {
            Manager::Unknown => 0,
            Manager::Enabled => 1,
            Manager::Disabled => 2,
            Manager::Removed => 3,
        });
        match i.desired {
            Desired::Stopped => self.u8(0),
            Desired::Running { config } => {
                self.u8(1);
                self.digest(config);
            }
        }
        self.boolean(i.resume_on_boot);
    }
    fn command(&mut self, c: Command) {
        let tag = match c {
            Command::Recover { .. } => 0,
            Command::Validate { .. } => 1,
            Command::Launch { .. } => 2,
            Command::VerifyReady { .. } => 3,
            Command::CancelLaunch { .. } => 4,
            Command::Cleanup { .. } => 5,
        };
        self.u8(tag);
        self.ticket(command_ticket(c));
        self.u64(command_deadline(c));
        match c {
            Command::Validate { config, .. } => self.digest(config),
            Command::Launch { spec, .. } => self.spec(spec),
            Command::VerifyReady { child, spec, .. } => {
                self.child(child);
                self.spec(spec);
            }
            Command::Cleanup { child, .. } => self.child(child),
            _ => {}
        }
    }
}
struct Reader<'a>(&'a [u8]);
impl Reader<'_> {
    fn array<const N: usize>(&mut self) -> Result<[u8; N], JournalError> {
        if self.0.len() < N {
            return Err(JournalError::Corrupt);
        }
        let (x, rest) = self.0.split_at(N);
        self.0 = rest;
        x.try_into().map_err(|_| JournalError::Corrupt)
    }
    fn u8(&mut self) -> Result<u8, JournalError> {
        Ok(self.array::<1>()?[0])
    }
    fn u32(&mut self) -> Result<u32, JournalError> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64, JournalError> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn boolean(&mut self) -> Result<bool, JournalError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(JournalError::Corrupt),
        }
    }
    fn owner(&mut self) -> Result<Owner, JournalError> {
        let boot = OpaqueId::new(self.array()?).map_err(|_| JournalError::Corrupt)?;
        let nonce = OpaqueId::new(self.array()?).map_err(|_| JournalError::Corrupt)?;
        let serial = self.u64()?;
        if serial == 0 {
            return Err(JournalError::Corrupt);
        }
        Ok(Owner {
            boot,
            nonce,
            serial,
        })
    }
    fn ticket(&mut self) -> Result<Ticket, JournalError> {
        let owner = self.owner()?;
        let sequence = self.u64()?;
        if sequence == 0 {
            return Err(JournalError::Corrupt);
        }
        Ok(Ticket { owner, sequence })
    }
    fn digest(&mut self) -> Result<Digest, JournalError> {
        Digest::new(self.array()?).map_err(|_| JournalError::Corrupt)
    }
    fn child(&mut self) -> Result<Child, JournalError> {
        let launch = self.ticket()?;
        let pid = self.u32()?;
        let start_ticks = self.u64()?;
        let uid = self.u32()?;
        let executable = self.digest()?;
        if pid == 0 || start_ticks == 0 {
            return Err(JournalError::Corrupt);
        }
        Ok(Child {
            launch,
            pid,
            start_ticks,
            uid,
            executable,
        })
    }
    fn spec(&mut self) -> Result<ValidatedLaunch, JournalError> {
        Ok(ValidatedLaunch {
            config: self.digest()?,
            executable: self.digest()?,
            expected_uid: self.u32()?,
            requirements: self.digest()?,
        })
    }
    fn intent(&mut self) -> Result<Intent, JournalError> {
        let revision = self.u64()?;
        let owner = if self.boolean()? {
            Some(self.owner()?)
        } else {
            None
        };
        let manager = match self.u8()? {
            0 => Manager::Unknown,
            1 => Manager::Enabled,
            2 => Manager::Disabled,
            3 => Manager::Removed,
            _ => return Err(JournalError::Corrupt),
        };
        let desired = match self.u8()? {
            0 => Desired::Stopped,
            1 => Desired::Running {
                config: self.digest()?,
            },
            _ => return Err(JournalError::Corrupt),
        };
        let resume_on_boot = self.boolean()?;
        Ok(Intent {
            revision,
            owner,
            manager,
            desired,
            resume_on_boot,
        })
    }
    fn command(&mut self) -> Result<Command, JournalError> {
        let tag = self.u8()?;
        let t = self.ticket()?;
        let deadline_ms = self.u64()?;
        if deadline_ms == 0 {
            return Err(JournalError::Corrupt);
        }
        Ok(match tag {
            0 => Command::Recover {
                operation: t,
                deadline_ms,
            },
            1 => Command::Validate {
                operation: t,
                config: self.digest()?,
                deadline_ms,
            },
            2 => Command::Launch {
                operation: t,
                spec: self.spec()?,
                deadline_ms,
            },
            3 => Command::VerifyReady {
                operation: t,
                child: self.child()?,
                spec: self.spec()?,
                deadline_ms,
            },
            4 => Command::CancelLaunch {
                launch: t,
                deadline_ms,
            },
            5 => Command::Cleanup {
                operation: t,
                child: self.child()?,
                deadline_ms,
            },
            _ => return Err(JournalError::Corrupt),
        })
    }
}
fn validate(r: &Record) -> Result<(), JournalError> {
    let invalid = || Err(JournalError::Corrupt);
    let Some(owner) = r.intent.owner else {
        return if *r == Record::initial() {
            Ok(())
        } else {
            invalid()
        };
    };
    if owner.serial == 0
        || owner.serial > r.intent.revision
        || r.transaction < r.intent.revision
        || r.retired_owners.len() > MAX_RETIRED_OWNERS
        || (!r.recovering && !r.retired_owners.is_empty())
        || r.attempts.len() > MAX_ATTEMPTS
        || r.last_cancel > r.last_sequence
        || (r.recovering && r.authorized_start)
        || (r.intent.manager != Manager::Enabled && r.intent.desired != Desired::Stopped)
        || (r.intent.resume_on_boot && r.intent.desired == Desired::Stopped)
        || (r.authorized_start && !matches!(r.intent.desired, Desired::Running { .. }))
    {
        return invalid();
    }
    // Distinct, strictly increasing retired serials below current owner.
    // A preceding owner is never forgotten just because it had no pending
    // rows; a recovery crash must still fence all its prior incarnations.
    let mut serial = 0;
    for prior in &r.retired_owners {
        if prior.serial <= serial || prior.serial >= owner.serial {
            return invalid();
        }
        serial = prior.serial;
    }
    for (idx, a) in r.attempts.iter().enumerate() {
        let t = command_ticket(a.command);
        if t.sequence == 0
            || t.owner.serial == 0
            || command_deadline(a.command) == 0
            || t.owner.serial > owner.serial
            || (t.owner != owner && !r.retired_owners.contains(&t.owner))
            || (!r.recovering && t.owner != owner)
            || (t.owner.serial == owner.serial && t.owner != owner)
            || (t.owner == owner && t.sequence > r.last_sequence)
            || (r.recovering && t.owner == owner && !matches!(a.command, Command::Recover { .. }))
            || r.attempts[..idx].iter().any(|p| p.command == a.command)
        {
            return invalid();
        }
        if let Some(c) = a.observed {
            if !matches!(a.command,Command::Launch{operation,spec,..} if operation==c.launch && spec.expected_uid==c.uid && spec.executable==c.executable)
                || c.pid == 0
                || c.start_ticks == 0
            {
                return invalid();
            }
        }
        match a.command {
            Command::Cleanup { child, .. } | Command::VerifyReady { child, .. }
                if child.launch.owner != t.owner || child.launch.sequence >= t.sequence =>
            {
                return invalid()
            }
            _ => {}
        }
    }
    Ok(())
}
pub(super) fn encode(record: &Record, lock: LockIdentity) -> Result<Vec<u8>, JournalError> {
    validate(record)?;
    let mut w = Writer(MAGIC.to_vec());
    w.u64(lock.0);
    w.u64(lock.1);
    w.u64(record.transaction);
    w.intent(record.intent);
    w.boolean(record.recovering);
    w.boolean(record.authorized_start);
    w.u64(record.last_sequence);
    w.u64(record.last_cancel);
    w.u32(record.retired_owners.len() as u32);
    for prior in &record.retired_owners {
        w.owner(*prior);
    }
    w.u32(record.attempts.len() as u32);
    for a in &record.attempts {
        w.command(a.command);
        w.boolean(a.observed.is_some());
        if let Some(c) = a.observed {
            w.child(c);
        }
    }
    let checksum = Sha256::digest(&w.0);
    w.0.extend_from_slice(&checksum);
    if w.0.len() > LIMIT {
        return Err(JournalError::Capacity);
    }
    Ok(w.0)
}
pub(super) fn decode(bytes: &[u8], lock: LockIdentity) -> Result<Record, JournalError> {
    if bytes.len() < MAGIC.len() + 32 || bytes.len() > LIMIT {
        return Err(JournalError::Corrupt);
    }
    let (data, checksum) = bytes.split_at(bytes.len() - 32);
    if Sha256::digest(data).as_slice() != checksum {
        return Err(JournalError::Corrupt);
    }
    let mut r = Reader(data);
    if &r.array::<8>()? != MAGIC || (r.u64()?, r.u64()?) != lock {
        return Err(JournalError::Corrupt);
    }
    let transaction = r.u64()?;
    let intent = r.intent()?;
    let recovering = r.boolean()?;
    let authorized_start = r.boolean()?;
    let last_sequence = r.u64()?;
    let last_cancel = r.u64()?;
    let owners = r.u32()? as usize;
    if owners > MAX_RETIRED_OWNERS {
        return Err(JournalError::Corrupt);
    }
    let mut retired_owners = Vec::with_capacity(owners);
    for _ in 0..owners {
        retired_owners.push(r.owner()?);
    }
    let count = r.u32()? as usize;
    if count > MAX_ATTEMPTS {
        return Err(JournalError::Corrupt);
    }
    let mut attempts = Vec::with_capacity(count);
    for _ in 0..count {
        let command = r.command()?;
        let observed = if r.boolean()? { Some(r.child()?) } else { None };
        attempts.push(Attempt { command, observed });
    }
    if !r.0.is_empty() {
        return Err(JournalError::Corrupt);
    }
    let record = Record {
        transaction,
        intent,
        recovering,
        authorized_start,
        last_sequence,
        last_cancel,
        retired_owners,
        attempts,
    };
    validate(&record)?;
    Ok(record)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(v: u8) -> OpaqueId {
        OpaqueId::new([v; 16]).unwrap()
    }
    fn d(v: u8) -> Digest {
        Digest::new([v; 32]).unwrap()
    }
    fn fixture() -> Record {
        let owner = Owner {
            boot: id(1),
            nonce: id(2),
            serial: 1,
        };
        let spec = ValidatedLaunch {
            config: d(1),
            executable: d(2),
            expected_uid: 1000,
            requirements: d(3),
        };
        let ticket = |sequence| Ticket { owner, sequence };
        let child = Child {
            launch: ticket(3),
            pid: 101,
            start_ticks: 23,
            uid: spec.expected_uid,
            executable: spec.executable,
        };
        Record {
            transaction: 9,
            intent: Intent {
                revision: 2,
                owner: Some(owner),
                manager: Manager::Enabled,
                desired: Desired::Running {
                    config: spec.config,
                },
                resume_on_boot: false,
            },
            recovering: false,
            authorized_start: true,
            last_sequence: 5,
            last_cancel: 3,
            retired_owners: vec![],
            attempts: vec![
                Attempt {
                    command: Command::Validate {
                        operation: ticket(2),
                        config: spec.config,
                        deadline_ms: 100,
                    },
                    observed: None,
                },
                Attempt {
                    command: Command::Launch {
                        operation: ticket(3),
                        spec,
                        deadline_ms: 200,
                    },
                    observed: Some(child),
                },
                Attempt {
                    command: Command::VerifyReady {
                        operation: ticket(4),
                        child,
                        spec,
                        deadline_ms: 300,
                    },
                    observed: None,
                },
                Attempt {
                    command: Command::CancelLaunch {
                        launch: ticket(3),
                        deadline_ms: 400,
                    },
                    observed: None,
                },
                Attempt {
                    command: Command::Cleanup {
                        operation: ticket(5),
                        child,
                        deadline_ms: 500,
                    },
                    observed: None,
                },
            ],
        }
    }
    fn reseal(bytes: &mut [u8]) {
        let end = bytes.len() - 32;
        let hash = Sha256::digest(&bytes[..end]);
        bytes[end..].copy_from_slice(&hash);
    }
    #[test]
    fn complete_codec_roundtrip_corruption_truncation_trailing_data_and_lock_binding() {
        let record = fixture();
        let lock = (19, 77);
        let bytes = encode(&record, lock).unwrap();
        assert_eq!(decode(&bytes, lock), Ok(record));
        assert_eq!(decode(&bytes, (19, 78)), Err(JournalError::Corrupt));
        for i in 0..bytes.len() {
            assert_eq!(decode(&bytes[..i], lock), Err(JournalError::Corrupt));
        }
        let mut tampered = bytes.clone();
        tampered[0] ^= 1;
        reseal(&mut tampered);
        assert_eq!(decode(&tampered, lock), Err(JournalError::Corrupt));
        let mut trailing = bytes.clone();
        trailing.insert(trailing.len() - 32, 0);
        reseal(&mut trailing);
        assert_eq!(decode(&trailing, lock), Err(JournalError::Corrupt));
        let mut noncanonical = bytes.clone();
        // first boolean follows magic, lock identity, transaction, intent revision.
        noncanonical[8 + 16 + 8 + 8] = 2;
        reseal(&mut noncanonical);
        assert_eq!(decode(&noncanonical, lock), Err(JournalError::Corrupt));
    }
    #[test]
    fn invalid_claim_or_observed_child_and_recovery_codec() {
        let mut record = fixture();
        let lock = (1, 2);
        record.attempts[1].observed.as_mut().unwrap().pid = 0;
        assert_eq!(encode(&record, lock), Err(JournalError::Corrupt));
        record = fixture();
        let prior = record.intent;
        record.retired_owners.push(prior.owner.unwrap());
        record.intent = prior
            .claim(
                Owner {
                    boot: id(2),
                    nonce: id(3),
                    serial: 2,
                },
                Manager::Enabled,
            )
            .unwrap();
        record.transaction += 1;
        record.recovering = true;
        record.authorized_start = false;
        record.last_cancel = 0;
        record.last_sequence = 1;
        record.attempts.push(Attempt {
            command: Command::Recover {
                operation: Ticket {
                    owner: record.intent.owner.unwrap(),
                    sequence: 1,
                },
                deadline_ms: 1000,
            },
            observed: None,
        });
        assert_eq!(decode(&encode(&record, lock).unwrap(), lock), Ok(record));
    }
}
