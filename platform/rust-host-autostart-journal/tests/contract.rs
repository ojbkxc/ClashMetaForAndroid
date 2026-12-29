use lxseek_rust_host_autostart::{
    Action, Capability, Launcher, Observation, Platform, Registration, Scope,
};
use lxseek_rust_host_autostart_journal::*;
use lxseek_rust_module_lifecycle::{Digest, Intent, Manager, OpaqueId, Owner};
use sha2::{Digest as _, Sha256};
#[cfg(target_os = "linux")]
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

fn id(n: u8) -> OpaqueId {
    OpaqueId::new([n; 16]).unwrap()
}
fn digest(n: u8) -> Digest {
    Digest::new([n; 32]).unwrap()
}
fn owner(n: u8, serial: u64) -> Owner {
    Owner {
        boot: id(n),
        nonce: id(n + 30),
        serial,
    }
}
fn first() -> Intent {
    Intent::initial()
        .claim(owner(1, 1), Manager::Enabled)
        .unwrap()
}
fn next(i: Intent) -> Intent {
    i.claim(owner(2, 2), Manager::Enabled).unwrap()
}
fn launcher(platform: Platform, pin: u8, install: u8) -> Launcher {
    let (path, principal) = match platform {
        Platform::LinuxUser => ("/home/Fixture Secret/lxseek-managed-host", None),
        Platform::LinuxSystemHeadless => ("/opt/Fixture Secret/lxseek-managed-host", None),
        Platform::WindowsLogonTask => (
            r"C:\Users\Fixture Secret\LxseekManagedHost.exe",
            Some("S-1-5-21-11-22-33-1001"),
        ),
        Platform::WindowsService => (
            r"C:\Program Files\Fixture Secret\LxseekManagedService.exe",
            None,
        ),
        Platform::MacLaunchAgent => ("/Applications/Fixture Secret.app", None),
    };
    Launcher::new(
        platform,
        path.into(),
        principal.map(str::to_owned),
        digest(pin),
        id(install),
    )
    .unwrap()
}
fn make() -> Launcher {
    launcher(Platform::LinuxUser, 1, 10)
}
fn record(l: &Launcher) -> Extension {
    Extension::migrate(l, LegacyPreference::VerifiedAbsent, true).unwrap()
}
fn owned(l: &Launcher, enabled: bool) -> Registration {
    Registration::Owned {
        descriptor: l.descriptor(enabled),
        actual_enabled: enabled,
        unique: true,
        complete_effective_policy: true,
    }
}
fn obs(
    e: &Extension,
    l: &Launcher,
    i: Intent,
    seq: u64,
    time: u64,
    registration: Registration,
    operation: Option<OpaqueId>,
) -> Observation {
    Observation {
        scope: Scope::from_current(l, e.preference(), i).unwrap(),
        sequence: seq,
        observed_at_ms: time,
        capability: Capability::Authorized,
        registration,
        settled_operation: operation,
    }
}
fn context(e: &Extension, outer: u64, nonce: u8, now: u64) -> PrepareContext {
    PrepareContext {
        expected_revision: e.revision(),
        outer_transaction: outer,
        proposal_nonce: id(nonce),
        now_ms: now,
    }
}
fn commit<'a>(
    outer: u64,
    e: &'a Extension,
    o: &'a Observation,
    now: u64,
) -> DurableConfirmation<'a> {
    DurableConfirmation {
        previous_outer_transaction: outer,
        outer_transaction: outer + 1,
        atomic_fsync_succeeded: true,
        durable: e,
        current: o,
        now_ms: now,
    }
}
fn recover<'a>(
    op: OpaqueId,
    o: &'a Observation,
    fenced: bool,
    settled: bool,
) -> RecoveryEvidence<'a> {
    RecoveryEvidence {
        operation: op,
        definitively_settled: settled,
        prior_owner_fenced: fenced,
        settled_at_ms: o.observed_at_ms,
        observed: o,
    }
}
fn settlement(o: &Observation, now: u64) -> SettlementEvidence<'_> {
    SettlementEvidence {
        observed: o,
        definitively_settled: true,
        settled_at_ms: o.observed_at_ms,
        now_ms: now,
    }
}
fn roundtrip(e: &Extension) -> Extension {
    let bytes = e.encode().unwrap();
    assert!(bytes.len() <= MAX_BYTES);
    let decoded = Extension::decode(&bytes).unwrap();
    assert_eq!(&decoded, e);
    assert_eq!(decoded.encode().unwrap(), bytes);
    decoded
}

