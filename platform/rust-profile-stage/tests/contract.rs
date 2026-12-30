use lxseek_rust_profile_stage::*;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Cursor, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

struct Fixture(PathBuf);
static COUNT: AtomicU64 = AtomicU64::new(0);
impl Fixture {
    fn new() -> Self {
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let p =
            std::env::temp_dir().join(format!("lxseek-stage-fixture-{}-{n}", std::process::id()));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
    fn dir(&self) -> &Path {
        &self.0
    }
    fn primary(&self) -> PathBuf {
        self.0.join("config.yaml")
    }
    fn write(&self, b: &[u8]) {
        fs::write(self.primary(), b).unwrap();
    }
    fn assert_primary(&self, b: &[u8]) {
        assert_eq!(fs::read(self.primary()).unwrap(), b);
    }
    fn entries(&self) -> usize {
        fs::read_dir(&self.0).unwrap().count()
    }
    fn temp(&self, n: u8) -> PathBuf {
        self.0
            .join(format!(".download-{}", format!("{n:02x}").repeat(16)))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).expect("fixture cleanup");
    }
}
fn state(b: &[u8]) -> PrimaryState {
    PrimaryState::Exact {
        bytes: b.len() as u64,
        sha256: Sha256::digest(b).into(),
    }
}
fn err(stage: Result<DownloadStage, StageError>, expected: StageError) {
    match stage {
        Err(e) => assert_eq!(e, expected),
        Ok(_) => panic!("expected stage failure"),
    }
}
struct Broken {
    sent: bool,
}
impl Read for Broken {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.sent {
            Err(io::Error::other("never-print-token=fixture"))
        } else {
            self.sent = true;
            buf[..4].copy_from_slice(b"part");
            Ok(4)
        }
    }
}
#[test]
fn original_go_store_semantics_complete_only_and_private_error() {
    let f = Fixture::new();
    let v = b"known-good";
    let stage = prepare_download(
        f.dir(),
        PrimaryState::Absent,
        [1; 16],
        Some(v.len() as u64),
        Cursor::new(v),
    )
    .unwrap();
    assert_eq!(stage.candidate_state(), state(v));
    assert_eq!(primary_state(f.dir()).unwrap(), PrimaryState::Absent);
    assert_eq!(f.entries(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(f.temp(1)).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let pubd = stage.publish().unwrap();
    assert_eq!(pubd.state, state(v));
    #[cfg(unix)]
    assert_eq!(pubd.durability, Durability::FileAndDirectorySynced);
    f.assert_primary(v);
    assert_eq!(f.entries(), 1);
    err(
        prepare_download(f.dir(), state(v), [2; 16], None, Broken { sent: false }),
        StageError::Network,
    );
    assert_eq!(StageError::Network.to_string(), "subscription:network");
    err(
        prepare_download(f.dir(), state(v), [2; 16], None, Cursor::new(b"")),
        StageError::Invalid,
    );
    f.assert_primary(v);
    assert_eq!(f.entries(), 1);
}
#[test]
fn truncation_overrun_cancellation_and_bounds_preserve_previous() {
    let f = Fixture::new();
    let old = b"previous";
    f.write(old);
    for size in [0, 1, 10] {
        err(
            prepare_download(
                f.dir(),
                state(old),
                [2; 16],
                Some(size),
                Cursor::new(b"new"),
            ),
            StageError::Invalid,
        );
        f.assert_primary(old);
        assert_eq!(f.entries(), 1);
    }
    err(
        prepare_download(
            f.dir(),
            state(old),
            [2; 16],
            Some(MAX_PROFILE_BYTES + 1),
            Cursor::new(b"new"),
        ),
        StageError::Invalid,
    );
    err(
        prepare_download(
            f.dir(),
            state(old),
            [2; 16],
            None,
            io::repeat(b'x').take(MAX_PROFILE_BYTES + 1),
        ),
        StageError::Invalid,
    );
    f.assert_primary(old);
    assert_eq!(f.entries(), 1);
    let stage = prepare_download(
        f.dir(),
        state(old),
        [2; 16],
        Some(MAX_PROFILE_BYTES),
        io::repeat(b'x').take(MAX_PROFILE_BYTES),
    )
    .unwrap();
    assert_eq!(
        stage.candidate_state(),
        state(&vec![b'x'; MAX_PROFILE_BYTES as usize])
    );
    drop(stage);
    f.assert_primary(old);
    assert_eq!(f.entries(), 1);
}
#[test]
fn stale_primary_and_modified_candidate_or_collision_do_not_publish() {
    let f = Fixture::new();
    f.write(b"old");
    let a = prepare_download(f.dir(), state(b"old"), [1; 16], None, Cursor::new(b"a")).unwrap();
    let b = prepare_download(f.dir(), state(b"old"), [2; 16], None, Cursor::new(b"b")).unwrap();
    a.publish().unwrap();
    assert_eq!(b.publish().unwrap_err(), StageError::Changed);
    f.assert_primary(b"a");
    assert_eq!(f.entries(), 1);
    let stage = prepare_download(
        f.dir(),
        state(b"a"),
        [3; 16],
        None,
        Cursor::new(b"candidate"),
    )
    .unwrap();
    fs::write(f.temp(3), b"changed!!").unwrap();
    assert_eq!(stage.publish().unwrap_err(), StageError::Changed);
    f.assert_primary(b"a");
    assert_eq!(f.entries(), 1);
    fs::write(f.temp(4), b"foreign").unwrap();
    err(
        prepare_download(
            f.dir(),
            state(b"a"),
            [4; 16],
            None,
            Cursor::new(b"replacement"),
        ),
        StageError::Storage,
    );
    assert_eq!(fs::read(f.temp(4)).unwrap(), b"foreign");
    f.assert_primary(b"a");
    err(
        prepare_download(
            f.dir(),
            state(b"a"),
            [0; 16],
            None,
            Cursor::new(b"replacement"),
        ),
        StageError::Invalid,
    );
}
#[test]
fn empty_or_legacy_bounded_previous_candidate_can_be_replaced_but_not_overlong_input() {
    let f = Fixture::new();
    f.write(b"");
    assert_eq!(primary_state(f.dir()).unwrap(), state(b""));
    let old = vec![b'z'; MAX_PROFILE_BYTES as usize + 1];
    f.write(&old);
    let p = primary_state(f.dir()).unwrap();
    assert_eq!(p, state(&old));
    let stage = prepare_download(f.dir(), p, [1; 16], None, Cursor::new(b"valid")).unwrap();
    stage.publish().unwrap();
    f.assert_primary(b"valid");
    assert_eq!(f.entries(), 1);
}
#[cfg(unix)]
#[test]
fn symlink_primary_directory_temp_never_followed() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let other = Fixture::new();
    other.write(b"sentinel");
    symlink(other.primary(), f.primary()).unwrap();
    assert_eq!(primary_state(f.dir()).unwrap_err(), StageError::Invalid);
    err(
        prepare_download(
            f.dir(),
            PrimaryState::Absent,
            [1; 16],
            None,
            Cursor::new(b"bad"),
        ),
        StageError::Invalid,
    );
    other.assert_primary(b"sentinel");
    fs::remove_file(f.primary()).unwrap();
    symlink(other.dir(), f.dir().join("fake-dir")).unwrap();
    assert_eq!(
        primary_state(&f.dir().join("fake-dir")).unwrap_err(),
        StageError::Storage
    );
    symlink(other.primary(), f.temp(1)).unwrap();
    err(
        prepare_download(
            f.dir(),
            PrimaryState::Absent,
            [1; 16],
            None,
            Cursor::new(b"bad"),
        ),
        StageError::Storage,
    );
    assert!(fs::symlink_metadata(f.temp(1))
        .unwrap()
        .file_type()
        .is_symlink());
    other.assert_primary(b"sentinel");
}

#[test]
fn go_metadata_fixture_normalizes_known_headers_only() {
    let m = clean_subscription_metadata(
        &["UpLoad=0; download=123.9; total=4096; expire=1700000000; secret=never-return"],
        &["24"],
    )
    .unwrap();
    assert!(m.present);
    assert_eq!(
        m.user_info(),
        "upload=0;download=123;total=4096;expire=1700000000"
    );
    assert_eq!(m.interval(), "24");
    assert!(!format!("{m:?}").contains("never-return"));
}
#[test]
fn go_metadata_conflicts_overflow_expiration_unknown_and_empty() {
    let m = clean_subscription_metadata(
        &[
            "upload=0;download=8;total=-1;expire=9223372036854775807; password=do-not-return",
            "UPLOAD=0;download=9;total=9223372036854775808",
        ],
        &["24", "12"],
    )
    .unwrap();
    assert!(m.present);
    assert_eq!(m.user_info(), "upload=0");
    assert_eq!(m.interval(), "");
    assert_eq!(
        clean_subscription_metadata(&[], &[]).unwrap(),
        SubscriptionMetadata::default()
    );
    let m = clean_subscription_metadata(&["secret=fixture"], &["x"]).unwrap();
    assert!(m.present);
    assert_eq!(m.user_info(), "");
    assert_eq!(m.interval(), "");
    let m = clean_subscription_metadata(
        &["upload=02.5; upload=2; total=37.; expire=9223372036854775"],
        &[" 001 "],
    )
    .unwrap();
    assert_eq!(m.user_info(), "upload=2;expire=9223372036854775");
    assert_eq!(m.interval(), "1");
    let m =
        clean_subscription_metadata(&["download=1;download=2;download=1"], &["1.5", "3"]).unwrap();
    assert_eq!(m.user_info(), "");
    assert_eq!(m.interval(), "3");
}
#[test]
fn header_count_and_length_bounds_fail_without_partial_metadata() {
    assert_eq!(
        clean_subscription_metadata(&vec!["upload=0"; 129], &[]).unwrap_err(),
        StageError::Invalid
    );
    let long = "x".repeat(64 * 1024 + 1);
    assert_eq!(
        clean_subscription_metadata(&["upload=0", &long], &[]).unwrap_err(),
        StageError::Invalid
    );
    assert_eq!(StageError::Invalid.to_string(), "subscription:invalid");
}

#[test]
fn http_receipt_accepts_only_complete_success_before_staging() {
    for code in [200, 201, 203, 207, 299] {
        assert_eq!(check_primary_status(code), Ok(()));
    }
    for code in [204, 205, 206] {
        assert_eq!(check_primary_status(code), Err(StageError::Invalid));
    }
    for code in [301, 401, 403, 404, 410, 429, 503] {
        let e = check_primary_status(code).unwrap_err();
        assert_eq!(e, StageError::Http(code));
        assert_eq!(e.to_string(), format!("subscription:http:{code}"));
    }
    assert_eq!(check_primary_status(0), Err(StageError::Invalid));
}

#[test]
fn response_rejects_early_and_stops_at_first_extra_byte() {
    let f = Fixture::new();
    let mut body = Cursor::new(b"excess bytes");
    for (status, expected) in [(401, StageError::Http(401)), (206, StageError::Invalid)] {
        let response = PrimaryResponse {
            status,
            userinfo: &["total=123"],
            interval: &[],
            decoded_len: None,
            body: &mut body,
        };
        let result = prepare_response(f.dir(), PrimaryState::Absent, [1; 16], response);
        assert_eq!(result.err(), Some(expected));
        assert_eq!(body.position(), 0);
    }
    err(
        prepare_download(f.dir(), PrimaryState::Absent, [1; 16], Some(2), &mut body),
        StageError::Invalid,
    );
    assert_eq!(body.position(), 3);
    assert_eq!(f.entries(), 0);
}

#[test]
fn metadata_stays_bound_to_the_complete_published_response() {
    let f = Fixture::new();
    let stage = || {
        let response = PrimaryResponse {
            status: 200,
            userinfo: &["unknown=private; total=500; download=35"],
            interval: &["6"],
            decoded_len: Some(3),
            body: &b"new"[..],
        };
        let prior = primary_state(f.dir()).unwrap();
        prepare_response(f.dir(), prior, [2; 16], response).unwrap()
    };
    let stale = stage();
    f.write(b"other");
    assert_eq!(stale.publish().err(), Some(StageError::Changed));
    f.assert_primary(b"other");
    assert_eq!(f.entries(), 1);
    let published = stage().publish().unwrap();
    assert_eq!(published.published().state, state(b"new"));
    assert_eq!(published.into_metadata(state(b"other")), None);
    let current = stage().publish().unwrap();
    let metadata = current.into_metadata(state(b"new"));
    #[cfg(unix)]
    {
        let metadata = metadata.unwrap();
        assert_eq!(metadata.user_info(), "download=35;total=500");
        assert_eq!(metadata.interval(), "6");
    }
    #[cfg(not(unix))]
    assert_eq!(metadata, None);
}
