#![cfg(all(
    target_os = "linux",
    target_pointer_width = "64",
    target_endian = "little",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
use lxseek_rust_host::*;
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::fs::{symlink, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

fn digest(path: &Path) -> [u8; 32] {
    Sha256::digest(fs::read(path).unwrap()).into()
}
fn host(path: &Path, hash: [u8; 32], root: &Path) -> PinnedValidationHost {
    PinnedValidationHost::new(
        OperatorSettings::new(path.to_path_buf(), hash, root.to_path_buf()).unwrap(),
    )
}
fn validate(host: &PinnedValidationHost, config: &[u8]) -> Result<ValidationReceipt, HostError> {
    host.validate(TrustedLocalConfig::new(config)?)
}
fn empty(root: &Path) {
    assert_eq!(
        fs::read_dir(root).unwrap().count(),
        0,
        "private validation directory was not cleaned"
    );
}

#[test]
fn input_and_operator_scope_are_bounded() {
    assert!(matches!(
        TrustedLocalConfig::new(b""),
        Err(HostError::InvalidConfig)
    ));
    assert!(matches!(
        TrustedLocalConfig::new(b"a\0b"),
        Err(HostError::InvalidConfig)
    ));
    assert!(matches!(
        TrustedLocalConfig::new(&[0xff]),
        Err(HostError::InvalidConfig)
    ));
    assert!(matches!(
        TrustedLocalConfig::new(&vec![b'a'; MAX_CONFIG_BYTES + 1]),
        Err(HostError::InvalidConfig)
    ));
    assert!(matches!(
        OperatorSettings::new(PathBuf::from("relative"), [1; 32], PathBuf::from("/tmp")),
        Err(HostError::InvalidOperatorSettings)
    ));
    assert!(matches!(
        OperatorSettings::new(PathBuf::from("/fixed"), [0; 32], PathBuf::from("/tmp")),
        Err(HostError::InvalidOperatorSettings)
    ));
}

#[test]
fn hash_failed_symlink_nonregular_and_unprivate_root_do_not_execute() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("root");
    fs::create_dir(&root).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    let fake = base.path().join("not-an-engine");
    fs::write(&fake, b"fixed synthetic nonbinary bytes").unwrap();
    let verified_hash = digest(&fake);
    let h = host(&fake, [1; 32], &root);
    assert_eq!(validate(&h, b"test"), Err(HostError::IntegrityMismatch));
    empty(&root);
    let link = base.path().join("link");
    symlink(&fake, &link).unwrap();
    assert_eq!(
        validate(&host(&link, verified_hash, &root), b"test"),
        Err(HostError::InvalidOperatorSettings)
    );
    empty(&root);
    assert_eq!(
        validate(&host(base.path(), verified_hash, &root), b"test"),
        Err(HostError::InvalidOperatorSettings)
    );
    empty(&root);
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        validate(&host(&fake, verified_hash, &root), b"test"),
        Err(HostError::InvalidOperatorSettings)
    );
    empty(&root);
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    let alias = base.path().join("root-link");
    symlink(&root, &alias).unwrap();
    assert_eq!(
        validate(&host(&fake, verified_hash, &alias), b"test"),
        Err(HostError::InvalidOperatorSettings)
    );
    empty(&root);
    let insecure = base.path().join("public");
    fs::create_dir(&insecure).unwrap();
    fs::set_permissions(&insecure, fs::Permissions::from_mode(0o777)).unwrap();
    let insecure_child = insecure.join("private");
    fs::create_dir(&insecure_child).unwrap();
    fs::set_permissions(&insecure_child, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(
        validate(&host(&fake, verified_hash, &insecure_child), b"test"),
        Err(HostError::InvalidOperatorSettings)
    );
    empty(&insecure_child);
    fs::set_permissions(&insecure, fs::Permissions::from_mode(0o700)).unwrap();
    let alias_parent = base.path().join("alias-parent");
    symlink(&insecure, &alias_parent).unwrap();
    assert_eq!(
        validate(
            &host(&fake, verified_hash, &alias_parent.join("private")),
            b"test"
        ),
        Err(HostError::InvalidOperatorSettings)
    );
    empty(&insecure_child);
    let sparse = base.path().join("oversize");
    fs::File::create(&sparse)
        .unwrap()
        .set_len(MAX_ENGINE_BYTES + 1)
        .unwrap();
    assert_eq!(
        validate(&host(&sparse, verified_hash, &root), b"test"),
        Err(HostError::InvalidOperatorSettings)
    );
    empty(&root);
}