#[test]
fn migrate_only_verified_old_absence_or_explicit_choice_preserves_optout() {
    let l = make();
    let before = first();
    let default = record(&l);
    assert!(default.preference().enabled());
    assert!(default.pending().is_none() && default.last_receipt().is_none());
    assert_eq!(
        Extension::migrate(&l, LegacyPreference::VerifiedAbsent, false),
        Err(Error::MigrationBlocked)
    );
    assert_eq!(
        Extension::migrate(&l, LegacyPreference::UnknownOrUnreadable, true),
        Err(Error::MigrationBlocked)
    );
    let off = Extension::migrate(
        &l,
        LegacyPreference::VerifiedExplicit {
            revision: 7,
            enabled: false,
        },
        true,
    )
    .unwrap();
    let off = roundtrip(&off);
    assert!(!off.preference().enabled());
    assert_eq!(off.preference().revision(), 7);
    assert_eq!(off.revision(), 7);
    assert_eq!(before, first()); // migration cannot edit engine intent
    assert!(!before.resume_on_boot);
    assert!(matches!(Extension::decode(&[]), Err(Error::Corrupt)));
    assert!(Extension::migrate(
        &l,
        LegacyPreference::VerifiedExplicit {
            revision: 0,
            enabled: false
        },
        true
    )
    .is_err());
}

#[test]
fn distinct_concurrent_proposals_only_exact_durable_cas_can_admit_and_actual_reads_settle() {
    let l = make();
    let e = record(&l);
    let i = first();
    let before = obs(&e, &l, i, 1, 100, Registration::Absent, None);
    let a = e.prepare(context(&e, 20, 5, 101), &l, i, &before).unwrap();
    let b = e.prepare(context(&e, 20, 6, 101), &l, i, &before).unwrap();
    let durable = roundtrip(b.record());
    assert_ne!(
        a.record().pending().unwrap().operation(),
        durable.pending().unwrap().operation()
    );
    assert!(matches!(
        a.confirm_durable(commit(20, &durable, &before, 102), &l, i),
        Err(Error::Stale)
    ));
    assert_eq!(b.expected_outer_transaction(), 21);
    let permit = b
        .confirm_durable(commit(20, &durable, &before, 102), &l, i)
        .unwrap();
    assert_eq!(permit.action(), Action::Enable);
    let after = obs(
        &durable,
        &l,
        i,
        2,
        103,
        owned(&l, true),
        Some(permit.operation()),
    );
    let settled = roundtrip(
        &permit
            .settle(&durable, durable.revision(), &l, i, settlement(&after, 104))
            .unwrap(),
    );
    assert!(settled.pending().is_none());
    let receipt = settled.last_receipt().unwrap();
    assert_eq!(receipt.kind, SettlementKind::Verified);
    assert_eq!(receipt.observed_sequence, 2);
    // Even a verified historical registration is not a new engine grant.
    assert!(!i.resume_on_boot);
}

