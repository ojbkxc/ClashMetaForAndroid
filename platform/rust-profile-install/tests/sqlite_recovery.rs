#![cfg(unix)]
// Host-only: actual filesystem transaction plus Python's actual SQLite library.
// No product database migration, network, Android runtime or account service.
use lxseek_rust_profile_install::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
};
const PROFILE: [u8; 16] = [17; 16];
const CHILD_ROOT: &str = "LXSEEK_SQLITE_FIXTURE_ROOT";
const CHILD_PHASE: &str = "LXSEEK_SQLITE_FIXTURE_PHASE";
const CHILD_PRIOR: &str = "LXSEEK_SQLITE_FIXTURE_PRIOR";
const SQL: &str = include_str!("fixtures/sqlite_authority.py");
static COUNT: AtomicU64 = AtomicU64::new(0);

fn source() -> [u8; 32] {
    Sha256::digest(b"Url\0https://example.invalid/fixture").into()
}
fn version(root: &Path, old: bool) -> Version {
    let tree = fingerprint(&root.join(if old { INSTALLED } else { STAGED })).unwrap();
    Version {
        generation: if old { 8 } else { 9 },
        source_binding_sha256: source(),
        tree,
        runtime_sha256: (!old).then_some([5; 32]),
        operation: (!old).then_some([6; 16]),
    }
}
fn encode(v: Option<Version>) -> String {
    let Some(v) = v else {
        return "none".into();
    };
    let mut bytes = Vec::with_capacity(152);
    bytes.extend(v.generation.to_le_bytes());
    bytes.extend(v.source_binding_sha256);
    bytes.extend(v.tree.primary_sha256);
    bytes.extend(v.tree.tree_sha256);
    bytes.extend(v.runtime_sha256.unwrap_or([0; 32]));
    bytes.extend(v.operation.unwrap_or([0; 16]));
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
fn decode(s: &str) -> Option<Version> {
    if s.len() != 304 {
        return None;
    }
    let bytes: Vec<_> = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect::<Option<_>>()?;
    let runtime: [u8; 32] = bytes[104..136].try_into().ok()?;
    let operation: [u8; 16] = bytes[136..152].try_into().ok()?;
    Some(Version {
        generation: u64::from_le_bytes(bytes[..8].try_into().ok()?),
        source_binding_sha256: bytes[8..40].try_into().ok()?,
        tree: TreeFingerprint {
            primary_sha256: bytes[40..72].try_into().ok()?,
            tree_sha256: bytes[72..104].try_into().ok()?,
        },
        runtime_sha256: (runtime != [0; 32]).then_some(runtime),
        operation: (operation != [0; 16]).then_some(operation),
    })
}
fn seen(installed: Option<Version>) -> MetadataObservation {
    MetadataObservation::Settled {
        profile: PROFILE,
        installed,
    }
}
fn sql(root: &Path, args: &[&str]) -> Output {
    Command::new("python3")
        .args(["-B", "-c", SQL])
        .arg(root)
        .args(args)
        .output()
        .expect("test requires Python 3 stdlib SQLite")
}
fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "fixture SQLite command failed: {:?}",
        output.status
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
fn observe(root: &Path, old: Option<Version>) -> MetadataObservation {
    let response = sql(root, &["read", &encode(old)]);
    if !response.status.success() {
        // An unavailable authoritative DB is never a definite old/new row.
        return MetadataObservation::Unknown;
    }
    let result = success(response);
    match result.as_str() {
        "none" => seen(None),
        "unknown" => MetadataObservation::Unknown,
        s => decode(s).map_or(MetadataObservation::Unknown, |v| seen(Some(v))),
    }
}
fn sync(root: &Path) {
    File::open(root).unwrap().sync_all().unwrap();
}
struct Fixture {
    root: PathBuf,
    old: Option<Version>,
    new: Version,
}
impl Fixture {
    fn new(prior: bool) -> Self {
        let root = std::env::temp_dir().join(format!(
            "lxseek-sqlite-install-fixture-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        for (name, contents) in [
            (INSTALLED, b"old synthetic".as_slice()),
            (STAGED, b"new synthetic"),
        ] {
            if name == INSTALLED && !prior {
                continue;
            }
            let dir = root.join(name);
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("config.yaml"), contents).unwrap();
            fs::create_dir(dir.join("providers")).unwrap();
            fs::write(dir.join("providers/cache"), contents).unwrap();
        }
        success(sql(&root, &["init", if prior { "old" } else { "fresh" }]));
        let old = prior.then(|| version(&root, true));
        let new = version(&root, false);
        assert_eq!(observe(&root, old), seen(old));
        Self { root, old, new }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
    fn place(&self) {
        let initial = observe(&self.root, self.old);
        let p = prepare(&self.root, PROFILE, self.old, self.new, initial).unwrap();
        let req = p
            .place(observe(&self.root, self.old))
            .unwrap()
            .into_request();
        assert_eq!(req, (PROFILE, self.old, self.new));
    }
    fn commit(&self, phase: &str) -> Output {
        sql(
            &self.root,
            &["commit", &encode(self.old), &encode(Some(self.new)), phase],
        )
    }
    fn check_tree(&self, name: &str, expected: Option<Version>) {
        if let Some(v) = expected {
            assert_eq!(fingerprint(&self.path(name)).unwrap(), v.tree);
        } else {
            assert!(!self.path(name).exists());
        }
    }
    fn settle(&self, committed: bool) {
        let observed = observe(&self.root, self.old);
        let expected = if committed { Some(self.new) } else { self.old };
        assert_eq!(observed, seen(expected));
        assert_eq!(
            recover(&self.root, PROFILE, observed).unwrap(),
            if committed {
                Recovery::Committed
            } else {
                Recovery::RolledBack
            }
        );
        assert!(!self.path(CHECKPOINT).exists());
        self.check_tree(INSTALLED, expected);
        self.check_tree(PREVIOUS, None);
        self.check_tree(STAGED, if committed { None } else { Some(self.new) });
        assert_eq!(
            recover(&self.root, PROFILE, observed).unwrap(),
            Recovery::NoCheckpoint
        );
        assert_eq!(
            success(sql(&self.root, &["legacy_read"])),
            if expected.is_some() { "same" } else { "fresh" }
        );
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        // Test-owned scratch data only. No product cleanup.
        fs::remove_dir_all(&self.root).unwrap();
    }
}

#[test]
fn sqlite_crash_during_atomic_commit_or_lost_ack_recovers_using_actual_readback() {
    for prior in [false, true] {
        for (phase, code, committed) in [
            ("before_receipt", 71, false),
            ("before_commit", 72, false),
            ("lost_ack", 73, true),
        ] {
            let f = Fixture::new(prior);
            f.place();
            assert_eq!(
                recover(&f.root, PROFILE, MetadataObservation::Unknown).unwrap(),
                Recovery::Uncertain
            );
            let child = f.commit(phase);
            assert_eq!(
                child.status.code(),
                Some(code),
                "SQLite crash point did not execute"
            );
            // Reopens SQLite independently; the callback died, including on
            // actual commit. Old/new Imported values are intentionally equal.
            f.settle(committed);
        }
    }
}

#[test]
fn filesystem_crash_boundaries_reopen_sqlite_and_preserve_exact_trees() {
    if let Some(root) = std::env::var_os(CHILD_ROOT) {
        let root = PathBuf::from(root);
        assert!(root.parent() == Some(std::env::temp_dir().as_path()));
        assert!(root
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("lxseek-sqlite-install-fixture-"));
        let prior = std::env::var(CHILD_PRIOR).unwrap() == "yes";
        let old = prior.then(|| version(&root, true));
        let new = version(&root, false);
        let prepared = prepare(&root, PROFILE, old, new, observe(&root, old)).unwrap();
        match std::env::var(CHILD_PHASE).unwrap().as_str() {
            "checkpoint" => drop(prepared),
            "first_rename" => {
                assert!(prior);
                drop(prepared);
                fs::rename(root.join(INSTALLED), root.join(PREVIOUS)).unwrap();
                sync(&root);
            }
            "placed" => {
                let _ = prepared.place(observe(&root, old)).unwrap();
            }
            "reverse_first" => {
                let _ = prepared.place(observe(&root, old)).unwrap();
                fs::rename(root.join(INSTALLED), root.join(STAGED)).unwrap();
                sync(&root);
            }
            _ => panic!("unknown synthetic crash phase"),
        }
        std::process::exit(75);
    }
    for prior in [false, true] {
        for phase in ["checkpoint", "first_rename", "placed", "reverse_first"] {
            if !prior && phase == "first_rename" {
                continue;
            }
            let f = Fixture::new(prior);
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "filesystem_crash_boundaries_reopen_sqlite_and_preserve_exact_trees",
                ])
                .env(CHILD_ROOT, &f.root)
                .env(CHILD_PHASE, phase)
                .env(CHILD_PRIOR, if prior { "yes" } else { "no" })
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(75));
            assert!(f.path(CHECKPOINT).exists());
            f.settle(false);
        }
    }
}

