#![cfg(all(unix, feature = "runtime-settlement"))]
use control::{
    ActorId, Counter, EngineState, Grant, GrantEpoch, OwnerEpoch, Permission, ProfileId,
    ProfileRevision, SnapshotToken,
};
use lxseek_rust_control as control;
use lxseek_rust_module_lifecycle as life;
use lxseek_rust_profile_install::{runtime_settlement::*, *};
use sha2::{Digest as _, Sha256};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

const PROFILE: [u8; 16] = [17; 16];
static COUNT: AtomicU64 = AtomicU64::new(0);
fn sha(b: &[u8]) -> [u8; 32] {
    Sha256::digest(b).into()
}
fn owner(n: u8) -> life::Owner {
    life::Owner {
        boot: life::OpaqueId::new([1; 16]).unwrap(),
        nonce: life::OpaqueId::new([n; 16]).unwrap(),
        serial: 1,
    }
}
fn metadata(v: Version) -> MetadataObservation {
    MetadataObservation::Settled {
        profile: PROFILE,
        installed: Some(v),
    }
}
fn token(v: Version) -> SnapshotToken {
    SnapshotToken {
        owner: OwnerEpoch::new([2; 16]).unwrap(),
        profile: Some(ProfileRevision {
            profile: ProfileId::new(PROFILE).unwrap(),
            revision: Counter(v.generation),
        }),
        generation: Counter(40),
        state_version: Counter(90),
    }
}
fn status(t: SnapshotToken, state: EngineState) -> control::ReadStatus {
    let mut c = control::ControlState::new(
        control::Observation {
            token: t,
            state,
            mode: None,
            capabilities: Default::default(),
            groups: vec![],
        },
        Counter(1),
    )
    .unwrap();
    let grant = Grant {
        actor: ActorId::new([3; 16]).unwrap(),
        epoch: GrantEpoch::new([4; 16]).unwrap(),
        owner: t.owner,
        profile: t.profile.map(|p| p.profile),
        expires_at_ms: Counter(10),
        permissions: [Permission::StatusRead].into(),
    };
    c.read_status(&grant, Counter(2)).unwrap()
}