#[test]
fn no_permit_when_outer_receipt_uncertain_stale_or_now_expired() {
    let l = make();
    let e = record(&l);
    let i = first();
    let before = obs(&e, &l, i, 1, 100, Registration::Absent, None);
    let proposal = || e.prepare(context(&e, 20, 5, 101), &l, i, &before).unwrap();
    let p = proposal();
    let candidate = roundtrip(p.record());
    let mut c = commit(20, &candidate, &before, 102);
    c.atomic_fsync_succeeded = false;
    assert!(matches!(p.confirm_durable(c, &l, i), Err(Error::Uncertain)));
    let p = proposal();
    assert!(matches!(
        p.confirm_durable(commit(21, &candidate, &before, 102), &l, i),
        Err(Error::Stale)
    ));
    let p = proposal();
    assert!(matches!(
        p.confirm_durable(commit(20, &candidate, &before, 100), &l, i),
        Err(Error::Stale)
    ));
    let p = proposal();
    assert!(matches!(
        p.confirm_durable(commit(20, &candidate, &before, 15101), &l, i),
        Err(Error::Stale)
    ));
    let p = proposal();
    let mut changed = before.clone();
    changed.sequence = 2;
    assert!(matches!(
        p.confirm_durable(commit(20, &candidate, &changed, 102), &l, i),
        Err(Error::Stale)
    ));
    assert!(matches!(
        candidate.prepare(context(&candidate, 21, 6, 102), &l, i, &before),
        Err(Error::Busy)
    ));
}

#[test]
fn off_during_unresolved_enable_is_durable_and_recovered_result_is_not_current_on() {
    let l = make();
    let e = record(&l);
    let i = first();
    let before = obs(&e, &l, i, 1, 100, Registration::Absent, None);
    let p = e.prepare(context(&e, 20, 5, 101), &l, i, &before).unwrap();
    let durable = roundtrip(p.record());
    let op = durable.pending().unwrap().operation();
    let off = roundtrip(
        &durable
            .change_preference(durable.revision(), &l, false)
            .unwrap(),
    );
    assert!(!off.preference().enabled());
    assert_eq!(off.pending(), durable.pending());
    assert!(matches!(
        off.change_preference(off.revision(), &l, true),
        Err(Error::Busy)
    ));
    let after = obs(&off, &l, i, 2, 103, owned(&l, true), Some(op));
    let settled = roundtrip(
        &off.recover(off.revision(), &l, i, recover(op, &after, true, true), 104)
            .unwrap(),
    );
    assert!(!settled.preference().enabled());
    assert_eq!(
        settled.last_receipt().unwrap().kind,
        SettlementKind::RecoveredObservedTarget
    );
    assert!(settled.pending().is_none());
    // A new operation, after fresh readback, can request disabling the old
    // registration. Same old observation or operation nonce is rejected.
    assert!(matches!(
        settled.prepare(context(&settled, 24, 6, 104), &l, i, &after),
        Err(Error::Stale)
    ));
    let fresh = obs(&settled, &l, i, 3, 105, owned(&l, true), None);
    assert!(matches!(
        settled.prepare(context(&settled, 24, 5, 106), &l, i, &fresh),
        Err(Error::Stale)
    ));
    let disable = settled
        .prepare(context(&settled, 24, 6, 106), &l, i, &fresh)
        .unwrap();
    assert_eq!(
        disable.record().pending().unwrap().action(),
        Action::Disable
    );
    assert_ne!(disable.record().pending().unwrap().operation(), op);
}

