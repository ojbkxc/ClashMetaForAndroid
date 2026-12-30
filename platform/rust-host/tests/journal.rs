#![cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
use lxseek_rust_host::{journal::*, offline_supervisor::*, OperatorSettings, TrustedLocalConfig};
use lxseek_rust_module_lifecycle as life;
use sha2::{Digest as _, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn id(v: u8) -> life::OpaqueId {
    life::OpaqueId::new([v; 16]).unwrap()
}
fn digest(bytes: &[u8]) -> life::Digest {
    life::Digest::new(Sha256::digest(bytes).into()).unwrap()
}
fn owner(serial: u64, nonce: u8) -> life::Owner {
    life::Owner {
        boot: id(1),
        nonce: id(nonce),
        serial,
    }
}
fn op(c: life::Command) -> life::Ticket {
    match c {
        life::Command::Recover { operation, .. }
        | life::Command::Validate { operation, .. }
        | life::Command::Launch { operation, .. }
        | life::Command::VerifyReady { operation, .. }
        | life::Command::Cleanup { operation, .. } => operation,
        life::Command::CancelLaunch { launch, .. } => launch,
    }
}
fn root() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}
// Other tests can fork a synthetic compiler/fixture concurrently. Linux
// flock is tied to the open file description; CLOEXEC closes a transiently
// inherited descriptor only on exec. After our prior fixture owner *actually
// exited/dropped*, bounded retry of Busy avoids assuming instantaneous
// descriptor retirement. The two explicit mutex contention assertions below
// still call production open exactly once. No production retry/unlock change.
fn open_after_fixture_exit(path: &Path) -> Result<HostJournal, JournalError> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match HostJournal::open(path) {
            Err(JournalError::Busy) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10))
            }
            result => return result,
        }
    }
}
fn tx(j: &HostJournal) -> u64 {
    j.snapshot().unwrap().transaction
}
fn claim(j: &mut HostJournal, own: life::Owner, now: u64) -> (life::Lifecycle, life::Command) {
    let before = j.snapshot().unwrap();
    let current = j
        .claim(before.transaction, own, life::Manager::Enabled)
        .unwrap();
    life::Lifecycle::from_claim(before.intent, current, own, life::Manager::Enabled, now).unwrap()
}
fn recovered(j: &mut HostJournal, l: &mut life::Lifecycle, r: life::Command, now: u64) {
    l.admit_once(r, now).unwrap();
    j.record_attempt(r).unwrap();
    let rev = tx(j);
    assert_eq!(
        j.finish_recovery(rev, r, life::CleanupOutcome::Unknown),
        Err(JournalError::RecoveryRequired)
    );
    j.finish_recovery(rev, r, life::CleanupOutcome::VerifiedClean)
        .unwrap();
    assert_eq!(
        l.recovery_result(op(r), life::CleanupOutcome::VerifiedClean, now + 1)
            .unwrap(),
        None
    );
    l.boot_ready(l.owner(), now + 2).unwrap();
}
fn persist(
    j: &mut HostJournal,
    l: &mut life::Lifecycle,
    ch: life::IntentChange,
    now: u64,
) -> Option<life::Command> {
    let before = l.intent();
    let proposed = j.persist_intent(tx(j), l, ch).unwrap();
    l.commit_intent(before, proposed, ch, now).unwrap()
}
fn admitted_launch(
    j: &mut HostJournal,
    l: &mut life::Lifecycle,
    bytes: &[u8],
    exe: life::Digest,
    now: u64,
) -> life::Command {
    let config = digest(bytes);
    let validate = persist(
        j,
        l,
        life::IntentChange::UserStart {
            config,
            resume_on_boot: false,
        },
        now,
    )
    .unwrap();
    l.admit_once(validate, now).unwrap();
    j.record_attempt(validate).unwrap();
    j.attest_nonlaunch_terminal(tx(j), validate).unwrap();
    l.validated(
        op(validate),
        Some(life::ValidatedLaunch {
            config,
            executable: exe,
            expected_uid: unsafe { libc::geteuid() },
            requirements: digest(b"offline synthetic fixture"),
        }),
        now + 1,
    )
    .unwrap()
    .unwrap()
}
fn sync_file(path: &Path, bytes: &[u8]) {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .unwrap();
    f.write_all(bytes).unwrap();
    f.sync_all().unwrap();
    File::open(path.parent().unwrap())
        .unwrap()
        .sync_all()
        .unwrap();
}
fn fixture_exe(path: &Path) {
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/validator_fixture.rs");
    assert!(Command::new("rustc")
        .args(["--edition=2021", "-C", "debuginfo=0"])
        .arg(source)
        .arg("-o")
        .arg(path)
        .status()
        .unwrap()
        .success());
}
fn wait_for(
    h: &OfflineSupervisor,
    t: life::Ticket,
    predicate: impl Fn(ProcessObservation) -> bool,
) -> ProcessObservation {
    let due = Instant::now() + Duration::from_secs(6);
    loop {
        let x = h.snapshot(t).unwrap();
        if predicate(x) {
            return x;
        }
        assert!(Instant::now() < due, "unexpected observation {x:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

// Separate OS process fixture. It is only activated with the test harness's
// private synthetic root, not production input. Exit bypasses destructors
// after durable writes, representing a process crash rather than clean drop.
#[test]
fn journal_subprocess_fixture() {
    let Some(mode) = std::env::var_os("LX_JOURNAL_TEST_MODE") else {
        return;
    };
    let root = PathBuf::from(std::env::var_os("LX_JOURNAL_TEST_ROOT").unwrap());
    let mut j = open_after_fixture_exit(&root).unwrap();
    match mode.to_str().unwrap() {
        "busy" => {
            sync_file(&root.join("test.locked"), b"fixture");
            std::thread::sleep(Duration::from_secs(60));
        }
        "crash" => {
            let (mut l, r) = claim(&mut j, owner(1, 1), 0);
            recovered(&mut j, &mut l, r, 0);
            let launch = admitted_launch(
                &mut j,
                &mut l,
                b"synthetic",
                digest(b"not an executable"),
                3,
            );
            l.admit_once(launch, 4).unwrap();
            j.record_attempt(launch).unwrap();
            // Simulate an interrupted *next* transaction after confirmed
            // attempt record; no actual child was launched by this test.
            sync_file(&root.join("journal.next"), b"partial interrupted staging");
            std::process::exit(73);
        }
        "settled-before-commit" | "settled-after-commit" => {
            let (mut l, mut h, cancel, receipt) = stopped_fixture(&root, &mut j);
            let stored = j.snapshot().unwrap();
            assert_eq!(stored.pending.len(), 2);
            if mode == "settled-after-commit" {
                assert_eq!(
                    j.reconcile_explicit_offline_stop(stored.transaction, &h, cancel),
                    Ok(receipt)
                );
                assert_eq!(j.snapshot().unwrap().transaction, stored.transaction + 1);
                assert!(j.snapshot().unwrap().pending.is_empty());
            }
            // Deliberately exit after the real child has reaped, before
            // either reducer acknowledgement or supervisor retirement.
            // The old owner cannot resume and a new claim is mandatory.
            let _ = (&mut l, &mut h);
            std::process::exit(74);
        }
        _ => panic!("unknown fixture mode"),
    }
}
fn subprocess(root: &Path, mode: &str) -> std::process::Child {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "journal_subprocess_fixture", "--nocapture"])
        .env("LX_JOURNAL_TEST_MODE", mode)
        .env("LX_JOURNAL_TEST_ROOT", root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn actual_cross_process_lock_and_crash_keeps_attempt_no_automatic_replay() {
    let root = root();
    let mut holder = subprocess(root.path(), "busy");
    let due = Instant::now() + Duration::from_secs(5);
    while !root.path().join("test.locked").exists() {
        assert!(Instant::now() < due);
        assert!(holder.try_wait().unwrap().is_none());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        HostJournal::open(root.path()).err(),
        Some(JournalError::Busy)
    );
    holder.kill().unwrap();
    holder.wait().unwrap(); // own synthetic holder only.
    let mut crash = subprocess(root.path(), "crash");
    assert_eq!(crash.wait().unwrap().code(), Some(73));
    let mut j = open_after_fixture_exit(root.path()).unwrap();
    let old = j.snapshot().unwrap();
    assert!(old.recovery_required);
    assert_eq!(old.pending.len(), 1);
    let prior = old.pending[0].command;
    assert!(matches!(prior, life::Command::Launch { .. }));
    assert_eq!(j.record_attempt(prior), Err(JournalError::NotClaimed));
    assert!(matches!(old.intent.desired, life::Desired::Running { .. }));
    let (mut l, recover) = claim(&mut j, owner(2, 2), 10);
    assert_eq!(j.snapshot().unwrap().pending[0].command, prior);
    assert!(!root.path().join("journal.next").exists());
    assert_eq!(j.record_attempt(prior), Err(JournalError::WrongOwner));
    assert_eq!(
        j.persist_intent(
            tx(&j),
            &l,
            life::IntentChange::UserStart {
                config: digest(b"new"),
                resume_on_boot: false
            }
        ),
        Err(JournalError::RecoveryRequired)
    );
    l.admit_once(recover, 10).unwrap();
    j.record_attempt(recover).unwrap();
    let rev = tx(&j);
    assert_eq!(
        j.finish_recovery(rev - 1, recover, life::CleanupOutcome::VerifiedClean),
        Err(JournalError::Stale)
    );
    assert_eq!(
        j.finish_recovery(rev, recover, life::CleanupOutcome::SettledDirty),
        Err(JournalError::RecoveryRequired)
    );
    assert_eq!(j.snapshot().unwrap().pending.len(), 2);
    j.finish_recovery(rev, recover, life::CleanupOutcome::VerifiedClean)
        .unwrap();
    l.recovery_result(op(recover), life::CleanupOutcome::VerifiedClean, 11)
        .unwrap();
    l.boot_ready(l.owner(), 12).unwrap();
    assert_eq!(l.phase(), life::Phase::Stopped);
    assert!(j.snapshot().unwrap().pending.is_empty());
    assert!(!j.snapshot().unwrap().recovery_required);
    assert!(!l.is_ready());
}

#[test]
fn actual_offline_worker_uses_durable_recorder_and_exact_settlement() {
    let base = root();
    let journal_dir = base.path().join("journal");
    let engine_dir = base.path().join("engine");
    for p in [&journal_dir, &engine_dir] {
        fs::create_dir(p).unwrap();
        fs::set_permissions(p, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let executable = base.path().join("synthetic");
    fixture_exe(&executable);
    let sha = digest(&fs::read(&executable).unwrap());
    let mut j = open_after_fixture_exit(&journal_dir).unwrap();
    let own = owner(1, 3);
    let (mut l, r) = claim(&mut j, own, 0);
    recovered(&mut j, &mut l, r, 0);
    let cfg = b"fixture: timeout";
    let launch = admitted_launch(&mut j, &mut l, cfg, sha, 3);
    let mut h = OfflineSupervisor::new(
        own,
        OperatorSettings::new(executable, sha.bytes(), engine_dir.clone()).unwrap(),
    );
    let t = h
        .start(
            &mut l,
            launch,
            TrustedLocalConfig::new(cfg).unwrap(),
            4,
            &mut j,
        )
        .unwrap();
    assert_eq!(
        j.snapshot().unwrap().pending,
        [Attempt {
            command: launch,
            observed: None
        }]
    );
    let x = wait_for(&h, t, |x| {
        matches!(
            x,
            ProcessObservation::Observed(_)
                | ProcessObservation::Settled(_)
                | ProcessObservation::Uncertain(_)
        )
    });
    let ProcessObservation::Observed(c) = x else {
        panic!("no actual child: {x:?}");
    };
    let mut wrong = c;
    wrong.uid = wrong.uid.wrapping_add(1);
    assert_eq!(
        j.observe_child(tx(&j), wrong),
        Err(JournalError::InvalidCommand)
    );
    j.observe_child(tx(&j), c).unwrap();
    assert_eq!(j.snapshot().unwrap().pending[0].observed, Some(c));
    assert_eq!(j.record_attempt(launch), Err(JournalError::Stale));
    assert!(!l.is_ready());
    l.launch_result(t, life::LaunchOutcome::Owned(c), 5)
        .unwrap();
    let cleanup = persist(&mut j, &mut l, life::IntentChange::UserStop, 6).unwrap();
    h.request_stop(&mut l, cleanup, 6, &mut j).unwrap();
    assert!(j
        .snapshot()
        .unwrap()
        .pending
        .iter()
        .any(|a| a.command == cleanup));
    wait_for(&h, t, |x| matches!(x, ProcessObservation::Settled(_)));
    let ProcessObservation::Settled(settlement) = h.snapshot(t).unwrap() else {
        panic!("expected settlement");
    };
    assert_eq!(settlement.observed_child, Some(c));
    assert_eq!(settlement.signal, Some(libc::SIGKILL));
    let mut fabricated = settlement;
    fabricated.observed_child = Some(wrong);
    assert_eq!(
        j.attest_offline_settlement(tx(&j), fabricated),
        Err(JournalError::InvalidCommand)
    );
    let life::Command::Cleanup {
        operation,
        deadline_ms,
        ..
    } = cleanup
    else {
        unreachable!();
    };
    let before = j.snapshot().unwrap();
    assert_eq!(
        j.reconcile_explicit_offline_stop(
            before.transaction,
            &h,
            life::Command::Cleanup {
                operation,
                child: wrong,
                deadline_ms
            }
        ),
        Err(JournalError::Stale)
    );
    assert_eq!(
        j.reconcile_explicit_offline_stop(before.transaction - 1, &h, cleanup),
        Err(JournalError::Stale)
    );
    assert_eq!(j.snapshot().unwrap(), before);
    assert_eq!(
        j.reconcile_explicit_offline_stop(before.transaction, &h, cleanup),
        Ok(settlement)
    );
    assert_eq!(j.snapshot().unwrap().transaction, before.transaction + 1);
    assert!(j.snapshot().unwrap().pending.is_empty());
    assert_eq!(
        j.reconcile_explicit_offline_stop(tx(&j), &h, cleanup),
        Err(JournalError::Stale)
    );
    assert_eq!(j.record_attempt(launch), Err(JournalError::Stale));
    assert_eq!(j.record_attempt(cleanup), Err(JournalError::Stale));
    assert_eq!(
        h.snapshot(t).unwrap(),
        ProcessObservation::Settled(settlement)
    );
    l.cleanup_result(op(cleanup), c, life::CleanupOutcome::VerifiedClean, 7)
        .unwrap();
    assert_eq!(h.retire(t), Ok(settlement));
    assert_eq!(l.phase(), life::Phase::Stopped);
    assert!(j.snapshot().unwrap().pending.is_empty());
    assert_eq!(fs::read_dir(engine_dir).unwrap().count(), 0);
    let stored = j.snapshot().unwrap();
    drop(j);
    let j = open_after_fixture_exit(&journal_dir).unwrap();
    let reopened = j.snapshot().unwrap();
    assert_eq!(reopened.intent, stored.intent);
    assert_eq!(reopened.transaction, stored.transaction);
    assert!(reopened.recovery_required); // never adopt a prior owner's state as ready.
}

#[test]
fn bad_pending_write_poison_and_corrupt_or_missing_state_fail_closed() {
    let root = root();
    let mut j = open_after_fixture_exit(root.path()).unwrap();
    let (mut l, r) = claim(&mut j, owner(1, 4), 0);
    recovered(&mut j, &mut l, r, 0);
    let before = j.snapshot().unwrap();
    // Unexpected same-directory staging file prevents create_new. Test a
    // real I/O rejection and permanent poison, not simulated post-fsync success.
    sync_file(&root.path().join("journal.next"), b"not a committed record");
    assert_eq!(
        j.persist_intent(
            before.transaction,
            &l,
            life::IntentChange::UserStart {
                config: digest(b"blocked"),
                resume_on_boot: false
            }
        ),
        Err(JournalError::Uncertain)
    );
    assert_eq!(j.snapshot().err(), Some(JournalError::Uncertain));
    drop(j);
    let mut j = open_after_fixture_exit(root.path()).unwrap();
    let stored = j.snapshot().unwrap();
    assert_eq!(stored.intent, before.intent);
    assert!(stored.recovery_required);
    let (_new, _recovery) = claim(&mut j, owner(2, 5), 10);
    drop(j);
    let path = root.path().join("journal.state");
    let mut bytes = fs::read(&path).unwrap();
    bytes[8] ^= 0x80;
    fs::write(&path, &bytes).unwrap();
    assert_eq!(
        open_after_fixture_exit(root.path()).err(),
        Some(JournalError::Corrupt)
    );
    fs::remove_file(path).unwrap();
    assert_eq!(
        open_after_fixture_exit(root.path()).err(),
        Some(JournalError::Corrupt)
    );
}

#[test]
fn replaced_lock_symlinks_insecure_root_and_out_of_band_mutation_are_rejected() {
    let root = root();
    let j = open_after_fixture_exit(root.path()).unwrap();
    assert_eq!(
        HostJournal::open(root.path()).err(),
        Some(JournalError::Busy)
    );
    let state = root.path().join("journal.state");
    let data = fs::read(&state).unwrap();
    fs::write(&state, b"out of band").unwrap();
    assert_eq!(j.snapshot().err(), Some(JournalError::Uncertain));
    fs::write(&state, &data).unwrap();
    assert_eq!(j.snapshot().err(), Some(JournalError::Uncertain));
    drop(j);
    let old = root.path().join("journal.lock");
    let moved = root.path().join("old-lock");
    fs::rename(&old, &moved).unwrap();
    sync_file(&old, b"");
    assert_eq!(
        open_after_fixture_exit(root.path()).err(),
        Some(JournalError::Corrupt)
    );
    let base = tempfile::tempdir().unwrap();
    let invalid = base.path().join("public");
    fs::create_dir(&invalid).unwrap();
    fs::set_permissions(&invalid, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        open_after_fixture_exit(&invalid).err(),
        Some(JournalError::InvalidDirectory)
    );
    let safe = base.path().join("safe");
    fs::create_dir(&safe).unwrap();
    fs::set_permissions(&safe, fs::Permissions::from_mode(0o700)).unwrap();
    std::os::unix::fs::symlink(&old, safe.join("journal.lock")).unwrap();
    assert_eq!(
        open_after_fixture_exit(&safe).err(),
        Some(JournalError::Corrupt)
    );
}

#[test]
fn exact_cas_highwater_replay_and_boot_resume_never_dispatch_automatically() {
    let root = root();
    let mut j = open_after_fixture_exit(root.path()).unwrap();
    let (mut l, r) = claim(&mut j, owner(1, 6), 0);
    recovered(&mut j, &mut l, r, 0);
    let ch = life::IntentChange::UserStart {
        config: digest(b"cfg"),
        resume_on_boot: true,
    };
    let before = l.intent();
    let oldtx = tx(&j);
    let proposed = j.persist_intent(oldtx, &l, ch).unwrap();
    assert_eq!(j.persist_intent(oldtx, &l, ch), Err(JournalError::Stale));
    let validate = l.commit_intent(before, proposed, ch, 3).unwrap().unwrap();
    l.admit_once(validate, 3).unwrap();
    j.record_attempt(validate).unwrap();
    j.attest_nonlaunch_terminal(tx(&j), validate).unwrap();
    assert_eq!(j.record_attempt(validate), Err(JournalError::Stale));
    drop(j);
    let mut j = open_after_fixture_exit(root.path()).unwrap();
    let new_owner = life::Owner {
        boot: id(2),
        nonce: id(7),
        serial: 2,
    };
    let before = j.snapshot().unwrap();
    let current = j
        .claim(before.transaction, new_owner, life::Manager::Enabled)
        .unwrap();
    assert!(matches!(current.desired, life::Desired::Running { .. })); // preserve old explicit boot preference, don't execute it.
    let (mut new_l, recover) = life::Lifecycle::from_claim(
        before.intent,
        current,
        new_owner,
        life::Manager::Enabled,
        10,
    )
    .unwrap();
    new_l.admit_once(recover, 10).unwrap();
    j.record_attempt(recover).unwrap();
    j.finish_recovery(tx(&j), recover, life::CleanupOutcome::VerifiedClean)
        .unwrap();
    new_l
        .recovery_result(op(recover), life::CleanupOutcome::VerifiedClean, 11)
        .unwrap();
    let auto = new_l.boot_ready(new_owner, 12).unwrap().unwrap();
    assert!(matches!(auto, life::Command::Validate { .. }));
    // Even a lifecycle boot-resume proposal is not authorization to replay an
    // old effect through this offline candidate. Explicit fresh start needed.
    new_l.admit_once(auto, 12).unwrap();
    assert_eq!(j.record_attempt(auto), Err(JournalError::InvalidCommand));
    assert!(j.snapshot().unwrap().pending.is_empty());
    assert!(!new_l.is_ready());
}

#[test]
fn cancellation_attempt_compaction_cannot_replay_or_clear_pending_launch() {
    let root = root();
    let mut j = open_after_fixture_exit(root.path()).unwrap();
    let (mut l, recover) = claim(&mut j, owner(1, 8), 0);
    recovered(&mut j, &mut l, recover, 0);
    let launch = admitted_launch(&mut j, &mut l, b"synthetic", digest(b"exe"), 3);
    l.admit_once(launch, 4).unwrap();
    j.record_attempt(launch).unwrap();
    let cancel = persist(&mut j, &mut l, life::IntentChange::UserStop, 5).unwrap();
    assert!(matches!(cancel, life::Command::CancelLaunch { .. }));
    l.admit_once(cancel, 5).unwrap();
    j.record_attempt(cancel).unwrap();
    j.attest_nonlaunch_terminal(tx(&j), cancel).unwrap();
    assert_eq!(j.record_attempt(cancel), Err(JournalError::Stale));
    assert_eq!(
        j.attest_nonlaunch_terminal(tx(&j), launch),
        Err(JournalError::InvalidCommand)
    );
    assert_eq!(
        j.snapshot().unwrap().pending,
        [Attempt {
            command: launch,
            observed: None
        }]
    );
    drop(j);
    let j = open_after_fixture_exit(root.path()).unwrap();
    assert!(j.snapshot().unwrap().recovery_required);
    assert_eq!(j.snapshot().unwrap().pending[0].command, launch);
}

#[test]
fn repeated_recovery_crashes_retain_even_owners_with_no_attempts() {
    let root = root();
    let one = owner(1, 20);
    let two = owner(2, 21);
    let three = owner(3, 22);
    let mut j = open_after_fixture_exit(root.path()).unwrap();
    let (mut l, r) = claim(&mut j, one, 0);
    recovered(&mut j, &mut l, r, 0);
    assert!(j.snapshot().unwrap().pending.is_empty());
    drop(j);
    let mut j = open_after_fixture_exit(root.path()).unwrap();
    let (mut new_l, r) = claim(&mut j, two, 10);
    assert_eq!(j.snapshot().unwrap().retired_owners, [one]);
    new_l.admit_once(r, 10).unwrap();
    j.record_attempt(r).unwrap();
    drop(j); // recovery itself interrupted before clean proof.
    let mut j = open_after_fixture_exit(root.path()).unwrap();
    let (mut newest_l, new_r) = claim(&mut j, three, 20);
    assert_eq!(j.snapshot().unwrap().retired_owners, [one, two]);
    assert_eq!(j.snapshot().unwrap().pending[0].command, r);
    newest_l.admit_once(new_r, 20).unwrap();
    j.record_attempt(new_r).unwrap();
    assert_eq!(
        j.finish_recovery(tx(&j), r, life::CleanupOutcome::VerifiedClean),
        Err(JournalError::WrongOwner)
    );
    j.finish_recovery(tx(&j), new_r, life::CleanupOutcome::VerifiedClean)
        .unwrap();
    assert!(j.snapshot().unwrap().retired_owners.is_empty());
    assert!(j.snapshot().unwrap().pending.is_empty());
    assert!(!newest_l.is_ready());
}

/// Actual direct synthetic child remains unacknowledged by the lifecycle.
/// Stop therefore produces CancelLaunch, not Cleanup. The genuine receipt
/// arrives after the domain's timeout and must still settle the exact launch.
fn stopped_fixture(
    base: &Path,
    j: &mut HostJournal,
) -> (
    life::Lifecycle,
    OfflineSupervisor,
    life::Command,
    Settlement,
) {
    let engine_dir = base.join("engine");
    fs::create_dir(&engine_dir).unwrap();
    fs::set_permissions(&engine_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let executable = base.join("synthetic");
    fixture_exe(&executable);
    let sha = digest(&fs::read(&executable).unwrap());
    let own = owner(1, 42);
    let (mut l, recover) = claim(j, own, 0);
    recovered(j, &mut l, recover, 0);
    let cfg = b"fixture: timeout";
    let launch = admitted_launch(j, &mut l, cfg, sha, 3);
    let mut h = OfflineSupervisor::new(
        own,
        OperatorSettings::new(executable, sha.bytes(), engine_dir.clone()).unwrap(),
    );
    let t = h
        .start(&mut l, launch, TrustedLocalConfig::new(cfg).unwrap(), 4, j)
        .unwrap();
    let x = wait_for(&h, t, |x| !matches!(x, ProcessObservation::Pending));
    let ProcessObservation::Observed(child) = x else {
        panic!("no actual direct child: {x:?}");
    };
    // Do not send Owned to the lifecycle yet; record the exact OS identity.
    j.observe_child(tx(j), child).unwrap();
    let cancel = persist(j, &mut l, life::IntentChange::UserStop, 5).unwrap();
    let life::Command::CancelLaunch { deadline_ms, .. } = cancel else {
        panic!("cancel");
    };
    assert_eq!(
        j.reconcile_explicit_offline_stop(tx(j), &h, cancel),
        Err(JournalError::Stale) // stop request not yet admitted/recorded
    );
    h.request_stop(&mut l, cancel, 5, j).unwrap();
    assert_eq!(l.tick(deadline_ms).unwrap(), None);
    assert_eq!(l.phase(), life::Phase::CleanupRequired);
    let ProcessObservation::Settled(receipt) =
        wait_for(&h, t, |x| matches!(x, ProcessObservation::Settled(_)))
    else {
        unreachable!()
    };
    assert_eq!(receipt.observed_child, Some(child));
    assert_eq!(receipt.signal, Some(libc::SIGKILL));
    assert_eq!(receipt.reason, ExitReason::StopRequested);
    assert_eq!(fs::read_dir(engine_dir).unwrap().count(), 0);
    assert!(!l.is_ready());
    (l, h, cancel, receipt)
}

#[test]
fn late_cancel_receipt_commits_before_reducer_and_retire_and_preserves_opt_out() {
    let tmp = root();
    let mut j = open_after_fixture_exit(tmp.path()).unwrap();
    let (mut l, mut h, cancel, receipt) = stopped_fixture(tmp.path(), &mut j);
    let old = j.snapshot().unwrap();
    assert_eq!(old.pending.len(), 2);
    let other = OfflineSupervisor::new(
        owner(2, 43),
        OperatorSettings::new(
            tmp.path().join("synthetic"),
            receipt.observed_child.unwrap().executable.bytes(),
            tmp.path().join("engine"),
        )
        .unwrap(),
    );
    assert_eq!(
        j.reconcile_explicit_offline_stop(old.transaction, &other, cancel),
        Err(JournalError::WrongOwner)
    );
    assert_eq!(j.snapshot().unwrap(), old);
    assert_eq!(
        j.reconcile_explicit_offline_stop(old.transaction, &h, cancel),
        Ok(receipt)
    );
    let actual = j.snapshot().unwrap();
    assert_eq!(actual.transaction, old.transaction + 1);
    assert!(actual.pending.is_empty());
    assert_eq!(actual.intent.desired, life::Desired::Stopped);
    assert!(!actual.intent.resume_on_boot);
    assert_eq!(
        h.snapshot(receipt.launch).unwrap(),
        ProcessObservation::Settled(receipt)
    );
    let life::Command::CancelLaunch { deadline_ms, .. } = cancel else {
        unreachable!();
    };
    assert_eq!(
        l.launch_result(
            receipt.launch,
            life::LaunchOutcome::NotLaunched,
            deadline_ms + 1
        )
        .unwrap(),
        None
    );
    assert_eq!(l.phase(), life::Phase::Stopped);
    assert_eq!(h.retire(receipt.launch), Ok(receipt));
}

#[test]
fn failed_atomic_stop_write_retains_both_attempts_and_live_settlement_evidence() {
    let tmp = root();
    let mut j = open_after_fixture_exit(tmp.path()).unwrap();
    let (l, h, cancel, receipt) = stopped_fixture(tmp.path(), &mut j);
    let old = j.snapshot().unwrap();
    sync_file(
        &tmp.path().join("journal.next"),
        b"synthetic interrupted write",
    );
    assert_eq!(
        j.reconcile_explicit_offline_stop(old.transaction, &h, cancel),
        Err(JournalError::Uncertain)
    );
    assert_eq!(j.snapshot().err(), Some(JournalError::Uncertain));
    assert_eq!(
        h.snapshot(receipt.launch).unwrap(),
        ProcessObservation::Settled(receipt)
    );
    assert_eq!(l.phase(), life::Phase::CleanupRequired);
    // Leave the supervisor slot intact until old owner recovery is handled;
    // do not report success or retry a poisoned journal.
    drop(j);
    let reopened = open_after_fixture_exit(tmp.path())
        .unwrap()
        .snapshot()
        .unwrap();
    assert!(reopened.recovery_required);
    assert_eq!(reopened.pending, old.pending);
    assert_eq!(reopened.transaction, old.transaction);
    assert_eq!(reopened.intent, old.intent);
}

#[test]
fn actual_host_crash_before_and_after_atomic_reconcile_never_replays_stopped_intent() {
    for (mode, pending) in [("settled-before-commit", 2), ("settled-after-commit", 0)] {
        let tmp = root();
        let mut child = subprocess(tmp.path(), mode);
        let until = Instant::now() + Duration::from_secs(15);
        let result = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= until {
                child.kill().unwrap();
                child.wait().unwrap();
                panic!("synthetic host fixture timed out");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(result.code(), Some(74), "{mode}");
        let mut j = open_after_fixture_exit(tmp.path()).unwrap();
        let stored = j.snapshot().unwrap();
        assert!(stored.recovery_required);
        assert_eq!(stored.pending.len(), pending);
        assert_eq!(stored.intent.desired, life::Desired::Stopped);
        assert!(!stored.intent.resume_on_boot);
        assert_eq!(fs::read_dir(tmp.path().join("engine")).unwrap().count(), 0);
        // Even a clean record cannot be used as recovery proof.
        let (mut l, recover) = claim(&mut j, owner(2, 44), 10);
        assert_eq!(j.snapshot().unwrap().retired_owners, [owner(1, 42)]);
        assert!(!l.is_ready());
        assert_eq!(
            j.persist_intent(
                tx(&j),
                &l,
                life::IntentChange::UserStart {
                    config: digest(b"fixture: timeout"),
                    resume_on_boot: false,
                }
            ),
            Err(JournalError::RecoveryRequired)
        );
        // Here the parent actually collected the synthetic host exit; the
        // host fixture exited only after its owned child reaped and staging
        // removal (assertions checked before process::exit above).
        recovered(&mut j, &mut l, recover, 10);
        assert_eq!(l.phase(), life::Phase::Stopped);
        assert!(!l.is_ready());
        assert!(j.snapshot().unwrap().pending.is_empty());
    }
}