struct Fixture {
    root: PathBuf,
    old: Version,
    new: Version,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "lxseek-install-settlement-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let version = |slot: &str, bytes: &[u8], generation: u64, op: u8| {
            let path = root.join(slot);
            fs::create_dir(&path).unwrap();
            fs::write(path.join("config.yaml"), bytes).unwrap();
            fs::write(path.join("cache"), b"synthetic-cache").unwrap();
            Version {
                generation,
                tree: fingerprint(&path).unwrap(),
                source_binding_sha256: [op; 32],
                runtime_sha256: Some(sha(bytes)),
                operation: Some([op; 16]),
            }
        };
        // Identical display names/counts, different synthetic config text.
        let old = version(
            INSTALLED,
            b"fixture-node: same\nfixture-revision: old\n",
            8,
            3,
        );
        let new = version(STAGED, b"fixture-node: same\nfixture-revision: new\n", 9, 4);
        Self { root, old, new }
    }
    fn place(&self) {
        let p = prepare(
            &self.root,
            PROFILE,
            Some(self.old),
            self.new,
            metadata(self.old),
        )
        .unwrap();
        assert_eq!(
            p.place(metadata(self.old)).unwrap().into_request(),
            (PROFILE, Some(self.old), self.new)
        );
    }
    fn commit(&self) {
        self.place();
        assert_eq!(
            recover(&self.root, PROFILE, metadata(self.new)).unwrap(),
            Recovery::Committed
        );
        self.unchanged();
    }
    fn unchanged(&self) {
        assert_eq!(
            fingerprint(&self.root.join(INSTALLED)).unwrap(),
            self.new.tree
        );
        assert!(!self.root.join(CHECKPOINT).exists());
        assert!(!self.root.join(PREVIOUS).exists());
    }
    fn scope(&self) -> Scope {
        Scope::new(PROFILE, self.new, owner(1), token(self.new)).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

/// Actual lifecycle reducer transitions with deliberately synthetic host
/// receipts. No real process, controller request or OS readiness claim.
fn lifecycle(who: life::Owner, digest: [u8; 32], ready: bool) -> life::Lifecycle {
    use life::*;
    let initial = Intent::initial();
    let claimed = initial.claim(who, Manager::Enabled).unwrap();
    let (mut l, recover) =
        Lifecycle::from_claim(initial, claimed, who, Manager::Enabled, 0).unwrap();
    let Command::Recover { operation, .. } = recover else {
        panic!()
    };
    l.admit_once(recover, 1).unwrap();
    l.recovery_result(operation, CleanupOutcome::VerifiedClean, 2)
        .unwrap();
    l.boot_ready(who, 3).unwrap();
    let config = Digest::new(digest).unwrap();
    let change = IntentChange::UserStart {
        config,
        resume_on_boot: false,
    };
    let committed = l.propose_intent(change).unwrap();
    let validate = l
        .commit_intent(l.intent(), committed, change, 4)
        .unwrap()
        .unwrap();
    let Command::Validate { operation, .. } = validate else {
        panic!()
    };
    l.admit_once(validate, 5).unwrap();
    let spec = ValidatedLaunch {
        config,
        executable: Digest::new([5; 32]).unwrap(),
        expected_uid: 1000,
        requirements: Digest::new([6; 32]).unwrap(),
    };
    let launch = l.validated(operation, Some(spec), 6).unwrap().unwrap();
    let Command::Launch { operation, .. } = launch else {
        panic!()
    };
    l.admit_once(launch, 7).unwrap();
    let child = Child {
        launch: operation,
        pid: 1234,
        start_ticks: 6789,
        uid: 1000,
        executable: spec.executable,
    };
    let verify = l
        .launch_result(operation, LaunchOutcome::Owned(child), 8)
        .unwrap()
        .unwrap();
    let Command::VerifyReady { operation, .. } = verify else {
        panic!()
    };
    if ready {
        l.admit_once(verify, 9).unwrap();
        let r = ReadyReceipt {
            check: operation,
            child,
            effective_config: spec.config,
            actual_requirements: spec.requirements,
            control_session: OpaqueId::new([7; 16]).unwrap(),
            authenticated_readback: true,
            process_verified: true,
            required_resources_verified: true,
        };
        assert!(l.ready_result(operation, Some(r), 10).unwrap().is_none());
        assert!(l.verified_ready_identity().is_some());
    } else {
        assert_eq!(l.phase(), Phase::AwaitingReady);
    }
    l
}
fn inspected(f: &Fixture, s: &control::ReadStatus, l: &life::Lifecycle) -> Settlement {
    let mut reads = 0;
    let result = inspect(&f.root, f.scope(), || {
        reads += 1;
        Observation::capture(metadata(f.new), s, l)
    })
    .unwrap();
    assert_eq!(
        reads,
        if result == Settlement::ScopeStale {
            1
        } else {
            2
        }
    );
    f.unchanged();
    result
}

#[test]
fn exact_historical_digest_even_after_actual_install_is_not_applied() {
    let f = Fixture::new();
    f.commit();
    let l = lifecycle(owner(1), f.new.runtime_sha256.unwrap(), true);
    let s = status(token(f.new), EngineState::Ready);
    assert_eq!(
        inspected(&f, &s, &l),
        Settlement::InstalledVerified {
            runtime: RuntimeStatus::NativeReadbackUnavailable
        }
    );
}
#[test]
fn installed_candidate_and_old_ready_runtime_cannot_match_by_names_or_counts() {
    let f = Fixture::new();
    f.commit();
    let l = lifecycle(owner(1), f.old.runtime_sha256.unwrap(), true);
    let s = status(token(f.new), EngineState::Ready);
    assert_eq!(
        inspected(&f, &s, &l),
        Settlement::InstalledVerified {
            runtime: RuntimeStatus::Stale
        }
    );
}
#[test]
fn awaiting_ready_or_pending_write_stays_unknown() {
    let f = Fixture::new();
    f.commit();
    let l = lifecycle(owner(1), f.new.runtime_sha256.unwrap(), false);
    let s = status(token(f.new), EngineState::Starting);
    assert_eq!(
        inspected(&f, &s, &l),
        Settlement::InstalledVerified {
            runtime: RuntimeStatus::Unknown
        }
    );
    let l = lifecycle(owner(1), f.new.runtime_sha256.unwrap(), true);
    let mut s = status(token(f.new), EngineState::Ready);
    // Simulated lost effect/HTTP response: no native settlement evidence.
    s.write_pending = true;
    assert_eq!(
        inspected(&f, &s, &l),
        Settlement::InstalledVerified {
            runtime: RuntimeStatus::Unknown
        }
    );
}
#[test]
fn stale_owner_profile_generation_or_state_version_is_rejected() {
    let f = Fixture::new();
    f.commit();
    let l = lifecycle(owner(1), f.new.runtime_sha256.unwrap(), true);
    let base = token(f.new);
    let mut wrong_profile = base;
    wrong_profile.profile.as_mut().unwrap().profile = ProfileId::new([55; 16]).unwrap();
    for t in [
        SnapshotToken {
            generation: Counter(39),
            ..base
        },
        SnapshotToken {
            state_version: Counter(91),
            ..base
        },
        SnapshotToken {
            owner: OwnerEpoch::new([99; 16]).unwrap(),
            ..base
        },
        wrong_profile,
    ] {
        assert_eq!(
            inspected(&f, &status(t, EngineState::Ready), &l),
            Settlement::ScopeStale
        );
    }
    // Even a nonexistent root is untouched on an already-retired token.
    let stale = status(wrong_profile, EngineState::Ready);
    assert_eq!(
        inspect(&f.root.join("not-present"), f.scope(), || {
            Observation::capture(metadata(f.new), &stale, &l)
        })
        .unwrap(),
        Settlement::ScopeStale
    );
    let retired = lifecycle(owner(2), f.new.runtime_sha256.unwrap(), true);
    assert_eq!(
        inspected(&f, &status(base, EngineState::Ready), &retired),
        Settlement::ScopeStale
    );
}
#[test]
fn unknown_metadata_before_or_after_does_not_claim_installation() {
    let f = Fixture::new();
    f.commit();
    let l = lifecycle(owner(1), f.new.runtime_sha256.unwrap(), true);
    let s = status(token(f.new), EngineState::Ready);
    for unknown_read in [1, 2] {
        let mut reads = 0;
        assert_eq!(
            inspect(&f.root, f.scope(), || {
                reads += 1;
                Observation::capture(
                    if reads == unknown_read {
                        MetadataObservation::Unknown
                    } else {
                        metadata(f.new)
                    },
                    &s,
                    &l,
                )
            })
            .unwrap(),
            Settlement::MetadataUnknown
        );
        assert_eq!(reads, unknown_read);
        f.unchanged();
    }
}
#[test]
fn changed_metadata_and_unresolved_checkpoint_preserve_evidence() {
    let f = Fixture::new();
    f.place();
    let l = lifecycle(owner(1), f.new.runtime_sha256.unwrap(), true);
    let s = status(token(f.new), EngineState::Ready);
    let result = inspect(&f.root, f.scope(), || {
        Observation::capture(metadata(f.new), &s, &l)
    });
    assert_eq!(result, Err(Error::CheckpointRequired));
    assert!(f.root.join(CHECKPOINT).exists());
    assert_eq!(fingerprint(&f.root.join(PREVIOUS)).unwrap(), f.old.tree);
    assert_eq!(
        recover(&f.root, PROFILE, metadata(f.new)).unwrap(),
        Recovery::Committed
    );
    let mut reads = 0;
    assert_eq!(
        inspect(&f.root, f.scope(), || {
            reads += 1;
            // Same config/tree but different source/operation identity is not a settlement.
            let mut v = f.new;
            if reads == 2 {
                v.operation = Some([99; 16]);
                v.source_binding_sha256 = [98; 32];
            }
            Observation::capture(metadata(v), &s, &l)
        }),
        Err(Error::Conflict)
    );
    f.unchanged();
}
#[test]
fn changed_control_snapshot_during_read_does_not_promote_historical_ready() {
    let f = Fixture::new();
    f.commit();
    let l = lifecycle(owner(1), f.new.runtime_sha256.unwrap(), true);
    let s1 = status(token(f.new), EngineState::Ready);
    let s2 = status(
        SnapshotToken {
            state_version: Counter(91),
            ..token(f.new)
        },
        EngineState::Ready,
    );
    let mut reads = 0;
    assert_eq!(
        inspect(&f.root, f.scope(), || {
            reads += 1;
            Observation::capture(metadata(f.new), if reads == 1 { &s1 } else { &s2 }, &l)
        })
        .unwrap(),
        Settlement::ScopeStale
    );
    assert_eq!(reads, 2);
    f.unchanged();
}
#[test]
fn legacy_missing_validation_and_tampered_tree_cannot_be_applied() {
    let f = Fixture::new();
    let mut prior = f.old;
    prior.runtime_sha256 = None;
    prior.operation = None;
    let l = lifecycle(owner(1), f.old.runtime_sha256.unwrap(), true);
    let s = status(token(prior), EngineState::Ready);
    let scope = Scope::new(PROFILE, prior, owner(1), token(prior)).unwrap();
    assert_eq!(
        inspect(&f.root, scope, || Observation::capture(
            metadata(prior),
            &s,
            &l
        ))
        .unwrap(),
        Settlement::InstalledVerified {
            runtime: RuntimeStatus::LegacyUnverifiable
        }
    );
    fs::write(f.root.join(INSTALLED).join("cache"), b"changed").unwrap();
    assert_eq!(
        inspect(&f.root, scope, || Observation::capture(
            metadata(prior),
            &s,
            &l
        )),
        Err(Error::Changed)
    );
}