#[test]
fn actual_receipt_does_not_authorize_partial_or_unknown_backup_cleanup() {
    for mutation in ["third_row", "stale_nonce", "partial_backup"] {
        let f = Fixture::new(true);
        f.place();
        success(f.commit("clean"));
        if mutation == "partial_backup" {
            fs::remove_file(f.path(PREVIOUS).join("providers/cache")).unwrap();
            assert_eq!(observe(&f.root, f.old), seen(Some(f.new)));
            assert_eq!(
                recover(&f.root, PROFILE, observe(&f.root, f.old)),
                Err(Error::Conflict)
            );
            assert!(f.path(PREVIOUS).join("config.yaml").is_file());
        } else {
            success(sql(&f.root, &["mutate", mutation]));
            assert_eq!(observe(&f.root, f.old), MetadataObservation::Unknown);
            assert_eq!(
                recover(&f.root, PROFILE, MetadataObservation::Unknown),
                Ok(Recovery::Uncertain)
            );
            f.check_tree(PREVIOUS, f.old);
        }
        assert!(f.path(CHECKPOINT).is_file());
        f.check_tree(INSTALLED, Some(f.new));
    }
}

#[test]
fn revoked_generation_and_changed_draft_cannot_commit_candidate() {
    for mutation in ["revoke", "pending_changed"] {
        let f = Fixture::new(true);
        f.place();
        success(sql(&f.root, &["mutate", mutation]));
        assert_eq!(f.commit("clean").status.code(), Some(74));
        if mutation == "revoke" {
            // Definitive old DB row permits rollback under synthetic owner
            // exclusion, not activation of a revoked account.
            f.settle(false);
        } else {
            assert_eq!(observe(&f.root, f.old), MetadataObservation::Unknown);
            assert_eq!(
                recover(&f.root, PROFILE, MetadataObservation::Unknown),
                Ok(Recovery::Uncertain)
            );
            f.check_tree(PREVIOUS, f.old);
            f.check_tree(INSTALLED, Some(f.new));
            assert!(f.path(CHECKPOINT).is_file());
        }
    }
}

