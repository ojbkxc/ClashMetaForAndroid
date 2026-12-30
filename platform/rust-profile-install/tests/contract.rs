#![cfg(unix)]
use lxseek_rust_profile_install::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
const PROFILE: [u8; 16] = [17; 16];
static COUNT: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "lxseek-profile-install-fixture-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn root(&self) -> &Path {
        &self.0
    }
    fn path(&self, n: &str) -> PathBuf {
        self.0.join(n)
    }
    fn tree(&self, n: &str, data: &[u8]) -> TreeFingerprint {
        let path = self.path(n);
        fs::create_dir(&path).unwrap();
        fs::write(path.join("config.yaml"), data).unwrap();
        fs::create_dir(path.join("providers")).unwrap();
        fs::write(path.join("providers/cache.yaml"), b"fixture-cache").unwrap();
        fs::create_dir(path.join("empty")).unwrap();
        fingerprint(&path).unwrap()
    }
    fn initial(&self) -> (Version, Version) {
        let old = Version {
            generation: 8,
            source_binding_sha256: [3; 32],
            tree: self.tree(INSTALLED, b"old-fixture"),
            runtime_sha256: None,
            operation: None,
        };
        let new = Version {
            generation: 9,
            source_binding_sha256: [4; 32],
            tree: self.tree(STAGED, b"new-fixture"),
            runtime_sha256: Some([5; 32]),
            operation: Some([6; 16]),
        };
        (old, new)
    }
    fn expected(&self, slot: &str, v: Option<Version>) {
        if let Some(v) = v {
            assert_eq!(fingerprint(&self.path(slot)).unwrap(), v.tree);
        } else {
            assert!(!self.path(slot).exists());
        }
    }
    fn clean(&self) {
        assert!(!self.path(CHECKPOINT).exists());
        assert!(!self.path(PREVIOUS).exists());
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn seen(v: Option<Version>) -> MetadataObservation {
    MetadataObservation::Settled {
        profile: PROFILE,
        installed: v,
    }
}
fn prepare_fail(result: Result<Prepared, Error>, expected: Error) {
    match result {
        Err(e) => assert_eq!(e, expected),
        Ok(_) => panic!("unexpected prepare success"),
    }
}
fn place_fail(result: Result<CommitPermit, Error>, expected: Error) {
    match result {
        Err(e) => assert_eq!(e, expected),
        Ok(_) => panic!("unexpected place success"),
    }
}

#[test]
fn real_two_phase_install_success_and_failure_restore_previous_exact_bytes() {
    for commit in [false, true] {
        let f = Fixture::new();
        let (old, new) = f.initial();
        let p = prepare(f.root(), PROFILE, Some(old), new, seen(Some(old))).unwrap();
        assert!(f.path(CHECKPOINT).is_file());
        f.expected(INSTALLED, Some(old));
        f.expected(STAGED, Some(new));
        let req = p.place(seen(Some(old))).unwrap().into_request();
        assert_eq!(req, (PROFILE, Some(old), new));
        f.expected(INSTALLED, Some(new));
        f.expected(PREVIOUS, Some(old));
        f.expected(STAGED, None);
        let observation = if commit {
            seen(Some(new))
        } else {
            seen(Some(old))
        };
        let expected = if commit {
            Recovery::Committed
        } else {
            Recovery::RolledBack
        };
        assert_eq!(recover(f.root(), PROFILE, observation).unwrap(), expected);
        f.clean();
        if commit {
            f.expected(INSTALLED, Some(new));
            f.expected(STAGED, None);
        } else {
            f.expected(INSTALLED, Some(old));
            f.expected(STAGED, Some(new));
        }
        assert_eq!(
            recover(f.root(), PROFILE, observation).unwrap(),
            Recovery::NoCheckpoint
        );
    }
}
#[test]
fn crash_after_checkpoint_first_rename_second_rename_or_rollback_is_recoverable() {
    for phase in 0..4 {
        let f = Fixture::new();
        let (old, new) = f.initial();
        let prepared = prepare(f.root(), PROFILE, Some(old), new, seen(Some(old))).unwrap();
        match phase {
            0 => drop(prepared),
            1 => {
                drop(prepared);
                fs::rename(f.path(INSTALLED), f.path(PREVIOUS)).unwrap();
            }
            2 => {
                let _ = prepared.place(seen(Some(old))).unwrap();
            }
            3 => {
                let _ = prepared.place(seen(Some(old))).unwrap();
                fs::rename(f.path(INSTALLED), f.path(STAGED)).unwrap();
            }
            _ => unreachable!(),
        }
        // Observed old metadata is definitively settled, not an uncertain callback.
        assert_eq!(
            recover(f.root(), PROFILE, seen(Some(old))).unwrap(),
            Recovery::RolledBack
        );
        f.expected(INSTALLED, Some(old));
        f.expected(STAGED, Some(new));
        f.clean();
    }
}
#[test]
fn fresh_install_with_no_previous_rolls_back_or_commits_without_fake_backup() {
    for placed in [false, true] {
        let f = Fixture::new();
        let new = Version {
            generation: 1,
            source_binding_sha256: [3; 32],
            tree: f.tree(STAGED, b"candidate"),
            runtime_sha256: Some([5; 32]),
            operation: Some([6; 16]),
        };
        let p = prepare(f.root(), PROFILE, None, new, seen(None)).unwrap();
        if placed {
            let req = p.place(seen(None)).unwrap().into_request();
            assert_eq!(req, (PROFILE, None, new));
        } else {
            drop(p);
        }
        assert_eq!(
            recover(f.root(), PROFILE, seen(None)).unwrap(),
            Recovery::RolledBack
        );
        f.expected(INSTALLED, None);
        f.expected(STAGED, Some(new));
        f.clean();
        let p = prepare(f.root(), PROFILE, None, new, seen(None)).unwrap();
        let _ = p.place(seen(None)).unwrap();
        assert_eq!(
            recover(f.root(), PROFILE, seen(Some(new))).unwrap(),
            Recovery::Committed
        );
        f.expected(INSTALLED, Some(new));
        f.expected(STAGED, None);
        f.clean();
    }
}
#[test]
fn uncertain_or_third_metadata_must_not_guess_or_clean_while_late_effect_possible() {
    let f = Fixture::new();
    let (old, new) = f.initial();
    let p = prepare(f.root(), PROFILE, Some(old), new, seen(Some(old))).unwrap();
    let _ = p.place(seen(Some(old))).unwrap();
    let third = Version {
        generation: 10,
        ..new
    };
    for observation in [
        MetadataObservation::Unknown,
        seen(Some(third)),
        seen(None),
        MetadataObservation::Settled {
            profile: [19; 16],
            installed: Some(new),
        },
    ] {
        assert_eq!(
            recover(f.root(), PROFILE, observation).unwrap(),
            Recovery::Uncertain
        );
        f.expected(INSTALLED, Some(new));
        f.expected(PREVIOUS, Some(old));
        assert!(f.path(CHECKPOINT).exists());
    }
    assert_eq!(
        recover(f.root(), PROFILE, seen(Some(new))).unwrap(),
        Recovery::Committed
    );
    f.clean();
}
#[test]
fn observed_metadata_committed_after_response_lost_uses_exact_independent_fixture_readback() {
    let f = Fixture::new();
    let (old, new) = f.initial();
    let p = prepare(f.root(), PROFILE, Some(old), new, seen(Some(old))).unwrap();
    let (profile, expected, candidate) = p.place(seen(Some(old))).unwrap().into_request();
    assert_eq!(expected, Some(old));
    assert_eq!(profile, PROFILE);
    // Synthetic separately durable authoritative metadata fixture: store
    // exact candidate identity, fsync, atomic rename, fsync parent. The
    // reducer receives the subsequently read observation, not callback ack.
    let identity = |v: Version| {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&PROFILE);
        bytes.extend_from_slice(&v.generation.to_le_bytes());
        bytes.extend_from_slice(&v.source_binding_sha256);
        bytes.extend_from_slice(&v.tree.primary_sha256);
        bytes.extend_from_slice(&v.tree.tree_sha256);
        bytes.extend_from_slice(&v.runtime_sha256.unwrap());
        bytes.extend_from_slice(&v.operation.unwrap());
        bytes
    };
    let expected_bytes = identity(candidate);
    let tmp = f.path("metadata.tmp");
    let mut file = File::create(&tmp).unwrap();
    file.write_all(&expected_bytes).unwrap();
    file.sync_all().unwrap();
    drop(file);
    fs::rename(tmp, f.path("metadata")).unwrap();
    File::open(f.root()).unwrap().sync_all().unwrap();
    assert_eq!(
        recover(f.root(), PROFILE, MetadataObservation::Unknown).unwrap(),
        Recovery::Uncertain
    );
    let actual = fs::read(f.path("metadata")).unwrap();
    let actual_profile: [u8; 16] = actual[..16].try_into().unwrap();
    let readback = Version {
        generation: u64::from_le_bytes(actual[16..24].try_into().unwrap()),
        source_binding_sha256: actual[24..56].try_into().unwrap(),
        tree: TreeFingerprint {
            primary_sha256: actual[56..88].try_into().unwrap(),
            tree_sha256: actual[88..120].try_into().unwrap(),
        },
        runtime_sha256: Some(actual[120..152].try_into().unwrap()),
        operation: Some(actual[152..168].try_into().unwrap()),
    };
    assert_eq!(readback, candidate);
    assert_eq!(
        recover(
            f.root(),
            PROFILE,
            MetadataObservation::Settled {
                profile: actual_profile,
                installed: Some(readback)
            }
        )
        .unwrap(),
        Recovery::Committed
    );
    f.expected(INSTALLED, Some(candidate));
    f.clean();
}
#[test]
fn already_cleaned_old_backup_after_metadata_commit_is_idempotent() {
    let f = Fixture::new();
    let (old, new) = f.initial();
    let _ = prepare(f.root(), PROFILE, Some(old), new, seen(Some(old)))
        .unwrap()
        .place(seen(Some(old)))
        .unwrap();
    fs::remove_dir_all(f.path(PREVIOUS)).unwrap();
    assert_eq!(
        recover(f.root(), PROFILE, seen(Some(new))).unwrap(),
        Recovery::Committed
    );
    f.expected(INSTALLED, Some(new));
    f.clean();
}
#[test]
fn stale_prior_source_generation_metadata_and_unvalidated_candidate_refused_before_effect() {
    let f = Fixture::new();
    let (old, new) = f.initial();
    prepare_fail(
        prepare(f.root(), PROFILE, Some(old), new, seen(Some(new))),
        Error::Changed,
    );
    let replaced = Version {
        source_binding_sha256: [9; 32],
        ..old
    };
    prepare_fail(
        prepare(f.root(), PROFILE, Some(old), new, seen(Some(replaced))),
        Error::Changed,
    );
    for invalid in [
        Version {
            runtime_sha256: None,
            ..new
        },
        Version {
            operation: None,
            ..new
        },
        Version {
            generation: 8,
            ..new
        },
    ] {
        prepare_fail(
            prepare(f.root(), PROFILE, Some(old), invalid, seen(Some(old))),
            Error::Invalid,
        );
    }
    assert!(!f.path(CHECKPOINT).exists());
    f.expected(INSTALLED, Some(old));
    f.expected(STAGED, Some(new));
    let p = prepare(f.root(), PROFILE, Some(old), new, seen(Some(old))).unwrap();
    place_fail(p.place(MetadataObservation::Unknown), Error::Changed);
    assert!(f.path(CHECKPOINT).exists());
    f.expected(INSTALLED, Some(old));
    assert_eq!(
        recover(f.root(), PROFILE, seen(Some(old))).unwrap(),
        Recovery::RolledBack
    );
}
#[test]
fn tampered_tree_and_unrecognized_or_partial_backup_preserve_evidence() {
    let f = Fixture::new();
    let (old, new) = f.initial();
    let p = prepare(f.root(), PROFILE, Some(old), new, seen(Some(old))).unwrap();
    fs::write(f.path(STAGED).join("providers/cache.yaml"), b"drift").unwrap();
    place_fail(p.place(seen(Some(old))), Error::Conflict);
    f.expected(INSTALLED, Some(old));
    assert!(f.path(CHECKPOINT).exists());
    assert_eq!(
        recover(f.root(), PROFILE, seen(Some(old))).unwrap_err(),
        Error::Conflict
    );
    fs::write(
        f.path(STAGED).join("providers/cache.yaml"),
        b"fixture-cache",
    )
    .unwrap();
    assert_eq!(
        recover(f.root(), PROFILE, seen(Some(old))).unwrap(),
        Recovery::RolledBack
    );
    let _ = prepare(f.root(), PROFILE, Some(old), new, seen(Some(old)))
        .unwrap()
        .place(seen(Some(old)))
        .unwrap();
    fs::remove_file(f.path(PREVIOUS).join("providers/cache.yaml")).unwrap();
    assert_eq!(
        recover(f.root(), PROFILE, seen(Some(new))).unwrap_err(),
        Error::Conflict
    );
    assert!(f.path(PREVIOUS).exists());
    assert!(f.path(CHECKPOINT).exists());
    f.expected(INSTALLED, Some(new));
}
#[test]
fn bad_checkpoint_version_checksum_and_orphan_prior_never_overwritten() {
    let f = Fixture::new();
    let (old, new) = f.initial();
    fs::create_dir(f.path(PREVIOUS)).unwrap();
    prepare_fail(
        prepare(f.root(), PROFILE, Some(old), new, seen(Some(old))),
        Error::Invalid,
    );
    // Empty orphan backup cannot be mistaken for no-checkpoint settled state.
    assert_eq!(
        recover(f.root(), PROFILE, seen(Some(old))).unwrap_err(),
        Error::Conflict
    );
    fs::remove_dir(f.path(PREVIOUS)).unwrap();
    let p = prepare(f.root(), PROFILE, Some(old), new, seen(Some(old))).unwrap();
    drop(p);
    let b = fs::read(f.path(CHECKPOINT)).unwrap();
    assert!(!b.windows(b"old-fixture".len()).any(|x| x == b"old-fixture"));
    let mut damaged = b.clone();
    damaged[0] ^= 1;
    fs::write(f.path(CHECKPOINT), &damaged).unwrap();
    assert_eq!(
        recover(f.root(), PROFILE, seen(Some(old))).unwrap_err(),
        Error::Conflict
    );
    // Recompute checksum of unrecognized marker version; still invalid.
    let body = damaged.len() - 32;
    let digest = Sha256::digest(&damaged[..body]);
    damaged[body..].copy_from_slice(&digest);
    fs::write(f.path(CHECKPOINT), damaged).unwrap();
    assert_eq!(
        recover(f.root(), PROFILE, seen(Some(old))).unwrap_err(),
        Error::Conflict
    );
    f.expected(INSTALLED, Some(old));
    f.expected(STAGED, Some(new));
}
#[test]
fn exact_tree_digest_stable_order_sensitive_bytes_and_rejects_symlink_hardlink_limits() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let a = f.tree(STAGED, b"primary");
    assert_eq!(fingerprint(&f.path(STAGED)).unwrap(), a);
    fs::write(f.path(STAGED).join("providers/cache.yaml"), b"changed").unwrap();
    assert_ne!(fingerprint(&f.path(STAGED)).unwrap(), a);
    fs::write(
        f.path(STAGED).join("providers/cache.yaml"),
        b"fixture-cache",
    )
    .unwrap();
    assert_eq!(fingerprint(&f.path(STAGED)).unwrap(), a);
    let link = f.path(STAGED).join("link");
    symlink(f.path(STAGED).join("config.yaml"), &link).unwrap();
    assert_eq!(fingerprint(&f.path(STAGED)).unwrap_err(), Error::Invalid);
    fs::remove_file(&link).unwrap();
    fs::hard_link(f.path(STAGED).join("config.yaml"), &link).unwrap();
    assert_eq!(fingerprint(&f.path(STAGED)).unwrap_err(), Error::Invalid);
    fs::remove_file(link).unwrap();
    fs::write(
        f.path(STAGED).join("config.yaml"),
        vec![0u8; 8 * 1024 * 1024 + 1],
    )
    .unwrap();
    assert_eq!(fingerprint(&f.path(STAGED)).unwrap_err(), Error::Invalid);
}

