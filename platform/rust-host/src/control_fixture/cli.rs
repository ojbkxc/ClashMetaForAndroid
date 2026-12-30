//! Local terminal-only one-shot control fixture; never a public controller,
//! daemon, general config runner or VPN. No raw input/errors in receipts.
use super::*;
use lxseek_rust_module_lifecycle::IntentChange;
use std::{
    ffi::{OsStr, OsString},
    io::{Read, Write},
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Failure {
    Usage,
    Denied,
    Unavailable,
    RecoveryRequired,
    StoppedWithoutControl,
}
impl Failure {
    fn exit(self) -> i32 {
        match self {
            Self::Usage => 2,
            Self::Denied => 3,
            Self::Unavailable => 4,
            Self::RecoveryRequired => 6,
            Self::StoppedWithoutControl => 7,
        }
    }
}
struct Args {
    engine: PathBuf,
    root: PathBuf,
}
fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Args, Failure> {
    let mut a = args.into_iter();
    if a.next().as_deref() != Some(OsStr::new("--engine")) {
        return Err(Failure::Usage);
    }
    let engine = PathBuf::from(a.next().ok_or(Failure::Usage)?);
    if a.next().as_deref() != Some(OsStr::new("--workspace")) {
        return Err(Failure::Usage);
    }
    let root = PathBuf::from(a.next().ok_or(Failure::Usage)?);
    if a.next().is_some()
        || !engine.is_absolute()
        || !root.is_absolute()
        || engine.as_os_str().as_bytes().len() > 1024
        || root.as_os_str().as_bytes().len() > 72
    {
        return Err(Failure::Usage);
    }
    Ok(Args { engine, root })
}
fn engine_pin(path: &Path) -> Result<(), Failure> {
    let uid = ordinary_uid().map_err(|_| Failure::Unavailable)?;
    if path.canonicalize().ok().as_deref() != Some(path) {
        return Err(Failure::Unavailable);
    }
    crate::linux::verify_root(path.parent().ok_or(Failure::Unavailable)?)
        .map_err(|_| Failure::Unavailable)?;
    let mut f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| Failure::Unavailable)?;
    let md = f.metadata().map_err(|_| Failure::Unavailable)?;
    if !md.is_file()
        || md.uid() != uid
        || md.nlink() != 1
        || md.mode() & 0o7777 != 0o500
        || md.len() != OFFICIAL_CONTROL_FIXTURE_BINARY_BYTES as u64
    {
        return Err(Failure::Unavailable);
    }
    let mut b = [0u8; 32768];
    let mut h = Sha256::new();
    let mut count = 0usize;
    loop {
        let n = f.read(&mut b).map_err(|_| Failure::Unavailable)?;
        if n == 0 {
            break;
        }
        count = count.checked_add(n).ok_or(Failure::Unavailable)?;
        if count > OFFICIAL_CONTROL_FIXTURE_BINARY_BYTES {
            return Err(Failure::Unavailable);
        }
        h.update(&b[..n]);
    }
    let actual: [u8; 32] = h.finalize().into();
    let named = fs::symlink_metadata(path).map_err(|_| Failure::Unavailable)?;
    if count != OFFICIAL_CONTROL_FIXTURE_BINARY_BYTES
        || actual != OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256
        || (
            named.dev(),
            named.ino(),
            named.mode(),
            named.uid(),
            named.nlink(),
            named.len(),
        ) != (
            md.dev(),
            md.ino(),
            md.mode(),
            md.uid(),
            md.nlink(),
            md.len(),
        )
    {
        return Err(Failure::Unavailable);
    }
    // Existing native stage_engine independently rehashes exact bytes before execution.
    Ok(())
}
struct Workspace {
    root: PathBuf,
    lock: fs::File,
}
impl Workspace {
    fn open(root: PathBuf) -> Result<Self, Failure> {
        crate::linux::verify_root(&root).map_err(|_| Failure::Unavailable)?;
        let lock = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&root)
            .map_err(|_| Failure::Unavailable)?;
        // SAFETY: fixed nonblocking advisory lock on the verified private directory.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(Failure::Unavailable);
        }
        let w = Self { root, lock };
        w.empty()?;
        Ok(w)
    }
    fn identity(&self) -> Result<(), Failure> {
        crate::linux::verify_root(&self.root).map_err(|_| Failure::Unavailable)?;
        let h = self.lock.metadata().map_err(|_| Failure::Unavailable)?;
        let n = fs::symlink_metadata(&self.root).map_err(|_| Failure::Unavailable)?;
        if !h.is_dir() || h.mode() & 0o7777 != 0o700 || (h.dev(), h.ino()) != (n.dev(), n.ino()) {
            return Err(Failure::Unavailable);
        }
        Ok(())
    }
    fn empty(&self) -> Result<(), Failure> {
        self.identity()?;
        if fs::read_dir(&self.root)
            .map_err(|_| Failure::Unavailable)?
            .next()
            .is_some()
        {
            return Err(Failure::Unavailable);
        }
        Ok(())
    }
    fn initialize(&self) -> Result<(PathBuf, PathBuf), Failure> {
        self.empty()?;
        // SAFETY: only fixed new names relative to held directory. Preserve
        // partial failure; never reuse or remove previous/unknown files.
        for name in [c"r", c"j"] {
            if unsafe { libc::mkdirat(self.lock.as_raw_fd(), name.as_ptr(), 0o700) } != 0 {
                return Err(Failure::RecoveryRequired);
            }
        }
        self.identity().map_err(|_| Failure::RecoveryRequired)?;
        self.lock
            .sync_all()
            .map_err(|_| Failure::RecoveryRequired)?;
        let stage = self.root.join("r");
        let journal = self.root.join("j");
        for dir in [&stage, &journal] {
            crate::linux::verify_root(dir).map_err(|_| Failure::RecoveryRequired)?;
        }
        Ok((stage, journal))
    }
}
fn foreground(tty: &fs::File) -> bool {
    // SAFETY: scalar process/session/terminal getters only.
    unsafe {
        libc::isatty(tty.as_raw_fd()) == 1
            && libc::tcgetsid(tty.as_raw_fd()) == libc::getsid(0)
            && libc::tcgetpgrp(tty.as_raw_fd()) == libc::getpgrp()
    }
}
fn terminal() -> Result<fs::File, Failure> {
    let t = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open("/dev/tty")
        .map_err(|_| Failure::Denied)?;
    if !foreground(&t) {
        return Err(Failure::Denied);
    }
    Ok(t)
}
fn wait_tty(t: &fs::File, events: i16, end: Instant) -> Result<(), Failure> {
    loop {
        if !foreground(t) {
            return Err(Failure::Denied);
        }
        let left = end
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or(Failure::Denied)?;
        let mut pfd = libc::pollfd {
            fd: t.as_raw_fd(),
            events,
            revents: 0,
        };
        // SAFETY: initialized one pollfd; bounded remaining duration.
        let n = unsafe { libc::poll(&mut pfd, 1, left.as_millis().clamp(1, 100) as i32) };
        if n < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(Failure::Denied);
        }
        if pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
            return Err(Failure::Denied);
        }
        if n > 0 && pfd.revents & events != 0 && Instant::now() < end {
            return Ok(());
        }
    }
}
fn consent(mut t: fs::File) -> Result<(), Failure> {
    let nonce = random_bytes::<16>().map_err(|_| Failure::Unavailable)?;
    let challenge = format!(
        "RUN {}",
        nonce.iter().map(|b| format!("{b:02x}")).collect::<String>()
    );
    let prompt=format!("Control-only pinned Meow v0.34.1 test; fixed MATCH REJECT, no VPN, IP traffic, or service. Owned child automatically stopped; uncertain evidence retained.\nType exactly {challenge} within 30 seconds to run once.\n");
    let end = Instant::now() + Duration::from_secs(30);
    let mut left = prompt.as_bytes();
    while !left.is_empty() {
        wait_tty(&t, libc::POLLOUT, end)?;
        match t.write(left) {
            Ok(0) => return Err(Failure::Denied),
            Ok(n) => left = &left[n..],
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => return Err(Failure::Denied),
        }
    }
    for expected in challenge.bytes().chain(*b"\n") {
        loop {
            wait_tty(&t, libc::POLLIN, end)?;
            let mut byte = [0];
            match t.read(&mut byte) {
                Ok(1) if byte[0] == expected => break,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                _ => return Err(Failure::Denied),
            }
        }
    }
    if !foreground(&t) || Instant::now() >= end {
        return Err(Failure::Denied);
    }
    Ok(())
}
fn boot(bytes: &[u8]) -> Result<OpaqueId, Failure> {
    let b = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let separators = [8, 13, 18, 23];
    if b.len() != 36 || separators.iter().any(|&i| b[i] != b'-') {
        return Err(Failure::Unavailable);
    }
    let mut out = [0; 16];
    let mut idx = 0;
    for (i, &c) in b.iter().enumerate() {
        if separators.contains(&i) {
            continue;
        }
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => return Err(Failure::Unavailable),
        };
        out[idx / 2] = (out[idx / 2] << 4) | d;
        idx += 1;
    }
    OpaqueId::new(out).map_err(|_| Failure::Unavailable)
}
fn mint_owner() -> Result<Owner, Failure> {
    let mut bytes = Vec::new();
    fs::File::open("/proc/sys/kernel/random/boot_id")
        .map_err(|_| Failure::Unavailable)?
        .take(38)
        .read_to_end(&mut bytes)
        .map_err(|_| Failure::Unavailable)?;
    Ok(Owner {
        boot: boot(&bytes)?,
        nonce: OpaqueId::new(random_bytes::<16>().map_err(|_| Failure::Unavailable)?)
            .map_err(|_| Failure::Unavailable)?,
        serial: 1,
    })
}
fn live_once(
    host: &mut ControlFixtureHost,
    j: &mut HostJournal,
    lc: &mut Lifecycle,
) -> Result<ControlOnlyReceipt, FixtureError> {
    let validate = one_shot::change(
        host,
        j,
        lc,
        IntentChange::UserStart {
            config: fixed_config_digest(),
            resume_on_boot: false,
        },
    )?
    .ok_or(FixtureError::InvalidCommand)?;
    let launch = host
        .validate(lc, j, validate)?
        .ok_or(FixtureError::NotLive)?;
    let verify = host.launch(lc, j, launch)?.ok_or(FixtureError::NotLive)?;
    let proof = host.verify_control(lc, j, verify)?;
    let observed = host.capture_control_observation(lc, j)?;
    host.recheck_control_observation(lc, j, &observed)?;
    if lc.is_ready()
        || lc.phase() != Phase::AwaitingReady
        || observed.child() != proof.child
        || !proof.authenticated_unix_readback
    {
        return Err(FixtureError::Readback);
    }
    Ok(proof)
}
fn stop_checked(
    host: &mut ControlFixtureHost,
    j: &mut HostJournal,
    lc: &mut Lifecycle,
    stage: &Path,
    proof: Option<&ControlOnlyReceipt>,
) -> Result<(), Failure> {
    let failed = |_| Failure::RecoveryRequired;
    match one_shot::change(host, j, lc, IntentChange::UserStop).map_err(failed)? {
        Some(command @ Command::Cleanup { .. }) => {
            let actual = host.stop(lc, j, command).map_err(failed)?;
            if proof.is_some_and(|p| actual.observed_child != Some(p.child)) {
                return Err(Failure::RecoveryRequired);
            }
        }
        None if proof.is_none() => (),
        _ => return Err(Failure::RecoveryRequired),
    }
    let snapshot = j.snapshot().map_err(|_| Failure::RecoveryRequired)?;
    if lc.phase() != Phase::Stopped
        || lc.is_ready()
        || snapshot.recovery_required
        || !snapshot.pending.is_empty()
        || snapshot.intent != lc.intent()
        || snapshot.intent.desired != Desired::Stopped
        || snapshot.intent.resume_on_boot
        || fs::read_dir(stage)
            .map_err(|_| Failure::RecoveryRequired)?
            .next()
            .is_some()
        || host.refresh_status(lc, j).map_err(failed)? != ControlObservation::Stopped
    {
        return Err(Failure::RecoveryRequired);
    }
    Ok(())
}
fn run(args: Args) -> Result<(), Failure> {
    ordinary_uid().map_err(|_| Failure::Unavailable)?;
    let tty = terminal()?;
    engine_pin(&args.engine)?;
    let workspace = Workspace::open(args.root)?;
    consent(tty)?;
    engine_pin(&args.engine)?;
    let who = mint_owner()?;
    let (stage, journal_root) = workspace.initialize()?;
    let settings = OperatorSettings::new(
        args.engine,
        OFFICIAL_CONTROL_FIXTURE_BINARY_SHA256,
        stage.clone(),
    )
    .map_err(|_| Failure::RecoveryRequired)?;
    let mut host = ControlFixtureHost::new(who, settings).map_err(|_| Failure::RecoveryRequired)?;
    let (mut j, mut lc) = one_shot::claim_empty(&journal_root, &mut host, who)
        .map_err(|_| Failure::RecoveryRequired)?;
    let live = live_once(&mut host, &mut j, &mut lc);
    // Always attempt the exact durable stop; unknown effects stay fenced
    // and existing Drop/pidfd/parent-death protection owns safety cleanup.
    stop_checked(&mut host, &mut j, &mut lc, &stage, live.as_ref().ok())?;
    workspace
        .identity()
        .map_err(|_| Failure::RecoveryRequired)?;
    if live.is_err() {
        return Err(Failure::StoppedWithoutControl);
    }
    Ok(())
}
pub fn run_cli(args: impl IntoIterator<Item = OsString>) -> i32 {
    match parse(args).and_then(run) {
        Ok(()) => {
            println!("{{\"control_only_verified\":true,\"stopped\":true,\"lifecycle_ready\":false,\"data_plane_verified\":false}}");
            0
        }
        Err(e) => {
            eprintln!("control-only fixture: {e:?}");
            if e == Failure::Usage {
                eprintln!("Usage: lxseek-control-fixture --engine ABS_VERIFIED_BINARY --workspace ABS_EMPTY_PRIVATE_DIR");
            }
            e.exit()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    #[test]
    fn closed_input_and_boot() {
        let p = |a: &[&str]| parse(a.iter().map(OsString::from));
        assert!(p(&["--engine", "/tmp/meow", "--workspace", "/tmp/test"]).is_ok());
        assert!(p(&["--yes"]).is_err());
        assert!(p(&["--engine", "relative", "--workspace", "/tmp/test"]).is_err());
        assert!(p(&[
            "--engine",
            "/tmp/meow",
            "--workspace",
            "/tmp/test",
            "--config",
            "x"
        ])
        .is_err());
        assert!(boot(b"11111111-2222-3333-4444-555555555555\n").is_ok());
        assert!(boot(b"00000000-0000-0000-0000-000000000000").is_err());
        assert!(boot(b"11111111+2222-3333-4444-555555555555").is_err());
    }
    fn root() -> tempfile::TempDir {
        tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir()
            .unwrap()
    }
    #[test]
    fn read_only_lock_and_residue() {
        let t = root();
        let p = t.path().canonicalize().unwrap();
        let w = Workspace::open(p.clone()).unwrap();
        assert!(fs::read_dir(&p).unwrap().next().is_none());
        assert!(Workspace::open(p.clone()).is_err());
        drop(w);
        fs::write(p.join("residue"), b"preserve").unwrap();
        assert!(Workspace::open(p.clone()).is_err());
        assert_eq!(fs::read(p.join("residue")).unwrap(), b"preserve");
    }
    #[test]
    fn rejects_unpinned_file() {
        let t = root();
        let p = t.path().canonicalize().unwrap().join("candidate");
        fs::write(&p, b"not meow").unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o500)).unwrap();
        assert_eq!(engine_pin(&p), Err(Failure::Unavailable));
        assert_eq!(fs::read(p).unwrap(), b"not meow");
    }
}
