use super::{ProbeFailure as F, ProbeReceipt};
use libc::{c_int, c_void};
use std::{
    ffi::CString,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    mem::{size_of, MaybeUninit},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    },
    path::{Path, PathBuf},
};
const LOCK: &str = "probe.lock";
const ACTIVE: &str = "active.bin";
const CANDIDATE: &str = "candidate.bin";
const COLLISION: &str = "collision.bin";
const OLD: &[u8] = b"cmfa macOS synthetic old revision 1";
const NEW: &[u8] = b"cmfa macOS synthetic new revision 2";
const OTHER: &[u8] = b"cmfa macOS synthetic collision";
const MAX_BYTES: usize = 4096;
// Public Darwin ACL ABI, opaque pointer; see Apple sys/acl.h.
const ACL_TYPE_EXTENDED: c_int = 0x100;
unsafe extern "C" {
    fn acl_get_fd_np(fd: c_int, acl_type: c_int) -> *mut c_void;
    fn acl_free(acl: *mut c_void) -> c_int;
}
fn ordinary_uid() -> Result<u32, F> {
    // SAFETY: native UID getters have no pointers or mutation.
    let (real, effective) = unsafe { (libc::getuid(), libc::geteuid()) };
    if real == 0 || real != effective {
        Err(F::UnsafeOwner)
    } else {
        Ok(real)
    }
}
fn same_inode(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.dev() == b.dev() && a.ino() == b.ino() && a.mode() == b.mode() && a.uid() == b.uid()
}
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    same_inode(a, b)
        && a.is_file()
        && b.is_file()
        && a.len() == b.len()
        && a.nlink() == b.nlink()
        && a.mtime() == b.mtime()
        && a.mtime_nsec() == b.mtime_nsec()
        && a.ctime() == b.ctime()
        && a.ctime_nsec() == b.ctime_nsec()
}
// Resolve the actual kernel descriptor path in addition to checking the
// caller's canonical path and device/inode. An alias or unknown path result
// is refused rather than guessed; a later same-UID edit remains out of scope.
fn descriptor_path(file: &File, expected: &Path) -> Result<(), F> {
    let mut buf = [0u8; libc::PATH_MAX as usize];
    // SAFETY: live descriptor; F_GETPATH receives PATH_MAX writable bytes.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) } != 0 {
        return Err(F::UnsafePath);
    }
    let n = buf.iter().position(|&b| b == 0).ok_or(F::UnsafePath)?;
    if &buf[..n] != expected.as_os_str().as_bytes() {
        return Err(F::UnsafePath);
    }
    Ok(())
}
fn volume(file: &File, root: bool) -> Result<(), F> {
    let mut raw = MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: valid descriptor and writable native statfs layout.
    if unsafe { libc::fstatfs(file.as_raw_fd(), raw.as_mut_ptr()) } != 0 {
        return Err(F::UnsafeVolume);
    }
    let fs = unsafe { raw.assume_init() };
    // The native struct fixed array is guaranteed NUL-terminated on Darwin;
    // inspect only bounded bytes and refuse other filesystem types.
    let name: Vec<u8> = fs
        .f_fstypename
        .iter()
        .map(|&x| x as u8)
        .take_while(|&x| x != 0)
        .collect();
    if name != b"apfs"
        || fs.f_flags & libc::MNT_LOCAL as u32 == 0
        || fs.f_flags & libc::MNT_IGNORE_OWNERSHIP as u32 != 0
        || root && fs.f_flags & libc::MNT_RDONLY as u32 != 0
    {
        return Err(F::UnsafeVolume);
    }
    // Descriptor-bound volume capability query. Darwin uses 4-byte aligned
    // records; returned bytes are length + 4 capability words + 4 valid words.
    // Check declared valid bits and actual capability bits; missing is unknown.
    let mut attr: libc::attrlist = unsafe { std::mem::zeroed() };
    attr.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    attr.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_CAPABILITIES;
    let mut data = [0u32; 9];
    // SAFETY: native attrlist, bounded correctly aligned writable buffer.
    if unsafe {
        libc::fgetattrlist(
            file.as_raw_fd(),
            (&mut attr as *mut libc::attrlist).cast(),
            data.as_mut_ptr().cast(),
            size_of::<[u32; 9]>(),
            0,
        )
    } != 0
        || data[0] as usize != size_of::<[u32; 9]>()
    {
        return Err(F::UnsafeVolume);
    }
    // VOL_CAPABILITIES_INTERFACES = second word; format is first.
    let required = libc::VOL_CAP_INT_EXTENDED_SECURITY
        | if root {
            libc::VOL_CAP_INT_FLOCK | libc::VOL_CAP_INT_RENAME_EXCL | libc::VOL_CAP_INT_RENAME_SWAP
        } else {
            0
        };
    if data[2] & required != required
        || data[6] & required != required
        || data[5] & libc::VOL_CAP_FMT_NO_PERMISSIONS != 0
            && data[1] & libc::VOL_CAP_FMT_NO_PERMISSIONS != 0
    {
        return Err(F::UnsafeVolume);
    }
    Ok(())
}
fn acl_absent(file: &File) -> Result<(), F> {
    // Only callers with a checked ACL-capable local APFS descriptor use
    // this function. Any explicit ACL, even a deny-only one, is refused.
    // For ACL_TYPE_EXTENDED, Apple's implementation obtains descriptor
    // filesec and returns ENOENT for absent ACL. Do not accept other errors,
    // null without ENOENT, unsupported volumes, or changing descriptor state.
    let before = file.metadata().map_err(|_| F::AclUnknown)?;
    // SAFETY: live fd and public ACL enum. Never dereference ACL pointer.
    // Reset thread-local errno so a null result without a fresh errno is
    // unknown, not a stale ENOENT from some previous operation.
    let acl = unsafe {
        *libc::__error() = 0;
        acl_get_fd_np(file.as_raw_fd(), ACL_TYPE_EXTENDED)
    };
    let errno = std::io::Error::last_os_error().raw_os_error();
    if !acl.is_null() {
        // SAFETY: owned opaque ACL returned by acl_get_fd_np, freed once.
        unsafe {
            acl_free(acl);
        }
        return Err(F::AclPresent);
    }
    let after = file.metadata().map_err(|_| F::AclUnknown)?;
    if errno != Some(libc::ENOENT)
        || !same_inode(&before, &after)
        || before.ctime() != after.ctime()
        || before.ctime_nsec() != after.ctime_nsec()
    {
        return Err(F::AclUnknown);
    }
    Ok(())
}
fn directory(path: &Path, uid: u32, private: bool) -> Result<File, F> {
    if !path.is_absolute() || path.canonicalize().map_err(|_| F::UnsafePath)? != path {
        return Err(F::UnsafePath);
    }
    let chosen = fs::symlink_metadata(path).map_err(|_| F::UnsafePath)?;
    if !chosen.is_dir() {
        return Err(F::UnsafePath);
    }
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK)
        .open(path)
        .map_err(|_| F::UnsafePath)?;
    let m = f.metadata().map_err(|_| F::UnsafePath)?;
    let mode = m.mode() & 0o7777;
    if !same_inode(&chosen, &m)
        || !m.is_dir()
        || (m.uid() != 0 && m.uid() != uid)
        || private && (m.uid() != uid || mode != 0o700)
        || !private && mode & 0o022 != 0 && !(m.uid() == 0 && mode & 0o1000 != 0)
    {
        return Err(F::UnsafePath);
    }
    descriptor_path(&f, path)?;
    volume(&f, private)?;
    acl_absent(&f)?;
    if !same_inode(&m, &fs::symlink_metadata(path).map_err(|_| F::UnsafePath)?) {
        return Err(F::UnsafePath);
    }
    Ok(f)
}
fn check_root(path: &Path, uid: u32) -> Result<File, F> {
    let root = directory(path, uid, true)?;
    for p in path.ancestors().skip(1) {
        directory(p, uid, false)?;
    }
    Ok(root)
}
struct Root {
    path: PathBuf,
    dir: File,
    uid: u32,
}
impl Root {
    fn open(path: &Path) -> Result<Self, F> {
        let uid = ordinary_uid()?;
        Ok(Self {
            path: path.to_owned(),
            dir: check_root(path, uid)?,
            uid,
        })
    }
    fn visible(&self) -> Result<(), F> {
        let d = self.dir.metadata().map_err(|_| F::Uncertain)?;
        let fresh = check_root(&self.path, self.uid).map_err(|_| F::Uncertain)?;
        if !same_inode(&d, &fresh.metadata().map_err(|_| F::Uncertain)?) {
            return Err(F::Uncertain);
        }
        Ok(())
    }
    fn name(name: &str) -> Result<CString, F> {
        if ![LOCK, ACTIVE, CANDIDATE, COLLISION].contains(&name) {
            return Err(F::UnsafePath);
        }
        CString::new(name).map_err(|_| F::UnsafePath)
    }
    fn file(&self, name: &str, create: bool) -> Result<File, F> {
        let n = Self::name(name)?;
        let path = self.path.join(name);
        self.visible()?;
        let selected = if create {
            None
        } else {
            let m = fs::symlink_metadata(&path).map_err(|_| F::UnsafePath)?;
            if !m.is_file() || path.canonicalize().map_err(|_| F::UnsafePath)? != path {
                return Err(F::UnsafePath);
            }
            Some(m)
        };
        let flags = libc::O_RDWR
            | libc::O_CLOEXEC
            | libc::O_NONBLOCK
            | libc::O_NOFOLLOW
            | if create {
                libc::O_CREAT | libc::O_EXCL
            } else {
                0
            };
        // SAFETY: anchored directory, one fixed NUL-terminated filename.
        let fd = unsafe { libc::openat(self.dir.as_raw_fd(), n.as_ptr(), flags, 0o600) };
        if fd < 0 {
            return Err(
                if std::io::Error::last_os_error().raw_os_error() == Some(libc::EEXIST) {
                    F::Conflict
                } else {
                    F::Io
                },
            );
        }
        // SAFETY: fresh owned openat result.
        let f = unsafe { File::from_raw_fd(fd) };
        if create {
            // Only newly created synthetic test files; do not repair existing
            // permissions or ACLs on any caller file.
            if unsafe { libc::fchmod(f.as_raw_fd(), 0o600) } != 0 {
                return Err(F::Io);
            }
        }
        let m = f.metadata().map_err(|_| F::Io)?;
        if !m.is_file()
            || m.uid() != self.uid
            || m.mode() & 0o7777 != 0o600
            || m.nlink() != 1
            || m.len() > MAX_BYTES as u64
            || selected.as_ref().is_some_and(|v| !same_file(v, &m))
        {
            return Err(F::UnsafePath);
        }
        // Same filesystem capability and ACL proof; no inherited grants.
        descriptor_path(&f, &path)?;
        volume(&f, true)?;
        acl_absent(&f)?;
        if !same_file(&m, &fs::symlink_metadata(&path).map_err(|_| F::UnsafePath)?) {
            return Err(F::UnsafePath);
        }
        Ok(f)
    }
    fn stage(&self, name: &str, bytes: &[u8]) -> Result<(), F> {
        let mut f = self.file(name, true)?;
        f.write_all(bytes)
            .and_then(|_| f.sync_all())
            .map_err(|_| F::Io)?;
        // Actual full flush request, no downgrade to ordinary fsync.
        // SAFETY: live file fd; F_FULLFSYNC requires no extra argument.
        if unsafe { libc::fcntl(f.as_raw_fd(), libc::F_FULLFSYNC) } != 0 {
            return Err(F::Io);
        }
        let _ = self.read_exact(name, bytes)?;
        Ok(())
    }
    fn read_exact(&self, name: &str, expected: &[u8]) -> Result<fs::Metadata, F> {
        let mut file = self.file(name, false)?;
        let before = file.metadata().map_err(|_| F::Io)?;
        let mut bytes = Vec::with_capacity(MAX_BYTES);
        (&mut file)
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| F::Io)?;
        if bytes != expected
            || !same_file(&before, &file.metadata().map_err(|_| F::Io)?)
            || !same_file(
                &before,
                &fs::symlink_metadata(self.path.join(name)).map_err(|_| F::Uncertain)?,
            )
        {
            return Err(F::Conflict);
        }
        self.visible()?;
        Ok(before)
    }
    fn rename(&self, from: &str, to: &str, flag: u32) -> Result<(), F> {
        self.visible()?;
        let from = Self::name(from)?;
        let to = Self::name(to)?;
        // SAFETY: fixed names, same anchored checked directory, Darwin flags.
        let r = unsafe {
            libc::renameatx_np(
                self.dir.as_raw_fd(),
                from.as_ptr(),
                self.dir.as_raw_fd(),
                to.as_ptr(),
                flag,
            )
        };
        if r == 0 {
            Ok(())
        } else if std::io::Error::last_os_error().raw_os_error() == Some(libc::EEXIST) {
            Err(F::Conflict)
        } else {
            Err(F::Uncertain)
        }
    }
    fn flush_dir(&self) -> Result<(), F> {
        self.dir.sync_all().map_err(|_| F::Uncertain)?;
        self.visible()
    }
}
fn try_lock(f: &File) -> Result<(), F> {
    // SAFETY: live lock descriptor, native nonblocking exclusive advisory lock.
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        Ok(())
    } else if std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock {
        Err(F::LockBusy)
    } else {
        Err(F::Io)
    }
}
struct Lease<'a> {
    root: &'a Root,
    lock: File,
    identity: fs::Metadata,
}
impl<'a> Lease<'a> {
    fn acquire(root: &'a Root, create: bool) -> Result<Self, F> {
        let lock = root.file(LOCK, create)?;
        try_lock(&lock)?;
        let identity = lock.metadata().map_err(|_| F::Io)?;
        Ok(Self {
            root,
            lock,
            identity,
        })
    }
    fn check(&self) -> Result<(), F> {
        self.root.visible()?;
        if !same_file(
            &self.identity,
            &self.lock.metadata().map_err(|_| F::Uncertain)?,
        ) || !same_file(
            &self.identity,
            &fs::symlink_metadata(self.root.path.join(LOCK)).map_err(|_| F::Uncertain)?,
        ) {
            return Err(F::Uncertain);
        }
        Ok(())
    }
    fn exchange(&self, expected: &[u8], next: &[u8]) -> Result<(), F> {
        self.check()?;
        let old = self.root.read_exact(ACTIVE, expected)?;
        let new = self.root.read_exact(CANDIDATE, next)?;
        // This is *cooperative* compare + atomic swap under this one held
        // flock, not kernel CAS against a malicious same-UID writer.
        self.root.rename(CANDIDATE, ACTIVE, libc::RENAME_SWAP)?;
        // Both old and new inodes preserved across the atomic exchange.
        // No destructive rollback if any evidence is uncertain.
        self.root.flush_dir()?;
        let actual = self
            .root
            .read_exact(ACTIVE, next)
            .map_err(|_| F::Uncertain)?;
        let displaced = self
            .root
            .read_exact(CANDIDATE, expected)
            .map_err(|_| F::Uncertain)?;
        if !same_inode(&old, &displaced) || !same_inode(&new, &actual) {
            return Err(F::Uncertain);
        }
        self.check()
    }
}
pub(super) fn probe(path: &Path) -> Result<ProbeReceipt, F> {
    let root = Root::open(path)?;
    // Probe never opens an existing catalogue or populated directory.
    if fs::read_dir(path)
        .map_err(|_| F::UnsafePath)?
        .next()
        .is_some()
    {
        return Err(F::NotEmpty);
    }
    let lease = Lease::acquire(&root, true)?;
    // Independent open of the same exact inode must not acquire the lock.
    let other = root.file(LOCK, false)?;
    if try_lock(&other) != Err(F::LockBusy) {
        return Err(F::Io);
    }
    drop(other);
    root.stage(CANDIDATE, OLD)?;
    lease.check()?;
    root.rename(CANDIDATE, ACTIVE, libc::RENAME_EXCL)?;
    root.flush_dir()?;
    root.read_exact(ACTIVE, OLD).map_err(|_| F::Uncertain)?;
    root.stage(COLLISION, OTHER)?;
    lease.check()?;
    if root.rename(COLLISION, ACTIVE, libc::RENAME_EXCL) != Err(F::Conflict) {
        return Err(F::Uncertain);
    }
    root.read_exact(ACTIVE, OLD).map_err(|_| F::Uncertain)?;
    root.read_exact(COLLISION, OTHER)
        .map_err(|_| F::Uncertain)?;
    root.stage(CANDIDATE, NEW)?;
    if lease.exchange(b"wrong expected bytes", NEW) != Err(F::Conflict) {
        return Err(F::Uncertain);
    }
    root.read_exact(ACTIVE, OLD).map_err(|_| F::Uncertain)?;
    root.read_exact(CANDIDATE, NEW).map_err(|_| F::Uncertain)?;
    lease.exchange(OLD, NEW)?;
    Ok(ProbeReceipt {
        private_owner_and_acl: true,
        native_lock: true,
        native_no_replace: true,
        native_locked_exchange: true,
        actual_fullsync_and_directory_sync: true,
        exact_visible_readback: true,
        production_store_available: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        os::unix::fs::{symlink, PermissionsExt},
        process::Command,
        sync::atomic::{AtomicUsize, Ordering},
    };
    // Keep child-fork lock lifetime separate from other fixtures, without
    // changing actual production advisory lock behavior.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    // Actual macOS test fixture, never user settings or plugin files.
    // Strictly synthetic fresh root under current user's canonical OS temp.
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let parent = std::env::temp_dir()
                .canonicalize()
                .expect("canonical native temp");
            let path = loop {
                let p = parent.join(format!(
                    "cmfa-native-probe-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&p) {
                    Ok(()) => break p,
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("fixture: {e}"),
                }
            };
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
            Self(path.canonicalize().unwrap())
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    #[test]
    fn native_probe_actual_primitives_and_nonempty_refusal() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new();
        let receipt = probe(&f.0)
            .expect("native APFS ownership/ACL/rename/flock/fullsync capability not verified");
        assert!(
            receipt.private_owner_and_acl
                && receipt.native_lock
                && receipt.native_no_replace
                && receipt.native_locked_exchange
                && receipt.actual_fullsync_and_directory_sync
                && receipt.exact_visible_readback
        );
        // Native receipt tests current primitives, not product capability.
        assert!(!receipt.production_store_available);
        println!("native macOS persistence probe receipt: {receipt:?}");
        assert_eq!(fs::read(f.0.join(ACTIVE)).unwrap(), NEW);
        assert_eq!(fs::read(f.0.join(CANDIDATE)).unwrap(), OLD);
        assert_eq!(fs::read(f.0.join(COLLISION)).unwrap(), OTHER);
        assert_eq!(probe(&f.0), Err(F::NotEmpty));
        assert_eq!(fs::read(f.0.join(ACTIVE)).unwrap(), NEW);
    }
    #[test]
    fn native_private_directory_alias_and_permissions_rejected() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new();
        fs::set_permissions(&f.0, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(probe(&f.0), Err(F::UnsafePath));
        fs::set_permissions(&f.0, fs::Permissions::from_mode(0o700)).unwrap();
        let alias = f.0.join("alias");
        symlink(&f.0, &alias).unwrap();
        assert_eq!(probe(&alias), Err(F::UnsafePath));
        fs::remove_file(alias).unwrap();
        assert!(fs::read_dir(&f.0).unwrap().next().is_none());
    }
    #[test]
    fn native_real_acl_grant_rejected_not_merely_posix_mode() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new();
        // Positive ACL control on a synthetic directory only, with the native
        // macOS chmod command and a fixed literal ACE. Never in production.
        let status = Command::new("/bin/chmod")
            .args(["+a", "everyone allow list"])
            .arg(&f.0)
            .status()
            .unwrap();
        assert!(status.success(), "native ACL fixture unavailable");
        assert_eq!(fs::metadata(&f.0).unwrap().mode() & 0o7777, 0o700);
        assert_eq!(probe(&f.0), Err(F::AclPresent));
        assert!(fs::read_dir(&f.0).unwrap().next().is_none());
    }
    #[test]
    fn native_existing_file_aliases_and_unsafe_mode_rejected() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new();
        let root = Root::open(&f.0).expect("native probe root");
        root.stage(ACTIVE, OLD).unwrap();
        symlink(f.0.join(ACTIVE), f.0.join(CANDIDATE)).unwrap();
        assert!(matches!(root.file(CANDIDATE, false), Err(F::UnsafePath)));
        fs::remove_file(f.0.join(CANDIDATE)).unwrap();
        fs::hard_link(f.0.join(ACTIVE), f.0.join(CANDIDATE)).unwrap();
        assert!(matches!(root.file(ACTIVE, false), Err(F::UnsafePath)));
        fs::remove_file(f.0.join(CANDIDATE)).unwrap();
        fs::set_permissions(f.0.join(ACTIVE), fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(root.file(ACTIVE, false), Err(F::UnsafePath)));
        assert_eq!(fs::read(f.0.join(ACTIVE)).unwrap(), OLD);
    }
    #[test]
    fn native_caller_path_exchange_is_uncertain_not_success() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new();
        let visible = f.0.join("visible");
        let moved = f.0.join("moved");
        fs::create_dir(&visible).unwrap();
        fs::set_permissions(&visible, fs::Permissions::from_mode(0o700)).unwrap();
        let root = Root::open(&visible).unwrap();
        let lease = Lease::acquire(&root, true).unwrap();
        root.stage(ACTIVE, OLD).unwrap();
        root.stage(CANDIDATE, NEW).unwrap();
        // Both names are inside this fresh fixture, not external paths.
        fs::rename(&visible, &moved).unwrap();
        fs::create_dir(&visible).unwrap();
        fs::set_permissions(&visible, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(lease.exchange(OLD, NEW), Err(F::Uncertain));
        assert_eq!(fs::read(moved.join(ACTIVE)).unwrap(), OLD);
        assert_eq!(fs::read(moved.join(CANDIDATE)).unwrap(), NEW);
        assert!(fs::read_dir(&visible).unwrap().next().is_none());
    }
    #[test]
    fn child_lock_receipt() {
        let Some(path) = std::env::var_os("CMFA_MACOS_PROBE_CHILD_ROOT") else {
            return;
        };
        let expected = std::env::var("CMFA_MACOS_PROBE_CHILD_EXPECT").unwrap();
        let root = Root::open(Path::new(&path)).expect("actual native child root");
        match (expected.as_str(), Lease::acquire(&root, false)) {
            ("busy", Err(F::LockBusy)) => println!("actual-native-lock-busy"),
            ("free", Ok(_lease)) => println!("actual-native-lock-acquired"),
            _ => panic!("native lock unexpected outcome"),
        };
    }
    #[test]
    fn native_lock_rejected_by_real_child_then_reacquired() {
        let _serial = SERIAL.lock().unwrap();
        let f = Fixture::new();
        let root = Root::open(&f.0).unwrap();
        let lease = Lease::acquire(&root, true).unwrap();
        let run = |expected: &str, receipt: &str| {
            let child = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "native::tests::child_lock_receipt",
                    "--nocapture",
                ])
                .env("CMFA_MACOS_PROBE_CHILD_ROOT", &f.0)
                .env("CMFA_MACOS_PROBE_CHILD_EXPECT", expected)
                .output()
                .unwrap();
            assert!(child.status.success(), "native child lock test failed");
            assert!(String::from_utf8_lossy(&child.stdout).contains(receipt));
        };
        run("busy", "actual-native-lock-busy");
        drop(lease);
        run("free", "actual-native-lock-acquired");
    }
}
