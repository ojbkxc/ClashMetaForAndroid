use super::*;
use ed25519_dalek::{Signer, SigningKey};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

// Child-spawning fixture and other private-store fixtures share the same
// real process. During unrelated fork/exec a CLOEXEC lock descriptor can
// temporarily survive until exec even after its parent closes it. Keep
// those fixture setup/teardown intervals disjoint; production still
// returns Busy on an actual locked catalogue and never retries it blindly.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(super) fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().expect("fixture synchronization")
}
// Public, deliberately fixture-only signing material. Never enrolled in a
// deployed host trust store. No network, worker, or actual user account.
fn key() -> SigningKey {
    SigningKey::from_bytes(&[29; 32])
}
fn source() -> SourceId {
    SourceId::new("synthetic-source").unwrap()
}
fn trust(revoked: bool) -> TrustStore {
    let k = TrustedSource::new(
        "fixture_signer",
        key().verifying_key().to_bytes(),
        [
            "blueplanet.rank".to_string(),
            "blueplanet.labels".to_string(),
        ],
    )
    .unwrap();
    TrustStore::new([(source(), if revoked { k.revoked() } else { k })]).unwrap()
}
fn pack(id: &str, version: &str, data: bool, payload: &[u8], extra_caps: bool) -> Vec<u8> {
    let (kind, abi, entries, required, optional, ceilings) = if data {
        (
            "data_pack",
            "data_v1",
            "[]",
            "[]",
            "[]",
            "{\"input_bytes\":0,\"output_bytes\":0,\"memory_pages\":0,\"fuel\":0,\"wall_ms\":0}",
        )
    } else {
        let (e, o) = if extra_caps {
            (
                "[\"draft_mode\",\"rank_hint\"]",
                "[\"propose_set_mode\",\"read_reviewed_status\"]",
            )
        } else {
            ("[\"rank_hint\"]", "[]")
        };
        ("core_wasm","core1_v1",e,"[\"rank_hint\"]",o,"{\"input_bytes\":64000,\"output_bytes\":32000,\"memory_pages\":128,\"fuel\":5000000,\"wall_ms\":1200}")
    };
    let manifest=format!(concat!("{{\"schema_version\":1,\"id\":\"{}\",\"version\":\"{}\",\"kind\":\"{}\",\"abi\":\"{}\",",
        "\"host_api\":{{\"major\":1,\"min_minor\":0,\"max_minor\":2}},\"payload_bytes\":{},\"payload_sha256\":\"{}\",",
        "\"signer_id\":\"fixture_signer\",\"entrypoints\":{},\"required_capabilities\":{},\"optional_capabilities\":{},",
        "\"ceilings\":{},\"license\":\"MIT\",\"source_sha256\":\"{}\"}}"),
        id,version,kind,abi,payload.len(),Digest::of(payload).hex(),entries,required,optional,ceilings,Digest::of(b"synthetic source").hex());
    let signed = key()
        .sign(&manifest_signing_message(manifest.as_bytes()).unwrap())
        .to_bytes();
    assemble_verified(
        &trust(false),
        &source(),
        manifest.as_bytes(),
        payload,
        signed,
    )
    .unwrap()
}
fn rank(version: &str, extra: bool) -> Vec<u8> {
    pack(
        "blueplanet.rank",
        version,
        false,
        b"not executable in metadata fixture",
        extra,
    )
}
fn data() -> Vec<u8> {
    pack("blueplanet.labels","1.0.0",true,b"{\"schema_version\":1,\"kind\":\"service_catalog_presentation\",\"entries\":[{\"service_id\":\"demo\",\"locale\":\"en\",\"label\":\"Supplemental Chat\"}]}",false)
}