#[test]
fn cross_owner_recovery_needs_fencing_and_actual_definite_readback_not_replay() {
    let l = make();
    let e = record(&l);
    let i = first();
    let before = obs(&e, &l, i, 9, 1000, Registration::Absent, None);
    let p = e.prepare(context(&e, 20, 5, 1001), &l, i, &before).unwrap();
    let durable = roundtrip(p.record());
    drop(p); // process lost admission token
    let op = durable.pending().unwrap().operation();
    let new = next(i);
    // New boot monotonic clock starts over; old sequence/time cannot be
    // compared with it. But the old owner must be independently fenced.
    let after = obs(&durable, &l, new, 1, 10, Registration::Absent, Some(op));
    assert_eq!(
        durable.recover(
            durable.revision(),
            &l,
            new,
            recover(op, &after, false, true),
            11
        ),
        Err(Error::Uncertain)
    );
    assert_eq!(
        durable.recover(
            durable.revision(),
            &l,
            new,
            recover(op, &after, true, false),
            11
        ),
        Err(Error::Uncertain)
    );
    let restored = roundtrip(
        &durable
            .recover(
                durable.revision(),
                &l,
                new,
                recover(op, &after, true, true),
                11,
            )
            .unwrap(),
    );
    assert_eq!(
        restored.last_receipt().unwrap().kind,
        SettlementKind::RecoveredObservedPrior
    );
    assert!(restored.pending().is_none() && restored.preference().enabled());
    // Old owner cannot begin another registration effect after recovery.
    assert!(matches!(
        restored.prepare(context(&restored, 24, 6, 1001), &l, i, &before),
        Err(Error::Stale)
    ));
    let changed = launcher(Platform::LinuxUser, 2, 10);
    let mismatched = obs(
        &durable,
        &changed,
        new,
        1,
        10,
        Registration::Absent,
        Some(op),
    );
    assert_eq!(
        durable.recover(
            durable.revision(),
            &changed,
            new,
            recover(op, &mismatched, true, true),
            11
        ),
        Err(Error::Conflict)
    );
}

#[test]
fn unknown_foreign_untrusted_permission_and_echo_never_clear_pending() {
    let l = make();
    let e = record(&l);
    let i = first();
    let before = obs(&e, &l, i, 1, 100, Registration::Absent, None);
    let p = e.prepare(context(&e, 20, 5, 101), &l, i, &before).unwrap();
    let durable = roundtrip(p.record());
    let op = durable.pending().unwrap().operation();
    let wrong = obs(&durable, &l, i, 2, 104, owned(&l, true), Some(id(9)));
    assert_eq!(
        durable.recover(
            durable.revision(),
            &l,
            i,
            recover(op, &wrong, true, true),
            105
        ),
        Err(Error::Uncertain)
    );
    let foreign = obs(&durable, &l, i, 2, 104, Registration::Foreign, Some(op));
    assert_eq!(
        durable.recover(
            durable.revision(),
            &l,
            i,
            recover(op, &foreign, true, true),
            105
        ),
        Err(Error::Conflict)
    );
    let unknown = obs(&durable, &l, i, 2, 104, Registration::Unknown, Some(op));
    assert_eq!(
        durable.recover(
            durable.revision(),
            &l,
            i,
            recover(op, &unknown, true, true),
            105
        ),
        Err(Error::Uncertain)
    );
    let mut denied = obs(&durable, &l, i, 2, 104, owned(&l, true), Some(op));
    denied.capability = Capability::NeedsPermission;
    assert!(durable
        .recover(
            durable.revision(),
            &l,
            i,
            recover(op, &denied, true, true),
            105
        )
        .is_err());
    let premature = obs(&durable, &l, i, 2, 104, owned(&l, true), Some(op));
    let mut late_proof = recover(op, &premature, true, true);
    late_proof.settled_at_ms = 105;
    assert_eq!(
        durable.recover(durable.revision(), &l, i, late_proof, 106),
        Err(Error::Stale)
    );
    let a = p
        .confirm_durable(commit(20, &durable, &before, 103), &l, i)
        .unwrap();
    let early = obs(&durable, &l, i, 2, 102, owned(&l, true), Some(op));
    assert!(matches!(
        a.settle(&durable, durable.revision(), &l, i, settlement(&early, 104)),
        Err(Error::Stale)
    ));
    assert_eq!(roundtrip(&durable).pending().unwrap().operation(), op);
}