#[test]
fn real_process_exit_after_durable_checkpoint_or_placement_reopens_and_recovers() {
    const CHILD_PATH: &str = "LXSEEK_SYNTHETIC_INSTALL_CHILD_ROOT";
    const CHILD_PHASE: &str = "LXSEEK_SYNTHETIC_INSTALL_CHILD_PHASE";
    if let Some(path) = std::env::var_os(CHILD_PATH) {
        let root = PathBuf::from(path);
        // Only this test's synthetic private /tmp tree, never real config.
        assert!(root.parent() == Some(std::env::temp_dir().as_path()));
        assert!(root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("lxseek-profile-install-fixture-"));
        let old = Version {
            generation: 8,
            source_binding_sha256: [3; 32],
            tree: fingerprint(&root.join(INSTALLED)).unwrap(),
            runtime_sha256: None,
            operation: None,
        };
        let new = Version {
            generation: 9,
            source_binding_sha256: [4; 32],
            tree: fingerprint(&root.join(STAGED)).unwrap(),
            runtime_sha256: Some([5; 32]),
            operation: Some([6; 16]),
        };
        let prepared = prepare(&root, PROFILE, Some(old), new, seen(Some(old))).unwrap();
        if std::env::var(CHILD_PHASE).unwrap() == "placed" {
            let _ = prepared.place(seen(Some(old))).unwrap();
        }
        // Use process exit intentionally: no Drop/automatic cleanup of the
        // prepare capability, and no metadata commit acknowledgement.
        std::process::exit(71);
    }
    for phase in ["prepared", "placed"] {
        let f = Fixture::new();
        let (old, new) = f.initial();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "real_process_exit_after_durable_checkpoint_or_placement_reopens_and_recovers",
            ])
            .env(CHILD_PATH, f.root())
            .env(CHILD_PHASE, phase)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(71));
        assert!(f.path(CHECKPOINT).exists());
        if phase == "placed" {
            f.expected(INSTALLED, Some(new));
            f.expected(PREVIOUS, Some(old));
        } else {
            f.expected(INSTALLED, Some(old));
            f.expected(STAGED, Some(new));
        }
        assert_eq!(
            recover(f.root(), PROFILE, MetadataObservation::Unknown).unwrap(),
            Recovery::Uncertain
        );
        assert_eq!(
            recover(f.root(), PROFILE, seen(Some(old))).unwrap(),
            Recovery::RolledBack
        );
        f.expected(INSTALLED, Some(old));
        f.expected(STAGED, Some(new));
        f.clean();
    }
}

#[test]
fn projection_reads_only_verified_installed_bytes() {
    let f = Fixture::new();
    let (old, new) = f.initial();
    let current = seen(Some(old));
    let read = |obs| project_installed(f.root(), PROFILE, old, obs, |b| b == b"old-fixture");
    assert_eq!(read(current), Ok(true));
    assert_eq!(read(seen(Some(new))), Err(Error::Conflict));
    assert_eq!(read(MetadataObservation::Unknown), Err(Error::Conflict));
    let pending = prepare(f.root(), PROFILE, Some(old), new, current).unwrap();
    assert_eq!(read(current), Err(Error::CheckpointRequired));
    let _ = pending.place(current).unwrap();
    assert_eq!(read(current), Err(Error::CheckpointRequired));
}

#[test]
fn projection_never_exposes_bytes_from_a_changed_tree() {
    for path in ["config.yaml", "providers/cache.yaml"] {
        let f = Fixture::new();
        let (old, _) = f.initial();
        fs::write(f.path(INSTALLED).join(path), b"replacement").unwrap();
        let result = project_installed::<()>(f.root(), PROFILE, old, seen(Some(old)), |_| {
            panic!("unverified content reached projection")
        });
        assert_eq!(result, Err(Error::Changed));
    }
}