#[test]
fn actual_subprocess_isolation_exit_output_timeout_and_cleanup() {
    let base = tempfile::tempdir().unwrap();
    let binary = base.path().join("fixture");
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/validator_fixture.rs");
    // Test harness only: compile a synthetic fixture, never a command from
    // configuration or the API. The production library has no compiler entry.
    assert!(Command::new("rustc")
        .args(["--edition=2021", "-C", "debuginfo=0"])
        .arg(fixture)
        .arg("-o")
        .arg(&binary)
        .status()
        .unwrap()
        .success());
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let h = host(&binary, digest(&binary), root.path());
    for (input, status, code) in [
        ("fixture: valid", ValidationStatus::Valid, Some(0)),
        ("fixture: reject", ValidationStatus::Rejected, Some(1)),
        ("fixture: crash", ValidationStatus::ProcessFailed, Some(7)),
        ("fixture: signal", ValidationStatus::ProcessFailed, None),
    ] {
        let r = validate(&h, input.as_bytes()).unwrap();
        assert_eq!((r.status, r.exit_code), (status, code), "{r:?}");
        assert!(r.output_bytes <= MAX_OUTPUT_BYTES);
        // Receipt Debug contains only typed state/counts, not engine text.
        assert!(!format!("{r:?}").contains("sensitive-shaped"));
        empty(root.path());
    }
    // Intentionally create an inherited (non-CLOEXEC) regular descriptor,
    // not a network socket. The fixed child must not retain it.
    let file = fs::File::open(&binary).unwrap();
    let fd = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_DUPFD, 200) };
    assert!(fd >= 200);
    let inherited = unsafe { OwnedFd::from_raw_fd(fd) };
    let check = format!("fixture: inherited-fd:{fd}");
    let result = validate(&h, check.as_bytes()).unwrap();
    drop(inherited);
    assert_eq!(
        (result.status, result.exit_code),
        (ValidationStatus::Valid, Some(0))
    );
    empty(root.path());
    let flood = validate(&h, b"fixture: flood").unwrap();
    assert_eq!(flood.status, ValidationStatus::OutputLimit);
    assert_eq!(flood.output_bytes, MAX_OUTPUT_BYTES);
    empty(root.path());
    let start = Instant::now();
    let timed = std::thread::scope(|scope| {
        let running = scope.spawn(|| validate(&h, b"fixture: timeout").unwrap());
        let wait = Instant::now();
        while fs::read_dir(root.path()).unwrap().next().is_none() {
            assert!(wait.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(validate(&h, b"fixture: valid"), Err(HostError::Busy));
        running.join().unwrap()
    });
    assert_eq!(timed.status, ValidationStatus::TimedOut);
    assert!(timed.elapsed_ms >= TIMEOUT_MS);
    assert!(start.elapsed().as_secs() < 35);
    empty(root.path());
    assert_eq!(
        validate(&h, b"fixture: valid").unwrap().status,
        ValidationStatus::Valid
    );
    empty(root.path());
    // Rehash for every validation, not just the constructor.
    fs::write(&binary, b"tampered").unwrap();
    assert_eq!(
        validate(&h, b"fixture: valid"),
        Err(HostError::IntegrityMismatch)
    );
    empty(root.path());
}

const VALID:&[u8]=b"allow-lan: false\nmode: rule\ntun:\n  enable: false\ndns:\n  enable: false\nlogbook:\n  enable: false\ntraffic-ledger:\n  enable: false\nproxies: []\nproxy-groups:\n  - name: Synthetic\n    type: select\n    proxies:\n      - DIRECT\nrules:\n  - MATCH,Synthetic\n";
const INVALID: &[u8] = b"proxy-groups: [\n";

#[test]
#[ignore = "requires independently verified pinned Linux x86_64 Meow v0.34.1 full release bytes; no fetch"]
fn pinned_upstream_release_valid_and_invalid_configuration() {
    // Path only from the explicit local test runner, never from ordinary
    // API/configuration. Fixed verified release digest from prior build.
    let binary = PathBuf::from(
        std::env::var_os("LXSEEK_TEST_MEOW_PATH").expect("provide trusted pinned local artifact"),
    );
    let expected_hex = b"990dffabee8b03994992c3f51073dfefcf394e86c08b249fd47a7b2e470080bc";
    let mut expected = [0u8; 32];
    for (i, chunk) in expected_hex.as_chunks::<2>().0.iter().enumerate() {
        expected[i] = u8::from_str_radix(std::str::from_utf8(chunk).unwrap(), 16).unwrap();
    }
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let h = host(&binary, expected, root.path());
    let ok = validate(&h, VALID).unwrap();
    assert_eq!(
        (ok.status, ok.exit_code),
        (ValidationStatus::Valid, Some(0)),
        "{ok:?}"
    );
    assert!(ok.output_bytes <= MAX_OUTPUT_BYTES);
    empty(root.path());
    let bad = validate(&h, INVALID).unwrap();
    assert_eq!(
        (bad.status, bad.exit_code),
        (ValidationStatus::Rejected, Some(1)),
        "{bad:?}"
    );
    assert!(bad.output_bytes <= MAX_OUTPUT_BYTES);
    empty(root.path());
    println!("pinned release: valid={ok:?}, invalid={bad:?}");
}