struct Root(PathBuf);
impl Root {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "cmfa-local-manager-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => {
                    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
                    return Self(path.canonicalize().unwrap());
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("fixture directory: {e}"),
            }
        }
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Root {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn open(root: &Root, offers: Vec<Vec<u8>>) -> (LocalManager, LocalOwner) {
    LocalManager::open(
        root.path(),
        trust(false),
        offers.into_iter().map(|bytes| OfferInput {
            source: source(),
            bytes,
        }),
    )
    .unwrap()
}
fn request(
    m: &LocalManager,
    owner: &LocalOwner,
    id: &str,
    action: Action,
    previous: Option<Digest>,
    next: Option<Digest>,
) -> Request {
    Request {
        scope: owner.scope().clone(),
        request_id: nonce().unwrap(),
        expected: m.store.inventory().unwrap().stamp,
        id: id.to_string(),
        action,
        previous,
        next,
    }
}
fn apply(m: &mut LocalManager, owner: &LocalOwner, r: Request) -> ManagerReceipt {
    let review = m.plan(owner, r).unwrap();
    let c = owner.confirm_fixture(&review, true).unwrap();
    m.apply(owner, c).unwrap()
}
#[test]
fn actual_install_review_disabled_metadata_reopen_update_rollback_remove() {
    let _serial = serial();
    let root = Root::new();
    let first = rank("1.0.0", false);
    let first_hash = Digest::of(&first);
    let (mut manager, owner) = open(&root, vec![first.clone()]);
    let view = manager.inventory(&owner).unwrap();
    assert!(view.management_only);
    assert_eq!(
        view.rows[0].catalog.as_ref().unwrap().offer,
        OfferState::Install
    );
    let r = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::Install,
        None,
        Some(first_hash),
    );
    let review = manager.plan(&owner, r).unwrap();
    assert_eq!(
        review.detail.permissions.added,
        [PluginCapability::RankHint]
    );
    assert_eq!(
        review.detail.next.as_ref().unwrap().source_id(),
        "synthetic-source"
    );
    assert_eq!(
        review.detail.next.as_ref().unwrap().signer_key_sha(),
        Digest::of(key().verifying_key().as_bytes()).hex()
    );
    assert_eq!(manager.store.inventory().unwrap().stamp.revision, 0);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2); // no install stage before approval
    let c = owner.confirm_fixture(&review, true).unwrap();
    let receipt = manager.apply(&owner, c).unwrap();
    assert_eq!(receipt.outcome, Outcome::Applied);
    assert_eq!(receipt.review_sha, review.review_sha);
    assert_eq!(receipt.action, Action::Install);
    assert_eq!(receipt.observed.as_ref().unwrap(), &review.detail.proposed);
    let view = manager.inventory(&owner).unwrap();
    let installed = view.rows[0].installed.as_ref().unwrap();
    assert_eq!(installed.state, InstalledState::Installed);
    assert_eq!(
        installed.package.as_ref().unwrap().bytes() as usize,
        first.len()
    );
    assert_eq!(
        view.rows[0].catalog.as_ref().unwrap().offer,
        OfferState::Current
    );
    assert!(view.rows[0].actions.contains(&Action::Disable));
    let r = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::Disable,
        Some(first_hash),
        None,
    );
    assert_eq!(apply(&mut manager, &owner, r).outcome, Outcome::Applied);
    let view = manager.inventory(&owner).unwrap();
    let disabled = view.rows[0].installed.as_ref().unwrap();
    assert_eq!(disabled.state, InstalledState::Disabled);
    assert_eq!(
        disabled.package.as_ref().unwrap().pack_sha(),
        first_hash.hex()
    );
    assert!(view.rows[0].actions.contains(&Action::ReopenInactive));
    let r = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::ReopenInactive,
        Some(first_hash),
        Some(first_hash),
    );
    assert_eq!(apply(&mut manager, &owner, r).outcome, Outcome::Applied);
    let old_scope = owner.scope().clone();
    drop(manager);
    let second = rank("2.0.0", true);
    let second_hash = Digest::of(&second);
    let (mut manager, new_owner) = open(&root, vec![second]);
    assert_ne!(new_owner.scope(), &old_scope);
    assert!(matches!(
        manager.inventory(&owner),
        Err(Failure::Unauthorized)
    ));
    let view = manager.inventory(&new_owner).unwrap();
    assert_eq!(
        view.rows[0].catalog.as_ref().unwrap().offer,
        OfferState::Update
    );
    let r = request(
        &manager,
        &new_owner,
        "blueplanet.rank",
        Action::Update,
        Some(first_hash),
        Some(second_hash),
    );
    let review = manager.plan(&new_owner, r).unwrap();
    assert_eq!(
        review.detail.permissions.added,
        [
            PluginCapability::ProposeSetMode,
            PluginCapability::ReadReviewedStatus
        ]
    );
    assert!(review.detail.permissions.newly_required.is_empty());
    let c = new_owner.confirm_fixture(&review, true).unwrap();
    assert_eq!(
        manager.apply(&new_owner, c).unwrap().outcome,
        Outcome::Applied
    );
    let r = request(
        &manager,
        &new_owner,
        "blueplanet.rank",
        Action::Rollback,
        Some(second_hash),
        Some(first_hash),
    );
    assert_eq!(apply(&mut manager, &new_owner, r).outcome, Outcome::Applied);
    let view = manager.inventory(&new_owner).unwrap();
    assert_eq!(
        view.rows[0]
            .installed
            .as_ref()
            .unwrap()
            .package
            .as_ref()
            .unwrap()
            .pack_sha(),
        first_hash.hex()
    );
    let r = request(
        &manager,
        &new_owner,
        "blueplanet.rank",
        Action::Remove,
        Some(first_hash),
        None,
    );
    assert_eq!(apply(&mut manager, &new_owner, r).outcome, Outcome::Applied);
    let state = manager.store.inventory().unwrap();
    assert_eq!(
        state.entries["blueplanet.rank"].state,
        InstallState::Removed
    );
    assert_eq!(state.entries["blueplanet.rank"].highest_version, "2.0.0");
}
#[test]
fn one_shot_review_digest_scope_cancel_expire_and_revoke_never_write() {
    let _serial = serial();
    let root = Root::new();
    let other = Root::new();
    let bytes = rank("1.0.0", false);
    let digest = Digest::of(&bytes);
    let (mut manager, owner) = open(&root, vec![bytes.clone()]);
    let (_other, other_owner) = open(&other, vec![bytes]);
    let r = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::Install,
        None,
        Some(digest),
    );
    assert!(matches!(
        manager.plan(&other_owner, r.clone()),
        Err(Failure::Unauthorized)
    ));
    let review = manager.plan(&owner, r.clone()).unwrap();
    let mut changed = review.clone();
    changed.detail.action = Action::Remove;
    assert!(matches!(
        owner.confirm_fixture(&changed, true),
        Err(Failure::Conflict)
    ));
    let next = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::Install,
        None,
        Some(digest),
    );
    assert!(matches!(
        manager.plan(&owner, next.clone()),
        Err(Failure::Busy)
    ));
    let cancel = owner.confirm_fixture(&review, false).unwrap();
    let replay = owner.confirm_fixture(&review, true).unwrap();
    assert_eq!(
        manager.apply(&owner, cancel).unwrap().failure,
        Some(Failure::Denied)
    );
    assert!(matches!(
        manager.apply(&owner, replay),
        Err(Failure::Conflict)
    ));
    assert!(matches!(manager.plan(&owner, r), Err(Failure::Conflict)));
    let review = manager.plan(&owner, next).unwrap();
    manager.pending.as_mut().unwrap().deadline = Instant::now();
    let c = owner.confirm_fixture(&review, true).unwrap();
    assert_eq!(
        manager.apply(&owner, c).unwrap().failure,
        Some(Failure::Expired)
    );
    let r = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::Install,
        None,
        Some(digest),
    );
    let review = manager.plan(&owner, r).unwrap();
    let c = owner.confirm_fixture(&review, true).unwrap();
    manager.revoke(&owner).unwrap();
    assert!(matches!(
        manager.apply(&owner, c),
        Err(Failure::Unauthorized)
    ));
    assert!(matches!(
        manager.inventory(&owner),
        Err(Failure::Unauthorized)
    ));
    assert_eq!(manager.store.inventory().unwrap().stamp.revision, 0);
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 2);
}
#[test]
fn uncertain_storage_and_bad_candidate_do_not_produce_applied_receipt() {
    let _serial = serial();
    let root = Root::new();
    let bytes = rank("1.0.0", false);
    let hash = Digest::of(&bytes);
    let (mut manager, owner) = open(&root, vec![bytes]);
    let r = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::Install,
        None,
        Some(Digest::of(b"not actually offered")),
    );
    assert!(matches!(manager.plan(&owner, r), Err(Failure::Conflict)));
    let r = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::Install,
        None,
        Some(hash),
    );
    let review = manager.plan(&owner, r).unwrap();
    let old = fs::read(root.path().join("catalog.json")).unwrap();
    // Synthetic abrupt external corruption of private metadata fixture.
    let next = root.path().join("catalog.next");
    fs::write(&next, b"uncertain fixture").unwrap();
    fs::set_permissions(&next, fs::Permissions::from_mode(0o600)).unwrap();
    let c = owner.confirm_fixture(&review, true).unwrap();
    let reply = manager.apply(&owner, c).unwrap();
    assert_eq!(reply.outcome, Outcome::Unknown);
    assert!(reply.observed.is_none());
    assert_eq!(fs::read(root.path().join("catalog.json")).unwrap(), old);
    assert_eq!(fs::read(&next).unwrap(), b"uncertain fixture");
    assert!(matches!(
        manager.inventory(&owner),
        Err(Failure::RecoveryRequired)
    ));
}