#[test]
fn codec_rejects_corruption_unknown_version_trailing_and_invalid_flags_even_if_rechecksummed() {
    let e = record(&make());
    let bytes = e.encode().unwrap();
    for n in 0..bytes.len() {
        assert!(Extension::decode(&bytes[..n]).is_err());
    }
    let mut corrupt = bytes.clone();
    corrupt[9] ^= 1;
    assert!(Extension::decode(&corrupt).is_err());
    fn resign(mut bytes: Vec<u8>) -> Vec<u8> {
        let n = bytes.len() - 32;
        let checksum = Sha256::digest(&bytes[..n]);
        bytes[n..].copy_from_slice(&checksum);
        bytes
    }
    let mut version = bytes.clone();
    version[7] = b'9';
    assert!(Extension::decode(&resign(version)).is_err());
    let mut tag = bytes.clone();
    tag[32] = 255; // platform after magic, revision, id
    assert!(Extension::decode(&resign(tag)).is_err());
    let mut bool_tag = bytes.clone();
    bool_tag[41] = 3; // preference flag
    assert!(Extension::decode(&resign(bool_tag)).is_err());
    let mut trailing = bytes.clone();
    trailing.insert(trailing.len() - 32, 0x44);
    assert!(Extension::decode(&resign(trailing)).is_err());
    assert!(Extension::decode(&vec![0; MAX_BYTES + 1]).is_err());
    assert!(!bytes
        .windows(b"Fixture Secret".len())
        .any(|s| s == b"Fixture Secret"));
}

// Real local *test fixture* file persistence only, not a second production
// journal or proof of aggregate host transaction semantics.
#[cfg(target_os = "linux")]
struct FixtureDir(PathBuf);
#[cfg(target_os = "linux")]
static NEXT: AtomicU64 = AtomicU64::new(1);
#[cfg(target_os = "linux")]
impl FixtureDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "lxseek-startup-extension-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn roundtrip(&self, e: &Extension) -> Extension {
        let staging = self.0.join("new");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&staging)
            .unwrap();
        file.write_all(&e.encode().unwrap()).unwrap();
        file.sync_all().unwrap();
        drop(file);
        let state = self.0.join("state");
        fs::rename(staging, &state).unwrap();
        File::open(&self.0).unwrap().sync_all().unwrap();
        Extension::decode(&fs::read(state).unwrap()).unwrap()
    }
}
#[cfg(target_os = "linux")]
impl Drop for FixtureDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[cfg(target_os = "linux")]
#[test]
fn actual_local_fixture_roundtrip_preserves_pending_and_final_receipt_for_all_platforms() {
    for p in [
        Platform::LinuxUser,
        Platform::LinuxSystemHeadless,
        Platform::WindowsLogonTask,
        Platform::WindowsService,
        Platform::MacLaunchAgent,
    ] {
        let l = launcher(p, 1, 10);
        let dir = FixtureDir::new();
        let e = dir.roundtrip(&record(&l));
        let i = first();
        let before = obs(&e, &l, i, 1, 100, Registration::Absent, None);
        let proposed = e.prepare(context(&e, 20, 5, 101), &l, i, &before).unwrap();
        let durable = dir.roundtrip(proposed.record());
        let permit = proposed
            .confirm_durable(commit(20, &durable, &before, 102), &l, i)
            .unwrap();
        let after = obs(
            &durable,
            &l,
            i,
            2,
            103,
            owned(&l, true),
            Some(permit.operation()),
        );
        let settled = dir.roundtrip(
            &permit
                .settle(&durable, durable.revision(), &l, i, settlement(&after, 104))
                .unwrap(),
        );
        let off = dir.roundtrip(
            &settled
                .change_preference(settled.revision(), &l, false)
                .unwrap(),
        );
        let prior = obs(&off, &l, i, 3, 105, owned(&l, true), None);
        let proposed = off
            .prepare(context(&off, 23, 6, 106), &l, i, &prior)
            .unwrap();
        let durable = dir.roundtrip(proposed.record());
        let permit = proposed
            .confirm_durable(commit(23, &durable, &prior, 107), &l, i)
            .unwrap();
        let after = obs(
            &durable,
            &l,
            i,
            4,
            108,
            Registration::Absent,
            Some(permit.operation()),
        );
        let done = dir.roundtrip(
            &permit
                .settle(&durable, durable.revision(), &l, i, settlement(&after, 109))
                .unwrap(),
        );
        assert!(!done.preference().enabled());
        assert!(done.pending().is_none());
        assert_eq!(done.last_receipt().unwrap().serial, 2);
    }
}