#[test]
fn busy_authority_cannot_turn_old_row_into_rollback_until_writer_fenced() {
    let f = Fixture::new(true);
    f.place();
    let mut writer = Command::new("python3")
        .args(["-B", "-c", SQL])
        .arg(&f.root)
        .arg("hold")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("test requires Python 3 stdlib SQLite");
    let mut ready = String::new();
    BufReader::new(writer.stdout.take().unwrap())
        .read_line(&mut ready)
        .unwrap();
    assert_eq!(ready, "locked\n");
    let actual = observe(&f.root, f.old);
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(b"release\n")
        .unwrap();
    assert!(writer.wait().unwrap().success());
    assert_eq!(actual, MetadataObservation::Unknown);
    assert_eq!(recover(&f.root, PROFILE, actual), Ok(Recovery::Uncertain));
    assert!(f.path(CHECKPOINT).is_file());
    f.check_tree(PREVIOUS, f.old);
    f.check_tree(INSTALLED, Some(f.new));
    f.settle(false);
}

#[test]
fn exact_committed_receipt_can_finalize_after_old_backup_already_retired() {
    let f = Fixture::new(true);
    f.place();
    assert_eq!(f.commit("lost_ack").status.code(), Some(73));
    // The existing filesystem transaction accepts this already-cleaned layout
    // only with the independently verified new DB receipt.
    assert_eq!(observe(&f.root, f.old), seen(Some(f.new)));
    fs::remove_dir_all(f.path(PREVIOUS)).unwrap();
    sync(&f.root);
    assert_eq!(
        recover(&f.root, PROFILE, MetadataObservation::Unknown),
        Ok(Recovery::Uncertain)
    );
    assert!(f.path(CHECKPOINT).exists());
    f.settle(true);
}