#[test]
fn signed_data_projection_preserves_exact_native_identity_and_retired_scope() {
    let _serial = serial();
    let root = Root::new();
    let bytes = data();
    let digest = Digest::of(&bytes);
    let (mut manager, owner) = open(&root, vec![bytes]);
    let req = request(
        &manager,
        &owner,
        "blueplanet.labels",
        Action::Install,
        None,
        Some(digest),
    );
    assert_eq!(apply(&mut manager, &owner, req).outcome, Outcome::Applied);
    let stamp = manager.store.inventory().unwrap().stamp;
    let native = ApprovedNativeLabels::new([NativeServiceLabel::new(
        "demo".into(),
        LabelLocale::En,
        "Canonical Native Chat".into(),
    )
    .unwrap()])
    .unwrap();
    let labels = manager
        .project_data(
            &owner,
            stamp,
            "blueplanet.labels",
            digest,
            &native,
            &[("demo".into(), LabelLocale::En)],
        )
        .unwrap();
    assert!(labels.management_only);
    assert_eq!(labels.labels[0].native_id, "demo");
    assert_eq!(
        labels.labels[0].canonical_native_label,
        "Canonical Native Chat"
    );
    assert_eq!(
        labels.labels[0].signed_supplemental_text,
        "Supplemental Chat"
    );
    let req = request(
        &manager,
        &owner,
        "blueplanet.labels",
        Action::Disable,
        Some(digest),
        None,
    );
    assert_eq!(apply(&mut manager, &owner, req).outcome, Outcome::Applied);
    assert!(manager
        .project_data(
            &owner,
            stamp,
            "blueplanet.labels",
            digest,
            &native,
            &[("demo".into(), LabelLocale::En)]
        )
        .is_err());
    let now = manager.store.inventory().unwrap().stamp;
    assert!(manager
        .project_data(
            &owner,
            now,
            "blueplanet.labels",
            digest,
            &native,
            &[("demo".into(), LabelLocale::En)]
        )
        .is_err());
}
#[test]
fn revoked_signed_installed_record_reports_unknown_with_no_actions() {
    let _serial = serial();
    let root = Root::new();
    let bytes = rank("1.0.0", false);
    let digest = Digest::of(&bytes);
    {
        let (mut manager, owner) = open(&root, vec![bytes]);
        let req = request(
            &manager,
            &owner,
            "blueplanet.rank",
            Action::Install,
            None,
            Some(digest),
        );
        assert_eq!(apply(&mut manager, &owner, req).outcome, Outcome::Applied);
    }
    let (mut manager, owner) =
        LocalManager::open(root.path(), trust(true), std::iter::empty()).unwrap();
    let view = manager.inventory(&owner).unwrap();
    assert_eq!(
        view.rows[0].installed.as_ref().unwrap().state,
        InstalledState::NeedsRecovery
    );
    assert!(view.rows[0].installed.as_ref().unwrap().package.is_none());
    assert!(view.rows[0].actions.is_empty());
}
#[test]
fn terminal_confirmation_exact_and_never_trusts_nonterminal_pipe() {
    let _serial = serial();
    let hash = Digest::of(b"fixture-review").hex();
    assert_eq!(
        parse_confirmation(&format!("approve {hash}\n"), &hash),
        Ok(true)
    );
    assert_eq!(
        parse_confirmation(&format!("cancel {hash}\n"), &hash),
        Ok(false)
    );
    assert!(parse_confirmation(&format!("approve {hash}"), &hash).is_err());
    assert!(parse_confirmation(&format!("approve {hash}\nextra"), &hash).is_err());
    assert!(parse_confirmation("yes\n", &hash).is_err());
    // Never block a real interactive test runner. The CI fixture on pipes
    // checks that the public terminal entry cannot accept piped approval.
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        let root = Root::new();
        let bytes = rank("1.0.0", false);
        let hash = Digest::of(&bytes);
        let (mut manager, owner) = open(&root, vec![bytes]);
        let req = request(
            &manager,
            &owner,
            "blueplanet.rank",
            Action::Install,
            None,
            Some(hash),
        );
        let review = manager.plan(&owner, req).unwrap();
        assert!(matches!(
            owner.confirm_on_terminal(&review),
            Err(Failure::Unauthorized)
        ));
    }
}

#[test]
fn approval_cas_cannot_overwrite_a_newer_real_catalogue_stamp() {
    let _serial = serial();
    let root = Root::new();
    let bytes = rank("1.0.0", false);
    let hash = Digest::of(&bytes);
    let (mut manager, owner) = open(&root, vec![bytes]);
    let r = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::Install,
        None,
        Some(hash),
    );
    assert_eq!(apply(&mut manager, &owner, r).outcome, Outcome::Applied);
    let r = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::Remove,
        Some(hash),
        None,
    );
    let review = manager.plan(&owner, r).unwrap();
    let stamp = manager.store.inventory().unwrap().stamp;
    // A real newer durable metadata edit under the trusted host owner,
    // intentionally inserted in this fixture between review and confirm.
    let newer = manager
        .store
        .disable(stamp, "blueplanet.rank", hash)
        .unwrap();
    let c = owner.confirm_fixture(&review, true).unwrap();
    let receipt = manager.apply(&owner, c).unwrap();
    assert_eq!(receipt.outcome, Outcome::Failed);
    assert_eq!(receipt.failure, Some(Failure::Conflict));
    assert_eq!(receipt.observed, Some(newer.stamp.into()));
    assert_eq!(
        manager.store.inventory().unwrap().entries["blueplanet.rank"].state,
        InstallState::Disabled
    );
}
#[test]
fn bounded_read_wait_works_with_real_local_fd_but_is_not_terminal_authorization() {
    let _serial = serial();
    use std::io::Write;
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;
    let (reader, mut writer) = UnixStream::pair().unwrap();
    writer.write_all(b"approve sample\n").unwrap();
    assert_eq!(
        read_confirmation_fd(reader.as_raw_fd(), Duration::from_secs(1)).unwrap(),
        b"approve sample\n"
    );
    assert_eq!(
        read_confirmation_fd(reader.as_raw_fd(), Duration::from_millis(10)),
        Err(Failure::Expired)
    );
    writer.write_all(&[b'x'; 128]).unwrap();
    assert_eq!(
        read_confirmation_fd(reader.as_raw_fd(), Duration::from_secs(1)),
        Err(Failure::Denied)
    );
}

#[test]
fn terminal_child_fixture() {
    let Some(path) = std::env::var_os("CMFA_MANAGER_PTY_ROOT") else {
        return;
    };
    let bytes = rank("1.0.0", false);
    let digest = Digest::of(&bytes);
    let (mut manager, owner) = LocalManager::open(
        Path::new(&path),
        trust(false),
        [OfferInput {
            source: source(),
            bytes,
        }],
    )
    .unwrap();
    assert!(std::io::stdin().is_terminal() && std::io::stderr().is_terminal());
    let req = request(
        &manager,
        &owner,
        "blueplanet.rank",
        Action::Install,
        None,
        Some(digest),
    );
    let review = manager.plan(&owner, req).unwrap();
    // Exercise the *public* terminal path, not the synthetic direct
    // confirmation helper. Parent simulates terminal input over a PTY.
    let confirm = owner.confirm_on_terminal(&review).unwrap();
    let receipt = manager.apply(&owner, confirm).unwrap();
    assert_eq!(receipt.outcome, Outcome::Applied);
}

#[test]
fn actual_tty_review_confirmation_and_real_child_install() {
    let _serial = serial();
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::process::{Child, Command, Stdio};
    let root = Root::new();
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: valid writable descriptors, no name/termios/winsize output.
    let result = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null(),
            std::ptr::null(),
        )
    };
    assert_eq!(result, 0, "local test PTY unavailable");
    assert!(master >= 0 && slave >= 0);
    // SAFETY: openpty returned fresh owned descriptors, each wrapped once.
    let (mut master, slave) =
        unsafe { (fs::File::from_raw_fd(master), fs::File::from_raw_fd(slave)) };
    for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
        // SAFETY: live borrowed descriptor, fixed FD_CLOEXEC argument.
        assert_eq!(
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) },
            0
        );
    }
    struct ChildCleanup(Child);
    impl Drop for ChildCleanup {
        fn drop(&mut self) {
            if self.0.try_wait().ok().flatten().is_none() {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
    }
    let mut child = ChildCleanup(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "tests::terminal_child_fixture", "--nocapture"])
            .env("CMFA_MANAGER_PTY_ROOT", root.path())
            .stdin(Stdio::from(slave.try_clone().unwrap()))
            .stderr(Stdio::from(slave.try_clone().unwrap()))
            .stdout(Stdio::from(slave))
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut seen = Vec::new();
    let challenge = loop {
        assert!(seen.len() < 16 * 1024, "oversized review fixture");
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .expect("no terminal review prompt");
        let mut fd = libc::pollfd {
            fd: master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: local live test descriptor in an initialized pollfd.
        let ready = unsafe { libc::poll(&mut fd, 1, remaining.as_millis().clamp(1, 8000) as i32) };
        assert!(
            ready > 0 && fd.revents & libc::POLLIN != 0,
            "child did not emit review"
        );
        let mut buf = [0u8; 1024];
        let n = master.read(&mut buf).unwrap();
        assert!(n > 0);
        seen.extend_from_slice(&buf[..n]);
        let text = String::from_utf8_lossy(&seen);
        if let Some(after) = text.split_once("Type approve ").map(|(_, x)| x) {
            if after.len() >= 64 {
                let digest = &after[..64];
                assert!(Digest::parse(digest).is_some());
                break digest.to_owned();
            }
        }
    };
    // Synthetic fixture approval; no actual user/operator credentials are
    // consulted or claimed. The production path requires the real TTY.
    writeln!(&mut master, "approve {challenge}").unwrap();
    master.flush().unwrap();
    loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            assert!(status.success(), "actual TTY child failed");
            break;
        }
        assert!(Instant::now() < deadline, "child did not settle");
        std::thread::sleep(Duration::from_millis(10));
    }
    let store = PluginStore::open(root.path()).unwrap();
    let actual = store.inventory().unwrap();
    assert_eq!(actual.stamp.revision, 1);
    assert_eq!(
        actual.entries["blueplanet.rank"].state,
        InstallState::Inactive
    );
}
